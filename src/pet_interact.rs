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
    TranslateClipboard,
    ExplainClipboard,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetClickOutcome {
    Single,
    PendingDouble,
    Triple,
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
    // #M9 岛内/岛外缓慢行走与元素双向互动对话状态
    pub roam_target_idx: usize,
    pub roam_dir: i8,
    pub roam_last_switch_t: f64,
    pub roam_x: Option<f32>,
    pub roam_facing: f32,
    pub roam_active_target: Option<IslandRoamTarget>,
    pub roam_walking: bool,
    pub pill_walk_x: Option<f32>,
    pub pill_walk_moving: bool,
    pub elem_dialogue: Option<ElementDialogue>,
    pub last_dialogue_t: f64,
    // #M10 自由拖动放置与三击缓慢走回家状态
    pub dragged_pos: Option<[f32; 2]>,
    pub dragging: bool,
    pub returning_home: bool,
    pub triple_click_times: [f64; 3],
    pub pending_double_click_at: Option<f64>,
    pub spin_until: f64,
    // #M11 独立 AI 仔平滑坐标与停靠侧（与日常岛仔彻底解耦，绝不瞬移或强行贴身）
    pub ai_buddy_pos: Option<[f32; 2]>,
    pub ai_buddy_side_right: Option<bool>,
    pub ai_buddy_preferred_right: Option<bool>,
    pub ai_buddy_side_switched_at: f64,
    pub ai_buddy_peer_pos: [Option<[f32; 2]>; 4],
    pub ai_buddy_was_working: bool,
    pub ai_buddy_celebrate_until: f64,
    pub ai_buddy_cheer_until: f64,
    pub ai_buddy_wave_until: f64,
    // #M12 Mintu 风格日常互动：喂饼干 / 递暖茶 / 接流星
    pub mintu_cookie_until: f64,
    pub mintu_tea_until: f64,
    pub mintu_star_start: f64,
    pub mintu_star_until: f64,
    pub mintu_stars_caught: u32,
    // #M13 抛掷重力反弹物理（Mintu / Shimeji2 风格）
    pub throw_vel: [f32; 2],
    pub throw_active: bool,
    pub last_drag_sample: Option<([f32; 2], f64)>,
    // #M14 昼夜节律与熬夜/久坐主动关怀
    pub last_care_nudge_t: f64,
    pub session_start_t: f64,
    /// 双仔微剧场：长任务计时、递冰美式冷却与生效期、报错拍拍肩安慰、下班伸懒腰小盹
    pub ai_work_streak_start_t: f64,
    pub ai_last_coffee_supply_t: f64,
    pub ai_coffee_supply_until: f64,
    pub ai_buddy_was_error: bool,
    pub ai_buddy_was_done: bool,
    pub ai_comfort_until: f64,
    /// AI 仔工作时岛仔走过去照顾状态：1=端冰美式，2=递矿泉水，3=拿毛巾擦汗，4=举彩球加油
    pub care_kind: u8,
    pub care_start_t: f64,
    pub care_until: f64,
    pub care_cycle_idx: u8,
    /// AI 仔入场与退场动画状态
    pub ai_buddy_prev_count: usize,
    pub ai_buddy_enter_t: f64,
    pub ai_buddy_exit_t: f64,
    pub ai_buddy_last_pos: Option<[f32; 2]>,
    /// 用户拖拽松手时间与 AI 仔独立自由拖拽状态
    pub drag_settle_t: f64,
    pub ai_buddy_dragging: bool,
    pub ai_buddy_dragged_pos: Option<[f32; 2]>,
    pub ai_buddy_drag_settle_t: f64,
    pub ai_buddy_returning_home: bool,
    pub ai_buddy_triple_click_times: [f64; 3],
    pub ai_last_done_t: f64,
    pub ai_last_terminal_counted: bool,
    /// 今日陪伴时长累计（满 60 秒写入持久化配置）
    pub daily_focus_accum_secs: f32,
    /// 全屏扒边偷看时鼠标靠近害羞缩回平滑系数 (0.0..=1.0)
    pub fullscreen_peek_shy: f32,
    /// 场景感知模式：0=日常态，1=编码态，2=专注阅读态
    pub scene_mode: u8,
    pub scene_last_poll_t: f64,
    pub scene_badge_until: f64,
    pub scene_last_notify_t: f64,
    /// 文件拖拽悬停在 AI 仔上（Drop-to-AI 快车道）与悬停在岛仔上（Drop-to-Shelf 暂存）
    pub ai_buddy_drop_hovered: bool,
    pub daozai_drop_hovered: bool,
    /// 多路 AI 并行时触发报错的特定 AI 仔坐标（岛仔精准跑过去拍肩安慰）
    pub ai_comfort_target_pos: Option<[f32; 2]>,
    /// 上一次整点报时的小时戳（用于每小时仅触发一次轻巧整点报时）
    pub last_hourly_chime_hour: i32,
    /// 插拔电源状态检测与插电满血动画计时
    pub last_charging_state: Option<bool>,
    pub charge_burst_until: f64,
    /// 截图/剪贴板复制小相机快门闪光计时与打字停手哈欠状态
    pub camera_flash_until: f64,
    pub was_typing_active: bool,
    pub idle_yawn_until: f64,
    /// AI 仔右键快捷菜单开关与首次从配置恢复相对偏移标记
    pub ai_buddy_menu_open: bool,
    pub pos_restored_from_cfg: bool,
    /// 高功耗/高温呼吸边与岛仔扇风状态（level: 0=无，1=折扇，2=大风扇；thermal_visit_t: 走去扇风并回位平滑度）
    pub high_thermal_active: bool,
    pub high_thermal_level: u8,
    pub thermal_visit_t: f32,
    /// 剪贴板时间/链接/报错/长英文/万能换算/跨端URL智能胶囊：0=无，1=链接，2=时间待办，3=报错堆栈，4=长英文快捷翻译，5=报错代码解释，6=万能换算，7=手机推来URL
    pub clip_smart_kind: u8,
    pub clip_smart_text: String,
    pub clip_smart_label: String,
    pub clip_smart_color: Option<[u8; 3]>,
    pub clip_smart_until: f64,
    /// Claude × Ollama 剪贴板智能主动协同冷却时间与待触发原文 + 连续编码专注计时
    pub last_clip_assist_t: f64,
    pub pending_clip_assist_text: String,
    pub focus_coding_secs: f32,
    /// 多显示器跨屏巡逻与鼠标引力：-1.0=左侧副屏，0.0=当前屏，1.0=右侧副屏
    pub cross_screen_dir: f32,
    pub cross_screen_target_id: Option<String>,
    pub cross_screen_stay_secs: f32,
    /// 锁存后的切屏提示 `(目标显示器 id, 方向, 过期时间)`，避免光标回主屏点胶囊时瞬间消失。
    pub cross_screen_offer: Option<(String, f32, f64)>,
    pub mouse_gravity_x: f32,
    /// AI 仔右键「表情秀 / 夸夸 / 投喂」临时表情演绎状态
    pub ai_buddy_emote_show_until: f64,
    pub ai_buddy_emote_show_idx: u8,
    pub ai_buddy_praise_streak: u8,
    pub ai_buddy_snack_until: f64,
    /// AI 仔延迟双击判定时间（避免第 2 次点击立即打开 AI 岛而打断第 3 次点击的三击归位）
    pub ai_buddy_pending_double_click_at: Option<f64>,
    pub ai_buddy_pending_double_click_summary: Option<String>,
    /// 真实低频鼓点律动平滑值 (0.0..=1.0)
    pub audio_beat_smooth: f32,
    /// 胶囊弹球小游戏状态
    pub pong_active: bool,
    pub pong_ball: [f32; 2],
    pub pong_vel: [f32; 2],
    pub pong_score: u32,
    pub pong_last_hit_t: f64,
    /// 专注垂钓收获动画
    pub fish_catch_until: f64,
    pub fish_last_species: u8,
    /// 双端跨设备旅居（PC ↔ 手机）
    pub pet_traveling_to_phone: bool,
    pub pet_travel_anim_t: f64,
}

