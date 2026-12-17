//! Bencho.dev（MIT License）交互动效组件体系：
//! - `LabelInput`：聚焦/有值时顶部描边从中点向两侧平滑断开，占位标签逐字跳跃波纹上浮并停靠顶边；
//! - `LiqToggle`：双态黑白反转胶囊 + 单体液态水滴按位移速度保持面积守恒（`scaleY = 1 / scaleX`）拉伸并支持拖拽越中点翻转；
//! - `Checklist`：单弹簧同时驱动方框过冲填充（raw）、对勾渐进描边（clamped）与滞后删除线（`LAG = 0.12`），全部完成后按文字外悬力矩倾倒堆叠；
//! - `Seek`：单个搜索框本体在图标圆与搜索胶囊之间做弹簧伸缩，放大镜固定左内边距随框扩张自然左移，带光标磁吸偏移与输入脉冲加粗。

use crate::paint::{self, Card};
use eframe::egui::{self, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, Vec2};
use std::f32::consts::FRAC_PI_2;

/// Bencho 公共贝塞尔缓动 `cubic-bezier(0.22, 1.0, 0.36, 1.0)`。
pub fn cubic_bezier_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let mut u = t;
    for _ in 0..6 {
        let inv = 1.0 - u;
        let x = 3.0 * inv * inv * u * 0.22 + 3.0 * inv * u * u * 0.36 + u * u * u;
        let dx = 3.0 * inv * inv * 0.22 + 6.0 * inv * u * (0.36 - 0.22) + 3.0 * u * u * (1.0 - 0.36);
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - (x - t) / dx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    // P1.y = 1.0, P2.y = 1.0 => Y(u) = 1 - (1 - u)^3
    (1.0 - inv * inv * inv).clamp(0.0, 1.0)
}

/// Bencho 帧同步离散弹簧参数（`Checklist` / `Seek` 同源：`tune` ∈ `[0, 100]`）。
pub fn bencho_spring_params(tune: f32) -> (f32, f32) {
    let tune = tune.clamp(0.0, 100.0);
    let k = 0.08 + (tune / 100.0) * 0.16;
    let d = 0.62 + (tune / 100.0) * 0.20;
    (k, d)
}

/// Bencho 60Hz 幂次阻尼积分器：掉帧时与 60fps 衰减等量能量，稳定收敛后自停。
/// 返回 `true` 表示仍在运动、需要继续重绘。
pub fn step_bencho_spring(
    pos: &mut f32,
    vel: &mut f32,
    target: f32,
    tune: f32,
    dt_sec: f32,
    snap_eps: f32,
) -> bool {
    let (k, d) = bencho_spring_params(tune);
    let dt = (dt_sec * 60.0).clamp(0.0, 2.5);
    if dt > 0.0 {
        *vel += (target - *pos) * k * dt;
        *vel *= d.powf(dt);
        *pos += *vel * dt;
    }
    if (target - *pos).abs() < snap_eps && vel.abs() < snap_eps {
        *pos = target;
        *vel = 0.0;
        false
    } else {
        true
    }
}

/// Framer-Motion 等效物理阻尼弹簧（子步 `<= 1/240s`，用于 `LiqToggle` 位移/拉伸/悬停胀大及 `Checklist` 重建回归）。
pub fn step_phys_spring(
    pos: &mut f32,
    vel: &mut f32,
    target: f32,
    stiffness: f32,
    damping: f32,
    mass: f32,
    dt_sec: f32,
    snap_eps: f32,
) -> bool {
    let dt = dt_sec.clamp(0.0, 0.08);
    let m = mass.max(0.05);
    let substeps = (dt * 240.0).ceil().max(1.0) as usize;
    let h = dt / substeps as f32;
    for _ in 0..substeps {
        let acc = (-stiffness * (*pos - target) - damping * *vel) / m;
        *vel += acc * h;
        *pos += *vel * h;
    }
    if (target - *pos).abs() < snap_eps && vel.abs() < snap_eps * 8.0 {
        *pos = target;
        *vel = 0.0;
        false
    } else {
        true
    }
}

// =====================================================================
// 1. LabelInput：浮动标签 + 顶边破口展开 + 逐字波纹轻跃
// =====================================================================

#[derive(Clone, Debug, Default)]
struct LabelInputState {
    up_t: f32,
    focus_t: f32,
    was_focused: bool,
    hop_start: f64,
    last_t: f64,
    initialized: bool,
}

/// 计算逐字波纹跳跃垂直偏移（`0%->0, 38%->-3px, 100%->0`，每字延迟 `24ms`，持续 `460ms`）。
pub fn hop_letter_offset(elapsed_sec: f32, index: usize) -> f32 {
    let delay = (index.min(18) as f32) * 0.024;
    let local = elapsed_sec - delay;
    if local <= 0.0 || local >= 0.46 {
        return 0.0;
    }
    let u = (local / 0.46).clamp(0.0, 1.0);
    if u < 0.38 {
        let p = (u / 0.38).clamp(0.0, 1.0);
        -3.0 * (p * std::f32::consts::FRAC_PI_2).sin()
    } else {
        let p = ((u - 0.38) / 0.62).clamp(0.0, 1.0);
        -3.0 * (p * std::f32::consts::FRAC_PI_2).cos().max(0.0)
    }
}

/// 按 Bencho `LabelInput` 几何构造带顶部动态缺口的整圈圆角外框线段组：
/// 返回 `(main_outline, left_gap_half, right_gap_half)`。
pub fn label_input_outline_paths(
    rect: Rect,
    corner: f32,
    notch_x0: f32,
    notch_x1: f32,
    eased_up: f32,
) -> (Vec<Pos2>, Option<[Pos2; 2]>, Option<[Pos2; 2]>) {
    let r = corner.clamp(0.0, rect.height().min(rect.width()) * 0.49);
    let y_top = rect.top();
    let y_bot = rect.bottom();
    let x_left = rect.left();
    let x_right = rect.right();

    let x0 = notch_x0.clamp(x_left + r * 0.65 + 2.0, x_right - r * 0.65 - 6.0);
    let x1 = notch_x1.clamp(x0 + 4.0, x_right - r * 0.65 - 2.0);
    let nm = (x0 + x1) * 0.5;
    let frac = eased_up.clamp(0.0, 1.0);

    let mut pts = Vec::with_capacity(40);
    pts.push(Pos2::new(x1, y_top));
    let push_arc = |cx: f32, cy: f32, a0: f32, a1: f32, pts: &mut Vec<Pos2>| {
        if r <= 0.4 {
            pts.push(Pos2::new(cx, cy));
            return;
        }
        let steps = 6;
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
        }
    };

    // 顺时针绕外框一圈：右顶缺口 -> 右上圆角 -> 右边 -> 右下 -> 底边 -> 左下 -> 左边 -> 左上 -> 左顶缺口
    pts.push(Pos2::new(x_right - r, y_top));
    push_arc(x_right - r, y_top + r, -FRAC_PI_2, 0.0, &mut pts);
    pts.push(Pos2::new(x_right, y_bot - r));
    push_arc(x_right - r, y_bot - r, 0.0, FRAC_PI_2, &mut pts);
    pts.push(Pos2::new(x_left + r, y_bot));
    push_arc(x_left + r, y_bot - r, FRAC_PI_2, std::f32::consts::PI, &mut pts);
    pts.push(Pos2::new(x_left, y_top + r));
    push_arc(x_left + r, y_top + r, std::f32::consts::PI, std::f32::consts::PI * 1.5, &mut pts);
    pts.push(Pos2::new(x0, y_top));

    let gap_l = if frac < 0.995 {
        Some([Pos2::new(nm - (nm - x0) * frac, y_top), Pos2::new(x0, y_top)])
    } else {
        None
    };
    let gap_r = if frac < 0.995 {
        Some([Pos2::new(nm + (x1 - nm) * frac, y_top), Pos2::new(x1, y_top)])
    } else {
        None
    };
    (pts, gap_l, gap_r)
}

/// 为无内置边框（`.frame(false)`）或自定义宿主输入框绘制 Bencho `LabelInput` 动态外框与上浮跳跃标签。
#[allow(clippy::too_many_arguments)]
pub fn draw_label_input_chrome(
    painter: &egui::Painter,
    ctx: &egui::Context,
    id: Id,
    box_rect: Rect,
    label: &str,
    focused: bool,
    filled: bool,
    corner: f32,
    dark: bool,
    font_size: f32,
    accent_opt: Option<Color32>,
) {
    draw_label_input_chrome_ex(
        painter,
        ctx,
        id,
        box_rect,
        label,
        focused,
        filled,
        corner,
        dark,
        font_size,
        accent_opt,
        0.0,
        0.0,
    );
}

