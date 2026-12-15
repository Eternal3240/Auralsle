//! 只在材质请求时读取岛体背后的桌面像素。

use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::Rect;
use windows::core::{factory, Error, Interface};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{
    BOOL, COLORREF, E_FAIL, HMODULE, HWND, LPARAM, POINT, RECT, RPC_E_CHANGED_MODE, S_OK,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, DXGI_ERROR_ACCESS_LOST};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{
    RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetLayeredWindowAttributes, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SystemParametersInfoW, GWL_EXSTYLE,
    GW_HWNDNEXT, LWA_ALPHA, SPI_GETDESKWALLPAPER, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};

mod duplication;
use duplication::Duplication;

use super::log;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    fn from_edges(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        let width = right.checked_sub(left)?;
        let height = bottom.checked_sub(top)?;
        (width > 0 && height > 0).then_some(Self {
            x: left,
            y: top,
            width,
            height,
        })
    }

    fn source_box(self, monitor: Self) -> Option<D3D11_BOX> {
        let left = self.x.checked_sub(monitor.x)?;
        let top = self.y.checked_sub(monitor.y)?;
        let right = left.checked_add(self.width)?;
        let bottom = top.checked_add(self.height)?;
        if left < 0 || top < 0 || right > monitor.width || bottom > monitor.height {
            return None;
        }
        Some(D3D11_BOX {
            left: left as u32,
            top: top as u32,
            right: right as u32,
            bottom: bottom as u32,
            front: 0,
            back: 1,
        })
    }

    fn row_bytes(self) -> usize {
        self.width as usize * 4
    }

    fn contains_rect(self, inner: Self) -> bool {
        inner.width > 0
            && inner.height > 0
            && inner.x >= self.x
            && inner.y >= self.y
            && inner.x.saturating_add(inner.width) <= self.x.saturating_add(self.width)
            && inner.y.saturating_add(inner.height) <= self.y.saturating_add(self.height)
    }

    fn padded_in(self, bounds: Self) -> Option<Self> {
        let left = (self.x.saturating_sub(160)).max(bounds.x);
        let top = (self.y.saturating_sub(120)).max(bounds.y);
        let right = (self.x.saturating_add(self.width).saturating_add(160))
            .min(bounds.x.saturating_add(bounds.width));
        let bottom = (self.y.saturating_add(self.height).saturating_add(260))
            .min(bounds.y.saturating_add(bounds.height));
        Self::from_edges(left, top, right, bottom)
    }
}

pub(crate) fn crop_bgra_tile(tile: ScreenRect, tile_bgra: &[u8], crop: ScreenRect) -> Option<Vec<u8>> {
    if !tile.contains_rect(crop) {
        return None;
    }
    let tile_stride = tile.row_bytes();
    if tile_bgra.len() < tile_stride.checked_mul(tile.height as usize)? {
        return None;
    }
    let crop_stride = crop.row_bytes();
    let dx_bytes = (crop.x - tile.x) as usize * 4;
    let dy = (crop.y - tile.y) as usize;
    let mut out = vec![0u8; crop_stride * crop.height as usize];
    for (row, dest) in out.chunks_exact_mut(crop_stride).enumerate() {
        let src_start = (dy + row) * tile_stride + dx_bytes;
        dest.copy_from_slice(&tile_bgra[src_start..src_start + crop_stride]);
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// 抓取矩形在桌面上的物理像素坐标，允许负坐标。
    pub screen: ScreenRect,
    /// 岛体在抓取矩形内的 [x, y, w, h]，单位为物理像素。
    pub body: [f32; 4],
    pub pixels_per_point: f32,
}

impl Geometry {
    pub(super) fn for_window(
        hwnd: HWND,
        body: Rect,
        capture: Rect,
        ppp: f32,
    ) -> Result<Option<(Self, Rect)>, String> {
        use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) }
            .map_err(|err| format!("读取岛体客户区：{err}"))?;
        let mut at = POINT::default();
        if !unsafe { ClientToScreen(hwnd, &mut at) }.as_bool() {
            return Err(format!("读取岛体屏幕原点：{}", Error::from_win32()));
        }
        let origin = (at.x, at.y);
        let Some(body_geometry) = Self::from_rects(body, body, origin, ppp) else {
            return Ok(None);
        };
        let Some(monitor) = Monitor::for_rect(body_geometry.screen) else {
            return Err("无法定位岛体所在显示器".into());
        };
        let bounds = monitor.bounds;
        let clip = Rect::from_min_max(
            eframe::egui::pos2(
                (bounds.x - at.x).max(client.left) as f32 / ppp,
                (bounds.y - at.y).max(client.top) as f32 / ppp,
            ),
            eframe::egui::pos2(
                (bounds.x + bounds.width - at.x).min(client.right) as f32 / ppp,
                (bounds.y + bounds.height - at.y).min(client.bottom) as f32 / ppp,
            ),
        );
        let clipped = capture.intersect(clip);
        Ok(Self::from_rects(body, clipped, origin, ppp).map(|geometry| (geometry, clipped)))
    }

    /// `capture` 是已裁剪到窗口和当前显示器交集的外扩矩形，`origin` 是客户区的屏幕物理坐标。
    pub fn from_rects(body: Rect, capture: Rect, origin: (i32, i32), ppp: f32) -> Option<Self> {
        if !capture.is_finite() || !body.is_finite() || !ppp.is_finite() || ppp <= 0.0 {
            return None;
        }
        // 与 egui 的 callback viewport 一致，两条边分别取整。岛体保留亚像素精度。
        let left = (capture.min.x * ppp).round();
        let top = (capture.min.y * ppp).round();
        let screen = ScreenRect::from_edges(
            origin.0.checked_add(left as i32)?,
            origin.1.checked_add(top as i32)?,
            origin.0.checked_add((capture.max.x * ppp).round() as i32)?,
            origin.1.checked_add((capture.max.y * ppp).round() as i32)?,
        )?;
        Some(Self {
            screen,
            body: [
                body.min.x * ppp - left,
                body.min.y * ppp - top,
                body.width() * ppp,
                body.height() * ppp,
            ],
            pixels_per_point: ppp,
        })
    }

    fn island_bounds(self) -> [i32; 4] {
        let [x, y, w, h] = self.body;
        [
            ((x - 10.0) as i32).clamp(0, self.screen.width),
            ((y - 10.0) as i32).clamp(0, self.screen.height),
            ((x + w + 10.0) as i32).clamp(0, self.screen.width),
            ((y + h + 10.0) as i32).clamp(0, self.screen.height),
        ]
    }

    fn theme_bounds(self) -> [i32; 4] {
        // 采样框锚在岛体上缘，切换页面高度时保持背景亮度稳定。
        let [x, y, w, _] = self.body;
        let ppp = self.pixels_per_point;
        let width = ((520.0 * ppp).round() as i32).clamp(1, self.screen.width);
        let height = ((120.0 * ppp).round() as i32).clamp(1, self.screen.height);
        let left = (((x + w * 0.5).round() as i32) - width / 2).clamp(0, self.screen.width - width);
        let top = ((y - 6.0 * ppp).round() as i32).clamp(0, self.screen.height - height);
        [left, top, left + width, top + height]
    }
}

/// 从上到下排列、无行填充的 BGRA 底片，亮度范围为 0 到 1。
pub struct CleanPlate {
    pub geometry: Geometry,
    pub bgra: Vec<u8>,
    pub brightness: f32,
    pub(crate) revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureMode {
    Wgc,
    BehindWindow {
        island_hwnd: isize,
        excluded: [isize; 4],
    },
}

/// 主岛专用抓屏会话。创建时无副作用，在主岛线程首次调用 `capture` 时打开。
#[derive(Default)]
pub struct Backdrop {
    mode: Option<CaptureMode>,
    source: Option<Source>,
    wgc_monitor: Option<Monitor>,
    behind: Option<BehindCompositor>,
    topology: Option<Vec<(isize, ScreenRect)>>,
    next_topology_check: Option<Instant>,
    settle_until: Option<Instant>,
    waiting_since: Option<Instant>,
    saw_rejected_frame: bool,
    retry_at: Option<Instant>,
    retry_delay: Duration,
    plate: Option<CleanPlate>,
    revision: u64,
    failed: Option<String>,
}

impl Backdrop {
    pub(super) fn retry_at(&self) -> Option<Instant> {
        self.retry_at
    }

