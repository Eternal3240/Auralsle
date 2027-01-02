//! #10 实时硬件热力边框与 OpenRGB 协议联动
//! 根据 CPU 温度/功耗、AI 思考态或音乐主色计算柔和光色，支持：
//! - 模式 0：关闭
//! - 模式 1：仅胶囊外环呼吸光带
//! - 模式 2：整屏四边超薄透明穿透灯带（全屏/离电自动休眠）
//! - 可选 OpenRGB 本机 SDK (`127.0.0.1:6742`) 后台低频联动

use eframe::egui;
use std::io::Write;
use std::net::TcpStream;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const OPENRGB_HDR_LEN: usize = 16;
pub const OPENRGB_PKT_REQUEST_CONTROLLER_COUNT: u32 = 0;
pub const OPENRGB_PKT_SET_CLIENT_NAME: u32 = 50;
pub const OPENRGB_PKT_UPDATE_LEDS: u32 = 1050;

pub fn compute_openrgb_backoff_secs(fail_count: u32) -> u64 {
    match fail_count {
        0 => 0,
        1 => 2,
        2 => 5,
        3 => 15,
        _ => 30,
    }
}

/// 纯计算热力/AI/音乐光色与呼吸亮度 `(rgb, alpha)`。
pub fn compute_ambient_rgb(
    source: u8,
    cpu_temp: Option<f32>,
    watts: Option<f32>,
    ai_busy: bool,
    ai_alert: bool,
    music_rgb: Option<[u8; 3]>,
    t: f64,
) -> ([u8; 3], f32) {
    let breath = ((t * 2.1).sin() * 0.5 + 0.5) as f32;
    if source == 1 {
        // AI 思考与审批态
        if ai_alert {
            return ([245, 158, 11], 0.55 + breath * 0.35);
        }
        if ai_busy {
            return ([99, 102, 241], 0.38 + breath * 0.32);
        }
        return ([56, 189, 248], 0.16 + breath * 0.12);
    }
    if source == 2 {
        // 音乐主色同步
        if let Some(rgb) = music_rgb {
            return (rgb, 0.36 + breath * 0.28);
        }
    }
    // 硬件热力（默认）：根据 CPU 温度或功耗在冷青 → 翡翠 → 琥珀 → 珊瑚红间插值
    let heat = cpu_temp
        .map(|c| ((c - 38.0) / 52.0).clamp(0.0, 1.0))
        .or_else(|| watts.map(|w| ((w - 10.0) / 70.0).clamp(0.0, 1.0)))
        .unwrap_or(0.2);
    let rgb = if heat < 0.35 {
        lerp_rgb([56, 189, 248], [52, 211, 153], heat / 0.35)
    } else if heat < 0.72 {
        lerp_rgb([52, 211, 153], [245, 166, 35], (heat - 0.35) / 0.37)
    } else {
        lerp_rgb([245, 166, 35], [244, 63, 94], (heat - 0.72) / 0.28)
    };
    (rgb, 0.22 + heat * 0.42 + breath * (0.12 + heat * 0.18))
}

/// 实时律动扩展版：在音乐主色模式下，叠加低频鼓点能量 (`bass_energy` 0..=1) 驱动灯带与光墙呼吸。
pub fn compute_ambient_rgb_live(
    source: u8,
    cpu_temp: Option<f32>,
    watts: Option<f32>,
    ai_busy: bool,
    ai_alert: bool,
    music_rgb: Option<[u8; 3]>,
    bass_energy: f32,
    t: f64,
) -> ([u8; 3], f32) {
    if source == 2 {
        if let Some(rgb) = music_rgb {
            let breath = ((t * 2.1).sin() * 0.5 + 0.5) as f32;
            let b = bass_energy.clamp(0.0, 1.0);
            let lift = 1.0 + b * 0.22;
            let out = [
                ((rgb[0] as f32) * lift).min(255.0).round() as u8,
                ((rgb[1] as f32) * lift).min(255.0).round() as u8,
                ((rgb[2] as f32) * lift).min(255.0).round() as u8,
            ];
            return (out, (0.26 + breath * 0.16 + b * 0.48).clamp(0.0, 0.95));
        }
    }
    compute_ambient_rgb(source, cpu_temp, watts, ai_busy, ai_alert, music_rgb, t)
}

fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

/// 构造标准 OpenRGB SDK 二进制数据包：`b"ORGB" + dev_idx(u32 LE) + pkt_id(u32 LE) + len(u32 LE) + payload`。
pub fn build_openrgb_packet(dev_idx: u32, pkt_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(OPENRGB_HDR_LEN + payload.len());
    pkt.extend_from_slice(b"ORGB");
    pkt.extend_from_slice(&dev_idx.to_le_bytes());
    pkt.extend_from_slice(&pkt_id.to_le_bytes());
    pkt.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

#[derive(Clone, Debug, Default)]
struct OpenRgbDesired {
    enabled: bool,
    addr: String,
    rgb: [u8; 3],
    rev: u64,
}

static OPENRGB_DESIRED: OnceLock<Mutex<OpenRgbDesired>> = OnceLock::new();
static OPENRGB_WORKER_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_RGB_STATUS: OnceLock<Mutex<String>> = OnceLock::new();

fn set_openrgb_status(s: &str) {
    if let Ok(mut st) = LAST_RGB_STATUS.get_or_init(|| Mutex::new(String::new())).lock() {
        *st = s.to_owned();
    }
}

pub fn openrgb_status_text() -> String {
    LAST_RGB_STATUS
        .get_or_init(|| Mutex::new("未启用".to_owned()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn ensure_openrgb_worker() {
    if OPENRGB_WORKER_STARTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-openrgb-worker".into())
        .spawn(|| {
            use std::io::Read;
            let mut conn: Option<(String, TcpStream, Vec<(u32, usize)>)> = None;
            let mut last_addr = String::new();
            let mut last_enabled = false;
            let mut last_sent_rev = u64::MAX;
            let mut fail_count = 0u32;
            let mut next_retry = Instant::now();

            loop {
                let desired = OPENRGB_DESIRED
                    .get_or_init(|| Mutex::new(OpenRgbDesired::default()))
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();

                if !desired.enabled {
                    if conn.is_some() || last_enabled {
                        conn = None;
                        set_openrgb_status("未启用");
                    }
                    last_enabled = false;
                    fail_count = 0;
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }

                if desired.addr != last_addr || !last_enabled {
                    conn = None;
                    fail_count = 0;
                    next_retry = Instant::now();
                    last_addr = desired.addr.clone();
                    last_enabled = true;
                    last_sent_rev = u64::MAX;
                }

                if conn.is_none() {
                    if Instant::now() < next_retry {
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    let Ok(sock_addr) = desired.addr.parse() else {
                        set_openrgb_status("地址格式无效");
                        fail_count = fail_count.saturating_add(1);
                        next_retry = Instant::now() + Duration::from_secs(compute_openrgb_backoff_secs(fail_count));
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    };
                    match TcpStream::connect_timeout(&sock_addr, Duration::from_millis(300)) {
                        Ok(mut stream) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                            let hello = build_openrgb_packet(0, OPENRGB_PKT_SET_CLIENT_NAME, b"AuraIsle\0");
                            let _ = stream.write_all(&hello);
                            let cnt_pkt = build_openrgb_packet(0, OPENRGB_PKT_REQUEST_CONTROLLER_COUNT, &[]);
                            let mut devices = vec![(0u32, 16usize)];
                            if stream.write_all(&cnt_pkt).is_ok() {
                                let mut hdr = [0u8; OPENRGB_HDR_LEN];
                                if stream.read_exact(&mut hdr).is_ok() && &hdr[0..4] == b"ORGB" {
                                    let len = u32::from_le_bytes(hdr[12..16].try_into().unwrap_or([0; 4])) as usize;
                                    if len == 4 {
                                        let mut cb = [0u8; 4];
                                        if stream.read_exact(&mut cb).is_ok() {
                                            let count = u32::from_le_bytes(cb).clamp(1, 16);
                                            devices = (0..count).map(|idx| (idx, 16usize)).collect();
                                        }
                                    }
                                }
                            }
                            fail_count = 0;
                            last_sent_rev = u64::MAX;
                            set_openrgb_status("已连接 OpenRGB（长连接）");
                            conn = Some((desired.addr.clone(), stream, devices));
                        }
                        Err(_) => {
                            fail_count = fail_count.saturating_add(1);
                            let wait = compute_openrgb_backoff_secs(fail_count);
                            set_openrgb_status(&format!("未检测到 OpenRGB（{wait}s 后重试）"));
                            next_retry = Instant::now() + Duration::from_secs(wait);
                        }
                    }
                }

                if let Some((ref _caddr, ref mut stream, ref devices)) = conn {
                    if desired.rev != last_sent_rev {
                        let [r, g, b] = desired.rgb;
                        let mut ok = true;
                        for &(dev_idx, led_n) in devices {
                            let led_bytes = (led_n * 4) as u32;
                            let mut payload = Vec::with_capacity(6 + led_bytes as usize);
                            payload.extend_from_slice(&(4 + 2 + led_bytes).to_le_bytes());
                            payload.extend_from_slice(&(led_n as u16).to_le_bytes());
                            for _ in 0..led_n {
                                payload.extend_from_slice(&[r, g, b, 0]);
                            }
                            let upd = build_openrgb_packet(dev_idx, OPENRGB_PKT_UPDATE_LEDS, &payload);
                            if stream.write_all(&upd).is_err() {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            last_sent_rev = desired.rev;
                            set_openrgb_status("已连接 OpenRGB 并同步光效");
                        } else {
                            conn = None;
                            fail_count = fail_count.saturating_add(1);
                            let wait = compute_openrgb_backoff_secs(fail_count);
                            set_openrgb_status(&format!("OpenRGB 连接断开（{wait}s 后重连）"));
                            next_retry = Instant::now() + Duration::from_secs(wait);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        });
}

/// 单后台长连接线程同步 OpenRGB（失败指数退避 2→5→15→30s，零线程风暴）。
pub fn sync_openrgb_throttled(enabled: bool, host: &str, port: u16, rgb: [u8; 3]) {
    if cfg!(test) {
        return;
    }
    let addr = format!("{}:{}", host.trim(), if port == 0 { 6742 } else { port });
    let mut g = OPENRGB_DESIRED
        .get_or_init(|| Mutex::new(OpenRgbDesired::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let changed = g.enabled != enabled || g.addr != addr || g.rgb != rgb;
    if changed {
        g.enabled = enabled;
        g.addr = addr;
        g.rgb = rgb;
        g.rev = g.rev.wrapping_add(1);
    }
    drop(g);
    if enabled {
        ensure_openrgb_worker();
    }
}

/// 计算四边无缺口、无重叠的屏幕灯带物理像素矩形 `[上, 下, 左, 右]`（每项 `(x, y, w, h)`）。
pub(crate) fn compute_strip_rects(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    edge_t: i32,
) -> [(i32, i32, i32, i32); 4] {
    let mw = (right - left).max(0);
    let mh = (bottom - top).max(0);
    let t = edge_t.max(1).min((mw / 4).min(mh / 4).max(1));
    let side_h = (mh - t * 2).max(1);
    [
        (left, top, mw, t),            // top
        (left, bottom - t, mw, t),     // bottom
        (left, top + t, t, side_h),    // left
        (right - t, top + t, t, side_h), // right
    ]
}

/// 计算单条灯带像素到屏幕外缘的归一化强度 `[0.0, 1.0]`。
/// 上下条带在左右两端正方形角区内按斜接最小距离衰减，使四角无缝闭合且无重叠高亮。
pub(crate) fn strip_edge_frac(side: u8, pxx: i32, py: i32, w: i32, h: i32) -> f32 {
    match side {
        0 => {
            let h_f = (h.max(1) - 1).max(1) as f32;
            let d_tb = py as f32;
            let d_lr = if pxx < h {
                pxx as f32
            } else if pxx >= w - h {
                (w - 1 - pxx) as f32
            } else {
                d_tb
            };
            (1.0 - d_tb.min(d_lr) / h_f).clamp(0.0, 1.0)
        }
        1 => {
            let h_f = (h.max(1) - 1).max(1) as f32;
            let d_tb = (h - 1 - py) as f32;
            let d_lr = if pxx < h {
                pxx as f32
            } else if pxx >= w - h {
                (w - 1 - pxx) as f32
            } else {
                d_tb
            };
            (1.0 - d_tb.min(d_lr) / h_f).clamp(0.0, 1.0)
        }
        2 => {
            let w_f = (w.max(1) - 1).max(1) as f32;
            (1.0 - pxx as f32 / w_f).clamp(0.0, 1.0)
        }
        _ => {
            let w_f = (w.max(1) - 1).max(1) as f32;
            (pxx as f32 / w_f).clamp(0.0, 1.0)
        }
    }
}

/// 整屏四边超薄透明穿透氛围灯带（全屏游戏/视频或离电节能下由调用方自动关闭）。
///
/// Windows 上使用 4 条独立 Win32 `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST`
/// 细边条并通过 `UpdateLayeredWindow` 绘制预乘 Alpha 渐隐光带，彻底规避 Windows OpenGL
/// 全屏透明子视口黑屏问题（且不遮挡屏幕任何内部区域）。
#[cfg(windows)]
pub fn draw_screen_border_overlay(
    ctx: &egui::Context,
    phys_bounds: Option<crate::display_layout::Bounds>,
    rgb: [u8; 3],
    alpha: f32,
    thickness: f32,
    enabled: bool,
) {
    use std::cell::RefCell;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
        MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GetSystemMetrics, RegisterClassW,
        SetWindowPos, ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, SM_CXSCREEN, SM_CYSCREEN,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP,
    };

    struct BorderWindows {
        hwnds: [HWND; 4],
        last_update: Option<Instant>,
        last_zorder: Option<Instant>,
        last_sig: ([u8; 3], u8, i32, i32, i32, i32, i32),
        visible: bool,
    }

    impl BorderWindows {
        unsafe fn ensure_created(&mut self) -> bool {
            if !self.hwnds[0].0.is_null() {
                return true;
            }
            let Ok(hinst) = GetModuleHandleW(None) else {
                return false;
            };
            let class_name = w!("AuraIsleAmbientEdge");
            unsafe extern "system" fn wnd_proc(
                hwnd: HWND,
                msg: u32,
                wparam: windows::Win32::Foundation::WPARAM,
                lparam: windows::Win32::Foundation::LPARAM,
            ) -> windows::Win32::Foundation::LRESULT {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let ex = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;
            for slot in &mut self.hwnds {
                let Ok(hwnd) = CreateWindowExW(
                    ex,
                    class_name,
                    w!("AuraIsle Edge"),
                    WS_POPUP,
                    0,
                    0,
                    4,
                    4,
                    None,
                    None,
                    hinst,
                    None,
                ) else {
                    self.hide_all();
                    return false;
                };
                *slot = hwnd;
            }
            true
        }

        unsafe fn hide_all(&mut self) {
            if !self.visible {
                return;
            }
            for hwnd in &self.hwnds {
                if !hwnd.0.is_null() {
                    let _ = ShowWindow(*hwnd, SW_HIDE);
                }
            }
            self.visible = false;
        }

        unsafe fn raise_topmost(&self) {
            for hwnd in &self.hwnds {
                if !hwnd.0.is_null() {
                    let _ = SetWindowPos(
                        *hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
        }

        unsafe fn update_strip(
            hwnd: HWND,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            rgb: [u8; 3],
            max_a: u8,
            side: u8,
            ensure_topmost: bool,
        ) {
            if w <= 0 || h <= 0 || hwnd.0.is_null() {
                return;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let hdc_mem = CreateCompatibleDC(None);
            if hdc_mem.is_invalid() {
                return;
            }
            let Ok(hbm) = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc_mem);
                return;
            };
            if bits.is_null() {
                let _ = DeleteObject(hbm);
                let _ = DeleteDC(hdc_mem);
                return;
            }
            let old = SelectObject(hdc_mem, hbm);
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
            let max_af = max_a as f32 / 255.0;
            for py in 0..h {
                for pxx in 0..w {
                    let frac = strip_edge_frac(side, pxx, py, w, h);
                    let a_f = frac.powf(1.35) * max_af;
                    let a = (a_f * 255.0).round() as u8;
                    let off = ((py * w + pxx) * 4) as usize;
                    // UpdateLayeredWindow 需要预乘 BGRA
                    px[off] = (rgb[2] as f32 * a_f).round() as u8;
                    px[off + 1] = (rgb[1] as f32 * a_f).round() as u8;
                    px[off + 2] = (rgb[0] as f32 * a_f).round() as u8;
                    px[off + 3] = a;
                }
            }
            let pt_dst = POINT { x, y };
            let size = SIZE { cx: w, cy: h };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                hdc_mem,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            if ensure_topmost {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            SelectObject(hdc_mem, old);
            let _ = DeleteObject(hbm);
            let _ = DeleteDC(hdc_mem);
        }
    }

    impl Drop for BorderWindows {
        fn drop(&mut self) {
            unsafe {
                for hwnd in &self.hwnds {
                    if !hwnd.0.is_null() {
                        let _ = DestroyWindow(*hwnd);
                    }
                }
            }
        }
    }

    thread_local! {
        static STRIPS: RefCell<BorderWindows> = const {
            RefCell::new(BorderWindows {
                hwnds: [HWND(std::ptr::null_mut()); 4],
                last_update: None,
                last_zorder: None,
                last_sig: ([0, 0, 0], 0, 0, 0, 0, 0, 0),
                visible: false,
            })
        };
    }

    let resolved_bounds = phys_bounds
        .filter(|b| b.right - b.left >= 200 && b.bottom - b.top >= 200)
        .map(|b| (b.left, b.top, b.right, b.bottom))
        .unwrap_or_else(|| unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool()
                && mi.rcMonitor.right - mi.rcMonitor.left >= 200
                && mi.rcMonitor.bottom - mi.rcMonitor.top >= 200
            {
                (
                    mi.rcMonitor.left,
                    mi.rcMonitor.top,
                    mi.rcMonitor.right,
                    mi.rcMonitor.bottom,
                )
            } else {
                (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
            }
        });
    let (x0, y0, x1, y1) = resolved_bounds;
    let mw = x1 - x0;
    let mh = y1 - y0;
    let active = !cfg!(test) && enabled && alpha > 0.02 && mw >= 200 && mh >= 200;
    if !active {
        STRIPS.with(|s| unsafe { s.borrow_mut().hide_all() });
        return;
    }

    let ppp = ctx.pixels_per_point().max(0.5);
    let edge_t = (thickness.clamp(5.0, 14.0) * ppp).round().max(6.0) as i32;
    let max_a = (alpha.clamp(0.0, 1.0) * 220.0).round() as u8;
    let sig = (rgb, max_a, x0, y0, mw, mh, edge_t);

    STRIPS.with(|cell| {
        let mut st = cell.borrow_mut();
        unsafe {
            if !st.ensure_created() {
                return;
            }
            if st.visible && st.last_sig == sig {
                if st.last_zorder.is_none_or(|z| z.elapsed() >= Duration::from_millis(2500)) {
                    st.raise_topmost();
                    st.last_zorder = Some(Instant::now());
                }
                return;
            }
            if st.visible && st.last_update.is_some_and(|t| t.elapsed() < Duration::from_millis(65)) {
                return;
            }
            let ensure_topmost = !st.visible
                || st.last_zorder.is_none_or(|z| z.elapsed() >= Duration::from_millis(2500));
            let rects = compute_strip_rects(x0, y0, x1, y1, edge_t);
            for (side, (sx, sy, sw, sh)) in rects.into_iter().enumerate() {
                BorderWindows::update_strip(
                    st.hwnds[side],
                    sx,
                    sy,
                    sw,
                    sh,
                    rgb,
                    max_a,
                    side as u8,
                    ensure_topmost,
                );
            }
            let now = Instant::now();
            st.last_update = Some(now);
            if ensure_topmost {
                st.last_zorder = Some(now);
            }
            st.last_sig = sig;
            st.visible = true;
        }
    });
}

#[cfg(not(windows))]
pub fn draw_screen_border_overlay(
    _ctx: &egui::Context,
    _phys_bounds: Option<crate::display_layout::Bounds>,
    _rgb: [u8; 3],
    _alpha: f32,
    _thickness: f32,
    _enabled: bool,
) {
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_color_ramp_and_openrgb_packet_framing_are_valid() {
        let (cool, a_cool) = compute_ambient_rgb(0, Some(38.0), None, false, false, None, 0.0);
        let (hot, a_hot) = compute_ambient_rgb(0, Some(90.0), None, false, false, None, 0.0);
        assert!(cool[2] > cool[0], "cool temp should be bluish");
        assert!(hot[0] > hot[2], "hot temp should be reddish");
        assert!(a_hot > a_cool);

        let (ai_alert, _) = compute_ambient_rgb(1, None, None, true, true, None, 0.0);
        assert_eq!(ai_alert, [245, 158, 11]);

        let pkt = build_openrgb_packet(2, OPENRGB_PKT_UPDATE_LEDS, &[1, 2, 3, 4]);
        assert_eq!(&pkt[0..4], b"ORGB");
        assert_eq!(u32::from_le_bytes(pkt[4..8].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(pkt[8..12].try_into().unwrap()), OPENRGB_PKT_UPDATE_LEDS);
        assert_eq!(u32::from_le_bytes(pkt[12..16].try_into().unwrap()), 4);
        assert_eq!(&pkt[16..20], &[1, 2, 3, 4]);
    }

    #[test]
    fn screen_border_strips_cover_full_monitor_and_miter_corners_seamlessly() {
        for (l, t, r, b, edge_t) in [(0, 0, 3072, 1920, 16), (-1920, 0, 0, 1080, 12)] {
            let rects = compute_strip_rects(l, t, r, b, edge_t);
            let [top, bot, left, right] = rects;
            assert_eq!(top, (l, t, r - l, edge_t));
            assert_eq!(bot, (l, b - edge_t, r - l, edge_t));
            assert_eq!(left, (l, t + edge_t, edge_t, (b - t) - edge_t * 2));
            assert_eq!(right, (r - edge_t, t + edge_t, edge_t, (b - t) - edge_t * 2));

            // 垂直方向无缺口、无重叠
            assert_eq!(top.1 + top.3, left.1);
            assert_eq!(left.1 + left.3, bot.1);
            assert_eq!(top.1 + top.3, right.1);
            assert_eq!(right.1 + right.3, bot.1);

            // 四角斜接透明度严格连续
            let mw = top.2;
            let side_h = left.3;
            for k in 0..edge_t {
                let tl_top = strip_edge_frac(0, k, edge_t - 1, mw, edge_t);
                let tl_left = strip_edge_frac(2, k, 0, edge_t, side_h);
                assert!((tl_top - tl_left).abs() < 1e-6, "TL mismatch at k={k}");

                let tr_top = strip_edge_frac(0, mw - edge_t + k, edge_t - 1, mw, edge_t);
                let tr_right = strip_edge_frac(3, k, 0, edge_t, side_h);
                assert!((tr_top - tr_right).abs() < 1e-6, "TR mismatch at k={k}");

                let bl_bot = strip_edge_frac(1, k, 0, mw, edge_t);
                let bl_left = strip_edge_frac(2, k, side_h - 1, edge_t, side_h);
                assert!((bl_bot - bl_left).abs() < 1e-6, "BL mismatch at k={k}");

                let br_bot = strip_edge_frac(1, mw - edge_t + k, 0, mw, edge_t);
                let br_right = strip_edge_frac(3, k, side_h - 1, edge_t, side_h);
                assert!((br_bot - br_right).abs() < 1e-6, "BR mismatch at k={k}");
            }
        }
    }

    #[test]
    fn openrgb_backoff_escalates_and_caps_at_30s() {
        assert_eq!(compute_openrgb_backoff_secs(0), 0);
        assert_eq!(compute_openrgb_backoff_secs(1), 2);
        assert_eq!(compute_openrgb_backoff_secs(2), 5);
        assert_eq!(compute_openrgb_backoff_secs(3), 15);
        assert_eq!(compute_openrgb_backoff_secs(4), 30);
        assert_eq!(compute_openrgb_backoff_secs(99), 30);
    }
}
