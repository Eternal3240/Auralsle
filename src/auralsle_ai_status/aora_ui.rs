//! 「吉祥物」设置页 — 完整还原 aora-bot.vercel.app 控制台 UI 布局与交互，并集成初代 `scstc/islo` 吉祥物。
//!
//! 全面支持随窗口大小动态缩放与自适应流式排布（窄窗口不裁切、宽窗口自适应放大舞台与网格）：
//! - 顶部分类标签（持久化切换，带「初代 islo」快速切换与「恢复默认」按钮）
//! - 宽窗三栏主控台 / 窄窗双层自适应主控台（左侧 7 种矢量画风 + 动态大预览舞台 + 8 色调色板与 16 种五官 4×4 网格）
//! - 三区独立配色定制卡片（纯 RGB 不透明色块，宽窗单行、窄窗双层自适应，彻底消除文字重叠与半黑半棋盘格）
//! - 底部 11 种吉祥物形象响应式网格（宽窗 11 列一行，中小窗 6+5 双行均衡排布）+ 表情状态响应式矩阵。

use super::aora_face::{
    self, ArtStyle, BodyShape, FaceStyle, StateCat, PALETTE, PALETTE_NAMES, STATES,
};
use super::config;
use super::islo_face::{self, Face as IsloFace};
use crate::paint::Card;
use eframe::egui;

/// 保留的经典 7 款基础轮廓（初代 islo + 麻薯 + 圆形 + 果冻 + 胶囊 + 云朵 + 煤球）
pub const CURATED_CLASSIC_SHAPES: [usize; 7] = [10, 1, 0, 2, 7, 12, 70];
/// 保留的 5 款灵动元素造型（星星 + 月牙 + 爱心 + 幽灵 + 四叶草）
pub const CURATED_ELEMENT_SHAPES: [usize; 5] = [35, 41, 36, 39, 16];

/// 绘制「吉祥物」设置页完整内容（外观造型 + AI 联动卡片；外部可分拆调用子函数）。
pub fn draw_mascot_settings(ui: &mut egui::Ui) {
    draw_mascot_appearance_tab(ui);
    ui.add_space(6.0);
    draw_mascot_ai_link_card(ui);
}

