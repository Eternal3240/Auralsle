//! Windows 状态采样与经用户授权的通知读取。
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetLastInputInfo, LASTINPUTINFO, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification, UserNotificationChangedEventArgs};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};

#[path="notification_wake.rs"]
pub(crate) mod notification_wake;
use notification_wake::{NotificationEvent, NotificationLog};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub volume: Option<(u32, bool)>,
    pub audio_endpoint: Option<String>,
    pub caps: bool,
    pub num: bool,
    pub scroll: bool,
    pub network: bool,
    pub network_kind: NetworkKind,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Observation {
    pub system: Snapshot,
    pub input: Option<crate::input::State>,
    pub fullscreen_monitors: Vec<crate::display_layout::Bounds>,
    pub primary_window: Option<isize>,
    #[cfg(feature="sdk-js")]
    pub plugin_input_state: crate::input::PluginInputState,
}

/// 跨进程输入法查询和 COM 状态采样留在后台，只在状态改变时唤醒界面。
pub fn observe(ctx:eframe::egui::Context,initial:Snapshot,input:Option<crate::input::State>)->Receiver<Observation> {
    let(tx,rx)=mpsc::sync_channel(1);
    std::thread::Builder::new().name("auralsle-system".into()).spawn(move||{
        let mut current=Observation{system:initial,input,fullscreen_monitors:Vec::new(),primary_window:None,
            #[cfg(feature="sdk-js")] plugin_input_state:Default::default()};
        let mut delivered=None;
        let mut last_fullscreen = None;
        #[cfg(feature="sdk-js")]
        let mut previous_input=None;
        let mut sampled=crate::poll_clock::PollClock::default();
        let mut fs_sampled=crate::poll_clock::PollClock::default();
        let mut input_at=sampled;
        loop {
            let identity=crate::input::State::identity();
            let changed=identity.map(|state|(state.context,state.layout))!=current.input.map(|state|(state.context,state.layout));
            if changed || crate::input::switch_recent() || input_at.ready(std::time::Duration::from_secs(1)){
                current.input=crate::input::State::read();input_at=crate::poll_clock::PollClock::now();
            }
            let activity = fullscreen(false);
            if activity != last_fullscreen {
                last_fullscreen = activity;
                ctx.request_repaint();
            }
            if fs_sampled.ready(std::time::Duration::from_millis(100)){
                (current.fullscreen_monitors, current.primary_window) = window_coverage();
                fs_sampled=crate::poll_clock::PollClock::now();
            }
            if sampled.ready(std::time::Duration::from_millis(500)){
                current.system=Snapshot::read();
                sampled=crate::poll_clock::PollClock::now();
            }
            #[cfg(feature="sdk-js")]
            {
                current.plugin_input_state.update(previous_input,current.input,current.system.caps,current.system.num,current.system.scroll);
                previous_input=current.input;
            }
            if delivered.as_ref()!=Some(&current) {
                match tx.try_send(current.clone()) {
                    Ok(())=>{delivered=Some(current.clone());ctx.request_repaint();},
                    Err(mpsc::TrySendError::Disconnected(_))=>return,
                    Err(mpsc::TrySendError::Full(_))=>{},
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }).ok();
    rx
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetworkKind { Wifi, Ethernet, #[default] Other }
impl Snapshot {
    pub fn read() -> Self {
        unsafe {
            let device=audio_device().ok();
            let audio_endpoint=device.as_ref().and_then(|d|d.GetId().ok()).and_then(|id|{
                let text=id.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(id.0 as _));
                text
            });
            let volume = device.and_then(|d|d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL,None).ok()).and_then(|a| {
                Some((
                    (a.GetMasterVolumeLevelScalar().ok()? * 100.0).round() as u32,
                    a.GetMute().ok()?.as_bool(),
                ))
            });
            let (network, network_kind) = read_network_status();
            // 采样线程没有窗口循环，先检查自己的消息队列，再读取三个锁定键的切换位。
            let _=PeekMessageW(&mut MSG::default(),None,WM_KEYFIRST,WM_KEYLAST,PM_NOREMOVE);
            let toggled=|key:windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY|GetKeyState(i32::from(key.0))&1!=0;
            Self{volume,audio_endpoint,network,network_kind,caps:toggled(VK_CAPITAL),num:toggled(VK_NUMLOCK),scroll:toggled(VK_SCROLL)}
        }
    }
    pub fn changes(&self, old: &Self) -> Vec<(String, String)> {
        let mut out = vec![];
        if self.audio_endpoint == old.audio_endpoint && self.volume != old.volume {
            if let Some((v, mute)) = self.volume {
                out.push((
                    "系统音量".into(),
                    if mute {
                        "已静音".into()
                    } else {
                        format!("音量 {v}%")
                    },
                ));
            }
        }
        if self.caps != old.caps {
            out.push((
                "大写锁定".into(),
                if self.caps { "已开启" } else { "已关闭" }.into(),
            ));
        }
        if self.network != old.network || self.network && self.network_kind != old.network_kind {
            let kind=if self.network {self.network_kind}else{old.network_kind};
            let status=if self.network {"网络已连接"}else{"网络已断开"};
            out.push((
                "网络连接".into(),
                match kind {NetworkKind::Wifi=>format!("Wi-Fi · {status}"),NetworkKind::Ethernet=>format!("以太网 · {status}"),NetworkKind::Other=>status.into()},
            ));
        }
        out
    }
}

fn classify_profile_kind(p: &windows::Networking::Connectivity::ConnectionProfile) -> NetworkKind {
    if p.IsWlanConnectionProfile().unwrap_or(false) {
        NetworkKind::Wifi
    } else if p.NetworkAdapter().ok().and_then(|a| a.IanaInterfaceType().ok()) == Some(6) {
        NetworkKind::Ethernet
    } else {
        NetworkKind::Other
    }
}

/// 非阻塞公网连通性异步复核：解决 Windows NCSI 在代理/TUN/校园网/刚重连时长期停留在
/// LocalAccess 或 ConstrainedInternetAccess 导致岛仔一直停在「断网修路由」动作的问题。
fn poll_async_internet_probe(ncsi_online: bool) -> bool {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    static PROBE_ONLINE: AtomicBool = AtomicBool::new(true);
    static PROBE_RUNNING: AtomicBool = AtomicBool::new(false);
    static LAST_PROBE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

    if ncsi_online {
        PROBE_ONLINE.store(true, Ordering::Relaxed);
        return true;
    }

    let cached = PROBE_ONLINE.load(Ordering::Relaxed);
    let ttl = if cached { Duration::from_secs(4) } else { Duration::from_millis(1500) };
    let need_probe = {
        let lock = LAST_PROBE.get_or_init(|| Mutex::new(None));
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.map_or(true, |at| at.elapsed() >= ttl)
    };
    if need_probe && !PROBE_RUNNING.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new()
            .name("auralsle-net-probe".into())
            .spawn(|| {
                let timeout = Duration::from_millis(300);
                let endpoints = [
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(223, 5, 5, 5)), 53),
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(119, 29, 29, 29)), 53),
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)), 53),
                ];
                let ok = endpoints
                    .iter()
                    .any(|addr| TcpStream::connect_timeout(addr, timeout).is_ok());
                PROBE_ONLINE.store(ok, Ordering::Relaxed);
                let lock = LAST_PROBE.get_or_init(|| Mutex::new(None));
                if let Ok(mut guard) = lock.lock() {
                    *guard = Some(Instant::now());
                }
                PROBE_RUNNING.store(false, Ordering::Release);
            });
    }
    PROBE_ONLINE.load(Ordering::Relaxed)
}

fn read_network_status() -> (bool, NetworkKind) {
    use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
    let primary = NetworkInformation::GetInternetConnectionProfile().ok();
    let mut online = false;
    let mut has_active_link = false;
    let mut kind = NetworkKind::Other;

    if let Some(p) = primary.as_ref() {
        kind = classify_profile_kind(p);
        if let Ok(lvl) = p.GetNetworkConnectivityLevel() {
            if lvl == NetworkConnectivityLevel::InternetAccess {
                online = true;
            } else if lvl == NetworkConnectivityLevel::LocalAccess
                || lvl == NetworkConnectivityLevel::ConstrainedInternetAccess
            {
                has_active_link = true;
            }
        }
    }

    if !online {
        if let Ok(profiles) = NetworkInformation::GetConnectionProfiles() {
            let count = profiles.Size().unwrap_or(0);
            for i in 0..count {
                if let Ok(p) = profiles.GetAt(i) {
                    if let Ok(lvl) = p.GetNetworkConnectivityLevel() {
                        if lvl == NetworkConnectivityLevel::InternetAccess {
                            online = true;
                            if kind == NetworkKind::Other {
                                kind = classify_profile_kind(&p);
                            }
                            break;
                        } else if lvl == NetworkConnectivityLevel::LocalAccess
                            || lvl == NetworkConnectivityLevel::ConstrainedInternetAccess
                        {
                            has_active_link = true;
                            if kind == NetworkKind::Other {
                                kind = classify_profile_kind(&p);
                            }
                        }
                    }
                }
            }
        }
    }

    let _ = has_active_link;
    online = poll_async_internet_probe(online);

    (online, kind)
}

unsafe fn audio_device() -> Result<IMMDevice> {    thread_local! {static INITIALIZED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
    INITIALIZED.with(|v| {
        if !v.replace(true) {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    });
    // 每个采样线程复用枚举器，但每次仍查询当前默认设备，保留热插拔响应。
    thread_local! {static ENUMERATOR:std::cell::RefCell<Option<IMMDeviceEnumerator>>=const{std::cell::RefCell::new(None)};}
    ENUMERATOR.with(|slot| {
        let mut slot=slot.borrow_mut();
        if slot.is_none(){*slot=Some(CoCreateInstance(&MMDeviceEnumerator,None,CLSCTX_ALL)?);}
        let result=slot.as_ref().unwrap().GetDefaultAudioEndpoint(eRender,eConsole);
        if result.is_err(){*slot=None;}
        result
    })
}
unsafe fn audio() -> Result<IAudioEndpointVolume> {audio_device()?.Activate(CLSCTX_ALL,None)}
/// 设置主音量（0..100）；同时解除静音，拖动音量条时立刻能听到。
#[cfg(windows)]
pub fn set_volume(percent: u32) {
    unsafe {
        if let Ok(a) = audio() {
            let _ = a.SetMasterVolumeLevelScalar((percent.min(100) as f32) / 100.0, std::ptr::null());
            let _ = a.SetMute(false, std::ptr::null());
        }
    }
}

/// 切换静音，返回切换后的静音状态（拿不到设备时返回 None）。
#[cfg(windows)]
pub fn toggle_mute() -> Option<bool> {
    unsafe {
        let a = audio().ok()?;
        let muted = a.GetMute().ok()?.as_bool();
        a.SetMute(!muted, std::ptr::null()).ok()?;
        Some(!muted)
    }
}

static SCREEN_LOCK_CACHE: std::sync::Mutex<Option<(Instant, bool)>> = std::sync::Mutex::new(None);

/// 实时查询当前会话是否锁屏（绕过 2 秒缓存，并刷新缓存），用于远程唤醒/解锁判定。
pub fn screen_locked_uncached() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
    };
    let locked = unsafe {
        let mut buf = windows::core::PWSTR::null();
        let mut len = 0u32;
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buf,
            &mut len,
        )
        .is_ok()
            && !buf.is_null()
        {
            let info = &*(buf.0 as *const WTSINFOEXW);
            let locked = info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
            WTSFreeMemory(buf.0 as *mut core::ffi::c_void);
            locked
        } else {
            false
        }
    };
    let mut cache = SCREEN_LOCK_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    *cache = Some((Instant::now(), locked));
    locked
}

/// 当前会话是否锁屏。查询走 WTS（一次本机 RPC），按 2 秒缓存，避免每帧都查。
pub fn screen_locked() -> bool {
    {
        let cache = SCREEN_LOCK_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, locked)) = *cache {
            if at.elapsed() < Duration::from_secs(2) {
                return locked;
            }
        }
    }
    screen_locked_uncached()
}

pub fn idle_seconds() -> f64 {
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        if GetLastInputInfo(&mut info).as_bool() {
            windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(info.dwTime)
                as f64
                / 1000.0
        } else {
            0.0
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowRole {
    NormalApp,
    SelfWindow,
    SystemTransient,
    DesktopShell,
}

/// 移植自 `Heiamer/DotIsle` `fullscreen_guard.h`：按确切进程名与专用壳层类名区分窗口角色，
/// 避免把系统音量 OSD / 开始菜单 / 输入法浮层 / 自身窗口当成普通窗口退出全屏隐藏。
pub(crate) fn classify_window_role(
    class_name: &str,
    exe_name: &str,
    is_self: bool,
    is_shell_window: bool,
) -> WindowRole {
    if is_self {
        return WindowRole::SelfWindow;
    }
    if is_shell_window || class_name == "Progman" || class_name == "WorkerW" {
        return WindowRole::DesktopShell;
    }
    if !exe_name.is_empty() {
        let low = exe_name.to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "startmenuexperiencehost.exe"
                | "shellexperiencehost.exe"
                | "searchhost.exe"
                | "searchapp.exe"
                | "searchui.exe"
                | "textinputhost.exe"
                | "lockapp.exe"
        ) {
            return WindowRole::SystemTransient;
        }
    }
    if matches!(
        class_name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "XamlExplorerHostIslandWindow"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "Shell_InputSwitchTopLevelWindow"
            | "Shell_Dim"
            | "PopupHost"
            | "#32768"
            | "tooltips_class32"
            | "NativeHWNDHost"
    ) {
        return WindowRole::SystemTransient;
    }
    WindowRole::NormalApp
}

static SHELL_FULLSCREEN_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static FS_EVENT_DIRTY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static SHELL_FULLSCREEN_MONITOR: std::sync::Mutex<Option<crate::display_layout::Bounds>> =
    std::sync::Mutex::new(None);
static FS_WAKE_CB: std::sync::Mutex<Option<Arc<dyn Fn() + Send + Sync>>> =
    std::sync::Mutex::new(None);
static FS_HOOK_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(not(test))]
static LAST_FS_LOG_SIG: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static LAST_LOC_EVENT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(test))]
fn log_fullscreen_transition(tag: &str, detail: &str) {
    let sig = format!("{tag}|{detail}");
    if let Ok(mut g) = LAST_FS_LOG_SIG.lock() {
        if *g == sig {
            return;
        }
        *g = sig;
    }
    let line = format!(
        "{} [{tag}] {detail}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f")
    );
    crate::resources::append_log(
        &crate::model::config_dir().join("diagnostics"),
        "fullscreen.log",
        &line,
    );
}