impl PetInteractState {
    pub fn show_bubble(&mut self, text: impl Into<String>, action: BubbleAction, duration: f64, now: f64) {
        let _ = (text, action, duration, now);
        self.bubble = None;
    }

    pub const FISH_SPECIES: [&'static str; 6] = [
        "锦鲤",
        "星光水母",
        "霓虹河豚",
        "黄金小丑鱼",
        "深海月光鱼",
        "彩虹旗鱼",
    ];

    pub fn catch_focus_fish(seed: u64) -> (u8, &'static str) {
        let idx = (seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 32) as usize % Self::FISH_SPECIES.len();
        (idx as u8, Self::FISH_SPECIES[idx])
    }

    pub fn record_fish_catch(&mut self, seed: u64, now: f64) -> (&'static str, u32, u32) {
        let (idx, name) = Self::catch_focus_fish(seed);
        self.fish_last_species = idx;
        self.fish_catch_until = now + 5.5;
        let mut total = 0u32;
        let mut mask = 0u16;
        if !cfg!(test) {
            crate::auralsle_ai_status::config::update(|c| {
                c.pet_fish_caught_total = c.pet_fish_caught_total.saturating_add(1);
                c.pet_fish_species_mask |= 1u16 << (idx as u16);
                total = c.pet_fish_caught_total;
                mask = c.pet_fish_species_mask;
            });
        } else {
            total = 1;
            mask = 1u16 << (idx as u16);
        }
        (name, total, mask.count_ones())
    }

