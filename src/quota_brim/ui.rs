//! BrimDeck 配额全量 UI：
//! - 常驻灵动岛胶囊（支持最多 3 层嵌套同心环与单环、余额徽标、角标与 500ms 悬浮摘要）
//! - 侧边停靠条
//! - Page 6 方案 1（完整额度视图）与方案 2（可自由缩放、左右可调的 AI 额度 / 工作状态双栏分屏）
//! - 设置页 Tab 11（40 来源分组添加器、DPAPI 密钥/OAuth 设备码/Cookie/Custom JS 编辑器与连接测试诊断）

use crate::app::{App, Cmd};
use crate::extras::{
    SETTINGS_LABEL_W, settings_card, settings_control_row, settings_label,
    settings_segmented, settings_status, twinkle_button,
};
use crate::paint::{Card, H};
use crate::quota_brim::catalog::{AUTOMATIC_SOURCES, BrimSource, MANUAL_SOURCES};
use crate::quota_brim::metrics::{
    ComputedRing, MetricKind, QuotaRing, QuotaRingStyle, UsageMetric, format_reset_countdown,
    now_epoch_secs,
};
use crate::quota_brim::pricing::{
    display_plan, format_tokens_compact, format_usd, quota_display_label, quota_group, short_reset,
};
use crate::quota_brim::providers::auth::sign_out;
use crate::quota_brim::script::EXAMPLE_CHINESE;
use crate::quota_brim::service::BrimQuotaState;
use crate::quota_brim::usage::{LocalUsageSummary, TrendBucket};
use crate::quota_brim::vault::BrimEntry;
use crate::quota_ui::bar_tooltip;
use crate::theme::{self, W};
use eframe::egui::{self, Color32};

pub const SIDE_QUOTA_RING_H: f32 = 34.0;
pub const SIDE_QUOTA_BALANCE_H: f32 = 38.0;

// ============================================================================
// 1. Compact Pill & Side Dock Ring Renderers
// ============================================================================

pub fn draw_computed_ring(
    c: &Card,
    ring: &ComputedRing,
    style: QuotaRingStyle,
    cx: f32,
    cy: f32,
    outer_diameter: f32,
    stale: bool,
    brand: Color32,
) {
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let tau = std::f32::consts::TAU;
    let alpha_mul = if stale { 0.55 } else { 1.0 };

    if style == QuotaRingStyle::Single {
        let arc = ring.arcs.first();
        let r = (outer_diameter * 0.5 - 1.5).max(4.0);
        let stroke = 2.2;
        let col = arc.map(|a| a.color).unwrap_or(brand).gamma_multiply(alpha_mul);
        let track = crate::paint::mix(col, Color32::BLACK, 0.72);
        c.ring(cx, cy, r, stroke, track);
        if let Some(frac) = arc.and_then(|a| a.fraction) {
            if frac > 0.01 {
                c.arc(cx, cy, r, start_ang, start_ang + tau * frac.clamp(0.0, 1.0), stroke, col);
            }
        }
        return;
    }

    // Nested: up to 3 concentric rings outside in
    let outer_r = (outer_diameter * 0.5 - 1.4).max(6.0);
    let step = if outer_diameter >= 24.0 { 3.3 } else { 2.8 };
    for (idx, arc) in ring.arcs.iter().take(QuotaRing::MAXIMUM_RINGS).enumerate() {
        if arc.skipped {
            continue;
        }
        let r = outer_r - idx as f32 * step;
        if r < 2.2 {
            continue;
        }
        let stroke = (2.1 - idx as f32 * 0.2).max(1.3);
        let col = arc.color.gamma_multiply(alpha_mul);
        let track = crate::paint::mix(col, Color32::BLACK, 0.74);
        c.ring(cx, cy, r, stroke, track);
        if let Some(frac) = arc.fraction {
            if frac > 0.01 {
                c.arc(
                    cx,
                    cy,
                    r,
                    start_ang,
                    start_ang + tau * frac.clamp(0.0, 1.0),
                    stroke,
                    col,
                );
            }
        }
    }
}

pub fn bar_indices(app: &App) -> Vec<usize> {
    if !app.quota.brim.config.enabled
        || !app.quota.brim.config.compact
        || !app.module_on(crate::app::QUOTA_PAGE)
        || app.settings.minimal
        || app.t < app.notification_bell_until
    {
        return Vec::new();
    }
    app.quota
        .brim
        .pinned_bar_indices()
        .into_iter()
        .filter(|&i| brim_quota_visible(app.quota.brim.config.entries[i].source))
        .collect()
}

fn brim_quota_visible(_source: BrimSource) -> bool {
    // 若用户开启只按运行中的 Agent 过滤（通过 agent center 检测），也可在此按源匹配，默认全显示。
    true
}

