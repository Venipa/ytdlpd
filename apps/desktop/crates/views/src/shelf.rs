//! The drop shelf's window. It draws from [`state::shelf`] only and puts every block exactly where
//! [`Layout`] says, so what is seen is what `target_at` answers. The window itself is opened and
//! placed by the platform layer.
use std::rc::Rc;
use std::time::Duration;

use domain::{AudioFormat, DownloadStatus, Preset, VideoQuality};
use gpui::accesskit::Role;
use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Context, Div, DragMoveEvent, Entity,
    EventEmitter, ExternalLinks, ExternalPaths, FileDropEvent, FontWeight, Pixels, Point,
    SharedString, Stateful, Subscription, Task, Window, canvas, div, point, px, size,
};
use i18n::t;
use state::AppState;
use state::shelf::{
    Came, Choice, Done, Dropped, Edge, Header, Info, Layout, Phase, Row, Screen, SectionKind,
    Shelf, Target,
};
use ui::{
    ActiveTheme as _, Button, MONO, ProgressRule, Rule, Scrollbar, Scroller, Text, Theme,
    Thumbnail, ease_out_cubic, tabular,
};

use crate::{UI_FONT, format, ink, os};

/// The way in and the way out.
const SLIDE: Duration = Duration::from_millis(160);
/// How long Try it shows the shelf.
const PREVIEW: Duration = Duration::from_millis(2500);

/// What the shelf's window draws.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// Links are held over it.
    Held {
        layout: Layout,
        header: Header,
        rows: Vec<Row>,
        target: Target,
    },
    /// What was added, with Undo.
    Done { layout: Layout, done: Done },
    /// The list of what came through.
    Stay { layout: Layout, lines: Vec<Came> },
}

impl Content {
    fn of(shelf: &Shelf, cx: &App) -> Option<Self> {
        let layout = shelf.layout(cx)?;
        Some(match shelf.phase() {
            Phase::Offer | Phase::Choices => Self::Held {
                header: shelf.header(cx)?,
                rows: shelf.rows(cx),
                target: shelf.target(cx),
                layout,
            },
            Phase::Confirm => Self::Done {
                done: shelf.done(cx)?,
                layout,
            },
            Phase::Stay => Self::Stay {
                lines: shelf.stayed(cx),
                layout,
            },
            Phase::Hidden => return None,
        })
    }

    /// The window and what stands in it.
    pub fn layout(&self) -> &Layout {
        match self {
            Self::Held { layout, .. } | Self::Done { layout, .. } | Self::Stay { layout, .. } => {
                layout
            }
        }
    }
}

/// Lists the screens.
pub type ScreensFn = Rc<dyn Fn(&App) -> Vec<Screen>>;

/// What the settings page needs of the platform. Registered only where the shelf comes out.
pub struct Desk {
    /// The screens as they are now.
    pub screens: ScreensFn,
    /// Shows the shelf at its place for a moment.
    pub try_it: Rc<dyn Fn(&mut App)>,
}

impl gpui::Global for Desk {}

/// What the platform layer hears from the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The drag carries no link: the window closed and stays away for the rest of this drag.
    Refused,
}

/// The view of the shelf's window.
pub struct ShelfView {
    shelf: Entity<Shelf>,
    /// A debug scene, drawn as it is.
    scene: Option<Content>,
    /// The scene is Try it's: it slides in and, after a moment, out.
    preview: bool,
    /// The preview is on its way out.
    going: bool,
    /// The last thing drawn, which also slides out.
    shown: Option<Content>,
    /// Where the window stands, in logical screen coordinates.
    origin: Option<Point<Pixels>>,
    /// This drag's links have been looked at.
    taken: bool,
    /// The last thing that happened was a drop that took the link: no way out to show.
    dropped: bool,
    /// Where that drop was, on the screen: a pointer still resting there is not a hover.
    dropped_at: Option<Point<Pixels>>,
    /// The pointer holds the confirmation.
    held: bool,
    leaving: Option<Task<()>>,
    scroll: Entity<Scrollbar>,
    _observe: Subscription,
}

impl EventEmitter<Event> for ShelfView {}

