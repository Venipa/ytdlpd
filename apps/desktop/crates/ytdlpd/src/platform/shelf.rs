//! The drop shelf on Windows: notices a drag of another program, watches the pointer while it runs,
//! and opens and places the shelf's window.
//!
//! An OLE drag holds the mouse capture with a window of class `CLIPBRDWNDCLASS`, so a WinEvent hook
//! for capture changes says when one starts and ends. Nothing runs between drags. The pointer is
//! looked at every [`LOOK`] while a button holds a drag; there is no mouse hook.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use domain::{ShelfPlace, ShelfSettings};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{
    App, AppContext as _, Bounds, DisplayId, Global, Pixels, Task, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowId, WindowKind, WindowOptions, point, px, size,
};
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use router::{Destination, SettingsPage};
use state::AppState;
use state::shelf::{Clip, Frame, Phase, Screen, layout, place_bounds, screen_for};

use super::copied::Listener;
use views::shelf::{Desk, Event, ShelfView};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::Shell::{
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_CAPTUREEND, EVENT_SYSTEM_CAPTURESTART, GWL_EXSTYLE, GWL_STYLE, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_POPUP,
};

/// How often the pointer is looked at during a drag.
const LOOK: Duration = Duration::from_millis(30);
/// A window the drag has moved over this long without offering a link carries none.
const ANSWER: Duration = Duration::from_millis(300);
/// The drop arrives through the message queue after the drag let go of the capture.
const SETTLE: Duration = Duration::from_millis(250);

/// One look at a running drag.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    on: bool,
    full_screen: bool,
    /// The pointer is in the place.
    in_place: bool,
    /// Links were refused earlier in this drag.
    refused: bool,
    window: Option<Seen>,
}

/// What is known about the window that is open.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    /// It has had links: from then on the view closes it.
    offered: bool,
    /// The pointer is over it.
    over: bool,
    /// Since it was opened.
    open_for: Duration,
    /// The pointer has moved since then.
    moved: bool,
}

/// What a look leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Nothing,
    Open,
    Close,
    /// Close, and keep away for the rest of this drag.
    Refuse,
}

fn step(look: Look) -> Step {
    match look.window {
        Some(_) if !look.on => Step::Close,
        Some(seen) if seen.offered => Step::Nothing,
        Some(seen) if !seen.over && !look.in_place => Step::Close,
        // a drag that carries nothing readable never reaches the view
        Some(seen) if seen.moved && seen.open_for >= ANSWER => Step::Refuse,
        Some(_) => Step::Nothing,
        None if look.on && look.in_place && !look.refused && !look.full_screen => Step::Open,
        None => Step::Nothing,
    }
}

/// `b` in the screen's own pixels: left, top, right, bottom.
fn physical(b: Bounds<Pixels>, scale: f32) -> [i32; 4] {
    let at = |v: Pixels| (f32::from(v) * scale).round() as i32;
    [at(b.left()), at(b.top()), at(b.right()), at(b.bottom())]
}

fn holds([left, top, right, bottom]: [i32; 4], (x, y): (i32, i32)) -> bool {
    x >= left && x < right && y >= top && y < bottom
}

/// Whether a window without a title bar covers the whole monitor: a game, a film, a slide show.
/// A maximized window keeps its caption style, also with a hidden task bar.
fn fills(window: [i32; 4], monitor: [i32; 4], style: u32, class: &str) -> bool {
    let desktop = matches!(class, "Progman" | "WorkerW");
    !desktop
        && style & WS_CAPTION != WS_CAPTION
        && window[0] <= monitor[0]
        && window[1] <= monitor[1]
        && window[2] >= monitor[2]
        && window[3] >= monitor[3]
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Start,
    End,
}

thread_local! {
    /// The hook's way to the app, and the window whose capture is a drag.
    static HOOKED: RefCell<Option<(UnboundedSender<Drag>, isize)>> = const { RefCell::new(None) };
}

