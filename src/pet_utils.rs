//! 灵屿快捷实用工具箱：
//! 1. 咖啡因防息屏（Win32 `SetThreadExecutionState`，支持 30 分 / 1 小时 / 直到 AI 完工 / 常亮）
//! 2. 一键场景模式（常规 / 演示投屏 / 专注 / 深夜）
//! 3. 会议麦克风一键静音 + 活跃麦克风/摄像头占用进程提示
//! 4. 极速计算器 & 进制（DEC/HEX/BIN）/ Unix 时间戳 / RGB-Hex 换算栏
//! 5. 一键屏幕取色器（实时放大镜吸管 + 最近 5 色板）
//! 6. 剪贴板截图 / 图片一键离线 OCR 识字、二维码/链接提取与快速压缩导出

use crate::extras::{settings_hint, settings_segmented};
use eframe::egui::{self, Color32};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaffeineMode {
    Off = 0,
    Min30 = 1,
    Min60 = 2,
    UntilAiDone = 3,
    Always = 4,
}

impl CaffeineMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Min30,
            2 => Self::Min60,
            3 => Self::UntilAiDone,
            4 => Self::Always,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePreset {
    Normal = 0,
    Present = 1,
    Focus = 2,
    Night = 3,
}

impl ScenePreset {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Present,
            2 => Self::Focus,
            3 => Self::Night,
            _ => Self::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "常规",
            Self::Present => "演示投屏",
            Self::Focus => "专注",
            Self::Night => "深夜",
        }
    }
}

struct UtilityRuntime {
    caffeine_mode: CaffeineMode,
    caffeine_until: Option<Instant>,
    caffeine_saw_ai_working: bool,
    last_exec_state_on: bool,
    toolbox_open: bool,
    calc_input: String,
    picker_active: bool,
    picker_hover_rgb: [u8; 3],
    picker_recent: Vec<[u8; 3]>,
    picker_wait_release: bool,
    ocr_busy: bool,
    ocr_status: String,
    ocr_result: String,
    last_alt_h_down: bool,
}

impl Default for UtilityRuntime {
    fn default() -> Self {
        Self {
            caffeine_mode: CaffeineMode::Off,
            caffeine_until: None,
            caffeine_saw_ai_working: false,
            last_exec_state_on: false,
            toolbox_open: false,
            calc_input: String::new(),
            picker_active: false,
            picker_hover_rgb: [10, 132, 255],
            picker_recent: vec![
                [10, 132, 255],
                [56, 189, 248],
                [16, 185, 129],
                [245, 158, 11],
                [244, 63, 94],
            ],
            picker_wait_release: false,
            ocr_busy: false,
            ocr_status: String::new(),
            ocr_result: String::new(),
            last_alt_h_down: false,
        }
    }
}

static UTIL_RT: OnceLock<Mutex<UtilityRuntime>> = OnceLock::new();

fn rt() -> &'static Mutex<UtilityRuntime> {
    UTIL_RT.get_or_init(|| Mutex::new(UtilityRuntime::default()))
}

