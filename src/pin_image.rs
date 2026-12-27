//! #7 截图悬浮钉图 + 纯 Rust 解二维码 + OCR 表格转 CSV + 丢给 AI
//! 支持最多 4 张无边框置顶悬浮钉图（滚轮调透明度 / Ctrl+滚轮缩放 / 拖拽移动 / 鼠标穿透），
//! 并内置一键 OCR 文字提取、表格转 CSV（UTF-8 BOM 兼容 Excel）、纯 Rust QR 扫码解码与「丢给 AI」。

use eframe::egui::{self, Color32, ColorImage, Margin, RichText, TextureHandle, TextureOptions, Vec2};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_PINS: usize = 4;

#[derive(Clone, Debug)]
pub enum PinAction {
    SendToAi { path: PathBuf, ocr_text: Option<String> },
    Toast(String),
}

struct PinnedItem {
    id: u64,
    path: PathBuf,
    opacity: f32,
    scale: f32,
    click_through: bool,
    ocr_busy: bool,
    status_note: Option<String>,
    last_ocr: Option<String>,
    img_w: u32,
    img_h: u32,
    rgba: Vec<u8>,
    tex: Option<TextureHandle>,
}

static PINS: OnceLock<Mutex<Vec<PinnedItem>>> = OnceLock::new();
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static PENDING_ACTIONS: OnceLock<Mutex<Vec<PinAction>>> = OnceLock::new();
// `(pin_id, kind: 0=OCR, 1=CSV, result)`
static OCR_RESULTS: OnceLock<Mutex<Vec<(u64, u8, Result<String, String>)>>> = OnceLock::new();

fn ocr_results() -> &'static Mutex<Vec<(u64, u8, Result<String, String>)>> {
    OCR_RESULTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn pins() -> &'static Mutex<Vec<PinnedItem>> {
    PINS.get_or_init(|| Mutex::new(Vec::new()))
}

fn push_action(act: PinAction) {
    if let Ok(mut g) = PENDING_ACTIONS.get_or_init(|| Mutex::new(Vec::new())).lock() {
        g.push(act);
    }
}

pub fn drain_actions() -> Vec<PinAction> {
    if let Ok(mut g) = PENDING_ACTIONS.get_or_init(|| Mutex::new(Vec::new())).lock() {
        std::mem::take(&mut *g)
    } else {
        Vec::new()
    }
}

pub fn pin_file(path: PathBuf) -> Result<(), String> {
    let img = image::open(&path).map_err(|e| format!("读取钉图失败：{e}"))?;
    let rgba_img = img.to_rgba8();
    let (w, h) = (rgba_img.width(), rgba_img.height());
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut g = pins().lock().unwrap_or_else(|e| e.into_inner());
    if g.len() >= MAX_PINS {
        g.remove(0);
    }
    g.push(PinnedItem {
        id,
        path,
        opacity: 0.96,
        scale: (420.0 / w.max(1) as f32).clamp(0.35, 1.0),
        click_through: false,
        ocr_busy: false,
        status_note: None,
        last_ocr: None,
        img_w: w,
        img_h: h,
        rgba: rgba_img.into_raw(),
        tex: None,
    });
    Ok(())
}

pub fn active_count() -> usize {
    pins().lock().map(|g| g.len()).unwrap_or(0)
}

pub fn has_click_through_pins() -> bool {
    pins().lock().map(|g| g.iter().any(|p| p.click_through)).unwrap_or(false)
}

pub fn unlock_all_click_through() {
    if let Ok(mut g) = pins().lock() {
        for p in g.iter_mut() {
            p.click_through = false;
        }
    }
}

fn global_alt_held(ctx: &egui::Context) -> bool {
    #[cfg(windows)]
    {
        let _ = ctx;
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        unsafe { (GetAsyncKeyState(0x12) as u16 & 0x8000) != 0 }
    }
    #[cfg(not(windows))]
    {
        ctx.input(|i| i.modifiers.alt)
    }
}

/// 将 OCR 识别的对齐文本转为带 UTF-8 BOM 的 RFC-4180 CSV（Excel 打开中文不乱码）。
pub fn ocr_text_to_csv(text: &str) -> String {
    let mut out = String::from("\u{FEFF}");
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = if trimmed.contains('\t') {
            trimmed.split('\t').map(str::trim).collect()
        } else {
            // 连续 2 个以上空格或单个空格分列
            let mut parts: Vec<&str> = Vec::new();
            let mut split_multi = false;
            for seg in trimmed.split("  ").map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(seg);
            }
            if parts.len() >= 2 {
                split_multi = true;
            }
            if split_multi {
                parts
            } else {
                trimmed.split_whitespace().collect()
            }
        };
        let escaped: Vec<String> = cols
            .into_iter()
            .map(|c| {
                if c.contains([',', '"', '\n', '\r']) {
                    format!("\"{}\"", c.replace('"', "\"\""))
                } else {
                    c.to_owned()
                }
            })
            .collect();
        out.push_str(&escaped.join(","));
        out.push('\n');
    }
    out
}