    pub fn start_pong(&mut self, start_x: f32, start_y: f32, now: f64) {
        self.pong_active = true;
        self.pong_ball = [start_x, start_y];
        self.pong_vel = [138.0, -76.0];
        self.pong_score = 0;
        self.pong_last_hit_t = now;
    }

    pub fn stop_pong(&mut self) -> u32 {
        self.pong_active = false;
        let score = self.pong_score;
        self.pong_score = 0;
        score
    }

    pub fn active_bubble(&self, _now: f64) -> Option<&PetBubble> {
        None
    }

    pub fn clear_expired(&mut self, now: f64) {
        if self.bubble.as_ref().is_some_and(|b| b.until <= now) {
            self.bubble = None;
        }
        if self.elem_dialogue.as_ref().is_some_and(|d| now >= d.started_at + d.duration) {
            self.elem_dialogue = None;
        }
        if self.menu_open && now - self.menu_opened_at > 8.0 {
            self.menu_open = false;
        }
    }

    /// 统一登记点击事件，避免第 2 次点击立即触发双击而打断第 3 次点击的三击归位。
    pub fn register_click(&mut self, now: f64) -> PetClickOutcome {
        self.triple_click_times[0] = self.triple_click_times[1];
        self.triple_click_times[1] = self.triple_click_times[2];
        self.triple_click_times[2] = now;
        if self.triple_click_times[0] > 0.0 && (now - self.triple_click_times[0]) <= 0.78 {
            self.triple_click_times = [0.0; 3];
            self.pending_double_click_at = None;
            return PetClickOutcome::Triple;
        }
        if self.triple_click_times[1] > 0.0 && (now - self.triple_click_times[1]) <= 0.40 {
            self.pending_double_click_at = Some(now);
            return PetClickOutcome::PendingDouble;
        }
        self.pending_double_click_at = None;
        PetClickOutcome::Single
    }

    /// 超过 0.28s 仍未收到第 3 次点击时，确认触发双击动作（仅触发一次）。
    pub fn take_ready_double_click(&mut self, now: f64) -> bool {
        if let Some(t2) = self.pending_double_click_at {
            if now - t2 >= 0.28 {
                self.pending_double_click_at = None;
                self.triple_click_times = [0.0; 3];
                return true;
            }
        }
        false
    }

    /// 取消未决定的点击序列（开始拖动或右键菜单时调用）。
    pub fn cancel_pending_clicks(&mut self) {
        self.pending_double_click_at = None;
        self.triple_click_times = [0.0; 3];
    }

    /// 登记 AI 仔点击，防止第 2 次点击抢先展开 AI 岛而冲突第 3 次点击的三击归位。
    pub fn register_ai_buddy_click(&mut self, now: f64, is_displaced: bool) -> u8 {
        self.ai_buddy_triple_click_times[0] = self.ai_buddy_triple_click_times[1];
        self.ai_buddy_triple_click_times[1] = self.ai_buddy_triple_click_times[2];
        self.ai_buddy_triple_click_times[2] = now;
        let t0 = self.ai_buddy_triple_click_times[0];
        let t1 = self.ai_buddy_triple_click_times[1];
        if is_displaced && t0 > 0.0 && (now - t0) <= 0.72 {
            self.ai_buddy_triple_click_times = [-10.0; 3];
            self.ai_buddy_pending_double_click_at = None;
            self.ai_buddy_pending_double_click_summary = None;
            return 3;
        }
        if t1 > 0.0 && (now - t1) <= 0.36 {
            self.ai_buddy_pending_double_click_at = Some(now);
            return 2;
        }
        self.ai_buddy_pending_double_click_at = None;
        self.ai_buddy_pending_double_click_summary = None;
        1
    }

    /// 超过 0.28s 仍未收到第 3 次点击时确认执行 AI 仔双击动作（仅触发一次）。
    pub fn take_ready_ai_buddy_double_click(&mut self, now: f64) -> Option<String> {
        if let Some(at) = self.ai_buddy_pending_double_click_at {
            if now - at >= 0.28 {
                self.ai_buddy_pending_double_click_at = None;
                self.ai_buddy_triple_click_times = [-10.0; 3];
                return Some(self.ai_buddy_pending_double_click_summary.take().unwrap_or_default());
            }
        }
        None
    }

