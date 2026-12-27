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
        "claude" => &["claude", "windows terminal", "powershell", "cmd", "visual studio code", "cursor", "antigravity"],
        "codex" => &["codex", "windows terminal", "powershell", "visual studio code", "cursor", "antigravity"],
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

fn harness_exe_hints(harness: &str) -> &'static [&'static str] {
    match harness {
        "claude" => &[
            "claude.exe",
            "windowsterminal.exe",
            "code.exe",
            "cursor.exe",
            "pwsh.exe",
            "powershell.exe",
            "cmd.exe",
            "antigravity.exe",
        ],
        "codex" => &[
            "codex.exe",
            "windowsterminal.exe",
            "code.exe",
            "cursor.exe",
            "pwsh.exe",
            "powershell.exe",
            "cmd.exe",
            "antigravity.exe",
        ],
        "cursor" => &["cursor.exe"],
        "antigravity" => &["antigravity.exe"],
        "workbuddy" | "workbuddy-ai" => &["workbuddy.exe", "codebuddy.exe"],
        "dsh" => &["deepseek.exe", "windowsterminal.exe", "code.exe"],
        "opencode" => &["opencode.exe", "windowsterminal.exe", "pwsh.exe", "powershell.exe"],
        "trae" | "trae-cn" => &["trae.exe"],
        "qoder" | "qoder-cn" => &["qoder.exe"],
        "kimi" => &["kimi.exe"],
        "doubao" => &["doubao.exe"],
        _ => &["windowsterminal.exe", "code.exe"],
    }
}

/// 获取指定 PID 的进程及祖先链 PID 列表。
#[cfg(windows)]
pub fn process_ancestor_pids(pid: u32) -> Vec<u32> {
    if pid == 0 {
        return Vec::new();
    }
    ancestor_pids(pid)
}

#[cfg(not(windows))]
pub fn process_ancestor_pids(_pid: u32) -> Vec<u32> {
    Vec::new()
}

/// 获取当前前台窗口的 `(pid, exe_basename_lower, title)`。
#[cfg(windows)]
pub fn foreground_window_detail() -> (Option<u32>, String, String) {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let (pid_opt, title) = foreground_window_info();
    let exe_lower = pid_opt
        .and_then(|pid| unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
        })
        .unwrap_or_default();
    (pid_opt, exe_lower, title)
}

#[cfg(not(windows))]
pub fn foreground_window_detail() -> (Option<u32>, String, String) {
    (None, String::new(), String::new())
}

/// 判断当前物理鼠标光标是否正停留在指定 PID 的窗口上（防止误关用户点击灵动岛按钮的操作）。
#[cfg(windows)]
pub fn cursor_over_pid(target_pid: u32) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowThreadProcessId, WindowFromPoint,
    };
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        let hwnd = WindowFromPoint(pt);
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid != 0 && pid == target_pid
    }
}

#[cfg(not(windows))]
pub fn cursor_over_pid(_target_pid: u32) -> bool {
    false
}

/// 纯函数：判断当前前台窗口是否属于目标 Agent 会话所在应用（用于点击前台自动收起等待提示）。
#[allow(clippy::too_many_arguments)]
pub fn foreground_matches_agent_window(
    harness: &str,
    session_pid: Option<u32>,
    project: &str,
    cwd: Option<&str>,
    fg_pid: Option<u32>,
    fg_exe_lower: &str,
    fg_title: &str,
    session_ancestors: &[u32],
) -> bool {
    let low_title = fg_title.trim().to_ascii_lowercase();
    if low_title.contains("auralsle") || low_title.contains("灵屿") {
        return false;
    }
    if let Some(fp) = fg_pid {
        if session_pid == Some(fp) || session_ancestors.contains(&fp) {
            return true;
        }
    }
    let exe = fg_exe_lower.trim().to_ascii_lowercase();
    if !exe.is_empty() && harness_exe_hints(harness).iter().any(|h| *h == exe) {
        return true;
    }
    if !low_title.is_empty() {
        if harness_title_hints(harness).iter().any(|h| low_title.contains(h)) {
            return true;
        }
        let proj_low = project.trim().to_ascii_lowercase();
        if proj_low.chars().count() >= 2 && low_title.contains(&proj_low) {
            return true;
        }
        let dir_key = cwd
            .and_then(|c| std::path::Path::new(c).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if dir_key.chars().count() >= 2 && low_title.contains(&dir_key) {
            return true;
        }
    }
    false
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_match_detects_agent_and_rejects_self_or_unrelated_apps() {
        // 精确 PID 与祖先链匹配
        assert!(foreground_matches_agent_window(
            "claude",
            Some(1234),
            "Dao",
            None,
            Some(1234),
            "custom.exe",
            "My Window",
            &[],
        ));
        assert!(foreground_matches_agent_window(
            "claude",
            Some(1234),
            "Dao",
            None,
            Some(999),
            "wt.exe",
            "Terminal",
            &[1234, 999],
        ));

        // 进程名匹配
        assert!(foreground_matches_agent_window(
            "cursor",
            None,
            "",
            None,
            Some(500),
            "Cursor.exe",
            "main.rs",
            &[],
        ));
        assert!(foreground_matches_agent_window(
            "claude",
            None,
            "",
            None,
            Some(501),
            "windowsterminal.exe",
            "pwsh",
            &[],
        ));

        // 标题 / 项目 / 工作目录匹配
        assert!(foreground_matches_agent_window(
            "antigravity",
            None,
            "MyRepo",
            Some(r"E:\work\CoolApp"),
            Some(600),
            "other.exe",
            "CoolApp - Editor",
            &[],
        ));
        assert!(foreground_matches_agent_window(
            "codex",
            None,
            "DaoProject",
            None,
            Some(601),
            "other.exe",
            "Working on DaoProject",
            &[],
        ));

        // 拒绝灵屿自身窗口
        assert!(!foreground_matches_agent_window(
            "claude",
            Some(1234),
            "Dao",
            None,
            Some(1234),
            "auralsle.exe",
            "灵屿 AuraIsle 设置",
            &[1234],
        ));

        // 拒绝无关前台应用
        assert!(!foreground_matches_agent_window(
            "claude",
            Some(1234),
            "Dao",
            Some(r"E:\work\Dao"),
            Some(8888),
            "chrome.exe",
            "Bilibili - Google Chrome",
            &[1234, 4321],
        ));
        assert!(!foreground_matches_agent_window(
            "cursor",
            None,
            "Dao",
            None,
            Some(7777),
            "notepad.exe",
            "无标题 - 记事本",
            &[],
        ));
    }
}
