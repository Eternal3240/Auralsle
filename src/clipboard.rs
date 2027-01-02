//! 剪贴板记录：最近复制的文字，在置物架页的「剪贴板」里查看、再次复制、固定。
//!
//! - 只记文字；图片和文件不记录。
//! - 最近记录与固定条目都保存在本机 `clipboard.json`。
//! - 密码管理器等标记为「不进剪贴板历史」的内容一律跳过
//!   （`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory = 0`）。
//! - Windows 上用 `AddClipboardFormatListener` 等系统通知，没有轮询；
//!   监听线程只在剪贴板真正变化时醒来。

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// 记录最近一次外部程序发生「复制」（WM_CLIPBOARDUPDATE）的毫秒时间戳，供鼠标移入岛体时智能展开剪贴板页。
static LAST_EXTERNAL_COPY_MS: AtomicI64 = AtomicI64::new(0);

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn mark_external_copy() {
    LAST_EXTERNAL_COPY_MS.store(now_epoch_ms(), Ordering::Relaxed);
}

pub fn has_recent_external_copy(within_ms: i64) -> bool {
    let last = LAST_EXTERNAL_COPY_MS.load(Ordering::Relaxed);
    last > 0 && (now_epoch_ms() - last) <= within_ms
}

pub fn clear_recent_external_copy() {
    LAST_EXTERNAL_COPY_MS.store(0, Ordering::Relaxed);
}

/// 未固定条目的上限；固定的不占这个名额。
pub const MAX_RECENT: usize = 100;
/// 剪贴板图片目录最多保留的未固定 PNG 数量。
pub const MAX_CLIP_IMAGES: usize = 20;
/// 敏感凭据在仅内存脱敏模式下保留的秒数，到期自动销毁。
pub const SECRET_TTL_SECS: u64 = 60;
/// 单条最长字符数，超过的不记录（大段日志、整份文件内容）。
pub const MAX_CHARS: usize = 20_000;
pub const MAX_PINNED: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    /// 本地时间 `HH:MM`。
    pub at: String,
    pub pinned: bool,
    /// 置顶条目按此值升序显示，0 表示最近置顶。
    pub(crate) top_order: Option<u64>,
    /// 非持久化敏感凭据类别（若为 `Some`，仅驻留内存、脱敏展示，永不写入磁盘）。
    pub secret_kind: Option<&'static str>,
    /// 敏感凭据内存自动销毁时间点。
    pub expires_at: Option<std::time::Instant>,
}

/// 识别 API Key / JWT / Token / 私钥 等高敏感凭据，避免明文落盘与常驻历史。
pub fn detect_sensitive_secret(text: &str) -> Option<&'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with("[图片 ") {
        return None;
    }
    if trimmed.contains("-----BEGIN ") && trimmed.contains("PRIVATE KEY-----") {
        return Some("私钥");
    }
    if trimmed.len() >= 20
        && trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("bearer "))
        && !trimmed[7..].trim().is_empty()
    {
        return Some("Bearer Token");
    }
    for raw_tok in trimmed.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}'));
        if tok.starts_with("eyJ") && tok.len() >= 30 {
            let parts: Vec<&str> = tok.split('.').collect();
            if parts.len() == 3 && parts.iter().all(|p| p.len() >= 6 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
                return Some("JWT");
            }
        }
        if (tok.starts_with("sk-ant-") && tok.len() >= 24)
            || (tok.starts_with("sk-") && tok.len() >= 24 && tok.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        {
            return Some("API Key");
        }
        if (tok.starts_with("ghp_")
            || tok.starts_with("gho_")
            || tok.starts_with("ghu_")
            || tok.starts_with("ghs_")
            || tok.starts_with("github_pat_"))
            && tok.len() >= 20
        {
            return Some("GitHub Token");
        }
        if tok.starts_with("AKIA")
            && tok.len() == 20
            && tok[4..].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return Some("AWS Key");
        }
    }
    None
}

/// 生成安全脱敏预览文案，界面与快照绝不暴露完整密钥原文。
pub fn mask_secret_preview(text: &str, kind: &str) -> String {
    let clean = text.trim();
    let chars: Vec<char> = clean.chars().collect();
    let snippet = if chars.len() >= 12 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    } else {
        "••••••••".to_string()
    };
    format!("[{kind} 已脱敏] {snippet}")
}

impl Clip {
    pub fn remaining_secret_secs(&self, now: std::time::Instant) -> Option<u64> {
        self.expires_at
            .map(|exp| exp.saturating_duration_since(now).as_secs())
    }
}

#[derive(Debug, Default)]
pub struct History {
    pub items: Vec<Clip>,
    /// 每次变化 +1，界面据此判断是否需要重绘。
    pub version: u64,
    path: Option<std::path::PathBuf>,
}

impl History {
    /// 新内容放到最近复制的第一条，同样的文字保留原有固定和置顶状态。
    pub fn push(&mut self, text: &str, at: &str) -> bool {
        self.push_with_secret_mode(text, at, 0, SECRET_TTL_SECS)
    }

    pub fn push_with_secret_mode(
        &mut self,
        text: &str,
        at: &str,
        secret_mode: u8,
        ttl_secs: u64,
    ) -> bool {
        if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
            return false;
        }
        let secret_kind = detect_sensitive_secret(text);
        if secret_kind.is_some() && secret_mode >= 1 {
            return false;
        }
        let expires_at = secret_kind.map(|_| {
            std::time::Instant::now() + std::time::Duration::from_secs(ttl_secs.max(1))
        });
        let item = match self.position(text) {
            Some(0) => {
                if secret_kind.is_some() {
                    self.items[0].at = at.to_string();
                    self.items[0].expires_at = expires_at;
                    self.version += 1;
                    return true;
                }
                if !cfg!(test) {
                    self.items[0].at = at.to_string();
                    self.changed();
                    return true;
                }
                return false;
            }
            Some(i) => {
                let mut prev = self.items.remove(i);
                prev.at = at.to_string();
                prev.secret_kind = secret_kind;
                prev.expires_at = expires_at;
                prev
            }
            None => Clip {
                text: text.to_string(),
                at: at.to_string(),
                pinned: false,
                top_order: None,
                secret_kind,
                expires_at,
            },
        };
        self.items.insert(0, item);
        let mut recent = 0;
        self.items.retain(|c| c.pinned || { recent += 1; recent <= MAX_RECENT });
        if secret_kind.is_some() {
            // 敏感凭据仅放内存，不触发磁盘写入；但更新版本号与固定图片集合。
            self.version += 1;
        } else {
            self.changed();
        }
        true
    }

    /// 清理所有已到期的内存态敏感凭据条目；若发生清理返回 true。
    pub fn purge_expired(&mut self) -> bool {
        let now = std::time::Instant::now();
        let before = self.items.len();
        self.items
            .retain(|c| !c.expires_at.is_some_and(|exp| exp <= now));
        if self.items.len() != before {
            self.version += 1;
            true
        } else {
            false
        }
    }

    /// 完整文字是去重键。界面在持锁时按此键定位要操作的记录。
    pub(crate) fn position(&self, text: &str) -> Option<usize> {
        self.items.iter().position(|clip| clip.text == text)
    }

    pub(crate) fn display_items(&self) -> Vec<Clip> {
        let mut items = self.items.clone();
        // 稳定排序，保留所有未置顶条目的最近复制顺序。
        items.sort_by_key(|clip| (clip.top_order.is_none(), clip.top_order));
        items
    }

    pub(crate) fn toggle_top(&mut self, text: &str) -> Option<bool> {
        let index = self.position(text)?;
        if self.items[index].secret_kind.is_some() {
            return None;
        }
        let topped = self.items[index].top_order.take().is_none();
        if topped {
            for order in self.items.iter_mut().filter_map(|clip| clip.top_order.as_mut()) {
                *order = order.saturating_add(1);
            }
            self.items[index].top_order = Some(0);
        }
        self.changed();
        Some(topped)
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            let was_secret = self.items[index].secret_kind.is_some();
            self.items.remove(index);
            if was_secret {
                self.version += 1;
            } else {
                self.changed();
            }
        }
    }

    /// 清空未固定的条目，固定的保留。
    pub fn clear_recent(&mut self) {
        self.items.retain(|c| c.pinned);
        self.changed();
    }

    pub fn toggle_pin(&mut self, index: usize) -> bool {
        let pinned_count = self.items.iter().filter(|c| c.pinned).count();
        let Some(item) = self.items.get_mut(index) else { return false; };
        if item.secret_kind.is_some() {
            return false;
        }
        if !item.pinned && pinned_count >= MAX_PINNED { return false; }
        item.pinned = !item.pinned;
        self.changed();
        true
    }

    fn to_json(&self) -> Vec<u8> {
        let rows: Vec<_> = self
            .items
            .iter()
            .filter(|c| c.secret_kind.is_none())
            .map(|c| {
                serde_json::json!({
                    "pinned": c.pinned, "text": c.text, "at": c.at, "top_order": c.top_order,
                })
            })
            .collect();
        serde_json::to_vec(&rows).unwrap_or_default()
    }

    pub fn from_json(raw: &[u8]) -> Self {
        let rows: Vec<serde_json::Value> = serde_json::from_slice(raw).unwrap_or_default();
        let items: Vec<Clip> = rows.iter().filter_map(|row| Some(Clip {
            text: row.get("text")?.as_str()?.to_string(),
            at: row.get("at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            pinned: row.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true),
            top_order: row.get("top_order").and_then(|v| v.as_u64()),
            secret_kind: None,
            expires_at: None,
        })).filter(|c| !c.text.is_empty() && detect_sensitive_secret(&c.text).is_none()).take(MAX_PINNED + MAX_RECENT).collect();
        sync_pinned_image_names(&items);
        Self { items, ..Self::default() }
    }

    fn path() -> std::path::PathBuf { crate::model::config_dir().join("clipboard.json") }

    pub fn load() -> Self {
        Self::load_from(Self::path())
    }

    fn load_from(path: std::path::PathBuf) -> Self {
        let mut history = std::fs::read(&path).map(|raw| Self::from_json(&raw)).unwrap_or_default();
        history.path = Some(path);
        history
    }

    fn changed(&mut self) {
        self.version += 1;
        sync_pinned_image_names(&self.items);
        if let Some(path) = &self.path {
            let bytes = self.to_json();
            if cfg!(test) {
                if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
                let _ = crate::model::atomic_write(path, &bytes);
            } else {
                let p = path.clone();
                std::thread::spawn(move || {
                    if let Some(parent) = p.parent() { let _ = std::fs::create_dir_all(parent); }
                    let _ = crate::model::atomic_write(&p, &bytes);
                });
            }
        }
    }
}

