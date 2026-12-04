//! Windows "Select on Screen": one still picture of each display, then Safay's own selection over it
//! ([`crate::scan`]), the same way macOS does. GDI reads the desktop of this session; nothing is written to disk and
//! nothing runs in the background. A desktop app may read its own session's screen, so there is no permission prompt.
use safay_app::session::Error;
use std::io::Cursor;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY},
    },
};

/// A rectangle in points: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn inset(&self, by: f32) -> Rect {
        Rect { x: self.x + by, y: self.y + by, w: (self.w - 2.0 * by).max(0.0), h: (self.h - 2.0 * by).max(0.0) }
    }
}

/// One display's picture: its pixels in gray and how many of them a point is.
pub struct Shot {
    gray: image::GrayImage,
    scale: f32,
}

/// A 2FA QR code on a display: where it is (points from the display's top left) and what it adds. Names only, never
/// secrets.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub rect: Rect,
    pub issuer: String,
    pub accounts: usize,
    pub existing: bool,
}

/// A desktop app may read the screen of its own session.
pub fn has_permission() -> bool {
    true
}
pub fn request_permission() {}

/// One monitor in physical pixels, the same space `GetCursorPos` and `GetMonitorInfoW` use, with its scale (pixels per
/// point) and whether it is the primary one.
#[derive(Clone, Copy)]
struct Mon {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
    primary: bool,
}

fn monitors() -> Vec<Mon> {
    let mut list: Vec<Mon> = Vec::new();
    unsafe {
        EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each_monitor), &mut list as *mut Vec<Mon> as LPARAM);
    }
    list.retain(|m| m.w > 0 && m.h > 0 && m.w <= 16384 && m.h <= 16384);
    list
}

unsafe extern "system" fn each_monitor(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> windows_sys::core::BOOL {
    unsafe {
        let list = &mut *(data as *mut Vec<Mon>);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let r = info.rcMonitor;
            let (mut dpi, mut dpi_y) = (96u32, 96u32);
            let scale =
                if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) >= 0 && dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let primary = info.dwFlags & MONITORINFOF_PRIMARY != 0;
            list.push(Mon { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, scale, primary });
        }
        1
    }
}

/// Pairs each display's point bounds with its monitor. NSH gives a display the monitor's pixels divided by its own
/// scale as its size, and its pixel origin divided by the primary monitor's scale as its origin (moved a little where
/// mixed scales would leave gaps). Each display takes the monitor closest to that, size first; a display left without
/// one stays unread instead of dropping every picture.
fn paired(bounds: &[Rect]) -> Vec<Option<Mon>> {
    pair(bounds, &monitors())
}

fn pair(bounds: &[Rect], mons: &[Mon]) -> Vec<Option<Mon>> {
    let primary = mons.iter().find(|m| m.primary).map_or(1.0, |m| m.scale);
    let cost = |b: &Rect, m: &Mon| {
        let size = (m.w as f32 / m.scale - b.w).abs() + (m.h as f32 / m.scale - b.h).abs();
        let place = (m.x as f32 / primary - b.x).abs() + (m.y as f32 / primary - b.y).abs();
        size * 4.0 + place
    };
    let mut pairs: Vec<(f32, usize, usize)> =
        bounds.iter().enumerate().flat_map(|(bi, b)| mons.iter().enumerate().map(move |(mi, m)| (cost(b, m), bi, mi))).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![None; bounds.len()];
    let mut taken = vec![false; mons.len()];
    for (_, bi, mi) in pairs {
        if out[bi].is_none() && !taken[mi] {
            out[bi] = Some(mons[mi]);
            taken[mi] = true;
        }
    }
    out
}

/// The pictures of the displays at `bounds` (screen points, top left origin, as NSH's displays). `None` for one that
/// could not be read.
pub fn snapshot(bounds: &[Rect]) -> Result<Vec<Option<Shot>>, Error> {
    let mons = paired(bounds);
    let mut shots = Vec::with_capacity(bounds.len());
    for (b, m) in bounds.iter().zip(mons) {
        let Some(m) = m else {
            shots.push(None);
            continue;
        };
        let scale = if b.w > 0.0 { m.w as f32 / b.w } else { 1.0 };
        shots.push(grab(m).map(|gray| Shot { gray, scale }));
    }
    Ok(shots)
}