impl ShelfView {
    /// The view for a window of its own.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // the program the link comes from keeps the focus
        window.set_drop_activates(false);
        let shelf = AppState::global(cx).shelf;
        let observe = cx.observe_in(&shelf, window, |this, _, window, cx| {
            this.changed(window, cx)
        });
        Self {
            shown: Content::of(shelf.read(cx), cx),
            shelf,
            scene: None,
            preview: false,
            going: false,
            origin: None,
            taken: false,
            dropped: false,
            dropped_at: None,
            held: false,
            leaving: None,
            scroll: cx.new(|_| Scrollbar::new(gpui::ScrollHandle::new())),
            _observe: observe,
        }
    }

    /// The window now stands at `origin` (logical screen coordinates).
    pub fn placed(&mut self, origin: Point<Pixels>) {
        self.origin = Some(origin);
    }

    /// The shelf as it first comes out, with nothing held over it, for a moment: it takes no drop.
    pub fn preview(
        layout: Layout,
        default: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let header = Header {
            link: String::new(),
            links: 1,
            default,
            info: Info::NotRead,
            have: None,
            in_list: false,
            list_videos: None,
        };
        let mut view = Self::new(window, cx);
        view.scene = Some(Content::Held {
            layout,
            header,
            rows: Vec::new(),
            target: Target::Default,
        });
        view.preview = true;
        view.leaving = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PREVIEW).await;
            this.update(cx, |this, cx| {
                this.going = true;
                cx.notify();
            })
            .ok();
            cx.background_executor().timer(SLIDE).await;
            cx.update(|window, _| window.remove_window()).ok();
        }));
        view
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scene.is_some() {
            return;
        }
        match Content::of(self.shelf.read(cx), cx) {
            Some(content) => {
                self.shown = Some(content);
                self.leaving = None;
                self.dropped = false;
            }
            // nothing was ever shown: the platform layer closes such a window
            None if self.shown.is_none() => {}
            None if self.dropped || cx.reduce_motion() => window.remove_window(),
            None if self.leaving.is_none() => {
                self.leaving = Some(cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor().timer(SLIDE).await;
                    cx.update(|window, _| window.remove_window()).ok();
                }));
            }
            None => {}
        }
        cx.notify();
    }

    /// The screen position of a point of the window.
    fn screen(&self, at: Point<Pixels>, cx: &App) -> Option<Point<Pixels>> {
        let layout = self.shelf.read(cx).layout(cx)?;
        Some(self.origin.unwrap_or(layout.window.origin) + at)
    }

    /// A drag is over the window.
    fn over(
        &mut self,
        links: impl FnOnce() -> Vec<String>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // a made-up state takes nothing
        if self.scene.is_some() {
            return;
        }
        if !self.taken {
            self.taken = true;
            let urls = links();
            if !self.shelf.update(cx, |s, cx| s.offer(urls, cx))
                && self.shelf.read(cx).phase() == Phase::Hidden
            {
                cx.emit(Event::Refused);
                // after the event: a window gone first takes its listeners' event with it
                window.defer(cx, |window, _| window.remove_window());
                return;
            }
        }
        if let Some(at) = self.screen(at, cx) {
            self.shelf.update(cx, |s, cx| s.pointer_moved(at, cx));
        }
    }

    fn drop_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.taken = false;
        if self.scene.is_some() {
            return;
        }
        let Some(at) = self.screen(window.mouse_position(), cx) else {
            return;
        };
        let dropped = self.shelf.update(cx, |s, cx| s.drop_at(at, cx));
        self.dropped = dropped != Dropped::Nothing;
        (self.dropped_at, self.held) = (Some(at), false);
        if let Dropped::ShowInFolder(id) = dropped {
            let downloads = AppState::global(cx).downloads.read(cx);
            if let Some(path) = downloads.get(id).and_then(|r| r.file_path.clone()) {
                os::show_in_folder(std::path::Path::new(&path));
            }
        }
    }

    /// The pointer moved on the confirmation, or left it.
    fn hover(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let on = match at.and_then(|at| self.screen(at, cx)) {
            // a drop leaves the pointer on the card: only one that then moves means it
            Some(at) => self
                .dropped_at
                .is_none_or(|from| f32::from(at.x - from.x).hypot(f32::from(at.y - from.y)) > 8.0),
            None => false,
        };
        if on != self.held {
            self.held = on;
            self.shelf.update(cx, |s, cx| s.hold(on, cx));
        }
    }

    fn left(&mut self, cx: &mut Context<Self>) {
        self.taken = false;
        self.shelf.update(cx, |s, cx| s.pointer_left(cx));
    }
}