/// 界面与监听线程共用。
#[derive(Clone)]
pub struct Shared {
    pub history: Arc<Mutex<History>>,
    pub enabled: Arc<AtomicBool>,
}

impl Shared {
    pub fn new(enabled: bool) -> Self {
        Self { history: Arc::new(Mutex::new(History::load())), enabled: Arc::new(AtomicBool::new(enabled)) }
    }
    pub fn set_enabled(&self, on: bool) { self.enabled.store(on, Ordering::Relaxed); }
    pub fn is_enabled(&self) -> bool { self.enabled.load(Ordering::Relaxed) }
    pub fn lock(&self) -> std::sync::MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn reload_from_disk(&self) {
        let mut loaded = History::load();
        {
            let mut cur = self.lock();
            loaded.version = cur.version.saturating_add(1);
            *cur = loaded;
        }
        if let Ok(mut c) = clip_image_cache().lock() {
            c.clear();
        }
    }
    fn record_update(&self, text: &str, from_history: bool) -> bool {
        if !from_history && !text.trim().is_empty() {
            mark_external_copy();
        }
        let added = !from_history && self.record(text);
        // 即使本地剪贴板历史开关关闭，也允许局域网双向剪贴板同步（由 lan_share 自身开关与隐私过滤控制）。
        if !from_history && !text.trim().is_empty() && !cfg!(test) {
            crate::lan_share::notify_local_clipboard_change(text);
        }
        added
    }
    fn record_update_image(&self, token: &str, w: u32, h: u32, rgba: Vec<u8>, from_history: bool) -> bool {
        if !from_history && !token.trim().is_empty() {
            mark_external_copy();
        }
        let added = !from_history && self.record(token);
        if !from_history && !cfg!(test) {
            crate::lan_share::notify_local_clipboard_image_rgba(token, w, h, rgba);
        }
        added
    }
    pub fn latest_clip_text(&self) -> Option<String> {
        self.lock().display_items().into_iter().next().map(|c| c.text)
    }
    pub fn record(&self, text: &str) -> bool {
        if !self.is_enabled() { return false; }
        let at = chrono::Local::now().format("%H:%M").to_string();
        let mode = crate::auralsle_ai_status::config::get().clipboard_secret_mode;
        self.lock().push_with_secret_mode(text, &at, mode, SECRET_TTL_SECS)
    }
}

impl Default for Shared {
    fn default() -> Self { Self::new(true) }
}

/// 列表里的一行预览：换行与连续空白压成一个空格。
pub fn preview(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- Windows 监听

/// 剪贴板监听的持有者；销毁时让监听线程退出并注销系统监听，不等待线程结束。
pub struct Watcher {
    #[cfg(windows)]
    stop: Arc<win::Stop>,
    #[cfg(target_os = "linux")]
    stop: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(windows)]
impl Drop for Watcher {
    fn drop(&mut self) { self.stop.request(); }
}

#[cfg(target_os = "linux")]
impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(windows)]
pub fn watch(shared: Shared, repaint: impl Fn() + Send + 'static) -> Option<Watcher> {
    let stop = Arc::new(win::Stop::default());
    let thread_stop = stop.clone();
    std::thread::Builder::new().name("auralsle-clipboard".into()).spawn(move || {
        // 启动失败（极少见）时剪贴板页只是没有新记录，不影响其他功能。
        let _ = win::run(shared, Box::new(repaint), &thread_stop);
    }).ok()?;
    Some(Watcher { stop })
}

#[cfg(target_os = "linux")]
fn read_linux_clipboard() -> Option<String> {
    use std::process::{Command, Stdio};
    let try_cmd = |bin: &str, args: &[&str]| -> Option<String> {
        let out = Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8(out.stdout).ok()?;
        (!text.is_empty() && text.len() <= 64 * 1024).then_some(text)
    };
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(t) = try_cmd("wl-paste", &["--no-newline"]) {
            return Some(t);
        }
    }
    try_cmd("xclip", &["-o", "-selection", "clipboard"])
        .or_else(|| try_cmd("xsel", &["--clipboard", "--output"]))
}

