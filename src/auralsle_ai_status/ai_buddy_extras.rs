//! AI 仔扩展系统：
//! - 6 款原创桌宠造型（像素小电视 / 赛博柴犬 / 电波黑猫 / 全息水母 / 浮游书灵 / 滚轮仓鼠）
//! - 独立配饰槽（自动跟随场景 / 8 款手动配饰）
//! - 仅面向原创 AI 桌宠的 6 组调色盘（48 款 AI 品牌造型严格保持官方原色）
//! - 3 档节奏（极简 / 舒缓 22s / 灵动 14s）待机生活微动作演绎（与电池节电策略联动）

use super::aora_face::{
    agent_motion, ai_shape_head_anchor, draw_ai_spirit_face_and_fx, resolve_ai_agent_color,
    AiWorkActionKind, BodyShape, ClawdMood,
};
use crate::paint::Card;
use eframe::egui::{self, Color32};
use std::f32::consts::PI;

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
}

fn mix_c(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        lerp_u8(a.r(), b.r(), t),
        lerp_u8(a.g(), b.g(), t),
        lerp_u8(a.b(), b.b(), t),
        lerp_u8(a.a(), b.a(), t),
    )
}

fn luma(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

/// 原创桌宠专属 6 组可切换调色盘（序号 `1..=6`；`0` 表示保留默认原色）。
/// 注意：仅用于 `BodyShape::is_original_ai_pet()`（6 款原创桌宠），绝不修改 48 款 AI 品牌形象的官方配色。
pub const AI_ORIGINAL_PET_PALETTE: [(Color32, &str); 6] = [
    (Color32::from_rgb(56, 189, 248), "极光青"),
    (Color32::from_rgb(244, 114, 182), "樱花粉"),
    (Color32::from_rgb(245, 166, 72), "奶油琥珀"),
    (Color32::from_rgb(152, 114, 245), "幻影紫"),
    (Color32::from_rgb(52, 211, 153), "翡翠薄荷"),
    (Color32::from_rgb(242, 92, 112), "绯红珊瑚"),
];

/// 按用户配置解析 AI 仔最终躯干颜色：
/// - 对于 48 款 AI 品牌专属造型：严格返回官方原色，完全忽略 `color_idx`。
/// - 对于 6 款原创桌宠造型：当 `color_idx` 处于 `1..=6` 时套用对应调色盘，`0` 保留默认原色。
pub fn resolve_ai_buddy_color_for_cfg(shape: BodyShape, color_idx: u8) -> Color32 {
    if shape.is_original_ai_pet() && (1..=6).contains(&color_idx) {
        AI_ORIGINAL_PET_PALETTE[(color_idx - 1) as usize].0
    } else {
        resolve_ai_agent_color(shape, Color32::WHITE, 0, false)
    }
}

/// AI 仔轻量配饰选项（`0..=9` 持久化配置）。
pub const AI_ACCESSORY_LABELS: [&str; 10] = [
    "自动跟随",
    "无配饰",
    "降噪耳机",
    "防蓝光镜",
    "像素墨镜",
    "小领结",
    "工牌",
    "小皇冠",
    "天使光环",
    "贝雷帽",
];

/// 内部绘制用扩展配饰编码：
/// `0`=无， `2..=9`=手动/自动共用配饰， `10`=自动工程安全帽， `11`=自动睡帽。
pub fn resolve_effective_accessory(
    cfg_acc: u8,
    music_playing: bool,
    action: AiWorkActionKind,
    mood: ClawdMood,
    is_night: bool,
) -> u8 {
    match cfg_acc {
        1 => 0,
        2..=9 => cfg_acc,
        _ => {
            if music_playing || matches!(mood, ClawdMood::Dance) {
                2
            } else if matches!(action, AiWorkActionKind::Reading | AiWorkActionKind::Review) {
                3
            } else if matches!(action, AiWorkActionKind::BuildDeploy) {
                10
            } else if matches!(mood, ClawdMood::Sleeping | ClawdMood::Yawn) || (is_night && matches!(mood, ClawdMood::Idle)) {
                11
            } else {
                0
            }
        }
    }
}

/// AI 仔待机生活微动作枚举（不影响工作道具；仅在 `!is_working` 时按节奏穿插演绎）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiIdleLifeAction {
    None,
    SipTea,
    PocketBook,
    HeadphoneNod,
    StretchYawn,
    MeditateAura,
    NapStartle,
}

impl AiIdleLifeAction {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::None => "安静呼吸",
            Self::SipTea => "品热茶",
            Self::PocketBook => "翻袖珍书",
            Self::HeadphoneNod => "轻哼节拍",
            Self::StretchYawn => "伸懒腰打哈欠",
            Self::MeditateAura => "静心冥想",
            Self::NapStartle => "打盹小惊醒",
        }
    }
}