/// 绘制吉祥物「外观造型」子页（造型模式切换 + 主控台 + 缩放 + 精选造型 + 折叠配色与表情矩阵）。
pub fn draw_mascot_appearance_tab(ui: &mut egui::Ui) {
    let enabled = ui.is_enabled();
    if !enabled {
        ui.multiply_opacity(0.38);
    }
    let dark = ui.visuals().dark_mode;
    // [第 10 批 · 图三未选中底色] 旧版未选中芯片用的是比卡片更暗的 `(38,40,48)`，
    // 读起来像在卡上挖了一排洞，和其余页面的 `bg_ctrl #333` 控件语言不一致。
    // 统一改成「控件底色 + 悬停提亮」：未选中=普通按钮，选中才用强调蓝。
    let card_idle = if dark {
        egui::Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        egui::Color32::from_rgb(0xe9, 0xec, 0xf2)
    };
    let card_hover = if dark {
        egui::Color32::from_rgb(0x3f, 0x3f, 0x46)
    } else {
        egui::Color32::from_rgb(0xdd, 0xe2, 0xeb)
    };
    let text_idle = if dark {
        egui::Color32::from_gray(210)
    } else {
        egui::Color32::from_rgb(51, 51, 51)
    };
    let sub_text = if dark {
        egui::Color32::from_gray(145)
    } else {
        egui::Color32::from_gray(100)
    };

    let cfg = config::get();
    let mut style_idx = (cfg.aora_style as usize).min(ArtStyle::ALL.len() - 1);
    let mut shape_idx = (cfg.aora_shape as usize).min(BodyShape::ALL.len() - 1);
    let mut color_idx = (cfg.aora_color as usize).min(PALETTE.len() - 1);
    let mut face_idx = (cfg.aora_face_style as usize).min(FaceStyle::ALL.len() - 1);
    let mut fixed = cfg.islo_fixed;
    let mut scale = cfg.aora_scale;
    let mut custom_fill_on = cfg.aora_custom_fill_enabled;
    let mut custom_fill_rgb = if cfg.aora_custom_fill_rgb == [0, 0, 0] && !cfg.aora_custom_fill_enabled {
        let p = PALETTE[color_idx];
        [p.r(), p.g(), p.b()]
    } else {
        cfg.aora_custom_fill_rgb
    };
    let mut custom_fill_a = if cfg.face_fill_alpha == 0 { 255 } else { cfg.face_fill_alpha };
    let mut custom_outline_on = cfg.aora_custom_outline_enabled;
    let mut custom_outline_rgb = if cfg.aora_custom_outline_rgb == [0, 0, 0] && !cfg.aora_custom_outline_enabled {
        [56, 189, 248]
    } else {
        cfg.aora_custom_outline_rgb
    };
    let mut custom_outline_a = if cfg.face_stroke_alpha == 0 { 255 } else { cfg.face_stroke_alpha };
    let mut custom_ink_on = cfg.aora_custom_ink_enabled;
    let mut custom_ink_rgb = if cfg.aora_custom_ink_rgb == [0, 0, 0] && !cfg.aora_custom_ink_enabled {
        [248, 250, 252]
    } else {
        cfg.aora_custom_ink_rgb
    };
    let mut custom_ink_a = if cfg.aora_custom_ink_alpha == 0 { 255 } else { cfg.aora_custom_ink_alpha };
    let mut changed = false;
    let mut reset_clawd_fixed = false;

    // 60fps 平滑预览重绘（仅在设置窗激活/指针悬停或 AI 演示开启时请求，避免后台空转）
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs_f64() % 86400.0) as f32)
        .unwrap_or_else(|_| ui.input(|i| i.time) as f32);
    if enabled
        && (ui.ctx().input(|i| i.focused || i.pointer.has_pointer())
            || aora_face::ai_mascot_demo_active())
    {
        let fast_ms = if cfg.fps_120 { 8 } else { 16 };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
    }

    // ── 持久化状态分类与预览表情索引 ──
    let cat_id = egui::Id::new("aora_selected_cat_v2");
    let prev_id = egui::Id::new("aora_preview_state_v2");

    let default_cat_idx = if fixed > 0 && (fixed as usize) <= STATES.len() {
        STATES[(fixed - 1) as usize].cat as usize
    } else {
        0
    };
    let mut selected_cat_idx: usize = ui
        .data(|d| d.get_temp::<usize>(cat_id))
        .unwrap_or(default_cat_idx)
        .min(3);
    let selected_cat = StateCat::ALL[selected_cat_idx];

    let default_preview: usize = if fixed > 0 && (fixed as usize) <= STATES.len() {
        (fixed - 1) as usize
    } else {
        STATES
            .iter()
            .position(|s| s.cat == selected_cat)
            .unwrap_or(0)
    };
    let mut preview_state: usize = ui
        .data(|d| d.get_temp::<usize>(prev_id))
        .unwrap_or(default_preview)
        .min(STATES.len() - 1);
    if STATES[preview_state].cat != selected_cat {
        preview_state = STATES
            .iter()
            .position(|s| s.cat == selected_cat)
            .unwrap_or(0);
    }

    // ════════════════════════════════════════════════════════════════════════
    // 卡片 1：角色预览主控台 + 画风/颜色/16五官 + 配色定制（统一包裹在 settings_card 中，彻底对齐左右边距）
    // ════════════════════════════════════════════════════════════════════════
    crate::extras::settings_card(ui, |ui| {
        let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
        ui.set_width(avail_w);
        ui.set_max_width(avail_w);

        // 1) 顶部：状态分类标签（静息 6 / 处理中 19 / 情绪 16 / 提示 3）+ 恢复默认
        let gap_top = 4.0_f32;
        if avail_w >= 370.0 {
            let reset_w = (avail_w * 0.17).clamp(58.0, 84.0);
            let tab_btn_w = ((avail_w - reset_w - gap_top * 4.0) / 4.0).max(40.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap_top, 4.0);
                for (ci, cat) in StateCat::ALL.iter().enumerate() {
                    let count = STATES.iter().filter(|s| s.cat == *cat).count();
                    let label = format!("{} {}", cat.label_zh(), count);
                    let selected = selected_cat_idx == ci;
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(tab_btn_w, 28.0),
                        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                    );
                    if resp.clicked() {
                        selected_cat_idx = ci;
                        if let Some(first) = STATES.iter().position(|s| s.cat == *cat) {
                            preview_state = first;
                        }
                    }
                    let fill = if selected {
                        egui::Color32::from_rgb(10, 132, 255)
                    } else if resp.hovered() {
                        card_hover
                    } else {
                        card_idle
                    };
                    ui.painter().rect_filled(rect, 7.0, fill);
                    let fsz = if tab_btn_w < 62.0 { 10.2 } else { 11.2 };
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::locale::tx(&label),
                        egui::FontId::proportional(fsz),
                        if selected { egui::Color32::WHITE } else { text_idle },
                    );
                }

                let (reset_rect, reset_resp) = ui.allocate_exact_size(
                    egui::vec2(reset_w, 28.0),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if reset_resp.clicked() {
                    style_idx = 0;
                    shape_idx = 72; // 默认 Claude 像素螃蟹
                    color_idx = 0;
                    face_idx = 0;  // 萌脸
                    scale = 100;
                    fixed = 0;
                    reset_clawd_fixed = true;
                    custom_fill_on = false;
                    custom_outline_on = false;
                    custom_ink_on = false;
                    selected_cat_idx = 0;
                    preview_state = 0;
                    changed = true;
                }
                ui.painter().rect_filled(
                    reset_rect,
                    7.0,
                    if reset_resp.hovered() { card_hover } else { card_idle },
                );
                ui.painter().text(
                    reset_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::locale::tx("恢复默认"),
                    egui::FontId::proportional(if reset_w < 60.0 { 9.8 } else { 10.8 }),
                    text_idle,
                );
            });
        } else {
            let tab_btn_w = ((avail_w - gap_top * 3.0) / 4.0).max(40.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap_top, 4.0);
                for (ci, cat) in StateCat::ALL.iter().enumerate() {
                    let count = STATES.iter().filter(|s| s.cat == *cat).count();
                    let label = format!("{} {}", cat.label_zh(), count);
                    let selected = selected_cat_idx == ci;
                    let (rect, resp) = ui.allocate_exact_size(
                        egui::vec2(tab_btn_w, 26.0),
                        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                    );
                    if resp.clicked() {
                        selected_cat_idx = ci;
                        if let Some(first) = STATES.iter().position(|s| s.cat == *cat) {
                            preview_state = first;
                        }
                    }
                    let fill = if selected {
                        egui::Color32::from_rgb(10, 132, 255)
                    } else if resp.hovered() {
                        card_hover
                    } else {
                        card_idle
                    };
                    ui.painter().rect_filled(rect, 7.0, fill);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::locale::tx(&label),
                        egui::FontId::proportional(9.8),
                        if selected { egui::Color32::WHITE } else { text_idle },
                    );
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (reset_rect, reset_resp) = ui.allocate_exact_size(
                        egui::vec2(72.0, 24.0),
                        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                    );
                    if reset_resp.clicked() {
                        style_idx = 0;
                        shape_idx = 72;
                        color_idx = 0;
                        face_idx = 0;
                        scale = 100;
                        fixed = 0;
                        reset_clawd_fixed = true;
                        custom_fill_on = false;
                        custom_outline_on = false;
                        custom_ink_on = false;
                        selected_cat_idx = 0;
                        preview_state = 0;
                        changed = true;
                    }
                    ui.painter().rect_filled(
                        reset_rect,
                        6.0,
                        if reset_resp.hovered() { card_hover } else { card_idle },
                    );
                    ui.painter().text(
                        reset_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::locale::tx("恢复默认"),
                        egui::FontId::proportional(10.2),
                        text_idle,
                    );
                });
            });
        }

        ui.data_mut(|d| {
            d.insert_temp(cat_id, selected_cat_idx);
            d.insert_temp(prev_id, preview_state);
        });

        ui.add_space(6.0);

        // 渲染预览舞台闭包（供宽窗三栏与窄窗双层复用）
        /// 预览舞台用的是"选择快照"：闭包不持有可变借用，
        /// 才能与调色板/五官网格在同一 UI 内并用（原代码三闭包互借冲突）。
        #[derive(Clone, Copy)]
        struct StageLook {
            color_idx: usize,
            style_idx: usize,
            shape_idx: usize,
            face_idx: usize,
            custom_fill_on: bool,
            custom_fill_rgb: [u8; 3],
        }

        let draw_stage_box = |ui: &mut egui::Ui, stage_w: f32, stage_h: f32, look: StageLook| {
            let preview_size = egui::vec2(stage_w, stage_h);
            let (rect, _) = ui.allocate_exact_size(preview_size, egui::Sense::hover());
            let body_color = if look.custom_fill_on {
                egui::Color32::from_rgba_unmultiplied(
                    look.custom_fill_rgb[0],
                    look.custom_fill_rgb[1],
                    look.custom_fill_rgb[2],
                    custom_fill_a,
                )
            } else {
                PALETTE[look.color_idx]
            };
            let outline_override = custom_outline_on.then(|| {
                egui::Color32::from_rgba_unmultiplied(
                    custom_outline_rgb[0],
                    custom_outline_rgb[1],
                    custom_outline_rgb[2],
                    custom_outline_a,
                )
            });
            let art_style = ArtStyle::ALL[look.style_idx];
            let body_shape = BodyShape::ALL[look.shape_idx];
            let face_style = FaceStyle::ALL[look.face_idx];

            ui.painter()
                .rect_filled(rect, 14.0, egui::Color32::from_rgb(32, 32, 32));
            ui.painter().rect_stroke(
                rect,
                14.0,
                egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(26)),
                egui::StrokeKind::Inside,
            );

            let card = Card::new(ui, rect.min, rect);
            let cx = preview_size.x * 0.5;
            let bob = (now * 2.1).sin() * 1.6;
            let cy = preview_size.y * 0.44 + bob;

            let halo_col = if body_shape == BodyShape::Islo && look.color_idx <= 1 {
                egui::Color32::from_rgba_unmultiplied(120, 175, 255, 38)
            } else if body_shape.is_ai_agent() {
                aora_face::ai_agent_preview_meta(body_shape).0
            } else {
                let [br, bg_c, bb, _] = body_color.to_srgba_unmultiplied();
                egui::Color32::from_rgba_unmultiplied(br, bg_c, bb, 40)
            };
            card.glow(cx, cy, (stage_w.min(stage_h) * 0.36).clamp(44.0, 92.0), halo_col);

            let k = (scale as f32 / 100.0).clamp(0.7, 1.4);
            let scale_fit = (stage_w.min(stage_h * 1.05) / 180.0).clamp(0.70, 1.45);
            if body_shape == BodyShape::Islo {
                let islo_f = if fixed > 0 && fixed <= 20 {
                    IsloFace::from_index(fixed as usize - 1)
                } else {
                    aora_face::aora_idx_to_islo_face(preview_state, "Awake")
                };
                let islo_ink = if look.color_idx <= 1 {
                    egui::Color32::WHITE
                } else {
                    body_color
                };
                islo_face::draw_custom(&card, cx, cy, 2.35 * k * scale_fit, islo_f, now, [0.0, 0.0], islo_ink);

                let title = format!("「{}」 · {}", crate::locale::tx(islo_f.label()), crate::locale::tx("初代 islo"));
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 25.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let meta = format!(
                    "{} · {} · {}",
                    crate::locale::tx("初代胶囊眼形象"),
                    crate::locale::tx(if look.color_idx <= 1 { "经典纯白" } else { PALETTE_NAMES[look.color_idx] }),
                    crate::locale::tx("20 种经典表情")
                );
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 10.5),
                    egui::Align2::CENTER_CENTER,
                    meta,
                    egui::FontId::proportional(9.2),
                    egui::Color32::from_gray(155),
                );
            } else if body_shape.is_ai_agent() {
                let stage_state = if aora_face::ai_mascot_demo_active() {
                    aora_face::active_ai_mascot_state(now as f64, &cfg).unwrap_or(preview_state)
                } else {
                    preview_state
                };
                let mood = aora_face::aora_idx_to_clawd_mood(stage_state, "Awake");
                let radius = 42.0 * k * scale_fit;
                let col = aora_face::resolve_ai_agent_color(body_shape, body_color, 0, false);
                aora_face::draw_ai_agent_mascot(&card, cx, cy, radius, body_shape, mood, now, [0.0, 0.0], col, None, true);
                let (_, default_col_name, sub_tag) = aora_face::ai_agent_preview_meta(body_shape);

                let st = &STATES[stage_state];
                let title = format!("「{}」 · {}", crate::locale::tx(st.label_zh), crate::locale::tx(body_shape.label_zh()));
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 25.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let meta = format!(
                    "{} · {} · {}",
                    crate::locale::tx(mood.label_zh()),
                    crate::locale::tx(default_col_name),
                    crate::locale::tx(sub_tag)
                );
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 10.5),
                    egui::Align2::CENTER_CENTER,
                    meta,
                    egui::FontId::proportional(9.2),
                    egui::Color32::from_gray(155),
                );
            } else {
                let stage_state = if aora_face::ai_mascot_demo_active() {
                    aora_face::active_ai_mascot_state(now as f64, &cfg).unwrap_or(preview_state)
                } else {
                    preview_state
                };
                let (norm_k, norm_dy) = aora_face::shape_visual_norm(body_shape);
                let base_radius = 42.0 * k * scale_fit;
                let radius = base_radius * norm_k;
                let cy = cy + norm_dy * base_radius;
                aora_face::draw_shape_dual(&card, cx, cy, radius, body_shape, body_color, outline_override, art_style);
                let ink = if custom_ink_on {
                    egui::Color32::from_rgba_unmultiplied(
                        custom_ink_rgb[0],
                        custom_ink_rgb[1],
                        custom_ink_rgb[2],
                        custom_ink_a,
                    )
                } else {
                    aora_face::resolve_mascot_ink(body_color, outline_override, art_style, &cfg)
                };
                let ([fx, fy], eye_fit) = if matches!(art_style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
                    ([0.0, 0.0], 1.0)
                } else {
                    aora_face::shape_face_fit(body_shape)
                };
                aora_face::draw_face_in_style(
                    &card,
                    cx + fx * radius,
                    cy + fy * radius,
                    1.98 * k * scale_fit * norm_k * eye_fit,
                    stage_state,
                    ink,
                    face_style,
                    art_style,
                    now,
                );

                let st = &STATES[stage_state];
                let title = format!("「{}」 · {}", crate::locale::tx(st.label_zh), st.id);
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 25.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let meta = format!(
                    "{} · {} · {} · {}",
                    crate::locale::tx(art_style.label_zh()),
                    crate::locale::tx(body_shape.label_zh()),
                    crate::locale::tx(PALETTE_NAMES[look.color_idx]),
                    crate::locale::tx(face_style.label_zh())
                );
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 10.5),
                    egui::Align2::CENTER_CENTER,
                    meta,
                    egui::FontId::proportional(9.2),
                    egui::Color32::from_gray(155),
                );
            }
        };

        // 渲染指定矩形区域内的 8 色调色板 + 16 种五官 4×4 网格（基于精确坐标布局，零累积误差，顶底与左列/舞台 100% 严丝合缝）
        let draw_palette_and_faces_in_rect = |ui: &mut egui::Ui,
                                              col_rect: egui::Rect,
                                              swatch_h: f32,
                                              cell_h: f32,
                                              color_idx: &mut usize,
                                              custom_fill_on: &mut bool,
                                              custom_fill_rgb: &mut [u8; 3],
                                              face_idx: &mut usize,
                                              shape_idx: &mut usize,
                                              changed: &mut bool| {
            let panel_w = col_rect.width();
            let top_y = col_rect.top();
            let lbl1_r = egui::Rect::from_min_size(egui::pos2(col_rect.left(), top_y), egui::vec2(panel_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl1_r.left(), lbl1_r.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} · {}", crate::locale::tx("颜色"), crate::locale::tx(PALETTE_NAMES[*color_idx])),
                egui::FontId::proportional(10.5),
                sub_text,
            );

            let swatch_gap = 4.0_f32;
            let swatch_w = ((panel_w - swatch_gap * 7.0) / 8.0).max(12.0);
            let swatch_y = top_y + 20.0;
            for (i, color) in PALETTE.iter().enumerate() {
                let selected = i == *color_idx;
                let sx = col_rect.left() + i as f32 * (swatch_w + swatch_gap);
                let rect = egui::Rect::from_min_size(egui::pos2(sx, swatch_y), egui::vec2(swatch_w, swatch_h));
                let resp = ui.interact(
                    rect,
                    ui.id().with(("aora_swatch", i)),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if resp.clicked() {
                    *color_idx = i;
                    *custom_fill_on = false;
                    *custom_fill_rgb = [color.r(), color.g(), color.b()];
                    *changed = true;
                }
                let draw_r = if selected { rect } else { rect.shrink(1.0) };
                ui.painter().rect_filled(draw_r, 5.0, *color);
                ui.painter().rect_stroke(
                    draw_r,
                    5.0,
                    egui::Stroke::new(
                        if selected { 2.0 } else { 1.0_f32 },
                        if selected {
                            egui::Color32::from_rgb(10, 132, 255)
                        } else {
                            egui::Color32::from_white_alpha(55)
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
            }

            let lbl2_y = swatch_y + swatch_h + 6.0;
            let lbl2_r = egui::Rect::from_min_size(egui::pos2(col_rect.left(), lbl2_y), egui::vec2(panel_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl2_r.left(), lbl2_r.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} · {} ({})", crate::locale::tx("脸型"), crate::locale::tx(FaceStyle::ALL[*face_idx].label_zh()), FaceStyle::ALL[*face_idx].id()),
                egui::FontId::proportional(10.5),
                sub_text,
            );

            let cell_gap = 4.0_f32;
            let cell_w = ((panel_w - cell_gap * 3.0) / 4.0).max(24.0);
            let grid_top = lbl2_y + 20.0;
            for row in 0..4 {
                let ry = grid_top + row as f32 * (cell_h + cell_gap);
                let row_bottom = if row == 3 {
                    col_rect.bottom()
                } else {
                    ry + cell_h
                };
                let actual_h = (row_bottom - ry).max(20.0);
                for col in 0..4 {
                    let idx = row * 4 + col;
                    let fstyle = FaceStyle::ALL[idx];
                    let selected = idx == *face_idx && *shape_idx != 10;
                    let cx = col_rect.left() + col as f32 * (cell_w + cell_gap);
                    let rect = egui::Rect::from_min_size(egui::pos2(cx, ry), egui::vec2(cell_w, actual_h));
                    let resp = ui.interact(
                        rect,
                        ui.id().with(("aora_face_cell", idx)),
                        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                    );
                    if resp.clicked() {
                        *face_idx = idx;
                        if *shape_idx == 10 {
                            *shape_idx = 1;
                        }
                        *changed = true;
                    }
                    let fill = if selected {
                        egui::Color32::from_rgb(10, 132, 255)
                    } else if resp.hovered() {
                        card_hover
                    } else {
                        card_idle
                    };
                    ui.painter().rect_filled(rect, 6.0, fill);
                    let fcard = Card::new(ui, rect.min, rect);
                    let face_ink = if selected || dark {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_rgb(51, 51, 51)
                    };
                    aora_face::draw_face_styled(
                        &fcard,
                        cell_w * 0.5,
                        actual_h * 0.38,
                        (actual_h / 54.0).clamp(0.52, 0.76),
                        0,
                        face_ink,
                        fstyle,
                        0.0,
                    );
                    ui.painter().text(
                        egui::pos2(rect.center().x, rect.bottom() - 6.5),
                        egui::Align2::CENTER_CENTER,
                        crate::locale::tx(fstyle.label_zh()),
                        egui::FontId::proportional(8.8),
                        if selected { egui::Color32::WHITE } else { text_idle },
                    );
                }
            }
        };

        // 2) 造型模式分段切换（AI 专属固定形象 vs Aora 自由定制），无效选项在 AI 模式下自动收起不干扰
        let last_aora_id = egui::Id::new("aora_last_custom_shape_v1");
        let last_ai_id = egui::Id::new("aora_last_ai_shape_v1");
        let mut last_aora = ui.ctx().data(|d| d.get_temp::<usize>(last_aora_id)).unwrap_or(10).min(71);
        let mut last_ai = ui.ctx().data(|d| d.get_temp::<usize>(last_ai_id)).unwrap_or(72).clamp(72, BodyShape::ALL.len() - 1);
        if shape_idx < 72 && last_aora != shape_idx {
            last_aora = shape_idx;
            ui.ctx().data_mut(|d| d.insert_temp(last_aora_id, last_aora));
        } else if shape_idx >= 72 && last_ai != shape_idx {
            last_ai = shape_idx;
            ui.ctx().data_mut(|d| d.insert_temp(last_ai_id, last_ai));
        }
        let is_ai_mode = shape_idx >= 72;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            ui.label(egui::RichText::new(crate::locale::tx("造型模式")).size(10.8).strong().color(sub_text));
            for (ai_tab, lbl) in [
                (true, "AI 专属（固定形象）"),
                (false, "自由定制（Aora 岛仔）"),
            ] {
                let on = is_ai_mode == ai_tab;
                let btn = egui::Button::new(
                    egui::RichText::new(crate::locale::tx(lbl))
                        .size(10.5)
                        .color(if on { egui::Color32::WHITE } else { text_idle }),
                )
                .fill(if on { egui::Color32::from_rgb(10, 132, 255) } else { card_idle })
                .corner_radius(egui::CornerRadius::same(6))
                .min_size(egui::vec2(0.0, 24.0));
                if ui.add_enabled(enabled, btn).clicked() && !on {
                    shape_idx = if ai_tab { last_ai } else { last_aora };
                    changed = true;
                }
            }
            if is_ai_mode {
                ui.label(
                    egui::RichText::new(crate::locale::tx("已隐藏仅对自由定制生效的 21 种画风与 16 种五官选项"))
                        .size(9.8)
                        .color(sub_text),
                );
            }
        });
        ui.add_space(6.0);

        // 2.1) 主控台：AI 专属模式展示大图舞台 + 品牌说明卡；自由定制模式保留完整三栏/双层画风五官控制台
        let style_cols = 3usize;
        let style_rows = (ArtStyle::ALL.len() + style_cols - 1) / style_cols;
        if is_ai_mode {
            let body_h = 188.0_f32;
            let stage_w = if avail_w >= 460.0 {
                (avail_w * 0.44).clamp(180.0, 280.0)
            } else {
                avail_w
            };
            let stage_look = StageLook {
                color_idx,
                style_idx,
                shape_idx,
                face_idx,
                custom_fill_on,
                custom_fill_rgb,
            };
            let mut draw_ai_info_card = |ui: &mut egui::Ui, info_w: f32, info_h: f32| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(info_w, info_h), egui::Sense::hover());
                ui.painter().rect_filled(rect, 12.0, card_idle);
                let inner = rect.shrink2(egui::vec2(14.0, 12.0));
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(inner)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        let cur_shape = BodyShape::ALL[shape_idx];
                        let (sig_col, sig_name, sub_tag) = aora_face::ai_agent_preview_meta(cur_shape);
                        ui.horizontal(|ui| {
                            let (dot_r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 5.5, sig_col);
                            ui.label(
                                egui::RichText::new(crate::locale::tx(cur_shape.label_zh()))
                                    .size(14.0)
                                    .strong()
                                    .color(if dark { egui::Color32::WHITE } else { text_idle }),
                            );
                            ui.label(
                                egui::RichText::new(format!("· {}", crate::locale::tx(sub_tag)))
                                    .size(10.5)
                                    .color(sub_text),
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx(&format!(
                                "固定品牌风格 · 配色：{sig_name}。保留独立像素/矢量轮廓并实时演绎 44 种动态表情。"
                            )))
                            .size(10.6)
                            .color(sub_text),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx("推荐协同预设"))
                                .size(10.4)
                                .strong()
                                .color(text_idle),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            for (p_idx, p_lbl) in [
                                (72usize, "Claude 像素螃蟹 (默认)"),
                                (95usize, "Ollama 小羊驼"),
                                (10usize, "初代 islo"),
                            ] {
                                let on = shape_idx == p_idx;
                                let b = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(p_lbl))
                                        .size(10.2)
                                        .color(if on { egui::Color32::WHITE } else { text_idle }),
                                )
                                .fill(if on { egui::Color32::from_rgb(10, 132, 255) } else { card_hover })
                                .corner_radius(egui::CornerRadius::same(6))
                                .min_size(egui::vec2(0.0, 24.0));
                                if ui.add_enabled(enabled, b).clicked() && !on {
                                    shape_idx = p_idx;
                                    changed = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx(
                                "协同说明：当主形象为 Claude 螃蟹且「AI 伙伴」开启常驻伴随时，桌面会自动派出 Ollama 小羊驼并肩协作。",
                            ))
                            .size(10.0)
                            .color(sub_text),
                        );
                    },
                );
            };
            if avail_w >= 460.0 {
                let col_gap = 10.0_f32;
                let info_w = (avail_w - stage_w - col_gap).max(160.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    draw_stage_box(ui, stage_w, body_h, stage_look);
                    draw_ai_info_card(ui, info_w, body_h);
                });
            } else {
                draw_stage_box(ui, stage_w, 172.0, stage_look);
                ui.add_space(6.0);
                draw_ai_info_card(ui, avail_w, 154.0);
            }
        } else if avail_w >= 460.0 {
            let col_gap = 8.0_f32;
            let left_w = (avail_w * 0.25).clamp(124.0, 176.0);
            let right_w = (avail_w * 0.42).clamp(160.0, 340.0);
            let stage_w = (avail_w - left_w - right_w - col_gap * 2.0).max(116.0);
            let cell_w = ((right_w - 12.0) / 4.0).clamp(32.0, 88.0);
            let cell_h = (cell_w * 0.68).clamp(30.0, 40.0).round();
            let swatch_w = ((right_w - 28.0) / 8.0).clamp(14.0, 42.0);
            let swatch_h = swatch_w.clamp(18.0, 22.0).round();
            // 主控台内容区高度（不含顶部 20px 标题带）：swatch_h + 6 + lbl2(16) + 4 + 4*cell_h + 3*4
            let body_h = swatch_h + 6.0 + 16.0 + 4.0 + cell_h * 4.0 + 12.0;
            let total_h = 20.0 + body_h;
            let style_gap = 3.5_f32;
            let style_btn_h = (body_h - ((style_rows.saturating_sub(1)) as f32) * style_gap) / style_rows as f32;
            let style_btn_w = (left_w - ((style_cols - 1) as f32) * style_gap) / style_cols as f32;

            let (console_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, total_h), egui::Sense::hover());
            let left_x = console_rect.left();
            let stage_x = left_x + left_w + col_gap;
            let right_x = stage_x + stage_w + col_gap;
            let body_top = console_rect.top() + 20.0;

            // 左栏：顶部「画风」标题 + 21 种 Aora Bot 画风 3×7 网格（顶与舞台/色板平齐，底与舞台/脸型平齐）
            let lbl_l = egui::Rect::from_min_size(egui::pos2(left_x, console_rect.top()), egui::vec2(left_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl_l.left(), lbl_l.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} · {}", crate::locale::tx("画风"), ArtStyle::ALL.len()),
                egui::FontId::proportional(10.5),
                sub_text,
            );
            for (i, style) in ArtStyle::ALL.iter().enumerate() {
                let row = i / style_cols;
                let col = i % style_cols;
                let selected = i == style_idx && shape_idx != 10;
                let bx = left_x + col as f32 * (style_btn_w + style_gap);
                let by = body_top + row as f32 * (style_btn_h + style_gap);
                let b_bottom = if row + 1 == style_rows {
                    console_rect.bottom()
                } else {
                    by + style_btn_h
                };
                let rect = egui::Rect::from_min_max(
                    egui::pos2(bx, by),
                    egui::pos2(bx + style_btn_w, b_bottom),
                );
                let resp = ui.interact(
                    rect,
                    ui.id().with(("aora_style_btn", i)),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if resp.clicked() {
                    style_idx = i;
                    if shape_idx == 10 {
                        shape_idx = 1;
                    }
                    changed = true;
                }
                let fill = if selected {
                    egui::Color32::from_rgb(10, 132, 255)
                } else if resp.hovered() {
                    card_hover
                } else {
                    card_idle
                };
                ui.painter().rect_filled(rect, 5.0, fill);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::locale::tx(style.label_zh()),
                    egui::FontId::proportional(if style_btn_w < 42.0 { 9.2 } else { 10.0 }),
                    if selected { egui::Color32::WHITE } else { text_idle },
                );
            }

            // 中栏：顶部「预览」标题 + 舞台框（顶对齐 y=body_top，底对齐 y=console_rect.bottom()）
            let lbl_m = egui::Rect::from_min_size(egui::pos2(stage_x, console_rect.top()), egui::vec2(stage_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl_m.left(), lbl_m.center().y),
                egui::Align2::LEFT_CENTER,
                crate::locale::tx("预览 · 实时互动"),
                egui::FontId::proportional(10.5),
                sub_text,
            );
            let stage_rect = egui::Rect::from_min_size(egui::pos2(stage_x, body_top), egui::vec2(stage_w, body_h));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(stage_rect), |ui| {
                draw_stage_box(
                    ui,
                    stage_w,
                    body_h,
                    StageLook {
                        color_idx,
                        style_idx,
                        shape_idx,
                        face_idx,
                        custom_fill_on,
                        custom_fill_rgb,
                    },
                );
            });

            // 右栏：顶部「颜色」标题 + 8 色块 + 「脸型」标题 + 4×4 网格
            let right_rect = egui::Rect::from_min_size(egui::pos2(right_x, console_rect.top()), egui::vec2(right_w, total_h));
            draw_palette_and_faces_in_rect(
                ui,
                right_rect,
                swatch_h,
                cell_h,
                &mut color_idx,
                &mut custom_fill_on,
                &mut custom_fill_rgb,
                &mut face_idx,
                &mut shape_idx,
                &mut changed,
            );
        } else {
            // 小窗口双层紧凑主控台：第一层「左画风 3×7 + 右舞台（精确等高）」，第二层「8 色调色板 + 16 种五官 4×4 网格」铺满宽度
            let col_gap = 8.0_f32;
            let left_w = 128.0_f32;
            let stage_w = (avail_w - left_w - col_gap).max(120.0);
            let style_gap = 3.5_f32;
            let body_h = 176.0_f32;
            let total_h = 20.0 + body_h;
            let style_btn_h = (body_h - ((style_rows.saturating_sub(1)) as f32) * style_gap) / style_rows as f32;
            let style_btn_w = (left_w - ((style_cols - 1) as f32) * style_gap) / style_cols as f32;

            let (top_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, total_h), egui::Sense::hover());
            let left_x = top_rect.left();
            let stage_x = left_x + left_w + col_gap;
            let body_top = top_rect.top() + 20.0;

            let lbl_l = egui::Rect::from_min_size(egui::pos2(left_x, top_rect.top()), egui::vec2(left_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl_l.left(), lbl_l.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} · {}", crate::locale::tx("画风"), ArtStyle::ALL.len()),
                egui::FontId::proportional(10.5),
                sub_text,
            );
            for (i, style) in ArtStyle::ALL.iter().enumerate() {
                let row = i / style_cols;
                let col = i % style_cols;
                let selected = i == style_idx && shape_idx != 10;
                let bx = left_x + col as f32 * (style_btn_w + style_gap);
                let by = body_top + row as f32 * (style_btn_h + style_gap);
                let b_bottom = if row + 1 == style_rows { top_rect.bottom() } else { by + style_btn_h };
                let rect = egui::Rect::from_min_max(egui::pos2(bx, by), egui::pos2(bx + style_btn_w, b_bottom));
                let resp = ui.interact(
                    rect,
                    ui.id().with(("aora_style_btn_sm", i)),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if resp.clicked() {
                    style_idx = i;
                    if shape_idx == 10 {
                        shape_idx = 1;
                    }
                    changed = true;
                }
                let fill = if selected {
                    egui::Color32::from_rgb(10, 132, 255)
                } else if resp.hovered() {
                    card_hover
                } else {
                    card_idle
                };
                ui.painter().rect_filled(rect, 5.0, fill);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::locale::tx(style.label_zh()),
                    egui::FontId::proportional(9.2),
                    if selected { egui::Color32::WHITE } else { text_idle },
                );
            }

            let lbl_m = egui::Rect::from_min_size(egui::pos2(stage_x, top_rect.top()), egui::vec2(stage_w, 16.0));
            ui.painter().text(
                egui::pos2(lbl_m.left(), lbl_m.center().y),
                egui::Align2::LEFT_CENTER,
                crate::locale::tx("预览 · 实时互动"),
                egui::FontId::proportional(10.5),
                sub_text,
            );
            let stage_rect = egui::Rect::from_min_size(egui::pos2(stage_x, body_top), egui::vec2(stage_w, body_h));
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(stage_rect), |ui| {
                draw_stage_box(
                    ui,
                    stage_w,
                    body_h,
                    StageLook {
                        color_idx,
                        style_idx,
                        shape_idx,
                        face_idx,
                        custom_fill_on,
                        custom_fill_rgb,
                    },
                );
            });

            ui.add_space(6.0);
            let swatch_h = 22.0_f32;
            let cell_h = 34.0_f32;
            let bot_h = 20.0 + swatch_h + 6.0 + 16.0 + 4.0 + cell_h * 4.0 + 12.0;
            let (bot_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, bot_h), egui::Sense::hover());
            draw_palette_and_faces_in_rect(
                ui,
                bot_rect,
                swatch_h,
                cell_h,
                &mut color_idx,
                &mut custom_fill_on,
                &mut custom_fill_rgb,
                &mut face_idx,
                &mut shape_idx,
                &mut changed,
            );
        }

        if !is_ai_mode {
            ui.add_space(8.0);
            crate::extras::twinkle_card_break(ui);
            ui.add_space(4.0);

            // 3) 吉祥物三区独立配色定制（默认折叠，按需展开）
            let any_custom_hdr = custom_fill_on || custom_outline_on || custom_ink_on;
            let color_collapse_title = if any_custom_hdr {
                "高级：三区独立配色定制（填充 / 轮廓 / 五官 · 已启用）"
            } else {
                "高级：三区独立配色定制（填充 / 轮廓 / 五官）"
            };
            egui::CollapsingHeader::new(
                egui::RichText::new(crate::locale::tx(color_collapse_title))
                    .size(11.6)
                    .strong(),
            )
            .id_salt("aora_custom_rgba_collapse")
            .default_open(false)
            .show(ui, |ui| {
                let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
                ui.set_width(avail_w);
                ui.set_max_width(avail_w);
                let any_custom = custom_fill_on || custom_outline_on || custom_ink_on;
        let reset_custom_colors = |custom_fill_on: &mut bool,
                                   custom_outline_on: &mut bool,
                                   custom_ink_on: &mut bool,
                                   custom_fill_rgb: &mut [u8; 3],
                                   custom_fill_a: &mut u8,
                                   custom_outline_rgb: &mut [u8; 3],
                                   custom_outline_a: &mut u8,
                                   custom_ink_rgb: &mut [u8; 3],
                                   custom_ink_a: &mut u8,
                                   changed: &mut bool| {
            *custom_fill_on = false;
            *custom_outline_on = false;
            *custom_ink_on = false;
            let p = PALETTE[color_idx];
            *custom_fill_rgb = [p.r(), p.g(), p.b()];
            *custom_fill_a = 255;
            *custom_outline_rgb = [56, 189, 248];
            *custom_outline_a = 255;
            *custom_ink_rgb = [248, 250, 252];
            *custom_ink_a = 255;
            *changed = true;
        };
        let skin = crate::extras::current_settings_skin_theme(ui.ctx());
        let accent = crate::auralsle_ai_status::plugins::active_accent_color();
        let title_col = crate::settings_theme::color(
            ui.ctx(),
            egui::Color32::WHITE,
            egui::Color32::from_rgb(30, 34, 42),
        );
        ui.horizontal(|ui| {
            ui.set_max_width(avail_w);
            ui.label(
                egui::RichText::new(crate::locale::tx("岛仔配色定制"))
                    .size(11.8)
                    .strong()
                    .color(title_col),
            );
            if avail_w >= 540.0 {
                ui.label(
                    egui::RichText::new(crate::locale::tx("左侧选择区块，右侧公用 RGBA 调色盘实时调节色彩与透明度"))
                        .size(10.2)
                        .color(sub_text),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if any_custom {
                    let rst_btn = egui::Button::new(
                        egui::RichText::new(crate::locale::tx("恢复默认配色")).size(10.6).color(title_col),
                    )
                    .fill(skin.bg_ctrl)
                    .stroke(egui::Stroke::new(1.0_f32, skin.border))
                    .corner_radius(6.0);
                    if ui.add(rst_btn).clicked() {
                        reset_custom_colors(
                            &mut custom_fill_on,
                            &mut custom_outline_on,
                            &mut custom_ink_on,
                            &mut custom_fill_rgb,
                            &mut custom_fill_a,
                            &mut custom_outline_rgb,
                            &mut custom_outline_a,
                            &mut custom_ink_rgb,
                            &mut custom_ink_a,
                            &mut changed,
                        );
                    }
                }
            });
        });
        if avail_w < 540.0 {
            ui.label(
                egui::RichText::new(crate::locale::tx("左侧选择区块，右侧公用 RGBA 调色盘实时调节色彩与透明度"))
                    .size(10.0)
                    .color(sub_text),
            );
        }
        ui.add_space(6.0);

        let parse_hex_8_or_6 = |hex_in: &str, rgb: &mut [u8; 3], alpha: &mut u8| -> bool {
            let h = hex_in.trim().trim_start_matches('#');
            if h.len() == 8 {
                if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
                    u8::from_str_radix(&h[0..2], 16),
                    u8::from_str_radix(&h[2..4], 16),
                    u8::from_str_radix(&h[4..6], 16),
                    u8::from_str_radix(&h[6..8], 16),
                ) {
                    *rgb = [r, g, b];
                    *alpha = a;
                    return true;
                }
            } else if h.len() == 6 {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&h[0..2], 16),
                    u8::from_str_radix(&h[2..4], 16),
                    u8::from_str_radix(&h[4..6], 16),
                ) {
                    *rgb = [r, g, b];
                    return true;
                }
            }
            false
        };
        let rgb_to_hsv = |rgb: [u8; 3]| -> (f32, f32, f32) {
            let r = rgb[0] as f32 / 255.0;
            let g = rgb[1] as f32 / 255.0;
            let b = rgb[2] as f32 / 255.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let d = max - min;
            let v = max;
            let s = if max > 1e-5 { d / max } else { 0.0 };
            let h = if d < 1e-5 {
                0.0
            } else if (max - r).abs() < 1e-5 {
                ((g - b) / d).rem_euclid(6.0) / 6.0
            } else if (max - g).abs() < 1e-5 {
                ((b - r) / d + 2.0) / 6.0
            } else {
                ((r - g) / d + 4.0) / 6.0
            };
            (h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
        };
        let hsv_to_rgb = |h: f32, s: f32, v: f32| -> [u8; 3] {
            let h = h.rem_euclid(1.0) * 6.0;
            let s = s.clamp(0.0, 1.0);
            let v = v.clamp(0.0, 1.0);
            let i = h.floor() as i32;
            let f = h - i as f32;
            let p = v * (1.0 - s);
            let q = v * (1.0 - s * f);
            let t = v * (1.0 - s * (1.0 - f));
            let (r, g, b) = match i.rem_euclid(6) {
                0 => (v, t, p),
                1 => (q, v, p),
                2 => (p, v, t),
                3 => (p, q, v),
                4 => (t, p, v),
                _ => (v, p, q),
            };
            [
                (r * 255.0).round().clamp(0.0, 255.0) as u8,
                (g * 255.0).round().clamp(0.0, 255.0) as u8,
                (b * 255.0).round().clamp(0.0, 255.0) as u8,
            ]
        };
        let draw_checker = |painter: &egui::Painter, rect: egui::Rect, radius: f32| {
            let c1 = if dark {
                egui::Color32::from_gray(46)
            } else {
                egui::Color32::from_gray(208)
            };
            let c2 = if dark {
                egui::Color32::from_gray(68)
            } else {
                egui::Color32::from_gray(236)
            };
            painter.rect_filled(rect, radius, c1);
            // 棋盘格严格内缩到圆角安全区，避免尖角格子溢出圆角外框
            let safe = rect.shrink(1.2);
            if !safe.is_positive() {
                return;
            }
            let clip = painter.with_clip_rect(safe);
            let step = 4.5_f32;
            let cols = (safe.width() / step).ceil() as usize;
            let rows = (safe.height() / step).ceil() as usize;
            for r in 0..rows {
                for c in 0..cols {
                    if (r + c) % 2 == 1 {
                        let cell = egui::Rect::from_min_size(
                            egui::pos2(safe.left() + c as f32 * step, safe.top() + r as f32 * step),
                            egui::vec2(step, step),
                        )
                        .intersect(safe);
                        if cell.width() > 0.0 && cell.height() > 0.0 {
                            clip.rect_filled(cell, 0.0, c2);
                        }
                    }
                }
            }
        };

        let active_ch_id = egui::Id::new("aora_color_active_channel");
        let mut active_ch = ui
            .ctx()
            .data(|d| d.get_temp::<usize>(active_ch_id))
            .unwrap_or(0)
            .min(2);

        let side_by_side = avail_w >= 460.0;
        let col_gap = 10.0_f32;
        let left_w = if side_by_side {
            (avail_w * 0.40).clamp(178.0, 252.0).floor()
        } else {
            avail_w.max(180.0)
        };
        let right_w = if side_by_side {
            (avail_w - left_w - col_gap).max(210.0)
        } else {
            avail_w.max(180.0)
        };
        let row_h = 50.0_f32;
        let row_gap = 6.0_f32;
        let total_left_h = row_h * 3.0 + row_gap * 2.0;

        let draw_channel_row = |ui: &mut egui::Ui,
                                ch_idx: usize,
                                label: &str,
                                active_ch: &mut usize,
                                on_flag: &mut bool,
                                rgb_val: &[u8; 3],
                                alpha_val: u8,
                                changed: &mut bool| {
            let selected = *active_ch == ch_idx;
            let (row_rect, row_resp) = ui.allocate_exact_size(
                egui::vec2(left_w, row_h),
                egui::Sense::click(),
            );
            if row_resp.clicked() {
                *active_ch = ch_idx;
            }
            let bg = if selected {
                crate::paint::mix(skin.bg_ctrl, accent, if dark { 0.16 } else { 0.10 })
            } else if row_resp.hovered() {
                crate::paint::mix(skin.bg_ctrl, title_col, 0.05)
            } else {
                skin.bg_ctrl
            };
            let stroke_col = if selected {
                accent
            } else if *on_flag {
                crate::paint::mix(skin.border, accent, 0.45)
            } else {
                skin.border
            };
            ui.painter().rect(
                row_rect,
                7.0,
                bg,
                egui::Stroke::new(if selected { 1.25 } else { 1.0_f32 }, stroke_col),
                egui::StrokeKind::Inside,
            );
            if selected {
                let bar = egui::Rect::from_min_size(
                    egui::pos2(row_rect.left() + 1.5, row_rect.top() + 9.0),
                    egui::vec2(3.0, row_h - 18.0),
                );
                ui.painter().rect_filled(bar, 1.5, accent);
            }

            let inner = row_rect.shrink2(egui::vec2(10.0, 5.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.set_width(inner.width());
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // 使用固定 16×16 圆角方框 Fluent 复选框，避免标准 ui.checkbox 在紧凑横排中被挤成椭圆
                    let (cb_rect, cb_resp) = ui.allocate_exact_size(
                        egui::vec2(16.0, 16.0),
                        egui::Sense::click(),
                    );
                    if cb_resp.clicked() {
                        *on_flag = !*on_flag;
                        *active_ch = ch_idx;
                        *changed = true;
                    }
                    let cb_fill = if *on_flag {
                        accent
                    } else if cb_resp.hovered() {
                        crate::paint::mix(skin.bg_card, title_col, 0.08)
                    } else {
                        skin.bg_card
                    };
                    let cb_stroke = if *on_flag {
                        accent
                    } else if cb_resp.hovered() {
                        crate::paint::mix(skin.border, title_col, 0.35)
                    } else {
                        skin.border
                    };
                    ui.painter().rect(
                        cb_rect,
                        4.0,
                        cb_fill,
                        egui::Stroke::new(1.1_f32, cb_stroke),
                        egui::StrokeKind::Inside,
                    );
                    if *on_flag {
                        let c = cb_rect.center();
                        let ck = [
                            egui::pos2(c.x - 3.6, c.y + 0.2),
                            egui::pos2(c.x - 1.0, c.y + 2.8),
                            egui::pos2(c.x + 3.8, c.y - 2.6),
                        ];
                        ui.painter().line_segment([ck[0], ck[1]], egui::Stroke::new(1.7_f32, egui::Color32::WHITE));
                        ui.painter().line_segment([ck[1], ck[2]], egui::Stroke::new(1.7_f32, egui::Color32::WHITE));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.5;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(
                                egui::RichText::new(crate::locale::tx(label))
                                    .size(11.4)
                                    .strong()
                                    .color(if selected { accent } else { title_col }),
                            );
                            if *on_flag {
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("已启用"))
                                        .size(9.2)
                                        .color(accent),
                                );
                            }
                        });
                        let alpha_pct = ((alpha_val as f32 / 255.0) * 100.0).round() as u8;
                        let meta_txt = if alpha_val < 255 {
                            format!(
                                "#{:02X}{:02X}{:02X}{:02X} · {}%",
                                rgb_val[0], rgb_val[1], rgb_val[2], alpha_val, alpha_pct
                            )
                        } else {
                            format!(
                                "#{:02X}{:02X}{:02X} · {}%",
                                rgb_val[0], rgb_val[1], rgb_val[2], alpha_pct
                            )
                        };
                        ui.label(
                            egui::RichText::new(meta_txt)
                                .size(9.8)
                                .monospace()
                                .color(sub_text),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (sw_rect, sw_resp) = ui.allocate_exact_size(
                            egui::vec2(24.0, 24.0),
                            egui::Sense::click(),
                        );
                        if sw_resp.clicked() {
                            *active_ch = ch_idx;
                        }
                        draw_checker(ui.painter(), sw_rect, 5.0);
                        let swatch = egui::Color32::from_rgba_unmultiplied(
                            rgb_val[0], rgb_val[1], rgb_val[2], alpha_val,
                        );
                        ui.painter().rect(
                            sw_rect,
                            5.0,
                            swatch,
                            egui::Stroke::new(1.0_f32, skin.border),
                            egui::StrokeKind::Inside,
                        );
                    });
                },
            );
        };

        let draw_shared_palette = |ui: &mut egui::Ui,
                                   ch_idx: usize,
                                   label: &str,
                                   on_flag: &mut bool,
                                   rgb_val: &mut [u8; 3],
                                   alpha_val: &mut u8,
                                   panel_w: f32,
                                   panel_h: f32,
                                   changed: &mut bool| {
            let (panel_rect, _) = ui.allocate_exact_size(
                egui::vec2(panel_w, panel_h),
                egui::Sense::hover(),
            );
            ui.painter().rect(
                panel_rect,
                7.0,
                skin.bg_ctrl,
                egui::Stroke::new(1.0_f32, skin.border),
                egui::StrokeKind::Inside,
            );
            let inner = panel_rect.shrink2(egui::vec2(10.0, 8.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    let iw = inner.width().max(140.0);
                    ui.set_width(iw);
                    ui.set_max_width(iw);
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 7.0);

                    // 顶部仅保留简洁标题与当前编辑区块标识（移除多余的快捷圆点与重复色块）
                    let gap = 7.0_f32;
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, gap);
                    let header_h = 20.0_f32;
                    let bottom_h = 24.0_f32;
                    ui.allocate_ui_with_layout(
                        egui::vec2(iw, header_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new(crate::locale::tx("公用 RGBA 调色盘"))
                                    .size(11.0)
                                    .strong()
                                    .color(title_col),
                            );
                            let badge_bg = crate::paint::mix(skin.bg_card, accent, 0.20);
                            egui::Frame::new()
                                .fill(badge_bg)
                                .stroke(egui::Stroke::new(0.8_f32, crate::paint::mix(skin.border, accent, 0.55)))
                                .corner_radius(4.0)
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx(label))
                                            .size(9.8)
                                            .strong()
                                            .color(accent),
                                    );
                                });
                        },
                    );

                    // 计算并保持 Hue 记忆（黑白/灰阶拖动时不丢失色相角）
                    let hue_id = egui::Id::new(("aora_color_hue", ch_idx));
                    let (cur_h, cur_s, cur_v) = rgb_to_hsv(*rgb_val);
                    let stored_h = ui.ctx().data(|d| d.get_temp::<f32>(hue_id));
                    let mut hue = if cur_s > 0.02 {
                        cur_h
                    } else {
                        stored_h.unwrap_or(cur_h)
                    };
                    let mut sat = cur_s;
                    let mut val = cur_v;

                    // 中段：圆角抗锯齿 2D SV 调色画布 + 圆角 Hue 条 + 圆角 Alpha 条
                    let mid_h = (inner.height() - header_h - bottom_h - gap * 2.0).max(58.0);
                    let bar_w = 16.0_f32;
                    let sv_w = (iw - bar_w * 2.0 - 14.0).max(80.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;

                        // 1) 圆角抗锯齿 2D Saturation × Value 画布
                        let (sv_rect, sv_resp) = ui.allocate_exact_size(
                            egui::vec2(sv_w, mid_h),
                            egui::Sense::click_and_drag(),
                        );
                        if sv_resp.dragged() || sv_resp.clicked() {
                            if let Some(pos) = sv_resp.interact_pointer_pos() {
                                sat = ((pos.x - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
                                val = (1.0 - (pos.y - sv_rect.top()) / sv_rect.height()).clamp(0.0, 1.0);
                                *rgb_val = hsv_to_rgb(hue, sat, val);
                                *on_flag = true;
                                *changed = true;
                            }
                        }
                        let pure_h = hsv_to_rgb(hue, 1.0, 1.0);
                        let sv_mesh_rect = sv_rect.shrink(0.5);
                        let sv_rows = crate::shape::pill_sections(sv_mesh_rect, 3.6);
                        let sv_col = |s: f32, v: f32| -> egui::Color32 {
                            let r = ((255.0 + (pure_h[0] as f32 - 255.0) * s) * v).round().clamp(0.0, 255.0) as u8;
                            let g = ((255.0 + (pure_h[1] as f32 - 255.0) * s) * v).round().clamp(0.0, 255.0) as u8;
                            let b = ((255.0 + (pure_h[2] as f32 - 255.0) * s) * v).round().clamp(0.0, 255.0) as u8;
                            egui::Color32::from_rgb(r, g, b)
                        };
                        let mut sv_mesh = egui::Mesh::default();
                        for (idx, &(y, l, r)) in sv_rows.iter().enumerate() {
                            let v = (1.0 - (y - sv_rect.top()) / sv_rect.height()).clamp(0.0, 1.0);
                            let sl = ((l - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
                            let sr = ((r - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
                            sv_mesh.colored_vertex(egui::pos2(l, y), sv_col(sl, v));
                            sv_mesh.colored_vertex(egui::pos2(r, y), sv_col(sr, v));
                            if idx > 0 {
                                let base = ((idx - 1) * 2) as u32;
                                sv_mesh.add_triangle(base, base + 1, base + 3);
                                sv_mesh.add_triangle(base, base + 3, base + 2);
                            }
                        }
                        ui.painter().add(egui::Shape::mesh(sv_mesh));
                        ui.painter().rect_stroke(
                            sv_rect,
                            4.0,
                            egui::Stroke::new(1.0_f32, skin.border),
                            egui::StrokeKind::Inside,
                        );
                        let sv_pt = egui::pos2(
                            sv_rect.left() + sat * sv_rect.width(),
                            sv_rect.top() + (1.0 - val) * sv_rect.height(),
                        );
                        let sv_reticle_p = ui.painter().with_clip_rect(panel_rect.shrink(1.0));
                        sv_reticle_p.circle_stroke(
                            sv_pt,
                            4.8,
                            egui::Stroke::new(1.8_f32, egui::Color32::BLACK),
                        );
                        sv_reticle_p.circle_stroke(
                            sv_pt,
                            3.6,
                            egui::Stroke::new(1.4_f32, egui::Color32::WHITE),
                        );

                        // 2) 圆角抗锯齿 Hue 色相竖条
                        let (hue_rect, hue_resp) = ui.allocate_exact_size(
                            egui::vec2(bar_w, mid_h),
                            egui::Sense::click_and_drag(),
                        );
                        if hue_resp.dragged() || hue_resp.clicked() {
                            if let Some(pos) = hue_resp.interact_pointer_pos() {
                                hue = ((pos.y - hue_rect.top()) / hue_rect.height()).clamp(0.0, 0.9999);
                                *rgb_val = hsv_to_rgb(hue, sat, val);
                                *on_flag = true;
                                *changed = true;
                            }
                        }
                        const HUE_STOPS: [(u8, u8, u8); 7] = [
                            (255, 0, 0),
                            (255, 255, 0),
                            (0, 255, 0),
                            (0, 255, 255),
                            (0, 0, 255),
                            (255, 0, 255),
                            (255, 0, 0),
                        ];
                        let hue_at_y = |y: f32| -> egui::Color32 {
                            let t = ((y - hue_rect.top()) / hue_rect.height()).clamp(0.0, 1.0) * 6.0;
                            let idx = (t.floor() as usize).min(5);
                            let f = t - idx as f32;
                            let (r0, g0, b0) = HUE_STOPS[idx];
                            let (r1, g1, b1) = HUE_STOPS[idx + 1];
                            egui::Color32::from_rgb(
                                (r0 as f32 + (r1 as f32 - r0 as f32) * f).round() as u8,
                                (g0 as f32 + (g1 as f32 - g0 as f32) * f).round() as u8,
                                (b0 as f32 + (b1 as f32 - b0 as f32) * f).round() as u8,
                            )
                        };
                        let hue_mesh_rect = hue_rect.shrink(0.5);
                        let hue_rows = crate::shape::pill_sections(hue_mesh_rect, 3.6);
                        let span_at_rows = |rows: &[(f32, f32, f32)], y: f32| -> (f32, f32) {
                            if y <= rows[0].0 {
                                return (rows[0].1, rows[0].2);
                            }
                            for w in rows.windows(2) {
                                if y <= w[1].0 {
                                    let dy = (w[1].0 - w[0].0).max(1e-4);
                                    let t = ((y - w[0].0) / dy).clamp(0.0, 1.0);
                                    return (w[0].1 + (w[1].1 - w[0].1) * t, w[0].2 + (w[1].2 - w[0].2) * t);
                                }
                            }
                            let last = rows[rows.len() - 1];
                            (last.1, last.2)
                        };
                        let mut hue_ys: Vec<f32> = hue_rows.iter().map(|r| r.0).collect();
                        for stop_i in 1..6 {
                            let sy = hue_mesh_rect.top() + hue_mesh_rect.height() * (stop_i as f32 / 6.0);
                            hue_ys.push(sy);
                        }
                        hue_ys.sort_by(|a, b| a.total_cmp(b));
                        hue_ys.dedup_by(|a, b| (*a - *b).abs() < 0.05);
                        let mut hmesh = egui::Mesh::default();
                        for (idx, &y) in hue_ys.iter().enumerate() {
                            let (l, r) = span_at_rows(&hue_rows, y);
                            let col = hue_at_y(y);
                            hmesh.colored_vertex(egui::pos2(l, y), col);
                            hmesh.colored_vertex(egui::pos2(r, y), col);
                            if idx > 0 {
                                let base = ((idx - 1) * 2) as u32;
                                hmesh.add_triangle(base, base + 1, base + 3);
                                hmesh.add_triangle(base, base + 3, base + 2);
                            }
                        }
                        ui.painter().add(egui::Shape::mesh(hmesh));
                        ui.painter().rect_stroke(
                            hue_rect,
                            4.0,
                            egui::Stroke::new(1.0_f32, skin.border),
                            egui::StrokeKind::Inside,
                        );
                        let hy = hue_rect.top() + hue * hue_rect.height();
                        sv_reticle_p.rect(
                            egui::Rect::from_center_size(
                                egui::pos2(hue_rect.center().x, hy),
                                egui::vec2(bar_w + 2.0, 5.0),
                            ),
                            2.5,
                            egui::Color32::WHITE,
                            egui::Stroke::new(1.0_f32, egui::Color32::BLACK),
                            egui::StrokeKind::Inside,
                        );

                        // 3) 圆角抗锯齿 Alpha 透明度竖条（上方 100% 不透明 -> 下方 0% 透明）
                        let (a_rect, a_resp) = ui.allocate_exact_size(
                            egui::vec2(bar_w, mid_h),
                            egui::Sense::click_and_drag(),
                        );
                        if a_resp.dragged() || a_resp.clicked() {
                            if let Some(pos) = a_resp.interact_pointer_pos() {
                                let t = (1.0 - (pos.y - a_rect.top()) / a_rect.height()).clamp(0.0, 1.0);
                                *alpha_val = (t * 255.0).round() as u8;
                                *on_flag = true;
                                *changed = true;
                            }
                        }
                        draw_checker(ui.painter(), a_rect, 4.0);
                        let a_rows = crate::shape::pill_sections(a_rect.shrink(0.5), 3.6);
                        let mut amesh = egui::Mesh::default();
                        for (idx, &(y, l, r)) in a_rows.iter().enumerate() {
                            let t = (1.0 - (y - a_rect.top()) / a_rect.height()).clamp(0.0, 1.0);
                            let a_u8 = (t * 255.0).round() as u8;
                            let col = egui::Color32::from_rgba_unmultiplied(rgb_val[0], rgb_val[1], rgb_val[2], a_u8);
                            amesh.colored_vertex(egui::pos2(l, y), col);
                            amesh.colored_vertex(egui::pos2(r, y), col);
                            if idx > 0 {
                                let base = ((idx - 1) * 2) as u32;
                                amesh.add_triangle(base, base + 1, base + 3);
                                amesh.add_triangle(base, base + 3, base + 2);
                            }
                        }
                        ui.painter().add(egui::Shape::mesh(amesh));
                        ui.painter().rect_stroke(
                            a_rect,
                            4.0,
                            egui::Stroke::new(1.0_f32, skin.border),
                            egui::StrokeKind::Inside,
                        );
                        let af = *alpha_val as f32 / 255.0;
                        let ay = a_rect.top() + (1.0 - af) * a_rect.height();
                        sv_reticle_p.rect(
                            egui::Rect::from_center_size(
                                egui::pos2(a_rect.center().x, ay),
                                egui::vec2(bar_w + 2.0, 5.0),
                            ),
                            2.5,
                            egui::Color32::WHITE,
                            egui::Stroke::new(1.0_f32, egui::Color32::BLACK),
                            egui::StrokeKind::Inside,
                        );
                    });

                    ui.ctx().data_mut(|d| {
                        d.insert_temp(hue_id, hue);
                    });

                    // 底栏：同一行固定高度像素对齐容器内排布 #RRGGBB(AA) 输入框、A:xx% 透明度控件与 RGBA 读数
                    let ctrl_bg_base = if dark {
                        crate::paint::mix(skin.bg_main, skin.bg_card, 0.55)
                    } else {
                        skin.bg_card
                    };
                    let ctrl_bg_hover = crate::paint::mix(
                        ctrl_bg_base,
                        title_col,
                        if dark { 0.06 } else { 0.04 },
                    );
                    let ctrl_stroke_idle = skin.border;
                    let ctrl_stroke_hover = crate::paint::mix(skin.border, title_col, 0.28);
                    let ctrl_text = title_col;
                    let (row_rect, _) = ui.allocate_exact_size(egui::vec2(iw, bottom_h), egui::Sense::hover());
                    let hex_rect = egui::Rect::from_min_size(row_rect.min, egui::vec2(94.0, bottom_h));
                    let alpha_rect = egui::Rect::from_min_size(
                        egui::pos2(hex_rect.right() + 8.0, row_rect.top()),
                        egui::vec2(64.0, bottom_h),
                    );
                    let ptr_pos = ui.input(|i| i.pointer.hover_pos());
                    let hex_te_id = egui::Id::new(("mascot_rgba_hex_te", ch_idx));
                    let hex_focused = ui.ctx().memory(|m| m.has_focus(hex_te_id));
                    let hex_hovered = ptr_pos.is_some_and(|p| hex_rect.contains(p));
                    ui.painter().rect_filled(
                        hex_rect,
                        6.0,
                        if hex_hovered || hex_focused { ctrl_bg_hover } else { ctrl_bg_base },
                    );

                    let synced_hex = if *alpha_val < 255 {
                        format!("#{:02X}{:02X}{:02X}{:02X}", rgb_val[0], rgb_val[1], rgb_val[2], *alpha_val)
                    } else {
                        format!("#{:02X}{:02X}{:02X}", rgb_val[0], rgb_val[1], rgb_val[2])
                    };
                    let hex_buf_id = egui::Id::new(("mascot_rgba_hex_buf", ch_idx));
                    let mut hex_str = if hex_focused {
                        ui.ctx()
                            .data(|d| d.get_temp::<String>(hex_buf_id))
                            .unwrap_or_else(|| synced_hex.clone())
                    } else {
                        synced_hex.clone()
                    };
                    let mut hex_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(hex_rect.shrink2(egui::vec2(5.0, 2.0)))
                            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
                    );
                    hex_ui.visuals_mut().text_cursor.blink = true;
                    hex_ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.5_f32, ctrl_text);
                    let hex_resp = hex_ui.add(
                        egui::TextEdit::singleline(&mut hex_str)
                            .id(hex_te_id)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .clip_text(true)
                            .text_color(ctrl_text)
                            .font(egui::FontId::monospace(10.8))
                            .horizontal_align(egui::Align::Center)
                            .vertical_align(egui::Align::Center),
                    );
                    crate::bencho_ui::draw_label_input_chrome(
                        ui.painter(),
                        ui.ctx(),
                        hex_te_id,
                        hex_rect,
                        "",
                        hex_resp.has_focus(),
                        !hex_str.is_empty(),
                        6.0,
                        ui.visuals().dark_mode,
                        10.8,
                        Some(accent),
                    );
                    if hex_resp.has_focus() || hex_resp.changed() {
                        ui.ctx().data_mut(|d| d.insert_temp(hex_buf_id, hex_str.clone()));
                    } else {
                        ui.ctx().data_mut(|d| d.insert_temp(hex_buf_id, synced_hex));
                    }
                    if hex_resp.changed() && parse_hex_8_or_6(&hex_str, rgb_val, alpha_val) {
                        let (nh, _, _) = rgb_to_hsv(*rgb_val);
                        ui.ctx().data_mut(|d| d.insert_temp(hue_id, nh));
                        *on_flag = true;
                        *changed = true;
                    }

                    let alpha_id = egui::Id::new(("mascot_rgba_alpha_drag", ch_idx));
                    let alpha_focused = ui.ctx().data(|d| d.get_temp::<bool>(alpha_id)).unwrap_or(false);
                    let alpha_hovered = ptr_pos.is_some_and(|p| alpha_rect.contains(p));
                    ui.painter().rect(
                        alpha_rect,
                        6.0,
                        if alpha_hovered || alpha_focused { ctrl_bg_hover } else { ctrl_bg_base },
                        egui::Stroke::new(
                            if alpha_focused { 1.2 } else { 1.0_f32 },
                            if alpha_focused { accent } else if alpha_hovered { ctrl_stroke_hover } else { ctrl_stroke_idle },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let mut alpha_pct = ((*alpha_val as f32 / 255.0) * 100.0).round() as u8;
                    let mut alpha_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(alpha_rect.shrink2(egui::vec2(4.0, 2.0)))
                            .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight)),
                    );
                    alpha_ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                    alpha_ui.spacing_mut().interact_size = egui::vec2(56.0, bottom_h - 4.0);
                    alpha_ui.style_mut().override_font_id = Some(egui::FontId::monospace(10.8));
                    alpha_ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                    alpha_ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::NONE;
                    alpha_ui.visuals_mut().widgets.hovered.weak_bg_fill = egui::Color32::TRANSPARENT;
                    alpha_ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::NONE;
                    alpha_ui.visuals_mut().widgets.active.weak_bg_fill = egui::Color32::TRANSPARENT;
                    alpha_ui.visuals_mut().widgets.active.bg_stroke = egui::Stroke::NONE;
                    alpha_ui.visuals_mut().widgets.inactive.fg_stroke.color = ctrl_text;
                    alpha_ui.visuals_mut().widgets.hovered.fg_stroke.color = ctrl_text;
                    alpha_ui.visuals_mut().widgets.active.fg_stroke.color = ctrl_text;
                    alpha_ui.visuals_mut().text_cursor.blink = true;
                    alpha_ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.5_f32, ctrl_text);
                    let alpha_resp = alpha_ui.add(
                        egui::DragValue::new(&mut alpha_pct)
                            .range(0..=100)
                            .prefix("A:")
                            .suffix("%"),
                    );
                    let alpha_active = alpha_resp.has_focus() || alpha_resp.dragged();
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(alpha_id, alpha_active);
                    });
                    if alpha_resp.changed() {
                        *alpha_val = ((alpha_pct as f32 / 100.0) * 255.0).round() as u8;
                        *on_flag = true;
                        *changed = true;
                    }

                    if iw >= 230.0 {
                        ui.painter().text(
                            egui::pos2(row_rect.right() - 2.0, row_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!(
                                "RGBA({}, {}, {}, {})",
                                rgb_val[0], rgb_val[1], rgb_val[2], *alpha_val
                            ),
                            egui::FontId::monospace(10.0),
                            crate::paint::mix(sub_text, title_col, 0.28),
                        );
                    }
                },
            );
        };

        if side_by_side {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = col_gap;
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.spacing_mut().item_spacing.y = row_gap;
                    draw_channel_row(ui, 0, "内部填充", &mut active_ch, &mut custom_fill_on, &custom_fill_rgb, custom_fill_a, &mut changed);
                    draw_channel_row(ui, 1, "外部轮廓", &mut active_ch, &mut custom_outline_on, &custom_outline_rgb, custom_outline_a, &mut changed);
                    draw_channel_row(ui, 2, "五官表情", &mut active_ch, &mut custom_ink_on, &custom_ink_rgb, custom_ink_a, &mut changed);
                });
                match active_ch {
                    0 => draw_shared_palette(ui, 0, "内部填充", &mut custom_fill_on, &mut custom_fill_rgb, &mut custom_fill_a, right_w, total_left_h, &mut changed),
                    1 => draw_shared_palette(ui, 1, "外部轮廓", &mut custom_outline_on, &mut custom_outline_rgb, &mut custom_outline_a, right_w, total_left_h, &mut changed),
                    _ => draw_shared_palette(ui, 2, "五官表情", &mut custom_ink_on, &mut custom_ink_rgb, &mut custom_ink_a, right_w, total_left_h, &mut changed),
                }
            });
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = row_gap;
                draw_channel_row(ui, 0, "内部填充", &mut active_ch, &mut custom_fill_on, &custom_fill_rgb, custom_fill_a, &mut changed);
                draw_channel_row(ui, 1, "外部轮廓", &mut active_ch, &mut custom_outline_on, &custom_outline_rgb, custom_outline_a, &mut changed);
                draw_channel_row(ui, 2, "五官表情", &mut active_ch, &mut custom_ink_on, &custom_ink_rgb, custom_ink_a, &mut changed);
            });
            ui.add_space(6.0);
            match active_ch {
                0 => draw_shared_palette(ui, 0, "内部填充", &mut custom_fill_on, &mut custom_fill_rgb, &mut custom_fill_a, right_w, 152.0, &mut changed),
                1 => draw_shared_palette(ui, 1, "外部轮廓", &mut custom_outline_on, &mut custom_outline_rgb, &mut custom_outline_a, right_w, 152.0, &mut changed),
                _ => draw_shared_palette(ui, 2, "五官表情", &mut custom_ink_on, &mut custom_ink_rgb, &mut custom_ink_a, right_w, 152.0, &mut changed),
            }
        }
                ui.ctx().data_mut(|d| d.insert_temp(active_ch_id, active_ch));
            });
        }
    });

    ui.add_space(6.0);

    // ════════════════════════════════════════════════════════════════════════
    // 卡片 2：岛体显示大小 + 11 种形象网格 + 当前分类状态表情矩阵（统一包裹在 settings_card 中，修复图二左边贴边与 9+2/6+1 孤立换行）
    // ════════════════════════════════════════════════════════════════════════
    crate::extras::settings_card(ui, |ui| {
        let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
        ui.set_width(avail_w);
        ui.set_max_width(avail_w);

        // 1) 主岛显示大小滑块
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(crate::locale::tx("岛体显示大小")).size(11.2).strong());
            let mut pct = scale as f32;
            let reserved = if avail_w >= 380.0 { 195.0 } else { 105.0 };
            let slider_w = (avail_w - reserved).clamp(75.0, 340.0);
            ui.spacing_mut().slider_width = slider_w - 52.0;
            if ui
                .add_sized(
                    egui::vec2(slider_w, 20.0),
                    egui::Slider::new(&mut pct, 70.0..=140.0)
                        .suffix("%")
                        .show_value(true),
                )
                .changed()
            {
                scale = pct.round() as u8;
                changed = true;
            }
            if avail_w >= 380.0 {
                ui.label(egui::RichText::new(crate::locale::tx("实时同步至灵动岛")).size(10.0).color(sub_text));
            }
        });

        ui.add_space(4.0);
        crate::extras::twinkle_card_break(ui);
        ui.add_space(2.0);

        // 2) 身体形态选择器（自由定制仅保留精选 12 款；AI 专属保留完整 48 款并将 Claude & Ollama 置顶）
        let is_ai_mode = shape_idx >= 72;
        let cur_shape_obj = BodyShape::ALL[shape_idx];
        let shape_cat_id = egui::Id::new("aora_curated_filter_v1");
        let mut shape_cat = ui.data(|d| d.get_temp::<usize>(shape_cat_id)).unwrap_or(0).min(2);

        let filtered_shapes: Vec<usize> = if is_ai_mode {
            ui.label(
                egui::RichText::new(crate::locale::tx(&format!(
                    "AI 专属形象（{} 款 · 当前：{}）",
                    BodyShape::ALL.len().saturating_sub(72),
                    crate::locale::tx(cur_shape_obj.label_zh())
                )))
                .size(11.0)
                .strong()
                .color(if dark { egui::Color32::from_gray(220) } else { egui::Color32::from_rgb(51, 51, 51) }),
            );
            ui.add_space(3.0);
            let mut v = vec![72usize, 95usize];
            for idx in 72..BodyShape::ALL.len() {
                if idx != 72 && idx != 95 {
                    v.push(idx);
                }
            }
            v
        } else {
            let legacy_custom_extra = (!CURATED_CLASSIC_SHAPES.contains(&shape_idx)
                && !CURATED_ELEMENT_SHAPES.contains(&shape_idx))
            .then_some(shape_idx);
            let total_curated = CURATED_CLASSIC_SHAPES.len()
                + CURATED_ELEMENT_SHAPES.len()
                + usize::from(legacy_custom_extra.is_some());
            ui.label(
                egui::RichText::new(crate::locale::tx(&format!(
                    "精选身体形态（{} 款 · 当前：{}）",
                    total_curated,
                    crate::locale::tx(cur_shape_obj.label_zh())
                )))
                .size(11.0)
                .strong()
                .color(if dark { egui::Color32::from_gray(220) } else { egui::Color32::from_rgb(51, 51, 51) }),
            );
            ui.add_space(3.0);
            let all_label = format!("全部 {total_curated}");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                for (ci, clabel) in [
                    (0usize, all_label.as_str()),
                    (1, "经典 7 款"),
                    (2, "灵动元素 5 款"),
                ] {
                    let on = shape_cat == ci;
                    let bg_c = if on {
                        egui::Color32::from_rgb(10, 132, 255)
                    } else {
                        card_idle
                    };
                    let fg_c = if on { egui::Color32::WHITE } else { text_idle };
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(egui::RichText::new(crate::locale::tx(clabel)).size(9.8).color(fg_c))
                                .fill(bg_c)
                                .corner_radius(egui::CornerRadius::same(5))
                                .min_size(egui::vec2(0.0, 20.0)),
                        )
                        .clicked()
                    {
                        shape_cat = ci;
                    }
                }
            });
            ui.data_mut(|d| d.insert_temp(shape_cat_id, shape_cat));
            ui.add_space(3.0);

            match shape_cat {
                1 => {
                    let mut v = Vec::with_capacity(8);
                    if let Some(ex) = legacy_custom_extra {
                        v.push(ex);
                    }
                    v.extend_from_slice(&CURATED_CLASSIC_SHAPES);
                    v
                }
                2 => CURATED_ELEMENT_SHAPES.to_vec(),
                _ => {
                    let mut v = Vec::with_capacity(13);
                    if let Some(ex) = legacy_custom_extra {
                        v.push(ex);
                    }
                    v.extend_from_slice(&CURATED_CLASSIC_SHAPES);
                    v.extend_from_slice(&CURATED_ELEMENT_SHAPES);
                    v
                }
            }
        };
        let shape_cols: usize = if avail_w >= 620.0 {
            9
        } else if avail_w >= 480.0 {
            8
        } else if avail_w >= 340.0 {
            6
        } else {
            4
        };
        let shape_gap = 4.5_f32;
        let shape_card_w = ((avail_w - (shape_cols as f32 - 1.0) * shape_gap) / shape_cols as f32).clamp(38.0, 82.0);
        let shape_card_h = (shape_card_w * 0.86).clamp(44.0, 56.0);

        let expand_id = egui::Id::new("aora_body_shapes_expanded");
        let shapes_expanded = ui.ctx().data(|d| d.get_temp::<bool>(expand_id).unwrap_or(false));
        let collapsed_cap = shape_cols * 3;
        let can_collapse = filtered_shapes.len() > collapsed_cap;
        let expand_anim_t = if can_collapse {
            let t = ui.ctx().animate_bool_with_time(
                egui::Id::new("aora_body_shapes_expand_anim"),
                shapes_expanded,
                0.24,
            );
            if t > 0.004 && t < 0.996 {
                ui.ctx().request_repaint();
            }
            let inv = 1.0 - t;
            1.0 - inv * inv * inv
        } else {
            1.0
        };
        let hidden_shape_count = filtered_shapes.len().saturating_sub(collapsed_cap.saturating_sub(1));

        // 抽出单格绘制闭包，保证折叠首 3 行与动画展开区完全共用一套渲染逻辑
        let mut draw_shape_cell = |ui: &mut egui::Ui, cell: Option<usize>| {
            let Some(i) = cell else {
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(shape_card_w, shape_card_h),
                    if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                );
                if resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(expand_id, !shapes_expanded));
                }
                let fill = if resp.hovered() { card_hover } else { card_idle };
                ui.painter().rect_filled(rect, 7.5, fill);
                let acc_col = if dark {
                    egui::Color32::from_rgb(96, 165, 250)
                } else {
                    egui::Color32::from_rgb(10, 132, 255)
                };
                let toggle_top = if shapes_expanded {
                    "▲".to_owned()
                } else {
                    format!("+{hidden_shape_count}")
                };
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.center().y - 6.0),
                    egui::Align2::CENTER_CENTER,
                    &toggle_top,
                    egui::FontId::proportional(if shapes_expanded { 13.0 } else { 14.0 }),
                    acc_col,
                );
                ui.painter().text(
                    egui::pos2(rect.center().x, rect.bottom() - 9.0),
                    egui::Align2::CENTER_CENTER,
                    crate::locale::tx(if shapes_expanded { "收起" } else { "展开全部" }),
                    egui::FontId::proportional(8.8),
                    text_idle,
                );
                return;
            };
            let shape = BodyShape::ALL[i];
            let selected = i == shape_idx;
            let (rect, resp) = ui.allocate_exact_size(
                egui::vec2(shape_card_w, shape_card_h),
                if enabled { egui::Sense::click() } else { egui::Sense::hover() },
            );
            if resp.clicked() {
                shape_idx = i;
                changed = true;
            }
            let fill = if selected {
                egui::Color32::from_rgb(10, 132, 255)
            } else if resp.hovered() {
                card_hover
            } else {
                card_idle
            };
            ui.painter().rect_filled(rect, 7.5, fill);
            let icon_card = Card::new(ui, rect.min, rect);
            let cur_color = PALETTE[color_idx];
            let cur_style = ArtStyle::ALL[style_idx];
            let mid_x = shape_card_w * 0.5;
            let mid_y = shape_card_h * 0.37;
            if shape == BodyShape::Islo {
                let islo_ink = if color_idx <= 1 {
                    if selected || dark {
                        egui::Color32::WHITE
                    } else {
                        egui::Color32::from_rgb(51, 51, 51)
                    }
                } else {
                    cur_color
                };
                islo_face::draw_custom(&icon_card, mid_x, mid_y, 0.74, IsloFace::Happy, 0.0, [0.0, 0.0], islo_ink);
            } else if shape.is_ai_agent() {
                let body_r = (shape_card_h * 0.23).clamp(9.5, 13.5);
                let col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(shape, cfg.ai_buddy_color_idx);
                aora_face::draw_ai_agent_mascot(&icon_card, mid_x, mid_y, body_r, shape, aora_face::ClawdMood::Idle, 0.0, [0.0, 0.0], col, None, false);
            } else {
                let cur_fill = if custom_fill_on {
                    egui::Color32::from_rgba_unmultiplied(
                        custom_fill_rgb[0],
                        custom_fill_rgb[1],
                        custom_fill_rgb[2],
                        custom_fill_a,
                    )
                } else {
                    cur_color
                };
                let cur_out = custom_outline_on.then(|| {
                    egui::Color32::from_rgba_unmultiplied(
                        custom_outline_rgb[0],
                        custom_outline_rgb[1],
                        custom_outline_rgb[2],
                        custom_outline_a,
                    )
                });
                let (norm_k, norm_dy) = aora_face::shape_visual_norm(shape);
                let base_r = (shape_card_h * 0.23).clamp(9.5, 13.5);
                let body_r = base_r * norm_k;
                let mid_y = mid_y + norm_dy * base_r;
                aora_face::draw_shape_dual(
                    &icon_card,
                    mid_x,
                    mid_y,
                    body_r,
                    shape,
                    cur_fill,
                    cur_out,
                    cur_style,
                );
                let mini_ink = if custom_ink_on {
                    egui::Color32::from_rgba_unmultiplied(
                        custom_ink_rgb[0],
                        custom_ink_rgb[1],
                        custom_ink_rgb[2],
                        custom_ink_a,
                    )
                } else {
                    aora_face::resolve_mascot_ink(cur_fill, cur_out, cur_style, &cfg)
                };
                let ([fx, fy], eye_fit) = aora_face::shape_face_fit(shape);
                aora_face::draw_face_styled(
                    &icon_card,
                    mid_x + fx * body_r,
                    mid_y + fy * body_r,
                    0.50 * norm_k * eye_fit,
                    0,
                    mini_ink,
                    FaceStyle::ALL[face_idx],
                    0.0,
                );
            }
            ui.painter().text(
                egui::pos2(rect.center().x, rect.bottom() - 8.0),
                egui::Align2::CENTER_CENTER,
                crate::locale::tx(shape.label_zh()),
                egui::FontId::proportional(8.8),
                if selected { egui::Color32::WHITE } else { text_idle },
            );
        };

        let show_more_rows = can_collapse && (shapes_expanded || expand_anim_t > 0.01);
        let head_cells: Vec<Option<usize>> = if can_collapse && !shapes_expanded {
            filtered_shapes
                .iter()
                .copied()
                .take(collapsed_cap.saturating_sub(1))
                .map(Some)
                .chain(std::iter::once(None))
                .collect()
        } else if can_collapse {
            filtered_shapes.iter().copied().take(collapsed_cap).map(Some).collect()
        } else {
            filtered_shapes.iter().copied().map(Some).collect()
        };

        ui.spacing_mut().item_spacing.y = shape_gap;
        for row_slice in head_cells.chunks(shape_cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = shape_gap;
                for &cell in row_slice {
                    draw_shape_cell(ui, cell);
                }
            });
        }

        if show_more_rows {
            let tail_cells: Vec<Option<usize>> = filtered_shapes
                .iter()
                .copied()
                .skip(collapsed_cap)
                .map(Some)
                .chain(std::iter::once(None))
                .collect();
            let tail_rows = (tail_cells.len() + shape_cols - 1) / shape_cols;
            let full_tail_h = tail_rows as f32 * shape_card_h + tail_rows.saturating_sub(1) as f32 * shape_gap;
            let vis_tail_h = (full_tail_h * expand_anim_t).max(0.0);
            if vis_tail_h > 0.5 {
                let (box_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, vis_tail_h), egui::Sense::hover());
                let dy = (1.0 - expand_anim_t) * -8.0;
                let mut anim_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(box_rect.translate(egui::vec2(0.0, dy)))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                anim_ui.set_clip_rect(box_rect.intersect(ui.clip_rect()));
                anim_ui.multiply_opacity(expand_anim_t.clamp(0.0, 1.0));
                anim_ui.spacing_mut().item_spacing.y = shape_gap;
                for row_slice in tail_cells.chunks(shape_cols) {
                    anim_ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = shape_gap;
                        for &cell in row_slice {
                            draw_shape_cell(ui, cell);
                        }
                    });
                }
            }
        }

        ui.add_space(6.0);
        crate::extras::twinkle_card_break(ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(crate::locale::tx(
                    "所有形态均默认自动随电脑与 AI 状态实时演绎全套动态表情，无需手动锁定。",
                ))
                .size(10.8)
                .color(sub_text),
            );
        });
    });

    // ── 保存外观设置 ──
    if changed {
        config::update(|c| {
            c.aora_style = style_idx as u8;
            c.aora_shape = shape_idx as u8;
            c.aora_color = color_idx as u8;
            c.aora_face_style = face_idx as u8;
            c.aora_scale = scale;
            c.islo_fixed = fixed;
            if reset_clawd_fixed {
                c.clawd_icon_fixed = 0;
            }
            c.aora_custom_fill_enabled = custom_fill_on;
            c.aora_custom_fill_rgb = custom_fill_rgb;
            c.face_fill_alpha = custom_fill_a;
            c.aora_custom_outline_enabled = custom_outline_on;
            c.aora_custom_outline_rgb = custom_outline_rgb;
            c.face_stroke_alpha = custom_outline_a;
            c.aora_custom_ink_enabled = custom_ink_on;
            c.aora_custom_ink_rgb = custom_ink_rgb;
            c.aora_custom_ink_alpha = custom_ink_a;
        });
    }
}