/// 扩展版 `LabelInput` 渲染：支持前后置图标安全内边距（`leading_pad` / `trailing_pad`），避免静息态标签与 `+`、`🔍` 或右侧按钮重叠。
#[allow(clippy::too_many_arguments)]
pub fn draw_label_input_chrome_ex(
    painter: &egui::Painter,
    ctx: &egui::Context,
    id: Id,
    box_rect: Rect,
    label: &str,
    focused: bool,
    filled: bool,
    corner: f32,
    dark: bool,
    font_size: f32,
    accent_opt: Option<Color32>,
    leading_pad: f32,
    trailing_pad: f32,
) {
    let instant = cfg!(test) || ctx.style().animation_time <= 0.0;
    let now = ctx.input(|i| i.time);
    let state_id = id.with("bencho-label-input");
    let up = focused || filled;

    let mut st = ctx
        .data(|d| d.get_temp::<LabelInputState>(state_id))
        .unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        st.up_t = if up { 1.0 } else { 0.0 };
        st.focus_t = if focused { 1.0 } else { 0.0 };
        st.was_focused = focused;
        st.hop_start = -10.0;
        st.last_t = now;
    }

    let dt = if instant { 1.0 } else { (now - st.last_t).clamp(0.0, 0.05) as f32 };
    st.last_t = now;

    if instant {
        st.up_t = if up { 1.0 } else { 0.0 };
        st.focus_t = if focused { 1.0 } else { 0.0 };
    } else {
        let up_target = if up { 1.0 } else { 0.0 };
        if (st.up_t - up_target).abs() > 1e-4 {
            let step = dt / 0.42;
            st.up_t = if up_target > st.up_t {
                (st.up_t + step).min(1.0)
            } else {
                (st.up_t - step).max(0.0)
            };
            ctx.request_repaint();
        }
        let foc_target = if focused { 1.0 } else { 0.0 };
        if (st.focus_t - foc_target).abs() > 1e-4 {
            let step = dt / 0.22;
            st.focus_t = if foc_target > st.focus_t {
                (st.focus_t + step).min(1.0)
            } else {
                (st.focus_t - step).max(0.0)
            };
            ctx.request_repaint();
        }
    }

    if focused && !st.was_focused && !instant {
        st.hop_start = now;
    }
    st.was_focused = focused;

    let eased_up = cubic_bezier_out(st.up_t);
    let r = corner.clamp(0.0, box_rect.height().min(box_rect.width()) * 0.49);
    let ink_full = if dark {
        Color32::from_rgb(242, 243, 246)
    } else {
        Color32::from_rgb(23, 24, 26)
    };
    let ink_rest = if dark {
        Color32::from_rgba_unmultiplied(242, 243, 246, 46)
    } else {
        Color32::from_rgba_unmultiplied(23, 24, 26, 68)
    };
    let focus_stroke_col = accent_opt.unwrap_or(ink_full);
    let stroke_col = paint::mix(ink_rest, focus_stroke_col, st.focus_t);
    let stroke_w = 1.0 + 0.5 * st.focus_t;
    let stroke = Stroke::new(stroke_w, stroke_col);

    // 紧凑行内输入框（高度 <= 28px）顶部无富余空间，不向上溢出描边，直接做盒内渐隐占位符
    let label_tr = crate::locale::translate_text(label);
    let label = label_tr.as_ref();
    let compact_inline = box_rect.height() <= 28.0;
    let expanded_clip = if compact_inline {
        painter.clip_rect().expand2(Vec2::new(2.0, 2.0))
    } else {
        painter.clip_rect().expand2(Vec2::new(2.0, 9.0))
    };
    let p = painter.with_clip_rect(expanded_clip);

    let trim_label: String = label.trim().chars().take(24).collect();
    if trim_label.is_empty() {
        p.rect_stroke(box_rect, r, stroke, egui::StrokeKind::Middle);
        ctx.data_mut(|d| d.insert_temp(state_id, st));
        return;
    }

    let font_rest = FontId::proportional(font_size);
    let full_galley = p.layout_no_wrap(trim_label.clone(), font_rest.clone(), ink_full);
    let lx_up = (r * 0.5 + 8.0).clamp(10.0, (box_rect.width() * 0.25).max(10.0));
    let lx_rest = (r * 0.5 + 8.0)
        .max(leading_pad.max(0.0))
        .clamp(10.0, (box_rect.width() * 0.45).max(10.0));
    let lx = if compact_inline {
        lx_rest
    } else {
        lx_rest + (lx_up - lx_rest) * eased_up
    };
    let scale_now = if compact_inline {
        1.0
    } else {
        1.0 + (0.78 - 1.0) * eased_up
    };
    let max_lw = (box_rect.width() - lx_up - 12.0).max(18.0);
    let lw_lifted = (full_galley.size().x * 0.78).min(max_lw);
    let x0 = (box_rect.left() + lx_up - 4.0).max(box_rect.left() + r * 0.65);
    let x1 = (box_rect.left() + lx_up + lw_lifted + 4.0).min(box_rect.right() - r * 0.65);

    if !compact_inline && x1 > x0 + 6.0 {
        let (outline, gap_l, gap_r) = label_input_outline_paths(box_rect, r, x0, x1, eased_up);
        p.add(egui::Shape::line(outline, stroke));
        if let Some(gl) = gap_l {
            p.line_segment(gl, stroke);
        }
        if let Some(gr) = gap_r {
            p.line_segment(gr, stroke);
        }
    } else {
        p.rect_stroke(box_rect, r, stroke, egui::StrokeKind::Middle);
    }

    let lbl_idle = if dark {
        Color32::from_gray(145)
    } else {
        Color32::from_gray(116)
    };
    let lbl_up = if dark {
        Color32::from_gray(188)
    } else {
        Color32::from_gray(86)
    };
    let mut lbl_col = if compact_inline {
        lbl_idle
    } else {
        paint::mix(
            paint::mix(lbl_idle, lbl_up, eased_up),
            focus_stroke_col,
            st.focus_t,
        )
    };
    if compact_inline {
        let vis = (1.0 - eased_up).clamp(0.0, 1.0);
        if vis <= 0.01 {
            ctx.data_mut(|d| d.insert_temp(state_id, st));
            return;
        }
        lbl_col = Color32::from_rgba_unmultiplied(
            lbl_col.r(),
            lbl_col.g(),
            lbl_col.b(),
            (lbl_col.a() as f32 * vis).round().clamp(0.0, 255.0) as u8,
        );
    }

    let y_mid = box_rect.center().y;
    let y_top = box_rect.top();
    let label_y = if compact_inline {
        y_mid
    } else {
        y_mid + (y_top - y_mid) * eased_up
    };
    let cur_font = FontId::proportional(font_size * scale_now);
    let hop_elapsed = if !instant && st.hop_start > 0.0 && !compact_inline {
        (now - st.hop_start) as f32
    } else {
        99.0
    };
    let char_count = trim_label.chars().count();
    let total_hop_dur = 0.46 + (char_count.min(18) as f32) * 0.024;
    let trail_now = trailing_pad.max(0.0) * (1.0 - eased_up);
    let clip_r = (box_rect.right() - 6.0 - trail_now).max(box_rect.left() + lx + 12.0);
    let label_clip = Rect::from_min_max(
        Pos2::new(box_rect.left() + lx - 2.0, expanded_clip.top()),
        Pos2::new(clip_r, expanded_clip.bottom()),
    )
    .intersect(expanded_clip);
    let lp = p.with_clip_rect(label_clip);

    if !instant && hop_elapsed >= 0.0 && hop_elapsed < total_hop_dur {
        ctx.request_repaint();
        let mut cx = box_rect.left() + lx;
        for (idx, ch) in trim_label.chars().enumerate() {
            let mut sbuf = [0u8; 4];
            let s = ch.encode_utf8(&mut sbuf);
            let g = lp.layout_no_wrap(s.to_owned(), cur_font.clone(), lbl_col);
            let adv = g.size().x;
            if cx + adv * 0.5 > clip_r && eased_up < 0.5 {
                break;
            }
            let dy = hop_letter_offset(hop_elapsed, idx);
            let pos = Pos2::new(cx, label_y - g.size().y * 0.5 + dy);
            lp.galley(pos, g, lbl_col);
            cx += adv;
        }
    } else {
        let g = lp.layout_no_wrap(trim_label, cur_font, lbl_col);
        let pos = Pos2::new(box_rect.left() + lx, label_y - g.size().y * 0.5);
        lp.galley(pos, g, lbl_col);
    }

    ctx.data_mut(|d| d.insert_temp(state_id, st));
}

// =====================================================================
// 2. LiqToggle：液态拨动开关（单体面积守恒拉伸 + 黑白/语义高对比反转 + 拖拽越中点）
// =====================================================================

#[derive(Clone, Debug, Default)]
struct LiqToggleState {
    x: f32,
    vx: f32,
    eased_v: f32,
    eased_v_vel: f32,
    swell: f32,
    swell_vel: f32,
    color_t: f32,
    held: bool,
    grab_offset: Option<f32>,
    moved: bool,
    last_t: f64,
    initialized: bool,
}

/// 纯物理计算单步液态开关水滴横纵比（保持面积 `scale_x * scale_y == swell^2`）。
pub fn liq_toggle_droplet_scales(eased_velocity_ref: f32, swell: f32, stretch_knob: f32) -> (f32, f32) {
    let lengthen = 1.0 + (eased_velocity_ref.abs() / 600.0).min(0.4) * (stretch_knob.clamp(0.0, 100.0) / 100.0);
    (lengthen * swell, swell / lengthen.max(1e-3))
}

fn draw_transformed_ellipse(painter: &egui::Painter, center: Pos2, rx: f32, ry: f32, fill: Color32) {
    const SEGS: usize = 28;
    let pts: Vec<Pos2> = (0..SEGS)
        .map(|i| {
            let a = std::f32::consts::TAU * (i as f32 / SEGS as f32);
            Pos2::new(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(pts, fill, Stroke::NONE));
}

/// 标准设置开关尺寸（`44 × 22`，贴合 `SETTINGS_SWITCH_W` 宽度）。
pub fn liq_toggle(ui: &mut egui::Ui, value: &mut bool) -> bool {
    liq_toggle_sized(ui, value, 44.0, 22.0)
}

/// 自定义轨道尺寸的 Bencho `LiqToggle`。
pub fn liq_toggle_sized(ui: &mut egui::Ui, value: &mut bool, track_w: f32, track_h: f32) -> bool {
    let enabled = ui.is_enabled();
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(track_w, track_h), Sense::click_and_drag());
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let changed = drive_and_paint_liq_toggle(
        &ctx,
        ui.painter(),
        rect,
        response.id.with("bencho-liq-toggle"),
        value,
        &response,
        enabled,
        dark,
        1.0,
        None,
        |_, _, _, _, _| {},
    );
    changed
}

/// 指定 egui `Id` 与无障碍标签的自定义尺寸 Bencho `LiqToggle`。
pub fn liq_toggle_sized_with_id(
    ui: &mut egui::Ui,
    value: &mut bool,
    track_w: f32,
    track_h: f32,
    id: egui::Id,
    label: &str,
) -> bool {
    let enabled = ui.is_enabled();
    let (_, rect) = ui.allocate_space(egui::vec2(track_w, track_h));
    let mut response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *value, label)
    });
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if !label.is_empty() {
        response = response.on_hover_text(label);
    }
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    drive_and_paint_liq_toggle(
        &ctx,
        ui.painter(),
        rect,
        id.with("bencho-liq-toggle"),
        value,
        &response,
        enabled,
        dark,
        1.0,
        None,
        |_, _, _, _, _| {},
    )
}

/// 岛内 `Card` 上的 Bencho `LiqToggle`（如健康时段「午休不提醒」开关）。
pub fn liq_toggle_card(
    c: &Card,
    x: f32,
    y: f32,
    track_w: f32,
    track_h: f32,
    on: bool,
    id: &str,
) -> bool {
    let mut val = on;
    liq_toggle_card_ex(c, x, y, track_w, track_h, &mut val, None, None, id, |_, _, _, _| {});
    val != on
}

