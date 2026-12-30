use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::process::CommandExt as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::command::{Command, parse};
use crate::packed::{Packed, bundle};
use crate::setup::{Request, install};
use crate::system::{Pc, Root};
use crate::{Fault, TEST, place, remove::remove, shortcut};

pub(crate) mod fault {
    use std::cell::Cell;
    use std::io;

    thread_local! {
        static LEFT: Cell<usize> = const { Cell::new(0) };
        static CUT: Cell<bool> = const { Cell::new(false) };
        static SEEN: Cell<usize> = const { Cell::new(0) };
    }

    /// The `nth` change from now fails, or (`cut`) the process dies there. 0: none.
    pub(crate) fn arm(nth: usize, cut: bool) {
        LEFT.set(nth);
        CUT.set(cut);
        SEEN.set(0);
    }

    /// Changes asked for since `arm`.
    pub(crate) fn seen() -> usize {
        SEEN.get()
    }

    pub(crate) fn step() -> io::Result<()> {
        SEEN.set(SEEN.get() + 1);
        let left = LEFT.get();
        if left == 0 {
            return Ok(());
        }
        LEFT.set(left - 1);
        if left > 1 {
            return Ok(());
        }
        if CUT.get() {
            // nothing runs after a kill, not even the undoing: it unwinds past it
            std::panic::resume_unwind(Box::new("cut"));
        }
        Err(io::Error::other("injected"))
    }
}

type Tree = Vec<(String, Vec<u8>)>;

fn tree(of: &[(&str, &str)]) -> Tree {
    of.iter()
        .map(|(p, b)| (p.to_string(), b.as_bytes().to_vec()))
        .collect()
}

fn old_tree() -> Tree {
    tree(&[
        ("LICENSE", "old licence"),
        ("python/Lib/a.py", "old a"),
        ("python/Lib/gone.py", "old gone"),
        ("python314.dll", "old dll"),
        ("ytdlpd.exe", "old exe"),
    ])
}

fn new_tree() -> Tree {
    tree(&[
        ("LICENSE", "new licence"),
        ("python/Lib/a.py", "new a"),
        ("python/Lib/b.py", "new b"),
        ("python315.dll", "new dll"),
        ("ytdlpd.exe", "new exe"),
    ])
}

fn write_tree(root: &Path, files: &Tree) {
    for (path, bytes) in files {
        let at = root.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, bytes).unwrap();
    }
}

