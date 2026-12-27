//! 设置页「课程表」独立页面 — 深度对标 [拾光课程表 (ShiGuangSchedule)](https://github.com/XingHeYuZhuan/shiguangschedule) 桌面端与移动端体验。
//!
//! 四大核心模块：
//! 1. **周课表（Week Table）**：顶部周次胶囊 + 1~20 周矩阵弹窗快速跳转（带「本周」标记）+ 星期/真实日期表头 + 今日列高亮
//!    + 上午/下午/晚间分段 + 跨节次彩色圆角课程卡片 + 非本周课程灰显开关 + 点空白格快捷建课 / 点课程块即刻编辑。
//! 2. **今日课表 & 明日预告（Today & Tomorrow）**：按时间轴展示今日全部课程进度与状态，并内置拾光课程表特色的「明日课程预告」卡片。
//! 3. **全局课程管理 & 作息（Courses & Schedule）**：全部课程可视化卡片列表（快速增删改）、1~13 节作息时间编辑器、
//!    Excel 课表识别导入、课程文本批量添加、以及通用日历 `.ics` 导出。
//! 4. **课表岛与网格个性化（Customization）**：格子高度、圆角、不透明度、周起始日（周一/周日）、节假日免打扰与实时课表岛预览。

use crate::{
    auralsle_ai_status::{config, course, plugins},
    extras::{setting_row, settings_card, settings_label},
};
use chrono::{Datelike, Duration as ChronoDuration, Local};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::{Mutex, OnceLock};

const GUTTER: f32 = 58.0;
const HEADER_H: f32 = 44.0;
const SECTION_BREAK_H: f32 = 16.0;
const PERIODS: u32 = 13;
const DAYS_MON: [(&str, u32); 7] = [
    ("一", 1),
    ("二", 2),
    ("三", 3),
    ("四", 4),
    ("五", 5),
    ("六", 6),
    ("日", 7),
];
const DAYS_SUN: [(&str, u32); 7] = [
    ("日", 7),
    ("一", 1),
    ("二", 2),
    ("三", 3),
    ("四", 4),
    ("五", 5),
    ("六", 6),
];

/// 现代柔和 Fluent/Apple Calendar 课程色板（同一门课按名称稳定哈希取色）。
const COLORS: [Color32; 10] = [
    Color32::from_rgb(56, 152, 236),  // 晴空蓝
    Color32::from_rgb(45, 182, 128),  // 翡翠绿
    Color32::from_rgb(235, 162, 52),  // 琥珀金
    Color32::from_rgb(154, 114, 240), // 暮光紫
    Color32::from_rgb(236, 98, 124),  // 珊瑚玫
    Color32::from_rgb(42, 178, 206),  // 冰川青
    Color32::from_rgb(226, 112, 178), // 樱霞粉
    Color32::from_rgb(68, 182, 164),  // 鼠尾草青
    Color32::from_rgb(112, 128, 240), // 星云靛
    Color32::from_rgb(232, 126, 86),  // 暖杏橘
];

fn course_color(name: &str) -> Color32 {
    let h = name
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
    COLORS[(h as usize) % COLORS.len()]
}

fn course_color_for(row: &course::CourseRow) -> Color32 {
    if !row.color.trim().is_empty() {
        if let Some([r, g, b, _]) = plugins::parse_hex_rgba(&row.color) {
            return Color32::from_rgb(r, g, b);
        }
    }
    course_color(&row.name)
}

const COURSE_COLOR_HEXES: [&str; 10] = [
    "#3898EC", "#2DB680", "#EBA234", "#9A72F0", "#EC627C",
    "#2AB2CE", "#E270B2", "#44B6A4", "#7080F0", "#E87E56",
];

fn dim_text(ui: &egui::Ui) -> Color32 {
    if ui.ctx().style().visuals.dark_mode {
        Color32::from_gray(172)
    } else {
        Color32::from_gray(90)
    }
}

fn primary_text(ui: &egui::Ui) -> Color32 {
    if ui.ctx().style().visuals.dark_mode {
        Color32::WHITE
    } else {
        Color32::from_rgb(30, 34, 42)
    }
}

fn course_skin(ui: &egui::Ui) -> crate::extras::SettingsSkinTheme {
    crate::extras::current_settings_skin_theme(ui.ctx())
}

fn color_field_row(ui: &mut egui::Ui, label: &str, hex: &mut String) {
    let parsed = plugins::parse_hex_rgba(hex).unwrap_or([255, 255, 255, 255]);
    let mut rgba = egui::Color32::from_rgba_unmultiplied(parsed[0], parsed[1], parsed[2], parsed[3]);
    ui.allocate_ui_with_layout(
        egui::vec2(52.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(egui::RichText::new(format!("{}:", crate::locale::tx(label))).size(11.5).strong());
        },
    );
    ui.allocate_ui_with_layout(
        egui::vec2(34.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().interact_size = egui::vec2(32.0, 22.0);
            if egui::color_picker::color_edit_button_srgba(
                ui,
                &mut rgba,
                egui::color_picker::Alpha::OnlyBlend,
            )
            .changed()
            {
                *hex = if rgba.a() == 255 {
                    format!("#{:02X}{:02X}{:02X}", rgba.r(), rgba.g(), rgba.b())
                } else {
                    format!("#{:02X}{:02X}{:02X}{:02X}", rgba.r(), rgba.g(), rgba.b(), rgba.a())
                };
            }
        },
    );
    ui.allocate_ui_with_layout(
        egui::vec2(84.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_sized([82.0, 22.0], egui::TextEdit::singleline(hex).vertical_align(egui::Align::Center));
        },
    );
    let mut a_pct = ((rgba.a() as f32 / 255.0) * 100.0).round() as u8;
    ui.allocate_ui_with_layout(
        egui::vec2(64.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui
                .add_sized(
                    [62.0, 22.0],
                    egui::DragValue::new(&mut a_pct).range(10..=100).prefix("A:").suffix("%"),
                )
                .changed()
            {
                let na = ((a_pct as f32 / 100.0) * 255.0).round().clamp(1.0, 255.0) as u8;
                *hex = if na == 255 {
                    format!("#{:02X}{:02X}{:02X}", rgba.r(), rgba.g(), rgba.b())
                } else {
                    format!("#{:02X}{:02X}{:02X}{:02X}", rgba.r(), rgba.g(), rgba.b(), na)
                };
            }
        },
    );
    let row_avail = crate::extras::layout_avail_w(ui);
    if row_avail >= 380.0 {
    ui.allocate_ui_with_layout(
        egui::vec2(150.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (p_lbl, p_hex, p_col) in [
                ("白", "#FFFFFF", Color32::from_rgb(245, 245, 250)),
                ("橙", "#FFBE5C", Color32::from_rgb(255, 190, 92)),
                ("蓝", "#57B6FF", Color32::from_rgb(87, 182, 255)),
                ("绿", "#34D399", Color32::from_rgb(52, 211, 153)),
                ("紫", "#C084FC", Color32::from_rgb(192, 132, 252)),
            ] {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
                if resp.clicked() {
                    *hex = p_hex.to_owned();
                }
                let is_cur = hex.trim().eq_ignore_ascii_case(p_hex);
                ui.painter().rect_filled(rect, 5.5, p_col);
                if is_cur || resp.hovered() {
                    let ring_col = if is_cur {
                        plugins::active_accent_color()
                    } else {
                        primary_text(ui)
                    };
                    ui.painter().rect_stroke(
                        rect,
                        5.5,
                        egui::Stroke::new(if is_cur { 1.5_f32 } else { 1.0_f32 }, ring_col),
                        egui::StrokeKind::Inside,
                    );
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    p_lbl,
                    egui::FontId::proportional(10.5),
                    Color32::from_rgb(32, 32, 32),
                );
            }
        },
    );
    }
}

#[allow(dead_code)]
fn size_field_unused() {}
#[allow(dead_code)]
fn color_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(format!("{}:", crate::locale::tx(label))).size(11.2).strong());
        crate::extras::rgba_color_picker_inline(ui, label, value);
        for (name, hex) in [
            ("白", "#FFFFFFFF"),
            ("橙", "#FFBE5CFF"),
            ("蓝", "#57B6FFFF"),
            ("绿", "#6BE2A2FF"),
            ("紫", "#C79BFFFF"),
        ] {
            if ui.small_button(name).clicked() {
                *value = hex.to_owned();
            }
        }
    });
}

#[allow(dead_code)]
fn size_field(ui: &mut egui::Ui, label: &str, value: &mut f32) {
    ui.label(egui::RichText::new(crate::locale::tx(label)).size(11.0));
    ui.add(egui::DragValue::new(value).range(6.0..=32.0).speed(0.5));
}

/// 课程岛样式可视化选择卡片（微缩线框示意 + 标题 + 一句话描述）。
#[allow(clippy::too_many_arguments)]
fn draw_course_style_card(
    ui: &mut egui::Ui,
    w: f32,
    h: f32,
    style_id: u8,
    active: bool,
    title: &str,
    subtitle: &str,
    acc: Color32,
    skin: &crate::extras::SettingsSkinTheme,
    dark: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter_at(rect);

    let bg = if active {
        Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 34 } else { 22 })
    } else if hovered {
        crate::paint::mix(skin.bg_ctrl, acc, 0.14)
    } else {
        skin.bg_ctrl
    };
    let border = if active {
        acc
    } else if hovered {
        crate::paint::mix(skin.border, acc, 0.4)
    } else {
        skin.border
    };
    p.rect_filled(rect, 10.0, bg);
    p.rect_stroke(
        rect,
        10.0,
        Stroke::new(if active { 1.6_f32 } else { 0.9_f32 }, border),
        egui::StrokeKind::Inside,
    );

    // 顶部微缩线框画布
    let thumb = Rect::from_min_size(
        Pos2::new(rect.left() + 8.0, rect.top() + 8.0),
        Vec2::new((w - 16.0).max(40.0), 34.0),
    );
    let thumb_bg = if dark {
        Color32::from_rgba_unmultiplied(15, 18, 26, 210)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 220)
    };
    let bar_pri = if dark { Color32::from_white_alpha(175) } else { Color32::from_rgba_unmultiplied(30, 41, 59, 170) };
    let bar_dim = if dark { Color32::from_white_alpha(64) } else { Color32::from_rgba_unmultiplied(30, 41, 59, 64) };
    let bar_acc = if active { acc } else { crate::paint::mix(acc, bar_pri, 0.35) };
    p.rect_filled(thumb, 6.0, thumb_bg);

    match style_id {
        0 => {
            // 经典时钟：左侧大块时间 + 右侧双行信息 + 底部细进度条
            p.rect_filled(
                Rect::from_min_size(Pos2::new(thumb.left() + 6.0, thumb.top() + 7.0), Vec2::new(22.0, 14.0)),
                3.0,
                bar_acc,
            );
            let rx = thumb.left() + 33.0;
            let rw = (thumb.right() - 6.0 - rx).max(16.0);
            p.rect_filled(Rect::from_min_size(Pos2::new(rx, thumb.top() + 8.0), Vec2::new(rw, 5.0)), 2.5, bar_pri);
            p.rect_filled(Rect::from_min_size(Pos2::new(rx, thumb.top() + 16.0), Vec2::new(rw * 0.72, 4.0)), 2.0, bar_dim);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 6.0, thumb.bottom() - 7.0), Vec2::new((thumb.width() - 12.0) * 0.65, 2.5)), 1.25, bar_acc);
        }
        1 => {
            // 灵动模板：三行可编辑块 + 虚线分割感
            let rw = (thumb.width() - 14.0).max(18.0);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 7.0, thumb.top() + 6.0), Vec2::new(rw * 0.56, 4.5)), 2.0, bar_pri);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.right() - 7.0 - rw * 0.28, thumb.top() + 6.0), Vec2::new(rw * 0.28, 4.5)), 2.0, bar_acc);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 7.0, thumb.top() + 13.5), Vec2::new(rw * 0.44, 3.5)), 1.75, bar_dim);
            p.line_segment(
                [Pos2::new(thumb.left() + 7.0, thumb.top() + 20.5), Pos2::new(thumb.right() - 7.0, thumb.top() + 20.5)],
                Stroke::new(0.8_f32, bar_dim),
            );
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 7.0, thumb.top() + 24.0), Vec2::new(rw * 0.4, 4.0)), 2.0, bar_acc);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.right() - 7.0 - rw * 0.3, thumb.top() + 24.0), Vec2::new(rw * 0.3, 4.0)), 2.0, bar_dim);
        }
        _ => {
            // 双栏看板：顶部双色胶囊 + 中部大圆角卡 + 底部进度条与徽章
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 6.0, thumb.top() + 5.0), Vec2::new(22.0, 5.0)), 2.5, bar_acc);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.right() - 28.0, thumb.top() + 5.0), Vec2::new(22.0, 5.0)), 2.5, Color32::from_rgb(245, 180, 76));
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 6.0, thumb.top() + 12.5), Vec2::new(thumb.width() - 12.0, 11.5)), 3.0, bar_dim);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 10.0, thumb.top() + 16.0), Vec2::new((thumb.width() - 24.0) * 0.65, 4.0)), 2.0, bar_pri);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.left() + 6.0, thumb.bottom() - 6.5), Vec2::new((thumb.width() - 32.0) * 0.6, 2.5)), 1.25, bar_acc);
            p.rect_filled(Rect::from_min_size(Pos2::new(thumb.right() - 22.0, thumb.bottom() - 7.5), Vec2::new(16.0, 4.5)), 2.25, bar_acc);
        }
    }

    if active {
        p.circle_filled(Pos2::new(rect.left() + 12.0, rect.top() + 54.0), 2.8, acc);
    }
    let title_x = if active { rect.left() + 19.0 } else { rect.left() + 10.0 };
    p.text(
        Pos2::new(title_x, rect.top() + 54.0),
        Align2::LEFT_CENTER,
        crate::locale::tx(title),
        FontId::proportional(11.8),
        if active {
            if dark { Color32::WHITE } else { Color32::from_rgb(15, 23, 42) }
        } else {
            if dark { Color32::from_gray(225) } else { Color32::from_rgb(40, 48, 60) }
        },
    );
    p.text(
        Pos2::new(rect.left() + 10.0, rect.top() + 70.0),
        Align2::LEFT_CENTER,
        ellipsis(&crate::locale::tx(subtitle), w - 18.0, 9.5),
        FontId::proportional(9.5),
        if dark { Color32::from_gray(152) } else { Color32::from_gray(104) },
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Fluent 滑条行：左侧标题 + 中间无默认文本框的平滑滑条 + 右侧等宽数值胶囊。
fn course_slider_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    value_text: String,
    skin: &crate::extras::SettingsSkinTheme,
    text_pri: Color32,
) -> bool {
    let mut changed = false;
    let total_w = crate::extras::layout_avail_w(ui).max(200.0);
    let slider_w = (total_w - 178.0).clamp(80.0, 280.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(96.0, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(crate::locale::tx(label)).size(12.5).color(text_pri));
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(58.0, 22.0), egui::Sense::hover());
            ui.painter().rect_filled(pill_rect, 6.0, skin.bg_ctrl);
            ui.painter().rect_stroke(
                pill_rect,
                6.0,
                Stroke::new(0.8_f32, skin.border),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                value_text,
                FontId::monospace(10.5),
                text_pri,
            );
            ui.add_space(6.0);
            ui.spacing_mut().slider_width = slider_w;
            if ui.add(egui::Slider::new(value, range).show_value(false)).changed() {
                changed = true;
            }
        });
    });
    changed
}

