//! BrimDeck `NoticeGlow`：OKLab 感知色差与 WCAG 对比度约束的径向光晕渲染。

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Vec2};

pub const BRIGHT_ALPHA: u8 = 48;
pub const FAINT_ALPHA: u8 = 36;
pub const LIGHT_DIFFERENCE: f64 = 0.05;
pub const LIGHT_BLUE_LIMIT: f64 = 0.012;
const LIMIT_FROM: f64 = 0.55;
const LIMIT_FULL: f64 = 0.85;
const TEXT_CONTRAST_MIN: f64 = 4.5;

/// BrimDeck 光晕衰减曲线：`[(0, 1.0), (0.55, 0.68), (0.85, 0.26), (1.0, 0.0)]`
pub const GLOW_STOPS: [(f32, f32); 4] = [(0.0, 1.0), (0.55, 0.68), (0.85, 0.26), (1.0, 0.0)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

#[inline]
fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn rgb_to_oklab(rgb: [u8; 3]) -> Oklab {
    let r = srgb_to_linear(rgb[0] as f64 / 255.0);
    let g = srgb_to_linear(rgb[1] as f64 / 255.0);
    let b = srgb_to_linear(rgb[2] as f64 / 255.0);

    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();

    Oklab {
        l: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        a: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    }
}

pub fn oklab_distance(a: Oklab, b: Oklab) -> f64 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt()
}

pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    let r = srgb_to_linear(rgb[0] as f64 / 255.0);
    let g = srgb_to_linear(rgb[1] as f64 / 255.0);
    let b = srgb_to_linear(rgb[2] as f64 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn wcag_contrast(fg: [u8; 3], bg: [u8; 3]) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[inline]
pub fn blend_over(fg: [u8; 3], alpha: u8, bg: [u8; 3]) -> [u8; 3] {
    let a = alpha as f64 / 255.0;
    let inv = 1.0 - a;
    [
        (fg[0] as f64 * a + bg[0] as f64 * inv).round().clamp(0.0, 255.0) as u8,
        (fg[1] as f64 * a + bg[1] as f64 * inv).round().clamp(0.0, 255.0) as u8,
        (fg[2] as f64 * a + bg[2] as f64 * inv).round().clamp(0.0, 255.0) as u8,
    ]
}

fn light_share(surface: [u8; 3]) -> f64 {
    let lab = rgb_to_oklab(surface);
    let t = ((lab.l - LIMIT_FROM) / (LIMIT_FULL - LIMIT_FROM)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 根据表面底色与次级文字颜色计算保证 4.5:1 对比度与浅色防过曝的中心透明度。
pub fn center_alpha(accent: [u8; 3], surface: [u8; 3], dark_theme: bool) -> u8 {
    let secondary_ink = if dark_theme { [178, 178, 186] } else { [82, 82, 91] };
    let mut center = FAINT_ALPHA;
    for alpha in (FAINT_ALPHA + 1..=BRIGHT_ALPHA).rev() {
        let ground = blend_over(accent, alpha, surface);
        if wcag_contrast(secondary_ink, ground) >= TEXT_CONTRAST_MIN - 0.001 {
            center = alpha;
            break;
        }
    }

    let ground_lab = rgb_to_oklab(surface);
    let share = light_share(surface);
    while center > 0 && share > 0.0 {
        let glow_rgb = blend_over(accent, center, surface);
        let glow_lab = rgb_to_oklab(glow_rgb);
        let diff = oklab_distance(glow_lab, ground_lab);
        let bluer = ground_lab.b - glow_lab.b;
        if diff * share <= LIGHT_DIFFERENCE && bluer * share <= LIGHT_BLUE_LIMIT {
            break;
        }
        center -= 1;
    }
    center
}

/// 在通知焦点卡片区域内绘制 BrimDeck 风格的平滑 OKLab 径向光晕（圆角网格，无同心圈断层与直角溢出）。
pub fn paint_notice_glow(
    painter: &Painter,
    rect: Rect,
    accent: [u8; 3],
    surface: [u8; 3],
    dark_theme: bool,
) {
    paint_notice_glow_rounded(painter, rect, 14.0, accent, surface, dark_theme);
}

pub fn paint_notice_glow_rounded(
    painter: &Painter,
    rect: Rect,
    rounding: f32,
    accent: [u8; 3],
    surface: [u8; 3],
    dark_theme: bool,
) {
    let center_a = center_alpha(accent, surface, dark_theme);
    if center_a == 0 || !rect.is_positive() {
        return;
    }

    let r = rounding
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    const CORNER_STEPS: usize = 12;
    let mut perim = Vec::with_capacity(CORNER_STEPS * 4);
    let push_arc = |pts: &mut Vec<Pos2>, center: Pos2, start_deg: f32| {
        for s in 0..CORNER_STEPS {
            let ang = (start_deg + 90.0 * (s as f32 / CORNER_STEPS as f32)).to_radians();
            pts.push(center + Vec2::new(ang.cos() * r, ang.sin() * r));
        }
    };
    push_arc(&mut perim, Pos2::new(rect.right() - r, rect.top() + r), -90.0);
    push_arc(&mut perim, Pos2::new(rect.right() - r, rect.bottom() - r), 0.0);
    push_arc(&mut perim, Pos2::new(rect.left() + r, rect.bottom() - r), 90.0);
    push_arc(&mut perim, Pos2::new(rect.left() + r, rect.top() + r), 180.0);

    let n = perim.len();
    if n < 8 {
        return;
    }

    let origin = Pos2::new(
        rect.left() + rect.width() * 0.34,
        rect.top() + rect.height() * 0.32,
    );
    let max_r = (rect.width().max(rect.height()) * 0.88).max(1.0);

    const RADIAL_FRACS: &[f32] = &[0.0, 0.14, 0.28, 0.44, 0.62, 0.80, 0.94, 1.0];
    let rings = RADIAL_FRACS.len();
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(rings * n);
    mesh.indices.reserve((rings - 1) * n * 6);

    for &frac in RADIAL_FRACS {
        for &p in &perim {
            let pos = Pos2::new(
                origin.x + (p.x - origin.x) * frac,
                origin.y + (p.y - origin.y) * frac,
            );
            let dist = (pos - origin).length() / max_r;
            let share = sample_stop_share(dist);
            let a = (share * center_a as f32).round().clamp(0.0, 255.0) as u8;
            let col = Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], a);
            mesh.colored_vertex(pos, col);
        }
    }

    for r_i in 0..(rings - 1) {
        let row0 = (r_i * n) as u32;
        let row1 = ((r_i + 1) * n) as u32;
        for i in 0..n {
            let j = (i + 1) % n;
            let i = i as u32;
            let j = j as u32;
            mesh.add_triangle(row0 + i, row1 + i, row1 + j);
            mesh.add_triangle(row0 + i, row1 + j, row0 + j);
        }
    }

    painter.with_clip_rect(rect).add(eframe::egui::Shape::mesh(mesh));
}

fn sample_stop_share(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    for w in GLOW_STOPS.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if t >= x0 && t <= x1 {
            let span = (x1 - x0).max(1e-5);
            let u = (t - x0) / span;
            return y0 + (y1 - y0) * u;
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklab_and_contrast_clamp_keep_dark_vivid_and_light_subtle() {
        let white_lab = rgb_to_oklab([255, 255, 255]);
        assert!((white_lab.l - 1.0).abs() < 0.01);
        let black_lab = rgb_to_oklab([0, 0, 0]);
        assert!(black_lab.l.abs() < 0.001);

        let dark_green_a = center_alpha([7, 193, 96], [16, 18, 22], true);
        assert!((FAINT_ALPHA..=BRIGHT_ALPHA).contains(&dark_green_a));

        // 浅色表面上的高饱和蓝色必须被 OKLab + 蓝轴约束明显压低，不能过曝
        let light_blue_a = center_alpha([10, 132, 255], [248, 249, 252], false);
        assert!(light_blue_a < FAINT_ALPHA, "light surface blue glow must clamp: got {light_blue_a}");
    }
}
