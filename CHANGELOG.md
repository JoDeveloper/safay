# Changelog

All notable changes to Safay are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/). A release's section is also its update notes.

## [Unreleased]

### Added

- **Windows**: install Safay with a setup program and choose the folder it uses.
- **Linux**: install Safay with one command from the README, or run it from a single AppImage file.

### Changed

- **Empty vault**: an empty vault shows the shield and "No 2FA accounts yet".
- **Search**: searching looks through all your accounts, whichever category you have open.
- **Smaller app**: Safay for iPhone and iPad takes about a third less space on your device.

### Fixed

- On Windows, "Unlock with Windows Hello" stays off until you turn it on, asks once on Windows 11, cancels when the vault locks, and shows progress while the system prompt opens.
- On Windows, copied codes clear from the clipboard when the timer ends, and typing or clicking in Safay keeps it unlocked.
- On Windows, "Backup & Sync" and "Restore a backup" no longer list iCloud.
- On WebDAV servers that issue weak ETags right after an upload, consecutive changes upload without a false sync conflict.
- Opening "Backup & Sync" during a sync conflict loads the comparison right away and explains when both copies have the same accounts and categories.
- With no camera attached, "Use Camera" on Add Account is dimmed and does not take a press.
- On phones and tablets, the QR code shows the account's name when you open it from the list.
- On Linux, Safay locks as soon as you lock the screen on Hyprland, and typing in Safay keeps it unlocked.
- On Linux, "Turn Off Backup" and other confirmations asked for from a dialog show above it again.

## [1.7.0] - 2026-11-30

Get reminders to change old keys, and unlock your Mac with Touch ID on the lock screen.

### Added

- **Key reminders**: accounts added 180 days ago or more gather under "Overdue", reminding you to change their keys.

### Changed

- **Touch ID**: on your Mac, touch the sensor to unlock from the lock screen or the menu bar panel.
- **Recently added**: a dot marks accounts added in the last 12 hours, on phones and tablets too.
- **Messages**: on your phone, confirmations show a green check, and "Copied" pops up on every copy.

### Fixed

- Exporting on iPhone and iPad opens the share sheet, so you can save to Files or send to an app.

## [1.6.0] - 2026-11-28

Back up to your Synology NAS, and get a sidebar and cards on tablets and foldables.

### Added

- **Synology**: back up to your Synology NAS, found by its QuickConnect ID or address.
- **Tablets and foldables**: your categories sit in a sidebar and your accounts show as cards.
- **Undo**: after you delete an account on your phone, "Undo" puts it right back.

### Changed

- **Dropbox**: on Android and iPhone, you sign in through the Dropbox app when it is installed.
- **Google Drive**: changes upload automatically, as on the other services.
- **Phones**: Android and iPhone each follow their own system's forms, menus and search.

## [1.5.0] - 2026-11-24

Safay comes to Android, and installs its Raycast and Tinycast extension from Settings.

### Added

- **Android**: Safay for Android 12 and later, with biometric unlock; install the APK from this release.
- **Raycast and Tinycast**: install Safay's extension with "Install to Raycast" or "Install to Tinycast" in
  Settings → Advanced.

### Changed

- **Your display**: the menu bar panel and main window open on the display you are using.

### Fixed

- Dragging an account or category again before its order is saved no longer moves it back.
- Dragging the Settings window's top edge no longer moves the main window.

## [1.4.0] - 2026-11-20

Back up through Google Drive and OneDrive.

### Added

- **Google Drive and OneDrive**: back up, sync and restore your vault; the backup is kept in Safay's own folder.

### Changed

- **Uploading to Google Drive**: after the first backup, Safay asks with "Upload" before it replaces the backup.
- **Choosing a backup location**: locations are listed two per line, and signing in shows your backup's folder.

### Fixed

- Connecting to Nextcloud finishes even when the server fails to report your user ID.
- Times in "Backup & Sync" and "Account Details" follow your device's clock.

## [1.3.0] - 2026-11-19

Back up through Dropbox, and follow each step while connecting a server.

### Added

- **Dropbox**: back up, sync and restore your vault in "Backup & Sync"; Safay sees only its "Apps › Safay" folder.

### Changed

- **Connecting to WebDAV or Nextcloud**: each step shows as it happens, and you can go back before the backup check.

### Fixed

- The export list and "Account Details" show site icons, and the countdown there stays in place.
- An update that can't be installed reports an error right after downloading, not silently on quit.
- The camera preview in "Add Account" no longer flickers.

## [1.2.0] - 2026-11-18