/// 紧凑圆角字号微调控件块（标签在左、数值拖拽框在右）。
fn course_size_chip(
    ui: &mut egui::Ui,
    w: f32,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    skin: &crate::extras::SettingsSkinTheme,
    text_dim: Color32,
) {
    egui::Frame::new()
        .fill(skin.bg_ctrl)
        .stroke(Stroke::new(0.9_f32, skin.border))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width((w - 18.0).max(60.0));
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(crate::locale::tx(label)).size(11.0).color(text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_sized(
                        [50.0, 20.0],
                        egui::DragValue::new(value).range(range).speed(0.5).suffix(" pt"),
                    );
                });
            });
        });
}

#[derive(Clone)]
struct CourseEditorState {
    undo: Vec<crate::auralsle_ai_status::course_layout::CourseCustomLayout>,
    redo: Vec<crate::auralsle_ai_status::course_layout::CourseCustomLayout>,
    selected: u8,
    inspector_tab: usize,
    drag_before: Option<crate::auralsle_ai_status::course_layout::CourseCustomLayout>,
    drag_id: Option<u8>,
    drag_pos: (f32, f32),
}

impl Default for CourseEditorState {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            selected: crate::auralsle_ai_status::course_layout::EL_TITLE,
            inspector_tab: 0,
            drag_before: None,
            drag_id: None,
            drag_pos: (0.0, 0.0),
        }
    }
}

/// 课程岛「灵动模板」可视自定义编辑器（参考音乐岛编辑器：预设 / 撤销重做 / 网格拖拽画布 / 三栏检查器）。
fn apply_course_mutation(
    layout: &mut crate::auralsle_ai_status::course_layout::CourseCustomLayout,
    ed: &mut CourseEditorState,
    mutated: &mut bool,
    f: impl FnOnce(&mut crate::auralsle_ai_status::course_layout::CourseCustomLayout),
) {
    let before = layout.clone();
    f(layout);
    if *layout != before {
        ed.undo.push(before);
        if ed.undo.len() > 60 {
            ed.undo.remove(0);
        }
        ed.redo.clear();
        *mutated = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_course_custom_editor(
    ui: &mut egui::Ui,
    cfg: &mut config::Config,
    preview_mode: u8,
    acc: Color32,
    skin: &crate::extras::SettingsSkinTheme,
    dark: bool,
    text_pri: Color32,
    text_dim: Color32,
) {
    use crate::auralsle_ai_status::course_layout::*;
    let state_id = egui::Id::new("auralsle_course_editor_state");
    let mut ed = ui.ctx().data(|d| d.get_temp::<CourseEditorState>(state_id)).unwrap_or_default();
    let mut layout = CourseCustomLayout::from_setting(&cfg.course_layout);
    let mut mutated = false;

    // 顶栏：预设 + 撤销 / 重做 / 恢复默认
    let bar_w = crate::extras::layout_avail_w(ui).max(200.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(bar_w);
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        ui.label(egui::RichText::new(crate::locale::tx("模板预设")).size(12.0).strong().color(text_pri));
        for (lbl, preset) in [
            ("均衡卡片", CourseCustomLayout::preset_balanced()),
            ("极简专注", CourseCustomLayout::preset_minimal()),
            ("紧凑效率", CourseCustomLayout::preset_compact()),
        ] {
            let is_active = layout == preset;
            let btn = egui::Button::new(
                egui::RichText::new(crate::locale::tx(lbl))
                    .size(11.0)
                    .color(if is_active { Color32::WHITE } else { text_pri }),
            )
            .fill(if is_active { acc } else { skin.bg_ctrl })
            .stroke(Stroke::new(0.9_f32, if is_active { acc } else { skin.border }))
            .corner_radius(7.0);
            if ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let target = preset.clone();
                apply_course_mutation(&mut layout, &mut ed, &mut mutated, |l| *l = target);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if ui.button(crate::locale::tx("恢复默认")).clicked() {
                let def = CourseCustomLayout::preset_balanced();
                apply_course_mutation(&mut layout, &mut ed, &mut mutated, |l| *l = def);
            }
            if ui.add_enabled(!ed.redo.is_empty(), egui::Button::new(crate::locale::tx("重做"))).clicked() {
                if let Some(next) = ed.redo.pop() {
                    ed.undo.push(layout.clone());
                    layout = next;
                    mutated = true;
                }
            }
            if ui.add_enabled(!ed.undo.is_empty(), egui::Button::new(crate::locale::tx("撤销"))).clicked() {
                if let Some(prev) = ed.undo.pop() {
                    ed.redo.push(layout.clone());
                    layout = prev;
                    mutated = true;
                }
            }
        });
    });

    ui.add_space(8.0);
    let avail = crate::extras::layout_avail_w(ui).max(220.0);
    let split = avail >= 480.0;
    let col_gap = 12.0_f32;
    let left_w = if split { ((avail - col_gap) * 0.56).max(260.0) } else { avail };
    let right_w = if split { (avail - col_gap - left_w).max(196.0) } else { avail };

    let sample_alert = crate::auralsle_ai_status::ui::sample_course_alert(cfg, preview_mode);

    if split {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = col_gap;
            ui.vertical(|ui| {
                ui.set_width(left_w);
                draw_course_editor_canvas(ui, left_w, cfg, &sample_alert, &mut layout, &mut ed, &mut mutated, skin, dark, text_dim);
            });
            ui.vertical(|ui| {
                ui.set_width(right_w);
                draw_course_editor_inspector(ui, right_w, &mut layout, &mut ed, &mut mutated, acc, skin, dark, text_pri, text_dim);
            });
        });
    } else {
        draw_course_editor_canvas(ui, left_w, cfg, &sample_alert, &mut layout, &mut ed, &mut mutated, skin, dark, text_dim);
        ui.add_space(8.0);
        draw_course_editor_inspector(ui, right_w, &mut layout, &mut ed, &mut mutated, acc, skin, dark, text_pri, text_dim);
    }

    if mutated {
        let encoded = layout.to_setting_string();
        cfg.course_layout = encoded.clone();
        cfg.course_show_sep = layout.show_sep;
        config::update(|c| {
            c.course_layout = encoded;
            c.course_show_sep = layout.show_sep;
        });
        course::invalidate();
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, ed));
}

