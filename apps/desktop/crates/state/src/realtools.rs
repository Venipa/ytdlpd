//! `ToolsApi` over the `tools` crate. Its network code needs tokio, so every call hops onto the Io runtime.
use std::path::PathBuf;
use std::sync::Arc;

use domain::{
    EngineError, ErrorCode, SiteUpdate, ToolEvent, ToolKind, ToolSource, ToolState, ToolStatus,
    ToolsApi,
};
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use futures::{FutureExt as _, StreamExt as _};
use tokio::runtime::Handle;

/// Tool installs run one at a time (`tools::install` sweeps the shared temp dirs).
static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Real tool detection and installation (ffmpeg, ffprobe; aria2c and the JS runtime are only detected).
pub struct RealTools {
    handle: Handle,
    dirs: Arc<::tools::Dirs>,
}

fn tool_of(kind: ToolKind) -> Option<::tools::Tool> {
    match kind {
        ToolKind::Ffmpeg => Some(::tools::Tool::Ffmpeg),
        ToolKind::Ffprobe => Some(::tools::Tool::Ffprobe),
        ToolKind::Deno => Some(::tools::Tool::Deno),
        ToolKind::Aria2c => Some(::tools::Tool::Aria2c),
        _ => None,
    }
}

fn kind_of(tool: ::tools::Tool) -> ToolKind {
    match tool {
        ::tools::Tool::Ffmpeg => ToolKind::Ffmpeg,
        ::tools::Tool::Ffprobe => ToolKind::Ffprobe,
        ::tools::Tool::Deno => ToolKind::Deno,
        ::tools::Tool::Aria2c => ToolKind::Aria2c,
    }
}

fn status_of(s: ::tools::ToolStatus) -> ToolStatus {
    ToolStatus {
        kind: kind_of(s.tool),
        state: ToolState::Ready,
        source: Some(match s.source {
            ::tools::Source::Managed => ToolSource::Managed,
            ::tools::Source::Path => ToolSource::Path,
            ::tools::Source::Custom => ToolSource::Custom,
        }),
        path: Some(s.path.to_string_lossy().into_owned()),
        version: Some(s.version),
    }
}

fn missing(kind: ToolKind) -> ToolStatus {
    ToolStatus {
        kind,
        state: ToolState::Missing,
        source: None,
        path: None,
        version: None,
    }
}

