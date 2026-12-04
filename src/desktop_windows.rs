//! The Windows desktop integration, on NSH's desktop API: the tray icon and its quick panel, the global shortcuts,
//! launch at login (NSH's Run key) and desktop notifications. Closing the main window hides it while the tray icon
//! shows; "Quit" is the way out. The panel opens next to the tray icon on the taskbar's display, on the work area's side
//! of the taskbar wherever that is, otherwise at the bottom right of the primary display's work area. Over a taskbar at
//! the bottom, its bottom edge stays put as its height follows the content.
//!
//! Everything here runs on the engine thread. Windows and handlers are made under the root's owner.
use crate::{
    i18n::{self, Language},
    platform,
};
use nsh_core::{
    desktop::{SizeToContent, WindowAttributes, WindowFrame, WindowKind, WindowPosition},
    element::desktop::{
        MenuItem, WindowRef, displays, on_app_quit, open_window, register_global_shortcut, set_tray, tray, unregister_all_global_shortcuts,
        window,
    },
    prelude::*,
};
use safay_app::{controller::Controller, preferences::Preferences};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

/// The quick panel, as wide as on the other desktops.
pub const PANEL_WIDTH: f32 = 310.0;
/// The lock screen's height, the panel's tallest usual one.
const PANEL_HEIGHT: f32 = 430.0;
/// The panel's corners: Windows 11 rounds them itself (8 px), and the content's border follows; Windows 10's are square.
pub fn panel_radius() -> f32 {
    if platform::windows::rounds_corners() { 8.0 } else { 0.0 }
}
/// How far under the top of a display's visible area a notice sits. The on-screen selection uses the same inset.
pub const NOTICE_TOP: f32 = 44.0;
const PANEL_GAP: f32 = 8.0;

#[derive(Clone, Copy)]
struct Desktop {
    owner: Stored<Owner>,
    controller: Stored<Arc<Controller>>,
    preview: bool,
    preferences: Signal<Option<Preferences>>,
    language: Signal<Language>,
    /// Where the tray icon was when it was last clicked.
    icon: Signal<Option<Bounds<Points>>>,
}

