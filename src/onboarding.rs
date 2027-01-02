//! 新手引导、版本更新指引与快捷键速查模块：
//! - 首次安装自动进入设置并展示 6 步交互式新手引导（基础偏好 → 外观搭档 → 双仔互动 → 页面切换 → 灵屿互联 → 功能模块），与设置左侧页签实时联动
//! - 版本更新后按开关自动进入设置并展示「本次更新亮点」6 步渐进引导（支持一键跳转设置页、不再自动弹出开关）
//! - 快捷键速查浮窗（不占主界面，按需弹出）

use eframe::egui::{self, Color32};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

const ID_UPDATE_OPEN: &str = "auraisle_update_guide_open_v2";
const ID_UPDATE_STEP: &str = "auraisle_update_guide_step_v2";
const ID_UPDATE_MINIMIZED: &str = "auraisle_update_guide_min_v2";
const ID_TOUR_OPEN: &str = "auraisle_new_user_tour_open_v2";
const ID_TOUR_STEP: &str = "auraisle_new_user_tour_step_v2";
const ID_TOUR_MINIMIZED: &str = "auraisle_tour_guide_min_v2";
const ID_TOUR_STAGE_DONE_AT: &str = "auraisle_tour_stage_done_at_v2";
const ID_SHORTCUTS_OPEN: &str = "auraisle_shortcuts_guide_open";
const ID_ACTIVE_PRESET: &str = "auraisle_active_starter_preset_v2";
const ID_PENDING_JUMP_TAB: &str = "auraisle_guide_pending_tab_v2";

// 无锁原子实践桥接状态（跨设置子视口与主岛顶层视口零延迟协同）
static TOUR_ACTIVE: AtomicBool = AtomicBool::new(false);
static TOUR_STAGE: AtomicU8 = AtomicU8::new(0);
static TOUR_DONE_MASK: AtomicU8 = AtomicU8::new(0);
static TOUR_ENLARGE_PAUSED: AtomicBool = AtomicBool::new(false);
static DEMO_THROW_COOKIE: AtomicBool = AtomicBool::new(false);
static DEMO_AI_SIDE_SWAP: AtomicBool = AtomicBool::new(false);

/// 当前是否正处于 5 阶段沉浸式新手引导中。
pub fn is_interactive_tour_active() -> bool {
    TOUR_ACTIVE.load(Ordering::Acquire)
}

/// 引导期间桌面顶层岛仔与 AI 仔临时放大倍率（全屏/锁屏自动暂退至 1.0）。
pub fn guide_mascot_scale_multiplier() -> f32 {
    if !cfg!(test)
        && TOUR_ACTIVE.load(Ordering::Acquire)
        && !TOUR_ENLARGE_PAUSED.load(Ordering::Acquire)
    {
        1.42
    } else {
        1.0
    }
}

/// 同步全屏/锁屏状态：全屏游戏/视频或锁屏期间暂退放大，不打断引导进度。
pub fn check_practice_timeout_or_lock(fullscreen_hidden: bool, screen_locked: bool) {
    TOUR_ENLARGE_PAUSED.store(fullscreen_hidden || screen_locked, Ordering::Release);
}

/// 主岛实操事件通知：第 0 阶段展开灵动岛完成。
pub fn notify_island_expanded() {
    if TOUR_ACTIVE.load(Ordering::Acquire) && TOUR_STAGE.load(Ordering::Acquire) == 0 {
        TOUR_DONE_MASK.fetch_or(1 << 0, Ordering::AcqRel);
    }
}

/// 主岛实操事件通知：第 2 阶段抚摸/点击/投喂双仔完成。
pub fn notify_mascot_interaction() {
    if TOUR_ACTIVE.load(Ordering::Acquire) && TOUR_STAGE.load(Ordering::Acquire) == 2 {
        TOUR_DONE_MASK.fetch_or(1 << 2, Ordering::AcqRel);
    }
}

/// 主岛实操事件通知：第 3 阶段滚轮或按键切换页面完成。
pub fn notify_page_switched() {
    if TOUR_ACTIVE.load(Ordering::Acquire) && TOUR_STAGE.load(Ordering::Acquire) == 3 {
        TOUR_DONE_MASK.fetch_or(1 << 3, Ordering::AcqRel);
    }
}

/// 当前新手引导所处阶段（0..=5）。
pub fn current_tour_stage() -> u8 {
    TOUR_STAGE.load(Ordering::Acquire)
}

/// 当前引导阶段实操动作是否已完成（第 5 屏庆祝态默认返回 `true`）。
pub fn current_tour_stage_done() -> bool {
    let stage = TOUR_STAGE.load(Ordering::Acquire);
    if stage >= 5 {
        return true;
    }
    (TOUR_DONE_MASK.load(Ordering::Acquire) & (1 << stage)) != 0
}

/// 当当前设置页正是引导聚焦目标时，返回一行贴合 Fluent 风格的实操指引横幅文案。
pub fn active_page_helper_tip(ctx: &egui::Context, cur_tab: usize) -> Option<&'static str> {
    let tour_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_TOUR_OPEN)).unwrap_or(false));
    let upd_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_UPDATE_OPEN)).unwrap_or(false));
    if !tour_open && !upd_open {
        return None;
    }
    if active_guide_tab(ctx) != Some(cur_tab) {
        return None;
    }
    if tour_open {
        let stage = TOUR_STAGE.load(Ordering::Acquire);
        let msg = match stage {
            0 => "第 1 步实操：请将鼠标移至屏幕顶部，点击呼吸光环标出的灵屿胶囊展开主岛；也可先在下方挑选主题与停靠位置",
            1 => "第 2 步实操：点选下方任意「AI 专属形象」或「精选自由形态」，顶部放大的 Claude × Ollama 双仔会同步变身",
            2 => "第 3 步实操：去屏幕顶部戳戳或拖出正在领航的双仔伙伴体验重力沙盒与窗口站立，也可点「扔块测试饼干」",
            3 => "第 4 步实操：滚轮切页逛逛岛上小工具，也可按 Alt+Space 直呼 Spotlight 自然语言宏、钉图与时光胶囊",
            4 => "第 5 步：在下方「局域网快传」开启灵屿互联，手机扫码或用伴侣 App 即可无感互联、互传文件与镜像通知",
            _ => "引导即将完成：在下方「功能模块」随时按需开关扩展工具，让灵屿始终轻盈顺手",
        };
        Some(msg)
    } else {
        let msg = match cur_tab {
            20 => "v6.0.0 新功能：左右弹性分舱快传、全新 Android 伴侣 App v6.4.0（液态玻璃底栏/应用通知白名单/截屏秒传/无保存预览）与互联诊断",
            11 => "v6.0.0 新功能：AI 编队黑板实时展示多 AI 并发甘特条、撞文件红灯预警与内联 Allow / Deny",
            17 => "v6.0.0 新功能：开启真·重力桌宠物理沙盒与窗口站立，拖出岛外松手即可落到窗口顶边或任务栏",
            13 => "v6.0.0 新功能：实时硬件热力边框支持胶囊外环与整屏超薄灯带，并可选 OpenRGB 外设联动",
            0 => "v6.0.0 新功能：自然语言宏流水线、日终时光胶囊人生小票、悬浮钉图/解二维码/表格转 CSV 全集成",
            6 => "通知聚合：本机通知、邮箱验证码与 OPPO 互联镜像消息统一聚合，支持外圈呼吸辉光与隐私遮罩",
            21 => "v6.0.0 模块管理：按需组合 15+ 效率工具与局域网/AI 编队能力，按 Alt+Space 随时直达",
            _ => "跟随下方导览卡片继续浏览 v6.0.0 旗舰版新功能亮点",
        };
        Some(msg)
    }
}

/// 请求顶层桌面岛仔播放一次测试饼干投喂动作。
pub fn trigger_throw_cookie() {
    DEMO_THROW_COOKIE.store(true, Ordering::Release);
}

/// 请求顶层 AI 仔走去主板另一侧做现场走位演示。
pub fn trigger_demo_ai_side_swap() {
    DEMO_AI_SIDE_SWAP.store(true, Ordering::Release);
}

/// 主岛帧循环消费一次性演示脉冲：`(throw_cookie, ai_side_swap)`。
pub fn take_demo_triggers() -> (bool, bool) {
    (
        DEMO_THROW_COOKIE.swap(false, Ordering::AcqRel),
        DEMO_AI_SIDE_SWAP.swap(false, Ordering::AcqRel),
    )
}

/// 更新引导每一步对应的设置左侧页签（v6.0.0 旗舰版 6 步导览）：
/// 0=设备/局域网快传(20), 1=AI(11), 2=岛仔(17), 3=系统性能(13), 4=常规(0), 5=功能模块(21)
pub const UPDATE_GUIDE_TABS: [usize; 6] = [20, 11, 17, 13, 0, 21];

