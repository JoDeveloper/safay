//! Stage immutable public assets for direct cargo runs, using NSH's asset namespace.
use std::{env, fs, path::Path};
fn copy_tree(source: &Path, dest: &Path) {
    fs::create_dir_all(dest).expect("asset directory");
    for entry in fs::read_dir(source).expect("public assets") {
        let entry = entry.expect("asset entry");
        let target = dest.join(entry.file_name());
        if entry.file_type().expect("asset type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("stage asset");
        }
    }
}
/// Public OAuth client IDs and their redirect URIs from the local, untracked `cloud-keys.toml`
/// (`cloud-keys.example.toml` describes it), exposed to the app as compile-time variables. A missing file or empty
/// client ID hides that service (SECURITY.md, Network); a client ID without the values that go with it stops the
/// build.
fn cloud_keys() {
    println!("cargo:rerun-if-changed=cloud-keys.toml");
    let Ok(text) = fs::read_to_string("cloud-keys.toml") else { return };
    let mut section = String::new();
    let mut seen = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_owned();
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').trim();
            let name = match (section.as_str(), key.trim()) {
                ("dropbox", "app_key") => "SAFAY_DROPBOX_APP_KEY",
                ("microsoft", "client_id") => "SAFAY_MICROSOFT_CLIENT_ID",
                ("google", "client_id") => "SAFAY_GOOGLE_CLIENT_ID",
                ("dropbox", "redirect_uri") => "SAFAY_DROPBOX_REDIRECT_URI",
                ("microsoft", "redirect_uri") => "SAFAY_MICROSOFT_REDIRECT_URI",
                ("google", "redirect_uri") => "SAFAY_GOOGLE_REDIRECT_URI",
                ("google", "folder_name") => "SAFAY_GOOGLE_FOLDER_NAME",
                ("google.desktop", "client_id") => "SAFAY_GOOGLE_DESKTOP_CLIENT_ID",
                ("google.desktop", "client_secret") => "SAFAY_GOOGLE_DESKTOP_CLIENT_SECRET",
                ("google.desktop", "redirect_uri") => "SAFAY_GOOGLE_DESKTOP_REDIRECT_URI",
                _ => continue,
            };
            // A redirect URI also has its scheme separator and path; a folder name may have spaces.
            let allowed = match name {
                "SAFAY_GOOGLE_FOLDER_NAME" => "-._ ",
                name if name.ends_with("_REDIRECT_URI") => "-._:/",
                _ => "-._",
            };
            if !value.is_empty() && value != "false" && value.chars().all(|c| c.is_ascii_alphanumeric() || allowed.contains(c)) {
                println!("cargo:rustc-env={name}={value}");
                seen.push(name);
            }
        }
    }
    for (id, needed, entry, key) in [
        ("SAFAY_DROPBOX_APP_KEY", "SAFAY_DROPBOX_REDIRECT_URI", "[dropbox] app_key", "a redirect_uri"),
        ("SAFAY_MICROSOFT_CLIENT_ID", "SAFAY_MICROSOFT_REDIRECT_URI", "[microsoft] client_id", "a redirect_uri"),
        ("SAFAY_GOOGLE_CLIENT_ID", "SAFAY_GOOGLE_REDIRECT_URI", "[google] client_id", "a redirect_uri"),
        ("SAFAY_GOOGLE_CLIENT_ID", "SAFAY_GOOGLE_FOLDER_NAME", "[google] client_id", "[google] folder_name"),
        ("SAFAY_GOOGLE_DESKTOP_CLIENT_ID", "SAFAY_GOOGLE_DESKTOP_CLIENT_SECRET", "[google.desktop] client_id", "client_secret"),
        ("SAFAY_GOOGLE_DESKTOP_CLIENT_ID", "SAFAY_GOOGLE_DESKTOP_REDIRECT_URI", "[google.desktop] client_id", "redirect_uri"),
        ("SAFAY_GOOGLE_DESKTOP_CLIENT_ID", "SAFAY_GOOGLE_FOLDER_NAME", "[google.desktop] client_id", "[google] folder_name"),
    ] {
        assert!(
            !seen.contains(&id) || seen.contains(&needed),
            "cloud-keys.toml: {entry} is set without {key} (see cloud-keys.example.toml)"
        );
    }
}
/// The NSH commit Cargo.lock pins (NSH is tracked from main), shown in Settings → About.
fn nsh_revision() {
    println!("cargo:rerun-if-changed=Cargo.lock");
    let lock = fs::read_to_string("Cargo.lock").unwrap_or_default();
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == "name = \"nsh-core\"" {
            let version = lines.next().and_then(|l| l.strip_prefix("version = \"")).map(|v| v.trim_end_matches('"')).unwrap_or("");
            let commit = lines.next().and_then(|l| l.rsplit_once('#')).map(|(_, c)| c.trim_end_matches('"')).unwrap_or("");
            let short = &commit[..commit.len().min(7)];
            let shown = if short.is_empty() { version.to_owned() } else { format!("{version} ({short})") };
            println!("cargo:rustc-env=SAFAY_NSH_REVISION={shown}");
            return;
        }
    }
}
/// Windows (MSVC): the app's icon as the executable's first icon group (`RT_GROUP_ICON` 1), which NSH's window class
/// loads (`LoadIconW(hinstance, 1)`) and Explorer, the taskbar and shortcuts show. NSH's own packager writes the same
/// resource into its runner; Safay builds its executable with cargo, so the icon is linked in as a compiled resource
/// file (`.res`), which the MSVC linker takes directly. Its images come from `assets/windows/icon.ico`
/// (`scripts/windows_icons.py`), each an `RT_ICON` 1, 2, ...
fn windows_icon() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let icon = "assets/windows/icon.ico";
    println!("cargo:rerun-if-changed={icon}");
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let file = fs::read(icon).expect("assets/windows/icon.ico (scripts/windows_icons.py)");
    let u16_at = |at: usize| u16::from_le_bytes([file[at], file[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
    assert!(file.len() >= 6 && u16_at(0) == 0 && u16_at(2) == 1, "{icon} is not an icon file");
    let count = usize::from(u16_at(4));
    // ICONDIR, then a 16-byte ICONDIRENTRY per image: its first 12 bytes are a GRPICONDIRENTRY's, whose last field is
    // the image's resource id where the file has its offset.
    let mut group = file[..6].to_vec();
    let mut images = Vec::with_capacity(count);
    for index in 0..count {
        let at = 6 + index * 16;
        let (size, offset) = (u32_at(at + 8) as usize, u32_at(at + 12) as usize);
        images.push(&file[offset..offset + size]);
        group.extend_from_slice(&file[at..at + 12]);
        group.extend_from_slice(&(index as u16 + 1).to_le_bytes());
    }
    // A .res file: an empty entry, then each resource's header (numeric type and name: 32 bytes) and its data, each
    // padded to four bytes. Language neutral; moveable, pure and discardable as rc.exe marks icons.
    fn entry(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
        res.extend_from_slice(&(data.len() as u32).to_le_bytes());
        res.extend_from_slice(&32u32.to_le_bytes());
        res.extend_from_slice(&[0xff, 0xff]);
        res.extend_from_slice(&kind.to_le_bytes());
        res.extend_from_slice(&[0xff, 0xff]);
        res.extend_from_slice(&id.to_le_bytes());
        res.extend_from_slice(&0u32.to_le_bytes());
        res.extend_from_slice(&flags.to_le_bytes());
        res.extend_from_slice(&0u16.to_le_bytes());
        res.extend_from_slice(&[0; 8]);
        res.extend_from_slice(data);
        res.resize(res.len().next_multiple_of(4), 0);
    }
    let mut res = vec![0, 0, 0, 0, 0x20, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0];
    res.resize(32, 0);
    for (index, data) in images.iter().enumerate() {
        entry(&mut res, RT_ICON, index as u16 + 1, 0x1010, data);
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    let path = Path::new(&env::var_os("OUT_DIR").expect("Cargo output")).join("icon.res");
    fs::write(&path, res).expect("write the icon resource");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// Windows 10 is the oldest system the loader will start (`/SUBSYSTEM:WINDOWS,10.0`). Version 1809 is checked at
/// startup. The manifest names Windows 10 and 11 as supported, and turns on per-monitor DPI and long paths; it does
/// not ask for a newer system. NSH's Win32 backend needs 1809.
fn windows_target() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="com.gicek.safay" version="1.0.0.0" processorArchitecture="*"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;
    let path = Path::new(&env::var_os("OUT_DIR").expect("Cargo output")).join("safay.manifest");
    fs::write(&path, manifest).expect("write the application manifest");
    println!("cargo:rustc-link-arg-bins=/SUBSYSTEM:WINDOWS,10.0");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", path.display());
}
fn main() {
    nsh_revision();
    cloud_keys();
    windows_icon();
    windows_target();
    println!("cargo:rerun-if-changed=assets");
    let staged = std::path::PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output")).join("assets/@safay");
    copy_tree(Path::new("assets"), &staged);
}