pub fn balance_layout(app: &App, ctx: &egui::Context) -> Vec<(usize, f32)> {
    bar_indices(app)
        .into_iter()
        .enumerate()
        .filter_map(|(pos, entry_idx)| {
            let entry = &app.quota.brim.config.entries[entry_idx];
            let ring = app
                .quota
                .brim
                .ring_for(entry, entry.source.brand_color());
            if let Some(bal) = ring.balance_text {
                let w = ctx
                    .fonts(|f| {
                        f.layout_no_wrap(
                            bal,
                            theme::font(theme::size::PILL_CLOCK, W::Bold),
                            theme::WHITE,
                        )
                        .size()
                        .x
                    })
                    .ceil();
                Some((pos, (w + crate::auralsle_ai_status::ICON + crate::auralsle_ai_status::ICON_TEXT_GAP - 27.0).max(0.0)))
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn draw_bar(app: &mut App, c: &Card, cx: f32, layout: &crate::bar_layout::Layout) {
    let indices = bar_indices(app);
    let mut chosen: Option<String> = None;
    let t_secs = app.t;

    for (position, &entry_idx) in indices.iter().enumerate() {
        let slot = crate::bar_layout::quota_slot(position);
        let Some(slot_x) = layout.x.get(slot).copied().flatten() else {
            continue;
        };
        let slot_w = layout.widths.get(slot).copied().unwrap_or(27.0);
        let alpha = layout.pet_clearance(slot);
        let faded = c.faded(alpha);
        let faded = if alpha < 0.8 { faded.ghost() } else { faded };
        let c = &faded;

        let entry = &app.quota.brim.config.entries[entry_idx];
        let x = cx + slot_x;
        let brand = entry.source.brand_color();
        let ring = app.quota.brim.ring_for(entry, brand);
        let snap = app.quota.brim.snapshots.get(&entry.id);
        let busy = app.quota.brim.busy.contains(&entry.id);
        let stale = snap.is_some_and(|s| s.is_stale) || app.quota.brim.errors.contains_key(&entry.id);
        let has_err = app.quota.brim.errors.contains_key(&entry.id);

        if let Some(bal) = &ring.balance_text {
            let extra = (slot_w - 27.0).max(0.0);
            let left = x - (27.0 + extra) * 0.5;
            let icon_x = left + crate::auralsle_ai_status::ICON * 0.5;
            let icon_cy = crate::auralsle_ai_status::ICON_CY;
            draw_source_badge(c, entry.source, icon_x, icon_cy, 6.8);
            if stale || (!busy && snap.is_none()) {
                let badge_y = icon_cy + 4.5;
                c.circle(icon_x + 7.5, badge_y, 3.2, Color32::BLACK);
                c.circle(
                    icon_x + 7.5,
                    badge_y,
                    2.0,
                    if has_err {
                        Color32::from_rgb(239, 100, 100)
                    } else {
                        Color32::from_rgb(240, 165, 84)
                    },
                );
            }
            let text_x = left
                + crate::auralsle_ai_status::ICON
                + crate::auralsle_ai_status::ICON_TEXT_GAP;
            let color = if stale { theme::GRAY } else { theme::WHITE };
            c.text(text_x, 21.0, bal, theme::size::PILL_CLOCK, W::Bold, color, H::Left);
            let tip = format!(
                "{}\n{}",
                entry.display_name(),
                ring.tooltip_lines.join("\n")
            );
            if bar_tooltip(
                c.hit(left, 1.0, 27.0 + extra, 28.0, ("brim-quota-pin", &entry.id)),
                tip,
            )
            .clicked()
            {
                chosen = Some(entry.id.clone());
            }
            continue;
        }

        if busy && snap.is_none() {
            draw_source_badge(c, entry.source, x, 15.0, 6.5);
            let active = (t_secs * 3.0) as usize % 3;
            for dot in 0..3 {
                c.circle(
                    x - 4.0 + dot as f32 * 4.0,
                    24.5,
                    1.3,
                    theme::GRAY.gamma_multiply(if dot == active { 1.0 } else { 0.35 }),
                );
            }
            c.ui
                .ctx()
                .request_repaint_after(std::time::Duration::from_millis(160));
        } else {
            let diam = if app.quota.brim.config.ring_style == QuotaRingStyle::Single {
                18.0
            } else {
                23.0
            };
            draw_computed_ring(
                c,
                &ring,
                app.quota.brim.config.ring_style,
                x,
                15.0,
                diam,
                stale,
                brand,
            );
        }

        let same_count = app
            .quota
            .brim
            .config
            .entries
            .iter()
            .filter(|o| o.source == entry.source && o.enabled)
            .count();
        if same_count > 1 {
            c.circle(x + 9.5, 23.5, 4.4, Color32::from_gray(225));
            c.text(
                x + 9.5,
                26.2,
                &same_count.to_string(),
                6.5,
                W::Bold,
                Color32::BLACK,
                H::Center,
            );
        } else if stale {
            c.circle(x + 9.0, 23.5, 3.0, Color32::BLACK);
            c.circle(x + 9.0, 23.5, 2.0, Color32::from_rgb(240, 165, 84));
        }

        let tip = if busy && snap.is_none() {
            format!("{} · 正在更新", entry.display_name())
        } else {
            format!(
                "{}\n{}",
                entry.display_name(),
                ring.tooltip_lines.join("\n")
            )
        };
        if bar_tooltip(
            c.hit(x - 14.0, 1.0, 28.0, 28.0, ("brim-quota-pin", &entry.id)),
            tip,
        )
        .clicked()
        {
            chosen = Some(entry.id.clone());
        }
    }

    if let Some(id) = chosen {
        app.quota.brim.config.selected = id;
        app.quota.brim.save_config();
        app.show_page(6);
    }
}

pub fn side_items(app: &App) -> Vec<(usize, f32)> {
    bar_indices(app)
        .into_iter()
        .map(|i| {
            let entry = &app.quota.brim.config.entries[i];
            let ring = app.quota.brim.ring_for(entry, entry.source.brand_color());
            let h = if ring.balance_text.is_some() {
                SIDE_QUOTA_BALANCE_H
            } else {
                SIDE_QUOTA_RING_H
            };
            (i, h)
        })
        .collect()
}

pub fn draw_side(app: &mut App, c: &Card, cx: f32, mid: f32, height: f32, i: usize) {
    let Some(entry) = app.quota.brim.config.entries.get(i).cloned() else {
        return;
    };
    let brand = entry.source.brand_color();
    let ring = app.quota.brim.ring_for(&entry, brand);
    let snap = app.quota.brim.snapshots.get(&entry.id);
    let stale = snap.is_some_and(|s| s.is_stale) || app.quota.brim.errors.contains_key(&entry.id);

    if let Some(bal) = &ring.balance_text {
        draw_source_badge(c, entry.source, cx, mid - 7.0, 8.5);
        let size = [9.5, 8.5, 7.5]
            .into_iter()
            .find(|&s| c.text_w(bal, s, W::Bold) <= 32.0)
            .unwrap_or(7.5);
        let shown = c.fit(bal, size, W::Bold, 32.0);
        c.text(
            cx,
            mid + 14.0,
            &shown,
            size,
            W::Bold,
            if stale { theme::GRAY } else { theme::WHITE },
            H::Center,
        );
    } else {
        draw_computed_ring(
            c,
            &ring,
            app.quota.brim.config.ring_style,
            cx,
            mid,
            24.0,
            stale,
            brand,
        );
    }

    let hit = c.hit(cx - 17.0, mid - height * 0.5, 34.0, height, ("brim-side", &entry.id));
    let tip = format!(
        "{}\n{}",
        entry.display_name(),
        ring.tooltip_lines.join("\n")
    );
    if bar_tooltip(hit, tip).clicked() {
        app.quota.brim.config.selected = entry.id.clone();
        app.quota.brim.save_config();
        app.show_page(6);
    }
}

fn draw_source_badge(c: &Card, source: BrimSource, x: f32, y: f32, r: f32) {
    let px = (r * 2.4).round().max(24.0) as u32;
    if let Some(tex) = crate::quota_ui::brim_source_icon(c.ui.ctx(), source, px) {
        c.painter.image(
            tex.id(),
            c.rect(x - r, y - r, r * 2.0, r * 2.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let col = source.brand_color();
    c.circle(x, y, r, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 46));
    c.ring(
        x,
        y,
        r,
        1.0,
        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 165),
    );
    c.text(
        x,
        y + r * 0.35,
        source.short_badge(),
        (r * 0.85).clamp(5.8, 9.0),
        W::Bold,
        Color32::WHITE,
        H::Center,
    );
}

// ============================================================================
// 2. Expanded Island Page 6 (Scheme 1 + Scheme 2 Merged View)
// ============================================================================

pub fn draw_page(app: &mut App, c: &Card) {
    if crate::auralsle_ai_status::config::get().ai_island_scheme == 2 {
        draw_page_scheme2(app, c);
    } else {
        draw_page_scheme1(app, c);
    }
}

fn draw_page_scheme2(app: &mut App, c: &Card) {
    let mut cfg = crate::auralsle_ai_status::config::get();
    let bottom_tabs_on = !cfg!(test) && cfg.bottom_tabs_active();
    // 与系统性能页（LEFT=37..RIGHT=381, TOP_Y=36）和其它展开岛保持统一左右与上下留白
    // render_page 对第 6 页已整体下移 +22.0，故 area_y=14.0 对应面板 y=36.0
    let area_x = 38.0_f32;
    let area_w = 342.0_f32;
    let area_y = 14.0_f32;
    let bottom_pad = if bottom_tabs_on { 40.0 } else { 18.0 };
    let area_h = (app.h.pos - 22.0 - area_y - bottom_pad).clamp(118.0, 240.0);
    let divider_w = 10.0_f32;
    let usable_w = area_w - divider_w;
    let min_pane = 108.0_f32;

    let drag_id = egui::Id::new("brim_ai_split_drag_ratio");
    let mut split_ratio = c
        .ui
        .ctx()
        .data(|d| d.get_temp::<f32>(drag_id))
        .unwrap_or(cfg.ai_split_ratio)
        .clamp(0.30, 0.70);

    let area_rect = c.rect(area_x, area_y, area_w, area_h);
    let left_w = (usable_w * split_ratio).clamp(min_pane, usable_w - min_pane);
    let _right_w = usable_w - left_w;
    let div_x = area_x + left_w;

    let mut div_hot = false;
    if c.live {
        let div_rect = c.rect(div_x, area_y, divider_w, area_h);
        let div_resp = c
            .ui
            .interact(
                div_rect,
                egui::Id::new("brim-ai-split-divider"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if div_resp.double_clicked() {
            split_ratio = 0.46;
            c.ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
            crate::auralsle_ai_status::config::update(|k| k.ai_split_ratio = 0.46);
            cfg.ai_split_ratio = 0.46;
        } else if div_resp.dragged() {
            if let Some(pos) = div_resp.interact_pointer_pos() {
                let next_r = ((pos.x - area_rect.left()) / area_rect.width().max(1.0)).clamp(0.30, 0.70);
                split_ratio = next_r;
                c.ui.ctx().data_mut(|d| d.insert_temp(drag_id, next_r));
            }
        } else if div_resp.drag_stopped() {
            let final_r = c
                .ui
                .ctx()
                .data(|d| d.get_temp::<f32>(drag_id))
                .unwrap_or(split_ratio)
                .clamp(0.30, 0.70);
            c.ui.ctx().data_mut(|d| d.remove::<f32>(drag_id));
            crate::auralsle_ai_status::config::update(|k| k.ai_split_ratio = final_r);
            cfg.ai_split_ratio = final_r;
        }
        div_hot = div_resp.hovered() || div_resp.dragged();
    }
    let line_x = div_x + divider_w * 0.5;
    c.seg(
        (line_x, area_y + 8.0),
        (line_x, area_y + area_h - 8.0),
        if div_hot { 1.3 } else { 0.8 },
        if div_hot {
            Color32::from_white_alpha(120)
        } else {
            Color32::from_white_alpha(26)
        },
    );
    c.fill(
        line_x - 1.5,
        area_y + area_h * 0.5 - 12.0,
        3.0,
        24.0,
        1.5,
        if div_hot {
            Color32::from_white_alpha(210)
        } else {
            Color32::from_white_alpha(75)
        },
    );

    let left_w = (usable_w * split_ratio).clamp(min_pane, usable_w - min_pane);
    let right_w = usable_w - left_w;
    let div_x = area_x + left_w;
    let (quota_x, quota_w, status_x, status_w) = if cfg.ai_quota_on_right {
        (div_x + divider_w, right_w, area_x, left_w)
    } else {
        (area_x, left_w, div_x + divider_w, right_w)
    };

    let pal = crate::theme::IslandSurfacePalette::dark();
    // 绘制左右两个圆角分区底板（无白色外描边）
    for (px, pw) in [(quota_x, quota_w), (status_x, status_w)] {
        c.fill(px, area_y, pw, area_h, 12.0, pal.card_bg);
    }

    // ── AI 额度分区 ──────────────────────────────────────────────────────────
    let qh_y = area_y + 7.0;
    c.text(quota_x + 10.0, qh_y + 12.2, "AI 额度", 9.6, W::Bold, pal.text_primary, H::Left);

    let (r_swap, b_swap) = crate::paint::capsule(
        c,
        quota_x + quota_w - 46.0,
        qh_y,
        16.0,
        16.0,
        "brim-ai-swap",
        pal.pill_bg,
        pal.pill_hover,
    );
    b_swap.text(quota_x + quota_w - 38.0, qh_y + 11.2, "⇄", 8.6, W::Bold, pal.text_secondary, H::Center);
    if r_swap.on_hover_text(crate::locale::tx("切换额度与工作状态左右分区")).clicked() {
        let next_side = !cfg.ai_quota_on_right;
        crate::auralsle_ai_status::config::update(|k| k.ai_quota_on_right = next_side);
    }

    let is_detail = cfg.ai_quota_detail_mode == 1;
    let mode_lbl = if is_detail { "详细" } else { "简略" };
    let mode_w = (c.text_w(mode_lbl, 8.2, W::Semibold) + 12.0).clamp(31.0, 52.0);
    let mode_x = quota_x + quota_w - 65.0 - mode_w;
    let (r_mode, b_mode) = crate::paint::capsule(
        c,
        mode_x,
        qh_y,
        mode_w,
        16.0,
        "brim-ai-detail-toggle",
        if is_detail {
            Color32::from_rgba_unmultiplied(96, 165, 250, 44)
        } else {
            Color32::from_white_alpha(12)
        },
        theme::BTN_HOVER,
    );
    b_mode.text(
        mode_x + mode_w * 0.5,
        qh_y + 11.2,
        &b_mode.fit(mode_lbl, 8.2, W::Semibold, mode_w - 6.0),
        8.2,
        W::Semibold,
        if is_detail { theme::WHITE } else { theme::GRAY },
        H::Center,
    );
    if r_mode.on_hover_text(crate::locale::tx("切换 AI 额度简略/详细展示")).clicked() {
        let next_m = if is_detail { 0 } else { 1 };
        crate::auralsle_ai_status::config::update(|k| k.ai_quota_detail_mode = next_m);
    }

    let (r_ref, b_ref) = crate::paint::capsule(
        c,
        quota_x + quota_w - 28.0,
        qh_y,
        16.0,
        16.0,
        "brim-merged-refresh",
        Color32::from_white_alpha(12),
        theme::BTN_HOVER,
    );
    {
        let rcx = quota_x + quota_w - 20.0;
        let rcy = qh_y + 8.0;
        let busy = !app.quota.brim.busy.is_empty();
        let spin = if busy { (app.t as f32) * 5.0 } else { 0.0 };
        let col = if busy { Color32::from_rgb(125, 211, 252) } else { theme::GRAY };
        let rad = 3.8_f32;
        let pts: Vec<(f32, f32)> = (0..=10)
            .map(|i| {
                let a = spin - 0.65 + (i as f32 / 10.0) * (std::f32::consts::TAU * 0.76);
                (rcx + a.cos() * rad, rcy + a.sin() * rad)
            })
            .collect();
        b_ref.path(&pts, 1.25, col);
        let tip_a = spin - 0.65 + std::f32::consts::TAU * 0.76;
        let tip = (rcx + tip_a.cos() * rad, rcy + tip_a.sin() * rad);
        let tan_x = -tip_a.sin();
        let tan_y = tip_a.cos();
        let rad_x = tip_a.cos();
        let rad_y = tip_a.sin();
        b_ref.path(
            &[
                (tip.0 - tan_x * 2.2 - rad_x * 1.4, tip.1 - tan_y * 2.2 - rad_y * 1.4),
                tip,
                (tip.0 - tan_x * 2.0 + rad_x * 1.7, tip.1 - tan_y * 2.0 + rad_y * 1.7),
            ],
            1.2,
            col,
        );
        if busy {
            c.ui.ctx().request_repaint();
        }
    }
    if r_ref.on_hover_text(crate::locale::tx("刷新 AI 额度")).clicked() {
        app.pending.push(Cmd::QuotaRefresh);
    }

    let (r_cfg, b_cfg) = crate::paint::capsule(
        c,
        quota_x + quota_w - 64.0,
        qh_y,
        16.0,
        16.0,
        "brim-merged-settings",
        Color32::from_white_alpha(12),
        theme::BTN_HOVER,
    );
    b_cfg.text(quota_x + quota_w - 56.0, qh_y + 11.2, "⚙", 8.6, W::Bold, theme::GRAY, H::Center);
    if r_cfg.on_hover_text(crate::locale::tx("打开 AI 额度设置")).clicked() {
        app.settings_tab = 11;
        app.open_settings();
    }

    let enabled_entries: Vec<BrimEntry> = app
        .quota
        .brim
        .config
        .entries
        .iter()
        .filter(|e| e.enabled)
        .cloned()
        .collect();
    let selected_id = app.quota.brim.config.selected.clone();

    let q_body_y = area_y + 28.0;
    let q_body_h = (area_h - 36.0).max(60.0);
    if enabled_entries.is_empty() {
        let btn_w = (quota_w - 16.0).min(116.0).max(76.0);
        let btn_x = quota_x + (quota_w - btn_w) * 0.5;
        let btn_y = q_body_y + q_body_h * 0.5 - 11.0;
        let (r_add, b_add) = crate::paint::capsule(
            c,
            btn_x,
            btn_y,
            btn_w,
            22.0,
            "brim-merged-add",
            Color32::from_rgba_unmultiplied(16, 185, 129, 42),
            Color32::from_rgba_unmultiplied(16, 185, 129, 72),
        );
        b_add.text(
            btn_x + btn_w * 0.5,
            btn_y + 14.2,
            "＋ 添加额度",
            8.8,
            W::Bold,
            Color32::from_rgb(209, 250, 229),
            H::Center,
        );
        if r_add.clicked() {
            app.settings_tab = 11;
            app.open_settings();
            app.quota.brim.add_picker_open = true;
        }
    } else if !is_detail {
        // 简略模式：每个已启用工具一行（配额环 + 名称 + 主读数 + 细进度条），点击切换为详细模式
        let list_rect = c.rect(quota_x + 8.0, q_body_y, quota_w - 16.0, q_body_h);
        let mut q_ui = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("brim-split-brief-ui", quota_x.to_bits())),
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        q_ui.set_clip_rect(list_rect.intersect(c.painter.clip_rect()));
        q_ui.set_opacity(c.painter.opacity());
        if !c.live {
            q_ui.disable();
        }
        let mut picked_id: Option<String> = None;
        let row_w = (quota_w - 16.0).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("brim-split-brief-scroll")
            .scroll_bar_visibility(if c.painter.opacity() < 0.96 {
                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
            } else {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            })
            .auto_shrink([false, false])
            .show(&mut q_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for entry in &enabled_entries {
                    let brand = entry.source.brand_color();
                    let ring = app.quota.brim.ring_for(entry, brand);
                    let is_sel = entry.id == selected_id;
                    let stale = app.quota.brim.errors.contains_key(&entry.id)
                        || app.quota.brim.snapshots.get(&entry.id).is_some_and(|s| s.is_stale);
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(row_w * c.s, 27.0 * c.s), egui::Sense::click());
                    let mut rc = Card::new(ui, r.min, ui.clip_rect());
                    rc.s = c.s;
                    rc.live = c.live;
                    rc.fill(
                        0.0,
                        0.0,
                        row_w,
                        27.0,
                        7.0,
                        Color32::from_white_alpha(if is_sel { 22 } else if resp.hovered() { 16 } else { 10 }),
                    );
                    if is_sel {
                        rc.stroke(
                            0.0,
                            0.0,
                            row_w,
                            27.0,
                            7.0,
                            0.8,
                            Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 145),
                        );
                    }
                    draw_computed_ring(
                        &rc,
                        &ring,
                        app.quota.brim.config.ring_style,
                        11.5,
                        12.0,
                        14.5,
                        stale,
                        brand,
                    );
                    let val_text = if let Some(b) = &ring.balance_text {
                        b.clone()
                    } else if let Some(arc) = ring.arcs.first() {
                        arc.short_text.clone()
                    } else if app.quota.brim.errors.contains_key(&entry.id) {
                        "异常".to_owned()
                    } else {
                        "—".to_owned()
                    };
                    let val_col = readable_accent(ring.arcs.first().map(|a| a.color).unwrap_or(brand));
                    let val_w = rc.text_w(&val_text, 9.2, W::Bold);
                    let name_max = (row_w - 30.0 - val_w).max(24.0);
                    let name_lbl: String = if row_w < 140.0 {
                        entry.source.short_badge().to_owned()
                    } else {
                        entry.display_name()
                    };
                    rc.text(22.0, 15.2, &rc.fit(&name_lbl, 9.2, W::Semibold, name_max), 9.2, W::Semibold, theme::WHITE, H::Left);
                    rc.text(row_w - 6.0, 15.2, &val_text, 9.2, W::Bold, val_col, H::Right);
                    if let Some(arc) = ring.arcs.first() {
                        let frac = arc.fraction.unwrap_or(0.0).clamp(0.0, 1.0);
                        rc.fill(6.0, 22.0, (row_w - 12.0).max(16.0), 2.5, 1.2, Color32::from_white_alpha(18));
                        if frac > 0.01 {
                            rc.fill(6.0, 22.0, ((row_w - 12.0) * frac).max(3.0), 2.5, 1.2, arc.color);
                        }
                    }
                    let tip = format!("{}\n{}", entry.display_name(), ring.tooltip_lines.join("\n"));
                    if resp.on_hover_text(tip).clicked() {
                        picked_id = Some(entry.id.clone());
                    }
                }
            });
        if let Some(id) = picked_id {
            app.quota.brim.config.selected = id;
            app.quota.brim.save_config();
            crate::auralsle_ai_status::config::update(|k| k.ai_quota_detail_mode = 1);
        }
    } else {
        // 详细模式：顶部紧凑切换条 + 当前选中来源的完整指标列表
        let selected = enabled_entries
            .iter()
            .find(|e| e.id == selected_id)
            .unwrap_or(&enabled_entries[0])
            .clone();
        let detail_rect = c.rect(quota_x + 8.0, q_body_y, quota_w - 16.0, q_body_h);
        let mut d_ui = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("brim-split-detail-ui", quota_x.to_bits())),
            egui::UiBuilder::new()
                .max_rect(detail_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        d_ui.set_clip_rect(detail_rect.intersect(c.painter.clip_rect()));
        d_ui.set_opacity(c.painter.opacity());
        if !c.live {
            d_ui.disable();
        }

        let mut pick_id: Option<String> = None;
        if enabled_entries.len() > 1 {
            egui::ScrollArea::horizontal()
                .id_salt("brim-split-detail-tabs")
                .max_height(22.0 * c.s)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut d_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.5 * c.s;
                        for entry in &enabled_entries {
                            let is_sel = entry.id == selected.id;
                            let brand = entry.source.brand_color();
                            let ring = app.quota.brim.ring_for(entry, brand);
                            let badge = entry.source.short_badge();
                            let pw = (c.text_w(badge, 8.2, W::Bold) + 20.0).clamp(36.0, 66.0);
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(pw * c.s, 18.0 * c.s), egui::Sense::click());
                            let mut tc = Card::new(ui, r.min, ui.clip_rect());
                            tc.s = c.s;
                            tc.fill(
                                0.0,
                                0.0,
                                pw,
                                18.0,
                                9.0,
                                Color32::from_rgba_unmultiplied(
                                    brand.r(),
                                    brand.g(),
                                    brand.b(),
                                    if is_sel { 48 } else if resp.hovered() { 28 } else { 14 },
                                ),
                            );
                            if is_sel {
                                tc.stroke(
                                    0.0,
                                    0.0,
                                    pw,
                                    18.0,
                                    9.0,
                                    0.8,
                                    Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 150),
                                );
                            }
                            draw_computed_ring(&tc, &ring, app.quota.brim.config.ring_style, 9.0, 9.0, 12.5, false, brand);
                            tc.text(17.5, 12.2, badge, 8.6, W::Bold, theme::WHITE, H::Left);
                            if resp.on_hover_text(entry.display_name()).clicked() {
                                pick_id = Some(entry.id.clone());
                            }
                        }
                    });
                });
            d_ui.add_space(4.0);
        }
        if let Some(id) = pick_id {
            app.quota.brim.config.selected = id;
            app.quota.brim.save_config();
        }

        let brand = selected.source.brand_color();
        let snap = app.quota.brim.snapshots.get(&selected.id).cloned();
        let err = app.quota.brim.errors.get(&selected.id).cloned();
        let ring = app.quota.brim.ring_for(&selected, brand);
        let remaining_mode = app.quota.brim.config.ring_remaining;
        let now_secs = now_epoch_secs();
        let detail_req = app
            .quota
            .brim
            .detail_view
            .as_ref()
            .filter(|(id, _, _)| id == &selected.id)
            .cloned();
        egui::ScrollArea::vertical()
            .id_salt(("brim-split-detail-scroll", &selected.id))
            .scroll_bar_visibility(if c.painter.opacity() < 0.96 {
                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
            } else {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            })
            .auto_shrink([false, false])
            .show(&mut d_ui, |ui| {
                if let Some((_, days, show_chart)) = detail_req {
                    draw_inline_model_details(ui, &mut app.quota.brim, &selected, brand, days, show_chart);
                    return;
                }
                let metrics = snap.as_ref().map(|s| s.metrics.as_slice()).unwrap_or(&[]);
                let pages = build_quota_pages(selected.source, metrics);
                let total_pages = pages.len().max(1);
                let page = app
                    .quota
                    .brim
                    .quota_pages
                    .get(&selected.id)
                    .copied()
                    .unwrap_or(0)
                    .min(total_pages - 1);
                let is_busy = app.quota.brim.busy.contains(&selected.id);
                draw_entry_header(
                    ui,
                    &mut app.quota.brim,
                    &selected,
                    snap.as_ref(),
                    brand,
                    is_busy,
                    page,
                    total_pages,
                    true,
                );
                if let Some(ref e) = err {
                    ui.label(egui::RichText::new(clip_one_line(e, 32)).size(9.5).color(Color32::from_rgb(240, 130, 130)));
                }
                if let Some(ref s) = snap {
                    ui.add_space(3.0);
                    let flip_resp = ui.scope(|ui| {
                        let visible = pages.get(page).map(|p| p.as_slice()).unwrap_or(&s.metrics);
                        for m in visible {
                            draw_quota_block_card(ui, m, &selected, brand, now_secs, &ring, remaining_mode, true);
                            ui.add_space(3.0);
                        }
                    });
                    if total_pages > 1 {
                        let click_r = ui.interact(
                            flip_resp.response.rect,
                            egui::Id::new(("brim-split-flip", &selected.id)),
                            egui::Sense::click(),
                        );
                        if click_r.clicked() {
                            app.quota.brim.quota_pages.insert(selected.id.clone(), (page + 1) % total_pages);
                        }
                    }
                } else {
                    ui.label(egui::RichText::new(crate::locale::tx("尚无读数，点击上方 ↻ 刷新或 ⚙ 配置")).size(9.5).color(theme::GRAY));
                }
                draw_usage_footer(ui, &mut app.quota.brim, &selected, brand, true);
            });
    }

    // ── AI 工作状态分区 ──────────────────────────────────────────────────────
    let active_cnt = crate::agent::center::center()
        .all_sessions()
        .iter()
        .filter(|s| s.page_state() != crate::agent::sessions::AgentState::Done)
        .count();
    let status_title = if active_cnt > 0 {
        format!("工作状态 · {active_cnt}")
    } else {
        "工作状态".to_owned()
    };
    c.text(
        status_x + 10.0,
        qh_y + 12.2,
        &c.fit(&status_title, 9.6, W::Bold, (status_w - 36.0).max(40.0)),
        9.6,
        W::Bold,
        theme::WHITE,
        H::Left,
    );
    let (r_ag, b_ag) = crate::paint::capsule(
        c,
        status_x + status_w - 24.0,
        qh_y,
        16.0,
        16.0,
        "brim-agent-settings",
        Color32::from_white_alpha(12),
        theme::BTN_HOVER,
    );
    b_ag.text(status_x + status_w - 16.0, qh_y + 11.2, "⚙", 8.6, W::Bold, theme::GRAY, H::Center);
    if r_ag.on_hover_text(crate::locale::tx("打开 Agent 设置")).clicked() {
        app.settings_tab = 12;
        app.open_settings();
    }
    crate::auralsle_ai_status::ui::draw_fly_island_sessions_list_in(
        c,
        status_x + 8.0,
        q_body_y,
        (status_w - 16.0).max(80.0),
        q_body_h,
    );
}