/// The pointer in the same points as `bounds`, so the instructions follow it.
pub fn pointer(bounds: &[Rect]) -> Option<(f32, f32)> {
    let mons = paired(bounds);
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: a plain query; the point is the cursor's.
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return None;
    }
    let (i, mon) = mons.iter().enumerate().find_map(|(i, m)| {
        let m = m.as_ref()?;
        (pt.x >= m.x && pt.x < m.x + m.w && pt.y >= m.y && pt.y < m.y + m.h).then_some((i, *m))
    })?;
    let b = bounds.get(i)?;
    let sx = if mon.w > 0 { b.w / mon.w as f32 } else { 1.0 };
    let sy = if mon.h > 0 { b.h / mon.h as f32 } else { 1.0 };
    Some((b.x + (pt.x - mon.x) as f32 * sx, b.y + (pt.y - mon.y) as f32 * sy))
}

/// One monitor's pixels, top row first, as gray. The desktop DC is this session's screen.
fn grab(m: Mon) -> Option<image::GrayImage> {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, m.w, m.h);
        if memory.is_null() || bitmap.is_null() {
            if !memory.is_null() {
                DeleteDC(memory);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap as HGDIOBJ);
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            return None;
        }
        let previous = SelectObject(memory, bitmap as HGDIOBJ);
        // Layered windows (the taskbar, this app's own) stay in the picture with CAPTUREBLT.
        let copied = BitBlt(memory, 0, 0, m.w, m.h, screen, m.x, m.y, SRCCOPY | CAPTUREBLT);
        // GetDIBits refuses a bitmap that is still selected into a DC.
        SelectObject(memory, previous);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = m.w;
        info.bmiHeader.biHeight = -m.h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = vec![0u8; (m.w as usize) * (m.h as usize) * 4];
        let rows =
            if copied != 0 { GetDIBits(screen, bitmap, 0, m.h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) } else { 0 };
        DeleteObject(bitmap as HGDIOBJ);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        if rows == 0 {
            return None;
        }
        let mut gray = image::GrayImage::new(m.w as u32, m.h as u32);
        for (i, px) in gray.pixels_mut().enumerate() {
            let p = i * 4;
            let (b, g, r) = (pixels[p] as u32, pixels[p + 1] as u32, pixels[p + 2] as u32);
            px.0[0] = ((r * 299 + g * 587 + b * 114) / 1000) as u8;
        }
        Some(gray)
    }
}

/// The 2FA QR codes in a display's picture, top to bottom. Codes that hold no valid account are left out.
pub fn find(shot: &Shot, known: &dyn Fn(&str) -> Vec<bool>) -> Vec<Found> {
    let mut prepared = rqrr::PreparedImage::prepare(shot.gray.clone());
    let placeholders = safay_app::session::placeholders();
    let mut found: Vec<Found> = prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| {
            let corners = grid.bounds;
            let (_, text) = grid.decode().ok()?;
            let text = zeroize::Zeroizing::new(text);
            let valid: Vec<_> = safay_app::core::otpauth::parse_lines(&text, &placeholders).into_iter().filter(|p| p.is_valid()).collect();
            let first = valid.first()?;
            let existing = known(&text);
            let existing = !existing.is_empty() && existing.iter().all(|k| *k);
            let xs = corners.iter().map(|p| p.x as f32);
            let ys = corners.iter().map(|p| p.y as f32);
            let (left, right) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let (top, bottom) = ys.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let s = shot.scale;
            Some(Found {
                rect: Rect { x: left / s, y: top / s, w: (right - left) / s, h: (bottom - top) / s },
                issuer: first.issuer.clone(),
                accounts: valid.len(),
                existing,
            })
        })
        .collect();
    found.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y).then(a.rect.x.total_cmp(&b.rect.x)));
    found.dedup_by(|a, b| a.rect == b.rect);
    found
}