fn class_of(window: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: the buffer's length is passed with it.
    let n = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

/// Runs on the main thread, out of its message loop.
unsafe extern "system" fn captured(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    HOOKED.with_borrow_mut(|hooked| {
        let Some((tx, drag)) = hooked else {
            return;
        };
        // the window is often gone by the end, so the end is known by its handle
        if event == EVENT_SYSTEM_CAPTURESTART && class_of(window) == "CLIPBRDWNDCLASS" {
            *drag = window as isize;
            tx.unbounded_send(Drag::Start).ok();
        } else if event == EVENT_SYSTEM_CAPTUREEND && *drag == window as isize {
            *drag = 0;
            tx.unbounded_send(Drag::End).ok();
        }
    });
}

struct Open {
    handle: WindowHandle<ShelfView>,
    offered: bool,
    since: Instant,
    pointer: (i32, i32),
    /// Where it stands, in its screen's logical coordinates.
    at: Bounds<Pixels>,
    screen: Screen,
}

#[derive(Default)]
struct Watcher {
    hook: isize,
    /// Counts drags, so a late end of one does not touch the next.
    drag: u64,
    refused: bool,
    window: Option<Open>,
    /// The shelf Try it shows; it goes by itself, or when a drag starts.
    preview: Option<WindowHandle<ShelfView>>,
    /// Every window opened and not yet reported closed: a refused one is forgotten before it goes.
    ours: Vec<WindowId>,
    looking: Option<Task<()>>,
    /// A debug scene: no drag is watched and no clipboard.
    deaf: bool,
    /// There while copied links are offered.
    listener: Option<Listener>,
    _pump: Option<Task<()>>,
}

impl Global for Watcher {}

/// Whether the window that closed was the shelf's: it counts for neither "show" nor "quit".
pub fn closed_one_of_ours(window: WindowId, cx: &mut App) -> bool {
    if !cx.has_global::<Watcher>() {
        return false;
    }
    let ours = &mut cx.global_mut::<Watcher>().ours;
    let before = ours.len();
    ours.retain(|&w| w != window);
    ours.len() != before
}

/// Watches for drags while the setting is on.
pub fn install(cx: &mut App) {
    let (tx, mut rx) = unbounded();
    HOOKED.set(Some((tx, 0)));
    cx.set_global(Watcher::default());
    cx.set_global(Desk {
        screens: Rc::new(screens),
        try_it: Rc::new(try_it),
    });
    let pump = cx.spawn(async move |cx| {
        while let Some(drag) = rx.next().await {
            cx.update(|cx| match drag {
                Drag::Start => started(cx),
                Drag::End => ended(cx),
            });
        }
    });
    cx.global_mut::<Watcher>()._pump = Some(pump);
    let state = AppState::global(cx);
    cx.observe(&state.settings, |_, cx| follow(cx)).detach();
    cx.observe(&state.shelf, |_, cx| follow_window(cx)).detach();
    follow(cx);
}

/// Whether the clipboard is to be listened to.
fn listens(shelf: &ShelfSettings, deaf: bool) -> bool {
    shelf.on && shelf.copied.on && !deaf
}

/// Makes what `slot` holds when it is wanted and missing, and drops it when it is not.
fn hold_while<T>(slot: &mut Option<T>, wanted: bool, make: impl FnOnce() -> Option<T>) {
    match wanted {
        true if slot.is_none() => *slot = make(),
        true => {}
        false => *slot = None,
    }
}

/// A link was copied: hand it to the shelf, which decides.
fn copied(mut clip: Clip, cx: &mut App) {
    let shelf = settings(cx);
    let Some(screen) = screen(&shelf.place, cx) else {
        return;
    };
    clip.full_screen = !clip.links.is_empty() && full_screen(&screen);
    let known = Arc::new(crate::browser::known);
    AppState::global(cx).shelf.update(cx, |s, cx| {
        s.set_screen(screen.work);
        s.copied(clip, known, cx)
    });
}

/// Sets or takes the hook as the setting says.
fn follow(cx: &mut App) {
    let watcher = cx.global::<Watcher>();
    let listen = listens(&settings(cx), watcher.deaf);
    let mut listener = cx.global_mut::<Watcher>().listener.take();
    hold_while(&mut listener, listen, || {
        // the extractors load on the first check; do it before somebody copies
        crate::browser::warm(&AppState::global(cx).io.handle());
        Listener::new(cx, copied)
    });
    cx.global_mut::<Watcher>().listener = listener;
    if !listen {
        let shelf = AppState::global(cx).shelf;
        shelf.update(cx, |s, cx| s.dismiss_copied(cx));
    }
    let on = settings(cx).on && !cx.global::<Watcher>().deaf;
    let watcher = cx.global_mut::<Watcher>();
    if on && watcher.hook == 0 {
        // SAFETY: an out-of-context hook; the callback is a plain function of this process.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_CAPTURESTART,
                EVENT_SYSTEM_CAPTUREEND,
                std::ptr::null_mut(),
                Some(captured),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_null() {
            log::warn!("shelf: cannot watch for drags");
        }
        watcher.hook = hook as isize;
        // the ids are what `settings.shelf.place.screen` takes
        for s in screens(cx) {
            log::info!("shelf: screen {} main={} work {:?}", s.id, s.main, s.work);
        }
    } else if !on && watcher.hook != 0 {
        // SAFETY: the handle is the one SetWinEventHook gave, taken once.
        unsafe { UnhookWinEvent(watcher.hook as HWINEVENTHOOK) };
        watcher.hook = 0;
        watcher.looking = None;
        close(cx);
        end_preview(cx);
        // what it still showed would open a window again
        let shelf = AppState::global(cx).shelf;
        shelf.update(cx, |s, cx| {
            s.cancel(cx);
            s.close(cx);
        });
    }
}

fn settings(cx: &App) -> ShelfSettings {
    AppState::global(cx).settings.read(cx).get().shelf.clone()
}

fn pointer() -> Option<(i32, i32)> {
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: `at` is written by the call.
    (unsafe { GetCursorPos(&mut at) } != 0).then_some((at.x, at.y))
}

fn button_down() -> bool {
    // SAFETY: no pointers.
    let down = |key: u16| unsafe { GetAsyncKeyState(key as i32) } < 0;
    down(VK_LBUTTON) || down(VK_RBUTTON)
}

// shortcut: a card left from the last drop is not grown to the place for a new drag, so that drag
// only hits where the card lies; grow it when people drop twice within its three seconds
fn started(cx: &mut App) {
    // the real one takes its place
    end_preview(cx);
    let watcher = cx.global_mut::<Watcher>();
    watcher.drag += 1;
    watcher.refused = false;
    let looking = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(LOOK).await;
            cx.update(|cx| match button_down() {
                true => look(cx),
                // the end of the capture was missed
                false => ended(cx),
            });
        }
    });
    cx.global_mut::<Watcher>().looking = Some(looking);
    look(cx);
}

