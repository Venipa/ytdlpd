//! The updater state machine against the local fixture server (no GitHub).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::{ManualClock, Settings, UpdateChannel, UpdateMode};
use gpui::{AppContext as _, Entity, TestAppContext};
use state::updates::testkit::{Fixture, sha256_hex};
use state::updates::{asset_name, current_version};
use state::{
    AppSettings, Downloads, FakeBackend, FakeTools, InitArgs, Io, Logs, Store, UpdateError,
    UpdateState, Updates,
};
use storage::Db;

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

struct Rig {
    updates: Entity<Updates>,
    settings: Entity<AppSettings>,
    launched: Arc<Mutex<Vec<(PathBuf, bool)>>>,
    folder: tempfile::TempDir,
    io: Io,
    db: Db,
}

fn rig(cx: &mut TestAppContext, api: &str, mode: UpdateMode, channel: UpdateChannel) -> Rig {
    rig_after(cx, api, mode, channel, None)
}

/// A rig whose database was last used by version `last`.
fn rig_after(
    cx: &mut TestAppContext,
    api: &str,
    mode: UpdateMode,
    channel: UpdateChannel,
    last: Option<&str>,
) -> Rig {
    cx.executor().allow_parking();
    let io = Io::new().unwrap();
    let db = io.handle().block_on(Db::memory()).unwrap();
    if let Some(last) = last {
        io.handle()
            .block_on(db.state_set("updates_last_version", last))
            .unwrap();
    }
    rig_on(cx, api, mode, channel, io, db)
}

/// A rig over an existing database, as the next start of the app finds it.
fn rig_on(
    cx: &mut TestAppContext,
    api: &str,
    mode: UpdateMode,
    channel: UpdateChannel,
    io: Io,
    db: Db,
) -> Rig {
    cx.executor().allow_parking();
    // the read of the last run is over once this shows up
    io.handle()
        .block_on(db.state_set("updates_last_checked", "5"))
        .unwrap();
    let store = Store::with_db(&io, db.clone());
    let settings = Settings {
        update_mode: mode,
        update_channel: channel,
        ..Settings::default()
    };
    let settings = cx.new(|_| AppSettings::detached(Default::default(), settings));
    let logs = cx.new(|_| Logs::default());
    let (s, st) = (settings.clone(), store.clone());
    let downloads = cx.new(|cx| {
        Downloads::new(
            Arc::new(FakeBackend::manual()),
            st,
            Arc::new(ManualClock::new(0)),
            logs,
            &s,
            cx,
        )
    });
    let folder = tempfile::tempdir().unwrap();
    let launched: Arc<Mutex<Vec<(PathBuf, bool)>>> = Arc::default();
    let (f, api, l, kept) = (
        folder.path().to_path_buf(),
        api.to_string(),
        launched.clone(),
        io.clone(),
    );
    let s = settings.clone();
    let updates = cx.new(|cx| {
        let mut u = Updates::new(s, downloads, store, io, f, api, false, cx);
        u.set_key(&state::updates::testkit::test_key());
        u.set_launcher(Arc::new(move |path, relaunch, _| {
            l.lock().unwrap().push((path.to_path_buf(), relaunch));
            Ok(())
        }));
        u
    });
    Rig {
        updates,
        settings,
        launched,
        folder,
        io: kept,
        db,
    }
}

/// The version the database says ran last.
fn stored(r: &Rig) -> Option<String> {
    r.io.handle()
        .block_on(r.db.state_get("updates_last_version"))
        .unwrap()
}

/// Starts over the database and waits until the last run is read.
fn start(cx: &mut TestAppContext, io: &Io, db: &Db) -> Rig {
    let (mode, channel) = (UpdateMode::Manual, UpdateChannel::Stable);
    let r = rig_on(cx, "", mode, channel, io.clone(), db.clone());
    settle(cx, "read", |cx| {
        r.updates.read_with(cx, |u, _| u.last_checked().is_some())
    });
    r
}

