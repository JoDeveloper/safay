//! Running from an AppImage. The executable sits in the image's mount, a read-only folder under `/tmp` that is gone
//! once Safay quits, so whatever starts Safay later has to name the image itself (`$APPIMAGE`): the desktop entry that
//! opens Safay's links and by which the GlobalShortcuts portal knows it, and the autostart entry of "Launch at Login".
//! NSH's runner writes both for its own executable, the mount's; inside an image Safay writes them for the image
//! instead, before the runner starts, and the runner leaves an entry that starts another program as it is. Updates are
//! offered as a download of the new version's image, which the user puts in place of this one (`updates`).
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// The key that marks an entry Safay wrote for an image, which it may rewrite.
const MARK: &str = "X-Safay-AppImage";
/// The key that marks an entry NSH's runner wrote, which an image's may replace.
const NSH_MARK: &str = "X-NSH-Generated";

/// The image Safay runs from; `None` outside one.
pub fn image() -> Option<&'static Path> {
    static IMAGE: OnceLock<Option<PathBuf>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
            let mount = PathBuf::from(std::env::var_os("APPDIR")?);
            // Only the image's own runtime sets both for this executable; a program it started inherits them.
            let exe = std::env::current_exe().ok()?;
            (image.is_absolute() && image.is_file() && exe.starts_with(&mount)).then_some(image)
        })
        .as_deref()
}

/// Writes the desktop entry for the image (`$XDG_DATA_HOME/applications/<app id>.desktop`) when there is none, NSH
/// wrote it or it is an image's, and makes Safay the default for `schemes` no application handles yet. The icon is
/// copied next to the user's icons, since the mount's is gone with it. Inside an image only; failures leave links and
/// global shortcuts as NSH's runner sets them up.
pub fn register(app_id: &str, name: &str, schemes: &[String]) {
    let Some(image) = image() else { return };
    // An image moved since "Launch at Login" was turned on: its autostart entry follows it.
    if let Ok(text) = fs::read_to_string(autostart(app_id))
        && value(&text, MARK).is_some_and(|v| v == "true")
        && value(&text, "TryExec").is_none_or(|v| Path::new(&unescape(&v)) != image)
    {
        let _ = set_launch_at_login(app_id, name, true);
    }
    let data = data_home();
    let dir = data.join("applications");
    let path = dir.join(format!("{app_id}.desktop"));
    let current = fs::read_to_string(&path).ok();
    if current.as_deref().is_some_and(|text| !rewritable(text)) {
        return;
    }
    let icon = std::env::var_os("APPDIR").map(|mount| PathBuf::from(mount).join(format!("{app_id}.png"))).filter(|p| p.is_file());
    let icon = icon.and_then(|from| {
        let to = data.join("icons").join(format!("{app_id}.png"));
        fs::create_dir_all(to.parent()?).ok()?;
        (fs::read(&to).ok() == fs::read(&from).ok() || fs::copy(&from, &to).is_ok()).then_some(to)
    });
    let Some(text) = entry(app_id, name, image, schemes, icon.as_deref()) else { return };
    // An unchanged entry was registered at an earlier launch: nothing is asked of the desktop then, so a launch runs no
    // `xdg-mime` (a shell script each time).
    if current.as_deref() == Some(text.as_str()) {
        return;
    }
    let unhandled: Vec<&String> = schemes.iter().filter(|scheme| !handled(scheme)).collect();
    if write_atomically(&path, &text).is_err() {
        return;
    }
    if dir.join("mimeinfo.cache").exists() {
        let _ = std::process::Command::new("update-desktop-database").arg(&dir).status();
    }
    for scheme in unhandled {
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", &format!("{app_id}.desktop"), &format!("x-scheme-handler/{scheme}")])
            .status();
    }
}

/// Whether "Launch at Login" is on: the autostart entry is the image's and starts this image.
pub fn launch_at_login(app_id: &str) -> bool {
    let Some(image) = image() else { return false };
    fs::read_to_string(autostart(app_id)).is_ok_and(|text| {
        value(&text, MARK).is_some_and(|v| v == "true")
            && value(&text, "TryExec").is_some_and(|v| Path::new(&unescape(&v)) == image)
            && value(&text, "Hidden").is_none_or(|v| v != "true")
            && value(&text, "X-GNOME-Autostart-enabled").is_none_or(|v| v != "false")
    })
}