/// 新手引导每一步对应的设置左侧页签：
/// 0=常规(0), 1=岛仔·外观造型(17), 2=岛仔·互动与行为(17), 3=页面管理(10), 4=设备·灵屿互联(20), 5=功能模块(21)
pub const NEW_USER_TOUR_TABS: [usize; 6] = [0, 17, 17, 10, 20, 21];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpTarget {
    None,
    General,
    Pages,
    MascotGuide,
    Shortcuts,
    Backup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupGuide {
    NewUser,
    Update,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuideAction {
    pub jump_tab: Option<usize>,
    pub jump_mascot_subtab: Option<usize>,
    pub open_shortcuts: bool,
    pub settings_changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarterPreset {
    CleanDaily,
    StudyWork,
    Developer,
    AllEnabled,
}

impl StarterPreset {
    pub const ALL: [Self; 4] = [
        Self::CleanDaily,
        Self::StudyWork,
        Self::Developer,
        Self::AllEnabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CleanDaily => "清爽日常",
            Self::StudyWork => "学习办公",
            Self::Developer => "开发者",
            Self::AllEnabled => "全部开启",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::CleanDaily => "音乐 · 专注 · 饮水 · 置物 · 天气",
            Self::StudyWork => "专注 · 饮水 · 待办 · 邮箱 · 日程 · 翻译",
            Self::Developer => "AI 额度 · Agent · 系统性能 · 剪贴板 · 电池",
            Self::AllEnabled => "保留全部功能页面与模块能力",
        }
    }

    /// 仅更新 `Settings::visible_pages`（纯内存，供单元测试与预览使用）。
    pub fn apply_settings_only(self, settings: &mut crate::model::Settings) {
        let len = settings.visible_pages.len();
        let set_on = |vis: &mut [bool], idxs: &[usize]| {
            for v in vis.iter_mut() {
                *v = false;
            }
            for &i in idxs {
                if i < vis.len() {
                    vis[i] = true;
                }
            }
        };
        match self {
            // 音乐(0) 专注(1) 饮水健康(2) 置物(3) 待办/课程(4)
            Self::CleanDaily => set_on(&mut settings.visible_pages, &[0, 1, 2, 3, 4]),
            // 专注(1) 饮水健康(2) 置物(3) 待办/课程(4) 邮箱(5) 日程(7)
            Self::StudyWork => set_on(&mut settings.visible_pages, &[1, 2, 3, 4, 5, 7]),
            // AI额度(6) Agent(8) 系统性能(9)
            Self::Developer => set_on(&mut settings.visible_pages, &[6, 8, 9]),
            // 全部基础页开启
            Self::AllEnabled => set_on(&mut settings.visible_pages, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
        }
        if len > 0 && !settings.visible_pages.iter().any(|&v| v) {
            settings.visible_pages[0] = true;
        }
    }

    pub fn apply(self, settings: &mut crate::model::Settings) {
        self.apply_settings_only(settings);
        if !cfg!(test) {
            crate::auralsle_ai_status::config::update(|c| match self {
                Self::CleanDaily => {
                    c.mod_music_enabled = true;
                    c.mod_focus_enabled = true;
                    c.mod_health_enabled = true;
                    c.mod_shelf_enabled = true;
                    c.mod_weather_enabled = true;
                    c.mod_clipboard_enabled = true;
                    c.mod_bt_devices_enabled = true;
                }
                Self::StudyWork => {
                    c.mod_focus_enabled = true;
                    c.mod_health_enabled = true;
                    c.mod_shelf_enabled = true;
                    c.mod_mail_enabled = true;
                    c.mod_calendar_enabled = true;
                    c.mod_course_enabled = true;
                    c.mod_clipboard_enabled = true;
                    c.mod_translate_enabled = true;
                }
                Self::Developer => {
                    c.mod_ai_quota_enabled = true;
                    c.mod_ai_status_enabled = true;
                    c.mod_widgets_sysmon_enabled = true;
                    c.mod_clipboard_enabled = true;
                    c.mod_translate_enabled = true;
                    c.notebook_battery_enabled = true;
                }
                Self::AllEnabled => {
                    c.mod_music_enabled = true;
                    c.mod_focus_enabled = true;
                    c.mod_health_enabled = true;
                    c.mod_shelf_enabled = true;
                    c.mod_clipboard_enabled = true;
                    c.mod_mail_enabled = true;
                    c.mod_calendar_enabled = true;
                    c.mod_course_enabled = true;
                    c.mod_ai_status_enabled = true;
                    c.mod_ai_quota_enabled = true;
                    c.mod_weather_enabled = true;
                    c.mod_translate_enabled = true;
                    c.mod_widgets_sysmon_enabled = true;
                    c.mod_bt_devices_enabled = true;
                    c.mod_display_brightness_enabled = true;
                    c.notebook_battery_enabled = true;
                }
            });
            settings.save();
        }
    }
}

/// 判断本地配置目录是否已有历史配置档案（必须在 `Settings::load()` / `config::update()` 落盘前调用）。
pub fn has_existing_profile(dir: &std::path::Path) -> bool {
    [
        "settings.txt",
        "settings.json",
        "ai_status.json",
        "config.json",
        "water.json",
        "mail.txt",
        "calendar.json",
        "update-check.json",
    ]
    .iter()
    .any(|name| dir.join(name).exists())
}

/// 决定启动后是否需要自动弹出设置并进行对应引导：
/// 1) 所有尚未体验过新版 4 阶段双仔实操引导的用户（含从旧版升级的老用户），优先走一遍新手实操引导；
/// 2) 后续版本升级按 `auto_open_settings_on_update` 展示版本更新亮点引导。
pub fn decide_startup_guide(
    interactive_onboarding_v2_done: bool,
    has_profile: bool,
    onboarding_completed: bool,
    last_seen_version: &str,
    auto_open_settings_on_update: bool,
    current_version: &str,
) -> Option<StartupGuide> {
    if !interactive_onboarding_v2_done {
        Some(StartupGuide::NewUser)
    } else if !has_profile && !onboarding_completed {
        Some(StartupGuide::NewUser)
    } else if last_seen_version != current_version {
        if auto_open_settings_on_update {
            Some(StartupGuide::Update)
        } else {
            None
        }
    } else {
        None
    }
}

/// 在设置窗口上下文中激活指定的启动引导（与左侧页签同步），并返回应跳转的初始页签索引。
pub fn activate_startup_guide(ctx: &egui::Context, guide: StartupGuide) -> usize {
    match guide {
        StartupGuide::NewUser => {
            open_quick_tour(ctx);
            NEW_USER_TOUR_TABS[0]
        }
        StartupGuide::Update => {
            if !cfg!(test) {
                let cfg = crate::auralsle_ai_status::config::get();
                if !cfg.onboarding_completed || !cfg.interactive_onboarding_v2_done {
                    crate::auralsle_ai_status::config::update(|c| {
                        c.onboarding_completed = true;
                        c.interactive_onboarding_v2_done = true;
                    });
                }
            }
            open_whats_new(ctx);
            UPDATE_GUIDE_TABS[0]
        }
    }
}

/// 当设置窗口被关闭时收尾：关闭交互式引导并记录版本号，防止下次反复弹出。
pub fn on_settings_closed(ctx: &egui::Context) {
    let wn_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_UPDATE_OPEN)).unwrap_or(false));
    let tour_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_TOUR_OPEN)).unwrap_or(false));
    if !wn_open && !tour_open {
        TOUR_ACTIVE.store(false, Ordering::Release);
        TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);
        return;
    }
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(ID_UPDATE_OPEN), false);
        d.insert_temp(egui::Id::new(ID_TOUR_OPEN), false);
        d.insert_temp(egui::Id::new(ID_TOUR_STAGE_DONE_AT), None::<(u8, f64)>);
    });
    TOUR_ACTIVE.store(false, Ordering::Release);
    TOUR_STAGE.store(0, Ordering::Release);
    TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);
    if !cfg!(test) {
        let cur_ver = env!("CARGO_PKG_VERSION").to_owned();
        crate::auralsle_ai_status::config::update(|c| {
            c.last_seen_version = cur_ver.clone();
            c.onboarding_completed = true;
            c.interactive_onboarding_v2_done = true;
        });
    }
}

/// 返回当前引导高亮指向的设置页签索引（用于侧边栏实时高亮）。
pub fn active_guide_tab(ctx: &egui::Context) -> Option<usize> {
    if ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_UPDATE_OPEN)).unwrap_or(false)) {
        let step = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(ID_UPDATE_STEP)).unwrap_or(0)) as usize;
        return Some(UPDATE_GUIDE_TABS[step.min(UPDATE_GUIDE_TABS.len() - 1)]);
    }
    if ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_TOUR_OPEN)).unwrap_or(false)) {
        let step = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(ID_TOUR_STEP)).unwrap_or(0)) as usize;
        return Some(NEW_USER_TOUR_TABS[step.min(NEW_USER_TOUR_TABS.len() - 1)]);
    }
    None
}

pub fn is_any_guide_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(egui::Id::new(ID_UPDATE_OPEN)).unwrap_or(false)
            || d.get_temp::<bool>(egui::Id::new(ID_TOUR_OPEN)).unwrap_or(false)
            || d.get_temp::<bool>(egui::Id::new(ID_SHORTCUTS_OPEN)).unwrap_or(false)
    })
}

/// 兼容旧调用方的空壳（引导已统一迁入设置窗口 `draw_guide` 中渲染）。
pub fn draw_windows(_ctx: &egui::Context, _settings: &mut crate::model::Settings) -> JumpTarget {
    JumpTarget::None
}

fn mark_guide_finished(disable_auto_update_guide: bool) {
    TOUR_ACTIVE.store(false, Ordering::Release);
    TOUR_STAGE.store(0, Ordering::Release);
    TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);
    if cfg!(test) {
        return;
    }
    let cur_ver = env!("CARGO_PKG_VERSION").to_owned();
    crate::auralsle_ai_status::config::update(|c| {
        c.last_seen_version = cur_ver.clone();
        c.onboarding_completed = true;
        c.interactive_onboarding_v2_done = true;
        if disable_auto_update_guide {
            c.auto_open_settings_on_update = false;
        }
    });
}