#[cfg(test)]
fn log_fullscreen_transition(_tag: &str, _detail: &str) {}

fn mark_fullscreen_dirty() {
    FS_EVENT_DIRTY.store(true, std::sync::atomic::Ordering::Release);
    if let Ok(g) = FS_WAKE_CB.lock() {
        if let Some(cb) = g.as_ref() {
            cb();
        }
    }
}

/// 启动 `SHAppBarMessage(ABN_FULLSCREENAPP)` + `SetWinEventHook` 实时全屏事件线程（零额外轮询开销）。
pub fn start_fullscreen_event_hook(wake: impl Fn() + Send + Sync + 'static) {
    if let Ok(mut g) = FS_WAKE_CB.lock() {
        *g = Some(Arc::new(wake));
    }
    if FS_HOOK_STARTED
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        )
        .is_err()
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-fs-hook".into())
        .spawn(|| unsafe {
            run_fullscreen_hook_pump();
        });
}

const WM_AURALSLE_APPBAR: u32 = WM_APP + 0x42;

unsafe extern "system" fn fs_appbar_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Shell::ABN_FULLSCREENAPP;
    if msg == WM_AURALSLE_APPBAR && wparam.0 as u32 == ABN_FULLSCREENAPP {
        let active = lparam.0 != 0;
        SHELL_FULLSCREEN_ACTIVE.store(active, std::sync::atomic::Ordering::Release);
        if active {
            let fg = GetForegroundWindow();
            if !fg.0.is_null() {
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    let b = crate::display_layout::Bounds {
                        left: mi.rcMonitor.left,
                        top: mi.rcMonitor.top,
                        right: mi.rcMonitor.right,
                        bottom: mi.rcMonitor.bottom,
                    };
                    if let Ok(mut g) = SHELL_FULLSCREEN_MONITOR.lock() {
                        *g = Some(b);
                    }
                    log_fullscreen_transition("SHELL_ABN", &format!("enter mon=({},{},{},{})", b.left, b.top, b.right, b.bottom));
                }
            }
        } else {
            if let Ok(mut g) = SHELL_FULLSCREEN_MONITOR.lock() {
                *g = None;
            }
            log_fullscreen_transition("SHELL_ABN", "exit");
        }
        mark_fullscreen_dirty();
        return windows::Win32::Foundation::LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn fs_win_event_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.0.is_null() {
            return;
        }
        let fg = GetForegroundWindow();
        if hwnd != fg && GetAncestor(fg, GA_ROOT) != hwnd {
            return;
        }
        let now_ms = windows::Win32::System::SystemInformation::GetTickCount64();
        let prev = LAST_LOC_EVENT_MS.load(std::sync::atomic::Ordering::Acquire);
        if now_ms.saturating_sub(prev) < 40 {
            return;
        }
        LAST_LOC_EVENT_MS.store(now_ms, std::sync::atomic::Ordering::Release);
    }
    mark_fullscreen_dirty();
}

unsafe fn run_fullscreen_hook_pump() {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_NEW, ABM_REMOVE, APPBARDATA};

    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let cls_name = windows::core::w!("AuralsleFsAppBarHost");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(fs_appbar_wndproc),
        hInstance: hinst.into(),
        lpszClassName: cls_name,
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        cls_name,
        windows::core::w!(""),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        hinst,
        None,
    )
    .unwrap_or_default();
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_AURALSLE_APPBAR,
        ..Default::default()
    };
    let appbar_registered = !hwnd.0.is_null() && SHAppBarMessage(ABM_NEW, &mut abd) != 0;

    let h_fg = SetWinEventHook(
        EVENT_SYSTEM_FOREGROUND,
        EVENT_SYSTEM_FOREGROUND,
        None,
        Some(fs_win_event_proc),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );
    let h_min = SetWinEventHook(
        EVENT_SYSTEM_MINIMIZESTART,
        EVENT_SYSTEM_MINIMIZEEND,
        None,
        Some(fs_win_event_proc),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );
    let h_mv = SetWinEventHook(
        EVENT_SYSTEM_MOVESIZEEND,
        EVENT_SYSTEM_MOVESIZEEND,
        None,
        Some(fs_win_event_proc),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );
    let h_loc = SetWinEventHook(
        EVENT_OBJECT_LOCATIONCHANGE,
        EVENT_OBJECT_LOCATIONCHANGE,
        None,
        Some(fs_win_event_proc),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    for h in [h_fg, h_min, h_mv, h_loc] {
        if !h.is_invalid() {
            let _ = UnhookWinEvent(h);
        }
    }
    if appbar_registered {
        let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
    if !hwnd.0.is_null() {
        let _ = DestroyWindow(hwnd);
    }
}

/// 前台窗口在全屏判定里需要的信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Foreground {
    hwnd: isize,
    pid: u32,
    root_owner: isize,
    app_window: bool,
    role: WindowRole,
}

fn keeps_fullscreen(last: Foreground, still_covers: bool, now: Option<Foreground>) -> bool {
    if !still_covers {
        return false;
    }
    match now {
        None => true,
        Some(now) => {
            now.hwnd == last.hwnd
                || now.root_owner == last.hwnd
                || matches!(now.role, WindowRole::SelfWindow | WindowRole::SystemTransient)
                || (now.pid == last.pid && !now.app_window)
        }
    }
}

unsafe fn foreground_info(hwnd: HWND) -> Foreground {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let root = GetAncestor(hwnd, GA_ROOTOWNER);
    let root_owner = if root.0.is_null() { hwnd.0 as isize } else { root.0 as isize };
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let owned = !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null();
    let app_window = ex & WS_EX_APPWINDOW.0 as isize != 0 || (!owned && ex & WS_EX_TOOLWINDOW.0 as isize == 0);
    let mut cls = [0u16; 128];
    let cls_len = GetClassNameW(hwnd, &mut cls).max(0) as usize;
    let cls_str = String::from_utf16_lossy(&cls[..cls_len]);
    let path = process_image_path(pid);
    let exe_str = path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let role = classify_window_role(
        &cls_str,
        exe_str,
        pid != 0 && pid == GetCurrentProcessId(),
        is_shell_surface(hwnd),
    );
    Foreground { hwnd: hwnd.0 as isize, pid, root_owner, app_window, role }
}

unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
        hwnd,
        windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,
        (&mut cloaked as *mut u32).cast(),
        std::mem::size_of::<u32>() as u32,
    );
    cloaked != 0
}

const FULLSCREEN_TOLERANCE_PX: i32 = 8;

fn rect_covers_monitor(
    l: i32,
    t: i32,
    r: i32,
    b: i32,
    ml: i32,
    mt: i32,
    mr: i32,
    mb: i32,
    tol: i32,
) -> bool {
    l <= ml + tol && t <= mt + tol && r >= mr - tol && b >= mb - tol
}

unsafe fn is_transparent_overlay(hwnd: HWND) -> bool {
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if (ex & WS_EX_TRANSPARENT.0) != 0 {
        return true;
    }
    if (ex & WS_EX_LAYERED.0) != 0 {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA,
        };
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && (flags.0 & LWA_ALPHA.0) != 0
            && alpha < 25
        {
            return true;
        }
    }
    false
}

unsafe fn visible_window_geometry(hwnd: HWND) -> Option<(RECT, MONITORINFO)> {
    if !IsWindow(hwnd).as_bool()
        || !IsWindowVisible(hwnd).as_bool()
        || IsIconic(hwnd).as_bool()
        || is_cloaked(hwnd)
        || (!cfg!(test) && is_transparent_overlay(hwnd))
    {
        return None;
    }
    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
        return None;
    }
    Some((r, info))
}

fn monitor_bounds(info: &MONITORINFO) -> crate::display_layout::Bounds {
    let r = info.rcMonitor;
    crate::display_layout::Bounds { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

unsafe fn covering_monitor(hwnd: HWND) -> Option<crate::display_layout::Bounds> {
    let (r, info) = visible_window_geometry(hwnd)?;
    covers_screen(hwnd, r, &info).then(|| monitor_bounds(&info))
}

unsafe fn covers_screen(hwnd: HWND, r: RECT, info: &MONITORINFO) -> bool {
    if is_transparent_overlay(hwnd) {
        return false;
    }
    let mut covers = rect_covers_monitor(
        r.left,
        r.top,
        r.right,
        r.bottom,
        info.rcMonitor.left,
        info.rcMonitor.top,
        info.rcMonitor.right,
        info.rcMonitor.bottom,
        FULLSCREEN_TOLERANCE_PX,
    );
    if !covers {
        let mut ext_r = RECT::default();
        if windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut ext_r as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
        {
            covers = rect_covers_monitor(
                ext_r.left,
                ext_r.top,
                ext_r.right,
                ext_r.bottom,
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right,
                info.rcMonitor.bottom,
                FULLSCREEN_TOLERANCE_PX,
            );
        }
    }
    // 任务栏自动隐藏或标准带标题栏最大化窗口的外框可能覆盖整屏，但标题栏占掉了客户区顶部。
    // 以带完整框架且客户区未盖满整屏为准，兼容保留 WS_MAXIMIZE 标志的无边框全屏游戏/播放器。
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let has_frame = (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) == (WS_CAPTION.0 | WS_THICKFRAME.0);
    let taskbar_visible = info.rcWork.left != info.rcMonitor.left
        || info.rcWork.top != info.rcMonitor.top
        || info.rcWork.right != info.rcMonitor.right
        || info.rcWork.bottom != info.rcMonitor.bottom;
    if covers && taskbar_visible && IsZoomed(hwnd).as_bool() && has_frame && !client_covers(hwnd, &info.rcMonitor) {
        #[cfg(not(test))]
        log_maximized_exclusion(hwnd, r, info.rcMonitor);
        return false;
    }
    covers
}

/// 客户区（不含标题栏和边框）是否盖满整块屏幕。
unsafe fn client_covers(hwnd: HWND, monitor: &RECT) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    let mut c = RECT::default();
    if GetClientRect(hwnd, &mut c).is_err() {
        return false;
    }
    let (mut tl, mut br) = (POINT { x: c.left, y: c.top }, POINT { x: c.right, y: c.bottom });
    if !ClientToScreen(hwnd, &mut tl).as_bool() || !ClientToScreen(hwnd, &mut br).as_bool() {
        return false;
    }
    rect_covers_monitor(
        tl.x,
        tl.y,
        br.x,
        br.y,
        monitor.left,
        monitor.top,
        monitor.right,
        monitor.bottom,
        FULLSCREEN_TOLERANCE_PX,
    )
}

/// 诊断：盖满屏幕却按普通最大化处理（不隐藏 AuraIsle）的窗口，每个窗口只记一次，便于核对用户反馈。
#[cfg(not(test))]
unsafe fn log_maximized_exclusion(hwnd: HWND, window: RECT, monitor: RECT) {
    use std::sync::Mutex;
    static LOGGED: Mutex<isize> = Mutex::new(0);
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if *logged == hwnd.0 as isize {
        return;
    }
    *logged = hwnd.0 as isize;
    let mut cls = [0u16; 128];
    let n = GetClassNameW(hwnd, &mut cls);
    let mut c = RECT::default();
    let _ = GetClientRect(hwnd, &mut c);
    let line = format!(
        "{} 普通最大化不隐藏：类名={} 样式=0x{:08x} 扩展=0x{:08x} 窗口={:?} 客户区={}×{} 屏幕={:?}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        String::from_utf16_lossy(&cls[..n.max(0) as usize]),
        GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
        (window.left, window.top, window.right, window.bottom),
        c.right - c.left,
        c.bottom - c.top,
        (monitor.left, monitor.top, monitor.right, monitor.bottom)
    );
    crate::resources::append_log(&crate::model::config_dir().join("diagnostics"), "fullscreen.log", &line);
}

unsafe fn is_shell_surface(hwnd:HWND)->bool {
    if hwnd==GetShellWindow(){return true;}
    let mut class=[0u16;64];
    let len=GetClassNameW(hwnd,&mut class).max(0) as usize;
    [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "Windows.UI.Core.CoreWindow",
        "TaskListThumbnailWnd",
        "NotifyIconOverflowWindow",
    ]
    .iter()
    .any(|name|class[..len].iter().copied().eq(name.encode_utf16()))
}

// 无边框游戏通常和全屏视频一样铺满显示器，只在窗口或进程有游戏特征时认作游戏。
fn game_window_hint(class: &str, exe: &str) -> Option<bool> {
    let exe = exe.to_ascii_lowercase();
    if is_browser_process(&exe) || matches!(exe.as_str(), "vlc.exe" | "mpv.exe" | "potplayermini64.exe"
        | "powerpnt.exe" | "unrealeditor.exe" | "ue4editor.exe" | "unity.exe") {
        return Some(false);
    }
    let game = matches!(class, "UnrealWindow" | "UnityWndClass" | "Valve001" | "SDL_app" | "CryENGINE" | "Frostbite")
        || exe.ends_with("-win64-shipping.exe") || exe.ends_with("-win32-shipping.exe")
        || matches!(
            exe.as_str(),
            "deltaforceclient.exe"
                | "deltaforce.exe"
                | "cs2.exe"
                | "dota2.exe"
                | "genshinimpact.exe"
                | "yuanshen.exe"
                | "starrail.exe"
                | "zenlesszonezero.exe"
                | "valorant-win64-shipping.exe"
                | "league of legends.exe"
                | "overwatch.exe"
                | "r5apex.exe"
                | "tslgame.exe"
                | "narakabladepoint.exe"
                | "eldenring.exe"
                | "cyberpunk2077.exe"
                | "b1-win64-shipping.exe"
                | "minecraft.windows.exe"
        );
    game.then_some(true)
}

/// 识别当前前台或全屏运行的游戏进程（返回 PID、进程名与所在显示器边界），用于游戏模式帧率浮窗。
pub fn active_game_info(active_fs: Option<crate::display_layout::Fullscreen>) -> Option<(u32, String, crate::display_layout::Bounds)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(fg, &mut class_buf).max(0) as usize;
        let class = String::from_utf16_lossy(&class_buf[..class_len]);
        let exe = process_image_path(pid)
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let is_game = active_fs.is_some_and(|fs| fs.game)
            || game_window_hint(&class, &exe) == Some(true);
        if !is_game {
            return None;
        }
        let bounds = active_fs
            .map(|fs| fs.monitor)
            .or_else(|| {
                let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                GetMonitorInfoW(hmon, &mut mi)
                    .as_bool()
                    .then_some(monitor_bounds(&mi))
            })?;
        Some((pid, exe, bounds))
    }
}