#[cfg(windows)]
fn apply_windows_keep_awake(on: bool) {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    unsafe {
        if on {
            let _ = SetThreadExecutionState(
                ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
            );
        } else {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(not(windows))]
fn apply_windows_keep_awake(_on: bool) {}

/// 设置咖啡因防息屏模式。
pub fn set_caffeine_mode(mode: CaffeineMode) {
    if let Ok(mut g) = rt().lock() {
        g.caffeine_mode = mode;
        g.caffeine_saw_ai_working = false;
        g.caffeine_until = match mode {
            CaffeineMode::Min30 => Some(Instant::now() + Duration::from_secs(30 * 60)),
            CaffeineMode::Min60 => Some(Instant::now() + Duration::from_secs(60 * 60)),
            _ => None,
        };
        let on = mode != CaffeineMode::Off;
        if on != g.last_exec_state_on {
            g.last_exec_state_on = on;
            if !cfg!(test) {
                apply_windows_keep_awake(on);
            }
        }
    }
}

/// 每帧轻量刷新咖啡因倒计时、AI 完工自动释放与取色器轮询。
pub fn tick(ai_working: bool) -> Option<[u8; 3]> {
    let mut picked_now: Option<[u8; 3]> = None;
    if let Ok(mut g) = rt().lock() {
        match g.caffeine_mode {
            CaffeineMode::Min30 | CaffeineMode::Min60 => {
                if g.caffeine_until.is_some_and(|dl| Instant::now() >= dl) {
                    g.caffeine_mode = CaffeineMode::Off;
                    g.caffeine_until = None;
                }
            }
            CaffeineMode::UntilAiDone => {
                if ai_working {
                    g.caffeine_saw_ai_working = true;
                } else if g.caffeine_saw_ai_working {
                    g.caffeine_mode = CaffeineMode::Off;
                    g.caffeine_saw_ai_working = false;
                }
            }
            CaffeineMode::Off | CaffeineMode::Always => {}
        }
        let on = g.caffeine_mode != CaffeineMode::Off;
        if on != g.last_exec_state_on {
            g.last_exec_state_on = on;
            if !cfg!(test) {
                apply_windows_keep_awake(on);
            }
        }

        if g.picker_active && !cfg!(test) {
            if let Some(rgb) = sample_cursor_pixel_rgb() {
                g.picker_hover_rgb = rgb;
            }
            let (lbtn_down, esc_down) = poll_picker_keys();
            if esc_down {
                g.picker_active = false;
                g.picker_wait_release = false;
            } else if g.picker_wait_release {
                if !lbtn_down {
                    g.picker_wait_release = false;
                }
            } else if lbtn_down {
                let rgb = g.picker_hover_rgb;
                g.picker_active = false;
                g.picker_recent.retain(|c| *c != rgb);
                g.picker_recent.insert(0, rgb);
                g.picker_recent.truncate(5);
                let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                copy_text_bg(&hex);
                picked_now = Some(rgb);
            }
        }
    }
    picked_now
}

/// 当前咖啡因防息屏模式。
pub fn caffeine_mode() -> CaffeineMode {
    rt().lock().ok().map_or(CaffeineMode::Off, |g| g.caffeine_mode)
}

/// 获取咖啡因状态短标签（用于岛体状态徽标或提示）。
pub fn caffeine_badge() -> Option<String> {
    let g = rt().lock().ok()?;
    match g.caffeine_mode {
        CaffeineMode::Off => None,
        CaffeineMode::Always => Some("防息屏".to_owned()),
        CaffeineMode::UntilAiDone => Some("防息屏·AI".to_owned()),
        CaffeineMode::Min30 | CaffeineMode::Min60 => {
            let rem_s = g
                .caffeine_until
                .map(|dl| dl.saturating_duration_since(Instant::now()).as_secs())
                .unwrap_or(0);
            let mins = (rem_s + 59) / 60;
            Some(format!("防息屏 {}m", mins.max(1)))
        }
    }
}

/// 当前生效的场景模式。
pub fn active_scene_preset() -> ScenePreset {
    ScenePreset::from_u8(crate::auralsle_ai_status::config::get().scene_preset)
}

/// 切换一键场景模式，并同步联动咖啡因防息屏等策略。
pub fn set_scene_preset(preset: ScenePreset) {
    crate::auralsle_ai_status::config::update(|c| {
        c.scene_preset = preset as u8;
    });
    match preset {
        ScenePreset::Focus => set_caffeine_mode(CaffeineMode::UntilAiDone),
        ScenePreset::Normal => {
            if let Ok(g) = rt().lock() {
                if g.caffeine_mode == CaffeineMode::UntilAiDone {
                    drop(g);
                    set_caffeine_mode(CaffeineMode::Off);
                }
            }
        }
        ScenePreset::Present | ScenePreset::Night => {}
    }
}

/// 是否处于演示/投屏隐私保护模式（屏蔽敏感消息正文与高频动画）。
pub fn is_presentation_mode() -> bool {
    active_scene_preset() == ScenePreset::Present
}

/// 是否处于静默低扰动场景（演示或深夜）。
pub fn is_quiet_scene() -> bool {
    matches!(active_scene_preset(), ScenePreset::Present | ScenePreset::Night)
}

/// 打开或切换灵屿快捷工具箱悬浮窗。
pub fn toggle_quick_toolbox() {
    if let Ok(mut g) = rt().lock() {
        g.toolbox_open = !g.toolbox_open;
    }
}

pub fn open_quick_toolbox() {
    if let Ok(mut g) = rt().lock() {
        g.toolbox_open = true;
    }
}

pub fn start_color_picker() {
    if let Ok(mut g) = rt().lock() {
        g.picker_active = true;
        g.picker_wait_release = true;
    }
}

pub fn is_color_picker_active() -> bool {
    rt().lock().ok().is_some_and(|g| g.picker_active)
}

#[cfg(windows)]
fn copy_text_bg(text: &str) {
    let _ = clipboard_win::set_clipboard_string(text);
}

#[cfg(not(windows))]
fn copy_text_bg(_text: &str) {}

#[cfg(windows)]
fn sample_cursor_pixel_rgb() -> Option<[u8; 3]> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return None;
        }
        let hdc = GetDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let cr = GetPixel(hdc, pt.x, pt.y);
        let _ = ReleaseDC(None, hdc);
        let v = cr.0;
        if v == 0xFFFF_FFFF {
            return None;
        }
        Some([(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8])
    }
}