fn accent_fg(acc: Color32) -> Color32 {
    let luma = acc.r() as f32 * 0.299 + acc.g() as f32 * 0.587 + acc.b() as f32 * 0.114;
    if luma > 175.0 {
        Color32::from_rgb(18, 22, 28)
    } else {
        Color32::WHITE
    }
}

fn draw_bullet(ui: &mut egui::Ui, text: &str, dot_col: Color32, text_col: Color32) {
    ui.horizontal_top(|ui| {
        ui.add_space(2.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 2.6, dot_col);
        ui.label(egui::RichText::new(crate::locale::tx(text)).size(12.2).color(text_col));
    });
}

fn draw_step_dots(
    ui: &mut egui::Ui,
    step: usize,
    total: usize,
    acc: Color32,
    muted_track: Color32,
) -> Option<usize> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for idx in 0..total {
            let active = idx == step;
            let done = idx < step;
            let w = if active { 22.0 } else { 8.0 };
            let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 8.0), egui::Sense::click());
            let fill = if active {
                acc
            } else if done {
                acc.gamma_multiply(0.55)
            } else {
                muted_track
            };
            ui.painter().rect_filled(r, 4.0, fill);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && idx != step {
                picked = Some(idx);
            }
        }
    });
    picked
}

struct CoachPalette {
    bg: Color32,
    card_inner: Color32,
    border: Color32,
    title: Color32,
    body: Color32,
    muted: Color32,
    pill_bg: Color32,
    btn_secondary: Color32,
    btn_secondary_border: Color32,
    btn_secondary_text: Color32,
    track: Color32,
    acc: Color32,
    acc_fg: Color32,
}

impl CoachPalette {
    fn from_theme(ctx: &egui::Context, dark: bool) -> Self {
        let acc = crate::auralsle_ai_status::plugins::active_accent_color();
        let acc_fg = accent_fg(acc);
        let skin = crate::extras::current_settings_skin_theme(ctx);
        if dark {
            let bg = crate::paint::mix(skin.bg_card, Color32::WHITE, 0.045);
            let card_inner = crate::paint::mix(skin.bg_main, Color32::BLACK, 0.14);
            let border = Color32::from_rgb(72, 76, 88);
            let btn_secondary = skin.bg_ctrl;
            let btn_secondary_border = Color32::from_rgb(68, 72, 84);
            let pill_bg = crate::paint::mix(skin.bg_ctrl, acc, 0.22);
            Self {
                bg,
                card_inner,
                border,
                title: Color32::from_rgb(245, 247, 252),
                body: Color32::from_rgb(214, 220, 232),
                muted: Color32::from_rgb(154, 162, 178),
                pill_bg,
                btn_secondary,
                btn_secondary_border,
                btn_secondary_text: Color32::from_rgb(232, 236, 244),
                track: Color32::from_rgb(64, 68, 78),
                acc,
                acc_fg,
            }
        } else {
            let bg = skin.bg_card;
            let card_inner = crate::paint::mix(skin.bg_main, Color32::BLACK, 0.02);
            let border = skin.border;
            let btn_secondary = skin.bg_ctrl;
            let btn_secondary_border = skin.border;
            let pill_bg = crate::paint::mix(skin.bg_ctrl, acc, 0.14);
            Self {
                bg,
                card_inner,
                border,
                title: Color32::from_rgb(24, 26, 32),
                body: Color32::from_rgb(52, 58, 70),
                muted: Color32::from_rgb(104, 112, 128),
                pill_bg,
                btn_secondary,
                btn_secondary_border,
                btn_secondary_text: Color32::from_rgb(38, 42, 52),
                track: Color32::from_rgb(212, 217, 226),
                acc,
                acc_fg,
            }
        }
    }
}

fn fluent_secondary_btn(label: &str, pal: &CoachPalette, size: f32) -> egui::Button<'static> {
    egui::Button::new(
        egui::RichText::new(crate::locale::tx(label))
            .size(size)
            .color(pal.btn_secondary_text),
    )
    .fill(pal.btn_secondary)
    .stroke(egui::Stroke::new(1.0_f32, pal.btn_secondary_border))
    .corner_radius(egui::CornerRadius::same(7))
}

fn paint_fluent_card_accents(ui: &egui::Ui, card_rect: egui::Rect, pal: &CoachPalette) {
    let accent_pill = egui::Rect::from_min_size(
        egui::pos2(card_rect.left() + 1.0, card_rect.top() + 16.0),
        egui::vec2(3.0, 22.0),
    );
    ui.painter().rect_filled(accent_pill, 1.5, pal.acc);
}

/// 引导浮卡左侧 124×124 实时双仔协同迷你舞台（Claude 像素螃蟹 + Ollama 小羊驼同排互动）。
fn draw_duo_coach_stage(
    ui: &mut egui::Ui,
    stage: u8,
    mission_done: bool,
    dark: bool,
    now: f32,
    pal: &CoachPalette,
) {
    use crate::auralsle_ai_status::aora_face::{self, BodyShape, ClawdMood};

    let stage_size = egui::vec2(124.0, 124.0);
    let (rect, _) = ui.allocate_exact_size(stage_size, egui::Sense::hover());
    let stroke_col = if mission_done {
        Color32::from_rgb(52, 211, 153)
    } else {
        pal.border
    };
    ui.painter().rect_filled(rect, 11.0, pal.card_inner);
    ui.painter().rect_stroke(
        rect,
        11.0,
        egui::Stroke::new(if mission_done { 1.4_f32 } else { 1.0_f32 }, stroke_col),
        egui::StrokeKind::Inside,
    );

    let card = crate::paint::Card::new(ui, rect.min, rect);
    let amp = if mission_done || stage == 5 { 3.5_f32 } else { 1.3_f32 };
    let freq = if mission_done || stage == 5 { 6.2_f32 } else { 2.3_f32 };
    let bob_l = -(now * freq).sin().abs() * amp;
    let bob_r = -((now * freq + 0.9).sin()).abs() * amp;
    let gaze_x = if mission_done { 0.0 } else { (now * 1.4).sin() * 0.45 };
    let (claude_mood, ollama_mood) = if mission_done || stage == 5 {
        (ClawdMood::Dance, ClawdMood::Happy)
    } else if stage == 2 {
        (ClawdMood::Petted, ClawdMood::Happy)
    } else if stage == 3 {
        (ClawdMood::Working, ClawdMood::Working)
    } else if stage == 4 {
        (ClawdMood::Happy, ClawdMood::Working)
    } else {
        (ClawdMood::Happy, ClawdMood::Idle)
    };
    let c_col = aora_face::resolve_ai_agent_color(BodyShape::Clawd, Color32::WHITE, 0, false);
    let o_col = aora_face::resolve_ai_agent_color(BodyShape::Ollama, Color32::WHITE, 0, false);

    aora_face::draw_ai_agent_mascot(
        &card,
        38.0,
        56.0 + bob_l,
        20.5,
        BodyShape::Clawd,
        claude_mood,
        now,
        [gaze_x, -0.1],
        c_col,
        None,
        true,
    );
    aora_face::draw_ai_agent_mascot(
        &card,
        86.0,
        56.0 + bob_r,
        20.5,
        BodyShape::Ollama,
        ollama_mood,
        now + 0.4,
        [-gaze_x, -0.1],
        o_col,
        None,
        true,
    );

    let badge_rect = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.bottom() - 15.0),
        egui::vec2(106.0, 18.0),
    );
    let badge_fill = if mission_done {
        Color32::from_rgba_unmultiplied(16, 185, 129, if dark { 46 } else { 32 })
    } else {
        pal.pill_bg
    };
    let badge_text = if stage == 5 {
        "🎉 搭档就绪"
    } else if mission_done {
        "✓ 实操已完成"
    } else {
        "Claude × Ollama"
    };
    let badge_col = if mission_done || stage == 5 {
        if dark { Color32::from_rgb(110, 231, 183) } else { Color32::from_rgb(5, 150, 105) }
    } else {
        pal.acc
    };
    ui.painter().rect_filled(badge_rect, 9.0, badge_fill);
    ui.painter().text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        crate::locale::tx(badge_text),
        egui::FontId::proportional(10.0),
        badge_col,
    );
    let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
}