fn draw_page_scheme1(app: &mut App, c: &Card) {
    let enabled: Vec<BrimEntry> = app
        .quota
        .brim
        .config
        .entries
        .iter()
        .filter(|e| e.enabled)
        .cloned()
        .collect();

    // Top controls (refresh & settings)
    let pal = crate::theme::IslandSurfacePalette::dark();
    let ref_lbl = if app.quota.brim.busy.is_empty() { "↻ 刷新" } else { "更新中" };
    let cfg_w = (c.text_w("⚙ 设置", 8.2, W::Semibold) + 14.0).clamp(46.0, 74.0);
    let ref_w = (c.text_w(ref_lbl, 8.2, W::Semibold) + 14.0).clamp(44.0, 78.0);
    let cfg_x = 380.0 - cfg_w;
    let ref_x = cfg_x - 4.0 - ref_w;
    let (r_ref, b_ref) = crate::paint::capsule(
        c,
        ref_x,
        -14.0,
        ref_w,
        18.0,
        "brim-page-refresh",
        pal.pill_bg,
        pal.pill_hover,
    );
    b_ref.text(
        ref_x + ref_w * 0.5,
        -2.0,
        &b_ref.fit(ref_lbl, 8.2, W::Semibold, ref_w - 8.0),
        8.2,
        W::Semibold,
        pal.text_primary,
        H::Center,
    );
    if r_ref.on_hover_text(crate::locale::tx("刷新所有已连接 AI 账号额度")).clicked() {
        app.pending.push(Cmd::QuotaRefresh);
    }

    let (r_add, b_add) = crate::paint::capsule(
        c,
        cfg_x,
        -14.0,
        cfg_w,
        18.0,
        "brim-page-settings",
        pal.pill_bg,
        pal.pill_hover,
    );
    b_add.text(
        cfg_x + cfg_w * 0.5,
        -2.0,
        &b_add.fit("⚙ 设置", 8.2, W::Semibold, cfg_w - 8.0),
        8.2,
        W::Semibold,
        pal.text_primary,
        H::Center,
    );
    if r_add.on_hover_text(crate::locale::tx("添加或管理 AI 额度来源 (Tab 11)")).clicked() {
        app.settings_tab = 11;
        app.open_settings();
    }

    if enabled.is_empty() {
        let c_s = c.shifted(0.0, 14.0);
        let card_x = 38.0_f32;
        let card_y = 22.0_f32;
        let card_w = 342.0_f32;
        let card_h = 150.0_f32;
        let cx = card_x + card_w * 0.5;
        c_s.fill(card_x, card_y, card_w, card_h, 14.0, pal.card_bg);
        c_s.text(cx, card_y + 42.0, "还没有添加 AI 额度来源", 13.5, W::Bold, theme::WHITE, H::Center);
        c_s.text(cx, card_y + 62.0, "支持 40 个本机与云端 AI 配额源", 10.2, W::Regular, theme::GRAY, H::Center);
        let add_src_w = (c_s.text_w("＋ 添加额度源", 10.2, W::Bold) + 28.0).clamp(116.0, 220.0);
        let (r, b) = crate::paint::capsule(
            &c_s,
            cx - add_src_w * 0.5,
            card_y + 78.0,
            add_src_w,
            26.0,
            "brim-page-empty-add",
            Color32::from_rgba_unmultiplied(16, 185, 129, 56),
            Color32::from_rgba_unmultiplied(16, 185, 129, 86),
        );
        b.text(cx, card_y + 95.0, &b.fit("＋ 添加额度源", 10.2, W::Bold, add_src_w - 12.0), 10.2, W::Bold, Color32::from_rgb(209, 250, 229), H::Center);
        if r.clicked() {
            app.settings_tab = 11;
            app.open_settings();
            app.quota.brim.add_picker_open = true;
        }
        return;
    }

    let selected = enabled
        .iter()
        .find(|e| e.id == app.quota.brim.config.selected)
        .unwrap_or(&enabled[0])
        .clone();

    // Horizontal provider tabs (aligned with 38..380 content margin)
    let tab_rect = c.rect(38.0, 14.0, 342.0, 24.0);
    let mut tab_ui = egui::Ui::new(
        c.ui.ctx().clone(),
        egui::Id::new(("brim-page-tabs", c.live)),
        egui::UiBuilder::new()
            .max_rect(tab_rect)
            .layer_id(c.painter.layer_id())
            .style(c.ui.style().clone())
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    tab_ui.set_clip_rect(tab_rect.intersect(c.painter.clip_rect()));
    tab_ui.set_opacity(c.painter.opacity());
    if !c.live {
        tab_ui.disable();
    }
    let mut pick_id: Option<String> = None;
    egui::ScrollArea::horizontal()
        .id_salt("brim-page-tabs-scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut tab_ui, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for entry in &enabled {
                let is_sel = entry.id == selected.id;
                let col = entry.source.brand_color();
                let label = entry.display_name();
                let w = (c.text_w(&label, 9.8, W::Semibold) + 22.0).clamp(58.0, 150.0);
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::click());
                let tc = Card::new(ui, r.min, r);
                tc.fill(
                    0.0,
                    0.0,
                    w,
                    22.0,
                    11.0,
                    Color32::from_rgba_unmultiplied(
                        col.r(),
                        col.g(),
                        col.b(),
                        if is_sel { 44 } else if resp.hovered() { 26 } else { 12 },
                    ),
                );
                if is_sel {
                    tc.stroke(0.0, 0.0, w, 22.0, 11.0, 0.85, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 155));
                }
                draw_source_badge(&tc, entry.source, 10.0, 11.0, 5.2);
                tc.text(18.0, 14.5, &label, 9.6, W::Semibold, theme::WHITE, H::Left);
                if resp.clicked() {
                    pick_id = Some(entry.id.clone());
                }
            }
        });
    if let Some(id) = pick_id {
        app.quota.brim.config.selected = id;
        app.quota.brim.save_config();
    }

    // Main selected entry detail card
    let brand = selected.source.brand_color();
    let snap = app.quota.brim.snapshots.get(&selected.id).cloned();
    let err = app.quota.brim.errors.get(&selected.id).cloned();
    let busy = app.quota.brim.busy.contains(&selected.id);
    let ring = app.quota.brim.ring_for(&selected, brand);
    let now_secs = now_epoch_secs();

    let remaining_mode = app.quota.brim.config.ring_remaining;
    let detail_req = app
        .quota
        .brim
        .detail_view
        .as_ref()
        .filter(|(id, _, _)| id == &selected.id)
        .cloned();

    let body_rect = c.rect(24.0, 38.0, 372.0, (app.h.pos - 52.0).max(115.0));
    let mut body_ui = egui::Ui::new(
        c.ui.ctx().clone(),
        egui::Id::new(("brim-page-body", c.live)),
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layer_id(c.painter.layer_id())
            .style(c.ui.style().clone())
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    body_ui.set_clip_rect(body_rect.intersect(c.painter.clip_rect()));
    body_ui.set_opacity(c.painter.opacity());
    if !c.live {
        body_ui.disable();
    }

    egui::ScrollArea::vertical()
        .id_salt(("brim-page-metrics-scroll", &selected.id))
        .show(&mut body_ui, |ui| {
            if let Some((_, days, show_chart)) = detail_req {
                draw_inline_model_details(ui, &mut app.quota.brim, &selected, brand, days, show_chart);
                return;
            }

            let metrics = snap.as_ref().map(|s| s.metrics.as_slice()).unwrap_or(&[]);
            let pages = build_quota_pages(selected.source, metrics);
            let total_pages = pages.len().max(1);
            let page = app
                .quota
                .brim
                .quota_pages
                .get(&selected.id)
                .copied()
                .unwrap_or(0)
                .min(total_pages - 1);

            draw_entry_header(
                ui,
                &mut app.quota.brim,
                &selected,
                snap.as_ref(),
                brand,
                busy,
                page,
                total_pages,
                false,
            );

            if let Some(ref e) = err {
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new(clip_one_line(e, 72))
                        .size(11.0)
                        .color(Color32::from_rgb(240, 130, 130)),
                );
            }

            if let Some(ref s) = snap {
                ui.add_space(5.0);
                for w in &s.warnings {
                    ui.label(
                        egui::RichText::new(format!("⚠ {w}"))
                            .size(10.5)
                            .color(Color32::from_rgb(245, 175, 90)),
                    );
                }

                let flip_resp = ui.scope(|ui| {
                    let visible = pages.get(page).map(|p| p.as_slice()).unwrap_or(&s.metrics);
                    for m in visible {
                        draw_quota_block_card(ui, m, &selected, brand, now_secs, &ring, remaining_mode, false);
                        ui.add_space(4.0);
                    }
                });
                if total_pages > 1 {
                    let click_r = ui.interact(
                        flip_resp.response.rect,
                        egui::Id::new(("brim-page-flip", &selected.id)),
                        egui::Sense::click(),
                    );
                    if click_r.clicked() {
                        app.quota.brim.quota_pages.insert(selected.id.clone(), (page + 1) % total_pages);
                    }
                }
            } else {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::locale::tx("尚无读数，可在设置中配置凭据或点击刷新。")).size(11.0).color(theme::GRAY));
                    if ui.button(crate::locale::tx("去设置")).clicked() {
                        app.quota.brim.expanded_entry = Some(selected.id.clone());
                        app.settings_tab = 11;
                        app.open_settings();
                    }
                });
            }

            draw_usage_footer(ui, &mut app.quota.brim, &selected, brand, false);
        });
}