    pub(super) fn current(&self, geometry: Geometry) -> Option<&CleanPlate> {
        self.plate
            .as_ref()
            .filter(|plate| plate.geometry.screen == geometry.screen)
    }

    pub(super) fn has_ready_plate(&self) -> bool {
        self.plate.is_some()
    }

    /// 根据当前采集模式返回与当前几何对齐的底片；关闭截图隐藏时改为合成岛下桌面与窗口，无需 WDA_EXCLUDEFROMCAPTURE。
    /// WGC 暂缺底片时返回空值并按指数退避重试，原生捕获错误仍交由宿主处理。
    pub(super) fn capture(
        &mut self,
        geometry: Geometry,
        mode: CaptureMode,
    ) -> Result<Option<&CleanPlate>, &str> {
        if self.mode != Some(mode) {
            self.mode = Some(mode);
            match mode {
                CaptureMode::Wgc => {
                    self.behind = None;
                }
                CaptureMode::BehindWindow { .. } => {
                    self.source = None;
                }
            }
            self.waiting_since = None;
            if let Some(error) = &self.failed {
                if error.starts_with("WGC")
                    || error.starts_with("启动 WGC")
                    || error.starts_with("启动材质")
                    || error.starts_with("后台桌面合成")
                {
                    self.failed = None;
                }
            }
        }
        if self.failed.is_none() {
            if let Err(error) = self.capture_frame(geometry, mode) {
                log(&format!("抓屏失败，退回基础皮肤：{error}"));
                self.fail(error);
            }
        }
        if let Some(error) = &self.failed {
            return Err(error);
        }
        Ok(self.plate.as_ref())
    }

    fn fail(&mut self, error: String) {
        self.source = None;
        self.behind = None;
        self.plate = None;
        self.failed = Some(error);
    }

    fn capture_frame(&mut self, geometry: Geometry, mode: CaptureMode) -> Result<(), String> {
        let mut screen_changed = false;
        if self
            .plate
            .as_ref()
            .is_some_and(|plate| plate.geometry.screen != geometry.screen)
        {
            screen_changed = true;
            if matches!(mode, CaptureMode::Wgc) {
                self.plate = None;
            }
        }
        let rect = geometry.screen;
        if rect.width <= 0 || rect.height <= 0 {
            return Ok(());
        }
        let now = Instant::now();
        if self.retry_at.is_some_and(|at| now < at) {
            return Ok(());
        }
        self.retry_at = None;
        if self.next_topology_check.map_or(true, |next| now >= next) {
            self.next_topology_check = Some(now + Duration::from_millis(100));
            let topology = desktop_topology();
            if self
                .topology
                .as_ref()
                .is_some_and(|previous| *previous != topology)
            {
                self.source = None;
                self.plate = None;
                self.wgc_monitor = None;
                self.settle_until = Some(now + Duration::from_millis(1000));
                log("显示器拓扑变化，等待桌面稳定后重建抓屏会话");
            }
            self.topology = Some(topology);
        }
        if self.settle_until.is_some_and(|until| now < until)
            || self.topology.as_ref().is_some_and(Vec::is_empty)
        {
            return Ok(());
        }
        let Some(monitor) = Monitor::for_rect(rect) else {
            return Err("无法定位岛体所在显示器".into());
        };
        let Some(source_box) = rect.source_box(monitor.bounds) else {
            // 窗口在切屏时有可能还没移到新屏，先用基础皮肤等待下一帧。
            self.plate = None;
            self.waiting_since = None;
            self.saw_rejected_frame = false;
            return Ok(());
        };

        if let CaptureMode::BehindWindow {
            island_hwnd,
            excluded,
        } = mode
        {
            self.source = None;
            let compositor = self
                .behind
                .get_or_insert_with(BehindCompositor::spawn);
            if let Some(cropped) =
                compositor.poll_crop(rect, monitor.bounds, island_hwnd, excluded)
            {
                self.waiting_since = None;
                self.saw_rejected_frame = false;
                if !self.retry_delay.is_zero() {
                    log("后台桌面合成已恢复可用桌面帧，继续绘制材质");
                    self.retry_delay = Duration::ZERO;
                    self.retry_at = None;
                }
                let (brightness, _) = split_luma(&cropped, rect, geometry.theme_bounds());
                self.revision += 1;
                self.plate = Some(CleanPlate {
                    geometry,
                    bgra: cropped,
                    brightness: brightness / 255.0,
                    revision: self.revision,
                });
            } else if screen_changed {
                self.plate = None;
            }
            if self.plate.is_none() {
                self.waiting_since.get_or_insert(now);
            }
            if self
                .waiting_since
                .is_some_and(|since| now - since >= Duration::from_secs(6))
            {
                if self.retry_delay.is_zero() {
                    log("后台桌面合成等待超时，暂用基础皮肤并重试");
                }
                self.behind = None;
                self.plate = None;
                self.waiting_since = None;
                self.saw_rejected_frame = false;
                self.retry_delay = (self.retry_delay * 2)
                    .clamp(Duration::from_millis(500), Duration::from_secs(8));
                self.retry_at = Some(now + self.retry_delay);
                return Ok(());
            }
            return Ok(());
        }

        self.behind = None;
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.monitor() != monitor)
        {
            self.source = None;
            self.plate = None;
        }
        if self.source.is_none() {
            let source = if self.wgc_monitor == Some(monitor) {
                Wgc::new(monitor).map(Source::Wgc)
            } else {
                Source::new(monitor)
            }
            .map_err(|err| format!("启动材质底片：{err}"))?;
            if matches!(source, Source::Wgc(_)) {
                self.wgc_monitor = Some(monitor);
            }
            self.source = Some(source);
            self.waiting_since = None;
            self.saw_rejected_frame = false;
        }
        let source = self.source.as_mut().unwrap();
        let raw = match source.read(rect, &source_box, self.plate.is_none()) {
            Ok(raw) => raw,
            Err(error) if matches!(source, Source::Dxgi(_)) => {
                self.source = None;
                self.plate = None;
                self.waiting_since = None;
                self.saw_rejected_frame = false;
                if error.code() == DXGI_ERROR_ACCESS_LOST {
                    // 调分辨率或切换显示器后，重新取得当前输出。
                    self.settle_until = Some(now + Duration::from_millis(500));
                    log("DXGI 底片失效，等待桌面稳定后重建");
                } else {
                    log(&format!("DXGI 底片不可用，改用 WGC：{error}"));
                    self.wgc_monitor = Some(monitor);
                }
                return Ok(());
            }
            Err(error) => return Err(format!("读取 WGC 帧：{error}")),
        };
        self.apply_sample(geometry, now, raw);
        Ok(())
    }

