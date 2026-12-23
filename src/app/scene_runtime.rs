//! 主进程运行时场景切换与前景进程 / 时段双模式自动触发调度。

use super::{App, Env, PW};
use crate::paint::{self, Card, H};
use crate::scenes;
use crate::scenes::{SceneAutoTriggerMode, SceneSnapshot};
use crate::theme::{self, size, W};
use chrono::Timelike;
use eframe::egui::{Color32, Rect};

impl App {
    #[cfg(windows)]
    fn foreground_process_exe() -> Option<String> {
        use windows::core::PWSTR;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == 0 || pid == std::process::id() {
                return None;
            }
            let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc);
            if !ok || len == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase())
        }
    }

    #[cfg(not(windows))]
    fn foreground_process_exe() -> Option<String> {
        None
    }

    /// 立即激活指定场景配置；若为自动触发，首次会保存触发前状态快照以便条件结束后自动恢复。
    pub fn activate_scene(&mut self, scene_id: &str, auto_triggered: bool) {
        let Some(profile) = scenes::find_profile(scene_id) else {
            return;
        };
        let prev_id = scenes::store_snapshot().active_scene_id;
        let cur_cfg = crate::auralsle_ai_status::config::get();

        if auto_triggered {
            if self.scene_snapshot.is_none() {
                self.scene_snapshot = Some(SceneSnapshot::capture(
                    &prev_id,
                    cur_cfg.dnd_mode,
                    cur_cfg.battery_power_policy,
                    cur_cfg.mascot_bubble_enabled,
                    self.settings.mail_code,
                ));
            }
            self.auto_triggered_scene = Some(profile.id.clone());
        } else {
            self.scene_snapshot = None;
            self.auto_triggered_scene = None;
        }

        let target_dnd = profile.dnd_mode;
        let target_batt = profile.battery_power_policy.min(2);
        let target_bubble = profile.mascot_bubble_enabled;
        crate::auralsle_ai_status::config::update(|c| {
            c.dnd_mode = target_dnd;
            c.battery_power_policy = target_batt;
            c.mascot_bubble_enabled = target_bubble;
        });
        if profile.privacy_hide_mail {
            self.settings.mail_code = false;
        }
        let _ = scenes::set_active_scene_id(&profile.id);
        self.pending_scene_prompt = None;
        if auto_triggered {
            self.say(format!("已自动切换场景：{}", profile.name));
        } else {
            self.say(format!("已切换场景：{}", profile.name));
        }
    }

    /// 自动触发条件退出后，无感恢复进入自动场景前的用户设置快照。
    pub fn restore_scene_snapshot(&mut self) {
        let Some(snap) = self.scene_snapshot.take() else {
            return;
        };
        self.auto_triggered_scene = None;
        crate::auralsle_ai_status::config::update(|c| {
            c.dnd_mode = snap.dnd_mode;
            c.battery_power_policy = snap.battery_power_policy.min(2);
            c.mascot_bubble_enabled = snap.mascot_bubble_enabled;
        });
        self.settings.mail_code = snap.mail_code_reveal_require_click;
        let _ = scenes::set_active_scene_id(&snap.previous_scene_id);
        self.say("已结束自动场景并恢复原有设置");
    }

    /// 低开销场景巡检：每 2 秒检查一次前台进程与本地小时，绝不轮询全进程表。
    pub fn tick_scene_automation(&mut self, env: &Env) {
        if cfg!(test) || env.screen_locked {
            return;
        }
        if let Some((_, _, expires_at)) = self.pending_scene_prompt {
            if self.t >= expires_at {
                self.pending_scene_prompt = None;
            }
        }
        if (self.t - self.last_scene_check_t) < 2.0 {
            return;
        }
        self.last_scene_check_t = self.t;

        let store = scenes::store_snapshot();
        if store.trigger_mode == SceneAutoTriggerMode::ManualOnly {
            self.pending_scene_prompt = None;
            return;
        }

        if let Some(fg) = Self::foreground_process_exe() {
            self.scene_last_fg_exe = fg;
        }
        let hour = chrono::Local::now().hour() as u8;
        let desired = scenes::evaluate_trigger(
            &store,
            &self.scene_last_fg_exe,
            hour,
            self.scene_ignored_once.as_deref(),
        );

        match desired {
            Some(target_id) => {
                self.scene_nonmatch_since = None;
                if store.active_scene_id == target_id {
                    return;
                }
                match store.trigger_mode {
                    SceneAutoTriggerMode::SilentAuto => {
                        self.activate_scene(&target_id, true);
                    }
                    SceneAutoTriggerMode::AskBanner => {
                        if self
                            .pending_scene_prompt
                            .as_ref()
                            .is_none_or(|(id, _, _)| id != &target_id)
                        {
                            let title = scenes::find_profile(&target_id)
                                .map(|p| p.name)
                                .unwrap_or_else(|| target_id.clone());
                            self.pending_scene_prompt = Some((target_id, title, self.t + 16.0));
                        }
                    }
                    SceneAutoTriggerMode::ManualOnly => {}
                }
            }
            None => {
                if self.auto_triggered_scene.is_some() {
                    let since = *self.scene_nonmatch_since.get_or_insert(self.t);
                    if (self.t - since) >= 4.0 {
                        self.scene_nonmatch_since = None;
                        self.restore_scene_snapshot();
                    }
                } else {
                    self.scene_nonmatch_since = None;
                }
            }
        }
    }

    /// AskBanner 模式下悬浮在灵动岛下方/上方的轻确认横幅（「切换」/「忽略」）。
    pub(crate) fn draw_scene_ask_banner(&mut self, c: &Card, base_y: f32) -> Option<Rect> {
        let (target_id, scene_name, _) = self.pending_scene_prompt.clone()?;
        let label = format!("检测到场景「{scene_name}」");
        let text_w = c.text_w(&label, size::BODY, W::Semibold);
        let total_w = (text_w + 106.0).clamp(210.0, 350.0);
        let x0 = PW / 2.0 - total_w / 2.0;
        let card_rect = c.rect(x0, base_y, total_w, 26.0);
        let dark = !matches!(self.settings.skin, crate::model::Skin::Cream | crate::model::Skin::GlassLight);
        let pal = theme::IslandSurfacePalette::for_dark(dark);

        c.fill(x0, base_y, total_w, 26.0, 13.0, pal.card_bg);
        c.stroke(x0 + 0.5, base_y + 0.5, total_w - 1.0, 25.0, 12.5, 0.9, pal.card_border);
        c.text(x0 + 12.0, base_y + 17.0, &label, size::BODY, W::Semibold, pal.text_primary, H::Left);

        let sw_x = x0 + total_w - 86.0;
        let (sw_r, sw_c) = paint::capsule(
            c,
            sw_x,
            base_y + 4.0,
            38.0,
            18.0,
            "scene-ask-switch",
            Color32::from_rgb(37, 99, 235),
            Color32::from_rgb(59, 130, 246),
        );
        sw_c.centered_text(sw_x + 19.0, base_y + 13.0, "切换", 9.0, W::Semibold, Color32::WHITE, H::Center);

        let ig_x = x0 + total_w - 44.0;
        let (ig_r, ig_c) = paint::capsule(
            c,
            ig_x,
            base_y + 4.0,
            36.0,
            18.0,
            "scene-ask-ignore",
            pal.pill_bg,
            pal.pill_hover,
        );
        ig_c.centered_text(ig_x + 18.0, base_y + 13.0, "忽略", 9.0, W::Semibold, pal.text_secondary, H::Center);

        if sw_r.clicked() {
            self.activate_scene(&target_id, true);
        } else if ig_r.clicked() {
            self.scene_ignored_once = Some(target_id);
            self.pending_scene_prompt = None;
        }
        Some(card_rect)
    }
}
