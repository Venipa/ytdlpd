//! The drop shelf without its window: what is held over it, what is read, the choices, what a drop
//! adds and how it ends. The view draws from [`Shelf`] and asks it for the target and the layout.
mod layout;
mod links;
mod place;

pub use layout::{
    BORDER, BUTTON, Choice, Edge, FOOTER, Frame, GAP, HEADER, LABEL, LINE, LIST_ROWS, Layout, PAD,
    ROW, SIDE, Section, SectionKind, Target, UNDER_BUTTONS, WIDTH, layout, place_bounds, target_at,
};
pub use links::{file_links, links};
pub use place::{Grip, Screen, ScreenMap, dragged, free_sides, nudged, screen_for};

use std::collections::HashSet;
use std::time::Duration;

use domain::{
    AudioFormat, DownloadId, DownloadStatus, ErrorCode, Preset, ProbeResult, ShelfAfter,
    VideoQuality,
};
use gpui::{App, Bounds, Context, Entity, Pixels, Point, Subscription, Task};

use crate::{AppState, Downloads, ProbeState, Probes};

/// Held this long, the link is read and the choices appear; the pointer out this long, the shelf goes.
pub const STEP: Duration = Duration::from_millis(250);
/// How long the confirmation stands.
pub const CONFIRM: Duration = Duration::from_secs(3);
/// A choice counts only once the pointer moved further than this since the choices appeared.
const REST: f32 = 8.0;

/// What the shelf is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// Nothing: there is no window.
    #[default]
    Hidden,
    /// The header alone: a drop takes the default.
    Offer,
    /// The header and the choices.
    Choices,
    /// What was added, with Undo ([`Shelf::done`]).
    Confirm,
    /// The list of what came through ([`Shelf::stayed`]).
    Stay,
}

/// What a drop did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// Nothing was added.
    Nothing,
    /// The link is on its way into the list.
    Added,
    /// Show this download's file in its folder.
    ShowInFolder(DownloadId),
}

/// What is known about the link.
#[derive(Debug, Clone, PartialEq)]
pub enum Info {
    /// Nothing is being read: not yet, or there are several links.
    NotRead,
    Reading,
    Read(Read),
    /// The reason, for the shared error texts; a drop adds nothing.
    Failed(ErrorCode),
}

/// What the lookup found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Read {
    pub title: Option<String>,
    pub uploader: Option<String>,
    pub duration_s: Option<f64>,
    pub thumbnail_url: Option<String>,
    /// How many videos a playlist link holds.
    pub videos: Option<usize>,
}

/// A download that already has the link's file.
#[derive(Debug, Clone, PartialEq)]
pub struct Have {
    pub id: DownloadId,
    /// The format label the row shows.
    pub format: Option<String>,
}

/// What the header shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// The first link.
    pub link: String,
    /// How many links are held.
    pub links: usize,
    /// What a drop on the header takes, after the video's qualities are known.
    pub default: Preset,
    pub info: Info,
    pub have: Option<Have>,
    /// The link is a video inside a list.
    pub in_list: bool,
    /// How many videos that list holds, once read.
    pub list_videos: Option<usize>,
}

/// One choice, in the order shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub choice: Choice,
    /// What it downloads: for a quality the video lacks, the next lower one.
    pub preset: Option<Preset>,
    pub dimmed: bool,
    pub is_default: bool,
    /// The file's size, when the lookup names it.
    pub size: Option<u64>,
    /// The videos of the whole list, once read.
    pub count: Option<usize>,
}

/// What the confirmation shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub title: Option<String>,
    pub link: String,
    /// `None` when a site rule may give each link its own.
    pub preset: Option<Preset>,
    /// Downloads added; for a list not read yet, the links.
    pub count: usize,
    /// Put aside: paused rows.
    pub later: bool,
    /// Share of one over all of them, `None` until one is stored.
    pub progress: Option<f64>,
}

/// One line of the list that stays.
#[derive(Debug, Clone, PartialEq)]
pub struct Came {
    pub id: DownloadId,
    pub title: Option<String>,
    pub url: String,
    pub status: DownloadStatus,
    pub progress: f64,
}

