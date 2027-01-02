//! 高性能低延迟远程屏幕帧流捕获模块。
//!
//! 设计参考：
//! - `rhinostream/win_desktop_duplication`: DXGI Desktop Duplication GPU 纹理直采 + 脏帧跳过
//! - `NiiightmareXD/windows-capture`: 独立抓屏生命周期与 RAII `ReleaseFrame()` 保证
//! - `nchapman/tether`: 复用缓冲区定点数缩放 + 持久帧流推送
//!
//! 全部使用 `Cargo.toml` 已启用的 `windows` 特性（DXGI / D3D11 / GDI）与 `image`，零新增依赖。

use std::sync::atomic::{AtomicUsize, Ordering};

pub const MAX_STREAMS: usize = 2;

static ACTIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);

pub fn active_stream_count() -> usize {
    ACTIVE_STREAMS.load(Ordering::Acquire)
}

pub fn is_stream_active() -> bool {
    active_stream_count() > 0
}

/// 将远程投屏编码线程优先级降低一档，防止抢占主 UI / 渲染线程。
pub fn lower_current_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// RAII 流计数守卫：确保任何断开、错误或 panic 都立即递减计数并允许资源回收恢复。
pub struct StreamGuard(());

impl StreamGuard {
    pub fn try_acquire() -> Option<Self> {
        let mut cur = ACTIVE_STREAMS.load(Ordering::Acquire);
        loop {
            if cur >= MAX_STREAMS {
                return None;
            }
            match ACTIVE_STREAMS.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self(())),
                Err(next) => cur = next,
            }
        }
    }
}

/// 显示器元数据（主显示器固定在 index 0）。
#[derive(Clone, Debug, serde::Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub primary: bool,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        if ACTIVE_STREAMS.fetch_sub(1, Ordering::AcqRel) == 1 {
            set_privacy_curtain(false);
        }
    }
}

/// 捕获结果：新帧字节长度 / 桌面未变化 / 需回退到 GDI。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureOutcome {
    Frame(usize),
    Unchanged,
    FallbackNeeded,
}

/// 计算等比缩放后的偶数宽高（最小 2×2）。
pub(crate) fn compute_scaled_size(src_w: u32, src_h: u32, max_w: u32) -> (u32, u32) {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let target_w = if sw > max_w { max_w.max(2) } else { sw };
    let target_h = ((u64::from(sh) * u64::from(target_w)) / u64::from(sw)).max(2) as u32;
    let ew = (target_w & !1).max(2);
    let eh = (target_h & !1).max(2);
    (ew, eh)
}

/// 将 BGRA 源缓冲（支持任意行跨度 `src_pitch`）高速定点数下采样并交换通道写入复用的 RGB 缓冲。
///
/// 缩小时采用 2×2 盒滤波抗锯齿，无缩小或接近 1:1 时直接单点采样，零额外堆分配。
pub(crate) fn bgra_downscale_to_rgb(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    src_pitch: usize,
    dst_w: u32,
    dst_h: u32,
    out_rgb: &mut Vec<u8>,
) {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let need = dw.saturating_mul(dh).saturating_mul(3);
    if out_rgb.len() != need {
        out_rgb.resize(need, 0);
    }
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src_pitch < sw * 4 {
        return;
    }
    let min_src_len = src_pitch.saturating_mul(sh.saturating_sub(1)).saturating_add(sw * 4);
    if bgra.len() < min_src_len {
        return;
    }

    let box_filter = sw > dw && sh > dh;
    for y in 0..dh {
        let sy0 = (y * sh) / dh;
        let row0 = sy0 * src_pitch;
        let out_row = y * dw * 3;
        if box_filter {
            let sy1 = (((y * sh) / dh) + ((sh / dh).max(1) / 2)).min(sh - 1);
            let row1 = sy1 * src_pitch;
            let step_x_half = ((sw / dw).max(1) / 2).max(1);
            for x in 0..dw {
                let sx0 = (x * sw) / dw;
                let sx1 = (sx0 + step_x_half).min(sw - 1);
                let i00 = row0 + sx0 * 4;
                let i10 = row0 + sx1 * 4;
                let i01 = row1 + sx0 * 4;
                let i11 = row1 + sx1 * 4;
                let b = (u16::from(bgra[i00])
                    + u16::from(bgra[i10])
                    + u16::from(bgra[i01])
                    + u16::from(bgra[i11]))
                    >> 2;
                let g = (u16::from(bgra[i00 + 1])
                    + u16::from(bgra[i10 + 1])
                    + u16::from(bgra[i01 + 1])
                    + u16::from(bgra[i11 + 1]))
                    >> 2;
                let r = (u16::from(bgra[i00 + 2])
                    + u16::from(bgra[i10 + 2])
                    + u16::from(bgra[i01 + 2])
                    + u16::from(bgra[i11 + 2]))
                    >> 2;
                let di = out_row + x * 3;
                out_rgb[di] = r as u8;
                out_rgb[di + 1] = g as u8;
                out_rgb[di + 2] = b as u8;
            }
        } else {
            for x in 0..dw {
                let sx = (x * sw) / dw;
                let si = row0 + sx * 4;
                let di = out_row + x * 3;
                out_rgb[di] = bgra[si + 2];
                out_rgb[di + 1] = bgra[si + 1];
                out_rgb[di + 2] = bgra[si];
            }
        }
    }
}

/// 将 BGRA 源缓冲（任意行跨度）高速定点数下采样并转换为 NV12（Y 平面 + 交错 UV 平面，偶数宽高）。
/// 采用 BT.601 limited-range 整数公式，2×2 块均值计算 U/V，零浮点、复用目标缓冲。
pub(crate) fn bgra_to_nv12(
    bgra: &[u8],
    src_w: u32,
    src_h: u32,
    src_pitch: usize,
    dst_w: u32,
    dst_h: u32,
    out_nv12: &mut Vec<u8>,
) {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = (dst_w as usize) & !1;
    let dh = (dst_h as usize) & !1;
    let y_size = dw.saturating_mul(dh);
    let need = y_size.saturating_add(y_size / 2);
    if out_nv12.len() != need {
        out_nv12.resize(need, 128);
    }
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src_pitch < sw * 4 {
        return;
    }
    let min_src_len = src_pitch.saturating_mul(sh.saturating_sub(1)).saturating_add(sw * 4);
    if bgra.len() < min_src_len {
        return;
    }
    let (y_plane, uv_plane) = out_nv12.split_at_mut(y_size);
    let same_size = sw == dw && sh == dh;
    let row_bytes = sw * 4;
    // 预计算水平采样字节偏移（消除内层循环除法），并将 DXGI 写合并显存按整行顺序拷入本地 L1 缓存后再做色彩转换。
    let x_offsets: Vec<(usize, usize)> = (0..dw)
        .step_by(2)
        .map(|x| {
            let sx0 = if same_size { x } else { (x * sw) / dw };
            let sx1 = if same_size { (x + 1).min(sw - 1) } else { ((x + 1) * sw) / dw };
            (sx0 * 4, sx1 * 4)
        })
        .collect();
    let mut row0_buf = vec![0u8; row_bytes];
    let mut row1_buf = vec![0u8; row_bytes];

    for y in (0..dh).step_by(2) {
        let sy0 = if same_size { y } else { (y * sh) / dh };
        let sy1 = if same_size { (y + 1).min(sh - 1) } else { ((y + 1) * sh) / dh };
        let s0 = sy0 * src_pitch;
        row0_buf.copy_from_slice(&bgra[s0..s0 + row_bytes]);
        let r1: &[u8] = if sy1 == sy0 {
            &row0_buf
        } else {
            let s1 = sy1 * src_pitch;
            row1_buf.copy_from_slice(&bgra[s1..s1 + row_bytes]);
            &row1_buf
        };
        let r0: &[u8] = &row0_buf;
        let y_row0 = y * dw;
        let y_row1 = (y + 1) * dw;
        let uv_row = (y / 2) * dw;

        for (pair_i, &(p0, p1)) in x_offsets.iter().enumerate() {
            let x = pair_i * 2;
            let (b00, g00, r00) = (i32::from(r0[p0]), i32::from(r0[p0 + 1]), i32::from(r0[p0 + 2]));
            let (b10, g10, r10) = (i32::from(r0[p1]), i32::from(r0[p1 + 1]), i32::from(r0[p1 + 2]));
            let (b01, g01, r01) = (i32::from(r1[p0]), i32::from(r1[p0 + 1]), i32::from(r1[p0 + 2]));
            let (b11, g11, r11) = (i32::from(r1[p1]), i32::from(r1[p1 + 1]), i32::from(r1[p1 + 2]));

            y_plane[y_row0 + x] = (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y_row0 + x + 1] = (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y_row1 + x] = (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y_row1 + x + 1] = (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16).clamp(16, 235) as u8;

            let r = (r00 + r10 + r01 + r11) >> 2;
            let g = (g00 + g10 + g01 + g11) >> 2;
            let b = (b00 + b10 + b01 + b11) >> 2;
            uv_plane[uv_row + x] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
            uv_plane[uv_row + x + 1] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
        }
    }
}

/// 标准 14×20 Windows 箭头光标掩码（热点位于 `(0, 0)`：`B` 黑边、`W` 白芯、`.` 透明）。
const CURSOR_ARROW_W: usize = 14;
const CURSOR_ARROW_H: usize = 20;
const CURSOR_ARROW_MASK: [&[u8; CURSOR_ARROW_W]; CURSOR_ARROW_H] = [
    b"B.............",
    b"BB............",
    b"BWB...........",
    b"BWWB..........",
    b"BWWWB.........",
    b"BWWWWB........",
    b"BWWWWWB.......",
    b"BWWWWWWB......",
    b"BWWWWWWWB.....",
    b"BWWWWWWWWB....",
    b"BWWWWWWWWWB...",
    b"BWWWWWWWWWWB..",
    b"BWWWWWWWWWWWB.",
    b"BWWWWWWBBBBBB.",
    b"BWWBWWB.......",
    b"BWB.BWWB......",
    b"BB..BWWB......",
    b"B....BWWB.....",
    b".....BWWB.....",
    b"......BB......",
];

/// 在 RGB24 帧上叠加真实系统指针位置对应的箭头光标（边界安全）。
pub(crate) fn composite_cursor_rgb(rgb: &mut [u8], w: u32, h: u32, cx: i32, cy: i32) {
    let wi = w as i32;
    let hi = h as i32;
    let wu = w as usize;
    if wi <= 0 || hi <= 0 || rgb.len() < wu.saturating_mul(h as usize).saturating_mul(3) {
        return;
    }
    for (ry, row) in CURSOR_ARROW_MASK.iter().enumerate() {
        let py = cy + ry as i32;
        if py < 0 || py >= hi {
            continue;
        }
        let row_off = (py as usize) * wu * 3;
        for (rx, &ch) in row.iter().enumerate() {
            if ch == b'.' {
                continue;
            }
            let px = cx + rx as i32;
            if px < 0 || px >= wi {
                continue;
            }
            let idx = row_off + (px as usize) * 3;
            if ch == b'B' {
                rgb[idx] = 16;
                rgb[idx + 1] = 16;
                rgb[idx + 2] = 16;
            } else {
                rgb[idx] = 255;
                rgb[idx + 1] = 255;
                rgb[idx + 2] = 255;
            }
        }
    }
}

/// 在 NV12 帧（Y 平面 + 交错 UV 平面）上叠加箭头光标（边界安全，中性色度）。
pub(crate) fn composite_cursor_nv12(nv12: &mut [u8], w: u32, h: u32, cx: i32, cy: i32) {
    let dw = (w as usize) & !1;
    let dh = (h as usize) & !1;
    let y_size = dw.saturating_mul(dh);
    if dw == 0 || dh == 0 || nv12.len() < y_size.saturating_add(y_size / 2) {
        return;
    }
    let wi = dw as i32;
    let hi = dh as i32;
    let (y_plane, uv_plane) = nv12.split_at_mut(y_size);
    for (ry, row) in CURSOR_ARROW_MASK.iter().enumerate() {
        let py = cy + ry as i32;
        if py < 0 || py >= hi {
            continue;
        }
        let pyu = py as usize;
        let y_row = pyu * dw;
        let uv_row = (pyu / 2) * dw;
        for (rx, &ch) in row.iter().enumerate() {
            if ch == b'.' {
                continue;
            }
            let px = cx + rx as i32;
            if px < 0 || px >= wi {
                continue;
            }
            let pxu = px as usize;
            y_plane[y_row + pxu] = if ch == b'B' { 24 } else { 235 };
            let uv_x = pxu & !1;
            uv_plane[uv_row + uv_x] = 128;
            uv_plane[uv_row + uv_x + 1] = 128;
        }
    }
}

/// 快速扫描 Annex-B H.264 码流判断是否为 IDR/SPS 关键帧。
#[allow(dead_code)]
fn annex_b_has_keyframe(data: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 4 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            let nal_pos = if data[i + 2] == 1 {
                Some(i + 3)
            } else if i + 5 < data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                Some(i + 4)
            } else {
                None
            };
            if let Some(pos) = nal_pos {
                let nt = data[pos] & 0x1F;
                if nt == 5 || nt == 7 {
                    return true;
                }
                i = pos + 1;
                continue;
            }
        }
        i += 1;
    }
    false
}