thread_local! {
    static DESKTOP: Cell<Option<Desktop>> = const { Cell::new(None) };
    static PANEL: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static LAUNCHED: Cell<bool> = const { Cell::new(false) };
    static PANEL_CLOSED: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    /// The screen y the open panel's bottom edge keeps, over a taskbar at the bottom.
    static PANEL_BOTTOM: Cell<Option<f32>> = const { Cell::new(None) };
    static MENU: Cell<(bool, u64)> = const { Cell::new((false, 0)) };
    static KEYS: RefCell<Option<[Option<String>; 3]>> = const { RefCell::new(None) };
    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

fn desktop() -> Option<Desktop> {
    DESKTOP.with(Cell::get)
}

/// Runs `f` under the root's owner, so windows it opens outlive the view that asked for them.
pub fn in_root(f: impl FnOnce()) {
    match desktop() {
        Some(d) => d.owner.get().run(f),
        None => f(),
    }
}

pub fn install(controller: Arc<Controller>, preview: bool) {
    if preview {
        platform::biometric::use_preview_scope();
    }
    let d = Desktop {
        owner: stored(Owner::current()),
        controller: stored(controller),
        preview,
        preferences: signal(None),
        language: signal(Language::default()),
        icon: signal(None),
    };
    DESKTOP.with(|slot| slot.set(Some(d)));
    // Whether a camera is attached, off this thread, so Add Account can dim "Use Camera" before it opens.
    std::thread::spawn(platform::camera::present);

    let state = signal(None::<(bool, Language)>);
    effect(move || {
        let next = d.preferences.get().map(|p| (p.tray_icon, d.language.get()));
        if untracked(|| state.get()) != next {
            state.set(next);
        }
    });
    effect(move || {
        let Some((visible, language)) = state.get() else { return };
        if !visible {
            set_tray(None);
            return;
        }
        let label = |key: &str| i18n::tr(language, key).to_string();
        set_tray(
            tray()
                .icon(asset!("menubar-template.svg"))
                .tooltip("Safay")
                .on_click(move |event| {
                    if event.bounds.is_some() {
                        d.icon.set(event.bounds);
                    }
                    toggle_panel();
                })
                .menu([
                    MenuItem::new(label("Open Safay")).on_select(open_main),
                    MenuItem::new(label("Settings")).on_select(open_settings),
                    MenuItem::new(label("Check for Updates"))
                        .disabled(!platform::updates_configured())
                        .on_select(platform::request_update_check),
                    MenuItem::separator(),
                    MenuItem::new(label("Quit")).on_select(platform::quit),
                ]),
        );
    });

    let keys = signal(None::<[Option<String>; 3]>);
    effect(move || {
        let next = d
            .preferences
            .get()
            .map(|p| [p.hotkey_panel, p.hotkey_main, p.hotkey_capture].map(|h| h.and_then(platform::hotkeys::keystroke)));
        if untracked(|| keys.get()) != next {
            keys.set(next);
        }
    });
    effect(move || {
        let Some(keys) = keys.get() else { return };
        KEYS.with(|slot| *slot.borrow_mut() = Some(keys.clone()));
        bind(&keys);
    });
    on_app_quit(|| async { unregister_all_global_shortcuts() });

    spawn(async move {
        loop {
            let _ = next_second_instance().await;
            open_main();
        }
    });
    spawn(async move {
        loop {
            let url = next_url_scheme_open().await;
            if url.starts_with(&format!("{}:", platform::URL_SCHEME)) {
                open_main();
            }
        }
    });
}

fn bind(keys: &[Option<String>; 3]) {
    unregister_all_global_shortcuts();
    if PAUSED.with(Cell::get) {
        return;
    }
    let actions: [fn(); 3] = [toggle_panel, open_main, platform::request_capture_from_shortcut];
    for (keystroke, action) in keys.iter().zip(actions) {
        if let Some(keystroke) = keystroke {
            drop(register_global_shortcut(keystroke, action));
        }
    }
}

pub fn apply(preferences: Preferences, language: Language) {
    let Some(d) = desktop() else { return };
    if d.language.get_untracked() != language {
        d.language.set(language);
    }
    if d.preferences.get_untracked() != Some(preferences) {
        d.preferences.set(Some(preferences));
    }
    if !LAUNCHED.with(|l| l.replace(true)) && preferences.background_launch && preferences.tray_icon {
        HIDDEN.with(|h| h.set(true));
    }
    if !preferences.tray_icon && HIDDEN.with(|h| h.replace(false)) {
        crate::shell::main_ref().show();
    }
}

pub fn notice(_tone: crate::store::Tone, text: String) {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        let mut notification = nsh_core::notifications::Notification::new("capture", "Safay", text);
        notification.silent = true;
        spawn(async move {
            let _ = show_notification(notification).await;
        });
    });
}

pub fn open_main() {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        close_panel();
        HIDDEN.with(|h| h.set(false));
        let main = crate::shell::main_ref();
        main.show();
        main.focus();
    });
}

pub fn installed() -> bool {
    desktop().is_some()
}

pub fn open_update(version: String, notes: Option<String>) {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        close_panel();
        let mut attributes = WindowAttributes::default();
        attributes.min_size = Some(Some(size(px(480.0), px(360.0))));
        attributes.minimizable = Some(false);
        attributes.maximizable = Some(false);
        let (controller, preview) = (d.controller.get(), d.preview);
        open_window(
            window()
                .id("update")
                .title(move || i18n::tr(d.language.get(), "Software Update").to_string())
                .default_size(size(px(560.0), px(440.0)))
                .attributes(attributes)
                .content(move || crate::update_window(controller.clone(), preview, version.clone(), notes.clone())),
        );
    });
}

pub fn open_settings() {
    platform::request_sheet(crate::store::Sheet::Settings);
    open_main();
}

