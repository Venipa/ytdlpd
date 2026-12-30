//! The setup's windows, headless: what each state shows, does and says to a screen reader.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::accesskit::{Node, Role, Toggled};
use gpui::prelude::*;
use gpui::{
    App, Context, Element, Entity, Image, ImageFormat, SharedString, TestAppContext,
    VisualTestContext, Window, px, size,
};

use super::install::{Page, inside};
use super::remove::Page as Removing;
use super::{
    INSTALL_SIZE, InstallSpec, InstallWindow, Installer, REMOVE_SIZE, RemoveWindow, Remover,
    Trouble,
};

/// What the fake was asked to do, and what it answers.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    answers: Mutex<Vec<Result<(), Trouble>>>,
    elevated: bool,
    left: Vec<PathBuf>,
}

impl Fake {
    fn answering(answers: impl IntoIterator<Item = Result<(), Trouble>>) -> Arc<Fake> {
        let mut answers: Vec<_> = answers.into_iter().collect();
        answers.reverse();
        Arc::new(Fake {
            answers: Mutex::new(answers),
            ..Default::default()
        })
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn answer(&self) -> Result<(), Trouble> {
        self.answers.lock().unwrap().pop().unwrap_or(Ok(()))
    }
}

impl Installer for Fake {
    fn install(
        &self,
        everyone: bool,
        dir: &Path,
        desktop: bool,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), Trouble> {
        let line = format!("install {everyone} {} {desktop}", dir.display());
        self.asked.lock().unwrap().push(line);
        progress(40);
        self.answer()
    }

    fn open(&self, dir: &Path) -> Result<bool, SharedString> {
        let line = format!("open {}", dir.display());
        self.asked.lock().unwrap().push(line);
        Ok(!self.elevated)
    }
}

impl Remover for Fake {
    fn remove(&self, delete: bool) -> Result<Vec<PathBuf>, Trouble> {
        self.asked.lock().unwrap().push(format!("remove {delete}"));
        self.answer().map(|()| self.left.clone())
    }
}

fn start(cx: &mut TestAppContext) -> Arc<Image> {
    cx.update(|cx| {
        cx.set_global(ui::Theme::dark());
        cx.set_reduce_motion(true);
        cx.bind_keys(input::bindings());
        i18n::set(i18n::resolve("en-US"));
    });
    Arc::new(Image::from_bytes(ImageFormat::Png, Vec::new()))
}

fn install<'a>(
    cx: &'a mut TestAppContext,
    there: Option<(bool, PathBuf)>,
    hooks: &Arc<Fake>,
) -> (Entity<InstallWindow>, &'a mut VisualTestContext) {
    let icon = start(cx);
    let spec = InstallSpec {
        version: "1.3.0".into(),
        there,
        folders: ["/me/Programs/ytdlpd".into(), "/all/ytdlpd".into()],
        icon,
        hooks: hooks.clone(),
    };
    let (view, cx) = cx.add_window_view(|window, cx| InstallWindow::new(spec, window, cx));
    cx.simulate_resize(size(px(INSTALL_SIZE.0), px(INSTALL_SIZE.1)));
    (view, cx)
}

fn remove<'a>(
    cx: &'a mut TestAppContext,
    may_delete: bool,
    hooks: &Arc<Fake>,
) -> (Entity<RemoveWindow>, &'a mut VisualTestContext) {
    let icon = start(cx);
    let hooks = hooks.clone();
    cx.add_window_view(|window, cx| RemoveWindow::new(may_delete, icon, hooks, window, cx))
}

fn page(view: &Entity<InstallWindow>, cx: &mut VisualTestContext) -> Page {
    view.read_with(cx, |v, _| v.page.clone())
}

fn removing(view: &Entity<RemoveWindow>, cx: &mut VisualTestContext) -> Removing {
    view.read_with(cx, |v, _| v.page.clone())
}

/// A key pressed and let go: gpui clicks a focused control when the key comes up.
fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
}

type Look = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Runs a closure while a frame is built, which is where controls can be rendered.
struct Probe(Option<Look>);

impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(look) = self.0.take() {
            look(window, cx);
        }
        gpui::div()
    }
}

fn in_frame(cx: &mut VisualTestContext, look: impl FnOnce(&mut Window, &mut App) + 'static) {
    let ran = Arc::new(Mutex::new(false));
    let done = ran.clone();
    let look: Look = Box::new(move |window, cx| {
        look(window, cx);
        *done.lock().unwrap() = true;
    });
    cx.cx.add_window_view(move |_, _| Probe(Some(look)));
    cx.run_until_parked();
    assert!(*ran.lock().unwrap(), "the frame was never built");
}

/// What the frame builder would put into the accessibility tree for `element`.
fn node(element: &impl Element) -> Node {
    let mut node = Node::new(element.a11y_role().expect("no role: not in the tree"));
    element.write_a11y_info(&mut node);
    node
}