    /// 记录点击时间并判断是否在 0.78 秒内完成三击（用于三击缓慢走回原位 / 原地转圈彩蛋）。
    #[allow(dead_code)]
    pub fn record_click_and_check_triple(&mut self, now: f64) -> bool {
        self.register_click(now) == PetClickOutcome::Triple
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
        crate::onboarding::notify_mascot_interaction();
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
    BlanketCoffee,
    MiniFan,
}

impl PetProp {
    pub fn from_live(weather_condition: Option<&str>, music_playing: bool, focus_running: bool, sleeping: bool) -> Self {
        Self::from_live_ext(weather_condition, music_playing, focus_running, sleeping, 0, (12, 0))
    }

    pub fn from_live_ext(
        weather_condition: Option<&str>,
        music_playing: bool,
        focus_running: bool,
        sleeping: bool,
        high_thermal_level: u8,
        local_hour_min: (u32, u32),
    ) -> Self {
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
        if high_thermal_level >= 1 && !sleeping {
            return Self::MiniFan;
        }
        if music_playing {
            Self::Headphones
        } else if focus_running {
            Self::Desk
        } else if sleeping {
            Self::SleepCap
        } else {
            let (hh, mm) = local_hour_min;
            if (hh == 23 && mm >= 30) || hh < 5 {
                Self::BlanketCoffee
            } else {
                Self::None
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "日常装扮",
            Self::Headphones => "听歌耳机",
            Self::Umbrella => "雨雪小伞",
            Self::Desk => "专注书桌",
            Self::SleepCap => "深夜睡帽",
            Self::BlanketCoffee => "深夜暖被",
            Self::MiniFan => "清凉小扇",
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
            // 雨滴斜落与伞面水花
            let drop_col = Color32::from_rgba_unmultiplied(147, 197, 253, 185);
            for i in 0..3 {
                let ph = ((t as f32 * 1.9) + i as f32 * 0.37) % 1.0;
                let rx = cx - 4.0 + i as f32 * 6.2 - ph * 1.8;
                let ry = cy - 16.0 + ph * 6.0;
                sc.seg((rx, ry), (rx - 0.8, ry + 2.1), 0.7, drop_col);
            }
        }
        PetProp::Desk => {
            let desk = Color32::from_rgb(180, 140, 100);
            let laptop = Color32::from_rgb(148, 163, 184);
            sc.fill(cx - 9.5, cy + 6.8, 19.0, 2.2, 1.0, desk);
            sc.fill(cx - 4.0, cy + 3.0, 8.0, 3.8, 0.9, laptop);
            sc.fill(cx - 3.0, cy + 3.8, 6.0, 2.2, 0.4, Color32::from_rgb(224, 242, 254));
        }
        PetProp::SleepCap => {
            // 统一使用蓝色活力棒球帽造型
            let base_y = cy - 6.2;
            let hw = 6.8_f32;
            let dome: Vec<(f32, f32)> = (0..=14)
                .map(|i| {
                    let ang = std::f32::consts::PI * (1.0 + i as f32 / 14.0);
                    (cx + ang.cos() * hw * 0.96, base_y + ang.sin() * 4.6)
                })
                .collect();
            sc.poly(&dome, Color32::from_rgb(37, 99, 235));
            sc.path(&dome, 0.72, Color32::from_rgb(30, 58, 138));
            sc.fill(cx - hw * 0.92, base_y - 1.0, hw * 2.40, 2.0, 1.0, Color32::from_rgb(29, 78, 216));
            sc.stroke(cx - hw * 0.92, base_y - 1.0, hw * 2.40, 2.0, 1.0, 0.55, Color32::from_rgb(147, 197, 253));
            sc.circle(cx + hw * 0.22, base_y - 2.0, 1.05, Color32::from_rgb(239, 246, 255));
            sc.circle(cx, base_y - 4.7, 0.95, Color32::from_rgb(191, 219, 254));
        }
        PetProp::BlanketCoffee => {
            // 深夜暖被与冒气咖啡杯
            sc.fill(cx - 8.8, cy + 1.8, 17.6, 6.2, 3.1, Color32::from_rgba_unmultiplied(129, 140, 248, 220));
            sc.fill(cx + 6.4, cy + 0.5, 5.2, 5.2, 1.4, Color32::from_rgb(245, 240, 230));
            let s_off = (t as f32 * 2.5).sin() * 0.7;
            sc.seg((cx + 8.0, cy - 1.2), (cx + 8.0 + s_off, cy - 4.0), 0.75, Color32::from_rgba_unmultiplied(248, 250, 252, 170));
            sc.seg((cx + 9.8, cy - 1.0), (cx + 9.8 - s_off, cy - 3.6), 0.75, Color32::from_rgba_unmultiplied(248, 250, 252, 140));
        }
        PetProp::MiniFan => {
            // 高温清凉小风扇与汗滴
            let fx = cx + 9.2;
            let fy = cy - 1.5;
            sc.seg((fx, fy + 2.0), (fx, fy + 6.8), 1.1, Color32::from_rgb(148, 163, 184));
            sc.circle(fx, fy, 4.0, Color32::from_rgba_unmultiplied(56, 189, 248, 70));
            let ang0 = (t as f32) * 14.0;
            for b in 0..3 {
                let a = ang0 + b as f32 * 2.0944;
                sc.seg((fx, fy), (fx + a.cos() * 3.1, fy + a.sin() * 3.1), 1.2, Color32::from_rgb(125, 211, 252));
            }
            let sweat_y = cy - 5.2 + ((t as f32 * 2.2) % 1.0) * 3.5;
            sc.circle(cx - 7.8, sweat_y, 1.1, Color32::from_rgb(125, 211, 252));
        }
    }
}

/// 岛仔在岛上自由走动时可造访并互动的岛上实时元素。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandRoamTarget {
    Battery,
    Clock,
    Weather,
    Performance,
    Agent,
    Music,
    LeftEdge,
    RightEdge,
}

/// 岛仔实时天气互动装扮（自动根据天气状况、温度与风速切换穿衣/戴帽/打伞/围巾/墨镜）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherOutfit {
    None,
    RainUmbrella,
    SnowWinter,
    ColdCoat,
    CoolScarf,
    HotSun,
    WindyScarf,
}