/// 岛内可定制强调色及水滴内部图形回调（如健康页铃铛液体开关）的 Bencho `LiqToggle`。
#[allow(clippy::too_many_arguments)]
pub fn liq_toggle_card_ex(
    c: &Card,
    x: f32,
    y: f32,
    track_w: f32,
    track_h: f32,
    value: &mut bool,
    accent: Option<Color32>,
    hover_text: Option<&str>,
    id: &str,
    draw_thumb_inner: impl FnOnce(&Card, Pos2, f32, Color32),
) -> bool {
    let mut response = c.hit(x - 2.0, y - 2.0, track_w + 4.0, track_h + 4.0, id);
    if let Some(tip) = hover_text {
        response = response.on_hover_text(tip);
    }
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let rect = c.rect(x, y, track_w, track_h);
    let ctx = c.ui.ctx().clone();
    drive_and_paint_liq_toggle(
        &ctx,
        &c.painter,
        rect,
        response.id.with("bencho-liq-toggle"),
        value,
        &response,
        c.live,
        true,
        c.s,
        accent,
        |painter, thumb_center, _thumb_r, ink, color_t| {
            let local_c = c.to_local(thumb_center);
            let _ = painter;
            draw_thumb_inner(c, local_c, color_t, ink);
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn drive_and_paint_liq_toggle(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    state_id: Id,
    value: &mut bool,
    response: &egui::Response,
    enabled: bool,
    dark: bool,
    scale_factor: f32,
    accent_opt: Option<Color32>,
    draw_thumb_inner: impl FnOnce(&egui::Painter, Pos2, f32, Color32, f32),
) -> bool {
    let track_w = rect.width().max(16.0);
    let track_h = rect.height().max(8.0);
    let thumb_d = track_h * (36.0 / 46.0);
    let pad = (track_h - thumb_d) * 0.5;
    let shut_x = pad;
    let open_x = (track_w - thumb_d - pad).max(shut_x);
    let mid_x = (shut_x + open_x) * 0.5;
    let instant = cfg!(test) || ctx.style().animation_time <= 0.0;
    let now = ctx.input(|i| i.time);

    let prev_val = *value;
    let mut st = ctx
        .data(|d| d.get_temp::<LiqToggleState>(state_id))
        .unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        st.x = if *value { open_x } else { shut_x };
        st.swell = 1.0;
        st.color_t = if *value { 1.0 } else { 0.0 };
        st.last_t = now;
    }

    let dt = if instant { 1.0 / 60.0 } else { (now - st.last_t).clamp(0.0, 0.05) as f32 };
    st.last_t = now;
    let prev_x = st.x;

    // 键盘空格 / 回车支持
    if enabled
        && response.has_focus()
        && ctx.input(|i| i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::Enter))
    {
        *value = !*value;
    }

    // 交互处理：拖拽越中点即时翻转，短按无位移则点击翻转
    let pointer_down = enabled && ctx.input(|i| i.pointer.primary_down());
    let interact_pos = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));

    if enabled && (response.drag_started() || response.is_pointer_button_down_on()) && pointer_down {
        if !st.held {
            st.held = true;
            st.grab_offset = None;
            st.moved = false;
        }
        if let Some(pos) = interact_pos {
            let local_x = pos.x - rect.left();
            let grab = *st.grab_offset.get_or_insert(local_x - st.x);
            let next_x = (local_x - grab).clamp(shut_x, open_x);
            if (next_x - st.x).abs() > 0.35 * scale_factor.max(1.0) {
                st.moved = true;
            }
            st.x = next_x;
            let past = next_x > mid_x;
            if past != *value {
                *value = past;
            }
        }
    } else if st.held {
        // 指针刚松手
        if !st.moved {
            *value = !*value;
        }
        st.held = false;
        st.grab_offset = None;
        st.moved = false;
    } else if enabled && response.clicked() {
        // 合成点击（无 pointer down 阶段，如测试 `h.click(...)`）
        *value = !*value;
    }

    let target_x = if *value { open_x } else { shut_x };
    let mut active = false;

    if instant {
        st.x = target_x;
        st.vx = 0.0;
        st.eased_v = 0.0;
        st.eased_v_vel = 0.0;
        st.swell = if response.hovered() && enabled { 1.035 } else { 1.0 };
        st.swell_vel = 0.0;
        st.color_t = if *value { 1.0 } else { 0.0 };
    } else {
        if !st.held {
            active |= step_phys_spring(&mut st.x, &mut st.vx, target_x, 170.0, 21.5, 0.9, dt, 0.008);
        } else {
            st.vx = if dt > 1e-4 { (st.x - prev_x) / dt } else { 0.0 };
            active = true;
        }
        let vel_scale = 92.0 / track_w.max(1.0);
        let raw_v = if dt > 1e-4 { ((st.x - prev_x) / dt) * vel_scale } else { st.vx * vel_scale };
        active |= step_phys_spring(&mut st.eased_v, &mut st.eased_v_vel, raw_v, 380.0, 34.0, 0.6, dt, 0.25);

        let swell_target = if response.hovered() && enabled { 1.035 } else { 1.0 };
        active |= step_phys_spring(&mut st.swell, &mut st.swell_vel, swell_target, 380.0, 34.0, 0.6, dt, 0.0005);

        let col_target = if *value { 1.0 } else { 0.0 };
        if (st.color_t - col_target).abs() > 1e-4 {
            let step = dt / 0.42;
            st.color_t = if col_target > st.color_t {
                (st.color_t + step).min(1.0)
            } else {
                (st.color_t - step).max(0.0)
            };
            active = true;
        }
        if active {
            ctx.request_repaint();
        }
    }

    let (sx, sy) = liq_toggle_droplet_scales(st.eased_v, st.swell, 36.0);

    // 配色：OFF 中性柔和对比，ON 全量跟随当前主题强调色（零纯白底），水滴珠自动匹配高对比反差
    let acc = accent_opt.unwrap_or_else(|| {
        if cfg!(test) {
            Color32::from_rgb(56, 189, 248)
        } else {
            crate::auralsle_ai_status::plugins::active_accent_color()
        }
    });
    let lum = 0.299 * acc.r() as f32 + 0.587 * acc.g() as f32 + 0.114 * acc.b() as f32;
    let thumb_on = if lum > 168.0 {
        Color32::from_rgb(22, 24, 28)
    } else {
        Color32::WHITE
    };
    let (track_off, track_on, thumb_off, thumb_on, border_off) = if dark {
        (
            Color32::from_rgb(44, 46, 52),
            acc,
            Color32::from_rgb(168, 174, 186),
            thumb_on,
            Color32::from_rgba_unmultiplied(255, 255, 255, 38),
        )
    } else {
        (
            Color32::from_rgb(212, 216, 224),
            acc,
            Color32::WHITE,
            thumb_on,
            Color32::from_rgba_unmultiplied(23, 24, 26, 36),
        )
    };

    let mut track_col = paint::mix(track_off, track_on, st.color_t);
    let mut thumb_col = paint::mix(thumb_off, thumb_on, st.color_t);
    let edge_col = paint::mix(border_off, Color32::TRANSPARENT, st.color_t);
    if !enabled {
        track_col = track_col.gamma_multiply(0.62);
        thumb_col = thumb_col.gamma_multiply(0.58);
    }

    let pill_r = track_h * 0.5;
    painter.rect_filled(rect, pill_r, track_col);
    if edge_col.a() > 2 {
        let stroke_col = if enabled { edge_col } else { edge_col.gamma_multiply(0.65) };
        painter.rect_stroke(rect, pill_r, Stroke::new(1.0_f32, stroke_col), egui::StrokeKind::Inside);
    }

    let thumb_cx = (rect.left() + st.x + thumb_d * 0.5).clamp(rect.left() + pad + thumb_d * 0.5 * sx, rect.right() - pad - thumb_d * 0.5 * sx);
    let thumb_center = Pos2::new(thumb_cx, rect.center().y);
    draw_transformed_ellipse(painter, thumb_center, thumb_d * 0.5 * sx, thumb_d * 0.5 * sy, thumb_col);
    draw_thumb_inner(painter, thumb_center, thumb_d * 0.5, track_col, st.color_t);

    ctx.data_mut(|d| d.insert_temp(state_id, st));
    *value != prev_val
}

// =====================================================================
// 3. Checklist：单弹簧同步方框过冲填充 / 渐进打勾 / 滞后划线 & 全部完成外悬倾倒堆叠
// =====================================================================

#[derive(Clone, Debug, Default)]
pub struct ChecklistRowState {
    pub t: f32,
    pub vel: f32,
    pub last_t: f64,
    pub initialized: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ChecklistHeapAnim {
    pub fell: bool,
    pub started_at: f64,
    pub pos_y: Vec<f32>,
    pub vel_y: Vec<f32>,
    pub pos_x: Vec<f32>,
    pub vel_x: Vec<f32>,
    pub rot: Vec<f32>,
    pub vel_rot: Vec<f32>,
    pub last_t: f64,
}

/// 驱动待办行单一弹簧，返回 `(raw_t, held_clamped, strike_cut, word_alpha)`。
pub fn step_checklist_row(
    ctx: &egui::Context,
    row_id: Id,
    checked: bool,
    instant: bool,
) -> (f32, f32, f32, f32) {
    let target: f32 = if checked { 1.0 } else { 0.0 };
    if instant {
        let held = target;
        let cut = ((held - 0.12) / 0.72).clamp(0.0, 1.0);
        let alpha = 1.0 + (0.42 - 1.0) * held;
        return (target, held, cut, alpha);
    }
    let state_id = row_id.with("bencho-chk-row");
    let now = ctx.input(|i| i.time);
    let mut st = ctx
        .data(|d| d.get_temp::<ChecklistRowState>(state_id))
        .unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        st.t = target;
        st.last_t = now;
    }
    let dt = (now - st.last_t).clamp(0.0, 0.05) as f32;
    st.last_t = now;

    if step_bencho_spring(&mut st.t, &mut st.vel, target, 50.0, dt, 0.004) {
        ctx.request_repaint();
    }
    let raw_t = st.t;
    let held = raw_t.clamp(0.0, 1.0);
    let cut = ((held - 0.12) / 0.72).clamp(0.0, 1.0);
    let word_alpha = 1.0 + (0.42 - 1.0) * held;
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    (raw_t, held, cut, word_alpha)
}

