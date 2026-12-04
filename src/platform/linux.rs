//! Linux system services NSH does not offer: locking on logind's and the desktop's screen-lock notifications, on a
//! switch to another user and on Hyprland's session lock (unsupported sessions fail closed on focus loss), input to the
//! app's windows as activity for the auto-lock timer, whether the desktop has a tray, handing a second launch to the
//! running Safay, and the windows' color-scheme class for their menus.
use nsh_platform_linux::gtk4::{self as gtk, gio, glib, prelude::*};
use safay_app::controller::Controller;
use std::{cell::RefCell, sync::Arc, time::Duration};
thread_local! {static SUBSCRIPTIONS:RefCell<Vec<gio::SignalSubscription>>=const{RefCell::new(Vec::new())};}
fn keep(subscription: gio::SignalSubscription) {
    SUBSCRIPTIONS.with(|list| list.borrow_mut().push(subscription));
}
pub fn configure(controller: Arc<Controller>) {
    glib::MainContext::default().invoke(move || {
        glib::MainContext::default().spawn_local(async move {
            let mut reliable = false;
            if let Ok(bus) = gio::bus_get_future(gio::BusType::System).await {
                reliable = bus
                    .call_future(
                        Some("org.freedesktop.DBus"),
                        "/org/freedesktop/DBus",
                        "org.freedesktop.DBus",
                        "GetNameOwner",
                        Some(&("org.freedesktop.login1",).to_variant()),
                        None,
                        gio::DBusCallFlags::NONE,
                        2000,
                    )
                    .await
                    .is_ok();
                // This session's object: "auto" is the caller's session, or the user's graphical one when Safay was
                // started outside a session (a systemd user unit). Unknown, every session's signals count (fail closed).
                let session = bus
                    .call_future(
                        Some("org.freedesktop.login1"),
                        "/org/freedesktop/login1",
                        "org.freedesktop.login1.Manager",
                        "GetSession",
                        Some(&("auto",).to_variant()),
                        Some(glib::VariantTy::new("(o)").expect("valid type")),
                        gio::DBusCallFlags::NONE,
                        2000,
                    )
                    .await
                    .ok()
                    .and_then(|reply| reply.child_value(0).str().map(str::to_owned));
                // "Active" counts only on this session's own object: with every session's signals, another one (an SSH
                // login, another user's) going inactive says nothing about this one.
                let own_session = session.is_some();
                for (interface, member, path) in [
                    ("org.freedesktop.login1.Session", "Lock", session.as_deref()),
                    ("org.freedesktop.login1.Manager", "PrepareForSleep", Some("/org/freedesktop/login1")),
                    ("org.freedesktop.DBus.Properties", "PropertiesChanged", session.as_deref()),
                ] {
                    let c = controller.clone();
                    keep(bus.subscribe_to_signal(
                        Some("org.freedesktop.login1"),
                        Some(interface),
                        Some(member),
                        path,
                        None,
                        gio::DBusSignalFlags::NONE,
                        move |signal| {
                            let lock = match signal.signal_name {
                                "Lock" => true,
                                "PrepareForSleep" => signal.parameters.get::<(bool,)>().is_some_and(|v| v.0),
                                "PropertiesChanged" => signal
                                    .parameters
                                    .get::<(String, std::collections::HashMap<String, glib::Variant>, Vec<String>)>()
                                    .is_some_and(|(_, values, _)| {
                                        let value = |name: &str| values.get(name).and_then(|value| value.get::<bool>());
                                        // Locked, or another session (a switch to another user) took the seat.
                                        value("LockedHint") == Some(true) || (own_session && value("Active") == Some(false))
                                    }),
                                _ => false,
                            };
                            if lock {
                                c.request_lock();
                            }
                        },
                    ));
                }
            }
            if let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await {
                for interface in ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"] {
                    let c = controller.clone();
                    keep(bus.subscribe_to_signal(
                        None,
                        Some(interface),
                        Some("ActiveChanged"),
                        None,
                        None,
                        gio::DBusSignalFlags::NONE,
                        move |signal| {
                            if signal.parameters.get::<(bool,)>().is_some_and(|v| v.0) {
                                c.request_lock();
                            }
                        },
                    ));
                }
            }
            // Hyprland's session lock (hyprlock, Quickshell's lock screen) tells neither logind nor a screensaver
            // service.
            let c = controller.clone();
            super::hyprland::watch_session_lock(move || c.request_lock());
            if !reliable {
                foreground_fallback(controller);
            }
            // No least window size on Linux: tiling compositors give a window the tile they choose and do not honor
            // one, so content laid out wider than the tile is cut off at its right edge. The layout narrows instead
            // (the sidebar folds away under 640 pt, dialogs fit the window).
        });
    });
}
fn foreground_fallback(controller: Arc<Controller>) {
    let mut active = true;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let current = gio::Application::default()
            .and_then(|app| app.downcast::<gtk::Application>().ok())
            .is_some_and(|app| app.windows().iter().any(|window| window.is_active()));
        if active && !current {
            controller.request_lock();
        }
        active = current;
        glib::ControlFlow::Continue
    });
}
/// Counts input delivered to the app's windows (keys, clicks, scrolling) as activity for the auto-lock timer, as
/// macOS's local event monitor does. Each window gets a capture-phase observer that passes every event on unchanged; it
/// sees no input outside the app.
pub fn track_input(controller: Arc<Controller>) {
    glib::MainContext::default().invoke(move || {
        let Some(app) = gio::Application::default().and_then(|app| app.downcast::<gtk::Application>().ok()) else {
            return;
        };
        let observe = move |window: &gtk::Window| {
            let controller = controller.clone();
            let events = gtk::EventControllerLegacy::new();
            events.set_propagation_phase(gtk::PropagationPhase::Capture);
            events.connect_event(move |_, event| {
                use gtk::gdk::EventType;
                if matches!(event.event_type(), EventType::KeyPress | EventType::ButtonPress | EventType::Scroll | EventType::TouchBegin) {
                    controller.activity();
                }
                glib::Propagation::Proceed
            });
            window.add_controller(events);
        };
        for window in app.windows() {
            observe(&window);
        }
        app.connect_window_added(move |_, window| observe(window));
    });
}

