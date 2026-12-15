//! BrimDeck `DotMotion` & `MainWindow.Lifecycle` 启动/退出岛体动画移植。
//!
//! - **启动 (Boot)**：16px 圆点淡入 → 轻蹲弹跳两次（带挤压拉伸与腾空弧线）→ 落地回弹后平滑舒展为收起态岛体。
//! - **退出 (PowerOff)**：岛体收缩回 16px 圆点 → 轻蹲弹跳两次 → 第二次落地时水面发丝线展开，圆点平滑融入水面后收拢消失。

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};

pub const DOT_SIZE: f32 = 16.0;
const JUMP_HEIGHT: f32 = 14.0;
const JUMP_MS: f32 = 360.0;
const APPEAR_MS: f32 = 260.0;
const CROUCH_MS: f32 = 60.0;
const LANDING_MS: f32 = 60.0;
const LAST_LANDING_MS: f32 = 55.0;
const SINK_MS: f32 = 380.0;
const JUMPS_MS: f32 = CROUCH_MS + JUMP_MS + LANDING_MS + JUMP_MS; // 840ms

const CROUCH_DEPTH: f32 = 0.14;
const LANDING_DEPTH: f32 = 0.22;
const LAST_LANDING_DEPTH: f32 = 0.18;
const STRETCH: f32 = 0.10;
const STRETCH_FADE: f32 = 3.0;
const APPEAR_SCALE: f32 = 0.72;

pub const HEADROOM: f32 = JUMP_HEIGHT + DOT_SIZE * STRETCH;
pub const BOOT_DOT_MS: f32 = APPEAR_MS + JUMPS_MS + LAST_LANDING_MS; // 1155ms
pub const BOOT_SWELL_MS: f32 = 340.0;
pub const BOOT_TOTAL_MS: f32 = BOOT_DOT_MS + BOOT_SWELL_MS; // 1495ms

pub const POWEROFF_SHRINK_MS: f32 = 240.0;
pub const POWEROFF_TOUCHDOWN_MS: f32 = POWEROFF_SHRINK_MS + JUMPS_MS; // 1080ms
pub const POWEROFF_TOTAL_MS: f32 = POWEROFF_TOUCHDOWN_MS + SINK_MS; // 1460ms

static POWER_OFF_REQUESTED: AtomicBool = AtomicBool::new(false);
static POWER_OFF_DONE: AtomicBool = AtomicBool::new(false);

pub fn request_power_off() {
    POWER_OFF_REQUESTED.store(true, Ordering::Release);
}

pub fn power_off_requested() -> bool {
    POWER_OFF_REQUESTED.load(Ordering::Acquire)
}

pub fn mark_power_off_done() {
    POWER_OFF_DONE.store(true, Ordering::Release);
}

pub fn is_power_off_done() -> bool {
    POWER_OFF_DONE.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug)]
pub struct DotPose {
    pub lift: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub opacity: f32,
}

impl DotPose {
    pub const REST: Self = Self {
        lift: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        opacity: 1.0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct WaterMerge {
    pub depth: f32,
    pub radius: f32,
    pub line_half: f32,
    pub line_thickness: f32,
    pub blend: f32,
}

/// 三次贝塞尔曲线 `Curves.Bezier(x1, y1, x2, y2, u)`（与 BrimDeck 一致）。
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let mut t = x;
    for _ in 0..8 {
        let mt = 1.0 - t;
        let bx = 3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t;
        let dx = 3.0 * mt * mt * x1 + 6.0 * mt * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        let err = bx - x;
        if err.abs() < 1e-5 || dx.abs() < 1e-6 {
            break;
        }
        t = (t - err / dx).clamp(0.0, 1.0);
    }
    let mt = 1.0 - t;
    3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t
}

fn out_curve(u: f32) -> f32 {
    cubic_bezier(0.22, 0.8, 0.28, 1.0, u)
}

pub fn settle_curve(u: f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0, u)
}