/// 在设置窗口内绘制当前活跃的新用户引导、版本更新亮点引导与快捷键速查浮层。
pub fn draw_guide(ctx: &egui::Context, settings: &mut crate::model::Settings, dark: bool) -> GuideAction {
    if cfg!(test) {
        return GuideAction::default();
    }
    let mut action = GuideAction {
        jump_tab: ctx.data_mut(|d| {
            let pending = d.get_temp::<Option<usize>>(egui::Id::new(ID_PENDING_JUMP_TAB)).flatten();
            if pending.is_some() {
                d.insert_temp(egui::Id::new(ID_PENDING_JUMP_TAB), None::<usize>);
            }
            pending
        }),
        ..Default::default()
    };
    let pal = CoachPalette::from_theme(ctx, dark);
    let cur_ver = env!("CARGO_PKG_VERSION");

    let mut wn_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_UPDATE_OPEN)).unwrap_or(false));
    let mut tour_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_TOUR_OPEN)).unwrap_or(false));
    let mut sc_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_SHORTCUTS_OPEN)).unwrap_or(false));

    let vp_rect = ctx.input(|i| {
        i.viewport()
            .inner_rect
            .map(|r| egui::Rect::from_min_size(egui::Pos2::ZERO, r.size()))
            .unwrap_or_else(|| i.screen_rect())
    });
    let coach_offset_x = if vp_rect.width() >= 860.0 { 104.0 } else { 0.0 };

    // 1. 更新后 6 步 v6.0.0 旗舰版亮点功能引导（底中交互导览卡，支持一键「收起」为单行轻胶囊不遮挡设置）
    if wn_open {
        TOUR_ACTIVE.store(false, Ordering::Release);
        let mut step = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(ID_UPDATE_STEP)).unwrap_or(0)).min(5);
        let mut wn_min = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_UPDATE_MINIMIZED)).unwrap_or(false));
        let steps: [(&str, &str, [&str; 3], &str); 6] = [
            (
                "灵屿互联 2.0：弹性分舱快传 & 原生安卓伴侣 App",
                "当前定位：设置 › 设备 › 局域网快传",
                [
                    "拖文件展开「左右弹性分舱」（左置物架 / 右快传），跨网段 mDNS 发现 + 长轮询无感直连，全面支持端到端加密与断点续传",
                    "全新原生 Android 伴侣 App v6.4.0：纯净液态玻璃底栏、应用列表图标白名单镜像通知（双向消除/快捷回复/来电暂停）与截屏极速 Ctrl+V",
                    "手机端支持无保存预览电脑剪贴板与置物架（列表/大图标/紧凑多视图）、掌上活体岛仔、AI 远程审批、实景控屏与二次确认远程关机",
                ],
                "右侧「局域网快传」已新增互联通道健康度诊断卡片，扫码或安装伴侣 APK 即可秒连",
            ),
            (
                "AI 编队黑板 & 撞文件冲突红灯预警",
                "当前定位：设置 › AI",
                [
                    "独立浮动编队黑板聚合所有并发活跃的 AI 编码会话，实时展示甘特流星进度条",
                    "多只 AI 同时编辑同一文件时自动拉响红灯撞文件预警，支持一键切回终端或 IDE 窗口",
                    "黑板与手机 PWA 2.0 均内联 Allow / Deny 权限审批按钮，多线协同更从容",
                ],
                "点击下方按钮可立即预览 AI 编队黑板浮动窗口",
            ),
            (
                "真·重力桌宠物理沙盒 & 窗口标题栏站立",
                "当前定位：设置 › 岛仔",
                [
                    "将岛仔拖出主岛松手后受重力自然抛落，实时识别桌面可见窗口顶边与任务栏边缘",
                    "窗口移动时岛仔平稳跟随站立，窗口最小化或关闭后自动坠落到下一层窗口或任务栏",
                    "全程零文字气泡打扰，三击岛仔即可平滑走回顶部灵动岛",
                ],
                "可在「岛仔 › 互动与行为」随时开关重力沙盒与窗口停靠",
            ),
            (
                "实时硬件热力边框与 OpenRGB 外设联动",
                "当前定位：设置 › 系统性能",
                [
                    "根据 CPU 温度/功耗、AI 思考审批态或音乐主色在冷青 → 翡翠 → 琥珀 → 珊瑚红间柔光呼吸",
                    "支持切换「关闭 / 仅胶囊外环 / 整屏四边超薄灯带」，全屏游戏/视频与离电节能自动休眠",
                    "可选连接本机 OpenRGB SDK（127.0.0.1:6742），后台低频同步灯条与外设灯效",
                ],
                "可在当前「系统性能」页配置热力边框模式与 OpenRGB 地址",
            ),
            (
                "时光胶囊人生小票、悬浮钉图与自然语言宏",
                "当前定位：设置 › 常规",
                [
                    "每日纯本地记录专注、AI 战绩、饮水、听歌与硬件峰值，晚间一键导出极简「人生小票」PNG 海报",
                    "置物架图片支持一键「钉图」（最多 4 张置顶悬浮），内置纯 Rust 解二维码、OCR 表格转 UTF-8 CSV 与丢给 AI",
                    "Alt+Space 命令面板集成 6 套内置自然语言宏与自定义 macros.json，可选本机 Ollama 自动拆解步骤",
                ],
                "可在当前「常规」下方展开宏与时光胶囊管理卡片，或立即预览今日胶囊",
            ),
            (
                "模块按需组合与全快捷键掌控",
                "当前定位：设置 › 功能模块",
                [
                    "15+ 核心与扩展模块均支持独立启停，随时精简桌面常驻体验",
                    "任意引导浮层右上角均支持「收起」为单行轻胶囊，不遮挡设置选项",
                    "搭配 Alt+Space 自然语言宏、Alt+T 即时翻译与 ←/→/1–9 岛页直达，效率拉满",
                ],
                "v6.0.0 引导完成！点击左侧页签继续探索各项细节",
            ),
        ];
        let (title, loc_label, bullets, foot_hint) = &steps[step as usize];
        let card_w = (vp_rect.width() - 48.0).clamp(360.0, 560.0);
        let mut close_now = false;
        let mut disable_auto = false;

        if wn_min {
            egui::Area::new(egui::Id::new("auraisle_update_coach_min_area"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(coach_offset_x, -12.0))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(pal.bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.border))
                        .corner_radius(egui::CornerRadius::same(18))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: Color32::from_black_alpha(if dark { 96 } else { 28 }),
                        })
                        .inner_margin(egui::Margin::symmetric(14, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} v{} · {}/6 · {}",
                                        crate::locale::tx("更新导览"),
                                        cur_ver,
                                        step + 1,
                                        crate::locale::tx(title)
                                    ))
                                    .size(11.6)
                                    .color(pal.body),
                                );
                                ui.add_space(6.0);
                                let exp_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("展开"))
                                        .size(11.2)
                                        .strong()
                                        .color(pal.acc_fg),
                                )
                                .fill(pal.acc)
                                .corner_radius(egui::CornerRadius::same(6));
                                if ui.add(exp_btn).clicked() {
                                    wn_min = false;
                                }
                                let cl_btn = egui::Button::new(
                                    egui::RichText::new("×").size(12.0).color(pal.muted),
                                )
                                .fill(Color32::TRANSPARENT);
                                if ui.add(cl_btn).clicked() {
                                    close_now = true;
                                }
                            });
                        });
                });
        } else {
        egui::Area::new(egui::Id::new("auraisle_update_coach_area"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(coach_offset_x, -16.0))
            .show(ctx, |ui| {
                let frame_resp = egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(egui::Stroke::new(1.0_f32, pal.border))
                    .corner_radius(egui::CornerRadius::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if dark { 115 } else { 36 }),
                    })
                    .inner_margin(egui::Margin::symmetric(20, 15))
                    .show(ui, |ui| {
                        ui.set_width(card_w);
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .fill(pal.pill_bg)
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} v{}",
                                            crate::locale::tx("更新导览"),
                                            cur_ver
                                        ))
                                        .size(11.0)
                                        .strong()
                                        .color(pal.acc),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(crate::locale::tx(loc_label))
                                    .size(11.2)
                                    .color(pal.muted),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let fold_btn = fluent_secondary_btn("收起", &pal, 10.6);
                                if ui.add(fold_btn).clicked() {
                                    wn_min = true;
                                }
                                ui.add_space(4.0);
                                if let Some(picked) = draw_step_dots(ui, step as usize, steps.len(), pal.acc, pal.track) {
                                    step = picked as u8;
                                    action.jump_tab = Some(UPDATE_GUIDE_TABS[picked]);
                                }
                            });
                        });
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(crate::locale::tx(title)).size(16.0).strong().color(pal.title));
                        ui.add_space(6.0);
                        for line in bullets {
                            draw_bullet(ui, line, pal.acc, pal.body);
                            ui.add_space(2.0);
                        }
                        if matches!(step, 0 | 1 | 2 | 4) {
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                let mk_demo = |ui: &mut egui::Ui, lbl: &str| {
                                    ui.add(
                                        egui::Button::new(
                                            egui::RichText::new(crate::locale::tx(lbl))
                                                .size(11.6)
                                                .strong()
                                                .color(pal.acc),
                                        )
                                        .fill(pal.pill_bg)
                                        .stroke(egui::Stroke::new(1.0_f32, pal.btn_secondary_border))
                                        .corner_radius(egui::CornerRadius::same(7)),
                                    )
                                };
                                match step {
                                    0 => {
                                        if mk_demo(ui, "📡 定位灵屿互联设置").clicked() {
                                            action.jump_tab = Some(20);
                                        }
                                    }
                                    1 => {
                                        if mk_demo(ui, "⚡ 打开 AI 编队黑板").clicked() {
                                            crate::ai_fleet::open_fleet_board();
                                        }
                                    }
                                    2 => {
                                        if mk_demo(ui, "👀 让 AI 仔走去另一侧").clicked() {
                                            trigger_demo_ai_side_swap();
                                        }
                                    }
                                    4 => {
                                        if mk_demo(ui, "🎞 预览今日时光胶囊").clicked() {
                                            crate::time_capsule::open_capsule_window();
                                        }
                                        if mk_demo(ui, "✨ 现场重播开屏动画").clicked() {
                                            crate::opening_splash::request_replay(ctx);
                                        }
                                    }
                                    _ => {}
                                }
                            });
                        }
                        if step == 2 {
                            ui.add_space(6.0);
                            let mut cur_pol = crate::auralsle_ai_status::config::get().battery_power_policy;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(crate::locale::tx("离电节能策略：")).size(11.0).color(pal.muted));
                                for (pol, lbl) in [
                                    (0u8, "智能分级（推荐）"),
                                    (1u8, "极致省电"),
                                    (2u8, "始终满帧"),
                                ] {
                                    let on = cur_pol == pol;
                                    let b = egui::Button::new(
                                        egui::RichText::new(crate::locale::tx(lbl)).size(10.6).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                    )
                                    .fill(if on { pal.acc } else { pal.btn_secondary })
                                    .corner_radius(egui::CornerRadius::same(6));
                                    if ui.add(b).clicked() {
                                        cur_pol = pol;
                                        crate::auralsle_ai_status::config::update(|c| c.battery_power_policy = pol);
                                    }
                                }
                            });
                        }
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(crate::locale::tx(foot_hint)).size(11.2).color(pal.muted));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let skip_btn = egui::Button::new(
                                egui::RichText::new(crate::locale::tx("不再自动弹出"))
                                    .size(11.5)
                                    .color(pal.muted),
                            )
                            .fill(Color32::TRANSPARENT);
                            if ui.add(skip_btn).clicked() {
                                disable_auto = true;
                                close_now = true;
                            }
                            if step == 5 {
                                let sc_btn = fluent_secondary_btn("快捷键速查", &pal, 11.8);
                                if ui.add(sc_btn).clicked() {
                                    sc_open = true;
                                    action.open_shortcuts = true;
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let primary_lbl = if step < 5 { "下一步" } else { "完成引导" };
                                let next_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(primary_lbl))
                                        .size(12.2)
                                        .strong()
                                        .color(pal.acc_fg),
                                )
                                .fill(pal.acc)
                                .corner_radius(egui::CornerRadius::same(7));
                                if ui.add(next_btn).clicked() {
                                    if step < 5 {
                                        step += 1;
                                        action.jump_tab = Some(UPDATE_GUIDE_TABS[step as usize]);
                                    } else {
                                        close_now = true;
                                    }
                                }
                                if step > 0 {
                                    let prev_btn = fluent_secondary_btn("上一步", &pal, 12.0);
                                    if ui.add(prev_btn).clicked() {
                                        step -= 1;
                                        action.jump_tab = Some(UPDATE_GUIDE_TABS[step as usize]);
                                    }
                                } else {
                                    let skip_now = fluent_secondary_btn("稍后再看", &pal, 12.0);
                                    if ui.add(skip_now).clicked() {
                                        close_now = true;
                                    }
                                }
                            });
                        });
                    });
                paint_fluent_card_accents(ui, frame_resp.response.rect, &pal);
            });
        }

        if close_now {
            mark_guide_finished(disable_auto);
            wn_open = false;
            wn_min = false;
        }
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(ID_UPDATE_OPEN), wn_open);
            d.insert_temp(egui::Id::new(ID_UPDATE_STEP), step);
            d.insert_temp(egui::Id::new(ID_UPDATE_MINIMIZED), wn_min);
        });
    }

    // 2. 5 阶段实操互动 + 第 6 屏庆祝新手引导（支持一键「收起」为底部轻胶囊不遮挡设置）
    if tour_open {
        TOUR_ACTIVE.store(true, Ordering::Release);
        let mut step = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(ID_TOUR_STEP)).unwrap_or(0)).min(5);
        let mut tour_min = ctx.data(|d| d.get_temp::<bool>(egui::Id::new(ID_TOUR_MINIMIZED)).unwrap_or(false));
        TOUR_STAGE.store(step, Ordering::Release);
        let mut close_now = false;
        let card_w = (vp_rect.width() - 48.0).clamp(460.0, 660.0);
        let now_t = ctx.input(|i| i.time);
        let now_f32 = (now_t % 86400.0) as f32;

        let done_mask = TOUR_DONE_MASK.load(Ordering::Acquire);
        let stage_done = match step {
            0 => (done_mask & (1 << 0)) != 0,
            1 => (done_mask & (1 << 1)) != 0,
            2 => (done_mask & (1 << 2)) != 0,
            3 => (done_mask & (1 << 3)) != 0,
            4 => (done_mask & (1 << 4)) != 0 || crate::auralsle_ai_status::config::get().mod_lan_share_enabled,
            _ => true,
        };

        let mut done_at = ctx
            .data(|d| d.get_temp::<Option<(u8, f64)>>(egui::Id::new(ID_TOUR_STAGE_DONE_AT)).flatten());
        if matches!(step, 0 | 2 | 3) && stage_done {
            match done_at {
                Some((s, t0)) if s == step => {
                    let wait = if step == 2 { 0.85 } else { 0.75 };
                    if now_t - t0 >= wait {
                        step += 1;
                        done_at = None;
                        TOUR_STAGE.store(step, Ordering::Release);
                        action.jump_tab = Some(NEW_USER_TOUR_TABS[step as usize]);
                        action.jump_mascot_subtab = match step {
                            1 => Some(0),
                            2 => Some(1),
                            _ => None,
                        };
                    } else {
                        ctx.request_repaint();
                    }
                }
                _ => {
                    done_at = Some((step, now_t));
                    ctx.request_repaint();
                }
            }
        } else if done_at.is_some_and(|(s, _)| s != step) {
            done_at = None;
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_TOUR_STAGE_DONE_AT), done_at));

        if tour_min {
            egui::Area::new(egui::Id::new("auraisle_new_user_tour_min_area"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(coach_offset_x, -12.0))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(pal.bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.border))
                        .corner_radius(egui::CornerRadius::same(18))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: Color32::from_black_alpha(if dark { 96 } else { 28 }),
                        })
                        .inner_margin(egui::Margin::symmetric(14, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let label = if step < 5 {
                                    format!("{} · 第 {}/5 步", crate::locale::tx("新手实操引导"), step + 1)
                                } else {
                                    crate::locale::tx("新手引导已完成").to_owned()
                                };
                                ui.label(egui::RichText::new(label).size(11.6).color(pal.body));
                                ui.add_space(6.0);
                                let exp_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("展开"))
                                        .size(11.2)
                                        .strong()
                                        .color(pal.acc_fg),
                                )
                                .fill(pal.acc)
                                .corner_radius(egui::CornerRadius::same(6));
                                if ui.add(exp_btn).clicked() {
                                    tour_min = false;
                                }
                                let sk_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("跳过")).size(11.0).color(pal.muted),
                                )
                                .fill(Color32::TRANSPARENT);
                                if ui.add(sk_btn).clicked() {
                                    close_now = true;
                                }
                            });
                        });
                });
        } else {
        egui::Area::new(egui::Id::new("auraisle_new_user_tour_area"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(coach_offset_x, -16.0))
            .show(ctx, |ui| {
                let frame_resp = egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(egui::Stroke::new(1.0_f32, pal.border))
                    .corner_radius(egui::CornerRadius::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if dark { 118 } else { 38 }),
                    })
                    .inner_margin(egui::Margin::symmetric(20, 15))
                    .show(ui, |ui| {
                        ui.set_width(card_w);
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .fill(pal.pill_bg)
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    let badge_s = if step < 5 {
                                        format!("{} {}/5", crate::locale::tx("实操引导"), step + 1)
                                    } else {
                                        crate::locale::tx("引导完成").to_owned()
                                    };
                                    ui.label(
                                        egui::RichText::new(badge_s)
                                            .size(11.0)
                                            .strong()
                                            .color(pal.acc),
                                    );
                                });
                            let tab_hint = match step {
                                0 => "第 1 步 · 悬停或点击桌面顶部胶囊",
                                1 => "第 2 步 · 挑选材质与双仔搭档",
                                2 => "第 3 步 · 去顶部触摸双仔或扔块饼干",
                                3 => "第 4 步 · 滚轮或 ←/→ 切换岛上页面",
                                4 => "第 5 步 · 开启灵屿互联与手机伴侣 App",
                                _ => "全员就绪 · 开启效率新桌面",
                            };
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(crate::locale::tx(tab_hint)).size(11.2).color(pal.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let fold_btn = fluent_secondary_btn("收起", &pal, 10.6);
                                if ui.add(fold_btn).clicked() {
                                    tour_min = true;
                                }
                                ui.add_space(4.0);
                                if let Some(picked) = draw_step_dots(ui, step as usize, NEW_USER_TOUR_TABS.len(), pal.acc, pal.track) {
                                    step = picked as u8;
                                    TOUR_STAGE.store(step, Ordering::Release);
                                    action.jump_tab = Some(NEW_USER_TOUR_TABS[picked]);
                                    action.jump_mascot_subtab = match step {
                                        1 => Some(0),
                                        2 => Some(1),
                                        _ => None,
                                    };
                                }
                            });
                        });
                        ui.add_space(10.0);

                        ui.horizontal_top(|ui| {
                            draw_duo_coach_stage(ui, step, stage_done, dark, now_f32, &pal);
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                ui.set_width((card_w - 138.0).max(240.0));
                                match step {
                                    0 => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("欢迎来到灵屿 AuraIsle"))
                                                    .size(16.2)
                                                    .strong()
                                                    .color(pal.title),
                                            );
                                            if stage_done {
                                                ui.label(
                                                    egui::RichText::new(crate::locale::tx("✓ 已展开主岛，正在进入下一步…"))
                                                        .size(11.0)
                                                        .strong()
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(
                                                "请将鼠标移到桌面顶部并点击小胶囊展开主岛！引导期间 Claude 螃蟹与 Ollama 小羊驼已在顶部放大 ~1.4 倍并高亮光环为你领航：",
                                            ))
                                            .size(11.8)
                                            .color(pal.body),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            use crate::locale::Language;
                                            use crate::model::Dock;
                                            for (lang, lbl) in [
                                                (Language::Chinese, "简中"),
                                                (Language::TraditionalChinese, "繁中"),
                                                (Language::English, "EN"),
                                            ] {
                                                let on = settings.language == lang;
                                                let b = egui::Button::new(
                                                    egui::RichText::new(lbl).size(10.8).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    settings.language = lang;
                                                    crate::locale::set(lang);
                                                    action.settings_changed = true;
                                                }
                                            }
                                            ui.add_space(6.0);
                                            for dock in [Dock::Top, Dock::Left, Dock::Right] {
                                                let on = settings.dock == dock;
                                                let b = egui::Button::new(
                                                    egui::RichText::new(crate::locale::tx(dock.label())).size(10.8).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    settings.dock = dock;
                                                    action.settings_changed = true;
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let mut cur_pol = crate::auralsle_ai_status::config::get().battery_power_policy;
                                            ui.label(egui::RichText::new(crate::locale::tx("电池节能：")).size(10.6).color(pal.muted));
                                            for (pol, lbl) in [
                                                (0u8, "智能分级"),
                                                (1u8, "极致省电"),
                                                (2u8, "始终满帧"),
                                            ] {
                                                let on = cur_pol == pol;
                                                let b = egui::Button::new(
                                                    egui::RichText::new(crate::locale::tx(lbl)).size(10.4).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    cur_pol = pol;
                                                    crate::auralsle_ai_status::config::update(|c| c.battery_power_policy = pol);
                                                }
                                            }
                                        });
                                    }
                                    1 => {
                                        let active_preset = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(ID_ACTIVE_PRESET)));
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("挑一组喜欢的质感、双仔或页面预设"))
                                                .size(15.5)
                                                .strong()
                                                .color(pal.title),
                                        );
                                        ui.add_space(3.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(
                                                "点选立即生效（不点击也会完整保留你原来的个性化设置）：",
                                            ))
                                            .size(11.4)
                                            .color(pal.muted),
                                        );
                                        ui.add_space(6.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for skin in crate::model::Skin::UI_SKINS {
                                                let on = settings.skin == skin;
                                                let b = egui::Button::new(
                                                    egui::RichText::new(crate::locale::tx(skin.label())).size(10.8).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    settings.skin = skin;
                                                    action.settings_changed = true;
                                                    TOUR_DONE_MASK.fetch_or(1 << 1, Ordering::AcqRel);
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let cur_shape = crate::auralsle_ai_status::config::get().aora_shape;
                                            for (s_id, lbl) in [
                                                (72u8, "🦀 Claude + 🦙 Ollama"),
                                                (1u8, "🍡 经典麻薯"),
                                                (10u8, "👾 初代 islo"),
                                            ] {
                                                let on = cur_shape == s_id;
                                                let b = egui::Button::new(
                                                    egui::RichText::new(crate::locale::tx(lbl)).size(10.8).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    crate::auralsle_ai_status::config::update(|c| {
                                                        c.aora_shape = s_id;
                                                        if s_id == 72 {
                                                            c.ai_work_display_mode = 1;
                                                            c.mascot_dual_ai_buddy_enabled = true;
                                                        }
                                                    });
                                                    TOUR_DONE_MASK.fetch_or(1 << 1, Ordering::AcqRel);
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for (idx, preset) in StarterPreset::ALL.iter().enumerate() {
                                                let on = active_preset == Some(idx as u8);
                                                let b = egui::Button::new(
                                                    egui::RichText::new(crate::locale::tx(preset.label())).size(10.6).color(if on { pal.acc_fg } else { pal.btn_secondary_text }),
                                                )
                                                .fill(if on { pal.acc } else { pal.btn_secondary })
                                                .corner_radius(egui::CornerRadius::same(6));
                                                if ui.add(b).clicked() {
                                                    preset.apply(settings);
                                                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_ACTIVE_PRESET), idx as u8));
                                                    action.settings_changed = true;
                                                    TOUR_DONE_MASK.fetch_or(1 << 1, Ordering::AcqRel);
                                                }
                                            }
                                        });
                                    }
                                    2 => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("戳一戳顶部放大中的双仔伙伴！"))
                                                    .size(15.5)
                                                    .strong()
                                                    .color(pal.title),
                                            );
                                            if stage_done {
                                                ui.label(
                                                    egui::RichText::new(crate::locale::tx("✓ 互动成功！"))
                                                        .size(11.0)
                                                        .strong()
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(
                                                "去屏幕顶部揉揉或左/右键点击正在高亮放大的 Claude 螃蟹或 Ollama 小羊驼；也可直接给它们扔一块测试曲奇饼干：",
                                            ))
                                            .size(11.8)
                                            .color(pal.body),
                                        );
                                        ui.add_space(8.0);
                                        let cookie_btn = egui::Button::new(
                                            egui::RichText::new(crate::locale::tx("🍪 扔块测试饼干给岛仔"))
                                                .size(12.0)
                                                .strong()
                                                .color(pal.acc_fg),
                                        )
                                        .fill(pal.acc)
                                        .corner_radius(egui::CornerRadius::same(7));
                                        if ui.add(cookie_btn).clicked() {
                                            trigger_throw_cookie();
                                            TOUR_DONE_MASK.fetch_or(1 << 2, Ordering::AcqRel);
                                        }
                                    }
                                    3 => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("滚动切页，逛逛岛上的核心小工具"))
                                                    .size(15.5)
                                                    .strong()
                                                    .color(pal.title),
                                            );
                                            if stage_done {
                                                ui.label(
                                                    egui::RichText::new(crate::locale::tx("✓ 切页成功！"))
                                                        .size(11.0)
                                                        .strong()
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        });
                                        ui.add_space(4.0);
                                        for line in [
                                            "在展开的顶部主岛上滚动鼠标滚轮，或按 ← / → / 1–9 切换音乐、专注、待办、AI 额度与快传页",
                                            "按 Alt+Space 呼出自然语言宏流水线；置物架图片可一键「钉图」解二维码/表格转 CSV，时光岛可冲洗「日终胶片」",
                                        ] {
                                            draw_bullet(ui, line, pal.acc, pal.body);
                                            ui.add_space(2.0);
                                        }
                                    }
                                    4 => {
                                        let lan_on = crate::auralsle_ai_status::config::get().mod_lan_share_enabled;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("灵屿互联：手机与电脑无缝协同"))
                                                    .size(15.5)
                                                    .strong()
                                                    .color(pal.title),
                                            );
                                            if lan_on {
                                                ui.label(
                                                    egui::RichText::new(crate::locale::tx("✓ 灵屿互联已开启"))
                                                        .size(11.0)
                                                        .strong()
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        });
                                        ui.add_space(4.0);
                                        for line in [
                                            "拖文件靠近灵动岛自动展开「左右弹性分舱」（左存置物架 / 右发快传），支持端到端加密与断点续传",
                                            "安装 Android 伴侣 App「灵屿互联」v6.4.0 即可无感直连：截屏极速 Ctrl+V、剪贴板/置物架无保存预览与多视图切换",
                                            "支持手机应用列表白名单镜像通知（原图标/双向消除/快捷回复）、来电自动暂停媒体、隔空逗岛仔与 AI 远程审批",
                                        ] {
                                            draw_bullet(ui, line, pal.acc, pal.body);
                                            ui.add_space(2.0);
                                        }
                                        ui.add_space(6.0);
                                        if !lan_on {
                                            let enable_btn = egui::Button::new(
                                                egui::RichText::new(crate::locale::tx("📡 一键开启灵屿互联"))
                                                    .size(11.8)
                                                    .strong()
                                                    .color(pal.acc_fg),
                                            )
                                            .fill(pal.acc)
                                            .corner_radius(egui::CornerRadius::same(7));
                                            if ui.add(enable_btn).clicked() {
                                                crate::auralsle_ai_status::config::update(|c| c.mod_lan_share_enabled = true);
                                                let rctx = ctx.clone();
                                                crate::lan_share::reconcile_running(true, move || rctx.request_repaint());
                                                TOUR_DONE_MASK.fetch_or(1 << 4, Ordering::AcqRel);
                                            }
                                        } else {
                                            let open_btn = egui::Button::new(
                                                egui::RichText::new(crate::locale::tx("📡 查看互联与扫码配置"))
                                                    .size(11.6)
                                                    .strong()
                                                    .color(pal.acc),
                                            )
                                            .fill(pal.pill_bg)
                                            .stroke(egui::Stroke::new(1.0_f32, pal.btn_secondary_border))
                                            .corner_radius(egui::CornerRadius::same(7));
                                            if ui.add(open_btn).clicked() {
                                                action.jump_tab = Some(20);
                                                TOUR_DONE_MASK.fetch_or(1 << 4, Ordering::AcqRel);
                                            }
                                        }
                                    }
                                    _ => {
                                        let lan_bit = if crate::auralsle_ai_status::config::get().mod_lan_share_enabled { 1u8 << 4 } else { 0 };
                                        let done_cnt = (0..5).filter(|b| ((done_mask | lan_bit) & (1 << b)) != 0).count();
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("🎉 太棒了！你已掌握灵屿核心用法"))
                                                .size(16.0)
                                                .strong()
                                                .color(pal.title),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!(
                                                "本次已完成 {done_cnt}/5 项桌面实操体验。背景中的「功能模块」支持随时静默开关暂时用不到的功能，让灵屿始终轻快顺手。"
                                            )))
                                            .size(11.8)
                                            .color(pal.body),
                                        );
                                        ui.add_space(8.0);
                                        ui.horizontal_wrapped(|ui| {
                                            let replay_btn = fluent_secondary_btn("✨ 重播开屏动画", &pal, 11.2);
                                            if ui.add(replay_btn).clicked() {
                                                crate::opening_splash::request_replay(ctx);
                                            }
                                            let sc_btn = fluent_secondary_btn("⌨ 快捷键速查", &pal, 11.2);
                                            if ui.add(sc_btn).clicked() {
                                                sc_open = true;
                                                action.open_shortcuts = true;
                                            }
                                        });
                                    }
                                }
                            });
                        });

                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let skip_btn = egui::Button::new(
                                egui::RichText::new(crate::locale::tx("跳过引导"))
                                    .size(11.8)
                                    .color(pal.muted),
                            )
                            .fill(Color32::TRANSPARENT);
                            if ui.add(skip_btn).clicked() {
                                close_now = true;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let primary_lbl = if step < 5 { "下一步" } else { "开始使用灵屿" };
                                let next_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(primary_lbl))
                                        .size(12.2)
                                        .strong()
                                        .color(pal.acc_fg),
                                )
                                .fill(pal.acc)
                                .corner_radius(egui::CornerRadius::same(7));
                                if ui.add(next_btn).clicked() {
                                    if step < 5 {
                                        step += 1;
                                        TOUR_STAGE.store(step, Ordering::Release);
                                        action.jump_tab = Some(NEW_USER_TOUR_TABS[step as usize]);
                                        action.jump_mascot_subtab = match step {
                                            1 => Some(0),
                                            2 => Some(1),
                                            _ => None,
                                        };
                                    } else {
                                        close_now = true;
                                    }
                                }
                                if step > 0 {
                                    let prev_btn = fluent_secondary_btn("上一步", &pal, 12.0);
                                    if ui.add(prev_btn).clicked() {
                                        step -= 1;
                                        TOUR_STAGE.store(step, Ordering::Release);
                                        action.jump_tab = Some(NEW_USER_TOUR_TABS[step as usize]);
                                        action.jump_mascot_subtab = match step {
                                            1 => Some(0),
                                            2 => Some(1),
                                            _ => None,
                                        };
                                    }
                                }
                            });
                        });
                    });
                paint_fluent_card_accents(ui, frame_resp.response.rect, &pal);
            });
        }

        if close_now {
            mark_guide_finished(false);
            tour_open = false;
            tour_min = false;
        }
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(ID_TOUR_OPEN), tour_open);
            d.insert_temp(egui::Id::new(ID_TOUR_STEP), step);
            d.insert_temp(egui::Id::new(ID_TOUR_MINIMIZED), tour_min);
        });
    } else {
        TOUR_ACTIVE.store(false, Ordering::Release);
    }

    // 3. 快捷键速查浮窗
    if sc_open {
        let mut keep = true;
        egui::Area::new(egui::Id::new("auraisle_shortcuts_overlay"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let frame_resp = egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(egui::Stroke::new(1.0_f32, pal.border))
                    .corner_radius(egui::CornerRadius::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(if dark { 118 } else { 38 }),
                    })
                    .inner_margin(egui::Margin::symmetric(18, 14))
                    .show(ui, |ui| {
                        ui.set_width(370.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx("快捷键速查"))
                                    .size(15.5)
                                    .strong()
                                    .color(pal.title),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let close_b = fluent_secondary_btn("关闭", &pal, 11.5);
                                if ui.add(close_b).clicked() {
                                    keep = false;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        let rows = [
                            ("← / →", "切换上一个 / 下一个可见页面"),
                            ("1 – 9", "按顺序直达第 1–9 个可见页面"),
                            ("Esc", "关闭顶部页面抽屉或收起灵屿"),
                            ("Space", "专注页一键开始 / 暂停番茄钟"),
                            ("Alt + H", "打开 / 收起岛仔小屋快捷工具箱"),
                            ("左键麦克风", "一键静音 / 取消静音默认麦克风"),
                            ("右键麦克风", "打开系统音频输出切换面板"),
                            ("左键月牙", "切换勿扰模式（静默非紧急提醒）"),
                        ];
                        for (key, desc) in rows {
                            ui.horizontal(|ui| {
                                egui::Frame::NONE
                                    .fill(pal.pill_bg)
                                    .corner_radius(egui::CornerRadius::same(5))
                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(egui::RichText::new(key).strong().size(11.2).color(pal.acc));
                                    });
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new(crate::locale::tx(desc)).size(11.8).color(pal.body));
                            });
                            ui.add_space(3.0);
                        }
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx(
                                "提示：岛内键盘导航需在展开态且鼠标悬停灵屿上时生效，不会干扰其他软件正常输入。",
                            ))
                            .size(10.8)
                            .color(pal.muted),
                        );
                    });
                paint_fluent_card_accents(ui, frame_resp.response.rect, &pal);
            });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SHORTCUTS_OPEN), keep));
    }

    action
}