/// `Best video`, `1080p`, `mp3`: what a preset downloads, in words. No file type for a video: its
/// codecs decide between mp4 and mkv.
fn format_name(preset: Preset) -> SharedString {
    match preset {
        Preset::Video(VideoQuality::Best) => t!("dl-shelf-best-video"),
        Preset::Audio(AudioFormat::Best) => t!("dl-shelf-best-audio"),
        _ => quality(preset),
    }
}

/// The name of a preset's row.
fn quality(preset: Preset) -> SharedString {
    match format::preset_label(preset).as_str() {
        "best" => t!("dl-preset-best"),
        other => other.to_string().into(),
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

/// One line of the header.
fn line(text: impl IntoElement) -> Div {
    div().min_w_0().truncate().child(text)
}

fn small(theme: &Theme, text: impl IntoElement) -> Div {
    line(text)
        .text_size(theme.text(Text::Small))
        .text_color(theme.muted_foreground)
}

/// A block that a drop can take: what it is called, and whether it would take it now.
fn target(
    b: Bounds<Pixels>,
    id: impl Into<gpui::ElementId>,
    name: SharedString,
    hot: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = *cx.theme();
    at(b)
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .aria_selected(hot)
        .border_1()
        .border_color(gpui::transparent_black())
        .when(hot, |this| {
            this.bg(theme.table_active).border_color(ink(cx))
        })
}

/// The picture's box: the video's picture, else an icon.
fn picture(source: Option<String>, icon: Option<&'static str>, theme: &Theme) -> AnyElement {
    let (w, h) = (px(96.), px(54.));
    if let Some(source) = source {
        return Thumbnail::new(Some(source.into()), w).into_any_element();
    }
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(w)
        .h(h)
        .rounded(theme.radius)
        .bg(theme.muted)
        .when_some(icon, |this, icon| {
            this.child(
                gpui::svg()
                    .path(icons::path(icon))
                    .size(px(22.))
                    .text_color(theme.muted_foreground),
            )
        })
        .into_any_element()
}

/// The header's row: the picture and the lines beside it.
fn head(picture: AnyElement, lines: Vec<AnyElement>) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(11.))
        .child(picture)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .children(lines),
        )
}

fn title(text: impl IntoElement, theme: &Theme) -> AnyElement {
    line(text)
        .text_size(theme.text(Text::Heading))
        .font_weight(FontWeight::MEDIUM)
        .into_any_element()
}

fn link_line(link: &str, theme: &Theme) -> AnyElement {
    small(theme, format::short_link(link, 80))
        .font_family(MONO)
        .into_any_element()
}

/// A line along the header's lower edge.
fn under(header: Bounds<Pixels>, rule: Rule) -> Div {
    at(Bounds::new(
        point(header.left() + px(11.), header.bottom() - px(3.)),
        size(header.size.width - px(22.), px(3.)),
    ))
    .child(ProgressRule::new(rule))
}

