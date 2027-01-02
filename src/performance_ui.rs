//! 系统性能：展开页、常驻徽标、侧边停靠与设置。
//!
//! 展开页先是总览：处理器、显卡、内存三张「玻璃液位」卡，磁盘和网络两张霓虹曲线卡；点哪张进哪类硬件的详情。
//! 底部程序区左右两栏并排「CPU 最高」和「内存最多」，只看不点。
//! 详情页是五个孪生版式：顶部带迷你曲线的页签条，左侧大环与三行读数，右上主视图，右下三行列表。
//! 质感取自玻璃格：染色的暗底、霓虹描边、底边发亮，格子里的细颗粒随负载闪烁。
use crate::{
    app::{App, PERFORMANCE_PAGE},
    paint::{alpha, mix, Card, H},
    performance::{BarStyle, CustomColumn, Metric, Process, Reading, View},
    theme::W,
};
use eframe::egui::{self, Color32, Pos2};
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------- 配色：每类硬件一种主色，次级读数（上传、写入）取主色的浅色 ----------
pub(crate) const CPU_COLOR: Color32 = Color32::from_rgb(99, 218, 207);
const GPU: Color32 = Color32::from_rgb(171, 156, 245);
const RAM: Color32 = Color32::from_rgb(233, 189, 117);
const NET: Color32 = Color32::from_rgb(110, 178, 250);
const DISK: Color32 = Color32::from_rgb(240, 146, 170);
const INK: Color32 = crate::theme::IslandSurfacePalette::dark().text_primary;
const MUTED: Color32 = crate::theme::IslandSurfacePalette::dark().text_secondary;
const FAINT: Color32 = crate::theme::IslandSurfacePalette::dark().text_muted;
const GRID: Color32 = crate::theme::IslandSurfacePalette::dark().divider;
const SURFACE: Color32 = crate::theme::IslandSurfacePalette::dark().card_bg;
const RAISED: Color32 = crate::theme::IslandSurfacePalette::dark().card_hover;
const HOT: Color32 = Color32::from_rgb(255, 128, 102);
const KERNEL: Color32 = Color32::from_rgb(246, 138, 108);
const COLORS: [Color32; 3] = [CPU_COLOR, GPU, RAM];
const LETTERS: [&str; 3] = ["C", "G", "M"];

/// 展开页高度：总览要像一块小屏，比其它页高。
pub(crate) const PAGE_H: f32 = 360.0;
/// 正文左右边界（导航箭头之间）。
const LEFT: f32 = 37.0;
const RIGHT: f32 = 381.0;
// 总览：三张硬件卡、两张吞吐卡、一张程序排行
const CARD_GAP: f32 = 7.0;
const TOP_Y: f32 = 36.0;
const TOP_H: f32 = 134.0;
const IO_Y: f32 = TOP_Y + TOP_H + CARD_GAP;
const IO_H: f32 = 46.0;
const APP_Y: f32 = IO_Y + IO_H + CARD_GAP;
const APP_H: f32 = 114.0;
/// 总览底部的程序表。
const APP_CARD: [f32; 4] = [LEFT, APP_Y, RIGHT - LEFT, APP_H];
// 详情页：页签条
const TAB_Y: f32 = 36.0;
const TAB_H: f32 = 44.0;
const TAB_GAP: f32 = 5.0;
// 详情页：左列大环与读数，右列主视图与列表
const HERO_X: f32 = 89.0;
const HERO_Y: f32 = 156.0;
const HERO_R: f32 = 40.0;
const SIDE_R: f32 = 141.0;
const COL_X: f32 = 161.0;
const COL_W: f32 = RIGHT - COL_X;
const VIZ_Y: f32 = 104.0;
const VIZ_H: f32 = 96.0;
const LIST_Y: f32 = 234.0;
/// 列表行距。
const ROW: f32 = 18.0;
const BODY_BOTTOM: f32 = APP_Y + APP_H;
const GB: f64 = 1073741824.0;
/// 颗粒闪烁的刷新间隔：运动时 16 ms（60 FPS），静止后温柔波动 33 ms。
const SHIMMER: Duration = Duration::from_millis(33);
const SHIMMER_ACTIVE: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug)]
struct TankSpring {
    pos: f32,
    vel: f32,
    last_t: f64,
}

impl TankSpring {
    fn step(&mut self, target: f32, now: f64) -> bool {
        let dt = (now - self.last_t).clamp(0.0, 0.05) as f32;
        self.last_t = now;
        if dt <= 0.0 {
            return (target - self.pos).abs() > 0.06 || self.vel.abs() > 0.15;
        }
        // 二阶轻微欠阻尼弹簧：平滑加速并在接近目标时柔和回稳，不再线性直上直下。
        let omega = 9.0_f32;
        let zeta = 0.76_f32;
        let sub = (dt * 0.5).max(0.001);
        for _ in 0..2 {
            let acc = (target - self.pos) * (omega * omega) - self.vel * (2.0 * zeta * omega);
            self.vel += acc * sub;
            self.pos = (self.pos + self.vel * sub).clamp(0.0, 100.0);
        }
        if (target - self.pos).abs() < 0.05 && self.vel.abs() < 0.12 {
            self.pos = target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }
}

fn step_tank_spring(ctx: &egui::Context, id: egui::Id, target: f32, now: f64, live: bool) -> (f32, f32, bool) {
    if !live {
        return (target, 0.0, false);
    }
    ctx.data_mut(|d| {
        let spring = d.get_temp_mut_or_insert_with(id, || TankSpring {
            pos: target,
            vel: 0.0,
            last_t: now,
        });
        let moving = spring.step(target, now);
        (spring.pos, spring.vel, moving)
    })
}

/// 液面波动高度采样：在基线高度上叠加缓和的双谐波涌浪与速度倾斜，彻底告别生硬水平直线。
fn tank_wave_y(rect: [f32; 4], x_pos: f32, base_top: f32, amp: f32, vel: f32, t: f64, seed: u32) -> f32 {
    let [x, y, w, h] = rect;
    let u = (((x_pos - x) / w.max(1.0)) * 2.0 - 1.0).clamp(-1.0, 1.0);
    let phase = seed as f64 * 0.618;
    let harmonic = 0.68 * (u as f64 * 3.6 + t * 2.45 + phase).sin()
        + 0.32 * (u as f64 * 6.8 - t * 3.35 + phase * 1.7).cos();
    let tilt = (vel * 0.032).clamp(-2.2, 2.2) * u;
    (base_top + tilt + amp * harmonic as f32).clamp(y + 0.8, y + h - 0.8)
}

fn tab_w() -> f32 {
    (RIGHT - LEFT - TAB_GAP * 4.) / 5.
}
fn top_card(i: usize) -> [f32; 4] {
    let w = (RIGHT - LEFT - CARD_GAP * 2.) / 3.;
    [LEFT + i as f32 * (w + CARD_GAP), TOP_Y, w, TOP_H]
}
fn io_card(i: usize) -> [f32; 4] {
    let w = (RIGHT - LEFT - CARD_GAP) / 2.;
    [LEFT + i as f32 * (w + CARD_GAP), IO_Y, w, IO_H]
}
/// 总览里通向详情页的卡片位置（处理器、显卡、内存、磁盘、网络）。
fn overview_card(view: View) -> [f32; 4] {
    match view {
        View::Cpu | View::Overview => top_card(0),
        View::Gpu => top_card(1),
        View::Memory => top_card(2),
        View::Disk => io_card(0),
        View::Network => io_card(1),
    }
}
/// 测试用：总览卡片中心、详情页签中心、返回按钮中心。
#[allow(dead_code)]
pub(crate) fn overview_card_center(view: View) -> (f32, f32) {
    let [x, y, w, h] = overview_card(view);
    (x + w / 2., y + h / 2.)
}
#[allow(dead_code)]
pub(crate) fn view_tab_center(i: usize) -> (f32, f32) {
    (LEFT + i as f32 * (tab_w() + TAB_GAP) + tab_w() / 2., TAB_Y + TAB_H / 2.)
}
pub(crate) const BACK: [f32; 4] = [81.0, 10.0, 26.0, 18.0];

fn view_color(view: View) -> Color32 {
    match view {
        View::Cpu | View::Overview => CPU_COLOR,
        View::Gpu => GPU,
        View::Memory => RAM,
        View::Disk => DISK,
        View::Network => NET,
    }
}
fn secondary(color: Color32) -> Color32 {
    mix(color, INK, 0.5)
}
fn percent(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |n| format!("{n:.0}%"))
}
fn speed(value: Option<f32>) -> String {
    let Some(n) = value else {
        return "—".into();
    };
    for (unit, factor) in [("GB/s", 1e9), ("MB/s", 1e6), ("KB/s", 1e3)] {
        if n >= factor {
            let v = n / factor;
            return if v >= 100. { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") };
        }
    }
    format!("{n:.0} B/s")
}
/// 网速专用格式化：最小单位固定为 MB/s（>= 1 GB/s 时显示 GB/s）。
fn net_speed(value: Option<f32>) -> String {
    let Some(n) = value else {
        return "—".into();
    };
    if n >= 1e9 {
        let v = n / 1e9;
        if v >= 100. { format!("{v:.0} GB/s") } else { format!("{v:.1} GB/s") }
    } else {
        let v = (n / 1e6).max(0.0);
        if v >= 100. { format!("{v:.0} MB/s") } else if v >= 10. { format!("{v:.1} MB/s") } else { format!("{v:.2} MB/s") }
    }
}
fn system_power_watts(r: &Reading) -> Option<f32> {
    if !cfg!(test) {
        let nb = crate::notebook_battery::cached_snapshot();
        if let Some(w) = crate::notebook_battery::island_display_power_watts(&nb) {
            return Some(w);
        }
    }
    match (r.cpu_watts, r.gpu_watts) {
        (Some(c), Some(g)) => Some(c + g),
        (Some(c), None) => Some(c),
        (None, Some(g)) => Some(g),
        (None, None) => None,
    }
}
/// 速率拆成数字和单位，大环中心分两行排。
fn speed_parts(value: Option<f32>) -> (String, String) {
    let text = speed(value);
    match text.split_once(' ') {
        Some((n, unit)) => (n.into(), unit.into()),
        None => (text, String::new()),
    }
}
/// 字节数，按 Windows 的习惯用 1024 进制、写作 GB / MB。
fn bytes(n: u64) -> String {
    let v = n as f64;
    if v >= 1024. * GB {
        format!("{:.1} TB", v / 1024. / GB)
    } else if v >= GB {
        if v >= 100. * GB { format!("{:.0} GB", v / GB) } else { format!("{:.1} GB", v / GB) }
    } else if v >= 1048576. {
        format!("{:.0} MB", v / 1048576.)
    } else {
        format!("{:.0} KB", v / 1024.)
    }
}
fn capacity(value: Option<(u64, u64)>) -> String {
    value.map_or_else(|| "—".into(), |(used, total)| {
        let (u, t) = (used as f64 / GB, total as f64 / GB);
        if t >= 100. { format!("{u:.0} / {t:.0} GB") } else { format!("{u:.1} / {t:.1} GB") }
    })
}
fn link(bits: u64) -> String {
    if bits >= 1_000_000_000 { format!("{:.1} Gbps", bits as f64 / 1e9) } else { format!("{:.0} Mbps", bits as f64 / 1e6) }
}
/// 内存构成：程序（已用减去内核常驻）、内核、缓存（可随时回收，在可用里），以及剩下的空闲。
fn memory_parts(r: &Reading) -> ([(&'static str, u64, Color32); 3], u64) {
    let (used, total) = r.memory.unwrap_or((0, 0));
    let kernel = r.memory_kernel.unwrap_or(0).min(used);
    // 可用 = 备用缓存 + 空闲。空闲直接读系统计数器，缓存取差值，三处数字始终对得上；
    // 读不到计数器时才退回系统缓存的大小（它统计口径不同，可能比可用还大，所以要截住）。
    let available = total.saturating_sub(used);
    let (cache, free) = match r.memory_free {
        Some(free) => (available - free.min(available), free.min(available)),
        None => {
            let cache = r.memory_cache.unwrap_or(0).min(available);
            (cache, available - cache)
        }
    };
    // 缓存属于「可用」：颜色压暗一半，在条上和真正被占用的程序、内核明显区分开。
    ([("程序", used - kernel, RAM), ("内核", kernel, KERNEL), ("缓存", cache, mix(mix(RAM, NET, 0.75), SURFACE, 0.5))], free)
}
fn share(value: Option<(u64, u64)>) -> Option<f32> {
    value.filter(|&(_, total)| total > 0).map(|(used, total)| used as f32 / total as f32)
}
fn temperature_color(value: Option<f32>) -> Color32 {
    match value {
        Some(t) if t >= 85. => HOT,
        Some(t) if t >= 75. => RAM,
        _ => INK,
    }
}
fn temperature(value: Option<f32>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.0} °C"))
}
fn metric(r: &Reading, i: usize) -> Option<f32> {
    [r.cpu, r.gpu, r.ram()][i]
}
fn sum2(values: [Option<f32>; 2]) -> Option<f32> {
    match values {
        [None, None] => None,
        [a, b] => Some(a.unwrap_or(0.) + b.unwrap_or(0.)),
    }
}
fn resident_value(m: Metric, r: &Reading) -> String {
    match m {
        Metric::Cpu => percent(r.cpu),
        Metric::CpuPower => r.cpu_watts.map_or_else(|| "—".into(), |w| format!("{w:.1} W")),
        Metric::GpuPower => r.gpu_watts.map_or_else(|| "—".into(), |w| format!("{w:.1} W")),
        Metric::SystemPower => system_power_watts(r).map_or_else(|| "—".into(), |w| format!("{w:.1} W")),
        Metric::CpuTemp => r.cpu_temp.map_or_else(|| "—".into(), |t| format!("{t:.0}°C")),
        Metric::Gpu => percent(r.gpu),
        Metric::Ram => percent(r.ram()),
        Metric::Vram => r.video_memory.map_or_else(|| "—".into(), |(used, _)| format!("{:.1} GB", used as f64 / GB)),
        Metric::GpuTemp => r.gpu_temp.map_or_else(|| "—".into(), |t| format!("{t:.0}°C")),
        Metric::Download => net_speed(r.network[0]),
        Metric::Upload => net_speed(r.network[1]),
        Metric::Read => speed(r.disk[0]),
        Metric::Write => speed(r.disk[1]),
    }
}
fn resident_metric_label(m: Metric, r: &Reading) -> &'static str {
    use crate::performance::GpuPowerKind::*;
    if m == Metric::GpuPower {
        return match r.gpu_power_kind {
            Some(Board) => "GPU 整卡",
            Some(Package) => "GPU 封装",
            Some(Core) => "GPU 核心",
            None => m.label(),
        };
    }
    m.label()
}

fn metric_color(m: Metric) -> Color32 {
    match m {
        Metric::Cpu | Metric::CpuTemp | Metric::CpuPower => CPU_COLOR,
        Metric::Gpu | Metric::Vram | Metric::GpuTemp | Metric::GpuPower => GPU,
        Metric::Ram => RAM,
        Metric::Download => NET,
        Metric::Upload => secondary(NET),
        Metric::Read => DISK,
        Metric::Write => secondary(DISK),
        Metric::SystemPower => Color32::from_rgb(143, 217, 168),
    }
}

fn paint_rate_column(c: &Card, left: f32, col_w: f32, rates: [Metric; 2], r: &Reading) {
    c.seg((left - 2., 8.), (left - 2., 22.), 1., GRID);
    let inner_right = left + col_w - 3.;
    for (i, m) in rates.into_iter().enumerate() {
        let y = 9.5 + i as f32 * 11.0;
        let lbl = m.rate_label().unwrap();
        let val = resident_value(m, r);
        let lw = c.text_w(lbl, 8.5, W::Bold);
        let avail = (inner_right - (left + 2. + lw + 3.)).max(14.);
        let size = 9.5 * (avail / c.text_w(&val, 9.5, W::Bold).max(1.)).min(1.);
        c.centered_text(left + 2., y, lbl, 8.5, W::Bold, metric_color(m), H::Left);
        c.centered_text(inner_right, y, &val, size, W::Bold, INK, H::Right);
    }
}

/// 整数哈希到 0..1，颗粒的位置、相位都由它决定，同一格每帧一致。
fn hash(a: u32, b: u32) -> f32 {
    let mut x = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77).rotate_left(13);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.
}

/// 环形占用：从正上方顺时针走，两端圆头，进度弧始终落在轨道里；
/// `glow` 时弧中间再走一道细亮芯，末端一颗亮点，光都收在轨道宽度以内，不往外溢。
fn gauge(c: &Card, x: f32, y: f32, r: f32, width: f32, value: Option<f32>, color: Color32, glow: bool) {
    c.track(x, y, r, width, alpha(color, 0.12));
    let Some(v) = value.map(|v| v.clamp(0., 100.) / 100.).filter(|v| *v > 0.004) else {
        return;
    };
    let (a0, a1) = (-FRAC_PI_2, -FRAC_PI_2 + TAU * v);
    c.arc(x, y, r, a0, a1, width, color);
    for a in [a0, a1] {
        c.circle(x + r * a.cos(), y + r * a.sin(), width / 2., color);
    }
    if glow {
        c.arc(x, y, r, a0, a1, width * 0.3, alpha(mix(color, Color32::WHITE, 0.45), 0.55));
        let (ex, ey) = (x + r * a1.cos(), y + r * a1.sin());
        c.glow(ex, ey, width * 0.5, alpha(mix(color, Color32::WHITE, 0.4), 0.6));
        c.circle(ex, ey, width * 0.2, mix(color, Color32::WHITE, 0.75));
    }
}