/// 纯 Rust 简易 QR 解码器（支持清晰截图生成的 Byte 模式 Version 1..=8 二维码）。
pub fn decode_qr_from_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<String> {
    if w < 21 || h < 21 || rgba.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    // 1. 灰度化 + Otsu 全局二值化（黑色模块为 true）
    let total = (w as usize) * (h as usize);
    let mut lum = vec![0u8; total];
    let mut hist = [0u64; 256];
    for i in 0..total {
        let r = rgba[i * 4] as u32;
        let g = rgba[i * 4 + 1] as u32;
        let b = rgba[i * 4 + 2] as u32;
        let a = rgba[i * 4 + 3] as u32;
        let y = if a < 128 {
            255u8
        } else {
            ((r * 299 + g * 587 + b * 114) / 1000) as u8
        };
        lum[i] = y;
        hist[y as usize] += 1;
    }
    let sum_all: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64).sum();
    let mut sum_b = 0.0;
    let mut w_b = 0u64;
    let mut max_var = 0.0;
    let mut thresh = 128u8;
    for t in 0..256 {
        w_b += hist[t];
        if w_b == 0 {
            continue;
        }
        let w_f = total as u64 - w_b;
        if w_f == 0 {
            break;
        }
        sum_b += t as f64 * hist[t] as f64;
        let m_b = sum_b / w_b as f64;
        let m_f = (sum_all - sum_b) / w_f as f64;
        let var = w_b as f64 * w_f as f64 * (m_b - m_f) * (m_b - m_f);
        if var > max_var {
            max_var = var;
            thresh = t as u8;
        }
    }
    let dark = |x: u32, y: u32| -> bool {
        if x >= w || y >= h {
            return false;
        }
        lum[(y * w + x) as usize] <= thresh
    };

    // 2. 紧贴黑模块包围盒估算二维码主体区域（兼容截图静默白边）
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            if dark(x, y) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x <= min_x + 18 || max_y <= min_y + 18 {
        return None;
    }
    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    if (bw / bh - 1.0).abs() > 0.2 {
        return None;
    }

    // 3. 沿左上角定位符外框（7 个暗模块宽）测量单模块像素尺寸
    let mut run_top = 0u32;
    for x in min_x..=max_x {
        if dark(x, min_y) {
            run_top += 1;
        } else if run_top > 0 {
            break;
        }
    }
    let est_mod = (run_top as f32 / 7.0).max(1.0);
    let raw_size = (bw / est_mod).round() as isize;
    // 尝试匹配合法 ISO 尺寸 (21, 25, ..., 49)
    let mut best_ver = None;
    for v in 1..=8usize {
        let s = (17 + 4 * v) as isize;
        if (s - raw_size).abs() <= 2 {
            best_ver = Some((v, s as usize));
            break;
        }
    }
    let (ver, size) = best_ver?;
    let step_x = bw / size as f32;
    let step_y = bh / size as f32;

    let mut grid = vec![false; size * size];
    for my in 0..size {
        for mx in 0..size {
            let sx = (min_x as f32 + (mx as f32 + 0.5) * step_x).floor() as u32;
            let sy = (min_y as f32 + (my as f32 + 0.5) * step_y).floor() as u32;
            grid[my * size + mx] = dark(sx, sy);
        }
    }

    // 4. 读取左上格式信息（15 bit，与 0x5412 异或，取前 2 位 EC 与后 3 位 Mask）
    let mut fmt_bits: u16 = 0;
    const FMT_COORDS: [(usize, usize); 15] = [
        (0, 8), (1, 8), (2, 8), (3, 8), (4, 8), (5, 8), (7, 8), (8, 8),
        (8, 7), (8, 5), (8, 4), (8, 3), (8, 2), (8, 1), (8, 0),
    ];
    for &(fx, fy) in &FMT_COORDS {
        fmt_bits = (fmt_bits << 1) | u16::from(grid[fy * size + fx]);
    }
    let unmasked = fmt_bits ^ 0x5412;
    let mask = ((unmasked >> 10) & 0x7) as u8;

    // 5. 构建功能区掩码，按之字形解掩模提取 Byte 模式数据流
    let is_func = build_func_mask(ver, size);
    let mut bits = Vec::with_capacity(size * size);
    let mut right = size as isize - 1;
    let mut upward = true;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for j in 0..2 {
                let x = (right - j) as usize;
                if !is_func[y * size + x] {
                    let flip = match mask {
                        0 => (y + x) % 2 == 0,
                        1 => y % 2 == 0,
                        2 => x % 3 == 0,
                        3 => (y + x) % 3 == 0,
                        4 => (y / 2 + x / 3) % 2 == 0,
                        5 => ((y * x) % 2 + (y * x) % 3) == 0,
                        6 => ((y * x) % 2 + (y * x) % 3) % 2 == 0,
                        _ => ((y + x) % 2 + (y * x) % 3) % 2 == 0,
                    };
                    bits.push(grid[y * size + x] ^ flip);
                }
            }
        }
        upward = !upward;
        right -= 2;
    }

    let read_bits = |offset: &mut usize, n: usize| -> Option<u32> {
        if *offset + n > bits.len() {
            return None;
        }
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | u32::from(bits[*offset]);
            *offset += 1;
        }
        Some(val)
    };
    let mut off = 0usize;
    let mode = read_bits(&mut off, 4)?;
    if mode != 0b0100 {
        return None;
    }
    let len = read_bits(&mut off, 8)? as usize;
    if len == 0 || len > 180 {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    for _ in 0..len {
        bytes.push(read_bits(&mut off, 8)? as u8);
    }
    String::from_utf8(bytes).ok()
}