fn held_header(layout: &Layout, header: &Header, hot: bool, cx: &App) -> Vec<AnyElement> {
    let theme = *cx.theme();
    let format = format_name(header.default);
    let read = match &header.info {
        Info::Read(read) => Some(read),
        _ => None,
    };
    let drop_here = t!("dl-shelf-drop-for", format = format.as_ref());
    let mut lines: Vec<AnyElement> = Vec::new();
    let mut icon = None;
    let mut source = None;
    if header.links > 1 {
        icon = Some("icons/download.svg");
        lines.push(title(t!("dl-shelf-links", count = header.links), &theme));
        lines.push(small(&theme, drop_here).into_any_element());
    } else if let Info::Failed(code) = header.info {
        lines.push(
            div()
                .text_size(theme.text(Text::Heading))
                .text_color(theme.danger)
                .line_clamp(2)
                .child(crate::downloads::error_text(code))
                .into_any_element(),
        );
        lines.push(link_line(&header.link, &theme));
    } else if let Some(read) = read {
        source = read.thumbnail_url.clone();
        let name = read.title.clone().unwrap_or_else(|| header.link.clone());
        lines.push(title(name, &theme));
        if let Some(have) = &header.have {
            let have = have.format.clone().unwrap_or_default();
            lines.push(
                small(&theme, t!("dl-shelf-have", format = have.as_str())).into_any_element(),
            );
            lines.push(small(&theme, t!("dl-shelf-again")).into_any_element());
        } else {
            let length = read.duration_s.map(format::duration);
            let videos = read.videos.map(|n| t!("dl-shelf-videos", count = n));
            lines.push(
                div()
                    .flex()
                    .gap(px(12.))
                    .min_w_0()
                    .font_features(tabular())
                    .children(read.uploader.clone().map(|u| small(&theme, u)))
                    .children(length.map(|l| small(&theme, l).flex_none()))
                    .children(videos.map(|v| small(&theme, v).flex_none()))
                    .into_any_element(),
            );
            let last = match header.list_videos {
                Some(n) => t!("dl-shelf-in-list", count = n),
                None => drop_here,
            };
            lines.push(small(&theme, last).into_any_element());
        }
    } else if header.info == Info::Reading {
        lines.push(title(t!("dl-status-probing"), &theme));
        let drop_now = t!("dl-shelf-drop-now", format = format.as_ref());
        lines.push(small(&theme, drop_now).into_any_element());
        lines.push(link_line(&header.link, &theme));
    } else {
        icon = Some("icons/download.svg");
        lines.push(title(t!("dl-shelf-drop"), &theme));
        let second = match &header.have {
            Some(have) => {
                let have = have.format.clone().unwrap_or_default();
                t!("dl-shelf-have", format = have.as_str())
            }
            None => t!("dl-shelf-default", format = format.as_ref()),
        };
        lines.push(small(&theme, second).into_any_element());
        // Try it has no link to name
        if !header.link.is_empty() {
            lines.push(link_line(&header.link, &theme));
        }
    }
    let name = t!("dl-shelf-drop-for", format = format.as_ref());
    let mut parts = vec![
        target(layout.header, "shelf-header", name, hot, cx)
            .debug_selector(|| "shelf-header".into())
            .child(head(picture(source, icon, &theme), lines))
            .into_any_element(),
    ];
    if header.info == Info::Reading {
        parts.push(under(layout.header, Rule::Pulse).into_any_element());
    }
    parts
}

