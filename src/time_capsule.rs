//! #4 灵屿时光胶囊（桌面日终胶片）
//! 每日在本地持久化记录专注时长、AI 并肩战绩、饮水、番茄钟、听歌与硬件峰值，
//! 零云端上传，一键生成极简「人生小票」PNG 海报。

use crate::model::config_dir;
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyCapsuleStats {
    pub date: String,
    pub focus_mins: u32,
    pub active_mins: u32,
    pub ai_tasks_done: u32,
    pub ai_terminal_runs: u32,
    pub water_ml: u32,
    pub pomo_sessions: u32,
    pub peak_cpu_temp: Option<f32>,
    pub peak_power_w: Option<f32>,
    pub songs: Vec<(String, u32)>,
    pub classes_count: u32,
    pub ai_tokens_total: u64,
    pub energy_wh: f32,
    pub fish_caught: u32,
    pub pong_best: u32,
}

static CAPSULE_STATE: OnceLock<Mutex<DailyCapsuleStats>> = OnceLock::new();
static CAPSULE_OPEN: AtomicBool = AtomicBool::new(false);
static LAST_EXPORT_MSG: OnceLock<Mutex<Option<(String, bool)>>> = OnceLock::new();

fn today_key() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn capsule_file_path(date: &str) -> PathBuf {
    config_dir().join(format!("time-capsule-{date}.json"))
}

pub fn default_export_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile).join("Downloads").join("AuraIsle时光胶囊");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Downloads").join("AuraIsle时光胶囊");
        }
    }
    config_dir().join("time-capsules")
}

fn load_for_date(date: &str) -> DailyCapsuleStats {
    let p = capsule_file_path(date);
    if let Ok(raw) = std::fs::read(&p) {
        if let Ok(mut st) = serde_json::from_slice::<DailyCapsuleStats>(&raw) {
            if st.date.is_empty() {
                st.date = date.to_owned();
            }
            return st;
        }
    }
    DailyCapsuleStats {
        date: date.to_owned(),
        ..Default::default()
    }
}

fn save_stats(st: &DailyCapsuleStats) {
    if cfg!(test) {
        return;
    }
    let p = capsule_file_path(&st.date);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(st) {
        let _ = crate::model::atomic_write(&p, &bytes);
    }
}

fn with_store<R>(f: impl FnOnce(&mut DailyCapsuleStats) -> R) -> R {
    let mutex = CAPSULE_STATE.get_or_init(|| Mutex::new(load_for_date(&today_key())));
    let mut g = mutex.lock().unwrap_or_else(|e| e.into_inner());
    let today = today_key();
    if g.date != today {
        *g = load_for_date(&today);
    }
    f(&mut g)
}

pub fn record_song(title: &str) {
    let t = title.trim();
    if t.is_empty() {
        return;
    }
    with_store(|st| {
        if let Some((_, cnt)) = st.songs.iter_mut().find(|(name, _)| name == t) {
            *cnt = cnt.saturating_add(1);
        } else if st.songs.len() < 40 {
            st.songs.push((t.to_owned(), 1));
        }
        st.songs.sort_by(|a, b| b.1.cmp(&a.1));
        save_stats(st);
    });
}

pub fn record_hw_peak(cpu_temp: Option<f32>, power_w: Option<f32>) {
    let mut dirty = false;
    with_store(|st| {
        if let Some(t) = cpu_temp.filter(|v| v.is_finite() && *v > 0.0 && *v <= 150.0) {
            if st.peak_cpu_temp.is_none_or(|prev| t > prev) {
                st.peak_cpu_temp = Some(t);
                dirty = true;
            }
        }
        if let Some(w) = power_w.filter(|v| v.is_finite() && *v > 0.0 && *v <= 500.0) {
            if st.peak_power_w.is_none_or(|prev| w > prev) {
                st.peak_power_w = Some(w);
                dirty = true;
            }
        }
        if dirty {
            save_stats(st);
        }
    });
}

