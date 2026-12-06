//! Windows Hello unlock. A platform passkey's hmac-secret releases a 32-byte key only after Hello succeeds, and that
//! key wraps the 32-byte vault key (AES-GCM, BCrypt). The file keeps the credential id, the salt and the ciphertext.
//! The wrapping key is never stored. Unlocking still opens the vault with the released key, never with a yes or no.
//! Needs WebAuthn API 4 (the assertion carries the hmac-secret); older Windows 10 keeps the switch off.
//!
//! Every prompt runs on one thread of Safay's own ([`on_prompt_thread`]), a single-threaded COM apartment with a
//! message queue. A pool thread may already be in the multithreaded apartment, and there the dialog failed at once.
use base64::Engine;
use safay_app::Zeroizing;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Security::Cryptography::*,
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        LibraryLoader::{GetProcAddress, LoadLibraryW},
        Threading::GetCurrentProcessId,
    },
    UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, EnumWindows, FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
        IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW, SetForegroundWindow,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    Cancelled,
    Fallback,
    Failed,
    Lockout,
    Stale,
}

const API_WITH_HMAC: u32 = 4;
const API_WITH_CREATE_PRF: u32 = 8;
const HMAC_SECRET_VALUES_FLAG: u32 = 0x0010_0000;
const HMAC_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// What `GetProcAddress` returns.
type Proc = unsafe extern "system" fn() -> isize;
type VersionFn = unsafe extern "system" fn() -> u32;
type AvailableFn = unsafe extern "system" fn(*mut i32) -> i32;
type MakeFn = unsafe extern "system" fn(
    HWND,
    *const Rp,
    *const User,
    *const CoseParams,
    *const ClientData,
    *const MakeOptions,
    *mut *mut Attestation,
) -> i32;
type GetFn = unsafe extern "system" fn(HWND, *const u16, *const ClientData, *const GetOptions, *mut *mut Assertion) -> i32;
type FreeAttFn = unsafe extern "system" fn(*mut Attestation);
type FreeAssertFn = unsafe extern "system" fn(*mut Assertion);
type DeleteFn = unsafe extern "system" fn(u32, *const u8) -> i32;
type ListFn = unsafe extern "system" fn(*const ListOptions, *mut *mut CredentialDetailsList) -> i32;
type FreeListFn = unsafe extern "system" fn(*mut CredentialDetailsList);
type GetCancelIdFn = unsafe extern "system" fn(*mut Guid) -> i32;
type CancelOpFn = unsafe extern "system" fn(*const Guid) -> i32;