fn unseen(cx: &mut TestAppContext, r: &Rig) -> Vec<&'static str> {
    r.updates
        .read_with(cx, |u, _| u.unseen().iter().map(|e| e.version).collect())
}

fn state(cx: &mut TestAppContext, r: &Rig) -> UpdateState {
    r.updates.read_with(cx, |u, _| u.state().clone())
}

/// A version newer than the running one.
fn newer() -> String {
    let v: Vec<u64> = current_version()
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse().unwrap())
        .collect();
    format!("{}.{}.{}", v[0], v[1] + 1, 0)
}

fn package(version: &str) -> String {
    asset_name(version, std::env::consts::OS, std::env::consts::ARCH).unwrap()
}

#[gpui::test]
fn manual_check_download_ready_relaunch(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    let bytes = vec![7u8; 300_000];
    fixture.release(&format!("v{version}"), false, &[(&name, &bytes)], None);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);

    r.updates.update(cx, |u, cx| u.check(cx));
    assert_eq!(state(cx, &r), UpdateState::Checking);
    settle(cx, "available", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
    let UpdateState::Available(release) = state(cx, &r) else {
        unreachable!()
    };
    assert_eq!(release.version, version);
    assert_eq!(release.size(), Some(300_000));
    assert!(r.updates.read_with(cx, |u, _| u.last_checked().is_some()));

    r.updates.update(cx, |u, cx| u.download(cx));
    assert!(matches!(state(cx, &r), UpdateState::Downloading { .. }));
    settle(cx, "ready", |cx| {
        matches!(state(cx, &r), UpdateState::Ready(_))
    });
    let staged = r.folder.path().join(&name);
    assert_eq!(
        sha256_hex(&std::fs::read(&staged).unwrap()),
        sha256_hex(&bytes)
    );

    r.updates.update(cx, |u, cx| u.relaunch(cx));
    // hashed off the UI thread: Installing first, the launch once the hash is checked
    assert!(matches!(state(cx, &r), UpdateState::Installing(_)));
    settle(cx, "launched", |_| !r.launched.lock().unwrap().is_empty());
    assert_eq!(*r.launched.lock().unwrap(), vec![(staged, true)]);
}

#[gpui::test]
fn checksums_without_a_valid_signature_install_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    let tag = format!("v{version}");
    fixture.release(&tag, false, &[(&name, b"pkg")], None);
    // someone who can replace release assets but has not got the signing key
    fixture.put(
        &format!(
            "/download/{tag}/{}{}",
            state::updates::SUMS,
            state::updates::SIGNATURE_SUFFIX
        ),
        vec![0u8; 64],
    );
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "available", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
    r.updates.update(cx, |u, cx| u.download(cx));
    settle(cx, "refused", |cx| {
        matches!(
            state(cx, &r),
            UpdateState::Failed {
                error: UpdateError::Unverified,
                ..
            }
        )
    });
    assert!(!r.folder.path().join(&name).exists());
}

#[gpui::test]
fn a_package_changed_after_its_check_is_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    fixture.release(&format!("v{version}"), false, &[(&name, b"pkg")], None);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "available", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
    r.updates.update(cx, |u, cx| u.download(cx));
    settle(cx, "ready", |cx| {
        matches!(state(cx, &r), UpdateState::Ready(_))
    });
    // something else writes the file between the check and the install
    std::fs::write(r.folder.path().join(&name), b"swapped").unwrap();
    r.updates.update(cx, |u, cx| u.relaunch(cx));
    settle(cx, "refused", |cx| {
        matches!(
            state(cx, &r),
            UpdateState::Failed {
                error: UpdateError::Checksum,
                ..
            }
        )
    });
    assert!(r.launched.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_package_deleted_after_its_check_is_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    fixture.release(&format!("v{version}"), false, &[(&name, b"pkg")], None);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "available", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
    r.updates.update(cx, |u, cx| u.download(cx));
    settle(cx, "ready", |cx| {
        matches!(state(cx, &r), UpdateState::Ready(_))
    });
    std::fs::remove_file(r.folder.path().join(&name)).unwrap();
    r.updates.update(cx, |u, cx| u.relaunch(cx));
    settle(cx, "refused", |cx| {
        matches!(
            state(cx, &r),
            UpdateState::Failed {
                error: UpdateError::Checksum,
                ..
            }
        )
    });
    assert!(r.launched.lock().unwrap().is_empty());
}