#[allow(clippy::too_many_arguments)]
fn draw_course_editor_canvas(
    ui: &mut egui::Ui,
    cw: f32,
    cfg: &config::Config,
    sample_alert: &course::Alert,
    layout: &mut crate::auralsle_ai_status::course_layout::CourseCustomLayout,
    ed: &mut CourseEditorState,
    mutated: &mut bool,
    skin: &crate::extras::SettingsSkinTheme,
    dark: bool,
    text_dim: Color32,
) {
    use crate::auralsle_ai_status::course_layout::*;
    let grid_frame_bg = if dark { Color32::from_rgb(20, 23, 30) } else { Color32::from_rgb(236, 240, 246) };
    let scale = ((cw - 24.0) / COURSE_CARD_W).clamp(0.85, 1.48);
    let canvas_h = (COURSE_CARD_H * scale + 28.0).clamp(160.0, 242.0);
    let (canvas_r, _) = ui.allocate_exact_size(egui::vec2(cw, canvas_h), egui::Sense::hover());
    let gp = ui.painter_at(canvas_r);
    gp.rect_filled(canvas_r, 10.0, grid_frame_bg);
    gp.rect_stroke(canvas_r, 10.0, Stroke::new(0.9_f32, skin.border), egui::StrokeKind::Inside);
    let grid_line = if dark { Color32::from_white_alpha(11) } else { Color32::from_black_alpha(11) };
    let step = 12.0_f32 * scale;
    let mut gx = canvas_r.left() + step;
    while gx < canvas_r.right() - 2.0 {
        gp.line_segment([Pos2::new(gx, canvas_r.top()), Pos2::new(gx, canvas_r.bottom())], Stroke::new(0.7_f32, grid_line));
        gx += step;
    }
    let mut gy = canvas_r.top() + step;
    while gy < canvas_r.bottom() - 2.0 {
        gp.line_segment([Pos2::new(canvas_r.left(), gy), Pos2::new(canvas_r.right(), gy)], Stroke::new(0.7_f32, grid_line));
        gy += step;
    }

    let card_rect = Rect::from_center_size(
        canvas_r.center(),
        Vec2::new(COURSE_CARD_W * scale, COURSE_CARD_H * scale),
    );
    let card = crate::paint::Card::new(ui, card_rect.min, canvas_r.intersect(ui.clip_rect()))
        .scaled(0.0, 0.0, scale);
    let r_corner = cfg.course_corner_r.clamp(4.0, 22.0);
    let alpha_u8 = ((cfg.course_card_alpha.clamp(30, 100) as f32 / 100.0) * 245.0) as u8;
    let base_bg = plugins::active_win_fill(alpha_u8)
        .unwrap_or_else(|| Color32::from_rgba_unmultiplied(26, 28, 36, alpha_u8));
    card.fill(0.0, 0.0, COURSE_CARD_W, COURSE_CARD_H, r_corner, base_bg);
    card.stroke(0.0, 0.0, COURSE_CARD_W, COURSE_CARD_H, r_corner, 0.85, Color32::from_white_alpha(26));

    let ev = crate::auralsle_ai_status::ui::draw_course_custom_card(
        &card,
        0.0,
        0.0,
        COURSE_CARD_W,
        COURSE_CARD_H,
        sample_alert,
        cfg,
        layout,
        true,
        Some(ed.selected),
        "course-editor-canvas",
    );
    if let Some(id) = ev.pressed_element {
        ed.selected = id;
    }
    if let Some((eid, delta, active)) = ev.dragged_element {
        let geom_now = layout.geometry(COURSE_CARD_W, COURSE_CARD_H);
        if active && (delta.x != 0.0 || delta.y != 0.0) {
            if ed.drag_id != Some(eid) {
                let cur_r = geom_now.slots[eid as usize];
                ed.drag_id = Some(eid);
                ed.drag_before = Some(layout.clone());
                ed.drag_pos = (cur_r.x, cur_r.y);
            }
            if ed.drag_id == Some(eid) {
                ed.drag_pos.0 += delta.x;
                ed.drag_pos.1 += delta.y;
                layout.set_element(eid, ed.drag_pos.0, ed.drag_pos.1, None);
                *mutated = true;
            }
        } else if !active && ed.drag_id == Some(eid) {
            if let Some(before) = ed.drag_before.take() {
                if *layout != before {
                    ed.undo.push(before);
                    if ed.undo.len() > 60 {
                        ed.undo.remove(0);
                    }
                    ed.redo.clear();
                }
            }
            ed.drag_id = None;
        }
    }

    let geom_after = layout.geometry(COURSE_CARD_W, COURSE_CARD_H);
    let sr = geom_after.slots[ed.selected as usize];
    ui.add_space(4.0);
    let readout = if sr.is_visible() {
        format!(
            "{} · X {:.0} / Y {:.0} / W {:.0} px",
            crate::locale::tx(element_label(ed.selected)),
            sr.x,
            sr.y,
            sr.w
        )
    } else {
        format!(
            "{} · {}",
            crate::locale::tx(element_label(ed.selected)),
            crate::locale::tx("当前已隐藏")
        )
    };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::locale::tx("拖动元素按 4px 网格吸附")).size(10.5).color(text_dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(readout).monospace().size(10.2).color(text_dim));
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_course_editor_inspector(
    ui: &mut egui::Ui,
    iw: f32,
    layout: &mut crate::auralsle_ai_status::course_layout::CourseCustomLayout,
    ed: &mut CourseEditorState,
    mutated: &mut bool,
    acc: Color32,
    skin: &crate::extras::SettingsSkinTheme,
    dark: bool,
    text_pri: Color32,
    text_dim: Color32,
) {
    use crate::auralsle_ai_status::course_layout::*;
    egui::Frame::new()
        .fill(skin.bg_ctrl)
        .stroke(Stroke::new(0.9_f32, skin.border))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(10, 9))
        .show(ui, |ui| {
            let inner_w = (iw - 20.0).max(160.0);
            ui.set_width(inner_w);
            crate::extras::settings_segmented(
                ui,
                &mut ed.inspector_tab,
                &[(0usize, "元素"), (1usize, "模块"), (2usize, "排版")],
                ((inner_w - 8.0) / 3.0).floor().max(48.0),
            );
            ui.add_space(8.0);
            match ed.inspector_tab {
                0 => {
                    let sel = ed.selected;
                    let mut el_vis = layout.is_element_visible(sel);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(crate::locale::tx(element_label(sel))).size(12.5).strong().color(text_pri));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::extras::switch(ui, &mut el_vis) {
                                apply_course_mutation(layout, ed, mutated, |l| l.set_element_visible(sel, el_vis));
                            }
                            if layout.has_element_override(sel) {
                                if ui.small_button(crate::locale::tx("复位位置")).clicked() {
                                    apply_course_mutation(layout, ed, mutated, |l| l.reset_element(sel));
                                }
                            }
                        });
                    });
                    let geom_now = layout.geometry(COURSE_CARD_W, COURSE_CARD_H);
                    let cur_r = geom_now.slots[sel as usize];
                    if cur_r.is_visible() {
                        ui.add_space(4.0);
                        let mut px = cur_r.x;
                        let mut py = cur_r.y;
                        let mut pw = cur_r.w;
                        let px_txt = format!("{:.0} px", px);
                        if course_slider_row(ui, "横向位置", &mut px, 8.0..=(COURSE_CARD_W - 16.0), px_txt, skin, text_pri) {
                            apply_course_mutation(layout, ed, mutated, |l| l.set_element(sel, px, py, None));
                        }
                        let py_txt = format!("{:.0} px", py);
                        if course_slider_row(ui, "纵向位置", &mut py, 6.0..=(COURSE_CARD_H - 12.0), py_txt, skin, text_pri) {
                            apply_course_mutation(layout, ed, mutated, |l| l.set_element(sel, px, py, None));
                        }
                        if resizable(sel) {
                            let pw_txt = format!("{:.0} px", pw);
                            if course_slider_row(ui, "元素宽度", &mut pw, 36.0..=(COURSE_CARD_W - 16.0), pw_txt, skin, text_pri) {
                                apply_course_mutation(layout, ed, mutated, |l| l.set_element(sel, px, py, Some(pw)));
                            }
                        }
                    }
                    ui.add_space(6.0);
                    let chip_w = ((inner_w - 6.0) * 0.5).floor().max(68.0);
                    for pair in ALL_ELEMENT_IDS.chunks(2) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for &eid in pair {
                                let on = ed.selected == eid;
                                let vis = layout.is_element_visible(eid);
                                let (cr, resp) = ui.allocate_exact_size(Vec2::new(chip_w, 24.0), egui::Sense::click());
                                let bg = if on {
                                    Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 46 } else { 30 })
                                } else if resp.hovered() {
                                    crate::paint::mix(skin.bg_card, acc, 0.14)
                                } else {
                                    skin.bg_card
                                };
                                ui.painter().rect_filled(cr, 6.0, bg);
                                ui.painter().rect_stroke(
                                    cr,
                                    6.0,
                                    Stroke::new(if on { 1.2_f32 } else { 0.8_f32 }, if on { acc } else { skin.border }),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    cr.center(),
                                    Align2::CENTER_CENTER,
                                    crate::locale::tx(element_label(eid)),
                                    FontId::proportional(10.6),
                                    if vis { text_pri } else { text_dim },
                                );
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    ed.selected = eid;
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
                1 => {
                    let mlen = layout.modules.len();
                    for idx in 0..mlen {
                        let kind = layout.modules[idx].kind;
                        let mut vis = layout.modules[idx].visible;
                        ui.horizontal(|ui| {
                            ui.set_width(inner_w);
                            if crate::extras::switch(ui, &mut vis) {
                                apply_course_mutation(layout, ed, mutated, |l| l.modules[idx].visible = vis);
                            }
                            ui.label(egui::RichText::new(crate::locale::tx(kind.label())).size(11.5).color(if vis { text_pri } else { text_dim }));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                if ui.add_enabled(idx + 1 < mlen, egui::Button::new("↓").small()).clicked() {
                                    apply_course_mutation(layout, ed, mutated, |l| l.move_module(idx, idx + 1));
                                }
                                if ui.add_enabled(idx > 0, egui::Button::new("↑").small()).clicked() {
                                    apply_course_mutation(layout, ed, mutated, |l| l.move_module(idx, idx - 1));
                                }
                            });
                        });
                        ui.add_space(3.0);
                    }
                }
                _ => {
                    ui.label(egui::RichText::new(crate::locale::tx("对齐方式")).size(11.5).strong().color(text_pri));
                    ui.add_space(3.0);
                    let mut al = layout.alignment;
                    if crate::extras::settings_segmented(
                        ui,
                        &mut al,
                        &[(0u8, "左对齐"), (1u8, "居中"), (2u8, "右对齐")],
                        ((inner_w - 8.0) / 3.0).floor().max(48.0),
                    ) {
                        apply_course_mutation(layout, ed, mutated, |l| l.alignment = al);
                    }
                    ui.add_space(6.0);
                    let mut gv = layout.gap;
                    let gv_txt = format!("{:.0} px", gv.round());
                    if course_slider_row(ui, "模块间距", &mut gv, 4.0..=14.0, gv_txt, skin, text_pri) {
                        apply_course_mutation(layout, ed, mutated, |l| l.gap = gv.round());
                    }
                    ui.add_space(6.0);
                    let mut badges = layout.show_badges;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(crate::locale::tx("胶囊标签风格")).size(11.8).color(text_pri));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::extras::switch(ui, &mut badges) {
                                apply_course_mutation(layout, ed, mutated, |l| l.show_badges = badges);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let mut sep = layout.show_sep;
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(crate::locale::tx("显示分隔虚线")).size(11.8).color(text_pri));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::extras::switch(ui, &mut sep) {
                                apply_course_mutation(layout, ed, mutated, |l| l.show_sep = sep);
                            }
                        });
                    });
                }
            }
        });
}

fn week_slot() -> &'static Mutex<(bool, u32)> {
    static WEEK: OnceLock<Mutex<(bool, u32)>> = OnceLock::new();
    WEEK.get_or_init(|| Mutex::new((false, 1)))
}

fn current_week() -> u32 {
    let Ok(mut w) = week_slot().lock() else { return 1 };
    if !w.0 {
        w.0 = true;
        w.1 = course::week_now();
    }
    w.1
}

fn set_week(v: u32) {
    if let Ok(mut w) = week_slot().lock() {
        w.0 = true;
        w.1 = v.max(1);
    }
}

fn ellipsis(text: &str, max_w: f32, size: f32) -> String {
    let mut out = String::new();
    let mut w = 0.0;
    for ch in text.chars() {
        let cw = if ch.is_ascii() { size * 0.56 } else { size };
        if w + cw > max_w - size * 0.6 {
            out.push('…');
            break;
        }
        out.push(ch);
        w += cw;
    }
    out
}