struct Api {
    version: u32,
    available: AvailableFn,
    make: MakeFn,
    get: GetFn,
    free_att: FreeAttFn,
    free_assert: FreeAssertFn,
    delete: DeleteFn,
    /// Listing the platform's passkeys, to remove the ones a new key replaces. Optional: without it none are removed.
    list: Option<(ListFn, FreeListFn)>,
    /// Canceling an in-flight system prompt when the vault locks. Optional on older DLLs.
    cancel: Option<(GetCancelIdFn, CancelOpFn)>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct Rp {
    version: u32,
    id: *const u16,
    name: *const u16,
    icon: *const u16,
}
#[repr(C)]
struct User {
    version: u32,
    cb_id: u32,
    id: *mut u8,
    name: *const u16,
    icon: *const u16,
    display: *const u16,
}
#[repr(C)]
struct ClientData {
    version: u32,
    cb_json: u32,
    json: *mut u8,
    hash: *const u16,
}
#[repr(C)]
struct CoseParam {
    version: u32,
    kind: *const u16,
    alg: i32,
}
#[repr(C)]
struct CoseParams {
    count: u32,
    params: *mut CoseParam,
}
#[repr(C)]
struct Extension {
    id: *const u16,
    cb: u32,
    data: *mut std::ffi::c_void,
}
#[repr(C)]
struct Extensions {
    count: u32,
    items: *mut Extension,
}
#[repr(C)]
struct Credential {
    version: u32,
    cb_id: u32,
    id: *mut u8,
    kind: *const u16,
}
#[repr(C)]
struct Credentials {
    count: u32,
    items: *mut Credential,
}
#[repr(C)]
struct MakeOptions {
    version: u32,
    timeout: u32,
    exclude: Credentials,
    extensions: Extensions,
    attachment: u32,
    resident: i32,
    user_verification: u32,
    attestation: u32,
    flags: u32,
    cancellation: *mut Guid,
    exclude_list: *mut std::ffi::c_void,
    // Version 4
    enterprise_attestation: u32,
    large_blob_support: u32,
    prefer_resident: i32,
    // Version 5
    browser_private: i32,
    // Version 6
    enable_prf: i32,
    // Version 7
    linked_device: *mut std::ffi::c_void,
    cb_json_ext: u32,
    json_ext: *mut u8,
    // Version 8: evaluate hmac-secret during credential creation (one Hello prompt instead of two).
    prf_global_eval: *mut HmacSalt,
    credential_hints_count: u32,
    credential_hints: *const *const u16,
    third_party_payment: i32,
}
#[repr(C)]
struct HmacSalt {
    cb_first: u32,
    first: *mut u8,
    cb_second: u32,
    second: *mut u8,
}
#[repr(C)]
struct SaltValues {
    global: *mut HmacSalt,
    count: u32,
    list: *mut std::ffi::c_void,
}
#[repr(C)]
struct GetOptions {
    version: u32,
    timeout: u32,
    allow: Credentials,
    extensions: Extensions,
    attachment: u32,
    user_verification: u32,
    flags: u32,
    u2f_app: *const u16,
    u2f_used: *mut i32,
    cancellation: *mut Guid,
    allow_list: *mut std::ffi::c_void,
    large_blob_op: u32,
    cb_large_blob: u32,
    large_blob: *mut u8,
    salts: *mut SaltValues,
    browser_private: i32,
    // Version 7
    linked_device: *mut std::ffi::c_void,
    auto_fill: i32,
    cb_json_ext: u32,
    json_ext: *mut u8,
    // Version 8
    credential_hints_count: u32,
    credential_hints: *const *const u16,
}
/// `WEBAUTHN_GET_CREDENTIALS_OPTIONS`, version 1.
#[repr(C)]
struct ListOptions {
    version: u32,
    rp_id: *const u16,
    browser_private: i32,
}
/// The start of `WEBAUTHN_CREDENTIAL_DETAILS`: only its id is read.
#[repr(C)]
struct CredentialDetails {
    version: u32,
    cb_id: u32,
    id: *mut u8,
}
#[repr(C)]
struct CredentialDetailsList {
    count: u32,
    items: *mut *mut CredentialDetails,
}
#[repr(C)]
struct Attestation {
    version: u32,
    format: *const u16,
    cb_auth_data: u32,
    auth_data: *mut u8,
    cb_attestation: u32,
    attestation: *mut u8,
    decode_type: u32,
    decoded: *mut std::ffi::c_void,
    cb_object: u32,
    object: *mut u8,
    cb_credential: u32,
    credential: *mut u8,
    // Version 2
    extensions: Extensions,
    // Version 3
    used_transport: u32,
    // Version 4
    ep_att: i32,
    large_blob_supported: i32,
    resident_key: i32,
    // Version 5
    prf_enabled: i32,
    // Version 6
    cb_unsigned_ext_outputs: u32,
    unsigned_ext_outputs: *mut u8,
    // Version 7: hmac-secret evaluated at creation time.
    hmac: *mut HmacSalt,
    third_party_payment: i32,
}
#[repr(C)]
struct Assertion {
    version: u32,
    cb_auth_data: u32,
    auth_data: *mut u8,
    cb_signature: u32,
    signature: *mut u8,
    credential: Credential,
    cb_user: u32,
    user: *mut u8,
    extensions: Extensions,
    cb_large_blob: u32,
    large_blob: *mut u8,
    large_blob_status: u32,
    hmac: *mut HmacSalt,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// `--preview` keeps its passkeys apart: its vault is in memory, and a new key removes the earlier passkeys of the
/// same relying party ([`remove_others`]), which would otherwise be the development vault's.
static PREVIEW: AtomicBool = AtomicBool::new(false);
pub fn use_preview_scope() {
    PREVIEW.store(true, Ordering::Relaxed);
}
/// The relying party the passkeys belong to: the app's id.
fn rp_id() -> String {
    if PREVIEW.load(Ordering::Relaxed) { format!("{}.preview", crate::platform::APP_ID) } else { crate::platform::APP_ID.to_owned() }
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let name = wide("webauthn.dll");
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let proc = |name: &[u8]| GetProcAddress(module, name.as_ptr());
        let version_fn = std::mem::transmute::<Proc, VersionFn>(proc(b"WebAuthNGetApiVersionNumber\0")?);
        let version = version_fn();
        if version < API_WITH_HMAC {
            return None;
        }
        Some(Api {
            version,
            available: std::mem::transmute::<Proc, AvailableFn>(proc(b"WebAuthNIsUserVerifyingPlatformAuthenticatorAvailable\0")?),
            make: std::mem::transmute::<Proc, MakeFn>(proc(b"WebAuthNAuthenticatorMakeCredential\0")?),
            get: std::mem::transmute::<Proc, GetFn>(proc(b"WebAuthNAuthenticatorGetAssertion\0")?),
            free_att: std::mem::transmute::<Proc, FreeAttFn>(proc(b"WebAuthNFreeCredentialAttestation\0")?),
            free_assert: std::mem::transmute::<Proc, FreeAssertFn>(proc(b"WebAuthNFreeAssertion\0")?),
            delete: std::mem::transmute::<Proc, DeleteFn>(proc(b"WebAuthNDeletePlatformCredential\0")?),
            list: match (proc(b"WebAuthNGetPlatformCredentialList\0"), proc(b"WebAuthNFreePlatformCredentialList\0")) {
                (Some(list), Some(free)) => {
                    Some((std::mem::transmute::<Proc, ListFn>(list), std::mem::transmute::<Proc, FreeListFn>(free)))
                }
                _ => None,
            },
            cancel: match (proc(b"WebAuthNGetCancellationId\0"), proc(b"WebAuthNCancelCurrentOperation\0")) {
                (Some(get_id), Some(cancel_op)) => {
                    Some((std::mem::transmute::<Proc, GetCancelIdFn>(get_id), std::mem::transmute::<Proc, CancelOpFn>(cancel_op)))
                }
                _ => None,
            },
        })
    })
    .as_ref()
}

