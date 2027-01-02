//! 电脑纯黑息屏（不锁屏·任务不停）与锁屏远程唤醒/解锁助手（支持 Windows Hello PIN 与登录密码）。
//!
//! 安全性与边界说明：
//! - 现代待机（S0）笔记本发送 `SC_MONITORPOWER = 2` 会触发系统自动锁屏与后台降频。
//!   因此默认息屏采用「全屏纯黑遮罩（`WS_EX_NOACTIVATE` 不抢焦点）+ 硬件背光降暗 + `PowerCreateRequest`
//!   （`DISPLAY_REQUIRED` + `SYSTEM_REQUIRED` + `EXECUTION_REQUIRED`）」，保证屏幕全黑但绝不锁屏、任务不停。
//!   用户移动鼠标或按键（超过 1.2s/0.6s 缓冲期）即自动退出并恢复原亮度；可选高级开关再发送 DPMS 断电信号。
//! - 远程唤醒屏幕可在普通权限下立即生效（退出纯黑遮罩或点亮物理显示器）。
//! - 在 Windows 锁屏界面（`winsta0\winlogon` 安全桌面）切换 Windows Hello PIN / 密码并输入凭据受 UIPI 限制，
//!   需要用户主动点击「安装/更新锁屏解锁助手服务」并经过 UAC 授权安装 `AuraIsleUnlockHelper`。
//!   工作进程以 SYSTEM 身份通过 `IUIAutomation` 自动掀开锁屏封面、跳过人脸/指纹等待并切换到目标凭据框
//!   （PIN 或登录密码），再使用 `VkKeyScanW` + `MapVirtualKeyW` 物理键码输入，避免 Win11 `LogonUI` 丢弃
//!   `KEYEVENTF_UNICODE` 字符；凭据仅经受限 ACL + `PIPE_REJECT_REMOTE_CLIENTS` 命名管道及匿名 stdin 传递，用后立即清零。

use std::process::ExitCode;

pub const UNLOCK_SERVICE_NAME: &str = "AuraIsleUnlockHelper";
pub const UNLOCK_PIPE_NAME: &str = r"\\.\pipe\AuraIsleUnlockV1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockCredType {
    Pin,
    Password,
    Auto,
}

impl UnlockCredType {
    pub fn from_str_opt(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "pin" => Self::Pin,
            "password" | "pwd" => Self::Password,
            _ => Self::Auto,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pin => "pin",
            Self::Password => "password",
            Self::Auto => "auto",
        }
    }
}

/// 当未显式指定凭据类型时，4~12 位纯 ASCII 数字优先视为 Windows Hello PIN。
pub fn resolve_auto_cred_type(secret: &str) -> UnlockCredType {
    let trimmed = secret.trim();
    if (4..=12).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        UnlockCredType::Pin
    } else {
        UnlockCredType::Password
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Pin,
    Password,
    Unknown,
}

/// 识别 `LogonUI.exe` 中可见输入框是 Windows Hello PIN 还是传统登录密码。
pub fn classify_edit_field(name: &str, auto_id: &str) -> EditKind {
    let n = name.trim().to_ascii_lowercase();
    let a = auto_id.trim().to_ascii_lowercase();
    let has_pin = n.contains("pin") || a.contains("pin") || a.contains("ngc");
    let has_pwd = n.contains("密码")
        || n.contains("密碼")
        || n.contains("password")
        || a.contains("password")
        || a.contains("pwd");
    if has_pin && !has_pwd {
        EditKind::Pin
    } else if has_pwd && !has_pin {
        EditKind::Password
    } else if has_pin {
        EditKind::Pin
    } else {
        EditKind::Unknown
    }
}

/// 判断元素是否为「登录选项 / Sign-in options」切换入口。
pub fn is_signin_options_button(name: &str, auto_id: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    let a = auto_id.trim().to_ascii_lowercase();
    n.contains("登录选项")
        || n.contains("登入選項")
        || n.contains("sign-in options")
        || n.contains("signin options")
        || n.contains("其他登录方式")
        || a.contains("signinoptions")
        || a.contains("credprovpicker")
}

/// 判断元素是否为错误提示框的「确定 / OK」按钮（精确匹配）。
pub fn is_dismiss_ok_button(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "确定" || n == "確定" || n == "ok"
}

