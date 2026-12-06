# Platforms

macOS, Windows, Linux, Android, and iOS and iPadOS are released. Android and iOS share a phone and tablet interface of their own
(`src/mobile`) over the same core, each in its system's look: Android 12 or later gets signed APKs with every release,
and iOS 15 or later gets the [App Store](https://apps.apple.com/app/id6840362118). Windows and Linux share every desktop
page and the whole core. Linux (x86-64) is released as an AppImage with an install script and has run end to end on one
system (see [Linux details](#linux-details)). Windows (x86-64) is released as a setup program and a zip, not yet code-signed; it has been verified on Windows 11
across development and release packages (the rows marked yes), not yet on Windows 10. CI builds and tests macOS, Windows and Linux. The parts below
marked *coded* are written and untested on a real system. The interface shows a capability only where
`platform::supports` (in `src/platform/mod.rs`) says the platform has it.

## Capabilities

| Capability | macOS | Windows | Linux | Android | iOS |
|---|---|---|---|---|---|
| Vault, accounts, categories, codes, import and export | Yes | Yes | Yes | Yes (exports go to the share sheet) | Yes (exports go to the share sheet) |
| Folder backup | Yes | Yes | Yes | — | — |
| WebDAV, Nextcloud and Synology backup | Yes | Coded (Credential Manager verified) | Yes (the Secret Service: GNOME Keyring, KWallet) | Yes | Yes (the Keychain) |
| Dropbox, OneDrive, Google Drive | Yes | Coded (sign-in in the browser) | Coded (sign-in in the browser) | Yes (Dropbox app or Custom Tab) | Yes (Dropbox app or the system's sign-in session) |
| iCloud | Yes | — | — | — | Yes |
| Touch ID / hardware-protected unlock | Touch ID | Windows Hello (a WebAuthn hmac-secret wraps the vault key) | Not planned (no common hardware key API) | Strong biometrics (a Keystore key) | Face ID or Touch ID (a Secure Enclave key) |
| Lock on sleep, screen lock, user switch | Yes | Coded (`WM_WTSSESSION_CHANGE`, power broadcasts) | Screen lock: yes (Hyprland's session lock; logind and the screensaver services elsewhere). Sleep, user switch: coded (logind) | Yes (screen off) | Yes (device lock) |
| Auto-lock on app input | Yes | Yes | Yes | Yes (also in the background) | Yes |
| Secret clipboard | Yes | Yes (excluded from history and cloud clipboard, expires) | Yes (password-manager hint, no PRIMARY, expires) | Yes (marked sensitive, expires) | Yes (this device only, expires) |
| Menu bar / tray panel | Yes | Yes (the notification area) | Yes (StatusNotifierItem) | — | — |
| Global shortcuts | Yes | Yes | Yes (the GlobalShortcuts portal) | — | — |
| Launch at login, background launch | Yes | Yes (the Run key; "Start in Tray") | Yes (XDG autostart; "Start in Tray") | — | — |
| Select a QR code on screen; camera | Yes | Yes (selection over a picture of each display; a Media Foundation camera) | Yes (the Screenshot and Camera portals) | Camera, and a photo from the gallery | Camera, and a photo from the library |
| Launchers (Alfred, Raycast, Tinycast) | Yes | — | — | — | — |
| App updates | Yes (signed packages with an update source) | Yes (the app's folder) | Yes (the app's folder) | Google Play, or a newer APK | The App Store |

On Windows and Linux, Settings opens as a dialog over the main window; macOS uses its own window.

## macOS details

- Requires macOS 14 or later; tested on Apple silicon with macOS 26 and 27. The sidebar follows the running release:
  a floating sidebar on macOS 26, a flush sidebar on 15 and earlier and on 27 and later.
- iCloud and push notifications need a package signed with a provisioning profile for the app ID
  ([Development](DEVELOPMENT.md#signing-and-icloud)); ad-hoc packages show iCloud as unavailable.
- Dropbox, OneDrive and Google Drive appear only when the build has OAuth client IDs (`cloud-keys.toml`), on every
  system.
- Dropbox, OneDrive and Google Drive keep the backup in Safay's app folder: "Apps › Safay", or the folder named for
  it in My Drive.
- Selecting a QR code on screen needs Screen Recording permission; the camera needs a packaged app. With no camera
  attached, "Use Camera" is dimmed and does not take a press.

## Android details

- Requires Android 12 (API 31) or later; targets API 36. Packages: one APK for each ABI (`arm64-v8a` for nearly all
  phones, `armeabi-v7a` for 32-bit ones) and an App Bundle for Google Play. The APKs and Google Play share one signing
  key, so an install from either updates from the other.
- The vault, settings and sign-ins stay out of Android's backup and device transfer: back up and move the vault with
  Safay's own backup.
- Unlocking with biometrics needs a strong biometric (Class 3) enrolled; after fingerprints or faces change, turn it on
  again in Settings.
- Safay locks when the screen goes off, and after the auto-lock time in the background. The unlocked app is kept out of
  screenshots and the recent apps' pictures.
- Exports open the share sheet, where you choose Files, a drive or another app. Dropbox opens its installed app for sign-in.
  A Custom Tab handles sign-in when Dropbox is unavailable and for OneDrive and Google Drive.
- A window 700 dp wide or more (a tablet, a foldable open) shows the categories in a sidebar, which its menu button
  folds away, and the accounts as cards with the letter index beside them; sheets open as a dialog in the middle of the
  screen.

## iOS and iPadOS details

- Requires iOS 15 or later, on iPhone and iPad; released on the App Store, which installs and updates it. iCloud backup
  uses CloudKit's Production environment there, with silent pushes from other devices.
- Every page of `previews/mobile.test.tsx` is checked in the simulator (`make ios-simulator`) on iPhone 18 Pro and
  iPad Pro 11-inch, light and dark; development packages run on a device with `make ios-run`.
- Dropbox opens its installed app for sign-in. Web sign-ins open the system's sign-in session. A callback scheme NSH's session refuses (Google's, longer than its
  `MAX_SCHEME_LEN`) goes to `ASWebAuthenticationSession` directly (`platform::web_auth`).
- UIKit supplies the navigation bar, swipe back, menus, sheets, switches, segmented controls and the category-name
  alert. Dialogs with password fields use Safay's own controls.
- Known simulator issue (iPhone Duo, iOS 27.2): opening Add Account or More in the vertical navigation bar can
  bring up the software keyboard while the native menu is visible, even before opening Search. Device behavior
  has not been verified.
- iPhone: portrait only. On iPad (every orientation) and iPhone Duo, the width between the side safe areas
  determines the layout. At 700 pt or more, the categories move to a collapsible sidebar and the accounts appear as
  cards. Narrower windows show the phone layout. Account details, "Add to", and server setup use the system's sheet
  presentation.
- iPhone Duo (tried in the iOS 27.2 simulator): folded, the phone layout, with the system controls and the list's
  buttons in a column at the side; open, the wide layout. Folding or opening keeps the page you are on.
- Safay locks when the device locks with a passcode, and after the auto-lock time. While unlocked, a blurred cover hides
  it in the app switcher. A copied code stays on this device (never Universal Clipboard) and expires.
- The app icon is `assets/ios/icon.png`, edge to edge without transparency (`scripts/mobile_icons.py`).

## Windows details

- Checked on Windows 11 (x86-64): the full workspace test suite, `nsh test --target windows`, Credential Manager round
  trips, secret clipboard history/cloud exclusion and expiry, screen capture, the thread-local input hook
  (`platform::windows::track_input`), WTS session-notification window registration, single-instance `WM_COPYDATA`
  hand-over, update-restart process waiting (`wait_for_replaced`), development and release packaging
  (`scripts/package.py`), the Inno Setup installer (fresh install, in-place upgrade and uninstall leaving the vault), and
  local end-to-end self-update including leftover cleanup and read-only folder fallback.
- Requires Windows 10, version 1809 or later, including Windows 11. The executable's subsystem is Windows 10, so Windows
  8.1 and earlier refuse to start it; a Windows 10 build before 1809 starts and then stops with a message. That build is
  the one NSH's Win32 backend needs. It has not been run end to end on Windows 10.
- This build does not include web views, so it does not need the WebView2 Runtime. Sign-in uses the default browser.
- "Select on Screen" takes a picture of each display and opens the same selection as macOS: a dimmed overlay, outlines
  on codes it finds, and a drag. The picture is of the signed-in session, so there is no screen-recording prompt.
  Each display's picture is matched to its monitor by size and place, so mixed scales pair correctly.
  "Use Camera" reads the first camera through Media Foundation, which converts the camera's own format (NV12, YUY2,
  MJPG) to RGB. Settings → Privacy must allow desktop apps to use the camera; a refusal is reported as denied. With no
  camera attached, "Use Camera" is dimmed and does not take a press.
- The notification-area icon opens the quick panel next to the icon, on the work area's side of the taskbar (bottom,
  top, left or right) and on the taskbar's display; without the icon's bounds, at the bottom right of the primary
  display's work area. Over a bottom taskbar the panel's bottom edge stays put as its height changes. The panel has a
  hairline edge and Windows 11's rounded corners. Closing the main window keeps Safay in the tray while the icon shows, and "Start in Tray"
  starts it there. "Launch at Login" writes the Run key. Launching Safay again, or opening a `safay://` link, brings
  the running one forward.
- Global shortcuts use the same stored key codes as the other desktops. Defaults read as Win+Alt+Z, X and A. While a
  shortcut is recorded, the registered shortcuts are lifted so the key reaches the field.
- "Unlock with Windows Hello" wraps the vault key with a 32-byte key that a platform passkey releases only after Hello
  succeeds (WebAuthn hmac-secret, AES-GCM). It needs WebAuthn API 4 or later; without that API, or without a platform
  authenticator, the switch stays off. Because enrolling requires an interactive Hello prompt, it is off by default on
  Windows and runs only when the user turns it on (in Settings, or once right after onboarding if opted in there). On
  WebAuthn API 8 and later, enrollment asks once (evaluating hmac-secret during credential creation); older APIs fall
  back to two prompts. Unlocking asks once. A yes-or-no check is not used. The system dialog does not show Safay's own
  reason text.
- Every Hello prompt runs on one thread of Safay's own (a single-threaded COM apartment with a message queue), and the
  prompt is brought in front of Safay as it opens; pressing the button while one is open brings it forward. Locking the
  vault cancels any in-flight prompt via `WebAuthNCancelCurrentOperation`, and canceling or failing enrollment leaves
  the switch off without removing earlier passkeys. Earlier passkeys for the same app are removed only after a new
  wrapped key has been saved. `--preview` uses passkeys of its own. The tray panel stays open while its prompt is shown.
- `scripts/package.py` writes the folder, `Safay-<version>-windows-<arch>.zip` (the update archive), and, when Inno
  Setup 6 is installed, `Safay-<version>-windows-<arch>-setup.exe`. The setup installs for the current user, asks
  where to put it, and suggests `%LOCALAPPDATA%\Programs\Safay`. Uninstalling leaves the vault in place. Self-updates
  replace the installed folder entry by entry where the user can write, clean up the replaced executable on the next
  start, and offer a download instead when installed in a read-only location.

## Linux details

- Checked on Arch Linux with Hyprland 0.56 (Omarchy) and GTK 4.24: the build, every test (`make ci`'s steps and
  `nsh test --target linux`), creating, locking and unlocking a vault, both ways of scanning a QR code, the tray, the
  global shortcuts, launching at login, tiled and floating layouts, the AppImage, importing and exporting through the
  desktop's file dialogs, folder backup, the clipboard's expiry and history hint, the auto-lock timer, and locking with
  the screen. Other desktops are untested.
- The release package, built on Ubuntu 24.04, was installed with `scripts/install.sh` and started (under Xvfb, from
  the folder and as an AppImage) on Ubuntu 24.04, Debian 13, Fedora 40 and 42, openSUSE Tumbleweed and Arch Linux; on
  Ubuntu 22.04 and Debian 12 the installer stops, naming their older glibc.
- Locking: on the screen lock (Hyprland's session lock, which hyprlock and Omarchy's lock screen take; logind's
  `Lock` and `LockedHint`, and the screensaver services, which GNOME and Plasma send), before sleep, and when another
  session takes the seat. Without logind, Safay locks whenever none of its windows has the focus.
- Windows: there is no least size, since tiling compositors choose it; the layout narrows instead. The window buttons
  follow `gtk-decoration-layout`; where the compositor also draws title bars on floating windows (Omarchy),
  `gsettings set org.gnome.desktop.wm.preferences button-layout 'appmenu:'` removes GTK's.
- Scanning: "Select on Screen" takes the Screenshot portal's interactive screenshot, whose area the desktop's own tool
  picks (`slurp` on Hyprland). The camera goes through the Camera portal and PipeWire. With no camera attached,
  "Use Camera" is dimmed and does not take a press.
- Tray: a StatusNotifierItem, which Plasma, Waybar and Quickshell show (GNOME needs the AppIndicator extension). A click
  opens the quick panel; closing the main window keeps Safay in the tray, and "Start in Tray" starts it there, when the
  desktop shows a tray (otherwise closing quits). Wayland lets no app place a window: on Hyprland the panel opens at the
  focused monitor's top right and closes on a click outside it; elsewhere the compositor places it, and only Escape or
  another window taking the keyboard closes it.
- Global shortcuts: the GlobalShortcuts portal knows an app outside a sandbox by its desktop entry, which the runner
  writes (`~/.local/share/applications/<app ID>.desktop`; it also opens `safay://` links and sign-in callbacks). Plasma
  and GNOME 48+ bind the keys; Hyprland's portal binds none, so Safay binds them over its socket (again after a config
  reload, and off when it quits), leaving keys the user's config binds and lifting them while a shortcut is recorded.
  Defaults: Super+Alt+Z, X and A. Capturing follows macOS: select, import, then a desktop notification.
- Hyprland: the panel's placement, outside clicks and key binds use its socket's Lua requests (`eval`), which older
  releases without Lua configuration lack; there they do nothing.
- Notifications go to the desktop's notification service, silent, a newer one replacing the last; do-not-disturb hides
  them.
- Safay runs once: launching it again or opening a `safay://` link brings the running one forward, from the tray too.
  "Launch at Login" writes an XDG autostart entry (`~/.config/autostart/<app ID>.desktop`).
- Installing: `curl -fsSL https://safay.gicek.com/install.sh | sh` (`scripts/install.sh`) reads the latest release's
  update manifest, checks the archive against its SHA-256 and unpacks it to `~/.local/opt/Safay`, with a link in
  `~/.local/bin` and a desktop entry; `sh -s -- --uninstall` removes them and keeps the vault. It refuses while Safay
  runs, and replaces or removes a folder only when it holds Safay's executable and icon. The script starts only once
  it has been read to its end, so a download cut short runs nothing.
- Packages: a `.tar.gz` of the app's folder and an AppImage of the same folder, x86-64. Both run on the system's
  glibc (2.39 or newer), GTK 4 (4.14 or newer) and GStreamer: Ubuntu 24.04, Debian 13, Fedora 40, openSUSE Tumbleweed,
  Arch Linux and newer. GTK also needs OpenGL ES (`libGLESv2.so.2`), which Fedora's `gtk4` leaves out
  (`libglvnd-gles`); without it GTK stops at launch. The installer checks all this before installing, and names the
  packages a system lacks. An AppImage writes its desktop entry and autostart entry for the image file itself
  (`platform::appimage`), since the folder it runs from is gone once it quits; moving the image is picked up at its
  next start.
- Updates replace the folder the archive was unpacked to, where the user can write; installed elsewhere (a system
  location, a package manager's), Safay offers the new version as a download instead; an AppImage offers the new
  version's image. "Check for Updates" is in the tray menu, and a new version opens the update window.
- Dropbox, OneDrive and Google Drive sign in in the default browser. The provider redirects to its callback scheme,
  which the desktop entry claims; the link starts Safay again, which hands it to the running one. Google Drive, when
  the build has a "Desktop app" client (`[google.desktop]` in `cloud-keys.toml`), redirects to a port of `127.0.0.1`
  that Safay listens on for the sign-in, and the browser shows a page saying the tab can be closed. Leaving the page
  in Safay ends the sign-in; the browser tab stays open.

## Known issues

- Android 16 and later: Back while the keyboard shows closes the page along with the keyboard.
- iOS: the system's sidebar of a split view is not used on iPad (pages pushed in NSH's `SplitView` take no touches); Safay draws its
  own. Switches are on in the accent color rather than the system's green.
- Opening the menu bar panel with its shortcut before the menu bar icon has ever been clicked places it at the top right
  of the display the pointer is on, not under the icon: NSH reports the icon's position only on clicks.
- The menu bar panel and the desktop notice use flat colors rather than a blur material: NSH's window material has no
  rounded mask for transparent windows.

## Windows and Linux: next steps

1. Run the build and `nsh test --target windows` on a real Windows 10 system, and Linux on GNOME and KDE; check the title
   bar areas and window chrome.
2. Store shortcuts in a platform-neutral form (today they are macOS key codes and Carbon modifiers).
3. Verify real sleep, screen lock and user switch events, file dialogs and backup folders under sync clients on Windows,
   and lock events, the clipboard, file dialogs and backup folders under sync clients on GNOME and KDE.
4. Windows: complete SignPath Foundation onboarding (`.github/workflows/windows-release.yml`, `.signpath/`) and test
   updating a published signed release package from the live update manifest.
5. Sign in to Dropbox, OneDrive and Google Drive with Safay's client IDs on both systems; on Windows, the callback
   schemes are registered under `HKCU\Software\Classes` and a second launch hands its link over (`platform::windows`).
