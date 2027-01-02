use crate::{bar_layout::*,paint::{self,Card,H},resident_date::ResidentDay,theme::{self,W}};
use eframe::egui::{self,Color32,RichText,Rect,Pos2,Vec2};

pub(crate) fn preview_layout(order:&[usize],quotas:usize,performance_width:f32)->Layout {
    let mut layout=Layout::new(true,quotas.max(1),true,true,false,true,true);
    layout.add_performance(performance_width);layout.reorder(order);layout
}

impl crate::app::App {
    pub(crate) fn resident_order_settings(&mut self, ui: &mut egui::Ui) {
        let default = if self.settings.show_battery {
            DEFAULT_ORDER.to_vec()
        } else {
            vec![QUOTA, PET, CLOCK, WEATHER, BATTERY, MUSIC, FOCUS, PERFORMANCE]
        };
        let mut order = if valid_order(&self.settings.resident_order) {
            self.settings.resident_order.clone()
        } else {
            default.clone()
        };
        let dark = ui.ctx().style().visuals.dark_mode;
        let skin = crate::extras::current_settings_skin_theme(ui.ctx());
        let acc = if cfg!(test) {
            Color32::from_rgb(56, 189, 248)
        } else {
            crate::auralsle_ai_status::plugins::active_accent_color()
        };

        // 顶部精简标题行 + 恢复默认按钮
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::locale::tx("常驻胶囊预览"))
                    .size(13.0)
                    .strong()
                    .color(ui.visuals().text_color()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(crate::locale::tx("拖动图标或下方标签排序 · 单击标签切换显隐"))
                    .size(11.0)
                    .color(ui.visuals().weak_text_color()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::settings_theme::settings_button(ui, "恢复默认").clicked() {
                    self.settings.resident_order.clear();
                    order = default.clone();
                }
            });
        });
        ui.add_space(10.0);

        let indices = self.quota_bar_indices();
        let count = indices.len();
        let weather_snapshot = self.weather_pill().cloned();
        let mcfg_res = if cfg!(test) {
            None
        } else {
            Some(crate::auralsle_ai_status::config::get())
        };
        let slot_enabled = |slot: usize, s: &crate::model::Settings| match slot {
            CLOCK => s.show_clock,
            BATTERY => s.show_battery,
            WEATHER => s.show_weather,
            PERFORMANCE => s.show_performance,
            PET => s.pet,
            QUOTA => mcfg_res.as_ref().map_or(true, |c| c.pill_show_quota),
            MUSIC => mcfg_res.as_ref().map_or(true, |c| c.pill_show_music),
            FOCUS => mcfg_res.as_ref().map_or(true, |c| c.pill_show_focus),
            _ => true,
        };
        let performance_enabled = self.module_on(crate::app::PERFORMANCE_PAGE)
            && self
                .settings
                .performance_bar
                .width(self.settings.performance_visible_metrics(), &self.settings.performance_metric_order)
                > 0.0;
        let performance_width = if performance_enabled {
            self.settings
                .performance_bar
                .width(self.settings.performance_visible_metrics(), &self.settings.performance_metric_order)
        } else {
            20.0
        };

        let now = chrono::Local::now();
        let clock_text = self.settings.clock_text(&now.format("%H:%M:%S").to_string());
        let clock = self.settings.show_clock.then_some(clock_text.as_str());
        let day = ResidentDay::new(self.settings.resident_date, now.date_naive());

        let show_outside_pet = !cfg!(test) && self.settings.pet && !self.pet_in_pill();
        let mut layout = if cfg!(test) {
            preview_layout(&order, count, performance_width)
        } else {
            let show_bat = self.settings.show_battery;
            let show_q = if mcfg_res.as_ref().map_or(true, |c| c.pill_show_quota) {
                count.max(1)
            } else {
                0
            };
            let show_mus = mcfg_res.as_ref().map_or(true, |c| c.pill_show_music);
            let show_foc = mcfg_res.as_ref().map_or(true, |c| c.pill_show_focus);
            let show_pet_in = self.settings.pet && self.pet_in_pill();
            let show_wea = self.settings.show_weather;
            let mut l = Layout::new(show_bat, show_q, show_mus, show_foc, false, show_pet_in, show_wea);
            if self.settings.show_performance {
                l.add_performance(performance_width);
            }
            if !self.settings.show_clock && day.is_none() {
                l.hide_clock();
            }
            l
        };
        for (position, extra) in self.quota_balance_layout(ui.ctx()) {
            layout.balance_tail(position, extra);
        }
        if let Some(day) = &day {
            layout.set_clock_width(day.group_width(ui.ctx(), clock));
        } else {
            if self.settings.clock_period != 0 {
                layout.widen_clock(40.0);
            }
            if self.settings.clock_seconds {
                layout.widen_clock(24.0);
            }
        }
        if let Some(extra) = self.weather_pill_extra(ui.ctx()) {
            layout.widen(WEATHER, extra);
        }
        if !cfg!(test) {
            layout.reorder(&order);
        }

        let anim_w = if cfg!(test) {
            layout.width
        } else {
            let w = ui
                .ctx()
                .animate_value_with_time(ui.id().with("rb-res-body-w"), layout.width, 0.18);
            if (w - layout.width).abs() > 0.2 {
                ui.ctx().request_repaint();
            }
            w
        };

        // 纯净无干扰预览舞台（76px 留足岛仔头顶帽子/耳朵/Zzz 空间，无假蓝块）
        let (stage, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 76.0), egui::Sense::hover());
        let stage_bg = if dark {
            crate::paint::mix(skin.bg_main, Color32::BLACK, 0.16)
        } else {
            crate::paint::mix(skin.bg_main, Color32::from_rgb(220, 226, 236), 0.35)
        };
        ui.painter().rect_filled(stage, 10.0, stage_bg);
        ui.painter().rect_stroke(stage, 10.0, egui::Stroke::new(1.0_f32, skin.border), egui::StrokeKind::Inside);

        let side_reserve = if show_outside_pet { 92.0 } else { 44.0 };
        let scale = ((stage.width() - side_reserve) / anim_w.max(1.0)).min(1.0).max(0.4);
        let pill = self.settings.island_shape == crate::model::IslandShape::Pill;
        let origin_y = if pill {
            stage.center().y - 15.0 * scale + 3.0
        } else {
            let bezel_col = if dark { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(14) };
            ui.painter().line_segment(
                [Pos2::new(stage.left() + 14.0, stage.top() + 8.0), Pos2::new(stage.right() - 14.0, stage.top() + 8.0)],
                egui::Stroke::new(1.0_f32, bezel_col),
            );
            stage.top() + 8.0
        };
        let body_shift = if show_outside_pet { 16.0 * scale } else { 0.0 };
        let origin = Pos2::new(stage.center().x - anim_w * scale * 0.5 + body_shift, origin_y);
        let body = Rect::from_min_size(origin, Vec2::new(anim_w * scale, 30.0 * scale));

        // 1:1 真实岛体渲染（直接复用桌面皮肤着色网格 / 毛玻璃 / 液态玻璃 / 经典）
        self.paint_preview_island_body(ui.painter(), body, pill, scale);

        let hover_id = egui::Id::new("resident_preview_hover_slot");
        let prev_hover_slot = ui.data(|d| d.get_temp::<Option<usize>>(hover_id)).flatten();
        let mut next_hover_slot: Option<usize> = None;

        // 若当前开启了「岛仔常驻岛外」，按真实桌面效果把岛仔画在主岛左侧外缘
        if show_outside_pet {
            let mut pcard = Card::new(ui, Pos2::new(body.left() - 38.0 * scale, origin_y), stage);
            pcard.s = scale;
            self.pet.draw(&pcard, 16.0, self.t, self.skin_palette());
            if prev_hover_slot == Some(PET) {
                let pr = Rect::from_center_size(Pos2::new(body.left() - 22.0 * scale, origin_y + 15.0 * scale), Vec2::new(34.0 * scale, 32.0 * scale));
                ui.painter().rect_stroke(pr, 8.0, egui::Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 120)), egui::StrokeKind::Inside);
            }
        }

        let content_from = crate::skin_paint::shape_count(ui.ctx(), ui.layer_id());
        let mut card = Card::new(ui, origin, stage);
        card.s = scale;
        let cx = anim_w * 0.5;
        let pointer = ui.ctx().pointer_interact_pos();
        let dragged = egui::DragAndDrop::payload::<usize>(ui.ctx());
        let mut movement = None;
        let mut toggle_slot: Option<usize> = None;
        let label = |slot| match slot {
            CLOCK if day.is_some() => {
                if clock.is_some() {
                    "时间和日期"
                } else {
                    "日期"
                }
            }
            CLOCK => "时间",
            BATTERY => "电量",
            WEATHER => "天气",
            QUOTA => "AI 额度",
            MUSIC => "音乐",
            FOCUS => "专注",
            PERFORMANCE => "系统性能",
            _ => "岛仔",
        };

        for (index, &slot) in order.iter().enumerate() {
            let Some(raw_slot_x) = layout.x.get(slot).copied().flatten() else {
                continue;
            };
            let raw_x = cx + raw_slot_x;
            let x = if cfg!(test) {
                raw_x
            } else {
                let anim_x = ui.ctx().animate_value_with_time(ui.id().with(("rb-res-slot-x", slot)), raw_x, 0.18);
                if (anim_x - raw_x).abs() > 0.2 {
                    ui.ctx().request_repaint();
                }
                anim_x
            };
            let width = match slot {
                CLOCK => layout.widths[CLOCK],
                BATTERY => 20.0,
                WEATHER => layout.widths[WEATHER],
                PET => 32.0,
                MUSIC => 14.0,
                FOCUS => crate::focus_bar::WIDTH,
                PERFORMANCE => layout.widths[PERFORMANCE],
                _ => {
                    let left = layout.quota_slots().filter_map(|i| layout.x[i].map(|x| x - layout.widths[i] / 2.0)).fold(f32::INFINITY, f32::min);
                    let right = layout.quota_slots().filter_map(|i| layout.x[i].map(|x| x + layout.widths[i] / 2.0)).fold(f32::NEG_INFINITY, f32::max);
                    right - left
                }
            };
            let left = if slot == QUOTA {
                cx + layout.quota_slots().filter_map(|i| layout.x[i].map(|x| x - layout.widths[i] / 2.0)).fold(f32::INFINITY, f32::min)
            } else {
                x - width / 2.0
            };
            let rect = card.rect(left - 5.0, 1.0, width + 10.0, 28.0);
            let response = ui
                .interact(rect, ui.id().with(("resident-icon", slot)), egui::Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Grab);
            response.dnd_set_drag_payload(slot);
            if let (Some(from), Some(point)) = (dragged.as_deref(), pointer) {
                if *from != slot && rect.contains(point) && ui.input(|i| i.pointer.primary_down()) {
                    movement = Some((*from, index));
                }
            }
            let is_dragged = dragged.as_deref() == Some(&slot);
            if response.hovered() {
                next_hover_slot = Some(slot);
            }
            if response.double_clicked() && !is_dragged {
                toggle_slot = Some(slot);
            }
            let dx = if is_dragged {
                pointer.map(|p| ((p.x - origin.x) / scale - (left + width / 2.0)).clamp(-left, anim_w - left - width)).unwrap_or(0.0)
            } else {
                0.0
            };
            let is_synced_hover = prev_hover_slot == Some(slot);
            if is_dragged {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                ui.painter().rect(
                    rect,
                    7.0,
                    Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 28),
                    egui::Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 165)),
                    egui::StrokeKind::Inside,
                );
            } else if response.hovered() || is_synced_hover {
                ui.painter().rect(
                    rect,
                    7.0,
                    Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 22),
                    egui::Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 110)),
                    egui::StrokeKind::Inside,
                );
            }

            let enabled = slot_enabled(slot, &self.settings);
            let opacity = if cfg!(test) {
                let runtime_active = match slot {
                    CLOCK => clock.is_some() || day.is_some(),
                    BATTERY => self.settings.show_battery && self.resident_power.0.is_some(),
                    WEATHER => self.settings.show_weather && weather_snapshot.is_some(),
                    PERFORMANCE => self.performance_on_bar(),
                    PET => self.settings.pet,
                    QUOTA => enabled && count > 0,
                    MUSIC => enabled && self.media.is_music(),
                    FOCUS => enabled && self.pomo.running,
                    _ => true,
                };
                if runtime_active || is_dragged { 1.0 } else { 0.34 }
            } else {
                1.0
            };
            let c = card.shifted(dx, 0.0).faded(opacity).ghost();
            match slot {
                PERFORMANCE if performance_enabled => self.paint_performance_bar(&c, x),
                PERFORMANCE => {
                    c.arc(x, 15.0, 7.0, 2.25, 7.18, 2.0, theme::GRAY);
                    c.seg((x, 15.0), (x + 3.0, 11.5), 1.8, theme::WHITE);
                }
                BATTERY => paint::battery(&c, x, 15.0, self.resident_power.0, self.resident_power.1, 1.0),
                CLOCK => {
                    if let Some(day) = &day {
                        day.draw_group(&c, x, clock);
                    } else {
                        paint::clock(&c, x - paint::clock_width(&c, &clock_text, theme::size::PILL_CLOCK) / 2.0, 21.0, &clock_text, theme::size::PILL_CLOCK);
                    }
                }
                WEATHER => {
                    if let Some(snapshot) = weather_snapshot.as_ref() {
                        self.paint_pill_weather(&c, x, &layout, snapshot);
                    } else {
                        crate::weather_ui::icon(&c, x, 15.0, 16.0, crate::weather::Kind::Partly);
                    }
                }
                PET => self.pet.draw(&c, x, self.t, self.skin_palette()),
                MUSIC => {
                    paint::playback_bars(&c, x, 15.0, self.t, self.media.playing, theme::WHITE);
                    if self.media.playing {
                        let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                    }
                }
                FOCUS => crate::focus_bar::draw(&c, x, 15.0, self.t, &self.pomo, self.phase_secs(self.pomo.phase), false),
                QUOTA if count > 0 => self.draw_quota_bar(&c, cx, &layout),
                _ => {
                    c.ring(x, 15.0, 10.0, 2.0, theme::GRAY);
                    c.text(x, 18.0, "AI", 7.0, W::Bold, theme::WHITE, H::Center);
                }
            }
            if is_dragged {
                ui.painter().line_segment(
                    [Pos2::new(rect.center().x, body.bottom() + 5.0), Pos2::new(rect.center().x, body.bottom() + 11.0)],
                    egui::Stroke::new(2.0_f32, acc),
                );
            }
            response.on_hover_text(crate::locale::tx(&format!(
                "{} · {}（按住拖动位置 · 双击切换显示/隐藏）",
                label(slot),
                if enabled { "已显示" } else { "已隐藏" }
            )));
        }

        if let Some(palette) = self.skin_palette() {
            let end = crate::skin_paint::shape_count(ui.ctx(), ui.layer_id());
            crate::skin_paint::recolor_layer(ui.ctx(), ui.layer_id(), &[(content_from, end)], &palette);
        }

        // 下方交互式元件胶囊栏（支持单击切换显隐 + 按住拖动排序，覆盖已隐藏组件）
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (index, &slot) in order.iter().enumerate() {
                let enabled = slot_enabled(slot, &self.settings);
                let txt = crate::locale::tx(label(slot));
                let galley = ui.painter().layout_no_wrap(txt.clone(), theme::font(11.5, W::Regular), ui.visuals().text_color());
                let chip_w = galley.size().x + 28.0;
                let (chip_r, chip_resp) = ui.allocate_exact_size(Vec2::new(chip_w, 24.0), egui::Sense::click_and_drag());
                let chip_resp = chip_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                chip_resp.dnd_set_drag_payload(slot);
                let is_chip_dragged = dragged.as_deref() == Some(&slot);
                if let (Some(from), Some(point)) = (dragged.as_deref(), pointer) {
                    if *from != slot && chip_r.contains(point) && ui.input(|i| i.pointer.primary_down()) {
                        movement = Some((*from, index));
                    }
                }
                if chip_resp.hovered() {
                    next_hover_slot = Some(slot);
                }
                if chip_resp.clicked() && !is_chip_dragged {
                    toggle_slot = Some(slot);
                }
                let highlighted = chip_resp.hovered() || prev_hover_slot == Some(slot) || is_chip_dragged;
                let chip_fill = if enabled {
                    let base = crate::paint::mix(skin.bg_ctrl, acc, if dark { 0.18 } else { 0.14 });
                    if highlighted {
                        crate::paint::mix(base, acc, 0.14)
                    } else {
                        base
                    }
                } else if highlighted {
                    crate::paint::mix(skin.bg_ctrl, ui.visuals().text_color(), 0.08)
                } else {
                    skin.bg_ctrl
                };
                let chip_border = if enabled {
                    Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if highlighted { 185 } else { 115 })
                } else if highlighted {
                    crate::paint::mix(skin.border, ui.visuals().text_color(), 0.25)
                } else {
                    skin.border
                };
                let cp = ui.painter();
                cp.rect(chip_r, 12.0, chip_fill, egui::Stroke::new(1.0_f32, chip_border), egui::StrokeKind::Inside);
                let dot_c = Pos2::new(chip_r.left() + 11.0, chip_r.center().y);
                if enabled {
                    cp.circle_filled(dot_c, 3.0, acc);
                } else {
                    cp.circle_stroke(dot_c, 2.8, egui::Stroke::new(1.2_f32, ui.visuals().weak_text_color()));
                }
                let fg = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
                cp.text(Pos2::new(chip_r.left() + 19.0, chip_r.center().y), egui::Align2::LEFT_CENTER, txt, theme::font(11.5, W::Regular), fg);
            }
        });

        if let Some((slot, index)) = movement {
            if let Some(from) = order.iter().position(|value| *value == slot) {
                order.remove(from);
                order.insert(index, slot);
                self.settings.resident_order = order;
            }
        }

        ui.data_mut(|d| d.insert_temp(hover_id, next_hover_slot));

        if let Some(slot) = toggle_slot {
            match slot {
                CLOCK => self.settings.show_clock = !self.settings.show_clock,
                BATTERY => self.settings.show_battery = !self.settings.show_battery,
                WEATHER => self.settings.show_weather = !self.settings.show_weather,
                PERFORMANCE => self.settings.show_performance = !self.settings.show_performance,
                PET => self.set_pet(!self.settings.pet),
                QUOTA if !cfg!(test) => {
                    crate::auralsle_ai_status::config::update(|cfg| cfg.pill_show_quota = !cfg.pill_show_quota);
                }
                MUSIC if !cfg!(test) => {
                    crate::auralsle_ai_status::config::update(|cfg| cfg.pill_show_music = !cfg.pill_show_music);
                }
                FOCUS if !cfg!(test) => {
                    crate::auralsle_ai_status::config::update(|cfg| cfg.pill_show_focus = !cfg.pill_show_focus);
                }
                _ => {}
            }
        }
    }
}