/// Windows Hello is present, and this Windows can release an hmac-secret from it.
pub fn available() -> bool {
    let Some(api) = api() else { return false };
    let mut present = 0i32;
    // SAFETY: the function takes one out-pointer and returns an HRESULT.
    let hr = unsafe { (api.available)(&mut present) };
    hr >= 0 && present != 0
}

fn random(buf: &mut [u8]) -> bool {
    // SAFETY: the buffer is writable for its length; a null algorithm with the system RNG is the documented call.
    unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 }
}

/// What a WebAuthn result means here. WebAuthn tells no lockout: Hello's own dialog handles a locked PIN or
/// fingerprint, and the call then ends as canceled. A timeout (nobody answered within a minute) is a cancel too.
fn failure(hr: i32) -> Failure {
    match hr as u32 {
        // ERROR_CANCELLED, NTE_USER_CANCELLED, ERROR_TIMEOUT.
        0x8007_04C7 | 0x8009_0036 | 0x8007_05B4 => Failure::Cancelled,
        // ERROR_NOT_FOUND, NTE_NO_KEY, NTE_NOT_FOUND, NTE_BAD_KEYSET: the passkey is gone.
        0x8007_0490 | 0x8009_000D | 0x8009_0011 | 0x8009_0016 => Failure::Stale,
        _ => {
            if cfg!(debug_assertions) {
                eprintln!("Windows Hello: {:#010x}", hr as u32);
            }
            Failure::Failed
        }
    }
}

/// One Hello prompt at a time. A press while a prompt is open brings that prompt forward instead.
struct Held;
static HELD: AtomicBool = AtomicBool::new(false);
static CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);
static ACTIVE_CANCEL: Mutex<Option<Guid>> = Mutex::new(None);
impl Held {
    fn try_lock() -> Result<Self, Failure> {
        if HELD.swap(true, Ordering::AcqRel) {
            raise_dialog();
            Err(Failure::Cancelled)
        } else {
            CANCEL_REQUESTED.store(false, Ordering::Release);
            Ok(Held)
        }
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE_CANCEL.lock() {
            *slot = None;
        }
        CANCEL_REQUESTED.store(false, Ordering::Release);
        HELD.store(false, Ordering::Release);
    }
}

/// Registers a cancellation GUID for one WebAuthn call and clears it when the call returns.
struct CancelGuard(Option<Guid>);
impl CancelGuard {
    fn begin(api: &Api) -> Result<Self, Failure> {
        if CANCEL_REQUESTED.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        let mut guid = Guid::default();
        let registered = if let Some((get_id, _)) = api.cancel {
            // SAFETY: writes a 16-byte GUID; failure simply leaves cancellation unset.
            let ok = unsafe { get_id(&mut guid) >= 0 };
            ok.then_some(guid)
        } else {
            None
        };
        if let Ok(mut slot) = ACTIVE_CANCEL.lock() {
            *slot = registered;
        }
        if CANCEL_REQUESTED.load(Ordering::Acquire) {
            if let Ok(mut slot) = ACTIVE_CANCEL.lock() {
                *slot = None;
            }
            return Err(Failure::Cancelled);
        }
        Ok(Self(registered))
    }
    fn as_ptr(&mut self) -> *mut Guid {
        match &mut self.0 {
            Some(guid) => guid as *mut Guid,
            None => std::ptr::null_mut(),
        }
    }
}
impl Drop for CancelGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = ACTIVE_CANCEL.lock() {
            *slot = None;
        }
    }
}