/// 为「PIN」或「密码」登录选项按钮打分（严格排除忘记/重置/显示/切换用户等无关按钮）。
pub fn match_option_button(name: &str, auto_id: &str, target: UnlockCredType) -> i32 {
    if matches!(target, UnlockCredType::Auto) {
        return 0;
    }
    let n = name.trim().to_ascii_lowercase();
    let a = auto_id.trim().to_ascii_lowercase();
    if n.is_empty() && a.is_empty() {
        return 0;
    }
    // 严格黑名单：防止误点忘记 PIN、重置密码、显示密码或电源按钮
    for bad in [
        "忘记",
        "忘記",
        "forgot",
        "重置",
        "reset",
        "显示",
        "顯示",
        "隐藏",
        "隱藏",
        "reveal",
        "show password",
        "切换用户",
        "switch user",
        "电源",
        "電源",
        "power",
        "轻松使用",
        "accessibility",
        "ease of access",
        "网络",
        "網路",
        "network",
        "键盘",
        "鍵盤",
        "keyboard",
        "登录选项",
        "sign-in options",
    ] {
        if n.contains(bad) || a.contains(bad) {
            return 0;
        }
    }
    let is_pin_label = n.contains("pin") || a.contains("pin") || a.contains("ngc") || a.contains("d6886603");
    let is_pwd_label = n.contains("密码")
        || n.contains("密碼")
        || n.contains("password")
        || a.contains("password")
        || a.contains("60b78e88");
    match target {
        UnlockCredType::Pin => {
            if is_pin_label && !is_pwd_label {
                if n == "pin" || n.contains("windows hello pin") {
                    100
                } else {
                    80
                }
            } else {
                0
            }
        }
        UnlockCredType::Password => {
            if is_pwd_label && !is_pin_label {
                if n == "密码" || n == "密碼" || n == "password" {
                    100
                } else {
                    80
                }
            } else {
                0
            }
        }
        UnlockCredType::Auto => 0,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnlockOutcome {
    AlreadyUnlocked,
    WokeOnly { helper_ready: bool },
    Unlocked { mode: String },
    StillLocked { mode: String },
    OptionNotAvailable { code: String, message: String },
    HelperNotInstalled,
    Error(String),
}

/// 将内存缓冲区显式清零，减少敏感字符串驻留。
pub fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(not(windows))]
pub fn is_active() -> bool {
    false
}
#[cfg(not(windows))]
pub fn screen_locked_now() -> bool {
    false
}
#[cfg(windows)]
pub fn screen_locked_now() -> bool {
    crate::system::screen_locked_uncached()
}
#[cfg(not(windows))]
pub fn set_active(_on: bool) -> bool {
    false
}
#[cfg(not(windows))]
pub fn wake_display() {}
#[cfg(not(windows))]
pub fn unlock_service_installed() -> bool {
    false
}
#[cfg(not(windows))]
pub fn unlock_service_running() -> bool {
    false
}
#[cfg(not(windows))]
pub fn install_unlock_service_uac() -> Result<(), String> {
    Err("仅 Windows 支持锁屏解锁助手服务".to_owned())
}
#[cfg(not(windows))]
pub fn uninstall_unlock_service_uac() -> Result<(), String> {
    Err("仅 Windows 支持锁屏解锁助手服务".to_owned())
}
#[cfg(not(windows))]
pub fn run_unlock_service() -> ExitCode {
    ExitCode::FAILURE
}
#[cfg(not(windows))]
pub fn run_unlock_worker() -> ExitCode {
    ExitCode::FAILURE
}
#[cfg(not(windows))]
pub fn request_remote_unlock(_password: &str, _cred_type: UnlockCredType) -> UnlockOutcome {
    UnlockOutcome::Error("仅 Windows 支持锁屏唤醒与解锁".to_owned())
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, HANDLE, HLOCAL, HWND, LPARAM, LRESULT, RECT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, EndPaint, FillRect, GetStockObject, BLACK_BRUSH, HBRUSH, PAINTSTRUCT,
    };
    use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TokenPrimary, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
        TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, CreatePipe, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    use windows::Win32::System::RemoteDesktop::{
        ProcessIdToSessionId, WTSGetActiveConsoleSessionId,
    };
    use windows::Win32::System::Threading::{
        CreateProcessAsUserW, OpenProcess, OpenProcessToken, WaitForSingleObject,
        CREATE_NO_WINDOW, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        STARTF_USESTDHANDLES, STARTUPINFOW,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
        TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_EditControlTypeId,
        UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_ListItemControlTypeId,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, GetLastInputInfo, MapVirtualKeyW, SendInput, VkKeyScanW, INPUT, INPUT_0,
        INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
        LASTINPUTINFO, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, VIRTUAL_KEY,
        VK_BACK, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_MENU,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, KillTimer, PostMessageW, PostQuitMessage, RegisterClassW,
        SendMessageTimeoutW, SetCursor, SetTimer, SetWindowPos, TranslateMessage, HCURSOR,
        HWND_BROADCAST, HWND_TOPMOST, MSG, SMTO_ABORTIFHUNG, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SW_HIDE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_KEYDOWN,
        WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN, WM_SETCURSOR, WM_SYSCOMMAND,
        WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP, WS_VISIBLE,
    };

    const SC_MONITORPOWER: usize = 0xF170;
    const SDDL_REVISION_1: u32 = 1;
    const BLACKOUT_TIMER_ID: usize = 1;
    const BLACKOUT_CLASS: PCWSTR = w!("AuraIsleBlackoutCurtain");

    // Power Request API (PowerToys Awake 同源方案)
    #[repr(C)]
    struct ReasonContext {
        version: u32,
        flags: u32,
        simple_reason_string: *const u16,
    }

    const POWER_REQUEST_DISPLAY_REQUIRED: i32 = 0;
    const POWER_REQUEST_SYSTEM_REQUIRED: i32 = 1;
    const POWER_REQUEST_EXECUTION_REQUIRED: i32 = 3;

    #[link(name = "kernel32")]
    extern "system" {
        fn PowerCreateRequest(context: *const ReasonContext) -> HANDLE;
        fn PowerSetRequest(power_request: HANDLE, request_type: i32) -> i32;
        fn PowerClearRequest(power_request: HANDLE, request_type: i32) -> i32;
        fn GetTickCount() -> u32;
        fn SetHandleInformation(h_object: HANDLE, dw_mask: u32, dw_flags: u32) -> i32;
        fn ReadFile(
            h_file: HANDLE,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: HANDLE,
            lp_buffer: *const u8,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(h_file: HANDLE) -> i32;
        fn GetStdHandle(n_std_handle: u32) -> HANDLE;
        fn GetExitCodeProcess(h_process: HANDLE, lp_exit_code: *mut u32) -> i32;
    }

    // SCM Service Control API (advapi32)
    const SC_MANAGER_CONNECT: u32 = 0x0001;
    const SERVICE_QUERY_STATUS: u32 = 0x0004;
    const SERVICE_WIN32_OWN_PROCESS: u32 = 0x0000_0010;
    const SERVICE_STOPPED: u32 = 1;
    const SERVICE_START_PENDING: u32 = 2;
    const SERVICE_STOP_PENDING: u32 = 3;
    const SERVICE_RUNNING: u32 = 4;
    const SERVICE_ACCEPT_STOP: u32 = 0x0000_0001;
    const SERVICE_CONTROL_STOP: u32 = 1;

    #[repr(C)]
    struct ServiceStatus {
        dw_service_type: u32,
        dw_current_state: u32,
        dw_controls_accepted: u32,
        dw_win32_exit_code: u32,
        dw_service_specific_exit_code: u32,
        dw_check_point: u32,
        dw_wait_hint: u32,
    }

    #[repr(C)]
    struct ServiceTableEntryW {
        lp_service_name: *const u16,
        lp_service_proc: Option<unsafe extern "system" fn(u32, *mut *mut u16)>,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenSCManagerW(
            machine_name: *const u16,
            database_name: *const u16,
            desired_access: u32,
        ) -> isize;
        fn OpenServiceW(
            sc_manager: isize,
            service_name: *const u16,
            desired_access: u32,
        ) -> isize;
        fn QueryServiceStatus(service: isize, status: *mut ServiceStatus) -> i32;
        fn CloseServiceHandle(handle: isize) -> i32;
        fn StartServiceCtrlDispatcherW(table: *const ServiceTableEntryW) -> i32;
        fn RegisterServiceCtrlHandlerW(
            service_name: *const u16,
            handler: unsafe extern "system" fn(u32),
        ) -> isize;
        fn SetServiceStatus(status_handle: isize, status: *const ServiceStatus) -> i32;
    }

    struct HangupState {
        active: bool,
        power_req: isize,
        saved_brightness: Vec<(usize, u32)>,
        used_dpms: bool,
        enabled_input_tick: u32,
        enabled_at: Instant,
        timer_ticks: u32,
        active_gen: u32,
    }

    impl Default for HangupState {
        fn default() -> Self {
            Self {
                active: false,
                power_req: 0,
                saved_brightness: Vec::new(),
                used_dpms: false,
                enabled_input_tick: 0,
                enabled_at: Instant::now(),
                timer_ticks: 0,
                active_gen: 0,
            }
        }
    }

    static HANGUP_ACTIVE: AtomicBool = AtomicBool::new(false);
    static HANGUP_GEN: AtomicU32 = AtomicU32::new(0);
    static BLACKOUT_HWND: AtomicIsize = AtomicIsize::new(0);
    static HANGUP_STATE: OnceLock<Mutex<HangupState>> = OnceLock::new();
    static SVC_STATUS_HANDLE: AtomicI64 = AtomicI64::new(0);
    static SVC_STOP: AtomicBool = AtomicBool::new(false);

    fn state() -> &'static Mutex<HangupState> {
        HANGUP_STATE.get_or_init(|| Mutex::new(HangupState::default()))
    }

    fn last_input_tick() -> u32 {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        unsafe {
            if GetLastInputInfo(&mut lii).as_bool() {
                lii.dwTime
            } else {
                GetTickCount()
            }
        }
    }

    fn release_power_request(raw: isize) {
        if raw != 0 {
            let h = HANDLE(raw as *mut c_void);
            unsafe {
                let _ = PowerClearRequest(h, POWER_REQUEST_DISPLAY_REQUIRED);
                let _ = PowerClearRequest(h, POWER_REQUEST_SYSTEM_REQUIRED);
                let _ = PowerClearRequest(h, POWER_REQUEST_EXECUTION_REQUIRED);
                let _ = CloseHandle(h);
            }
        }
    }

    fn restore_saved_brightness(saved: Vec<(usize, u32)>) {
        for (slot, cur) in saved {
            crate::monitors::set_value(slot, cur);
        }
    }

    fn virtual_screen_rect() -> (i32, i32, i32, i32) {
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            (x, y, w, h)
        }
    }

    fn wake_physical_monitor() {
        unsafe {
            let _ = SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
            let mut dummy = 0usize;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SYSCOMMAND,
                WPARAM(SC_MONITORPOWER),
                LPARAM(-1),
                SMTO_ABORTIFHUNG,
                400,
                Some(&mut dummy),
            );
            let inp = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn is_active() -> bool {
        HANGUP_ACTIVE.load(Ordering::Acquire)
    }

    pub fn wake_display() {
        if is_active() {
            let used_dpms = state()
                .lock()
                .map(|g| g.used_dpms)
                .unwrap_or(false);
            let _ = set_active(false);
            if used_dpms {
                wake_physical_monitor();
            }
            return;
        }
        wake_physical_monitor();
    }

    unsafe extern "system" fn blackout_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => {
                let hdc = windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut c_void);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                let _ = FillRect(hdc, &rc, brush);
                LRESULT(1)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                let _ = FillRect(hdc, &rc, brush);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_SETCURSOR => {
                SetCursor(HCURSOR::default());
                LRESULT(1)
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_KEYDOWN | WM_SYSKEYDOWN => {
                let past_grace = state()
                    .lock()
                    .map(|g| g.enabled_at.elapsed() >= Duration::from_millis(600))
                    .unwrap_or(true);
                if past_grace {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                let (vx, vy, vw, vh) = virtual_screen_rect();
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    vx,
                    vy,
                    vw,
                    vh,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == BLACKOUT_TIMER_ID {
                    let (should_close, reassert_topmost) = {
                        let mut g = state().lock().unwrap_or_else(|e| e.into_inner());
                        if !g.active || g.active_gen != HANGUP_GEN.load(Ordering::Acquire) {
                            (true, false)
                        } else {
                            g.timer_ticks = g.timer_ticks.wrapping_add(1);
                            let reassert = g.timer_ticks % 8 == 0;
                            let elapsed_ok = g.enabled_at.elapsed() >= Duration::from_millis(1200);
                            let cur_tick = last_input_tick();
                            let moved = elapsed_ok
                                && cur_tick != g.enabled_input_tick
                                && cur_tick.wrapping_sub(g.enabled_input_tick) > 1200;
                            (moved, reassert)
                        }
                    };
                    if should_close {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    } else if reassert_topmost {
                        let (vx, vy, vw, vh) = virtual_screen_rect();
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            vx,
                            vy,
                            vw,
                            vh,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(hwnd, BLACKOUT_TIMER_ID);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn set_active(enable: bool) -> bool {
        if enable {
            let dpms_opt = crate::lan_share::config().hangup_dpms_off;
            let saved_list: Vec<(usize, u32)> = crate::monitors::snapshot()
                .into_iter()
                .filter(|m| m.controllable())
                .map(|m| (m.slot, m.cur))
                .collect();
            let prev_hwnd = BLACKOUT_HWND.swap(0, Ordering::AcqRel);
            if prev_hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(prev_hwnd as *mut c_void),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }

            let gen = HANGUP_GEN.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
            let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
            if guard.power_req == 0 {
                let reason_w: Vec<u16> = "AuraIsle 纯黑息屏保持系统与互联在线"
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let ctx = ReasonContext {
                    version: 0,
                    flags: 1, // POWER_REQUEST_CONTEXT_SIMPLE_STRING
                    simple_reason_string: reason_w.as_ptr(),
                };
                unsafe {
                    let h = PowerCreateRequest(&ctx);
                    if !h.is_invalid() && !h.0.is_null() {
                        let _ = PowerSetRequest(h, POWER_REQUEST_DISPLAY_REQUIRED);
                        let _ = PowerSetRequest(h, POWER_REQUEST_SYSTEM_REQUIRED);
                        let _ = PowerSetRequest(h, POWER_REQUEST_EXECUTION_REQUIRED);
                        guard.power_req = h.0 as isize;
                    }
                }
            }
            if guard.saved_brightness.is_empty() && !saved_list.is_empty() {
                guard.saved_brightness = saved_list.clone();
            }
            guard.active = true;
            guard.used_dpms = dpms_opt;
            guard.enabled_input_tick = last_input_tick();
            guard.enabled_at = Instant::now();
            guard.timer_ticks = 0;
            guard.active_gen = gen;
            HANGUP_ACTIVE.store(true, Ordering::Release);
            drop(guard);

            // 降暗硬件背光（无可控显示器时跳过）
            if !saved_list.is_empty() {
                crate::monitors::set_all_brightness_pct(0);
            }

            let _ = std::thread::Builder::new()
                .name("auralsle-blackout".into())
                .spawn(move || {
                    unsafe {
                        let _ = SetThreadExecutionState(
                            ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
                        );
                        let hinst = GetModuleHandleW(None).unwrap_or_default();
                        let wc = WNDCLASSW {
                            lpfnWndProc: Some(blackout_wndproc),
                            hInstance: hinst.into(),
                            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                            hCursor: HCURSOR::default(),
                            lpszClassName: BLACKOUT_CLASS,
                            ..Default::default()
                        };
                        let _ = RegisterClassW(&wc);
                        let (vx, vy, vw, vh) = virtual_screen_rect();
                        let hwnd = CreateWindowExW(
                            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                            BLACKOUT_CLASS,
                            w!(""),
                            WS_POPUP | WS_VISIBLE,
                            vx,
                            vy,
                            vw,
                            vh,
                            HWND::default(),
                            None,
                            hinst,
                            None,
                        );
                        if let Ok(hwnd) = hwnd {
                            if HANGUP_GEN.load(Ordering::Acquire) != gen {
                                let _ = DestroyWindow(hwnd);
                                let _ = SetThreadExecutionState(ES_CONTINUOUS);
                                return;
                            }
                            BLACKOUT_HWND.store(hwnd.0 as isize, Ordering::Release);
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                vx,
                                vy,
                                vw,
                                vh,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                            let _ = SetTimer(hwnd, BLACKOUT_TIMER_ID, 250, None);
                            // 仅在用户显式勾选高级 DPMS 开关时才发送 SC_MONITORPOWER = 2
                            if dpms_opt {
                                std::thread::spawn(move || {
                                    std::thread::sleep(Duration::from_millis(380));
                                    if HANGUP_GEN.load(Ordering::Acquire) == gen
                                        && HANGUP_ACTIVE.load(Ordering::Acquire)
                                    {
                                        let mut dummy = 0usize;
                                        let _ = SendMessageTimeoutW(
                                            HWND_BROADCAST,
                                            WM_SYSCOMMAND,
                                            WPARAM(SC_MONITORPOWER),
                                            LPARAM(2),
                                            SMTO_ABORTIFHUNG,
                                            500,
                                            Some(&mut dummy),
                                        );
                                    }
                                });
                            }
                            let mut msg = MSG::default();
                            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                            let _ = BLACKOUT_HWND.compare_exchange(
                                hwnd.0 as isize,
                                0,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            );
                        }
                        let _ = SetThreadExecutionState(ES_CONTINUOUS);
                    }
                    if HANGUP_GEN.load(Ordering::Acquire) == gen {
                        let _ = set_active(false);
                        crate::lan_share::bump_sse_external();
                    }
                });
            true
        } else {
            let _ = HANGUP_GEN.fetch_add(1, Ordering::AcqRel);
            let hwnd_raw = BLACKOUT_HWND.swap(0, Ordering::AcqRel);
            if hwnd_raw != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd_raw as *mut c_void),
                        WM_CLOSE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            let (raw, saved) = {
                let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
                guard.active = false;
                guard.used_dpms = false;
                let raw = guard.power_req;
                guard.power_req = 0;
                let saved = std::mem::take(&mut guard.saved_brightness);
                HANGUP_ACTIVE.store(false, Ordering::Release);
                (raw, saved)
            };
            release_power_request(raw);
            restore_saved_brightness(saved);
            unsafe {
                let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
            false
        }
    }

    pub fn unlock_service_installed() -> bool {
        let name_w: Vec<u16> = UNLOCK_SERVICE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
            if scm == 0 {
                return false;
            }
            let svc = OpenServiceW(scm, name_w.as_ptr(), SERVICE_QUERY_STATUS);
            let exists = svc != 0;
            if svc != 0 {
                let _ = CloseServiceHandle(svc);
            }
            let _ = CloseServiceHandle(scm);
            exists
        }
    }

    pub fn unlock_service_running() -> bool {
        let name_w: Vec<u16> = UNLOCK_SERVICE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
            if scm == 0 {
                return false;
            }
            let svc = OpenServiceW(scm, name_w.as_ptr(), SERVICE_QUERY_STATUS);
            let mut running = false;
            if svc != 0 {
                let mut st = ServiceStatus {
                    dw_service_type: 0,
                    dw_current_state: 0,
                    dw_controls_accepted: 0,
                    dw_win32_exit_code: 0,
                    dw_service_specific_exit_code: 0,
                    dw_check_point: 0,
                    dw_wait_hint: 0,
                };
                if QueryServiceStatus(svc, &mut st) != 0 {
                    running = st.dw_current_state == SERVICE_RUNNING;
                }
                let _ = CloseServiceHandle(svc);
            }
            let _ = CloseServiceHandle(scm);
            running
        }
    }

    pub fn install_unlock_service_uac() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
        let bin_path = format!("\"{}\" --unlock-service", exe.display());
        let cmd = format!(
            "/c sc.exe stop {UNLOCK_SERVICE_NAME} >nul 2>&1 & sc.exe delete {UNLOCK_SERVICE_NAME} >nul 2>&1 & ping -n 2 127.0.0.1 >nul & sc.exe create {UNLOCK_SERVICE_NAME} binPath= \"{}\" start= auto DisplayName= \"AuraIsle 锁屏解锁助手\" & sc.exe description {UNLOCK_SERVICE_NAME} \"AuraIsle 锁屏解锁助手（支持 Windows Hello PIN 与登录密码）\" & sc.exe failure {UNLOCK_SERVICE_NAME} reset= 86400 actions= restart/3000 & sc.exe start {UNLOCK_SERVICE_NAME}",
            bin_path.replace('"', "\\\"")
        );
        let cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("runas"),
                w!("cmd.exe"),
                PCWSTR(cmd_w.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if (rc.0 as isize) > 32 {
            Ok(())
        } else {
            Err("已取消管理员授权".to_owned())
        }
    }

    pub fn uninstall_unlock_service_uac() -> Result<(), String> {
        let cmd = format!(
            "/c sc.exe stop {UNLOCK_SERVICE_NAME} >nul 2>&1 & sc.exe delete {UNLOCK_SERVICE_NAME}"
        );
        let cmd_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("runas"),
                w!("cmd.exe"),
                PCWSTR(cmd_w.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if (rc.0 as isize) > 32 {
            Ok(())
        } else {
            Err("已取消管理员授权".to_owned())
        }
    }

    fn report_svc_state(current_state: u32, exit_code: u32, wait_hint: u32) {
        let handle = SVC_STATUS_HANDLE.load(Ordering::Acquire) as isize;
        if handle == 0 {
            return;
        }
        let st = ServiceStatus {
            dw_service_type: SERVICE_WIN32_OWN_PROCESS,
            dw_current_state: current_state,
            dw_controls_accepted: if current_state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP
            } else {
                0
            },
            dw_win32_exit_code: exit_code,
            dw_service_specific_exit_code: 0,
            dw_check_point: 0,
            dw_wait_hint: wait_hint,
        };
        unsafe {
            let _ = SetServiceStatus(handle, &st);
        }
    }

    unsafe extern "system" fn svc_ctrl_handler(ctrl: u32) {
        if ctrl == SERVICE_CONTROL_STOP {
            SVC_STOP.store(true, Ordering::Release);
            report_svc_state(SERVICE_STOP_PENDING, 0, 2000);
            let _ = std::fs::OpenOptions::new().write(true).open(UNLOCK_PIPE_NAME);
        }
    }

    fn find_winlogon_pid(session_id: u32) -> Option<u32> {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("winlogon.exe") {
                        let mut sid = 0u32;
                        if ProcessIdToSessionId(pe.th32ProcessID, &mut sid).is_ok()
                            && sid == session_id
                        {
                            found = Some(pe.th32ProcessID);
                            break;
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
            found
        }
    }

    fn spawn_winlogon_worker(
        password: &str,
        cred_type: UnlockCredType,
    ) -> Result<serde_json::Value, String> {
        let session_id = unsafe { WTSGetActiveConsoleSessionId() };
        if session_id == u32::MAX {
            return Err("未找到活动控制台会话".to_owned());
        }
        let wl_pid = find_winlogon_pid(session_id)
            .ok_or_else(|| "未找到当前会话 winlogon.exe".to_owned())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd_w: Vec<u16> = format!("\"{}\" --unlock-worker", exe.display())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut desktop_w: Vec<u16> = r"winsta0\winlogon"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, wl_pid)
                .map_err(|e| format!("打开 winlogon 失败：{e}"))?;
            let desired_tok = TOKEN_DUPLICATE
                | TOKEN_QUERY
                | TOKEN_ASSIGN_PRIMARY
                | TOKEN_ADJUST_DEFAULT
                | TOKEN_ADJUST_SESSIONID;
            let mut tok = HANDLE::default();
            if OpenProcessToken(proc_h, desired_tok, &mut tok).is_err() {
                let _ = CloseHandle(proc_h);
                return Err("获取 winlogon 令牌失败".to_owned());
            }
            let mut dup_tok = HANDLE::default();
            let dup_ok = DuplicateTokenEx(
                tok,
                desired_tok,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut dup_tok,
            )
            .is_ok();
            let _ = CloseHandle(tok);
            let _ = CloseHandle(proc_h);
            if !dup_ok {
                return Err("复制系统令牌失败".to_owned());
            }

            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: std::ptr::null_mut(),
                bInheritHandle: true.into(),
            };
            let mut in_rd = HANDLE::default();
            let mut in_wr = HANDLE::default();
            if CreatePipe(&mut in_rd, &mut in_wr, Some(&sa), 2048).is_err() {
                let _ = CloseHandle(dup_tok);
                return Err("创建匿名输入管道失败".to_owned());
            }
            let _ = SetHandleInformation(in_wr, 1 /* HANDLE_FLAG_INHERIT */, 0);

            let mut out_rd = HANDLE::default();
            let mut out_wr = HANDLE::default();
            if CreatePipe(&mut out_rd, &mut out_wr, Some(&sa), 2048).is_err() {
                let _ = CloseHandle(in_rd);
                let _ = CloseHandle(in_wr);
                let _ = CloseHandle(dup_tok);
                return Err("创建匿名输出管道失败".to_owned());
            }
            let _ = SetHandleInformation(out_rd, 1 /* HANDLE_FLAG_INHERIT */, 0);

            let si = STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOW>() as u32,
                lpDesktop: windows::core::PWSTR(desktop_w.as_mut_ptr()),
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: in_rd,
                hStdOutput: out_wr,
                hStdError: out_wr,
                ..Default::default()
            };
            let mut pi = PROCESS_INFORMATION::default();
            let spawn_res = CreateProcessAsUserW(
                dup_tok,
                PCWSTR::null(),
                windows::core::PWSTR(cmd_w.as_mut_ptr()),
                None,
                None,
                true,
                CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            );
            let _ = CloseHandle(in_rd);
            let _ = CloseHandle(out_wr);
            let _ = CloseHandle(dup_tok);
            if let Err(e) = spawn_res {
                let _ = CloseHandle(in_wr);
                let _ = CloseHandle(out_rd);
                return Err(format!("启动锁屏输入工作进程失败：{e}"));
            }

            let mut payload = serde_json::json!({
                "cred_type": cred_type.as_str(),
                "password": password,
            })
            .to_string()
            .into_bytes();
            payload.push(b'\n');
            let mut written = 0u32;
            let _ = WriteFile(
                in_wr,
                payload.as_ptr(),
                payload.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            );
            let _ = FlushFileBuffers(in_wr);
            zeroize_bytes(&mut payload);
            let _ = CloseHandle(in_wr);

            let _ = WaitForSingleObject(pi.hProcess, 9000);
            let mut code = 1u32;
            let _ = GetExitCodeProcess(pi.hProcess, &mut code);
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);

            let mut out_buf = vec![0u8; 2048];
            let mut n_out = 0u32;
            let _ = ReadFile(
                out_rd,
                out_buf.as_mut_ptr(),
                out_buf.len() as u32,
                &mut n_out,
                std::ptr::null_mut(),
            );
            let _ = CloseHandle(out_rd);
            if n_out > 0 {
                let line = String::from_utf8_lossy(&out_buf[..n_out as usize]);
                for ln in line.lines().rev() {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(ln.trim()) {
                        return Ok(v);
                    }
                }
            }
            if code == 0 {
                Ok(serde_json::json!({ "ok": true, "code": "submitted", "mode": cred_type.as_str() }))
            } else {
                Err(format!("解锁工作进程退出码 {code}"))
            }
        }
    }

    fn run_pipe_server() {
        let pipe_w: Vec<u16> = UNLOCK_PIPE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let sddl = w!("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let has_sd = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl,
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .is_ok()
        };
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: if has_sd { sd.0 } else { std::ptr::null_mut() },
            bInheritHandle: false.into(),
        };

        while !SVC_STOP.load(Ordering::Acquire) {
            let pipe = unsafe {
                CreateNamedPipeW(
                    PCWSTR(pipe_w.as_ptr()),
                    windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    2048,
                    2048,
                    0,
                    Some(&sa),
                )
            };
            if pipe.is_invalid() {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            let connected = unsafe { ConnectNamedPipe(pipe, None) }.is_ok()
                || unsafe { GetLastError().0 == 535 }; // ERROR_PIPE_CONNECTED
            if connected && !SVC_STOP.load(Ordering::Acquire) {
                let mut buf = vec![0u8; 2048];
                let mut nread = 0u32;
                let ok = unsafe {
                    ReadFile(
                        pipe,
                        buf.as_mut_ptr(),
                        buf.len() as u32,
                        &mut nread,
                        std::ptr::null_mut(),
                    ) != 0
                };
                let mut reply = serde_json::json!({ "ok": false, "error": "empty" });
                if ok && nread > 0 {
                    if let Ok(mut v) =
                        serde_json::from_slice::<serde_json::Value>(&buf[..nread as usize])
                    {
                        let op = v.get("op").and_then(|s| s.as_str()).unwrap_or("");
                        if op == "ping" {
                            reply = serde_json::json!({ "ok": true });
                        } else if op == "unlock" {
                            let cred_type = UnlockCredType::from_str_opt(
                                v.get("cred_type").and_then(|s| s.as_str()).unwrap_or("auto"),
                            );
                            let mut pwd = v
                                .get("password")
                                .and_then(|s| s.as_str())
                                .unwrap_or("")
                                .to_owned();
                            if let Some(obj) = v.as_object_mut() {
                                obj.remove("password");
                            }
                            if pwd.is_empty() {
                                reply = serde_json::json!({ "ok": false, "error": "empty_password" });
                            } else {
                                reply = match spawn_winlogon_worker(&pwd, cred_type) {
                                    Ok(wv) => wv,
                                    Err(e) => serde_json::json!({ "ok": false, "error": e }),
                                };
                            }
                            let pbytes = unsafe { pwd.as_bytes_mut() };
                            zeroize_bytes(pbytes);
                        }
                    }
                }
                zeroize_bytes(&mut buf);
                let out = format!("{reply}\n").into_bytes();
                let mut written = 0u32;
                unsafe {
                    let _ = WriteFile(
                        pipe,
                        out.as_ptr(),
                        out.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    );
                    let _ = FlushFileBuffers(pipe);
                    let _ = DisconnectNamedPipe(pipe);
                }
            }
            unsafe {
                let _ = CloseHandle(pipe);
            }
        }
        if has_sd && !sd.0.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(sd.0));
            }
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
        let name_w: Vec<u16> = UNLOCK_SERVICE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let h = RegisterServiceCtrlHandlerW(name_w.as_ptr(), svc_ctrl_handler);
        SVC_STATUS_HANDLE.store(h as i64, Ordering::Release);
        SVC_STOP.store(false, Ordering::Release);
        report_svc_state(SERVICE_START_PENDING, 0, 1500);
        report_svc_state(SERVICE_RUNNING, 0, 0);
        run_pipe_server();
        report_svc_state(SERVICE_STOPPED, 0, 0);
    }

    pub fn run_unlock_service() -> ExitCode {
        let name_w: Vec<u16> = UNLOCK_SERVICE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let table = [
            ServiceTableEntryW {
                lp_service_name: name_w.as_ptr(),
                lp_service_proc: Some(service_main),
            },
            ServiceTableEntryW {
                lp_service_name: std::ptr::null(),
                lp_service_proc: None,
            },
        ];
        let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) != 0 };
        if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }

    fn emit_worker_json(val: serde_json::Value) {
        let out = format!("{val}\n");
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(out.as_bytes());
        let _ = stdout.flush();
    }

    fn send_vk_physical(vk: u16, up: bool) {
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
        let inp = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            let _ = SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn tap_vk_physical(vk: u16) {
        send_vk_physical(vk, false);
        std::thread::sleep(Duration::from_millis(12));
        send_vk_physical(vk, true);
    }

    fn send_char_physical(ch: char) {
        if (' '..='~').contains(&ch) {
            let mapped = unsafe { VkKeyScanW(ch as u16) };
            if mapped != -1 {
                let vk = (mapped & 0xFF) as u16;
                let shift_bits = ((mapped >> 8) & 0xFF) as u8;
                let mut need_shift = (shift_bits & 1) != 0;
                let need_ctrl = (shift_bits & 2) != 0;
                let need_alt = (shift_bits & 4) != 0;
                let caps_on = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 };
                if ch.is_ascii_alphabetic() && caps_on {
                    need_shift = !need_shift;
                }
                if need_ctrl {
                    send_vk_physical(VK_CONTROL.0, false);
                }
                if need_alt {
                    send_vk_physical(VK_MENU.0, false);
                }
                if need_shift {
                    send_vk_physical(VK_SHIFT.0, false);
                }
                tap_vk_physical(vk);
                if need_shift {
                    send_vk_physical(VK_SHIFT.0, true);
                }
                if need_alt {
                    send_vk_physical(VK_MENU.0, true);
                }
                if need_ctrl {
                    send_vk_physical(VK_CONTROL.0, true);
                }
                return;
            }
        }
        // 非 ASCII 或无当前键盘布局映射字符的兜底
        let mut units = [0u16; 2];
        for u in ch.encode_utf16(&mut units).iter().copied() {
            let inputs = [
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: u,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
                INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: u,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                },
            ];
            unsafe {
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    fn send_str_physical(s: &str) {
        for ch in s.chars() {
            send_char_physical(ch);
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    fn click_virtual_screen_point(px: i32, py: i32) {
        let (vx, vy, vw, vh) = virtual_screen_rect();
        if vw <= 1 || vh <= 1 {
            return;
        }
        let nx = (((px - vx) as i64) * 65535 / (vw as i64 - 1)).clamp(0, 65535) as i32;
        let ny = (((py - vy) as i64) * 65535 / (vh as i64 - 1)).clamp(0, 65535) as i32;
        let mv = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: nx,
                    dy: ny,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let dn = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: nx,
                    dy: ny,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: nx,
                    dy: ny,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_LEFTUP | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            let _ = SendInput(&[mv], std::mem::size_of::<INPUT>() as i32);
            std::thread::sleep(Duration::from_millis(20));
            let _ = SendInput(&[dn, up], std::mem::size_of::<INPUT>() as i32);
        }
    }

    struct UiaElemInfo {
        elem: IUIAutomationElement,
        ctrl_type: i32,
        is_password: bool,
        name: String,
        auto_id: String,
        rect: RECT,
    }

    impl UiaElemInfo {
        fn has_rect(&self) -> bool {
            self.rect.right > self.rect.left && self.rect.bottom > self.rect.top
        }

        fn click_center(&self) {
            if self.has_rect() {
                let cx = (self.rect.left + self.rect.right) / 2;
                let cy = (self.rect.top + self.rect.bottom) / 2;
                click_virtual_screen_point(cx, cy);
            }
        }

        fn invoke_or_click(&self) {
            unsafe {
                if let Ok(inv) = self
                    .elem
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                {
                    if inv.Invoke().is_ok() {
                        return;
                    }
                }
            }
            self.click_center();
        }
    }

    unsafe fn scan_uia(uia: &IUIAutomation) -> Vec<UiaElemInfo> {
        let mut out = Vec::new();
        let Ok(root) = uia.GetRootElement() else {
            return out;
        };
        let Ok(cond) = uia.CreateTrueCondition() else {
            return out;
        };
        let Ok(arr) = root.FindAll(TreeScope_Descendants, &cond) else {
            return out;
        };
        let len = arr.Length().unwrap_or(0).clamp(0, 500);
        for i in 0..len {
            let Ok(elem) = arr.GetElement(i) else {
                continue;
            };
            let enabled = elem.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
            let offscreen = elem
                .CurrentIsOffscreen()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if !enabled || offscreen {
                continue;
            }
            let ctrl_type = elem.CurrentControlType().map(|c| c.0).unwrap_or(0);
            let is_password = elem
                .CurrentIsPassword()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let name = elem
                .CurrentName()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let auto_id = elem
                .CurrentAutomationId()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let rect = elem.CurrentBoundingRectangle().unwrap_or_default();
            out.push(UiaElemInfo {
                elem,
                ctrl_type,
                is_password,
                name,
                auto_id,
                rect,
            });
        }
        out
    }

    fn is_actionable_button(e: &UiaElemInfo) -> bool {
        e.ctrl_type == UIA_ButtonControlTypeId.0
            || e.ctrl_type == UIA_ListItemControlTypeId.0
            || e.ctrl_type == UIA_HyperlinkControlTypeId.0
    }

    fn find_matching_edit(items: &[UiaElemInfo], target: UnlockCredType) -> Option<&UiaElemInfo> {
        let mut fallback_edit: Option<&UiaElemInfo> = None;
        for e in items {
            if e.ctrl_type != UIA_EditControlTypeId.0 && !e.is_password {
                continue;
            }
            let kind = classify_edit_field(&e.name, &e.auto_id);
            match target {
                UnlockCredType::Pin if kind == EditKind::Pin => return Some(e),
                UnlockCredType::Password if kind == EditKind::Password => return Some(e),
                UnlockCredType::Auto => return Some(e),
                _ => {
                    if kind == EditKind::Unknown && fallback_edit.is_none() {
                        fallback_edit = Some(e);
                    }
                }
            }
        }
        // 若已知当前只有未知类型编辑框且无冲突，则允许兜底使用
        if matches!(target, UnlockCredType::Auto) {
            return fallback_edit;
        }
        let any_known_opposite = items.iter().any(|e| {
            (e.ctrl_type == UIA_EditControlTypeId.0 || e.is_password)
                && matches!(
                    (target, classify_edit_field(&e.name, &e.auto_id)),
                    (UnlockCredType::Pin, EditKind::Password)
                        | (UnlockCredType::Password, EditKind::Pin)
                )
        });
        if !any_known_opposite {
            fallback_edit
        } else {
            None
        }
    }

    fn has_any_login_control(items: &[UiaElemInfo]) -> bool {
        items.iter().any(|e| {
            e.ctrl_type == UIA_EditControlTypeId.0
                || e.is_password
                || is_signin_options_button(&e.name, &e.auto_id)
                || is_dismiss_ok_button(&e.name)
                || match_option_button(&e.name, &e.auto_id, UnlockCredType::Pin) > 0
                || match_option_button(&e.name, &e.auto_id, UnlockCredType::Password) > 0
        })
    }

    fn best_option_button<'a>(
        items: &'a [UiaElemInfo],
        target: UnlockCredType,
    ) -> Option<&'a UiaElemInfo> {
        items
            .iter()
            .filter(|e| is_actionable_button(e))
            .filter_map(|e| {
                let s = match_option_button(&e.name, &e.auto_id, target);
                (s > 0).then_some((s, e))
            })
            .max_by_key(|(s, _)| *s)
            .map(|(_, e)| e)
    }

    pub fn run_unlock_worker() -> ExitCode {
        let mut raw = vec![0u8; 2048];
        let mut got = 0usize;
        unsafe {
            let h_in = GetStdHandle(0xFFFF_FFF6 /* STD_INPUT_HANDLE */);
            if !h_in.is_invalid() && !h_in.0.is_null() {
                let mut n = 0u32;
                if ReadFile(
                    h_in,
                    raw.as_mut_ptr(),
                    raw.len() as u32,
                    &mut n,
                    std::ptr::null_mut(),
                ) != 0
                {
                    got = n as usize;
                }
            }
        }
        let end = raw[..got]
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .unwrap_or(got);
        let input_str = String::from_utf8_lossy(&raw[..end]).into_owned();
        zeroize_bytes(&mut raw);

        let (req_type, mut pwd) = if let Ok(mut v) =
            serde_json::from_str::<serde_json::Value>(&input_str)
        {
            let ct = UnlockCredType::from_str_opt(
                v.get("cred_type").and_then(|s| s.as_str()).unwrap_or("auto"),
            );
            let p = v
                .get("password")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_owned();
            if let Some(obj) = v.as_object_mut() {
                obj.remove("password");
            }
            (ct, p)
        } else {
            (UnlockCredType::Auto, input_str)
        };
        if pwd.is_empty() {
            emit_worker_json(serde_json::json!({ "ok": false, "error": "empty_password" }));
            return ExitCode::FAILURE;
        }

        wake_physical_monitor();
        std::thread::sleep(Duration::from_millis(260));

        let target = if matches!(req_type, UnlockCredType::Auto) {
            resolve_auto_cred_type(&pwd)
        } else {
            req_type
        };

        let com_ok = unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_ok() {
                true
            } else {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok()
            }
        };

        let uia: Option<IUIAutomation> = unsafe {
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
        };

        let mut submitted_mode = target;
        if let Some(ref uia) = uia {
            // 1) 掀开 Windows 锁屏封面幕布（最多 3 次）
            let mut items = unsafe { scan_uia(uia) };
            for _ in 0..3 {
                if has_any_login_control(&items) {
                    break;
                }
                tap_vk_physical(VK_ESCAPE.0);
                let (vx, vy, vw, vh) = virtual_screen_rect();
                click_virtual_screen_point(vx + vw / 2, vy + (vh as f32 * 0.22) as i32);
                std::thread::sleep(Duration::from_millis(520));
                items = unsafe { scan_uia(uia) };
            }

            // 2) 若停留在上次错误密码的「确定」弹窗，先关掉
            let has_edit = items
                .iter()
                .any(|e| e.ctrl_type == UIA_EditControlTypeId.0 || e.is_password);
            if !has_edit {
                if let Some(ok_btn) = items
                    .iter()
                    .find(|e| is_actionable_button(e) && is_dismiss_ok_button(&e.name))
                {
                    ok_btn.invoke_or_click();
                    std::thread::sleep(Duration::from_millis(420));
                    items = unsafe { scan_uia(uia) };
                }
            }

            // 3) 若未指定类型且已有可见输入框，跟随当前可见输入框
            let effective_target = if matches!(req_type, UnlockCredType::Auto) {
                let visible_kind = items
                    .iter()
                    .find(|e| e.ctrl_type == UIA_EditControlTypeId.0 || e.is_password)
                    .map(|e| classify_edit_field(&e.name, &e.auto_id));
                match visible_kind {
                    Some(EditKind::Pin) => UnlockCredType::Pin,
                    Some(EditKind::Password) => UnlockCredType::Password,
                    _ => target,
                }
            } else {
                target
            };
            submitted_mode = effective_target;

            // 4) 若当前是 Windows Hello 人脸/指纹等待态或凭据框不匹配，自动点击「登录选项」切换
            let mut matched = find_matching_edit(&items, effective_target).is_some();
            if !matched {
                if let Some(opt_btn) = best_option_button(&items, effective_target) {
                    opt_btn.invoke_or_click();
                    std::thread::sleep(Duration::from_millis(450));
                    items = unsafe { scan_uia(uia) };
                    matched = find_matching_edit(&items, effective_target).is_some();
                }
            }
            if !matched {
                if let Some(si_btn) = items
                    .iter()
                    .find(|e| is_actionable_button(e) && is_signin_options_button(&e.name, &e.auto_id))
                {
                    si_btn.invoke_or_click();
                    std::thread::sleep(Duration::from_millis(450));
                    items = unsafe { scan_uia(uia) };
                    if let Some(opt_btn) = best_option_button(&items, effective_target) {
                        opt_btn.invoke_or_click();
                        std::thread::sleep(Duration::from_millis(480));
                        items = unsafe { scan_uia(uia) };
                        matched = find_matching_edit(&items, effective_target).is_some();
                    }
                }
            }

            if !matched && !items.is_empty() {
                let pbytes = unsafe { pwd.as_bytes_mut() };
                zeroize_bytes(pbytes);
                if com_ok {
                    unsafe { CoUninitialize() };
                }
                let (code, msg) = match effective_target {
                    UnlockCredType::Pin => (
                        "pin_not_available",
                        "锁屏界面未找到 Windows Hello PIN 输入框，请切换为「登录密码」或检查电脑是否已启用 PIN",
                    ),
                    _ => (
                        "password_not_available",
                        "锁屏界面未找到传统密码输入框，可能已开启「仅允许 Windows Hello 登录」，请切换为「Windows Hello PIN」",
                    ),
                };
                emit_worker_json(serde_json::json!({
                    "ok": false,
                    "code": code,
                    "error": msg,
                    "mode": effective_target.as_str(),
                }));
                return ExitCode::SUCCESS;
            }

            // 5) 聚焦输入框并物理键码输入
            if let Some(edit) = find_matching_edit(&items, effective_target) {
                unsafe {
                    let _ = edit.elem.SetFocus();
                }
                edit.click_center();
                std::thread::sleep(Duration::from_millis(90));
            }

            send_vk_physical(VK_CONTROL.0, false);
            tap_vk_physical(b'A' as u16);
            send_vk_physical(VK_CONTROL.0, true);
            tap_vk_physical(VK_BACK.0);
            std::thread::sleep(Duration::from_millis(50));

            send_str_physical(&pwd);
            let pbytes = unsafe { pwd.as_bytes_mut() };
            zeroize_bytes(pbytes);

            if matches!(submitted_mode, UnlockCredType::Pin) {
                // Windows Hello 数字 PIN 输入完毕后通常自动提交；仅在复杂 PIN 仍停留在输入框时补按回车
                std::thread::sleep(Duration::from_millis(550));
                let after = unsafe { scan_uia(uia) };
                if after
                    .iter()
                    .any(|e| e.ctrl_type == UIA_EditControlTypeId.0 || e.is_password)
                {
                    tap_vk_physical(VK_RETURN.0);
                }
            } else {
                std::thread::sleep(Duration::from_millis(90));
                tap_vk_physical(VK_RETURN.0);
            }
        } else {
            // UIA 不可用时的兜底：物理掀幕 + 物理键码输入 + 回车
            tap_vk_physical(VK_ESCAPE.0);
            std::thread::sleep(Duration::from_millis(500));
            send_str_physical(&pwd);
            let pbytes = unsafe { pwd.as_bytes_mut() };
            zeroize_bytes(pbytes);
            std::thread::sleep(Duration::from_millis(90));
            tap_vk_physical(VK_RETURN.0);
        }

        if com_ok {
            unsafe { CoUninitialize() };
        }
        emit_worker_json(serde_json::json!({
            "ok": true,
            "code": "submitted",
            "mode": submitted_mode.as_str(),
        }));
        ExitCode::SUCCESS
    }

    pub fn request_remote_unlock(password: &str, cred_type: UnlockCredType) -> UnlockOutcome {
        wake_display();
        if !crate::system::screen_locked_uncached() {
            return UnlockOutcome::AlreadyUnlocked;
        }
        let helper_ready = unlock_service_running();
        if password.is_empty() {
            return UnlockOutcome::WokeOnly { helper_ready };
        }
        if !helper_ready {
            return UnlockOutcome::HelperNotInstalled;
        }
        let mut file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(UNLOCK_PIPE_NAME)
        {
            Ok(f) => f,
            Err(e) => return UnlockOutcome::Error(format!("无法连接解锁助手服务：{e}")),
        };
        let mut req_bytes = serde_json::json!({
            "op": "unlock",
            "cred_type": cred_type.as_str(),
            "password": password,
        })
        .to_string()
        .into_bytes();
        let write_ok = file.write_all(&req_bytes).and_then(|_| file.flush());
        zeroize_bytes(&mut req_bytes);
        if let Err(e) = write_ok {
            return UnlockOutcome::Error(format!("发送解锁请求失败：{e}"));
        }
        let mut reader = BufReader::new(file);
        let mut resp_line = String::new();
        if reader.read_line(&mut resp_line).is_err() {
            return UnlockOutcome::Error("解锁助手未返回结果".to_owned());
        }
        let resp: serde_json::Value = serde_json::from_str(&resp_line).unwrap_or_default();
        let mode = resp
            .get("mode")
            .and_then(|s| s.as_str())
            .unwrap_or(cred_type.as_str())
            .to_owned();
        if !resp.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
            let code = resp
                .get("code")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_owned();
            let err = resp
                .get("error")
                .and_then(|s| s.as_str())
                .unwrap_or("解锁失败")
                .to_owned();
            if code == "pin_not_available" || code == "password_not_available" {
                return UnlockOutcome::OptionNotAvailable { code, message: err };
            }
            return UnlockOutcome::Error(err);
        }
        // 等待最多 3.6s 验证是否已离开锁屏（适配 Windows Hello TPM 校验延迟）
        for _ in 0..24 {
            std::thread::sleep(Duration::from_millis(150));
            if !crate::system::screen_locked_uncached() {
                return UnlockOutcome::Unlocked { mode };
            }
        }
        UnlockOutcome::StillLocked { mode }
    }
}

