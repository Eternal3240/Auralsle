//! 游戏模式自动帧率浮窗（参考 PresentMon DXGI ETW 与 PerfOverlay 的零注入采集方案）。
//!
//! 采集层级：
//! 1. 优先尝试 `Microsoft-Windows-DXGI` / `D3D9` 实时 ETW 会话（仅需管理员或加入 `Performance Log Users` 组，零 DLL 注入、无反作弊风险）；
//! 2. 无 ETW 权限时自动平滑回落至 `DwmGetCompositionTimingInfo`（零权限即可读取无边框/窗口化游戏的实时合成帧率）。
//!
//! 渲染层级：
//! 独立 Win32 `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE` 圆角胶囊浮窗，
//! 纯 CPU 预乘 ARGB DIB + SDF 抗锯齿圆角（零白边、零阴影、零 GPU 争用，主岛隐藏时仍稳定显示）。

use crate::display_layout::Bounds;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpsSource {
    None,
    DxgiEtw,
    DwmTiming,
}

impl FpsSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "待机",
            Self::DxgiEtw => "DXGI ETW",
            Self::DwmTiming => "DWM 合成",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FpsSnapshot {
    pub active: bool,
    pub fps: f32,
    pub frame_time_ms: f32,
    pub low_1pct_fps: f32,
    pub source: FpsSource,
    pub game_name: String,
    pub etw_permitted: bool,
}

impl Default for FpsSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            fps: 0.0,
            frame_time_ms: 0.0,
            low_1pct_fps: 0.0,
            source: FpsSource::None,
            game_name: String::new(),
            etw_permitted: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct OverlayOptions {
    pub auto_show: bool,
    pub preview: bool,
    pub corner: u8, // 0=左上, 1=右上, 2=顶部居中, 3=左下
    pub show_details: bool,
    pub gpu_temp: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub accent_rgb: [u8; 3],
}

/// 由一组单调递增的时间戳（单位：微秒）计算瞬时 FPS、平均帧时间 (ms) 与 1% Low FPS。
pub fn compute_fps_metrics(timestamps_us: &[u64]) -> (f32, f32, f32) {
    if timestamps_us.len() < 2 {
        return (0.0, 0.0, 0.0);
    }
    let span_us = timestamps_us[timestamps_us.len() - 1].saturating_sub(timestamps_us[0]);
    if span_us == 0 {
        return (0.0, 0.0, 0.0);
    }
    let mut deltas_ms: Vec<f32> = Vec::with_capacity(timestamps_us.len() - 1);
    for w in timestamps_us.windows(2) {
        let d_us = w[1].saturating_sub(w[0]);
        if d_us > 100 && d_us < 2_000_000 {
            deltas_ms.push(d_us as f32 / 1000.0);
        }
    }
    if deltas_ms.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let fps = ((timestamps_us.len() - 1) as f64 / (span_us as f64 / 1_000_000.0)).clamp(0.0, 999.0) as f32;
    let avg_ms = deltas_ms.iter().sum::<f32>() / deltas_ms.len() as f32;
    deltas_ms.sort_by(|a, b| b.total_cmp(a));
    let top_n = ((deltas_ms.len() as f32 * 0.01).ceil() as usize).max(1).min(deltas_ms.len());
    let slow_avg_ms = deltas_ms[..top_n].iter().sum::<f32>() / top_n as f32;
    let low_1pct = if slow_avg_ms > 0.01 {
        (1000.0 / slow_avg_ms).clamp(0.0, fps.max(1.0))
    } else {
        0.0
    };
    (fps, avg_ms, low_1pct)
}

/// 按所选角落与屏幕边界计算浮窗左上角物理坐标（留 14px 安全内距）。
pub fn overlay_origin(bounds: Bounds, width: i32, height: i32, corner: u8, scale: f32) -> (i32, i32) {
    let inset = (14.0 * scale.max(1.0)).round() as i32;
    match corner % 4 {
        1 => (bounds.right - width - inset, bounds.top + inset),
        2 => (bounds.left + ((bounds.right - bounds.left) - width) / 2, bounds.top + inset),
        3 => (bounds.left + inset, bounds.bottom - height - inset),
        _ => (bounds.left + inset, bounds.top + inset),
    }
}

