//! The shelf's real window, driven by the drag events a platform sends.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use domain::{DownloadStatus, ShelfAfter, ShelfChoices};
use gpui::{
    Entity, ExternalLinks, ExternalPaths, FileDropEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};
use state::shelf::{CONFIRM, Choice, Layout, Phase, STEP, Target};
use state::{AppState, FakeBackend, FakeTools, InitArgs};

use super::{Event, SLIDE, ShelfView, format_name};

const LINK: &str = "https://a.example/watch?v=1";

struct Rig {
    app: AppState,
    refused: Rc<Cell<bool>>,
    _dir: tempfile::TempDir,
}

fn rig(cx: &mut TestAppContext) -> Rig {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let app = cx.update(|cx| {
        let settings = Default::default();
        ui::Theme::init(
            crate::look_of(&settings, None),
            &crate::overrides_of(&settings, None),
            cx,
        );
        let args = InitArgs {
            data_dir: Some(dir.path().to_path_buf()),
            backend: Some(Arc::new(FakeBackend::manual())),
            tools: Some(Arc::new(FakeTools::new(None, false))),
            ..Default::default()
        };
        state::init(args, cx).unwrap()
    });
    // 30 s: a slow disk needs seconds for a fresh database
    for _ in 0..6000 {
        cx.run_until_parked();
        if cx.update(|cx| app.downloads.read(cx).loaded()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let rig = Rig {
        app,
        refused: Default::default(),
        _dir: dir,
    };
    rig.settings(cx, |s| s.on = true);
    rig
}

impl Rig {
    /// A shelf window as the platform layer opens it.
    fn open<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ShelfView>, &'a mut VisualTestContext) {
        self.app.shelf.update(cx, |s, _| {
            s.set_screen(gpui::bounds(
                point(px(0.), px(0.)),
                gpui::size(px(1920.), px(1040.)),
            ))
        });
        let (view, cx) = cx.add_window_view(ShelfView::new);
        let refused = self.refused.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, event, _| {
                refused.set(*event == Event::Refused)
            })
            .detach()
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn layout(&self, cx: &mut VisualTestContext) -> Layout {
        cx.update(|_, cx| self.app.shelf.read(cx).layout(cx).unwrap())
    }

    fn target(&self, cx: &mut VisualTestContext) -> Target {
        cx.update(|_, cx| self.app.shelf.read(cx).target(cx))
    }

    fn phase(&self, cx: &mut TestAppContext) -> Phase {
        cx.update(|cx| self.app.shelf.read(cx).phase())
    }

    fn rows(&self, cx: &mut TestAppContext) -> Vec<(String, DownloadStatus)> {
        for _ in 0..50 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.update(|cx| {
            let rows = self.app.downloads.read(cx).rows();
            rows.iter()
                .map(|r| (r.format_label.clone().unwrap_or_default(), r.status))
                .collect()
        })
    }

    fn settings(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut domain::ShelfSettings)) {
        self.app
            .settings
            .update(cx, |s, cx| s.update(|s| change(&mut s.shelf), cx));
    }
}

fn enter(cx: &mut VisualTestContext, at: Point<Pixels>, text: &str) {
    let links = ExternalLinks::new(Some(text.into()), None, None).unwrap();
    cx.simulate_event(FileDropEvent::EnteredLinks {
        position: at,
        links,
    });
}

fn over(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(FileDropEvent::Pending { position: at });
}

fn drop_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_event(FileDropEvent::Submit { position: at });
}

fn wait(cx: &mut VisualTestContext, time: Duration) {
    cx.executor().advance_clock(time + Duration::from_millis(1));
    cx.run_until_parked();
}

fn closed(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.windows().is_empty())
}