/// Links held over the shelf.
struct Held {
    links: Vec<String>,
    /// The choices; empty until [`STEP`] has passed.
    rows: Vec<Choice>,
    default: Preset,
    /// The address the video is read from.
    video: String,
    /// The list a video link sits in.
    list: Option<String>,
    /// The link is a list and nothing else.
    playlist: bool,
    have: Option<Have>,
    /// Lookups this shelf started, to drop when it leaves.
    reads: Vec<String>,
    _step: Task<()>,
}

/// A list still being read: its videos are added when it is.
struct Waiting {
    /// The link as dropped.
    link: String,
    list: String,
    preset: Option<Preset>,
    later: bool,
    batch: u64,
}

/// What the last drop added.
struct Batch {
    n: u64,
    links: Vec<String>,
    preset: Option<Preset>,
    later: bool,
    ids: Vec<DownloadId>,
}

/// The shelf's state.
pub struct Shelf {
    probes: Entity<Probes>,
    downloads: Entity<Downloads>,
    work: Bounds<Pixels>,
    held: Option<Held>,
    /// What shows while nothing is held: hidden, the confirmation or the list.
    after: Phase,
    /// The pointer, in screen coordinates.
    pointer: Option<Point<Pixels>>,
    /// Where it was when the choices appeared, until it has moved off.
    rest: Option<Point<Pixels>>,
    moved: bool,
    leaving: Option<Task<()>>,
    confirm: Option<Task<()>>,
    batch: Option<Batch>,
    batches: u64,
    /// Batches taken back: what is still on its way is removed when it arrives.
    undone: HashSet<u64>,
    waiting: Vec<Waiting>,
    /// What came through while the list stays.
    came: Vec<DownloadId>,
    /// Downloads being stored right now.
    storing: usize,
    _observe: [Subscription; 2],
}

/// The video's own address and its list's, for a YouTube link that names a list. Radio mixes
/// (`list=RD…`) have no list page and count as none.
fn youtube(link: &str) -> (String, Option<String>, bool) {
    let alone = || (link.to_string(), None, false);
    let Ok(mut url) = url::Url::parse(link) else {
        return alone();
    };
    let host = url.host_str().unwrap_or_default().to_string();
    let host = ["www.", "m.", "music."]
        .iter()
        .find_map(|p| host.strip_prefix(p))
        .unwrap_or(&host);
    if !matches!(host, "youtube.com" | "youtu.be") {
        return alone();
    }
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let value = |key: &str| pairs.iter().find(|p| p.0 == key).map(|p| p.1.clone());
    let Some(id) = value("list").filter(|id| !id.starts_with("RD")) else {
        return alone();
    };
    let Ok(mut list) = url::Url::parse("https://www.youtube.com/playlist") else {
        return alone();
    };
    list.query_pairs_mut().append_pair("list", &id);
    if url.path() == "/playlist" {
        return (link.to_string(), None, true);
    }
    if host != "youtu.be" && value("v").is_none() {
        return alone();
    }
    let kept: Vec<_> = pairs
        .iter()
        .filter(|p| !matches!(p.0.as_str(), "list" | "index" | "start_radio"))
        .collect();
    url.set_query(None);
    if !kept.is_empty() {
        url.query_pairs_mut().extend_pairs(kept);
    }
    (url.to_string(), Some(list.to_string()), false)
}

/// The tallest picture the lookup offers.
fn tallest(probe: &ProbeResult) -> Option<u32> {
    probe
        .formats
        .iter()
        .filter(|f| f.vcodec.as_deref() != Some("none"))
        .filter_map(|f| f.height)
        .max()
}

fn height(q: VideoQuality) -> Option<u32> {
    q.as_str().parse().ok()
}

/// `preset`, or for a quality the video does not reach the next lower one it does.
fn lowered(preset: Preset, probe: Option<&ProbeResult>) -> (Preset, bool) {
    let Preset::Video(q) = preset else {
        return (preset, false);
    };
    let (Some(wanted), Some(most)) = (height(q), probe.and_then(tallest)) else {
        return (preset, false);
    };
    // declared from the best down
    let lower = VideoQuality::ALL
        .iter()
        .copied()
        .find(|q| height(*q).is_some_and(|h| h < wanted && h <= most));
    match lower {
        Some(lower) if most < wanted => (Preset::Video(lower), true),
        _ => (preset, false),
    }
}