    fn apply_sample(&mut self, geometry: Geometry, now: Instant, raw: Option<Vec<u8>>) {
        let rect = geometry.screen;
        if let Some(raw) = raw {
            let island = geometry.island_bounds();
            let (inner, outer) = split_luma(&raw, rect, island);
            // 排除属性生效前可能有黑岛残留，均匀的深色桌面仍然可以作为底片。
            if inner < 45.0 && outer - inner > 80.0 {
                self.waiting_since.get_or_insert(now);
                self.saw_rejected_frame = true;
                if let Some(plate) = &mut self.plate {
                    if let Some(raw) = grab_raw(rect) {
                        compose_with_plate(plate, &raw, island);
                        self.revision += 1;
                        plate.revision = self.revision;
                    }
                }
            } else {
                self.waiting_since = None;
                self.saw_rejected_frame = false;
                if !self.retry_delay.is_zero() {
                    log("已恢复干净底片，继续绘制材质");
                    self.retry_delay = Duration::ZERO;
                    self.retry_at = None;
                }
                let (brightness, _) = split_luma(&raw, rect, geometry.theme_bounds());
                self.revision += 1;
                self.plate = Some(CleanPlate {
                    geometry,
                    bgra: raw,
                    brightness: brightness / 255.0,
                    revision: self.revision,
                });
            }
        }
        if self.plate.is_none() {
            self.waiting_since.get_or_insert(now);
        }
        // 静止桌面暂无新帧时可沿用对齐的底片。等待首帧或持续出现污染帧时才超时，并退避重试。
        if self
            .waiting_since
            .is_some_and(|since| now - since >= Duration::from_secs(2))
        {
            if self.retry_delay.is_zero() {
                let cause = if self.saw_rejected_frame {
                    "检测到疑似岛体残留"
                } else {
                    "未收到可用的桌面首帧"
                };
                log(&format!("底片等待超时（{cause}），暂用基础皮肤并重试"));
            }
            if let Some(Source::Dxgi(source)) = &self.source {
                self.wgc_monitor = Some(source.monitor);
                log("DXGI 未能提供可用底片，改用 WGC");
            }
            self.source = None;
            self.plate = None;
            self.waiting_since = None;
            self.saw_rejected_frame = false;
            self.retry_delay = (self.retry_delay * 2)
                .clamp(Duration::from_millis(500), Duration::from_secs(8));
            self.retry_at = Some(now + self.retry_delay);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Monitor {
    handle: HMONITOR,
    bounds: ScreenRect,
}

impl Monitor {
    fn from_handle(handle: HMONITOR) -> Option<Self> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
            return None;
        }
        let rect = info.rcMonitor;
        let bounds = ScreenRect::from_edges(rect.left, rect.top, rect.right, rect.bottom)?;
        Some(Self { handle, bounds })
    }

    fn for_rect(rect: ScreenRect) -> Option<Self> {
        let center = POINT {
            x: rect.x + rect.width / 2,
            y: rect.y + rect.height / 2,
        };
        Self::from_handle(unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) })
    }
}

fn desktop_topology() -> Vec<(isize, ScreenRect)> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        if let Some(monitor) = Monitor::from_handle(handle) {
            let monitors = unsafe { &mut *(data.0 as *mut Vec<(isize, ScreenRect)>) };
            monitors.push((handle.0 as isize, monitor.bounds));
        }
        BOOL(1)
    }

    let mut monitors = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut monitors as *mut _ as isize),
        )
    };
    monitors.sort_unstable_by_key(|(handle, _)| *handle);
    monitors
}

struct Apartment;

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        // winit 的 OLE 拖放会先在 UI 线程建立 STA。
        match unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
            Err(err) if err.code() == RPC_E_CHANGED_MODE => unsafe {
                RoInitialize(RO_INIT_MULTITHREADED)
            },
            result => result,
        }?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

enum Source {
    Dxgi(Duplication),
    Wgc(Wgc),
}

impl Source {
    fn new(monitor: Monitor) -> windows::core::Result<Self> {
        match Duplication::new(monitor) {
            Ok(source) => {
                log(&format!("DXGI 底片已启动：{:?}", monitor.bounds));
                Ok(Self::Dxgi(source))
            }
            Err(error) => {
                log(&format!("DXGI 底片不可用，改用 WGC：{error}"));
                Wgc::new(monitor).map(Self::Wgc)
            }
        }
    }

    fn monitor(&self) -> Monitor {
        match self {
            Self::Dxgi(source) => source.monitor,
            Self::Wgc(source) => source.monitor,
        }
    }

    fn read(
        &mut self,
        rect: ScreenRect,
        src_box: &D3D11_BOX,
        recrop: bool,
    ) -> windows::core::Result<Option<Vec<u8>>> {
        match self {
            Self::Dxgi(source) => source.read(rect, src_box, recrop),
            Self::Wgc(source) => source.read(rect, src_box, recrop),
        }
    }
}

struct Wgc {
    monitor: Monitor,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    latest: Option<Direct3D11CaptureFrame>,
    staging: Option<((i32, i32), ID3D11Texture2D)>,
    _apartment: Apartment,
}

impl Wgc {
    fn new(monitor: Monitor) -> windows::core::Result<Self> {
        let apartment = Apartment::enter()?;
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or(E_FAIL)?;
            let context = context.ok_or(E_FAIL)?;
            let dxgi: IDXGIDevice = device.cast()?;
            let interop_device: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForMonitor(monitor.handle)?;
            let size = SizeInt32 {
                Width: monitor.bounds.width,
                Height: monitor.bounds.height,
            };
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &interop_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let session = pool.CreateCaptureSession(&item)?;
            let source = Self {
                monitor,
                device,
                context,
                _item: item,
                pool,
                session,
                latest: None,
                staging: None,
                _apartment: apartment,
            };
            let _ = source.session.SetIsCursorCaptureEnabled(false);
            if let Err(err) = source.session.SetIsBorderRequired(false) {
                log(&format!("保留系统捕获边框：{err}"));
            }
            source.session.StartCapture()?;
            log(&format!("抓屏会话已启动：{:?}", monitor.bounds));
            Ok(source)
        }
    }

    fn read(
        &mut self,
        rect: ScreenRect,
        src_box: &D3D11_BOX,
        recrop: bool,
    ) -> windows::core::Result<Option<Vec<u8>>> {
        let mut fresh = false;
        for _ in 0..2 {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    fresh = true;
                    if let Some(old) = self.latest.replace(frame) {
                        let _ = old.Close();
                    }
                }
                // windows-rs 0.58 将成功返回的空接口投影为 Error::empty()，其错误码为 S_OK。
                Err(err) if err.code() == S_OK => break,
                Err(err) => return Err(err),
            }
        }
        if !fresh && !recrop {
            return Ok(None);
        }
        let Some(frame) = &self.latest else {
            return Ok(None);
        };
        let size = frame.ContentSize()?;
        if size.Width != self.monitor.bounds.width || size.Height != self.monitor.bounds.height {
            return Ok(None);
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        read_texture(&self.device, &self.context, &mut self.staging, &texture, rect, src_box).map(Some)
    }
}

fn read_texture(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    staging: &mut Option<((i32, i32), ID3D11Texture2D)>,
    texture: &ID3D11Texture2D,
    rect: ScreenRect,
    src_box: &D3D11_BOX,
) -> windows::core::Result<Vec<u8>> {
    let size = (rect.width, rect.height);
    if staging.as_ref().is_none_or(|(current, _)| *current != size) {
        *staging = Some((size, new_staging(device, size)?));
    }
    let (_, staging) = staging.as_ref().unwrap();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let mut pixels = vec![0; rect.row_bytes() * rect.height as usize];
    unsafe {
        context.CopySubresourceRegion(staging, 0, 0, 0, 0, texture, 0, Some(src_box));
        context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let pitch = mapped.RowPitch as usize;
        let valid = !mapped.pData.is_null() && pitch >= rect.row_bytes();
        if valid {
            for (row, dest) in pixels.chunks_exact_mut(rect.row_bytes()).enumerate() {
                let from = (mapped.pData as *const u8).add(row * pitch);
                dest.copy_from_slice(std::slice::from_raw_parts(from, rect.row_bytes()));
            }
        }
        context.Unmap(staging, 0);
        if !valid {
            return Err(Error::from(E_FAIL));
        }
    }
    Ok(pixels)
}

impl Drop for Wgc {
    fn drop(&mut self) {
        if let Some(frame) = self.latest.take() {
            let _ = frame.Close();
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn new_staging(
    device: &ID3D11Device,
    (width, height): (i32, i32),
) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width as u32,
        Height: height as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging))? };
    Ok(staging.ok_or(E_FAIL)?)
}

