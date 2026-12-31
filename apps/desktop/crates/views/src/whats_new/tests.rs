//! The sheet inside a whole Workspace, headless.
use std::sync::Arc;
use std::time::Duration;

use domain::{Clock as _, SystemClock};
use gpui::{
    ClipboardItem, Entity, Focusable as _, Modifiers, Pixels, TestAppContext, VisualTestContext,
    px, size,
};
use router::Destination;
use state::{AppState, FakeBackend, FakeTools, InitArgs, Io, Scene, updates::changelog};
use storage::{Db, Paths};

use super::ShowWhatsNew;
use crate::downloads::Key;
use crate::workspace::Workspace;

pub(crate) struct Rig {
    app: AppState,
    dir: tempfile::TempDir,
}

impl Rig {
    /// The version the database says ran last.
    fn stored(&self) -> Option<String> {
        let db = self.db();
        self.app
            .io
            .handle()
            .block_on(db.state_get("updates_last_version"))
            .unwrap()
    }

    fn db(&self) -> Db {
        let file = Paths::resolve(Some(self.dir.path())).db_file();
        self.app
            .io
            .handle()
            .block_on(Db::open(&file, "test"))
            .unwrap()
    }
}

/// An app over a database that version `last` used, with a few downloads in it.
pub(crate) fn rig(cx: &mut TestAppContext, last: &str, first_run: bool) -> Rig {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::resolve(Some(dir.path()));
    paths.ensure().unwrap();
    let io = Io::new().unwrap();
    io.handle().block_on(async {
        let db = Db::open(&paths.db_file(), "test").await.unwrap();
        db.state_set("updates_last_version", last).await.unwrap();
        if !first_run {
            db.state_set("first_run_done", "1").await.unwrap();
            let rows = state::fake::seed_rows(Scene::Downloading, SystemClock.now_ms());
            db.seed_downloads(&rows).await.unwrap();
        }
    });
    let data = dir.path().to_path_buf();
    let tools = FakeTools::new(None, first_run);
    // installs fail, so Getting ready stays up
    tools.fail_first(usize::MAX);
    let app = cx.update(|cx| {
        let settings = Default::default();
        ui::Theme::init(
            crate::look_of(&settings, None),
            &crate::overrides_of(&settings, None),
            cx,
        );
        cx.set_reduce_motion(true);
        cx.bind_keys(input::bindings());
        router::init(Destination::Downloads, cx);
        let args = InitArgs {
            data_dir: Some(data),
            backend: Some(Arc::new(FakeBackend::manual())),
            tools: Some(Arc::new(tools)),
            ..Default::default()
        };
        state::init(args, cx).unwrap()
    });
    Rig { app, dir }
}

fn settle(
    cx: &mut VisualTestContext,
    what: &str,
    mut cond: impl FnMut(&mut VisualTestContext) -> bool,
) {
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

/// Lets whatever is under way (database reads, the tool check, frames) finish.
pub(crate) fn rest(cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn window<'a>(
    cx: &'a mut TestAppContext,
    scene: Option<&'static str>,
    wide: f32,
    high: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (view, cx) =
        cx.add_window_view(|window, cx| Workspace::new(router::trail(cx), scene, window, cx));
    cx.simulate_resize(size(px(wide), px(high)));
    (view, cx)
}

fn is_open(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |w, cx| w.sheet.read(cx).is_open())
}

fn has_focus(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let focus = view.read(cx).sheet.read(cx).focus.clone();
        focus.contains_focused(window, cx)
    })
}

/// A window with the list up, and the sheet opened the way Settings > About does.
fn asked<'a>(
    cx: &'a mut TestAppContext,
    rig: &Rig,
    wide: f32,
    high: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let _ = rig;
    let (view, cx) = window(cx, None, wide, high);
    rest(cx);
    cx.dispatch_action(ShowWhatsNew);
    settle(cx, "sheet", |cx| is_open(&view, cx));
    (view, cx)
}

#[gpui::test]
fn after_an_update_it_opens_by_itself_and_only_once(cx: &mut TestAppContext) {
    let rig = rig(cx, "0.0.1", false);
    let (view, visual) = window(cx, None, 1100., 720.);
    settle(visual, "sheet", |cx| is_open(&view, cx));
    assert!(has_focus(&view, visual));
    settle(visual, "drawn and stored", |_| {
        rig.stored().as_deref() == Some(state::updates::current_version())
    });
    // the window closed and opened again
    visual.update(|window, _| window.remove_window());
    let (view, visual) = window(cx, None, 1100., 720.);
    rest(visual);
    assert!(!is_open(&view, visual));
}