#[cfg(target_os = "linux")]
pub fn watch(shared: Shared, repaint: impl Fn() + Send + 'static) -> Option<Watcher> {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("auralsle-clipboard-linux".into())
        .spawn(move || {
            let mut last = read_linux_clipboard().unwrap_or_default();
            while !thread_stop.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                if thread_stop.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if let Some(cur) = read_linux_clipboard() {
                    if cur != last {
                        last = cur.clone();
                        if shared.record(&cur) && !cfg!(test) {
                            crate::lan_share::notify_local_clipboard_change(&cur);
                        }
                        repaint();
                    }
                }
            }
        })
        .ok()?;
    Some(Watcher { stop })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn watch(_shared: Shared, _repaint: impl Fn() + Send + 'static) -> Option<Watcher> { Some(Watcher {}) }

#[cfg(windows)]
const HISTORY_COPY_FORMAT: &str = "Auralsle.ClipboardHistoryCopy";

#[cfg(windows)]
pub fn copy_history(text: &str) -> bool {
    use clipboard_win::{Clipboard, raw, register_format};
    let Some(format) = register_format(HISTORY_COPY_FORMAT) else { return false };
    let Ok(_clipboard) = Clipboard::new_attempts(10) else { return false };
    raw::set_string(text).is_ok() && raw::set_without_clear(format.get(), &[1]).is_ok()
}

#[cfg(not(windows))]
pub fn copy_history(_text: &str) -> bool {
    false
}

#[cfg(windows)]
mod win {
    use super::Shared;
    use std::cell::RefCell;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_CLIPBOARDUPDATE: u32 = 0x031D;

    struct State { shared: Shared, repaint: Box<dyn Fn() + Send> }

    /// 监听线程建好消息窗口后登记线程号；持有者销毁时先置位再读线程号，两边总有一方看到对方。
    #[derive(Default)]
    pub struct Stop { requested: std::sync::atomic::AtomicBool, thread: std::sync::atomic::AtomicU32 }
    impl Stop {
        pub fn request(&self) {
            use std::sync::atomic::Ordering::SeqCst;
            self.requested.store(true, SeqCst);
            let thread = self.thread.load(SeqCst);
            if thread != 0 { unsafe { let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)); } }
        }
        fn register(&self) -> bool {
            use std::sync::atomic::Ordering::SeqCst;
            self.thread.store(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() }, SeqCst);
            !self.requested.load(SeqCst)
        }
    }
    thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLIPBOARDUPDATE {
            STATE.with(|state| {
                if let Some(state) = state.borrow().as_ref() {
                    if state.shared.is_enabled() {
                        if let Some((text, from_history)) = read_text(hwnd) {
                            let updated = state.shared.record_update(&text, from_history);
                            if updated || !from_history {
                                (state.repaint)();
                            }
                        } else if let Some((img_token, w, h, rgba, from_history)) = read_dib_image(hwnd) {
                            let updated = state.shared.record_update_image(&img_token, w, h, rgba, from_history);
                            if updated || !from_history {
                                (state.repaint)();
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    /// 密码管理器、远程桌面等会给敏感内容加上这些格式，表示不要进入剪贴板历史。
    unsafe fn excluded() -> bool {
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
        if (exclude != 0 && IsClipboardFormatAvailable(exclude).is_ok()) || (ignore != 0 && IsClipboardFormatAvailable(ignore).is_ok()) {
            return true;
        }
        // 值为 DWORD 0 表示不允许进入历史。
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if history == 0 || IsClipboardFormatAvailable(history).is_err() { return false; }
        let Ok(handle) = GetClipboardData(history) else { return true; };
        let memory = HGLOBAL(handle.0);
        let ptr = GlobalLock(memory) as *const u32;
        if ptr.is_null() { return true; }
        let allowed = GlobalSize(memory) >= 4 && *ptr != 0;
        let _ = GlobalUnlock(memory);
        !allowed
    }

    unsafe fn read_text(hwnd: HWND) -> Option<(String, bool)> {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() { return None; }
        // 其他程序可能正占用剪贴板，稍等重试几次。
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd).is_ok() { opened = true; break; }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened { return None; }
        let text = (|| {
            if excluded() { return None; }
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let memory = HGLOBAL(handle.0);
            let ptr = GlobalLock(memory) as *const u16;
            if ptr.is_null() { return None; }
            let max = (GlobalSize(memory) / 2).min(super::MAX_CHARS * 2 + 1);
            let mut len = 0;
            while len < max && *ptr.add(len) != 0 { len += 1; }
            let text = (len <= super::MAX_CHARS * 2).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)));
            let _ = GlobalUnlock(memory);
            let from_history = clipboard_win::register_format(super::HISTORY_COPY_FORMAT)
                .is_some_and(|format| IsClipboardFormatAvailable(format.get()).is_ok());
            text.map(|text| (text, from_history))
        })();
        let _ = CloseClipboard();
        text
    }

    /// [MoFeng2223/BrimDeck 移植] 读取 Windows 剪贴板中的复制图片 (`CF_DIB = 8`) 并生成缩略图缓存与本地 PNG 快照。
    unsafe fn read_dib_image(hwnd: HWND) -> Option<(String, u32, u32, Vec<u8>, bool)> {
        const CF_DIB_FMT: u32 = 8;
        if IsClipboardFormatAvailable(CF_DIB_FMT).is_err() {
            return None;
        }
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return None;
        }
        let out = (|| {
            if excluded() {
                return None;
            }
            let from_history = clipboard_win::register_format(super::HISTORY_COPY_FORMAT)
                .is_some_and(|format| IsClipboardFormatAvailable(format.get()).is_ok());
            if from_history {
                return None;
            }
            let handle = GetClipboardData(CF_DIB_FMT).ok()?;
            let memory = HGLOBAL(handle.0);
            let ptr = GlobalLock(memory) as *const u8;
            let sz = GlobalSize(memory);
            if ptr.is_null() || sz < 40 {
                if !ptr.is_null() {
                    let _ = GlobalUnlock(memory);
                }
                return None;
            }
            let slice = std::slice::from_raw_parts(ptr, sz);
            let bi_size = u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as usize;
            let width = i32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
            let height_raw = i32::from_le_bytes([slice[8], slice[9], slice[10], slice[11]]);
            let bpp = u16::from_le_bytes([slice[14], slice[15]]);
            let compression = u32::from_le_bytes([slice[16], slice[17], slice[18], slice[19]]);
            let top_down = height_raw < 0;
            let height = height_raw.unsigned_abs();
            if width <= 0 || width > 4096 || height == 0 || height > 4096 || (bpp != 24 && bpp != 32) {
                let _ = GlobalUnlock(memory);
                return None;
            }
            let w = width as usize;
            let h = height as usize;
            let offset = bi_size + if compression == 3 && bpp == 32 && bi_size == 40 { 12 } else { 0 };
            let stride = ((w * (bpp as usize) + 31) / 32) * 4;
            if offset + stride * h > sz {
                let _ = GlobalUnlock(memory);
                return None;
            }
            let mut rgba = vec![255u8; w * h * 4];
            let mut hash: u64 = 1469598103934665603;
            for y in 0..h {
                let src_y = if top_down { y } else { h - 1 - y };
                let row = &slice[offset + src_y * stride..offset + (src_y + 1) * stride];
                for x in 0..w {
                    let si = x * (bpp as usize / 8);
                    let di = (y * w + x) * 4;
                    let b = row[si];
                    let g = row[si + 1];
                    let r = row[si + 2];
                    let a = if bpp == 32 {
                        let raw_a = row[si + 3];
                        if raw_a == 0 { 255 } else { raw_a }
                    } else {
                        255
                    };
                    rgba[di] = r;
                    rgba[di + 1] = g;
                    rgba[di + 2] = b;
                    rgba[di + 3] = a;
                    if (x + y) % 17 == 0 {
                        hash = (hash ^ (r as u64)).wrapping_mul(1099511628211);
                        hash = (hash ^ (g as u64)).wrapping_mul(1099511628211);
                        hash = (hash ^ (b as u64)).wrapping_mul(1099511628211);
                    }
                }
            }
            let _ = GlobalUnlock(memory);
            let rgba_for_lan = rgba.clone();
            let token = super::store_clipboard_rgba_image_async(w as u32, h as u32, rgba, hash)?;
            Some((token, w as u32, h as u32, rgba_for_lan, false))
        })();
        let _ = CloseClipboard();
        out
    }

    pub fn run(shared: Shared, repaint: Box<dyn Fn() + Send>, stop: &Stop) -> windows::core::Result<()> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = w!("AuralsleClipboardWatcher");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, instance, None)?;
            // 消息窗口建好后线程已有消息队列，此后投递的 WM_QUIT 不会丢。
            if !stop.register() { let _ = DestroyWindow(hwnd); return Ok(()); }
            STATE.with(|state| *state.borrow_mut() = Some(State { shared, repaint }));
            AddClipboardFormatListener(hwnd)?;
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = RemoveClipboardFormatListener(hwnd);
            let _ = DestroyWindow(hwnd);
            STATE.with(|state| *state.borrow_mut() = None);
        }
        Ok(())
    }
}


// ---------------------------------------------------------------- [MoFeng2223/BrimDeck] 图文剪贴板图片缓存与一键再次粘贴
#[derive(Clone)]
pub struct ClipImagePreview {
    pub width: u32,
    pub height: u32,
    pub thumb: eframe::egui::ColorImage,
    pub png_path: std::path::PathBuf,
}

static CLIP_IMAGES: std::sync::OnceLock<Mutex<std::collections::HashMap<String, ClipImagePreview>>> = std::sync::OnceLock::new();
static PINNED_IMAGE_NAMES: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();

fn clip_image_cache() -> &'static Mutex<std::collections::HashMap<String, ClipImagePreview>> {
    CLIP_IMAGES.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn pinned_image_names() -> &'static Mutex<std::collections::HashSet<String>> {
    PINNED_IMAGE_NAMES.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

fn sync_pinned_image_names(items: &[Clip]) {
    let mut names = std::collections::HashSet::new();
    for item in items {
        if item.pinned {
            if let Some((_, _, path)) = parse_image_clip(&item.text) {
                if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                    names.insert(fname.to_string());
                }
            }
        }
    }
    if let Ok(mut guard) = pinned_image_names().lock() {
        *guard = names;
    }
}

/// 按最近修改时间淘汰超出 `max_unpinned`（默认 20 张）的未固定剪贴板图片 PNG。
pub fn enforce_image_dir_lru(
    dir: &std::path::Path,
    pinned_names: &std::collections::HashSet<String>,
    max_unpinned: usize,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut unpinned: Vec<(std::time::SystemTime, std::path::PathBuf, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        if pinned_names.contains(&name) {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        unpinned.push((mtime, path, name));
    }
    if unpinned.len() <= max_unpinned {
        return;
    }
    unpinned.sort_by(|a, b| b.0.cmp(&a.0));
    let evicted_names: std::collections::HashSet<String> = unpinned
        .into_iter()
        .skip(max_unpinned)
        .filter_map(|(_, path, name)| {
            let _ = std::fs::remove_file(&path);
            Some(name)
        })
        .collect();
    if !evicted_names.is_empty() {
        if let Ok(mut map) = clip_image_cache().lock() {
            map.retain(|_, v| {
                !v.png_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| evicted_names.contains(n))
            });
        }
    }
}