/// 点是否落在圆角矩形内（留 `pad` 的边距），颗粒不会漏出圆角。
fn inside_round(rect: [f32; 4], r: f32, px: f32, py: f32, pad: f32) -> bool {
    let [x, y, w, h] = rect;
    let (l, t, rr, b) = (x + pad, y + pad, x + w - pad, y + h - pad);
    if px < l || px > rr || py < t || py > b {
        return false;
    }
    let r = (r - pad).max(0.);
    let cx = px.clamp(l + r, rr - r);
    let cy = py.clamp(t + r, b - r);
    (px - cx).powi(2) + (py - cy).powi(2) <= r * r
}

/// 颗粒网格：3 点间距、1.6 点见方的小方块。
const PITCH: f32 = 3.0;
const DOT: f32 = 1.6;

/// 玻璃体：染色的暗底，上淡下浓。
fn glass_body(c: &Card, rect: [f32; 4], r: f32, color: Color32, k: f32) {
    let [x, y, w, h] = rect;
    c.vgrad(x, y, w, h, r, alpha(color, 0.04 * k), alpha(color, 0.20 * k));
}

/// 玻璃的边：霓虹细边、底边一道亮线、顶边一丝高光。
fn glass_rim(c: &Card, rect: [f32; 4], r: f32, color: Color32, k: f32) {
    let [x, y, w, h] = rect;
    c.stroke(x + 0.5, y + 0.5, w - 1., h - 1., r, 1., alpha(mix(color, Color32::WHITE, 0.1), 0.85 * k));
    let inset = r.max(1.5);
    if w > inset * 2. {
        c.seg((x + inset, y + h - 0.9), (x + w - inset, y + h - 0.9), 1.4, alpha(mix(color, Color32::WHITE, 0.4), k));
        c.seg((x + inset, y + 1.1), (x + w - inset, y + 1.1), 0.8, alpha(Color32::WHITE, 0.10 * k));
    }
}

/// 颗粒：网格按整块玻璃 `shape` 对齐（分段条跨段连续），只画 `area` 里、横向落在 `span` 内的格。
/// `lit` 时越靠底越密、各自闪烁，`energy`（0..1）越高越密、闪得越快；没亮的格留一点底纹。
#[allow(clippy::too_many_arguments)]
fn cells(
    c: &Card,
    shape: [f32; 4],
    r: f32,
    area: [f32; 4],
    span: (f32, f32),
    color: Color32,
    energy: f32,
    t: f64,
    seed: u32,
    k: f32,
    lit: bool,
) {
    cells_wave(c, shape, r, area, span, color, energy, t, seed, k, lit, None);
}

#[allow(clippy::too_many_arguments)]
fn cells_wave(
    c: &Card,
    shape: [f32; 4],
    r: f32,
    area: [f32; 4],
    span: (f32, f32),
    color: Color32,
    energy: f32,
    t: f64,
    seed: u32,
    k: f32,
    lit: bool,
    wave: Option<(f32, f32, f32)>,
) {
    let [sx, sy, sw, sh] = shape;
    let [ax, ay, aw, ah] = area;
    let cols = ((sw - 1.4) / PITCH).floor().max(0.) as u32;
    let rows = ((sh - 1.4) / PITCH).floor().max(0.) as u32;
    let ox = sx + (sw - cols as f32 * PITCH) / 2. + (PITCH - DOT) / 2.;
    let oy = sy + (sh - rows as f32 * PITCH) / 2. + (PITCH - DOT) / 2.;
    let energy = energy.clamp(0., 1.);
    let speed = 1.2 + 3.2 * energy;
    let (top, bottom) = (ay, ay + ah);
    for i in 0..cols {
        let px = ox + i as f32 * PITCH;
        if px + DOT / 2. < span.0.max(ax) || px + DOT / 2. > span.1.min(ax + aw) {
            continue;
        }
        let col_top = match wave {
            Some((base_top, amp, vel)) => tank_wave_y(shape, px + DOT / 2., base_top, amp, vel, t, seed),
            None => top,
        };
        for j in 0..rows {
            let py = oy + j as f32 * PITCH;
            if py + DOT / 2. < col_top || py + DOT / 2. > bottom || !inside_round(shape, r, px + DOT / 2., py + DOT / 2., 0.9) {
                continue;
            }
            if !lit {
                c.fill(px, py, DOT, DOT, 0.3, alpha(color, 0.05 * k));
                continue;
            }
            let depth = ((py + DOT - col_top) / (bottom - col_top).max(1.)).clamp(0., 1.);
            let chance = (0.16 + 0.6 * energy) * (0.12 + 0.88 * depth.powf(1.6));
            if hash(seed.wrapping_add(i), j) > chance {
                c.fill(px, py, DOT, DOT, 0.3, alpha(color, 0.07 * k));
                continue;
            }
            let phase = hash(j.wrapping_mul(31).wrapping_add(seed), i);
            let twinkle = (0.5 + 0.5 * (t * speed as f64 * (0.6 + phase as f64) + (phase * TAU) as f64).sin()) as f32;
            let tint = mix(color, Color32::WHITE, 0.2 + 0.6 * twinkle * hash(i, j.wrapping_add(seed)));
            c.fill(px, py, DOT, DOT, 0.3, alpha(tint, (0.4 + 0.6 * twinkle) * k));
        }
    }
}

/// 竖直读数柱：带颗粒底纹的圆角玻璃柱，占高按弹簧平滑涌动，液面呈柔和弯月波浪而非平直横条。
fn tank(c: &Card, rect: [f32; 4], value: Option<f32>, vel: f32, color: Color32, t: f64, seed: u32) {
    let [x, y, w, h] = rect;
    let r = (w * 0.2).min(3.);
    c.fill(x, y, w, h, r, alpha(color, 0.04));
    c.stroke(x + 0.5, y + 0.5, w - 1., h - 1., r, 1., alpha(color, 0.20));
    cells(c, rect, r, rect, (x, x + w), color, 0., t, seed, 1., false);
    let Some(f) = value.map(|v| (v / 100.).clamp(0., 1.)).filter(|f| *f > 0.004) else {
        return;
    };
    let base_top = y + h - (h * f).max(1.8);
    c.glow(x + w / 2., y + h, w * 1.6, alpha(color, 0.08 + 0.12 * f));

    let wavy = f < 0.992;
    let base_amp = if h >= 28.0 { 1.35 } else { 0.72 };
    let amp = if wavy {
        (base_amp + (vel.abs() * 0.04).min(2.0)).min((h * f * 0.42).max(0.35))
    } else {
        0.0
    };
    let steps = (w.ceil() as usize).clamp(6, 16);
    let x0 = x + 0.6;
    let x1 = x + w - 0.6;
    let mut wave_pts = Vec::with_capacity(steps + 1);
    let mut min_top = y + h;
    for s in 0..=steps {
        let u = s as f32 / steps as f32;
        let wx = x0 + (x1 - x0) * u;
        let wy = if wavy {
            tank_wave_y(rect, wx, base_top, amp, vel, t, seed)
        } else {
            y + 0.8
        };
        min_top = min_top.min(wy);
        wave_pts.push((wx, wy));
    }

    // 柔和液面填充网格：从波动弯月面填充到底部圆角内缘
    if x1 > x0 {
        let lit_clip = c.clipped(x, y + 0.5, w, h - 1.0);
        let mut mesh = egui::Mesh::default();
        let top_col = alpha(color, 0.14);
        let bot_col = alpha(color, 0.26);
        let bot_y = y + h - 0.8;
        for (i, &(wx, wy)) in wave_pts.iter().enumerate() {
            mesh.colored_vertex(lit_clip.pos(wx, wy), top_col);
            mesh.colored_vertex(lit_clip.pos(wx, bot_y), bot_col);
            if i > 0 {
                let idx = (i as u32 - 1) * 2;
                mesh.add_triangle(idx, idx + 1, idx + 2);
                mesh.add_triangle(idx + 1, idx + 3, idx + 2);
            }
        }
        lit_clip.painter.add(egui::Shape::mesh(mesh));
    }

    let lit = c.clipped(x - 2., min_top - 0.5, w + 4., y + h - min_top + 3.5);
    cells_wave(&lit, rect, r, [x, y, w, h], (x, x + w), color, f, t, seed, 1., true, Some((base_top, amp, vel)));
    let rim_top = wave_pts.iter().map(|p| p.1).sum::<f32>() / wave_pts.len() as f32;
    let rim = c.clipped(x - 2., rim_top, w + 4., y + h - rim_top + 3.);
    glass_rim(&rim, rect, r, color, 1.);

    if wavy {
        let mid_y = wave_pts[wave_pts.len() / 2].1;
        c.glow(x + w / 2., mid_y + 0.8, w * 0.78, alpha(color, 0.26));
        let crest_col = mix(color, Color32::WHITE, 0.58);
        let pts: Vec<Pos2> = wave_pts.iter().map(|&(wx, wy)| c.pos(wx, wy)).collect();
        c.painter.add(egui::Shape::line(pts, egui::Stroke::new(1.35 * c.s, crest_col)));
    }
}

/// 横向构成条（像推文里的存储条）：整根条是一块小圆角玻璃，各段按横向范围从同一外形裁出来，
/// 描边、底边亮线和颗粒网格都跨段连续；段与段之间一道淡淡的隔断，两侧颜色互相晕开一点。
/// 已用部分的末端有一道亮边；`focus` 之外的段压暗。
#[allow(clippy::too_many_arguments)]
fn glass_bar(c: &Card, rect: [f32; 4], parts: &[(f32, Color32)], focus: Option<usize>, energy: f32, t: f64, seed: u32, key: &str) {
    let [x, y, w, h] = rect;
    let r = (h * 0.2).min(3.);
    c.fill(x, y, w, h, r, Color32::from_rgb(26, 28, 33));
    c.stroke(x + 0.5, y + 0.5, w - 1., h - 1., r, 1., Color32::from_rgb(46, 49, 57));
    cells(c, rect, r, rect, (x, x + w), Color32::from_gray(150), 0., t, seed, 1., false);
    let ctx = c.ui.ctx().clone();
    let mut left = x;
    let mut cuts: Vec<(f32, Color32, Color32, f32)> = Vec::new();
    let mut last: Option<(Color32, f32)> = None;
    for (i, (part, color)) in parts.iter().enumerate() {
        // 每段宽度平滑过渡，数据变化时条会「长」过去。
        let target = part.clamp(0., 1.) * w;
        let width = if c.live { ctx.animate_value_with_time(egui::Id::new(("performance-glass", key, i)), target, 0.5) } else { target };
        let width = width.min(x + w - left).max(0.);
        if width < 0.5 {
            continue;
        }
        let dim = focus.is_some_and(|f| f != i);
        let k = if dim { 0.3 } else { 1. };
        let seg = c.clipped(left, y - 3., width, h + 6.);
        glass_body(&seg, rect, r, *color, k);
        cells(&seg, rect, r, rect, (left, left + width), *color, energy, t, seed.wrapping_add(i as u32 * 97), k, true);
        glass_rim(&seg, rect, r, *color, k);
        if !dim && focus.is_some() {
            c.glow(left + width / 2., y + h, width.max(h), alpha(*color, 0.25));
        }
        if let Some((prev, pk)) = last {
            cuts.push((left, prev, *color, pk.min(k)));
        }
        last = Some((*color, k));
        left += width;
    }
    // 段间隔断：两侧颜色互相晕开，中间一道细细的亮线。
    for (cx, a, b, k) in cuts {
        let blend = (h * 0.3).clamp(2., 5.);
        let mut mesh = egui::Mesh::default();
        let (top, bottom) = (y + 1.5, y + h - 1.5);
        for (dx, col) in [(-blend, alpha(b, 0.)), (0., alpha(mix(a, b, 0.5), 0.22 * k)), (blend, alpha(a, 0.))] {
            mesh.colored_vertex(c.pos(cx + dx, top), col);
            mesh.colored_vertex(c.pos(cx + dx, bottom), col);
        }
        for q in 0..2u32 {
            let i = q * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
        c.painter.add(egui::Shape::mesh(mesh));
        // 一道暗缝把两段分开，缝两侧各一条本段颜色的亮边，一眼看得出是两段。
        c.seg((cx, y + 1.), (cx, y + h - 1.), 2.4, alpha(Color32::from_rgb(12, 13, 16), 0.9 * k.max(0.6)));
        c.seg((cx - 1.7, y + 2.), (cx - 1.7, y + h - 2.), 1., alpha(mix(a, Color32::WHITE, 0.5), 0.8 * k));
        c.seg((cx + 1.7, y + 2.), (cx + 1.7, y + h - 2.), 1., alpha(mix(b, Color32::WHITE, 0.5), 0.8 * k));
    }
    // 已用部分的末端：一道带光的亮边。
    if let Some((color, k)) = last.filter(|_| left < x + w - r.max(1.5)) {
        if left > x + r {
            c.glow(left, y + h / 2., h * 0.7, alpha(color, 0.22 * k));
            c.seg((left, y + 1.5), (left, y + h - 1.5), 1.4, alpha(mix(color, Color32::WHITE, 0.55), k));
        }
    }
}

/// 在压暗的构成条上点亮一小段（从 `from` 到 `to`，按整条的比例），段的两端各一道亮边。
#[allow(clippy::too_many_arguments)]
fn glass_span(c: &Card, rect: [f32; 4], from: f32, to: f32, color: Color32, energy: f32, t: f64, seed: u32) {
    let [x, y, w, h] = rect;
    let r = (h * 0.2).min(3.);
    let (a, b) = (x + w * from.clamp(0., 1.), x + w * to.clamp(0., 1.));
    if b - a < 0.5 {
        return;
    }
    let seg = c.clipped(a, y - 3., b - a, h + 6.);
    glass_body(&seg, rect, r, color, 1.);
    cells(&seg, rect, r, rect, (a, b), color, energy.max(0.6), t, seed, 1., true);
    glass_rim(&seg, rect, r, color, 1.);
    c.glow((a + b) / 2., y + h, (b - a).max(h), alpha(color, 0.3));
    for edge in [a, b] {
        c.seg((edge, y + 1.5), (edge, y + h - 1.5), 1.4, mix(color, Color32::WHITE, 0.6));
    }
}

/// 鼠标落在右列哪一行程序上（行从 `y + 20` 起、行距 `ROW`；可见 `rows` 行，已滚过 `offset` 行，共 `total` 行）。
/// 整个列表区连成一片按最近的行算，行与行之间没有空隙，快速扫过时不会短暂落空。返回在整个列表里的名次。
fn row_hover(c: &Card, y: f32, rows: usize, offset: f32, total: usize) -> Option<usize> {
    let rows = rows.min(total);
    if !c.live || rows == 0 {
        return None;
    }
    let p = c.ui.ctx().pointer_hover_pos().map(|p| c.to_local(p))?;
    let top = y + 20. - 13.5;
    if !(COL_X - 5.0..RIGHT + 5.).contains(&p.x) || !(top..top + rows as f32 * ROW).contains(&p.y) {
        return None;
    }
    Some((((p.y - top) / ROW + offset).max(0.) as usize).min(total - 1))
}

/// CPU、内存详情的程序列表一屏几行；更多的名次滚动查看。
const LIST_ROWS: usize = 5;

/// 可滚动程序列表占的区域（页面坐标）：滚轮落在这里只滚列表，不翻页。
pub(crate) fn list_area() -> egui::Rect {
    egui::Rect::from_min_size(Pos2::new(COL_X - 6., LIST_Y + 7.), egui::vec2(RIGHT - COL_X + 18., LIST_ROWS as f32 * ROW))
}

const PROGRAM_ICON_CACHE_LIMIT: usize = 64;

#[derive(Default)]
struct ProgramIconCache {
    recent: VecDeque<(String, egui::TextureHandle, u64)>,
    drawn: Vec<egui::TextureHandle>,
}

fn program_icon_texture(ctx: &egui::Context, name: &str, image: &egui::ColorImage) -> egui::TextureId {
    let mut first = false;
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(egui::Id::new("performance-icon-cache"), || {
            first = true;
            Arc::new(Mutex::new(ProgramIconCache::default()))
        }).clone()
    });
    if first {
        let cache = Arc::downgrade(&cache);
        ctx.on_begin_pass("performance-icon-cache", Arc::new(move |ctx| {
            if ctx.viewport_id() == egui::ViewportId::ROOT {
                if let Some(cache) = cache.upgrade() {
                    cache.lock().unwrap().drawn.clear();
                }
            }
        }));
    }

    let key = name.to_lowercase();
    let pass = ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT);
    let mut cache = cache.lock().unwrap();
    let texture = if let Some(index) = cache.recent.iter().position(|(name, _, _)| name == &key) {
        cache.recent.remove(index).unwrap().1
    } else {
        if cache.recent.len() == PROGRAM_ICON_CACHE_LIMIT {
            let (_, oldest, last_pass) = cache.recent.pop_front().unwrap();
            if last_pass == pass {
                // 这一帧前面画过的图标仍在绘制列表里，等下一次主窗口绘制再释放。
                cache.drawn.push(oldest);
            }
        }
        ctx.load_texture(format!("performance-icon-{key}"), image.clone(), egui::TextureOptions::LINEAR)
    };
    let id = texture.id();
    cache.recent.push_back((key, texture, pass));
    id
}