#[cfg(not(windows))]
fn sample_cursor_pixel_rgb() -> Option<[u8; 3]> {
    None
}

#[cfg(windows)]
fn poll_picker_keys() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
    unsafe {
        let lbtn = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
        let esc = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
        (lbtn, esc)
    }
}

#[cfg(not(windows))]
fn poll_picker_keys() -> (bool, bool) {
    (false, false)
}

#[cfg(windows)]
fn is_alt_h_pressed() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    unsafe {
        let alt = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        let h = (GetAsyncKeyState(0x48) as u16 & 0x8000) != 0;
        let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
        alt && h && !ctrl && !shift
    }
}

#[cfg(not(windows))]
fn is_alt_h_pressed() -> bool {
    false
}

/// 全局边缘检测 `Alt + H` 快捷键，用于随时呼出/收起「岛仔小屋」独立浮窗。
pub fn poll_alt_h_edge() -> bool {
    if cfg!(test) {
        return false;
    }
    let down = is_alt_h_pressed();
    if let Ok(mut g) = rt().lock() {
        let edge = down && !g.last_alt_h_down;
        g.last_alt_h_down = down;
        return edge;
    }
    false
}

/// 后台执行剪贴板截图离线 OCR 识字、二维码/链接提取或高压缩导出。
/// `mode`: 0 = OCR 识字, 1 = 二维码/链接提取, 2 = 压缩导出 JPG
pub fn run_clipboard_image_action(mode: u8) {
    if cfg!(test) {
        return;
    }
    if let Ok(mut g) = rt().lock() {
        if g.ocr_busy {
            return;
        }
        g.ocr_busy = true;
        g.ocr_status = match mode {
            0 => "正在调用系统离线 OCR 识别剪贴板图片…".to_owned(),
            1 => "正在解析剪贴板图片中的链接 / 二维码信息…".to_owned(),
            _ => "正在压缩导出剪贴板图片…".to_owned(),
        };
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-clip-ocr".into())
        .spawn(move || {
            let (status, result) = execute_clipboard_image_task(mode);
            if let Ok(mut g) = rt().lock() {
                g.ocr_busy = false;
                g.ocr_status = status;
                g.ocr_result = result;
            }
        });
}

#[cfg(windows)]
fn execute_clipboard_image_task(mode: u8) -> (String, String) {
    use std::os::windows::process::CommandExt;
    let tmp_png = std::env::temp_dir().join(format!("auralsle_clip_{}.png", std::process::id()));
    let tmp_str = tmp_png.to_string_lossy().replace('\'', "''");

    // 1. 先从系统剪贴板导出图片到临时 PNG
    let grab_ps = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $img = [System.Windows.Forms.Clipboard]::GetImage(); \
         if ($null -eq $img) {{ exit 2 }}; \
         $img.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
         $img.Dispose();",
        tmp_str
    );
    let mut c1 = std::process::Command::new("powershell.exe");
    c1.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &grab_ps])
        .creation_flags(0x08000000);
    let Ok(out1) = c1.output() else {
        return ("无法启动系统剪贴板读取".to_owned(), String::new());
    };
    if !out1.status.success() || !tmp_png.is_file() {
        return ("剪贴板中暂无截图或图片，请先截一张图再试".to_owned(), String::new());
    }

    if mode == 2 {
        // 使用内置 image crate 无损读取并压缩为高画质 JPEG 导出到「岛仔导出」
        let res = (|| -> Result<String, String> {
            let img = image::open(&tmp_png).map_err(|e| format!("读取图片失败：{e}"))?;
            let out_dir = crate::model::config_dir().join("岛仔导出");
            let _ = std::fs::create_dir_all(&out_dir);
            let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
            let dst = out_dir.join(format!("clip_{ts}.jpg"));
            let rgb = img.to_rgb8();
            let mut f = std::fs::File::create(&dst).map_err(|e| format!("创建文件失败：{e}"))?;
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 82);
            enc.encode_image(&rgb).map_err(|e| format!("压缩编码失败：{e}"))?;
            let dst_s = dst.to_string_lossy().into_owned();
            copy_text_bg(&dst_s);
            Ok(dst_s)
        })();
        let _ = std::fs::remove_file(&tmp_png);
        return match res {
            Ok(path) => ("已压缩导出 JPG 并复制路径".to_owned(), path),
            Err(e) => (e, String::new()),
        };
    }

    // 2. 调用 Windows 内置离线 WinRT OCR (Windows.Media.Ocr.OcrEngine)
    let ocr_ps = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Runtime.WindowsRuntime; \
         $asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]; \
         Function Await($WinRtTask, $ResultType) {{ \
             $asTask = $asTaskGeneric.MakeGenericMethod($ResultType); \
             $netTask = $asTask.Invoke($null, @($WinRtTask)); \
             $netTask.Wait(-1) | Out-Null; \
             $netTask.Result \
         }}; \
         [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime] | Out-Null; \
         [Windows.Graphics.Imaging.BitmapDecoder,Windows.Graphics.Imaging,ContentType=WindowsRuntime] | Out-Null; \
         [Windows.Media.Ocr.OcrEngine,Windows.Media.Ocr,ContentType=WindowsRuntime] | Out-Null; \
         $file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync('{}')) ([Windows.Storage.StorageFile]); \
         $stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream]); \
         $decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder]); \
         $bmp = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap]); \
         $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages(); \
         if ($null -eq $engine) {{ exit 3 }}; \
         $res = Await ($engine.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult]); \
         Write-Output $res.Text;",
        tmp_str
    );
    let mut c2 = std::process::Command::new("powershell.exe");
    c2.args(["-NoProfile", "-NonInteractive", "-Command", &ocr_ps])
        .creation_flags(0x08000000);
    let tmp_bytes = std::fs::read(&tmp_png).ok();
    let out2 = c2.output();
    let _ = std::fs::remove_file(&tmp_png);
    let Ok(out2) = out2 else {
        return ("系统 OCR 调用失败".to_owned(), String::new());
    };
    let text = String::from_utf8_lossy(&out2.stdout).trim().to_owned();
    if text.is_empty() {
        return ("未识别到文字或链接内容".to_owned(), String::new());
    }
    // 识别成功准备写回文本剪贴板前，保留原截图至本地图片缓存避免丢失
    if let Some(bytes) = tmp_bytes.as_deref() {
        let _ = crate::clipboard::import_image_bytes(bytes);
    }
    if mode == 1 {
        // 优先提取 URL / 二维码常见链接片段，无链接时回退完整识别文本
        let url_found = text
            .split_whitespace()
            .find(|tok| tok.starts_with("http://") || tok.starts_with("https://") || tok.contains("www."))
            .map(|s| s.to_owned());
        if let Some(u) = url_found {
            copy_text_bg(&u);
            return ("已提取链接并复制到剪贴板".to_owned(), u);
        }
    }
    copy_text_bg(&text);
    ("OCR 识别完成，已自动复制到剪贴板".to_owned(), text)
}