/// The part of a display's picture under `rect` (points) as a gray PNG, at most 4096 pixels a side.
pub fn crop(shot: &Shot, rect: Rect) -> Result<Vec<u8>, Error> {
    let (w, h) = shot.gray.dimensions();
    let s = shot.scale;
    let x0 = ((rect.x * s).floor().max(0.0) as u32).min(w);
    let y0 = ((rect.y * s).floor().max(0.0) as u32).min(h);
    let x1 = (((rect.x + rect.w) * s).ceil().max(0.0) as u32).min(w);
    let y1 = (((rect.y + rect.h) * s).ceil().max(0.0) as u32).min(h);
    if x1 <= x0 || y1 <= y0 {
        return Err(Error::Import);
    }
    let mut part = image::imageops::crop_imm(&shot.gray, x0, y0, x1 - x0, y1 - y0).to_image();
    let longest = part.width().max(part.height());
    if longest > 4096 {
        let f = 4096.0 / longest as f32;
        let (nw, nh) = (((part.width() as f32 * f) as u32).max(1), ((part.height() as f32 * f) as u32).max(1));
        part = image::imageops::resize(&part, nw, nh, image::imageops::FilterType::Triangle);
    }
    let mut out = Cursor::new(Vec::new());
    part.write_to(&mut out, image::ImageFormat::Png).map_err(|_| Error::Import)?;
    Ok(out.into_inner())
}

/// There is no separate system crosshair: the pictures are Safay's own. `None` when they could not be read.
pub async fn capture() -> Result<Option<Vec<u8>>, Error> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen() -> Shot {
        let code = |uri: &str| {
            let qr = qrcode::QrCode::new(uri.as_bytes()).unwrap();
            qr.render::<image::Luma<u8>>().quiet_zone(true).min_dimensions(240, 240).build()
        };
        let mut gray = image::GrayImage::from_pixel(1600, 1000, image::Luma([255]));
        image::imageops::overlay(
            &mut gray,
            &code("otpauth://totp/Example:alice@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example"),
            900,
            400,
        );
        image::imageops::overlay(&mut gray, &code("https://example.com/"), 100, 100);
        Shot { gray, scale: 2.0 }
    }
    #[test]
    #[ignore = "needs a signed-in desktop session"]
    fn the_session_screen_can_be_read() {
        let mons = monitors();
        assert!(!mons.is_empty(), "no monitor");
        let gray = grab(mons[0]).expect("the screen could not be read");
        assert!(gray.width() > 100 && gray.height() > 100);
    }
    #[test]
    fn displays_pair_with_their_monitors_at_mixed_scales() {
        let mon = |x, y, w, h, scale, primary| Mon { x, y, w, h, scale, primary };
        // A 4K monitor at 150% on the right of a 1080p one at 100%, the primary.
        let mons = [mon(1920, 0, 3840, 2160, 1.5, false), mon(0, 0, 1920, 1080, 1.0, true)];
        let bounds = [
            Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 },
            Rect { x: 1920.0, y: 0.0, w: 2560.0, h: 1440.0 },
            Rect { x: 9000.0, y: 0.0, w: 10.0, h: 10.0 },
        ];
        let paired = pair(&bounds, &mons);
        assert_eq!(paired[0].map(|m| m.w), Some(1920));
        assert_eq!(paired[1].map(|m| m.w), Some(3840));
        assert!(paired[2].is_none());
    }
    #[test]
    fn finds_only_2fa_codes_in_points() {
        let found = find(&screen(), &|_| vec![false]);
        assert_eq!(found.len(), 1);
        let f = &found[0];
        assert_eq!((f.issuer.as_str(), f.accounts), ("Example", 1));
        assert!(f.rect.x > 450.0 && f.rect.x < 480.0 && f.rect.y > 200.0 && f.rect.y < 230.0, "{:?}", f.rect);
        assert!(f.rect.w > 80.0 && f.rect.w < 120.0, "{:?}", f.rect);
        assert!(!f.existing);
        assert!(find(&screen(), &|_| vec![true])[0].existing);
    }
    #[test]
    fn a_crop_reads_back() {
        let shot = screen();
        let png = crop(&shot, Rect { x: 440.0, y: 190.0, w: 140.0, h: 140.0 }).unwrap();
        let text = crate::platform::files::decode_qr(&png).unwrap();
        assert!(text.starts_with("otpauth://totp/Example:"));
        assert!(crop(&shot, Rect { x: 2000.0, y: 0.0, w: 10.0, h: 10.0 }).is_err());
    }
}
