//! Windows camera scanning for "Use Camera" (NSH has no camera API). Media Foundation reads RGB frames on a worker
//! thread; each becomes a small mirrored JPEG preview and, every few frames, a grayscale image for `rqrr`. The UI
//! polls `poll()`. Nothing is written to disk, and `stop` releases the device. A desktop app uses the camera when
//! Settings allows desktop apps to; a refusal is reported as denied. [`present`] lists cameras without opening one, so
//! Add Account can dim "Use Camera" when none is attached. Each `start` is a session of its own: a reader
//! from an earlier one stops at its next frame and leaves the new session's state alone.
use base64::Engine;
use safay_app::Zeroizing;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
    },
    core::Interface,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraError {
    /// Settings does not let desktop apps use the camera.
    Denied,
    /// No camera, or it could not be opened.
    Unavailable,
}

#[derive(Default)]
pub struct Poll {
    pub frame: Option<String>,
    pub ready: bool,
    pub error: Option<CameraError>,
    pub result: Option<Zeroizing<String>>,
}

#[derive(Default)]
struct Shared {
    frame: Option<String>,
    ready: bool,
    error: Option<CameraError>,
    result: Option<Zeroizing<String>>,
    last_text: Option<Zeroizing<String>>,
    last_preview: Option<Instant>,
    /// The session these fields belong to; 0 while stopped.
    session: u64,
    frames: u64,
}
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// The last session started.
static SESSIONS: AtomicU64 = AtomicU64::new(0);
/// The last answer from [`present`]: `None` until a check has finished.
static CACHED_PRESENT: Mutex<Option<bool>> = Mutex::new(None);

fn with_shared<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Shared::default))
}

/// Runs `f` while `session` is the current one; `None` once it is not.
fn in_session<R>(session: u64, f: impl FnOnce(&mut Shared) -> R) -> Option<R> {
    with_shared(|s| (s.session == session).then(|| f(s)))
}

fn running(session: u64) -> bool {
    in_session(session, |_| ()).is_some()
}

pub fn start() {
    let session = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
    with_shared(|s| *s = Shared { session, ..Default::default() });
    std::thread::spawn(move || {
        let result = capture(session);
        in_session(session, |s| {
            if let Err(error) = result {
                s.error = Some(error);
            }
            s.session = 0;
        });
    });
}

pub fn stop() {
    with_shared(|s| *s = Shared::default());
}

pub fn poll() -> Poll {
    with_shared(|s| Poll { frame: s.frame.clone(), ready: s.ready, error: s.error, result: s.result.take() })
}

fn denied(err: &windows::core::Error) -> bool {
    err.code().0 == 0x8007_0005u32 as i32
}

/// The last check, if one has finished. Add Account reads this so "Use Camera" can start dimmed.
pub fn cached_present() -> Option<bool> {
    *CACHED_PRESENT.lock().unwrap_or_else(|e| e.into_inner())
}

fn remember(found: bool) -> bool {
    *CACHED_PRESENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
    found
}

/// Whether a camera is attached. Lists video devices and does not open one or ask for permission.
/// True when Settings hides them, or the check itself fails: the card stays usable and the press reports why.
pub fn present() -> bool {
    let found = (|| {
        let _setup = SessionSetup::new().ok()?;
        Some(!video_sources().ok()?.is_empty())
    })()
    .unwrap_or(true);
    remember(found)
}