/// Keeps the alert about to show above the window's dialogs. NSH shows an `AlertDialog` as an overlay (`nsh-overlay`) in
/// the window's root view, and each batch raises the root's dialogs (`nsh_base::dialog`, Safay's sheets) back over it;
/// only the surface's own root lifts its overlays again after that, so an alert asked for from a sheet in the main window
/// showed under the sheet, unseen and out of reach. Each new overlay gets a frame callback that puts it back after any
/// view raised over it, before the frame is drawn; it goes with the overlay. Call it as the alert is asked for: the
/// overlay appears once NSH applies the request, which is looked for during a second. Recheck on each NSH upgrade
/// (`nsh-platform-linux`'s `system::end_batch`).
pub fn keep_alert_on_top() {
    glib::MainContext::default().invoke(|| {
        let mut tries = 0;
        glib::timeout_add_local(Duration::from_millis(30), move || {
            tries += 1;
            if raise_new_overlays() || tries >= 40 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    });
}
/// Gives each overlay without one the frame callback of [`keep_alert_on_top`]; whether there was one.
fn raise_new_overlays() -> bool {
    const KEPT: &str = "safay-kept-on-top";
    let Some(app) = gio::Application::default().and_then(|app| app.downcast::<gtk::Application>().ok()) else {
        return false;
    };
    let mut found = false;
    let mut pending: Vec<gtk::Widget> = app.windows().into_iter().map(|w| w.upcast()).collect();
    while let Some(widget) = pending.pop() {
        if widget.has_css_class("nsh-overlay") {
            if !widget.has_css_class(KEPT) {
                widget.add_css_class(KEPT);
                widget.add_tick_callback(|overlay, _| {
                    if let Some(parent) = overlay.parent() {
                        let mut next = overlay.next_sibling();
                        while let Some(sibling) = next {
                            if !sibling.has_css_class("nsh-overlay") {
                                overlay.insert_before(&parent, None::<&gtk::Widget>);
                                break;
                            }
                            next = sibling.next_sibling();
                        }
                    }
                    glib::ControlFlow::Continue
                });
                found = true;
            }
            continue;
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            pending.push(c);
        }
    }
    found
}

/// Whether a name on the session bus has an owner (a running service or app).
fn bus_name_owned(name: &str) -> bool {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return false };
    bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(name,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        500,
        None::<&gio::Cancellable>,
    )
    .ok()
    .and_then(|reply| reply.get::<(bool,)>())
    .is_some_and(|(owned,)| owned)
}

/// Whether the desktop shows tray icons now (a StatusNotifierWatcher runs: Plasma, Waybar, Quickshell, GNOME's
/// AppIndicator extension). Without one, a window hidden in the tray could not be brought back.
pub fn has_tray() -> bool {
    bus_name_owned("org.kde.StatusNotifierWatcher")
}

/// Hands this launch to the Safay already running, as a second launch of a single-instance app does (GApplication's
/// `command-line`, keyed on the app's id): the running one reports it to the app (`desktop::install`). Whether one was
/// running and took it. Only a name another process already owns is joined, so this never takes it from a Safay that
/// is still starting.
pub fn hand_to_running() -> bool {
    if !bus_name_owned(super::APP_ID) {
        return false;
    }
    let app = gio::Application::new(Some(super::APP_ID), gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    if app.register(None::<&gio::Cancellable>).is_err() || !app.is_remote() {
        return false;
    }
    let args: Vec<String> = std::env::args().collect();
    app.run_with_args(&args);
    true
}

/// Gives every window of the app its color scheme's class (`nsh-dark`, `nsh-light`), as each opens and as the scheme
/// changes: NSH styles menus by it, and gives it to a window of the app's own only when the app's environment changes,
/// so a window opened without one (the tray panel) would show light menus in a dark app. The scheme is GTK's
/// `gtk-application-prefer-dark-theme`, which NSH keeps as the app's. Installed once; recheck on each NSH upgrade.
pub fn follow_scheme() {
    glib::MainContext::default().invoke(|| {
        let (Some(app), Some(settings)) =
            (gio::Application::default().and_then(|app| app.downcast::<gtk::Application>().ok()), gtk::Settings::default())
        else {
            return;
        };
        fn apply(window: &gtk::Window, dark: bool) {
            window.remove_css_class(if dark { "nsh-light" } else { "nsh-dark" });
            window.add_css_class(if dark { "nsh-dark" } else { "nsh-light" });
        }
        app.connect_window_added(|_, window| {
            apply(window, gtk::Settings::default().is_some_and(|s| s.is_gtk_application_prefer_dark_theme()));
        });
        let weak = app.downgrade();
        settings.connect_gtk_application_prefer_dark_theme_notify(move |settings| {
            if let Some(app) = weak.upgrade() {
                for window in app.windows() {
                    apply(&window, settings.is_gtk_application_prefer_dark_theme());
                }
            }
        });
    });
}