pub fn open_whats_new(ctx: &egui::Context) {
    TOUR_ACTIVE.store(false, Ordering::Release);
    TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(ID_UPDATE_OPEN), true);
        d.insert_temp(egui::Id::new(ID_UPDATE_STEP), 0u8);
        d.insert_temp(egui::Id::new(ID_UPDATE_MINIMIZED), false);
        d.insert_temp(egui::Id::new(ID_TOUR_OPEN), false);
        d.insert_temp(egui::Id::new(ID_TOUR_STAGE_DONE_AT), None::<(u8, f64)>);
        d.insert_temp(egui::Id::new(ID_PENDING_JUMP_TAB), Some(UPDATE_GUIDE_TABS[0]));
    });
}

pub fn open_quick_tour(ctx: &egui::Context) {
    TOUR_STAGE.store(0, Ordering::Release);
    TOUR_DONE_MASK.store(0, Ordering::Release);
    TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);
    TOUR_ACTIVE.store(true, Ordering::Release);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(ID_TOUR_OPEN), true);
        d.insert_temp(egui::Id::new(ID_TOUR_STEP), 0u8);
        d.insert_temp(egui::Id::new(ID_TOUR_MINIMIZED), false);
        d.insert_temp(egui::Id::new(ID_TOUR_STAGE_DONE_AT), None::<(u8, f64)>);
        d.insert_temp(egui::Id::new(ID_UPDATE_OPEN), false);
        d.insert_temp(egui::Id::new(ID_PENDING_JUMP_TAB), Some(NEW_USER_TOUR_TABS[0]));
    });
}