/// Brings an open Windows Hello prompt in front of other windows, if one is visible.
pub fn raise() {
    let _ = raise_dialog();
}

/// Cancels any in-flight Windows Hello prompt (for example when the vault locks during setup).
pub fn cancel() {
    if !HELD.load(Ordering::Acquire) {
        return;
    }
    CANCEL_REQUESTED.store(true, Ordering::Release);
    let guid = ACTIVE_CANCEL.lock().ok().and_then(|slot| *slot);
    if let (Some(guid), Some(api)) = (guid, api())
        && let Some((_, cancel_op)) = api.cancel
    {
        // SAFETY: `guid` is a valid GUID returned by `WebAuthNGetCancellationId`.
        unsafe {
            let _ = cancel_op(&guid);
        }
    }
}

/// Runs `job` on the prompt thread and waits for it. The thread is made once: a message queue and a single-threaded
/// COM apartment, which the dialog needs, and which a pool thread may not have (or may have in the other apartment).
fn on_prompt_thread<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T, Failure> {
    type Job = Box<dyn FnOnce() + Send>;
    static JOBS: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    let jobs = JOBS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("windows-hello".into())
            .spawn(move || {
                // SAFETY: plain calls on this thread; it stays in its apartment for the life of the process.
                unsafe {
                    let mut message = std::mem::zeroed::<MSG>();
                    let _ = PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                    let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                }
                for job in receiver {
                    job();
                }
            })
            .ok()
            .map(|_| sender)
    });
    let jobs = jobs.as_ref().ok_or(Failure::Unavailable)?;
    let (reply, answer) = mpsc::sync_channel(1);
    jobs.send(Box::new(move || {
        let _ = reply.send(job());
    }))
    .map_err(|_| Failure::Unavailable)?;
    answer.recv().map_err(|_| Failure::Failed)
}

/// The window that parents a prompt: this process's window in front, else its largest visible one (the panel or the
/// main window), else whatever is in front (the main window may be in the tray while a captured code waits).
fn prompt_window() -> HWND {
    // SAFETY: plain queries.
    unsafe {
        let front = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, &mut pid);
        if !front.is_null() && pid == GetCurrentProcessId() {
            return front;
        }
    }
    own_window()
}

/// The class of the window Hello's prompt shows in.
const DIALOG_CLASS: &str = "Credential Dialog Xaml Host";

/// Puts Hello's open prompt in front of other windows; whether there was one.
fn raise_dialog() -> bool {
    let class = wide(DIALOG_CLASS);
    // SAFETY: a lookup by class name; the window is only asked to come forward.
    unsafe {
        let dialog = FindWindowW(class.as_ptr(), std::ptr::null());
        !dialog.is_null() && SetForegroundWindow(dialog) != 0
    }
}

/// A prompt the system opened behind Safay's window waited there, unseen, until a later press. Safay is in front as the
/// prompt opens (it was just clicked), so it may hand the foreground over: the system's broker may take it, and the
/// prompt is brought forward once it appears, during three seconds at most.
fn bring_prompt_forward() -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    // SAFETY: a plain call.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let watching = done.clone();
    let _ = std::thread::Builder::new().name("windows-hello-raise".into()).spawn(move || {
        // Poll tightly during the first 300 ms so the dialog is raised as soon as Windows creates it.
        for step in 0..70 {
            if watching.load(Ordering::Acquire) || raise_dialog() {
                return;
            }
            std::thread::sleep(Duration::from_millis(if step < 20 { 15 } else { 50 }));
        }
    });
    done
}

/// Runs one WebAuthn call with its prompt brought forward.
fn prompting<T>(call: impl FnOnce() -> T) -> T {
    let done = bring_prompt_forward();
    let result = call();
    done.store(true, Ordering::Release);
    result
}

struct Search {
    pid: u32,
    best: HWND,
    area: i32,
}

