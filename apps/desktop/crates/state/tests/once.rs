//! One-time browser cookies: which run gets them and when they are gone.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::BoxFuture;
use futures::stream::BoxStream;

use domain::{
    CookieSet, DownloadId, DownloadStatus, EngineError, ErrorCode, JobEvent, ManualClock, Preset,
    Settings,
};
use gpui::{AppContext as _, Entity, TestAppContext};
use state::{AppSettings, CookieFiles, Downloads, FakeBackend, Io, Logs, Probes, Reader, Store};
use storage::Db;

const URL: &str = "https://a.com/v";

fn text(value: &str) -> Arc<str> {
    format!(".a.com\tTRUE\t/\tTRUE\t1900000000\tSID\t{value}\n").into()
}

fn settle(cx: &mut TestAppContext, what: &str, mut cond: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..600 {
        cx.run_until_parked();
        if cond(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for: {what}");
}

struct Rig {
    io: Io,
    db: Db,
    store: Store,
    backend: FakeBackend,
    clock: Arc<ManualClock>,
    downloads: Entity<Downloads>,
    files: CookieFiles,
    dir: tempfile::TempDir,
}

/// A loaded queue with one switched-on cookie set for a.com (value `from-set`).
fn rig(cx: &mut TestAppContext) -> Rig {
    cx.executor().allow_parking();
    let io = Io::new().unwrap();
    let db = io.handle().block_on(Db::memory()).unwrap();
    let store = Store::with_db(&io, db.clone());
    let backend = FakeBackend::manual();
    let clock = Arc::new(ManualClock::new(1_000_000));
    let dir = tempfile::tempdir().unwrap();
    let files = CookieFiles::new(dir.path());
    files.write("s1", &text("from-set")).unwrap();
    let mut settings = Settings::default();
    settings.cookies.sets = vec![CookieSet {
        id: "s1".into(),
        name: "Main".into(),
        on: true,
        ..Default::default()
    }];
    let app_settings = cx.new(|_| AppSettings::detached(Default::default(), settings.clone()));
    let logs = cx.new(|_| Logs::default());
    let (b, s, c, f) = (backend.clone(), store.clone(), clock.clone(), files.clone());
    let downloads = cx.new(|cx| {
        Downloads::new(Arc::new(b), s, c, logs, &app_settings, cx).with_cookies(f, &settings)
    });
    downloads.update(cx, |d, cx| d.load(cx));
    settle(cx, "load", |cx| downloads.read_with(cx, |d, _| d.loaded()));
    Rig {
        io,
        db,
        store,
        backend,
        clock,
        downloads,
        files,
        dir,
    }
}

/// Every run file there is.
fn run_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir.join("cookies").join("run"))
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

impl Rig {
    fn add(&self, cx: &mut TestAppContext, once: Option<Arc<str>>) -> DownloadId {
        let spec = AppSettings::detached(Default::default(), Settings::default()).job_spec(
            URL,
            Preset::DEFAULT,
            "",
            None,
        );
        let before = self.backend.started().len();
        let task = self
            .downloads
            .update(cx, |d, cx| d.enqueue(spec, None, None, once, cx));
        task.detach();
        settle(cx, "started", |_| self.backend.started().len() > before);
        self.backend.started().last().unwrap().0
    }

    /// The cookie file text the latest run was started with.
    fn given(&self) -> String {
        let spec = self.backend.started().pop().unwrap().1;
        let file = spec.cookies.file.expect("a cookie file");
        std::fs::read_to_string(file).unwrap()
    }

    fn gone(&self, cx: &mut TestAppContext) {
        settle(cx, "run files removed", |_| {
            run_files(self.dir.path()).is_empty()
        });
    }

    fn act(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Downloads, &mut gpui::Context<Downloads>),
    ) {
        self.downloads.update(cx, f);
        cx.run_until_parked();
    }

    fn started_again(&self, cx: &mut TestAppContext, runs: usize) {
        settle(cx, "started again", |_| {
            self.backend.started().len() == runs
        });
    }
}

#[gpui::test]
fn the_run_gets_them_first_and_the_next_download_does_not(cx: &mut TestAppContext) {
    let r = rig(cx);
    let id = r.add(cx, Some(text("FAKESECRET-once")));
    let given = r.given();
    assert!(
        given.contains("FAKESECRET-once") && !given.contains("from-set"),
        "{given}"
    );
    let used = r
        .downloads
        .read_with(cx, |d, _| d.cookies_used(id).cloned());
    assert_eq!(
        used.unwrap()[0].0,
        "",
        "the set without a name is the browser's"
    );
    r.backend.finish(id);
    r.gone(cx);
    // nothing of it is stored
    r.io.handle().block_on(r.store.flush());
    let detail =
        r.io.handle()
            .block_on(r.db.get_detail(id))
            .unwrap()
            .unwrap();
    assert!(!detail.options_json.contains("FAKESECRET"));
    r.add(cx, None);
    assert!(r.given().contains("from-set"));
}