/// A rectangle as left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edges4 {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}
impl Edges4 {
    fn of(b: Bounds<Points>) -> Self {
        Edges4 { left: b.origin.x.0, top: b.origin.y.0, right: b.origin.x.0 + b.size.width.0, bottom: b.origin.y.0 + b.size.height.0 }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// Where the panel opens, `(left, top, bottom)`: `bottom` is the edge it keeps over a taskbar at the bottom. `whole` and
/// `work` are the display's bounds and work area; `icon`, the tray icon's bounds when known.
fn place(whole: Edges4, work: Edges4, icon: Option<Edges4>, height: f32) -> (f32, f32, Option<f32>) {
    let fit_x = |x: f32| x.clamp(work.left + PANEL_GAP, (work.right - PANEL_WIDTH - PANEL_GAP).max(work.left + PANEL_GAP));
    let fit_y = |y: f32| y.clamp(work.top + PANEL_GAP, (work.bottom - height - PANEL_GAP).max(work.top + PANEL_GAP));
    let Some(icon) = icon else {
        let bottom = work.bottom - PANEL_GAP;
        return (fit_x(work.right - PANEL_WIDTH - PANEL_GAP), fit_y(bottom - height), Some(bottom));
    };
    // The taskbar is on the side the work area leaves free of the display.
    if work.left > whole.left {
        (work.left + PANEL_GAP, fit_y(icon.top), None)
    } else if work.right < whole.right {
        (work.right - PANEL_WIDTH - PANEL_GAP, fit_y(icon.top), None)
    } else if work.top > whole.top {
        (fit_x(icon.right - PANEL_WIDTH), work.top + PANEL_GAP, None)
    } else {
        // At the bottom (or hidden there): the panel stands on it.
        let bottom = work.bottom.min(icon.top) - PANEL_GAP;
        (fit_x(icon.right - PANEL_WIDTH), fit_y(bottom - height), Some(bottom))
    }
}

/// The panel's position on the display with the tray icon (the primary one when that is not known), and the bottom edge
/// it keeps there.
fn panel_origin() -> (WindowPosition, Option<f32>) {
    let screens = displays();
    let icon = desktop().and_then(|d| d.icon.get_untracked());
    let center = icon.map(|b| (b.origin.x.0 + b.size.width.0 / 2.0, b.origin.y.0 + b.size.height.0 / 2.0));
    let screen = center
        .and_then(|(x, y)| screens.iter().find(|d| Edges4::of(d.bounds).contains(x, y)))
        .or_else(|| screens.iter().find(|d| d.primary))
        .or(screens.first());
    let Some(screen) = screen else { return (WindowPosition::Center, None) };
    let (x, y, bottom) = place(Edges4::of(screen.bounds), Edges4::of(screen.visible_bounds), icon.map(Edges4::of), PANEL_HEIGHT);
    (WindowPosition::At(point(px(x), px(y))), bottom)
}

/// The panel's window as its content opens (`panel_window`): over a taskbar at the bottom, its first height and each
/// new one move it so its bottom edge stays where it opened. The effect goes with the content.
pub fn panel_opened(window: WindowRef) {
    let Some(bottom) = PANEL_BOTTOM.with(Cell::get) else { return };
    effect(move || {
        let Some(b) = window.state().map(|state| state.bounds) else { return };
        let top = bottom - b.size.height.0;
        if (b.origin.y.0 - top).abs() > 0.5 {
            window.set_bounds(WindowFrame { y: Some(px(top)), ..Default::default() });
        }
    });
}

pub fn toggle_panel() {
    let Some(d) = desktop() else { return };
    if PANEL.with(|p| p.borrow().is_some()) {
        close_panel();
        return;
    }
    if PANEL_CLOSED.with(Cell::get).is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(300)) {
        return;
    }
    let (position, bottom) = panel_origin();
    PANEL_BOTTOM.with(|b| b.set(bottom));
    d.owner.get().run(|| {
        let mut attributes = WindowAttributes::default();
        attributes.size_to_content = Some(SizeToContent::Height);
        attributes.close_on_blur = Some(false);
        let (controller, preview) = (d.controller.get(), d.preview);
        let opened = open_window(
            window()
                .id("panel")
                .kind(WindowKind::Popup)
                .title("Safay")
                .default_size(size(px(PANEL_WIDTH), px(PANEL_HEIGHT)))
                .default_position(position)
                .attributes(attributes)
                .on_open_change(|_| {
                    PANEL.with(|p| p.borrow_mut().take());
                    PANEL_CLOSED.with(|at| at.set(Some(std::time::Instant::now())));
                    MENU.with(|m| m.set((false, m.get().1 + 1)));
                })
                .content(move || crate::panel_window(controller.clone(), preview)),
        );
        if let Some(panel) = opened {
            PANEL.with(|p| *p.borrow_mut() = Some(panel));
        }
    });
}

/// The shortcut editor records (`true`) or stops. While it records, the shortcuts are off so the key being recorded
/// reaches the field.
pub fn pause_shortcuts(paused: bool) {
    PAUSED.with(|p| p.set(paused));
    if let Some(keys) = KEYS.with(|slot| slot.borrow().clone()) {
        bind(&keys);
    }
}

pub fn menu_open(open: bool) {
    let Some(panel) = PANEL.with(|p| p.borrow().clone()) else { return };
    let turn = MENU.with(|m| {
        let turn = m.get().1 + 1;
        m.set((true, turn));
        turn
    });
    if open {
        return;
    }
    panel.focus();
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        set_timeout(std::time::Duration::from_millis(400), move || {
            MENU.with(|m| {
                if m.get().1 == turn {
                    m.set((false, turn));
                }
            })
        });
    });
}