unsafe extern "system" fn each_window(window: HWND, data: LPARAM) -> windows_sys::core::BOOL {
    unsafe {
        let search = &mut *(data as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == search.pid && IsWindowVisible(window) != 0 {
            let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetWindowRect(window, &mut rect) != 0 {
                let area = (rect.right - rect.left).saturating_mul(rect.bottom - rect.top);
                if area > search.area {
                    search.area = area;
                    search.best = window;
                }
            }
        }
        1
    }
}

fn own_window() -> HWND {
    let mut search = Search { pid: unsafe { GetCurrentProcessId() }, best: std::ptr::null_mut(), area: 0 };
    unsafe { EnumWindows(Some(each_window), &mut search as *mut Search as LPARAM) };
    if search.best.is_null() { unsafe { GetForegroundWindow() } } else { search.best }
}

/// The 32 bytes Hello releases for `salt` with `credential`, or why it did not.
fn release(credential: &[u8], salt: &mut [u8]) -> Result<Zeroizing<Vec<u8>>, Failure> {
    let api = api().ok_or(Failure::Unavailable)?;
    if salt.len() != HMAC_LEN || credential.is_empty() {
        return Err(Failure::Stale);
    }
    let rp_id = rp_id();
    let rp = wide(&rp_id);
    let kind = wide("public-key");
    let hash = wide("SHA-256");
    let hint = wide("client-device");
    let hints = [hint.as_ptr()];
    let mut challenge = [0u8; 16];
    if !random(&mut challenge) {
        return Err(Failure::Unavailable);
    }
    let json = format!(
        r#"{{"type":"webauthn.get","challenge":"{}","origin":"https://{}"}}"#,
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(challenge),
        rp_id
    );
    let mut json = json.into_bytes();
    let mut cred = Credential { version: 1, cb_id: credential.len() as u32, id: credential.as_ptr() as *mut u8, kind: kind.as_ptr() };
    let allow = Credentials { count: 1, items: &mut cred };
    let mut hmac = HmacSalt { cb_first: salt.len() as u32, first: salt.as_mut_ptr(), cb_second: 0, second: std::ptr::null_mut() };
    let mut salts = SaltValues { global: &mut hmac, count: 0, list: std::ptr::null_mut() };
    let mut cancel = CancelGuard::begin(api)?;
    let use_v8 = api.version >= API_WITH_CREATE_PRF;
    let options = GetOptions {
        version: if use_v8 { 8 } else { 6 },
        timeout: 60_000,
        allow,
        extensions: Extensions { count: 0, items: std::ptr::null_mut() },
        attachment: 1,
        user_verification: 1,
        // Raw 32-byte salts, not the PRF hash of them: the same salt releases the same key.
        flags: HMAC_SECRET_VALUES_FLAG,
        u2f_app: std::ptr::null(),
        u2f_used: std::ptr::null_mut(),
        cancellation: cancel.as_ptr(),
        allow_list: std::ptr::null_mut(),
        large_blob_op: 0,
        cb_large_blob: 0,
        large_blob: std::ptr::null_mut(),
        salts: &mut salts,
        browser_private: 0,
        linked_device: std::ptr::null_mut(),
        auto_fill: 0,
        cb_json_ext: 0,
        json_ext: std::ptr::null_mut(),
        credential_hints_count: if use_v8 { hints.len() as u32 } else { 0 },
        credential_hints: if use_v8 { hints.as_ptr() } else { std::ptr::null() },
    };
    let client = ClientData { version: 1, cb_json: json.len() as u32, json: json.as_mut_ptr(), hash: hash.as_ptr() };
    let mut assertion: *mut Assertion = std::ptr::null_mut();
    // SAFETY: every pointer lives until the call returns, and the assertion is freed below.
    let hr = prompting(|| unsafe { (api.get)(prompt_window(), rp.as_ptr(), &client, &options, &mut assertion) });
    drop(cancel);
    if hr < 0 || assertion.is_null() {
        return Err(failure(hr));
    }
    let secret = unsafe {
        // `pHmacSecret` came with version 4 of the assertion.
        let got = if (*assertion).version >= 4
            && !(*assertion).hmac.is_null()
            && !(*(*assertion).hmac).first.is_null()
            && (*(*assertion).hmac).cb_first == HMAC_LEN as u32
        {
            let src = std::slice::from_raw_parts((*(*assertion).hmac).first, HMAC_LEN);
            let mut out = Zeroizing::new(vec![0u8; HMAC_LEN]);
            out.copy_from_slice(src);
            Some(out)
        } else {
            None
        };
        (api.free_assert)(assertion);
        got
    };
    secret.ok_or(Failure::Failed)
}

/// Wraps the vault key under a new Hello credential. On WebAuthn API 8+, credential creation evaluates hmac-secret in
/// the same prompt (one Hello confirmation); older APIs fall back to a second prompt. Earlier passkeys for this app are
/// removed only after the new wrapped key is built.
pub fn seal(vault_key: &[u8]) -> Result<Vec<u8>, Failure> {
    let _held = Held::try_lock()?;
    let vault_key = Zeroizing::new(vault_key.to_vec());
    on_prompt_thread(move || seal_here(&vault_key))?
}

fn seal_here(vault_key: &[u8]) -> Result<Vec<u8>, Failure> {
    let api = api().ok_or(Failure::Unavailable)?;
    if !available() {
        return Err(Failure::Unavailable);
    }
    let rp_id = rp_id();
    let origin = rp_id.clone();
    let rp_id = wide(&rp_id);
    let rp_name = wide("Safay");
    let user_name = wide("Safay");
    let kind = wide("public-key");
    let hash = wide("SHA-256");
    let ext_id = wide("hmac-secret");
    let hint = wide("client-device");
    let hints = [hint.as_ptr()];
    let mut user_id = [0u8; 16];
    let mut salt = Zeroizing::new(vec![0u8; HMAC_LEN]);
    if !random(&mut user_id) || !random(&mut salt) {
        return Err(Failure::Unavailable);
    }
    let mut challenge = [0u8; 16];
    if !random(&mut challenge) {
        return Err(Failure::Unavailable);
    }
    let json = format!(
        r#"{{"type":"webauthn.create","challenge":"{}","origin":"https://{}"}}"#,
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(challenge),
        origin
    );
    let mut json = json.into_bytes();
    let mut enable = 1i32;
    let mut extension = Extension { id: ext_id.as_ptr(), cb: 4, data: (&mut enable as *mut i32).cast() };
    let mut cose = CoseParam { version: 1, kind: kind.as_ptr(), alg: -7 };
    let params = CoseParams { count: 1, params: &mut cose };
    let rp = Rp { version: 1, id: rp_id.as_ptr(), name: rp_name.as_ptr(), icon: std::ptr::null() };
    let user = User {
        version: 1,
        cb_id: user_id.len() as u32,
        id: user_id.as_mut_ptr(),
        name: user_name.as_ptr(),
        icon: std::ptr::null(),
        display: user_name.as_ptr(),
    };
    let mut hmac = HmacSalt { cb_first: salt.len() as u32, first: salt.as_mut_ptr(), cb_second: 0, second: std::ptr::null_mut() };
    let use_v8 = api.version >= API_WITH_CREATE_PRF;
    let mut cancel = CancelGuard::begin(api)?;
    let options = MakeOptions {
        version: if use_v8 { 8 } else { 3 },
        timeout: 60_000,
        exclude: Credentials { count: 0, items: std::ptr::null_mut() },
        extensions: Extensions { count: 1, items: &mut extension },
        attachment: 1,
        resident: 1,
        user_verification: 1,
        attestation: 1,
        flags: if use_v8 { HMAC_SECRET_VALUES_FLAG } else { 0 },
        cancellation: cancel.as_ptr(),
        exclude_list: std::ptr::null_mut(),
        enterprise_attestation: 0,
        large_blob_support: 0,
        prefer_resident: 0,
        browser_private: 0,
        enable_prf: if use_v8 { 1 } else { 0 },
        linked_device: std::ptr::null_mut(),
        cb_json_ext: 0,
        json_ext: std::ptr::null_mut(),
        prf_global_eval: if use_v8 { &mut hmac } else { std::ptr::null_mut() },
        credential_hints_count: if use_v8 { hints.len() as u32 } else { 0 },
        credential_hints: if use_v8 { hints.as_ptr() } else { std::ptr::null() },
        third_party_payment: 0,
    };
    let client = ClientData { version: 1, cb_json: json.len() as u32, json: json.as_mut_ptr(), hash: hash.as_ptr() };
    let mut attestation: *mut Attestation = std::ptr::null_mut();
    // SAFETY: the inputs live for the call. The attestation is copied, then freed.
    let hr = prompting(|| unsafe { (api.make)(prompt_window(), &rp, &user, &params, &client, &options, &mut attestation) });
    drop(cancel);
    if hr < 0 || attestation.is_null() {
        return Err(failure(hr));
    }
    let (credential, created_secret) = unsafe {
        let id = if (*attestation).cb_credential > 0 && !(*attestation).credential.is_null() {
            Some(std::slice::from_raw_parts((*attestation).credential, (*attestation).cb_credential as usize).to_vec())
        } else {
            None
        };
        // `pHmacSecret` came with version 7 of the attestation (API 8+ creation-time PRF / hmac-secret).
        let secret = if (*attestation).version >= 7
            && !(*attestation).hmac.is_null()
            && !(*(*attestation).hmac).first.is_null()
            && (*(*attestation).hmac).cb_first == HMAC_LEN as u32
        {
            let src = std::slice::from_raw_parts((*(*attestation).hmac).first, HMAC_LEN);
            let mut out = Zeroizing::new(vec![0u8; HMAC_LEN]);
            out.copy_from_slice(src);
            Some(out)
        } else {
            None
        };
        (api.free_att)(attestation);
        (id, secret)
    };
    let Some(credential) = credential else { return Err(Failure::Failed) };
    let wrapping = match created_secret {
        Some(key) => key,
        None => match release(&credential, &mut salt) {
            Ok(key) => key,
            Err(error) => {
                discard_id(&credential);
                return Err(error);
            }
        },
    };
    let Some((nonce, tag, ciphertext)) = encrypt(&wrapping, vault_key) else {
        discard_id(&credential);
        return Err(Failure::Failed);
    };
    let b64 = base64::engine::general_purpose::STANDARD;
    let Ok(encoded) = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "credential": b64.encode(&credential),
        "salt": b64.encode(&*salt),
        "nonce": b64.encode(nonce),
        "tag": b64.encode(tag),
        "ciphertext": b64.encode(ciphertext),
    })) else {
        discard_id(&credential);
        return Err(Failure::Failed);
    };
    remove_others(api, &credential);
    Ok(encoded)
}

