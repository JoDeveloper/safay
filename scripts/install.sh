#!/bin/sh
# Installs Safay on Linux for the current user, without sudo:
#
#   curl -fsSL https://safay.gicek.com/install.sh | sh
#   curl -fsSL https://safay.gicek.com/install.sh | sh -s -- --uninstall
#
# It reads the latest release's update manifest, downloads this machine's archive, checks it against the manifest's
# SHA-256 and unpacks it to ~/.local/opt/Safay, where Safay can update itself. A link in ~/.local/bin starts it, and a
# desktop entry puts it in the app launcher. Running it again installs the latest version over the installed one.
# Uninstalling removes the app and leaves your vault, which stays in ~/.local/share/com.gicek.safay.
#
# SAFAY_INSTALL_DIR installs elsewhere; SAFAY_MANIFEST_URL reads another manifest (a mirror).
set -eu

# Everything runs from main, called on the last line: a download cut short runs nothing.
main() {
  app_id=com.gicek.safay
  manifest_url="${SAFAY_MANIFEST_URL:-https://github.com/gicek/safay/releases/latest/download/latest.json}"
  dir="${SAFAY_INSTALL_DIR:-$HOME/.local/opt/Safay}"
  bin="$HOME/.local/bin"
  data="${XDG_DATA_HOME:-$HOME/.local/share}"
  config="${XDG_CONFIG_HOME:-$HOME/.config}"
  entry="$data/applications/$app_id.desktop"
  autostart="$config/autostart/$app_id.desktop"
  uninstall=

  usage() {
    printf '%s\n' 'Usage: install.sh [--dir DIRECTORY] [--uninstall]' \
      "Installs the latest Safay for Linux in $dir (or DIRECTORY), or removes it."
  }
  while [ "$#" -gt 0 ]; do
    case "$1" in
      --dir)
        [ "$#" -ge 2 ] || { usage >&2; exit 2; }
        dir="$2"
        shift 2 ;;
      --uninstall) uninstall=1; shift ;;
      -h|--help) usage; exit 0 ;;
      *) usage >&2; exit 2 ;;
    esac
  done
  die() { printf 'Safay installer: %s\n' "$*" >&2; exit 1; }
  say() { printf '%s\n' "$*"; }

  [ "$(uname -s)" = Linux ] || die 'This script installs Safay on Linux. macOS, iOS and Android: see https://safay.gicek.com.'
  [ "$(id -u)" -ne 0 ] || die 'Run it as yourself, not as root: Safay installs for one user.'
  case "$dir" in
    *'
  '*) die 'The install directory cannot have a line break in its name.' ;;
    /*) ;;
    *) die "The install directory must be an absolute path: $dir" ;;
  esac
  dir="${dir%/}"
  exe="$dir/safay"

  # Whether $1 holds an installed Safay: its executable and its icon, which every package has at its top.
  holds_safay() { [ -x "$1/safay" ] && [ -f "$1/$app_id.png" ]; }
  # Whether the Safay installed in $dir is running.
  running() {
    for proc in /proc/[0-9]*; do
      [ "$(readlink "$proc/exe" 2>/dev/null)" = "$exe" ] && return 0
    done
    return 1
  }
  # A key's value in the desktop entry $1, empty when it has none.
  entry_value() { sed -n "s/^$2=//p" "$1" 2>/dev/null | tail -n 1; }
  # Whether the desktop entry $1 starts the app in $dir, or was written by Safay's runner or this script.
  ours() {
    [ -f "$1" ] || return 1
    case "$(entry_value "$1" TryExec)" in "$exe") return 0 ;; esac
    [ "$(entry_value "$1" X-NSH-Generated)" = true ] || [ "$(entry_value "$1" X-Safay-Installer)" = true ]
  }

  if [ -n "$uninstall" ]; then
    [ -e "$dir" ] || die "Safay is not installed in $dir."
    holds_safay "$dir" || die "$dir does not hold Safay; nothing was removed."
    if running; then die 'Safay is running: quit it first (the tray icon menu, "Quit"), then run this again.'; fi
    rm -rf "$dir"
    [ "$(readlink "$bin/safay" 2>/dev/null)" = "$exe" ] && rm -f "$bin/safay"
    [ "$(entry_value "$entry" TryExec)" = "$exe" ] && rm -f "$entry"
    [ "$(entry_value "$autostart" TryExec)" = "$exe" ] && rm -f "$autostart"
    say "Removed Safay from $dir."
    say "Your vault and settings stay in $data/$app_id; delete that folder to remove them too."
    exit 0
  fi

  for tool in curl tar sed mktemp; do
    command -v "$tool" >/dev/null || die "Required command missing: $tool"
  done
  if command -v sha256sum >/dev/null; then sha256() { sha256sum "$1" | cut -d ' ' -f 1; }
  elif command -v shasum >/dev/null; then sha256() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
  else die 'Required command missing: sha256sum'; fi
  case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) die "Safay has no Linux build for $(uname -m)." ;;
  esac
  platform="linux-$arch"

  # Safay is built on Ubuntu 24.04: it needs glibc 2.39 and GTK 4.14 or newer.
  unsupported() { die "$1 Safay runs on Ubuntu 24.04, Debian 13, Fedora 40, openSUSE Tumbleweed, Arch Linux and newer."; }
  # Whether version $1 (major.minor) is older than $2.
  older() {
    set -- "${1%%.*}" "$(printf '%s.0' "${1#*.}" | cut -d . -f 1)" "${2%%.*}" "$(printf '%s.0' "${2#*.}" | cut -d . -f 1)"
    [ "$1" -lt "$3" ] || { [ "$1" -eq "$3" ] && [ "$2" -lt "$4" ]; }
  }
  glibc="$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc \([0-9][0-9]*\.[0-9][0-9]*\).*/\1/p')"
  if [ -n "$glibc" ]; then
    if older "$glibc" 2.39; then unsupported "This system has glibc $glibc; Safay needs 2.39 or newer."; fi
  elif ldd --version 2>&1 | grep -qi musl; then
    unsupported 'This system uses musl; Safay needs glibc.'
  else
    say 'Note: cannot tell which glibc this system has; Safay needs 2.39 or newer.'
  fi
  # GTK's version, from the file its library resolves to: libgtk-4.so.1.<minor * 100 + micro>.<patch>.
  libraries=
  for ldconfig in ldconfig /sbin/ldconfig /usr/sbin/ldconfig; do
    libraries="$("$ldconfig" -p 2>/dev/null)" && [ -n "$libraries" ] && break
  done
  gtk_library="$(printf '%s\n' "$libraries" | sed -n 's/^[[:space:]]*libgtk-4\.so\.1 (.*) => //p' | head -n 1)"
  if [ -n "$gtk_library" ]; then
    gtk_minor="$(basename "$(readlink -f "$gtk_library")" | sed -n 's/^libgtk-4\.so\.1\.\([0-9][0-9]*\)\..*/\1/p')"
    if [ -n "$gtk_minor" ] && [ "$gtk_minor" -lt 1400 ]; then
      unsupported "This system has GTK 4.$((gtk_minor / 100)); Safay needs 4.14 or newer."
    fi
  fi
  # HTTPS only, for the manifest and the archive it names; a mirror given as a local file may be read as one.
  case "$manifest_url" in
    file://*) protocols='=https,file' ;;
    *) protocols='=https' ;;
  esac
  download() { curl --proto "$protocols" --proto-redir '=https' --tlsv1.2 --fail --silent --show-error --location "$@"; }

  work="$(mktemp -d "${TMPDIR:-/tmp}/safay-install.XXXXXXXX")"
  trap 'rm -rf "$work"' 0
  trap 'exit 1' HUP INT TERM

  download "$manifest_url" --output "$work/latest.json" || die "Cannot read the release manifest ($manifest_url)."
  # The manifest without whitespace: `"version":"…"`, and each platform as `"<platform>":{"url":"…","sha256":"…",…}`.
  tr -d ' \t\r\n' < "$work/latest.json" > "$work/manifest"
  version="$(sed -n 's/^{.*"version":"\([0-9][0-9A-Za-z.+-]*\)".*/\1/p' "$work/manifest")"
  block="$(sed -n "s/.*\"$platform\":{\([^}]*\)}.*/\1/p" "$work/manifest")"
  [ -n "$version" ] || die 'The release manifest names no version.'
  [ -n "$block" ] || die "Safay $version has no build for $platform yet."
  url="$(printf '%s' "$block" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')"
  expected="$(printf '%s' "$block" | sed -n 's/.*"sha256":"\([0-9a-fA-F]\{64\}\)".*/\1/p' | tr 'A-F' 'a-f')"
  case "$url" in
    https://*.tar.gz) ;;
    file://*.tar.gz) [ "$protocols" = '=https,file' ] || die 'The release manifest names an archive that is not HTTPS.' ;;
    *) die 'The release manifest names no archive for this system.' ;;
  esac
  [ -n "$expected" ] || die 'The release manifest has no checksum for this system.'

  installed=
  if [ -f "$dir/nsh/assets/nsh-updater.json" ]; then
    installed="$(tr -d ' \t\r\n' < "$dir/nsh/assets/nsh-updater.json" | sed -n 's/.*"version":"\([^"]*\)".*/\1/p')"
  fi
  if [ -n "$installed" ] && [ "$installed" = "$version" ]; then
    say "Safay $version is installed in $dir; installing it again."
  fi

  say "Downloading Safay $version for $platform…"
  download "$url" --output "$work/safay.tar.gz" || die "Cannot download $url"
  [ "$(sha256 "$work/safay.tar.gz")" = "$expected" ] || die 'The download does not match the release manifest; nothing was installed.'
  # Only relative paths inside the archive's Safay/ folder.
  tar -tzf "$work/safay.tar.gz" > "$work/entries" || die 'The download is not a valid archive.'
  if grep -v -e '^Safay/' -e '^Safay$' "$work/entries" >/dev/null || grep -E '(^|/)\.\.(/|$)' "$work/entries" >/dev/null; then
    die 'The archive holds files outside its Safay folder; nothing was installed.'
  fi
  mkdir "$work/unpacked"
  tar -xzf "$work/safay.tar.gz" -C "$work/unpacked" --no-same-owner
  [ -x "$work/unpacked/Safay/safay" ] || die 'The archive holds no Safay executable.'

  # Libraries the system must provide (GTK 4, GStreamer), and the versions of them it has.
  missing=
  if command -v ldd >/dev/null; then
    ldd "$work/unpacked/Safay/safay" > "$work/libraries" 2>&1 || true
    too_old="$(sed -n "s/.*version \`\([^']*\)' not found.*/\1/p" "$work/libraries" | sort -u | tr '\n' ' ')"
    [ -z "$too_old" ] || unsupported "This system's libraries are too old for Safay (it needs ${too_old% }); nothing was installed."
    missing="$(sed -n 's/^[[:space:]]*\([^[:space:]]*\) => not found.*/\1/p' "$work/libraries" | tr '\n' ' ')"
  fi
  # GTK loads OpenGL ES when it starts, and stops without it.
  if [ -n "$libraries" ] && ! printf '%s\n' "$libraries" | grep -q 'libGLESv2\.so\.2 '; then
    missing="${missing}libGLESv2.so.2 "
  fi

  if running; then die 'Safay is running: quit it first (the tray icon menu, "Quit"), then run this again.'; fi
  mkdir -p "$(dirname "$dir")"
  # The new folder takes the old one's place with two renames; the old one is removed after.
  staged="$dir.installing.$$"
  rm -rf "$staged"
  mv "$work/unpacked/Safay" "$staged"
  if [ -e "$dir" ]; then
    holds_safay "$dir" || { rm -rf "$staged"; die "$dir exists and does not hold Safay; nothing was installed."; }
    mv "$dir" "$dir.old.$$"
  fi
  mv "$staged" "$dir"
  rm -rf "$dir.old.$$"

  mkdir -p "$bin"
  if [ ! -e "$bin/safay" ] || [ -L "$bin/safay" ]; then
    ln -sfn "$exe" "$bin/safay"
  else
    say "Note: $bin/safay exists and is not a link; left as it is."
  fi

  # The launcher's entry. Safay adds the link types it opens to it when it starts.
  if [ ! -e "$entry" ] || ours "$entry"; then
    mkdir -p "$(dirname "$entry")"
    case "$exe" in
      *[\"\`\$\\%]*) quoted="$(printf '%s' "$exe" | sed -e 's/[\\"`$]/\\\\&/g' -e 's/%/%%/g')" ;;
      *) quoted="$exe" ;;
    esac
    cat > "$entry.tmp.$$" <<ENTRY