struct FullscreenWindow {
    foreground: Foreground,
    game_hint: Option<bool>,
    exclusive: Option<(Instant, bool)>,
}

impl FullscreenWindow {
    unsafe fn new(hwnd: HWND, foreground: Foreground) -> Self {
        let mut class = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut class).max(0) as usize;
        let path = process_image_path(foreground.pid);
        let exe = path.as_deref().and_then(|p| std::path::Path::new(p).file_name())
            .and_then(|name| name.to_str()).unwrap_or_default();
        Self { foreground, game_hint: game_window_hint(&String::from_utf16_lossy(&class[..len]), exe), exclusive: None }
    }

    fn is_game(&mut self) -> bool {
        use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
        if let Some(game) = self.game_hint { return game; }
        if let Some((at, game)) = self.exclusive {
            if at.elapsed() < Duration::from_millis(500) { return game; }
        }
        let game = unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN);
        self.exclusive = Some((Instant::now(), game));
        game
    }

    fn last_game_state(&self) -> bool {
        self.game_hint.or(self.exclusive.map(|(_, game)| game)).unwrap_or(false)
    }
}

// 后台负责在窗口原地切换全屏时唤醒界面，前台切换事件可立即刷新同一份采样。
pub fn fullscreen(foreground_changed: bool) -> Option<crate::display_layout::Fullscreen> {
    use std::sync::Mutex;
    struct Tracker {
        last: Option<FullscreenWindow>,
        sample: Option<(Instant, Option<crate::display_layout::Fullscreen>)>,
    }
    static TRACKER: Mutex<Tracker> = Mutex::new(Tracker { last: None, sample: None });
    let mut tracker = TRACKER.lock().unwrap_or_else(|e| e.into_inner());
    let dirty = FS_EVENT_DIRTY.swap(false, std::sync::atomic::Ordering::AcqRel);
    if !foreground_changed && !dirty {
        if let Some((at, activity)) = tracker.sample {
            if at.elapsed() < Duration::from_millis(50) { return activity; }
        }
    }
    let activity = unsafe { fullscreen_for_window(GetForegroundWindow(), &mut tracker.last) };
    tracker.sample = Some((Instant::now(), activity));
    activity
}

unsafe fn fullscreen_for_window(hwnd: HWND, last: &mut Option<FullscreenWindow>) -> Option<crate::display_layout::Fullscreen> {
    use crate::display_layout::Fullscreen;
    let now = (!hwnd.0.is_null()).then(|| foreground_info(hwnd));
    // 焦点短暂落在自身窗口 / 开始菜单 / 音量 OSD / 任务栏上时，若记忆的全屏触发窗仍在全屏则维持隐藏不闪烁。
    if let Some(previous) = last.as_ref() {
        let owner = previous.foreground;
        if now != Some(owner) {
            let monitor = covering_monitor(HWND(owner.hwnd as *mut _));
            let same_mon_normal = now.is_some_and(|n| {
                n.role == WindowRole::NormalApp
                    && !matches!(n.hwnd, h if h == owner.hwnd)
                    && {
                        let mut mi = MONITORINFO {
                            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        let n_root = GetAncestor(HWND(n.hwnd as *mut _), GA_ROOT);
                        let chk = if !n_root.0.is_null() { n_root } else { HWND(n.hwnd as *mut _) };
                        GetMonitorInfoW(MonitorFromWindow(chk, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
                            && monitor.is_some_and(|m| {
                                m.left == mi.rcMonitor.left
                                    && m.top == mi.rcMonitor.top
                                    && m.right == mi.rcMonitor.right
                                    && m.bottom == mi.rcMonitor.bottom
                            })
                    }
            });
            let other_monitor_focus = now.is_some_and(|n| n.role == WindowRole::NormalApp) && !same_mon_normal;
            if monitor.is_some() && (other_monitor_focus || keeps_fullscreen(owner, true, now)) {
                return monitor.map(|monitor| Fullscreen { monitor, game: previous.last_game_state() });
            }
        }
    }
    if now.is_some_and(|info| info.pid == GetCurrentProcessId() || is_shell_surface(hwnd)) {
        if let Some(prev) = last.as_ref() {
            let still = covering_monitor(HWND(prev.foreground.hwnd as *mut _));
            if let Some(mon) = still {
                log_fullscreen_transition("HOLD_TRANSIENT", &format!("hwnd=0x{:x}", prev.foreground.hwnd));
                return Some(Fullscreen { monitor: mon, game: prev.last_game_state() });
            }
        }
        *last = None;
        return None;
    }
    if let Some(info) = now {
        let root = GetAncestor(hwnd, GA_ROOT);
        let check_hwnd = if !root.0.is_null() { root } else { hwnd };
        if let Some(monitor) = covering_monitor(check_hwnd) {
            let entered = last.as_ref().is_none_or(|w| w.foreground != info);
            if entered {
                *last = None;
                log_fullscreen_transition(
                    "ENTER",
                    &format!("hwnd=0x{:x} pid={} mon=({},{},{},{})", check_hwnd.0 as isize, info.pid, monitor.left, monitor.top, monitor.right, monitor.bottom),
                );
            }
            let window = last.get_or_insert_with(|| FullscreenWindow::new(check_hwnd, info));
            return Some(Fullscreen { monitor, game: window.is_game() });
        }
        // 结合 Windows Shell ABN_FULLSCREENAPP 信号兜底（覆盖自定义 D3D/Vulkan/WPS 全屏）
        if SHELL_FULLSCREEN_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
            && info.role == WindowRole::NormalApp
            && IsWindow(check_hwnd).as_bool()
            && IsWindowVisible(check_hwnd).as_bool()
            && !IsIconic(check_hwnd).as_bool()
            && !is_cloaked(check_hwnd)
        {
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(MonitorFromWindow(check_hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                let m = mi.rcMonitor;
                let mut wr = RECT::default();
                if GetWindowRect(check_hwnd, &mut wr).is_ok() {
                    let mw = (m.right - m.left).max(1) as f32;
                    let mh = (m.bottom - m.top).max(1) as f32;
                    let ww = (wr.right - wr.left).max(0) as f32;
                    let wh = (wr.bottom - wr.top).max(0) as f32;
                    if ww >= mw * 0.90 && wh >= mh * 0.90 {
                        let monitor = crate::display_layout::Bounds {
                            left: m.left,
                            top: m.top,
                            right: m.right,
                            bottom: m.bottom,
                        };
                        let window = last.get_or_insert_with(|| FullscreenWindow::new(check_hwnd, info));
                        return Some(Fullscreen { monitor, game: window.is_game() });
                    }
                }
            }
        }
        // 兜底：部分独占 D3D 游戏、PPT/WPS 放映与全屏媒体在系统态已上报全屏/忙碌，但窗口坐标偏离常规判定
        if IsWindow(check_hwnd).as_bool() && IsWindowVisible(check_hwnd).as_bool() && !IsIconic(check_hwnd).as_bool() && !is_cloaked(check_hwnd) {
            use windows::Win32::UI::Shell::{
                SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
            };
            if let Ok(state) = SHQueryUserNotificationState() {
                if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE || state == QUNS_BUSY {
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(MonitorFromWindow(check_hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                        let m = mi.rcMonitor;
                        let matched = if state == QUNS_BUSY {
                            let mut wr = RECT::default();
                            if GetWindowRect(check_hwnd, &mut wr).is_ok() {
                                let mw = (m.right - m.left).max(1) as f32;
                                let mh = (m.bottom - m.top).max(1) as f32;
                                let ww = (wr.right - wr.left).max(0) as f32;
                                let wh = (wr.bottom - wr.top).max(0) as f32;
                                ww >= mw * 0.92 && wh >= mh * 0.92
                            } else {
                                false
                            }
                        } else {
                            true
                        };
                        if matched {
                            let monitor = crate::display_layout::Bounds {
                                left: m.left,
                                top: m.top,
                                right: m.right,
                                bottom: m.bottom,
                            };
                            return Some(Fullscreen {
                                monitor,
                                game: state == QUNS_RUNNING_D3D_FULL_SCREEN,
                            });
                        }
                    }
                }
            }
        }
    }
    if last.take().is_some() {
        log_fullscreen_transition("EXIT", "no_fullscreen_target");
    }
    None
}

/// 按 Z 序自顶向下枚举所有可见顶层窗口，收集被顶层真实全屏窗口遮挡的屏幕区域：
/// - 在同一块屏幕上，若全屏窗口位于普通非置顶应用窗口之后（用户已 Alt+Tab 切到桌面/普通应用），不隐藏该屏；
/// - 若用户焦点切到弹窗、任务栏或其他显示器，本屏全屏窗口仍处于顶层 Z 序，则保持隐藏不闪烁；
/// - 通过 `DWMWA_CLOAKED` 排除虚拟桌面/UWP 挂起窗，并通过 `covers_screen` 保留普通最大化窗口豁免。
pub fn fullscreen_monitors() -> Vec<crate::display_layout::Bounds> {
    window_coverage().0
}

// 识别带自绘边框的最大化窗口。四边都须贴近工作区，允许外框超出少量阴影，
// 对留在工作区内的空隙采用更严格的限制，避免将贴靠和普通大窗口误判为最大化。
fn primary_maximized(info: &MONITORINFO, rect: RECT, zoomed: bool) -> bool {
    if info.dwFlags & MONITORINFOF_PRIMARY == 0 { return false; }
    if zoomed { return true; }
    let work = info.rcWork;
    let inset = |outer: i32, inner: i32| (-24..=4).contains(&outer.saturating_sub(inner));
    inset(rect.left, work.left) && inset(rect.top, work.top)
        && inset(work.right, rect.right) && inset(work.bottom, rect.bottom)
}

// 全屏隐藏沿用原有的前后遮挡规则。主屏简化独立检查所有未最小化的应用，
// 即使一个普通窗口挡在它上面，也要等最后一个最大化或全屏窗口退出后再恢复。
#[derive(Default)]
struct WindowSearch {
    monitors: Vec<crate::display_layout::Bounds>,
    seen_normal_on: Vec<crate::display_layout::Bounds>,
    primary_window: Option<isize>,
    foreground: HWND,
    own_pid: u32,
    settings: isize,
}

impl WindowSearch {
    unsafe fn inspect(&mut self, hwnd: HWND) {
        if is_shell_surface(hwnd) { return; }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let own = pid == self.own_pid;
        // 设置窗口参与简化；岛体自身、宠物、透明画布等不能触发自己。
        if own && hwnd.0 as isize != self.settings { return; }
        let Some((rect, mi)) = visible_window_geometry(hwnd) else { return; };
        let b = monitor_bounds(&mi);
        let check_hide = !own && !self.seen_normal_on.contains(&b) && !self.monitors.contains(&b);
        let check_primary = self.primary_window.is_none() && mi.dwFlags & MONITORINFOF_PRIMARY != 0;
        if !check_hide && !check_primary { return; }

        let fullscreen = covers_screen(hwnd, rect, &mi);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let large = rect.right - rect.left >= 200 && rect.bottom - rect.top >= 120;
        if check_primary && large {
            // 不用 GW_OWNER 排除旧式多文档软件的主窗。工具层和不可激活的浮层
            // 可能覆盖整屏，只承认前台窗口、独立应用窗或有最大化按钮的实体窗口。
            let app = own || hwnd == self.foreground || ex & WS_EX_APPWINDOW.0 != 0
                || (ex & WS_EX_TOOLWINDOW.0 == 0 && (ex & WS_EX_NOACTIVATE.0 == 0
                    || GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_MAXIMIZEBOX.0 != 0));
            if app && (fullscreen || primary_maximized(&mi, rect, IsZoomed(hwnd).as_bool())) {
                self.primary_window = Some(hwnd.0 as isize);
            }
        }
        if check_hide {
            if (ex & WS_EX_TOOLWINDOW.0) != 0 && (ex & WS_EX_APPWINDOW.0) == 0 {
                return;
            }
            if fullscreen {
                self.monitors.push(b);
            } else if ex & WS_EX_TOPMOST.0 == 0 && ex & WS_EX_NOACTIVATE.0 == 0 && foreground_info(hwnd).app_window {
                let mut er = RECT::default();
                let got = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&mut er as *mut RECT).cast(),
                    std::mem::size_of::<RECT>() as u32,
                )
                .is_ok();
                let nr = if got { er } else { rect };
                if (nr.right - nr.left) >= 200 && (nr.bottom - nr.top) >= 120 {
                    self.seen_normal_on.push(b);
                }
            }
        }
    }
}

fn window_coverage() -> (Vec<crate::display_layout::Bounds>, Option<isize>) {
    use windows::Win32::Foundation::{BOOL, LPARAM};
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> BOOL {
        let search = &mut *(param.0 as *mut WindowSearch);
        search.inspect(hwnd);
        BOOL(1)
    }
    let mut search = WindowSearch {
        foreground: unsafe { GetForegroundWindow() },
        own_pid: unsafe { GetCurrentProcessId() },
        settings: crate::extras::active_settings_hwnd(),
        ..Default::default()
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut WindowSearch) as isize));
    }
    (search.monitors, search.primary_window)
}

#[cfg(test)]
mod fullscreen_follow_tests {
    use super::*;

    const MAX: Foreground = Foreground { hwnd: 100, pid: 7, root_owner: 100, app_window: true, role: WindowRole::NormalApp };

