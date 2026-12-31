//! The toast stack: cards laid over the bottom right of the page, out of its flow (above the
//! status bar on Downloads), so a toast never moves the page. Any view
//! pushes a toast with `toast(..)`; each one leaves by itself after a few seconds, which a
//! hairline along its bottom edge counts down.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, App, Context, Entity, Global, SharedString, Window, div, px,
    relative,
};
use ui::{ActiveTheme as _, Toast, motion};

/// How long a toast stays when nobody dismisses it; a pointer over the stack holds the clock.
const LIFETIME: Duration = Duration::from_secs(4);
/// A toast that carries a button stays longer, so there is time to reach it.
const LIFETIME_ACTION: Duration = Duration::from_secs(8);
/// The most toasts on screen; a new one pushes the oldest out.
const MAX: usize = 2;
const TICK: Duration = Duration::from_millis(100);
/// How long a leaving toast fades.
const LEAVE: Duration = Duration::from_millis(120);

/// What a toast reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Info,
    Success,
    Error,
}

type Act = Rc<dyn Fn(&mut App)>;

struct Item {
    id: u64,
    kind: Kind,
    message: SharedString,
    action: Option<(SharedString, Act)>,
    /// How long it stays in all, and how much of that is left.
    life: Duration,
    left: Duration,
    leaving: bool,
}

/// The layer entity; one per window, registered as a global so any handler can push.
pub struct ToastLayer {
    next: u64,
    items: Vec<Item>,
    hovered: bool,
    ticking: bool,
    /// When time was last taken off the toasts.
    counted: Instant,
}

struct Handle(Entity<ToastLayer>);

impl Global for Handle {}

impl ToastLayer {
    /// Creates the layer and registers it.
    pub fn init(cx: &mut App) -> Entity<Self> {
        let layer = cx.new(|cx| Self {
            next: 0,
            items: Vec::new(),
            hovered: false,
            ticking: false,
            counted: cx.background_executor().now(),
        });
        cx.set_global(Handle(layer.clone()));
        layer
    }

    /// The pointer came over the toasts, or left: it holds their time.
    fn hold(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.count(cx);
        self.hovered = hovered;
        cx.notify();
    }

    /// Takes the time since the last count off every toast, none while the pointer holds them.
    fn count(&mut self, cx: &App) {
        let now = cx.background_executor().now();
        let passed = now.saturating_duration_since(self.counted);
        self.counted = now;
        if !self.hovered {
            for item in self.items.iter_mut().filter(|item| !item.leaving) {
                item.left = item.left.saturating_sub(passed);
            }
        }
    }

    /// Fades the toast out, then drops it; with reduced motion it goes at once.
    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return;
        };
        if item.leaving {
            return;
        }
        if !motion::animates(cx) {
            self.items.retain(|item| item.id != id);
            cx.notify();
            return;
        }
        item.leaving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LEAVE).await;
            this.update(cx, |layer, cx| {
                layer.items.retain(|item| item.id != id);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Dismisses the toasts that ran out, while there are any.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let go = this
                    .update(cx, |layer, cx| {
                        layer.count(cx);
                        if !layer.hovered {
                            let due: Vec<u64> = layer
                                .items
                                .iter()
                                .filter(|item| !item.leaving && item.left.is_zero())
                                .map(|item| item.id)
                                .collect();
                            for id in due {
                                layer.dismiss(id, cx);
                            }
                            // with reduced motion the countdown hairlines move only here
                            cx.notify();
                        }
                        let live = !layer.items.is_empty();
                        layer.ticking = live;
                        live
                    })
                    .unwrap_or(false);
                if !go {
                    break;
                }
            }
        })
        .detach();
    }
}

/// The window's toast layer, for a page that lays the stack over its own content: add it as a
/// direct child of a `relative` element, which it hangs from the bottom right of.
pub fn layer(cx: &App) -> Option<Entity<ToastLayer>> {
    cx.try_global::<Handle>().map(|handle| handle.0.clone())
}

/// The newest toast as one line for a status bar (Downloads lays nothing over its list): its
/// glyph, words, button, "+N" for the others and a close button. A pointer over it holds the
/// clock, as over the stack.
pub fn inline(cx: &App) -> Option<gpui::AnyElement> {
    let layer = layer(cx)?;
    let state = layer.read(cx);
    let live: Vec<&Item> = state.items.iter().filter(|item| !item.leaving).collect();
    let item = *live.last()?;
    let more = live.len() - 1;
    let theme = *cx.theme();
    let id = item.id;
    let (icon, tone) = match item.kind {
        Kind::Info => ("icons/info.svg", theme.foreground),
        Kind::Success => ("icons/circle-check.svg", theme.foreground),
        Kind::Error => ("icons/circle-alert.svg", theme.danger),
    };
    let hover = layer.clone();
    let acted = layer.clone();
    let closed = layer.clone();
    Some(
        div()
            .id(("notice", id as usize))
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .text_color(tone)
            .on_hover(move |hovered: &bool, _, cx| {
                hover.update(cx, |layer, cx| layer.hold(*hovered, cx))
            })
            .child(
                gpui::svg()
                    .path(icons::path(icon))
                    .size(px(12.))
                    .flex_none()
                    .text_color(tone),
            )
            .child(div().min_w_0().truncate().child(item.message.clone()))
            .children(item.action.clone().map(|(label, act)| {
                ui::Button::new(("notice-act", id as usize))
                    .ghost()
                    .small()
                    .label(label)
                    .on_click(move |_, _, cx| {
                        act(cx);
                        acted.update(cx, |layer, cx| layer.dismiss(id, cx));
                    })
            }))
            .when(more > 0, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(i18n::t!("notice-more", count = more)),
                )
            })
            .child(
                ui::Button::new(("notice-close", id as usize))
                    .ghost()
                    .small()
                    .icon("icons/x.svg")
                    .tooltip("common-dismiss")
                    .on_click(move |_, _, cx| closed.update(cx, |layer, cx| layer.dismiss(id, cx))),
            )
            .into_any_element(),
    )
}