/// The size of what `preset` picks, when the lookup names one for every part.
// shortcut: the largest matching format, not yt-dlp's own pick; ask the engine if they differ much
fn size_of(preset: Preset, probe: &ProbeResult) -> Option<u64> {
    let silent = |c: &Option<String>| c.as_deref().is_none_or(|c| c == "none");
    let audio = probe
        .formats
        .iter()
        .filter(|f| silent(&f.vcodec) && !silent(&f.acodec));
    match preset {
        Preset::Video(q) => {
            let most = height(q).unwrap_or(u32::MAX);
            let video = probe
                .formats
                .iter()
                .filter(|f| !(f.vcodec.as_deref() == Some("none")))
                .filter(|f| f.height.is_some_and(|h| h <= most))
                .max_by_key(|f| (f.height, f.filesize))?;
            let sound = match silent(&video.acodec) {
                true => audio.max_by_key(|f| f.filesize).and_then(|f| f.filesize),
                false => None,
            };
            Some(video.filesize? + sound.unwrap_or(0))
        }
        Preset::Audio(AudioFormat::M4a) => {
            audio
                .filter(|f| f.ext.as_deref() == Some("m4a"))
                .max_by_key(|f| f.filesize)?
                .filesize
        }
        Preset::Audio(AudioFormat::Best) => audio.max_by_key(|f| f.filesize)?.filesize,
        // converted: the size is not known before
        _ => None,
    }
}

/// The rows for these links, decided by what is known without reading.
fn choices(default: Preset, list: bool, have: bool) -> Vec<Choice> {
    use AudioFormat as A;
    use VideoQuality as V;
    let video = [V::Best, V::P2160, V::P1440, V::P1080, V::P720, V::P480]
        .into_iter()
        .filter(|q| !matches!(q, V::P2160 | V::P1440) || default == Preset::Video(*q))
        .map(Preset::Video);
    let audio = [A::Best, A::Mp3, A::M4a, A::Opus]
        .into_iter()
        .filter(|a| *a != A::Opus || default == Preset::Audio(*a))
        .map(Preset::Audio);
    let mut rows: Vec<Choice> = video.chain(audio).map(Choice::Preset).collect();
    rows.extend(list.then_some(Choice::WholeList));
    rows.extend(have.then_some(Choice::ShowInFolder));
    rows.push(Choice::Later);
    rows
}

impl Shelf {
    pub fn new(
        probes: &Entity<Probes>,
        downloads: &Entity<Downloads>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = [
            cx.observe(probes, |this, _, cx| {
                this.lists(cx);
                cx.notify();
            }),
            cx.observe(downloads, |this, _, cx| {
                this.settle(cx);
                cx.notify();
            }),
        ];
        Self {
            probes: probes.clone(),
            downloads: downloads.clone(),
            work: Bounds::default(),
            held: None,
            after: Phase::Hidden,
            pointer: None,
            rest: None,
            moved: false,
            leaving: None,
            confirm: None,
            batch: None,
            batches: 0,
            undone: HashSet::new(),
            waiting: Vec::new(),
            came: Vec::new(),
            storing: 0,
            _observe: observe,
        }
    }

    pub fn phase(&self) -> Phase {
        match &self.held {
            None => self.after,
            Some(held) if held.rows.is_empty() => Phase::Offer,
            Some(_) => Phase::Choices,
        }
    }

    /// The work area of the screen the shelf stands on, in logical screen coordinates.
    pub fn set_screen(&mut self, work: Bounds<Pixels>) {
        self.work = work;
    }