fn build_func_mask(ver: usize, size: usize) -> Vec<bool> {
    let mut m = vec![false; size * size];
    let mut set = |x: usize, y: usize| {
        if x < size && y < size {
            m[y * size + x] = true;
        }
    };
    for &(ox, oy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
        for dy in -1isize..=7 {
            for dx in -1isize..=7 {
                let px = ox as isize + dx;
                let py = oy as isize + dy;
                if px >= 0 && py >= 0 && px < size as isize && py < size as isize {
                    set(px as usize, py as usize);
                }
            }
        }
    }
    for i in 8..size - 8 {
        set(i, 6);
        set(6, i);
    }
    let align: &[usize] = match ver {
        2 => &[6, 18],
        3 => &[6, 22],
        4 => &[6, 26],
        5 => &[6, 30],
        6 => &[6, 34],
        7 => &[6, 22, 38],
        8 => &[6, 24, 42],
        _ => &[],
    };
    for &ay in align {
        for &ax in align {
            if (ax <= 8 && ay <= 8) || (ax <= 8 && ay >= size - 8) || (ax >= size - 8 && ay <= 8) {
                continue;
            }
            for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    set((ax as isize + dx) as usize, (ay as isize + dy) as usize);
                }
            }
        }
    }
    set(8, 4 * ver + 9);
    for i in 0..=8 {
        set(i, 8);
        set(8, i);
    }
    for i in 0..8 {
        set(size - 1 - i, 8);
    }
    for i in 0..7 {
        set(8, size - 1 - i);
    }
    if ver >= 7 {
        for i in 0..18 {
            set(i / 3, size - 11 + (i % 3));
            set(size - 11 + (i % 3), i / 3);
        }
    }
    m
}