/// 根据待机节奏档位（`0`=极简，`1`=舒缓 22s，`2`=灵动 14s）与节电限帧标记选取当前待机微动作及可选伴随表情。
pub fn pick_idle_life_action(
    t_secs: f64,
    cadence: u8,
    power_throttled: bool,
) -> (AiIdleLifeAction, Option<ClawdMood>) {
    if cadence == 0 || power_throttled {
        return (AiIdleLifeAction::None, None);
    }
    let (period, active_window) = if cadence >= 2 {
        (14.0_f64, 6.5_f64)
    } else {
        (22.0_f64, 7.2_f64)
    };
    let t = t_secs.max(0.0);
    let slot = (t / period) as usize;
    let in_slot = t % period;
    // 前 1.8s 为过渡呼吸留白，中间 active_window 秒展示生活小动作
    if in_slot < 1.8 || in_slot > 1.8 + active_window {
        return (AiIdleLifeAction::None, None);
    }
    let prog = ((in_slot - 1.8) / active_window) as f32;
    match slot % 6 {
        0 => (AiIdleLifeAction::SipTea, Some(ClawdMood::Coffee)),
        1 => (AiIdleLifeAction::PocketBook, Some(ClawdMood::Focus)),
        2 => (AiIdleLifeAction::HeadphoneNod, Some(ClawdMood::Happy)),
        3 => (AiIdleLifeAction::StretchYawn, Some(ClawdMood::Yawn)),
        4 => (AiIdleLifeAction::MeditateAura, Some(ClawdMood::Focus)),
        _ => {
            let mood = if prog < 0.72 { ClawdMood::Sleeping } else { ClawdMood::Confused };
            (AiIdleLifeAction::NapStartle, Some(mood))
        }
    }
}

