//! #5 真·重力桌宠物理沙盒 & 窗口站立
//! 枚举桌面可见非最小化顶层窗口的标题栏边缘与任务栏顶部，让拖拽放开的岛仔受重力落到窗口上散步/坐着荡腿，
//! 窗口移动时跟随，最小化或关闭时自然坠落回下一层窗口或任务栏。

use eframe::egui::Rect;

#[derive(Clone, Debug, PartialEq)]
pub struct WindowLedge {
    pub hwnd: isize,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerchState {
    FreeAir,
    PerchedWindow(isize),
    OnTaskbar,
}

#[derive(Clone, Debug)]
pub struct SandboxPhysics {
    pub vx: f32,
    pub vy: f32,
    pub perch: PerchState,
    pub walk_dir: f32,
    pub walk_timer: f32,
    pub sitting: bool,
    pub sit_timer: f32,
    pub last_window_origin: Option<(f32, f32)>,
}

impl Default for SandboxPhysics {
    fn default() -> Self {
        Self {
            vx: 0.0,
            vy: 0.0,
            perch: PerchState::FreeAir,
            walk_dir: 1.0,
            walk_timer: 2.5,
            sitting: false,
            sit_timer: 0.0,
            last_window_origin: None,
        }
    }
}

const GRAVITY: f32 = 1280.0;
const WALK_SPEED: f32 = 34.0;
const PET_HALF_H: f32 = 20.0;
const PET_MARGIN_X: f32 = 22.0;

impl SandboxPhysics {
    pub fn reset_on_drag(&mut self) {
        self.vx = 0.0;
        self.vy = 0.0;
        self.perch = PerchState::FreeAir;
        self.sitting = false;
        self.last_window_origin = None;
    }

    /// 推进一帧重力与窗口站立物理。`pos` 为逻辑桌面坐标（岛仔中心点）。
    pub fn step(
        &mut self,
        pos: &mut [f32; 2],
        dt: f32,
        bounds: Rect,
        ledges: &[WindowLedge],
        taskbar_y: f32,
        allow_perch: bool,
    ) {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return;
        }
        let floor_y = (taskbar_y - PET_HALF_H).min(bounds.bottom() - PET_HALF_H);

        // 1) 若正在某扇窗口上站立，同步窗口移动；窗口消失/最小化则转为自由落体
        if allow_perch {
            if let PerchState::PerchedWindow(hwnd) = self.perch {
                if let Some(ledge) = ledges.iter().find(|l| l.hwnd == hwnd) {
                    if let Some((prev_l, prev_t)) = self.last_window_origin {
                        pos[0] += ledge.left - prev_l;
                        pos[1] += ledge.top - prev_t;
                    }
                    self.last_window_origin = Some((ledge.left, ledge.top));
                    let target_y = ledge.top - PET_HALF_H;
                    pos[1] = target_y;
                    self.vy = 0.0;
                    self.walk_or_sit(pos, dt, ledge.left + PET_MARGIN_X, ledge.right - PET_MARGIN_X);
                    pos[0] = pos[0].clamp(bounds.left() + PET_MARGIN_X, bounds.right() - PET_MARGIN_X);
                    return;
                } else {
                    self.perch = PerchState::FreeAir;
                    self.sitting = false;
                    self.last_window_origin = None;
                }
            }
        } else if matches!(self.perch, PerchState::PerchedWindow(_)) {
            self.perch = PerchState::FreeAir;
            self.last_window_origin = None;
        }

        // 2) 若在任务栏顶部散步/坐着荡腿
        if self.perch == PerchState::OnTaskbar {
            pos[1] = floor_y;
            self.vy = 0.0;
            self.walk_or_sit(pos, dt, bounds.left() + PET_MARGIN_X, bounds.right() - PET_MARGIN_X);
            return;
        }

        // 3) 自由落体 + 窗口边缘着陆检测
        let prev_foot_y = pos[1] + PET_HALF_H;
        self.vy = (self.vy + GRAVITY * dt).min(1100.0);
        pos[0] += self.vx * dt;
        pos[1] += self.vy * dt;
        self.vx *= 0.985;

        if pos[0] < bounds.left() + PET_MARGIN_X {
            pos[0] = bounds.left() + PET_MARGIN_X;
            self.vx = self.vx.abs() * 0.45;
        } else if pos[0] > bounds.right() - PET_MARGIN_X {
            pos[0] = bounds.right() - PET_MARGIN_X;
            self.vx = -self.vx.abs() * 0.45;
        }

        let new_foot_y = pos[1] + PET_HALF_H;
        if allow_perch && self.vy >= 0.0 {
            let mut best: Option<&WindowLedge> = None;
            for l in ledges {
                if l.right - l.left < 90.0 {
                    continue;
                }
                if pos[0] >= l.left + 12.0 && pos[0] <= l.right - 12.0 {
                    if prev_foot_y <= l.top + 8.0 && new_foot_y >= l.top {
                        if best.is_none_or(|b| l.top < b.top) {
                            best = Some(l);
                        }
                    }
                }
            }
            if let Some(ledge) = best {
                pos[1] = ledge.top - PET_HALF_H;
                self.vy = 0.0;
                self.vx = 0.0;
                self.perch = PerchState::PerchedWindow(ledge.hwnd);
                self.last_window_origin = Some((ledge.left, ledge.top));
                self.walk_timer = 2.4;
                return;
            }
        }

        if pos[1] >= floor_y {
            pos[1] = floor_y;
            if self.vy > 220.0 {
                self.vy = -self.vy * 0.28;
                self.vx *= 0.6;
            } else {
                self.vy = 0.0;
                self.vx = 0.0;
                self.perch = PerchState::OnTaskbar;
                self.walk_timer = 3.0;
            }
        }
    }

