//! 全局快捷命令面板（Spotlight 风格，默认热键 `Alt+Space`）：
//! 统一中枢检索：本机应用 (.lnk / App Paths)、剪贴板、可复用模板片段、待办、
//! 今日日程与课表、智能场景配置、翻译/代码解释前缀，以及时间戳/HEX-RGB-HSL 色彩/
//! 进制与单位换算微工具，带本地 Frecency 频次权重持久化。

use crate::clipboard::{expand_snippet_template, mask_secret_preview, preview, Snippet};
use crate::translation::chat::TranslationMode;
use chrono::{Local, TimeZone};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherAction {
    CopyText(String),
    Translate { text: String, mode: TranslationMode },
    OpenIslandPage(usize),
    OpenSettingsTab(usize),
    ToggleMicMute,
    ToggleDnd,
    ToggleWirelessPage,
    MascotFeedCookie,
    MascotServeTea,
    MascotSwapAiSide,
    OpenDaozaiHouse,
    ReplaySplash,
    LaunchApp(String),
    PasteClip(String),
    PasteSnippet { title: String, expanded_body: String },
    QuickAddTodo(String),
    ActivateScene(String),
    RunMacro(crate::macro_pipeline::MacroPipeline),
    OpenFleetBoard,
    OpenTimeCapsule,
    PinLatestScreenshot,
    UnlockAllPins,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherItem {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub action: LauncherAction,
    pub score: i32,
    pub swatch: Option<Color32>,
    pub frecency_key: String,
}

impl LauncherItem {
    fn simple(
        title: String,
        subtitle: String,
        badge: &'static str,
        action: LauncherAction,
        score: i32,
        frecency_key: impl Into<String>,
    ) -> Self {
        Self {
            title,
            subtitle,
            badge,
            action,
            score,
            swatch: None,
            frecency_key: frecency_key.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub path: String,
    pub keywords: String,
}

#[derive(Clone, Debug, Default)]
pub struct LauncherContext {
    /// `(raw_text, at, pinned, secret_kind)`
    pub clips: Vec<(String, String, bool, Option<&'static str>)>,
    pub snippets: Vec<Snippet>,
    /// `(text, done, due)`
    pub todos: Vec<(String, bool, Option<String>)>,
    /// `(title, clock_or_at, source_label)`
    pub calendar_items: Vec<(String, String, String)>,
    /// `(id, name, active)`
    pub scenes: Vec<(String, String, bool)>,
    pub apps: Vec<AppEntry>,
}

#[derive(Default)]
struct LauncherState {
    open: bool,
    focus_pending: bool,
    query: String,
    selected: usize,
}

static LAUNCHER: OnceLock<Mutex<LauncherState>> = OnceLock::new();
static APP_INDEX: OnceLock<Mutex<(bool, Vec<AppEntry>)>> = OnceLock::new();
static FRECENCY_MAP: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();

fn state() -> &'static Mutex<LauncherState> {
    LAUNCHER.get_or_init(|| Mutex::new(LauncherState::default()))
}

fn frecency_path() -> PathBuf {
    crate::model::config_dir().join("launcher_frecency.json")
}

fn frecency_store() -> &'static Mutex<HashMap<String, u32>> {
    FRECENCY_MAP.get_or_init(|| {
        let map = std::fs::read(frecency_path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<HashMap<String, u32>>(&raw).ok())
            .unwrap_or_default();
        Mutex::new(map)
    })
}

pub fn frecency_bonus(key: &str) -> i32 {
    if key.is_empty() {
        return 0;
    }
    let count = frecency_store()
        .lock()
        .ok()
        .and_then(|g| g.get(key).copied())
        .unwrap_or(0);
    (count.min(20) * 3) as i32
}

pub fn record_frecency(key: &str) {
    if key.is_empty() {
        return;
    }
    let bytes = {
        let Ok(mut g) = frecency_store().lock() else {
            return;
        };
        let e = g.entry(key.to_string()).or_insert(0);
        *e = e.saturating_add(1);
        serde_json::to_vec(&*g).unwrap_or_default()
    };
    let path = frecency_path();
    if cfg!(test) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = crate::model::atomic_write(&path, &bytes);
    } else {
        std::thread::spawn(move || {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::model::atomic_write(&path, &bytes);
        });
    }
}

pub fn is_open() -> bool {
    state().lock().map(|s| s.open).unwrap_or(false)
}

pub fn toggle() {
    let mut opened = false;
    if let Ok(mut s) = state().lock() {
        s.open = !s.open;
        if s.open {
            s.focus_pending = true;
            s.selected = 0;
            opened = true;
        }
    }
    if opened {
        ensure_app_index_loaded();
    }
}

pub fn open() {
    if let Ok(mut s) = state().lock() {
        s.open = true;
        s.focus_pending = true;
        s.selected = 0;
    }
    ensure_app_index_loaded();
}

pub fn close() {
    if let Ok(mut s) = state().lock() {
        s.open = false;
    }
}

pub fn indexed_apps_snapshot() -> Vec<AppEntry> {
    APP_INDEX
        .get_or_init(|| Mutex::new((false, Vec::new())))
        .lock()
        .map(|g| g.1.clone())
        .unwrap_or_default()
}

pub fn ensure_app_index_loaded() {
    if cfg!(test) {
        return;
    }
    let cache = APP_INDEX.get_or_init(|| Mutex::new((false, Vec::new())));
    {
        let Ok(mut guard) = cache.lock() else {
            return;
        };
        if guard.0 {
            return;
        }
        guard.0 = true;
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-app-index".into())
        .spawn(|| {
            let apps = scan_windows_apps();
            if let Ok(mut guard) = APP_INDEX.get_or_init(|| Mutex::new((true, Vec::new()))).lock() {
                guard.1 = apps;
            }
        });
}

#[cfg(windows)]
fn scan_start_menu_dir(dir: &Path, depth: u8, seen: &mut HashSet<String>, out: &mut Vec<AppEntry>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            scan_start_menu_dir(&path, depth + 1, seen, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "lnk" | "exe" | "appref-ms") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let low = stem.to_ascii_lowercase();
        if low.contains("uninstall") || low.contains("卸载") || seen.contains(&low) {
            continue;
        }
        seen.insert(low.clone());
        let pstr = path.to_string_lossy().to_string();
        out.push(AppEntry {
            name: stem.to_string(),
            path: pstr,
            keywords: low,
        });
    }
}

#[cfg(windows)]
fn scan_windows_apps() -> Vec<AppEntry> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(pd) = std::env::var("ProgramData") {
        let dir = Path::new(&pd).join("Microsoft\\Windows\\Start Menu\\Programs");
        scan_start_menu_dir(&dir, 0, &mut seen, &mut out);
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        let dir = Path::new(&ad).join("Microsoft\\Windows\\Start Menu\\Programs");
        scan_start_menu_dir(&dir, 0, &mut seen, &mut out);
    }

    let read_default_sz = |hkey: HKEY, sub: &[u16]| -> Option<String> {
        let mut buf = [0u16; 512];
        let mut sz = (buf.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                hkey,
                PCWSTR(sub.as_ptr()),
                PCWSTR::null(),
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

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let base: Vec<u16> = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut parent = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(base.as_ptr()), 0, KEY_READ, &mut parent) }.is_err() {
            continue;
        }
        let mut idx = 0u32;
        loop {
            let mut nb = [0u16; 256];
            let mut nlen = nb.len() as u32;
            if unsafe {
                RegEnumKeyExW(
                    parent,
                    idx,
                    PWSTR(nb.as_mut_ptr()),
                    &mut nlen,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                )
            }
            .is_err()
            {
                break;
            }
            idx += 1;
            let sub = String::from_utf16_lossy(&nb[..nlen as usize]);
            let sub_w: Vec<u16> = sub.encode_utf16().chain(Some(0)).collect();
            let Some(exe) = read_default_sz(parent, &sub_w) else {
                continue;
            };
            let clean_exe = exe.trim().trim_matches('"').to_string();
            if clean_exe.is_empty() || !Path::new(&clean_exe).is_file() {
                continue;
            }
            let name = Path::new(&sub)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&sub)
                .to_string();
            let low = name.to_ascii_lowercase();
            if !seen.contains(&low) {
                seen.insert(low.clone());
                out.push(AppEntry {
                    name,
                    path: clean_exe,
                    keywords: format!("{low} {}", sub.to_ascii_lowercase()),
                });
            }
        }
        unsafe {
            let _ = RegCloseKey(parent);
        }
    }

    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

#[cfg(not(windows))]
fn scan_windows_apps() -> Vec<AppEntry> {
    Vec::new()
}