/// 快速抽样哈希（用于 GDI 回退模式下跳过完全静止的帧）。
#[allow(dead_code)]
fn sampled_hash(rgb: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let step = (rgb.len() / 2048).max(3);
    let mut i = 0usize;
    while i < rgb.len() {
        h ^= u64::from(rgb[i]);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        i += step;
    }
    h ^ (rgb.len() as u64)
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use windows::core::{Interface, Result as WinResult, VARIANT};
    use windows::Win32::Foundation::{COLORREF, E_FAIL, HMODULE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_MODE_ROTATION_IDENTITY, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutput6,
        IDXGIOutputDuplication, IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_FOUND,
        DXGI_ERROR_UNSUPPORTED, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    };
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC, DeleteObject,
        DrawTextW, EndPaint, FillRect, GdiFlush, GetDC, ReleaseDC, SelectObject, SetBkMode,
        SetStretchBltMode, SetTextColor, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        COLORONCOLOR, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HDC, HGDIOBJ,
        PAINTSTRUCT, SRCCOPY, TRANSPARENT,
    };
    use windows::Win32::Media::MediaFoundation::{
        eAVEncCommonRateControlMode_LowDelayVBR, eAVEncH264VProfile_Main, ICodecAPI, IMFActivate,
        IMFMediaEventGenerator, IMFMediaType, IMFSample, IMFShutdown, IMFTransform,
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video,
        MFSampleExtension_CleanPoint, MFShutdown, MFStartup, MFTEnumEx, MFVideoFormat_H264,
        MFVideoFormat_NV12, MFVideoInterlace_Progressive, CODECAPI_AVEncCommonMeanBitRate,
        CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVGOPSize,
        CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, METransformHaveOutput,
        METransformNeedInput, MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT,
        MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT,
        MFT_FRIENDLY_NAME_Attribute, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_END_OF_STREAM, MFT_MESSAGE_NOTIFY_END_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFSTARTUP_NOSOCKET,
        MF_EVENT_FLAG_NO_WAIT, MF_E_NO_EVENTS_AVAILABLE, MF_E_TRANSFORM_NEED_MORE_INPUT,
        MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE,
        MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorInfo,
        GetCursorPos, GetMessageW, GetSystemMetrics, PostMessageW, PostQuitMessage, RegisterClassW,
        SetLayeredWindowAttributes, SetWindowDisplayAffinity, ShowWindow, TranslateMessage,
        CS_HREDRAW, CS_VREDRAW, CURSORINFO, CURSOR_SHOWING, LWA_ALPHA, MSG, SM_CXSCREEN,
        SM_CXVIRTUALSCREEN, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WM_CLOSE, WM_DESTROY, WM_PAINT, WNDCLASSW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP,
    };

    /// 读取当前系统光标在目标显示器缩放画面中的坐标（隐藏或不在该显示器时返回 `None`）。
    fn current_cursor_in_monitor(
        mon_left: i32,
        mon_top: i32,
        mon_w: u32,
        mon_h: u32,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<(i32, i32)> {
        if mon_w == 0 || mon_h == 0 || dst_w == 0 || dst_h == 0 {
            return None;
        }
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        let pt = if unsafe { GetCursorInfo(&mut ci) }.is_ok() {
            if (ci.flags.0 & CURSOR_SHOWING.0) == 0 {
                return None;
            }
            ci.ptScreenPos
        } else {
            let mut p = POINT::default();
            unsafe { GetCursorPos(&mut p).ok()? };
            p
        };
        let rel_x = pt.x - mon_left;
        let rel_y = pt.y - mon_top;
        if rel_x < 0 || rel_y < 0 || rel_x >= mon_w as i32 || rel_y >= mon_h as i32 {
            return None;
        }
        let dx = ((i64::from(rel_x) * i64::from(dst_w)) / i64::from(mon_w)) as i32;
        let dy = ((i64::from(rel_y) * i64::from(dst_h)) / i64::from(mon_h)) as i32;
        Some((dx, dy))
    }
    use std::sync::atomic::{AtomicBool, AtomicIsize};

    static PRIVACY_ACTIVE: AtomicBool = AtomicBool::new(false);
    static PRIVACY_HWND: AtomicIsize = AtomicIsize::new(0);

    pub fn enumerate_monitors() -> Vec<MonitorInfo> {
        let mut raw: Vec<(bool, i32, i32, u32, u32, String)> = Vec::new();
        if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() } {
            for ai in 0.. {
                let adapter = match unsafe { factory.EnumAdapters1(ai) } {
                    Ok(a) => a,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(_) => break,
                };
                for oi in 0.. {
                    let output = match unsafe { adapter.EnumOutputs(oi) } {
                        Ok(o) => o,
                        Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                        Err(_) => break,
                    };
                    let Ok(desc) = (unsafe { output.GetDesc() }) else {
                        continue;
                    };
                    if !desc.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    let left = desc.DesktopCoordinates.left;
                    let top = desc.DesktopCoordinates.top;
                    let w = (desc.DesktopCoordinates.right - left).max(0) as u32;
                    let h = (desc.DesktopCoordinates.bottom - top).max(0) as u32;
                    if w == 0 || h == 0 {
                        continue;
                    }
                    let primary = left == 0 && top == 0;
                    let name_len = desc.DeviceName.iter().position(|&c| c == 0).unwrap_or(desc.DeviceName.len());
                    let dev_name = String::from_utf16_lossy(&desc.DeviceName[..name_len]).trim().to_owned();
                    raw.push((primary, left, top, w, h, dev_name));
                }
            }
        }
        raw.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        if raw.is_empty() {
            let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
            if sw > 0 && sh > 0 {
                raw.push((true, 0, 0, sw as u32, sh as u32, "主显示器".to_owned()));
            }
        }
        raw.into_iter()
            .enumerate()
            .map(|(index, (primary, left, top, width, height, dev))| {
                let label = if primary {
                    format!("主屏 ({width}×{height})")
                } else {
                    let clean = dev.rsplit('\\').next().unwrap_or(&dev);
                    format!("副屏 {} · {} ({width}×{height})", index + 1, if clean.is_empty() { "DISPLAY" } else { clean })
                };
                MonitorInfo {
                    index,
                    name: label,
                    width,
                    height,
                    left,
                    top,
                    primary,
                }
            })
            .collect()
    }

    unsafe extern "system" fn privacy_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(COLORREF(0));
                FillRect(hdc, &ps.rcPaint, brush);
                let _ = DeleteObject(brush);
                let _ = SetBkMode(hdc, TRANSPARENT);
                let _ = SetTextColor(hdc, COLORREF(0x004A_4A4A));
                let mut text: Vec<u16> = "灵屿隐私控屏保护中 · 断开控屏自动恢复\0".encode_utf16().collect();
                let tlen = text.len() - 1;
                let _ = DrawTextW(
                    hdc,
                    &mut text[..tlen],
                    &mut ps.rcPaint,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PRIVACY_HWND.store(0, Ordering::Release);
                PRIVACY_ACTIVE.store(false, Ordering::Release);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn is_privacy_curtain_active() -> bool {
        PRIVACY_ACTIVE.load(Ordering::Acquire)
    }

    pub fn set_privacy_curtain(enabled: bool) -> bool {
        if cfg!(test) {
            PRIVACY_ACTIVE.store(enabled, Ordering::Release);
            return enabled;
        }
        if !enabled {
            let raw = PRIVACY_HWND.load(Ordering::Acquire);
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(HWND(raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            PRIVACY_ACTIVE.store(false, Ordering::Release);
            return false;
        }
        if PRIVACY_ACTIVE.load(Ordering::Acquire) && PRIVACY_HWND.load(Ordering::Acquire) != 0 {
            return true;
        }
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let _ = std::thread::Builder::new()
            .name("auralsle-privacy-curtain".into())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let cls: Vec<u16> = "AuraIslePrivacyCurtain\0".encode_utf16().collect();
                let wc = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(privacy_wnd_proc),
                    hInstance: hinst.into(),
                    lpszClassName: windows::core::PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(GetSystemMetrics(SM_CXSCREEN)).max(320);
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(GetSystemMetrics(SM_CYSCREEN)).max(240);
                let title: Vec<u16> = "AuraIslePrivacy\0".encode_utf16().collect();
                let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
                let hwnd = match CreateWindowExW(
                    ex,
                    windows::core::PCWSTR(cls.as_ptr()),
                    windows::core::PCWSTR(title.as_ptr()),
                    WS_POPUP,
                    vx,
                    vy,
                    vw,
                    vh,
                    None,
                    None,
                    hinst,
                    None,
                ) {
                    Ok(h) => h,
                    Err(_) => {
                        let _ = tx.send(false);
                        return;
                    }
                };
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_err() {
                    let _ = DestroyWindow(hwnd);
                    let _ = tx.send(false);
                    return;
                }
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                PRIVACY_HWND.store(hwnd.0 as isize, Ordering::Release);
                PRIVACY_ACTIVE.store(true, Ordering::Release);
                let _ = tx.send(true);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                PRIVACY_HWND.store(0, Ordering::Release);
                PRIVACY_ACTIVE.store(false, Ordering::Release);
            });
        rx.recv_timeout(std::time::Duration::from_millis(800)).unwrap_or(false)
    }

    struct MfGuard;
    impl MfGuard {
        fn start() -> WinResult<Self> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)?;
            }
            Ok(Self)
        }
    }
    impl Drop for MfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    pub struct MfH264Encoder {
        // 严格按 COM 依赖逆序声明：Drop 先关闭 MFT/Activate，最后才触发 _mf (MFShutdown)。
        mft: Option<IMFTransform>,
        event_gen: Option<IMFMediaEventGenerator>,
        codec_api: Option<ICodecAPI>,
        activate: Option<IMFActivate>,
        provides_samples: bool,
        out_buf_size: u32,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        frame_idx: i64,
        frame_dur_hns: i64,
        pending_need_input: u32,
        _mf: MfGuard,
    }

    impl Drop for MfH264Encoder {
        fn drop(&mut self) {
            unsafe {
                if let Some(mft) = self.mft.take() {
                    let _ = mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
                    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
                    if let Ok(sd) = mft.cast::<IMFShutdown>() {
                        let _ = sd.Shutdown();
                    }
                    drop(mft);
                }
                self.event_gen = None;
                self.codec_api = None;
                if let Some(act) = self.activate.take() {
                    let _ = act.ShutdownObject();
                }
            }
        }
    }

    impl MfH264Encoder {
        fn enum_mfts(flags: windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG) -> std::result::Result<Vec<IMFActivate>, String> {
            let in_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };
            let out_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            unsafe {
                MFTEnumEx(
                    MFT_CATEGORY_VIDEO_ENCODER,
                    flags,
                    Some(&in_info),
                    Some(&out_info),
                    &mut activates,
                    &mut count,
                )
                .map_err(|e| format!("枚举 H.264 编码器失败：{e}"))?;
            }
            if activates.is_null() || count == 0 {
                return Ok(Vec::new());
            }
            let mut list: Vec<IMFActivate> = Vec::with_capacity(count as usize);
            unsafe {
                for i in 0..count as usize {
                    if let Some(a) = std::ptr::read(activates.add(i)) {
                        list.push(a);
                    }
                }
                CoTaskMemFree(Some(activates as *const _));
            }
            Ok(list)
        }

        fn mft_name(act: &IMFActivate) -> String {
            unsafe {
                let mut pw: windows::core::PWSTR = windows::core::PWSTR::null();
                let mut len = 0u32;
                if act.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut pw, &mut len).is_ok() && !pw.is_null() {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as *const _));
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
            "H264-MFT".to_owned()
        }

        pub fn new(width: u32, height: u32, fps: u32, bitrate: u32) -> std::result::Result<Self, String> {
            let mf = MfGuard::start().map_err(|e| format!("MFStartup 失败：{e}"))?;
            let passes = [
                MFT_ENUM_FLAG_HARDWARE
                    | MFT_ENUM_FLAG_SYNCMFT
                    | MFT_ENUM_FLAG_ASYNCMFT
                    | MFT_ENUM_FLAG_SORTANDFILTER,
                MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            ];
            let mut last_err = "未找到可用的 H.264 MediaFoundation 编码器".to_owned();
            let probe_nv12 = if cfg!(test) {
                Vec::new()
            } else {
                vec![0x80u8; (width as usize).saturating_mul(height as usize).saturating_mul(3) / 2]
            };
            let mut probe_out = Vec::with_capacity(64 * 1024);

            for (pass_idx, flags) in passes.into_iter().enumerate() {
                let list = match Self::enum_mfts(flags) {
                    Ok(v) if !v.is_empty() => v,
                    Ok(_) => continue,
                    Err(e) => {
                        last_err = e;
                        continue;
                    }
                };
                for (i, act) in list.into_iter().enumerate() {
                    let name = Self::mft_name(&act);
                    match Self::try_activate(act, width, height, fps, bitrate) {
                        Ok((mft, event_gen, codec_api, act, provides_samples, out_buf_size)) => {
                            let mut enc = Self {
                                mft: Some(mft),
                                event_gen,
                                codec_api,
                                activate: Some(act),
                                provides_samples,
                                out_buf_size,
                                width,
                                height,
                                fps,
                                bitrate,
                                frame_idx: 0,
                                frame_dur_hns: (10_000_000_i64 / i64::from(fps.max(1))).max(1),
                                pending_need_input: 0,
                                _mf: MfGuard::start().unwrap_or(MfGuard),
                            };
                            if !cfg!(test) {
                                let mut probe_ok = false;
                                for _ in 0..3 {
                                    match enc.encode_nv12(&probe_nv12, true, &mut probe_out) {
                                        Ok((true, _)) if !probe_out.is_empty() => {
                                            probe_ok = true;
                                            break;
                                        }
                                        Ok((false, _)) => continue,
                                        Err(e) => {
                                            last_err = format!("{name} 探针失败：{e}");
                                            crate::lan_share::audio_sync::diag_log(format!("H264_SKIP pass={pass_idx} idx={i} name={name} err={e}"));
                                            break;
                                        }
                                        _ => {}
                                    }
                                }
                                if !probe_ok {
                                    drop(enc);
                                    continue;
                                }
                                enc.frame_idx = 0;
                            }
                            crate::lan_share::audio_sync::diag_log(format!("H264_OK pass={pass_idx} idx={i} name={name} {width}x{height}@{fps}"));
                            drop(mf);
                            return Ok(enc);
                        }
                        Err(e) => {
                            crate::lan_share::audio_sync::diag_log(format!("H264_INIT_FAIL pass={pass_idx} idx={i} name={name} err={e}"));
                            last_err = e;
                        }
                    }
                }
            }
            drop(mf);
            Err(last_err)
        }

        fn try_activate(
            act: IMFActivate,
            w: u32,
            h: u32,
            fps: u32,
            bitrate: u32,
        ) -> std::result::Result<(IMFTransform, Option<IMFMediaEventGenerator>, Option<ICodecAPI>, IMFActivate, bool, u32), String> {
            unsafe {
                let mft: IMFTransform = act
                    .ActivateObject()
                    .map_err(|e| format!("激活 MFT 失败：{e}"))?;
                let init_res = (|| -> std::result::Result<(Option<IMFMediaEventGenerator>, Option<ICodecAPI>, bool, u32), String> {
                    let mut event_gen: Option<IMFMediaEventGenerator> = None;
                    if let Ok(attrs) = mft.GetAttributes() {
                        if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                            attrs
                                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                                .map_err(|e| format!("解锁异步 MFT 失败：{e}"))?;
                            event_gen = mft.cast::<IMFMediaEventGenerator>().ok();
                        }
                    }
                    let out_type: IMFMediaType =
                        MFCreateMediaType().map_err(|e| format!("创建输出类型失败：{e}"))?;
                    out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.to_string())?;
                    out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| e.to_string())?;
                    out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(|e| e.to_string())?;
                    out_type.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h)).map_err(|e| e.to_string())?;
                    out_type.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1).map_err(|e| e.to_string())?;
                    out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(|e| e.to_string())?;
                    let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32);
                    mft.SetOutputType(0, &out_type, 0)
                        .map_err(|e| format!("SetOutputType 失败：{e}"))?;

                    let in_type: IMFMediaType =
                        MFCreateMediaType().map_err(|e| format!("创建输入类型失败：{e}"))?;
                    in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.to_string())?;
                    in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(|e| e.to_string())?;
                    in_type.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h)).map_err(|e| e.to_string())?;
                    in_type.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1).map_err(|e| e.to_string())?;
                    in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(|e| e.to_string())?;
                    mft.SetInputType(0, &in_type, 0)
                        .map_err(|e| format!("SetInputType 失败：{e}"))?;

                    let codec_api = mft.cast::<ICodecAPI>().ok();
                    if let Some(ref api) = codec_api {
                        let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                        let _ = api.SetValue(
                            &CODECAPI_AVEncCommonRateControlMode,
                            &VARIANT::from(eAVEncCommonRateControlMode_LowDelayVBR.0 as u32),
                        );
                        let _ = api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate));
                        let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps.saturating_mul(2).max(30)));
                    }
                    let out_info = mft
                        .GetOutputStreamInfo(0)
                        .map_err(|e| format!("GetOutputStreamInfo 失败：{e}"))?;
                    let provides = (out_info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;
                    let buf_size = out_info.cbSize.max(512 * 1024);

                    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
                    Ok((event_gen, codec_api, provides, buf_size))
                })();
                match init_res {
                    Ok((event_gen, codec_api, provides, buf_size)) => {
                        Ok((mft, event_gen, codec_api, act, provides, buf_size))
                    }
                    Err(e) => {
                        if let Ok(sd) = mft.cast::<IMFShutdown>() {
                            let _ = sd.Shutdown();
                        }
                        drop(mft);
                        let _ = act.ShutdownObject();
                        Err(e)
                    }
                }
            }
        }

        fn matches(&self, w: u32, h: u32, fps: u32, bitrate: u32) -> bool {
            self.width == w && self.height == h && self.fps == fps && self.bitrate == bitrate
        }

        pub fn encode_nv12(
            &mut self,
            nv12: &[u8],
            force_keyframe: bool,
            out_nal: &mut Vec<u8>,
        ) -> std::result::Result<(bool, bool), String> {
            out_nal.clear();
            unsafe {
                if force_keyframe {
                    if let Some(ref api) = self.codec_api {
                        let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                    }
                }
                let sample: IMFSample =
                    MFCreateSample().map_err(|e| format!("MFCreateSample 失败：{e}"))?;
                let mem = MFCreateMemoryBuffer(nv12.len() as u32)
                    .map_err(|e| format!("MFCreateMemoryBuffer 失败：{e}"))?;
                let mut dst_ptr: *mut u8 = std::ptr::null_mut();
                mem.Lock(&mut dst_ptr, None, None)
                    .map_err(|e| format!("Lock 输入缓冲失败：{e}"))?;
                std::ptr::copy_nonoverlapping(nv12.as_ptr(), dst_ptr, nv12.len());
                let _ = mem.Unlock();
                mem.SetCurrentLength(nv12.len() as u32)
                    .map_err(|e| format!("SetCurrentLength 失败：{e}"))?;
                sample.AddBuffer(&mem).map_err(|e| format!("AddBuffer 失败：{e}"))?;
                let pts = self.frame_idx * self.frame_dur_hns;
                self.frame_idx += 1;
                let _ = sample.SetSampleTime(pts);
                let _ = sample.SetSampleDuration(self.frame_dur_hns);

                let mut is_key = false;
                let mft = self.mft.as_ref().ok_or_else(|| "MFT 已释放".to_owned())?.clone();
                if let Some(ev_gen) = self.event_gen.clone() {
                    // 异步 MFT 非阻塞事件轮询（带 45ms 超时上限，避免客户端断开后卡死在 GetEvent）
                    let mut input_sent = false;
                    let mut got_output = false;
                    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(45);
                    while std::time::Instant::now() < deadline {
                        if !input_sent && self.pending_need_input > 0 {
                            self.pending_need_input -= 1;
                            if let Err(e) = mft.ProcessInput(0, &sample, 0) {
                                return Err(format!("异步 ProcessInput 失败：{e}"));
                            }
                            input_sent = true;
                            if got_output {
                                break;
                            }
                        }
                        let ev = match ev_gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                            Ok(e) => e,
                            Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                continue;
                            }
                            Err(e) => return Err(format!("GetEvent 失败：{e}")),
                        };
                        let ty = ev.GetType().map_err(|e| format!("ev.GetType 失败：{e}"))?;
                        if ty == METransformNeedInput.0 as u32 {
                            if !input_sent {
                                if let Err(e) = mft.ProcessInput(0, &sample, 0) {
                                    return Err(format!("异步 ProcessInput 失败：{e}"));
                                }
                                input_sent = true;
                            } else {
                                self.pending_need_input = self.pending_need_input.saturating_add(1);
                                if got_output {
                                    break;
                                }
                            }
                        } else if ty == METransformHaveOutput.0 as u32 {
                            let (ok, k) = self.drain_one_output(out_nal)?;
                            if ok {
                                got_output = true;
                                is_key |= k;
                                if input_sent {
                                    break;
                                }
                            }
                        }
                    }
                    Ok((got_output, is_key))
                } else {
                    // 同步 MFT 直接输入 + 循环读取输出
                    mft.ProcessInput(0, &sample, 0)
                        .map_err(|e| format!("ProcessInput 失败：{e}"))?;
                    let mut got_output = false;
                    for _ in 0..4 {
                        match self.drain_one_output(out_nal) {
                            Ok((true, k)) => {
                                got_output = true;
                                is_key |= k;
                                break;
                            }
                            Ok((false, _)) => break,
                            Err(e) => return Err(e),
                        }
                    }
                    Ok((got_output, is_key))
                }
            }
        }

        unsafe fn drain_one_output(&mut self, out_nal: &mut Vec<u8>) -> std::result::Result<(bool, bool), String> {
            for attempt in 0..2 {
                let alloc_sample = if self.provides_samples {
                    None
                } else {
                    let s = MFCreateSample().map_err(|e| format!("创建输出 Sample 失败：{e}"))?;
                    let mb = MFCreateMemoryBuffer(self.out_buf_size)
                        .map_err(|e| format!("创建输出 Buffer 失败：{e}"))?;
                    s.AddBuffer(&mb).map_err(|e| format!("输出 AddBuffer 失败：{e}"))?;
                    Some(s)
                };
                let mut out_data = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: core::mem::ManuallyDrop::new(alloc_sample),
                    dwStatus: 0,
                    pEvents: core::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let mft = self.mft.as_ref().ok_or_else(|| "MFT 已释放".to_owned())?;
                let res = mft.ProcessOutput(0, &mut out_data, &mut status);
                let sample_opt = core::mem::ManuallyDrop::into_inner(
                    core::ptr::read(&out_data[0].pSample),
                );
                let _events_opt = core::mem::ManuallyDrop::into_inner(
                    core::ptr::read(&out_data[0].pEvents),
                );
                match res {
                    Ok(()) => {
                        let Some(s) = sample_opt else {
                            return Ok((false, false));
                        };
                        let mut is_key = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                        let buf = s
                            .ConvertToContiguousBuffer()
                            .map_err(|e| format!("ConvertToContiguousBuffer 失败：{e}"))?;
                        let mut ptr_out: *mut u8 = std::ptr::null_mut();
                        let mut cur_len = 0u32;
                        buf.Lock(&mut ptr_out, None, Some(&mut cur_len))
                            .map_err(|e| format!("Lock 输出缓冲失败：{e}"))?;
                        if !ptr_out.is_null() && cur_len > 0 {
                            let slice = std::slice::from_raw_parts(ptr_out, cur_len as usize);
                            out_nal.extend_from_slice(slice);
                            if !is_key {
                                is_key = annex_b_has_keyframe(slice);
                            }
                        }
                        let _ = buf.Unlock();
                        return Ok((!out_nal.is_empty(), is_key));
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok((false, false)),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE && attempt == 0 => {
                        if let Ok(new_ty) = mft.GetOutputAvailableType(0, 0) {
                            let _ = mft.SetOutputType(0, &new_ty, 0);
                            if let Ok(out_info) = mft.GetOutputStreamInfo(0) {
                                self.provides_samples = (out_info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)) != 0;
                                self.out_buf_size = out_info.cbSize.max(512 * 1024);
                            }
                            continue;
                        }
                        return Ok((false, false));
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => return Ok((false, false)),
                    Err(e) => return Err(format!("ProcessOutput 失败：{e}")),
                }
            }
            Ok((false, false))
        }
    }

    fn encode_rgb_jpeg(
        rgb: &[u8],
        w: u32,
        h: u32,
        quality: u8,
        jpeg_buf: &mut Vec<u8>,
    ) -> std::result::Result<usize, String> {
        jpeg_buf.clear();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut *jpeg_buf, quality.clamp(35, 95));
        enc.encode(rgb, w, h, image::ExtendedColorType::Rgb8)
            .map_err(|e| format!("JPEG 编码失败：{e}"))?;
        Ok(jpeg_buf.len())
    }

    struct DxgiCapturer {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        dupl: IDXGIOutputDuplication,
        staging: Option<((u32, u32), ID3D11Texture2D)>,
        clean_nv12: Vec<u8>,
        clean_nv12_dims: (u32, u32),
        clean_rgb: Vec<u8>,
        clean_rgb_dims: (u32, u32),
        last_cursor: Option<(i32, i32)>,
        mon_left: i32,
        mon_top: i32,
        width: u32,
        height: u32,
        monitor_idx: usize,
        has_first_frame: bool,
        consecutive_timeouts: u32,
        rebuilt_once: bool,
    }

    impl DxgiCapturer {
        fn new() -> WinResult<Self> {
            Self::new_for_monitor(0)
        }

        fn new_for_monitor(monitor_idx: usize) -> WinResult<Self> {
            let factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>()? };
            let mut outputs: Vec<(bool, i32, i32, IDXGIAdapter1, IDXGIOutput1, u32, u32)> = Vec::new();
            for ai in 0.. {
                let adapter = match unsafe { factory.EnumAdapters1(ai) } {
                    Ok(a) => a,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e),
                };
                for oi in 0.. {
                    let output = match unsafe { adapter.EnumOutputs(oi) } {
                        Ok(o) => o,
                        Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                        Err(e) => return Err(e),
                    };
                    let desc = unsafe { output.GetDesc()? };
                    if !desc.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    let left = desc.DesktopCoordinates.left;
                    let top = desc.DesktopCoordinates.top;
                    let is_primary = left == 0 && top == 0;
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                        continue;
                    }
                    if let Ok(o6) = output.cast::<IDXGIOutput6>() {
                        if let Ok(d1) = unsafe { o6.GetDesc1() } {
                            if d1.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 {
                                continue;
                            }
                        }
                    }
                    let w = (desc.DesktopCoordinates.right - left).max(0) as u32;
                    let h = (desc.DesktopCoordinates.bottom - top).max(0) as u32;
                    if w == 0 || h == 0 {
                        continue;
                    }
                    let o1: IDXGIOutput1 = output.cast()?;
                    outputs.push((is_primary, left, top, adapter.clone(), o1, w, h));
                }
            }
            outputs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            let pick_idx = if monitor_idx < outputs.len() { monitor_idx } else { 0 };
            let Some((_, mon_left, mon_top, adapter, output, width, height)) = outputs.into_iter().nth(pick_idx) else {
                return Err(windows::core::Error::from(DXGI_ERROR_NOT_FOUND));
            };
            let mut device = None;
            let mut context = None;
            unsafe {
                D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
            }
            let device = device.ok_or(E_FAIL)?;
            let context = context.ok_or(E_FAIL)?;
            let dupl = unsafe { output.DuplicateOutput(&device)? };
            Ok(Self {
                device,
                context,
                dupl,
                staging: None,
                clean_nv12: Vec::new(),
                clean_nv12_dims: (0, 0),
                clean_rgb: Vec::new(),
                clean_rgb_dims: (0, 0),
                last_cursor: None,
                mon_left,
                mon_top,
                width,
                height,
                monitor_idx: pick_idx,
                has_first_frame: false,
                consecutive_timeouts: 0,
                rebuilt_once: false,
            })
        }

        fn ensure_staging(&mut self, w: u32, h: u32) -> WinResult<&ID3D11Texture2D> {
            let need_new = self.staging.as_ref().is_none_or(|((sw, sh), _)| *sw != w || *sh != h);
            if need_new {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut tex = None;
                unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex))? };
                self.staging = Some(((w, h), tex.ok_or(E_FAIL)?));
            }
            Ok(&self.staging.as_ref().unwrap().1)
        }

        fn acquire_raw_nv12(
            &mut self,
            max_w: u32,
            timeout_ms: u32,
            nv12_buf: &mut Vec<u8>,
        ) -> (CaptureOutcome, u32, u32) {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            let mut dims = (0u32, 0u32);
            match unsafe { self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut resource) } {
                Ok(()) => {
                    let result = (|| -> std::result::Result<CaptureOutcome, windows::core::Error> {
                        let (dw_est, dh_est) = compute_scaled_size(self.width.max(2), self.height.max(2), max_w);
                        let cur_now = current_cursor_in_monitor(
                            self.mon_left,
                            self.mon_top,
                            self.width.max(1),
                            self.height.max(1),
                            dw_est,
                            dh_est,
                        );
                        let frame_dirty = info.LastPresentTime != 0 || info.TotalMetadataBufferSize > 0;
                        let cursor_changed = cur_now != self.last_cursor;
                        if !frame_dirty && self.has_first_frame {
                            if cursor_changed && self.clean_nv12_dims == (dw_est, dh_est) && !self.clean_nv12.is_empty() {
                                dims = (dw_est, dh_est);
                                nv12_buf.clear();
                                nv12_buf.extend_from_slice(&self.clean_nv12);
                                if let Some((cx, cy)) = cur_now {
                                    composite_cursor_nv12(nv12_buf, dw_est, dh_est, cx, cy);
                                }
                                self.last_cursor = cur_now;
                                self.consecutive_timeouts = 0;
                                return Ok(CaptureOutcome::Frame(nv12_buf.len()));
                            }
                            return Ok(CaptureOutcome::Unchanged);
                        }
                        let Some(res) = resource.take() else {
                            return Ok(CaptureOutcome::Unchanged);
                        };
                        let tex: ID3D11Texture2D = res.cast()?;
                        let mut desc = D3D11_TEXTURE2D_DESC::default();
                        unsafe { tex.GetDesc(&mut desc) };
                        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || desc.Width == 0 || desc.Height == 0 {
                            return Err(windows::core::Error::from(DXGI_ERROR_UNSUPPORTED));
                        }
                        let (sw, sh) = (desc.Width, desc.Height);
                        self.width = sw;
                        self.height = sh;
                        let staging = self.ensure_staging(sw, sh)?.clone();
                        unsafe { self.context.CopyResource(&staging, &tex) };
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        unsafe {
                            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                        }
                        let (dw, dh) = compute_scaled_size(sw, sh, max_w);
                        dims = (dw, dh);
                        let pitch = mapped.RowPitch as usize;
                        if !mapped.pData.is_null() && pitch >= (sw as usize) * 4 {
                            let src_len = pitch.saturating_mul(sh as usize);
                            let slice = unsafe {
                                std::slice::from_raw_parts(mapped.pData.cast::<u8>(), src_len)
                            };
                            bgra_to_nv12(slice, sw, sh, pitch, dw, dh, &mut self.clean_nv12);
                            self.clean_nv12_dims = (dw, dh);
                        } else {
                            unsafe { self.context.Unmap(&staging, 0) };
                            return Err(windows::core::Error::from(E_FAIL));
                        }
                        unsafe { self.context.Unmap(&staging, 0) };
                        let cur_exact = current_cursor_in_monitor(self.mon_left, self.mon_top, sw, sh, dw, dh);
                        nv12_buf.clear();
                        nv12_buf.extend_from_slice(&self.clean_nv12);
                        if let Some((cx, cy)) = cur_exact {
                            composite_cursor_nv12(nv12_buf, dw, dh, cx, cy);
                        }
                        self.last_cursor = cur_exact;
                        self.has_first_frame = true;
                        self.consecutive_timeouts = 0;
                        Ok(CaptureOutcome::Frame(nv12_buf.len()))
                    })();
                    let _ = unsafe { self.dupl.ReleaseFrame() };
                    match result {
                        Ok(out) => (out, dims.0, dims.1),
                        Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST && !self.rebuilt_once => {
                            if let Ok(mut next) = Self::new_for_monitor(self.monitor_idx) {
                                next.rebuilt_once = true;
                                *self = next;
                                (CaptureOutcome::Unchanged, 0, 0)
                            } else {
                                (CaptureOutcome::FallbackNeeded, 0, 0)
                            }
                        }
                        Err(_) => (CaptureOutcome::FallbackNeeded, 0, 0),
                    }
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    self.consecutive_timeouts = self.consecutive_timeouts.saturating_add(1);
                    if !self.has_first_frame && self.consecutive_timeouts >= 4 {
                        (CaptureOutcome::FallbackNeeded, 0, 0)
                    } else if self.has_first_frame && !self.clean_nv12.is_empty() {
                        let (dw, dh) = self.clean_nv12_dims;
                        let cur_now = current_cursor_in_monitor(self.mon_left, self.mon_top, self.width.max(1), self.height.max(1), dw, dh);
                        if cur_now != self.last_cursor && (dw, dh) == compute_scaled_size(self.width.max(2), self.height.max(2), max_w) {
                            nv12_buf.clear();
                            nv12_buf.extend_from_slice(&self.clean_nv12);
                            if let Some((cx, cy)) = cur_now {
                                composite_cursor_nv12(nv12_buf, dw, dh, cx, cy);
                            }
                            self.last_cursor = cur_now;
                            (CaptureOutcome::Frame(nv12_buf.len()), dw, dh)
                        } else {
                            (CaptureOutcome::Unchanged, 0, 0)
                        }
                    } else {
                        (CaptureOutcome::Unchanged, 0, 0)
                    }
                }
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST && !self.rebuilt_once => {
                    if let Ok(mut next) = Self::new_for_monitor(self.monitor_idx) {
                        next.rebuilt_once = true;
                        *self = next;
                        (CaptureOutcome::Unchanged, 0, 0)
                    } else {
                        (CaptureOutcome::FallbackNeeded, 0, 0)
                    }
                }
                Err(_) => (CaptureOutcome::FallbackNeeded, 0, 0),
            }
        }

        fn acquire_jpeg(
            &mut self,
            max_w: u32,
            quality: u8,
            timeout_ms: u32,
            rgb_buf: &mut Vec<u8>,
            jpeg_buf: &mut Vec<u8>,
        ) -> CaptureOutcome {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            match unsafe { self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut resource) } {
                Ok(()) => {
                    // 务必保证 AcquireNextFrame 成功后一定调用 ReleaseFrame。
                    let result = (|| -> std::result::Result<CaptureOutcome, windows::core::Error> {
                        let (dw_est, dh_est) = compute_scaled_size(self.width.max(2), self.height.max(2), max_w);
                        let cur_now = current_cursor_in_monitor(
                            self.mon_left,
                            self.mon_top,
                            self.width.max(1),
                            self.height.max(1),
                            dw_est,
                            dh_est,
                        );
                        let dirty = info.LastPresentTime != 0 || info.TotalMetadataBufferSize > 0;
                        if !dirty && self.has_first_frame {
                            if cur_now != self.last_cursor && self.clean_rgb_dims == (dw_est, dh_est) && !self.clean_rgb.is_empty() {
                                rgb_buf.clear();
                                rgb_buf.extend_from_slice(&self.clean_rgb);
                                if let Some((cx, cy)) = cur_now {
                                    composite_cursor_rgb(rgb_buf, dw_est, dh_est, cx, cy);
                                }
                                if let Ok(len) = encode_rgb_jpeg(rgb_buf, dw_est, dh_est, quality, jpeg_buf) {
                                    self.last_cursor = cur_now;
                                    self.consecutive_timeouts = 0;
                                    return Ok(CaptureOutcome::Frame(len));
                                }
                            }
                            return Ok(CaptureOutcome::Unchanged);
                        }
                        let Some(res) = resource.take() else {
                            return Ok(CaptureOutcome::Unchanged);
                        };
                        let tex: ID3D11Texture2D = res.cast()?;
                        let mut desc = D3D11_TEXTURE2D_DESC::default();
                        unsafe { tex.GetDesc(&mut desc) };
                        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                            || desc.Width == 0
                            || desc.Height == 0
                        {
                            return Err(windows::core::Error::from(DXGI_ERROR_UNSUPPORTED));
                        }
                        let sw = desc.Width;
                        let sh = desc.Height;
                        self.width = sw;
                        self.height = sh;
                        let staging = self.ensure_staging(sw, sh)?.clone();
                        unsafe { self.context.CopyResource(&staging, &tex) };
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        unsafe {
                            self.context
                                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                        }
                        let (dw, dh) = compute_scaled_size(sw, sh, max_w);
                        let pitch = mapped.RowPitch as usize;
                        if !mapped.pData.is_null() && pitch >= (sw as usize) * 4 {
                            let src_len = pitch.saturating_mul(sh as usize);
                            let slice = unsafe {
                                std::slice::from_raw_parts(mapped.pData.cast::<u8>(), src_len)
                            };
                            bgra_downscale_to_rgb(slice, sw, sh, pitch, dw, dh, &mut self.clean_rgb);
                            self.clean_rgb_dims = (dw, dh);
                        } else {
                            unsafe { self.context.Unmap(&staging, 0) };
                            return Err(windows::core::Error::from(E_FAIL));
                        }
                        unsafe { self.context.Unmap(&staging, 0) };
                        let cur_exact = current_cursor_in_monitor(self.mon_left, self.mon_top, sw, sh, dw, dh);
                        rgb_buf.clear();
                        rgb_buf.extend_from_slice(&self.clean_rgb);
                        if let Some((cx, cy)) = cur_exact {
                            composite_cursor_rgb(rgb_buf, dw, dh, cx, cy);
                        }
                        match encode_rgb_jpeg(rgb_buf, dw, dh, quality, jpeg_buf) {
                            Ok(len) => {
                                self.last_cursor = cur_exact;
                                self.has_first_frame = true;
                                self.consecutive_timeouts = 0;
                                Ok(CaptureOutcome::Frame(len))
                            }
                            Err(_) => Ok(CaptureOutcome::FallbackNeeded),
                        }
                    })();
                    let _ = unsafe { self.dupl.ReleaseFrame() };
                    match result {
                        Ok(out) => out,
                        Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST && !self.rebuilt_once => {
                            if let Ok(mut next) = Self::new_for_monitor(self.monitor_idx) {
                                next.rebuilt_once = true;
                                *self = next;
                                CaptureOutcome::Unchanged
                            } else {
                                CaptureOutcome::FallbackNeeded
                            }
                        }
                        Err(_) => CaptureOutcome::FallbackNeeded,
                    }
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    self.consecutive_timeouts = self.consecutive_timeouts.saturating_add(1);
                    if !self.has_first_frame && self.consecutive_timeouts >= 4 {
                        CaptureOutcome::FallbackNeeded
                    } else if self.has_first_frame && !self.clean_rgb.is_empty() {
                        let (dw, dh) = self.clean_rgb_dims;
                        let cur_now = current_cursor_in_monitor(self.mon_left, self.mon_top, self.width.max(1), self.height.max(1), dw, dh);
                        if cur_now != self.last_cursor && (dw, dh) == compute_scaled_size(self.width.max(2), self.height.max(2), max_w) {
                            rgb_buf.clear();
                            rgb_buf.extend_from_slice(&self.clean_rgb);
                            if let Some((cx, cy)) = cur_now {
                                composite_cursor_rgb(rgb_buf, dw, dh, cx, cy);
                            }
                            if let Ok(len) = encode_rgb_jpeg(rgb_buf, dw, dh, quality, jpeg_buf) {
                                self.last_cursor = cur_now;
                                return CaptureOutcome::Frame(len);
                            }
                        }
                        CaptureOutcome::Unchanged
                    } else {
                        CaptureOutcome::Unchanged
                    }
                }
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST && !self.rebuilt_once => {
                    if let Ok(mut next) = Self::new_for_monitor(self.monitor_idx) {
                        next.rebuilt_once = true;
                        *self = next;
                        CaptureOutcome::Unchanged
                    } else {
                        CaptureOutcome::FallbackNeeded
                    }
                }
                Err(_) => CaptureOutcome::FallbackNeeded,
            }
        }
    }

    pub struct GdiStretchCapturer {
        hdc_screen: HDC,
        hdc_mem: HDC,
        hbmp: HGDIOBJ,
        old_obj: HGDIOBJ,
        bits: *mut u8,
        dib_w: u32,
        dib_h: u32,
        mon_left: i32,
        mon_top: i32,
        mon_w: u32,
        mon_h: u32,
        last_hash: u64,
        last_cursor: Option<(i32, i32)>,
        has_first_frame: bool,
    }

    impl Drop for GdiStretchCapturer {
        fn drop(&mut self) {
            unsafe {
                if !self.hbmp.is_invalid() {
                    if !self.old_obj.is_invalid() {
                        let _ = SelectObject(self.hdc_mem, self.old_obj);
                    }
                    let _ = DeleteObject(self.hbmp);
                }
                if !self.hdc_mem.is_invalid() {
                    let _ = DeleteDC(self.hdc_mem);
                }
                if !self.hdc_screen.is_invalid() {
                    let _ = ReleaseDC(None, self.hdc_screen);
                }
            }
        }
    }

    impl GdiStretchCapturer {
        pub fn new() -> std::result::Result<Self, String> {
            Self::new_for_monitor(0)
        }

        pub fn new_for_monitor(monitor_idx: usize) -> std::result::Result<Self, String> {
            let mons = enumerate_monitors();
            let (mon_left, mon_top, mon_w, mon_h) = mons
                .get(monitor_idx)
                .or_else(|| mons.first())
                .map(|m| (m.left, m.top, m.width, m.height))
                .unwrap_or((0, 0, 0, 0));
            unsafe {
                let hdc_screen = GetDC(None);
                if hdc_screen.is_invalid() {
                    return Err("无法获取屏幕 DC（可能处于锁屏或无桌面会话）".to_owned());
                }
                let hdc_mem = CreateCompatibleDC(hdc_screen);
                if hdc_mem.is_invalid() {
                    let _ = ReleaseDC(None, hdc_screen);
                    return Err("无法创建内存 DC".to_owned());
                }
                let _ = SetStretchBltMode(hdc_mem, COLORONCOLOR);
                Ok(Self {
                    hdc_screen,
                    hdc_mem,
                    hbmp: HGDIOBJ::default(),
                    old_obj: HGDIOBJ::default(),
                    bits: std::ptr::null_mut(),
                    dib_w: 0,
                    dib_h: 0,
                    mon_left,
                    mon_top,
                    mon_w,
                    mon_h,
                    last_hash: 0,
                    last_cursor: None,
                    has_first_frame: false,
                })
            }
        }

        fn ensure_dib(&mut self, w: u32, h: u32) -> std::result::Result<(), String> {
            if self.dib_w == w && self.dib_h == h && !self.bits.is_null() {
                return Ok(());
            }
            unsafe {
                if !self.hbmp.is_invalid() {
                    if !self.old_obj.is_invalid() {
                        let _ = SelectObject(self.hdc_mem, self.old_obj);
                        self.old_obj = HGDIOBJ::default();
                    }
                    let _ = DeleteObject(self.hbmp);
                    self.hbmp = HGDIOBJ::default();
                    self.bits = std::ptr::null_mut();
                }
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w as i32,
                        biHeight: -(h as i32), // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(
                    self.hdc_mem,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    None,
                    0,
                )
                .map_err(|_| "无法创建缩放 DIB 位图".to_owned())?;
                let hobj = HGDIOBJ(bmp.0);
                let old = SelectObject(self.hdc_mem, hobj);
                if old.is_invalid() || bits.is_null() {
                    let _ = DeleteObject(hobj);
                    return Err("无法选入 DIB 位图".to_owned());
                }
                self.old_obj = old;
                self.hbmp = hobj;
                self.bits = bits.cast::<u8>();
                self.dib_w = w;
                self.dib_h = h;
                Ok(())
            }
        }

        pub fn capture_nv12(
            &mut self,
            max_w: u32,
            nv12_buf: &mut Vec<u8>,
        ) -> std::result::Result<(CaptureOutcome, u32, u32), String> {
            let (sw, sh, sx, sy) = if self.mon_w > 0 && self.mon_h > 0 {
                (self.mon_w as i32, self.mon_h as i32, self.mon_left, self.mon_top)
            } else {
                let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
                (w, h, 0, 0)
            };
            if sw <= 0 || sh <= 0 || sw > 8192 || sh > 8192 {
                return Err("无法读取屏幕尺寸".to_owned());
            }
            let (dw, dh) = compute_scaled_size(sw as u32, sh as u32, max_w);
            self.ensure_dib(dw, dh)?;
            let blt_ok = unsafe {
                StretchBlt(
                    self.hdc_mem, 0, 0, dw as i32, dh as i32,
                    self.hdc_screen, sx, sy, sw, sh, SRCCOPY,
                ).as_bool()
            };
            if !blt_ok {
                return Err("截屏失败（可能处于锁屏或 UAC 安全桌面）".to_owned());
            }
            unsafe { let _ = GdiFlush(); }
            let pitch = (dw as usize) * 4;
            let src_len = pitch.saturating_mul(dh as usize);
            let slice = unsafe { std::slice::from_raw_parts(self.bits, src_len) };
            bgra_to_nv12(slice, dw, dh, pitch, dw, dh, nv12_buf);
            let h = sampled_hash(&nv12_buf[..(dw as usize * dh as usize)]);
            let cur_now = current_cursor_in_monitor(sx, sy, sw as u32, sh as u32, dw, dh);
            if self.has_first_frame && h == self.last_hash && cur_now == self.last_cursor {
                return Ok((CaptureOutcome::Unchanged, dw, dh));
            }
            if let Some((cx, cy)) = cur_now {
                composite_cursor_nv12(nv12_buf, dw, dh, cx, cy);
            }
            self.last_hash = h;
            self.last_cursor = cur_now;
            self.has_first_frame = true;
            Ok((CaptureOutcome::Frame(nv12_buf.len()), dw, dh))
        }

        pub fn capture_jpeg(
            &mut self,
            max_w: u32,
            quality: u8,
            skip_unchanged: bool,
            rgb_buf: &mut Vec<u8>,
            jpeg_buf: &mut Vec<u8>,
        ) -> std::result::Result<CaptureOutcome, String> {
            let (sw, sh, sx, sy) = if self.mon_w > 0 && self.mon_h > 0 {
                (self.mon_w as i32, self.mon_h as i32, self.mon_left, self.mon_top)
            } else {
                let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
                (w, h, 0, 0)
            };
            if sw <= 0 || sh <= 0 || sw > 8192 || sh > 8192 {
                return Err("无法读取屏幕尺寸".to_owned());
            }
            let (dw, dh) = compute_scaled_size(sw as u32, sh as u32, max_w);
            self.ensure_dib(dw, dh)?;
            let blt_ok = unsafe {
                StretchBlt(
                    self.hdc_mem,
                    0,
                    0,
                    dw as i32,
                    dh as i32,
                    self.hdc_screen,
                    sx,
                    sy,
                    sw,
                    sh,
                    SRCCOPY,
                )
                .as_bool()
            };
            if !blt_ok {
                return Err("截屏失败（可能处于锁屏或 UAC 安全桌面）".to_owned());
            }
            unsafe { let _ = GdiFlush(); }
            let pitch = (dw as usize) * 4;
            let src_len = pitch.saturating_mul(dh as usize);
            let slice = unsafe { std::slice::from_raw_parts(self.bits, src_len) };
            bgra_downscale_to_rgb(slice, dw, dh, pitch, dw, dh, rgb_buf);
            let h = sampled_hash(rgb_buf);
            let cur_now = current_cursor_in_monitor(sx, sy, sw as u32, sh as u32, dw, dh);
            if skip_unchanged && self.has_first_frame && h == self.last_hash && cur_now == self.last_cursor {
                return Ok(CaptureOutcome::Unchanged);
            }
            if let Some((cx, cy)) = cur_now {
                composite_cursor_rgb(rgb_buf, dw, dh, cx, cy);
            }
            let len = encode_rgb_jpeg(rgb_buf, dw, dh, quality, jpeg_buf)?;
            self.last_hash = h;
            self.last_cursor = cur_now;
            self.has_first_frame = true;
            Ok(CaptureOutcome::Frame(len))
        }
    }

    pub struct RemoteCapturer {
        dxgi: Option<DxgiCapturer>,
        gdi: Option<GdiStretchCapturer>,
        h264: Option<MfH264Encoder>,
        h264_disabled: bool,
        emitted_first_h264: bool,
        monitor_idx: usize,
        active_dims: (u32, u32),
        rgb_buf: Vec<u8>,
        nv12_buf: Vec<u8>,
        jpeg_buf: Vec<u8>,
        h264_buf: Vec<u8>,
        last_is_keyframe: bool,
    }

    impl RemoteCapturer {
        pub fn new() -> std::result::Result<Self, String> {
            Self::new_for_monitor(0)
        }

        pub fn new_for_monitor(monitor_idx: usize) -> std::result::Result<Self, String> {
            let dxgi = DxgiCapturer::new_for_monitor(monitor_idx).ok();
            let gdi = if dxgi.is_none() {
                Some(GdiStretchCapturer::new_for_monitor(monitor_idx)?)
            } else {
                None
            };
            Ok(Self {
                dxgi,
                gdi,
                h264: None,
                h264_disabled: false,
                emitted_first_h264: false,
                monitor_idx,
                active_dims: (0, 0),
                rgb_buf: Vec::new(),
                nv12_buf: Vec::new(),
                jpeg_buf: Vec::new(),
                h264_buf: Vec::new(),
                last_is_keyframe: false,
            })
        }

        pub fn next_h264_frame(
            &mut self,
            max_w: u32,
            fps: u32,
            bitrate: u32,
            timeout_ms: u32,
            force_keyframe: bool,
        ) -> std::result::Result<CaptureOutcome, String> {
            if self.h264_disabled {
                return Ok(CaptureOutcome::FallbackNeeded);
            }
            let (cap_out, dw, dh) = if let Some(dxgi) = self.dxgi.as_mut() {
                let res = dxgi.acquire_raw_nv12(max_w, timeout_ms, &mut self.nv12_buf);
                if matches!(res.0, CaptureOutcome::FallbackNeeded) {
                    self.dxgi = None;
                    self.gdi = Some(GdiStretchCapturer::new_for_monitor(self.monitor_idx)?);
                    self.gdi.as_mut().unwrap().capture_nv12(max_w, &mut self.nv12_buf)?
                } else {
                    res
                }
            } else {
                let gdi = match self.gdi.as_mut() {
                    Some(g) => g,
                    None => {
                        self.gdi = Some(GdiStretchCapturer::new_for_monitor(self.monitor_idx)?);
                        self.gdi.as_mut().unwrap()
                    }
                };
                gdi.capture_nv12(max_w, &mut self.nv12_buf)?
            };
            let need_force_first = !self.emitted_first_h264
                && matches!(cap_out, CaptureOutcome::Unchanged)
                && !self.nv12_buf.is_empty()
                && self.active_dims.0 > 0;
            let (use_dw, use_dh) = if matches!(cap_out, CaptureOutcome::Frame(_)) && dw > 0 && dh > 0 {
                (dw, dh)
            } else if need_force_first {
                self.active_dims
            } else {
                return Ok(cap_out);
            };
            self.active_dims = (use_dw, use_dh);
            let need_init = self
                .h264
                .as_ref()
                .is_none_or(|e| !e.matches(use_dw, use_dh, fps, bitrate));
            if need_init {
                match MfH264Encoder::new(use_dw, use_dh, fps, bitrate) {
                    Ok(enc) => self.h264 = Some(enc),
                    Err(e) => {
                        crate::lan_share::audio_sync::diag_log(format!("H264_FALLBACK_JPEG err={e}"));
                        self.h264_disabled = true;
                        return Ok(CaptureOutcome::FallbackNeeded);
                    }
                }
            }
            let enc = self.h264.as_mut().unwrap();
            match enc.encode_nv12(&self.nv12_buf, force_keyframe || !self.emitted_first_h264, &mut self.h264_buf) {
                Ok((true, is_key)) => {
                    self.last_is_keyframe = is_key;
                    self.emitted_first_h264 = true;
                    Ok(CaptureOutcome::Frame(self.h264_buf.len()))
                }
                Ok((false, _)) => Ok(CaptureOutcome::Unchanged),
                Err(e) => {
                    crate::lan_share::audio_sync::diag_log(format!("H264_ENC_ERR err={e}"));
                    self.h264 = None;
                    self.h264_disabled = true;
                    Ok(CaptureOutcome::FallbackNeeded)
                }
            }
        }

        pub fn next_frame(
            &mut self,
            max_w: u32,
            quality: u8,
            timeout_ms: u32,
        ) -> std::result::Result<CaptureOutcome, String> {
            if let Some(dxgi) = self.dxgi.as_mut() {
                match dxgi.acquire_jpeg(max_w, quality, timeout_ms, &mut self.rgb_buf, &mut self.jpeg_buf) {
                    CaptureOutcome::FallbackNeeded => {
                        self.dxgi = None;
                        self.gdi = Some(GdiStretchCapturer::new()?);
                    }
                    other => return Ok(other),
                }
            }
            let gdi = match self.gdi.as_mut() {
                Some(g) => g,
                None => {
                    self.gdi = Some(GdiStretchCapturer::new()?);
                    self.gdi.as_mut().unwrap()
                }
            };
            gdi.capture_jpeg(max_w, quality, true, &mut self.rgb_buf, &mut self.jpeg_buf)
        }

        pub fn jpeg_bytes(&self) -> &[u8] {
            &self.jpeg_buf
        }

        pub fn h264_bytes(&self) -> &[u8] {
            &self.h264_buf
        }

        pub fn active_dimensions(&self) -> (u32, u32) {
            self.active_dims
        }

        pub fn last_is_keyframe(&self) -> bool {
            self.last_is_keyframe
        }
    }

    pub fn capture_single_jpeg(max_w: u32, quality: u8) -> std::result::Result<Vec<u8>, String> {
        capture_single_jpeg_for_monitor(0, max_w, quality)
    }

    pub fn capture_single_jpeg_for_monitor(monitor_idx: usize, max_w: u32, quality: u8) -> std::result::Result<Vec<u8>, String> {
        let mut gdi = GdiStretchCapturer::new_for_monitor(monitor_idx)?;
        let mut rgb = Vec::new();
        let mut jpeg = Vec::with_capacity(96 * 1024);
        match gdi.capture_jpeg(max_w, quality, false, &mut rgb, &mut jpeg)? {
            CaptureOutcome::Frame(_) => Ok(jpeg),
            _ => Err("未能捕获有效画面".to_owned()),
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    capture_single_jpeg, capture_single_jpeg_for_monitor, enumerate_monitors,
    is_privacy_curtain_active, set_privacy_curtain, RemoteCapturer,
};

#[cfg(not(windows))]
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn is_privacy_curtain_active() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_privacy_curtain(_enabled: bool) -> bool {
    false
}

#[cfg(not(windows))]
pub struct RemoteCapturer;

#[cfg(not(windows))]
impl RemoteCapturer {
    pub fn new() -> Result<Self, String> {
        Self::new_for_monitor(0)
    }
    pub fn new_for_monitor(_monitor_idx: usize) -> Result<Self, String> {
        Err("仅 Windows 支持远程看屏".to_owned())
    }
    pub fn next_h264_frame(
        &mut self,
        _max_w: u32,
        _fps: u32,
        _bitrate: u32,
        _timeout_ms: u32,
        _force_keyframe: bool,
    ) -> Result<CaptureOutcome, String> {
        Err("仅 Windows 支持远程看屏".to_owned())
    }
    pub fn next_frame(
        &mut self,
        _max_w: u32,
        _quality: u8,
        _timeout_ms: u32,
    ) -> Result<CaptureOutcome, String> {
        Err("仅 Windows 支持远程看屏".to_owned())
    }
    pub fn jpeg_bytes(&self) -> &[u8] {
        &[]
    }
    pub fn h264_bytes(&self) -> &[u8] {
        &[]
    }
    pub fn active_dimensions(&self) -> (u32, u32) {
        (0, 0)
    }
    pub fn last_is_keyframe(&self) -> bool {
        false
    }
}

#[cfg(not(windows))]
pub fn capture_single_jpeg(_max_w: u32, _quality: u8) -> Result<Vec<u8>, String> {
    Err("仅 Windows 支持远程截屏".to_owned())
}

#[cfg(not(windows))]
pub fn capture_single_jpeg_for_monitor(_monitor_idx: usize, _max_w: u32, _quality: u8) -> Result<Vec<u8>, String> {
    Err("仅 Windows 支持远程截屏".to_owned())
}

// ── v6.20 PC 点击穿透红色激光笔叠加层 ──────────────────────────────────────────

static LASER_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LASER_TARGET_X: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static LASER_TARGET_Y: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static LASER_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LASER_LAST_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LASER_THREAD_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LASER_UDP_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
static LASER_UDP_KEY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LASER_UDP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LASER_UDP_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LASER_MON_BOUNDS: std::sync::OnceLock<std::sync::Mutex<(usize, i32, i32, i32, i32, u64)>> = std::sync::OnceLock::new();

pub const LASER_UDP_MAGIC: [u8; 4] = *b"AURL";
pub const LASER_UDP_PACKET_LEN: usize = 16;

pub fn encode_laser_udp_packet(udp_key: u32, seq: u32, x_bp: u16, y_bp: u16) -> [u8; LASER_UDP_PACKET_LEN] {
    let mut out = [0u8; LASER_UDP_PACKET_LEN];
    out[0..4].copy_from_slice(&LASER_UDP_MAGIC);
    out[4..8].copy_from_slice(&udp_key.to_le_bytes());
    out[8..12].copy_from_slice(&seq.to_le_bytes());
    out[12..14].copy_from_slice(&x_bp.min(10000).to_le_bytes());
    out[14..16].copy_from_slice(&y_bp.min(10000).to_le_bytes());
    out
}

pub fn decode_laser_udp_packet(buf: &[u8], expected_key: u32) -> Option<(u32, u16, u16)> {
    if buf.len() != LASER_UDP_PACKET_LEN || buf[0..4] != LASER_UDP_MAGIC {
        return None;
    }
    let key = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if key != expected_key {
        return None;
    }
    let seq = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
    let x_bp = u16::from_le_bytes([buf[12], buf[13]]).min(10000);
    let y_bp = u16::from_le_bytes([buf[14], buf[15]]).min(10000);
    Some((seq, x_bp, y_bp))
}

fn cached_monitor_bounds(monitor_idx: usize) -> (i32, i32, i32, i32) {
    let now = mono_now_ms();
    let lock = LASER_MON_BOUNDS.get_or_init(|| std::sync::Mutex::new((usize::MAX, 0, 0, 1920, 1080, 0)));
    if let Ok(g) = lock.lock() {
        if g.0 == monitor_idx && now.saturating_sub(g.5) < 4000 {
            return (g.1, g.2, g.3, g.4);
        }
    }
    let mons = enumerate_monitors();
    let (left, top, w, h) = mons
        .get(monitor_idx)
        .or_else(|| mons.first())
        .map(|m| (m.left, m.top, m.width.max(1) as i32, m.height.max(1) as i32))
        .unwrap_or((0, 0, 1920, 1080));
    if let Ok(mut g) = lock.lock() {
        *g = (monitor_idx, left, top, w, h, now);
    }
    (left, top, w, h)
}

pub fn laser_udp_endpoint() -> (u16, u32) {
    if cfg!(test) {
        return (0, 0);
    }
    if !LASER_UDP_STARTED.swap(true, Ordering::AcqRel) {
        let key_bytes = super::protocol::random_bytes::<4>();
        let key = u32::from_le_bytes(key_bytes).max(1);
        LASER_UDP_KEY.store(key, Ordering::Release);
        match std::net::UdpSocket::bind(("0.0.0.0", 0)) {
            Ok(sock) => {
                let port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
                LASER_UDP_PORT.store(port, Ordering::Release);
                let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let _ = std::thread::Builder::new()
                    .name("auralsle-laser-udp".into())
                    .spawn(move || {
                        let mut buf = [0u8; 64];
                        loop {
                            let Ok((n, _src)) = sock.recv_from(&mut buf) else { continue };
                            let expected = LASER_UDP_KEY.load(Ordering::Acquire);
                            if let Some((seq, x_bp, y_bp)) = decode_laser_udp_packet(&buf[..n], expected) {
                                let prev = LASER_UDP_SEQ.load(Ordering::Acquire);
                                if prev == 0 || (seq.wrapping_sub(prev) as i32) > 0 {
                                    LASER_UDP_SEQ.store(seq, Ordering::Release);
                                    update_laser_pointer(x_bp, y_bp, true, 0);
                                }
                            }
                        }
                    });
            }
            Err(_) => {
                LASER_UDP_STARTED.store(false, Ordering::Release);
            }
        }
    }
    (
        LASER_UDP_PORT.load(Ordering::Acquire),
        LASER_UDP_KEY.load(Ordering::Acquire),
    )
}

// ── Round 10: 原生 Win32 触控注入 (InitializeTouchInjection / InjectTouchInput) + AURI UDP 低延迟输入 ──

pub const INPUT_UDP_MAGIC: [u8; 4] = *b"AURI";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FastUdpInput {
    RelMove { dx: i16, dy: i16 },
    AbsMove { monitor: u8, x_bp: u16, y_bp: u16 },
    Scroll { dx: i16, dy: i16 },
    TouchFrame { monitor: usize, contacts: Vec<super::TouchContact> },
}

pub fn encode_input_udp_packet(udp_key: u32, seq: u32, input: &FastUdpInput) -> Vec<u8> {
    let mut out = Vec::with_capacity(48);
    out.extend_from_slice(&INPUT_UDP_MAGIC);
    out.extend_from_slice(&udp_key.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    match input {
        FastUdpInput::RelMove { dx, dy } => {
            out.push(1);
            out.extend_from_slice(&dx.to_be_bytes());
            out.extend_from_slice(&dy.to_be_bytes());
        }
        FastUdpInput::AbsMove { monitor, x_bp, y_bp } => {
            out.push(2);
            out.push(*monitor);
            out.extend_from_slice(&(*x_bp).min(10000).to_be_bytes());
            out.extend_from_slice(&(*y_bp).min(10000).to_be_bytes());
        }
        FastUdpInput::Scroll { dx, dy } => {
            out.push(3);
            out.extend_from_slice(&dx.to_be_bytes());
            out.extend_from_slice(&dy.to_be_bytes());
        }
        FastUdpInput::TouchFrame { monitor, contacts } => {
            out.push(4);
            out.push((*monitor).min(15) as u8);
            let cnt = contacts.len().min(5);
            out.push(cnt as u8);
            for c in contacts.iter().take(cnt) {
                out.push(c.id);
                out.push(c.state.min(3));
                out.extend_from_slice(&c.x_bp.min(10000).to_be_bytes());
                out.extend_from_slice(&c.y_bp.min(10000).to_be_bytes());
            }
        }
    }
    out
}

pub fn decode_input_udp_packet(buf: &[u8], expected_key: u32) -> Option<(u32, FastUdpInput)> {
    if buf.len() < 17 || buf[0..4] != INPUT_UDP_MAGIC {
        return None;
    }
    let key = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if key != expected_key {
        return None;
    }
    let seq = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);
    let kind = buf[12];
    let ev = match kind {
        1 => {
            if buf.len() != 17 {
                return None;
            }
            let dx = i16::from_be_bytes([buf[13], buf[14]]);
            let dy = i16::from_be_bytes([buf[15], buf[16]]);
            FastUdpInput::RelMove { dx, dy }
        }
        2 => {
            if buf.len() != 18 {
                return None;
            }
            let monitor = buf[13].min(15);
            let x_bp = u16::from_be_bytes([buf[14], buf[15]]).min(10000);
            let y_bp = u16::from_be_bytes([buf[16], buf[17]]).min(10000);
            FastUdpInput::AbsMove { monitor, x_bp, y_bp }
        }
        3 => {
            if buf.len() != 17 {
                return None;
            }
            let dx = i16::from_be_bytes([buf[13], buf[14]]);
            let dy = i16::from_be_bytes([buf[15], buf[16]]);
            FastUdpInput::Scroll { dx, dy }
        }
        4 => {
            if buf.len() < 15 {
                return None;
            }
            let monitor = buf[13].min(15) as usize;
            let count = buf[14] as usize;
            if count == 0 || count > 5 || buf.len() != 15 + count * 6 {
                return None;
            }
            let mut contacts = Vec::with_capacity(count);
            for i in 0..count {
                let off = 15 + i * 6;
                let id = buf[off];
                let state = buf[off + 1];
                if state > 3 {
                    return None;
                }
                let x_bp = u16::from_be_bytes([buf[off + 2], buf[off + 3]]).min(10000);
                let y_bp = u16::from_be_bytes([buf[off + 4], buf[off + 5]]).min(10000);
                contacts.push(super::TouchContact { id, state, x_bp, y_bp });
            }
            FastUdpInput::TouchFrame { monitor, contacts }
        }
        _ => return None,
    };
    Some((seq, ev))
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PointerInfo {
    pointer_type: u32,
    pointer_id: u32,
    frame_id: u32,
    pointer_flags: u32,
    source_device: isize,
    hwnd_target: isize,
    pt_pixel_location: WinPoint,
    pt_himetric_location: WinPoint,
    pt_pixel_location_raw: WinPoint,
    pt_himetric_location_raw: WinPoint,
    dw_time: u32,
    history_count: u32,
    input_data: i32,
    dw_key_states: u32,
    performance_count: u64,
    button_change_type: i32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PointerTouchInfo {
    pointer_info: PointerInfo,
    touch_flags: u32,
    touch_mask: u32,
    rc_contact: WinRect,
    rc_contact_raw: WinRect,
    orientation: u32,
    pressure: u32,
}

#[cfg(all(windows, target_pointer_width = "64"))]
const _: () = {
    assert!(std::mem::size_of::<PointerInfo>() == 96);
    assert!(std::mem::size_of::<PointerTouchInfo>() == 144);
};

#[cfg(windows)]
mod touch_win {
    use super::{cached_monitor_bounds, mono_now_ms, PointerInfo, PointerTouchInfo, WinPoint, WinRect};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    const PT_TOUCH: u32 = 2;
    const TOUCH_FEEDBACK_DEFAULT: u32 = 0x1;
    const TOUCH_MASK_CONTACTAREA: u32 = 0x1;
    const TOUCH_MASK_PRESSURE: u32 = 0x4;
    const POINTER_FLAG_INRANGE: u32 = 0x0000_0002;
    const POINTER_FLAG_INCONTACT: u32 = 0x0000_0004;
    const POINTER_FLAG_DOWN: u32 = 0x0001_0000;
    const POINTER_FLAG_UPDATE: u32 = 0x0002_0000;
    const POINTER_FLAG_UP: u32 = 0x0004_0000;
    const POINTER_FLAG_CANCELED: u32 = 0x0000_8000;

    #[link(name = "user32")]
    extern "system" {
        fn InitializeTouchInjection(max_count: u32, dw_mode: u32) -> i32;
        fn InjectTouchInput(count: u32, contacts: *const PointerTouchInfo) -> i32;
    }

    struct TouchInjector {
        available: bool,
        active: HashMap<u8, (i32, i32, u64)>,
    }

    impl TouchInjector {
        fn init() -> Self {
            let ok = unsafe { InitializeTouchInjection(10, TOUCH_FEEDBACK_DEFAULT) != 0 };
            Self {
                available: ok,
                active: HashMap::new(),
            }
        }

        fn make_info(id: u8, px: i32, py: i32, flags: u32) -> PointerTouchInfo {
            let pt = WinPoint { x: px, y: py };
            let rc = WinRect { left: px - 4, top: py - 4, right: px + 4, bottom: py + 4 };
            PointerTouchInfo {
                pointer_info: PointerInfo {
                    pointer_type: PT_TOUCH,
                    pointer_id: u32::from(id) + 1,
                    frame_id: 0,
                    pointer_flags: flags,
                    source_device: 0,
                    hwnd_target: 0,
                    pt_pixel_location: pt,
                    pt_himetric_location: WinPoint::default(),
                    pt_pixel_location_raw: pt,
                    pt_himetric_location_raw: WinPoint::default(),
                    dw_time: 0,
                    history_count: 0,
                    input_data: 0,
                    dw_key_states: 0,
                    performance_count: 0,
                    button_change_type: 0,
                },
                touch_flags: 0,
                touch_mask: TOUCH_MASK_CONTACTAREA | TOUCH_MASK_PRESSURE,
                rc_contact: rc,
                rc_contact_raw: rc,
                orientation: 0,
                pressure: 512,
            }
        }

        fn inject(&mut self, monitor: usize, contacts: &[super::super::TouchContact]) -> bool {
            if !self.available {
                return false;
            }
            let (ml, mt, mw, mh) = cached_monitor_bounds(monitor);
            let now = mono_now_ms();
            let mut batch: Vec<PointerTouchInfo> = Vec::with_capacity(contacts.len() + self.active.len());
            let mut seen_ids: Vec<u8> = Vec::with_capacity(contacts.len());
            let mut remove_ids: Vec<u8> = Vec::new();
            let mut upsert: Vec<(u8, i32, i32)> = Vec::new();

            for c in contacts {
                if seen_ids.contains(&c.id) {
                    continue;
                }
                seen_ids.push(c.id);
                let px = ml + ((i64::from(c.x_bp.min(10000)) * i64::from((mw - 1).max(1))) / 10000) as i32;
                let py = mt + ((i64::from(c.y_bp.min(10000)) * i64::from((mh - 1).max(1))) / 10000) as i32;
                let exists = self.active.contains_key(&c.id);
                match c.state {
                    0 => {
                        let flags = if exists {
                            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE
                        } else {
                            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN
                        };
                        batch.push(Self::make_info(c.id, px, py, flags));
                        upsert.push((c.id, px, py));
                    }
                    1 => {
                        let flags = if exists {
                            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE
                        } else {
                            POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN
                        };
                        batch.push(Self::make_info(c.id, px, py, flags));
                        upsert.push((c.id, px, py));
                    }
                    2 | 3 => {
                        if exists {
                            let flags = if c.state == 3 {
                                POINTER_FLAG_UP | POINTER_FLAG_CANCELED
                            } else {
                                POINTER_FLAG_UP
                            };
                            batch.push(Self::make_info(c.id, px, py, flags));
                            remove_ids.push(c.id);
                        }
                    }
                    _ => {}
                }
            }

            // 补全未在新帧中提及的活跃触点：超 4 秒未更新自动抬起防卡死，否则以 UPDATE 保持 Windows 批次一致
            for (&id, &(lx, ly, last_ms)) in &self.active {
                if seen_ids.contains(&id) {
                    continue;
                }
                if now.saturating_sub(last_ms) > 4000 {
                    batch.push(Self::make_info(id, lx, ly, POINTER_FLAG_UP));
                    remove_ids.push(id);
                } else {
                    batch.push(Self::make_info(
                        id,
                        lx,
                        ly,
                        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
                    ));
                }
            }

            if batch.is_empty() {
                return true;
            }
            let ok = unsafe { InjectTouchInput(batch.len() as u32, batch.as_ptr()) != 0 };
            for id in remove_ids {
                self.active.remove(&id);
            }
            if ok {
                for (id, px, py) in upsert {
                    self.active.insert(id, (px, py, now));
                }
            } else {
                // 注入失败时清理残留活跃记录，避免后续批次卡死
                self.active.clear();
            }
            ok
        }
    }

    static INJECTOR: OnceLock<Mutex<TouchInjector>> = OnceLock::new();

    pub fn is_available() -> bool {
        INJECTOR
            .get_or_init(|| Mutex::new(TouchInjector::init()))
            .lock()
            .map(|g| g.available)
            .unwrap_or(false)
    }

    pub fn inject_frame(monitor: usize, contacts: &[super::super::TouchContact]) -> bool {
        INJECTOR
            .get_or_init(|| Mutex::new(TouchInjector::init()))
            .lock()
            .map(|mut g| g.inject(monitor, contacts))
            .unwrap_or(false)
    }

    pub fn inject_fast_mouse_move(dx: i32, dy: i32) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT,
        };
        if dx == 0 && dy == 0 {
            return;
        }
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn inject_fast_mouse_abs(monitor: usize, x_bp: u16, y_bp: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE,
            MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        let (ml, mt, mw, mh) = cached_monitor_bounds(monitor);
        let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as i64;
        let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as i64;
        let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1) as i64;
        let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1) as i64;
        let mw_m1 = i64::from((mw - 1).max(1));
        let mh_m1 = i64::from((mh - 1).max(1));
        let px = ml as i64 + (i64::from(x_bp.min(10000)) * mw_m1 + 5000) / 10000;
        let py = mt as i64 + (i64::from(y_bp.min(10000)) * mh_m1 + 5000) / 10000;
        let vw_m1 = (vw - 1).max(1);
        let vh_m1 = (vh - 1).max(1);
        let dx = (((px - vx) * 65535 + vw_m1 / 2) / vw_m1).clamp(0, 65535) as i32;
        let dy = (((py - vy) * 65535 + vh_m1 / 2) / vh_m1).clamp(0, 65535) as i32;
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn inject_fast_scroll(dx: i32, dy: i32) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL,
            MOUSEINPUT,
        };
        let mut inputs: [INPUT; 2] = [INPUT::default(), INPUT::default()];
        let mut n = 0usize;
        if dy != 0 {
            inputs[n] = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: dy as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            n += 1;
        }
        if dx != 0 {
            inputs[n] = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: dx as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            n += 1;
        }
        if n > 0 {
            unsafe {
                let _ = SendInput(&inputs[..n], std::mem::size_of::<INPUT>() as i32);
            }
        }
    }
}

