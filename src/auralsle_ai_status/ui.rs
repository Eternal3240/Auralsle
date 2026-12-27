//! mod 的全部界面：主界面紧凑状态、AI 工作页、任务结束提示、设置页。
//!
//! 只使用上游 `paint::Card` 的公开绘制方法和 `extras` 的设置控件，
//! 不引用上游私有状态，因而上游重构时本文件基本不用改。

use crate::{
    app::Cmd,
    auralsle_ai_status::{
        self, config, state, GAP, ICON, ICON_CY, OUT_GAP,
    },
    extras::{settings_card, settings_label},
    paint::{self, Card, H},
    theme::{self, W},
};
use eframe::egui::{self, Color32};
use std::path::PathBuf;
use std::sync::Mutex;

/// 0..1 的平滑插值（去硬边），用于淡入淡出。
#[allow(dead_code)]
fn ramp(v: f32, lo: f32, hi: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 在裁剪框里画一行文字；超宽时两份首尾相接循环滚动（每秒 26px）。
///
/// `x/y/w/h` 是裁剪区，`base` 是文字基线。坐标都是 `Card` 的局部坐标。
/// 字间距宽度：逐字量宽再累加额外间距（spacing = 0 时退化为普通量宽）。
fn spaced_text_w(c: &Card, t: &str, size: f32, w: W, spacing: f32) -> f32 {
    if spacing.abs() < 0.01 {
        return c.text_w(t, size, w);
    }
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() {
        return 0.0;
    }
    chars
        .iter()
        .map(|ch| c.text_w(&ch.to_string(), size, w))
        .sum::<f32>()
        + spacing * (chars.len() - 1) as f32
}

/// 逐字绘制并附加字间距。spacing = 0 时直接走 `Card::text`。
fn spaced_text(
    c: &Card,
    x: f32,
    base: f32,
    t: &str,
    size: f32,
    w: W,
    color: Color32,
    h: H,
    spacing: f32,
) -> f32 {
    let total = spaced_text_w(c, t, size, w, spacing);
    if spacing.abs() < 0.01 {
        c.text(x, base, t, size, w, color, h);
        return total;
    }
    let mut cx = match h {
        H::Left => x,
        H::Center => x - total / 2.0,
        H::Right => x - total,
    };
    for ch in t.chars() {
        let s = ch.to_string();
        cx += c.text(cx, base, &s, size, w, color, H::Left);
        cx += spacing;
    }
    total
}

fn marquee(
    c: &Card,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    base: f32,
    text: &str,
    size: f32,
    weight: W,
    color: Color32,
    spacing: f32,
) {
    if text.is_empty() || w <= 0.0 {
        return;
    }
    let tw = spaced_text_w(c, text, size, weight, spacing);
    let clip = c.clipped(x, y, w, h);
    if tw <= w {
        spaced_text(&clip, x, base, text, size, weight, color, H::Left, spacing);
        return;
    }
    let clock = c.ui.input(|i| i.time) as f32;
    let cycle = tw + 36.0;
    let offset = (clock * 26.0) % cycle;
    let fade_w = (w * 0.16).clamp(18.0, 32.0);
    let right_edge = x + w;
    for k in 0..2 {
        let mut cx = x - offset + k as f32 * cycle;
        for ch in text.chars() {
            let s = ch.to_string();
            let cw = clip.text_w(&s, size, weight);
            if cx + cw > x && cx < right_edge {
                let char_cx = cx + cw * 0.5;
                let dist_edge = (char_cx - x).min(right_edge - char_cx).max(0.0);
                let t = (dist_edge / fade_w).clamp(0.0, 1.0);
                let edge_a = t * t * (3.0 - 2.0 * t);
                if edge_a > 0.02 {
                    let glyph_card = if edge_a < 0.995 {
                        clip.faded(edge_a)
                    } else {
                        clip.clone()
                    };
                    glyph_card.text(cx, base, &s, size, weight, color, H::Left);
                }
            }
            cx += cw + spacing;
        }
    }
    c.ui.ctx().request_repaint();
}

/// 打开 AI 工具：像微信的未读消息图标一样，**优先回到本机应用**。
///
/// 顺序：设置里手填的目标 → 已在运行的应用（切到前台，最小化则还原）
/// → 本机已安装的应用（启动）→ 官方网页。
/// 以前直接开网页，点「回到 AI」跳到的是浏览器而不是桌面客户端。
#[allow(dead_code)]
fn expand_env_vars(raw: &str) -> String {
    let mut s = raw.trim().trim_matches(['"', '\'', ' ']).to_owned();
    for var in ["LOCALAPPDATA", "APPDATA", "USERPROFILE", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
        let token = format!("%{var}%");
        if s.to_ascii_uppercase().contains(&token) {
            if let Ok(val) = std::env::var(var) {
                let idx_opt = s.to_ascii_uppercase().find(&token);
                if let Some(idx) = idx_opt {
                    s.replace_range(idx..idx + token.len(), &val);
                }
            }
        }
    }
    s
}

/// 直接按指定的 `key` 唤醒或启动对应的 AI 工具（用于点击具体 AI 工具芯片或条目时，不被全局 `open_target` 覆盖）。
#[allow(dead_code)]
fn launch_specific_agent(ctx: &egui::Context, key: &str) {
    if let Some(exe) = activate_app(key) {
        if !exe.is_empty() {
            remember_app(key, &exe);
        }
        return;
    }
    if spawn_app(key) {
        return;
    }
    let url = config::default_open_url(key);
    if url.starts_with("http://") || url.starts_with("https://") {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    } else {
        let _ = std::process::Command::new("explorer").arg(url).spawn();
    }
}

#[allow(dead_code)]
fn launch(ctx: &egui::Context, key: &str) {
    let raw = config::get().open_target;
    let t = expand_env_vars(&raw);
    if !t.is_empty() {
        if t.starts_with("http://") || t.starts_with("https://") {
            ctx.open_url(egui::OpenUrl::new_tab(t));
        } else {
            let stem = t
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .trim_end_matches(".exe")
                .trim_end_matches(".lnk")
                .to_ascii_lowercase();
            if !stem.is_empty() && !t.contains("://") {
                if let Some(exe) = activate_app(&stem) {
                    if !exe.is_empty() {
                        remember_app(key, &exe);
                    }
                    return;
                }
            }
            let _ = std::process::Command::new("explorer").arg(&t).spawn();
        }
        return;
    }
    launch_specific_agent(ctx, key);
}

// ---------------------------------------------------------------
// 回到本机应用（微信式）
// ---------------------------------------------------------------

/// 各 AI 客户端的进程名 / 快捷方式关键词（小写）。
#[allow(dead_code)]
fn app_keywords(key: &str) -> &'static [&'static str] {
    let k = key.to_ascii_lowercase();
    if k.contains("doubao") || key.contains("豆包") {
        &["doubao", "豆包"]
    } else if k.contains("workbuddy") || k.contains("codebuddy") {
        &["workbuddy", "codebuddy", "企微研发助手"]
    } else if k.contains("claude") || k.contains("anthropic") {
        &["claude"]
    } else if k.contains("codex") || k.contains("openai") || k.contains("chatgpt") {
        &["codex", "chatgpt"]
    } else if k.contains("deepseek") || k == "dsh" {
        &["deepseek", "深度求索"]
    } else if k.contains("antigravity") {
        &["antigravity"]
    } else if k.contains("gemini") {
        &["gemini", "ai studio"]
    } else if k.contains("kimi") {
        &["kimi"]
    } else if k.contains("grok") {
        &["grok"]
    } else if k.contains("zcode") || k.contains("glm") {
        &["zcode"]
    } else if k.contains("cursor") {
        &["cursor"]
    } else if k.contains("trae") {
        &["trae"]
    } else if k.contains("muse") {
        &["muse", "musework"]
    } else if k == "dot" || k.starts_with("dot-") || k.contains("dots") {
        &["dot", "dots"]
    } else if k.contains("windsurf") {
        &["windsurf"]
    } else if k.contains("kiro") {
        &["kiro"]
    } else {
        &[]
    }
}

/// 把已在运行的 AI 客户端切到前台。返回它的 exe 路径（记下来，下次没开着也能启动）。
#[allow(dead_code)]
#[cfg(windows)]
fn activate_app(key: &str) -> Option<String> {
    let kw = app_keywords(key);
    if kw.is_empty() {
        return None;
    }
    app_win::activate(kw)
}

/// 启动本机安装的 AI 客户端：先试上次激活时记下的路径，再找常见安装位置与开始菜单。
#[allow(dead_code)]
#[cfg(windows)]
fn spawn_app(key: &str) -> bool {
    let saved = config::get().app_path(key).map(|p| p.to_owned());
    if let Some(path) = saved {
        let exe = PathBuf::from(path);
        if exe.is_file() {
            let _ = std::process::Command::new("explorer").arg(&exe).spawn();
            return true;
        }
    }
    let kw = app_keywords(key);
    if kw.is_empty() {
        return false;
    }
    app_win::launch_installed(kw)
}

#[cfg(not(windows))]
fn activate_app(_key: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn spawn_app(_key: &str) -> bool {
    false
}

/// 记住这次激活成功的程序路径：应用关掉后再点图标能直接把它启动起来。
#[allow(dead_code)]
fn remember_app(key: &str, exe: &str) {
    if config::get().app_path(key) == Some(exe) {
        return; // 没变化就不写盘
    }
    config::update(|c| c.set_app_path(key, exe));
}

/// 本机应用的窗口发现与启动。用上游同一套 `windows` crate（微信窗口激活也是这么做的），
/// 不额外链接 user32，避免和上游的 extern 声明打架。
#[allow(dead_code)]
#[cfg(windows)]
mod app_win {
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};
    use windows::core::PWSTR;
    use windows::Win32::{
        Foundation::{BOOL, CloseHandle, HWND, LPARAM},
        System::Threading::{
            AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
            PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            SetForegroundWindow, ShowWindowAsync, SW_RESTORE, SW_SHOW,
        },
    };

    thread_local! {
        static WANT: RefCell<Vec<String>> = RefCell::new(Vec::new());
        static HIT: Cell<isize> = Cell::new(0);
        static HIT_PATH: RefCell<String> = RefCell::new(String::new());
    }

    /// 窗口所属进程的完整 exe 路径。
    unsafe fn process_image(hwnd: HWND) -> Option<String> {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        if pid == 0 {
            return None;
        }
        // PROCESS_QUERY_LIMITED_INFORMATION：权限最低，够读映像路径。
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(proc);
        res.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        if path.is_empty() {
            None
        } else {
            Some(path)
        }
    }

    unsafe extern "system" fn probe(hwnd: HWND, lp: LPARAM) -> BOOL {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
        if !IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        let Some(path) = process_image(hwnd) else {
            return true.into();
        };
        let file = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem = match file.strip_suffix(".exe") {
            Some(s) => s.to_owned(),
            None => file,
        };
        if stem.contains("auralsle") || stem.contains("auraisle") || stem == "explorer" {
            return true.into();
        }
        if lp.0 == 0 {
            // 第一遍：精确匹配独立桌面客户端进程名 (.exe)
            let hit = WANT.with(|w| w.borrow().iter().any(|kw| stem.contains(kw.as_str())));
            if hit {
                HIT.with(|c| c.set(hwnd.0 as isize));
                HIT_PATH.with(|p| *p.borrow_mut() = path);
                return false.into();
            }
        } else {
            // 第二遍：匹配终端（Windows Terminal / PowerShell / VS Code）或浏览器/PWA 独立窗口标题
            let mut tbuf = [0u16; 256];
            let tlen = GetWindowTextW(hwnd, &mut tbuf);
            if tlen > 0 {
                let title = String::from_utf16_lossy(&tbuf[..tlen as usize]);
                if !title.contains("岛仔") && !title.contains("灵屿") && !title.to_ascii_lowercase().contains("auraisle") {
                    let t_low = title.to_ascii_lowercase();
                    let hit = WANT.with(|w| w.borrow().iter().any(|kw| t_low.contains(kw.as_str())));
                    if hit {
                        HIT.with(|c| c.set(hwnd.0 as isize));
                        // 仅当是独立客户端而非浏览器/终端壳时记录 exe 路径
                        let is_shell = ["chrome", "msedge", "firefox", "windowsterminal", "powershell", "pwsh", "cmd", "code"]
                            .iter()
                            .any(|s| stem.contains(s));
                        HIT_PATH.with(|p| *p.borrow_mut() = if is_shell { String::new() } else { path });
                        return false.into();
                    }
                }
            }
        }
        true.into()
    }

    /// 找窗口 → 还原 → 前台。返回目标 exe 路径（若为浏览器/终端宿主则返回空串）。
    pub fn activate(keywords: &[&str]) -> Option<String> {
        WANT.with(|w| {
            let mut w = w.borrow_mut();
            w.clear();
            w.extend(keywords.iter().map(|s| s.to_string()));
        });
        HIT.with(|c| c.set(0));
        HIT_PATH.with(|p| p.borrow_mut().clear());
        let _ = unsafe { EnumWindows(Some(probe), LPARAM(0)) };
        if HIT.with(|c| c.get()) == 0 {
            let _ = unsafe { EnumWindows(Some(probe), LPARAM(1)) };
        }
        let h = HIT.with(|c| c.get());
        if h == 0 {
            return None;
        }
        focus(HWND(h as *mut _));
        Some(HIT_PATH.with(|p| p.borrow().clone()))
    }

    fn focus(hwnd: HWND) {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_SHOW);
            }
            if SetForegroundWindow(hwnd).as_bool() {
                return;
            }
            // 前台锁：把自己的线程挂到当前前台窗口的输入队列上，再抢一次。
            let fg = GetForegroundWindow();
            let mut pid = 0u32;
            let fg_tid = if fg.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, Some(&mut pid as *mut u32))
            };
            let me = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != me {
                let _ = AttachThreadInput(me, fg_tid, BOOL(1));
                let _ = SetForegroundWindow(hwnd);
                let _ = AttachThreadInput(me, fg_tid, BOOL(0));
            }
        }
    }

    fn open_path(p: &Path) {
        // 和双击等价：交给资源管理器（exe 直接跑，lnk 走它自己的启动参数）。
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }

    /// 常见安装位置：`%LOCALAPPDATA%\Programs\<Name>\<Name>.exe` 等。
    fn installed_exe(keywords: &[&str]) -> Option<PathBuf> {
        let mut bases: Vec<PathBuf> = Vec::new();
        for var in ["LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "APPDATA"] {
            if let Ok(v) = std::env::var(var) {
                let b = PathBuf::from(v);
                bases.push(b.join("Programs"));
                bases.push(b.clone());
            }
        }
        for kw in keywords {
            let file = format!("{kw}.exe");
            for b in &bases {
                for c in [
                    b.join(kw).join(&file),
                    b.join(kw).join(kw).join(&file),
                    b.join(&file),
                ] {
                    if c.is_file() {
                        return Some(c);
                    }
                }
            }
        }
        None
    }

    fn start_menus() -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Ok(a) = std::env::var("APPDATA") {
            v.push(PathBuf::from(a).join("Microsoft/Windows/Start Menu/Programs"));
        }
        if let Ok(p) = std::env::var("PROGRAMDATA") {
            v.push(PathBuf::from(p).join("Microsoft/Windows/Start Menu/Programs"));
        }
        v
    }

    /// 开始菜单里按名字找快捷方式（最多四层，几十个文件，只在没找到进程时才扫）。
    fn find_lnk(dir: &Path, kw: &str, depth: usize) -> Option<PathBuf> {
        if depth > 4 {
            return None;
        }
        let rd = std::fs::read_dir(dir).ok()?;
        let mut dirs = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
                continue;
            }
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".lnk") && name.contains(kw) {
                return Some(p);
            }
        }
        dirs.iter().find_map(|d| find_lnk(d, kw, depth + 1))
    }

    pub fn launch_installed(keywords: &[&str]) -> bool {
        if let Some(exe) = installed_exe(keywords) {
            open_path(&exe);
            return true;
        }
        for kw in keywords {
            for menu in start_menus() {
                if let Some(lnk) = find_lnk(&menu, kw, 0) {
                    open_path(&lnk);
                    return true;
                }
            }
        }
        false
    }
}

// ---------------------------------------------------------------
// AI 工具图标
// ---------------------------------------------------------------

