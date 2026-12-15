use crate::app::App;
use crate::extras::{
    settings_card, settings_control_row, settings_label_with_help, settings_status,
};
use crate::plugin_notice::{Bridge, Decision, Event};
use eframe::egui;

#[derive(Default)]
pub(crate) struct NoticeHost {
    bridge: Option<Bridge>,
    source_id: String,
    source_name: String,
    message: String,
    screen_locked: bool,
}

impl App {
    pub fn start_plugin_notices(&mut self, ctx: &egui::Context) {
        match Bridge::start(&crate::model::config_dir(), ctx.clone()) {
            Ok(mut bridge) => {
                if !cfg!(test)
                    && bridge.sources().is_empty()
                    && (std::env::var_os("DAOZAI_DATA_DIR").is_some()
                        || std::env::var_os("AURALSLE_DATA_DIR").is_none())
                {
                    let marker = crate::model::config_dir()
                        .join("plugin-notices")
                        .join(".daozai-imported");
                    if !marker.exists()
                        && bridge
                            .import_daozai_sources()
                            .is_ok_and(|imported| !imported.is_empty())
                    {
                        let _ = crate::model::atomic_write(&marker, b"1");
                    }
                }
                bridge.display(
                    self.settings.notifications,
                    self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
                );
                self.plugin_notice_host.bridge = Some(bridge);
            }
            Err(error) => self.plugin_notice_host.message = error,
        }
    }

    pub fn authorize_plugin_notice_source(&mut self, id: &str, name: &str) -> Result<(), String> {
        let Some(bridge) = &mut self.plugin_notice_host.bridge else {
            return Err("本机接入尚未启动".into());
        };
        bridge.authorize(id, name)?;
        bridge.display(
            self.settings.notifications,
            self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
        );
        Ok(())
    }

    pub fn revoke_plugin_notice_source(&mut self, id: &str) -> Result<(), String> {
        let Some(bridge) = &mut self.plugin_notice_host.bridge else {
            return Err("本机接入尚未启动".into());
        };
        bridge.revoke(id)?;
        self.remove_plugin_notice_source(id);
        Ok(())
    }

    pub fn import_daozai_notice_sources_from(
        &mut self,
        source_dir: &std::path::Path,
    ) -> Result<Vec<(String, String)>, String> {
        let Some(bridge) = &mut self.plugin_notice_host.bridge else {
            return Err("本机接入尚未启动".into());
        };
        let imported = bridge.import_daozai_sources_from(source_dir)?;
        bridge.display(
            self.settings.notifications,
            self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
        );
        Ok(imported.into_iter().map(|s| (s.id, s.name)).collect())
    }

