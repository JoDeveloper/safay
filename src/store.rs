//! Per-window presentation state. Only Controller owns an unlocked vault.
use crate::{
    i18n::{self, Language},
    platform,
};
use nsh_core::prelude::*;
use safay_app::{
    Uuid, Zeroizing,
    controller::Controller,
    core::import::FileKind,
    session::{Choice, Detail, Draft, Error, Projection, Session},
};
use std::{collections::BTreeSet, sync::Arc, time::Duration};

/// Which window this store drives. The windows render from the app's one NSH engine; each has a `Store` of its own
/// over the one Controller, and they learn of each other's changes through its revision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Main,
    Panel,
    Settings,
    /// The update window (`pages::update`).
    #[cfg_attr(any(target_os = "android", target_os = "ios"), allow(dead_code))]
    Update,
}
/// A modal over the main window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sheet {
    Add,
    Detail(Uuid),
    Qr(Uuid),
    ExportImport,
    ChangePassword,
    /// Windows and Linux show settings in the main window; macOS opens its own Settings window.
    Settings,
    Restore,
    Backup,
}
/// Operations that require the master password again, prompted in a small dialog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Auth {
    Secret(Uuid),
    Qr(Uuid),
    Export,
    Reset,
    DisableDelay,
    /// A launcher asked to copy this account's code and Touch ID did not prove it (`crate::launcher`).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Copy(Uuid),
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Welcome,
    Create,
    Restore,
}
/// The Backup & Sync sheet's page.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum BackupPage {
    #[default]
    Overview,
    Choose,
    Conflict,
    Restore,
    /// Connecting a cloud storage location.
    Setup(safay_app::cloud::Provider),
}
/// The cloud setup form. The password is cleared once the connection is stored or the page is left.
#[derive(Clone, Default, PartialEq)]
pub struct CloudForm {
    pub address: String,
    pub username: String,
    pub password: Zeroizing<String>,
    /// Synology: the code from the authenticator app, for an account with two-step verification (optional).
    pub otp: Zeroizing<String>,
    /// The user accepted sending the password over plain HTTP.
    pub insecure: bool,
    pub needs_consent: bool,
    /// The system does not trust the server's certificate: its SHA-256, for the user to compare (SECURITY.md).
    pub untrusted: Option<[u8; 32]>,
    /// The certificate the user confirmed: the connection trusts only it from then on.
    pub trusted: Option<[u8; 32]>,
    pub working: bool,
    /// Waiting for the user to finish signing in in the browser (Nextcloud).
    pub waiting: bool,
    /// The user allowed Safay in the browser; connecting to the account (Nextcloud). Synology: the NAS was found;
    /// signing in.
    pub allowed: bool,
    /// Connected; looking for a backup there (first-run restore), the third step.
    pub checking: bool,
    pub error: Option<SharedString>,
}
/// Synology, once signed in: the folder the user is looking at while picking where the backup goes.
#[derive(Clone, Default, PartialEq)]
pub struct FolderBrowser {
    /// Signed in and picking a folder.
    pub open: bool,
    /// The folder shown, as segments; empty for the top of the account (a Synology NAS's: its shared folders).
    pub path: Vec<String>,
    /// The top is a Synology NAS's shared folders, which can't take the backup themselves nor be made here.
    pub shares: bool,
    /// What the top is called: the server's host on WebDAV and Nextcloud ("Shared Folders" on a NAS, [`Self::shares`]).
    pub top: SharedString,
    /// What it holds; `None` while it loads.
    pub listing: Option<safay_app::cloud::FolderListing>,
    pub working: bool,
    /// The name of a new folder, while the user types it.
    pub new_folder: Option<String>,
    pub error: Option<SharedString>,
}
impl FolderBrowser {
    /// At the top of the account.
    pub fn at_top(&self) -> bool {
        self.path.is_empty()
    }
    /// At a NAS's shared folders: no backup and no new folder here.
    pub fn in_shares(&self) -> bool {
        self.shares && self.at_top()
    }
}
/// A server signed in to while the user picks the backup's folder (WebDAV, Nextcloud, Synology): held in memory only,
/// stored once a folder is used ([`Store::use_folder`]).
#[derive(Clone)]
struct HeldSignIn {
    provider: safay_app::cloud::Provider,
    connection: safay_app::cloudset::Connection,
    /// The form as submitted, shown again when the setup reopens.
    form: CloudForm,
    /// A sign-in kept from earlier in this restore (`restore_sign_ins`): leaving it doesn't revoke it, and using it is
    /// no new sign-in.
    kept: bool,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum AddTab {
    #[default]
    Scan,
    Key,
    Text,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Security,
    Shortcuts,
    Advanced,
    About,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Error,
}
/// Footer status in a sheet, or a transient toast. Text is already localized.
#[derive(Clone, PartialEq, Eq)]
pub struct Status {
    pub tone: Tone,
    pub text: SharedString,
}
/// Inline sidebar editor for a new or renamed category.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct CategoryEdit {
    pub id: Option<Uuid>,
    pub name: String,
    pub error: Option<Error>,
    /// Account to add once a new category is created ("Add to › New Category").
    pub account: Option<Uuid>,
    /// Show the new category once it is created: the desktop sidebar's "New Category" does, so the new one is in view
    /// there. The phone's list stays on what it showed ("All").
    pub select: bool,
}
/// Validation marks kept apart from field values, so a blur never rewrites a field being typed in.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    /// The new password field has been left at least once (problems show after blur).
    pub new_left: bool,
    /// The new password and confirmation fields have the keyboard focus (being edited).
    pub new_focused: bool,
    pub confirm_focused: bool,
    pub website_error: bool,
    pub secret_error: bool,
}
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub issuer: String,
    pub username: String,
    pub secret: Zeroizing<String>,
    pub website: String,
    pub website_touched: bool,
    pub advanced: bool,
    /// Index into [`safay_app::core::OtpType::ALL`]: 0 Time Based, 1 Steam, 2 Battle.net.
    pub otp_type: u32,
    pub algorithm: u32,
    pub digits: u32,
    pub period: u32,
    pub password: Zeroizing<String>,
    pub new_password: Zeroizing<String>,
    pub confirmation: Zeroizing<String>,
    pub text: Zeroizing<String>,
    pub reveal: bool,
}
/// An action that finished, for a page that leaves once it is done ([`Store::done`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// An account added by hand.
    Added,
    /// Accounts added from links, a scan or a file.
    Imported,
    PasswordChanged,
}
pub enum Payload {
    Silent,
    /// A verified action that shows nothing: the verify dialog closes.
    Verified,
    Saved,
    /// The master password changed.
    PasswordChanged,
    /// Accounts added, and entries skipped as unsupported.
    Imported(usize, usize),
    /// One account added by hand: its service name, for the toast.
    Added(String),
    /// An account moved to Recently Deleted (its service name; `true` from its details sheet), or back from it.
    Deleted(Uuid, String, bool),
    Recovered(String),
    Export(Vec<u8>, usize),
    Detail(Detail),
    Choices(Vec<Choice>),
    Secret(Zeroizing<String>),
    Qr(Zeroizing<String>, Zeroizing<String>),
    Copied(Uuid),
    /// The revealed secret went to the clipboard.
    SecretCopied,
    /// A category was created or renamed; `true` selects a new, empty one.
    Created(bool),
    Restored,
    /// A launcher's copy went to the clipboard: the account's service name, for the notice.
    LauncherCopied(String),
    /// An export's password opened it, but the master password it would set is fair (`Error::Fair`, to confirm) or too
    /// weak (`Error::Weak`).
    Strength(Error),
    /// A QR code selected on screen from the shortcut or the panel: its first service, and how many accounts were new.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Captured(String, usize),
}
#[derive(Clone, Copy)]
pub struct Store {
    pub controller: Stored<Arc<Controller>>,
    clipboard: Stored<Arc<dyn safay_app::clipboard::SecretClipboard>>,
    pub surface: Surface,
    pub projection: Signal<Projection>,
    pub busy: Signal<bool>,
    pub ready: Signal<bool>,
    refreshing: Signal<bool>,
    /// A refresh asked for while another operation ran; it runs as soon as that one finishes.
    stale: Signal<bool>,
    seen_revision: Signal<u64>,
    serial: Signal<u64>,
    pub error: Signal<Option<Error>>,
    /// Forms that show `error` themselves are open (the phone's pages and dialogs): an error then goes to them alone,
    /// not to a toast as well.
    pub inline_errors: Signal<u32>,
    pub status: Signal<Option<Status>>,
    pub toast: Signal<Option<Status>>,
    /// Counts the toasts shown: the same text shown again (another "Copied") is a new toast, which pops in again and
    /// stays its full time.
    pub toasts: Signal<u64>,
    /// The account the toast on screen says was moved to Recently Deleted, and that toast's text: the phone's toast
    /// offers to put it back while that text shows.
    pub undo: Signal<Option<(Uuid, SharedString)>>,
    /// How a sync conflict is to be resolved ([`Self::resolve_conflict`]): 0 merge both, 1 keep this device's copy, 2
    /// use the backup's.
    pub resolution: Signal<u8>,
    /// The last action a page may be waiting on that finished, numbered so the same one twice is two events.
    pub done: Signal<Option<(u64, Done)>>,
    pub query: Signal<String>,
    pub category: Signal<Option<Uuid>>,
    /// Recently Deleted is shown instead of All or a category.
    pub trash: Signal<bool>,
    pub sheet: Signal<Option<Sheet>>,
    pub auth: Signal<Option<Auth>>,
    pub auth_password: Signal<Zeroizing<String>>,
    pub auth_error: Signal<Option<Error>>,
    /// The system's Touch ID prompt is up for `auth`: the master password dialog waits behind it and appears only if
    /// Touch ID does not verify (cancelled, failed, unavailable).
    pub auth_prompting: Signal<bool>,
    /// A launcher's copy waiting for the vault to be unlocked (with the master password), and since when.
    launcher_waiting: Signal<Option<(Uuid, std::time::Instant)>>,
    /// A code captured from the shortcut while locked, waiting for the vault to be unlocked with the master password: its
    /// text, its first issuer and since when.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    capture_waiting: Signal<Option<(Zeroizing<String>, String, std::time::Instant)>>,
    pub stage: Signal<Stage>,
    pub add_tab: Signal<AddTab>,
    pub import_tab: Signal<bool>,
    pub settings_page: Signal<SettingsPage>,
    pub backup_page: Signal<BackupPage>,
    pub cloud_form: Signal<CloudForm>,
    pub folder_browser: Signal<FolderBrowser>,
    pub review: Signal<Option<safay_app::sync::Review>>,
    pub prefer_remote: Signal<BTreeSet<Uuid>>,
    pub syncing: Signal<bool>,
    /// A location that was not linked because the backup there cannot be opened with this vault's key: its name.
    pub refused: Signal<Option<String>>,
    /// The shortcut being recorded in Settings (0 panel, 1 main window).
    pub recording: Signal<Option<u8>>,
    pub login_item: Signal<Option<bool>>,
    /// The app updater's settings; `None` in builds that don't update themselves.
    pub updates: Signal<Option<platform::updates::Phase>>,
    /// Touch ID hardware is present and enrolled (checked when the window opens).
    pub biometrics: Signal<bool>,
    /// A system biometric prompt (such as Windows Hello) is currently opening or waiting for confirmation.
    pub biometric_prompting: Signal<bool>,
    #[cfg_attr(not(any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows")), allow(dead_code))]
    wrapping: Signal<bool>,
    /// Windows: the user turned on Windows Hello during onboarding before the vault existed; enroll once after it opens.
    #[cfg(target_os = "windows")]
    pending_hello: Signal<bool>,
    pub login_error: Signal<Option<String>>,
    /// A folder chosen during first-run restore.
    pub restore_location: Signal<Option<safay_app::sync::Location>>,
    /// The cloud storage connection sheet was opened from the first-run restore page: connecting looks for a backup
    /// there instead of linking the location.
    pub cloud_restore: Signal<bool>,
    /// Counts cloud connection attempts: leaving the setup starts a new count, so a running attempt drops what it gets
    /// back.
    cloud_attempt: Signal<u64>,
    /// Cloud sign-ins made during first-run restore, reused when the service is chosen again (memory only).
    restore_sign_ins: Stored<safay_app::cloud::RestoreSignIns<CloudForm>>,
    /// WebDAV, Nextcloud, Synology: the sign-in while the user picks the backup's folder, with the form it came from.
    /// Memory only; it outlives the sheet (choosing the service again comes back to the folders) and is let go (signed
    /// out, unless kept from earlier in a restore) when another service is chosen, a location is linked, the vault comes
    /// into being on first run, or Safay locks.
    held: Stored<Option<HeldSignIn>>,
    /// Counts releases of `held`, so work started before one drops what it gets back.
    held_generation: Stored<u64>,
    pub form: Signal<Form>,
    pub marks: Signal<Marks>,
    /// zxcvbn runs only when the new password itself changes, never per keystroke elsewhere.
    pub strength: Memo<(u8, bool)>,
    pub detail: Signal<Option<Detail>>,
    pub choices: Signal<Vec<Choice>>,
    pub selected: Signal<BTreeSet<Uuid>>,
    pub choice_query: Signal<String>,
    pub language: Signal<Language>,
    pub cards: Signal<bool>,
    pub copied: Signal<Option<Uuid>>,
    /// The phone interface's wide window (an iPad): its sidebar of categories is folded away.
    pub sidebar_hidden: Signal<bool>,
    /// The phone's lock screen has opened the biometric prompt by itself once: later it waits for its button.
    pub biometric_offered: Stored<bool>,
    pub editing: Signal<Option<CategoryEdit>>,
    pub sidebar: Signal<bool>,
    /// Revealed secret for the details sheet; cleared on lock, close or hide.
    pub revealed: Signal<Zeroizing<String>>,
    pub qr: Signal<Zeroizing<String>>,
    pub qr_uri: Signal<Zeroizing<String>>,
    pub file: Stored<Option<Zeroizing<Vec<u8>>>>,
    pub file_name: Signal<String>,
    /// What the chosen file is, read from its structure when it is chosen: Batch Import asks for a password only for an
    /// encrypted one and refuses an unsupported one at once.
    pub file_kind: Signal<FileKind>,
    /// Restoring an export: its password becomes the master password ("Use as Master Password").
    pub use_export_password: Signal<bool>,
    pub scanned: Signal<Zeroizing<String>>,
    pub highlight: Signal<Option<usize>>,
    /// The key reminder was pressed: its category shows once the vault is open and the category is there.
    overdue_pending: Signal<bool>,
    pub search: Stored<ElementRef>,
    /// The owner of the window content the store was made in: tasks and timers outlive the view that started them (a Lock button
    /// unmounts as the vault locks, and must not take the refresh it started with it).
    owner: Stored<Owner>,
    pub fixture: bool,
    pub preferences: Signal<safay_app::preferences::Preferences>,
    loaded_preferences: Signal<bool>,
    system_language: Language,
}
/// The key reminder's notification.
const KEY_REMINDER: &str = "key-reminder";

