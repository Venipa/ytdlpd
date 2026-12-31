//! The app updater (ported from maple `state/src/updates`): polls GitHub releases on the chosen
//! channel, downloads the package for this platform while hashing it, keeps it only when it
//! matches `SHA256SUMS.txt`, and installs it on Relaunch or when the app quits.
//! States: idle → checking → available → downloading → ready → installing, or failed (with Try again).
pub mod apply;
pub mod changelog;
mod install;
mod release;
#[doc(hidden)]
pub mod testkit;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use domain::{UpdateChannel, UpdateMode};
use futures::StreamExt as _;
use gpui::{App, Context, Entity, Subscription, Task};
use sha2::{Digest as _, Sha256};

use crate::settings::SettingsChanged;
use crate::{AppSettings, Downloads, Io, Store};
use install::Install;
pub use release::{
    Asset, PUBLIC_KEY, Published, SIGNATURE_SUFFIX, SUMS, Version, asset_name, expected_sum, pick,
    signed,
};

/// The GitHub `owner/repo` releases come from.
pub const REPO: &str = "Venipa/ytdlpd";
/// Overrides the API base (default `https://api.github.com`) for the fixture server; a dev build
/// with it set also walks the real install path.
pub const API_ENV: &str = "YTDLPD_UPDATES_API";
/// The public key a `YTDLPD_UPDATES_API` fixture signs with; read only while that is set.
pub const KEY_ENV: &str = "YTDLPD_UPDATES_KEY";
const API: &str = "https://api.github.com";
/// How often a running app asks again.
const POLL: Duration = Duration::from_secs(6 * 60 * 60);
/// `app_state` key of the last finished check (unix ms).
const LAST_CHECKED: &str = "updates_last_checked";
/// `app_state` key of the version that ran last, to tell when an update went in.
const LAST_VERSION: &str = "updates_last_version";
const AGENT: &str = concat!("ytdlpd/", env!("CARGO_PKG_VERSION"));

/// The running version.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The key release checksums must be signed with: [`PUBLIC_KEY`], or `YTDLPD_UPDATES_KEY` while
/// `YTDLPD_UPDATES_API` points at a fixture.
fn update_key() -> String {
    let dev = std::env::var(API_ENV).is_ok_and(|v| !v.is_empty());
    std::env::var(KEY_ENV)
        .ok()
        .filter(|k| dev && !k.is_empty())
        .unwrap_or_else(|| PUBLIC_KEY.to_string())
}

/// The API base: `YTDLPD_UPDATES_API` or GitHub.
pub fn api_base() -> String {
    std::env::var(API_ENV)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| API.to_string())
}

/// A release newer than the running version on the chosen channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The GitHub release page (release notes are a link only).
    pub page: String,
    /// The package this platform installs from, when the release has one.
    pub asset: Option<Asset>,
    /// The `SHA256SUMS.txt` download url.
    pub sums: Option<String>,
}

impl Release {
    /// The package size in bytes, when known.
    pub fn size(&self) -> Option<u64> {
        self.asset.as_ref().map(|a| a.size).filter(|s| *s > 0)
    }
}

/// Why the last step failed; each has Try again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    /// The check could not reach GitHub.
    Offline,
    /// GitHub answered, but not with a release list.
    Check,
    /// This network used up its requests to GitHub; it takes new ones from `until` (unix ms) on.
    Limited { until: i64 },
    /// The download broke off after `at` bytes.
    Download { at: u64 },
    /// The download did not match its checksum; nothing was installed.
    Checksum,
    /// The release has no usable signed checksum (none listed, no or a bad signature); nothing
    /// was installed.
    Unverified,
    /// The installer could not be started.
    Install,
}

/// Where the updater is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// Up to date, or not checked yet.
    Idle,
    Checking,
    Available(Release),
    Downloading {
        release: Release,
        done: u64,
        total: Option<u64>,
    },
    /// Downloaded and verified; goes in on Relaunch or, when asked, on quit.
    Ready(Release),
    Installing(Release),
    Failed {
        error: UpdateError,
        /// The release the failure concerns (`None` for a failed check).
        release: Option<Release>,
    },
}

/// Starts the card that installs the download after exit: `(path, relaunch, sha256)`, the sum it was verified with.
/// A seam so tests never spawn installers.
pub type LaunchFn = Arc<dyn Fn(&Path, bool, &str) -> anyhow::Result<()> + Send + Sync>;

