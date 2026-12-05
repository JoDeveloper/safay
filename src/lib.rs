//! Safay's NSH UI. The production launcher installs the only real vault controller.
use nsh_core::prelude::*;
use safay_app::controller::Controller;
use std::sync::{Arc, OnceLock};
mod alert;
mod chrome;
mod components;
#[cfg(debug_assertions)]
mod demo;
#[cfg(target_os = "macos")]
mod desktop;
// The tray icon and its quick panel; the same functions for the parts Linux has.
#[cfg(target_os = "linux")]
#[path = "desktop_linux.rs"]
mod desktop;
// The tray icon and its quick panel on Windows.
#[cfg(target_os = "windows")]
#[path = "desktop_windows.rs"]
mod desktop;
mod i18n;
mod icons;
#[cfg(any(debug_assertions, target_os = "android", target_os = "ios"))]
mod initials;
#[cfg(target_os = "macos")]
mod launcher;
// The phone and tablet interface; debug builds of the desktop can show it too (`SAFAY_MOBILE`).
#[cfg(any(debug_assertions, target_os = "android", target_os = "ios"))]
mod mobile;
mod pages;
pub mod platform;
mod reorder;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod scan;
mod shell;
mod store;
use store::{Store, Surface};

/// The native components of the phone interface on Android and iOS: the camera's preview
/// (`platform::camera::PREVIEW`), and on iOS the outline an account lifts in (`platform::lift_outline`).
#[nsh_core::prelude::native_components(android)]
fn components(components: &nsh::Components) {
    platform::camera::register(components);
}
#[nsh_core::prelude::native_components(ios)]
fn components_ios(components: &nsh_platform_ios::Components) {
    platform::camera::register(components);
    platform::lift_outline::register(components);
}
/// The development build number, from nsh.json.
pub const BUILD: &str = "16";
static CONTROLLER: OnceLock<(Arc<Controller>, bool)> = OnceLock::new();
/// Debug builds: the demo vault with `total` accounts (at least its eight samples), for `--preview` with
/// `SAFAY_PREVIEW_DEMO=<total>`.
#[cfg(debug_assertions)]
pub fn demo_controller(total: usize) -> Arc<Controller> {
    demo::controller_with(false, total)
}
/// Running under the app's own launcher, not an NSH test or preview runner.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios", target_os = "android")), allow(dead_code))]
pub(crate) fn hosted() -> bool {
    // A phone has no launcher of Safay's: NSH's runner is the app.
    cfg!(any(target_os = "android", target_os = "ios")) || CONTROLLER.get().is_some()
}
pub fn install_controller(controller: Arc<Controller>, preview: bool) -> Result<(), (Arc<Controller>, bool)> {
    CONTROLLER.set((controller, preview))
}
#[native_module("safay/native")]
fn native(r: &mut Registry) {
    r.assets(assets!());
    // iOS: the delegate's remote notifications reach observers added before the app runs, as this entry does.
    #[cfg(target_os = "ios")]
    platform::ios::observe_remote_notifications();
    r.register::<App>();
    #[cfg(debug_assertions)]
    {
        r.register::<FixtureApp>();
        r.register::<demo::DemoApp>();
        r.register::<demo::DemoLockedApp>();
        r.register::<demo::DemoMobileApp>();
        r.register::<FixtureMobileApp>();
        r.register::<demo::DemoMobileLockedApp>();
        r.register::<demo::DemoPanelApp>();
        r.register::<demo::DemoSettingsApp>();
    }
}
/// The default CLI runner is a safe UI harness. Only our launcher can install disk services.
#[component]
pub fn App() -> impl IntoElement {
    if let Some((controller, preview)) = CONTROLLER.get() {
        #[cfg(target_os = "macos")]
        {
            platform::macos::configure(controller.clone());
            desktop::install(controller.clone(), *preview);
        }
        #[cfg(target_os = "linux")]
        {
            platform::linux::track_input(controller.clone());
            if !*preview {
                platform::linux::configure(controller.clone());
            }
            desktop::install(controller.clone(), *preview);
        }
        #[cfg(target_os = "windows")]
        desktop::install(controller.clone(), *preview);
        // Debug builds: `SAFAY_MOBILE=1` shows the phone interface in the desktop's window; `SAFAY_MOBILE=<w>x<h>` at
        // that size (a tablet's: `1180x820`).
        #[cfg(debug_assertions)]
        if let Ok(mobile) = std::env::var("SAFAY_MOBILE") {
            let (controller, preview) = (controller.clone(), *preview);
            let (width, height) =
                mobile.split_once('x').and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))).unwrap_or((412.0, 892.0));
            return nsh_core::element::desktop::window()
                .id("main")
                .title("Safay")
                .default_size(size(px(width), px(height)))
                .content(move || mobile::root(controller.clone(), preview))
                .into_element();
        }
        shell::main_window(controller.clone(), *preview).into_element()
    } else {
        unhosted()
    }
}
/// Phones and tablets have no launcher of Safay's own: NSH's runner starts the root, and the vault opens in the directory
/// the system gives the app.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn unhosted() -> AnyElement {
    static MOBILE: OnceLock<Option<Arc<Controller>>> = OnceLock::new();
    let controller = MOBILE.get_or_init(|| {
        let directory = nsh_core::element::data_dir()?;
        #[cfg(target_os = "android")]
        let directory = platform::android::storage_directory(&directory)?;
        let repo = safay_app::storage::DiskRepository::open(directory.clone()).ok()?;
        let controller = Controller::new(Box::new(repo), Arc::new(safay_app::session::SystemClock::default())).ok()?;
        #[cfg(target_os = "android")]
        platform::android::start(controller.clone(), directory);
        #[cfg(target_os = "ios")]
        platform::ios::start(controller.clone());
        platform::install_network(false);
        Some(controller)
    });
    match controller {
        Some(controller) => mobile::root(controller.clone(), false).into_element(),
        None => view().flex_1().items_center().justify_center().child(text("Safay can’t open its storage.")).into_element(),
    }
}
/// The default CLI runner on a desktop: a harness that opens no vault.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn unhosted() -> AnyElement {
    // A window of its own: a root's plain view shows in no window on a desktop.
    nsh_core::element::desktop::window()
        .id("main")
        .title("Safay")
        .content(|| {
            view()
                .flex_1()
                .items_center()
                .justify_center()
                .p_8()
                .gap_4()
                .child(text("Safay").text_size(px(28.0)))
                .child(text("NSH UI harness. Launch the local vault with cargo run."))
        })
        .into_element()
}
/// Synthetic, in-memory UI test root. Never registers in a release build.
#[cfg(debug_assertions)]
#[component]
pub fn FixtureApp() -> impl IntoElement {
    let controller =
        Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).expect("memory fixture");
    // Mounted from TSX (`previews/Fresh.tsx`), which has its window already.
    shell::main_content(controller, true)
}