pub fn panel_blurred() {
    if !MENU.with(|m| m.get().0) {
        close_panel();
    }
}

pub fn close_panel() {
    if let Some(panel) = PANEL.with(|p| p.borrow_mut().take()) {
        panel.close();
    }
}

pub fn main_opened() {
    let Some(d) = desktop() else { return };
    let main = crate::shell::main_ref();
    let shown = move || d.preferences.with(|p| p.is_some_and(|p| p.tray_icon));
    let window = main.clone();
    effect(move || {
        let mut attributes = WindowAttributes::default();
        attributes.close_on_press = Some(!shown());
        window.set(attributes);
    });
    let window = main.clone();
    main.on_close_press(move |_| {
        if untracked(shown) {
            close_panel();
            HIDDEN.with(|h| h.set(true));
            window.hide();
        }
    });
    if HIDDEN.with(|h| h.get()) {
        main.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Edges4 = Edges4 { left: 0.0, top: 0.0, right: 1920.0, bottom: 1080.0 };

    #[test]
    fn the_panel_stands_on_a_bottom_taskbar_next_to_the_icon() {
        let work = Edges4 { bottom: 1032.0, ..WHOLE };
        let icon = Edges4 { left: 1700.0, top: 1040.0, right: 1724.0, bottom: 1072.0 };
        let (x, y, bottom) = place(WHOLE, work, Some(icon), 430.0);
        assert_eq!((x, bottom), (1724.0 - PANEL_WIDTH, Some(1024.0)));
        assert_eq!(y, 1024.0 - 430.0);
    }

    #[test]
    fn other_taskbar_edges_open_the_panel_beside_them() {
        let icon = Edges4 { left: 1700.0, top: 8.0, right: 1724.0, bottom: 40.0 };
        let (_, y, bottom) = place(WHOLE, Edges4 { top: 48.0, ..WHOLE }, Some(icon), 430.0);
        assert_eq!((y, bottom), (48.0 + PANEL_GAP, None));
        let icon = Edges4 { left: 8.0, top: 900.0, right: 40.0, bottom: 924.0 };
        let (x, y, _) = place(WHOLE, Edges4 { left: 48.0, ..WHOLE }, Some(icon), 430.0);
        assert_eq!(x, 48.0 + PANEL_GAP);
        assert_eq!(y, 1080.0 - 430.0 - PANEL_GAP, "kept inside the work area");
        let (x, _, _) = place(WHOLE, Edges4 { right: 1872.0, ..WHOLE }, Some(icon), 430.0);
        assert_eq!(x, 1872.0 - PANEL_WIDTH - PANEL_GAP);
    }

    #[test]
    fn without_the_icon_the_panel_opens_at_the_work_area_corner() {
        let work = Edges4 { bottom: 1032.0, ..WHOLE };
        assert_eq!(place(WHOLE, work, None, 430.0), (1920.0 - PANEL_WIDTH - PANEL_GAP, 1024.0 - 430.0, Some(1024.0)));
    }
}
