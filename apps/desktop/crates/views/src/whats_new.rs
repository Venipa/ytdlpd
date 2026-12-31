//! The "What's new" sheet (owner picks 1A 2A 3A): it rises over the page's bottom edge once
//! after an update, and Settings > About opens it again. It never blocks: the rest of the window
//! stays usable, and Escape, a click beside it or a pasted link close it.
use domain::split_urls;
use gpui::accesskit::Role;
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, BoxShadow, Context, Element, ElementId,
    Empty, Entity, EventEmitter, FocusHandle, FontWeight, GlobalElementId, InspectorElementId,
    KeyDownEvent, LayoutId, Pixels, ScrollWheelEvent, SharedString, Subscription, Task, Window,
    actions, canvas, div, point, px, relative,
};
use i18n::t;
use state::updates::changelog::Entry;
use ui::{
    ActiveTheme as _, Button, Motion, Scrollbar, SelectNext, SelectPrevious, Text, ease_out_expo,
    ease_out_quad, middle_scroll,
};

use crate::rows::{NUMBER_AT, TITLE_AFTER_NUMBER};

actions!(
    whats_new,
    [
        /// Show every release up to the running one (Settings > About).
        ShowWhatsNew
    ]
);

/// How much of the page the sheet may take.
const TALLEST: f32 = 0.7;
/// The widest a line of text runs.
const MEASURE: f32 = 640.;
/// How far one arrow key scrolls.
const STEP: Pixels = px(48.);

/// A window drew the sheet.
pub(crate) struct Drawn;

/// The sheet; closed while it holds no entries.
pub(crate) struct WhatsNew {
    entries: Vec<Entry<'static>>,
    /// Set while the sheet is on its way out.
    leaving: Option<Task<()>>,
    /// Tells one showing from the next, so each rises and leaves afresh.
    turn: usize,
    /// Whether this showing has reported itself as drawn.
    drawn: bool,
    pub(crate) focus: FocusHandle,
    /// Where the focus was before the sheet took it.
    before: Option<FocusHandle>,
    bar: Entity<Scrollbar>,
    _escape: Subscription,
}

impl EventEmitter<Drawn> for WhatsNew {}