/// [`FixtureApp`]'s fresh vault in the phone and tablet interface: its onboarding.
#[cfg(debug_assertions)]
#[component]
pub fn FixtureMobileApp() -> impl IntoElement {
    let controller =
        Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).expect("memory fixture");
    mobile::root(controller, true)
}

/// [`FixtureApp`] for a root started from Rust (the headless tests): such a root declares its window itself.
#[cfg(debug_assertions)]
#[component]
pub fn FixtureWindow() -> impl IntoElement {
    let controller =
        Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).expect("memory fixture");
    shell::main_window(controller, true)
}

pub(crate) struct FixtureClock;
impl safay_app::session::Clock for FixtureClock {
    fn wall(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1234567897)
    }
    fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

fn surface_root(s: Store, content: impl IntoElement) -> impl IntoElement {
    // The macOS Settings window shows the system's sidebar material behind it (`desktop::open_settings`): its pages paint
    // their own backgrounds, the sidebar none.
    let see_through = s.surface == Surface::Settings && chrome::look() == chrome::Look::Mac;
    view()
        .flex_1()
        .font_family("system-ui")
        .font_weight(FontWeight::NORMAL)
        .text_size(px(13.0))
        .bg(move || if see_through { nsh_base::theme().background.opacity(0.0) } else { nsh_base::theme().background })
        .text_color(move || nsh_base::theme().foreground)
        .on_press(move |_: &()| s.controller.get().activity())
        .child(content)
}