fn ended(cx: &mut App) {
    let watcher = cx.global_mut::<Watcher>();
    if watcher.looking.take().is_none() {
        return;
    }
    let drag = watcher.drag;
    match &watcher.window {
        Some(open) if !open.offered => close(cx),
        _ => cx
            .spawn(async move |cx| {
                cx.background_executor().timer(SETTLE).await;
                cx.update(|cx| {
                    // cancelled, or dropped elsewhere; after a drop on the shelf nothing is held
                    if cx.global::<Watcher>().drag == drag {
                        let shelf = AppState::global(cx).shelf;
                        shelf.update(cx, |s, cx| s.drag_ended(cx));
                    }
                });
            })
            .detach(),
    }
}

fn screens(cx: &App) -> Vec<Screen> {
    let main = cx.primary_display().map(|d| d.id());
    cx.displays()
        .iter()
        .map(|d| {
            let (mut x, mut y) = (96, 96);
            let monitor = u64::from(d.id()) as usize as HMONITOR;
            // SAFETY: out pointers to locals; a stale monitor handle only fails the call.
            unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
            Screen {
                id: d.uuid().map(|u| u.to_string()).unwrap_or_default(),
                display: d.id(),
                bounds: d.bounds(),
                work: d.visible_bounds(),
                scale: x as f32 / 96.0,
                main: main == Some(d.id()),
            }
        })
        .collect()
}

fn screen(place: &ShelfPlace, cx: &App) -> Option<Screen> {
    screen_for(&screens(cx), place.screen.as_deref()).cloned()
}