#[cfg(not(windows))]
fn execute_clipboard_image_task(_mode: u8) -> (String, String) {
    ("当前平台暂不支持系统离线 OCR".to_owned(), String::new())
}

/// 极速计算与换算结果。
#[derive(Clone, Debug)]
pub struct QuickCalcResult {
    pub summary: String,
    pub copy_value: String,
    pub swatch: Option<Color32>,
}

/// 计算数学表达式、进制转换（0x/0b/0o/十进制）、Unix 时间戳互转、RGB/Hex 互转。
pub fn eval_quick_expr(raw: &str) -> Option<QuickCalcResult> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();

    // 1. 当前时间戳查询
    if matches!(low.as_str(), "now" | "ts" | "time" | "timestamp") {
        let now = chrono::Local::now();
        let secs = now.timestamp();
        return Some(QuickCalcResult {
            summary: format!("{}  |  Unix: {}", now.format("%Y-%m-%d %H:%M:%S"), secs),
            copy_value: secs.to_string(),
            swatch: None,
        });
    }

    // 2. Hex 颜色 -> RGB
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let rgb_str = format!("rgb({r}, {g}, {b})");
            return Some(QuickCalcResult {
                summary: format!("{rgb_str}  |  #{}", hex.to_ascii_uppercase()),
                copy_value: rgb_str,
                swatch: Some(Color32::from_rgb(r, g, b)),
            });
        }
    }

    // 3. rgb(r, g, b) -> Hex
    if low.starts_with("rgb(") && low.ends_with(')') {
        let inner = &low[4..low.len() - 1];
        let parts: Vec<u8> = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<u8>().ok())
            .collect();
        if parts.len() == 3 {
            let hex = format!("#{:02X}{:02X}{:02X}", parts[0], parts[1], parts[2]);
            return Some(QuickCalcResult {
                summary: format!("{hex}  |  rgb({}, {}, {})", parts[0], parts[1], parts[2]),
                copy_value: hex,
                swatch: Some(Color32::from_rgb(parts[0], parts[1], parts[2])),
            });
        }
    }

    // 4. 进制前缀 0x / 0b / 0o
    if let Some(h) = low.strip_prefix("0x") {
        if let Ok(v) = u64::from_str_radix(&h.replace('_', ""), 16) {
            return Some(QuickCalcResult {
                summary: format!("DEC: {v}  |  BIN: 0b{v:b}"),
                copy_value: v.to_string(),
                swatch: None,
            });
        }
    }
    if let Some(b) = low.strip_prefix("0b") {
        if let Ok(v) = u64::from_str_radix(&b.replace('_', ""), 2) {
            return Some(QuickCalcResult {
                summary: format!("DEC: {v}  |  HEX: 0x{v:X}"),
                copy_value: v.to_string(),
                swatch: None,
            });
        }
    }
    if let Some(o) = low.strip_prefix("0o") {
        if let Ok(v) = u64::from_str_radix(&o.replace('_', ""), 8) {
            return Some(QuickCalcResult {
                summary: format!("DEC: {v}  |  HEX: 0x{v:X}"),
                copy_value: v.to_string(),
                swatch: None,
            });
        }
    }

    // 5. 10 位或 13 位 Unix 时间戳 -> 本地时间
    if s.chars().all(|c| c.is_ascii_digit()) && (s.len() == 10 || s.len() == 13) {
        if let Ok(raw_ts) = s.parse::<i64>() {
            let secs = if s.len() == 13 { raw_ts / 1000 } else { raw_ts };
            if let Some(dt) = chrono::DateTime::from_timestamp(secs, 0) {
                let local = dt.with_timezone(&chrono::Local);
                let formatted = local.format("%Y-%m-%d %H:%M:%S").to_string();
                return Some(QuickCalcResult {
                    summary: format!("本地时间: {formatted}"),
                    copy_value: formatted,
                    swatch: None,
                });
            }
        }
    }

    // 6. 纯整数 -> 同步展示 HEX / BIN
    if s.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(v) = s.parse::<u64>() {
            let hex = format!("0x{v:X}");
            return Some(QuickCalcResult {
                summary: format!("HEX: {hex}  |  BIN: 0b{v:b}"),
                copy_value: hex,
                swatch: None,
            });
        }
    }

    // 7. 数学四则/括号/幂运算表达式
    let val = eval_math_expr(s)?;
    if !val.is_finite() {
        return None;
    }
    let clean = if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        format!("{:.6}", val)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    Some(QuickCalcResult {
        summary: format!("= {clean}"),
        copy_value: clean,
        swatch: None,
    })
}

