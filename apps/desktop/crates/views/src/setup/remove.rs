//! The window that removes (preview 2A).

use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    Context, Div, FocusHandle, FontWeight, Image, SharedString, Task, Window, div, img, px,
};
use i18n::t;
use ui::{ActiveTheme as _, Button, Checkbox, Spinner, Text};

use super::{Remover, Trouble, foot, frame, message};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Page {
    /// The question; `declined` after the Windows prompt was.
    Ask {
        declined: bool,
    },
    Working,
    Open,
    Failed(SharedString),
    /// Removed, but these data folders stayed.
    Left(Vec<PathBuf>),
}

/// The window that removes.
pub struct RemoveWindow {
    /// Whether the data may go too. Not for everyone: it is other people's.
    may_delete: bool,
    pub(super) delete: bool,
    pub(super) page: Page,
    hooks: Arc<dyn Remover>,
    icon: Arc<Image>,
    focus: FocusHandle,
    task: Option<Task<()>>,
}

impl RemoveWindow {
    pub fn new(
        may_delete: bool,
        icon: Arc<Image>,
        hooks: Arc<dyn Remover>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.read_with(cx, |this: &Self, _| this.page != Page::Working)
                .unwrap_or(true)
        });
        Self {
            may_delete,
            delete: false,
            page: Page::Ask { declined: false },
            hooks,
            icon,
            focus,
            task: None,
        }
    }

    fn turn(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Working {
            return;
        }
        self.turn(Page::Working, window, cx);
        let (hooks, delete) = (self.hooks.clone(), self.may_delete && self.delete);
        let work = cx
            .background_executor()
            .spawn(async move { hooks.remove(delete) });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(left) if left.is_empty() => cx.quit(),
                Ok(left) => this.turn(Page::Left(left), window, cx),
                Err(Trouble::Declined) => this.turn(Page::Ask { declined: true }, window, cx),
                Err(Trouble::Open) => this.turn(Page::Open, window, cx),
                Err(Trouble::Failed(why)) => this.turn(Page::Failed(why), window, cx),
            })
            .ok();
        }));
    }

    pub(super) fn data_box(&self, cx: &mut Context<Self>) -> Option<Checkbox> {
        let delete = self.delete;
        self.may_delete.then(|| {
            Checkbox::new("setup-remove-data", delete)
                .tab_stop()
                .debug_selector(|| "setup-remove-data".into())
                .label(t!("setup-remove-data"))
                .disabled(self.page == Page::Working)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.delete = !delete;
                    cx.notify();
                }))
        })
    }

    pub(super) fn remove_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("setup-remove")
            .debug_selector(|| "setup-remove".into())
            .destructive()
            .label(t!("setup-remove"))
            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
    }

    fn ask(&self, declined: bool, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let working = self.page == Page::Working;
        let title = match working {
            true => t!("setup-removing"),
            false => t!("setup-remove-title"),
        };
        let foot = foot(declined.then(|| t!("setup-declined")), cx);
        let foot = match working {
            true => foot.child(Spinner::new("setup-removing")),
            false => foot
                .child(
                    Button::new("setup-cancel")
                        .outline()
                        .label(t!("setup-cancel"))
                        .on_click(|_, _, cx| cx.quit()),
                )
                .child(self.remove_button(cx)),
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .gap(px(14.))
                    .px(px(16.))
                    .pt(px(8.))
                    .child(img(self.icon.clone()).size(px(48.)).flex_none())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(theme.text(Text::Heading))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .child(t!("setup-remove-detail")),
                            ),
                    ),
            )
            // under the words, past the mark
            .child(
                div()
                    .flex()
                    .pt(px(18.))
                    .pl(px(16. + 48. + 14.))
                    .children(self.data_box(cx)),
            )
            .child(foot)
    }
}

impl Render for RemoveWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |cx: &mut Context<Self>| {
            Button::new("setup-cancel")
                .outline()
                .label(t!("setup-close"))
                .on_click(cx.listener(|_, _, _, cx| cx.quit()))
                .into_any_element()
        };
        let again = |cx: &mut Context<Self>| {
            Button::new("setup-again")
                .primary()
                .label(t!("update-try-again"))
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                .into_any_element()
        };
        let icon = self.icon.clone();
        let body = match self.page.clone() {
            Page::Ask { declined } => self.ask(declined, cx),
            Page::Working => self.ask(false, cx),
            Page::Open => {
                let buttons = vec![close(cx), again(cx)];
                message(
                    &icon,
                    t!("setup-remove-title"),
                    t!("setup-open"),
                    buttons,
                    cx,
                )
            }
            Page::Failed(why) => {
                let buttons = vec![close(cx), again(cx)];
                message(&icon, t!("setup-remove-failed"), why, buttons, cx)
            }
            Page::Left(folders) => {
                let folders = folders
                    .iter()
                    .map(|f| f.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let line = t!("setup-remove-left-detail", folders = folders);
                let buttons = vec![close(cx)];
                message(&icon, t!("setup-remove-left"), line, buttons, cx)
            }
        };
        let working = self.page == Page::Working;
        frame(body, &self.focus, !working, cx).on_action(cx.listener(
            |this, _: &ui::Dismiss, _, cx| {
                if this.page != Page::Working {
                    cx.quit();
                }
            },
        ))
    }
}