#[cfg(windows)]
pub fn launch_app_path(path: &str) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let target = path.trim();
    if target.is_empty() {
        return Err("应用路径为空".to_string());
    }
    let w_target: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(w_target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err(format!("无法启动应用：{target}"))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn launch_app_path(_path: &str) -> Result<(), String> {
    Err("当前平台不支持启动桌面应用".to_string())
}

/// 递归下降四则与括号数学求值（要求至少包含运算符或括号，避免纯数字输入误触发计算器）。
pub fn eval_math_expr(raw: &str) -> Option<f64> {
    let s: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() || s.len() > 160 {
        return None;
    }
    let bytes = s.as_bytes();
    let has_op_or_paren = bytes
        .iter()
        .any(|b| matches!(b, b'+' | b'-' | b'*' | b'/' | b'%' | b'(' | b')'));
    if !has_op_or_paren {
        return None;
    }
    // 排除 YYYY-MM-DD 格式的日期串误触发减法计算
    if bytes.len() >= 8 && bytes.len() <= 10 && bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-') {
        return None;
    }
    struct Parser<'a> {
        b: &'a [u8],
        pos: usize,
    }
    impl<'a> Parser<'a> {
        fn parse_expr(&mut self) -> Option<f64> {
            let mut val = self.parse_term()?;
            while self.pos < self.b.len() {
                match self.b[self.pos] {
                    b'+' => {
                        self.pos += 1;
                        val += self.parse_term()?;
                    }
                    b'-' => {
                        self.pos += 1;
                        val -= self.parse_term()?;
                    }
                    _ => break,
                }
            }
            Some(val)
        }
        fn parse_term(&mut self) -> Option<f64> {
            let mut val = self.parse_factor()?;
            while self.pos < self.b.len() {
                match self.b[self.pos] {
                    b'*' => {
                        self.pos += 1;
                        val *= self.parse_factor()?;
                    }
                    b'/' => {
                        self.pos += 1;
                        let rhs = self.parse_factor()?;
                        if rhs.abs() < 1e-12 {
                            return None;
                        }
                        val /= rhs;
                    }
                    b'%' => {
                        self.pos += 1;
                        let rhs = self.parse_factor()?;
                        if rhs.abs() < 1e-12 {
                            return None;
                        }
                        val %= rhs;
                    }
                    _ => break,
                }
            }
            Some(val)
        }
        fn parse_factor(&mut self) -> Option<f64> {
            if self.pos >= self.b.len() {
                return None;
            }
            match self.b[self.pos] {
                b'+' => {
                    self.pos += 1;
                    self.parse_factor()
                }
                b'-' => {
                    self.pos += 1;
                    Some(-self.parse_factor()?)
                }
                b'(' => {
                    self.pos += 1;
                    let inner = self.parse_expr()?;
                    if self.pos >= self.b.len() || self.b[self.pos] != b')' {
                        return None;
                    }
                    self.pos += 1;
                    Some(inner)
                }
                _ => self.parse_number(),
            }
        }
        fn parse_number(&mut self) -> Option<f64> {
            let start = self.pos;
            let mut seen_digit = false;
            let mut seen_dot = false;
            while self.pos < self.b.len() {
                let c = self.b[self.pos];
                if c.is_ascii_digit() {
                    seen_digit = true;
                    self.pos += 1;
                } else if c == b'.' && !seen_dot {
                    seen_dot = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !seen_digit {
                return None;
            }
            let num_str = std::str::from_utf8(&self.b[start..self.pos]).ok()?;
            num_str.parse::<f64>().ok()
        }
    }

    let mut p = Parser { b: bytes, pos: 0 };
    let val = p.parse_expr()?;
    if p.pos != bytes.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn format_math_result(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.8}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn parse_color_input(trimmed: &str) -> Option<(u8, u8, u8, u8)> {
    let low = trimmed.to_ascii_lowercase();
    if let Some(hex) = trimmed.strip_prefix('#') {
        if hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some((r, g, b, 255));
        }
        if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = if hex.len() == 8 {
                u8::from_str_radix(&hex[6..8], 16).ok()?
            } else {
                255
            };
            return Some((r, g, b, a));
        }
    }
    if let Some(inner) = low
        .strip_prefix("rgb(")
        .and_then(|s| s.strip_suffix(')'))
        .or_else(|| low.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 || parts.len() == 4 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some((r, g, b, 255));
        }
    }
    None
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d.abs() < 1e-6 {
        return (0, 0, (l * 100.0).round() as u8);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - rf).abs() < 1e-6 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    ((h * 360.0).round() as u16 % 360, (s * 100.0).round() as u8, (l * 100.0).round() as u8)
}

fn build_micro_tools(trimmed: &str, out: &mut Vec<LauncherItem>) {
    if trimmed.is_empty() {
        return;
    }
    let low = trimmed.to_ascii_lowercase();

    // 1. 时间戳 ↔ 日期微工具
    if low == "now" || low == "ts" || low == "time" || low == "时间戳" {
        let now = Local::now();
        let ts = now.timestamp();
        let human = now.format("%Y-%m-%d %H:%M:%S").to_string();
        let mut item = LauncherItem::simple(
            format!("{ts}  ·  {human}"),
            "按回车复制当前 Unix 秒级时间戳".to_string(),
            "时间",
            LauncherAction::CopyText(ts.to_string()),
            192,
            "",
        );
        item.score = 192;
        out.push(item);
    } else if trimmed.len() == 10 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(sec) = trimmed.parse::<i64>() {
            if let Some(dt) = chrono::DateTime::from_timestamp(sec, 0) {
                let local_str = dt.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string();
                let utc_str = dt.to_rfc3339();
                out.push(LauncherItem::simple(
                    local_str.clone(),
                    format!("本地时间 · UTC: {utc_str} · 回车复制"),
                    "时间",
                    LauncherAction::CopyText(local_str),
                    190,
                    "",
                ));
            }
        }
    } else if trimmed.len() == 13 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(ms) = trimmed.parse::<i64>() {
            if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                let local_str = dt.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S%.3f").to_string();
                out.push(LauncherItem::simple(
                    local_str.clone(),
                    "毫秒时间戳转换（本地时间）· 回车复制".to_string(),
                    "时间",
                    LauncherAction::CopyText(local_str),
                    190,
                    "",
                ));
            }
        }
    } else if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M"))
    {
        if let Some(ts) = Local.from_local_datetime(&ndt).single().map(|d| d.timestamp()) {
            out.push(LauncherItem::simple(
                format!("Unix: {ts}"),
                format!("{trimmed} 对应秒级时间戳 · 回车复制"),
                "时间",
                LauncherAction::CopyText(ts.to_string()),
                190,
                "",
            ));
        }
    } else if let Ok(nd) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        if let Some(ndt) = nd.and_hms_opt(0, 0, 0) {
            if let Some(ts) = Local.from_local_datetime(&ndt).single().map(|d| d.timestamp()) {
                out.push(LauncherItem::simple(
                    format!("Unix: {ts}"),
                    format!("{trimmed} 00:00:00 对应时间戳 · 回车复制"),
                    "时间",
                    LauncherAction::CopyText(ts.to_string()),
                    188,
                    "",
                ));
            }
        }
    }

    // 2. 颜色互转 (#RGB / #RRGGBB / rgb(...)) + 色块预览
    if let Some((r, g, b, a)) = parse_color_input(trimmed) {
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        let (h, s, l) = rgb_to_hsl(r, g, b);
        let title = format!("{hex}  ·  rgb({r}, {g}, {b})  ·  hsl({h}°, {s}%, {l}%)");
        let copy_val = if trimmed.starts_with('#') {
            format!("rgb({r}, {g}, {b})")
        } else {
            hex
        };
        out.push(LauncherItem {
            title,
            subtitle: "按回车复制转换后的色值".to_string(),
            badge: "颜色",
            action: LauncherAction::CopyText(copy_val),
            score: 194,
            swatch: Some(Color32::from_rgba_unmultiplied(r, g, b, a)),
            frecency_key: String::new(),
        });
    }

    // 3. 进制互转 (0x / 0b / 0o)
    if let Some(hex_body) = low.strip_prefix("0x") {
        if !hex_body.is_empty() && hex_body.len() <= 16 {
            if let Ok(v) = u64::from_str_radix(hex_body, 16) {
                let title = format!("十进制 {v}  ·  二进制 0b{v:b}");
                out.push(LauncherItem::simple(
                    title,
                    "按回车复制十进制结果".to_string(),
                    "进制",
                    LauncherAction::CopyText(v.to_string()),
                    188,
                    "",
                ));
            }
        }
    } else if let Some(bin_body) = low.strip_prefix("0b") {
        if !bin_body.is_empty() && bin_body.len() <= 64 {
            if let Ok(v) = u64::from_str_radix(bin_body, 2) {
                let title = format!("十进制 {v}  ·  十六进制 0x{v:X}");
                out.push(LauncherItem::simple(
                    title,
                    "按回车复制十进制结果".to_string(),
                    "进制",
                    LauncherAction::CopyText(v.to_string()),
                    188,
                    "",
                ));
            }
        }
    } else if let Some(oct_body) = low.strip_prefix("0o") {
        if !oct_body.is_empty() && oct_body.len() <= 21 {
            if let Ok(v) = u64::from_str_radix(oct_body, 8) {
                let title = format!("十进制 {v}  ·  十六进制 0x{v:X}");
                out.push(LauncherItem::simple(
                    title,
                    "按回车复制十进制结果".to_string(),
                    "进制",
                    LauncherAction::CopyText(v.to_string()),
                    188,
                    "",
                ));
            }
        }
    }

    // 4. 离线单位换算 (<num> [unit])
    let split_idx = low.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'));
    if let Some(idx) = split_idx {
        let num_part = low[..idx].trim();
        let unit_part = low[idx..].trim();
        if !num_part.is_empty() && !unit_part.is_empty() {
            if let Ok(val) = num_part.parse::<f64>() {
                let converted: Option<(String, String)> = match unit_part {
                    "km" => Some((format!("{} mi", format_math_result(val * 0.621371)), format!("{val} 千米 = {:.4} 英里", val * 0.621371))),
                    "mi" => Some((format!("{} km", format_math_result(val / 0.621371)), format!("{val} 英里 = {:.4} 千米", val / 0.621371))),
                    "m" => Some((format!("{} ft", format_math_result(val * 3.28084)), format!("{val} 米 = {:.3} 英尺", val * 3.28084))),
                    "ft" => Some((format!("{} m", format_math_result(val / 3.28084)), format!("{val} 英尺 = {:.3} 米", val / 3.28084))),
                    "cm" => Some((format!("{} in", format_math_result(val / 2.54)), format!("{val} 厘米 = {:.3} 英寸", val / 2.54))),
                    "in" | "inch" => Some((format!("{} cm", format_math_result(val * 2.54)), format!("{val} 英寸 = {:.3} 厘米", val * 2.54))),
                    "kg" => Some((format!("{} lb", format_math_result(val * 2.20462)), format!("{val} 千克 = {:.3} 磅", val * 2.20462))),
                    "lb" => Some((format!("{} kg", format_math_result(val / 2.20462)), format!("{val} 磅 = {:.3} 千克", val / 2.20462))),
                    "g" => Some((format!("{} oz", format_math_result(val / 28.3495)), format!("{val} 克 = {:.3} 盎司", val / 28.3495))),
                    "oz" => Some((format!("{} g", format_math_result(val * 28.3495)), format!("{val} 盎司 = {:.3} 克", val * 28.3495))),
                    "c" => {
                        let f = val * 1.8 + 32.0;
                        Some((format!("{} °F", format_math_result(f)), format!("{val} °C = {f:.2} °F · {:.2} K", val + 273.15)))
                    }
                    "f" => {
                        let c = (val - 32.0) / 1.8;
                        Some((format!("{} °C", format_math_result(c)), format!("{val} °F = {c:.2} °C")))
                    }
                    "gb" => Some((format!("{} MB", format_math_result(val * 1024.0)), format!("{val} GB = {} MB (1024进制)", format_math_result(val * 1024.0)))),
                    "mb" => Some((format!("{} GB", format_math_result(val / 1024.0)), format!("{val} MB = {:.4} GB (1024进制)", val / 1024.0))),
                    "tb" => Some((format!("{} GB", format_math_result(val * 1024.0)), format!("{val} TB = {} GB", format_math_result(val * 1024.0)))),
                    _ => None,
                };
                if let Some((copy_s, desc)) = converted {
                    out.push(LauncherItem::simple(
                        desc,
                        "按回车复制换算结果".to_string(),
                        "换算",
                        LauncherAction::CopyText(copy_s),
                        186,
                        "",
                    ));
                }
            }
        }
    }
}