/// 各 AI 客户端的品牌图标，随 mod 一起分发，不依赖上游素材版本。
pub(crate) fn icon_bytes(key: &str) -> Option<&'static [u8]> {
    let k = key.to_ascii_lowercase();
    let bytes: &'static [u8] = if k.contains("doubao") || key.contains("豆包") {
        include_bytes!("assets/ai-icons/doubao.svg")
    } else if k.contains("workbuddy") || k.contains("codebuddy") {
        include_bytes!("assets/ai-icons/workbuddy.svg")
    } else if k.contains("claude") || k.contains("anthropic") {
        include_bytes!("assets/ai-icons/claude.svg")
    } else if k.contains("codex") || k.contains("openai") || k.contains("chatgpt") {
        include_bytes!("assets/ai-icons/codex.svg")
    } else if k.contains("deepseek") || k == "dsh" {
        include_bytes!("assets/ai-icons/deepseek.svg")
    } else if k.contains("antigravity") || k == "agy" {
        include_bytes!("../../assets/ai-icons/antigravity.svg")
    } else if k.contains("gemini") {
        include_bytes!("assets/ai-icons/gemini.svg")
    } else if k.contains("kimi") {
        include_bytes!("assets/ai-icons/kimi.svg")
    } else if k.contains("grok") || k.contains("cursor") || k.contains("windsurf") {
        include_bytes!("assets/ai-icons/grokbot.svg")
    } else if k.contains("zcode") || k.contains("glm") {
        include_bytes!("assets/ai-icons/zcode.svg")
    } else if k.contains("kiro") {
        include_bytes!("../../assets/ai-icons/kiro.svg")
    } else if k.contains("minimax") {
        include_bytes!("../../assets/ai-icons/minimax.svg")
    } else if k.contains("opencode") {
        include_bytes!("../../assets/ai-icons/opencode.svg")
    } else {
        return None;
    };
    Some(bytes)
}

fn local_agent_app_for_key(k: &str) -> Option<(&'static str, &'static str)> {
    if k.contains("antigravity") || k == "agy" {
        Some(("Antigravity.exe", "Antigravity"))
    } else if k.contains("workbuddy") {
        Some(("WorkBuddy.exe", "WorkBuddy"))
    } else if k.contains("doubao") || k.contains("豆包") {
        Some(("Doubao.exe", "豆包"))
    } else if k.contains("deepseek") || k == "dsh" {
        Some(("DeepSeek.exe", "DeepSeek"))
    } else if k.contains("claude") || k.contains("anthropic") {
        Some(("Claude.exe", "Claude"))
    } else if k.contains("codex") {
        Some(("Codex.exe", "Codex"))
    } else if k.contains("cursor") {
        Some(("Cursor.exe", "Cursor"))
    } else if k.contains("windsurf") {
        Some(("Windsurf.exe", "Windsurf"))
    } else if k.contains("trae") {
        Some(("Trae.exe", "Trae"))
    } else if k.contains("qoder") {
        Some(("Qoder.exe", "Qoder"))
    } else if k.contains("kiro") {
        Some(("Kiro.exe", "Kiro"))
    } else if k.contains("kimi") {
        Some(("Kimi.exe", "Kimi"))
    } else if k.contains("zed") {
        Some(("Zed.exe", "Zed"))
    } else {
        None
    }
}

pub(crate) fn icon_texture(ctx: &egui::Context, key: &str, px: u32) -> Option<egui::TextureHandle> {
    let k = key.to_ascii_lowercase();
    // 统一所有 AI 工具图标与 Agent 设置页一致（AUMID -> CLI exe -> 内置 BrimDeck PNG）
    if !cfg!(test) {
        let unified_id = if k.contains("claude") || k.contains("anthropic") {
            Some("claude")
        } else if k.contains("codex") {
            Some("codex")
        } else if k.contains("antigravity") || k == "agy" {
            Some("antigravity")
        } else if k.contains("workbuddy") || k.contains("codebuddy") {
            Some("workbuddy")
        } else if k.contains("deepseek") || k == "dsh" {
            Some("dsh")
        } else if k.contains("opencode") {
            Some("opencode")
        } else if k.contains("cursor") {
            Some("cursor")
        } else if k.contains("kimi") {
            Some("kimi")
        } else if k.contains("qoder-cn") || k.contains("qodercn") {
            Some("qoder-cn")
        } else if k.contains("qoder") {
            Some("qoder")
        } else if k.contains("trae-cn") || k.contains("traecn") {
            Some("trae-cn")
        } else if k.contains("trae") {
            Some("trae")
        } else if k.contains("zcode") {
            Some("zcode")
        } else if k.contains("doubao") || key.contains("豆包") {
            Some("doubao")
        } else {
            None
        };
        if let Some(uid) = unified_id {
            if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, uid) {
                return Some(tex);
            }
        }
        if let Some((exe, name)) = local_agent_app_for_key(&k) {
            if let Some(tex) = crate::icons::extract_app_icon_texture(ctx, exe, name) {
                return Some(tex);
            }
        }
    }
    let id = egui::Id::new(("ai-status-mod-icon-v44", key, px));
    if let Some(t) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(t);
    }
    let render_px = px.max(32);
    let mut image = if !cfg!(test) && (k.contains("antigravity") || k == "agy") {
        if let Some(real_img) = crate::icons::load_antigravity_software_icon_image(render_px) {
            real_img
        } else {
            let bytes = icon_bytes(key)?;
            egui_extras::image::load_svg_bytes_with_size(
                bytes,
                Some(egui::load::SizeHint::Size(render_px, render_px)),
            )
            .ok()?
        }
    } else if k.contains("doubao") || key.contains("豆包") {
        if let Ok(dyn_img) = image::load_from_memory(include_bytes!("../../assets/ai-icons/doubao.png")) {
            let rgba = dyn_img
                .resize_exact(render_px, render_px, image::imageops::FilterType::Lanczos3)
                .to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([render_px as usize, render_px as usize], rgba.as_raw())
        } else {
            let bytes = icon_bytes(key)?;
            egui_extras::image::load_svg_bytes_with_size(
                bytes,
                Some(egui::load::SizeHint::Size(render_px, render_px)),
            )
            .ok()?
        }
    } else {
        let bytes = icon_bytes(key)?;
        egui_extras::image::load_svg_bytes_with_size(
            bytes,
            Some(egui::load::SizeHint::Size(render_px, render_px)),
        )
        .ok()?
    };
    // 为单色 SVG 注入鲜明品牌色（特别是 deepseek.svg 的 currentColor 原本为全黑）
    if k.contains("deepseek") || k == "dsh" {
        for p in &mut image.pixels {
            if p.a() > 0 {
                *p = Color32::from_rgba_unmultiplied(77, 107, 254, p.a());
            }
        }
    } else if k.contains("claude") || k.contains("anthropic") {
        for p in &mut image.pixels {
            if p.a() > 0 {
                *p = Color32::from_rgba_unmultiplied(217, 119, 87, p.a());
            }
        }
    } else if k.contains("antigravity") || k == "agy" {
        // Antigravity 官方多色 SVG 保留原本渐变配色，不被单色覆写
    } else if k.contains("gemini") {
        for p in &mut image.pixels {
            if p.a() > 0 {
                *p = Color32::from_rgba_unmultiplied(78, 149, 255, p.a());
            }
        }
    } else if k.contains("codex") || k.contains("openai") || k.contains("chatgpt") {
        for p in &mut image.pixels {
            if p.a() > 0 {
                *p = Color32::from_rgba_unmultiplied(16, 163, 127, p.a());
            }
        }
    } else if k.contains("kimi") {
        for p in &mut image.pixels {
            if p.a() > 0 {
                *p = Color32::from_rgba_unmultiplied(56, 189, 248, p.a());
            }
        }
    }
    let texture = ctx.load_texture(
        format!("ai-status-mod-{key}-{render_px}"),
        image,
        egui::TextureOptions::LINEAR,
    );
    crate::skin_paint::mark_colored(texture.id());
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

/// 画 AI 工具自己的图标；没有对应品牌图时退回「AI」圆环。
#[allow(dead_code)]
fn draw_icon(c: &Card, key: &str, cx: f32, cy: f32, side: f32, color: Color32) {
    let ctx = c.ui.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (side * c.s * ppp).round().max(1.0) as u32;
    if let Some(texture) = icon_texture(ctx, key, px) {
        let half = px as f32 / 2.0;
        let center = c.pos(cx, cy);
        let min = egui::pos2(
            (center.x * ppp - half).round() / ppp,
            (center.y * ppp - half).round() / ppp,
        );
        let rect = egui::Rect::from_min_size(min, egui::Vec2::splat(px as f32 / ppp));
        c.painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        c.ring(cx, cy, side / 2.0, 1.7, color);
        c.text(cx, cy + 2.2, "AI", side * 0.44, W::Bold, theme::WHITE, H::Center);
    }
}

// ---------------------------------------------------------------
// 主界面：时间右侧的紧凑状态
// ---------------------------------------------------------------

/// 与药丸时钟基线一致、字号小两号；左边是 AI 工具自己的图标。
/// 「回到 AI」不画在这里 —— 鼠标移到岛上就会展开，岛内的按钮根本点不到。
/// `left` 是整块的左端（`compact_x` 给出），`alpha` 与收起动画同步。
/// 仅绘制主岛同款 AI 客户端矢量/品牌图标 + 右上角呼吸状态灯（用于收起态歌词岛，与主岛图标完全一致）。
pub fn draw_compact_icon_only(c: &Card, cx: f32, cy: f32, alpha: f32) {
    crate::agent::ui::draw_compact_icon_only(c, cx, cy, alpha, c.ui.input(|i| i.time));
}

pub fn draw_compact(c: &Card, left: f32, alpha: f32) {
    let strip_agents = cfg!(test) || crate::notice_general::strip_agents_enabled();
    let strip_icons = cfg!(test) || crate::notice_general::strip_icons_enabled();
    crate::agent::ui::draw_compact_strip(
        c,
        left,
        alpha,
        strip_agents,
        strip_icons,
        c.ui.input(|i| i.time),
    );
    let total_w = auralsle_ai_status::compact_list_width();
    if total_w <= 0.0 || alpha <= 0.004 {
        return;
    }
    let c = c.faded(alpha.clamp(0.0, 1.0));
    let cw = auralsle_ai_status::course_slot_width();
    if cw > 0.0 {
        let ix = left + total_w + GAP + ICON / 2.0;
        c.fill(ix - ICON / 2.0, ICON_CY - ICON / 2.0, ICON, ICON, ICON / 2.0, Color32::from_rgb(255, 190, 92));
        c.text(ix, ICON_CY + 3.2, "课", 8.5, W::Bold, Color32::from_rgb(30, 24, 12), H::Center);
        auralsle_ai_status::record_course_icon(Some(c.rect(ix - ICON / 2.0, ICON_CY - ICON / 2.0, ICON, ICON)));
    } else {
        auralsle_ai_status::record_course_icon(None);
    }
}

/// 岛外课程卡：只绘制课程模块。
/// 卡片矩形由 `draw_course_module` 自行登记，供窗口可见区域取用。
/// 设备药丸与课程岛解耦，由 `App::frame` 独立布局 / 绘制 / 登记。
pub fn draw_course_outer(
    c: &Card,
    cx: f32,
    island_w: f32,
    progress: f32,
    side: bool,
) {
    let _ = draw_course_module(c, cx, island_w, progress, side);
}

// ---------------------------------------------------------------
// 课程卡：开放模板（文字卡片）+ 经典样式
// ---------------------------------------------------------------

/// `#RRGGBB` → 颜色；写错就回退，不让一张卡片因为一个手滑的十六进制整块消失。
pub fn hex_color(s: &str, fallback: Color32) -> Color32 {
    let s = s.trim().trim_start_matches('#');
    if s.len() == 8 {
        if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
            u8::from_str_radix(&s[6..8], 16),
        ) {
            return Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    } else if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    fallback
}

#[derive(Clone, Copy, PartialEq)]
enum PieceKind {
    Text,
    Button,
    Progress,
}

#[derive(Clone)]
struct Piece {
    text: String,
    size: f32,
    color: Color32,
    kind: PieceKind,
}

struct LayoutLine {
    left: Vec<Piece>,
    right: Vec<Piece>,
    h: f32,
    dash: bool,
}

struct CourseLooks {
    time: Color32,
    title: Color32,
    place: Color32,
    accent: Color32,
    title_size: f32,
    place_size: f32,
    time_size: f32,
    small: f32,
}

fn course_looks(cfg: &config::Config) -> CourseLooks {
    CourseLooks {
        time: hex_color(&cfg.course_time_color, theme::WHITE),
        title: hex_color(&cfg.course_title_color, theme::WHITE),
        place: hex_color(&cfg.course_place_color, Color32::from_rgb(255, 190, 92)),
        accent: hex_color(&cfg.course_accent_color, Color32::from_rgb(87, 182, 255)),
        title_size: cfg.course_title_size,
        place_size: cfg.course_place_size,
        time_size: cfg.course_time_size,
        small: cfg.course_small_size,
    }
}

fn piece_width(c: &Card, p: &Piece) -> f32 {
    match p.kind {
        PieceKind::Text => c.text_w(&p.text, p.size, W::Semibold) + 4.0,
        PieceKind::Button => c.text_w(&p.text, 9.5, W::Semibold) + 22.0,
        PieceKind::Progress => 120.0,
    }
}

/// 把一截模板切成占位符 + 字面文本。`{time}` / `{title}` / … 之外的内容原样保留，
/// 所以用户可以在模板里直接写中文标签、空格、破折号。
fn parse_pieces(s: &str, a: &auralsle_ai_status::course::Alert, l: &CourseLooks, cfg: &config::Config) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut literal = String::new();
    let mut chars = s.chars().peekable();
    let push_literal = |out: &mut Vec<Piece>, literal: &mut String, l: &CourseLooks| {
        if !literal.is_empty() {
            out.push(Piece {
                text: std::mem::take(literal),
                size: l.small,
                color: theme::GRAY,
                kind: PieceKind::Text,
            });
        }
    };
    while let Some(ch) = chars.next() {
        if ch != '{' {
            literal.push(ch);
            continue;
        }
        let mut key = String::new();
        while let Some(&n) = chars.peek() {
            chars.next();
            if n == '}' {
                break;
            }
            key.push(n);
        }
        push_literal(&mut out, &mut literal, l);
        let (text, size, color, kind) = match key.as_str() {
            "time" => (a.time_range.clone(), l.time_size, l.time, PieceKind::Text),
            "place" => (a.place.clone(), l.place_size, l.place, PieceKind::Text),
            "title" => (a.title.clone(), l.title_size, l.title, PieceKind::Text),
            "teacher" => (a.teacher.clone(), l.small, theme::GRAY, PieceKind::Text),
            "info" => (a.info.clone(), l.small, l.place, PieceKind::Text),
            "date" => (a.date.clone(), l.small, theme::BLUE, PieceKind::Text),
            "status" => (a.status.to_owned(), l.small, theme::BLUE, PieceKind::Text),
            "end" => (format!("{} 结束", a.end), l.small, theme::GRAY, PieceKind::Text),
            "countdown" => (a.countdown.clone(), l.small + 2.0, l.accent, PieceKind::Text),
            "dnd" => {
                let auto = match cfg.course_dnd_action {
                    0 => "开始专注",
                    1 if auralsle_ai_status::dnd_active(chrono::Local::now().timestamp()) => "免打扰中",
                    1 => "上课免打扰",
                    _ => "系统免打扰",
                };
                let label = if cfg.course_dnd_label.trim().is_empty() {
                    auto
                } else {
                    cfg.course_dnd_label.trim()
                };
                (label.to_owned(), 9.5, theme::WHITE, PieceKind::Button)
            }
            "progress" => (String::new(), 0.0, l.accent, PieceKind::Progress),
            _ => (String::new(), 0.0, theme::GRAY, PieceKind::Text),
        };
        if kind == PieceKind::Text && text.is_empty() {
            continue; // 空字段（比如没填教师）直接不占位
        }
        out.push(Piece { text, size, color, kind });
    }
    push_literal(&mut out, &mut literal, l);
    out
}

/// 模板 → 行布局；用户删占位符就是隐藏字段，换行/换顺序就是重排。
fn parse_layout(
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
    l: &CourseLooks,
) -> Vec<LayoutLine> {
    let mut lines = Vec::new();
    for raw in cfg.course_layout.lines() {
        let s = raw.trim();
        if s.is_empty() {
            lines.push(LayoutLine { left: vec![], right: vec![], h: 6.0, dash: false });
        } else if s == "---" {
            if cfg.course_show_sep {
                lines.push(LayoutLine { left: vec![], right: vec![], h: 12.0, dash: true });
            }
        } else {
            let (left_s, right_s) = s.split_once('|').unwrap_or((s, ""));
            let left = parse_pieces(left_s, a, l, cfg);
            let right = parse_pieces(right_s, a, l, cfg);
            let max_size = left
                .iter()
                .chain(right.iter())
                .map(|p| match p.kind {
                    PieceKind::Text => p.size,
                    PieceKind::Button => 20.0,
                    PieceKind::Progress => 8.0,
                })
                .fold(0.0f32, f32::max);
            let h = if left.iter().chain(right.iter()).any(|p| p.kind == PieceKind::Button) {
                26.0
            } else {
                (max_size * 1.6 + 7.0).max(18.0)
            };
            lines.push(LayoutLine { left, right, h, dash: false });
        }
    }
    if lines.is_empty() {
        lines.push(LayoutLine {
            left: parse_pieces("{title}", a, l, cfg),
            right: vec![],
            h: 28.0,
            dash: false,
        });
    }
    lines
}