pub fn format_fps_text(snap: &FpsSnapshot, opts: &OverlayOptions) -> String {
    let fps_str = if snap.fps >= 0.5 {
        format!("{:.0} FPS", snap.fps.round())
    } else {
        "-- FPS".to_owned()
    };
    if !opts.show_details {
        return fps_str;
    }
    let mut parts = vec![fps_str];
    if snap.frame_time_ms >= 0.1 {
        parts.push(format!("{:.1} ms", snap.frame_time_ms));
    }
    if snap.low_1pct_fps >= 0.5 {
        parts.push(format!("1%L {:.0}", snap.low_1pct_fps.round()));
    }
    if let Some(gt) = opts.gpu_temp.filter(|v| *v > 1.0 && *v < 130.0) {
        parts.push(format!("G {:.0}°C", gt.round()));
    }
    if let Some(ct) = opts.cpu_temp.filter(|v| *v > 1.0 && *v < 130.0) {
        parts.push(format!("C {:.0}°C", ct.round()));
    }
    parts.join("  ·  ")
}

#[cfg(not(windows))]
pub fn snapshot() -> FpsSnapshot {
    FpsSnapshot::default()
}

#[cfg(not(windows))]
pub fn is_preview_active() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_preview_active(_on: bool) {}

#[cfg(not(windows))]
pub fn grant_etw_perf_log_user_uac() -> Result<(), String> {
    Err("仅 Windows 支持 ETW 性能日志用户组授权".to_owned())
}