#[gpui::test]
fn a_pinned_scene_never_opens_it_by_itself(cx: &mut TestAppContext) {
    let rig = rig(cx, "0.0.1", false);
    let (view, visual) = window(cx, Some("logs"), 1100., 720.);
    rest(visual);
    assert!(!is_open(&view, visual));
    assert_eq!(rig.stored().as_deref(), Some("0.0.1"));
}

#[gpui::test]
fn the_welcome_page_never_has_it(cx: &mut TestAppContext) {
    let rig = rig(cx, "0.0.1", true);
    let (view, visual) = window(cx, None, 1100., 720.);
    settle(visual, "welcome", |cx| {
        cx.update(|_, cx| router::trail(cx).read(cx).current() == Destination::Welcome)
    });
    rest(visual);
    assert!(!is_open(&view, visual));
    assert_eq!(rig.stored().as_deref(), Some("0.0.1"));
}

#[gpui::test]
fn settings_about_opens_it(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = window(cx, None, 1100., 720.);
    rest(visual);
    visual.update(|_, cx| router::navigate(Destination::Settings(router::SettingsPage::About), cx));
    rest(visual);
    let button = visual
        .debug_bounds("about-whats-new")
        .expect("no button on About");
    visual.simulate_click(button.center(), Modifiers::default());
    settle(visual, "sheet", |cx| is_open(&view, cx));
    drop(rig);
}

#[gpui::test]
fn escape_closes_it_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = window(cx, None, 1100., 720.);
    rest(visual);
    let before = visual.update(|window, cx| window.focused(cx));
    assert!(before.is_some());
    visual.dispatch_action(ShowWhatsNew);
    settle(visual, "sheet", |cx| is_open(&view, cx));
    assert!(has_focus(&view, visual));
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(!is_open(&view, visual));
    assert!(visual.update(|window, cx| window.focused(cx)) == before);
    drop(rig);
}

#[gpui::test]
fn a_dialog_over_it_takes_escape_first(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = window(cx, None, 1100., 720.);
    rest(visual);
    // every row ticked, then their files: the list asks first
    view.clone().update_in(visual, |w, window, cx| {
        w.downloads.update(cx, |d, cx| {
            d.key(Key::TickAll, window, cx);
            d.key(Key::DeleteFile, window, cx);
        })
    });
    rest(visual);
    let asking =
        |cx: &mut VisualTestContext| view.read_with(cx, |w, cx| w.downloads.read(cx).confirming());
    assert!(asking(visual));
    visual.dispatch_action(ShowWhatsNew);
    settle(visual, "sheet", |cx| is_open(&view, cx));
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert!(!asking(visual));
    assert!(is_open(&view, visual));
    drop(rig);
}

#[gpui::test]
fn a_click_beside_it_closes_it_and_still_counts(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = asked(cx, &rig, 1100., 720.);
    let sheet = visual.debug_bounds("whats-new").unwrap();
    visual.simulate_click(
        sheet.origin + gpui::point(px(4.), px(4.)),
        Modifiers::default(),
    );
    visual.run_until_parked();
    assert!(is_open(&view, visual));
    // the first rows of the list still show above it
    let title = visual.debug_bounds("row-title").unwrap();
    let row = gpui::point(title.left() + px(4.), px(200.));
    assert!(row.y < sheet.top(), "{sheet:?}");
    visual.simulate_click(row, Modifiers::default());
    visual.run_until_parked();
    assert!(!is_open(&view, visual));
    assert!(view.read_with(visual, |w, cx| w.downloads.read(cx).has_selection()));
}