/// 程序图标：有系统图标就画图标，没有就画一个带首字母的小方块。
fn program_icon(c: &Card, x: f32, y: f32, size: f32, program: &Process, color: Color32) {
    if let Some(image) = &program.presentation.icon {
        let key = program.presentation.path.as_deref().unwrap_or(&program.name);
        let texture = program_icon_texture(c.ui.ctx(), key, image);
        let uv = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
        c.painter.image(texture, c.rect(x, y, size, size), uv, Color32::WHITE);
        return;
    }
    c.fill(x, y, size, size, 3., alpha(color, 0.22));
    let letter: String = program.display_name().chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
    c.centered_text(x + size / 2., y + size / 2., &letter, size * 0.62, W::Bold, color, H::Center);
}

fn program_name(c: &Card, (x, base): (f32, f32), width: f32, size: f32, program: &Process, id: impl std::hash::Hash) {
    let title = program.display_name();
    let label = c.fit(title, size, W::Regular, width);
    c.text(x, base, &label, size, W::Regular, INK, H::Left);
    if c.live {
        let rect = c.rect(x - 18., base - 13., width + 18., 17.).intersect(c.painter.clip_rect());
        c.ui.interact(rect, c.ui.id().with(("performance-program-name", id)), egui::Sense::hover())
            .on_hover_ui(|ui| {
                ui.label(title);
                let executable = program.executable_name();
                if title != executable {
                    ui.label(executable);
                }
            });
    }
}

/// 霓虹折线：宽而淡的光、中等的光、亮芯三层叠出来。
fn neon(c: &Card, pts: &[(f32, f32)], width: f32, color: Color32) {
    c.path(pts, width * 4.5, alpha(color, 0.06));
    c.path(pts, width * 2.2, alpha(color, 0.16));
    c.path(pts, width, mix(color, Color32::WHITE, 0.18));
}

impl App {
    pub(crate) fn performance_bar_enabled(&self) -> bool {
        self.module_on(PERFORMANCE_PAGE) && self.settings.show_performance && !self.effective_minimal()
    }
    pub(crate) fn live_performance_metrics(&self) -> u16 {
        let available = self.performance.latest.available_resident_metrics(self.settings.performance_visible_metrics());
        BarStyle::effective_mask(available, self.network_online)
    }
    pub(crate) fn performance_bar_width(&self) -> f32 {
        self.settings.performance_bar.width_for(self.live_performance_metrics(), &self.settings.performance_metric_order, self.network_online)
    }
    pub(crate) fn performance_side_height(&self) -> f32 {
        self.settings.performance_bar.side_height_for(self.live_performance_metrics(), &self.settings.performance_metric_order, self.network_online)
    }
    pub(crate) fn performance_on_bar(&self) -> bool {
        self.performance_bar_enabled() && self.performance_bar_width() > 0.0
    }
    /// 岛内当前显示的页面：先看岛内的临时选择，没有就用设置里的。
    fn performance_view(&self) -> View {
        self.performance.view.unwrap_or(self.settings.performance_view)
    }

    /// 当前详情页的程序列表还能往下滚几行；不是 CPU、内存详情或列表不满一屏时为 0。
    pub(crate) fn performance_list_max(&self) -> usize {
        let r = &self.performance.latest;
        let len = match self.performance_view() {
            View::Cpu => r.by_cpu.len(),
            View::Memory => r.by_memory.len(),
            _ => return 0,
        };
        len.saturating_sub(LIST_ROWS)
    }

    /// 列表滚过的行数，按名次一行一行地滑过去。各详情页各记各的动画，换页时不会从别的页的位置滑过来。
    fn list_offset(&self, c: &Card, view: View, len: usize) -> f32 {
        let first = self.performance.list_first.min(len.saturating_sub(LIST_ROWS)) as f32;
        c.ui.ctx().animate_value_with_time(egui::Id::new(("performance-list-offset", view.key())), first, 0.16)
    }

    // ---------- 采样历史 ----------

    /// 最近 `seconds` 秒内某项读数的峰值。
    fn peak(&self, value: impl Fn(&Reading) -> Option<f32>, seconds: f32) -> Option<f32> {
        let now = Instant::now();
        self.performance
            .history
            .iter()
            .filter(|(at, _)| now.saturating_duration_since(*at).as_secs_f32() <= seconds)
            .filter_map(|(_, r)| value(r))
            .reduce(f32::max)
    }

    /// 把最近 `seconds` 秒的读数投到矩形里；采样断档超过 2.5 秒就断开成几段。
    /// `down` 时自上沿向下长（镜像图的下半）。
    fn runs(&self, value: impl Fn(&Reading) -> Option<f32>, rect: [f32; 4], seconds: f32, max: f32, down: bool) -> Vec<Vec<(f32, f32)>> {
        let [x, y, w, h] = rect;
        let now = Instant::now();
        let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut last: Option<Instant> = None;
        for (at, sample) in &self.performance.history {
            let age = now.saturating_duration_since(*at).as_secs_f32();
            if age > seconds {
                continue;
            }
            let Some(v) = value(sample) else {
                last = None;
                continue;
            };
            let f = (v / max).clamp(0., 1.);
            let p = (x + w * (1. - age / seconds), if down { y + h * f } else { y + h * (1. - f) });
            match last.filter(|t| at.saturating_duration_since(*t).as_secs_f32() < 2.5) {
                Some(_) => runs.last_mut().unwrap().push(p),
                None => runs.push(vec![p]),
            }
            last = Some(*at);
        }
        runs
    }

    /// 折线 + 向基线渐隐的面积填充。`fill` 为 0 时只画线；`glow` 时线是霓虹三层。返回「现在」那一点。
    #[allow(clippy::too_many_arguments)]
    fn plot(
        &self,
        c: &Card,
        value: impl Fn(&Reading) -> Option<f32>,
        rect: [f32; 4],
        seconds: f32,
        max: f32,
        color: Color32,
        width: f32,
        fill: f32,
        down: bool,
        glow: bool,
    ) -> Option<(f32, f32)> {
        let base = if down { rect[1] } else { rect[1] + rect[3] };
        let runs = self.runs(value, rect, seconds, max, down);
        for run in &runs {
            if fill > 0. && run.len() > 1 {
                let mut mesh = egui::Mesh::default();
                let top = alpha(color, fill);
                for &(px, py) in run {
                    mesh.colored_vertex(c.pos(px, py), top);
                    mesh.colored_vertex(c.pos(px, base), Color32::TRANSPARENT);
                }
                for i in 0..run.len() as u32 - 1 {
                    let k = i * 2;
                    mesh.add_triangle(k, k + 1, k + 2);
                    mesh.add_triangle(k + 1, k + 3, k + 2);
                }
                c.painter.add(egui::Shape::mesh(mesh));
            }
            if run.len() > 1 {
                if glow {
                    neon(c, run, width, color);
                } else {
                    c.path(run, width, color);
                }
            } else {
                c.circle(run[0].0, run[0].1, width * 0.6, color);
            }
        }
        runs.last()
            .and_then(|run| run.last().copied())
            .filter(|p| p.0 >= rect[0] + rect[2] * (1. - 2.5 / seconds))
    }

    /// 没有上限的读数（网速、磁盘）按最近一分钟的峰值定刻度，并留下限，空闲时曲线贴底。
    fn throughput_scale(&self, value: impl Fn(&Reading) -> [Option<f32>; 2], floor: f32) -> f32 {
        let a = self.peak(|r| value(r)[0], 60.).unwrap_or(0.);
        let b = self.peak(|r| value(r)[1], 60.).unwrap_or(0.);
        (a.max(b) * 1.15).max(floor)
    }

    /// 逐核：每个逻辑处理器一根柱。`rich` 时每根是一只小玻璃液位，否则是简洁的渐变柱（常驻用）。
    /// 核数太多时相邻的核合并成一根（取平均）。
    fn core_bars(&self, c: &Card, rect: [f32; 4], max_cols: usize, rich: Option<f64>) -> bool {
        let [x, y, w, h] = rect;
        let loads = &self.performance.latest.cores;
        let group = loads.len().div_ceil(max_cols).max(1);
        let cols: Vec<f32> = if loads.is_empty() {
            vec![0.; 8]
        } else {
            loads.chunks(group).map(|g| g.iter().sum::<f32>() / g.len() as f32).collect()
        };
        let slot = w / cols.len() as f32;
        let bar = (slot * 0.62).max(1.5);
        let ctx = c.ui.ctx().clone();
        // 每根柱最近 10 秒的峰值，画成柱里的一道短横线，看得出刚才冲到过多高。
        let peaks: Vec<f32> = if rich.is_some() {
            let now = Instant::now();
            let mut peaks = vec![0f32; cols.len()];
            for (at, sample) in &self.performance.history {
                if now.saturating_duration_since(*at).as_secs_f32() > 10. || sample.cores.len() != loads.len() {
                    continue;
                }
                for (i, g) in sample.cores.chunks(group).enumerate().take(peaks.len()) {
                    peaks[i] = peaks[i].max(g.iter().sum::<f32>() / g.len() as f32);
                }
            }
            peaks
        } else {
            Vec::new()
        };
        let mut any_moving = false;
        for (i, load) in cols.iter().enumerate() {
            let bx = x + slot * i as f32 + (slot - bar) / 2.;
            match rich {
                Some(t) => {
                    let (shown, vel, moving) = step_tank_spring(
                        &ctx,
                        egui::Id::new(("perf-tank-core-spring", i)),
                        *load,
                        t,
                        c.live,
                    );
                    any_moving |= moving;
                    let color = if shown >= 85. { mix(CPU_COLOR, HOT, ((shown - 85.) / 15.).clamp(0., 1.)) } else { CPU_COLOR };
                    tank(c, [bx, y, bar, h], Some(shown), vel, color, t, 11 + i as u32 * 7);
                    let peak = peaks.get(i).copied().unwrap_or(0.).max(shown);
                    if peak - shown > 3. && h > 12. {
                        let py = y + h - (h * peak / 100.).clamp(1.5, h - 1.5);
                        c.seg((bx + 1.2, py), (bx + bar - 1.2, py), 1.2, alpha(mix(color, Color32::WHITE, 0.5), 0.75));
                    }
                }
                None => {
                    let f = (load / 100.).clamp(0., 1.);
                    c.fill(bx, y, bar, h, bar / 2., Color32::from_rgb(30, 38, 40));
                    if f > 0.01 {
                        let lh = (h * f).max(bar);
                        c.vgrad(bx, y + h - lh, bar, lh, bar / 2., mix(CPU_COLOR, Color32::WHITE, 0.35), alpha(CPU_COLOR, 0.55));
                    }
                }
            }
        }
        any_moving
    }

    // ---------- 常驻：顶部岛 ----------

    pub(crate) fn paint_performance_bar(&self, c: &Card, x: f32) {
        self.paint_performance_style(c, x, self.settings.performance_bar, &self.settings.performance_metric_order, self.network_online);
    }
    fn paint_performance_style(&self, c: &Card, x: f32, style: BarStyle, order: &[Metric], network_online: bool) {
        let r = &self.performance.latest;
        match style {
            BarStyle::Custom => {
                let mask = BarStyle::effective_mask(
                    if c.live { self.live_performance_metrics() } else { self.settings.performance_visible_metrics() },
                    network_online,
                );
                if mask == 0 {
                    return;
                }
                let mut left = x - style.width_for(mask, order, network_online) / 2.;
                for column in BarStyle::custom_columns(mask, order) {
                    let width = column.width();
                    let box_x = left + 2.0;
                    let box_w = (width - 4.0).max(8.0);
                    let CustomColumn(first, second) = column;
                    if let Some(second) = second {
                        let pairs = [(first, 9.5), (second, 21.)];
                        let gap = 4.0_f32;
                        let inner_w = (box_w - 8.0).max(16.0);
                        let mut max_lbl = 0.0_f32;
                        let mut raw_rows = Vec::with_capacity(2);
                        for (m, y) in pairs {
                            let label = m.rate_label().unwrap_or_else(|| resident_metric_label(m, r));
                            let value = resident_value(m, r);
                            let lw = c.text_w(label, 8.5, W::Semibold);
                            max_lbl = max_lbl.max(lw);
                            raw_rows.push((m, y, label, value));
                        }
                        let lbl_scale = if max_lbl > inner_w * 0.56 {
                            (inner_w * 0.56 / max_lbl.max(1.0)).clamp(0.72, 1.0)
                        } else {
                            1.0
                        };
                        let lbl_size = 8.5 * lbl_scale;
                        let actual_max_lbl = max_lbl * lbl_scale;
                        let val_avail = (inner_w - actual_max_lbl - gap).max(12.0);
                        let mut max_val = 0.0_f32;
                        let mut rows = Vec::with_capacity(2);
                        for (m, y, label, value) in raw_rows {
                            let size = 9.0 * (val_avail / c.text_w(&value, 9.0, W::Bold).max(1.0)).min(1.0);
                            let vw = c.text_w(&value, size, W::Bold);
                            max_val = max_val.max(vw);
                            rows.push((m, y, label, value, size));
                        }
                        let group_w = (actual_max_lbl + gap + max_val).min(inner_w);
                        let group_left = box_x + (box_w - group_w) * 0.5;
                        for (m, y, label, value, size) in rows {
                            c.centered_text(group_left, y, label, lbl_size, W::Semibold, metric_color(m), H::Left);
                            c.centered_text(group_left + group_w, y, &value, size, W::Bold, INK, H::Right);
                        }
                    } else {
                        let cx = box_x + box_w / 2.;
                        let label = resident_metric_label(first, r);
                        let value = resident_value(first, r);
                        let inner_w = (box_w - 8.0).max(12.0);
                        let lbl_size = 8.0 * (inner_w / c.text_w(label, 8.0, W::Semibold).max(1.0)).min(1.0);
                        let val_size = 11.5 * (inner_w / c.text_w(&value, 11.5, W::Bold).max(1.0)).min(1.0);
                        c.centered_text(cx, 8.5, label, lbl_size, W::Semibold, metric_color(first), H::Center);
                        c.centered_text(cx, 20.5, &value, val_size, W::Bold, INK, H::Center);
                    }
                    left += width;
                }
            }
            BarStyle::Gauges | BarStyle::Dashboard => {
                let dashboard = style == BarStyle::Dashboard;
                let left_edge = x - style.width_for(self.settings.performance_visible_metrics(), order, network_online) / 2.;
                if dashboard {
                    self.plot(c, |s| s.cpu, [left_edge, 8., 26., 14.], 16., 100., CPU_COLOR, 1.4, 0.35, false, false);
                    let rate_col_w = 64.0_f32;
                    let _ = network_online;
                    for (j, rates) in Metric::RATE_PAIRS.into_iter().enumerate() {
                        let left = left_edge + 178. + j as f32 * rate_col_w;
                        paint_rate_column(c, left, rate_col_w, rates, r);
                    }
                }
                for i in 0..3 {
                    let left = left_edge + if dashboard { 30. } else { 1. } + i as f32 * 49.;
                    let value = metric(r, i);
                    gauge(c, left + 8., 15., 7., 2.2, value, COLORS[i], false);
                    c.centered_text(left + 8., 15., LETTERS[i], 7.5, W::Bold, COLORS[i], H::Center);
                    let text = percent(value);
                    let size = 11. * (27. / c.text_w(&text, 11., W::Bold).max(1.)).min(1.);
                    c.centered_text(left + 19., 15., &text, size, W::Bold, INK, H::Left);
                }
            }
            BarStyle::Cores => {
                let left = x - BarStyle::Cores.width(0, &[]) / 2.;
                c.centered_text(left + 2., 8.5, "CPU", 8., W::Semibold, CPU_COLOR, H::Left);
                let text = percent(r.cpu);
                let size = 12. * (35. / c.text_w(&text, 12., W::Bold).max(1.)).min(1.);
                c.centered_text(left + 2., 20.5, &text, size, W::Bold, INK, H::Left);
                self.core_bars(c, [left + 40., 6., 64., 18.], 16, None);
            }
            BarStyle::Pulse => {
                c.centered_text(x - 38., 8.5, "CPU", 8., W::Semibold, CPU_COLOR, H::Left);
                let text = percent(r.cpu);
                let size = 12. * (32. / c.text_w(&text, 12., W::Bold).max(1.)).min(1.);
                c.centered_text(x - 38., 20.5, &text, size, W::Bold, INK, H::Left);
                c.seg((x - 3., 22.5), (x + 37., 22.5), 1., GRID);
                if let Some(p) = self.plot(c, |s| s.cpu, [x - 3., 7., 40., 15.], 16., 100., CPU_COLOR, 1.5, 0.4, false, false) {
                    c.circle(p.0, p.1, 1.8, CPU_COLOR);
                }
            }
            BarStyle::Network => {
                // 上行在顶、下行在底，按实际文本宽度紧凑居中排布箭头与速率，绝不重叠
                let arrow_w = Metric::RATE_PAIRS[0]
                    .into_iter()
                    .map(|m| c.text_w(m.rate_label().unwrap(), 9.5, W::Bold))
                    .fold(8.0_f32, f32::max);
                let gap = 3.5_f32;
                let max_group_w = 50.0_f32;
                let val_avail = (max_group_w - arrow_w - gap).max(16.0);
                let mut max_vw = 0.0_f32;
                let mut vals = Vec::with_capacity(2);
                for m in Metric::RATE_PAIRS[0] {
                    let val = resident_value(m, r);
                    let size = 9.5 * (val_avail / c.text_w(&val, 9.5, W::Bold).max(1.0)).min(1.0);
                    max_vw = max_vw.max(c.text_w(&val, size, W::Bold));
                    vals.push((m, val, size));
                }
                let group_w = (arrow_w + gap + max_vw).min(max_group_w);
                let group_left = x - group_w * 0.5;
                for (i, (metric, val, size)) in vals.into_iter().enumerate() {
                    let cy = 9.5 + i as f32 * 11.0;
                    c.centered_text(group_left, cy, metric.rate_label().unwrap(), 9.5, W::Bold, metric_color(metric), H::Left);
                    c.centered_text(group_left + group_w, cy, &val, size, W::Bold, INK, H::Right);
                }
            }
        }
    }
    pub(crate) fn performance_bar(&mut self, c: &Card, x: f32) {
        self.paint_performance_bar(c, x);
        let width = self.performance_bar_width();
        if width <= 0.0 {
            return;
        }
        if c.hit(x - width / 2., 0., width, 30., "performance-open")
            .clicked()
        {
            // 点常驻指标是重新打开：从设置里的起始页开始。
            self.performance.view = None;
            self.show_page(PERFORMANCE_PAGE);
        }
    }

