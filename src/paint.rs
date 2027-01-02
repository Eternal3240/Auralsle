//! 面板内绘制：局部坐标画布 `Card` + 全部矢量图标。
//!
//! `Card` 把「面板局部逻辑点」映射到屏幕，并自带裁剪、整体透明度与可交互开关：
//! 切页时旧页用 `live = false` 的画布绘制，只画不响应点击，也不会和新页抢 id。

use crate::theme::{self, font, W};
use eframe::egui::{self, Color32, FontId, Id, Pos2, Rect, Response, Sense, Stroke, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum H {
    Left,
    Center,
    Right,
}

#[derive(Clone)]
pub struct Card<'a> {
    pub ui: &'a egui::Ui,
    pub painter: egui::Painter,
    pub origin: Pos2,
    pub s: f32,
    pub live: bool,
}

impl<'a> Card<'a> {
    pub fn new(ui: &'a egui::Ui, origin: Pos2, clip: Rect) -> Self {
        let painter = ui.painter().with_clip_rect(clip);
        Self { ui, painter, origin, s: 1.0, live: true }
    }

    pub fn pos(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.s
    }
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.pos(x, y), Vec2::new(w, h) * self.s)
    }
    pub fn to_local(&self, p: Pos2) -> Pos2 {
        let v = (p - self.origin) / self.s;
        Pos2::new(v.x, v.y)
    }

    // ---------- 派生画布 ----------
    pub fn faded(&self, alpha: f32) -> Self {
        let mut c = self.clone();
        c.painter.multiply_opacity(alpha.clamp(0.0, 1.0));
        c
    }
    pub fn shifted(&self, dx: f32, dy: f32) -> Self {
        let mut c = self.clone();
        c.origin += Vec2::new(dx, dy) * self.s;
        c
    }
    /// 以局部点 (cx, cy) 为中心整体缩放（按钮按下的回弹）。
    pub fn scaled(&self, cx: f32, cy: f32, k: f32) -> Self {
        let mut c = self.clone();
        let center = self.pos(cx, cy);
        c.origin = center + (self.origin - center) * k;
        c.s = self.s * k;
        c
    }
    pub fn ghost(&self) -> Self {
        let mut c = self.clone();
        c.live = false;
        c
    }
    pub fn clipped(&self, x: f32, y: f32, w: f32, h: f32) -> Self {
        let mut c = self.clone();
        let r = self.rect(x, y, w, h).intersect(self.painter.clip_rect());
        c.painter.set_clip_rect(r);
        c
    }
    pub(crate) fn edge_control(&self, x: f32, y: f32, w: f32, h: f32) -> Option<Self> {
        let clip = self.painter.clip_rect();
        let rect = self.rect(x, y, w, h);
        let margin = (rect.left() - clip.left()).min(clip.right() - rect.right());
        if margin <= 0.0 || rect.top() < clip.top() || rect.bottom() > clip.bottom() {
            return None;
        }
        let alpha = crate::anim::smoothstep(0.0, 6.0 * self.s, margin);
        let control = self.faded(alpha);
        Some(if alpha < 0.8 { control.ghost() } else { control })
    }

    // ---------- 文字（y 一律是基线，跨字体对齐稳定） ----------
    pub fn font(&self, size: f32, w: W) -> FontId {
        font(size * self.s, w)
    }
    pub fn galley(&self, t: &str, size: f32, w: W, color: Color32) -> std::sync::Arc<egui::Galley> {
        let tr = crate::locale::translate_text(t);
        self.painter.layout_no_wrap(crate::rtl_text::display(tr.as_ref()).into_owned(), self.font(size, w), color)
    }
    pub fn text_w(&self, t: &str, size: f32, w: W) -> f32 {
        self.galley(t, size, w, Color32::WHITE).size().x / self.s
    }
    /// 返回局部坐标下的文字宽度。
    pub fn text(&self, x: f32, base: f32, t: &str, size: f32, w: W, color: Color32, h: H) -> f32 {
        let g = self.galley(t, size, w, color);
        let gw = g.size().x;
        let asc = g.rows.first().and_then(|r| r.glyphs.first()).map(|g| g.pos.y).unwrap_or(size * self.s);
        let mut p = self.pos(x, base) - Vec2::new(0.0, asc);
        match h {
            H::Left => {}
            H::Center => p.x -= gw / 2.0,
            H::Right => p.x -= gw,
        }
        self.painter.galley(p, g, color);
        gw / self.s
    }
    /// 以字形的实际可见范围对齐垂直中心，保持中英文状态文字居中。
    pub fn centered_text(&self, x:f32, cy:f32, t:&str, size:f32, w:W, color:Color32, h:H) {
        if t.is_empty(){return;}
        let g=self.galley(t,size,w,color);
        let dx=match h {H::Left=>0.0,H::Center=>g.size().x/2.0,H::Right=>g.size().x};
        let pos=self.pos(x,cy)-Vec2::new(dx,g.mesh_bounds.center().y);
        self.painter.galley(pos,g,color);
    }
    /// 逐字卡拉 OK 平滑羽化渐亮文字：通过切割字形网格顶点色实现柔性渐变扫光与柔光晕染，彻底消除 `clip_rect` 竖切硬边。
    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_text_smooth(
        &self,
        x: f32,
        cy_or_base: f32,
        text: &str,
        size: f32,
        w: W,
        h: H,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        centered: bool,
    ) {
        self.karaoke_text_smooth_fade(
            x,
            cy_or_base,
            text,
            size,
            w,
            h,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            centered,
            None,
        );
    }

    /// 带可选左右边缘柔和渐变淡出的逐字卡拉 OK 文字（用于超长横向滚动歌词，避免硬裁切）。
    /// `fade_clip`: `Some((clip_left_local, clip_right_local, feather_local))`
    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_text_smooth_fade(
        &self,
        x: f32,
        cy_or_base: f32,
        text: &str,
        size: f32,
        w: W,
        h: H,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        centered: bool,
        fade_clip: Option<(f32, f32, f32)>,
    ) {
        if text.is_empty() {
            return;
        }
        let base_galley = self.galley(text, size, w, Color32::WHITE);
        let dx = match h {
            H::Left => 0.0,
            H::Center => base_galley.size().x / 2.0,
            H::Right => base_galley.size().x,
        };
        let dy = if centered {
            base_galley.mesh_bounds.center().y
        } else {
            base_galley
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map(|g| g.pos.y)
                .unwrap_or(size * self.s)
        };
        let pos = self.pos(x, cy_or_base) - Vec2::new(dx, dy);
        self.karaoke_galley_timed_with_fade(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            fade_clip,
            None,
            0.0,
        );
    }

    /// 精确逐字时间戳驱动的卡拉 OK 文字：直接按每个字在 Galley 中的真实像素边界扫光并微浮当前演唱字。
    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_text_timed_fade(
        &self,
        x: f32,
        cy_or_base: f32,
        text: &str,
        size: f32,
        w: W,
        h: H,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        centered: bool,
        fade_clip: Option<(f32, f32, f32)>,
        words: Option<&[crate::lyrics::LyricWord]>,
        karaoke_secs: f32,
    ) {
        if text.is_empty() {
            return;
        }
        let base_galley = self.galley(text, size, w, Color32::WHITE);
        let dx = match h {
            H::Left => 0.0,
            H::Center => base_galley.size().x / 2.0,
            H::Right => base_galley.size().x,
        };
        let dy = if centered {
            base_galley.mesh_bounds.center().y
        } else {
            base_galley
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map(|g| g.pos.y)
                .unwrap_or(size * self.s)
        };
        let pos = self.pos(x, cy_or_base) - Vec2::new(dx, dy);
        self.karaoke_galley_timed_with_fade_fx(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            fade_clip,
            words,
            karaoke_secs,
            crate::lyric_fx::WordMotion::None,
        );
    }

    /// 围绕屏幕中心对文字顶点做亚像素缩放/翻转变换（杜绝改字号导致的离散排版抖动）。
    #[allow(clippy::too_many_arguments)]
    pub fn centered_text_xformed(
        &self,
        x: f32,
        cy: f32,
        text: &str,
        size: f32,
        w: W,
        color: Color32,
        h: H,
        sx: f32,
        sy: f32,
    ) {
        if text.is_empty() {
            return;
        }
        let tr = crate::locale::translate_text(text);
        let galley = self.galley(tr.as_ref(), size, w, color);
        if galley.is_empty() {
            return;
        }
        let dx = match h {
            H::Left => 0.0,
            H::Center => galley.size().x * 0.5,
            H::Right => galley.size().x,
        };
        let dy = galley.mesh_bounds.center().y;
        let pos = self.pos(x, cy) - Vec2::new(dx, dy);
        let center = pos + Vec2::new(galley.size().x * 0.5, dy);
        let mut g = (*galley).clone();
        for row in &mut g.rows {
            for v in &mut row.visuals.mesh.vertices {
                v.pos.x = center.x + (v.pos.x - center.x) * sx;
                v.pos.y = center.y + (v.pos.y - center.y) * sy;
            }
        }
        self.painter.galley(pos, std::sync::Arc::new(g), Color32::WHITE);
    }

    /// 精确逐字时间戳 + DotIsle 16 种逐字动效渲染，返回当前演唱字的屏幕锚点 `(glyph_idx, cx, cy)` 供粒子系统使用。
    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_text_timed_fx(
        &self,
        x: f32,
        cy_or_base: f32,
        text: &str,
        size: f32,
        w: W,
        h: H,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        centered: bool,
        fade_clip: Option<(f32, f32, f32)>,
        words: Option<&[crate::lyrics::LyricWord]>,
        karaoke_secs: f32,
        word_motion: crate::lyric_fx::WordMotion,
    ) -> Option<(u32, f32, f32)> {
        if text.is_empty() {
            return None;
        }
        let base_galley = self.galley(text, size, w, Color32::WHITE);
        let dx = match h {
            H::Left => 0.0,
            H::Center => base_galley.size().x / 2.0,
            H::Right => base_galley.size().x,
        };
        let dy = if centered {
            base_galley.mesh_bounds.center().y
        } else {
            base_galley
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map(|g| g.pos.y)
                .unwrap_or(size * self.s)
        };
        let pos = self.pos(x, cy_or_base) - Vec2::new(dx, dy);
        self.karaoke_galley_timed_with_fade_fx(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            fade_clip,
            words,
            karaoke_secs,
            word_motion,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_galley_smooth(
        &self,
        pos: Pos2,
        base_galley: std::sync::Arc<egui::Galley>,
        size: f32,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
    ) {
        self.karaoke_galley_smooth_with_fade(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_galley_smooth_with_fade(
        &self,
        pos: Pos2,
        base_galley: std::sync::Arc<egui::Galley>,
        size: f32,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        fade_clip: Option<(f32, f32, f32)>,
    ) {
        self.karaoke_galley_timed_with_fade(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            fade_clip,
            None,
            0.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_galley_timed_with_fade(
        &self,
        pos: Pos2,
        base_galley: std::sync::Arc<egui::Galley>,
        size: f32,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        fade_clip: Option<(f32, f32, f32)>,
        words: Option<&[crate::lyrics::LyricWord]>,
        karaoke_secs: f32,
    ) {
        let _ = self.karaoke_galley_timed_with_fade_fx(
            pos,
            base_galley,
            size,
            progress,
            lit_color,
            unlit_color,
            glow_color,
            fade_clip,
            words,
            karaoke_secs,
            crate::lyric_fx::WordMotion::None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn karaoke_galley_timed_with_fade_fx(
        &self,
        pos: Pos2,
        base_galley: std::sync::Arc<egui::Galley>,
        size: f32,
        progress: f32,
        lit_color: Color32,
        unlit_color: Color32,
        glow_color: Option<Color32>,
        fade_clip: Option<(f32, f32, f32)>,
        words: Option<&[crate::lyrics::LyricWord]>,
        karaoke_secs: f32,
        word_motion: crate::lyric_fx::WordMotion,
    ) -> Option<(u32, f32, f32)> {
        if base_galley.is_empty() {
            return None;
        }
        let hi = progress.clamp(0.0, 1.0);
        let timed_words = words.filter(|ws| !ws.is_empty());
        let feather_px = if timed_words.is_some() {
            (size * self.s * 0.24).clamp(2.2 * self.s, 5.5 * self.s)
        } else {
            (size * self.s * 0.34).clamp(3.0 * self.s, 8.0 * self.s)
        };
        let total_galley_w = base_galley.size().x;
        let edge_bounds = fade_clip.map(|(clip_l, clip_r, fade_w)| {
            let gl_l = self.pos(clip_l, 0.0).x - pos.x;
            let gl_r = self.pos(clip_r, 0.0).x - pos.x;
            let fw = (fade_w * self.s).clamp(2.0, ((gl_r - gl_l) * 0.35).max(2.0));
            let left_overflow = gl_l > 0.5;
            let right_overflow = total_galley_w > gl_r + 0.5;
            (gl_l, gl_r, fw, left_overflow, right_overflow)
        });
        let edge_fade_at = |gx: f32| -> f32 {
            let Some((gl_l, gl_r, fw, left_overflow, right_overflow)) = edge_bounds else {
                return 1.0;
            };
            let la = if left_overflow {
                crate::anim::smoothstep(gl_l, gl_l + fw, gx)
            } else {
                1.0
            };
            let ra = if right_overflow {
                crate::anim::smoothstep(gl_r, gl_r - fw, gx)
            } else {
                1.0
            };
            la * ra
        };

        // (edge_x, row_w, active_word_span: Option<(x0, x1, frac)>)
        let build_row_edges = |base: &egui::Galley| -> Vec<(f32, f32, Option<(f32, f32, f32)>)> {
            if let Some(ws) = timed_words {
                // 将每个 LyricWord 直接映射到 Galley 中对应字符的真实像素区间 [w_x0, w_x1]
                let mut per_row: Vec<(f32, f32, Option<(f32, f32, f32)>)> = base
                    .rows
                    .iter()
                    .map(|r| (-feather_px * 1.5, r.rect.width().max(1.0), None))
                    .collect();
                // 扁平化每个字形：(row_idx, x0, x1)
                let mut flat_glyphs: Vec<(usize, f32, f32)> = Vec::new();
                for (ri, r) in base.rows.iter().enumerate() {
                    for g in &r.glyphs {
                        let gx0 = g.pos.x;
                        let gx1 = g.pos.x + g.advance_width.max(0.5);
                        flat_glyphs.push((ri, gx0, gx1));
                    }
                }
                let mut g_cursor = 0usize;
                for w in ws {
                    let n_chars = w.text.chars().count();
                    if n_chars == 0 || g_cursor >= flat_glyphs.len() {
                        continue;
                    }
                    let g_end = (g_cursor + n_chars).min(flat_glyphs.len());
                    let slice = &flat_glyphs[g_cursor..g_end];
                    g_cursor = g_end;
                    if slice.is_empty() {
                        continue;
                    }
                    let dur = w.duration.max(0.05);
                    if karaoke_secs < w.start {
                        break;
                    }
                    let frac = ((karaoke_secs - w.start) / dur).clamp(0.0, 1.0);
                    let active = karaoke_secs >= w.start && karaoke_secs < w.start + dur;
                    // 按行汇总该词覆盖的真实像素范围
                    let first_ri = slice[0].0;
                    let last_ri = slice[slice.len() - 1].0;
                    for ri in first_ri..=last_ri {
                        let mut wx0 = f32::INFINITY;
                        let mut wx1 = f32::NEG_INFINITY;
                        for &(gri, gx0, gx1) in slice {
                            if gri == ri {
                                wx0 = wx0.min(gx0);
                                wx1 = wx1.max(gx1);
                            }
                        }
                        if wx0.is_finite() && wx1 >= wx0 {
                            let edge_x = if ri < last_ri || !active {
                                wx1
                            } else {
                                wx0 + (wx1 - wx0) * frac
                            };
                            if let Some(slot) = per_row.get_mut(ri) {
                                slot.0 = slot.0.max(edge_x);
                                if active {
                                    slot.2 = Some((wx0, wx1, frac));
                                }
                            }
                        }
                    }
                }
                // 若整句已唱完最后一个字，确保尾字完全点亮
                if let Some(last_w) = ws.last() {
                    if karaoke_secs >= last_w.start + last_w.duration.max(0.05) {
                        for slot in &mut per_row {
                            slot.0 = slot.1 + feather_px;
                            slot.2 = None;
                        }
                    }
                }
                return per_row;
            }
            let widths: Vec<f32> = base.rows.iter().map(|r| r.rect.width().max(1.0)).collect();
            let total_w: f32 = widths.iter().sum::<f32>().max(1.0);
            let mut acc = 0.0_f32;
            widths
                .into_iter()
                .map(|rw| {
                    let u0 = acc / total_w;
                    let u1 = (acc + rw) / total_w;
                    acc += rw;
                    let local_hi = if u1 > u0 { ((hi - u0) / (u1 - u0)).clamp(0.0, 1.0) } else { hi };
                    let edge_x = if local_hi <= 0.001 {
                        -feather_px * 1.2
                    } else if local_hi >= 0.999 {
                        rw + feather_px * 1.2
                    } else {
                        local_hi * rw
                    };
                    (edge_x, rw, None)
                })
                .collect()
        };

        let row_edges = build_row_edges(&base_galley);
        let mut active_anchor: Option<(u32, f32, f32)> = None;
        if let Some((r_idx, &(edge_x, rw, active_span))) = row_edges.iter().enumerate().next() {
            if let Some(row) = base_galley.rows.get(r_idx) {
                let target_x = active_span.map(|(a0, a1, _)| (a0 + a1) * 0.5).unwrap_or(edge_x.clamp(0.0, rw));
                let cy_row = pos.y + row.rect.center().y;
                let g_idx = row
                    .glyphs
                    .iter()
                    .position(|gl| target_x >= gl.pos.x && target_x <= gl.pos.x + gl.advance_width.max(1.0))
                    .unwrap_or_else(|| {
                        let frac = (target_x / rw.max(1.0)).clamp(0.0, 1.0);
                        ((frac * row.glyphs.len() as f32) as usize).min(row.glyphs.len().saturating_sub(1))
                    });
                active_anchor = Some((g_idx as u32, pos.x + target_x, cy_row));
            }
        }
        let build_feathered = |color_at: &dyn Fn(f32, f32) -> Color32| -> std::sync::Arc<egui::Galley> {
            let mut g = (*base_galley).clone();
            let mut total_verts = 0usize;
            let mut total_indices = 0usize;
            for (r_idx, row) in g.rows.iter_mut().enumerate() {
                let (edge_x, rw, active_span) = row_edges.get(r_idx).copied().unwrap_or((-feather_px, row.rect.width(), None));
                let f_min = edge_x - feather_px;
                let f_max = edge_x + feather_px;
                let factor_at = |vx: f32| crate::anim::smoothstep(f_max, f_min, vx);
                let active_center_x = active_span
                    .map(|(a0, a1, _)| (a0 + a1) * 0.5)
                    .unwrap_or_else(|| edge_x.clamp(0.0, rw.max(1.0)));
                let est_char_w = (size * self.s * 0.85).max(4.0);
                let active_half_w = active_span
                    .map(|(a0, a1, _)| ((a1 - a0) * 0.5).max(2.0))
                    .unwrap_or(est_char_w * 0.5);
                let fallback_word_t = if let Some((_, _, frac)) = active_span {
                    frac
                } else {
                    let frac_pos = ((edge_x / rw.max(1.0)).clamp(0.0, 1.0) * (row.glyphs.len().max(1) as f32)).fract();
                    if edge_x <= 0.0 || edge_x >= rw { 0.5 } else { frac_pos }
                };

                let old_verts = &row.visuals.mesh.vertices;
                let v_range = row.visuals.glyph_vertex_range.clone();
                let can_split = !v_range.is_empty()
                    && v_range.start == 0
                    && v_range.end == old_verts.len()
                    && old_verts.len() % 4 == 0
                    && row.visuals.mesh.indices.len() == (old_verts.len() / 4) * 6;
                if can_split {
                    let mut new_verts = Vec::with_capacity(old_verts.len() + 24);
                    let mut new_indices = Vec::with_capacity(row.visuals.mesh.indices.len() + 36);
                    let mut split_buf = [0.0f32; 7];
                    let mut split_cnt = 0usize;
                    for sx in [f_min, edge_x, f_max] {
                        split_buf[split_cnt] = sx;
                        split_cnt += 1;
                    }
                    if let Some((gl_l, gl_r, fw, left_ov, right_ov)) = edge_bounds {
                        if left_ov {
                            split_buf[split_cnt] = gl_l;
                            split_cnt += 1;
                            split_buf[split_cnt] = gl_l + fw;
                            split_cnt += 1;
                        }
                        if right_ov {
                            split_buf[split_cnt] = gl_r - fw;
                            split_cnt += 1;
                            split_buf[split_cnt] = gl_r;
                            split_cnt += 1;
                        }
                    }
                    let extra_splits = &split_buf[..split_cnt];
                    let n_chars = (old_verts.len() / 4).max(1);
                    for (qi, quad) in old_verts.chunks_exact(4).enumerate() {
                        let mut min_x = f32::INFINITY;
                        let mut max_x = f32::NEG_INFINITY;
                        let mut min_y = f32::INFINITY;
                        let mut max_y = f32::NEG_INFINITY;
                        let mut uv_l = f32::INFINITY;
                        let mut uv_r = f32::NEG_INFINITY;
                        let mut uv_t = f32::INFINITY;
                        let mut uv_b = f32::NEG_INFINITY;
                        for v in quad {
                            min_x = min_x.min(v.pos.x);
                            max_x = max_x.max(v.pos.x);
                            min_y = min_y.min(v.pos.y);
                            max_y = max_y.max(v.pos.y);
                            uv_l = uv_l.min(v.uv.x);
                            uv_r = uv_r.max(v.uv.x);
                            uv_t = uv_t.min(v.uv.y);
                            uv_b = uv_b.max(v.uv.y);
                        }
                        let q_w = (max_x - min_x).max(1e-4);
                        let q_cx = (min_x + max_x) * 0.5;
                        let q_cy = (min_y + max_y) * 0.5;
                        let (g_state, n_dist, char_word_t) = if let Some((ax0, ax1, _)) = active_span {
                            let st = if q_cx >= ax0 - 0.5 && q_cx <= ax1 + 0.5 {
                                (0i8, 0i8)
                            } else if q_cx < ax0 {
                                (1, if ax0 - q_cx <= est_char_w * 1.25 { -1 } else { -2 })
                            } else {
                                (-1, if q_cx - ax1 <= est_char_w * 1.25 { 1 } else { 2 })
                            };
                            (st.0, st.1, fallback_word_t)
                        } else {
                            // 普通 LRC 无逐字时间戳时，采用 1.8 字符宽度的平滑行波扫过，告别整句顿跳
                            let span_w = 1.8_f32;
                            let head = hi * (n_chars as f32 + span_w);
                            let wave_t = (head - qi as f32) / span_w;
                            if hi <= 0.004 || wave_t <= 0.0 {
                                (-1i8, if wave_t > -1.0 { 1i8 } else { 2i8 }, 0.0)
                            } else if hi >= 0.996 || wave_t >= 1.0 {
                                (1i8, if wave_t < 2.0 { -1i8 } else { -2i8 }, 1.0)
                            } else {
                                (0i8, 0i8, wave_t.clamp(0.0, 1.0))
                            }
                        };
                        let xf = if word_motion != crate::lyric_fx::WordMotion::None {
                            crate::lyric_fx::word_motion_xform(word_motion, g_state, char_word_t, size, n_dist)
                        } else {
                            let mut def = crate::lyric_fx::GlyphXform::default();
                            if g_state == 0 && active_span.is_some() {
                                def.dy = -(char_word_t * std::f32::consts::PI).sin() * 1.25;
                            }
                            def
                        };
                        let _ = (active_center_x, active_half_w);
                        let eff_max_x = if word_motion == crate::lyric_fx::WordMotion::WipeIn && g_state == 0 {
                            min_x + q_w * xf.wipe_x
                        } else {
                            max_x
                        };
                        let q_center = Pos2::new(q_cx, q_cy);
                        let mut xs = [min_x; 9];
                        let mut n_xs = 1usize;
                        for &sx in extra_splits {
                            if sx > min_x + 0.25 && sx < eff_max_x - 0.25 && n_xs < 8 {
                                xs[n_xs] = sx;
                                n_xs += 1;
                            }
                        }
                        xs[n_xs] = eff_max_x;
                        n_xs += 1;
                        xs[..n_xs].sort_by(|a, b| a.total_cmp(b));
                        for seg in 0..(n_xs - 1) {
                            let x0 = xs[seg];
                            let x1 = xs[seg + 1];
                            if x1 - x0 <= 1e-3 {
                                continue;
                            }
                            let u0 = ((x0 - min_x) / q_w).clamp(0.0, 1.0);
                            let u1 = ((x1 - min_x) / q_w).clamp(0.0, 1.0);
                            let uv_x0 = uv_l + (uv_r - uv_l) * u0;
                            let uv_x1 = uv_l + (uv_r - uv_l) * u1;
                            let c0 = color_at(factor_at(x0), edge_fade_at(x0) * xf.alpha);
                            let c1 = color_at(factor_at(x1), edge_fade_at(x1) * xf.alpha);
                            let p0 = crate::lyric_fx::apply_glyph_xform(Pos2::new(x0, min_y), q_center, xf, self.s);
                            let p1 = crate::lyric_fx::apply_glyph_xform(Pos2::new(x1, min_y), q_center, xf, self.s);
                            let p2 = crate::lyric_fx::apply_glyph_xform(Pos2::new(x1, max_y), q_center, xf, self.s);
                            let p3 = crate::lyric_fx::apply_glyph_xform(Pos2::new(x0, max_y), q_center, xf, self.s);
                            let b = new_verts.len() as u32;
                            new_verts.push(egui::epaint::Vertex { pos: p0, uv: Pos2::new(uv_x0, uv_t), color: c0 });
                            new_verts.push(egui::epaint::Vertex { pos: p1, uv: Pos2::new(uv_x1, uv_t), color: c1 });
                            new_verts.push(egui::epaint::Vertex { pos: p2, uv: Pos2::new(uv_x1, uv_b), color: c1 });
                            new_verts.push(egui::epaint::Vertex { pos: p3, uv: Pos2::new(uv_x0, uv_b), color: c0 });
                            new_indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                        }
                    }
                    let n_v = new_verts.len();
                    row.visuals.mesh.vertices = new_verts;
                    row.visuals.mesh.indices = new_indices;
                    row.visuals.glyph_vertex_range = 0..n_v;
                } else {
                    for (vi, v) in row.visuals.mesh.vertices.iter_mut().enumerate() {
                        if v_range.contains(&vi) {
                            v.color = color_at(factor_at(v.pos.x), edge_fade_at(v.pos.x));
                        }
                    }
                }
                total_verts += row.visuals.mesh.vertices.len();
                total_indices += row.visuals.mesh.indices.len();
            }
            g.num_vertices = total_verts;
            g.num_indices = total_indices;
            std::sync::Arc::new(g)
        };

        if let Some(glow_col) = glow_color {
            if hi > 0.002 {
                let glow_env = crate::anim::smoothstep(0.0, 0.06, hi)
                    * (1.0 - 0.30 * crate::anim::smoothstep(0.95, 1.0, hi))
                    * edge_fade_at(total_galley_w * hi);
                let text_w = base_galley.size().x / self.s;
                let glow_x_galley = row_edges
                    .first()
                    .map(|(ex, rw, _)| ex.clamp(0.0, *rw))
                    .unwrap_or(total_galley_w * hi);
                let gx_local = ((pos.x - self.origin.x) / self.s) + (glow_x_galley / self.s).min(text_w);
                let gy_local = (pos.y + base_galley.size().y * 0.5 - self.origin.y) / self.s;
                self.glow(gx_local, gy_local, size * 0.85, alpha(glow_col, 0.14 * glow_env));

                let outer_galley = build_feathered(&|t, ea| alpha(glow_col, 0.12 * t * ea));
                for (ox, oy) in [(-1.2_f32, 0.0), (1.2, 0.0), (0.0, -1.2), (0.0, 1.2)] {
                    self.painter.galley(pos + Vec2::new(ox * self.s, oy * self.s), outer_galley.clone(), Color32::WHITE);
                }
                let inner_galley = build_feathered(&|t, ea| alpha(glow_col, 0.22 * t * ea));
                for (ox, oy) in [(-0.55_f32, -0.55), (0.55, -0.55), (-0.55, 0.55), (0.55, 0.55)] {
                    self.painter.galley(pos + Vec2::new(ox * self.s, oy * self.s), inner_galley.clone(), Color32::WHITE);
                }
            }
        }

        let main_galley = build_feathered(&|t, ea| alpha(mix(unlit_color, lit_color, t), ea));
        self.painter.galley(pos, main_galley, Color32::WHITE);
        active_anchor
    }
    /// 超宽时末尾加省略号。
    pub fn fit(&self, t: &str, size: f32, w: W, max_w: f32) -> String {
        let tr = crate::locale::translate_text(t);
        let t = tr.as_ref();
        if self.text_w(t, size, w) <= max_w {
            return t.to_owned();
        }
        let chars: Vec<char> = t.chars().collect();
        let (mut low, mut high) = (0, chars.len().saturating_sub(1));
        while low < high {
            let n = low + (high - low + 1) / 2;
            let s: String = chars[..n].iter().collect::<String>() + "…";
            if self.text_w(&s, size, w) <= max_w {
                low = n;
            } else {
                high = n - 1;
            }
        }
        chars[..low].iter().collect::<String>() + "…"
    }

    /// 按宽度折行，最多 `max_lines` 行，还有剩余内容时最后一行加省略号。
    pub fn wrap(&self, t: &str, size: f32, w: W, max_w: f32, max_lines: usize) -> Vec<String> {
        let tr = crate::locale::translate_text(t);
        let t = tr.as_ref();
        let mut out: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut used = 0usize;
        let mut total = 0usize;
        for ch in t.chars() {
            total += 1;
            if ch == '\n' {
                used = total;
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(ch);
                if self.text_w(&cur, size, w) > max_w && cur.chars().count() > 1 {
                    cur.pop();
                    used = total - 1;
                    out.push(std::mem::take(&mut cur));
                    cur.push(ch);
                }
            }
            if out.len() == max_lines {
                break;
            }
        }
        if out.len() < max_lines && !cur.is_empty() {
            used = total;
            out.push(cur);
        }
        if out.len() == max_lines && used < t.chars().count() {
            if let Some(last) = out.last_mut() {
                *last = self.fit(last, size, w, max_w);
            }
        }
        out
    }

    // ---------- 图形 ----------
    pub fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color32) {
        self.painter.rect_filled(self.rect(x, y, w, h), r * self.s, color);
    }
    pub fn stroke(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: Color32) {
        self.painter.rect_stroke(
            self.rect(x, y, w, h),
            r * self.s,
            Stroke::new(width * self.s, color),
            egui::StrokeKind::Middle,
        );
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, color: Color32) {
        self.painter.circle_filled(self.pos(x, y), r * self.s, color);
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, width: f32, color: Color32) {
        self.painter.circle_stroke(self.pos(x, y), r * self.s, Stroke::new(width * self.s, color));
    }
    /// 以半径为中线的圆环描边，和 arc 同一套几何。
    pub fn ring_centered(&self, x: f32, y: f32, r: f32, width: f32, color: Color32) {
        let n = 96;
        let v: Vec<Pos2> = (0..n).map(|i| {let a = TAU * i as f32 / n as f32; self.pos(x + r * a.cos(), y + r * a.sin())}).collect();
        self.painter.add(egui::Shape::closed_line(v, Stroke::new(width * self.s, color)));
    }
    /// 整圈描边，线宽以半径为中线向内外各占一半，和 `arc` 的弧线完全重合。
    pub fn track(&self, cx: f32, cy: f32, r: f32, width: f32, color: Color32) {
        self.ring_centered(cx, cy, r, width, color);
    }
    pub fn seg(&self, a: (f32, f32), b: (f32, f32), width: f32, color: Color32) {
        self.painter.line_segment([self.pos(a.0, a.1), self.pos(b.0, b.1)], Stroke::new(width * self.s, color));
    }
    pub fn path(&self, pts: &[(f32, f32)], width: f32, color: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pos(x, y)).collect();
        self.painter.add(egui::Shape::line(v, Stroke::new(width * self.s, color)));
    }
    pub fn poly(&self, pts: &[(f32, f32)], color: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pos(x, y)).collect();
        self.painter.add(egui::Shape::convex_polygon(v, color, Stroke::NONE));
    }
    /// 圆弧描边（角度单位弧度，0 = 正右，顺时针为正）。
    pub fn arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, width: f32, color: Color32) {
        let n = (((a1 - a0).abs() / TAU) * 96.0).ceil().max(2.0) as usize;
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let a = a0 + (a1 - a0) * i as f32 / n as f32;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        self.path(&pts, width, color);
    }
    /// 径向柔光（中心 color → 边缘透明）。
    pub fn glow(&self, cx: f32, cy: f32, r: f32, color: Color32) {
        let mut mesh = egui::Mesh::default();
        let c = self.pos(cx, cy);
        mesh.colored_vertex(c, color);
        let n = 48;
        for i in 0..=n {
            let a = i as f32 / n as f32 * TAU;
            // 中间加一圈 45% 处的半透明，近似高斯衰减
            mesh.colored_vertex(c + Vec2::angled(a) * r * 0.45 * self.s, color.gamma_multiply(0.45));
            mesh.colored_vertex(c + Vec2::angled(a) * r * self.s, Color32::TRANSPARENT);
        }
        for i in 0..n as u32 {
            let (m0, o0, m1, o1) = (1 + i * 2, 2 + i * 2, 3 + i * 2, 4 + i * 2);
            mesh.add_triangle(0, m0, m1);
            mesh.add_triangle(m0, o0, o1);
            mesh.add_triangle(m0, o1, m1);
        }
        self.painter.add(egui::Shape::mesh(mesh));
    }
    /// 圆角水平渐变，使用 egui 原生圆角网格顶点插值，彻底消除窄胶囊按钮四角直角切片外溢问题（修复图一 `image_2d00bd.jpg`）。
    pub fn hgrad(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, left: Color32, right: Color32) {
        let r = self.rect(x, y, w, h);
        let rad = (radius * self.s).min(r.width() * 0.5).min(r.height() * 0.5);
        let shapes = vec![egui::epaint::ClippedShape {
            clip_rect: self.painter.clip_rect(),
            shape: egui::Shape::rect_filled(r, rad, Color32::WHITE),
        }];
        let rw = r.width().max(1.0);
        for primitive in self.ui.ctx().tessellate(shapes, self.ui.ctx().pixels_per_point()) {
            if let egui::epaint::Primitive::Mesh(mut mesh) = primitive.primitive {
                mesh.texture_id = egui::TextureId::default();
                for vertex in &mut mesh.vertices {
                    let t = ((vertex.pos.x - r.left()) / rw).clamp(0.0, 1.0);
                    vertex.color = alpha(mix(left, right, t), vertex.color.a() as f32 / 255.0);
                }
                self.painter.add(egui::Shape::mesh(mesh));
            }
        }
    }

    pub fn vgrad(&self, x: f32, y: f32, w: f32, h: f32, radius:f32, top: Color32, bottom: Color32) {
        let r = self.rect(x, y, w, h);
        let shapes=vec![egui::epaint::ClippedShape{clip_rect:self.painter.clip_rect(),shape:egui::Shape::rect_filled(r,radius*self.s,Color32::WHITE)}];
        for primitive in self.ui.ctx().tessellate(shapes,self.ui.ctx().pixels_per_point()) {
            if let egui::epaint::Primitive::Mesh(mut mesh)=primitive.primitive {
                mesh.texture_id=egui::TextureId::default();
                for vertex in &mut mesh.vertices {
                    let t=((vertex.pos.y-r.top())/r.height()).clamp(0.0,1.0);
                    vertex.color=alpha(mix(top,bottom,t),vertex.color.a() as f32/255.0);
                }
                self.painter.add(egui::Shape::mesh(mesh));
            }
        }
    }
    /// 虚线圆角框；`phase` 让虚线沿边「流动」。
    pub fn dashed(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: Color32, phase: f32) {
        let mut pts = Vec::new();
        let corner = |cx: f32, cy: f32, a0: f32, pts: &mut Vec<Pos2>| {
            for i in 0..=8 {
                let a = a0 + FRAC_PI_2 * i as f32 / 8.0;
                pts.push(self.pos(cx + r * a.cos(), cy + r * a.sin()));
            }
        };
        corner(x + w - r, y + r, -FRAC_PI_2, &mut pts);
        corner(x + w - r, y + h - r, 0.0, &mut pts);
        corner(x + r, y + h - r, FRAC_PI_2, &mut pts);
        corner(x + r, y + r, PI, &mut pts);
        pts.push(pts[0]);
        let dash = 4.0 * self.s;
        let gap = 3.5 * self.s;
        let off = (phase * self.s).rem_euclid(dash + gap);
        let shapes = egui::Shape::dashed_line_with_offset(&pts, Stroke::new(width * self.s, color), &[dash], &[gap], off);
        self.painter.extend(shapes);
    }

    // ---------- 交互 ----------
    pub fn hit(&self, x: f32, y: f32, w: f32, h: f32, id: impl std::hash::Hash) -> Response {
        let rect = self.rect(x, y, w, h).intersect(self.painter.clip_rect());
        let sense = if self.live { Sense::click() } else { Sense::hover() };
        let id = Id::new(("card", self.live, id));
        let resp = self.ui.interact(rect, id, sense);
        if self.live {
            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            resp
        }
    }

    pub fn hit_drag(&self,x:f32,y:f32,w:f32,h:f32,id:impl std::hash::Hash)->Response {
        let rect=self.rect(x,y,w,h).intersect(self.painter.clip_rect());
        let resp = self.ui.interact(rect,Id::new(("card-drag",self.live,id)),if self.live{Sense::click_and_drag()}else{Sense::hover()});
        if self.live {
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.dragged() {
                self.ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            resp
        } else {
            resp
        }
    }
    /// 悬停 / 按下的平滑过渡量（0..1）。
    pub fn hover_t(&self, r: &Response) -> (f32, f32) {
        let ctx = self.ui.ctx();
        let h = ctx.animate_bool_with_time(r.id.with("h"), self.live && r.hovered(), 0.14);
        let p = ctx.animate_bool_with_time(r.id.with("p"), self.live && r.is_pointer_button_down_on(), 0.07);
        (h, p)
    }

    #[cfg(windows)]
    pub(crate) fn material_circle_with_role(&self, response: &Response, x: f32, y: f32, radius: f32, role: crate::material::ControlRole) {
        self.material_control(response, self.rect(x - radius, y - radius, 2.0 * radius, 2.0 * radius), radius, role);
    }

    #[cfg(windows)]
    pub(crate) fn material_control(&self, response: &Response, rect: Rect, radius: f32, role: crate::material::ControlRole) {
        if self.live {
            crate::material::control(response.id, rect.intersect(self.painter.clip_rect()), radius * self.s, role);
        }
    }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

#[cfg(test)]
mod gradient_tests {
    use super::*;
    #[test]
    fn regression_play_icon_has_no_internal_seam() {
        for ppp in [1.0,1.25,1.5,2.0] {
            for scale in [0.9,1.0,1.4] {
                for offset in [0.0,0.25,0.5,0.75] {
                    for (size,color) in [11.0,15.0].into_iter().flat_map(|size|[Color32::WHITE,Color32::from_gray(22),Color32::from_white_alpha(128)].map(|color|(size,color))) {
                        let ctx=egui::Context::default();ctx.set_zoom_factor(ppp);
                        let center=Pos2::new(30.0+offset,26.0+offset);
                        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::splat(64.0))),..Default::default()};
                        let output=ctx.run(raw,|ctx|{egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx,|ui|{
                            let card=Card::new(ui,Pos2::ZERO,ui.max_rect()).scaled(center.x,center.y,scale);
                            play_pause(&card,center.x,center.y,size,0.0,color);
                        });});
                        let mut raster=crate::preview_raster::Raster::new((64.0*ppp) as usize,(64.0*ppp) as usize);
                        raster.update_textures(&output.textures_delta);
                        raster.draw(&ctx.tessellate(output.shapes,ppp),ppp);
                        let y=(center.y*ppp).floor() as usize;
                        for dx in [-0.5,0.0,0.5,1.0,1.5] {
                            let x=((center.x+dx*scale)*ppp).floor() as usize;
                            let expected=color.a() as f32/255.0;
                            assert!((raster.buf[y*raster.w+x][3]-expected).abs()<0.02,"播放三角形内部应连续：ppp={ppp}, scale={scale}, offset={offset}, dx={dx}, alpha={}",raster.buf[y*raster.w+x][3]);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn long_email_links_do_not_create_hundreds_of_layouts() {
        let ctx=egui::Context::default();
        let text=format!("https://example.com/{}","newsletter-link-".repeat(40));
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::splat(500.0))),..Default::default()};
        let _=ctx.run(raw,|ctx|{
            egui::CentralPanel::default().show(ctx,|ui|{
                let c=Card::new(ui,Pos2::ZERO,ui.max_rect());
                let before=ctx.fonts(|f|f.num_galleys_in_cache());
                let fitted=c.fit(&text,10.5,W::Regular,180.0);
                assert!(fitted.ends_with('…'));
                assert!(c.text_w(&fitted,10.5,W::Regular)<=180.0);
                let layouts=ctx.fonts(|f|f.num_galleys_in_cache())-before;
                assert!(layouts<=20,"长邮件链接只需少量排版，不应逐字重排：{layouts}");
                println!("长链接排版次数：{layouts}");
            });
        });
    }
    #[test]
    fn text_fitting_preserves_short_text_and_unicode_results() {
        let ctx=egui::Context::default();
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::splat(500.0))),..Default::default()};
        let _=ctx.run(raw,|ctx|{egui::CentralPanel::default().show(ctx,|ui|{
            let c=Card::new(ui,Pos2::ZERO,ui.max_rect());
            for text in ["", "a", "收到新的邮件与验证码", "会议提醒 🌴 完整标题", "https://example.com/short"] {
                for width in [0.0,10.0,40.0,80.0,300.0] {
                    let expected=if c.text_w(text,10.5,W::Regular)<=width{text.into()}else{
                        let chars:Vec<_>=text.chars().collect();(1..chars.len()).rev().map(|n|chars[..n].iter().collect::<String>()+"…").find(|s|c.text_w(s,10.5,W::Regular)<=width).unwrap_or_else(||"…".into())
                    };
                    assert_eq!(c.fit(text,10.5,W::Regular,width),expected,"宽度 {width} 的文字裁剪应保持原来的显示结果");
                }
            }
        });});
    }
    #[test]
    fn cover_gradient_keeps_all_four_corners_clear() {
        let ctx=egui::Context::default();
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::splat(100.0))),..Default::default()};
        let output=ctx.run(raw,|ctx|{
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx,|ui|{
                let c=Card::new(ui,Pos2::ZERO,ui.max_rect());
                c.vgrad(20.0,20.0,62.0,62.0,13.0,Color32::RED,Color32::BLUE);
            });
        });
        let meshes:Vec<_>=output.shapes.into_iter().filter_map(|s|if let egui::Shape::Mesh(m)=s.shape{Some(m)}else{None}).collect();
        let covers=|point:Pos2|meshes.iter().any(|m|m.indices.chunks_exact(3).any(|tri|{
            let [a,b,c]=[m.vertices[tri[0] as usize].pos,m.vertices[tri[1] as usize].pos,m.vertices[tri[2] as usize].pos];
            let cross=|a:Pos2,b:Pos2|(b.x-a.x)*(point.y-a.y)-(b.y-a.y)*(point.x-a.x);
            let signs=[cross(a,b),cross(b,c),cross(c,a)];
            signs.iter().all(|s|*s>=0.0)||signs.iter().all(|s|*s<=0.0)
        }));
        assert!(covers(Pos2::new(51.0,51.0)),"封面中心需要被绘制");
        for (x,y) in [(20.5,20.5),(81.5,20.5),(20.5,81.5),(81.5,81.5)] {
            assert!(!covers(Pos2::new(x,y)),"渐变不能覆盖圆角之外的区域");
        }
    }

    #[test]
    fn karaoke_galley_smooth_preserves_glyph_width_and_smooth_transition() {
        let ctx = egui::Context::default();
        let lit = Color32::from_rgb(180, 240, 210);
        let unlit = Color32::from_rgb(90, 96, 110);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let c = Card::new(ui, Pos2::ZERO, ui.max_rect());
                let galley = ctx.fonts(|f| {
                    f.layout_no_wrap(
                        "Moonlight lyrics test".to_owned(),
                        egui::FontId::proportional(14.0),
                        Color32::WHITE,
                    )
                });
                c.karaoke_galley_smooth(
                    Pos2::new(12.0, 18.0),
                    galley,
                    14.0,
                    0.5,
                    lit,
                    unlit,
                    None,
                );
            });
        });
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut wide_quads = 0usize;
        let mut saw_lit = false;
        let mut saw_unlit = false;
        for clipped in &output.shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                for row in &t.galley.rows {
                    for q in row.visuals.mesh.vertices.chunks_exact(4) {
                        let q_min = q.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
                        let q_max = q.iter().map(|v| v.pos.x).fold(f32::NEG_INFINITY, f32::max);
                        min_x = min_x.min(q_min);
                        max_x = max_x.max(q_max);
                        if q_max - q_min > 0.5 {
                            wide_quads += 1;
                        }
                        for v in q {
                            if v.color == lit {
                                saw_lit = true;
                            }
                            if v.color == unlit {
                                saw_unlit = true;
                            }
                        }
                    }
                }
            }
        }
        assert!(max_x - min_x > 20.0, "逐字歌词必须保留水平宽度，实际 span={}", max_x - min_x);
        assert!(wide_quads > 0, "每个字形四边形宽度不能塌缩为 0");
        assert!(saw_lit && saw_unlit, "进位 0.5 时应同时包含已唱高亮色与未唱暗色");
    }
}