/// Shows a toast, with an optional button (`Undo`, `Show in folder`).
pub fn toast(
    cx: &mut App,
    kind: Kind,
    message: impl Into<SharedString>,
    action: Option<(SharedString, Act)>,
) {
    let Some(Handle(layer)) = cx.try_global::<Handle>().map(|h| Handle(h.0.clone())) else {
        return;
    };
    let message = message.into();
    layer.update(cx, |layer, cx| {
        layer.count(cx);
        layer.next += 1;
        let id = layer.next;
        let left = if action.is_some() {
            LIFETIME_ACTION
        } else {
            LIFETIME
        };
        layer.items.push(Item {
            id,
            kind,
            message,
            action,
            life: left,
            left,
            leaving: false,
        });
        while layer.items.len() > MAX {
            layer.items.remove(0);
        }
        layer.tick(cx);
        cx.notify();
    });
}

impl Render for ToastLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // the countdown hairlines run with every frame, not with the tick
        self.count(cx);
        let running = !self.hovered && self.items.iter().any(|item| !item.leaving);
        if running && motion::animates(cx) {
            window.request_animation_frame();
        }
        let layer = cx.entity();
        let theme = *cx.theme();
        // laid over the page, out of its flow; the stack blocks the pointer so a click between
        // or on the cards never reaches the row under them
        div()
            .id("toast-stack")
            .debug_selector(|| "toast-stack".into())
            .absolute()
            .right(theme.metrics.gutter)
            .bottom(px(8.))
            .max_w(px(400.))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .when(!self.items.is_empty(), |this| this.occlude())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.hold(*hovered, cx)))
            .children(self.items.iter().map(|item| {
                let id = item.id;
                let icon = match item.kind {
                    Kind::Info => "icons/info.svg",
                    Kind::Success => "icons/circle-check.svg",
                    Kind::Error => "icons/circle-alert.svg",
                };
                let dismissed = layer.clone();
                let mut card = Toast::new(("toast", id as usize), item.message.clone())
                    .icon(icon)
                    .when(item.leaving, |card| card.inert())
                    .on_dismiss(move |_, _, cx| {
                        dismissed.update(cx, |layer, cx| layer.dismiss(id, cx))
                    });
                if let Some((label, act)) = item.action.clone() {
                    let acted = layer.clone();
                    card = card.action(label, move |_, _, cx| {
                        act(cx);
                        acted.update(cx, |layer, cx| layer.dismiss(id, cx));
                    });
                }
                let fade = item.leaving;
                let kept = item.left.as_secs_f32() / item.life.as_secs_f32().max(0.001);
                // the card floats over the page, so it keeps its shadow
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(400.))
                    .max_w_full()
                    .child(card)
                    .child(
                        div()
                            .debug_selector(|| "toast-line".into())
                            .absolute()
                            .left(px(1.))
                            .bottom(px(1.))
                            .h(px(2.))
                            .w(relative(kept.clamp(0., 1.)))
                            // the countdown takes the card's icon colour
                            .bg(theme.popover_foreground.opacity(0.6)),
                    )
                    .with_animation(
                        ("toast-fade", id as usize * 2 + usize::from(fade)),
                        Animation::new(if fade { LEAVE } else { motion::dim_span() }),
                        move |el, delta| el.opacity(if fade { 1. - delta } else { delta }),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Pixels, TestAppContext, VisualTestContext};

    struct Page(Entity<ToastLayer>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(self.0.clone())
        }
    }

    /// One frame of the screen, `ms` after the last.
    fn frame(cx: &mut VisualTestContext, ms: u64) -> Option<Pixels> {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        cx.debug_bounds("toast-line").map(|b| b.size.width)
    }

    #[gpui::test]
    fn the_time_line_moves_with_every_frame_and_stands_under_the_pointer(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings = Default::default();
            ui::Theme::init(
                crate::look_of(&settings, None),
                &crate::overrides_of(&settings, None),
                cx,
            )
        });
        let (page, cx) = cx.add_window_view(|_, cx| Page(ToastLayer::init(cx)));
        let layer = page.read_with(cx, |page, _| page.0.clone());
        // a pause before it must not count
        frame(cx, 3000);
        cx.update(|_, cx| toast(cx, Kind::Info, "Added", None));
        let mut last = frame(cx, 0).unwrap();
        for _ in 0..12 {
            let next = frame(cx, 16).unwrap();
            assert!(next < last, "{next:?} after {last:?}");
            assert!(last - next < px(3.), "a jump: {last:?} to {next:?}");
            last = next;
        }

        layer.update(cx, |layer, cx| layer.hold(true, cx));
        let held = frame(cx, 0).unwrap();
        assert_eq!(frame(cx, 5000), Some(held));
        layer.update(cx, |layer, cx| layer.hold(false, cx));
        let next = frame(cx, 16).unwrap();
        assert!(next < held && held - next < px(3.), "{held:?} to {next:?}");

        // the line is at its end when the toast goes, not before and not after
        let left = LIFETIME - Duration::from_millis(13 * 16);
        assert!(frame(cx, left.as_millis() as u64 - 50).unwrap() < px(8.));
        frame(cx, 50 + TICK.as_millis() as u64);
        frame(cx, LEAVE.as_millis() as u64);
        assert!(layer.read_with(cx, |layer, _| layer.items.is_empty()));
    }
}