/// `CoInitializeEx` and `MFStartup` for this thread, released together.
struct SessionSetup;
impl SessionSetup {
    fn new() -> Result<Self, CameraError> {
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return Err(CameraError::Unavailable);
            }
            if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
                CoUninitialize();
                return Err(CameraError::Unavailable);
            }
        }
        Ok(Self)
    }
}
impl Drop for SessionSetup {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// Video capture devices, in the order Media Foundation returns them. Empty when none are attached.
fn video_sources() -> Result<Vec<IMFActivate>, CameraError> {
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1).map_err(|_| CameraError::Unavailable)?;
        let attributes = attributes.ok_or(CameraError::Unavailable)?;
        attributes
            .SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)
            .map_err(|e| if denied(&e) { CameraError::Denied } else { CameraError::Unavailable })?;
        let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        if let Err(error) = MFEnumDeviceSources(&attributes, &mut activates, &mut count) {
            // No device is an empty list, the same as a successful enumeration of nothing. A refusal stays a refusal.
            if error.code() == MF_E_NO_CAPTURE_DEVICES_AVAILABLE {
                return Ok(Vec::new());
            }
            return Err(if denied(&error) { CameraError::Denied } else { CameraError::Unavailable });
        }
        if activates.is_null() {
            return Ok(Vec::new());
        }
        let mut list = Vec::with_capacity(count as usize);
        for i in 0..count {
            let slot = activates.add(i as usize);
            if let Some(activate) = (*slot).clone() {
                list.push(activate);
            }
            std::ptr::drop_in_place(slot);
        }
        CoTaskMemFree(Some(activates.cast()));
        Ok(list)
    }
}

fn capture(session: u64) -> Result<(), CameraError> {
    let _setup = SessionSetup::new()?;
    unsafe { read_frames(session) }
}

unsafe fn read_frames(session: u64) -> Result<(), CameraError> {
    unsafe {
        let activate = video_sources()?.into_iter().next().ok_or(CameraError::Unavailable)?;
        let source: IMFMediaSource =
            activate.ActivateObject().map_err(|e| if denied(&e) { CameraError::Denied } else { CameraError::Unavailable })?;
        // Cameras deliver NV12, YUY2 or MJPG; the reader's video processing converts them to the RGB32 asked for below.
        let mut options = None;
        MFCreateAttributes(&mut options, 1).map_err(|_| CameraError::Unavailable)?;
        let options = options.ok_or(CameraError::Unavailable)?;
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).map_err(|_| CameraError::Unavailable)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, &options)
            .map_err(|e| if denied(&e) { CameraError::Denied } else { CameraError::Unavailable })?;
        let media_type = MFCreateMediaType().map_err(|_| CameraError::Unavailable)?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|_| CameraError::Unavailable)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(|_| CameraError::Unavailable)?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader
            .SetCurrentMediaType(stream, None, &media_type)
            .map_err(|e| if denied(&e) { CameraError::Denied } else { CameraError::Unavailable })?;
        let current = reader.GetCurrentMediaType(stream).map_err(|_| CameraError::Unavailable)?;
        let current: IMFAttributes = current.cast().map_err(|_| CameraError::Unavailable)?;
        let packed = current.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|_| CameraError::Unavailable)?;
        let (w, h) = ((packed >> 32) as usize, packed as u32 as usize);
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(CameraError::Unavailable);
        }
        // Rows top down unless the type says bottom up (a negative stride); a 2-D buffer tells its own.
        let bottom_up = current.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|stride| (stride as i32) < 0);
        while running(session) {
            let mut flags = 0u32;
            let mut sample = None;
            if reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample)).is_err() {
                return Err(CameraError::Unavailable);
            }
            if flags & (MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                return Err(CameraError::Unavailable);
            }
            let Some(sample) = sample else { continue };
            let buffer = sample.ConvertToContiguousBuffer().map_err(|_| CameraError::Unavailable)?;
            // A 2-D buffer gives its first row and its pitch (negative for rows bottom up).
            if let Ok(planar) = buffer.cast::<IMF2DBuffer>() {
                let mut first = std::ptr::null_mut();
                let mut pitch = 0i32;
                if planar.Lock2D(&mut first, &mut pitch).is_ok() {
                    if !first.is_null() && pitch.unsigned_abs() as usize >= w * 4 {
                        on_frame(session, &Rows { first, pitch: pitch as isize, width: w }, w, h);
                    }
                    let _ = planar.Unlock2D();
                    continue;
                }
            }
            let mut data = std::ptr::null_mut();
            let mut len = 0u32;
            if buffer.Lock(&mut data, None, Some(&mut len)).is_ok() && !data.is_null() {
                if len as usize >= w * h * 4 {
                    let row = (w * 4) as isize;
                    let (first, pitch) = if bottom_up { (data.offset(row * (h as isize - 1)), -row) } else { (data, row) };
                    on_frame(session, &Rows { first, pitch, width: w }, w, h);
                }
                let _ = buffer.Unlock();
            }
        }
        let _ = source.Shutdown();
        Ok(())
    }
}