#[gpui::test]
fn the_file_outlives_the_last_event_and_goes_with_the_worker(cx: &mut TestAppContext) {
    let r = rig(cx);
    let id = r.add(cx, Some(text("x")));
    let handle = r.backend.handle_of(id).unwrap();
    r.backend.send(
        id,
        JobEvent::Finished {
            info_json: None,
            info_path: None,
        },
    );
    cx.run_until_parked();
    assert_eq!(
        r.downloads.read_with(cx, |d, _| d.get(id).unwrap().status),
        DownloadStatus::Completed
    );
    assert_eq!(
        run_files(r.dir.path()).len(),
        1,
        "the worker has not exited"
    );
    // the worker exits: its events end
    drop(domain::Backend::kill(&r.backend, handle));
    r.gone(cx);
}

#[gpui::test]
fn pause_and_automatic_retry_keep_them(cx: &mut TestAppContext) {
    let r = rig(cx);
    let id = r.add(cx, Some(text("kept")));
    r.act(cx, |d, cx| d.pause(id, cx));
    r.gone(cx);
    r.act(cx, |d, cx| d.resume(id, cx));
    r.started_again(cx, 2);
    assert!(r.given().contains("kept"));
    let second = run_files(r.dir.path());

    r.backend
        .fail(id, EngineError::new(ErrorCode::Network, "reset"));
    cx.run_until_parked();
    r.clock.advance_ms(3_600_000);
    r.act(cx, |d, cx| {
        d.on_tick(cx);
    });
    r.started_again(cx, 3);
    assert!(r.given().contains("kept"));
    // its own file: the earlier run's cleanup cannot take it
    settle(cx, "one file", |_| run_files(r.dir.path()).len() == 1);
    assert_ne!(run_files(r.dir.path()), second);
}

#[gpui::test]
fn a_finished_failed_cancelled_or_deleted_download_forgets_them(cx: &mut TestAppContext) {
    let r = rig(cx);
    let failed = r.add(cx, Some(text("x")));
    r.backend
        .fail(failed, EngineError::new(ErrorCode::Private, "private"));
    r.gone(cx);
    r.act(cx, |d, cx| d.retry(failed, cx));
    r.started_again(cx, 2);
    assert!(
        r.given().contains("from-set"),
        "Try again has no browser cookies"
    );
    r.backend.finish(failed);
    r.gone(cx);

    let cancelled = r.add(cx, Some(text("x")));
    r.act(cx, |d, cx| d.cancel(cancelled, cx));
    r.gone(cx);
    r.act(cx, |d, cx| d.retry(cancelled, cx));
    r.started_again(cx, 4);
    assert!(r.given().contains("from-set"));
    r.backend.finish(cancelled);
    r.gone(cx);

    let deleted = r.add(cx, Some(text("x")));
    r.act(cx, |d, cx| d.pause(deleted, cx));
    r.act(cx, |d, cx| {
        assert!(d.delete(deleted, cx));
    });
    r.gone(cx);
}

#[gpui::test]
fn a_cancel_while_starting_leaves_no_file(cx: &mut TestAppContext) {
    let r = rig(cx);
    let spec = AppSettings::detached(Default::default(), Settings::default()).job_spec(
        URL,
        Preset::DEFAULT,
        "",
        None,
    );
    let task = r
        .downloads
        .update(cx, |d, cx| d.enqueue(spec, None, None, Some(text("x")), cx));
    task.detach();
    // the row is in the list but its run is not yet past the cookie file
    for _ in 0..600 {
        if r.downloads.read_with(cx, |d, _| !d.rows().is_empty()) {
            break;
        }
        cx.executor().tick();
        std::thread::sleep(Duration::from_millis(1));
    }
    let id = r.downloads.read_with(cx, |d, _| d.rows()[0].id);
    r.act(cx, |d, cx| d.cancel(id, cx));
    r.gone(cx);
}

