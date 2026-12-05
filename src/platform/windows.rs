//! A hidden native notification window receives session lock and suspend events.
use safay_app::controller::Controller;
use std::{sync::Arc, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    System::{
        LibraryLoader::{GetModuleHandleW, GetProcAddress},
        RemoteDesktop::*,
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
    },
    UI::WindowsAndMessaging::*,
};

fn should_lock(message: u32, wparam: WPARAM) -> bool {
    (message == WM_WTSSESSION_CHANGE
        && matches!(wparam as u32, WTS_SESSION_LOCK | WTS_SESSION_LOGOFF | WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT))
        || (message == WM_POWERBROADCAST && wparam == PBT_APMSUSPEND as usize)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let pointer = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Arc<Controller>;
        if !pointer.is_null() {
            if should_lock(message, wparam) {
                (&*pointer).request_lock();
            }
            if message == WM_NCDESTROY {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            }
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}
pub fn observe(controller: Arc<Controller>) {
    std::thread::spawn(move || {
        unsafe {
            let class: Vec<u16> = "SafaySessionObserver".encode_utf16().chain(Some(0)).collect();
            let module = GetModuleHandleW(std::ptr::null());
            let specification =
                WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&specification);
            let state = Box::new(controller.clone());
            let pointer = (&*state as *const Arc<Controller>).cast_mut();
            // A hidden top-level window receives power broadcasts too; message-only windows do not.
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                pointer.cast(),
            );
            if window.is_null() {
                foreground_fallback(controller);
                return;
            }
            if WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) == 0 {
                DestroyWindow(window);
                foreground_fallback(controller);
                return;
            }
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            WTSUnRegisterSessionNotification(window);
            DestroyWindow(window);
        }
    });
}
fn foreground_fallback(controller: Arc<Controller>) {
    let mut active = true;
    loop {
        let current = unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        };
        if active && !current {
            controller.request_lock();
        }
        active = current;
        std::thread::sleep(Duration::from_millis(100));
    }
}

thread_local! {
    static INPUT_CONTROLLER: std::cell::RefCell<Option<Arc<Controller>>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the thread-local input hook of [`track_input`] installed until dropped.
pub struct InputGuard(HHOOK);
impl Drop for InputGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle returned by `SetWindowsHookExW` on this thread.
            unsafe { UnhookWindowsHookEx(self.0) };
        }
        INPUT_CONTROLLER.with(|slot| *slot.borrow_mut() = None);
    }
}

fn is_activity_message(message: u32) -> bool {
    matches!(
        message,
        WM_KEYDOWN
            | WM_SYSKEYDOWN
            | WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_XBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
            | WM_POINTERDOWN
            | WM_TOUCH
    )
}

unsafe extern "system" fn input_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam as u32 == PM_REMOVE && lparam != 0 {
        // SAFETY: `WH_GETMESSAGE` passes a pointer to the retrieved `MSG` when `code >= 0`.
        let msg = unsafe { &*(lparam as *const MSG) };
        if is_activity_message(msg.message) {
            INPUT_CONTROLLER.with(|slot| {
                if let Some(controller) = slot.borrow().as_ref() {
                    controller.activity();
                }
            });
        }
    }
    // SAFETY: forwards every message unchanged to the next hook in the chain.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Counts input delivered to this UI thread's windows (keys, clicks, scrolling, touch/pen) as activity for the
/// auto-lock timer, as macOS's local event monitor and Linux's capture controller do. Observes no events outside this
/// process and passes every message on unchanged.
pub fn track_input(controller: Arc<Controller>) -> InputGuard {
    INPUT_CONTROLLER.with(|slot| *slot.borrow_mut() = Some(controller));
    // SAFETY: thread-local `WH_GETMESSAGE` hook on the current UI thread (`hmod = null`).
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(input_hook), std::ptr::null_mut(), GetCurrentThreadId()) };
    if hook.is_null() {
        INPUT_CONTROLLER.with(|slot| *slot.borrow_mut() = None);
    }
    InputGuard(hook)
}