/// Runs `ytdlpd --self-test --site <dir>` in a throwaway process: the new yt-dlp must import from `site`.
// shortcut: no timeout on the child, add one if a hang is ever seen.
fn verify_site(site: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let out = std::process::Command::new(std::env::current_exe().context("cannot find the app")?)
        .arg("--self-test")
        .arg("--site")
        .arg(site)
        .output()
        .context("cannot start the self-test")?;
    anyhow::ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Only a failed HTTP call is a network error and retries; a bad archive, a checksum mismatch or a
/// binary that does not run fails at once with its own message.
fn classify(error: &anyhow::Error) -> EngineError {
    let network = error
        .chain()
        .any(|e| e.downcast_ref::<reqwest::Error>().is_some());
    let code = if network {
        ErrorCode::Network
    } else {
        ErrorCode::Unknown
    };
    EngineError::new(code, format!("{error:#}"))
}

/// The version an updated site folder (`python-site/<version>`) carries in its name.
fn site_version(active: Option<&std::path::Path>) -> Option<String> {
    Some(active?.file_name()?.to_string_lossy().into_owned())
}

impl RealTools {
    /// `handle` is the Io runtime.
    pub fn new(handle: Handle, dirs: ::tools::Dirs) -> Self {
        Self {
            handle,
            dirs: Arc::new(dirs),
        }
    }
}

impl ToolsApi for RealTools {
    fn status(&self) -> BoxFuture<'static, Vec<ToolStatus>> {
        let dirs = self.dirs.clone();
        let job = self.handle.spawn(async move {
            ::tools::pair_ffmpeg(&dirs);
            let mut out = vec![];
            for kind in [
                ToolKind::Ffmpeg,
                ToolKind::Ffprobe,
                ToolKind::Deno,
                ToolKind::Aria2c,
            ] {
                let tool = tool_of(kind).expect("managed kind");
                let found = match kind {
                    // the JS row: bun, node or deno, whichever is installed
                    ToolKind::Deno => {
                        ::tools::js_runtime(&dirs, None)
                            .await
                            .map(|r| ::tools::ToolStatus {
                                tool,
                                source: r.source,
                                path: r.path,
                                version: format!("{} {}", r.name, r.version),
                            })
                    }
                    _ => ::tools::detect(tool, &dirs, None).await,
                };
                out.push(match found {
                    Some(s) => {
                        let s = status_of(s);
                        log::info!(
                            "tools: {kind} {} ({})",
                            s.version.as_deref().unwrap_or("?"),
                            s.source.map_or("?", |x| x.as_str())
                        );
                        s
                    }
                    None if kind == ToolKind::Deno => {
                        log::info!("tools: no bun, node or deno found");
                        missing(kind)
                    }
                    None => {
                        log::info!("tools: {kind} missing");
                        missing(kind)
                    }
                });
            }
            out
        });
        async move {
            job.await.unwrap_or_else(|e| {
                log::error!("tools: detection task failed: {e}");
                vec![]
            })
        }
        .boxed()
    }

    fn ensure(&self, kind: ToolKind) -> BoxStream<'static, ToolEvent> {
        self.install(kind, false)
    }

    fn reinstall(&self, kind: ToolKind) -> BoxStream<'static, ToolEvent> {
        self.install(kind, true)
    }

    fn check_update(
        &self,
        kind: ToolKind,
        current: Option<String>,
    ) -> BoxFuture<'static, Result<Option<String>, EngineError>> {
        let dirs = self.dirs.clone();
        let job = self.handle.spawn(async move {
            match kind {
                ToolKind::YtDlp => ::tools::check_ytdlp_update(&dirs, current.as_deref())
                    .await
                    .inspect(|update| match update {
                        Some(u) => log::info!("tools: yt-dlp {} is available", u.ytdlp.version),
                        None => log::info!("tools: yt-dlp is up to date"),
                    })
                    .inspect_err(|e| log::warn!("tools: cannot check for a yt-dlp update: {e:#}"))
                    .map(|update| update.map(|u| u.ytdlp.version))
                    .map_err(|e| classify(&e)),
                _ => Ok(None),
            }
        });
        async move {
            job.await.unwrap_or_else(|e| {
                log::error!("tools: task failed: {e}");
                Err(EngineError::new(ErrorCode::Unknown, e.to_string()))
            })
        }
        .boxed()
    }

    fn install_update(
        &self,
        kind: ToolKind,
        active: Option<String>,
    ) -> BoxFuture<'static, Result<SiteUpdate, EngineError>> {
        let dirs = self.dirs.clone();
        let job = self.handle.spawn(async move {
            if kind != ToolKind::YtDlp {
                return Err(EngineError::new(
                    ErrorCode::Unknown,
                    format!("{kind} has no update channel"),
                ));
            }
            let active = active.map(PathBuf::from);
            // an ffmpeg install sweeps the shared download dir: do not run beside it
            let _one = INSTALL.lock().await;
            // the running one is already the latest: install nothing over it
            let update =
                ::tools::check_ytdlp_update(&dirs, site_version(active.as_deref()).as_deref())
                    .await
                    .map_err(|e| classify(&e))?
                    .ok_or_else(|| {
                        EngineError::new(ErrorCode::Unknown, "yt-dlp is already up to date")
                    })?;
            let version = update.ytdlp.version.clone();
            let installed =
                ::tools::install_ytdlp_pair(&dirs, &update, active.as_deref(), verify_site)
                    .await
                    .inspect_err(|e| log::warn!("tools: yt-dlp {version} install failed: {e:#}"))
                    .map_err(|e| classify(&e))?;
            log::info!("tools: installed yt-dlp {version}");
            Ok(SiteUpdate {
                version,
                site: installed.active.to_string_lossy().into_owned(),
                previous: installed.previous.map(|p| p.to_string_lossy().into_owned()),
            })
        });
        async move {
            job.await.unwrap_or_else(|e| {
                log::error!("tools: task failed: {e}");
                Err(EngineError::new(ErrorCode::Unknown, e.to_string()))
            })
        }
        .boxed()
    }

    fn set_custom_path(
        &self,
        kind: ToolKind,
        path: String,
    ) -> BoxFuture<'static, Result<ToolStatus, EngineError>> {
        let dirs = self.dirs.clone();
        let job = self.handle.spawn(async move {
            let tool = tool_of(kind).ok_or_else(|| {
                EngineError::new(ErrorCode::Unknown, format!("{kind} is not managed"))
            })?;
            let path = PathBuf::from(path);
            match ::tools::detect(tool, &dirs, Some(&path)).await {
                Some(s) if s.source == ::tools::Source::Custom => Ok(status_of(s)),
                _ => {
                    log::warn!(
                        "tools: custom {kind} rejected: {} is not {kind}",
                        path.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    );
                    Err(EngineError::new(
                        ErrorCode::Unknown,
                        format!("{} is not {kind}", path.display()),
                    ))
                }
            }
        });
        async move {
            job.await.unwrap_or_else(|e| {
                log::error!("tools: task failed: {e}");
                Err(EngineError::new(ErrorCode::Unknown, e.to_string()))
            })
        }
        .boxed()
    }
}

impl RealTools {
    fn install(&self, kind: ToolKind, force: bool) -> BoxStream<'static, ToolEvent> {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let dirs = self.dirs.clone();
        self.handle.spawn(async move {
            let Some(tool) = tool_of(kind) else {
                tx.unbounded_send(ToolEvent::Failed(EngineError::new(
                    ErrorCode::Unknown,
                    format!("{kind} is not managed"),
                )))
                .ok();
                return;
            };
            let progress_tx = tx.clone();
            let progress = move |done: u64, total: Option<u64>| {
                progress_tx
                    .unbounded_send(ToolEvent::Progress { done, total })
                    .ok();
            };
            // ffmpeg and ffprobe come from one archive and both start on a fresh machine; each
            // install sweeps the other's temp files, so one at a time (ensure detects again inside)
            let _one = INSTALL.lock().await;
            let done = match force {
                true => ::tools::reinstall(tool, &dirs, &progress).await,
                false => ::tools::ensure(tool, &dirs, None, &progress).await,
            };
            let event = match done {
                Ok(s) => {
                    log::info!("tools: installed {kind} {}", s.version);
                    ToolEvent::Done(status_of(s))
                }
                Err(error) => {
                    log::warn!("tools: cannot install {kind}: {error:#}");
                    ToolEvent::Failed(classify(&error))
                }
            };
            tx.unbounded_send(event).ok();
        });
        rx.boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_http_failures_do_not_retry() {
        let bad = anyhow::anyhow!("checksum mismatch for x").context("cannot install");
        assert_eq!(classify(&bad).code, ErrorCode::Unknown);
        let archive = anyhow::anyhow!("unsafe path in archive: ..");
        assert_eq!(classify(&archive).code, ErrorCode::Unknown);
    }

    #[test]
    fn site_version_is_the_folder_name() {
        let p = std::path::Path::new("data/python-site/2025.1.2");
        assert_eq!(site_version(Some(p)).as_deref(), Some("2025.1.2"));
        assert_eq!(site_version(None), None);
    }
}