    #[test]
    fn primary_maximized_finds_owned_main_behind_normal_and_only_own_settings() {
        use windows::Win32::Foundation::COLORREF;
        unsafe {
            let create = |owner: HWND, style| {
                let h = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                    windows::core::w!("STATIC"), windows::core::w!(""),
                    style, 0, 0, 360, 240, owner, None, None, None,
                ).unwrap();
                SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
                h
            };
            let owner = create(HWND::default(), WS_POPUP);
            let normal = create(HWND::default(), WS_OVERLAPPEDWINDOW);
            let main = create(owner, WS_OVERLAPPEDWINDOW | WS_MAXIMIZE);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool());
            let work = mi.rcWork;
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED;
            SetWindowPos(normal, HWND_BOTTOM, 25, 25, 360, 240, flags).unwrap();
            SetWindowPos(main, HWND_BOTTOM, work.left, work.top, work.right-work.left, work.bottom-work.top, flags).unwrap();
            assert!(IsZoomed(main).as_bool() && !foreground_info(main).app_window);
            let sample = |own_pid, settings| {
                let mut search = WindowSearch { own_pid, settings, foreground: normal, ..Default::default() };
                search.inspect(normal);
                search.inspect(main);
                assert!(search.monitors.is_empty(), "普通最大化不触发全屏隐藏");
                search.primary_window
            };
            let id = main.0 as isize;
            let own_pid = GetCurrentProcessId();
            let owned = sample(0, 0);
            let canvas = sample(own_pid, 0);
            let settings = sample(own_pid, id);
            let _ = ShowWindow(main, SW_SHOWMINNOACTIVE);
            let minimized = sample(0, 0);
            DestroyWindow(main).unwrap();
            DestroyWindow(normal).unwrap();
            DestroyWindow(owner).unwrap();
            assert_eq!(owned, Some(id), "被普通窗口挡住的多文档主窗口也能触发");
            assert_eq!(canvas, None, "不允许岛体画布触发自身");
            assert_eq!(settings, Some(id), "同进程的设置窗口也能触发");
            assert_eq!(minimized, None, "最小化后停止触发");
        }
    }

    #[test]
    fn primary_maximized_accepts_office_work_area_but_not_half_screen_or_secondary() {
        let mut info = MONITORINFO {
            rcMonitor: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            rcWork: RECT { left: 0, top: 0, right: 1920, bottom: 1032 },
            dwFlags: MONITORINFOF_PRIMARY,
            ..Default::default()
        };
        let frame = RECT { left: -8, top: -8, right: 1928, bottom: 1040 };
        assert!(primary_maximized(&info, frame, true));
        assert!(primary_maximized(&info, frame, false), "自绘阴影超出工作区也应简化");
        assert!(!primary_maximized(&info, RECT { left: 20, ..info.rcWork }, false));
        assert!(primary_maximized(&info, info.rcWork, false), "自绘窗口铺满工作区");
        assert!(!primary_maximized(&info, RECT { right: 960, ..info.rcWork }, false));
        assert!(!primary_maximized(&info, RECT { top: 120, ..info.rcWork }, false));
        info.dwFlags = 0;
        assert!(!primary_maximized(&info, frame, true));
        assert!(!primary_maximized(&info, info.rcWork, false));
    }

    #[test]
    fn fullscreen_game_hints_distinguish_borderless_games_from_video_and_editors() {
        assert_eq!(game_window_hint("UnrealWindow", ""), Some(true));
        assert_eq!(game_window_hint("UnityWndClass", "Example.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "DeltaForceClient-Win64-Shipping.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "GenshinImpact.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "StarRail.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "League of Legends.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "eldenring.exe"), Some(true));
        assert_eq!(game_window_hint("CustomWindow", "Minecraft.Windows.exe"), Some(true));
        assert_eq!(game_window_hint("UnrealWindow", "UnrealEditor.exe"), Some(false));
        assert_eq!(game_window_hint("Chrome_WidgetWin_1", "msedge.exe"), Some(false));
        assert_eq!(game_window_hint("QtWindow", "vlc.exe"), Some(false));
        assert_eq!(game_window_hint("CustomWindow", "Viewer.exe"), None);
    }

    #[test]
    fn fullscreen_rect_cover_tolerates_fractional_dpi_rounding() {
        assert!(rect_covers_monitor(0, 0, 1920, 1080, 0, 0, 1920, 1080, FULLSCREEN_TOLERANCE_PX));
        assert!(rect_covers_monitor(8, 6, 1912, 1074, 0, 0, 1920, 1080, FULLSCREEN_TOLERANCE_PX));
        assert!(!rect_covers_monitor(9, 0, 1920, 1080, 0, 0, 1920, 1080, FULLSCREEN_TOLERANCE_PX));
        assert!(!rect_covers_monitor(0, 0, 1920, 1071, 0, 0, 1920, 1080, FULLSCREEN_TOLERANCE_PX));
    }

    #[test]
    fn maximized_browser_and_borderless_fullscreen_at_the_same_bounds_are_distinct() {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool());
            let r = info.rcMonitor;
            let cover = || {
                SetWindowPos(
                    hwnd,
                    HWND_BOTTOM,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                )
                .unwrap()
            };
            cover();
            assert!(IsZoomed(hwnd).as_bool());
            let maximized = covering_monitor(hwnd);
            // Chromium 进入 F11 时移除标题栏和可调整大小的边框，仍可能保留最大化标志。
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME).0 as isize));
            cover();
            let fullscreen = covering_monitor(hwnd);
            DestroyWindow(hwnd).unwrap();
            assert!(fullscreen.is_some(), "无边框全屏仍应隐藏 AuraIsle");
            assert!(maximized.is_none(), "普通最大化即使盖满屏幕也应显示 AuraIsle");
        }
    }

    #[test]
    fn game_that_keeps_caption_style_but_draws_no_caption_still_hides_the_island() {
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // 不留非客户区：样式里有标题栏，但客户区就是整个窗口（自绘或无边框全屏的游戏）。
            if m == WM_NCCALCSIZE && w.0 != 0 {
                return LRESULT(0);
            }
            DefWindowProcW(h, m, w, l)
        }
        unsafe {
            let class = windows::core::w!("AuralsleCaptionlessGame");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class,
                windows::core::w!(""),
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool());
            let r = info.rcMonitor;
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            )
            .unwrap();
            let zoomed = IsZoomed(hwnd).as_bool();
            let captioned = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            let result = covering_monitor(hwnd);
            DestroyWindow(hwnd).unwrap();
            assert!(zoomed && captioned, "复现条件：最大化且保留标题栏样式");
            assert!(result.is_some(), "客户区盖满整屏的全屏游戏应隐藏 AuraIsle");
        }
    }

    #[test]
    fn plugin_panels_and_dialogs_of_the_fullscreen_app_keep_the_island_hidden() {
        let owned = Foreground { hwnd: 200, pid: 7, root_owner: 100, app_window: false, role: WindowRole::NormalApp };
        assert!(keeps_fullscreen(MAX, true, Some(owned)));
        let tool = Foreground { hwnd: 201, pid: 7, root_owner: 201, app_window: false, role: WindowRole::NormalApp };
        assert!(keeps_fullscreen(MAX, true, Some(tool)));
        let other_process = Foreground { hwnd: 202, pid: 9, root_owner: 100, app_window: false, role: WindowRole::NormalApp };
        assert!(keeps_fullscreen(MAX, true, Some(other_process)));
        let self_win = Foreground { hwnd: 203, pid: 1, root_owner: 203, app_window: true, role: WindowRole::SelfWindow };
        assert!(keeps_fullscreen(MAX, true, Some(self_win)));
        let sys_osd = Foreground { hwnd: 204, pid: 2, root_owner: 204, app_window: false, role: WindowRole::SystemTransient };
        assert!(keeps_fullscreen(MAX, true, Some(sys_osd)));
        assert!(keeps_fullscreen(MAX, true, None));
    }

    #[test]
    fn switching_to_another_app_or_leaving_fullscreen_shows_the_island() {
        let other_app = Foreground { hwnd: 300, pid: 9, root_owner: 300, app_window: true, role: WindowRole::NormalApp };
        assert!(!keeps_fullscreen(MAX, true, Some(other_app)), "切到别的程序时照常显示");
        let second_window = Foreground { hwnd: 301, pid: 7, root_owner: 301, app_window: true, role: WindowRole::NormalApp };
        assert!(!keeps_fullscreen(MAX, true, Some(second_window)));
        let owned = Foreground { hwnd: 200, pid: 7, root_owner: 100, app_window: false, role: WindowRole::NormalApp };
        assert!(!keeps_fullscreen(MAX, false, Some(owned)));
        assert!(!keeps_fullscreen(MAX, false, None));
    }

    #[test]
    fn dotisle_window_role_classifier_separates_transient_shell_and_normal_apps() {
        assert_eq!(classify_window_role("Any", "AuraIsle.exe", true, false), WindowRole::SelfWindow);
        assert_eq!(classify_window_role("Progman", "explorer.exe", false, false), WindowRole::DesktopShell);
        assert_eq!(classify_window_role("Windows.UI.Core.CoreWindow", "StartMenuExperienceHost.exe", false, false), WindowRole::SystemTransient);
        assert_eq!(classify_window_role("Shell_TrayWnd", "explorer.exe", false, false), WindowRole::SystemTransient);
        assert_eq!(classify_window_role("NativeHWNDHost", "explorer.exe", false, false), WindowRole::SystemTransient);
        assert_eq!(classify_window_role("Chrome_WidgetWin_1", "msedge.exe", false, false), WindowRole::NormalApp);
    }
}
pub(crate) fn is_browser_process(name:&str)->bool {
    ["chrome.exe","msedge.exe","firefox.exe","brave.exe","vivaldi.exe","opera.exe",
        "arc.exe","zen.exe","chromium.exe","librewolf.exe","floorp.exe","waterfox.exe",
        "duckduckgo.exe","360se.exe","360chrome.exe","qqbrowser.exe","sogouexplorer.exe","quark.exe"]
        .iter().any(|browser|name.eq_ignore_ascii_case(browser))
}

fn browser_overlaps_island(browser:RECT,island:RECT,dock:crate::model::Dock)->bool {
    if dock.is_side() {return window_covers_side(browser,island,dock);}
    // 窗口是 CANVAS_W 宽的透明画布，岛体中心固定在画布左侧 WIN_W/2 处（与水平位置、大小无关）。
    let scale=(island.right-island.left) as f32/crate::app::CANVAS_W;
    let center=island.left as f32+(crate::app::LEFT_PAD+crate::app::WIN_W/2.0)*scale;
    let half=crate::app::PW*scale/2.0;
    (browser.left as f32)<center+half && (browser.right as f32)>center-half
        && if dock==crate::model::Dock::Bottom {
            browser.top<island.bottom && (browser.bottom as f32)>island.bottom as f32-crate::app::BAR_H*scale
        }else{(browser.top as f32)<island.top as f32+crate::app::BAR_H*scale && browser.bottom>island.top}
}

/// 左右停靠：画布是 SIDE_W × SIDE_H，岛体贴在画布的左 / 右边、竖直居中。
/// 前台窗口盖住岛所在的那一段屏幕边缘（例如最大化、全屏或贴边摆放）即视为遮挡。
fn window_covers_side(window:RECT,island:RECT,dock:crate::model::Dock)->bool {
    let scale=(island.right-island.left) as f32/crate::side_dock::SIDE_W;
    let cy=island.top as f32+crate::side_dock::SIDE_H*scale/2.0;
    let half=crate::app::PH*scale/2.0;
    let strip=crate::side_dock::SIDE_BAR_W*scale;
    let vertical=(window.top as f32)<cy+half && (window.bottom as f32)>cy-half;
    let horizontal=if dock==crate::model::Dock::Left {(window.left as f32)<island.left as f32+strip && window.right>island.left}
        else {(window.right as f32)>island.right as f32-strip && window.left<island.right};
    vertical && horizontal
}

pub fn browser_at_top(bounds:RECT,settings:&crate::model::Settings)->Option<bool> {
    unsafe {
        let foreground=GetForegroundWindow();
        if foreground.0.is_null(){return Some(false);}
        let mut pid=0;
        GetWindowThreadProcessId(foreground,Some(&mut pid));
        // 设置、托盘和岛内输入沿用此前的避让状态，避免自身窗口引起反复切换。
        if pid==GetCurrentProcessId(){return None;}
        if pid==0{return Some(false);}
        thread_local! { static LAST_MAIN: std::cell::Cell<Option<(HWND,u32)>> = const { std::cell::Cell::new(None) }; }
        LAST_MAIN.with(|last| avoidance_for_window(foreground,bounds,pid,settings,last,||process_image_path(pid)))
    }
}

unsafe fn visible_avoidance_rect(hwnd:HWND)->Option<RECT> {
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool(){return None;}
    let mut cloaked=0u32;
    let _=windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(hwnd,windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,(&mut cloaked as *mut u32).cast(),4);
    if cloaked!=0{return None;}
    let mut rect=RECT::default();
    GetWindowRect(hwnd,&mut rect).ok()?;
    Some(rect)
}

unsafe fn process_image_path(pid:u32)->Option<String> {
    let process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,false,pid).ok()?;
    let mut path=vec![0u16;32768];let mut length=path.len() as u32;
    let result=QueryFullProcessImageNameW(process,PROCESS_NAME_WIN32,PWSTR(path.as_mut_ptr()),&mut length);
    let _=CloseHandle(process);
    result.ok()?;
    Some(String::from_utf16_lossy(&path[..length as usize]))
}

// 无所有者的工具窗可能在 AuraIsle 启动时就已打开。只有同进程的主窗口唯一时才补认宿主。
unsafe fn unique_main_window(pid:u32)->Option<HWND> {
    use windows::Win32::Foundation::{BOOL,LPARAM};
    struct Search { pid:u32, main:Option<HWND> }
    unsafe extern "system" fn visit(hwnd:HWND,param:LPARAM)->BOOL {
        let search=&mut *(param.0 as *mut Search);
        let mut pid=0;GetWindowThreadProcessId(hwnd,Some(&mut pid));
        if pid==search.pid && !is_shell_surface(hwnd) && foreground_info(hwnd).app_window && visible_avoidance_rect(hwnd).is_some() {
            if search.main.is_some(){search.main=None;return BOOL(0);}
            search.main=Some(hwnd);
        }
        BOOL(1)
    }
    let mut search=Search{pid,main:None};
    EnumWindows(Some(visit),LPARAM((&mut search as *mut Search) as isize)).ok()?;
    search.main
}