pub fn is_native_touch_available() -> bool {
    #[cfg(windows)]
    {
        if cfg!(test) {
            return false;
        }
        return touch_win::is_available();
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn inject_touch_frame(monitor: usize, contacts: &[super::TouchContact]) -> bool {
    #[cfg(windows)]
    {
        return touch_win::inject_frame(monitor, contacts);
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor, contacts);
        false
    }
}

#[cfg(not(windows))]
mod touch_win {
    pub fn inject_fast_mouse_move(_dx: i32, _dy: i32) {}
    pub fn inject_fast_mouse_abs(_monitor: usize, _x_bp: u16, _y_bp: u16) {}
    pub fn inject_fast_scroll(_dx: i32, _dy: i32) {}
}

static INPUT_UDP_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
static INPUT_UDP_KEY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static INPUT_UDP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static INPUT_UDP_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn remote_input_udp_endpoint() -> (u16, u32) {
    if cfg!(test) {
        return (0, 0);
    }
    if !INPUT_UDP_STARTED.swap(true, Ordering::AcqRel) {
        let key_bytes = super::protocol::random_bytes::<4>();
        let key = u32::from_be_bytes(key_bytes).max(1);
        INPUT_UDP_KEY.store(key, Ordering::Release);
        match std::net::UdpSocket::bind(("0.0.0.0", 0)) {
            Ok(sock) => {
                let port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
                INPUT_UDP_PORT.store(port, Ordering::Release);
                let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let _ = std::thread::Builder::new()
                    .name("aura-input-udp".into())
                    .spawn(move || {
                        let mut buf = [0u8; 128];
                        loop {
                            let Ok((n, _src)) = sock.recv_from(&mut buf) else { continue };
                            let expected = INPUT_UDP_KEY.load(Ordering::Acquire);
                            if let Some((seq, ev)) = decode_input_udp_packet(&buf[..n], expected) {
                                let is_discrete_touch = matches!(
                                    &ev,
                                    FastUdpInput::TouchFrame { contacts, .. }
                                        if contacts.iter().any(|c| c.state != 1)
                                );
                                let prev = INPUT_UDP_SEQ.load(Ordering::Acquire);
                                let newer = prev == 0 || seq.wrapping_sub(prev) < 0x8000_0000;
                                if is_discrete_touch || newer {
                                    if newer {
                                        INPUT_UDP_SEQ.store(seq, Ordering::Release);
                                    }
                                    match ev {
                                        FastUdpInput::RelMove { dx, dy } => {
                                            touch_win::inject_fast_mouse_move(i32::from(dx), i32::from(dy));
                                        }
                                        FastUdpInput::AbsMove { monitor, x_bp, y_bp } => {
                                            touch_win::inject_fast_mouse_abs(usize::from(monitor), x_bp, y_bp);
                                        }
                                        FastUdpInput::Scroll { dx, dy } => {
                                            touch_win::inject_fast_scroll(i32::from(dx), i32::from(dy));
                                        }
                                        FastUdpInput::TouchFrame { monitor, contacts } => {
                                            let _ = inject_touch_frame(monitor, &contacts);
                                        }
                                    }
                                }
                            }
                        }
                    });
            }
            Err(_) => {
                INPUT_UDP_STARTED.store(false, Ordering::Release);
            }
        }
    }
    (
        INPUT_UDP_PORT.load(Ordering::Acquire),
        INPUT_UDP_KEY.load(Ordering::Acquire),
    )
}

fn mono_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn is_laser_active() -> bool {
    LASER_ACTIVE.load(Ordering::Acquire)
}

pub fn update_laser_pointer(x_bp: u16, y_bp: u16, visible: bool, monitor_idx: usize) {
    if !visible {
        LASER_VISIBLE.store(false, Ordering::Release);
        LASER_ACTIVE.store(false, Ordering::Release);
        LASER_UDP_SEQ.store(0, Ordering::Release);
        return;
    }
    let (left, top, w, h) = cached_monitor_bounds(monitor_idx);
    let px = left + ((w as i64 * x_bp.min(10000) as i64) / 10000) as i32;
    let py = top + ((h as i64 * y_bp.min(10000) as i64) / 10000) as i32;
    LASER_TARGET_X.store(px, Ordering::Release);
    LASER_TARGET_Y.store(py, Ordering::Release);
    LASER_LAST_MS.store(mono_now_ms(), Ordering::Release);
    LASER_VISIBLE.store(true, Ordering::Release);
    LASER_ACTIVE.store(true, Ordering::Release);

    #[cfg(windows)]
    if !cfg!(test) && !LASER_THREAD_STARTED.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new()
            .name("auralsle-laser-dot".into())
            .spawn(|| unsafe {
                use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
                use windows::Win32::Graphics::Gdi::{
                    BeginPaint, CreateEllipticRgn, CreateSolidBrush, DeleteObject, Ellipse,
                    EndPaint, SelectObject, SetWindowRgn, GetStockObject, NULL_PEN, PAINTSTRUCT,
                };
                use windows::Win32::System::LibraryLoader::GetModuleHandleW;
                use windows::Win32::UI::WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW,
                    RegisterClassW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
                    TranslateMessage, HWND_TOPMOST, LWA_ALPHA, MSG, PM_REMOVE, SWP_NOACTIVATE,
                    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_PAINT, WNDCLASSW,
                    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                    WS_EX_TRANSPARENT, WS_POPUP,
                };
                unsafe extern "system" fn laser_proc(
                    hwnd: HWND,
                    msg: u32,
                    wparam: WPARAM,
                    lparam: LPARAM,
                ) -> LRESULT {
                    if msg == WM_PAINT {
                        let mut ps = PAINTSTRUCT::default();
                        let hdc = BeginPaint(hwnd, &mut ps);
                        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
                        let outer = CreateSolidBrush(COLORREF(0x002626FF));
                        let old_b = SelectObject(hdc, outer);
                        let _ = Ellipse(hdc, 0, 0, 22, 22);
                        let inner = CreateSolidBrush(COLORREF(0x00B8B8FF));
                        let _ = SelectObject(hdc, inner);
                        let _ = Ellipse(hdc, 6, 6, 16, 16);
                        let _ = SelectObject(hdc, old_b);
                        let _ = SelectObject(hdc, old_pen);
                        let _ = DeleteObject(outer);
                        let _ = DeleteObject(inner);
                        let _ = EndPaint(hwnd, &ps);
                        return LRESULT(0);
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let cls: Vec<u16> = "AuraIsleLaserDot\0".encode_utf16().collect();
                let brush = CreateSolidBrush(COLORREF(0x002626FF));
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(laser_proc),
                    hInstance: hinst.into(),
                    hbrBackground: brush,
                    lpszClassName: windows::core::PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                let sz = 22i32;
                let Ok(hwnd) = CreateWindowExW(
                    WS_EX_TOPMOST
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TRANSPARENT
                        | WS_EX_NOACTIVATE
                        | WS_EX_LAYERED,
                    windows::core::PCWSTR(cls.as_ptr()),
                    windows::core::PCWSTR::null(),
                    WS_POPUP,
                    0,
                    0,
                    sz,
                    sz,
                    None,
                    None,
                    hinst,
                    None,
                ) else {
                    LASER_THREAD_STARTED.store(false, Ordering::Release);
                    return;
                };
                let rgn = CreateEllipticRgn(0, 0, sz, sz);
                let _ = SetWindowRgn(hwnd, rgn, true);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
                let mut msg = MSG::default();
                let mut shown = false;
                let mut cur_x = 0.0f32;
                let mut cur_y = 0.0f32;
                let mut last_ix = i32::MIN;
                let mut last_iy = i32::MIN;
                loop {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let vis = LASER_VISIBLE.load(Ordering::Acquire)
                        && mono_now_ms().saturating_sub(LASER_LAST_MS.load(Ordering::Acquire)) < 2500;
                    if vis {
                        let tx = (LASER_TARGET_X.load(Ordering::Acquire) - sz / 2) as f32;
                        let ty = (LASER_TARGET_Y.load(Ordering::Acquire) - sz / 2) as f32;
                        if !shown {
                            cur_x = tx;
                            cur_y = ty;
                        } else {
                            let dx = tx - cur_x;
                            let dy = ty - cur_y;
                            if dx.abs() < 0.35 && dy.abs() < 0.35 {
                                cur_x = tx;
                                cur_y = ty;
                            } else {
                                cur_x += dx * 0.42;
                                cur_y += dy * 0.42;
                            }
                        }
                        let ix = cur_x.round() as i32;
                        let iy = cur_y.round() as i32;
                        if !shown || ix != last_ix || iy != last_iy {
                            let _ = SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                ix,
                                iy,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
                            );
                            last_ix = ix;
                            last_iy = iy;
                        }
                        if !shown {
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            shown = true;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(8));
                    } else {
                        if shown {
                            let _ = ShowWindow(hwnd, SW_HIDE);
                            shown = false;
                            last_ix = i32::MIN;
                            last_iy = i32::MIN;
                            LASER_ACTIVE.store(false, Ordering::Release);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            });
    }
}

// ── v6.20 屏幕/窗口哨兵（静止完成 / 画面变化提醒 + 快照缓存）──────────────────

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ScreenWatcherStatus {
    pub active: bool,
    pub mode: String, // "still" | "change"
    pub still_secs: u16,
    pub monitor: usize,
    pub triggered: bool,
    pub triggered_at_unix: i64,
    pub message: String,
}

static WATCHER_STATE: std::sync::OnceLock<std::sync::Mutex<ScreenWatcherStatus>> = std::sync::OnceLock::new();
static WATCHER_SNAPSHOT: std::sync::OnceLock<std::sync::Mutex<Option<Vec<u8>>>> = std::sync::OnceLock::new();
static WATCHER_STOP: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>> =
    std::sync::OnceLock::new();

fn watcher_state_lock() -> &'static std::sync::Mutex<ScreenWatcherStatus> {
    WATCHER_STATE.get_or_init(|| {
        std::sync::Mutex::new(ScreenWatcherStatus {
            active: false,
            mode: "still".to_owned(),
            still_secs: 10,
            monitor: 0,
            triggered: false,
            triggered_at_unix: 0,
            message: String::new(),
        })
    })
}

pub fn watcher_status() -> ScreenWatcherStatus {
    watcher_state_lock()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn watcher_snapshot_jpeg() -> Option<Vec<u8>> {
    WATCHER_SNAPSHOT
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| g.clone())
}

pub fn stop_screen_watcher() {
    if let Ok(mut slot) = WATCHER_STOP.get_or_init(|| std::sync::Mutex::new(None)).lock() {
        if let Some(flag) = slot.take() {
            flag.store(true, Ordering::Release);
        }
    }
    if let Ok(mut st) = watcher_state_lock().lock() {
        st.active = false;
    }
}

fn jpeg_gray_sig(jpeg: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(jpeg).ok()?.thumbnail_exact(48, 27).into_luma8();
    Some(img.into_raw())
}

fn sig_mean_diff_pct(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let sum: u64 = a[..n]
        .iter()
        .zip(&b[..n])
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs() as u64)
        .sum();
    (sum as f32 / (n as f32 * 255.0)) * 100.0
}

pub fn start_screen_watcher(mode: &str, still_secs: u16, monitor: usize) -> ScreenWatcherStatus {
    stop_screen_watcher();
    let mode_norm = if mode.eq_ignore_ascii_case("change") { "change" } else { "still" };
    let target_secs = still_secs.clamp(3, 600);
    let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut slot) = WATCHER_STOP.get_or_init(|| std::sync::Mutex::new(None)).lock() {
        *slot = Some(std::sync::Arc::clone(&stop_flag));
    }
    let initial = ScreenWatcherStatus {
        active: true,
        mode: mode_norm.to_owned(),
        still_secs: target_secs,
        monitor,
        triggered: false,
        triggered_at_unix: 0,
        message: if mode_norm == "still" {
            format!("正在监测屏幕静止（持续 {target_secs} 秒后提醒）")
        } else {
            "正在监测屏幕画面变化".to_owned()
        },
    };
    if let Ok(mut st) = watcher_state_lock().lock() {
        *st = initial.clone();
    }
    if cfg!(test) {
        return initial;
    }
    let mode_own = mode_norm.to_owned();
    let _ = std::thread::Builder::new()
        .name("auralsle-screen-watcher".into())
        .spawn(move || {
            let mut prev_sig: Option<Vec<u8>> = None;
            let mut baseline_sig: Option<Vec<u8>> = None;
            let mut still_streak = 0u16;
            while !stop_flag.load(Ordering::Acquire) {
                if let Ok(jpeg) = capture_single_jpeg_for_monitor(monitor, 480, 58) {
                    if let Some(sig) = jpeg_gray_sig(&jpeg) {
                        if baseline_sig.is_none() {
                            baseline_sig = Some(sig.clone());
                        }
                        let triggered_msg = if mode_own == "still" {
                            if let Some(prev) = &prev_sig {
                                let d = sig_mean_diff_pct(prev, &sig);
                                if d < 1.2 {
                                    still_streak = still_streak.saturating_add(1);
                                } else {
                                    still_streak = 0;
                                }
                                if still_streak >= target_secs {
                                    Some(format!("屏幕已静止 {target_secs} 秒，任务可能已完成"))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else if let Some(base) = &baseline_sig {
                            let d = sig_mean_diff_pct(base, &sig);
                            if d > 6.5 {
                                Some(format!("检测到屏幕画面明显变化（差异 {d:.1}%）"))
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        prev_sig = Some(sig);
                        if let Some(msg) = triggered_msg {
                            if let Ok(mut sn) = WATCHER_SNAPSHOT
                                .get_or_init(|| std::sync::Mutex::new(None))
                                .lock()
                            {
                                *sn = Some(jpeg);
                            }
                            if let Ok(mut st) = watcher_state_lock().lock() {
                                st.active = false;
                                st.triggered = true;
                                st.triggered_at_unix = chrono::Utc::now().timestamp();
                                st.message = msg.clone();
                            }
                            let rt = super::runtime();
                            rt.push_event(super::LanEvent::WatcherTriggered { message: msg.clone() });
                            rt.enqueue_command("watcher_alert", &msg, None);
                            break;
                        }
                    }
                }
                for _ in 0..10 {
                    if stop_flag.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        });
    initial
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_scaled_size_preserves_aspect_and_even_dims() {
        assert_eq!(compute_scaled_size(1920, 1080, 960), (960, 540));
        assert_eq!(compute_scaled_size(2560, 1440, 1280), (1280, 720));
        assert_eq!(compute_scaled_size(800, 600, 1280), (800, 600));
        assert_eq!(compute_scaled_size(1919, 1079, 961), (960, 540));
        assert_eq!(compute_scaled_size(1919, 1077, 961), (960, 538));
    }

    #[test]
    fn bgra_downscale_to_rgb_swaps_channels_and_respects_pitch() {
        // 4x2 BGRA image with row padding (pitch = 20 bytes instead of 16)
        let mut bgra = vec![0u8; 20 * 2];
        // Top-left 2x2 block: red (B=0, G=0, R=200)
        for y in 0..2 {
            for x in 0..2 {
                let i = y * 20 + x * 4;
                bgra[i] = 0;
                bgra[i + 1] = 0;
                bgra[i + 2] = 200;
                bgra[i + 3] = 255;
            }
            // Top-right 2x2 block: blue (B=240, G=40, R=0)
            for x in 2..4 {
                let i = y * 20 + x * 4;
                bgra[i] = 240;
                bgra[i + 1] = 40;
                bgra[i + 2] = 0;
                bgra[i + 3] = 255;
            }
        }
        let mut out = Vec::new();
        bgra_downscale_to_rgb(&bgra, 4, 2, 20, 2, 1, &mut out);
        assert_eq!(out.len(), 6);
        assert_eq!(&out[0..3], &[200, 0, 0]);
        assert_eq!(&out[3..6], &[0, 40, 240]);
    }

    #[test]
    fn bgra_to_nv12_produces_expected_luma_and_chroma_planes() {
        // 4x2 solid pure white (BGRA = 255, 255, 255, 255) -> Y=235, U=128, V=128
        let bgra = vec![255u8; 4 * 2 * 4];
        let mut nv12 = Vec::new();
        bgra_to_nv12(&bgra, 4, 2, 16, 4, 2, &mut nv12);
        assert_eq!(nv12.len(), 12); // 8 Y + 4 UV
        assert!(nv12[..8].iter().all(|&y| y == 235));
        assert_eq!(&nv12[8..12], &[128, 128, 128, 128]);
    }

    #[test]
    fn laser_udp_packet_roundtrip_and_key_check() {
        let pkt = encode_laser_udp_packet(0x1234_5678, 42, 3456, 7890);
        assert_eq!(decode_laser_udp_packet(&pkt, 0x1234_5678), Some((42, 3456, 7890)));
        assert_eq!(decode_laser_udp_packet(&pkt, 0xDEADBEEF), None);
        assert_eq!(decode_laser_udp_packet(&pkt[..12], 0x1234_5678), None);
        let clamped = encode_laser_udp_packet(9, 1, 15000, 20000);
        assert_eq!(decode_laser_udp_packet(&clamped, 9), Some((1, 10000, 10000)));
    }

    #[test]
    fn monitor_enum_and_privacy_stubs_safe() {
        let mons = enumerate_monitors();
        for m in &mons {
            assert!(m.width > 0 && m.height > 0);
        }
        assert!(set_privacy_curtain(true));
        assert!(is_privacy_curtain_active());
        assert!(!set_privacy_curtain(false));
        assert!(!is_privacy_curtain_active());
    }

    #[test]
    fn input_udp_packet_roundtrip_and_key_check() {
        let p_rel = encode_input_udp_packet(0xABCD_1234, 7, &FastUdpInput::RelMove { dx: -12, dy: 34 });
        assert_eq!(decode_input_udp_packet(&p_rel, 0xABCD_1234), Some((7, FastUdpInput::RelMove { dx: -12, dy: 34 })));
        assert_eq!(decode_input_udp_packet(&p_rel, 0x1111_2222), None);
        assert_eq!(decode_input_udp_packet(&p_rel[..10], 0xABCD_1234), None);

        let p_abs = encode_input_udp_packet(9, 10, &FastUdpInput::AbsMove { monitor: 1, x_bp: 12345, y_bp: 5678 });
        assert_eq!(
            decode_input_udp_packet(&p_abs, 9),
            Some((10, FastUdpInput::AbsMove { monitor: 1, x_bp: 10000, y_bp: 5678 }))
        );

        let p_scr = encode_input_udp_packet(9, 11, &FastUdpInput::Scroll { dx: -60, dy: 120 });
        assert_eq!(decode_input_udp_packet(&p_scr, 9), Some((11, FastUdpInput::Scroll { dx: -60, dy: 120 })));

        let tf = FastUdpInput::TouchFrame {
            monitor: 0,
            contacts: vec![
                super::super::TouchContact { id: 0, state: 0, x_bp: 2500, y_bp: 7500 },
                super::super::TouchContact { id: 2, state: 1, x_bp: 15000, y_bp: 3000 },
            ],
        };
        let p_tf = encode_input_udp_packet(0x55, 12, &tf);
        assert_eq!(
            decode_input_udp_packet(&p_tf, 0x55),
            Some((
                12,
                FastUdpInput::TouchFrame {
                    monitor: 0,
                    contacts: vec![
                        super::super::TouchContact { id: 0, state: 0, x_bp: 2500, y_bp: 7500 },
                        super::super::TouchContact { id: 2, state: 1, x_bp: 10000, y_bp: 3000 },
                    ],
                }
            ))
        );
        assert_eq!(decode_input_udp_packet(&p_tf[..p_tf.len() - 1], 0x55), None);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    fn touch_ffi_struct_sizes_match_win64_sdk() {
        assert_eq!(std::mem::size_of::<PointerInfo>(), 96);
        assert_eq!(std::mem::size_of::<PointerTouchInfo>(), 144);
    }

    #[test]
    fn cursor_compositor_nv12_and_rgb_bounds_safe() {
        let mut rgb = vec![100u8; 32 * 24 * 3];
        composite_cursor_rgb(&mut rgb, 32, 24, 0, 0);
        assert_eq!(&rgb[0..3], &[16, 16, 16]);
        assert_eq!(&rgb[(2 * 32 + 1) * 3..(2 * 32 + 1) * 3 + 3], &[255, 255, 255]);
        // Negative and far-edge coordinates must not panic.
        composite_cursor_rgb(&mut rgb, 32, 24, -5, -8);
        composite_cursor_rgb(&mut rgb, 32, 24, 28, 18);
        composite_cursor_rgb(&mut rgb, 32, 24, 999, 999);

        let mut nv12 = vec![80u8; 32 * 24 + 32 * 12];
        composite_cursor_nv12(&mut nv12, 32, 24, 0, 0);
        assert_eq!(nv12[0], 24);
        assert_eq!(nv12[2 * 32 + 1], 235);
        assert_eq!(nv12[32 * 24], 128);
        assert_eq!(nv12[32 * 24 + 1], 128);
        composite_cursor_nv12(&mut nv12, 32, 24, -10, -10);
        composite_cursor_nv12(&mut nv12, 32, 24, 30, 22);
        composite_cursor_nv12(&mut nv12, 32, 24, 500, 500);
    }
}