/// Whether a program fills the screen the shelf would stand on.
fn full_screen(screen: &Screen) -> bool {
    let mut state = 0;
    // SAFETY: `state` is written by the call.
    if unsafe { SHQueryUserNotificationState(&mut state) } == 0
        && matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
    {
        return true;
    }
    let none = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut rect = none;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: none,
        rcWork: none,
        dwFlags: 0,
    };
    // SAFETY: a null or stale window only fails these calls, which leave the zeroed rects.
    let (window, style, ok) = unsafe {
        let window = GetForegroundWindow();
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let ok = !window.is_null()
            && GetWindowRect(window, &mut rect) != 0
            && GetMonitorInfoW(monitor, &mut info) != 0;
        (window, GetWindowLongPtrW(window, GWL_STYLE) as u32, ok)
    };
    let sides = |r: RECT| [r.left, r.top, r.right, r.bottom];
    // the same screen: the middle of its work area lies on that monitor
    let middle = screen.work.center();
    let middle = (
        (f32::from(middle.x) * screen.scale) as i32,
        (f32::from(middle.y) * screen.scale) as i32,
    );
    ok && holds(sides(info.rcMonitor), middle)
        && fills(sides(rect), sides(info.rcMonitor), style, &class_of(window))
}

fn look(cx: &mut App) {
    let Some(pointer) = pointer() else {
        return;
    };
    let shelf = settings(cx);
    let Some(screen) = screen(&shelf.place, cx) else {
        return;
    };
    let place = place_bounds(&shelf.place, screen.work);
    let in_place = holds(physical(place, screen.scale), pointer);
    // a drag into the place takes over from a copied link's tab or shelf
    let entity = AppState::global(cx).shelf;
    if in_place && entity.update(cx, |s, cx| s.dismiss_copied(cx)) {
        close(cx);
    }
    let offered = entity.read(cx).phase() != Phase::Hidden;
    // a window the view has closed is forgotten
    if let Some(open) = &cx.global::<Watcher>().window
        && open.handle.entity(cx).is_err()
    {
        cx.global_mut::<Watcher>().window = None;
    }
    let watcher = cx.global_mut::<Watcher>();
    let seen = watcher.window.as_mut().map(|open| {
        open.offered |= offered;
        Seen {
            offered: open.offered,
            over: holds(physical(open.at, open.screen.scale), pointer),
            open_for: open.since.elapsed(),
            moved: open.pointer != pointer,
        }
    });
    let refused = watcher.refused;
    let mut look = Look {
        on: shelf.on,
        full_screen: false,
        in_place,
        refused,
        window: seen,
    };
    // asked only when it matters
    look.full_screen = step(look) == Step::Open && full_screen(&screen);
    match step(look) {
        Step::Nothing => {}
        Step::Open => open(&shelf, screen, pointer, cx),
        Step::Close => close(cx),
        Step::Refuse => {
            cx.global_mut::<Watcher>().refused = true;
            close(cx);
        }
    }
}

/// The transparent window a drag runs into: the place and, over it, the header to come.
fn open(shelf: &ShelfSettings, screen: Screen, pointer: (i32, i32), cx: &mut App) {
    AppState::global(cx)
        .shelf
        .update(cx, |s, _| s.set_screen(screen.work));
    let bounds = layout(Frame {
        work: screen.work,
        place: &shelf.place,
        choices: shelf.choices,
        rows: &[],
        ending: None,
    })
    .window;
    open_at(bounds, screen, pointer, false, cx);
}

/// Opens the window there and listens to its view. `offered`: it already has its links, so the
/// view closes it.
fn open_at(
    bounds: Bounds<Pixels>,
    screen: Screen,
    pointer: (i32, i32),
    offered: bool,
    cx: &mut App,
) {
    let Some(handle) = window(bounds, screen.display, ShelfView::new, cx) else {
        return;
    };
    if let Ok(view) = handle.entity(cx) {
        cx.subscribe(&view, |_, event, cx| match event {
            Event::Refused => {
                let watcher = cx.global_mut::<Watcher>();
                watcher.refused = true;
                watcher.window = None;
            }
            Event::Settings => {
                super::emit(super::Event::Show, cx);
                router::navigate(Destination::Settings(SettingsPage::Shelf), cx);
            }
        })
        .detach();
    }
    let scale = screen.scale;
    cx.global_mut::<Watcher>().window = Some(Open {
        handle,
        offered,
        since: Instant::now(),
        pointer,
        at: bounds,
        screen,
    });
    place(handle, bounds, scale, cx);
}

fn close(cx: &mut App) {
    if let Some(open) = &cx.global::<Watcher>().window {
        let handle = open.handle;
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
        cx.global_mut::<Watcher>().window = None;
    }
}