/// 胶囊按钮：悬停提亮、按下轻微缩小，返回 (响应, 内容画布)。
pub fn capsule<'a>(
    c: &Card<'a>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    id: impl std::hash::Hash,
    base: Color32,
    hover: Color32,
) -> (Response, Card<'a>) {
    let r = c.hit(x, y, w, h, id);
    let (ht, pt) = c.hover_t(&r);
    let k = 1.0 - 0.05 * pt;
    let inner = c.scaled(x + w / 2.0, y + h / 2.0, k);
    inner.fill(x, y, w, h, h / 2.0, mix(base, hover, ht));
    (r, inner)
}

// ======================= 图标 =======================

pub fn close(c:&Card,cx:f32,cy:f32,r:f32,color:Color32) {
    c.seg((cx-r,cy-r),(cx+r,cy+r),1.2,color);
    c.seg((cx-r,cy+r),(cx+r,cy-r),1.2,color);
}

pub fn chevron(c: &Card, x: f32, y: f32, dir: f32, hover: f32, press: f32) {
    chevron_with_bg(c, x, y, dir, hover, press, None);
}

pub fn chevron_with_bg(c: &Card, x: f32, y: f32, dir: f32, hover: f32, press: f32, music_accent: Option<Color32>) {
    let k = 1.0 - 0.08 * press;
    let c = c.scaled(x, y, k);
    if let Some(accent) = music_accent {
        crate::auralsle_music::paint_music_trigger_circle(&c, x, y, 9.0, accent, hover, true);
    } else {
        let bg = if cfg!(test) {
            mix(theme::ARROW_BG, Color32::from_rgb(78, 78, 82), hover)
        } else {
            mix(Color32::from_white_alpha(38), Color32::from_white_alpha(72), hover)
        };
        c.circle(x, y, 9.0, bg);
    }
    let nudge = dir * 0.8 * hover;
    let (cx, s) = (x + nudge + dir * 0.6, 2.7);
    let ink = if music_accent.is_some() {
        music_accent.unwrap_or(Color32::WHITE)
    } else {
        Color32::WHITE
    };
    c.path(&[(cx - dir * s * 0.75, y - s), (cx + dir * s * 0.45, y), (cx - dir * s * 0.75, y + s)], 1.6, ink);
}