/// 判断剪贴板条目是否为图片记录（格式：`[图片 WxH] <path>`）。
pub fn is_image_clip(text: &str) -> bool {
    text.starts_with("[图片 ") && text.contains("] ")
}

/// 解析图片条目的尺寸与磁盘路径。
pub fn parse_image_clip(text: &str) -> Option<(u32, u32, std::path::PathBuf)> {
    let rest = text.strip_prefix("[图片 ")?;
    let (dim_str, path_str) = rest.split_once("] ")?;
    let (w_s, h_s) = dim_str.split_once('×').or_else(|| dim_str.split_once('x'))?;
    let w = w_s.trim().parse::<u32>().ok()?;
    let h = h_s.trim().parse::<u32>().ok()?;
    let mut path = std::path::PathBuf::from(path_str.trim());
    if let Some(name) = path.file_name() {
        let local = crate::model::config_dir().join("clip_images").join(name);
        if local.exists() {
            path = local;
        }
    }
    Some((w, h, path))
}

fn save_rgba_png_fast(img_buf: &image::RgbaImage, path: &std::path::Path) -> bool {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let Ok(file) = std::fs::File::create(path) else {
        return false;
    };
    let writer = std::io::BufWriter::with_capacity(64 * 1024, file);
    let enc = PngEncoder::new_with_quality(writer, CompressionType::Fast, FilterType::NoFilter);
    enc.write_image(
        img_buf.as_raw(),
        img_buf.width(),
        img_buf.height(),
        image::ExtendedColorType::Rgba8,
    )
    .is_ok()
}

fn cache_rgba_thumb_and_token(
    w: u32,
    h: u32,
    img_buf: &image::RgbaImage,
    file_path: std::path::PathBuf,
) -> String {
    let thumb_w = w.min(180);
    let thumb_h = ((h as f32 * (thumb_w as f32 / w.max(1) as f32)).round() as u32).clamp(24, 110);
    let resized = image::imageops::resize(img_buf, thumb_w, thumb_h, image::imageops::FilterType::Triangle);
    let color_img = eframe::egui::ColorImage::from_rgba_unmultiplied(
        [thumb_w as usize, thumb_h as usize],
        resized.as_raw(),
    );
    let token = format!("[图片 {w}×{h}] {}", file_path.display());
    if let Ok(mut map) = clip_image_cache().lock() {
        map.insert(
            token.clone(),
            ClipImagePreview {
                width: w,
                height: h,
                thumb: color_img,
                png_path: file_path,
            },
        );
    }
    token
}

/// 将 RGBA 像素保存为本地剪贴板图片并生成内存缩略图，返回条目文本标识（同步极速落盘）。
pub fn store_clipboard_rgba_image(w: u32, h: u32, rgba: Vec<u8>, hash: u64) -> Option<String> {
    let dir = crate::model::config_dir().join("clip_images");
    let _ = std::fs::create_dir_all(&dir);
    let file_path = dir.join(format!("clip_{w}x{h}_{hash:016x}.png"));
    let img_buf = image::RgbaImage::from_raw(w, h, rgba)?;
    if !file_path.exists() {
        let _ = save_rgba_png_fast(&img_buf, &file_path);
    }
    if let Ok(pinned) = pinned_image_names().lock() {
        enforce_image_dir_lru(&dir, &pinned, MAX_CLIP_IMAGES);
    }
    Some(cache_rgba_thumb_and_token(w, h, &img_buf, file_path))
}

/// 热路径异步落盘版：先立即生成内存缩略图并返回标识，PNG 快速压缩与 LRU 清理移交后台线程（临时文件原子 rename）。
pub fn store_clipboard_rgba_image_async(w: u32, h: u32, rgba: Vec<u8>, hash: u64) -> Option<String> {
    let dir = crate::model::config_dir().join("clip_images");
    let _ = std::fs::create_dir_all(&dir);
    let file_path = dir.join(format!("clip_{w}x{h}_{hash:016x}.png"));
    let img_buf = image::RgbaImage::from_raw(w, h, rgba)?;
    let token = cache_rgba_thumb_and_token(w, h, &img_buf, file_path.clone());
    if !file_path.exists() {
        let dir_bg = dir;
        let path_bg = file_path;
        let _ = std::thread::Builder::new()
            .name("auralsle-clip-png-save".into())
            .spawn(move || {
                let tmp_path = path_bg.with_extension("png.tmp");
                if save_rgba_png_fast(&img_buf, &tmp_path) {
                    if std::fs::rename(&tmp_path, &path_bg).is_err() {
                        let _ = std::fs::remove_file(&tmp_path);
                    }
                } else {
                    let _ = std::fs::remove_file(&tmp_path);
                }
                if let Ok(pinned) = pinned_image_names().lock() {
                    enforce_image_dir_lru(&dir_bg, &pinned, MAX_CLIP_IMAGES);
                }
            });
    }
    Some(token)
}

/// 从远端同步或手机上传的 PNG/JPEG/WebP 字节流导入剪贴板图片（≤ 5 MB），返回 `[图片 W×H] <path>`。
pub fn import_image_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > 5 * 1024 * 1024 {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let hex = crate::lan_share::protocol::sha256_hex(bytes);
    let hash = u64::from_str_radix(&hex[..16], 16).unwrap_or(0);
    store_clipboard_rgba_image(w, h, rgba.into_raw(), hash)
}

/// 热路径非阻塞导入图片字节流（缩略图即时进内存，PNG 写入与 LRU 放后台线程）。
pub fn import_image_bytes_fast(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > 5 * 1024 * 1024 {
        return None;
    }
    let decoded = image::load_from_memory(bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let hex = crate::lan_share::protocol::sha256_hex(bytes);
    let hash = u64::from_str_radix(&hex[..16], 16).unwrap_or(0);
    store_clipboard_rgba_image_async(w, h, rgba.into_raw(), hash)
}

/// 将已解码的 `DynamicImage` 直接写入系统剪贴板（避免重复 decode）。
pub fn write_decoded_image_to_clipboard(decoded: &image::DynamicImage, pre_png: Option<&[u8]>) -> bool {
    #[cfg(windows)]
    {
        let rgba = decoded.to_rgba8();
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        write_rgba_to_windows_clipboard(w, h, rgba.as_raw(), pre_png)
    }
    #[cfg(not(windows))]
    {
        let _ = (decoded, pre_png);
        false
    }
}

/// 将 PNG/JPEG/WebP 字节流直接写入系统剪贴板（同时写入 `CF_DIB` 与 `"PNG"` 格式），支持 `Ctrl+V` 即时粘贴。
pub fn write_image_bytes_to_clipboard(bytes: &[u8]) -> bool {
    #[cfg(windows)]
    {
        if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
            return false;
        }
        let Ok(decoded) = image::load_from_memory(bytes) else {
            return false;
        };
        let pre_png = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(bytes)
        } else {
            None
        };
        write_decoded_image_to_clipboard(&decoded, pre_png)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        false
    }
}

