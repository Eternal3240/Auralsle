//! 胶囊等高消息悬浮球与入场/形变几何曲线计算。

use crate::anim::smoothstep;
use eframe::egui::{Pos2, Rect, Vec2};

/// 「极简药丸 / 横幅态」右侧等高消息悬浮球的最小直径（细线态不再缩小）。
pub(crate) const PILL_ORB_MIN: f32 = 20.0;

/// 等高消息悬浮球的最大直径（仅传折叠态胶囊高度 `base_size().1`，避免随展开动画放大）。
pub(crate) const PILL_ORB_MAX: f32 = 56.0;

/// 等高消息悬浮球直径：跟随当前岛体胶囊高度，夹在 `[PILL_ORB_MIN, PILL_ORB_MAX]`。
pub(crate) fn pill_orb_diameter(capsule_h: f32) -> f32 {
    capsule_h.clamp(PILL_ORB_MIN, PILL_ORB_MAX)
}

/// 悬浮球顶端：与胶囊垂直居中对齐；胶囊比球还矮（极简细线态）时贴顶，圆顶不会越出屏幕边。
pub(crate) fn pill_orb_top(panel: Rect, d: f32) -> f32 {
    if panel.height() < PILL_ORB_MIN {
        panel.top()
    } else {
        panel.center().y - d * 0.5
    }
}

/// 悬浮球「位置」插值：ease-out-quart，先动后静。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn orb_morph_position(t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 1.0 };
    1.0 - (1.0 - t).powi(4)
}

/// 悬浮球「形状」插值：ease-out-back，收尾带 6% 回弹（由调用方限幅）。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn orb_morph_shape(t: f32) -> f32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 1.0 };
    let u = t - 1.0;
    (1.0 + 2.70158 * u * u * u + 1.70158 * u * u).clamp(0.0, 1.06)
}

/// 来消息时悬浮球入场/脉冲动画参数：返回 `(scale, slide_t, alpha, ripple_t)`。
pub(crate) fn orb_arrival_anim(elapsed: f32) -> (f32, f32, f32, f32) {
    if !elapsed.is_finite() || elapsed < 0.0 || elapsed >= 0.62 {
        return (1.0, 1.0, 1.0, 1.0);
    }
    let alpha = smoothstep(0.0, 0.16, elapsed);
    let su = (elapsed / 0.38).clamp(0.0, 1.0) - 1.0;
    let slide_t = (1.0 + 2.5 * su * su * su + 1.5 * su * su).clamp(0.0, 1.08);
    let env = (-elapsed * 7.2).exp();
    let osc = (elapsed * 21.5).cos();
    let scale = (1.0 - 0.82 * env * osc + 0.16 * (-elapsed * 5.0).exp() * (elapsed * 13.5).sin())
        .clamp(0.18, 1.20);
    let ripple_t = (elapsed / 0.56).clamp(0.0, 1.0);
    (scale, slide_t, alpha, ripple_t)
}

/// 等高消息悬浮球矩形：直径 `d`，横向贴胶囊再加 `gap`，`place_left` 时翻到左侧。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn pill_orb_rect(panel: Rect, d: f32, gap: f32, place_left: bool) -> Rect {
    let x = if place_left {
        panel.left() - gap - d
    } else {
        panel.right() + gap
    };
    Rect::from_min_size(Pos2::new(x, pill_orb_top(panel, d)), Vec2::new(d, d))
}

/// 等高消息悬浮球矩形（带窗口夹紧）：靠右放不下时贴住窗口右缘，不翻边。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn pill_orb_clamped(
    panel: Rect,
    d: f32,
    gap: f32,
    place_left: bool,
    bounds: Rect,
) -> Rect {
    let r = pill_orb_rect(panel, d, gap, place_left);
    let x = if r.right() > bounds.right() {
        bounds.right() - d
    } else if r.left() < bounds.left() {
        bounds.left()
    } else {
        r.left()
    };
    Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(d, d))
}

/// 球内「图标 + 角标」的几何，全部按球径归一（单位：岛体逻辑像素）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OrbBadgeLayout {
    pub icon_side: f32,
    pub badge_dx: f32,
    pub badge_dy: f32,
    pub badge_r: f32,
    pub digit: f32,
}

/// 计算球内图标与角标：图标始终居中，角标压在图标右下角但整体落在球面之内。
pub(crate) fn orb_badge_layout(d: f32) -> OrbBadgeLayout {
    let d = d.max(1.0);
    OrbBadgeLayout {
        icon_side: d * 0.54,
        badge_dx: d * 0.24,
        badge_dy: d * 0.22,
        badge_r: d * 0.10,
        digit: (d * 0.145).max(6.0),
    }
}