#[allow(dead_code)]
fn text_card_height(a: &auralsle_ai_status::course::Alert, cfg: &config::Config, l: &CourseLooks) -> f32 {
    let body: f32 = parse_layout(a, cfg, l).iter().map(|ln| ln.h).sum();
    (14.0 + body + 12.0).max(118.0)
}

/// 点击「上课免打扰」：三选一，配置决定动作。
fn course_dnd_click(a: &auralsle_ai_status::course::Alert, cfg: &config::Config) {
    match cfg.course_dnd_action {
        0 => auralsle_ai_status::request_focus(),
        1 => auralsle_ai_status::set_dnd_until(a.end_ts),
        _ => auralsle_ai_status::open_notification_settings(),
    }
}

/// 样式 1：灵动模板卡片。
/// 默认及 `"v2:"` 配置走新版可视自定义布局引擎；仅旧版手写文本模板回退至兼容解析器。
fn draw_course_text(
    c: &Card,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
) -> egui::Rect {
    if auralsle_ai_status::course_layout::CourseCustomLayout::should_use_custom(&cfg.course_layout) {
        let custom = auralsle_ai_status::course_layout::CourseCustomLayout::from_setting(&cfg.course_layout);
        let _ = draw_course_custom_card(c, bx, by, w, h, a, cfg, &custom, false, None, "course-live-custom");
        return c.rect(bx, by, w, h);
    }
    let l = course_looks(cfg);
    let lines = parse_layout(a, cfg, &l);
    let total_lines_h: f32 = lines.iter().map(|ln| ln.h).sum();
    let avail_h = (h - 24.0).max(80.0);
    // 自动在 140px 高度内垂直均衡分布各行，并在底部预留课堂进度细轨
    let extra_gap = if lines.len() > 1 && total_lines_h < avail_h - 10.0 {
        ((avail_h - 10.0 - total_lines_h) / (lines.len() as f32 - 1.0)).clamp(0.0, 10.0)
    } else {
        0.0
    };
    let mut y = by + ((h - 8.0 - (total_lines_h + extra_gap * (lines.len().saturating_sub(1) as f32))) * 0.5).clamp(10.0, 18.0);

    for line in &lines {
        let cy = y + line.h / 2.0;
        if line.dash {
            let mut x = bx + 14.0;
            let end = bx + w - 14.0;
            while x < end {
                c.seg((x, cy), ((x + 3.0).min(end), cy), 1.0, Color32::from_white_alpha(45));
                x += 6.5;
            }
        } else {
            let mut x = bx + 14.0;
            let right_total: f32 = line.right.iter().map(|p| piece_width(c, p)).sum();
            let left_max_w = if right_total > 0.0 {
                (w - 28.0 - right_total - 8.0).max(60.0)
            } else {
                w - 28.0
            };
            let left_end = bx + 14.0 + left_max_w;
            for (pi, p) in line.left.iter().enumerate() {
                let tail_need: f32 = line.left[pi + 1..]
                    .iter()
                    .map(|tp| piece_width(c, tp) + 6.0)
                    .sum();
                let avail_here = (left_end - x).max(0.0);
                if avail_here < 10.0 {
                    break;
                }
                let rem_w = if tail_need > 0.0 {
                    (avail_here - tail_need.min(avail_here * 0.45)).max(44.0).min(avail_here)
                } else {
                    avail_here
                };
                draw_piece(c, p, x, cy, rem_w, a, cfg);
                x += piece_width(c, p).min(rem_w) + if pi + 1 < line.left.len() { 6.0 } else { 0.0 };
            }
            let mut rx = (bx + w - 14.0 - right_total).max(x + 6.0);
            for p in &line.right {
                let rem_w = (bx + w - 14.0 - rx).max(0.0);
                if rem_w < 10.0 {
                    break;
                }
                draw_piece(c, p, rx, cy, rem_w, a, cfg);
                rx += piece_width(c, p).min(rem_w);
            }
        }
        y += line.h + extra_gap;
    }
    // 底部贯穿式课堂进度细轨
    let bar_y = by + h - 8.0;
    c.fill(bx + 14.0, bar_y, w - 28.0, 2.4, 1.2, Color32::from_white_alpha(20));
    c.fill(
        bx + 14.0,
        bar_y,
        (w - 28.0) * a.progress.clamp(0.04, 1.0),
        2.4,
        1.2,
        l.accent,
    );
    c.rect(bx, by, w, h)
}

fn draw_piece(
    c: &Card,
    p: &Piece,
    x: f32,
    cy: f32,
    max_w: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
) {
    match p.kind {
        PieceKind::Text => {
            let size = p.size;
            // 超长课程名 / 地点滚动显示，不裁成半个字。
            marquee(c, x, cy - size, max_w.min(piece_width(c, p)), size * 1.5, cy + size * 0.34, &p.text, size, W::Semibold, p.color, cfg.course_letter_spacing);
        }
        PieceKind::Button => {
            let bw = piece_width(c, p);
            c.fill(x, cy - 10.0, bw, 20.0, 10.0, Color32::from_rgb(52, 68, 84));
            c.text(x + bw / 2.0, cy + 3.2, &p.text, 9.5, W::Semibold, theme::WHITE, H::Center);
            if c.hit(x, cy - 10.0, bw, 20.0, "course-dnd-button").clicked() {
                course_dnd_click(a, cfg);
            }
        }
        PieceKind::Progress => {
            let bw = piece_width(c, p).min(max_w);
            c.fill(x, cy - 1.0, bw, 2.0, 1.0, Color32::from_white_alpha(20));
            c.fill(x, cy - 1.0, bw * a.progress.max(0.02), 2.0, 1.0, p.color);
        }
    }
}

/// 经典样式：大时钟 + 课程名 + 结束时间 / 地点 + 进度条。
/// [ai-status-mod] 字号按配置等比缩放（默认值下保持原比例）、颜色吃配置、支持字间距，
/// 所以设置页拖字号 / 换颜色 / 调字间距时预览会立刻跟着变。
fn draw_course_classic(
    c: &Card,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
) -> egui::Rect {
    let l = course_looks(cfg);
    let ls = cfg.course_letter_spacing;
    // 以默认字号为基准等比缩放，保证默认观感与原版一致。
    let clock_size = l.time_size * (23.0 / 13.0);
    let title_size = l.title_size * (12.5 / 18.0);
    let info_size = l.place_size * (8.5 / 18.0);
    let small_size = l.small * (9.0 / 10.0);
    let tag_size = l.small * (8.0 / 10.0);
    let bottom = by + h;
    spaced_text(c, bx + 14.0, by + 20.0, &a.date, small_size, W::Semibold, l.accent, H::Left, ls);
    spaced_text(c, bx + w - 14.0, by + 20.0, "课表", tag_size, W::Regular, l.place, H::Right, ls);
    spaced_text(c, bx + 14.0, by + 50.0, &a.start, clock_size, W::Semibold, l.time, H::Left, ls);
    let status_w = (spaced_text_w(c, a.status, tag_size, W::Semibold, ls) + 16.0).max(48.0);
    let sx = bx + w - 14.0 - status_w;
    c.fill(sx, by + 31.0, status_w, 16.0, 8.0, Color32::from_rgb(51, 51, 51));
    spaced_text(
        c,
        sx + status_w / 2.0,
        by + 42.0,
        a.status,
        tag_size,
        W::Semibold,
        l.accent,
        H::Center,
        ls,
    );
    marquee(
        c,
        bx + 14.0,
        by + 56.0,
        w - 28.0,
        20.0,
        by + 70.0,
        &a.title,
        title_size,
        W::Bold,
        l.title,
        ls,
    );
    c.seg(
        (bx + 14.0, bottom - 40.0),
        (bx + w - 14.0, bottom - 40.0),
        0.6,
        Color32::from_white_alpha(28),
    );
    let end_label = format!("{} 结束", a.end);
    spaced_text(
        c,
        bx + 14.0,
        bottom - 22.0,
        &end_label,
        small_size,
        W::Regular,
        theme::GRAY,
        H::Left,
        ls,
    );
    if !a.info.is_empty() {
        let info_x = bx + 14.0 + spaced_text_w(c, &end_label, small_size, W::Regular, ls) + 10.0;
        let info_w = (bx + w - 14.0 - info_x).max(28.0);
        marquee(
            c,
            info_x,
            bottom - 33.0,
            info_w,
            16.0,
            bottom - 22.0,
            &a.info,
            info_size,
            W::Regular,
            l.place,
            ls,
        );
    }
    c.fill(bx + 14.0, bottom - 10.0, w - 28.0, 2.0, 1.0, Color32::from_white_alpha(20));
    c.fill(
        bx + 14.0,
        bottom - 10.0,
        (w - 28.0) * a.progress.max(0.02),
        2.0,
        1.0,
        l.place,
    );
    c.rect(bx, by, w, h)
}

/// 设置页里的「课表岛编辑预览」：用固定示例课按当前编辑中的配置实时重绘。
///
/// 不读全局 config（那要等帧末 `config::update` 写回），直接吃本帧的 `cfg` 副本，
/// 所以改模板、拖字号、换颜色都会立刻反映在预览上。`Card::ghost()` 让模板里的
/// 免打扰按钮只显示、不响应点击，预览不会误触发专注/免打扰。
/// 样式 3：双栏日程看板（顶栏时间与教室双色胶囊 + 居中大字课程看板 + 底部流光进度条与操作栏）
fn draw_course_dashboard(
    c: &Card,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
) -> egui::Rect {
    let l = course_looks(cfg);
    let ls = cfg.course_letter_spacing;
    let r_course = cfg.course_corner_r.clamp(4.0, 22.0);
    let r_pill = r_course.min(9.0);
    let r_card = r_course.min(18.0);
    // 顶部左：时间胶囊；顶部右：地点胶囊（统一采用课程岛圆角）
    let time_pill_w = (c.text_w(&a.time_range, 9.5, W::Bold) + 16.0).min(114.0);
    c.fill(bx + 12.0, by + 11.0, time_pill_w, 18.0, r_pill, Color32::from_rgba_unmultiplied(l.accent.r(), l.accent.g(), l.accent.b(), 38));
    c.text(bx + 12.0 + time_pill_w * 0.5, by + 23.0, &a.time_range, 9.5, W::Bold, l.accent, H::Center);

    let place_txt = if a.place.is_empty() { "智慧教室" } else { a.place.as_str() };
    let place_w = (c.text_w(place_txt, 9.5, W::Semibold) + 16.0).min(96.0);
    let px = bx + w - 12.0 - place_w;
    c.fill(px, by + 11.0, place_w, 18.0, r_pill, Color32::from_rgba_unmultiplied(l.place.r(), l.place.g(), l.place.b(), 36));
    let p_fit = c.fit(place_txt, 9.2, W::Semibold, place_w - 10.0);
    c.text(px + place_w * 0.5, by + 23.0, &p_fit, 9.2, W::Semibold, l.place, H::Center);

    // 中部：课程名大字看板 + 教师/状态副标题
    c.fill(bx + 12.0, by + 35.0, w - 24.0, 56.0, r_card, Color32::from_white_alpha(12));
    marquee(c, bx + 20.0, by + 40.0, w - 40.0, 24.0, by + 58.0, &a.title, (l.title_size * 0.88).clamp(13.0, 18.0), W::Bold, l.title, ls);
    let sub_line = if a.teacher.is_empty() {
        format!("{} · {}", a.date, a.countdown)
    } else {
        format!("{} · {} · {}", a.teacher, a.date, a.countdown)
    };
    let sub_fit = c.fit(&sub_line, 9.2, W::Regular, w - 40.0);
    c.text(bx + 20.0, by + 79.0, &sub_fit, 9.2, W::Regular, theme::GRAY, H::Left);

    // 底部：课堂进度条 + 百分比 + 快捷按钮
    let bar_y = by + h - 30.0;
    let bar_w = w - 96.0;
    c.fill(bx + 12.0, bar_y + 4.0, bar_w, 4.0, 2.0, Color32::from_white_alpha(20));
    c.fill(bx + 12.0, bar_y + 4.0, bar_w * a.progress.clamp(0.04, 1.0), 4.0, 2.0, l.accent);
    c.text(bx + 12.0, bar_y + 19.0, &format!("课堂进度 {:.0}% · {} 结束", a.progress * 100.0, a.end), 8.6, W::Regular, theme::GRAY, H::Left);

    let btn_w = 64.0;
    let btn_x = bx + w - 12.0 - btn_w;
    c.fill(btn_x, bar_y, btn_w, 20.0, r_course.min(10.0), Color32::from_rgb(52, 68, 84));
    c.text(btn_x + btn_w * 0.5, bar_y + 13.0, a.status, 8.8, W::Semibold, l.accent, H::Center);
    if c.hit(btn_x, bar_y, btn_w, 20.0, "course-dash-dnd").clicked() {
        course_dnd_click(a, cfg);
    }
    c.rect(bx, by, w, h)
}

pub fn draw_course_by_style(
    c: &Card,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
) -> egui::Rect {
    paint_glare_hover(c, bx, by, w, h, cfg.course_corner_r.clamp(4.0, 22.0), course_looks(cfg).accent);
    match cfg.course_style {
        0 => draw_course_classic(c, bx, by, w, h, a, cfg),
        1 => draw_course_text(c, bx, by, w, h, a, cfg),
        _ => draw_course_dashboard(c, bx, by, w, h, a, cfg),
    }
}

