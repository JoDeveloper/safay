//! The app's own windows, tray icon and global shortcuts, on NSH's desktop API (`nsh_core::element::desktop`): the menu
//! bar icon and the quick panel under it, the Settings window, the desktop notice and the system-wide shortcuts. Every
//! window renders from the app's one engine; each still has a `Store` of its own over the shared `Controller`.
//!
//! Everything here runs on the engine thread. Windows and handlers are made under the root's owner, so they outlive
//! the window whose button or menu asked for them. What NSH does not offer stays in `platform::macos` (the Dock
//! policy, system lock events).
use crate::{
    i18n::{self, Language},
    platform,
    store::Tone,
};
use nsh_core::{
    desktop::{SizeToContent, TitleBarOptions, TitleBarStyle, WindowAttributes, WindowCloseCause, WindowKind, WindowLevel, WindowPosition},
    element::desktop::{
        MenuItem, WindowRef, displays, on_reopen, open_window, register_global_shortcut, set_tray, tray, unregister_all_global_shortcuts,
        window,
    },
    prelude::*,
};
use safay_app::{controller::Controller, preferences::Preferences};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    time::{Duration, Instant},
};

/// The menu bar panel: 310 pt wide, 5 pt under the menu bar, 8 pt from the screen's edges, the system's popover radius.
pub const PANEL_WIDTH: f32 = 310.0;
pub const PANEL_RADIUS: f32 = 18.0;
const PANEL_GAP: f32 = 5.0;
const PANEL_EDGE: f32 = 8.0;
/// The desktop notice: Safay's glass card (`components::desktop_card`) centered in a 520 pt wide window, 44 pt under the
/// top of the visible area of the display under the pointer, for 2.6 seconds.
const TOAST_SIZE: (f32, f32) = (520.0, crate::components::CARD_HEIGHT + 4.0);
/// How far under the top of a display's visible area the desktop notice (and the selection's instructions) sit.
pub const NOTICE_TOP: f32 = 44.0;
const TOAST_SHOWN: Duration = Duration::from_millis(2600);
const TOAST_FADE: Duration = Duration::from_millis(250);
/// The main window's least content size.
const MAIN_MIN: (f32, f32) = (880.0, 620.0);

#[derive(Clone, Copy)]
struct Desktop {
    owner: Stored<Owner>,
    controller: Stored<Arc<Controller>>,
    preview: bool,
    /// What the tray and the shortcuts follow; `None` until the main window's store has loaded the preferences.
    preferences: Signal<Option<Preferences>>,
    language: Signal<Language>,
    /// Where the menu bar icon was when it was last clicked.
    icon: Signal<Option<Bounds<Points>>>,
    /// Counts desktop notices, so an older one's timer leaves a newer one alone.
    notices: Signal<u64>,
}

thread_local! {
    static DESKTOP: Cell<Option<Desktop>> = const { Cell::new(None) };
    static PANEL: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static TOAST: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    /// When the panel last closed because it lost the keyboard: a click on the icon does that first, and must not
    /// open it again.
    static PANEL_BLURRED: Cell<Option<Instant>> = const { Cell::new(None) };
    static LAUNCHED: Cell<bool> = const { Cell::new(false) };
}

fn desktop() -> Option<Desktop> {
    DESKTOP.with(Cell::get)
}

/// Runs `f` under the root's owner, so windows it opens outlive the view that asked for them (as it is without the
/// desktop integration).
pub fn in_root(f: impl FnOnce()) {
    match desktop() {
        Some(d) => d.owner.get().run(f),
        None => f(),
    }
}

/// Whether this engine's root set up the desktop integration: the app's own launcher does, NSH's test and preview
/// runners do not.
pub fn installed() -> bool {
    desktop().is_some()
}