pub fn draw_pinned_windows(ctx: &egui::Context, dark: bool) {
    let finished: Vec<(u64, u8, Result<String, String>)> = ocr_results()
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default();
    let mut g = pins().lock().unwrap_or_else(|e| e.into_inner());
    for (pid, kind, res) in finished {
        if let Some(item) = g.iter_mut().find(|p| p.id == pid) {
            item.ocr_busy = false;
            match res {
                Ok(txt) => {
                    if kind == 1 {
                        let csv = ocr_text_to_csv(&txt);
                        let csv_path = item.path.with_extension("csv");
                        if std::fs::write(&csv_path, csv.as_bytes()).is_ok() {
                            item.last_ocr = Some(txt);
                            item.status_note = Some("已导出 CSV".to_owned());
                            push_action(PinAction::Toast(format!("表格已导出：{}", csv_path.display())));
                        } else {
                            item.status_note = Some("导出 CSV 失败".to_owned());
                        }
                    } else {
                        if !crate::clipboard::copy_history(&txt) {
                            ctx.copy_text(txt.clone());
                        }
                        item.last_ocr = Some(txt);
                        item.status_note = Some("已识别并复制".to_owned());
                    }
                }
                Err(e) => {
                    item.status_note = Some(e);
                }
            }
        }
    }
    let alt_held = global_alt_held(ctx);
    let mut remove_ids = Vec::new();
    for item in g.iter_mut() {
        let id = egui::ViewportId::from_hash_of(("auraisle_pin_img", item.id));
        let disp_w = (item.img_w as f32 * item.scale).clamp(240.0, 960.0);
        let disp_h = (item.img_h as f32 * item.scale).clamp(160.0, 760.0) + 34.0;
        let effective_passthrough = item.click_through && !alt_held;
        let builder = egui::ViewportBuilder::default()
            .with_title("灵屿钉图")
            .with_decorations(false)
            .with_transparent(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_mouse_passthrough(effective_passthrough)
            .with_inner_size([disp_w, disp_h]);
        let mut close_this = false;
        ctx.show_viewport_immediate(id, builder, |vctx, _| {
            vctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(effective_passthrough));
            if item.click_through {
                vctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            if vctx.input(|i| i.viewport().close_requested()) {
                close_this = true;
                return;
            }
            if item.tex.is_none() {
                let ci = ColorImage::from_rgba_unmultiplied([item.img_w as usize, item.img_h as usize], &item.rgba);
                item.tex = Some(vctx.load_texture(format!("pin-tex-{}", item.id), ci, TextureOptions::LINEAR));
            }
            let scroll = vctx.input(|i| i.raw_scroll_delta.y);
            let ctrl = vctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
            if scroll.abs() > 1.0 && !vctx.wants_pointer_input() {
                if ctrl {
                    item.scale = (item.scale + scroll * 0.002).clamp(0.35, 2.5);
                    vctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                        (item.img_w as f32 * item.scale).clamp(240.0, 960.0),
                        (item.img_h as f32 * item.scale).clamp(160.0, 760.0) + 34.0,
                    )));
                } else {
                    item.opacity = (item.opacity + scroll * 0.002).clamp(0.25, 1.0);
                }
            }
            let win_bg = if dark {
                Color32::from_rgb(20, 24, 32)
            } else {
                Color32::from_rgb(245, 247, 251)
            };
            let bar_bg = if dark {
                Color32::from_rgb(28, 33, 43)
            } else {
                Color32::from_rgb(236, 240, 247)
            };
            egui::TopBottomPanel::top(egui::Id::new(("pin-top-bar", item.id)))
                .frame(egui::Frame::NONE.fill(bar_bg).inner_margin(Margin::symmetric(6, 4)))
                .show(vctx, |ui| {
                    ui.horizontal(|ui| {
                        let drag = ui.label(RichText::new("⠿").size(12.0));
                        if drag.dragged() {
                            vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        let ocr_lbl = if item.ocr_busy { "识别中…" } else { "OCR" };
                        if ui.add_enabled(!item.ocr_busy, egui::Button::new(ocr_lbl).small()).clicked() {
                            item.ocr_busy = true;
                            item.status_note = Some("正在后台识别文字…".to_owned());
                            let pid = item.id;
                            let path = item.path.clone();
                            let ctx_bg = vctx.clone();
                            let _ = std::thread::Builder::new()
                                .name("auralsle-pin-ocr".into())
                                .spawn(move || {
                                    let res = crate::ocr::recognize_png_file(&path);
                                    if let Ok(mut q) = ocr_results().lock() {
                                        q.push((pid, 0, res));
                                    }
                                    ctx_bg.request_repaint();
                                });
                        }
                        if ui.small_button("扫码").clicked() {
                            if let Some(val) = decode_qr_from_rgba(item.img_w, item.img_h, &item.rgba) {
                                if !crate::clipboard::copy_history(&val) {
                                    vctx.copy_text(val.clone());
                                }
                                item.status_note = Some(format!("QR: {val}"));
                                push_action(PinAction::Toast(format!("已解码二维码并复制：{val}")));
                            } else {
                                item.status_note = Some("未检测到二维码".to_owned());
                            }
                        }
                        if ui.add_enabled(!item.ocr_busy, egui::Button::new("转CSV").small()).clicked() {
                            if let Some(txt) = item.last_ocr.clone() {
                                let csv = ocr_text_to_csv(&txt);
                                let csv_path = item.path.with_extension("csv");
                                if std::fs::write(&csv_path, csv.as_bytes()).is_ok() {
                                    item.status_note = Some("已导出 CSV".to_owned());
                                    push_action(PinAction::Toast(format!("表格已导出：{}", csv_path.display())));
                                }
                            } else {
                                item.ocr_busy = true;
                                item.status_note = Some("正在后台识别表格…".to_owned());
                                let pid = item.id;
                                let path = item.path.clone();
                                let ctx_bg = vctx.clone();
                                let _ = std::thread::Builder::new()
                                    .name("auralsle-pin-csv".into())
                                    .spawn(move || {
                                        let res = crate::ocr::recognize_png_file(&path);
                                        if let Ok(mut q) = ocr_results().lock() {
                                            q.push((pid, 1, res));
                                        }
                                        ctx_bg.request_repaint();
                                    });
                            }
                        }
                        if ui.small_button("丢AI").clicked() {
                            push_action(PinAction::SendToAi {
                                path: item.path.clone(),
                                ocr_text: item.last_ocr.clone(),
                            });
                        }
                        if ui.small_button(if item.click_through { "解锁" } else { "穿透" }).clicked() {
                            item.click_through = !item.click_through;
                        }
                        if item.click_through {
                            ui.label(
                                RichText::new(crate::locale::tx("穿透中 (按住 Alt 解锁)"))
                                    .size(9.5)
                                    .color(Color32::from_rgb(251, 191, 36)),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close_this = true;
                            }
                        });
                    });
                });
            if item.last_ocr.is_some() || item.status_note.is_some() {
                egui::TopBottomPanel::bottom(egui::Id::new(("pin-bottom-ocr", item.id)))
                    .frame(egui::Frame::NONE.fill(bar_bg).inner_margin(Margin::symmetric(8, 5)))
                    .show(vctx, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(note) = &item.status_note {
                                ui.label(RichText::new(note).size(10.0).color(Color32::from_rgb(125, 211, 252)));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(crate::locale::tx("收起")).clicked() {
                                    item.last_ocr = None;
                                    item.status_note = None;
                                }
                                if let Some(txt) = item.last_ocr.clone() {
                                    if ui.small_button(crate::locale::tx("复制文字")).clicked() {
                                        if !crate::clipboard::copy_history(&txt) {
                                            vctx.copy_text(txt);
                                        }
                                        item.status_note = Some("已复制 OCR 文字".to_owned());
                                    }
                                }
                            });
                        });
                        if let Some(txt) = &item.last_ocr {
                            ui.add_space(2.0);
                            egui::ScrollArea::vertical()
                                .id_salt(("pin-ocr-scroll", item.id))
                                .max_height(64.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(txt)
                                            .size(10.5)
                                            .color(if dark { Color32::from_gray(225) } else { Color32::from_gray(35) }),
                                    );
                                });
                        }
                    });
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(win_bg))
                .show(vctx, |ui| {
                    if let Some(tex) = &item.tex {
                        let avail = ui.available_size();
                        let iw = item.img_w.max(1) as f32;
                        let ih = item.img_h.max(1) as f32;
                        let fit = (avail.x / iw).min(avail.y / ih).max(0.05);
                        let draw_sz = Vec2::new((iw * fit).max(48.0), (ih * fit).max(48.0));
                        let tint = Color32::from_white_alpha((255.0 * item.opacity) as u8);
                        ui.centered_and_justified(|ui| {
                            let resp = ui.add(egui::Image::new((tex.id(), draw_sz)).tint(tint));
                            if resp.dragged() {
                                vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                        });
                    }
                });
        });
        if close_this {
            remove_ids.push(item.id);
        }
    }
    if !remove_ids.is_empty() {
        g.retain(|p| !remove_ids.contains(&p.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_decoder_roundtrips_generated_qr_matrix() {
        let payload = "https://auraisle.local/hi?t=123456";
        let mat = crate::lan_share::qr::QrMatrix::encode(payload.as_bytes()).unwrap();
        let scale = 6u32;
        let quiet = 4u32;
        let side = (mat.size as u32 + quiet * 2) * scale;
        let mut rgba = vec![255u8; (side * side * 4) as usize];
        for my in 0..mat.size {
            for mx in 0..mat.size {
                if mat.modules[my * mat.size + mx] {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = (mx as u32 + quiet) * scale + dx;
                            let py = (my as u32 + quiet) * scale + dy;
                            let off = ((py * side + px) * 4) as usize;
                            rgba[off] = 0;
                            rgba[off + 1] = 0;
                            rgba[off + 2] = 0;
                            rgba[off + 3] = 255;
                        }
                    }
                }
            }
        }
        let decoded = decode_qr_from_rgba(side, side, &rgba);
        assert_eq!(decoded.as_deref(), Some(payload));
    }

    #[test]
    fn ocr_text_to_csv_escapes_and_adds_bom() {
        let raw = "课程  教师  教室\n高等数学  \"张,三\"  A101\n";
        let csv = ocr_text_to_csv(raw);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("课程,教师,教室\n"));
        assert!(csv.contains("\"\"\"张,三\"\"\""));
    }
}
