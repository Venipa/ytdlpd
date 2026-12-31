//! The drop shelf's state: what is read and when, what a drop adds, and how it ends.
use std::sync::Arc;
use std::time::Duration;

use domain::{
    AudioFormat, Backend, DownloadStatus, EngineError, FormatInfo, JobEvent, JobHandle, JobSpec,
    MatchKind, PlaylistEntry, Preset, ProbeOpts, ProbeResult, ShelfAfter, SiteRule, VideoQuality,
};
use domain::{ClipAction, CopiedShow, CopiedTrigger, ShelfChoices};
use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use gpui::{Bounds, Pixels, Point, TestAppContext, point, px, size};
use state::shelf::{Choice, Clip, Dropped, Info, Known, Phase, Row, Target, target_at};
use state::{AppState, FakeBackend, FakeTools, InitArgs, Reader};

const LINK: &str = "https://a.example/watch?v=1";
const P720: Preset = Preset::Video(VideoQuality::P720);
const P1080: Preset = Preset::Video(VideoQuality::P1080);
const BEST: Preset = Preset::Video(VideoQuality::Best);
const MP3: Preset = Preset::Audio(AudioFormat::Mp3);

/// Where a lookup's answer goes.
type Answer = oneshot::Sender<Result<ProbeResult, EngineError>>;

/// Downloads run on the fake; lookups are answered by the test.
#[derive(Clone)]
struct Manual {
    jobs: FakeBackend,
    probes: Arc<std::sync::Mutex<Vec<(String, Answer)>>>,
}

type Started = BoxFuture<'static, Result<(JobHandle, BoxStream<'static, JobEvent>), EngineError>>;

impl Backend for Manual {
    fn start(&self, id: domain::DownloadId, spec: JobSpec) -> Started {
        self.jobs.start(id, spec)
    }
    fn kill(&self, handle: JobHandle) -> BoxFuture<'static, ()> {
        self.jobs.kill(handle)
    }
    fn probe(
        &self,
        url: String,
        _: ProbeOpts,
    ) -> BoxFuture<'static, Result<ProbeResult, EngineError>> {
        let (send, answer) = oneshot::channel();
        self.probes.lock().unwrap().push((url, send));
        answer.map(|a| a.expect("answered")).boxed()
    }
}

struct Rig {
    app: AppState,
    backend: Manual,
    _dir: tempfile::TempDir,
}

fn settle(cx: &mut TestAppContext, what: &str, mut cond: impl FnMut(&mut TestAppContext) -> bool) {
    // 30 s: a slow disk needs seconds for a fresh database
    for _ in 0..6000 {
        cx.run_until_parked();
        if cond(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for: {what}");
}

fn rig(cx: &mut TestAppContext) -> Rig {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let backend = Manual {
        jobs: FakeBackend::manual(),
        probes: Default::default(),
    };
    let args = InitArgs {
        data_dir: Some(dir.path().to_path_buf()),
        tools: Some(Arc::new(FakeTools::new(None, false))),
        backend: Some(Arc::new(backend.clone())),
        ..Default::default()
    };
    let app = cx.update(|cx| state::init(args, cx).unwrap());
    settle(cx, "load", |cx| {
        cx.update(|cx| app.downloads.read(cx).loaded())
    });
    app.settings.update(cx, |s, cx| {
        s.update(
            |s| {
                s.last_preset = "video:1080".into();
                s.shelf.on = true;
            },
            cx,
        )
    });
    Rig {
        app,
        backend,
        _dir: dir,
    }
}

fn work() -> Bounds<Pixels> {
    Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1040.)))
}

impl Rig {
    fn offer(&self, cx: &mut TestAppContext, urls: &[&str]) -> bool {
        let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
        self.app.shelf.update(cx, |s, cx| {
            s.set_screen(work());
            s.offer(urls, cx)
        })
    }

    /// Holds the link over the shelf until the choices are there.
    fn held(&self, cx: &mut TestAppContext, urls: &[&str]) {
        assert!(self.offer(cx, urls));
        let at = self.header_point(cx);
        self.pointer(cx, at);
        self.wait(cx, 250);
    }

    fn wait(&self, cx: &mut TestAppContext, ms: u64) {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    }

    fn pointer(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        self.app.shelf.update(cx, |s, cx| s.pointer_moved(at, cx));
    }

    fn header_point(&self, cx: &mut TestAppContext) -> Point<Pixels> {
        self.app.shelf.update(cx, |s, cx| {
            let l = s.layout(cx).expect("a layout");
            l.window.origin + l.header.center()
        })
    }

    fn point_of(&self, cx: &mut TestAppContext, choice: Choice) -> Point<Pixels> {
        self.app.shelf.update(cx, |s, cx| {
            let l = s.layout(cx).expect("a layout");
            let cell = l.cells.iter().find(|c| c.0 == choice).expect("the choice");
            l.window.origin + cell.1.center()
        })
    }

    fn drop_at(&self, cx: &mut TestAppContext, at: Point<Pixels>) -> Dropped {
        self.app.shelf.update(cx, |s, cx| s.drop_at(at, cx))
    }

    fn drop_on(&self, cx: &mut TestAppContext, choice: Choice) -> Dropped {
        let at = self.point_of(cx, choice);
        self.drop_at(cx, at)
    }

    fn drop_default(&self, cx: &mut TestAppContext) -> Dropped {
        let at = self.header_point(cx);
        self.drop_at(cx, at)
    }