/// [修复需求 8：课程岛编辑预览与实际桌面课程岛 100% 一致]
/// 固定采用实际桌面课程岛的精确几何尺寸 (`CARD_W = 232.0, CARD_H = 140.0`)、相同主题底色与圆角 (`course_corner_r`)，所见即所得！
pub fn draw_course_preview(ui: &mut egui::Ui, cfg: &config::Config) {
    draw_course_preview_studio(ui, cfg, 0);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CourseCardEvents {
    pub pressed_element: Option<u8>,
    pub dragged_element: Option<(u8, egui::Vec2, bool)>,
}

/// 统一生成预览用课程示例数据：`0` 实时课表，`1` 课前提醒，`2` 上课中。
pub fn sample_course_alert(cfg: &config::Config, preview_mode: u8) -> auralsle_ai_status::course::Alert {
    let fmt_cd = |style: u8| -> String {
        match style {
            1 => "00:20:00".to_owned(),
            2 => "还有 20 分钟".to_owned(),
            _ => "20分钟后上课".to_owned(),
        }
    };
    match preview_mode {
        1 => auralsle_ai_status::course::Alert {
            title: "高等数学".to_owned(),
            start: "10:00".to_owned(),
            end: "11:40".to_owned(),
            info: "天工楼中栋402教室 · 杨进宝".to_owned(),
            date: "今天 · 11月10日".to_owned(),
            status: "即将开始",
            progress: 0.28,
            time_range: "10:00-11:40".to_owned(),
            place: "天工楼中栋402".to_owned(),
            teacher: "杨进宝".to_owned(),
            countdown: fmt_cd(cfg.course_countdown_style),
            start_ts: 0,
            end_ts: 0,
        },
        2 => auralsle_ai_status::course::Alert {
            title: "操作系统原理".to_owned(),
            start: "14:00".to_owned(),
            end: "15:40".to_owned(),
            info: "格物楼东208教室 · 陈志远".to_owned(),
            date: "今天 · 11月10日".to_owned(),
            status: "进行中",
            progress: 0.64,
            time_range: "14:00-15:40".to_owned(),
            place: "格物楼东208".to_owned(),
            teacher: "陈志远".to_owned(),
            countdown: "上课中 · 剩 36 分钟".to_owned(),
            start_ts: 0,
            end_ts: 0,
        },
        _ => {
            let now = chrono::Local::now().timestamp();
            auralsle_ai_status::course::alert_detail(now).unwrap_or_else(|| {
                let mut fb = auralsle_ai_status::course::preview_alert();
                fb.countdown = fmt_cd(cfg.course_countdown_style);
                fb
            })
        }
    }
}

/// 渲染课程岛「灵动模板」可视自定义卡片（支持编辑器内实时点击选中与 4px 网格拖拽）。
#[allow(clippy::too_many_arguments)]
pub fn draw_course_custom_card(
    c: &Card,
    bx: f32,
    by: f32,
    w: f32,
    h: f32,
    a: &auralsle_ai_status::course::Alert,
    cfg: &config::Config,
    layout: &auralsle_ai_status::course_layout::CourseCustomLayout,
    interactive_editor: bool,
    selected_element: Option<u8>,
    id_salt: &str,
) -> CourseCardEvents {
    use auralsle_ai_status::course_layout::*;
    let mut events = CourseCardEvents::default();
    let l = course_looks(cfg);
    let ls = cfg.course_letter_spacing;
    let r_course = cfg.course_corner_r.clamp(4.0, 22.0);
    let geom = layout.geometry(w, h);

    if let Some(sy) = geom.sep_y {
        let mut x = bx + 12.0;
        let end = bx + w - 12.0;
        while x < end {
            c.seg((x, by + sy), ((x + 3.0).min(end), by + sy), 0.9, Color32::from_white_alpha(38));
            x += 6.5;
        }
    }

    let r_pill = r_course.min(8.5);
    for (id, r) in geom.elements_of() {
        let ex = bx + r.x;
        let ey = by + r.y;
        let cy = ey + r.h * 0.5;
        match id {
            EL_TITLE => {
                let tsz = (l.title_size * 0.86).clamp(12.0, 18.5);
                let tw = spaced_text_w(c, &a.title, tsz, W::Bold, ls);
                if tw <= r.w && geom.align > 0.01 {
                    let tx = ex + r.w * geom.align;
                    let align_h = if geom.align >= 0.9 { H::Right } else { H::Center };
                    spaced_text(c, tx, cy + tsz * 0.34, &a.title, tsz, W::Bold, l.title, align_h, ls);
                } else {
                    marquee(c, ex, ey, r.w, r.h, cy + tsz * 0.34, &a.title, tsz, W::Bold, l.title, ls);
                }
            }
            EL_TIME => {
                let fsz = (l.time_size * 0.72).clamp(8.5, 11.5);
                let txt = c.fit(&a.time_range, fsz, W::Semibold, if layout.show_badges { r.w - 10.0 } else { r.w });
                if layout.show_badges {
                    c.fill(ex, ey, r.w, r.h, r_pill, Color32::from_rgba_unmultiplied(l.accent.r(), l.accent.g(), l.accent.b(), 34));
                    c.text(ex + r.w * 0.5, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.time, H::Center);
                } else {
                    let tx = ex + r.w * geom.align;
                    let align_h = if geom.align >= 0.9 { H::Right } else if geom.align >= 0.4 { H::Center } else { H::Left };
                    c.text(tx, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.time, align_h);
                }
            }
            EL_PLACE => {
                let place_txt = if a.place.is_empty() { a.info.as_str() } else { a.place.as_str() };
                if !place_txt.is_empty() {
                    let fsz = (l.place_size * 0.56).clamp(8.5, 11.5);
                    let txt = c.fit(place_txt, fsz, W::Semibold, if layout.show_badges { r.w - 10.0 } else { r.w });
                    if layout.show_badges {
                        c.fill(ex, ey, r.w, r.h, r_pill, Color32::from_rgba_unmultiplied(l.place.r(), l.place.g(), l.place.b(), 32));
                        c.text(ex + r.w * 0.5, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.place, H::Center);
                    } else {
                        let tx = ex + r.w * geom.align;
                        let align_h = if geom.align >= 0.9 { H::Right } else if geom.align >= 0.4 { H::Center } else { H::Left };
                        c.text(tx, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.place, align_h);
                    }
                }
            }
            EL_META => {
                let meta = if a.teacher.is_empty() {
                    a.date.clone()
                } else {
                    format!("{} · {}", a.teacher, a.date)
                };
                let fsz = (l.small * 0.94).clamp(8.2, 11.5);
                let txt = c.fit(&meta, fsz, W::Regular, r.w);
                let tx = ex + r.w * geom.align;
                let align_h = if geom.align >= 0.9 { H::Right } else if geom.align >= 0.4 { H::Center } else { H::Left };
                c.text(tx, cy + fsz * 0.34, &txt, fsz, W::Regular, theme::GRAY, align_h);
            }
            EL_COUNTDOWN => {
                let fsz = (l.small * 0.96).clamp(8.5, 11.5);
                let centered_only = layout.alignment == 1 && !layout.is_element_visible(EL_DND);
                if centered_only {
                    let txt = c.fit(&a.countdown, fsz, W::Semibold, r.w);
                    c.text(ex + r.w * 0.5, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.accent, H::Center);
                } else if layout.alignment == 2 {
                    let txt = c.fit(&a.countdown, fsz, W::Semibold, (r.w - 10.0).max(20.0));
                    c.text(ex + r.w - 10.0, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.accent, H::Right);
                    c.circle(ex + r.w - 3.5, cy, 2.3, l.accent);
                } else {
                    c.circle(ex + 3.5, cy, 2.3, l.accent);
                    let txt = c.fit(&a.countdown, fsz, W::Semibold, (r.w - 10.0).max(20.0));
                    c.text(ex + 10.0, cy + fsz * 0.34, &txt, fsz, W::Semibold, l.accent, H::Left);
                }
            }
            EL_DND => {
                let auto = match cfg.course_dnd_action {
                    0 => "开始专注",
                    1 if auralsle_ai_status::dnd_active(chrono::Local::now().timestamp()) => "免打扰中",
                    1 => "上课免打扰",
                    _ => "系统免打扰",
                };
                let dnd_lbl = if cfg.course_dnd_label.trim().is_empty() {
                    auto
                } else {
                    cfg.course_dnd_label.trim()
                };
                let br = r_course.min(10.0);
                c.fill(ex, ey, r.w, r.h, br, Color32::from_rgba_unmultiplied(l.accent.r(), l.accent.g(), l.accent.b(), 54));
                c.stroke(ex, ey, r.w, r.h, br, 0.75, l.accent.gamma_multiply(0.55));
                c.text(
                    ex + r.w * 0.5,
                    cy + 3.0,
                    &c.fit(dnd_lbl, 8.6, W::Semibold, r.w - 8.0),
                    8.6,
                    W::Semibold,
                    theme::WHITE,
                    H::Center,
                );
                if !interactive_editor && c.hit(ex, ey, r.w, r.h, "course-custom-dnd").clicked() {
                    course_dnd_click(a, cfg);
                }
            }
            EL_PROGRESS => {
                let bar_h = 4.0_f32;
                let bar_y = cy - bar_h * 0.5;
                c.fill(ex, bar_y, r.w, bar_h, 2.0, Color32::from_white_alpha(22));
                c.fill(ex, bar_y, r.w * a.progress.clamp(0.04, 1.0), bar_h, 2.0, l.accent);
            }
            EL_STATUS => {
                let fsz = 8.2_f32;
                let br = r_course.min(8.0);
                c.fill(ex, ey, r.w, r.h, br, Color32::from_white_alpha(18));
                c.text(
                    ex + r.w * 0.5,
                    cy + fsz * 0.34,
                    &c.fit(a.status, fsz, W::Semibold, r.w - 6.0),
                    fsz,
                    W::Semibold,
                    l.accent,
                    H::Center,
                );
            }
            _ => {}
        }

        if interactive_editor {
            let screen_r = c.rect(ex, ey, r.w, r.h);
            let resp = c.ui.interact(
                screen_r,
                c.ui.id().with((id_salt, id)),
                egui::Sense::click_and_drag(),
            );
            if resp.dragged() {
                c.ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                events.pressed_element = Some(id);
                events.dragged_element = Some((id, resp.drag_delta() / c.s.max(0.1), true));
            } else if resp.drag_stopped() {
                events.dragged_element = Some((id, egui::Vec2::ZERO, false));
            } else if resp.hovered() {
                c.ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if resp.clicked() || resp.drag_started() {
                events.pressed_element = Some(id);
            }
            if selected_element == Some(id) {
                let sel_col = Color32::from_rgb(56, 168, 255);
                c.stroke(ex - 2.0, ey - 2.0, r.w + 4.0, r.h + 4.0, 4.0, 1.25, sel_col);
                for (hx, hy) in [
                    (ex - 3.0, ey - 3.0),
                    (ex + r.w, ey - 3.0),
                    (ex - 3.0, ey + r.h),
                    (ex + r.w, ey + r.h),
                ] {
                    c.fill(hx, hy, 3.0, 3.0, 1.0, sel_col);
                }
            }
        }
    }

    events
}

/// 课程岛设计工坊实时预览舞台：`preview_mode` = `0` 实时课表，`1` 课前提醒示例，`2` 上课中示例。
pub fn draw_course_preview_studio(ui: &mut egui::Ui, cfg: &config::Config, preview_mode: u8) {
    let a = sample_course_alert(cfg, preview_mode);
    let w = 232.0_f32;
    let h = 140.0_f32;
    let dark = ui.ctx().style().visuals.dark_mode;
    let avail_w = ui.available_width().max(w + 24.0);
    let show_main_pill = avail_w >= 400.0;
    let pill_w = 118.0_f32;
    let pill_h = 30.0_f32;
    let stage_h = 174.0_f32;
    let (stage_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, stage_h), egui::Sense::hover());
    let painter = ui.painter_at(stage_rect);

    let stage_bg = if dark {
        Color32::from_rgb(14, 17, 23)
    } else {
        Color32::from_rgb(233, 238, 245)
    };
    let stage_border = if dark {
        Color32::from_white_alpha(20)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 26)
    };
    painter.rect_filled(stage_rect, 12.0, stage_bg);
    painter.rect_stroke(
        stage_rect,
        12.0,
        egui::Stroke::new(1.0_f32, stage_border),
        egui::StrokeKind::Inside,
    );

    let group_w = if show_main_pill { w + OUT_GAP + pill_w } else { w };
    let start_x = stage_rect.center().x - group_w * 0.5;
    let start_y = stage_rect.center().y - h * 0.5;
    let inner = egui::Rect::from_min_size(egui::pos2(start_x, start_y), egui::vec2(w, h));
    let r_corner = cfg.course_corner_r.clamp(4.0, 22.0);

    // 桌面主岛停靠位置示意胶囊（右侧紧贴 OUT_GAP = 8px，顶边对齐）
    if show_main_pill {
        let pill_rect = egui::Rect::from_min_size(
            egui::pos2(inner.right() + OUT_GAP, inner.top()),
            egui::vec2(pill_w, pill_h),
        );
        let pill_bg = if dark {
            Color32::from_rgba_unmultiplied(26, 29, 38, 228)
        } else {
            Color32::from_rgba_unmultiplied(36, 40, 50, 222)
        };
        painter.rect_filled(pill_rect, pill_h * 0.5, pill_bg);
        painter.rect_stroke(
            pill_rect,
            pill_h * 0.5,
            egui::Stroke::new(0.9_f32, Color32::from_white_alpha(26)),
            egui::StrokeKind::Inside,
        );
        painter.circle_filled(
            egui::pos2(pill_rect.left() + 14.0, pill_rect.center().y),
            3.0,
            Color32::from_rgb(52, 211, 153),
        );
        painter.text(
            egui::pos2(pill_rect.left() + 24.0, pill_rect.center().y),
            egui::Align2::LEFT_CENTER,
            &a.start,
            egui::FontId::proportional(10.5),
            Color32::from_white_alpha(232),
        );
        painter.text(
            egui::pos2(pill_rect.right() - 12.0, pill_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            crate::locale::tx("主岛"),
            egui::FontId::proportional(9.5),
            Color32::from_white_alpha(132),
        );
    }

    let card = Card::new(ui, inner.min, inner).ghost();
    let alpha_u8 = ((cfg.course_card_alpha.clamp(30, 100) as f32 / 100.0) * 245.0) as u8;
    let base_bg = crate::auralsle_ai_status::plugins::active_win_fill(alpha_u8)
        .unwrap_or_else(|| Color32::from_rgba_unmultiplied(26, 28, 36, alpha_u8));
    card.fill(0.0, 0.0, w, h, r_corner, base_bg);
    card.stroke(0.0, 0.0, w, h, r_corner, 0.85, Color32::from_white_alpha(26));
    draw_course_by_style(&card, 0.0, 0.0, w, h, &a, cfg);
}

/// 计算本帧课程岛的屏幕矩形、淡入系数与动态圆角比例 `morph_t`
/// （收起时从 232×140 方形卡片平滑收缩为 32×32 正圆并跟随主岛上收；展开时从圆球下落舒展为方形卡片）。
pub fn course_module_geometry(
    c: &Card,
    cx: f32,
    island_w: f32,
    progress: f32,
    side: bool,
) -> Option<(egui::Rect, f32, f32)> {
    let pin_course = auralsle_ai_status::is_course_island_editing();
    if side || (progress < 0.03 && !pin_course) {
        return None;
    }
    let now = chrono::Local::now().timestamp();
    if !pin_course && auralsle_ai_status::course::alert_detail(now).is_none() {
        return None;
    }
    let p = if pin_course { 1.0 } else { progress.clamp(0.0, 1.0) };
    let e = p * p * (3.0 - 2.0 * p);
    const CARD_W: f32 = 232.0;
    const CARD_H: f32 = 140.0;
    const CIRCLE_D: f32 = 32.0;
    let ref_w = if pin_course && progress < 0.03 { auralsle_ai_status::PANEL_W } else { island_w };
    // 宽度与高度同步从 32×32 正圆展开到 232×140 方形卡片（收起时从方形收缩为正圆）
    let sw = CIRCLE_D + (CARD_W - CIRCLE_D) * e;
    let sh = CIRCLE_D + (CARD_H - CIRCLE_D) * e;
    // 右缘紧贴主岛左缘外侧 OUT_GAP，收起变圆的同时向主岛靠拢并随主岛向上收起
    let right_anchor = cx - ref_w / 2.0 - OUT_GAP + (1.0 - e) * 14.0;
    let bx = right_anchor - sw;
    let by = -(1.0 - e).powf(1.35) * 26.0;
    let fade = (p / 0.22).clamp(0.0, 1.0) * (0.35 + 0.65 * e);
    Some((c.rect(bx, by, sw, sh), fade, e))
}

// ---------------------------------------------------------------
// 设备药丸模板（统一 8px 间距、与主岛/课程岛严格对齐、全样式跟随主题背景与鼠标光斑联动）
// ---------------------------------------------------------------

/// 药丸标准高度：与收起态主岛高度（`BAR_H = 30.0`）保持一致，展开主岛时绝不被拉长。
pub const DEVICE_PILL_MIN_H: f32 = 28.0;
pub const DEVICE_PILL_MAX_H: f32 = 32.0;
pub const DEVICE_PILL_STD_H: f32 = 30.0;
/// 单枚药丸宽度：两枚并排（112 + 8 + 112 = 232）正好等于课程岛宽度 `CARD_W = 232.0`。
pub const DEVICE_PILL_UNIT_W: f32 = 112.0;
/// 两行药丸之间的垂直间隙（统一为 `OUT_GAP = 8.0`）。
pub const DEVICE_PILL_ROW_GAP: f32 = OUT_GAP;
/// 有课程岛时药丸与课程岛之间的垂直间隙（统一为 `OUT_GAP = 8.0`，与水平间距完全一致）。
pub const DEVICE_PILL_GAP_Y: f32 = OUT_GAP;
/// 同一行两枚药丸之间的水平间隙（统一为 `OUT_GAP = 8.0`）。
pub const DEVICE_PILL_GAP_X: f32 = OUT_GAP;
/// 药丸 ↔ 主岛的水平边距：恒等于主岛 ↔ 课程岛的边距（`OUT_GAP = 8.0`）。
pub const DEVICE_PILL_EDGE_GAP: f32 = OUT_GAP;
/// 最多同时显示几枚；多出来的设备折成一枚「+N」溢出药丸。
pub const DEVICE_PILL_MAX: usize = 4;
/// 屏幕水平安全边距：药丸任何情况下都不会贴边或被裁。
pub const PILL_SAFE_MARGIN: f32 = 12.0;

/// 药丸位置模式：0 自动 / 1 固定主岛左侧 / 2 固定主岛右侧。
pub const PILL_PLACEMENT_NAMES: [(u8, &str); 3] = [
    (0, "自动"),
    (1, "主岛左侧"),
    (2, "主岛右侧"),
];

#[derive(Clone, Copy)]
pub struct PillArea {
    pub win: egui::Rect,
    pub island: egui::Rect,
    pub course: Option<egui::Rect>,
    pub mode: u8,
}

#[derive(Clone, Copy)]
pub struct PillPlacement {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fade: f32,
    pub rect: egui::Rect,
    /// >0 表示这一枚是「还有 N 台设备」的溢出药丸。
    pub overflow: usize,
}

fn pill_prev_slot() -> &'static std::sync::Mutex<Vec<(f32, f32)>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Vec<(f32, f32)>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn pill_hover_slot() -> &'static std::sync::Mutex<Vec<egui::Rect>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Vec<egui::Rect>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

pub fn pill_hover_rects() -> Vec<egui::Rect> {
    pill_hover_slot().lock().ok().map(|s| s.clone()).unwrap_or_default()
}

pub(crate) fn clear_pill_hover_rects() {
    if let Ok(mut slot) = pill_hover_slot().lock() {
        slot.clear();
    }
}

fn record_pill_hover(rects: Vec<egui::Rect>) {
    if let Ok(mut slot) = pill_hover_slot().lock() {
        *slot = rects;
    }
}

/// 本帧所有设备药丸的自适应布局（与主岛、课程岛严格对齐，水平与垂直间距统一为 `OUT_GAP = 8.0`）。
pub fn device_pill_layout(
    c: &Card,
    cx: f32,
    island_w: f32,
    progress: f32,
    side: bool,
    count: usize,
    area: PillArea,
) -> Vec<PillPlacement> {
    let _ = (cx, island_w);
    let clear_prev = |slot: &mut Vec<(f32, f32)>| {
        slot.clear();
        record_pill_hover(Vec::new());
    };
    if side || count == 0 {
        clear_prev(&mut pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner()));
        return Vec::new();
    }
    if auralsle_ai_status::is_course_island_editing() {
        clear_prev(&mut pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner()));
        return Vec::new();
    }
    let preview = std::env::var_os("AURALSLE_PILL_PIN").is_some();
    if !preview && progress < 0.015 {
        clear_prev(&mut pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner()));
        return Vec::new();
    }
    let p = if preview { 1.0 } else { progress.clamp(0.0, 1.0) };
    let e = p * p * (3.0 - 2.0 * p);
    if e <= 0.015 {
        clear_prev(&mut pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner()));
        return Vec::new();
    }

    let local = |r: egui::Rect| {
        egui::Rect::from_min_max(c.to_local(r.min), c.to_local(r.max))
    };
    let win = local(area.win);
    let body = local(area.island);
    let course = area.course.map(local);
    let safe = PILL_SAFE_MARGIN;
    // [MoFeng2223/BrimDeck 无线外设设备岛 (需求 6b)]：
    // 当 `device_display_mode == 1` 时，不再拆分为多枚小设备胶囊，而是在主岛侧翼（或课程岛下方）生成一整座
    // 集中显示「鼠标、键盘、耳机、手柄」四类外设电量的 BrimDeck 设备岛 (188×86px)，电量低时自动变红提醒！
    // 当用户选择「设备岛」(`device_display_mode == 1`) 时，无线外设集中在展开态「设备岛」(`Page 13`) 页面内展示，隐藏岛外侧翼胶囊
    if !cfg!(test) && config::get().device_display_mode == 1 {
        clear_prev(&mut pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner()));
        return Vec::new();
    }
    if false {
        let hub_w = 188.0_f32;
        let hub_h = 86.0_f32;
        let anchor_r = body.left() - DEVICE_PILL_EDGE_GAP;
        let right_edge = body.right() + DEVICE_PILL_EDGE_GAP;
        let prefer_right = area.mode == 2;
        let x = if !prefer_right && anchor_r - hub_w >= win.left() + safe {
            anchor_r - hub_w
        } else if right_edge + hub_w <= win.right() - safe {
            right_edge
        } else {
            (anchor_r - hub_w).clamp(win.left() + safe, (win.right() - safe - hub_w).max(win.left() + safe))
        };
        let max_y = (win.bottom() - safe - hub_h).max(win.top());
        let y = if let Some(cr) = course {
            let below = cr.bottom() + DEVICE_PILL_GAP_Y;
            if below + hub_h <= win.bottom() - safe {
                below
            } else {
                (cr.top() - DEVICE_PILL_GAP_Y - hub_h).max(win.top()).min(max_y)
            }
        } else {
            (body.top() - (1.0 - e) * 10.0).clamp(win.top(), max_y)
        };
        let rect = c.rect(x, y, hub_w, hub_h);
        record_pill_hover(vec![rect.expand(6.0)]);
        return vec![PillPlacement {
            x,
            y,
            w: hub_w,
            h: hub_h,
            fade: e,
            rect,
            overflow: 99, // 标记为 BrimDeck 四合一无线外设设备岛
        }];
    }
    let n = count.min(DEVICE_PILL_MAX);
    // 药丸高度固定为标准胶囊高度 30.0（与收起态主岛一致），不会因主岛展开变高而被拉肥到 38px。
    let pill_h = DEVICE_PILL_STD_H;

    // 药丸↔主岛的水平边距恒等于主岛↔课程岛的边距（OUT_GAP = 8.0）。
    let anchor_r = body.left() - DEVICE_PILL_EDGE_GAP; // 左侧模式：药丸组右缘（与课程岛右缘完全齐平）
    let right_edge = body.right() + DEVICE_PILL_EDGE_GAP; // 右侧模式：药丸组左缘

    let solve = |flip: bool| -> Option<(usize, f32, bool)> {
        let avail_w = if flip {
            win.right() - safe - right_edge
        } else {
            anchor_r - (win.left() + safe)
        };
        let per_row = (((avail_w + DEVICE_PILL_GAP_X)
            / (DEVICE_PILL_UNIT_W + DEVICE_PILL_GAP_X))
            .floor() as usize)
            .clamp(1, 2)
            .min(n);
        let group_w = per_row as f32 * DEVICE_PILL_UNIT_W
            + (per_row - 1) as f32 * DEVICE_PILL_GAP_X;
        let x0 = if flip { right_edge } else { anchor_r - group_w };
        if x0 < win.left() + safe || x0 + group_w > win.right() - safe {
            None
        } else {
            Some((per_row, x0, flip))
        }
    };
    let sides: &[bool] = match area.mode {
        1 => &[false, true],
        2 => &[true, false],
        _ => &[false, true],
    };
    let mut pick = None;
    for &flip in sides {
        if let Some(v) = solve(flip) {
            pick = Some(v);
            break;
        }
    }
    let (per_row, x0, chosen_flip) = match pick {
        Some(v) => v,
        None => {
            let flip = sides[0];
            let group_w = DEVICE_PILL_UNIT_W;
            let raw_x = if flip { right_edge } else { anchor_r - group_w };
            let max_x = (win.right() - safe - group_w).max(win.left() + safe);
            (1, raw_x.clamp(win.left() + safe, max_x), flip)
        }
    };
    let rows = (n + per_row - 1) / per_row;
    let group_h = rows as f32 * pill_h
        + (rows - 1) as f32 * DEVICE_PILL_ROW_GAP;

    let max_y = (win.bottom() - safe - group_h).max(win.top());
    let y0 = if let Some(cr) = course {
        let below = cr.bottom() + DEVICE_PILL_GAP_Y;
        if below + group_h <= win.bottom() - safe {
            below
        } else {
            let above = cr.top() - DEVICE_PILL_GAP_Y - group_h;
            if above >= win.top() { above } else { max_y }
        }
    } else {
        // 无课程岛时：药丸从主岛侧边柔和展开对齐 body.top()，不与左侧时间胶囊抢占同一轨迹
        (body.top() - (1.0 - e) * 10.0).clamp(win.top(), max_y)
    };

    let x_tuck = (1.0 - e) * 14.0 * if chosen_flip { -1.0 } else { 1.0 };
    let mut prev = pill_prev_slot().lock().unwrap_or_else(|e| e.into_inner());
    prev.clear();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let col = i % per_row;
        let row = i / per_row;
        // 每一行若不足 per_row（如共 3 台设备时的第 2 行单枚药丸），在左侧模式下同样贴齐 anchor_r（与主岛保持固定 8px 间距）
        let row_items = (n - row * per_row).min(per_row);
        let row_w = row_items as f32 * DEVICE_PILL_UNIT_W + (row_items - 1) as f32 * DEVICE_PILL_GAP_X;
        let row_x0 = if !chosen_flip && row_items < per_row {
            (anchor_r - row_w).max(win.left() + safe)
        } else {
            x0
        };
        let x = (row_x0 + col as f32 * (DEVICE_PILL_UNIT_W + DEVICE_PILL_GAP_X) + x_tuck)
            .clamp(win.left() + safe, (win.right() - safe - DEVICE_PILL_UNIT_W).max(win.left() + safe));
        let y = y0 + row as f32 * (pill_h + DEVICE_PILL_ROW_GAP);
        prev.push((x, y));
        let overflow = if count > DEVICE_PILL_MAX && i == n - 1 {
            count - (n - 1)
        } else {
            0
        };
        out.push(PillPlacement {
            x,
            y,
            w: DEVICE_PILL_UNIT_W,
            h: pill_h,
            fade: e,
            rect: c.rect(x, y, DEVICE_PILL_UNIT_W, pill_h),
            overflow,
        });
    }
    record_pill_hover(out.iter().map(|p: &PillPlacement| p.rect.expand(6.0)).collect());
    out
}