/// The quick panel's content over `controller`, with a store of its own: the demo's and the tests' (the panel window
/// has its own, `panel_window`).
#[cfg(any(test, debug_assertions))]
fn quick_shell(controller: Arc<Controller>, fixture: bool) -> impl IntoElement {
    let s = Store::new(controller, fixture, Surface::Panel);
    effect(move || untracked(|| s.start()));
    surface_root(s, pages::quick::page(s))
}

/// The menu bar panel's window content (`desktop::toggle_panel`), made each time the panel opens: the search and the
/// highlight start empty and the keyboard goes to the search field. The window follows this view's height, in the
/// same frame as the content changes (the account list is virtualized); the lock screen is 430 pt.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(crate) fn panel_window(controller: Arc<Controller>, preview: bool) -> impl IntoElement {
    let s = Store::new(controller, preview, Surface::Panel);
    effect(move || untracked(|| s.start()));
    // The panel does not activate Safay, so it takes the keyboard only when asked. NSH drops a focus request made
    // before the window is mounted: ask once it reports its state.
    let window = nsh_core::element::desktop::current_window();
    // Linux closes the panel on its own blur, which its menus leave alone (`desktop::panel_blurred`); the handler goes
    // with this content.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    window.on_focus_change(|focused| {
        if !focused {
            desktop::panel_blurred();
        }
    });
    #[cfg(target_os = "windows")]
    desktop::panel_opened(window.clone());
    let asked = std::cell::Cell::new(false);
    effect(move || {
        if window.state().is_some() && !asked.replace(true) {
            untracked(|| window.focus());
        }
    });
    s.focus_search();
    let height = move || {
        let p = s.projection.get();
        let height = if !s.ready.get() || (p.exists && !p.unlocked) {
            430.0
        } else if !p.exists {
            300.0
        } else if p.rows.is_empty() {
            38.0 + 18.0 + 1.0 + 250.0 + 1.0 + 42.0
        } else {
            38.0 + 18.0 + 1.0 + p.rows.len().clamp(5, 9) as f32 * pages::quick::ROW + 1.0 + 42.0
        };
        // Linux: at least the lock screen's height, so unlocking or a short list never shrinks the panel the compositor
        // placed; the list scrolls past nine rows on both.
        let least = if cfg!(target_os = "linux") { 430.0 } else { 320.0 };
        px(height.clamp(least, 500.0))
    };
    // The window is transparent: the panel's shape is this view's. It fades in like an AppKit panel window
    // (AppKit's 0.25 s alpha animation), at once with reduced motion.
    let shown = signal(reduce_motion());
    set_timeout(std::time::Duration::from_millis(16), move || shown.set(true));
    #[cfg(not(target_os = "windows"))]
    let radius = desktop::PANEL_RADIUS;
    #[cfg(target_os = "windows")]
    let radius = desktop::panel_radius();
    let panel = view()
        .opacity(move || if shown.get() { 1.0_f32 } else { 0.0 })
        .transition_opacity()
        .duration(250.0)
        .ease_out()
        .w(px(desktop::PANEL_WIDTH))
        .h(height)
        .rounded(px(radius))
        .overflow_hidden();
    // Windows draws no edge around a popup: a hairline keeps the panel apart from what is behind it.
    #[cfg(target_os = "windows")]
    let panel = panel.border_1().border_color(move || crate::components::tok("separator"));
    panel.child(surface_root(s, pages::quick::page(s)))
}

/// The macOS Settings window's content (`desktop::open_settings`), with a store of its own.
#[cfg(target_os = "macos")]
pub(crate) fn settings_window(controller: Arc<Controller>, preview: bool) -> impl IntoElement {
    let s = Store::new(controller, preview, Surface::Settings);
    effect(move || untracked(|| s.start()));
    surface_root(s, view().flex_1().child(pages::settings::page(s)).child(pages::sheets::auth_dialog(s)))
}