#[gpui::test]
fn a_pasted_link_closes_it_and_still_arrives(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = asked(cx, &rig, 1100., 720.);
    visual.write_to_clipboard(ClipboardItem::new_string("https://example.com/v/1".into()));
    visual.simulate_keystrokes("ctrl-v");
    visual.run_until_parked();
    assert!(!is_open(&view, visual));
    view.clone().update_in(visual, |w, window, cx| {
        let intake = w.downloads.read(cx).intake.clone();
        assert!(intake.read(cx).text().contains("https://example.com/v/1"));
        // and the focus stays where the link went
        assert!(intake.focus_handle(cx).is_focused(window));
    });
    // pasted into the link field itself
    visual.dispatch_action(ShowWhatsNew);
    settle(visual, "sheet", |cx| is_open(&view, cx));
    view.clone().update_in(visual, |w, window, cx| {
        let intake = w.downloads.read(cx).intake.clone();
        intake.update(cx, |input, cx| input.focus(window, cx));
    });
    visual.simulate_keystrokes("ctrl-v");
    visual.run_until_parked();
    assert!(!is_open(&view, visual));
}

#[gpui::test]
fn the_arrows_and_page_keys_scroll_it_not_the_list(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = window(cx, None, 700., 420.);
    rest(visual);
    view.update_in(visual, |w, window, cx| {
        w.sheet
            .update(cx, |s, cx| s.open(changelog::entries(), window, cx))
    });
    rest(visual);
    let at = |cx: &mut VisualTestContext| view.read_with(cx, |w, cx| w.sheet.read(cx).scrolled(cx));
    assert_eq!(at(visual), 0.);
    visual.simulate_keystrokes("down");
    visual.run_until_parked();
    let line = at(visual);
    assert!(line > 0.);
    visual.simulate_keystrokes("pagedown");
    visual.run_until_parked();
    let page = at(visual);
    assert!(page > line);
    visual.simulate_keystrokes("pageup up up up");
    visual.run_until_parked();
    assert!(at(visual) < page);
    assert!(!view.read_with(visual, |w, cx| w.downloads.read(cx).has_selection()));
    drop(rig);
}

#[gpui::test]
fn a_toast_stands_above_it_and_covers_none_of_it(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    let (view, visual) = window(cx, None, 1100., 600.);
    rest(visual);
    visual.update(|_, cx| {
        router::navigate(Destination::Settings(router::SettingsPage::About), cx);
        crate::toast(cx, crate::ToastKind::Success, "Finished", None);
    });
    let bottom = |cx: &mut VisualTestContext| {
        rest(cx);
        cx.debug_bounds("toast-stack").expect("a toast").bottom()
    };
    // at the foot of the page while the sheet is away
    assert!(bottom(visual) > px(560.));
    visual.dispatch_action(ShowWhatsNew);
    settle(visual, "sheet", |cx| is_open(&view, cx));
    let toast = bottom(visual);
    assert!(toast <= visual.debug_bounds("whats-new").expect("the sheet").top());
    drop(rig);
}

#[gpui::test]
fn it_stands_on_the_lists_columns_and_takes_at_most_70_percent(cx: &mut TestAppContext) {
    let rig = rig(cx, "999.0.0", false);
    // wide, then so narrow that the list drops its call numbers
    let (view, visual) = window(cx, None, 1100., 500.);
    rest(visual);
    view.update_in(visual, |w, window, cx| {
        w.sheet
            .update(cx, |s, cx| s.open(changelog::entries(), window, cx))
    });
    rest(visual);
    let x = |cx: &mut VisualTestContext, name: &'static str| -> Pixels {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("no {name}"))
            .left()
    };
    assert_eq!(x(visual, "whats-new-label"), x(visual, "row-call"));
    assert_eq!(x(visual, "whats-new-text"), x(visual, "row-title"));
    let sheet = visual.debug_bounds("whats-new").unwrap();
    let page = px(500.) - sheet_top_of_page(visual);
    assert!(
        sheet.size.height <= page * 0.7 + px(1.),
        "{sheet:?} {page:?}"
    );
    assert_eq!(sheet.bottom(), px(500.));
    visual.simulate_resize(size(px(560.), px(500.)));
    // the list takes its columns from the width of the frame before
    for _ in 0..2 {
        visual.update(|window, _| window.refresh());
        rest(visual);
    }
    assert_eq!(x(visual, "whats-new-label"), x(visual, "row-title"));
    assert_eq!(x(visual, "whats-new-text"), x(visual, "row-title"));
    drop(rig);
}

/// The height of the title bar, which the page sits under.
fn sheet_top_of_page(cx: &mut VisualTestContext) -> Pixels {
    cx.update(|_, cx| {
        use ui::ActiveTheme as _;
        cx.theme().metrics.title_bar
    })
}