impl WeatherOutfit {
    pub fn from_live(condition: Option<&str>, temp_c: Option<f32>, wind_kmh: Option<f32>) -> Self {
        if let Some(cond) = condition {
            let low = cond.to_ascii_lowercase();
            if cond.contains('雪')
                || low.contains("snow")
                || low.contains("sleet")
                || low.contains("blizzard")
            {
                return Self::SnowWinter;
            }
            if cond.contains('雨')
                || cond.contains('雷')
                || low.contains("rain")
                || low.contains("drizzle")
                || low.contains("shower")
                || low.contains("storm")
            {
                return Self::RainUmbrella;
            }
        }
        if let Some(t) = temp_c {
            if t <= 10.0 {
                return Self::ColdCoat;
            }
            if t >= 28.0 {
                return Self::HotSun;
            }
            if let Some(cond) = condition {
                let low = cond.to_ascii_lowercase();
                if t >= 25.0 && (cond.contains('晴') || low.contains("sun") || low.contains("clear")) {
                    return Self::HotSun;
                }
            }
        }
        if let Some(cond) = condition {
            let low = cond.to_ascii_lowercase();
            if cond.contains('风')
                || cond.contains('沙')
                || cond.contains('尘')
                || low.contains("wind")
                || low.contains("gale")
                || low.contains("dust")
            {
                return Self::WindyScarf;
            }
        }
        if wind_kmh.is_some_and(|w| w >= 26.0) {
            return Self::WindyScarf;
        }
        if let Some(t) = temp_c {
            if t <= 16.0 {
                return Self::CoolScarf;
            }
        }
        Self::None
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "日常轻装",
            Self::RainUmbrella => "雨衣小伞",
            Self::SnowWinter => "冬日羽绒",
            Self::ColdCoat => "暖衣毛帽",
            Self::CoolScarf => "保暖围巾",
            Self::HotSun => "墨镜草帽",
            Self::WindyScarf => "防风围巾",
        }
    }

    pub fn bubble_tip(self, temp_c: Option<f32>, condition: Option<&str>) -> String {
        let cond_txt = condition.unwrap_or("天气");
        let temp_txt = temp_c.map(|t| format!("{:.0}°C ", t)).unwrap_or_default();
        match self {
            Self::RainUmbrella => format!("外面{temp_txt}{cond_txt}，我把小伞和雨衣穿好啦~"),
            Self::SnowWinter => format!("外面{temp_txt}{cond_txt}，戴好毛线帽看雪啦！"),
            Self::ColdCoat => format!("外面才 {temp_txt}{cond_txt}，我穿好棉衣戴好帽子啦，你也注意保暖~"),
            Self::CoolScarf => format!("现在 {temp_txt}{cond_txt}有点微凉，围上小围巾刚刚好~"),
            Self::HotSun => format!("外面 {temp_txt}{cond_txt}好晒呀，墨镜草帽已就位！"),
            Self::WindyScarf => format!("外面起风啦（{temp_txt}{cond_txt}），抓紧小围巾别被吹跑~"),
            Self::None => format!("现在 {temp_txt}{cond_txt}，天气很舒服呢~"),
        }
    }
}

/// 岛仔与岛上相邻元素的双向迷你对话（前半段岛仔发问，后半段对应元素在自身下方回复）。
#[derive(Clone, Debug)]
pub struct ElementDialogue {
    pub pet_line: String,
    pub elem_line: String,
    pub elem_slot: usize,
    pub started_at: f64,
    pub duration: f64,
}

