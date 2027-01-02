//! OPPO 互联（O+ Connect）静默后台传输、连接状态探测与进度追踪模块。
//!
//! 集成自 `oppo-connect-bridge`，零新增外部依赖：
//! - **连接状态探测**：结合 `%APPDATA%\O+Connect\config.json`、`netstat -ano` ESTABLISHED 链路与 `*_main.log` 最近连接事件，准确区分已连接 / 重连中 / 未连接。
//! - **纯后台静默传输**：通过本地 HTTP Bridge（`http://127.0.0.1:45231/oclaw/v1` + 持久化 `GA_WS_TOKEN`）静默发送文件，不弹出 O+ Connect 前台窗口；若当前 O+ Connect 实例未带 token，则自动静默拉起带 token 的后台实例。
//! - **实时进度追踪**：优先解析 `devicespace\oshare\ovmsocketlog.log` 真实进度事件，同时结合历史吞吐速率（`%APPDATA%\oppo-connect-bridge\rate.txt`）平滑推进环形进度条。

use serde::Deserialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

pub const DEFAULT_BASE: &str = "http://127.0.0.1:45231/oclaw/v1";
pub const TOKEN_ENV: &str = "GA_WS_TOKEN";
pub const SHARE_MENU_KEY: &str =
    r"HKCU\Software\Classes\*\shell\OppoConnectShare\shell\ShareToDevice\command";
const DEFAULT_BPS: f64 = 3.5 * 1024.0 * 1024.0;

/// 内嵌灵屿自有的白色互传图标（非第三方图标，128×128 透明底 RGBA PNG）
const TRANSFER_ICON_PNG: &[u8] = include_bytes!("../assets/auralsle-transfer-icon.png");

static OPPO_ICON_IMAGE: OnceLock<Option<eframe::egui::ColorImage>> = OnceLock::new();

/// 解码并缓存灵屿互联/互传图标为 `egui::ColorImage`。
pub fn icon_color_image() -> Option<&'static eframe::egui::ColorImage> {
    OPPO_ICON_IMAGE
        .get_or_init(|| {
            let img = image::load_from_memory(TRANSFER_ICON_PNG).ok()?.to_rgba8();
            let (w, h) = (img.width() as usize, img.height() as usize);
            Some(eframe::egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw()))
        })
        .as_ref()
}

// ───────────────────────── 设备读取（config.json） ─────────────────────────

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub connect_type: Option<i64>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub device_type: Option<i64>,
    #[serde(default)]
    pub is_same_account: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub devices: Vec<Device>,
    pub current_id: Option<String>,
    pub local_ip: Option<String>,
    pub local_device_id: Option<String>,
}

impl Snapshot {
    pub fn current(&self) -> Option<&Device> {
        if let Some(id) = &self.current_id {
            if let Some(d) = self.devices.iter().find(|d| &d.device_id == id) {
                return Some(d);
            }
        }
        self.devices.first()
    }
}

pub fn config_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(PathBuf::from(appdata).join("O+Connect").join("config.json"))
}

pub fn read_config() -> Snapshot {
    let Some(path) = config_path() else {
        return Snapshot::default();
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Snapshot::default();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Snapshot::default();
    };

    let mut devices: Vec<Device> = Vec::new();
    if let Some(arr) = v.get("devicesList").and_then(|x| x.as_array()) {
        for item in arr {
            if let Ok(d) = serde_json::from_value::<Device>(item.clone()) {
                if !d.device_id.is_empty() {
                    devices.push(d);
                }
            }
        }
    }
    if let Some(arr) = v.get("connectedDeviceHistoryList").and_then(|x| x.as_array()) {
        for item in arr {
            if let Ok(d) = serde_json::from_value::<Device>(item.clone()) {
                if !d.device_id.is_empty() && !devices.iter().any(|x| x.device_id == d.device_id) {
                    devices.push(d);
                }
            }
        }
    }

    let current_id = v
        .get("CurrentConnectedDevice")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    if let Some(id) = &current_id {
        if !devices.iter().any(|d| &d.device_id == id) {
            devices.insert(
                0,
                Device {
                    device_id: id.clone(),
                    device_name: String::new(),
                    ..Default::default()
                },
            );
        }
        devices.sort_by_key(|d| if &d.device_id == id { 0 } else { 1 });
    }

    Snapshot {
        devices,
        current_id,
        local_ip: v
            .get("local_address")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        local_device_id: v
            .get("deviceIdCodeData")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
    }
}

// ───────────────────────── O+Connect.exe 定位 ─────────────────────────

#[cfg(windows)]
fn reg_exe() -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(root).join("System32").join("reg.exe")
}

#[cfg(windows)]
fn decode_console(bytes: &[u8]) -> String {
    let n = bytes.len();
    if n >= 16 {
        let zeros_odd = bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
        if zeros_odd * 2 >= n / 2 {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return String::from_utf16_lossy(&units);
        }
    }
    String::from_utf8_lossy(bytes).to_string()
}

fn extract_exe(s: &str) -> Option<String> {
    if let Some(a) = s.find('"') {
        if let Some(b) = s[a + 1..].find('"') {
            let cand = &s[a + 1..a + 1 + b];
            if cand.to_ascii_lowercase().ends_with(".exe") {
                return Some(cand.to_string());
            }
        }
    }
    for tok in s.split_whitespace() {
        let t = tok.trim_matches('"');
        if t.to_ascii_lowercase().ends_with(".exe") {
            return Some(t.to_string());
        }
    }
    None
}