/// GDI 可能读到岛体自身，只能为已存在的干净底片提供岛体外像素。
fn grab_raw(rect: ScreenRect) -> Option<Vec<u8>> {
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let memory = CreateCompatibleDC(screen);
        let result = (|| {
            if memory.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: rect.width,
                    biHeight: -rect.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let bitmap = HGDIOBJ(bitmap.0);
            let previous = SelectObject(memory, bitmap);
            let pixels = if !previous.is_invalid() {
                let ok = BitBlt(
                    memory,
                    0,
                    0,
                    rect.width,
                    rect.height,
                    screen,
                    rect.x,
                    rect.y,
                    SRCCOPY,
                )
                .is_ok();
                let _ = SelectObject(memory, previous);
                if ok && !bits.is_null() {
                    let _ = GdiFlush();
                    Some(
                        std::slice::from_raw_parts(
                            bits.cast::<u8>(),
                            rect.row_bytes() * rect.height as usize,
                        )
                        .to_vec(),
                    )
                } else {
                    None
                }
            } else {
                None
            };
            let _ = DeleteObject(bitmap);
            pixels
        })();
        if !memory.is_invalid() {
            let _ = DeleteDC(memory);
        }
        let _ = ReleaseDC(None, screen);
        result
    }
}

fn split_luma(pixels: &[u8], rect: ScreenRect, [left, top, right, bottom]: [i32; 4]) -> (f32, f32) {
    let mut sum = [0u64; 2];
    let mut count = [0u32; 2];
    for y in (0..rect.height).step_by(4) {
        for x in (0..rect.width).step_by(4) {
            let segment = usize::from(!(left <= x && x < right && top <= y && y < bottom));
            let start = y as usize * rect.row_bytes() + x as usize * 4;
            let y_luma = (29 * u64::from(pixels[start])
                + 150 * u64::from(pixels[start + 1])
                + 77 * u64::from(pixels[start + 2])
                + 128)
                >> 8;
            sum[segment] += y_luma;
            count[segment] += 1;
        }
    }
    (
        sum[0] as f32 / count[0].max(1) as f32,
        sum[1] as f32 / count[1].max(1) as f32,
    )
}

fn compose_with_plate(plate: &mut CleanPlate, raw: &[u8], [left, top, right, bottom]: [i32; 4]) {
    let stride = plate.geometry.screen.row_bytes();
    for (y, (dest, src)) in plate
        .bgra
        .chunks_exact_mut(stride)
        .zip(raw.chunks_exact(stride))
        .enumerate()
    {
        if y < top as usize || y >= bottom as usize {
            dest.copy_from_slice(src);
        } else {
            let left = left as usize * 4;
            let right = right as usize * 4;
            dest[..left].copy_from_slice(&src[..left]);
            dest[right..].copy_from_slice(&src[right..]);
        }
    }
}

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: HDC, flags: u32) -> BOOL;
}

const PW_RENDERFULLCONTENT: u32 = 2;

#[derive(Clone, Copy)]
struct BehindRequest {
    tile: ScreenRect,
    monitor: ScreenRect,
    island_hwnd: isize,
    excluded: [isize; 4],
    seq: u64,
}

struct CachedTile {
    rect: ScreenRect,
    bgra: Vec<u8>,
}

#[derive(Default)]
struct BehindShared {
    request: Option<BehindRequest>,
    latest: Option<CachedTile>,
    seq: u64,
}

struct BehindCompositor {
    shared: Arc<(Mutex<BehindShared>, Condvar)>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    last_trigger: Option<Instant>,
}

impl Drop for BehindCompositor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.shared.1.notify_all();
        let _ = self.worker.take();
    }
}

impl BehindCompositor {
    fn spawn() -> Self {
        let shared = Arc::new((Mutex::new(BehindShared::default()), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_shared = Arc::clone(&shared);
        let worker_stop = Arc::clone(&stop);
        let worker = std::thread::Builder::new()
            .name("auralsle-backdrop-behind".into())
            .spawn(move || behind_worker_loop(worker_shared, worker_stop))
            .ok();
        log("桌面后方实时合成会话已启动（允许截图采集模式）");
        Self {
            shared,
            stop,
            worker,
            last_trigger: None,
        }
    }

    fn poll_crop(
        &mut self,
        crop: ScreenRect,
        monitor: ScreenRect,
        island_hwnd: isize,
        excluded: [isize; 4],
    ) -> Option<Vec<u8>> {
        let now = Instant::now();
        let mut guard = self.shared.0.lock().ok()?;
        let covers_now = guard
            .latest
            .as_ref()
            .is_some_and(|tile| tile.rect.contains_rect(crop));
        let due = !covers_now
            || self
                .last_trigger
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(64));
        if due {
            let next_tile = guard
                .latest
                .as_ref()
                .filter(|tile| tile.rect.contains_rect(crop))
                .map(|tile| tile.rect)
                .or_else(|| crop.padded_in(monitor))
                .unwrap_or(crop);
            guard.seq = guard.seq.wrapping_add(1);
            let seq = guard.seq;
            guard.request = Some(BehindRequest {
                tile: next_tile,
                monitor,
                island_hwnd,
                excluded,
                seq,
            });
            self.last_trigger = Some(now);
            self.shared.1.notify_one();
        }
        guard
            .latest
            .as_ref()
            .and_then(|tile| crop_bgra_tile(tile.rect, &tile.bgra, crop))
    }
}

struct WallpaperCache {
    monitor: ScreenRect,
    path: String,
    modified: Option<SystemTime>,
    bgra: Vec<u8>,
    last_check: Instant,
}

struct ScratchDib {
    width: i32,
    height: i32,
    screen: HDC,
    memory: HDC,
    bitmap: HGDIOBJ,
    bits: *mut u8,
}

impl Drop for ScratchDib {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap);
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            if !self.screen.is_invalid() {
                let _ = ReleaseDC(None, self.screen);
            }
        }
    }
}

impl ScratchDib {
    fn ensure(&mut self, width: i32, height: i32) -> bool {
        if width <= 0 || height <= 0 {
            return false;
        }
        // 使用严格匹配窗口尺寸的 DIB，杜绝跨窗口尺寸错配与旧显存残留花屏。
        if self.width == width && self.height == height && !self.bits.is_null() && !self.memory.is_invalid() {
            return true;
        }
        unsafe {
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap);
                self.bitmap = HGDIOBJ::default();
            }
            self.bits = std::ptr::null_mut();
            self.width = 0;
            self.height = 0;
            if self.screen.is_invalid() {
                self.screen = GetDC(None);
                if self.screen.is_invalid() {
                    return false;
                }
            }
            if self.memory.is_invalid() {
                self.memory = CreateCompatibleDC(self.screen);
                if self.memory.is_invalid() {
                    return false;
                }
            }
            let target_w = width.min(8192);
            let target_h = height.min(8192);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: target_w,
                    biHeight: -target_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(self.memory, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                return false;
            };
            let hobj = HGDIOBJ(bmp.0);
            if SelectObject(self.memory, hobj).is_invalid() || bits.is_null() {
                let _ = DeleteObject(hobj);
                return false;
            }
            self.bitmap = hobj;
            self.bits = bits.cast::<u8>();
            self.width = target_w;
            self.height = target_h;
            true
        }
    }

    fn clear_zero(&self, width: i32, height: i32) {
        if self.bits.is_null() || self.width <= 0 || height <= 0 {
            return;
        }
        let copy_w = width.min(self.width).max(0) as usize;
        let copy_h = height.min(self.height).max(0) as usize;
        let full_row = self.width as usize * 4;
        let row_bytes = copy_w * 4;
        unsafe {
            for y in 0..copy_h {
                std::ptr::write_bytes(self.bits.add(y * full_row), 0, row_bytes);
            }
        }
    }
}