/// 岛仔待机时的随机小动作与微表情（每约 11 秒自然轮换一次，保持鲜活陪伴感）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleAction {
    None,
    Stretch,
    Yawn,
    LookAround,
    SipTea,
    StarGaze,
    Wave,
}

impl IdleAction {
    pub fn current(now: f64) -> Self {
        let cycle = 11.5_f64;
        let phase = now % cycle;
        if phase < 7.2 {
            return Self::None;
        }
        let slot = ((now / cycle) as usize) % 6;
        match slot {
            0 => Self::SipTea,
            1 => Self::LookAround,
            2 => Self::Stretch,
            3 => Self::StarGaze,
            4 => Self::Yawn,
            _ => Self::Wave,
        }
    }
}

/// 独立 AI 仔停靠侧仲裁：带 1.8 秒防抖冷却与用户右键手动「换侧」锁定，
/// 杜绝因岛仔微小晃动或短暂障碍导致 AI 仔左右反复切换闪现。
#[allow(clippy::too_many_arguments)]
pub fn resolve_ai_buddy_side(
    prev_side: Option<bool>,
    preferred_right: Option<bool>,
    daozai_committed_right: Option<bool>,
    daozai_settled_on_committed: bool,
    care_visiting: bool,
    prev_fits: bool,
    alt_fits: bool,
    right_fits: bool,
    left_fits: bool,
    committed_pair_space_ok: bool,
    right_space: f32,
    left_space: f32,
    now_t: f64,
    last_switch_t: f64,
) -> (bool, bool) {
    let desired_right = if let Some(pref) = preferred_right {
        let pref_fits = if pref { right_fits } else { left_fits };
        let other_fits = if pref { left_fits } else { right_fits };
        if pref_fits || !other_fits {
            pref
        } else {
            !pref
        }
    } else if let Some(prev) = prev_side {
        if !prev_fits && alt_fits {
            !prev
        } else if prev_fits
            && !care_visiting
            && daozai_settled_on_committed
            && committed_pair_space_ok
            && (now_t - last_switch_t) >= 1.8
        {
            if let Some(dr) = daozai_committed_right {
                if dr != prev {
                    dr
                } else {
                    prev
                }
            } else {
                prev
            }
        } else {
            prev
        }
    } else if let Some(dr) = daozai_committed_right {
        let dr_fits = if dr { right_fits } else { left_fits };
        let other_fits = if dr { left_fits } else { right_fits };
        if dr_fits {
            dr
        } else if other_fits {
            !dr
        } else {
            right_space >= left_space
        }
    } else if right_fits != left_fits {
        right_fits
    } else {
        right_space >= left_space
    };
    let switched = prev_side.is_some_and(|p| p != desired_right);
    (desired_right, switched)
}