    fn phase(&self, cx: &mut TestAppContext) -> Phase {
        self.app.shelf.read_with(cx, |s, _| s.phase())
    }

    fn rows(&self, cx: &mut TestAppContext) -> Vec<Row> {
        self.app.shelf.update(cx, |s, cx| s.rows(cx))
    }

    fn probed(&self) -> Vec<String> {
        self.backend
            .probes
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.0.clone())
            .collect()
    }

    fn answer(&self, cx: &mut TestAppContext, url: &str, result: Result<ProbeResult, EngineError>) {
        let send = {
            let mut probes = self.backend.probes.lock().unwrap();
            let at = probes.iter().position(|p| p.0 == url).expect("a lookup");
            probes.remove(at).1
        };
        send.send(result).ok();
        cx.run_until_parked();
    }

    /// `(url, preset, status)` of every row, oldest first.
    fn downloads(&self, cx: &mut TestAppContext) -> Vec<(String, String, DownloadStatus)> {
        self.app.downloads.read_with(cx, |d, _| {
            let mut rows: Vec<_> = d.rows().to_vec();
            rows.sort_by_key(|r| r.id);
            rows.into_iter()
                .map(|r| (r.url, r.preset, r.status))
                .collect()
        })
    }

    fn added(&self, cx: &mut TestAppContext, n: usize) -> Vec<(String, String, DownloadStatus)> {
        settle(cx, "rows stored", |cx| self.downloads(cx).len() >= n);
        let rows = self.downloads(cx);
        assert_eq!(rows.len(), n, "{rows:?}");
        rows
    }

    /// The link is put into the main window.
    fn card_reads(&self, cx: &mut TestAppContext, url: &str) {
        let opts = cx.update(|cx| self.app.probe_opts(cx));
        self.app
            .probes
            .update(cx, |p, cx| p.request(url, opts, Reader::Card, cx));
    }

    fn card_leaves(&self, cx: &mut TestAppContext, url: &str) {
        self.app
            .probes
            .update(cx, |p, cx| p.remove(url, Reader::Card, cx));
    }

    fn set_after(&self, cx: &mut TestAppContext, after: ShelfAfter) {
        self.app
            .settings
            .update(cx, |s, cx| s.update(|s| s.shelf.after = after, cx));
    }
}