/// 电池图标（支持 4 种矢量样式：0 经典圆环 / 1 iOS 横向胶囊电池 / 2 极简立式能量柱 / 4 闪电护盾徽章）。
pub fn battery(c: &Card, cx: f32, cy: f32, pct: Option<u8>, charging: bool, k: f32) {
    let style = if cfg!(test) {
        0
    } else {
        let raw = crate::auralsle_ai_status::config::get().battery_style.min(4);
        if raw == 3 { 0 } else { raw }
    };
    battery_styled(c, cx, cy, pct, charging, k, style);
}

pub fn battery_styled(c: &Card, cx: f32, cy: f32, pct: Option<u8>, charging: bool, k: f32, style: u8) {
    let level = pct.unwrap_or(100) as f32 / 100.0;
    let num = pct.unwrap_or(100);
    let col = if charging {
        theme::CHARGE
    } else if level < 0.2 {
        theme::RED
    } else {
        Color32::from_rgb(220, 220, 224)
    };

    match style {
        // 样式 1：iOS 横向胶囊电池（圆角电池仓 + 右侧正极触点 + 内部比例液位 + 居中数字）
        1 => {
            let bw = 20.0 * k;
            let bh = 11.2 * k;
            let bx = cx - bw * 0.5 - 1.0 * k;
            let by = cy - bh * 0.5;
            c.stroke(bx, by, bw, bh, 3.4 * k, 1.35 * k, alpha(col, 0.82));
            c.fill(bx + bw + 0.9 * k, cy - 2.3 * k, 1.8 * k, 4.6 * k, 0.9 * k, alpha(col, 0.78));
            let inner_w = (bw - 3.6 * k) * level.clamp(0.06, 1.0);
            c.fill(bx + 1.8 * k, by + 1.8 * k, inner_w, bh - 3.6 * k, 2.0 * k, alpha(col, 0.35));
            let sz = if num >= 100 { 5.2 * k } else { 6.2 * k };
            c.text(bx + bw * 0.5, cy + 2.2 * k, &format!("{num}"), sz, W::Bold, Color32::WHITE, H::Center);
        }
        // 样式 2：极简立式能量柱（顶部电池帽 + 竖向4格能量阶梯 + 数字角标）
        2 => {
            let bw = 11.4 * k;
            let bh = 16.4 * k;
            let bx = cx - bw * 0.5;
            let by = cy - bh * 0.5 + 0.8 * k;
            c.fill(cx - 2.6 * k, by - 2.1 * k, 5.2 * k, 1.8 * k, 0.8 * k, alpha(col, 0.85));
            c.stroke(bx, by, bw, bh, 2.8 * k, 1.3 * k, alpha(col, 0.85));
            let fill_h = (bh - 3.6 * k) * level.clamp(0.06, 1.0);
            c.fill(
                bx + 1.8 * k,
                by + bh - 1.8 * k - fill_h,
                bw - 3.6 * k,
                fill_h,
                1.5 * k,
                alpha(col, 0.42),
            );
            let sz = if num >= 100 { 4.8 * k } else { 5.8 * k };
            c.text(cx, cy + 2.6 * k, &format!("{num}"), sz, W::Bold, Color32::WHITE, H::Center);
        }
        // 样式 4：闪电护盾徽章（六角能量晶盾 + 渐变底衬 + 醒目百分比）
        4 => {
            let r = 9.2 * k;
            let mut hex = Vec::with_capacity(6);
            for i in 0..6 {
                let a = -FRAC_PI_2 + i as f32 * TAU / 6.0;
                hex.push((cx + r * a.cos(), cy + r * a.sin()));
            }
            c.poly(&hex, alpha(col, 0.20));
            let mut closed = hex.clone();
            closed.push(hex[0]);
            c.path(&closed, 1.6 * k, col);
            let sz = if num >= 100 { 5.2 * k } else { 6.3 * k };
            c.text(cx, cy + 2.3 * k, &format!("{num}"), sz, W::Bold, Color32::WHITE, H::Center);
        }
        // 样式 0（默认）：经典圆环
        _ => {
            let r = 8.2 * k;
            let w = 2.6 * k;
            c.ring(cx, cy, r, w, alpha(col, 0.22));
            let a0 = -FRAC_PI_2;
            if level >= 0.999 {
                c.ring(cx, cy, r, w, col);
            } else {
                c.arc(cx, cy, r, a0, a0 + TAU * level.max(0.02), w, col);
            }
            if pct.is_none() {
                let s = k;
                c.poly(&[(cx + 1.6 * s, cy - 5.0 * s), (cx - 3.2 * s, cy + 0.9 * s), (cx + 0.3 * s, cy + 0.9 * s)], col);
                c.poly(&[(cx - 0.3 * s, cy - 0.9 * s), (cx + 3.2 * s, cy - 0.9 * s), (cx - 1.6 * s, cy + 5.0 * s)], col);
            } else {
                let level = pct.unwrap_or(0);
                let size = if level >= 100 { 5.4 * k } else { 6.6 * k };
                c.text(cx, cy + 2.4 * k, &format!("{level}"), size, W::Bold, col, H::Center);
            }
        }
    }
}