/// Every file below `root`, by relative path, sorted.
fn read_tree(root: &Path) -> Tree {
    fn walk(root: &Path, at: &Path, out: &mut Tree) {
        let Ok(entries) = fs::read_dir(at) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((name, fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = vec![];
    walk(root, root, &mut out);
    out.sort();
    out
}

fn payload(files: &Tree, version: &str) -> Vec<u8> {
    let stage = tempfile::tempdir().unwrap();
    write_tree(stage.path(), files);
    bundle(stage.path(), version).unwrap()
}

/// A PC of its own: folders under the temp folder and keys under a scratch key, gone on drop.
struct Fake {
    folder: tempfile::TempDir,
    pc: Pc,
    base: String,
}

impl Fake {
    fn new() -> Fake {
        static N: AtomicUsize = AtomicUsize::new(0);
        let folder = tempfile::tempdir().unwrap();
        let base = format!(
            r"Software\ytdlpd-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        );
        let at = |s: &str| folder.path().join(s);
        let pc = Pc {
            names: TEST,
            user: Root::scratch(format!(r"{base}\user")),
            machine: Root::scratch(format!(r"{base}\machine")),
            menu: [at("menu"), at("all-menu")],
            desktop: [at("desktop"), at("all-desktop")],
            programs: [at("programs"), at("all-programs")],
        };
        Fake { folder, pc, base }
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.folder.path().join(sub)
    }

    fn entry(&self) -> String {
        format!(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
            TEST.key
        )
    }

    fn setup(&self, files: &Tree, version: &str, request: &Request) -> Result<PathBuf, Fault> {
        let data = payload(files, version);
        install(&self.pc, &Packed::read(&data)?, request, &mut |_| {})
    }

    fn req(&self, dir: &str) -> Request {
        Request {
            dir: Some(self.path(dir)),
            ..Request::default()
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = Root::scratch(self.base.clone()).delete("");
    }
}

#[test]
fn pack_and_unpack_give_the_same_tree() {
    let mut files = new_tree();
    // more than one compressed block
    files.push((
        "python/big.bin".into(),
        (0..40u32 << 20).map(|i| (i % 251) as u8).collect(),
    ));
    files.push(("python/empty".into(), vec![]));
    files.sort();
    let data = payload(&files, "1.2.3");
    let packed = Packed::read(&data).unwrap();
    assert_eq!(packed.version(), "1.2.3");
    let out = tempfile::tempdir().unwrap();
    let to = out.path().join("to");
    packed.unpack(&to, &|_| true, &mut |_, _| {}).unwrap();
    assert!(read_tree(&to) == files);
    let some = out.path().join("some");
    packed
        .unpack(
            &some,
            &|p| p.ends_with(".exe") || p.ends_with(".dll"),
            &mut |_, _| {},
        )
        .unwrap();
    assert_eq!(
        read_tree(&some)
            .iter()
            .map(|f| f.0.clone())
            .collect::<Vec<_>>(),
        ["python315.dll", "ytdlpd.exe"]
    );
}

#[test]
fn a_damaged_or_cut_payload_changes_nothing() {
    let fake = Fake::new();
    fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
    let good = payload(&new_tree(), "2.0.0");
    let mut broken: Vec<Vec<u8>> = [0, 4, 20, good.len() / 2, good.len() - 1]
        .iter()
        .map(|&n| good[..n].to_vec())
        .collect();
    broken.push([good.clone(), vec![0]].concat());
    for at in (0..good.len()).step_by(7) {
        let mut bad = good.clone();
        bad[at] ^= 0x40;
        broken.push(bad);
    }
    for bad in &broken {
        let done =
            Packed::read(bad).and_then(|p| install(&fake.pc, &p, &fake.req("app"), &mut |_| {}));
        // a flipped bit in the compressed stream may leave the content as it was
        if done.is_err() {
            assert!(read_tree(&fake.path("app")) == old_tree());
        } else {
            assert!(read_tree(&fake.path("app")) == new_tree());
            fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
        }
    }
    // nothing there before: a failed run leaves no folder behind
    let fresh = fake.path("fresh");
    for bad in &broken {
        let done =
            Packed::read(bad).and_then(|p| install(&fake.pc, &p, &fake.req("fresh"), &mut |_| {}));
        if done.is_err() {
            assert!(!fresh.exists());
        } else {
            fs::remove_dir_all(&fresh).unwrap();
        }
    }
}

#[test]
fn a_path_that_leaves_the_folder_is_refused() {
    let good = payload(&tree(&[("aaaaaaaaaaaa", "x")]), "1.0.0");
    let at = good.windows(12).position(|w| w == b"aaaaaaaaaaaa").unwrap();
    for bad in [
        r"../aaaaaaaaa",
        r"a/../../aaaa",
        r"/aaaaaaaaaaa",
        r"C:/aaaaaaaaa",
        r"..\aaaaaaaaa",
        r"a/./aaaaaaaa",
        r"a//aaaaaaaaa",
        r"aaaaaaaaaa..",
        r"aaaaaaaaaaa:",
        r".ytdlpd-old/",
    ] {
        let mut data = good.clone();
        data[at..at + 12].copy_from_slice(bad.as_bytes());
        assert!(matches!(Packed::read(&data), Err(Fault::Damaged)), "{bad}");
    }
}

/// What the folder holds afterwards, but for the foreign file: one of the two, whole.
fn whole(dir: &Path) -> &'static str {
    let mut got = read_tree(dir);
    let foreign = got
        .iter()
        .position(|f| f.0 == "mine.txt")
        .expect("foreign file");
    assert_eq!(got.remove(foreign).1, b"mine");
    if got == old_tree() {
        "old"
    } else if got == new_tree() {
        "new"
    } else {
        panic!("a mix: {:?}", got.iter().map(|f| &f.0).collect::<Vec<_>>())
    }
}

const NAMES: [&str; 4] = ["LICENSE", "python", "python314.dll", "ytdlpd.exe"];

fn put_new(dir: &Path, data: &[u8]) -> Result<(), Fault> {
    let before: Vec<String> = NAMES.map(String::from).into();
    place::put(dir, &Packed::read(data).unwrap(), &before, &mut |_, _| {})
}

fn lay_old(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
    write_tree(dir, &old_tree());
    fs::write(dir.join("mine.txt"), "mine").unwrap();
}

#[test]
fn every_failing_change_leaves_the_old_version_whole() {
    let out = tempfile::tempdir().unwrap();
    let dir = out.path().join("app");
    let data = payload(&new_tree(), "2.0.0");
    for nth in 1.. {
        lay_old(&dir);
        fault::arm(nth, false);
        let done = put_new(&dir, &data);
        let seen = fault::seen();
        fault::arm(0, false);
        if seen < nth {
            done.unwrap();
            assert_eq!(whole(&dir), "new");
            assert!(nth > 12, "only {nth} steps");
            break;
        }
        // the last steps only clear away: the new version is already in, the next run finishes
        if done.is_ok() {
            place::recover(&dir).unwrap();
        }
        assert_eq!(
            whole(&dir),
            if done.is_ok() { "new" } else { "old" },
            "step {nth}"
        );
    }
}

#[test]
fn a_run_cut_off_anywhere_is_put_right_by_the_next_one() {
    let out = tempfile::tempdir().unwrap();
    let dir = out.path().join("app");
    let data = payload(&new_tree(), "2.0.0");
    let cut = |work: &dyn Fn()| catch_unwind(AssertUnwindSafe(work)).is_err();
    let mut nth = 0;
    let (mut old, mut new) = (0, 0);
    loop {
        nth += 1;
        lay_old(&dir);
        fault::arm(nth, true);
        let died = cut(&|| put_new(&dir, &data).unwrap());
        fault::arm(0, false);
        if !died {
            break;
        }
        // and the recovery itself is cut off at every one of its own steps
        for again in 1.. {
            fault::arm(again, true);
            let died = cut(&|| place::recover(&dir).unwrap());
            fault::arm(0, false);
            if !died {
                break;
            }
        }
        match whole(&dir) {
            "old" => old += 1,
            _ => new += 1,
        }
        assert!(!dir.join(".ytdlpd-old").exists() && !dir.join(".ytdlpd-new").exists());
    }
    assert!(old > 0 && new > 0, "{old} {new}");
}

#[test]
fn a_whole_setup_that_fails_anywhere_can_be_run_again() {
    let data = payload(&new_tree(), "2.0.0");
    for cut in [false, true] {
        for nth in 1.. {
            let fake = Fake::new();
            fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
            fs::write(fake.path("app/mine.txt"), "mine").unwrap();
            let run = || {
                let request = Request {
                    desktop: true,
                    ..fake.req("app")
                };
                install(
                    &fake.pc,
                    &Packed::read(&data).unwrap(),
                    &request,
                    &mut |_| {},
                )
            };
            fault::arm(nth, cut);
            let done = catch_unwind(AssertUnwindSafe(run));
            let seen = fault::seen();
            fault::arm(0, false);
            if seen < nth {
                done.unwrap().unwrap();
                break;
            }
            if matches!(done, Ok(Err(_))) {
                whole(&fake.path("app"));
            }
            run().unwrap_or_else(|e| panic!("step {nth} cut {cut}: {e}"));
            assert_eq!(whole(&fake.path("app")), "new", "step {nth} cut {cut}");
            assert_eq!(fake.pc.at(&fake.path("app")).unwrap().version, "2.0.0");
        }
    }
}

fn no_window() -> std::process::Command {
    let mut cmd = std::process::Command::new("cmd");
    cmd.creation_flags(0x0800_0000);
    cmd
}

fn junction(at: &Path, to: &Path) {
    let at: PathBuf = at.components().collect();
    let made = no_window()
        .args(["/c", "mklink", "/J"])
        .arg(at)
        .arg(to)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

#[test]
fn a_junction_is_never_followed_out_of_the_folder() {
    let fake = Fake::new();
    let outside = fake.path("outside");
    write_tree(&outside, &tree(&[("precious.txt", "keep")]));
    fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
    junction(&fake.path("app/python/link"), &outside);
    fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    junction(&fake.path("app/python/link"), &outside);
    junction(&fake.path("app/.ytdlpd-new"), &outside);
    fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
    junction(&fake.path("app/python/link"), &outside);
    let data = fake.path("data");
    fs::create_dir_all(&data).unwrap();
    junction(&data.join("link"), &outside);
    let linked = fake.path("linked-data");
    junction(&linked, &outside);
    let left = remove(
        &fake.pc,
        &fake.path("app"),
        &[data.clone(), linked.clone()],
        &[],
    )
    .unwrap();
    assert_eq!(left, [linked]);
    assert!(!data.exists() && !fake.path("app").exists());
    assert!(read_tree(&outside) == tree(&[("precious.txt", "keep")]));
}

#[test]
fn a_planted_plan_moves_nothing_out_of_the_folder() {
    let fake = Fake::new();
    let (dir, outside) = (fake.path("app"), fake.path("outside"));
    write_tree(&outside, &tree(&[("precious.txt", "keep")]));
    fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
    // anybody who may write to the folder can leave this for the next setup, which may be an
    // administrator's
    write_tree(
        &dir,
        &tree(&[("evil.dll", "e"), (".ytdlpd-old/plan", "0 evil.dll\n")]),
    );
    junction(&dir.join(".ytdlpd-new"), &outside);
    fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    assert!(read_tree(&outside) == tree(&[("precious.txt", "keep")]));
}

#[test]
fn the_setup_tells_windows() {
    let fake = Fake::new();
    let dir = fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    let (root, entry) = (&fake.pc.user, fake.entry());
    let exe = dir.join("ytdlpd.exe");
    let value = |name: &str| root.text(&entry, name);
    assert_eq!(value("DisplayName").unwrap(), "ytdlpd Test");
    assert_eq!(value("DisplayVersion").unwrap(), "2.0.0");
    assert_eq!(value("InstallLocation").unwrap(), dir.display().to_string());
    assert_eq!(
        value("UninstallString").unwrap(),
        format!("\"{}\" --uninstall", exe.display())
    );
    // what winget and company tools run: no window, the data stays
    assert_eq!(
        value("QuietUninstallString").unwrap(),
        format!("\"{}\" --uninstall --quiet", exe.display())
    );
    assert_eq!(value("DisplayIcon").unwrap(), exe.display().to_string());
    let installed = fake.pc.at(&dir).unwrap();
    assert!(!installed.all);
    assert_eq!(
        installed.files,
        ["LICENSE", "python", "python315.dll", "ytdlpd.exe"]
    );
    assert_eq!(
        root.text(r"Software\Classes\ytdlpd-test\shell\open\command", "")
            .unwrap(),
        format!("\"{}\" add \"%1\"", exe.display())
    );
    let link = fake.pc.menu[0].join(r"ytdlpd Test\ytdlpd Test.lnk");
    assert!(crate::same(&shortcut::target(&link).unwrap(), &exe));
    assert!(!fake.pc.desktop[0].join("ytdlpd Test.lnk").exists());
    assert!(!fake.pc.machine.has(&entry));
    let request = Request {
        desktop: true,
        ..Request::default()
    };
    fake.setup(&new_tree(), "2.0.1", &request).unwrap();
    assert!(fake.pc.desktop[0].join("ytdlpd Test.lnk").exists());
    // an existing desktop shortcut stays without the tick
    fake.setup(&new_tree(), "2.0.2", &Request::default())
        .unwrap();
    assert!(fake.pc.desktop[0].join("ytdlpd Test.lnk").exists());
    assert_eq!(fake.pc.at(&dir).unwrap().version, "2.0.2");
}

#[test]
fn the_mode_and_folder_of_the_install_that_is_there_are_kept() {
    let fake = Fake::new();
    let dir = fake.path("all-programs").join("ytdlpd Test");
    assert_eq!(
        fake.setup(
            &new_tree(),
            "1.0.0",
            &Request {
                all: Some(true),
                ..Request::default()
            }
        )
        .unwrap(),
        dir
    );
    fake.setup(&new_tree(), "1.0.1", &Request::default())
        .unwrap();
    assert!(fake.pc.at(&dir).unwrap().all);
    assert!(!fake.pc.user.has(&fake.entry()));
    let other = Fake::new();
    assert_eq!(
        other
            .setup(&new_tree(), "1.0.0", &Request::default())
            .unwrap(),
        other.path("programs").join("ytdlpd Test")
    );
}

#[test]
fn an_inno_copy_is_taken_over() {
    let fake = Fake::new();
    let dir = fake.path("app");
    write_tree(&dir, &old_tree());
    for name in [
        "unins000.exe",
        "unins000.dat",
        "unins000.msg",
        "unins001.exe",
        "mine.txt",
    ] {
        fs::write(dir.join(name), "x").unwrap();
    }
    let (root, entry) = (&fake.pc.user, fake.entry());
    let uninstall = format!("\"{}\"", dir.join("unins000.exe").display());
    for (name, value) in [
        ("InstallLocation", format!("{}\\", dir.display())),
        ("UninstallString", uninstall.clone()),
        ("QuietUninstallString", format!("{uninstall} /SILENT")),
        ("Inno Setup: App Path", dir.display().to_string()),
        ("Inno Setup: Icon Group", "ytdlpd".into()),
        ("DisplayVersion", "1.1.1".into()),
    ] {
        root.set(&entry, name, &value).unwrap();
    }
    assert!(
        fake.pc.at(&dir).is_some(),
        "an Inno copy counts as installed"
    );
    fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    let names: Vec<_> = read_tree(&dir).into_iter().map(|f| f.0).collect();
    assert!(!names.contains(&"unins000.exe".into()) && !names.contains(&"unins000.dat".into()));
    assert!(!names.contains(&"unins000.msg".into()));
    // not the one the entry named: somebody else's
    assert!(names.contains(&"unins001.exe".into()) && names.contains(&"mine.txt".into()));
    let quiet = root.text(&entry, "QuietUninstallString").unwrap();
    assert!(
        quiet.ends_with(r#"ytdlpd.exe" --uninstall --quiet"#),
        "{quiet}"
    );
    for gone in ["Inno Setup: App Path", "Inno Setup: Icon Group"] {
        assert_eq!(root.text(&entry, gone), None, "{gone}");
    }
}

#[test]
fn a_folder_with_a_python_of_its_own_is_refused() {
    let fake = Fake::new();
    let dir = fake.path("tools");
    write_tree(
        &dir,
        &tree(&[("python/mine.py", "mine"), ("note.txt", "n")]),
    );
    let before = read_tree(&dir);
    assert!(matches!(
        fake.setup(&new_tree(), "1.0.0", &fake.req("tools")),
        Err(Fault::Folder(_))
    ));
    assert!(read_tree(&dir) == before);
    assert!(!fake.pc.user.has(&fake.entry()));
    for bad in [r"\\server\share\ytdlpd", "relative"] {
        let request = Request {
            dir: Some(bad.into()),
            ..Request::default()
        };
        assert!(matches!(
            fake.setup(&new_tree(), "1.0.0", &request),
            Err(Fault::Folder(_))
        ));
    }
}

#[test]
fn an_open_ytdlpd_is_left_alone() {
    let fake = Fake::new();
    let dir = fake.setup(&old_tree(), "1.0.0", &fake.req("app")).unwrap();
    // what a running program does to its file: others may read it, nobody may write it
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(dir.join("ytdlpd.exe"))
        .unwrap();
    assert!(matches!(
        fake.setup(&new_tree(), "2.0.0", &fake.req("app")),
        Err(Fault::Open)
    ));
    assert!(matches!(remove(&fake.pc, &dir, &[], &[]), Err(Fault::Open)));
    drop(held);
    assert!(read_tree(&dir) == old_tree());
}

#[test]
fn removal_takes_only_what_the_setup_brought() {
    let fake = Fake::new();
    let request = Request {
        desktop: true,
        ..fake.req("app")
    };
    let dir = fake.setup(&new_tree(), "2.0.0", &request).unwrap();
    fs::write(dir.join("mine.txt"), "mine").unwrap();
    fs::write(dir.join("python27.dll"), "mine").unwrap();
    let data = fake.path("data");
    write_tree(&data, &tree(&[("settings.json", "{}")]));
    // somebody else's shortcut of the same name stays
    let other = fake.pc.desktop[1].join("ytdlpd Test.lnk");
    shortcut::make(&other, &fake.path("elsewhere.exe")).unwrap();
    assert_eq!(
        remove(&fake.pc, &dir, &[], &[]).unwrap(),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        read_tree(&dir),
        tree(&[("mine.txt", "mine"), ("python27.dll", "mine")])
    );
    assert!(data.join("settings.json").exists() && other.exists());
    assert!(!fake.pc.user.has(&fake.entry()));
    assert!(!fake.pc.user.has(r"Software\Classes\ytdlpd-test"));
    assert!(!fake.pc.menu[0].join("ytdlpd Test").exists());
    assert!(!fake.pc.desktop[0].join("ytdlpd Test.lnk").exists());
    assert!(matches!(
        remove(&fake.pc, &dir, &[], &[]),
        Err(Fault::Folder(_))
    ));
}

#[test]
fn the_box_deletes_data_but_never_the_downloads() {
    let fake = Fake::new();
    let dir = fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    let (config, data) = (fake.path("config"), fake.path("data"));
    let cache = data.join("cache");
    write_tree(&config, &tree(&[("settings.json", "{}")]));
    write_tree(
        &data,
        &tree(&[("cache/x", "x"), ("Downloads/video.mp4", "v")]),
    );
    let keep = [data.join("Downloads")];
    let folders = [config.clone(), cache.clone(), data.clone()];
    let left = remove(&fake.pc, &dir, &folders, &keep).unwrap();
    assert_eq!(left, std::slice::from_ref(&data));
    assert!(!config.exists() && !cache.exists());
    assert_eq!(read_tree(&data), tree(&[("Downloads/video.mp4", "v")]));
}

#[test]
fn an_install_for_everyone_keeps_every_users_data() {
    let fake = Fake::new();
    let request = Request {
        all: Some(true),
        ..fake.req("app")
    };
    let dir = fake.setup(&new_tree(), "2.0.0", &request).unwrap();
    let data = fake.path("data");
    write_tree(&data, &tree(&[("settings.json", "{}")]));
    remove(&fake.pc, &dir, std::slice::from_ref(&data), &[]).unwrap();
    assert!(data.join("settings.json").exists() && !dir.exists());
}

#[test]
fn a_folder_written_another_way_is_the_same_folder() {
    let fake = Fake::new();
    let dir = fake.setup(&new_tree(), "2.0.0", &fake.req("app")).unwrap();
    let other = PathBuf::from(dir.display().to_string().to_uppercase().replace('\\', "/") + "/");
    remove(&fake.pc, &other, &[], &[]).unwrap();
    assert!(
        !fake.pc.user.has(r"Software\Classes\ytdlpd-test"),
        "the link scheme stayed"
    );
    assert!(!dir.exists());
}

#[test]
fn a_removal_that_fails_anywhere_can_be_run_again() {
    for cut in [false, true] {
        for nth in 1.. {
            let fake = Fake::new();
            let request = Request {
                desktop: true,
                ..fake.req("app")
            };
            let dir = fake.setup(&new_tree(), "2.0.0", &request).unwrap();
            fs::write(dir.join("mine.txt"), "mine").unwrap();
            fault::arm(nth, cut);
            let done = catch_unwind(AssertUnwindSafe(|| remove(&fake.pc, &dir, &[], &[])));
            let seen = fault::seen();
            fault::arm(0, false);
            if seen < nth {
                done.unwrap().unwrap();
                break;
            }
            // the entry stays until the rest is gone, so the removal can be started again
            assert!(fake.pc.at(&dir).is_some(), "step {nth} cut {cut}");
            remove(&fake.pc, &dir, &[], &[])
                .unwrap_or_else(|e| panic!("step {nth} cut {cut}: {e}"));
            assert_eq!(
                read_tree(&dir),
                tree(&[("mine.txt", "mine")]),
                "step {nth} cut {cut}"
            );
            assert!(!fake.pc.menu[0].join("ytdlpd Test").exists());
            assert!(!fake.pc.desktop[0].join("ytdlpd Test.lnk").exists());
            assert!(!fake.pc.user.has(r"Software\Classes\ytdlpd-test"));
        }
    }
}

#[test]
fn for_everyone_the_users_own_registry_names_nothing_to_delete() {
    let fake = Fake::new();
    let request = Request {
        all: Some(true),
        ..fake.req("app")
    };
    let dir = fake.path("app");
    write_tree(&dir, &tree(&[("precious.txt", "p"), ("ytdlpd.exe", "old")]));
    let entry = fake.entry();
    for (name, value) in [
        ("InstallLocation", dir.display().to_string()),
        ("YtdlpdFiles", "precious.txt".into()),
    ] {
        fake.pc.user.set(&entry, name, &value).unwrap();
    }
    fake.setup(&new_tree(), "2.0.0", &request).unwrap();
    assert!(dir.join("precious.txt").exists());
}

fn line(text: &str) -> Command {
    parse(&text.encode_utf16().collect::<Vec<_>>())
}

#[test]
fn the_update_cards_command_line_of_1_1_1() {
    // the format of crates/state/src/updates/apply.rs at v1.1.1, as ShellExecuteExW hands it over
    for (all, switch) in [(None, ""), (Some(true), "/ALLUSERS ")] {
        let got = line(&format!(
            "\"C:\\c\\updates\\s.exe\" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART {switch}/DIR=\"{}\" /LOG=\"{}\" /PROGRESS=\"{}\"",
            r"C:\Program Files\ytdlpd",
            r"C:\Users\A B\AppData\Local\ytdlpd\updates\setup.log",
            r"C:\Users\A B\AppData\Local\ytdlpd\updates\setup.progress",
        ));
        assert_eq!(
            got,
            Command {
                quiet: true,
                all,
                dir: Some(r"C:\Program Files\ytdlpd".into()),
                log: Some(r"C:\Users\A B\AppData\Local\ytdlpd\updates\setup.log".into()),
                progress: Some(r"C:\Users\A B\AppData\Local\ytdlpd\updates\setup.progress".into()),
                desktop: false,
                extract: None,
            }
        );
    }
}

#[test]
fn the_rest_of_the_command_line() {
    assert_eq!(line("setup.exe"), Command::default());
    let got =
        line(r#"setup.exe /silent /CurrentUser /desktopicon=1 /SP- /TASKS="a b" /dir="D:\" extra"#);
    assert_eq!(
        got,
        Command {
            quiet: true,
            all: Some(false),
            dir: Some(r"D:\".into()),
            desktop: true,
            ..Command::default()
        }
    );
    assert_eq!(
        line(r#""C:\a b\s.exe" /DIR=C:\x /DESKTOPICON=0"#).dir,
        Some(r"C:\x".into())
    );
}

#[test]
fn the_packaging_can_ask_for_the_files_alone() {
    let line: Vec<u16> = r#"s.exe /VERYSILENT /EXTRACT="C:\a b\c""#.encode_utf16().collect();
    assert_eq!(parse(&line).extract, Some(r"C:\a b\c".into()));
}

#[test]
fn a_short_name_is_the_same_path() {
    let short = Path::new(r"C:\PROGRA~1");
    if !short.exists() {
        return; // a drive without short names
    }
    let long = PathBuf::from(std::env::var_os("ProgramFiles").unwrap());
    assert!(crate::same(short, &long));
    // as after a removal, when the program and its folder are gone
    let gone = r"no such folder\ytdlpd.exe";
    assert!(crate::same(&short.join(gone), &long.join(gone)));
    assert!(!crate::same(&short.join(gone), &long.join("other")));
}

#[test]
fn a_folder_goes_after_its_program_has_ended() {
    let base = tempfile::tempdir().unwrap();
    // signs that mean something to cmd
    let folder = base.path().join("a & b %TEMP% ^ !x! (1)");
    fs::create_dir_all(folder.join("in")).unwrap();
    fs::write(folder.join("in").join("file"), "x").unwrap();
    fs::write(base.path().join("stays"), "x").unwrap();
    crate::system::delete_later(&folder).unwrap();
    assert!(folder.exists(), "not at once");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while folder.exists() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!folder.exists());
    assert!(base.path().join("stays").exists());
}