fn video(height: u32) -> ProbeResult {
    ProbeResult {
        title: Some("Small tools".into()),
        uploader: Some("Evening Talks".into()),
        formats: vec![FormatInfo {
            id: "v".into(),
            vcodec: Some("avc1".into()),
            acodec: Some("aac".into()),
            height: Some(height),
            filesize: Some(1000),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn list(n: u32) -> ProbeResult {
    ProbeResult {
        title: Some("A list".into()),
        entries: Some(
            (1..=n)
                .map(|index| PlaylistEntry {
                    index,
                    id: Some(format!("e{index}")),
                    url: format!("https://youtube.com/watch?v=e{index}"),
                    title: Some(format!("Entry {index}")),
                    duration_s: None,
                    thumbnail_url: None,
                })
                .collect(),
        ),
        ..Default::default()
    }
}

#[gpui::test]
fn a_drop_at_once_takes_the_default(cx: &mut TestAppContext) {
    let rig = rig(cx);
    assert!(rig.offer(cx, &[LINK]));
    assert_eq!(rig.phase(cx), Phase::Offer);
    assert!(rig.rows(cx).is_empty());
    assert_eq!(rig.drop_default(cx), Dropped::Added);
    let rows = rig.added(cx, 1);
    assert_eq!(
        (rows[0].0.as_str(), rows[0].1.as_str()),
        (LINK, "video:1080")
    );
    assert_eq!(rig.phase(cx), Phase::Confirm);
    assert!(rig.probed().is_empty(), "nothing was read");
}

#[gpui::test]
fn nothing_is_read_before_250_ms(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.offer(cx, &[LINK]);
    rig.wait(cx, 249);
    assert!(rig.probed().is_empty() && rig.rows(cx).is_empty());
    rig.wait(cx, 1);
    assert_eq!(rig.probed(), [LINK]);
    assert_eq!(rig.phase(cx), Phase::Choices);
    let choices: Vec<Choice> = rig.rows(cx).iter().map(|r| r.choice).collect();
    let v = |q| Choice::Preset(Preset::Video(q));
    let a = |a| Choice::Preset(Preset::Audio(a));
    use VideoQuality as V;
    assert_eq!(
        choices,
        [
            v(V::Best),
            v(V::P1080),
            v(V::P720),
            v(V::P480),
            a(AudioFormat::Best),
            a(AudioFormat::Mp3),
            a(AudioFormat::M4a),
            Choice::Later,
        ]
    );
    let info = rig.app.shelf.update(cx, |s, cx| s.header(cx).unwrap().info);
    assert_eq!(info, Info::Reading);
}

#[gpui::test]
fn leaving_drops_the_read_and_forgets_the_link(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.held(cx, &[LINK]);
    let reading =
        |cx: &mut TestAppContext| rig.app.probes.read_with(cx, |p, _| p.get(LINK).is_some());
    assert!(reading(cx));
    rig.app.shelf.update(cx, |s, cx| s.pointer_left(cx));
    rig.wait(cx, 100);
    // back in time: nothing changes
    let at = rig.header_point(cx);
    rig.pointer(cx, at);
    rig.wait(cx, 400);
    assert_eq!(rig.phase(cx), Phase::Choices);
    rig.app.shelf.update(cx, |s, cx| s.pointer_left(cx));
    rig.wait(cx, 250);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    assert!(!reading(cx));
    assert_eq!(rig.drop_at(cx, at), Dropped::Nothing);
    // leaving before the step: no read at all
    rig.offer(cx, &["https://b.example/x"]);
    rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
    rig.wait(cx, 1000);
    assert_eq!(rig.probed(), [LINK]);
    assert!(rig.downloads(cx).is_empty());
}

#[gpui::test]
fn a_lookup_the_card_started_is_left_to_the_card(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.card_reads(cx, LINK);
    rig.held(cx, &[LINK]);
    rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
    assert!(rig.app.probes.read_with(cx, |p, _| p.get(LINK).is_some()));
}

#[gpui::test]
fn a_resting_pointer_picks_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.offer(cx, &[LINK]);
    rig.wait(cx, 250);
    // the pointer is first seen on a row, and has to move more than 8 px from there
    let at = rig.point_of(cx, Choice::Preset(P720));
    let target = |cx: &mut TestAppContext| rig.app.shelf.update(cx, |s, cx| s.target(cx));
    rig.pointer(cx, at);
    assert_eq!(target(cx), Target::Default);
    rig.pointer(cx, at + point(px(8.), px(0.)));
    assert_eq!(target(cx), Target::Default);
    rig.pointer(cx, at + point(px(9.), px(0.)));
    assert_eq!(target(cx), Target::Choice(Choice::Preset(P720)));
    // back to where it rested: it counts now
    rig.pointer(cx, at);
    assert_eq!(target(cx), Target::Choice(Choice::Preset(P720)));
    // the drop takes its own position, and what it takes is what was lit
    let lit = rig.point_of(cx, Choice::Preset(MP3));
    rig.pointer(cx, at);
    assert_eq!(rig.drop_at(cx, lit), Dropped::Added);
    assert_eq!(rig.added(cx, 1)[0].1, "audio:mp3");
}

#[gpui::test]
fn the_rows_stay_put_when_the_info_arrives_and_a_missing_quality_takes_the_next_lower(
    cx: &mut TestAppContext,
) {
    let rig = rig(cx);
    rig.held(cx, &[LINK]);
    let before = rig.app.shelf.update(cx, |s, cx| s.layout(cx).unwrap());
    rig.answer(cx, LINK, Ok(video(720)));
    let after = rig.app.shelf.update(cx, |s, cx| s.layout(cx).unwrap());
    assert_eq!(before, after);
    let header = rig.app.shelf.update(cx, |s, cx| s.header(cx).unwrap());
    let Info::Read(read) = header.info else {
        panic!("not read: {:?}", header.info);
    };
    assert_eq!(read.title.as_deref(), Some("Small tools"));
    assert_eq!(
        header.default, P720,
        "1080p is the default and is not there"
    );
    let rows = rig.rows(cx);
    let row = |p| rows.iter().find(|r| r.choice == Choice::Preset(p)).unwrap();
    assert_eq!(
        (row(P1080).dimmed, row(P1080).preset, row(P1080).is_default),
        (true, Some(P720), true)
    );
    assert_eq!((row(P720).dimmed, row(P720).size), (false, Some(1000)));
    assert!(!row(BEST).dimmed);
    assert_eq!(rig.drop_on(cx, Choice::Preset(P1080)), Dropped::Added);
    assert_eq!(rig.added(cx, 1)[0].1, "video:720");
}

#[gpui::test]
fn a_site_rule_decides_the_default_and_the_default_has_a_row(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let p1440 = Preset::Video(VideoQuality::P1440);
    rig.app.settings.update(cx, |s, cx| {
        s.update(
            |s| {
                s.site_rules = vec![SiteRule {
                    id: "r".into(),
                    on: true,
                    kind: MatchKind::Domain,
                    pattern: "a.example".into(),
                    preset: Some(p1440),
                    ..Default::default()
                }]
            },
            cx,
        )
    });
    rig.held(cx, &[LINK]);
    let rows = rig.rows(cx);
    assert_eq!(rows[1].choice, Choice::Preset(p1440));
    assert!(rows[1].is_default);
    rig.drop_default(cx);
    assert_eq!(rig.added(cx, 1)[0].1, "video:1440");
    let last = rig
        .app
        .settings
        .read_with(cx, |s, _| s.get().last_preset.clone());
    assert_eq!(
        last, "video:1080",
        "a rule's preset is not the user's choice"
    );
}

#[gpui::test]
fn a_chosen_row_leaves_the_default_preset_alone(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.held(cx, &[LINK]);
    rig.drop_on(cx, Choice::Preset(MP3));
    assert_eq!(rig.added(cx, 1)[0].1, "audio:mp3");
    let default = rig
        .app
        .settings
        .read_with(cx, |s, _| s.get().last_preset.clone());
    assert_eq!(default, "video:1080", "one drop is not a new default");
}

#[gpui::test]
fn a_link_you_have_says_so(cx: &mut TestAppContext) {
    let rig = rig(cx);
    cx.update(|cx| rig.app.add_direct(LINK.into(), Some(P720), None, cx))
        .detach();
    let id = {
        rig.added(cx, 1);
        rig.app.downloads.read_with(cx, |d, _| d.rows()[0].id)
    };
    // while it runs, a drop adds no second row
    rig.held(cx, &[LINK]);
    assert!(
        rig.rows(cx)
            .iter()
            .all(|r| r.choice != Choice::ShowInFolder)
    );
    assert_eq!(rig.drop_default(cx), Dropped::Added);
    rig.wait(cx, 10);
    rig.added(cx, 1);
    rig.backend.jobs.finish(id);
    settle(cx, "done", |cx| {
        rig.downloads(cx)[0].2 == DownloadStatus::Completed
    });
    rig.wait(cx, 4000);
    rig.held(cx, &[LINK]);
    let header = rig.app.shelf.update(cx, |s, cx| s.header(cx).unwrap());
    assert_eq!(header.have.map(|h| h.id), Some(id));
    assert_eq!(
        rig.drop_on(cx, Choice::ShowInFolder),
        Dropped::ShowInFolder(id)
    );
    assert_eq!(rig.downloads(cx).len(), 1);
    rig.held(cx, &[LINK]);
    assert_eq!(rig.drop_default(cx), Dropped::Added);
    rig.added(cx, 2);
}

#[gpui::test]
fn a_link_that_cannot_be_read_adds_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    // the header, a quality and "decide later", each in a drag of its own
    for choice in [None, Some(Choice::Preset(P720)), Some(Choice::Later)] {
        rig.held(cx, &[LINK]);
        rig.answer(
            cx,
            LINK,
            Err(EngineError::new(domain::ErrorCode::Private, "private")),
        );
        let info = rig.app.shelf.update(cx, |s, cx| s.header(cx).unwrap().info);
        assert_eq!(info, Info::Failed(domain::ErrorCode::Private));
        assert!(rig.rows(cx).iter().all(|r| r.dimmed));
        let dropped = match choice {
            Some(choice) => rig.drop_on(cx, choice),
            None => rig.drop_default(cx),
        };
        assert_eq!(dropped, Dropped::Nothing);
        assert_eq!(rig.phase(cx), Phase::Hidden);
    }
    rig.wait(cx, 100);
    assert!(rig.downloads(cx).is_empty());
}

#[gpui::test]
fn several_links_take_the_presets_and_read_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let urls = ["https://a.example/1", "https://b.example/2"];
    rig.held(cx, &urls);
    assert!(rig.probed().is_empty());
    let header = rig.app.shelf.update(cx, |s, cx| s.header(cx).unwrap());
    assert_eq!((header.links, header.info), (2, Info::NotRead));
    rig.drop_on(cx, Choice::Preset(MP3));
    let rows = rig.added(cx, 2);
    assert_eq!(
        rows.iter()
            .map(|r| (r.0.as_str(), r.1.as_str()))
            .collect::<Vec<_>>(),
        [(urls[0], "audio:mp3"), (urls[1], "audio:mp3")]
    );
}

#[gpui::test]
fn decide_later_is_paused(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.held(cx, &[LINK]);
    assert_eq!(rig.drop_on(cx, Choice::Later), Dropped::Added);
    let rows = rig.added(cx, 1);
    assert_eq!(rows[0].2, DownloadStatus::Paused);
    assert!(rig.backend.jobs.started().is_empty());
}

#[gpui::test]
fn a_video_in_a_list_is_read_alone_and_the_whole_list_has_a_row(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://www.youtube.com/watch?v=abc&list=PL1&index=2";
    let video_url = "https://www.youtube.com/watch?v=abc";
    let list_url = "https://www.youtube.com/playlist?list=PL1";
    rig.held(cx, &[url]);
    // both are read at once, so either can come first
    let mut probed = rig.probed();
    probed.sort();
    assert_eq!(probed, [list_url, video_url]);
    let count = |cx: &mut TestAppContext| {
        rig.rows(cx)
            .iter()
            .find(|r| r.choice == Choice::WholeList)
            .unwrap()
            .count
    };
    assert_eq!(count(cx), None);
    // dropped before the list is read: the entries are added once it is
    assert_eq!(rig.drop_on(cx, Choice::WholeList), Dropped::Added);
    rig.wait(cx, 4000);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    rig.answer(cx, list_url, Ok(list(3)));
    let rows = rig.added(cx, 3);
    assert!(rows.iter().all(|r| r.1 == "video:1080"), "{rows:?}");
}

#[gpui::test]
fn a_playlist_link_takes_the_whole_list(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://www.youtube.com/playlist?list=PL9";
    rig.offer(cx, &[url]);
    assert_eq!(rig.drop_default(cx), Dropped::Added);
    cx.run_until_parked();
    assert_eq!(rig.probed(), [url]);
    rig.answer(cx, url, Ok(list(2)));
    rig.added(cx, 2);
}

#[gpui::test]
fn a_list_that_cannot_be_read_still_lands_in_the_downloads(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://www.youtube.com/playlist?list=PL9";
    rig.offer(cx, &[url]);
    rig.drop_default(cx);
    cx.run_until_parked();
    rig.answer(
        cx,
        url,
        Err(EngineError::new(domain::ErrorCode::Network, "gone")),
    );
    assert_eq!(rig.added(cx, 1)[0].0, url);
}

#[gpui::test]
fn the_confirmation_goes_after_3_seconds_unless_held(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.offer(cx, &[LINK]);
    rig.drop_default(cx);
    rig.added(cx, 1);
    let done = rig.app.shelf.update(cx, |s, cx| s.done(cx).unwrap());
    assert_eq!(
        (done.count, done.preset, done.later),
        (1, Some(P1080), false)
    );
    rig.app.shelf.update(cx, |s, cx| s.hold(true, cx));
    rig.wait(cx, 10_000);
    assert_eq!(rig.phase(cx), Phase::Confirm);
    rig.app.shelf.update(cx, |s, cx| s.hold(false, cx));
    rig.wait(cx, 2999);
    assert_eq!(rig.phase(cx), Phase::Confirm);
    rig.wait(cx, 1);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn undo_takes_back_what_the_drop_added_and_nothing_else(cx: &mut TestAppContext) {
    let rig = rig(cx);
    cx.update(|cx| {
        rig.app
            .add_direct("https://old.example/v".into(), None, None, cx)
    })
    .detach();
    rig.added(cx, 1);
    rig.offer(cx, &[LINK]);
    rig.drop_default(cx);
    rig.added(cx, 2);
    rig.app.shelf.update(cx, |s, cx| s.undo(cx));
    settle(cx, "undone", |cx| rig.downloads(cx).len() == 1);
    assert_eq!(rig.phase(cx), Phase::Hidden);

    // before the row is even stored
    rig.offer(cx, &[LINK]);
    let at = rig.header_point(cx);
    rig.app.shelf.update(cx, |s, cx| {
        s.drop_at(at, cx);
        s.undo(cx);
    });
    for _ in 0..20 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.downloads(cx).len(), 1);
}

#[gpui::test]
fn leave_is_gone_at_once_and_stay_lasts_until_everything_ended(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.set_after(cx, ShelfAfter::Leave);
    rig.offer(cx, &[LINK]);
    rig.drop_default(cx);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    rig.added(cx, 1);

    rig.set_after(cx, ShelfAfter::Stay);
    rig.offer(cx, &["https://b.example/2"]);
    rig.drop_default(cx);
    assert_eq!(rig.phase(cx), Phase::Stay);
    rig.added(cx, 2);
    let stayed = rig.app.shelf.update(cx, |s, cx| s.stayed(cx));
    assert_eq!(stayed.len(), 1);
    rig.wait(cx, 10_000);
    assert_eq!(rig.phase(cx), Phase::Stay);
    // a drag that comes and goes leaves the list standing
    rig.offer(cx, &["https://c.example/3"]);
    rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
    assert_eq!(rig.phase(cx), Phase::Stay);
    let id = stayed[0].id;
    rig.backend.jobs.finish(id);
    settle(cx, "gone", |cx| rig.phase(cx) == Phase::Hidden);

    rig.offer(cx, &["https://d.example/4"]);
    rig.drop_default(cx);
    rig.app.shelf.update(cx, |s, cx| s.close(cx));
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn switched_off_it_takes_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.app
        .settings
        .update(cx, |s, cx| s.update(|s| s.shelf.on = false, cx));
    assert!(!rig.offer(cx, &[LINK]));
    assert!(!rig.offer(cx, &[]));
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn several_links_leave_out_what_is_already_there(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let old = "https://old.example/v";
    cx.update(|cx| rig.app.add_direct(old.into(), None, None, cx))
        .detach();
    rig.added(cx, 1);
    rig.offer(cx, &[old, LINK]);
    rig.drop_default(cx);
    rig.added(cx, 2);
    let done = rig.app.shelf.update(cx, |s, cx| s.done(cx).unwrap());
    assert_eq!(done.count, 1);
    rig.offer(cx, &[old, LINK]);
    assert_eq!(rig.drop_default(cx), Dropped::Nothing);
}

#[gpui::test]
fn a_list_outlives_the_card_dropping_its_lookup(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://www.youtube.com/playlist?list=PL9";
    rig.offer(cx, &[url]);
    rig.drop_default(cx);
    cx.run_until_parked();
    rig.card_reads(cx, url);
    rig.card_leaves(cx, url);
    rig.answer(cx, url, Ok(list(2)));
    rig.added(cx, 2);
}

/// A list grows: what was read for one drop is not kept for the next.
#[gpui::test]
fn a_playlist_dropped_again_is_read_again(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://www.youtube.com/playlist?list=PL9";
    rig.offer(cx, &[url]);
    rig.drop_default(cx);
    cx.run_until_parked();
    rig.answer(cx, url, Ok(list(2)));
    rig.added(cx, 2);
    rig.held(cx, &[url]);
    assert_eq!(rig.probed(), [url]);
    rig.drop_default(cx);
    rig.answer(cx, url, Ok(list(3)));
    rig.added(cx, 5);
    // taken back before it was read, it is not kept either
    rig.offer(cx, &[url]);
    rig.drop_default(cx);
    cx.run_until_parked();
    rig.app.shelf.update(cx, |s, cx| s.undo(cx));
    assert!(rig.app.probes.read_with(cx, |p, _| p.get(url).is_none()));
}

/// A link is copied, the shelf reads it, and it is pasted into the window meanwhile.
#[gpui::test]
fn the_card_keeps_a_preview_the_shelf_started(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.held(cx, &[LINK]);
    rig.card_reads(cx, LINK);
    rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
    assert!(rig.app.probes.read_with(cx, |p, _| p.get(LINK).is_some()));
    rig.card_leaves(cx, LINK);
    assert!(rig.app.probes.read_with(cx, |p, _| p.get(LINK).is_none()));
}

#[gpui::test]
fn no_size_is_named_while_the_sounds_is_unknown(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let size = |cx: &mut TestAppContext, url: &str, sound: Option<FormatInfo>| {
        rig.held(cx, &[url]);
        let mut silent = video(1080);
        silent.formats[0].acodec = Some("none".into());
        silent.formats.extend(sound);
        rig.answer(cx, url, Ok(silent));
        let row = Choice::Preset(Preset::Video(VideoQuality::P1080));
        rig.rows(cx).iter().find(|r| r.choice == row).unwrap().size
    };
    let sound = |filesize| {
        Some(FormatInfo {
            id: "a".into(),
            vcodec: Some("none".into()),
            acodec: Some("opus".into()),
            filesize,
            ..Default::default()
        })
    };
    assert_eq!(size(cx, "https://a.example/1", sound(Some(50))), Some(1050));
    assert_eq!(size(cx, "https://a.example/2", sound(None)), None);
    // a film without any sound has all of its size
    assert_eq!(size(cx, "https://a.example/3", None), Some(1000));
}

#[gpui::test]
fn a_list_found_by_reading_takes_the_whole_list(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let url = "https://b.example/album/3";
    rig.held(cx, &[url]);
    rig.answer(cx, url, Ok(list(2)));
    rig.drop_default(cx);
    assert!(rig.added(cx, 2).iter().all(|r| r.0 == url));
}

// ---- copied links ----

/// A page an extractor knows: everything on a `.example` host but `docs`.
fn known() -> Known {
    Arc::new(|link| !link.contains("docs."))
}

impl Rig {
    fn copied_on(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut domain::ShelfSettings)) {
        self.app.settings.update(cx, |s, cx| {
            s.update(
                |s| {
                    s.shelf.copied.on = true;
                    change(&mut s.shelf);
                },
                cx,
            )
        });
    }

    fn copy(&self, cx: &mut TestAppContext, urls: &[&str]) {
        let clip = Clip {
            links: urls.iter().map(|u| u.to_string()).collect(),
            ..Default::default()
        };
        self.app.shelf.update(cx, |s, cx| {
            s.set_screen(work());
            s.copied(clip, known(), cx)
        });
        cx.run_until_parked();
    }

    fn links(&self, cx: &mut TestAppContext) -> usize {
        cx.update(|cx| {
            let shelf = self.app.shelf.read(cx);
            shelf
                .header(cx)
                .map(|h| h.links)
                .or_else(|| shelf.tab().map(|t| t.links))
                .unwrap_or(0)
        })
    }

    fn over(&self, cx: &mut TestAppContext) {
        let at = self.header_point(cx);
        self.pointer(cx, at);
    }

    fn out(&self, cx: &mut TestAppContext) {
        self.app.shelf.update(cx, |s, cx| s.pointer_left(cx));
    }

    fn click_at(&self, cx: &mut TestAppContext, down: Point<Pixels>, up: Point<Pixels>) -> Dropped {
        let dropped = self.app.shelf.update(cx, |s, cx| {
            s.press(down, cx);
            s.release(up, cx)
        });
        cx.run_until_parked();
        dropped
    }

    /// `(format, status)` of the rows of `link`, once storing is through.
    fn stored(&self, cx: &mut TestAppContext, link: &str) -> Vec<(String, DownloadStatus)> {
        for _ in 0..40 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(3));
        }
        cx.update(|cx| {
            let rows = self.app.downloads.read(cx).rows();
            rows.iter()
                .filter(|r| r.url == link)
                .map(|r| (r.format_label.clone().unwrap_or_default(), r.status))
                .collect()
        })
    }
}