fn desktop_bgra_fallback() -> [u8; 4] {
    let rgb = unsafe { GetSysColor(COLOR_DESKTOP) };
    let r = (rgb & 0xFF) as u8;
    let g = ((rgb >> 8) & 0xFF) as u8;
    let b = ((rgb >> 16) & 0xFF) as u8;
    [b, g, r, 255]
}

fn read_wallpaper_path() -> Option<String> {
    let mut buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            Default::default(),
        )
    };
    if ok.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!path.is_empty()).then_some(path)
}

fn build_wallpaper_bgra(monitor: ScreenRect) -> (String, Option<SystemTime>, Vec<u8>) {
    let path = read_wallpaper_path().unwrap_or_default();
    let modified = (!path.is_empty())
        .then(|| std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()))
        .flatten();
    let dst_w = monitor.width.max(1) as u32;
    let dst_h = monitor.height.max(1) as u32;
    if !path.is_empty() {
        if let Ok(img) = image::open(&path) {
            let rgba = img.to_rgba8();
            let src_w = rgba.width().max(1) as f32;
            let src_h = rgba.height().max(1) as f32;
            let scale = (dst_w as f32 / src_w).max(dst_h as f32 / src_h);
            let scaled_w = src_w * scale;
            let scaled_h = src_h * scale;
            let off_x = ((scaled_w - dst_w as f32) * 0.5) / scale;
            let off_y = ((scaled_h - dst_h as f32) * 0.5) / scale;
            let inv_scale = 1.0 / scale;
            let src_raw = rgba.as_raw();
            let sw = rgba.width() as i32;
            let sh = rgba.height() as i32;
            let mut out = vec![0u8; dst_w as usize * dst_h as usize * 4];
            for y in 0..dst_h as i32 {
                let sy_f = (y as f32 + 0.5) * inv_scale + off_y - 0.5;
                let y0 = (sy_f.floor() as i32).clamp(0, sh - 1);
                let y1 = (y0 + 1).clamp(0, sh - 1);
                let fy = (sy_f - sy_f.floor()).clamp(0.0, 1.0);
                for x in 0..dst_w as i32 {
                    let sx_f = (x as f32 + 0.5) * inv_scale + off_x - 0.5;
                    let x0 = (sx_f.floor() as i32).clamp(0, sw - 1);
                    let x1 = (x0 + 1).clamp(0, sw - 1);
                    let fx = (sx_f - sx_f.floor()).clamp(0.0, 1.0);
                    let i00 = ((y0 * sw + x0) * 4) as usize;
                    let i10 = ((y0 * sw + x1) * 4) as usize;
                    let i01 = ((y1 * sw + x0) * 4) as usize;
                    let i11 = ((y1 * sw + x1) * 4) as usize;
                    let sample = |ch: usize| -> u8 {
                        let c00 = src_raw[i00 + ch] as f32;
                        let c10 = src_raw[i10 + ch] as f32;
                        let c01 = src_raw[i01 + ch] as f32;
                        let c11 = src_raw[i11 + ch] as f32;
                        let top = c00 + (c10 - c00) * fx;
                        let bot = c01 + (c11 - c01) * fx;
                        (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8
                    };
                    let d = ((y as usize * dst_w as usize) + x as usize) * 4;
                    out[d] = sample(2);
                    out[d + 1] = sample(1);
                    out[d + 2] = sample(0);
                    out[d + 3] = 255;
                }
            }
            return (path, modified, out);
        }
    }
    let fill = desktop_bgra_fallback();
    let mut out = vec![0u8; dst_w as usize * dst_h as usize * 4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&fill);
    }
    (path, modified, out)
}

fn fill_wallpaper_tile(
    cache: &mut Option<WallpaperCache>,
    monitor: ScreenRect,
    tile: ScreenRect,
    dest: &mut [u8],
) {
    let now = Instant::now();
    let needs_refresh = match cache {
        Some(existing) if existing.monitor == monitor => {
            if now.saturating_duration_since(existing.last_check) >= Duration::from_secs(3) {
                existing.last_check = now;
                let path = read_wallpaper_path().unwrap_or_default();
                let modified = (!path.is_empty())
                    .then(|| std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()))
                    .flatten();
                path != existing.path || modified != existing.modified
            } else {
                false
            }
        }
        _ => true,
    };
    if needs_refresh {
        let (path, modified, bgra) = build_wallpaper_bgra(monitor);
        *cache = Some(WallpaperCache {
            monitor,
            path,
            modified,
            bgra,
            last_check: now,
        });
    }
    let Some(wp) = cache.as_ref() else { return; };
    if let Some(cropped) = crop_bgra_tile(wp.monitor, &wp.bgra, tile) {
        if cropped.len() == dest.len() {
            dest.copy_from_slice(&cropped);
        }
    } else {
        let fill = desktop_bgra_fallback();
        for px in dest.chunks_exact_mut(4) {
            px.copy_from_slice(&fill);
        }
    }
}

fn window_class_name(hwnd: HWND) -> String {
    let mut cls = [0u16; 96];
    let len = unsafe { GetClassNameW(hwnd, &mut cls) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&cls[..(len as usize).min(cls.len())])
}

struct BehindWindowEntry {
    hwnd: HWND,
    win_rect: RECT,
    ext_rect: RECT,
    inter: RECT,
    ex_style: u32,
    uniform_alpha: u8,
    same_process: bool,
}

fn collect_windows_below(
    island_hwnd: HWND,
    excluded: [isize; 4],
    tile: ScreenRect,
) -> Vec<BehindWindowEntry> {
    let mut result = Vec::new();
    let self_pid = std::process::id();
    let tile_right = tile.x + tile.width;
    let tile_bottom = tile.y + tile.height;
    let mut cur = island_hwnd;
    let mut steps = 0usize;
    while steps < 256 {
        steps += 1;
        let Ok(next) = (unsafe { GetWindow(cur, GW_HWNDNEXT) }) else {
            break;
        };
        cur = next;
        if cur.0.is_null() {
            break;
        }
        let raw_hwnd = cur.0 as isize;
        if excluded.contains(&raw_hwnd) {
            continue;
        }
        unsafe {
            if !IsWindowVisible(cur).as_bool() || IsIconic(cur).as_bool() {
                continue;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(cur, Some(&mut pid));
            let same_process = pid == self_pid;
            let ex_style = GetWindowLongW(cur, GWL_EXSTYLE) as u32;
            // 同进程内仅跳过隐藏辅助/ToolWindow，保留「灵屿 AuraIsle 设置」和「邮件阅读」等独立实体窗口。
            if same_process && (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                continue;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(
                cur,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                continue;
            }
            let cls = window_class_name(cur);
            if matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "tooltips_class32"
                    | "EdgeUiInputTopWndClass"
                    | "EdgeUiInputWndClass"
                    | "MSCTFIME UI"
                    | "IME"
            ) {
                continue;
            }
            let is_layered = (ex_style & WS_EX_LAYERED.0) != 0;
            if (ex_style & WS_EX_TRANSPARENT.0) != 0 && (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
                continue;
            }
            let mut uniform_alpha = 255u8;
            if is_layered {
                let mut key = COLORREF::default();
                let mut alpha = 255u8;
                let mut flags = Default::default();
                if GetLayeredWindowAttributes(
                    cur,
                    Some(&mut key),
                    Some(&mut alpha),
                    Some(&mut flags),
                )
                .is_ok()
                    && (flags.0 & LWA_ALPHA.0) != 0
                {
                    if alpha == 0 {
                        continue;
                    }
                    uniform_alpha = alpha;
                }
            }
            let mut win_rect = RECT::default();
            if GetWindowRect(cur, &mut win_rect).is_err() {
                continue;
            }
            let win_w = win_rect.right - win_rect.left;
            let win_h = win_rect.bottom - win_rect.top;
            if win_w <= 0 || win_h <= 0 || win_w > 8192 || win_h > 8192 {
                continue;
            }
            let mut ext_rect = RECT::default();
            if DwmGetWindowAttribute(
                cur,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut ext_rect as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            )
            .is_err()
                || ext_rect.right <= ext_rect.left
                || ext_rect.bottom <= ext_rect.top
            {
                ext_rect = win_rect;
            }
            let inter = RECT {
                left: ext_rect.left.max(tile.x),
                top: ext_rect.top.max(tile.y),
                right: ext_rect.right.min(tile_right),
                bottom: ext_rect.bottom.min(tile_bottom),
            };
            if inter.right <= inter.left || inter.bottom <= inter.top {
                continue;
            }
            result.push(BehindWindowEntry {
                hwnd: cur,
                win_rect,
                ext_rect,
                inter,
                ex_style,
                uniform_alpha,
                same_process,
            });
        }
    }
    result.reverse();
    result
}

struct WgcWindowDevice {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    interop_device: IDirect3DDevice,
    _apartment: Apartment,
}

impl WgcWindowDevice {
    fn new() -> windows::core::Result<Self> {
        let apartment = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Err(err) if err.code() == RPC_E_CHANGED_MODE => unsafe {
                RoInitialize(RO_INIT_SINGLETHREADED)
            },
            result => result,
        }
        .map(|()| Apartment)?;
        unsafe {
            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or(E_FAIL)?;
            let context = context.ok_or(E_FAIL)?;
            let dxgi: IDXGIDevice = device.cast()?;
            let interop_device: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            Ok(Self {
                device,
                context,
                interop_device,
                _apartment: apartment,
            })
        }
    }
}

