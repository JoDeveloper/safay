//! The phone and tablet interface: one job per screen, all starting from the list. It shares the store, the vault and
//! the sync with the desktop interface and has its own pages and controls (`ui`), drawn with `theme-mobile.json`.
mod add;
mod backup;
mod categories;
mod detail;
mod dialogs;
mod home;
mod lock;
mod menus;
mod onboarding;
mod scan;
mod settings;
pub mod ui;

use crate::{components::tok, store::Store};
use nsh_base::theme;
use nsh_core::prelude::*;
use safay_app::controller::Controller;
use std::sync::Arc;

/// A page over the list.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// "Scan QR Code": the camera.
    Scan,
    /// "Enter Setup Key".
    Manual,
    /// "Manage Categories".
    Categories,
    Settings,
    /// "Recently Deleted", from settings.
    Deleted,
    /// "Add Account": what a scan, a photo or pasted links hold, before it is added.
    Review,
    /// "Resolve Conflict", from the backup card in settings.
    Conflict,
    /// "Change Master Password", from settings.
    ChangePassword,
    /// "Export Encrypted Backup", from settings.
    Export,
    /// "Choose Location": where the backup is kept, from the backup card in settings.
    Location,
}
/// A dialog of settings or of the add menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    AutoLock,
    KeyReminder,
    Language,
    BackupPassword,
}

/// What the pages of one window share beside the store.
#[derive(Clone, Copy)]
pub struct Nav {
    pub page: Signal<Option<Page>>,
    /// The add menu over the list is open.
    pub adding: Signal<bool>,
    /// The search field is open.
    pub searching: Signal<bool>,
    pub search_field: ElementRef,
    /// The letter the list is narrowed to, from its index: only the accounts filed under it show.
    pub letter: Signal<Option<char>>,
    /// The list's overflow menu is open.
    pub menu: Signal<bool>,
    /// The account whose menu is open, and where it was pressed.
    pub context: Signal<Option<(safay_app::Uuid, Point<Points>)>>,
    /// The account "Add to" is choosing categories for.
    pub add_to: Signal<Option<safay_app::Uuid>>,
    pub dialog: Signal<Option<Dialog>>,
    /// The master password of a backup this vault cannot open is asked for.
    pub restoring: Signal<bool>,
    /// "Manage Categories" is in its edit mode (iOS): each row shows its delete control.
    pub editing: Signal<bool>,
    /// The pages under the one showing, the list excepted.
    pub stack: Signal<Vec<Page>>,
    /// iOS: the list is being reordered: its rows show their drag handles and press nothing else.
    pub reordering: Signal<bool>,
}
impl Nav {
    pub fn push(self, page: Page) {
        self.adding.set(false);
        self.menu.set(false);
        self.context.set(None);
        // One change of the routes: the stack and the page apart would show the native stack a route that is neither
        // the old nor the new (`routes`), and it would push and pop pages for it.
        batch(|| {
            if let Some(under) = self.page.get_untracked() {
                self.stack.update(|st| st.push(under));
            }
            self.page.set(Some(page));
        });
    }
    /// The back the user asks for with a page's back button. iOS's navigation stack animates it.
    pub fn pop(self) {
        self.back();
    }
    /// The pages over the list, bottom to top.
    fn routes(self) -> Vec<Page> {
        let mut routes = self.stack.get();
        routes.extend(self.page.get());
        routes
    }
    /// Keeps the first `depth` pages over the list: the system's back (its button, the swipe) popped the rest.
    fn truncate(self, depth: usize) {
        let mut routes = self.routes();
        if routes.len() <= depth {
            return;
        }
        dismiss_keyboard();
        routes.truncate(depth);
        let page = routes.pop();
        // One change: set apart, the page left would show for a moment as the bottom route, and the page under it
        // would be pushed again.
        batch(|| {
            self.stack.set(routes);
            self.page.set(page);
        });
    }
    /// Closes the search field: its text goes, and the keyboard with it.
    pub fn close_search(self) {
        self.search_field.blur();
        dismiss_keyboard();
        self.searching.set(false);
    }
    /// Back to the list, whatever is over it.
    pub fn home(self) {
        dismiss_keyboard();
        batch(|| {
            self.stack.set(Vec::new());
            self.page.set(None);
        });
    }
    /// One step back; false when the list itself is showing. A page over the list goes first: what is open on the list
    /// (its menus, the search, a letter) stays for when it shows again.
    pub fn back(self) -> bool {
        if self.page.get_untracked().is_some() {
            dismiss_keyboard();
            let mut stack = self.stack.get_untracked();
            let under = stack.pop();
            batch(|| {
                self.stack.set(stack);
                self.page.set(under);
            });
        } else if self.context.get_untracked().is_some() {
            self.context.set(None);
        } else if self.menu.get_untracked() {
            self.menu.set(false);
        } else if self.adding.get_untracked() {
            self.adding.set(false);
        } else if self.searching.get_untracked() {
            self.close_search();
        } else if self.letter.get_untracked().is_some() {
            self.letter.set(None);
        } else {
            return false;
        }
        true
    }
}