const A: &str = "https://a.example/v";
const B: &str = "https://b.example/v";
const DOCS: &str = "https://docs.example/v";

#[gpui::test]
fn a_copy_does_nothing_while_the_setting_is_off(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copy(cx, &[A]);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    rig.copied_on(cx, |_| {});
    rig.copy(cx, &[DOCS]);
    assert_eq!(rig.phase(cx), Phase::Hidden, "a page nobody knows");
    rig.copy(cx, &[A]);
    assert_eq!(rig.phase(cx), Phase::Tab);
}

#[gpui::test]
fn the_tab_reads_nothing_and_goes_after_six_seconds(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |_| {});
    rig.copy(cx, &[A]);
    let tab = cx.update(|cx| rig.app.shelf.read(cx).tab().unwrap());
    assert_eq!((tab.links, tab.sites.as_str()), (1, "a.example"));
    rig.wait(cx, 5999);
    assert_eq!(rig.phase(cx), Phase::Tab);
    assert!(rig.backend.probes.lock().unwrap().is_empty());
    rig.wait(cx, 1);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn the_pointer_on_the_tab_opens_the_shelf_and_stops_the_time(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |_| {});
    rig.copy(cx, &[A]);
    rig.over(cx);
    rig.wait(cx, 149);
    assert_eq!(rig.phase(cx), Phase::Tab);
    rig.wait(cx, 1);
    assert_eq!(rig.phase(cx), Phase::Choices);
    assert_eq!(rig.backend.probes.lock().unwrap().len(), 1);
    rig.wait(cx, 60_000);
    assert_eq!(rig.phase(cx), Phase::Choices);
    // opened from the tab, it does not stay long once left
    rig.out(cx);
    rig.wait(cx, 1799);
    assert_eq!(rig.phase(cx), Phase::Choices);
    rig.wait(cx, 1);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn the_whole_shelf_reads_at_once_and_stands_six_seconds(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |s| s.copied.show = CopiedShow::Shelf);
    rig.copy(cx, &[A]);
    assert_eq!(rig.phase(cx), Phase::Choices);
    assert_eq!(rig.backend.probes.lock().unwrap().len(), 1);
    let header = cx.update(|cx| rig.app.shelf.read(cx).header(cx).unwrap());
    assert!(header.clicked);
    rig.over(cx);
    rig.wait(cx, 10_000);
    assert_eq!(rig.phase(cx), Phase::Choices, "stopped by the pointer");
    rig.out(cx);
    rig.wait(cx, 5999);
    assert_eq!(rig.phase(cx), Phase::Choices);
    rig.wait(cx, 1);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn a_click_means_the_target_under_it_in_both_layouts(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let mut n = 0;
    for style in [ShelfChoices::Rows, ShelfChoices::Buttons] {
        rig.copied_on(cx, |s| {
            (s.copied.show, s.choices, s.after) = (CopiedShow::Shelf, style, ShelfAfter::Leave);
        });
        let mut link = || {
            n += 1;
            format!("https://a.example/{n}")
        };
        let first = link();
        rig.copy(cx, &[&first]);
        let layout = cx.update(|cx| rig.app.shelf.read(cx).layout(cx).unwrap());
        // every cell, the header, and every line, label and padding between them
        let mut points: Vec<Point<Pixels>> = layout.cells.iter().map(|c| c.1.center()).collect();
        points.push(layout.header.center());
        for section in &layout.sections {
            points.push(point(
                layout.shelf.center().x,
                section.bounds.top() + px(0.5),
            ));
            points.push(point(px(0.5), section.bounds.bottom() - px(0.5)));
        }
        rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
        for at in points {
            let link = link();
            rig.copy(cx, &[&link]);
            let l = cx.update(|cx| rig.app.shelf.read(cx).layout(cx).unwrap());
            let expected = match target_at(&l, at) {
                Target::Choice(Choice::Preset(preset)) => preset,
                Target::Choice(Choice::Later) | Target::Default => P1080,
                other => panic!("{other:?}"),
            };
            let later = target_at(&l, at) == Target::Choice(Choice::Later);
            let at = l.window.origin + at;
            assert_eq!(rig.click_at(cx, at, at), Dropped::Added);
            let rows = rig.stored(cx, &link);
            assert_eq!(rows.len(), 1, "{style:?} {at:?}");
            let label = match expected {
                Preset::Video(VideoQuality::Best) => "best".to_string(),
                Preset::Video(q) => format!("{}p", q.as_str()),
                Preset::Audio(a) => a.as_str().to_string(),
                Preset::Custom => unreachable!(),
            };
            assert_eq!(rows[0].0, label, "{style:?} {at:?}");
            assert_eq!(rows[0].1 == DownloadStatus::Paused, later);
        }
    }
}