#[gpui::test]
fn a_new_click_replaces_the_cookies_of_an_unfinished_row_only(cx: &mut TestAppContext) {
    let r = rig(cx);
    let id = r.add(cx, Some(text("old")));
    r.act(cx, |d, _| d.set_once(id, text("new")));
    assert!(
        r.given().contains("old"),
        "the running worker keeps its own"
    );
    r.act(cx, |d, cx| d.pause(id, cx));
    r.act(cx, |d, cx| d.resume(id, cx));
    r.started_again(cx, 2);
    assert!(r.given().contains("new"));
    r.backend.finish(id);
    r.gone(cx);
    r.act(cx, |d, cx| {
        d.set_once(id, text("late"));
        d.retry(id, cx);
    });
    // a finished row cannot be retried, so read what it would hold
    assert_eq!(r.backend.started().len(), 2);
    assert!(!r.downloads.read_with(cx, |d, _| d.has_once(id)));
}

#[gpui::test]
fn quitting_stops_the_worker_and_leaves_no_file(cx: &mut TestAppContext) {
    let r = rig(cx);
    let id = r.add(cx, Some(text("x")));
    let handle = r.backend.handle_of(id).unwrap();
    cx.update(|cx| cx.shutdown());
    assert_eq!(r.backend.killed(), vec![handle]);
    assert!(run_files(r.dir.path()).is_empty());
    // nothing can be written after the sweep
    let set = CookieSet {
        id: "s1".into(),
        name: "Main".into(),
        on: true,
        ..Default::default()
    };
    assert!(r.files.for_run(&[set], None, URL, "late").is_none());
}

/// A lookup that ends when the test says, and notes the cookie file it was given.
#[derive(Clone, Default)]
struct Lookup(Arc<std::sync::Mutex<Vec<Asked>>>);

/// The file, what it held, and the way to end the lookup.
type Asked = (PathBuf, String, oneshot::Sender<()>);

type Started = (domain::JobHandle, BoxStream<'static, JobEvent>);

impl domain::Backend for Lookup {
    fn probe(
        &self,
        _: String,
        opts: domain::ProbeOpts,
    ) -> BoxFuture<'static, Result<domain::ProbeResult, EngineError>> {
        let file = PathBuf::from(opts.cookies.and_then(|c| c.file).expect("a cookie file"));
        let text = std::fs::read_to_string(&file).unwrap();
        let (done, wait) = oneshot::channel();
        self.0.lock().unwrap().push((file, text, done));
        async move {
            wait.await.ok();
            Ok(Default::default())
        }
        .boxed()
    }
    fn start(
        &self,
        _: DownloadId,
        _: domain::JobSpec,
    ) -> BoxFuture<'static, Result<Started, EngineError>> {
        unimplemented!()
    }
    fn kill(&self, _: domain::JobHandle) -> BoxFuture<'static, ()> {
        unimplemented!()
    }
}

#[gpui::test]
fn the_lookup_of_a_link_gets_them_and_holds_the_file_until_it_ends(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let lookup = Lookup::default();
    let backend = lookup.clone();
    let probes =
        cx.new(|_| Probes::new(Arc::new(backend)).with_cookies(CookieFiles::new(dir.path())));
    probes.update(cx, |p, cx| {
        p.set_once(URL, Some(text("for-the-card")));
        p.request(URL, Default::default(), Reader::Card, cx);
    });
    settle(cx, "lookup", |_| !lookup.0.lock().unwrap().is_empty());
    let (file, given, done) = lookup.0.lock().unwrap().pop().unwrap();
    assert!(given.contains("for-the-card"));
    // the card closes while the lookup is still running
    probes.update(cx, |p, cx| p.remove(URL, Reader::Card, cx));
    cx.run_until_parked();
    assert!(probes.read_with(cx, |p, _| p.once(URL).is_none()));
    assert!(file.exists(), "the lookup still runs");
    done.send(()).unwrap();
    settle(cx, "file gone", |_| !file.exists());
}

/// Tray "Quit" and the updater pause the rows first, and the app exits before the kill they asked
/// for has run.
#[gpui::test]
fn a_quit_that_paused_the_rows_first_leaves_no_file(cx: &mut TestAppContext) {
    for for_update in [false, true] {
        let r = rig(cx);
        let id = r.add(cx, Some(text("x")));
        let handle = r.backend.handle_of(id).unwrap();
        let done = r.downloads.update(cx, |d, cx| match for_update {
            true => d.pause_for_update(cx),
            false => d.shutdown(cx),
        });
        cx.update(|cx| cx.shutdown());
        assert!(r.backend.killed().contains(&handle));
        assert!(
            run_files(r.dir.path()).is_empty(),
            "for_update {for_update}"
        );
        drop(done);
    }
}
