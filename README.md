# Safay

Safay is a two-factor authenticator for the desktop, iPhone, iPad and Android. It keeps your TOTP accounts in a local, end-to-end encrypted vault,
shows the current codes, and backs the vault up to a location you choose — without a Safay account or server.

The interface is written in Rust with [NSH](https://github.com/longbridge/nsh), a native UI framework, so one code base
renders native windows on macOS, Windows and Linux, and a phone interface of its own on iOS, iPadOS and Android.

![Accounts](docs/img/accounts-light.png)

## Download

| Platform | Get it |
|---|---|
| **macOS** 14 or later, Apple silicon | `Safay-<version>.dmg` from the [latest release](https://github.com/gicek/safay/releases/latest): open it and drag Safay to Applications. Signed and notarized. |
| **iPhone and iPad**, iOS 15 or later | [Safay on the App Store](https://apps.apple.com/app/id6840362118). Free; the App Store installs it and keeps it up to date. |
| **Android** 12 or later | `Safay-<version>-android-arm64-v8a.apk` from the [latest release](https://github.com/gicek/safay/releases/latest) (`armeabi-v7a` for older 32-bit phones); Google Play is coming. Both are signed with the same key, so either one updates the other. |
| **Linux**, x86-64 | Run `curl -fsSL https://safay.gicek.com/install.sh \| sh`. It installs the latest release for you, without sudo, adds Safay to your app launcher, and checks the download against the release's checksum. Or take `Safay-<version>-linux-x86_64.AppImage` from the [latest release](https://github.com/gicek/safay/releases/latest). Runs on Ubuntu 24.04, Debian 13, Fedora 40, openSUSE Tumbleweed, Arch Linux and newer, with GTK 4 and GStreamer from your system; see [Platforms](docs/PLATFORMS.md#linux-details). |
| **Windows** 10 version 1809 or later, x86-64 | `Safay-<version>-windows-x86_64-setup.exe` from the [latest release](https://github.com/gicek/safay/releases/latest): it installs for your account, without administrator rights, and adds an uninstaller. Not code-signed yet, so SmartScreen may warn on first launch; signing is coming (see [Code signing policy](#code-signing-policy)). Tested on Windows 11. |

On macOS, on its second launch Safay asks whether to check for updates once a day; each new version then opens in its update
window, or downloads and installs on its own if you choose. The other files on each release — the zip, the `.tar.gz` update archive and `latest.json` — are for the
updater and for scripts; you don't need them to install. Each release's notes are in [CHANGELOG.md](CHANGELOG.md).

## Features

- **Codes**: TOTP with SHA-1/256/512, 6 or 8 digits, 30 or 60 seconds, plus Steam Guard and Battle.net; copy with one click; cards or a list.
- **Adding accounts**: enter a key, paste `otpauth://` links (including Google Authenticator migration codes), drop QR
  images, select a QR code on screen, or scan one with the camera.
- **Organizing**: search, categories with multiple membership, drag to reorder, site icons fetched from each account's
  own website (optional).
- **Key reminders**: a notification and an "Overdue" category for accounts added 30, 60, 180 or 360 days ago, so you
  can change their keys on the websites.
- **Vault**: Argon2id + AES-256-GCM, master password with strength rules, auto-lock, lock on sleep and screen lock,
  delays after failed attempts, Touch ID backed by the Secure Enclave, a last-good copy to roll back to.
- **Backup and sync**: a folder, iCloud, WebDAV, Nextcloud, a Synology NAS (QuickConnect included), Dropbox, OneDrive or
  Google Drive. Only the encrypted vault and its backup metadata leave the device. Changes sync automatically; a backup
  another device changed in the meantime is never overwritten but shown as a conflict to review.
- **Import and export**: encrypted Safay exports; backups from Aegis, 2FAS, Ente Auth, Proton Authenticator, Authenticator
  (browser extension), and Bitwarden; CSV exports from Apple Passwords and other password managers; and text files with
  one `otpauth://` link per line.
- **Desktop integration (macOS)**: menu bar panel, global shortcuts, launch at login, a settings window, and launchers —
  Alfred, Raycast and Tinycast — that search accounts and ask Safay to copy a code. The Raycast and Tinycast extension
  is in the [Raycast Store](https://raycast.com/kakegu/safay).
- English, Simplified Chinese and Traditional Chinese; light and dark appearance.

Every sensitive action — showing a secret or QR code, exporting, copying from a launcher — asks for Touch ID or the
master password again. The design is described in [SECURITY.md](SECURITY.md).

## Getting started

Requirements: Rust 1.100.0 (`rust-toolchain.toml`), Python 3, and the platform's native toolchain (Xcode Command Line
Tools on macOS, Visual Studio Build Tools on Windows). Linux also needs GTK 4, GStreamer and D-Bus development
packages — the exact list is in [Development](docs/DEVELOPMENT.md#toolchain).

```sh
make preview    # run with an in-memory vault that is discarded on quit
make run        # run with a real local vault (development data directory)
make ci         # formatting, lints and every test, as CI runs them
make package    # build a development app bundle (macOS)
make            # list all targets
```

Targets that need the NSH command-line tool build it from the commit pinned in `Cargo.lock` on first use.
[Development](docs/DEVELOPMENT.md) covers the toolchain, tests, packaging and releases.

## Screenshots

| | |
|---|---|
| ![Accounts in dark mode](docs/img/accounts-dark.png) | ![Account details](docs/img/detail.png) |
| ![Backup locations](docs/img/backup-locations.png) | ![Settings](docs/img/settings-general.png) |

The menu bar panel:

<img src="docs/img/panel-light.png" alt="Menu bar panel" width="320">

All screenshots use synthetic accounts.

## Documentation

| | |
|---|---|
| [Architecture](docs/ARCHITECTURE.md) | Crates, the session model, data on disk, backup and sync, networking, launchers |
| [Security](SECURITY.md) | Threat model, cryptography, every network request, reporting a vulnerability |
| [Platforms](docs/PLATFORMS.md) | What works on macOS, Windows, Linux, Android and iOS, and known issues |
| [Development](docs/DEVELOPMENT.md) | Building, testing, packaging, signing and releasing |
| [Design](docs/DESIGN.md) | Interface conventions and platform styles |
| [Launcher integrations](integrations/README.md) | Alfred, Raycast and Tinycast |
| [Contributing](CONTRIBUTING.md) | How to propose changes |


## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [gicek](https://github.com/gicek)
- **Approvers**: [gicek](https://github.com/gicek)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically
  requested by the user or the person installing or operating it. See the
  [Privacy Policy](https://safay.gicek.com/privacy/) and [SECURITY.md](SECURITY.md#code-signing-policy) for details.

## License

Safay is released under the [MIT License](LICENSE). Bundled fonts, brand marks and dependencies are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