#[gpui::test]
fn a_drop_at_once_and_during_the_slide_takes_the_default(cx: &mut TestAppContext) {
    for held in [Duration::ZERO, Duration::from_millis(80)] {
        let rig = rig(cx);
        {
            let (_, cx) = rig.open(cx);
            enter(cx, point(px(5.), px(5.)), LINK);
            cx.executor().advance_clock(held);
            over(cx, point(px(6.), px(6.)));
            drop_at(cx, point(px(6.), px(6.)));
        }
        assert_eq!(rig.rows(cx).len(), 1, "after {held:?}");
        assert_eq!(rig.phase(cx), Phase::Confirm);
        cx.update(|cx| {
            for window in cx.windows() {
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            }
        });
    }
}

#[gpui::test]
fn every_choice_is_drawn_where_it_is_hit_and_the_drop_takes_it(cx: &mut TestAppContext) {
    for style in [ShelfChoices::Rows, ShelfChoices::Buttons] {
        let rig = rig(cx);
        // bounds are compared at rest, not on the way in
        cx.update(|cx| cx.set_reduce_motion(true));
        rig.settings(cx, |s| s.choices = style);
        let mut choice = 0;
        loop {
            let link = format!("https://a.example/watch?v={choice}");
            let (wanted, label, count);
            {
                let (_, cx) = rig.open(cx);
                enter(cx, point(px(5.), px(5.)), &link);
                wait(cx, STEP);
                let layout = rig.layout(cx);
                count = layout.cells.len();
                let (hit, cell) = layout.cells[choice];
                wanted = hit;
                let drawn = cx
                    .debug_bounds(Box::leak(format!("shelf-choice-{choice}").into_boxed_str()))
                    .expect("drawn");
                // gpui snaps to half pixels
                for (a, b) in [
                    (drawn.left(), cell.left()),
                    (drawn.top(), cell.top()),
                    (drawn.right(), cell.right()),
                    (drawn.bottom(), cell.bottom()),
                ] {
                    assert!(
                        (a - b).abs() < px(1.),
                        "{style:?} {hit:?}: {drawn:?} {cell:?}"
                    );
                }
                // off first, so the resting rule lets it count
                over(cx, point(px(60.), px(60.)));
                over(cx, cell.center());
                assert_eq!(rig.target(cx), Target::Choice(hit), "highlight");
                let preset = cx.update(|_, cx| {
                    let rows = rig.app.shelf.read(cx).rows(cx);
                    rows.iter().find(|r| r.choice == hit).unwrap().preset
                });
                label = preset.map(crate::format::preset_label);
                drop_at(cx, cell.center());
            }
            let rows = rig.rows(cx);
            assert_eq!(rows.len(), choice + 1, "{wanted:?}");
            // newest first
            let (format, status) = &rows[0];
            match wanted {
                Choice::Later => assert_eq!(*status, DownloadStatus::Paused),
                _ => assert_eq!(Some(format.clone()), label, "{wanted:?}"),
            }
            cx.update(|cx| {
                for window in cx.windows() {
                    window
                        .update(cx, |_, window, _| window.remove_window())
                        .ok();
                }
                rig.app.shelf.update(cx, |s, cx| s.close(cx));
            });
            choice += 1;
            if choice == count {
                break;
            }
        }
    }
}