pub fn open_shortcuts_guide(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ID_SHORTCUTS_OPEN), true));
}



pub fn open_daozai_house(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("auraisle_daozai_house_open"), true);
        d.insert_temp(egui::Id::new("auraisle_daozai_house_focus"), true);
    });
}

pub fn open_daozai_house_tab(ctx: &egui::Context, tab: u8) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("auraisle_daozai_house_open"), true);
        d.insert_temp(egui::Id::new("auraisle_daozai_house_tab"), tab);
        d.insert_temp(egui::Id::new("auraisle_daozai_house_focus"), true);
    });
}

pub fn toggle_daozai_house(ctx: &egui::Context) {
    let open_id = egui::Id::new("auraisle_daozai_house_open");
    let was_open = ctx.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    ctx.data_mut(|d| {
        d.insert_temp(open_id, !was_open);
        if !was_open {
            d.insert_temp(egui::Id::new("auraisle_daozai_house_focus"), true);
        }
    });
}

/// 渲染升级版「岛仔小屋」独立系统浮窗（集快捷工具箱与岛仔陪伴互动于一体）。
/// 支持通过全局快捷键 Alt+H、双击岛仔、或双仔右键「小屋」随时呼出/收起。
pub fn draw_daozai_house(
    ctx: &egui::Context,
    now_t: f64,
    active_prop: crate::pet_interact::PetProp,
    pet_interact: &mut crate::pet_interact::PetInteractState,
    on_action: &mut Option<u8>,
) {
    if cfg!(test) {
        return;
    }
    let open_id = egui::Id::new("auraisle_daozai_house_open");
    let tab_id = egui::Id::new("auraisle_daozai_house_tab");
    let focus_id = egui::Id::new("auraisle_daozai_house_focus");
    let is_open = ctx.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if !is_open {
        return;
    }
    let mut tab = ctx.data(|d| d.get_temp::<u8>(tab_id).unwrap_or(0));
    let focus = ctx.data_mut(|d| {
        let f = d.get_temp::<bool>(focus_id).unwrap_or(false);
        if f {
            d.insert_temp(focus_id, false);
        }
        f
    });

    let mcfg = crate::auralsle_ai_status::config::get();
    let mood = crate::pet_interact::PetMood::from_stats(
        mcfg.mascot_today_interactions,
        mcfg.mascot_affinity,
    );
    let level = (mcfg.mascot_affinity / 50) + 1;
    let level_pct = ((mcfg.mascot_affinity % 50) as f32 / 50.0).clamp(0.0, 1.0);
    let mut close = false;

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("auralsle-daozai-house"),
        egui::ViewportBuilder::default()
            .with_title(crate::locale::tx("岛仔小屋 · 灵屿 AuraIsle"))
            .with_inner_size([456.0, 536.0])
            .with_min_inner_size([380.0, 400.0])
            .with_always_on_top(),
        |vctx, _| {
            if focus {
                vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            crate::extras::drive_responsive_scroll(vctx);
            close = vctx.input(|i| {
                i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)
            });

            let dark = vctx.style().visuals.dark_mode;
            let bg = if dark {
                egui::Color32::from_rgb(24, 24, 26)
            } else {
                egui::Color32::from_rgb(245, 246, 250)
            };
            let title_col = if dark {
                egui::Color32::from_rgb(244, 244, 246)
            } else {
                egui::Color32::from_rgb(24, 24, 28)
            };
            let sub_col = if dark {
                egui::Color32::from_rgb(154, 158, 168)
            } else {
                egui::Color32::from_rgb(104, 110, 122)
            };
            let accent = egui::Color32::from_rgb(10, 132, 255);
            let stage_bg = if dark {
                egui::Color32::from_rgb(31, 31, 33)
            } else {
                egui::Color32::from_rgb(240, 242, 246)
            };
            let stage_border = if dark {
                egui::Color32::from_rgb(56, 56, 58)
            } else {
                egui::Color32::from_rgb(220, 223, 230)
            };
            let btn_fill = if dark {
                egui::Color32::from_rgb(44, 44, 46)
            } else {
                egui::Color32::from_rgb(232, 235, 242)
            };

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(bg).inner_margin(16))
                .show(vctx, |ui| {
                    // 顶部标题栏：岛仔小屋 + 等级心情 + 陪伴天数
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(crate::locale::tx("岛仔小屋"))
                                .strong()
                                .size(17.0)
                                .color(title_col),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "Lv.{level} · {}",
                                crate::locale::tx(mood.label())
                            ))
                            .size(11.5)
                            .color(accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {} · {}",
                                    mcfg.mascot_companion_days.max(1),
                                    crate::locale::tx("天"),
                                    crate::locale::tx(active_prop.label())
                                ))
                                .size(11.0)
                                .color(sub_col),
                            );
                        });
                    });
                    ui.add_space(8.0);

                    // 顶部双分页分段切换（与设置页完全一致的圆角分段控件）
                    crate::extras::settings_segmented(
                        ui,
                        &mut tab,
                        &[(0u8, "快捷工具"), (1u8, "陪伴互动")],
                        96.0,
                    );
                    ui.add_space(10.0);

                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if tab == 0 {
                                crate::extras::settings_card(ui, |ui| {
                                    crate::pet_utils::draw_utility_panel(ui);
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(crate::locale::tx(
                                        "提示：按 Alt+H、双击岛仔、或右键「小屋」可随时呼出或收起本窗（Esc 关闭）。",
                                    ))
                                    .size(10.5)
                                    .color(sub_col),
                                );
                            } else {
                                crate::extras::settings_card(ui, |ui| {
                                    let (stage, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 108.0),
                                        egui::Sense::hover(),
                                    );
                                    let p = ui.painter_at(stage);
                                    p.rect_filled(stage, 10.0, stage_bg);
                                    p.rect_stroke(
                                        stage,
                                        10.0,
                                        egui::Stroke::new(1.0_f32, stage_border),
                                        egui::StrokeKind::Inside,
                                    );
                                    let stage_card = crate::paint::Card::new(ui, stage.min, stage);
                                    crate::auralsle_ai_status::aora_face::draw_daozai_showcase(
                                        &stage_card,
                                        stage.width() * 0.5,
                                        stage.height() * 0.52,
                                        30.0,
                                        now_t,
                                        pet_interact.forced_sleep,
                                        active_prop,
                                    );
                                    vctx.request_repaint_after(std::time::Duration::from_millis(60));
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::ProgressBar::new(level_pct)
                                            .fill(accent)
                                            .text(format!(
                                                "{}: {} / {}",
                                                crate::locale::tx("累计亲密度"),
                                                mcfg.mascot_affinity,
                                                level * 50
                                            )),
                                    );
                                    ui.add_space(8.0);
                                    if let Some(bub) = pet_interact.active_bubble(now_t) {
                                        egui::Frame::new()
                                            .fill(stage_bg)
                                            .stroke(egui::Stroke::new(1.0_f32, stage_border))
                                            .corner_radius(egui::CornerRadius::same(8))
                                            .inner_margin(egui::Margin::symmetric(10, 6))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(&bub.text)
                                                        .size(11.5)
                                                        .color(title_col),
                                                );
                                            });
                                        ui.add_space(8.0);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                        let sleep_lbl = if pet_interact.forced_sleep {
                                            "叫醒"
                                        } else {
                                            "哄睡"
                                        };
                                        for (lbl, act) in [
                                            ("摸摸头", 0u8),
                                            ("一键投喂", 4u8),
                                            ("夸夸", 1u8),
                                            (sleep_lbl, 2u8),
                                            ("抽签", 3u8),
                                            ("换表情", 5u8),
                                        ] {
                                            let b = egui::Button::new(
                                                egui::RichText::new(crate::locale::tx(lbl))
                                                    .size(11.5)
                                                    .color(title_col),
                                            )
                                            .fill(btn_fill)
                                            .corner_radius(egui::CornerRadius::same(7));
                                            if ui.add(b).clicked() {
                                                *on_action = Some(act);
                                            }
                                        }
                                    });
                                });
                            }
                        });
                });
        },
    );

    ctx.data_mut(|d| {
        d.insert_temp(tab_id, tab);
        if close {
            d.insert_temp(open_id, false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_guide_decision_covers_new_user_upgrade_and_opt_out() {
        // 首次引入新版互动引导：无论新用户还是老用户（!interactive_onboarding_v2_done），都走一次新版引导
        assert_eq!(
            decide_startup_guide(false, false, false, "", true, "5.3.0"),
            Some(StartupGuide::NewUser)
        );
        assert_eq!(
            decide_startup_guide(false, true, true, "5.2.0", true, "5.3.0"),
            Some(StartupGuide::NewUser)
        );
        // 已完成新版互动引导后，后续版本升级走更新引导（受 auto_open_settings_on_update 控制）
        assert_eq!(
            decide_startup_guide(true, true, true, "5.2.0", true, "5.3.0"),
            Some(StartupGuide::Update)
        );
        assert_eq!(
            decide_startup_guide(true, true, true, "5.2.0", false, "5.3.0"),
            None
        );
        assert_eq!(
            decide_startup_guide(true, true, true, "5.3.0", true, "5.3.0"),
            None
        );
    }

    #[test]
    fn practice_bridge_notifications_and_demo_triggers_work() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        TOUR_ACTIVE.store(false, Ordering::Release);
        TOUR_STAGE.store(0, Ordering::Release);
        TOUR_DONE_MASK.store(0, Ordering::Release);
        TOUR_ENLARGE_PAUSED.store(false, Ordering::Release);

        // 非激活态下通知不置位
        notify_island_expanded();
        assert_eq!(TOUR_DONE_MASK.load(Ordering::Acquire), 0);

        TOUR_ACTIVE.store(true, Ordering::Release);
        TOUR_STAGE.store(0, Ordering::Release);
        notify_island_expanded();
        assert_ne!(TOUR_DONE_MASK.load(Ordering::Acquire) & (1 << 0), 0);

        TOUR_STAGE.store(2, Ordering::Release);
        notify_mascot_interaction();
        assert_ne!(TOUR_DONE_MASK.load(Ordering::Acquire) & (1 << 2), 0);

        TOUR_STAGE.store(3, Ordering::Release);
        notify_page_switched();
        assert_ne!(TOUR_DONE_MASK.load(Ordering::Acquire) & (1 << 3), 0);

        trigger_throw_cookie();
        trigger_demo_ai_side_swap();
        assert_eq!(take_demo_triggers(), (true, true));
        assert_eq!(take_demo_triggers(), (false, false));

        TOUR_ACTIVE.store(false, Ordering::Release);
        TOUR_STAGE.store(0, Ordering::Release);
        TOUR_DONE_MASK.store(0, Ordering::Release);
    }

    #[test]
    fn starter_presets_enable_valid_pages_and_never_empty() {
        for preset in StarterPreset::ALL {
            let mut s = crate::model::Settings::default();
            preset.apply_settings_only(&mut s);
            assert!(
                s.visible_pages.iter().any(|&v| v),
                "{:?} must keep at least one visible page",
                preset
            );
        }
    }

    #[test]
    fn guide_steps_reference_valid_settings_tabs() {
        assert!(NEW_USER_TOUR_TABS.contains(&20), "new user tour must include LAN Share tab 20");
        assert!(UPDATE_GUIDE_TABS.contains(&20), "update guide must include LAN Share tab 20");
        for tab in UPDATE_GUIDE_TABS.iter().chain(NEW_USER_TOUR_TABS.iter()) {
            assert!(
                matches!(*tab, 0 | 6 | 10 | 11 | 13 | 17 | 20 | 21),
                "unexpected guide settings tab {}",
                tab
            );
        }
    }

    #[test]
    fn activate_and_close_guide_sync_tab_and_state() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        let tab_new = activate_startup_guide(&ctx, StartupGuide::NewUser);
        assert_eq!(tab_new, NEW_USER_TOUR_TABS[0]);
        assert_eq!(active_guide_tab(&ctx), Some(NEW_USER_TOUR_TABS[0]));
        assert!(is_any_guide_open(&ctx));

        let tab_upd = activate_startup_guide(&ctx, StartupGuide::Update);
        assert_eq!(tab_upd, UPDATE_GUIDE_TABS[0]);
        assert_eq!(active_guide_tab(&ctx), Some(UPDATE_GUIDE_TABS[0]));
        assert!(is_any_guide_open(&ctx));

        on_settings_closed(&ctx);
        assert_eq!(active_guide_tab(&ctx), None);
        assert!(!is_any_guide_open(&ctx));
    }

    #[test]
    fn existing_profile_detects_settings_txt_and_empty_dir() {
        let dir = std::env::temp_dir().join(format!(
            "auraisle_profile_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!has_existing_profile(&dir));
        std::fs::write(dir.join("settings.txt"), "pet=1\n").unwrap();
        assert!(has_existing_profile(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
