//! The Drop shelf page, drawn and used, over two screens the tests make up.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use domain::{ShelfAfter, ShelfChoices, ShelfPlace, ShelfSettings};
use gpui::{
    Bounds, DisplayId, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px, size,
};
use router::{Destination, SettingsPage};
use state::shelf::{Screen, place_bounds};
use state::{AppState, FakeBackend, FakeTools, InitArgs};

use super::super::SettingsView;
use crate::shelf::Desk;

struct Rig {
    app: AppState,
    /// How often Try it reached the platform.
    tried: Rc<Cell<usize>>,
    /// How often the settings were written.
    written: Rc<Cell<usize>>,
    _dir: tempfile::TempDir,
}

fn screen(id: &str, x: f32, main: bool) -> Screen {
    let bounds = Bounds::new(point(px(x), px(0.)), size(px(1920.), px(1080.)));
    Screen {
        id: id.into(),
        display: DisplayId::new(1),
        bounds,
        work: Bounds::new(bounds.origin, size(px(1920.), px(1040.))),
        scale: 1.0,
        main,
    }
}

fn open(
    cx: &mut TestAppContext,
    change: impl FnOnce(&mut ShelfSettings),
) -> (Rig, &mut VisualTestContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let tried: Rc<Cell<usize>> = Default::default();
    let app = cx.update(|cx| {
        let settings = Default::default();
        ui::Theme::init(
            crate::look_of(&settings, None),
            &crate::overrides_of(&settings, None),
            cx,
        );
        cx.set_reduce_motion(true);
        cx.bind_keys(input::bindings());
        router::init(Destination::Settings(SettingsPage::Shelf), cx);
        let count = tried.clone();
        cx.set_global(Desk {
            screens: Rc::new(|_| vec![screen("main", 0., true), screen("left", -1920., false)]),
            try_it: Rc::new(move |_| count.set(count.get() + 1)),
        });
        let args = InitArgs {
            data_dir: Some(dir.path().to_path_buf()),
            backend: Some(Arc::new(FakeBackend::manual())),
            tools: Some(Arc::new(FakeTools::new(None, false))),
            ..Default::default()
        };
        state::init(args, cx).unwrap()
    });
    app.settings.update(cx, |s, cx| {
        s.update(
            |s| {
                s.shelf.on = true;
                change(&mut s.shelf)
            },
            cx,
        )
    });
    let written: Rc<Cell<usize>> = Default::default();
    cx.update(|cx| {
        let count = written.clone();
        cx.observe(&app.settings, move |_, _| count.set(count.get() + 1))
            .detach();
    });
    let (_, cx) = cx.add_window_view(|_, cx| SettingsView::new(cx));
    let rig = Rig {
        app,
        tried,
        written,
        _dir: dir,
    };
    // the map draws once it knows its width
    frames(cx);
    (rig, cx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
    }
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

impl Rig {
    fn shelf(&self, cx: &mut VisualTestContext) -> ShelfSettings {
        cx.update(|_, cx| self.app.settings.read(cx).get().shelf.clone())
    }
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    frames(cx);
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    frames(cx);
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    frames(cx);
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = drawn(cx, name).center();
    press(cx, at);
    release(cx, at);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frames(cx);
}

fn middle_place() -> ShelfPlace {
    ShelfPlace {
        screen: None,
        x: 0.4,
        y: 0.4,
        w: 0.2,
        h: 0.2,
    }
}

#[gpui::test]
fn the_map_draws_both_screens_and_the_block_where_the_shelf_would_be(cx: &mut TestAppContext) {
    let (_rig, cx) = open(cx, |s| s.place = middle_place());
    let [main, left] = ["shelf-screen-main", "shelf-screen-left"].map(|n| drawn(cx, n));
    assert_eq!(left.right(), main.left());
    assert!(main.left() > left.left());
    let block = drawn(cx, "shelf-place");
    let share = |a: Pixels, b: Pixels| f32::from(a) / f32::from(b);
    // one line left and one right: the switch row's text, the map's box, the button under it
    let [switch, map, button] = ["shelf-on", "shelf-map", "shelf-try"].map(|n| drawn(cx, n));
    assert_eq!((switch.left(), switch.right()), (map.left(), map.right()));
    assert_eq!(button.right(), map.right());
    // the whole screen is drawn, and the place is a share of its work area
    let across = share(block.left() - main.left(), main.size.width);
    assert!((across - 0.4).abs() < 0.02, "{across}");
    assert!((share(block.size.width, main.size.width) - 0.2).abs() < 0.02);
}

#[gpui::test]
fn a_drag_is_written_once_when_it_ends(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |s| s.place = middle_place());
    let from = drawn(cx, "shelf-place").center();
    let before = rig.written.get();
    press(cx, from);
    hold(cx, from + point(px(10.), px(0.)));
    hold(cx, from + point(px(20.), px(6.)));
    assert_eq!(rig.written.get(), before, "nothing while it moves");
    assert_eq!(rig.shelf(cx).place, middle_place());
    // the block follows the pointer all the same
    let held = drawn(cx, "shelf-place").center();
    assert!(
        (f32::from(held.x - from.x) - 20.).abs() < 1.5,
        "{held:?} {from:?}"
    );
    release(cx, from + point(px(20.), px(6.)));
    assert_eq!(rig.written.get(), before + 1);
    let place = rig.shelf(cx).place;
    assert!(place.x > 0.4 && place.y > 0.4, "{place:?}");
    // and a move after the release moves nothing
    hold(cx, from);
    assert_eq!(rig.shelf(cx).place, place);
    // Escape gives up a drag
    let from = drawn(cx, "shelf-place").center();
    press(cx, from);
    hold(cx, from - point(px(30.), px(0.)));
    keys(cx, "escape");
    release(cx, from - point(px(30.), px(0.)));
    assert_eq!(rig.shelf(cx).place, place);
}