/// 设置页入口（拾光课程表四分栏工作台）。
pub fn draw_settings(ui: &mut egui::Ui) {
    // [最小窗口] 下限从 300 降到 200：窄窗真实可用宽度只有 237 时，300 的下限会把整页顶出面板右缘。
    let avail_w = crate::extras::layout_avail_w(ui).max(200.0);
    ui.set_width(avail_w);
    ui.set_max_width(avail_w);

    let mut cfg = config::get();
    let before = cfg.clone();
    let rows = course::rows();
    let real_week = course::week_now();
    let week = current_week();
    let acc = plugins::active_accent_color();

    // ── 顶部：拾光课程表 (ShiGuangSchedule) 状态摘要与四分栏导航 ──
    let tab_id = egui::Id::new("shiguang_course_subtab");
    let subtab: usize = ui.data(|d| d.get_temp::<usize>(tab_id)).unwrap_or(0).min(3);
    let pin_id = egui::Id::new("shiguang_course_pin_island");
    let pin_on_screen: bool = ui.data(|d| d.get_temp::<bool>(pin_id)).unwrap_or(true);



    // [修复需求 8：取消编辑课程岛时课程岛常驻屏幕的功能]
    let _ = (pin_id, pin_on_screen);
    crate::auralsle_ai_status::set_course_island_pin_preview(false);

    match subtab {
        // =========================================================================
        // 分栏 0：周课表总览（支持周次矩阵快速跳转、今日高亮、非本周灰显、点击直接编辑/新建）
        // =========================================================================
        0 => {
            settings_card(ui, |ui| {
                // [需求 4：采用 ShiGuangSchedule (拾光课程表 https://github.com/ShiGuangSchedule/shiguangschedule) 总览 UI]
                let picker_id = egui::Id::new("shiguang_week_matrix_open");
                let mut picker_open = ui.data(|d| d.get_temp::<bool>(picker_id)).unwrap_or(false);
                let today_nav = Local::now().date_naive();
                let monday_nav = today_nav
                    - ChronoDuration::days(today_nav.weekday().num_days_from_monday() as i64)
                    + ChronoDuration::days((week as i64 - real_week as i64) * 7);
                let sunday_nav = monday_nav + ChronoDuration::days(6);

                // 拾光课程表标志性顶栏：左端大号「第 N 周」+ 日期跨度 +「本周/非本周」胶囊标签，右端周次切换与周次矩阵按钮
                let skin = course_skin(ui);
                let text_pri = primary_text(ui);
                let dark = ui.ctx().style().visuals.dark_mode;
                let bar_w = crate::extras::layout_avail_w(ui);
                egui::Frame::new()
                    .fill(skin.bg_ctrl)
                    .stroke(Stroke::new(1.0_f32, skin.border))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width((bar_w - 26.0).max(160.0));
                        // [窄宽排版] 顶栏拆成「信息行 + 导航行」两段，窄窗下自动优雅折行。
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx(&format!("第 {week} 周")))
                                    .size(16.5)
                                    .strong()
                                    .color(text_pri),
                            );
                            let status_txt = if week == real_week {
                                "本周".to_owned()
                            } else {
                                format!("非本周 · 当前第{real_week}周")
                            };
                            let status_col = if week == real_week {
                                Color32::from_rgb(16, 185, 129)
                            } else {
                                Color32::from_rgb(245, 158, 11)
                            };
                            let badge_fg = if dark {
                                status_col
                            } else {
                                crate::paint::mix(status_col, Color32::BLACK, 0.25)
                            };
                            egui::Frame::new()
                                .fill(status_col.gamma_multiply(if dark { 0.22 } else { 0.14 }))
                                .stroke(Stroke::new(0.8_f32, badge_fg))
                                .corner_radius(5.0)
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx(&status_txt)).size(10.2).strong().color(badge_fg));
                                });
                            ui.label(
                                egui::RichText::new(format!(
                                    "{:04}/{:02}/{:02} – {:02}/{:02}",
                                    monday_nav.year(),
                                    monday_nav.month(),
                                    monday_nav.day(),
                                    sunday_nav.month(),
                                    sunday_nav.day()
                                ))
                                .size(11.0)
                                .color(dim_text(ui)),
                            );
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                            let nav_btn = |lbl: &str, active: bool| {
                                egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(lbl))
                                        .size(10.5)
                                        .strong()
                                        .color(if active { Color32::WHITE } else { text_pri }),
                                )
                                .fill(if active { acc } else { skin.bg_card })
                                .stroke(Stroke::new(1.0_f32, if active { acc } else { skin.border }))
                                .corner_radius(6.0)
                            };
                            if ui.add_sized([64.0, 22.0], nav_btn("‹ 上周", false)).clicked() {
                                set_week(week.saturating_sub(1).max(1));
                            }
                            if ui.add_sized([64.0, 22.0], nav_btn("下周 ›", false)).clicked() {
                                set_week((week + 1).min(25));
                            }
                            if week != real_week
                                && ui.add_sized([70.0, 22.0], nav_btn("回到本周", false)).clicked()
                            {
                                set_week(real_week);
                            }
                            let matrix_btn = nav_btn(
                                if picker_open { "周次矩阵 ▴" } else { "周次矩阵 ▾" },
                                picker_open,
                            );
                            if ui.add_sized([86.0, 22.0], matrix_btn).clicked() {
                                picker_open = !picker_open;
                                ui.data_mut(|d| d.insert_temp(picker_id, picker_open));
                            }
                            let mut edit_real = real_week;
                            if ui
                                .add_sized(
                                    [74.0, 22.0],
                                    egui::DragValue::new(&mut edit_real)
                                        .range(1..=25)
                                        .prefix("校周:")
                                        .suffix(crate::locale::tx("周")),
                                )
                                .on_hover_text(crate::locale::tx("直接拖拽或输入数字校准当前是第几教学周"))
                                .changed()
                            {
                                let _ = course::set_current_week_now(edit_real);
                                set_week(edit_real);
                            }
                        });
                    });

                // 点击顶部周次矩阵按钮弹出 1~20 周快速跳转网格（标记当前所在周）
                if picker_open {
                    ui.add_space(4.0);
                    egui::Frame::new()
                        .fill(skin.bg_ctrl)
                        .stroke(Stroke::new(1.0_f32, skin.border))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx("快速跳转周次（高亮色为本周）"))
                                    .size(10.5)
                                    .color(dim_text(ui)),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                                for w in 1..=20u32 {
                                    let is_cur = w == week;
                                    let is_real = w == real_week;
                                    let label = if is_real { format!("第{w}周★") } else { format!("第{w}周") };
                                    let fill = if is_cur {
                                        acc
                                    } else if is_real {
                                        crate::paint::mix(skin.bg_card, acc, if dark { 0.24 } else { 0.16 })
                                    } else {
                                        skin.bg_card
                                    };
                                    let stroke = if is_cur || is_real { acc } else { skin.border };
                                    let btn = egui::Button::new(
                                        egui::RichText::new(crate::locale::tx(&label))
                                            .size(10.5)
                                            .color(if is_cur { Color32::WHITE } else { text_pri }),
                                    )
                                    .fill(fill)
                                    .stroke(Stroke::new(1.0_f32, stroke))
                                    .corner_radius(5.0);
                                    if ui.add_sized([54.0, 22.0], btn).clicked() {
                                        set_week(w);
                                        ui.data_mut(|d| d.insert_temp(picker_id, false));
                                    }
                                }
                            });
                        });
                }

                let fit_id = egui::Id::new("shiguang_course_fit_screen");
                let mut fit_screen = ui.data(|d| d.get_temp::<bool>(fit_id)).unwrap_or(true);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                    crate::extras::fluent_chip_toggle(ui, &mut cfg.course_show_non_current, "非本周灰显");
                    if crate::extras::fluent_chip_toggle(ui, &mut fit_screen, "自适应一屏") {
                        ui.data_mut(|d| d.insert_temp(fit_id, fit_screen));
                    }
                    crate::extras::fluent_chip_toggle(ui, &mut cfg.course_show_weekend, "显示周末");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(crate::locale::tx("点课块编辑 · 点空格新建"))
                                .size(10.5)
                                .color(dim_text(ui)),
                        );
                    });
                });

                ui.add_space(4.0);
                if let Some(index) = draw_week_grid(ui, &rows, week, fit_screen) {
                    if let Ok(mut slot) = course::editor().lock() {
                        *slot = course::Editor::from_row(index, &rows[index]);
                    }
                }
            });

            settings_label(ui, "快捷课程编辑（点击上方课表格子自动联动）");
            settings_card(ui, |ui| draw_editor_form(ui, &rows));
        }

        // =========================================================================
        // 分栏 1：今日课表 & 明日预告（全宽双栏高密度卡片 + 顶部4维KPI概览 + 本周7日速览，彻底解决图七空间利用率低问题）
        // =========================================================================
        1 => {
            let today = Local::now().date_naive();
            let tomorrow = today + ChronoDuration::days(1);
            let today_wd = today.weekday().num_days_from_monday() as u32 + 1;
            let tom_wd = tomorrow.weekday().num_days_from_monday() as u32 + 1;
            let tom_week = if tom_wd == 1 { real_week + 1 } else { real_week };
            let periods = course::period_labels();
            let now_hm = Local::now().format("%H:%M").to_string();

            let mut today_list: Vec<(usize, &course::CourseRow)> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.weekday == today_wd && course::week_applies(&r.weeks, real_week))
                .collect();
            today_list.sort_by_key(|(_, r)| r.from);

            let mut tom_list: Vec<&course::CourseRow> = rows
                .iter()
                .filter(|r| r.weekday == tom_wd && course::week_applies(&r.weeks, tom_week))
                .collect();
            tom_list.sort_by_key(|r| r.from);

            let week_active_courses: Vec<&course::CourseRow> = rows
                .iter()
                .filter(|r| course::week_applies(&r.weeks, real_week))
                .collect();
            let week_total_periods: u32 = week_active_courses
                .iter()
                .map(|r| r.to.saturating_sub(r.from) + 1)
                .sum();

            // 1) 顶部四宫格 KPI 状态条（横向铺满整行）
            let kpis = [
                ("当前教学周", format!("第 {} 周", real_week), format!("周{} · {:02}/{:02}", DAYS_MON[(today_wd - 1) as usize].0, today.month(), today.day()), acc),
                ("☀ 今日课程", format!("{} 门课", today_list.len()), if today_list.is_empty() { "今日自由安排".into() } else { format!("首节 第{}节起", today_list[0].1.from) }, Color32::from_rgb(16, 185, 129)),
                ("明日预告", format!("{} 门课", tom_list.len()), format!("周{} · {:02}/{:02}", DAYS_MON[(tom_wd - 1) as usize].0, tomorrow.month(), tomorrow.day()), Color32::from_rgb(245, 158, 11)),
                ("本周总学时", format!("{} 节课", week_total_periods), format!("本周共 {} 门课", week_active_courses.len()), Color32::from_rgb(168, 85, 247)),
            ];
            let kpi_dark = ui.ctx().style().visuals.dark_mode;
            let kpi_skin = course_skin(ui);
            let kpi_pri = primary_text(ui);
            ui.columns(4, |cols| {
                for (i, (title, big, sub, col)) in kpis.iter().enumerate() {
                    let col_w = cols[i].available_width();
                    let label_col = if kpi_dark {
                        *col
                    } else {
                        crate::paint::mix(*col, Color32::BLACK, 0.28)
                    };
                    egui::Frame::new()
                        .fill(crate::paint::mix(kpi_skin.bg_ctrl, *col, if kpi_dark { 0.14 } else { 0.10 }))
                        .stroke(Stroke::new(1.0_f32, crate::paint::mix(kpi_skin.border, *col, 0.42)))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(&mut cols[i], |ui| {
                            ui.set_width((col_w - 22.0).max(52.0));
                            ui.label(egui::RichText::new(crate::locale::tx(title)).size(10.5).color(label_col).strong());
                            ui.label(egui::RichText::new(crate::locale::tx(&big)).size(16.0).strong().color(kpi_pri));
                            ui.label(egui::RichText::new(crate::locale::tx(&sub)).size(10.0).color(dim_text(ui)));
                        });
                }
            });

            ui.add_space(6.0);

            // 2) 左右双栏并排：「今日课表」与「明日课程预告」各占 50% 宽度，课程卡片内部全宽展开
            let render_course_card = |ui: &mut egui::Ui, r: &course::CourseRow, is_today: bool| {
                let st = periods.get(r.from.saturating_sub(1) as usize).map(|x| x.0.as_str()).unwrap_or("08:00");
                let et = periods.get(r.to.saturating_sub(1) as usize).map(|x| x.1.as_str()).unwrap_or("09:40");
                let (badge, bcol) = if !is_today {
                    ("明日待上", Color32::from_rgb(245, 158, 11))
                } else if now_hm.as_str() >= st && now_hm.as_str() <= et {
                    ("上课中", Color32::from_rgb(16, 185, 129))
                } else if now_hm.as_str() < st {
                    ("待上课", acc)
                } else {
                    ("已结束", Color32::from_gray(130))
                };
                let ccol = course_color_for(r);
                let dark = ui.ctx().style().visuals.dark_mode;
                let skin = course_skin(ui);
                let header_col = if dark { ccol } else { crate::paint::mix(ccol, Color32::BLACK, 0.28) };
                let card_w = ui.available_width();
                egui::Frame::new()
                    .fill(crate::paint::mix(skin.bg_ctrl, ccol, if dark { 0.14 } else { 0.11 }))
                    .stroke(Stroke::new(1.0_f32, crate::paint::mix(skin.border, ccol, if dark { 0.48 } else { 0.42 })))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width((card_w - 26.0).max(110.0));
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(crate::locale::tx(&format!("第 {}-{} 节 · {st}-{et}", r.from, r.to))).size(11.5).color(header_col).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new(format!("[{}]", crate::locale::tx(badge))).size(10.5).color(bcol).strong());
                            });
                        });
                        ui.label(egui::RichText::new(&r.name).size(14.0).strong());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}   {}   {}",
                                    if r.room.is_empty() { crate::locale::tx("未填教室") } else { r.room.clone() },
                                    if r.teacher.is_empty() { crate::locale::tx("未填教师") } else { r.teacher.clone() },
                                    crate::locale::tx(&format!("{}周", r.weeks))
                                ))
                                .size(11.0)
                                .color(dim_text(ui)),
                            );
                        });
                    });
                ui.add_space(4.0);
            };

            if avail_w >= 480.0 {
                ui.columns(2, |cols| {
                    settings_card(&mut cols[0], |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(crate::locale::tx(&format!("☀ 今日课表 · {}月{}日 (周{})", today.month(), today.day(), DAYS_MON[(today_wd - 1) as usize].0)))
                                .size(12.5)
                                .strong(),
                        );
                        crate::extras::twinkle_card_break(ui);
                        if today_list.is_empty() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(crate::locale::tx("今天没有安排课程，享受自由时光吧！")).size(12.5).strong());
                            ui.label(egui::RichText::new(crate::locale::tx("可前往「课程与作息」从 Excel 导入或新增课程。")).size(10.5).color(dim_text(ui)));
                            ui.add_space(6.0);
                        } else {
                            for (_, r) in &today_list {
                                render_course_card(ui, r, true);
                            }
                        }
                    });
                    settings_card(&mut cols[1], |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(crate::locale::tx(&format!("明日课程预告 · {}月{}日 (周{})", tomorrow.month(), tomorrow.day(), DAYS_MON[(tom_wd - 1) as usize].0)))
                                .size(12.5)
                                .strong(),
                        );
                        crate::extras::twinkle_card_break(ui);
                        if tom_list.is_empty() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(crate::locale::tx("✨ 明日无课 · 可以安心休息或自主安排复习")).size(12.5).strong());
                            ui.label(egui::RichText::new(crate::locale::tx("提前查看全周安排请见下方「本周 7 日课程矩阵」。")).size(10.5).color(dim_text(ui)));
                            ui.add_space(6.0);
                        } else {
                            for r in &tom_list {
                                render_course_card(ui, r, false);
                            }
                        }
                    });
                });
            } else {
                settings_label(ui, &format!("今日课表 · {}月{}日", today.month(), today.day()));
                settings_card(ui, |ui| {
                    if today_list.is_empty() {
                        ui.label(egui::RichText::new(crate::locale::tx("今天没有安排课程")).size(12.5).strong());
                    } else {
                        for (_, r) in &today_list {
                            render_course_card(ui, r, true);
                        }
                    }
                });
                settings_label(ui, &format!("明日课程预告 · {}月{}日", tomorrow.month(), tomorrow.day()));
                settings_card(ui, |ui| {
                    if tom_list.is_empty() {
                        ui.label(egui::RichText::new(crate::locale::tx("✨ 明日无课")).size(12.5).strong());
                    } else {
                        for r in &tom_list {
                            render_course_card(ui, r, false);
                        }
                    }
                });
            }

            // 3) 本周（周一 ~ 周日）全宽日程速览矩阵，充分利用下方与右侧空间
            settings_label(ui, &format!("本周 7 日课程速览（第 {} 周 · 点击任意课程可跳转编辑）", real_week));
            settings_card(ui, |ui| {
                ui.set_width(ui.available_width());
                let cols_n = if avail_w >= 620.0 { 4 } else { 2 };
                let active_days: Vec<(u32, &str)> = DAYS_MON
                    .iter()
                    .map(|&(n, w)| (w, n))
                    .collect();
                for chunk in active_days.chunks(cols_n) {
                    ui.columns(cols_n, |cols| {
                        for (c_idx, &(wd, wd_name)) in chunk.iter().enumerate() {
                            let is_td = wd == today_wd;
                            let mut day_courses: Vec<(usize, &course::CourseRow)> = rows
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| r.weekday == wd && course::week_applies(&r.weeks, real_week))
                                .collect();
                            day_courses.sort_by_key(|(_, r)| r.from);
                            let col_w = cols[c_idx].available_width();
                            let skin = course_skin(&cols[c_idx]);
                            let dark = cols[c_idx].ctx().style().visuals.dark_mode;
                            egui::Frame::new()
                                .fill(if is_td {
                                    crate::paint::mix(skin.bg_ctrl, acc, if dark { 0.16 } else { 0.11 })
                                } else {
                                    skin.bg_ctrl
                                })
                                .stroke(Stroke::new(1.0_f32, if is_td { acc } else { skin.border }))
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(&mut cols[c_idx], |ui| {
                                    ui.set_width((col_w - 18.0).max(56.0));
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!("周{}{}", wd_name, if is_td { " · 今天" } else { "" })))
                                                .size(11.0)
                                                .strong()
                                                .color(if is_td { acc } else { primary_text(ui) }),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(egui::RichText::new(crate::locale::tx(&format!("{}门", day_courses.len()))).size(10.0).color(dim_text(ui)));
                                        });
                                    });
                                    if day_courses.is_empty() {
                                        ui.label(egui::RichText::new(crate::locale::tx("无课")).size(10.5).color(dim_text(ui)));
                                    } else {
                                        for (row_idx, r) in day_courses {
                                            let ccol = course_color_for(r);
                                            let btn_txt = format!("{}-{}节 {}", r.from, r.to, ellipsis(&r.name, 96.0, 10.5));
                                            let chip_fill = crate::paint::mix(ccol, Color32::from_rgb(20, 24, 34), if dark { 0.18 } else { 0.08 });
                                            if ui
                                                .add(
                                                    egui::Button::new(egui::RichText::new(crate::locale::tx(&btn_txt)).size(10.2).color(Color32::WHITE))
                                                        .fill(chip_fill)
                                                        .corner_radius(5.0),
                                                )
                                                .on_hover_text(format!("{} ({}周)
{}
{}
点击在全局课程中编辑", r.name, r.weeks, r.room, r.teacher))
                                                .clicked()
                                            {
                                                if let Ok(mut slot) = course::editor().lock() {
                                                    *slot = course::Editor::from_row(row_idx, r);
                                                }
                                                ui.data_mut(|d| d.insert_temp(tab_id, 2usize));
                                            }
                                        }
                                    }
                                });
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        }

        // =========================================================================
        // 分栏 2：全局课程管理、作息时间表、ICS 导出与学期起始
        // =========================================================================
        2 => {
            settings_label(ui, "从 Excel 导入课表");
            settings_card(ui, |ui| {
                draw_excel_import(ui, &mut cfg);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::locale::tx("导出通用日历 (.ics)")).clicked() {
                        let dest = crate::model::config_dir().join("shiguang-courses.ics");
                        let mut status = course::import_status().lock().unwrap();
                        *status = match course::export_ics_to(&dest) {
                            Ok(n) => format!("已导出 {n} 节日程到 {}", dest.display()),
                            Err(e) => e,
                        };
                    }
                });
            });

            settings_label(ui, "课程编辑与快速添加");
            settings_card(ui, |ui| draw_editor_form(ui, &rows));

            settings_label(ui, "学期起始设置");
            settings_card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(crate::locale::tx("第 1 周周一")).size(12.0));
                    ui.add_sized(
                        egui::vec2(108.0, 22.0),
                        egui::TextEdit::singleline(&mut cfg.course_start).hint_text("2026-09-07"),
                    );
                    if ui.button(crate::locale::tx("应用开学日期")).clicked() {
                        let mut status = course::import_status().lock().unwrap();
                        *status = match course::set_semester_start(&cfg.course_start) {
                            Ok(()) => "学期起始已更新，周次立刻重算".to_owned(),
                            Err(e) => e,
                        };
                    }
                });
            });

            // 13 节作息时间表折叠编辑器
            settings_label(ui, "作息时间表（1 ~ 13 节上下课时间绑定）");
            settings_card(ui, |ui| {
                let period_id = egui::Id::new("shiguang_periods_draft");
                let mut draft = ui
                    .data(|d| d.get_temp::<Vec<(String, String)>>(period_id))
                    .unwrap_or_else(course::period_labels);
                if draft.len() < 13 {
                    draft = course::period_labels();
                }
                egui::CollapsingHeader::new(crate::locale::tx("点击展开编辑第 1 ~ 13 节作息时间"))
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            ui.label(egui::RichText::new(crate::locale::tx("常用预设")).size(11.0).color(dim_text(ui)));
                            let presets: [(&str, [(&str, &str); 13]); 3] = [
                                ("45分标准 (08:00)", [
                                    ("08:00", "08:45"), ("08:55", "09:40"), ("10:00", "10:45"), ("10:55", "11:40"),
                                    ("12:45", "13:30"), ("13:30", "14:15"), ("14:30", "15:15"), ("15:25", "16:10"),
                                    ("16:30", "17:15"), ("17:25", "18:10"), ("19:00", "19:45"), ("19:55", "20:40"),
                                    ("20:50", "21:35"),
                                ]),
                                ("50分连排 (08:00)", [
                                    ("08:00", "08:50"), ("09:00", "09:50"), ("10:10", "11:00"), ("11:10", "12:00"),
                                    ("14:00", "14:50"), ("15:00", "15:50"), ("16:10", "17:00"), ("17:10", "18:00"),
                                    ("19:00", "19:50"), ("20:00", "20:50"), ("21:00", "21:50"), ("22:00", "22:50"),
                                    ("23:00", "23:45"),
                                ]),
                                ("早八半 (08:30)", [
                                    ("08:30", "09:15"), ("09:20", "10:05"), ("10:25", "11:10"), ("11:15", "12:00"),
                                    ("14:00", "14:45"), ("14:50", "15:35"), ("15:55", "16:40"), ("16:45", "17:30"),
                                    ("18:30", "19:15"), ("19:20", "20:05"), ("20:15", "21:00"), ("21:05", "21:50"),
                                    ("21:55", "22:40"),
                                ]),
                            ];
                            for (plbl, arr) in presets {
                                if ui.small_button(crate::locale::tx(plbl)).clicked() {
                                    draft = arr.iter().map(|&(a, b)| (a.to_owned(), b.to_owned())).collect();
                                    let mut status = course::import_status().lock().unwrap();
                                    *status = match course::save_periods(&draft) {
                                        Ok(m) => m,
                                        Err(e) => e,
                                    };
                                }
                            }
                        });
                        ui.add_space(4.0);
                        for (idx, (st, et)) in draft.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("第 {:>2} 节", idx + 1))).size(11.0));
                                ui.add_sized([58.0, 20.0], egui::TextEdit::singleline(st));
                                ui.label("—");
                                ui.add_sized([58.0, 20.0], egui::TextEdit::singleline(et));
                            });
                        }
                        if ui.button(crate::locale::tx("保存作息时间表")).clicked() {
                            let mut status = course::import_status().lock().unwrap();
                            *status = match course::save_periods(&draft) {
                                Ok(m) => m,
                                Err(e) => e,
                            };
                        }
                    });
                ui.data_mut(|d| d.insert_temp(period_id, draft));
            });
        }

        // =========================================================================
        // 分栏 3：课程岛设计工坊（1:1 实时预览舞台 + 样式卡片 + 配色预设 + 提醒与网格）
        // =========================================================================
        _ => {
            let skin = course_skin(ui);
            let dark = ui.ctx().style().visuals.dark_mode;
            let text_pri = primary_text(ui);
            let text_dim = dim_text(ui);
            let preview_id = egui::Id::new("shiguang_course_preview_mode");
            let mut preview_mode = ui.data(|d| d.get_temp::<u8>(preview_id)).unwrap_or(0).min(2);

            // ── 1. 课程岛实时预览与 4 款样式卡片（灵动模板直接使用单一可拖拽画布，消除双画布堆叠） ──
            settings_label(ui, "课程岛设计工坊");
            settings_card(ui, |ui| {
                if cfg.course_style == 1 {
                    draw_course_custom_editor(ui, &mut cfg, preview_mode, acc, &skin, dark, text_pri, text_dim);
                } else {
                    let head_w = crate::extras::layout_avail_w(ui);
                    ui.horizontal_wrapped(|ui| {
                        ui.set_max_width(head_w);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(crate::locale::tx("实时预览")).size(13.5).strong().color(text_pri));
                            ui.label(
                                egui::RichText::new(crate::locale::tx("所见即所得 · 实时同步桌面课程岛"))
                                    .size(11.0)
                                    .color(text_dim),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let reset_btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("恢复默认"))
                                        .size(11.5)
                                        .color(text_dim),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, skin.border))
                                .corner_radius(7.0),
                            );
                            if reset_btn.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                config::reset_course_style(&mut cfg);
                                course::invalidate();
                                ui.ctx().request_repaint();
                            }
                            crate::extras::settings_segmented(
                                ui,
                                &mut preview_mode,
                                &[(0u8, "实时"), (1u8, "课前"), (2u8, "上课中")],
                                54.0,
                            );
                        });
                    });
                    ui.data_mut(|d| d.insert_temp(preview_id, preview_mode));
                    ui.add_space(6.0);
                    crate::auralsle_ai_status::ui::draw_course_preview_studio(ui, &cfg, preview_mode);
                }

                ui.add_space(10.0);
                if cfg.course_style == 2 {
                    cfg.course_style = 3;
                    config::update(|c| c.course_style = 3);
                }
                let styles: [(u8, &str, &str); 3] = [
                    (0, "经典时钟", "大字时间 · 清爽直观"),
                    (1, "灵动模板", "可视拖拽 · 自由排版"),
                    (3, "双栏看板", "信息全景 · 双色标签"),
                ];
                let cards_w = crate::extras::layout_avail_w(ui).max(200.0);
                let cols = if cards_w >= 360.0 { 3usize } else { 1usize };
                let gap = 8.0_f32;
                let card_w = ((cards_w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(96.0);
                let card_h = 84.0_f32;
                let prev_c_style = cfg.course_style;
                for row in styles.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &(sid, title, subtitle) in row {
                            let active = cfg.course_style == sid;
                            if draw_course_style_card(ui, card_w, card_h, sid, active, title, subtitle, acc, &skin, dark) {
                                cfg.course_style = sid;
                            }
                        }
                    });
                    if cols == 1 {
                        ui.add_space(gap);
                    }
                }
                if cfg.course_style != prev_c_style {
                    let ns = cfg.course_style;
                    config::update(|c| c.course_style = ns);
                    course::invalidate();
                    ui.ctx().request_repaint();
                }
            });

            // ── 2. 配色预设与形态排版 ──
            settings_label(ui, "配色与卡片形态");
            settings_card(ui, |ui| {
                ui.label(egui::RichText::new(crate::locale::tx("一键配色预设")).size(12.5).strong().color(text_pri));
                ui.add_space(6.0);
                let presets: [(&str, &str, &str, &str, &str); 5] = [
                    ("默认冰蓝", "#9BB6FF", "#FFFFFF", "#FFBE5C", "#57B6FF"),
                    ("琥珀暖阳", "#FCD34D", "#FFFBEB", "#FB923C", "#F59E0B"),
                    ("翡翠极光", "#6EE7B7", "#F0FDF4", "#38BDF8", "#34D399"),
                    ("星云暮紫", "#C4B5FD", "#FAF5FF", "#F472B6", "#A855F7"),
                    ("极简素白", "#CBD5E1", "#FFFFFF", "#94A3B8", "#E2E8F0"),
                ];
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(7.0, 6.0);
                    for (pname, p_time, p_title, p_place, p_acc) in presets {
                        let is_cur = cfg.course_time_color.trim().eq_ignore_ascii_case(p_time)
                            && cfg.course_title_color.trim().eq_ignore_ascii_case(p_title)
                            && cfg.course_place_color.trim().eq_ignore_ascii_case(p_place)
                            && cfg.course_accent_color.trim().eq_ignore_ascii_case(p_acc);
                        let c1 = plugins::parse_hex_rgba(p_acc).map_or(acc, |[r, g, b, _]| Color32::from_rgb(r, g, b));
                        let c2 = plugins::parse_hex_rgba(p_place).map_or(Color32::WHITE, |[r, g, b, _]| Color32::from_rgb(r, g, b));
                        let c3 = plugins::parse_hex_rgba(p_time).map_or(Color32::GRAY, |[r, g, b, _]| Color32::from_rgb(r, g, b));
                        let label_txt = crate::locale::tx(pname);
                        let pill_w = 96.0_f32;
                        let pill_h = 30.0_f32;
                        let (pr, resp) = ui.allocate_exact_size(egui::vec2(pill_w, pill_h), egui::Sense::click());
                        let fill = if is_cur {
                            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 42 } else { 28 })
                        } else if resp.hovered() {
                            crate::paint::mix(skin.bg_ctrl, acc, 0.14)
                        } else {
                            skin.bg_ctrl
                        };
                        let stroke_col = if is_cur { acc } else { skin.border };
                        ui.painter().rect_filled(pr, 8.0, fill);
                        ui.painter().rect_stroke(
                            pr,
                            8.0,
                            Stroke::new(if is_cur { 1.4_f32 } else { 0.9_f32 }, stroke_col),
                            egui::StrokeKind::Inside,
                        );
                        for (di, col) in [c1, c2, c3].into_iter().enumerate() {
                            ui.painter().circle_filled(
                                Pos2::new(pr.left() + 12.0 + di as f32 * 7.5, pr.center().y),
                                4.0,
                                col,
                            );
                        }
                        ui.painter().text(
                            Pos2::new(pr.left() + 36.0, pr.center().y),
                            Align2::LEFT_CENTER,
                            label_txt,
                            FontId::proportional(11.0),
                            text_pri,
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            cfg.course_time_color = p_time.to_owned();
                            cfg.course_title_color = p_title.to_owned();
                            cfg.course_place_color = p_place.to_owned();
                            cfg.course_accent_color = p_acc.to_owned();
                        }
                    }
                });

                crate::extras::twinkle_card_break(ui);
                let mut corner_v = cfg.course_corner_r;
                let corner_txt = format!("{:.1} px", corner_v);
                if course_slider_row(ui, "卡片圆角", &mut corner_v, 4.0..=20.0, corner_txt, &skin, text_pri) {
                    cfg.course_corner_r = (corner_v * 2.0).round() * 0.5;
                }
                ui.add_space(6.0);
                let mut alpha_v = cfg.course_card_alpha as f32;
                let alpha_txt = format!("{}%", alpha_v.round() as u8);
                if course_slider_row(ui, "背景不透明度", &mut alpha_v, 30.0..=100.0, alpha_txt, &skin, text_pri) {
                    cfg.course_card_alpha = alpha_v.round().clamp(30.0, 100.0) as u8;
                }
                ui.add_space(6.0);
                let mut ls_v = cfg.course_letter_spacing;
                let ls_txt = format!("{:.1} pt", ls_v);
                if course_slider_row(ui, "字间距", &mut ls_v, -2.0..=8.0, ls_txt, &skin, text_pri) {
                    cfg.course_letter_spacing = (ls_v * 10.0).round() / 10.0;
                }

                crate::extras::twinkle_card_break(ui);
                ui.label(egui::RichText::new(crate::locale::tx("字号微调")).size(12.5).strong().color(text_pri));
                ui.add_space(4.0);
                let sz_w = crate::extras::layout_avail_w(ui).max(180.0);
                let sz_cols = if sz_w >= 460.0 { 4 } else { 2 };
                let sz_gap = 10.0_f32;
                let sz_item_w = ((sz_w - sz_gap * (sz_cols as f32 - 1.0)) / sz_cols as f32).floor().max(80.0);
                if sz_cols == 4 {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = sz_gap;
                        course_size_chip(ui, sz_item_w, "课程名", &mut cfg.course_title_size, 8.0..=32.0, &skin, text_dim);
                        course_size_chip(ui, sz_item_w, "地点", &mut cfg.course_place_size, 8.0..=32.0, &skin, text_dim);
                        course_size_chip(ui, sz_item_w, "时间段", &mut cfg.course_time_size, 8.0..=28.0, &skin, text_dim);
                        course_size_chip(ui, sz_item_w, "副文本", &mut cfg.course_small_size, 6.0..=20.0, &skin, text_dim);
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = sz_gap;
                        course_size_chip(ui, sz_item_w, "课程名", &mut cfg.course_title_size, 8.0..=32.0, &skin, text_dim);
                        course_size_chip(ui, sz_item_w, "地点", &mut cfg.course_place_size, 8.0..=32.0, &skin, text_dim);
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = sz_gap;
                        course_size_chip(ui, sz_item_w, "时间段", &mut cfg.course_time_size, 8.0..=28.0, &skin, text_dim);
                        course_size_chip(ui, sz_item_w, "副文本", &mut cfg.course_small_size, 6.0..=20.0, &skin, text_dim);
                    });
                }

                crate::extras::twinkle_card_break(ui);
                egui::CollapsingHeader::new(crate::locale::tx("高级单项配色（HEX / 透明度）"))
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        egui::Grid::new("course_color_align_grid_v30")
                            .num_columns(5)
                            .spacing([10.0, 7.0])
                            .show(ui, |ui| {
                                for (label, hex_ref) in [
                                    ("时间段", &mut cfg.course_time_color),
                                    ("课程名", &mut cfg.course_title_color),
                                    ("地点", &mut cfg.course_place_color),
                                    ("强调色", &mut cfg.course_accent_color),
                                ] {
                                    color_field_row(ui, label, hex_ref);
                                    ui.end_row();
                                }
                            });
                    });
            });

            // ── 3. 提醒与课堂交互 ──
            settings_label(ui, "提醒与课堂交互");
            settings_card(ui, |ui| {
                setting_row(
                    ui,
                    "启用课表与课程岛",
                    "同步课表至日程页、月历与左侧课程岛",
                    &mut cfg.course_enabled,
                );
                crate::extras::twinkle_card_break(ui);
                setting_row(
                    ui,
                    "节假日与周末静默",
                    "节假日或无课日自动静音课前提醒",
                    &mut cfg.course_holiday_dnd,
                );
                crate::extras::twinkle_card_break(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(crate::locale::tx("课前提醒")).size(13.0).strong().color(text_pri));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_sized(
                            [72.0, 24.0],
                            egui::DragValue::new(&mut cfg.course_remind_minutes)
                                .range(0..=120)
                                .speed(5.0)
                                .suffix(crate::locale::tx(" 分钟")),
                        );
                        let mut quick_min = cfg.course_remind_minutes;
                        if crate::extras::settings_segmented(
                            ui,
                            &mut quick_min,
                            &[(0i64, "关闭"), (10, "10分"), (15, "15分"), (20, "20分"), (30, "30分")],
                            46.0,
                        ) {
                            cfg.course_remind_minutes = quick_min;
                        }
                    });
                });
                crate::extras::twinkle_card_break(ui);
                let prev_cd_style = cfg.course_countdown_style;
                crate::extras::settings_control_row_right(ui, "倒计时格式", |ui| {
                    let cur_cd = match cfg.course_countdown_style {
                        1 => "时钟 00:20:00",
                        2 => "还有 20 分钟",
                        _ => "20分钟后上课",
                    };
                    crate::extras::react_bits_combo(
                        ui,
                        "course-countdown-style-combo",
                        cur_cd,
                        165.0,
                        &mut cfg.course_countdown_style,
                        &[
                            (0u8, "20分钟后上课"),
                            (1u8, "时钟 00:20:00"),
                            (2u8, "还有 20 分钟"),
                        ],
                    );
                });
                if cfg.course_countdown_style != prev_cd_style {
                    course::invalidate();
                }
                crate::extras::twinkle_card_break(ui);
                crate::extras::settings_control_row_right(ui, "上课免打扰动作", |ui| {
                    let cur_dnd = match cfg.course_dnd_action {
                        0 => "启动番茄钟",
                        1 => "仅岛内免打扰",
                        _ => "打开系统通知设置",
                    };
                    crate::extras::react_bits_combo(
                        ui,
                        "course-dnd-action-combo",
                        cur_dnd,
                        195.0_f32.min((crate::extras::layout_avail_w(ui) * 0.48).max(120.0)),
                        &mut cfg.course_dnd_action,
                        &[
                            (0u8, "启动番茄钟"),
                            (1u8, "仅岛内免打扰"),
                            (2u8, "打开系统通知设置"),
                        ],
                    );
                });
            });

            // ── 4. 周课表网格 ──
            settings_label(ui, "周课表网格");
            settings_card(ui, |ui| {
                setting_row(
                    ui,
                    "在周课表中显示周末",
                    "关闭后周课表仅展示周一至周五",
                    &mut cfg.course_show_weekend,
                );
                crate::extras::twinkle_card_break(ui);
                setting_row(
                    ui,
                    "每周从周日开始",
                    "开启周末显示时，将周日排在第一列",
                    &mut cfg.course_sunday_first,
                );
                crate::extras::twinkle_card_break(ui);
                let mut cell_h = cfg.course_cell_h;
                let cell_h_txt = format!("{:.0} px", cell_h.round());
                if course_slider_row(ui, "网格行高", &mut cell_h, 28.0..=52.0, cell_h_txt, &skin, text_pri) {
                    cfg.course_cell_h = (cell_h * 2.0).round() * 0.5;
                }
            });
        }
    }

    if cfg != before {
        config::update(|c| *c = cfg);
    }
}