/// BrimDeck `UsagePanel.Quotas`：Antigravity 与 Claude 按分组分面，其余来源按每页 2 项配额切分。
pub fn build_quota_pages(source: BrimSource, metrics: &[UsageMetric]) -> Vec<Vec<UsageMetric>> {
    if metrics.is_empty() {
        return vec![Vec::new()];
    }
    let mut sorted = metrics.to_vec();
    sorted.sort_by_key(|m| m.window.filter(|&w| w > 0).unwrap_or(u32::MAX));

    let sets: Vec<Vec<UsageMetric>> = match source {
        BrimSource::Antigravity => {
            let mut order: Vec<String> = Vec::new();
            for m in &sorted {
                let g = quota_group(&m.label).to_owned();
                if !order.contains(&g) {
                    order.push(g);
                }
            }
            order.sort_by_key(|g| match g.as_str() {
                "Gemini" => 0usize,
                "Argon" => 1,
                "" => 3,
                _ => 2,
            });
            order
                .into_iter()
                .map(|g| {
                    sorted
                        .iter()
                        .filter(|m| quota_group(&m.label) == g)
                        .cloned()
                        .collect()
                })
                .collect()
        }
        BrimSource::Claude => {
            let mut order: Vec<String> = Vec::new();
            for m in metrics {
                let g = quota_group(&m.label).to_owned();
                if !order.contains(&g) {
                    order.push(g);
                }
            }
            order
                .into_iter()
                .map(|g| {
                    sorted
                        .iter()
                        .filter(|m| quota_group(&m.label) == g)
                        .cloned()
                        .collect()
                })
                .collect()
        }
        _ => vec![sorted],
    };

    let mut pages = Vec::new();
    for set in sets {
        for chunk in set.chunks(2) {
            pages.push(chunk.to_vec());
        }
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

fn draw_entry_header(
    ui: &mut egui::Ui,
    brim: &mut BrimQuotaState,
    entry: &BrimEntry,
    snap: Option<&crate::quota_brim::metrics::ProviderSnapshot>,
    brand: Color32,
    busy: bool,
    page: usize,
    total_pages: usize,
    compact: bool,
) {
    let h = if compact { 20.0 } else { 22.0 };
    let w = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let hc = Card::new(ui, rect.min, rect);

    let icon_r = if compact { 6.5 } else { 7.5 };
    draw_source_badge(&hc, entry.source, icon_r + 1.0, h * 0.5, icon_r);

    let mut x = icon_r * 2.0 + 7.0;
    let name_size = if compact { 10.8 } else { 12.6 };
    let name = entry.display_name();
    let base_y = h * 0.5 + name_size * 0.36;

    let mut right_used = 0.0_f32;
    if total_pages > 1 {
        let lbl = format!("{}/{total_pages}", page + 1);
        let pw = (hc.text_w(&lbl, 8.6, W::Bold) + 12.0).max(26.0);
        let btn_r = hc.rect(w - pw, 2.0, pw, h - 4.0);
        let bresp = ui
            .interact(
                btn_r,
                egui::Id::new(("brim-hdr-page", &entry.id, compact)),
                egui::Sense::click(),
            )
            .on_hover_text(crate::locale::tx("切换配额分页"));
        hc.fill(
            w - pw,
            2.0,
            pw,
            h - 4.0,
            7.0,
            Color32::from_white_alpha(if bresp.hovered() { 26 } else { 12 }),
        );
        hc.text(w - pw * 0.5, h * 0.5 + 3.2, &lbl, 8.4, W::Bold, theme::GRAY, H::Center);
        if bresp.clicked() {
            brim.quota_pages.insert(entry.id.clone(), (page + 1) % total_pages);
        }
        right_used += pw + 6.0;
    } else if busy {
        let lbl = "更新中…";
        let lw = hc.text_w(lbl, 8.8, W::Regular);
        hc.text(w - 2.0, base_y, lbl, 8.8, W::Regular, theme::GRAY, H::Right);
        right_used += lw + 6.0;
    } else if snap.is_some_and(|s| s.is_stale) {
        let lbl = "缓存";
        let lw = hc.text_w(lbl, 8.6, W::Regular);
        hc.text(w - 2.0, base_y, lbl, 8.6, W::Regular, Color32::from_rgb(240, 165, 84), H::Right);
        right_used += lw + 6.0;
    }

    let plan_txt = snap
        .map(|s| display_plan(&s.plan))
        .unwrap_or_default();
    let chip_w = if !plan_txt.is_empty() {
        (hc.text_w(&plan_txt, 8.8, W::Semibold) + 12.0).min(88.0)
    } else {
        0.0
    };
    let name_max = (w - x - right_used - if chip_w > 0.0 { chip_w + 8.0 } else { 4.0 }).max(24.0);
    let drawn_name = hc.fit(&name, name_size, W::Semibold, name_max);
    let actual_name_w = hc.text_w(&drawn_name, name_size, W::Semibold);
    hc.text(x, base_y, &drawn_name, name_size, W::Semibold, theme::WHITE, H::Left);
    x += actual_name_w + 6.0;

    if chip_w > 0.0 && x + chip_w <= w - right_used {
        let chip_h = if compact { 14.0 } else { 15.5 };
        let chip_y = (h - chip_h) * 0.5;
        hc.stroke(x, chip_y, chip_w, chip_h, 4.0, 0.9, Color32::from_white_alpha(52));
        hc.text(
            x + chip_w * 0.5,
            chip_y + chip_h * 0.5 + 3.1,
            &hc.fit(&plan_txt, 8.6, W::Semibold, chip_w - 6.0),
            8.6,
            W::Semibold,
            Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 220),
            H::Center,
        );
    }
}

fn readable_accent(col: Color32) -> Color32 {
    let lum = 0.299 * (col.r() as f32) + 0.587 * (col.g() as f32) + 0.114 * (col.b() as f32);
    if lum >= 168.0 {
        return col;
    }
    // 将深色品牌蓝/紫等低亮度色向高可读浅亮色提亮，避免深色磨砂底板上发暗糊成一团
    let lift = ((168.0 - lum) / 140.0).clamp(0.28, 0.62);
    let mix = |a: u8, b: u8| -> u8 {
        ((a as f32) * (1.0 - lift) + (b as f32) * lift).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(mix(col.r(), 238), mix(col.g(), 245), mix(col.b(), 255), col.a())
}

fn draw_quota_block_card(
    ui: &mut egui::Ui,
    m: &UsageMetric,
    entry: &BrimEntry,
    brand: Color32,
    now_secs: i64,
    _ring: &ComputedRing,
    remaining_mode: bool,
    compact: bool,
) {
    let used_pct = QuotaRing::used(m, &entry.quota_targets, entry.balance_target);
    let col = used_pct
        .map(|u| QuotaRing::color_for_used_pct(u, brand))
        .unwrap_or(brand);
    let w = ui.available_width().max(84.0);
    let has_bar = used_pct.is_some() || m.kind == MetricKind::Text;

    let label = if m.kind == MetricKind::Text {
        m.label.clone()
    } else {
        quota_display_label(&m.label)
    };

    let (main_val, bar_frac) = if let Some(u) = used_pct {
        let rem = (100.0 - u).clamp(0.0, 100.0);
        let share_mode = matches!(m.kind, MetricKind::Percent | MetricKind::Count);
        let disp_txt = if share_mode && remaining_mode {
            format!("{rem:.0}% 剩余")
        } else if m.kind == MetricKind::Percent {
            crate::quota_brim::metrics::format_pct(u)
        } else {
            m.value_text_clean()
        };
        let frac = if remaining_mode { rem / 100.0 } else { u / 100.0 };
        (disp_txt, frac as f32)
    } else {
        let raw = m.value_text_clean();
        (if raw.is_empty() { "—".into() } else { raw }, 1.0_f32)
    };

    let reset_txt = m
        .reset_at
        .map(|ts| short_reset(Some(ts), now_secs))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if !m.reset_text.is_empty() {
                m.reset_text.clone()
            } else {
                format_reset_countdown(m.reset_at.unwrap_or(0), now_secs)
            }
        });
    let reset_shown = if m.reset_at.is_none() && m.reset_text.is_empty() {
        m.note.clone()
    } else {
        reset_txt
    };

    let side_txt = if matches!(m.kind, MetricKind::Balance | MetricKind::Spend) {
        used_pct
            .map(|u| {
                if remaining_mode {
                    format!("{:.0}% 剩余", (100.0 - u).clamp(0.0, 100.0))
                } else {
                    format!("{u:.0}% 已用")
                }
            })
            .unwrap_or_else(|| if m.unlimited { "无上限".into() } else { String::new() })
    } else {
        String::new()
    };

    let has_sub_line = !has_bar && (!side_txt.is_empty() || !reset_shown.is_empty());
    let h = if has_bar {
        if compact { 42.0 } else { 46.0 }
    } else if has_sub_line {
        38.0
    } else {
        28.0
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let mc = Card::new(ui, rect.min, rect);

    mc.fill(0.0, 0.0, w, h, 8.0, Color32::from_white_alpha(8));
    mc.stroke(0.0, 0.0, w, h, 8.0, 0.7, Color32::from_white_alpha(14));

    let pad_x = 8.0;
    let lbl_sz = if compact { 9.2 } else { 10.0 };
    let num_sz = if compact { 12.0 } else { 13.5 };

    if !has_bar {
        // 无进度条卡片（如账户余额）：左侧显示标题，右侧显示金额，彻底避免重叠
        let row1_y = if has_sub_line { 13.5 } else { h * 0.5 };
        let val_w = mc.text_w(&main_val, num_sz, W::Bold).min((w * 0.55).max(40.0));
        let lbl_max = (w - pad_x * 2.0 - val_w - 6.0).max(28.0);
        mc.centered_text(
            pad_x,
            row1_y,
            &mc.fit(&label, lbl_sz, W::Semibold, lbl_max),
            lbl_sz,
            W::Semibold,
            theme::GRAY,
            H::Left,
        );
        mc.centered_text(
            w - pad_x,
            row1_y,
            &mc.fit(&main_val, num_sz, W::Bold, (w * 0.55).max(40.0)),
            num_sz,
            W::Bold,
            readable_accent(col),
            H::Right,
        );
        if has_sub_line {
            let sub_y = 28.5;
            if !side_txt.is_empty() {
                mc.centered_text(
                    pad_x,
                    sub_y,
                    &mc.fit(&side_txt, 8.4, W::Regular, (w * 0.52).max(32.0)),
                    8.4,
                    W::Regular,
                    theme::GRAY,
                    H::Left,
                );
            }
            if !reset_shown.is_empty() {
                mc.centered_text(
                    w - pad_x,
                    sub_y,
                    &mc.fit(&reset_shown, 8.4, W::Regular, (w * 0.48).max(32.0)),
                    8.4,
                    W::Regular,
                    theme::GRAY,
                    H::Right,
                );
            }
        }
    } else {
        let side_w = if side_txt.is_empty() { 0.0 } else { mc.text_w(&side_txt, 8.4, W::Regular) + 6.0 };
        mc.text(
            pad_x,
            12.5,
            &mc.fit(&label, lbl_sz, W::Semibold, (w - pad_x * 2.0 - side_w).max(28.0)),
            lbl_sz,
            W::Semibold,
            theme::GRAY,
            H::Left,
        );
        if !side_txt.is_empty() {
            mc.text(w - pad_x, 12.5, &side_txt, 8.4, W::Regular, theme::GRAY, H::Right);
        }

        let num_y = if compact { 28.0 } else { 30.0 };
        let reset_max = (w * 0.48).max(36.0);
        let reset_w = if reset_shown.is_empty() {
            0.0
        } else {
            mc.text_w(&mc.fit(&reset_shown, 8.4, W::Regular, reset_max), 8.4, W::Regular) + 6.0
        };
        mc.text(
            pad_x,
            num_y,
            &mc.fit(&main_val, num_sz, W::Bold, (w - pad_x * 2.0 - reset_w).max(30.0)),
            num_sz,
            W::Bold,
            col,
            H::Left,
        );
        if !reset_shown.is_empty() {
            mc.text(
                w - pad_x,
                num_y,
                &mc.fit(&reset_shown, 8.4, W::Regular, reset_max),
                8.4,
                W::Regular,
                theme::GRAY,
                H::Right,
            );
        }

        let bar_y = if compact { 34.5 } else { 37.5 };
        let bar_w = (w - pad_x * 2.0).max(24.0);
        mc.fill(pad_x, bar_y, bar_w, 4.8, 2.4, Color32::from_white_alpha(20));
        let fill_f = bar_frac.clamp(0.0, 1.0);
        if fill_f > 0.008 {
            mc.fill(pad_x, bar_y, (bar_w * fill_f).max(4.0), 4.8, 2.4, col);
        }
    }
}

fn source_has_local_logs(source: BrimSource) -> bool {
    matches!(
        source,
        BrimSource::Claude
            | BrimSource::Codex
            | BrimSource::Antigravity
            | BrimSource::Cursor
            | BrimSource::CodeAgent
            | BrimSource::CommandCode
            | BrimSource::WorkBuddy
            | BrimSource::WorkBuddyAi
            | BrimSource::Qoder
            | BrimSource::QoderCn
            | BrimSource::OpenCode
            | BrimSource::OpenCodeGo
            | BrimSource::Kimi
            | BrimSource::KimiApi
    )
}

fn draw_usage_footer(
    ui: &mut egui::Ui,
    brim: &mut BrimQuotaState,
    entry: &BrimEntry,
    brand: Color32,
    compact: bool,
) {
    let summary = brim.local_usage.get(&entry.source).cloned();
    let show = summary.as_ref().is_some_and(|s| s.available) || source_has_local_logs(entry.source);
    if !show {
        return;
    }

    ui.add_space(4.0);
    let w = ui.available_width().max(84.0);
    let (sep_r, _) = ui.allocate_exact_size(egui::vec2(w, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(sep_r, 0.0, Color32::from_white_alpha(22));
    ui.add_space(3.0);

    let sum = summary.unwrap_or_else(|| LocalUsageSummary {
        available: false,
        note: "点击查看最近本地 Token 与费用明细".into(),
        ..Default::default()
    });

    for (days, caption, tokens, cost) in [
        (1u8, "今日", sum.today_tokens, sum.today_cost),
        (7u8, "七日", sum.week_tokens, sum.week_cost),
    ] {
        let row_h = if compact { 18.0 } else { 20.0 };
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, row_h), egui::Sense::click());
        let rc = Card::new(ui, rect.min, rect);
        if resp.hovered() {
            rc.fill(0.0, 0.0, w, row_h, 5.0, Color32::from_white_alpha(14));
        }
        let y = row_h * 0.5 + 3.4;
        rc.text(4.0, y, caption, 9.4, W::Regular, theme::GRAY, H::Left);

        let tok_txt = if sum.available || tokens > 0 {
            format_tokens_compact(tokens)
        } else {
            "—".into()
        };
        let cost_txt = if sum.available || tokens > 0 {
            format_usd(&cost)
        } else {
            "—".into()
        };

        rc.text(36.0, y, &tok_txt, 9.6, W::Semibold, Color32::from_white_alpha(210), H::Left);
        rc.text(w - 14.0, y, &cost_txt, 9.8, W::Bold, theme::WHITE, H::Right);
        rc.text(w - 4.0, y, "›", 10.5, W::Semibold, theme::GRAY, H::Right);

        let tip = if sum.available {
            format!("{} · {tokens} tokens · 点击查看模型明细与趋势", sum.note)
        } else {
            sum.note.clone()
        };
        if resp.on_hover_text(tip).clicked() {
            brim.detail_view = Some((entry.id.clone(), days, false));
        }
    }
    let _ = brand;
}

fn draw_inline_model_details(
    ui: &mut egui::Ui,
    brim: &mut BrimQuotaState,
    entry: &BrimEntry,
    brand: Color32,
    days: u8,
    show_chart: bool,
) {
    let w = ui.available_width().max(100.0);
    ui.set_max_width(w);
    let mut back_clicked = false;
    let mut next_days = days;
    let mut next_chart = show_chart;
    let cur_sum = brim.local_usage.get(&entry.source);
    let total_tok = cur_sum.map(|s| if days == 1 { s.today_tokens } else { s.week_tokens }).unwrap_or(0);
    let total_cost = cur_sum.map(|s| if days == 1 { s.today_cost } else { s.week_cost });

    // 第 1 行：返回按钮 + 来源名称 + 当前时段总计（严格约束在宽度 w 内，不与筛选按钮重叠）
    let (r1_rect, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
    let r1 = Card::new(ui, r1_rect.min, r1_rect);
    let back_w = 44.0_f32;
    let back_hit = ui
        .interact(
            r1.rect(0.0, 1.0, back_w, 18.0),
            egui::Id::new(("brim-detail-back", &entry.id)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    r1.fill(
        0.0,
        1.0,
        back_w,
        18.0,
        6.0,
        Color32::from_white_alpha(if back_hit.hovered() { 34 } else { 18 }),
    );
    r1.centered_text(back_w * 0.5, 10.0, "‹ 返回", 9.6, W::Semibold, theme::WHITE, H::Center);
    if back_hit.clicked() {
        back_clicked = true;
    }

    let summary_txt = if total_tok > 0 {
        let cost_part = total_cost
            .filter(|c| c.has_value())
            .map(|c| format!(" · {}", format_usd(&c)))
            .unwrap_or_default();
        format!("{}{cost_part}", format_tokens_compact(total_tok))
    } else {
        String::new()
    };
    let summary_w = if summary_txt.is_empty() {
        0.0
    } else {
        r1.text_w(&summary_txt, 9.2, W::Semibold) + 6.0
    };
    if !summary_txt.is_empty() {
        r1.text(w - 2.0, 13.5, &summary_txt, 9.2, W::Semibold, brand, H::Right);
    }
    let name_x = back_w + 6.0;
    let name_max = (w - name_x - summary_w - 2.0).max(28.0);
    r1.text(
        name_x,
        13.8,
        &r1.fit(&entry.display_name(), 10.6, W::Bold, name_max),
        10.6,
        W::Bold,
        theme::WHITE,
        H::Left,
    );

    if back_clicked {
        brim.detail_view = None;
        return;
    }

    ui.add_space(3.0);
    // 第 2 行：左侧「今日 / 7日」，右侧「模型 / 趋势图」分段按钮（完全不互相覆盖）
    let (r2_rect, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), egui::Sense::hover());
    let r2 = Card::new(ui, r2_rect.min, r2_rect);
    let draw_pill = |id_tag: &str, x: f32, pw: f32, label: &str, active: bool| -> bool {
        let rect = r2.rect(x, 1.0, pw, 18.0);
        let resp = ui
            .interact(rect, egui::Id::new(("brim-detail-tab", &entry.id, id_tag)), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let bg = if active {
            Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 64)
        } else if resp.hovered() {
            Color32::from_white_alpha(26)
        } else {
            Color32::from_white_alpha(12)
        };
        r2.fill(x, 1.0, pw, 18.0, 6.0, bg);
        if active {
            r2.stroke(
                x,
                1.0,
                pw,
                18.0,
                6.0,
                0.8,
                Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 150),
            );
        }
        r2.centered_text(
            x + pw * 0.5,
            10.0,
            label,
            9.2,
            if active { W::Bold } else { W::Semibold },
            if active { theme::WHITE } else { theme::GRAY },
            H::Center,
        );
        resp.clicked()
    };

    let period_w = ((w - 14.0) * 0.21).clamp(28.0, 36.0);
    if draw_pill("d1", 0.0, period_w, "今日", days == 1) {
        next_days = 1;
    }
    if draw_pill("d7", period_w + 3.0, period_w, "7日", days == 7) {
        next_days = 7;
    }
    let chart_w = ((w - 14.0) * 0.27).clamp(38.0, 46.0);
    let model_w = ((w - 14.0) * 0.21).clamp(28.0, 36.0);
    if draw_pill("chart", w - chart_w, chart_w, "趋势图", show_chart) {
        next_chart = true;
    }
    if draw_pill("models", w - chart_w - 3.0 - model_w, model_w, "模型", !show_chart) {
        next_chart = false;
    }

    if next_days != days || next_chart != show_chart {
        brim.detail_view = Some((entry.id.clone(), next_days, next_chart));
    }

    ui.add_space(4.0);
    let Some(sum) = brim.local_usage.get(&entry.source) else {
        ui.add(
            egui::Label::new(egui::RichText::new(crate::locale::tx("正在扫描本机会话记录…")).size(10.0).color(theme::GRAY))
                .wrap(),
        );
        return;
    };

    if next_chart {
        let buckets: &[TrendBucket] = if next_days == 1 {
            &sum.hourly_today
        } else {
            &sum.daily_7d
        };
        draw_usage_trend_graph(ui, buckets, w, brand);
        return;
    }

    let rows = if next_days == 1 {
        &sum.models_today
    } else {
        &sum.models_week
    };
    if rows.is_empty() {
        ui.add(
            egui::Label::new(
                egui::RichText::new(crate::locale::tx("该时段内无本机 Token 用量记录。"))
                    .size(10.0)
                    .color(theme::GRAY),
            )
            .wrap(),
        );
        if !sum.note.trim().is_empty() {
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&sum.note)
                        .size(9.2)
                        .color(Color32::from_gray(135)),
                )
                .wrap(),
            );
        }
        return;
    }

    for row in rows.iter().take(12) {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
        let rc = Card::new(ui, rect.min, rect);
        rc.fill(0.0, 0.0, w, 22.0, 6.0, Color32::from_white_alpha(if resp.hovered() { 14 } else { 8 }));
        let cost_txt = format_usd(&row.cost);
        let tok_txt = format_tokens_compact(row.tokens);
        let cw = rc.text_w(&cost_txt, 9.6, W::Bold);
        let tw = rc.text_w(&tok_txt, 9.2, W::Semibold);
        let max_m = (w - cw - tw - 26.0).max(32.0);
        rc.text(7.0, 14.2, &rc.fit(&row.model, 9.6, W::Semibold, max_m), 9.6, W::Semibold, theme::WHITE, H::Left);
        rc.text(w - cw - 12.0, 14.2, &tok_txt, 9.2, W::Regular, theme::GRAY, H::Right);
        rc.text(w - 7.0, 14.2, &cost_txt, 9.6, W::Bold, brand, H::Right);
        resp.on_hover_text(format!(
            "{}\n输入 {} · 缓存读 {} · 缓存写 {} · 输出 {}",
            row.model,
            format_tokens_compact(row.input),
            format_tokens_compact(row.cache_read),
            format_tokens_compact(row.cache_write),
            format_tokens_compact(row.output),
        ));
        ui.add_space(2.0);
    }
}