pub fn sync_daily_totals(
    focus_mins: u32,
    ai_tasks_done: u32,
    ai_terminal_runs: u32,
    water_ml: u32,
    pomo_sessions: u32,
    classes_count: u32,
) {
    with_store(|st| {
        let mut changed = false;
        if focus_mins > st.focus_mins {
            st.focus_mins = focus_mins;
            changed = true;
        }
        if focus_mins > st.active_mins {
            st.active_mins = focus_mins;
            changed = true;
        }
        if ai_tasks_done > st.ai_tasks_done {
            st.ai_tasks_done = ai_tasks_done;
            changed = true;
        }
        if ai_terminal_runs > st.ai_terminal_runs {
            st.ai_terminal_runs = ai_terminal_runs;
            changed = true;
        }
        if water_ml != st.water_ml {
            st.water_ml = water_ml;
            changed = true;
        }
        if pomo_sessions > st.pomo_sessions {
            st.pomo_sessions = pomo_sessions;
            changed = true;
        }
        if classes_count != st.classes_count {
            st.classes_count = classes_count;
            changed = true;
        }
        if changed {
            save_stats(st);
        }
    });
}

/// Time Capsule 2.0 扩展指标同步（AI Token、累计耗电 Wh、专注钓鱼数、弹球最高分）。
pub fn sync_digest_extras(ai_tokens_total: u64, energy_wh_delta: f32, fish_caught: u32, pong_best: u32) {
    with_store(|st| {
        let mut changed = false;
        if ai_tokens_total > st.ai_tokens_total {
            st.ai_tokens_total = ai_tokens_total;
            changed = true;
        }
        if energy_wh_delta.is_finite() && energy_wh_delta > 0.0 {
            st.energy_wh = (st.energy_wh + energy_wh_delta).min(99999.0);
            changed = true;
        }
        if fish_caught > st.fish_caught {
            st.fish_caught = fish_caught;
            changed = true;
        }
        if pong_best > st.pong_best {
            st.pong_best = pong_best;
            changed = true;
        }
        if changed {
            save_stats(st);
        }
    });
}

pub fn snapshot_today() -> DailyCapsuleStats {
    with_store(|st| st.clone())
}

pub fn load_snapshot_for_date(date: &str) -> DailyCapsuleStats {
    if date == today_key() {
        snapshot_today()
    } else {
        load_for_date(date)
    }
}

/// 列出本地存在的所有时光胶囊日期（确保含今日，按日期降序排列）。
pub fn list_available_dates() -> Vec<String> {
    let today = today_key();
    let mut dates = Vec::new();
    if let Ok(rd) = std::fs::read_dir(config_dir()) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(d) = name
                .strip_prefix("time-capsule-")
                .and_then(|s| s.strip_suffix(".json"))
            {
                if d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-' {
                    dates.push(d.to_owned());
                }
            }
        }
    }
    if !dates.contains(&today) {
        dates.push(today);
    }
    dates.sort();
    dates.dedup();
    dates.reverse();
    dates
}

/// 计算近 7 天累计统计 `(总专注分钟, 总 AI 完工单, 日均饮水 ml)`。
pub fn weekly_summary_from_snapshots(snaps: &[DailyCapsuleStats]) -> (u32, u32, u32) {
    let take = snaps.len().min(7);
    if take == 0 {
        return (0, 0, 0);
    }
    let slice = &snaps[..take];
    let focus: u32 = slice.iter().map(|s| s.focus_mins).sum();
    let ai: u32 = slice.iter().map(|s| s.ai_tasks_done).sum();
    let water_sum: u32 = slice.iter().map(|s| s.water_ml).sum();
    (focus, ai, water_sum / take as u32)
}

pub fn weekly_summary(dates: &[String]) -> (u32, u32, u32) {
    let snaps: Vec<DailyCapsuleStats> = dates.iter().take(7).map(|d| load_snapshot_for_date(d)).collect();
    weekly_summary_from_snapshots(&snaps)
}