/// 独立 AI 仔连续平滑步进（彻底消除跨面板瞬移，并在自动模式下锁定与岛仔同一水平基线）。
pub fn step_ai_buddy_anchor(
    prev: Option<[f32; 2]>,
    target_x: f32,
    target_y: f32,
    panel_left: f32,
    panel_right: f32,
    auto_pos: bool,
    dt: f32,
    lock_y: bool,
) -> ([f32; 2], bool) {
    let dt = dt.clamp(0.001, 0.05);
    let Some([px, py]) = prev else {
        return ([target_x, target_y], false);
    };
    let panel_cx = (panel_left + panel_right) * 0.5;
    let crossing_panel = auto_pos && (px - panel_cx) * (target_x - panel_cx) < 0.0;
    let stuck_in_panel = auto_pos && !crossing_panel && px > panel_left - 22.0 && px < panel_right + 22.0;
    let (next_x, walking_across) = if crossing_panel {
        let walk_step = (165.0 * dt).max(2.0);
        (px + (target_x - px).clamp(-walk_step, walk_step), true)
    } else if stuck_in_panel {
        let push_step = (360.0 * dt).max(3.5);
        (px + (target_x - px).clamp(-push_step, push_step), false)
    } else {
        let smooth_k = 1.0 - (-7.5 * dt).exp();
        let max_step = (220.0 * dt).max(2.5);
        let delta = ((target_x - px) * smooth_k).clamp(-max_step, max_step);
        (px + delta, false)
    };
    let next_y = if lock_y {
        if (target_y - py).abs() <= 1.5 {
            target_y
        } else {
            let yk = 1.0 - (-16.0 * dt).exp();
            py + (target_y - py) * yk
        }
    } else {
        let smooth_k = 1.0 - (-7.5 * dt).exp();
        py + (target_y - py) * smooth_k
    };
    ([next_x, next_y], walking_across)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_buddy_side_does_not_flip_on_center_oscillation_or_within_cooldown() {
        // 岛仔未明显停靠在另一侧（center oscillation -> None）时，AI 仔保持原侧不翻转
        let (side, switched) = resolve_ai_buddy_side(
            Some(true),
            None,
            None,
            false,
            false,
            true,
            true,
            true,
            true,
            true,
            200.0,
            200.0,
            10.0,
            5.0,
        );
        assert!(side);
        assert!(!switched);

        // 冷却期 (< 1.8s) 内即使岛仔已在另一侧，也暂不切换
        let (side, switched) = resolve_ai_buddy_side(
            Some(true),
            None,
            Some(false),
            true,
            false,
            true,
            true,
            true,
            true,
            true,
            200.0,
            200.0,
            10.0,
            9.0,
        );
        assert!(side);
        assert!(!switched);

        // 冷却期过后且另一侧稳定、空间充足时，才切换过来
        let (side, switched) = resolve_ai_buddy_side(
            Some(true),
            None,
            Some(false),
            true,
            false,
            true,
            true,
            true,
            true,
            true,
            200.0,
            200.0,
            11.0,
            9.0,
        );
        assert!(!side);
        assert!(switched);
    }

    #[test]
    fn ai_buddy_preferred_side_sticks_until_cleared() {
        let (side, switched) = resolve_ai_buddy_side(
            Some(true),
            Some(false),
            Some(true),
            true,
            false,
            true,
            true,
            true,
            true,
            true,
            300.0,
            200.0,
            20.0,
            19.8,
        );
        assert!(!side);
        assert!(switched);

        // 下一帧即使岛仔在右侧，preferred_right=Some(false) 仍保持在左侧
        let (side2, switched2) = resolve_ai_buddy_side(
            Some(false),
            Some(false),
            Some(true),
            true,
            false,
            true,
            true,
            true,
            true,
            true,
            300.0,
            200.0,
            22.0,
            20.0,
        );
        assert!(!side2);
        assert!(!switched2);
    }

    #[test]
    fn ai_buddy_step_never_teleports_across_panel_and_locks_horizontal_line() {
        let mut pos = Some([720.0_f32, 34.0]);
        for _ in 0..30 {
            let prev_x = pos.unwrap()[0];
            let (next, walking) = step_ai_buddy_anchor(pos, 220.0, 34.0, 360.0, 580.0, true, 1.0 / 60.0, true);
            assert!(walking);
            assert!((next[0] - prev_x).abs() <= 5.0, "跨面板移动不得瞬移: {prev_x} -> {}", next[0]);
            assert!((next[1] - 34.0).abs() < 0.001, "应始终锁定在同一水平线上: {}", next[1]);
            pos = Some(next);
        }
        // 已落在左半区但靠近面板内侧时，平滑滑出而不直接瞬移
        let (pushed, walking2) = step_ai_buddy_anchor(Some([355.0, 34.0]), 280.0, 34.0, 360.0, 580.0, true, 1.0 / 60.0, true);
        assert!(!walking2);
        assert!(pushed[0] < 355.0 && (355.0 - pushed[0]) <= 7.0);
        assert!((pushed[1] - 34.0).abs() < 0.001);
    }

    #[test]
    fn clipboard_assist_classifies_english_and_error_stacks_safely() {
        assert_eq!(classify_clipboard_assist(""), None);
        assert_eq!(classify_clipboard_assist("https://github.com/Eternal3240/Auralsle"), None);
        assert_eq!(classify_clipboard_assist("short english"), None);
        assert_eq!(
            classify_clipboard_assist("这是一段较长的中文技术描述，里面虽然夹杂了 API 和 Rust 词汇但主体显然是中文而不是英文文章。"),
            None
        );
        assert_eq!(
            classify_clipboard_assist(
                "Modern desktop assistants should surface contextual help quietly without interrupting active user workflows or stealing focus."
            ),
            Some(ClipboardAssistKind::LongEnglish)
        );
        assert_eq!(
            classify_clipboard_assist(
                "error[E0308]: mismatched types\n  --> src/main.rs:42:5\npanicked at src/lib.rs:10:9"
            ),
            Some(ClipboardAssistKind::ErrorStack)
        );
    }

    #[test]
    fn click_disambiguation_prevents_double_triple_conflict() {
        let mut st = PetInteractState::default();
        // 双击：第 2 下先进入 PendingDouble，0.20s 未满不触发，0.29s 后仅触发一次
        assert_eq!(st.register_click(1.00), PetClickOutcome::Single);
        assert_eq!(st.register_click(1.16), PetClickOutcome::PendingDouble);
        assert!(!st.take_ready_double_click(1.36));
        assert!(st.take_ready_double_click(1.45));
        assert!(!st.take_ready_double_click(1.80));

        // 三击：第 3 下取消待定双击并直接返回 Triple，之后双击绝不误触发
        assert_eq!(st.register_click(1.00), PetClickOutcome::Single);
        assert_eq!(st.register_click(1.18), PetClickOutcome::PendingDouble);
        assert_eq!(st.register_click(1.34), PetClickOutcome::Triple);
        assert_eq!(st.pending_double_click_at, None);
        assert!(!st.take_ready_double_click(2.00));

        // 拖动或右键时取消待定双击
        assert_eq!(st.register_click(3.00), PetClickOutcome::Single);
        assert_eq!(st.register_click(3.15), PetClickOutcome::PendingDouble);
        st.cancel_pending_clicks();
        assert!(!st.take_ready_double_click(4.00));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardAssistKind {
    LongEnglish,
    ErrorStack,
}

/// 识别剪贴板内容是否属于「可一键翻译的长段英文」或「可一键代码解释的报错堆栈」。
pub fn classify_clipboard_assist(text: &str) -> Option<ClipboardAssistKind> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 4000 {
        return None;
    }
    let low = trimmed.to_ascii_lowercase();
    if trimmed.lines().count() == 1
        && (low.starts_with("http://") || low.starts_with("https://"))
        && !trimmed.contains(' ')
    {
        return None;
    }

    let is_error = low.contains("error[")
        || low.contains("traceback")
        || low.contains("exception:")
        || low.contains("panicked at")
        || low.contains("stack trace")
        || low.contains("failed to compile")
        || low.contains("syntaxerror")
        || low.contains("typeerror")
        || low.contains("referenceerror")
        || low.contains("nullpointerexception")
        || low.contains("segmentation fault")
        || low.contains("undefined reference");
    if is_error {
        return Some(ClipboardAssistKind::ErrorStack);
    }

    let char_count = trimmed.chars().count();
    if char_count < 80 {
        return None;
    }
    let mut non_ws = 0usize;
    let mut latin = 0usize;
    let mut han = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        non_ws += 1;
        if ch.is_ascii_alphabetic() {
            latin += 1;
        } else if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            han += 1;
        }
    }
    if non_ws == 0 || han >= 8 {
        return None;
    }
    let words = trimmed
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
        .count();
    if words >= 10 && (latin as f32 / non_ws as f32) >= 0.55 {
        return Some(ClipboardAssistKind::LongEnglish);
    }
    None
}