#[cfg(not(windows))]
pub fn sync(_game: Option<(u32, String, Bounds)>, _opts: OverlayOptions) {}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Diagnostics::Etw::{
        CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
        CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
        EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
        EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD,
        PROCESS_TRACE_MODE_REAL_TIME, WNODE_FLAG_TRACED_GUID,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const SESSION_NAME: &str = "AuraIsleFpsTrace";
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const TRACE_LEVEL_INFORMATION: u8 = 4;

    // Microsoft-Windows-DXGI {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
    const GUID_DXGI: windows::core::GUID =
        windows::core::GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
    // Microsoft-Windows-D3D9 {783ACA0A-790E-4D7F-8451-AA850511C6B9}
    const GUID_D3D9: windows::core::GUID =
        windows::core::GUID::from_u128(0x783ACA0A_790E_4D7F_8451_AA850511C6B9);

    struct EtwShared {
        target_pid: AtomicU32,
        stop: AtomicBool,
        permitted: AtomicBool,
        samples_us: Mutex<VecDeque<u64>>,
    }

    static ETW_SHARED: OnceLock<Arc<EtwShared>> = OnceLock::new();
    fn etw_shared() -> &'static Arc<EtwShared> {
        ETW_SHARED.get_or_init(|| {
            Arc::new(EtwShared {
                target_pid: AtomicU32::new(0),
                stop: AtomicBool::new(false),
                permitted: AtomicBool::new(false),
                samples_us: Mutex::new(VecDeque::with_capacity(256)),
            })
        })
    }

    unsafe extern "system" fn etw_event_cb(record: *mut EVENT_RECORD) {
        if record.is_null() {
            return;
        }
        let sh = etw_shared();
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        let hdr = &(*record).EventHeader;
        let target = sh.target_pid.load(Ordering::Relaxed);
        if target != 0 && hdr.ProcessId != target {
            return;
        }
        // DXGI Present start (id 42) or D3D9 Present start (id 1)
        let is_dxgi_present = hdr.ProviderId == GUID_DXGI && hdr.EventDescriptor.Id == 42;
        let is_d3d9_present = hdr.ProviderId == GUID_D3D9 && hdr.EventDescriptor.Id == 1;
        if !is_dxgi_present && !is_d3d9_present {
            return;
        }
        let us = (hdr.TimeStamp.max(0) as u64) / 10;
        if let Ok(mut q) = sh.samples_us.lock() {
            q.push_back(us);
            let cutoff = us.saturating_sub(1_200_000);
            while q.front().is_some_and(|&t| t < cutoff) {
                q.pop_front();
            }
            while q.len() > 480 {
                q.pop_front();
            }
        }
    }

    fn alloc_props_buf(name_utf16: &[u16]) -> Vec<u8> {
        let base_sz = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let name_bytes = name_utf16.len() * 2;
        let total = base_sz + name_bytes + 4;
        let mut buf = vec![0u8; total];
        unsafe {
            let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            (*p).Wnode.BufferSize = total as u32;
            (*p).Wnode.ClientContext = 2; // System time (100ns)
            (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            (*p).LoggerNameOffset = base_sz as u32;
            (*p).BufferSize = 32;
            (*p).MinimumBuffers = 2;
            (*p).MaximumBuffers = 8;
            let dst = buf.as_mut_ptr().add(base_sz) as *mut u16;
            std::ptr::copy_nonoverlapping(name_utf16.as_ptr(), dst, name_utf16.len());
        }
        buf
    }

    struct EtwSession {
        running: bool,
        trace_handle: CONTROLTRACE_HANDLE,
    }

    impl EtwSession {
        fn start(pid: u32) -> Option<Self> {
            let sh = etw_shared();
            sh.target_pid.store(pid, Ordering::Release);
            sh.stop.store(false, Ordering::Release);
            if let Ok(mut q) = sh.samples_us.lock() {
                q.clear();
            }
            let name_w: Vec<u16> = SESSION_NAME.encode_utf16().chain(std::iter::once(0)).collect();
            let mut props = alloc_props_buf(&name_w);
            let mut handle = CONTROLTRACE_HANDLE::default();
            let mut rc = unsafe {
                StartTraceW(
                    &mut handle,
                    PCWSTR(name_w.as_ptr()),
                    props.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
                )
            };
            if rc.0 == ERROR_ALREADY_EXISTS {
                let mut stop_props = alloc_props_buf(&name_w);
                unsafe {
                    let _ = ControlTraceW(
                        CONTROLTRACE_HANDLE::default(),
                        PCWSTR(name_w.as_ptr()),
                        stop_props.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
                        EVENT_TRACE_CONTROL_STOP,
                    );
                }
                props = alloc_props_buf(&name_w);
                rc = unsafe {
                    StartTraceW(
                        &mut handle,
                        PCWSTR(name_w.as_ptr()),
                        props.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
                    )
                };
            }
            if rc.0 != ERROR_SUCCESS || handle.Value == 0 {
                sh.permitted.store(false, Ordering::Release);
                return None;
            }
            sh.permitted.store(true, Ordering::Release);
            unsafe {
                let _ = EnableTraceEx2(
                    handle,
                    &GUID_DXGI,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                    TRACE_LEVEL_INFORMATION,
                    0,
                    0,
                    0,
                    None,
                );
                let _ = EnableTraceEx2(
                    handle,
                    &GUID_D3D9,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                    TRACE_LEVEL_INFORMATION,
                    0,
                    0,
                    0,
                    None,
                );
            }
            let _ = std::thread::Builder::new()
                .name("auralsle-etw-fps".into())
                .spawn(move || {
                    let _ = std::panic::catch_unwind(|| {
                        let mut name_mut: Vec<u16> =
                            SESSION_NAME.encode_utf16().chain(std::iter::once(0)).collect();
                        let mut lf: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
                        lf.LoggerName = windows::core::PWSTR(name_mut.as_mut_ptr());
                        lf.Anonymous1.ProcessTraceMode =
                            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
                        lf.Anonymous2.EventRecordCallback = Some(etw_event_cb);
                        let cons = unsafe { OpenTraceW(&mut lf) };
                        if cons.Value != u64::MAX && cons.Value != 0 {
                            let handles = [cons];
                            unsafe {
                                let _ = ProcessTrace(&handles, None, None);
                                let _ = CloseTrace(cons);
                            }
                        }
                    });
                });
            Some(Self {
                running: true,
                trace_handle: handle,
            })
        }

        fn stop(&mut self) {
            if !self.running {
                return;
            }
            self.running = false;
            etw_shared().stop.store(true, Ordering::Release);
            let name_w: Vec<u16> = SESSION_NAME.encode_utf16().chain(std::iter::once(0)).collect();
            let mut props = alloc_props_buf(&name_w);
            unsafe {
                let _ = ControlTraceW(
                    self.trace_handle,
                    PCWSTR(name_w.as_ptr()),
                    props.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
                    EVENT_TRACE_CONTROL_STOP,
                );
            }
            self.trace_handle = CONTROLTRACE_HANDLE::default();
        }
    }

    impl Drop for EtwSession {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[derive(Default)]
    struct DwmSampler {
        last_frames: u64,
        last_qpc: u64,
        qpc_freq: u64,
        timestamps_us: VecDeque<u64>,
    }

    impl DwmSampler {
        fn sample(&mut self) -> (f32, f32, f32) {
            let mut info = DWM_TIMING_INFO {
                cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
                ..Default::default()
            };
            let ok = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.is_ok();
            if !ok {
                return (0.0, 0.0, 0.0);
            }
            if self.qpc_freq == 0 {
                let mut f = 0i64;
                unsafe {
                    let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
                }
                self.qpc_freq = f.max(1) as u64;
            }
            let cur_frames = info.cFramesDisplayed;
            let cur_qpc = info.qpcFrameDisplayed;
            if self.last_qpc > 0 && cur_qpc > self.last_qpc && cur_frames >= self.last_frames {
                let df = cur_frames - self.last_frames;
                let dt_us = ((cur_qpc - self.last_qpc) as u128 * 1_000_000u128
                    / self.qpc_freq as u128) as u64;
                if df > 0 && dt_us > 100 && dt_us < 2_000_000 {
                    let step = dt_us / df;
                    for i in 1..=df.min(8) {
                        let base_us = (self.last_qpc as u128 * 1_000_000u128
                            / self.qpc_freq as u128) as u64;
                        self.timestamps_us.push_back(base_us + step * i);
                    }
                    let latest = *self.timestamps_us.back().unwrap_or(&0);
                    let cutoff = latest.saturating_sub(1_200_000);
                    while self.timestamps_us.front().is_some_and(|&t| t < cutoff) {
                        self.timestamps_us.pop_front();
                    }
                }
            }
            self.last_frames = cur_frames;
            self.last_qpc = cur_qpc;
            let v: Vec<u64> = self.timestamps_us.iter().copied().collect();
            compute_fps_metrics(&v)
        }
    }

    unsafe extern "system" fn overlay_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    struct OverlayWindow {
        hwnd: HWND,
        visible: bool,
        last_key: String,
    }

    impl OverlayWindow {
        fn create() -> Option<Self> {
            static CLASS_ONCE: std::sync::Once = std::sync::Once::new();
            let class = w!("AuraIsleGameFpsHud");
            let inst = unsafe { GetModuleHandleW(None).ok()? };
            CLASS_ONCE.call_once(|| unsafe {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(overlay_proc),
                    hInstance: inst.into(),
                    hbrBackground: HBRUSH(std::ptr::null_mut()),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
            });
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_NOACTIVATE,
                    class,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    inst,
                    None,
                )
                .ok()?
            };
            Some(Self {
                hwnd,
                visible: false,
                last_key: String::new(),
            })
        }

        fn hide(&mut self) {
            if self.visible {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.visible = false;
                self.last_key.clear();
            }
        }

        fn render_and_show(
            &mut self,
            text: &str,
            fps_val: f32,
            bounds: Bounds,
            corner: u8,
            accent: [u8; 3],
        ) {
            let scale: f32 = unsafe {
                let d = GetDpiForWindow(self.hwnd);
                if d == 0 { 1.0 } else { (d as f32 / 96.0).clamp(1.0, 2.5) }
            };
            let key = format!("{text}|{corner}|{},{},{},{}|{:?}", bounds.left, bounds.top, bounds.right, bounds.bottom, accent);
            if self.visible && self.last_key == key {
                return;
            }
            self.last_key = key;

            unsafe {
                let screen_dc = GetDC(None);
                let mem_dc = CreateCompatibleDC(screen_dc);
                let font_h = -((13.0 * scale).round() as i32);
                let font_name = w!("Segoe UI");
                let hfont = CreateFontW(
                    font_h,
                    0,
                    0,
                    0,
                    FW_SEMIBOLD.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.0 as u32,
                    OUT_DEFAULT_PRECIS.0 as u32,
                    CLIP_DEFAULT_PRECIS.0 as u32,
                    CLEARTYPE_QUALITY.0 as u32,
                    DEFAULT_PITCH.0 as u32,
                    font_name,
                );
                let old_font = SelectObject(mem_dc, hfont);
                let wide_txt: Vec<u16> = text.encode_utf16().collect();
                let mut sz = SIZE::default();
                let _ = GetTextExtentPoint32W(mem_dc, &wide_txt, &mut sz);
                let pad_x = (12.0 * scale).round() as i32;
                let dot_gap = (12.0 * scale).round() as i32;
                let w = (sz.cx + pad_x * 2 + dot_gap).max((84.0 * scale).round() as i32);
                let h = (sz.cy + (10.0 * scale).round() as i32).max((26.0 * scale).round() as i32);

                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h, // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
                if let Ok(bmp) = dib {
                    if !bits.is_null() {
                        let old_bmp = SelectObject(mem_dc, bmp);
                        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
                        // 1) 在黑色背景上先绘制抗锯齿白色文字，提取 alpha 掩码
                        px.fill(0);
                        SetBkMode(mem_dc, TRANSPARENT);
                        SetTextColor(mem_dc, COLORREF(0x00FF_FFFF));
                        let mut rc = RECT {
                            left: pad_x + dot_gap,
                            top: 0,
                            right: w - pad_x,
                            bottom: h,
                        };
                        let _ = DrawTextW(
                            mem_dc,
                            &mut wide_txt.clone(),
                            &mut rc,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        let _ = GdiFlush();

                        let mut text_mask = vec![0u8; (w * h) as usize];
                        for i in 0..text_mask.len() {
                            let b = px[i * 4];
                            let g = px[i * 4 + 1];
                            let r = px[i * 4 + 2];
                            text_mask[i] = r.max(g).max(b);
                        }

                        // 2) SDF 抗锯齿圆角胶囊底板（零白边、零阴影）+ 状态圆点 + 锐利文字合成
                        let dot_r = 3.2 * scale;
                        let dot_cx = pad_x as f32 + dot_r;
                        let dot_cy = h as f32 * 0.5;
                        let dot_rgb: [u8; 3] = if fps_val >= 60.0 {
                            [52, 211, 153] // emerald
                        } else if fps_val >= 30.0 {
                            [251, 191, 36] // amber
                        } else if fps_val > 0.5 {
                            [248, 113, 113] // coral
                        } else {
                            accent
                        };
                        let bg_rgb = [18u8, 21u8, 28u8];
                        let bg_a = 214.0_f32;
                        let hw = w as f32 * 0.5;
                        let hh = h as f32 * 0.5;
                        let radius = hh;
                        let tx_rgb = [242u8, 246u8, 252u8];

                        for y in 0..h {
                            for x in 0..w {
                                let idx = (y * w + x) as usize;
                                let fx = x as f32 + 0.5 - hw;
                                let fy = y as f32 + 0.5 - hh;
                                let qx = fx.abs() - (hw - radius).max(0.0);
                                let qy = fy.abs() - (hh - radius).max(0.0);
                                let dist = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - radius;
                                let pill_cov = (0.5 - dist).clamp(0.0, 1.0);
                                let dst_a = bg_a * pill_cov / 255.0;
                                let mut out_r = bg_rgb[0] as f32 * dst_a;
                                let mut out_g = bg_rgb[1] as f32 * dst_a;
                                let mut out_b = bg_rgb[2] as f32 * dst_a;
                                let mut out_a = dst_a;

                                // 左侧状态圆点
                                let dd = ((x as f32 + 0.5 - dot_cx).hypot(y as f32 + 0.5 - dot_cy)) - dot_r;
                                let dc = (0.5 - dd).clamp(0.0, 1.0) * pill_cov;
                                if dc > 0.001 {
                                    out_r = dot_rgb[0] as f32 * dc + out_r * (1.0 - dc);
                                    out_g = dot_rgb[1] as f32 * dc + out_g * (1.0 - dc);
                                    out_b = dot_rgb[2] as f32 * dc + out_b * (1.0 - dc);
                                    out_a = dc + out_a * (1.0 - dc);
                                }

                                // 文字覆盖
                                let tc = (text_mask[idx] as f32 / 255.0) * pill_cov;
                                if tc > 0.001 {
                                    out_r = tx_rgb[0] as f32 * tc + out_r * (1.0 - tc);
                                    out_g = tx_rgb[1] as f32 * tc + out_g * (1.0 - tc);
                                    out_b = tx_rgb[2] as f32 * tc + out_b * (1.0 - tc);
                                    out_a = tc + out_a * (1.0 - tc);
                                }

                                let a_u8 = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
                                px[idx * 4] = (out_b.clamp(0.0, 255.0)).round().min(a_u8 as f32) as u8;
                                px[idx * 4 + 1] = (out_g.clamp(0.0, 255.0)).round().min(a_u8 as f32) as u8;
                                px[idx * 4 + 2] = (out_r.clamp(0.0, 255.0)).round().min(a_u8 as f32) as u8;
                                px[idx * 4 + 3] = a_u8;
                            }
                        }

                        let (ox, oy) = overlay_origin(bounds, w, h, corner, scale);
                        let pt_dst = POINT { x: ox, y: oy };
                        let sz_win = SIZE { cx: w, cy: h };
                        let pt_src = POINT { x: 0, y: 0 };
                        let blend = BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: 255,
                            AlphaFormat: AC_SRC_ALPHA as u8,
                        };
                        let _ = UpdateLayeredWindow(
                            self.hwnd,
                            screen_dc,
                            Some(&pt_dst),
                            Some(&sz_win),
                            mem_dc,
                            Some(&pt_src),
                            COLORREF(0),
                            Some(&blend),
                            ULW_ALPHA,
                        );
                        if !self.visible {
                            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                            self.visible = true;
                        }
                        let _ = SetWindowPos(
                            self.hwnd,
                            HWND_TOPMOST,
                            ox,
                            oy,
                            w,
                            h,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                        );
                        SelectObject(mem_dc, old_bmp);
                    }
                    let _ = DeleteObject(bmp);
                }
                SelectObject(mem_dc, old_font);
                let _ = DeleteObject(hfont);
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
            }
        }
    }

    impl Drop for OverlayWindow {
        fn drop(&mut self) {
            unsafe {
                if !self.hwnd.0.is_null() {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    struct Controller {
        snap: FpsSnapshot,
        etw: Option<EtwSession>,
        etw_retry_after: Option<Instant>,
        last_pid: u32,
        dwm: DwmSampler,
        last_update: Instant,
        overlay: Option<OverlayWindow>,
        preview: bool,
    }

    impl Default for Controller {
        fn default() -> Self {
            Self {
                snap: FpsSnapshot::default(),
                etw: None,
                etw_retry_after: None,
                last_pid: 0,
                dwm: DwmSampler::default(),
                last_update: Instant::now() - Duration::from_secs(1),
                overlay: None,
                preview: false,
            }
        }
    }

    // 浮窗 HWND 必须在主 UI 线程创建与更新
    thread_local! {
        static CTL: std::cell::RefCell<Controller> = std::cell::RefCell::new(Controller::default());
    }
    static SNAP_CACHE: OnceLock<Mutex<FpsSnapshot>> = OnceLock::new();
    static PREVIEW_FLAG: AtomicBool = AtomicBool::new(false);

    pub fn snapshot() -> FpsSnapshot {
        SNAP_CACHE
            .get_or_init(|| Mutex::new(FpsSnapshot::default()))
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn is_preview_active() -> bool {
        PREVIEW_FLAG.load(Ordering::Acquire)
    }

    pub fn set_preview_active(on: bool) {
        PREVIEW_FLAG.store(on, Ordering::Release);
    }

    pub fn grant_etw_perf_log_user_uac() -> Result<(), String> {
        let user = std::env::var("USERNAME").unwrap_or_default();
        if user.trim().is_empty() {
            return Err("无法读取当前 Windows 用户名".to_owned());
        }
        // 使用通用 SID S-1-5-32-559（兼容中文「性能日志用户」与英文「Performance Log Users」）
        let script = format!(
            "Add-LocalGroupMember -SID 'S-1-5-32-559' -Member '{}' -ErrorAction SilentlyContinue",
            user.replace('\'', "''")
        );
        let verb = w!("runas");
        let file = w!("powershell.exe");
        let args = format!("-NoProfile -WindowStyle Hidden -Command \"{script}\"");
        let args_w: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                HWND::default(),
                verb,
                file,
                PCWSTR(args_w.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if (rc.0 as isize) > 32 {
            Ok(())
        } else {
            Err("已取消管理员授权".to_owned())
        }
    }

    pub fn sync(game: Option<(u32, String, Bounds)>, opts: OverlayOptions) {
        let preview = opts.preview || is_preview_active();
        let active_target = if opts.auto_show {
            game
        } else {
            None
        };
        CTL.with(|cell| {
            let mut c = cell.borrow_mut();
            c.preview = preview;
            let show = active_target.is_some() || preview;
            if !show {
                if c.etw.is_some() {
                    if let Some(mut e) = c.etw.take() {
                        e.stop();
                    }
                }
                if let Some(ov) = &mut c.overlay {
                    ov.hide();
                }
                if c.snap.active {
                    c.snap.active = false;
                    c.snap.fps = 0.0;
                    c.snap.frame_time_ms = 0.0;
                    c.snap.low_1pct_fps = 0.0;
                    c.snap.game_name.clear();
                    c.last_pid = 0;
                    if let Ok(mut g) = SNAP_CACHE.get_or_init(|| Mutex::new(FpsSnapshot::default())).lock() {
                        *g = c.snap.clone();
                    }
                }
                return;
            }

            let now = Instant::now();
            if now.duration_since(c.last_update) < Duration::from_millis(250) {
                return;
            }
            c.last_update = now;

            let (pid, name, bounds) = match active_target {
                Some((p, n, b)) => (p, n, b),
                None => {
                    let b = unsafe {
                        let w = GetSystemMetrics(SM_CXSCREEN).max(1280);
                        let h = GetSystemMetrics(SM_CYSCREEN).max(720);
                        Bounds { left: 0, top: 0, right: w, bottom: h }
                    };
                    (0, "预览".to_owned(), b)
                }
            };

            if pid != c.last_pid && pid != 0 {
                c.last_pid = pid;
                if let Some(mut e) = c.etw.take() {
                    e.stop();
                }
                if c.etw_retry_after.is_none_or(|at| now >= at) {
                    if let Some(sess) = EtwSession::start(pid) {
                        c.etw = Some(sess);
                        c.etw_retry_after = None;
                    } else {
                        c.etw_retry_after = Some(now + Duration::from_secs(60));
                    }
                }
            }

            let (fps, ms, low, src) = if c.etw.is_some() {
                let ts: Vec<u64> = etw_shared()
                    .samples_us
                    .lock()
                    .map(|q| q.iter().copied().collect())
                    .unwrap_or_default();
                let (efps, ems, elow) = compute_fps_metrics(&ts);
                if efps >= 1.0 {
                    (efps, ems, elow, FpsSource::DxgiEtw)
                } else {
                    let (dfps, dms, dlow) = c.dwm.sample();
                    (dfps, dms, dlow, FpsSource::DwmTiming)
                }
            } else {
                let (dfps, dms, dlow) = c.dwm.sample();
                (dfps, dms, dlow, FpsSource::DwmTiming)
            };

            c.snap = FpsSnapshot {
                active: true,
                fps,
                frame_time_ms: ms,
                low_1pct_fps: low,
                source: src,
                game_name: name,
                etw_permitted: etw_shared().permitted.load(Ordering::Acquire),
            };
            if let Ok(mut g) = SNAP_CACHE.get_or_init(|| Mutex::new(FpsSnapshot::default())).lock() {
                *g = c.snap.clone();
            }

            if c.overlay.is_none() {
                c.overlay = OverlayWindow::create();
            }
            let text = format_fps_text(&c.snap, &opts);
            let fps_val = c.snap.fps;
            if let Some(ov) = &mut c.overlay {
                ov.render_and_show(&text, fps_val, bounds, opts.corner, opts.accent_rgb);
            }
        });
    }
}

#[cfg(windows)]
pub use win_impl::{grant_etw_perf_log_user_uac, is_preview_active, set_preview_active, snapshot, sync};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_fps_metrics_calculates_fps_frametime_and_low_1pct() {
        let mut ts = Vec::new();
        let mut cur = 0u64;
        for i in 0..101 {
            ts.push(cur);
            cur += if i == 50 { 40_000 } else { 10_000 }; // 100Hz with one 40ms spike
        }
        let (fps, ms, low) = compute_fps_metrics(&ts);
        assert!(fps > 95.0 && fps < 99.0, "fps={fps}");
        assert!(ms > 10.0 && ms < 11.0, "ms={ms}");
        assert!(low > 24.0 && low < 26.0, "low={low}");
    }

    #[test]
    fn compute_fps_metrics_handles_empty_or_single_sample() {
        assert_eq!(compute_fps_metrics(&[]), (0.0, 0.0, 0.0));
        assert_eq!(compute_fps_metrics(&[1000]), (0.0, 0.0, 0.0));
    }

    #[test]
    fn overlay_origin_respects_all_four_corners() {
        let b = Bounds { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(overlay_origin(b, 200, 32, 0, 1.0), (14, 14));
        assert_eq!(overlay_origin(b, 200, 32, 1, 1.0), (1706, 14));
        assert_eq!(overlay_origin(b, 200, 32, 2, 1.0), (860, 14));
        assert_eq!(overlay_origin(b, 200, 32, 3, 1.0), (14, 1034));
    }
}
