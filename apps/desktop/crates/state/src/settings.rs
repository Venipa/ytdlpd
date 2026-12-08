//! `AppSettings`: settings.json with hot reload (notify) and debounced save.
use std::path::PathBuf;
use std::time::Duration;

use domain::{JobSpec, Preset, Settings};
use futures::StreamExt as _;
use gpui::{Context, EventEmitter, Task};
use notify::{RecursiveMode, Watcher as _};

/// Quiet period before a change is written.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// Quiet period before an external edit is reloaded (editors write in bursts).
const RELOAD_DELAY: Duration = Duration::from_millis(200);

/// Emitted after the settings value changed (own edit or external reload).
pub struct SettingsChanged;

/// The settings value plus its file.
pub struct AppSettings {
    settings: Settings,
    path: PathBuf,
    /// The parse error of the last reload; the last good value stays active.
    error: Option<String>,
    save: Option<Task<()>>,
    watch: Option<Task<()>>,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl EventEmitter<SettingsChanged> for AppSettings {}

/// Copies a settings.json that did not load to `settings.json.bad`, so an edit saved over it
/// later does not lose what the user wrote. An empty file or an existing `.bad` is left alone, so
/// the first broken copy (the one with content) is never replaced by a later one.
fn keep_bad(path: &std::path::Path) {
    let bad = path.with_extension("json.bad");
    let empty = std::fs::metadata(path).is_ok_and(|m| m.len() == 0);
    if empty || bad.exists() {
        return;
    }
    match std::fs::copy(path, &bad) {
        Ok(_) => log::warn!(
            "settings: kept the file that did not load as {}",
            bad.display()
        ),
        Err(e) => log::warn!("settings: cannot keep the file that did not load: {e}"),
    }
}

impl AppSettings {
    /// Loads `path` (defaults when missing) and starts watching its directory.
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let loaded = Settings::load(&path, &Settings::default());
        if let Some(error) = &loaded.error {
            let error = error.replace(&path.display().to_string(), "settings.json");
            log::warn!("settings: {error}, using defaults");
            keep_bad(&path);
        }
        let mut this = Self {
            settings: loaded.settings,
            error: loaded.error,
            path,
            save: None,
            watch: None,
            _watcher: None,
        };
        this.start_watching(cx);
        this
    }

    /// In-memory settings without a watcher (tests).
    pub fn detached(path: PathBuf, settings: Settings) -> Self {
        Self {
            settings,
            path,
            error: None,
            save: None,
            watch: None,
            _watcher: None,
        }
    }

    fn start_watching(&mut self, cx: &mut Context<Self>) {
        let (watcher, mut rx) = match watch_file(&self.path) {
            Ok(w) => w,
            Err(error) => {
                log::warn!("settings: not watching {}: {error:#}", self.path.display());
                return;
            }
        };
        self._watcher = Some(watcher);
        self.watch = Some(cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                cx.background_executor().timer(RELOAD_DELAY).await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.reload(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// The current value.
    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Why the last reload was rejected, if it was.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Re-reads the file. Invalid JSON keeps the last good value and records the error.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        // An own edit is waiting to be written: the file is older than memory (often the echo of
        // our previous save), and reloading it would undo that edit.
        if self.save.is_some() {
            return;
        }
        let loaded = Settings::load(&self.path, &self.settings);
        self.error = loaded.error;
        if self.error.is_some() {
            log::warn!("settings: {}", self.error.as_deref().unwrap_or_default());
            keep_bad(&self.path);
            cx.notify();
        } else if loaded.settings != self.settings {
            self.settings = loaded.settings;
            cx.emit(SettingsChanged);
            cx.notify();
        }
    }

    /// Applies an edit, notifies, and schedules a debounced save.
    pub fn update(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let before = self.settings.clone();
        edit(&mut self.settings);
        if self.settings == before {
            return;
        }
        cx.emit(SettingsChanged);
        cx.notify();
        self.schedule_save(cx);
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |this, _| this.save_now()).ok();
        }));
    }

    /// Writes a pending edit immediately (atomic), e.g. at shutdown. Without one nothing is
    /// written: a settings.json that did not load stays as the user left it.
    pub fn save_now(&mut self) {
        if self.save.take().is_none() {
            return;
        }
        if let Err(error) = self.settings.save(&self.path) {
            log::error!("settings: cannot save {}: {error:#}", self.path.display());
        }
    }

    /// Builds the spec for a new download from the current settings. A playlist entry (`Some(index)`)
    /// uses the playlist output template.
    pub fn job_spec(
        &self,
        url: &str,
        preset: Preset,
        format_spec: &str,
        playlist_index: Option<u32>,
    ) -> JobSpec {
        let s = &self.settings;
        JobSpec {
            url: url.to_string(),
            preset,
            format_spec: format_spec.to_string(),
            output_dir: s.output_dir.clone(),
            outtmpl: if playlist_index.is_some() {
                s.playlist_outtmpl.clone()
            } else {
                s.outtmpl.clone()
            },
            playlist_index,
            embed_thumbnail: s.embed_thumbnail,
            embed_metadata: s.embed_metadata,
            embed_chapters: s.embed_chapters,
            subtitles: s.subtitles.clone(),
            sponsorblock: s.sponsorblock.clone(),
            // matched per link when the download starts (Downloads::with_cookies)
            cookies: Default::default(),
            proxy: s.proxy.clone(),
            rate_limit: s.rate_limit.clone(),
            retries: None,
            ffmpeg_location: s.tool_paths.ffmpeg.clone(),
            // the detected runtime goes in at the start (AppState::job_spec)
            js_runtime: None,
            extra_args: vec![],
            aria2c: s.tool_paths.aria2c.clone().filter(|_| s.aria2c),
            // custom arguments go in once checked (AppState::job_spec)
            aria2c_args: vec![],
            fix: Default::default(),
            smaller_quality: None,
            smaller_height: None,
        }
    }
}

/// Watches the directory of `path` and signals on every event that touches the file itself.
fn watch_file(
    path: &std::path::Path,
) -> anyhow::Result<(
    notify::RecommendedWatcher,
    futures::channel::mpsc::UnboundedReceiver<()>,
)> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("no parent directory"))?;
    std::fs::create_dir_all(dir)?;
    let (tx, rx) = futures::channel::mpsc::unbounded::<()>();
    let name = path.file_name().map(|n| n.to_os_string());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && event
                .paths
                .iter()
                .any(|p| p.file_name().map(|n| n.to_os_string()) == name)
        {
            tx.unbounded_send(()).ok();
        }
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok((watcher, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    #[gpui::test]
    fn reload_keeps_an_edit_that_is_not_saved_yet(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        Settings::default().save(&path).unwrap();
        let s = cx.new(|_| AppSettings::detached(path, Settings::default()));
        s.update(cx, |s, cx| {
            s.update(|v| v.theme = "nord".into(), cx);
            // the watcher's echo of an earlier save arrives while this edit is pending
            s.reload(cx);
            assert_eq!(s.get().theme, "nord");
        });
    }

    #[test]
    fn watcher_signals_an_edit_within_a_second() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (_watcher, mut rx) = watch_file(&path).unwrap();
        std::fs::write(&path, "{}").unwrap();
        let hit = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            rx.try_recv().is_ok()
        });
        assert!(hit, "no event for settings.json within 1 s");
    }
}