fn draw_usage_trend_graph(ui: &mut egui::Ui, buckets: &[TrendBucket], w: f32, brand: Color32) {
    if buckets.is_empty() {
        ui.label(egui::RichText::new(crate::locale::tx("暂无趋势数据")).size(10.0).color(theme::GRAY));
        return;
    }
    let graph_h = 84.0_f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, graph_h), egui::Sense::hover());
    let gc = Card::new(ui, rect.min, rect);
    gc.fill(0.0, 0.0, w, graph_h, 8.0, Color32::from_white_alpha(6));

    let peak_tok = buckets.iter().map(|b| b.tokens).max().unwrap_or(0).max(1);
    let n = buckets.len();
    let pad_x = 8.0_f32;
    let avail = (w - pad_x * 2.0).max(20.0);
    let gap = if n <= 1 { 0.0 } else { (avail / n as f32 * 0.22).min(5.0).max(1.5) };
    let bar_w = ((avail - gap * (n.saturating_sub(1) as f32)) / n as f32).max(2.0);
    let plot_h = 54.0_f32;
    let base_y = 66.0_f32;
    let label_step = if n <= 7 { 1 } else if n <= 14 { 3 } else { 4 };

    for (i, b) in buckets.iter().enumerate() {
        let x = pad_x + i as f32 * (bar_w + gap);
        let h_frac = (b.tokens as f32 / peak_tok as f32).clamp(0.0, 1.0);
        let bh = if b.tokens > 0 { (plot_h * h_frac).max(3.0) } else { 1.5 };
        let bar_rect = gc.rect(x, base_y - bh, bar_w, bh);
        let resp = ui.interact(
            bar_rect.expand2(egui::vec2(1.5, 4.0)),
            egui::Id::new(("brim-trend-bar", i, &b.start_secs)),
            egui::Sense::hover(),
        );
        let col = if b.tokens == 0 {
            Color32::from_white_alpha(26)
        } else if resp.hovered() {
            theme::WHITE
        } else {
            brand
        };
        gc.fill(x, base_y - bh, bar_w, bh, (bar_w * 0.35).min(3.0), col);
        if i % label_step == 0 || i + 1 == n {
            gc.text(x + bar_w * 0.5, graph_h - 4.0, &b.label, 7.6, W::Regular, theme::GRAY, H::Center);
        }
        resp.on_hover_text(format!(
            "{}\n{} tokens · {}",
            b.full_label,
            format_tokens_compact(b.tokens),
            format_usd(&b.cost)
        ));
    }
}