/// 一周网格（Fluent / Apple Calendar 现代质感）：无斑马纹柔雾底面、午休/晚间呼吸分段带、
/// 今日连续浅晕列与圆角日期徽章、当前时间指示线、柔彩半透明圆角课程卡与悬停详情提示。
fn draw_week_grid(ui: &mut egui::Ui, rows: &[course::CourseRow], week: u32, fit_screen: bool) -> Option<usize> {
    let cfg = config::get();
    let break_h = if fit_screen { 12.0 } else { SECTION_BREAK_H };
    let row_h = if fit_screen {
        let avail_h = (ui.ctx().screen_rect().height() - 250.0).max(400.0);
        ((avail_h - HEADER_H - break_h * 2.0) / PERIODS as f32).clamp(28.0, 42.0)
    } else {
        cfg.course_cell_h.clamp(28.0, 52.0)
    };
    let corner_r = cfg.course_corner_r.clamp(6.0, 14.0);
    let alpha_pct = (cfg.course_card_alpha.clamp(35, 100) as f32) / 100.0;

    let period_top_y = |grid_top: f32, p_1based: u32| -> f32 {
        let idx = p_1based.saturating_sub(1);
        let breaks = u32::from(p_1based >= 5) + u32::from(p_1based >= 9);
        grid_top + HEADER_H + idx as f32 * row_h + breaks as f32 * break_h
    };
    let y_to_period = |rel_y: f32| -> Option<u32> {
        let body_y = rel_y - HEADER_H;
        if body_y < 0.0 {
            return None;
        }
        for n in 1..=PERIODS {
            let start = (n - 1) as f32 * row_h
                + (u32::from(n >= 5) + u32::from(n >= 9)) as f32 * break_h;
            if body_y >= start && body_y < start + row_h {
                return Some(n);
            }
        }
        None
    };
    let parse_hhmm_mins = |s: &str| -> Option<u32> {
        let (hh, mm) = s.trim().split_once(':')?;
        Some(hh.parse::<u32>().ok()? * 60 + mm.parse::<u32>().ok()?)
    };

    // [最小窗口] 下限从 240 降到 180：课程表格子在窄窗里必须能整块塞进面板。
    let width = ui.available_width().max(180.0);
    let height = HEADER_H + row_h * PERIODS as f32 + break_h * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let p = ui.painter_at(rect);
    let raw_days: &[(&str, u32)] = if cfg.course_sunday_first && cfg.course_show_weekend {
        &DAYS_SUN
    } else {
        &DAYS_MON
    };
    let days: Vec<(&str, u32)> = raw_days
        .iter()
        .copied()
        .filter(|&(_, wd)| cfg.course_show_weekend || wd <= 5)
        .collect();
    let num_cols = days.len().max(1);
    let col_w = (width - GUTTER) / num_cols as f32;
    let now_local = Local::now();
    let today = now_local.date_naive();
    let today_wd = today.weekday().num_days_from_monday() as u32 + 1;
    let real_week = course::week_now();
    let monday_this_week = today - ChronoDuration::days(today.weekday().num_days_from_monday() as i64)
        + ChronoDuration::days((week as i64 - real_week as i64) * 7);
    let acc = plugins::active_accent_color();
    let skin = course_skin(ui);
    let dark = ui.ctx().style().visuals.dark_mode;
    let text_pri = primary_text(ui);
    let text_sec = dim_text(ui);
    let grid_bg = if dark {
        crate::paint::mix(skin.bg_main, skin.bg_card, 0.55)
    } else {
        skin.bg_card
    };
    let header_bg = crate::paint::mix(grid_bg, skin.bg_ctrl, if dark { 0.42 } else { 0.55 });
    let header_rect = Rect::from_min_size(rect.min, Vec2::new(width, HEADER_H));
    let body_top = rect.top() + HEADER_H;

    // 统一平静的容器底色 + 顶栏微抬升背景
    p.rect_filled(rect, 10.0, grid_bg);
    p.rect_filled(
        header_rect,
        egui::CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 },
        header_bg,
    );

    // 左上角柔和月份与周次徽章
    let month_pill = Rect::from_center_size(
        Pos2::new(rect.left() + GUTTER * 0.5, rect.top() + HEADER_H * 0.5),
        Vec2::new(GUTTER - 12.0, HEADER_H - 12.0),
    );
    p.rect_filled(month_pill, 7.0, skin.bg_ctrl);
    p.rect_stroke(
        month_pill,
        7.0,
        Stroke::new(0.8_f32, skin.border),
        egui::StrokeKind::Inside,
    );
    p.text(
        Pos2::new(month_pill.center().x, month_pill.center().y - 5.5),
        Align2::CENTER_CENTER,
        crate::locale::tx(&format!("{}月", monday_this_week.month())),
        FontId::proportional(11.0),
        text_pri,
    );
    p.text(
        Pos2::new(month_pill.center().x, month_pill.center().y + 6.5),
        Align2::CENTER_CENTER,
        format!("W{week}"),
        FontId::proportional(8.5),
        if dark { crate::paint::mix(acc, Color32::WHITE, 0.35) } else { acc },
    );

    // 今日列：连续超柔淡晕底色（无斑马纹切断）+ 精致日期胶囊表头
    let mut today_col_x: Option<f32> = None;
    for (col_idx, &(day_name, wd)) in days.iter().enumerate() {
        let x0 = rect.left() + GUTTER + col_idx as f32 * col_w;
        let cx = x0 + col_w * 0.5;
        let col_date = monday_this_week + ChronoDuration::days(wd as i64 - 1);
        let is_today = week == real_week && wd == today_wd;

        if is_today {
            today_col_x = Some(x0);
            let today_tint = if dark {
                crate::paint::mix(grid_bg, crate::paint::mix(acc, Color32::WHITE, 0.35), 0.055)
            } else {
                crate::paint::mix(grid_bg, acc, 0.045)
            };
            p.rect_filled(
                Rect::from_min_size(Pos2::new(x0, body_top), Vec2::new(col_w, rect.bottom() - body_top)),
                0.0,
                today_tint,
            );
            p.line_segment(
                [Pos2::new(x0 + 6.0, body_top + 0.75), Pos2::new(x0 + col_w - 6.0, body_top + 0.75)],
                Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 115 } else { 130 })),
            );
        }

        let day_col = if is_today {
            if dark { crate::paint::mix(acc, Color32::WHITE, 0.38) } else { acc }
        } else {
            text_sec
        };
        p.text(
            Pos2::new(cx, rect.top() + 12.0),
            Align2::CENTER_CENTER,
            crate::locale::tx(&format!("周{day_name}")),
            FontId::proportional(10.2),
            day_col,
        );
        if is_today {
            let pill = Rect::from_center_size(Pos2::new(cx, rect.top() + 29.0), Vec2::new(40.0, 17.5));
            let pill_fill = if dark {
                crate::paint::mix(acc, skin.bg_ctrl, 0.22)
            } else {
                acc
            };
            p.rect_filled(pill, 8.75, pill_fill);
            p.text(
                pill.center(),
                Align2::CENTER_CENTER,
                format!("{:02}/{:02}", col_date.month(), col_date.day()),
                FontId::proportional(9.8),
                Color32::WHITE,
            );
        } else {
            p.text(
                Pos2::new(cx, rect.top() + 29.0),
                Align2::CENTER_CENTER,
                format!("{:02}/{:02}", col_date.month(), col_date.day()),
                FontId::proportional(10.5),
                text_pri,
            );
        }
    }

    // 超细腻网格分隔线 + 午休/晚间呼吸分段带
    let periods = course::period_labels();
    let line_weak = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 11)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 14)
    };
    let break_fill = if dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 6)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 7)
    };
    let end_time_col = if dark {
        Color32::from_gray(112)
    } else {
        Color32::from_rgb(132, 140, 154)
    };

    // 顶栏底边线
    p.line_segment(
        [Pos2::new(rect.left(), body_top), Pos2::new(rect.right(), body_top)],
        Stroke::new(0.8_f32, skin.border),
    );

    for (after_p, band_label) in [(4u32, "午休"), (8u32, "晚间")] {
        let band_top = period_top_y(rect.top(), after_p) + row_h;
        let band_r = Rect::from_min_size(Pos2::new(rect.left() + 1.0, band_top), Vec2::new(width - 2.0, break_h));
        p.rect_filled(band_r, 0.0, break_fill);
        p.text(
            Pos2::new(rect.left() + GUTTER * 0.5, band_r.center().y),
            Align2::CENTER_CENTER,
            crate::locale::tx(band_label),
            FontId::proportional(9.0),
            text_sec,
        );
        p.line_segment(
            [Pos2::new(rect.left(), band_top), Pos2::new(rect.right(), band_top)],
            Stroke::new(0.6_f32, line_weak),
        );
        p.line_segment(
            [Pos2::new(rect.left(), band_top + break_h), Pos2::new(rect.right(), band_top + break_h)],
            Stroke::new(0.6_f32, line_weak),
        );
    }

    for n in 1..=PERIODS {
        let y = period_top_y(rect.top(), n);
        p.text(
            Pos2::new(rect.left() + 12.0, y + row_h * 0.5),
            Align2::CENTER_CENTER,
            format!("{n}"),
            FontId::proportional(10.0),
            text_pri.gamma_multiply(0.82),
        );
        if let Some((start, end)) = periods.get(n as usize - 1) {
            p.text(
                Pos2::new(rect.left() + GUTTER - 6.0, y + row_h * 0.32),
                Align2::RIGHT_CENTER,
                start.as_str(),
                FontId::proportional(8.4),
                text_sec,
            );
            p.text(
                Pos2::new(rect.left() + GUTTER - 6.0, y + row_h * 0.70),
                Align2::RIGHT_CENTER,
                end.as_str(),
                FontId::proportional(8.0),
                end_time_col,
            );
        }
        if n > 1 && n != 5 && n != 9 {
            p.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(0.5_f32, line_weak),
            );
        }
    }
    // 竖分隔线从表头下方起画，不割裂表头呼吸感
    for i in 0..=num_cols {
        let x = rect.left() + GUTTER + i as f32 * col_w;
        p.line_segment(
            [Pos2::new(x, body_top), Pos2::new(x, rect.bottom())],
            Stroke::new(0.5_f32, line_weak),
        );
    }

    let hover_pos = resp.hover_pos();
    let click = resp.clicked().then(|| resp.interact_pointer_pos()).flatten();
    let mut hit = None;
    let mut hovered_course_idx: Option<usize> = None;

    // 悬停命中测试（先判定是否悬停在某门课程上）
    if let Some(hp) = hover_pos {
        for (index, row) in rows.iter().enumerate().rev() {
            if !(1..=7).contains(&row.weekday) || row.from == 0 || row.to < row.from {
                continue;
            }
            let active = course::week_applies(&row.weeks, week);
            if !active && !cfg.course_show_non_current {
                continue;
            }
            let Some(col_idx) = days.iter().position(|&(_, wd)| wd == row.weekday) else {
                continue;
            };
            let x = rect.left() + GUTTER + col_idx as f32 * col_w;
            let y0 = period_top_y(rect.top(), row.from);
            let y1 = period_top_y(rect.top(), row.to) + row_h;
            let block = Rect::from_min_max(Pos2::new(x + 3.0, y0 + 2.0), Pos2::new(x + col_w - 3.0, y1 - 2.0));
            if block.contains(hp) {
                hovered_course_idx = Some(index);
                break;
            }
        }
    }

    // 空白格悬停柔亮提示与微弱 "+" 号
    if hovered_course_idx.is_none() {
        if let Some(hp) = hover_pos {
            if hp.x > rect.left() + GUTTER && hp.y > body_top && hp.y < rect.bottom() {
                let col_idx = (((hp.x - rect.left() - GUTTER) / col_w).floor() as usize).min(num_cols - 1);
                if let Some(period) = y_to_period(hp.y - rect.top()) {
                    let cx = rect.left() + GUTTER + col_idx as f32 * col_w;
                    let cy = period_top_y(rect.top(), period);
                    let cell_r = Rect::from_min_size(Pos2::new(cx + 2.0, cy + 1.5), Vec2::new(col_w - 4.0, row_h - 3.0));
                    p.rect_filled(
                        cell_r,
                        6.0,
                        if dark { Color32::from_white_alpha(8) } else { Color32::from_black_alpha(6) },
                    );
                    p.text(
                        cell_r.center(),
                        Align2::CENTER_CENTER,
                        "+",
                        FontId::proportional(13.0),
                        text_sec.gamma_multiply(0.55),
                    );
                }
            }
        }
    }

    // 先画非本周课程（若开启灰显），再画本周课程，确保同格冲突时本周课程在最上层
    let mut hovered_tip: Option<String> = None;
    for pass in 0..2 {
        let want_active = pass == 1;
        if !want_active && !cfg.course_show_non_current {
            continue;
        }
        for (index, row) in rows.iter().enumerate() {
            if !(1..=7).contains(&row.weekday) || row.from == 0 || row.to < row.from {
                continue;
            }
            let active = course::week_applies(&row.weeks, week);
            if active != want_active {
                continue;
            }
            let Some(col_idx) = days.iter().position(|&(_, wd)| wd == row.weekday) else {
                continue;
            };
            let x = rect.left() + GUTTER + col_idx as f32 * col_w;
            let y0 = period_top_y(rect.top(), row.from);
            let y1 = period_top_y(rect.top(), row.to) + row_h;
            let block = Rect::from_min_max(Pos2::new(x + 3.0, y0 + 2.0), Pos2::new(x + col_w - 3.0, y1 - 2.0));
            let is_hovered = hovered_course_idx == Some(index);

            let base_col = course_color_for(row);
            let fill_col = if active {
                let mix_t = if dark {
                    if is_hovered { 0.34 } else { 0.26 }
                } else if is_hovered {
                    0.22
                } else {
                    0.16
                };
                let tinted = crate::paint::mix(grid_bg, base_col, mix_t);
                Color32::from_rgba_unmultiplied(
                    tinted.r(),
                    tinted.g(),
                    tinted.b(),
                    ((if dark { 236.0 } else { 244.0 }) * alpha_pct).round() as u8,
                )
            } else {
                Color32::from_rgba_unmultiplied(
                    skin.bg_ctrl.r(),
                    skin.bg_ctrl.g(),
                    skin.bg_ctrl.b(),
                    ((if dark { 135.0 } else { 180.0 }) * alpha_pct).round() as u8,
                )
            };
            let card_border = if active {
                Color32::from_rgba_unmultiplied(
                    base_col.r(),
                    base_col.g(),
                    base_col.b(),
                    if dark { if is_hovered { 165 } else { 115 } } else { if is_hovered { 140 } else { 95 } },
                )
            } else {
                skin.border
            };
            p.rect(
                block,
                corner_r,
                fill_col,
                Stroke::new(1.0_f32, card_border),
                egui::StrokeKind::Inside,
            );

            let raw_title = if row.name.trim().is_empty() {
                "(未命名)".to_owned()
            } else if active {
                row.name.trim().to_owned()
            } else {
                format!("[非本周]{}", row.name.trim())
            };
            let inner_w = (block.width() - 15.0).max(20.0);
            let block_title_col = if active {
                if dark {
                    crate::paint::mix(Color32::WHITE, base_col, 0.14)
                } else {
                    crate::paint::mix(Color32::from_rgb(18, 22, 30), base_col, 0.45)
                }
            } else {
                text_sec
            };
            let block_room_col = if active {
                if dark {
                    crate::paint::mix(Color32::from_white_alpha(230), base_col, 0.28)
                } else {
                    crate::paint::mix(base_col, Color32::from_rgb(24, 28, 36), 0.38)
                }
            } else {
                text_sec
            };
            let block_teacher_col = if active {
                if dark {
                    Color32::from_white_alpha(180)
                } else {
                    Color32::from_rgb(90, 98, 112)
                }
            } else {
                text_sec
            };

            // 使用 layout 自动换行（高卡片最多 2 行标题），动态排版教室与教师避免重叠
            let title_sz = if block.height() >= 52.0 { 10.2 } else { 9.2 };
            let title_font = FontId::proportional(title_sz);
            let max_title_lines = if block.height() >= 52.0 { 2 } else { 1 };
            let title_job = if max_title_lines == 1 {
                ellipsis(&raw_title, inner_w, title_sz)
            } else {
                raw_title.clone()
            };
            let mut job = egui::text::LayoutJob::simple(title_job, title_font, block_title_col, inner_w);
            job.wrap.max_rows = max_title_lines;
            job.wrap.break_anywhere = true;
            let title_galley = p.layout_job(job);
            let text_x = block.left() + 7.5;
            let mut cy = block.top() + 6.0;
            p.galley(Pos2::new(text_x, cy), title_galley.clone(), block_title_col);
            cy += title_galley.size().y + 3.0;

            if !row.room.trim().is_empty() && cy + 12.0 <= block.bottom() - 4.0 {
                p.text(
                    Pos2::new(text_x, cy),
                    Align2::LEFT_TOP,
                    ellipsis(&format!("@{}", row.room.trim()), inner_w, 9.0),
                    FontId::proportional(9.0),
                    block_room_col,
                );
                cy += 13.0;
            }
            if !row.teacher.trim().is_empty() && cy + 11.0 <= block.bottom() - 4.0 {
                p.text(
                    Pos2::new(text_x, cy),
                    Align2::LEFT_TOP,
                    ellipsis(row.teacher.trim(), inner_w, 8.4),
                    FontId::proportional(8.4),
                    block_teacher_col,
                );
            }
            if is_hovered {
                let mut tip_lines = vec![raw_title.clone()];
                let mut meta = Vec::new();
                if !row.room.trim().is_empty() {
                    meta.push(format!("@{}", row.room.trim()));
                }
                if !row.teacher.trim().is_empty() {
                    meta.push(row.teacher.trim().to_owned());
                }
                if !meta.is_empty() {
                    tip_lines.push(meta.join(" · "));
                }
                tip_lines.push(crate::locale::tx(&format!("第 {}-{} 节 · {}周", row.from, row.to, row.weeks)));
                hovered_tip = Some(tip_lines.join("\n"));
            }
            if click.is_some_and(|pos| block.contains(pos)) {
                hit = Some(index);
            }
        }
    }

    // 今日列实时时间指示线（仅本周且非测试模式）
    if !cfg!(test) {
        if let Some(x0) = today_col_x {
            use chrono::Timelike;
            let now_min = now_local.hour() * 60 + now_local.minute();
            let mut line_y: Option<f32> = None;
            for (idx, (st, et)) in periods.iter().enumerate() {
                let (Some(sm), Some(em)) = (parse_hhmm_mins(st), parse_hhmm_mins(et)) else {
                    continue;
                };
                if em <= sm {
                    continue;
                }
                let p_num = idx as u32 + 1;
                let y_top = period_top_y(rect.top(), p_num);
                if now_min >= sm && now_min <= em {
                    let frac = (now_min - sm) as f32 / (em - sm) as f32;
                    line_y = Some(y_top + frac * row_h);
                    break;
                }
                if idx + 1 < periods.len() {
                    if let Some(next_sm) = parse_hhmm_mins(&periods[idx + 1].0) {
                        if now_min > em && now_min < next_sm {
                            let y_next = period_top_y(rect.top(), p_num + 1);
                            let frac = (now_min - em) as f32 / (next_sm - em).max(1) as f32;
                            line_y = Some(y_top + row_h + frac * (y_next - (y_top + row_h)));
                            break;
                        }
                    }
                }
            }
            if let Some(ly) = line_y {
                p.line_segment(
                    [Pos2::new(x0 + 1.0, ly), Pos2::new(x0 + col_w - 1.0, ly)],
                    Stroke::new(1.5_f32, acc),
                );
                p.circle_filled(Pos2::new(x0 + 2.5, ly), 3.2, acc);
            }
        }
    }

    // 最外层描边压在内部元素上方，圆角边缘利落
    p.rect_stroke(
        rect,
        10.0,
        Stroke::new(1.0_f32, skin.border),
        egui::StrokeKind::Inside,
    );

    if hovered_course_idx.is_some() {
        resp.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if let Some(tip) = hovered_tip {
        resp.on_hover_text(tip);
    }

    // 点击空白格时：自动把下方表单定位到「新增课程」并填入所点的星期与节次！
    if hit.is_none() {
        if let Some(pos) = click {
            if pos.x > rect.left() + GUTTER && pos.y > body_top {
                if let Some(period) = y_to_period(pos.y - rect.top()) {
                    let col_idx = (((pos.x - rect.left() - GUTTER) / col_w).floor() as usize).min(num_cols - 1);
                    let wd = days[col_idx].1;
                    if let Ok(mut slot) = course::editor().lock() {
                        *slot = course::Editor {
                            index: None,
                            name: String::new(),
                            weekday: wd,
                            from: period,
                            to: (period + 1).min(PERIODS),
                            weeks: "1-16".into(),
                            room: String::new(),
                            teacher: String::new(),
                            color: String::new(),
                        };
                    }
                }
            }
        }
    }

    hit
}

