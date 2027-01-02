//! DotIsle 复刻：16 种歌词逐字动效、8 种换行动效、4 种可叠加歌词粒子与圆形专辑进度环。
//!
//! 公式与动画节奏直接参考 `Heiamer/DotIsle` (`Cpp/island-core/src/renderer.cpp` 与
//! `src/lyric_particles.h`)，全部基于纯 `egui::Painter` 矢量与网格顶点变换实现，零新增依赖。

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 逐字歌词动效（0 = 关闭，1..=16 对应 DotIsle 16 种逐字动效）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum WordMotion {
    #[default]
    None = 0,
    Bounce = 1,
    Wave = 2,
    Pop = 3,
    Flip = 4,
    Swing = 5,
    Glow = 6,
    Stretch = 7,
    Kick = 8,
    Tilt = 9,
    Squeeze = 10,
    Drop = 11,
    Shake = 12,
    Typewriter = 13,
    JumpIn = 14,
    WipeIn = 15,
    FadeIn = 16,
}

impl WordMotion {
    pub const ALL: [Self; 17] = [
        Self::None,
        Self::Bounce,
        Self::Wave,
        Self::Pop,
        Self::Flip,
        Self::Swing,
        Self::Glow,
        Self::Stretch,
        Self::Kick,
        Self::Tilt,
        Self::Squeeze,
        Self::Drop,
        Self::Shake,
        Self::Typewriter,
        Self::JumpIn,
        Self::WipeIn,
        Self::FadeIn,
    ];

    pub fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or(Self::None)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::None => "关闭",
            Self::Bounce => "弹跳",
            Self::Wave => "波浪",
            Self::Pop => "流行放大",
            Self::Flip => "翻转",
            Self::Swing => "摇摆",
            Self::Glow => "辉光脉冲",
            Self::Stretch => "拉伸",
            Self::Kick => "踢踏",
            Self::Tilt => "倾斜",
            Self::Squeeze => "挤压",
            Self::Drop => "坠落",
            Self::Shake => "抖动",
            Self::Typewriter => "打字机",
            Self::JumpIn => "跃入",
            Self::WipeIn => "擦入",
            Self::FadeIn => "淡入",
        }
    }

    pub fn is_reveal(self) -> bool {
        matches!(
            self,
            Self::Typewriter | Self::JumpIn | Self::WipeIn | Self::FadeIn
        )
    }
}

/// 歌词换行动效（对应 DotIsle 8 种换行动效）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum LyricTransition {
    #[default]
    Slide = 0,
    Scatter = 1,
    Ink = 2,
    Flip = 3,
    Curtain = 4,
    Wave = 5,
    Zoom = 6,
    Comet = 7,
}

impl LyricTransition {
    pub const ALL: [Self; 8] = [
        Self::Slide,
        Self::Scatter,
        Self::Ink,
        Self::Flip,
        Self::Curtain,
        Self::Wave,
        Self::Zoom,
        Self::Comet,
    ];

    pub fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or(Self::Slide)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Slide => "滑动",
            Self::Scatter => "星散",
            Self::Ink => "墨晕",
            Self::Flip => "翻转",
            Self::Curtain => "幕帘",
            Self::Wave => "波纹",
            Self::Zoom => "缩放",
            Self::Comet => "彗星",
        }
    }
}

/// 单个字形的实时几何变换参数（围绕字形自身中心旋转与缩放）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphXform {
    pub dx: f32,
    pub dy: f32,
    pub sx: f32,
    pub sy: f32,
    pub angle: f32,
    pub alpha: f32,
    pub glow: f32,
    /// 右边界擦入比例（0..=1，仅 WipeIn 使用）。
    pub wipe_x: f32,
}

impl Default for GlyphXform {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            sx: 1.0,
            sy: 1.0,
            angle: 0.0,
            alpha: 1.0,
            glow: 0.0,
            wipe_x: 1.0,
        }
    }
}