struct WindowWgc {
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    latest: Option<Direct3D11CaptureFrame>,
    pool_size: (i32, i32),
    staging: Option<((i32, i32), ID3D11Texture2D)>,
    cached_crop: Option<((i32, i32), Vec<u8>)>,
}

impl Drop for WindowWgc {
    fn drop(&mut self) {
        if let Some(frame) = self.latest.take() {
            let _ = frame.Close();
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl WindowWgc {
    fn new(shared: &WgcWindowDevice, hwnd: HWND) -> windows::core::Result<Self> {
        unsafe {
            let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd)?;
            let size = item.Size()?;
            if size.Width <= 0 || size.Height <= 0 {
                return Err(Error::from(E_FAIL));
            }
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &shared.interop_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;
            Ok(Self {
                _item: item,
                pool,
                session,
                latest: None,
                pool_size: (size.Width, size.Height),
                staging: None,
                cached_crop: None,
            })
        }
    }

    fn read_region(
        &mut self,
        shared: &WgcWindowDevice,
        entry: &BehindWindowEntry,
    ) -> windows::core::Result<Option<((i32, i32), &[u8])>> {
        let mut fresh = false;
        let max_tries = if self.latest.is_none() { 5 } else { 2 };
        for attempt in 0..max_tries {
            match self.pool.TryGetNextFrame() {
                Ok(frame) => {
                    fresh = true;
                    if let Some(old) = self.latest.replace(frame) {
                        let _ = old.Close();
                    }
                    if max_tries > 2 && attempt >= 1 {
                        break;
                    }
                }
                Err(err) if err.code() == S_OK => {
                    if self.latest.is_none() && attempt + 1 < max_tries {
                        std::thread::sleep(Duration::from_millis(4));
                        continue;
                    }
                    break;
                }
                Err(err) => return Err(err),
            }
        }
        let Some(frame) = &self.latest else {
            return Ok(None);
        };
        let csz = frame.ContentSize()?;
        if csz.Width <= 0 || csz.Height <= 0 {
            return Ok(None);
        }
        if (csz.Width, csz.Height) != self.pool_size {
            self.pool_size = (csz.Width, csz.Height);
            let _ = self.pool.Recreate(
                &shared.interop_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                csz,
            );
            return Ok(None);
        }
        let ext_w = entry.ext_rect.right - entry.ext_rect.left;
        let ext_h = entry.ext_rect.bottom - entry.ext_rect.top;
        let (base_left, base_top) =
            if (csz.Width - ext_w).abs() <= 2 && (csz.Height - ext_h).abs() <= 2 {
                (entry.ext_rect.left, entry.ext_rect.top)
            } else {
                (entry.win_rect.left, entry.win_rect.top)
            };
        let sx = (entry.inter.left - base_left).clamp(0, csz.Width - 1);
        let sy = (entry.inter.top - base_top).clamp(0, csz.Height - 1);
        let cw = (entry.inter.right - entry.inter.left)
            .min(csz.Width - sx)
            .max(0);
        let ch = (entry.inter.bottom - entry.inter.top)
            .min(csz.Height - sy)
            .max(0);
        if cw <= 0 || ch <= 0 {
            return Ok(None);
        }
        if !fresh && self.cached_crop.as_ref().is_some_and(|(sz, _)| *sz == (cw, ch)) {
            return Ok(self
                .cached_crop
                .as_ref()
                .map(|(sz, buf)| (*sz, buf.as_slice())));
        }
        let target_sz = (cw, ch);
        if self.staging.as_ref().is_none_or(|(s, _)| *s != target_sz) {
            self.staging = Some((target_sz, new_staging(&shared.device, target_sz)?));
        }
        let (_, staging) = self.staging.as_ref().unwrap();
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let src_box = D3D11_BOX {
            left: sx as u32,
            top: sy as u32,
            right: (sx + cw) as u32,
            bottom: (sy + ch) as u32,
            front: 0,
            back: 1,
        };
        let row_bytes = cw as usize * 4;
        let mut pixels = vec![0u8; row_bytes * ch as usize];
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            shared
                .context
                .CopySubresourceRegion(staging, 0, 0, 0, 0, &texture, 0, Some(&src_box));
            shared
                .context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let valid = !mapped.pData.is_null() && pitch >= row_bytes;
            if valid {
                for (row, dest) in pixels.chunks_exact_mut(row_bytes).enumerate() {
                    let from = (mapped.pData as *const u8).add(row * pitch);
                    dest.copy_from_slice(std::slice::from_raw_parts(from, row_bytes));
                }
            }
            shared.context.Unmap(staging, 0);
            if !valid {
                return Err(Error::from(E_FAIL));
            }
        }
        self.cached_crop = Some((target_sz, pixels));
        Ok(self
            .cached_crop
            .as_ref()
            .map(|(sz, buf)| (*sz, buf.as_slice())))
    }
}

fn blit_bgra_region(
    dest: &mut [u8],
    tile: ScreenRect,
    inter: RECT,
    src_bytes: &[u8],
    src_w: usize,
    src_h: usize,
    src_stride: usize,
    is_layered: bool,
    uniform_alpha: u8,
) {
    let dst_x0 = (inter.left - tile.x).max(0) as usize;
    let dst_y0 = (inter.top - tile.y).max(0) as usize;
    let copy_w = src_w.min((tile.width as usize).saturating_sub(dst_x0));
    let copy_h = src_h.min((tile.height as usize).saturating_sub(dst_y0));
    let dest_stride = tile.row_bytes();
    for row in 0..copy_h {
        let s_off = row * src_stride;
        if s_off + copy_w * 4 > src_bytes.len() {
            break;
        }
        let src_slice = &src_bytes[s_off..s_off + copy_w * 4];
        let d_off = (dst_y0 + row) * dest_stride + dst_x0 * 4;
        if d_off + copy_w * 4 > dest.len() {
            break;
        }
        let dst_slice = &mut dest[d_off..d_off + copy_w * 4];
        if !is_layered && uniform_alpha == 255 {
            dst_slice.copy_from_slice(src_slice);
            for px in dst_slice.chunks_exact_mut(4) {
                px[3] = 255;
            }
        } else if uniform_alpha < 255 {
            let a = uniform_alpha as u16;
            let inv = 255 - a;
            for (d, s) in dst_slice.chunks_exact_mut(4).zip(src_slice.chunks_exact(4)) {
                d[0] = ((d[0] as u16 * inv + s[0] as u16 * a) / 255) as u8;
                d[1] = ((d[1] as u16 * inv + s[1] as u16 * a) / 255) as u8;
                d[2] = ((d[2] as u16 * inv + s[2] as u16 * a) / 255) as u8;
                d[3] = 255;
            }
        } else {
            for (d, s) in dst_slice.chunks_exact_mut(4).zip(src_slice.chunks_exact(4)) {
                let a = s[3] as u16;
                if a == 0 {
                    continue;
                }
                if a == 255 {
                    d[0] = s[0];
                    d[1] = s[1];
                    d[2] = s[2];
                    d[3] = 255;
                } else {
                    let inv = 255 - a;
                    d[0] = (s[0] as u16 + (d[0] as u16 * inv) / 255).min(255) as u8;
                    d[1] = (s[1] as u16 + (d[1] as u16 * inv) / 255).min(255) as u8;
                    d[2] = (s[2] as u16 + (d[2] as u16 * inv) / 255).min(255) as u8;
                    d[3] = 255;
                }
            }
        }
    }
}

fn fill_solid_region(dest: &mut [u8], tile: ScreenRect, inter: RECT, bgra: [u8; 4]) {
    let dst_x0 = (inter.left - tile.x).max(0) as usize;
    let dst_y0 = (inter.top - tile.y).max(0) as usize;
    let copy_w = ((inter.right - inter.left).max(0) as usize)
        .min((tile.width as usize).saturating_sub(dst_x0));
    let copy_h = ((inter.bottom - inter.top).max(0) as usize)
        .min((tile.height as usize).saturating_sub(dst_y0));
    let dest_stride = tile.row_bytes();
    for row in 0..copy_h {
        let d_off = (dst_y0 + row) * dest_stride + dst_x0 * 4;
        if d_off + copy_w * 4 > dest.len() {
            break;
        }
        for px in dest[d_off..d_off + copy_w * 4].chunks_exact_mut(4) {
            px.copy_from_slice(&bgra);
        }
    }
}

fn composite_windows_below(
    island_hwnd: HWND,
    excluded: [isize; 4],
    tile: ScreenRect,
    scratch: &mut ScratchDib,
    wgc_dev: Option<&WgcWindowDevice>,
    wgc_map: &mut HashMap<isize, WindowWgc>,
    dest: &mut [u8],
) {
    let entries = collect_windows_below(island_hwnd, excluded, tile);
    let visible_set: HashSet<isize> = entries.iter().map(|e| e.hwnd.0 as isize).collect();
    wgc_map.retain(|k, _| visible_set.contains(k));

    for entry in entries {
        let key = entry.hwnd.0 as isize;
        let is_layered = (entry.ex_style & WS_EX_LAYERED.0) != 0;
        let use_wgc_only = entry.same_process || wgc_map.contains_key(&key);
        if use_wgc_only {
            let mut captured = false;
            if let Some(dev) = wgc_dev {
                if !wgc_map.contains_key(&key) {
                    if wgc_map.len() >= 4 {
                        if let Some(drop_k) = wgc_map.keys().copied().next() {
                            wgc_map.remove(&drop_k);
                        }
                    }
                    if let Ok(sess) = WindowWgc::new(dev, entry.hwnd) {
                        wgc_map.insert(key, sess);
                    }
                }
                let mut drop_sess = false;
                if let Some(sess) = wgc_map.get_mut(&key) {
                    match sess.read_region(dev, &entry) {
                        Ok(Some(((cw, ch), bytes))) => {
                            let cw = cw.max(0) as usize;
                            let ch = ch.max(0) as usize;
                            blit_bgra_region(
                                dest,
                                tile,
                                entry.inter,
                                bytes,
                                cw,
                                ch,
                                cw * 4,
                                is_layered,
                                entry.uniform_alpha,
                            );
                            captured = true;
                        }
                        Ok(None) => {}
                        Err(_) => {
                            drop_sess = true;
                        }
                    }
                }
                if drop_sess {
                    wgc_map.remove(&key);
                }
            }
            if !captured && entry.same_process {
                // 同进程窗口等待首帧 WGC 时先填充中性深底，防止墙纸穿透闪烁。
                fill_solid_region(dest, tile, entry.inter, [32, 29, 27, 255]);
            }
            continue;
        }

        let win_w = entry.win_rect.right - entry.win_rect.left;
        let win_h = entry.win_rect.bottom - entry.win_rect.top;
        if !scratch.ensure(win_w, win_h) {
            continue;
        }
        // 每帧 PrintWindow 前一律清零整块草稿，彻底消除旧显存/随机像素导致的条纹花屏。
        scratch.clear_zero(win_w, win_h);
        let ok = unsafe { PrintWindow(entry.hwnd, scratch.memory, PW_RENDERFULLCONTENT) }.as_bool();
        unsafe {
            let _ = GdiFlush();
        }
        let src_x0 = (entry.inter.left - entry.win_rect.left).max(0) as usize;
        let src_y0 = (entry.inter.top - entry.win_rect.top).max(0) as usize;
        let copy_w = (entry.inter.right - entry.inter.left)
            .min(win_w - src_x0 as i32)
            .max(0) as usize;
        let copy_h = (entry.inter.bottom - entry.inter.top)
            .min(win_h - src_y0 as i32)
            .max(0) as usize;
        if copy_w == 0 || copy_h == 0 {
            continue;
        }

        let src_stride = scratch.width as usize * 4;
        let mut all_zero = true;
        if ok {
            let step_y = (copy_h / 8).max(1);
            let step_x = (copy_w / 8).max(1);
            'probe: for r in (0..copy_h).step_by(step_y) {
                let row_ptr = unsafe { scratch.bits.add((src_y0 + r) * src_stride + src_x0 * 4) };
                let row_slice = unsafe { std::slice::from_raw_parts(row_ptr, copy_w * 4) };
                for x in (0..copy_w).step_by(step_x) {
                    let o = x * 4;
                    if (row_slice[o] | row_slice[o + 1] | row_slice[o + 2] | row_slice[o + 3]) != 0 {
                        all_zero = false;
                        break 'probe;
                    }
                }
            }
        }
        if !ok || all_zero {
            if let Some(dev) = wgc_dev {
                if wgc_map.len() < 4 {
                    if let Ok(mut sess) = WindowWgc::new(dev, entry.hwnd) {
                        if let Ok(Some(((cw, ch), bytes))) = sess.read_region(dev, &entry) {
                            let cw = cw.max(0) as usize;
                            let ch = ch.max(0) as usize;
                            blit_bgra_region(
                                dest,
                                tile,
                                entry.inter,
                                bytes,
                                cw,
                                ch,
                                cw * 4,
                                is_layered,
                                entry.uniform_alpha,
                            );
                        }
                        wgc_map.insert(key, sess);
                    }
                }
            }
            continue;
        }

        let buf_offset = src_y0 * src_stride + src_x0 * 4;
        let total_slice_bytes = unsafe {
            std::slice::from_raw_parts(
                scratch.bits.add(buf_offset),
                (copy_h - 1) * src_stride + copy_w * 4,
            )
        };
        blit_bgra_region(
            dest,
            tile,
            entry.inter,
            total_slice_bytes,
            copy_w,
            copy_h,
            src_stride,
            is_layered,
            entry.uniform_alpha,
        );
    }
}