impl WhatsNew {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let here = window.window_handle().window_id();
        let this = cx.weak_entity();
        // before any handler, wherever the focus is: Escape closes the sheet first
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            let key = &event.keystroke;
            if key.key != "escape"
                || key.modifiers.modified()
                || window.window_handle().window_id() != here
                || ui::overlaid(cx)
            {
                return;
            }
            this.update(cx, |this, cx| {
                if this.is_open() {
                    cx.stop_propagation();
                    this.close(window, cx);
                }
            })
            .ok();
        });
        Self {
            entries: Vec::new(),
            leaving: None,
            turn: 0,
            drawn: false,
            focus: cx.focus_handle(),
            before: None,
            bar: cx.new(|_| Scrollbar::inset()),
            _escape: escape,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        !self.entries.is_empty() && self.leaving.is_none()
    }

    /// Raises the sheet over `entries` (newest first) and takes the focus.
    pub(crate) fn open(
        &mut self,
        entries: Vec<Entry<'static>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entries.is_empty() {
            return;
        }
        if !self.focus.contains_focused(window, cx) {
            self.before = window.focused(cx);
        }
        self.entries = entries;
        self.leaving = None;
        self.drawn = false;
        self.turn += 1;
        self.bar.read(cx).scroll().set_offset(Default::default());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Sends the sheet down and the focus back to where it was.
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        if self.focus.contains_focused(window, cx)
            && let Some(before) = self.before.take()
        {
            window.focus(&before, cx);
        }
        match ui::motion::animates(cx) {
            true => {
                let span = Motion::Quick.span();
                self.leaving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(span).await;
                    this.update(cx, |this, cx| {
                        this.entries.clear();
                        this.leaving = None;
                        cx.notify();
                    })
                    .ok();
                }));
            }
            false => self.entries.clear(),
        }
        cx.notify();
    }

    /// Text was pasted somewhere: a link closes the sheet and goes its own way.
    pub(crate) fn pasted(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !split_urls(text).urls.is_empty() {
            self.close(window, cx);
        }
    }

    /// How far the list is scrolled.
    #[cfg(test)]
    pub(crate) fn scrolled(&self, cx: &App) -> f32 {
        f32::from(ui::scrolled(self.bar.read(cx).scroll()))
    }

    fn scroll_by(&mut self, by: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        self.bar.update(cx, |bar, cx| {
            // from where it is heading, so a held key does not fall behind its own glide
            let to = (by - bar.goal()).clamp(Pixels::ZERO, bar.scroll().max_offset().y);
            match ui::motion::animates(cx) {
                true => bar.aim(-to, window),
                false => bar.place(-to),
            }
        });
        cx.notify();
    }

    /// The New or Fixed lines of a release: the label on the list's number column, the text on
    /// its title column.
    fn group(label: SharedString, lines: &[&'static str], stacked: bool, cx: &App) -> AnyElement {
        let theme = *cx.theme();
        div()
            .flex()
            .flex_none()
            .py(px(10.))
            .border_t_1()
            .border_color(theme.border)
            .when(stacked, |this| this.flex_col().gap(px(4.)))
            .child(
                div()
                    .debug_selector(|| "whats-new-label".into())
                    .flex_none()
                    .when(!stacked, |this| this.w(px(TITLE_AFTER_NUMBER)))
                    .text_color(theme.muted_foreground)
                    .child(label),
            )
            .child(
                div()
                    .debug_selector(|| "whats-new-text".into())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .min_w_0()
                    .max_w(px(MEASURE))
                    .when(!stacked, |this| this.flex_1())
                    .children(lines.iter().map(|line| div().w_full().child(*line))),
            )
            .into_any_element()
    }

    /// The releases below the head, newest first.
    fn releases(&self, stacked: bool, cx: &App) -> Vec<AnyElement> {
        let theme = *cx.theme();
        let mut rows = Vec::new();
        for (n, entry) in self.entries.iter().enumerate() {
            if n > 0 {
                rows.push(
                    div()
                        .flex()
                        .flex_none()
                        .items_baseline()
                        .gap(px(10.))
                        .pt(px(14.))
                        .pb(px(6.))
                        .child(div().font_weight(FontWeight::MEDIUM).child(entry.version))
                        .children(
                            date(entry)
                                .map(|date| div().text_color(theme.muted_foreground).child(date)),
                        )
                        .into_any_element(),
                );
            }
            if !entry.new.is_empty() {
                rows.push(Self::group(t!("whats-new-new"), &entry.new, stacked, cx));
            }
            if !entry.fixed.is_empty() {
                rows.push(Self::group(
                    t!("whats-new-fixed"),
                    &entry.fixed,
                    stacked,
                    cx,
                ));
            }
        }
        rows
    }
}

/// "4 January 2027"; nothing while unreleased.
// shortcut: English month names, the only locale shipped; go through Fluent with a second one.
fn date(entry: &Entry) -> Option<String> {
    entry.date.map(|d| d.strftime("%-d %B %Y").to_string())
}