/// Excel 导入：选文件 → 识别 → 预览 → 写入。
///
/// 识别与写盘都在本地完成；文件对话框跑在后台线程（见 `ui::pick_xlsx_async`），
/// 不会再出现点「浏览」整个界面卡住几秒的情况。
fn draw_excel_import(ui: &mut egui::Ui, cfg: &mut config::Config) {
    ui.label(
        egui::RichText::new(crate::locale::tx("支持教务系统导出的 .xlsx：网格表（节次 × 星期）和明细表（一行一条）都能识别；先出预览，确认后再写进课表"))
            .size(11.0)
            .color(dim_text(ui)),
    );

    // 后台对话框返回：选到文件后立即自动识别并导入到课表（同时保留预览与结果提示）。
    if let Some(path) = crate::auralsle_ai_status::ui::take_picked_xlsx() {
        if !path.is_empty() {
            cfg.course_xlsx = path.clone();
            config::update(|c| c.course_xlsx = path.clone());
            match course::import_xlsx(std::path::Path::new(&path)) {
                Ok(msg) => {
                    let _ = course::recognize_xlsx(std::path::Path::new(&path));
                    set_week(course::week_now());
                    if let Ok(mut s) = course::import_note().lock() {
                        *s = msg;
                    }
                }
                Err(e) => {
                    if let Ok(mut s) = course::import_note().lock() {
                        *s = format!("识别失败：{e}");
                    }
                }
            }
            ui.ctx().request_repaint();
        }
    }
    if crate::auralsle_ai_status::ui::picking_xlsx() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        ui.label(egui::RichText::new(crate::locale::tx("正在等待文件选择…")).size(11.0).color(dim_text(ui)));
    }

    ui.horizontal_wrapped(|ui| {
        let edit_w = (crate::extras::layout_avail_w(ui) - 172.0).max(150.0);
        ui.add_sized(
            egui::vec2(edit_w, 28.0),
            egui::TextEdit::singleline(&mut cfg.course_xlsx)
                .vertical_align(egui::Align::Center)
                .hint_text(crate::locale::tx("选择或粘贴 .xlsx 课表路径")),
        );
        if ui.button(crate::locale::tx("选择文件…")).clicked() {
            crate::auralsle_ai_status::ui::pick_xlsx_async();
        }
        if ui.button(crate::locale::tx("识别")).clicked() {
            recognize_xlsx_to(ui, cfg);
        }
    });

    // 识别结果预览
    let mut apply = false;
    let mut cancel = false;
    course::with_preview(|preview| {
        let Some(p) = preview else { return };
        ui.add_space(4.0);
        let preview_w = crate::extras::layout_avail_w(ui);
        let skin = course_skin(ui);
        egui::Frame::new()
            .fill(skin.bg_ctrl)
            .stroke(Stroke::new(1.0_f32, skin.border))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width((preview_w - 20.0).max(160.0));
                ui.label(
                    egui::RichText::new(crate::locale::tx(&format!("{} · {} 条课程 · {}", p.file, p.rows.len(), p.kind)))
                        .size(11.5)
                        .strong(),
                );
                egui::ScrollArea::vertical()
                    .id_salt("course-excel-preview")
                    .max_height(160.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for r in p.rows.iter().take(60) {
                            let room = if r.room.is_empty() { "—" } else { r.room.as_str() };
                            let teacher = if r.teacher.is_empty() { "" } else { r.teacher.as_str() };
                            ui.label(
                                egui::RichText::new(format!(
                                    "周{} 第{}-{}节 · {}周 · {} · {} {}",
                                    DAYS_MON[(r.weekday.clamp(1, 7) - 1) as usize].0,
                                    r.from,
                                    r.to,
                                    r.weeks,
                                    room,
                                    r.name,
                                    teacher
                                ))
                                .size(11.0),
                            );
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::locale::tx("✅ 导入到课表")).clicked() {
                        apply = true;
                    }
                    if ui.button(crate::locale::tx("取消")).clicked() {
                        cancel = true;
                    }
                });
            });
    });
    if apply {
        let note = match course::apply_preview() {
            Ok(msg) => {
                set_week(course::week_now());
                msg
            }
            Err(e) => format!("导入失败：{e}"),
        };
        if let Ok(mut s) = course::import_note().lock() {
            *s = note;
        }
    }
    if cancel {
        course::clear_preview();
        if let Ok(mut s) = course::import_note().lock() {
            s.clear();
        }
    }

    // 结果提示：失败标红，成功标绿，别让人猜到底有没有导入。
    let note = course::import_note()
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    if !note.is_empty() {
        let failed = note.contains("失败") || note.contains("没识别");
        ui.label(
            egui::RichText::new(crate::locale::tx(&note))
                .size(11.5)
                .color(if failed { Color32::from_rgb(235, 96, 96) } else { Color32::from_rgb(86, 196, 142) }),
        );
    }
}