#[gpui::test]
fn a_free_corner_resizes(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |_| {});
    // the default stands top right: only the bottom left corner is free
    let grip = drawn(cx, "shelf-grip-sw").center();
    for none in ["shelf-grip-ne", "shelf-grip-nw", "shelf-grip-se"] {
        assert!(cx.debug_bounds(none).is_none(), "{none}");
    }
    press(cx, grip);
    hold(cx, grip + point(px(-20.), px(10.)));
    release(cx, grip + point(px(-20.), px(10.)));
    let place = rig.shelf(cx).place;
    let default = ShelfPlace::default();
    assert!(place.w > default.w && place.h > default.h, "{place:?}");
    let work = screen("main", 0., true).work;
    let block = place_bounds(&place, work);
    assert_eq!((block.right(), block.top()), (work.right(), work.top()));
}

/// Pulled over the whole height or width it has no side off the edge, and has to come back.
#[gpui::test]
fn a_block_over_the_whole_screen_can_be_pulled_smaller(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |s| {
        s.place = ShelfPlace {
            y: 0.,
            h: 1.,
            ..middle_place()
        }
    });
    let pull = |cx: &mut VisualTestContext, name: &'static str, by: Point<Pixels>| {
        let grip = drawn(cx, name).center();
        press(cx, grip);
        hold(cx, grip + by);
        release(cx, grip + by);
        rig.shelf(cx).place
    };
    let lower = pull(cx, "shelf-grip-s", point(px(0.), px(-30.)));
    assert!(lower.h < 0.9 && lower.y == 0., "{lower:?}");
    let set = |cx: &mut VisualTestContext, place: ShelfPlace| {
        rig.app
            .settings
            .update(cx, |s, cx| s.update(|s| s.shelf.place = place, cx));
        frames(cx);
    };
    let whole = ShelfPlace {
        screen: None,
        x: 0.,
        y: 0.,
        w: 1.,
        h: 1.,
    };
    set(cx, whole.clone());
    let top = pull(cx, "shelf-grip-n", point(px(0.), px(30.)));
    assert!(top.y > 0.1 && top.h < 0.9 && top.w == 1., "{top:?}");
    set(cx, whole);
    let narrow = pull(cx, "shelf-grip-w", point(px(40.), px(0.)));
    assert!(narrow.x > 0.1 && narrow.w < 0.9, "{narrow:?}");
}

