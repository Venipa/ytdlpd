//! The two windows of the app's own setup on Windows: installing and removing. They only show and
//! ask; the binary does the work behind [`Installer`] and [`Remover`].

mod install;
mod remove;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use gpui::accesskit::Role;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, Image, SharedString, Stateful, Window,
    WindowControlArea, div, img, px,
};
use i18n::t;
use std::sync::Arc;
use ui::{ActiveTheme as _, Button, Text};

pub use install::{InstallSpec, InstallWindow};
pub use remove::RemoveWindow;

/// The window that installs, at the default text size.
pub const INSTALL_SIZE: (f32, f32) = (480., 330.);
/// The window that removes, at the default text size.
pub const REMOVE_SIZE: (f32, f32) = (480., 196.);

/// Why ytdlpd did not get on, or off, the PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// ytdlpd runs from that folder.
    Open,
    /// The Windows permission prompt was declined.
    Declined,
    /// Anything else, as one sentence.
    Failed(SharedString),
}

/// What the program does for the window that installs. Blocking.
pub trait Installer: Send + Sync + 'static {
    /// Sets ytdlpd up in `dir`; `progress` hears percent.
    fn install(
        &self,
        everyone: bool,
        dir: &Path,
        desktop: bool,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), Trouble>;
    /// Opens the installed app. `Ok(false)`: this process must not start it.
    fn open(&self, dir: &Path) -> Result<bool, SharedString>;
}

/// What the program does for the window that removes. Blocking.
pub trait Remover: Send + Sync + 'static {
    /// Takes ytdlpd off, with the user's data if `delete`. Returns the data folders that stayed.
    fn remove(&self, delete: bool) -> Result<Vec<PathBuf>, Trouble>;
}

/// A window of the setup: the title bar with its close button, the keys and the ground.
fn frame<V: 'static>(
    body: impl IntoElement,
    focus: &FocusHandle,
    closable: bool,
    cx: &mut Context<V>,
) -> Div {
    let theme = *cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(theme.background)
        .text_color(theme.foreground)
        .text_size(theme.text(Text::Body))
        .font_family(crate::UI_FONT)
        .border_1()
        .border_color(theme.title_bar_border)
        .key_context(input::WORKSPACE_CONTEXT)
        .track_focus(focus)
        .on_action(cx.listener(|_, _: &ui::NextField, window, cx| window.focus_next(cx)))
        .on_action(cx.listener(|_, _: &ui::PreviousField, window, cx| window.focus_prev(cx)))
        .child(
            div()
                .flex()
                .flex_none()
                .h(px(32.))
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .pl(px(12.))
                        .window_control_area(WindowControlArea::Drag)
                        .text_size(theme.text(Text::Small))
                        .text_color(theme.muted_foreground)
                        .child(t!("app-wordmark")),
                )
                .child(div().pr(px(8.)).child(close_button(closable))),
        )
        .child(body.into_any_element())
}

fn close_button(enabled: bool) -> Button {
    Button::new("setup-window-close")
        .small()
        .icon("icons/x.svg")
        .name(t!("setup-close"))
        .disabled(!enabled)
        .on_click(|_, _, cx| cx.quit())
}

/// The mark, the title and one line under it, centred.
fn centred(icon: &Arc<Image>, title: SharedString, line: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(8.))
        .px(px(40.))
        .child(img(icon.clone()).size(px(56.)).flex_none())
        .child(
            div()
                .mt(px(10.))
                .text_size(theme.text(Text::Heading))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .mt(px(3.))
                .text_center()
                .text_size(theme.text(Text::Small))
                .text_color(theme.muted_foreground)
                .child(line),
        )
}

/// The buttons at the bottom right, with what there is to say at their left.
fn foot(said: Option<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.))
        .mt_auto()
        .px(px(16.))
        .py(px(14.))
        .h(theme.metrics.control + px(28.))
        .flex_none()
        .children(said.map(|said| {
            alert(said)
                .flex_1()
                .min_w_0()
                .text_size(theme.text(Text::Small))
                .text_color(theme.danger)
        }))
}

/// Text a screen reader speaks at once.
fn alert(said: SharedString) -> Stateful<Div> {
    div()
        .id("setup-said")
        .debug_selector(|| "setup-said".into())
        .role(Role::Alert)
        .aria_label(said.clone())
        .child(said)
}

/// A page that only says something, with buttons under it.
fn message(
    icon: &Arc<Image>,
    title: SharedString,
    line: SharedString,
    buttons: Vec<AnyElement>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .gap(px(14.))
                .px(px(16.))
                .pt(px(8.))
                .child(img(icon.clone()).size(px(48.)).flex_none())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(theme.text(Text::Heading))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .child(alert(line).text_color(theme.muted_foreground)),
                ),
        )
        .child(foot(None, cx).children(buttons))
}

/// Whether the key that was pressed is Enter for the window itself, no control focused.
fn enter(event: &gpui::KeyDownEvent, focus: &FocusHandle, window: &Window) -> bool {
    event.keystroke.key == "enter" && focus.is_focused(window)
}