/// 按输入框路径识别一次，结果写进提示区。
fn recognize_xlsx_to(ui: &egui::Ui, cfg: &config::Config) {
    let file = cfg.course_xlsx.trim().to_owned();
    let note = if file.is_empty() {
        "请先选择 .xlsx 文件，或把路径粘到输入框".to_owned()
    } else {
        match course::recognize_xlsx(std::path::Path::new(&file)) {
            Ok(msg) => msg,
            Err(e) => format!("识别失败：{e}"),
        }
    };
    if let Ok(mut s) = course::import_note().lock() {
        *s = note;
    }
    ui.ctx().request_repaint();
}

/// 编辑表单：下拉选课 / 新增 + 六个字段 + 保存 / 删除 / 清空。
fn draw_editor_form(ui: &mut egui::Ui, rows: &[course::CourseRow]) {
    let mut e = course::editor()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let selected = match e.index {
        Some(i) => rows
            .get(i)
            .map(|r| format!("{} · 周{} 第{}-{}节", r.name, r.weekday, r.from, r.to))
            .unwrap_or_else(|| "＋ 新增课程".to_owned()),
        None => format!("＋ 新增课程（周{} 第{}-{}节）", e.weekday, e.from, e.to),
    };
    let w = (crate::extras::layout_avail_w(ui) - 8.0).max(160.0);
    let mut picked = e.index;
    let prev_picked = picked;
    let mut opts: Vec<(Option<usize>, String)> = Vec::with_capacity(rows.len() + 1);
    opts.push((None, "＋ 新增课程".to_owned()));
    for (i, r) in rows.iter().enumerate() {
        opts.push((
            Some(i),
            format!(
                "{} · 周{} 第{}-{}节 · {}",
                if r.name.is_empty() { "(未命名)" } else { r.name.as_str() },
                r.weekday,
                r.from,
                r.to,
                r.weeks
            ),
        ));
    }
    crate::extras::react_bits_combo(ui, "course-editor-pick", &selected, w, &mut picked, &opts);
    if picked != prev_picked {
        e = match picked {
            None => course::Editor::default(),
            Some(i) => rows.get(i).map(|r| course::Editor::from_row(i, r)).unwrap_or_default(),
        };
    }
    let ed_w = crate::extras::layout_avail_w(ui);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(ed_w);
        ui.label(egui::RichText::new(crate::locale::tx("名称")).size(11.0));
        ui.add(
            egui::TextEdit::singleline(&mut e.name)
                .vertical_align(egui::Align::Center)
                .min_size(egui::vec2(0.0, 26.0))
                .desired_width(142.0_f32.min((ed_w - 110.0).max(80.0))),
        );
        ui.label(egui::RichText::new(crate::locale::tx("星期")).size(11.0));
        ui.add(egui::DragValue::new(&mut e.weekday).range(1..=7));
    });
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(ed_w);
        ui.label(egui::RichText::new(crate::locale::tx("节次")).size(11.0));
        ui.add(egui::DragValue::new(&mut e.from).range(1..=13));
        ui.label(egui::RichText::new("→").size(11.0));
        ui.add(egui::DragValue::new(&mut e.to).range(1..=13));
        ui.label(egui::RichText::new(crate::locale::tx("周次")).size(11.0));
        ui.add(
            egui::TextEdit::singleline(&mut e.weeks)
                .vertical_align(egui::Align::Center)
                .min_size(egui::vec2(0.0, 26.0))
                .desired_width(68.0)
                .hint_text("1-16"),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(ed_w);
        ui.label(egui::RichText::new(crate::locale::tx("教室")).size(11.0));
        ui.add(
            egui::TextEdit::singleline(&mut e.room)
                .vertical_align(egui::Align::Center)
                .min_size(egui::vec2(0.0, 26.0))
                .desired_width(112.0_f32.min((ed_w * 0.4).max(76.0))),
        );
        ui.label(egui::RichText::new(crate::locale::tx("老师")).size(11.0));
        ui.add(
            egui::TextEdit::singleline(&mut e.teacher)
                .vertical_align(egui::Align::Center)
                .min_size(egui::vec2(0.0, 26.0))
                .desired_width(76.0),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(ed_w);
        ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
        ui.label(egui::RichText::new(crate::locale::tx("课程颜色")).size(11.0));
        let auto_on = e.color.trim().is_empty();
        let skin = course_skin(ui);
        let auto_btn = egui::Button::new(
            egui::RichText::new(crate::locale::tx("自动"))
                .size(10.2)
                .color(if auto_on { Color32::WHITE } else { primary_text(ui) }),
        )
        .fill(if auto_on { plugins::active_accent_color() } else { skin.bg_ctrl })
        .corner_radius(6.0);
        if ui.add_sized([38.0, 20.0], auto_btn).clicked() {
            e.color.clear();
        }
        for (hex, col) in COURSE_COLOR_HEXES.into_iter().zip(COLORS.into_iter()) {
            let is_cur = e.color.trim().eq_ignore_ascii_case(hex);
            let (sr, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter().circle_filled(sr.center(), if is_cur { 7.5 } else { 6.5 }, col);
            if is_cur || resp.hovered() {
                ui.painter().circle_stroke(
                    sr.center(),
                    8.5,
                    Stroke::new(if is_cur { 1.6_f32 } else { 1.0_f32 }, primary_text(ui)),
                );
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                e.color = hex.to_owned();
            }
        }
    });
    let mut save = false;
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        save = ui
            .button(if e.index.is_some() { "保存修改" } else { "＋ 新增课程" })
            .clicked();
        remove = e.index.is_some() && ui.button(crate::locale::tx("删除这门课")).clicked();
        if ui.button(crate::locale::tx("清空表单")).clicked() {
            e = course::Editor::default();
        }
    });
    if let Ok(mut slot) = course::editor().lock() {
        *slot = e.clone();
    }
    if save {
        let mut status = course::import_status().lock().unwrap();
        *status = match course::save_editor() {
            Ok(m) => m,
            Err(err) => err,
        };
    }
    if remove {
        if let Some(i) = e.index {
            let mut status = course::import_status().lock().unwrap();
            *status = match course::delete_row(i) {
                Ok(m) => {
                    if let Ok(mut slot) = course::editor().lock() {
                        *slot = course::Editor::default();
                    }
                    m
                }
                Err(err) => err,
            };
        }
    }
    let status = course::import_status().lock().unwrap();
    if !status.is_empty() {
        ui.label(egui::RichText::new(crate::locale::tx(status.as_str())).size(11.0).color(Color32::from_rgb(86, 196, 142)));
    }
}