    pub fn plugin_notice_sources(&self) -> Vec<(String, String)> {
        self.plugin_notice_host
            .bridge
            .as_ref()
            .map(|bridge| {
                bridge
                    .sources()
                    .iter()
                    .map(|s| (s.id.clone(), s.name.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn plugin_notice_connection_file(&self, id: &str) -> Option<std::path::PathBuf> {
        self.plugin_notice_host
            .bridge
            .as_ref()
            .map(|bridge| bridge.connection_file(id))
    }

    pub fn sync_plugin_notice_display(&self) {
        if let Some(bridge) = &self.plugin_notice_host.bridge {
            bridge.display(
                self.settings.notifications,
                self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
            );
        }
    }

    pub fn submit_plugin_notice_decision_choice(
        &mut self,
        source: &str,
        id: &str,
        allow_once: bool,
    ) -> bool {
        self.submit_plugin_notice_decision(
            source,
            id,
            if allow_once {
                Decision::AllowOnce
            } else {
                Decision::Deny
            },
        )
    }

    pub fn active_plugin_notice_card_id(&self, source: &str) -> Option<String> {
        self.plugin_notice_ui
            .status_card_id(source)
            .map(str::to_owned)
    }

    pub fn plugin_notice_unread_count(&self) -> usize {
        self.plugin_notice_ui.unread_count()
    }

    pub fn poll_plugin_notices(&mut self) {
        if let Some(bridge) = self
            .plugin_notice_host
            .bridge
            .as_ref()
            .filter(|bridge| !bridge.sources().is_empty())
        {
            bridge.display(
                self.settings.notifications,
                self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
            );
            for event in bridge.drain() {
                self.receive_plugin_notice(event);
            }
        }
    }

    pub fn request_plugin_notice_open(&mut self, source: &str, id: &str, session: &str) {
        if !self.settings.notifications {
            return;
        }
        let sent = self
            .plugin_notice_host
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.open_session(source, id, session).is_ok());
        if !sent {
            self.receive_plugin_notice(Event::Opened {
                source: source.to_owned(),
                id: id.to_owned(),
                ok: false,
            });
        }
    }

    pub(crate) fn set_plugin_notice_screen_locked(&mut self, locked: bool) {
        if self.plugin_notice_host.screen_locked == locked {
            return;
        }
        self.plugin_notice_host.screen_locked = locked;
        if let Some(bridge) = &self.plugin_notice_host.bridge {
            bridge.display(
                self.settings.notifications,
                self.settings.notification_preview && !locked,
            );
        }
    }

    pub(crate) fn submit_plugin_notice_decision(&mut self, source: &str, id: &str, decision: Decision) -> bool {
        self.settings.notifications
            && self.settings.notification_preview
            && !self.plugin_notice_host.screen_locked
            && self
                .plugin_notice_host
                .bridge
                .as_ref()
                .is_some_and(|bridge| bridge.decide(source, id, decision))
    }

    pub(crate) fn plugin_notice_settings(&mut self, ui: &mut egui::Ui) {
        let host = &mut self.plugin_notice_host;
        settings_label_with_help(
            ui,
            "本机通知来源",
            "接入端可发送通知、更新状态并处理你点击的动作。关闭提醒会暂停接收，撤销全部授权会关闭本机接口。",
        );
        let mut revoke = None;
        settings_card(ui, |ui| {
            let Some(bridge) = &mut host.bridge else {
                settings_status(
                    ui,
                    if host.message.is_empty() {
                        "本机接入尚未启动"
                    } else {
                        &host.message
                    },
                    false,
                );
                return;
            };
            for source in bridge.sources() {
                ui.push_id(&source.id, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("撤销授权").clicked() {
                            revoke = Some(source.id.clone());
                        }
                        if ui.button("复制凭据路径").clicked() {
                            let path = bridge.connection_file(&source.id);
                            ui.ctx().copy_text(path.to_string_lossy().into_owned());
                            host.message = "已复制凭据文件路径".into();
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&source.name).truncate())
                                .on_hover_text(&source.id);
                        });
                    });
                });
                ui.separator();
            }
            settings_control_row(ui, "来源 ID", 104.0, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut host.source_id)
                        .vertical_align(egui::Align::Center)
                        .min_size(egui::vec2(0.0, 28.0))
                        .char_limit(64)
                        .hint_text("例如 author.tool"),
                )
            });
            settings_control_row(ui, "显示名称", 104.0, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut host.source_name)
                        .vertical_align(egui::Align::Center)
                        .min_size(egui::vec2(0.0, 28.0))
                        .char_limit(40)
                        .hint_text("显示在岛上提醒中"),
                )
            });
            let ready = !host.source_id.trim().is_empty() && !host.source_name.trim().is_empty();
            let pending_daozai = bridge
                .discover_daozai_sources()
                .map(|list| {
                    list.into_iter()
                        .filter(|s| !bridge.sources().iter().any(|cur| cur.id == s.id))
                        .count()
                })
                .unwrap_or(0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(ready, egui::Button::new("授权来源"))
                    .clicked()
                {
                    host.message =
                        match bridge.authorize(host.source_id.trim(), host.source_name.trim()) {
                            Ok(()) => {
                                host.source_id.clear();
                                host.source_name.clear();
                                "已授权。将凭据文件路径交给接入端。".into()
                            }
                            Err(error) => error,
                        };
                }
                if pending_daozai > 0
                    && ui
                        .button(format!("从岛仔导入 ({pending_daozai})"))
                        .clicked()
                {
                    host.message = match bridge.import_daozai_sources() {
                        Ok(imported) if !imported.is_empty() => format!(
                            "已从岛仔导入 {} 个通知来源并生成新凭据。",
                            imported.len()
                        ),
                        Ok(_) => "没有可导入的新通知来源。".into(),
                        Err(error) => error,
                    };
                }
            });
            if let Some(id) = revoke.take() {
                host.message = match bridge.revoke(&id) {
                    Ok(()) => {
                        revoke = Some(id);
                        "已撤销授权".into()
                    }
                    Err(error) => error,
                };
            }
            if !host.message.is_empty() {
                settings_status(ui, &host.message, false);
            }
        });
        if let Some(id) = revoke {
            self.remove_plugin_notice_source(&id);
        }
        if let Some(bridge) = &self.plugin_notice_host.bridge {
            bridge.display(
                self.settings.notifications,
                self.settings.notification_preview && !self.plugin_notice_host.screen_locked,
            );
        }
    }
}