    // ---------- 常驻：侧边停靠 ----------

    pub(crate) fn side_performance(&mut self, c: &Card, x: f32, y: f32, height: f32) {
        if height <= 0.0 {
            return;
        }
        // 和横条用同一套元素：带字母的小圆环、CPU 标签加读数、负载曲线、彩色箭头加白色读数，只是竖着排。
        let r = self.performance.latest.clone();
        let top = y - height / 2.;
        // 一只小圆环：环里是 C / G / M，下面是百分比。
        let ring = |c: &Card, cy: f32, i: usize| {
            let value = metric(&r, i);
            gauge(c, x, cy, 7., 2.2, value, COLORS[i], false);
            c.centered_text(x, cy, LETTERS[i], 7.5, W::Bold, COLORS[i], H::Center);
            c.centered_text(x, cy + 14., &percent(value), 9., W::Bold, INK, H::Center);
        };
        // 两行读数：左边彩色标签，右边白色数值，数值放不下时缩小字号。
        let pair = |c: &Card, cy: f32, rates: [Metric; 2]| {
            for (i, m) in rates.into_iter().enumerate() {
                let row = cy + i as f32 * 11.;
                let lbl = m.rate_label().unwrap();
                let lw = c.text_w(lbl, 7.5, W::Bold);
                let value = resident_value(m, &r).replace("B/s", "").replace(' ', "");
                let avail = (31. - lw - 2.).max(12.);
                let size = 8.5 * (avail / c.text_w(&value, 8.5, W::Bold).max(1.)).min(1.);
                c.centered_text(x - 15., row, lbl, 7.5, W::Bold, metric_color(m), H::Left);
                c.centered_text(x + 16., row, &value, size, W::Bold, INK, H::Right);
            }
        };
        let cpu_label = |c: &Card, top: f32| {
            c.centered_text(x, top + 6., "CPU", 7.5, W::Semibold, CPU_COLOR, H::Center);
            c.centered_text(x, top + 17., &percent(r.cpu), 10., W::Bold, INK, H::Center);
        };
        match self.settings.performance_bar {
            BarStyle::Custom => {
                let mask = self.live_performance_metrics();
                let mut top = top;
                for CustomColumn(first, second) in BarStyle::custom_side_rows(mask, &self.settings.performance_metric_order) {
                    if let Some(second) = second {
                        pair(c, top + 6., [first, second]);
                    } else {
                        let label = resident_metric_label(first, &r);
                        let value = resident_value(first, &r).replace(' ', "");
                        let lbl_size = 7.5 * (30. / c.text_w(label, 7.5, W::Semibold).max(1.)).min(1.);
                        let size = 10. * (30. / c.text_w(&value, 10., W::Bold).max(1.)).min(1.);
                        c.centered_text(x, top + 6., label, lbl_size, W::Semibold, metric_color(first), H::Center);
                        c.centered_text(x, top + 16., &value, size, W::Bold, INK, H::Center);
                    }
                    top += 23.;
                }
            }
            BarStyle::Gauges => {
                for i in 0..3 {
                    ring(c, top + 9. + i as f32 * 30., i);
                }
            }
            BarStyle::Dashboard => {
                self.plot(c, |s| s.cpu, [x - 14., top + 3., 28., 12.], 16., 100., CPU_COLOR, 1.4, 0.35, false, false);
                c.seg((x - 12., top + 19.), (x + 12., top + 19.), 1., GRID);
                for i in 0..3 {
                    ring(c, top + 31. + i as f32 * 30., i);
                }
                c.seg((x - 12., top + 112.), (x + 12., top + 112.), 1., GRID);
                pair(c, top + 120., Metric::RATE_PAIRS[0]);
                pair(c, top + 145., Metric::RATE_PAIRS[1]);
            }
            BarStyle::Cores => {
                cpu_label(c, top);
                self.core_bars(c, [x - 13., top + 27., 26., 16.], 6, None);
            }
            BarStyle::Pulse => {
                cpu_label(c, top);
                c.seg((x - 14., top + 43.), (x + 14., top + 43.), 1., GRID);
                if let Some(p) = self.plot(c, |s| s.cpu, [x - 14., top + 27., 28., 15.], 16., 100., CPU_COLOR, 1.5, 0.4, false, false) {
                    c.circle(p.0, p.1, 1.8, CPU_COLOR);
                }
            }
            BarStyle::Network => {
                pair(c, top + 11., Metric::RATE_PAIRS[0]);
            }
        }
        if c.hit(x - 16., y - height / 2., 32., height, "side-performance")
            .clicked()
        {
            // 点常驻指标是重新打开：从设置里的起始页开始。
            self.performance.view = None;
            self.show_page(PERFORMANCE_PAGE);
        }
    }

    // ---------- 展开页 ----------

    pub(crate) fn page_performance(&mut self, c: &Card) {
        let ctx = c.ui.ctx().clone();
        let t = ctx.input(|i| i.time);
        let view = self.performance_view();
        // 换到别的详情页时程序列表回到顶部；同一页收起再展开还停在原处。
        if view != self.performance.list_view {
            self.performance.list_view = view;
            self.performance.list_first = 0;
        }
        self.performance.list_first = self.performance.list_first.min(self.performance_list_max());
        // 总览 ↔ 详情切换时整页交叉淡入，并有一点缩放，像推进去 / 退出来。
        let depth = ctx.animate_bool_with_time(egui::Id::new("performance-depth"), view != View::Overview, 0.26);
        let r = self.performance.latest.clone();
        let mut spring_moving = false;
        if depth < 1. {
            let k = 1. - depth;
            let layer = c.faded(k * k).scaled(209.5, PAGE_H / 2., 1. + 0.04 * depth);
            let layer = if view == View::Overview { layer } else { layer.ghost() };
            spring_moving |= self.performance_overview(&layer, &r, t);
        }
        if depth > 0. {
            let layer = c.faded(depth * depth).scaled(209.5, PAGE_H / 2., 0.96 + 0.04 * depth);
            let layer = if view == View::Overview { layer.ghost() } else { layer };
            // 退回总览的途中仍然画上一个详情页。
            let shown = if view == View::Overview { self.performance.last_detail } else { view };
            self.performance_detail(&layer, shown, &r, t);
        }
        if c.live {
            ctx.request_repaint_after(if spring_moving { SHIMMER_ACTIVE } else { SHIMMER });
        }
        if view != View::Overview {
            self.performance.last_detail = view;
        }
    }

    // ---------- 总览 ----------

    fn capacity_compact(value: Option<(u64, u64)>) -> String {
        value.map_or_else(|| "—".into(), |(used, total)| {
            let (u, t) = (used as f64 / GB, total as f64 / GB);
            if t >= 100. { format!("{u:.0}/{t:.0} GB") } else { format!("{u:.1}/{t:.1} GB") }
        })
    }

    fn compact_gpu_name(raw: &str) -> String {
        let stripped = raw
            .replace("(R)", "")
            .replace("(TM)", "")
            .replace("®", "")
            .replace("™", "")
            .replace("Intel ", "")
            .replace("NVIDIA ", "")
            .replace("AMD ", "");
        let collapsed: String = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
        collapsed.strip_suffix(" GPU").unwrap_or(&collapsed).to_string()
    }

    fn performance_overview(&mut self, c: &Card, r: &Reading, t: f64) -> bool {
        let ctx = c.ui.ctx().clone();
        // ---- CPU、显卡、内存：大数字 + 读数柱 + 一分钟曲线，底部一条各自的「构成」 ----
        let monitor_temperature = self.settings.performance_temperature;
        let cpu_temp = r.cpu_temp.filter(|_| monitor_temperature);
        let gpu_temp = r.gpu_temp.filter(|_| monitor_temperature);
        let cpu_sub = match (cpu_temp, r.cpu_mhz) {
            (Some(temp), Some(mhz)) => format!("{temp:.0}°C · {:.1} GHz", mhz / 1000.),
            (Some(temp), None) => temperature(Some(temp)),
            (None, Some(mhz)) => format!("{:.2} GHz", mhz / 1000.),
            (None, None) => String::new(),
        };
        let subs = [
            cpu_sub,
            gpu_temp.map(|v| format!("{v:.0} °C")).unwrap_or_else(|| Self::compact_gpu_name(&r.gpu_name)),
            Self::capacity_compact(r.memory),
        ];
        let (parts, _) = memory_parts(r);
        let (used, total) = r.memory.unwrap_or((0, 0));
        // 核显几乎没有专用显存（几十到一两百 MB），这时总览改看共享显存。
        let integrated = r.shared_memory.is_some() && r.video_memory.is_none_or(|(_, total)| total < 512 * 1048576);
        let vram = if integrated { r.shared_memory } else { r.video_memory };
        let rows = [
            ("逻辑处理器", if r.cores.is_empty() { "—".to_string() } else { r.cores.len().to_string() }),
            (if integrated { "共享显存" } else { "专用显存" }, Self::capacity_compact(vram)),
            ("可用", r.memory.map_or_else(|| "—".into(), |_| bytes(total.saturating_sub(used)))),
        ];
        let mut any_moving = false;
        for (i, view) in [View::Cpu, View::Gpu, View::Memory].into_iter().enumerate() {
            let [x, y, w, _] = top_card(i);
            let color = COLORS[i];
            let value = metric(r, i);
            let hover = self.overview_card_frame(c, overview_card(view), view, view.key(), color);
            c.circle(x + 12., y + 15., 2.4, color);
            c.centered_text(x + 19., y + 15., view.label(), 10., W::Regular, mix(MUTED, INK, hover), H::Left);
            if let Some(p) = self.peak(|s| metric(s, i), 60.) {
                c.centered_text(x + w - 10., y + 15., &format!("峰值 {p:.0}%"), 8.5, W::Regular, FAINT, H::Right);
            }
            let (shown, tank_vel) = match value {
                Some(v) => {
                    let (sv, vel, mv) = step_tank_spring(&ctx, egui::Id::new(("perf-tank-top-spring", i)), v, t, c.live);
                    any_moving |= mv;
                    (Some(sv), vel)
                }
                None => (None, 0.0),
            };
            match shown {
                Some(v) => {
                    let nw = c.text(x + 11., y + 54., &format!("{v:.0}"), 26., W::Bold, INK, H::Left);
                    c.text(x + 12.5 + nw, y + 54., "%", 11., W::Semibold, MUTED, H::Left);
                }
                None => {
                    c.text(x + 11., y + 54., "—", 26., W::Bold, FAINT, H::Left);
                }
            }
            let sub_color = temperature_color([cpu_temp, gpu_temp, None][i]);
            let sub_color = if sub_color == INK { MUTED } else { sub_color };
            let sub_w = w - if i == 0 { 41. } else { 43. };
            c.text(x + 11., y + 69., &c.fit(&subs[i], 9.0, W::Regular, sub_w), 9.0, W::Regular, sub_color, H::Left);
            self.plot(c, |s| metric(s, i), [x + 10., y + 74., w - 50., 16.], 60., 100., color, 1.1, 0.22, false, true);
            tank(c, [x + w - 29., y + 25., 19., 65.], shown, tank_vel, color, t, 3 + i as u32 * 131);
            let (label, amount) = &rows[i];
            let amt_fit = c.fit(amount, 8.3, W::Bold, (w - 46.).max(32.));
            let amt_w = c.text_w(&amt_fit, 8.3, W::Bold);
            let max_lbl_w = (w - 24. - amt_w).max(24.);
            c.text(x + 11., y + 104., &c.fit(label, 8.5, W::Regular, max_lbl_w), 8.5, W::Regular, MUTED, H::Left);
            c.text(x + w - 10., y + 104., &amt_fit, 8.3, W::Bold, INK, H::Right);
            let strip = [x + 10., y + 109., w - 20., 16.];
            match i {
                0 => {
                    any_moving |= self.core_bars(c, strip, 16, Some(t));
                }
                1 => glass_bar(c, strip, &[(share(vram).unwrap_or(0.), color)], None, r.gpu.unwrap_or(0.) / 100., t, 5, "overview-vram"),
                _ => {
                    let whole = total.max(1) as f32;
                    glass_bar(c, strip, &parts.map(|(_, n, col)| (n as f32 / whole, col)), None, r.ram().unwrap_or(0.) / 100., t, 17, "overview-memory");
                }
            }
        }
        // ---- 磁盘、网络：窄条，两项读数一行，背后垫一层淡淡的一分钟曲线 ----
        for (j, view) in [View::Disk, View::Network].into_iter().enumerate() {
            let [x, y, w, h] = io_card(j);
            let color = view_color(view);
            let hover = self.overview_card_frame(c, overview_card(view), view, view.key(), color);
            let read = move |s: &Reading| if j == 0 { s.disk } else { s.network };
            let (labels, note, floor) = if j == 0 {
                (["读", "写"], r.disk_active.map(|a| format!("活动 {a:.0}%")), 1e6)
            } else {
                (["↓", "↑"], r.link_speed.map(link), 64e3)
            };
            let max = self.throughput_scale(read, floor);
            let chart = c.clipped(x + 6., y + 1., w - 12., h - 3.);
            self.plot(&chart, move |s| sum2(read(s)), [x + 6., y + 18., w - 12., h - 21.], 60., max * 2., alpha(color, 0.35 + 0.3 * hover), 1., 0.12, false, false);
            c.circle(x + 12., y + 14., 2.4, color);
            c.centered_text(x + 19., y + 14., view.label(), 10., W::Regular, mix(MUTED, INK, hover), H::Left);
            if let Some(note) = note {
                c.centered_text(x + w - 10., y + 14., &note, 8.5, W::Regular, FAINT, H::Right);
            }
            let values = read(r);
            for k in 0..2 {
                let left = x + 11. + k as f32 * (w - 18.) / 2.;
                let tint = if k == 0 { color } else { secondary(color) };
                let lw = c.text(left, y + 36., labels[k], 9.5, W::Bold, tint, H::Left);
                c.text(left + lw + 5., y + 36., &speed(values[k]), 11., W::Bold, if values[k].is_some() { INK } else { FAINT }, H::Left);
            }
        }
        // ---- 程序：左右两栏，一栏看谁最占 CPU、一栏看谁最占内存，各自只有一个读数 ----
        self.programs_table(c, r);
        any_moving
    }

    /// 总览底部的程序区：「CPU 最高」和「内存最多」并排，每栏前四名。
    /// 每行背后一条淡淡的液位条，长度是它占本栏第一名的比例；不需要排序，也不跳转。
    fn programs_table(&self, c: &Card, r: &Reading) {
        let [x, y, w, h] = APP_CARD;
        c.fill(x, y, w, h, 11., SURFACE);
        c.stroke(x + 0.5, y + 0.5, w - 1., h - 1., 10.5, 1., alpha(INK, 0.06));
        let half = (w - 1.) / 2.;
        c.seg((x + half + 0.5, y + 12.), (x + half + 0.5, y + h - 12.), 0.8, GRID);
        let columns: [(&str, View, &[Process], Box<dyn Fn(&Process) -> (f32, String)>); 2] = [
            ("CPU 最高", View::Cpu, &r.by_cpu, Box::new(|p: &Process| (p.cpu, format!("{:.1}%", p.cpu)))),
            ("内存最多", View::Memory, &r.by_memory, Box::new(|p: &Process| (p.memory as f32, bytes(p.memory)))),
        ];
        for (column, (title, view, list, value)) in columns.into_iter().enumerate() {
            let color = view_color(view);
            let left = x + column as f32 * (half + 1.) + 10.;
            let right = left + half - 20.;
            c.circle(left + 2.5, y + 13., 2.4, color);
            c.centered_text(left + 9., y + 13., title, 9., W::Regular, MUTED, H::Left);
            if list.is_empty() {
                c.text(left, y + 44., "正在统计…", 9.5, W::Regular, FAINT, H::Left);
                continue;
            }
            let top = value(&list[0]).0.max(0.001);
            for (i, program) in list.iter().take(4).enumerate() {
                let row_y = y + 24. + i as f32 * 21.;
                let (amount, text) = value(program);
                let share = (amount / top).clamp(0.04, 1.);
                // 液位条：从左边长出来，越靠后的名次越淡。
                let k = 1. - i as f32 * 0.16;
                let lw = (right - left + 6.) * share;
                c.hgrad(left - 3., row_y, lw, 18., 5., alpha(color, 0.05 * k), alpha(color, 0.20 * k));
                c.seg((left - 3. + lw - 0.7, row_y + 4.), (left - 3. + lw - 0.7, row_y + 14.), 1.2, alpha(mix(color, Color32::WHITE, 0.4), 0.8 * k));
                let base = row_y + 13.;
                program_icon(c, left, base - 10.5, 13., program, color);
                let tw = c.text_w(&text, 9.5, W::Bold);
                program_name(c, (left + 18., base), right - left - 24. - tw, 9.5, program, (column, i));
                c.text(right, base, &text, 9.5, W::Bold, INK, H::Right);
            }
        }
    }