/// 播放 ↔ 暂停形变：`t` = 0 播放三角，1 暂停双竖条。
pub fn play_pause(c: &Card, cx: f32, cy: f32, size: f32, t: f32, color: Color32) {
    let (w, h) = (size * 0.86, size);
    let bw = w * 0.34;
    let l = |a: (f32, f32), b: (f32, f32)| (cx + a.0 + (b.0 - a.0) * t, cy + a.1 + (b.1 - a.1) * t);
    // 三角拆成左梯形 + 右三角，与两根竖条一一对应插值
    let dx = w * 0.08 * (1.0 - t); // 三角视觉重心右移
    if t==0.0 {
        // 静止播放态画完整三角形，公共边不能被两块图形分别羽化。
        c.poly(&[(cx-w/2.0+dx,cy-h/2.0),(cx+w/2.0+dx,cy),(cx-w/2.0+dx,cy+h/2.0)],color);
        return;
    }
    let left = [
        l((-w / 2.0 + dx, -h / 2.0), (-w / 2.0, -h / 2.0)),
        l((dx, -h / 4.0), (-w / 2.0 + bw, -h / 2.0)),
        l((dx, h / 4.0), (-w / 2.0 + bw, h / 2.0)),
        l((-w / 2.0 + dx, h / 2.0), (-w / 2.0, h / 2.0)),
    ];
    let right = [
        l((dx, -h / 4.0), (w / 2.0 - bw, -h / 2.0)),
        l((w / 2.0 + dx, -0.01), (w / 2.0, -h / 2.0)),
        l((w / 2.0 + dx, 0.01), (w / 2.0, h / 2.0)),
        l((dx, h / 4.0), (w / 2.0 - bw, h / 2.0)),
    ];
    c.poly(&left, color);
    c.poly(&right, color);
}

