//! The Drop shelf page: whether the shelf comes out, where (a map of the screens with the place as
//! a block on it), how its choices stand and what follows a drop. The geometry is
//! `state::shelf`'s, the same the window is placed by.
use std::cell::Cell;
use std::rc::Rc;

use domain::{CopiedShow, CopiedTrigger, Settings, ShelfAfter, ShelfChoices, ShelfPlace};
use gpui::accesskit::Role;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Stateful, Window, canvas, div,
    point, px, size,
};
use i18n::t;
use state::shelf::{
    Grip, Screen, ScreenMap, dragged, free_sides, nudged, place_bounds, screen_for,
};
use ui::{ActiveTheme as _, Button, Chip, SwitchRow, Text};

use super::SettingsView;
use super::layout::{full_bleed, row, section, stacked};
use crate::ink;
use crate::shelf::Desk;

/// How tall the map stands, and the room it leaves around the screens.
const HIGH: f32 = 168.;
const AROUND: (f32, f32) = (24., 16.);
/// The square of a free corner, and how wide the strip that takes a free side is.
const CORNER: f32 = 7.;
const SIDE: f32 = 6.;

/// What the page keeps between frames.
#[derive(Default)]
pub(super) struct ShelfPage {
    /// The map's box in the window, as last drawn.
    room: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<Drag>,
}

/// The block while the pointer holds it: nothing is written before it lets go.
struct Drag {
    grip: Grip,
    /// Where it was taken, in the map.
    from: Point<Pixels>,
    start: ShelfPlace,
    draft: ShelfPlace,
}

fn screens(cx: &App) -> Vec<Screen> {
    cx.try_global::<Desk>()
        .map(|desk| (desk.screens)(cx))
        .unwrap_or_default()
}

impl ShelfPage {
    fn map(&self, screens: &[Screen]) -> ScreenMap {
        let around = point(px(AROUND.0), px(AROUND.1));
        let inner = self.room.get().size;
        ScreenMap::new(
            screens,
            Bounds::new(
                around,
                size(inner.width - around.x * 2., inner.height - around.y * 2.),
            ),
        )
    }

    /// `at`, a point of the window, in the map.
    fn local(&self, at: Point<Pixels>) -> Point<Pixels> {
        at - self.room.get().origin
    }
}

fn at(b: Bounds<Pixels>) -> Div {
    div()
        .absolute()
        .left(b.origin.x)
        .top(b.origin.y)
        .w(b.size.width)
        .h(b.size.height)
}

fn percent(part: f32) -> i64 {
    (part * 100.).round() as i64
}

impl SettingsView {
    fn place(&self, cx: &App) -> ShelfPlace {
        self.state.settings.read(cx).get().shelf.place.clone()
    }

    fn set_place(&mut self, place: ShelfPlace, cx: &mut Context<Self>) {
        if place != self.place(cx) {
            self.settings()
                .update(cx, |s, cx| s.update(|s| s.shelf.place = place, cx));
        }
        cx.notify();
    }

    fn grab(&mut self, grip: Grip, at: Point<Pixels>, cx: &mut Context<Self>) {
        // a handle inside the block has taken it already
        if self.shelf_page.drag.is_some() {
            return;
        }
        let start = self.place(cx);
        self.shelf_page.drag = Some(Drag {
            grip,
            from: self.shelf_page.local(at),
            draft: start.clone(),
            start,
        });
        cx.notify();
    }

