//! The window that installs (preview 1A), and that shows an update started by hand.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::StreamExt as _;
use gpui::accesskit::Role;
use gpui::prelude::*;
use gpui::{
    Context, Div, FocusHandle, Image, PathPromptOptions, SharedString, Stateful, Task, Window, div,
    px,
};
use i18n::t;
use ui::{ActiveTheme as _, Button, Checkbox, MONO, ProgressRule, Rule, Text};

use super::{Installer, Trouble, centred, enter, foot, frame, message};

/// The width of the labels before the choices.
const LABEL: f32 = 64.;

/// What the window needs to know.
pub struct InstallSpec {
    /// The version this setup brings.
    pub version: SharedString,
    /// The install that is there, for everyone or not, and its folder: it is updated at once.
    pub there: Option<(bool, PathBuf)>,
    /// Where a first install goes: for this user, for everyone.
    pub folders: [PathBuf; 2],
    /// The app's mark, a PNG.
    pub icon: Arc<Image>,
    pub hooks: Arc<dyn Installer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Page {
    /// The choices; `declined` after the Windows prompt was.
    Choose {
        declined: bool,
    },
    Working(Option<u8>),
    Open,
    Failed(SharedString),
    /// Installed, but this process must not open it.
    Done,
}

/// The window that installs.
pub struct InstallWindow {
    spec: InstallSpec,
    pub(super) everyone: bool,
    /// The folder for this user; everyone's is not chosen.
    pub(super) mine: PathBuf,
    pub(super) desktop: bool,
    pub(super) page: Page,
    focus: FocusHandle,
    task: Option<Task<()>>,
}

/// The folder ytdlpd goes into when `picked` was chosen: one of its own in it.
pub(super) fn inside(picked: &Path, name: &str) -> PathBuf {
    match picked
        .file_name()
        .is_some_and(|last| last.eq_ignore_ascii_case(name))
    {
        true => picked.to_path_buf(),
        false => picked.join(name),
    }
}

impl InstallWindow {
    pub fn new(spec: InstallSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // not while files go
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.read_with(cx, |this, _| !this.working())
                .unwrap_or(true)
        });
        let there = spec.there.clone();
        let mut this = Self {
            everyone: there.as_ref().is_some_and(|(all, _)| *all),
            mine: match &there {
                Some((false, dir)) => dir.clone(),
                _ => spec.folders[0].clone(),
            },
            desktop: true,
            page: Page::Choose { declined: false },
            spec,
            focus,
            task: None,
        };
        if there.is_some() {
            // shortcuts stay as they are
            this.desktop = false;
            this.start(window, cx);
        }
        this
    }

    fn working(&self) -> bool {
        matches!(self.page, Page::Working(_))
    }

    pub(super) fn folder(&self) -> &Path {
        match (self.everyone, &self.spec.there) {
            (false, _) => &self.mine,
            (true, Some((true, dir))) => dir,
            (true, _) => &self.spec.folders[1],
        }
    }

    pub(super) fn turn(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.working() {
            return;
        }
        self.turn(Page::Working(None), window, cx);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let hooks = self.spec.hooks.clone();
        let (everyone, dir, desktop) = (self.everyone, self.folder().to_path_buf(), self.desktop);
        let work = cx.background_executor().spawn(async move {
            hooks.install(everyone, &dir, desktop, &mut |percent| {
                tx.unbounded_send(percent).ok();
            })?;
            hooks.open(&dir).map_err(Trouble::Failed)
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(percent) = rx.next().await {
                this.update(cx, |this, cx| {
                    this.page = Page::Working(Some(percent));
                    cx.notify();
                })
                .ok();
            }
            let result = work.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(true) => cx.quit(),
                Ok(false) => this.turn(Page::Done, window, cx),
                Err(Trouble::Declined) => this.turn(Page::Choose { declined: true }, window, cx),
                Err(Trouble::Open) => this.turn(Page::Open, window, cx),
                Err(Trouble::Failed(why)) => this.turn(Page::Failed(why), window, cx),
            })
            .ok();
        }));
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.first()
            {
                this.update(cx, |this, cx| this.picked(path, cx)).ok();
            }
        }));
    }

    pub(super) fn picked(&mut self, path: &Path, cx: &mut Context<Self>) {
        let name = self.spec.folders[0].file_name();
        let name = name.and_then(|n| n.to_str()).unwrap_or("ytdlpd");
        self.mine = inside(path, name);
        cx.notify();
    }

    pub(super) fn whom(&self, everyone: bool, cx: &mut Context<Self>) -> Button {
        let (id, label) = match everyone {
            false => ("setup-only-me", t!("setup-only-me")),
            true => ("setup-everyone", t!("setup-everyone")),
        };
        let on = self.everyone == everyone;
        Button::new(id)
            .label(label)
            .selected(on)
            .toggled(on)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.everyone = everyone;
                cx.notify();
            }))
    }

    pub(super) fn path_field(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = *cx.theme();
        let path = SharedString::from(self.folder().display().to_string());
        div()
            .id("setup-folder")
            .debug_selector(|| "setup-folder".into())
            .role(Role::Status)
            .aria_label(t!("setup-folder"))
            .aria_value(path.clone())
            .flex_1()
            .min_w_0()
            .h(theme.metrics.control)
            .flex()
            .items_center()
            .px(px(8.))
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius)
            .bg(theme.secondary)
            .font_family(MONO)
            .text_size(theme.text(Text::Small))
            // both ends say something: the drive and the folder ytdlpd gets
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .child(path),
            )
    }

    pub(super) fn browse_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("setup-browse")
            .debug_selector(|| "setup-browse".into())
            .outline()
            .label(t!("setup-browse"))
            // only administrators' folders for everyone: what runs elevated must not be writable
            .disabled(self.everyone)
            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx)))
    }

    pub(super) fn desktop_box(&self, cx: &mut Context<Self>) -> Checkbox {
        let desktop = self.desktop;
        Checkbox::new("setup-desktop", desktop)
            .tab_stop()
            .debug_selector(|| "setup-desktop".into())
            .label(t!("setup-desktop"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.desktop = !desktop;
                cx.notify();
            }))
    }

    fn choose(&self, declined: bool, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let row = |label: SharedString| {
            div().flex().items_center().gap(px(12.)).child(
                div()
                    .w(px(LABEL))
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child(label),
            )
        };
        let version = t!("setup-version", version = self.spec.version.to_string());
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(centred(&self.spec.icon, t!("setup-title"), version, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .pt(px(16.))
                    .px(px(40.))
                    .child(
                        row(t!("setup-for")).child(
                            div()
                                .id("setup-whom")
                                .role(Role::Group)
                                .aria_label(t!("setup-for"))
                                .flex()
                                .border_1()
                                .border_color(theme.border)
                                .rounded(theme.radius)
                                .child(self.whom(false, cx))
                                .child(self.whom(true, cx)),
                        ),
                    )
                    .child(
                        row(t!("setup-folder")).child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(8.))
                                .child(self.path_field(cx))
                                .child(self.browse_button(cx)),
                        ),
                    )
                    .child(row(SharedString::default()).child(self.desktop_box(cx))),
            )
            .child(
                foot(declined.then(|| t!("setup-declined")), cx)
                    .child(cancel(cx))
                    .child(self.install_button(cx)),
            )
    }

    pub(super) fn install_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("setup-install")
            .debug_selector(|| "setup-install".into())
            .primary()
            .label(t!("setup-install"))
            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
    }

    fn work(&self, percent: Option<u8>, cx: &mut Context<Self>) -> Div {
        let theme = *cx.theme();
        let rule = match percent {
            Some(p) => Rule::Fill(f32::from(p) / 100.),
            None => Rule::Pulse,
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .pb(px(32.))
            .child(centred(
                &self.spec.icon,
                t!("setup-installing"),
                t!("setup-copying"),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(9.))
                    .pt(px(18.))
                    .child(
                        div().w(px(200.)).child(
                            ProgressRule::new(rule).spoken("progress", t!("setup-installing")),
                        ),
                    )
                    .child(
                        div()
                            .h(px(16.))
                            .text_size(theme.text(Text::Small))
                            .text_color(theme.progress_bar)
                            .font_features(ui::tabular())
                            .children(percent.map(|p| t!("setup-percent", value = p.to_string()))),
                    ),
            )
    }
}