pub fn skip(c: &Card, cx: f32, cy: f32, dir: f32, color: Color32) {
    for k in [-1.0f32, 1.0] {
        let x = cx + k * 4.3;
        c.poly(&[(x - dir * 4.6, cy - 6.0), (x + dir * 4.6, cy), (x - dir * 4.6, cy + 6.0)], color);
    }
}

pub fn playback_bars(c:&Card,cx:f32,cy:f32,time:f64,playing:bool,color:Color32) {
    for i in 0..5 {
        let phase=if playing {time as f32*(5.0+i as f32*0.7)}else{0.0}+i as f32*1.6;
        let height=if playing {3.5+(phase.sin()*0.5+0.5)*8.0}else{3.5};
        c.fill(cx-7.8+i as f32*3.9,cy-height/2.0,1.9,height,0.95,color);
    }
}

pub fn speaker(c:&Card,cx:f32,cy:f32,muted:bool,color:Color32) {
    c.fill(cx-7.0,cy-2.8,4.0,5.6,0.8,color);
    c.poly(&[(cx-4.0,cy-2.8),(cx+0.5,cy-6.0),(cx+0.5,cy+6.0),(cx-4.0,cy+2.8)],color);
    if muted {
        c.seg((cx+4.0,cy-2.7),(cx+9.0,cy+2.7),1.4,color);
        c.seg((cx+4.0,cy+2.7),(cx+9.0,cy-2.7),1.4,color);
    } else {
        c.arc(cx-0.8,cy,5.4,-0.7,0.7,1.4,color);
        c.arc(cx-0.8,cy,8.5,-0.7,0.7,1.4,alpha(color,0.6));
    }
}

pub fn note(c: &Card, cx: f32, cy: f32, size: f32, color: Color32) {
    let s = size;
    c.circle(cx - s * 0.24, cy + s * 0.28, s * 0.14, color);
    c.circle(cx + s * 0.26, cy + s * 0.18, s * 0.14, color);
    c.seg((cx - s * 0.11, cy + s * 0.28), (cx - s * 0.11, cy - s * 0.30), 1.6, color);
    c.seg((cx + s * 0.39, cy + s * 0.18), (cx + s * 0.39, cy - s * 0.42), 1.6, color);
    c.poly(&[(cx - s * 0.11 - 0.8, cy - s * 0.30), (cx + s * 0.39 + 0.8, cy - s * 0.42), (cx + s * 0.39 + 0.8, cy - s * 0.30), (cx - s * 0.11 - 0.8, cy - s * 0.18)], color);
}

pub fn stopwatch(c: &Card, cx: f32, cy: f32, r: f32, hand: f32, color: Color32) {
    c.ring(cx, cy + 2.0, r, 3.0, color);
    c.fill(cx - 6.8, cy - r - 6.0, 13.6, 3.6, 1.6, color);
    c.fill(cx - 1.8, cy - r - 3.0, 3.6, 4.0, 1.0, color);
    let a = -FRAC_PI_2 + hand;
    let k = (r + 2.5, r + 6.0);
    let b = (-FRAC_PI_2 + 0.78f32).sin_cos();
    c.seg((cx + b.1 * k.0, cy + 2.0 + b.0 * k.0), (cx + b.1 * k.1, cy + 2.0 + b.0 * k.1), 3.4, color);
    c.seg((cx, cy + 2.0), (cx + a.cos() * r * 0.62, cy + 2.0 + a.sin() * r * 0.62), 3.0, color);
    c.circle(cx, cy + 2.0, 2.0, color);
}

/// 重置图标：开口圆弧 + 箭头，`spin` 为整体旋转（弧度）。
pub fn reset(c: &Card, cx: f32, cy: f32, spin: f32, color: Color32) {
    let r = 5.6;
    let a0 = -1.1 + spin;
    let a1 = a0 + 5.0;
    c.arc(cx, cy, r, a0, a1, 1.8, color);
    let (s, co) = a0.sin_cos();
    let tip = (cx + co * r, cy + s * r);
    // 箭头沿切线方向（逆时针）
    let t = (s, -co);
    let n = (co, s);
    c.poly(
        &[
            (tip.0 + t.0 * 3.4, tip.1 + t.1 * 3.4),
            (tip.0 + n.0 * 2.8 - t.0 * 0.6, tip.1 + n.1 * 2.8 - t.1 * 0.6),
            (tip.0 - n.0 * 2.8 - t.0 * 0.6, tip.1 - n.1 * 2.8 - t.1 * 0.6),
        ],
        color,
    );
}

pub fn coffee(c: &Card, x: f32, y: f32, color: Color32) {
    c.stroke(x - 4.5, y - 2.0, 7.6, 6.0, 1.8, 1.1, color);
    c.arc(x + 3.4, y + 1.0, 1.8, -FRAC_PI_2, FRAC_PI_2, 1.1, color);
    c.seg((x - 2.0, y - 5.8), (x - 2.0, y - 3.8), 1.0, color);
    c.seg((x + 0.6, y - 6.4), (x + 0.6, y - 3.8), 1.0, color);
}

pub fn target(c: &Card, x: f32, y: f32, color: Color32) {
    c.ring(x, y, 5.0, 1.1, color);
    c.ring(x, y, 2.4, 1.1, color);
    c.seg((x, y), (x + 5.2, y - 5.2), 1.2, color);
    c.poly(&[(x + 5.6, y - 7.4), (x + 7.4, y - 5.6), (x + 4.4, y - 4.4)], color);
}