fn choices(layout: &Layout, rows: &[Row], hot: Target, cx: &App) -> Vec<AnyElement> {
    let theme = *cx.theme();
    let muted = theme.muted_foreground;
    let mut parts = Vec::new();
    for section in &layout.sections {
        // the line stands between the blocks and the header, whichever side that is on
        let top = match layout.header_at_bottom {
            true => section.bounds.bottom() - px(1.),
            false => section.bounds.top(),
        };
        let edge = Bounds::new(
            point(section.bounds.left(), top),
            size(section.bounds.size.width, px(1.)),
        );
        parts.push(at(edge).bg(theme.border).into_any_element());
        if let Some(label) = section.label {
            let name = match section.kind {
                SectionKind::Audio => t!("dl-shelf-audio"),
                _ => t!("dl-shelf-video"),
            };
            parts.push(
                small(&theme, name)
                    .absolute()
                    .left(label.left() + px(12.))
                    .top(label.top() + px(2.))
                    .into_any_element(),
            );
        }
    }
    for (i, (choice, cell)) in layout.cells.iter().enumerate() {
        let Some(row) = rows.iter().find(|r| r.choice == *choice) else {
            continue;
        };
        // a column of buttons is narrower than the shelf
        let button = cell.size.width < layout.shelf.size.width - px(2.);
        let (name, sub, side): (SharedString, Option<SharedString>, Option<String>) = match choice {
            Choice::Preset(wanted) => {
                let default = row.is_default.then(|| t!("dl-shelf-is-default"));
                let size = row.size.map(|n| format::bytes(n as i64));
                (quality(*wanted), default, size)
            }
            Choice::WholeList => (
                t!("dl-shelf-list"),
                None,
                row.count
                    .map(|n| t!("dl-shelf-videos", count = n).to_string()),
            ),
            Choice::ShowInFolder => (t!("dl-shelf-show"), None, None),
            Choice::Later => (t!("dl-shelf-later"), None, None),
        };
        let spoken: SharedString = match &side {
            Some(side) => format!("{name}, {side}").into(),
            None => name.clone(),
        };
        let wanted = hot == Target::Choice(*choice);
        let block = target(*cell, ("shelf-choice", i), spoken, wanted, cx)
            .debug_selector(move || format!("shelf-choice-{i}"))
            .when(row.dimmed, |this| this.opacity(0.45))
            .font_features(tabular());
        let block = match button {
            true => block
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .rounded(theme.radius)
                .when(!wanted, |this| {
                    this.border_color(match row.is_default {
                        true => muted,
                        false => theme.border,
                    })
                })
                .child(name)
                .children(side.map(|s| {
                    div()
                        .text_size(theme.text(Text::Tiny))
                        .text_color(muted)
                        .child(s)
                })),
            false => block
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(11.))
                .child(match sub {
                    Some(sub) => div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .child(div().w(px(64.)).flex_none().child(name))
                        .child(small(&theme, sub)),
                    None => div().flex_1().min_w_0().truncate().child(name),
                })
                .children(side.map(|s| div().flex_none().text_color(muted).child(s))),
        };
        parts.push(block.into_any_element());
    }
    parts
}

/// The line under an ending with its one button.
fn footer(b: Bounds<Pixels>, note: Option<SharedString>, button: Button, cx: &App) -> AnyElement {
    let theme = *cx.theme();
    at(b)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(11.))
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(note.map(|n| small(&theme, n))),
        )
        .child(button)
        .into_any_element()
}

/// `progress` is a share of one.
fn percent(progress: f64) -> SharedString {
    t!(
        "dl-shelf-progress",
        percent = (progress * 100.).round() as i64
    )
}

fn status_line(status: DownloadStatus, progress: f64) -> SharedString {
    match status {
        DownloadStatus::Completed => t!("dl-status-done"),
        DownloadStatus::Failed => t!("dl-status-failed"),
        DownloadStatus::Cancelled => t!("dl-status-cancelled"),
        DownloadStatus::Paused => t!("dl-status-paused"),
        DownloadStatus::Queued => t!("dl-status-queued"),
        _ => format!("{}%", (progress * 100.).round()).into(),
    }
}