unsafe fn process_covers_island(pid:u32,island:RECT,dock:crate::model::Dock)->bool {
    use windows::Win32::Foundation::{BOOL,LPARAM};
    struct Search { pid:u32, island:RECT, dock:crate::model::Dock, covered:bool }
    unsafe extern "system" fn visit(hwnd:HWND,param:LPARAM)->BOOL {
        let search=&mut *(param.0 as *mut Search);
        let mut pid=0;GetWindowThreadProcessId(hwnd,Some(&mut pid));
        if pid==search.pid && visible_avoidance_rect(hwnd).is_some_and(|rect|browser_overlaps_island(rect,search.island,search.dock)) {
            search.covered=true;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut search=Search{pid,island,dock,covered:false};
    let _=EnumWindows(Some(visit),LPARAM((&mut search as *mut Search) as isize));
    search.covered
}

unsafe fn avoidance_for_window(foreground:HWND,island:RECT,pid:u32,settings:&crate::model::Settings,last:&std::cell::Cell<Option<(HWND,u32)>>,image_path:impl FnOnce()->Option<String>)->Option<bool> {
    if !settings.browser_minimal{return Some(false);}
    // 桌面和文件夹窗口可以同属 explorer.exe，切到桌面时结束避让。
    if is_shell_surface(foreground){last.set(None);return Some(false);}
    if IsIconic(GetAncestor(foreground,GA_ROOTOWNER)).as_bool(){return Some(false);}
    let rect=visible_avoidance_rect(foreground);
    let overlaps=|rect|browser_overlaps_island(rect,island,settings.dock);
    let owner=GetWindow(foreground,GW_OWNER).ok();
    let info=foreground_info(foreground);
    if rect.is_some() && owner.is_none() && info.app_window {last.set(Some((foreground,pid)));}
    else if rect.is_some() && last.get().is_some_and(|(_,prev)|prev!=pid){last.set(None);}
    let path=std::cell::LazyCell::new(image_path);
    let matches=|p:&str|avoidance_matches(p,settings);
    if rect.is_some_and(overlaps) && path.as_deref().is_some_and(matches){return Some(true);}
    if !settings.avoid_browsers && settings.avoid_apps.is_empty(){return Some(false);}

    // 3ds Max 的插件可能以独立窗口获得焦点，或短暂无法读取可见矩形。
    // 只在已登记的 Max 进程仍有窗口实际遮岛时延续避让。
    if !settings.avoid_apps.is_empty() && path.as_deref().is_some_and(|p| {
        std::path::Path::new(p).file_name().is_some_and(|name|name.eq_ignore_ascii_case("3dsmax.exe"))
            && crate::avoidance::contains_app(&settings.avoid_apps,p)
    }) && process_covers_island(pid,island,settings.dock) {return Some(true);}

    // 浮窗暂时读不到矩形时，仍可沿所有者链找到盖住岛体的窗口。
    // 这条关系也适用于由其他进程创建的浮窗。
    let mut parent=owner;
    while let Some(hwnd)=parent {
        if is_shell_surface(hwnd){break;}
        if IsIconic(hwnd).as_bool(){return Some(false);}
        if visible_avoidance_rect(hwnd).is_some_and(overlaps) {
            let mut owner_pid=0;GetWindowThreadProcessId(hwnd,Some(&mut owner_pid));
            let registered=if owner_pid==pid {path.as_deref().is_some_and(matches)}
                else {process_image_path(owner_pid).as_deref().is_some_and(matches)};
            if registered{
                if foreground_info(hwnd).app_window {last.set(Some((hwnd,owner_pid)));}
                return Some(true);
            }
        }
        parent=GetWindow(hwnd,GW_OWNER).ok();
    }
    if owner.is_some() || info.app_window || !path.as_deref().is_some_and(matches){return Some(false);}
    // 部分插件工具窗未登记 owner。优先跟随刚才操作的同进程主窗口，每次重新检查其位置。
    let host=match last.get() {
        Some((hwnd,prev)) if prev==pid && foreground_info(hwnd).pid==pid=>Some(hwnd),
        _=>unique_main_window(pid),
    };
    Some(host.and_then(|hwnd|visible_avoidance_rect(hwnd)).is_some_and(overlaps))
}

pub enum Incoming {
    Revoked,
    Status(String),
    Toast {
        app: String,
        id: String,
        title: String,
        body: String,
        target: Option<crate::messenger::Target>,
        toast_id: Option<u32>,
    },
}
#[path="toast_source.rs"]
pub(crate) mod toast_source;

#[cfg(windows)]
pub fn open_notification_app(app_id: &str) -> bool {
    use windows::{
        core::{w, PCWSTR},
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let clean = app_id.trim();
    if clean.is_empty()
        || clean.starts_with("oppo-mirror:")
        || clean.starts_with("agent:")
        || clean.starts_with("auralsle.")
    {
        return false;
    }
    let target = if clean.contains('\\') || clean.to_ascii_lowercase().ends_with(".exe") {
        clean.to_owned()
    } else {
        format!("shell:AppsFolder\\{clean}")
    };
    let wide: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    res.0 as isize > 32
}

fn notification_identity(n:&UserNotification,number:u32,created:i64,known:Option<crate::messenger::Messenger>)->(String,String){
    use crate::messenger::Messenger;
    let info=n.AppInfo().ok();
    let id=info.as_ref().and_then(|app|app.AppUserModelId().ok()).map(|id|id.to_string()).unwrap_or_default();
    let client=if !id.is_empty(){Messenger::from_notification_id(&id)}
        else{known.or_else(||toast_source::sender(number,created).and_then(|id|Messenger::from_notification_id(&id)))};
    if let Some(client)=client{
        let canonical_id = client.adapter().notification_id;
        capture_app_logo(n, canonical_id);
        return (client.name().into(), canonical_id.into());
    }
    let name=info.and_then(|app|app.DisplayInfo().ok()).and_then(|display|display.DisplayName().ok())
        .map(|name|name.to_string()).filter(|name|!name.trim().is_empty()).unwrap_or_else(||"Windows 通知".into());
    let id=if id.is_empty(){name.clone()}else{id};
    capture_app_logo(n, &id);
    (name,id)
}

/// 运行时优先从 Windows 通知 `AppInfo.DisplayInfo.GetLogo` 提取来源应用 Logo 并写入 `%APPDATA%\Auralsle\icon-cache`。
fn capture_app_logo(n: &UserNotification, app_id: &str) {
    let clean_id = app_id.trim();
    if clean_id.is_empty() || crate::icons::is_excluded_oppo_app(clean_id, "") {
        return;
    }
    static CAPTURED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    let cache = CAPTURED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    let key = clean_id.to_ascii_lowercase();
    if let Ok(guard) = cache.lock() {
        if guard.contains(&key) {
            return;
        }
    }
    let read_bytes = || -> Result<Vec<u8>> {
        let info = n.AppInfo()?;
        let display = info.DisplayInfo()?;
        let logo = display.GetLogo(windows::Foundation::Size {
            Width: 64.0,
            Height: 64.0,
        })?;
        let stream = logo.OpenReadAsync()?.get()?;
        let sz = stream.Size()?;
        if sz == 0 || sz > 512 * 1024 {
            return Ok(Vec::new());
        }
        let input = stream.GetInputStreamAt(0)?;
        let reader = windows::Storage::Streams::DataReader::CreateDataReader(&input)?;
        let loaded = reader.LoadAsync(sz as u32)?.get()?;
        if loaded == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut buf)?;
        let _ = reader.Close();
        Ok(buf)
    };
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key);
    }
    if let Ok(bytes) = read_bytes() {
        if bytes.len() >= 8 {
            crate::icons::register_runtime_logo(clean_id, &bytes);
        }
    }
}
fn notification_texts(n: &UserNotification, number: u32, created: i64) -> Result<(String, String)> {
    let winrt_parts = (|| -> Result<Vec<String>> {
        let binding = n
            .Notification()?
            .Visual()?
            .GetBinding(&HSTRING::from("ToastGeneric"))?;
        let texts = binding.GetTextElements()?;
        let mut parts = vec![];
        for i in 0..texts.Size()?.min(8) {
            parts.push(
                texts
                    .GetAt(i)?
                    .Text()?
                    .to_string()
                    .chars()
                    .take(300)
                    .collect::<String>(),
            );
        }
        Ok(parts)
    })();
    match winrt_parts {
        Ok(parts) => {
            let (title, body) = toast_source::split_title_body_lines(&parts);
            if !title.is_empty() || !body.is_empty() {
                return Ok((title, body));
            }
            if let Some(meta) = toast_source::payload_meta(number, created) {
                if !meta.title.is_empty() || !meta.body.is_empty() {
                    return Ok((meta.title, meta.body));
                }
            }
            Ok((String::new(), String::new()))
        }
        Err(err) => {
            if let Some(meta) = toast_source::payload_meta(number, created) {
                if !meta.title.is_empty() || !meta.body.is_empty() {
                    return Ok((meta.title, meta.body));
                }
            }
            Err(err)
        }
    }
}
/// 停止信号独立于消息队列，断开后结束等待，不再读取通知。
pub struct Notifications {
    incoming: Receiver<Incoming>,
    stop: Arc<NotificationEvent>,
    taskbar_mask:Arc<std::sync::atomic::AtomicU8>,
}
impl Notifications {
    pub fn try_recv(&self)->std::result::Result<Incoming,mpsc::TryRecvError>{self.incoming.try_recv()}
    pub fn taskbar_settings(&self,settings:&crate::model::Settings){self.taskbar_mask.store(crate::messenger::toast_suppression(settings),std::sync::atomic::Ordering::Relaxed);}
}
impl Drop for Notifications {fn drop(&mut self){self.stop.signal();}}

struct NotificationSubscription<'a>(&'a UserNotificationListener, EventRegistrationToken);
impl Drop for NotificationSubscription<'_> {
    fn drop(&mut self) { let _ = self.0.RemoveNotificationChanged(self.1); }
}

#[path = "notification_cadence.rs"]
mod notification_cadence;
use notification_cadence::{Backoff, RefreshWindow, LOG_RETRY, SNAPSHOT_RETRY};

const NOTIFICATION_ACCOUNT_SAMPLE: Duration = Duration::from_secs(1);

// Opt-in tracing for Windows I/O comparisons; never record notification contents or identities.
fn trace_notification_failure(stage: &str, error: &windows::core::Error, retry_at: Option<Instant>) {
    if std::env::var_os("AURALSLE_NOTIFICATION_TRACE").as_deref() != Some(std::ffi::OsStr::new("1")) { return; }
    let retry_ms = retry_at.map(|at| at.saturating_duration_since(Instant::now()).as_millis());
    crate::resources::append_log(
        &crate::model::config_dir().join("diagnostics"), "notification-wake",
        &format!("{stage}: HRESULT=0x{:08X} retry_ms={retry_ms:?}", error.code().0 as u32),
    );
}

fn wait_for_notification_refresh(
    stop: &NotificationEvent, change: &NotificationEvent, native: bool,
    log: &mut Option<NotificationLog>, log_retry: &mut Backoff,
    retry_at: Option<Instant>, mut sample_accounts: impl FnMut(),
) -> Result<bool> {
    use windows::Win32::System::Threading::WaitForMultipleObjects;

    let start = Instant::now();
    let mut refresh = RefreshWindow::new(start, native || log.is_some(), retry_at);
    let mut sample_at = start + NOTIFICATION_ACCOUNT_SAMPLE;
    loop {
        if stop.is_signaled() { return Ok(false); }
        let now = Instant::now();
        if now >= refresh.deadline() { return Ok(true); }
        if now >= sample_at {
            // QQ 归属需要连续的账号样本，只枚举进程和窗口，无须读取通知列表。
            sample_accounts();
            sample_at = Instant::now() + NOTIFICATION_ACCOUNT_SAMPLE;
        }
        let remaining = refresh.deadline().min(sample_at).saturating_duration_since(Instant::now());
        let mut handles = [stop.handle(), change.handle(), stop.handle()];
        let count = if !refresh.listens_for_changes() { 1 }
            else if let Some(log) = log.as_ref() { handles[2] = log.event(); 3 }
            else if native { 2 } else { 1 };
        let wait = unsafe { WaitForMultipleObjects(&handles[..count], false, remaining.as_millis().max(1) as u32) };
        match wait {
            WAIT_OBJECT_0 => return Ok(false),
            WAIT_TIMEOUT => (),
            wait if wait.0 == WAIT_OBJECT_0.0 + 1 => refresh.dirty(Instant::now()),
            wait if wait.0 == WAIT_OBJECT_0.0 + 2 => match log.as_ref().unwrap().drain() {
                Ok(true) => { *log_retry = LOG_RETRY; refresh.dirty(Instant::now()); },
                Ok(false) => (),
                Err(error) => {
                    *log = None;
                    let retry_at = log_retry.failed(Instant::now());
                    trace_notification_failure("log-drain", &error, Some(retry_at));
                    refresh.source_lost();
                }
            },
            _ => return Err(windows::core::Error::from_win32()),
        }
    }
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum ToastBody {Skipped,Unavailable,Read(u64)}
#[derive(Clone,Copy,PartialEq,Eq)]
struct ToastVersion { created:i64, client:Option<crate::messenger::Messenger>, body:ToastBody }
impl ToastVersion {
    fn new(created:i64,client:Option<crate::messenger::Messenger>,body:Option<&str>)->Self{
        Self{created,client,body:body.map(|body|{let mut hash=std::collections::hash_map::DefaultHasher::new();body.hash(&mut hash);ToastBody::Read(hash.finish())}).unwrap_or(ToastBody::Skipped)}
    }
}
struct NotificationBaseline { previous:Option<HashMap<u32,ToastVersion>>,started:i64,primed:bool }
impl Default for NotificationBaseline {
    fn default()->Self{
        let started=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()
            .and_then(|time|i64::try_from(time.as_nanos()/100+116444736000000000).ok()).unwrap_or(i64::MAX);
        Self{previous:None,started,primed:false}
    }
}
impl NotificationBaseline {
    fn unchanged_other(&self,id:u32,created:i64)->Option<ToastVersion>{
        self.previous.as_ref()?.get(&id).copied().filter(|old|old.created==created && old.client.is_none() && old.body==ToastBody::Skipped)
    }
    fn changed(&self,id:u32,version:ToastVersion)->bool{
        let Some(previous)=&self.previous else{return version.created>self.started;};
        let Some(old)=previous.get(&id) else{return self.primed || version.created>self.started;};
        if old.created!=version.created{return true;}
        // 未读取、读取失败后的首次成功只建立指纹，避免通道切换和恢复读取时重放旧通知。
        matches!((old.body,version.body),(ToastBody::Read(before),ToastBody::Read(after)) if before!=after)
    }
    fn finish(&mut self,mut current:HashMap<u32,ToastVersion>,complete:bool){
        if !complete{if let Some(previous)=&self.previous{for (&id,&old) in previous{current.entry(id).or_insert(old);}}}
        self.previous=Some(current);self.primed|=complete;
    }
    fn observe(&self,id:u32,created:i64,client:Option<crate::messenger::Messenger>,tracked:bool,body:Result<String>)->(ToastVersion,Option<String>){
        let body=match body{
            Ok(body)=>body,
            Err(_)=>{
                if let Some(old)=self.previous.as_ref().and_then(|items|items.get(&id)).filter(|old|old.created==created && old.client==client){return (*old,None);}
                let version=ToastVersion{created,client,body:ToastBody::Unavailable};
                // 已确认是新通知时仍给通用提醒；恢复正文后只补指纹，不重复弹出。
                let message=self.changed(id,version).then(||if tracked{"有新消息".into()}else{"收到新通知".into()});
                return (version,message);
            }
        };
        let version=ToastVersion::new(created,client,tracked.then_some(body.as_str()));
        let message=self.changed(id,version).then(||if tracked && body.trim().is_empty(){"有新消息".into()}else{body});
        (version,message)
    }
}

fn channel_status(client:crate::messenger::Messenger)->String{
    use windows::UI::Notifications::{NotificationSetting,ToastNotificationManager};
    let name=client.name();
    match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(client.adapter().notification_id)).and_then(|notifier|notifier.Setting()){
        Ok(NotificationSetting::Enabled)=>format!("{name} 系统通知通道可用"),
        Ok(NotificationSetting::DisabledForApplication)=>format!("{name} 系统通知已关闭，请在 Windows 通知设置中开启后重新连接"),
        Ok(NotificationSetting::DisabledForUser)=>"Windows 系统通知已关闭，请开启后重新连接".into(),
        Ok(NotificationSetting::DisabledByGroupPolicy)=>"系统策略禁止通知".into(),
        _=>format!("{name} 系统通知通道未就绪，请检查安装和通知设置后重新连接"),
    }
}