/// Asks for Windows Hello, then unwraps the vault key. Blocks: run off the UI thread. `reason` and `cancel_title` are
/// the system's own dialog; it does not take Safay's wording.
pub fn open(file: &[u8], _reason: &str, _cancel_title: &str) -> Result<Zeroizing<Vec<u8>>, Failure> {
    let _held = Held::try_lock()?;
    let file = file.to_vec();
    on_prompt_thread(move || open_here(&file))?
}

fn open_here(file: &[u8]) -> Result<Zeroizing<Vec<u8>>, Failure> {
    let parsed: serde_json::Value = serde_json::from_slice(file).map_err(|_| Failure::Stale)?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let field = |name: &str| parsed.get(name).and_then(|v| v.as_str()).and_then(|v| b64.decode(v).ok()).ok_or(Failure::Stale);
    let (credential, mut salt, nonce, tag, ciphertext) =
        (field("credential")?, field("salt")?, field("nonce")?, field("tag")?, field("ciphertext")?);
    if salt.len() != HMAC_LEN || nonce.len() != NONCE_LEN || tag.len() != TAG_LEN {
        return Err(Failure::Stale);
    }
    let wrapping = release(&credential, &mut salt)?;
    decrypt(&wrapping, &nonce, &tag, &ciphertext).ok_or(Failure::Stale)
}