/// The update window's content (`desktop::open_update`), with a store of its own.
// Phones and tablets update through their stores and have no update window.
#[cfg_attr(any(target_os = "windows", target_os = "android", target_os = "ios"), allow(dead_code))]
pub(crate) fn update_window(controller: Arc<Controller>, preview: bool, version: String, notes: Option<String>) -> impl IntoElement {
    let s = Store::new(controller, preview, Surface::Update);
    effect(move || untracked(|| s.start()));
    surface_root(s, pages::update::page(s, version, notes))
}

#[cfg(test)]
mod surface_tests {
    use super::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, MemoryStorage};
    use std::time::{Duration, SystemTime};
    static TWIN: OnceLock<Arc<Controller>> = OnceLock::new();
    fn controller() -> Arc<Controller> {
        TWIN.get_or_init(|| Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).unwrap())
            .clone()
    }
    #[component]
    fn TwinMain() -> impl IntoElement {
        shell::main_window(controller(), true)
    }
    #[component]
    fn TwinPanel() -> impl IntoElement {
        quick_shell(controller(), true)
    }
    fn open(root: nsh_engine::Root, width: f32, height: f32) -> Headless {
        let mut config = EngineConfig::new(root);
        config.viewport = nsh_core::Size::new(px(width), px(height));
        config.storage = Some(MemoryStorage::new(std::iter::empty::<(String, String)>()));
        config.clipboard = Some(Arc::new(nsh_core::clipboard::MemoryClipboard::default()));
        config.clock = nsh_core::time::Clock::manual(SystemTime::UNIX_EPOCH);
        config.network = None;
        config.data_dir = None;
        config.cache = nsh_engine::CacheOptions::off();
        Headless::start(config).unwrap()
    }
    static SYNC: OnceLock<Arc<Controller>> = OnceLock::new();
    fn sync_controller() -> Arc<Controller> {
        SYNC.get_or_init(|| Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).unwrap())
            .clone()
    }
    #[component]
    fn SyncMain() -> impl IntoElement {
        shell::main_window(sync_controller(), true)
    }
    #[test]
    fn linking_a_folder_backs_up_at_once_and_shows_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut main = open(nsh_engine::Root::of::<SyncMain>(), 980.0, 680.0);
        main.wait_for("Start fresh").unwrap();
        main.press("role:button[Start fresh]").unwrap();
        main.type_text("id:new-password", "P8!nQ2@vT7#sL4$m").unwrap();
        main.type_text("id:confirm-password", "P8!nQ2@vT7#sL4$m").unwrap();
        main.press("role:button[Create Vault]").unwrap();
        main.wait_for_within("No 2FA accounts yet", Duration::from_secs(20)).unwrap();
        main.press("role:button[Backup & Sync]").unwrap();
        main.wait_for("Backup is off").unwrap();
        // The folder picker is native; link exactly as its result does, then the main window syncs by itself.
        let c = sync_controller();
        safay_app::sync::link(&c, c.epoch(), safay_app::sync::Location::Folder { path: dir.path().join("Safay") }).unwrap();
        c.touch();
        main.wait_for_within("Uploaded", Duration::from_secs(10)).unwrap();
        assert!(dir.path().join("Safay/vault.safayvault").is_file());
        main.wait_for("Safay").unwrap();
    }
    static CONFLICT: OnceLock<Arc<Controller>> = OnceLock::new();
    fn conflict_controller() -> Arc<Controller> {
        struct Stepping(std::sync::atomic::AtomicU64);
        impl safay_app::session::Clock for Stepping {
            fn wall(&self) -> SystemTime {
                SystemTime::UNIX_EPOCH + Duration::from_secs(1_730_000_000 + self.0.fetch_add(5, std::sync::atomic::Ordering::SeqCst))
            }
            fn elapsed(&self) -> Duration {
                Duration::from_secs(self.0.load(std::sync::atomic::Ordering::SeqCst))
            }
        }
        CONFLICT
            .get_or_init(|| {
                Controller::new(
                    Box::new(safay_app::storage::MemoryRepository::default()),
                    Arc::new(Stepping(std::sync::atomic::AtomicU64::new(0))),
                )
                .expect("memory fixture")
            })
            .clone()
    }
    #[component]
    fn ConflictMain() -> impl IntoElement {
        shell::main_window(conflict_controller(), true)
    }
    #[test]
    fn conflict_sheet_loads_immediately_and_explains_identical_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Safay");
        let password = "P8!nQ2@vT7#sL4$m";
        // Seed a remote backup from another device with two accounts [Alpha, Beta].
        struct PeerClock(std::sync::atomic::AtomicU64);
        impl safay_app::session::Clock for PeerClock {
            fn wall(&self) -> SystemTime {
                SystemTime::UNIX_EPOCH + Duration::from_secs(1_730_000_000 + self.0.load(std::sync::atomic::Ordering::SeqCst))
            }
            fn elapsed(&self) -> Duration {
                Duration::from_secs(self.0.load(std::sync::atomic::Ordering::SeqCst))
            }
        }
        let peer_time = Arc::new(PeerClock(std::sync::atomic::AtomicU64::new(0)));
        let peer = Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), peer_time.clone()).unwrap();
        peer.run(0, |s| s.create(password, false)).unwrap();
        for (issuer, secret) in [("Alpha", "JBSWY3DPEHPK3PXP"), ("Beta", "GEZDGNBVGY3TQOJQ")] {
            peer_time.0.fetch_add(3, std::sync::atomic::Ordering::SeqCst);
            peer.run(peer.epoch(), |s| {
                let mut d = safay_app::session::Draft::default();
                d.issuer = issuer.into();
                d.username = "fixture".into();
                d.secret = secret.into();
                s.save_account(&d)
            })
            .unwrap();
        }
        let loc = safay_app::sync::Location::Folder { path: folder.clone() };
        safay_app::sync::link(&peer, peer.epoch(), loc.clone()).unwrap();
        safay_app::sync::run(&peer, peer.epoch(), "Peer", safay_app::sync::Source::Auto).unwrap();

        // Restore into this window's controller, then reorder on both sides to produce an order-only conflict.
        let c = conflict_controller();
        safay_app::sync::restore_first_run(&c, c.epoch(), loc, password).unwrap();
        peer_time.0.fetch_add(10, std::sync::atomic::Ordering::SeqCst);
        peer.run(peer.epoch(), |s| {
            let mut ids: Vec<_> = s.projection("", None)?.rows.into_iter().map(|r| r.id).collect();
            ids.reverse();
            s.reorder(None, &ids)
        })
        .unwrap();
        safay_app::sync::run(&peer, peer.epoch(), "Peer", safay_app::sync::Source::Auto).unwrap();
        // Bump the backup file's mtime past the 0.5s tolerance so the folder backend sees the peer's write as newer.
        let vault_path = folder.join(safay_app::core::backup::VAULT_FILE_NAME);
        let file = std::fs::File::options().write(true).open(&vault_path).unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        c.run(c.epoch(), |s| {
            let mut ids: Vec<_> = s.projection("", None)?.rows.into_iter().map(|r| r.id).collect();
            ids.reverse();
            s.reorder(None, &ids)
        })
        .unwrap();
        assert_eq!(safay_app::sync::run(&c, c.epoch(), "Local", safay_app::sync::Source::Manual), Ok(safay_app::sync::Status::Conflict));

        let mut main = open(nsh_engine::Root::of::<ConflictMain>(), 980.0, 680.0);
        main.wait_for_within("Alpha", Duration::from_secs(10)).unwrap();
        // Opening Backup & Sync from the sidebar while in Conflict loads the review right away.
        main.press("role:button[Backup & Sync]").unwrap();
        main.wait_for_within(
            "Both copies have the same accounts and categories. Merging them changes nothing you see.",
            Duration::from_secs(10),
        )
        .unwrap();
        main.wait_for("Keep accounts from both sides.").unwrap();
        let texts = main.screen().texts();
        assert!(!texts.contains(&"Comparing…"), "conflict sheet stayed stuck on Comparing");
        assert!(
            !texts.contains(&"Keep accounts from both sides. For accounts changed on both, use the version you picked above."),
            "Merge Both should omit per-account wording when no account changed on both sides"
        );
        assert!(main.screen().enabled("role:button[Apply]").unwrap_or(false), "Apply should be enabled once compared");
    }
    #[cfg(target_os = "macos")]
    static WINDOWS: OnceLock<Arc<Controller>> = OnceLock::new();
    /// The main window with the desktop integration the app's own launcher installs.
    #[cfg(target_os = "macos")]
    #[component]
    fn DesktopMain() -> impl IntoElement {
        let controller = WINDOWS
            .get_or_init(|| Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), Arc::new(FixtureClock)).unwrap())
            .clone();
        desktop::install(controller.clone(), true);
        shell::main_window(controller, true)
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn settings_open_in_a_window_of_their_own_and_close() {
        let mut config = EngineConfig::new(nsh_engine::Root::of::<DesktopMain>());
        config.viewport = nsh_core::Size::new(px(980.0), px(680.0));
        config.storage = Some(MemoryStorage::new(std::iter::empty::<(String, String)>()));
        config.clipboard = Some(Arc::new(nsh_core::clipboard::MemoryClipboard::default()));
        config.clock = nsh_core::time::Clock::manual(SystemTime::UNIX_EPOCH);
        config.network = None;
        config.data_dir = None;
        config.cache = nsh_engine::CacheOptions::off();
        config.environment.os = nsh_core::platform::Os::MacOs;
        config.environment.idiom = nsh_core::platform::Idiom::Desktop;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Start fresh").unwrap();
        assert!(app.window_state("settings").unwrap().is_none());
        app.press_key("mod+,").unwrap();
        app.wait_for("Appearance").unwrap();
        let state = app.window_state("settings").unwrap().expect("the Settings window");
        assert_eq!((state.content_bounds.size.width, state.content_bounds.size.height), (px(760.0), px(520.0)));
        // Asking again brings the open window forward instead of opening a second one.
        app.press_key("mod+,").unwrap();
        assert!(app.window_state("settings").unwrap().is_some());
        app.press_window_close("settings").unwrap();
        assert!(app.window_state("settings").unwrap().is_none());
        assert!(!app.screen().texts().contains(&"Appearance"));
    }
    #[test]
    fn two_engines_share_one_vault_and_lock_clears_both() {
        let mut main = open(nsh_engine::Root::of::<TwinMain>(), 980.0, 680.0);
        main.wait_for("Start fresh").unwrap();
        main.press("role:button[Start fresh]").unwrap();
        main.type_text("id:new-password", "P8!nQ2@vT7#sL4$m").unwrap();
        main.type_text("id:confirm-password", "P8!nQ2@vT7#sL4$m").unwrap();
        main.press("role:button[Create Vault]").unwrap();
        main.wait_for_within("No 2FA accounts yet", Duration::from_secs(20)).unwrap();
        main.press("role:button[Add]").unwrap();
        main.press("role:button[Paste Links]").unwrap();
        main.type_text("id:import-text", "otpauth://totp/Shared:fixture?secret=JBSWY3DPEHPK3PXP&issuer=Shared").unwrap();
        main.press("role:button[Save Account]").unwrap();
        main.wait_for("Shared").unwrap();
        let mut panel = open(nsh_engine::Root::of::<TwinPanel>(), 310.0, 430.0);
        panel.wait_for("Shared").unwrap();
        panel.press("role:button[Copy code for Shared]").unwrap();
        panel.wait_for("Copied").unwrap();
        main.press("role:button[Lock]").unwrap();
        main.wait_for("Safay is locked").unwrap();
        panel.wait_for("Safay is locked").unwrap();
        assert!(!main.screen().texts().contains(&"Shared"));
        assert!(!panel.screen().texts().contains(&"Shared"));
        panel.type_text("id:password", "P8!nQ2@vT7#sL4$m").unwrap();
        panel.submit("id:password").unwrap();
        panel.wait_for_within("Shared", Duration::from_secs(20)).unwrap();
        main.wait_for_within("Shared", Duration::from_secs(5)).unwrap();
        // Closing the panel keeps the session: the panel stays alive between openings.
        drop(panel);
        main.run_for(Duration::from_millis(200)).unwrap();
        assert!(main.screen().texts().contains(&"Shared"));
    }
}
