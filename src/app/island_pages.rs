use super::*;

impl App {
    pub(crate) fn panel_body(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        self.handle_island_keyboard_nav(c.ui.ctx());
        if !self.auralsle_music_island_active() {
            let base_gx = 396.0;
            #[cfg(windows)]
            self.draw_tray_shortcut(c, base_gx);
            let settings=c.hit(base_gx - 12.0,6.0,24.0,24.0,"page-settings"); let settings=if cfg!(test){settings.on_hover_text(crate::locale::tx(&format!("打开{}设置窗口",self.navigation_page_name(self.page))))}else{settings};
            let (hover,press)=c.hover_t(&settings);
            // [React Bits · Magnet] 顶栏齿轮图标磁吸指针微偏移
            let gear_mag = if cfg!(test) {
                Vec2::ZERO
            } else {
                crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(base_gx, 18.0), 26.0, 3.2)
            };
            let gx = base_gx + gear_mag.x;
            let gy = 18.0 + gear_mag.y;
            #[cfg(windows)]
            let glass_ctrl = self.glass_controls_ready();
            #[cfg(not(windows))]
            let glass_ctrl = false;
            #[cfg(windows)]
            if glass_ctrl {
                c.material_circle_with_role(&settings, gx, gy, 11.0, crate::material::ControlRole::Gear);
            }
            let gear_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            let gear_scale = self.glass_control_scale(&settings, press);
            if self.page == 0 && !cfg!(test) {
                let dcfg = crate::auralsle_ai_status::config::get();
                let (pal, _) = crate::auralsle_music::resolve_palette(&dcfg, self.music_artwork.as_ref().map(|(img, _)| img.as_ref()));
                if !glass_ctrl && hover > 0.01 {
                    crate::auralsle_music::paint_music_trigger_circle(c, gx, gy, 11.0, pal.accent, hover, false);
                }
                paint::gear(&c.scaled(gx, gy, gear_scale), gx, gy, paint::mix(pal.accent, theme::WHITE, hover * 0.45));
            } else {
                let theme_acc = self.header_control_accent();
                let light_skin = self.skin_palette().is_some_and(|p| crate::skin_paint::light_paper(&p));
                let (gear_bg, gear_fg, _) = Self::header_btn_colors(theme_acc, light_skin, hover, press, 0.0);
                if !glass_ctrl || press > 0.01 {
                    c.circle(gx, gy, 11.0, gear_bg);
                }
                paint::gear(&c.scaled(gx, gy, gear_scale), gx, gy, gear_fg);
            }
            let gear_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            if gear_to > gear_from {
                self.panel_keep_ranges.push((gear_from, gear_to));
            }
            if settings.clicked(){
                if self.page >= BUILTIN_PAGE_COUNT {
                    self.open_page_settings(self.page);
                } else {
                    self.settings_tab = if self.page < 10 {
                        [1,2,3,5,4,7,11,8,12,13][self.page]
                    } else if self.page == 10 {
                        18
                    } else if self.page == 11 {
                        19
                    } else if self.page == 13 {
                        // 设备岛齿轮直接跳入统一的「设备 -> 无线外设与胶囊」分类页
                        c.ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), 1usize));
                        20
                    } else if self.page == 14 {
                        // 亮度岛齿轮直接跳入统一的「设备 -> 显示器与亮度」分类页
                        c.ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), 0usize));
                        20
                    } else if self.page == BATTERY_PAGE {
                        c.ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), 1usize));
                        self.pending_sysmon_subtab = Some(1);
                        13
                    } else if self.page == DAOZAI_HOUSE_PAGE {
                        17
                    } else {
                        5
                    };
                    self.open_settings();
                }
            }
        }
        if false {

            self.settings_tab = if self.page < 10 {
                [1,2,3,5,4,7,11,8,12,13][self.page]
            } else if self.page == 10 {
                18
            } else if self.page == 11 {
                19
            } else {
                5
            };
            self.open_settings();
        }
        if self.subpage==Some(self.page) {
            c.text(15.0,25.0,"‹",19.0,W::Bold,theme::WHITE,H::Left);
            // 健康提醒设置沿用主页的标题 + 喝水/久坐切换，切到哪边就设置哪边。
            if self.page==2 && self.health_time {c.text(31.0,25.0,"提醒时段",size::TITLE,W::Bold,theme::WHITE,H::Left);}
            else if self.page==2 {let sv=self.sit_view_t.pos.clamp(0.0,1.0);self.health_tabs(c,31.0,sv,true);}
            else {c.text(37.0,25.0,"专注设置",size::TITLE,W::Bold,theme::WHITE,H::Left);}
            // 「提醒时段」二级页的返回先回到健康提醒设置，再退出设置。
            if c.hit(9.0,7.0,28.0,23.0,"subpage-back").clicked(){
                if self.page==2 && self.health_time {self.health_time=false;} else {self.subpage=None;self.settings_editing=false;}
            }
            self.page_settings(c);self.nav(c);return;
        }
        #[cfg(feature="sdk-js")]
        self.draw_plugin_keyboard(c, env, cmds);
        let e = self.page_e();
        let drawer_anim = if cfg!(test) {
            0.0
        } else {
            c.ui.ctx().animate_bool_with_time(
                egui::Id::new("top-tab-drawer-anim"),
                self.top_tab_drawer_open,
                0.16,
            )
        };
        let drawer_dim = (1.0 - drawer_anim * 0.90).clamp(0.08, 1.0);
        let raw_mode = if cfg!(test) { 0 } else { crate::auralsle_ai_status::config::get().page_switch_anim % 4 };
        let anim_mode = if raw_mode == 2 { 3 } else { raw_mode };
        let tx_dur = if cfg!(test) { 0.36 } else if anim_mode == 3 { 0.46 } else { 0.36 };
        let in_tx = e < (tx_dur + 0.04) && self.page_from != self.page;
        let active_title_bounds = if in_tx {
            let u_tx = (e / tx_dur).clamp(0.0, 1.0);
            let ease_cubic = 1.0 - (1.0 - u_tx).powi(3);
            let ease_quart = 1.0 - (1.0 - u_tx).powi(4);
            // 二阶欠阻尼磁吸弹簧（适度过冲 ~13% -> 柔顺收敛，确保页面标题与控件稳稳留在岛体内侧）
            let env_m = (-u_tx * 5.6).exp() * (1.0 - u_tx * u_tx);
            let omega = u_tx * 10.2;
            let ease_magnet = if u_tx >= 0.998 {
                1.0
            } else {
                1.0 - env_m * (omega.cos() - 0.36 * omega.sin())
            };

            let (old_a, new_a) = if cfg!(test) {
                (1.0 - smoothstep(0.0, 0.18, e), smoothstep(0.02, 0.28, e))
            } else {
                // 全三种切页动画统一采用平滑先退后入曲线：旧页在触及侧边裁切前先行淡尽，新页于边缘隐入、居中身位渐显，彻底杜绝两侧文字被硬切
                let out_t = (e / (tx_dur * 0.46)).clamp(0.0, 1.0);
                let out_s = out_t * out_t * (3.0 - 2.0 * out_t);
                let old_fade = (1.0 - out_s).powi(2);
                let in_t = ((e - tx_dur * 0.14) / (tx_dur * 0.72)).clamp(0.0, 1.0);
                let in_s = in_t * in_t * (3.0 - 2.0 * in_t);
                let new_fade = in_s.powf(1.15);
                match anim_mode {
                    // 0. 平滑滑动 (Smooth Slide)
                    0 => (old_fade, new_fade),
                    // 1. 流光渐显 (React Bits · AnimatedContent)
                    1 => ((1.0 - smoothstep(0.0, tx_dur * 0.44, e)).powi(2), smoothstep(tx_dur * 0.10, tx_dur * 0.78, e)),
                    // 3. 磁吸回弹 (React Bits · MagnetSpring)
                    _ => (old_fade, new_fade),
                }
            };

            // 切页过渡严格跟随当前动态岛宽/高安全区（左箭头右缘..右箭头左缘，顶栏下方..底豆上方），
            // 防止宽度不同的页面或快速连按翻页时内容被固定 408px 边界硬切。
            let base_clip = c.painter.clip_rect();
            let cur_w = self.w.pos.max(PW);
            let left_off = ((PW - cur_w) * 0.5).min(0.0);
            let safe_title_rect = c.rect(left_off, 0.0, cur_w, 34.0).intersect(base_clip);
            let safe_body_rect = c.rect(left_off, 0.0, cur_w, self.h.pos.max(24.0)).intersect(base_clip);

            let mut tx_base = c.clone();
            if safe_body_rect.is_positive() {
                tx_base.painter.set_clip_rect(safe_body_rect);
            }
            let mut tx_title = c.clone();
            if safe_title_rect.is_positive() {
                tx_title.painter.set_clip_rect(safe_title_rect);
            }

            if old_a > if cfg!(test) { 0.01 } else { 0.03 } {
                let oc = tx_base.faded(old_a).ghost();
                let ot = tx_title.faded((old_a * 0.90).clamp(0.0, 1.0)).ghost();
                if cfg!(test) {
                    let _ = self.page_title(self.page_from, &oc);
                } else {
                    let ot_xform = ot.shifted(-self.page_dir * 12.0 * ease_cubic, 0.0);
                    let _ = self.page_title(self.page_from, &ot_xform);
                }
                let oc_xform = if cfg!(test) {
                    oc.shifted(-self.page_dir * 18.0 * anim::ease_out_cubic(e / 0.3), 0.0)
                } else {
                    match anim_mode {
                        0 => oc.shifted(-self.page_dir * 48.0 * ease_quart, 0.0),
                        1 => oc.shifted(-self.page_dir * 18.0 * ease_cubic, -16.0 * ease_cubic),
                        _ => oc.shifted(-self.page_dir * 46.0 * ease_cubic, 0.0),
                    }
                };
                let keep_music_from = !cfg!(test)
                    && self.page_from == 0
                    && self.subpage.is_none();
                let music_from = keep_music_from
                    .then(|| crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id()));
                self.render_page(self.page_from, &oc_xform, c, env, &mut Vec::new());
                if let Some(from) = music_from {
                    let to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                    self.panel_keep_ranges.push((from, to));
                }
            }

            let nc = tx_base.faded(new_a);
            let nt = tx_title.faded(new_a);
            let mut title_bounds = if cfg!(test) {
                self.page_title(self.page, &nc)
            } else {
                None
            };
            let nc = if cfg!(test) {
                nc.shifted(self.slide.pos * 0.9, 0.0)
            } else {
                let acc = self.page_accent_color(self.page);
                match anim_mode {
                    0 => {
                        // 0. 平滑滑动 (Smooth Slide)：适度位移 + 渐入渐退，避免在两侧被硬切
                        let dx = self.page_dir * 48.0 * (1.0 - ease_quart);
                        nc.shifted(dx, 0.0)
                    }
                    1 => {
                        // 1. 流光渐显 (React Bits · AnimatedContent)
                        let dy = (1.0 - ease_cubic) * 20.0;
                        let dx = self.page_dir * (1.0 - ease_cubic) * 18.0;
                        let wipe_w = (PW - 72.0) * ease_cubic;
                        let wipe_a = ((1.0 - u_tx) * 140.0) as u8;
                        if wipe_a > 4 {
                            c.fill(
                                (PW - wipe_w) * 0.5,
                                32.0 + dy * 0.4,
                                wipe_w,
                                1.6,
                                0.8,
                                Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), wipe_a),
                            );
                        }
                        nc.shifted(dx, dy)
                    }
                    _ => {
                        // 3. 磁吸回弹：欠阻尼水平磁吸 + 柔和渐入渐退
                        let dx = (self.page_dir * 54.0 * (1.0 - ease_magnet)).clamp(-54.0, 54.0);
                        let dy = (-env_m * omega.sin() * 2.2).clamp(-2.5, 3.0);
                        nc.shifted(dx, dy)
                    }
                }
            };
            let nc = if e < 0.10 { nc.ghost() } else { nc };
            let nc = if !cfg!(test) && self.top_tab_drawer_open { nc.ghost() } else { nc };
            let nc = if drawer_dim < 0.99 { nc.faded(drawer_dim) } else { nc };
            if !cfg!(test) {
                let nt_dx = self.page_dir * 16.0 * (1.0 - ease_cubic);
                title_bounds = self.page_title(self.page, &nt.shifted(nt_dx, 0.0));
            }
            let keep_music_body = !cfg!(test)
                && self.page == 0
                && self.subpage.is_none();
            let music_from = keep_music_body
                .then(|| crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id()));
            self.render_page(self.page, &nc, c, env, cmds);
            if let Some(from) = music_from {
                let to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                self.panel_keep_ranges.push((from, to));
            }
            title_bounds
        } else {
            let title_bounds = self.page_title(self.page, c);
            let page_card = if !cfg!(test) && self.top_tab_drawer_open {
                c.ghost()
            } else {
                c.clone()
            };
            let page_card = if drawer_dim < 0.99 {
                page_card.faded(drawer_dim)
            } else {
                page_card
            };
            let keep_music_body = !cfg!(test)
                && self.page == 0
                && self.subpage.is_none();
            let music_from = keep_music_body
                .then(|| crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id()));
            self.render_page(self.page, &page_card, c, env, cmds);
            if let Some(from) = music_from {
                let to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                self.panel_keep_ranges.push((from, to));
            }
            title_bounds
        };
        let nav_card = if !cfg!(test) && self.top_tab_drawer_open {
            c.ghost()
        } else {
            c.clone()
        };
        self.nav(&nav_card);
        if self.page==0 && c.live && !self.top_tab_drawer_open && !self.auralsle_music_island_active() {
            let vc = if cfg!(test) { c.clone() } else { c.shifted(0.0, 14.0) };
            self.draw_music_volume(&vc, cmds);
        }
        if (!cfg!(test) || self.runtime_mail_island_active())
            && crate::auralsle_ai_status::config::get().expanded_top_drawer
        {
            self.draw_top_tab_drawer_and_trigger(c, active_title_bounds);
        }
    }


    #[cfg(feature="sdk-js")]
    pub(crate) fn status_values_blocked(&self, env: &Env) -> bool {
        #[cfg(all(windows, feature="sdk-material"))]
        if self.material_capture_forced { return true; }
        let exclude = self.settings.exclude_from_capture || self.capture_exclusion_request == Some(true);
        crate::plugin_status_ui::sensitive_values_blocked(exclude, env)
    }

    pub(crate) fn render_page(&mut self, page: usize, c: &Card, header: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        #[cfg(not(feature="sdk-js"))]
        let _ = header;
        crate::frame_watch::mark_stage(match page {
            0 => "app:render_page_0_music",
            1 => "app:render_page_1_focus",
            2 => "app:render_page_2_water",
            3 => "app:render_page_3_shelf",
            4 => "app:render_page_4_todo",
            5 => "app:render_page_5_mail",
            6 => "app:render_page_6_quota",
            7 => "app:render_page_7_calendar",
            8 => "app:render_page_8_ai",
            9 => "app:render_page_9_widgets",
            10 => "app:render_page_10_weather",
            11 => "app:render_page_11_translate",
            12 => "app:render_page_12_clipboard",
            13 => "app:render_page_13_devices",
            14 => "app:render_page_14_brightness",
            BATTERY_PAGE => "app:render_page_15_battery",
            DAOZAI_HOUSE_PAGE => "app:render_page_16_daozai_house",
            TIME_ISLAND_PAGE => "app:render_page_17_time_island",
            LAN_SHARE_PAGE => "app:render_page_18_lan_share",
            _ => "app:render_page_other",
        });
        #[cfg(all(windows, feature="sdk-js"))]
        if page == self.page && self.codex_live.is_configured()
            && page.checked_sub(BUILTIN_PAGE_COUNT).and_then(|index| self.status_pages.get(index))
                .is_some_and(|(id, _)| id == crate::codex_live_ui::SAMPLE_ID && self.plugins.codex_live_granted(id))
        {
            let visible = self.open && !env.fullscreen_hidden && !env.screen_locked;
            if visible {
                self.codex_panel.heading(c, self.codex_live.pending().len());
            }
            if self.codex_panel.opened {
                let show_details = visible && !self.status_values_blocked(env);
                let response = self.codex_panel.draw(c, &mut self.codex_live, show_details);
                if c.live {
                    self.plugin_form_focused = response.focused;
                    if response.request_focus { cmds.push(Cmd::Focus); }
                    self.plugin_canvas_frame = Some((page, crate::plugin_status_ui::InteractionResponse {
                        canvas_scroll: response.scroll_area,
                        ..Default::default()
                    }));
                }
                return;
            }
        }
        #[cfg(feature="sdk-js")]
        if let Some((id, _)) = page.checked_sub(BUILTIN_PAGE_COUNT).and_then(|index| self.status_pages.get(index)) {
            let backdrop = crate::plugin_status_ui::StatusBackdrop {
                palette: self.island_palette(),
                island: self.island_overlay_fill(),
            };
            let hide_sensitive = !self.open || self.status_values_blocked(env);
            let block_actions = !self.open || crate::plugin_status_ui::plugin_actions_blocked(env);
            let visible = self.open && !env.fullscreen_hidden && !env.screen_locked;
            if !visible && c.live { self.plugins.clear_island_prompts(); }
            let mut page_card = if visible { c.clone() } else { c.ghost() };
            // 标题卡停在原地，切页内容平移时也不能侵入两侧的翻页热区。
            let mut clip = page_card.painter.clip_rect();
            clip.min.x = clip.min.x.max(header.pos(STATUS_BODY_MARGIN, 0.0).x);
            clip.max.x = clip.max.x.min(header.pos(PW - STATUS_BODY_MARGIN, 0.0).x);
            page_card.painter.set_clip_rect(clip);
            let prompt_pending = self.plugins.island_prompt_pending();
            let interaction = self.plugins.draw_status_controls(&page_card, id, backdrop, hide_sensitive, block_actions, env.interaction_interval);
            if prompt_pending {
                if c.live { self.plugin_form_focused = false; }
                return;
            }
            #[cfg(windows)]
            if let Some((label, url, time)) = self.plugins.source_attribution(id) {
                let top = self.plugins.status_height(id, self.plugin_page_has_native_dots());
                crate::plugin_status_ui::draw_attribution(&page_card, id, top, label, url, time);
            }
            #[cfg(windows)]
            if self.plugins.file_drop_spec(id).is_some() {
                let mut top = self.plugins.status_height(id, self.plugin_page_has_native_dots());
                if self.plugins.source_attribution(id).is_some() { top += crate::plugin_status_ui::ATTRIBUTION_HEIGHT; }
                let hovering = self.active_file_drop(env) == Some(id.as_str())
                    && env.cursor.is_some_and(|cursor| c.painter.clip_rect().contains(cursor))
                    && c.ui.input(|input| !input.raw.hovered_files.is_empty());
                let nav_space = if self.page_shortcuts_enabled() { PAGE_SHORTCUT_ROW_H + 24.0 } else { 31.0 };
                let footer = c.to_local(c.painter.clip_rect().max).y - nav_space;
                self.plugin_file_drop.draw(&page_card, &self.plugins, id, (top - 4.0).min(footer), hovering);
            }
            if c.live {
                self.plugin_form_focused = interaction.focused;
                if interaction.gained_focus { cmds.push(Cmd::Focus); }
                self.plugin_canvas_frame = Some((page, interaction));
            }
            return;
        }
        let c_body = if (cfg!(test) && !self.runtime_mail_island_active()) || matches!(page, 0 | 9 | 13 | BATTERY_PAGE | DAOZAI_HOUSE_PAGE | TIME_ISLAND_PAGE) {
            c.clone()
        } else if matches!(page, 1 | 2) {
            c.shifted(0.0, 14.0)
        } else {
            c.shifted(0.0, 22.0)
        };
        let c = &c_body;
        #[cfg(feature="sdk-js")]
        if page == 4 && crate::sdk_spike::live_card(c) { return; }
        match page {
            0 => self.page_music(c, env, cmds),
            1 => self.page_focus(c, env),
            2 => self.page_water(c, env),
            3 => self.page_shelf(c, env, cmds),
            4 => {
                self.page_todo(c, env, cmds);
                #[cfg(feature="sdk-js")]
                if self.plugins.card(c) {
                    self.settings_tab = PAGE_SETTINGS_TABS[TODO_PAGE];
                    self.open_settings();
                }
            }
            5 => self.page_mail(c, env, cmds),
            6 => self.page_quota(c),
            8 => crate::auralsle_ai_status::ui::draw_page(c,cmds),  // [ai-status-mod] AI 工作页
            9 => self.page_performance(c),
            10 => if cfg!(test) {
                self.page_weather(c,env,cmds)
            } else {
                self.sync_weather_with_street_state();
                let mode = crate::auralsle_ai_status::config::get().weather_ui_mode;
                if mode == 1 {
                    self.page_weather(c, env, cmds);
                } else if self.weather.solar_open {
                    self.page_weather_solar_overlay(c, env);
                } else {
                    let open_sun = if mode == 0 {
                        crate::auralsle_ai_status::plugins::draw_weather_island_page(c)
                    } else {
                        crate::auralsle_ai_status::plugins::draw_shadcn_weather_island_page(c)
                    };
                    if open_sun {
                        self.weather.solar_open = true;
                        self.weather.solar_at = env.t;
                    }
                }
            },
            11 => crate::translation::draw_island_page(c),
            12 => self.page_clipboard_standalone(c, env, cmds),
            13 => self.page_wireless(c, env),
            14 => self.page_brightness_island(c, env),
            BATTERY_PAGE => {
                let bcfg = crate::auralsle_ai_status::config::get();
                if !cfg!(test) && bcfg.merge_battery_and_wireless {
                    let sw_w = 176.0f32;
                    let sw_h = 21.0f32;
                    let sw_x = (PW - sw_w) * 0.5;
                    let sw_y = 33.0f32;
                    c.fill(sw_x, sw_y, sw_w, sw_h, 10.5, Color32::from_white_alpha(14));
                    c.stroke(sw_x, sw_y, sw_w, sw_h, 10.5, 0.8, Color32::from_white_alpha(24));
                    let dev_cnt = self.wireless_devices.iter().filter(|d| d.connected).count();
                    let tab1_label = if dev_cnt > 0 {
                        format!("无线设备 · {dev_cnt}")
                    } else {
                        "无线设备".to_owned()
                    };
                    let half = sw_w * 0.5;
                    for (idx, lbl) in [(0u8, "笔记本电池".to_owned()), (1u8, tab1_label)] {
                        let tx = sw_x + idx as f32 * half;
                        let active = self.battery_island_tab == idx;
                        let hit = c
                            .hit(tx, sw_y, half, sw_h, ("battery-merge-tab", idx))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if active {
                            c.fill(tx + 2.0, sw_y + 2.0, half - 4.0, sw_h - 4.0, 8.5, Color32::from_white_alpha(34));
                            c.stroke(tx + 2.0, sw_y + 2.0, half - 4.0, sw_h - 4.0, 8.5, 0.7, Color32::from_white_alpha(48));
                        } else if hit.hovered() {
                            c.fill(tx + 2.0, sw_y + 2.0, half - 4.0, sw_h - 4.0, 8.5, Color32::from_white_alpha(16));
                        }
                        c.centered_text(
                            tx + half * 0.5,
                            sw_y + sw_h * 0.5,
                            &lbl,
                            9.6,
                            if active { W::Semibold } else { W::Regular },
                            if active { theme::WHITE } else { theme::DIM },
                            H::Center,
                        );
                        if hit.clicked() {
                            self.battery_island_tab = idx;
                        }
                    }
                    if self.battery_island_tab == 1 {
                        self.page_wireless(&c.shifted(0.0, 22.0), env);
                    } else {
                        crate::notebook_battery::draw_island_page(&c.shifted(0.0, 22.0), env, &bcfg);
                    }
                } else {
                    crate::notebook_battery::draw_island_page(c, env, &bcfg);
                }
            }
            CALENDAR_PAGE => self.page_calendar(c,env),
            DAOZAI_HOUSE_PAGE => self.page_daozai_house(c),
            TIME_ISLAND_PAGE => self.page_time_island(c, c, env, cmds),
            LAN_SHARE_PAGE => crate::lan_share::ui::draw_lan_share_page(self, c, env, cmds),
            _ => self.page_settings(c),
        }
    }

    pub(crate) fn page_daozai_house(&mut self, c: &Card) {
        let mcfg = crate::auralsle_ai_status::config::get();
        let active_prop = self.pet_prop();
        let mood = crate::pet_interact::PetMood::from_stats(
            mcfg.mascot_today_interactions,
            mcfg.mascot_affinity,
        );
        let level = (mcfg.mascot_affinity / 50) + 1;
        let level_pct = ((mcfg.mascot_affinity % 50) as f32 / 50.0).clamp(0.0, 1.0);
        let acc = Color32::from_rgb(125, 211, 252);

        // 左侧岛仔大舞台（避让左右翻页箭头 x=12..34 / 385..407，展示当前真实身体形态 + 实时小道具，点击可摸摸头）
        let sx = 38.0_f32;
        let sy = 40.0_f32;
        let sw = 126.0_f32;
        let sh = 114.0_f32;
        c.fill(sx, sy, sw, sh, 14.0, Color32::from_rgba_unmultiplied(15, 23, 42, 165));
        c.stroke(sx, sy, sw, sh, 14.0, 0.9, Color32::from_white_alpha(26));
        let stage_hit = c
            .hit(sx, sy, sw, sh, "daozai-house-stage")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let pet_cx = sx + sw * 0.5;
        let pet_cy = sy + sh * 0.43;
        let weather_outfit = self.pet_weather_outfit();
        let pet_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        crate::auralsle_ai_status::aora_face::draw_daozai_showcase_ex(
            c,
            pet_cx,
            pet_cy,
            31.0,
            self.t,
            self.pet_interact.forced_sleep,
            active_prop,
            weather_outfit,
        );
        self.panel_keep_ranges.push((pet_from, crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id())));
        let prop_lbl = crate::locale::tx(active_prop.label());
        let pw = (prop_lbl.chars().count() as f32 * 8.0 + 16.0).clamp(54.0, 112.0);
        c.fill(pet_cx - pw * 0.5, sy + sh - 21.0, pw, 16.0, 8.0, Color32::from_white_alpha(18));
        c.centered_text(pet_cx, sy + sh - 13.0, &prop_lbl, 8.8, theme::W::Semibold, Color32::from_rgb(253, 224, 71), paint::H::Center);

        // 右侧养成状态 / 快捷工具双分页（右缘 381.0，留出右侧翻页箭头间距）
        let rx = 174.0_f32;
        let rw = 207.0_f32;
        let tab_id = egui::Id::new("daozai_house_island_tab");
        let mut house_tab = c.ui.ctx().data(|d| d.get_temp::<u8>(tab_id).unwrap_or(0));

        // 顶部标题 + 右上角「陪伴 | 工具」双胶囊切换
        let header = if house_tab == 0 {
            format!("Lv.{level} · {}", crate::locale::tx(mood.label()))
        } else {
            crate::locale::tx("快捷实用工具")
        };
        c.text(rx, sy + 12.5, &header, 11.2, theme::W::Semibold, acc, paint::H::Left);
        let seg_w = 78.0_f32;
        let seg_h = 17.5_f32;
        let seg_x = rx + rw - seg_w;
        let seg_y = sy + 0.5;
        c.fill(seg_x, seg_y, seg_w, seg_h, 8.75, Color32::from_white_alpha(18));
        c.stroke(seg_x, seg_y, seg_w, seg_h, 8.75, 0.65, Color32::from_white_alpha(28));
        for (ti, tlbl) in [(0u8, "陪伴"), (1u8, "工具")] {
            let tx0 = seg_x + 1.5 + ti as f32 * ((seg_w - 3.0) * 0.5);
            let tw0 = (seg_w - 3.0) * 0.5;
            let active = house_tab == ti;
            let tr = c
                .hit(tx0, seg_y + 1.5, tw0, seg_h - 3.0, ("daozai-house-tab", ti))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if active {
                c.fill(tx0, seg_y + 1.5, tw0, seg_h - 3.0, 7.25, Color32::from_rgba_unmultiplied(10, 132, 255, 215));
            } else {
                let (th, _) = c.hover_t(&tr);
                if th > 0.02 {
                    c.fill(tx0, seg_y + 1.5, tw0, seg_h - 3.0, 7.25, Color32::from_white_alpha((th * 26.0) as u8));
                }
            }
            c.centered_text(
                tx0 + tw0 * 0.5,
                seg_y + seg_h * 0.5,
                &crate::locale::tx(tlbl),
                8.4,
                theme::W::Semibold,
                if active { theme::WHITE } else { Color32::from_white_alpha(190) },
                paint::H::Center,
            );
            if tr.clicked() {
                house_tab = ti;
                c.ui.ctx().data_mut(|d| d.insert_temp(tab_id, ti));
            }
        }

        let mut clicked_act: Option<u8> = if stage_hit.clicked() { Some(0) } else { None };
        if house_tab == 0 {
            // 亲密度进度条 + 陪伴天数
            let bar_y = sy + 22.0;
            c.fill(rx, bar_y, rw, 7.0, 3.5, Color32::from_white_alpha(22));
            let fill_w = (rw * level_pct).max(if level_pct > 0.0 { 7.0 } else { 0.0 });
            if fill_w > 0.0 {
                c.fill(rx, bar_y, fill_w, 7.0, 3.5, acc);
            }
            let aff_txt = format!("{}: {} / {}", crate::locale::tx("累计亲密度"), mcfg.mascot_affinity, level * 50);
            c.text(rx, bar_y + 18.0, &aff_txt, 8.6, theme::W::Regular, Color32::from_white_alpha(175), paint::H::Left);
            let days_txt = format!("{} {}", mcfg.mascot_companion_days.max(1), crate::locale::tx("天"));
            c.text(rx + rw, bar_y + 18.0, &days_txt, 8.6, theme::W::Semibold, theme::GRAY, paint::H::Right);

            // 实时状态提示条（已取消文字气泡提醒）
            let bub_y = sy + 44.0;
            let bub_h = 22.0;
            c.fill(rx, bub_y, rw, bub_h, 8.0, Color32::from_white_alpha(14));
            c.stroke(rx, bub_y, rw, bub_h, 8.0, 0.7, Color32::from_white_alpha(22));
            let bub_text = crate::locale::tx("点点我，或者选个小动作一起玩~");
            c.centered_text(rx + 8.0, bub_y + bub_h * 0.5, &bub_text, 9.0, theme::W::Regular, theme::WHITE, paint::H::Left);

            // 2x3 快捷互动按钮网格：摸摸头 / 一键投喂 / 夸夸 / 哄睡·叫醒 / 抽签 / 换表情
            let sleep_lbl = if self.pet_interact.forced_sleep { "叫醒" } else { "哄睡" };
            let actions: [(u8, &str); 6] = [
                (0, "摸摸头"),
                (4, "一键投喂"),
                (1, "夸夸"),
                (2, sleep_lbl),
                (3, "抽签"),
                (5, "换表情"),
            ];
            let gap_x = 6.0_f32;
            let gap_y = 6.0_f32;
            let btn_w = (rw - gap_x * 2.0) / 3.0;
            let btn_h = 21.0_f32;
            let grid_y = sy + 72.0;
            for (i, (act_id, label)) in actions.into_iter().enumerate() {
                let col = (i % 3) as f32;
                let row = (i / 3) as f32;
                let bx = rx + col * (btn_w + gap_x);
                let by = grid_y + row * (btn_h + gap_y);
                let resp = c
                    .hit(bx, by, btn_w, btn_h, ("daozai-house-btn", act_id))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, bp) = c.hover_t(&resp);
                let bc = c.scaled(bx + btn_w * 0.5, by + btn_h * 0.5, 1.0 - bp * 0.05);
                bc.fill(bx, by, btn_w, btn_h, 8.0, Color32::from_white_alpha((18.0 + bh * 24.0) as u8));
                bc.stroke(bx, by, btn_w, btn_h, 8.0, 0.7, Color32::from_rgba_unmultiplied(125, 211, 252, (40.0 + bh * 90.0) as u8));
                bc.centered_text(bx + btn_w * 0.5, by + btn_h * 0.5, &crate::locale::tx(label), 9.2, theme::W::Semibold, theme::WHITE, paint::H::Center);
                if resp.clicked() {
                    clicked_act = Some(act_id);
                }
            }
        } else {
            // 「工具」子页：一键场景模式 + 咖啡因防息屏 + 4 项桌面快捷工具
            let cur_scene = crate::pet_utils::active_scene_preset();
            let cur_caf = crate::pet_utils::caffeine_mode();
            let gap4 = 4.0_f32;
            let pw4 = (rw - gap4 * 3.0) / 4.0;

            // Row 1: 场景模式 (常规 / 演示 / 专注 / 深夜)
            let r1_y = sy + 22.0;
            let r1_h = 20.0_f32;
            for (i, (preset, lbl)) in [
                (crate::pet_utils::ScenePreset::Normal, "常规"),
                (crate::pet_utils::ScenePreset::Present, "演示"),
                (crate::pet_utils::ScenePreset::Focus, "专注"),
                (crate::pet_utils::ScenePreset::Night, "深夜"),
            ]
            .into_iter()
            .enumerate()
            {
                let bx = rx + i as f32 * (pw4 + gap4);
                let active = cur_scene == preset;
                let resp = c
                    .hit(bx, r1_y, pw4, r1_h, ("daozai-house-scene", i))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, bp) = c.hover_t(&resp);
                let bc = c.scaled(bx + pw4 * 0.5, r1_y + r1_h * 0.5, 1.0 - bp * 0.05);
                let fill = if active {
                    Color32::from_rgba_unmultiplied(10, 132, 255, 215)
                } else {
                    Color32::from_white_alpha((16.0 + bh * 22.0) as u8)
                };
                bc.fill(bx, r1_y, pw4, r1_h, 7.5, fill);
                bc.stroke(
                    bx,
                    r1_y,
                    pw4,
                    r1_h,
                    7.5,
                    0.7,
                    if active {
                        Color32::from_rgba_unmultiplied(125, 211, 252, 180)
                    } else {
                        Color32::from_white_alpha(26)
                    },
                );
                bc.centered_text(bx + pw4 * 0.5, r1_y + r1_h * 0.5, &crate::locale::tx(lbl), 8.6, theme::W::Semibold, theme::WHITE, paint::H::Center);
                if resp.clicked() {
                    crate::pet_utils::set_scene_preset(preset);
                    self.pet.react(PetState::Happy);
                    self.pet_interact.show_bubble(
                        format!("{}「{}」", crate::locale::tx("已切换场景"), crate::locale::tx(preset.label())),
                        crate::pet_interact::BubbleAction::None,
                        2.6,
                        self.t,
                    );
                }
            }

            // Row 2: 咖啡因防息屏 (不防息 / 30分 / 1小时 / 常亮)
            let r2_y = sy + 46.0;
            let r2_h = 20.0_f32;
            for (i, (mode, lbl)) in [
                (crate::pet_utils::CaffeineMode::Off, "不防息"),
                (crate::pet_utils::CaffeineMode::Min30, "30分"),
                (crate::pet_utils::CaffeineMode::Min60, "1小时"),
                (crate::pet_utils::CaffeineMode::Always, "常亮"),
            ]
            .into_iter()
            .enumerate()
            {
                let bx = rx + i as f32 * (pw4 + gap4);
                let active = cur_caf == mode;
                let resp = c
                    .hit(bx, r2_y, pw4, r2_h, ("daozai-house-caf", i))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, bp) = c.hover_t(&resp);
                let bc = c.scaled(bx + pw4 * 0.5, r2_y + r2_h * 0.5, 1.0 - bp * 0.05);
                let fill = if active && mode != crate::pet_utils::CaffeineMode::Off {
                    Color32::from_rgba_unmultiplied(245, 158, 11, 205)
                } else if active {
                    Color32::from_white_alpha(38)
                } else {
                    Color32::from_white_alpha((16.0 + bh * 22.0) as u8)
                };
                bc.fill(bx, r2_y, pw4, r2_h, 7.5, fill);
                bc.stroke(
                    bx,
                    r2_y,
                    pw4,
                    r2_h,
                    7.5,
                    0.7,
                    if active && mode != crate::pet_utils::CaffeineMode::Off {
                        Color32::from_rgba_unmultiplied(253, 224, 71, 175)
                    } else {
                        Color32::from_white_alpha(26)
                    },
                );
                bc.centered_text(bx + pw4 * 0.5, r2_y + r2_h * 0.5, &crate::locale::tx(lbl), 8.4, theme::W::Semibold, theme::WHITE, paint::H::Center);
                if resp.clicked() {
                    crate::pet_utils::set_caffeine_mode(mode);
                    self.pet_interact.show_bubble(
                        if mode == crate::pet_utils::CaffeineMode::Off {
                            crate::locale::tx("已关闭防息屏")
                        } else {
                            format!("{} · {}", crate::locale::tx("防息屏已开启"), crate::locale::tx(lbl))
                        },
                        crate::pet_interact::BubbleAction::None,
                        2.6,
                        self.t,
                    );
                }
            }

            // Row 3 & 4: 2x2 快捷工具按钮 (静音麦 / 屏幕取色 / 截图 OCR / 换算·更多)
            let mic_muted = crate::audio_privacy::snapshot().mic_muted;
            let picker_on = crate::pet_utils::is_color_picker_active();
            let gap_x = 6.0_f32;
            let gap_y = 6.0_f32;
            let bw2 = (rw - gap_x) * 0.5;
            let bh2 = 21.0_f32;
            let grid_y = sy + 72.0;
            let tool_btns: [(u8, &str, bool, Color32); 4] = [
                (0, if mic_muted { "已静音麦" } else { "静音麦" }, mic_muted, Color32::from_rgba_unmultiplied(239, 68, 68, 200)),
                (1, if picker_on { "取色中…" } else { "屏幕取色" }, picker_on, Color32::from_rgba_unmultiplied(10, 132, 255, 210)),
                (2, "截图 OCR", false, Color32::from_rgba_unmultiplied(10, 132, 255, 210)),
                (3, "换算 / 更多", false, Color32::from_rgba_unmultiplied(10, 132, 255, 210)),
            ];
            for (i, (tid, lbl, hl, hl_col)) in tool_btns.into_iter().enumerate() {
                let col = (i % 2) as f32;
                let row = (i / 2) as f32;
                let bx = rx + col * (bw2 + gap_x);
                let by = grid_y + row * (bh2 + gap_y);
                let resp = c
                    .hit(bx, by, bw2, bh2, ("daozai-house-tool", tid))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, bp) = c.hover_t(&resp);
                let bc = c.scaled(bx + bw2 * 0.5, by + bh2 * 0.5, 1.0 - bp * 0.05);
                bc.fill(bx, by, bw2, bh2, 8.0, if hl { hl_col } else { Color32::from_white_alpha((18.0 + bh * 24.0) as u8) });
                bc.stroke(bx, by, bw2, bh2, 8.0, 0.7, Color32::from_rgba_unmultiplied(125, 211, 252, (40.0 + bh * 90.0) as u8));
                bc.centered_text(bx + bw2 * 0.5, by + bh2 * 0.5, &crate::locale::tx(lbl), 9.0, theme::W::Semibold, theme::WHITE, paint::H::Center);
                if resp.clicked() {
                    match tid {
                        0 => {
                            let m = crate::audio_privacy::toggle_mic_mute();
                            self.pet_interact.show_bubble(
                                crate::locale::tx(if m { "麦克风已静音" } else { "麦克风已恢复" }),
                                crate::pet_interact::BubbleAction::None,
                                2.6,
                                self.t,
                            );
                        }
                        1 => {
                            crate::pet_utils::start_color_picker();
                            self.open = false;
                            self.forced_open_until = 0.0;
                            self.pet_interact.show_bubble(
                                crate::locale::tx("屏幕取色中：左键吸取颜色，Esc 取消"),
                                crate::pet_interact::BubbleAction::None,
                                3.5,
                                self.t,
                            );
                        }
                        2 => {
                            crate::pet_utils::run_clipboard_image_action(0);
                            self.pet_interact.show_bubble(
                                crate::locale::tx("正在识别剪贴板截图文字…"),
                                crate::pet_interact::BubbleAction::None,
                                3.0,
                                self.t,
                            );
                        }
                        _ => {
                            crate::onboarding::open_daozai_house_tab(c.ui.ctx(), 0);
                        }
                    }
                }
            }
        }

        if let Some(act) = clicked_act {
            match act {
                0 => {
                    self.pet.react(PetState::Happy);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                    self.pet_interact.record_interaction(2);
                    self.pet_interact.show_bubble(crate::locale::tx("嘿嘿，被摸头好开心~"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
                }
                1 => {
                    self.pet_interact.forced_sleep = false;
                    self.pet.react(PetState::Happy);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                    self.pet_interact.record_interaction(3);
                    let reply = crate::pet_interact::PetInteractState::praise_reply(self.t);
                    self.pet_interact.show_bubble(crate::locale::tx(reply), crate::pet_interact::BubbleAction::None, 4.0, self.t);
                }
                2 => {
                    self.pet_interact.forced_sleep = !self.pet_interact.forced_sleep;
                    if self.pet_interact.forced_sleep {
                        self.pet_interact.show_bubble(crate::locale::tx("晚安，我去打个盹 zZ"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
                    } else {
                        self.pet.react(PetState::Waking);
                        self.pet_interact.show_bubble(crate::locale::tx("精神满满醒来啦！"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
                    }
                }
                3 => {
                    self.pet_interact.forced_sleep = false;
                    self.pet.react(PetState::Curious);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Peek);
                    self.pet_interact.record_interaction(2);
                    let f = crate::pet_interact::PetInteractState::draw_fortune(self.t);
                    self.pet_interact.show_bubble(crate::locale::tx(f), crate::pet_interact::BubbleAction::None, 4.8, self.t);
                }
                4 => {
                    self.pet_interact.forced_sleep = false;
                    self.pet.react(PetState::Satisfied);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Heart);
                    self.pet_interact.record_interaction(3);
                    self.pet_interact.feed_celebrate_until = self.t + 1.4;
                    self.pet_interact.show_bubble(crate::locale::tx("真好吃！能量满满~"), crate::pet_interact::BubbleAction::None, 3.6, self.t);
                }
                5 => {
                    self.pet_interact.forced_sleep = false;
                    let idx = (self.pet_interact.poke_count as usize) % crate::pet_expressions::Expression::ALL.len();
                    self.pet_interact.poke_count = self.pet_interact.poke_count.wrapping_add(1);
                    let expr = crate::pet_expressions::Expression::ALL[idx];
                    self.pet.expressions.play(expr);
                    self.pet_interact.record_interaction(1);
                    self.pet_interact.show_bubble(crate::locale::tx("换个新表情给你看~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                }
                _ => {}
            }
        }
        c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }

    pub(crate) fn page_brightness_island(&mut self, c: &Card, env: &Env) {
        let cfg = crate::auralsle_ai_status::config::get();
        let mod_on = cfg.mod_display_brightness_enabled;
        let devs = if mod_on {
            crate::monitors::snapshot()
        } else {
            Vec::new()
        };
        let amber = Color32::from_rgb(251, 191, 36);

        let ctrl_cnt = devs.iter().filter(|m| m.controllable()).count();
        // 统一次顶栏 (y = 11..30)：右侧按钮按译文宽度自适应，左侧状态胶囊填满余量
        let ref_lbl = if mod_on { "刷新" } else { "开启" };
        let set_lbl = "设置";
        let set_w = (c.text_w(set_lbl, 8.2, W::Semibold) + 14.0).clamp(34.0, 62.0);
        let ref_w = (c.text_w(ref_lbl, 8.2, W::Semibold) + 14.0).clamp(34.0, 62.0);
        let set_x = 382.0 - set_w;
        let ref_x = set_x - 4.0 - ref_w;
        let pre_w = 29.0_f32;
        let pre_gap = 3.0_f32;
        let pre_total = pre_w * 4.0 + pre_gap * 3.0;
        let pre_start_x = (ref_x - 5.0 - pre_total).max(132.0);
        let status_w = (pre_start_x - 5.0 - 38.0).max(88.0);

        c.fill(38.0, 11.0, status_w, 19.0, 7.0, Color32::from_white_alpha(12));
        c.circle(47.5, 20.5, 2.4, if !devs.is_empty() { amber } else { Color32::from_gray(145) });
        let status_txt = if !mod_on {
            "显示模块已停用".to_owned()
        } else if devs.is_empty() {
            "未检测到显示设备".to_owned()
        } else if ctrl_cnt == devs.len() {
            format!("{} 块屏幕可调", devs.len())
        } else {
            format!("{} 台设备 · {} 台可调", devs.len(), ctrl_cnt)
        };
        let status_fit = c.fit(&status_txt, 8.2, W::Semibold, (status_w - 20.0).max(40.0));
        c.text(54.0, 23.8, &status_fit, 8.2, W::Semibold, Color32::from_gray(205), H::Left);

        let _ = env;
        let ptr_in_island = c.live && c.ui.rect_contains_pointer(c.rect(0.0, 0.0, PW, self.h.pos));

        // 快捷亮度预设：25% / 50% / 80% / 100%
        let mut px = pre_start_x;
        for pct in [25u32, 50, 80, 100] {
            let lbl = format!("{pct}%");
            let id = format!("br-pre-{pct}");
            let (pr, pb) = paint::capsule(c, px, 11.0, pre_w, 19.0, &id, theme::BTN, theme::BTN_HOVER);
            pb.text(
                px + pre_w * 0.5,
                23.6,
                &lbl,
                8.0,
                W::Semibold,
                if ctrl_cnt > 0 { theme::WHITE } else { theme::GRAY },
                H::Center,
            );
            if pr.clicked() && mod_on && ctrl_cnt > 0 {
                for m in &devs {
                    if m.controllable() {
                        let target = m.value_from_percent(pct as f32 / 100.0);
                        crate::monitors::set_vcp(m.slot, m.brightness_vcp, target as u16);
                    }
                }
            }
            px += pre_w + pre_gap;
        }

        // 刷新 + 设置按钮
        let (rr, rb) = paint::capsule(c, ref_x, 11.0, ref_w, 19.0, "br-refresh", theme::BTN, theme::BTN_HOVER);
        rb.text(ref_x + ref_w * 0.5, 23.6, ref_lbl, 8.2, W::Semibold, theme::WHITE, H::Center);
        if rr.clicked() {
            if mod_on {
                self.displays = crate::display_layout::connected();
                crate::monitors::request_refresh();
            } else {
                self.settings_tab = 21;
                self.open_settings();
            }
        }
        let (sr, sb) = paint::capsule(c, set_x, 11.0, set_w, 19.0, "br-settings", theme::BTN, theme::BTN_HOVER);
        sb.text(set_x + set_w * 0.5, 23.6, set_lbl, 8.2, W::Semibold, theme::WHITE, H::Center);
        if sr.clicked() {
            self.settings_tab = 20;
            self.open_settings();
        }

        if !mod_on || devs.is_empty() {
            c.fill(38.0, 38.0, 344.0, 86.0, 12.0, Color32::from_white_alpha(12));
            c.stroke(38.0, 38.0, 344.0, 86.0, 12.0, 0.85, Color32::from_white_alpha(24));
            let ix = 64.0_f32;
            let iy = 72.0_f32;
            c.circle(ix, iy, 14.0, Color32::from_rgba_unmultiplied(251, 191, 36, 26));
            c.circle(ix, iy, 4.6, amber);
            for k in 0..8 {
                let a = (k as f32) * std::f32::consts::FRAC_PI_4;
                c.painter.line_segment(
                    [
                        c.pos(ix + 7.2 * a.cos(), iy + 7.2 * a.sin()),
                        c.pos(ix + 10.2 * a.cos(), iy + 10.2 * a.sin()),
                    ],
                    egui::Stroke::new(1.4 * c.s, amber),
                );
            }
            if !mod_on {
                c.text(88.0, 62.0, "显示器与蓝牙外设模块已停用", 11.2, W::Bold, theme::WHITE, H::Left);
                c.text(88.0, 78.0, "已停止 DDC/CI 与内置背光轮询，节省系统资源", 8.6, W::Regular, theme::GRAY, H::Left);
                let (br, bb) = paint::capsule(
                    c,
                    88.0,
                    92.0,
                    120.0,
                    22.0,
                    "br-enable-mod",
                    Color32::from_rgba_unmultiplied(251, 191, 36, 48),
                    Color32::from_rgba_unmultiplied(251, 191, 36, 78),
                );
                bb.text(148.0, 106.2, "前往功能模块开启", 8.8, W::Semibold, amber, H::Center);
                if br.clicked() {
                    self.settings_tab = 21;
                    self.open_settings();
                }
            } else {
                c.text(88.0, 60.0, "未检测到支持调节亮度的显示器", 11.2, W::Bold, theme::WHITE, H::Left);
                let hint = crate::monitors::note()
                    .unwrap_or_else(|| "请确认外接显示器已在 OSD 中开启 DDC/CI，或检查笔记本背光驱动".to_owned());
                let fit_hint = c.fit(&hint, 8.6, W::Regular, 280.0);
                c.text(88.0, 77.0, &fit_hint, 8.6, W::Regular, theme::GRAY, H::Left);
                let (b1, bb1) = paint::capsule(c, 88.0, 92.0, 94.0, 22.0, "br-reprobe", theme::BTN, theme::BTN_HOVER);
                bb1.text(135.0, 106.2, "重新检测屏幕", 8.8, W::Semibold, theme::WHITE, H::Center);
                if b1.clicked() {
                    self.displays = crate::display_layout::connected();
                    crate::monitors::request_refresh();
                }
                let (b2, bb2) = paint::capsule(c, 190.0, 92.0, 94.0, 22.0, "br-open-set", theme::BTN, theme::BTN_HOVER);
                bb2.text(237.0, 106.2, "显示器设置", 8.8, W::Semibold, theme::WHITE, H::Center);
                if b2.clicked() {
                    self.settings_tab = 20;
                    self.open_settings();
                }
            }
            return;
        }

        // 自适应长度：1 个设备为短岛（不滚动）；2 个设备为长岛完整双卡；3 个及以上为长岛连续滚动
        let max_scroll = devs.len().saturating_sub(2) as f32;
        let wheel_id = egui::Id::new("br_scroll_target_v2");
        let mut target_sc = if max_scroll > 0.0 {
            c.ui.ctx().data(|d| d.get_temp::<f32>(wheel_id)).unwrap_or(self.brightness_scroll).clamp(0.0, max_scroll)
        } else {
            0.0
        };
        if max_scroll > 0.0 && ptr_in_island {
            let wheel_y = c.ui.ctx().input(|i| i.raw_scroll_delta.y);
            if wheel_y.abs() > 0.1 {
                target_sc = (target_sc - wheel_y / 72.0).clamp(0.0, max_scroll);
                c.ui.ctx().data_mut(|d| d.insert_temp(wheel_id, target_sc));
                c.ui.ctx().request_repaint();
            }
        }
        if max_scroll <= 0.0 {
            self.brightness_scroll = 0.0;
            c.ui.ctx().data_mut(|d| d.insert_temp(wheel_id, 0.0f32));
        } else {
            let k = (1.0 - (-18.0 * self.dt.max(0.004)).exp()).clamp(0.08, 1.0);
            self.brightness_scroll = (self.brightness_scroll + (target_sc - self.brightness_scroll) * k).clamp(0.0, max_scroll);
            if (target_sc - self.brightness_scroll).abs() > 0.002 {
                c.ui.ctx().request_repaint();
            } else {
                self.brightness_scroll = target_sc;
            }
        }

        let left_x = 38.0_f32;
        let has_scroll = devs.len() >= 3;
        let card_w = if has_scroll { 336.0_f32 } else { 344.0_f32 };
        let card_h = 84.0_f32;
        let gap_y = 10.0_f32;
        let step_h = card_h + gap_y;
        let viewport_top = 38.0_f32;
        let viewport_h = if devs.len() <= 1 { 88.0 } else { 194.0 };
        let active_slot_id = egui::Id::new("br_active_monitor_slot");
        let mut active_slot = if self.open {
            c.ui.ctx().data(|d| d.get_temp::<Option<usize>>(active_slot_id)).unwrap_or(None)
        } else {
            None
        };
        let (wheel_y, key_step, primary_clicked, ptr_pos) = c.ui.ctx().input(|i| {
            let wy = if ptr_in_island { i.raw_scroll_delta.y } else { 0.0 };
            let ks: i32 = if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                5
            } else if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                -5
            } else {
                0
            };
            (wy, ks, i.pointer.primary_clicked(), i.pointer.interact_pos())
        });
        let list_c = c.clipped(left_x - 2.0, viewport_top, card_w + 4.0, viewport_h);

        for (idx, m) in devs.iter().enumerate() {
            let y = 40.0 + (idx as f32 - self.brightness_scroll) * step_h;
            if y + card_h < viewport_top - 4.0 || y > viewport_top + viewport_h + 4.0 {
                continue;
            }
            let top_a = if y < viewport_top { ((y - (viewport_top - 26.0)) / 26.0).clamp(0.0, 1.0) } else { 1.0 };
            let bot_a = if y + card_h > viewport_top + viewport_h {
                ((viewport_top + viewport_h + 26.0 - (y + card_h)) / 26.0).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let rc = list_c.faded((top_a * bot_a).clamp(0.15, 1.0));
            let p = m.percent().clamp(0.0, 1.0);
            let pct_i = (p * 100.0).round() as i32;

            let card_rect = rc.rect(left_x, y, card_w, card_h);
            if primary_clicked && ptr_pos.is_some_and(|pt| card_rect.contains(pt)) {
                active_slot = Some(m.slot);
                c.ui.ctx().data_mut(|d| d.insert_temp(active_slot_id, active_slot));
            }
            let is_selected = active_slot == Some(m.slot);
            rc.fill(left_x, y, card_w, card_h, 11.0, Color32::from_white_alpha(if is_selected { 20 } else { 14 }));
            rc.stroke(
                left_x,
                y,
                card_w,
                card_h,
                11.0,
                if is_selected { 1.2 } else { 0.85 },
                if is_selected { Color32::from_rgba_unmultiplied(251, 191, 36, 165) } else { Color32::from_white_alpha(26) },
            );

            // 左侧太阳图标底座
            rc.fill(left_x + 12.0, y + 11.0, 28.0, 28.0, 8.0, Color32::from_rgba_unmultiplied(251, 191, 36, 36));
            let scx = left_x + 26.0;
            let scy = y + 25.0;
            rc.circle(scx, scy, 4.0, amber);
            for k in 0..8 {
                let a = (k as f32) * std::f32::consts::FRAC_PI_4;
                rc.painter.line_segment(
                    [
                        rc.pos(scx + 6.2 * a.cos(), scy + 6.2 * a.sin()),
                        rc.pos(scx + 8.6 * a.cos(), scy + 8.6 * a.sin()),
                    ],
                    egui::Stroke::new(1.3 * rc.s, amber),
                );
            }

            // 显示器名 + 协议/量程信息 + 大字百分比
            let name_fit = rc.fit(&m.label, 11.2, W::Bold, 204.0);
            rc.text(left_x + 48.0, y + 22.5, &name_fit, 11.2, W::Bold, theme::WHITE, H::Left);
            let sub = if !m.controllable() {
                if m.resolution.is_empty() {
                    "仅显示 · 未开启或不支持 DDC/CI".to_owned()
                } else {
                    format!("{} · 未开启 DDC/CI", m.resolution)
                }
            } else if m.slot == crate::monitors::INTERNAL_PANEL_SLOT {
                if m.resolution.is_empty() {
                    "内置屏幕 · LCD / WMI".to_owned()
                } else {
                    format!("内置屏幕 · LCD / WMI · {}", m.resolution)
                }
            } else if let Some(inp) = m.input {
                format!("DDC/CI · {} · 量程 {}-{}", crate::monitors::input_source_name(inp), m.min, m.max)
            } else {
                format!("DDC/CI · 亮度区间 {}-{}", m.min, m.max)
            };
            let sub_fit = rc.fit(&sub, 8.6, W::Regular, 204.0);
            rc.text(left_x + 48.0, y + 36.5, &sub_fit, 8.6, W::Regular, theme::GRAY, H::Left);
            let right_lbl = if m.controllable() {
                format!("{pct_i}%")
            } else {
                "只读".to_owned()
            };
            rc.text(
                left_x + card_w - 12.0,
                y + 30.0,
                &right_lbl,
                if m.controllable() { 15.5 } else { 11.5 },
                W::Bold,
                if m.controllable() { Color32::from_rgb(253, 224, 71) } else { theme::GRAY },
                H::Right,
            );

            // -5% / 滑条 / +5%
            let ctrl_y = y + 52.0;
            if !m.controllable() {
                rc.fill(left_x + 12.0, ctrl_y, card_w - 24.0, 20.0, 7.0, Color32::from_white_alpha(10));
                rc.text(
                    left_x + card_w * 0.5,
                    ctrl_y + 13.0,
                    "外接显示器请在 OSD 中打开 DDC/CI 后点上方「刷新」",
                    8.3,
                    W::Regular,
                    theme::GRAY,
                    H::Center,
                );
                continue;
            }
            let minus_id = format!("br-minus-{}", m.slot);
            let (mr, mb) = paint::capsule(&rc, left_x + 12.0, ctrl_y, 32.0, 20.0, &minus_id, theme::BTN, theme::BTN_HOVER);
            mb.text(left_x + 28.0, ctrl_y + 13.0, "-5%", 8.4, W::Semibold, theme::WHITE, H::Center);
            if mr.clicked() {
                let next_p = (pct_i - 5).clamp(0, 100) as f32 / 100.0;
                crate::monitors::set_vcp(m.slot, m.brightness_vcp, m.value_from_percent(next_p) as u16);
            }

            let bar_x = left_x + 52.0;
            let bar_w = card_w - 104.0;
            let bar_y = ctrl_y + 7.0;
            rc.fill(bar_x, bar_y, bar_w, 6.0, 3.0, Color32::from_white_alpha(28));
            if p > 0.01 {
                let fill_w = (bar_w * p).clamp(6.0, bar_w);
                rc.hgrad(
                    bar_x,
                    bar_y,
                    fill_w,
                    6.0,
                    3.0,
                    Color32::from_rgb(245, 158, 11),
                    Color32::from_rgb(253, 224, 71),
                );
            }

            let sr = rc.hit_drag(bar_x - 4.0, bar_y - 9.0, bar_w + 8.0, 24.0, ("br-slide", m.slot));
            let knob_x = bar_x + (bar_w * p).clamp(0.0, bar_w);
            let interacting = sr.hovered() || sr.dragged();
            if interacting {
                rc.circle(knob_x, bar_y + 3.0, 9.0, Color32::from_rgba_unmultiplied(251, 191, 36, 56));
            }
            rc.circle(knob_x, bar_y + 3.0, 6.0, theme::WHITE);
            rc.circle(knob_x, bar_y + 3.0, 3.0, Color32::from_rgb(245, 158, 11));

            if sr.clicked() || sr.dragged() {
                active_slot = Some(m.slot);
                c.ui.ctx().data_mut(|d| d.insert_temp(active_slot_id, active_slot));
                if let Some(pos) = sr.interact_pointer_pos() {
                    let tr = rc.rect(bar_x, bar_y, bar_w, 6.0);
                    let np = ((pos.x - tr.left()) / tr.width().max(1.0)).clamp(0.0, 1.0);
                    let target = m.value_from_percent(np);
                    crate::monitors::set_vcp(m.slot, m.brightness_vcp, target as u16);
                }
            }

            let plus_id = format!("br-plus-{}", m.slot);
            let (pr, pb) = paint::capsule(
                &rc,
                left_x + card_w - 44.0,
                ctrl_y,
                32.0,
                20.0,
                &plus_id,
                theme::BTN,
                theme::BTN_HOVER,
            );
            pb.text(left_x + card_w - 28.0, ctrl_y + 13.0, "+5%", 8.4, W::Semibold, theme::WHITE, H::Center);
            if pr.clicked() {
                let next_p = (pct_i + 5).clamp(0, 100) as f32 / 100.0;
                crate::monitors::set_vcp(m.slot, m.brightness_vcp, m.value_from_percent(next_p) as u16);
            }

            if is_selected {
                let mut step = key_step;
                if step == 0 && wheel_y.abs() > 0.1 && (!has_scroll || rc.ui.rect_contains_pointer(card_rect)) {
                    step = if wheel_y > 0.0 { 5 } else { -5 };
                }
                if step != 0 {
                    let next_p = (pct_i + step).clamp(0, 100) as f32 / 100.0;
                    crate::monitors::set_vcp(m.slot, m.brightness_vcp, m.value_from_percent(next_p) as u16);
                }
            }
        }

        if has_scroll {
            let track_x = left_x + card_w + 4.0;
            let track_y = viewport_top + 4.0;
            let track_h = viewport_h - 8.0;
            let frac_vis = (2.0 / devs.len() as f32).clamp(0.18, 0.85);
            let thumb_h = (track_h * frac_vis).max(20.0);
            let scroll_ratio = (self.brightness_scroll / max_scroll.max(0.01)).clamp(0.0, 1.0);
            let thumb_y = track_y + (track_h - thumb_h) * scroll_ratio;
            c.fill(track_x, track_y, 3.5, track_h, 1.75, Color32::from_white_alpha(18));
            c.fill(track_x, thumb_y, 3.5, thumb_h, 1.75, Color32::from_rgba_unmultiplied(251, 191, 36, 175));

            let first_i = (self.brightness_scroll.round() as usize).min(devs.len().saturating_sub(2));
            let ind = format!("滚轮浏览 · {}-{}/{}", first_i + 1, (first_i + 2).min(devs.len()), devs.len());
            c.text(left_x + card_w, 226.0, &ind, 8.0, W::Semibold, theme::GRAY, H::Right);
        }
    }


    /// 独立展开态「设备岛」页面 (`Page 13` · 移植自 MoFeng2223/BrimDeck 四合一无线外设电量中心)：
    /// 集中展示无线鼠标、键盘、耳机、手柄四类外设的实时电量、协议标签（Bluetooth / 2.4GHz）与低电变色提醒。
    #[allow(dead_code)]
    pub(crate) fn page_devices_island(&mut self, c: &Card, env: &Env) {
        use crate::bt::DeviceKind;
        let devs = self.island_devices(env);
        let low_cnt = devs.iter().filter(|d| d.battery.is_some_and(|b| b <= 20)).count();

        // 统一次顶栏 (y = 12..31)：左端外设协议状态条 + 右端在线数量徽章与演示数据按钮同行对齐
        c.fill(38.0, 11.0, 184.0, 19.0, 7.0, Color32::from_white_alpha(12));
        c.circle(47.5, 20.5, 2.4, Color32::from_rgb(56, 189, 248));
        c.text(54.0, 23.8, "Bluetooth & 2.4GHz 实时电量中心", 8.2, W::Semibold, Color32::from_gray(205), H::Left);

        let badge_txt = if low_cnt > 0 {
            format!("⚠ {low_cnt} 台低电")
        } else {
            format!("{} 台在线", devs.len())
        };
        let badge_col = if low_cnt > 0 {
            Color32::from_rgb(248, 113, 113)
        } else {
            Color32::from_rgb(52, 211, 153)
        };
        let bw = c.text_w(&badge_txt, 8.8, W::Bold) + 14.0;
        let bx = 316.0 - bw;
        c.fill(bx, 11.0, bw, 19.0, 9.5, badge_col.gamma_multiply(0.18));
        c.stroke(bx, 11.0, bw, 19.0, 9.5, 0.85, badge_col.gamma_multiply(0.65));
        c.text(bx + bw * 0.5, 23.6, &badge_txt, 8.8, W::Bold, badge_col, H::Center);

        let (demo_r, demo_b) = paint::capsule(c, 322.0, 11.0, 58.0, 19.0, "dev-island-demo", theme::BTN, theme::BTN_HOVER);
        demo_b.text(351.0, 23.6, "演示数据", 8.5, W::Semibold, theme::WHITE, H::Center);
        if demo_r.clicked() {
            crate::bt::toggle_demo_peripherals();
        }

        let find_kind = |pred: fn(DeviceKind) -> bool| -> Option<&crate::bt::Device> {
            devs.iter().find(|d| pred(d.kind))
        };
        let slots: [(&str, &str, DeviceKind, Option<&crate::bt::Device>); 4] = [
            ("无线鼠标", "2.4GHz / BT", DeviceKind::Mouse, find_kind(|k| k == DeviceKind::Mouse)),
            ("无线键盘", "2.4GHz / BT", DeviceKind::Keyboard, find_kind(|k| k == DeviceKind::Keyboard)),
            (
                "无线耳机",
                "Bluetooth",
                DeviceKind::Headphones,
                find_kind(|k| matches!(k, DeviceKind::Earbuds | DeviceKind::Headphones | DeviceKind::Bone | DeviceKind::Speaker)),
            ),
            ("无线手柄", "2.4GHz / BT", DeviceKind::Gamepad, find_kind(|k| k == DeviceKind::Gamepad || k == DeviceKind::Other)),
        ];

        let left_x = 38.0_f32;
        let top_y = 37.0_f32;
        let gap_x = 10.0_f32;
        let gap_y = 9.0_f32;
        let card_w = (PW - left_x * 2.0 - gap_x) * 0.5;
        let card_h = 84.0_f32;

        for (idx, (slot_title, default_bus, kind_fb, dev_opt)) in slots.iter().enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let x = left_x + col as f32 * (card_w + gap_x);
            let y = top_y + row as f32 * (card_h + gap_y);

            let level = dev_opt.and_then(|d| d.battery);
            let is_low = level.is_some_and(|b| b <= 20);
            let is_warn = level.is_some_and(|b| b > 20 && b <= 35);
            let status_col = match level {
                Some(b) if b <= 20 => Color32::from_rgb(248, 113, 113),
                Some(b) if b <= 35 => Color32::from_rgb(251, 191, 36),
                Some(_) => Color32::from_rgb(52, 211, 153),
                None if dev_opt.is_some() => Color32::from_rgb(56, 189, 248),
                None => Color32::from_gray(115),
            };
            let bg = if is_low {
                Color32::from_rgba_unmultiplied(239, 68, 68, 34)
            } else if is_warn {
                Color32::from_rgba_unmultiplied(245, 158, 11, 24)
            } else {
                Color32::from_white_alpha(14)
            };
            let rim = if is_low {
                Color32::from_rgba_unmultiplied(248, 113, 113, 165)
            } else {
                Color32::from_white_alpha(26)
            };
            c.fill(x, y, card_w, card_h, 11.0, bg);
            c.stroke(x, y, card_w, card_h, 11.0, if is_low { 1.2 } else { 0.85 }, rim);

            // 左侧圆角图标底座
            c.fill(x + 11.0, y + 11.0, 30.0, 30.0, 8.5, status_col.gamma_multiply(0.18));
            let icon_k = dev_opt.map(|d| d.kind).unwrap_or(*kind_fb);
            crate::extras::device_icon_line(c, icon_k, x + 17.0, y + 17.0, 18.0, status_col);

            // 设备名与协议副标题
            let dev_name = dev_opt.map(|d| d.name.as_str()).unwrap_or(*slot_title);
            let fit_name = c.fit(dev_name, 11.2, W::Bold, card_w - 94.0);
            c.text(x + 48.0, y + 23.5, &fit_name, 11.2, W::Bold, if dev_opt.is_some() { theme::WHITE } else { theme::GRAY }, H::Left);

            let bus_txt = match dev_opt {
                Some(d) if d.id.starts_with("VOLTIDE_") => "Voltide 2.4GHz",
                Some(_) => "Bluetooth",
                None => *default_bus,
            };
            let state_sub = if is_low {
                "低电量告警"
            } else if dev_opt.is_some() {
                bus_txt
            } else {
                "未连接"
            };
            c.text(x + 48.0, y + 37.5, state_sub, 8.8, W::Regular, if is_low { status_col } else { theme::GRAY }, H::Left);

            // 右上大字电量百分比
            let pct_txt = match level {
                Some(b) => format!("{b}%"),
                None if dev_opt.is_some() => "在线".to_owned(),
                None => "--".to_owned(),
            };
            c.text(x + card_w - 11.0, y + 29.0, &pct_txt, 14.5, W::Bold, status_col, H::Right);

            // 底部电量进度条与分段刻度
            let bar_x = x + 11.0;
            let bar_y = y + card_h - 19.0;
            let bar_w = card_w - 22.0;
            c.fill(bar_x, bar_y, bar_w, 6.0, 3.0, Color32::from_white_alpha(20));
            if let Some(b) = level {
                let ratio = (b as f32 / 100.0).clamp(0.05, 1.0);
                c.fill(bar_x, bar_y, bar_w * ratio, 6.0, 3.0, status_col);
            }
        }
    }

}