pub fn root(controller: Arc<Controller>, fixture: bool) -> impl IntoElement {
    // iOS takes the system's colors; Android (and a desktop showing this interface) Safay's Material ones.
    let palette = if ui::IOS { include_str!("../../theme-ios.json") } else { include_str!("../../theme-mobile.json") };
    set_tokens(nsh_base::Theme::from_json(palette).expect("bundled theme").into_tokens());
    let s = Store::new(controller, fixture, crate::store::Surface::Main);
    effect(move || untracked(|| s.start()));
    let nav = Nav {
        page: signal(None),
        adding: signal(false),
        searching: signal(false),
        search_field: element_ref(),
        letter: signal(None),
        menu: signal(false),
        context: signal(None),
        add_to: signal(None),
        dialog: signal(None),
        stack: signal(Vec::new()),
        reordering: signal(false),
        restoring: signal(false),
        editing: signal(false),
    };
    // Locking leaves no page over the list for the next unlock.
    effect(move || {
        if !s.unlocked() {
            nav.home();
            nav.adding.set(false);
            nav.searching.set(false);
            nav.letter.set(None);
            nav.menu.set(false);
            nav.context.set(None);
            nav.add_to.set(None);
            nav.dialog.set(None);
            nav.restoring.set(false);
            nav.reordering.set(false);
            nav.editing.set(false);
        }
    });
    // A backup file was chosen: one that needs no password is imported at once, another asks for its password.
    effect(move || {
        if !s.has_file() || !s.unlocked() {
            return;
        }
        untracked(|| match s.file_kind.get() {
            safay_app::core::import::FileKind::Encrypted => nav.dialog.set(Some(Dialog::BackupPassword)),
            safay_app::core::import::FileKind::Unsupported => {
                s.remove_file();
                s.show_toast(crate::store::Tone::Error, s.label("Not a supported backup file"));
            }
            _ => s.import_file(),
        });
    });
    // The file's password is asked only while there is a file: an import that worked lets it go (with the sheet it
    // closes), and so does "Cancel".
    effect(move || {
        if !s.has_file() && untracked(|| nav.dialog.get()) == Some(Dialog::BackupPassword) {
            untracked(|| nav.dialog.set(None));
        }
    });
    // Leaving "Add Account" by any way (its back button, the back key, locking) leaves what it held: the review below
    // would otherwise open again at the next refresh.
    let reviewed = stored(false);
    effect(move || {
        let reviewing = nav.page.get() == Some(Page::Review);
        if reviewed.replace(reviewing) && !reviewing {
            untracked(|| s.scanned.set(Default::default()));
        }
    });
    // What the store reports in `status` shows in the restore dialog and on the conflict page; anywhere else on the
    // unlocked phone it has no place of its own: a toast.
    effect(move || {
        let Some(status) = s.status.get() else { return };
        if !s.unlocked() || untracked(|| nav.restoring.get() || nav.page.get() == Some(Page::Conflict)) {
            return;
        }
        untracked(|| {
            s.status.set(None);
            s.show_toast(status.tone, status.text);
        });
    });
    // Codes read from photos or the camera wait in the scanned list: they are reviewed before they are added.
    effect(move || {
        if s.unlocked() && !s.scanned.with(|t| t.trim().is_empty()) && untracked(|| nav.page.get() != Some(Page::Review)) {
            untracked(|| nav.push(Page::Review));
        }
    });
    // The unlocked vault stays out of screenshots, recordings and the recent apps' pictures, except in development
    // packages (`scripts/android.py` marks them; `nsh package` builds the crate without debug assertions).
    #[cfg(target_os = "android")]
    effect(move || {
        let unlocked = s.unlocked();
        if option_env!("SAFAY_ALLOW_SCREENSHOTS").is_none() {
            crate::platform::android::set_secure(unlocked);
        }
    });
    // iOS covers the open vault while the app is in the background: the app switcher shows no codes.
    #[cfg(target_os = "ios")]
    effect(move || crate::platform::ios::set_private(s.unlocked()));
    #[cfg(debug_assertions)]
    if fixture {
        demo_page(s, nav);
    }
    // Dialogs and sheets are modals of their own: the back key closes them through their `on_cancel` and never comes
    // here while one is up.
    on_back_press(move || {
        if s.unlocked() {
            return nav.back();
        }
        // Onboarding: a step back, as its top bar takes.
        if !s.projection.with_untracked(|p| p.exists) {
            return onboarding::back(s);
        }
        false
    });
    view()
        .flex_1()
        .font_family("system-ui")
        .font_weight(FontWeight::NORMAL)
        .text_size(px(14.0))
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .on_press(move |_: &()| s.controller.get().activity())
        .child(when(move || !s.ready.get(), || view().flex_1()).otherwise(move || {
            when(move || s.unlocked(), move || unlocked(s, nav)).otherwise(move || {
                let entry = when(move || s.projection.with(|p| p.exists), move || lock::page(s)).otherwise(move || onboarding::page(s));
                if ui::IOS { view().flex_1().px_safe_area().child(entry).into_element() } else { entry.into_element() }
            })
        }))
        .child(when(move || s.unlocked(), move || view().child(detail::sheet(s)).child(menus::add_to(s, nav))))
        .child(when(move || s.unlocked(), move || backup::dialogs(s, nav)))
        .child(backup::setup_sheet(s))
        .child(backup::new_folder(s))
        .child(dialogs::all(s))
        .child(dialogs::of(s, nav))
        // Android with three-button navigation: the page scrolls under the bar, which a veil of the page's color keeps
        // legible, as the system's own contrast scrim does (gesture navigation's thin handle needs none).
        .child(when(
            move || !ui::IOS && safe_area().bottom > px(40.0),
            move || {
                view()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(move || safe_area().bottom)
                    .bg(move || theme().background.opacity(0.92))
                    .pointer_events(nsh_core::PointerEvents::None)
            },
        ))
        // Above the add button while the list shows.
        .child(toast(s, move || s.unlocked() && nav.page.get().is_none()))
}