fn fuzzy_match_score(query_lower: &str, text: &str, keywords: &str) -> Option<i32> {
    if query_lower.is_empty() {
        return Some(10);
    }
    let tl = text.to_ascii_lowercase();
    let kl = keywords.to_ascii_lowercase();
    if tl == query_lower {
        return Some(100);
    }
    if tl.starts_with(query_lower) {
        return Some(85);
    }
    if tl.contains(query_lower) {
        return Some(70);
    }
    if kl.contains(query_lower) {
        return Some(55);
    }
    let mut qi = query_lower.chars().peekable();
    for ch in tl.chars().chain(kl.chars()) {
        if qi.peek().is_some_and(|&q| q == ch) {
            qi.next();
            if qi.peek().is_none() {
                return Some(35);
            }
        }
    }
    None
}

const ISLAND_PAGE_CATALOG: &[(usize, &str, &str)] = &[
    (0, "打开音乐歌词岛", "music lyrics spotify netease qq 音乐 播放"),
    (1, "打开专注番茄钟", "focus pomodoro timer 专注 番茄 计时"),
    (2, "打开饮水与久坐健康", "water health drink 饮水 喝水 久坐"),
    (3, "打开文件置物架", "shelf drop files 置物 暂存 拖拽"),
    (4, "打开待办与课程", "todo task course 待办 清单 课表"),
    (5, "打开邮箱通知页", "mail email otp 邮箱 邮件 验证码"),
    (6, "打开 AI 额度监控", "ai quota claude gemini codex deepseek 额度"),
    (7, "打开今日日程", "calendar schedule event 日程 会议"),
    (8, "打开 AI 工作状态", "agent work status ollama claude 工作"),
    (9, "打开系统性能监控", "sysmon cpu gpu ram network 系统 性能"),
    (10, "打开实时天气岛", "weather forecast 天气 预报"),
    (11, "打开快捷翻译页", "translate dictionary ollama 翻译 代码解释"),
    (12, "打开剪贴板历史", "clipboard copy history 剪贴板 历史"),
    (13, "打开无线外设电量", "wireless bluetooth battery bt 外设 蓝牙 耳机"),
    (14, "打开显示器亮度调节", "brightness monitor display ddc 亮度 显示器"),
    (15, "打开笔记本电池健康", "battery notebook power 笔记本 电池 续航"),
    (16, "打开岛仔互动小屋", "daozai house pet 小屋 岛仔 成就"),
    (17, "打开时光岛时间轴", "time island 倒计时 时光岛"),
];

const SETTINGS_TAB_CATALOG: &[(usize, &str, &str)] = &[
    (0, "设置 › 常规与全局快捷键", "general autostart theme hotkey 常规 开机 主题 快捷键 场景 同步"),
    (10, "设置 › 页面管理与排序", "pages order dock 页面 排序"),
    (1, "设置 › 音乐与歌词", "music lyrics 音乐 歌词"),
    (2, "设置 › 专注与饮水", "focus water 专注 饮水"),
    (4, "设置 › 待办与置物", "todo shelf 待办 置物 模板 剪贴板"),
    (17, "设置 › 岛仔与 AI 伙伴", "mascot claude ollama crab 岛仔 螃蟹 羊驼"),
    (6, "设置 › 通知、邮箱与日程", "notify mail calendar 通知 邮箱 日程"),
    (16, "设置 › 通知历史", "history log 通知历史"),
    (14, "设置 › 课程表", "course schedule 课程表"),
    (11, "设置 › AI 额度与工作态", "ai quota agent claude 额度"),
    (13, "设置 › 系统监控与电池", "sysmon battery 系统监控 电池"),
    (18, "设置 › 天气", "weather 天气"),
    (19, "设置 › 翻译与 Ollama", "translate ollama api 翻译 本地模型"),
    (20, "设置 › 设备与无线外设", "device monitor bluetooth 设备 外设"),
    (21, "设置 › 功能模块开关", "modules toggle 功能 模块"),
    (22, "设置 › 插件集市", "plugins market 插件"),
    (9, "设置 › 关于与备份", "about update backup 关于 更新"),
];

pub fn build_results(query: &str, visible_pages: &[bool; crate::app::BUILTIN_PAGE_COUNT]) -> Vec<LauncherItem> {
    build_results_with_context(query, visible_pages, &LauncherContext::default())
}