impl ShelfView {
    fn done(&self, layout: &Layout, done: &Done, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.theme();
        let name = done
            .title
            .clone()
            .unwrap_or_else(|| format::short_link(&done.link, 60));
        let name = match done.count > 1 {
            true => t!("dl-shelf-links", count = done.count),
            false => name.into(),
        };
        let what = match (done.later, done.preset) {
            (true, _) => Some(t!("dl-shelf-later")),
            (false, preset) => preset.map(format_name),
        };
        let mut lines = vec![title(name, &theme)];
        lines.extend(what.map(|w| small(&theme, w).into_any_element()));
        let progress = done.progress.filter(|_| !done.later);
        lines.extend(progress.map(|p| {
            small(&theme, percent(p))
                .text_color(theme.progress_bar)
                .font_weight(FontWeight::MEDIUM)
                .font_features(tabular())
                .into_any_element()
        }));
        let mut parts = vec![
            at(layout.header)
                .child(head(
                    picture(None, Some("icons/download.svg"), &theme),
                    lines,
                ))
                .into_any_element(),
        ];
        if let Some(p) = progress {
            parts.push(under(layout.header, Rule::Fill(p as f32)).into_any_element());
        }
        if let Some(body) = layout.body {
            let undo = Button::new("shelf-undo")
                .outline()
                .small()
                .label(t!("dl-undo"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.shelf.update(cx, |s, cx| s.undo(cx));
                }));
            parts.push(footer(body, Some(t!("dl-shelf-leaving")), undo, cx));
        }
        parts
    }

    fn stay(&self, layout: &Layout, lines: &[Came], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.theme();
        let name = |came: &Came| {
            came.title
                .clone()
                .unwrap_or_else(|| format::short_link(&came.url, 60))
        };
        let last = lines.last();
        let head_lines = last
            .map(|came| {
                vec![
                    title(name(came), &theme),
                    small(
                        &theme,
                        match came.status {
                            DownloadStatus::Downloading => percent(came.progress),
                            status => status_line(status, came.progress),
                        },
                    )
                    .font_features(tabular())
                    .into_any_element(),
                ]
            })
            .unwrap_or_default();
        let mut parts = vec![
            at(layout.header)
                .child(head(
                    picture(None, Some("icons/download.svg"), &theme),
                    head_lines,
                ))
                .into_any_element(),
        ];
        let Some(body) = layout.body else {
            return parts;
        };
        let list = Bounds::new(
            body.origin,
            size(body.size.width, body.size.height - px(state::shelf::FOOTER)),
        );
        let rows = lines.iter().map(|came| {
            let running = !came.status.is_terminal() && came.status != DownloadStatus::Paused;
            div()
                .id(("shelf-came", came.id.0 as usize))
                .role(Role::ListItem)
                .aria_label(format!(
                    "{}, {}",
                    name(came),
                    status_line(came.status, came.progress)
                ))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(state::shelf::ROW))
                .px(px(11.))
                .font_features(tabular())
                .child(
                    small(&theme, format!("{:04}", came.id.0))
                        .w(px(40.))
                        .flex_none()
                        .font_family(MONO),
                )
                .child(line(name(came)).flex_1())
                .child(
                    div()
                        .flex_none()
                        .text_color(match running {
                            true => theme.progress_bar,
                            false => theme.muted_foreground,
                        })
                        .child(status_line(came.status, came.progress)),
                )
        });
        parts.push(
            at(list)
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    Scroller::new("shelf-list", &self.scroll)
                        .size_full()
                        .children(rows),
                )
                .into_any_element(),
        );
        let foot = Bounds::new(
            point(body.left(), list.bottom()),
            size(body.size.width, px(state::shelf::FOOTER)),
        );
        let close = Button::new("shelf-close")
            .ghost()
            .small()
            .label(t!("dl-shelf-close"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.dropped = false;
                this.shelf.update(cx, |s, cx| s.close(cx));
            }));
        parts.push(footer(foot, None, close, cx));
        parts
    }
}