impl Store {
    pub fn new(controller: Arc<Controller>, fixture: bool, surface: Surface) -> Self {
        let clipboard: Arc<dyn safay_app::clipboard::SecretClipboard> = if fixture {
            Arc::new(safay_app::clipboard::MemoryClipboard::new(Arc::new(crate::FixtureClock)))
        } else {
            Arc::new(platform::clipboard::NativeClipboard)
        };
        let tag = locale().to_string();
        let language = if tag.starts_with("zh") {
            if tag.contains("Hant") || tag.contains("TW") || tag.contains("HK") || tag.contains("MO") {
                Language::Hant
            } else {
                Language::Hans
            }
        } else {
            Language::En
        };
        let form = signal(Form::fresh());
        let new_password = computed(move || form.with(|f| f.new_password.clone()));
        let strength = computed(move || {
            use safay_app::core::password::{PasswordStrength as P, evaluate, is_acceptable_master_password};
            new_password.with(|p| {
                let level = match evaluate(p) {
                    P::Empty => 0,
                    P::Weak => 1,
                    P::Fair => 2,
                    P::Good => 3,
                    P::Strong => 4,
                };
                (if p.is_empty() { 0 } else { level.max(1) }, is_acceptable_master_password(p))
            })
        });
        Self {
            controller: stored(controller),
            clipboard: stored(clipboard),
            surface,
            projection: signal(Projection::default()),
            busy: signal(false),
            ready: signal(false),
            refreshing: signal(false),
            stale: signal(false),
            seen_revision: signal(0),
            serial: signal(0),
            error: signal(None),
            inline_errors: signal(0),
            status: signal(None),
            toast: signal(None),
            toasts: signal(0),
            undo: signal(None),
            resolution: signal(0),
            done: signal(None),
            query: signal(String::new()),
            category: signal(None),
            trash: signal(false),
            sheet: signal(None),
            auth: signal(None),
            auth_password: signal(Zeroizing::new(String::new())),
            auth_error: signal(None),
            auth_prompting: signal(false),
            launcher_waiting: signal(None),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            capture_waiting: signal(None),
            stage: signal(Stage::Welcome),
            add_tab: signal(AddTab::Scan),
            import_tab: signal(true),
            settings_page: signal(SettingsPage::General),
            backup_page: signal(BackupPage::Overview),
            cloud_form: signal(CloudForm::default()),
            folder_browser: signal(FolderBrowser::default()),
            review: signal(None),
            prefer_remote: signal(BTreeSet::new()),
            syncing: signal(false),
            refused: signal(None),
            recording: signal(None),
            login_item: signal(None),
            updates: signal(None),
            biometrics: signal(false),
            biometric_prompting: signal(false),
            wrapping: signal(false),
            #[cfg(target_os = "windows")]
            pending_hello: signal(false),
            login_error: signal(None),
            restore_location: signal(None),
            cloud_restore: signal(false),
            cloud_attempt: signal(0),
            restore_sign_ins: stored(Default::default()),
            held: stored(None),
            held_generation: stored(0),
            form,
            strength,
            marks: signal(Marks::default()),
            detail: signal(None),
            choices: signal(Vec::new()),
            selected: signal(BTreeSet::new()),
            choice_query: signal(String::new()),
            language: signal(language),
            cards: signal(true),
            copied: signal(None),
            sidebar_hidden: signal(false),
            biometric_offered: stored(false),
            editing: signal(None),
            sidebar: signal(true),
            revealed: signal(Zeroizing::new(String::new())),
            qr: signal(Zeroizing::new(String::new())),
            qr_uri: signal(Zeroizing::new(String::new())),
            file: stored(None),
            file_name: signal(String::new()),
            file_kind: signal(FileKind::Plain),
            use_export_password: signal(true),
            scanned: signal(Zeroizing::new(String::new())),
            highlight: signal(None),
            overdue_pending: signal(false),
            search: stored(element_ref()),
            owner: stored(Owner::current()),
            fixture,
            preferences: signal(Default::default()),
            loaded_preferences: signal(false),
            system_language: language,
        }
    }
    /// Spawns under the window content's owner, never under the view that happened to start it.
    pub fn task(self, future: impl std::future::Future<Output = ()> + 'static) {
        self.owner.get().run(|| spawn(future));
    }
    pub fn label(self, key: &str) -> SharedString {
        i18n::tr(self.language.get(), key)
    }
    /// `{}` placeholders filled in order.
    pub fn fmt(self, key: &str, args: &[&str]) -> SharedString {
        let mut out = self.label(key).to_string();
        for arg in args {
            out = out.replacen("{}", arg, 1);
        }
        out.into()
    }
    /// Plural-aware count text: `<key>.one` / `<key>.other`.
    pub fn count(self, key: &str, n: usize) -> SharedString {
        let form = if n == 1 { format!("{key}.one") } else { format!("{key}.other") };
        self.fmt(&form, &[&n.to_string()])
    }
    pub fn unlocked(self) -> bool {
        self.projection.with(|p| p.unlocked)
    }
    fn reset_transient(self) {
        self.refused.set(None);
        self.form.set(Form::fresh());
        self.marks.set(Marks::default());
        self.revealed.set(Zeroizing::new(String::new()));
        self.qr.set(Zeroizing::new(String::new()));
        self.qr_uri.set(Zeroizing::new(String::new()));
        self.scanned.set(Zeroizing::new(String::new()));
        self.file.replace(None);
        self.file_name.set(String::new());
        self.error.set(None);
        self.status.set(None);
    }
    pub fn open_sheet(self, sheet: Sheet) {
        if self.busy.get() {
            return;
        }
        self.reset_transient();
        self.detail.set(None);
        match sheet {
            Sheet::Detail(id) => self.dispatch(true, move |s| Ok(Payload::Detail(s.detail(id)?))),
            Sheet::ExportImport => {
                self.choice_query.set(String::new());
                self.dispatch(true, |s| Ok(Payload::Choices(s.choices()?)));
            }
            Sheet::Add => self.add_tab.set(AddTab::Scan),
            Sheet::Backup => {
                let conflict = self.projection.with(|p| p.sync.status == safay_app::sync::Status::Conflict);
                self.backup_page.set(if conflict { BackupPage::Conflict } else { BackupPage::Overview });
                self.review.set(None);
                if conflict {
                    self.load_review();
                }
            }
            _ => {}
        }
        self.sheet.set(Some(sheet));
    }
    pub fn close_sheet(self) {
        // A nested QR sheet returns to the details sheet it came from.
        if let Some(Sheet::Qr(id)) = self.sheet.get()
            && self.detail.with(|d| d.as_ref().is_some_and(|d| d.id == id))
        {
            self.qr.set(Zeroizing::new(String::new()));
            self.qr_uri.set(Zeroizing::new(String::new()));
            self.sheet.set(Some(Sheet::Detail(id)));
            return;
        }
        if self.cloud_restore.get() {
            self.leave_cloud_setup();
            self.cloud_restore.set(false);
        } else if matches!(self.backup_page.get(), BackupPage::Setup(_)) {
            self.leave_cloud_setup();
        }
        self.reset_transient();
        self.detail.set(None);
        self.auth.set(None);
        self.sheet.set(None);
        self.focus_search();
    }
    pub fn focus_search(self) {
        if matches!(self.surface, Surface::Main | Surface::Panel) {
            let r = self.search.get();
            set_timeout(Duration::from_millis(30), move || r.focus());
        }
    }
    pub fn show_toast(self, tone: Tone, text: SharedString) {
        self.toast_for(tone, text, 2600);
    }
    fn toast_for(self, tone: Tone, text: SharedString, ms: u64) {
        self.toast.set(Some(Status { tone, text }));
        self.toasts.update(|n| *n += 1);
        let shown = self.toasts.get_untracked();
        self.owner.get().run(|| {
            set_timeout(Duration::from_millis(ms), move || {
                // A later toast (the same text too) has its own time.
                if self.toasts.get_untracked() == shown {
                    self.toast.set(None);
                }
            })
        });
    }
    /// Results of what the shortcut or the menu bar asked for (a capture, an update check): a desktop notice near the top of the screen,
    /// or the window toast where there is no real desktop host.
    pub fn capture_notice(self, tone: Tone, text: SharedString) {
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        if crate::hosted() {
            crate::desktop::notice(tone, text.to_string());
            return;
        }
        self.show_toast(tone, text);
    }
    pub fn clear(self) {
        self.copied.set(None);
        self.editing.set(None);
        self.auth.set(None);
        self.auth_password.set(Zeroizing::new(String::new()));
        self.detail.set(None);
        self.choices.set(Vec::new());
        self.selected.set(BTreeSet::new());
        self.highlight.set(None);
        self.reset_transient();
    }
    pub fn lock(self) {
        self.controller.get().request_lock();
        self.after_lock();
    }
    fn after_lock(self) {
        // Locking, by hand or on its own, signs out of a NAS whose folders were being picked, and cancels any
        // in-flight Windows Hello dialog so it never outlives the unlocked session.
        self.biometric_prompting.set(false);
        #[cfg(target_os = "windows")]
        {
            self.pending_hello.set(false);
            platform::biometric::cancel();
        }
        self.release_held();
        self.clear();
        self.toast.set(None);
        self.sheet.set(None);
        self.projection.set(Projection { exists: true, ..Default::default() });
        self.category.set(None);
        self.query.set(String::new());
        self.refresh();
    }
    pub fn dispatch(self, user: bool, op: impl FnOnce(&mut Session) -> Result<Payload, Error> + Send + 'static) {
        if self.busy.get() || (!user && self.refreshing.get()) {
            if !user {
                self.stale.set(true);
            }
            return;
        }
        if user {
            self.busy.set(true);
            self.error.set(None);
        } else {
            self.refreshing.set(true);
        }
        self.serial.update(|v| *v = v.wrapping_add(1));
        let serial = self.serial.get();
        let controller = self.controller.get();
        let epoch = controller.epoch();
        let query = self.query.get();
        let category = self.category.get();
        let preference_writes = prefs::generation();
        self.owner.get().run(|| {
            spawn(async move {
                let job = blocking(move || {
                    controller.run(epoch, |session| {
                        let result = op(session);
                        let projection = session
                            .projection(&query, category)
                            .or_else(|e| if e == Error::NotFound { session.projection(&query, None) } else { Err(e) })?;
                        Ok((result, projection))
                    })
                });
                // The busy flag spans the real operation, including the KDF.
                let result = job.await;
                if user {
                    self.seen_revision.set(self.controller.get().revision() + 1);
                    self.controller.get().touch();
                }
                self.ready.set(true);
                if user {
                    self.busy.set(false);
                } else {
                    self.refreshing.set(false);
                }
                // A refresh asked for while this ran goes after this result is delivered, never before it.
                let catch_up = move || {
                    if self.stale.get() && !self.busy.get() && !self.refreshing.get() {
                        self.stale.set(false);
                        self.refresh();
                    }
                };
                if serial != self.serial.get() {
                    catch_up();
                    return;
                }
                if self.controller.get().epoch() != epoch {
                    self.clear();
                    self.sheet.set(None);
                    self.projection.set(Projection { exists: true, ..Default::default() });
                    catch_up();
                    return;
                }
                match result {
                    Ok(Ok((payload, projection))) => {
                        if !projection.unlocked && self.projection.with(|p| p.unlocked) {
                            self.clear();
                            self.sheet.set(None);
                        }
                        if self.category.get().is_some_and(|c| {
                            !projection.categories.iter().any(|x| x.id == c)
                                && (c != safay_app::core::reminder::CATEGORY_ID || projection.key_due == 0)
                        }) {
                            self.category.set(None);
                        }
                        // A projection read before a settings write finished would put the old choice back.
                        let current = prefs::settled(preference_writes);
                        if !self.loaded_preferences.get() || (current && projection.preferences != self.preferences.get()) {
                            self.apply_preferences(projection.preferences);
                        }
                        let due = projection.sync.due;
                        if projection.exists && !self.projection.with(|p| p.exists) {
                            self.release_restore_sign_ins(None);
                            self.release_held();
                        }
                        self.projection.set(projection);
                        // Only the main window runs backups, so two windows never sync the same change twice.
                        if due && self.surface == Surface::Main && !self.syncing.get() {
                            self.sync_now(safay_app::sync::Source::Auto);
                        }
                        self.maybe_wrap_key();
                        self.queue_site_icons();
                        match payload {
                            Ok(p) => self.deliver(p),
                            Err(e) => self.fail(e),
                        }
                    }
                    Ok(Err(e)) => self.fail(e),
                    Err(_) => self.fail(Error::Storage),
                }
                catch_up();
            })
        });
    }
    fn fail(self, e: Error) {
        if self.auth.get().is_some() {
            // An action Touch ID proved failed: the master password dialog shows with the error.
            self.auth_prompting.set(false);
            self.auth_error.set(Some(e));
        } else if e == Error::Category && self.editing.with(|ed| ed.is_some()) {
            self.editing.update(|ed| {
                if let Some(ed) = ed {
                    ed.error = Some(e)
                }
            });
        } else {
            self.error.set(Some(e));
            // Errors from the account grid or the panel have no form to show them: use a toast.
            if self.sheet.get().is_none() && self.inline_errors.get() == 0 && self.unlocked() && self.surface != Surface::Settings {
                self.show_toast(Tone::Error, self.label(crate::i18n::error_key(e)));
            }
        }
    }
    fn finished(self, done: Done) {
        self.done.update(|d| *d = Some((d.map_or(0, |(n, _)| n.wrapping_add(1)), done)));
    }
    fn deliver(self, payload: Payload) {
        match payload {
            Payload::Silent => {}
            Payload::Verified => self.cancel_auth(),
            Payload::Saved => self.close_sheet(),
            Payload::PasswordChanged => {
                self.close_sheet();
                self.finished(Done::PasswordChanged);
            }
            Payload::Restored => {
                self.close_sheet();
                self.stage.set(Stage::Welcome);
            }
            Payload::Strength(e) => self.export_strength(e),
            Payload::LauncherCopied(issuer) => {
                self.cancel_auth();
                self.capture_notice(Tone::Success, self.fmt("Copied the code for {}", &[&issuer]));
            }
            Payload::Imported(n, skipped) => {
                let mut text = self.count("imported", n);
                if skipped > 0 {
                    text = self.fmt("import.summary", &[&text, &self.count("skipped", skipped)]);
                }
                if self.sheet.get() == Some(Sheet::ExportImport) {
                    self.file.replace(None);
                    self.file_name.set(String::new());
                    self.form.update(|f| f.password = Zeroizing::new(String::new()));
                    self.status.set(Some(Status { tone: Tone::Success, text }));
                } else {
                    self.close_sheet();
                    self.show_toast(Tone::Success, text);
                }
                self.finished(Done::Imported);
            }
            Payload::Deleted(id, issuer, in_sheet) => {
                if in_sheet {
                    self.close_sheet();
                }
                // Longer than other toasts: it offers to put the account back (`undo`).
                let text = self.fmt("Moved “{}” to Recently Deleted", &[&issuer]);
                self.undo.set(Some((id, text.clone())));
                self.toast_for(Tone::Info, text, 5000);
            }
            Payload::Recovered(issuer) => self.show_toast(Tone::Success, self.fmt("Recovered “{}”", &[&issuer])),
            Payload::Added(issuer) => {
                self.close_sheet();
                self.show_toast(Tone::Success, self.fmt("Added {}", &[&issuer]));
                self.finished(Done::Added);
            }
            Payload::Captured(issuer, n) => {
                // The shortcut and the panel run without a visible main window: the result shows on the desktop.
                if n > 0 {
                    self.capture_notice(Tone::Success, self.fmt("Added {}", &[&issuer]));
                } else {
                    self.capture_notice(Tone::Info, self.fmt("{} already exists", &[&issuer]));
                }
            }
            Payload::Created(select) => {
                self.editing.set(None);
                if select && let Some(last) = self.projection.with(|p| p.categories.last().map(|c| c.id)) {
                    self.category.set(Some(last));
                    self.refresh();
                }
            }
            Payload::SecretCopied => {
                #[cfg(any(target_os = "android", target_os = "ios"))]
                platform::clipboard::flush();
                self.show_toast(Tone::Success, self.label("Copied"));
            }
            Payload::Copied(id) => {
                #[cfg(any(target_os = "android", target_os = "ios"))]
                platform::clipboard::flush();
                self.copied.set(Some(id));
                // iOS shows nothing of its own when an app copies (Android 13 and later does): the toast says it.
                #[cfg(target_os = "ios")]
                self.show_toast(Tone::Success, self.label("Copied"));
                self.owner.get().run(|| {
                    set_timeout(Duration::from_millis(if self.surface == Surface::Panel { 1100 } else { 600 }), move || {
                        if self.copied.get() == Some(id) {
                            self.copied.set(None);
                        }
                    })
                });
            }
            Payload::Detail(d) => {
                self.form.update(|f| {
                    f.issuer = d.issuer.clone();
                    f.username = d.username.clone();
                    f.website = d.website.clone();
                    f.website_touched = true;
                });
                self.detail.set(Some(d));
            }
            Payload::Choices(c) => {
                self.selected.set(c.iter().map(|c| c.id).collect());
                self.choices.set(c);
            }
            Payload::Secret(secret) => {
                self.auth.set(None);
                self.auth_password.set(Zeroizing::new(String::new()));
                self.revealed.set(secret);
            }
            // The QR sheet opens only once verified, already holding the code: nothing shows behind the prompt.
            Payload::Qr(uri, image) => {
                let id = match self.auth.get() {
                    Some(Auth::Qr(id)) => Some(id),
                    _ => None,
                };
                self.auth.set(None);
                self.auth_password.set(Zeroizing::new(String::new()));
                self.qr_uri.set(uri);
                self.qr.set(image);
                if let Some(id) = id
                    && self.sheet.get() != Some(Sheet::Qr(id))
                {
                    self.sheet.set(Some(Sheet::Qr(id)));
                }
            }
            Payload::Export(data, n) => {
                self.auth.set(None);
                self.auth_password.set(Zeroizing::new(String::new()));
                self.form.update(|f| {
                    f.new_password = Zeroizing::new(String::new());
                    f.confirmation = Zeroizing::new(String::new());
                });
                self.task(async move {
                    match platform::files::save_export(data, self.label("Export Encrypted File").to_string()).await {
                        Ok(true) if cfg!(any(target_os = "android", target_os = "ios")) => {
                            self.show_toast(Tone::Success, self.count("exported", n))
                        }
                        Ok(true) => self.status.set(Some(Status { tone: Tone::Success, text: self.count("exported", n) })),
                        Ok(false) => {}
                        Err(_) if cfg!(any(target_os = "android", target_os = "ios")) => {
                            self.show_toast(Tone::Error, self.label("Couldn’t save the file"))
                        }
                        Err(_) => self.status.set(Some(Status { tone: Tone::Error, text: self.label("Couldn’t save the file") })),
                    };
                });
            }
        }
    }
    pub fn refresh(self) {
        self.dispatch(false, |_| Ok(Payload::Silent));
    }
    pub fn unlock(self) {
        let password = self.form.with(|f| f.password.clone());
        self.form.update(|f| f.password = Zeroizing::new(String::new()));
        self.dispatch(true, move |s| {
            s.unlock(&password)?;
            Ok(Payload::Silent)
        });
    }
    /// `confirmed` is the user's answer to the fair-strength alert.
    pub fn create(self, confirmed: bool) {
        #[cfg(target_os = "windows")]
        if self.preferences.with(|p| p.touch_id) {
            self.pending_hello.set(true);
        }
        let f = self.form.get();
        self.dispatch(true, move |s| {
            s.create(&f.new_password, confirmed)?;
            Ok(Payload::Silent)
        });
    }
    /// Asks before accepting a fair-strength password, in an alert.
    pub fn confirm_fair(self, password: Zeroizing<String>, then: impl FnOnce(bool) + 'static) {
        use safay_app::core::password::{PasswordStrength, evaluate};
        if evaluate(&password) != PasswordStrength::Fair {
            then(false);
            return;
        }
        // "Choose Stronger Password" is the default button and answers Return and Escape; "Use Anyway" can only be clicked.
        let chosen = crate::alert::alert(self.label("Password Isn’t Strong Enough"))
            .description(self.label("A strong password is recommended. It keeps your data safer and makes it harder to crack."))
            .cancel("stronger", self.label("Choose Stronger Password"))
            .action("use", self.label("Use Anyway"))
            .default("stronger")
            .show();
        self.task(async move {
            if chosen.await == Some("use") {
                then(true);
            }
        });
    }
    pub fn save_new(self) {
        let f = self.form.get();
        let category = self.category.get();
        self.dispatch(true, move |s| {
            let draft = Draft {
                id: None,
                issuer: f.issuer.clone(),
                username: f.username.clone(),
                secret: f.secret.to_string(),
                otp_type: safay_app::core::OtpType::ALL.get(f.otp_type as usize).copied().unwrap_or_default(),
                algorithm: match f.algorithm {
                    1 => safay_app::core::TotpAlgorithm::Sha256,
                    2 => safay_app::core::TotpAlgorithm::Sha512,
                    _ => safay_app::core::TotpAlgorithm::Sha1,
                },
                digits: f.digits,
                period: f.period,
                website: f.website.clone(),
                category,
            };
            s.save_account(&draft)?;
            Ok(Payload::Added(draft.issuer.trim().to_string()))
        });
    }
    pub fn save_detail(self, id: Uuid) {
        let f = self.form.get();
        self.dispatch(true, move |s| {
            s.update_metadata(id, &f.issuer, &f.username, &f.website)?;
            Ok(Payload::Saved)
        });
    }
    /// Copies the revealed secret the way a code is copied: marked sensitive, and cleared after a minute.
    pub fn copy_secret(self) {
        let text = self.revealed.get();
        if text.is_empty() {
            return;
        }
        let clipboard = self.clipboard.get();
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.dispatch(true, move |_| {
            clipboard.copy(text, std::time::Duration::from_secs(60), controller, epoch)?;
            Ok(Payload::SecretCopied)
        });
    }
    pub fn copy(self, id: Uuid) {
        let clipboard = self.clipboard.get();
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.dispatch(true, move |s| {
            let (code, ttl) = s.copy_code(id)?;
            clipboard.copy(code, ttl, controller, epoch)?;
            Ok(Payload::Copied(id))
        });
    }
    pub fn import_text(self, text: Zeroizing<String>) {
        self.dispatch(true, move |s| Ok(Payload::Imported(s.import_text(&text)?, 0)));
    }
    pub fn import_file(self) {
        // A file that needs no password is imported without one, whatever was typed for an earlier file.
        let password = if self.file_kind.get() == FileKind::Encrypted {
            self.form.with(|f| f.password.clone())
        } else {
            Zeroizing::new(String::new())
        };
        let bytes = self.file.get();
        self.dispatch(true, move |s| {
            let summary = s.import_file(bytes.as_deref().ok_or(Error::Import)?, &password)?;
            Ok(Payload::Imported(summary.added, summary.skipped))
        });
    }
    pub fn choose_backup(self) {
        if self.fixture {
            return;
        }
        let epoch = self.controller.get().epoch();
        self.task(async move {
            match platform::files::choose_import(self.label("Choose File").to_string(), self.label("Backup or export file").to_string())
                .await
            {
                Ok(Some((name, bytes))) if self.controller.get().epoch() == epoch => self.take_file(name, bytes),
                Ok(_) => {}
                Err(e) => self.error.set(Some(e)),
            };
        });
    }
    pub fn take_file(self, name: String, bytes: Vec<u8>) {
        let kind = safay_app::core::import::inspect(&bytes);
        self.file_kind.set(kind);
        self.file.replace(Some(Zeroizing::new(bytes)));
        // `file_name` is what the UI follows (`has_file`): never empty for a chosen file.
        self.file_name.set(if name.is_empty() { "backup".into() } else { name });
        self.status.set(None);
        self.error.set((kind == FileKind::Unsupported).then_some(Error::ImportFile));
    }
    /// "Remove File" in Batch Import: back to choosing one, without the file, its password or what it was told.
    pub fn remove_file(self) {
        self.file.replace(None);
        self.file_name.set(String::new());
        self.form.update(|f| f.password = Zeroizing::new(String::new()));
        self.status.set(None);
        self.error.set(None);
    }
    /// Whether a backup file is chosen, reactively. The bytes live in `file`, a `Stored` (not reactive, so secret
    /// material is not copied into signals); its name is the signal set and cleared with it.
    pub fn has_file(self) -> bool {
        self.file_name.with(|n| !n.is_empty())
    }
    /// Decodes chosen images locally and adds their otpauth lines to the scan results.
    /// "Select on Screen" in the Add sheet: results join the scanned list, as images do.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn capture_screen(self) {
        if self.busy.get() || (self.fixture && !preview_captures()) {
            return;
        }
        if !platform::screen_capture::has_permission() {
            platform::screen_capture::request_permission();
            self.status.set(Some(Status { tone: Tone::Info, text: self.label("Needs Screen Recording permission the first time") }));
            return;
        }
        self.status.set(None);
        let epoch = self.controller.get().epoch();
        self.task(async move {
            match crate::scan::select(self.language.get_untracked(), self.known_accounts()).await {
                Ok(Some(bytes)) if self.controller.get().epoch() == epoch => self.add_images(vec![bytes]).await,
                Ok(_) => {}
                // Windows: a picture of the displays could not be taken.
                #[cfg(target_os = "windows")]
                Err(_) => self.status.set(Some(Status { tone: Tone::Error, text: self.label("Can’t take a screenshot") })),
                #[cfg(target_os = "macos")]
                Err(_) => self.error.set(Some(Error::Import)),
            }
        });
    }
    /// "Select on Screen" on Linux: the desktop's screenshot tool through its portal; the QR codes found join the scanned
    /// list, as images do. A screenshot closed without one says nothing.
    #[cfg(target_os = "linux")]
    pub fn capture_screen(self) {
        use platform::screenshot::Capture;
        if self.fixture || self.busy.get() {
            return;
        }
        self.status.set(None);
        self.error.set(None);
        self.busy.set(true);
        let epoch = self.controller.get().epoch();
        self.task(async move {
            let capture = blocking(platform::screenshot::capture).await;
            self.busy.set(false);
            if self.controller.get().epoch() != epoch {
                return;
            }
            let failed = |key: &str| self.status.set(Some(Status { tone: Tone::Error, text: self.label(key) }));
            match capture {
                Ok(Capture::Codes(text)) => self.append_scanned(&text),
                Ok(Capture::NoCode) => failed("No QR code found"),
                Ok(Capture::Cancelled) => {}
                Ok(Capture::Failed) | Err(_) => failed("Can’t take a screenshot"),
            }
        });
    }
    /// The capture shortcut and the tray panel's screenshot button on Linux, in macOS's order (its `capture_and_import`,
    /// below): the desktop's screenshot tool first, with no window of Safay's in the way; the code is imported at once
    /// and the result shows as a desktop notification. While locked, the panel unlocks first; the shortcut selects first
    /// and the code waits for the lock screen's unlock (two minutes at most). There is no Touch ID here.
    #[cfg(target_os = "linux")]
    pub fn capture_and_import(self, from_shortcut: bool) {
        use platform::screenshot::Capture;
        if self.fixture || self.busy.get() {
            return;
        }
        if !self.projection.with(|p| p.exists) {
            self.capture_notice(Tone::Info, self.label("Set up Safay first"));
            return;
        }
        if !self.unlocked() && !from_shortcut {
            self.capture_notice(Tone::Info, self.label("Unlock Safay first"));
            platform::open_main();
            return;
        }
        let epoch = self.controller.get().epoch();
        self.task(async move {
            let capture = blocking(platform::screenshot::capture).await;
            if self.controller.get().epoch() != epoch {
                return;
            }
            let text = match capture {
                Ok(Capture::Codes(text)) => text,
                Ok(Capture::Cancelled) => return,
                Ok(Capture::NoCode) => {
                    self.capture_notice(Tone::Error, self.label("No QR code found"));
                    return;
                }
                Ok(Capture::Failed) | Err(_) => {
                    self.capture_notice(Tone::Error, self.label("Can’t take a screenshot"));
                    return;
                }
            };
            let issuer = safay_app::core::otpauth::parse_lines(&text, &safay_app::session::placeholders())
                .into_iter()
                .find(|p| p.is_valid())
                .map(|p| p.issuer);
            let Some(issuer) = issuer else {
                self.capture_notice(Tone::Error, self.label("No QR code found"));
                return;
            };
            if self.unlocked() {
                self.import_captured(text, issuer, None);
                return;
            }
            self.capture_notice(Tone::Info, self.label("QR code recognized. Unlock first."));
            self.wait_for_unlock(text, issuer);
        });
    }
    /// Which of a QR code's accounts the vault already has, for the on-screen selection to mark (never stores anything).
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn known_accounts(self) -> crate::scan::Known {
        let controller = self.controller.get();
        let epoch = controller.epoch();
        Arc::new(move |text: &str| controller.run(epoch, |s| s.known_accounts(text)).unwrap_or_default())
    }
    /// The capture shortcut and the panel's button: select a QR code on screen and import it at once. While locked, the
    /// panel unlocks first (`pages::quick`); the shortcut selects the code first, then unlocks with Touch ID and imports
    /// it. When Touch ID is not set up, or the user picks the master password, the code waits for the lock screen's
    /// unlock (two minutes at most); cancelling Touch ID drops it.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn capture_and_import(self, from_shortcut: bool) {
        if self.busy.get() || (self.fixture && !preview_captures()) {
            return;
        }
        if !self.projection.with(|p| p.exists) {
            self.capture_notice(Tone::Info, self.label("Set up Safay first"));
            return;
        }
        if !self.unlocked() && !from_shortcut {
            self.capture_notice(Tone::Info, self.label("Unlock Safay first"));
            platform::open_main();
            return;
        }
        if !platform::screen_capture::has_permission() {
            platform::screen_capture::request_permission();
            self.capture_notice(Tone::Info, self.label("Needs Screen Recording permission the first time"));
            return;
        }
        let epoch = self.controller.get().epoch();
        self.task(async move {
            let Ok(Some(bytes)) = crate::scan::select(self.language.get_untracked(), self.known_accounts()).await else { return };
            if self.controller.get().epoch() != epoch {
                return;
            }
            let text = match blocking(move || platform::files::decode_qr(&bytes).map(Zeroizing::new)).await {
                Ok(Ok(t)) => t,
                _ => {
                    self.capture_notice(Tone::Error, self.label("No QR code found"));
                    return;
                }
            };
            let issuer = safay_app::core::otpauth::parse_lines(&text, &safay_app::session::placeholders())
                .into_iter()
                .find(|p| p.is_valid())
                .map(|p| p.issuer);
            let Some(issuer) = issuer else {
                self.capture_notice(Tone::Error, self.label("No QR code found"));
                return;
            };
            if self.unlocked() {
                self.import_captured(text, issuer, None);
                return;
            }
            self.capture_notice(Tone::Info, self.label("QR code recognized. Unlock first."));
            if !self.touch_id_ready() {
                self.wait_for_unlock(text, issuer);
                return;
            }
            let (waiting, waiting_issuer) = (text.clone(), issuer.clone());
            self.with_touch_id(
                "unlock Safay to import the captured QR code",
                None,
                move |key| self.import_captured(text, issuer, Some(key)),
                move |cancelled| {
                    // Cancelling is the user's own answer: the code is dropped without a word, as Esc in the
                    // selection. "Use Password…" or a failure: the lock screen's unlock imports it.
                    if !cancelled {
                        self.wait_for_unlock(waiting, waiting_issuer);
                    }
                },
            );
        });
    }
    /// Imports a captured code, unlocking with Touch ID's `key` first when one is given. A code the vault already has is
    /// reported as such (the desktop notice), not as a failed import.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    fn import_captured(self, text: Zeroizing<String>, issuer: String, key: Option<Zeroizing<Vec<u8>>>) {
        self.dispatch(true, move |s| {
            if let Some(key) = key {
                s.unlock_with_key(&key)?;
            }
            match s.import_text(&text) {
                Err(Error::Duplicate) => Ok(Payload::Captured(issuer, 0)),
                result => Ok(Payload::Captured(issuer, result?)),
            }
        });
    }
    /// Keeps a captured code for the lock screen's unlock and brings the lock screen forward.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    fn wait_for_unlock(self, text: Zeroizing<String>, issuer: String) {
        self.capture_waiting.set(Some((text, issuer, std::time::Instant::now())));
        platform::open_main();
    }
    /// Imports a code captured while locked, once the vault is unlocked.
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub fn capture_after_unlock(self) {
        let Some(since) = self.capture_waiting.with(|w| w.as_ref().map(|w| w.2)) else { return };
        if since.elapsed() > Duration::from_secs(120) {
            self.capture_waiting.set(None);
            return;
        }
        if !self.unlocked() || self.busy.get() {
            return;
        }
        if let Some((text, issuer, _)) = self.capture_waiting.get() {
            self.capture_waiting.set(None);
            self.import_captured(text, issuer, None);
        }
    }
    pub fn choose_images(self) {
        if self.fixture {
            return;
        }
        let epoch = self.controller.get().epoch();
        self.task(async move {
            let files =
                match platform::files::choose_images(self.label("Choose Images").to_string(), self.label("QR image").to_string()).await {
                    Ok(f) => f,
                    Err(e) => {
                        self.error.set(Some(e));
                        return;
                    }
                };
            if files.is_empty() || self.controller.get().epoch() != epoch {
                return;
            }
            self.add_images(files.into_iter().map(|(_, b)| b).collect()).await;
        });
    }
    /// Sets `into` to which valid accounts in `text` the vault already has (none for fixtures and empty text). Only the
    /// newest question's answer lands.
    pub fn check_known(self, text: Zeroizing<String>, into: Signal<Vec<bool>>) {
        thread_local! {
            static ASKED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        }
        let turn = ASKED.with(|a| {
            a.set(a.get() + 1);
            a.get()
        });
        if self.fixture || text.trim().is_empty() {
            into.set(Vec::new());
            return;
        }
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.task(async move {
            let flags = blocking(move || controller.run(epoch, |s| s.known_accounts(&text)).unwrap_or_default()).await.unwrap_or_default();
            if ASKED.with(|a| a.get()) == turn {
                into.set(flags);
            }
        });
    }
    /// Adds recognized QR text to the scanned list, once per line (images, the screen and the camera share it).
    pub fn append_scanned(self, text: &str) {
        self.scanned.update(|s| {
            let mut next = Zeroizing::new(String::with_capacity(s.len() + text.len() + 1));
            for line in s.lines().chain(text.lines()) {
                if !line.trim().is_empty() && !next.lines().any(|l| l == line) {
                    next.push_str(line);
                    next.push('\n');
                }
            }
            *s = next;
        });
    }
    pub async fn add_images(self, images: Vec<Vec<u8>>) {
        self.busy.set(true);
        let decoded = blocking(move || images.iter().map(|b| platform::files::decode_qr(b).map(Zeroizing::new)).collect::<Vec<_>>()).await;
        self.busy.set(false);
        let mut found = false;
        let mut error = None;
        for item in decoded.unwrap_or_default() {
            match item {
                Ok(text) => {
                    found = true;
                    self.append_scanned(&text);
                }
                Err(e) => error = Some(e),
            }
        }
        if !found {
            self.error.set(Some(error.unwrap_or(Error::Import)));
        }
    }
    /// Verifies the user before `kind`: with Touch ID set up, the system's Touch ID prompt at once (the key it releases is
    /// checked against the session), the master password dialog only if that does not verify; otherwise the master
    /// password dialog. Never the Mac login password: it proves nothing about this vault (SECURITY.md).
    pub fn reveal(self, kind: Auth) {
        self.auth_error.set(None);
        self.auth_password.set(Zeroizing::new(String::new()));
        let touch_id = self.touch_id_ready();
        self.auth_prompting.set(touch_id);
        self.auth.set(Some(kind));
        if touch_id {
            self.authorize_touch_id();
        }
    }
    /// Runs the operation the authentication dialog was opened for.
    pub fn authorize(self) {
        self.authorize_with(None)
    }
    /// Runs the action the verify dialog was opened for. With a Touch ID-released key, the key is checked against the
    /// session inside the same serialized operation, immediately before the action consumes the proof.
    fn authorize_with(self, key: Option<Zeroizing<Vec<u8>>>) {
        let Some(kind) = self.auth.get() else { return };
        let password = self.auth_password.get();
        self.auth_password.set(Zeroizing::new(String::new()));
        self.auth_error.set(None);
        let prove = move |s: &mut Session| -> Result<(), Error> {
            if let Some(k) = &key {
                s.prove_key(k)?;
            }
            Ok(())
        };
        match kind {
            Auth::Secret(id) => self.dispatch(true, move |s| {
                prove(s)?;
                Ok(Payload::Secret(s.reveal(id, &password, false)?))
            }),
            Auth::Qr(id) => self.dispatch(true, move |s| {
                prove(s)?;
                let (_, uri) = s.reveal_pair(id, &password)?;
                let image = Zeroizing::new(platform::files::qr_image(&uri)?);
                Ok(Payload::Qr(uri, image))
            }),
            Auth::Export => {
                let f = self.form.get();
                let ids: Vec<Uuid> = self.selected.get().into_iter().collect();
                self.dispatch(true, move |s| {
                    let n = ids.len();
                    prove(s)?;
                    let data = s.export_selected(&password, Some(&ids), &f.new_password, true)?;
                    Ok(Payload::Export(data, n))
                });
            }
            Auth::Reset => self.dispatch(true, move |s| {
                prove(s)?;
                s.reset(&password)?;
                Ok(Payload::Saved)
            }),
            Auth::DisableDelay => self.dispatch(true, move |s| {
                prove(s)?;
                s.set_failure_delay(false, &password)?;
                Ok(Payload::Verified)
            }),
            Auth::Copy(id) => {
                let clipboard = self.clipboard.get();
                let controller = self.controller.get();
                let epoch = controller.epoch();
                self.dispatch(true, move |s| {
                    prove(s)?;
                    let (code, ttl, issuer) = s.launcher_code_with_password(id, &password)?;
                    clipboard.copy(code, ttl, controller, epoch)?;
                    Ok(Payload::LauncherCopied(issuer))
                });
            }
        }
    }
    /// A launcher's copy that Touch ID did not prove (`crate::launcher`): unlocked, the master password dialog (Touch ID
    /// was just declined or is not set up); locked, the copy waits for the user to unlock (two minutes at most), which
    /// is the proof.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn launcher_copy_request(self, id: Uuid) {
        if self.unlocked() {
            self.auth_error.set(None);
            self.auth_password.set(Zeroizing::new(String::new()));
            self.auth_prompting.set(false);
            self.auth.set(Some(Auth::Copy(id)));
        } else {
            self.launcher_waiting.set(Some((id, std::time::Instant::now())));
        }
    }
    /// Runs a launcher's copy that waited for an unlock, once the vault is unlocked.
    pub fn launcher_copy_after_unlock(self) {
        let Some((id, since)) = self.launcher_waiting.get() else { return };
        if since.elapsed() > Duration::from_secs(120) {
            self.launcher_waiting.set(None);
            return;
        }
        if !self.unlocked() || self.busy.get() {
            return;
        }
        self.launcher_waiting.set(None);
        let clipboard = self.clipboard.get();
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.dispatch(true, move |s| {
            let (code, ttl, issuer) = s.launcher_code(id)?;
            clipboard.copy(code, ttl, controller, epoch)?;
            Ok(Payload::LauncherCopied(issuer))
        });
    }
    pub fn cancel_auth(self) {
        self.auth_prompting.set(false);
        self.auth.set(None);
        self.auth_error.set(None);
        self.auth_password.set(Zeroizing::new(String::new()));
    }
    pub fn change_password(self) {
        let f = self.form.get();
        let current = f.password.clone();
        self.confirm_fair(f.new_password.clone(), move |confirmed| {
            self.dispatch(true, move |s| {
                s.change_password(&current, &f.new_password, confirmed)?;
                Ok(Payload::PasswordChanged)
            });
        });
    }
    /// Restores an export. The session checks its password before the strength of the master password it would set, so
    /// a wrong export password is reported as such whichever master password is chosen; `confirmed` answers the
    /// fair-strength alert ([`Self::export_strength`]).
    pub fn restore_export(self, confirmed: bool) {
        #[cfg(target_os = "windows")]
        if self.preferences.with(|p| p.touch_id) {
            self.pending_hello.set(true);
        }
        let f = self.form.get();
        let bytes = self.file.get();
        let master = if self.use_export_password.get() { f.password.clone() } else { f.new_password.clone() };
        self.dispatch(true, move |session| {
            match session.restore_export(bytes.as_deref().ok_or(Error::Import)?, &f.password, &master, confirmed) {
                Ok(()) => Ok(Payload::Restored),
                Err(e @ (Error::Fair | Error::Weak)) => Ok(Payload::Strength(e)),
                Err(e) => Err(e),
            }
        });
    }
    /// The export opened, but the master password it would set is not strong enough. Fair: "Use Anyway" restores with
    /// it; "Choose Stronger Password" turns "Use as Master Password" off for a new one (or leaves the new one to
    /// change). Too weak (only the export password can be: new ones are checked as typed): a new one is needed.
    fn export_strength(self, e: Error) {
        if e == Error::Weak {
            self.use_export_password.set(false);
            self.error.set(Some(e));
            return;
        }
        let chosen = crate::alert::alert(self.label("Password Isn’t Strong Enough"))
            .description(self.label("A strong password is recommended. It keeps your data safer and makes it harder to crack."))
            .cancel("stronger", self.label("Choose Stronger Password"))
            .action("use", self.label("Use Anyway"))
            .default("stronger")
            .show();
        self.task(async move {
            match chosen.await {
                Some("use") => self.restore_export(true),
                _ => self.use_export_password.set(false),
            }
        });
    }
    pub fn restore_snapshot(self) {
        let p = self.form.with(|f| f.password.clone());
        self.form.update(|f| f.password = Zeroizing::new(String::new()));
        self.dispatch(true, move |s| {
            s.restore_snapshot(&p)?;
            Ok(Payload::Restored)
        });
    }
    /// Moves an account to Recently Deleted, at once: it can be recovered there for thirty days.
    pub fn delete_account(self, id: Uuid) {
        let issuer = self
            .projection
            .with(|p| p.rows.iter().find(|r| r.id == id).map(|r| r.issuer.clone()))
            .unwrap_or_else(|| self.detail.with(|d| d.as_ref().map(|d| d.issuer.clone())).unwrap_or_default());
        let in_sheet = self.sheet.get().is_some();
        self.dispatch(true, move |s| {
            s.delete_account(id)?;
            Ok(Payload::Deleted(id, issuer, in_sheet))
        });
    }
    /// Puts an account from Recently Deleted back.
    pub fn recover_account(self, id: Uuid) {
        let issuer = self.deleted_issuer(id);
        self.dispatch(true, move |s| {
            s.recover_account(id)?;
            Ok(Payload::Recovered(issuer))
        });
    }
    fn deleted_issuer(self, id: Uuid) -> String {
        self.projection.with(|p| p.deleted.iter().find(|r| r.id == id).map(|r| r.issuer.clone())).unwrap_or_default()
    }
    /// Deletes accounts in Recently Deleted for good (one, or all of them), after the user confirms.
    pub fn remove_deleted(self, id: Option<Uuid>) {
        let count = self.projection.with(|p| p.deleted_count);
        let dialog = match id {
            Some(id) => crate::alert::alert(self.fmt("Delete “{}” now?", &[&self.deleted_issuer(id)]))
                .description(self.label("You can’t undo this action."))
                .destructive("delete", self.label("Delete")),
            None => crate::alert::alert(self.label("Delete all accounts in Recently Deleted?"))
                .description(self.count("deleted-for-good", count))
                .destructive("delete", self.label("Delete All")),
        };
        let chosen = dialog.cancel("cancel", self.label("Cancel")).show();
        let epoch = self.controller.get().epoch();
        self.task(async move {
            if chosen.await == Some("delete") && self.controller.get().epoch() == epoch {
                self.dispatch(true, move |s| {
                    match id {
                        Some(id) => s.remove_deleted(Some(&[id]))?,
                        None => s.remove_deleted(None)?,
                    }
                    Ok(Payload::Silent)
                });
            }
        });
    }
    /// Key reminders (the main window): checked when the vault opens and then daily while it stays open; a pressed
    /// reminder shows its category.
    fn watch_key_reminders(self) {
        if self.surface != Surface::Main {
            return;
        }
        let was_unlocked = signal(false);
        effect(move || {
            let unlocked = self.unlocked();
            if untracked(|| was_unlocked.get()) != unlocked {
                was_unlocked.set(unlocked);
                if unlocked {
                    untracked(|| self.check_key_reminder());
                }
            }
        });
        set_interval(Duration::from_secs(24 * 60 * 60), move || self.check_key_reminder());
        self.task(async move {
            loop {
                if nsh_core::element::next_notification_press().await == KEY_REMINDER {
                    self.overdue_pending.set(true);
                    platform::open_main();
                    if self.show_overdue() {
                        self.refresh();
                    }
                }
            }
        });
    }
    /// Shows the key reminder when one is due on this device ([`Session::key_reminder`]), and the category of a reminder
    /// pressed while the vault was locked.
    fn check_key_reminder(self) {
        if !self.unlocked() {
            return;
        }
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.task(async move {
            let Ok(Ok(due)) = blocking(move || controller.run(epoch, |s| s.key_reminder())).await else { return };
            if self.show_overdue() {
                self.refresh();
            }
            if let Some(count) = due {
                self.show_key_reminder(count).await;
            }
        });
    }
    /// The system notification: how many accounts, never which. The permission is asked for the first time one is due.
    async fn show_key_reminder(self, count: usize) {
        use nsh_core::{
            element,
            notifications::{Notification, NotificationPermission},
        };
        let mut permission = element::notification_permission().await;
        if permission == NotificationPermission::Default {
            permission = element::request_notification_permission().await;
        }
        if permission != NotificationPermission::Granted {
            return;
        }
        let days = self.preferences.get_untracked().key_reminder_days.to_string();
        let body = self.count("key-reminder", count).replacen("{}", &days, 1);
        element::show_notification(Notification::new(KEY_REMINDER, self.label("Change your 2FA keys").to_string(), body)).await;
    }
    /// A category's name: the user's, or the key reminder's while it shows.
    pub fn category_name(self, id: Uuid) -> Option<SharedString> {
        if id == safay_app::core::reminder::CATEGORY_ID {
            return self.projection.with(|p| p.key_due > 0).then(|| self.label("Overdue"));
        }
        self.projection.with(|p| p.categories.iter().find(|c| c.id == id).map(|c| SharedString::from(c.name.clone())))
    }
    /// Selects the key reminder's category after the reminder was pressed, once the vault is open; `true` when it did
    /// (the next projection shows it, or All when the category is gone).
    fn show_overdue(self) -> bool {
        if !self.overdue_pending.get_untracked() || !self.unlocked() {
            return false;
        }
        self.overdue_pending.set(false);
        self.trash.set(false);
        self.category.set(Some(safay_app::core::reminder::CATEGORY_ID));
        true
    }
    /// Removes what has been in Recently Deleted for thirty days (the main window: on unlocking, then hourly).
    fn purge_deleted(self) {
        if self.surface != Surface::Main || !self.unlocked() {
            return;
        }
        self.dispatch(false, |s| {
            s.purge_deleted()?;
            Ok(Payload::Silent)
        });
    }
    pub fn membership(self, category: Uuid, account: Uuid, add: bool) {
        self.set_memberships(account, vec![(category, add)]);
    }
    /// Puts `account` in or takes it out of several categories at once: one operation, so none is dropped as busy.
    pub fn set_memberships(self, account: Uuid, changes: Vec<(Uuid, bool)>) {
        if changes.is_empty() {
            return;
        }
        self.dispatch(true, move |s| {
            for (category, add) in changes {
                s.membership(category, account, add)?;
            }
            Ok(Payload::Silent)
        });
    }
    pub fn commit_category(self) {
        let Some(edit) = self.editing.get() else { return };
        let name = edit.name.trim().to_owned();
        if name.is_empty() {
            self.editing.set(None);
            return;
        }
        self.dispatch(true, move |s| {
            s.category(edit.id, &name)?;
            if edit.id.is_none()
                && let Some(account) = edit.account
                && let Some(created) = s.projection("", None)?.categories.last().map(|c| c.id)
            {
                s.membership(created, account, true)?;
            }
            Ok(Payload::Created(edit.id.is_none() && edit.account.is_none() && edit.select))
        });
    }
    pub fn delete_category(self, id: Uuid) {
        let (name, count) =
            self.projection.with(|p| p.categories.iter().find(|c| c.id == id).map(|c| (c.name.clone(), c.count))).unwrap_or_default();
        let chosen = crate::alert::alert(self.fmt("Delete the category “{}”?", &[&name]))
            .description(if count == 0 { self.label("There are no accounts in it.") } else { self.count("category_kept", count) })
            .cancel("cancel", self.label("Cancel"))
            .destructive("delete", self.label("Delete Category"))
            .show();
        let epoch = self.controller.get().epoch();
        self.task(async move {
            if chosen.await == Some("delete") && self.controller.get().epoch() == epoch {
                if self.category.get() == Some(id) {
                    self.category.set(None);
                }
                self.dispatch(true, move |s| {
                    s.delete_category(id)?;
                    Ok(Payload::Silent)
                });
            }
        });
    }
    pub fn move_row(self, id: Uuid, direction: isize) {
        let rows = self.projection.get().rows;
        let Some(index) = rows.iter().position(|a| a.id == id) else { return };
        let next = (index as isize + direction).clamp(0, rows.len().saturating_sub(1) as isize);
        if next == index as isize {
            return;
        }
        let mut ids: Vec<_> = rows.iter().map(|a| a.id).collect();
        let moved = ids.remove(index);
        ids.insert(next as usize, moved);
        self.reorder_rows(ids);
    }
    /// Saves the shown rows' new order (a finished drag); during a search the hidden accounts keep their places. A search
    /// looks through every account, so its rows are ordered among all of them, not in the chosen category.
    pub fn reorder_rows(self, ids: Vec<Uuid>) {
        let category = if self.query.with(|q| q.trim().is_empty()) { self.category.get() } else { None };
        self.dispatch(true, move |s| {
            s.reorder(category, &ids)?;
            Ok(Payload::Silent)
        });
    }
    pub fn move_category(self, id: Uuid, delta: isize) {
        let mut ids: Vec<_> = self.projection.get().categories.iter().map(|c| c.id).collect();
        let Some(index) = ids.iter().position(|c| *c == id) else { return };
        let next = (index as isize + delta).clamp(0, ids.len().saturating_sub(1) as isize) as usize;
        if next == index {
            return;
        }
        let moved = ids.remove(index);
        ids.insert(next, moved);
        self.reorder_categories(ids);
    }
    /// Saves the categories' new order (a finished drag).
    pub fn reorder_categories(self, ids: Vec<Uuid>) {
        self.dispatch(true, move |s| {
            s.reorder_categories(&ids)?;
            Ok(Payload::Silent)
        });
    }
    fn apply_preferences(self, p: safay_app::preferences::Preferences) {
        use safay_app::preferences::{Appearance as A, Language as P};
        // Only what changed: every label reads the language, so setting it again would re-render the whole window.
        let previous = self.loaded_preferences.get().then(|| self.preferences.get());
        if previous != Some(p) {
            self.preferences.set(p);
        }
        self.loaded_preferences.set(true);
        if self.cards.get() != p.cards {
            self.cards.set(p.cards);
        }
        let language = match p.language {
            P::System => self.system_language,
            P::En => Language::En,
            P::Hans => Language::Hans,
            P::Hant => Language::Hant,
        };
        if self.language.get() != language {
            self.language.set(language);
        }
        if previous.is_none_or(|q| q.appearance != p.appearance) {
            set_color_scheme(match p.appearance {
                A::System => Appearance::System,
                A::Light => Appearance::Light,
                A::Dark => Appearance::Dark,
            });
        }
        // The real host (also `--preview`, whose data stays in memory) integrates with the system; NSH test runners don't.
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        if crate::hosted() && self.surface == Surface::Main {
            crate::desktop::apply(p, language);
        }
        // The login item's state is a query to the system: read it when the window first loads (the Settings window
        // loads each time it opens), not on every change; its own switch reads it again after changing it.
        if previous.is_none() && crate::hosted() && self.surface != Surface::Panel && platform::supports::LOGIN_ITEM {
            self.task(async move {
                let enabled = platform::launch_at_login().await;
                self.login_item.set(Some(enabled));
            });
        }
    }
    /// Settings take effect at once; the file is written in the background without blocking the window (no busy
    /// state). Only the newest choice is written, and a failed write puts back what is stored and reports it.
    pub fn update_preferences(self, update: impl FnOnce(&mut safay_app::preferences::Preferences) + Send + 'static) {
        let mut next = self.preferences.get();
        let before = (next.key_reminders, next.key_reminder_days);
        update(&mut next);
        if self.loaded_preferences.get() && next == self.preferences.get() {
            return;
        }
        let reminders_changed = before != (next.key_reminders, next.key_reminder_days);
        self.apply_preferences(next);
        let ticket = prefs::begin();
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.owner.get().run(|| {
            spawn(async move {
                let c2 = controller.clone();
                let written = blocking(move || {
                    // A newer choice is on its way: it writes instead.
                    if !prefs::is_latest(ticket) {
                        return Ok(());
                    }
                    c2.run(epoch, |s| s.set_preferences(next))
                })
                .await;
                prefs::finish();
                match written {
                    Ok(Ok(())) => {
                        // Other windows (the main window, the panel) pick the change up.
                        self.seen_revision.set(controller.revision() + 1);
                        controller.touch();
                        // The key reminder's category follows its settings.
                        if reminders_changed {
                            self.refresh();
                        }
                    }
                    Ok(Err(e)) => {
                        self.fail(e);
                        self.refresh();
                    }
                    Err(_) => {
                        self.fail(Error::Storage);
                        self.refresh();
                    }
                }
            })
        });
    }
    pub fn start(self) {
        self.check_biometrics();
        self.refresh();
        // Once there is a vault, first run is over: erasing it later ("Reset App") starts again at the welcome page,
        // not at the step that made it.
        effect(move || {
            if self.projection.with(|p| p.exists) && untracked(|| self.stage.get()) != Stage::Welcome {
                untracked(|| self.stage.set(Stage::Welcome));
            }
        });
        let listener = self.controller.get();
        self.task(async move {
            let mut seen = listener.epoch();
            loop {
                seen = listener.changed(seen).await;
                self.after_lock();
            }
        });
        let other = self.controller.get();
        self.task(async move {
            let mut seen = other.revision();
            loop {
                seen = other.revised(seen).await;
                // Our own operations already re-projected; refresh only for another window's change.
                if seen != self.seen_revision.get() {
                    self.refresh();
                }
            }
        });
        set_interval(Duration::from_secs(1), move || {
            self.refresh();
            self.refresh_updates();
            // iOS: another device changed the iCloud backup (silent push): sync now; while locked, the sync after
            // unlocking picks it up. (macOS's shell polls its own flag.)
            #[cfg(target_os = "ios")]
            if platform::ios::take_icloud_change() && self.icloud_linked() && self.unlocked() && !self.syncing.get() {
                self.sync_now(safay_app::sync::Source::Auto);
            }
        });
        self.refresh_updates();
        self.schedule_updates();
        // Recently Deleted: what has waited thirty days goes when the vault opens, then hourly; once it is empty, the
        // main window goes back to All.
        let was_unlocked = signal(false);
        effect(move || {
            let unlocked = self.unlocked();
            if untracked(|| was_unlocked.get()) != unlocked {
                was_unlocked.set(unlocked);
                if unlocked {
                    untracked(|| self.purge_deleted());
                }
            }
        });
        set_interval(Duration::from_secs(60 * 60), move || self.purge_deleted());
        self.watch_key_reminders();
        effect(move || {
            if self.trash.get() && self.ready.get() && self.projection.with(|p| p.unlocked && p.deleted_count == 0) {
                self.trash.set(false);
            }
        });
    }
    /// Mirrors the updater's phase (one updater per process; the main window and Settings both show it).
    pub fn refresh_updates(self) {
        if self.surface == Surface::Panel {
            return;
        }
        // In-memory previews have no updater; debug builds show the update window's simulated download there.
        let phase = if self.fixture { Self::preview_update_phase() } else { platform::update_phase() };
        if self.updates.get() != phase {
            self.updates.set(phase);
        }
    }
    fn preview_update_phase() -> Option<platform::updates::Phase> {
        #[cfg(debug_assertions)]
        return platform::updates::preview_phase();
        #[cfg(not(debug_assertions))]
        None
    }
    /// The main window of a build that updates itself: once its preferences are loaded, counts the launch, asks on the
    /// second launch whether to check automatically, and checks once a day when allowed.
    fn schedule_updates(self) {
        if self.surface != Surface::Main || self.fixture || !platform::updates_configured() {
            return;
        }
        let started = signal(false);
        effect(move || {
            if !self.loaded_preferences.get() || untracked(|| started.get()) {
                return;
            }
            started.set(true);
            untracked(|| {
                self.update_preferences(|p| p.launches = p.launches.saturating_add(1));
                set_timeout(Duration::from_secs(3), move || self.ask_about_updates());
                set_interval(Duration::from_secs(60 * 60), move || self.check_updates_if_due());
            });
        });
    }
    fn ask_about_updates(self) {
        let p = self.preferences.get();
        if p.update_checks.is_some() || p.launches < 2 {
            self.check_updates_if_due();
            return;
        }
        let chosen = crate::alert::alert(self.label("Check for updates automatically?"))
            .description(self.label("Safay can check for a new version once a day. You can change this in Settings."))
            .cancel("no", self.label("Don’t Check"))
            .action("yes", self.label("Check Automatically"))
            .show();
        self.task(async move {
            let yes = chosen.await == Some("yes");
            self.update_preferences(move |p| p.update_checks = Some(yes));
            if yes {
                self.check_updates(Check::Auto);
            }
        });
    }
    fn check_updates_if_due(self) {
        let p = self.preferences.get();
        let now = safay_app::sync::to_ms(std::time::SystemTime::now());
        if p.update_checks == Some(true) && now.saturating_sub(p.last_update_check_ms) >= 24 * 60 * 60 * 1000 {
            self.check_updates(Check::Auto);
        }
    }
    /// Checks for a newer version. By hand (`Manual`): the result is reported and a newer version offered,
    /// even one the user skipped. Automatic (once a day): a skipped version is ignored; a newer one downloads on its own
    /// when the user allowed it (it installs when Safay quits), else the update window offers it. A version downloaded
    /// earlier that hasn't installed yet, because Safay hasn't quit since, is offered again with "Install and Relaunch".
    /// A failed automatic check doesn't count as the day's: the hourly timer tries again.
    pub fn check_updates(self, by: Check) {
        let manual = by != Check::Auto;
        let Some(updater) = platform::updates::updater() else { return };
        self.task(async move {
            use platform::updates::Phase;
            let phase = blocking(move || updater.check()).await.unwrap_or(Phase::Failed(platform::updates::Failure::Network));
            self.refresh_updates();
            if !matches!(phase, Phase::Failed(_)) {
                let now = safay_app::sync::to_ms(std::time::SystemTime::now());
                self.update_preferences(move |p| p.last_update_check_ms = now);
            }
            let skipped = move |version: &str| !manual && crate::pages::update::is_skipped(version, self.preferences.get().skipped_update);
            match phase {
                Phase::Available { version, .. } if skipped(&version) => {}
                Phase::Available { .. } if !manual && self.preferences.get().update_downloads && !updater.read_only() => {
                    self.download_update(false)
                }
                Phase::Available { version, notes } => self.offer_update(version, notes),
                Phase::Ready { version } => self.offer_update(version, updater.offered_notes()),
                // The menus can ask while the main window is closed: the result shows as a desktop notice. Settings shows it
                // in its own row.
                Phase::UpToDate if manual && self.surface == Surface::Main => {
                    self.capture_notice(Tone::Success, self.label("Safay is up to date"))
                }
                Phase::Failed(f) if manual && self.surface == Surface::Main => {
                    self.capture_notice(Tone::Error, self.label(update_failure_key(f)))
                }
                _ => {}
            }
        });
    }
    /// Offers a newer version: the update window, with its notes (an alert where there is no desktop integration).
    /// Where Safay cannot replace itself, the offer is the download.
    pub fn offer_update(self, version: String, notes: Option<String>) {
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        if crate::desktop::installed() {
            crate::desktop::open_update(version, notes);
            return;
        }
        let mut dialog = crate::alert::alert(self.fmt("Safay {} is available", &[&version]));
        let read_only = platform::updates_read_only();
        // The notes, then why the offer is a download where it is one.
        let notes = notes.map(|n| crate::pages::update::notes_in(&n, self.language.get())).filter(|n| !n.is_empty());
        let reason = read_only.then(|| self.label(READ_ONLY_UPDATE).to_string());
        let description: Vec<String> = notes.into_iter().chain(reason).collect();
        if !description.is_empty() {
            dialog = dialog.description(description.join("\n\n"));
        }
        let action = self.label(if read_only { "Download" } else { "Download and Install" });
        let chosen = dialog.cancel("later", self.label("Later")).action("download", action).show();
        self.task(async move {
            if chosen.await == Some("download") {
                if read_only { self.open_update_download() } else { self.download_update(true) }
            }
        });
    }
    /// Where Safay cannot replace itself: opens the offered version's download in the browser.
    pub fn open_update_download(self) {
        if let Some(url) = platform::updates::updater().and_then(platform::updates::Updater::download_page) {
            drop(open_url(url));
        }
    }
    /// Downloads and verifies the offered version. `interactive`: then asks to restart now (it otherwise installs when
    /// the app quits).
    pub fn download_update(self, interactive: bool) {
        #[cfg(debug_assertions)]
        if platform::updates::updater().is_none() {
            if let Ok(version) = std::env::var("SAFAY_PREVIEW_UPDATE") {
                platform::updates::preview_download(version);
            }
            return;
        }
        let Some(updater) = platform::updates::updater() else { return };
        self.task(async move {
            let phase =
                blocking(move || updater.download()).await.unwrap_or(platform::updates::Phase::Failed(platform::updates::Failure::Network));
            self.refresh_updates();
            match phase {
                platform::updates::Phase::Ready { version } if interactive => {
                    let chosen = crate::alert::alert(self.fmt("Safay {} is ready to install", &[&version]))
                        .description(self.label("Restart now, or it installs when you quit Safay."))
                        .cancel("later", self.label("Later"))
                        .action("restart", self.label("Restart Now"))
                        .show();
                    if chosen.await == Some("restart") {
                        self.restart_to_update();
                    }
                }
                platform::updates::Phase::Failed(f) if interactive => {
                    self.show_toast(Tone::Error, self.label(update_failure_key(f)));
                }
                _ => {}
            }
        });
    }
    /// Locks the vault, swaps in the downloaded version and restarts into it; the old app stays if the swap fails.
    pub fn restart_to_update(self) {
        let Some(updater) = platform::updates::updater() else { return };
        self.controller.get().request_lock();
        self.task(async move {
            match blocking(move || updater.install()).await {
                Ok(Ok(())) => self.owner.get().run(nsh_core::element::desktop::restart),
                // The update window and Settings show the failure in their own text.
                _ => self.refresh_updates(),
            }
        });
    }
}
/// Why Safay offers a download instead of installing (`platform::updates_read_only`).
pub const READ_ONLY_UPDATE: &str = "Safay can’t replace itself where it’s installed. Download the new version and replace this copy, or update Safay the way you installed it.";
/// Who asked for an update check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    /// The daily check.
    Auto,
    /// The app menu, the menu bar icon's menu or Settings.
    Manual,
}
/// A fixture never opens the on-screen selection, except Windows's `--preview`: the way the app is tried on a Windows
/// machine, where the selection is Safay's own and takes no permission.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn preview_captures() -> bool {
    cfg!(target_os = "windows") && crate::hosted()
}
pub fn update_failure_key(f: crate::platform::updates::Failure) -> &'static str {
    use crate::platform::updates::Failure::*;
    match f {
        Network => "Can’t reach the update server. Check your internet connection.",
        Invalid => "The update couldn’t be verified, so it wasn’t installed.",
        Install => "The update couldn’t be installed. The current version is kept.",
    }
}
impl Store {
    /// Runs a sync operation off the UI thread, then re-projects every window.
    fn sync_job(
        self,
        op: impl FnOnce(&Controller, u64, &str) -> Result<(), safay_app::sync::SyncError> + Send + 'static,
        on_error: impl Fn(safay_app::sync::SyncError) + 'static,
    ) {
        if self.syncing.get() {
            return;
        }
        self.syncing.set(true);
        let controller = self.controller.get();
        let epoch = controller.epoch();
        let device = platform::device_name();
        self.task(async move {
            let c2 = controller.clone();
            let result = blocking(move || op(&c2, epoch, &device)).await;
            self.syncing.set(false);
            // Accounts a sync or restore brought in are never fetched.
            icons::rebaseline();
            controller.touch();
            match result {
                Ok(Err(e)) => on_error(e),
                Err(_) => on_error(safay_app::sync::SyncError::Storage),
                Ok(Ok(())) => {}
            }
            self.refresh();
        });
    }
    /// Uploads the changes that wait for approval (the location cannot check the write against the backup it replaces).
    pub fn approve_upload(self) {
        self.sync_job(safay_app::sync::replace, |_| {});
    }
    pub fn sync_now(self, source: safay_app::sync::Source) {
        self.sync_job(move |c, e, d| safay_app::sync::run(c, e, d, source).map(|_| ()), |_| {});
    }
    /// Picks a folder (iCloud Drive or a folder synced by another app) and links it after the read-only check.
    pub fn choose_folder(self) {
        if self.fixture {
            return;
        }
        self.task(async move {
            let Some(folder) =
                platform::files::choose_folder(self.label("Choose Folder").to_string(), self.label("Choose").to_string()).await
            else {
                return;
            };
            let path = safay_app::sync::FolderBackend::resolve(&folder);
            self.link(safay_app::sync::Location::Folder { path });
        });
    }
    /// Chooses iCloud: confirms this Mac is signed in and records the account, then links it like any other location
    /// (read-only check first: a backup this vault's key can't open is never overwritten).
    pub fn link_icloud(self) {
        // Fixtures have no CloudKit store unless a test installs the in-memory one.
        self.status.set(None);
        self.sync_job(
            |c, e, _| safay_app::sync::link(c, e, safay_app::icloud::location()?),
            move |e| self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
        );
        self.backup_page.set(BackupPage::Overview);
    }
    pub fn link(self, location: safay_app::sync::Location) {
        self.release_held();
        self.status.set(None);
        self.refused.set(None);
        let title = location.title();
        self.sync_job(
            move |c, e, _| {
                let credential = match &location {
                    safay_app::sync::Location::Cloud { credential, .. } => Some(credential.clone()),
                    _ => None,
                };
                let result = safay_app::sync::link(c, e, location);
                // A location that could not be linked keeps no stored sign-in.
                if result.is_err()
                    && let Some(credential) = credential
                {
                    safay_app::cloud::forget(&credential);
                }
                result
            },
            move |e| {
                // Too much to say in the footer's one line, and "the backup here" would read as the linked location's.
                if e == safay_app::sync::SyncError::Unreadable {
                    self.refused.set(Some(title.clone()));
                } else {
                    self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) }));
                }
            },
        );
        self.backup_page.set(BackupPage::Overview);
    }
    pub fn open_cloud_setup(self, provider: safay_app::cloud::Provider) {
        self.status.set(None);
        // The same server again while still signed in: back to its folders, where the user left them.
        let held = self.held.with(|h| h.as_ref().filter(|h| h.provider == provider).map(|h| h.form.clone()));
        match held {
            Some(form) => {
                self.cloud_form.set(form);
                self.folder_browser.update(|b| {
                    b.open = true;
                    b.working = false;
                    b.new_folder = None;
                    b.error = None;
                });
            }
            _ => {
                self.release_held();
                self.cloud_form.set(CloudForm::default());
            }
        }
        self.backup_page.set(BackupPage::Setup(provider));
    }
    /// Whether a server is signed in and its folders are waiting.
    fn held_open(self) -> bool {
        self.held.with(|h| h.is_some())
    }
    /// First run: the connection sheet for a cloud storage service, in restore mode.
    pub fn choose_restore_cloud(self, provider: safay_app::cloud::Provider) {
        if self.busy.get() {
            return;
        }
        self.reset_transient();
        self.cloud_restore.set(true);
        self.open_cloud_setup(provider);
        self.sheet.set(Some(Sheet::Backup));
        // Chosen again: WebDAV, Nextcloud and Synology show the form as submitted (Nextcloud's and Synology's Connect reuse
        // the sign-in); the other services, already signed in to Safay's app folder, look for the backup again straight
        // away.
        if let Some(form) = self.restore_sign_ins.with(|k| k.form(provider)).filter(|_| !self.held_open()) {
            self.cloud_form.set(form);
        }
        if !provider.has_server()
            && let Some(connection) = self.restore_sign_ins.with(|k| k.connection(provider))
        {
            self.cloud_form.update(|f| {
                f.working = true;
                f.checking = true;
            });
            let epoch = self.controller.get().epoch();
            self.task(async move {
                let result = blocking(move || safay_app::cloud::reconnect(&connection)).await;
                if self.controller.get().epoch() != epoch || !self.cloud_restore.get() {
                    return;
                }
                match result {
                    Ok(Ok(location)) => self.connected(location, None),
                    Ok(Err(e)) => {
                        if e == safay_app::sync::SyncError::SignIn {
                            self.restore_sign_ins.with(|k| k.invalid(provider));
                        }
                        self.cloud_form.update(|f| {
                            f.working = false;
                            f.checking = false;
                            f.error = Some(self.label(sync_error_key(e)));
                        });
                    }
                    Err(_) => self.cloud_form.update(|f| {
                        f.working = false;
                        f.checking = false;
                    }),
                }
            });
        }
    }
    /// Revokes the restore sign-ins nothing uses once the vault exists (`in_use`: the service it was restored from).
    fn release_restore_sign_ins(self, in_use: Option<safay_app::cloud::Provider>) {
        let unused = self.restore_sign_ins.with(|k| k.release(in_use));
        if !unused.is_empty() {
            self.task(async move {
                drop(blocking(move || unused.iter().for_each(|c| safay_app::cloud::revoke(c))).await);
            });
        }
    }
    /// A restore location's cloud sign-in leaves the credential store: kept in memory for choosing the service again,
    /// not revoked.
    async fn keep_restore_sign_in(self, location: &safay_app::sync::Location) {
        if let safay_app::sync::Location::Cloud { provider, credential, .. } = location {
            let (provider, credential) = (*provider, credential.clone());
            if let Ok(Some(connection)) = blocking(move || safay_app::cloud::take(&credential)).await {
                self.restore_sign_ins.with(|k| k.keep(provider, connection));
            }
        }
    }
    /// A connection is checked and stored: restoring looks for the backup there; otherwise the location is linked.
    /// `new_sign_in`: the form of a new sign-in (`Some(None)` for the services without one); `None` reuses a kept one.
    fn connected(self, location: safay_app::sync::Location, new_sign_in: Option<Option<CloudForm>>) {
        if !self.cloud_restore.get() {
            return self.link(location);
        }
        if let (Some(form), safay_app::sync::Location::Cloud { provider, .. }) = (new_sign_in, &location)
            && let Some(replaced) = self.restore_sign_ins.with(|k| k.signed_in(*provider, form))
        {
            self.task(async move {
                drop(blocking(move || safay_app::cloud::revoke(&replaced)).await);
            });
        }
        // The sheet stays on its third step ("Find your backup") until the location has been read.
        self.cloud_form.update(|f| {
            f.working = true;
            f.waiting = false;
            f.checking = true;
        });
        let name = match &location {
            safay_app::sync::Location::Cloud { provider, .. } => provider.name(),
            _ => "",
        };
        self.probe_restore(location, self.fmt("No secure Safay backup was found in {}.", &[name]));
    }
    /// Drops the found restore location; a cloud sign-in stored only for it leaves the store, kept in memory.
    pub fn discard_restore_location(self) {
        if let Some(location) = self.restore_location.get() {
            self.task(async move { self.keep_restore_sign_in(&location).await });
        }
        self.restore_location.set(None);
    }
    /// The user compared the fingerprint and trusts this certificate: connect again, trusting only it.
    pub fn trust_certificate(self, provider: safay_app::cloud::Provider, fingerprint: [u8; 32]) {
        self.cloud_form.update(|f| {
            f.trusted = Some(fingerprint);
            f.untrusted = None;
        });
        self.connect_cloud(provider);
    }
    pub fn decline_certificate(self) {
        self.cloud_form.update(|f| f.untrusted = None);
    }
    pub fn leave_cloud_setup(self) {
        platform::cancel_web_sign_in();
        self.cloud_attempt.update(|a| *a = a.wrapping_add(1));
        self.cloud_form.set(CloudForm::default());
        self.status.set(None);
        self.backup_page.set(BackupPage::Choose);
    }
    /// During first-run restore: the Nextcloud or Synology sign-in kept for the server, account, folder, certificate and
    /// consent in `form`.
    fn kept_sign_in(self, provider: safay_app::cloud::Provider, form: &CloudForm) -> Option<Zeroizing<Vec<u8>>> {
        if !self.cloud_restore.get() {
            return None;
        }
        self.restore_sign_ins.with(|k| {
            let kept = k.form(provider)?;
            let same = kept.address.trim() == form.address.trim()
                && kept.username.trim() == form.username.trim()
                && kept.trusted == form.trusted
                && kept.insecure == form.insecure;
            if same { k.connection(provider) } else { None }
        })
    }
    /// WebDAV: signs in with the address and credentials. Nextcloud: opens Login Flow v2 in the browser and polls until the
    /// user allows Safay (at most 20 minutes). Either way the top folder is listed, which checks the sign-in, and the user
    /// picks the backup's folder next ([`Self::open_folder`], [`Self::use_folder`]); nothing is stored before that.
    pub fn connect_cloud(self, provider: safay_app::cloud::Provider) {
        use safay_app::cloud::{self, AddressError, Provider};
        // Debug fixtures reach no server. A server named `self-signed.example.invalid` answers as one whose certificate the
        // system rejects, so tests and screenshots can show the certificate confirmation (synthetic fingerprint).
        #[cfg(debug_assertions)]
        if self.fixture && self.cloud_form.with(|f| f.address.contains("self-signed.example.invalid") && f.trusted.is_none()) {
            self.cloud_form.update(|f| f.untrusted = Some(std::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(11))));
            return;
        }
        if self.fixture || self.cloud_form.with(|f| f.working) {
            return;
        }
        if provider == Provider::Synology {
            return self.connect_synology();
        }
        let form = self.cloud_form.get();
        let endpoint = match cloud::endpoint(&form.address, form.insecure) {
            Ok(e) => e,
            Err(AddressError::NeedsInsecureConsent) => {
                self.cloud_form.update(|f| f.needs_consent = true);
                return;
            }
            Err(AddressError::Invalid) => {
                self.cloud_form.update(|f| f.error = Some(self.label("Enter a server address that starts with https:// or http://")));
                return;
            }
        };
        self.cloud_form.update(|f| {
            f.working = true;
            f.allowed = false;
            f.error = None;
        });
        let epoch = self.controller.get().epoch();
        self.cloud_attempt.update(|a| *a = a.wrapping_add(1));
        let attempt = self.cloud_attempt.get();
        // Not locked meanwhile, and the user has not left the setup (they may until the backup check).
        let current = move || self.controller.get().epoch() == epoch && self.cloud_attempt.get() == attempt;
        let trusted = form.trusted;
        // A certificate the system does not trust is offered for confirmation (once: a pinned one that changed is not).
        let fail = move |e: safay_app::sync::SyncError| {
            if !current() {
                return;
            }
            self.cloud_form.update(|f| {
                f.working = false;
                f.waiting = false;
                match e {
                    safay_app::sync::SyncError::CertificateUnverified(fingerprint) if f.trusted.is_none() => {
                        f.untrusted = Some(fingerprint);
                        f.error = None;
                    }
                    e => f.error = Some(self.label(sync_error_key(e))),
                }
            });
        };
        self.task(async move {
            // Signed in, the top folder listed (which checks the sign-in): the user picks the backup's folder next.
            let top = safay_app::cloudset::RemotePath::root;
            let list_top = move |mut c: safay_app::cloudset::Connection| cloud::list_folder(&mut c, &top()).map(|l| (c, l));
            let (signed, kept) = if provider == Provider::Webdav {
                let (username, password) = (form.username.trim().to_owned(), form.password.to_string());
                let signed = blocking(move || cloud::webdav(endpoint, username, password, trusted).and_then(list_top))
                    .await
                    .unwrap_or(Err(safay_app::sync::SyncError::Storage));
                (signed, false)
            } else if let Some(kept) = self.kept_sign_in(Provider::Nextcloud, &form) {
                // The same server as a sign-in kept during this restore: reuse it; a revoked one signs in anew. Safay is
                // already allowed, so the steps start at connecting to the account.
                self.cloud_form.update(|f| f.allowed = true);
                match blocking(move || cloud::held(&kept).and_then(list_top)).await.unwrap_or(Err(safay_app::sync::SyncError::Storage)) {
                    Err(safay_app::sync::SyncError::SignIn) => {
                        self.restore_sign_ins.with(|k| k.invalid(Provider::Nextcloud));
                        if !current() {
                            return;
                        }
                        self.cloud_form.update(|f| f.working = false);
                        return self.connect_cloud(provider);
                    }
                    signed => (signed, true),
                }
            } else {
                let server = endpoint.clone();
                let flow = match blocking(move || cloud::nextcloud_begin(&endpoint, trusted)).await {
                    Ok(Ok(flow)) => flow,
                    Ok(Err(e)) => return fail(e),
                    Err(_) => return fail(safay_app::sync::SyncError::Storage),
                };
                if !current() {
                    return;
                }
                drop(open_url(flow.login_url.clone()));
                self.cloud_form.update(|f| f.waiting = true);
                let started = std::time::Instant::now();
                let signed = loop {
                    drop(blocking(|| std::thread::sleep(Duration::from_secs(2))).await);
                    if !current() {
                        return;
                    }
                    if started.elapsed() > Duration::from_secs(20 * 60) {
                        self.cloud_form.update(|f| {
                            f.working = false;
                            f.waiting = false;
                            f.error = Some(self.label("Sign-in timed out. Try again"));
                        });
                        return;
                    }
                    let (poll, server) = (flow.poll.clone(), server.clone());
                    match blocking(move || cloud::nextcloud_poll(&server, &poll, trusted)).await {
                        Ok(Ok(Some(connection))) => {
                            self.cloud_form.update(|f| {
                                f.waiting = false;
                                f.allowed = true;
                            });
                            break blocking(move || list_top(connection)).await.unwrap_or(Err(safay_app::sync::SyncError::Storage));
                        }
                        Ok(Ok(None)) => {}
                        Ok(Err(e)) => return fail(e),
                        Err(_) => return fail(safay_app::sync::SyncError::Storage),
                    }
                };
                (signed, false)
            };
            match signed {
                Ok((connection, _)) if !current() => {
                    // Signed in after the user left or Safay locked: a new sign-in is signed out (Nextcloud's app password
                    // revoked); a kept one stays kept.
                    if !kept {
                        let bytes = connection.to_bytes();
                        drop(blocking(move || cloud::revoke(&bytes)).await);
                    }
                }
                Ok((connection, listing)) => self.hold(provider, connection, CloudForm { trusted, ..form }, kept, Some(listing)),
                Err(e) => fail(e),
            }
        });
    }
    /// Synology: finds the NAS (a QuickConnect ID is looked up, an address is used as typed) and signs in to it, with the
    /// verification code when one was entered; then the user picks the folder ([`Self::open_folder`],
    /// [`Self::use_folder`]). During first-run restore, a sign-in kept for the same NAS and account is reused:
    /// its folder is looked at again, with no new code.
    fn connect_synology(self) {
        use safay_app::cloud::{self, AddressError, Provider, SynologyAddress, SynologyLogin};
        use safay_app::cloudset::synology::quickconnect::Region;
        use safay_app::sync::SyncError;
        let form = self.cloud_form.get();
        let address = match cloud::synology_address(&form.address, form.insecure) {
            Ok(a) => a,
            Err(AddressError::NeedsInsecureConsent) => {
                self.cloud_form.update(|f| f.needs_consent = true);
                return;
            }
            Err(AddressError::Invalid) => {
                let error = self.label("Enter a QuickConnect ID, or an address that starts with https:// or http://");
                self.cloud_form.update(|f| f.error = Some(error));
                return;
            }
        };
        self.cloud_form.update(|f| {
            f.working = true;
            f.allowed = false;
            f.error = None;
        });
        let epoch = self.controller.get().epoch();
        self.cloud_attempt.update(|a| *a = a.wrapping_add(1));
        let attempt = self.cloud_attempt.get();
        let current = move || self.controller.get().epoch() == epoch && self.cloud_attempt.get() == attempt;
        // Mainland China has QuickConnect servers of its own; the other region is asked when the first can't be reached.
        let preferred = if self.language.get_untracked() == crate::i18n::Language::Hans { Region::ChinaMainland } else { Region::Global };
        let quickconnect = matches!(address, SynologyAddress::QuickConnect(..));
        let otp = form.otp.trim().to_owned();
        let had_code = !otp.is_empty();
        let fail = move |e: SyncError| {
            if !current() {
                return;
            }
            let found = self.cloud_form.with(|f| f.allowed);
            let message = match e {
                SyncError::CertificateUnverified(_) => None,
                SyncError::NoRemote if quickconnect && !found => Some("No Synology NAS uses this QuickConnect ID"),
                SyncError::Network if quickconnect && !found => {
                    Some("Can’t reach your NAS. Check that it’s on and connected to the internet")
                }
                SyncError::SignIn => Some("Incorrect username or password"),
                SyncError::Forbidden => Some("Your NAS denied access. Check that this account can use File Station"),
                SyncError::OtpRequired if !had_code => {
                    Some("This account uses two-step verification. Enter the code from your authenticator app")
                }
                SyncError::OtpRequired => Some("Incorrect verification code"),
                e => Some(sync_error_key(e)),
            };
            self.cloud_form.update(|f| {
                f.working = false;
                f.allowed = false;
                if let SyncError::CertificateUnverified(fingerprint) = e
                    && f.trusted.is_none()
                {
                    f.untrusted = Some(fingerprint);
                }
                // A code is good once.
                f.otp = Zeroizing::default();
                f.error = message.map(|m| self.label(m));
            });
        };
        self.task(async move {
            if let Some(kept) = self.kept_sign_in(Provider::Synology, &form) {
                self.cloud_form.update(|f| f.allowed = true);
                match blocking(move || cloud::reconnect(&kept)).await.unwrap_or(Err(SyncError::Storage)) {
                    Err(SyncError::SignIn) => {
                        self.restore_sign_ins.with(|k| k.invalid(Provider::Synology));
                        if !current() {
                            return;
                        }
                        self.cloud_form.update(|f| f.working = false);
                        return self.connect_synology();
                    }
                    Ok(location) => {
                        if !current() {
                            return self.keep_restore_sign_in(&location).await;
                        }
                        self.cloud_form.set(CloudForm::default());
                        return self.connected(location, None);
                    }
                    Err(e) => return fail(e),
                }
            }
            let found = match address {
                SynologyAddress::QuickConnect(id, region) => blocking(move || {
                    cloud::synology_find(&id, region.unwrap_or(preferred)).map(|(region, endpoint)| (endpoint, Some((id, region))))
                })
                .await
                .unwrap_or(Err(SyncError::Storage)),
                SynologyAddress::Direct(endpoint) => Ok((endpoint, None)),
            };
            let (endpoint, quickconnect) = match found {
                Ok(found) => found,
                Err(e) => return fail(e),
            };
            if !current() {
                return;
            }
            self.cloud_form.update(|f| f.allowed = true);
            let login = SynologyLogin {
                endpoint,
                quickconnect,
                username: form.username.trim().to_owned(),
                password: form.password.clone(),
                otp_code: (!otp.is_empty()).then(|| otp.clone()),
                trusted: form.trusted,
            };
            match blocking(move || cloud::synology_sign_in(login)).await.unwrap_or(Err(SyncError::Storage)) {
                Ok(connection) if current() => {
                    self.cloud_form.update(|f| f.otp = Zeroizing::default());
                    self.hold(Provider::Synology, connection, form.clone(), false, None);
                }
                // Signed in after the user left: signed out again.
                Ok(connection) => {
                    let bytes = connection.to_bytes();
                    drop(blocking(move || cloud::revoke(&bytes)).await);
                }
                Err(e) => fail(e),
            }
        });
    }
    /// Signed in to `provider`'s server: holds the sign-in and shows its top folder to pick the backup's folder in
    /// (`listing`: the top, already listed while checking the sign-in; `None` lists it now). `kept`: the sign-in was kept
    /// from earlier in this restore.
    fn hold(
        self,
        provider: safay_app::cloud::Provider,
        connection: safay_app::cloudset::Connection,
        form: CloudForm,
        kept: bool,
        listing: Option<safay_app::cloud::FolderListing>,
    ) {
        self.release_held();
        let shares = provider == safay_app::cloud::Provider::Synology;
        let top = SharedString::from(connection.host().to_owned());
        let form = CloudForm { otp: Zeroizing::default(), error: None, working: false, allowed: false, ..form };
        self.held.replace(Some(HeldSignIn { provider, connection, form, kept }));
        self.cloud_form.update(|f| {
            f.working = false;
            f.allowed = false;
            f.waiting = false;
        });
        let listed = listing.is_some();
        self.folder_browser.set(FolderBrowser { open: true, shares, top, listing, ..Default::default() });
        if !listed {
            self.load_folder(Vec::new());
        }
    }
    /// Lets go of the sign-in the user was picking a folder with, if any (signed out, unless kept from earlier in this
    /// restore), and closes the folder list.
    pub fn release_held(self) {
        self.folder_browser.set(FolderBrowser::default());
        self.held_generation.with(|g| *g = g.wrapping_add(1));
        if let Some(held) = self.held.replace(None)
            && !held.kept
        {
            let bytes = held.connection.to_bytes();
            self.task(async move { drop(blocking(move || safay_app::cloud::revoke(&bytes)).await) });
        }
    }
    /// Runs `work` on the sign-in held while picking a folder, off the main thread; the sign-in comes back with any
    /// renewed session. `None` when there is none, or it was let go meanwhile.
    async fn with_held<T: Send + 'static>(
        self,
        work: impl FnOnce(&mut safay_app::cloudset::Connection) -> T + Send + 'static,
    ) -> Option<T> {
        let mut connection = self.held.with(|h| h.as_ref().map(|h| h.connection.clone()))?;
        let generation = self.held_generation.with(|g| *g);
        let (connection, result) = blocking(move || {
            let result = work(&mut connection);
            (connection, result)
        })
        .await
        .ok()?;
        if self.held_generation.with(|g| *g) != generation {
            return None;
        }
        self.held.with(|h| {
            if let Some(held) = h.as_mut() {
                held.connection = connection;
            }
        });
        Some(result)
    }
    fn folder_path(path: &[String]) -> safay_app::cloudset::RemotePath {
        safay_app::cloudset::RemotePath::from_segments(path.iter().cloned()).unwrap_or_default()
    }
    /// Shows the folder at `path` (segments; empty for the top: a NAS's shared folders).
    fn load_folder(self, path: Vec<String>) {
        if self.folder_browser.with(|b| b.working) {
            return;
        }
        self.folder_browser.update(|b| {
            b.working = true;
            b.error = None;
            b.new_folder = None;
        });
        let folder = Self::folder_path(&path);
        self.task(async move {
            let Some(result) = self.with_held(move |c| safay_app::cloud::list_folder(c, &folder)).await else { return };
            self.folder_browser.update(|b| {
                b.working = false;
                match result {
                    Ok(listing) => {
                        b.path = path;
                        b.listing = Some(listing);
                    }
                    Err(e) => b.error = Some(self.label(sync_error_key(e))),
                }
            });
        });
    }
    pub fn open_folder(self, name: String) {
        let mut path = self.folder_browser.with(|b| b.path.clone());
        path.push(name);
        self.load_folder(path);
    }
    /// Up one folder; from the top, back to the sign-in form (letting the sign-in go), to use another account or server.
    pub fn folder_up(self) {
        if self.folder_browser.with(|b| b.at_top()) {
            return self.release_held();
        }
        let mut path = self.folder_browser.with(|b| b.path.clone());
        path.pop();
        self.load_folder(path);
    }
    /// Starts naming a new folder in the one shown: `Safay` unless that is taken.
    pub fn start_folder(self) {
        self.folder_browser.update(|b| {
            let taken = b.listing.as_ref().is_some_and(|l| l.folders.iter().any(|f| f == "Safay"));
            b.new_folder = Some(if taken { String::new() } else { "Safay".into() });
            b.error = None;
        });
    }
    /// Creates the folder being named and opens it.
    pub fn create_folder(self) {
        let Some(name) = self.folder_browser.with(|b| b.new_folder.clone()).map(|n| n.trim().to_owned()) else { return };
        let mut path = self.folder_browser.with(|b| b.path.clone());
        if name.is_empty() || self.folder_browser.with(|b| b.working || b.in_shares()) {
            return;
        }
        let Ok(folder) = Self::folder_path(&path).join(&name) else {
            self.folder_browser.update(|b| b.error = Some(self.label("This name can’t be used for a folder")));
            return;
        };
        self.folder_browser.update(|b| {
            b.working = true;
            b.error = None;
        });
        self.task(async move {
            let Some(result) = self.with_held(move |c| safay_app::cloud::create_folder(c, &folder)).await else { return };
            self.folder_browser.update(|b| b.working = false);
            match result {
                Ok(()) => {
                    path.push(name);
                    self.load_folder(path);
                }
                Err(e) => self.folder_browser.update(|b| b.error = Some(self.label(sync_error_key(e)))),
            }
        });
    }
    /// Uses the folder shown: the backup goes there (backing up: an empty folder or one with a Safay backup; restoring:
    /// one with a backup). The sign-in is stored for it, then the location is linked or read as for any service.
    pub fn use_folder(self) {
        let (path, usable) = self.folder_browser.with(|b| {
            let listing = b.listing.as_ref();
            let usable = !b.in_shares()
                && !b.working
                && listing.is_some_and(|l| if self.cloud_restore.get_untracked() { l.has_backup } else { l.usable() });
            (b.path.clone(), usable)
        });
        let Some(held) = self.held.with(|h| h.clone()).filter(|_| usable) else { return };
        let (connection, kept) = (held.connection, held.kept);
        self.folder_browser.update(|b| b.working = true);
        let folder = Self::folder_path(&path);
        let form = self.cloud_form.get();
        let attempt = self.cloud_attempt.get();
        let epoch = self.controller.get().epoch();
        self.task(async move {
            let result = blocking(move || safay_app::cloud::use_folder(connection, folder))
                .await
                .unwrap_or(Err(safay_app::sync::SyncError::Storage));
            if self.cloud_attempt.get() != attempt || self.controller.get().epoch() != epoch {
                // Used after the user left: a kept sign-in goes back to memory; a new one is signed out and removed.
                match result {
                    Ok(location) if kept => self.keep_restore_sign_in(&location).await,
                    Ok(safay_app::sync::Location::Cloud { credential, .. }) => {
                        drop(blocking(move || safay_app::cloud::forget(&credential)).await)
                    }
                    _ => {}
                }
                return;
            }
            match result {
                Ok(location) => {
                    // The stored sign-in carries the session on; the one held for browsing is just dropped.
                    self.held.replace(None);
                    self.held_generation.with(|g| *g = g.wrapping_add(1));
                    // The folders stay, "Choose" still turning, until the sheet goes: restoring, it reads the backup
                    // first, and the setup's form shown meanwhile would flash up between the folders and the next page.
                    // Linking lets them go itself (`release_held`), as does the next setup.
                    self.cloud_form.set(CloudForm::default());
                    let submitted = CloudForm {
                        address: form.address,
                        username: form.username,
                        password: form.password,
                        insecure: form.insecure,
                        trusted: form.trusted,
                        ..Default::default()
                    };
                    // A kept sign-in is no new one: the restore keeps reusing it.
                    self.connected(location, if kept { None } else { Some(Some(submitted)) });
                }
                Err(e) => self.folder_browser.update(|b| {
                    b.working = false;
                    b.error = Some(self.label(sync_error_key(e)));
                }),
            }
        });
    }
    /// Site icons (SECURITY.md, Network): on the main window only, new accounts and changed websites since the baseline
    /// are fetched, at most four websites at a time; locking or turning the setting off drops the queue.
    fn queue_site_icons(self) {
        if self.surface != Surface::Main || self.fixture {
            return;
        }
        if !self.unlocked() || !self.preferences.with(|p| p.site_icons) {
            icons::reset();
            return;
        }
        let wanted: Vec<(Uuid, String)> = self
            .projection
            .with(|p| p.rows.iter().filter(|r| r.icon.is_none()).filter_map(|r| r.website.clone().map(|w| (r.id, w))).collect());
        let all: Vec<(Uuid, String)> =
            self.projection.with(|p| p.rows.iter().filter_map(|r| r.website.clone().map(|w| (r.id, w))).collect());
        icons::offer(&all, &wanted);
        self.drain_site_icons();
    }
    fn drain_site_icons(self) {
        while let Some((id, website)) = icons::next() {
            let controller = self.controller.get();
            let epoch = controller.epoch();
            self.task(async move {
                let site = website.clone();
                let png = blocking(move || platform::site_icons::fetch(&site)).await.ok().flatten();
                icons::finished();
                if let Some(png) = png
                    && controller.epoch() == epoch
                {
                    let applied = blocking(move || controller.run(epoch, |s| s.apply_icon(id, &website, &png))).await;
                    if matches!(applied, Ok(Ok(true))) {
                        self.controller.get().touch();
                        self.refresh();
                    }
                }
                self.drain_site_icons();
            });
        }
    }
    /// Dropbox / OneDrive / Google Drive: sign in through `ASWebAuthenticationSession`, exchange the code (the core checks
    /// the callback and `state`), check and store the connection, then link it. The backup lives in Safay's app folder.
    pub fn connect_oauth(self, provider: safay_app::cloud::Provider) {
        if self.fixture || self.cloud_form.with(|f| f.working) {
            return;
        }
        let Some(mut client) = crate::pages::backup::oauth_client(provider) else { return };
        // A loopback redirect is configured without its port: take one for this sign-in.
        let loopback = if platform::loopback::is_loopback(&client.redirect_uri) {
            let Some(loopback) = platform::loopback::bind(&client.redirect_uri) else {
                self.cloud_form.update(|f| f.error = Some(self.label("Something went wrong while syncing")));
                return;
            };
            client.redirect_uri.clone_from(&loopback.redirect_uri);
            Some(loopback)
        } else {
            None
        };
        let authorization = match safay_app::cloud::oauth_begin(provider, safay_app::cloudset::AccessScope::AppFolder, client) {
            Ok(a) => std::sync::Arc::new(a),
            Err(e) => {
                self.cloud_form.update(|f| f.error = Some(self.label(sync_error_key(e))));
                return;
            }
        };
        let page = platform::loopback::page(&self.label("Signed in"), &self.label("You can close this tab and return to Safay."));
        self.cloud_form.update(|f| {
            f.working = true;
            f.waiting = true;
            f.error = None;
        });
        let epoch = self.controller.get().epoch();
        self.cloud_attempt.update(|a| *a = a.wrapping_add(1));
        let attempt = self.cloud_attempt.get();
        // Not locked meanwhile, and the user has not left the setup.
        let current = move || self.controller.get().epoch() == epoch && self.cloud_attempt.get() == attempt;
        self.task(async move {
            use platform::Signed;
            // Each sign-in starts in the task, under the window content's owner: what it spawns outlives the pressed
            // button.
            // Closed by the user, here or in the other app: back to the form, nothing stored.
            let back = move || {
                self.cloud_form.update(|f| {
                    f.working = false;
                    f.waiting = false;
                })
            };
            // Dropbox: its official app signs in where it is installed (Android, iOS), the browser elsewhere.
            let app = if platform::supports::DROPBOX_APP_SIGN_IN && provider == safay_app::cloud::Provider::Dropbox {
                platform::dropbox_app_sign_in(&authorization)
            } else {
                None
            };
            let result = if let Some(app) = app {
                let answer = blocking(move || app.recv().ok().flatten()).await.ok().flatten();
                if !current() {
                    return;
                }
                let Some(answer) = answer else { return back() };
                self.cloud_form.update(|f| f.waiting = false);
                blocking(move || safay_app::cloud::dropbox_app_complete(&authorization, answer)).await
            } else {
                let outcome = match loopback {
                    Some(loopback) => {
                        let waiting = authorization.clone();
                        platform::loopback_sign_in(authorization.url(), loopback, move |callback| waiting.accepts(callback), page)
                    }
                    None => platform::web_sign_in(authorization.url(), &authorization.callback_scheme()),
                };
                let signed = blocking(move || outcome.recv().unwrap_or(Signed::Failed)).await.unwrap_or(Signed::Failed);
                if !current() {
                    return;
                }
                let callback = match signed {
                    Signed::Callback(callback) => callback,
                    Signed::Closed => return back(),
                    Signed::Failed => {
                        return self.cloud_form.update(|f| {
                            f.working = false;
                            f.waiting = false;
                            f.error = Some(self.label("Something went wrong while syncing"));
                        });
                    }
                };
                self.cloud_form.update(|f| f.waiting = false);
                blocking(move || safay_app::cloud::oauth_complete(&authorization, &callback).map(Some)).await
            };
            if !current() {
                // Signed in after the user left or Safay locked: the sign-in stored for it is revoked and removed.
                if let Ok(Ok(Some(safay_app::sync::Location::Cloud { credential, .. }))) = result {
                    drop(blocking(move || safay_app::cloud::forget(&credential)).await);
                }
                return;
            }
            match result {
                Ok(Ok(Some(location))) => {
                    self.cloud_form.set(CloudForm::default());
                    self.connected(location, Some(None));
                }
                // Cancelled in the Dropbox app.
                Ok(Ok(None)) => back(),
                Ok(Err(e)) => self.cloud_form.update(|f| {
                    f.working = false;
                    f.error = Some(self.label(sync_error_key(e)));
                }),
                Err(_) => self.cloud_form.update(|f| f.working = false),
            }
        });
    }
    /// Whether iCloud is the backup location.
    pub fn icloud_linked(self) -> bool {
        self.projection.with(|p| matches!(p.sync.location, Some(safay_app::sync::Location::ICloud { .. })))
    }
    /// Subscribes to iCloud backup changes and registers for silent pushes (best effort: offline, it is
    /// tried again at the next launch). Only the main window does it.
    pub fn subscribe_icloud(self) {
        if self.surface != Surface::Main {
            return;
        }
        #[cfg(target_os = "macos")]
        if crate::hosted() {
            platform::macos::enable_remote_push();
        }
        #[cfg(target_os = "ios")]
        platform::ios::enable_remote_push();
        self.task(async move {
            drop(blocking(safay_app::icloud::subscribe).await);
        });
    }
    pub fn unsubscribe_icloud(self) {
        if self.surface != Surface::Main {
            return;
        }
        self.task(async move {
            drop(blocking(safay_app::icloud::unsubscribe).await);
        });
    }
    pub fn turn_off_sync(self) {
        let title = self.label("Turn off backup?");
        let icloud = self.icloud_linked();
        // iCloud offers to delete the backup too; elsewhere the stored backup is always kept.
        let chosen = if icloud {
            crate::alert::alert(title)
                .description(self.label(
                    "Deleting removes the encrypted backup from iCloud for all your devices. Devices that still use iCloud backup upload their copy again.",
                ))
                .cancel("cancel", self.label("Cancel"))
                .action("off", self.label("Turn Off and Keep Backup"))
                .destructive("delete", self.label("Turn Off and Delete iCloud Backup"))
                .show()
        } else {
            crate::alert::alert(title)
                .description(self.label("The backup already stored there is kept."))
                .cancel("cancel", self.label("Cancel"))
                .destructive("off", self.label("Turn Off"))
                .show()
        };
        self.task(async move {
            let action = chosen.await;
            if action == Some("delete") {
                self.turn_off_deleting_icloud_backup();
                return;
            }
            if action == Some("off") {
                // A cloud location's sign-in is revoked where possible and removed from the credential store.
                if let Some(safay_app::sync::Location::Cloud { credential, .. }) = self.projection.with(|p| p.sync.location.clone()) {
                    drop(blocking(move || safay_app::cloud::forget(&credential)).await);
                }
                self.dispatch(true, |s| {
                    s.sync_off()?;
                    Ok(Payload::Silent)
                });
            }
        });
    }
    /// Turns off sync and deletes the iCloud backup: waits for a running sync (so the backup is not uploaded again
    /// right after), deletes the backup in iCloud, then turns backup off. If deleting fails (offline, ...), backup stays on
    /// and the error shows.
    fn turn_off_deleting_icloud_backup(self) {
        self.status.set(None);
        self.task(async move {
            while self.syncing.get() {
                drop(blocking(|| std::thread::sleep(Duration::from_millis(100))).await);
            }
            match blocking(safay_app::icloud::delete_backup).await {
                Ok(Ok(())) => self.dispatch(true, |s| {
                    s.sync_off()?;
                    Ok(Payload::Silent)
                }),
                Ok(Err(e)) => self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
                Err(_) => self
                    .status
                    .set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(safay_app::sync::SyncError::Storage)) })),
            }
        });
    }
    pub fn load_review(self) {
        self.prefer_remote.set(BTreeSet::new());
        self.resolution.set(0);
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.task(async move {
            let review = blocking(move || controller.run(epoch, |s| s.conflict_review())).await;
            match review {
                Ok(Ok(r)) => self.review.set(Some(r)),
                _ => self
                    .status
                    .set(Some(Status { tone: Tone::Error, text: self.label("The backup can’t be compared right now. Try again.") })),
            }
        });
    }
    /// 0 merge both, 1 keep this device, 2 use the backup.
    pub fn resolve_conflict(self, choice: u8) {
        let prefer: std::collections::HashSet<Uuid> = self.prefer_remote.get().into_iter().collect();
        self.sync_job(
            move |c, e, d| match choice {
                0 => safay_app::sync::merge_both(c, e, d, prefer),
                1 => safay_app::sync::keep_local(c, e, d),
                _ => safay_app::sync::use_backup(c, e, d),
            },
            move |e| self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
        );
        self.review.set(None);
        self.backup_page.set(BackupPage::Overview);
    }
    pub fn restore_unreadable(self) {
        let password = self.form.with(|f| f.password.clone());
        self.form.update(|f| f.password = Zeroizing::new(String::new()));
        self.sync_job(
            move |c, e, _| safay_app::sync::restore_unreadable(c, e, &password),
            move |e| self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
        );
        self.backup_page.set(BackupPage::Overview);
    }
    /// First run: choose a backup folder; the backup is opened only after its password is entered.
    pub fn choose_restore_folder(self) {
        if self.fixture {
            return;
        }
        self.task(async move {
            let Some(folder) =
                platform::files::choose_folder(self.label("Choose Folder").to_string(), self.label("Choose").to_string()).await
            else {
                return;
            };
            let path = safay_app::sync::FolderBackend::resolve(&folder);
            self.probe_restore(safay_app::sync::Location::Folder { path }, self.label("No Safay backup was found in that folder."));
        });
    }
    /// First run from iCloud: confirms the account, then looks for the backup record (opened only after the password).
    pub fn choose_restore_icloud(self) {
        // Fixtures have no CloudKit store unless a test installs the in-memory one.
        self.busy.set(true);
        self.task(async move {
            let location = blocking(safay_app::icloud::location).await;
            self.busy.set(false);
            match location {
                Ok(Ok(location)) => self.probe_restore(location, self.fmt("No secure Safay backup was found in {}.", &["iCloud"])),
                Ok(Err(e)) => self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
                Err(_) => {}
            }
        });
    }
    /// Reads the location once: a backup there becomes the restore source; none, or an error, is reported.
    fn probe_restore(self, location: safay_app::sync::Location, missing: SharedString) {
        self.busy.set(true);
        self.task(async move {
            let probe = location.clone();
            let found = blocking(move || probe.backend().read().map(|r| r.is_some())).await;
            self.busy.set(false);
            // Opened from the connection sheet: it closes once the read is done; the result shows on the restore page.
            if self.cloud_restore.get() {
                self.cloud_restore.set(false);
                self.cloud_form.set(CloudForm::default());
                self.sheet.set(None);
            }
            // A cloud sign-in stored just for this restore leaves the store when there is nothing to restore from it; it is
            // kept in memory, so choosing the service again needs no new sign-in.
            if !matches!(found, Ok(Ok(true))) {
                self.keep_restore_sign_in(&location).await;
            }
            match found {
                Ok(Ok(true)) => {
                    self.error.set(None);
                    self.restore_location.set(Some(location));
                }
                Ok(Ok(false)) => self.status.set(Some(Status { tone: Tone::Error, text: missing })),
                Ok(Err(e)) => self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
                Err(_) => {}
            }
        });
    }
    pub fn restore_from_location(self) {
        let Some(folder) = self.restore_location.get() else { return };
        #[cfg(target_os = "windows")]
        if self.preferences.with(|p| p.touch_id) {
            self.pending_hello.set(true);
        }
        let password = self.form.with(|f| f.password.clone());
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.busy.set(true);
        self.task(async move {
            let c2 = controller.clone();
            let result = blocking(move || safay_app::sync::restore_first_run(&c2, epoch, folder, &password)).await;
            self.busy.set(false);
            match result {
                Ok(Ok(())) => {
                    let in_use = match &self.restore_location.get() {
                        Some(safay_app::sync::Location::Cloud { provider, .. }) => Some(*provider),
                        _ => None,
                    };
                    self.release_restore_sign_ins(in_use);
                    self.restore_location.set(None);
                    self.form.set(Form::fresh());
                    self.stage.set(Stage::Welcome);
                    controller.touch();
                }
                Ok(Err(e)) => self.status.set(Some(Status { tone: Tone::Error, text: self.label(sync_error_key(e)) })),
                Err(_) => {}
            }
            self.refresh();
        });
    }
}
impl Store {
    /// Touch ID can unlock right now: hardware, the preference, and a wrapped key.
    pub fn touch_id_ready(self) -> bool {
        self.biometrics.get() && self.preferences.with(|p| p.touch_id) && self.projection.with(|p| p.biometric)
    }
    /// Whether the biometric switch in Settings reads as on. On Windows, enrolling requires an interactive Hello prompt
    /// (not silent key wrapping), so the switch reflects whether a wrapped key is actually stored and usable.
    pub fn touch_id_switch_on(self) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.touch_id_ready()
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.biometrics.get() && self.preferences.with(|p| p.touch_id)
        }
    }
    /// Whether biometric key enrollment is currently in progress.
    pub fn biometric_busy(self) -> bool {
        self.wrapping.get()
    }
    pub fn check_biometrics(self) {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows"))]
        if crate::hosted() {
            self.biometrics.set(platform::biometric::available());
        }
    }
    /// Keeps a hardware-wrapped copy of the key while Touch ID is on (after unlock, creation, a password change).
    /// On Windows, wrapping requires an interactive Windows Hello prompt, so it runs only when explicitly requested
    /// (by turning the switch on in Settings, or once right after onboarding if the user opted in there).
    fn maybe_wrap_key(self) {
        #[cfg(target_os = "windows")]
        {
            if self.surface == Surface::Main
                && self.pending_hello.get()
                && self.biometrics.get()
                && self.projection.with(|p| p.unlocked && !p.biometric)
                && !self.wrapping.get()
            {
                self.pending_hello.set(false);
                self.enable_windows_hello();
            }
        }
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
        {
            let wanted = self.surface == Surface::Main
                && self.biometrics.get()
                && self.preferences.with(|p| p.touch_id)
                && self.projection.with(|p| p.unlocked && !p.biometric);
            if !wanted || self.wrapping.get() {
                return;
            }
            self.wrapping.set(true);
            let controller = self.controller.get();
            let epoch = controller.epoch();
            self.task(async move {
                let c = controller.clone();
                let saved = blocking(move || {
                    let key = c.run(epoch, |s| s.key_material())?;
                    let file = platform::biometric::seal(&key).map_err(|_| Error::Crypto)?;
                    c.run(epoch, |s| s.set_biometric(Some(&file)))
                })
                .await;
                self.wrapping.set(false);
                let _ = saved;
                self.refresh();
            });
        }
    }
    /// Windows: enrolls a new platform passkey and atomically writes `biometric-key.json` together with `touch_id = true`.
    /// Canceling, failing, or locking during the prompt leaves the switch off and discards any uncommitted passkey.
    #[cfg(target_os = "windows")]
    fn enable_windows_hello(self) {
        if !self.biometrics.get() || !self.projection.with(|p| p.unlocked) {
            return;
        }
        if self.wrapping.get() {
            platform::biometric::raise();
            return;
        }
        self.wrapping.set(true);
        let controller = self.controller.get();
        let epoch = controller.epoch();
        self.task(async move {
            enum Outcome {
                Saved,
                Prompt(platform::biometric::Failure),
                Stale,
            }
            let c = controller.clone();
            let outcome = blocking(move || {
                let Ok(key) = c.run(epoch, |s| s.key_material()) else {
                    return Outcome::Stale;
                };
                let file = match platform::biometric::seal(&key) {
                    Ok(file) => file,
                    Err(failure) => return Outcome::Prompt(failure),
                };
                let saved = c.run(epoch, |s| {
                    s.set_biometric(Some(&file))?;
                    let mut p = s.preferences();
                    p.touch_id = true;
                    s.set_preferences(p)?;
                    Ok(())
                });
                if saved.is_err() {
                    platform::biometric::discard(&file);
                    Outcome::Stale
                } else {
                    Outcome::Saved
                }
            })
            .await;
            self.wrapping.set(false);
            match outcome {
                Ok(Outcome::Saved) => self.refresh(),
                other => {
                    // Roll back any opted-in preference (for example from onboarding) if enrollment did not finish.
                    let rollback_epoch = controller.epoch();
                    if self.preferences.with(|p| p.touch_id) {
                        let c = controller.clone();
                        let _ = blocking(move || {
                            c.run(rollback_epoch, |s| {
                                let mut p = s.preferences();
                                if p.touch_id {
                                    p.touch_id = false;
                                    s.set_preferences(p)?;
                                }
                                Ok(())
                            })
                        })
                        .await;
                    }
                    if let Ok(Outcome::Prompt(failure)) = other
                        && self.unlocked()
                    {
                        use platform::biometric::Failure as F;
                        match failure {
                            F::Cancelled | F::Fallback => {}
                            F::Lockout => self.show_toast(Tone::Error, self.label("Windows Hello is locked; use master password")),
                            F::Unavailable => {
                                self.show_toast(Tone::Error, self.label("This PC doesn’t support Windows Hello or it’s unavailable"))
                            }
                            F::Failed | F::Stale => {
                                self.show_toast(Tone::Error, self.label("Windows Hello failed; try again or enter master password"))
                            }
                        }
                    }
                    self.refresh();
                }
            }
        });
    }
    /// Turning Touch ID off deletes the wrapped key in the same operation; turning it on wraps it again once unlocked.
    pub fn set_touch_id(self, on: bool) {
        #[cfg(target_os = "windows")]
        {
            if !self.projection.with(|p| p.exists) {
                self.pending_hello.set(on);
                self.dispatch(true, move |s| {
                    let mut p = s.preferences();
                    p.touch_id = on;
                    s.set_preferences(p)?;
                    Ok(Payload::Silent)
                });
                return;
            }
            if on {
                self.enable_windows_hello();
                return;
            }
            self.pending_hello.set(false);
            platform::biometric::cancel();
        }
        self.dispatch(true, move |s| {
            #[cfg(target_os = "windows")]
            if !on && let Ok(Some(file)) = s.biometric() {
                platform::biometric::discard(&file);
            }
            let mut p = s.preferences();
            p.touch_id = on;
            s.set_preferences(p)?;
            if !on {
                s.set_biometric(None)?;
            }
            Ok(Payload::Silent)
        });
    }
    /// Removes the wrapped key (Touch ID turned off, or the key went stale).
    #[cfg_attr(not(any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows")), allow(dead_code))]
    pub fn forget_biometric(self) {
        self.dispatch(true, |s| {
            #[cfg(target_os = "windows")]
            if let Ok(Some(file)) = s.biometric() {
                platform::biometric::discard(&file);
            }
            #[cfg(target_os = "windows")]
            {
                let mut p = s.preferences();
                if p.touch_id {
                    p.touch_id = false;
                    let _ = s.set_preferences(p);
                }
            }
            s.set_biometric(None)?;
            Ok(Payload::Silent)
        });
    }
    /// Asks for Touch ID; `then` gets the released key. Otherwise `otherwise(cancelled)` runs, after any message:
    /// `cancelled` when the user, the app or the system cancelled the prompt (nothing is shown then), not for
    /// "Use Password…", a failure, a lockout or a stale key (which is deleted).
    /// `in_place`: the finger goes on that Touch ID view (macOS: `biometric::in_place`), with no system prompt.
    fn with_touch_id(
        self,
        reason: &'static str,
        in_place: Option<u64>,
        then: impl FnOnce(Zeroizing<Vec<u8>>) + 'static,
        otherwise: impl FnOnce(bool) + 'static,
    ) {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows"))]
        {
            // Only macOS has the in-place view.
            #[cfg(not(target_os = "macos"))]
            let _ = in_place;
            let tracks_prompt = in_place.is_none();
            if tracks_prompt && self.biometric_prompting.get() {
                #[cfg(target_os = "windows")]
                platform::biometric::raise();
                return;
            }
            if tracks_prompt {
                self.biometric_prompting.set(true);
            }
            let controller = self.controller.get();
            let epoch = controller.epoch();
            // Android's prompt shows the reason as its title, and its other button hands over to the master password.
            let android = cfg!(target_os = "android");
            let reason = if android {
                let text = self.label(reason).to_string();
                let mut letters = text.chars();
                letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
            } else {
                self.label(reason).to_string()
            };
            let cancel = self.label(if android { "Use Master Password" } else { "Cancel" }).to_string();
            // Windows: Hello's prompt takes the keyboard, and the tray panel that asked would close on losing it, before
            // the answer comes. It stays open as it does for its menus.
            #[cfg(target_os = "windows")]
            let panel = self.surface == Surface::Panel;
            #[cfg(target_os = "windows")]
            if panel {
                crate::desktop::menu_open(true);
            }
            self.task(async move {
                let c = controller.clone();
                let result = blocking(move || {
                    let file = c.run(epoch, |s| s.biometric()).ok().flatten();
                    let file = file.ok_or(platform::biometric::Failure::Stale)?;
                    #[cfg(target_os = "macos")]
                    if let Some(view) = in_place {
                        return platform::biometric::open_in_place(view, &file, &reason);
                    }
                    platform::biometric::open(&file, &reason, &cancel)
                })
                .await;
                if tracks_prompt {
                    self.biometric_prompting.set(false);
                }
                #[cfg(target_os = "windows")]
                if panel {
                    crate::desktop::menu_open(false);
                }
                use platform::biometric::Failure as F;
                let key = match result {
                    Ok(Ok(key)) => return then(key),
                    Ok(Err(e)) => Some(e),
                    Err(_) => None,
                };
                match key {
                    Some(F::Cancelled) => return otherwise(true),
                    Some(F::Fallback) | None => {}
                    Some(F::Stale) => {
                        self.forget_biometric();
                        self.fail(Error::StaleKey);
                    }
                    Some(e) => {
                        // Phones and tablets: the wording of a device, not of a Mac.
                        let android = cfg!(any(target_os = "android", target_os = "ios"));
                        let hello = cfg!(target_os = "windows");
                        let text = self.label(match (e, android, hello) {
                            (F::Lockout, false, true) => "Windows Hello is locked; use master password",
                            (F::Unavailable, false, true) => "This PC doesn’t support Windows Hello or it’s unavailable",
                            (_, false, true) => "Windows Hello failed; try again or enter master password",
                            (F::Lockout, false, false) => "Touch ID is locked; use master password",
                            (F::Unavailable, false, false) => "This Mac doesn’t support Touch ID or it’s unavailable",
                            (_, false, false) => "Touch ID failed; try again or enter master password",
                            (F::Lockout, true, _) => "Biometric unlock is locked; use your master password",
                            (F::Unavailable, true, _) => "Biometric unlock isn’t available on this device",
                            (_, true, _) => "Biometric unlock failed; try again or enter your master password",
                        });
                        if self.auth.get().is_some() {
                            self.auth_error.set(None);
                        }
                        self.status.set(Some(Status { tone: Tone::Error, text }));
                    }
                }
                otherwise(false);
            });
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android", target_os = "windows")))]
        {
            let _ = (reason, in_place, then);
            otherwise(false);
        }
    }
    pub fn unlock_touch_id(self) {
        self.status.set(None);
        self.with_touch_id(
            "unlock Safay",
            None,
            move |key| {
                self.dispatch(true, move |s| {
                    s.unlock_with_key(&key)?;
                    Ok(Payload::Silent)
                })
            },
            |_| {},
        );
    }
    /// The lock screen's unlock on macOS: waits for a finger on its Touch ID view `view`, without the system's prompt.
    /// `ended` runs once the wait is over (unlocked, failed, or cancelled as the view went).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn unlock_touch_id_in_place(self, view: u64, ended: impl Fn() + 'static) {
        let ended = std::rc::Rc::new(ended);
        let unlocked = ended.clone();
        self.with_touch_id(
            "unlock Safay",
            Some(view),
            move |key| {
                unlocked();
                self.status.set(None);
                self.dispatch(true, move |s| {
                    s.unlock_with_key(&key)?;
                    Ok(Payload::Silent)
                })
            },
            move |_| ended(),
        );
    }
    /// The verify dialog's Touch ID path: the released key must match this session's before the action runs.
    pub fn authorize_touch_id(self) {
        let reason = match self.auth.get() {
            Some(Auth::Secret(_)) => "reveal the account secret",
            Some(Auth::Qr(_)) => "show the account QR code",
            _ => "confirm it’s you",
        };
        self.with_touch_id(
            reason,
            None,
            // The dialog stays hidden while the proved action runs: it shows only if the action fails (`fail`).
            move |key| self.authorize_with(Some(key)),
            move |cancelled| {
                // Cancelling the prompt that came first cancels the action; cancelling one asked
                // for from the dialog's Touch ID button leaves the dialog. "Use Password…" and failures go to the
                // master password dialog.
                if cancelled && self.auth_prompting.get() {
                    self.cancel_auth();
                } else {
                    self.auth_prompting.set(false);
                }
            },
        );
    }
}
pub fn sync_error_key(e: safay_app::sync::SyncError) -> &'static str {
    use safay_app::sync::SyncError::*;
    match e {
        FolderUnavailable => "Can’t access the sync folder. Choose it again.",
        Corrupt => "The backup file format is invalid.",
        NoRemote => "No Safay backup was found in that folder.",
        Unreadable => {
            "The backup here can’t be opened with this vault’s key. It belongs to another vault, or its master password was changed on another device."
        }
        RemoteChanged => "The backup changed during the sync. Try again.",
        ManualWriteRequired => "Waiting for your approval",
        CommitUnconfirmed => "The upload could not be confirmed. Check the backup before retrying.",
        NoLocal => "No local encrypted vault available to sync.",
        Locked => "Unlock Safay to continue.",
        TooLarge => "The file exceeds the size or image limit.",
        Storage => "The change couldn’t be saved. Your previous vault is kept.",
        Credentials => "Safay couldn’t save the sign-in on this device. Try again.",
        Password => "Incorrect master password",
        Network => "Can’t reach the server. Check the address and your network connection",
        Certificate => "The server’s certificate isn’t trusted",
        CertificateUnverified(_) => "The server’s certificate can’t be verified",
        CertificateChanged => "The server’s certificate has changed. Set up this location again to check the new certificate",
        SignIn => "Sign in again to keep syncing",
        OtpRequired => "Enter the verification code from your authenticator app",
        Forbidden => "The server denied access to this folder",
        Quota => "Not enough storage space on the server",
        RateLimited => "The server is busy. Try again later",
        Server(_) => "Something went wrong while syncing",
        Protocol => "Couldn’t read the server’s response",
        ICloud(e) => {
            use safay_app::icloud::ICloudError as I;
            match e {
                I::NotSignedIn => "Sign in to iCloud on this device to use iCloud backup.",
                I::Restricted => "iCloud is restricted on this device, for example by Screen Time or device management.",
                I::TemporarilyUnavailable => "iCloud is temporarily unavailable. Try again later.",
                I::AccountChanged => "The iCloud account on this device changed. Choose iCloud again to back up to the new account.",
                I::Offline => "Can’t reach iCloud. Check your internet connection.",
                I::QuotaExceeded => "Your iCloud storage is full.",
                I::Busy => "iCloud is busy. Safay will try again later.",
                I::NotEntitled => "This build of Safay can’t use iCloud.",
                I::Service => "Something went wrong while syncing",
            }
        }
    }
}
impl Form {
    pub fn fresh() -> Self {
        Self { digits: 6, period: 30, ..Default::default() }
    }
}