/// 必须由窗口线程发起权限请求，后台仅读取新增或更新的通知。
pub fn connect(ctx:eframe::egui::Context,filter:crate::messenger::NotificationFilter) -> Result<Notifications> {
    connect_inner(ctx,filter,crate::messenger::toast_suppression(&crate::model::Settings::default()))
}
pub fn connect_with_settings(ctx:eframe::egui::Context,settings:&crate::model::Settings)->Result<Notifications>{
    connect_inner(ctx,crate::messenger::NotificationFilter::for_settings(settings),crate::messenger::toast_suppression(settings))
}
fn connect_inner(ctx:eframe::egui::Context,filter:crate::messenger::NotificationFilter,mask:u8)->Result<Notifications>{
    let baseline=NotificationBaseline::default();
    let listener = UserNotificationListener::Current()?;
    let request = listener.RequestAccessAsync()?;
    let (tx, rx) = mpsc::sync_channel(32);
    let stop = Arc::new(NotificationEvent::new(true)?);
    let stopped = stop.clone();
    let change = Arc::new(NotificationEvent::new(false)?);
    let taskbar_mask=Arc::new(std::sync::atomic::AtomicU8::new(mask));let worker_mask=taskbar_mask.clone();
    std::thread::Builder::new().name("auralsle-notifications".into()).spawn(move || {
        let send=|event|{
            let result=tx.send(event);
            if result.is_ok(){ctx.request_repaint();}
            result.is_ok()
        };
        let run = || -> Result<()> {
            unsafe {windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED)}?;
            struct Apartment;
            impl Drop for Apartment {fn drop(&mut self){unsafe{windows::Win32::System::WinRT::RoUninitialize();}}}
            let _apartment=Apartment;
            if request.get()? != UserNotificationListenerAccessStatus::Allowed {
                send(Incoming::Revoked);
                send(Incoming::Status("Windows 未授予通知读取权限，可在系统设置中调整。".into()));
                return Ok(());
            }
            let listener = UserNotificationListener::Current()?;
            let handler = {
                let change = change.clone();
                TypedEventHandler::<UserNotificationListener, UserNotificationChangedEventArgs>::new(move |_, _| { change.signal(); Ok(()) })
            };
            let subscription = match listener.NotificationChanged(&handler) {
                Ok(token) => Some(NotificationSubscription(&listener, token)),
                Err(error) => { trace_notification_failure("winrt-subscribe", &error, None); None }
            };
            let mut log = None;
            let mut log_retry = LOG_RETRY;
            let mut snapshot_retry = SNAPSHOT_RETRY;
            let channels=crate::messenger::Messenger::ALL.into_iter().filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast)
                .filter(|client|filter.allows(client.adapter().notification_id)).map(channel_status).collect::<Vec<_>>().join("\n");
            let mut baseline=baseline;
            let mut accounts=crate::messenger::ToastAccounts::default();accounts.sample();
            let mut last_status=String::new();
            loop {
                if stopped.is_signaled(){return Ok(());}
                // 常规桌面安装没有 MSIX 包身份，Windows 可能拒绝注册 WinRT 回调。
                if subscription.is_none() && log.is_none() && log_retry.is_due(Instant::now()) {
                    match NotificationLog::subscribe() {
                        Ok(wake) => log = Some(wake),
                        Err(error) => {
                            let retry_at = log_retry.failed(Instant::now());
                            trace_notification_failure("log-subscribe", &error, Some(retry_at));
                        }
                    }
                }
                let (items,count)=match listener.GetAccessStatus().and_then(|access|{
                    if access!=UserNotificationListenerAccessStatus::Allowed{return Ok(None);}
                    let items=listener.GetNotificationsAsync(NotificationKinds::Toast)?.get()?;let count=items.Size()?;
                    Ok(Some((items,count)))
                }){
                    Ok(Some(items))=>items,
                    Ok(None)=>{send(Incoming::Revoked);send(Incoming::Status("通知权限已被关闭".into()));return Ok(());}
                    Err(error)=>{
                        let status=format!("Windows 通知暂时读取失败：{} · 将自动重试",error.code());
                        if status!=last_status{send(Incoming::Status(status.clone()));last_status=status;}
                        let retry_at = snapshot_retry.failed(Instant::now());
                        trace_notification_failure("snapshot", &error, Some(retry_at));
                        if !wait_for_notification_refresh(&stopped,&change,subscription.is_some(),&mut log,&mut log_retry,Some(retry_at),||accounts.sample())?{return Ok(());}
                        continue;
                    }
                };
                accounts.sample();
                let mut current=HashMap::new();
                let mut complete=true;
                let mut messages=Vec::new();
                for i in 0..count {
                    let Ok(n)=items.GetAt(i) else{complete=false;continue};
                    let (Ok(number),Ok(created))=(n.Id(),n.CreationTime()) else{complete=false;continue};
                    let created=created.UniversalTime;
                    if let Some(old)=baseline.unchanged_other(number,created){current.insert(number,old);continue;}
                    let known=baseline.previous.as_ref().and_then(|old|old.get(&number)).filter(|old|old.created==created).and_then(|old|old.client);
                    let (app,id)=notification_identity(&n,number,created,known);
                    let client=crate::messenger::Messenger::from_notification_id(&id);
                    let mcfg = crate::auralsle_ai_status::config::get();
                    // 先读取通知正文（或启动后新增/已有基准的通知），确保即使桌面端 OPPO 互联未注册 AppUserModelId（被识别为 "Windows 通知"），也能从正文特征精准识别！
                    let (raw_body, raw_pair) = if baseline.previous.is_some() || created > baseline.started || client.is_some() {
                        match notification_texts(&n, number, created) {
                            Ok((title, body)) => {
                                let combined = if body.is_empty() {
                                    title.clone()
                                } else if title.is_empty() {
                                    body.clone()
                                } else {
                                    format!("{title}\n{body}")
                                };
                                (Ok(combined), Some((title, body)))
                            }
                            Err(e) => (Err(e), None),
                        }
                    } else {
                        (Ok(String::new()), None)
                    };
                    let body_preview = raw_body.as_deref().unwrap_or("");
                    let is_wx = app.contains("微信")
                        || app.eq_ignore_ascii_case("wechat")
                        || app.eq_ignore_ascii_case("weixin")
                        || id.to_ascii_lowercase().contains("wechat")
                        || id.to_ascii_lowercase().contains("weixin");
                    let is_qq = !cfg!(test)
                        && mcfg.pc_qq_notifications
                        && crate::messenger::is_pc_qq_toast(&app, &id, body_preview);
                    let client = client.or_else(|| is_qq.then_some(crate::messenger::Messenger::Qq));
                    let oppo_installed = crate::oppo_bridge::is_installed();
                    let is_oppo = oppo_installed
                        && mcfg.mod_oppo_connect_enabled
                        && !mcfg.oppo_notify_mirror_enabled
                        && crate::extras::is_oppo_connect_toast(&app, &id, body_preview);
                    // 当「手机通知镜像」已启用时，OPPO 互联手机通知由 `oppo_notify` 走 `ovmsocketlog.log` 专道接入，
                    // 不再从 Windows Toast listener 重复拦截。
                    let enhanced_wx_oppo = is_wx || is_qq || is_oppo;
                    if oppo_installed
                        && mcfg.mod_oppo_connect_enabled
                        && mcfg.oppo_notify_mirror_enabled
                        && crate::extras::is_oppo_connect_toast(&app, &id, body_preview)
                    {
                        current.insert(number, ToastVersion::new(created, client, None));
                        continue;
                    }
                    if !enhanced_wx_oppo && (!filter.allows(&id) || crate::messenger::suppresses_toast(&app,&id,worker_mask.load(std::sync::atomic::Ordering::Relaxed))){
                        current.insert(number,ToastVersion::new(created,client,None));
                        continue;
                    }
                    // 对所有通过过滤的通知均开启正文 Hash 追踪（tracked = true）：
                    // 这样当 OPPO 互联或第三方应用复用同一个通知 ID 原地刷新多条消息时，
                    // baseline.changed() 能通过 ToastBody::Read(before != after) 100% 捕获每一条新消息，绝不漏通知！
                    let tracked = client.is_some() || enhanced_wx_oppo || baseline.previous.is_some() || created > baseline.started;
                    let (version,body)=baseline.observe(number,created,client,tracked,raw_body);
                    current.insert(number,version);
                    if let Some(body)=body{
                        let target=client.filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast).map(|client|(client,accounts.target(client,number,created)))
                            .and_then(|(client,target)|{
                                if target.is_none(){crate::messenger::windows::trace(format!("通知 {id}·创建 {created} 未能绑定 {} 账号",client.name()));}
                                target
                            });
                        if !body.trim().is_empty(){
                            let (toast_title, toast_body) = match raw_pair {
                                Some((t, b)) if !t.is_empty() || !b.is_empty() => (t, b),
                                _ => {
                                    if let Some((t, b)) = body.split_once('\n') {
                                        (t.trim().to_owned(), b.trim().to_owned())
                                    } else {
                                        (String::new(), body)
                                    }
                                }
                            };
                            messages.push((created, app, id, toast_title, toast_body, target, number));
                        }
                    }
                }
                baseline.finish(current,complete);
                accounts.retain(|client,id,created|baseline.previous.as_ref().and_then(|items|items.get(&id)).is_some_and(|item|item.created==created && item.client==Some(client)));
                messages.sort_by_key(|item|item.0);
                for (_, app, id, title, body, target, number) in messages {
                    if !send(Incoming::Toast {
                        app,
                        id,
                        title,
                        body,
                        target,
                        toast_id: Some(number),
                    }) {
                        return Ok(());
                    }
                }
                let status=match filter{crate::messenger::NotificationFilter::Only(client)=>format!("仅监听 {} · {channels}",client.name()),crate::messenger::NotificationFilter::All=>format!("正在监听 Windows 通知 · 当前可见 {count} 条\n{channels}")};
                if status!=last_status {
                    if !send(Incoming::Status(status.clone())){return Ok(());}
                    last_status=status;
                }
                let retry_at = if complete { snapshot_retry = SNAPSHOT_RETRY; None }
                    else { Some(snapshot_retry.failed(Instant::now())) };
                if !wait_for_notification_refresh(&stopped,&change,subscription.is_some(),&mut log,&mut log_retry,retry_at,||accounts.sample())?{return Ok(());}
            }
        };
        if let Err(e) = run() {
            send(Incoming::Status(format!("Windows 暂不允许读取通知：{}。请检查通知访问权限与应用身份。",e.code())));
        }
    }).map_err(|_|windows::core::Error::from_win32())?;
    Ok(Notifications{incoming:rx,stop,taskbar_mask})
}

pub fn pick_files() -> Result<Vec<std::path::PathBuf>> {
    pick_files_for("添加文件到置物架",true)
}

fn pick_items_for(title:&str,options:windows::Win32::UI::Shell::FILEOPENDIALOGOPTIONS) -> Result<Vec<std::path::PathBuf>> {
    unsafe {
        use windows::Win32::UI::Shell::*;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(FOS_FORCEFILESYSTEM | options)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        if let Err(e) = dialog.Show(None) {
            if e.code().0 as u32 == 0x800704c7 {
                return Ok(vec![]);
            }
            return Err(e);
        }
        let items = dialog.GetResults()?;
        let mut out = vec![];
        for i in 0..items.GetCount()? {
            let ptr = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let text = ptr.to_string()?;
            windows::Win32::System::Com::CoTaskMemFree(Some(ptr.0 as _));
            out.push(text.into());
        }
        Ok(out)
    }
}

#[cfg(feature = "sdk-js")]
pub fn pick_plugin_app() -> Result<Option<std::path::PathBuf>> {
    use windows::Win32::UI::Shell::*;
    let title = crate::tr!("选择本机应用或快捷方式", "Choose a local app or shortcut");
    Ok(pick_items_for(title, FOS_FILEMUSTEXIST | FOS_NODEREFERENCELINKS)?.into_iter().next())
}

pub fn pick_folder_for(title:&str) -> Result<Option<std::path::PathBuf>> {
    use windows::Win32::UI::Shell::*;
    Ok(pick_items_for(title,FOS_PICKFOLDERS | FOS_PATHMUSTEXIST)?.into_iter().next())
}