/// Deletes the Hello credential named in `file`, best effort, when Hello is turned off.
pub fn discard(file: &[u8]) {
    let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(file) else { return };
    let Some(id) = parsed.get("credential").and_then(|v| v.as_str()).and_then(|v| base64::engine::general_purpose::STANDARD.decode(v).ok())
    else {
        return;
    };
    discard_id(&id);
}

fn discard_id(id: &[u8]) {
    let Some(api) = api() else { return };
    // SAFETY: the id lives for the call. A missing credential is not an error here.
    unsafe { (api.delete)(id.len() as u32, id.as_ptr()) };
}

/// Deletes this relying party's earlier passkeys after a new one has been sealed, keeping `keep`.
fn remove_others(api: &Api, keep: &[u8]) {
    let Some((list, free)) = api.list else { return };
    let rp = wide(&rp_id());
    let options = ListOptions { version: 1, rp_id: rp.as_ptr(), browser_private: 0 };
    let mut found: *mut CredentialDetailsList = std::ptr::null_mut();
    // SAFETY: the options live for the call; the list is copied, then freed. None found is an error code, not a list.
    let ids: Vec<Vec<u8>> = unsafe {
        if list(&options, &mut found) < 0 || found.is_null() {
            return;
        }
        let items = if (*found).items.is_null() { &[][..] } else { std::slice::from_raw_parts((*found).items, (*found).count as usize) };
        let ids = items
            .iter()
            .filter(|item| !item.is_null() && !(***item).id.is_null() && (***item).cb_id > 0)
            .map(|item| std::slice::from_raw_parts((**item).id, (**item).cb_id as usize).to_vec())
            .collect();
        free(found);
        ids
    };
    for id in ids {
        if id.as_slice() != keep {
            discard_id(&id);
        }
    }
}

fn encrypt(key: &[u8], plain: &[u8]) -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let mut nonce = vec![0u8; NONCE_LEN];
    if !random(&mut nonce) {
        return None;
    }
    let (ciphertext, tag) = crypt(key, &nonce, plain, true)?;
    Some((nonce, tag, ciphertext))
}

fn decrypt(key: &[u8], nonce: &[u8], tag: &[u8], ciphertext: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if nonce.len() != NONCE_LEN || tag.len() != TAG_LEN {
        return None;
    }
    let mut tag = tag.to_vec();
    crypt_with(key, nonce, ciphertext, Some(tag.as_mut_slice()), false)
}