impl Render for ShelfView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let view = cx.entity();
        let root = div()
            .id("shelf")
            .role(Role::Group)
            .aria_label(t!("dl-shelf-name"))
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family(UI_FONT)
            .line_height(gpui::relative(ui::LEADING))
            .text_color(theme.foreground)
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<ExternalLinks>, window, cx| {
                    let links = e.drag(cx).clone();
                    let at = e.event.position;
                    this.over(|| state::shelf::links(&links), at, window, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<ExternalPaths>, window, cx| {
                    let paths = e.drag(cx).clone();
                    let at = e.event.position;
                    this.over(|| state::shelf::file_links(paths.paths()), at, window, cx);
                }),
            )
            .on_drop(cx.listener(|this, _: &ExternalLinks, window, cx| this.drop_here(window, cx)))
            .on_drop(cx.listener(|this, _: &ExternalPaths, window, cx| this.drop_here(window, cx)))
            // the drag going out has no element event of its own
            .child(canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &FileDropEvent, _, _, cx| {
                        if matches!(event, FileDropEvent::Exited) {
                            view.update(cx, |this, cx| this.left(cx));
                        }
                    });
                },
            ));
        let out = match self.preview {
            true => self.going,
            false => self.leaving.is_some(),
        };
        let Some(content) = self.scene.clone().or_else(|| self.shown.clone()) else {
            return root;
        };
        // Try it starts to slide once its window is there to be seen
        if self.preview && self.origin.is_none() {
            return root;
        }
        let layout = content.layout().clone();
        let mut parts = Vec::new();
        match &content {
            Content::Held {
                header,
                rows,
                target,
                ..
            } => {
                let hot = *target == Target::Default;
                parts.extend(held_header(&layout, header, hot, cx));
                if layout.header_at_bottom && !rows.is_empty() {
                    let edge =
                        Bounds::new(layout.header.origin, size(layout.header.size.width, px(1.)));
                    parts.push(at(edge).bg(theme.border).into_any_element());
                }
                parts.extend(choices(&layout, rows, *target, cx));
            }
            Content::Done { done, .. } => {
                let card = self.done(&layout, done, cx);
                parts.push(
                    div()
                        .id("shelf-done")
                        .absolute()
                        .size_full()
                        .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, _, cx| {
                            // once held, it stays held until the pointer leaves
                            if !this.held && !cx.has_active_drag() {
                                this.hover(Some(e.position), cx);
                            }
                        }))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if !*hovered {
                                this.hover(None, cx);
                            }
                        }))
                        .children(card)
                        .into_any_element(),
                );
            }
            Content::Stay { lines, .. } => parts.extend(self.stay(&layout, lines, cx)),
        }
        let (window_size, shelf) = (layout.window.size, layout.shelf);
        let below = window_size.height - shelf.bottom();
        // hung from the header's side, so the box can grow over the choices without moving them
        let inside = div()
            .absolute()
            .left(-shelf.left())
            .w(window_size.width)
            .h(window_size.height)
            .children(parts);
        let shelf_box = div()
            .debug_selector(|| "shelf-box".into())
            .absolute()
            .left(shelf.left())
            .w(shelf.size.width)
            .h(shelf.size.height)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .size_full()
                    // a see-through or blurred theme has nothing of its own behind this window
                    .bg(gpui::Hsla {
                        a: 1.0,
                        ..theme.secondary
                    })
                    .border_1()
                    .border_color(theme.muted)
                    .rounded(theme.radius),
            );
        let shelf_box = match layout.header_at_bottom {
            true => shelf_box.bottom(below).child(inside.bottom(-below)),
            false => shelf_box.top(shelf.top()).child(inside.top(-shelf.top())),
        };
        let still = cx.reduce_motion() || (self.scene.is_some() && !self.preview);
        let choices = matches!(&content, Content::Held { rows, .. } if !rows.is_empty());
        let shelf_box = match choices && !out && !still {
            true => {
                let least = layout.header.size.height + px(2.);
                shelf_box
                    .with_animation(
                        "shelf-unfold",
                        Animation::new(SLIDE).with_easing(ease_out_cubic),
                        move |shelf_box, delta| {
                            shelf_box.h(least + (shelf.size.height - least) * delta)
                        },
                    )
                    .into_any_element()
            }
            false => shelf_box.into_any_element(),
        };
        // the window follows a new layout a moment later: until then the shelf stands where it
        // does on the screen
        let late = match self.origin {
            Some(origin) if self.scene.is_none() => layout.window.origin - origin,
            _ => Point::default(),
        };
        // how far the whole shelf has to go to be past the window's edge it came from
        let away = match layout.slide_from {
            Edge::Left => point(-shelf.right(), px(0.)),
            Edge::Right => point(window_size.width - shelf.left(), px(0.)),
            Edge::Top => point(px(0.), -shelf.bottom()),
            Edge::Bottom => point(px(0.), window_size.height - shelf.top()),
        };
        let body = div()
            .absolute()
            .left(late.x)
            .top(late.y)
            .w(window_size.width)
            .h(window_size.height)
            .child(shelf_box);
        if still {
            return root.child(body);
        }
        root.child(body.with_animation(
            if out { "shelf-out" } else { "shelf-in" },
            Animation::new(SLIDE).with_easing(ease_out_cubic),
            move |body, delta| {
                let gone = if out { delta } else { 1.0 - delta };
                body.left(late.x + away.x * gone)
                    .top(late.y + away.y * gone)
            },
        ))
    }
}

mod scenes;

#[cfg(test)]
mod tests;