/// The process's one site icon queue (only the main window uses it).
mod icons {
    use safay_app::Uuid;
    use std::{
        collections::{HashSet, VecDeque},
        sync::Mutex,
    };
    #[derive(Default)]
    struct Queue {
        /// (account, website) pairs already handled or present at the baseline.
        seen: HashSet<(Uuid, String)>,
        baselined: bool,
        pending: VecDeque<(Uuid, String)>,
        running: u32,
    }
    static QUEUE: Mutex<Option<Queue>> = Mutex::new(None);
    fn with<R>(f: impl FnOnce(&mut Queue) -> R) -> R {
        let mut guard = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        f(guard.get_or_insert_with(Queue::default))
    }
    pub fn reset() {
        with(|q| *q = Queue { running: q.running, ..Default::default() });
    }
    /// The next projection becomes the baseline again (after a sync or restore).
    pub fn rebaseline() {
        with(|q| {
            q.baselined = false;
            q.pending.clear();
        });
    }
    /// `all`: every account with a website; `wanted`: those still without an icon.
    pub fn offer(all: &[(Uuid, String)], wanted: &[(Uuid, String)]) {
        with(|q| {
            if !q.baselined {
                q.seen.extend(all.iter().cloned());
                q.baselined = true;
                return;
            }
            for item in wanted {
                if q.seen.insert(item.clone()) {
                    q.pending.push_back(item.clone());
                }
            }
        });
    }
    pub fn next() -> Option<(Uuid, String)> {
        with(|q| {
            if q.running >= safay_app::core::site_icon::MAX_CONCURRENT_HOSTS {
                return None;
            }
            let item = q.pending.pop_front()?;
            q.running += 1;
            Some(item)
        })
    }
    pub fn finished() {
        with(|q| q.running = q.running.saturating_sub(1));
    }
}

/// Settings writes in flight, process-wide (all windows share one preferences file).
mod prefs {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LATEST: AtomicU64 = AtomicU64::new(0);
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static FINISHED: AtomicU64 = AtomicU64::new(0);
    /// A write starts; returns its ticket.
    pub fn begin() -> u64 {
        PENDING.fetch_add(1, Ordering::SeqCst);
        LATEST.fetch_add(1, Ordering::SeqCst) + 1
    }
    pub fn is_latest(ticket: u64) -> bool {
        LATEST.load(Ordering::SeqCst) == ticket
    }
    pub fn finish() {
        FINISHED.fetch_add(1, Ordering::SeqCst);
        PENDING.fetch_sub(1, Ordering::SeqCst);
    }
    /// Taken when a projection starts.
    pub fn generation() -> u64 {
        LATEST.load(Ordering::SeqCst) + FINISHED.load(Ordering::SeqCst)
    }
    /// The projection started with `generation` reflects every settings write: none pending, none since.
    pub fn settled(generation: u64) -> bool {
        PENDING.load(Ordering::SeqCst) == 0 && self::generation() == generation
    }
}