#[test]
fn a_chosen_folder_gets_one_of_its_own() {
    let dir = |p: &str| inside(Path::new(p), "ytdlpd");
    assert_eq!(dir("/games"), Path::new("/games/ytdlpd"));
    assert_eq!(dir("/games/YTDLPD"), Path::new("/games/YTDLPD"));
}

#[gpui::test]
fn the_choices_go_to_the_setup_and_the_app_opens(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = install(cx, None, &hooks);
    assert_eq!(page(&view, cx), Page::Choose { declined: false });
    assert!(hooks.asked().is_empty(), "nothing before the user says so");
    view.update(cx, |v, cx| v.picked(Path::new("/games"), cx));
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    assert_eq!(page(&view, cx), Page::Working(None));
    cx.run_until_parked();
    let dir = Path::new("/games").join("ytdlpd").display().to_string();
    assert_eq!(
        hooks.asked(),
        [format!("install false {dir} true"), format!("open {dir}")]
    );
}

#[gpui::test]
fn everyone_goes_to_its_own_folder_which_is_not_chosen(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = install(cx, None, &hooks);
    view.update(cx, |v, cx| {
        v.picked(Path::new("/games"), cx);
        v.everyone = true;
        v.desktop = false;
    });
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(hooks.asked()[0], "install true /all/ytdlpd false");
}

#[gpui::test]
fn an_install_that_is_there_is_updated_without_a_question(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (_, cx) = install(cx, Some((true, "/opt/ytdlpd".into())), &hooks);
    cx.run_until_parked();
    assert_eq!(
        hooks.asked(),
        ["install true /opt/ytdlpd false", "open /opt/ytdlpd"]
    );
}

#[gpui::test]
fn declined_goes_back_to_the_choices_and_says_so(cx: &mut TestAppContext) {
    let hooks = Fake::answering([Err(Trouble::Declined)]);
    let (view, cx) = install(cx, None, &hooks);
    assert!(cx.debug_bounds("setup-said").is_none());
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(page(&view, cx), Page::Choose { declined: true });
    assert!(cx.debug_bounds("setup-said").is_some());
    assert_eq!(hooks.asked().len(), 1, "nothing was opened");
}

#[gpui::test]
fn still_open_can_be_tried_again(cx: &mut TestAppContext) {
    let hooks = Fake::answering([Err(Trouble::Open)]);
    let (view, cx) = install(cx, None, &hooks);
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(page(&view, cx), Page::Open);
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(hooks.asked().len(), 3);
}

#[gpui::test]
fn a_failure_says_why(cx: &mut TestAppContext) {
    let hooks = Fake::answering([Err(Trouble::Failed("no room".into()))]);
    let (view, cx) = install(cx, None, &hooks);
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(page(&view, cx), Page::Failed("no room".into()));
    assert!(cx.debug_bounds("setup-said").is_some());
}

#[gpui::test]
fn an_elevated_window_does_not_open_the_app_and_says_it_is_done(cx: &mut TestAppContext) {
    let hooks = Arc::new(Fake {
        elevated: true,
        ..Default::default()
    });
    let (view, cx) = install(cx, None, &hooks);
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(page(&view, cx), Page::Done);
}

#[gpui::test]
fn enter_installs_and_the_keyboard_reaches_every_choice(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = install(cx, None, &hooks);
    // Tab: close, only me, everyone
    press(cx, "tab tab tab enter");
    assert!(view.read_with(cx, |v, _| v.everyone));
    // browse is off for everyone: the next stop is the box
    press(cx, "tab space");
    assert!(!view.read_with(cx, |v, _| v.desktop));
    view.update_in(cx, |v, window, cx| v.turn(v.page.clone(), window, cx));
    press(cx, "enter");
    cx.run_until_parked();
    assert_eq!(hooks.asked()[0], "install true /all/ytdlpd false");
}

#[gpui::test]
fn the_choices_speak(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = install(cx, None, &hooks);
    in_frame(cx, move |window, cx| {
        view.update(cx, |v, cx| {
            for (everyone, on) in [(false, Toggled::True), (true, Toggled::False)] {
                let whom = node(&v.whom(everyone, cx).render(window, cx).into_element());
                assert_eq!((whom.role(), whom.toggled()), (Role::Button, Some(on)));
                assert!(whom.label().is_some());
            }
            let folder = node(&v.path_field(cx).into_element());
            assert_eq!(folder.label(), Some("Folder"));
            assert!(folder.value().is_some_and(|p| p.ends_with("ytdlpd")));
            for button in [v.browse_button(cx), v.install_button(cx)] {
                let button = node(&button.render(window, cx).into_element());
                assert_eq!(button.role(), Role::Button);
                assert!(button.label().is_some());
            }
            let desktop = node(&v.desktop_box(cx).render(window, cx).into_element());
            assert_eq!(desktop.role(), Role::CheckBox);
            assert_eq!(desktop.label(), Some("Create a desktop icon"));
        });
    });
}