pub fn should_fire_evening_reminder(
    hour: u8,
    target_hour: u8,
    date_str: &str,
    last_reminded: &str,
) -> bool {
    hour >= target_hour && !date_str.is_empty() && date_str != last_reminded
}

pub fn open_capsule_window() {
    CAPSULE_OPEN.store(true, Ordering::Release);
}

pub fn close_capsule_window() {
    CAPSULE_OPEN.store(false, Ordering::Release);
}

pub fn is_open() -> bool {
    CAPSULE_OPEN.load(Ordering::Acquire)
}

fn fill_rect(img: &mut image::RgbaImage, x0: u32, y0: u32, w: u32, h: u32, col: [u8; 4]) {
    let iw = img.width();
    let ih = img.height();
    for y in y0..y0.saturating_add(h).min(ih) {
        for x in x0..x0.saturating_add(w).min(iw) {
            img.put_pixel(x, y, image::Rgba(col));
        }
    }
}

/// 生成极简「人生小票 / 日终胶片」PNG 海报（纯本地离屏绘制，零云端上传）。
pub fn export_capsule_png(stats: &DailyCapsuleStats, dest_path: &Path) -> Result<PathBuf, String> {
    const W: u32 = 720;
    const H: u32 = 1040;
    let mut img = image::RgbaImage::new(W, H);

    // 柔和午夜蓝渐变底色
    for y in 0..H {
        let t = y as f32 / H as f32;
        let r = (16.0 + t * 14.0) as u8;
        let g = (20.0 + t * 16.0) as u8;
        let b = (30.0 + t * 22.0) as u8;
        for x in 0..W {
            img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }

    // 胶片齿孔装饰（左右两列）
    for i in 0..18u32 {
        let hy = 30 + i * 56;
        fill_rect(&mut img, 20, hy, 18, 28, [255, 255, 255, 26]);
        fill_rect(&mut img, W - 38, hy, 18, 28, [255, 255, 255, 26]);
    }

    // 中心小票卡片
    fill_rect(&mut img, 64, 52, W - 128, H - 104, [246, 245, 240, 255]);
    // 顶部品牌彩条
    fill_rect(&mut img, 64, 52, W - 128, 12, [56, 152, 236, 255]);
    // 虚线分隔
    for (idx, _) in (0..26).enumerate() {
        let dx = 98 + (idx as u32) * 20;
        fill_rect(&mut img, dx, 188, 10, 2, [190, 194, 202, 255]);
        fill_rect(&mut img, dx, 760, 10, 2, [190, 194, 202, 255]);
    }

    // 6 个核心指标条形可视化
    let bars: [(&str, f32, [u8; 4]); 6] = [
        ("FOCUS", (stats.focus_mins as f32 / 240.0).clamp(0.06, 1.0), [56, 152, 236, 255]),
        ("AI", (stats.ai_tasks_done as f32 / 20.0).clamp(0.06, 1.0), [154, 114, 240, 255]),
        ("WATER", (stats.water_ml as f32 / 2000.0).clamp(0.06, 1.0), [45, 182, 128, 255]),
        ("POMO", (stats.pomo_sessions as f32 / 8.0).clamp(0.06, 1.0), [236, 98, 124, 255]),
        (
            "TEMP",
            (stats.peak_cpu_temp.unwrap_or(45.0) / 100.0).clamp(0.08, 1.0),
            [235, 162, 52, 255],
        ),
        (
            "POWER",
            (stats.peak_power_w.unwrap_or(18.0) / 100.0).clamp(0.08, 1.0),
            [42, 178, 206, 255],
        ),
    ];
    for (i, (_, ratio, col)) in bars.iter().enumerate() {
        let by = 246 + i as u32 * 78;
        fill_rect(&mut img, 108, by + 26, 504, 16, [224, 226, 232, 255]);
        let fw = (504.0 * ratio).round() as u32;
        fill_rect(&mut img, 108, by + 26, fw.max(10), 16, *col);
    }

    // 使用内置字体绘制文字（若启用 ab_glyph）
    #[cfg(feature = "sdk-js")]
    {
        use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
        let font_bytes = include_bytes!("../assets/fonts/Allura-Regular.ttf");
        if let Ok(font) = FontRef::try_from_slice(font_bytes) {
            let draw_text = |canvas: &mut image::RgbaImage, text: &str, x: f32, y: f32, px: f32, rgb: [u8; 3]| {
                let sf = font.as_scaled(PxScale::from(px));
                let mut cx = x;
                let mut prev = None;
                for ch in text.chars() {
                    let gid = sf.glyph_id(ch);
                    if let Some(p) = prev {
                        cx += sf.kern(p, gid);
                    }
                    let g = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(cx, y));
                    if let Some(og) = font.outline_glyph(g) {
                        let b = og.px_bounds();
                        og.draw(|rx, ry, cov| {
                            let px_x = (b.min.x as i32 + rx as i32).max(0) as u32;
                            let px_y = (b.min.y as i32 + ry as i32).max(0) as u32;
                            if px_x < W && px_y < H {
                                let dst = canvas.get_pixel(px_x, px_y).0;
                                let a = cov.clamp(0.0, 1.0);
                                let out_r = (dst[0] as f32 * (1.0 - a) + rgb[0] as f32 * a) as u8;
                                let out_g = (dst[1] as f32 * (1.0 - a) + rgb[1] as f32 * a) as u8;
                                let out_b = (dst[2] as f32 * (1.0 - a) + rgb[2] as f32 * a) as u8;
                                canvas.put_pixel(px_x, px_y, image::Rgba([out_r, out_g, out_b, 255]));
                            }
                        });
                    }
                    cx += sf.h_advance(gid);
                    prev = Some(gid);
                }
            };
            draw_text(&mut img, "AuraIsle Capsule", 112.0, 132.0, 62.0, [24, 30, 42]);
            draw_text(&mut img, &stats.date, 472.0, 158.0, 34.0, [88, 96, 112]);
            draw_text(&mut img, "Daily Receipt", 112.0, 818.0, 42.0, [48, 56, 72]);
            let extra = format!(
                "{:.1}Wh  |  {} Fish  |  Pong {}",
                stats.energy_wh, stats.fish_caught, stats.pong_best
            );
            draw_text(&mut img, &extra, 340.0, 818.0, 26.0, [96, 106, 122]);
        }
    }

    // 底部条形码装饰
    for i in 0..56u32 {
        let bx = 112 + i * 9;
        let bw = if (i * 7 + stats.focus_mins) % 3 == 0 { 4 } else { 2 };
        fill_rect(&mut img, bx, 856, bw, 68, [28, 34, 46, 255]);
    }

    if let Some(parent) = dest_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    img.save(dest_path)
        .map_err(|e| format!("保存时光胶囊海报失败：{e}"))?;
    Ok(dest_path.to_path_buf())
}