/// 绘制 6 款原创 AI 桌宠造型（120..=125）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_original_ai_pet(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    body_color: Color32,
    outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.18 * u;

    match shape {
        BodyShape::PixelCrt => {
            // 120) 像素小电视：经典 CRT 机壳 + 兔耳天线 + 发光荧光屏 + 右下呼吸指示灯
            let rim = outline_override.unwrap_or(mix_c(body_color, Color32::WHITE, 0.36));
            let bw = 8.4 * u * sx;
            let bh = 6.8 * u * sy;
            let x0 = bx - bw * 0.5;
            let y0 = by - bh * 0.5;
            let ant_wob = if !cfg!(test) && matches!(mood, ClawdMood::Dance | ClawdMood::Working | ClawdMood::Eureka) {
                (anim_t * 7.5).sin() * 0.55 * u
            } else {
                0.0
            };
            // 双天线
            c.seg((bx - 1.2 * u, y0 + 0.2 * u), (bx - 2.9 * u + ant_wob, y0 - 2.1 * u), (0.48 * u).max(0.9), rim);
            c.seg((bx + 1.2 * u, y0 + 0.2 * u), (bx + 2.9 * u - ant_wob, y0 - 2.1 * u), (0.48 * u).max(0.9), rim);
            c.circle(bx - 2.9 * u + ant_wob, y0 - 2.1 * u, 0.48 * u, Color32::from_rgb(103, 232, 249));
            c.circle(bx + 2.9 * u - ant_wob, y0 - 2.1 * u, 0.48 * u, Color32::from_rgb(244, 114, 182));
            // 机壳与底座小脚
            c.fill(x0 + 1.1 * u, y0 + bh - 0.15 * u, 1.3 * u, 0.85 * u, 0.3 * u, rim);
            c.fill(x0 + bw - 2.4 * u, y0 + bh - 0.15 * u, 1.3 * u, 0.85 * u, 0.3 * u, rim);
            c.fill(x0, y0, bw, bh, 1.45 * u, body_color);
            c.stroke(x0, y0, bw, bh, 1.45 * u, (0.52 * u).max(0.95), rim);
            // 内嵌屏幕
            let sw = bw - 1.5 * u;
            let sh = bh - 1.5 * u;
            let screen_bg = Color32::from_rgb(15, 23, 38);
            c.fill(bx - sw * 0.5, by - sh * 0.5, sw, sh, 0.9 * u, screen_bg);
            c.stroke(bx - sw * 0.5, by - sh * 0.5, sw, sh, 0.9 * u, (0.35 * u).max(0.7), Color32::from_rgba_unmultiplied(103, 232, 249, 130));
            // 屏幕右下状态灯
            let led_col = match mood {
                ClawdMood::Dizzy => Color32::from_rgb(248, 113, 113),
                ClawdMood::Alert | ClawdMood::Confused => Color32::from_rgb(251, 191, 36),
                _ => Color32::from_rgb(52, 211, 153),
            };
            c.circle(x0 + bw - 0.9 * u, y0 + bh - 0.8 * u, 0.35 * u, led_col);
            draw_ai_spirit_face_and_fx(
                c, bx, by, body_r, mood, anim_t, gaze,
                Color32::from_rgb(165, 243, 252), Color32::from_rgb(56, 189, 248),
                y0 - 1.6 * u, (bx + 4.3 * u, by + 0.6 * u),
            );
        }
        BodyShape::CyberShiba => {
            // 121) 赛博柴犬：竖立三角柴犬耳 + 奶白脸颊腮垫 + 霓虹项圈 + 摆动卷尾
            let rim = outline_override.unwrap_or(mix_c(body_color, Color32::WHITE, 0.32));
            let cream = Color32::from_rgb(254, 243, 224);
            let ear_wob = (anim_t * if matches!(mood, ClawdMood::Happy | ClawdMood::Dance) { 8.0 } else { 2.5 }).sin() * 0.25 * u;
            // 右侧小卷尾
            let tail_wag = (anim_t * if matches!(mood, ClawdMood::Happy | ClawdMood::Petted | ClawdMood::Dance) { 11.0 } else { 3.5 }).sin() * 0.65 * u;
            c.circle(bx + 3.9 * u * sx, by + 1.4 * u + tail_wag, 1.35 * u, body_color);
            c.circle(bx + 4.3 * u * sx, by + 0.7 * u + tail_wag, 0.85 * u, cream);
            // 柴犬双立耳
            c.poly(&[(bx - 3.3 * u * sx, by - 2.0 * u * sy), (bx - 2.5 * u * sx + ear_wob, by - 5.1 * u * sy), (bx - 0.8 * u * sx, by - 2.8 * u * sy)], body_color);
            c.poly(&[(bx + 3.3 * u * sx, by - 2.0 * u * sy), (bx + 2.5 * u * sx - ear_wob, by - 5.1 * u * sy), (bx + 0.8 * u * sx, by - 2.8 * u * sy)], body_color);
            c.poly(&[(bx - 2.9 * u * sx, by - 2.4 * u * sy), (bx - 2.45 * u * sx + ear_wob, by - 4.3 * u * sy), (bx - 1.3 * u * sx, by - 2.9 * u * sy)], cream);
            c.poly(&[(bx + 2.9 * u * sx, by - 2.4 * u * sy), (bx + 2.45 * u * sx - ear_wob, by - 4.3 * u * sy), (bx + 1.3 * u * sx, by - 2.9 * u * sy)], cream);
            // 饱满柴犬圆头 + 奶白脸部下庭
            let bw = 8.2 * u * sx;
            let bh = 6.8 * u * sy;
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, body_color);
            c.fill(bx - bw * 0.44, by - 0.2 * u, bw * 0.88, bh * 0.50, bh * 0.34, cream);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, (0.5 * u).max(0.95), rim);
            // 底部赛博青蓝发光项圈
            c.fill(bx - 2.5 * u * sx, by + bh * 0.42, 5.0 * u * sx, 0.85 * u, 0.4 * u, Color32::from_rgb(34, 211, 238));
            c.circle(bx, by + bh * 0.48, 0.52 * u, Color32::from_rgb(250, 204, 21));
            // 豆豆眉与小鼻头
            let brow_col = Color32::from_rgb(255, 248, 235);
            c.circle(bx - 1.75 * u * sx, by - 1.65 * u * sy, 0.48 * u, brow_col);
            c.circle(bx + 1.75 * u * sx, by - 1.65 * u * sy, 0.48 * u, brow_col);
            c.circle(bx, by + 0.52 * u, 0.48 * u, Color32::from_rgb(36, 26, 24));
            draw_ai_spirit_face_and_fx(
                c, bx, by + 0.1 * u, body_r, mood, anim_t, gaze,
                Color32::from_rgb(30, 24, 22), Color32::from_rgb(56, 189, 248),
                by - bh * 0.55, (bx + 4.2 * u, by + 0.6 * u),
            );
        }
        BodyShape::RadioCat => {
            // 122) 电波黑猫：曜石黑猫轮廓 + 霓虹粉内耳 + 电波呆毛天线 + 轻摇猫胡须与尾尖
            let rim = outline_override.unwrap_or(Color32::from_rgb(167, 139, 250));
            let neon_pink = Color32::from_rgb(244, 114, 182);
            let neon_cyan = Color32::from_rgb(56, 189, 248);
            // 弯翘电波猫尾
            let tw = (anim_t * 4.2).sin() * 0.7 * u;
            c.seg((bx + 3.4 * u * sx, by + 1.8 * u), (bx + 5.0 * u * sx, by - 0.6 * u + tw), (0.85 * u).max(1.4), body_color);
            c.circle(bx + 5.0 * u * sx, by - 0.6 * u + tw, 0.52 * u, neon_cyan);
            // 头顶电波小天线
            let ant = (anim_t * 5.0).cos() * 0.45 * u;
            c.seg((bx, by - 3.3 * u * sy), (bx + ant, by - 5.1 * u * sy), (0.45 * u).max(0.85), rim);
            c.circle(bx + ant, by - 5.2 * u * sy, 0.55 * u, neon_pink);
            // 尖猫耳
            c.poly(&[(bx - 3.4 * u * sx, by - 1.5 * u * sy), (bx - 2.9 * u * sx, by - 4.9 * u * sy), (bx - 0.9 * u * sx, by - 2.9 * u * sy)], body_color);
            c.poly(&[(bx + 3.4 * u * sx, by - 1.5 * u * sy), (bx + 2.9 * u * sx, by - 4.9 * u * sy), (bx + 0.9 * u * sx, by - 2.9 * u * sy)], body_color);
            c.poly(&[(bx - 2.95 * u * sx, by - 2.1 * u * sy), (bx - 2.75 * u * sx, by - 4.1 * u * sy), (bx - 1.4 * u * sx, by - 2.9 * u * sy)], neon_pink);
            c.poly(&[(bx + 2.95 * u * sx, by - 2.1 * u * sy), (bx + 2.75 * u * sx, by - 4.1 * u * sy), (bx + 1.4 * u * sx, by - 2.9 * u * sy)], neon_pink);
            let bw = 7.9 * u * sx;
            let bh = 6.5 * u * sy;
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.47, body_color);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.47, (0.52 * u).max(0.95), rim);
            // 左右猫胡须
            for side in [-1.0_f32, 1.0] {
                let wx0 = bx + side * 3.1 * u * sx;
                c.seg((wx0, by + 0.2 * u), (wx0 + side * 1.45 * u, by - 0.25 * u), (0.36 * u).max(0.75), rim);
                c.seg((wx0, by + 0.95 * u), (wx0 + side * 1.45 * u, by + 1.25 * u), (0.36 * u).max(0.75), rim);
            }
            let eye_col = if luma(body_color) < 135.0 { Color32::from_rgb(165, 243, 252) } else { Color32::from_rgb(24, 24, 34) };
            draw_ai_spirit_face_and_fx(
                c, bx, by + 0.05 * u, body_r, mood, anim_t, gaze,
                eye_col, neon_pink, by - bh * 0.56, (bx + 4.1 * u, by + 0.6 * u),
            );
        }
        BodyShape::HoloJelly => {
            // 123) 全息水母：柔光半圆伞盖 + 内圈高光环 + 4 条波浪飘荡触须
            let rim = outline_override.unwrap_or(mix_c(body_color, Color32::WHITE, 0.52));
            let inner = mix_c(body_color, Color32::from_rgb(192, 132, 252), 0.38);
            let float_y = (anim_t * 2.8).sin() * 0.45 * u;
            let jy = by - 0.35 * u + float_y;
            // 4 条柔软波浪触须
            for (k, ox) in [-2.35_f32, -0.8, 0.8, 2.35].into_iter().enumerate() {
                let ph = anim_t * 4.2 + k as f32 * 0.95;
                let tx = bx + ox * u * sx;
                let ty0 = jy + 1.75 * u * sy;
                let tc1 = tx + ph.sin() * 0.65 * u;
                let tc2 = tx - ph.cos() * 0.55 * u;
                let tcol = if k % 2 == 0 { rim } else { inner };
                c.path(&[(tx, ty0), (tc1, ty0 + 1.45 * u), (tc2, ty0 + 2.8 * u)], (0.58 * u).max(1.1), tcol);
            }
            // 水母伞盖主体
            let bw = 8.4 * u * sx;
            let bh = 5.6 * u * sy;
            c.fill(bx - bw * 0.5, jy - bh * 0.62, bw, bh, bh * 0.48, body_color);
            c.fill(bx - bw * 0.34, jy - bh * 0.48, bw * 0.68, bh * 0.42, bh * 0.3, mix_c(body_color, Color32::WHITE, 0.28));
            c.stroke(bx - bw * 0.5, jy - bh * 0.62, bw, bh, bh * 0.48, (0.52 * u).max(0.95), rim);
            let eye_col = if luma(body_color) < 135.0 { Color32::WHITE } else { Color32::from_rgb(22, 34, 62) };
            draw_ai_spirit_face_and_fx(
                c, bx, jy - 0.1 * u, body_r, mood, anim_t, gaze,
                eye_col, rim, jy - bh * 0.66, (bx + 4.1 * u, jy + 0.5 * u),
            );
        }
        BodyShape::FloatingGrimoire => {
            // 124) 浮游书灵：鎏金封面魔法典籍 + 两侧展开书页羽翼 + 飘逸金红书签 + 环绕微符文
            let rim = outline_override.unwrap_or(Color32::from_rgb(251, 191, 36));
            let wing_flap = (anim_t * if matches!(mood, ClawdMood::Dance | ClawdMood::Working) { 9.0 } else { 3.2 }).sin() * 0.55 * u;
            // 两侧浮游书页羽翼
            for side in [-1.0_f32, 1.0] {
                c.poly(
                    &[
                        (bx + side * 3.1 * u * sx, by - 1.2 * u),
                        (bx + side * 5.2 * u * sx, by - 2.3 * u + wing_flap),
                        (bx + side * 4.8 * u * sx, by + 1.4 * u + wing_flap * 0.5),
                        (bx + side * 3.1 * u * sx, by + 1.6 * u),
                    ],
                    Color32::from_rgb(248, 250, 252),
                );
            }
            // 下垂红色丝带书签
            c.fill(bx + 1.2 * u, by + 2.6 * u, 1.15 * u, 1.9 * u, 0.25 * u, Color32::from_rgb(244, 63, 94));
            let bw = 7.4 * u * sx;
            let bh = 6.8 * u * sy;
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.2 * u, body_color);
            c.fill(bx - bw * 0.5 + 0.7 * u, by - bh * 0.5 + 0.55 * u, bw - 1.4 * u, 0.75 * u, 0.3 * u, Color32::from_rgb(253, 224, 71));
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.2 * u, (0.55 * u).max(1.0), rim);
            let eye_col = if luma(body_color) < 135.0 { Color32::from_rgb(254, 249, 195) } else { Color32::from_rgb(30, 24, 48) };
            draw_ai_spirit_face_and_fx(
                c, bx, by + 0.15 * u, body_r, mood, anim_t, gaze,
                eye_col, rim, by - bh * 0.55, (bx + 4.1 * u, by + 0.5 * u),
            );
        }
        _ => {
            // 125) 滚轮仓鼠：外圈透明跑轮动态旋转 + 圆滚滚仓鼠颊囊 + 粉红小圆耳
            let rim = outline_override.unwrap_or(Color32::from_rgb(148, 163, 184));
            let cream = Color32::from_rgb(255, 248, 236);
            let pink_ear = Color32::from_rgb(249, 168, 212);
            // 透明感外圈滚轮（工作/跳舞时加速转动刻度）
            let wheel_r = body_r * 0.88;
            c.painter.circle_stroke(c.pos(bx, by), wheel_r * c.s, egui::Stroke::new((0.68 * u * c.s).max(1.0), Color32::from_rgba_unmultiplied(148, 163, 184, 155)));
            if !cfg!(test) {
                let wheel_spd = if matches!(mood, ClawdMood::Working | ClawdMood::Dance) { 7.5 } else if matches!(mood, ClawdMood::Sleeping) { 0.3 } else { 2.2 };
                for k in 0..4 {
                    let a = anim_t * wheel_spd + k as f32 * (PI * 0.5);
                    c.circle(bx + a.cos() * wheel_r, by + a.sin() * wheel_r, 0.48 * u, Color32::from_rgb(56, 189, 248));
                }
            }
            // 圆圆仓鼠双耳
            c.circle(bx - 2.6 * u * sx, by - 3.0 * u * sy, 1.3 * u, body_color);
            c.circle(bx + 2.6 * u * sx, by - 3.0 * u * sy, 1.3 * u, body_color);
            c.circle(bx - 2.6 * u * sx, by - 3.0 * u * sy, 0.65 * u, pink_ear);
            c.circle(bx + 2.6 * u * sx, by - 3.0 * u * sy, 0.65 * u, pink_ear);
            // 肥嘟嘟圆身与白肚皮
            let bw = 7.6 * u * sx;
            let bh = 6.4 * u * sy;
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, body_color);
            c.fill(bx - bw * 0.40, by + 0.15 * u, bw * 0.80, bh * 0.44, bh * 0.32, cream);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, (0.48 * u).max(0.95), rim);
            let eye_col = if luma(body_color) < 120.0 { Color32::WHITE } else { Color32::from_rgb(36, 26, 22) };
            draw_ai_spirit_face_and_fx(
                c, bx, by - 0.1 * u, body_r, mood, anim_t, gaze,
                eye_col, Color32::from_rgb(249, 168, 212), by - wheel_r, (bx + 4.1 * u, by + 0.5 * u),
            );
        }
    }
}