pub fn pick_files_for(title:&str,multiple:bool) -> Result<Vec<std::path::PathBuf>> {
    use windows::Win32::UI::Shell::*;
    let mut options = FOS_FILEMUSTEXIST;
    if multiple { options |= FOS_ALLOWMULTISELECT; }
    pick_items_for(title, options)
}
/// 构建资源管理器可识别的文件数据对象。
fn file_data_object(path: &std::path::Path) -> Result<windows::Win32::System::Com::IDataObject> {
    unsafe {
        use windows::Win32::UI::Shell::*;
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let pidl = ILCreateFromPathW(windows::core::PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            return Err(windows::core::Error::from_win32());
        }
        let result = (|| {
            let mut child = std::ptr::null_mut();
            let folder: IShellFolder = SHBindToParent(pidl, Some(&mut child))?;
            folder.GetUIObjectOf(None, &[child as *const _], None)
        })();
        ILFree(Some(pidl));
        result
    }
}
/// 原生拖出只允许复制，取消拖放不会改变置物架与原文件。
pub fn drag_file(path: &std::path::Path) -> Result<()> {
    unsafe {
        use windows::Win32::System::Ole::{OleInitialize, OleUninitialize, DROPEFFECT_COPY};
        use windows::Win32::UI::Shell::SHDoDragDrop;
        let initialized = OleInitialize(None).is_ok();
        let result = file_data_object(path)
            .and_then(|data| SHDoDragDrop(None, &data, None, DROPEFFECT_COPY).map(|_| ()));
        if initialized {
            OleUninitialize();
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notifications_skip_history_but_detect_reused_ids_and_updated_content(){
        let mut baseline=NotificationBaseline{primed:true,..Default::default()};
        let first=ToastVersion::new(10,Some(crate::messenger::Messenger::Qq),Some("第一条"));
        assert!(!baseline.changed(1,first));
        baseline.previous=Some(HashMap::from([(1,first),(2,ToastVersion::new(10,None,None))]));
        assert!(!baseline.changed(1,first));
        assert!(baseline.changed(1,ToastVersion::new(10,Some(crate::messenger::Messenger::Qq),Some("第二条"))));
        assert!(baseline.changed(1,ToastVersion::new(11,Some(crate::messenger::Messenger::Qq),Some("第一条"))));
        assert!(baseline.unchanged_other(2,10).is_some());
        assert!(baseline.unchanged_other(1,10).is_none());
        assert!(baseline.unchanged_other(2,11).is_none());
        baseline.previous=Some(HashMap::new());assert!(baseline.changed(1,first));
    }
    #[test]
    fn notifications_arriving_during_connection_are_not_treated_as_old_history(){
        let baseline=NotificationBaseline{previous:None,started:100,primed:false};
        let (_,message)=baseline.observe(1,101,Some(crate::messenger::Messenger::Qq),true,Ok("连接期间的新消息".into()));
        assert!(message.is_some(),"连接期间才到达的新通知不能混入启动历史而漏报");
    }
    #[test]
    fn notifications_read_failures_do_not_replay_an_unchanged_qq_message(){
        let client=Some(crate::messenger::Messenger::Qq);
        let original=ToastVersion::new(10,client,Some("同一条消息"));
        let baseline=NotificationBaseline{previous:Some(HashMap::from([(1,original)])),..Default::default()};
        let (version,message)=baseline.observe(1,10,client,true,Err(windows::core::Error::from_win32()));
        assert!(message.is_none(),"临时读取失败不能变成空正文更新而重复提醒");
        assert!(version==original,"读取失败时保留上一轮指纹");
    }
    #[test]
    fn notifications_unreadable_new_toasts_remind_once_and_historical_toasts_stay_silent(){
        let client=Some(crate::messenger::Messenger::Qq);
        for (created,expected) in [(90,false),(110,true)]{
            let mut baseline=NotificationBaseline{previous:None,started:100,primed:false};
            let (version,message)=baseline.observe(1,created,client,true,Err(windows::core::Error::from_win32()));
            assert_eq!(message.is_some(),expected,"历史与连接期间的新通知必须区分");
            baseline.previous=Some(HashMap::from([(1,version)]));
            let (version,message)=baseline.observe(1,created,client,true,Ok("恢复后的正文".into()));
            assert!(message.is_none(),"正文恢复不能重弹同一条通知");
            baseline.previous=Some(HashMap::from([(1,version)]));
            assert!(baseline.observe(1,created,client,true,Ok("下一条消息".into())).1.is_some());
        }
    }
    #[test]
    fn notifications_office_channel_switch_does_not_replay_but_later_body_updates_remind(){
        for client in crate::messenger::Messenger::OFFICE{
            let mut baseline=NotificationBaseline{previous:Some(HashMap::from([(1,ToastVersion::new(10,Some(client),None))])),started:0,primed:true};
            assert!(baseline.unchanged_other(1,10).is_none(),"办公软件的捕获通道会切换，不能永久跳过");
            let (version,message)=baseline.observe(1,10,Some(client),true,Ok("切换前的旧消息".into()));
            assert!(message.is_none());baseline.previous=Some(HashMap::from([(1,version)]));
            assert!(baseline.observe(1,10,Some(client),true,Ok("切换后的新消息".into())).1.is_some());
        }
    }
    #[test]
    fn notifications_partial_snapshots_do_not_replay_old_items_or_drop_new_items(){
        let client=Some(crate::messenger::Messenger::Qq);
        let old=ToastVersion::new(90,client,Some("启动前的旧通知"));let fresh=ToastVersion::new(110,client,Some("连接后的新通知"));
        let mut baseline=NotificationBaseline{previous:None,started:100,primed:false};
        assert!(baseline.changed(2,fresh));baseline.finish(HashMap::from([(2,fresh)]),false);
        assert!(!baseline.changed(1,old),"首次只读到部分条目时，补读到的启动历史不能重放");
        assert!(!baseline.changed(2,fresh));baseline.finish(HashMap::from([(1,old),(2,fresh)]),true);
        baseline.finish(HashMap::from([(2,fresh)]),false);
        assert!(!baseline.changed(1,old),"临时漏读条目不能被当成移除后重新新增");
        let next=ToastVersion::new(120,client,Some("下一条"));assert!(baseline.changed(3,next));
        baseline.finish(HashMap::new(),true);
        assert!(baseline.previous.as_ref().unwrap().is_empty(),"成功读完整空列表后应清理历史，不能永久保留");
    }
    #[test]
    fn notifications_disconnect_signals_stop_without_waiting_for_new_messages(){
        let (_tx,incoming)=mpsc::sync_channel(32);
        let stopped=Arc::new(NotificationEvent::new(true).unwrap());
        let notifications=Notifications{incoming,stop:stopped.clone(),taskbar_mask:Arc::new(std::sync::atomic::AtomicU8::new(0))};
        let (sender,receiver)=mpsc::channel();let (sampled,samples)=mpsc::channel();
        std::thread::spawn(move || {
            let change=NotificationEvent::new(false).unwrap();
            let mut log_retry=LOG_RETRY;
            let result=wait_for_notification_refresh(&stopped,&change,true,&mut None,&mut log_retry,None,||{let _=sampled.send(());});
            sender.send(result.unwrap()).unwrap();
        });
        assert_eq!(samples.recv_timeout(Duration::from_secs(3)),Ok(()));
        assert_eq!(receiver.try_recv(),Err(mpsc::TryRecvError::Empty));
        drop(notifications);
        assert_eq!(receiver.recv_timeout(Duration::from_secs(2)),Ok(false));
    }
    #[test]
    fn notifications_wake_on_changes_and_coalesce_a_burst(){
        let stop=NotificationEvent::new(true).unwrap();
        let change=NotificationEvent::new(false).unwrap();
        change.signal();
        change.signal();
        let started=Instant::now();
        let mut window=RefreshWindow::new(started,true,None);
        let fallback=window.deadline();
        window.dirty(started);
        let mut log_retry=LOG_RETRY;
        assert!(wait_for_notification_refresh(&stop,&change,true,&mut None,&mut log_retry,None,||{}).unwrap());
        let woke=Instant::now();
        assert!(woke>=window.deadline() && woke<fallback);
        assert!(!change.is_signaled());
    }
    #[test]
    fn browser_minimal_recognizes_browsers_without_matching_electron_apps(){
        for name in ["chrome.exe","MSEDGE.EXE","firefox.exe","brave.exe","zen.exe","QQBrowser.exe","quark.exe","Quark.exe","QUARK.EXE"] {
            assert!(is_browser_process(name),"应识别浏览器 {name}");
        }
        for name in ["Codex.exe","Code.exe","msedgewebview2.exe","explorer.exe","chrome-helper.exe","quark_proxy.exe","quark_pwa_launcher.exe","quark_host_client.exe","quark_swap_util.exe","QuarkUpdaterSetup.exe",""] {
            assert!(!is_browser_process(name),"不能将 {name} 当作浏览器");
        }
    }
    #[test]
    fn browser_minimal_checks_the_actual_top_overlap_on_the_island_monitor(){
        let island=RECT{left:560,top:0,right:1360,bottom:238};
        for browser in [RECT{left:0,top:-8,right:1920,bottom:1200},RECT{left:0,top:0,right:960,bottom:1150},RECT{left:700,top:10,right:1500,bottom:800}] {
            assert!(browser_overlaps_island(browser,island,crate::model::Dock::Top));
        }
        for browser in [RECT{left:100,top:150,right:1700,bottom:1100},RECT{left:1920,top:0,right:3840,bottom:1200},RECT{left:0,top:0,right:600,bottom:1000},RECT{left:0,top:-1200,right:1920,bottom:0}] {
            assert!(!browser_overlaps_island(browser,island,crate::model::Dock::Top));
        }
    }
    #[test]
    fn side_dock_avoidance_checks_the_covered_screen_edge(){
        use crate::model::Dock;
        // 1920×1080 屏幕，100% 缩放：左侧画布 0..500，竖直居中（240..840），岛体中心 y=540。
        let left=RECT{left:0,top:240,right:500,bottom:840};
        let right=RECT{left:1420,top:240,right:1920,bottom:840};
        let maximized=RECT{left:-8,top:-8,right:1928,bottom:1048};
        assert!(browser_overlaps_island(maximized,left,Dock::Left) && browser_overlaps_island(maximized,right,Dock::Right));
        let left_half=RECT{left:0,top:0,right:960,bottom:1040};
        assert!(browser_overlaps_island(left_half,left,Dock::Left) && !browser_overlaps_island(left_half,right,Dock::Right),"贴左半屏只遮住左侧");
        let floating=RECT{left:300,top:100,right:1600,bottom:900};
        assert!(!browser_overlaps_island(floating,left,Dock::Left) && !browser_overlaps_island(floating,right,Dock::Right),"没碰到边缘的窗口不避让");
        let top_strip=RECT{left:0,top:0,right:1920,bottom:300};
        assert!(!browser_overlaps_island(top_strip,left,Dock::Left),"没盖到岛所在的那一段边缘");
    }
    #[test]
    fn network_connection_uses_connected_wording() {
        let old=Snapshot::default();
        let mut connected=old.clone();connected.network=true;
        assert_eq!(connected.changes(&old),vec![("网络连接".into(),"网络已连接".into())]);
    }
    #[test]
    fn network_switches_transport_and_keeps_the_disconnected_type() {
        let wifi=Snapshot{network:true,network_kind:NetworkKind::Wifi,..Default::default()};
        let mut cable=wifi.clone();cable.network_kind=NetworkKind::Ethernet;
        assert_eq!(cable.changes(&wifi),vec![("网络连接".into(),"以太网 · 网络已连接".into())]);
        let mut off=cable.clone();off.network=false;off.network_kind=NetworkKind::Other;
        assert_eq!(off.changes(&cable),vec![("网络连接".into(),"以太网 · 网络已断开".into())]);
        assert_eq!(wifi.changes(&off),vec![("网络连接".into(),"Wi-Fi · 网络已连接".into())]);
    }
    #[test]
    fn switching_audio_endpoints_is_not_a_volume_adjustment() {
        let old=Snapshot{volume:Some((20,false)),audio_endpoint:Some("speakers".into()),network:true,..Default::default()};
        let mut new=old.clone();
        new.audio_endpoint=Some("headphones".into());new.volume=Some((80,false));new.caps=true;
        assert_eq!(new.changes(&old),vec![("大写锁定".into(),"已开启".into())]);
        let mut adjusted=new.clone();adjusted.volume=Some((60,false));
        assert_eq!(adjusted.changes(&new),vec![("系统音量".into(),"音量 60%".into())]);
        adjusted.volume=Some((60,true));
        assert_eq!(adjusted.changes(&new),vec![("系统音量".into(),"已静音".into())]);
        assert!(!old.changes(&new).iter().any(|(title,_)|title=="系统音量"));
    }

    #[test]
    fn dragged_file_exposes_native_file_drop_format() {
        unsafe {
            use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
            use windows::Win32::System::Ole::{OleInitialize, OleUninitialize, CF_HDROP};
            let initialized = OleInitialize(None).is_ok();
            let path =
                std::env::temp_dir().join(format!("auralsle-drag-test-{}.txt", std::process::id()));
            std::fs::write(&path, "test").unwrap();
            {
                let data = file_data_object(&path).unwrap();
                let format = FORMATETC {
                    cfFormat: CF_HDROP.0,
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                    ..Default::default()
                };
                assert!(data.QueryGetData(&format).is_ok());
            }
            std::fs::remove_file(path).unwrap();
            if initialized {
                OleUninitialize();
            }
        }
    }
}

fn avoidance_matches(path:&str,settings:&crate::model::Settings)->bool {
    settings.browser_minimal && (crate::avoidance::contains_app(&settings.avoid_apps,path)
        || settings.avoid_browsers && std::path::Path::new(path).file_name().and_then(|name|name.to_str()).is_some_and(is_browser_process))
}

pub(crate) fn avoidance_windows()->std::result::Result<Vec<crate::avoidance::Candidate>,String> {
    use windows::Win32::Foundation::{BOOL,LPARAM};
    unsafe extern "system" fn visit(hwnd:HWND,param:LPARAM)->BOOL {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowLongPtrW(hwnd,GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0!=0 {return BOOL(1);}
        let mut cloaked=0u32;
        let _=windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(hwnd,windows::Win32::Graphics::Dwm::DWMWA_CLOAKED,(&mut cloaked as *mut u32).cast(),4);
        if cloaked!=0{return BOOL(1);}
        let mut title=[0u16;1024];let len=GetWindowTextW(hwnd,&mut title);
        if len==0 || is_shell_surface(hwnd){return BOOL(1);}
        let mut pid=0;GetWindowThreadProcessId(hwnd,Some(&mut pid));
        if pid==GetCurrentProcessId(){return BOOL(1);}
        let Some(path)=process_image_path(pid) else{return BOOL(1)};
        let items=&mut *(param.0 as *mut Vec<crate::avoidance::Candidate>);
        if items.iter().any(|a|crate::avoidance::same_app(&a.path,&path)){return BOOL(1);}
        let filename=std::path::Path::new(&path).file_name().and_then(|s|s.to_str()).unwrap_or("");
        let name=executable_description(&path).unwrap_or_else(||filename.trim_end_matches(".exe").to_string());
        items.push(crate::avoidance::Candidate{browser:is_browser_process(filename),path,name,title:String::from_utf16_lossy(&title[..len as usize])});
        BOOL(1)
    }
    let mut items:Vec<crate::avoidance::Candidate>=Vec::new();
    unsafe{EnumWindows(Some(visit),LPARAM(&mut items as *mut _ as isize))}.map_err(|_|"无法读取应用列表，请刷新重试".to_string())?;
    items.sort_by_key(|a|a.name.to_lowercase());
    Ok(items)
}

pub(crate) fn executable_description(path:&str)->Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW,GetFileVersionInfoW,VerQueryValueW};
    let path:Vec<u16>=path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let size=GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()),None);if size==0{return None;}
        let mut bytes=vec![0u8;size as usize];GetFileVersionInfoW(PCWSTR(path.as_ptr()),0,size,bytes.as_mut_ptr().cast()).ok()?;
        let mut ptr=std::ptr::null_mut();let mut len=0;
        if !VerQueryValueW(bytes.as_ptr().cast(),windows::core::w!("\\VarFileInfo\\Translation"),&mut ptr,&mut len).as_bool() || len<4{return None;}
        let translation=std::slice::from_raw_parts(ptr as *const u16,2);
        let key:Vec<u16>=format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription",translation[0],translation[1]).encode_utf16().chain(Some(0)).collect();
        if !VerQueryValueW(bytes.as_ptr().cast(),PCWSTR(key.as_ptr()),&mut ptr,&mut len).as_bool() || len<=1{return None;}
        let name=String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16,len as usize)).trim_end_matches('\0').trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

