//! DotIsle 原版「Light & Refraction」光学折射开屏动画（原生 Rust + egui 实现）。
//!
//! 复刻 `Heiamer/DotIsle/Go/settings-center/ui/signature.go` 视觉语言（1.40s 总时长，无背景雪花噪点）：
//! - `0.00..0.56s`：斜向冷暖棱镜光束扫描 + 手写花体 `AuraIsle` 逐字母微浮汇聚与色散收敛
//! - `0.38..0.92s`：棱镜高光扫过字标 + 顶部四芒星晶体闪光 + `灵屿 · v{version}` 淡入
//! - `1.18..1.40s`：整屏遮罩平滑淡出进入设置中心（点击或按 Esc 随时瞬间跳过）

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};

pub const OPENING_DURATION_SECS: f64 = 1.40;
pub const REDUCED_DURATION_SECS: f64 = 0.24;

const SIG_WRITE: f64 = 0.56;
const SIG_HOLD: f64 = 0.62;
const SIG_EXIT: f64 = 0.22;

const LIGHT_TEX_W: usize = 104;
const LIGHT_TEX_H: usize = 65;

const ID_SPLASH_START_T: &str = "auraisle_refraction_splash_start_t_v2";

static SPLASH_PLAYED_SESSION: AtomicBool = AtomicBool::new(false);
static SPLASH_ARMED_FOR_OPEN: AtomicBool = AtomicBool::new(true);
static SPLASH_REPLAY_PENDING: AtomicBool = AtomicBool::new(false);

fn should_trigger_on_open(
    enabled: bool,
    every_open: bool,
    armed: &AtomicBool,
    played_session: &AtomicBool,
) -> bool {
    if !enabled {
        return false;
    }
    if every_open {
        if armed.swap(false, Ordering::AcqRel) {
            played_session.store(true, Ordering::Release);
            return true;
        }
        return false;
    }
    if !played_session.swap(true, Ordering::AcqRel) {
        armed.store(false, Ordering::Release);
        return true;
    }
    false
}

/// 标记下次重新打开设置窗口时允许再次触发开屏动画。
pub fn arm_for_next_open() {
    SPLASH_ARMED_FOR_OPEN.store(true, Ordering::Release);
}

/// 设置窗口关闭时清理当前开屏状态，并为下次打开重新布防。
pub fn on_settings_closed(ctx: &egui::Context) {
    dismiss(ctx);
    arm_for_next_open();
}

#[cfg(feature = "sdk-js")]
const WORDMARK_FONT_BYTES: &[u8] = include_bytes!("../assets/fonts/Allura-Regular.ttf");

/// 打开设置窗口时根据配置触发开屏动画（支持每次打开播放，或仅进程启动后首次打开播放）。
pub fn trigger_on_open(ctx: &egui::Context, enabled: bool, every_open: bool) {
    if cfg!(test) {
        return;
    }
    if SPLASH_REPLAY_PENDING.swap(false, Ordering::AcqRel) {
        SPLASH_ARMED_FOR_OPEN.store(false, Ordering::Release);
        SPLASH_PLAYED_SESSION.store(true, Ordering::Release);
        let now = ctx.input(|i| i.time);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SPLASH_START_T), Some(now)));
        ctx.request_repaint();
        return;
    }
    if should_trigger_on_open(enabled, every_open, &SPLASH_ARMED_FOR_OPEN, &SPLASH_PLAYED_SESSION) {
        let now = ctx.input(|i| i.time);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SPLASH_START_T), Some(now)));
        ctx.request_repaint();
    }
}

/// 每次进程首次打开设置窗口时自动触发一次开屏动画（兼容旧调用方）。
pub fn trigger_if_first_open(ctx: &egui::Context, enabled: bool) {
    trigger_on_open(ctx, enabled, false);
}

/// 手动请求立即重播一次开屏动画（关于页按钮 / 更新引导现场演示按钮）。
pub fn request_replay(ctx: &egui::Context) {
    if cfg!(test) {
        return;
    }
    SPLASH_REPLAY_PENDING.store(false, Ordering::Release);
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SPLASH_START_T), Some(now)));
    ctx.request_repaint();
}

/// 停止并清理开屏状态（窗口关闭或用户点击/Esc 跳过）。
pub fn dismiss(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SPLASH_START_T), None::<f64>));
}