/// 在 AI 仔身上绘制轻量优雅的独立配饰（与面部锚点精准对齐，绝不挡五官）。
#[allow(clippy::too_many_arguments)]
pub fn draw_ai_buddy_accessory(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    mood: ClawdMood,
    anim_t: f32,
    acc_code: u8,
) {
    if acc_code == 0 {
        return;
    }
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let (brim_dy, rx, hh, eye_dy) = ai_shape_head_anchor(shape, body_r);
    let top_y = by + brim_dy * sy;
    let eye_y = by + eye_dy * sy;
    let sc = (body_r / 13.0).clamp(0.70, 1.35);

    match acc_code {
        2 => {
            // 降噪头戴耳机
            let ear_x = (rx * 1.18 * sx).max(body_r * 0.62);
            let arc_y = top_y - 0.3 * sc;
            c.path(
                &[
                    (bx - ear_x, by + 0.5 * sc),
                    (bx - ear_x * 0.72, arc_y - 2.0 * sc),
                    (bx, arc_y - 2.8 * sc),
                    (bx + ear_x * 0.72, arc_y - 2.0 * sc),
                    (bx + ear_x, by + 0.5 * sc),
                ],
                (1.25 * sc).max(1.0),
                Color32::from_rgb(56, 189, 248),
            );
            for side in [-1.0_f32, 1.0] {
                c.fill(bx + side * ear_x - 1.3 * sc, by - 2.0 * sc, 2.6 * sc, 4.4 * sc, 1.1 * sc, Color32::from_rgb(30, 41, 59));
                c.stroke(bx + side * ear_x - 1.3 * sc, by - 2.0 * sc, 2.6 * sc, 4.4 * sc, 1.1 * sc, (0.65 * sc).max(0.6), Color32::from_rgb(56, 189, 248));
            }
        }
        3 => {
            // 纤细半框防蓝光眼镜
            let gx = body_r * 0.28 * sx;
            let gr = (body_r * 0.21).max(2.4);
            let frame_col = Color32::from_rgb(71, 85, 105);
            c.circle(bx - gx, eye_y, gr, Color32::from_rgba_unmultiplied(186, 230, 253, 44));
            c.circle(bx + gx, eye_y, gr, Color32::from_rgba_unmultiplied(186, 230, 253, 44));
            c.painter.circle_stroke(c.pos(bx - gx, eye_y), gr * c.s, egui::Stroke::new((0.72 * sc * c.s).max(0.6), frame_col));
            c.painter.circle_stroke(c.pos(bx + gx, eye_y), gr * c.s, egui::Stroke::new((0.72 * sc * c.s).max(0.6), frame_col));
            c.seg((bx - gx + gr, eye_y - 0.1 * sc), (bx + gx - gr, eye_y - 0.1 * sc), (0.72 * sc).max(0.6), frame_col);
        }
        4 => {
            // 像素酷炫墨镜
            let gx = body_r * 0.28 * sx;
            let lw = (body_r * 0.44).max(4.4);
            let lh = (body_r * 0.28).max(2.8);
            let dark_g = Color32::from_rgb(17, 24, 39);
            c.fill(bx - gx - lw * 0.5, eye_y - lh * 0.5, lw, lh, 0.7 * sc, dark_g);
            c.fill(bx + gx - lw * 0.5, eye_y - lh * 0.5, lw, lh, 0.7 * sc, dark_g);
            c.fill(bx - gx + lw * 0.5, eye_y - 0.6 * sc, (gx - lw * 0.5) * 2.0, 1.1 * sc, 0.2 * sc, dark_g);
            c.seg((bx - gx - lw * 0.25, eye_y - lh * 0.2), (bx - gx, eye_y - lh * 0.4), (0.65 * sc).max(0.55), Color32::from_white_alpha(190));
            c.seg((bx + gx - lw * 0.25, eye_y - lh * 0.2), (bx + gx, eye_y - lh * 0.4), (0.65 * sc).max(0.55), Color32::from_white_alpha(190));
        }
        5 => {
            // 小绅士领结
            let ny = by + body_r * 0.58 * sy;
            let bow_col = Color32::from_rgb(244, 63, 94);
            c.poly(&[(bx, ny), (bx - 2.9 * sc, ny - 1.45 * sc), (bx - 2.9 * sc, ny + 1.45 * sc)], bow_col);
            c.poly(&[(bx, ny), (bx + 2.9 * sc, ny - 1.45 * sc), (bx + 2.9 * sc, ny + 1.45 * sc)], bow_col);
            c.circle(bx, ny, 0.85 * sc, Color32::from_rgb(254, 205, 211));
        }
        6 => {
            // 开发者迷你发光工牌（右下肩侧）
            let px = bx + rx * 0.72 * sx;
            let py = by + body_r * 0.36 * sy;
            c.fill(px - 1.8 * sc, py, 3.6 * sc, 4.4 * sc, 0.7 * sc, Color32::from_rgb(248, 250, 252));
            c.fill(px - 1.8 * sc, py, 3.6 * sc, 1.3 * sc, 0.5 * sc, Color32::from_rgb(56, 189, 248));
            c.stroke(px - 1.8 * sc, py, 3.6 * sc, 4.4 * sc, 0.7 * sc, (0.55 * sc).max(0.5), Color32::from_rgb(148, 163, 184));
        }
        7 => {
            // 金色迷你小皇冠
            let cy0 = top_y - 0.5 * sc;
            let cw = (rx * 0.86).max(5.5);
            let ch = (hh * 0.78).max(3.6);
            c.poly(
                &[
                    (bx - cw * 0.5, cy0),
                    (bx - cw * 0.5, cy0 - ch),
                    (bx - cw * 0.18, cy0 - ch * 0.45),
                    (bx, cy0 - ch * 1.15),
                    (bx + cw * 0.18, cy0 - ch * 0.45),
                    (bx + cw * 0.5, cy0 - ch),
                    (bx + cw * 0.5, cy0),
                ],
                Color32::from_rgb(250, 204, 21),
            );
            c.circle(bx, cy0 - ch * 0.36, 0.65 * sc, Color32::from_rgb(244, 63, 94));
        }
        8 => {
            // 悬浮金青天使光环
            let hy = top_y - (hh * 0.68).max(3.4) + (anim_t * 3.0).sin() * 0.45 * sc;
            let hw = (rx * 1.15).max(8.0);
            c.stroke(bx - hw * 0.5, hy - 1.2 * sc, hw, 2.4 * sc, 1.2 * sc, (1.15 * sc).max(0.9), Color32::from_rgb(253, 224, 71));
        }
        9 => {
            // 文艺画家贝雷帽
            let bw = (rx * 1.32).max(9.6);
            let bh = (hh * 1.05).max(4.8);
            c.fill(bx - bw * 0.46, top_y - bh * 0.72, bw, bh, bh * 0.48, Color32::from_rgb(139, 92, 246));
            c.stroke(bx - bw * 0.46, top_y - bh * 0.72, bw, bh, bh * 0.48, (0.65 * sc).max(0.6), Color32::from_rgb(221, 214, 254));
            c.seg((bx + 0.5 * sc, top_y - bh * 0.72), (bx + 1.2 * sc, top_y - bh * 0.96), (0.9 * sc).max(0.8), Color32::from_rgb(196, 181, 253));
        }
        10 => {
            // 自动：Build/Deploy 工程安全帽
            let bw = (rx * 1.28).max(9.0);
            let bh = (hh * 1.05).max(4.6);
            c.fill(bx - bw * 0.5, top_y - bh * 0.75, bw, bh, bh * 0.48, Color32::from_rgb(250, 204, 21));
            c.fill(bx - bw * 0.58, top_y - 0.8 * sc, bw * 1.16, 1.5 * sc, 0.75 * sc, Color32::from_rgb(234, 179, 8));
        }
        11 => {
            // 自动：夜间/小盹软萌尖睡帽
            let bw = (rx * 1.18).max(8.4);
            let bh = (hh * 1.15).max(5.0);
            c.poly(&[(bx - bw * 0.5, top_y), (bx - bw * 0.12, top_y - bh * 1.35), (bx + bw * 0.5, top_y)], Color32::from_rgb(99, 102, 241));
            c.fill(bx - bw * 0.54, top_y - 1.1 * sc, bw * 1.08, 1.8 * sc, 0.9 * sc, Color32::from_rgb(241, 245, 249));
            c.circle(bx - bw * 0.12, top_y - bh * 1.35, 1.15 * sc, Color32::from_rgb(248, 250, 252));
        }
        _ => {}
    }
}