    /// 总览卡片的底板与交互：悬停时浮起、描上主色并在底边亮起一道光；点击进入对应详情。返回悬停程度。
    fn overview_card_frame(&mut self, c: &Card, rect: [f32; 4], view: View, key: &str, color: Color32) -> f32 {
        let [x, y, w, h] = rect;
        let response = c.hit(x, y, w, h, ("performance-card", key)).on_hover_cursor(egui::CursorIcon::PointingHand);
        let (hover, press) = c.hover_t(&response);
        c.fill(x, y, w, h, 11., mix(SURFACE, RAISED, hover * 0.8));
        c.vgrad(x, y, w, h, 11., alpha(color, 0.), alpha(color, 0.035 + 0.03 * hover));
        c.stroke(x + 0.5, y + 0.5, w - 1., h - 1., 10.5, 1., alpha(color, 0.12 + 0.45 * hover));
        if hover > 0. {
            c.glow(x + w / 2., y + h, w * 0.55, alpha(color, 0.18 * hover));
            c.seg((x + 14., y + h - 0.8), (x + w - 14., y + h - 0.8), 1.2, alpha(color, 0.7 * hover));
        }
        if press > 0. {
            c.fill(x, y, w, h, 11., Color32::from_white_alpha((press * 10.) as u8));
        }
        if response.clicked() {
            self.performance.view = Some(view);
        }
        hover
    }

    // ---------- 详情 ----------

    fn performance_detail(&mut self, c: &Card, view: View, r: &Reading, t: f64) {
        let fade = self.performance_tabs(c, view);
        self.performance_back(c);
        let body = c.faded(fade);
        let color = view_color(view);
        body.seg((151., 92.), (151., BODY_BOTTOM), 0.8, GRID);
        match view {
            View::Cpu | View::Overview => self.performance_cpu(&body, r, color, t),
            View::Gpu => self.performance_gpu(&body, r, color, t),
            View::Memory => self.performance_memory(&body, r, color, t),
            View::Disk => self.performance_disk(&body, r, color, t),
            View::Network => self.performance_network(&body, r, color),
        }
    }

    /// 标题左侧的返回胶囊：回到总览（不与长语种标题重叠）。
    fn performance_back(&mut self, c: &Card) {
        let [x, y, w, h] = if cfg!(test) { BACK } else { [37.0, 10.0, 21.0, 18.0] };
        let response = c.hit(x, y - 3., w, h + 6., "performance-back").on_hover_text(crate::locale::tx("返回总览"));
        let (hover, _) = c.hover_t(&response);
        c.fill(x, y, w, h, h / 2., mix(Color32::from_rgb(30, 30, 33), RAISED, hover));
        let ink = mix(Color32::from_gray(150), INK, hover);
        let (cx, cy) = (x + w / 2. - 0.5, y + h / 2.);
        c.path(&[(cx + 2., cy - 4.), (cx - 2., cy), (cx + 2., cy + 4.)], 1.6, ink);
        if response.clicked() {
            self.performance.view = Some(View::Overview);
        }
    }

    /// 页签条：五个页签，每个带名称、读数和一分钟迷你曲线；选中底板随页签滑动。
    fn performance_tabs(&mut self, c: &Card, view: View) -> f32 {
        let ctx = c.ui.ctx().clone();
        let current = View::DETAILS.iter().position(|v| *v == view).unwrap_or(0);
        let slide = ctx.animate_value_with_time(egui::Id::new("performance-tab-slide"), current as f32, 0.22);
        let r = self.performance.latest.clone();
        let w = tab_w();
        let sx = LEFT + slide * (w + TAB_GAP);
        let accent = view_color(view);
        c.fill(sx, TAB_Y, w, TAB_H, 9., RAISED);
        c.stroke(sx + 0.5, TAB_Y + 0.5, w - 1., TAB_H - 1., 8.5, 1., alpha(accent, 0.5));
        // 选中页签只在自己底边亮一道线，不往下面的大环上漏光。
        c.seg((sx + 12., TAB_Y + TAB_H - 1.), (sx + w - 12., TAB_Y + TAB_H - 1.), 1.2, alpha(accent, 0.7));
        for (i, tab) in View::DETAILS.into_iter().enumerate() {
            let x = LEFT + i as f32 * (w + TAB_GAP);
            let color = view_color(tab);
            let response = c.hit(x, TAB_Y, w, TAB_H, ("performance-view", i));
            let (hover, _) = c.hover_t(&response);
            let on = (1. - (slide - i as f32).abs()).clamp(0., 1.);
            if on < 0.99 {
                c.fill(x, TAB_Y, w, TAB_H, 9., alpha(mix(SURFACE, RAISED, hover * 0.6), 1. - on));
            }
            c.circle(x + 9., TAB_Y + 11., 2.2, color);
            c.centered_text(x + 15., TAB_Y + 11., tab.label(), 9., W::Regular, mix(MUTED, INK, on), H::Left);
            let (value, max, series): (String, f32, Box<dyn Fn(&Reading) -> Option<f32>>) = match tab {
                View::Gpu => (percent(r.gpu), 100., Box::new(|s: &Reading| s.gpu)),
                View::Memory => (percent(r.ram()), 100., Box::new(|s: &Reading| s.ram())),
                View::Disk => (speed(sum2(r.disk)), self.throughput_scale(|s| [sum2(s.disk), None], 1e6), Box::new(|s: &Reading| sum2(s.disk))),
                View::Network => (speed(r.network[0]), self.throughput_scale(|s| s.network, 64e3), Box::new(|s: &Reading| s.network[0])),
                View::Cpu | View::Overview => (percent(r.cpu), 100., Box::new(|s: &Reading| s.cpu)),
            };
            let size = if value.ends_with("/s") { 10.5 } else { 12.5 };
            c.text(x + 8., TAB_Y + 29., &c.fit(&value, size, W::Bold, w - 12.), size, W::Bold, INK, H::Left);
            self.plot(c, series, [x + 7., TAB_Y + 33., w - 14., 7.], 60., max, alpha(color, 0.5 + 0.5 * on), 1., 0.3 * on, false, false);
            if response.clicked() && i != current {
                self.performance.view = Some(tab);
            }
        }
        let fade = 1. - (slide - current as f32).abs().min(1.);
        if c.live && fade < 1. {
            ctx.request_repaint();
        }
        0.15 + 0.85 * fade
    }