#[cfg(windows)]
pub fn registered_command() -> Option<String> {
    const KEYS: [&str; 3] = [
        SHARE_MENU_KEY,
        r"HKLM\Software\Classes\*\shell\OppoConnectShare\shell\ShareToDevice\command",
        r"HKCR\*\shell\OppoConnectShare\shell\ShareToDevice\command",
    ];
    for key in KEYS {
        let Ok(out) = Command::new(reg_exe())
            .args(["query", key, "/ve"])
            .creation_flags(NO_WINDOW)
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = decode_console(&out.stdout);
        if let Some(idx) = text.find("REG_SZ") {
            let val = text[idx + "REG_SZ".len()..].trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

#[cfg(not(windows))]
pub fn registered_command() -> Option<String> {
    None
}

pub fn exe_from_registry() -> Option<PathBuf> {
    let cmd = registered_command()?;
    let exe = extract_exe(&cmd)?;
    let p = PathBuf::from(exe);
    p.is_file().then_some(p)
}

fn probe(p: &str) -> Option<PathBuf> {
    let pb = PathBuf::from(p);
    pb.is_file().then_some(pb)
}

fn search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for env in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(v) = std::env::var(env) {
            roots.push(PathBuf::from(v));
        }
    }
    roots
}

fn shallow_find(dir: &Path, depth: u8) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case("O+Connect.exe") {
                    return Some(p);
                }
            }
        } else if depth > 0 && p.is_dir() {
            if let Some(f) = shallow_find(&p, depth - 1) {
                return Some(f);
            }
        }
    }
    None
}

#[cfg(windows)]
fn exe_from_uninstall_registry() -> Option<PathBuf> {
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::System::Registry::{
            RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
            HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
        },
    };
    let read_sz = |hkey: HKEY, sub: &[u16], val: &str| -> Option<String> {
        let vw: Vec<u16> = val.encode_utf16().chain(Some(0)).collect();
        let mut buf = [0u16; 1024];
        let mut sz = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                hkey,
                PCWSTR(sub.as_ptr()),
                PCWSTR(vw.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut sz),
            )
            .ok()
            .ok()?;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    };
    for (root, base) in [
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ] {
        let bw: Vec<u16> = base.encode_utf16().chain(Some(0)).collect();
        let mut parent = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(bw.as_ptr()), 0, KEY_READ, &mut parent) }.is_err() {
            continue;
        }
        let mut idx = 0u32;
        loop {
            let mut nb = [0u16; 256];
            let mut nlen = nb.len() as u32;
            if unsafe { RegEnumKeyExW(parent, idx, PWSTR(nb.as_mut_ptr()), &mut nlen, None, PWSTR::null(), None, None) }.is_err() {
                break;
            }
            idx += 1;
            let sub = String::from_utf16_lossy(&nb[..nlen as usize]);
            let sub_w: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
            let disp = read_sz(parent, &sub_w, "DisplayName").unwrap_or_default().to_lowercase();
            let sub_low = sub.to_lowercase();
            let matches_oppo = disp.contains("o+connect")
                || disp.contains("oppo connect")
                || disp.contains("oppo 互联")
                || disp.contains("o+互联")
                || sub_low.contains("o+connect")
                || sub_low.contains("oppo connect");
            if !matches_oppo {
                continue;
            }
            if let Some(loc) = read_sz(parent, &sub_w, "InstallLocation") {
                let p = PathBuf::from(loc.trim().trim_matches('"')).join("O+Connect.exe");
                if p.is_file() {
                    unsafe { let _ = RegCloseKey(parent); }
                    return Some(p);
                }
            }
            for key in ["DisplayIcon", "UninstallString"] {
                if let Some(raw) = read_sz(parent, &sub_w, key) {
                    if let Some(exe) = extract_exe(raw.split(',').next().unwrap_or("")) {
                        let pb = PathBuf::from(&exe);
                        if pb.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("O+Connect.exe")) && pb.is_file() {
                            unsafe { let _ = RegCloseKey(parent); }
                            return Some(pb);
                        }
                        if let Some(dir) = pb.parent() {
                            let cand = dir.join("O+Connect.exe");
                            if cand.is_file() {
                                unsafe { let _ = RegCloseKey(parent); }
                                return Some(cand);
                            }
                        }
                    }
                }
            }
        }
        unsafe { let _ = RegCloseKey(parent); }
    }
    None
}

#[cfg(windows)]
fn running_o_connect_exe() -> Option<PathBuf> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("O+Connect.exe") && entry.th32ProcessID != 0 {
                if let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                    let mut buf = [0u16; 1024];
                    let mut sz = buf.len() as u32;
                    let got = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut sz).is_ok();
                    let _ = CloseHandle(proc);
                    if got && sz > 0 {
                        let pb = PathBuf::from(String::from_utf16_lossy(&buf[..sz as usize]));
                        if pb.is_file() {
                            let _ = CloseHandle(snap);
                            return Some(pb);
                        }
                    }
                }
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    None
}