/// 为无任务待命状态的 AI 仔绘制生活微动作道具（紧凑胶囊安全高度）。
pub fn draw_ai_idle_life_action(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    anim_t: f32,
    action: AiIdleLifeAction,
) {
    let sc = (body_r / 13.0).clamp(0.72, 1.30);
    match action {
        AiIdleLifeAction::None => {}
        AiIdleLifeAction::SipTea => {
            // 右下侧暖呼呼小马克杯 + 袅袅茶雾
            let mx = cx + body_r * 0.68;
            let my = cy + body_r * 0.34;
            let mw = 4.6 * sc;
            let mh = 4.8 * sc;
            c.fill(mx, my, mw, mh, 1.0 * sc, Color32::from_rgb(248, 250, 252));
            c.fill(mx + 0.6 * sc, my + 0.6 * sc, mw - 1.2 * sc, 1.3 * sc, 0.4 * sc, Color32::from_rgb(161, 98, 42));
            let st = (anim_t * 1.9) % 1.0;
            let sa = ((st * PI).sin() * 170.0) as u8;
            c.circle(mx + mw * 0.5 + (anim_t * 3.4).sin() * 0.6 * sc, my - 1.0 * sc - st * 3.8 * sc, 0.9 * sc, Color32::from_rgba_unmultiplied(241, 245, 249, sa));
        }
        AiIdleLifeAction::PocketBook => {
            // 左下侧迷你袖珍口袋书 + 翻页弧线
            let bx = cx - body_r * 0.98;
            let by = cy + body_r * 0.32;
            let bw = 4.4 * sc;
            let bh = 5.0 * sc;
            c.fill(bx, by, bw, bh, 0.9 * sc, Color32::from_rgb(248, 250, 252));
            c.fill(bx + bw + 0.2 * sc, by, bw, bh, 0.9 * sc, Color32::from_rgb(226, 232, 240));
            c.stroke(bx, by, bw * 2.0 + 0.2 * sc, bh, 0.9 * sc, 0.65 * sc, Color32::from_rgb(96, 165, 250));
            let flip = (anim_t * 3.2).sin() * 1.5 * sc;
            c.seg((bx + bw, by + 0.6 * sc), (bx + bw + flip, by + bh - 0.6 * sc), (0.75 * sc).max(0.6), Color32::from_rgb(56, 189, 248));
        }
        AiIdleLifeAction::HeadphoneNod => {
            // 身侧飘扬小音符节拍
            let ph = (anim_t * 2.2) % 1.0;
            let a = ((ph * PI).sin() * 215.0) as u8;
            c.text(
                cx + body_r * 0.78 + (ph * 4.5).sin() * 1.5 * sc,
                cy - body_r * 0.55 - ph * 5.2 * sc,
                "♪",
                8.8 * sc,
                crate::theme::W::Bold,
                Color32::from_rgba_unmultiplied(103, 232, 249, a),
                crate::paint::H::Center,
            );
        }
        AiIdleLifeAction::StretchYawn => {
            // 伸懒腰时两侧轻盈小星花
            let sp = (anim_t * 2.4).sin() * 0.5 + 0.5;
            let a = (120.0 + sp * 115.0) as u8;
            let col = Color32::from_rgba_unmultiplied(253, 224, 71, a);
            c.text(cx - body_r * 0.85, cy - 2.0 * sc - sp * 2.5 * sc, "✦", 7.6 * sc, crate::theme::W::Bold, col, crate::paint::H::Center);
            c.text(cx + body_r * 0.85, cy - 1.5 * sc - sp * 2.5 * sc, "✦", 6.8 * sc, crate::theme::W::Bold, col, crate::paint::H::Center);
        }
        AiIdleLifeAction::MeditateAura => {
            // 静心冥想柔和悬浮光环波纹
            let ph = (anim_t * 1.6) % 1.0;
            let a = ((1.0 - ph) * 145.0) as u8;
            c.painter.circle_stroke(
                c.pos(cx, cy),
                (body_r * (0.95 + ph * 0.35)) * c.s,
                egui::Stroke::new((1.1 * sc * c.s).max(0.7), Color32::from_rgba_unmultiplied(103, 232, 249, a)),
            );
        }
        AiIdleLifeAction::NapStartle => {
            // 打盹微震轻飘 z 点，收尾闪小惊叹点
            let ph = (anim_t * 1.5) % 1.0;
            let a = ((ph * PI).sin() * 200.0) as u8;
            c.text(
                cx + body_r * 0.72,
                cy - body_r * 0.65 - ph * 4.5 * sc,
                if ph > 0.78 { "!" } else { "z" },
                8.2 * sc,
                crate::theme::W::Bold,
                if ph > 0.78 {
                    Color32::from_rgba_unmultiplied(251, 191, 36, a)
                } else {
                    Color32::from_rgba_unmultiplied(186, 230, 253, a)
                },
                crate::paint::H::Center,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_pets_support_palette_while_brand_shapes_stay_locked() {
        for idx in 120..BodyShape::COUNT {
            let s = BodyShape(idx);
            assert!(s.is_original_ai_pet(), "shape {idx} must be marked original pet");
            let def_col = resolve_ai_buddy_color_for_cfg(s, 0);
            let custom = resolve_ai_buddy_color_for_cfg(s, 2);
            assert_ne!(def_col, custom, "original pet {idx} should apply palette color");
        }
        for idx in 72..120 {
            let s = BodyShape(idx);
            assert!(!s.is_original_ai_pet(), "brand shape {idx} must not be marked original pet");
            let def_col = resolve_ai_buddy_color_for_cfg(s, 0);
            for pal_i in 1..=6 {
                assert_eq!(
                    resolve_ai_buddy_color_for_cfg(s, pal_i),
                    def_col,
                    "AI brand shape {idx} must never change official color for palette {pal_i}"
                );
            }
        }
    }

    #[test]
    fn accessory_resolution_honors_auto_none_and_manual() {
        assert_eq!(resolve_effective_accessory(1, true, AiWorkActionKind::BuildDeploy, ClawdMood::Dance, true), 0);
        assert_eq!(resolve_effective_accessory(7, false, AiWorkActionKind::Idle, ClawdMood::Idle, false), 7);
        assert_eq!(resolve_effective_accessory(0, true, AiWorkActionKind::Idle, ClawdMood::Idle, false), 2);
        assert_eq!(resolve_effective_accessory(0, false, AiWorkActionKind::Review, ClawdMood::Working, false), 3);
        assert_eq!(resolve_effective_accessory(0, false, AiWorkActionKind::BuildDeploy, ClawdMood::Working, false), 10);
        assert_eq!(resolve_effective_accessory(0, false, AiWorkActionKind::Idle, ClawdMood::Sleeping, false), 11);
    }

    #[test]
    fn idle_life_cadence_respects_quiet_and_power_throttle() {
        assert_eq!(pick_idle_life_action(25.0, 0, false), (AiIdleLifeAction::None, None));
        assert_eq!(pick_idle_life_action(25.0, 2, true), (AiIdleLifeAction::None, None));
    }
}