#[gpui::test]
fn press_and_release_on_different_targets_do_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |s| s.copied.show = CopiedShow::Shelf);
    rig.copy(cx, &[A]);
    let mp3 = rig.point_of(cx, Choice::Preset(MP3));
    let best = rig.point_of(cx, Choice::Preset(BEST));
    let header = rig.header_point(cx);
    let outside = point(px(1.), px(900.));
    for (down, up) in [
        (mp3, best),
        (header, mp3),
        (header, outside),
        (outside, header),
    ] {
        assert_eq!(rig.click_at(cx, down, up), Dropped::Nothing);
        assert_eq!(rig.phase(cx), Phase::Choices);
    }
    assert!(rig.stored(cx, A).is_empty());
    // a drop is no click: nothing held over it is taken
    let dropped = rig.app.shelf.update(cx, |s, cx| s.drop_at(mp3, cx));
    assert_eq!(dropped, Dropped::Nothing);
    assert_eq!(rig.click_at(cx, mp3, mp3), Dropped::Added);
    assert_eq!(rig.phase(cx), Phase::Confirm);
    assert_eq!(rig.stored(cx, A)[0].0, "mp3");
}

#[gpui::test]
fn the_close_button_takes_nothing(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |s| s.copied.show = CopiedShow::Shelf);
    rig.copy(cx, &[A]);
    let at = rig.app.shelf.update(cx, |s, cx| {
        let l = s.layout(cx).unwrap();
        l.window.origin + l.close.expect("a close button").center()
    });
    assert_eq!(rig.click_at(cx, at, at), Dropped::Nothing);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    assert!(rig.stored(cx, A).is_empty());
}