#[cfg(test)]
mod ai_buddy_click_tests {
    use super::*;

    #[test]
    fn ai_buddy_double_click_defers_until_timeout() {
        let mut st = PetInteractState::default();
        assert_eq!(st.register_ai_buddy_click(1.00, true), 1);
        assert_eq!(st.register_ai_buddy_click(1.18, true), 2);
        st.ai_buddy_pending_double_click_summary = Some("ok".to_owned());
        assert_eq!(st.take_ready_ai_buddy_double_click(1.30), None);
        assert_eq!(st.take_ready_ai_buddy_double_click(1.47), Some("ok".to_owned()));
        assert_eq!(st.take_ready_ai_buddy_double_click(1.60), None);
    }

    #[test]
    fn ai_buddy_triple_click_cancels_double_click_when_displaced() {
        let mut st = PetInteractState::default();
        assert_eq!(st.register_ai_buddy_click(2.00, true), 1);
        assert_eq!(st.register_ai_buddy_click(2.16, true), 2);
        st.ai_buddy_pending_double_click_summary = Some("should-cancel".to_owned());
        assert_eq!(st.register_ai_buddy_click(2.34, true), 3);
        assert_eq!(st.take_ready_ai_buddy_double_click(2.80), None);
    }

    #[test]
    fn pet_evolution_props_fish_and_pong_work() {
        assert_eq!(
            PetProp::from_live_ext(None, false, false, false, 1, (14, 0)),
            PetProp::MiniFan
        );
        assert_eq!(
            PetProp::from_live_ext(None, false, false, false, 0, (23, 45)),
            PetProp::BlanketCoffee
        );
        assert_eq!(
            PetProp::from_live_ext(None, false, false, false, 0, (2, 10)),
            PetProp::BlanketCoffee
        );
        let (idx, name) = PetInteractState::catch_focus_fish(42);
        assert!((idx as usize) < PetInteractState::FISH_SPECIES.len());
        assert!(!name.is_empty());

        let mut st = PetInteractState::default();
        st.start_pong(100.0, 40.0, 1.0);
        assert!(st.pong_active);
        st.pong_score = 7;
        assert_eq!(st.stop_pong(), 7);
        assert!(!st.pong_active);
        assert_eq!(st.pong_score, 0);
    }
}
