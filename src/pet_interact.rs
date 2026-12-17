//! 吉祥物（岛仔）双向互动引擎（#M1–#M8）：
//! - #M1 摸头（光标左右揉动）与戳一戳连击彩蛋
//! - #M2 拖拽文件投喂（悬停盯住 + 投喂开心反馈）
//! - #M3 右键快捷互动菜单（夸夸 / 哄睡·叫醒 / 今日抽签）
//! - #M4 专注冲刺与饮水/久坐柔和气泡（支持点气泡直接打卡）
//! - #M5 麦克风/摄像头隐私占用与 AI Agent 任务状态演戏
//! - #M6 键鼠活动节律陪伴与唤醒问候
//! - #M7 每日亲密度、陪伴天数与今日心情（本地持久化）
//! - #M8 每日首次唤醒的时段与节日问候彩蛋（五语）

use chrono::{Datelike, Local, Timelike};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleAction {
    None,
    DrinkWater,
    StandUp,
}

#[derive(Clone, Debug)]
pub struct PetBubble {
    pub text: String,
    pub until: f64,
    pub action: BubbleAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetMood {
    Energetic,
    Happy,
    Cozy,
    Chill,
}

impl PetMood {
    pub fn from_stats(today_interactions: u32, affinity: u32) -> Self {
        if today_interactions >= 8 || affinity >= 80 {
            Self::Energetic
        } else if today_interactions >= 3 || affinity >= 25 {
            Self::Happy
        } else if today_interactions >= 1 || affinity >= 5 {
            Self::Cozy
        } else {
            Self::Chill
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Energetic => "元气满满",
            Self::Happy => "开心雀跃",
            Self::Cozy => "惬意陪伴",
            Self::Chill => "安静发呆",
        }
    }
}

#[derive(Default)]
pub struct PetInteractState {
    // #M1 摸头检测
    rub_last_x: Option<f32>,
    rub_last_dir: i8,
    rub_flips: u8,
    rub_window_start: f64,
    rub_cooldown_until: f64,
    // #M1 戳一戳连击
    pub(crate) poke_count: u8,
    poke_last_t: f64,
    // #M3 右键快捷菜单与哄睡状态
    pub menu_open: bool,
    pub menu_opened_at: f64,
    pub forced_sleep: bool,
    // #M4 / #M8 气泡
    pub bubble: Option<PetBubble>,
    pub focus_last_min_notified: bool,
    pub last_water_nudge_t: f64,
    // #M5 隐私与 AI 状态沿边检测
    pub last_mic_muted: bool,
    pub last_ai_busy: bool,
    pub mic_active_calm: bool,
    // #M6 唤醒与节律
    pub last_waking_greet_t: f64,
    // #M8 当日问候已检查标记（进程内缓存，避免每帧查系统时间）
    greeting_checked_day: String,
    // 防冲突：鼠标位于岛仔互动热区或菜单打开时阻止点击/悬停展开灵屿
    pub hovering_pet_zone: bool,
    pub suppress_expand_until: f64,
    // #M2 拖文件投喂动画状态
    pub hovering_files_feed: bool,
    pub feed_celebrate_until: f64,
}

impl PetInteractState {
    pub fn show_bubble(&mut self, text: impl Into<String>, action: BubbleAction, duration: f64, now: f64) {
        self.bubble = Some(PetBubble {
            text: text.into(),
            until: now + duration.max(1.5),
            action,
        });
    }

    pub fn active_bubble(&self, now: f64) -> Option<&PetBubble> {
        self.bubble.as_ref().filter(|b| b.until > now)
    }

    pub fn clear_expired(&mut self, now: f64) {
        if self.bubble.as_ref().is_some_and(|b| b.until <= now) {
            self.bubble = None;
        }
        if self.menu_open && now - self.menu_opened_at > 8.0 {
            self.menu_open = false;
        }
    }

    /// 增加亲密度与今日互动次数，并自动维护陪伴天数（零联网本地持久化）。
    pub fn record_interaction(&mut self, delta: u32) -> (u32, u32) {
        if cfg!(test) {
            return (delta, delta);
        }
        let today = today_iso();
        let mut out_affinity = 0;
        let mut out_today = 0;
        crate::auralsle_ai_status::config::update(|cfg| {
            if cfg.mascot_last_active_day != today {
                if !cfg.mascot_last_active_day.is_empty() {
                    cfg.mascot_companion_days = cfg.mascot_companion_days.saturating_add(1);
                } else if cfg.mascot_companion_days == 0 {
                    cfg.mascot_companion_days = 1;
                }
                cfg.mascot_last_active_day = today.clone();
                cfg.mascot_today_interactions = 0;
            }
            cfg.mascot_today_interactions = cfg.mascot_today_interactions.saturating_add(1);
            cfg.mascot_affinity = cfg.mascot_affinity.saturating_add(delta);
            out_affinity = cfg.mascot_affinity;
            out_today = cfg.mascot_today_interactions;
        });
        (out_affinity, out_today)
    }