#[gpui::test]
fn automatic_mode_downloads_by_itself_and_install_on_quit_is_a_toggle(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    fixture.release(&format!("v{version}"), false, &[(&name, b"pkg")], None);
    let r = rig(
        cx,
        &fixture.base,
        UpdateMode::Automatic,
        UpdateChannel::Stable,
    );
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "ready", |cx| {
        matches!(state(cx, &r), UpdateState::Ready(_))
    });
    r.updates.update(cx, |u, cx| u.toggle_install_on_quit(cx));
    assert!(r.updates.read_with(cx, |u, _| u.install_on_quit()));
}

#[gpui::test]
fn checksum_mismatch_fails_closed_and_try_again_downloads_again(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    let tag = format!("v{version}");
    let wrong = format!("{}  {name}\n", "0".repeat(64));
    fixture.release(&tag, false, &[(&name, b"pkg")], Some(&wrong));
    let r = rig(
        cx,
        &fixture.base,
        UpdateMode::Automatic,
        UpdateChannel::Stable,
    );
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "failed", |cx| {
        matches!(state(cx, &r), UpdateState::Failed { .. })
    });
    assert!(matches!(
        state(cx, &r),
        UpdateState::Failed {
            error: UpdateError::Checksum,
            release: Some(_)
        }
    ));
    assert!(!r.folder.path().join(&name).exists(), "nothing is kept");
    assert!(r.launched.lock().unwrap().is_empty());

    // a release without a line for the package fails closed too
    fixture.release(&tag, false, &[(&name, b"pkg")], Some(""));
    r.updates.update(cx, |u, cx| u.retry(cx));
    settle(cx, "failed again", |cx| {
        matches!(
            state(cx, &r),
            UpdateState::Failed {
                error: UpdateError::Unverified,
                ..
            }
        )
    });

    // fixed checksums: Try again gets it
    fixture.release(&tag, false, &[(&name, b"pkg")], None);
    r.updates.update(cx, |u, cx| u.retry(cx));
    settle(cx, "ready", |cx| {
        matches!(state(cx, &r), UpdateState::Ready(_))
    });
}

#[gpui::test]
fn broken_download_and_offline(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = newer();
    let name = package(&version);
    let tag = format!("v{version}");
    fixture.release(&tag, false, &[(&name, b"pkg")], None);
    // the connection breaks off after 1000 of 5000 bytes
    fixture.put_truncated(&format!("/download/{tag}/{name}"), vec![1u8; 1000], 5000);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "available", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
    r.updates.update(cx, |u, cx| u.download(cx));
    settle(cx, "download failed", |cx| {
        matches!(
            state(cx, &r),
            UpdateState::Failed {
                error: UpdateError::Download { .. },
                release: Some(_)
            }
        )
    });
    assert!(!r.folder.path().join(&name).exists());

    // nobody listens on this port
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let r = rig(cx, &base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "offline", |cx| {
        state(cx, &r)
            == UpdateState::Failed {
                error: UpdateError::Offline,
                release: None,
            }
    });
    // Try again checks again
    r.updates.update(cx, |u, cx| u.retry(cx));
    assert_eq!(state(cx, &r), UpdateState::Checking);
}