pub fn ease_out_cubic(x: f64) -> f64 {
    let u = 1.0 - x.clamp(0.0, 1.0);
    1.0 - u * u * u
}

pub fn ease_out_quint(x: f64) -> f64 {
    let u = 1.0 - x.clamp(0.0, 1.0);
    1.0 - u * u * u * u * u
}

pub fn ease_in_out_cubic(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        let t = -2.0 * x + 2.0;
        1.0 - (t * t * t) / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplashTimeline {
    pub t_norm: f64,
    pub word_progress: f64,
    pub beam_progress: f64,
    pub sheen_progress: f64,
    pub glint_alpha: f32,
    pub version_alpha: f32,
    pub global_alpha: f32,
    pub done: bool,
}

pub fn evaluate_timeline(elapsed: f64, reduced_motion: bool) -> SplashTimeline {
    let total = if reduced_motion {
        REDUCED_DURATION_SECS
    } else {
        OPENING_DURATION_SECS
    };
    let t = (elapsed / total).clamp(0.0, 1.0);
    if elapsed >= total {
        return SplashTimeline {
            t_norm: 1.0,
            word_progress: 1.0,
            beam_progress: 1.0,
            sheen_progress: 1.0,
            glint_alpha: 0.0,
            version_alpha: 0.0,
            global_alpha: 0.0,
            done: true,
        };
    }
    if reduced_motion {
        let exit = ease_in_out_cubic(((elapsed - 0.08) / 0.16).clamp(0.0, 1.0));
        let alpha = (1.0 - exit) as f32;
        return SplashTimeline {
            t_norm: t,
            word_progress: 1.0,
            beam_progress: 0.5,
            sheen_progress: 0.0,
            glint_alpha: 0.0,
            version_alpha: alpha * 0.74,
            global_alpha: alpha,
            done: false,
        };
    }

    let word_progress = (elapsed / SIG_WRITE).clamp(0.0, 1.0);
    let beam_progress = (t / 0.90).clamp(0.0, 1.0);
    let sheen_progress = ((t - 0.38) / 0.52).clamp(0.0, 1.0);
    let glint_alpha = if t > 0.56 && t < 0.92 {
        (std::f64::consts::PI * ((t - 0.56) / 0.36).clamp(0.0, 1.0)).sin() as f32
    } else {
        0.0
    };
    let exit_u = ((elapsed - (SIG_WRITE + SIG_HOLD)) / SIG_EXIT).clamp(0.0, 1.0);
    let global = 1.0 - ease_in_out_cubic(exit_u);
    let ver_in = ease_out_cubic(((t - 0.36) / 0.24).clamp(0.0, 1.0));

    SplashTimeline {
        t_norm: t,
        word_progress,
        beam_progress,
        sheen_progress,
        glint_alpha,
        version_alpha: (ver_in * global * 0.74) as f32,
        global_alpha: global as f32,
        done: false,
    }
}

/// 当开屏遮罩处于完全不透明阶段（`global_alpha >= 0.995`）时返回 `true`，
/// 允许 `settings_ui` 暂停绘制底层控件，保持满帧丝滑。
pub fn is_opaque_phase(ctx: &egui::Context) -> bool {
    if cfg!(test) {
        return false;
    }
    let Some(start) = ctx.data(|d| d.get_temp::<Option<f64>>(egui::Id::new(ID_SPLASH_START_T)).flatten()) else {
        return false;
    };
    let now = ctx.input(|i| i.time);
    let reduced = ctx.style().animation_time <= 0.0;
    let tl = evaluate_timeline((now - start).max(0.0), reduced);
    !tl.done && tl.global_alpha >= 0.995
}

#[derive(Clone)]
struct GlyphLayer {
    rect_rel: Rect,
    gx_norm: f64,
    #[cfg(feature = "sdk-js")]
    texture: TextureHandle,
    #[cfg(not(feature = "sdk-js"))]
    ch: char,
}

#[derive(Clone)]
struct CalligraphyWordmarkCache {
    key_w: i32,
    key_h: i32,
    ppp_q: i32,
    word_bounds_rel: Rect,
    glint_rel: Vec2,
    glyphs: Vec<GlyphLayer>,
    light_tex: Option<TextureHandle>,
}

fn build_calligraphy_cache(ctx: &egui::Context, vp_rect: Rect) -> CalligraphyWordmarkCache {
    let wf = vp_rect.width().max(120.0);
    let hf = vp_rect.height().max(90.0);
    let wi = wf.round() as i32;
    let hi = hf.round() as i32;
    let ppp = ctx.pixels_per_point().max(1.0);
    let ppp_q = (ppp * 100.0).round() as i32;

    #[cfg(feature = "sdk-js")]
    if let Some(cache) = build_glyph_textures(ctx, wi, hi, ppp, ppp_q, wf, hf) {
        return cache;
    }

    build_fallback_cache(wi, hi, ppp_q, wf, hf)
}

#[cfg(feature = "sdk-js")]
fn build_glyph_textures(
    ctx: &egui::Context,
    key_w: i32,
    key_h: i32,
    ppp: f32,
    ppp_q: i32,
    vp_w: f32,
    vp_h: f32,
) -> Option<CalligraphyWordmarkCache> {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
    let font = FontRef::try_from_slice(WORDMARK_FONT_BYTES).ok()?;
    let word = "AuraIsle";
    let probe_scale = 120.0_f32;

    let measure_run = |px_h: f32| -> Option<(f32, f32, f32, f32, Vec<(char, ab_glyph::GlyphId, f32)>)> {
        let sf = font.as_scaled(PxScale::from(px_h));
        let mut cursor_x = 0.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        let mut placed = Vec::with_capacity(word.chars().count());
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for ch in word.chars() {
            let gid = sf.glyph_id(ch);
            if let Some(p) = prev {
                cursor_x += sf.kern(p, gid);
            }
            let g = gid.with_scale_and_position(PxScale::from(px_h), ab_glyph::point(cursor_x, 0.0));
            if let Some(og) = font.outline_glyph(g) {
                let b = og.px_bounds();
                min_x = min_x.min(b.min.x);
                min_y = min_y.min(b.min.y);
                max_x = max_x.max(b.max.x);
                max_y = max_y.max(b.max.y);
            }
            placed.push((ch, gid, cursor_x));
            cursor_x += sf.h_advance(gid);
            prev = Some(gid);
        }
        if !min_x.is_finite() || max_x <= min_x || max_y <= min_y {
            return None;
        }
        Some((min_x, min_y, max_x, max_y, placed))
    };

    let (p_min_x, p_min_y, p_max_x, p_max_y, _) = measure_run(probe_scale)?;
    let raw_w = (p_max_x - p_min_x).max(1.0);
    let raw_h = (p_max_y - p_min_y).max(1.0);
    let aspect = raw_w / raw_h;

    let mut target_w = (vp_w * 0.56).min(450.0);
    let mut target_h = target_w / aspect;
    let max_h = vp_h * 0.36;
    if target_h > max_h {
        target_h = max_h;
        target_w = target_h * aspect;
    }

    let final_px_h = (probe_scale * (target_w / raw_w) * ppp).clamp(24.0, 960.0);
    let (f_min_x, f_min_y, f_max_x, f_max_y, placed) = measure_run(final_px_h)?;
    let total_log_w = (f_max_x - f_min_x) / ppp;
    let total_log_h = (f_max_y - f_min_y) / ppp;
    let pad_px = 4_i32;

    let mut glyphs = Vec::with_capacity(placed.len());
    let mut glint_rel = Vec2::new(total_log_w * 0.14, -total_log_h * 0.36);

    for (idx, (ch, gid, gx)) in placed.into_iter().enumerate() {
        let g = gid.with_scale_and_position(PxScale::from(final_px_h), ab_glyph::point(gx, 0.0));
        let Some(og) = font.outline_glyph(g) else {
            continue;
        };
        let b = og.px_bounds();
        let bw = ((b.max.x - b.min.x).ceil() as i32 + pad_px * 2).max(4) as usize;
        let bh = ((b.max.y - b.min.y).ceil() as i32 + pad_px * 2).max(4) as usize;
        let mut rgba = vec![255u8; bw * bh * 4];
        for chunk in rgba.chunks_exact_mut(4) {
            chunk[3] = 0;
        }
        og.draw(|rx, ry, cov| {
            let px = rx as i32 + pad_px;
            let py = ry as i32 + pad_px;
            if px >= 0 && (px as usize) < bw && py >= 0 && (py as usize) < bh {
                let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                let off = (py as usize * bw + px as usize) * 4 + 3;
                if a > rgba[off] {
                    rgba[off] = a;
                }
            }
        });
        let tex_name = format!("auraisle_sig_glyph_{idx}_{ppp_q}");
        let tex = ctx.load_texture(tex_name, ColorImage::from_rgba_unmultiplied([bw, bh], &rgba), TextureOptions::LINEAR);

        let min_x_rel = (b.min.x - pad_px as f32 - f_min_x) / ppp - total_log_w * 0.5;
        let min_y_rel = (b.min.y - pad_px as f32 - f_min_y) / ppp - total_log_h * 0.5;
        let rect_rel = Rect::from_min_size(Pos2::new(min_x_rel, min_y_rel), Vec2::new(bw as f32 / ppp, bh as f32 / ppp));
        let gx_norm = ((rect_rel.center().x + total_log_w * 0.5) / total_log_w.max(1.0)) as f64;
        if ch == 'I' {
            glint_rel = Vec2::new(rect_rel.right() - rect_rel.width() * 0.14, rect_rel.top() + rect_rel.height() * 0.14);
        }
        glyphs.push(GlyphLayer {
            rect_rel,
            gx_norm: gx_norm.clamp(0.0, 1.0),
            texture: tex,
        });
    }

    if glyphs.is_empty() {
        return None;
    }

    Some(CalligraphyWordmarkCache {
        key_w,
        key_h,
        ppp_q,
        word_bounds_rel: Rect::from_center_size(Pos2::ZERO, Vec2::new(total_log_w, total_log_h)),
        glint_rel,
        glyphs,
        light_tex: None,
    })
}

#[allow(unused_variables)]
fn build_fallback_cache(
    key_w: i32,
    key_h: i32,
    ppp_q: i32,
    vp_w: f32,
    vp_h: f32,
) -> CalligraphyWordmarkCache {
    let word = "AuraIsle";
    let char_count = word.chars().count().max(1);
    let total_w = (vp_w * 0.50).min(380.0);
    let total_h = (total_w * 0.24).min(vp_h * 0.30);
    let step_w = total_w / char_count as f32;
    #[allow(unused_mut)]
    let mut glyphs = Vec::with_capacity(char_count);
    let mut glint_rel = Vec2::new(total_w * 0.12, -total_h * 0.36);

    for (idx, ch) in word.chars().enumerate() {
        let min_x = -total_w * 0.5 + idx as f32 * step_w;
        let rect_rel = Rect::from_min_size(Pos2::new(min_x, -total_h * 0.5), Vec2::new(step_w, total_h));
        if ch == 'I' {
            glint_rel = Vec2::new(rect_rel.right() - step_w * 0.15, rect_rel.top() + total_h * 0.14);
        }
        #[cfg(not(feature = "sdk-js"))]
        glyphs.push(GlyphLayer {
            rect_rel,
            gx_norm: idx as f64 / (char_count - 1).max(1) as f64,
            ch,
        });
    }

    CalligraphyWordmarkCache {
        key_w,
        key_h,
        ppp_q,
        word_bounds_rel: Rect::from_center_size(Pos2::ZERO, Vec2::new(total_w, total_h)),
        glint_rel,
        glyphs,
        light_tex: None,
    }
}

/// 生成 DotIsle `paintOpeningLight` 同款 104×65 光学折射与冷暖色散柔光场 RGBA 像素缓冲。
pub fn render_light_field(tl: &SplashTimeline, dark: bool, reduced_motion: bool) -> Vec<u8> {
    let mut rgba = vec![0u8; LIGHT_TEX_W * LIGHT_TEX_H * 4];
    if tl.global_alpha <= 0.002 {
        return rgba;
    }

    let beam_pos = -0.24 + 1.46 * tl.beam_progress.clamp(0.0, 1.0);
    let beam_env = (std::f64::consts::PI * (tl.t_norm / 0.90).clamp(0.0, 1.0))
        .sin()
        .max(0.0)
        * if reduced_motion { 0.35 } else { 1.0 };

    let (core_rgb, cool_rgb, warm_rgb, halo_rgb) = if dark {
        (
            [224.0_f64, 242.0, 254.0],
            [56.0, 189.0, 248.0],
            [251.0, 191.0, 36.0],
            [125.0, 211.0, 252.0],
        )
    } else {
        (
            [255.0_f64, 255.0, 255.0],
            [14.0, 165.0, 233.0],
            [245.0, 158.0, 11.0],
            [224.0, 242.0, 254.0],
        )
    };

    for y in 0..LIGHT_TEX_H {
        let ny = (y as f64 + 0.5) / LIGHT_TEX_H as f64;
        let dy_c = ny - 0.47;
        for x in 0..LIGHT_TEX_W {
            let nx = (x as f64 + 0.5) / LIGHT_TEX_W as f64;
            let dx_c = nx - 0.5;
            let diag = nx * 0.78 + ny * 0.44 - 0.11;

            let d_core = (diag - beam_pos) / 0.135;
            let core = (-d_core * d_core).exp();

            let d_cool = (diag - (beam_pos + 0.055)) / 0.175;
            let cool = (-d_cool * d_cool).exp();

            let d_warm = (diag - (beam_pos - 0.055)) / 0.175;
            let warm = (-d_warm * d_warm).exp();

            let halo = (-(dx_c * dx_c * 5.6 + dy_c * dy_c * 9.0)).exp();

            let w_core = core * if dark { 0.18 } else { 0.40 } * beam_env;
            let w_cool = cool * if dark { 0.15 } else { 0.13 } * beam_env;
            let w_warm = warm * if dark { 0.10 } else { 0.10 } * beam_env;
            let w_halo = halo * if dark { 0.11 } else { 0.24 };

            let w_sum = (w_core + w_cool + w_warm + w_halo).clamp(0.0, 1.0);
            let off = (y * LIGHT_TEX_W + x) * 4;
            if w_sum <= 0.002 {
                continue;
            }
            let r = (core_rgb[0] * w_core + cool_rgb[0] * w_cool + warm_rgb[0] * w_warm + halo_rgb[0] * w_halo) / w_sum;
            let g = (core_rgb[1] * w_core + cool_rgb[1] * w_cool + warm_rgb[1] * w_warm + halo_rgb[1] * w_halo) / w_sum;
            let b = (core_rgb[2] * w_core + cool_rgb[2] * w_cool + warm_rgb[2] * w_warm + halo_rgb[2] * w_halo) / w_sum;
            let a = (w_sum * tl.global_alpha as f64).clamp(0.0, 1.0);

            rgba[off] = r.round().clamp(0.0, 255.0) as u8;
            rgba[off + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[off + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[off + 3] = (a * 255.0).round() as u8;
        }
    }
    rgba
}

fn draw_star_glint(painter: &egui::Painter, center: Pos2, arm: f32, rot_rad: f32, col: Color32) {
    if col.a() == 0 || arm <= 0.5 {
        return;
    }
    let waist = (arm * 0.17).max(0.9);
    let (sin_r, cos_r) = rot_rad.sin_cos();
    let rot_pt = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(
            center.x + dx * cos_r - dy * sin_r,
            center.y + dx * sin_r + dy * cos_r,
        )
    };
    let h_poly = vec![
        rot_pt(-arm, 0.0),
        rot_pt(0.0, -waist),
        rot_pt(arm, 0.0),
        rot_pt(0.0, waist),
    ];
    let v_poly = vec![
        rot_pt(0.0, -arm),
        rot_pt(waist, 0.0),
        rot_pt(0.0, arm),
        rot_pt(-waist, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(h_poly, col, egui::Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(v_poly, col, egui::Stroke::NONE));
}

/// 在设置窗口顶层渲染 DotIsle「Light & Refraction」光学折射手写体开屏动画。
pub fn draw_overlay(ctx: &egui::Context, dark: bool) -> bool {
    if cfg!(test) {
        return false;
    }
    let Some(start) = ctx.data(|d| d.get_temp::<Option<f64>>(egui::Id::new(ID_SPLASH_START_T)).flatten()) else {
        return false;
    };
    let now = ctx.input(|i| i.time);
    let reduced = ctx.style().animation_time <= 0.0;
    let tl = evaluate_timeline((now - start).max(0.0), reduced);
    let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if tl.done || esc_pressed {
        dismiss(ctx);
        ctx.request_repaint();
        return false;
    }

    let vp_rect = ctx.input(|i| {
        i.viewport()
            .inner_rect
            .map(|r| Rect::from_min_size(Pos2::ZERO, r.size()))
            .unwrap_or_else(|| i.screen_rect())
    });
    let wi = vp_rect.width().round() as i32;
    let hi = vp_rect.height().round() as i32;
    let ppp_q = (ctx.pixels_per_point().max(1.0) * 100.0).round() as i32;

    let cache_id = egui::Id::new("auraisle_refraction_cache_v2");
    let mut cache = {
        let existing = ctx.data(|d| d.get_temp::<CalligraphyWordmarkCache>(cache_id));
        match existing {
            Some(c) if c.key_w == wi && c.key_h == hi && c.ppp_q == ppp_q => c,
            _ => build_calligraphy_cache(ctx, vp_rect),
        }
    };

    let light_rgba = render_light_field(&tl, dark, reduced);
    let light_img = ColorImage::from_rgba_unmultiplied([LIGHT_TEX_W, LIGHT_TEX_H], &light_rgba);
    match cache.light_tex.as_mut() {
        Some(tex) => tex.set(light_img, TextureOptions::LINEAR),
        None => {
            cache.light_tex = Some(ctx.load_texture("auraisle_splash_light_field", light_img, TextureOptions::LINEAR));
        }
    }
    ctx.data_mut(|d| d.insert_temp(cache_id, cache.clone()));

    let surface_col = if dark {
        Color32::from_rgb(0x1C, 0x1E, 0x24)
    } else {
        Color32::from_rgb(0xF3, 0xF4, 0xF8)
    };
    let ink_rgb = if dark {
        (247u8, 248u8, 252u8)
    } else {
        (24u8, 26u8, 34u8)
    };
    let sub_rgb = if dark {
        (164u8, 172u8, 188u8)
    } else {
        (96u8, 104u8, 118u8)
    };

    let mut clicked_skip = false;
    egui::Area::new(egui::Id::new("auraisle_opening_splash_overlay"))
        .order(egui::Order::Tooltip)
        .fixed_pos(vp_rect.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(vp_rect.size(), egui::Sense::click());
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                clicked_skip = true;
            }
            let p = ui.painter();
            p.rect_filled(
                rect,
                0.0,
                Color32::from_rgba_unmultiplied(
                    surface_col.r(),
                    surface_col.g(),
                    surface_col.b(),
                    (255.0 * tl.global_alpha).round() as u8,
                ),
            );

            // 1. 光学折射冷暖扫光底纹（无任何雪花噪点）
            if let Some(light_tex) = &cache.light_tex {
                p.image(
                    light_tex.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }

            // 2. 手写花体 AuraIsle 字标：逐字母错峰微浮 + 冷暖色散收敛 + 棱镜扫光
            let center = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.46);
            let macro_scale = if reduced {
                1.0_f32
            } else {
                0.985 + 0.015 * ease_out_cubic((tl.t_norm / 0.85).clamp(0.0, 1.0)) as f32
            };
            let uv_full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let sheen_center = -0.22 + 1.44 * ease_out_cubic(tl.sheen_progress);
            let sheen_env = if !reduced && tl.t_norm > 0.38 && tl.t_norm < 0.92 {
                (ease_out_cubic((tl.sheen_progress / 0.18).clamp(0.0, 1.0))
                    * (1.0 - ease_out_cubic(((tl.sheen_progress - 0.78) / 0.22).clamp(0.0, 1.0))))
                .max(0.0)
            } else {
                0.0
            };

            let n_glyphs = cache.glyphs.len().max(1);
            for (idx, g) in cache.glyphs.iter().enumerate() {
                let stagger = idx as f64 / n_glyphs as f64 * 0.46;
                let u = if reduced {
                    1.0
                } else {
                    ((tl.word_progress - stagger) / 0.54).clamp(0.0, 1.0)
                };
                if u <= 0.002 {
                    continue;
                }
                let move_p = ease_out_quint(u);
                let sc_local = (0.86 + 0.14 * ease_out_cubic(u)) as f32 * macro_scale;
                let fill_a = ease_out_cubic((u / 0.55).clamp(0.0, 1.0)) * tl.global_alpha as f64;
                let tx = -9.0 * (1.0 - move_p) as f32;
                let ty = 11.0 * (1.0 - move_p) as f32;

                let rel_center = g.rect_rel.center().to_vec2() * macro_scale + Vec2::new(tx, ty);
                let glyph_size = g.rect_rel.size() * sc_local;
                let glyph_rect = Rect::from_center_size(center + rel_center, glyph_size);

                // 色散重影收敛（冷青与暖琥珀沿斜向聚拢）
                let disp = if reduced {
                    0.0
                } else {
                    1.0 - ease_out_cubic(((u - 0.04) / 0.76).clamp(0.0, 1.0))
                };
                if disp > 0.01 && fill_a > 0.01 {
                    let off_x = (4.2 * disp) as f32;
                    let off_y = (-1.6 * disp) as f32;
                    let cool_col = if dark {
                        Color32::from_rgba_unmultiplied(125, 211, 252, (255.0 * 0.46 * disp * fill_a) as u8)
                    } else {
                        Color32::from_rgba_unmultiplied(2, 132, 199, (255.0 * 0.30 * disp * fill_a) as u8)
                    };
                    let warm_col = if dark {
                        Color32::from_rgba_unmultiplied(252, 211, 77, (255.0 * 0.38 * disp * fill_a) as u8)
                    } else {
                        Color32::from_rgba_unmultiplied(234, 88, 12, (255.0 * 0.24 * disp * fill_a) as u8)
                    };
                    #[cfg(feature = "sdk-js")]
                    {
                        p.image(g.texture.id(), glyph_rect.translate(Vec2::new(off_x, off_y)), uv_full, cool_col);
                        p.image(g.texture.id(), glyph_rect.translate(Vec2::new(-off_x, -off_y)), uv_full, warm_col);
                    }
                    #[cfg(not(feature = "sdk-js"))]
                    {
                        let fs = (glyph_size.y * 0.78).clamp(24.0, 82.0);
                        p.text(glyph_rect.center() + Vec2::new(off_x, off_y), egui::Align2::CENTER_CENTER, g.ch, egui::FontId::proportional(fs), cool_col);
                        p.text(glyph_rect.center() - Vec2::new(off_x, off_y), egui::Align2::CENTER_CENTER, g.ch, egui::FontId::proportional(fs), warm_col);
                    }
                }

                // 主字形墨色本体
                let main_col = Color32::from_rgba_unmultiplied(
                    ink_rgb.0,
                    ink_rgb.1,
                    ink_rgb.2,
                    (255.0 * fill_a).round() as u8,
                );
                #[cfg(feature = "sdk-js")]
                p.image(g.texture.id(), glyph_rect, uv_full, main_col);
                #[cfg(not(feature = "sdk-js"))]
                p.text(
                    glyph_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    g.ch,
                    egui::FontId::proportional((glyph_size.y * 0.78).clamp(24.0, 82.0)),
                    main_col,
                );

                // 棱镜扫光高光层
                if sheen_env > 0.01 && fill_a > 0.35 {
                    let dist = (g.gx_norm - sheen_center) / 0.24;
                    let beam_k = (-dist * dist).exp() * sheen_env * tl.global_alpha as f64;
                    if beam_k > 0.02 {
                        let sheen_col = if dark {
                            Color32::from_rgba_unmultiplied(186, 230, 253, (255.0 * 0.42 * beam_k) as u8)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * 0.56 * beam_k) as u8)
                        };
                        #[cfg(feature = "sdk-js")]
                        p.image(g.texture.id(), glyph_rect, uv_full, sheen_col);
                        #[cfg(not(feature = "sdk-js"))]
                        p.text(
                            glyph_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            g.ch,
                            egui::FontId::proportional((glyph_size.y * 0.78).clamp(24.0, 82.0)),
                            sheen_col,
                        );
                    }
                }
            }

            // 3. 右上晶体四芒星微芒
            let glint_a = tl.glint_alpha * tl.global_alpha;
            if glint_a > 0.01 {
                let glint_pos = center + cache.glint_rel * macro_scale;
                let arm = 5.4 + 2.8 * glint_a;
                let rot = -14.0_f32.to_radians();
                let halo_col = if dark {
                    Color32::from_rgba_unmultiplied(125, 211, 252, (255.0 * 0.28 * glint_a) as u8)
                } else {
                    Color32::from_rgba_unmultiplied(56, 189, 248, (255.0 * 0.24 * glint_a) as u8)
                };
                let core_col = Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    (255.0 * if dark { 0.85 } else { 0.76 } * glint_a) as u8,
                );
                draw_star_glint(p, glint_pos, arm * 1.35, rot, halo_col);
                draw_star_glint(p, glint_pos, arm, rot, core_col);
            }

            // 4. 中文副标与跳过提示
            if tl.version_alpha > 0.002 {
                let sub_col = Color32::from_rgba_unmultiplied(
                    sub_rgb.0,
                    sub_rgb.1,
                    sub_rgb.2,
                    (255.0 * tl.version_alpha).round() as u8,
                );
                p.text(
                    Pos2::new(rect.center().x, center.y + cache.word_bounds_rel.height() * 0.52 + 20.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{} · v{}", crate::locale::tx("灵屿"), env!("CARGO_PKG_VERSION")),
                    egui::FontId::proportional(12.5),
                    sub_col,
                );
            }

            let hint_a = (130.0 * tl.global_alpha).round() as u8;
            if hint_a > 2 {
                p.text(
                    Pos2::new(rect.center().x, rect.bottom() - 22.0),
                    egui::Align2::CENTER_CENTER,
                    crate::locale::tx("点击任意处或按 Esc 跳过"),
                    egui::FontId::proportional(10.8),
                    Color32::from_rgba_unmultiplied(sub_rgb.0, sub_rgb.1, sub_rgb.2, hint_a),
                );
            }
        });

    if clicked_skip {
        dismiss(ctx);
        ctx.request_repaint();
        return false;
    }
    ctx.request_repaint();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_timeline_covers_write_hold_exit_and_reduced_motion() {
        let s0 = evaluate_timeline(0.0, false);
        assert!(!s0.done);
        assert!((s0.word_progress - 0.0).abs() < 1e-4);
        assert!((s0.global_alpha - 1.0).abs() < 1e-4);

        let mid_hold = evaluate_timeline(0.85, false);
        assert!(!mid_hold.done);
        assert!((mid_hold.word_progress - 1.0).abs() < 1e-4);
        assert!(mid_hold.global_alpha >= 0.995);
        assert!(mid_hold.version_alpha > 0.2);

        let exit = evaluate_timeline(1.29, false);
        assert!(!exit.done);
        assert!(exit.global_alpha < 0.7 && exit.global_alpha > 0.1);

        let end = evaluate_timeline(OPENING_DURATION_SECS, false);
        assert!(end.done);
        assert_eq!(end.global_alpha, 0.0);

        let red_end = evaluate_timeline(REDUCED_DURATION_SECS, true);
        assert!(red_end.done);
    }

    #[test]
    fn calligraphic_cache_and_light_field_build_cleanly() {
        let ctx = egui::Context::default();
        let cache = build_calligraphy_cache(&ctx, Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 720.0)));
        assert_eq!(cache.glyphs.len(), 8, "AuraIsle 应生成 8 个完整手写体字形");
        assert!(cache.word_bounds_rel.width() > 100.0 && cache.word_bounds_rel.height() > 20.0);
        assert!(cache.glint_rel.x.is_finite() && cache.glint_rel.y.is_finite());

        let mid = evaluate_timeline(0.65, false);
        let field_mid = render_light_field(&mid, true, false);
        assert_eq!(field_mid.len(), LIGHT_TEX_W * LIGHT_TEX_H * 4);
        assert!(field_mid.chunks_exact(4).any(|px| px[3] > 20), "中段光学折射场应产生可见柔光");

        let end = evaluate_timeline(OPENING_DURATION_SECS, false);
        let field_end = render_light_field(&end, true, false);
        assert!(field_end.iter().all(|&b| b == 0), "结束后折射场应完全透明归零");
    }

    #[test]
    fn every_open_mode_rearms_after_close_while_first_open_runs_once() {
        let armed = AtomicBool::new(true);
        let played = AtomicBool::new(false);
        assert!(!should_trigger_on_open(false, true, &armed, &played));
        assert!(should_trigger_on_open(true, true, &armed, &played));
        assert!(!should_trigger_on_open(true, true, &armed, &played));
        armed.store(true, Ordering::Release);
        assert!(should_trigger_on_open(true, true, &armed, &played));

        let armed_once = AtomicBool::new(true);
        let played_once = AtomicBool::new(false);
        assert!(should_trigger_on_open(true, false, &armed_once, &played_once));
        armed_once.store(true, Ordering::Release);
        assert!(!should_trigger_on_open(true, false, &armed_once, &played_once));
    }
}