#[allow(dead_code)]

fn draw_metric_row_ui(
    ui: &mut egui::Ui,
    m: &UsageMetric,
    entry: &BrimEntry,
    brand: Color32,
    now_secs: i64,
    _ring: &ComputedRing,
) {
    let used_pct = QuotaRing::used(m, &entry.quota_targets, entry.balance_target);
    let col = used_pct
        .map(|u| QuotaRing::color_for_used_pct(u, brand))
        .unwrap_or(brand);
    let w = ui.available_width().max(96.0);
    let val_str = if m.kind == MetricKind::Percent {
        used_pct
            .map(crate::quota_brim::metrics::format_pct)
            .unwrap_or_else(|| m.value_text_clean())
    } else {
        let raw = m.value_text_clean();
        if raw.is_empty() {
            used_pct
                .map(crate::quota_brim::metrics::format_pct)
                .unwrap_or_else(|| "—".into())
        } else {
            raw
        }
    };
    let right_note = m
        .reset_at
        .map(|ts| format_reset_countdown(ts, now_secs))
        .unwrap_or_else(|| {
            if !m.reset_text.is_empty() {
                m.reset_text.clone()
            } else {
                m.note.clone()
            }
        });
    let has_bar = used_pct.is_some() || m.kind == MetricKind::Text;
    let h = if has_bar { 34.0 } else { 25.0 };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let mc = Card::new(ui, rect.min, rect);

    mc.fill(0.0, 0.0, w, h, 8.0, Color32::from_white_alpha(10));
    let val_w = mc.text_w(&val_str, 10.2, W::Bold);
    let label_max_w = (w - 22.0 - val_w).max(28.0);
    let label_font = if w < 190.0 { 9.6 } else { 10.6 };
    mc.text(8.0, 14.0, &mc.fit(&m.label, label_font, W::Semibold, label_max_w), label_font, W::Semibold, theme::WHITE, H::Left);
    mc.text(w - 8.0, 14.0, &val_str, if w < 190.0 { 9.8 } else { 10.8 }, W::Bold, col, H::Right);
    if !right_note.is_empty() && !has_bar && w >= 190.0 {
        mc.text(w - 86.0, 14.0, &right_note, 9.2, W::Regular, theme::GRAY, H::Right);
    }

    if has_bar {
        let bar_x = 8.0;
        let bar_y = 22.0;
        let show_note = !right_note.is_empty() && w >= 145.0;
        let bar_w = if show_note {
            if w < 190.0 { (w - 78.0).max(32.0) } else { (w - 125.0).max(90.0) }
        } else {
            (w - 16.0).max(24.0)
        };
        let frac = used_pct.map(|u| (u / 100.0) as f32).unwrap_or(1.0).clamp(0.0, 1.0);
        mc.fill(bar_x, bar_y, bar_w, 5.0, 2.5, Color32::from_white_alpha(20));
        if frac > 0.01 {
            mc.fill(bar_x, bar_y, bar_w * frac, 5.0, 2.5, col);
        }
        if show_note {
            let note_max = (w - bar_x - bar_w - 14.0).max(24.0);
            mc.text(w - 8.0, 26.5, &mc.fit(&right_note, 8.4, W::Regular, note_max), 8.4, W::Regular, theme::GRAY, H::Right);
        }
    }
}

// ============================================================================
// 3. Settings Tab 11 (`设置 › AI 额度`, Single-line titles + `ⓘ` tooltips)
// ============================================================================

const FIGURE2_CORE_TOOLS: &[(BrimSource, &str)] = &[
    (BrimSource::Claude, "Claude Code"),
    (BrimSource::Codex, "Codex"),
    (BrimSource::Dsh, "DeepSeek Harness（DSH）"),
    (BrimSource::WorkBuddy, "WorkBuddy"),
    (BrimSource::Antigravity, "Antigravity"),
];

fn tool_card_display_name(entry: &BrimEntry) -> String {
    if !entry.alias.trim().is_empty() {
        return entry.alias.trim().to_owned();
    }
    for &(src, title) in FIGURE2_CORE_TOOLS {
        if entry.source == src {
            return title.to_owned();
        }
    }
    entry.display_name()
}

fn draw_tool_card_icon(ui: &mut egui::Ui, source: BrimSource, enabled: bool) {
    let size = 28.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(tex) = crate::quota_ui::brim_source_icon(ui.ctx(), source, 64) {
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let brand = source.brand_color();
    let bg = if enabled {
        Color32::from_rgba_unmultiplied(brand.r(), brand.g(), brand.b(), 210)
    } else {
        Color32::from_gray(72)
    };
    ui.painter().rect_filled(rect, 6.0, bg);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        source.short_badge(),
        egui::FontId::proportional(10.5),
        if enabled { Color32::WHITE } else { Color32::from_gray(175) },
    );
}

fn draw_tool_status_pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(crate::locale::tx(text)).size(11.5).color(fg))
                    .selectable(false),
            );
        });
}

fn draw_chevron_icon(ui: &mut egui::Ui, expand_t: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    let c = rect.center();
    let dx = 4.2;
    let dy = 2.4 * (1.0 - 2.0 * expand_t.clamp(0.0, 1.0));
    let stroke = egui::Stroke::new(1.6_f32, color);
    ui.painter().line_segment([egui::pos2(c.x - dx, c.y - dy), egui::pos2(c.x, c.y + dy)], stroke);
    ui.painter().line_segment([egui::pos2(c.x, c.y + dy), egui::pos2(c.x + dx, c.y - dy)], stroke);
    resp
}