pub fn build_results_with_context(
    query: &str,
    visible_pages: &[bool; crate::app::BUILTIN_PAGE_COUNT],
    ctx: &LauncherContext,
) -> Vec<LauncherItem> {
    let trimmed = query.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut out = Vec::new();

    // 1. 专属前缀过滤模式检测
    enum Scope<'a> {
        All,
        Clips(&'a str),
        Todos(&'a str),
        Calendar(&'a str),
        Apps(&'a str),
        Scenes(&'a str),
        Snippets(&'a str),
    }

    if let Some(rest) = trimmed
        .strip_prefix("tr ")
        .or_else(|| trimmed.strip_prefix("TR "))
        .or_else(|| trimmed.strip_prefix("翻译 "))
    {
        let body = rest.trim();
        out.push(LauncherItem::simple(
            if body.is_empty() {
                "输入要翻译的文本并回车…".to_string()
            } else {
                format!("立即翻译：{body}")
            },
            "在灵动岛「翻译」页执行并展示译文".to_string(),
            "翻译",
            LauncherAction::Translate {
                text: body.to_string(),
                mode: TranslationMode::Translate,
            },
            200,
            "cmd:tr",
        ));
        return out;
    }
    if let Some(rest) = trimmed
        .strip_prefix("explain ")
        .or_else(|| trimmed.strip_prefix("EXPLAIN "))
        .or_else(|| trimmed.strip_prefix("解释 "))
    {
        let body = rest.trim();
        out.push(LauncherItem::simple(
            if body.is_empty() {
                "输入要解释的代码或报错并回车…".to_string()
            } else {
                format!("代码/报错解释：{body}")
            },
            "调用本地 Ollama / 大模型分析功能与原因".to_string(),
            "代码解释",
            LauncherAction::Translate {
                text: body.to_string(),
                mode: TranslationMode::ExplainCode,
            },
            200,
            "cmd:explain",
        ));
        return out;
    }
    if let Some(rest) = trimmed
        .strip_prefix("todo +")
        .or_else(|| trimmed.strip_prefix("待办 +"))
        .or_else(|| trimmed.strip_prefix("+todo "))
    {
        let task_text = rest.trim();
        out.push(LauncherItem::simple(
            if task_text.is_empty() {
                "输入新待办标题并回车创建…".to_string()
            } else {
                format!("新建待办：{task_text}")
            },
            "按回车直接写入今日待办清单并保存".to_string(),
            "新建待办",
            LauncherAction::QuickAddTodo(task_text.to_string()),
            210,
            "cmd:quick_todo",
        ));
        return out;
    }

    let scope = if let Some(r) = lower.strip_prefix("cb ").or_else(|| lower.strip_prefix("clip ")).or_else(|| trimmed.strip_prefix("剪贴板 ")) {
        Scope::Clips(r.trim())
    } else if lower == "cb" || lower == "clip" {
        Scope::Clips("")
    } else if let Some(r) = lower.strip_prefix("todo ").or_else(|| trimmed.strip_prefix("待办 ")) {
        Scope::Todos(r.trim())
    } else if lower == "todo" {
        Scope::Todos("")
    } else if let Some(r) = lower.strip_prefix("cal ").or_else(|| trimmed.strip_prefix("日程 ")).or_else(|| trimmed.strip_prefix("课表 ")) {
        Scope::Calendar(r.trim())
    } else if lower == "cal" {
        Scope::Calendar("")
    } else if let Some(r) = lower.strip_prefix("app ").or_else(|| trimmed.strip_prefix("应用 ")) {
        Scope::Apps(r.trim())
    } else if lower == "app" {
        Scope::Apps("")
    } else if let Some(r) = lower.strip_prefix("scene ").or_else(|| trimmed.strip_prefix("场景 ")) {
        Scope::Scenes(r.trim())
    } else if lower == "scene" {
        Scope::Scenes("")
    } else if let Some(r) = lower.strip_prefix("snip ").or_else(|| trimmed.strip_prefix("模板 ")) {
        Scope::Snippets(r.trim())
    } else if lower == "snip" || trimmed == "模板" {
        Scope::Snippets("")
    } else {
        Scope::All
    };

    // 2. 自动微工具 + 数学求值（无前缀时）
    if matches!(scope, Scope::All) {
        build_micro_tools(trimmed, &mut out);
        if let Some(val) = eval_math_expr(trimmed) {
            let formatted = format_math_result(val);
            out.push(LauncherItem::simple(
                format!("= {formatted}"),
                "按回车复制计算结果到剪贴板".to_string(),
                "计算",
                LauncherAction::CopyText(formatted),
                180,
                "",
            ));
        }
    }

    // 3. 本地已安装应用搜索 (`app ` 或全局有查询时)
    if let Scope::Apps(q) = scope {
        for app in &ctx.apps {
            if let Some(sc) = fuzzy_match_score(q, &app.name, &app.keywords) {
                let fkey = format!("app:{}", app.name.to_ascii_lowercase());
                out.push(LauncherItem::simple(
                    app.name.clone(),
                    app.path.clone(),
                    "应用",
                    LauncherAction::LaunchApp(app.path.clone()),
                    sc + 40 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 4. 智能场景检索 (`scene `)
    if let Scope::Scenes(q) = scope {
        for (id, name, active) in &ctx.scenes {
            if let Some(sc) = fuzzy_match_score(q, name, id) {
                let fkey = format!("scene:{id}");
                out.push(LauncherItem::simple(
                    name.clone(),
                    if *active { "当前已激活场景".to_string() } else { "立即切换并保存状态快照".to_string() },
                    if *active { "当前场景" } else { "场景" },
                    LauncherAction::ActivateScene(id.clone()),
                    sc + 40 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 5. 剪贴板检索 (`cb `)
    if let Scope::Clips(q) = scope {
        for (raw, at, pinned, sec) in ctx.clips.iter().take(60) {
            let shown = if let Some(kind) = sec {
                mask_secret_preview(raw, kind)
            } else {
                preview(raw)
            };
            let match_hit = if q.is_empty() {
                Some(12)
            } else if sec.is_some() {
                None
            } else {
                fuzzy_match_score(q, &shown, "")
            };
            if let Some(sc) = match_hit {
                out.push(LauncherItem::simple(
                    shown,
                    format!("{}{} · 回车粘贴", if *pinned { "★ " } else { "" }, at),
                    if sec.is_some() { "密盾" } else { "剪贴板" },
                    LauncherAction::PasteClip(raw.clone()),
                    sc + 40,
                    "",
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 6. 模板片段检索 (`snip `)
    if let Scope::Snippets(q) = scope {
        let now = Local::now();
        for snip in &ctx.snippets {
            if let Some(sc) = fuzzy_match_score(q, &snip.title, &format!("{} {}", snip.trigger, snip.body)) {
                let expanded = expand_snippet_template(&snip.body, now);
                let fkey = format!("snip:{}", snip.id);
                out.push(LauncherItem::simple(
                    format!("{} ({})", snip.title, snip.trigger),
                    preview(&expanded),
                    "模板",
                    LauncherAction::PasteSnippet {
                        title: snip.title.clone(),
                        expanded_body: expanded,
                    },
                    sc + 45 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 7. 待办检索 (`todo `)
    if let Scope::Todos(q) = scope {
        for (text, done, due) in &ctx.todos {
            if let Some(sc) = fuzzy_match_score(q, text, due.as_deref().unwrap_or("")) {
                let mut sub = if *done { "已完成".to_string() } else { "待办".to_string() };
                if let Some(d) = due {
                    sub.push_str(&format!(" · 截止 {d}"));
                }
                out.push(LauncherItem::simple(
                    text.clone(),
                    sub,
                    "待办",
                    LauncherAction::OpenIslandPage(4),
                    sc + 40,
                    "page:4",
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 8. 日程与课表检索 (`cal `)
    if let Scope::Calendar(q) = scope {
        for (title, when, src) in &ctx.calendar_items {
            if let Some(sc) = fuzzy_match_score(q, title, &format!("{when} {src}")) {
                out.push(LauncherItem::simple(
                    title.clone(),
                    format!("{when} · {src}"),
                    "日程",
                    LauncherAction::OpenIslandPage(7),
                    sc + 40,
                    "page:7",
                ));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score));
        out.truncate(12);
        return out;
    }

    // 9. 无前缀统一融合检索：系统动作 + 应用 + 场景 + 模板 + 待办 + 日程 + 剪贴板 + 岛页 + 设置页
    let quick_actions: &[(&str, &str, &str, &'static str, LauncherAction, &'static str)] = &[
        ("静音 / 取消静音麦克风", "一键切换系统默认录音麦克风静音状态", "mic mute audio privacy 麦克风 静音", "音频", LauncherAction::ToggleMicMute, "act:mic"),
        ("切换灵屿勿扰模式 (DND)", "静默通知弹窗、提示音与主动搭话气泡", "dnd quiet disturb 勿扰 免打扰 静默", "系统", LauncherAction::ToggleDnd, "act:dnd"),
        ("查看无线外设电量", "跳至灵动岛蓝牙耳机/键鼠电量页面", "bt wireless bluetooth device battery 外设 蓝牙 电量", "外设", LauncherAction::ToggleWirelessPage, "act:bt"),
        ("给岛仔喂块饼干", "触发开心咀嚼动画与 AI 搭档分享彩蛋", "feed cookie snack pet 饼干 投喂 岛仔", "互动", LauncherAction::MascotFeedCookie, "act:cookie"),
        ("给岛仔递一杯暖茶", "触发暖呼呼歇口气喝茶互动动画", "tea warm rest drink 茶 休息 岛仔", "互动", LauncherAction::MascotServeTea, "act:tea"),
        ("切换 Ollama / AI 仔停靠侧", "让 AI 搭档平缓漫步走到主岛另一侧", "swap ai side ollama claude 换侧 走位 停靠", "互动", LauncherAction::MascotSwapAiSide, "act:aiside"),
        ("打开岛仔互动小屋", "独立窗口查看每日亲密度、陪伴天数与装扮道具", "house pet wardrobe 小屋 装扮", "岛仔", LauncherAction::OpenDaozaiHouse, "act:house"),
        ("打开局域网快传 / 手机扫码", "PC 与手机双向文件互传、二维码快连与剪贴板同步", "lan share qr phone transfer 局域网 快传 手机 扫码", "快传", LauncherAction::OpenIslandPage(crate::app::LAN_SHARE_PAGE), "act:lan"),
        ("打开 AI 编队黑板", "实时甘特进度条、跨 AI 撞文件红灯预警与内联审批", "ai fleet board squad conflict 编队 黑板 冲突", "AI", LauncherAction::OpenFleetBoard, "act:fleet"),
        ("打开今日时光胶囊", "生成桌面人生小票与日终胶片并导出高清 PNG", "capsule poster receipt 时光 胶囊 胶片 日报", "胶囊", LauncherAction::OpenTimeCapsule, "act:capsule"),
        ("将最新剪贴板图片设为悬浮钉图", "支持扫码解二维码、OCR 转 CSV 表格与一键丢给 AI", "pin screenshot qr ocr 钉图 扫码 表格", "工具", LauncherAction::PinLatestScreenshot, "act:pin"),
        ("解锁全部悬浮钉图穿透", "解除所有置顶钉图的鼠标穿透，恢复拖动与关闭", "pin unlock 钉图 解锁 穿透", "工具", LauncherAction::UnlockAllPins, "act:pin-unlock"),
        ("重播灵屿开屏动画", "重新欣赏 DotIsle 光学折射手写体开屏仪式", "splash intro replay 开屏 动画", "外观", LauncherAction::ReplaySplash, "act:splash"),
    ];

    if !lower.is_empty() {
        if let Some(m) = crate::macro_pipeline::parse_natural_language_macro(query) {
            let summary: String = m.steps.iter().map(|s| s.summary()).collect::<Vec<_>>().join(" → ");
            out.push(LauncherItem::simple(
                format!("宏流水线：{}", m.name),
                summary,
                "宏",
                LauncherAction::RunMacro(m),
                96,
                "act:macro",
            ));
        }
    } else {
        for m in crate::macro_pipeline::builtin_macros().into_iter().take(2) {
            let summary: String = m.steps.iter().map(|s| s.summary()).collect::<Vec<_>>().join(" → ");
            out.push(LauncherItem::simple(
                format!("宏：{}", m.name),
                summary,
                "宏",
                LauncherAction::RunMacro(m),
                12,
                "act:macro",
            ));
        }
    }

    for &(title, sub, kw, badge, ref act, fkey) in quick_actions {
        if let Some(score) = fuzzy_match_score(&lower, title, kw) {
            out.push(LauncherItem::simple(
                title.to_string(),
                sub.to_string(),
                badge,
                act.clone(),
                score + 6 + frecency_bonus(fkey),
                fkey,
            ));
        }
    }

    if !lower.is_empty() {
        for app in &ctx.apps {
            if let Some(sc) = fuzzy_match_score(&lower, &app.name, &app.keywords) {
                let fkey = format!("app:{}", app.name.to_ascii_lowercase());
                out.push(LauncherItem::simple(
                    app.name.clone(),
                    format!("启动桌面应用 · {}", app.path),
                    "应用",
                    LauncherAction::LaunchApp(app.path.clone()),
                    sc + 8 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        for (id, name, active) in &ctx.scenes {
            if let Some(sc) = fuzzy_match_score(&lower, name, id) {
                let fkey = format!("scene:{id}");
                out.push(LauncherItem::simple(
                    format!("切换场景：{name}"),
                    if *active { "当前已激活" } else { "一键切换灵屿场景模式" }.to_string(),
                    "场景",
                    LauncherAction::ActivateScene(id.clone()),
                    sc + 4 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        let now = Local::now();
        for snip in &ctx.snippets {
            if let Some(sc) = fuzzy_match_score(&lower, &snip.title, &format!("{} {}", snip.trigger, snip.body)) {
                let expanded = expand_snippet_template(&snip.body, now);
                let fkey = format!("snip:{}", snip.id);
                out.push(LauncherItem::simple(
                    format!("{} ({})", snip.title, snip.trigger),
                    preview(&expanded),
                    "模板",
                    LauncherAction::PasteSnippet {
                        title: snip.title.clone(),
                        expanded_body: expanded,
                    },
                    sc + 5 + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
        for (text, done, due) in ctx.todos.iter().take(30) {
            if let Some(sc) = fuzzy_match_score(&lower, text, due.as_deref().unwrap_or("")) {
                out.push(LauncherItem::simple(
                    text.clone(),
                    if *done { "已完成待办 · 点击打开待办页" } else { "进行中待办 · 点击打开待办页" }.to_string(),
                    "待办",
                    LauncherAction::OpenIslandPage(4),
                    sc + 2,
                    "page:4",
                ));
            }
        }
        for (title, when, src) in ctx.calendar_items.iter().take(20) {
            if let Some(sc) = fuzzy_match_score(&lower, title, &format!("{when} {src}")) {
                out.push(LauncherItem::simple(
                    title.clone(),
                    format!("{when} · {src}"),
                    "日程",
                    LauncherAction::OpenIslandPage(7),
                    sc + 2,
                    "page:7",
                ));
            }
        }
        for (raw, at, _, sec) in ctx.clips.iter().take(25) {
            if sec.is_some() {
                continue;
            }
            let one = preview(raw);
            if let Some(sc) = fuzzy_match_score(&lower, &one, "") {
                out.push(LauncherItem::simple(
                    one,
                    format!("剪贴板 ({at}) · 回车粘贴"),
                    "剪贴板",
                    LauncherAction::PasteClip(raw.clone()),
                    sc,
                    "",
                ));
            }
        }
    }

    for &(page_idx, title, kw) in ISLAND_PAGE_CATALOG {
        let vis = visible_pages.get(page_idx).copied().unwrap_or(true);
        if !vis && lower.is_empty() {
            continue;
        }
        if let Some(score) = fuzzy_match_score(&lower, title, kw) {
            let fkey = format!("page:{page_idx}");
            out.push(LauncherItem::simple(
                title.to_string(),
                if vis {
                    "展开灵动岛并跳转到该页面".to_string()
                } else {
                    "切换并查看该岛内页面".to_string()
                },
                "岛页",
                LauncherAction::OpenIslandPage(page_idx),
                if vis { score + 3 } else { score - 8 } + frecency_bonus(&fkey),
                fkey,
            ));
        }
    }

    if !lower.is_empty() {
        for &(tab_idx, title, kw) in SETTINGS_TAB_CATALOG {
            if let Some(score) = fuzzy_match_score(&lower, title, kw) {
                let fkey = format!("set:{tab_idx}");
                out.push(LauncherItem::simple(
                    title.to_string(),
                    "打开设置窗口并定位到该页面".to_string(),
                    "设置",
                    LauncherAction::OpenSettingsTab(tab_idx),
                    score + frecency_bonus(&fkey),
                    fkey,
                ));
            }
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score));
    out.truncate(12);
    out
}

pub fn draw_window(
    ctx: &egui::Context,
    dark: bool,
    visible_pages: &[bool; crate::app::BUILTIN_PAGE_COUNT],
) -> Option<LauncherAction> {
    draw_window_with_context(ctx, dark, visible_pages, &LauncherContext::default())
}

const SCOPE_PILLS: &[(&str, &str)] = &[
    ("全部", ""),
    ("应用", "app "),
    ("剪贴板", "cb "),
    ("模板", "snip "),
    ("待办", "todo "),
    ("日程", "cal "),
    ("场景", "scene "),
    ("翻译", "tr "),
];

fn active_scope_index(query: &str) -> usize {
    let trimmed = query.trim_start();
    let low = trimmed.to_ascii_lowercase();
    if low == "app" || low.starts_with("app ") || trimmed == "应用" || trimmed.starts_with("应用 ") {
        1
    } else if low == "cb"
        || low.starts_with("cb ")
        || low == "clip"
        || low.starts_with("clip ")
        || trimmed == "剪贴板"
        || trimmed.starts_with("剪贴板 ")
    {
        2
    } else if low == "snip" || low.starts_with("snip ") || trimmed == "模板" || trimmed.starts_with("模板 ") {
        3
    } else if low == "todo"
        || low.starts_with("todo ")
        || low.starts_with("+todo ")
        || trimmed == "待办"
        || trimmed.starts_with("待办 ")
    {
        4
    } else if low == "cal"
        || low.starts_with("cal ")
        || trimmed == "日程"
        || trimmed.starts_with("日程 ")
        || trimmed == "课表"
        || trimmed.starts_with("课表 ")
    {
        5
    } else if low == "scene" || low.starts_with("scene ") || trimmed == "场景" || trimmed.starts_with("场景 ") {
        6
    } else if low == "tr"
        || low.starts_with("tr ")
        || low == "explain"
        || low.starts_with("explain ")
        || trimmed == "翻译"
        || trimmed.starts_with("翻译 ")
        || trimmed == "解释"
        || trimmed.starts_with("解释 ")
    {
        7
    } else {
        0
    }
}

fn strip_known_scope_prefix(query: &str) -> &str {
    let trimmed = query.trim_start();
    let low = trimmed.to_ascii_lowercase();
    const ASCII_SPACE_PREFIXES: &[&str] = &[
        "explain ",
        "+todo ",
        "scene ",
        "snip ",
        "clip ",
        "todo ",
        "app ",
        "cal ",
        "cb ",
        "tr ",
    ];
    for p in ASCII_SPACE_PREFIXES {
        if low.starts_with(p) {
            return &trimmed[p.len()..];
        }
    }
    const CJK_SPACE_PREFIXES: &[&str] = &[
        "剪贴板 ",
        "应用 ",
        "模板 ",
        "待办 ",
        "日程 ",
        "课表 ",
        "场景 ",
        "翻译 ",
        "解释 ",
    ];
    for p in CJK_SPACE_PREFIXES {
        if let Some(rest) = trimmed.strip_prefix(p) {
            return rest;
        }
    }
    const BARE_TOKENS: &[&str] = &[
        "app", "cb", "clip", "snip", "todo", "cal", "scene", "tr", "explain", "应用", "剪贴板", "模板", "待办",
        "日程", "课表", "场景", "翻译", "解释",
    ];
    if BARE_TOKENS.iter().any(|&tok| low == tok || trimmed == tok) {
        return "";
    }
    trimmed
}

fn apply_scope_prefix(query: &str, prefix: &str) -> String {
    let rest = strip_known_scope_prefix(query).trim_start();
    if prefix.is_empty() {
        rest.to_string()
    } else if rest.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}{rest}")
    }
}

fn badge_palette(badge: &str, accent: Color32, dark: bool) -> (Color32, Color32, Color32) {
    let tint = match badge {
        "音频" | "外设" | "系统" => Color32::from_rgb(96, 165, 250),
        "互动" | "岛仔" | "外观" => Color32::from_rgb(245, 158, 11),
        "应用" | "设置" | "岛页" => accent,
        "剪贴板" | "模板" | "密盾" => Color32::from_rgb(167, 139, 250),
        "待办" | "新建待办" | "日程" | "场景" | "当前场景" => Color32::from_rgb(52, 211, 153),
        "翻译" | "代码解释" | "计算" | "时间" | "颜色" | "进制" | "换算" => Color32::from_rgb(56, 189, 248),
        _ => Color32::from_rgb(148, 163, 184),
    };
    if dark {
        (
            crate::paint::mix(Color32::from_rgb(0x2B, 0x2C, 0x31), tint, 0.18),
            crate::paint::mix(Color32::from_rgb(0x3B, 0x3D, 0x45), tint, 0.30),
            crate::paint::mix(tint, Color32::WHITE, 0.45),
        )
    } else {
        (
            crate::paint::mix(Color32::WHITE, tint, 0.13),
            crate::paint::mix(Color32::from_rgb(0xD8, 0xDD, 0xE8), tint, 0.30),
            crate::paint::mix(tint, Color32::from_rgb(18, 22, 30), 0.32),
        )
    }
}

fn action_hint_label(action: &LauncherAction) -> &'static str {
    match action {
        LauncherAction::CopyText(_) => "复制",
        LauncherAction::Translate { .. } => "翻译",
        LauncherAction::OpenIslandPage(_) | LauncherAction::OpenSettingsTab(_) | LauncherAction::OpenDaozaiHouse => {
            "打开"
        }
        LauncherAction::LaunchApp(_) => "启动",
        LauncherAction::PasteClip(_) => "粘贴",
        LauncherAction::PasteSnippet { .. } => "插入",
        LauncherAction::QuickAddTodo(_) => "新建",
        LauncherAction::ActivateScene(_) | LauncherAction::ToggleMicMute | LauncherAction::ToggleDnd | LauncherAction::MascotSwapAiSide => {
            "切换"
        }
        LauncherAction::ToggleWirelessPage
        | LauncherAction::MascotFeedCookie
        | LauncherAction::MascotServeTea
        | LauncherAction::ReplaySplash
        | LauncherAction::RunMacro(_)
        | LauncherAction::OpenFleetBoard
        | LauncherAction::OpenTimeCapsule
        | LauncherAction::PinLatestScreenshot
        | LauncherAction::UnlockAllPins => {
            "执行"
        }
    }
}

fn item_title_needs_verbatim(action: &LauncherAction) -> bool {
    matches!(
        action,
        LauncherAction::LaunchApp(_)
            | LauncherAction::PasteClip(_)
            | LauncherAction::PasteSnippet { .. }
            | LauncherAction::CopyText(_)
    )
}

fn draw_search_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let lens_c = egui::pos2(center.x - 1.5, center.y - 1.5);
    painter.circle_stroke(lens_c, 5.0, Stroke::new(1.5_f32, color));
    painter.line_segment(
        [egui::pos2(lens_c.x + 3.5, lens_c.y + 3.5), egui::pos2(lens_c.x + 7.2, lens_c.y + 7.2)],
        Stroke::new(1.6_f32, color),
    );
}

fn draw_keycap(painter: &egui::Painter, rect: egui::Rect, text: &str, dark: bool) -> (Color32, Color32) {
    let (fill, border, fg) = if dark {
        (
            Color32::from_rgb(0x32, 0x33, 0x3A),
            Color32::from_rgb(0x45, 0x47, 0x51),
            Color32::from_rgb(0xB5, 0xBB, 0xC8),
        )
    } else {
        (
            Color32::from_rgb(0xEE, 0xF0, 0xF6),
            Color32::from_rgb(0xD5, 0xDA, 0xE4),
            Color32::from_rgb(0x5C, 0x64, 0x75),
        )
    };
    painter.rect_filled(rect, 5.0, fill);
    painter.rect_stroke(rect, 5.0, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        crate::theme::font(9.2, crate::theme::W::Semibold),
        fg,
    );
    (fill, fg)
}

fn paint_clipped_singleline(
    painter: &egui::Painter,
    pos: egui::Pos2,
    clip: egui::Rect,
    text: String,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
) {
    let mut job = egui::text::LayoutJob::simple(text, font, color, max_w.max(24.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    painter.with_clip_rect(clip).galley(pos, galley, color);
}

/// 绘制全局居中 Always-On-Top Spotlight 统一检索命令面板，若用户触发某条操作则返回对应 `LauncherAction`。
pub fn draw_window_with_context(
    ctx: &egui::Context,
    dark: bool,
    visible_pages: &[bool; crate::app::BUILTIN_PAGE_COUNT],
    lctx: &LauncherContext,
) -> Option<LauncherAction> {
    if cfg!(test) {
        return None;
    }
    let (open_now, focus_now, mut query, mut selected) = {
        let Ok(mut s) = state().lock() else {
            return None;
        };
        if !s.open {
            return None;
        }
        let focus = std::mem::take(&mut s.focus_pending);
        (s.open, focus, s.query.clone(), s.selected)
    };
    if !open_now {
        return None;
    }

    let items = build_results_with_context(&query, visible_pages, lctx);
    if !items.is_empty() {
        selected = selected.min(items.len() - 1);
    } else {
        selected = 0;
    }

    let pal = crate::theme::IslandSurfacePalette::for_dark(dark);
    let accent = crate::auralsle_ai_status::plugins::active_accent_color();
    let (
        win_bg,
        win_border,
        top_highlight,
        search_bg,
        search_border,
        pill_idle,
        pill_hover,
        row_hover,
        row_sel_bg,
        row_sel_border,
        divider_col,
        text_primary,
        text_secondary,
        text_muted,
    ) = if dark {
        (
            Color32::from_rgb(0x22, 0x22, 0x24),
            Color32::from_rgb(0x38, 0x3A, 0x42),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
            Color32::from_rgb(0x2B, 0x2C, 0x30),
            Color32::from_rgb(0x3C, 0x3E, 0x46),
            Color32::from_rgb(0x2B, 0x2C, 0x32),
            Color32::from_rgb(0x34, 0x36, 0x3E),
            Color32::from_rgb(0x2B, 0x2C, 0x32),
            crate::paint::mix(Color32::from_rgb(0x2E, 0x30, 0x36), accent, 0.10),
            crate::paint::mix(Color32::from_rgb(0x3E, 0x41, 0x4B), accent, 0.34),
            Color32::from_rgb(0x30, 0x32, 0x38),
            Color32::from_rgb(0xF3, 0xF5, 0xFA),
            Color32::from_rgb(0xC2, 0xC8, 0xD6),
            Color32::from_rgb(0x88, 0x8F, 0x9E),
        )
    } else {
        (
            Color32::from_rgb(0xF5, 0xF6, 0xFA),
            Color32::from_rgb(0xD6, 0xDA, 0xE4),
            Color32::from_rgba_unmultiplied(255, 255, 255, 180),
            Color32::WHITE,
            Color32::from_rgb(0xDC, 0xE0, 0xE8),
            Color32::from_rgb(0xEA, 0xED, 0xF5),
            Color32::from_rgb(0xDF, 0xE4, 0xF0),
            Color32::from_rgb(0xEC, 0xEF, 0xF6),
            crate::paint::mix(Color32::WHITE, accent, 0.08),
            crate::paint::mix(Color32::from_rgb(0xD6, 0xDC, 0xE8), accent, 0.38),
            Color32::from_rgb(0xE2, 0xE5, 0xEE),
            pal.text_primary,
            pal.text_secondary,
            pal.text_muted,
        )
    };

    let row_h = 48.0_f32;
    let list_h = if items.is_empty() {
        104.0
    } else {
        items.len().min(7) as f32 * row_h
    };
    let body_h = (130.0 + list_h).clamp(228.0, 508.0);
    let vp_size = Vec2::new(600.0, body_h);

    let mut chosen: Option<(LauncherAction, String)> = None;
    let mut should_close = false;
    let mut down_pressed = false;
    let mut up_pressed = false;
    let mut enter_pressed = false;
    let mut tab_forward = false;
    let mut tab_backward = false;
    let mut refocus_input = focus_now;

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("auralsle-spotlight-launcher"),
        egui::ViewportBuilder::default()
            .with_title(crate::locale::tx("灵屿统一命令中心"))
            .with_inner_size(vp_size)
            .with_min_inner_size([520.0, 180.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(),
        |vctx, _| {
            vctx.style_mut(|st| {
                st.visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
                st.visuals.override_text_color = Some(text_primary);
                st.visuals.selection.bg_fill = accent.gamma_multiply(0.32);
                st.visuals.selection.stroke = Stroke::new(1.0_f32, accent);
                st.spacing.scroll.floating = true;
                st.spacing.scroll.bar_width = 4.0;
                st.spacing.scroll.floating_width = 4.0;
                st.spacing.scroll.bar_outer_margin = 2.0;
                st.spacing.scroll.bar_inner_margin = 4.0;
            });

            if focus_now {
                vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }

            let pointer_moved = vctx.input(|i| i.pointer.delta().length_sq() > 0.25);
            vctx.input_mut(|i| {
                if i.viewport().close_requested() || i.key_pressed(egui::Key::Escape) {
                    should_close = true;
                }
                down_pressed = i.key_pressed(egui::Key::ArrowDown);
                up_pressed = i.key_pressed(egui::Key::ArrowUp);
                enter_pressed = i.key_pressed(egui::Key::Enter);
                if i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab) {
                    tab_backward = true;
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                    tab_forward = true;
                }
            });

            if tab_forward || tab_backward {
                let cur_scope = active_scope_index(&query);
                let next_scope = if tab_backward {
                    cur_scope.checked_sub(1).unwrap_or(SCOPE_PILLS.len() - 1)
                } else {
                    (cur_scope + 1) % SCOPE_PILLS.len()
                };
                query = apply_scope_prefix(&query, SCOPE_PILLS[next_scope].1);
                selected = 0;
                refocus_input = true;
            }

            let mut nav_moved = false;
            if down_pressed && !items.is_empty() {
                selected = (selected + 1) % items.len();
                nav_moved = true;
            }
            if up_pressed && !items.is_empty() {
                selected = selected.checked_sub(1).unwrap_or(items.len() - 1);
                nav_moved = true;
            }
            if enter_pressed {
                if let Some(item) = items.get(selected) {
                    chosen = Some((item.action.clone(), item.frecency_key.clone()));
                    should_close = true;
                }
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
                .show(vctx, |ui| {
                    let frame_resp = egui::Frame::new()
                        .fill(win_bg)
                        .stroke(Stroke::new(1.0_f32, win_border))
                        .corner_radius(14.0)
                        .inner_margin(egui::Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            let input_id = egui::Id::new("auralsle-launcher-input");
                            let input_focused = vctx.memory(|m| m.has_focus(input_id));
                            let search_stroke = if input_focused {
                                Stroke::new(1.0_f32, crate::paint::mix(search_border, accent, 0.55))
                            } else {
                                Stroke::new(1.0_f32, search_border)
                            };
                            egui::Frame::new()
                                .fill(search_bg)
                                .stroke(search_stroke)
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::symmetric(11, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (icon_rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 22.0), Sense::hover());
                                        let icon_col = if query.trim().is_empty() { text_muted } else { accent };
                                        draw_search_icon(ui.painter(), icon_rect.center(), icon_col);
                                        ui.add_space(4.0);

                                        let right_controls_w = if query.is_empty() { 44.0 } else { 70.0 };
                                        let edit_w = (ui.available_width() - right_controls_w).max(120.0);
                                        let edit = egui::TextEdit::singleline(&mut query)
                                            .id(input_id)
                                            .frame(false)
                                            .desired_width(edit_w)
                                            .font(crate::theme::font(13.8, crate::theme::W::Regular))
                                            .text_color(text_primary)
                                            .hint_text(
                                                RichText::new(crate::locale::tx(
                                                    "搜索应用、命令、剪贴板、待办，或输入算式 / 色值…",
                                                ))
                                                .color(text_muted),
                                            );
                                        let resp = ui.add(edit);
                                        if refocus_input {
                                            resp.request_focus();
                                        }
                                        if resp.changed() {
                                            selected = 0;
                                        }

                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let (esc_rect, esc_resp) = ui.allocate_exact_size(Vec2::new(34.0, 20.0), Sense::click());
                                            let (_, _) = draw_keycap(ui.painter(), esc_resp.rect, "Esc", dark);
                                            if esc_resp.hovered() {
                                                ui.painter().rect_stroke(
                                                    esc_rect,
                                                    5.0,
                                                    Stroke::new(1.0_f32, accent.gamma_multiply(0.55)),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                            if esc_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                should_close = true;
                                            }

                                            if !query.is_empty() {
                                                ui.add_space(4.0);
                                                let (clr_rect, clr_resp) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
                                                let clr_bg = if clr_resp.hovered() { pill_hover } else { pill_idle };
                                                ui.painter().rect_filled(clr_rect, 5.0, clr_bg);
                                                let c = clr_rect.center();
                                                let x_col = if clr_resp.hovered() { text_primary } else { text_secondary };
                                                ui.painter().line_segment(
                                                    [egui::pos2(c.x - 3.2, c.y - 3.2), egui::pos2(c.x + 3.2, c.y + 3.2)],
                                                    Stroke::new(1.3_f32, x_col),
                                                );
                                                ui.painter().line_segment(
                                                    [egui::pos2(c.x + 3.2, c.y - 3.2), egui::pos2(c.x - 3.2, c.y + 3.2)],
                                                    Stroke::new(1.3_f32, x_col),
                                                );
                                                if clr_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                    query.clear();
                                                    selected = 0;
                                                    refocus_input = true;
                                                }
                                            }
                                        });
                                    });
                                });

                            ui.add_space(8.0);
                            let cur_scope = active_scope_index(&query);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for (idx, &(label, prefix)) in SCOPE_PILLS.iter().enumerate() {
                                    let active = idx == cur_scope;
                                    let disp = crate::locale::tx(label);
                                    let font_id = crate::theme::font(10.8, crate::theme::W::Semibold);
                                    let text_w = ui.fonts(|f| f.layout_no_wrap(disp.clone(), font_id.clone(), text_primary).size().x);
                                    let pill_w = (text_w + 16.0).max(40.0);
                                    let (prect, presp) = ui.allocate_exact_size(Vec2::new(pill_w, 22.0), Sense::click());
                                    let fill = if active {
                                        accent
                                    } else if presp.hovered() {
                                        pill_hover
                                    } else {
                                        pill_idle
                                    };
                                    ui.painter().rect_filled(prect, 6.0, fill);
                                    let fg = if active { Color32::WHITE } else { text_secondary };
                                    ui.painter().text(prect.center(), egui::Align2::CENTER_CENTER, disp, font_id, fg);
                                    if presp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        query = apply_scope_prefix(&query, prefix);
                                        selected = 0;
                                        refocus_input = true;
                                    }
                                }
                            });
                            if refocus_input {
                                vctx.memory_mut(|m| m.request_focus(input_id));
                            }

                            ui.add_space(8.0);
                            let (div_top, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                            ui.painter().line_segment(
                                [div_top.left_center(), div_top.right_center()],
                                Stroke::new(1.0_f32, divider_col),
                            );
                            ui.add_space(6.0);

                            if items.is_empty() {
                                let (empty_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 94.0), Sense::hover());
                                ui.painter().text(
                                    egui::pos2(empty_rect.center().x, empty_rect.top() + 26.0),
                                    egui::Align2::CENTER_CENTER,
                                    crate::locale::tx("未找到匹配内容"),
                                    crate::theme::font(13.0, crate::theme::W::Semibold),
                                    text_secondary,
                                );
                                let samples = [("now", "now"), ("#38BDF8", "#38BDF8"), ("12 * 24", "12 * 24"), ("todo +", "todo +")];
                                let total_w = 278.0_f32;
                                let mut sx = empty_rect.center().x - total_w * 0.5;
                                let sy = empty_rect.top() + 50.0;
                                for (lbl, val) in samples {
                                    let r = egui::Rect::from_min_size(egui::pos2(sx, sy), Vec2::new(64.0, 22.0));
                                    let sresp = ui.interact(r, ui.id().with(("empty-ex", lbl)), Sense::click());
                                    let fill = if sresp.hovered() { pill_hover } else { pill_idle };
                                    ui.painter().rect_filled(r, 6.0, fill);
                                    ui.painter().rect_stroke(r, 6.0, Stroke::new(1.0_f32, divider_col), egui::StrokeKind::Inside);
                                    ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        lbl,
                                        crate::theme::font(10.0, crate::theme::W::Semibold),
                                        text_secondary,
                                    );
                                    if sresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        query = val.to_string();
                                        selected = 0;
                                        vctx.memory_mut(|m| m.request_focus(input_id));
                                    }
                                    sx += 70.0;
                                }
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("auralsle-launcher-list")
                                    .max_height(338.0)
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        let row_w = (ui.available_width() - 6.0).max(200.0);
                                        for (idx, item) in items.iter().enumerate() {
                                            let is_sel = idx == selected;
                                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h - 4.0), Sense::click());
                                            let bg = if is_sel {
                                                row_sel_bg
                                            } else if resp.hovered() {
                                                row_hover
                                            } else {
                                                Color32::TRANSPARENT
                                            };
                                            if bg != Color32::TRANSPARENT {
                                                ui.painter().rect_filled(rect, 9.0, bg);
                                            }
                                            if is_sel {
                                                ui.painter().rect_stroke(
                                                    rect,
                                                    9.0,
                                                    Stroke::new(1.0_f32, row_sel_border),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let ind_rect = egui::Rect::from_min_size(
                                                    egui::pos2(rect.left() + 4.0, rect.center().y - 10.0),
                                                    Vec2::new(3.0, 20.0),
                                                );
                                                ui.painter().rect_filled(ind_rect, 1.5, accent);
                                            }

                                            let badge_rect = egui::Rect::from_min_size(
                                                egui::pos2(rect.left() + 14.0, rect.center().y - 11.0),
                                                Vec2::new(52.0, 22.0),
                                            );
                                            let (b_bg, b_bd, b_fg) = badge_palette(item.badge, accent, dark);
                                            ui.painter().rect_filled(badge_rect, 6.0, b_bg);
                                            ui.painter().rect_stroke(
                                                badge_rect,
                                                6.0,
                                                Stroke::new(1.0_f32, b_bd),
                                                egui::StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                badge_rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                crate::locale::tx(item.badge),
                                                crate::theme::font(9.5, crate::theme::W::Semibold),
                                                b_fg,
                                            );

                                            let mut text_x = badge_rect.right() + 10.0;
                                            if let Some(swatch) = item.swatch {
                                                let sw_rect = egui::Rect::from_min_size(
                                                    egui::pos2(text_x, rect.center().y - 9.0),
                                                    Vec2::new(18.0, 18.0),
                                                );
                                                ui.painter().rect_filled(sw_rect, 5.0, swatch);
                                                ui.painter().rect_stroke(
                                                    sw_rect,
                                                    5.0,
                                                    Stroke::new(1.0_f32, divider_col),
                                                    egui::StrokeKind::Inside,
                                                );
                                                text_x += 25.0;
                                            }

                                            let mut right_pad = 12.0;
                                            if is_sel {
                                                let hint_str = format!("↵ {}", crate::locale::tx(action_hint_label(&item.action)));
                                                let hint_font = crate::theme::font(9.5, crate::theme::W::Semibold);
                                                let hw = ui.fonts(|f| f.layout_no_wrap(hint_str.clone(), hint_font.clone(), text_secondary).size().x);
                                                let chip_w = (hw + 14.0).clamp(44.0, 74.0);
                                                let hint_rect = egui::Rect::from_min_size(
                                                    egui::pos2(rect.right() - 10.0 - chip_w, rect.center().y - 10.0),
                                                    Vec2::new(chip_w, 20.0),
                                                );
                                                let (_, _) = draw_keycap(ui.painter(), hint_rect, &hint_str, dark);
                                                right_pad = chip_w + 18.0;
                                            }

                                            let content_right = (rect.right() - right_pad).max(text_x + 40.0);
                                            let max_text_w = content_right - text_x;
                                            let text_clip = egui::Rect::from_min_max(
                                                egui::pos2(text_x, rect.top() + 3.0),
                                                egui::pos2(content_right, rect.bottom() - 3.0),
                                            );
                                            let title_str = if item_title_needs_verbatim(&item.action) {
                                                item.title.clone()
                                            } else {
                                                crate::locale::tx(&item.title)
                                            };
                                            paint_clipped_singleline(
                                                ui.painter(),
                                                egui::pos2(text_x, rect.top() + 6.0),
                                                text_clip,
                                                title_str,
                                                crate::theme::font(12.2, crate::theme::W::Semibold),
                                                text_primary,
                                                max_text_w,
                                            );
                                            paint_clipped_singleline(
                                                ui.painter(),
                                                egui::pos2(text_x, rect.top() + 24.0),
                                                text_clip,
                                                crate::locale::tx(&item.subtitle),
                                                crate::theme::font(9.6, crate::theme::W::Regular),
                                                text_muted,
                                                max_text_w,
                                            );

                                            if is_sel && nav_moved {
                                                resp.scroll_to_me(Some(egui::Align::Center));
                                            }
                                            if resp.hovered() && pointer_moved {
                                                selected = idx;
                                            }
                                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                chosen = Some((item.action.clone(), item.frecency_key.clone()));
                                                should_close = true;
                                            }
                                        }
                                    });
                            }

                            ui.add_space(6.0);
                            let (div_bot, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                            ui.painter().line_segment(
                                [div_bot.left_center(), div_bot.right_center()],
                                Stroke::new(1.0_f32, divider_col),
                            );
                            ui.add_space(6.0);

                            let (foot_rect, foot_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::drag());
                            if foot_resp.drag_started() {
                                vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                            let mut fx = foot_rect.left();
                            let fy = foot_rect.center().y;
                            let mut push_hint = |key: &str, key_w: f32, desc: &str| {
                                let kr = egui::Rect::from_min_size(egui::pos2(fx, fy - 9.0), Vec2::new(key_w, 18.0));
                                let (_, _) = draw_keycap(ui.painter(), kr, key, dark);
                                fx = kr.right() + 5.0;
                                let dtxt = crate::locale::tx(desc);
                                let df = crate::theme::font(9.8, crate::theme::W::Regular);
                                let dw = ui.fonts(|f| f.layout_no_wrap(dtxt.clone(), df.clone(), text_muted).size().x);
                                ui.painter().text(egui::pos2(fx, fy), egui::Align2::LEFT_CENTER, dtxt, df, text_muted);
                                fx += dw + 12.0;
                            };
                            push_hint("↑↓", 24.0, "选择");
                            push_hint("↵", 20.0, "执行");
                            push_hint("Tab", 28.0, "切分类");
                            push_hint("Esc", 28.0, "关闭");

                            let hk_rect = egui::Rect::from_min_size(egui::pos2(foot_rect.right() - 62.0, fy - 9.0), Vec2::new(62.0, 18.0));
                            let (_, _) = draw_keycap(ui.painter(), hk_rect, "Alt+Space", dark);
                            let cnt_txt = format!("{} {}", items.len(), crate::locale::tx("项"));
                            ui.painter().text(
                                egui::pos2(hk_rect.left() - 8.0, fy),
                                egui::Align2::RIGHT_CENTER,
                                cnt_txt,
                                crate::theme::font(9.8, crate::theme::W::Regular),
                                text_muted,
                            );
                        });

                    let outer_r = frame_resp.response.rect;
                    ui.painter().line_segment(
                        [egui::pos2(outer_r.left() + 14.0, outer_r.top() + 1.0), egui::pos2(outer_r.right() - 14.0, outer_r.top() + 1.0)],
                        Stroke::new(1.0_f32, top_highlight),
                    );
                });
        },
    );

    if let Ok(mut s) = state().lock() {
        s.query = query;
        s.selected = selected;
        if should_close {
            s.open = false;
            s.query.clear();
            s.selected = 0;
        }
    }
    if let Some((act, fkey)) = chosen {
        record_frecency(&fkey);
        Some(act)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_math_expr_supports_precedence_parens_and_rejects_plain_numbers() {
        assert_eq!(eval_math_expr("2026"), None);
        assert_eq!(eval_math_expr("hello"), None);
        assert_eq!(eval_math_expr("1/0"), None);
        assert_eq!(eval_math_expr("2026-12-23"), None);
        assert!((eval_math_expr("18 * 24 + 8").unwrap() - 440.0).abs() < 1e-9);
        assert!((eval_math_expr("(100 - 25) / 3 + -5").unwrap() - 20.0).abs() < 1e-9);
        assert_eq!(format_math_result(eval_math_expr("3.5 * 2").unwrap()), "7");
        assert_eq!(format_math_result(eval_math_expr("10 / 4").unwrap()), "2.5");
    }

    #[test]
    fn build_results_handles_prefixes_math_and_fuzzy_commands() {
        let vis = [true; crate::app::BUILTIN_PAGE_COUNT];
        let tr = build_results("tr hello world", &vis);
        assert_eq!(
            tr[0].action,
            LauncherAction::Translate {
                text: "hello world".to_string(),
                mode: TranslationMode::Translate,
            }
        );

        let ex = build_results("explain panic at main.rs:42", &vis);
        assert_eq!(
            ex[0].action,
            LauncherAction::Translate {
                text: "panic at main.rs:42".to_string(),
                mode: TranslationMode::ExplainCode,
            }
        );

        let math = build_results("12 * 12", &vis);
        assert_eq!(math[0].action, LauncherAction::CopyText("144".to_string()));

        let ollama = build_results("ollama", &vis);
        assert!(!ollama.is_empty());
        assert!(ollama.iter().any(|i| matches!(i.action, LauncherAction::OpenSettingsTab(19) | LauncherAction::MascotSwapAiSide)));
    }

    #[test]
    fn micro_tools_convert_timestamp_color_radix_and_units() {
        let vis = [true; crate::app::BUILTIN_PAGE_COUNT];
        let color = build_results("#38BDF8", &vis);
        assert!(color[0].swatch.is_some());
        assert!(color[0].title.contains("rgb(56, 189, 248)"));

        let ts = build_results("1700000000", &vis);
        assert_eq!(ts[0].badge, "时间");

        let hex = build_results("0xFF", &vis);
        assert_eq!(hex[0].action, LauncherAction::CopyText("255".to_string()));

        let km = build_results("10 km", &vis);
        assert_eq!(km[0].badge, "换算");
        assert!(km[0].title.contains("6.2137"));
    }

    #[test]
    fn unified_search_supports_prefixes_quick_todo_and_frecency() {
        let vis = [true; crate::app::BUILTIN_PAGE_COUNT];
        let ctx = LauncherContext {
            clips: vec![
                ("cargo test --lib".to_string(), "10:00".to_string(), false, None),
                ("sk-proj-abcdefghijklmnopqrstuvwxyz1234".to_string(), "10:01".to_string(), false, Some("API Key")),
            ],
            snippets: vec![Snippet {
                id: "s1".to_string(),
                title: "日报模板".to_string(),
                trigger: "/daily".to_string(),
                body: "日期 {date}".to_string(),
            }],
            todos: vec![("完成发布脚本".to_string(), false, Some("18:00".to_string()))],
            calendar_items: vec![("架构评审会议".to_string(), "14:00".to_string(), "本机".to_string())],
            scenes: vec![("deep_coding".to_string(), "深度编码".to_string(), false)],
            apps: vec![AppEntry {
                name: "Notepad".to_string(),
                path: "C:\\Windows\\notepad.exe".to_string(),
                keywords: "notepad".to_string(),
            }],
        };

        let quick_todo = build_results_with_context("todo +提交 v5.5.0 发版包", &vis, &ctx);
        assert_eq!(
            quick_todo[0].action,
            LauncherAction::QuickAddTodo("提交 v5.5.0 发版包".to_string())
        );

        let cb_res = build_results_with_context("cb cargo", &vis, &ctx);
        assert_eq!(cb_res[0].action, LauncherAction::PasteClip("cargo test --lib".to_string()));

        // 带密钥前缀搜索时也绝不能泄露明文密钥
        let cb_all = build_results_with_context("cb", &vis, &ctx);
        assert!(cb_all.iter().all(|it| !it.title.contains("abcdefghijklmnopqrstuvwxyz")));

        let app_res = build_results_with_context("app note", &vis, &ctx);
        assert_eq!(app_res[0].action, LauncherAction::LaunchApp("C:\\Windows\\notepad.exe".to_string()));

        let scene_res = build_results_with_context("scene 深度", &vis, &ctx);
        assert_eq!(scene_res[0].action, LauncherAction::ActivateScene("deep_coding".to_string()));

        let cal_res = build_results_with_context("cal 评审", &vis, &ctx);
        assert_eq!(cal_res[0].action, LauncherAction::OpenIslandPage(7));
    }

    #[test]
    fn scope_prefix_helpers_roundtrip_and_cycle() {
        assert_eq!(active_scope_index(""), 0);
        assert_eq!(active_scope_index("apple"), 0);
        assert_eq!(active_scope_index("app "), 1);
        assert_eq!(active_scope_index("cb clip"), 2);
        assert_eq!(active_scope_index("snip /daily"), 3);
        assert_eq!(active_scope_index("todo +test"), 4);
        assert_eq!(active_scope_index("cal 评审"), 5);
        assert_eq!(active_scope_index("scene dark"), 6);
        assert_eq!(active_scope_index("tr hello"), 7);
        assert_eq!(active_scope_index("explain panic"), 7);

        assert_eq!(apply_scope_prefix("app notepad", "cb "), "cb notepad");
        assert_eq!(apply_scope_prefix("cb clip", ""), "clip");
        assert_eq!(apply_scope_prefix("", "snip "), "snip ");
        assert_eq!(apply_scope_prefix("todo", "cal "), "cal ");
        assert_eq!(apply_scope_prefix("  note  ", "app "), "app note  ");
    }
}