/// 计算逐字动效变换（直接复刻 DotIsle `movingLyric` 公式）。
/// `state`: -1 = 尚未唱到，0 = 正在演唱，1 = 已唱完。
pub fn word_motion_xform(
    motion: WordMotion,
    state: i8,
    word_progress: f32,
    font_size: f32,
    neighbor_dist: i8,
) -> GlyphXform {
    let mut xf = GlyphXform::default();
    if motion == WordMotion::None {
        return xf;
    }
    let t = word_progress.clamp(0.0, 1.0);
    let travel = (font_size * 0.25).min(5.0);

    // 显隐型动效：未唱到时隐藏
    if motion.is_reveal() && state < 0 {
        xf.alpha = 0.0;
        xf.wipe_x = 0.0;
        return xf;
    }
    if state != 0 {
        if motion == WordMotion::Wave && neighbor_dist.abs() == 1 {
            let pulse = (t * PI).sin();
            let weight = if neighbor_dist < 0 { 1.0 - t } else { t };
            xf.dy = -travel * pulse * weight * 0.78;
        }
        return xf;
    }

    let pulse = (t * PI).sin();
    match motion {
        WordMotion::None => {}
        WordMotion::Bounce => {
            let b = if t < 0.72 {
                (t * 4.363_323).sin()
            } else {
                0.25 * ((t - 0.72) * 11.219_974).sin()
            };
            xf.dy = -travel * b;
        }
        WordMotion::Wave => {
            xf.dy = -travel * pulse;
        }
        WordMotion::Pop => {
            xf.sx = 1.0 + 0.17 * pulse;
            xf.sy = 1.0 + 0.25 * pulse;
        }
        WordMotion::Flip => {
            xf.sy = (PI * t).cos().abs().max(0.12);
        }
        WordMotion::Swing => {
            xf.angle = (14.0_f32.to_radians()) * pulse * (t * TAU).sin();
        }
        WordMotion::Glow => {
            xf.glow = pulse;
        }
        WordMotion::Stretch => {
            xf.sx = 1.0 - 0.22 * pulse;
            xf.sy = 1.0 + 0.34 * pulse;
        }
        WordMotion::Kick => {
            xf.dx = pulse * 2.0;
            xf.dy = -travel * 1.5 * (t * TAU).sin() * pulse;
        }
        WordMotion::Tilt => {
            xf.angle = (-18.0_f32.to_radians()) * pulse;
            xf.dx = 4.0 * pulse;
            xf.dy = -3.0 * pulse;
        }
        WordMotion::Squeeze => {
            xf.sx = 1.0 + 0.28 * pulse;
            xf.sy = 1.0 - 0.32 * pulse;
        }
        WordMotion::Drop => {
            xf.dy = -travel * 2.4 * pulse * (4.25 * t).cos();
        }
        WordMotion::Shake => {
            xf.dx = 5.0 * pulse * (25.132_741 * t).sin();
        }
        WordMotion::Typewriter => {
            xf.alpha = if t > 0.01 { 1.0 } else { 0.0 };
        }
        WordMotion::JumpIn => {
            xf.dy = 9.0 * (1.0 - t) * (1.0 - t) - 4.0 * pulse;
            xf.alpha = (t * 3.0).min(1.0);
        }
        WordMotion::WipeIn => {
            xf.wipe_x = (t * 1.35).min(1.0);
        }
        WordMotion::FadeIn => {
            xf.alpha = (t * 3.0).min(1.0);
        }
    }
    xf
}

/// 把 `GlyphXform` 应用到一个字形顶点上（绕 `center` 先缩放再旋转再平移）。
#[inline]
pub fn apply_glyph_xform(p: Pos2, center: Pos2, xf: GlyphXform, s: f32) -> Pos2 {
    let lx = (p.x - center.x) * xf.sx;
    let ly = (p.y - center.y) * xf.sy;
    let (rx, ry) = if xf.angle.abs() > 1e-4 {
        let (sa, ca) = xf.angle.sin_cos();
        (lx * ca - ly * sa, lx * sa + ly * ca)
    } else {
        (lx, ly)
    };
    Pos2::new(center.x + rx + xf.dx * s, center.y + ry + xf.dy * s)
}