pub fn swell_curve(u: f32) -> f32 {
    // 温和过冲舒展曲线，模拟 BrimDeck 开岛弹簧
    let u = u.clamp(0.0, 1.0);
    if u >= 1.0 {
        return 1.0;
    }
    1.0 - (-6.2 * u).exp() * (std::f32::consts::PI * 1.45 * u).cos() * (1.0 - u)
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn flight(u: f32) -> DotPose {
    let u = u.clamp(0.0, 1.0);
    let lift = JUMP_HEIGHT * (std::f32::consts::PI * u).sin();
    let stretch = 1.0
        + STRETCH * (std::f32::consts::PI * u).cos().abs() * (lift / STRETCH_FADE).min(1.0);
    DotPose {
        lift,
        scale_x: 1.0 / stretch.sqrt(),
        scale_y: stretch,
        opacity: 1.0,
    }
}

fn squash(u: f32, depth: f32) -> DotPose {
    let u = u.clamp(0.0, 1.0);
    let height = (1.0 - depth * (std::f32::consts::PI * u).sin()).max(0.2);
    DotPose {
        lift: 0.0,
        scale_x: 1.0 / height.sqrt(),
        scale_y: height,
        opacity: 1.0,
    }
}

fn jump_pose(mut t: f32) -> DotPose {
    if t < CROUCH_MS {
        return squash(t / CROUCH_MS, CROUCH_DEPTH);
    }
    t -= CROUCH_MS;
    if t < JUMP_MS {
        return flight(t / JUMP_MS);
    }
    t -= JUMP_MS;
    if t < LANDING_MS {
        return squash(t / LANDING_MS, LANDING_DEPTH);
    }
    t -= LANDING_MS;
    if t < JUMP_MS {
        flight(t / JUMP_MS)
    } else {
        DotPose::REST
    }
}

pub fn boot_pose(t_ms: f32) -> DotPose {
    let mut t = t_ms.max(0.0);
    if t < APPEAR_MS {
        let u = t / APPEAR_MS;
        let s = APPEAR_SCALE + (1.0 - APPEAR_SCALE) * out_curve(u);
        return DotPose {
            lift: 0.0,
            scale_x: s,
            scale_y: s,
            opacity: smooth(u),
        };
    }
    t -= APPEAR_MS;
    if t < JUMPS_MS {
        return jump_pose(t);
    }
    t -= JUMPS_MS;
    if t < LAST_LANDING_MS {
        squash(t / LAST_LANDING_MS, LAST_LANDING_DEPTH)
    } else {
        DotPose::REST
    }
}

pub fn power_off_pose(t_ms: f32) -> DotPose {
    let t = t_ms.max(0.0);
    if t < JUMPS_MS {
        jump_pose(t)
    } else {
        DotPose::REST
    }
}

pub fn merge_at(u: f32) -> WaterMerge {
    let u = u.clamp(0.0, 1.0);
    let r = DOT_SIZE * 0.5;
    let blend = 3.2_f32;
    let thickness = 0.8_f32;
    let open = out_curve((u / 0.30).min(1.0));
    let sink = cubic_bezier(0.55, 0.0, 0.25, 1.0, ((u - 0.04) / 0.50).clamp(0.0, 1.0));
    let depth = -r + (2.0 * r + blend + 1.0) * sink;
    let close = cubic_bezier(0.45, 0.0, 0.50, 1.0, ((u - 0.30) / 0.66).clamp(0.0, 1.0));
    let line_half = r * (0.5 + 1.3 * open) * (1.0 - close);
    let line_thickness = thickness * smooth((u / 0.18).min(1.0)) * (1.0 - 0.5 * close);
    WaterMerge {
        depth,
        radius: r,
        line_half,
        line_thickness,
        blend: blend * smooth((u / 0.18).min(1.0)),
    }
}

/// 在 `(cx, floor_y)` 处绘制带挤压拉伸和腾空的圆点（`floor_y` 为圆点静止时的底边 Y）。
pub fn paint_dot(
    painter: &Painter,
    cx: f32,
    floor_y: f32,
    pose: DotPose,
    fill: Color32,
    rim: Color32,
) {
    if pose.opacity <= 0.01 {
        return;
    }
    let w = (DOT_SIZE * pose.scale_x).max(2.0);
    let h = (DOT_SIZE * pose.scale_y).max(2.0);
    let bottom = floor_y - pose.lift;
    let rect = Rect::from_min_size(Pos2::new(cx - w * 0.5, bottom - h), Vec2::new(w, h));
    let a = pose.opacity.clamp(0.0, 1.0);
    let f = Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), ((fill.a() as f32) * a) as u8);
    let r = Color32::from_rgba_unmultiplied(rim.r(), rim.g(), rim.b(), ((rim.a() as f32) * a) as u8);
    let corner = w.min(h) * 0.5;
    painter.rect_filled(rect, corner, f);
    if r.a() > 2 {
        painter.rect_stroke(rect, corner, Stroke::new(0.8_f32, r), egui::StrokeKind::Inside);
    }
}

/// 绘制 BrimDeck 退出水滴融入水面发丝线的动效（`waterline_y` 为落地水面线 Y）。
pub fn paint_water_merge(painter: &Painter, cx: f32, waterline_y: f32, u: f32, fill: Color32) {
    let m = merge_at(u);
    if m.line_half < 0.15 && m.depth > m.radius + m.blend {
        return;
    }
    // 1. 仅在水面线以上绘制下沉圆点与平滑隆起过渡
    let clip_above = Rect::from_min_max(
        Pos2::new(cx - DOT_SIZE * 2.2, waterline_y - DOT_SIZE * 2.0),
        Pos2::new(cx + DOT_SIZE * 2.2, waterline_y + m.line_thickness),
    );
    let p_above = painter.with_clip_rect(clip_above);
    let dot_cy = waterline_y + m.depth;
    if dot_cy - m.radius < waterline_y + m.line_thickness {
        p_above.circle_filled(Pos2::new(cx, dot_cy), m.radius, fill);
        // 液滴与水面交界处的平滑颈部/微隆起（模拟 SmoothMin 融合感）
        let near = (1.0 - (m.depth.abs() / (m.radius + m.blend + 1.5)).clamp(0.0, 1.0)).max(0.0);
        if near > 0.02 && m.line_half > 1.0 {
            let mound_w = (m.radius * 2.2 + m.blend * 1.6 * near).min(m.line_half * 2.0);
            let mound_h = (m.blend * 1.15 * near).max(0.8);
            let mound_rect = Rect::from_min_size(
                Pos2::new(cx - mound_w * 0.5, waterline_y - mound_h),
                Vec2::new(mound_w, mound_h * 2.0),
            );
            p_above.rect_filled(mound_rect, mound_h, fill);
        }
    }
    // 2. 水面发丝线（两端收尖的圆角细线）
    if m.line_half >= 0.3 && m.line_thickness >= 0.15 {
        let line_rect = Rect::from_min_size(
            Pos2::new(cx - m.line_half, waterline_y - m.line_thickness),
            Vec2::new(m.line_half * 2.0, m.line_thickness * 2.0),
        );
        painter.rect_filled(line_rect, m.line_thickness, fill);
    }
}