/// Turns "Launch at Login" on (an autostart entry that starts this image) or off (removes it when it is an image's or
/// NSH's).
pub fn set_launch_at_login(app_id: &str, name: &str, on: bool) -> io::Result<()> {
    let Some(image) = image() else { return Err(io::ErrorKind::Unsupported.into()) };
    let path = autostart(app_id);
    if on {
        let text = entry(app_id, name, image, &[], None).ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
        write_atomically(&path, &text)
    } else {
        match fs::read_to_string(&path) {
            Ok(text) if rewritable(&text) => fs::remove_file(&path),
            Ok(_) => Err(io::Error::other("the autostart entry belongs to another installation")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// The update to download in place of this image: the new version's image, beside its archive (`Safay-<version>-linux-
/// <arch>.tar.gz`, which the update manifest names) in the same release.
pub fn image_url(archive_url: &str) -> Option<String> {
    let base = archive_url.strip_suffix(".tar.gz")?;
    base.rsplit('/').next().is_some_and(|file| file.contains("-linux-")).then(|| format!("{base}.AppImage"))
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_default()
}

fn autostart(app_id: &str) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_default()
        .join("autostart")
        .join(format!("{app_id}.desktop"))
}

/// Whether Safay may replace or remove the entry `text`: an image's or NSH's runner's, not one a package or the user
/// wrote.
fn rewritable(text: &str) -> bool {
    [MARK, NSH_MARK].iter().any(|key| value(text, key).is_some_and(|v| v == "true"))
}

/// Whether some application opens `scheme` links already (`xdg-mime`, which asks the desktop's own).
fn handled(scheme: &str) -> bool {
    std::process::Command::new("xdg-mime")
        .args(["query", "default", &format!("x-scheme-handler/{scheme}")])
        .output()
        .is_ok_and(|out| out.status.success() && !String::from_utf8_lossy(&out.stdout).trim().is_empty())
}

/// The entry starting `image` (with the link it opens, `%u`, when it opens `schemes`); `None` for a path no entry can
/// hold (a line break).
fn entry(app_id: &str, name: &str, image: &Path, schemes: &[String], icon: Option<&Path>) -> Option<String> {
    let image = image.to_str()?;
    if [image, app_id, name].iter().any(|s| s.contains(['\n', '\r'])) {
        return None;
    }
    let mut text = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={}{}\nTryExec={}\n",
        escape(name),
        escape(&exec_arg(image)).replace('%', "%%"),
        if schemes.is_empty() { "" } else { " %u" },
        escape(image),
    );
    if let Some(icon) = icon.and_then(Path::to_str).filter(|p| !p.contains(['\n', '\r'])) {
        text.push_str(&format!("Icon={}\n", escape(icon)));
    }
    text.push_str(&format!("StartupWMClass={}\nCategories=Utility;Security;\nTerminal=false\n", escape(app_id)));
    if !schemes.is_empty() {
        let types: String = schemes.iter().map(|s| format!("x-scheme-handler/{s};")).collect();
        text.push_str(&format!("MimeType={types}\n"));
    }
    text.push_str(&format!("{MARK}=true\n"));
    Some(text)
}

/// An `Exec` argument quoted as the specification asks.
fn exec_arg(arg: &str) -> String {
    let mut quoted = String::from('"');
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// A key file's string escapes.
fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\t', "\\t")
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The last value of `key` in the `[Desktop Entry]` group, as GLib's key files read it.
fn value(text: &str, key: &str) -> Option<String> {
    let mut in_entry = false;
    let mut found = None;
    for line in text.lines() {
        let line = line.trim_ascii();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry
            && let Some((k, v)) = line.split_once('=')
            && k.trim_ascii_end() == key
        {
            found = Some(v.trim_ascii_start().to_owned());
        }
    }
    found
}

fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(dir)?;
    let temporary = dir.join(format!(".{}.{}", path.file_name().and_then(|n| n.to_str()).unwrap_or("entry"), std::process::id()));
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_starts_the_image_and_opens_the_schemes() {
        let schemes = vec!["safay".to_owned(), "db-abc".to_owned()];
        let text = entry("com.gicek.safay", "Safay", Path::new("/home/a/Apps/Safay $1 100%.AppImage"), &schemes, None).unwrap();
        assert!(text.contains("Exec=\"/home/a/Apps/Safay \\\\$1 100%%.AppImage\" %u\n"), "{text}");
        assert!(text.contains("TryExec=/home/a/Apps/Safay $1 100%.AppImage\n"));
        assert!(text.contains("MimeType=x-scheme-handler/safay;x-scheme-handler/db-abc;\n"));
        assert_eq!(value(&text, MARK).as_deref(), Some("true"));
        assert!(rewritable(&text));
        assert_eq!(unescape(&value(&text, "TryExec").unwrap()), "/home/a/Apps/Safay $1 100%.AppImage");
    }

    #[test]
    fn an_autostart_entry_has_no_link_code() {
        let text = entry("com.gicek.safay", "Safay", Path::new("/opt/Safay.AppImage"), &[], None).unwrap();
        assert!(text.contains("Exec=\"/opt/Safay.AppImage\"\n"));
        assert!(!text.contains("MimeType"));
    }

    #[test]
    fn line_breaks_make_no_entry() {
        assert!(entry("a", "Safay", Path::new("/tmp/a\nb"), &[], None).is_none());
    }

    #[test]
    fn only_entries_of_an_image_or_nsh_are_rewritten() {
        assert!(rewritable("[Desktop Entry]\nExec=a\nX-NSH-Generated=true\n"));
        assert!(!rewritable("[Desktop Entry]\nExec=/usr/bin/safay\n"));
        assert!(!rewritable("[Other]\nX-Safay-AppImage=true\n"));
    }

    #[test]
    fn the_image_download_sits_beside_the_archive() {
        assert_eq!(
            image_url("https://example.com/download/Safay-1.6.0-linux-x86_64.tar.gz").as_deref(),
            Some("https://example.com/download/Safay-1.6.0-linux-x86_64.AppImage")
        );
        assert_eq!(image_url("https://example.com/Safay-1.6.0-macos-aarch64.tar.gz"), None);
        assert_eq!(image_url("https://example.com/Safay.zip"), None);
    }
}