/// 将图片文件写入系统剪贴板（标记为内部来源，避免触发本地监听回环）。
pub fn write_image_file_to_clipboard(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        if let Ok(bytes) = std::fs::read(path) {
            return write_image_bytes_to_clipboard(&bytes);
        }
        if let Ok(img) = image::open(path) {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
            return write_rgba_to_windows_clipboard(w, h, rgba.as_raw(), None);
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

static CLIP_IMAGE_PENDING: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();

fn clip_image_pending() -> &'static Mutex<std::collections::HashSet<String>> {
    CLIP_IMAGE_PENDING.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

/// 获取图片剪贴板条目的缩略图（100% 内存非阻塞读取；若重启后首次访问则触发后台线程异步解码 PNG，绝不阻塞 UI 线程）。
pub fn get_clip_image_preview(text: &str) -> Option<ClipImagePreview> {
    if !is_image_clip(text) {
        return None;
    }
    if let Ok(map) = clip_image_cache().lock() {
        if let Some(found) = map.get(text) {
            return Some(found.clone());
        }
    }
    let (w, h, path) = parse_image_clip(text)?;
    if let Ok(mut pend) = clip_image_pending().lock() {
        if pend.contains(text) {
            return None;
        }
        pend.insert(text.to_owned());
    }
    let key_owned = text.to_owned();
    let _ = std::thread::Builder::new()
        .name("auralsle-clip-thumb".into())
        .spawn(move || {
            if let Ok(img) = image::open(&path) {
                let dyn_img = img.to_rgba8();
                let thumb_w = w.min(180).max(1);
                let thumb_h = ((h as f32 * (thumb_w as f32 / w.max(1) as f32)).round() as u32).clamp(24, 110);
                let resized = image::imageops::resize(&dyn_img, thumb_w, thumb_h, image::imageops::FilterType::Triangle);
                let color_img = eframe::egui::ColorImage::from_rgba_unmultiplied(
                    [thumb_w as usize, thumb_h as usize],
                    resized.as_raw(),
                );
                let prev = ClipImagePreview {
                    width: w,
                    height: h,
                    thumb: color_img,
                    png_path: path,
                };
                if let Ok(mut map) = clip_image_cache().lock() {
                    map.insert(key_owned.clone(), prev);
                }
            }
            if let Ok(mut pend) = clip_image_pending().lock() {
                pend.remove(&key_owned);
            }
        });
    None
}

/// 生成一张高质感演示图片并存入剪贴板历史（方便用户在无外部截图工具时一键体验 BrimDeck 图片剪贴板卡片与一键粘贴）。
pub fn insert_demo_image_clip(shared: &Shared) -> Option<String> {
    let (w, h) = (320u32, 180u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let seed = (now_epoch_ms() as u64) & 0xFFFF;
    for y in 0..h {
        let v = y as f32 / h as f32;
        for x in 0..w {
            let u = x as f32 / w as f32;
            let idx = ((y * w + x) * 4) as usize;
            let r = (28.0 + u * 165.0 + (v * 6.28).sin() * 24.0).clamp(0.0, 255.0) as u8;
            let g = (42.0 + (1.0 - v) * 145.0 + (u * 6.28).cos() * 22.0).clamp(0.0, 255.0) as u8;
            let b = (118.0 + u * 95.0 + v * 40.0).clamp(0.0, 255.0) as u8;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    let token = store_clipboard_rgba_image(w, h, rgba, 0xB81ADE0000 ^ seed)?;
    shared.record(&token);
    Some(token)
}

/// [MoFeng2223/BrimDeck 移植] 将文字或图片条目写回系统剪贴板，并在开启 `auto_paste` 时自动向当前活动窗口发送 `Ctrl+V` 直接完成粘贴！
#[cfg(windows)]
static LAST_EXTERNAL_FG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// 记录最近一次非灵屿本进程的可见前台窗口，确保在搜索框或岛体曾获取焦点后，
/// 点击剪贴板「一键粘贴」仍能准确把焦点交回目标应用并完成 Ctrl+V 粘贴。
#[cfg(windows)]
pub fn record_external_foreground() {
    use std::sync::atomic::Ordering;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
    };
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid != 0 && pid != std::process::id() {
            LAST_EXTERNAL_FG.store(fg.0 as isize, Ordering::Relaxed);
        }
    }
}

#[cfg(not(windows))]
pub fn record_external_foreground() {}

pub fn paste_clip_to_active_window(ctx: &eframe::egui::Context, text: &str, auto_paste: bool) {
    if is_image_clip(text) {
        #[cfg(windows)]
        {
            if let Some((_, _, path)) = parse_image_clip(text) {
                let _ = write_image_file_to_clipboard(&path);
            }
        }
        #[cfg(not(windows))]
        {
            ctx.copy_text(text.to_owned());
        }
    } else {
        #[cfg(windows)]
        {
            if !copy_history(text) {
                ctx.copy_text(text.to_owned());
            }
        }
        #[cfg(not(windows))]
        {
            ctx.copy_text(text.to_owned());
        }
    }
    if auto_paste {
        #[cfg(windows)]
        {
            let saved_fg = LAST_EXTERNAL_FG.load(std::sync::atomic::Ordering::Relaxed);
            std::thread::spawn(move || {
                use windows::Win32::Foundation::HWND;
                use windows::Win32::UI::Input::KeyboardAndMouse::{
                    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD,
                    KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
                    VK_CONTROL, VK_MENU, VK_SHIFT, VK_V,
                };
                use windows::Win32::UI::WindowsAndMessaging::{
                    AllowSetForegroundWindow, GetForegroundWindow, GetWindowThreadProcessId,
                    IsWindow, IsWindowVisible, SetForegroundWindow, ASFW_ANY,
                };

                unsafe {
                    let fg = GetForegroundWindow();
                    let mut fg_pid = 0u32;
                    if !fg.0.is_null() {
                        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
                    }
                    let need_restore = fg.0.is_null() || fg_pid == std::process::id();
                    if need_restore && saved_fg != 0 {
                        let target = HWND(saved_fg as *mut core::ffi::c_void);
                        if IsWindow(target).as_bool() && IsWindowVisible(target).as_bool() {
                            let _ = AllowSetForegroundWindow(ASFW_ANY);
                            let _ = SetForegroundWindow(target);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(95));
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(65));
                    }

                    let make_key = |vk: VIRTUAL_KEY, up: bool| INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: vk,
                                wScan: MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16,
                                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                                ..Default::default()
                            },
                        },
                    };
                    let size = std::mem::size_of::<INPUT>() as i32;

                    // 若快捷键（如 Ctrl+Shift+V）残留 Shift/Alt 按下状态，先主动抬起防止变成 Ctrl+Shift+V
                    for mod_vk in [VK_SHIFT, VK_MENU] {
                        if (GetAsyncKeyState(mod_vk.0 as i32) as u16 & 0x8000) != 0 {
                            let up = [make_key(mod_vk, true)];
                            let _ = SendInput(&up, size);
                        }
                    }

                    let ctrl_down = [make_key(VK_CONTROL, false)];
                    let _ = SendInput(&ctrl_down, size);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    let v_down = [make_key(VK_V, false)];
                    let _ = SendInput(&v_down, size);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    let v_up = [make_key(VK_V, true)];
                    let _ = SendInput(&v_up, size);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    let ctrl_up = [make_key(VK_CONTROL, true)];
                    let _ = SendInput(&ctrl_up, size);
                }
            });
        }
    }
}

#[cfg(windows)]
fn write_rgba_to_windows_clipboard(w: usize, h: usize, rgba: &[u8], pre_png: Option<&[u8]>) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    const CF_DIB_FMT: u32 = 8;

    unsafe fn set_clip_bytes(fmt: u32, data: &[u8]) -> bool {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else {
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(fmt, HANDLE(hmem.0)).is_err() {
            let _ = GlobalFree(hmem);
            return false;
        }
        true
    }

    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return false;
    }

    let png_slice = pre_png;

    let stride = (w * 3 + 3) & !3;
    let img_bytes = stride * h;
    let dib_size = 40 + img_bytes;
    let mut dib = vec![0u8; dib_size];
    dib[0..4].copy_from_slice(&(40u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(h as i32).to_le_bytes()); // bottom-up DIB
    dib[12..14].copy_from_slice(&(1u16).to_le_bytes());
    dib[14..16].copy_from_slice(&(24u16).to_le_bytes()); // 24-bit BI_RGB for universal Win32 paste
    dib[16..20].copy_from_slice(&(0u32).to_le_bytes());  // BI_RGB
    dib[20..24].copy_from_slice(&(img_bytes as u32).to_le_bytes());
    for y in 0..h {
        let src_y = h - 1 - y;
        let row_off = 40 + y * stride;
        for x in 0..w {
            let si = (src_y * w + x) * 4;
            let di = row_off + x * 3;
            dib[di] = rgba[si + 2];     // B
            dib[di + 1] = rgba[si + 1]; // G
            dib[di + 2] = rgba[si];     // R
        }
    }

    let png_fmt = clipboard_win::register_format("PNG").map(|f| f.get());
    let hist_fmt = clipboard_win::register_format(HISTORY_COPY_FORMAT).map(|f| f.get());

    unsafe {
        let mut opened = false;
        for _ in 0..20 {
            if OpenClipboard(HWND::default()).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !opened {
            return false;
        }
        let _ = EmptyClipboard();
        let ok_dib = set_clip_bytes(CF_DIB_FMT, &dib);
        let ok_png = match (png_fmt, png_slice) {
            (Some(fmt), Some(bytes)) if !bytes.is_empty() => set_clip_bytes(fmt, bytes),
            _ => false,
        };
        if let Some(fmt) = hist_fmt {
            let _ = set_clip_bytes(fmt, &[1]);
        }
        let _ = CloseClipboard();
        ok_dib || ok_png
    }
}

// ---------------------------------------------------------------- 可复用剪贴板模板片段 (`snippets.json`)
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Snippet {
    pub id: String,
    pub title: String,
    pub trigger: String,
    pub body: String,
}

fn default_snippets() -> Vec<Snippet> {
    vec![
        Snippet {
            id: "snip-daily".to_string(),
            title: "工作日报抬头".to_string(),
            trigger: "/daily".to_string(),
            body: "【工作日报 · {date}（{weekday}）】\n今日完成：\n- \n明日计划：\n- ".to_string(),
        },
        Snippet {
            id: "snip-reply".to_string(),
            title: "礼貌确认回复".to_string(),
            trigger: "/ok".to_string(),
            body: "收到，感谢同步！我已记录，会在 {time} 前确认跟进。".to_string(),
        },
        Snippet {
            id: "snip-stamp".to_string(),
            title: "时间戳备注".to_string(),
            trigger: "/now".to_string(),
            body: "[{datetime}] ".to_string(),
        },
    ]
}

static SNIPPETS_CACHE: std::sync::OnceLock<Mutex<Vec<Snippet>>> = std::sync::OnceLock::new();

fn snippets_path() -> std::path::PathBuf {
    crate::model::config_dir().join("snippets.json")
}

fn snippets_store() -> &'static Mutex<Vec<Snippet>> {
    SNIPPETS_CACHE.get_or_init(|| {
        let path = snippets_path();
        let list = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Vec<Snippet>>(&raw).ok())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(default_snippets);
        Mutex::new(list)
    })
}