    /// #M1 检测光标在吉祥物区域内左右快速揉动（摸头）。返回是否刚触发一次摸头。
    pub fn track_head_rub(&mut self, cursor_x: Option<f32>, in_pet_zone: bool, now: f64) -> bool {
        if !in_pet_zone || self.forced_sleep {
            self.rub_last_x = None;
            self.rub_last_dir = 0;
            self.rub_flips = 0;
            return false;
        }
        let Some(x) = cursor_x else {
            return false;
        };
        if now < self.rub_cooldown_until {
            self.rub_last_x = Some(x);
            return false;
        }
        if let Some(prev) = self.rub_last_x {
            let dx = x - prev;
            if dx.abs() >= 4.0 {
                let dir = if dx > 0.0 { 1 } else { -1 };
                if self.rub_last_dir != 0 && dir != self.rub_last_dir {
                    if now - self.rub_window_start > 1.4 {
                        self.rub_flips = 1;
                        self.rub_window_start = now;
                    } else {
                        self.rub_flips = self.rub_flips.saturating_add(1);
                    }
                    if self.rub_flips >= 3 {
                        self.rub_flips = 0;
                        self.rub_cooldown_until = now + 3.2;
                        self.rub_last_x = Some(x);
                        self.rub_last_dir = dir;
                        return true;
                    }
                } else if self.rub_last_dir == 0 {
                    self.rub_window_start = now;
                }
                self.rub_last_dir = dir;
                self.rub_last_x = Some(x);
            }
        } else {
            self.rub_last_x = Some(x);
            self.rub_window_start = now;
        }
        false
    }

    /// #M1 戳一戳连击：返回当前连击次数（1..=4+）。
    pub fn register_poke(&mut self, now: f64) -> u8 {
        if now - self.poke_last_t <= 3.0 {
            self.poke_count = self.poke_count.saturating_add(1);
        } else {
            self.poke_count = 1;
        }
        self.poke_last_t = now;
        self.poke_count
    }

    /// #M3 今日抽签文案（基于时间戳确定性轮换，五语通过 `locale::tx` 翻译）。
    pub fn draw_fortune(now: f64) -> &'static str {
        const FORTUNES: [&str; 6] = [
            "今日宜：喝杯水再继续写",
            "今日宜：小步重构，一次只改一处",
            "今日宜：专注 25 分钟再奖励自己",
            "今日宜：起来伸个懒腰护护颈椎",
            "今日宜：听一首喜欢的歌换换脑子",
            "今日宜：早点收工，灵感留给明天",
        ];
        let idx = ((now * 100.0) as usize + Local::now().second() as usize) % FORTUNES.len();
        FORTUNES[idx]
    }

    /// #M3 今日抽签文案（按当日日期确定性轮换，一天一签，五语通过 `locale::tx` 翻译）。
    pub fn daily_fortune() -> &'static str {
        const FORTUNES: [&str; 6] = [
            "今日宜：喝杯水再继续写",
            "今日宜：小步重构，一次只改一处",
            "今日宜：专注 25 分钟再奖励自己",
            "今日宜：起来伸个懒腰护护颈椎",
            "今日宜：听一首喜欢的歌换换脑子",
            "今日宜：早点收工，灵感留给明天",
        ];
        let idx = Local::now().ordinal() as usize % FORTUNES.len();
        FORTUNES[idx]
    }

    /// #M3 夸夸回复文案。
    pub fn praise_reply(now: f64) -> &'static str {
        const REPLIES: [&str; 4] = [
            "嘿嘿，你今天也超棒的！",
            "收到夸奖！能量瞬间拉满~",
            "有你在旁边，干活更有劲啦",
            "谢谢夸夸，继续一起加油！",
        ];
        let idx = ((now * 10.0) as usize) % REPLIES.len();
        REPLIES[idx]
    }

    /// #M8 每日首次唤醒的时段/节日问候（每天仅触发一次）。
    pub fn poll_daily_greeting(&mut self, now: f64) -> Option<&'static str> {
        if cfg!(test) {
            return None;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if !cfg.mascot_greeting_enabled {
            return None;
        }
        let today = today_iso();
        if self.greeting_checked_day == today {
            return None;
        }
        self.greeting_checked_day = today.clone();
        if cfg.mascot_last_greeting_day == today {
            return None;
        }
        crate::auralsle_ai_status::config::update(|c| {
            c.mascot_last_greeting_day = today.clone();
            if c.mascot_last_active_day != today {
                if !c.mascot_last_active_day.is_empty() {
                    c.mascot_companion_days = c.mascot_companion_days.saturating_add(1);
                } else if c.mascot_companion_days == 0 {
                    c.mascot_companion_days = 1;
                }
                c.mascot_last_active_day = today.clone();
                c.mascot_today_interactions = 0;
            }
        });
        let local = Local::now();
        let msg = match (local.month(), local.day()) {
            (1, 1) => "元旦快乐！新的一年一起加油~",
            (2, 14) => "情人节快乐，愿你被温柔以待~",
            (5, 1) => "劳动节快乐，记得好好休息呀~",
            (6, 1) => "儿童节快乐，保持好奇心！",
            (10, 1) => "国庆快乐，祝你假期愉快！",
            (10, 31) => "万圣节快乐！不给糖就捣蛋~",
            (12, 25) => "圣诞快乐！愿冬日温暖常伴~",
            _ => match local.hour() {
                5..=10 => "早安！今天也要元气满满呀",
                11..=13 => "午休时间到，记得好好吃饭~",
                14..=17 => "下午好，喝口水提提神吧",
                18..=21 => "晚上好，今天辛苦啦~",
                _ => "夜深了，注意护眼早点休息哦",
            },
        };
        self.show_bubble(crate::locale::tx(msg), BubbleAction::None, 4.5, now);
        Some(msg)
    }
}