pub fn draw_settings(app: &mut App, ui: &mut egui::Ui) {
    let brim = &mut app.quota.brim;
    let mut cfg_changed = false;

    // 1. 顶部全局设置卡（对应图 2 顶部开关区域）
    settings_card(ui, |ui| {
        let enabled_before = brim.config.enabled;
        crate::extras::setting_row(
            ui,
            "启用 AI 额度",
            "开启后在后台轮询各 AI 工具剩余额度并在灵动岛与拓展页展示",
            &mut brim.config.enabled,
        );
        cfg_changed |= brim.config.enabled != enabled_before;
        let compact_before = brim.config.compact;
        crate::extras::setting_row(
            ui,
            "常驻条显示配额环",
            "开启后将已固定的额度源绘制在灵动岛常驻胶囊与侧边停靠条中",
            &mut brim.config.compact,
        );
        cfg_changed |= brim.config.compact != compact_before;
        let style_opts = [
            (QuotaRingStyle::Nested, "多层嵌套环"),
            (QuotaRingStyle::Single, "单环"),
        ];
        settings_control_row(ui, "配额环样式", SETTINGS_LABEL_W, |ui| {
            ui.horizontal(|ui| {
                if settings_segmented(ui, &mut brim.config.ring_style, &style_opts, 84.0) {
                    cfg_changed = true;
                }
            })
            .response
        });
        let rem_opts = [(false, "显示已用"), (true, "显示剩余")];
        settings_control_row(ui, "环比例方向", SETTINGS_LABEL_W, |ui| {
            ui.horizontal(|ui| {
                if settings_segmented(ui, &mut brim.config.ring_remaining, &rem_opts, 76.0) {
                    cfg_changed = true;
                }
            })
            .response
        });
        settings_control_row(ui, "轮询间隔", SETTINGS_LABEL_W, |ui| {
            ui.horizontal(|ui| {
                let mut mins = (brim.config.refresh_interval_secs / 60).clamp(1, 30) as f32;
                let resp = ui.add(
                    egui::Slider::new(&mut mins, 1.0..=30.0)
                        .step_by(1.0)
                        .suffix(crate::locale::tx(" 分钟")),
                );
                if resp.changed() {
                    brim.config.refresh_interval_secs = (mins as u64).clamp(1, 30) * 60;
                    cfg_changed = true;
                }
            })
            .response
        });
    });

    if !brim.note.is_empty() {
        ui.add_space(6.0);
        settings_status(ui, &brim.note, false);
    }

    // 2. 「工具」分组标题与统一设置卡片（与上方设置卡同宽、同材质、同分割线）
    let dark_mode = ui.visuals().dark_mode;
    let title_color = crate::settings_theme::color(
        ui.ctx(),
        Color32::from_gray(242),
        Color32::from_rgb(24, 28, 36),
    );
    let muted_color = crate::settings_theme::color(
        ui.ctx(),
        Color32::from_gray(156),
        Color32::from_gray(104),
    );
    {
        let first_id = egui::Id::new("tw_page_first_section_title");
        let is_first = ui.data(|d| d.get_temp::<bool>(first_id)).unwrap_or(false);
        if is_first {
            ui.data_mut(|d| d.insert_temp(first_id, false));
        } else {
            ui.add_space(28.0);
        }
        let header_title_col = crate::settings_theme::color(ui.ctx(), Color32::WHITE, Color32::BLACK);
        let _btn_fg = crate::settings_theme::color(ui.ctx(), Color32::from_gray(232), Color32::from_gray(36));
        let _btn_bg = crate::settings_theme::color(
            ui.ctx(),
            Color32::from_rgb(46, 48, 54),
            Color32::from_rgb(238, 240, 245),
        );
        let _btn_stroke = egui::Stroke::new(1.0_f32,
            crate::settings_theme::color(
                ui.ctx(),
                Color32::from_white_alpha(22),
                Color32::from_black_alpha(20),
            ),
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(
                egui::Label::new(
                    egui::RichText::new(crate::locale::tx("工具"))
                        .size(if cfg!(test) { 12.0 } else { 26.0 })
                        .color(header_title_col),
                )
                .selectable(false),
            );
            ui.add_space(4.0);
            if crate::settings_theme::settings_button_sized(
                ui,
                "扫描本机工具",
                egui::vec2(96.0, 30.0),
            )
            .clicked()
            {
                brim.discover_and_merge();
            }
            let ref_lbl = if brim.busy.is_empty() {
                "全部刷新"
            } else {
                "正在刷新…"
            };
            if crate::settings_theme::settings_button_sized(
                ui,
                ref_lbl,
                egui::vec2(78.0, 30.0),
            )
            .clicked()
            {
                brim.trigger_refresh();
            }
        });
        ui.add_space(14.0);
    }

    let mut ordered_ids: Vec<String> = Vec::new();
    let mut missing_core: Vec<(BrimSource, &'static str)> = Vec::new();
    for &(core_src, core_label) in FIGURE2_CORE_TOOLS {
        let mut matched = false;
        for e in &brim.config.entries {
            if e.source == core_src {
                ordered_ids.push(e.id.clone());
                matched = true;
            }
        }
        if !matched {
            missing_core.push((core_src, core_label));
        }
    }
    for e in &brim.config.entries {
        if !ordered_ids.iter().any(|id| id == &e.id) {
            ordered_ids.push(e.id.clone());
        }
    }

    let mut to_remove: Option<String> = None;
    let mut to_refresh: Option<String> = None;
    let mut to_test: Option<String> = None;
    let mut to_add_core: Option<(BrimSource, bool)> = None;

    let pill_idle_bg = crate::settings_theme::color(
        ui.ctx(),
        Color32::from_white_alpha(14),
        Color32::from_black_alpha(10),
    );
    let pill_idle_fg = crate::settings_theme::color(
        ui.ctx(),
        Color32::from_gray(178),
        Color32::from_gray(96),
    );

    settings_card(ui, |ui| {
        let mut row_idx = 0usize;

        for id in ordered_ids {
            let Some(pos) = brim.config.entries.iter().position(|e| e.id == id) else {
                continue;
            };
            if row_idx > 0 {
                crate::extras::twinkle_card_break(ui);
            }
            row_idx += 1;

            let entry_snap = brim.config.entries[pos].clone();
            let is_expanded = brim.expanded_entry.as_deref() == Some(id.as_str());
            let expand_t = ui
                .ctx()
                .animate_bool_with_time(egui::Id::new(("fly-tool-expand-anim", &id)), is_expanded, 0.22);
            let ease = 1.0 - (1.0 - expand_t).powi(3);
            let is_busy = brim.busy.contains(&id);
            let is_testing = brim.testing.contains(&id);
            let snap_opt = brim.snapshots.get(&id).cloned();
            let err_opt = brim.errors.get(&id).cloned();

            let badge: Option<(String, Color32, Color32, Option<String>)> = if !entry_snap.enabled {
                None
            } else if is_testing {
                Some((
                    "测试中…".to_owned(),
                    if dark_mode { Color32::from_rgb(147, 197, 253) } else { Color32::from_rgb(29, 78, 216) },
                    Color32::from_rgba_unmultiplied(59, 130, 246, if dark_mode { 32 } else { 22 }),
                    None,
                ))
            } else if is_busy && snap_opt.is_none() {
                Some((
                    "刷新中".to_owned(),
                    if dark_mode { Color32::from_rgb(147, 197, 253) } else { Color32::from_rgb(29, 78, 216) },
                    Color32::from_rgba_unmultiplied(59, 130, 246, if dark_mode { 32 } else { 22 }),
                    None,
                ))
            } else if let Some(ref e) = err_opt {
                let expired = e.contains("过期") || e.contains("失效") || e.contains("401") || e.contains("403");
                if expired {
                    Some((
                        "已过期".to_owned(),
                        if dark_mode { Color32::from_rgb(252, 165, 165) } else { Color32::from_rgb(185, 28, 28) },
                        Color32::from_rgba_unmultiplied(239, 68, 68, if dark_mode { 36 } else { 22 }),
                        Some(e.clone()),
                    ))
                } else {
                    Some(("未连接".to_owned(), pill_idle_fg, pill_idle_bg, Some(e.clone())))
                }
            } else if let Some(ref s) = snap_opt {
                let ring = QuotaRing::compute(
                    s,
                    brim.config.ring_style,
                    &entry_snap.ring_quotas,
                    &entry_snap.single_ring_quota,
                    &entry_snap.quota_targets,
                    entry_snap.balance_target,
                    brim.config.ring_remaining,
                    entry_snap.source.brand_color(),
                    now_epoch_secs(),
                );
                let brief = clip_one_line(&ring.detail, 28);
                if brief.is_empty() {
                    None
                } else {
                    Some((
                        brief,
                        if dark_mode { Color32::from_rgb(134, 239, 172) } else { Color32::from_rgb(15, 118, 72) },
                        Color32::from_rgba_unmultiplied(34, 197, 94, if dark_mode { 30 } else { 22 }),
                        Some(ring.tooltip_lines.join("\n")),
                    ))
                }
            } else {
                Some(("未连接".to_owned(), pill_idle_fg, pill_idle_bg, None))
            };

            let row_w = ui.available_width();
            let mut toggle_expand = false;
            let mut switch_rect = egui::Rect::NOTHING;

            let hdr_resp = ui.allocate_ui_with_layout(
                egui::vec2(row_w, 42.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let sw_before = ui.cursor().right_top();
                    if crate::extras::switch(ui, &mut brim.config.entries[pos].enabled) {
                        cfg_changed = true;
                        if brim.config.entries[pos].enabled {
                            to_refresh = Some(id.clone());
                        }
                    }
                    switch_rect = egui::Rect::from_min_max(
                        egui::pos2(sw_before.x - 46.0, sw_before.y - 2.0),
                        egui::pos2(sw_before.x + 4.0, sw_before.y + 40.0),
                    );
                    if draw_chevron_icon(ui, ease, muted_color).clicked() {
                        toggle_expand = true;
                    }

                    let left_w = ui.available_width().max(100.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_w, 42.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(left_w);
                            ui.spacing_mut().item_spacing.x = 10.0;
                            draw_tool_card_icon(ui, entry_snap.source, entry_snap.enabled);
                            let name_col = if entry_snap.enabled {
                                title_color
                            } else {
                                muted_color
                            };
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tool_card_display_name(&entry_snap))
                                        .size(13.5)
                                        .color(name_col),
                                )
                                .selectable(false),
                            );
                            if let Some((b_text, b_fg, b_bg, b_tip)) = badge {
                                let b_resp = ui
                                    .scope(|ui| draw_tool_status_pill(ui, &b_text, b_fg, b_bg))
                                    .response;
                                if let Some(tip) = b_tip {
                                    b_resp.on_hover_text(tip);
                                }
                            }
                        },
                    );
                },
            );

            let clickable_rect = egui::Rect::from_min_max(
                hdr_resp.response.rect.min,
                egui::pos2((switch_rect.min.x - 4.0).max(hdr_resp.response.rect.min.x + 40.0), hdr_resp.response.rect.max.y),
            );
            let row_hit = ui
                .interact(clickable_rect, egui::Id::new(("fly-tool-hdr-full", &id)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if row_hit.clicked() {
                toggle_expand = true;
            }

            if toggle_expand {
                brim.expanded_entry = if is_expanded { None } else { Some(id.clone()) };
            }

            if expand_t > 0.01 {
                let body_h_id = egui::Id::new(("fly-tool-body-h", &id));
                let known_h = ui.data(|d| d.get_temp::<f32>(body_h_id)).unwrap_or(180.0);
                let animating = expand_t < 0.995;

                ui.scope(|ui| {
                    ui.set_opacity(ease);
                    if animating {
                        let target_h = (known_h * ease).max(1.0);
                        let clip_start = ui.cursor().min;
                        let avail_w = ui.available_width();
                        let clip_rect = egui::Rect::from_min_size(clip_start, egui::vec2(avail_w, target_h));
                        ui.set_clip_rect(clip_rect.intersect(ui.clip_rect()));
                        let mut inner_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(egui::Rect::from_min_size(clip_start, egui::vec2(avail_w, known_h.max(400.0))))
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        inner_ui.set_clip_rect(clip_rect.intersect(ui.clip_rect()));
                        inner_ui.set_opacity(ease);
                        inner_ui.add_space(6.0);
                        draw_expanded_entry_editor(
                            &mut inner_ui,
                            brim,
                            pos,
                            snap_opt.as_ref(),
                            &mut cfg_changed,
                            &mut to_refresh,
                            &mut to_test,
                            &mut to_remove,
                        );
                        inner_ui.add_space(6.0);
                        let measured_h = (inner_ui.min_rect().height()).max(40.0);
                        ui.data_mut(|d| d.insert_temp(body_h_id, measured_h));
                        ui.allocate_space(egui::vec2(avail_w, target_h));
                    } else {
                        let start_y = ui.cursor().min.y;
                        ui.add_space(6.0);
                        draw_expanded_entry_editor(
                            ui,
                            brim,
                            pos,
                            snap_opt.as_ref(),
                            &mut cfg_changed,
                            &mut to_refresh,
                            &mut to_test,
                            &mut to_remove,
                        );
                        ui.add_space(6.0);
                        let measured_h = (ui.cursor().min.y - start_y).max(40.0);
                        ui.data_mut(|d| d.insert_temp(body_h_id, measured_h));
                    }
                });
            }
        }

        for (core_src, core_label) in missing_core {
            if row_idx > 0 {
                crate::extras::twinkle_card_break(ui);
            }
            row_idx += 1;

            let row_w = ui.available_width();
            let mut sw = false;
            let mut switch_rect = egui::Rect::NOTHING;

            let hdr_resp = ui.allocate_ui_with_layout(
                egui::vec2(row_w, 42.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let sw_before = ui.cursor().right_top();
                    if crate::extras::switch(ui, &mut sw) && sw {
                        to_add_core = Some((core_src, true));
                    }
                    switch_rect = egui::Rect::from_min_max(
                        egui::pos2(sw_before.x - 46.0, sw_before.y - 2.0),
                        egui::pos2(sw_before.x + 4.0, sw_before.y + 40.0),
                    );
                    if draw_chevron_icon(ui, 0.0, muted_color).clicked() {
                        to_add_core = Some((core_src, true));
                    }
                    let left_w = ui.available_width().max(100.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_w, 42.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(left_w);
                            ui.spacing_mut().item_spacing.x = 10.0;
                            draw_tool_card_icon(ui, core_src, false);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(core_label)
                                        .size(13.5)
                                        .color(muted_color),
                                )
                                .selectable(false),
                            );
                            draw_tool_status_pill(ui, "未连接", pill_idle_fg, pill_idle_bg);
                        },
                    );
                },
            );
            let clickable_rect = egui::Rect::from_min_max(
                hdr_resp.response.rect.min,
                egui::pos2((switch_rect.min.x - 4.0).max(hdr_resp.response.rect.min.x + 40.0), hdr_resp.response.rect.max.y),
            );
            let row_hit = ui
                .interact(clickable_rect, egui::Id::new(("fly-core-hdr-full", core_src.key())), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if row_hit.clicked() {
                to_add_core = Some((core_src, true));
            }
        }
    });

    if let Some((src, expand)) = to_add_core {
        brim.add_entry(src);
        if expand {
            if let Some(last) = brim.config.entries.last() {
                brim.expanded_entry = Some(last.id.clone());
            }
        }
    }
    if let Some(id) = to_remove {
        brim.remove_entry(&id);
    }
    if let Some(id) = to_refresh {
        brim.trigger_entry_refresh(&id);
    }
    if let Some(id) = to_test {
        brim.test_connection(&id);
    }

    // 3. 底部链接栏（与图 2 「在插件市场获取更多 AI 工具」蓝色链接一致）
    ui.add_space(4.0);
    let link_blue = Color32::from_rgb(76, 166, 255);
    ui.horizontal(|ui| {
        let more_btn = ui.add(
            egui::Button::new(
                egui::RichText::new(crate::locale::tx(if brim.add_picker_open {
                    "收起更多 AI 工具"
                } else {
                    "在插件市场获取更多 AI 工具"
                }))
                .size(13.0)
                .color(link_blue),
            )
            .frame(false),
        );
        if more_btn.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            brim.add_picker_open = !brim.add_picker_open;
        }


    });

    if brim.add_picker_open {
        draw_source_picker_panel(brim, ui);
    }

    if cfg_changed {
        brim.save_config();
    }
}

fn draw_source_picker_panel(brim: &mut BrimQuotaState, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    settings_card(ui, |ui| {
        ui.horizontal(|ui| {
            settings_label(ui, "选择要添加的 AI 工具（共 40 个）");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(crate::locale::tx("关闭")).clicked() {
                    brim.add_picker_open = false;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("搜索："));
            ui.add(
                egui::TextEdit::singleline(&mut brim.add_search)
                    .desired_width(220.0)
                    .hint_text(crate::locale::tx("输入名称或标识，例如 豆包 / Kimi / New API…")),
            );
        });
        ui.add_space(4.0);
        let q = brim.add_search.trim().to_ascii_lowercase();
        let matches = |src: BrimSource| {
            q.is_empty()
                || src.name().to_ascii_lowercase().contains(&q)
                || src.key().contains(&q)
        };

        let auto_list: Vec<BrimSource> = AUTOMATIC_SOURCES
            .iter()
            .copied()
            .filter(|&s| matches(s))
            .collect();
        let manual_list: Vec<BrimSource> = MANUAL_SOURCES
            .iter()
            .copied()
            .filter(|&s| matches(s))
            .collect();

        if !auto_list.is_empty() {
            ui.label(egui::RichText::new(crate::locale::tx("自动读取与桌面 / 网页账号 (25)")).size(12.0).strong());
            ui.horizontal_wrapped(|ui| {
                for src in auto_list {
                    let btn = egui::Button::new(src.name()).corner_radius(6.0);
                    if ui.add(btn).on_hover_text(src.description()).clicked() {
                        brim.add_entry(src);
                        brim.add_picker_open = false;
                    }
                }
            });
            ui.add_space(4.0);
        }

        if !manual_list.is_empty() {
            ui.label(egui::RichText::new(crate::locale::tx("手动密钥 / 中转站 / AK-SK / 自定义脚本 (15)")).size(12.0).strong());
            ui.horizontal_wrapped(|ui| {
                for src in manual_list {
                    let btn = egui::Button::new(src.name()).corner_radius(6.0);
                    if ui.add(btn).on_hover_text(src.description()).clicked() {
                        brim.add_entry(src);
                        brim.add_picker_open = false;
                    }
                }
            });
        }
    });
}