pub fn locate_exe() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("OPPO_CONNECT_EXE") {
        let trimmed = v.trim();
        if trimmed.eq_ignore_ascii_case("none") || trimmed == "0" {
            return None;
        }
        if let Some(p) = probe(trimmed) {
            return Some(p);
        }
    }
    if let Some(p) = exe_from_registry() {
        return Some(p);
    }
    #[cfg(windows)]
    if let Some(p) = exe_from_uninstall_registry() {
        return Some(p);
    }
    #[cfg(windows)]
    if let Some(p) = running_o_connect_exe() {
        return Some(p);
    }
    for cand in [
        r"C:\Program Files\OPPO Connect\O+Connect.exe",
        r"C:\Program Files\O+Connect\O+Connect.exe",
        r"C:\Program Files\OPPO\O+Connect\O+Connect.exe",
    ] {
        if let Some(p) = probe(cand) {
            return Some(p);
        }
    }
    for root in search_roots() {
        for sub in ["OPPO Connect", "O+Connect", "OPPO", "OppoConnect", "Programs\\O+Connect"] {
            if let Some(p) = shallow_find(&root.join(sub), 2) {
                return Some(p);
            }
        }
    }
    None
}

static INSTALL_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(bool, std::time::Instant)>>> =
    std::sync::OnceLock::new();
static INSTALL_REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn refresh_installed() -> bool {
    let installed = locate_exe().is_some();
    let cache = INSTALL_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut g) = cache.lock() {
        *g = Some((installed, std::time::Instant::now()));
    }
    installed
}

pub fn is_installed() -> bool {
    if let Ok(v) = std::env::var("OPPO_CONNECT_EXE") {
        let trimmed = v.trim();
        if trimmed.eq_ignore_ascii_case("none") || trimmed == "0" {
            return false;
        }
        return probe(trimmed).is_some();
    }
    let cache = INSTALL_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = cache.lock() {
        if let Some((val, at)) = *g {
            if at.elapsed() >= std::time::Duration::from_secs(60)
                && INSTALL_REFRESHING
                    .compare_exchange(
                        false,
                        true,
                        std::sync::atomic::Ordering::AcqRel,
                        std::sync::atomic::Ordering::Acquire,
                    )
                    .is_ok()
            {
                let _ = std::thread::Builder::new()
                    .name("auralsle-oppo-probe".into())
                    .spawn(|| {
                        let _ = refresh_installed();
                        INSTALL_REFRESHING.store(false, std::sync::atomic::Ordering::Release);
                    });
            }
            return val;
        }
    }
    refresh_installed()
}

/// 根据 OPPO 互联安装状态自动开关关联能力：
/// - 首次检测到已安装：自动开启 `mod_oppo_connect_enabled` 及悬浮球/通知镜像；
/// - 未安装：强制关闭并将 `oppo_auto_initialized` 复位（待日后安装时再自动启用）。
pub fn sync_config_for_install_state() -> bool {
    let installed = is_installed();
    let cfg = crate::auralsle_ai_status::config::get();
    if installed {
        if !cfg.oppo_auto_initialized {
            crate::auralsle_ai_status::config::update(|c| {
                if !c.oppo_auto_initialized {
                    c.mod_oppo_connect_enabled = true;
                    c.oppo_drag_transfer_enabled = true;
                    c.oppo_notify_mirror_enabled = true;
                    c.oppo_auto_initialized = true;
                }
            });
        }
    } else if cfg.mod_oppo_connect_enabled || cfg.oppo_auto_initialized {
        crate::auralsle_ai_status::config::update(|c| {
            c.mod_oppo_connect_enabled = false;
            c.oppo_auto_initialized = false;
        });
    }
    installed
}

// ───────────────────────── 日志与连接状态探测 ─────────────────────────

pub fn devicespace_dir() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(PathBuf::from(appdata).join("O+Connect").join("devicespace"))
}