/// Sets up the main window, the tray and the shortcuts. Called once, while the app's root renders.
pub fn install(controller: Arc<Controller>, preview: bool) {
    let d = Desktop {
        owner: stored(Owner::current()),
        controller: stored(controller),
        preview,
        preferences: signal(None),
        language: signal(Language::default()),
        icon: signal(None),
        notices: signal(0),
    };
    DESKTOP.with(|slot| slot.set(Some(d)));
    // Whether a camera is attached, off this thread, so Add Account can dim "Use Camera" before it opens.
    std::thread::spawn(platform::camera::present);

    // Debug builds: `SAFAY_PREVIEW_UPDATE=<version>` (and `SAFAY_PREVIEW_NOTES=<Markdown file>`) opens the update
    // window at launch, to see a version's notes as users will.
    #[cfg(debug_assertions)]
    if let Ok(version) = std::env::var("SAFAY_PREVIEW_UPDATE") {
        let notes = std::env::var("SAFAY_PREVIEW_NOTES").ok().and_then(|path| std::fs::read_to_string(path).ok());
        set_timeout(Duration::from_millis(800), move || open_update(version.clone(), notes.clone()));
    }

    // A click on the Dock icon while the main window is hidden brings it back.
    on_reopen(open_main);

    // The menu bar icon, its menu in the app's language.
    let shown = signal(None::<(bool, Language)>);
    effect(move || {
        let next = d.preferences.get().map(|p| (p.tray_icon, d.language.get()));
        if untracked(|| shown.get()) != next {
            shown.set(next);
        }
    });
    effect(move || {
        let Some((visible, language)) = shown.get() else { return };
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

    // `safay://` links (the scheme `platform::URL_SCHEME`, claimed in `main.rs`): any of them brings the main window
    // forward. Nothing in a link is read or acted on beyond that.
    spawn(async move {
        loop {
            let url = next_url_scheme_open().await;
            if url.starts_with(&format!("{}:", platform::URL_SCHEME)) {
                open_main();
            }
        }
    });

    // The system-wide shortcuts: registered again only when one of them changes.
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
        unregister_all_global_shortcuts();
        let actions: [fn(); 3] = [toggle_panel, open_main, platform::request_capture_from_shortcut];
        for (keystroke, action) in keys.into_iter().zip(actions) {
            if let Some(keystroke) = keystroke {
                // A keystroke another app holds is not taken; the answer is not awaited.
                drop(register_global_shortcut(&keystroke, action));
            }
        }
    });
}

/// The app's language as the main window last resolved it (for text shown outside a window: Touch ID, notices).
pub fn language() -> Language {
    desktop().map(|d| d.language.get_untracked()).unwrap_or_default()
}

/// The main window's store loaded or changed the preferences.
pub fn apply(preferences: Preferences, language: Language) {
    let Some(d) = desktop() else { return };
    if d.language.get_untracked() != language {
        d.language.set(language);
    }
    if d.preferences.get_untracked() != Some(preferences) {
        d.preferences.set(Some(preferences));
    }
    platform::macos::apply_preferences(preferences);
    // "Start in Menu Bar": at launch the main window goes away and only the menu bar icon remains.
    if !LAUNCHED.replace(true) && preferences.background_launch && preferences.tray_icon {
        crate::shell::main_ref().hide();
        platform::macos::apply_dock(false);
    }
}

/// The main window's content was made (`shell::main_window`): its smallest size, and a close button that hides it and
/// keeps the app, with its menu bar icon, running.
pub fn main_opened() {
    if desktop().is_none() {
        return;
    }
    let main = crate::shell::main_ref();
    let mut attributes = WindowAttributes::default();
    attributes.min_size = Some(Some(size(px(MAIN_MIN.0), px(MAIN_MIN.1))));
    attributes.close_on_press = Some(false);
    main.set(attributes);
    let window = main.clone();
    main.on_close_press(move |_| {
        window.hide();
        // "Only when the main window is open": closing it leaves only the menu bar icon.
        platform::macos::apply_dock(false)
    });
}

/// Brings the main window forward (the tray menu, the panel, a shortcut, the Settings window).
pub fn open_main() {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        close_panel();
        let main = crate::shell::main_ref();
        // Out of sight, it comes back on the display the user is working on.
        if !platform::macos::main_shown()
            && let Some(display) = pointer_display()
        {
            main.center(Some(display.id));
        }
        platform::macos::apply_dock(true);
        main.show();
        main.focus();
    });
}

/// The Settings window (⌘,): 760×520, not resizable, the traffic lights
/// over the panes. Opening it again brings the open one forward.
pub fn open_settings() {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        close_panel();
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        let mut attributes = WindowAttributes::default();
        attributes.title_bar = Some(bar);
        attributes.resizable = Some(false);
        attributes.maximizable = Some(false);
        // The system's sidebar material behind the window, seen through the sidebar;
        // it grays out with the window as AppKit's.
        attributes.backdrop = Some(nsh_core::desktop::Backdrop::Sidebar);
        let (controller, preview) = (d.controller.get(), d.preview);
        open_window(
            window()
                .id("settings")
                .title(move || i18n::tr(d.language.get(), "Settings").to_string())
                .default_size(size(px(760.0), px(520.0)))
                .default_position(WindowPosition::Center)
                .attributes(attributes)
                .content(move || crate::settings_window(controller.clone(), preview)),
        );
    });
}