/// 办公椅（久坐提醒的图标）：侧面的实心转椅——微微后仰的靠背、扶手、坐垫、气压杆、带滚轮的底座。
/// 和水滴一样是物体图标，宽约 24k、高约 30k，(x,y) 为中心。
pub fn chair(c: &Card, x: f32, y: f32, k: f32, color: Color32) {
    let p = |dx: f32, dy: f32| (x + dx * k, y + dy * k);
    let bar = |a: (f32, f32), b: (f32, f32), w: f32| {
        c.seg(p(a.0, a.1), p(b.0, b.1), w * k, color);
        c.circle(p(a.0, a.1).0, p(a.0, a.1).1, w * k * 0.5, color);
        c.circle(p(b.0, b.1).0, p(b.0, b.1).1, w * k * 0.5, color);
    };
    bar((-9.0, -13.0), (-7.0, 0.5), 5.0);        // 靠背
    bar((-7.0, 2.0), (8.5, 2.0), 4.6);           // 坐垫
    bar((-4.0, -4.5), (5.0, -4.5), 2.2);         // 扶手
    bar((3.5, -4.5), (3.5, 0.0), 2.2);           // 扶手支撑
    bar((0.5, 4.0), (0.5, 10.0), 2.6);           // 气压杆
    bar((-9.0, 11.0), (10.0, 11.0), 2.4);        // 底座
    for dx in [-9.0f32, 10.0] {                  // 滚轮
        c.circle(x + dx * k, y + 14.0 * k, 2.0 * k, color);
    }
}

pub fn droplet(c: &Card, cx: f32, cy: f32, size: f32, color: Color32) {
    // 水滴 = 尖顶 + 与两条切线相接的圆底
    let r = size * 0.34;
    let center = (cx, cy + size * 0.5 - r);
    let tip = (cx, cy - size * 0.5);
    let d = center.1 - tip.1;
    let phi = (r / d).clamp(-1.0, 1.0).acos();
    let mut pts = vec![tip];
    let n = 20;
    for i in 0..=n {
        let b = phi + (TAU - 2.0 * phi) * i as f32 / n as f32;
        pts.push((center.0 + r * b.sin(), center.1 - r * b.cos()));
    }
    c.poly(&pts, color);
}

pub(crate) fn bell_swing(elapsed:f64)->f32 {
    if !(0.0..0.95).contains(&elapsed) {return 0.0;}
    let t=elapsed as f32/0.95;
    (t*TAU*2.0).sin()*0.48*(1.0-t).sqrt()
}

pub fn bell(c: &Card, x: f32, y: f32, color: Color32, angle:f32) {
    let mut pts = Vec::new();
    for i in 0..=12 {
        let a = PI + PI * i as f32 / 12.0;
        pts.push((x + 3.4 * a.cos(), y - 0.6 + 3.4 * a.sin()));
    }
    pts.push((x + 3.6, y + 2.4));
    pts.push((x + 4.6, y + 3.2));
    pts.push((x - 4.6, y + 3.2));
    pts.push((x - 3.6, y + 2.4));
    let rotate=|(px,py):(f32,f32)| {
        let (sin,cos)=angle.sin_cos();let dx=px-x;let dy=py-(y-5.0);
        (x+dx*cos-dy*sin,y-5.0+dx*sin+dy*cos)
    };
    c.poly(&pts.into_iter().map(rotate).collect::<Vec<_>>(), color);
    let clapper=rotate((x,y+4.6));
    c.circle(clapper.0,clapper.1,1.2,color);
}

/// 8 齿梯形矢量齿轮：外径 10.6px（半径 5.3），1.35px 等宽描边，与顶栏麦克风/月牙/图钉视觉尺寸完全一致。
pub fn gear(c: &Card, x: f32, y: f32, color: Color32) {
    let teeth = 8usize;
    let r_outer = 5.3_f32;
    let r_inner = 3.95_f32;
    let mut points = Vec::with_capacity(teeth * 4);
    for i in 0..teeth {
        let base = i as f32 * TAU / teeth as f32;
        let step = TAU / teeth as f32;
        // 梯形齿廓：齿根起 -> 齿顶左 -> 齿顶右 -> 齿根落，边缘锐利无锯齿
        let a0 = base + step * 0.14;
        let a1 = base + step * 0.28;
        let a2 = base + step * 0.54;
        let a3 = base + step * 0.68;
        points.push(c.pos(x + r_inner * a0.cos(), y + r_inner * a0.sin()));
        points.push(c.pos(x + r_outer * a1.cos(), y + r_outer * a1.sin()));
        points.push(c.pos(x + r_outer * a2.cos(), y + r_outer * a2.sin()));
        points.push(c.pos(x + r_inner * a3.cos(), y + r_inner * a3.sin()));
    }
    let stroke = Stroke::new(1.35 * c.s, color);
    c.painter.add(egui::Shape::closed_line(points, stroke));
    c.painter.circle_stroke(c.pos(x, y), 1.95 * c.s, stroke);
}

/// 顶栏勿扰月牙：解析双圆交点构造平滑闭合 C 型月牙（高 10.2px），1.35px 等宽描边。
pub fn dnd_moon(c: &Card, cx: f32, cy: f32, color: Color32) {
    let ox = cx + 0.35;
    let oy = cy - 0.18;
    let r_out = 5.1_f32;
    let dx = 2.7_f32;
    let dy = -1.3_f32;
    let r_in = 4.1_f32;
    let d = (dx * dx + dy * dy).sqrt();
    let a = (r_out * r_out - r_in * r_in + d * d) / (2.0 * d);
    let h = (r_out * r_out - a * a).max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let mx = a * ux;
    let my = a * uy;
    let top_x = mx + h * uy;
    let top_y = my - h * ux;
    let bot_x = mx - h * uy;
    let bot_y = my + h * ux;

    let mut pts = Vec::with_capacity(42);
    // 外弧：从上尖角逆时针绕左侧至下尖角
    let out_start = top_y.atan2(top_x);
    let mut out_end = bot_y.atan2(bot_x);
    if out_end > out_start {
        out_end -= TAU;
    }
    let n_out = 24usize;
    for i in 0..=n_out {
        let t = i as f32 / n_out as f32;
        let ang = out_start + (out_end - out_start) * t;
        pts.push(c.pos(ox + r_out * ang.cos(), oy + r_out * ang.sin()));
    }
    // 内弧：从下尖角沿内凹圆回到上尖角
    let in_start = (bot_y - dy).atan2(bot_x - dx);
    let mut in_end = (top_y - dy).atan2(top_x - dx);
    if in_end < in_start {
        in_end += TAU;
    }
    let n_in = 16usize;
    for i in 1..n_in {
        let t = i as f32 / n_in as f32;
        let ang = in_start + (in_end - in_start) * t;
        pts.push(c.pos(ox + dx + r_in * ang.cos(), oy + dy + r_in * ang.sin()));
    }
    c.painter.add(egui::Shape::closed_line(pts, Stroke::new(1.35 * c.s, color)));
}

/// 顶栏麦克风：圆润胶囊头 + 平滑半圆 U 托 + 立柱底座（高 10.4px），1.35px 等宽描边。
pub fn mic_icon(c: &Card, cx: f32, cy: f32, muted: bool, color: Color32, mute_color: Color32) {
    // 光学居中微调：整体上移 0.45px（头顶 cy - 5.45，底座 cy + 4.40），与齿轮/月牙/图钉严格同水平中线
    c.fill(cx - 1.8, cy - 5.45, 3.6, 5.4, 1.8, color);
    let cup_cy = cy - 1.65;
    let cup_r = 3.40_f32;
    let mut cup = [(0.0_f32, 0.0_f32); 13];
    for (i, slot) in cup.iter_mut().enumerate() {
        let ang = std::f32::consts::PI * (i as f32 / 12.0);
        *slot = (cx + cup_r * ang.cos(), cup_cy + cup_r * ang.sin());
    }
    c.path(&cup, 1.35, color);
    c.seg((cx, cup_cy + cup_r), (cx, cy + 4.40), 1.35, color);
    c.seg((cx - 2.25, cy + 4.40), (cx + 2.25, cy + 4.40), 1.35, color);
    if muted {
        c.seg((cx - 4.6, cy + 4.0), (cx + 4.6, cy - 4.4), 1.45, mute_color);
    }
}

pub fn sliders(c: &Card, x: f32, y: f32, color: Color32) {
    for (dy, dx) in [(-2.4f32, -2.0f32), (2.4, 2.2)] {
        c.seg((x - 5.0, y + dy), (x + 5.0, y + dy), 1.1, color);
        c.circle(x + dx, y + dy, 1.9, color);
    }
}

pub fn plus(c: &Card, cx: f32, cy: f32, r: f32, color: Color32, ink: Color32) {
    c.circle(cx, cy, r, color);
    c.seg((cx - r * 0.5, cy), (cx + r * 0.5, cy), 1.3, ink);
    c.seg((cx, cy - r * 0.5), (cx, cy + r * 0.5), 1.3, ink);
}

pub fn pencil(c: &Card, cx: f32, cy: f32, size: f32, color: Color32) {
    let s = size;
    c.poly(&[(cx - s * 0.30, cy + s * 0.14), (cx + s * 0.22, cy - s * 0.38), (cx + s * 0.40, cy - s * 0.20), (cx - s * 0.12, cy + s * 0.32)], color);
    c.poly(&[(cx - s * 0.40, cy + s * 0.42), (cx - s * 0.30, cy + s * 0.14), (cx - s * 0.12, cy + s * 0.32)], color);
}

/// 勾：`t` 0..1 逐笔画出。
pub fn check(c: &Card, cx: f32, cy: f32, s: f32, t: f32, width: f32, color: Color32) {
    let a = (cx - s * 0.45, cy + s * 0.02);
    let b = (cx - s * 0.12, cy + s * 0.34);
    let d = (cx + s * 0.48, cy - s * 0.32);
    let t1 = (t / 0.4).clamp(0.0, 1.0);
    let t2 = ((t - 0.4) / 0.6).clamp(0.0, 1.0);
    if t1 <= 0.0 {
        return;
    }
    let p1 = (a.0 + (b.0 - a.0) * t1, a.1 + (b.1 - a.1) * t1);
    if t2 <= 0.0 {
        c.path(&[a, p1], width, color);
    } else {
        let p2 = (b.0 + (d.0 - b.0) * t2, b.1 + (d.1 - b.1) * t2);
        c.path(&[a, b, p2], width, color);
    }
}

pub fn checklist(c: &Card, cx: f32, cy: f32, size: f32, ink: Color32, plate: Color32) {
    c.fill(cx - size / 2.0, cy - size / 2.0, size, size, size * 0.26, plate);
    for dy in [-0.24f32, 0.0, 0.24] {
        let y = cy + dy * size;
        check(c, cx - size * 0.17, y, size * 0.2, 1.0, 1.6, ink);
        c.seg((cx + size * 0.04, y), (cx + size * 0.28, y), 1.6, ink);
    }
}

/// 下载托盘：向下箭头落进收纳盒。`drop` 为箭头下坠位移（拖入时轻微弹跳）。
pub fn tray(c: &Card, cx: f32, cy: f32, size: f32, drop: f32, color: Color32, shade: Color32) {
    let u = size / 30.0;
    let ay = cy - 13.0 * u + drop * u;
    c.fill(cx - 1.8 * u, ay, 3.6 * u, 8.0 * u, 1.0 * u, color);
    c.poly(&[(cx - 6.0 * u, ay + 6.5 * u), (cx + 6.0 * u, ay + 6.5 * u), (cx, ay + 12.5 * u)], color);
    c.poly(
        &[
            (cx - 10.0 * u, cy + 1.0 * u),
            (cx + 10.0 * u, cy + 1.0 * u),
            (cx + 13.5 * u, cy + 8.5 * u),
            (cx - 13.5 * u, cy + 8.5 * u),
        ],
        shade,
    );
    c.fill(cx - 14.0 * u, cy + 8.0 * u, 28.0 * u, 8.5 * u, 1.8 * u, color);
    let mut notch = Vec::new();
    for i in 0..=16 {
        let a = PI * i as f32 / 16.0;
        notch.push((cx + 4.6 * u * a.cos(), cy + 8.0 * u + 3.6 * u * a.sin()));
    }
    c.poly(&notch, shade);
}