pub fn draw_capsule_window(ctx: &egui::Context, dark: bool) {
    if !is_open() {
        return;
    }
    let id = egui::ViewportId::from_hash_of("auraisle_time_capsule_poster");
    let builder = egui::ViewportBuilder::default()
        .with_title("灵屿时光胶囊 · 日终胶片")
        .with_inner_size([464.0, 566.0])
        .with_min_inner_size([410.0, 510.0])
        .with_resizable(true)
        .with_always_on_top();
    let dates = list_available_dates();
    let sel_id = egui::Id::new("auraisle_capsule_date_idx");
    let mut date_idx = ctx.data(|d| d.get_temp::<usize>(sel_id).unwrap_or(0)).min(dates.len().saturating_sub(1));
    let active_date = dates[date_idx].clone();
    let stats = load_snapshot_for_date(&active_date);
    let (wk_focus, wk_ai, wk_water) = weekly_summary(&dates);
    let bg = if dark { Color32::from_rgb(16, 19, 26) } else { Color32::from_rgb(243, 245, 249) };
    let card_bg = if dark { Color32::from_rgb(24, 28, 38) } else { Color32::from_rgb(255, 255, 255) };
    let card_bd = if dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(16) };
    let tile_bg = if dark { Color32::from_rgb(31, 36, 48) } else { Color32::from_rgb(246, 248, 252) };
    let tile_bd = if dark { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(18) };
    let strip_bg = if dark { Color32::from_white_alpha(8) } else { Color32::from_black_alpha(6) };
    let ink = if dark { Color32::from_rgb(240, 243, 249) } else { Color32::from_rgb(22, 28, 40) };
    let muted = if dark { Color32::from_rgb(154, 163, 178) } else { Color32::from_rgb(98, 108, 124) };
    let acc = crate::auralsle_ai_status::plugins::active_accent_color();

    ctx.show_viewport_immediate(id, builder, |vctx, _| {
        if vctx.input(|i| i.viewport().close_requested()) {
            close_capsule_window();
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg).inner_margin(Margin::same(14)))
            .show(vctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, card_bd))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    // 顶部品牌色条
                                    let (bar_r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 3.0), egui::Sense::hover());
                                    ui.painter().rect_filled(
                                        bar_r,
                                        1.5,
                                        Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 205),
                                    );
                                    ui.add_space(12.0);

                                    // 标题行 + 一体化分段日期切换器
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(crate::locale::tx("灵屿时光胶囊")).size(19.5).strong().color(ink));
                                            ui.add_space(2.0);
                                            ui.label(RichText::new(crate::locale::tx("今日桌面人生小票 · 全程仅存本机")).size(11.2).color(muted));
                                        });
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            egui::Frame::NONE
                                                .fill(tile_bg)
                                                .stroke(Stroke::new(0.8_f32, tile_bd))
                                                .corner_radius(CornerRadius::same(12))
                                                .inner_margin(Margin::symmetric(4, 3))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 2.0;
                                                        let can_prev = date_idx + 1 < dates.len();
                                                        let can_next = date_idx > 0;
                                                        let prev_btn = egui::Button::new(RichText::new("‹").size(14.0).color(if can_prev { ink } else { muted }))
                                                            .fill(Color32::TRANSPARENT)
                                                            .frame(false)
                                                            .min_size(egui::vec2(22.0, 22.0));
                                                        if ui.add_enabled(can_prev, prev_btn).clicked() {
                                                            date_idx = (date_idx + 1).min(dates.len().saturating_sub(1));
                                                            ctx.data_mut(|d| d.insert_temp(sel_id, date_idx));
                                                        }
                                                        egui::Frame::NONE
                                                            .fill(Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 34 } else { 22 }))
                                                            .corner_radius(CornerRadius::same(8))
                                                            .inner_margin(Margin::symmetric(6, 3))
                                                            .show(ui, |ui| {
                                                                ui.label(RichText::new(&stats.date).size(11.8).strong().color(acc));
                                                            });
                                                        let next_btn = egui::Button::new(RichText::new("›").size(14.0).color(if can_next { ink } else { muted }))
                                                            .fill(Color32::TRANSPARENT)
                                                            .frame(false)
                                                            .min_size(egui::vec2(22.0, 22.0));
                                                        if ui.add_enabled(can_next, next_btn).clicked() {
                                                            date_idx = date_idx.saturating_sub(1);
                                                            ctx.data_mut(|d| d.insert_temp(sel_id, date_idx));
                                                        }
                                                    });
                                                });
                                        });
                                    });
                                    ui.add_space(14.0);

                                    // 2 × 4 垂直指标磁贴网格（显式 ui.vertical 避免继承 horizontal 布局）
                                    let tiles: [(&str, String, &str, f32, Color32); 8] = [
                                        ("专注与编码时长", stats.focus_mins.to_string(), "分钟", (stats.focus_mins as f32 / 240.0).clamp(0.04, 1.0), Color32::from_rgb(56, 189, 248)),
                                        ("AI 并肩完工任务", stats.ai_tasks_done.to_string(), "单", (stats.ai_tasks_done as f32 / 20.0).clamp(0.04, 1.0), Color32::from_rgb(167, 139, 250)),
                                        ("AI 终端指令执行", stats.ai_terminal_runs.to_string(), "次", (stats.ai_terminal_runs as f32 / 40.0).clamp(0.04, 1.0), Color32::from_rgb(129, 140, 248)),
                                        ("今日饮水打卡", stats.water_ml.to_string(), "ml", (stats.water_ml as f32 / 2000.0).clamp(0.04, 1.0), Color32::from_rgb(52, 211, 153)),
                                        ("完成番茄钟", stats.pomo_sessions.to_string(), "轮", (stats.pomo_sessions as f32 / 8.0).clamp(0.04, 1.0), Color32::from_rgb(244, 114, 182)),
                                        ("今日课程数", stats.classes_count.to_string(), "节", (stats.classes_count as f32 / 8.0).clamp(0.04, 1.0), Color32::from_rgb(251, 191, 36)),
                                        (
                                            "CPU 最高温度",
                                            stats.peak_cpu_temp.map_or_else(|| "—".to_owned(), |v| format!("{v:.0}")),
                                            if stats.peak_cpu_temp.is_some() { "°C" } else { "" },
                                            stats.peak_cpu_temp.map_or(0.04, |v| (v / 100.0).clamp(0.06, 1.0)),
                                            Color32::from_rgb(251, 146, 60),
                                        ),
                                        (
                                            "整机峰值功耗",
                                            stats.peak_power_w.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}")),
                                            if stats.peak_power_w.is_some() { "W" } else { "" },
                                            stats.peak_power_w.map_or(0.04, |v| (v / 100.0).clamp(0.06, 1.0)),
                                            Color32::from_rgb(45, 212, 191),
                                        ),
                                    ];
                                    let gap = 10.0_f32;
                                    let col_w = ((ui.available_width() - gap) * 0.5).max(150.0);
                                    let tile_inner_w = (col_w - 24.0).max(120.0);
                                    let track_col = if dark { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(14) };
                                    for row in tiles.chunks(2) {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 0.0;
                                            for (idx, (label, num_str, unit_str, ratio, dot_col)) in row.iter().enumerate() {
                                                if idx > 0 {
                                                    ui.add_space(gap);
                                                }
                                                egui::Frame::NONE
                                                    .fill(tile_bg)
                                                    .stroke(Stroke::new(0.8_f32, tile_bd))
                                                    .corner_radius(CornerRadius::same(12))
                                                    .inner_margin(Margin::symmetric(12, 10))
                                                    .show(ui, |ui| {
                                                        ui.vertical(|ui| {
                                                            ui.set_width(tile_inner_w);
                                                            ui.horizontal(|ui| {
                                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                                let (dr, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                                                                ui.painter().circle_filled(dr.center(), 3.0, *dot_col);
                                                                ui.label(RichText::new(crate::locale::tx(label)).size(11.0).color(muted));
                                                            });
                                                            ui.add_space(4.0);
                                                            ui.with_layout(egui::Layout::left_to_right(egui::Align::BOTTOM), |ui| {
                                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                                ui.label(RichText::new(num_str.as_str()).size(19.0).strong().color(ink));
                                                                if !unit_str.is_empty() {
                                                                    ui.label(RichText::new(*unit_str).size(11.5).color(muted));
                                                                }
                                                            });
                                                            ui.add_space(7.0);
                                                            let (pr, _) = ui.allocate_exact_size(egui::vec2(tile_inner_w, 4.0), egui::Sense::hover());
                                                            ui.painter().rect_filled(pr, 2.0, track_col);
                                                            let fw = (pr.width() * (*ratio)).max(4.0);
                                                            ui.painter().rect_filled(egui::Rect::from_min_size(pr.min, egui::vec2(fw, 4.0)), 2.0, *dot_col);
                                                        });
                                                    });
                                            }
                                        });
                                        ui.add_space(gap);
                                    }

                                    // 今日循环最多卡片
                                    egui::Frame::NONE
                                        .fill(tile_bg)
                                        .stroke(Stroke::new(0.8_f32, tile_bd))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(12, 10))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 5.0;
                                                    ui.label(RichText::new("♪").size(12.0).strong().color(acc));
                                                    ui.label(RichText::new(crate::locale::tx("今日循环最多")).size(11.5).strong().color(ink));
                                                });
                                                ui.add_space(4.0);
                                                if stats.songs.is_empty() {
                                                    ui.label(RichText::new(crate::locale::tx("今日暂无听歌记录")).size(11.2).color(muted));
                                                } else {
                                                    ui.horizontal_wrapped(|ui| {
                                                        for (title, cnt) in stats.songs.iter().take(4) {
                                                            egui::Frame::NONE
                                                                .fill(Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 30 } else { 20 }))
                                                                .corner_radius(CornerRadius::same(8))
                                                                .inner_margin(Margin::symmetric(8, 3))
                                                                .show(ui, |ui| {
                                                                    ui.label(RichText::new(format!("♪ {title} ×{cnt}")).size(11.0).color(ink));
                                                                });
                                                        }
                                                    });
                                                }
                                            });
                                        });

                                    ui.add_space(10.0);
                                    // 每日精粹（Time Capsule 2.0 扩展指标：零白边主题条）
                                    egui::Frame::NONE
                                        .fill(strip_bg)
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(crate::locale::tx("每日精粹")).size(11.0).strong().color(muted));
                                                let tok_txt = if stats.ai_tokens_total >= 1000 {
                                                    format!("{:.1}k", stats.ai_tokens_total as f64 / 1000.0)
                                                } else {
                                                    stats.ai_tokens_total.to_string()
                                                };
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Tokens {tok_txt} · 耗电 {:.1} Wh · 钓鱼 {} 条 · 弹球最高 {} 分",
                                                        stats.energy_wh, stats.fish_caught, stats.pong_best
                                                    ))
                                                    .size(11.0)
                                                    .color(ink),
                                                );
                                            });
                                        });

                                    ui.add_space(8.0);
                                    // 近 7 日累计摘要条
                                    egui::Frame::NONE
                                        .fill(strip_bg)
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(crate::locale::tx("近 7 日累计")).size(11.0).strong().color(muted));
                                                ui.label(
                                                    RichText::new(format!(
                                                        "专注 {wk_focus} 分钟 · AI 完工 {wk_ai} 单 · 日均饮水 {wk_water} ml"
                                                    ))
                                                    .size(11.0)
                                                    .color(ink),
                                                );
                                            });
                                        });

                                    ui.add_space(10.0);
                                    if let Some((msg, ok)) = LAST_EXPORT_MSG
                                        .get_or_init(|| Mutex::new(None))
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .clone()
                                    {
                                        ui.label(
                                            RichText::new(msg)
                                                .size(10.8)
                                                .color(if ok { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(248, 113, 113) }),
                                        );
                                        ui.add_space(6.0);
                                    }
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().button_padding = egui::vec2(14.0, 7.0);
                                        let exp_btn = egui::Button::new(
                                            RichText::new(crate::locale::tx("导出高清 PNG 小票"))
                                                .size(12.0)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(acc)
                                        .corner_radius(CornerRadius::same(10))
                                        .min_size(egui::vec2(0.0, 32.0));
                                        if ui.add(exp_btn).clicked() {
                                            let dest = default_export_dir().join(format!("AuraIsle-Capsule-{}.png", stats.date));
                                            let res = export_capsule_png(&stats, &dest);
                                            let mut slot = LAST_EXPORT_MSG
                                                .get_or_init(|| Mutex::new(None))
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            *slot = Some(match res {
                                                Ok(p) => (format!("已导出：{}", p.display()), true),
                                                Err(e) => (e, false),
                                            });
                                        }
                                        ui.add_space(8.0);
                                        let dir_btn = egui::Button::new(
                                            RichText::new(crate::locale::tx("打开导出目录")).size(11.8).color(ink),
                                        )
                                        .fill(tile_bg)
                                        .stroke(Stroke::new(0.8_f32, tile_bd))
                                        .corner_radius(CornerRadius::same(10))
                                        .min_size(egui::vec2(0.0, 32.0));
                                        if ui.add(dir_btn).clicked() {
                                            let dir = default_export_dir();
                                            let _ = std::fs::create_dir_all(&dir);
                                            crate::lan_share::open_folder_or_file(&dir);
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let close_btn = egui::Button::new(
                                                RichText::new(crate::locale::tx("关闭")).size(11.8).color(muted),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .min_size(egui::vec2(52.0, 32.0));
                                            if ui.add(close_btn).clicked() {
                                                close_capsule_window();
                                            }
                                        });
                                    });
                                });
                            });
                    });
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_stats_roundtrip_and_png_export_produces_valid_png() {
        let stats = DailyCapsuleStats {
            date: "2026-12-25".to_owned(),
            focus_mins: 135,
            active_mins: 150,
            ai_tasks_done: 7,
            ai_terminal_runs: 23,
            water_ml: 1450,
            pomo_sessions: 4,
            peak_cpu_temp: Some(74.5),
            peak_power_w: Some(46.2),
            songs: vec![("晴天".to_owned(), 3)],
            classes_count: 4,
            ai_tokens_total: 12500,
            energy_wh: 42.5,
            fish_caught: 6,
            pong_best: 19,
        };
        let json = serde_json::to_string(&stats).unwrap();
        let parsed: DailyCapsuleStats = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, stats);

        let dest = std::env::temp_dir().join(format!("auraisle-capsule-test-{}.png", std::process::id()));
        let _ = std::fs::remove_file(&dest);
        export_capsule_png(&stats, &dest).unwrap();
        let raw = std::fs::read(&dest).unwrap();
        assert!(raw.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn evening_reminder_fires_once_per_day() {
        assert!(!should_fire_evening_reminder(22, 23, "2026-12-25", ""));
        assert!(should_fire_evening_reminder(23, 23, "2026-12-25", ""));
        assert!(!should_fire_evening_reminder(23, 23, "2026-12-25", "2026-12-25"));
        assert!(should_fire_evening_reminder(0, 0, "2026-12-26", "2026-12-25"));
    }

    #[test]
    fn weekly_summary_aggregates_up_to_seven_days() {
        let mk = |f: u32, ai: u32, w: u32| DailyCapsuleStats {
            focus_mins: f,
            ai_tasks_done: ai,
            water_ml: w,
            ..Default::default()
        };
        let (f, a, w) = weekly_summary_from_snapshots(&[mk(60, 2, 1200), mk(90, 4, 1800)]);
        assert_eq!((f, a, w), (150, 6, 1500));
    }

    #[test]
    fn digest_extras_update_and_accumulate() {
        with_store(|st| {
            st.ai_tokens_total = 0;
            st.energy_wh = 0.0;
            st.fish_caught = 0;
            st.pong_best = 0;
        });
        sync_digest_extras(1200, 0.5, 3, 12);
        sync_digest_extras(800, 0.25, 2, 18);
        let sn = snapshot_today();
        assert_eq!(sn.ai_tokens_total, 1200);
        assert!((sn.energy_wh - 0.75).abs() < 1e-4);
        assert_eq!(sn.fish_caught, 3);
        assert_eq!(sn.pong_best, 18);
    }
}
