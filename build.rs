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
/// Windows (MSVC): embeds the application icon (`RT_GROUP_ICON` 1) and `VS_VERSION_INFO` (`RT_VERSION` 1) into a
/// compiled resource file (`.res`) that the MSVC linker takes directly, with no `rc.exe` dependency. The icon images
/// come from `assets/windows/icon.ico` (`scripts/windows_icons.py`); the version block sets `ProductName`,
/// `ProductVersion`, `FileVersion`, and related PE metadata required by Explorer and Authenticode signing policies.
fn windows_resources() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let icon = "assets/windows/icon.ico";
    println!("cargo:rerun-if-changed={icon}");
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const RT_VERSION: u16 = 16;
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
    fn utf16z(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }
    fn pad4(buf: &mut Vec<u8>) {
        buf.resize(buf.len().next_multiple_of(4), 0);
    }
    fn version_block(key: &str, value: &[u8], value_len_field: u16, is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&value_len_field.to_le_bytes());
        buf.extend_from_slice(&(if is_text { 1u16 } else { 0u16 }).to_le_bytes());
        buf.extend_from_slice(&utf16z(key));
        if !value.is_empty() || !children.is_empty() {
            pad4(&mut buf);
        }
        buf.extend_from_slice(value);
        for (i, child) in children.iter().enumerate() {
            if i == 0 {
                pad4(&mut buf);
            }
            buf.extend_from_slice(child);
            if i + 1 < children.len() {
                pad4(&mut buf);
            }
        }
        let len = u16::try_from(buf.len()).expect("VS_VERSIONINFO block fits in u16");
        buf[0..2].copy_from_slice(&len.to_le_bytes());
        buf
    }
    fn version_info(version: &str) -> Vec<u8> {
        let mut nums = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
        let (major, minor, patch, build) =
            (nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0));
        let ver_ms = (u32::from(major) << 16) | u32::from(minor);
        let ver_ls = (u32::from(patch) << 16) | u32::from(build);
        let mut fixed = Vec::with_capacity(52);
        for word in [
            0xFEEF_04BDu32, // dwSignature
            0x0001_0000,    // dwStrucVersion
            ver_ms,         // dwFileVersionMS
            ver_ls,         // dwFileVersionLS
            ver_ms,         // dwProductVersionMS
            ver_ls,         // dwProductVersionLS
            0x0000_003F,    // dwFileFlagsMask
            0x0000_0000,    // dwFileFlags
            0x0004_0004,    // dwFileOS (VOS_NT_WINDOWS32)
            0x0000_0001,    // dwFileType (VFT_APP)
            0x0000_0000,    // dwFileSubtype
            0x0000_0000,    // dwFileDateMS
            0x0000_0000,    // dwFileDateLS
        ] {
            fixed.extend_from_slice(&word.to_le_bytes());
        }
        let strings: Vec<Vec<u8>> = [
            ("CompanyName", "Safay"),
            ("FileDescription", "Safay"),
            ("FileVersion", version),
            ("InternalName", "safay"),
            ("LegalCopyright", "Copyright (c) 2026 gicek.com"),
            ("OriginalFilename", "safay.exe"),
            ("ProductName", "Safay"),
            ("ProductVersion", version),
        ]
        .into_iter()
        .map(|(k, v)| {
            let val = utf16z(v);
            version_block(k, &val, (val.len() / 2) as u16, true, &[])
        })
        .collect();
        let table = version_block("040904b0", &[], 0, true, &strings);
        let string_file_info = version_block("StringFileInfo", &[], 0, true, &[table]);
        let translation = [0x09u8, 0x04, 0xb0, 0x04];
        let var = version_block("Translation", &translation, translation.len() as u16, false, &[]);
        let var_file_info = version_block("VarFileInfo", &[], 0, true, &[var]);
        version_block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[string_file_info, var_file_info])
    }

    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut res = vec![0, 0, 0, 0, 0x20, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0];
    res.resize(32, 0);
    for (index, data) in images.iter().enumerate() {
        entry(&mut res, RT_ICON, index as u16 + 1, 0x1010, data);
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    entry(&mut res, RT_VERSION, 1, 0x0030, &version_info(&version));
    let path = Path::new(&env::var_os("OUT_DIR").expect("Cargo output")).join("safay.res");
    fs::write(&path, res).expect("write the Windows resource file");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// Windows 10 is the oldest system the loader will start (`/SUBSYSTEM:WINDOWS,10.0`). Version 1809 is checked at
/// startup. The manifest names Windows 10 and 11 as supported, and turns on per-monitor DPI and long paths; it does
/// not ask for a newer system. NSH's Win32 backend needs 1809.
fn windows_target() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut parts: Vec<_> = version.split('.').take(4).collect();
    while parts.len() < 4 {
        parts.push("0");
    }
    let quad = parts.join(".");
    let manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="com.gicek.safay" version="{quad}" processorArchitecture="*"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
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
"#
    );
    let path = Path::new(&env::var_os("OUT_DIR").expect("Cargo output")).join("safay.manifest");
    fs::write(&path, manifest).expect("write the application manifest");
    println!("cargo:rustc-link-arg-bins=/SUBSYSTEM:WINDOWS,10.0");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", path.display());
}
fn main() {
    nsh_revision();
    cloud_keys();
    windows_resources();
    windows_target();
    println!("cargo:rerun-if-changed=assets");
    let staged = std::path::PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output")).join("assets/@safay");
    copy_tree(Path::new("assets"), &staged);
}