/// 与「灵屿 AuraIsle」灵动玻璃与暗色极简 Bento 设计语言统一的 4 套设备胶囊 UI。
pub const PILL_STYLE_NAMES: [(u8, &str); 4] = [
    (0, "极光玻璃"),
    (1, "极简弧环"),
    (2, "磨砂能轨"),
    (3, "灵动微卡"),
];

/// 所有预设及 BrimDeck 设备岛统一采用与主岛展开态/课程岛一致的 14px 圆角。
pub fn pill_style_corner_radius(_style: u8, h: f32) -> f32 {
    14.0_f32.min(h * 0.5)
}

// ---------------------------------------------------------------
// [React Bits · DavidHDev/react-bits] 核心微交互动画原语移植：
// 1. ClickSpark (https://reactbits.dev/animations/click-spark)：点击处 8 芒放射火花脉冲
// 2. GlareHover (https://reactbits.dev/animations/glare-hover)：卡片悬停 135° 斜向高光扫掠
// 3. Magnet     (https://reactbits.dev/animations/magnet)：控件磁吸指针引力偏移
// ---------------------------------------------------------------

#[derive(Clone, Copy)]
struct ClickSparkItem {
    pos: egui::Pos2,
    at: f64,
    color: Color32,
}

fn click_spark_slot() -> &'static std::sync::Mutex<Vec<ClickSparkItem>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Vec<ClickSparkItem>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(Vec::with_capacity(12)))
}

fn settings_spark_slot() -> &'static std::sync::Mutex<Vec<ClickSparkItem>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Vec<ClickSparkItem>>> =
        std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(Vec::with_capacity(12)))
}

/// 在岛体画布真实鼠标点击坐标处触发一次 React Bits `<ClickSpark />` 8 芒星放射微光动画。
pub fn trigger_click_spark(pos: egui::Pos2, now: f64, color: Color32) {
    if let Ok(mut list) = click_spark_slot().lock() {
        list.retain(|s| (now - s.at).abs() < 0.40);
        // 同一帧去重：距离极近且时间间隔 < 25ms 不重复叠加
        if list.last().is_some_and(|last| (now - last.at).abs() < 0.025 && last.pos.distance(pos) < 4.0) {
            return;
        }
        if list.len() >= 10 {
            list.remove(0);
        }
        list.push(ClickSparkItem { pos, at: now, color });
    }
}

/// 在设置窗口真实鼠标点击坐标处触发一次 React Bits `<ClickSpark />` 8 芒星放射微光动画。
pub fn trigger_settings_click_spark(pos: egui::Pos2, now: f64, color: Color32) {
    if let Ok(mut list) = settings_spark_slot().lock() {
        list.retain(|s| (now - s.at).abs() < 0.40);
        if list.last().is_some_and(|last| (now - last.at).abs() < 0.025 && last.pos.distance(pos) < 4.0) {
            return;
        }
        if list.len() >= 10 {
            list.remove(0);
        }
        list.push(ClickSparkItem { pos, at: now, color });
    }
}

/// 是否有正在播放的岛上 `<ClickSpark />` 粒子。
pub fn has_active_click_sparks(now: f64) -> bool {
    click_spark_slot()
        .lock()
        .ok()
        .is_some_and(|list| list.iter().any(|s| now >= s.at && now - s.at < 0.40))
}

fn draw_spark_list(painter: &egui::Painter, list: &mut Vec<ClickSparkItem>, now: f64) {
    list.retain(|s| now >= s.at && now - s.at < 0.40);
    for s in list.iter() {
        let t = ((now - s.at) / 0.40).clamp(0.0, 1.0) as f32;
        // React Bits ClickSpark ease-out: t * (2.0 - t)
        let eased = t * (2.0 - t);
        let radius = 21.0 * eased;
        let line_len = 8.5 * (1.0 - eased);
        let alpha = ((1.0 - eased).powf(0.82) * 245.0).clamp(0.0, 255.0) as u8;
        if alpha < 4 || line_len < 0.4 {
            continue;
        }
        let col = Color32::from_rgba_unmultiplied(s.color.r(), s.color.g(), s.color.b(), alpha);
        let core_col = Color32::from_rgba_unmultiplied(255, 255, 255, (alpha as u16 * 3 / 4) as u8);
        if t < 0.35 {
            painter.circle_filled(s.pos, (1.0 - t / 0.35) * 2.8, core_col);
        }
        for i in 0..8 {
            let angle = (i as f32) * (std::f32::consts::TAU / 8.0);
            let dir = egui::vec2(angle.cos(), angle.sin());
            let p1 = s.pos + dir * radius;
            let p2 = s.pos + dir * (radius + line_len);
            painter.line_segment([p1, p2], egui::Stroke::new(1.6_f32, col));
        }
    }
}

/// 绘制所有活跃的岛体 React Bits `<ClickSpark sparkCount={8} duration={400} easing="ease-out" />` 粒子。
pub fn paint_click_sparks(painter: &egui::Painter, now: f64) {
    let Ok(mut list) = click_spark_slot().lock() else { return };
    draw_spark_list(painter, &mut list, now);
}

/// 在设置窗口最上层绘制跟随鼠标位置的 React Bits `<ClickSpark />` 粒子并自动请求重绘。
pub fn paint_settings_click_sparks(ctx: &egui::Context, now: f64) {
    let Ok(mut list) = settings_spark_slot().lock() else { return };
    if list.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("rb_settings_click_sparks_layer"),
    ));
    draw_spark_list(&painter, &mut list, now);
    if !list.is_empty() {
        ctx.request_repaint();
    }
}

/// 已按用户要求取消悬停内部方块（修复图一红框底部方块遮挡问题）。
pub fn paint_ui_glare_hover(_ui: &egui::Ui, _rect: egui::Rect, _corner_r: f32, _accent: Color32) {}

/// React Bits `<Magnet padding={radius} magnetStrength={strength} />`：计算指针靠近时的磁吸位移。
pub fn magnet_offset(
    cursor: Option<egui::Pos2>,
    target_center: egui::Pos2,
    padding: f32,
    strength: f32,
) -> egui::Vec2 {
    let Some(cur) = cursor else { return egui::Vec2::ZERO };
    let delta = cur - target_center;
    let dist = delta.length();
    if dist >= padding || dist < 0.01 {
        return egui::Vec2::ZERO;
    }
    let falloff = 1.0 - (dist / padding);
    let smooth = falloff * falloff * (3.0 - 2.0 * falloff);
    (delta / strength.max(1.0)) * smooth
}

/// React Bits `<GlareHover glareAngle={-35} glareOpacity={0.18} />`：
/// 当指针悬停在卡片上时，绘制一道柔和的斜向镜面流光扫过卡片内部。
pub fn paint_glare_hover(
    _c: &Card,
    _x: f32,
    _y: f32,
    _w: f32,
    _h: f32,
    _corner_r: f32,
    _accent: Color32,
) {}

/// 所有预设均由 `App::paint_card_body` 绘制与主岛/课程岛同源的实时皮肤材质底板与鼠标光斑联动。
pub fn pill_style_owns_background(_style: u8) -> bool {
    false
}

/// 药丸配色：由当前皮肤调色板推出，浅色皮肤自动换成深字浅底。
#[derive(Clone, Copy)]
pub struct PillTheme {
    pub ink: Color32,
    pub muted: Color32,
    pub rim: Color32,
    pub surface: Color32,
    pub segment: Color32,
    pub light: bool,
}

impl PillTheme {
    pub fn from_skin(ink: [u8; 3], light: bool) -> Self {
        if light {
            Self {
                ink: Color32::from_rgb(ink[0], ink[1], ink[2]),
                muted: Color32::from_rgba_unmultiplied(70, 68, 74, 195),
                rim: Color32::from_rgba_unmultiplied(40, 38, 44, 48),
                surface: Color32::from_rgba_unmultiplied(252, 251, 248, 42),
                segment: Color32::from_rgba_unmultiplied(210, 214, 224, 58),
                light: true,
            }
        } else {
            Self {
                ink: Color32::from_rgb(ink[0], ink[1], ink[2]),
                muted: Color32::from_rgba_unmultiplied(224, 228, 236, 190),
                rim: Color32::from_white_alpha(36),
                surface: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                segment: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                light: false,
            }
        }
    }
}

/// 设备药丸模板：任何设备连上后直接套用，`style` 决定 8 款预设中的一款。
/// 所有预设底层均由 `App::paint_card_body` 渲染与主岛/课程岛一致的皮肤材质底（悬浮云/液态玻璃/毛玻璃/奶油）与鼠标追光联动。
#[derive(Clone, Copy)]
pub struct DevicePill {
    pub theme: PillTheme,
    pub style: u8,
    pub icon_tint: Color32,
}

impl Default for DevicePill {
    fn default() -> Self {
        Self {
            theme: PillTheme::from_skin([255, 255, 255], false),
            style: 0,
            icon_tint: Color32::WHITE,
        }
    }
}