    fn walk_or_sit(&mut self, pos: &mut [f32; 2], dt: f32, min_x: f32, max_x: f32) {
        if max_x <= min_x + 4.0 {
            self.sitting = true;
            pos[0] = (min_x + max_x) * 0.5;
            return;
        }
        if self.sitting {
            self.sit_timer -= dt;
            if self.sit_timer <= 0.0 {
                self.sitting = false;
                self.walk_timer = 2.6;
                self.walk_dir = if self.walk_dir >= 0.0 { -1.0 } else { 1.0 };
            }
            return;
        }
        pos[0] += self.walk_dir * WALK_SPEED * dt;
        if pos[0] <= min_x {
            pos[0] = min_x;
            self.walk_dir = 1.0;
        } else if pos[0] >= max_x {
            pos[0] = max_x;
            self.walk_dir = -1.0;
        }
        self.walk_timer -= dt;
        if self.walk_timer <= 0.0 {
            self.sitting = true;
            self.sit_timer = 2.8;
        }
    }
}

/// 枚举当前桌面可见的非最小化顶层窗口标题栏边缘与目标显示器任务栏顶部 Y（单位：逻辑坐标）。
#[cfg(windows)]
pub fn detect_desktop_ledges(
    exclude_pid: u32,
    pixels_per_point: f32,
    monitor_bounds: Option<crate::display_layout::Bounds>,
) -> (Vec<WindowLedge>, Option<f32>) {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, SystemParametersInfoW, GWL_EXSTYLE, SPI_GETWORKAREA,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    struct CollectCtx {
        exclude_pid: u32,
        ppp: f32,
        mon_bounds: Option<crate::display_layout::Bounds>,
        out: Vec<WindowLedge>,
    }

    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut CollectCtx);
        if ctx.out.len() >= 24 {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.exclude_pid {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0)) != 0 {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast::<c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut r).is_err()
        {
            return BOOL(1);
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w < 140 || h < 80 || r.top < 18 {
            return BOOL(1);
        }
        if let Some(mb) = ctx.mon_bounds {
            if r.right <= mb.left || r.left >= mb.right {
                return BOOL(1);
            }
        }
        let mut tbuf = [0u16; 96];
        let tlen = GetWindowTextW(hwnd, &mut tbuf);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&tbuf[..tlen as usize])
        } else {
            String::new()
        };
        if title.trim().is_empty() || title == "Program Manager" {
            return BOOL(1);
        }
        let ppp = ctx.ppp.max(0.5);
        ctx.out.push(WindowLedge {
            hwnd: hwnd.0 as isize,
            left: r.left as f32 / ppp,
            right: r.right as f32 / ppp,
            top: r.top as f32 / ppp,
            title,
        });
        BOOL(1)
    }

    let ppp = pixels_per_point.max(0.5);
    let mut ctx = CollectCtx {
        exclude_pid,
        ppp,
        mon_bounds: monitor_bounds,
        out: Vec::new(),
    };
    let mut work = RECT::default();
    let taskbar_y = unsafe {
        let _ = EnumWindows(Some(cb), LPARAM((&mut ctx as *mut CollectCtx) as isize));
        let mon_work = monitor_bounds.and_then(|mb| {
            let center = POINT {
                x: mb.left.saturating_add(mb.right) / 2,
                y: mb.top.saturating_add(mb.bottom) / 2,
            };
            let hmon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                Some(mi.rcWork.bottom as f32 / ppp)
            } else {
                None
            }
        });
        if mon_work.is_some() {
            mon_work
        } else if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            Some(work.bottom as f32 / ppp)
        } else {
            None
        }
    };
    (ctx.out, taskbar_y)
}

#[cfg(not(windows))]
pub fn detect_desktop_ledges(
    _exclude_pid: u32,
    _pixels_per_point: f32,
    _monitor_bounds: Option<crate::display_layout::Bounds>,
) -> (Vec<WindowLedge>, Option<f32>) {
    (Vec::new(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    #[test]
    fn gravity_lands_on_window_ledge_walks_and_falls_when_minimized() {
        let mut phys = SandboxPhysics::default();
        let bounds = Rect::from_min_max(Pos2::ZERO, Pos2::new(1280.0, 720.0));
        let ledge = WindowLedge {
            hwnd: 42,
            left: 200.0,
            right: 600.0,
            top: 300.0,
            title: "Editor".to_owned(),
        };
        let mut pos = [320.0_f32, 180.0];
        for _ in 0..80 {
            phys.step(&mut pos, 0.016, bounds, &[ledge.clone()], 680.0, true);
        }
        assert_eq!(phys.perch, PerchState::PerchedWindow(42));
        assert!((pos[1] - (300.0 - PET_HALF_H)).abs() < 0.1);

        // 窗口横向移动时跟随
        let moved = WindowLedge {
            left: 260.0,
            right: 660.0,
            ..ledge.clone()
        };
        let before_x = pos[0];
        phys.step(&mut pos, 0.016, bounds, &[moved], 680.0, true);
        assert!(pos[0] > before_x + 40.0);

        // 窗口最小化/消失后自动跌落到任务栏
        for _ in 0..160 {
            phys.step(&mut pos, 0.016, bounds, &[], 680.0, true);
        }
        assert_eq!(phys.perch, PerchState::OnTaskbar);
        assert!((pos[1] - (680.0 - PET_HALF_H)).abs() < 0.5);
    }
}