#[cfg(windows)]
pub use win_impl::{
    install_unlock_service_uac, is_active, request_remote_unlock, run_unlock_service,
    run_unlock_worker, set_active, uninstall_unlock_service_uac, unlock_service_installed,
    unlock_service_running, wake_display,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeroize_bytes_clears_entire_buffer() {
        let mut secret = b"SuperSecret123!".to_vec();
        zeroize_bytes(&mut secret);
        assert!(secret.iter().all(|&b| b == 0));
    }

    #[test]
    fn constants_are_valid_non_remote_pipe() {
        assert!(UNLOCK_PIPE_NAME.starts_with(r"\\.\pipe\"));
        assert!(!UNLOCK_SERVICE_NAME.contains(' '));
    }

    #[test]
    fn resolve_auto_distinguishes_pin_and_password() {
        assert_eq!(resolve_auto_cred_type("1234"), UnlockCredType::Pin);
        assert_eq!(resolve_auto_cred_type("246810"), UnlockCredType::Pin);
        assert_eq!(resolve_auto_cred_type("123"), UnlockCredType::Password);
        assert_eq!(resolve_auto_cred_type("Passw0rd!"), UnlockCredType::Password);
        assert_eq!(resolve_auto_cred_type("1234567890123"), UnlockCredType::Password);
    }

    #[test]
    fn classify_edit_field_identifies_pin_and_password() {
        assert_eq!(classify_edit_field("PIN", ""), EditKind::Pin);
        assert_eq!(classify_edit_field("Windows Hello PIN", ""), EditKind::Pin);
        assert_eq!(classify_edit_field("", "PasswordField_Ngc"), EditKind::Pin);
        assert_eq!(classify_edit_field("密码", ""), EditKind::Password);
        assert_eq!(classify_edit_field("Password", ""), EditKind::Password);
        assert_eq!(classify_edit_field("", "UserEditBox"), EditKind::Unknown);
    }

    #[test]
    fn option_button_matching_rejects_forgot_and_unrelated_controls() {
        assert!(is_signin_options_button("登录选项", ""));
        assert!(is_signin_options_button("Sign-in options", ""));
        assert!(is_dismiss_ok_button("确定"));
        assert!(is_dismiss_ok_button("OK"));

        assert_eq!(match_option_button("忘记了我的 PIN", "", UnlockCredType::Pin), 0);
        assert_eq!(match_option_button("Forgot my PIN", "", UnlockCredType::Pin), 0);
        assert_eq!(match_option_button("重置密码", "", UnlockCredType::Password), 0);
        assert_eq!(match_option_button("显示密码", "", UnlockCredType::Password), 0);
        assert_eq!(match_option_button("PIN", "", UnlockCredType::Pin), 100);
        assert_eq!(match_option_button("密码", "", UnlockCredType::Password), 100);
        assert_eq!(match_option_button("Password", "", UnlockCredType::Password), 100);
        assert_eq!(match_option_button("PIN", "", UnlockCredType::Password), 0);
    }
}