/// DotIsle 4 种可叠加歌词粒子开关掩码。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ParticleMask {
    pub emoji: bool,
    pub snow: bool,
    pub petals: bool,
    pub stars: bool,
}

impl ParticleMask {
    pub fn bits(self) -> u8 {
        (if self.emoji { 1 } else { 0 })
            | (if self.snow { 2 } else { 0 })
            | (if self.petals { 4 } else { 0 })
            | (if self.stars { 8 } else { 0 })
    }

    pub fn any(self) -> bool {
        self.bits() != 0
    }
}

#[derive(Clone, Copy, Debug)]
struct ParticleJump {
    born: f64,
    anchor_x: f32,
    anchor_y: f32,
    seed: u32,
    layers: u8,
    chorus: bool,
}

impl Default for ParticleJump {
    fn default() -> Self {
        Self {
            born: -10.0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            seed: 0,
            layers: 0,
            chorus: false,
        }
    }
}

const EMOJI_GLYPHS: [&str; 12] = [
    "♪", "♫", "✨", "💫", "🌟", "🎵", "🎶", "💖", "🔥", "🎉", "⭐", "🌸",
];

/// DotIsle 歌词粒子系统（固定 16 槽环形数组，零堆分配、零独立定时器）。
pub struct LyricParticles {
    jumps: [ParticleJump; 16],
    seq: u32,
    last_layers: u8,
    last_cell: Option<u32>,
    last_line: String,
    last_track: String,
    last_pos: f32,
    active: bool,
}

impl Default for LyricParticles {
    fn default() -> Self {
        Self {
            jumps: [ParticleJump::default(); 16],
            seq: 0,
            last_layers: 0,
            last_cell: None,
            last_line: String::new(),
            last_track: String::new(),
            last_pos: 0.0,
            active: false,
        }
    }
}

#[inline]
fn noise_u(mut n: u32) -> f32 {
    n = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    n = ((n >> ((n >> 28).wrapping_add(4))) ^ n).wrapping_mul(277_803_737);
    (((n >> 22) ^ n) & 0xFFFF) as f32 / 65536.0
}

impl LyricParticles {
    fn launch(&mut self, now: f64, x: f32, y: f32, seed: u32, chorus: bool, layers: u8) {
        let idx = (self.seq as usize) % self.jumps.len();
        self.seq = self.seq.wrapping_add(1);
        self.jumps[idx] = ParticleJump {
            born: now,
            anchor_x: x,
            anchor_y: y,
            seed,
            layers,
            chorus,
        };
    }

    pub fn is_animating(&self, now: f64, mask: ParticleMask) -> bool {
        if !self.active {
            return false;
        }
        let bits = mask.bits();
        self.jumps.iter().any(|j| {
            (j.layers & bits) != 0 && (now - j.born) < if j.chorus { 0.88 } else { 0.56 }
        })
    }

