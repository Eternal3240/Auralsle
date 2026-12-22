//! 新手引导、版本更新指引与快捷键速查模块（#O1 / #O2 / #W1 / #H1）：
//! - `#O1` 首次启动 3 步轻引导卡（选择语言与停靠 → 一键预设页面 → 手势与互动上手）
//! - `#O2` 3 个场景化预设模板（清爽日常 / 学习办公 / 开发者）
//! - `#W1` 升级后「本次更新亮点」弹窗（带 `去看看` 快速跳转）
//! - `#H1` 快捷键速查浮窗（不占主界面，按需弹出）

use eframe::egui;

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
pub enum StarterPreset {
    CleanDaily,
    StudyWork,
    Developer,
}

impl StarterPreset {
    pub fn apply(self, settings: &mut crate::model::Settings) {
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
            // 音乐(0) 专注(1) 健康(2) 置物(4) 剪贴(12) 天气(10)
            Self::CleanDaily => set_on(&mut settings.visible_pages, &[0, 1, 2, 10, 12]),
            // 专注(1) 健康(2) 待办(3) 置物(4) 日程(7) 翻译(11) 剪贴(12)
            Self::StudyWork => set_on(&mut settings.visible_pages, &[1, 2, 3, 4, 7, 11, 12]),
            // AI额度(6) Agent(8) 性能(9) 翻译(11) 剪贴(12) 电池(15)
            Self::Developer => set_on(&mut settings.visible_pages, &[6, 8, 9, 11, 12, 15]),
        }
        if len > 0 && !settings.visible_pages.iter().any(|&v| v) {
            settings.visible_pages[0] = true;
        }
        settings.save();
    }
}