fn behind_worker_loop(shared: Arc<(Mutex<BehindShared>, Condvar)>, stop: Arc<AtomicBool>) {
    let wgc_dev = WgcWindowDevice::new().ok();
    let mut wgc_map: HashMap<isize, WindowWgc> = HashMap::new();
    let mut wallpaper: Option<WallpaperCache> = None;
    let mut scratch = ScratchDib {
        width: 0,
        height: 0,
        screen: HDC::default(),
        memory: HDC::default(),
        bitmap: HGDIOBJ::default(),
        bits: std::ptr::null_mut(),
    };
    let mut handled_seq = 0u64;
    while !stop.load(Ordering::Acquire) {
        let req = {
            let Ok(mut guard) = shared.0.lock() else { break; };
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                if guard.request.as_ref().is_some_and(|r| r.seq != handled_seq) {
                    break guard.request;
                }
                let Ok((g, _)) = shared.1.wait_timeout(guard, Duration::from_millis(120)) else {
                    break None;
                };
                guard = g;
            }
        };
        let Some(req) = req else { continue; };
        handled_seq = req.seq;
        let mut dest = vec![0u8; req.tile.row_bytes() * req.tile.height as usize];
        fill_wallpaper_tile(&mut wallpaper, req.monitor, req.tile, &mut dest);
        let hwnd = HWND(req.island_hwnd as *mut std::ffi::c_void);
        if !hwnd.0.is_null() {
            composite_windows_below(
                hwnd,
                req.excluded,
                req.tile,
                &mut scratch,
                wgc_dev.as_ref(),
                &mut wgc_map,
                &mut dest,
            );
        }
        if let Ok(mut guard) = shared.0.lock() {
            guard.latest = Some(CachedTile {
                rect: req.tile,
                bgra: dest,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    fn geometry() -> Geometry {
        Geometry::from_rects(
            Rect::from_min_max(pos2(20.0, 8.0), pos2(80.0, 32.0)),
            Rect::from_min_max(pos2(10.2, 4.7), pos2(90.4, 40.0)),
            (-1200, 200),
            1.5,
        )
        .unwrap()
    }

    fn plate(geometry: Geometry) -> CleanPlate {
        let screen = geometry.screen;
        CleanPlate {
            geometry,
            bgra: vec![77; screen.row_bytes() * screen.height as usize],
            brightness: 0.3,
            revision: 1,
        }
    }

    #[test]
    fn geometry_maps_fractional_points_to_monitor_pixels() {
        let geometry = geometry();
        assert_eq!(
            geometry.screen,
            ScreenRect {
                x: -1185,
                y: 207,
                width: 121,
                height: 53
            }
        );
        assert_eq!(geometry.body, [15.0, 5.0, 90.0, 36.0]);
        let monitor = ScreenRect {
            x: -1920,
            y: 100,
            width: 1920,
            height: 1080,
        };
        let crop = geometry.screen.source_box(monitor).unwrap();
        assert_eq!(
            [crop.left, crop.top, crop.right, crop.bottom],
            [735, 107, 856, 160]
        );
        let outside = ScreenRect {
            x: -1930,
            ..geometry.screen
        };
        assert!(outside.source_box(monitor).is_none());
    }

    #[test]
    fn theme_sampling_stays_anchored_when_body_height_changes() {
        let mut geometry = geometry();
        geometry.screen.height = 300;
        let before = geometry.theme_bounds();
        geometry.body[3] *= 3.0;
        assert_eq!(before, geometry.theme_bounds());
    }

    #[test]
    fn resizing_invalidates_previous_plate_while_waiting_for_pixels() {
        let mut geometry = geometry();
        let mut backdrop = Backdrop {
            plate: Some(plate(geometry)),
            ..Default::default()
        };
        backdrop.next_topology_check = Some(Instant::now() + Duration::from_secs(60));
        backdrop.settle_until = backdrop.next_topology_check;
        geometry.screen.width += 1;
        assert!(backdrop
            .capture(geometry, CaptureMode::Wgc)
            .unwrap()
            .is_none());
    }

    #[test]
    fn failed_capture_discards_plate_and_stays_disabled() {
        let geometry = geometry();
        let mut backdrop = Backdrop {
            plate: Some(plate(geometry)),
            ..Default::default()
        };
        backdrop.fail("测试抓屏失败".into());
        assert!(backdrop.plate.is_none());
        assert!(backdrop.source.is_none());
        assert!(matches!(
            backdrop.capture(geometry, CaptureMode::Wgc),
            Err("测试抓屏失败")
        ));
    }

    #[test]
    fn behind_window_tile_crop_aligns_to_exact_screen_rect() {
        let tile = ScreenRect {
            x: -100,
            y: 50,
            width: 8,
            height: 6,
        };
        let mut bgra = vec![0u8; tile.row_bytes() * tile.height as usize];
        for y in 0..tile.height {
            for x in 0..tile.width {
                let i = (y * tile.width + x) as usize * 4;
                bgra[i] = (x + 10) as u8;
                bgra[i + 1] = (y + 20) as u8;
                bgra[i + 2] = 99;
                bgra[i + 3] = 255;
            }
        }
        let crop = ScreenRect {
            x: -98,
            y: 52,
            width: 3,
            height: 2,
        };
        let out = crop_bgra_tile(tile, &bgra, crop).unwrap();
        assert_eq!(out.len(), crop.row_bytes() * crop.height as usize);
        assert_eq!(&out[0..4], &[12, 22, 99, 255]);
        assert_eq!(&out[crop.row_bytes()..crop.row_bytes() + 4], &[12, 23, 99, 255]);
        let outside = ScreenRect {
            x: -101,
            y: 52,
            width: 3,
            height: 2,
        };
        assert!(crop_bgra_tile(tile, &bgra, outside).is_none());
    }

    #[test]
    fn compositing_never_writes_gdi_pixels_inside_the_island() {
        let geometry = geometry();
        let mut plate = plate(geometry);
        let raw = vec![23; plate.bgra.len()];
        compose_with_plate(&mut plate, &raw, [2, 1, 8, 3]);
        let row = geometry.screen.row_bytes();
        assert_eq!(plate.bgra[0], 23);
        assert_eq!(plate.bgra[row + 4], 23);
        assert_eq!(plate.bgra[row + 8], 77);
        assert_eq!(plate.bgra[row * 2 + 7 * 4], 77);
        assert_eq!(plate.bgra[row * 2 + 8 * 4], 23);
        assert_eq!(plate.bgra[row * 3 + 8], 23);
    }

    #[test]
    fn capture_timeout_retries_without_disabling_and_accepts_a_later_frame() {
        let mut backdrop = Backdrop::default();
        let geometry = geometry();
        let mut start = Instant::now();
        for delay_ms in [500, 1000, 2000, 4000, 8000, 8000] {
            backdrop.apply_sample(geometry, start, None);
            let timeout = start + Duration::from_secs(2);
            backdrop.apply_sample(geometry, timeout, None);
            let retry = backdrop.retry_at().expect("超时后应延迟重建会话");
            assert_eq!(retry - timeout, Duration::from_millis(delay_ms));
            assert!(backdrop.current(geometry).is_none());
            start = retry;
        }
        let pixels = plate(geometry).bgra;
        backdrop.apply_sample(geometry, start, Some(pixels));
        backdrop.apply_sample(geometry, start + Duration::from_secs(60), None);
        assert!(backdrop.retry_at().is_none());
        assert_eq!(backdrop.retry_delay, Duration::ZERO);
        assert!(backdrop.current(geometry).is_some());
    }

    #[test]
    fn rejected_frames_time_out_and_a_clean_frame_restores_the_material() {
        let geometry = geometry();
        let mut backdrop = Backdrop::default();
        let start = Instant::now();
        let [left, top, right, bottom] = geometry.island_bounds();
        let stride = geometry.screen.row_bytes();
        let mut pixels = vec![255; stride * geometry.screen.height as usize];
        for y in top..bottom {
            let row = y as usize * stride;
            pixels[row + left as usize * 4..row + right as usize * 4].fill(0);
        }
        backdrop.apply_sample(geometry, start, Some(pixels.clone()));
        assert!(backdrop.saw_rejected_frame);
        assert!(backdrop.current(geometry).is_none());
        let timeout = start + Duration::from_secs(2);
        backdrop.apply_sample(geometry, timeout, Some(pixels));
        let retry = backdrop.retry_at().expect("持续收到疑似污染帧也应进入重试");
        assert!(backdrop.current(geometry).is_none());

        backdrop.apply_sample(geometry, retry, Some(plate(geometry).bgra));
        assert!(backdrop.current(geometry).is_some());
        assert!(backdrop.retry_at().is_none());
    }
}