/// Hands this launch to the Safay already running (a second launch: the Start menu, a sign-in's callback link) and
/// whether it took it. It speaks the NSH runner's own hand-over (nsh-platform-windows `linking`): the window marked with
/// the property `nsh.app.<app id>` takes the launch's arguments and directory as `SecondInstance` JSON in a `WM_COPYDATA`
/// of kind "NSHI", then shows itself, comes to the front, and passes on the links among the arguments. NSH does this
/// itself only after the vault is opened, which the running Safay holds. Recheck on every NSH upgrade.
pub fn hand_to_running() -> bool {
    hand_to_running_with(super::APP_ID, 50)
}

fn hand_to_running_with(app_id: &str, max_attempts: usize) -> bool {
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    /// `COPYDATASTRUCT::dwData` of a forwarded launch ("NSHI").
    const COPY_INSTANCE: usize = 0x4E53_4849;
    let id: String = app_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    let property: Vec<u16> = format!("nsh.app.{id}").encode_utf16().chain([0]).collect();
    let data = nsh_core::single_instance::SecondInstance::current().to_json().to_string().into_bytes();
    unsafe extern "system" fn each(window: HWND, search: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `search` is the property and result pair below, alive for the enumeration.
        let search = unsafe { &mut *(search as *mut (*const u16, HWND)) };
        // SAFETY: a plain read of a window's property, named by a NUL-terminated string.
        if unsafe { !GetPropW(window, search.0).is_null() } {
            search.1 = window;
            return 0;
        }
        1
    }
    // The running Safay may still be opening its window: look for it for up to 5 s.
    for _ in 0..max_attempts {
        let mut search: (*const u16, HWND) = (property.as_ptr(), std::ptr::null_mut());
        // SAFETY: `each` only uses `search`, which outlives the enumeration.
        unsafe { EnumWindows(Some(each), &mut search as *mut _ as LPARAM) };
        let window = search.1;
        if !window.is_null() {
            let copy = COPYDATASTRUCT { dwData: COPY_INSTANCE, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
            let mut result = 0usize;
            // SAFETY: plain calls on another process's window; `copy` and `data` outlive the synchronous send.
            unsafe {
                let mut pid = 0u32;
                GetWindowThreadProcessId(window, &mut pid);
                AllowSetForegroundWindow(pid);
                SendMessageTimeoutW(window, WM_COPYDATA, 0, &copy as *const _ as LPARAM, SMTO_ABORTIFHUNG, 5000, &mut result);
            }
            return result == 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// A restart (after an update): NSH starts the new process at once, naming the one it replaces in `NSH_RESTART_AFTER`
/// for its runner to wait for, but that one holds the vault's instance lock until it exits, and `main` opens the vault
/// before the runner starts. Waits for it here (at most NSH's limit), so this launch neither fails on the lock nor hands
/// itself to the process that is going away. Whether this launch is such a restart.
pub fn wait_for_replaced() -> bool {
    let Some(pid) = nsh_core::restart::wait_for_pid() else { return false };
    wait_for_pid(pid);
    true
}

fn wait_for_pid(pid: u32) {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: plain calls; the handle is closed once waited on.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, nsh_core::restart::WAIT_LIMIT.as_millis() as u32);
            CloseHandle(process);
        }
    }
}

/// Windows 10, version 1809. NSH's Win32 backend needs this build. The executable's subsystem is Windows 10, so the
/// loader already refuses Windows 8.1 and earlier; an older Windows 10 is refused here.
const MIN_BUILD: u32 = 17763;

/// Stops the process, with a message, when this Windows is older than [`MIN_BUILD`]. A version that cannot be read
/// does not stop the process.
pub fn require_version() {
    if supports_windows(os_numbers()) {
        return;
    }
    let text: Vec<u16> = "Safay needs Windows 10, version 1809 or later.\0".encode_utf16().collect();
    let title: Vec<u16> = "Safay\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
    std::process::exit(1);
}

/// `(major, build)` from `RtlGetVersion`, which does not depend on the executable's manifest.
fn os_numbers() -> Option<(u32, u32)> {
    #[repr(C)]
    struct Info {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    type RtlGetVersion = unsafe extern "system" fn(*mut Info) -> i32;
    // SAFETY: ntdll is loaded in every Windows process. `RtlGetVersion` has this signature and writes only `info`.
    unsafe {
        let module_name: Vec<u16> = "ntdll.dll".encode_utf16().chain(Some(0)).collect();
        let module = GetModuleHandleW(module_name.as_ptr());
        if module.is_null() {
            return None;
        }
        let proc = GetProcAddress(module, c"RtlGetVersion".as_ptr().cast())?;
        let get: RtlGetVersion = std::mem::transmute(proc);
        let mut info = Info { size: std::mem::size_of::<Info>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
        if get(&mut info) != 0 {
            return None;
        }
        Some((info.major, info.build))
    }
}

/// Windows 11 (build 22000 and later), whose system rounds a window's corners.
pub fn rounds_corners() -> bool {
    static ROUNDED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ROUNDED.get_or_init(|| os_numbers().is_some_and(|(major, build)| major > 10 || build >= 22000))
}

fn supports_windows(version: Option<(u32, u32)>) -> bool {
    match version {
        Some((major, build)) => major > 10 || major == 10 && build >= MIN_BUILD,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn windows_10_1809_is_the_oldest_build() {
        assert!(!supports_windows(Some((6, 9600))));
        assert!(!supports_windows(Some((10, 10240))));
        assert!(!supports_windows(Some((10, 17762))));
        assert!(supports_windows(Some((10, 17763))));
        assert!(supports_windows(Some((10, 19045))));
        assert!(supports_windows(Some((10, 22000))));
        assert!(supports_windows(Some((10, 26200))));
        assert!(supports_windows(None));
    }

    #[test]
    fn session_and_suspend_events_request_lock() {
        for event in [WTS_SESSION_LOCK, WTS_SESSION_LOGOFF, WTS_REMOTE_DISCONNECT, WTS_CONSOLE_DISCONNECT] {
            assert!(should_lock(WM_WTSSESSION_CHANGE, event as usize));
        }
        assert!(!should_lock(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize));
        assert!(should_lock(WM_POWERBROADCAST, PBT_APMSUSPEND as usize));
        assert!(!should_lock(WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize));
        assert!(!should_lock(WM_USER, 0));
    }

    #[test]
    fn session_observer_window_registers_for_wts_notifications() {
        unsafe {
            let class: Vec<u16> = format!("SafayWtsTest{}", GetCurrentProcessId()).encode_utf16().chain(Some(0)).collect();
            let module = GetModuleHandleW(std::ptr::null());
            let spec =
                WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            assert_ne!(RegisterClassW(&spec), 0);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            );
            assert!(!window.is_null(), "hidden observer window must be created");
            let registered = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            assert_ne!(registered, 0, "WTSRegisterSessionNotification must succeed on Windows");
            WTSUnRegisterSessionNotification(window);
            DestroyWindow(window);
            UnregisterClassW(class.as_ptr(), module);
        }
    }

    #[test]
    fn track_input_counts_ui_thread_input_messages_for_auto_lock() {
        struct ManualClock(AtomicU64);
        impl safay_app::session::Clock for ManualClock {
            fn wall(&self) -> std::time::SystemTime {
                std::time::UNIX_EPOCH + Duration::from_secs(1_730_000_000 + self.0.load(Ordering::SeqCst))
            }
            fn elapsed(&self) -> Duration {
                Duration::from_secs(self.0.load(Ordering::SeqCst))
            }
        }
        let clock = Arc::new(ManualClock(AtomicU64::new(0)));
        let controller = Controller::new(Box::new(safay_app::storage::MemoryRepository::default()), clock.clone()).unwrap();
        controller.run(0, |s| s.create("P8!nQ2@vT7#sL4$m", false)).unwrap();
        controller
            .run(controller.epoch(), |s| {
                let mut prefs = s.preferences();
                prefs.auto_lock_minutes = 1;
                s.set_preferences(prefs)
            })
            .unwrap();
        // Ensure a message queue exists on this thread before posting messages.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };

        let guard = track_input(controller.clone());
        assert!(!guard.0.is_null(), "thread-local WH_GETMESSAGE hook must install");

        // Advance to 50s and post a non-input message: activity is not refreshed, so advancing to 65s would lock.
        clock.0.store(50, Ordering::SeqCst);
        unsafe {
            assert_ne!(PostThreadMessageW(GetCurrentThreadId(), WM_USER + 1, 0, 0), 0);
            assert_ne!(PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE), 0);
        }
        // Now deliver a keyboard input message at 50s: this refreshes activity to t=50s.
        unsafe {
            assert_ne!(PostThreadMessageW(GetCurrentThreadId(), WM_KEYDOWN, 0x41, 0), 0);
            assert_ne!(PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE), 0);
        }
        // At t=80s (30s after the key press, 80s after unlock), the vault must remain unlocked.
        clock.0.store(80, Ordering::SeqCst);
        let unlocked = controller.run(controller.epoch(), |s| {
            s.tick();
            Ok(s.projection("", None)?.unlocked)
        });
        assert_eq!(unlocked, Ok(true));
        // At t=120s (70s after the key press), the vault locks.
        clock.0.store(120, Ordering::SeqCst);
        let unlocked = controller.run(controller.epoch(), |s| {
            s.tick();
            Ok(s.projection("", None)?.unlocked)
        });
        assert_eq!(unlocked, Ok(false));
        drop(guard);
    }

    #[test]
    fn hand_to_running_delivers_second_instance_copydata() {
        use std::sync::mpsc;
        use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;

        let test_id = format!("com.gicek.safay.handover.{}", unsafe { GetCurrentProcessId() });
        let prop_name: Vec<u16> = format!("nsh.app.{test_id}").encode_utf16().chain([0]).collect();
        let (ready_tx, ready_rx) = mpsc::channel::<usize>();
        let (data_tx, data_rx) = mpsc::channel::<(usize, Vec<u8>)>();

        unsafe extern "system" fn receiver_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            unsafe {
                if message == WM_NCCREATE {
                    let create = &*(lparam as *const CREATESTRUCTW);
                    SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
                }
                if message == WM_COPYDATA {
                    let tx = GetWindowLongPtrW(window, GWLP_USERDATA) as *const mpsc::Sender<(usize, Vec<u8>)>;
                    if !tx.is_null() {
                        let copy = &*(lparam as *const COPYDATASTRUCT);
                        let payload = std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize).to_vec();
                        let _ = (&*tx).send((copy.dwData, payload));
                    }
                    PostQuitMessage(0);
                    return 1;
                }
                DefWindowProcW(window, message, wparam, lparam)
            }
        }

        let prop_for_thread = prop_name.clone();
        let server = std::thread::spawn(move || unsafe {
            let class: Vec<u16> = format!("SafayHandoverTest{}", GetCurrentProcessId()).encode_utf16().chain(Some(0)).collect();
            let module = GetModuleHandleW(std::ptr::null());
            let spec =
                WNDCLASSW { lpfnWndProc: Some(receiver_proc), hInstance: module, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            assert_ne!(RegisterClassW(&spec), 0);
            let boxed_tx = Box::new(data_tx);
            let tx_ptr = (&*boxed_tx as *const mpsc::Sender<(usize, Vec<u8>)>).cast_mut();
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                tx_ptr.cast(),
            );
            assert!(!window.is_null());
            assert_ne!(SetPropW(window, prop_for_thread.as_ptr(), 1usize as HANDLE), 0);
            let _ = ready_tx.send(window as usize);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            RemovePropW(window, prop_for_thread.as_ptr());
            DestroyWindow(window);
            UnregisterClassW(class.as_ptr(), module);
        });

        let hwnd = ready_rx.recv_timeout(Duration::from_secs(5)).expect("receiver window ready");
        assert_ne!(hwnd, 0);
        assert!(hand_to_running_with(&test_id, 5), "hand_to_running must find the marked window and receive result == 1");
        let (kind, bytes) = data_rx.recv_timeout(Duration::from_secs(5)).expect("WM_COPYDATA received");
        assert_eq!(kind, 0x4E53_4849);
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).expect("valid SecondInstance JSON");
        assert!(parsed.get("args").is_some(), "payload must carry SecondInstance args: {parsed}");
        server.join().unwrap();

        assert!(!hand_to_running_with(&format!("{test_id}.absent"), 1));
    }

    #[test]
    fn wait_for_pid_blocks_until_process_exits() {
        let mut child =
            std::process::Command::new("cmd").args(["/C", "ping -n 2 127.0.0.1 >nul"]).spawn().expect("spawn short-lived cmd child");
        let pid = child.id();
        wait_for_pid(pid);
        assert!(child.try_wait().unwrap().is_some(), "child process must have exited before wait_for_pid returned");
    }
}