[Desktop Entry]
Type=Application
Name=Safay
Comment=Two-factor authentication codes
Exec="$quoted" %u
TryExec=$exe
Icon=$dir/$app_id.png
StartupWMClass=$app_id
Categories=Utility;Security;
Terminal=false
MimeType=x-scheme-handler/safay;
X-Safay-Installer=true
ENTRY
    mv "$entry.tmp.$$" "$entry"
    command -v update-desktop-database >/dev/null && update-desktop-database "$(dirname "$entry")" >/dev/null 2>&1 || true
  else
    say "Note: $entry belongs to another installation of Safay; left as it is."
  fi

  say "Installed Safay $version in $dir."
  case ":$PATH:" in
    *":$bin:"*) say "Start it from your app launcher, or run: safay" ;;
    *) say "Start it from your app launcher, or run: $exe" ;;
  esac
  if [ -n "$missing" ]; then
    say ""
    say "Safay needs libraries this system does not have: $missing"
    say "Install GTK 4, GStreamer and OpenGL ES with your package manager, for example:"
    say "  Debian, Ubuntu: sudo apt install libgtk-4-1 libgstreamer-plugins-base1.0-0"
    say "  Fedora:         sudo dnf install gtk4 gstreamer1-plugins-base libglvnd-gles"
    say "  openSUSE:       sudo zypper install libgtk-4-1 libgstapp-1_0-0"
    say "  Arch Linux:     sudo pacman -S gtk4 gst-plugins-base-libs"
  fi
}

main "$@"
