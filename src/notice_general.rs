//! BrimDeck「通知 › 通用」完整配置模型、专注/演示免打扰检测、视觉发光与液态流光特效、历史保留策略与示例调度。

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::epaint::Mesh;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use serde::{Deserialize, Serialize};

use crate::notice_sound::{self, SoundKind};

pub const FLASH_SECONDS_STEPS: &[f32] = &[0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
pub const STAY_SECONDS_MIN: u16 = 10;
pub const STAY_SECONDS_MAX: u16 = 180;
pub const STAY_SECONDS_STEP: u16 = 10;
pub const HISTORY_MAX_COUNT: usize = 500;
pub const HOVER_DELAY_FOR_BUTTONS_SECS: f64 = 0.5;

static STRIP_AGENTS_ENABLED: AtomicBool = AtomicBool::new(true);
static STRIP_ICONS_ENABLED: AtomicBool = AtomicBool::new(true);
static STRIP_MERGED_ENABLED: AtomicBool = AtomicBool::new(false);
static STRIP_SUMMARY_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn strip_agents_enabled() -> bool {
    STRIP_AGENTS_ENABLED.load(Ordering::Relaxed)
}

pub fn strip_icons_enabled() -> bool {
    STRIP_ICONS_ENABLED.load(Ordering::Relaxed)
}

pub fn strip_merged_enabled() -> bool {
    STRIP_MERGED_ENABLED.load(Ordering::Relaxed)
}

pub fn strip_summary_enabled() -> bool {
    STRIP_SUMMARY_ENABLED.load(Ordering::Relaxed)
}

pub fn sync_strip_flags(cfg: &NoticeGeneralConfig) {
    STRIP_AGENTS_ENABLED.store(cfg.strip_agents, Ordering::Relaxed);
    STRIP_ICONS_ENABLED.store(cfg.strip_icons, Ordering::Relaxed);
    STRIP_MERGED_ENABLED.store(cfg.strip_agents && cfg.strip_merged, Ordering::Relaxed);
    STRIP_SUMMARY_ENABLED.store(cfg.strip_summary, Ordering::Relaxed);
}

pub const APP_COLOR_KEY: &str = "app";
pub const SWATCH_COLORS: &[(&str, &str)] = &[
    ("", "白色"),
    ("#6FA0F2", "蓝色"),
    ("#6CC892", "绿色"),
    ("#EDA067", "琥珀色"),
    ("#EC7B7B", "红色"),
    ("#A88DEE", "紫色"),
    (APP_COLOR_KEY, "跟随应用图标的颜色"),
];

pub const DEFAULT_LIGHT_RGB: [u8; 3] = [0xF0, 0xF3, 0xF8];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeLevel {
    Plain,
    Flash,
    Stay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeEffect {
    Still,
    Glow,
    Liquid,
    LiquidOnly,
}

impl NoticeEffect {
    pub fn from_flags(liquid: bool, light: bool) -> Self {
        match (liquid, light) {
            (false, true) => Self::Glow,
            (true, false) => Self::LiquidOnly,
            (true, true) => Self::Liquid,
            (false, false) => Self::Still,
        }
    }

    pub fn flags(self) -> (bool, bool) {
        match self {
            Self::Still => (false, false),
            Self::Glow | Self::Liquid | Self::LiquidOnly => (false, true),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Still => "无动效",
            Self::Glow | Self::Liquid | Self::LiquidOnly => "外圈呼吸辉光",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeStyleConfig {
    pub effect: NoticeEffect,
    /// `""` 为白色，`"#RRGGBB"` 为指定色，`"app"` 为跟随应用图标颜色。
    pub color: String,
    /// 闪动停留时间（秒，取 `FLASH_SECONDS_STEPS`）。
    pub seconds: f32,
    /// 提示音 ID（`""` 无，内置 ID，或 `"file:flash/xxx.mp3"`）。
    pub sound: String,
}

impl Default for NoticeStyleConfig {
    fn default() -> Self {
        Self {
            effect: NoticeEffect::Glow,
            color: String::new(),
            seconds: 3.0,
            sound: notice_sound::DEFAULT_SHORT_SOUND.to_string(),
        }
    }
}

impl NoticeStyleConfig {
    pub fn default_stay() -> Self {
        Self {
            effect: NoticeEffect::Glow,
            color: String::new(),
            seconds: 3.0,
            sound: notice_sound::DEFAULT_LOOP_SOUND.to_string(),
        }
    }

    pub fn normalize(&mut self, kind: SoundKind) {
        if matches!(self.effect, NoticeEffect::Liquid | NoticeEffect::LiquidOnly) {
            self.effect = NoticeEffect::Glow;
        }
        self.seconds = step_flash_seconds(self.seconds);
        self.color = normalize_swatch_color(&self.color);
        self.sound = notice_sound::normalize_sound_id(Some(&self.sound), kind);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryRetention {
    ClearOnExit,
    Hours1,
    Days1,
    Days3,
    Days7,
    Days30,
}

impl HistoryRetention {
    pub const ALL: &'static [HistoryRetention] = &[
        Self::ClearOnExit,
        Self::Hours1,
        Self::Days1,
        Self::Days3,
        Self::Days7,
        Self::Days30,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClearOnExit => "退出时清空",
            Self::Hours1 => "1 小时",
            Self::Days1 => "1 天",
            Self::Days3 => "3 天",
            Self::Days7 => "7 天",
            Self::Days30 => "30 天",
        }
    }

    pub fn max_age_secs(self) -> Option<i64> {
        match self {
            Self::ClearOnExit => None,
            Self::Hours1 => Some(3600),
            Self::Days1 => Some(24 * 3600),
            Self::Days3 => Some(72 * 3600),
            Self::Days7 => Some(168 * 3600),
            Self::Days30 => Some(720 * 3600),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoticeGeneralConfig {
    // 收起外观（5 个开关）
    pub strip_icons: bool,
    pub strip_summary: bool,
    pub strip_agents: bool,
    pub strip_merged: bool,
    pub hover_stays: bool,
    // 闪动（Level 2）与常驻（Level 3）
    pub flash: NoticeStyleConfig,
    pub stay: NoticeStyleConfig,
    pub stay_seconds: u16,
    // 提示音全局音量（0..=100，步长 5）
    pub sound_volume: u8,
    // 免打扰
    pub respect_focus: bool,
    pub paused_until_unix: i64,
    // 通知历史保留策略
    pub history_retention: HistoryRetention,
}

impl Default for NoticeGeneralConfig {
    fn default() -> Self {
        Self {
            strip_icons: true,
            strip_summary: true,
            strip_agents: true,
            strip_merged: false,
            hover_stays: false,
            flash: NoticeStyleConfig::default(),
            stay: NoticeStyleConfig::default_stay(),
            stay_seconds: 60,
            sound_volume: notice_sound::DEFAULT_VOLUME,
            respect_focus: true,
            paused_until_unix: 0,
            history_retention: HistoryRetention::Days7,
        }
    }
}

impl NoticeGeneralConfig {
    fn path() -> PathBuf {
        crate::model::config_dir().join("notice-general.json")
    }

    pub fn load(legacy_alert_secs: u8) -> Self {
        let path = Self::path();
        if let Ok(raw) = fs::read(&path) {
            if let Ok(mut cfg) = serde_json::from_slice::<Self>(&raw) {
                cfg.normalize();
                return cfg;
            }
        }
        let mut cfg = Self::default();
        if (1..=10).contains(&legacy_alert_secs) {
            cfg.flash.seconds = step_flash_seconds(legacy_alert_secs as f32);
        }
        cfg.normalize();
        sync_strip_flags(&cfg);
        cfg
    }

    pub fn save(&self) {
        sync_strip_flags(self);
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = crate::model::atomic_write(&path, &bytes);
        }
    }

    pub fn normalize(&mut self) {
        self.flash.normalize(SoundKind::Short);
        self.stay.normalize(SoundKind::Loop);
        self.stay_seconds = self
            .stay_seconds
            .clamp(STAY_SECONDS_MIN, STAY_SECONDS_MAX);
        self.stay_seconds = ((self.stay_seconds + STAY_SECONDS_STEP / 2) / STAY_SECONDS_STEP)
            * STAY_SECONDS_STEP;
        self.stay_seconds = self.stay_seconds.clamp(STAY_SECONDS_MIN, STAY_SECONDS_MAX);
        self.sound_volume = ((self.sound_volume.min(100) + 2) / 5) * 5;
        if !self.strip_agents {
            self.strip_merged = false;
        }
    }

    pub fn style_for(&self, level: NoticeLevel) -> &NoticeStyleConfig {
        match level {
            NoticeLevel::Stay => &self.stay,
            _ => &self.flash,
        }
    }
}

pub fn step_flash_seconds(seconds: f32) -> f32 {
    if !seconds.is_finite() {
        return 3.0;
    }
    FLASH_SECONDS_STEPS
        .iter()
        .copied()
        .min_by(|a, b| (a - seconds).abs().total_cmp(&(b - seconds).abs()))
        .unwrap_or(3.0)
}

fn normalize_swatch_color(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.eq_ignore_ascii_case(APP_COLOR_KEY) {
        return APP_COLOR_KEY.to_string();
    }
    let upper = trimmed.to_ascii_uppercase();
    match upper.as_str() {
        "#6E9CF0" | "#9CB9FF" => "#6FA0F2".to_string(),
        "#5DC98C" | "#98DBB0" => "#6CC892".to_string(),
        "#F0A35E" | "#F0B37E" => "#EDA067".to_string(),
        "#EF6A6A" | "#E78284" => "#EC7B7B".to_string(),
        "#B58CF0" | "#B9A8FF" => "#A88DEE".to_string(),
        _ if SWATCH_COLORS.iter().any(|(c, _)| c.eq_ignore_ascii_case(&upper)) => upper,
        _ if upper.starts_with('#') && upper.len() == 7 && u32::from_str_radix(&upper[1..], 16).is_ok() => upper,
        _ => String::new(),
    }
}

pub fn parse_rgb_hex(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn swatch_display_color(value: &str) -> Color32 {
    match value {
        "" => Color32::from_rgb(DEFAULT_LIGHT_RGB[0], DEFAULT_LIGHT_RGB[1], DEFAULT_LIGHT_RGB[2]),
        APP_COLOR_KEY => Color32::from_rgb(0x6F, 0xA0, 0xF2),
        other => parse_rgb_hex(other)
            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
            .unwrap_or_else(|| Color32::from_rgb(DEFAULT_LIGHT_RGB[0], DEFAULT_LIGHT_RGB[1], DEFAULT_LIGHT_RGB[2])),
    }
}

// =========================================================================
// Windows 专注 / 演示 / 锁屏状态探测（NoticeQuiet）
// =========================================================================

#[derive(Clone, Debug, Default)]
pub struct QuietPollState {
    pub locked_or_away: bool,
    pub presentation_or_quiet: bool,
    pub focus_session_active: bool,
    pub focus_supported: bool,
    pub last_polled_unix: i64,
}

impl QuietPollState {
    pub fn refresh(&mut self, now_unix: i64) {
        if now_unix == self.last_polled_unix {
            return;
        }
        self.last_polled_unix = now_unix;
        #[cfg(windows)]
        {
            self.locked_or_away = win_quiet::is_session_locked().unwrap_or(false);
            self.presentation_or_quiet = win_quiet::is_presentation_or_quiet_time();
            let (supported, active) = win_quiet::query_focus_session();
            self.focus_supported = supported;
            self.focus_session_active = active;
        }
    }
}

#[cfg(windows)]
mod win_quiet {
    pub fn is_presentation_or_quiet_time() -> bool {
        use windows::Win32::UI::Shell::{
            SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME,
        };
        unsafe { SHQueryUserNotificationState() }
            .is_ok_and(|s| s == QUNS_PRESENTATION_MODE || s == QUNS_QUIET_TIME)
    }

    pub fn is_session_locked() -> Option<bool> {
        use windows::Win32::System::RemoteDesktop::{
            WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
        };
        let mut buf: windows::core::PWSTR = windows::core::PWSTR::null();
        let mut bytes: u32 = 0;
        let ok = unsafe {
            WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut buf,
                &mut bytes,
            )
        };
        if ok.is_err() || buf.0.is_null() {
            return None;
        }
        let result = unsafe {
            // WTSINFOEXW: Level (u32 @ 0) == 1, SessionFlags (i32 @ 16: 0=locked, 1=unlocked)
            if bytes >= 20 && *(buf.0 as *const u32) == 1 {
                match *((buf.0 as *const u8).add(16) as *const i32) {
                    0 => Some(true),
                    1 => Some(false),
                    _ => None,
                }
            } else {
                None
            }
        };
        unsafe { WTSFreeMemory(buf.0.cast()) };
        result
    }

    pub fn query_focus_session() -> (bool, bool) {
        // Windows 11 22H2+ (build >= 22621) 检测系统是否支持专注时段配置；
        // 返回 (supported, active) 且永不因 Win10/权限异常崩溃。
        // 注意：不能将 NOC_GLOBAL_SETTING_TOASTS_ENABLED==0 当作“专注模式”，否则用户仅仅关闭系统原生横幅以避免与灵屿重复弹窗时，会把灵屿通知一并误杀。
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        };
        let mut supported = false;
        unsafe {
            let mut key = HKEY::default();
            let subkey = windows::core::w!(
                "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.notifications.quiethourssettings\\windows.data.notifications.quiethourssettings"
            );
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey, 0, KEY_READ, &mut key).is_ok() {
                supported = true;
                let _ = RegCloseKey(key);
            }
        }
        (supported, false)
    }
}

// =========================================================================
// 视觉发光 + IslandLiquid 动效状态
// =========================================================================

#[derive(Clone, Debug)]
struct ActiveVisualFx {
    level: NoticeLevel,
    effect: NoticeEffect,
    color_rgb: [u8; 3],
    last_motion_at: f64,
    expires_at: f64,
    seed: u32,
}

pub struct NoticeGeneralRuntime {
    pub cfg: NoticeGeneralConfig,
    pub quiet: QuietPollState,
    pub quiet_suppressed_count: u32,
    was_quiet: bool,
    fx: Option<ActiveVisualFx>,
    liquid_cache: RefCell<Option<CachedLiquidModel>>,
    pub sample_counter: u32,
    pub last_import_error: Option<String>,
    pub volume_preview_due_at: Option<f64>,
    pub sound_test_playing_until: f64,
}

impl NoticeGeneralRuntime {
    pub fn load(legacy_alert_secs: u8) -> Self {
        let cfg = NoticeGeneralConfig::load(legacy_alert_secs);
        sync_strip_flags(&cfg);
        if cfg.paused_until_unix > 0 {
            crate::auralsle_ai_status::set_dnd_until(cfg.paused_until_unix);
        }
        Self {
            cfg,
            quiet: QuietPollState::default(),
            quiet_suppressed_count: 0,
            was_quiet: false,
            fx: None,
            liquid_cache: RefCell::new(None),
            sample_counter: 0,
            last_import_error: None,
            volume_preview_due_at: None,
            sound_test_playing_until: 0.0,
        }
    }

    pub fn save(&self) {
        sync_strip_flags(&self.cfg);
        self.cfg.save();
    }

    pub fn sync_pause_from_external_dnd(&mut self) {
        let ext = crate::auralsle_ai_status::dnd_until();
        if ext != self.cfg.paused_until_unix {
            self.cfg.paused_until_unix = ext;
            self.cfg.save();
        }
    }

    pub fn is_paused(&self, now_unix: i64) -> bool {
        let until = self.cfg.paused_until_unix.max(crate::auralsle_ai_status::dnd_until());
        until > now_unix
    }

    pub fn toggle_pause_1h(&mut self, now_unix: i64) {
        if self.is_paused(now_unix) {
            self.cfg.paused_until_unix = 0;
            crate::auralsle_ai_status::set_dnd_until(0);
        } else {
            let until = now_unix + 3600;
            self.cfg.paused_until_unix = until;
            crate::auralsle_ai_status::set_dnd_until(until);
        }
        self.cfg.save();
    }

    /// 每帧检查免打扰与音量测试延迟；当退出专注/暂停状态且期间有拦截通知时返回 `Some(count)` 以便提示汇总。
    pub fn tick(&mut self, now_app: f64, now_unix: i64, screen_locked: bool) -> Option<u32> {
        sync_strip_flags(&self.cfg);
        self.sync_pause_from_external_dnd();
        self.quiet.refresh(now_unix);

        if let Some(due) = self.volume_preview_due_at {
            if now_app >= due {
                self.volume_preview_due_at = None;
                let id = if self.cfg.flash.sound.is_empty() {
                    notice_sound::DEFAULT_SHORT_SOUND.to_string()
                } else {
                    self.cfg.flash.sound.clone()
                };
                notice_sound::player().preview(&id, self.cfg.sound_volume);
            }
        }

        if let Some(fx) = &mut self.fx {
            if now_app >= fx.expires_at {
                self.fx = None;
                notice_sound::player().stop_loop();
            }
        }

        let quiet_now = self.quiet_reason(now_unix, screen_locked).is_some();
        let summary = if self.was_quiet && !quiet_now && self.quiet_suppressed_count > 0 {
            let c = self.quiet_suppressed_count;
            self.quiet_suppressed_count = 0;
            Some(c)
        } else {
            None
        };
        if !quiet_now && self.cfg.paused_until_unix > 0 && now_unix >= self.cfg.paused_until_unix {
            self.cfg.paused_until_unix = 0;
            crate::auralsle_ai_status::set_dnd_until(0);
            self.cfg.save();
        }
        self.was_quiet = quiet_now;
        summary
    }

    pub fn quiet_reason(&self, now_unix: i64, screen_locked: bool) -> Option<String> {
        let until = self.cfg.paused_until_unix.max(crate::auralsle_ai_status::dnd_until());
        if until > now_unix {
            let dt = chrono::DateTime::<chrono::Local>::from(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(until as u64),
            );
            return Some(format!(
                "已暂停至 {}，期间的通知只进入通知页",
                dt.format("%H:%M")
            ));
        }
        if self.cfg.respect_focus
            && (screen_locked
                || self.quiet.locked_or_away
                || self.quiet.presentation_or_quiet
                || self.quiet.focus_session_active)
        {
            return Some("Windows 正处于专注、演示或锁定状态，提示暂不显示".to_string());
        }
        None
    }

    pub fn on_alert_started(
        &mut self,
        now_app: f64,
        level: NoticeLevel,
        app_rgb: Option<[u8; 3]>,
        play_audio: bool,
    ) {
        if level == NoticeLevel::Plain {
            return;
        }
        let style = self.cfg.style_for(level).clone();
        let duration = match level {
            NoticeLevel::Stay => self.cfg.stay_seconds as f64,
            NoticeLevel::Flash => style.seconds.max(0.5) as f64,
            NoticeLevel::Plain => 2.5,
        };
        self.on_alert_started_with_style(now_app, level, &style, duration, app_rgb, play_audio);
    }

    pub fn on_alert_started_with_style(
        &mut self,
        now_app: f64,
        level: NoticeLevel,
        style: &NoticeStyleConfig,
        duration_secs: f64,
        app_rgb: Option<[u8; 3]>,
        play_audio: bool,
    ) {
        if level == NoticeLevel::Plain {
            return;
        }
        let color_rgb = resolve_style_rgb(&style.color, app_rgb);
        let duration = duration_secs.max(0.5);
        self.sample_counter = self.sample_counter.wrapping_add(1);
        self.fx = Some(ActiveVisualFx {
            level,
            effect: style.effect,
            color_rgb,
            last_motion_at: now_app,
            expires_at: now_app + duration,
            seed: 769243480u32.wrapping_add(self.sample_counter.wrapping_mul(1664525)),
        });
        if play_audio {
            match level {
                NoticeLevel::Stay => {
                    notice_sound::player().start_loop(&style.sound, self.cfg.sound_volume);
                }
                NoticeLevel::Flash => {
                    notice_sound::player().play_once(&style.sound, self.cfg.sound_volume);
                }
                NoticeLevel::Plain => {}
            }
        }
    }

    pub fn on_alert_ended(&mut self) {
        self.fx = None;
        notice_sound::player().stop_loop();
    }

    pub fn schedule_volume_preview(&mut self, now_app: f64) {
        self.volume_preview_due_at = Some(now_app + 0.35);
    }

    fn with_liquid_model<R>(
        &self,
        body: Rect,
        radius: f32,
        seed: u32,
        liquid: bool,
        f: impl FnOnce(&CapsuleLiquidModel, f32) -> R,
    ) -> R {
        let k = (body.height() / 32.0).clamp(0.56, 1.30);
        let w_dip = (body.width() / k).max(8.0) as f64;
        let h_dip = (body.height() / k).max(8.0) as f64;
        let r_dip = ((radius / k) as f64)
            .min(w_dip * 0.5)
            .min(h_dip * 0.5)
            .max(1.5);
        let key = LiquidCacheKey {
            w_q: (w_dip * 2.0).round() as u32,
            h_q: (h_dip * 2.0).round() as u32,
            r_q: (r_dip * 2.0).round() as u32,
            seed,
            liquid,
        };
        let mut guard = self.liquid_cache.borrow_mut();
        let need_rebuild = guard.as_ref().is_none_or(|c| c.key != key);
        if need_rebuild {
            *guard = Some(CachedLiquidModel {
                key,
                model: CapsuleLiquidModel::new(w_dip, h_dip, r_dip, seed, liquid),
            });
        }
        let model = &guard.as_ref().unwrap().model;
        f(model, k)
    }

    /// 绘制胶囊外圈连续高斯呼吸灯效果（均匀环绕整个胶囊外圈，柔和明暗呼吸）。
    #[allow(clippy::too_many_arguments)]
    /// 当前是否有活跃的通知呼吸光效正在展示。
    pub fn is_light_active(&self, now_app: f64) -> bool {
        self.fx.as_ref().is_some_and(|fx| {
            now_app < fx.expires_at && fx.effect.flags().1
        })
    }

    /// 通用柔和呼吸光效（通知提醒、专辑封面跟随呼吸光边、高功耗暖色呼吸共享此渲染通道）。
    /// 胶囊模式下自动收紧扩散半径并钳制顶部边界，避免光晕超出屏幕顶边。
    #[allow(clippy::too_many_arguments)]
    pub fn paint_breathing_glow(
        &self,
        painter: &egui::Painter,
        body: Rect,
        radius: f32,
        base_col: Color32,
        breath: f32,
        env: f32,
        seed: u32,
        dark_surface: bool,
        is_mini: bool,
        is_notch: bool,
    ) {
        if body.width() < 12.0 || body.height() < 6.0 {
            return;
        }
        let g = (0.35 + 0.65 * breath) * env;
        if g <= 0.005 {
            return;
        }
        let luma = (0.299 * base_col.r() as f32 + 0.587 * base_col.g() as f32 + 0.114 * base_col.b() as f32) / 255.0;
        let strength = if dark_surface { 1.0 } else { 0.88 };
        let clip = painter.clip_rect();
        let top_avail_px = (body.top() - clip.top() - 1.2).max(0.0);
        let bot_avail_px = (clip.bottom() - body.bottom() - 1.2).max(0.0);
        let left_avail_px = (body.left() - clip.left() - 1.2).max(0.0);
        let right_avail_px = (clip.right() - body.right() - 1.2).max(0.0);
        let is_expanded_card = body.height() > 64.0;
        // 通知、音乐与高温呼吸统一复用同一套连续高斯网格渲染，四边自动钳制防裁切
        let reach_scale = 0.78 + 0.26 * breath;
        let max_reach_dip = if is_mini { 5.6 } else if is_expanded_card { 8.6 } else { 7.4 } * reach_scale;

        self.with_liquid_model(body, radius, seed, false, |model, k| {
            let n = model.outline.len();
            if n < 8 {
                return;
            }
            let emit_ring_mesh = |mesh_col: Color32, peak_alpha: f32, max_reach: f32| {
                const FRACS: &[f32] = &[-0.02, 0.04, 0.12, 0.24, 0.40, 0.58, 0.76, 0.90, 1.0];
                let mut mesh = Mesh::default();
                let rings = FRACS.len();
                mesh.vertices.reserve(rings * n);
                mesh.indices.reserve((rings - 1) * n * 6);
                for &frac in FRACS {
                    for pt in &model.outline {
                        let mut dist_dip = frac * max_reach;
                        if k > 0.01 {
                            if !is_notch && pt.ny < -0.08 {
                                let max_up_dip = (top_avail_px / (k * (-pt.ny).max(0.15))).min(max_reach);
                                dist_dip = dist_dip.min(max_up_dip);
                            }
                            if pt.ny > 0.08 {
                                let max_dn_dip = (bot_avail_px / (k * pt.ny.max(0.15))).min(max_reach);
                                dist_dip = dist_dip.min(max_dn_dip);
                            }
                            if pt.nx < -0.08 {
                                let max_l_dip = (left_avail_px / (k * (-pt.nx).max(0.15))).min(max_reach);
                                dist_dip = dist_dip.min(max_l_dip);
                            }
                            if pt.nx > 0.08 {
                                let max_r_dip = (right_avail_px / (k * pt.nx.max(0.15))).min(max_reach);
                                dist_dip = dist_dip.min(max_r_dip);
                            }
                        }
                        let px = (body.left() + (pt.x + pt.nx * dist_dip) * k).clamp(clip.left() + 0.8, clip.right() - 0.8);
                        let mut py = (body.top() + (pt.y + pt.ny * dist_dip) * k).clamp(clip.top() + 0.8, clip.bottom() - 0.8);
                        let edge_fade = if is_notch && pt.ny < -0.35 {
                            if py < body.top() {
                                py = body.top();
                            }
                            smoothstep(0.0, 5.5, pt.y) * 0.35 + 0.15
                        } else if !is_notch && pt.ny < -0.12 {
                            smoothstep(0.0, 4.5, top_avail_px) * 0.65 + 0.35
                        } else if pt.ny > 0.12 {
                            smoothstep(0.0, 4.5, bot_avail_px) * 0.72 + 0.28
                        } else {
                            1.0
                        };
                        let pos = Pos2::new(px, py);
                        let rad_w = if frac >= 0.999 {
                            0.0
                        } else {
                            let u = (frac.max(0.0) / 0.38).min(2.8);
                            (-u * u).exp()
                        };
                        let a = (peak_alpha * edge_fade * rad_w * 255.0)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        let col = Color32::from_rgba_unmultiplied(mesh_col.r(), mesh_col.g(), mesh_col.b(), a);
                        mesh.colored_vertex(pos, col);
                    }
                }
                for r_i in 0..(rings - 1) {
                    let row0 = (r_i * n) as u32;
                    let row1 = ((r_i + 1) * n) as u32;
                    for i in 0..n {
                        let j = (i + 1) % n;
                        let i = i as u32;
                        let j = j as u32;
                        mesh.add_triangle(row0 + i, row1 + i, row1 + j);
                        mesh.add_triangle(row0 + i, row1 + j, row0 + j);
                    }
                }
                painter.add(egui::Shape::mesh(mesh));
            };

            if !dark_surface && luma > 0.55 {
                emit_ring_mesh(Color32::BLACK, g * 0.18 * luma, max_reach_dip * 0.82);
            }
            let mesh_gain = if is_expanded_card { 0.36 } else { 0.44 };
            emit_ring_mesh(base_col, g * mesh_gain * strength, max_reach_dip);
        });

        // 外圈极细柔光边（柔和融入高斯光晕，不形成生硬线框）
        let rim_scale = if is_expanded_card { 0.55 } else { 0.75 };
        let rim_a = ((0.12 + 0.30 * breath) * env * strength * rim_scale * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        if rim_a > 2 {
            let rim_col = if !dark_surface && luma > 0.72 {
                Color32::from_rgba_unmultiplied(40, 48, 64, (rim_a as f32 * 0.65) as u8)
            } else {
                Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), rim_a)
            };
            let rim_w = 0.85 + 0.30 * breath;
            if !is_notch {
                let rim_rect = body.expand(0.5);
                let rim_r = (radius + 0.5).min(rim_rect.width().min(rim_rect.height()) * 0.5);
                painter.rect_stroke(rim_rect, rim_r, Stroke::new(rim_w, rim_col), egui::StrokeKind::Middle);
            } else {
                self.with_liquid_model(body, radius, seed, false, |model, k| {
                    let mut seg = Vec::with_capacity(model.outline.len());
                    for pt in &model.outline {
                        let px = body.left() + (pt.x + pt.nx * 0.6) * k;
                        let py = body.top() + (pt.y + pt.ny * 0.6) * k;
                        if pt.ny < -0.35 && py <= body.top() + 1.0 * k {
                            if seg.len() > 1 {
                                painter.add(egui::Shape::line(std::mem::take(&mut seg), Stroke::new(rim_w, rim_col)));
                            } else {
                                seg.clear();
                            }
                        } else {
                            seg.push(Pos2::new(px, py));
                        }
                    }
                    if seg.len() > 1 {
                        painter.add(egui::Shape::line(seg, Stroke::new(rim_w, rim_col)));
                    }
                });
            }
        }
    }

    pub fn paint_outer_glow(
        &self,
        painter: &egui::Painter,
        body: Rect,
        radius: f32,
        now_app: f64,
        dark_surface: bool,
        is_mini: bool,
        is_notch: bool,
    ) {
        let Some(fx) = &self.fx else {
            return;
        };
        if now_app >= fx.expires_at || body.width() < 12.0 || body.height() < 6.0 {
            return;
        }
        let (_, light) = fx.effect.flags();
        if !light {
            return;
        }
        let (g, breath, env) = fx_breathing_params(fx, now_app);
        if g <= 0.005 {
            return;
        }
        let base_col = Color32::from_rgb(fx.color_rgb[0], fx.color_rgb[1], fx.color_rgb[2]);
        self.paint_breathing_glow(painter, body, radius, base_col, breath, env, fx.seed, dark_surface, is_mini, is_notch);
    }
    /// 液态动效已按用户需求移除；保留空方法签名以兼容调用方。
    #[allow(clippy::too_many_arguments)]
    pub fn paint_liquid_overlay(
        &self,
        _painter: &egui::Painter,
        _body: Rect,
        _radius: f32,
        _now_app: f64,
        _dark_surface: bool,
        _is_mini: bool,
        _is_notch: bool,
        _surface_fill: Color32,
        _surface_rim: Color32,
    ) {
    }

    pub fn has_liquid_motion(&self, _now_app: f64) -> bool {
        false
    }

    pub fn has_active_animation(&self, now_app: f64) -> bool {
        let Some(fx) = &self.fx else {
            return false;
        };
        if now_app >= fx.expires_at {
            return false;
        }
        fx.effect.flags().1
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LiquidCacheKey {
    w_q: u32,
    h_q: u32,
    r_q: u32,
    seed: u32,
    liquid: bool,
}

struct CachedLiquidModel {
    key: LiquidCacheKey,
    model: CapsuleLiquidModel,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct OutlinePt {
    x: f32,
    y: f32,
    nx: f32,
    ny: f32,
    s: f64,
    u_x: f32,
}

#[allow(dead_code)]
#[derive(Clone)]
struct Ripple {
    corner: f64,
    dir: i32,
    born: f64,
    amp: f64,
    sigma: f64,
    speed: f64,
    life: f64,
    bead: f64,
    reach: f64,
}

#[allow(dead_code)]
struct CapsuleLiquidModel {
    outline: Vec<OutlinePt>,
    outline_len: f64,
    ripples: Vec<Ripple>,
    settled: f64,
}

#[allow(dead_code)]
impl CapsuleLiquidModel {
    const BAND: f64 = 5.0;
    const SEPARATION: f64 = 0.6;
    const FURY: f64 = 5.0;
    const RELAY_MOST: f64 = 200.0;

    fn new(width: f64, height: f64, radius: f64, seed: u32, liquid: bool) -> Self {
        let (outline, outline_len, corner_left, corner_right) =
            Self::build_capsule_outline(width, height, radius);
        let mut ripples = Vec::new();
        let mut settled = 0.0_f64;
        if liquid && outline_len > 1.0 {
            ripples = Self::spawn_ripples(outline_len, corner_left, corner_right, seed);
            for w in &ripples {
                settled = settled.max(w.born + w.life);
            }
            settled = settled.min(2.4);
        } else {
            let _ = corner_right;
        }
        Self {
            outline,
            outline_len,
            ripples,
            settled,
        }
    }

    fn build_capsule_outline(width: f64, height: f64, radius: f64) -> (Vec<OutlinePt>, f64, f64, f64) {
        const STEP: f64 = 1.8;
        let w = width.max(4.0);
        let h = height.max(4.0);
        let r = radius.min(w * 0.5).min(h * 0.5).max(1.5);
        let mut pts: Vec<OutlinePt> = Vec::with_capacity(96);
        let mut s = 0.0_f64;

        let push = |pts: &mut Vec<OutlinePt>, s: &mut f64, x: f64, y: f64, nx: f64, ny: f64| {
            if let Some(last) = pts.last() {
                let dx = x - last.x as f64;
                let dy = y - last.y as f64;
                let d = (dx * dx + dy * dy).sqrt();
                if d < 1e-4 {
                    return;
                }
                *s += d;
            }
            pts.push(OutlinePt {
                x: x as f32,
                y: y as f32,
                nx: nx as f32,
                ny: ny as f32,
                s: *s,
                u_x: (x / w).clamp(0.0, 1.0) as f32,
            });
        };

        let line = |pts: &mut Vec<OutlinePt>, s: &mut f64, x1: f64, y1: f64, x2: f64, y2: f64, nx: f64, ny: f64| {
            let dist = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
            let n = ((dist / STEP).ceil() as usize).max(1);
            for i in 1..=n {
                let f = i as f64 / n as f64;
                push(pts, s, x1 + (x2 - x1) * f, y1 + (y2 - y1) * f, nx, ny);
            }
        };

        let arc = |pts: &mut Vec<OutlinePt>, s: &mut f64, cx: f64, cy: f64, a1: f64, a2: f64| {
            let n = ((r * (a2 - a1).abs() / STEP).ceil() as usize).max(2);
            for i in 1..=n {
                let a = a1 + (a2 - a1) * (i as f64 / n as f64);
                push(pts, s, cx + r * a.cos(), cy + r * a.sin(), a.cos(), a.sin());
            }
        };

        push(&mut pts, &mut s, w * 0.5, 0.0, 0.0, -1.0);
        line(&mut pts, &mut s, w * 0.5, 0.0, w - r, 0.0, 0.0, -1.0);
        arc(&mut pts, &mut s, w - r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        let right_top_s = s;
        if h - 2.0 * r > 0.5 {
            line(&mut pts, &mut s, w, r, w, h - r, 1.0, 0.0);
        }
        let right_bot_s = s;
        let corner_right = 0.5 * (right_top_s + right_bot_s);
        arc(&mut pts, &mut s, w - r, h - r, 0.0, std::f64::consts::FRAC_PI_2);
        line(&mut pts, &mut s, w - r, h, r, h, 0.0, 1.0);
        arc(&mut pts, &mut s, r, h - r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
        let left_bot_s = s;
        if h - 2.0 * r > 0.5 {
            line(&mut pts, &mut s, 0.0, h - r, 0.0, r, -1.0, 0.0);
        }
        let left_top_s = s;
        let corner_left = 0.5 * (left_bot_s + left_top_s);
        arc(&mut pts, &mut s, r, r, std::f64::consts::PI, std::f64::consts::PI * 1.5);
        line(&mut pts, &mut s, r, 0.0, w * 0.5, 0.0, 0.0, -1.0);

        if pts.len() >= 2 {
            let first = pts[0];
            let last = pts[pts.len() - 1];
            let dx = first.x as f64 - last.x as f64;
            let dy = first.y as f64 - last.y as f64;
            let wrap_d = (dx * dx + dy * dy).sqrt();
            if wrap_d < 0.5 {
                pts.pop();
            }
            s += wrap_d;
        }
        (pts, s.max(1.0), corner_left, corner_right)
    }

    fn spawn_ripples(outline_len: f64, corner_left: f64, _corner_right: f64, seed: u32) -> Vec<Ripple> {
        struct Mulberry32(u32);
        impl Mulberry32 {
            fn next(&mut self) -> f64 {
                self.0 = self.0.wrapping_add(0x6D2B_79F5);
                let mut x = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
                x = (x.wrapping_add((x ^ (x >> 7)).wrapping_mul(61 | x))) ^ x;
                (x ^ (x >> 14)) as f64 / 4_294_967_296.0
            }
            fn exp(&mut self, mean: f64) -> f64 {
                let r = self.next().clamp(0.0, 0.999_999);
                -(1.0 - r).ln() * mean
            }
        }
        let mut rng = Mulberry32(seed);

        let span = outline_len / 2.0;
        let swell = smoothstep(0.0, 1.0, ((span - 2.0 * Self::RELAY_MOST) / Self::RELAY_MOST) as f32) as f64;
        let half = span * 0.5;
        let reach = half.min(Self::RELAY_MOST) * (1.0 - swell);

        let mut ripples = Vec::with_capacity(48);
        let add_pair = |ripples: &mut Vec<Ripple>, w: Ripple| {
            let mut mir = w.clone();
            mir.corner = outline_len - w.corner;
            mir.dir = -w.dir;
            ripples.push(w);
            ripples.push(mir);
        };

        let corner = corner_left;
        const INWARD: i32 = -1;
        add_pair(
            &mut ripples,
            Ripple {
                corner,
                dir: 0,
                born: 0.02,
                amp: Self::BAND * 0.85,
                sigma: 9.0,
                speed: 0.0,
                life: 0.45,
                bead: 0.0,
                reach: 0.0,
            },
        );
        let mut s = 0.06 + rng.next() * 0.04;
        while s < Self::SEPARATION {
            let n = if rng.next() < 0.2 + Self::FURY * 0.06 { 2 } else { 1 };
            for i in 0..n {
                let dir = if rng.next() < 0.68 { INWARD } else { -INWARD };
                let born = s + i as f64 * (0.02 + rng.next() * 0.05);
                let amp = 1.6 + rng.next() * 2.8;
                let sigma = 4.5 + rng.next() * 5.0;
                let speed = 220.0 + rng.next() * 200.0;
                let life = 0.6 + rng.next() * 0.45;
                let bead = if rng.next() < 0.4 { 1.3 + rng.next() * 1.1 } else { 0.0 };
                let mut r1 = Ripple {
                    corner,
                    dir,
                    born,
                    amp,
                    sigma,
                    speed,
                    life,
                    bead,
                    reach,
                };
                add_pair(&mut ripples, r1.clone());
                r1.dir = -dir;
                add_pair(&mut ripples, r1);
            }
            let p = s / Self::SEPARATION;
            s += 0.03 + rng.exp((0.2 - Self::FURY * 0.03).max(0.005) * if p < 0.8 { 1.0 } else { 1.0 + 4.0 * (p - 0.8) });
        }
        if swell > 0.0 {
            for i in 0..3 {
                let born = 0.05 + i as f64 * 0.19 + rng.next() * 0.04;
                let life = 1.1 + rng.next() * 0.1;
                let sigma = (half * 0.05).clamp(9.0, 120.0);
                let speed = half * 0.6 / (1.0 - (-0.6 * 0.6 * life).exp());
                let amp = (3.4 - i as f64 * 0.6) * swell;
                add_pair(
                    &mut ripples,
                    Ripple { corner, dir: INWARD, born, amp, sigma, speed, life, bead: 0.0, reach: 0.0 },
                );
                add_pair(
                    &mut ripples,
                    Ripple { corner, dir: -INWARD, born, amp, sigma, speed, life, bead: 0.0, reach: 0.0 },
                );
            }
        }

        // Relay
        const HAND: f64 = 0.75;
        const RISE: f64 = 0.08;
        const WEAKER: f64 = 0.8;
        let orig_count = ripples.len();
        for i in 0..orig_count {
            let mut w = ripples[i].clone();
            if w.dir == 0 || w.reach <= 0.0 {
                continue;
            }
            let mut left = w.reach;
            for _hop in 0..12 {
                let a = HAND * w.life;
                let run = w.speed * (1.0 - (-0.6 * a).exp()) / 0.6;
                left -= run;
                if left <= 0.0 {
                    break;
                }
                w = Ripple {
                    corner: w.corner + w.dir as f64 * run,
                    born: w.born + a - RISE,
                    amp: w.amp * WEAKER,
                    bead: 0.0,
                    ..w
                };
                ripples.push(w.clone());
            }
        }
        ripples
    }

    fn ripple_env(w: &Ripple, a: f64) -> f64 {
        let up = smoothstep(0.0, 1.0, (a / 0.08) as f32) as f64;
        let dn = smoothstep(0.0, 1.0, ((a - w.life * 0.6) / (w.life * 0.4)) as f32) as f64;
        up * (1.0 - dn)
    }

    fn ripple_place(w: &Ripple, a: f64) -> f64 {
        w.corner + w.dir as f64 * w.speed * (1.0 - (-0.6 * a).exp()) / 0.6
    }

    fn along(&self, a: f64, b: f64) -> f64 {
        let len = self.outline_len;
        let mut d = (a - b) % len;
        if d > len * 0.5 {
            d -= len;
        } else if d < -len * 0.5 {
            d += len;
        }
        d
    }

    fn edge_out_at(&self, s: f64, t: f64) -> f64 {
        let mut sum = 0.0_f64;
        for w in &self.ripples {
            let a = t - w.born;
            if a <= 0.0 || a >= w.life {
                continue;
            }
            let ds = self.along(s, Self::ripple_place(w, a));
            if ds.abs() > w.sigma * 3.5 {
                continue;
            }
            sum += w.amp * Self::ripple_env(w, a) * (-ds * ds / (2.0 * w.sigma * w.sigma)).exp();
        }
        Self::BAND * (sum / Self::BAND).tanh()
    }

    fn edge_outs(&self, t: f64, is_notch: bool) -> Vec<f64> {
        let mut out = vec![0.0_f64; self.outline.len()];
        for w in &self.ripples {
            let a = t - w.born;
            if a <= 0.0 || a >= w.life {
                continue;
            }
            let place = Self::ripple_place(w, a);
            let reach = w.sigma * 3.5;
            let height = w.amp * Self::ripple_env(w, a);
            let spread = 2.0 * w.sigma * w.sigma;
            for (i, pt) in self.outline.iter().enumerate() {
                let ds = self.along(pt.s, place);
                if ds.abs() <= reach {
                    out[i] += height * (-ds * ds / spread).exp();
                }
            }
        }
        for (i, v) in out.iter_mut().enumerate() {
            if *v <= 0.0 {
                *v = 0.0;
                continue;
            }
            let top_k = if is_notch && self.outline[i].ny < -0.25 {
                smoothstep(0.0, 5.5, self.outline[i].y) as f64
            } else {
                1.0
            };
            *v = Self::BAND * (*v / Self::BAND).tanh() * top_k;
        }
        out
    }

    fn beads(&self, t: f64, is_notch: bool) -> Vec<(f32, f32, f32)> {
        let mut circles = Vec::new();
        let n = self.outline.len();
        if n == 0 {
            return circles;
        }
        for w in &self.ripples {
            if w.bead <= 0.0 {
                continue;
            }
            let a = t - w.born;
            if a <= 0.06 || a >= w.life {
                continue;
            }
            let raw_s = Self::ripple_place(w, a) - w.dir as f64 * w.sigma * 1.7;
            let s = raw_s.rem_euclid(self.outline_len);
            let rb = w.bead * Self::ripple_env(w, a);
            if rb < 0.4 {
                continue;
            }
            let idx = ((s / self.outline_len) * (n - 1) as f64).round().clamp(0.0, (n - 1) as f64) as usize;
            let pt = &self.outline[idx];
            if is_notch && pt.ny < -0.25 && pt.y < 5.0 {
                continue;
            }
            let off = (Self::BAND - rb).min(self.edge_out_at(s, t) + rb + 0.7);
            circles.push((
                pt.x + pt.nx * off as f32,
                pt.y + pt.ny * off as f32,
                rb as f32,
            ));
        }
        circles
    }
}

fn fx_breathing_params(fx: &ActiveVisualFx, now_app: f64) -> (f32, f32, f32) {
    if fx.level == NoticeLevel::Plain {
        return (0.0, 0.0, 0.0);
    }
    let t_raw = (now_app - fx.last_motion_at).max(0.0);
    let rem = (fx.expires_at - now_app).max(0.0);
    let fade_in = smoothstep(0.0, 0.22, t_raw as f32);
    let fade_out = smoothstep(0.0, 0.40, rem as f32);
    let env = (fade_in * fade_out).clamp(0.0, 1.0);
    let phase = ((t_raw - 0.22).max(0.0) * std::f64::consts::TAU / 1.8) as f32;
    let breath = (0.5 + 0.5 * phase.cos()).clamp(0.0, 1.0);
    let g = (env * (0.28 + 0.72 * breath)).clamp(0.0, 1.0);
    (g, breath, env)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    if (b - a).abs() < 1e-6 {
        return 0.0;
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn resolve_style_rgb(color: &str, app_rgb: Option<[u8; 3]>) -> [u8; 3] {
    if color.eq_ignore_ascii_case(APP_COLOR_KEY) {
        return app_rgb.unwrap_or(DEFAULT_LIGHT_RGB);
    }
    parse_rgb_hex(color).unwrap_or(DEFAULT_LIGHT_RGB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_normalization_steps_seconds_and_swatches() {
        assert_eq!(step_flash_seconds(0.4), 0.5);
        assert_eq!(step_flash_seconds(2.7), 3.0);
        assert_eq!(step_flash_seconds(12.0), 10.0);
        assert_eq!(normalize_swatch_color("#6e9cf0"), "#6FA0F2");
        assert_eq!(normalize_swatch_color("APP"), "app");
        assert_eq!(normalize_swatch_color("not-a-color"), "");
    }

    #[test]
    fn config_normalize_clamps_stay_seconds_and_volume() {
        let mut cfg = NoticeGeneralConfig::default();
        cfg.stay_seconds = 17;
        cfg.sound_volume = 73;
        cfg.strip_agents = false;
        cfg.strip_merged = true;
        cfg.normalize();
        assert_eq!(cfg.stay_seconds, 20);
        assert_eq!(cfg.sound_volume, 75);
        assert!(!cfg.strip_merged);
    }

    #[test]
    fn flash_and_stay_visual_fx_stay_alive_within_window() {
        let mut st = NoticeGeneralRuntime {
            cfg: NoticeGeneralConfig::default(),
            quiet: QuietPollState::default(),
            quiet_suppressed_count: 0,
            was_quiet: false,
            fx: None,
            liquid_cache: RefCell::new(None),
            sample_counter: 0,
            last_import_error: None,
            volume_preview_due_at: None,
            sound_test_playing_until: 0.0,
        };
        st.on_alert_started(10.0, NoticeLevel::Flash, Some([110, 160, 245]), false);
        assert!(st.has_active_animation(10.22));
        assert!(!st.has_liquid_motion(10.22), "liquid motion must be disabled");
        let fx_flash = st.fx.as_ref().unwrap();
        assert!(fx_breathing_params(fx_flash, 10.22).0 > 0.85);
        assert!(fx_breathing_params(fx_flash, 11.12).0 >= 0.20);
        assert!(!st.has_active_animation(15.0));

        st.on_alert_started(20.0, NoticeLevel::Stay, None, false);
        assert!(st.has_active_animation(24.5));
        let fx_stay = st.fx.as_ref().unwrap();
        assert!(fx_breathing_params(fx_stay, 24.5).0 > 0.15);
        st.on_alert_ended();
        assert!(!st.has_active_animation(24.6));

        let mut legacy = NoticeStyleConfig {
            effect: NoticeEffect::Liquid,
            ..NoticeStyleConfig::default()
        };
        legacy.normalize(SoundKind::Short);
        assert_eq!(legacy.effect, NoticeEffect::Glow);
        let mut legacy_only = NoticeStyleConfig {
            effect: NoticeEffect::LiquidOnly,
            ..NoticeStyleConfig::default()
        };
        legacy_only.normalize(SoundKind::Loop);
        assert_eq!(legacy_only.effect, NoticeEffect::Glow);
    }
}

#[allow(dead_code)]
const DESIGN_SEED_DEFAULT: u32 = 769_243_480;