#[gpui::test]
fn the_keyboard_moves_and_resizes_the_block(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |s| s.place = middle_place());
    click(cx, "shelf-place");
    assert_eq!(rig.shelf(cx).place, middle_place(), "a click moves nothing");
    keys(cx, "right down");
    let moved = rig.shelf(cx).place;
    assert!(moved.x > 0.4 && moved.y > 0.4, "{moved:?}");
    keys(cx, "shift-right shift-down");
    let grown = rig.shelf(cx).place;
    assert!(grown.w > moved.w && grown.h > moved.h, "{grown:?}");
    assert_eq!((grown.x, grown.y), (moved.x, moved.y));
    // against the left edge, and on to the screen there
    for _ in 0..60 {
        keys(cx, "left");
    }
    assert_eq!(rig.shelf(cx).place.screen.as_deref(), Some("left"));
}

#[gpui::test]
fn a_screen_that_is_gone_is_said_and_kept_until_the_block_moves(cx: &mut TestAppContext) {
    let gone = ShelfPlace {
        screen: Some("gone".into()),
        ..middle_place()
    };
    let saved = gone.clone();
    let (rig, cx) = open(cx, |s| s.place = gone);
    drawn(cx, "shelf-gone");
    // shown on the main screen
    let (block, main) = (drawn(cx, "shelf-place"), drawn(cx, "shelf-screen-main"));
    assert!(main.contains(&block.center()));
    click(cx, "shelf-place");
    assert_eq!(rig.shelf(cx).place, saved);
    keys(cx, "right");
    assert_eq!(rig.shelf(cx).place.screen, None);
    assert!(cx.debug_bounds("shelf-gone").is_none());
}

#[gpui::test]
fn the_choices_the_ending_and_try_it(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |_| {});
    click(cx, "shelf-choices-buttons");
    click(cx, "shelf-after-stay");
    let shelf = rig.shelf(cx);
    assert_eq!(shelf.choices, ShelfChoices::Buttons);
    assert_eq!(shelf.after, ShelfAfter::Stay);
    click(cx, "shelf-try");
    assert_eq!(rig.tried.get(), 1);
    let rows = cx.update(|_, cx| rig.app.downloads.read(cx).rows().len());
    assert_eq!(rows, 0);
}

#[gpui::test]
fn all_of_it_waits_while_the_switch_is_off(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |s| {
        s.on = false;
        s.place = middle_place();
    });
    let before = rig.shelf(cx);
    let block = drawn(cx, "shelf-place").center();
    press(cx, block);
    hold(cx, block + point(px(30.), px(0.)));
    release(cx, block + point(px(30.), px(0.)));
    keys(cx, "right shift-right");
    for name in ["shelf-choices-buttons", "shelf-after-stay", "shelf-try"] {
        click(cx, name);
    }
    assert_eq!(rig.shelf(cx), before);
    assert_eq!(rig.tried.get(), 0);
    // the switch turns it all back on
    click(cx, "shelf-on");
    click(cx, "shelf-try");
    assert!(rig.shelf(cx).on);
    assert_eq!(rig.tried.get(), 1);
}

#[gpui::test]
fn what_a_copied_link_does_is_set_only_while_it_is_on(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |_| {});
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        let at = drawn(cx, name).center();
        cx.simulate_click(at, Modifiers::default());
        frames(cx);
    };
    // off from the start, and its choices with it
    assert!(!rig.shelf(cx).copied.on);
    click(cx, "shelf-show-shelf");
    click(cx, "shelf-trigger-twice");
    assert_eq!(rig.shelf(cx).copied, Default::default());
    click(cx, "shelf-copied");
    assert!(rig.shelf(cx).copied.on);
    click(cx, "shelf-show-shelf");
    click(cx, "shelf-trigger-twice");
    let copied = rig.shelf(cx).copied;
    assert_eq!(copied.show, domain::CopiedShow::Shelf);
    assert_eq!(copied.trigger, domain::CopiedTrigger::Twice);
}

#[gpui::test]
fn with_the_shelf_off_copied_links_cannot_be_switched_on(cx: &mut TestAppContext) {
    let (rig, cx) = open(cx, |s| s.on = false);
    let at = drawn(cx, "shelf-copied").center();
    cx.simulate_click(at, Modifiers::default());
    frames(cx);
    assert!(!rig.shelf(cx).copied.on);
}
