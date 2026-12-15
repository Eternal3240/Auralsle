//! 豆包桌面端 (`Doubao.exe`) 工作状态实时检测（参考 `fly-island` `doubao-sessions` 实现）。
//!
//! 豆包桌面端是 Chromium / Electron 单窗口应用，不开放 DevTools 调试端口且本地库加密，
//! 因此通过两步无侵入检测工作状态：
//! 1. `EnumWindows` 枚举 `Doubao.exe` 顶层窗口（`QueryFullProcessImageNameW` + Toolhelp 映像名兜底），
//!    从窗口标题 `<会话名> - 豆包` / `<会话名> - Doubao` 提取当前对话标题；
//! 2. 通过 Windows UI Automation (`IUIAutomation`) 遍历无障碍树，综合三个信号判定是否在生成：
//!    - 正在运行的工具卡片计时跳动（`已处理 X 秒` / `已处理 X 分 Y 秒`）；
//!    - 生成中的停止按钮（`停止生成` / `停止回答` / `Stop...`，排除 `停止朗读` / `停止播放`）；
//!    - 可访问文本字数增长 + 25 秒静默窗口 + 停止键消失确认期；
//!    - 同屏出现 `允许` + `拒绝` 审批按钮对时上报 `AgentState::Approval`。

use crate::agent::protocol::{agent_states, msg_type, NoticeMessage};

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::mem::size_of;
    use std::path::Path;
    use std::sync::{Mutex, PoisonError};
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::core::{Interface, PWSTR, VARIANT};
    use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
        IUIAutomationElement, TreeScope_Descendants, UIA_ButtonControlTypeId,
        UIA_ControlTypePropertyId, UIA_NamePropertyId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };

    const PROCESS: &str = "Doubao.exe";
    const SUFFIX_ZH: &str = " - 豆包";
    const SUFFIX_EN: &str = " - Doubao";
    const MIN_WINDOW: i32 = 200;
    const TITLE_LIMIT: usize = 200;
    const MAX_NODES: i32 = 1200;
    const MAX_BUTTONS: i32 = 512;
    const MOVE_CHARS: usize = 4;
    const QUIET_MS: i64 = 25_000;
    const STOP_SETTLE_MS: i64 = 3_000;
    const STOP_MEMORY_MIN_MS: i64 = STOP_SETTLE_MS * 2;
    const BACKGROUND_SCAN_MS: i64 = 9_000;
    const POLL_GAP_MS: i64 = 3_000;
    const KEEP_CLOSED_MS: i64 = 5 * 60 * 1000;
    const WORKING_HEARTBEAT_MS: i64 = 30_000;
    const CONNECTION_TIMEOUT_MS: u32 = 2_000;
    const SESSION_ID: &str = "doubao";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Signature {
        #[allow(dead_code)]
        nodes: i32,
        chars: usize,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Busy {
        seconds: i64,
        cards: usize,
    }

    #[derive(Clone)]
    struct Observed {
        buttons: Vec<String>,
        signature: Signature,
    }

    impl Observed {
        fn stopping(&self) -> bool {
            stop_button(&self.buttons)
        }

        fn awaiting(&self) -> Option<String> {
            awaiting_approval(&self.buttons)
        }

        fn busy(&self) -> Option<Busy> {
            let labels: Vec<&str> = self
                .buttons
                .iter()
                .filter(|name| name.trim_start().starts_with("已处理"))
                .map(|name| name.trim())
                .collect();
            if labels.is_empty() {
                return None;
            }
            let mut total = 0;
            let mut readable = 0;
            for label in &labels {
                if let Some(seconds) = seconds_in(label) {
                    total += seconds;
                    readable += 1;
                }
            }
            (readable > 0).then_some(Busy {
                seconds: total,
                cards: labels.len(),
            })
        }
    }

    fn seconds_in(label: &str) -> Option<i64> {
        let after = label.trim_start().strip_prefix("已处理")?;
        if !after.contains(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let mut total = 0;
        let mut rest = after;
        for (unit, scale) in [('时', 3600), ('分', 60)] {
            if let Some((head, tail)) = rest.split_once(unit) {
                total += parse_digits(head)? * scale;
                rest = tail;
            }
        }
        let seconds = match parse_digits(rest) {
            Some(s) => s,
            None if rest.trim().is_empty() => 0,
            None => return None,
        };
        Some(total + seconds)
    }

    fn parse_digits(text: &str) -> Option<i64> {
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        digits.parse().ok()
    }

    fn stop_button(names: &[String]) -> bool {
        names.iter().any(|name| {
            let name = name.trim();
            let lower = name.to_ascii_lowercase();
            let talking = name.starts_with("停止播放")
                || name.starts_with("停止朗读")
                || lower.starts_with("stop read")
                || lower.starts_with("stop play");
            !talking && (name.starts_with("停止") || lower.starts_with("stop"))
        })
    }

    fn awaiting_approval(names: &[String]) -> Option<String> {
        let ask = names.iter().find(|name| {
            let name = name.trim();
            name == "允许" || (name.starts_with("允许") && !name.contains("全部"))
        })?;
        let deny = names.iter().find(|name| name.trim() == "拒绝")?;
        Some(format!("{} | {}", ask.trim(), deny.trim()))
    }

    fn verdict(previous: Option<bool>, stop: bool, moved: bool, quiet: i64) -> bool {
        stop || moved || (previous == Some(true) && quiet < QUIET_MS)
    }

    fn stop_memory(scan_gap_ms: i64) -> i64 {
        (scan_gap_ms * 3 + 2_000).max(STOP_MEMORY_MIN_MS)
    }

    fn spell_duration(ms: i64) -> String {
        let secs = (ms.max(0) / 1000) as u64;
        match secs {
            0..=59 => format!("{secs} 秒"),
            60..=3599 => format!("{} 分 {:02} 秒", secs / 60, secs % 60),
            _ => format!("{} 小时 {} 分", secs / 3600, secs % 3600 / 60),
        }
    }

    fn finished_body(started_at: i64, finished_at: i64) -> String {
        if started_at > 0 && finished_at > started_at {
            format!("这一轮写完了，用了 {}", spell_duration(finished_at - started_at))
        } else {
            "这一轮写完了".to_string()
        }
    }

    fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    fn com_init() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        });
    }

    thread_local! {
        static AUTOMATION: std::cell::RefCell<Option<IUIAutomation>> =
            const { std::cell::RefCell::new(None) };
    }

    fn automation() -> Option<IUIAutomation> {
        com_init();
        AUTOMATION.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                let created: Option<IUIAutomation> =
                    unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();
                if let Some(instance) = &created {
                    if let Ok(typed) = instance.cast::<IUIAutomation2>() {
                        let _ = unsafe { typed.SetConnectionTimeout(CONNECTION_TIMEOUT_MS) };
                    }
                }
                *slot = created;
            }
            slot.clone()
        })
    }

    fn tree_cache(ui: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
        let cache = unsafe { ui.CreateCacheRequest() }.ok()?;
        unsafe {
            cache.AddProperty(UIA_NamePropertyId).ok()?;
            cache.AddProperty(UIA_ControlTypePropertyId).ok()?;
        }
        Some(cache)
    }

    fn cached_name(element: &IUIAutomationElement) -> Option<String> {
        let name = unsafe { element.CachedName() }.ok()?.to_string();
        (!name.is_empty()).then_some(name)
    }

    fn button_names(
        ui: &IUIAutomation,
        root: &IUIAutomationElement,
        cache: &IUIAutomationCacheRequest,
    ) -> Vec<String> {
        let value = VARIANT::from(UIA_ButtonControlTypeId.0);
        let Ok(condition) = (unsafe {
            ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &value)
        }) else {
            return Vec::new();
        };
        let Ok(found) = (unsafe {
            root.FindAllBuildCache(TreeScope_Descendants, &condition, cache)
        }) else {
            return Vec::new();
        };
        let length = unsafe { found.Length() }.unwrap_or(0).clamp(0, MAX_BUTTONS);
        let mut buttons = Vec::new();
        for index in 0..length {
            if let Ok(element) = unsafe { found.GetElement(index) } {
                if let Some(name) = cached_name(&element) {
                    buttons.push(name);
                }
            }
        }
        buttons
    }

    fn observe_uia(hwnd: isize) -> Option<Observed> {
        let h = HWND(hwnd as *mut _);
        if unsafe { IsIconic(h).as_bool() } || !unsafe { IsWindowVisible(h).as_bool() } {
            return None;
        }
        let ui = automation()?;
        let root = unsafe { ui.ElementFromHandle(h) }.ok()?;
        let cache = tree_cache(&ui)?;
        let cond = unsafe { ui.CreateTrueCondition() }.ok()?;
        let found = unsafe { root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache) }.ok()?;
        let length = unsafe { found.Length() }.unwrap_or(0).clamp(0, MAX_NODES);

        let mut nodes = 0;
        let mut chars = 0;
        for index in 0..length {
            let Ok(element) = (unsafe { found.GetElement(index) }) else {
                continue;
            };
            nodes += 1;
            chars += cached_name(&element).map_or(0, |name| name.chars().count());
        }
        if nodes == 0 {
            return None;
        }
        Some(Observed {
            buttons: button_names(&ui, &root, &cache),
            signature: Signature { nodes, chars },
        })
    }

    #[derive(Clone)]
    struct Seen {
        hwnd: isize,
        title: String,
        has_suffix: bool,
    }

    fn conversation_title(window_title: &str) -> Option<(String, bool)> {
        let raw = window_title.trim();
        if let Some(body) = raw
            .strip_suffix(SUFFIX_ZH)
            .or_else(|| raw.strip_suffix(SUFFIX_EN))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some((body.chars().take(TITLE_LIMIT).collect(), true));
        }
        if raw == "豆包" || raw.eq_ignore_ascii_case("doubao") {
            return Some(("豆包对话".to_string(), false));
        }
        None
    }

    unsafe fn window_title(hwnd: HWND) -> String {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let written = GetWindowTextW(hwnd, &mut buffer);
        if written <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buffer[..written as usize])
    }

    unsafe fn process_exe(pid: u32) -> Option<String> {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(process);
        if result.is_err() || size == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }

    fn process_images() -> HashMap<u32, String> {
        let mut images = HashMap::new();
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return images;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
        while more {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            let name = name.trim_end_matches('\0');
            if !name.is_empty() {
                images.insert(entry.th32ProcessID, name.to_string());
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
        }
        let _ = unsafe { CloseHandle(snapshot) };
        images
    }

    fn is_doubao_pid(pid: u32, images: &mut Option<HashMap<u32, String>>) -> bool {
        if let Some(path) = unsafe { process_exe(pid) } {
            return Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(PROCESS));
        }
        images
            .get_or_insert_with(process_images)
            .get(&pid)
            .is_some_and(|name| name.eq_ignore_ascii_case(PROCESS))
    }

    fn scan_windows() -> Vec<Seen> {
        struct Search {
            found: Vec<Seen>,
            images: Option<HashMap<u32, String>>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let search = unsafe { &mut *(lparam.0 as *mut Search) };
            let title = unsafe { window_title(hwnd) };
            if let Some((conversation, has_suffix)) = conversation_title(&title) {
                if !has_suffix {
                    let mut rect = RECT::default();
                    let sized = unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok();
                    let w = if sized { rect.right - rect.left } else { 0 };
                    let h = if sized { rect.bottom - rect.top } else { 0 };
                    if !unsafe { IsWindowVisible(hwnd).as_bool() }
                        || w < MIN_WINDOW
                        || h < MIN_WINDOW
                    {
                        return BOOL(1);
                    }
                }
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
                if is_doubao_pid(pid, &mut search.images) {
                    search.found.push(Seen {
                        hwnd: hwnd.0 as isize,
                        title: conversation,
                        has_suffix,
                    });
                }
            }
            BOOL(1)
        }
        let mut search = Search {
            found: Vec::new(),
            images: None,
        };
        let _ = unsafe {
            EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize))
        };
        search.found
    }

    fn best_window(windows: &[Seen], foreground: isize) -> Option<&Seen> {
        let preferred: Vec<&Seen> = windows.iter().filter(|w| w.has_suffix).collect();
        let pool: Vec<&Seen> = if preferred.is_empty() {
            windows.iter().collect()
        } else {
            preferred
        };
        pool.iter()
            .find(|w| w.hwnd == foreground)
            .or_else(|| pool.iter().min_by_key(|w| w.hwnd))
            .copied()
    }

    struct Tracked {
        hwnd: Option<isize>,
        title: String,
        last_seen: i64,
        generating: Option<bool>,
        signature: Option<Signature>,
        busy: Option<Busy>,
        active_at: i64,
        scanned_at: i64,
        was_foreground: bool,
        stop_at: i64,
        gone_at: i64,
        waiting: Option<String>,
        started_at: i64,
        wrote: bool,
        poll_ms: i64,
        last_emitted_state: Option<&'static str>,
        last_emitted_title: String,
        last_emitted_at: i64,
    }

    static TRACKED: Mutex<Option<Tracked>> = Mutex::new(None);

    fn scan_due(entry: &Tracked, foreground: isize, now: i64) -> bool {
        match entry.hwnd {
            None => false,
            Some(hwnd) => hwnd == foreground || now - entry.scanned_at >= BACKGROUND_SCAN_MS,
        }
    }

    fn watch(entry: &mut Tracked, observed: Option<&Observed>, foreground: isize, now: i64) {
        let Some(hwnd) = entry.hwnd else {
            return;
        };
        let frontmost = hwnd == foreground;
        let just_returned = frontmost && !entry.was_foreground;
        entry.was_foreground = frontmost;
        entry.scanned_at = now;
        let Some(seen) = observed else {
            return;
        };
        let signature = seen.signature;
        let stopping = seen.stopping();
        let was_waiting = entry.waiting.is_some();
        entry.waiting = seen.awaiting();

        if just_returned {
            entry.signature = Some(signature);
            entry.busy = seen.busy();
            if stopping {
                entry.stop_at = now;
                entry.gone_at = 0;
            }
            if entry.generating.is_none() {
                entry.generating = Some(stopping);
                entry.active_at = now;
                if stopping {
                    entry.started_at = now;
                    entry.wrote = false;
                }
            }
            return;
        }

        let busy = seen.busy();
        let was_busy = entry.busy.is_some();
        let busy_ticking = match (&entry.busy, &busy) {
            (Some(last), Some(current)) => {
                current.seconds > last.seconds || current.cards > last.cards
            }
            (None, Some(_)) => true,
            _ => false,
        };
        let grew = entry
            .signature
            .map(|last| signature.chars as i64 - last.chars as i64);
        let moved = busy_ticking || grew.is_some_and(|by| by > MOVE_CHARS as i64);

        if moved && entry.generating == Some(false) {
            entry.stop_at = 0;
            entry.gone_at = 0;
            entry.active_at = now;
        }

        if stopping {
            entry.stop_at = now;
            entry.gone_at = 0;
        } else if entry.stop_at > 0 && entry.gone_at == 0 {
            entry.gone_at = now;
        }

        let stop_fresh = entry.stop_at > 0 && now - entry.stop_at <= stop_memory(entry.poll_ms);
        let ended =
            stop_fresh && entry.gone_at > 0 && now - entry.gone_at >= STOP_SETTLE_MS && !moved;

        if was_busy && busy.is_none() && entry.generating == Some(true) {
            entry.active_at = now;
        }
        if entry.waiting.is_some() || was_waiting {
            entry.active_at = now;
        }

        let quiet = if ended {
            QUIET_MS
        } else {
            now - entry.active_at
        };
        let writing = verdict(entry.generating, stopping, moved, quiet) || entry.waiting.is_some();
        if writing && (stopping || moved) {
            entry.active_at = now;
        }
        if writing && entry.generating != Some(true) {
            entry.started_at = now;
            entry.wrote = false;
        }
        if grew.is_some_and(|by| by > 0) {
            entry.wrote = true;
        }
        entry.signature = Some(signature);
        entry.busy = busy;
        entry.generating = Some(writing);
    }

    fn build_notice(state: &str, title: &str, body: Option<String>) -> NoticeMessage {
        NoticeMessage {
            version: crate::agent::protocol::PROTOCOL_VERSION,
            msg_type: msg_type::AGENT.to_string(),
            app_id: Some("doubao".to_string()),
            app_name: Some("豆包".to_string()),
            session: Some(SESSION_ID.to_string()),
            state: Some(state.to_string()),
            title: Some(title.to_string()),
            body,
            ..Default::default()
        }
    }

    pub fn poll_doubao_session() -> Option<NoticeMessage> {
        let windows = scan_windows();
        let now = now_ms();
        let foreground = unsafe { GetForegroundWindow() }.0 as isize;
        let mut slot = TRACKED.lock().unwrap_or_else(PoisonError::into_inner);

        let Some(window) = best_window(&windows, foreground) else {
            let Some(entry) = slot.as_mut() else {
                return None;
            };
            entry.hwnd = None;
            entry.generating = Some(false);
            entry.signature = None;
            entry.busy = None;
            entry.scanned_at = 0;
            entry.was_foreground = false;
            entry.stop_at = 0;
            entry.gone_at = 0;
            entry.waiting = None;

            if now - entry.last_seen >= KEEP_CLOSED_MS
                || matches!(entry.last_emitted_state, None | Some(agent_states::IDLE))
            {
                let title = entry.title.clone();
                let had_emitted = entry.last_emitted_state.is_some();
                *slot = None;
                return had_emitted.then(|| build_notice(agent_states::ENDED, &title, None));
            }
            if entry.last_emitted_state == Some(agent_states::WORKING)
                || entry.last_emitted_state == Some(agent_states::APPROVAL)
            {
                let body = entry
                    .wrote
                    .then(|| finished_body(entry.started_at, now));
                entry.last_emitted_state = Some(agent_states::DONE);
                entry.last_emitted_at = now;
                return Some(build_notice(agent_states::DONE, &entry.title, body));
            }
            return None;
        };

        let entry = match slot.as_mut() {
            Some(entry) => {
                let retitled = entry.title != window.title;
                let reappeared = entry.hwnd != Some(window.hwnd);
                entry.hwnd = Some(window.hwnd);
                entry.title = window.title.clone();
                entry.last_seen = now;
                if retitled || reappeared {
                    entry.generating = None;
                    entry.signature = None;
                    entry.busy = None;
                    entry.active_at = now;
                    entry.scanned_at = 0;
                    entry.was_foreground = false;
                    entry.stop_at = 0;
                    entry.gone_at = 0;
                    entry.waiting = None;
                    entry.started_at = 0;
                    entry.wrote = false;
                }
                entry
            }
            None => slot.insert(Tracked {
                hwnd: Some(window.hwnd),
                title: window.title.clone(),
                last_seen: now,
                generating: None,
                signature: None,
                busy: None,
                active_at: now,
                scanned_at: 0,
                was_foreground: false,
                stop_at: 0,
                gone_at: 0,
                waiting: None,
                started_at: 0,
                wrote: false,
                poll_ms: POLL_GAP_MS,
                last_emitted_state: None,
                last_emitted_title: String::new(),
                last_emitted_at: 0,
            }),
        };

        if scan_due(entry, foreground, now) {
            entry.poll_ms = if entry.hwnd == Some(foreground) {
                POLL_GAP_MS
            } else {
                POLL_GAP_MS.max(BACKGROUND_SCAN_MS)
            };
            let observed = entry.hwnd.and_then(observe_uia);
            watch(entry, observed.as_ref(), foreground, now);
        }

        let next_state: &'static str = if entry.waiting.is_some() {
            agent_states::APPROVAL
        } else if entry.generating == Some(true) {
            agent_states::WORKING
        } else if matches!(
            entry.last_emitted_state,
            Some(agent_states::WORKING) | Some(agent_states::APPROVAL)
        ) {
            agent_states::DONE
        } else if entry.last_emitted_state == Some(agent_states::DONE) {
            agent_states::DONE
        } else {
            agent_states::IDLE
        };

        let state_changed = entry.last_emitted_state != Some(next_state);
        let title_changed = entry.last_emitted_title != entry.title;
        let working_heartbeat = next_state == agent_states::WORKING
            && now - entry.last_emitted_at >= WORKING_HEARTBEAT_MS;

        if !state_changed && !title_changed && !working_heartbeat {
            return None;
        }

        let body = if state_changed && next_state == agent_states::DONE && entry.wrote {
            Some(finished_body(entry.started_at, now))
        } else if next_state == agent_states::APPROVAL {
            entry.waiting.as_ref().map(|pair| format!("等待确认：{pair}"))
        } else {
            None
        };

        entry.last_emitted_state = Some(next_state);
        entry.last_emitted_title = entry.title.clone();
        entry.last_emitted_at = now;
        Some(build_notice(next_state, &entry.title, body))
    }
}

/// 轮询一次豆包桌面端工作状态；若状态或会话标题有变化（或运行心跳到期），返回待写入 `AgentCenter` 的消息。
pub fn poll_doubao_session() -> Option<NoticeMessage> {
    #[cfg(windows)]
    {
        imp::poll_doubao_session()
    }
    #[cfg(not(windows))]
    {
        None
    }
}