    /// 在给定裁剪矩形 `clip_rect` 内渲染 4 层可叠加粒子（飘雪 / 樱花 / 星芒 / 音符 Emoji）。
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        now: f64,
        clip_rect: Rect,
        mask: ParticleMask,
        playing: bool,
        track_key: &str,
        line_text: &str,
        pos_secs: f32,
        anchor: Option<(u32, f32, f32)>,
        has_word_timing: bool,
        scale: f32,
        opacity: f32,
    ) {
        if !playing || !mask.any() || clip_rect.width() < 26.0 || clip_rect.height() < 20.0 {
            self.active = false;
            return;
        }
        let layers = mask.bits();
        let line_changed = !self.active
            || line_text != self.last_line
            || track_key != self.last_track
            || pos_secs + 0.25 < self.last_pos;
        if line_changed {
            self.jumps = [ParticleJump::default(); 16];
            self.last_line = line_text.to_owned();
            self.last_track = track_key.to_owned();
            self.last_cell = None;
            if mask.emoji && !has_word_timing {
                let mut seed = self.seq.wrapping_add(17);
                for ch in line_text.chars() {
                    seed = seed.wrapping_mul(31).wrapping_add(ch as u32);
                }
                let n = ((clip_rect.width() / 37.0) as i32).clamp(2, 6) as usize;
                for i in 0..n {
                    let x = clip_rect.left() + clip_rect.width() * (i as f32 + 0.5) / n as f32;
                    let y = clip_rect.center().y;
                    self.launch(
                        now + 0.042 * i as f64,
                        x,
                        y,
                        seed.wrapping_add(i as u32 * 23),
                        true,
                        1,
                    );
                }
            }
        }
        for j in &mut self.jumps {
            j.layers &= layers;
        }
        if let Some((glyph_idx, ax, ay)) = anchor {
            if self.last_cell != Some(glyph_idx) || (layers & !self.last_layers) != 0 {
                if ax >= clip_rect.left() - 6.0 && ax <= clip_rect.right() + 6.0 {
                    self.launch(
                        now,
                        ax,
                        ay,
                        self.seq.wrapping_mul(71).wrapping_add(glyph_idx),
                        false,
                        layers,
                    );
                }
                self.last_cell = Some(glyph_idx);
            }
        } else if !has_word_timing && line_changed && (layers & 14) != 0 {
            // 普通 LRC 无逐字时间戳时，在换行时也迸发一波柔和粒子，保证视觉始终灵动
            let n = ((clip_rect.width() / 70.0) as i32).clamp(1, 3) as usize;
            let mut seed = self.seq.wrapping_add(41);
            for ch in line_text.chars() {
                seed = seed.wrapping_mul(31).wrapping_add(ch as u32);
            }
            for i in 0..n {
                let x = clip_rect.left() + clip_rect.width() * (i as f32 + 0.5) / n as f32;
                self.launch(
                    now + 0.06 * i as f64,
                    x,
                    clip_rect.center().y + 1.0 * scale,
                    seed.wrapping_add(i as u32 * 37),
                    false,
                    layers & 14,
                );
            }
        }
        self.last_pos = pos_secs;
        self.last_layers = layers;
        self.active = true;

        let p = painter.with_clip_rect(clip_rect);
        let h = clip_rect.height();
        let op = opacity.clamp(0.0, 1.0);

        for j in &self.jumps {
            let t = ((now - j.born) / 0.56) as f32;
            if t <= 0.0 || t >= 1.0 || (j.layers & 14) == 0 {
                continue;
            }
            let fade = (t * 13.0).min((1.0 - t) * 3.4).clamp(0.0, 1.0) * op;
            if fade <= 0.01 {
                continue;
            }
            for kind in [2u8, 4u8, 8u8] {
                if (j.layers & kind) == 0 {
                    continue;
                }
                let n = if (j.layers & 14) == kind { 5usize } else { 3usize };
                for i in 0..n {
                    let k = noise_u(j.seed.wrapping_add(i as u32 * 13).wrapping_add(kind as u32 * 31));
                    let dir = if n > 1 { i as f32 * 2.0 / (n - 1) as f32 - 1.0 } else { 0.0 };
                    let x = j.anchor_x
                        + dir * t * (if kind == 8 { 33.0 } else { 23.0 }) * scale
                        + 2.0 * t * (t * 6.0 + k * TAU).sin() * scale;
                    let y = j.anchor_y
                        - (t * PI).sin() * (h * 0.38).min((9.0 + 10.0 * k) * scale)
                        + (if kind == 8 { -3.0 } else { 9.0 }) * t * t * scale;
                    match kind {
                        2 => {
                            // Snow: 6 芒冰晶雪花
                            let col = Color32::from_rgba_unmultiplied(
                                0xDF,
                                0xFA,
                                0xFF,
                                (0.97 * fade * 255.0) as u8,
                            );
                            let r = (1.7 + 1.45 * k) * scale;
                            let stroke = Stroke::new(1.05 * scale, col);
                            for arm in 0..3 {
                                let ang = TAU * k + t * 2.0 + arm as f32 * 1.0472;
                                let (sa, ca) = ang.sin_cos();
                                p.line_segment(
                                    [Pos2::new(x - r * ca, y - r * sa), Pos2::new(x + r * ca, y + r * sa)],
                                    stroke,
                                );
                            }
                        }
                        4 => {
                            // Petals: 双椭圆旋转樱花花瓣
                            let col = if i % 2 == 1 {
                                Color32::from_rgba_unmultiplied(0xFF, 0x85, 0xAF, (fade * 255.0) as u8)
                            } else {
                                Color32::from_rgba_unmultiplied(0xFF, 0xC9, 0xDB, (fade * 255.0) as u8)
                            };
                            let ang = (180.0 * k + 225.0 * t).to_radians();
                            let (sa, ca) = ang.sin_cos();
                            let rx = (2.8 + k) * scale;
                            let ry = (1.3 + 0.44 * (9.0 * t).sin()) * scale;
                            draw_rotated_ellipse(&p, Pos2::new(x, y), rx, ry, sa, ca, col);
                            draw_rotated_ellipse(
                                &p,
                                Pos2::new(x + (1.3 * ca - 0.7 * sa) * scale, y + (1.3 * sa + 0.7 * ca) * scale),
                                1.7 * scale,
                                1.0 * scale,
                                sa,
                                ca,
                                col,
                            );
                        }
                        _ => {
                            // Stars: 十字星芒 + 亮核圆点
                            let col = if i % 3 != 0 {
                                Color32::from_rgba_unmultiplied(0xFF, 0xDB, 0x75, (fade * 255.0) as u8)
                            } else {
                                Color32::from_rgba_unmultiplied(0xFF, 0xF1, 0xB6, (fade * 255.0) as u8)
                            };
                            let r = (2.0 + 2.6 * k) * scale;
                            p.line_segment(
                                [Pos2::new(x - r * 0.72, y), Pos2::new(x + r * 0.72, y)],
                                Stroke::new(1.12 * scale, col),
                            );
                            p.line_segment(
                                [Pos2::new(x, y - r), Pos2::new(x, y + r)],
                                Stroke::new(1.2 * scale, col),
                            );
                            p.circle_filled(Pos2::new(x, y), 1.0 * scale, col);
                        }
                    }
                }
            }
        }

        if mask.emoji {
            for j in &self.jumps {
                let dur = if j.chorus { 0.88 } else { 0.56 };
                let t = ((now - j.born) / dur) as f32;
                if (j.layers & 1) == 0 || t < 0.0 || t >= 1.0 {
                    continue;
                }
                let dir = noise_u(j.seed.wrapping_add(1)) * 2.0 - 1.0;
                let arc = if t < 0.72 {
                    (t * 4.363_323).sin()
                } else {
                    0.37 * ((t - 0.72) * 11.219_974).sin()
                };
                let x = (j.anchor_x + dir * (5.0 + 17.0 * t) * scale)
                    .clamp(clip_rect.left() + 8.0 * scale, clip_rect.right() - 8.0 * scale);
                let reach = (h * 0.5 - 5.0 * scale).min(((if j.chorus { 18.0 } else { 13.0 }) + 4.0 * noise_u(j.seed.wrapping_add(3))) * scale);
                let y = j.anchor_y - arc * reach;
                let sz = (t * 11.0).min((1.0 - t) * 5.0).clamp(0.0, 1.0) * (if j.chorus { 11.5 } else { 9.8 }) * scale;
                if sz < 3.0 {
                    continue;
                }
                let idx = (noise_u(j.seed.wrapping_add(9)) * EMOJI_GLYPHS.len() as f32) as usize % EMOJI_GLYPHS.len();
                let a = ((1.0 - t) * 2.5).clamp(0.0, 1.0) * op;
                p.text(
                    Pos2::new(x, y),
                    egui::Align2::CENTER_CENTER,
                    EMOJI_GLYPHS[idx],
                    egui::FontId::proportional(sz),
                    Color32::from_rgba_unmultiplied(255, 221, 114, (a * 255.0) as u8),
                );
            }
        }
    }
}