#[gpui::test]
fn links_copied_meanwhile_join_without_doubles(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |s| s.copied.trigger = CopiedTrigger::Once);
    rig.copy(cx, &[A]);
    rig.wait(cx, 4000);
    rig.copy(cx, &[A, B]);
    assert_eq!((rig.phase(cx), rig.links(cx)), (Phase::Tab, 2));
    // and the time starts again
    rig.wait(cx, 4000);
    assert_eq!(rig.phase(cx), Phase::Tab);
    rig.over(cx);
    rig.wait(cx, 150);
    rig.copy(cx, &["https://c.example/v"]);
    assert_eq!((rig.phase(cx), rig.links(cx)), (Phase::Choices, 3));
    let header = rig.header_point(cx);
    assert_eq!(rig.click_at(cx, header, header), Dropped::Added);
    for link in [A, B, "https://c.example/v"] {
        assert_eq!(rig.stored(cx, link).len(), 1, "{link}");
    }
}

#[gpui::test]
fn a_rule_that_adds_shows_a_card_with_undo(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |s| s.after = ShelfAfter::Leave);
    rig.app.settings.update(cx, |s, cx| {
        s.update(
            |s| {
                s.site_rules = vec![SiteRule {
                    on: true,
                    pattern: "a.example".into(),
                    clipboard: Some(ClipAction::Add),
                    preset: Some(MP3),
                    ..Default::default()
                }]
            },
            cx,
        )
    });
    rig.copy(cx, &[A]);
    assert_eq!(rig.phase(cx), Phase::Confirm);
    assert!(cx.update(|cx| rig.app.shelf.read(cx).needs_window()));
    assert_eq!(rig.stored(cx, A)[0].0, "mp3");
    let done = cx.update(|cx| rig.app.shelf.read(cx).done(cx).unwrap());
    assert_eq!(done.rule.as_deref(), Some("a.example"));
    rig.app.shelf.update(cx, |s, cx| s.undo(cx));
    assert!(rig.stored(cx, A).is_empty());
    assert_eq!(rig.phase(cx), Phase::Hidden);
    // with "twice", one copy adds nothing
    rig.copied_on(cx, |s| s.copied.trigger = CopiedTrigger::Twice);
    rig.copy(cx, &[A]);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    assert!(rig.stored(cx, A).is_empty());
    rig.wait(cx, 300);
    rig.copy(cx, &[A]);
    assert_eq!(rig.stored(cx, A).len(), 1);
    rig.wait(cx, 3000);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn the_menu_offers_an_hour_off_never_and_the_settings(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |_| {});
    let open = |cx: &mut TestAppContext, link: &str| {
        rig.copy(cx, &[link]);
        rig.app.shelf.update(cx, |s, cx| s.menu(cx));
        assert_eq!(rig.phase(cx), Phase::Menu);
    };
    let pick = |cx: &mut TestAppContext, choice| {
        let at = rig.point_of(cx, choice);
        rig.click_at(cx, at, at)
    };
    open(cx, A);
    let cells: Vec<Choice> = cx.update(|cx| {
        let l = rig.app.shelf.read(cx).layout(cx).unwrap();
        l.cells.iter().map(|c| c.0).collect()
    });
    assert_eq!(cells, [Choice::Hour, Choice::Never, Choice::Settings]);
    assert_eq!(
        cx.update(|cx| rig.app.shelf.read(cx).menu_site()),
        "a.example"
    );
    // left, it is the tab again
    rig.out(cx);
    assert_eq!(rig.phase(cx), Phase::Tab);
    rig.app.shelf.update(cx, |s, cx| s.menu(cx));
    assert_eq!(pick(cx, Choice::Settings), Dropped::Settings);
    assert_eq!(rig.phase(cx), Phase::Hidden);

    open(cx, "https://never.example/v");
    pick(cx, Choice::Never);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    let rules = cx.update(|cx| rig.app.settings.read(cx).get().site_rules.clone());
    assert_eq!(rules[0].pattern, "never.example");
    assert_eq!(rules[0].clipboard, Some(ClipAction::Ignore));
    rig.copy(cx, &["https://never.example/other"]);
    assert_eq!(rig.phase(cx), Phase::Hidden);

    open(cx, B);
    pick(cx, Choice::Hour);
    rig.wait(cx, 3_599_000);
    rig.copy(cx, &["https://c.example/v"]);
    assert_eq!(rig.phase(cx), Phase::Hidden);
    rig.wait(cx, 1000);
    rig.copy(cx, &["https://c.example/v"]);
    assert_eq!(rig.phase(cx), Phase::Tab);
}