#[gpui::test]
fn a_gap_between_buttons_belongs_to_a_button(cx: &mut TestAppContext) {
    let rig = rig(cx);
    rig.settings(cx, |s| s.choices = ShelfChoices::Buttons);
    let (_, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    wait(cx, STEP);
    let layout = rig.layout(cx);
    let (first, second) = (layout.cells[0], layout.cells[1]);
    assert!(second.1.left() > first.1.right(), "there is a gap");
    over(cx, point(px(60.), px(60.)));
    let gap = point(first.1.right() + px(1.), first.1.center().y);
    over(cx, gap);
    assert_eq!(rig.target(cx), Target::Choice(first.0));
}

#[gpui::test]
fn positions_count_from_where_the_window_stands(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (view, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    wait(cx, STEP);
    let layout = rig.layout(cx);
    let (choice, cell) = layout.cells[2];
    // the window has not been moved yet: it still stands 40 px lower
    let lower = point(px(0.), px(40.));
    view.update(cx, |v, _| v.placed(layout.window.origin + lower));
    over(cx, point(px(60.), px(60.)));
    over(cx, cell.center() - lower);
    assert_eq!(rig.target(cx), Target::Choice(choice));
}

#[gpui::test]
fn a_drag_without_links_closes_the_window_at_once(cx: &mut TestAppContext) {
    let rig = rig(cx);
    {
        let (_, cx) = rig.open(cx);
        enter(cx, point(px(5.), px(5.)), "just some words");
    }
    assert!(closed(cx), "window");
    assert!(rig.refused.get(), "event");

    rig.refused.set(false);
    {
        let (_, cx) = rig.open(cx);
        cx.simulate_event(FileDropEvent::Entered {
            position: point(px(5.), px(5.)),
            paths: ExternalPaths(vec![std::path::PathBuf::from("picture.png")].into()),
        });
    }
    assert!(rig.refused.get() && closed(cx));
}

#[gpui::test]
fn a_link_pulled_out_slides_back_and_the_window_goes(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (_, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    cx.simulate_event(FileDropEvent::Exited);
    wait(cx, STEP);
    assert_eq!(
        cx.update(|_, cx| rig.app.shelf.read(cx).phase()),
        Phase::Hidden
    );
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 1, "still sliding");
    cx.executor()
        .advance_clock(SLIDE + Duration::from_millis(1));
    cx.run_until_parked();
    assert!(closed(&mut cx.cx));
}

#[gpui::test]
fn after_a_drop_the_window_goes_as_the_setting_says(cx: &mut TestAppContext) {
    // leave: at once
    let rig_leave = rig(cx);
    rig_leave.settings(cx, |s| s.after = ShelfAfter::Leave);
    {
        let (_, cx) = rig_leave.open(cx);
        enter(cx, point(px(5.), px(5.)), LINK);
        drop_at(cx, point(px(5.), px(5.)));
    }
    assert!(closed(cx));

    // confirm: stands 3 s, then slides back
    let rig = rig(cx);
    let (_, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    drop_at(cx, point(px(5.), px(5.)));
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);
    // the pointer still rests where it dropped: that is not a hover
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    wait(cx, CONFIRM);
    wait(cx, SLIDE);
    assert!(closed(&mut cx.cx));
}

#[gpui::test]
fn a_pointer_that_moves_on_the_card_holds_it(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (_, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    drop_at(cx, point(px(5.), px(5.)));
    // the card has come all the way out
    rest(cx);
    cx.simulate_mouse_move(point(px(100.), px(30.)), None, Default::default());
    wait(cx, CONFIRM);
    wait(cx, SLIDE);
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);
}

#[gpui::test]
fn every_scene_has_a_row_for_every_cell(_: &mut TestAppContext) {
    for name in [
        "offer",
        "reading",
        "rows",
        "rows-hot",
        "buttons",
        "rows-bottom",
        "dimmed",
        "list",
        "have",
        "links",
        "failed",
        "confirm",
        "stay",
    ] {
        let content = ShelfView::scene_content(&format!("shelf-{name}")).expect(name);
        if let super::Content::Held { layout, rows, .. } = &content {
            assert_eq!(layout.cells.len(), rows.len(), "{name}");
        }
    }
    assert!(ShelfView::scene_content("shelf-nothing").is_none());
}

/// The file is an mp4 or an mkv, whatever the video's codecs fit into: no name promises one.
#[gpui::test]
fn a_format_is_named_without_a_file_type_and_best_says_of_what(_: &mut TestAppContext) {
    use domain::{AudioFormat, Preset, VideoQuality};
    for (preset, name) in [
        (Preset::Video(VideoQuality::P1080), "1080p"),
        (Preset::Video(VideoQuality::Best), "Best video"),
        (Preset::Audio(AudioFormat::Best), "Best audio"),
        (Preset::Audio(AudioFormat::Mp3), "mp3"),
    ] {
        assert_eq!(format_name(preset).as_ref(), name);
    }
}

/// Try it in Settings: the shelf stands there, takes nothing that is dragged onto it and leaves.
#[gpui::test]
fn a_preview_shows_the_header_takes_no_drop_and_leaves_by_itself(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let layout = state::shelf::layout(state::shelf::Frame {
        work: gpui::bounds(point(px(0.), px(0.)), gpui::size(px(1920.), px(1040.))),
        place: &Default::default(),
        choices: ShelfChoices::Rows,
        rows: &[],
        ending: None,
    });
    {
        let (view, cx) = cx.add_window_view(|window, cx| {
            ShelfView::preview(layout, domain::Preset::DEFAULT, window, cx)
        });
        cx.run_until_parked();
        // it does not start behind a window nobody sees yet
        assert!(cx.debug_bounds("shelf-header").is_none());
        view.update(cx, |view, cx| {
            view.placed(point(px(1560.), px(0.)));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("shelf-header").is_some());
        enter(cx, point(px(5.), px(5.)), LINK);
        over(cx, point(px(20.), px(20.)));
        drop_at(cx, point(px(20.), px(20.)));
    }
    assert_eq!(rig.phase(cx), Phase::Hidden);
    assert!(rig.rows(cx).is_empty());
    assert!(!closed(cx));
    cx.executor().advance_clock(super::PREVIEW + SLIDE * 2);
    cx.run_until_parked();
    assert!(closed(cx));
}

/// Lets a running animation end: they run on the real clock.
fn rest(cx: &mut VisualTestContext) {
    std::thread::sleep(SLIDE + Duration::from_millis(20));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn the_choices_unfold_from_the_header_and_never_move(cx: &mut TestAppContext) {
    for y in [0.0, 0.855] {
        let rig = rig(cx);
        rig.settings(cx, |s| s.place.y = y);
        let (_, cx) = rig.open(cx);
        enter(cx, point(px(5.), px(5.)), LINK);
        rest(cx);
        wait(cx, STEP);
        let shelf = rig.layout(cx).shelf;
        let first = cx.debug_bounds("shelf-box").expect("drawn");
        let choice = cx.debug_bounds("shelf-choice-0").expect("drawn");
        assert!(first.size.height < shelf.size.height, "{first:?}");
        match y > 0.5 {
            true => assert_eq!(first.bottom(), shelf.bottom()),
            false => assert_eq!(first.top(), shelf.top()),
        }
        rest(cx);
        assert_eq!(cx.debug_bounds("shelf-box"), Some(shelf));
        assert_eq!(cx.debug_bounds("shelf-choice-0"), Some(choice));
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn the_shelf_stands_still_until_its_window_has_grown(cx: &mut TestAppContext) {
    let rig = rig(cx);
    // in a lower corner the window grows upwards
    rig.settings(cx, |s| s.place.y = 0.855);
    let (view, cx) = rig.open(cx);
    enter(cx, point(px(5.), px(5.)), LINK);
    let before = rig.layout(cx).window.origin;
    view.update(cx, |view, _| view.placed(before));
    rest(cx);
    let header = cx.debug_bounds("shelf-header").expect("drawn").origin;
    wait(cx, STEP);
    let grown = rig.layout(cx).window.origin;
    assert!(grown.y < before.y);
    assert_eq!(cx.debug_bounds("shelf-header").unwrap().origin, header);
    view.update(cx, |view, cx| {
        view.placed(grown);
        cx.notify();
    });
    cx.run_until_parked();
    let now = cx.debug_bounds("shelf-header").unwrap().origin;
    assert_eq!(grown + now, before + header);
}

// ---- copied links ----

impl Rig {
    /// Copies the link with the setting on, then opens its window as the platform does.
    fn copied<'a>(
        &self,
        cx: &'a mut TestAppContext,
        show: domain::CopiedShow,
    ) -> (Entity<ShelfView>, &'a mut VisualTestContext) {
        self.settings(cx, |s| (s.copied.on, s.copied.show) = (true, show));
        self.app.shelf.update(cx, |s, cx| {
            s.set_screen(gpui::bounds(
                point(px(0.), px(0.)),
                gpui::size(px(1920.), px(1040.)),
            ));
            let clip = state::shelf::Clip {
                links: vec![LINK.to_string()],
                ..Default::default()
            };
            s.copied(clip, Arc::new(|_| true), cx)
        });
        cx.run_until_parked();
        // the slide runs on the real clock: without it the window is where it is drawn
        cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = self.open(cx);
        // it waits for its window, which opens because there is something to show
        assert!(cx.debug_bounds("shelf-box").is_none());
        let origin = self.layout(cx).window.origin;
        view.update(cx, |view, cx| {
            view.placed(origin);
            cx.notify();
        });
        cx.run_until_parked();
        (view, cx)
    }
}

fn click(cx: &mut VisualTestContext, down: Point<Pixels>, up: Point<Pixels>) {
    let left = gpui::MouseButton::Left;
    cx.simulate_mouse_down(down, left, Default::default());
    cx.simulate_mouse_up(up, left, Default::default());
    cx.run_until_parked();
}

fn cell(layout: &Layout, choice: Choice) -> Point<Pixels> {
    let found = layout.cells.iter().find(|c| c.0 == choice);
    found.expect("a cell").1.center()
}

#[gpui::test]
fn a_click_on_a_copied_links_shelf_takes_the_choice(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (_, cx) = rig.copied(cx, domain::CopiedShow::Shelf);
    let layout = rig.layout(cx);
    let mp3 = cell(
        &layout,
        Choice::Preset(domain::Preset::Audio(domain::AudioFormat::Mp3)),
    );
    click(cx, layout.header.center(), mp3);
    assert!(rig.rows(cx).is_empty(), "pressed on one, let go on another");
    assert!(cx.debug_bounds("shelf-x").is_some(), "a close button");
    click(cx, mp3, mp3);
    assert_eq!(rig.rows(cx)[0].0, "mp3");
}

#[gpui::test]
fn the_pointer_opens_the_tab_and_takes_it_away_again(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (_, cx) = rig.copied(cx, domain::CopiedShow::Tab);
    assert_eq!(rig.phase(cx), Phase::Tab);
    let at = cx.debug_bounds("shelf-tab").expect("the tab").center();
    cx.simulate_mouse_move(at, None, Default::default());
    cx.executor().advance_clock(state::shelf::OPEN);
    cx.run_until_parked();
    assert_eq!(rig.phase(cx), Phase::Choices);
    cx.simulate_mouse_move(point(px(-20.), px(-20.)), None, Default::default());
    cx.executor().advance_clock(state::shelf::LINGER);
    cx.run_until_parked();
    assert_eq!(rig.phase(cx), Phase::Hidden);
}

#[gpui::test]
fn a_right_click_opens_the_menu_whose_last_line_is_the_settings(cx: &mut TestAppContext) {
    let rig = rig(cx);
    let (view, cx) = rig.copied(cx, domain::CopiedShow::Tab);
    let asked: Rc<Cell<bool>> = Default::default();
    let seen = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event, _| {
            seen.set(*event == Event::Settings)
        })
        .detach()
    });
    let at = cx.debug_bounds("shelf-tab").expect("the tab").center();
    let right = gpui::MouseButton::Right;
    cx.simulate_mouse_down(at, right, Default::default());
    cx.run_until_parked();
    assert_eq!(rig.phase(cx), Phase::Menu);
    for i in 0..3 {
        let name = ["shelf-menu-0", "shelf-menu-1", "shelf-menu-2"][i];
        assert!(cx.debug_bounds(name).is_some(), "{name}");
    }
    let last = cell(&rig.layout(cx), Choice::Settings);
    click(cx, last, last);
    assert!(asked.get());
}