pub fn snippets_snapshot() -> Vec<Snippet> {
    snippets_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn replace_snippets(mut next: Vec<Snippet>) {
    if next.is_empty() {
        next = default_snippets();
    }
    if let Ok(mut guard) = snippets_store().lock() {
        *guard = next;
        persist_snippets(&guard);
    }
}

fn persist_snippets(list: &[Snippet]) {
    let bytes = serde_json::to_vec_pretty(list).unwrap_or_default();
    let path = snippets_path();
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

pub fn add_snippet(title: &str, trigger: &str, body: &str) -> Result<Snippet, String> {
    let title = title.trim();
    let body = body.trim();
    if title.is_empty() || body.is_empty() {
        return Err("模板标题与内容不能为空".to_string());
    }
    let trig = if trigger.trim().is_empty() {
        format!("/{}", title.chars().take(8).collect::<String>())
    } else {
        trigger.trim().to_string()
    };
    let snip = Snippet {
        id: format!("snip-{}", now_epoch_ms()),
        title: title.to_string(),
        trigger: trig,
        body: body.to_string(),
    };
    if let Ok(mut guard) = snippets_store().lock() {
        guard.insert(0, snip.clone());
        persist_snippets(&guard);
    }
    Ok(snip)
}

pub fn remove_snippet(id: &str) -> bool {
    if let Ok(mut guard) = snippets_store().lock() {
        let before = guard.len();
        guard.retain(|s| s.id != id);
        if guard.len() != before {
            persist_snippets(&guard);
            return true;
        }
    }
    false
}

/// 展开 `{date}` / `{time}` / `{datetime}` / `{weekday}` 动态占位符。
pub fn expand_snippet_template(body: &str, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::Datelike;
    let date = now.format("%Y-%m-%d").to_string();
    let time = now.format("%H:%M").to_string();
    let datetime = now.format("%Y-%m-%d %H:%M").to_string();
    let weekday = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
        [now.weekday().num_days_from_monday() as usize];
    body.replace("{datetime}", &datetime)
        .replace("{date}", &date)
        .replace("{time}", &time)
        .replace("{weekday}", weekday)
}

/// 展开模板变量并支持 `{clipboard}` / `{{clipboard}}` 插入当前剪贴板文本。
pub fn expand_snippet_with_clipboard(
    body: &str,
    now: chrono::DateTime<chrono::Local>,
    clipboard_text: &str,
) -> String {
    expand_snippet_template(body, now)
        .replace("{{clipboard}}", clipboard_text)
        .replace("{clipboard}", clipboard_text)
}

/// 剪贴板万能秒算与格式转换结果（零联网离线识别）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OmniConvertResult {
    pub badge: String,
    pub copy_value: String,
    pub swatch_rgb: Option<[u8; 3]>,
}

fn fmt_num_clean(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if (v - v.round()).abs() < 1e-6 && v.abs() < 1e12 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn parse_leading_number_and_unit(s: &str) -> Option<(f64, String)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start_num = i;
    let mut saw_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            i += 1;
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
            i += 1;
        } else {
            break;
        }
    }
    if i == start_num {
        return None;
    }
    let num: f64 = s[..i].parse().ok()?;
    let unit = s[i..].trim().to_ascii_lowercase();
    (!unit.is_empty()).then_some((num, unit))
}

struct ArithParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ArithParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b'+') => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_factor()?;
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_factor()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_factor()?;
                    if rhs.abs() < 1e-12 {
                        return None;
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_factor(&mut self) -> Option<f64> {
        self.skip_ws();
        match self.bytes.get(self.pos) {
            Some(b'(') => {
                self.pos += 1;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.bytes.get(self.pos) != Some(&b')') {
                    return None;
                }
                self.pos += 1;
                Some(v)
            }
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_factor()?)
            }
            Some(b'+') => {
                self.pos += 1;
                self.parse_factor()
            }
            _ => {
                let start = self.pos;
                let mut saw_dot = false;
                while self.pos < self.bytes.len() {
                    let b = self.bytes[self.pos];
                    if b.is_ascii_digit() {
                        self.pos += 1;
                    } else if b == b'.' && !saw_dot {
                        saw_dot = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return None;
                }
                std::str::from_utf8(&self.bytes[start..self.pos]).ok()?.parse().ok()
            }
        }
    }
}