/// A locked frame's BGRA rows, the top one first.
struct Rows {
    first: *mut u8,
    pitch: isize,
    width: usize,
}
impl Rows {
    fn row(&self, y: usize) -> &[u8] {
        // SAFETY: the buffer stays locked while `Rows` is used, and holds `height` rows of `pitch` bytes from `first`
        // (checked by the caller), each at least `width * 4` bytes long.
        unsafe { std::slice::from_raw_parts(self.first.offset(self.pitch * y as isize), self.width * 4) }
    }
}

fn on_frame(session: u64, rows: &Rows, w: usize, h: usize) {
    // The preview at most every 80 ms; a decode every third frame.
    let Some((due, decode)) = in_session(session, |s| {
        s.ready = true;
        let due = s.last_preview.is_none_or(|t| t.elapsed() >= Duration::from_millis(80));
        if due {
            s.last_preview = Some(Instant::now());
        }
        s.frames += 1;
        (due, s.frames % 3 == 1)
    }) else {
        return;
    };
    if due && let Some(uri) = jpeg(&preview(rows, w, h), w / 2, h / 2) {
        in_session(session, |s| s.frame = Some(uri));
    }
    if decode && let Some(gray) = image::GrayImage::from_raw(w as u32, h as u32, luma(rows, w, h).to_vec()) {
        let mut prepared = rqrr::PreparedImage::prepare(gray);
        for grid in prepared.detect_grids() {
            if let Ok((_, text)) = grid.decode() {
                let text = Zeroizing::new(text);
                in_session(session, |s| {
                    if s.last_text.as_ref() != Some(&text) {
                        s.last_text = Some(text.clone());
                        s.result = Some(text);
                    }
                });
                break;
            }
        }
    }
}

/// Full-size luma, for decoding.
fn luma(rows: &Rows, w: usize, h: usize) -> Zeroizing<Vec<u8>> {
    let mut luma = Zeroizing::new(vec![0u8; w * h]);
    for y in 0..h {
        let line = rows.row(y);
        for x in 0..w {
            let (b, g, r) = (line[x * 4] as u32, line[x * 4 + 1] as u32, line[x * 4 + 2] as u32);
            luma[y * w + x] = ((r * 299 + g * 587 + b * 114) / 1000) as u8;
        }
    }
    luma
}

/// A half-size RGB preview, mirrored as a camera preview is.
fn preview(rows: &Rows, w: usize, h: usize) -> Zeroizing<Vec<u8>> {
    let (pw, ph) = (w / 2, h / 2);
    let mut preview = Zeroizing::new(vec![0u8; pw * ph * 3]);
    for y in 0..ph {
        let line = rows.row(y * 2);
        for x in 0..pw {
            let source = (w - 1 - x * 2) * 4;
            let target = (y * pw + x) * 3;
            preview[target] = line[source + 2];
            preview[target + 1] = line[source + 1];
            preview[target + 2] = line[source];
        }
    }
    preview
}

fn jpeg(rgb: &[u8], w: usize, h: usize) -> Option<String> {
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return None;
    }
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 70);
    image::ImageEncoder::write_image(encoder, rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn presence_is_remembered() {
        let found = super::present();
        assert_eq!(super::cached_present(), Some(found));
    }
}