// ---------- 文件图标（取不到系统图标时的矢量版） ----------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Folder,
    Image,
    Pdf,
    Doc,
    Sheet,
    Archive,
    Audio,
    Other,
}

pub fn file_kind(p: &std::path::Path) -> FileKind {
    if p.is_dir() {
        return FileKind::Folder;
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => FileKind::Image,
        "pdf" => FileKind::Pdf,
        "doc" | "docx" | "txt" | "md" | "rtf" => FileKind::Doc,
        "xls" | "xlsx" | "csv" => FileKind::Sheet,
        "zip" | "7z" | "rar" | "tar" | "gz" => FileKind::Archive,
        "mp3" | "flac" | "wav" | "m4a" | "ogg" => FileKind::Audio,
        _ => FileKind::Other,
    }
}

pub fn file_glyph(c: &Card, kind: FileKind, cx: f32, cy: f32, size: f32) {
    let s = size / 36.0;
    if kind == FileKind::Folder {
        let back = Color32::from_rgb(230, 167, 38);
        let front = Color32::from_rgb(255, 202, 74);
        c.fill(cx - 17.0 * s, cy - 12.0 * s, 13.0 * s, 6.0 * s, 2.0 * s, back);
        c.fill(cx - 17.0 * s, cy - 9.5 * s, 34.0 * s, 22.0 * s, 3.0 * s, back);
        c.fill(cx - 17.0 * s, cy - 5.5 * s, 34.0 * s, 19.5 * s, 3.0 * s, front);
        c.fill(cx - 17.0 * s, cy - 5.5 * s, 34.0 * s, 1.2 * s, 0.6 * s, Color32::from_rgba_unmultiplied(255, 240, 200, 120));
        return;
    }
    // 纸张 + 折角
    let (w, h) = (26.0 * s, 33.0 * s);
    let (x0, y0) = (cx - w / 2.0, cy - h / 2.0);
    let fold = 7.5 * s;
    let paper = Color32::from_rgb(246, 246, 248);
    c.poly(&[(x0, y0 + 2.0 * s), (x0 + w - fold, y0), (x0 + w, y0 + fold), (x0 + w, y0 + h), (x0, y0 + h)], paper);
    c.fill(x0, y0, w - fold, h, 2.4 * s, paper);
    c.fill(x0, y0 + fold, w, h - fold, 2.4 * s, paper);
    c.poly(&[(x0 + w - fold, y0), (x0 + w, y0 + fold), (x0 + w - fold, y0 + fold)], Color32::from_rgb(205, 205, 212));
    let accent = match kind {
        FileKind::Image => Color32::from_rgb(64, 156, 255),
        FileKind::Pdf => Color32::from_rgb(235, 64, 52),
        FileKind::Doc => Color32::from_rgb(44, 110, 230),
        FileKind::Sheet => Color32::from_rgb(33, 160, 90),
        FileKind::Archive => Color32::from_rgb(140, 110, 230),
        FileKind::Audio => Color32::from_rgb(255, 69, 120),
        _ => Color32::from_rgb(150, 150, 160),
    };
    match kind {
        FileKind::Image => {
            c.fill(x0 + 4.0 * s, y0 + 11.0 * s, w - 8.0 * s, 15.0 * s, 2.0 * s, Color32::from_rgb(214, 234, 255));
            c.poly(&[(x0 + 5.0 * s, y0 + 25.0 * s), (x0 + 11.0 * s, y0 + 16.5 * s), (x0 + 16.0 * s, y0 + 25.0 * s)], accent);
            c.poly(&[(x0 + 11.0 * s, y0 + 25.0 * s), (x0 + 16.5 * s, y0 + 19.0 * s), (x0 + 21.0 * s, y0 + 25.0 * s)], Color32::from_rgb(40, 120, 220));
            c.circle(x0 + 18.0 * s, y0 + 14.5 * s, 1.8 * s, YELLOW_SOFT);
        }
        FileKind::Pdf | FileKind::Doc | FileKind::Sheet => {
            c.fill(x0 + 3.0 * s, y0 + h - 12.5 * s, 15.0 * s, 8.0 * s, 1.6 * s, accent);
            let tag = match kind {
                FileKind::Pdf => "PDF",
                FileKind::Doc => "DOC",
                _ => "XLS",
            };
            c.text(x0 + 10.5 * s, y0 + h - 6.3 * s, tag, 5.4 * s, W::Bold, Color32::WHITE, H::Center);
            for i in 0..3 {
                let y = y0 + 9.0 * s + i as f32 * 3.6 * s;
                c.fill(x0 + 4.0 * s, y, if i == 2 { 10.0 * s } else { 16.0 * s }, 1.4 * s, 0.7 * s, Color32::from_rgb(200, 200, 208));
            }
        }
        FileKind::Archive => {
            for i in 0..5 {
                let y = y0 + 3.0 * s + i as f32 * 3.2 * s;
                c.fill(cx - 2.2 * s + if i % 2 == 0 { 0.0 } else { 2.2 * s }, y, 2.2 * s, 2.0 * s, 0.4 * s, accent);
            }
            c.fill(cx - 3.0 * s, y0 + 19.0 * s, 6.0 * s, 7.0 * s, 1.6 * s, accent);
        }
        FileKind::Audio => note(c, cx, cy + 2.0 * s, 16.0 * s, accent),
        _ => {
            for i in 0..4 {
                let y = y0 + 10.0 * s + i as f32 * 4.0 * s;
                c.fill(x0 + 4.0 * s, y, 18.0 * s, 1.4 * s, 0.7 * s, Color32::from_rgb(200, 200, 208));
            }
        }
    }
}

const YELLOW_SOFT: Color32 = Color32::from_rgb(255, 214, 92);


// 时段文字弱化，数字保持原有字号与字重。
pub fn clock_width(c:&Card,text:&str,size:f32)->f32 {
    match text.split_once(' ') {
        Some((period,digits))=>c.text_w(period,size*0.72,W::Semibold)+4.0+c.text_w(digits,size,W::Bold),
        None=>c.text_w(text,size,W::Bold),
    }
}
pub fn clock(c:&Card,x:f32,y:f32,text:&str,size:f32) {
    let (digits,x)=if let Some((period,digits))=text.split_once(' ') {
        let numbers=c.galley(digits,size,W::Bold,theme::WHITE);
        let ascent=numbers.rows.first().and_then(|r|r.glyphs.first()).map(|g|g.pos.y).unwrap_or(size*c.s);
        let center=y+(numbers.mesh_bounds.center().y-ascent)/c.s;
        c.centered_text(x,center,period,size*0.72,W::Semibold,theme::WHITE,H::Left);
        (digits,x+c.text_w(period,size*0.72,W::Semibold)+4.0)
    }else{(text,x)};
    c.text(x,y,digits,size,W::Bold,theme::WHITE,H::Left);
}

/// 顶栏图钉由倾斜轮廓转为竖直实心（高 10.4px，闭合折线 1.35px 描边），剪贴板行内图标保持独立。
pub fn hold_pin(c: &Card, cx: f32, cy: f32, active: f32, color: Color32) {
    let (sin, cos) = ((1.0 - active) * 0.55).sin_cos();
    let oy = cy + (1.0 - active) * 0.52;
    let point = |x: f32, y: f32| (cx + x * cos - y * sin, oy + x * sin + y * cos);
    let head = [
        point(-2.3, -4.85),
        point(2.3, -4.85),
        point(1.7, -3.75),
        point(1.7, -0.65),
        point(3.4, 1.35),
        point(-3.4, 1.35),
        point(-1.7, -0.65),
        point(-1.7, -3.75),
    ];
    if active > 0.0 {
        let ink = c.faded(active);
        ink.poly(&[head[0], head[1], head[2], head[7]], color);
        ink.poly(&[head[7], head[2], head[3], head[6]], color);
        ink.poly(&[head[6], head[3], head[4], head[5]], color);
    }
    let outline: Vec<Pos2> = head.iter().map(|&(px, py)| c.pos(px, py)).collect();
    c.painter.add(egui::Shape::closed_line(outline, Stroke::new(1.35 * c.s, color)));
    c.seg(point(0.0, 1.35), point(0.0, 5.05), 1.35, color);
}

/// 图钉：固定的剪贴板条目。
pub fn pin(c: &Card, cx: f32, cy: f32, size: f32, color: Color32) {
    let s = size / 10.0;
    c.fill(cx - 2.4 * s, cy - 5.0 * s, 4.8 * s, 4.2 * s, 1.0 * s, color);
    c.poly(&[(cx - 4.2 * s, cy - 1.2 * s), (cx + 4.2 * s, cy - 1.2 * s), (cx + 2.6 * s, cy + 1.0 * s), (cx - 2.6 * s, cy + 1.0 * s)], color);
    c.seg((cx, cy + 1.0 * s), (cx, cy + 5.2 * s), 1.1, color);
}

/// 剪贴板：空状态插图。
pub fn clipboard_glyph(c: &Card, cx: f32, cy: f32, size: f32, color: Color32, shade: Color32) {
    let u = size / 22.0;
    c.fill(cx - 9.0 * u, cy - 9.0 * u, 18.0 * u, 22.0 * u, 3.0 * u, shade);
    c.stroke(cx - 9.0 * u, cy - 9.0 * u, 18.0 * u, 22.0 * u, 3.0 * u, 1.3, color);
    c.fill(cx - 4.5 * u, cy - 11.5 * u, 9.0 * u, 5.0 * u, 1.6 * u, color);
    for (i, w) in [11.0, 8.0, 10.0].into_iter().enumerate() {
        c.fill(cx - 5.5 * u, cy - 1.5 * u + i as f32 * 4.5 * u, w * u, 1.4 * u, 0.7 * u, color);
    }
}

const CHASE_ROWS: [f32; 23] = [
    -16.0, -11.0, -8.2, -6.2, -4.6, -3.4, -2.4, -1.5, -1.0, -0.65, -0.32, 0.0, 0.32, 0.65, 1.0, 1.5, 2.4, 3.4, 4.6, 6.2,
    8.2, 11.0, 16.0,
];