#[gpui::test]
fn a_used_up_request_limit_names_its_end_and_is_asked_again_then(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let reset = now + 600;
    fixture.limit(reset);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "limited", |cx| {
        state(cx, &r)
            == UpdateState::Failed {
                error: UpdateError::Limited {
                    until: reset * 1000,
                },
                release: None,
            }
    });

    let version = newer();
    let name = package(&version);
    fixture.release(&format!("v{version}"), false, &[(&name, b"pkg")], None);
    cx.executor().advance_clock(Duration::from_secs(500));
    cx.run_until_parked();
    assert!(matches!(state(cx, &r), UpdateState::Failed { .. }));
    cx.executor().advance_clock(Duration::from_secs(101));
    settle(cx, "asked again", |cx| {
        matches!(state(cx, &r), UpdateState::Available(_))
    });
}

/// GitHub answers 60 requests an hour per network: tests that ask it lock the developer's own app
/// out of its update check.
#[gpui::test]
fn an_app_with_fake_tools_does_not_look_for_updates(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let args = InitArgs {
        data_dir: Some(dir.path().to_path_buf()),
        tools: Some(Arc::new(FakeTools::new(None, false))),
        ..Default::default()
    };
    let app = cx.update(|cx| state::init(args, cx).unwrap());
    cx.run_until_parked();
    let now = app.updates.read_with(cx, |u, _| u.state().clone());
    assert_eq!(now, UpdateState::Idle);
}

#[gpui::test]
fn prereleases_only_on_beta_and_a_channel_switch_checks_again(cx: &mut TestAppContext) {
    let fixture = Fixture::start().unwrap();
    let version = format!("{}-beta.1", newer());
    let name = package(&version);
    fixture.release(&format!("v{version}"), true, &[(&name, b"pkg")], None);
    let r = rig(cx, &fixture.base, UpdateMode::Manual, UpdateChannel::Stable);
    r.updates.update(cx, |u, cx| u.check(cx));
    settle(cx, "idle after check", |cx| {
        state(cx, &r) == UpdateState::Idle
            && r.updates.read_with(cx, |u, _| u.last_checked().is_some())
    });
    r.settings.update(cx, |s, cx| {
        s.update(|s| s.update_channel = UpdateChannel::Beta, cx)
    });
    settle(
        cx,
        "beta offers it",
        |cx| matches!(state(cx, &r), UpdateState::Available(ref rel) if rel.version == version),
    );
}

#[gpui::test]
fn an_update_is_remembered_until_the_sheet_was_drawn(cx: &mut TestAppContext) {
    let (mode, channel) = (UpdateMode::Manual, UpdateChannel::Stable);
    let first = rig_after(cx, "", mode, channel, Some("0.0.1"));
    let (io, db) = (first.io.clone(), first.db.clone());
    settle(cx, "read", |cx| {
        first
            .updates
            .read_with(cx, |u, _| u.last_checked().is_some())
    });
    assert!(unseen(cx, &first).contains(&current_version()));
    // no window drew it (a minimized start, a quit): the next start still has it
    assert_eq!(stored(&first).as_deref(), Some("0.0.1"));
    let next = start(cx, &io, &db);
    assert!(!unseen(cx, &next).is_empty());
    assert_eq!(stored(&next).as_deref(), Some("0.0.1"));

    next.updates.update(cx, |u, cx| u.seen(cx));
    // a window closed and opened again asks the same entity
    assert!(unseen(cx, &next).is_empty());
    settle(cx, "stored", |_| {
        stored(&next).as_deref() == Some(current_version())
    });
    let later = start(cx, &io, &db);
    assert!(unseen(cx, &later).is_empty());
}

#[gpui::test]
fn a_first_install_the_same_version_and_a_downgrade_show_nothing(cx: &mut TestAppContext) {
    let (mode, channel) = (UpdateMode::Manual, UpdateChannel::Stable);
    for last in [None, Some(current_version()), Some("999.0.0")] {
        let r = rig_after(cx, "", mode, channel, last);
        settle(cx, "read", |cx| {
            r.updates.read_with(cx, |u, _| u.last_checked().is_some())
        });
        assert!(unseen(cx, &r).is_empty(), "{last:?}");
        settle(cx, "stored at once", |_| {
            stored(&r).as_deref() == Some(current_version())
        });
    }
}