/// 卡片 3：AI 工作状态 × 吉祥物表情联动设置（用于「AI 伙伴」子页）。
pub fn draw_mascot_ai_link_card(ui: &mut egui::Ui) {
    let enabled = ui.is_enabled();
    if !enabled {
        ui.multiply_opacity(0.38);
    }
    let dark = ui.visuals().dark_mode;
    let card_hover = if dark {
        egui::Color32::from_rgb(0x3f, 0x3f, 0x46)
    } else {
        egui::Color32::from_rgb(0xdd, 0xe2, 0xeb)
    };
    let text_idle = if dark {
        egui::Color32::from_gray(210)
    } else {
        egui::Color32::from_rgb(51, 51, 51)
    };
    let sub_text = if dark {
        egui::Color32::from_gray(145)
    } else {
        egui::Color32::from_gray(100)
    };
    let cfg = config::get();
    let mut ai_link = cfg.ai_mascot_link;
    let mut ai_auto_shape = cfg.aora_auto_agent_shape;
    let mut ai_mode = cfg.ai_mascot_mode;
    let mut ai_intv = cfg.ai_mascot_interval;
    let mut ai_changed = false;
    crate::extras::settings_card(ui, |ui| {
        let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
        ui.set_width(avail_w);
        ui.set_max_width(avail_w);

        ui.horizontal(|ui| {
            if crate::extras::switch(ui, &mut ai_link) {
                ai_changed = true;
            }
            ui.label(
                egui::RichText::new(crate::locale::tx("AI 工作状态联动岛仔表情"))
                    .size(11.8)
                    .strong()
                    .color(text_idle),
            );
            if avail_w >= 420.0 {
                ui.label(
                    egui::RichText::new(crate::locale::tx("AI 运行时自动切换「处理中」动态表情"))
                        .size(10.2)
                        .color(sub_text),
                );
            }
        });
        if cfg.ai_work_display_mode == 0 {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if crate::extras::switch(ui, &mut ai_auto_shape) {
                    ai_changed = true;
                }
                ui.label(
                    egui::RichText::new(crate::locale::tx("按活跃 AI 工具自动切换形象"))
                        .size(11.8)
                        .strong()
                        .color(text_idle),
                );
                if avail_w >= 420.0 {
                    ui.label(
                        egui::RichText::new(crate::locale::tx("仅普通工作提示模式生效：AI 运行时岛仔自动变身"))
                            .size(10.2)
                            .color(sub_text),
                    );
                }
            });
        }
        if ai_link {
            ui.add_space(4.0);
            let btn_w = ((avail_w - 76.0) * 0.5).clamp(115.0, 205.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(crate::locale::tx("联动方式：")).size(11.2).color(sub_text));
                for (m_val, m_label) in [
                    (0u8, "↻ 随机轮播 19 个「处理中」表情"),
                    (1u8, "✦ 按 AI 动作智能匹配 + 随机轮播"),
                ] {
                    let sel = ai_mode == m_val;
                    let b = egui::Button::new(
                        egui::RichText::new(crate::locale::tx(m_label))
                            .size(10.8)
                            .color(if sel { egui::Color32::WHITE } else { text_idle }),
                    )
                    .fill(if sel {
                        egui::Color32::from_rgb(10, 132, 255)
                    } else {
                        card_hover
                    })
                    .corner_radius(6.0);
                    if ui.add_sized([btn_w, 25.0], b).clicked() && !sel {
                        ai_mode = m_val;
                        ai_changed = true;
                    }
                }
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(crate::locale::tx("切换间隔：")).size(11.2).color(sub_text));
                if ui
                    .add(egui::DragValue::new(&mut ai_intv).range(2..=15).suffix(crate::locale::tx(" 秒")))
                    .changed()
                {
                    ai_changed = true;
                }
                ui.label(
                    egui::RichText::new(crate::locale::tx("平滑轮播间隔"))
                        .size(10.2)
                        .color(sub_text),
                );
            });
        }
    });
    if ai_changed {
        config::update(|c| {
            c.ai_mascot_link = ai_link;
            c.aora_auto_agent_shape = ai_auto_shape;
            c.ai_mascot_mode = ai_mode;
            c.ai_mascot_interval = ai_intv;
        });
    }
}