/// 进度条追光：**一片**解析式彗尾，不是「光带 + 亮珠 + 几层光晕」的叠罗汉。
///
/// 每个顶点直接采样五个连续函数并就地做 source-over 合成：
/// 1. `halo`：沿光带铺开的宽高斯外晕，把光"洇"到轨道上下；
/// 2. `under`：已播放段的底色光，横贯整段、很淡；
/// 3. `band`：贴着中轴的细光带，**在头部收窄**，尾巴那头再张开；
/// 4. `core`：播放头附近的中等亮核；
/// 5. `needle`：压在播放头正上方的一颗极小的近白高光——头部之所以"尖"全靠它。
/// 五者共用同一条横向拖尾曲线，所以从头到尾是一次连续过渡，
/// 没有矩形拼接、没有台阶色带、没有可见的圆环接缝。
///
/// 光**朝后**：亮核在 `head`，尾巴一路向左按 `exp(-(d/tail)^1.35)` 衰减，
/// 头前只有约 3 DIP 的收边（两头一阶导都为 0，接得上，不会顿一下）。
///
/// `hot`：暂停 0.45 / 播放 0.62 / 按住拖动 1.0，只影响亮度与尾巴长度。
pub fn chase(c: &Card, x0: f32, head: f32, y: f32, thick: f32, tint: Color32, hot: f32) {
    let th = thick.max(1.0);
    let hot = hot.clamp(0.0, 1.0);
    let span = head - x0;
    if span < 0.5 {
        return;
    }
    // 拖尾特征长度：播放约 46 DIP，拖动时拉长到 56 DIP（越用力尾巴越长）。
    let tail = 30.0 + 26.0 * hot;
    let sy = th * 0.46; // 细光带半高
    let by = th * 1.15 + 1.4 * hot; // 外晕半径（贴着轨道，不要糊成一片雾）
    let cx = th * 1.1; // 亮核横向尺度
    let cy = th * 0.9; // 亮核纵向尺度
    let nx = th * 0.85; // 尖端高光的横向尺度
    let ny = th * 0.32; // 竖向尺度（压扁 → 收成横向的楔形尖头）
    let ramp = 6.0; // 轨道左端收边（够宽才不会在起点切出一条垂直硬边）
    let lead = 6.0f32; // 头部前方收边（越宽过渡越软）

    // 按屏幕像素宽度过滤细光带，移动时亮度不会集中到单行像素。
    let pixel = 1.0 / (c.s * c.ui.ctx().pixels_per_point()).max(0.1);
    let filter_variance = pixel * pixel / 6.0;
    let filtered = |offset: f32, width: f32| {
        let variance = width * width + filter_variance;
        width / variance.sqrt() * (-offset * offset / variance).exp()
    };

    let a_halo = 0.045 + 0.045 * hot;
    let a_under = 0.26 + 0.10 * hot;
    let a_band = 0.16 + 0.16 * hot;
    let a_core = 0.24 + 0.22 * hot;
    let a_needle = 0.50 + 0.30 * hot;

    let c_halo = mix(tint, Color32::WHITE, 0.34);
    let c_under = mix(tint, Color32::WHITE, 0.46);
    let c_band = mix(tint, Color32::WHITE, 0.66);
    let c_core = mix(tint, Color32::WHITE, 0.90);
    let c_needle = mix(tint, Color32::WHITE, 0.97);

    // 列：尾巴 1 DIP 一列（平滑曲线够用），头部 6 DIP 单独加密到 0.6 DIP，
    // 并且**保证有一列正好落在 head 上**——尖点不被插值削平，头才立得住。
    let n_back = (span / 1.0).ceil().max(2.0) as usize;
    let n_fwd = (lead / 0.6).ceil().max(2.0) as usize;
    let mut xs = Vec::with_capacity(n_back + n_fwd + 1);
    for i in 0..=n_back {
        xs.push(x0 + span * i as f32 / n_back as f32);
    }
    for i in 1..=n_fwd {
        xs.push(head + lead * i as f32 / n_fwd as f32);
    }
    let cols = xs.len();

    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(cols * CHASE_ROWS.len());
    for off in CHASE_ROWS {
        for &x in &xs {
            let d = head - x; // >0 在头后（左），<0 在头前
            // 横向：向后指数拖尾，向前 6 DIP 内平滑收边
            let back = (-(d.max(0.0) / tail).powf(1.35)).exp();
            // 前端收边随 |off| 提前：越靠上下越早收，前端自然成一个尖角，
            // 而不是一条垂直切平的钝口。
            let d_front = d - off.abs();  // 收角 45°：每往后 1 DIP，半宽张 1 DIP
            let fwd = if d_front >= 0.0 {
                1.0
            } else {
                let q = (-d_front / lead).min(1.0);
                // 两端导数为 0 的平滑收边（smoothstep 的补），斜坡均匀，不会出现台阶
                (1.0 - q).powi(2) * (1.0 + 2.0 * q)
            };
            let s = ((x - x0) / ramp).clamp(0.0, 1.0);
            let start = s * s * (3.0 - 2.0 * s);
            let prof = back * fwd * start;
            // 纵向：所有层都在头部收敛成一点（锥形收尖），往尾巴那头再张开
            let t_along = (d.max(0.0) / tail).min(1.0);
            let taper = 0.48 + 0.52 * t_along;
            let taper_halo = 0.40 + 0.60 * t_along;
            let halo = (-(off / (by * taper_halo)).powi(2)).exp();
            let band = filtered(off, sy * taper / 1.2_f32.sqrt());
            let core = (-((d / (cx * (0.6 + 0.4 * t_along))).powi(2) + (off / (cy * (0.5 + 0.5 * t_along))).powi(2)) * 1.4).exp();
            // 尖端：很扁很亮的一道，自己按高斯在头前几 DIP 内收掉，不被 6 DIP 的
            // 前收边切齐——否则会看见一条垂直的刀口
            let needle = (-(d / nx).powi(2) * 1.2).exp() * filtered(off, ny / 1.2_f32.sqrt());

            let mut acc = [0.0f32; 3];
            let mut inv = 1.0f32;
            let mut put = |col: Color32, sa: f32| {
                let sa = sa.clamp(0.0, 1.0);
                if sa <= 0.002 {
                    return;
                }
                acc[0] += col.r() as f32 / 255.0 * sa * inv;
                acc[1] += col.g() as f32 / 255.0 * sa * inv;
                acc[2] += col.b() as f32 / 255.0 * sa * inv;
                inv *= 1.0 - sa;
            };
            put(c_halo, a_halo * prof * halo);
            // 已播放段的底光不跟着尾巴衰减：整段都要看得见「已播放」，
            // 只是越靠近头部越亮——衰减交给上面那几层彗尾。
            put(c_under, a_under * fwd * start * band);
            put(c_band, a_band * prof * band);
            put(c_core, a_core * core * fwd);
            put(c_needle, a_needle * needle);
            let a = 1.0 - inv;
            let inv_a = if a > 1e-4 { 1.0 / a } else { 0.0 };
            let q = |v: f32| (v * inv_a * 255.0).clamp(0.0, 255.0) as u8;
            let col = Color32::from_rgba_unmultiplied(q(acc[0]), q(acc[1]), q(acc[2]), (a * 255.0) as u8);
            mesh.colored_vertex(c.pos(x, y + off), col);
        }
    }
    let stride = cols as u32;
    for j in 0..CHASE_ROWS.len() as u32 - 1 {
        for i in 0..stride - 1 {
            let a = j * stride + i;
            let b = a + 1;
            let d = a + stride;
            let e = d + 1;
            mesh.add_triangle(a, b, e);
            mesh.add_triangle(a, e, d);
        }
    }
    c.painter.add(egui::Shape::mesh(mesh));
}

pub fn trash_can(c: &Card, cx: f32, cy: f32, size: f32, color: Color32) {
    let s = size * 0.5;
    c.seg((cx - s * 0.85, cy - s * 0.45), (cx + s * 0.85, cy - s * 0.45), 1.2, color);
    c.seg((cx - s * 0.35, cy - s * 0.72), (cx + s * 0.35, cy - s * 0.72), 1.1, color);
    c.stroke(cx - s * 0.6, cy - s * 0.45, s * 1.2, s * 1.25, 1.4, 1.1, color);
    c.seg((cx - s * 0.22, cy - s * 0.15), (cx - s * 0.22, cy + s * 0.52), 0.9, color);
    c.seg((cx + s * 0.22, cy - s * 0.15), (cx + s * 0.22, cy + s * 0.52), 0.9, color);
}

/// 底部快捷切换使用适合小尺寸的单色图标。
pub(crate) fn page_shortcut_icon(c: &Card, page: usize, x: f32, y: f32, color: Color32) {
    use crate::app::{BLUETOOTH_PAGE, CALENDAR_PAGE, FOCUS_PAGE, MAIL_PAGE, MUSIC_PAGE, PERFORMANCE_PAGE, QUOTA_PAGE, SHELF_PAGE, TODO_PAGE, WATER_PAGE, WEATHER_PAGE};

    let c = c.shifted(x, y);
    let stroke = 1.15;
    let line = |a, b| c.seg(a, b, stroke, color);
    let path = |points: &[(f32, f32)]| c.path(points, stroke, color);
    let outline = |x, y, w, h| c.stroke(x, y, w, h, 1.0, stroke, color);

    match page {
        MUSIC_PAGE => note(&c, 0.0, 0.0, 12.0, color),
        FOCUS_PAGE => {
            c.ring(0.0, 1.0, 4.6, stroke, color);
            line((-1.8, -5.8), (1.8, -5.8));
            line((0.0, -5.8), (0.0, -3.8));
            path(&[(0.0, -1.5), (0.0, 1.0), (1.7, 2.1)]);
        }
        WATER_PAGE => droplet(&c, 0.0, 0.0, 11.0, color),
        SHELF_PAGE => {
            outline(-5.2, -1.8, 10.4, 6.7);
            outline(-6.0, -5.0, 12.0, 3.2);
            line((-1.4, 0.5), (1.4, 0.5));
        }
        TODO_PAGE => {
            outline(-4.4, -4.8, 8.8, 10.0);
            line((-1.8, -5.4), (1.8, -5.4));
            check(&c, 0.0, 0.2, 4.0, 1.0, stroke, color);
        }
        MAIL_PAGE => {
            outline(-6.0, -4.2, 12.0, 8.4);
            path(&[(-5.6, -3.5), (0.0, 0.8), (5.6, -3.5)]);
        }
        QUOTA_PAGE => path(&[
            (0.0, -5.8), (1.6, -1.6), (5.8, 0.0), (1.6, 1.6),
            (0.0, 5.8), (-1.6, 1.6), (-5.8, 0.0), (-1.6, -1.6), (0.0, -5.8),
        ]),
        CALENDAR_PAGE => {
            outline(-5.2, -4.2, 10.4, 9.7);
            line((-5.2, -1.3), (5.2, -1.3));
            line((-2.5, -5.5), (-2.5, -3.0));
            line((2.5, -5.5), (2.5, -3.0));
            c.circle(-2.1, 1.6, 0.65, color);
            c.circle(0.0, 1.6, 0.65, color);
            c.circle(2.1, 1.6, 0.65, color);
        }
        WEATHER_PAGE => {
            c.ring(0.0, 0.0, 2.8, stroke, color);
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::TAU / 8.0).sin_cos();
                line((cos * 4.4, sin * 4.4), (cos * 6.0, sin * 6.0));
            }
        }
        PERFORMANCE_PAGE => {
            outline(-5.8, -4.6, 11.6, 9.2);
            path(&[(-4.1, 0.5), (-2.2, 0.5), (-1.0, -2.3), (1.0, 2.4), (2.0, 0.2), (4.1, 0.2)]);
        }
        11 => {
            outline(-5.4, -4.8, 6.2, 5.6);
            outline(-0.8, -0.8, 6.2, 5.6);
        }
        12 => {
            outline(-4.4, -4.6, 8.8, 9.8);
            line((-2.0, -5.2), (2.0, -5.2));
            line((-2.2, -0.8), (2.2, -0.8));
            line((-2.2, 1.8), (1.6, 1.8));
        }
        BLUETOOTH_PAGE => {
            path(&[(0.0, -6.0), (4.0, -2.9), (-3.8, 3.2)]);
            path(&[(0.0, -6.0), (0.0, 6.0), (4.0, 2.9), (-3.8, -3.2)]);
        }
        14 => {
            c.ring(0.0, 0.0, 2.5, stroke, color);
            for i in 0..4 {
                let (sin, cos) = ((i as f32 * std::f32::consts::FRAC_PI_2) + std::f32::consts::FRAC_PI_4).sin_cos();
                line((cos * 4.1, sin * 4.1), (cos * 5.7, sin * 5.7));
            }
        }
        crate::app::BATTERY_PAGE => {
            outline(-5.8, -3.5, 10.4, 7.0);
            line((5.2, -1.5), (5.2, 1.5));
            line((-3.2, -1.2), (1.8, -1.2));
            line((-3.2, 1.2), (0.6, 1.2));
        }
        crate::app::DAOZAI_HOUSE_PAGE => {
            path(&[(-5.4, 0.2), (0.0, -5.0), (5.4, 0.2)]);
            path(&[(-3.8, -0.6), (-3.8, 4.8), (3.8, 4.8), (3.8, -0.6)]);
            c.circle(-1.4, 1.6, 0.85, color);
            c.circle(1.4, 1.6, 0.85, color);
        }
        crate::app::TIME_ISLAND_PAGE => {
            c.ring(0.0, -0.5, 4.6, stroke, color);
            line((0.0, -0.5), (0.0, -3.2));
            line((0.0, -0.5), (2.2, 0.7));
            path(&[(-5.0, 5.2), (-2.0, 4.2), (2.0, 5.2), (5.0, 4.2)]);
        }
        crate::app::LAN_SHARE_PAGE => {
            line((-4.8, -2.2), (4.6, -2.2));
            path(&[(2.2, -4.4), (4.6, -2.2), (2.2, 0.0)]);
            line((4.8, 2.2), (-4.6, 2.2));
            path(&[(-2.2, 0.0), (-4.6, 2.2), (-2.2, 4.4)]);
        }
        _ => outline(-5.5, -4.5, 11.0, 9.0),
    }
}