/// The shelf at its place for a moment, as it first comes out: nothing is added and nothing read.
fn try_it(cx: &mut App) {
    end_preview(cx);
    let shelf = settings(cx);
    let Some(screen) = screen(&shelf.place, cx) else {
        return;
    };
    let layout = layout(Frame {
        work: screen.work,
        place: &shelf.place,
        choices: shelf.choices,
        rows: &[],
        ending: None,
    });
    let bounds = layout.window;
    let default = AppState::global(cx).default_preset("", cx);
    let view = move |window: &mut gpui::Window, cx: &mut gpui::Context<ShelfView>| {
        ShelfView::preview(layout, default, window, cx)
    };
    let Some(handle) = window(bounds, screen.display, view, cx) else {
        return;
    };
    cx.global_mut::<Watcher>().preview = Some(handle);
    place(handle, bounds, screen.scale, cx);
}

fn end_preview(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<Watcher>().preview.take() {
        // one that has gone by itself only fails this
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    }
}

/// Moves the window when the layout changes: the choices arrive, or an ending begins. A copied
/// link has no drag to open one, so it is opened here.
fn follow_window(cx: &mut App) {
    let entity = AppState::global(cx).shelf;
    let shelf = entity.read(cx);
    let needs = shelf.needs_window();
    let Some(bounds) = shelf.layout(cx).map(|l| l.window) else {
        return;
    };
    // a window the view has closed is forgotten
    if let Some(open) = &cx.global::<Watcher>().window
        && open.handle.entity(cx).is_err()
    {
        cx.global_mut::<Watcher>().window = None;
    }
    let watcher = cx.global_mut::<Watcher>();
    match watcher.window.as_mut() {
        Some(open) if open.at != bounds => {
            open.at = bounds;
            let (handle, scale) = (open.handle, open.screen.scale);
            place(handle, bounds, scale, cx);
        }
        None if needs => {
            if let Some(screen) = screen(&settings(cx).place, cx) {
                open_at(bounds, screen, (0, 0), true, cx);
            }
        }
        _ => {}
    }
}

/// A window of the shelf's kind: hidden until [`place`] shows it.
fn window(
    bounds: Bounds<Pixels>,
    display: DisplayId,
    view: impl FnOnce(&mut gpui::Window, &mut gpui::Context<ShelfView>) -> ShelfView,
    cx: &mut App,
) -> Option<WindowHandle<ShelfView>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: Some(display),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("ytdlpd".into()),
        // it never has the focus, and gpui holds such a window to 30 frames a second otherwise
        inactive_frame_interval: None,
        ..Default::default()
    };
    let handle = cx
        .open_window(options, |window, cx| {
            window.set_rem_size(ui::ActiveTheme::theme(cx).font_size);
            cx.new(|cx| view(window, cx))
        })
        .inspect_err(|e| log::warn!("shelf: cannot open the window: {e:#}"))
        .ok()?;
    cx.global_mut::<Watcher>().ours.push(handle.window_id());
    Some(handle)
}

/// Puts the window exactly on `bounds` without giving it the focus. Win32 answers these calls with
/// messages to gpui, so they run outside any update.
fn place(handle: WindowHandle<ShelfView>, bounds: Bounds<Pixels>, scale: f32, cx: &mut App) {
    cx.spawn(async move |cx| {
        let hwnd = handle.update(cx, |_, window, _| match window.window_handle() {
            Ok(h) => match h.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            },
            Err(_) => None,
        });
        let Ok(Some(hwnd)) = hwnd else {
            return;
        };
        show_at(hwnd as HWND, physical(bounds, scale));
        handle
            .update(cx, |view, window, cx| {
                view.placed(bounds.origin);
                window.refresh();
                cx.notify();
            })
            .ok();
        // a moved window shows its old picture until it is drawn again, so not a frame later
        // SAFETY: as in `show_at`.
        unsafe {
            RedrawWindow(
                hwnd as HWND,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_UPDATENOW,
            );
        }
    })
    .detach();
}