#[cfg(test)]
mod avoidance_tests {
    use super::*;

    #[test]
    fn explorer_avoidance_ignores_the_desktop_even_with_an_open_folder() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use windows::Win32::Foundation::{LPARAM,LRESULT,WPARAM};
        unsafe extern "system" fn proc(h:HWND,m:u32,w:WPARAM,l:LPARAM)->LRESULT {DefWindowProcW(h,m,w,l)}
        unsafe {
            let desktop_class=windows::core::w!("WorkerW");
            let instance=windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap().into();
            let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:instance,lpszClassName:desktop_class,..Default::default()};
            assert_ne!(RegisterClassW(&wc),0);
            let create=|class,ex| CreateWindowExW(WS_EX_NOACTIVATE|ex,class,windows::core::w!(""),
                WS_POPUP|WS_VISIBLE,-10000,-10000,1920,1080,None,None,instance,None).unwrap();
            let desktop=create(desktop_class,WS_EX_TOOLWINDOW);
            let explorer=create(windows::core::w!("STATIC"),WS_EX_APPWINDOW);
            let island=RECT{left:-10000,top:-10000,right:-10000+crate::app::CANVAS_W as i32,bottom:-9900};
            let path=r"C:\Windows\explorer.exe";
            let mut settings=crate::model::Settings::default();
            settings.browser_minimal=true;
            settings.avoid_apps.push((path.into(),"文件资源管理器".into()));
            let last=std::cell::Cell::new(None);
            let poll=|hwnd| avoidance_for_window(hwnd,island,GetCurrentProcessId(),&settings,&last,||Some(path.into()));

            let covering=poll(explorer);
            let desktop_result=poll(desktop);
            let after_desktop=last.get();
            let back_to_explorer=poll(explorer);
            SetWindowPos(explorer,HWND_BOTTOM,-8000,-10000,1920,1080,SWP_NOACTIVATE).unwrap();
            let moved=poll(explorer);
            DestroyWindow(explorer).unwrap();
            DestroyWindow(desktop).unwrap();
            UnregisterClassW(desktop_class,instance).unwrap();

            assert_eq!(covering,Some(true),"文件夹窗口遮住岛仔时应避让");
            assert_eq!(desktop_result,Some(false),"切到桌面时不应触发或沿用资源管理器避让");
            assert_eq!(after_desktop,None,"桌面要清除上一次资源管理器窗口");
            assert_eq!(back_to_explorer,Some(true),"切回实际遮挡的文件夹窗口时应恢复避让");
            assert_eq!(moved,Some(false),"文件夹窗口移开后不应避让");
        }
    }

    #[test]
    fn registered_3ds_max_uses_visible_same_process_windows_for_avoidance() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let create = |x, y, width, height| {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
                    windows::core::w!("STATIC"),
                    windows::core::w!(""),
                    WS_POPUP | WS_VISIBLE,
                    x - 10000,
                    y - 10000,
                    width,
                    height,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let island = RECT { left: -10000, top: -10000, right: -10000 + crate::app::CANVAS_W as i32, bottom: -9900 };
            let host = create(0, 0, 1920, 1080);
            let panel = create(600, 300, 300, 200);
            let mut settings = crate::model::Settings::default();
            settings.browser_minimal = true;
            let path = r"D:\Apps\Autodesk\3DSMAX.EXE";
            settings.avoid_apps.push((path.into(), "3ds Max".into()));
            let last = std::cell::Cell::new(None);
            let poll = |path: &str| {
                avoidance_for_window(panel, island, GetCurrentProcessId(), &settings, &last, || Some(path.into()))
            };
            let detached = poll(path);
            let unregistered = poll(r"D:\Other\3dsmax.exe");
            let _ = ShowWindow(panel, SW_HIDE);
            let hidden_panel = poll(path);
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            SetWindowPos(host, HWND_BOTTOM, -8000, -10000, 1920, 1080, SWP_NOACTIVATE).unwrap();
            let moved = poll(path);
            SetWindowPos(host, HWND_BOTTOM, -10000, -10000, 1920, 1080, SWP_NOACTIVATE).unwrap();
            let _ = ShowWindow(host, SW_SHOWMINNOACTIVE);
            let minimized = poll(path);
            DestroyWindow(panel).unwrap();
            DestroyWindow(host).unwrap();
            assert_eq!(detached, Some(true), "独立浮窗获得焦点时，仍遮住岛的 Max 窗口应触发避让");
            assert_eq!(hidden_panel, Some(true), "前台浮窗短暂不可用时，仍应检查实际遮住岛的窗口");
            assert_eq!([unregistered, moved, minimized], [Some(false); 3]);
        }
    }

    #[test]
    fn registered_app_keeps_avoidance_when_its_plugin_panel_takes_focus() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let create = |x, y, width, height, owner, ex| {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | ex,
                    windows::core::w!("STATIC"),
                    windows::core::w!(""),
                    WS_POPUP | WS_VISIBLE,
                    x - 10000,
                    y - 10000,
                    width,
                    height,
                    owner,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let island = create(0, 0, crate::app::CANVAS_W as i32, 100, None, WS_EX_TOOLWINDOW);
            let host = create(0, 0, 1920, 1080, None, WS_EX_APPWINDOW);
            let panel = create(600, 300, 300, 200, Some(&host), WS_EX_TOOLWINDOW);
            let path = std::env::current_exe().unwrap();
            let mut settings = crate::model::Settings::default();
            settings.browser_minimal = true;
            settings.avoid_apps.push((path.to_string_lossy().into_owned(), "测试宿主".into()));
            let last = std::cell::Cell::new(None);
            let mut island_rect = RECT::default();
            GetWindowRect(island, &mut island_rect).unwrap();
            let poll = |window, settings: &crate::model::Settings| {
                let pid = GetCurrentProcessId();
                avoidance_for_window(window, island_rect, pid, settings, &last, || process_image_path(pid))
            };
            let results = [poll(host, &settings), poll(panel, &settings), poll(host, &settings)];
            let detached = create(600, 300, 300, 200, None, WS_EX_TOOLWINDOW);
            let nested = create(700, 400, 100, 100, Some(&panel), WS_EX_TOOLWINDOW);
            assert_eq!(poll(detached, &settings), Some(true), "无 owner 的同进程工具窗沿用刚获得焦点的主窗口");
            assert_eq!(poll(nested, &settings), Some(true), "嵌套插件对话框应找到宿主");
            assert_eq!(avoidance_for_window(panel, island_rect, 0, &settings, &last, || None), Some(true), "面板进程不可识别时仍可通过所有者识别宿主");
            let independent = create(600, 300, 300, 200, None, WS_EX_APPWINDOW);
            last.set(None);
            assert_eq!(poll(detached, &settings), Some(false), "两个可见主窗且无法确定宿主时，不借用后台窗口");
            let small = poll(independent, &settings);
            assert_eq!(poll(detached, &settings), Some(false), "当前主窗不遮岛时不能借用同进程另一个大窗");
            SetWindowPos(independent, HWND_BOTTOM, -9700, -9995, 96, 80, SWP_NOACTIVATE).unwrap();
            assert_eq!(poll(independent, &settings), Some(true), "小窗确实遮住岛时也要避让");
            assert_eq!(poll(host, &settings), Some(true));

            SetWindowPos(host, HWND_BOTTOM, -8000, -10000, 1920, 1080, SWP_NOACTIVATE).unwrap();
            let other_screen = [poll(host, &settings), poll(panel, &settings)];
            SetWindowPos(panel, HWND_TOP, -9700, -9995, 96, 80, SWP_NOACTIVATE).unwrap();
            assert_eq!(poll(panel, &settings), Some(true), "宿主在副屏时，浮窗自身遮住岛也应避让");
            SetWindowPos(panel, HWND_TOP, -9400, -9700, 300, 200, SWP_NOACTIVATE).unwrap();
            SetWindowPos(host, HWND_BOTTOM, -10000, -10000, 1920, 1080, SWP_NOACTIVATE).unwrap();
            let _ = ShowWindow(host, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(host).as_bool());
            let minimized = poll(host, &settings);
            let minimized_owner = poll(panel, &settings);
            let _ = ShowWindow(host, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(panel, SW_HIDE);
            let hidden_panel = poll(panel, &settings);
            let hidden_panel_with_unknown_process = avoidance_for_window(panel, island_rect, 0, &settings, &last, || None);
            let _ = ShowWindow(detached, SW_HIDE);
            let hidden_tool = poll(detached, &settings);
            let _ = ShowWindow(independent, SW_HIDE);
            let hidden_independent = poll(independent, &settings);
            let _ = ShowWindow(host, SW_HIDE);
            let hidden_host = poll(panel, &settings);
            let _ = ShowWindow(host, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            settings.browser_minimal = false;
            let disabled = poll(panel, &settings);
            settings.browser_minimal = true;
            settings.avoid_apps.clear();
            let removed = poll(panel, &settings);
            DestroyWindow(detached).unwrap();
            DestroyWindow(independent).unwrap();
            DestroyWindow(nested).unwrap();
            DestroyWindow(panel).unwrap();
            DestroyWindow(host).unwrap();
            DestroyWindow(island).unwrap();
            assert_eq!(results, [Some(true); 3], "焦点从宿主切到中央插件浮窗再切回时应持续避让");
            assert_eq!(small, Some(false), "同进程的独立小窗只检查自己的位置");
            assert_eq!(other_screen, [Some(false); 2], "主窗口移到副屏后，浮窗也应停止避让");
            assert_eq!([hidden_panel, hidden_panel_with_unknown_process, hidden_tool], [Some(true); 3], "前台浮窗不可见时仍应检查已识别的宿主");
            assert_eq!([minimized, minimized_owner, hidden_host, hidden_independent], [Some(false); 4], "宿主收起或隐藏时结束避让，独立小窗也不能借用后台窗口");
            assert_eq!((disabled, removed), (Some(false), Some(false)));
        }
    }

    #[test]
    fn browser_popup_follows_its_owner_when_browser_avoidance_is_enabled() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let create = |x, y, width, height, owner| {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    windows::core::w!("STATIC"),
                    windows::core::w!(""),
                    WS_POPUP | WS_VISIBLE,
                    x - 10000,
                    y - 10000,
                    width,
                    height,
                    owner,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let island = RECT { left: -10000, top: -10000, right: -10000 + crate::app::CANVAS_W as i32, bottom: -9900 };
            let host = create(0, 0, 1920, 1080, None);
            let panel = create(600, 300, 300, 200, Some(&host));
            let _ = ShowWindow(panel, SW_HIDE);
            let mut settings = crate::model::Settings::default();
            settings.browser_minimal = true;
            let last = std::cell::Cell::new(None);
            let poll = |settings: &crate::model::Settings| {
                avoidance_for_window(panel, island, GetCurrentProcessId(), settings, &last, || Some(r"D:\Apps\chrome.exe".into()))
            };
            let enabled = poll(&settings);
            settings.avoid_browsers = false;
            let disabled = poll(&settings);
            DestroyWindow(host).unwrap();
            assert_eq!((enabled, disabled), (Some(true), Some(false)));
        }
    }

    #[test]
    fn avoidance_respects_master_browser_switch_and_custom_app_identity() {
        let mut settings=crate::model::Settings::default();
        settings.avoid_apps=vec![(r"D:\Apps\Editor.exe".into(),"编辑器".into())];
        assert!(!avoidance_matches(r"D:\Apps\Editor.exe",&settings));
        settings.browser_minimal=true;
        assert!(avoidance_matches(r"D:\Quark\quark.exe",&settings));
        assert!(avoidance_matches(r"d:\apps\EDITOR.EXE",&settings));
        assert!(!avoidance_matches(r"C:\Other\Editor.exe",&settings));
        settings.avoid_browsers=false;
        assert!(!avoidance_matches(r"D:\Quark\quark.exe",&settings));
        assert!(avoidance_matches(r"D:\Apps\Editor.exe",&settings));
        settings.avoid_apps.clear();
        assert!(!avoidance_matches(r"D:\Apps\Editor.exe",&settings));
    }
    #[test]
    fn avoidance_window_list_excludes_this_process_and_deduplicates_apps() {
        let entries=avoidance_windows().unwrap();
        let current=std::env::current_exe().unwrap().to_string_lossy().into_owned();
        for (index,app) in entries.iter().enumerate() {
            assert!(!crate::avoidance::same_app(&app.path,&current));
            assert!(!app.name.is_empty() && !app.title.is_empty());
            assert!(!entries[..index].iter().any(|previous|crate::avoidance::same_app(&previous.path,&app.path)));
        }
        let notepad=std::path::Path::new(r"C:\Windows\System32\notepad.exe");
        if notepad.exists(){assert!(executable_description(notepad.to_str().unwrap()).is_some());}
    }
}