#[gpui::test]
fn removal_keeps_the_data_unless_the_box_is_ticked(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = remove(cx, true, &hooks);
    assert_eq!(removing(&view, cx), Removing::Ask { declined: false });
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    assert_eq!(removing(&view, cx), Removing::Working);
    cx.run_until_parked();
    assert_eq!(hooks.asked(), ["remove false"]);
}

#[gpui::test]
fn removal_with_the_box_ticked_by_keyboard(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = remove(cx, true, &hooks);
    // Tab: close, the box, cancel, remove
    press(cx, "tab tab space tab tab enter");
    cx.run_until_parked();
    assert_eq!(hooks.asked(), ["remove true"]);
    drop(view);
}

#[gpui::test]
fn removal_for_everyone_has_no_box(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = remove(cx, false, &hooks);
    view.update_in(cx, |v, window, cx| {
        assert!(v.data_box(cx).is_none());
        v.delete = true;
        v.start(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(hooks.asked(), ["remove false"]);
}

#[gpui::test]
fn removal_says_what_is_in_the_way(cx: &mut TestAppContext) {
    let hooks = Fake::answering([Err(Trouble::Declined), Err(Trouble::Open)]);
    let (view, cx) = remove(cx, true, &hooks);
    for page in [Removing::Ask { declined: true }, Removing::Open] {
        view.update_in(cx, |v, window, cx| v.start(window, cx));
        cx.run_until_parked();
        assert_eq!(removing(&view, cx), page);
        assert!(cx.debug_bounds("setup-said").is_some());
    }
}

#[gpui::test]
fn removal_names_the_folders_that_stayed(cx: &mut TestAppContext) {
    let hooks = Arc::new(Fake {
        left: vec!["/data".into()],
        ..Default::default()
    });
    let (view, cx) = remove(cx, true, &hooks);
    view.update_in(cx, |v, window, cx| v.start(window, cx));
    cx.run_until_parked();
    assert_eq!(removing(&view, cx), Removing::Left(vec!["/data".into()]));
}

#[gpui::test]
fn the_removal_speaks(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (view, cx) = remove(cx, true, &hooks);
    in_frame(cx, move |window, cx| {
        view.update(cx, |v, cx| {
            let box_ = v.data_box(cx).expect("a box");
            let box_ = node(&box_.render(window, cx).into_element());
            assert_eq!(box_.role(), Role::CheckBox);
            assert_eq!(box_.toggled(), Some(Toggled::False));
            assert!(box_.label().is_some_and(|l| l.contains("cookies")));
            let button = node(&v.remove_button(cx).render(window, cx).into_element());
            assert_eq!(button.label(), Some("Remove"));
        });
    });
}

/// The window as the program sizes it: by the text size.
fn fitted(cx: &mut VisualTestContext, (width, height): (f32, f32)) -> (gpui::Pixels, gpui::Pixels) {
    let scale = cx.update(|_, cx| cx.global::<ui::Theme>().font_size / px(12.));
    let (width, height) = (px(width * scale), px(height * scale));
    cx.simulate_resize(size(width, height));
    cx.run_until_parked();
    (width, height)
}

#[gpui::test]
fn the_edges_line_up(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (_, visual) = install(cx, None, &hooks);
    let (width, height) = fitted(visual, INSTALL_SIZE);
    let mut at = |name| visual.debug_bounds(name).expect(name);
    let field = at("setup-folder");
    let desktop = at("setup-desktop");
    let browse = at("setup-browse");
    let done = at("setup-install");
    // one line for the choices: 1 of border, 40 in, 64 of label, 12 between
    assert_eq!((field.left(), desktop.left()), (px(117.), px(117.)));
    // the form ends 40 from the right edge and the foot 16
    assert_eq!(browse.right(), width - px(41.));
    assert_eq!(done.right(), width - px(17.));
    assert!(done.bottom() < height - px(10.), "{done:?} in {height:?}");
}

#[gpui::test]
fn the_box_stands_under_the_words(cx: &mut TestAppContext) {
    let hooks = Fake::answering([]);
    let (_, visual) = remove(cx, true, &hooks);
    let (width, height) = fitted(visual, REMOVE_SIZE);
    let data = visual.debug_bounds("setup-remove-data").expect("the box");
    let done = visual.debug_bounds("setup-remove").expect("the button");
    assert_eq!(data.left(), px(1. + 16. + 48. + 14.));
    assert_eq!(done.right(), width - px(17.));
    assert!(data.bottom() < done.top() && done.bottom() < height - px(10.));
}