fn show_at(hwnd: HWND, [left, top, right, bottom]: [i32; 4]) {
    let off: i32 = 1;
    // SAFETY: our own window; a closed one only fails the calls.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            (&raw const off).cast(),
            size_of::<i32>() as u32,
        );
        // no frame, so the window is its client area, and no click or drop activates it
        SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP as isize);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        // twice: moving to a screen of another scale makes the window resize itself once
        for _ in 0..2 {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                left,
                top,
                right - left,
                bottom - top,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// Opens the shelf's window with a made-up state, for `--screen shelf-…`. `shelf-live` is the
/// real window after three seconds, without the watcher: for a drag made by a test.
pub fn open_scene(name: &str, cx: &mut App) -> bool {
    // a picture watches nothing of the user's
    if name.starts_with("shelf-") {
        cx.global_mut::<Watcher>().deaf = true;
        let settings = AppState::global(cx).settings;
        settings.update(cx, |s, cx| s.update(|s| s.shelf.on = true, cx));
        follow(cx);
    }
    // the settings page with copied links on, in the main window
    if name == "shelf-settings-copied" {
        let settings = AppState::global(cx).settings;
        settings.update(cx, |s, cx| s.update(|s| s.shelf.copied.on = true, cx));
        router::navigate(Destination::Settings(SettingsPage::Shelf), cx);
        return false;
    }
    if name == "shelf-live" {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            cx.update(|cx| {
                let shelf = settings(cx);
                if let Some(screen) = screen(&shelf.place, cx) {
                    open(&shelf, screen, (0, 0), cx);
                }
            });
        })
        .detach();
        return true;
    }
    let Some(content) = ShelfView::scene_content(name) else {
        return false;
    };
    let shelf = settings(cx);
    let Some(screen) = screen(&shelf.place, cx) else {
        return false;
    };
    let bounds = content.layout().window;
    // the scene's layout is made for a work area of its own: stand it on the real screen
    let at = Bounds::new(
        point(screen.work.left() + px(8.), screen.work.top() + px(8.)),
        size(bounds.size.width, bounds.size.height),
    );
    let name = name.to_string();
    let scene = move |window: &mut gpui::Window, cx: &mut gpui::Context<ShelfView>| {
        ShelfView::scene(&name, window, cx).expect("a known scene")
    };
    let Some(handle) = window(at, screen.display, scene, cx) else {
        return false;
    };
    place(handle, at, screen.scale, cx);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A refused window is forgotten before it closes, and still must not quit the app.
    #[gpui::test]
    fn a_refused_window_is_still_ours_when_it_closes(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let id = WindowId::from(7);
            cx.set_global(Watcher {
                ours: vec![id],
                ..Default::default()
            });
            assert!(!closed_one_of_ours(WindowId::from(8), cx));
            assert!(closed_one_of_ours(id, cx));
            assert!(!closed_one_of_ours(id, cx));
        });
    }

    /// Else the next progress of a download brings back what was switched off.
    #[gpui::test]
    fn switched_off_the_shelf_forgets_its_list(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let app = cx.update(|cx| {
            let args = state::InitArgs {
                data_dir: Some(dir.path().to_path_buf()),
                backend: Some(Arc::new(state::FakeBackend::manual())),
                tools: Some(Arc::new(state::FakeTools::new(None, false))),
                ..Default::default()
            };
            let app = state::init(args, cx).unwrap();
            install(cx);
            app
        });
        while !cx.update(|cx| app.downloads.read(cx).loaded()) {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        let set = |cx: &mut gpui::TestAppContext, change: fn(&mut ShelfSettings)| {
            app.settings
                .update(cx, |s, cx| s.update(|s| change(&mut s.shelf), cx));
            cx.run_until_parked();
        };
        set(cx, |shelf| {
            shelf.on = true;
            shelf.after = domain::ShelfAfter::Stay;
        });
        app.shelf.update(cx, |s, cx| {
            s.set_screen(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1920.), px(1040.)),
            ));
            assert!(s.offer(vec!["https://a.example/v".into()], cx));
            s.drop_at(point(px(1900.), px(10.)), cx);
        });
        assert_eq!(app.shelf.read_with(cx, |s, _| s.phase()), Phase::Stay);
        set(cx, |shelf| shelf.on = false);
        assert_eq!(app.shelf.read_with(cx, |s, _| s.phase()), Phase::Hidden);
    }

    #[test]
    fn nothing_listens_while_copied_links_are_off() {
        let on = |shelf: bool, copied: bool| ShelfSettings {
            on: shelf,
            copied: domain::CopiedSettings {
                on: copied,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!listens(&ShelfSettings::default(), false));
        assert!(!listens(&on(false, true), false));
        assert!(!listens(&on(true, false), false));
        assert!(!listens(&on(true, true), true));
        assert!(listens(&on(true, true), false));
        // the registration is made only when wanted, once, and dropped when no longer
        let (mut slot, made) = (None, std::cell::Cell::new(0));
        let make = || {
            made.set(made.get() + 1);
            Some(())
        };
        hold_while(&mut slot, false, make);
        assert_eq!((slot, made.get()), (None, 0));
        hold_while(&mut slot, true, make);
        hold_while(&mut slot, true, make);
        assert_eq!((slot, made.get()), (Some(()), 1));
        hold_while(&mut slot, false, make);
        assert_eq!(slot, None);
    }

    fn look() -> Look {
        Look {
            on: true,
            in_place: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_drag_in_the_place_opens_unless_quiet_or_refused() {
        assert_eq!(step(look()), Step::Open);
        for quiet in [
            Look {
                on: false,
                ..look()
            },
            Look {
                full_screen: true,
                ..look()
            },
            Look {
                in_place: false,
                ..look()
            },
            Look {
                refused: true,
                ..look()
            },
        ] {
            assert_eq!(step(quiet), Step::Nothing, "{quiet:?}");
        }
    }

    #[test]
    fn a_window_without_links_goes_and_one_with_links_is_left_to_the_view() {
        let fresh = Seen {
            over: true,
            ..Default::default()
        };
        let with = |seen: Seen| Look {
            window: Some(seen),
            ..look()
        };
        assert_eq!(step(with(fresh)), Step::Nothing);
        // resting: the program may not have asked the window yet
        let resting = Seen {
            open_for: ANSWER,
            ..fresh
        };
        assert_eq!(step(with(resting)), Step::Nothing);
        let moved = Seen {
            moved: true,
            ..resting
        };
        assert_eq!(step(with(moved)), Step::Refuse);
        let out = Look {
            in_place: false,
            ..with(Seen {
                over: false,
                ..fresh
            })
        };
        assert_eq!(step(out), Step::Close);
        let offered = Look {
            in_place: false,
            full_screen: true,
            ..with(Seen {
                offered: true,
                over: false,
                ..moved
            })
        };
        assert_eq!(step(offered), Step::Nothing);
        assert_eq!(
            step(Look {
                on: false,
                ..offered
            }),
            Step::Close
        );
    }

    fn screen_at(id: &str, x: f32, y: f32, scale: f32, main: bool) -> Screen {
        let work = Bounds::new(point(px(x), px(y)), size(px(1920.), px(1040.)));
        Screen {
            id: id.into(),
            display: DisplayId::new(1),
            bounds: work,
            work,
            scale,
            main,
        }
    }

    #[test]
    fn the_named_screen_or_the_main_one() {
        let screens = [
            screen_at("a", 0., 0., 1.0, false),
            screen_at("b", -1280., -200., 1.5, true),
        ];
        assert_eq!(screen_for(&screens, Some("a")).unwrap().id, "a");
        assert_eq!(screen_for(&screens, Some("gone")).unwrap().id, "b");
        assert_eq!(screen_for(&screens, None).unwrap().id, "b");
        assert!(screen_for(&[], None).is_none());
    }

    #[test]
    fn the_place_is_found_in_physical_pixels_left_of_and_above_the_main_screen() {
        // 150 % on a screen whose logical origin is negative
        let screen = screen_at("b", -1280., -200., 1.5, false);
        let place = place_bounds(&ShelfPlace::default(), screen.work);
        let [left, top, right, bottom] = physical(place, screen.scale);
        assert_eq!([left, top, right, bottom], [615, -300, 960, -74]);
        assert!(holds([left, top, right, bottom], (left, top)));
        assert!(!holds([left, top, right, bottom], (right, top)));
    }

    #[test]
    fn only_a_frameless_window_over_the_whole_monitor_fills_the_screen() {
        let monitor = [0, 0, 1920, 1080];
        assert!(fills(monitor, monitor, WS_POPUP, "Chrome_WidgetWin_1"));
        // maximized with a hidden task bar
        assert!(!fills(
            [-8, -8, 1928, 1088],
            monitor,
            WS_CAPTION,
            "Chrome_WidgetWin_1"
        ));
        assert!(!fills(monitor, monitor, WS_POPUP, "WorkerW"));
        assert!(!fills([0, 0, 1920, 1040], monitor, WS_POPUP, "x"));
    }
}