fn unlocked(s: Store, nav: Nav) -> AnyElement {
    if ui::IOS {
        return native_stack(s, nav).into_element();
    }
    // One branch per page: a page pushed over another (the review over "Enter Setup Key", "Recently Deleted" over the
    // settings) replaces it, which a single branch for "some page" would not notice.
    let pages = [
        Page::Scan,
        Page::Manual,
        Page::Categories,
        Page::Settings,
        Page::Deleted,
        Page::Review,
        Page::Conflict,
        Page::ChangePassword,
        Page::Export,
        Page::Location,
    ];
    pages
        .into_iter()
        .fold(view().flex_1().child(when(move || nav.page.get().is_none(), move || home::page(s, nav))), |root, p| {
            root.child(when(move || nav.page.get() == Some(p), move || page(s, nav, p)))
        })
        .into_element()
}
/// A page over the list.
fn page(s: Store, nav: Nav, page: Page) -> AnyElement {
    match page {
        Page::Manual => add::manual(s, nav).into_element(),
        Page::Scan => scan::page(s, nav).into_element(),
        Page::Categories => categories::page(s, nav).into_element(),
        Page::Settings => settings::page(s, nav).into_element(),
        Page::Deleted => settings::deleted(s, nav).into_element(),
        Page::Review => add::review(s, nav).into_element(),
        Page::Conflict => backup::conflict(s, nav).into_element(),
        Page::ChangePassword => settings::change_password(s, nav).into_element(),
        Page::Export => settings::export(s, nav).into_element(),
        Page::Location => backup::location(s, nav).into_element(),
    }
}
/// iOS: the list and the pages over it in the system's navigation stack, which pushes and pops them as the system's
/// own (the swipe from the edge included). A page in the system's header shows its title there, large while its
/// content rests at the top; the others keep their own top bar.
fn native_stack(s: Store, nav: Nav) -> impl IntoElement {
    let routes = computed(move || nav.routes().into_iter().enumerate().collect::<Vec<_>>());
    nsh_base::nav_stack()
        .flex_1()
        .child(
            nsh_base::nav_page()
                .key("list")
                // The wide layout draws its titles in the content, as the list does with its buttons stacked beside the
                // system controls (iPhone Duo), where the bar's row would hold the title alone. UIKit still places the
                // buttons.
                .header_visible(move || cfg!(target_os = "ios") || !ui::is_wide())
                .header_transparent(move || cfg!(target_os = "ios") && home::own_title())
                // The app's name at the bar's start, beside its buttons, as plain text that stays: the title's view, as
                // wide as the window, which the system narrows to the room the buttons leave, whatever they are (a
                // leading item would sit on glass, as a button does).
                .title(move || if home::own_title() { "" } else { "Safay" })
                .header_title(
                    // Narrowed to a letter: the bar's title is the letter's capsule alone, which UIKit centers in the bar
                    // (`home::letter_chip`); a view as wide as the window is laid at the bar's start instead.
                    view().child(when(
                        move || !home::own_title(),
                        move || {
                            when(move || nav.letter.get().is_some(), move || home::letter_chip(s, nav).into_element()).otherwise(
                                move || {
                                    view().w(move || window().width).child(
                                        text("Safay")
                                            .text_size(px(28.0))
                                            .line_height(px(34.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(move || theme().foreground)
                                            .number_of_lines(1),
                                    )
                                },
                            )
                        },
                    )),
                )
                .header_shadow_visible(false)
                .header_right_items(move || home::header_items(s, nav))
                .bg(move || if ui::is_wide() { ui::pane() } else { theme().background })
                .child(view().flex_1().px_safe_area().child(home::page(s, nav))),
        )
        .child(each(
            move || routes.get(),
            |route: &(usize, Page)| *route,
            move |route, _| {
                let (depth, kind) = route.get_untracked();
                let screen = nsh_base::nav_page()
                    // The page's own background, not the system's: grouped rows stand on it.
                    .bg(move || theme().background)
                    // The system's back (its button, the swipe) leaves the pages from this one up.
                    .on_dismiss(move || nav.truncate(depth));
                let title = match kind {
                    Page::Settings => "Settings",
                    Page::Manual => "Enter Setup Key",
                    Page::Categories => "Manage Categories",
                    Page::Deleted => "Recently Deleted",
                    Page::Review => "Add Account",
                    Page::Conflict => "Resolve Conflict",
                    Page::ChangePassword => "Change Master Password",
                    Page::Export => "Export Encrypted Backup",
                    Page::Location => "Choose Location",
                    // The camera's page is the picture alone, with its own close button.
                    Page::Scan => "",
                };
                let screen = if kind == Page::Scan {
                    screen.header_visible(false)
                } else {
                    screen
                        .title(move || s.label(title))
                        // Settings, a place of its own, has the large title; the pages a task opens have the small one.
                        .header_large_title(kind == Page::Settings)
                        .header_shadow_visible(false)
                };
                let screen = if kind == Page::Categories {
                    // "Edit" shows each row's delete control, as the system's lists do; "Done" ends it.
                    screen.header_right_items(move || {
                        use nsh_core::element::header::HeaderItem;
                        if nav.editing.get() {
                            return vec![HeaderItem::new(s.label("Done").to_string()).key("done").on_press(move || nav.editing.set(false))];
                        }
                        let mut items = vec![
                            HeaderItem::symbol("plus")
                                .key("new-category")
                                .label(s.label("New Category").to_string())
                                .on_press(move || s.editing.set(Some(crate::store::CategoryEdit::default()))),
                        ];
                        if s.projection.with(|p| !p.categories.is_empty()) {
                            items.push(HeaderItem::new(s.label("Edit").to_string()).key("edit").on_press(move || nav.editing.set(true)));
                        }
                        items
                    })
                } else {
                    screen
                };
                let content = page(s, nav, kind);
                // Each page keeps its content to a readable width inside its scroll view (`ui::readable`).
                // Keep the native navigation bar at the window edge and the page inside its reported side insets.
                if kind == Page::Scan { screen.child(content) } else { screen.child(view().flex_1().px_safe_area().child(content)) }
            },
        ))
}

/// Runs `then` each time the store finishes `done` from now on, while the calling page or dialog is built.
fn on_done(s: Store, done: crate::store::Done, then: impl Fn() + 'static) {
    let seen = s.done.with_untracked(|d| d.map(|(n, _)| n));
    effect(move || {
        if let Some((n, finished)) = s.done.get()
            && Some(n) != seen
            && finished == done
        {
            untracked(&then);
        }
    });
}

/// The calling page or dialog shows `s.error` itself while it is built: errors go to it alone, not to a toast too.
fn shows_errors(s: Store) {
    s.inline_errors.update(|n| *n += 1);
    cleanup(move || s.inline_errors.update(|n| *n = n.saturating_sub(1)));
}

/// One line at the bottom about what just happened, above the navigation bar; it takes no input.
fn toast(s: Store, lifted: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    let undoable =
        move || s.undo.with(|u| u.as_ref().map(|(_, text)| text.clone())) == s.toast.with(|t| t.as_ref().map(|t| t.text.clone()));
    let undoable = move || undoable() && s.undo.with(Option::is_some);
    let success = move || s.toast.with(|t| t.as_ref().is_some_and(|t| t.tone == crate::store::Tone::Success));
    let message = move || ui::body(text(move || s.toast.get().map(|t| t.text).unwrap_or_default())).flex_shrink(1.0).py(px(8.0));
    when(
        move || s.toast.get().is_some(),
        move || {
            // Pops in, and again for each toast shown while one is on screen (another tap on "Copy").
            let pop = motion().entering(MotionPreset::ZoomIn);
            let seen = stored(s.toasts.get_untracked());
            effect(move || {
                let shown = s.toasts.get();
                if seen.replace(shown) != shown {
                    let _ = pop.play(MotionPreset::ZoomIn);
                }
            });
            view()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(move || px(if !cfg!(target_os = "ios") && lifted() { ui::FAB + ui::MARGIN } else { 0.0 }))
                .pb_safe_area_plus(px(16.0))
                .pl(move || px(ui::MARGIN) + if ui::IOS { safe_area().left } else { px(0.0) })
                .pr(move || px(ui::MARGIN) + if ui::IOS { safe_area().right } else { px(0.0) })
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(
                    view()
                        .bind_motion(&pop)
                        .min_h(px(ui::TOUCH))
                        .max_w(px(480.0))
                        .pl(px(16.0))
                        .pr(move || px(if undoable() { 4.0 } else { 16.0 }))
                        .py(px(4.0))
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        // A capsule on the surface of menus and alerts. iOS: Liquid Glass tinted with that surface,
                        // frosted enough to read over the codes under it.
                        .rounded(px(22.0))
                        .bg(move || match (ui::IOS, cfg!(target_os = "ios")) {
                            (true, true) => tok("glass").opacity(0.0),
                            (true, false) => tok("glass"),
                            _ => tok("popover"),
                        })
                        .glass_effect(if ui::IOS && cfg!(target_os = "ios") {
                            nsh_core::GlassEffect::Regular
                        } else {
                            nsh_core::GlassEffect::None
                        })
                        .glass_tint_color(move || (ui::IOS && cfg!(target_os = "ios")).then(|| tok("popover").opacity(0.9)))
                        .shadow_lg()
                        .pointer_events(move || if undoable() { nsh_core::PointerEvents::Auto } else { nsh_core::PointerEvents::None })
                        // Done (a copy, an account added): a check and the text in green, semibold, as the computer's
                        // "Copied".
                        .child(when(success, move || {
                            crate::icons::icon(crate::icons::Icon::Check).size(px(15.0)).text_color(move || tok("success"))
                        }))
                        .child(when(success, move || message().font_weight(FontWeight::SEMIBOLD).text_color(move || tok("success"))))
                        .child(when(
                            move || !success(),
                            move || message().text_color(move || tok(if ui::IOS { "glass-foreground" } else { "popover-foreground" })),
                        ))
                        // A deleted account: "Undo" puts it back.
                        .child(when(undoable, move || {
                            ui::text_button(move || s.label("Undo"), false)
                                .test_id("undo")
                                .text_color(move || tok(if ui::IOS { "toast-action" } else { "primary" }))
                                .on_press(move || {
                                    if let Some((id, _)) = s.undo.get() {
                                        s.undo.set(None);
                                        s.toast.set(None);
                                        s.recover_account(id)
                                    }
                                })
                        })),
                )
        },
    )
}

/// Development: the demo vault opens on the page, sheet or menu `SAFAY_DEMO_PAGE` names, for screenshots of each
/// (`settings`, `categories`, `create`, `restore`, `deleted`, `manual`, `scan`, `review`, `add`, `more`, `context`, `detail`, `qr`,
/// `add-to`, `backup`, `qr`, `fair-password`, `auto-lock`, `language`, `change-password`, `export`, `search`, `work`,
/// `folders` and `new-folder`: picking a WebDAV folder, one holding only files, and naming a new one there).
/// RFC 6238's public test key in Base32 ("12345678901234567890").
#[cfg(debug_assertions)]
fn rfc_6238_key() -> String {
    "GEZDGNBVGY3TQOJQ".repeat(2)
}
#[cfg(debug_assertions)]
fn demo_page(s: Store, nav: Nav) {
    let Ok(page) = std::env::var("SAFAY_DEMO_PAGE") else { return };
    // A fresh vault's onboarding: `create`, `restore`.
    if let Some(stage) = match page.as_str() {
        "create" => Some(crate::store::Stage::Create),
        "restore" => Some(crate::store::Stage::Restore),
        _ => None,
    } {
        effect(move || {
            if s.ready.get() {
                untracked(|| s.stage.set(stage));
            }
        });
        return;
    }
    let done = stored(false);
    effect(move || {
        if done.get() || !s.ready.get() || !s.unlocked() || s.projection.with(|p| p.rows.is_empty()) {
            return;
        }
        done.replace(true);
        let page = page.clone();
        untracked(move || {
            let first = s.projection.with(|p| p.rows.first().map(|r| r.id));
            match page.as_str() {
                "settings" => nav.push(Page::Settings),
                "categories" => nav.push(Page::Categories),
                "deleted" => {
                    nav.push(Page::Settings);
                    nav.push(Page::Deleted)
                }
                "manual" => nav.push(Page::Manual),
                "scan" => nav.push(Page::Scan),
                "review" => s.append_scanned(&format!(
                    "otpauth://totp/Example:alex@example.com?secret={k}\notpauth://totp/Sample:ops@example.com?secret={k}",
                    k = rfc_6238_key()
                )),
                "add" => nav.adding.set(true),
                "more" => nav.menu.set(true),
                "context" => nav.context.set(first.map(|id| (id, Point::new(px(120.0), px(240.0))))),
                "detail" => {
                    if let Some(id) = first {
                        s.open_sheet(crate::store::Sheet::Detail(id))
                    }
                }
                "add-to" => nav.add_to.set(first),
                "auto-lock" => nav.dialog.set(Some(Dialog::AutoLock)),
                "language" => nav.dialog.set(Some(Dialog::Language)),
                "change-password" => {
                    nav.push(Page::Settings);
                    nav.push(Page::ChangePassword)
                }
                "export" => {
                    nav.push(Page::Settings);
                    nav.push(Page::Export)
                }
                "search" => nav.searching.set(true),
                // The alert a fair password asks with ("Password Isn’t Strong Enough").
                "fair-password" => s.confirm_fair(safay_app::Zeroizing::new("correcthorse1".to_owned()), |_| {}),
                "backup" => {
                    nav.push(Page::Settings);
                    nav.push(Page::Location)
                }
                "qr" => {
                    if let Some(id) = first {
                        s.reveal(crate::store::Auth::Qr(id))
                    }
                }
                "folders" | "new-folder" => {
                    s.open_cloud_setup(safay_app::cloud::Provider::Webdav);
                    s.sheet.set(Some(crate::store::Sheet::Backup));
                    s.folder_browser.set(crate::store::FolderBrowser {
                        open: true,
                        top: "nas.example.com".into(),
                        path: vec!["Documents".into()],
                        listing: Some(safay_app::cloud::FolderListing { empty: false, ..Default::default() }),
                        ..Default::default()
                    });
                    // Named once the sheet is up, as after a press on New Folder (its dialog then comes over the sheet).
                    if page == "new-folder" {
                        s.task(async move {
                            drop(blocking(|| std::thread::sleep(std::time::Duration::from_millis(1500))).await);
                            s.start_folder();
                        });
                    }
                }
                "work" => {
                    let work = s.projection.with(|p| p.categories.iter().find(|c| c.name == "Work").map(|c| c.id));
                    s.category.set(work);
                    s.refresh();
                }
                _ => {}
            }
        });
    });
}
