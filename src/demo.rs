//! Debug-only demo roots (`previews/Demo*.tsx`) for screenshots: made-up accounts, categories and frozen moment (Oct 26, 2026; 19 s left on 30-second codes). Memory only.
use crate::{FixtureClock, shell, store::Surface};
use nsh_core::prelude::*;
use safay_app::{
    controller::Controller,
    core::TotpAlgorithm,
    session::{Clock, Draft},
    storage::MemoryRepository,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const FROZEN: u64 = 1_792_999_991;
pub const PASSWORD: &str = "demo-password-2026";

/// Wall time can be set so accounts get fixed creation dates; elapsed time stays zero (no auto-lock).
struct DemoClock(AtomicU64);
impl Clock for DemoClock {
    fn wall(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

pub fn controller(locked: bool) -> Arc<Controller> {
    controller_with(locked, 8)
}
/// The demo vault with made-up accounts after the eight samples, up to `total`: for measuring large vaults.
pub fn controller_with(locked: bool, total: usize) -> Arc<Controller> {
    let clock = Arc::new(DemoClock(AtomicU64::new(FROZEN - 86_400 * 12)));
    let c = Controller::new(Box::new(MemoryRepository::default()), clock.clone()).expect("memory demo");
    c.run(c.epoch(), |s| {
        s.create(PASSWORD, true)?;
        let accounts: [(&str, &str, &str, TotpAlgorithm, u32, u32); 8] = [
            ("GitHub", "alex@example.com", "JBSWY3DPEHPK3PXP", TotpAlgorithm::Sha1, 6, 30),
            ("Google", "alex.chen@gmail.com", "GEZDGNBVGY3TQOJQ", TotpAlgorithm::Sha1, 6, 30),
            ("Apple", "alex@icloud.com", "MZXW6YTBOI", TotpAlgorithm::Sha1, 6, 30),
            ("Cloudflare", "ops@safay.app", "KRSXG5CTMVRXEZLU", TotpAlgorithm::Sha256, 6, 30),
            ("Amazon Web Services", "root", "NBSWY3DPO5XXE3DE", TotpAlgorithm::Sha1, 8, 30),
            ("Microsoft", "alex@outlook.com", "ORSXG5BAOJSWG33S", TotpAlgorithm::Sha1, 6, 30),
            ("Dropbox", "alex@example.com", "MFRGGZDFMZTWQ2LK", TotpAlgorithm::Sha1, 6, 30),
            ("Stripe", "billing@safay.app", "GAYTEMZUGU3DOOBZ", TotpAlgorithm::Sha1, 6, 60),
        ];
        for (i, (issuer, username, secret, algorithm, digits, period)) in accounts.iter().enumerate() {
            if i == 7 {
                clock.0.store(FROZEN, Ordering::SeqCst);
            }
            let mut d = Draft::default();
            d.issuer = (*issuer).into();
            d.username = (*username).into();
            d.secret = (*secret).into();
            d.algorithm = *algorithm;
            d.digits = *digits;
            d.period = *period;
            s.save_account(&d)?;
        }
        let rows = s.projection("", None)?.rows;
        let id = |name: &str| rows.iter().find(|r| r.issuer == name).map(|r| r.id).expect("sample");
        let order: Vec<_> = accounts.iter().map(|a| id(a.0)).collect();
        s.reorder(None, &order)?;
        for (name, members) in [
            ("Favorites", vec!["GitHub", "Google"]),
            ("Work", vec!["Cloudflare", "Amazon Web Services", "Stripe", "GitHub"]),
            ("Personal", vec!["Apple", "Microsoft", "Dropbox"]),
        ] {
            s.category(None, name)?;
            let cat = s.projection("", None)?.categories.last().map(|c| c.id).expect("category");
            for m in members {
                s.membership(cat, id(m), true)?;
            }
        }
        // More made-up accounts, each with its own synthetic secret, for measuring large vaults.
        const BASE32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        for n in accounts.len()..total {
            let mut seed = (n as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let secret: String = (0..32)
                .map(|_| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    BASE32[(seed >> 59) as usize] as char
                })
                .collect();
            let mut d = Draft::default();
            d.issuer = format!("Service {:03}", n + 1);
            d.username = format!("user{}@example.com", n + 1);
            d.secret = secret;
            s.save_account(&d)?;
        }
        // Captures for dark mode: `SAFAY_DEMO_APPEARANCE=dark`.
        if let Ok(mode) = std::env::var("SAFAY_DEMO_APPEARANCE") {
            let mut p = s.preferences();
            p.appearance = match mode.as_str() {
                "dark" => safay_app::preferences::Appearance::Dark,
                "light" => safay_app::preferences::Appearance::Light,
                _ => p.appearance,
            };
            s.set_preferences(p)?;
        }
        if locked {
            s.lock();
        }
        Ok(())
    })
    .expect("demo samples");
    // The demo vault some days on: `SAFAY_DEMO_LATER=<days>` (key reminders fall due).
    if let Some(days) = std::env::var("SAFAY_DEMO_LATER").ok().and_then(|d| d.parse::<u64>().ok()) {
        clock.0.store(FROZEN + days * 86_400, Ordering::SeqCst);
    }
    let _ = FixtureClock;
    c
}

/// The main window over the demo vault, unlocked.
#[component]
pub fn DemoApp() -> impl IntoElement {
    shell::main_content(controller(false), true)
}
/// The phone and tablet interface over the demo vault, unlocked (in iOS's look with the `ios-look` feature).
#[component]
pub fn DemoMobileApp() -> impl IntoElement {
    crate::mobile::root(controller(false), true)
}
/// The phone and tablet interface over the demo vault, locked.
#[component]
pub fn DemoMobileLockedApp() -> impl IntoElement {
    let c = controller(false);
    c.request_lock();
    crate::mobile::root(c, true)
}
/// The main window over the demo vault, locked.
#[component]
pub fn DemoLockedApp() -> impl IntoElement {
    let c = controller(false);
    c.request_lock();
    shell::main_content(c, true)
}
/// The menu bar panel's content over the demo vault.
#[component]
pub fn DemoPanelApp() -> impl IntoElement {
    crate::quick_shell(controller(false), true)
}
/// The macOS Settings window's content at its 760×520 size.
#[component]
pub fn DemoSettingsApp() -> impl IntoElement {
    let s = crate::store::Store::new(controller(false), true, Surface::Settings);
    effect(move || untracked(|| s.start()));
    // As the Settings window: content under a transparent title bar, over the sidebar material.
    effect(move || {
        crate::shell::hide_title_bar(None, None);
        let mut attributes = nsh_core::desktop::WindowAttributes::default();
        attributes.backdrop = Some(nsh_core::desktop::Backdrop::Sidebar);
        crate::shell::main_ref().set(attributes);
    });
    if let Ok(scene) = std::env::var("SAFAY_DEMO_SCENE") {
        use crate::store::SettingsPage as P;
        s.settings_page.set(match scene.as_str() {
            "settings-security" => P::Security,
            "settings-shortcuts" => P::Shortcuts,
            "settings-advanced" => P::Advanced,
            "settings-about" => P::About,
            _ => P::General,
        });
    }
    crate::surface_root(s, view().flex_1().child(crate::pages::settings::page(s)).child(crate::pages::sheets::auth_dialog(s)))
}

/// Opens one page for a capture: `SAFAY_DEMO_SCENE` = add-scan | add-key | add-text | export | import |
/// backup | backup-choose | backup-dropbox | backup-onedrive | backup-google-drive | backup-webdav | backup-nextcloud |
/// backup-synology | backup-synology-folders | backup-synology-backup |
/// detail | change-password | auth | list | category | category-empty | settings[-security|-shortcuts|-advanced|-about] |
/// alert. Debug demo builds only.
pub fn scene(s: crate::store::Store) {
    use crate::store::{AddTab, Sheet};
    let Ok(scene) = std::env::var("SAFAY_DEMO_SCENE") else { return };
    set_timeout(Duration::from_millis(900), move || {
        let first = |name: &str| s.projection.with(|p| p.rows.iter().find(|r| r.issuer == name).map(|r| r.id));
        match scene.as_str() {
            "add-scan" => s.open_sheet(Sheet::Add),
            "add-key" | "add-text" => {
                s.open_sheet(Sheet::Add);
                s.add_tab.set(if scene == "add-key" { AddTab::Key } else { AddTab::Text });
            }
            "export" => {
                s.open_sheet(Sheet::ExportImport);
                s.import_tab.set(false);
            }
            "import" => {
                s.open_sheet(Sheet::ExportImport);
                s.import_tab.set(true);
            }
            "backup" => s.open_sheet(Sheet::Backup),
            "backup-choose" => {
                s.open_sheet(Sheet::Backup);
                s.backup_page.set(crate::store::BackupPage::Choose);
            }
            "backup-dropbox" | "backup-onedrive" | "backup-google-drive" => {
                use safay_app::cloud::Provider;
                s.open_sheet(Sheet::Backup);
                s.open_cloud_setup(match scene.as_str() {
                    "backup-onedrive" => Provider::Onedrive,
                    "backup-google-drive" => Provider::GoogleDrive,
                    _ => Provider::Dropbox,
                });
            }
            "backup-webdav" | "backup-nextcloud" | "backup-synology" => {
                use safay_app::cloud::Provider;
                s.open_sheet(Sheet::Backup);
                s.open_cloud_setup(match scene.as_str() {
                    "backup-webdav" => Provider::Webdav,
                    "backup-synology" => Provider::Synology,
                    _ => Provider::Nextcloud,
                });
            }
            // Signed in to the NAS, picking the folder for the backup.
            // `-backup`: first-run restore, in a folder that holds only a backup.
            "backup-synology-folders" | "backup-synology-backup" => {
                let found = scene == "backup-synology-backup";
                if found {
                    s.choose_restore_cloud(safay_app::cloud::Provider::Synology);
                } else {
                    s.open_sheet(Sheet::Backup);
                    s.open_cloud_setup(safay_app::cloud::Provider::Synology);
                }
                s.folder_browser.set(crate::store::FolderBrowser {
                    open: true,
                    shares: true,
                    path: if found { vec!["home".into(), "Safay".into()] } else { vec!["home".into()] },
                    listing: Some(safay_app::cloud::FolderListing {
                        folders: if found { Vec::new() } else { vec!["Documents".into(), "Photos".into(), "Safay".into()] },
                        has_backup: found,
                        backup_saved_ms: found.then_some(1_764_000_000_000),
                        empty: false,
                    }),
                    ..Default::default()
                });
            }
            "change-password" => s.open_sheet(Sheet::ChangePassword),
            // Windows and Linux: Settings in a dialog over the main window (macOS uses `DemoSettingsApp`).
            "settings" | "settings-security" | "settings-shortcuts" | "settings-advanced" | "settings-about" => {
                use crate::store::SettingsPage as P;
                s.settings_page.set(match scene.as_str() {
                    "settings-security" => P::Security,
                    "settings-shortcuts" => P::Shortcuts,
                    "settings-advanced" => P::Advanced,
                    "settings-about" => P::About,
                    _ => P::General,
                });
                s.open_sheet(Sheet::Settings);
            }
            "alert" => {
                if let Some(id) = s.projection.with(|p| p.categories.iter().find(|c| c.name == "Work").map(|c| c.id)) {
                    s.delete_category(id);
                }
            }
            "detail" => {
                if let Some(id) = first("GitHub") {
                    s.open_sheet(Sheet::Detail(id))
                }
            }
            "auth" => {
                if let Some(id) = first("GitHub") {
                    s.reveal(crate::store::Auth::Qr(id))
                }
            }
            "category-empty" => {
                s.dispatch(true, |session| {
                    session.category(None, "Travel")?;
                    Ok(crate::store::Payload::Silent)
                });
                set_timeout(Duration::from_millis(300), move || {
                    let id = s.projection.with(|p| p.categories.iter().find(|c| c.name == "Travel").map(|c| c.id));
                    s.category.set(id);
                    s.update_preferences(move |p| p.menu_bar_category = id);
                    s.refresh();
                });
            }
            "list" => s.update_preferences(|p| p.cards = false),
            "category" => {
                let id = s.projection.with(|p| p.categories.iter().find(|c| c.name == "Work").map(|c| c.id));
                s.category.set(id);
                s.refresh();
            }
            _ => {}
        }
    });
}