impl Render for WhatsNew {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(newest) = self.entries.first() else {
            return Empty.into_any_element();
        };
        let theme = *cx.theme();
        let title = t!("whats-new-title", version = newest.version);
        // the list's own two columns; where it drops its call numbers, so does the sheet
        let start = theme.metrics.gutter + px(NUMBER_AT);
        let end = theme.metrics.gutter;
        let stacked = !crate::workspace::list_shows_numbers(window, cx);
        let open = self.leaving.is_none();
        let rows = self.releases(stacked, cx);
        let releases = format!("https://github.com/{}/releases", state::updates::REPO);
        self.bar.read(cx).sync();
        let gliding = self.bar.clone();
        // a ghost button pads its glyph: pull it out so the cross ends on the sheet's end line
        let cross_room = (theme.metrics.control_small - px(14.)) / 2.;
        let head = div()
            .flex()
            .flex_none()
            .items_baseline()
            .gap(px(12.))
            .pl(start)
            .pr(end)
            .pt(px(18.))
            .pb(px(14.))
            .child(
                div()
                    .text_size(theme.text(Text::Heading))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title.clone()),
            )
            .children(date(newest).map(|date| div().text_color(theme.muted_foreground).child(date)))
            .child(div().flex_1())
            .child(
                div().self_center().mr(-cross_room).child(
                    Button::new("whats-new-x")
                        .small()
                        .ghost()
                        .icon("icons/x.svg")
                        .tooltip("common-dismiss")
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                ),
            );
        let list = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_hidden()
            .child(
                middle_scroll(div(), &self.bar)
                    .id("whats-new-list")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .pl(start)
                    .pr(end)
                    .overflow_y_scroll()
                    .track_scroll(self.bar.read(cx).scroll())
                    .on_scroll_wheel(move |event: &ScrollWheelEvent, window, cx| {
                        if !event.delta.precise() {
                            gliding.update(cx, |bar, _| bar.nudge(window));
                        }
                    })
                    .children(rows),
            )
            .child(self.bar.clone());
        let foot = div()
            .flex()
            .flex_none()
            .justify_end()
            .gap(px(8.))
            .pl(start)
            .pr(end)
            .pt(px(12.))
            .pb(px(16.))
            .child(
                Button::new("whats-new-all")
                    .outline()
                    .label(t!("whats-new-all"))
                    .on_click(move |_, _, cx| cx.open_url(&releases)),
            )
            .child(
                Button::new("whats-new-close")
                    .primary()
                    .label(t!("whats-new-close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        let entity = cx.entity();
        let report = (!self.drawn).then(|| {
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    window.defer(cx, move |_, cx| {
                        entity.update(cx, |this, cx| {
                            if !std::mem::replace(&mut this.drawn, true) {
                                cx.emit(Drawn);
                            }
                        })
                    })
                },
            )
            .absolute()
            .size_0()
        });
        let sheet = div()
            .id("whats-new")
            .debug_selector(|| "whats-new".into())
            .role(Role::Dialog)
            .aria_label(title)
            .track_focus(&self.focus)
            .flex_none()
            .w_full()
            .max_h(relative(TALLEST))
            .flex()
            .flex_col()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_t_1()
            .border_color(theme.foreground.opacity(0.22))
            .shadow(vec![BoxShadow {
                // on a light page the same black would look like dirt
                color: theme.overlay.opacity(match theme.background.l < 0.5 {
                    true => 0.8,
                    false => 0.3,
                }),
                offset: point(px(0.), px(-12.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                inset: false,
            }])
            .on_action(cx.listener(|this, _: &SelectNext, w, cx| this.scroll_by(STEP, w, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, w, cx| this.scroll_by(-STEP, w, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let page = this.bar.read(cx).scroll().bounds().size.height - STEP;
                let by = match event.keystroke.key.as_str() {
                    "pagedown" => page.max(STEP),
                    "pageup" => -page.max(STEP),
                    _ => return,
                };
                cx.stop_propagation();
                this.scroll_by(by, window, cx);
            }))
            .when(open, |this| {
                // nothing under it takes the pointer; a press beside it closes it and goes on
                this.occlude()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close(window, cx)))
            })
            .child(head)
            .child(list)
            .child(foot)
            .children(report);
        let slide = Slide {
            child: sheet.into_any_element(),
            hidden: 0.,
        };
        if !ui::motion::animates(cx) {
            return slide.into_any_element();
        }
        // up over the app's 200 ms, down faster; both on curves the app already uses
        let (name, motion, ease): (_, _, fn(f32) -> f32) = match open {
            true => ("whats-new-rise", Motion::Base, ease_out_expo),
            false => ("whats-new-leave", Motion::Quick, ease_out_quad),
        };
        slide
            .with_animation(
                ElementId::from((name, self.turn)),
                Animation::new(motion.span()).with_easing(ease),
                move |mut slide, delta| {
                    slide.hidden = if open { 1. - delta } else { delta };
                    slide
                },
            )
            .into_any_element()
    }
}

/// Draws its child shifted down by the share of its own height that is still hidden, as CSS
/// `translateY(100%)` would.
struct Slide {
    child: AnyElement,
    hidden: f32,
}

impl IntoElement for Slide {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Slide {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let down = point(Pixels::ZERO, bounds.size.height * self.hidden);
        window.with_element_offset(down, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
pub(crate) mod tests;