    fn held(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let screens = screens(cx);
        let map = self.shelf_page.map(&screens);
        let to = self.shelf_page.local(at);
        if let Some(drag) = &mut self.shelf_page.drag {
            drag.draft = dragged(&screens, &map, &drag.start, drag.grip, drag.from, to);
            cx.notify();
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.shelf_page.drag.take() {
            match drag.draft == drag.start {
                true => cx.notify(),
                false => self.set_place(drag.draft, cx),
            }
        }
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let dir = match event.keystroke.key.as_str() {
            "left" => (-1, 0),
            "right" => (1, 0),
            "up" => (0, -1),
            "down" => (0, 1),
            "escape" if self.shelf_page.drag.is_some() => {
                self.shelf_page.drag = None;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        let place = nudged(
            &screens(cx),
            &self.place(cx),
            dir,
            event.keystroke.modifiers.shift,
        );
        self.set_place(place, cx);
    }

    /// The screens as they stand on the desk, the place as a block on one of them.
    fn map(&mut self, s: &Settings, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.theme();
        let on = s.shelf.on;
        let screens = screens(cx);
        let map = self.shelf_page.map(&screens);
        let place = match &self.shelf_page.drag {
            Some(drag) => drag.draft.clone(),
            None => s.shelf.place.clone(),
        };
        let place = &place;

        // numbered as they stand, left to right, then top to bottom
        let mut order: Vec<&Screen> = screens.iter().collect();
        order.sort_by(|a, b| {
            let corner = |s: &Screen| map.of(s.bounds, s.scale).origin;
            let (a, b) = (corner(a), corner(b));
            f32::from(a.x)
                .total_cmp(&f32::from(b.x))
                .then(f32::from(a.y).total_cmp(&f32::from(b.y)))
        });
        let drawn = self.shelf_page.room.get().size.width > px(0.);
        let monitors = order
            .iter()
            .enumerate()
            .filter(|_| drawn)
            .map(|(i, screen)| {
                let n = i + 1;
                let name = match screen.main {
                    true => t!("set-shelf-screen-main", n = n),
                    false => t!("set-shelf-screen", n = n),
                };
                let id = screen.id.clone();
                at(map.of(screen.bounds, screen.scale))
                    .debug_selector(move || format!("shelf-screen-{id}"))
                    .p(px(5.))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.muted_foreground)
                    .bg(theme.secondary)
                    .text_size(theme.text(Text::Small))
                    .text_color(theme.muted_foreground)
                    .child(name)
            });

        let shown = screen_for(&screens, place.screen.as_deref()).filter(|_| drawn);
        let block = shown.map(|screen| {
            let bounds = place_bounds(place, screen.work);
            let n = order.iter().position(|s| s.id == screen.id).unwrap_or(0) + 1;
            let share = |a: Pixels, b: Pixels| percent(f32::from(a) / f32::from(b).max(1.));
            let name = t!(
                "set-shelf-place",
                n = n,
                left = share(bounds.left() - screen.work.left(), screen.work.size.width),
                top = share(bounds.top() - screen.work.top(), screen.work.size.height),
                width = share(bounds.size.width, screen.work.size.width),
                height = share(bounds.size.height, screen.work.size.height)
            );
            let drawn = map.of(bounds, screen.scale);
            let free = free_sides(bounds, screen.work);
            self.block(drawn, free, name, on, window, cx)
        });

        let room = self.shelf_page.room.clone();
        let view = cx.entity();
        div()
            .id("shelf-map")
            .debug_selector(|| "shelf-map".into())
            .role(Role::Group)
            .aria_label(t!("set-shelf-map"))
            .relative()
            .w_full()
            .h(px(HIGH))
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .overflow_hidden()
            // measures the box the screens are drawn into, and follows the pointer beyond it
            .child(
                canvas(
                    move |bounds, window, cx| {
                        if room.replace(bounds) != bounds {
                            let view = view.clone();
                            window.defer(cx, move |_, cx| view.update(cx, |_, cx| cx.notify()));
                        }
                        view
                    },
                    |_, view, window, _| {
                        let moved = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
                            moved.update(cx, |this, cx| {
                                match event.pressed_button == Some(MouseButton::Left) {
                                    true => this.held(event.position, cx),
                                    // the release was missed
                                    false => this.let_go(cx),
                                }
                            });
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            view.update(cx, |this, cx| this.let_go(cx));
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            // positions below count from inside the border
            .children(monitors)
            .children(block)
            .into_any_element()
    }

    /// The place on the map: a Tab stop the arrows move, with a handle on each free side and corner.
    fn block(
        &mut self,
        b: Bounds<Pixels>,
        [left, right, top, bottom]: [bool; 4],
        name: SharedString,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = *cx.theme();
        let id: gpui::ElementId = "shelf-place".into();
        let block = at(b).id(id.clone());
        let block = match on {
            true => ui::focusable(block, &id, window, cx),
            false => block,
        };
        let block = block
            .debug_selector(|| "shelf-place".into())
            .role(Role::Application)
            .aria_label(name)
            .aria_description(t!("set-shelf-place-keys"))
            .bg(theme.selection)
            .border_1()
            .border_color(ink(cx));
        if !on {
            return block;
        }
        let (w, h) = (b.size.width, b.size.height);
        let (corner, side) = (px(CORNER), px(SIDE));
        // a side of the block is a strip across its edge
        let strip =
            |x: Pixels, y: Pixels, w: Pixels, h: Pixels| Bounds::new(point(x, y), size(w, h));
        let far = |edge: Pixels, wide: Pixels| edge - wide / 2. - px(1.);
        let sides = [
            (
                left,
                "w",
                (-1, 0),
                strip(far(px(0.), side), px(0.), side, h),
            ),
            (right, "e", (1, 0), strip(far(w, side), px(0.), side, h)),
            (top, "n", (0, -1), strip(px(0.), far(px(0.), side), w, side)),
            (bottom, "s", (0, 1), strip(px(0.), far(h, side), w, side)),
        ];
        let square = |x: Pixels, y: Pixels| strip(far(x, corner), far(y, corner), corner, corner);
        let corners = [
            (top && left, "nw", (-1, -1), square(px(0.), px(0.))),
            (top && right, "ne", (1, -1), square(w, px(0.))),
            (bottom && left, "sw", (-1, 1), square(px(0.), h)),
            (bottom && right, "se", (1, 1), square(w, h)),
        ];
        let handle = |(free, name, (x, y), b): (bool, &'static str, (i8, i8), Bounds<Pixels>)| {
            free.then(|| {
                at(b)
                    .id(SharedString::from(format!("shelf-grip-{name}")))
                    .debug_selector(move || format!("shelf-grip-{name}"))
                    .role(Role::Button)
                    .aria_label(t!("set-shelf-resize", side = name))
                    .cursor(match (x, y) {
                        (_, 0) => CursorStyle::ResizeLeftRight,
                        (0, _) => CursorStyle::ResizeUpDown,
                        (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
                        _ => CursorStyle::ResizeUpRightDownLeft,
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.grab(Grip::Resize { x, y }, e.position, cx)
                        }),
                    )
            })
        };
        let grips: Vec<_> = sides.into_iter().filter_map(&handle).collect();
        let squares: Vec<_> = corners
            .into_iter()
            .filter_map(&handle)
            .map(|square| square.bg(ink(cx)))
            .collect();
        block
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.grab(Grip::Move, e.position, cx)
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| this.key(e, cx)))
            .children(grips)
            .children(squares)
    }

    pub(super) fn page_shelf(
        &mut self,
        s: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = *cx.theme();
        let on = s.shelf.on;
        let gone = s.shelf.place.screen.as_deref().is_some_and(|wanted| {
            let screens = screens(cx);
            !screens.is_empty() && screens.iter().all(|s| s.id != wanted)
        });
        let map = self.map(s, window, cx);
        // unusable parts look it
        let faded = |element: Div| element.when(!on, |this| this.opacity(0.45));

        let try_it = Button::new("shelf-try")
            .outline()
            .label(t!("set-shelf-try"))
            .disabled(!on)
            .on_click(|_, _, cx| {
                if let Some(try_it) = cx.try_global::<Desk>().map(|desk| desk.try_it.clone()) {
                    try_it(cx)
                }
            });
        let place = faded(div())
            .flex()
            .flex_col()
            .gap(px(8.))
            .py(px(12.))
            .child(map)
            .children(gone.then(|| {
                div()
                    .id("shelf-gone")
                    .debug_selector(|| "shelf-gone".into())
                    .role(Role::Status)
                    .aria_label(t!("set-shelf-gone"))
                    .text_size(theme.text(Text::Small))
                    .text_color(theme.danger)
                    .child(t!("set-shelf-gone"))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme.text(Text::Small))
                            .text_color(theme.muted_foreground)
                            .child(t!("set-shelf-map-hint")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(|| "shelf-try".into())
                            .child(try_it),
                    ),
            )
            .into_any_element();

        let chip = |id: &'static str,
                    label: SharedString,
                    selected: bool,
                    set: Rc<dyn Fn(&mut Settings)>| {
            div().debug_selector(move || id.into()).child(
                Chip::new(id, label)
                    .selected(selected)
                    .disabled(!on)
                    .on_click(self.edit(move |s| set(s))),
            )
        };
        let choices = |id, label, c: ShelfChoices| {
            chip(
                id,
                label,
                s.shelf.choices == c,
                Rc::new(move |s| s.shelf.choices = c),
            )
        };
        let after = |id, label, a: ShelfAfter| {
            chip(
                id,
                label,
                s.shelf.after == a,
                Rc::new(move |s| s.shelf.after = a),
            )
        };
        let chips = |chips: Vec<Div>| div().flex().flex_wrap().gap(px(8.)).children(chips);

        // what a copied link does is set only while copied links are offered
        let copied = s.shelf.copied.clone();
        let offering = on && copied.on;
        let wait = |element: Div| element.when(!offering, |this| this.opacity(0.45));
        let pick = |id: &'static str, key: &'static str, selected: bool, set: fn(&mut Settings)| {
            div().debug_selector(move || id.into()).child(
                Chip::new(id, i18n::lookup(key, None))
                    .selected(selected)
                    .disabled(!offering)
                    .on_click(self.edit(set)),
            )
        };
        let show = chips(vec![
            pick(
                "shelf-show-tab",
                "set-shelf-show-tab",
                copied.show == CopiedShow::Tab,
                |s| s.shelf.copied.show = CopiedShow::Tab,
            ),
            pick(
                "shelf-show-shelf",
                "set-shelf-show-shelf",
                copied.show == CopiedShow::Shelf,
                |s| s.shelf.copied.show = CopiedShow::Shelf,
            ),
        ]);
        let trigger = chips(vec![
            pick(
                "shelf-trigger-once",
                "set-shelf-once",
                copied.trigger == CopiedTrigger::Once,
                |s| s.shelf.copied.trigger = CopiedTrigger::Once,
            ),
            pick(
                "shelf-trigger-twice",
                "set-shelf-twice",
                copied.trigger == CopiedTrigger::Twice,
                |s| s.shelf.copied.trigger = CopiedTrigger::Twice,
            ),
        ]);
        let was = copied.on;
        let switch = full_bleed(
            SwitchRow::new("shelf-copied", t!("set-shelf-copied"), was)
                .detail(t!("set-shelf-copied-desc"))
                .disabled(!on),
        )
        .on_click(self.edit(move |s| s.shelf.copied.on = !was));

        vec![
            section(
                None,
                vec![
                    div()
                        .debug_selector(|| "shelf-on".into())
                        .child(self.switch("shelf-on", "set-shelf", on, |s, v| s.shelf.on = v))
                        .into_any_element(),
                    place,
                ],
                cx,
            ),
            section(
                None,
                vec![
                    faded(div())
                        .child(row(
                            t!("set-shelf-choices"),
                            Some(t!("set-shelf-choices-desc")),
                            chips(vec![
                                choices(
                                    "shelf-choices-rows",
                                    t!("set-shelf-rows"),
                                    ShelfChoices::Rows,
                                ),
                                choices(
                                    "shelf-choices-buttons",
                                    t!("set-shelf-buttons"),
                                    ShelfChoices::Buttons,
                                ),
                            ]),
                            cx,
                        ))
                        .into_any_element(),
                    faded(div())
                        .child(stacked(
                            t!("set-shelf-after"),
                            Some(t!("set-shelf-after-desc")),
                            chips(vec![
                                after(
                                    "shelf-after-confirm",
                                    t!("set-shelf-confirm"),
                                    ShelfAfter::Confirm,
                                ),
                                after(
                                    "shelf-after-leave",
                                    t!("set-shelf-leave"),
                                    ShelfAfter::Leave,
                                ),
                                after("shelf-after-stay", t!("set-shelf-stay"), ShelfAfter::Stay),
                            ]),
                            cx,
                        ))
                        .into_any_element(),
                ],
                cx,
            ),
            section(
                None,
                vec![
                    faded(div())
                        .debug_selector(|| "shelf-copied".into())
                        .child(switch)
                        .into_any_element(),
                    wait(div())
                        .child(row(t!("set-shelf-show"), None, show, cx))
                        .into_any_element(),
                    wait(div())
                        .child(row(t!("set-shelf-trigger"), None, trigger, cx))
                        .into_any_element(),
                ],
                cx,
            ),
        ]
    }
}

#[cfg(test)]
mod tests;