Import from other apps and password managers, plus Steam Guard and Battle.net accounts.

### Added

- **Import from other apps**: Aegis, 2FAS, Ente Auth, Proton Authenticator, and Bitwarden backups, encrypted ones included.
- **Password manager CSV**: import codes from Apple Passwords, Bitwarden, and others.
- **Groups and favorites**: groups become categories, and favorites go into "Pinned".
- **Steam Guard and Battle.net**: choose the type under "Advanced Options", or add by link, QR code, or import.

### Changed

- **Import results**: entries Safay can't use, such as HOTP, are skipped and counted.

## [1.1.3] - 2026-11-17

Touch ID no longer flashes the password dialog, and QR codes get simpler.

### Changed

- **Verify It’s You**: a narrower dialog that simply asks for your master password.
- **QR codes**: links leave out default settings, so codes are easier to scan.
- **Empty categories**: an empty category or search shows a simple icon and title.

### Fixed

- After Touch ID verifies you, the master password dialog no longer flashes.
- Turning off "Delay After Failed Attempts" with your master password closes the dialog.
- After "Use Password…" in the Touch ID prompt, the cursor is in the password field.

## [1.1.2] - 2026-11-17

The menu bar panel is ready for typing as soon as it opens.

### Fixed

- The menu bar panel's search field is ready for typing whenever the panel opens, also right after you unlock it there.
- Escape closes the menu bar panel at once, and the main window's search field keeps its focus ring after you use the panel.

## [1.1.1] - 2026-11-17

Deleted accounts wait in Recently Deleted for 30 days, so you can bring them back.

### Added

- **Recently Deleted**: deleted accounts wait in the sidebar's "Recently Deleted" for 30 days, where you can recover them or delete them for good.

### Changed

- **Settings**: clearer names and descriptions, "Start in Menu Bar" next to the menu bar icon, and a 15-minute auto-lock.

### Fixed

- Recording a new keyboard shortcut in Settings no longer quits Safay.

## [1.1.0] - 2026-11-17

Safay takes on the indigo of its icon, and new versions open in an update window with their notes.

### Changed

- **Update window**: each new version shows its notes and the download's progress, and you can skip it.
- **Check for Updates**: now also in the menu bar icon's menu.
- **New look**: an indigo accent taken from the Safay icon, in light and dark mode.
- **Sidebar**: "All" and your categories form one list; with no accounts yet, arrows show where to start.
- **Notices**: confirmations appear in the window's bottom right corner.

### Fixed

- The eye in password fields is crossed out while the text is shown.

## [1.0.0] - 2026-11-17

Safay now finds 2FA QR codes on your screen for you, even while it is locked.

### Changed

- **Select on Screen**: Safay outlines every 2FA QR code on your displays; click one to add it, or drag over any area.
- **Capture while locked**: the capture shortcut reads the QR code first, then unlocks with Touch ID and adds it.
- **Already in Safay**: codes and scanned accounts you have already added are marked as such.
- **Desktop notices**: results show in a card at the top of the screen.

### Fixed

- Capturing a QR code that is already in Safay from the shortcut or the menu bar now says so.

## [0.1.0] - 2026-11-16

The first release, for macOS 14 or later on Apple silicon.

- **Encrypted local vault**: TOTP accounts are encrypted with Argon2id and AES-256-GCM and never leave the device
  unencrypted. Auto-lock, locking on sleep and screen lock, and delays after failed attempts protect it; Touch ID
  unlocks it with a key held by the Secure Enclave.
- **Re-verification**: showing a secret or QR code, exporting and copying from a launcher ask for Touch ID or the
  master password again.
- **Adding accounts**: enter a key, paste `otpauth://` links or Google Authenticator migration codes, drop QR images,
  select a QR code on screen, or scan one with the camera.
- **Codes and organizing**: SHA-1/256/512, 6 or 8 digits, 30 or 60 seconds; copy with one click; cards or a list;
  search, categories and drag to reorder.
- **Backup and sync**: the encrypted vault to a folder, iCloud, WebDAV or Nextcloud. Conflicts are compared and
  resolved, never silently overwritten.
- **Import and export**: encrypted Safay exports and Authenticator browser extension backups.
- **macOS integration**: a menu bar panel, global shortcuts, launch at login, and Alfred, Raycast and Tinycast
  launchers that find an account and copy its code.
- **Signed updates**: Safay checks for new versions after you agree, and verifies each update's signature before it
  installs.
- English, Simplified Chinese and Traditional Chinese; light and dark appearance.