/// The update window: what `version` brings (`notes`, Markdown) and the choice to install it. 560×440, resizable down to
/// 480×360, the traffic lights over its content. Opening it again brings the open one forward.
pub fn open_update(version: String, notes: Option<String>) {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        close_panel();
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        let mut attributes = WindowAttributes::default();
        attributes.title_bar = Some(bar);
        attributes.min_size = Some(Some(size(px(480.0), px(360.0))));
        attributes.minimizable = Some(false);
        attributes.maximizable = Some(false);
        let (controller, preview) = (d.controller.get(), d.preview);
        open_window(
            window()
                .id("update")
                .title(move || i18n::tr(d.language.get(), "Software Update").to_string())
                .default_size(size(px(560.0), px(440.0)))
                .default_position(WindowPosition::Center)
                .attributes(attributes)
                .content(move || crate::update_window(controller.clone(), preview, version.clone(), notes.clone())),
        );
    });
}

/// The menu bar icon and the panel shortcut: opens the panel, or closes the open one.
pub fn toggle_panel() {
    let Some(d) = desktop() else { return };
    if PANEL.with(|p| p.borrow().is_some()) {
        close_panel();
        return;
    }
    if PANEL_BLURRED.with(Cell::get).is_some_and(|at| at.elapsed() < Duration::from_millis(300)) {
        return;
    }
    d.owner.get().run(|| {
        // Under the icon, without activating the app: the frontmost app keeps its menu bar and Safay's main window
        // stays where it is. The panel takes the keyboard itself, and closes on Escape or when it loses it.
        let mut attributes = WindowAttributes::default();
        attributes.activate = Some(false);
        attributes.transparent = Some(true);
        attributes.size_to_content = Some(SizeToContent::Height);
        attributes.level = Some(WindowLevel::AboveDock);
        let (controller, preview) = (d.controller.get(), d.preview);
        let opened = open_window(
            window()
                .id("panel")
                .kind(WindowKind::Popup)
                .default_size(size(px(PANEL_WIDTH), px(430.0)))
                .default_position(WindowPosition::At(panel_origin(d.icon.get_untracked())))
                .attributes(attributes)
                .on_open_change(|event| {
                    PANEL.with(|p| p.borrow_mut().take());
                    platform::macos::unwatch_outside_clicks();
                    if event.reason == WindowCloseCause::Blur {
                        PANEL_BLURRED.with(|at| at.set(Some(Instant::now())));
                    }
                })
                .content(move || crate::panel_window(controller.clone(), preview)),
        );
        if let Some(panel) = opened {
            PANEL.with(|p| *p.borrow_mut() = Some(panel));
            // A click in another app closes it too: the panel keeps the keyboard then, so no blur tells.
            let (clicked, clicks) = std::sync::mpsc::channel();
            platform::macos::watch_outside_clicks(clicked);
            spawn(async move {
                if blocking(move || clicks.recv().is_ok()).await.unwrap_or(false) {
                    PANEL_BLURRED.with(|at| at.set(Some(Instant::now())));
                    close_panel();
                }
            });
        }
    });
}

/// Closes the panel (its own buttons that leave it, opening another window).
pub fn close_panel() {
    if let Some(panel) = PANEL.with(|p| p.borrow_mut().take()) {
        platform::macos::unwatch_outside_clicks();
        panel.close();
    }
}

/// The display the pointer is on: where the user is working, whichever display has the main menu bar.
fn pointer_display() -> Option<nsh_core::desktop::Display> {
    let displays = displays();
    let primary = displays.iter().find(|d| d.primary).or(displays.first())?.clone();
    // AppKit counts up from the primary display's bottom left; NSH's displays count down from its top left.
    let (x, y) = platform::macos::pointer()?;
    let at = point(px(x as f32), primary.bounds.size.height - px(y as f32));
    let inside = |b: &Bounds<Points>| {
        at.x >= b.origin.x && at.x < b.origin.x + b.size.width && at.y >= b.origin.y && at.y < b.origin.y + b.size.height
    };
    displays.iter().find(|d| inside(&d.bounds)).cloned().or(Some(primary))
}