impl DevicePill {
    /// 电量强调色：低电红、中电黄、正常蓝、未知灰；浅底自动换成更深的蓝。
    fn accent(&self, battery: Option<u8>) -> Color32 {
        match battery {
            Some(b) if b <= 20 => theme::RED,
            Some(b) if b <= 45 => Color32::from_rgb(251, 191, 36),
            Some(_) if self.theme.light => Color32::from_rgb(16, 108, 196),
            Some(_) => Color32::from_rgb(125, 211, 252),
            None => theme::GRAY,
        }
    }

    fn label(kind: crate::bt::DeviceKind) -> &'static str {
        use crate::bt::DeviceKind::*;
        match kind {
            Headphones | Earbuds | EarbudsStem | EarbudsStemTips | OpenEar | Bone | HearingAid => "耳机",
            Speaker => "音箱",
            Mic => "麦克风",
            Keyboard => "键盘",
            Mouse => "鼠标",
            Trackpad => "触控板",
            Pen => "手写笔",
            Presenter | Remote => "遥控",
            Gamepad | JoyCon => "手柄",
            Phone => "手机",
            Tablet => "平板",
            Watch => "手表",
            Band => "手环",
            Health => "穿戴",
            Receiver24G => "接收器",
            Other => "设备",
        }
    }

    fn value(battery: Option<u8>) -> String {
        battery
            .map(|b| format!("{b}%"))
            .unwrap_or_else(|| "在线".to_owned())
    }

    /// 紧凑 14×8 电池壳 + 正极 + 电量填充（与右侧百分比动态排布，绝不与文字重叠）。
    #[allow(dead_code)]
    fn battery_icon(c: &Card, x: f32, y: f32, b: u8, col: Color32) {
        c.stroke(x, y, 14.0, 8.0, 2.2, 1.0, col);
        c.fill(x + 14.4, y + 2.2, 1.5, 3.6, 0.7, col);
        let fw = 10.4 * (b as f32 / 100.0).clamp(0.0, 1.0);
        if fw > 0.5 {
            c.fill(x + 1.8, y + 1.6, fw, 4.8, 1.0, col);
        }
    }

    fn icon(
        &self,
        c: &Card,
        d: &crate::bt::Device,
        x: f32,
        cy: f32,
        size: f32,
        fade: f32,
        tint: Color32,
    ) {
        crate::extras::device_icon_line(
            c,
            d.kind,
            x,
            cy - size * 0.5,
            size,
            paint::alpha(tint, fade),
        );
    }

    #[allow(dead_code)]
    fn icon_badge(&self, c: &Card, d: &crate::bt::Device, x: f32, cy: f32, fade: f32, _acc: Color32) {
        let t = self.theme;
        let bg = Color32::from_rgba_unmultiplied(t.ink.r(), t.ink.g(), t.ink.b(), 16);
        c.fill(x, cy - 9.0, 18.0, 18.0, 5.5, paint::alpha(bg, fade));
        self.icon(c, d, x + 2.5, cy, 13.0, fade, t.ink);
    }

    fn draw_overflow(&self, c: &Card, p: &PillPlacement) {
        let (x, y, w, h, fade) = (p.x, p.y, p.w, p.h, p.fade);
        let a = |col: Color32| paint::alpha(col, fade);
        c.text(
            x + w * 0.5,
            y + h * 0.5 + 3.8,
            &format!("+{}", p.overflow),
            10.5,
            W::Bold,
            a(self.theme.ink),
            H::Center,
        );
    }

    pub fn draw(&self, c: &Card, p: &PillPlacement, d: &crate::bt::Device) {
        let (x, y, w, h, fade) = (p.x, p.y, p.w, p.h, p.fade);
        if w < 24.0 || fade <= 0.01 {
            return;
        }
        let a = |col: Color32| paint::alpha(col, fade);
        let t = self.theme;
        let acc = self.accent(d.battery);
        let col = a(acc);
        let ink = a(t.ink);
        let muted = a(t.muted);
        let rim = a(t.rim);
        let val = Self::value(d.battery);
        let label = Self::label(d.kind);
        let cy = y + h * 0.5;
        let round = pill_style_corner_radius(self.style, h);

        let ratio = d.battery.unwrap_or(100) as f32 / 100.0;
        let is_voltide = d.id.starts_with("VOLTIDE_");
        let is_low = d.battery.is_some_and(|b| b <= 20);
        let _ = (muted, rim, is_voltide, round);
        paint_glare_hover(c, x, y, w, h, round, acc);

        let glass_fill = a(Color32::from_rgba_unmultiplied(t.ink.r(), t.ink.g(), t.ink.b(), if t.light { 14 } else { 15 }));
        let glass_rim = a(Color32::from_rgba_unmultiplied(t.ink.r(), t.ink.g(), t.ink.b(), if t.light { 26 } else { 28 }));
        let track_col = a(Color32::from_rgba_unmultiplied(t.ink.r(), t.ink.g(), t.ink.b(), if t.light { 22 } else { 20 }));
        let val_col = if is_low { col } else { ink };

        let icon_cx = x + 15.0;
        let val_x = x + w - 9.5;
        let subtle_ink = a(Color32::from_rgba_unmultiplied(t.ink.r(), t.ink.g(), t.ink.b(), if t.light { 160 } else { 180 }));
        match self.style % 4 {
            // 0 极光玻璃（Aura Glass）：左侧磨砂玻璃图标徽章 + 垂直居中标题与百分比 + 均衡进度细轨
            0 => {
                c.circle(icon_cx, cy, 9.2, glass_fill);
                c.ring(icon_cx, cy, 9.2, 0.7, glass_rim);
                self.icon(c, d, icon_cx - 5.2, cy, 10.4, fade, ink);

                let text_l = x + 28.0;
                let text_cy = cy - 2.6;
                c.centered_text(text_l, text_cy, label, 9.2, W::Semibold, ink, H::Left);
                c.centered_text(val_x, text_cy, &val, 9.4, W::Bold, val_col, H::Right);

                let rail_y = y + h - 6.2;
                let rail_w = (w - 37.5).max(24.0);
                c.fill(text_l, rail_y, rail_w, 2.0, 1.0, track_col);
                let fill_w = (rail_w * ratio.clamp(0.06, 1.0)).max(3.0);
                c.fill(text_l, rail_y, fill_w, 2.0, 1.0, col);
            }
            // 1 极简弧环（Aura Arc）：紧凑顺滑电量弧环包裹图标 + 单行设备名与居中粗体读数
            1 => {
                let r_ring = 9.2_f32;
                c.ring(icon_cx, cy, r_ring, 1.8, track_col);
                let a0 = -std::f32::consts::FRAC_PI_2;
                let span = std::f32::consts::TAU * ratio.clamp(0.05, 1.0);
                c.arc(icon_cx, cy, r_ring, a0, a0 + span, 2.0, col);
                self.icon(c, d, icon_cx - 4.9, cy, 9.8, fade, ink);

                c.text(x + 28.5, cy + 3.4, label, 9.2, W::Semibold, ink, H::Left);
                c.text(val_x, cy + 3.6, &val, 9.6, W::Bold, val_col, H::Right);
            }
            // 2 磨砂能轨（Aura Rail）：上行图标/名称/数值对齐 + 下行整条连续胶囊磨砂电量轨
            2 => {
                self.icon(c, d, x + 14.5 - 5.2, y + 10.8, 10.4, fade, ink);
                c.text(x + 23.0, y + 14.0, label, 9.0, W::Semibold, ink, H::Left);
                c.text(val_x, y + 14.2, &val, 9.2, W::Bold, if is_low { col } else { subtle_ink }, H::Right);

                let track_x = x + 9.5;
                let track_w = (w - 19.0).max(32.0);
                let rail_y = y + h - 6.6;
                c.fill(track_x, rail_y, track_w, 2.8, 1.4, track_col);
                let fill_w = (track_w * ratio.clamp(0.06, 1.0)).max(4.0);
                c.fill(track_x, rail_y, fill_w, 2.8, 1.4, col);
            }
            // 3 灵动微卡（Aura Bento）：同心 10px 圆角左侧磨砂图标盒 + 右侧微透状态药丸读数
            _ => {
                let badge_s = (h - 10.0).max(16.0);
                let bx = x + 5.0;
                let by = y + (h - badge_s) * 0.5;
                c.fill(bx, by, badge_s, badge_s, 9.0, glass_fill);
                c.stroke(bx, by, badge_s, badge_s, 9.0, 0.7, glass_rim);
                self.icon(c, d, bx + badge_s * 0.5 - 5.2, cy, 10.4, fade, ink);

                c.text(bx + badge_s + 5.5, cy + 3.4, label, 9.0, W::Semibold, ink, H::Left);

                let chip_w = 34.0_f32;
                let chip_h = badge_s;
                let chip_x = x + w - chip_w - 5.0;
                let chip_y = by;
                let chip_fill = if d.battery.is_some() {
                    a(Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if t.light { 28 } else { 32 }))
                } else {
                    glass_fill
                };
                let chip_stroke = if d.battery.is_some() {
                    a(Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if t.light { 86 } else { 88 }))
                } else {
                    glass_rim
                };
                c.fill(chip_x, chip_y, chip_w, chip_h, 9.5, chip_fill);
                c.stroke(chip_x, chip_y, chip_w, chip_h, 9.5, 0.65, chip_stroke);
                c.text(chip_x + chip_w * 0.5, cy + 3.3, &val, 8.8, W::Bold, val_col, H::Center);
            }
        }
        let bus = if d.id.starts_with("VOLTIDE_") { "Voltide 2.4GHz" } else { "Bluetooth" };
        let tip = match d.battery {
            Some(b) => format!("{} ({bus})
剩余电量：{b}%", d.name),
            None => format!("{} ({bus})
状态：已连接", d.name),
        };
        let _ = tip;
    }
}

/// 把当前连接的每台设备套进 `DevicePill` 模板，画成互不相连的独立药丸。
/// 内容画在 `content_from` 之后，颜色来自皮肤调色板而不是写死常量。
pub fn draw_device_pills(
    c: &Card,
    layout: &[PillPlacement],
    devices: &[crate::bt::Device],
    icon_tint: Color32,
    theme: PillTheme,
    style: u8,
) {
    if layout.is_empty() {
        return;
    }
    let mut outer = c.clone();
    outer.painter = c.ui.painter().with_clip_rect(c.ui.max_rect());
    if layout.first().is_some_and(|p| p.overflow == 99) {
        draw_brimdeck_device_island(&outer, &layout[0], devices, theme);
        return;
    }
    let tpl = DevicePill { theme, style, icon_tint };
    for (p, d) in layout.iter().zip(devices.iter()) {
        if p.overflow > 0 {
            tpl.draw_overflow(&outer, p);
        } else {
            tpl.draw(&outer, p, d);
        }
    }
}

/// [MoFeng2223/BrimDeck 移植] 无线外设四合一集中电量岛（鼠标、键盘、耳机、手柄集中显示 + 低电量自动变色告警提醒）：
fn draw_brimdeck_device_island(
    c: &Card,
    p: &PillPlacement,
    devices: &[crate::bt::Device],
    theme: PillTheme,
) {
    use crate::bt::DeviceKind;
    let card = c.faded(p.fade);
    let (x, y, w, h) = (p.x, p.y, p.w, p.h);
    let fg = theme.ink;
    let muted = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 148);
    let cell_bg = if theme.light {
        Color32::from_rgba_unmultiplied(0, 0, 0, 14)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 13)
    };

    // 顶栏：左侧「外设电量 · BrimDeck」，右侧低电告警或在线数量胶囊
    let low_cnt = devices.iter().filter(|d| d.battery.is_some_and(|b| b <= 20)).count();
    card.text(x + 10.0, y + 14.5, "外设电量", 9.2, W::Bold, fg, H::Left);
    let badge_txt = if low_cnt > 0 {
        format!("⚠ {low_cnt} 项低电")
    } else {
        format!("{} 台在线", devices.len())
    };
    let badge_col = if low_cnt > 0 {
        Color32::from_rgb(248, 113, 113)
    } else {
        Color32::from_rgb(52, 211, 153)
    };
    let bw = card.text_w(&badge_txt, 7.6, W::Bold) + 10.0;
    card.fill(x + w - 8.0 - bw, y + 4.5, bw, 13.0, 6.5, badge_col.gamma_multiply(0.20));
    card.stroke(x + w - 8.0 - bw, y + 4.5, bw, 13.0, 6.5, 0.7, badge_col.gamma_multiply(0.65));
    card.text(x + w - 8.0 - bw * 0.5, y + 13.5, &badge_txt, 7.6, W::Bold, badge_col, H::Center);

    // 2×2 集中网格：鼠标 (Mouse)、键盘 (Keyboard)、耳机 (Audio)、手柄 (Gamepad)
    let find_kind = |pred: fn(DeviceKind) -> bool| -> Option<&crate::bt::Device> {
        devices.iter().find(|d| pred(d.kind))
    };
    let slots: [(&str, DeviceKind, Option<&crate::bt::Device>); 4] = [
        ("鼠标", DeviceKind::Mouse, find_kind(|k| k == DeviceKind::Mouse)),
        ("键盘", DeviceKind::Keyboard, find_kind(|k| k == DeviceKind::Keyboard)),
        (
            "耳机",
            DeviceKind::Headphones,
            find_kind(|k| k.is_audio()),
        ),
        ("手柄", DeviceKind::Gamepad, find_kind(|k| k == DeviceKind::Gamepad || k == DeviceKind::Other)),
    ];

    let pad_x = 8.0_f32;
    let gap_x = 6.0_f32;
    let gap_y = 5.0_f32;
    let cell_w = (w - pad_x * 2.0 - gap_x) * 0.5;
    let cell_h = 28.5_f32;
    let start_y = y + 20.5;

    for (idx, (slot_name, kind_fallback, dev_opt)) in slots.iter().enumerate() {
        let col = idx % 2;
        let row = idx / 2;
        let cx = x + pad_x + col as f32 * (cell_w + gap_x);
        let cy = start_y + row as f32 * (cell_h + gap_y);

        let level_opt = dev_opt.and_then(|d| d.battery);
        let is_low = level_opt.is_some_and(|b| b <= 20);
        let is_warn = level_opt.is_some_and(|b| b > 20 && b <= 35);
        // 电量低时自动变色提醒：<=20% 鲜红告警、21..=35% 琥珀黄提醒、>35% 翡翠绿
        let status_col = match level_opt {
            Some(b) if b <= 20 => Color32::from_rgb(248, 113, 113),
            Some(b) if b <= 35 => Color32::from_rgb(251, 191, 36),
            Some(_) => Color32::from_rgb(52, 211, 153),
            None if dev_opt.is_some() => Color32::from_rgb(56, 189, 248),
            None => muted.gamma_multiply(0.45),
        };

        let fill_c = if is_low {
            Color32::from_rgba_unmultiplied(239, 68, 68, 38)
        } else if is_warn {
            Color32::from_rgba_unmultiplied(245, 158, 11, 26)
        } else {
            cell_bg
        };
        card.fill(cx, cy, cell_w, cell_h, 7.5, fill_c);
        card.stroke(
            cx,
            cy,
            cell_w,
            cell_h,
            7.5,
            if is_low { 1.1 } else { 0.7 },
            if is_low {
                Color32::from_rgba_unmultiplied(248, 113, 113, 165)
            } else {
                Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 22)
            },
        );

        let icon_k = dev_opt.map(|d| d.kind).unwrap_or(*kind_fallback);
        let ic_col = if dev_opt.is_some() { status_col } else { muted.gamma_multiply(0.6) };
        let _ = ic_col;
        crate::extras::device_icon(&card.scaled(cx + 11.5, cy + 11.5, 0.78), icon_k, cx + 11.5 - 7.5, cy + 11.5 - 7.5, 15.0);

        card.text(cx + 21.5, cy + 13.5, slot_name, 8.2, W::Bold, if dev_opt.is_some() { fg } else { muted }, H::Left);
        let pct_str = match level_opt {
            Some(b) => format!("{b}%"),
            None if dev_opt.is_some() => "在线".to_owned(),
            None => "--".to_owned(),
        };
        card.text(
            cx + cell_w - 5.5,
            cy + 13.5,
            &pct_str,
            8.2,
            W::Bold,
            if is_low || is_warn { status_col } else if dev_opt.is_some() { fg } else { muted },
            H::Right,
        );

        // 底部电量进度槽
        let bar_x = cx + 6.0;
        let bar_y = cy + cell_h - 6.0;
        let bar_w = cell_w - 12.0;
        card.fill(bar_x, bar_y, bar_w, 2.8, 1.4, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 26));
        if let Some(b) = level_opt {
            let ratio = (b as f32 / 100.0).clamp(0.06, 1.0);
            card.fill(bar_x, bar_y, bar_w * ratio, 2.8, 1.4, status_col);
        }
    }
    let _ = h;
}