/// 绘制 Bencho `Checklist` 复选框：
/// 外环常驻描边；中心由 `0` 缩放到过冲 `raw_t` 填充并带温和外胀反馈；主题强调色底配高对比对勾由 `held` 渐进绘出。
pub fn draw_checklist_checkbox(c: &Card, x: f32, y: f32, side: f32, raw_t: f32, held: f32) {
    let r = side * 0.32;
    // 固定不动的外部描边环
    c.stroke(x, y, side, side, r, 1.35, Color32::from_rgba_unmultiplied(255, 255, 255, 86));

    let fill_col = if cfg!(test) {
        Color32::from_rgb(56, 189, 248)
    } else {
        crate::auralsle_ai_status::plugins::active_accent_color()
    };
    let lum = 0.299 * fill_col.r() as f32 + 0.587 * fill_col.g() as f32 + 0.114 * fill_col.b() as f32;
    let tick_col = if lum > 155.0 {
        Color32::from_rgb(18, 20, 24)
    } else {
        Color32::WHITE
    };

    // 过冲填充（允许 raw_t > 1.0 带来轻微外胀弹性）
    let fill_scale = raw_t.max(0.0);
    if fill_scale > 0.01 {
        let swell = (fill_scale - 1.0).max(0.0) * 1.4;
        let clamped_s = fill_scale.min(1.0);
        let draw_s = side * clamped_s + swell;
        let cx = x + side * 0.5;
        let cy = y + side * 0.5;
        c.fill(
            cx - draw_s * 0.5,
            cy - draw_s * 0.5,
            draw_s,
            draw_s,
            (draw_s * 0.32).min(r + swell * 0.5),
            fill_col,
        );
    }

    // 对勾矢量 (`viewBox 24x24: M6 12.4 L10.3 16.7 L18 7.6`) 按 held 分两段逐步绘出
    if held > 0.02 {
        let map_pt = |vx: f32, vy: f32| -> (f32, f32) {
            let inset = side * 0.14;
            let span = side - inset * 2.0;
            (x + inset + (vx / 24.0) * span, y + inset + (vy / 24.0) * span)
        };
        let p0 = map_pt(5.5, 12.4);
        let p1 = map_pt(10.2, 17.0);
        let p2 = map_pt(18.5, 7.3);
        let sw = (side * 0.14).clamp(1.6, 2.3);
        let t1 = (held / 0.42).clamp(0.0, 1.0);
        if t1 > 0.0 {
            let mid = (
                p0.0 + (p1.0 - p0.0) * t1,
                p0.1 + (p1.1 - p0.1) * t1,
            );
            c.path(&[p0, mid], sw, tick_col);
        }
        if held > 0.42 {
            let t2 = ((held - 0.42) / 0.58).clamp(0.0, 1.0);
            let end = (
                p1.0 + (p2.0 - p1.0) * t2,
                p1.1 + (p2.1 - p1.1) * t2,
            );
            c.path(&[p1, end], sw, tick_col);
        }
    }
}

/// 根据每行实际文字长度 `runs` 计算 Bencho 倾倒纸堆目标位姿：`(drop_y, drift_x, lean_deg)`。
pub fn compute_checklist_heap(runs: &[f32], row_h: f32, body: f32, span: f32, list_h: f32) -> Vec<(f32, f32, f32)> {
    const MAX_LEAN: f32 = 6.0;
    const REACH: f32 = 40.0;
    const DRIFT: [f32; 5] = [-5.0, 4.0, -2.0, 5.0, -3.0];

    let n = runs.len();
    if n == 0 {
        return Vec::new();
    }
    let inset = (row_h - body) * 0.5;
    let floor_y = (n as f32 * row_h).min(list_h);
    let seat = floor_y - inset - body;
    if n == 1 {
        let drop = (seat).max(0.0);
        return vec![(drop, 0.0, 0.0)];
    }
    let mut leans = vec![0.0f32; n];
    for i in (0..(n - 1)).rev() {
        let over = (runs[i] - runs[i + 1]).max(0.0);
        let add = MAX_LEAN * (1.0 - (-over / REACH).exp());
        leans[i] = (leans[i + 1] + add).clamp(0.0, MAX_LEAN);
    }
    let mid = span * 0.5;
    let mut touch = 1.0f32;
    for i in 0..n.saturating_sub(1) {
        let ink = runs[i].max(runs[i + 1]).max(mid);
        let sin_diff = leans[i].to_radians().sin() - leans[i + 1].to_radians().sin();
        touch = touch.max(1.0 + ((ink - mid) * sin_diff).max(0.0));
    }

    (0..n)
        .map(|i| {
            let rest_top = i as f32 * row_h;
            let pile_top = seat - ((n - 1 - i) as f32) * (body + touch);
            let drop = (pile_top - rest_top).max(0.0);
            let drift = DRIFT[i % DRIFT.len()];
            (drop, drift, leans[i])
        })
        .collect()
}

/// 重力下落 + 触底限幅小回弹曲线（`times = [0, 0.66, 0.84, 1.0]`，`rebound <= min(8, drop * 0.22)`）。
pub fn checklist_fall_rebound_y(drop: f32, elapsed: f32, dur: f32) -> f32 {
    if dur <= 0.0 || elapsed >= dur {
        return drop;
    }
    if elapsed <= 0.0 {
        return 0.0;
    }
    let p = (elapsed / dur).clamp(0.0, 1.0);
    let up = (drop * 0.22).min(8.0);
    if p < 0.66 {
        let k = p / 0.66;
        drop * k * k
    } else if p < 0.84 {
        let k = (p - 0.66) / 0.18;
        let inv = 1.0 - k;
        drop - up * (1.0 - inv * inv)
    } else {
        let k = (p - 0.84) / 0.16;
        (drop - up) + up * (k * k)
    }
}

/// 驱动整个待办列表完成堆叠状态，返回每行当前渲染偏移 `(offset_y, drift_x, lean_deg)`。
pub fn step_checklist_heap(
    ctx: &egui::Context,
    list_id: Id,
    fell: bool,
    targets: &[(f32, f32, f32)],
    instant: bool,
) -> Vec<(f32, f32, f32)> {
    let n = targets.len();
    if n == 0 {
        return Vec::new();
    }
    if instant {
        return if fell { targets.to_vec() } else { vec![(0.0, 0.0, 0.0); n] };
    }
    let state_id = list_id.with("bencho-chk-heap");
    let now = ctx.input(|i| i.time);
    let mut st = ctx
        .data(|d| d.get_temp::<ChecklistHeapAnim>(state_id))
        .unwrap_or_default();

    if st.pos_y.len() != n {
        st.pos_y.resize(n, 0.0);
        st.vel_y.resize(n, 0.0);
        st.pos_x.resize(n, 0.0);
        st.vel_x.resize(n, 0.0);
        st.rot.resize(n, 0.0);
        st.vel_rot.resize(n, 0.0);
        st.fell = fell;
        st.started_at = if fell { now - 1.0 } else { now };
        st.last_t = now;
    }

    if fell != st.fell {
        st.fell = fell;
        st.started_at = now;
    }

    let dt = (now - st.last_t).clamp(0.0, 0.05) as f32;
    st.last_t = now;
    let longest_drop = targets.iter().map(|t| t.0).fold(1.0_f32, f32::max);
    let elapsed = (now - st.started_at).max(0.0) as f32;
    let mut active = false;

    if fell {
        for (i, &(drop, drift, tilt)) in targets.iter().enumerate() {
            let secs = 0.46 * (drop / longest_drop).max(0.0).sqrt();
            let u = if secs <= 1e-4 { 1.0 } else { (elapsed / secs).clamp(0.0, 1.0) };
            let eased_in = u * u;
            st.pos_y[i] = checklist_fall_rebound_y(drop, elapsed, secs);
            st.pos_x[i] = drift * eased_in;
            st.rot[i] = tilt * eased_in;
            st.vel_y[i] = 0.0;
            st.vel_x[i] = 0.0;
            st.vel_rot[i] = 0.0;
            if u < 1.0 {
                active = true;
            }
        }
    } else {
        for i in 0..n {
            active |= step_phys_spring(&mut st.pos_y[i], &mut st.vel_y[i], 0.0, 380.0, 34.0, 0.9, dt, 0.05);
            active |= step_phys_spring(&mut st.pos_x[i], &mut st.vel_x[i], 0.0, 380.0, 34.0, 0.9, dt, 0.05);
            active |= step_phys_spring(&mut st.rot[i], &mut st.vel_rot[i], 0.0, 380.0, 34.0, 0.9, dt, 0.05);
        }
    }

    if active {
        ctx.request_repaint();
    }
    let out: Vec<(f32, f32, f32)> = (0..n).map(|i| (st.pos_y[i], st.pos_x[i], st.rot[i])).collect();
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    out
}

/// 计算以行中心旋转倾斜后的四角矩形/文本微偏移（保留轻度倾倒视效并安全适配硬件栅格化）。
pub fn rotate_point_deg(pt: Pos2, pivot: Pos2, deg: f32) -> Pos2 {
    if deg.abs() < 0.05 {
        return pt;
    }
    let rad = deg.to_radians();
    let (s, c) = rad.sin_cos();
    let d = pt - pivot;
    Pos2::new(pivot.x + d.x * c - d.y * s, pivot.y + d.x * s + d.y * c)
}

// =====================================================================
// 4. Seek：设置页弹性展开搜索图标框
// =====================================================================

#[derive(Clone, Debug, Default)]
struct SeekState {
    open: bool,
    pending_focus: bool,
    opened_at: f64,
    press_until: f64,
    w: f32,
    vw: f32,
    scale: f32,
    scale_vel: f32,
    lean_x: f32,
    lean_x_vel: f32,
    lean_y: f32,
    lean_y_vel: f32,
    busy_until: f64,
    last_query: String,
    last_t: f64,
    initialized: bool,
}

/// `Seek` 展开进度 `p` 与文本框渐显系数 `say = ((p - 0.55) / 0.45).clamp(0, 1)`。
pub fn seek_progress(w: f32, shut: f32, open_w: f32) -> (f32, f32) {
    let span = (open_w - shut).max(1.0);
    let p = ((w - shut) / span).clamp(0.0, 1.0);
    let say = ((p - 0.55) / 0.45).clamp(0.0, 1.0);
    (p, say)
}

/// `Seek` 磁吸光标偏移（半径 `110px`，峰值受控，展开态关闭）。
pub fn seek_magnet_pull(dx: f32, dy: f32, give: f32) -> (f32, f32) {
    const RADIUS: f32 = 110.0;
    let d = dx.hypot(dy);
    if d > RADIUS {
        return (0.0, 0.0);
    }
    let pull = (1.0 - d / RADIUS).powf(1.4) * (2.0 + (give.clamp(0.0, 100.0) / 100.0) * 5.0);
    let inv_d = if d > 1e-4 { 1.0 / d } else { 0.0 };
    (dx * inv_d * pull, dy * inv_d * pull)
}