fn today_iso() -> String {
    let d = Local::now().date_naive();
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetProp {
    None,
    Headphones,
    Umbrella,
    Desk,
    SleepCap,
}

impl PetProp {
    pub fn from_live(weather_condition: Option<&str>, music_playing: bool, focus_running: bool, sleeping: bool) -> Self {
        if let Some(cond) = weather_condition {
            let low = cond.to_ascii_lowercase();
            if cond.contains('雨')
                || cond.contains('雪')
                || low.contains("rain")
                || low.contains("drizzle")
                || low.contains("shower")
                || low.contains("snow")
            {
                return Self::Umbrella;
            }
        }
        if music_playing {
            Self::Headphones
        } else if focus_running {
            Self::Desk
        } else if sleeping {
            Self::SleepCap
        } else {
            Self::None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "日常装扮",
            Self::Headphones => "听歌耳机",
            Self::Umbrella => "雨雪小伞",
            Self::Desk => "专注书桌",
            Self::SleepCap => "深夜睡帽",
        }
    }
}

/// 在收起态卡片上为岛仔叠加轻量矢量小道具（耳机 / 雨伞 / 书桌 / 睡帽）。
pub fn draw_prop_on_card(
    card: &crate::paint::Card,
    cx: f32,
    cy: f32,
    scale: f32,
    prop: PetProp,
    t: f64,
) {
    use eframe::egui::Color32;
    let sc = card.scaled(cx, cy, scale);
    match prop {
        PetProp::None => {}
        PetProp::Headphones => {
            let band = Color32::from_rgb(125, 211, 252);
            let cup = Color32::from_rgb(56, 189, 248);
            sc.path(
                &[
                    (cx - 7.8, cy + 0.5),
                    (cx - 7.4, cy - 5.2),
                    (cx - 3.6, cy - 8.4),
                    (cx, cy - 9.0),
                    (cx + 3.6, cy - 8.4),
                    (cx + 7.4, cy - 5.2),
                    (cx + 7.8, cy + 0.5),
                ],
                1.5,
                band,
            );
            sc.fill(cx - 9.6, cy - 2.6, 3.0, 5.6, 1.4, cup);
            sc.fill(cx + 6.6, cy - 2.6, 3.0, 5.6, 1.4, cup);
        }
        PetProp::Umbrella => {
            let sway = (t as f32 * 2.2).sin() * 0.6;
            let canopy = Color32::from_rgb(96, 165, 250);
            let stem = Color32::from_rgb(203, 213, 225);
            sc.seg((cx + 7.2, cy + 4.5), (cx + 7.2 + sway, cy - 8.0), 1.1, stem);
            sc.fill(cx - 6.5 + sway, cy - 11.2, 19.5, 4.5, 3.0, canopy);
            sc.path(
                &[
                    (cx - 6.5 + sway, cy - 8.4),
                    (cx - 2.5 + sway, cy - 12.2),
                    (cx + 3.2 + sway, cy - 13.0),
                    (cx + 9.0 + sway, cy - 12.2),
                    (cx + 13.0 + sway, cy - 8.4),
                ],
                1.2,
                Color32::from_rgb(191, 219, 254),
            );
        }
        PetProp::Desk => {
            let desk = Color32::from_rgb(180, 140, 100);
            let laptop = Color32::from_rgb(148, 163, 184);
            sc.fill(cx - 9.5, cy + 6.8, 19.0, 2.2, 1.0, desk);
            sc.fill(cx - 4.0, cy + 3.0, 8.0, 3.8, 0.9, laptop);
            sc.fill(cx - 3.0, cy + 3.8, 6.0, 2.2, 0.4, Color32::from_rgb(224, 242, 254));
        }
        PetProp::SleepCap => {
            let cap = Color32::from_rgb(165, 180, 252);
            let pom = Color32::from_rgb(241, 245, 249);
            sc.path(
                &[
                    (cx - 6.2, cy - 6.0),
                    (cx - 1.5, cy - 12.2),
                    (cx + 6.8, cy - 9.8),
                    (cx + 5.8, cy - 6.0),
                ],
                1.6,
                cap,
            );
            sc.circle(cx + 7.4, cy - 9.6, 1.9, pom);
        }
    }
}
