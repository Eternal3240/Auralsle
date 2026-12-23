//! 主进程辅助窗口宿主：统一组装 Spotlight 检索上下文、分发快捷命令动作及 AI 分析结果窗。

use super::{App, PetState, BLUETOOTH_PAGE, TODO_PAGE};
use crate::launcher::{LauncherAction, LauncherContext};
use crate::model;
use eframe::egui;

impl App {
    /// 组装统一命令面板所需的多源实时索引上下文。
    fn build_launcher_context(&self) -> LauncherContext {
        let clips = {
            let mut h = self.clipboard.lock();
            h.purge_expired();
            h.display_items()
                .into_iter()
                .map(|c| (c.text, c.at, c.pinned, c.secret_kind))
                .collect()
        };
        let snippets = crate::clipboard::snippets_snapshot();
        let todos = self
            .todos
            .items
            .iter()
            .map(|t| (t.text.clone(), t.done_on.is_some(), t.due.clone()))
            .collect();
        let today = chrono::Local::now().date_naive();
        let calendar_items = self
            .calendar_entries(today)
            .into_iter()
            .map(|e| {
                let src = e
                    .sources
                    .first()
                    .map(|s| s.label())
                    .unwrap_or_else(|| "日程".to_string());
                (e.event.title.clone(), e.event.at.clone(), src)
            })
            .collect();
        let scenes = crate::scenes::scenes_snapshot();
        let apps = crate::launcher::indexed_apps_snapshot();
        LauncherContext {
            clips,
            snippets,
            todos,
            calendar_items,
            scenes,
            apps,
        }
    }

    /// 渲染独立辅助窗口：翻译双栏对照大窗与全局 Spotlight 统一命令中心。
    pub fn auxiliary_windows_ui(&mut self, ctx: &egui::Context) {
        if cfg!(test) {
            return;
        }
        let dark = self
            .settings
            .settings_theme
            .dark(crate::settings_theme::system_dark(ctx));
        crate::translation::draw_expanded_window(ctx, dark);
        for ai_act in crate::ai_workflow::draw_result_window(ctx, dark) {
            self.handle_ai_result_action(ctx, ai_act);
        }
        let visible_pages: [bool; 18] = std::array::from_fn(|i| self.is_page_currently_visible(i));
        let lctx = if crate::launcher::is_open() {
            self.build_launcher_context()
        } else {
            LauncherContext::default()
        };
        if let Some(act) = crate::launcher::draw_window_with_context(ctx, dark, &visible_pages, &lctx) {
            match act {
                LauncherAction::CopyText(txt) => {
                    if !crate::clipboard::copy_history(&txt) {
                        ctx.copy_text(txt);
                    }
                    self.say("结果已复制到剪贴板");
                }
                LauncherAction::Translate { text, mode } => {
                    self.open_translate_with_text(text, mode);
                }
                LauncherAction::OpenIslandPage(page_idx) => {
                    self.show_page(page_idx);
                    self.open = true;
                    self.forced_open_until = self.t + 1.2;
                }
                LauncherAction::OpenSettingsTab(tab_idx) => {
                    self.settings_tab = tab_idx;
                    self.open_settings();
                }
                LauncherAction::ToggleMicMute => {
                    let muted = crate::audio_privacy::toggle_mic_mute();
                    self.say(if muted { "麦克风已静音" } else { "麦克风已取消静音" });
                }
                LauncherAction::ToggleDnd => {
                    let mut next = false;
                    crate::auralsle_ai_status::config::update(|cfg| {
                        cfg.dnd_mode = !cfg.dnd_mode;
                        next = cfg.dnd_mode;
                    });
                    self.say(if next { "勿扰模式已开启" } else { "勿扰模式已关闭" });
                }
                LauncherAction::ToggleWirelessPage => {
                    self.show_page(BLUETOOTH_PAGE);
                    self.open = true;
                    self.forced_open_until = self.t + 1.2;
                }
                LauncherAction::MascotFeedCookie => {
                    self.pet_interact.forced_sleep = false;
                    self.pet_interact.mintu_cookie_until = self.t + 4.2;
                    self.pet_interact.ai_buddy_wave_until = self.t + 3.0;
                    self.pet.react(PetState::Satisfied);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                    self.pet_interact.record_interaction(3);
                    self.pet_interact.show_bubble(
                        crate::locale::tx("咔嚓咔嚓！巧克力饼干真香，分 AI 仔一半~"),
                        crate::pet_interact::BubbleAction::None,
                        3.8,
                        self.t,
                    );
                }
                LauncherAction::MascotServeTea => {
                    self.pet_interact.forced_sleep = false;
                    self.pet_interact.mintu_tea_until = self.t + 5.5;
                    self.pet_interact.ai_buddy_wave_until = self.t + 3.2;
                    self.pet.react(PetState::Satisfied);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                    self.pet_interact.record_interaction(3);
                    self.pet_interact.show_bubble(
                        crate::locale::tx("捧一杯热茶暖呼呼的~ 也请你歇一口气"),
                        crate::pet_interact::BubbleAction::None,
                        4.0,
                        self.t,
                    );
                }
                LauncherAction::MascotSwapAiSide => {
                    self.pet_interact.ai_buddy_dragged_pos = None;
                    let cur_side = self.pet_interact.ai_buddy_side_right.unwrap_or(true);
                    self.pet_interact.ai_buddy_preferred_right = Some(!cur_side);
                    self.pet_interact.ai_buddy_side_switched_at = self.t;
                    crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = None);
                    self.say("AI 搭档已平滑走位切换停靠侧");
                }
                LauncherAction::OpenDaozaiHouse => {
                    crate::onboarding::open_daozai_house_tab(ctx, 0);
                }
                LauncherAction::ReplaySplash => {
                    self.open_settings();
                    crate::opening_splash::request_replay(ctx);
                }
                LauncherAction::LaunchApp(path) => {
                    match crate::launcher::launch_app_path(&path) {
                        Ok(()) => self.say("已启动目标应用"),
                        Err(e) => self.say(e),
                    }
                }
                LauncherAction::PasteClip(text) => {
                    let auto_p = crate::auralsle_ai_status::config::get().clipboard_auto_paste;
                    crate::clipboard::paste_clip_to_active_window(ctx, &text, auto_p);
                    self.say(if auto_p { "已复制并自动粘贴" } else { "已复制到剪贴板" });
                }
                LauncherAction::PasteSnippet { title, expanded_body } => {
                    let auto_p = crate::auralsle_ai_status::config::get().clipboard_auto_paste;
                    crate::clipboard::paste_clip_to_active_window(ctx, &expanded_body, auto_p);
                    self.say(format!("已插入模板：{title}"));
                }
                LauncherAction::QuickAddTodo(text) => {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        self.todos.items.insert(0, model::TodoItem::new(trimmed.to_string()));
                        self.todos.save();
                        self.show_page(TODO_PAGE);
                        self.open = true;
                        self.forced_open_until = self.t + 1.2;
                        self.say(format!("已新建待办：{trimmed}"));
                    }
                }
                LauncherAction::ActivateScene(scene_id) => {
                    self.activate_scene(&scene_id, false);
                }
            }
        }
    }
}