fn eval_simple_arith(s: &str) -> Option<f64> {
    if !s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'*' | b'/' | b'(' | b')' | b' ')) {
        return None;
    }
    if !s.bytes().any(|b| matches!(b, b'+' | b'-' | b'*' | b'/')) {
        return None;
    }
    // 排除 YYYY-MM-DD 日期误触发
    if s.len() >= 10
        && s.as_bytes()[..4].iter().all(|b| b.is_ascii_digit())
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
    {
        return None;
    }
    let mut p = ArithParser { bytes: s.as_bytes(), pos: 0 };
    let val = p.parse_expr()?;
    p.skip_ws();
    if p.pos != p.bytes.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn omni_convert(text: &str) -> Option<OmniConvertResult> {
    let s = text.trim();
    if s.is_empty() || s.contains('\n') || s.chars().count() > 64 {
        return None;
    }
    // 1. Hex color #RGB / #RRGGBB
    if let Some(hex) = s.strip_prefix('#') {
        if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let rgb = if hex.len() == 3 {
                let b = hex.as_bytes();
                let r = u8::from_str_radix(&format!("{}{}", b[0] as char, b[0] as char), 16).ok()?;
                let g = u8::from_str_radix(&format!("{}{}", b[1] as char, b[1] as char), 16).ok()?;
                let bl = u8::from_str_radix(&format!("{}{}", b[2] as char, b[2] as char), 16).ok()?;
                Some([r, g, bl])
            } else if hex.len() == 6 {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let bl = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some([r, g, bl])
            } else {
                None
            };
            if let Some([r, g, b]) = rgb {
                let out = format!("rgb({r}, {g}, {b})");
                return Some(OmniConvertResult {
                    badge: format!("{s} → {out}"),
                    copy_value: out,
                    swatch_rgb: Some([r, g, b]),
                });
            }
        }
    }
    // 2. Unix timestamp (10-digit s or 13-digit ms)
    if s.bytes().all(|b| b.is_ascii_digit()) {
        if s.len() == 10 {
            if let Ok(ts) = s.parse::<i64>() {
                if (1_000_000_000..=4_102_444_800).contains(&ts) {
                    if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
                        let out = dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string();
                        return Some(OmniConvertResult {
                            badge: format!("🕒 {out}"),
                            copy_value: out,
                            swatch_rgb: None,
                        });
                    }
                }
            }
        } else if s.len() == 13 {
            if let Ok(ms) = s.parse::<i64>() {
                if (1_000_000_000_000..=4_102_444_800_000).contains(&ms) {
                    if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                        let out = dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string();
                        return Some(OmniConvertResult {
                            badge: format!("🕒 {out}"),
                            copy_value: out,
                            swatch_rgb: None,
                        });
                    }
                }
            }
        }
    }
    // 3. Currency prefix symbols ($ / € / £ / ¥)
    for (sym, rate, out_sym) in [
        ("$", 7.25_f64, "¥"),
        ("€", 7.85_f64, "¥"),
        ("£", 9.15_f64, "¥"),
        ("¥", 1.0_f64 / 7.25_f64, "$"),
    ] {
        if let Some(rest) = s.strip_prefix(sym) {
            if let Ok(v) = rest.trim().replace(',', "").parse::<f64>() {
                if v.is_finite() && v > 0.0 {
                    let conv = fmt_num_clean(v * rate);
                    return Some(OmniConvertResult {
                        badge: format!("💱 {s} ≈ {out_sym}{conv}"),
                        copy_value: conv,
                        swatch_rgb: None,
                    });
                }
            }
        }
    }
    // 4. Number + unit / currency suffix
    if let Some((num, unit)) = parse_leading_number_and_unit(s) {
        let converted = match unit.as_str() {
            "usd" => Some((format!("≈ ¥{}", fmt_num_clean(num * 7.25)), fmt_num_clean(num * 7.25), "💱")),
            "eur" => Some((format!("≈ ¥{}", fmt_num_clean(num * 7.85)), fmt_num_clean(num * 7.85), "💱")),
            "gbp" => Some((format!("≈ ¥{}", fmt_num_clean(num * 9.15)), fmt_num_clean(num * 9.15), "💱")),
            "jpy" => Some((format!("≈ ¥{}", fmt_num_clean(num * 0.048)), fmt_num_clean(num * 0.048), "💱")),
            "cm" => Some((format!("{} in", fmt_num_clean(num / 2.54)), fmt_num_clean(num / 2.54), "📏")),
            "in" | "inch" | "inches" => Some((format!("{} cm", fmt_num_clean(num * 2.54)), fmt_num_clean(num * 2.54), "📏")),
            "kg" => Some((format!("{} lb", fmt_num_clean(num * 2.20462)), fmt_num_clean(num * 2.20462), "⚖")),
            "lb" | "lbs" => Some((format!("{} kg", fmt_num_clean(num / 2.20462)), fmt_num_clean(num / 2.20462), "⚖")),
            "km" => Some((format!("{} mi", fmt_num_clean(num * 0.621371)), fmt_num_clean(num * 0.621371), "📏")),
            "mi" => Some((format!("{} km", fmt_num_clean(num / 0.621371)), fmt_num_clean(num / 0.621371), "📏")),
            "f" | "°f" => {
                let c = (num - 32.0) * 5.0 / 9.0;
                Some((format!("{} °C", fmt_num_clean(c)), fmt_num_clean(c), "🌡"))
            }
            "c" | "°c" => {
                let f = num * 9.0 / 5.0 + 32.0;
                Some((format!("{} °F", fmt_num_clean(f)), fmt_num_clean(f), "🌡"))
            }
            "mb" => Some((format!("{} GB", fmt_num_clean(num / 1024.0)), fmt_num_clean(num / 1024.0), "💾")),
            "gb" => Some((format!("{} MB", fmt_num_clean(num * 1024.0)), fmt_num_clean(num * 1024.0), "💾")),
            _ => None,
        };
        if let Some((disp, val, ic)) = converted {
            return Some(OmniConvertResult {
                badge: format!("{ic} {s} {disp}"),
                copy_value: val,
                swatch_rgb: None,
            });
        }
    }
    // 5. Simple arithmetic
    if let Some(val) = eval_simple_arith(s) {
        let out = fmt_num_clean(val);
        if !out.is_empty() && out != s {
            return Some(OmniConvertResult {
                badge: format!("🧮 = {out}"),
                copy_value: out,
                swatch_rgb: None,
            });
        }
    }
    None
}