#[gpui::test]
fn neither_the_shelf_nor_the_strip_offers_what_the_other_has(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |_| {});
    let strip = |cx: &mut TestAppContext, link: &str| {
        rig.app.intake.update(cx, |i, cx| {
            i.clear_offer(cx);
            i.offer(&[link.to_string()], cx);
            i.offered().to_vec()
        })
    };
    rig.copy(cx, &[A]);
    assert!(strip(cx, A).is_empty());
    rig.app.shelf.update(cx, |s, cx| s.cancel(cx));
    assert_eq!(strip(cx, B), [B]);
    rig.copy(cx, &[B]);
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn a_drag_passes_a_copied_link_by_or_takes_its_place(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.copied_on(cx, |_| {});
    rig.copy(cx, &[A]);
    assert!(cx.update(|cx| rig.app.shelf.read(cx).needs_window()));
    // some other drag ends somewhere
    rig.app.shelf.update(cx, |s, cx| s.drag_ended(cx));
    assert_eq!(rig.phase(cx), Phase::Tab);
    // the same link, dragged: a drag's shelf
    assert!(rig.offer(cx, &[A]));
    assert_eq!(rig.phase(cx), Phase::Offer);
    assert!(!cx.update(|cx| rig.app.shelf.read(cx).needs_window()));
    rig.app.shelf.update(cx, |s, cx| s.dismiss_copied(cx));
    assert_eq!(rig.phase(cx), Phase::Offer);
    rig.app.shelf.update(cx, |s, cx| s.drag_ended(cx));
    assert_eq!(rig.phase(cx), Phase::Hidden);
    rig.copy(cx, &[B]);
    rig.app.shelf.update(cx, |s, cx| s.dismiss_copied(cx));
    assert_eq!(rig.phase(cx), Phase::Hidden);
}
