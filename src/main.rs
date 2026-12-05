//! Production launcher: an independent vault, no implicit access from NSH's generated runners.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(target_os = "linux")]
use nsh_platform_linux as native;
#[cfg(target_os = "macos")]
use nsh_platform_macos as native;
#[cfg(target_os = "windows")]
use nsh_platform_windows as native;
use safay_app::{controller::Controller, session::SystemClock, storage::DiskRepository};
use std::sync::Arc;

fn main() -> impl std::process::Termination {
    #[cfg(target_os = "windows")]
    safay::platform::windows::require_version();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let preview = cfg!(debug_assertions) && args == ["--preview"];
    // Development check of the signed bundle's CloudKit access: no vault is opened, only the account state and whether a
    // backup record exists are printed.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if args == ["--icloud-check"] {
        std::process::exit(safay::platform::icloud::check())
    }
    #[cfg(debug_assertions)]
    if args == ["--update-check"] {
        std::process::exit(safay::platform::updates::command_line_check())
    }
    // The system starts Safay with a link of a scheme it claims (a web sign-in's callback, `safay://`); the runner hands
    // it to the app, or this launch to the Safay already running.
    let link = matches!(args.as_slice(), [arg] if safay::platform::is_app_link(arg));
    if !args.is_empty() && !preview && !link {
        eprintln!("Unknown option.");
        std::process::exit(2)
    }
    let repo: Box<dyn safay_app::storage::Repository> = if preview {
        Box::new(safay_app::storage::MemoryRepository::default())
    } else {
        let Some(directory) = safay::platform::data_directory() else {
            eprintln!("Cannot locate the app's private data directory.");
            std::process::exit(1)
        };
        // After an update the new app starts while the old one is still quitting: wait briefly for its instance lock.
        // Windows names the old process, which is waited for first; that launch is no second launch to hand over.
        #[cfg(target_os = "windows")]
        let restarted = safay::platform::windows::wait_for_replaced();
        let mut attempts = 0;
        loop {
            match DiskRepository::open(directory.clone()) {
                Ok(repo) => break Box::new(repo),
                // Safay is running (the launcher, its autostart entry or a link started it again). It is told, and
                // brings its main window back (on Linux out of the tray too) and takes the link; this launch ends.
                #[cfg(target_os = "linux")]
                Err(_) if safay::platform::linux::hand_to_running() => std::process::exit(0),
                #[cfg(target_os = "windows")]
                Err(_) if !restarted && safay::platform::windows::hand_to_running() => std::process::exit(0),
                Err(_) if attempts < 50 => {
                    attempts += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(_) => {
                    eprintln!("Cannot open Safay storage, or another instance is already running.");
                    std::process::exit(1)
                }
            }
        }
    };
    // Debug builds: `--preview` with `SAFAY_PREVIEW_DEMO=<accounts>` opens the synthetic demo vault, unlocked, in memory.
    #[cfg(debug_assertions)]
    let demo = std::env::var("SAFAY_PREVIEW_DEMO").ok().filter(|_| preview).map(|n| safay::demo_controller(n.parse().unwrap_or(8)));
    #[cfg(not(debug_assertions))]
    let demo: Option<Arc<Controller>> = None;
    let controller = match demo.map(Ok).unwrap_or_else(|| Controller::new(repo, Arc::new(SystemClock::default()))) {
        Ok(c) => c,
        Err(_) => {
            eprintln!("Cannot read Safay storage safely.");
            std::process::exit(1)
        }
    };
    safay::platform::install_network(preview);
    // Linux, Windows: "Start in Tray" makes the main window start hidden, with only the tray icon, read before the window
    // is made so it never flashes (macOS hides it once the preferences load, `desktop::apply`).
    #[cfg(target_os = "linux")]
    let start_hidden = controller.run(controller.epoch(), |s| Ok(s.preferences())).is_ok_and(|p| p.background_launch && p.tray_icon)
        && safay::platform::linux::has_tray();
    #[cfg(target_os = "windows")]
    let start_hidden = controller.run(controller.epoch(), |s| Ok(s.preferences())).is_ok_and(|p| p.background_launch && p.tray_icon);
    // From an AppImage, the desktop entry starts the image: the runner would write it for the image's temporary mount.
    #[cfg(target_os = "linux")]
    if !preview {
        safay::platform::appimage::register(safay::platform::APP_ID, "Safay", &safay::platform::url_schemes());
    }
    // AppKit's traffic-light size, read here on the main thread for the title bar the engine thread sets up.
    #[cfg(target_os = "macos")]
    safay::platform::macos::traffic_light_height();
    #[cfg(target_os = "macos")]
    let _observers = safay::platform::macos::observe(controller.clone());
    #[cfg(target_os = "macos")]
    safay::platform::automation::install(controller.clone());
    #[cfg(target_os = "windows")]
    safay::platform::windows::observe(controller.clone());
    #[cfg(target_os = "windows")]
    let _input_guard = safay::platform::windows::track_input(controller.clone());
    if safay::install_controller(controller.clone(), preview).is_err() {
        std::process::exit(1)
    }
    native::set_ui_sets(vec![nsh_base::registry(), safay::__nsh_native_module()]);
    // The menu bar panel's Touch ID view, which takes a finger in place of the system's prompt.
    #[cfg(target_os = "macos")]
    native::set_components(safay::platform::biometric::in_place::register);
    // Each desktop's palette (its grays and badge colors); the accent is the same in all three.
    #[cfg(target_os = "macos")]
    let theme = include_str!("../theme.json");
    #[cfg(target_os = "windows")]
    let theme = include_str!("../theme-windows.json");
    #[cfg(target_os = "linux")]
    let theme = include_str!("../theme-linux.json");
    let theme = nsh_base::Theme::from_json(theme).expect("bundled theme");
    let code = native::run_app(
        native::AppSource::Rust({
            let root = native::Root::of::<safay::App>()
                .app_id(safay::platform::APP_ID)
                .url_schemes(safay::platform::url_schemes())
                .tokens(theme.into_tokens())
                .capabilities(safay::platform::capabilities());
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            let root = if start_hidden {
                let mut window = nsh_core::desktop::MainWindowOptions::default();
                window.default_visible = Some(false);
                root.main_window(window)
            } else {
                root
            };
            root
        }),
        native::AppOptions {
            title: "Safay".into(),
            app_id: safay::platform::APP_ID.into(),
            size: (980, 680),
            #[cfg(target_os = "macos")]
            keep_alive_on_close: true,
            // The runner registers the schemes with the system so their links start Safay: on Linux in the app's
            // desktop entry (named after its id), on Windows under the user's classes. The Linux desktop portal knows an
            // app outside a sandbox only by that entry: without it, it refuses the global shortcuts ("An app id is
            // required").
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            schemes: safay::platform::url_schemes(),
            // Launching Safay again (the launcher, the autostart entry) reaches the running one, which brings its main
            // window back even from the tray (`desktop::install`).
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            single_instance: true,
            login_item: true,
            cache: native::CacheOptions::off(),
            // The directory the vault opened in above: NSH keeps its own files there too.
            data_dir: safay::platform::data_directory(),
            asset_base: Some(native::AssetBase::Directory(safay::platform::assets_directory())),
            ..Default::default()
        },
    );
    // NSH's runner returns here on every way of quitting (⌘Q, the menus, the system's log out): AppKit's
    // `NSApplicationWillTerminateNotification` never fires, since NSH cancels the termination and leaves the process to
    // its caller. The vault locks, and a downloaded, verified update replaces the app for the next launch.
    controller.request_lock();
    safay::platform::updates::install_on_quit();
    code
}