fn eval_math_expr(input: &str) -> Option<f64> {
    let bytes: Vec<char> = input.chars().filter(|c| !c.is_whitespace()).collect();
    if bytes.is_empty() {
        return None;
    }
    let mut pos = 0usize;
    let v = parse_add_sub(&bytes, &mut pos)?;
    if pos == bytes.len() { Some(v) } else { None }
}

fn parse_add_sub(s: &[char], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_mul_div(s, pos)?;
    while *pos < s.len() {
        match s[*pos] {
            '+' => {
                *pos += 1;
                lhs += parse_mul_div(s, pos)?;
            }
            '-' => {
                *pos += 1;
                lhs -= parse_mul_div(s, pos)?;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_mul_div(s: &[char], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_pow(s, pos)?;
    while *pos < s.len() {
        match s[*pos] {
            '*' => {
                *pos += 1;
                lhs *= parse_pow(s, pos)?;
            }
            '/' => {
                *pos += 1;
                let rhs = parse_pow(s, pos)?;
                if rhs == 0.0 {
                    return None;
                }
                lhs /= rhs;
            }
            '%' => {
                *pos += 1;
                let rhs = parse_pow(s, pos)?;
                if rhs == 0.0 {
                    return None;
                }
                lhs %= rhs;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_pow(s: &[char], pos: &mut usize) -> Option<f64> {
    let base = parse_unary(s, pos)?;
    if *pos < s.len() && s[*pos] == '^' {
        *pos += 1;
        let exp = parse_pow(s, pos)?;
        Some(base.powf(exp))
    } else {
        Some(base)
    }
}

fn parse_unary(s: &[char], pos: &mut usize) -> Option<f64> {
    if *pos < s.len() {
        if s[*pos] == '-' {
            *pos += 1;
            return Some(-parse_unary(s, pos)?);
        }
        if s[*pos] == '+' {
            *pos += 1;
            return parse_unary(s, pos);
        }
    }
    parse_primary(s, pos)
}

fn parse_primary(s: &[char], pos: &mut usize) -> Option<f64> {
    if *pos >= s.len() {
        return None;
    }
    if s[*pos] == '(' {
        *pos += 1;
        let v = parse_add_sub(s, pos)?;
        if *pos < s.len() && s[*pos] == ')' {
            *pos += 1;
            return Some(v);
        }
        return None;
    }
    let start = *pos;
    let mut seen_dot = false;
    while *pos < s.len() {
        let ch = s[*pos];
        if ch.is_ascii_digit() {
            *pos += 1;
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            *pos += 1;
        } else {
            break;
        }
    }
    if *pos == start {
        return None;
    }
    let num: String = s[start..*pos].iter().collect();
    num.parse::<f64>().ok()
}

/// 统一设计语言的「灵屿快捷实用工具箱」内容面板（同时用于设置页卡片与悬浮快捷窗）。
pub fn draw_utility_panel(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let card_idle = if dark {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::from_rgb(0xe9, 0xec, 0xf2)
    };
    let accent = Color32::from_rgb(10, 132, 255);
    let text_idle = if dark {
        Color32::from_gray(215)
    } else {
        Color32::from_rgb(51, 51, 51)
    };
    let sub_text = ui.visuals().weak_text_color();
    let avail_w = ui.available_width().max(240.0);

    // 1. 一键场景模式（常规 / 演示投屏 / 专注 / 深夜）
    settings_hint(
        ui,
        crate::tr!(
            "一键场景模式（演示自动隐藏敏感通知与收敛动画，专注自动联动防息屏）",
            "Quick scene preset"
        ),
    );
    let mut preset_u8 = active_scene_preset() as u8;
    let seg_w = ((avail_w - 10.0) / 4.0).clamp(58.0, 112.0);
    if settings_segmented(
        ui,
        &mut preset_u8,
        &[
            (0u8, "常规"),
            (1u8, "演示投屏"),
            (2u8, "专注"),
            (3u8, "深夜"),
        ],
        seg_w,
    ) {
        set_scene_preset(ScenePreset::from_u8(preset_u8));
    }
    ui.add_space(8.0);

    // 2. 咖啡因防息屏
    settings_hint(
        ui,
        crate::tr!(
            "咖啡因防息屏（编译 / 下载 / 跑 AI 长任务时防止自动息屏休眠）",
            "Keep Awake (Caffeine)"
        ),
    );
    let mut caf_u8 = rt().lock().ok().map_or(0u8, |g| g.caffeine_mode as u8);
    let caf_w = ((avail_w - 12.0) / 5.0).clamp(48.0, 96.0);
    if settings_segmented(
        ui,
        &mut caf_u8,
        &[
            (0u8, "关闭"),
            (1u8, "30分钟"),
            (2u8, "1小时"),
            (3u8, "等AI完工"),
            (4u8, "常亮"),
        ],
        caf_w,
    ) {
        set_caffeine_mode(CaffeineMode::from_u8(caf_u8));
    }
    ui.add_space(8.0);

    // 3. 会议麦克风一键静音 + 占用进程提示
    let priv_snap = crate::audio_privacy::snapshot();
    let mic_app = crate::audio_privacy::active_mic_app();
    let cam_app = crate::audio_privacy::active_cam_app();
    ui.horizontal_wrapped(|ui| {
        let mute_lbl = if priv_snap.mic_muted {
            crate::locale::tx("麦克风已静音（点击恢复）")
        } else {
            crate::locale::tx("一键静音麦克风")
        };
        let mute_btn = egui::Button::new(
            egui::RichText::new(mute_lbl).size(11.5).color(Color32::WHITE),
        )
        .fill(if priv_snap.mic_muted {
            Color32::from_rgb(239, 68, 68)
        } else {
            accent
        })
        .corner_radius(egui::CornerRadius::same(6));
        if ui.add(mute_btn).clicked() {
            crate::audio_privacy::toggle_mic_mute();
        }
        let status_txt = match (mic_app, cam_app) {
            (Some(m), Some(c)) => format!("{} {} · {} {}", crate::locale::tx("麦克风:"), m, crate::locale::tx("摄像头:"), c),
            (Some(m), None) => format!("{} {}", crate::locale::tx("麦克风占用:"), m),
            (None, Some(c)) => format!("{} {}", crate::locale::tx("摄像头占用:"), c),
            (None, None) => crate::locale::tx("当前无应用占用麦克风/摄像头"),
        };
        ui.label(egui::RichText::new(status_txt).size(11.0).color(sub_text));
    });
    ui.add_space(8.0);

    // 4. 极速计算 & 进制 / 时间戳 / 颜色换算
    settings_hint(
        ui,
        crate::tr!(
            "极速计算 & 进制 / 时间戳 / 颜色换算（支持 72.5*1.35、0xFF、now、#0A84FF）",
            "Quick calculator & converter"
        ),
    );
    let mut calc_buf = rt().lock().ok().map(|g| g.calc_input.clone()).unwrap_or_default();
    let mut enter_copy = false;
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut calc_buf)
                .desired_width((avail_w - 72.0).max(140.0))
                .hint_text(crate::locale::tx("输入算式 / 0xFF / 时间戳 / #0A84FF…")),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            enter_copy = true;
        }
        if let Some(res) = eval_quick_expr(&calc_buf) {
            if enter_copy {
                ctx.copy_text(res.copy_value.clone());
            }
            if ui
                .add(
                    egui::Button::new(egui::RichText::new(crate::locale::tx("复制")).size(11.0).color(Color32::WHITE))
                        .fill(accent)
                        .corner_radius(egui::CornerRadius::same(6)),
                )
                .clicked()
            {
                ctx.copy_text(res.copy_value);
            }
        }
    });
    if let Ok(mut g) = rt().lock() {
        g.calc_input = calc_buf.clone();
    }
    if let Some(res) = eval_quick_expr(&calc_buf) {
        ui.horizontal(|ui| {
            if let Some(sw) = res.swatch {
                let (sr, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(sr, 3.0, sw);
            }
            ui.label(
                egui::RichText::new(res.summary)
                    .size(11.5)
                    .strong()
                    .color(if dark { Color32::from_rgb(125, 211, 252) } else { accent }),
            );
        });
    }
    ui.add_space(8.0);

    // 5. 一键屏幕取色器 + 最近 5 色板
    let (picker_on, hover_rgb, recent_swatches) = rt()
        .lock()
        .ok()
        .map(|g| (g.picker_active, g.picker_hover_rgb, g.picker_recent.clone()))
        .unwrap_or((false, [10, 132, 255], Vec::new()));
    ui.horizontal_wrapped(|ui| {
        let pick_btn = egui::Button::new(
            egui::RichText::new(if picker_on {
                crate::locale::tx("取色中…左键吸取 / Esc 取消")
            } else {
                crate::locale::tx("屏幕取色器")
            })
            .size(11.0)
            .color(if picker_on { Color32::WHITE } else { text_idle }),
        )
        .fill(if picker_on { accent } else { card_idle })
        .corner_radius(egui::CornerRadius::same(6));
        if ui.add(pick_btn).clicked() {
            start_color_picker();
        }
        if picker_on {
            let (pr, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(pr, 4.0, Color32::from_rgb(hover_rgb[0], hover_rgb[1], hover_rgb[2]));
            ui.label(
                egui::RichText::new(format!("#{:02X}{:02X}{:02X}", hover_rgb[0], hover_rgb[1], hover_rgb[2]))
                    .size(11.0)
                    .color(text_idle),
            );
            ctx.request_repaint_after(Duration::from_millis(24));
        }
        for rgb in recent_swatches {
            let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            let (sr, sresp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter()
                .rect_filled(sr, 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            if sresp.clicked() {
                ctx.copy_text(hex.clone());
            }
            sresp.on_hover_text(format!("{} {}", crate::locale::tx("点击复制"), hex));
        }
    });
    ui.add_space(8.0);

    // 6. 剪贴板截图一键 OCR 识字 / 链接提取 / 压缩导出
    let (ocr_busy, ocr_status, ocr_result) = rt()
        .lock()
        .ok()
        .map(|g| (g.ocr_busy, g.ocr_status.clone(), g.ocr_result.clone()))
        .unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        for (mode, lbl) in [
            (0u8, "截图 OCR 识字"),
            (1u8, "提取二维码/链接"),
            (2u8, "压缩导出 JPG"),
        ] {
            let b = egui::Button::new(
                egui::RichText::new(crate::locale::tx(lbl)).size(11.0).color(text_idle),
            )
            .fill(card_idle)
            .corner_radius(egui::CornerRadius::same(6));
            if ui.add_enabled(!ocr_busy, b).clicked() {
                run_clipboard_image_action(mode);
            }
        }
    });
    if !ocr_status.is_empty() {
        ui.add_space(3.0);
        ui.label(egui::RichText::new(crate::locale::tx(&ocr_status)).size(10.5).color(sub_text));
    }
    if !ocr_result.is_empty() {
        let preview: String = ocr_result.chars().take(120).collect();
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(preview).size(11.0).color(text_idle));
            if ui.small_button(crate::locale::tx("复制")).clicked() {
                ctx.copy_text(ocr_result);
            }
        });
    }
}

/// 独立悬浮「灵屿快捷工具箱」窗口（可从岛仔/AI仔右键菜单随时呼出）。
pub fn draw_quick_toolbox_window(ctx: &egui::Context) {
    if cfg!(test) {
        return;
    }
    let is_open = rt().lock().ok().is_some_and(|g| g.toolbox_open);
    if !is_open {
        return;
    }
    let mut keep = true;
    egui::Window::new(crate::locale::tx("灵屿快捷工具箱"))
        .open(&mut keep)
        .collapsible(false)
        .resizable(false)
        .default_width(390.0)
        .show(ctx, |ui| {
            draw_utility_panel(ui);
        });
    if !keep {
        if let Ok(mut g) = rt().lock() {
            g.toolbox_open = false;
        }
    }
}