/// 卡片 4：AI 仔可视化样式工坊（实时预览舞台、6 款原创桌宠与 48 款品牌网格、原创 6 色调色盘、独立配饰槽、3 档待机节奏）。
pub fn draw_ai_buddy_studio_panel(
    ui: &mut egui::Ui,
    cfg: &mut config::Config,
    idle_buddy_enabled: bool,
) -> bool {
    let enabled = ui.is_enabled();
    let dark = ui.visuals().dark_mode;
    let weak_col = ui.visuals().weak_text_color();
    let card_idle = if dark {
        egui::Color32::from_rgb(0x2a, 0x2a, 0x30)
    } else {
        egui::Color32::from_rgb(0xf2, 0xf4, 0xf8)
    };
    let card_hover = if dark {
        egui::Color32::from_rgb(0x3a, 0x3a, 0x42)
    } else {
        egui::Color32::from_rgb(0xe3, 0xe7, 0xf0)
    };
    let card_stroke = if dark {
        egui::Color32::from_rgb(0x3c, 0x3c, 0x44)
    } else {
        egui::Color32::from_rgb(0xd8, 0xdc, 0xe6)
    };
    let text_idle = if dark {
        egui::Color32::from_gray(230)
    } else {
        egui::Color32::from_rgb(36, 40, 48)
    };
    let accent = if cfg!(test) {
        egui::Color32::from_rgb(10, 132, 255)
    } else {
        super::plugins::active_accent_color()
    };
    let mut changed = false;

    let shape_raw = cfg.mascot_idle_ai_buddy_shape as usize;
    let is_auto = !(72..BodyShape::COUNT).contains(&shape_raw);
    let preview_shape = if !is_auto {
        BodyShape(shape_raw)
    } else {
        BodyShape::Ollama
    };
    let preview_mood_id = egui::Id::new("ai_buddy_studio_mood_idx");
    let mut preview_mood_idx =
        ui.ctx().data(|d| d.get_temp::<usize>(preview_mood_id).unwrap_or(0)) % aora_face::ClawdMood::ALL.len();
    let anim_t = if cfg!(test) {
        0.0
    } else {
        ui.input(|i| i.time as f32)
    };
    if !cfg!(test) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
    }

    let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
    ui.vertical(|ui| {
        ui.set_width(avail_w);
        ui.set_max_width(avail_w);

        // 1) 实时预览舞台（扁平化直接融入主卡片）
        ui.horizontal(|ui| {
            let stage_sz = egui::vec2(76.0, 76.0);
            let (stage_rect, stage_resp) = ui.allocate_exact_size(
                stage_sz,
                if enabled { egui::Sense::click() } else { egui::Sense::hover() },
            );
            if stage_resp.clicked() {
                preview_mood_idx = (preview_mood_idx + 1) % aora_face::ClawdMood::ALL.len();
                ui.ctx().data_mut(|d| d.insert_temp(preview_mood_id, preview_mood_idx));
            }
            let active_mood = aora_face::ClawdMood::ALL[preview_mood_idx];
            let stage_bg = if dark {
                egui::Color32::from_rgba_unmultiplied(18, 24, 38, 175)
            } else {
                egui::Color32::from_rgba_unmultiplied(24, 32, 48, 18)
            };
            ui.painter().rect(
                stage_rect,
                10.0,
                stage_bg,
                egui::Stroke::new(1.0_f32, card_stroke),
                egui::StrokeKind::Inside,
            );
            let (glow_col, _, subtitle) = aora_face::ai_agent_preview_meta(preview_shape);
            ui.painter().circle_filled(stage_rect.center(), 24.0, glow_col);
            let stage_card = Card::new(ui, stage_rect.min, stage_rect);
            let pet_col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(
                preview_shape,
                cfg.ai_buddy_color_idx,
            );
            aora_face::draw_ai_agent_mascot(
                &stage_card,
                38.0,
                40.0,
                20.0,
                preview_shape,
                active_mood,
                anim_t,
                [0.0, 0.0],
                pet_col,
                None,
                matches!(active_mood, aora_face::ClawdMood::Working | aora_face::ClawdMood::Dance),
            );
            let eff_acc = super::ai_buddy_extras::resolve_effective_accessory(
                cfg.ai_buddy_accessory,
                matches!(active_mood, aora_face::ClawdMood::Dance),
                aora_face::AiWorkActionKind::Idle,
                active_mood,
                false,
            );
            super::ai_buddy_extras::draw_ai_buddy_accessory(
                &stage_card,
                38.0,
                40.0,
                20.0,
                preview_shape,
                active_mood,
                anim_t,
                eff_acc,
            );

            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                ui.horizontal_wrapped(|ui| {
                    let title = if is_auto {
                        crate::locale::tx("自动协同（默认 Claude × Ollama）")
                    } else {
                        crate::locale::tx(preview_shape.label_zh()).to_owned()
                    };
                    ui.label(egui::RichText::new(title).size(13.5).strong().color(text_idle));
                    let (tag_txt, tag_bg, tag_fg) = if !is_auto && preview_shape.is_original_ai_pet() {
                        (
                            crate::locale::tx("原创可改色"),
                            egui::Color32::from_rgba_unmultiplied(16, 185, 129, 44),
                            if dark { egui::Color32::from_rgb(52, 211, 153) } else { egui::Color32::from_rgb(5, 150, 105) },
                        )
                    } else {
                        (
                            crate::locale::tx("AI 品牌原色"),
                            egui::Color32::from_rgba_unmultiplied(56, 189, 248, 36),
                            if dark { egui::Color32::from_rgb(125, 211, 252) } else { egui::Color32::from_rgb(2, 132, 199) },
                        )
                    };
                    egui::Frame::new()
                        .fill(tag_bg)
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(tag_txt).size(11.0).color(tag_fg));
                        });
                });
                ui.label(egui::RichText::new(crate::locale::tx(subtitle)).size(11.5).color(weak_col));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    if ui
                        .add_enabled_ui(enabled, |ui| crate::extras::twinkle_button(ui, "试看表情 (17种)", true))
                        .inner
                        .clicked()
                    {
                        let next = (preview_mood_idx + 1) % aora_face::ClawdMood::ALL.len();
                        ui.ctx().data_mut(|d| d.insert_temp(preview_mood_id, next));
                    }
                    let cur_idx = ui.ctx().data(|d| d.get_temp::<usize>(preview_mood_id).unwrap_or(0)) % aora_face::ClawdMood::ALL.len();
                    let show_mood = aora_face::ClawdMood::ALL[cur_idx];
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {}/{}",
                            crate::locale::tx(show_mood.label_zh()),
                            cur_idx + 1,
                            aora_face::ClawdMood::ALL.len()
                        ))
                        .size(11.5)
                        .color(weak_col),
                    );
                });
            });
        });

        if idle_buddy_enabled {
            crate::extras::twinkle_card_break(ui);

            // 2) 分类筛选 + 实时预览缩略图网格
            let cat_id = egui::Id::new("ai_buddy_studio_cat");
            let mut cat = ui.ctx().data(|d| d.get_temp::<usize>(cat_id).unwrap_or(0)).min(2);
            if crate::extras::settings_segmented(
                ui,
                &mut cat,
                &[
                    (0usize, "热门搭档"),
                    (1, "原创萌宠 (6)"),
                    (2, "全部 AI 品牌 (48)"),
                ],
                108.0,
            ) {
                ui.ctx().data_mut(|d| d.insert_temp(cat_id, cat));
            }
            ui.add_space(6.0);

            let items: Vec<u16> = match cat {
                1 => (120..BodyShape::COUNT).map(|i| i as u16).collect(),
                2 => {
                    let mut v = vec![95u16, 72u16];
                    for idx in 72..120 {
                        if idx != 95 && idx != 72 {
                            v.push(idx as u16);
                        }
                    }
                    v
                }
                _ => {
                    let mut v = vec![0u16, 95, 72, 73, 74, 75, 77, 76, 79, 80];
                    for idx in 120..BodyShape::COUNT {
                        v.push(idx as u16);
                    }
                    v
                }
            };
            let gap = 6.0_f32;
            let cols = ((avail_w + gap) / 72.0).floor().clamp(4.0, 8.0) as usize;
            let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).clamp(48.0, 92.0);
            let card_h = 56.0_f32;
            ui.spacing_mut().item_spacing.y = gap;
            for row in items.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &item in row {
                        let selected = if item == 0 {
                            is_auto
                        } else {
                            cfg.mascot_idle_ai_buddy_shape as usize == item as usize
                        };
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(card_w, card_h),
                            if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                        );
                        if resp.clicked() {
                            cfg.mascot_idle_ai_buddy_shape = item as u8;
                            changed = true;
                        }
                        let fill = if selected {
                            accent
                        } else if resp.hovered() {
                            card_hover
                        } else {
                            card_idle
                        };
                        ui.painter().rect(
                            rect,
                            8.0,
                            fill,
                            if selected {
                                egui::Stroke::NONE
                            } else {
                                egui::Stroke::new(1.0_f32, card_stroke)
                            },
                            egui::StrokeKind::Inside,
                        );
                        let icon_card = Card::new(ui, rect.min, rect);
                        let mid_x = card_w * 0.5;
                        let mid_y = card_h * 0.37;
                        if item == 0 {
                            let c1 = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(BodyShape::Clawd, 0);
                            let c2 = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(BodyShape::Ollama, 0);
                            aora_face::draw_ai_agent_mascot(&icon_card, mid_x - 8.5, mid_y, 7.8, BodyShape::Clawd, aora_face::ClawdMood::Idle, 0.0, [0.0, 0.0], c1, None, false);
                            aora_face::draw_ai_agent_mascot(&icon_card, mid_x + 8.5, mid_y, 7.8, BodyShape::Ollama, aora_face::ClawdMood::Idle, 0.0, [0.0, 0.0], c2, None, false);
                            ui.painter().text(
                                egui::pos2(rect.center().x, rect.bottom() - 9.0),
                                egui::Align2::CENTER_CENTER,
                                crate::locale::tx("自动协同"),
                                egui::FontId::proportional(10.0),
                                if selected { egui::Color32::WHITE } else { text_idle },
                            );
                        } else {
                            let s = BodyShape(item as usize);
                            let body_r = (card_h * 0.23).clamp(9.5, 13.0);
                            let col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(s, cfg.ai_buddy_color_idx);
                            aora_face::draw_ai_agent_mascot(&icon_card, mid_x, mid_y, body_r, s, aora_face::ClawdMood::Idle, 0.0, [0.0, 0.0], col, None, false);
                            ui.painter().text(
                                egui::pos2(rect.center().x, rect.bottom() - 9.0),
                                egui::Align2::CENTER_CENTER,
                                crate::locale::tx(s.label_zh()),
                                egui::FontId::proportional(10.0),
                                if selected { egui::Color32::WHITE } else { text_idle },
                            );
                        }
                    }
                });
            }

            crate::extras::twinkle_card_break(ui);

            // 3) 原创桌宠 6 组专属调色盘（48 款 AI 品牌造型严格锁定官方原色）
            ui.label(egui::RichText::new(crate::locale::tx("原创桌宠配色")).size(13.0).strong().color(text_idle));
            ui.add_space(4.0);
            if !is_auto && preview_shape.is_original_ai_pet() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    let def_on = cfg.ai_buddy_color_idx == 0;
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(
                                egui::RichText::new(crate::locale::tx("默认原色"))
                                    .size(11.5)
                                    .color(if def_on { egui::Color32::WHITE } else { text_idle }),
                            )
                            .fill(if def_on { accent } else { card_idle })
                            .stroke(if def_on { egui::Stroke::NONE } else { egui::Stroke::new(1.0_f32, card_stroke) })
                            .corner_radius(13.0)
                            .min_size(egui::vec2(0.0, 26.0)),
                        )
                        .clicked()
                    {
                        cfg.ai_buddy_color_idx = 0;
                        changed = true;
                    }
                    for (idx, (sw_col, sw_name)) in super::ai_buddy_extras::AI_ORIGINAL_PET_PALETTE.iter().enumerate() {
                        let code = (idx + 1) as u8;
                        let on = cfg.ai_buddy_color_idx == code;
                        let label_txt = crate::locale::tx(sw_name);
                        let tw = ui.fonts(|f| f.layout_no_wrap(label_txt.clone(), egui::FontId::proportional(11.5), text_idle).size().x);
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2((tw + 30.0).max(74.0), 26.0),
                            if enabled { egui::Sense::click() } else { egui::Sense::hover() },
                        );
                        if resp.clicked() {
                            cfg.ai_buddy_color_idx = code;
                            changed = true;
                        }
                        let bg = if on {
                            accent
                        } else if resp.hovered() {
                            card_hover
                        } else {
                            card_idle
                        };
                        ui.painter().rect(
                            rect,
                            13.0,
                            bg,
                            if on { egui::Stroke::NONE } else { egui::Stroke::new(1.0_f32, card_stroke) },
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 5.0, *sw_col);
                        ui.painter().text(
                            egui::pos2(rect.left() + 21.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            label_txt,
                            egui::FontId::proportional(11.5),
                            if on { egui::Color32::WHITE } else { text_idle },
                        );
                    }
                });
            } else {
                ui.label(
                    egui::RichText::new(crate::locale::tx("AI 品牌形象保留官方原色；切换至「原创萌宠 (6)」可解锁 6 组专属配色"))
                        .size(11.5)
                        .color(weak_col),
                );
            }

            crate::extras::twinkle_card_break(ui);

            // 4) 3 档待机生活微动作节奏
            crate::extras::settings_control_row_right(ui, "待机生活微动作", |ui| {
                if crate::extras::settings_segmented(
                    ui,
                    &mut cfg.ai_buddy_idle_cadence,
                    &[
                        (0u8, "极简安静"),
                        (1, "舒缓 22s"),
                        (2, "灵动 14s"),
                    ],
                    84.0,
                ) {
                    changed = true;
                }
            });
            ui.label(
                egui::RichText::new(crate::locale::tx("AI 工作时立即切回工位道具，低电量节电自动静默"))
                    .size(11.5)
                    .color(weak_col),
            );
        }

        crate::extras::twinkle_card_break(ui);

        // 5) 独立轻量配饰槽（无论常驻或仅 AI 工作出场均可用）
        ui.label(egui::RichText::new(crate::locale::tx("轻量配饰槽")).size(13.0).strong().color(text_idle));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for (idx, lbl) in super::ai_buddy_extras::AI_ACCESSORY_LABELS.iter().enumerate() {
                let code = idx as u8;
                let on = cfg.ai_buddy_accessory == code;
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(
                            egui::RichText::new(crate::locale::tx(lbl))
                                .size(11.5)
                                .color(if on { egui::Color32::WHITE } else { text_idle }),
                        )
                        .fill(if on { accent } else { card_idle })
                        .stroke(if on { egui::Stroke::NONE } else { egui::Stroke::new(1.0_f32, card_stroke) })
                        .corner_radius(13.0)
                        .min_size(egui::vec2(0.0, 26.0)),
                    )
                    .clicked()
                {
                    cfg.ai_buddy_accessory = code;
                    changed = true;
                }
            }
        });
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_aora_shapes_keep_exact_classic_7_and_element_5() {
        assert_eq!(CURATED_CLASSIC_SHAPES.len(), 7);
        assert_eq!(CURATED_ELEMENT_SHAPES.len(), 5);
        for &idx in CURATED_CLASSIC_SHAPES.iter().chain(CURATED_ELEMENT_SHAPES.iter()) {
            assert!(idx < 72, "curated Aora index {idx} must be < 72");
        }
        let classic_labels: Vec<&str> = CURATED_CLASSIC_SHAPES
            .iter()
            .map(|&i| BodyShape::ALL[i].label_zh())
            .collect();
        assert_eq!(
            classic_labels,
            vec!["初代 islo", "麻薯", "圆形", "果冻", "胶囊", "云朵", "煤球"]
        );
        let elem_labels: Vec<&str> = CURATED_ELEMENT_SHAPES
            .iter()
            .map(|&i| BodyShape::ALL[i].label_zh())
            .collect();
        assert_eq!(
            elem_labels,
            vec!["星星", "月牙", "爱心", "幽灵", "四叶草"]
        );
    }
}