fn crypt(key: &[u8], nonce: &[u8], input: &[u8], encrypting: bool) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut tag = vec![0u8; TAG_LEN];
    let out = crypt_with(key, nonce, input, Some(tag.as_mut_slice()), encrypting)?;
    Some((out.to_vec(), tag))
}

fn crypt_with(key: &[u8], nonce: &[u8], input: &[u8], tag: Option<&mut [u8]>, encrypting: bool) -> Option<Zeroizing<Vec<u8>>> {
    if key.len() != HMAC_LEN || nonce.len() != NONCE_LEN {
        return None;
    }
    unsafe {
        let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, std::ptr::null(), 0) != 0 {
            return None;
        }
        // "ChainingModeGCM" and its terminator: the bytes BCrypt measures for this property.
        let mode: Vec<u16> = "ChainingModeGCM\0".encode_utf16().collect();
        if BCryptSetProperty(alg, BCRYPT_CHAINING_MODE, mode.as_ptr() as *const u8, (mode.len() * 2) as u32, 0) != 0 {
            BCryptCloseAlgorithmProvider(alg, 0);
            return None;
        }
        let mut handle: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
        if BCryptGenerateSymmetricKey(alg, &mut handle, std::ptr::null_mut(), 0, key.as_ptr(), key.len() as u32, 0) != 0 {
            BCryptCloseAlgorithmProvider(alg, 0);
            return None;
        }
        let tag = tag?;
        let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_ptr() as *mut u8,
            cbNonce: nonce.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            ..Default::default()
        };
        let mut out = Zeroizing::new(vec![0u8; input.len()]);
        let mut written = 0u32;
        let status = if encrypting {
            BCryptEncrypt(
                handle,
                input.as_ptr(),
                input.len() as u32,
                &info as *const _ as *const _,
                std::ptr::null_mut(),
                0,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut written,
                0,
            )
        } else {
            BCryptDecrypt(
                handle,
                input.as_ptr(),
                input.len() as u32,
                &info as *const _ as *const _,
                std::ptr::null_mut(),
                0,
                out.as_mut_ptr(),
                out.len() as u32,
                &mut written,
                0,
            )
        };
        BCryptDestroyKey(handle);
        BCryptCloseAlgorithmProvider(alg, 0);
        if status != 0 || written as usize != input.len() {
            return None;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn webauthn_option_structs_match_the_header() {
        // Struct layouts match Microsoft's `webauthn.h` (x86_64/aarch64): v3/v8 for MakeOptions, v6/v8 for GetOptions,
        // v7 for Attestation (creation-time hmac-secret), and v4 for Assertion.
        assert_eq!(std::mem::size_of::<Guid>(), 16);
        assert_eq!(std::mem::offset_of!(MakeOptions, exclude_list), 72);
        assert_eq!(std::mem::offset_of!(MakeOptions, prf_global_eval), 128);
        assert_eq!(std::mem::offset_of!(MakeOptions, credential_hints), 144);
        assert_eq!(std::mem::size_of::<MakeOptions>(), 160);
        assert_eq!(std::mem::offset_of!(GetOptions, browser_private), 112);
        assert_eq!(std::mem::offset_of!(GetOptions, credential_hints), 152);
        assert_eq!(std::mem::size_of::<GetOptions>(), 160);
        assert_eq!(std::mem::offset_of!(Attestation, hmac), 144);
        assert_eq!(std::mem::size_of::<Attestation>(), 160);
        assert_eq!(std::mem::offset_of!(Assertion, hmac), 112);
        assert_eq!(std::mem::size_of::<ListOptions>(), 24);
        assert_eq!(std::mem::offset_of!(CredentialDetailsList, items), 8);
    }
    #[test]
    fn cancel_without_active_prompt_is_a_no_op() {
        cancel();
        assert!(!CANCEL_REQUESTED.load(Ordering::Acquire));
    }
    #[test]
    fn preview_passkeys_have_their_own_relying_party() {
        assert_eq!(rp_id(), crate::platform::APP_ID);
    }
    #[test]
    fn aes_gcm_round_trip_rejects_a_changed_tag() {
        let key = [7u8; 32];
        let (nonce, mut tag, ciphertext) = encrypt(&key, b"vault-key-material-32-bytes!!!!").unwrap();
        let plain = decrypt(&key, &nonce, &tag, &ciphertext).unwrap();
        assert_eq!(&plain[..], b"vault-key-material-32-bytes!!!!");
        tag[0] ^= 1;
        assert!(decrypt(&key, &nonce, &tag, &ciphertext).is_none());
    }
    #[test]
    fn webauthn_api_is_readable_when_present() {
        if let Some(api) = api() {
            assert!(api.version >= API_WITH_HMAC);
        }
    }
}