/// 岛体左侧的「课程」模块：只在岛体展开时从岛体左缘滑出并淡入。
///
/// 收起态完全不画、也不登记窗口可见区域，屏幕上不会常驻任何东西。
/// 底板与边缘已由 `App::paint_card_body` 按主岛同一套皮肤着色器（含液态玻璃/悬浮云/奶油/毛玻璃）
/// 与相同圆角在 `content_from` 前绘制；此处仅绘制卡片内文字与按钮，使文字自动参与浅色皮肤换色。
/// 设备药丸与课程岛解耦：这边只登记课程卡自己的矩形，药丸由 `App::frame` 独立登记。
fn draw_course_module(
    c: &Card,
    cx: f32,
    island_w: f32,
    progress: f32,
    side: bool,
) -> Option<egui::Rect> {
    // 侧边停靠 / 岛体收起（且未处于编辑课程岛固定预览态）：这一帧没有课程卡。
    let pin_course = auralsle_ai_status::is_course_island_editing();
    if side || (progress < 0.04 && !pin_course) {
        auralsle_ai_status::record_course_card_rect(None);
        auralsle_ai_status::record_course_icon(None);
        return None;
    }
    let now = chrono::Local::now().timestamp();
    let alert_opt = auralsle_ai_status::course::alert_detail(now).or_else(|| {
        pin_course.then(auralsle_ai_status::course::preview_alert)
    });
    let Some(alert) = alert_opt else {
        auralsle_ai_status::record_course_card_rect(None);
        auralsle_ai_status::record_course_icon(None);
        return None;
    };

    let p = if pin_course { 1.0 } else { progress.clamp(0.0, 1.0) };
    let e = p * p * (3.0 - 2.0 * p);
    const CARD_W: f32 = 232.0;
    const CARD_H: f32 = 140.0;
    const CIRCLE_D: f32 = 32.0;
    let cfg = config::get();
    let ref_w = if pin_course && progress < 0.03 { auralsle_ai_status::PANEL_W } else { island_w };
    let sw = CIRCLE_D + (CARD_W - CIRCLE_D) * e;
    let sh = CIRCLE_D + (CARD_H - CIRCLE_D) * e;
    let right_anchor = cx - ref_w / 2.0 - OUT_GAP + (1.0 - e) * 14.0;
    let bx = right_anchor - sw;
    let by = -(1.0 - e).powf(1.35) * 26.0;
    let morph_rect = c.rect(bx, by, sw, sh);

    // 卡片展开度 >= 0.35 时平滑渐显内部课表排布；收缩成圆球阶段平滑淡出文字并聚焦中心课程圆标
    let content_fade = ((e - 0.35) / 0.65).clamp(0.0, 1.0);
    if content_fade > 0.01 {
        let mut clipped = c.clone();
        clipped.painter = c.ui.painter().with_clip_rect(c.ui.max_rect());
        let mut inner = clipped.faded(content_fade);
        inner.painter = c.ui.painter().with_clip_rect(morph_rect);
        let _ = draw_course_by_style(&inner, bx, by, CARD_W, CARD_H, &alert, &cfg);
    }
    let orb_fade = ((1.0 - e * 1.45).clamp(0.0, 1.0)) * (p / 0.22).clamp(0.0, 1.0);
    if orb_fade > 0.02 {
        let mut orb = c.clone();
        orb.painter = c.ui.painter().with_clip_rect(morph_rect);
        let orb = orb.faded(orb_fade);
        let looks = course_looks(&cfg);
        orb.circle(bx + sw * 0.5, by + sh * 0.5, (sh.min(sw) * 0.28).clamp(7.0, 14.0), Color32::from_rgba_unmultiplied(looks.accent.r(), looks.accent.g(), looks.accent.b(), 64));
        orb.centered_text(bx + sw * 0.5, by + sh * 0.5, "课", 10.5, W::Bold, looks.place, H::Center);
    }
    auralsle_ai_status::record_course_card_rect(Some(morph_rect));
    Some(morph_rect)
}

// ---------------------------------------------------------------
// AI 工作页
// ---------------------------------------------------------------

/// 岛上新增的「AI 工作」页：每个助手一行，带「正在做什么」、第几步与进度条。
/// 点击直接回到本机应用（见 `launch`），不经过 `Cmd` 队列：那样只会开网页。
pub fn draw_fly_island_sessions_list(c: &Card, y_top: f32, list_h: f32) {
    crate::agent::ui::draw_sessions_panel(c, y_top, list_h);
}

pub fn draw_fly_island_sessions_list_in(c: &Card, left_x: f32, y_top: f32, row_w: f32, list_h: f32) {
    crate::agent::ui::draw_sessions_panel_in(c, left_x, y_top, row_w, list_h);
}

pub fn draw_page(c: &Card, cmds: &mut Vec<Cmd>) {
    crate::agent::ui::draw_page(c, cmds);
}

// 任务结束提示卡片已按需求移除：任务完成只在岛上显示状态文字（`done_timeout_secs`），
// 不再在岛下方弹出「已完成 / 取消 / 回到 AI」的独立卡片。

// ---------------------------------------------------------------
// 文件选择（课表导入）
// ---------------------------------------------------------------

/// 正在等待文件对话框返回的路径；`None` = 没在选。
static PICKED_XLSX: Mutex<Option<String>> = Mutex::new(None);
/// 对话框是否还没结束（避免连点开出好几个窗口）。
static PICKING_XLSX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 打开系统文件对话框选 .xlsx，**在后台线程里跑**。
///
/// 原来的实现直接在 UI 线程 `Command::output()` 等对话框关掉，
/// 点「浏览」整个界面就冻住几秒（Windows 还会因为 `-STA` 的隐藏窗口卡顿）。
/// 现在只投递一个线程，UI 每帧用 `take_picked_xlsx` 收结果。
pub(crate) fn pick_xlsx_async() {
    use std::sync::atomic::Ordering;
    if PICKING_XLSX.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let picked = system_pick_xlsx();
        if let Ok(mut slot) = PICKED_XLSX.lock() {
            *slot = Some(picked);
        }
        PICKING_XLSX.store(false, Ordering::SeqCst);
    });
}

/// 还在等对话框时为 true（设置页据此保持重绘，别让界面像卡死）。
pub(crate) fn picking_xlsx() -> bool {
    PICKING_XLSX.load(std::sync::atomic::Ordering::Relaxed)
}

/// 取一次对话框结果：`Some(路径)` 表示选了文件，`Some("")` 表示取消了。
pub(crate) fn take_picked_xlsx() -> Option<String> {
    PICKED_XLSX.lock().ok().and_then(|mut slot| slot.take())
}

#[allow(dead_code)]
static PICKED_TARGET_EXE: Mutex<Option<String>> = Mutex::new(None);
#[allow(dead_code)]
static PICKING_TARGET_EXE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[allow(dead_code)]
pub(crate) fn pick_target_exe_async() {
    use std::sync::atomic::Ordering;
    if PICKING_TARGET_EXE.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let picked = system_pick_target_exe();
        if let Ok(mut slot) = PICKED_TARGET_EXE.lock() {
            *slot = Some(picked);
        }
        PICKING_TARGET_EXE.store(false, Ordering::SeqCst);
    });
}

#[allow(dead_code)]
pub(crate) fn picking_target_exe() -> bool {
    PICKING_TARGET_EXE.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn take_picked_target_exe() -> Option<String> {
    PICKED_TARGET_EXE.lock().ok().and_then(|mut slot| slot.take())
}

#[cfg(windows)]
mod win_file_dialog {
    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: isize,
        h_instance: isize,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: isize,
        lp_template_name: *const u16,
        pv_reserved: *mut core::ffi::c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    }

    pub fn open_file_dialog(filter_null_separated: &str, title: &str, def_ext: &str) -> Option<String> {
        let filter_w: Vec<u16> = filter_null_separated.encode_utf16().collect();
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let ext_w: Vec<u16> = def_ext.encode_utf16().chain(std::iter::once(0)).collect();
        let mut file_buf = vec![0u16; 1024];
        let owner = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize };
        // OFN_EXPLORER (0x00080000) | OFN_FILEMUSTEXIST (0x00001000) | OFN_PATHMUSTEXIST (0x00000800) | OFN_NOCHANGEDIR (0x00000008)
        let mut ofn = OpenFileNameW {
            l_struct_size: core::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: owner,
            h_instance: 0,
            lpstr_filter: filter_w.as_ptr(),
            lpstr_custom_filter: core::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: core::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: core::ptr::null(),
            lpstr_title: title_w.as_ptr(),
            flags: 0x0008_0000 | 0x0000_1000 | 0x0000_0800 | 0x0000_0008,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: ext_w.as_ptr(),
            l_cust_data: 0,
            lpfn_hook: 0,
            lp_template_name: core::ptr::null(),
            pv_reserved: core::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        let ok = unsafe { GetOpenFileNameW(&mut ofn) };
        if ok != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            Some(String::from_utf16_lossy(&file_buf[..end]).trim().to_owned())
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn system_pick_xlsx() -> String {
    // 优先调用原生 Win32 comdlg32::GetOpenFileNameW，瞬时弹出，不依赖 PowerShell 进程
    if let Some(p) = win_file_dialog::open_file_dialog(
        "Excel 课表 (*.xlsx)\0*.xlsx\0所有文件 (*.*)\0*.*\0\0",
        "选择教务系统导出的课表 (.xlsx)",
        "xlsx",
    ) {
        return p;
    }
    String::new()
}

#[cfg(not(windows))]
fn system_pick_xlsx() -> String {
    String::new()
}

#[allow(dead_code)]
#[cfg(windows)]
fn system_pick_target_exe() -> String {
    if let Some(p) = win_file_dialog::open_file_dialog(
        "应用程序与快捷方式 (*.exe;*.lnk;*.bat;*.cmd)\0*.exe;*.lnk;*.bat;*.cmd\0所有文件 (*.*)\0*.*\0\0",
        "选择点击「回到 AI」时要唤醒或打开的程序 / 快捷方式",
        "exe",
    ) {
        return p;
    }
    String::new()
}

#[cfg(not(windows))]
fn system_pick_target_exe() -> String {
    String::new()
}

// ---------------------------------------------------------------
// 设置页
// ---------------------------------------------------------------

/// 设置页次要文字颜色。上游设置页自己会按亮/暗主题切换，
/// 这里跟随 `visuals.dark_mode`，避免硬编码白字在浅色主题下看不见。
fn dim_text(ui: &egui::Ui) -> Color32 {
    if ui.ctx().style().visuals.dark_mode {
        Color32::from_gray(180)
    } else {
        Color32::from_gray(75)
    }
}

/// 设备药丸外观（8 款预设 + 位置）。
///
/// 药丸本质上是蓝牙 / 2.4G 外设的状态展示，因此设置项挂在
/// 「通知 → 蓝牙设备与 Voltide」分组里，而不是「AI 工作状态」页。
/// 外观与位置改动立即写回本 mod 的 JSON，桌面上的药丸下一帧就跟着变。
pub fn draw_pill_settings(ui: &mut egui::Ui) {
    let mut cfg = config::get();
    cfg.pill_style %= 4;
    let before = cfg.clone();
    settings_card(ui, |ui| {
        crate::extras::settings_control_row_right(ui, "设备胶囊视觉方案（4 套 UI 可选）", |ui| {
            crate::extras::settings_segmented(ui, &mut cfg.pill_style, &PILL_STYLE_NAMES, 78.0);
        });
        ui.add_space(6.0);
        let avail_w = crate::extras::layout_avail_w(ui).max(120.0);
        let gap = 10.0_f32;
        let per_row: usize = if avail_w >= 400.0 { 2 } else { 1 };
        let card_w = if per_row == 2 {
            ((avail_w - gap) * 0.5).floor().max(160.0)
        } else {
            avail_w
        };
        let card_h = 90.0_f32;
        let rows = (4usize + per_row - 1) / per_row;
        let stage_h = rows as f32 * card_h + (rows as f32 - 1.0) * gap;
        let (stage_r, _) = ui.allocate_exact_size(egui::vec2(avail_w, stage_h), egui::Sense::hover());
        let p_theme = PillTheme::from_skin([255, 255, 255], false);
        let demo_devs = [
            crate::bt::Device {
                id: "DEMO_EARBUDS".into(),
                name: "AirPods Pro".into(),
                kind: crate::bt::DeviceKind::Earbuds,
                battery: Some(92),
                ..Default::default()
            },
            crate::bt::Device {
                id: "VOLTIDE_MOUSE".into(),
                name: "Voltide 鼠标".into(),
                kind: crate::bt::DeviceKind::Mouse,
                battery: Some(76),
                ..Default::default()
            },
            crate::bt::Device {
                id: "DEMO_KB".into(),
                name: "无线键盘".into(),
                kind: crate::bt::DeviceKind::Keyboard,
                battery: Some(64),
                ..Default::default()
            },
            crate::bt::Device {
                id: "DEMO_PAD".into(),
                name: "无线手柄".into(),
                kind: crate::bt::DeviceKind::Gamepad,
                battery: Some(88),
                ..Default::default()
            },
        ];
        let style_descs = [
            "微透玻璃图标圈 · 底部纤细进度条",
            "顺滑电量外弧环 · 居中单行排版",
            "上下分栏对齐 · 连续磨砂胶囊轨",
            "同心 14px 微卡 · 嵌合状态小药丸",
        ];
        let dark = ui.ctx().style().visuals.dark_mode;
        let acc = crate::auralsle_ai_status::plugins::active_accent_color();
        let stage_card = Card::new(ui, stage_r.min, stage_r);
        for (st_id, st_name) in PILL_STYLE_NAMES {
            let idx = st_id as usize;
            let col = idx % per_row;
            let row = idx / per_row;
            let cx = col as f32 * (card_w + gap);
            let cy = row as f32 * (card_h + gap);
            let selected = cfg.pill_style == st_id;
            let hit = stage_card.hit(cx, cy, card_w, card_h, ("pill-style-prev", st_id));
            if hit.clicked() {
                cfg.pill_style = st_id;
            }
            let hovered = hit.hovered();
            let card_bg = if dark {
                if selected {
                    Color32::from_rgb(0x2B, 0x33, 0x42)
                } else if hovered {
                    Color32::from_rgb(0x2B, 0x2C, 0x31)
                } else {
                    Color32::from_rgb(0x23, 0x24, 0x28)
                }
            } else if selected {
                Color32::from_rgb(0xEA, 0xF1, 0xFD)
            } else if hovered {
                Color32::from_rgb(0xF5, 0xF6, 0xFA)
            } else {
                Color32::from_rgb(0xFA, 0xFB, 0xFE)
            };
            let card_stroke = if selected {
                acc
            } else if dark {
                if hovered { Color32::from_gray(96) } else { Color32::from_rgb(0x36, 0x37, 0x3F) }
            } else if hovered {
                Color32::from_rgb(180, 188, 204)
            } else {
                Color32::from_rgb(220, 224, 232)
            };
            let title_col = if dark { Color32::WHITE } else { Color32::from_rgb(24, 26, 32) };
            let sub_col = if dark { Color32::from_gray(165) } else { Color32::from_gray(95) };
            let hint_col = if dark { Color32::from_gray(160) } else { Color32::from_gray(105) };
            stage_card.fill(cx, cy, card_w, card_h, 8.0, card_bg);
            stage_card.stroke(cx, cy, card_w, card_h, 8.0, if selected { 1.5 } else { 1.0 }, card_stroke);

            // 头部样式名 + 统一胶囊徽标 + 描述
            stage_card.text(cx + 12.0, cy + 20.0, st_name, 12.0, W::Bold, title_col, H::Left);
            let tag_w = 44.0_f32;
            let tag_x = cx + card_w - tag_w - 10.0;
            let tag_bg = if selected {
                acc
            } else if dark {
                Color32::from_rgb(0x33, 0x35, 0x3C)
            } else {
                Color32::from_rgb(0xE8, 0xEB, 0xF2)
            };
            let tag_fg = if selected { Color32::WHITE } else { hint_col };
            stage_card.fill(tag_x, cy + 8.5, tag_w, 16.0, 8.0, tag_bg);
            let tag_txt = if selected { "当前".to_owned() } else { format!("方案{}", idx + 1) };
            stage_card.text(
                tag_x + tag_w * 0.5,
                cy + 19.5,
                &tag_txt,
                9.0,
                if selected { W::Bold } else { W::Regular },
                tag_fg,
                H::Center,
            );
            let desc = style_descs[idx];
            let fit_desc = stage_card.fit(desc, 10.0, W::Regular, (card_w - 24.0).max(80.0));
            stage_card.text(cx + 12.0, cy + 36.0, &fit_desc, 10.0, W::Regular, sub_col, H::Left);

            // 下半部真实桌面胶囊预览（Fluent 居中舞台槽）
            let pill_w = (card_w - 24.0).min(132.0).max(96.0);
            let px = cx + (card_w - pill_w) * 0.5;
            let py = cy + 48.0;
            let pr = pill_style_corner_radius(st_id, DEVICE_PILL_STD_H);
            stage_card.fill(px, py, pill_w, DEVICE_PILL_STD_H, pr, Color32::from_rgba_unmultiplied(20, 23, 30, 235));
            stage_card.vgrad(
                px + 1.0,
                py + 1.0,
                pill_w - 2.0,
                DEVICE_PILL_STD_H * 0.55,
                (pr - 1.0).max(4.0),
                Color32::from_white_alpha(14),
                Color32::TRANSPARENT,
            );
            let tpl = DevicePill {
                theme: p_theme,
                style: st_id,
                icon_tint: Color32::WHITE,
            };
            let place = PillPlacement {
                x: px,
                y: py,
                w: pill_w,
                h: DEVICE_PILL_STD_H,
                fade: 1.0,
                rect: stage_card.rect(px, py, pill_w, DEVICE_PILL_STD_H),
                overflow: 0,
            };
            tpl.draw(&stage_card, &place, &demo_devs[idx]);
        }
        crate::extras::twinkle_card_break(ui);
        crate::extras::settings_control_row_right(ui, "显示位置", |ui| {
            crate::extras::settings_segmented(ui, &mut cfg.pill_placement, &PILL_PLACEMENT_NAMES, 78.0);
        });
    });
    if cfg != before {
        config::update(|c| *c = cfg);
    }
}

/// 设置页中独立的一项。沿用上游 `settings_label / settings_card / setting_row`，
/// 配置写入本 mod 自己的 JSON，不碰 `settings.txt`。
pub fn draw_settings(ui: &mut egui::Ui) {
    crate::agent::ui::draw_settings(ui);
}

// ---------------------------------------------------------------
// 设置页：系统监控（参考 exelban/stats）
// ---------------------------------------------------------------

fn meter_bar(ui: &mut egui::Ui, ratio: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(40.0), 6.0),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    p.rect_filled(rect, 3.0, Color32::from_white_alpha(18));
    let mut fill = rect;
    fill.set_width(rect.width() * ratio.clamp(0.0, 1.0));
    if fill.width() > 1.0 {
        p.rect_filled(fill, 3.0, color);
    }
}

fn spark_line(ui: &mut egui::Ui, values: &[f32], max: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(40.0), 30.0),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    p.rect_filled(rect, 6.0, Color32::from_black_alpha(30));
    if values.len() < 2 {
        return;
    }
    let max = max.max(1.0);
    let step = rect.width() / (values.len() - 1) as f32;
    let pts: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = rect.bottom() - 3.0 - (v / max).clamp(0.0, 1.0) * (rect.height() - 6.0);
            egui::pos2(rect.left() + i as f32 * step, y)
        })
        .collect();
    p.add(egui::Shape::line(pts, egui::Stroke::new(1.4_f32, color)));
}