fn newest_with_suffix(dir: &Path, suffix: &str) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name()?.to_string_lossy().to_string();
        if !name.ends_with(suffix) || name.ends_with(".log.1") {
            continue;
        }
        if let Ok(m) = e.metadata() {
            if let Ok(t) = m.modified() {
                if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                    best = Some((t, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conn {
    Connected,
    Reconnecting,
    Disconnected,
}

#[derive(Debug, Clone)]
pub struct LinkStatus {
    pub conn: Conn,
    pub device_name: Option<String>,
    pub device_id: Option<String>,
    pub detail: String,
}

impl Default for LinkStatus {
    fn default() -> Self {
        Self {
            conn: Conn::Disconnected,
            device_name: None,
            device_id: None,
            detail: "未连接".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecentEvent {
    Connected,
    Disconnected,
}

#[cfg(windows)]
fn established_to(host: &str) -> usize {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let ns = PathBuf::from(root).join("System32").join("netstat.exe");
    let Ok(out) = Command::new(ns)
        .arg("-ano")
        .creation_flags(NO_WINDOW)
        .output()
    else {
        return 0;
    };
    let text = decode_console(&out.stdout);
    let needle = format!("{}:", host);
    let mut n = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 4
            && f[0].eq_ignore_ascii_case("TCP")
            && f[3].eq_ignore_ascii_case("ESTABLISHED")
            && f[2].starts_with(&needle)
        {
            n += 1;
        }
    }
    n
}

#[cfg(not(windows))]
fn established_to(_host: &str) -> usize {
    0
}

fn last_conn_event() -> Option<RecentEvent> {
    let dir = devicespace_dir()?;
    let path = newest_with_suffix(&dir, "_main.log")?;
    let mut f = std::fs::File::open(&path).ok()?;
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(64 * 1024);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = String::new();
    f.read_to_string(&mut buf).ok()?;

    for line in buf.lines().rev() {
        if line.contains("event\":\"onDisconnected") || line.contains("callback onDisconnected") {
            return Some(RecentEvent::Disconnected);
        }
        if line.contains("event\":\"onConnected") || line.contains("js onConnect") {
            return Some(RecentEvent::Connected);
        }
    }
    None
}

pub fn probe_link() -> LinkStatus {
    let snap = read_config();
    let dev = snap.current().cloned();
    let device_id = dev
        .as_ref()
        .map(|d| d.device_id.clone())
        .filter(|s| !s.is_empty());
    let device_name = dev
        .as_ref()
        .map(|d| d.device_name.trim().to_string())
        .filter(|s| !s.is_empty());

    let host = dev
        .as_ref()
        .and_then(|d| d.ip.clone())
        .and_then(|ip| ip.rsplit_once(':').map(|(h, _)| h.to_string()))
        .or_else(|| snap.local_ip.clone());

    let links = host.as_deref().map(established_to).unwrap_or(0);
    let evt = last_conn_event();

    let (conn, detail) = if links > 0 && evt != Some(RecentEvent::Disconnected) {
        (
            Conn::Connected,
            match device_name.as_deref() {
                Some(name) => format!("已连接 · {}", name),
                None => "已连接".to_string(),
            },
        )
    } else if links > 0 {
        (Conn::Reconnecting, "重连中".to_string())
    } else {
        (Conn::Disconnected, "未连接".to_string())
    };

    LinkStatus {
        conn,
        device_name,
        device_id,
        detail,
    }
}

/// 异步探测 OPPO 互联设备连接状态（避免在 UI 线程调用 `netstat`）。
pub fn probe_link_async() -> mpsc::Receiver<LinkStatus> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("oppo-connect-probe".into())
        .spawn(move || {
            let _ = tx.send(probe_link());
        });
    rx
}

// ───────────────────────── 进度估算与日志 Tailer ─────────────────────────

fn state_dir() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(PathBuf::from(appdata).join("oppo-connect-bridge"))
}

fn rate_path() -> Option<PathBuf> {
    Some(state_dir()?.join("rate.txt"))
}

fn load_rate_bps() -> f64 {
    rate_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| *v > 50_000.0)
        .unwrap_or(DEFAULT_BPS)
}

fn record_transfer(bytes: u64, secs: f64) {
    if secs <= 0.05 || bytes == 0 {
        return;
    }
    let measured = bytes as f64 / secs;
    if !(50_000.0..=2_000_000_000.0).contains(&measured) {
        return;
    }
    let prev = load_rate_bps();
    let smoothed = prev * 0.6 + measured * 0.4;
    if let Some(dir) = state_dir() {
        let _ = std::fs::create_dir_all(&dir);
        if let Some(p) = rate_path() {
            let _ = std::fs::write(p, format!("{:.0}", smoothed));
        }
    }
}

fn estimate_progress(bytes: u64, elapsed_secs: f64, rate_bps: f64) -> f32 {
    if bytes == 0 || rate_bps <= 0.0 {
        return (elapsed_secs as f32 * 0.25).clamp(0.05, 0.92);
    }
    let eta = (bytes as f64 / rate_bps).max(0.6);
    ((elapsed_secs / eta) as f32).clamp(0.05, 0.95)
}

fn path_bytes(path: &Path, depth: u8) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() && depth < 6 {
        let mut sum = 0u64;
        if let Ok(rd) = std::fs::read_dir(path) {
            for e in rd.flatten() {
                sum = sum.saturating_add(path_bytes(&e.path(), depth + 1));
            }
        }
        return sum;
    }
    0
}

struct OshareTailer {
    path: PathBuf,
    pos: u64,
}

impl OshareTailer {
    fn open() -> Option<Self> {
        let path = devicespace_dir()?.join("oshare").join("ovmsocketlog.log");
        if !path.is_file() {
            return None;
        }
        let pos = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Some(Self { path, pos })
    }

    fn poll_progress(&mut self) -> Option<f32> {
        let mut f = std::fs::File::open(&self.path).ok()?;
        let len = f.metadata().ok()?.len();
        if len < self.pos {
            self.pos = 0;
        }
        f.seek(SeekFrom::Start(self.pos)).ok()?;
        let mut buf = String::new();
        f.read_to_string(&mut buf).ok()?;
        self.pos = f.stream_position().unwrap_or(len);

        let mut latest = None;
        for line in buf.lines() {
            if !line.contains("contractedContent") {
                continue;
            }
            if let (Some(i), Some(j)) = (line.find("\"max\":"), line.find("\"value\":")) {
                let max_s: String = line[i + 6..]
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                let val_s: String = line[j + 8..]
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let (Ok(max), Ok(val)) = (max_s.parse::<u32>(), val_s.parse::<u32>()) {
                    if max > 0 {
                        latest = Some((val.min(max) as f32 / max as f32).clamp(0.0, 0.99));
                    }
                }
            }
        }
        latest
    }
}

// ───────────────────────── 本地 HTTP Bridge（纯后台静默通道） ─────────────────────────

pub fn token_path() -> Option<PathBuf> {
    Some(state_dir()?.join("ga_ws_token.txt"))
}

fn random_token() -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut out = String::with_capacity(64);
    for round in 0..4u64 {
        let mut h = DefaultHasher::new();
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            .hash(&mut h);
        std::process::id().hash(&mut h);
        round.hash(&mut h);
        (&out as *const String as usize).hash(&mut h);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

pub fn load_or_create_token() -> String {
    if let Ok(t) = std::env::var(TOKEN_ENV) {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return t;
        }
    }
    if let Some(p) = token_path() {
        if let Ok(s) = std::fs::read_to_string(&p) {
            let s = s.trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
        let t = random_token();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&p, &t);
        return t;
    }
    random_token()
}

#[cfg(windows)]
pub(crate) fn kill_all_oconnect() {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let tk = PathBuf::from(root).join("System32").join("taskkill.exe");
    let _ = Command::new(tk)
        .args(["/IM", "O+Connect.exe", "/F", "/T"])
        .creation_flags(NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(windows))]
pub(crate) fn kill_all_oconnect() {}

#[cfg(windows)]
fn capture_foreground_window() -> isize {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    unsafe { GetForegroundWindow().0 as isize }
}

#[cfg(not(windows))]
fn capture_foreground_window() -> isize {
    0
}

#[cfg(windows)]
fn collect_oconnect_pids() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("O+Connect.exe") && entry.th32ProcessID != 0 {
                pids.push(entry.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    pids
}

#[cfg(windows)]
fn has_visible_oconnect_window() -> bool {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };
    let pids = collect_oconnect_pids();
    if pids.is_empty() {
        return false;
    }
    struct Check {
        pids: Vec<u32>,
        found: bool,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam.0 as *mut Check);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if st.pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
            st.found = true;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut state = Check { pids, found: false };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut state as *mut Check as isize));
    }
    state.found
}

