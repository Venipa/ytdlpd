//! `Probes`: link previews, up to three at once, results keyed by URL.
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use domain::{Backend, EngineError, ErrorCode, ProbeOpts, ProbeResult};
use futures::FutureExt as _;
use futures::channel::oneshot;
use gpui::{Context, Task};

use crate::cookies::CookieFiles;

/// Parallel probes.
const PARALLEL: usize = 3;
/// A stuck probe is abandoned (dropped, not killed) after this long.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(45);

/// Where a URL's probe stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ProbeState {
    /// Waiting for a free slot or running.
    Loading,
    Ready(Arc<ProbeResult>),
    Failed(EngineError),
}

/// Who shows a link's preview. It is forgotten when nobody does any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// The card of the main window.
    Card,
    /// The drop shelf.
    Shelf,
}

/// Probe cache and queue.
pub struct Probes {
    backend: Arc<dyn Backend>,
    states: HashMap<String, ProbeState>,
    /// Who asked for each link and has not let go of it.
    readers: HashMap<String, Vec<Reader>>,
    /// Cookies the browser sent for a link of the card: in memory only, dropped with the link.
    once: HashMap<String, Arc<str>>,
    waiting: VecDeque<(String, ProbeOpts)>,
    running: HashMap<String, Task<()>>,
    /// Probes that hit the timeout (logged; the interpreter is not told).
    abandoned: usize,
    timeout: Duration,
    /// Set by [`Probes::with_cookies`]: the sets in `opts.cookies` are matched per link.
    cookie_files: Option<CookieFiles>,
    runs: u64,
}

impl Probes {
    /// Creates the entity state.
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self {
            backend,
            states: HashMap::new(),
            readers: HashMap::new(),
            once: HashMap::new(),
            waiting: VecDeque::new(),
            running: HashMap::new(),
            abandoned: 0,
            timeout: PROBE_TIMEOUT,
            cookie_files: None,
            runs: 0,
        }
    }

    /// Probes with only the cookies the sets in `ProbeOpts::cookies` have for each link.
    pub fn with_cookies(mut self, files: CookieFiles) -> Self {
        self.cookie_files = Some(files);
        self
    }

    /// Overrides the timeout (tests).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// State for `url`.
    pub fn get(&self, url: &str) -> Option<&ProbeState> {
        self.states.get(url)
    }

    /// Holds the browser's cookies for a link the card is about to read (`None`: it has none).
    pub fn set_once(&mut self, url: &str, cookies: Option<Arc<str>>) {
        match cookies {
            Some(cookies) => self.once.insert(url.to_string(), cookies),
            None => self.once.remove(url),
        };
    }

    /// The browser's cookies held for `url`.
    pub fn once(&self, url: &str) -> Option<Arc<str>> {
        self.once.get(url).cloned()
    }

    /// Drops them without forgetting the preview (the window closed).
    pub fn forget_once(&mut self, url: &str) {
        self.once.remove(url);
    }

    /// Probes abandoned after a timeout so far.
    pub fn abandoned(&self) -> usize {
        self.abandoned
    }

    /// Starts (or re-starts after a failure) a probe; a ready or loading URL is left alone. It
    /// stays until every `reader` of it called [`Self::remove`].
    pub fn request(&mut self, url: &str, opts: ProbeOpts, reader: Reader, cx: &mut Context<Self>) {
        let readers = self.readers.entry(url.to_string()).or_default();
        if !readers.contains(&reader) {
            readers.push(reader);
        }
        if matches!(
            self.states.get(url),
            Some(ProbeState::Loading | ProbeState::Ready(_))
        ) {
            return;
        }
        self.states.insert(url.to_string(), ProbeState::Loading);
        self.waiting.push_back((url.to_string(), opts));
        self.pump(cx);
        cx.notify();
    }

    /// `reader` lets go of a URL. The last one forgets it; a running probe is abandoned.
    pub fn remove(&mut self, url: &str, reader: Reader, cx: &mut Context<Self>) {
        // the browser sent them for the card
        if reader == Reader::Card {
            self.once.remove(url);
        }
        let Some(readers) = self.readers.get_mut(url) else {
            return;
        };
        readers.retain(|r| *r != reader);
        if !readers.is_empty() {
            return;
        }
        self.readers.remove(url);
        self.states.remove(url);
        self.waiting.retain(|(u, _)| u != url);
        if self.running.remove(url).is_some() {
            self.pump(cx);
        }
        cx.notify();
    }

    fn pump(&mut self, cx: &mut Context<Self>) {
        while self.running.len() < PARALLEL {
            let Some((url, mut opts)) = self.waiting.pop_front() else {
                break;
            };
            let backend = self.backend.clone();
            let files = self.cookie_files.clone();
            let once = self.once(&url);
            self.runs += 1;
            let run = format!("probe-{}", self.runs);
            let timeout = self.timeout;
            let (key, link) = (url.clone(), url.clone());
            let task = cx.spawn(async move |this, cx| {
                // dropping it removes the cookie file
                let run_file = match (files, opts.cookies.take()) {
                    (Some(files), c) if c.is_some() || once.is_some() => {
                        let link = link.clone();
                        let sets = c.map(|c| c.sets).unwrap_or_default();
                        let picked = cx
                            .background_executor()
                            .spawn(
                                async move { files.for_run(&sets, once.as_deref(), &link, &run) },
                            )
                            .await;
                        picked.map(|(file, _)| {
                            opts.cookies = Some(domain::CookiesSettings {
                                mode: domain::CookiesMode::File,
                                file: Some(file.path().to_string_lossy().into_owned()),
                                ..Default::default()
                            });
                            file
                        })
                    }
                    _ => None,
                };
                let mut probe = backend.probe(link, opts);
                if let Some(file) = run_file {
                    // The lookup runs on after a timeout or a removed link and may still use the
                    // file, so it is held until the lookup itself ends.
                    let (send, answer) = oneshot::channel();
                    cx.background_executor()
                        .spawn(async move {
                            let result = probe.await;
                            drop(file);
                            send.send(result).ok();
                        })
                        .detach();
                    probe = answer
                        .map(|a| {
                            a.unwrap_or_else(|_| {
                                Err(EngineError::new(
                                    ErrorCode::Unknown,
                                    "the link preview died",
                                ))
                            })
                        })
                        .boxed();
                }
                let timer = cx.background_executor().timer(timeout);
                let outcome = futures::select! {
                    result = probe.fuse() => Some(result),
                    _ = futures::FutureExt::fuse(timer) => None,
                };
                this.update(cx, |this, cx| this.finished(&key, outcome, cx))
                    .ok();
            });
            self.running.insert(url, task);
        }
    }

    fn finished(
        &mut self,
        url: &str,
        outcome: Option<Result<ProbeResult, EngineError>>,
        cx: &mut Context<Self>,
    ) {
        if self.running.remove(url).is_none() {
            return; // removed meanwhile
        }
        let state = match outcome {
            Some(Ok(result)) => ProbeState::Ready(Arc::new(result)),
            Some(Err(error)) => {
                log::warn!("probes: {url}: {} {}", error.code, error.message);
                ProbeState::Failed(error)
            }
            None => {
                self.abandoned += 1;
                log::warn!("probes: abandoned a probe after {:?}: {url}", self.timeout);
                ProbeState::Failed(EngineError::new(
                    ErrorCode::Network,
                    "the link preview timed out",
                ))
            }
        };
        self.states.insert(url.to_string(), state);
        self.pump(cx);
        cx.notify();
    }
}