/// 设置页「系统监控」：LiteMonitor 风格的卡片网格。
///
/// 显示哪些卡片、采样多快都来自「功能」页的自定义项；这里只负责画。
/// [ai-status-mod] 第二十二轮：整页实时卡片和岛上「系统监控」页重复，已停用。
/// 保留实现供以后需要画廊视图时取用；当前设置页见下方 draw_sysmon_settings。
#[allow(dead_code)]
fn draw_sysmon_full_gallery(ui: &mut egui::Ui) {
    use crate::auralsle_ai_status::sysmon;
    let cfg = config::get();
    let interval = cfg.monitor_interval.clamp(250, 3000);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(interval as u64 / 2));

    ui.label(
        egui::RichText::new(
            "Diorser/LiteMonitor 移植：CPU / GPU / 内存 / 磁盘 / 网络 / 电池，采样间隔与显示项在「功能」页里调。",
        )
        .size(11.0)
        .color(dim_text(ui)),
    );
    if !cfg.monitor_plugin {
        ui.label(
            egui::RichText::new(crate::locale::tx("插件已停用：到「功能」页把「系统监控」重新打开"))
                .size(11.0)
                .color(dim_text(ui)),
        );
        return;
    }

    let s = sysmon::sample();
    let hist = sysmon::history();
    let cpu_hist: Vec<f32> = hist.iter().map(|h| h.cpu).collect();
    let ratio_of = |used: u64, total: u64| if total > 0 { used as f32 / total as f32 } else { 0.0 };
    let mem_hist: Vec<f32> = hist
        .iter()
        .map(|h| ratio_of(h.mem_used, h.mem_total) * 100.0)
        .collect();
    let disk_hist: Vec<f32> = hist
        .iter()
        .map(|h| ratio_of(h.disk_used, h.disk_total) * 100.0)
        .collect();
    let net_hist: Vec<f32> = hist
        .iter()
        .map(|h| ((h.net_rx + h.net_tx) / 1024.0 / 1024.0) as f32)
        .collect();
    let gpu_hist: Vec<f32> = hist.iter().filter_map(|h| h.gpu).collect();
    let net_max = net_hist.iter().copied().fold(1.0_f32, f32::max);
    let mem_ratio = ratio_of(s.mem_used, s.mem_total);
    let disk_ratio = ratio_of(s.disk_used, s.disk_total);
    let cores = s.cores.len().max(1);

    let blue = theme::BLUE;
    let green = theme::SOFT_GREEN;
    let amber = Color32::from_rgb(255, 190, 92);
    let purple = Color32::from_rgb(180, 128, 210);

    let mut panels: Vec<Panel> = Vec::new();
    if cfg.monitor_cpu {
        let freq = s.cpu_mhz.map(sysmon::mhz).unwrap_or_else(|| "--".to_owned());
        panels.push(Panel {
            title: "CPU".to_owned(),
            badge: format!("{cores} 核"),
            value: format!("{:.0}%", s.cpu),
            ratio: Some(s.cpu / 100.0),
            color: blue,
            sparks: if cfg.monitor_charts { cpu_hist } else { Vec::new() },
            max: 100.0,
            footer: format!("{freq} · 进程 {}", s.processes),
        });
    }
    if cfg.monitor_mem {
        panels.push(Panel {
            title: "内存".to_owned(),
            badge: format!("/ {}", sysmon::bytes(s.mem_total)),
            value: sysmon::bytes(s.mem_used),
            ratio: Some(mem_ratio),
            color: green,
            sparks: if cfg.monitor_charts { mem_hist } else { Vec::new() },
            max: 100.0,
            footer: format!("占用 {:.0}% · 开机 {}", mem_ratio * 100.0, sysmon::uptime_text(s.uptime)),
        });
    }
    if cfg.monitor_disk {
        panels.push(Panel {
            title: "磁盘".to_owned(),
            badge: format!("/ {}", sysmon::bytes(s.disk_total)),
            value: sysmon::bytes(s.disk_used),
            ratio: Some(disk_ratio),
            color: amber,
            sparks: if cfg.monitor_charts { disk_hist } else { Vec::new() },
            max: 100.0,
            footer: format!(
                "读 {} · 写 {}",
                sysmon::rate(s.disk_read),
                sysmon::rate(s.disk_write)
            ),
        });
    }
    if cfg.monitor_net {
        panels.push(Panel {
            title: "网络".to_owned(),
            badge: format!("↑ {}", sysmon::rate(s.net_tx)),
            value: format!("↓ {}", sysmon::rate(s.net_rx)),
            ratio: None,
            color: theme::CYAN,
            sparks: if cfg.monitor_charts { net_hist } else { Vec::new() },
            max: net_max,
            footer: format!(
                "本次开机 ↓ {} · ↑ {}",
                sysmon::bytes(s.rx_total),
                sysmon::bytes(s.tx_total)
            ),
        });
    }
    if cfg.monitor_gpu {
        let vram = s
            .vram
            .map(sysmon::bytes)
            .unwrap_or_else(|| "--".to_owned());
        panels.push(Panel {
            title: "GPU".to_owned(),
            badge: format!("显存 {vram}"),
            value: s
                .gpu
                .map(|g| format!("{g:.0}%"))
                .unwrap_or_else(|| "--".to_owned()),
            ratio: s.gpu.map(|g| g / 100.0),
            color: purple,
            sparks: if cfg.monitor_charts { gpu_hist } else { Vec::new() },
            max: 100.0,
            footer: if s.gpu.is_some() {
                "PDH GPU Engine 实时".to_owned()
            } else {
                "本机不支持 PDH GPU 计数器".to_owned()
            },
        });
    }
    if cfg.monitor_battery {
        let battery_color = if s.charging {
            theme::GREEN
        } else if s.battery.is_some_and(|p| p <= 20) {
            theme::RED
        } else {
            theme::GRAY
        };
        panels.push(Panel {
            title: "电池".to_owned(),
            badge: if s.charging { "充电中" } else { "" }.to_owned(),
            value: s
                .battery
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| "--".to_owned()),
            ratio: s.battery.map(|p| p as f32 / 100.0),
            color: battery_color,
            sparks: Vec::new(),
            max: 100.0,
            footer: format!("温度 {}", sysmon::opt(s.temp_c, " ℃", 0)),
        });
    }

    for pair in panels.chunks(2) {
        ui.add_space(8.0);
        ui.columns(2, |cols| {
            for (index, panel) in pair.iter().enumerate() {
                metric_card(
                    &mut cols[index],
                    &panel.title,
                    &panel.badge,
                    &panel.value,
                    panel.ratio,
                    panel.color,
                    &panel.sparks,
                    panel.max,
                    &panel.footer,
                );
            }
        });
    }

    // 每核占用：一行小方柱，核数多的时候按比例缩窄。
    if cfg.monitor_cores && !s.cores.is_empty() {
        ui.add_space(8.0);
        core_strip(ui, &s.cores, blue);
    }

    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(
            "温度取自 ACPI 热区；风扇 / 功耗 / 频率上限需要厂商 SMC 或 LibreHardwareMonitor，Windows 通用 API 拿不到。",
        )
        .size(10.5)
        .color(dim_text(ui)),
    );
}

/// 设置页「岛仔表情」：islo / Aora Bot 的 20 种表情，色板式网格 + 实时预览。
///
/// 每个格子既是按钮也是缩略图（用 `Card` 直接画在 egui 的分配区里），
/// 选中项用主题蓝描边，和 eIsland 设置页的 accent colour 色板是同一种交互。
pub fn draw_face_settings(ui: &mut egui::Ui) {
    use crate::auralsle_ai_status::islo_face::{self, Face};
    let mut cfg = config::get();
    let before = cfg.clone();

    settings_label(ui, "吉祥物表情");
    settings_card(ui, |ui| {
        crate::extras::setting_row(
            ui,
            "使用 islo 表情",
            "关闭则回到灵屿 AuraIsle 原版表情",
            &mut cfg.islo_face,
        );
        ui.label(
            egui::RichText::new(crate::locale::tx("自动 = 随待机 / 专注 / 开心 / 提醒等状态切换；点格子可固定一种表情，重启后保留。"))
                .size(10.5)
                .color(dim_text(ui)),
        );
        ui.add_space(4.0);

        let t = ui.input(|i| i.time) as f32;
        let cell = egui::vec2(78.0, 46.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(560.0);
            for (i, face) in Face::ALL.iter().enumerate() {
                let selected = cfg.islo_fixed == i as i64 + 1;
                let (rect, resp) = ui.allocate_exact_size(cell, egui::Sense::click());
                let p = ui.painter_at(rect);
                let bg = if selected {
                    Color32::from_rgb(38, 62, 84)
                } else if resp.hovered() {
                    Color32::from_rgb(51, 51, 51)
                } else {
                    Color32::from_rgb(43, 43, 43)
                };
                p.rect_filled(rect, 7.0, bg);
                if selected {
                    p.rect_stroke(rect, 7.0, egui::Stroke::new(1.2_f32, theme::BLUE), egui::StrokeKind::Inside);
                }
                let card = Card::new(ui, egui::pos2(rect.center().x, rect.min.y + 20.0), rect);
                islo_face::draw_mini(&card, 0.0, 0.0, 0.72, *face, t + i as f32 * 0.7);
                p.text(
                    egui::pos2(rect.center().x, rect.max.y - 9.0),
                    egui::Align2::CENTER_CENTER,
                    face.label(),
                    egui::FontId::proportional(9.0),
                    if selected { theme::WHITE } else { theme::GRAY },
                );
                if resp.clicked() {
                    cfg.islo_fixed = if selected { 0 } else { i as i64 + 1 };
                    cfg.islo_face = true;
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button(crate::locale::tx("自动（跟随状态）")).clicked() { cfg.islo_fixed = 0; }
            let label = if cfg.islo_fixed > 0 {
                format!("当前固定：{}", Face::from_index(cfg.islo_fixed as usize - 1).label())
            } else {
                "当前：自动".to_owned()
            };
            ui.label(egui::RichText::new(label).size(11.0).color(dim_text(ui)));
        });
        crate::extras::twinkle_card_break(ui);
        ui.label(
            egui::RichText::new(
                "表情词汇适配自 Aora Bot (github.com/sam70361/aora-bot)，Copyright (c) 2026 sam70361，\
                 适用 Aora Bot License 1.1；矢量绘制移植自 islo (github.com/scstc/islo)。",
            )
            .size(9.5)
            .color(dim_text(ui)),
        );
    });

    if cfg != before {
        config::update(|c| *c = cfg);
    }
}

/// 「系统监控」设置页：启用开关 + 显示项 + 采样周期 + 一行实时摘要。
///
/// 原来这里铺满六张实时卡片，与岛上「系统监控」页和「功能」页的系统监控卡片重复；
/// 「功能」页删除后，它的配置控件整体迁到本页，一页管完开关与显示项。
pub fn draw_sysmon_settings(ui: &mut egui::Ui) {
    // [已按需求 10 删除图五 `image_b9e037.jpg` 底部的「⚙ 底层硬件采样频率与多核监控附加项」折叠界面]
    auralsle_ai_status::plugins::draw_win_widgets_settings(ui);
}

/// 一张监控卡片的数据。
struct Panel {
    title: String,
    badge: String,
    value: String,
    ratio: Option<f32>,
    color: Color32,
    sparks: Vec<f32>,
    max: f32,
    footer: String,
}

/// 每个逻辑核心一根小竖条，最高的那根标数值。
fn core_strip(ui: &mut egui::Ui, cores: &[f32], color: Color32) {
    let width = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 8.0, Color32::from_white_alpha(10));
    let n = cores.len() as f32;
    let gap = 2.0;
    let bar_w = ((rect.width() - 16.0 - gap * (n - 1.0)) / n).max(2.0);
    for (i, value) in cores.iter().enumerate() {
        let h = (rect.height() - 12.0) * (value / 100.0).clamp(0.0, 1.0) + 2.0;
        let x = rect.left() + 8.0 + i as f32 * (bar_w + gap);
        let bar = egui::Rect::from_min_size(
            egui::pos2(x, rect.bottom() - 5.0 - h),
            egui::vec2(bar_w, h),
        );
        p.rect_filled(bar, 1.5, color.gamma_multiply(0.35 + 0.65 * value / 100.0));
    }
}

/// 一张监控卡片：标题 + 右上角小字 + 大数字 + 进度条 + 折线 + 底部说明。
fn metric_card(
    ui: &mut egui::Ui,
    title: &str,
    badge: &str,
    value: &str,
    ratio: Option<f32>,
    color: Color32,
    spark: &[f32],
    spark_max: f32,
    footer: &str,
) {
    let dark = ui.ctx().style().visuals.dark_mode;
    let fill = if dark {
        Color32::from_rgb(33, 33, 36)
    } else {
        Color32::from_rgb(238, 240, 244)
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(10.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).size(11.0).color(dim_text(ui)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(badge).size(10.0).color(dim_text(ui)));
                });
            });
            ui.label(egui::RichText::new(value).size(22.0).strong());
            if let Some(r) = ratio {
                meter_bar(ui, r, color);
            } else {
                ui.add_space(6.0);
            }
            ui.add_space(2.0);
            spark_line(ui, spark, spark_max, color);
            ui.label(egui::RichText::new(footer).size(9.5).color(dim_text(ui)));
        });
}


/// 预热 AI 工作状态常用缓存（消除首次切页卡顿）。
pub fn prewarm_icons(_ctx: &egui::Context) {
    let _ = state::snapshot();
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn gemini_and_antigravity_status_icons_are_distinct() {
        let g_bytes = icon_bytes("gemini").unwrap();
        let a_bytes = icon_bytes("antigravity").unwrap();
        assert_ne!(g_bytes, a_bytes, "Gemini 与 Gemini Antigravity 应使用完全不同的图标资源");

        let ctx = egui::Context::default();
        let out_g = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = icon_texture(ctx, "gemini", 32).unwrap();
        });
        let out_a = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = icon_texture(ctx, "antigravity", 32).unwrap();
        });
        let px_g = out_g.textures_delta.set.iter().find_map(|(_, d)| match &d.image {
            egui::ImageData::Color(img) => Some(img.pixels.clone()),
            _ => None,
        }).unwrap();
        let px_a = out_a.textures_delta.set.iter().find_map(|(_, d)| match &d.image {
            egui::ImageData::Color(img) => Some(img.pixels.clone()),
            _ => None,
        }).unwrap();
        assert_ne!(px_g, px_a, "Gemini 与 Antigravity 渲染出的状态栏纹理像素必须明显区分");
    }
}