/// 渲染「新手引导 / 5.0 更新亮点 / 快捷键速查」三个轻量悬浮小窗口。
/// 返回用户点击的跳转目标（若有），由调用方切换设置页签。
pub fn draw_windows(ctx: &egui::Context, settings: &mut crate::model::Settings) -> JumpTarget {
    if cfg!(test) {
        return JumpTarget::None;
    }
    let mut jump = JumpTarget::None;
    let cur_ver = env!("CARGO_PKG_VERSION");

    // 1. 首次启动 / 版本升级自动检查（仅触发一次弹窗状态）
    let auto_id = egui::Id::new("auraisle_v5_auto_checked");
    let checked = ctx.data(|d| d.get_temp::<bool>(auto_id).unwrap_or(false));
    let whats_new_id = egui::Id::new("auraisle_whats_new_open");
    let tour_id = egui::Id::new("auraisle_quick_tour_open");
    let tour_step_id = egui::Id::new("auraisle_quick_tour_step");
    let shortcuts_id = egui::Id::new("auraisle_shortcuts_guide_open");

    if !checked {
        ctx.data_mut(|d| d.insert_temp(auto_id, true));
        let dir = crate::model::config_dir();
        let has_existing_profile = dir.join("settings.json").exists()
            || dir.join("ai_status.json").exists()
            || dir.join("config.json").exists()
            || dir.join("water.json").exists();
        let cfg = crate::auralsle_ai_status::config::get();
        if !has_existing_profile && !cfg.onboarding_completed {
            // 全新安装：弹出新用户 3 步轻引导（不弹更新亮点）
            ctx.data_mut(|d| {
                d.insert_temp(tour_id, true);
                d.insert_temp(tour_step_id, 0u8);
            });
        } else if cfg.last_seen_version != cur_ver {
            // 外部安装包覆盖更新：只要检测到版本变化就弹出「本次更新亮点」，绝不触发新用户引导
            if !cfg.onboarding_completed {
                crate::auralsle_ai_status::config::update(|c| {
                    c.onboarding_completed = true;
                });
            }
            ctx.data_mut(|d| d.insert_temp(whats_new_id, true));
        }
    }

    // 2. #W1 版本更新亮点弹窗
    let mut wn_open = ctx.data(|d| d.get_temp::<bool>(whats_new_id).unwrap_or(false));
    if wn_open {
        let mut keep = wn_open;
        egui::Window::new(format!("{} v{}", crate::locale::tx("本次更新亮点"), cur_ver))
            .open(&mut keep)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(400.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(crate::locale::tx("欢迎升级到灵屿 5.0！以下是本次最值得体验的新内容："))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(6.0);
                let items = [
                    ("岛仔全套互动", "摸头、戳一戳连击、拖文件投喂、右键菜单与每日问候", JumpTarget::MascotGuide),
                    ("岛内键盘导航", "展开态悬停时支持 ←/→ 切页、1–9 直达、Esc 收起、Space 专注控制", JumpTarget::Shortcuts),
                    ("顶栏勿扰与隐私灯", "真月牙勿扰开关 + 麦克风一键静音与实时占用指示", JumpTarget::General),
                    ("多屏自愈与备份诊断", "DPI/分辨率变化自动重排，支持脱敏配置导出与崩溃日志包", JumpTarget::Backup),
                    ("五语齐平与排版统一", "繁/简/英/日/韩 100% 词条对齐，顶栏锚点与字号全面统一", JumpTarget::None),
                ];
                for (title, desc, target) in items {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(crate::locale::tx(title)).strong().size(12.5));
                            ui.label(egui::RichText::new(crate::locale::tx(desc)).size(11.0).color(ui.visuals().weak_text_color()));
                        });
                        if target != JumpTarget::None {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(crate::locale::tx("去看看")).clicked() {
                                    jump = target;
                                }
                            });
                        }
                    });
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::locale::tx("我知道了")).clicked() {
                        crate::auralsle_ai_status::config::update(|c| {
                            c.last_seen_version = cur_ver.to_owned();
                            c.onboarding_completed = true;
                        });
                        wn_open = false;
                    }
                });
            });
        ctx.data_mut(|d| d.insert_temp(whats_new_id, wn_open && keep));
        if !(wn_open && keep) {
            crate::auralsle_ai_status::config::update(|c| {
                c.last_seen_version = cur_ver.to_owned();
            });
        }
    }

    // 3. #O1 首次启动 3 步轻引导卡（含 #O2 场景预设模板）
    let mut tour_open = ctx.data(|d| d.get_temp::<bool>(tour_id).unwrap_or(false));
    if tour_open {
        let mut step = ctx.data(|d| d.get_temp::<u8>(tour_step_id).unwrap_or(0));
        let mut keep = tour_open;
        egui::Window::new(crate::locale::tx("新手引导"))
            .open(&mut keep)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(390.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!("{} {}/3", crate::locale::tx("步骤"), step + 1))
                        .size(11.0)
                        .color(egui::Color32::from_rgb(125, 211, 252)),
                );
                ui.add_space(4.0);
                match step {
                    0 => {
                        ui.label(egui::RichText::new(crate::locale::tx("欢迎使用灵屿 5.0")).strong().size(14.0));
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx("灵屿是一座轻巧常驻屏幕边缘的灵动岛。点击收起胶囊即可展开，随时在「常规」中切换 5 种界面语言或停靠位置。"))
                                .size(11.5)
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    1 => {
                        ui.label(egui::RichText::new(crate::locale::tx("选择你的常用页面预设")).strong().size(14.0));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(crate::locale::tx("清爽日常")).clicked() {
                                StarterPreset::CleanDaily.apply(settings);
                            }
                            if ui.button(crate::locale::tx("学习办公")).clicked() {
                                StarterPreset::StudyWork.apply(settings);
                            }
                            if ui.button(crate::locale::tx("开发者")).clicked() {
                                StarterPreset::Developer.apply(settings);
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(crate::locale::tx("点击预设立即生效，之后随时可在「页面管理」中增减或拖拽排序。"))
                                .size(11.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    _ => {
                        ui.label(egui::RichText::new(crate::locale::tx("三秒上手核心手势")).strong().size(14.0));
                        ui.add_space(4.0);
                        for line in [
                            "• 鼠标滚轮或 ←/→ 键快速切换展开页",
                            "• 拖拽本地文件到收起态直接投喂进置物架",
                            "• 左右揉动摸头、右键点击岛仔体验互动彩蛋",
                            "• 展开顶栏月牙切换勿扰，麦克风图标一键静音",
                        ] {
                            ui.label(egui::RichText::new(crate::locale::tx(line)).size(11.5));
                        }
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if step > 0 && ui.button(crate::locale::tx("上一步")).clicked() {
                        step -= 1;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if step < 2 {
                            if ui.button(crate::locale::tx("下一步")).clicked() {
                                step += 1;
                            }
                        } else if ui.button(crate::locale::tx("开始使用")).clicked() {
                            crate::auralsle_ai_status::config::update(|c| {
                                c.onboarding_completed = true;
                                c.last_seen_version = cur_ver.to_owned();
                            });
                            tour_open = false;
                        }
                        if ui.button(crate::locale::tx("跳过")).clicked() {
                            crate::auralsle_ai_status::config::update(|c| {
                                c.onboarding_completed = true;
                                c.last_seen_version = cur_ver.to_owned();
                            });
                            tour_open = false;
                        }
                    });
                });
            });
        ctx.data_mut(|d| {
            d.insert_temp(tour_id, tour_open && keep);
            d.insert_temp(tour_step_id, step);
        });
    }

    // 4. #H1 快捷键速查浮窗
    let mut sc_open = ctx.data(|d| d.get_temp::<bool>(shortcuts_id).unwrap_or(false));
    if sc_open {
        let mut keep = sc_open;
        egui::Window::new(crate::locale::tx("快捷键速查"))
            .open(&mut keep)
            .collapsible(false)
            .resizable(false)
            .default_width(340.0)
            .show(ctx, |ui| {
                let rows = [
                    ("← / →", "切换上一个 / 下一个可见页面"),
                    ("1 – 9", "按顺序直达第 1–9 个可见页面"),
                    ("Esc", "关闭顶部页面抽屉或收起灵屿"),
                    ("Space", "专注页一键开始 / 暂停番茄钟"),
                    ("左键麦克风", "一键静音 / 取消静音默认麦克风"),
                    ("右键麦克风", "打开系统音频输出切换面板"),
                    ("左键月牙", "切换勿扰模式（静默非紧急提醒）"),
                ];
                for (key, desc) in rows {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(key)
                                .strong()
                                .size(11.5)
                                .color(egui::Color32::from_rgb(125, 211, 252)),
                        );
                        ui.label(egui::RichText::new(crate::locale::tx(desc)).size(11.5));
                    });
                    ui.add_space(2.0);
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(crate::locale::tx("提示：岛内键盘导航需在展开态且鼠标悬停灵屿上时生效，不干扰其他软件输入。"))
                        .size(10.5)
                        .color(ui.visuals().weak_text_color()),
                );
            });
        ctx.data_mut(|d| d.insert_temp(shortcuts_id, sc_open && keep));
    }

    jump
}

pub fn open_whats_new(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_whats_new_open"), true));
}

pub fn open_quick_tour(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("auraisle_quick_tour_open"), true);
        d.insert_temp(egui::Id::new("auraisle_quick_tour_step"), 0u8);
    });
}

pub fn open_shortcuts_guide(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_shortcuts_guide_open"), true));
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
                                        egui::Stroke::new(1.0, stage_border),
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
                                            .stroke(egui::Stroke::new(1.0, stage_border))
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