#[cfg(not(windows))]
fn has_visible_oconnect_window() -> bool {
    false
}

/// 静默抑制 O+Connect.exe 弹出到前台：隐藏其顶层可见窗口，并在其抢占焦点时恢复用户原前台窗口。
#[cfg(windows)]
fn hide_oconnect_windows(restore_fg: isize) {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetForegroundWindow, GetWindowThreadProcessId,
        IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_HIDE,
    };
    let pids = collect_oconnect_pids();
    if pids.is_empty() {
        return;
    }
    struct HideState {
        pids: Vec<u32>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &*(lparam.0 as *const HideState);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if st.pids.contains(&pid) && IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        BOOL(1)
    }
    let st = HideState { pids: pids.clone() };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&st as *const HideState as isize));
        if restore_fg != 0 {
            let fg = GetForegroundWindow();
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            if pids.contains(&fg_pid) {
                let prev = HWND(restore_fg as *mut core::ffi::c_void);
                if IsWindow(prev).as_bool() {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = SetForegroundWindow(prev);
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn hide_oconnect_windows(_restore_fg: isize) {}

fn kill_oconnect_and_wait_brief() {
    kill_all_oconnect();
    #[cfg(windows)]
    {
        let deadline = Instant::now() + Duration::from_millis(3500);
        while Instant::now() < deadline {
            if collect_oconnect_pids().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

fn launch_silent_with_token(exe: &Path, token: &str) -> std::io::Result<()> {
    let mut cmd = Command::new(exe);
    cmd.arg("--openAsHidden")
        .env(TOKEN_ENV, token)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
    cmd.spawn().map(|_| ())
}

fn launch_and_wait_with_token(
    exe: &Path,
    token: &str,
    wait: Duration,
    keep_hidden: bool,
    prev_fg: isize,
) -> Result<(), String> {
    launch_silent_with_token(exe, token).map_err(|e| format!("后台拉起失败: {}", e))?;
    let client = BridgeClient::new(DEFAULT_BASE, token);
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if keep_hidden {
            hide_oconnect_windows(prev_fg);
        }
        if client.health().is_ok() {
            if keep_hidden {
                hide_oconnect_windows(prev_fg);
                // Electron 主窗口偶发在 /health 就绪后延迟显示，短暂看门狗持续压制弹出。
                let _ = std::thread::Builder::new()
                    .name("oppo-hide-guard".into())
                    .spawn(move || {
                        for _ in 0..16 {
                            hide_oconnect_windows(prev_fg);
                            std::thread::sleep(Duration::from_millis(150));
                        }
                    });
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err("OPPO 互联静默通道未在预期时间内就绪".to_string())
}

/// 解析 Windows 注册表右键分享命令模板（如 `"O+Connect.exe" --share "%1"`），
/// 将 `%1`/`%L`/`%V` 替换为目标文件路径，交给已运行的 O+Connect 单实例直接发送，不杀进程不重连。
fn parse_shell_share_command(template: &str, file_path: &Path) -> Option<(PathBuf, Vec<String>)> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in template.trim().chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let exe_str = tokens.first()?.trim().to_string();
    if exe_str.is_empty() {
        return None;
    }
    let file_str = file_path.to_string_lossy();
    let mut replaced = false;
    let mut args = Vec::with_capacity(tokens.len());
    for tok in tokens.into_iter().skip(1) {
        if tok.contains("%1") || tok.contains("%L") || tok.contains("%V") {
            let expanded = tok
                .replace("%1", &file_str)
                .replace("%L", &file_str)
                .replace("%V", &file_str);
            args.push(expanded);
            replaced = true;
        } else {
            args.push(tok);
        }
    }
    if !replaced {
        args.push(file_str.into_owned());
    }
    Some((PathBuf::from(exe_str), args))
}

fn send_via_shell_share(exe: &Path, paths: &[PathBuf]) -> Result<usize, String> {
    let template = registered_command();
    let mut sent = 0usize;
    for (idx, p) in paths.iter().enumerate() {
        let (cmd_exe, cmd_args) = template
            .as_deref()
            .and_then(|tpl| parse_shell_share_command(tpl, p))
            .unwrap_or_else(|| (exe.to_path_buf(), vec![p.to_string_lossy().into_owned()]));
        let mut cmd = Command::new(&cmd_exe);
        cmd.args(&cmd_args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(NO_WINDOW);
        cmd.spawn()
            .map_err(|e| format!("调用 OPPO 互联发送通道失败: {}", e))?;
        sent += 1;
        if idx + 1 < paths.len() {
            std::thread::sleep(Duration::from_millis(160));
        }
    }
    Ok(sent)
}

pub struct BridgeClient {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl BridgeClient {
    pub fn new(base: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            token: token.into(),
            agent: ureq::agent(),
        }
    }

    fn get(&self, path: &str, timeout: Duration) -> Result<serde_json::Value, String> {
        let url = format!("{}{}", self.base, path);
        let resp = self
            .agent
            .get(&url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .timeout(timeout)
            .call();
        match resp {
            Ok(r) => {
                let text = r.into_string().map_err(|e| e.to_string())?;
                serde_json::from_str(&text).map_err(|e| e.to_string())
            }
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                Err(format!("HTTP {} {}", code, body))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn post(
        &self,
        path: &str,
        body: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, String> {
        let url = format!("{}{}", self.base, path);
        let payload = serde_json::to_string(&body).map_err(|e| e.to_string())?;
        let resp = self
            .agent
            .post(&url)
            .set("Authorization", &format!("Bearer {}", self.token))
            .set("Content-Type", "application/json")
            .timeout(timeout)
            .send_string(&payload);
        match resp {
            Ok(r) => {
                let text = r.into_string().map_err(|e| e.to_string())?;
                serde_json::from_str(&text).map_err(|e| e.to_string())
            }
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                Err(format!("HTTP {} {}", code, body))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn health(&self) -> Result<serde_json::Value, String> {
        self.get("/health", Duration::from_millis(1200))
    }

    pub fn transfer_file(
        &self,
        file: &Path,
        device_id: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Result<serde_json::Value, String> {
        let mut body = serde_json::Map::new();
        body.insert(
            "file".into(),
            serde_json::Value::String(file.to_string_lossy().to_string()),
        );
        if let Some(id) = device_id {
            body.insert("deviceId".into(), serde_json::Value::String(id.to_string()));
        }
        if let Some(t) = timeout_ms {
            body.insert("timeoutMs".into(), serde_json::Value::from(t));
        }
        self.post(
            "/transfer-file",
            serde_json::Value::Object(body),
            Duration::from_secs(180),
        )
    }

    pub fn transfer_via_remote_control(
        &self,
        files: &[PathBuf],
        device_id: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let list: Vec<String> = files
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let mut body = serde_json::Map::new();
        body.insert("files".into(), serde_json::Value::from(list));
        if let Some(id) = device_id {
            body.insert("deviceId".into(), serde_json::Value::String(id.to_string()));
        }
        self.post(
            "/transfer-file-via-remote-control",
            serde_json::Value::Object(body),
            Duration::from_secs(180),
        )
    }
}

pub fn filter_paths(paths: &[PathBuf], exe: Option<&Path>) -> (Vec<PathBuf>, usize) {
    let exe_lc = exe.map(|p| p.to_string_lossy().to_ascii_lowercase());
    let mut ok = Vec::new();
    let mut rejected = 0usize;
    let mut seen = Vec::new();

    for p in paths {
        let s = p.to_string_lossy().to_string();
        if s.trim().is_empty() {
            continue;
        }
        let Ok(meta) = std::fs::metadata(p) else {
            rejected += 1;
            continue;
        };
        if !(meta.is_file() || meta.is_dir()) {
            rejected += 1;
            continue;
        }
        let lc = s.to_ascii_lowercase();
        if exe_lc.as_deref() == Some(lc.as_str()) {
            rejected += 1;
            continue;
        }
        if seen.contains(&lc) {
            continue;
        }
        seen.push(lc);
        ok.push(p.clone());
    }
    (ok, rejected)
}

// ───────────────────────── 灵动岛异步静默传输入口 ─────────────────────────

#[derive(Debug, Clone)]
pub enum TransferEvent {
    Progress(f32),
    Done { ok: bool, message: String },
}

fn friendly_bridge_error(raw: &str) -> String {
    if raw.contains("NO_CONNECTED_DEVICE") {
        "手机未连接，请先保持 OPPO 互联在线".to_string()
    } else if raw.contains("UPLOAD_TIMEOUT") || raw.contains("UPLOAD_STALLED") {
        "传输超时或连接中断".to_string()
    } else {
        raw.chars().take(48).collect()
    }
}

/// 异步通过本地静默 HTTP Bridge 发送文件（全程后台静默，不弹出 O+ Connect 窗口），
/// 并实时推送进度 `0.0..=1.0`。
pub fn send_files_async(paths: Vec<PathBuf>) -> mpsc::Receiver<TransferEvent> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("oppo-connect-send".into())
        .spawn(move || {
            let exe = locate_exe();
            let (valid_paths, rejected) = filter_paths(&paths, exe.as_deref());
            if valid_paths.is_empty() {
                let _ = tx.send(TransferEvent::Done {
                    ok: false,
                    message: format!("OPPO 互联：无可用文件（跳过 {} 项）", rejected),
                });
                return;
            }

            let prev_fg = capture_foreground_window();
            let keep_hidden = !has_visible_oconnect_window();
            let token = load_or_create_token();
            let client = BridgeClient::new(DEFAULT_BASE, token.clone());

            let _ = tx.send(TransferEvent::Progress(0.04));

            // 若当前运行的 O+ Connect 未携带我们的 HTTP Bridge token（例如随系统自启）：
            // 直接走右键 shell 命令不仅会把 O+ Connect 拉到前台，还常因注册表键缺失或需手动确认而导致发送失效。
            // 因此统一静默重启/拉起带 --openAsHidden 与 GA_WS_TOKEN 的后台实例，全程压制窗口弹出，通过本地 HTTP Bridge 静默传输。
            let mut cold_started = false;
            if client.health().is_err() {
                let Some(exe_path) = exe else {
                    let _ = tx.send(TransferEvent::Done {
                        ok: false,
                        message: "OPPO 互联发送失败：未找到 O+Connect.exe".to_string(),
                    });
                    return;
                };
                cold_started = true;
                let _ = tx.send(TransferEvent::Progress(0.08));
                #[cfg(windows)]
                let was_running = running_o_connect_exe().is_some();
                #[cfg(not(windows))]
                let was_running = false;
                if was_running {
                    kill_oconnect_and_wait_brief();
                }
                if let Err(e) = launch_and_wait_with_token(
                    &exe_path,
                    &token,
                    Duration::from_secs(16),
                    keep_hidden,
                    prev_fg,
                ) {
                    // 仅当目标版本不支持本地 HTTP Bridge 且注册表存在有效右键分享命令时，才降级到 shell share
                    if registered_command().is_some() {
                        let _ = tx.send(TransferEvent::Progress(0.35));
                        match send_via_shell_share(&exe_path, &valid_paths) {
                            Ok(sent_n) => {
                                let _ = tx.send(TransferEvent::Progress(1.0));
                                let _ = tx.send(TransferEvent::Done {
                                    ok: true,
                                    message: format!("已交由 OPPO 互联发送 {} 个文件", sent_n),
                                });
                            }
                            Err(se) => {
                                let _ = tx.send(TransferEvent::Done {
                                    ok: false,
                                    message: format!("OPPO 互联发送失败：{}", se),
                                });
                            }
                        }
                    } else {
                        let _ = tx.send(TransferEvent::Done {
                            ok: false,
                            message: format!("OPPO 互联静默通道未就绪：{}", e),
                        });
                    }
                    return;
                }
                // 给首次启动/静默重启后的手机链路连接缓冲时间，同时压制窗口弹出
                for _ in 0..14 {
                    if keep_hidden {
                        hide_oconnect_windows(prev_fg);
                    }
                    if probe_link().conn == Conn::Connected {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(450));
                }
            }

            let snap = read_config();
            let device = snap.current().cloned();
            let device_id = device
                .as_ref()
                .map(|d| d.device_id.clone())
                .filter(|s| !s.is_empty());
            let device_name = device
                .as_ref()
                .map(|d| d.device_name.trim().to_string())
                .filter(|s| !s.is_empty());
            let target_suffix = device_name
                .as_deref()
                .map(|name| format!("至 {}", name))
                .unwrap_or_default();

            let total_bytes: u64 = valid_paths.iter().map(|p| path_bytes(p, 0)).sum();
            let rate_bps = load_rate_bps();
            let done_flag = Arc::new(AtomicBool::new(false));
            let started = Instant::now();

            // 后台进度汇报线程：优先读取 oshare 日志真实进度，其次平滑按速率估算
            let prog_done = done_flag.clone();
            let prog_tx = tx.clone();
            let _ = std::thread::Builder::new()
                .name("oppo-connect-progress".into())
                .spawn(move || {
                    let mut tailer = OshareTailer::open();
                    let mut best = 0.06_f32;
                    while !prog_done.load(Ordering::Relaxed) {
                        let log_p = tailer.as_mut().and_then(|t| t.poll_progress());
                        let est_p = estimate_progress(
                            total_bytes,
                            started.elapsed().as_secs_f64(),
                            rate_bps,
                        );
                        best = best.max(log_p.unwrap_or(est_p)).clamp(0.06, 0.96);
                        let _ = prog_tx.send(TransferEvent::Progress(best));
                        std::thread::sleep(Duration::from_millis(70));
                    }
                });

            let has_dir = valid_paths.iter().any(|p| p.is_dir());
            let mut last_err: Option<String> = None;
            let mut resp_dev_name: Option<String> = None;
            let mut sent_ok = 0usize;
            let max_attempts = if cold_started { 5usize } else { 2usize };

            if has_dir {
                let mut cur_dev = device_id.as_deref();
                for attempt in 0..max_attempts {
                    if keep_hidden {
                        hide_oconnect_windows(prev_fg);
                    }
                    match client.transfer_via_remote_control(&valid_paths, cur_dev) {
                        Ok(val) if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) => {
                            sent_ok = valid_paths.len();
                            last_err = None;
                            break;
                        }
                        Ok(val) => {
                            let msg = val
                                .get("error")
                                .or_else(|| val.get("message"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("传输被拒绝");
                            let retryable = msg.contains("NO_CONNECTED_DEVICE")
                                || (cur_dev.is_some() && attempt == 0);
                            if retryable && attempt + 1 < max_attempts {
                                if !msg.contains("NO_CONNECTED_DEVICE") {
                                    cur_dev = None;
                                }
                                std::thread::sleep(Duration::from_millis(1100));
                                continue;
                            }
                            last_err = Some(friendly_bridge_error(msg));
                            break;
                        }
                        Err(e) => {
                            let retryable = e.contains("NO_CONNECTED_DEVICE")
                                || (cold_started && attempt + 1 < max_attempts);
                            if retryable && attempt + 1 < max_attempts {
                                std::thread::sleep(Duration::from_millis(1100));
                                continue;
                            }
                            last_err = Some(friendly_bridge_error(&e));
                            break;
                        }
                    }
                }
            } else {
                for p in &valid_paths {
                    let mut cur_dev = device_id.as_deref();
                    for attempt in 0..max_attempts {
                        if keep_hidden {
                            hide_oconnect_windows(prev_fg);
                        }
                        match client.transfer_file(p, cur_dev, Some(180_000)) {
                            Ok(val) if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) => {
                                sent_ok += 1;
                                if resp_dev_name.is_none() {
                                    resp_dev_name = val
                                        .get("device")
                                        .and_then(|d| d.get("device_name"))
                                        .and_then(|s| s.as_str())
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty());
                                }
                                break;
                            }
                            Ok(val) => {
                                let msg = val
                                    .get("upload")
                                    .and_then(|u| u.get("message"))
                                    .or_else(|| val.get("error"))
                                    .or_else(|| val.get("code"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("传输失败");
                                let retryable = msg.contains("NO_CONNECTED_DEVICE")
                                    || (cur_dev.is_some() && attempt == 0);
                                if retryable && attempt + 1 < max_attempts {
                                    if !msg.contains("NO_CONNECTED_DEVICE") {
                                        cur_dev = None;
                                    }
                                    std::thread::sleep(Duration::from_millis(1100));
                                    continue;
                                }
                                last_err = Some(friendly_bridge_error(msg));
                                break;
                            }
                            Err(e) => {
                                let retryable = e.contains("NO_CONNECTED_DEVICE")
                                    || (cold_started && attempt + 1 < max_attempts);
                                if retryable && attempt + 1 < max_attempts {
                                    std::thread::sleep(Duration::from_millis(1100));
                                    continue;
                                }
                                last_err = Some(friendly_bridge_error(&e));
                                break;
                            }
                        }
                    }
                }
            }

            done_flag.store(true, Ordering::Relaxed);
            if keep_hidden {
                hide_oconnect_windows(prev_fg);
            }
            let elapsed = started.elapsed().as_secs_f64();

            if sent_ok > 0 && last_err.is_none() {
                record_transfer(total_bytes, elapsed);
                let _ = tx.send(TransferEvent::Progress(1.0));
                let dev_sfx = resp_dev_name
                    .as_deref()
                    .map(|n| format!("至 {}", n))
                    .unwrap_or(target_suffix);
                let _ = tx.send(TransferEvent::Done {
                    ok: true,
                    message: format!("OPPO 互联已静默发送 {} 个文件{}", sent_ok, dev_sfx),
                });
            } else if sent_ok > 0 {
                let _ = tx.send(TransferEvent::Progress(1.0));
                let _ = tx.send(TransferEvent::Done {
                    ok: false,
                    message: format!(
                        "OPPO 互联部分发送成功（{}/{}）：{}",
                        sent_ok,
                        valid_paths.len(),
                        last_err.unwrap_or_default()
                    ),
                });
            } else {
                let _ = tx.send(TransferEvent::Done {
                    ok: false,
                    message: format!(
                        "OPPO 互联发送失败：{}",
                        last_err.unwrap_or_else(|| "连接中断".to_string())
                    ),
                });
            }
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oppo_install_env_override_controls_visibility() {
        let dir = std::env::temp_dir().join(format!("auralsle-oppo-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let fake_exe = dir.join("O+Connect.exe");
        std::fs::write(&fake_exe, b"stub").unwrap();
        let prev = std::env::var_os("OPPO_CONNECT_EXE");

        std::env::set_var("OPPO_CONNECT_EXE", "none");
        assert!(!is_installed());
        assert!(locate_exe().is_none());

        std::env::set_var("OPPO_CONNECT_EXE", &fake_exe);
        assert!(is_installed());
        assert_eq!(locate_exe().as_deref(), Some(fake_exe.as_path()));

        match prev {
            Some(v) => std::env::set_var("OPPO_CONNECT_EXE", v),
            None => std::env::remove_var("OPPO_CONNECT_EXE"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