/// The panel's top left corner: under the menu bar icon of the display the pointer is on, and kept inside that display.
/// NSH says where the icon is only once it was clicked, and then for the display it was clicked on; every display's
/// menu bar has it at the same distance from its right end, so that is where the panel goes on another display. Before
/// any click (a shortcut opened the panel first): the top right of that display, where the menu bar's icons are.
fn panel_origin(icon: Option<Bounds<Points>>) -> Point<Points> {
    let displays = displays();
    let inside = |b: &Bounds<Points>, p: Point<Points>| {
        p.x >= b.origin.x && p.x < b.origin.x + b.size.width && p.y >= b.origin.y && p.y < b.origin.y + b.size.height
    };
    let width = px(PANEL_WIDTH);
    let (edge, gap) = (px(PANEL_EDGE), px(PANEL_GAP));
    let Some(target) = pointer_display().or_else(|| displays.iter().find(|d| d.primary).or(displays.first()).cloned()) else {
        return point(px(0.0), px(0.0));
    };
    let area = target.visible_bounds;
    let clamp = |x: Points| x.max(area.origin.x + edge).min(area.origin.x + area.size.width - width - edge);
    match icon {
        Some(icon) => {
            let home = displays.iter().find(|d| inside(&d.bounds, icon.origin)).cloned().unwrap_or_else(|| target.clone());
            // The icon's place in its own display, carried over to the pointer's.
            let from_right = home.bounds.origin.x + home.bounds.size.width - icon.origin.x;
            let below = icon.origin.y + icon.size.height - home.bounds.origin.y;
            let x = target.bounds.origin.x + target.bounds.size.width - from_right + (icon.size.width - width) / 2.0;
            point(clamp(x), (target.bounds.origin.y + below).max(area.origin.y) + gap)
        }
        None => point(area.origin.x + area.size.width - width - edge, area.origin.y + gap),
    }
}

/// A notice on the desktop: results of capturing a QR code from the
/// shortcut or the menu bar, shown without activating Safay or taking input. A newer notice replaces the one on screen.
/// Only already-localized result text is shown, never secrets.
pub fn notice(tone: Tone, text: String) {
    let Some(d) = desktop() else { return };
    d.owner.get().run(|| {
        let turn = d.notices.get_untracked() + 1;
        d.notices.set(turn);
        if let Some(old) = TOAST.with(|t| t.borrow_mut().take()) {
            old.close();
        }
        // An overlay: transparent, click-through, never focused, above the Dock, on every space. It fades in and, before
        // it closes, out (0.25 s), at once with reduced motion.
        let mut attributes = WindowAttributes::default();
        attributes.shadow = Some(true);
        let message = (tone, text);
        let shown = signal(reduce_motion());
        set_timeout(Duration::from_millis(16), move || shown.set(true));
        set_timeout(TOAST_SHOWN.saturating_sub(TOAST_FADE), move || shown.set(false));
        let opened = open_window(
            window()
                .id(format!("notice-{turn}"))
                .kind(WindowKind::Overlay)
                .default_size(size(px(TOAST_SIZE.0), px(TOAST_SIZE.1)))
                .default_position(WindowPosition::At(notice_origin()))
                .attributes(attributes)
                .content(move || {
                    let (tone, text) = message.clone();
                    let text: SharedString = text.into();
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .opacity(move || if shown.get() { 1.0_f32 } else { 0.0 })
                        .transition_opacity()
                        .duration(TOAST_FADE.as_millis() as f32)
                        .child(crate::components::desktop_card(Some(tone), move || text.clone(), || None).max_w(px(TOAST_SIZE.0)))
                }),
        );
        TOAST.with(|t| *t.borrow_mut() = opened);
        set_timeout(TOAST_SHOWN, move || {
            if d.notices.get_untracked() == turn
                && let Some(shown) = TOAST.with(|t| t.borrow_mut().take())
            {
                shown.close();
            }
        });
    });
}

/// Centered near the top of the visible area of the display under the pointer (the primary one when unknown).
fn notice_origin() -> Point<Points> {
    let displays = displays();
    let primary = displays.iter().find(|d| d.primary).or(displays.first());
    let pointer = primary.and_then(|p| {
        // AppKit's screen coordinates start at the primary display's bottom left; NSH's at its top left.
        platform::macos::pointer().map(|(x, y)| point(px(x as f32), p.bounds.size.height - px(y as f32)))
    });
    let under = pointer.and_then(|at| {
        displays.iter().find(|d| {
            let b = d.bounds;
            at.x >= b.origin.x && at.x < b.origin.x + b.size.width && at.y >= b.origin.y && at.y < b.origin.y + b.size.height
        })
    });
    match under.or(primary) {
        Some(display) => {
            let area = display.visible_bounds;
            point(area.origin.x + (area.size.width - px(TOAST_SIZE.0)) / 2.0, area.origin.y + px(NOTICE_TOP))
        }
        None => point(px(0.0), px(NOTICE_TOP)),
    }
}