pub fn extract_first_url(text: &str) -> Option<String> {
    let mut best: Option<&str> = None;
    for scheme in ["https://", "http://"] {
        if let Some(pos) = text.find(scheme) {
            let sub = &text[pos..];
            let end = sub
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '"' | '\'' | '<' | '>' | '`' | '，' | '。' | '！' | '？' | '；' | '】' | '）' | '」' | '』'
                        )
                })
                .unwrap_or(sub.len());
            let mut candidate = sub[..end].trim_end_matches(|c: char| {
                matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
            });
            if candidate.len() > scheme.len() + 3 {
                // Keep balanced closing paren if URL legitimately has one
                if let Some(prev) = best {
                    if prev.len() >= candidate.len() {
                        continue;
                    }
                }
                if candidate.contains('(') && !candidate.contains(')') && sub.len() > candidate.len() && sub.as_bytes()[candidate.len()] == b')' {
                    candidate = &sub[..candidate.len() + 1];
                }
                best = Some(candidate);
            }
        }
    }
    if let Some(u) = best {
        return Some(u.to_owned());
    }
    // 支持无协议头的裸域名链接（如 github.com/owner/repo、www.bilibili.com/video/...、b23.tv/AbC）
    const KNOWN_TLDS: &[&str] = &[
        "com", "cn", "net", "org", "io", "dev", "app", "tv", "me", "cc", "gg", "ai", "edu", "gov",
        "co", "xyz", "top", "vip", "site", "rs", "sh", "uk", "jp", "de", "fr", "kr", "hk", "tw", "be",
    ];
    for raw in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '<' | '>' | '`' | '，' | '。' | '！' | '？' | '；' | '【' | '】' | '（' | '）' | '「' | '」' | '『' | '』'
            )
    }) {
        let candidate = raw.trim_end_matches(|c: char| {
            matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}')
        });
        if candidate.len() < 5
            || candidate.starts_with('/')
            || candidate.contains('@')
            || candidate.contains('\\')
        {
            continue;
        }
        let bytes = candidate.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            continue;
        }
        let (host_port, has_path) = match candidate.find('/') {
            Some(s) => (&candidate[..s], s > 0),
            None => (candidate, false),
        };
        let host = host_port.split(':').next().unwrap_or(host_port).to_ascii_lowercase();
        let Some((_, tld)) = host.rsplit_once('.') else { continue };
        if !KNOWN_TLDS.contains(&tld) {
            continue;
        }
        let is_www = host.starts_with("www.") && host.len() > 6;
        let is_short_known = matches!(
            host.as_str(),
            "github.com" | "b23.tv" | "youtu.be" | "x.com" | "t.co" | "docs.rs"
        );
        if is_www || has_path || is_short_known {
            return Some(format!("https://{candidate}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_first_url_handles_bare_and_mobile_share_text() {
        assert_eq!(
            extract_first_url("https://example.com/a?b=1"),
            Some("https://example.com/a?b=1".to_owned())
        );
        assert_eq!(
            extract_first_url("【好视频】 https://b23.tv/AbC123） 快来看！"),
            Some("https://b23.tv/AbC123".to_owned())
        );
        assert_eq!(
            extract_first_url("链接：http://192.168.1.5:8080/test，请打开。"),
            Some("http://192.168.1.5:8080/test".to_owned())
        );
        assert_eq!(
            extract_first_url("github.com/haop2922-ai/AudioMixing"),
            Some("https://github.com/haop2922-ai/AudioMixing".to_owned())
        );
        assert_eq!(
            extract_first_url("看看这个 www.bilibili.com/video/BV1xx，挺好的"),
            Some("https://www.bilibili.com/video/BV1xx".to_owned())
        );
        assert_eq!(
            extract_first_url("b23.tv/AbC"),
            Some("https://b23.tv/AbC".to_owned())
        );
        assert_eq!(extract_first_url("foo@github.com"), None);
        assert_eq!(extract_first_url("foo.rs"), None);
        assert_eq!(extract_first_url(r"C:\a.com\b"), None);
        assert_eq!(extract_first_url("纯文本没有任何网址"), None);
    }

    #[cfg(windows)]
    #[test]
    fn dropping_the_watcher_ends_the_listener_thread(){
        // 先停后启和启动后再停两种顺序都必须让线程退出，不能留下常驻的监听窗口。
        for stop_first in [true,false] {
            let stop=Arc::new(win::Stop::default());let thread_stop=stop.clone();
            let shared=Shared{history:Default::default(),enabled:Arc::new(AtomicBool::new(false))};
            if stop_first {stop.request();}
            let (done,finished)=std::sync::mpsc::channel();
            std::thread::spawn(move||{let _=win::run(shared,Box::new(||{}),&thread_stop);let _=done.send(());});
            if !stop_first {std::thread::sleep(std::time::Duration::from_millis(200));stop.request();}
            finished.recv_timeout(std::time::Duration::from_secs(3)).expect("监听线程应在停止后退出");
        }
    }

    #[test]
    fn history_copy_preserves_order_but_external_copy_promotes() {
        let shared = Shared { history: Default::default(), enabled: Arc::new(AtomicBool::new(true)) };
        shared.lock().items.clear();
        shared.record("较早的一条");
        shared.record("最近的一条");
        let before = shared.lock().items.clone();
        assert!(!shared.record_update("较早的一条", true));
        assert_eq!(shared.lock().items, before);
        assert!(shared.record_update("较早的一条", false));
        assert_eq!(shared.lock().items[0].text, "较早的一条");
    }
    #[test]
    fn history_dedupes_caps_and_keeps_pins() {
        let mut h = History::default();
        assert!(!h.push("   \n", "09:00"), "空白不记录");
        assert!(h.push("a", "09:00") && h.push("b", "09:01"));
        assert!(!h.push("b", "09:02"), "与最新一条相同不重复记录");
        assert!(h.push("a", "09:03"));
        assert_eq!(h.items.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(h.items[0].at, "09:03");
        h.items[1].pinned = true; // b
        assert_eq!(h.toggle_top("a"), Some(true));
        assert_eq!(h.toggle_top("b"), Some(true));
        for i in 0..(MAX_RECENT + 5) { h.push(&format!("n{i}"), "10:00"); }
        assert_eq!(h.items.iter().filter(|c| !c.pinned).count(), MAX_RECENT);
        assert_eq!(h.toggle_top("a"), None, "仅置顶的仍受最近历史上限约束");
        let first = &h.display_items()[0];
        assert!(first.text == "b" && first.pinned && first.top_order.is_some(), "固定的不会被挤掉");
        h.clear_recent();
        assert_eq!(h.items.len(), 1);
        assert!(!h.push(&"x".repeat(MAX_CHARS + 1), "10:00"), "超长内容不记录");
    }

    #[test]
    fn reopening_restores_history_and_respects_manual_cleanup() {
        let path = std::env::temp_dir().join(format!("auralsle-clip-{}.json", std::process::id()));
        std::fs::write(&path, br#"[{"text":"old","at":"08:00"}]"#).unwrap();
        let mut history = History::load_from(path.clone());
        assert!(history.items[0].pinned);
        assert_eq!(history.items[0].top_order, None, "旧固定记录升级后默认不置顶");
        history.push("临时置顶", "09:00");
        history.push("删除", "09:01");
        assert_eq!(history.toggle_top("old"), Some(true));
        assert_eq!(history.toggle_top("临时置顶"), Some(true));
        history.remove(0);
        let mut reopened = History::load_from(path.clone());
        assert_eq!(reopened.items, history.items);
        assert_eq!(reopened.display_items()[0].text, "临时置顶");
        assert_eq!(reopened.display_items()[1].text, "old");
        reopened.clear_recent();
        let final_history = History::load_from(path.clone());
        assert_eq!(final_history.items.len(), 1);
        assert_eq!(final_history.items[0].text, "old");
        assert!(final_history.items[0].top_order.is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn clipboard_top_uses_record_identity_and_preserves_copy_order() {
        let mut history = History::default();
        for text in ["a", "b", "c"] {
            history.push(text, "09:00");
        }
        let selected = history.display_items()[1].text.clone();
        history.push("d", "09:00");
        assert_eq!(history.toggle_top(&selected), Some(true));
        assert_eq!(history.toggle_top("a"), Some(true));
        let visible = |history: &History| {
            history.display_items().into_iter().map(|clip| clip.text).collect::<Vec<_>>()
        };
        assert_eq!(visible(&history), ["a", "b", "d", "c"]);
        assert!(history.push("b", "09:01"));
        assert_eq!(history.items[0].text, "b");
        assert_eq!(history.items[0].at, "09:01");
        assert_eq!(visible(&history), ["a", "b", "d", "c"]);
        assert_eq!(history.toggle_top("a"), Some(false));
        assert_eq!(visible(&history), ["b", "d", "c", "a"]);
        assert_eq!(history.toggle_top("b"), Some(false));
        assert_eq!(visible(&history), ["b", "d", "c", "a"]);
    }

    #[test]
    fn pinned_round_trip_and_preview() {
        let mut h = History::default();
        h.push("第一行\n第二行  末尾", "08:00");
        h.push("临时", "08:01");
        h.items[1].pinned = true;
        let back = History::from_json(&h.to_json());
        assert_eq!(back.items, h.items);
        assert_eq!(preview(&back.items[1].text), "第一行 第二行 末尾");
        assert!(History::from_json(b"not json").items.is_empty());
    }

    #[test]
    fn secret_detection_masks_never_persists_and_expires() {
        let token = "sk-proj-abcdefghijklmnopqrstuvwxyz123456";
        assert_eq!(detect_sensitive_secret(token), Some("API Key"));
        assert_eq!(
            detect_sensitive_secret("ghp_1234567890abcdefghij123456"),
            Some("GitHub Token")
        );
        assert_eq!(
            detect_sensitive_secret("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.signaturepart"),
            Some("JWT")
        );
        let masked = mask_secret_preview(token, "API Key");
        assert!(!masked.contains("abcdef"));
        assert!(masked.contains("API Key"));

        let mut h = History::default();
        assert!(!h.push_with_secret_mode(token, "12:00", 1, 60));
        assert!(h.items.is_empty());

        assert!(h.push_with_secret_mode(token, "12:00", 0, 1));
        assert_eq!(h.items.len(), 1);
        assert!(!h.toggle_pin(0), "敏感凭据禁止固定收藏");
        assert_eq!(h.toggle_top(token), None, "敏感凭据禁止置顶");
        let persisted = String::from_utf8_lossy(&h.to_json()).to_string();
        assert!(!persisted.contains(token), "敏感凭据绝不能序列化落盘");

        h.items[0].expires_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
        assert!(h.purge_expired());
        assert!(h.items.is_empty());
    }

    #[test]
    fn snippet_template_expands_placeholders() {
        use chrono::TimeZone;
        let dt = chrono::Local
            .with_ymd_and_hms(2026, 12, 23, 14, 5, 0)
            .single()
            .unwrap();
        let out = expand_snippet_template("日期={date} 时间={time} 全={datetime} {weekday}", dt);
        assert_eq!(out, "日期=2026-12-23 时间=14:05 全=2026-12-23 14:05 周三");
    }

    #[test]
    fn image_lru_evicts_oldest_unpinned_over_20() {
        let dir = std::env::temp_dir().join(format!("auralsle-img-lru-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut pinned = std::collections::HashSet::new();
        pinned.insert("pinned_00.png".to_string());
        std::fs::write(dir.join("pinned_00.png"), b"p").unwrap();
        for i in 0..24u32 {
            let p = dir.join(format!("clip_{i:02}.png"));
            std::fs::write(&p, format!("d{i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        enforce_image_dir_lru(&dir, &pinned, MAX_CLIP_IMAGES);
        let remaining: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        assert!(remaining.contains(&"pinned_00.png".to_string()));
        assert_eq!(remaining.len(), MAX_CLIP_IMAGES + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn omni_converter_and_clipboard_snippet_expansion_work() {
        let hex = omni_convert("#38BDF8").unwrap();
        assert_eq!(hex.copy_value, "rgb(56, 189, 248)");
        assert_eq!(hex.swatch_rgb, Some([56, 189, 248]));

        let ts10 = omni_convert("1735689600").unwrap();
        assert!(ts10.copy_value.contains("2025") || ts10.copy_value.contains("2024"));
        let ts13 = omni_convert("1735689600000").unwrap();
        assert_eq!(ts10.copy_value, ts13.copy_value);

        let usd = omni_convert("$19.9").unwrap();
        assert!(usd.badge.contains('¥'));

        let cm = omni_convert("2.54 cm").unwrap();
        assert_eq!(cm.copy_value, "1");

        let f = omni_convert("77 F").unwrap();
        assert_eq!(f.copy_value, "25");

        let arith = omni_convert("(12 + 8) * 3").unwrap();
        assert_eq!(arith.copy_value, "60");

        // 日期格式绝不误触发算术
        assert!(omni_convert("2026-12-29").is_none());

        let dt = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 29, 10, 30, 0)
            .single()
            .unwrap();
        let ex = expand_snippet_with_clipboard("日期 {date} · 内容 {clipboard}", dt, "Hello");
        assert_eq!(ex, "日期 2026-12-29 · 内容 Hello");
    }
}
