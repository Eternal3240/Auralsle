//! Agent 进程存活检测、前台窗口自动已读与点击一键跳转聚焦窗口。
//!
//! 融合自 Fly Island (`focus.rs` + `sessions.rs`)：
//! 1. `is_process_alive(pid)`：检测 CLI/Agent 进程是否仍在运行，避免进程异常退出后会话卡死。
//! 2. `foreground_window_info()`：获取当前前台窗口 PID 与标题，用于自动清除已读未看标记。
//! 3. `focus_agent_window(...)`：三级跳转策略——PID 祖先链窗口匹配 -> 标题/项目名匹配 -> 协议深链 (`claude://` / `vscode://`)。

#[cfg(windows)]
use std::collections::HashMap;

/// 检查指定 PID 进程是否仍存活。
#[cfg(windows)]
pub fn is_process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE_CODE: u32 = 259;
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code).is_ok();
        let _ = CloseHandle(handle);
        ok && code == STILL_ACTIVE_CODE
    }
}

#[cfg(not(windows))]
pub fn is_process_alive(_pid: u32) -> bool {
    false
}

/// 获取当前前台窗口的 `(pid, title)`。
#[cfg(windows)]
pub fn foreground_window_info() -> (Option<u32>, String) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return (None, String::new());
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        let title = if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        };
        (if pid != 0 { Some(pid) } else { None }, title)
    }
}

#[cfg(not(windows))]
pub fn foreground_window_info() -> (Option<u32>, String) {
    (None, String::new())
}

#[cfg(windows)]
fn build_parent_pid_map() -> HashMap<u32, u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut map = HashMap::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                map.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

#[cfg(windows)]
fn ancestor_pids(pid: u32) -> Vec<u32> {
    let map = build_parent_pid_map();
    let mut chain = Vec::with_capacity(8);
    let mut cur = pid;
    for _ in 0..8 {
        if cur == 0 || chain.contains(&cur) {
            break;
        }
        chain.push(cur);
        match map.get(&cur).copied() {
            Some(ppid) if ppid != 0 && ppid != cur => cur = ppid,
            _ => break,
        }
    }
    chain
}

#[cfg(windows)]
fn enumerate_visible_windows() -> Vec<(windows::Win32::Foundation::HWND, u32, String)> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Collect(Vec<(HWND, u32, String)>);

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if title.trim().is_empty() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let acc = &mut *(lparam.0 as *mut Collect);
        acc.0.push((hwnd, pid, title));
        BOOL(1)
    }

    let mut acc = Collect(Vec::new());
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut acc as *mut Collect as isize));
    }
    acc.0
}

#[cfg(windows)]
fn bring_window_to_front(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, IsIconic, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_RESTORE,
        SW_SHOW,
    };
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd).as_bool()
    }
}

#[cfg(windows)]
fn open_deep_link(uri: &str) -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide: Vec<u16> = uri.encode_utf16().chain(Some(0)).collect();
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    (ret.0 as isize) > 32
}

fn harness_title_hints(harness: &str) -> &'static [&'static str] {
    match harness {
        "claude" => &["claude", "windows terminal", "powershell", "cmd", "visual studio code", "cursor"],
        "codex" => &["codex", "windows terminal", "powershell", "visual studio code", "cursor"],
        "cursor" => &["cursor"],
        "antigravity" => &["antigravity"],
        "workbuddy" | "workbuddy-ai" => &["workbuddy", "codebuddy"],
        "dsh" => &["deepseek", "harness"],
        "opencode" => &["opencode", "windows terminal"],
        "trae" | "trae-cn" => &["trae"],
        "qoder" | "qoder-cn" => &["qoder"],
        "kimi" => &["kimi"],
        "doubao" => &["豆包", "doubao"],
        _ => &["windows terminal", "visual studio code"],
    }
}

/// 一键跳转到对应 Agent 会话所在的桌面窗口 / 终端标签 / IDE。
#[cfg(windows)]
pub fn focus_agent_window(
    harness: &str,
    pid: Option<u32>,
    project: &str,
    cwd: Option<&str>,
) -> bool {
    let windows = enumerate_visible_windows();

    // 1. 优先沿 PID 祖先链精确命中宿主终端 / IDE / 桌面客户端窗口
    if let Some(p) = pid {
        for cand_pid in ancestor_pids(p) {
            if let Some((hwnd, _, _)) = windows.iter().find(|(_, wp, _)| *wp == cand_pid) {
                if bring_window_to_front(*hwnd) {
                    return true;
                }
            }
        }
    }

    // 2. 次选：按项目名 / 工作目录末级目录 + 工具关键词匹配可见顶层窗口
    let proj_key = project.trim().to_ascii_lowercase();
    let dir_key = cwd
        .and_then(|c| std::path::Path::new(c).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let hints = harness_title_hints(harness);

    let mut best: Option<(i32, windows::Win32::Foundation::HWND)> = None;
    for (hwnd, _, title) in &windows {
        let low = title.to_ascii_lowercase();
        if low.contains("auralsle") || low.contains("灵屿") {
            continue;
        }
        let mut score = 0i32;
        if !proj_key.is_empty() && proj_key.len() >= 2 && low.contains(&proj_key) {
            score += 4;
        }
        if !dir_key.is_empty() && dir_key.len() >= 2 && low.contains(&dir_key) {
            score += 4;
        }
        if hints.iter().any(|h| low.contains(h)) {
            score += 2;
        }
        if score >= 4 && best.is_none_or(|(bs, _)| score > bs) {
            best = Some((score, *hwnd));
        }
    }
    if let Some((_, hwnd)) = best {
        if bring_window_to_front(hwnd) {
            return true;
        }
    }

    // 3. 兜底：匹配任意同工具窗口或尝试协议深链
    if let Some((hwnd, _, _)) = windows.iter().find(|(_, _, title)| {
        let low = title.to_ascii_lowercase();
        !low.contains("auralsle")
            && !low.contains("灵屿")
            && hints.first().is_some_and(|h| low.contains(h))
    }) {
        if bring_window_to_front(*hwnd) {
            return true;
        }
    }

    match harness {
        "claude" => open_deep_link("claude://"),
        "codex" => open_deep_link("codex://"),
        "cursor" => {
            if let Some(c) = cwd.filter(|s| !s.is_empty()) {
                open_deep_link(&format!("cursor://file/{}", c.replace('\\', "/")))
            } else {
                open_deep_link("cursor://")
            }
        }
        _ => false,
    }
}

#[cfg(not(windows))]
pub fn focus_agent_window(
    _harness: &str,
    _pid: Option<u32>,
    _project: &str,
    _cwd: Option<&str>,
) -> bool {
    false
}