fn cancel<V: 'static>(cx: &mut Context<V>) -> Button {
    Button::new("setup-cancel")
        .outline()
        .label(t!("setup-cancel"))
        .on_click(cx.listener(|_, _, _, cx| cx.quit()))
}

impl Render for InstallWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = |cx: &mut Context<Self>| {
            Button::new("setup-again")
                .primary()
                .label(t!("update-try-again"))
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                .into_any_element()
        };
        let icon = self.spec.icon.clone();
        let body = match self.page.clone() {
            Page::Choose { declined } => self.choose(declined, cx),
            Page::Working(percent) => self.work(percent, cx),
            Page::Open => {
                let buttons = vec![cancel(cx).into_any_element(), again(cx)];
                message(&icon, t!("setup-title"), t!("setup-open"), buttons, cx)
            }
            Page::Failed(why) => {
                let buttons = vec![cancel(cx).into_any_element(), again(cx)];
                message(&icon, t!("setup-failed"), why, buttons, cx)
            }
            Page::Done => {
                let buttons = vec![
                    cancel(cx)
                        .label(t!("setup-close"))
                        .primary()
                        .into_any_element(),
                ];
                let detail = t!("setup-installed-detail");
                message(&icon, t!("setup-installed"), detail, buttons, cx)
            }
        };
        let working = self.working();
        frame(body, &self.focus, !working, cx)
            .on_action(cx.listener(|this, _: &ui::Dismiss, _, cx| {
                if !this.working() {
                    cx.quit();
                }
            }))
            .on_key_down(cx.listener(|this, event, window, cx| {
                if matches!(this.page, Page::Choose { .. }) && enter(event, &this.focus, window) {
                    this.start(window, cx);
                }
            }))
    }
}