fn draw_rotated_ellipse(
    painter: &egui::Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    sa: f32,
    ca: f32,
    col: Color32,
) {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let a = i as f32 * TAU / 10.0;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        pts.push(Pos2::new(center.x + lx * ca - ly * sa, center.y + lx * sa + ly * ca));
    }
    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

#[inline]
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.38_f32;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// 在专辑封面外圈绘制 DotIsle 同款顺时针进度环（从 12 点钟方向 `-PI/2` 开始，带圆头端帽与柔和外辉光）。
pub fn draw_circular_progress_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    thickness: f32,
    progress: f32,
    track_color: Color32,
    accent_color: Color32,
) {
    painter.circle_stroke(center, radius, Stroke::new(thickness, track_color));
    let p = progress.clamp(0.0, 1.0);
    if p <= 0.002 {
        return;
    }
    let segs = ((p * 72.0).ceil() as usize).clamp(12, 72);
    let mut pts = Vec::with_capacity(segs + 1);
    let span = TAU * p;
    for i in 0..=segs {
        let ang = -FRAC_PI_2 + span * (i as f32 / segs as f32);
        pts.push(Pos2::new(center.x + radius * ang.cos(), center.y + radius * ang.sin()));
    }
    let glow_a = (accent_color.a() as f32 * 0.14).round().clamp(0.0, 255.0) as u8;
    if glow_a > 2 {
        let glow_col = Color32::from_rgba_unmultiplied(
            accent_color.r(),
            accent_color.g(),
            accent_color.b(),
            glow_a,
        );
        painter.add(egui::Shape::line(pts.clone(), Stroke::new(thickness * 2.0, glow_col)));
    }
    // 仅绘制一条均匀连续弧线，避免在半透明 Stroke 端头叠加 circle_filled 形成双倍不透明度圆斑
    painter.add(egui::Shape::line(pts, Stroke::new(thickness, accent_color)));
}