    /// 左列大环：环表示占用，中心是数字和一行小字；数值变化时环平滑过渡。
    fn hero(&self, c: &Card, key: &str, value: Option<f32>, big: &str, unit: &str, color: Color32) {
        let ctx = c.ui.ctx().clone();
        let shown = value.map(|v| if c.live { ctx.animate_value_with_time(egui::Id::new(("performance-hero", key)), v, 0.45) } else { v });
        gauge(c, HERO_X, HERO_Y, HERO_R, 7., shown, color, true);
        let size = if big.chars().count() > 4 { 17. } else { 22. };
        c.centered_text(HERO_X, HERO_Y - 4., big, size, W::Bold, if value.is_some() { INK } else { FAINT }, H::Center);
        c.centered_text(HERO_X, HERO_Y + 15., unit, 9., W::Regular, MUTED, H::Center);
    }
    /// 左列大环下面的读数。
    fn hero_rows<'a>(&self, c: &Card, rows: impl IntoIterator<Item = (&'a str, String, Color32)>) {
        let items: Vec<_> = rows.into_iter().collect();
        let (start, step, label_sz, val_sz) = if items.len() <= 5 {
            (238.0_f32, 24.0_f32, 9.5_f32, 10.5_f32)
        } else {
            let span = (items.len().saturating_sub(1)).max(1) as f32;
            (230.0_f32, ((346.0 - 230.0) / span).min(20.5), 9.0_f32, 10.0_f32)
        };
        for (i, (label, value, ink)) in items.into_iter().enumerate() {
            let base = start + i as f32 * step;
            c.text(LEFT, base, label, label_sz, W::Regular, MUTED, H::Left);
            c.text(SIDE_R, base, &c.fit(&value, val_sz, W::Bold, 70.), val_sz, W::Bold, ink, H::Right);
        }
    }
    /// 右列小节标题：左侧名称，右侧补充说明。
    fn section(&self, c: &Card, y: f32, title: &str, note: &str, note_color: Color32) {
        c.text(COL_X, y, title, 9., W::Semibold, MUTED, H::Left);
        if !note.is_empty() {
            c.text(RIGHT, y, &c.fit(note, 9., W::Regular, COL_W - c.text_w(title, 9., W::Semibold) - 12.), 9., W::Regular, note_color, H::Right);
        }
    }
    /// 程序排行：图标、名称、发光细条和数值；悬停的行有一层底色。还没有数据时显示一行灰字。
    #[allow(clippy::too_many_arguments)]
    /// `scroll` 为 `Some(滚过的行数)` 时整张列表都画出来、裁在 `limit` 行的窗口里，右边一条细滚动条；否则只画前 `limit` 名。
    fn program_rows(&self, c: &Card, y: f32, limit: usize, programs: &[Process], scroll: Option<f32>, color: Color32, value: impl Fn(&Process) -> (f32, String)) {
        if programs.is_empty() {
            c.text(COL_X, y + 20., "正在统计…", 10., W::Regular, FAINT, H::Left);
            return;
        }
        let offset = scroll.unwrap_or(0.);
        let total = if scroll.is_some() { programs.len() } else { programs.len().min(limit) };
        let hovered = row_hover(c, y, limit, offset, total);
        let top = programs.first().map_or(1., |p| value(p).0.max(0.001));
        let outer = c;
        let window = c.clipped(COL_X - 6., y + 7., RIGHT - COL_X + 12., limit as f32 * ROW);
        let c = &window;
        for (i, program) in programs.iter().take(total).enumerate() {
            let base = y + 20. + (i as f32 - offset) * ROW;
            if base < y + 20. - ROW || base > y + 20. + limit as f32 * ROW {
                continue;
            }
            if hovered == Some(i) {
                c.fill(COL_X - 5., base - 13., COL_W + 10., 17., 5., RAISED);
            }
            let (amount, text) = value(program);
            let tint = mix(color, SURFACE, (i as f32 * 0.14).min(0.56));
            program_icon(c, COL_X, base - 10.5, 13., program, color);
            program_name(c, (COL_X + 19., base), 94., 10., program, ("detail", i));
            let bar_x = COL_X + 118.;
            let len = (50. * amount / top).clamp(2., 50.);
            c.fill(bar_x, base - 5., 50., 3., 1.5, alpha(color, 0.12));
            c.fill(bar_x, base - 5.5, len, 4., 2., alpha(tint, 0.25));
            c.fill(bar_x, base - 5., len, 3., 1.5, tint);
            c.circle(bar_x + len - 1.5, base - 3.5, 1.4, mix(tint, Color32::WHITE, 0.5));
            c.text(RIGHT, base, &text, 10., W::Bold, INK, H::Right);
        }
        // 细滚动条：轨道是窗口的高度，滑块长度是可见行占全部的比例。
        if scroll.is_some() && total > limit {
            let (track_y, track_h) = (y + 9., limit as f32 * ROW - 4.);
            let thumb = (track_h * limit as f32 / total as f32).max(12.);
            let at = track_y + (track_h - thumb) * (offset / (total - limit) as f32).clamp(0., 1.);
            let k = if hovered.is_some() { 0.75 } else { 0.4 };
            outer.fill(RIGHT + 7., track_y, 2., track_h, 1., alpha(INK, 0.06));
            outer.fill(RIGHT + 7., at, 2., thumb, 1., alpha(color, k));
        }
    }
    /// 60 秒霓虹面积图，带 50% 参考线和「现在」光点。
    fn trend(&self, c: &Card, value: impl Fn(&Reading) -> Option<f32>, max: f32, color: Color32, rect: [f32; 4]) {
        let [x, y, w, h] = rect;
        c.seg((x, y + h / 2.), (x + w, y + h / 2.), 0.6, GRID);
        c.seg((x, y + h), (x + w, y + h), 1., GRID);
        if let Some((x, y)) = self.plot(c, value, rect, 60., max, color, 1.5, 0.3, false, true) {
            c.glow(x, y, 9., alpha(color, 0.5));
            c.circle(x, y, 2.6, mix(color, Color32::WHITE, 0.3));
        }
    }
    /// 上下镜像图：第一项画在上半，第二项画在下半，两项共用一个刻度。
    fn mirror(&self, c: &Card, value: impl Fn(&Reading) -> [Option<f32>; 2] + Copy, max: f32, colors: [Color32; 2], height: f32) {
        let half = height / 2.;
        let mid = VIZ_Y + half;
        self.plot(c, move |s| value(s)[0], [COL_X, VIZ_Y, COL_W, half - 1.], 60., max, colors[0], 1.3, 0.32, false, true);
        self.plot(c, move |s| value(s)[1], [COL_X, mid + 1., COL_W, half - 1.], 60., max, colors[1], 1.1, 0.22, true, true);
        c.seg((COL_X, mid), (RIGHT, mid), 1., GRID);
    }

    fn performance_cpu(&self, c: &Card, r: &Reading, color: Color32, t: f64) {
        self.hero(c, "cpu", r.cpu, &percent(r.cpu), "占用", color);
        let user = r.cpu.zip(r.cpu_kernel).map(|(all, kernel)| (all - kernel).max(0.));
        let temperature_row = self.settings.performance_temperature.then(|| {
            let label = if r.cpu_package_temp { "封装温度" } else { "温度" };
            (label, temperature(r.cpu_temp), temperature_color(r.cpu_temp))
        });
        let power_row = ("封装功耗", resident_value(Metric::CpuPower, r), INK);
        let core_power_row = r.cpu_core_watts.map(|w| ("核心功耗", format!("{w:.1} W"), INK));
        let voltage_row = r.cpu_voltage.map(|v| ("核心电压", format!("{v:.3} V"), INK));
        self.hero_rows(
            c,
            temperature_row
                .into_iter()
                .chain(std::iter::once(power_row))
                .chain(core_power_row)
                .chain(voltage_row)
                .chain([
                    ("频率", r.cpu_mhz.map_or_else(|| "—".into(), |m| format!("{:.2} GHz", m / 1000.)), INK),
                    ("用户态", percent(user), INK),
                    ("内核态", percent(r.cpu_kernel), INK),
                ]),
        );
        let user_peak = self.peak(|s| s.cpu, 60.).map(|p| format!("峰值 {p:.0}%")).unwrap_or_default();
        self.section(c, VIZ_Y - 7., "最近一分钟", &user_peak, FAINT);
        self.trend(c, |s| s.cpu, 100., color, [COL_X, VIZ_Y, COL_W, 56.]);
        // 逐核只是一条窄窄的参考，不抢主图。
        let busiest = r.cores.iter().copied().reduce(f32::max).map(|v| format!("最忙的核 {v:.0}%")).unwrap_or_default();
        let title = if r.cores.is_empty() { "逻辑处理器".to_string() } else { format!("逻辑处理器 · {}", r.cores.len()) };
        self.section(c, 180., &title, &busiest, FAINT);
        self.core_bars(c, [COL_X, 186., COL_W, 26.], 32, Some(t));
        self.section(c, LIST_Y, "占用最高的程序", "", FAINT);
        let offset = self.list_offset(c, View::Cpu, r.by_cpu.len());
        self.program_rows(c, LIST_Y, LIST_ROWS, &r.by_cpu, Some(offset), color, |p| (p.cpu, format!("{:.1}%", p.cpu)));
    }

    fn performance_gpu(&self, c: &Card, r: &Reading, color: Color32, t: f64) {
        self.hero(c, "gpu", r.gpu, &percent(r.gpu), "占用", color);
        let temperature_row = self.settings.performance_temperature
            .then(|| ("温度", temperature(r.gpu_temp), temperature_color(r.gpu_temp)));
        let power_row = r.gpu_watts.map(|w| {
            use crate::performance::GpuPowerKind::*;
            let label = match r.gpu_power_kind {
                Some(Board) => "整卡功耗",
                Some(Package) => "显卡封装功耗",
                Some(Core) => "图形核心功耗",
                None => "显卡功耗",
            };
            (label, format!("{w:.1} W"), INK)
        });
        self.hero_rows(c, temperature_row.into_iter().chain(power_row).chain([
            ("专用显存", r.video_memory.map_or_else(|| "—".into(), |(used, _)| bytes(used)), INK),
            ("共享显存", r.shared_memory.map_or_else(|| "—".into(), |(used, _)| bytes(used)), INK),
            ("一分钟峰值", percent(self.peak(|s| s.gpu, 60.)), INK),
        ]));
        let peak = self.peak(|s| s.gpu, 60.).map(|p| format!("峰值 {p:.0}%")).unwrap_or_default();
        self.section(c, VIZ_Y - 7., "最近一分钟", &peak, FAINT);
        self.trend(c, |s| s.gpu, 100., color, [COL_X, VIZ_Y, COL_W, 56.]);
        // 引擎：3D、视频解码、视频编码、复制……各一行，同类取最忙的那个。
        let bar_x = COL_X + 50.;
        self.section(c, 180., "引擎", "", FAINT);
        let engines: Vec<_> = r.gpu_engines.iter().take(4).collect();
        if engines.is_empty() {
            c.text(COL_X, 198., "显卡驱动没有提供引擎信息", 9.5, W::Regular, FAINT, H::Left);
        }
        for (i, (label, load)) in engines.iter().enumerate() {
            let base = 198. + i as f32 * ROW;
            c.text(COL_X, base, label, 9.5, W::Regular, MUTED, H::Left);
            glass_bar(c, [bar_x, base - 10., RIGHT - 40. - bar_x, 12.], &[(load / 100., color)], None, load / 100., t, 41 + i as u32, &format!("gpu-engine-{label}"));
            c.text(RIGHT, base, &percent(Some(*load)), 9.5, W::Bold, INK, H::Right);
        }
        // 显存：专用（显卡自带）和共享（借用系统内存，核显主要用它）。
        let top = 198. + engines.len().max(1) as f32 * ROW + 8.;
        let name = if r.gpu_name.is_empty() { "显卡型号未知" } else { &r.gpu_name };
        c.text(COL_X, top, &c.fit(name, 9., W::Semibold, COL_W - 40.), 9., W::Semibold, color, H::Left);
        c.text(RIGHT, top, "显存", 9., W::Regular, FAINT, H::Right);
        for (i, (label, memory)) in [("专用", r.video_memory), ("共享", r.shared_memory)].into_iter().enumerate() {
            let base = top + 20. + i as f32 * ROW;
            c.text(COL_X, base, label, 9.5, W::Regular, MUTED, H::Left);
            glass_bar(c, [bar_x, base - 10., RIGHT - 78. - bar_x, 12.], &[(share(memory).unwrap_or(0.), color)], None, r.gpu.unwrap_or(0.) / 100., t, 5 + i as u32, ["vram", "shared-vram"][i]);
            c.text(RIGHT, base, &capacity(memory), 9.5, W::Bold, INK, H::Right);
        }
    }

    fn performance_memory(&self, c: &Card, r: &Reading, color: Color32, t: f64) {
        self.hero(c, "memory", r.ram(), &percent(r.ram()), "已用", color);
        let (used, total) = r.memory.unwrap_or((0, 0));
        let dram_power_row = r.dram_watts.map(|w| ("内存功耗", format!("{w:.1} W"), INK));
        self.hero_rows(
            c,
            [
                ("已用", r.memory.map_or_else(|| "—".into(), |_| bytes(used)), INK),
                ("可用", r.memory.map_or_else(|| "—".into(), |_| bytes(total.saturating_sub(used))), INK),
                ("缓存", r.memory.map_or_else(|| "—".into(), |_| bytes(memory_parts(r).0[2].1)), INK),
                ("总量", r.memory.map_or_else(|| "—".into(), |_| bytes(total)), INK),
            ]
            .into_iter()
            .chain(dram_power_row),
        );
        let (parts, free) = memory_parts(r);
        let whole = total.max(1) as f32;
        let bar = [COL_X, VIZ_Y - 1., COL_W, 28.];
        let legend_y = VIZ_Y + 44.;
        let legend_w = COL_W / 2.;
        let legend = |i: usize| (COL_X + (i % 2) as f32 * legend_w, legend_y + (i / 2) as f32 * 16.);
        // 只有悬停构成条本身时突出对应的一段，其余压暗，标题右侧换成这一段的大小；图例只跟着变暗，自己不响应。
        let pointer = c.ui.ctx().pointer_hover_pos().map(|p| c.to_local(p));
        let mut focus = None;
        // 「可用」= 缓存 + 空闲（缓存随时能让给程序用），在条上是已用之后的整段；悬停这一段时整段一起亮。
        let available = total.saturating_sub(used);
        let used_share = if c.live { c.ui.ctx().animate_value_with_time(egui::Id::new("performance-memory-available"), used as f32 / whole, 0.5) } else { used as f32 / whole };
        let mut available_hover = false;
        if let Some(p) = pointer.filter(|_| c.live) {
            if (bar[1]..bar[1] + bar[3]).contains(&p.y) && (bar[0]..bar[0] + bar[2]).contains(&p.x) {
                let at = (p.x - bar[0]) / bar[2];
                if at >= used_share {
                    available_hover = true;
                    focus = Some(2);
                } else {
                    let mut acc = 0.;
                    focus = parts.iter().position(|(_, n, _)| {
                        acc += *n as f32 / whole;
                        at < acc
                    });
                }
            }
        }
        // 悬停下面的某个程序：整条压暗，只点亮「程序」段里属于它的那一小截（按排行顺序从左往右排）。
        // 在列表里上下移动时亮块滑到下一个程序，不会先全亮再亮起。
        let programs = &r.by_memory;
        let offset = self.list_offset(c, View::Memory, programs.len());
        let hovered = row_hover(c, LIST_Y, LIST_ROWS, offset, programs.len());
        let ctx = c.ui.ctx().clone();
        // 刚移进列表时亮块直接出现在当前行，之后在行间移动才滑过去。
        let was = ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(egui::Id::new("performance-memory-span-on")), hovered.is_some()));
        let glide = if was { 0.14 } else { 0. };
        let span = hovered.map(|i| {
            let limit = parts[0].1 as f32 / whole;
            let before: u64 = programs[..i].iter().map(|p| p.memory).sum();
            let from = (before as f32 / whole).min(limit);
            let to = (from + programs[i].memory as f32 / whole).min(limit);
            let ease = |id: &str, v: f32| ctx.animate_value_with_time(egui::Id::new(("performance-memory-span", id)), v, glide);
            (ease("from", from), ease("to", to))
        });
        let note = match (hovered, focus) {
            (Some(i), _) => format!("{} {}", programs[i].display_name(), bytes(programs[i].memory)),
            (None, _) if available_hover => format!("可用 {}", bytes(available)),
            (None, Some(i)) => format!("{} {}", parts[i].0, bytes(parts[i].1)),
            (None, None) => format!("可用 {}", bytes(available)),
        };
        let focus = if hovered.is_some() { Some(0) } else { focus };
        self.section(c, VIZ_Y - 7., "内存构成", &note, if focus.is_some() { INK } else { FAINT });
        let energy = r.ram().unwrap_or(0.) / 100.;
        // 悬停「可用」时条本身不点亮任何一段：可用是余量，只用括号和一圈淡描边圈出来，和点亮某一段区分开。
        let bar_focus = if span.is_some() { Some(usize::MAX) } else if available_hover { None } else { focus };
        glass_bar(c, bar, &parts.map(|(_, n, col)| (n as f32 / whole, col)), bar_focus, energy, t, 17, "memory");
        if let Some((from, to)) = span {
            glass_span(c, bar, from, to, color, energy, t, 17);
        }
        // 条下方一道细括号标出「可用」那一整段（缓存 + 空闲）。悬停时已用部分轻轻压暗，
        // 可用段只描一圈淡淡的边、括号稍微提亮，不发光，比悬停程序、内核那种点亮要安静。
        let [bx, by, bw, bh] = bar;
        let a = bx + bw * used_share.clamp(0., 1.);
        if bx + bw - a > 6. {
            let cache = mix(RAM, NET, 0.75);
            let ink = alpha(cache, if available_hover { 0.85 } else { 0.55 });
            let y = by + bh + 5.;
            c.seg((a + 1., y), (bx + bw - 1., y), 1., ink);
            for x in [a + 1., bx + bw - 1.] {
                c.seg((x, y - 3.), (x, y + 0.5), 1., ink);
            }
            if available_hover {
                c.fill(bx + 1., by + 1., (a - bx - 1.).max(0.), bh - 2., 2., alpha(Color32::BLACK, 0.35));
                c.stroke(a + 0.5, by + 0.5, (bx + bw - a - 1.).max(0.), bh - 1., 2., 1., alpha(cache, 0.4));
            }
        }
        let rows = parts.iter().copied().chain([("空闲", free, Color32::from_rgb(58, 62, 70))]);
        for (i, (label, amount, col)) in rows.enumerate() {
            let (x, y) = legend(i);
            let dim = focus.is_some_and(|f| f != i) && !(available_hover && i == 3);
            c.circle(x + 3., y - 3.5, 2.5, if dim { alpha(col, 0.35) } else { col });
            c.text(x + 10., y, label, 9., W::Regular, if dim { FAINT } else { MUTED }, H::Left);
            c.text(x + legend_w - 10., y, &bytes(amount), 9., W::Bold, if dim { FAINT } else { INK }, H::Right);
        }
        let peak = self.peak(|s| s.ram(), 60.).map(|p| format!("峰值 {p:.0}%")).unwrap_or_default();
        self.section(c, 182., "最近一分钟", &peak, FAINT);
        self.trend(c, |s| s.ram(), 100., color, [COL_X, 188., COL_W, 28.]);
        self.section(c, LIST_Y, "占用内存最多的程序", "", FAINT);
        self.program_rows(c, LIST_Y, LIST_ROWS, &r.by_memory, Some(offset), color, |p| (p.memory as f32, bytes(p.memory)));
    }

    fn performance_disk(&self, c: &Card, r: &Reading, color: Color32, t: f64) {
        self.hero(c, "disk", r.disk_active, &percent(r.disk_active), "活动时间", color);
        self.hero_rows(c, [
            ("读取", speed(r.disk[0]), INK),
            ("写入", speed(r.disk[1]), INK),
            ("合计", speed(sum2(r.disk)), INK),
            ("一分钟峰值", speed(self.peak(|s| sum2(s.disk), 60.)), INK),
        ]);
        let max = self.throughput_scale(|s| s.disk, 1e6);
        self.section(c, VIZ_Y - 7., "读取 ↑   写入 ↓", &format!("刻度 {}", speed(Some(max))), FAINT);
        self.mirror(c, |s| s.disk, max, [color, secondary(color)], 56.);
        let more = r.volumes.len().saturating_sub(3);
        self.section(c, 180., "本地分区", &if more > 0 { format!("另有 {more} 个分区") } else { String::new() }, FAINT);
        if r.volumes.is_empty() {
            c.text(COL_X, 198., "正在统计…", 10., W::Regular, FAINT, H::Left);
        }
        let energy = r.disk_active.unwrap_or(0.) / 100.;
        for (i, volume) in r.volumes.iter().take(3).enumerate() {
            let base = 198. + i as f32 * ROW;
            let used = volume.used as f32 / volume.total.max(1) as f32;
            let tint = if used >= 0.9 { HOT } else { color };
            c.text(COL_X, base, &format!("{}:", volume.letter), 10., W::Bold, INK, H::Left);
            glass_bar(c, [COL_X + 20., base - 11., 112., 14.], &[(used, tint)], None, energy, t, 23 + i as u32, &format!("volume-{}", volume.letter));
            c.text(RIGHT, base, &capacity(Some((volume.used, volume.total))), 10., W::Bold, INK, H::Right);
        }
        // 读写最多的程序：按进程的读写字节数（含文件、管道等全部读写），和任务管理器的「磁盘」列口径不完全一样。
        let list_y = 198. + r.volumes.len().clamp(1, 3) as f32 * ROW + 6.;
        let limit = (((BODY_BOTTOM - 10. - (list_y + 20.)) / ROW).floor() as usize + 1).min(5);
        self.section(c, list_y, "读写最多的程序", "", FAINT);
        self.program_rows(c, list_y, limit, &r.by_io, None, color, |p| (p.io, speed(Some(p.io))));
    }

    fn performance_network(&self, c: &Card, r: &Reading, color: Color32) {
        // 环是对数刻度的速度表（1 KB/s 到 1 GB/s），中心显示上传速度。
        let dial = r.network[1].map(|rate| (rate.max(1e3) / 1e3).log10() / 6. * 100.);
        let busy = r
            .link_speed
            .zip(r.network[0].into_iter().chain(r.network[1]).reduce(f32::max))
            .map(|(link, rate)| (rate * 800. / link as f32).min(100.));
        let (big, unit) = speed_parts(r.network[1]);
        self.hero(c, "network", dial, &big, &format!("{unit} 上传"), secondary(color));
        self.hero_rows(c, [
            ("下载", speed(r.network[0]), INK),
            ("链路", r.link_speed.map_or_else(|| "—".into(), link), INK),
            ("链路占用", percent(busy), INK),
            ("一分钟峰值", speed(self.peak(|s| s.network[1], 60.)), INK),
        ]);
        let max = self.throughput_scale(|s| s.network, 64e3);
        self.section(c, VIZ_Y - 7., "上传 ↑   下载 ↓", &format!("刻度 {}", speed(Some(max))), FAINT);
        self.mirror(c, |s| [s.network[1], s.network[0]], max, [secondary(color), color], VIZ_H);
        self.section(c, LIST_Y, "网卡启用以来", "", FAINT);
        let both = r.net_total.map(|t| t[0] + t[1]);
        for (i, (label, amount, tint)) in [("已发送", r.net_total.map(|t| t[1]), secondary(color)), ("已接收", r.net_total.map(|t| t[0]), color), ("合计", both, FAINT)]
            .into_iter()
            .enumerate()
        {
            let base = LIST_Y + 20. + i as f32 * ROW;
            c.fill(COL_X, base - 8., 3., 9., 1.5, tint);
            c.text(COL_X + 9., base, label, 10., W::Regular, INK, H::Left);
            c.text(RIGHT, base, &amount.map_or_else(|| "—".into(), bytes), 10., W::Bold, INK, H::Right);
        }
    }

    // ---------- 设置页 ----------

    /// 设置里的样式缩略：一段岛身，里面直接画常驻样式本身，宽的样式整体缩小。
    fn performance_style_preview(&self, ui: &egui::Ui, style: BarStyle, rect: egui::Rect, order: &[Metric]) {
        let mask = self.settings.performance_visible_metrics();
        let width = style.width(mask, order).max(40.);
        let body_w = width + 18.;
        let scale = (rect.width() / body_w).min(1.);
        let body = egui::Rect::from_center_size(rect.center(), egui::vec2(body_w * scale, 30. * scale));
        ui.painter().rect_filled(body, 15. * scale, Color32::BLACK);
        if style == BarStyle::Custom && mask == 0 {
            ui.painter().circle_stroke(body.center(), 5., egui::Stroke::new(1.4_f32, FAINT));
            return;
        }
        let mut card = Card::new(ui, Pos2::new(body.left(), body.top()), body);
        card.s = scale;
        self.paint_performance_style(&card.ghost(), body_w / 2., style, order, true);
    }

    fn performance_metric_settings(&mut self, ui: &mut egui::Ui) -> Vec<Metric> {
        const GAP: f32 = 8.;
        const CHIP_HEIGHT: f32 = 38.;
        let mut order: Vec<_> = Metric::ordered(&self.settings.performance_metric_order).collect();

        // 将关联速率指标合并为直观的功能块（上传+下载、磁盘读+写），其余指标独立展示；
        // 按当前自定义顺序排列各功能块，点击整块开关并支持拖动排序。
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum MetricGroup {
            Cpu,
            Gpu,
            Ram,
            Vram,
            Network,
            Disk,
            CpuTemp,
            GpuTemp,
            CpuPower,
            GpuPower,
            SystemPower,
        }
        impl MetricGroup {
            const ALL: [Self; 11] = [
                Self::Cpu,
                Self::Gpu,
                Self::Ram,
                Self::Vram,
                Self::Network,
                Self::Disk,
                Self::CpuTemp,
                Self::GpuTemp,
                Self::CpuPower,
                Self::GpuPower,
                Self::SystemPower,
            ];
            fn metrics(self) -> &'static [Metric] {
                match self {
                    Self::Cpu => &[Metric::Cpu],
                    Self::Gpu => &[Metric::Gpu],
                    Self::Ram => &[Metric::Ram],
                    Self::Vram => &[Metric::Vram],
                    Self::Network => &[Metric::Upload, Metric::Download],
                    Self::Disk => &[Metric::Read, Metric::Write],
                    Self::CpuTemp => &[Metric::CpuTemp],
                    Self::GpuTemp => &[Metric::GpuTemp],
                    Self::CpuPower => &[Metric::CpuPower],
                    Self::GpuPower => &[Metric::GpuPower],
                    Self::SystemPower => &[Metric::SystemPower],
                }
            }
            fn mask(self) -> u16 {
                self.metrics().iter().fold(0u16, |acc, m| acc | m.bit())
            }
            fn id(self) -> egui::Id {
                egui::Id::new(("performance-metric-group", self.mask()))
            }
            fn color(self) -> Color32 {
                metric_color(self.metrics()[0])
            }
            fn is_temp(self) -> bool {
                matches!(self, Self::CpuTemp | Self::GpuTemp)
            }
            fn title(self) -> &'static str {
                match self {
                    Self::Cpu => "CPU",
                    Self::Gpu => "GPU",
                    Self::Ram => "内存",
                    Self::Vram => "显存",
                    Self::Network => "网速",
                    Self::Disk => "磁盘",
                    Self::CpuTemp => "CPU 温度",
                    Self::GpuTemp => "显卡温度",
                    Self::CpuPower => "CPU 功耗",
                    Self::GpuPower => "显卡功耗",
                    Self::SystemPower => "整机功率",
                }
            }
        }

        let mut groups: Vec<MetricGroup> = Vec::with_capacity(MetricGroup::ALL.len());
        for &m in &order {
            if let Some(&g) = MetricGroup::ALL.iter().find(|g| g.metrics().contains(&m)) {
                if !groups.contains(&g) {
                    groups.push(g);
                }
            }
        }
        for g in MetricGroup::ALL {
            if !groups.contains(&g) {
                groups.push(g);
            }
        }

        let width = ui.available_width();
        let columns = (((width + GAP) / (128. + GAP)) as usize).clamp(1, 3);
        let rows = groups.len().div_ceil(columns);
        let size = egui::vec2((width + GAP) / columns as f32 - GAP, CHIP_HEIGHT);
        let stride = size + egui::vec2(GAP, GAP);
        let (grid, _) = ui.allocate_exact_size(egui::vec2(width, stride.y * rows as f32 - GAP), egui::Sense::hover());
        let slot = |index: usize| {
            let offset = egui::vec2((index % columns) as f32 * stride.x, (index / columns) as f32 * stride.y);
            egui::Rect::from_min_size(grid.min + offset, size)
        };

        let ctx = ui.ctx().clone();
        let released = ctx.drag_stopped_id().filter(|_| ui.input(|i| {
            i.pointer.button_released(egui::PointerButton::Primary) && !i.key_pressed(egui::Key::Escape)
        }));
        let dragged = ctx.dragged_id().filter(|_| ui.input(|i| i.pointer.primary_down()));
        let source = groups.iter().position(|&g| Some(g.id()) == dragged.or(released));
        let mut floating = None;
        if let (Some(from), Some(pointer)) = (source.filter(|_| ui.is_enabled()), ctx.pointer_interact_pos()) {
            let group = groups[from];
            if grid.expand(GAP / 2.).intersect(ui.clip_rect()).contains(pointer) {
                let delta = pointer - grid.min + egui::vec2(GAP / 2., GAP / 2.);
                let col = ((delta.x / stride.x) as usize).min(columns - 1);
                let to = ((delta.y / stride.y) as usize * columns + col).min(groups.len() - 1);
                groups.remove(from);
                groups.insert(to, group);
                order = groups.iter().flat_map(|g| g.metrics().iter().copied()).collect();
                if released.is_some() && from != to {
                    self.settings.performance_metric_order.clone_from(&order);
                    self.settings.performance_bar = BarStyle::Custom;
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }
            if dragged.is_some() {
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
                floating = Some((group, slot(from).translate(pointer - origin)));
            }
        }

        let drag_edge = crate::settings_theme::color(&ctx, Color32::from_rgb(92, 160, 240), Color32::from_rgb(62, 132, 230));
        let dark = ui.visuals().dark_mode;
        let reading = self.performance.latest.clone();

        let paint_group_widget = |painter: &egui::Painter, rect: egui::Rect, g: MetricGroup, on: bool, hovered: bool| {
            use crate::settings_theme::color as theme_color;
            let pctx = painter.ctx();
            let accent = g.color();
            let pill_bg = if on {
                Color32::from_rgb(14, 15, 18)
            } else if hovered {
                theme_color(pctx, Color32::from_rgb(38, 40, 46), Color32::from_rgb(232, 236, 242))
            } else {
                theme_color(pctx, Color32::from_rgb(24, 25, 29), Color32::from_rgb(242, 244, 248))
            };
            let radius = 12.0;
            painter.rect_filled(rect, radius, pill_bg);
            let edge = if on {
                alpha(accent, 0.88)
            } else if hovered {
                theme_color(pctx, Color32::from_rgb(82, 86, 96), Color32::from_rgb(190, 198, 210))
            } else {
                theme_color(pctx, Color32::from_rgb(52, 54, 60), Color32::from_rgb(214, 218, 224))
            };
            painter.rect_stroke(rect, radius, egui::Stroke::new(if on { 1.3 } else { 1.0_f32 }, edge), egui::StrokeKind::Inside);

            let value_ink = if on {
                Color32::WHITE
            } else {
                theme_color(pctx, Color32::from_gray(205), Color32::from_rgb(38, 42, 50))
            };
            let muted_ink = if on {
                Color32::from_gray(160)
            } else {
                theme_color(pctx, Color32::from_gray(135), Color32::from_gray(110))
            };
            let draw_mini_ring = |cx: f32, cy: f32, letter: &str, pct: Option<f32>, col: Color32| {
                let r = 8.0;
                let center = egui::pos2(cx, cy);
                painter.circle_stroke(center, r, egui::Stroke::new(2.2_f32, alpha(col, if on { 0.24 } else { 0.16 })));
                let frac = (pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0);
                if frac > 0.01 {
                    let segs = ((frac * 24.0).ceil() as usize).max(2);
                    let start = -std::f32::consts::FRAC_PI_2;
                    let pts: Vec<egui::Pos2> = (0..=segs)
                        .map(|i| {
                            let a = start + frac * std::f32::consts::TAU * (i as f32 / segs as f32);
                            egui::pos2(cx + r * a.cos(), cy + r * a.sin())
                        })
                        .collect();
                    painter.add(egui::Shape::line(pts, egui::Stroke::new(2.2_f32, if on { col } else { alpha(col, 0.72) })));
                }
                painter.text(center, egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(8.0), if on { col } else { alpha(col, 0.85) });
            };

            let cy = rect.center().y;
            match g {
                MetricGroup::Cpu => {
                    draw_mini_ring(rect.left() + 18., cy, "C", reading.cpu, CPU_COLOR);
                    painter.text(egui::pos2(rect.left() + 33., cy), egui::Align2::LEFT_CENTER, &percent(reading.cpu), egui::FontId::proportional(13.0), value_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, "CPU", egui::FontId::proportional(10.5), muted_ink);
                }
                MetricGroup::Gpu => {
                    draw_mini_ring(rect.left() + 18., cy, "G", reading.gpu, GPU);
                    painter.text(egui::pos2(rect.left() + 33., cy), egui::Align2::LEFT_CENTER, &percent(reading.gpu), egui::FontId::proportional(13.0), value_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, "GPU", egui::FontId::proportional(10.5), muted_ink);
                }
                MetricGroup::Ram => {
                    draw_mini_ring(rect.left() + 18., cy, "M", reading.ram(), RAM);
                    painter.text(egui::pos2(rect.left() + 33., cy), egui::Align2::LEFT_CENTER, &percent(reading.ram()), egui::FontId::proportional(13.0), value_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, crate::locale::tx("内存"), egui::FontId::proportional(10.5), muted_ink);
                }
                MetricGroup::Vram => {
                    let vram_str = resident_value(Metric::Vram, &reading);
                    painter.circle_filled(egui::pos2(rect.left() + 14., cy), 3.2, if on { GPU } else { alpha(GPU, 0.65) });
                    painter.text(egui::pos2(rect.left() + 23., cy), egui::Align2::LEFT_CENTER, crate::locale::tx("显存"), egui::FontId::proportional(11.0), muted_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, &vram_str, egui::FontId::proportional(12.0), value_ink);
                }
                MetricGroup::Network => {
                    let up = resident_value(Metric::Upload, &reading);
                    let dn = resident_value(Metric::Download, &reading);
                    painter.text(egui::pos2(rect.left() + 12., cy - 6.5), egui::Align2::LEFT_CENTER, "↑", egui::FontId::proportional(10.5), metric_color(Metric::Upload));
                    painter.text(egui::pos2(rect.left() + 24., cy - 6.5), egui::Align2::LEFT_CENTER, &up, egui::FontId::proportional(10.5), value_ink);
                    painter.text(egui::pos2(rect.left() + 12., cy + 6.5), egui::Align2::LEFT_CENTER, "↓", egui::FontId::proportional(10.5), metric_color(Metric::Download));
                    painter.text(egui::pos2(rect.left() + 24., cy + 6.5), egui::Align2::LEFT_CENTER, &dn, egui::FontId::proportional(10.5), value_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, crate::locale::tx("网速"), egui::FontId::proportional(10.0), muted_ink);
                }
                MetricGroup::Disk => {
                    let rd = resident_value(Metric::Read, &reading);
                    let wr = resident_value(Metric::Write, &reading);
                    painter.text(egui::pos2(rect.left() + 12., cy - 6.5), egui::Align2::LEFT_CENTER, crate::locale::tx("读"), egui::FontId::proportional(10.0), metric_color(Metric::Read));
                    painter.text(egui::pos2(rect.left() + 26., cy - 6.5), egui::Align2::LEFT_CENTER, &rd, egui::FontId::proportional(10.5), value_ink);
                    painter.text(egui::pos2(rect.left() + 12., cy + 6.5), egui::Align2::LEFT_CENTER, crate::locale::tx("写"), egui::FontId::proportional(10.0), metric_color(Metric::Write));
                    painter.text(egui::pos2(rect.left() + 26., cy + 6.5), egui::Align2::LEFT_CENTER, &wr, egui::FontId::proportional(10.5), value_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, crate::locale::tx("磁盘"), egui::FontId::proportional(10.0), muted_ink);
                }
                MetricGroup::CpuTemp | MetricGroup::GpuTemp | MetricGroup::CpuPower | MetricGroup::GpuPower | MetricGroup::SystemPower => {
                    let m = g.metrics()[0];
                    let val = resident_value(m, &reading);
                    painter.circle_filled(egui::pos2(rect.left() + 14., cy), 3.2, if on { accent } else { alpha(accent, 0.65) });
                    painter.text(egui::pos2(rect.left() + 23., cy), egui::Align2::LEFT_CENTER, crate::locale::tx(g.title()), egui::FontId::proportional(11.0), muted_ink);
                    painter.text(egui::pos2(rect.right() - 10., cy), egui::Align2::RIGHT_CENTER, &val, egui::FontId::proportional(12.0), value_ink);
                }
            }
            let _ = dark;
        };

        for (index, &group) in groups.iter().enumerate() {
            let rect = slot(index);
            let response = ui
                .interact(rect, group.id(), egui::Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Grab);
            let gmask = group.mask();
            let on = if group.is_temp() {
                self.settings.performance_temperature && (self.settings.performance_metrics & gmask != 0)
            } else {
                self.settings.performance_metrics & gmask != 0
            };
            if response.clicked() {
                if on {
                    self.settings.performance_metrics &= !gmask;
                } else {
                    self.settings.performance_metrics |= gmask;
                    if group.is_temp() {
                        self.settings.performance_temperature = true;
                    }
                }
                self.settings.performance_bar = BarStyle::Custom;
                ctx.request_repaint();
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), on, group.title()));
            if let Some((_, ghost)) = floating.filter(|(g, _)| *g == group) {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                ui.painter().rect_filled(rect, 12., alpha(drag_edge, 0.16));
                ui.painter().rect_stroke(rect, 12., egui::Stroke::new(1.5_f32, drag_edge), egui::StrokeKind::Inside);
                let layer = egui::LayerId::new(egui::Order::Tooltip, group.id());
                let painter = ctx.layer_painter(layer);
                paint_group_widget(&painter, ghost, group, on, true);
                painter.rect_stroke(ghost, 12., egui::Stroke::new(1.5_f32, drag_edge), egui::StrokeKind::Inside);
            } else {
                paint_group_widget(ui.painter(), rect, group, on, response.hovered());
            }
        }
        let hint = if self.settings.performance_visible_metrics() == 0 {
            "点击上方实时元素即可勾选显示在岛上。"
        } else {
            "点击开关常驻元素，拖动调整顺序（已合并网速与磁盘读写；整机功率固定双行显示）。"
        };
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let reordered = order.as_slice() != Metric::ALL.as_slice();
            if ui.add_enabled(reordered, egui::Button::new(crate::locale::tx("恢复默认顺序")).small()).clicked() {
                self.settings.performance_metric_order.clear();
                order.clear();
                order.extend(Metric::ALL);
                ctx.request_repaint();
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
            let has_any = self.settings.performance_visible_metrics() != 0;
            if ui.add_enabled(has_any, egui::Button::new(crate::locale::tx("清空")).small()).clicked() {
                self.settings.performance_metrics = 0;
                self.settings.performance_bar = BarStyle::Custom;
                ctx.request_repaint();
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(hint)
                        .size(11.0)
                        .color(crate::settings_theme::color(&ctx, Color32::from_gray(150), Color32::from_gray(100))),
                );
            });
        });
        order
    }

    pub(crate) fn performance_settings(&mut self, ui: &mut egui::Ui) {
        use crate::extras::{setting_row, settings_card, settings_label, settings_segmented};
        use crate::settings_theme::color as theme_color;
        let ctx = ui.ctx().clone();
        settings_card(ui, |ui| {
            let before = self.settings.performance_temperature;
            let native_available = crate::performance::NATIVE_CPU_AVAILABLE;
            let hint = if native_available {
                "内置官方签名 PawnIO CPU 模块，支持直读 CPU 封装温度、封装/核心/内存功耗、核心电压与核显功耗；配置一次免管理员后台采集后，日常普通权限运行即可自动读取，无需每次提权。"
            } else {
                "CPU 温度需要 Core Temp 在后台运行并能显示温度。若这里显示「—」，请先在 Core Temp 里确认能读到温度，单独以管理员身份运行 AuraIsle 不会提供读数。显卡温度取决于驱动支持。"
            };
            setting_row(ui, "温度监测", hint, &mut self.settings.performance_temperature);
            #[cfg(windows)]
            if native_available {
                let sampling = self.performance.latest.native_sensor_active
                    || self.performance.latest.cpu_package_temp;
                let status_id = ui.id().with("pawnio-status-cache");
                let status = ui
                    .data(|d| d.get_temp::<crate::performance::PawnIoStatus>(status_id))
                    .unwrap_or_else(|| {
                        let s = crate::performance::pawnio_status();
                        ui.data_mut(|d| d.insert_temp(status_id, s.clone()));
                        s
                    });
                let (dot_col, status_text, action_kind) = if sampling {
                    (
                        Color32::from_rgb(74, 210, 130),
                        if status.helper_active {
                            "PawnIO 免管理员后台服务已就绪（含电池模式） · 正在采集 CPU 温度、功耗与核心电压"
                        } else {
                            "PawnIO 驱动已就绪 · 正在采集 CPU 温度、功耗与核心电压"
                        },
                        0u8,
                    )
                } else if !status.driver_installed {
                    (
                        Color32::from_rgb(245, 166, 35),
                        "未检测到 PawnIO 驱动 · 安装后可直读 CPU 温度与功耗",
                        1u8,
                    )
                } else if !status.library_found {
                    (
                        Color32::from_rgb(245, 166, 35),
                        "缺少 PawnIOLib.dll · 请重新安装官方 PawnIO",
                        1u8,
                    )
                } else if !status.module_found {
                    (
                        Color32::from_rgb(245, 166, 35),
                        "缺少 CPU 模块 (.bin) · 请将 IntelMSR.bin 或 AMDFamily17.bin 放入 pawnio 目录",
                        2u8,
                    )
                } else if let Some(err) = status.last_error {
                    (
                        Color32::from_rgb(248, 113, 113),
                        err.message(),
                        if err == crate::performance::PawnIoInitError::AccessDenied { 4u8 } else { 3u8 },
                    )
                } else {
                    (
                        Color32::from_rgb(148, 163, 184),
                        "PawnIO 驱动与模块已就绪 · 等待启动采集",
                        3u8,
                    )
                };

                let fb_id = ui.id().with("pawnio-action-feedback");
                if sampling {
                    ui.data_mut(|d| d.remove::<String>(fb_id));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (dot_r, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 3.6, dot_col);
                    ui.label(
                        egui::RichText::new(status_text)
                            .size(12.0)
                            .color(theme_color(&ctx, Color32::from_gray(215), Color32::from_rgb(45, 50, 58))),
                    );
                });
                if let Some(fb) = ui.data(|d| d.get_temp::<String>(fb_id)) {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(fb)
                            .size(11.5)
                            .color(Color32::from_rgb(245, 166, 35)),
                    );
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    match action_kind {
                        1 => {
                            if crate::settings_theme::settings_button(ui, "前往下载 PawnIO").clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab("https://pawnio.eu/"));
                            }
                        }
                        2 => {
                            if crate::settings_theme::settings_button(ui, "打开 pawnio 目录").clicked() {
                                let _ = std::fs::create_dir_all(&status.modules_dir);
                                let _ = std::process::Command::new("explorer.exe").arg(&status.modules_dir).spawn();
                            }
                        }
                        3 => {
                            if crate::settings_theme::settings_button(ui, "启动 PawnIO 采集").clicked() {
                                if !self.settings.performance_temperature {
                                    self.settings.performance_temperature = true;
                                    self.settings.save();
                                }
                                crate::performance::pawnio_request_reconnect();
                                match crate::performance::start_cpu_probe() {
                                    Ok(()) => {
                                        ui.data_mut(|d| {
                                            d.insert_temp(fb_id, "已触发 PawnIO 采集连接，正在等待首帧传感器读数…".to_owned());
                                        });
                                    }
                                    Err(message) => {
                                        self.say(message);
                                        ui.data_mut(|d| {
                                            d.insert_temp(fb_id, message.to_owned());
                                        });
                                    }
                                }
                                let fresh = crate::performance::pawnio_status();
                                ui.data_mut(|d| d.insert_temp(status_id, fresh));
                                ctx.request_repaint_of(egui::ViewportId::ROOT);
                                ctx.request_repaint();
                            }
                        }
                        4 => {
                            if status.helper_task_installed && status.helper_task_needs_upgrade {
                                ui.label(
                                    egui::RichText::new("检测到旧版后台任务在笔记本电池模式下会被系统暂停，授权升级一次即可永久免管理员采集。")
                                        .size(11.5)
                                        .color(Color32::from_rgb(245, 166, 35)),
                                );
                            }
                            if crate::settings_theme::settings_button(ui, "自动配置免管理员后台采集（支持电池模式）").clicked() {
                                if !self.settings.performance_temperature {
                                    self.settings.performance_temperature = true;
                                    self.settings.save();
                                }
                                match crate::performance::pawnio_install_helper_task() {
                                    Ok(()) => {
                                        ui.data_mut(|d| {
                                            d.insert_temp(
                                                fb_id,
                                                "已请求授权注册开机后台采集服务（支持电池模式）；点击「是」后将自动采集并写入注册表状态，之后无需再以管理员身份启动。".to_owned(),
                                            );
                                        });
                                    }
                                    Err(message) => {
                                        ui.data_mut(|d| d.insert_temp(fb_id, message.to_owned()));
                                    }
                                }
                                ctx.request_repaint_of(egui::ViewportId::ROOT);
                                ctx.request_repaint();
                            }
                            if crate::settings_theme::settings_button(ui, "临时以管理员身份重启").clicked() {
                                if !self.settings.performance_temperature {
                                    self.settings.performance_temperature = true;
                                    self.settings.save();
                                }
                                match crate::performance::pawnio_relaunch_as_admin() {
                                    Ok(()) => std::process::exit(0),
                                    Err(message) => {
                                        ui.data_mut(|d| d.insert_temp(fb_id, message.to_owned()));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if crate::settings_theme::settings_button(ui, "重新检测").clicked() {
                        crate::performance::pawnio_request_reconnect();
                        let fresh = crate::performance::pawnio_status();
                        ui.data_mut(|d| d.insert_temp(status_id, fresh));
                        ui.data_mut(|d| d.remove::<String>(fb_id));
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                        ctx.request_repaint();
                    }
                });
            }
            if before != self.settings.performance_temperature {
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        });
        if !cfg!(test) {
            let mut mcfg_fps = crate::auralsle_ai_status::config::get();
            let prev_fps = (mcfg_fps.game_fps_auto_show, mcfg_fps.game_fps_corner, mcfg_fps.game_fps_show_details);
            let fps_snap = crate::game_fps::snapshot();
            settings_label(ui, "游戏模式帧率浮窗");
            settings_card(ui, |ui| {
                setting_row(
                    ui,
                    "游戏模式下自动显示帧率",
                    "检测到全屏或前台游戏时，在屏幕角落显示零注入点击穿透帧率胶囊",
                    &mut mcfg_fps.game_fps_auto_show,
                );
                crate::extras::twinkle_card_break(ui);
                setting_row(
                    ui,
                    "显示帧时间、1% Low 与温度",
                    "关闭后仅显示精简 FPS 数值",
                    &mut mcfg_fps.game_fps_show_details,
                );
                crate::extras::twinkle_card_break(ui);
                crate::extras::settings_control_row_right(ui, "浮窗位置", |ui| {
                    let corners = [(0u8, "左上"), (1u8, "右上"), (2u8, "顶部居中"), (3u8, "左下")];
                    let _ = settings_segmented(ui, &mut mcfg_fps.game_fps_corner, &corners, 64.0);
                });
                crate::extras::twinkle_card_break(ui);
                let mut preview_on = crate::game_fps::is_preview_active();
                let source_lbl = if fps_snap.etw_permitted {
                    "当前采集引擎：DXGI ETW 精准模式"
                } else {
                    "当前采集引擎：DWM 零权限合成模式（授权后可升级为 DXGI ETW）"
                };
                ui.horizontal_wrapped(|ui| {
                    if crate::settings_theme::settings_button(
                        ui,
                        if preview_on { "关闭预览浮窗" } else { "预览浮窗" },
                    )
                    .clicked()
                    {
                        preview_on = !preview_on;
                        crate::game_fps::set_preview_active(preview_on);
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    #[cfg(windows)]
                    if !fps_snap.etw_permitted
                        && crate::settings_theme::settings_button(ui, "授予精准 ETW 采集权限").clicked()
                    {
                        if let Err(err) = crate::game_fps::grant_etw_perf_log_user_uac() {
                            self.say(err);
                        } else {
                            self.say("已请求加入性能日志用户组，重新登录后生效");
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(source_lbl)
                        .size(11.0)
                        .color(theme_color(&ctx, Color32::from_gray(165), Color32::from_gray(96))),
                );
            });
            if (mcfg_fps.game_fps_auto_show, mcfg_fps.game_fps_corner, mcfg_fps.game_fps_show_details) != prev_fps {
                crate::auralsle_ai_status::config::update(|c| {
                    c.game_fps_auto_show = mcfg_fps.game_fps_auto_show;
                    c.game_fps_corner = mcfg_fps.game_fps_corner;
                    c.game_fps_show_details = mcfg_fps.game_fps_show_details;
                });
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }
        if !cfg!(test) {
            let mut mcfg_amb = crate::auralsle_ai_status::config::get();
            let prev_amb = (
                mcfg_amb.ambient_border_mode,
                mcfg_amb.ambient_source,
                mcfg_amb.ambient_intensity,
                mcfg_amb.openrgb_enabled,
                mcfg_amb.openrgb_host.clone(),
                mcfg_amb.openrgb_port,
            );
            settings_label(ui, "实时硬件热力边框与 OpenRGB 联动");
            settings_card(ui, |ui| {
                crate::extras::settings_control_row_right(ui, "氛围灯带范围", |ui| {
                    crate::extras::settings_segmented(
                        ui,
                        &mut mcfg_amb.ambient_border_mode,
                        &[(0u8, "关闭"), (1u8, "胶囊外环"), (2u8, "整屏超薄灯带")],
                        96.0,
                    );
                });
                ui.separator();
                crate::extras::settings_control_row_right(ui, "光色联动来源", |ui| {
                    crate::extras::settings_segmented(
                        ui,
                        &mut mcfg_amb.ambient_source,
                        &[(0u8, "硬件热力"), (1u8, "AI 状态"), (2u8, "音乐主色")],
                        84.0,
                    );
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::locale::tx("灯带强度")).size(12.5));
                    ui.add(egui::Slider::new(&mut mcfg_amb.ambient_intensity, 10..=100).suffix("%"));
                });
                ui.separator();
                setting_row(
                    ui,
                    "同步至 OpenRGB 物理灯带",
                    "后台低频连接本机 OpenRGB SDK（全屏/离电自动休眠）",
                    &mut mcfg_amb.openrgb_enabled,
                );
                if mcfg_amb.openrgb_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([150.0, 24.0], egui::TextEdit::singleline(&mut mcfg_amb.openrgb_host).hint_text("127.0.0.1"));
                        ui.add(egui::DragValue::new(&mut mcfg_amb.openrgb_port).range(1..=65535).prefix("端口:"));
                        ui.label(egui::RichText::new(crate::ambient_rgb::openrgb_status_text()).size(11.0).color(Color32::from_gray(160)));
                    });
                }
            });
            if (
                mcfg_amb.ambient_border_mode,
                mcfg_amb.ambient_source,
                mcfg_amb.ambient_intensity,
                mcfg_amb.openrgb_enabled,
                mcfg_amb.openrgb_host.clone(),
                mcfg_amb.openrgb_port,
            ) != prev_amb
            {
                let next = mcfg_amb;
                crate::auralsle_ai_status::config::update(|c| {
                    c.ambient_border_mode = next.ambient_border_mode;
                    c.ambient_source = next.ambient_source;
                    c.ambient_intensity = next.ambient_intensity;
                    c.openrgb_enabled = next.openrgb_enabled;
                    c.openrgb_host = next.openrgb_host;
                    c.openrgb_port = next.openrgb_port;
                });
            }
        }
        settings_label(ui, "常驻显示");
        settings_card(ui, |ui| {
            setting_row(ui, "显示在岛上", "点击指标可展开系统性能", &mut self.settings.show_performance);
            ui.separator();
            ui.add_enabled_ui(self.settings.show_performance, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                for style in BarStyle::ALL {
                    let selected = self.settings.performance_bar == style;
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.), egui::Sense::click());
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if selected {
                        theme_color(&ctx, Color32::from_rgb(46, 52, 62), Color32::from_rgb(232, 241, 252))
                    } else if response.hovered() {
                        theme_color(&ctx, Color32::from_rgb(44, 44, 48), Color32::from_rgb(242, 244, 247))
                    } else {
                        theme_color(&ctx, Color32::from_rgb(29, 29, 32), Color32::from_rgb(246, 247, 249))
                    };
                    ui.painter().rect_filled(rect, 9., fill);
                    if selected {
                        ui.painter().rect_stroke(
                            rect,
                            9.,
                            egui::Stroke::new(1.2_f32, theme_color(&ctx, Color32::from_rgb(92, 160, 240), Color32::from_rgb(62, 132, 230))),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let ink = theme_color(&ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41));
                    let weak = theme_color(&ctx, Color32::from_gray(160), Color32::from_gray(96));
                    ui.painter().text(rect.left_top() + egui::vec2(12., 15.), egui::Align2::LEFT_CENTER, crate::locale::tx(style.label()), egui::FontId::proportional(13.), ink);
                    ui.painter().text(rect.left_top() + egui::vec2(12., 32.), egui::Align2::LEFT_CENTER, crate::locale::tx(style.summary()), egui::FontId::proportional(11.), weak);
                    let preview = egui::Rect::from_min_max(egui::pos2(rect.left() + 128., rect.top() + 6.), egui::pos2(rect.right() - 10., rect.bottom() - 6.));
                    if response.clicked() && !selected {
                        self.settings.performance_bar = style;
                    }
                    if preview.width() > 40. {
                        self.performance_style_preview(ui, style, preview, &self.settings.performance_metric_order);
                    }
                }
                ui.add_space(4.);
                ui.separator();
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(crate::locale::tx("自由选择常驻元素"))
                            .size(12.5)
                            .strong()
                            .color(theme_color(&ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
                    );
                    ui.label(
                        egui::RichText::new(crate::locale::tx("（点击勾选/取消，拖动排序；点击任意项自动切至「自由搭配」）"))
                            .size(11.0)
                            .color(theme_color(&ctx, Color32::from_gray(155), Color32::from_gray(100))),
                    );
                });
                ui.add_space(4.);
                let _ = self.performance_metric_settings(ui);
            });
        });
        settings_label(ui, "展开页");
        settings_card(ui, |ui| {
            settings_segmented(ui, &mut self.settings.performance_view, &View::ALL.map(|v| (v, v.label())), 44.);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performance_hover_shows_original_filename_without_metadata() {
        let ctx = egui::Context::default();
        let program = Process { name: "Tiny.EXE".into(), ..Default::default() };
        let mut texts = Vec::new();
        for frame in 0..12 {
            let input = egui::RawInput {
                time: Some(frame as f64 * 0.2),
                events: vec![egui::Event::PointerMoved(egui::pos2(50., 46.))],
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let card = Card::new(ui, Pos2::ZERO, ui.max_rect());
                    program_name(&card, (40., 52.), 120., 10., &program, "sample");
                });
            });
            texts = output.shapes.into_iter().filter_map(|item| match item.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        assert!(texts.iter().filter(|text| text.as_str() == "Tiny").count() >= 2, "榜单和悬停都应显示短名称：{texts:?}");
        assert!(texts.iter().any(|text| text == "Tiny.EXE"), "悬停应保留采样的文件名及后缀大小写：{texts:?}");
    }

    fn draw_program_icons(ctx: &egui::Context, names: &[usize]) -> egui::FullOutput {
        let image = std::sync::Arc::new(egui::ColorImage::new([1, 1], Color32::WHITE));
        ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let card = Card::new(ui, Pos2::ZERO, ui.max_rect());
                for name in names {
                    let process = Process {
                        name: format!("App-{name}"),
                        presentation: crate::performance::ProcessPresentation { icon: Some(image.clone()), ..Default::default() },
                        ..Default::default()
                    };
                    program_icon(&card, 0., 0., 13., &process, INK);
                }
            });
        })
    }

    fn program_icon_textures(ctx: &egui::Context) -> std::collections::HashMap<String, egui::TextureId> {
        ctx.tex_manager()
            .read()
            .allocated()
            .filter_map(|(&id, meta)| meta.name.strip_prefix("performance-icon-").map(|name| (name.to_owned(), id)))
            .collect()
    }

    #[test]
    fn performance_program_icons_evict_least_recently_used_textures() {
        let ctx = egui::Context::default();
        for index in 0..64 {
            draw_program_icons(&ctx, &[index]);
        }
        let original = program_icon_textures(&ctx);
        assert_eq!(original.len(), 64);
        let output = draw_program_icons(&ctx, &[0, 64]);
        let current = program_icon_textures(&ctx);
        assert_eq!(current.len(), 64);
        assert_eq!(current["app-0"], original["app-0"]);
        assert!(!current.contains_key("app-1"));
        assert!(output.textures_delta.free.contains(&original["app-1"]));
        assert!(current.contains_key("app-64"));
    }

    #[test]
    fn performance_program_icons_hold_evicted_drawn_textures_until_next_pass() {
        let ctx = egui::Context::default();
        let names: Vec<_> = (0..65).collect();
        let first = draw_program_icons(&ctx, &names);
        let used = program_icon_textures(&ctx);
        assert_eq!(used.len(), names.len());
        assert!(!first.textures_delta.free.contains(&used["app-0"]));
        let second = draw_program_icons(&ctx, &[]);
        assert!(second.textures_delta.free.contains(&used["app-0"]));
        assert_eq!(program_icon_textures(&ctx).len(), 64);
    }

    /// 可用 = 缓存 + 空闲，悬停、图例和左栏三处用的是同一组数，任何读数下都对得上。
    #[test]
    fn memory_cache_and_free_always_add_up_to_available() {
        let gb = 1u64 << 30;
        for (free, cache) in [(Some(gb), Some(9 * gb)), (Some(20 * gb), None), (None, Some(9 * gb)), (None, Some(gb)), (Some(0), None)] {
            let r = Reading { memory: Some((12 * gb, 16 * gb)), memory_free: free, memory_cache: cache, memory_kernel: Some(gb), ..Default::default() };
            let (parts, free) = memory_parts(&r);
            assert_eq!(parts[2].1 + free, 4 * gb, "缓存 {} + 空闲 {free} 应等于可用", parts[2].1);
            assert_eq!(parts[0].1 + parts[1].1, 12 * gb);
        }
    }

    #[test]
    fn offline_network_hides_bar_entry_for_network_and_net_only_custom() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, crate::app::Options { fetch_lyrics: false, ..Default::default() });
        app.settings.show_performance = true;
        app.settings.visible_pages[crate::app::PERFORMANCE_PAGE] = true;

        app.settings.performance_bar = BarStyle::Network;
        app.network_online = true;
        assert!(app.performance_on_bar());
        assert_eq!(app.performance_bar_width(), 54.);
        assert_eq!(app.performance_side_height(), 34.);
        app.network_online = false;
        assert!(app.performance_on_bar());
        assert_eq!(app.performance_bar_width(), 54.);
        assert_eq!(app.performance_side_height(), 34.);

        app.settings.performance_bar = BarStyle::Custom;
        app.settings.performance_metrics = Metric::Upload.bit() | Metric::Download.bit();
        assert!(app.performance_on_bar());
        app.settings.performance_metrics |= Metric::Cpu.bit();
        assert!(app.performance_on_bar());
        assert_eq!(app.live_performance_metrics(), Metric::Upload.bit() | Metric::Download.bit() | Metric::Cpu.bit());
    }

    #[test]
    fn tank_spring_and_wave_meniscus_animate_smoothly_without_overshoot_bounds() {
        let mut s = TankSpring { pos: 10.0, vel: 0.0, last_t: 0.0 };
        let mut prev_pos = 10.0;
        let mut saw_positive_vel = false;
        for step in 1..=90 {
            let t = step as f64 * 0.016;
            let _ = s.step(75.0, t);
            assert!(s.pos >= prev_pos - 2.0 && s.pos <= 100.0);
            if s.vel > 5.0 {
                saw_positive_vel = true;
            }
            prev_pos = s.pos;
        }
        assert!(saw_positive_vel, "弹簧过渡期间应具有平滑非零速度");
        assert!((s.pos - 75.0).abs() < 1.0, "弹簧应在 ~1.4s 内稳态收敛: got {}", s.pos);

        let rect = [100.0, 20.0, 19.0, 65.0];
        let mut ys = Vec::new();
        for i in 0..=8 {
            let x = rect[0] + rect[2] * i as f32 / 8.0;
            let wy = tank_wave_y(rect, x, 50.0, 1.35, 18.0, 0.42, 3);
            assert!(wy >= rect[1] + 0.8 && wy <= rect[1] + rect[3] - 0.8);
            ys.push(wy);
        }
        let span = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
            - ys.iter().cloned().fold(f32::INFINITY, f32::min);
        assert!(span > 0.2, "液面顶部必须形成自然波浪起伏而非平直直线: span={span}");
    }
}