fn draw_expanded_entry_editor(
    ui: &mut egui::Ui,
    brim: &mut BrimQuotaState,
    pos: usize,
    snap_opt: Option<&crate::quota_brim::metrics::ProviderSnapshot>,
    cfg_changed: &mut bool,
    to_refresh: &mut Option<String>,
    to_test: &mut Option<String>,
    to_remove: &mut Option<String>,
) {
    let entry_id = brim.config.entries[pos].id.clone();
    let source = brim.config.entries[pos].source;
    let mut draft_secrets = brim
        .secret_drafts
        .get(&entry_id)
        .cloned()
        .unwrap_or_else(|| crate::quota_brim::vault::load_secrets(&entry_id, source));
    let mut save_secret_now = false;
    let sec_title_col = ui.visuals().weak_text_color();

    // ── 分区一：连接 ──────────────────────────────────────────────────────────
    ui.label(egui::RichText::new(crate::locale::tx("连接")).size(12.0).strong().color(sec_title_col));
    ui.add_space(4.0);

    // 站点地址 / HTTP / User-ID
    if source.needs_site() {
        let e = &mut brim.config.entries[pos];
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("站点地址："));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut e.site)
                        .desired_width(240.0)
                        .hint_text("https://your-site.example"),
                )
                .changed()
            {
                *cfg_changed = true;
            }
            if ui.small_button(crate::locale::tx("规范化")).clicked() {
                e.site = BrimSource::normalize_site(&e.site, true);
                *cfg_changed = true;
            }
            if ui.checkbox(&mut e.allow_http, crate::locale::tx("允许 HTTP")).changed() {
                *cfg_changed = true;
            }
        });
        if source == BrimSource::NewApi {
            ui.horizontal(|ui| {
                ui.label(crate::locale::tx("User ID（可选）："))
                    .on_hover_text(crate::locale::tx("部分 New API 分支要求通过 New-Api-User 请求头携带用户数字 ID"));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut e.user_id)
                            .desired_width(120.0)
                            .hint_text("New-Api-User"),
                    )
                    .changed()
                {
                    *cfg_changed = true;
                }
            });
        }
    }

    // 浏览器 OAuth / 设备码 / Cookie 登录
    if source.needs_browser_signin() {
        let signed_in = !draft_secrets.session.trim().is_empty()
            || crate::quota_brim::vault::load_shared_session(source).is_some();
        let active_flow = brim.auth_flows.get(&source);
        let in_progress = active_flow.is_some_and(|f| !f.done);
        let mut trigger_login = false;
        let mut trigger_cancel = false;
        let mut trigger_sign_out = false;

        ui.horizontal_wrapped(|ui| {
            ui.label(crate::locale::tx(&format!("{} 账号：", source.name())));
            if in_progress {
                if twinkle_button(ui, "取消登录", false).clicked() {
                    trigger_cancel = true;
                }
            } else {
                let lbl = if signed_in { "重新登录" } else { "浏览器登录" };
                if twinkle_button(ui, lbl, !signed_in)
                    .on_hover_text(crate::locale::tx("登录会话经 Windows DPAPI 加密后保存在本机 SecretVault 中，不写入明文 JSON"))
                    .clicked()
                {
                    trigger_login = true;
                }
            }
            if signed_in && ui.small_button(crate::locale::tx("退出登录")).clicked() {
                trigger_sign_out = true;
            }
        });

        if let Some(flow) = active_flow {
            settings_status(ui, &flow.status, flow.failed);
            if let Some(ref code) = flow.device_code {
                ui.horizontal(|ui| {
                    ui.label(crate::locale::tx("设备授权码："));
                    ui.label(egui::RichText::new(code).monospace().strong().size(14.0));
                    if ui.small_button(crate::locale::tx("复制")).clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                });
            }
        }

        if trigger_login {
            brim.start_auth(source);
        }
        if trigger_cancel {
            brim.cancel_auth(source);
        }
        if trigger_sign_out {
            sign_out(source);
            draft_secrets.session.clear();
            save_secret_now = true;
        }
    }

    // AK/SK 或 API Key
    if source.needs_ak_sk() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("AccessKey ID：");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut draft_secrets.api_key)
                        .desired_width(220.0)
                        .hint_text(crate::locale::tx("可选，填写后优先于浏览器登录")),
                )
                .changed()
            {
                brim.secret_drafts.insert(entry_id.clone(), draft_secrets.clone());
            }
        });
        ui.horizontal(|ui| {
            ui.label("Secret Access Key：");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut draft_secrets.secret_key)
                        .password(true)
                        .desired_width(220.0),
                )
                .changed()
            {
                brim.secret_drafts.insert(entry_id.clone(), draft_secrets.clone());
            }
            if ui.small_button(crate::locale::tx("保存凭据")).clicked() {
                save_secret_now = true;
            }
        });
    } else if source.needs_api_key() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("API 密钥："));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut draft_secrets.api_key)
                        .password(true)
                        .desired_width(240.0)
                        .hint_text(crate::locale::tx("DPAPI 加密保存于 SecretVault")),
                )
                .changed()
            {
                brim.secret_drafts.insert(entry_id.clone(), draft_secrets.clone());
            }
            if ui.small_button(crate::locale::tx("保存密钥")).clicked() {
                save_secret_now = true;
            }
        });
    }

    // 手动 Cookie 回退（豆包 / Dola / MiMo）
    if matches!(source, BrimSource::Doubao | BrimSource::Dola | BrimSource::MiMo) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("手动 Cookie（可选）："));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut draft_secrets.session)
                        .password(true)
                        .desired_width(220.0)
                        .hint_text(crate::locale::tx("可直接粘贴 cookie 字段")),
                )
                .changed()
            {
                brim.secret_drafts.insert(entry_id.clone(), draft_secrets.clone());
            }
            if ui.small_button(crate::locale::tx("保存会话")).clicked() {
                if !draft_secrets.session.trim().starts_with('{') {
                    let wrapped = serde_json::json!({ "cookie": draft_secrets.session.trim() }).to_string();
                    draft_secrets.session = wrapped.clone();
                    let _ = crate::quota_brim::vault::save_shared_session(source, &wrapped);
                } else {
                    let _ = crate::quota_brim::vault::save_shared_session(source, draft_secrets.session.trim());
                }
                save_secret_now = true;
            }
        });
    }

    // Custom JavaScript 脚本编辑器
    if source == BrimSource::Custom {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(crate::locale::tx("fetchUsage(ctx) 脚本：")).strong())
                .on_hover_text(crate::locale::tx("脚本在 8MB 内存限制的 QuickJS 沙盒中运行，返回数组或 { metrics }"));
            if ui.small_button(crate::locale::tx("载入示例")).clicked() {
                brim.config.entries[pos].script = EXAMPLE_CHINESE.to_owned();
                *cfg_changed = true;
            }
        });
        let resp = ui.add(
            egui::TextEdit::multiline(&mut brim.config.entries[pos].script)
                .code_editor()
                .desired_rows(8)
                .desired_width(f32::INFINITY),
        );
        if resp.changed() {
            *cfg_changed = true;
        }
    }

    if let Some(err) = brim.errors.get(&entry_id) {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(err)
                .size(12.0)
                .color(Color32::from_rgb(240, 128, 128)),
        );
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if twinkle_button(ui, "测试连接", false).clicked() {
            let latest = brim
                .secret_drafts
                .get(&entry_id)
                .cloned()
                .unwrap_or_default();
            let _ = brim.save_entry_secrets(&entry_id, latest);
            *to_test = Some(entry_id.clone());
        }
        if ui.small_button(crate::locale::tx("立即刷新")).clicked() {
            *to_refresh = Some(entry_id.clone());
        }
    });

    if let Some(fb) = brim.test_results.get(&entry_id) {
        settings_status(ui, &fb.summary, !fb.ok);
        if !fb.logs.is_empty() {
            for log in fb.logs.iter().take(10) {
                ui.label(
                    egui::RichText::new(format!("› {log}"))
                        .monospace()
                        .size(11.0)
                        .color(theme::GRAY),
                );
            }
        }
    }

    // ── 分区二：额度 ──────────────────────────────────────────────────────────
    ui.add_space(10.0);
    ui.label(egui::RichText::new(crate::locale::tx("额度")).size(12.0).strong().color(sec_title_col));
    ui.add_space(4.0);

    {
        let e = &mut brim.config.entries[pos];
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut e.pinned, crate::locale::tx("固定到灵动岛")).changed() {
                *cfg_changed = true;
            }
            if source.has_online_switch() {
                if ui
                    .checkbox(&mut e.quota_online, "在线查询账号额度")
                    .on_hover_text(crate::locale::tx("关闭后仅读取本机桌面端保留的用量记录与缓存，不发送网络请求"))
                    .changed()
                {
                    *cfg_changed = true;
                    *to_refresh = Some(entry_id.clone());
                }
            }
            if source == BrimSource::Antigravity {
                if ui
                    .checkbox(&mut e.antigravity_cli, "通过 agy CLI 读取")
                    .on_hover_text(crate::locale::tx("当桌面版和 IDE 都未运行时，调用本机 agy -p /usage 获取额度"))
                    .changed()
                {
                    *cfg_changed = true;
                    *to_refresh = Some(entry_id.clone());
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("名称备注："));
            if ui
                .add(egui::TextEdit::singleline(&mut e.alias).desired_width(180.0))
                .changed()
            {
                *cfg_changed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::extras::twinkle_small_button(ui, "移除工具", false).clicked() {
                    *to_remove = Some(entry_id.clone());
                }
            });
        });
    }

    if source.has_account_balance()
        || snap_opt.is_some_and(|s| s.metrics.iter().any(|m| m.is_account_balance()))
    {
        let mut target_str = brim.config.entries[pos]
            .balance_target
            .map(|v| format!("{v}"))
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("账户余额目标值（用于环形比例）："));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut target_str)
                        .desired_width(90.0)
                        .hint_text(crate::locale::tx("例如 100")),
                )
                .changed()
            {
                let parsed = target_str.trim().parse::<f64>().ok().filter(|&v| v > 0.0);
                brim.config.entries[pos].balance_target = parsed;
                *cfg_changed = true;
            }
        });
    }

    if let Some(snap) = snap_opt {
        let choices = QuotaRing::ordered_choices(&snap.metrics);
        if !choices.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(crate::locale::tx("环显示指标："));
                let cur_single = &brim.config.entries[pos].single_ring_quota;
                if ui.selectable_label(cur_single.is_empty(), crate::locale::tx("自动排序")).clicked() {
                    brim.config.entries[pos].single_ring_quota.clear();
                    brim.config.entries[pos].ring_quotas.clear();
                    *cfg_changed = true;
                }
                for m in &choices {
                    let is_sel = brim.config.entries[pos].single_ring_quota == m.id
                        || brim.config.entries[pos].ring_quotas.contains(&m.id);
                    if ui.selectable_label(is_sel, crate::locale::tx(&m.label)).clicked() {
                        if brim.config.ring_style == QuotaRingStyle::Single {
                            brim.config.entries[pos].single_ring_quota = m.id.clone();
                        } else {
                            let list = &mut brim.config.entries[pos].ring_quotas;
                            if let Some(p) = list.iter().position(|id| id == &m.id) {
                                list.remove(p);
                            } else if list.len() < QuotaRing::MAXIMUM_RINGS {
                                list.push(m.id.clone());
                            } else {
                                list.remove(0);
                                list.push(m.id.clone());
                            }
                        }
                        *cfg_changed = true;
                    }
                }
            });
        }
    }

    if save_secret_now {
        let _ = brim.save_entry_secrets(&entry_id, draft_secrets);
        *to_refresh = Some(entry_id.clone());
    }
}

pub fn clip_one_line(s: &str, max_chars: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let mut out: String = clean.chars().take(max_chars).collect();
    if clean.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_pages_chunk_by_two_and_group_antigravity_and_claude_orgs() {
        let mut g5 = UsageMetric::percent("g5", "Gemini · 5 小时", 20.0);
        g5.window = Some(300);
        let mut g7 = UsageMetric::percent("g7", "Gemini · 每周", 10.0);
        g7.window = Some(10080);
        let mut a7 = UsageMetric::percent("a7", "Argon · 每周", 5.0);
        a7.window = Some(10080);
        let mut c5 = UsageMetric::percent("c5", "Claude · 5 小时", 40.0);
        c5.window = Some(300);
        let mut c7 = UsageMetric::percent("c7", "Claude · 每周", 50.0);
        c7.window = Some(10080);

        let ag_pages = build_quota_pages(BrimSource::Antigravity, &[c7, a7, g7, c5, g5]);
        assert_eq!(ag_pages.len(), 3);
        assert_eq!(ag_pages[0].len(), 2);
        assert!(ag_pages[0][0].label.starts_with("Gemini"));
        assert_eq!(ag_pages[1].len(), 1);
        assert!(ag_pages[1][0].label.starts_with("Argon"));
        assert_eq!(ag_pages[2].len(), 2);
        assert!(ag_pages[2][0].label.starts_with("Claude"));

        let mut p1 = UsageMetric::percent("o1:5h", "Pro · 5 小时额度", 15.0);
        p1.window = Some(300);
        let mut p2 = UsageMetric::percent("o1:7d", "Pro · 每周额度", 25.0);
        p2.window = Some(10080);
        let mut t1 = UsageMetric::percent("o2:5h", "Team · 5 小时额度", 5.0);
        t1.window = Some(300);
        let claude_pages = build_quota_pages(BrimSource::Claude, &[p1, p2, t1]);
        assert_eq!(claude_pages.len(), 2);
        assert!(claude_pages[0][0].label.starts_with("Pro"));
        assert!(claude_pages[1][0].label.starts_with("Team"));
    }
}