/// The updater entity.
pub struct Updates {
    state: UpdateState,
    settings: Entity<AppSettings>,
    downloads: Entity<Downloads>,
    store: Store,
    io: Io,
    http: Option<reqwest::Client>,
    api: String,
    folder: PathBuf,
    /// The verified package while `Ready`.
    staged: Option<PathBuf>,
    /// SHA-256 of the staged package as the release lists it; checked again right before it runs.
    staged_sum: Option<String>,
    /// The key release checksums must be signed with.
    key: String,
    install_on_quit: bool,
    last_checked: Option<i64>,
    unseen: Vec<changelog::Entry<'static>>,
    updates_itself: bool,
    launch: LaunchFn,
    wishes: (UpdateChannel, UpdateMode),
    task: Option<Task<()>>,
    _poll: Option<Task<()>>,
    _settings: Subscription,
    _quit: Subscription,
}

fn wishes(settings: &Entity<AppSettings>, cx: &App) -> (UpdateChannel, UpdateMode) {
    let s = settings.read(cx).get();
    (s.update_channel, s.update_mode)
}

impl Updates {
    /// Builds the updater. `folder` keeps downloads (the cache's `updates/`); `api` is the API
    /// base; `poll` checks now and every 6 hours (off in demo scenes and tests).
    #[allow(clippy::too_many_arguments)] // the entity's wiring, called once from `init` and tests
    pub fn new(
        settings: Entity<AppSettings>,
        downloads: Entity<Downloads>,
        store: Store,
        io: Io,
        folder: PathBuf,
        api: String,
        poll: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let http = client();
        let watch = cx.subscribe(&settings, |this, settings, _: &SettingsChanged, cx| {
            let now = wishes(&settings, cx);
            let before = std::mem::replace(&mut this.wishes, now);
            if now.0 != before.0 && !matches!(this.state, UpdateState::Installing(_)) {
                // another channel offers other builds: forget what this one found
                this.task = None;
                this.staged = None;
                this.staged_sum = None;
                this.set(UpdateState::Idle, cx);
                this.check(cx);
            } else if now.1 == UpdateMode::Automatic
                && let UpdateState::Available(_) = this.state
            {
                this.download(cx);
            }
        });
        let quit = cx.on_app_quit(|this, _| {
            if this.install_on_quit
                && let (UpdateState::Ready(_), Some(path)) = (&this.state, &this.staged)
                && let Some(sum) = this.staged_sum.as_deref()
                && intact(path, Some(sum))
                && let Err(error) = (this.launch)(path, false, sum)
            {
                log::warn!("updates: cannot install on quit: {error:#}");
            }
            async {}
        });
        let poller = poll.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    if this.update(cx, |this, cx| this.check(cx)).is_err() {
                        break;
                    }
                    cx.background_executor().timer(POLL).await;
                }
            })
        });
        #[cfg(windows)]
        if poll {
            // the copy the update card ran from; a card still open keeps its files locked
            std::fs::remove_dir_all(folder.join(apply::RUN_DIR)).ok();
        }
        let read = store.read(|db| async move {
            let checked = db.state_get(LAST_CHECKED).await?;
            let version = db.state_get(LAST_VERSION).await?;
            // after an update the old version stays stored until a window showed what changed
            let unseen = match &version {
                Some(last) if newer(current_version(), last) => {
                    changelog::between(&changelog::entries(), Some(last), current_version())
                }
                _ => Vec::new(),
            };
            if unseen.is_empty() && version.as_deref() != Some(current_version()) {
                db.state_set(LAST_VERSION, current_version()).await?;
            }
            Ok((checked, unseen))
        });
        cx.spawn(async move |this, cx| {
            if let Ok((checked, unseen)) = read.await {
                this.update(cx, |this, cx| {
                    this.last_checked = this
                        .last_checked
                        .or_else(|| checked.and_then(|at| at.parse().ok()));
                    this.unseen = unseen;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        let install = Install::current();
        Self {
            state: UpdateState::Idle,
            wishes: wishes(&settings, cx),
            settings,
            downloads,
            store,
            io,
            http,
            api,
            folder,
            staged: None,
            staged_sum: None,
            key: update_key(),
            install_on_quit: false,
            last_checked: None,
            unseen: Vec::new(),
            updates_itself: install.updates_itself(),
            launch: Arc::new(|path, relaunch, sum| Install::current().launch(path, relaunch, sum)),
            task: None,
            _poll: poller,
            _settings: watch,
            _quit: quit,
        }
    }

    /// Tests: replace the installer launch; the copy then counts as one that updates itself.
    #[doc(hidden)]
    pub fn set_launcher(&mut self, launch: LaunchFn) {
        self.launch = launch;
        self.updates_itself = true;
    }

    /// Tests: the key the fixture signs checksums with.
    #[doc(hidden)]
    pub fn set_key(&mut self, key: &str) {
        self.key = key.to_string();
    }

    /// Demo scenes and screenshots: show a state without network.
    #[doc(hidden)]
    pub fn show(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.task = None;
        self.set(state, cx);
    }

    /// The current state.
    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    /// When the last check finished (unix ms).
    pub fn last_checked(&self) -> Option<i64> {
        self.last_checked
    }

    /// What an update brought and no window has shown yet, newest first.
    pub fn unseen(&self) -> &[changelog::Entry<'static>] {
        &self.unseen
    }

    /// A window drew [`Self::unseen`]: this version is the one that ran last from now on.
    pub fn seen(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.unseen).is_empty() {
            return;
        }
        self.store
            .write(|db| async move { db.state_set(LAST_VERSION, current_version()).await });
        cx.notify();
    }

    /// Whether the ready update goes in when the app quits.
    pub fn install_on_quit(&self) -> bool {
        self.install_on_quit
    }

    /// Whether this copy installs updates itself; otherwise Download opens the release page.
    pub fn updates_itself(&self) -> bool {
        self.updates_itself
    }

    fn set(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.state = state;
        self.sync_quit_pause(cx);
        cx.notify();
    }

    /// Downloads paused by a quit that installs the update always come back, so the queue is told
    /// when this is one.
    fn sync_quit_pause(&self, cx: &mut Context<Self>) {
        let on = self.install_on_quit && matches!(self.state, UpdateState::Ready(_));
        self.downloads.update(cx, |d, _| d.set_update_on_quit(on));
    }

    /// Asks GitHub for a newer release on the chosen channel. Does nothing while a check or a
    /// download runs, or once an update is ready.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Ready(_)
                | UpdateState::Installing(_)
        ) {
            return;
        }
        let Some(http) = self.http.clone() else {
            return self.set(failed(UpdateError::Check, None), cx);
        };
        let (channel, url) = (
            self.wishes.0,
            format!("{}/repos/{REPO}/releases?per_page=30", self.api),
        );
        let (folder, key) = (self.folder.clone(), self.key.clone());
        self.set(UpdateState::Checking, cx);
        let work = self.io.spawn(async move {
            let found = find(&http, &url, channel).await;
            // a package an earlier run kept is ready at once, after its checksum is checked again:
            // the updates folder is the user's to write in
            let earlier = match &found {
                Ok(Some(Release {
                    asset: Some(asset),
                    sums: Some(sums),
                    ..
                })) => Some((folder.join(&asset.name), asset.name.clone(), sums.clone()))
                    .filter(|(p, ..)| p.is_file()),
                _ => None,
            };
            let mut staged = None;
            if let Some((path, name, sums)) = earlier
                && let Ok(sum) = listed_sum(&http, &sums, &key, &name).await
            {
                match intact(&path, Some(&sum)) {
                    true => staged = Some((path, sum)),
                    false => {
                        log::warn!(
                            "updates: {name} changed since it was checked; downloading again"
                        );
                        std::fs::remove_file(&path).ok();
                    }
                }
            }
            (found, staged)
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let (found, staged) = work.await.unwrap_or_else(|e| {
                log::warn!("updates: check task failed: {e}");
                (Err(UpdateError::Check), None)
            });
            this.update(cx, |this, cx| this.checked(found, staged, cx))
                .ok();
        }));
    }

    fn checked(
        &mut self,
        found: Result<Option<Release>, UpdateError>,
        staged: Option<(PathBuf, String)>,
        cx: &mut Context<Self>,
    ) {
        self.task = None;
        let now = now_ms();
        if let Err(UpdateError::Limited { until }) = found {
            // at least a minute: the two clocks may differ
            let wait =
                Duration::from_millis(until.saturating_sub(now).max(60_000) as u64).min(POLL);
            self.task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| this.check(cx)).ok();
            }));
        }
        self.last_checked = Some(now);
        self.store
            .write(move |db| async move { db.state_set(LAST_CHECKED, &now.to_string()).await });
        match found {
            Err(error) => {
                log::warn!("updates: check failed: {error:?}");
                self.set(failed(error, None), cx)
            }
            Ok(None) => {
                log::info!("updates: up to date");
                self.set(UpdateState::Idle, cx)
            }
            Ok(Some(release)) => {
                log::info!("updates: {} is available", release.version);
                match staged {
                    Some((path, sum)) if self.updates_itself => self.stage(release, path, sum, cx),
                    _ => {
                        self.set(UpdateState::Available(release), cx);
                        if self.wishes.1 == UpdateMode::Automatic && self.updates_itself {
                            self.download(cx);
                        }
                    }
                }
            }
        }
    }

    /// Downloads the available release (or the failed one again). A copy that does not update
    /// itself, or a release without a package, opens the release page instead.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let release = match &self.state {
            UpdateState::Available(r) => r.clone(),
            UpdateState::Failed {
                release: Some(r), ..
            } => r.clone(),
            _ => return,
        };
        let (Some(asset), Some(http)) = (release.asset.clone(), self.http.clone()) else {
            return cx.open_url(&release.page);
        };
        if !self.updates_itself {
            return cx.open_url(&release.page);
        }
        let Some(sums) = release.sums.clone() else {
            // fail closed: no checksums, no install
            return self.set(failed(UpdateError::Unverified, Some(release)), cx);
        };
        log::info!("updates: downloading {} ({})", release.version, asset.name);
        self.set(
            UpdateState::Downloading {
                release: release.clone(),
                done: 0,
                total: (asset.size > 0).then_some(asset.size),
            },
            cx,
        );
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<(u64, Option<u64>)>();
        let (folder, key) = (self.folder.clone(), self.key.clone());
        let work = self.io.spawn(async move {
            let (path, sum) = fetch(&http, &asset, &sums, &key, &folder, &tx).await?;
            drop(tx);
            Ok((path, sum))
        });
        let stop = work.abort_handle();
        self.task = Some(cx.spawn(async move |this, cx| {
            // dropping this task (another channel was picked) must stop the download too: a second
            // one writes the same .part file
            let _stop = AbortOnDrop(stop);
            let progress = this.clone();
            let ticks = async {
                while let Some(mut tick) = rx.next().await {
                    // drain bursts so one notify covers many chunks
                    while let Ok(next) = rx.try_recv() {
                        tick = next;
                    }
                    let alive = progress.update(cx, |this, cx| {
                        if let UpdateState::Downloading { done, total, .. } = &mut this.state {
                            (*done, *total) = (tick.0, tick.1.or(*total));
                            cx.notify();
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            };
            ticks.await;
            let result = work.await.unwrap_or_else(|e| {
                log::warn!("updates: download task failed: {e}");
                Err(UpdateError::Download { at: 0 })
            });
            this.update(cx, |this, cx| {
                this.task = None;
                match result {
                    Ok((path, sum)) => this.stage(release, path, sum, cx),
                    Err(error) => {
                        log::warn!("updates: download of {} failed: {error:?}", release.version);
                        this.set(failed(error, Some(release)), cx)
                    }
                }
            })
            .ok();
        }));
    }

    fn stage(&mut self, release: Release, path: PathBuf, sum: String, cx: &mut Context<Self>) {
        log::info!(
            "updates: {} is ready ({})",
            release.version,
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.staged = Some(path);
        self.staged_sum = Some(sum);
        self.set(UpdateState::Ready(release), cx);
    }

    /// Try again: the failed download again, else a fresh check.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        match &self.state {
            UpdateState::Failed {
                error: UpdateError::Install,
                release: Some(release),
            } if self.staged.is_some() => {
                let release = release.clone();
                self.set(UpdateState::Ready(release), cx);
            }
            UpdateState::Failed {
                release: Some(_), ..
            } => self.download(cx),
            UpdateState::Failed { .. } => {
                self.state = UpdateState::Idle;
                self.check(cx);
            }
            _ => {}
        }
    }

    /// Turns "Install when I quit" on or off.
    pub fn toggle_install_on_quit(&mut self, cx: &mut Context<Self>) {
        self.install_on_quit = !self.install_on_quit;
        self.sync_quit_pause(cx);
        cx.notify();
    }

    /// Relaunch to update: schedules the installer for after exit, pauses running downloads
    /// (they resume on the next start), saves settings and quits.
    pub fn relaunch(&mut self, cx: &mut Context<Self>) {
        let (UpdateState::Ready(release), Some(path)) = (&self.state, self.staged.clone()) else {
            return;
        };
        let release = release.clone();
        let sum = self.staged_sum.clone();
        // the ~100 MB package is hashed again off the UI thread; Installing shows meanwhile
        self.set(UpdateState::Installing(release.clone()), cx);
        let (check, expected) = (path.clone(), sum.clone());
        let hashed = self.io.spawn(async move {
            tokio::task::spawn_blocking(move || intact(&check, expected.as_deref()))
                .await
                .unwrap_or(false)
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let ok = hashed.await.unwrap_or(false);
            this.update(cx, |this, cx| {
                this.task = None;
                this.install_now(release, path, sum.unwrap_or_default(), ok, cx)
            })
            .ok();
        }));
    }

    /// The second half of [`Updates::relaunch`], once the package was hashed again (`intact`).
    fn install_now(
        &mut self,
        release: Release,
        path: PathBuf,
        sum: String,
        intact: bool,
        cx: &mut Context<Self>,
    ) {
        if !intact {
            log::warn!("updates: the package changed since it was checked; not installing it");
            self.staged = None;
            return self.set(failed(UpdateError::Checksum, Some(release)), cx);
        }
        if let Err(error) = (self.launch)(&path, true, &sum) {
            log::warn!("updates: cannot start the installer: {error:#}");
            return self.set(failed(UpdateError::Install, Some(release)), cx);
        }
        log::info!("updates: installing {} after relaunch", release.version);
        self.settings.update(cx, |s, _| s.save_now());
        let paused = self.downloads.update(cx, |d, cx| d.pause_for_update(cx));
        cx.spawn(async move |_, cx| {
            paused.await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    }
}

/// Aborts a tokio task when dropped (a dropped `JoinHandle` lets it run on).
struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn newer(a: &str, b: &str) -> bool {
    matches!((Version::parse(a), Version::parse(b)), (Some(a), Some(b)) if a > b)
}

fn failed(error: UpdateError, release: Option<Release>) -> UpdateState {
    UpdateState::Failed { error, release }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn client() -> Option<reqwest::Client> {
    // reqwest has no built-in crypto provider; a second install only means someone else did it
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    reqwest::Client::builder()
        .user_agent(AGENT)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .build()
        .inspect_err(|e| log::error!("updates: cannot build the http client: {e}"))
        .ok()
}

fn offline_or(error: &reqwest::Error, otherwise: UpdateError) -> UpdateError {
    match error.is_connect() || error.is_timeout() {
        true => UpdateError::Offline,
        false => otherwise,
    }
}

/// When GitHub takes requests again (unix ms), if it refused this one because the network used up
/// its share: 60 an hour for everyone behind one address.
fn limited(response: &reqwest::Response) -> Option<i64> {
    let number = |name: &str| -> Option<i64> {
        let value = response.headers().get(name)?;
        value.to_str().ok()?.parse().ok()
    };
    if !matches!(response.status().as_u16(), 403 | 429) {
        return None;
    }
    let reset =
        || number("x-ratelimit-reset").filter(|_| number("x-ratelimit-remaining") == Some(0));
    number("retry-after")
        .map(|s| s.saturating_mul(1000).saturating_add(now_ms()))
        .or_else(|| reset().map(|s| s.saturating_mul(1000)))
}

/// The newest release `channel` takes, with this platform's package and the checksums file.
async fn find(
    http: &reqwest::Client,
    url: &str,
    channel: UpdateChannel,
) -> Result<Option<Release>, UpdateError> {
    let response = http
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .and_then(|r| match limited(&r) {
            Some(until) => Ok(Err(UpdateError::Limited { until })),
            None => r.error_for_status().map(Ok),
        })
        .map_err(|e| {
            log::warn!("updates: cannot ask for releases: {e}");
            offline_or(&e, UpdateError::Check)
        })??;
    let list: Vec<Published> = response.json().await.map_err(|e| {
        log::warn!("updates: cannot read the release list: {e}");
        UpdateError::Check
    })?;
    let current = Version::parse(current_version()).ok_or(UpdateError::Check)?;
    let Some((published, _)) = pick(&list, channel, &current) else {
        return Ok(None);
    };
    let version = published.tag_name.trim_start_matches('v').to_string();
    let name = asset_name(&version, std::env::consts::OS, std::env::consts::ARCH);
    let named = |n: &str| published.assets.iter().find(|a| a.name == n).cloned();
    Ok(Some(Release {
        asset: name.as_deref().and_then(named),
        sums: named(SUMS).map(|a| a.browser_download_url),
        page: published.html_url.clone(),
        version,
    }))
}

/// Streams `asset` into `folder` while hashing it; keeps it only when the hash is the one
/// `SHA256SUMS.txt` lists (a missing or malformed line fails closed).
async fn fetch(
    http: &reqwest::Client,
    asset: &Asset,
    sums: &str,
    key: &str,
    folder: &Path,
    progress: &futures::channel::mpsc::UnboundedSender<(u64, Option<u64>)>,
) -> Result<(PathBuf, String), UpdateError> {
    let broke = |at: u64| {
        move |e: reqwest::Error| {
            log::warn!("updates: download broke off at {at} bytes: {e}");
            UpdateError::Download { at }
        }
    };
    let expected = listed_sum(http, sums, key, &asset.name).await?;
    let mut response = http
        .get(&asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(broke(0))?;
    let total = response
        .content_length()
        .or_else(|| (asset.size > 0).then_some(asset.size));
    let disk = |e: std::io::Error| {
        log::warn!("updates: cannot keep the download: {e}");
        UpdateError::Download { at: 0 }
    };
    std::fs::create_dir_all(folder).map_err(disk)?;
    let part = folder.join(format!("{}.part", asset.name));
    let mut file = std::fs::File::create(&part).map_err(disk)?;
    let (mut hasher, mut done) = (Sha256::new(), 0u64);
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                std::fs::remove_file(&part).ok();
                return Err(broke(done)(e));
            }
        };
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(disk)?;
        done += chunk.len() as u64;
        progress.unbounded_send((done, total)).ok();
    }
    drop(file);
    let got: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got != expected {
        log::warn!("updates: {} does not match its checksum", asset.name);
        std::fs::remove_file(&part).ok();
        return Err(UpdateError::Checksum);
    }
    let path = folder.join(&asset.name);
    std::fs::rename(&part, &path).map_err(disk)?;
    Ok((path, expected))
}

/// The checksum `SHA256SUMS.txt` at `sums` lists for `name`, once its signature (served at
/// `sums` + `.sig`) checks out under `key`. Fails closed: no signature, no checksum.
async fn listed_sum(
    http: &reqwest::Client,
    sums: &str,
    key: &str,
    name: &str,
) -> Result<String, UpdateError> {
    let read = |url: String| async move {
        let bytes = http
            .get(&url)
            .send()
            .await
            .and_then(|r| r.error_for_status())?
            .bytes()
            .await?;
        Ok::<_, reqwest::Error>(bytes)
    };
    // a missing file means an unverifiable release; anything else is the network
    let unread = |e: reqwest::Error| {
        log::warn!("updates: cannot read {SUMS} or its signature: {e}");
        match e.status() {
            Some(s) if s == reqwest::StatusCode::NOT_FOUND => UpdateError::Unverified,
            _ => offline_or(&e, UpdateError::Check),
        }
    };
    let listed = read(sums.to_string()).await.map_err(unread)?;
    let signature = read(format!("{sums}{SIGNATURE_SUFFIX}"))
        .await
        .map_err(unread)?;
    if !signed(&listed, &signature, key) {
        log::warn!("updates: {SUMS} is not signed by the ytdlpd release key");
        return Err(UpdateError::Unverified);
    }
    let listed = String::from_utf8_lossy(&listed);
    expected_sum(&listed, name).ok_or_else(|| {
        log::warn!("updates: {SUMS} lists no checksum for {name}");
        UpdateError::Unverified
    })
}

/// Whether the package at `path` still has the checksum it was verified with; a missing package
/// fails.
/// Blocking (~0.3 s for the 100 MB setup): Relaunch runs it on the io runtime; the quit path calls
/// it directly, as the windows are already gone and the update must be decided before exit.
fn intact(path: &Path, sum: Option<&str>) -> bool {
    let Some(sum) = sum else { return false };
    match std::fs::File::open(path).and_then(|mut f| hex_of(&mut f)) {
        Ok(got) => got == sum,
        Err(e) => {
            log::warn!("updates: cannot check the package again: {e}");
            false
        }
    }
}

/// The lower-case hex sha256 of everything `reader` yields.
fn hex_of(reader: &mut impl std::io::Read) -> std::io::Result<String> {
    let (mut hasher, mut buf) = (Sha256::new(), vec![0u8; 1 << 16]);
    loop {
        match reader.read(&mut buf)? {
            0 => break,
            n => hasher.update(&buf[..n]),
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