    /// Links are over the shelf ([`links`], [`file_links`]). `false`: there is nothing to show,
    /// no window. The same links again keep what is already there.
    pub fn offer(&mut self, urls: Vec<String>, cx: &mut Context<Self>) -> bool {
        let app = AppState::global(cx);
        if urls.is_empty() || !app.settings.read(cx).get().shelf.on {
            return false;
        }
        self.leaving = None;
        if self.held.as_ref().is_some_and(|h| h.links == urls) {
            return true;
        }
        self.forget(cx);
        self.confirm = None;
        let one = (urls.len() == 1).then(|| urls[0].as_str());
        let default = match one {
            Some(url) => app.default_preset(url, cx),
            None => app.default_preset("", cx),
        };
        let default = match default {
            Preset::Custom => Preset::DEFAULT,
            preset => preset,
        };
        let (video, list, playlist) = match one {
            Some(url) => youtube(url),
            None => (String::new(), None, false),
        };
        let have = one.and_then(|url| {
            let rows = self.downloads.read(cx).rows();
            rows.iter()
                .find(|r| r.url == url && r.status == DownloadStatus::Completed && !r.file_missing)
                .map(|r| Have {
                    id: r.id,
                    format: r.format_label.clone(),
                })
        });
        let step = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STEP).await;
            this.update(cx, |this, cx| this.read(cx)).ok();
        });
        self.held = Some(Held {
            links: urls,
            rows: Vec::new(),
            default,
            video,
            list,
            playlist,
            have,
            reads: Vec::new(),
            _step: step,
        });
        self.pointer = None;
        self.rest = None;
        self.moved = false;
        cx.notify();
        true
    }

    /// The 250 ms step: the choices appear and the link is read.
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.held.as_mut() else {
            return;
        };
        held.rows = choices(held.default, held.list.is_some(), held.have.is_some());
        self.rest = self.pointer;
        self.moved = false;
        if held.links.len() == 1 {
            let urls: Vec<String> = std::iter::once(held.video.clone())
                .chain(held.list.clone())
                .collect();
            for url in urls {
                if self.lookup(&url, cx)
                    && let Some(held) = self.held.as_mut()
                {
                    held.reads.push(url);
                }
            }
        }
        cx.notify();
    }

    /// Starts reading `url` unless somebody already did; `true` when this call did.
    fn lookup(&self, url: &str, cx: &mut Context<Self>) -> bool {
        let opts = AppState::global(cx).probe_opts(cx);
        self.probes.update(cx, |p, cx| {
            if matches!(p.get(url), Some(ProbeState::Loading | ProbeState::Ready(_))) {
                return false;
            }
            p.request(url, opts, cx);
            true
        })
    }

    /// Lets go of the held links and the lookups started for them.
    fn forget(&mut self, cx: &mut Context<Self>) {
        let Some(held) = self.held.take() else {
            return;
        };
        for url in held.reads {
            if !self.waiting.iter().any(|w| w.list == url) {
                self.probes.update(cx, |p, cx| p.remove(&url, cx));
            }
        }
    }

    pub fn pointer_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(held) = &self.held else {
            return;
        };
        let before = self.target(cx);
        let shown = !held.rows.is_empty();
        self.leaving = None;
        self.pointer = Some(at);
        if shown && !self.moved {
            match self.rest {
                None => self.rest = Some(at),
                Some(rest) => {
                    let (dx, dy) = (f32::from(at.x - rest.x), f32::from(at.y - rest.y));
                    self.moved = dx.hypot(dy) > REST;
                }
            }
        }
        if before != self.target(cx) {
            cx.notify();
        }
    }

    /// The pointer is out of the window: the shelf goes after [`STEP`] unless it comes back.
    pub fn pointer_left(&mut self, cx: &mut Context<Self>) {
        if self.held.is_none() {
            return;
        }
        self.leaving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STEP).await;
            this.update(cx, |this, cx| this.cancel(cx)).ok();
        }));
    }

    /// Esc, a cancelled drag, or the pointer stayed out: the link is forgotten.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.leaving = None;
        if self.held.is_none() {
            return;
        }
        self.forget(cx);
        // a confirmation that was interrupted does not come back, the list does
        if self.after == Phase::Confirm {
            self.after = Phase::Hidden;
        }
        self.settle(cx);
        cx.notify();
    }

    /// The window and what stands in it, `None` while hidden.
    pub fn layout(&self, cx: &App) -> Option<Layout> {
        let shelf = &AppState::global(cx).settings.read(cx).get().shelf;
        let (rows, ending): (&[Choice], Option<f32>) = match (&self.held, self.after) {
            (Some(held), _) => (&held.rows, None),
            (None, Phase::Confirm) => (&[], Some(FOOTER)),
            (None, Phase::Stay) => {
                let lines = self.came.len().clamp(1, LIST_ROWS);
                (&[], Some(lines as f32 * ROW + FOOTER))
            }
            _ => return None,
        };
        Some(layout::layout(Frame {
            work: self.work,
            place: &shelf.place,
            choices: shelf.choices,
            rows,
            ending,
        }))
    }

    /// What a drop would do at the last pointer position: the highlight.
    pub fn target(&self, cx: &App) -> Target {
        let resting = !self.moved;
        match (&self.held, self.pointer, self.layout(cx)) {
            (Some(held), Some(at), Some(layout)) if !held.rows.is_empty() && !resting => {
                target_at(&layout, at - layout.window.origin)
            }
            _ => Target::Default,
        }
    }

    fn state<'a>(&self, url: &str, cx: &'a App) -> Option<&'a ProbeState> {
        self.probes.read(cx).get(url)
    }

    /// What the lookup of the held video says.
    fn info(&self, held: &Held, cx: &App) -> Info {
        if held.links.len() > 1 || held.rows.is_empty() {
            return Info::NotRead;
        }
        match self.state(&held.video, cx) {
            None | Some(ProbeState::Loading) => Info::Reading,
            Some(ProbeState::Failed(e)) => Info::Failed(e.code),
            Some(ProbeState::Ready(p)) => Info::Read(Read {
                title: p.title.clone(),
                uploader: p.uploader.clone(),
                duration_s: p.duration_s,
                thumbnail_url: p.thumbnail_url.clone(),
                videos: p.entries.as_ref().map(Vec::len),
            }),
        }
    }

    fn probe<'a>(&self, held: &Held, cx: &'a App) -> Option<&'a ProbeResult> {
        match (held.links.len(), self.state(&held.video, cx)) {
            (1, Some(ProbeState::Ready(p))) => Some(p),
            _ => None,
        }
    }

    fn list_videos(&self, held: &Held, cx: &App) -> Option<usize> {
        match self.state(held.list.as_deref()?, cx) {
            Some(ProbeState::Ready(p)) => p.entries.as_ref().map(Vec::len),
            _ => None,
        }
    }

    /// The header, `None` while nothing is held.
    pub fn header(&self, cx: &App) -> Option<Header> {
        let held = self.held.as_ref()?;
        Some(Header {
            link: held.links[0].clone(),
            links: held.links.len(),
            default: lowered(held.default, self.probe(held, cx)).0,
            info: self.info(held, cx),
            have: held.have.clone(),
            in_list: held.list.is_some(),
            list_videos: self.list_videos(held, cx),
        })
    }

    /// The choices in their order; empty before [`STEP`].
    pub fn rows(&self, cx: &App) -> Vec<Row> {
        let Some(held) = &self.held else {
            return Vec::new();
        };
        let probe = self.probe(held, cx);
        let failed = matches!(self.info(held, cx), Info::Failed(_));
        held.rows
            .iter()
            .map(|&choice| {
                let mut row = Row {
                    choice,
                    preset: None,
                    dimmed: failed && choice != Choice::ShowInFolder,
                    is_default: choice == Choice::Preset(held.default),
                    size: None,
                    count: None,
                };
                if let Choice::Preset(wanted) = choice {
                    let (preset, lower) = lowered(wanted, probe);
                    row.preset = Some(preset);
                    row.dimmed |= lower;
                    row.size = probe.and_then(|p| size_of(preset, p));
                }
                if choice == Choice::WholeList {
                    row.count = self.list_videos(held, cx);
                }
                row
            })
            .collect()
    }

    /// The drop, at its own position.
    pub fn drop_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> Dropped {
        if self.held.is_none() {
            return Dropped::Nothing;
        }
        self.pointer_moved(at, cx);
        let target = self.target(cx);
        if let (Target::Choice(Choice::ShowInFolder), Some(have)) =
            (target, self.held.as_ref().and_then(|h| h.have.clone()))
        {
            self.cancel(cx);
            return Dropped::ShowInFolder(have.id);
        }
        let app = AppState::global(cx);
        let Some(held) = &self.held else {
            return Dropped::Nothing;
        };
        if matches!(self.info(held, cx), Info::Failed(_)) || !app.downloads.read(cx).loaded() {
            self.cancel(cx);
            return Dropped::Nothing;
        }
        let (chosen, later, whole) = match target {
            Target::Choice(Choice::Preset(preset)) => {
                (Some(lowered(preset, self.probe(held, cx)).0), false, false)
            }
            Target::Choice(Choice::Later) => (None, true, false),
            Target::Choice(Choice::WholeList) => (None, false, true),
            _ => (None, false, false),
        };
        let links = held.links.clone();
        let (video, playlist) = (held.video.clone(), held.playlist);
        let probe = self.probe(held, cx).cloned();
        // known from the address, or since the read
        let playlist = playlist || probe.as_ref().is_some_and(ProbeResult::is_playlist);
        let list = match (whole, playlist) {
            (true, _) => held.list.clone(),
            (false, true) => Some(video),
            _ => None,
        };
        let preset_for = |link: &str, cx: &App| match chosen {
            Some(preset) => preset,
            None => lowered(app.default_preset(link, cx), probe.as_ref()).0,
        };

        // of several, those with a row that has not failed add none
        let fresh: Vec<String> = match links.len() {
            1 => links.clone(),
            _ => {
                let rows = app.downloads.read(cx).rows();
                let kept = [DownloadStatus::Failed, DownloadStatus::Cancelled];
                links
                    .iter()
                    .filter(|l| {
                        !rows
                            .iter()
                            .any(|r| &&r.url == l && !kept.contains(&r.status))
                    })
                    .cloned()
                    .collect()
            }
        };
        if fresh.is_empty() {
            self.cancel(cx);
            return Dropped::Nothing;
        }
        self.batches += 1;
        let batch = self.batches;
        let settings = app.settings.read(cx).get();
        let after = settings.shelf.after;
        self.batch = Some(Batch {
            n: batch,
            links: fresh.clone(),
            preset: match links.as_slice() {
                [link] => Some(preset_for(link, cx)),
                _ => chosen,
            },
            later,
            ids: Vec::new(),
        });

        if let Some(list) = list {
            self.waiting.push(Waiting {
                link: links[0].clone(),
                list: list.clone(),
                preset: chosen,
                later,
                batch,
            });
            // a lookup already running or done is left as it is
            self.lookup(&list, cx);
        } else if let [link] = links.as_slice() {
            // while the link is still on its way, it gets no second row
            match self.unfinished(link, cx) {
                Some(id) => {
                    if !self.came.contains(&id) {
                        self.came.push(id);
                    }
                }
                None => {
                    let preset = preset_for(link, cx);
                    self.add(link, preset, None, probe.as_ref(), later, batch, cx);
                }
            }
        } else {
            for link in &fresh {
                let preset = preset_for(link, cx);
                self.add(link, preset, None, None, later, batch, cx);
            }
        }

        self.forget(cx);
        self.pointer = None;
        self.after = match after {
            ShelfAfter::Confirm => Phase::Confirm,
            ShelfAfter::Leave => Phase::Hidden,
            ShelfAfter::Stay => Phase::Stay,
        };
        if after != ShelfAfter::Stay {
            self.came.clear();
        }
        if after == ShelfAfter::Confirm {
            self.hold(false, cx);
        }
        self.lists(cx);
        cx.notify();
        Dropped::Added
    }

    fn unfinished(&self, link: &str, cx: &App) -> Option<DownloadId> {
        let rows = self.downloads.read(cx).rows();
        rows.iter()
            .find(|r| r.url == link && !r.status.is_terminal())
            .map(|r| r.id)
    }

    /// Adds one download and notes its id once it is stored.
    #[allow(clippy::too_many_arguments)] // `enqueue_job`'s own list
    fn add(
        &mut self,
        url: &str,
        preset: Preset,
        playlist_index: Option<u32>,
        probe: Option<&ProbeResult>,
        later: bool,
        batch: u64,
        cx: &mut Context<Self>,
    ) {
        let app = AppState::global(cx);
        let stored = app.shelf_job(url, preset, playlist_index, probe, later, cx);
        self.storing += 1;
        cx.spawn(async move |this, cx| {
            let stored = stored.await;
            this.update(cx, |this, cx| {
                this.storing -= 1;
                match stored {
                    Ok(id) if this.undone.contains(&batch) => this.remove(id, cx),
                    Ok(id) => {
                        if let Some(b) = this.batch.as_mut().filter(|b| b.n == batch) {
                            b.ids.push(id);
                        }
                        if this.after == Phase::Stay {
                            this.came.push(id);
                        }
                    }
                    Err(e) => log::warn!("shelf: cannot add a download: {e:#}"),
                }
                this.settle(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Adds the videos of every list that has been read by now.
    fn lists(&mut self, cx: &mut Context<Self>) {
        // the card may have dropped the lookup with its own link: ask again
        let gone: Vec<String> = self
            .waiting
            .iter()
            .filter(|w| self.state(&w.list, cx).is_none())
            .map(|w| w.list.clone())
            .collect();
        for list in gone {
            self.lookup(&list, cx);
        }
        let mut ready = Vec::new();
        let probes = self.probes.read(cx);
        self.waiting.retain_mut(|w| {
            let result = match probes.get(&w.list) {
                Some(ProbeState::Ready(p)) => Some(p.clone()),
                Some(ProbeState::Failed(_)) => None,
                _ => return true,
            };
            ready.push((
                Waiting {
                    link: std::mem::take(&mut w.link),
                    list: std::mem::take(&mut w.list),
                    ..*w
                },
                result,
            ));
            false
        });
        for (waiting, result) in ready {
            let app = AppState::global(cx);
            let entries = result.as_ref().and_then(|p| p.entries.as_ref());
            let preset = match waiting.preset {
                Some(preset) => preset,
                None => app.default_preset(&waiting.link, cx),
            };
            match entries.filter(|e| !e.is_empty()) {
                Some(entries) => {
                    for entry in entries {
                        let stub = ProbeResult {
                            url: entry.url.clone(),
                            webpage_url: Some(entry.url.clone()),
                            id: entry.id.clone(),
                            title: entry.title.clone(),
                            duration_s: entry.duration_s,
                            thumbnail_url: entry.thumbnail_url.clone(),
                            ..Default::default()
                        };
                        let index = Some(entry.index);
                        let (later, batch) = (waiting.later, waiting.batch);
                        self.add(&waiting.list, preset, index, Some(&stub), later, batch, cx);
                    }
                }
                // the link itself goes into the list, where its error can be seen
                None => {
                    let (link, later, batch) = (&waiting.link, waiting.later, waiting.batch);
                    self.add(link, preset, None, None, later, batch, cx);
                }
            }
        }
    }

    fn remove(&self, id: DownloadId, cx: &mut Context<Self>) {
        self.downloads.update(cx, |d, cx| {
            if d.get(id).is_some_and(|r| !r.status.is_terminal()) {
                d.cancel(id, cx);
            }
            d.delete(id, cx);
        });
    }

    /// Hides a list in which everything has ended.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.after != Phase::Stay || self.storing > 0 || !self.waiting.is_empty() {
            return;
        }
        let downloads = self.downloads.read(cx);
        let running = self.came.iter().any(|&id| {
            downloads
                .get(id)
                .is_some_and(|r| !r.status.is_terminal() && r.status != DownloadStatus::Paused)
        });
        if !running {
            self.after = Phase::Hidden;
            self.came.clear();
            cx.notify();
        }
    }

    /// What the confirmation shows.
    pub fn done(&self, cx: &App) -> Option<Done> {
        let batch = self
            .batch
            .as_ref()
            .filter(|_| self.phase() == Phase::Confirm)?;
        let downloads = self.downloads.read(cx);
        let rows: Vec<_> = batch
            .ids
            .iter()
            .filter_map(|&id| downloads.get(id))
            .collect();
        Some(Done {
            title: rows.first().and_then(|r| r.title.clone()),
            link: batch.links[0].clone(),
            preset: batch.preset,
            count: rows.len().max(batch.links.len()),
            later: batch.later,
            progress: (!rows.is_empty())
                .then(|| rows.iter().map(|r| r.progress).sum::<f64>() / rows.len() as f64),
        })
    }

    /// The lines of the list that stays, oldest first.
    pub fn stayed(&self, cx: &App) -> Vec<Came> {
        let downloads = self.downloads.read(cx);
        self.came
            .iter()
            .filter_map(|&id| downloads.get(id))
            .map(|r| Came {
                id: r.id,
                title: r.title.clone(),
                url: r.url.clone(),
                status: r.status,
                progress: r.progress,
            })
            .collect()
    }

    /// The pointer rests on the confirmation (`true`) or left it: the 3 seconds start again.
    pub fn hold(&mut self, on: bool, cx: &mut Context<Self>) {
        self.confirm = (!on && self.after == Phase::Confirm).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CONFIRM).await;
                this.update(cx, |this, cx| {
                    if this.after == Phase::Confirm {
                        this.after = Phase::Hidden;
                        cx.notify();
                    }
                })
                .ok();
            })
        });
    }

    /// Takes back what the last drop added. A file that was already finished stays on disk.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(batch) = self.batch.take() else {
            return;
        };
        self.undone.insert(batch.n);
        self.waiting.retain(|w| w.batch != batch.n);
        for id in batch.ids {
            self.remove(id, cx);
        }
        self.after = Phase::Hidden;
        self.confirm = None;
        cx.notify();
    }

    /// The close button of an ending.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.after = Phase::Hidden;
        self.confirm = None;
        self.came.clear();
        cx.notify();
    }
}