/// 复刻 DotIsle `transitionLines` 的 8 种换行动效。
/// `draw(painter, is_old, dy_local, alpha, scale_y, zoom)`
#[allow(clippy::too_many_arguments)]
pub fn draw_transition_lines<F>(
    painter: &egui::Painter,
    mode: LyricTransition,
    u: f32,
    clip_rect: Rect,
    opacity: f32,
    accent: Color32,
    has_prev: bool,
    mut draw: F,
) where
    F: FnMut(&egui::Painter, bool, f32, f32, f32, f32),
{
    let u = u.clamp(0.0, 1.0);
    if !has_prev || u >= 0.999 || clip_rect.width() <= 1.0 {
        draw(painter, false, 0.0, opacity, 1.0, 1.0);
        return;
    }
    let t = ease_in_out_cubic(u);
    let left = clip_rect.left();
    let width = clip_rect.width();
    let mid = clip_rect.center().y;
    let top = clip_rect.top();
    let bot = clip_rect.bottom();
    let half_h = (clip_rect.height() * 0.5).max(12.0);

    match mode {
        LyricTransition::Flip => {
            let phase = ease_in_out_cubic(u);
            let angle = (PI * phase).cos();
            let sy = angle.abs().max(0.03);
            draw(painter, angle > 0.0, 0.0, opacity * (0.45 + 0.55 * angle.abs()), sy, 1.0);
        }
        LyricTransition::Ink => {
            let bands = 6usize;
            let bh = (bot - top) / bands as f32;
            let cx = left + width * 0.5;
            for i in 0..bands {
                let y0 = top + i as f32 * bh;
                let y1 = y0 + bh;
                let span = (width * 0.5 + 2.0) * t
                    + 6.0 * (3.1 * u + i as f32 * 1.7).sin() * 4.0 * t * (1.0 - t);
                let radius = span.clamp(0.0, width * 0.5 + 2.0);
                let r_mid = Rect::from_min_max(Pos2::new(cx - radius, y0), Pos2::new(cx + radius, y1))
                    .intersect(clip_rect);
                if r_mid.width() > 0.5 {
                    draw(&painter.with_clip_rect(r_mid), false, 0.0, opacity, 1.0, 1.0);
                }
                let r_l = Rect::from_min_max(Pos2::new(left, y0), Pos2::new(cx - radius, y1))
                    .intersect(clip_rect);
                if r_l.width() > 0.5 {
                    draw(&painter.with_clip_rect(r_l), true, 0.0, opacity * (1.0 - 0.5 * t), 1.0, 1.0);
                }
                let r_r = Rect::from_min_max(Pos2::new(cx + radius, y0), Pos2::new(left + width, y1))
                    .intersect(clip_rect);
                if r_r.width() > 0.5 {
                    draw(&painter.with_clip_rect(r_r), true, 0.0, opacity * (1.0 - 0.5 * t), 1.0, 1.0);
                }
            }
        }
        LyricTransition::Curtain => {
            let gap = half_h * t;
            let r_top = Rect::from_min_max(Pos2::new(left, top), Pos2::new(left + width, mid - gap))
                .intersect(clip_rect);
            let r_mid = Rect::from_min_max(Pos2::new(left, mid - gap), Pos2::new(left + width, mid + gap))
                .intersect(clip_rect);
            let r_bot = Rect::from_min_max(Pos2::new(left, mid + gap), Pos2::new(left + width, bot))
                .intersect(clip_rect);
            if r_top.height() > 0.5 {
                draw(&painter.with_clip_rect(r_top), true, -gap, opacity * (1.0 - t), 1.0, 1.0);
            }
            if r_mid.height() > 0.5 {
                draw(&painter.with_clip_rect(r_mid), false, 0.0, opacity, 1.0, 1.0);
            }
            if r_bot.height() > 0.5 {
                draw(&painter.with_clip_rect(r_bot), true, gap, opacity * (1.0 - t), 1.0, 1.0);
            }
        }
        LyricTransition::Wave => {
            let cols = 10usize;
            let step = width / cols as f32;
            for i in 0..cols {
                let v = (u * 1.72 - 0.08 * i as f32).clamp(0.0, 1.0);
                let lift = (v * PI).sin();
                let x0 = left + i as f32 * step;
                let col_r = Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + step + 0.5, bot))
                    .intersect(clip_rect);
                if col_r.width() > 0.5 {
                    let old = v < 0.5;
                    draw(
                        &painter.with_clip_rect(col_r),
                        old,
                        if old { -6.0 } else { 6.0 } * lift,
                        opacity * (1.0 - 0.7 * lift),
                        1.0,
                        1.0,
                    );
                }
            }
        }
        LyricTransition::Zoom => {
            let old = u < 0.42;
            let f = if old {
                ease_out_cubic(1.0 - u / 0.42)
            } else {
                ease_out_cubic((u - 0.42) / 0.58)
            };
            let z = if old {
                1.0 + 0.14 * (1.0 - f)
            } else {
                0.82 + 0.18 * f
            };
            draw(painter, old, 0.0, opacity * f, 1.0, z);
        }
        LyricTransition::Comet => {
            let edge = left + width * t;
            let r_in = Rect::from_min_max(Pos2::new(left, top), Pos2::new(edge, bot)).intersect(clip_rect);
            let r_out = Rect::from_min_max(Pos2::new(edge, top), Pos2::new(left + width, bot)).intersect(clip_rect);
            if r_in.width() > 0.5 {
                draw(&painter.with_clip_rect(r_in), false, 0.0, opacity, 1.0, 1.0);
            }
            if r_out.width() > 0.5 {
                draw(&painter.with_clip_rect(r_out), true, 0.0, opacity * (1.0 - t), 1.0, 1.0);
            }
            let p_clip = painter.with_clip_rect(clip_rect);
            for i in 0..5 {
                let w = 1.0 - 0.18 * i as f32;
                let a = (opacity * w * 3.2 * t * (1.0 - t)).clamp(0.0, 1.0);
                let col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (a * 255.0) as u8);
                let r = 1.65 * w;
                let px = edge - 3.0 * i as f32;
                let py = mid + 6.5 - 2.0 * (t * TAU - i as f32 * 0.3).sin();
                p_clip.circle_filled(Pos2::new(px, py), r, col);
            }
        }
        LyricTransition::Scatter => {
            let outgoing = (1.0 - u / 0.38).max(0.0);
            let incoming = ((u - 0.38) / 0.62).clamp(0.0, 1.0);
            if outgoing > 0.01 {
                draw(painter, true, -7.0 * (1.0 - outgoing), opacity * outgoing, 1.0, 1.0);
            }
            if incoming > 0.01 {
                draw(painter, false, 6.0 * (1.0 - incoming), opacity * incoming, 1.0, 1.0);
            }
            let a = (opacity * 3.2 * t * (1.0 - t)).clamp(0.0, 1.0);
            if a > 0.01 {
                let p_clip = painter.with_clip_rect(clip_rect);
                let col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (a * 255.0) as u8);
                for i in 0..24 {
                    let fx = ((i * 17) % 24) as f32 + 0.5;
                    let x = left + width * (fx / 24.0) + ((i % 5) as f32 - 2.0) * 5.0 * t;
                    let sign = if i % 2 == 1 { 1.0 } else { -1.0 };
                    let y = mid + sign * ((i % 4) as f32 + (7.0 + (i % 9) as f32) * t);
                    let r = (0.72 + 0.32 * (i % 3) as f32) * (1.0 - 0.35 * t);
                    p_clip.circle_filled(Pos2::new(x, y), r, col);
                }
            }
        }
        LyricTransition::Slide => {
            let out_e = ease_out_cubic((u / 0.55).min(1.0));
            let in_e = ease_out_cubic(((u - 0.12) / 0.88).clamp(0.0, 1.0));
            if out_e < 0.995 {
                draw(painter, true, -10.0 * out_e, opacity * (1.0 - out_e), 1.0, 1.0);
            }
            if in_e > 0.005 {
                draw(painter, false, 10.0 * (1.0 - in_e), opacity * in_e, 1.0, 1.0);
            }
        }
    }
    let _ = Vec2::ZERO;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_word_motions_produce_finite_transforms() {
        assert_eq!(WordMotion::ALL.len(), 17);
        for (i, m) in WordMotion::ALL.iter().enumerate() {
            assert_eq!(WordMotion::from_u8(i as u8), *m);
            for step in 0..=10 {
                let prog = step as f32 / 10.0;
                for st in [-1i8, 0, 1] {
                    let xf = word_motion_xform(*m, st, prog, 12.0, -1);
                    assert!(xf.dx.is_finite() && xf.dy.is_finite());
                    assert!(xf.sx.is_finite() && xf.sy.is_finite());
                    assert!(xf.angle.is_finite() && xf.alpha.is_finite());
                    assert!(xf.glow.is_finite() && xf.wipe_x.is_finite());
                    let p = apply_glyph_xform(Pos2::new(10.0, 12.0), Pos2::new(8.0, 10.0), xf, 1.0);
                    assert!(p.x.is_finite() && p.y.is_finite());
                }
            }
        }
    }

    #[test]
    fn all_8_lyric_transitions_roundtrip() {
        assert_eq!(LyricTransition::ALL.len(), 8);
        for (i, t) in LyricTransition::ALL.iter().enumerate() {
            assert_eq!(LyricTransition::from_u8(i as u8), *t);
            assert!(!t.label_zh().is_empty());
        }
    }

    #[test]
    fn particles_launch_and_expire_cleanly() {
        let mut lp = LyricParticles::default();
        let mask = ParticleMask {
            emoji: true,
            snow: true,
            petals: true,
            stars: true,
        };
        assert_eq!(mask.bits(), 15);
        lp.launch(1.0, 50.0, 15.0, 7, false, mask.bits());
        lp.active = true;
        assert!(lp.is_animating(1.2, mask));
        assert!(!lp.is_animating(2.5, mask));
    }
}