/// 在设置窗口侧边栏顶部渲染 Bencho `Seek` 弹性搜索控件：
/// 静息左锚定为可磁吸的放大镜圆形按钮（紧邻侧栏折叠图标），按压微缩 90ms 后向右弹性展开为完整圆角胶囊输入框，输入时放大镜脉冲加粗。
pub(crate) fn draw_seek_settings_search(
    ui: &mut egui::Ui,
    skin: &crate::extras::SettingsSkinTheme,
    accent: Color32,
    dark: bool,
    query: &mut String,
) -> bool {
    let ctx = ui.ctx().clone();
    let avail_w = ui.available_width().max(64.0);
    const SHUT: f32 = 34.0;
    const LENS: f32 = 16.0;
    const INSET: f32 = (SHUT - LENS) * 0.5;
    let open_w = avail_w.max(SHUT);
    let (frame_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, SHUT), Sense::hover());

    let input_id = Id::new("cir_settings_search_input");
    let seek_id = Id::new("bencho_seek_settings_state");
    let instant = cfg!(test) || ctx.style().animation_time <= 0.0;
    let now = ctx.input(|i| i.time);

    let mut st = ctx
        .data(|d| d.get_temp::<SeekState>(seek_id))
        .unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        st.open = !query.is_empty();
        st.w = if st.open { open_w } else { SHUT };
        st.scale = 1.0;
        st.last_query = query.clone();
        st.last_t = now;
    }

    let dt = if instant { 1.0 / 60.0 } else { (now - st.last_t).clamp(0.0, 0.05) as f32 };
    st.last_t = now;

    // 快捷键 `Ctrl+K` / `Ctrl+F` 立即展开并请求在输入栏挂载后聚焦
    let shortcut = ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::CTRL, egui::Key::K)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::F)
    });
    if shortcut {
        st.open = true;
        st.pending_focus = true;
        st.opened_at = now;
        st.press_until = 0.0;
    }

    if !query.is_empty() && !st.open {
        st.open = true;
        st.opened_at = now;
    }

    // `90ms` 压缩拍结束后展开，并将聚焦延后到 `TextEdit` 实际挂载帧执行
    if st.press_until > 0.0 {
        if now >= st.press_until || instant {
            st.press_until = 0.0;
            st.open = true;
            st.pending_focus = true;
            st.opened_at = now;
        } else {
            ctx.request_repaint();
        }
    }

    let mut active = false;
    let target_w = if st.open { open_w } else { SHUT };
    if instant {
        st.w = target_w;
        st.vw = 0.0;
    } else {
        active |= step_bencho_spring(&mut st.w, &mut st.vw, target_w, 20.0, dt, 0.05);
    }

    let cur_w = st.w.clamp(SHUT, open_w + 6.0).min(avail_w);
    let (_p, say) = seek_progress(cur_w, SHUT, open_w);

    // 静息态磁吸光标（以左侧静止圆中心度量，避免追随环路抖动）
    let mut mag_target = (0.0f32, 0.0f32);
    let rest_center = Pos2::new(frame_rect.left() + SHUT * 0.5, frame_rect.center().y);
    if !st.open && !instant {
        if let Some(ptr) = ctx.input(|i| i.pointer.hover_pos()) {
            let d = ptr - rest_center;
            mag_target = seek_magnet_pull(d.x, d.y, 46.0);
        }
    }
    if instant {
        st.lean_x = 0.0;
        st.lean_y = 0.0;
    } else {
        active |= step_phys_spring(&mut st.lean_x, &mut st.lean_x_vel, mag_target.0, 260.0, 28.0, 0.7, dt, 0.02);
        active |= step_phys_spring(&mut st.lean_y, &mut st.lean_y_vel, mag_target.1, 260.0, 28.0, 0.7, dt, 0.02);
    }

    // 左锚定向右扩张（静息紧贴侧栏折叠按钮，展开铺满搜索槽位）
    let base_rect = Rect::from_min_size(
        Pos2::new(frame_rect.left() + st.lean_x, frame_rect.center().y - SHUT * 0.5 + st.lean_y),
        egui::vec2(cur_w, SHUT),
    );
    let hit_id = Id::new("bencho_seek_hit_btn");
    let hit_resp = ui.interact(base_rect, hit_id, if st.open { Sense::hover() } else { Sense::click() });
    let hit_resp = if !st.open {
        hit_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::locale::tx("搜索设置 (Ctrl+K)"))
    } else {
        hit_resp
    };

    if !st.open && hit_resp.clicked() {
        if instant {
            st.open = true;
            st.pending_focus = true;
            st.opened_at = now;
        } else {
            st.press_until = now + 0.09;
            ctx.request_repaint();
        }
    }

    let pressing = !st.open && (hit_resp.is_pointer_button_down_on() || st.press_until > now);
    let target_scale = if pressing {
        0.93
    } else if !st.open && hit_resp.hovered() {
        1.045
    } else {
        1.0
    };
    if instant {
        st.scale = target_scale;
    } else {
        active |= step_phys_spring(&mut st.scale, &mut st.scale_vel, target_scale, 320.0, 26.0, 0.65, dt, 0.001);
    }

    let draw_rect = Rect::from_center_size(base_rect.center(), base_rect.size() * st.scale);
    let r_box = draw_rect.height() * 0.5;
    let open_span = (open_w - SHUT).max(1.0);
    let expand_frac = ((cur_w - SHUT) / 14.0).clamp(0.0, 1.0);
    let _ = open_span;
    let active_fill = if dark {
        paint::mix(skin.bg_card, skin.bg_ctrl, 0.48)
    } else {
        paint::mix(skin.bg_card, Color32::WHITE, 0.65)
    };
    let edge_focus = paint::mix(skin.border, accent, 0.35);
    let border_col = paint::mix(skin.border, edge_focus, if st.open { 0.6 } else { 0.25 });

    if st.open || cur_w > SHUT + 0.5 {
        ui.painter().rect_filled(draw_rect, r_box, active_fill.gamma_multiply(expand_frac));
        ui.painter().rect_stroke(
            draw_rect,
            r_box,
            Stroke::new(1.0_f32, border_col.gamma_multiply(expand_frac)),
            egui::StrokeKind::Inside,
        );
    } else if hit_resp.hovered() || pressing {
        let hover_bg = if dark {
            Color32::from_white_alpha(if pressing { 32 } else { 20 })
        } else {
            Color32::from_black_alpha(if pressing { 20 } else { 12 })
        };
        ui.painter().rect_filled(draw_rect, 6.0, hover_bg);
    }

    // 左侧放大镜（18 单位网格，基础线宽 1.5/18 -> 输入脉冲 1.8/18）
    if *query != st.last_query {
        st.last_query = query.clone();
        if !instant {
            st.busy_until = now + 0.34;
        }
    }
    let busy = !instant && now < st.busy_until;
    if busy {
        active = true;
    }

    let base_ink = if dark { Color32::from_gray(172) } else { Color32::from_gray(96) };
    let hi_ink = if dark { Color32::from_gray(236) } else { Color32::from_gray(32) };
    let lens_col = if busy {
        hi_ink
    } else if !st.open && hit_resp.hovered() {
        paint::mix(base_ink, hi_ink, 0.8)
    } else if st.open {
        paint::mix(base_ink, hi_ink, 0.35)
    } else {
        base_ink
    };
    let lens_w = if busy { LENS * (1.8 / 18.0) } else { LENS * (1.5 / 18.0) };
    let lens_x0 = draw_rect.left() + INSET;
    let lens_y0 = draw_rect.center().y - LENS * 0.5;
    let lp = |vx: f32, vy: f32| Pos2::new(lens_x0 + (vx / 18.0) * LENS, lens_y0 + (vy / 18.0) * LENS);
    ui.painter().circle_stroke(lp(7.6, 7.6), (5.4 / 18.0) * LENS, Stroke::new(lens_w, lens_col));
    ui.painter().line_segment([lp(11.6, 11.6), lp(15.4, 15.4)], Stroke::new(lens_w, lens_col));

    // 输入框（仅在展开末段 `say > 0.02` 时呈现；挂载后兑现 `pending_focus`，防止提前聚焦丢失）
    let mut enter_pressed = false;
    if st.open && say > 0.02 {
        let show_clear = !query.is_empty();
        let clear_w = if show_clear { 22.0 } else { 0.0 };
        let field_left = (draw_rect.left() + INSET + LENS + 9.0) + (1.0 - say) * -6.0;
        let field_right = (draw_rect.right() - 10.0 - clear_w).max(field_left + 12.0);
        let field_rect = Rect::from_min_max(
            Pos2::new(field_left, draw_rect.top() + 4.0),
            Pos2::new(field_right, draw_rect.bottom() - 4.0),
        );
        let ink_col = if dark { Color32::from_rgb(240, 240, 244) } else { Color32::from_rgb(24, 24, 26) };
        let hint_col = if dark { Color32::from_gray(142) } else { Color32::from_gray(116) };

        let mut f_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(field_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        f_ui.set_opacity(say);
        f_ui.set_clip_rect(draw_rect.shrink2(egui::vec2(6.0, 2.0)).intersect(ui.clip_rect()));
        f_ui.visuals_mut().text_cursor.blink = true;
        f_ui.visuals_mut().text_cursor.stroke = Stroke::new(1.8_f32, ink_col);
        let te = egui::TextEdit::singleline(query)
            .id(input_id)
            .frame(false)
            .margin(egui::Margin::symmetric(2, 0))
            .text_color(ink_col)
            .font(FontId::proportional(13.0))
            .desired_width(field_rect.width());
        let te_resp = f_ui.add(te);
        if st.pending_focus {
            te_resp.request_focus();
            ctx.memory_mut(|m| m.request_focus(input_id));
            st.pending_focus = false;
            ctx.request_repaint();
        }
        if field_rect.contains(ctx.input(|i| i.pointer.hover_pos()).unwrap_or(Pos2::new(-1e6, -1e6))) {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }

        if query.is_empty() {
            let hint_alpha = say * if te_resp.has_focus() { 0.60 } else { 1.0 };
            f_ui.painter().text(
                Pos2::new(field_rect.left() + 4.0, draw_rect.center().y),
                egui::Align2::LEFT_CENTER,
                "搜索设置… (Ctrl+K)",
                FontId::proportional(12.2),
                hint_col.gamma_multiply(hint_alpha),
            );
        }

        let mut clr_clicked = false;
        let mut over_clear = false;
        if show_clear && say > 0.65 {
            let clr_rect = Rect::from_center_size(
                Pos2::new(draw_rect.right() - 16.0, draw_rect.center().y),
                egui::vec2(20.0, 20.0),
            );
            let clr_resp = ui
                .interact(clr_rect, Id::new("cir_search_kbd_btn"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            over_clear = clr_resp.hovered();
            let bg_c = if clr_resp.hovered() {
                paint::mix(skin.bg_ctrl, accent, 0.25)
            } else {
                skin.bg_ctrl
            };
            ui.painter().circle_filled(clr_rect.center(), 9.0, bg_c);
            ui.painter().text(
                clr_rect.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                FontId::proportional(12.0),
                if dark { Color32::from_gray(200) } else { Color32::from_gray(72) },
            );
            if clr_resp.clicked() {
                clr_clicked = true;
                query.clear();
                st.last_query.clear();
                ctx.memory_mut(|m| m.request_focus(input_id));
            }
        }

        // 点击胶囊内部任意空白区域也保持聚焦，不误触发折叠
        if !clr_clicked
            && !over_clear
            && ctx.input(|i| {
                (i.pointer.primary_pressed() || i.pointer.primary_released())
                    && i.pointer.interact_pos().is_some_and(|p| draw_rect.contains(p))
            })
        {
            te_resp.request_focus();
            ctx.memory_mut(|m| m.request_focus(input_id));
        }

        if te_resp.has_focus() && !cfg!(test) {
            ctx.request_repaint_after(std::time::Duration::from_millis(180));
        }

        let clicked_outside = (now - st.opened_at) > 0.18
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| !draw_rect.expand(4.0).contains(p))
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && (te_resp.has_focus() || !query.is_empty()) {
            query.clear();
            st.last_query.clear();
            st.open = false;
            st.pending_focus = false;
            ctx.memory_mut(|m| m.surrender_focus(input_id));
        } else if clicked_outside && query.trim().is_empty() {
            st.open = false;
            st.pending_focus = false;
            ctx.memory_mut(|m| m.surrender_focus(input_id));
        }

        enter_pressed = te_resp.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
    }

    if active {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(seek_id, st));
    enter_pressed
}

// =====================================================================
// 5. WakeSlider：Bencho（MIT License）无拇指波动竖条滑块
// =====================================================================

#[derive(Clone, Debug, Default)]
struct WakeSliderState {
    energies: Vec<f32>,
    down: bool,
    last_x: f32,
    last_ptr_t: f64,
    speed: f32,
    last_t: f64,
    prev_frac: f32,
    initialized: bool,
}

/// Bencho `WakeSlider` 单步能量计算：
/// `push = (1 - exp(-speed / 900)) * (wake / 60)`（固定 `wake = 60`），掠过竖条区间取极大值，每帧指数衰减 `exp(-dt * 6.5)`。
pub fn step_wake_energies(
    energies: &mut Vec<f32>,
    bars: usize,
    impulse: Option<(usize, usize, f32)>,
    dt_sec: f32,
) -> bool {
    let bars = bars.clamp(4, 128);
    if energies.len() != bars {
        energies.resize(bars, 0.0);
    }
    if let Some((a, b, push)) = impulse {
        let lo = a.min(b).min(bars - 1);
        let hi = a.max(b).min(bars - 1);
        let p = push.clamp(0.0, 1.4);
        for e in &mut energies[lo..=hi] {
            if p > *e {
                *e = p;
            }
        }
    }
    let fall = (-dt_sec.clamp(0.0, 0.05) * 6.5).exp();
    let mut live = false;
    for e in energies.iter_mut() {
        *e *= fall;
        if *e < 0.002 {
            *e = 0.0;
        } else {
            live = true;
        }
    }
    live
}

/// 渲染 Bencho `WakeSlider`：由一组无拇指 3px 圆角竖条构成，点按或快速拖动时经过的竖条按速度掀起高度尾迹波浪并柔和回落。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_wake_slider(
    ui: &mut egui::Ui,
    id: Id,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    width: f32,
    height: f32,
    accent_opt: Option<Color32>,
) -> egui::Response {
    let ctx = ui.ctx().clone();
    let enabled = ui.is_enabled();
    let dark = ctx.style().visuals.dark_mode;
    let instant = cfg!(test) || ctx.style().animation_time <= 0.0;
    let now = ctx.input(|i| i.time);

    let min_v = *range.start();
    let max_v = (*range.end()).max(min_v + 1e-5);
    let span = (max_v - min_v).max(1e-5);

    let alloc_w = width.max(60.0);
    let alloc_h = height.max(22.0);
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(alloc_w, alloc_h), Sense::click_and_drag());

    const BAR_W: f32 = 3.0;
    const GAP: f32 = 4.0;
    let bars = (((alloc_w + GAP) / (BAR_W + GAP)).floor() as usize).clamp(12, 64);
    let pitch = if bars > 1 {
        ((alloc_w - BAR_W) / (bars - 1) as f32).max(BAR_W + 1.2)
    } else {
        BAR_W + GAP
    };
    let total_w = BAR_W + (bars.saturating_sub(1) as f32) * pitch;
    let start_x = rect.center().x - total_w * 0.5;
    let track_span = (total_w - BAR_W).max(1.0);

    let state_id = id.with("bencho_wake_slider");
    let mut st = ctx
        .data(|d| d.get_temp::<WakeSliderState>(state_id))
        .unwrap_or_default();
    let init_frac = ((*value - min_v) / span).clamp(0.0, 1.0);
    if !st.initialized || st.energies.len() != bars {
        st.initialized = true;
        st.energies.resize(bars, 0.0);
        st.prev_frac = init_frac;
        st.last_t = now;
        st.last_ptr_t = now;
    }

    let dt = if instant { 1.0 / 60.0 } else { (now - st.last_t).clamp(0.0, 0.05) as f32 };
    st.last_t = now;

    let mut impulse: Option<(usize, usize, f32)> = None;
    let pointer_down = enabled && ctx.input(|i| i.pointer.primary_down());

    if enabled && (response.is_pointer_button_down_on() || response.dragged() || response.clicked()) {
        if let Some(pos) = response.interact_pointer_pos() {
            let f = ((pos.x - (start_x + BAR_W * 0.5)) / track_span).clamp(0.0, 1.0);
            let raw = min_v + f * span;
            let snapped = if step > 0.0 {
                ((raw / step).round() * step).clamp(min_v, max_v)
            } else {
                raw.clamp(min_v, max_v)
            };
            if (snapped - *value).abs() > 1e-5 {
                *value = snapped;
                response.mark_changed();
            }

            let new_frac = ((*value - min_v) / span).clamp(0.0, 1.0);
            let a = (st.prev_frac * (bars - 1) as f32).round() as usize;
            let b = (new_frac * (bars - 1) as f32).round() as usize;
            let push = if !st.down {
                st.down = pointer_down;
                st.last_x = pos.x;
                st.last_ptr_t = now;
                st.speed = 0.0;
                0.45
            } else {
                let dt_ptr = (now - st.last_ptr_t).max(0.008) as f32;
                let v = (pos.x - st.last_x).abs() / dt_ptr;
                st.speed = st.speed * 0.5 + v * 0.5;
                st.last_x = pos.x;
                st.last_ptr_t = now;
                1.0 - (-st.speed / 900.0).exp()
            };
            if !instant && (push > 0.02 || a != b) {
                impulse = Some((a, b, push.max(if a != b { 0.18 } else { 0.0 })));
            }
            st.prev_frac = new_frac;
        }
    } else if !pointer_down {
        st.down = false;
        st.speed = 0.0;
    }

    if enabled && response.has_focus() {
        let mut dir = 0i32;
        let shift = ctx.input(|i| i.modifiers.shift);
        ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                dir += 1;
            }
            if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                dir -= 1;
            }
        });
        if dir != 0 {
            let kb_step = if step > 0.0 {
                step * if shift { 4.0 } else { 1.0 }
            } else {
                span * if shift { 0.1 } else { 0.02 }
            };
            let next_v = (*value + (dir as f32) * kb_step).clamp(min_v, max_v);
            if (next_v - *value).abs() > 1e-5 {
                *value = next_v;
                response.mark_changed();
                let new_frac = ((*value - min_v) / span).clamp(0.0, 1.0);
                let a = (st.prev_frac * (bars - 1) as f32).round() as usize;
                let b = (new_frac * (bars - 1) as f32).round() as usize;
                let push = 1.0 - (-600.0_f32 / 900.0_f32).exp();
                if !instant {
                    impulse = Some((a, b, push));
                }
                st.prev_frac = new_frac;
            }
        }
    }

    if enabled {
        if response.dragged() || st.down {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if response.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    let final_frac = ((*value - min_v) / span).clamp(0.0, 1.0);
    st.prev_frac = final_frac;
    let active = if instant {
        st.energies.fill(0.0);
        false
    } else {
        step_wake_energies(&mut st.energies, bars, impulse, dt)
    };
    if active {
        ctx.request_repaint();
    }

    let raw_acc = accent_opt.unwrap_or_else(|| {
        if cfg!(test) {
            Color32::from_rgb(76, 194, 255)
        } else {
            crate::auralsle_ai_status::plugins::active_accent_color()
        }
    });
    let lit_base = if enabled {
        raw_acc
    } else if dark {
        Color32::from_gray(110)
    } else {
        Color32::from_gray(168)
    };
    let unlit_col = if !enabled {
        if dark {
            Color32::from_rgba_unmultiplied(150, 155, 165, 36)
        } else {
            Color32::from_rgba_unmultiplied(90, 96, 108, 36)
        }
    } else if dark {
        Color32::from_rgba_unmultiplied(235, 240, 248, 62)
    } else {
        Color32::from_rgba_unmultiplied(24, 28, 36, 58)
    };

    let rest_h = (alloc_h * 0.48).clamp(11.0, 17.0);
    let lit_idx = (final_frac * (bars - 1) as f32).round() as usize;
    let has_val = final_frac > 0.001;
    let cy = rect.center().y;
    let bar_painter = ui
        .painter()
        .with_clip_rect(rect.expand2(Vec2::new(2.0, 12.0)).intersect(ui.clip_rect().expand2(Vec2::new(2.0, 10.0))));

    for i in 0..bars {
        let energy = st.energies[i];
        let bar_h = rest_h * (1.0 + energy * 1.45);
        let bx = start_x + (i as f32) * pitch;
        let bar_rect = Rect::from_min_max(
            Pos2::new(bx, cy - bar_h * 0.5),
            Pos2::new(bx + BAR_W, cy + bar_h * 0.5),
        );
        let is_lit = has_val && i <= lit_idx;
        let col = if is_lit {
            if energy > 0.01 && enabled {
                paint::mix(lit_base, Color32::WHITE, (energy * 0.28).min(0.28))
            } else {
                lit_base
            }
        } else {
            unlit_col
        };
        bar_painter.rect_filled(bar_rect, BAR_W * 0.5, col);
    }

    ctx.data_mut(|d| d.insert_temp(state_id, st));
    response
}

// =====================================================================
// 6. GlassRadioGroup：设置页与子页切页滑块 UI 与弹性贝塞尔动效
// =====================================================================
/*
From Uiverse.io by chase2k25 - https://uiverse.io/chase2k25/slimy-chipmunk-97
MIT License, Copyright (c) chase2k25 (chandu.exe)
Adapted for AuraIsle egui UI & animation while preserving existing theme background colors.
*/

#[derive(Clone, Debug, Default)]
struct GlassGliderState {
    from_x: f32,
    from_w: f32,
    to_x: f32,
    to_w: f32,
    cur_x: f32,
    cur_w: f32,
    start_t: f64,
    last_t: f64,
    last_idx: usize,
    opt_glow: Vec<f32>,
    initialized: bool,
}

/// 求解 `cubic-bezier(0.37, 1.95, 0.66, 0.56)`（不截断超过 `1.0` 的峰值，实现物理弹性过冲回弹）。
pub fn glass_glider_bezier(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    const X1: f32 = 0.37;
    const Y1: f32 = 1.95;
    const X2: f32 = 0.66;
    const Y2: f32 = 0.56;
    let axis = |u: f32, a: f32, b: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * a + 3.0 * inv * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if axis(mid, X1, X2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    axis(0.5 * (lo + hi), Y1, Y2)
}

/// 渲染沿用 Uiverse `glass-radio-group` 结构与 `cubic-bezier(0.37, 1.95, 0.66, 0.56)` 弹性滑块动效的分段切换器；
/// 底色严格沿用设置页现有主题色彩（`surface_bg` / `surface_border`），仅滑块与文字着色跟随 `accent`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_glass_radio_group<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    group_id: Id,
    value: &mut T,
    options: &[(T, &str)],
    widths: &[f32],
    font_size: f32,
    height: f32,
    surface_bg: Color32,
    surface_border: Color32,
    accent: Color32,
    dark: bool,
) -> bool {
    if options.is_empty() || widths.len() != options.len() {
        return false;
    }
    let ctx = ui.ctx().clone();
    let enabled = ui.is_enabled();
    let instant = cfg!(test) || ctx.style().animation_time <= 0.0;
    let now = ctx.input(|i| i.time);

    const PAD: f32 = 3.0;
    const GAP: f32 = 2.0;
    let total_opts_w: f32 = widths.iter().sum::<f32>() + GAP * (options.len().saturating_sub(1) as f32);
    let outer_w = (total_opts_w + PAD * 2.0).max(40.0);
    let outer_h = (height + PAD * 2.0).max(26.0);
    let (outer_rect, _) = ui.allocate_exact_size(egui::vec2(outer_w, outer_h), Sense::hover());

    let selected_idx = options.iter().position(|(o, _)| o == value).unwrap_or(0);
    let mut cell_rects = Vec::with_capacity(options.len());
    let mut cx = outer_rect.left() + PAD;
    let inner_top = outer_rect.top() + PAD;
    let inner_h = (outer_rect.height() - PAD * 2.0).max(16.0);
    for &w in widths {
        cell_rects.push(Rect::from_min_size(Pos2::new(cx, inner_top), egui::vec2(w, inner_h)));
        cx += w + GAP;
    }

    let state_id = group_id.with("uiverse_glass_glider");
    let mut st = ctx
        .data(|d| d.get_temp::<GlassGliderState>(state_id))
        .unwrap_or_default();
    let target_rect = cell_rects[selected_idx];
    let rel_target_x = target_rect.left() - outer_rect.left();
    let rel_target_w = target_rect.width();

    if !st.initialized || st.opt_glow.len() != options.len() {
        st.initialized = true;
        st.from_x = rel_target_x;
        st.from_w = rel_target_w;
        st.to_x = rel_target_x;
        st.to_w = rel_target_w;
        st.cur_x = rel_target_x;
        st.cur_w = rel_target_w;
        st.start_t = now - 1.0;
        st.last_t = now;
        st.last_idx = selected_idx;
        st.opt_glow = (0..options.len())
            .map(|i| if i == selected_idx { 1.0 } else { 0.0 })
            .collect();
    }

    let dt = if instant { 1.0 } else { (now - st.last_t).clamp(0.0, 0.05) as f32 };
    st.last_t = now;

    // 若选中索引变化或外部宽度适配变更：捕获当前真实飞行位置再发起连续弹性插值（连按切页零瞬移）
    if st.last_idx != selected_idx {
        if instant {
            st.from_x = rel_target_x;
            st.from_w = rel_target_w;
            st.to_x = rel_target_x;
            st.to_w = rel_target_w;
            st.cur_x = rel_target_x;
            st.cur_w = rel_target_w;
        } else {
            st.from_x = st.cur_x;
            st.from_w = st.cur_w;
            st.to_x = rel_target_x;
            st.to_w = rel_target_w;
            st.start_t = now;
        }
        st.last_idx = selected_idx;
    } else if (st.to_x - rel_target_x).abs() > 0.5 || (st.to_w - rel_target_w).abs() > 0.5 {
        st.to_x = rel_target_x;
        st.to_w = rel_target_w;
        if instant || (now - st.start_t) >= 0.50 {
            st.from_x = rel_target_x;
            st.from_w = rel_target_w;
            st.cur_x = rel_target_x;
            st.cur_w = rel_target_w;
        }
    }

    const GLIDE_SECS: f32 = 0.50;
    let mut animating = false;
    let glide_k = if instant {
        1.0
    } else {
        let elapsed = (now - st.start_t).max(0.0) as f32;
        if elapsed < GLIDE_SECS {
            animating = true;
            glass_glider_bezier(elapsed / GLIDE_SECS)
        } else {
            1.0
        }
    };
    st.cur_x = st.from_x + (st.to_x - st.from_x) * glide_k;
    st.cur_w = (st.from_w + (st.to_w - st.from_w) * glide_k).max(12.0);

    for (i, g) in st.opt_glow.iter_mut().enumerate() {
        let target_g = if i == selected_idx { 1.0 } else { 0.0 };
        if instant {
            *g = target_g;
        } else if (*g - target_g).abs() > 1e-3 {
            let step = dt / 0.30;
            *g = if target_g > *g {
                (*g + step).min(1.0)
            } else {
                (*g - step).max(0.0)
            };
            animating = true;
        }
    }

    // 1. 外层容器底板（严格沿用设置页既有主题底色，无顶部白条或白色描边）
    let _ = surface_border;
    let p = ui.painter();
    let outer_r = (outer_h * 0.34).clamp(8.0, 13.0);
    p.rect_filled(outer_rect, outer_r, surface_bg);

    // 2. 滑动 `glass-glider` 胶囊（在文字层级之后之下绘制，不绘制白色高亮描边）
    let glider_x = (outer_rect.left() + st.cur_x)
        .clamp(outer_rect.left() + 1.5, (outer_rect.right() - st.cur_w - 1.5).max(outer_rect.left() + 1.5));
    let glider_rect = Rect::from_min_size(
        Pos2::new(glider_x, inner_top),
        egui::vec2(st.cur_w.min(outer_rect.width() - 3.0), inner_h),
    );
    let glider_r = (outer_r - 2.0).max(6.0);
    let glider_fill = if !enabled {
        if dark {
            Color32::from_rgb(0x40, 0x42, 0x47)
        } else {
            Color32::from_rgb(0xd4, 0xd7, 0xdf)
        }
    } else if dark {
        paint::mix(surface_bg, accent, 0.78)
    } else {
        paint::mix(surface_bg, accent, 0.86)
    };
    // 3. 选项响应检测与按压反馈（先探测交互，以让滑动胶囊同步呈现按压下沉与加深变色）
    let mut changed = false;
    let mut resps = Vec::with_capacity(options.len());
    for (idx, ((option, _), cell)) in options.iter().zip(cell_rects.iter()).enumerate() {
        let resp = ui.interact(*cell, group_id.with(("opt", idx)), Sense::click());
        if enabled && resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if enabled && resp.clicked() && *option != *value {
            *value = *option;
            changed = true;
        }
        resps.push(resp);
    }

    let sel_pressed = enabled && resps.get(selected_idx).is_some_and(|r| r.is_pointer_button_down_on());
    let glider_draw_rect = if sel_pressed {
        glider_rect.shrink2(egui::vec2(1.1, 0.8)).translate(egui::vec2(0.0, 0.9))
    } else {
        glider_rect
    };
    let final_glider_fill = if sel_pressed {
        paint::mix(glider_fill, Color32::BLACK, if dark { 0.22 } else { 0.18 })
    } else {
        glider_fill
    };
    if enabled {
        let glow_halo = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if dark { 28 } else { 22 });
        p.rect_filled(glider_draw_rect.expand(1.2), glider_r + 1.2, glow_halo);
    }
    p.rect_filled(glider_draw_rect, glider_r, final_glider_fill);

    // 4. 选项文字层与未选中格的按压瞬时高亮
    let acc_lum = 0.299 * accent.r() as f32 + 0.587 * accent.g() as f32 + 0.114 * accent.b() as f32;
    let active_fg = if !enabled {
        if dark { Color32::from_gray(116) } else { Color32::from_gray(152) }
    } else if acc_lum > 168.0 {
        Color32::from_rgb(20, 22, 26)
    } else {
        Color32::WHITE
    };
    let rest_fg = if !enabled {
        if dark { Color32::from_gray(116) } else { Color32::from_gray(152) }
    } else if dark {
        Color32::from_rgb(220, 224, 232)
    } else {
        Color32::from_rgb(30, 34, 42)
    };
    let hover_fg = if dark { Color32::WHITE } else { Color32::BLACK };

    for (idx, ((_, label), (cell, resp))) in options.iter().zip(cell_rects.iter().zip(resps.iter())).enumerate() {
        let cell_pressed = enabled && resp.is_pointer_button_down_on();
        let g = st.opt_glow[idx];
        if cell_pressed && idx != selected_idx {
            let press_fill = if dark {
                Color32::from_white_alpha(20)
            } else {
                Color32::from_black_alpha(18)
            };
            p.rect_filled(
                cell.shrink2(egui::vec2(1.2, 0.9)).translate(egui::vec2(0.0, 0.9)),
                glider_r,
                press_fill,
            );
        }
        let base_fg = if enabled && resp.hovered() && g < 0.5 {
            paint::mix(rest_fg, hover_fg, 0.85)
        } else {
            rest_fg
        };
        let col = paint::mix(base_fg, active_fg, g);
        let text_center = if cell_pressed {
            cell.center() + egui::vec2(0.0, 0.9)
        } else {
            cell.center()
        };
        p.text(
            text_center,
            egui::Align2::CENTER_CENTER,
            *label,
            FontId::proportional(font_size),
            col,
        );
    }

    if animating {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(state_id, st));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_input_cubic_bezier_and_hop_bounds() {
        assert_eq!(cubic_bezier_out(0.0), 0.0);
        assert_eq!(cubic_bezier_out(1.0), 1.0);
        let mid = cubic_bezier_out(0.4);
        assert!(mid > 0.65 && mid < 0.99, "cubic_bezier_out(0.4)={mid}");
        assert_eq!(hop_letter_offset(0.0, 0), 0.0);
        let peak0 = hop_letter_offset(0.175, 0);
        let peak1 = hop_letter_offset(0.175 + 0.024, 1);
        assert!(peak0 < -2.5 && peak0 >= -3.01, "peak0={peak0}");
        assert!((peak0 - peak1).abs() < 0.05, "stagger mismatch {peak0} vs {peak1}");
        assert_eq!(hop_letter_offset(0.55, 0), 0.0);
    }

    #[test]
    fn liq_toggle_spring_stretches_preserving_area_and_settles() {
        let mut x = 5.0_f32;
        let mut vx = 0.0_f32;
        let mut peak_sx = 1.0_f32;
        for _ in 0..90 {
            let prev = x;
            let _ = step_phys_spring(&mut x, &mut vx, 51.0, 170.0, 21.5, 0.9, 1.0 / 60.0, 0.01);
            let vel = (x - prev) * 60.0;
            let (sx, sy) = liq_toggle_droplet_scales(vel, 1.0, 36.0);
            assert!((sx * sy - 1.0).abs() < 1e-4, "area drift sx={sx} sy={sy}");
            peak_sx = peak_sx.max(sx);
        }
        assert!(peak_sx > 1.04, "droplet should visibly stretch in flight: peak_sx={peak_sx}");
        assert!((x - 51.0).abs() < 0.02, "droplet should settle at target: x={x}");
    }

    #[test]
    fn checklist_single_spring_overshoots_fill_clamps_tick_lags_rule_and_leans_heap() {
        let mut t = 0.0_f32;
        let mut vel = 0.0_f32;
        let mut peak = 0.0_f32;
        let mut saw_lag = false;
        for _ in 0..90 {
            let _ = step_bencho_spring(&mut t, &mut vel, 1.0, 50.0, 1.0 / 60.0, 0.002);
            peak = peak.max(t);
            let held = t.clamp(0.0, 1.0);
            let cut = ((held - 0.12) / 0.72).clamp(0.0, 1.0);
            assert!(held <= 1.0, "tick/word value must stay clamped <= 1.0");
            if held <= 0.12 {
                assert_eq!(cut, 0.0, "rule stays 0 while held <= 0.12");
                saw_lag = true;
            }
            if held >= 0.84 {
                assert_eq!(cut, 1.0, "rule completes by held == 0.84");
            }
        }
        assert!(saw_lag && peak > 1.03, "box fill should overshoot past 1.0: peak={peak}");
        assert!((t - 1.0).abs() < 0.01);

        let heap = compute_checklist_heap(&[180.0, 120.0, 150.0], 34.0, 20.0, 340.0, 200.0);
        assert_eq!(heap.len(), 3);
        assert!(heap[0].2 > heap[1].2 && heap[1].2 == 0.0 && heap[2].2 == 0.0);
        assert!(heap[0].0 > heap[1].0 && heap[1].0 > heap[2].0);

        let single_heap = compute_checklist_heap(&[120.0], 34.0, 24.0, 280.0, 180.0);
        assert_eq!(single_heap.len(), 1);
        assert_eq!(single_heap[0].1, 0.0);
        assert_eq!(single_heap[0].2, 0.0);
    }

    #[test]
    fn seek_spring_width_say_window_and_magnet_decay() {
        let (p0, s0) = seek_progress(34.0, 34.0, 210.0);
        assert_eq!((p0, s0), (0.0, 0.0));
        let (p_mid, s_mid) = seek_progress(122.0, 34.0, 210.0);
        assert!((p_mid - 0.5).abs() < 0.02);
        assert_eq!(s_mid, 0.0, "placeholder stays hidden until p > 0.55");
        let (p_end, s_end) = seek_progress(210.0, 34.0, 210.0);
        assert!((p_end - 1.0).abs() < 1e-4 && (s_end - 1.0).abs() < 1e-4);

        let (mx, my) = seek_magnet_pull(30.0, 0.0, 50.0);
        assert!(mx > 0.0 && mx < 7.0 && my.abs() < 1e-4);
        assert_eq!(seek_magnet_pull(150.0, 0.0, 50.0), (0.0, 0.0));
    }

    #[test]
    fn wake_slider_energy_rises_with_speed_spreads_across_bars_and_decays() {
        let mut e = Vec::new();
        let slow = 1.0 - (-120.0_f32 / 900.0_f32).exp();
        let fast = 1.0 - (-1800.0_f32 / 900.0_f32).exp();
        assert!(fast > slow * 3.0);

        assert!(step_wake_energies(&mut e, 24, Some((3, 12, fast)), 1.0 / 60.0));
        assert!(e[7] > 0.7 && e[0] == 0.0 && e[20] == 0.0);
        for _ in 0..120 {
            step_wake_energies(&mut e, 24, None, 1.0 / 30.0);
        }
        assert!(e.iter().all(|&v| v == 0.0), "all bar wake energies should settle to 0");
    }

    #[test]
    fn glass_glider_bezier_matches_endpoints_and_elastic_overshoot() {
        assert_eq!(glass_glider_bezier(0.0), 0.0);
        assert_eq!(glass_glider_bezier(1.0), 1.0);
        let peak = glass_glider_bezier(0.45);
        assert!(peak > 1.05, "glass glider cubic-bezier(0.37, 1.95, 0.66, 0.56) should overshoot 1.0: peak={peak}");
    }

    fn collect_shapes_flat(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<egui::Shape>) {
        for cs in shapes {
            match &cs.shape {
                egui::Shape::Vec(v) => {
                    for s in v {
                        out.push(s.clone());
                    }
                }
                other => out.push(other.clone()),
            }
        }
    }

    #[test]
    fn seek_idle_hides_circle_mask_and_focused_input_emits_caret_and_glass_has_no_white_rim() {
        let ctx = egui::Context::default();
        let skin = crate::extras::SettingsSkinTheme {
            bg_main: Color32::from_rgb(32, 32, 32),
            bg_side: Color32::from_rgb(32, 32, 32),
            bg_card: Color32::from_rgb(43, 43, 43),
            bg_ctrl: Color32::from_rgb(51, 51, 51),
            border: Color32::from_rgb(62, 62, 62),
        };
        let accent = Color32::from_rgb(10, 132, 255);
        let mut query = String::new();
        let mut tab = 0usize;

        // 1) Idle closed Seek should have NO circular background rect/circle fill behind the lens,
        //    and GlassRadioGroup should have no top white line or white stroke.
        let out_idle = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
                focused: true,
                time: Some(1.0),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(220.0, 36.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            draw_seek_settings_search(ui, &skin, accent, true, &mut query);
                        },
                    );
                    draw_glass_radio_group(
                        ui,
                        Id::new("test-glass-group"),
                        &mut tab,
                        &[(0usize, "专注"), (1usize, "饮水")],
                        &[68.0, 68.0],
                        13.0,
                        28.0,
                        skin.bg_ctrl,
                        skin.border,
                        accent,
                        true,
                    );
                });
            },
        );
        let mut shapes = Vec::new();
        collect_shapes_flat(&out_idle.shapes, &mut shapes);
        let seek_bg_rects = shapes.iter().filter(|s| {
            matches!(s, egui::Shape::Rect(r) if (r.rect.width() - 34.0).abs() < 2.0 && (r.rect.height() - 34.0).abs() < 2.0)
        }).count();
        assert_eq!(seek_bg_rects, 0, "idle closed Seek icon must not render circular mask behind lens");

        let has_white_glider_stroke = shapes.iter().any(|s| match s {
            egui::Shape::Rect(r) => r.stroke.width > 0.0 && r.stroke.color.r() > 200 && r.stroke.color.g() > 200 && r.stroke.color.b() > 200,
            egui::Shape::LineSegment { points, stroke } => {
                (points[0].y - points[1].y).abs() < 0.2
                    && (points[1].x - points[0].x).abs() > 40.0
                    && stroke.color.r() > 200
            }
            _ => false,
        });
        assert!(!has_white_glider_stroke, "glass radio group must not draw white strokes or top white bar");

        // 2) Open Seek via Ctrl+K with window focused -> next pass must paint a vertical caret line segment.
        let ctrl_k = egui::Event::Key {
            key: egui::Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        };
        for frame_i in 0..2 {
            let events = if frame_i == 0 { vec![ctrl_k.clone()] } else { vec![] };
            let out_open = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
                    focused: true,
                    time: Some(2.0 + frame_i as f64 * 0.02),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(220.0, 36.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                draw_seek_settings_search(ui, &skin, accent, true, &mut query);
                            },
                        );
                    });
                },
            );
            if frame_i == 1 {
                let mut open_shapes = Vec::new();
                collect_shapes_flat(&out_open.shapes, &mut open_shapes);
                let has_caret = open_shapes.iter().any(|s| match s {
                    egui::Shape::LineSegment { points, stroke } => {
                        (points[0].x - points[1].x).abs() < 0.2
                            && (points[1].y - points[0].y).abs() >= 10.0
                            && stroke.width >= 1.5
                    }
                    _ => false,
                });
                assert!(has_caret, "focused open Seek TextEdit must emit visible vertical caret");
            }
        }
    }
}
