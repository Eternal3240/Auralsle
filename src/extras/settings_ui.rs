use super::*;

impl App {
    fn settings_group_visible(&self, start: usize, end: usize) -> bool {
        (start..=end).any(|tab| {
            settings_tab_module(tab)
                .is_none_or(|page| !self.settings.hidden_settings_pages.get(page).copied().unwrap_or(false))
        })
    }

    #[cfg(feature="sdk-js")]
    fn apply_settings_navigation(&mut self, ctx: &egui::Context, route: crate::sdk_spike::local::SettingsNavigation) {
        use crate::sdk_spike::local::SettingsNavigation;
        match route {
            SettingsNavigation::Tab(tab) => {
                self.settings_tab = tab;
                self.settings_plugin = None;
                if tab == SETTINGS_TAB_APPEARANCE {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), 1usize));
                } else if tab == SETTINGS_TAB_WIRELESS {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), 1usize));
                }
            }
            SettingsNavigation::Plugin(id) => self.open_plugin_settings(&id),
            SettingsNavigation::OpenStatus(id) => self.show_status_page(&id),
        }
    }

    pub fn settings_ui(&mut self, ctx: &egui::Context, autostart: impl Into<crate::model::AutostartState>) {
        let autostart = autostart.into();
        if !cfg!(test) && matches!(self.settings.skin, crate::model::Skin::Cream | crate::model::Skin::GlassLight) {
            self.settings.skin = crate::model::Skin::Fluid;
        }
        if !self.settings_open{
            crate::opening_splash::arm_for_next_open();
            if self.window_layout().close_if_open() {
                release_support_codes(ctx);
                crate::resources::trim_working_set_async();
            }
            self.weather_source.close();
        }
        crate::frame_watch::mark_stage("settings:enter");
        self.updates.poll(ctx);
        self.updates.dialog_ui(ctx);
        if !self.settings_open{return;}
        crate::frame_watch::mark_stage("settings:upd");
        let id=egui::ViewportId::from_hash_of("auralsle-settings");
        let focus_requested=std::mem::take(&mut self.settings_focus_requested);
        let opening=self.window_layout().open();
        let show_ready = !cfg!(test)
            && !opening
            && ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false)
                    && d.get_temp::<u8>(egui::Id::new("auralsle_settings_warmup_n")).unwrap_or(0) >= 4
            });
        const SETTINGS_DEFAULT_W: f32 = 1024.0;
        const SETTINGS_DEFAULT_H: f32 = 720.0;
        let builder = egui::ViewportBuilder::default()
            .with_title("灵屿 AuraIsle 设置")
            .with_icon(theme::app_icon())
            .with_inner_size([SETTINGS_DEFAULT_W, SETTINGS_DEFAULT_H])
            .with_min_inner_size([SETTINGS_DEFAULT_W, SETTINGS_DEFAULT_H])
            .with_resizable(true)
            .with_decorations(false)
            .with_visible(show_ready)
            .with_active(false)
            .with_window_level(egui::WindowLevel::Normal);
        let island_animating = !cfg!(test) && self.is_fast_transitioning();
        let child_has_events = !cfg!(test)
            && ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_child_vp_has_events"))).unwrap_or(false);
        // [设置页滚动修复] 子视口自己还要不要下一帧：滚动惯性、悬停过渡、切页胶囊都会在上一 pass
        // 请求立即重绘；当前帧的平滑滚动量也算在内（见闭包尾部回写）。
        let child_busy = !cfg!(test)
            && ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_child_busy"))).unwrap_or(false);
        let child_scrolling_active = !cfg!(test)
            && (ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_scrolling"))).unwrap_or(false)
                || combo_active(ctx)
                || settings_sizing_now()
                || ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending"))).unwrap_or(false));
        if !cfg!(test) && !opening && !focus_requested {
            let last_id = egui::Id::new("auralsle_settings_last_paint_t");
            let last_t = ctx.data(|d| d.get_temp::<f64>(last_id)).unwrap_or(0.0);
            let settings_animating = matches!(self.settings_tab, 1 | 12 | 13 | 17);
            let resize_at_id = egui::Id::new("auralsle_settings_resize_at");
            let resize_at = ctx.data(|d| d.get_temp::<f64>(resize_at_id)).unwrap_or(f64::MIN);
            let child_wants_now = ctx.requested_repaint_last_pass_for(&id);
            let child_focused = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_focused")))
                .unwrap_or(false);
            let child_text_focused = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_text_focused")))
                .unwrap_or(false);
            let size_changed = child_wants_now || settings_sizing_now() || (self.t - resize_at) < 0.5;
            if island_animating && !child_has_events && !size_changed && !child_busy && !child_scrolling_active && !(child_focused && child_text_focused) {
                ctx.keep_viewport_alive(id, builder);
                return;
            }
            if !child_scrolling_active && !settings_sizing_now() {
                if let Some(mut wait) = settings_paint_gate(self.t, last_t, child_has_events, size_changed, child_busy, island_animating, settings_animating) {
                    if child_focused && (!island_animating || child_text_focused) {
                        wait = wait.min(if child_text_focused { 0.016 } else { 0.033 });
                    }
                    ctx.keep_viewport_alive(id, builder);
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.clamp(0.001, 0.25)));
                    return;
                }
            }
        }
        if !cfg!(test) && (opening || focus_requested) {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), true);
                if opening {
                    d.insert_temp(egui::Id::new("auralsle_settings_hwnd_ready"), false);
                    d.insert_temp(egui::Id::new("auralsle_round_corners_done"), false);
                    d.remove::<bool>(egui::Id::new("auralsle_round_corners_dark"));
                    d.remove::<(egui::Vec2, f32, bool)>(egui::Id::new("auralsle_round_corners_key"));
                    d.insert_temp(egui::Id::new("auralsle_settings_warmup_n"), 0u8);
                }
            });
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_last_paint_t"), self.t));
        crate::frame_watch::mark_stage("settings:vp_draw");
        ctx.show_viewport_immediate(id, builder, |ctx,_|{
            // [第 10 批 · 滚动实测] 本帧起的计时器：滚动时把「总耗时 / 侧栏 / 正文」写进
            // frame-watch.log，用真实数字定位卡顿，而不是只看 >45ms 的慢帧采样。
            let probe_t0 = std::time::Instant::now();
            // [第 10 批 · 滚动根治] egui 的滚轮平滑是「一帧只吃掉一小块」的衰减序列：
            // 若父级闸门把帧率压到 30fps/idle 档，剩余增量就要等下一次输入才被消费，
            // 表现就是「滚一格跳一下」。这里在滚轮衰减期间每帧都请求立即重绘，
            // 让该序列按显示节拍播完；衰减归零后自动停，不会空转。
            let scrolling_now = if !cfg!(test) {
                let resp_scrolling = drive_responsive_scroll(ctx);
                let raw_or_smooth = ctx.input(|i| {
                    i.raw_scroll_delta != egui::Vec2::ZERO || i.smooth_scroll_delta != egui::Vec2::ZERO
                });
                let pointer_dragging = ctx.input(|i| i.pointer.any_down());
                let sizing = settings_sizing_now();
                let scrolling = resp_scrolling || raw_or_smooth;
                if scrolling || sizing || pointer_dragging {
                    ctx.request_repaint();
                }
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new("auralsle_settings_scrolling"),
                        scrolling || sizing || pointer_dragging,
                    );
                    d.insert_temp(egui::Id::new("auralsle_settings_resizing"), sizing);
                });
                scrolling || pointer_dragging
            } else {
                false
            };
            let is_minimized_now = !cfg!(test)
                && ctx.input(|i| {
                    i.viewport().minimized.unwrap_or(false)
                        || i.viewport().inner_rect.is_some_and(|r| r.width() < 240.0 || r.height() < 120.0)
                });
            if is_minimized_now && !focus_requested {
                return;
            }
            {
                let vp_size_id = egui::Id::new("auralsle_settings_child_vp_size");
                let cur_vp = ctx
                    .input(|i| i.viewport().inner_rect.map(|r| r.size()).unwrap_or_else(|| i.screen_rect().size()));
                let focused = ctx.input(|i| i.focused || i.viewport().focused == Some(true));
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_focused"), focused));
                if cur_vp.x >= 500.0 && cur_vp.y >= 300.0 {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_last_valid_vp_w"), cur_vp.x));
                }
                let prev_vp = ctx.data(|d| d.get_temp::<egui::Vec2>(vp_size_id));
                if prev_vp.map_or(true, |s| (s.x - cur_vp.x).abs() > 0.5 || (s.y - cur_vp.y).abs() > 0.5) {
                    ctx.data_mut(|d| {
                        d.insert_temp(vp_size_id, cur_vp);
                        d.insert_temp(egui::Id::new("auralsle_settings_resize_at"), self.t);
                    });
                }
            }
            let restored=opening && self.window_layout().restore(ctx);
            if !restored{self.window_layout().observe(ctx);}
            // [ai-status-mod] 设置主窗口背景、侧栏与卡片配色跟随浅/深色主题。
            let dark = self.settings.settings_theme.dark(crate::settings_theme::system_dark(ctx));
            // [性能优化] 仅在首次初始化、明暗切换或最大化状态变更时执行 Win32/DWM 属性同步，缩放拖拽期间零系统调用
            let is_max_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let dwm_sync_key: u8 = (dark as u8) | ((is_max_now as u8) << 1);
            let prev_dwm_key = ctx.data(|d| d.get_temp::<u8>(egui::Id::new("auralsle_dwm_sync_key")));
            if !settings_sizing_now() && (prev_dwm_key != Some(dwm_sync_key) || !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false))) {
                apply_settings_round_corners(ctx, dark);
                if ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false)) {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_dwm_sync_key"), dwm_sync_key));
                }
            }

            let _legacy_skin = match self.settings.skin {
                crate::model::Skin::Cream => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(38, 32, 26) } else { Color32::from_rgb(252, 244, 232) },
                    bg_side: if dark { Color32::from_rgb(28, 23, 19) } else { Color32::from_rgb(243, 231, 214) },
                    bg_card: if dark { Color32::from_rgb(48, 40, 33) } else { Color32::from_rgb(255, 250, 242) },
                    bg_ctrl: if dark { Color32::from_rgb(66, 56, 46) } else { Color32::from_rgb(236, 221, 202) },
                    border: if dark { Color32::from_rgba_unmultiplied(255, 225, 190, 28) } else { Color32::from_rgba_unmultiplied(165, 118, 72, 36) },
                },
                crate::model::Skin::GlassLight => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(26, 32, 42) } else { Color32::from_rgb(240, 245, 252) },
                    bg_side: if dark { Color32::from_rgb(19, 24, 32) } else { Color32::from_rgb(229, 236, 247) },
                    bg_card: if dark { Color32::from_rgb(36, 44, 58) } else { Color32::WHITE },
                    bg_ctrl: if dark { Color32::from_rgb(52, 62, 78) } else { Color32::from_rgb(222, 230, 242) },
                    border: if dark { Color32::from_rgba_unmultiplied(120, 165, 235, 42) } else { Color32::from_rgba_unmultiplied(100, 135, 190, 36) },
                },
                crate::model::Skin::GlassDark => SettingsSkinTheme {
                    bg_main: if dark { Color32::from_rgb(22, 26, 34) } else { Color32::from_rgb(244, 246, 250) },
                    bg_side: if dark { Color32::from_rgb(15, 18, 25) } else { Color32::from_rgb(234, 237, 244) },
                    bg_card: if dark { Color32::from_rgb(31, 36, 47) } else { Color32::WHITE },
                    bg_ctrl: if dark { Color32::from_rgb(46, 53, 68) } else { Color32::from_rgb(224, 228, 236) },
                    border: if dark { Color32::from_rgba_unmultiplied(185, 210, 255, 28) } else { Color32::from_rgba_unmultiplied(24, 28, 38, 24) },
                },
                crate::model::Skin::LiquidGlass => {
                    let [br, bg, bb] = self.backdrop_rgb;
                    let tint_r = (br * 42.0 + 18.0).clamp(16.0, 56.0) as u8;
                    let tint_g = (bg * 46.0 + 24.0).clamp(20.0, 64.0) as u8;
                    let tint_b = (bb * 54.0 + 34.0).clamp(26.0, 78.0) as u8;
                    SettingsSkinTheme {
                        bg_main: if dark { Color32::from_rgb(tint_r, tint_g, tint_b) } else { Color32::from_rgb(238, 244, 252) },
                        bg_side: if dark { Color32::from_rgb(tint_r.saturating_sub(6), tint_g.saturating_sub(6), tint_b.saturating_sub(7)) } else { Color32::from_rgb(226, 235, 248) },
                        bg_card: if dark { Color32::from_rgb((tint_r + 12).min(88), (tint_g + 14).min(96), (tint_b + 18).min(112)) } else { Color32::WHITE },
                        bg_ctrl: if dark { Color32::from_rgb((tint_r + 24).min(108), (tint_g + 28).min(116), (tint_b + 34).min(132)) } else { Color32::from_rgb(218, 229, 244) },
                        border: if dark { Color32::from_rgba_unmultiplied(185, 232, 255, 56) } else { Color32::from_rgba_unmultiplied(90, 130, 185, 36) },
                    }
                }
                crate::model::Skin::Fluid => {
                    if dark {
                        let fc = self.fluid.compose(0.5, 0.5, 1.0, 1.0, 0.0);
                        let r_m = ((fc.r() as u16 * 38) / 100 + 16).min(82) as u8;
                        let g_m = ((fc.g() as u16 * 38) / 100 + 18).min(84) as u8;
                        let b_m = ((fc.b() as u16 * 38) / 100 + 24).min(96) as u8;
                        SettingsSkinTheme {
                            bg_main: Color32::from_rgb(r_m, g_m, b_m),
                            bg_side: Color32::from_rgb(r_m.saturating_sub(6), g_m.saturating_sub(6), b_m.saturating_sub(7)),
                            bg_card: Color32::from_rgb((r_m + 12).min(104), (g_m + 13).min(108), (b_m + 16).min(118)),
                            bg_ctrl: Color32::from_rgb((r_m + 24).min(124), (g_m + 26).min(128), (b_m + 30).min(138)),
                            border: Color32::from_rgba_unmultiplied(220, 235, 255, 38),
                        }
                    } else {
                        // [修复需求 2 图三 `image_2e5d64.png`]：浅色主题下所有皮肤（含悬浮云）一律使用高对比浅色系底板，杜绝深色底板配黑色文字！
                        SettingsSkinTheme {
                            bg_main: Color32::from_rgb(246, 247, 251),
                            bg_side: Color32::from_rgb(236, 238, 244),
                            bg_card: Color32::WHITE,
                            bg_ctrl: Color32::from_rgb(226, 229, 236),
                            border: Color32::from_rgba_unmultiplied(24, 28, 36, 22),
                        }
                    }
                }
            };
            // [Twinkle Tray 全量替换] 设置窗口不再跟随岛体皮肤：用户要求"完完全全"用 Twinkle
            // 的设置界面，配色直接取 1.17.2 的 Win11 浅/暗两组变量（`vars.b9008e01.css`）。
            let skin_theme = twinkle_settings_skin(dark);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_skin_theme"), skin_theme));

            let original_style=ctx.style();
            let mut style=(*original_style).clone();
            style.visuals=if dark{egui::Visuals::dark()}else{egui::Visuals::light()};
            style.visuals.panel_fill = skin_theme.bg_main;
            style.visuals.window_fill = skin_theme.bg_card;
            style.visuals.window_stroke = egui::Stroke::new(1.0_f32, skin_theme.border);
            let style_accent = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
            let pop_fg = if dark { Color32::WHITE } else { Color32::from_rgb(24, 28, 36) };
            crate::settings_theme::apply_button_style(&mut style, dark);
            style.interaction.selectable_labels = false;
            style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
            style.visuals.hyperlink_color = style_accent;
            style.visuals.selection.stroke = egui::Stroke::new(1.5_f32, style_accent);
            style.visuals.selection.bg_fill = style_accent.gamma_multiply(0.35);
            style.visuals.text_cursor.blink = true;
            style.visuals.text_cursor.stroke = egui::Stroke::new(1.8_f32, pop_fg);
            let text_focused = ctx.wants_keyboard_input() || ctx.memory(|m| m.focused().is_some());
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_text_focused"), text_focused));
            if !cfg!(test) && text_focused {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
            // [修复图八突兀大白条滚动条 (需求 12)]：
            // 关闭 egui 默认使用纯白前景色绘制滚动条 (`foreground_color = false`)，全局统一为 Shadcn <ScrollArea /> 4px 悬浮半透明细胶囊滚动条
            style.spacing.scroll.floating = true;
            style.spacing.scroll.bar_width = 8.0;
            style.spacing.scroll.floating_width = 6.0;
            // [需求 2/4/7 · 滚动条压内容] 悬浮滚动条必须真的占位（排水沟），
            // 否则它会盖在卡片右缘、侧栏选中胶囊右端上（图二/图四/图七红框）。
            style.spacing.scroll.floating_allocated_width = 12.0;
            style.spacing.scroll.bar_inner_margin = 2.0;
            style.spacing.scroll.bar_outer_margin = 4.0;
            style.spacing.scroll.handle_min_length = 44.0;
            style.spacing.scroll.foreground_color = false;
            // [需求 7 · 圆角] 滑块不再复用按钮底色（那是 `--button-border` 级别的亮灰，画出来像一条水泥条），
            // 改成 Twinkle 里那种中灰半透明细胶囊，两端 3px 圆角。
            style.spacing.scroll.handle_color = Some(if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 92)
            } else {
                Color32::from_rgba_unmultiplied(24, 28, 36, 74)
            });
            style.spacing.scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
            style.spacing.scroll.dormant_background_opacity = 0.0;
            style.spacing.scroll.active_background_opacity = 0.0;
            style.spacing.scroll.interact_background_opacity = 0.0;
            style.spacing.scroll.dormant_handle_opacity = 0.55;
            style.spacing.scroll.active_handle_opacity = 0.72;
            style.spacing.scroll.interact_handle_opacity = 0.85;
            let raw_vp_w = ctx
                .input(|i| i.viewport().inner_rect.map(|r| r.width()).unwrap_or_else(|| i.screen_rect().width()));
            let vp_w_hint = if !cfg!(test) && raw_vp_w < 500.0 {
                ctx.data(|d| d.get_temp::<f32>(egui::Id::new("auralsle_last_valid_vp_w"))).unwrap_or(1024.0)
            } else {
                raw_vp_w.max(360.0)
            };
            // [需求 8 · 滚动卡顿根治] 旧版每帧都 clone 整套 Style 再 `ctx.set_style`：Style 版本号一变，
            // egui 会作废全部控件的样式缓存并触发整棵 UI 的重新布局——滚动时这就是稳定的一笔重税。
            // 样式只依赖主题/皮肤/窗口宽度档位，这三者没变就直接复用上一帧那份。
            let style_key = {
                let s = &skin_theme;
                let mut h: u64 = dark as u64;
                for c in [s.bg_main, s.bg_side, s.bg_card, s.bg_ctrl, s.border, style_accent] {
                    let a = c.to_array();
                    for b in a {
                        h = h.wrapping_mul(0x100_0000_01b3).wrapping_add(b as u64);
                    }
                }
                h
            };
            let style_key_id = egui::Id::new("auralsle_settings_style_key");
            let style_key_prev = ctx.data(|d| d.get_temp::<u64>(style_key_id));
            // 兜底：宿主在系统主题切换时会用默认 Style 覆盖本视口，此时即使 key 没变也必须重设。
            let style_drifted = ctx.style().visuals.panel_fill != skin_theme.bg_main
                || ctx.style().spacing.scroll.handle_min_length != 44.0
                || ctx.style().visuals.interact_cursor != Some(egui::CursorIcon::PointingHand)
                || !ctx.style().visuals.text_cursor.blink
                || ctx.style().visuals.text_cursor.stroke != egui::Stroke::new(1.8_f32, pop_fg)
                || ctx.style().visuals.selection.stroke.color != style_accent
                || ctx.style().visuals.widgets.inactive.corner_radius != egui::CornerRadius::same(6);
            if opening || style_drifted || style_key_prev != Some(style_key) {
                ctx.data_mut(|d| d.insert_temp(style_key_id, style_key));
                ctx.set_style(style);
            }
            let theme_cache_id = egui::Id::new("auralsle_last_viewport_dark");
            let prev_dark = ctx.data(|d| d.get_temp::<bool>(theme_cache_id));
            if opening || focus_requested || prev_dark != Some(dark) {
                ctx.data_mut(|d| d.insert_temp(theme_cache_id, dark));
                self.window_layout().apply_theme(ctx, dark);
            }
            if self.settings.settings_theme==crate::settings_theme::SettingsTheme::System {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
            if focus_requested {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), true));
            }
            if !cfg!(test) {
                let root_ctx_ref = ctx;
                let hwnd_ready = root_ctx_ref.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready"))).unwrap_or(false);
                let show_pending = root_ctx_ref.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending"))).unwrap_or(false);
                let warm_id = egui::Id::new("auralsle_settings_warmup_n");
                let warm_n = root_ctx_ref.data(|d| d.get_temp::<u8>(warm_id)).unwrap_or(0).saturating_add(1);
                root_ctx_ref.data_mut(|d| d.insert_temp(warm_id, warm_n));
                if show_pending {
                    if hwnd_ready && warm_n >= 4 {
                        // 首帧深色背景缓冲区 + Win32 去白框/圆角/Subclass 均已就绪后，一次性安全显现窗口，彻底杜绝蓝色/白色原生标题栏闪现（图 8）
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        root_ctx_ref.send_viewport_cmd(egui::ViewportCommand::Focus);
                        bring_settings_window_to_front();
                        root_ctx_ref.data_mut(|d| {
                            d.insert_temp(egui::Id::new("auralsle_settings_show_pending"), false);
                            d.insert_temp(egui::Id::new("auralsle_round_corners_done"), false);
                        });
                    } else {
                        root_ctx_ref.request_repaint();
                    }
                }
            } else if focus_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                crate::onboarding::on_settings_closed(ctx);
                crate::opening_splash::on_settings_closed(ctx);
                self.settings_open = false;
                self.quota_close_connection();
                ctx.request_repaint();
            }
            let before=self.settings.clone();
            if !cfg!(test) {
                if let Some(guide) = self.pending_startup_guide.take() {
                    let tab = crate::onboarding::activate_startup_guide(ctx, guide);
                    self.settings_tab = tab;
                    #[cfg(feature = "sdk-js")]
                    {
                        self.settings_plugin = None;
                    }
                }
                let show_pending = ctx
                    .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending")))
                    .unwrap_or(false);
                if !show_pending {
                    let mcfg_sp = crate::auralsle_ai_status::config::get();
                    crate::opening_splash::trigger_on_open(
                        ctx,
                        mcfg_sp.opening_splash_enabled,
                        mcfg_sp.opening_splash_every_open,
                    );
                }
                if crate::opening_splash::is_opaque_phase(ctx) {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_child_busy"), true));
                    crate::opening_splash::draw_overlay(ctx, dark);
                    return;
                }
            } else {
                self.pending_startup_guide = None;
            }
            // [视口宽度取真值] 立即视口的子 `Context` 里 `screen_rect()` 拿到的是**主岛窗口**的尺寸
            // （实测设置窗口 613 宽时它报上千）：整页于是按主岛宽度排版，右缘被窗口裁掉一半，
            // 这就是"缩小设置窗口后各页排版全塌"的直接成因（本轮图1）。
            // 窗口的真实内框只有 `viewport().inner_rect` 会给，其余一律回落到 screen_rect。
            let vp_w = vp_w_hint;

            // ── [Twinkle Tray 1.17.2 `.window-titlebar`] ──
            // 复刻 `page.4cb0fe87.css`：
            // `.window-titlebar { height: 30px; display: flex; align-items: center; }`
            // `.window-titlebar .appIcon { display: 'none' }`（不显示彩色图标）
            // `.window-titlebar .window-title { font-size: 12px; font-weight: 400; left: 10px; top: 8px; }`
            // 右侧 `.window-controls-container { width: 138px; height: 100%; margin-left: auto; }`（3 个 46×30 窗口按钮：最小化、最大化/还原、关闭）
            egui::TopBottomPanel::top("twinkle-window-titlebar")
                .exact_height(30.0)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(skin_theme.bg_main).inner_margin(egui::Margin::ZERO))
                .show(ctx, |ui| {
                    let bar_rect = ui.max_rect();
                    let title_col = settings_color(ctx, Color32::WHITE, Color32::BLACK);
                    ui.painter().text(
                        egui::pos2(bar_rect.left() + 20.0, bar_rect.center().y + 2.0),
                        egui::Align2::LEFT_CENTER,
                        crate::locale::tx("灵屿 AuraIsle 设置"),
                        egui::FontId::proportional(12.0),
                        title_col,
                    );

                    // 右侧 138px 控制区（3 × 46px）
                    let ctrl_w = 138.0_f32;
                    let btn_w = 46.0_f32;
                    #[cfg(not(windows))]
                    {
                        let drag_rect = egui::Rect::from_min_max(
                            bar_rect.min,
                            egui::pos2((bar_rect.right() - ctrl_w).max(bar_rect.left() + 40.0), bar_rect.bottom()),
                        );
                        let drag_resp = ui.interact(drag_rect, egui::Id::new("tw-titlebar-drag"), egui::Sense::click_and_drag());
                        if drag_resp.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if drag_resp.double_clicked() {
                            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }
                    }

                    let icon_idle = Color32::from_rgb(0x88, 0x88, 0x88); // --titlebar-icon
                    let icon_hover = settings_color(ctx, Color32::WHITE, Color32::BLACK); // --titlebar-icon-hover

                    // 1) Minimize
                    let min_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - ctrl_w, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let min_resp = ui
                        .interact(min_r, egui::Id::new("tw-win-min"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if min_resp.hovered() {
                        ui.painter().rect_filled(min_r, 0.0, Color32::from_rgba_unmultiplied(122, 122, 122, 51));
                    }
                    let c_min = if min_resp.hovered() { icon_hover } else { icon_idle };
                    ui.painter().line_segment(
                        [egui::pos2(min_r.center().x - 5.0, min_r.center().y), egui::pos2(min_r.center().x + 5.0, min_r.center().y)],
                        egui::Stroke::new(1.1_f32, c_min),
                    );
                    if min_resp.clicked() {
                        #[cfg(windows)]
                        if !cfg!(test) {
                            let hwnd_raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Relaxed);
                            if hwnd_raw != 0 {
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        windows::Win32::Foundation::HWND(hwnd_raw as *mut _),
                                        0x0112, // WM_SYSCOMMAND
                                        windows::Win32::Foundation::WPARAM(0xF020), // SC_MINIMIZE
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        #[cfg(not(windows))]
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }

                    // 2) Maximize / Restore
                    let is_max_now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    let max_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - btn_w * 2.0, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let max_resp = ui
                        .interact(max_r, egui::Id::new("tw-win-max"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if max_resp.hovered() {
                        ui.painter().rect_filled(max_r, 0.0, Color32::from_rgba_unmultiplied(122, 122, 122, 51));
                    }
                    let c_max = if max_resp.hovered() { icon_hover } else { icon_idle };
                    if is_max_now {
                        let c = max_r.center();
                        let front = egui::Rect::from_center_size(egui::pos2(c.x - 1.0, c.y + 1.0), egui::vec2(8.0, 8.0));
                        ui.painter().rect_stroke(front, 1.0, egui::Stroke::new(1.1_f32, c_max), egui::StrokeKind::Inside);
                        ui.painter().line_segment([egui::pos2(front.left() + 2.0, front.top() - 2.0), egui::pos2(front.right() + 2.0, front.top() - 2.0)], egui::Stroke::new(1.1_f32, c_max));
                        ui.painter().line_segment([egui::pos2(front.right() + 2.0, front.top() - 2.0), egui::pos2(front.right() + 2.0, front.bottom() - 2.0)], egui::Stroke::new(1.1_f32, c_max));
                    } else {
                        let box_r = egui::Rect::from_center_size(max_r.center(), egui::vec2(9.5, 9.5));
                        ui.painter().rect_stroke(box_r, 1.0, egui::Stroke::new(1.1_f32, c_max), egui::StrokeKind::Inside);
                    }
                    if max_resp.clicked() {
                        #[cfg(windows)]
                        if !cfg!(test) {
                            let hwnd_raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Relaxed);
                            if hwnd_raw != 0 {
                                let sc = if is_max_now { 0xF120usize /* SC_RESTORE */ } else { 0xF030usize /* SC_MAXIMIZE */ };
                                unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        windows::Win32::Foundation::HWND(hwnd_raw as *mut _),
                                        0x0112, // WM_SYSCOMMAND
                                        windows::Win32::Foundation::WPARAM(sc),
                                        windows::Win32::Foundation::LPARAM(0),
                                    );
                                }
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                            }
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                        }
                        #[cfg(not(windows))]
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max_now));
                        ctx.request_repaint();
                    }

                    // 3) Close
                    let cls_r = egui::Rect::from_min_size(egui::pos2(bar_rect.right() - btn_w, bar_rect.top()), egui::vec2(btn_w, 30.0));
                    let cls_resp = ui
                        .interact(cls_r, egui::Id::new("tw-win-close"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if cls_resp.hovered() {
                        // 与最小化/最大化按钮一致，贴齐窗口顶/右边缘填满直角矩形，
                        // 外圆角统一交由 Win11 DWM 原生圆角 (DWMWCP_ROUND / 最大化 DWMWCP_DONOTROUND) 裁切，
                        // 彻底消除硬编码 11px 圆角与 1px 内缩在右上角留出的深色月牙缝隙。
                        let cls_fill_r = egui::Rect::from_min_max(
                            cls_r.min,
                            egui::pos2(cls_r.right() + 1.0, cls_r.bottom()),
                        );
                        ui.painter().rect_filled(
                            cls_fill_r,
                            egui::CornerRadius::ZERO,
                            Color32::from_rgb(232, 17, 35),
                        );
                    }
                    let c_cls = if cls_resp.hovered() { Color32::WHITE } else { icon_idle };
                    let cc = cls_r.center();
                    ui.painter().line_segment([egui::pos2(cc.x - 4.8, cc.y - 4.8), egui::pos2(cc.x + 4.8, cc.y + 4.8)], egui::Stroke::new(1.2_f32, c_cls));
                    ui.painter().line_segment([egui::pos2(cc.x + 4.8, cc.y - 4.8), egui::pos2(cc.x - 4.8, cc.y + 4.8)], egui::Stroke::new(1.2_f32, c_cls));
                    if cls_resp.clicked() {
                        crate::onboarding::on_settings_closed(ctx);
                        crate::opening_splash::dismiss(ctx);
                        self.settings_open = false;
                        self.quota_close_connection();
                        ctx.request_repaint();
                    }
                });

            // ── [Twinkle Tray 1.17.2 `#sidebar`] ──
            // 复刻 `page.4cb0fe87.css`：
            // `body[data-is-win11=true] #sidebar { background: none !important; padding: 45px 0 15px 15px; width: 300px; }`
            // - 无右侧竖分割线，与主页面共享 `--page-background`；
            // - 无内部「岛仔设置」Logo 头，无搜索框，无小分组标签；
            // - 条目 `.item { border-radius: 6px; padding: 8px 10px; margin: 4px 0; }`
            // - 选中竖条 `.item:before { width: 4px; height: 23px; border-radius: 10px; background: var(--system-accent-light2 / dark2); }`
            // - 图标 18px 纯线条单色（按文字颜色着色），标签 `13px~14px`。
            let side_col_id = egui::Id::new("auralsle_sidebar_collapsed");
            let mut side_collapsed = if cfg!(test) {
                false
            } else {
                ctx.data(|d| d.get_temp::<bool>(side_col_id)).unwrap_or(false)
            };
            let collapsed_side_w = 64.0_f32;
            let expanded_side_w = if cfg!(test) {
                180.0
            } else if vp_w >= 820.0 {
                (196.0 + ((vp_w - 1024.0) * 0.04).clamp(0.0, 16.0)).round()
            } else {
                (vp_w * 0.25).clamp(150.0, 196.0)
            };
            // 仅在用户主动点击侧栏折叠按钮（side_collapsed 布尔变化）时做平滑过渡，
            // 杜绝从 Win11 任务栏最小化还原或窗口缩放时因 vp_w 变化触发多余的收起/展开侧栏动画（修复需求 4）
            let collapse_t = if cfg!(test) || opening {
                if side_collapsed { 1.0 } else { 0.0 }
            } else {
                let t = ctx.animate_bool_with_time(egui::Id::new("auralsle_anim_side_collapsed"), side_collapsed, 0.18);
                if t > 0.004 && t < 0.996 {
                    ctx.request_repaint();
                }
                t
            };
            let side_w = crate::anim::lerp(expanded_side_w, collapsed_side_w, collapse_t);
            let text_alpha = if cfg!(test) { 1.0 } else { ((side_w - 115.0) / 85.0).clamp(0.0, 1.0) };
            let is_compact = !cfg!(test) && side_w < 135.0;
            let accent = crate::auralsle_ai_status::plugins::active_accent_color();
            #[cfg(all(windows, feature="sdk-js"))]
            ctx.request_repaint_after(self.plugins.poll_market_listings());
            #[cfg(feature="sdk-js")]
            let plugin_pages: Vec<_> = self.plugins.standalone_settings_pages()
                .map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
            #[cfg(feature="sdk-js")]
            if self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL
                && !plugin_pages.iter().any(|(id, _)| self.settings_plugin.as_ref() == Some(id))
            {
                self.settings_tab = SETTINGS_TAB_PLUGINS;
                self.settings_plugin = None;
            }
            egui::SidePanel::left("settings-sidebar")
                .resizable(false)
                .exact_width(side_w)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(skin_theme.bg_main)
                        .inner_margin(egui::Margin {
                            left: if is_compact { 10 } else { 15 },
                            right: 0,
                            top: 15, // 连同顶部 30px titlebar 合计正好对应 Twinkle 的 padding-top: 45px
                            bottom: 15,
                        }),
                )
                .show(ctx, |ui| {
                    ui.spacing_mut().scroll.floating = true;
                    ui.spacing_mut().scroll.bar_width = 8.0;
                    ui.spacing_mut().scroll.floating_width = 6.0;
                    // [需求 2 · 侧栏选中胶囊被滑块压住] 同样给滚动条留排水沟：
                    // 条目右端停在 `side_w - 12`，侧栏滑块固定在 `[side_w - 10 .. side_w - 4]`。
                    ui.spacing_mut().scroll.floating_allocated_width = 12.0;
                    ui.spacing_mut().scroll.bar_outer_margin = 4.0;
                    ui.spacing_mut().scroll.handle_min_length = 44.0;
                    ui.spacing_mut().scroll.foreground_color = false;
                    ui.spacing_mut().scroll.handle_color = Some(settings_color(ctx, Color32::from_rgba_unmultiplied(255,255,255,92), Color32::from_rgba_unmultiplied(24,28,36,74)));
                    ui.spacing_mut().scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
                    // 顶部行：左侧折叠/展开导航栏按钮（搜索框左缘红框位置） + 右侧设置搜索框
                    let search_id = egui::Id::new("settings-sidebar-search");
                    let mut search_q = ui.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
                    let top_row_w = (ui.available_width() - if is_compact { 10.0 } else { 12.0 }).max(38.0);
                    let (top_row_rect, _) = ui.allocate_exact_size(egui::vec2(top_row_w, 36.0), egui::Sense::hover());
                    let title_col = settings_color(ctx, Color32::WHITE, Color32::BLACK);
                    let mut search_enter = false;
                    if !cfg!(test) {
                        let toggle_rect = if is_compact {
                            egui::Rect::from_center_size(top_row_rect.center(), egui::vec2(top_row_w.min(40.0), 34.0))
                        } else {
                            egui::Rect::from_min_size(top_row_rect.min, egui::vec2(34.0, 34.0))
                        };
                        let t_resp = ui
                            .interact(toggle_rect, egui::Id::new("tw-sidebar-toggle"), egui::Sense::click())
                            .on_hover_text(crate::locale::tx(if side_collapsed { "展开导航栏" } else { "收起导航栏" }));
                        if t_resp.hovered() {
                            let hbg = settings_color(
                                ctx,
                                Color32::from_white_alpha(20),
                                Color32::from_black_alpha(12),
                            );
                            ui.painter().rect_filled(toggle_rect, 6.0, hbg);
                        }
                        let ic_rect = egui::Rect::from_center_size(toggle_rect.center(), egui::vec2(15.5, 11.5));
                        let ic_col = title_col.gamma_multiply(if t_resp.hovered() { 0.98 } else { 0.80 });
                        let p = ui.painter();
                        p.rect_stroke(ic_rect, 2.5, egui::Stroke::new(1.3_f32, ic_col), egui::StrokeKind::Inside);
                        let bar_x = ic_rect.left() + 5.2;
                        p.line_segment(
                            [egui::pos2(bar_x, ic_rect.top() + 1.2), egui::pos2(bar_x, ic_rect.bottom() - 1.2)],
                            egui::Stroke::new(1.2_f32, ic_col),
                        );
                        if !side_collapsed {
                            let pane_rect = egui::Rect::from_min_max(
                                egui::pos2(ic_rect.left() + 2.0, ic_rect.top() + 2.0),
                                egui::pos2(bar_x - 1.2, ic_rect.bottom() - 2.0),
                            );
                            p.rect_filled(pane_rect, 1.0, ic_col);
                        }
                        if t_resp.clicked() {
                            side_collapsed = !side_collapsed;
                            ctx.data_mut(|d| d.insert_temp(side_col_id, side_collapsed));
                            ctx.request_repaint();
                        }
                    }
                    if text_alpha > 0.04 {
                        let search_left = if cfg!(test) { top_row_rect.left() } else { top_row_rect.left() + 34.0 };
                        let search_rect = egui::Rect::from_min_max(
                            egui::pos2(search_left, top_row_rect.top()),
                            top_row_rect.max,
                        );
                        if search_rect.width() > 60.0 {
                            let mut s_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(search_rect)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            s_ui.set_clip_rect(search_rect.expand(4.0).intersect(ui.clip_rect().expand(4.0)));
                            s_ui.set_opacity(text_alpha);
                            search_enter = draw_cirrus_settings_search(
                                &mut s_ui,
                                &skin_theme,
                                accent,
                                dark,
                                &mut search_q,
                            );
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(search_id, search_q.clone()));
                    ui.add_space(4.0);

                    let last_side_tab_id = egui::Id::new("auralsle_sidebar_last_tab");
                    let prev_side_tab = ui.data(|d| d.get_temp::<usize>(last_side_tab_id));
                    let tab_just_changed = prev_side_tab != Some(self.settings_tab);
                    if tab_just_changed {
                        ui.data_mut(|d| d.insert_temp(last_side_tab_id, self.settings_tab));
                    }
                    let reset_side_top = (opening || focus_requested) && (0..=1).contains(&self.settings_tab);
                    let side_scroll_max_h = (ui.available_height() - 48.0).max(120.0);
                    let mut side_scroll = egui::ScrollArea::vertical()
                        .id_salt("settings-sidebar-scroll")
                        .max_height(side_scroll_max_h)
                        .auto_shrink([false, false]);
                    if reset_side_top {
                        side_scroll = side_scroll.vertical_scroll_offset(0.0);
                    }
                    let q_trimmed = search_q.trim().to_lowercase();
                    let mut next_tab_after_scroll = self.settings_tab;
                    #[cfg(feature="sdk-js")]
                    let mut next_plugin_after_scroll = self.settings_plugin.clone();
                    #[cfg(not(feature="sdk-js"))]
                    let mut next_plugin_after_scroll: Option<String> = None;
                    side_scroll.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 2.5;
                        let side_list_top = ui.cursor().top();
                        let side_target_pill = std::cell::Cell::new(None::<(f32, f32, Color32)>);
                        if !is_compact && !q_trimmed.is_empty() {
                            let terms: Vec<&str> = q_trimmed.split_whitespace().collect();
                            let matches: Vec<_> = SETTINGS_SEARCH_ENTRIES
                                .iter()
                                .filter(|(keys, desc, _, _, cat)| {
                                    let first_key = keys.split_whitespace().next().unwrap_or(keys);
                                    let hay = format!(
                                        "{} {} {} {} {} {}",
                                        keys, desc, cat,
                                        crate::locale::translate_text(first_key),
                                        crate::locale::translate_text(desc),
                                        crate::locale::translate_text(cat)
                                    ).to_lowercase();
                                    terms.iter().all(|t| hay.contains(t))
                                })
                                .collect();
                            if matches.is_empty() {
                                ui.add_space(16.0);
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("未找到匹配的设置项"))
                                        .size(12.5)
                                        .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(110))),
                                );
                            } else {
                                if search_enter {
                                    if let Some(&(k0, _, t, sub, _)) = matches.first() {
                                        self.settings_tab = *t;
                                        #[cfg(feature="sdk-js")]
                                        { self.settings_plugin = None; }
                                        match *t {
                                            0 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), sub.unwrap_or(0))),
                                            1 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_music_subtab"), sub.unwrap_or(0))),
                                            13 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), sub.unwrap_or(0))),
                                            14 => ui.data_mut(|d| d.insert_temp(egui::Id::new("shiguang_course_subtab"), sub.unwrap_or(0))),
                                            17 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_mascot_subtab"), sub.unwrap_or(0))),
                                            20 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), sub.unwrap_or(0))),
                                            _ => {}
                                        }
                                        let hit_lbl = k0.split_whitespace().next().unwrap_or(k0).to_owned();
                                        let hit_until = ctx.input(|i| i.time) + 2.6;
                                        ctx.data_mut(|d| {
                                            d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                            d.insert_temp(egui::Id::new("auralsle_search_hit_pill"), (hit_lbl, hit_until));
                                        });
                                        next_tab_after_scroll = *t;
                                        #[cfg(feature="sdk-js")]
                                        { next_plugin_after_scroll = None; }
                                    }
                                }
                                for (keys, desc, tab_idx, sub_opt, cat_lbl) in matches {
                                    let title_disp = keys.split_whitespace().next().unwrap_or(keys);
                                    let row_h = 46.0_f32;
                                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
                                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let is_cur = self.settings_tab == *tab_idx;
                                    let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                                    let fill = if is_cur || resp.hovered() {
                                        hover_fill
                                    } else {
                                        skin_theme.bg_card
                                    };
                                    ui.painter().rect_filled(rect, 6.0, fill);
                                    if is_cur {
                                        side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, accent)));
                                    }
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 15.0),
                                        egui::Align2::LEFT_CENTER,
                                        crate::locale::tx(title_disp),
                                        egui::FontId::proportional(13.0),
                                        settings_color(ctx, Color32::WHITE, Color32::from_rgb(20, 22, 28)),
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 33.0),
                                        egui::Align2::LEFT_CENTER,
                                        crate::locale::tx(&format!("{} · {}", cat_lbl, desc)),
                                        egui::FontId::proportional(10.8),
                                        settings_color(ctx, Color32::from_gray(156), Color32::from_gray(105)),
                                    );
                                    if resp.clicked() {
                                        self.settings_tab = *tab_idx;
                                        #[cfg(feature="sdk-js")]
                                        { self.settings_plugin = None; }
                                        match *tab_idx {
                                            0 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_general_subtab"), sub_opt.unwrap_or(0))),
                                            1 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_music_subtab"), sub_opt.unwrap_or(0))),
                                            13 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), sub_opt.unwrap_or(0))),
                                            14 => ui.data_mut(|d| d.insert_temp(egui::Id::new("shiguang_course_subtab"), sub_opt.unwrap_or(0))),
                                            17 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_mascot_subtab"), sub_opt.unwrap_or(0))),
                                            20 => ui.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), sub_opt.unwrap_or(0))),
                                            _ => {}
                                        }
                                        let hit_until = ctx.input(|i| i.time) + 2.6;
                                        ctx.data_mut(|d| {
                                            d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                            d.insert_temp(egui::Id::new("auralsle_search_hit_pill"), (title_disp.to_owned(), hit_until));
                                        });
                                        next_tab_after_scroll = *tab_idx;
                                        #[cfg(feature="sdk-js")]
                                        { next_plugin_after_scroll = None; }
                                    }
                                }
                            }
                            return;
                        }
                        if let Some(req_sub) = self.pending_sysmon_subtab.take() {
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), req_sub.min(1)));
                        }
                        if let Some(req_dev) = self.pending_dev_subtab.take() {
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), req_dev.min(2)));
                        }
                        if self.settings_tab == SETTINGS_TAB_BATTERY {
                            self.settings_tab = 13;
                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), 1usize));
                        }
                        let mut drawn_groups = std::collections::HashSet::new();
                        let draw_builtin_group = |ui: &mut egui::Ui, name: &str, start: usize, end: usize, drawn: &mut std::collections::HashSet<usize>, cur_tab: &mut usize, cur_plugin: &mut Option<String>| -> Option<egui::Response> {
                            // 通知历史 (16) 已归入「通知、邮箱与日程」子页签；功能模块 (21) 固定在侧栏底部。
                            if start == 15 || start == 16 || start == 21 || !drawn.insert(start) {
                                return None;
                            }
                            if !self.settings_group_visible(start, end) {
                                return None;
                            }
                            if !is_compact && text_alpha > 0.05 {
                                if let Some((sec, _)) = SETTINGS_SECTIONS.iter().find(|(_, first)| *first == name) {
                                    if !sec.is_empty() {
                                        ui.add_space(7.0);
                                        let (h_rect, _) =
                                            ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
                                        ui.painter().text(
                                            egui::pos2(h_rect.left() + 10.0, h_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            crate::locale::translate_text(sec).as_ref(),
                                            egui::FontId::proportional(11.0),
                                            settings_color(ctx, Color32::from_gray(138), Color32::from_gray(112)).gamma_multiply(text_alpha),
                                        );
                                        ui.add_space(1.0);
                                    }
                                }
                            }
                            let selected = if start == 6 {
                                matches!(*cur_tab, 6..=8 | 16)
                            } else {
                                (start..=end).contains(cur_tab)
                            } && cur_plugin.is_none();
                            if selected && (start != end || start == 6) {
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("auralsle_group_last_tab", start)), *cur_tab));
                            }
                            let item_w = if is_compact { (ui.available_width() - 10.0).max(38.0) } else { ui.available_width() };
                            let (rect, mut response) = ui.allocate_exact_size(egui::vec2(item_w, 34.0), egui::Sense::click());
                            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let display_name_tr = crate::locale::translate_text(if start == 13 && !cfg!(test) { "系统性能" } else { name });
                            let display_name = display_name_tr.as_ref();
                            if is_compact {
                                response = response.on_hover_text(display_name);
                            }
                            if selected && (opening || focus_requested || tab_just_changed) && !reset_side_top {
                                ui.scroll_to_rect(rect.expand2(egui::vec2(0.0, 18.0)), None);
                            }
                            if response.clicked() && !selected {
                                let remembered = if start != end || start == 6 {
                                    ui.ctx().data(|d| d.get_temp::<usize>(egui::Id::new(("auralsle_group_last_tab", start))))
                                } else {
                                    None
                                };
                                *cur_tab = remembered
                                    .filter(|&rt| (start == 6 && matches!(rt, 6..=8 | 16)) || (start..=end).contains(&rt))
                                    .unwrap_or(start);
                                *cur_plugin = None;
                            }
                            let guide_active = crate::onboarding::active_guide_tab(ctx)
                                .is_some_and(|gt| (start..=end).contains(&gt));
                            let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                            let pill_col = if dark {
                                crate::paint::mix(accent, Color32::from_rgb(76, 194, 255), 0.72)
                            } else {
                                crate::paint::mix(accent, Color32::BLACK, 0.18)
                            };
                            if selected || response.hovered() {
                                ui.painter().rect_filled(rect, 6.0, hover_fill);
                            } else if guide_active {
                                let base_fill = settings_color(ctx, Color32::from_rgb(0x22, 0x22, 0x22), Color32::from_rgb(0xf1, 0xf3, 0xf9));
                                let pulse = ((ctx.input(|i| i.time) as f32) * 3.2).sin() * 0.5 + 0.5;
                                ui.painter().rect_filled(
                                    rect,
                                    6.0,
                                    crate::paint::mix(base_fill, pill_col, 0.10 + pulse * 0.08),
                                );
                            }
                            if guide_active {
                                let pulse = ((ctx.input(|i| i.time) as f32) * 3.2).sin() * 0.5 + 0.5;
                                ui.painter().rect_stroke(
                                    rect.shrink(0.6),
                                    6.0,
                                    egui::Stroke::new(1.1_f32, pill_col.gamma_multiply(0.55 + pulse * 0.40)),
                                    egui::StrokeKind::Inside,
                                );
                                if !is_compact && text_alpha > 0.4 {
                                    ui.painter().circle_filled(
                                        egui::pos2(rect.right() - 12.0, rect.center().y),
                                        (2.8 + pulse * 1.1) * text_alpha,
                                        pill_col.gamma_multiply((0.65 + pulse * 0.35) * text_alpha),
                                    );
                                }
                                if !cfg!(test) {
                                    ctx.request_repaint_after(std::time::Duration::from_millis(40));
                                }
                            }
                            if selected {
                                side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, pill_col)));
                            }
                            let fluent_glyph = match start {
                                0 => '\u{E713}',
                                20 => '\u{E7F4}',
                                SETTINGS_TAB_BATTERY => '\u{E83F}',
                                13 => '\u{E9E9}',
                                2 => '\u{E823}',
                                14 => '\u{E787}',
                                10 => '\u{E71D}',
                                1 => '\u{E8D6}',
                                4 => '\u{E73A}',
                                6 => '\u{E7E7}',
                                16 => '\u{E81C}',
                                11 => '\u{E9D9}',
                                12 => '\u{E950}',
                                17 => '\u{ED54}',
                                18 => '\u{E753}',
                                19 => '\u{E8C1}',
                                22 => '\u{EA86}',
                                21 => '\u{E74C}',
                                _ => '\u{E895}',
                            };
                            let text_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                            let icon_font = crate::theme::fluent_icon_font(18.0);
                            let has_fluent = {
                                let id = egui::Id::new("auralsle_sidebar_fluent_ok");
                                ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or_else(|| {
                                    let ok = !cfg!(test) && ctx.fonts(|f| f.has_glyph(&icon_font, '\u{E713}'));
                                    ctx.data_mut(|d| d.insert_temp(id, ok));
                                    ok
                                })
                            };
                            let icon_cx = if is_compact { rect.center().x } else { rect.left() + 24.0 };
                            if has_fluent {
                                ui.painter().text(
                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                    egui::Align2::CENTER_CENTER,
                                    fluent_glyph.to_string(),
                                    icon_font,
                                    text_col,
                                );
                            } else {
                                let icon = match start {
                                    0 => egui::include_image!("../../assets/settings-icons/system/general.svg"),
                                    11 => egui::include_image!("../../assets/settings-icons/system/quota.svg"),
                                    12 => egui::include_image!("../auralsle_ai_status/assets/settings-ai-status.svg"),
                                    13 => egui::include_image!("../auralsle_ai_status/assets/settings-plugins.svg"),
                                    14 => egui::include_image!("../auralsle_ai_status/assets/settings-course.svg"),
                                    10 => egui::include_image!("../../assets/settings-icons/system/pages.svg"),
                                    1 => egui::include_image!("../../assets/settings-icons/system/music.svg"),
                                    2 => egui::include_image!("../../assets/settings-icons/system/focus.svg"),
                                    4 => egui::include_image!("../../assets/settings-icons/system/tasks.svg"),
                                    6 => egui::include_image!("../../assets/settings-icons/system/notifications.svg"),
                                    17 => egui::include_image!("../../assets/settings-icons/system/mascot.svg"),
                                    16 => egui::include_image!("../../assets/settings-icons/system/history.svg"),
                                    18 => egui::include_image!("../../assets/settings-icons/system/weather.svg"),
                                    19 => egui::include_image!("../../assets/settings-icons/system/pages.svg"),
                                    20 => egui::include_image!("../auralsle_ai_status/assets/settings-sysmon.svg"),
                                    SETTINGS_TAB_BATTERY => egui::include_image!("../auralsle_ai_status/assets/settings-sysmon.svg"),
                                    22 => egui::include_image!("../../assets/settings-icons/system/shelf.svg"),
                                    21 => egui::include_image!("../../assets/settings-icons/settings-2.svg"),
                                    _ => egui::include_image!("../../assets/settings-icons/system/about.svg"),
                                };
                                #[cfg(feature="sdk-js")]
                                let icon = settings_tab_module(start).and_then(|page| self.plugins.appearance_icon(page, true)).unwrap_or(icon);
                                let icon_bg = egui::Rect::from_center_size(
                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                    egui::vec2(18.0, 18.0),
                                );
                                egui::Image::new(icon).tint(text_col).paint_at(ui, icon_bg);
                            }
                            if text_alpha > 0.02 {
                                let text_x = rect.left() + 48.0;
                                let max_text_w = (rect.right() - 10.0 - text_x).max(24.0);
                                let base_font_sz = 13.5_f32;
                                let raw_w = {
                                    let id = egui::Id::new(("auralsle_side_raw_w", display_name));
                                    ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or_else(|| {
                                        let w = ctx.fonts(|f| {
                                            f.layout_no_wrap(display_name.to_string(), egui::FontId::proportional(base_font_sz), text_col).size().x
                                        });
                                        ctx.data_mut(|d| d.insert_temp(id, w));
                                        w
                                    })
                                };
                                let mut font_sz = base_font_sz;
                                if raw_w > max_text_w {
                                    font_sz = (font_sz * max_text_w / raw_w).clamp(9.4, font_sz);
                                }
                                ui.painter().text(
                                    egui::pos2(text_x, rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    display_name,
                                    egui::FontId::proportional(font_sz),
                                    text_col.gamma_multiply(text_alpha),
                                );
                            }
                            Some(response)
                        };
                        let mut next_tab = self.settings_tab;
                        #[cfg(feature="sdk-js")]
                        let mut next_plugin = self.settings_plugin.clone();
                        #[cfg(not(feature="sdk-js"))]
                        let mut next_plugin: Option<String> = None;
                        for (name, start, end) in SETTINGS_GROUPS {
                            if start == 0 || start == 10 {
                                draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                            }
                        }
                        #[cfg(feature="sdk-js")]
                        let order_plugins: Vec<String> = plugin_pages.iter().map(|(id, _)| id.clone()).collect();
                        #[cfg(not(feature="sdk-js"))]
                        let order_plugins: Vec<String> = Vec::new();
                        let builtin_order = self.settings.page_order;
                        let saved_plugins = self.settings.plugin_page_order.clone();
                        let sidebar_order: Vec<_> = crate::model::ordered_pages(
                            &builtin_order,
                            &saved_plugins,
                            order_plugins.iter().map(String::as_str),
                        )
                        .collect();
                        let find_group = |s: usize| SETTINGS_GROUPS.iter().copied().find(|g| g.1 == s);
                        for (oi, item) in sidebar_order.iter().enumerate() {
                            match *item {
                                crate::model::OrderedPage::Builtin(page) => {
                                    let tab = crate::app::PAGE_SETTINGS_TABS[page];
                                    for (name, start, end) in SETTINGS_GROUPS {
                                        if (start..=end).contains(&tab) || (start == 6 && page == crate::app::MAIL_PAGE) {
                                            draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    }
                                    if page == 4 {
                                        if let Some((n, s, e)) = find_group(17) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    } else if page == 5 {
                                        if let Some((n, s, e)) = find_group(16) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                        if let Some((n, s, e)) = find_group(14) {
                                            draw_builtin_group(ui, n, s, e, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                        }
                                    }
                                    // Flush Weather/Translate/Device before trailing plugins (`slot >= builtin.len()`),
                                    // i.e. when the last built-in page has just been emitted.
                                    let has_later_builtin = sidebar_order[oi + 1..]
                                        .iter()
                                        .any(|p| matches!(p, crate::model::OrderedPage::Builtin(_)));
                                    if !has_later_builtin {
                                        for s in [18usize, 19, 20] {
                                            if let Some((n, st, en)) = find_group(s) {
                                                draw_builtin_group(ui, n, st, en, &mut drawn_groups, &mut next_tab, &mut next_plugin);
                                            }
                                        }
                                    }
                                }
                                crate::model::OrderedPage::Plugin(_pid) => {
                                    #[cfg(feature="sdk-js")]
                                    if let Some((id, name)) = plugin_pages.iter().find(|(id, _)| id == _pid) {
                                        if !self.plugins.status_page_settings_hidden(id) {
                                            let selected = next_tab == SETTINGS_TAB_PLUGIN_DETAIL
                                                && next_plugin.as_ref() == Some(id);
                                            let item_w = if is_compact { (ui.available_width() - 10.0).max(38.0) } else { ui.available_width() };
                                            let (rect, mut response) = ui.allocate_exact_size(egui::vec2(item_w, 38.0), egui::Sense::click());
                                            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                                            if is_compact {
                                                response = response.on_hover_text(name);
                                            } else {
                                                response = response.on_hover_text(name);
                                            }
                                            if selected && (opening || focus_requested || tab_just_changed) && !reset_side_top {
                                                ui.scroll_to_rect(rect.expand2(egui::vec2(0.0, 18.0)), None);
                                            }
                                            if response.clicked() && !selected {
                                                next_tab = SETTINGS_TAB_PLUGIN_DETAIL;
                                                next_plugin = Some(id.clone());
                                            }
                                            let hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                                            if selected || response.hovered() {
                                                ui.painter().rect_filled(rect, 6.0, hover_fill);
                                            }
                                            let pill_col = if dark {
                                                crate::paint::mix(accent, Color32::from_rgb(76, 194, 255), 0.72)
                                            } else {
                                                crate::paint::mix(accent, Color32::BLACK, 0.18)
                                            };
                                            if selected {
                                                side_target_pill.set(Some((rect.left(), rect.center().y - side_list_top, pill_col)));
                                            }
                                            let icon_cx = if is_compact { rect.center().x } else { rect.left() + 24.0 };
                                            let text_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                                            if let Some(nav_icon) = self.plugins.navigation_icon(id) {
                                                let [r, g, b] = nav_icon.background();
                                                let icon_bg = egui::Rect::from_center_size(
                                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                                    egui::vec2(20.0, 20.0),
                                                );
                                                ui.painter().rect_filled(icon_bg, 5.0, Color32::from_rgb(r, g, b));
                                                crate::plugin_canvas_ui::draw_navigation_icon(
                                                    ui.painter(),
                                                    icon_bg,
                                                    nav_icon.commands(),
                                                    Color32::WHITE,
                                                );
                                            } else {
                                                let icon_bg = egui::Rect::from_center_size(
                                                    egui::pos2(icon_cx.round(), rect.center().y.round()),
                                                    egui::vec2(18.0, 18.0),
                                                );
                                                egui::Image::new(egui::include_image!("../../assets/settings-icons/system/pages.svg"))
                                                    .tint(text_col)
                                                    .paint_at(ui, icon_bg);
                                            }
                                            if text_alpha > 0.02 {
                                                let text_x = rect.left() + 48.0;
                                                let max_text_w = (rect.right() - 10.0 - text_x).max(24.0);
                                                ui.painter().text(
                                                    egui::pos2(text_x, rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    name,
                                                    egui::FontId::proportional(13.5),
                                                    text_col.gamma_multiply(text_alpha),
                                                );
                                                let _ = max_text_w;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let mut plugins_tab_resp: Option<egui::Response> = None;
                        for (name, start, end) in SETTINGS_GROUPS {
                            if let Some(resp) = draw_builtin_group(ui, name, start, end, &mut drawn_groups, &mut next_tab, &mut next_plugin) {
                                if start == SETTINGS_TAB_PLUGINS {
                                    plugins_tab_resp = Some(resp);
                                }
                            }
                        }
                        #[cfg(all(windows, feature="sdk-js"))]
                        if let Some(resp) = plugins_tab_resp.as_ref() {
                            if self.plugins.sidebar_market_listings(ui, resp) {
                                next_tab = SETTINGS_TAB_PLUGINS;
                                next_plugin = None;
                            }
                        }
                        if let Some((pill_left, target_rel_y, pill_col)) = side_target_pill.get() {
                            let anim_y = if cfg!(test) {
                                side_list_top + target_rel_y
                            } else {
                                #[derive(Clone, Copy)]
                                struct SideGliderState {
                                    from_rel_y: f32,
                                    to_rel_y: f32,
                                    start_t: f64,
                                }
                                let now_t = ctx.input(|i| i.time);
                                let sid = egui::Id::new("auralsle_win11_sidebar_glider_v2");
                                let (cur_rel_y, animating) = ctx.data_mut(|d| {
                                    let st = d.get_temp_mut_or_insert_with(sid, || SideGliderState {
                                        from_rel_y: target_rel_y,
                                        to_rel_y: target_rel_y,
                                        start_t: now_t - 1.0,
                                    });
                                    const DUR: f64 = 0.45;
                                    let cur_u = ((now_t - st.start_t) / DUR).clamp(0.0, 1.0) as f32;
                                    let cur_e = crate::bencho_ui::glass_glider_bezier(cur_u);
                                    let cur_pos = st.from_rel_y + (st.to_rel_y - st.from_rel_y) * cur_e;
                                    if (st.to_rel_y - target_rel_y).abs() > 0.5 {
                                        st.from_rel_y = cur_pos;
                                        st.to_rel_y = target_rel_y;
                                        st.start_t = now_t;
                                    }
                                    let u = ((now_t - st.start_t) / DUR).clamp(0.0, 1.0) as f32;
                                    let e = crate::bencho_ui::glass_glider_bezier(u);
                                    (st.from_rel_y + (st.to_rel_y - st.from_rel_y) * e, u < 1.0)
                                });
                                if animating {
                                    ctx.request_repaint();
                                }
                                side_list_top + cur_rel_y
                            };
                            let pill_r = egui::Rect::from_center_size(
                                egui::pos2(pill_left + 2.0, anim_y),
                                egui::vec2(4.0, 23.0),
                            );
                            ui.painter().rect_filled(pill_r, 10.0, pill_col);
                        }
                        next_tab_after_scroll = next_tab;
                        #[cfg(feature="sdk-js")]
                        { next_plugin_after_scroll = next_plugin; }
                    });
                    // 底部固定「功能模块」快捷入口（不随长列表滚出可视区）
                    let mod_w = if is_compact { (ui.available_width() - 10.0).max(38.0) } else { (ui.available_width() - 12.0).max(38.0) };
                    ui.add_space(4.0);
                    let (div_r, _) = ui.allocate_exact_size(egui::vec2(mod_w, 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(div_r, 0.0, skin_theme.border.gamma_multiply(0.75));
                    ui.add_space(4.0);
                    let mod_selected = next_tab_after_scroll == 21 && next_plugin_after_scroll.is_none();
                    let (mrect, mut mresp) = ui.allocate_exact_size(egui::vec2(mod_w, 36.0), egui::Sense::click());
                    mresp = mresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let mod_label_tr = crate::locale::translate_text("功能模块");
                    let mod_label = mod_label_tr.as_ref();
                    if is_compact {
                        mresp = mresp.on_hover_text(mod_label);
                    }
                    let mod_hover_fill = settings_color(ctx, Color32::from_rgb(0x43, 0x43, 0x43), Color32::from_rgb(0xe0, 0xe2, 0xe8));
                    let mod_pill_col = if dark {
                        crate::paint::mix(accent, Color32::from_rgb(76, 194, 255), 0.72)
                    } else {
                        crate::paint::mix(accent, Color32::BLACK, 0.18)
                    };
                    if mod_selected || mresp.hovered() {
                        ui.painter().rect_filled(mrect, 6.0, mod_hover_fill);
                    }
                    if mod_selected {
                        ui.painter().rect_filled(
                            egui::Rect::from_center_size(egui::pos2(mrect.left() + 2.0, mrect.center().y), egui::vec2(4.0, 21.0)),
                            10.0,
                            mod_pill_col,
                        );
                    }
                    let m_text_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                    let m_icon_cx = if is_compact { mrect.center().x } else { mrect.left() + 24.0 };
                    let m_icon_font = crate::theme::fluent_icon_font(18.0);
                    let m_has_fluent = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_sidebar_fluent_ok"))).unwrap_or(false);
                    if m_has_fluent {
                        ui.painter().text(
                            egui::pos2(m_icon_cx.round(), mrect.center().y.round()),
                            egui::Align2::CENTER_CENTER,
                            '\u{E74C}'.to_string(),
                            m_icon_font,
                            m_text_col,
                        );
                    } else {
                        let icon_bg = egui::Rect::from_center_size(
                            egui::pos2(m_icon_cx.round(), mrect.center().y.round()),
                            egui::vec2(18.0, 18.0),
                        );
                        egui::Image::new(egui::include_image!("../../assets/settings-icons/settings-2.svg"))
                            .tint(m_text_col)
                            .paint_at(ui, icon_bg);
                    }
                    if text_alpha > 0.02 {
                        ui.painter().text(
                            egui::pos2(mrect.left() + 48.0, mrect.center().y),
                            egui::Align2::LEFT_CENTER,
                            mod_label,
                            egui::FontId::proportional(13.5),
                            m_text_col.gamma_multiply(text_alpha),
                        );
                    }
                    if mresp.clicked() && !mod_selected {
                        next_tab_after_scroll = 21;
                        next_plugin_after_scroll = None;
                    }
                    self.settings_tab = next_tab_after_scroll;
                    #[cfg(feature="sdk-js")]
                    { self.settings_plugin = next_plugin_after_scroll; }
                });
            crate::frame_watch::mark_stage("settings:sidebar");
            let probe_side_ms = probe_t0.elapsed().as_secs_f64() * 1000.0;
            // [Twinkle #page] `padding: 20px`、`background: var(--page-background)`。
            // [需求 6 · 顶边距统一] 四边固定 20/20/20/24，窄窗左右收到 12；所有页共用同一基线，
            // 不再出现页面管理标题比别的页高 20px 的错位（图七）。
            let main_pad_x: i8 = if vp_w < 580.0 { 10 } else { 12 };
            // [需求 2 · 图二左右间距对称]：
            // 侧栏滑块右边沿在 `side_w - 4`，右侧面板左边距 `12`（窄窗 `10`）→ 左侧滑块到卡片距离 = `16px`（窄窗 `14px`）。
            // 右侧面板右边距归 `0`，主滚动条 `bar_outer_margin = 4`、`floating_width = 6` → 主滑块左缘在 `vp_w - 10`；
            // 页面内预留 `right_gutter = 26`（窄窗 `24`）→ 卡片右缘到主滑块左缘同样 = `16px`（窄窗 `14px`），左右完全等距！
            let main_pad_r: i8 = 0;
            egui::CentralPanel::default().frame(egui::Frame::new().fill(skin_theme.bg_main).inner_margin(egui::Margin{ left: main_pad_x, right: main_pad_r, top: 20, bottom: 24 })).show(ctx,|ui|{
                let panel_w = ui.available_width().max(220.0);                ui.set_max_width(panel_w);
                let inner_panel_w = panel_w;
                ui.set_width(inner_panel_w);
                ui.spacing_mut().item_spacing=egui::vec2(8.0,5.0);
                ui.spacing_mut().button_padding=egui::vec2(10.0,6.0);
                ui.spacing_mut().scroll.floating = true;
                ui.spacing_mut().scroll.bar_width = 8.0;
                ui.spacing_mut().scroll.floating_width = 6.0;
                ui.spacing_mut().scroll.floating_allocated_width = 0.0;
                ui.spacing_mut().scroll.bar_outer_margin = 4.0;
                ui.spacing_mut().scroll.handle_min_length = 44.0;
                ui.spacing_mut().scroll.foreground_color = false;
                ui.spacing_mut().scroll.handle_color = Some(settings_color(ctx, Color32::from_rgba_unmultiplied(255,255,255,92), Color32::from_rgba_unmultiplied(24,28,36,74)));
                ui.spacing_mut().scroll.bar_corner_radius = Some(egui::CornerRadius::same(3));
                ui.style_mut().text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.0));
                ui.visuals_mut().override_text_color=Some(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)));
                ui.visuals_mut().extreme_bg_color=settings_color(ctx, Color32::from_rgb(0x23, 0x23, 0x25), Color32::WHITE);
                let pressed=settings_color(ctx,Color32::from_rgb(38,38,43),Color32::from_rgb(196,204,216));
                ui.visuals_mut().widgets.inactive.bg_fill=skin_theme.bg_ctrl;
                ui.visuals_mut().widgets.hovered.bg_fill=settings_color(ctx,Color32::from_rgb(63,63,70),Color32::from_rgb(212,218,228));
                ui.visuals_mut().widgets.active.bg_fill=pressed;
                // 统一按钮：高度 28、圆角 7、内边距 12×5，无描边；默认按钮也套用这套样式。
                ui.spacing_mut().button_padding=egui::vec2(12.0,5.0);
                ui.spacing_mut().interact_size.y=28.0;
                {
                    let fill=skin_theme.bg_ctrl;
                    let hover=settings_color(ctx,Color32::from_rgb(63,63,70),Color32::from_rgb(212,218,228));
                    let widgets=&mut ui.visuals_mut().widgets;
                    for (w,f,exp) in [(&mut widgets.inactive,fill,0.0),(&mut widgets.hovered,hover,0.0),(&mut widgets.active,pressed,-0.8)] {
                        w.corner_radius=egui::CornerRadius::same(7);
                        w.weak_bg_fill=f;
                        w.bg_stroke=egui::Stroke::NONE;
                        w.expansion=exp;
                    }
                }
                ui.visuals_mut().selection.bg_fill=crate::auralsle_ai_status::plugins::active_accent_color();
                ui.visuals_mut().slider_trailing_fill=true;
                ui.spacing_mut().slider_width=(inner_panel_w * 0.34).clamp(130.0, 320.0);
                let titles=["常规","音乐与歌词","专注","饮水","待办","置物","通知","邮箱","日程","关于","页面管理","AI 额度","Agent","系统性能","课程表","功能","通知历史","岛仔","天气","翻译","设备","功能模块","插件","插件详情","笔记本电池"];
                #[cfg(feature="sdk-js")]
                let plugin_pages_main: Vec<_> = self.plugins.standalone_settings_pages()
                    .map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
                #[cfg(feature="sdk-js")]
                let active_plugin = plugin_pages_main.iter().find(|(id, _)| {
                    self.settings_tab == SETTINGS_TAB_PLUGIN_DETAIL && self.settings_plugin.as_ref() == Some(id)
                });
                let active_title = if self.settings_tab == 13 && !cfg!(test) { "系统性能" } else { titles[self.settings_tab.min(titles.len() - 1)] };
                #[cfg(feature="sdk-js")]
                let active_title = active_plugin.map_or(active_title, |(_, name)| name.as_str());
                let _ = titles.len();

                // ── 高性能撤销/恢复栈：仅在标签页切换或按下 Ctrl+Z / Ctrl+Y 时访问静态锁，绝不在每帧克隆 30 份历史快照 ──
                let undo_mtx = UNDO_SLOT.get_or_init(|| std::sync::Mutex::new(PageUndoState::default()));
                let want_undo = ctx.input(|i| i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Z));
                let want_redo = ctx.input(|i| {
                    (i.modifiers.ctrl && i.key_pressed(egui::Key::Y))
                        || (i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::Z))
                });
                if let Ok(mut undo_st) = undo_mtx.lock() {
                    if !undo_st.initialized || undo_st.tab != self.settings_tab {
                        undo_st.tab = self.settings_tab;
                        undo_st.initialized = true;
                        undo_st.undo_stack.clear();
                        undo_st.redo_stack.clear();
                        undo_st.last_committed = Some((self.settings.clone(), crate::auralsle_ai_status::config::get()));
                    } else if want_undo {
                        if let Some(prev_snap) = undo_st.undo_stack.pop() {
                            let cur_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                            undo_st.redo_stack.push(cur_snap);
                            self.settings = prev_snap.0.clone();
                            crate::locale::set(self.settings.language);
                            self.settings.save();
                            let prev_mcfg = prev_snap.1.clone();
                            crate::auralsle_ai_status::config::update(|c| *c = prev_mcfg);
                            undo_st.last_committed = Some(prev_snap);
                        }
                    } else if want_redo {
                        if let Some(next_snap) = undo_st.redo_stack.pop() {
                            let cur_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                            undo_st.undo_stack.push(cur_snap);
                            self.settings = next_snap.0.clone();
                            self.settings.save();
                            let next_mcfg = next_snap.1.clone();
                            crate::auralsle_ai_status::config::update(|c| *c = next_mcfg);
                            undo_st.last_committed = Some(next_snap);
                        }
                    }
                }

                // 切换设置页/子页时直接切换内容，取消切页淡入刷新动画。
                let gen_sub_id = egui::Id::new("auraisle_general_subtab");
                let mut gen_sub_tab = ui.data(|d| d.get_temp::<usize>(gen_sub_id)).unwrap_or(0).min(4);
                let sysmon_sub_id = egui::Id::new("auraisle_sysmon_subtab");
                let mut sysmon_sub_tab = ui.data(|d| d.get_temp::<usize>(sysmon_sub_id)).unwrap_or(0).min(1);
                let music_sub_id = egui::Id::new("auralsle_music_subtab");
                let mut music_sub_tab = ui.data(|d| d.get_temp::<usize>(music_sub_id)).unwrap_or(0).min(2);
                let dev_sub_id = egui::Id::new("auraisle_device_subtab");
                let mut dev_sub_tab = ui.data(|d| d.get_temp::<usize>(dev_sub_id)).unwrap_or(0).min(3);
                let mascot_sub_id = egui::Id::new("auraisle_mascot_subtab");
                let mut mascot_sub_tab = ui.data(|d| d.get_temp::<usize>(mascot_sub_id)).unwrap_or(0).min(2);

                // 固定顶部页面标题与子页签栏于 ScrollArea 之外，确保上下滚动时始终吸顶可随时点击切页
                let sticky_plugin_active = {
                    #[cfg(feature="sdk-js")]
                    { active_plugin.is_some() }
                    #[cfg(not(feature="sdk-js"))]
                    { false }
                };
                let wide_studio = matches!(self.settings_tab, 1 | 13 | 14 | 17 | 22);
                let course_sub_id_hdr = egui::Id::new("shiguang_course_subtab");
                let mut course_sub_tab = ui.data(|d| d.get_temp::<usize>(course_sub_id_hdr)).unwrap_or(0).min(3);
                // 自动保存徽章（检测配置修订号变化）
                let cur_cfg_rev = crate::auralsle_ai_status::config::revision();
                let rev_track_id = egui::Id::new("auralsle_hdr_last_cfg_rev");
                let saved_at_id = egui::Id::new("auralsle_hdr_saved_at_t");
                let now_hdr_t = ctx.input(|i| i.time);
                let prev_rev = ctx.data(|d| d.get_temp::<u64>(rev_track_id));
                if prev_rev != Some(cur_cfg_rev) {
                    ctx.data_mut(|d| {
                        d.insert_temp(rev_track_id, cur_cfg_rev);
                        if prev_rev.is_some() {
                            d.insert_temp(saved_at_id, now_hdr_t);
                        }
                    });
                }
                let saved_at = ctx.data(|d| d.get_temp::<f64>(saved_at_id)).unwrap_or(-100.0);
                let saved_alpha = if now_hdr_t - saved_at < 1.8 {
                    (1.0 - ((now_hdr_t - saved_at) / 1.8) as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if !sticky_plugin_active {
                    let right_gutter_h = if vp_w < 580.0 { 24.0 } else { 26.0 };
                    let avail_hdr_w = (inner_panel_w - right_gutter_h).max(160.0);
                    let content_hdr_w = if wide_studio {
                        if avail_hdr_w > 1060.0 {
                            (1060.0 + (avail_hdr_w - 1060.0) * 0.48).min(1240.0).min(avail_hdr_w)
                        } else {
                            avail_hdr_w
                        }
                    } else {
                        avail_hdr_w.min(880.0)
                    };
                    let side_pad_h = ((avail_hdr_w - content_hdr_w) * 0.5).max(0.0);
                    let hdr_left = ui.cursor().left() + side_pad_h;
                    ui.data_mut(|d| d.insert_temp(egui::Id::new(CANON_PAGE_RIGHT_KEY), hdr_left + content_hdr_w));
                    let hdr_rect = egui::Rect::from_min_size(
                        egui::pos2(hdr_left, ui.cursor().top()),
                        egui::vec2(content_hdr_w, ui.available_height().max(1.0)),
                    );
                    let hdr_used_h = {
                        let mut hdr_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(hdr_rect)
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        hdr_ui.set_width(content_hdr_w);
                        hdr_ui.set_max_width(content_hdr_w);
                        let top_title = if matches!(self.settings_tab, 6..=8 | 16) {
                            "通知、邮箱与日程"
                        } else if self.settings_tab == 20 {
                            "设备"
                        } else if matches!(self.settings_tab, 11 | 12) {
                            "AI"
                        } else {
                            active_title
                        };
                        let hit_pill = ctx
                            .data(|d| d.get_temp::<(String, f64)>(egui::Id::new("auralsle_search_hit_pill")))
                            .filter(|(_, until)| now_hdr_t < *until);
                        hdr_ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx(top_title))
                                    .size(28.0)
                                    .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
                            );
                            #[cfg(feature="sdk-js")]
                            if self.settings_tab == SETTINGS_TAB_PLUGINS {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.plugins.header_tabs(ui));
                            } else {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if saved_alpha > 0.04 {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("✓ 已自动保存"))
                                                .size(11.2)
                                                .color(Color32::from_rgb(52, 211, 153).gamma_multiply(saved_alpha)),
                                        );
                                        if !cfg!(test) {
                                            ctx.request_repaint_after(std::time::Duration::from_millis(80));
                                        }
                                    }
                                    if let Some((lbl, until)) = hit_pill {
                                        let a = ((until - now_hdr_t) / 0.8).clamp(0.0, 1.0) as f32;
                                        egui::Frame::new()
                                            .fill(Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (42.0 * a) as u8))
                                            .stroke(egui::Stroke::new(0.9_f32, accent.gamma_multiply(0.75 * a)))
                                            .corner_radius(10.0)
                                            .inner_margin(egui::Margin::symmetric(9, 3))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("{}：{}", crate::locale::tx("已定位"), crate::locale::tx(&lbl)))
                                                        .size(11.0)
                                                        .color(settings_color(ctx, Color32::WHITE, Color32::BLACK).gamma_multiply(a)),
                                                );
                                            });
                                        if !cfg!(test) {
                                            ctx.request_repaint_after(std::time::Duration::from_millis(80));
                                        }
                                    }
                                });
                            }
                            #[cfg(not(feature="sdk-js"))]
                            {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if saved_alpha > 0.04 {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("✓ 已自动保存"))
                                                .size(11.2)
                                                .color(Color32::from_rgb(52, 211, 153).gamma_multiply(saved_alpha)),
                                        );
                                    }
                                });
                            }
                        });
                        let mut drew_subtabs = false;
                        if matches!(self.settings_tab, 6..=8 | 16) {
                            hdr_ui.add_space(10.0);
                            settings_segmented(
                                &mut hdr_ui,
                                &mut self.settings_tab,
                                &[(6usize, "通知"), (7usize, "邮箱"), (8usize, "日程"), (16usize, "通知历史")],
                                80.0,
                            );
                            drew_subtabs = true;
                        } else if let Some((_, start, end)) = SETTINGS_GROUPS.iter().find(|(_, start, end)| (*start..=*end).contains(&self.settings_tab)) {
                            if start != end {
                                hdr_ui.add_space(10.0);
                                let sub_opts: Vec<(usize, &str)> = (*start..=*end).map(|idx| (idx, titles[idx])).collect();
                                settings_segmented(&mut hdr_ui, &mut self.settings_tab, &sub_opts, 76.0);
                                drew_subtabs = true;
                            }
                        }
                        match self.settings_tab {
                            0 => {
                                hdr_ui.add_space(10.0);
                                let mut gen_tab = gen_sub_tab;
                                settings_segmented(
                                    &mut hdr_ui,
                                    &mut gen_tab,
                                    &[
                                        (0usize, "启动与性能"),
                                        (1usize, "岛体外观"),
                                        (2usize, "显示与停靠"),
                                        (3usize, "时钟与极简"),
                                        (4usize, "故障与备份"),
                                    ],
                                    78.0,
                                );
                                if gen_tab != gen_sub_tab {
                                    gen_sub_tab = gen_tab;
                                    hdr_ui.data_mut(|d| d.insert_temp(gen_sub_id, gen_tab));
                                }
                                drew_subtabs = true;
                            }
                            1 => {
                                hdr_ui.add_space(10.0);
                                let mut m_tab = music_sub_tab;
                                settings_segmented(
                                    &mut hdr_ui,
                                    &mut m_tab,
                                    &[
                                        (0usize, "布局与外观"),
                                        (1usize, "歌词与行为"),
                                        (2usize, "布局编辑器"),
                                    ],
                                    96.0,
                                );
                                if m_tab != music_sub_tab {
                                    music_sub_tab = m_tab;
                                    hdr_ui.data_mut(|d| d.insert_temp(music_sub_id, m_tab));
                                }
                                drew_subtabs = true;
                            }
                            13 | SETTINGS_TAB_BATTERY => {
                                hdr_ui.add_space(10.0);
                                let mut sys_sub = sysmon_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut sys_sub,
                                    &[
                                        (0usize, "系统性能"),
                                        (1usize, "笔记本电池"),
                                    ],
                                    120.0,
                                ) {
                                    sysmon_sub_tab = sys_sub;
                                    hdr_ui.data_mut(|d| d.insert_temp(sysmon_sub_id, sys_sub));
                                }
                                drew_subtabs = true;
                            }
                            20 => {
                                hdr_ui.add_space(10.0);
                                let mut dev_sub = dev_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut dev_sub,
                                    &[
                                        (0usize, "显示器与亮度"),
                                        (1usize, "无线外设与胶囊"),
                                        (2usize, "局域网快传"),
                                        (3usize, "音频共享"),
                                    ],
                                    104.0,
                                ) {
                                    dev_sub_tab = dev_sub;
                                    hdr_ui.data_mut(|d| d.insert_temp(dev_sub_id, dev_sub));
                                }
                                drew_subtabs = true;
                            }
                            14 => {
                                hdr_ui.add_space(10.0);
                                let mut course_tab = course_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut course_tab,
                                    &[
                                        (0usize, "周课表总览"),
                                        (1usize, "今日与明日"),
                                        (2usize, "课程与作息"),
                                        (3usize, "网格外观"),
                                    ],
                                    100.0,
                                ) {
                                    course_sub_tab = course_tab;
                                    hdr_ui.data_mut(|d| d.insert_temp(course_sub_id_hdr, course_tab));
                                }
                                drew_subtabs = true;
                            }
                            17 => {
                                hdr_ui.add_space(10.0);
                                let mut m_sub = mascot_sub_tab;
                                if settings_segmented(
                                    &mut hdr_ui,
                                    &mut m_sub,
                                    &[
                                        (0usize, "外观造型"),
                                        (1usize, "互动与行为"),
                                        (2usize, "AI 伙伴"),
                                    ],
                                    96.0,
                                ) {
                                    mascot_sub_tab = m_sub;
                                    hdr_ui.data_mut(|d| d.insert_temp(mascot_sub_id, m_sub));
                                }
                                drew_subtabs = true;
                            }
                            _ => {}
                        }
                        hdr_ui.add_space(if drew_subtabs { 8.0 } else { 10.0 });
                        let (sep_r, _) = hdr_ui.allocate_exact_size(egui::vec2(content_hdr_w, 1.0), egui::Sense::hover());
                        hdr_ui.painter().rect_filled(sep_r, 0.0, skin_theme.border.gamma_multiply(0.55));
                        hdr_ui.add_space(6.0);
                        (hdr_ui.min_rect().bottom() - hdr_rect.top()).max(0.0)
                    };
                    ui.allocate_space(egui::vec2(avail_hdr_w, hdr_used_h));
                }

                let active_sub_salt = match self.settings_tab {
                    0 => gen_sub_tab,
                    1 => music_sub_tab,
                    13 | SETTINGS_TAB_BATTERY => sysmon_sub_tab,
                    14 => course_sub_tab,
                    20 => dev_sub_tab,
                    17 => mascot_sub_tab,
                    _ => 0,
                };

                // 右侧内容区统一交由 `drive_responsive_scroll` 做单源滚轮平滑与内嵌抽屉滚动穿透。
                let jump_top = ctx
                    .data_mut(|d| d.get_temp::<bool>(egui::Id::new("auraisle_search_jump_top")))
                    .unwrap_or(false);
                if jump_top {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_search_jump_top"), false));
                }
                let main_scroll = egui::ScrollArea::vertical()
                    .auto_shrink([false, false]);
                #[cfg(all(windows, feature="sdk-js"))]
                let main_scroll = if self.settings_tab == SETTINGS_TAB_PLUGINS && self.settings_plugin.is_none() {
                    main_scroll.id_salt(self.plugins.settings_scroll_id(ui))
                } else {
                    main_scroll.id_salt(("settings-scroll", self.settings_tab, active_sub_salt))
                };
                #[cfg(not(all(windows, feature="sdk-js")))]
                let main_scroll = main_scroll.id_salt(("settings-scroll", self.settings_tab, active_sub_salt));
                let mut main_scroll = main_scroll;
                if jump_top {
                    main_scroll = main_scroll.vertical_scroll_offset(0.0);
                }
                let _scroll_out = main_scroll.show(ui,|ui|{
                    // [需求 2 · 图二左右对称 + 全页等宽 + 大屏阅读列适配]
                    // 常规宽度下铺满 `inner_panel_w - right_gutter`；最大化或超宽屏幕时平滑扩张阅读列上限至 `1320px` 并居中，
                    // 最大化/还原跳变时通过零图层宽度动画流畅过渡，同时夹紧至 `<= avail_scroll_w` 确保缩小时不溢出。
                    let right_gutter = if vp_w < 580.0 { 24.0 } else { 26.0 };
                    let avail_scroll_w = (inner_panel_w - right_gutter).max(160.0);
                    let target_content_w = if wide_studio {
                        if avail_scroll_w > 1060.0 {
                            (1060.0 + (avail_scroll_w - 1060.0) * 0.48).min(1240.0).min(avail_scroll_w)
                        } else {
                            avail_scroll_w
                        }
                    } else {
                        avail_scroll_w.min(880.0)
                    };
                    let content_w = target_content_w;
                    let side_pad = ((avail_scroll_w - content_w) * 0.5).max(0.0);
                    ui.set_width(avail_scroll_w);
                    ui.set_max_width(avail_scroll_w);
                    let content_left = ui.cursor().left() + side_pad;
                    let page_right = content_left + content_w;
                    ui.data_mut(|d| d.insert_temp(egui::Id::new(CANON_PAGE_RIGHT_KEY), page_right));
                    let content_rect = egui::Rect::from_min_size(
                        egui::pos2(content_left, ui.cursor().top()),
                        egui::vec2(content_w, ui.available_height().max(1.0)),
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(avail_scroll_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |outer_ui| {
                    let mut ui_inner = outer_ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(content_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    let used_h = {
                    let ui = &mut ui_inner;
                    ui.set_width(content_w);
                    ui.set_max_width(content_w);

                    settings_page_scope(ui, |ui| {
                    #[cfg(feature="sdk-js")]
                    if let Some((id, _)) = active_plugin {
                        let can_open = self.plugins.status_pages().any(|(page, _)| page == id);
                        let avail_hdr = ui.available_width().min(layout_avail_w(ui)).max(120.0);
                        ui.horizontal(|ui| {
                            let title_width = (avail_hdr - if can_open { 114.0 } else { 0.0 }).max(90.0);
                            ui.allocate_ui_with_layout(egui::vec2(title_width, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.scope(|ui| {
                                    ui.set_max_width((title_width - 58.0).max(20.0));
                                    ui.add(egui::Label::new(
                                        egui::RichText::new(active_title)
                                            .size(28.0)
                                            .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
                                    ).truncate());
                                });
                                crate::sdk_spike::local::plugin_tag(ui);
                            });
                            if can_open {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(crate::locale::tx("打开功能页")).clicked() {
                                        self.settings_open = false;
                                        self.show_status_page(id);
                                    }
                                });
                            }
                        });
                        ui.add_space(16.0);
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("tw_page_first_section_title"), false));
                        self.plugins.standalone_settings(ui, id);
                        return;
                    }
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("tw_page_first_section_title"), false));
                    if !cfg!(test) && matches!(self.settings_tab, 11 | 12) {
                        let mut mcfg_ai = crate::auralsle_ai_status::config::get();
                        let prev_scheme = mcfg_ai.ai_island_scheme;
                        let prev_right = mcfg_ai.ai_quota_on_right;
                        let prev_detail = mcfg_ai.ai_quota_detail_mode;
                        settings_card(ui, |ui| {
                            settings_control_row_right(ui, "灵动岛 AI 界面方案", |ui| {
                                settings_segmented(
                                    ui,
                                    &mut mcfg_ai.ai_island_scheme,
                                    &[
                                        (1u8, "方案 1 · 分立双页"),
                                        (2u8, "方案 2 · 合并视图"),
                                    ],
                                    128.0,
                                );
                            });
                            if mcfg_ai.ai_island_scheme == 2 {
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "AI 岛左右分区", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_ai.ai_quota_on_right,
                                        &[
                                            (false, "左额度 · 右状态"),
                                            (true, "左状态 · 右额度"),
                                        ],
                                        116.0,
                                    );
                                });
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "AI 额度默认视图", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_ai.ai_quota_detail_mode,
                                        &[(0u8, "简略"), (1u8, "详细")],
                                        80.0,
                                    );
                                });
                            }
                        });
                        if mcfg_ai.ai_island_scheme != prev_scheme
                            || mcfg_ai.ai_quota_on_right != prev_right
                            || mcfg_ai.ai_quota_detail_mode != prev_detail
                        {
                            let next_s = mcfg_ai.ai_island_scheme;
                            let next_r = mcfg_ai.ai_quota_on_right;
                            let next_d = mcfg_ai.ai_quota_detail_mode;
                            crate::auralsle_ai_status::config::update(|c| {
                                c.ai_island_scheme = next_s;
                                c.ai_quota_on_right = next_r;
                                c.ai_quota_detail_mode = next_d;
                            });
                        }
                        ui.add_space(6.0);
                    }
                    // [切页 + 缩放动效] 严禁在 ScrollArea 顶部动态插入 add_space 让整页卡片每帧重排。
                    // [缩放卡顿根治] 旧版这里还叠了一层 0.20s「settle」遮罩，并为它每帧 request_repaint：
                    // 拖窗口时遮罩一直不收敛，等于持续强制整页离屏合成（`ui.set_opacity` → 图层 + 再
                    // tessellate），实测持续拖拽时 122–150ms/帧，日志里所有 FREEZE/WARN 都落在这条路径。
                    // 现在整段移除：缩放只走重排，不再为遮罩买单；切页淡入改用下方 ScrollArea 之后的
                    // 「背景色纱幕」（零图层，每帧只多一个 rect）。
                    if !cfg!(test) {
                        if let Some(guide_tip) = crate::onboarding::active_page_helper_tip(ctx, self.settings_tab) {
                            let skin_t = current_settings_skin_theme(ctx);
                            let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                            let pulse = ((ctx.input(|i| i.time) as f32) * 3.0).sin() * 0.5 + 0.5;
                            let banner_bg = crate::paint::mix(skin_t.bg_card, acc, if dark { 0.10 } else { 0.08 });
                            let banner_border = crate::paint::mix(skin_t.border, acc, 0.35 + pulse * 0.25);
                            let banner_resp = egui::Frame::new()
                                .fill(banner_bg)
                                .stroke(egui::Stroke::new(1.0_f32, banner_border))
                                .corner_radius(TW_CARD_RADIUS)
                                .inner_margin(egui::Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (mascot_box, _) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), egui::Sense::hover());
                                        let mcard = crate::paint::Card::new(ui, mascot_box.min, mascot_box);
                                        let c_col = crate::auralsle_ai_status::aora_face::resolve_ai_agent_color(
                                            crate::auralsle_ai_status::aora_face::BodyShape::Clawd,
                                            Color32::WHITE,
                                            0,
                                            false,
                                        );
                                        crate::auralsle_ai_status::aora_face::draw_ai_agent_mascot(
                                            &mcard,
                                            14.0,
                                            13.0,
                                            10.2,
                                            crate::auralsle_ai_status::aora_face::BodyShape::Clawd,
                                            crate::auralsle_ai_status::aora_face::ClawdMood::Happy,
                                            ctx.input(|i| i.time as f32),
                                            [0.0, 0.0],
                                            c_col,
                                            None,
                                            true,
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(guide_tip))
                                                .size(11.8)
                                                .color(settings_color(ctx, Color32::from_rgb(232, 236, 244), Color32::from_rgb(32, 36, 44))),
                                        );
                                    });
                                });
                            let _ = banner_resp;
                            ui.add_space(6.0);
                        }
                    }
                    if self.settings_tab != 13 {
                        if let Some(page)=settings_tab_module(self.settings_tab).filter(|page|!self.module_on(*page)) {
                            let mut enable=false;
                            let mod_name = if page < PAGE_NAMES.len() {
                                PAGE_NAMES[page]
                            } else {
                                match page {
                                    10 => "天气",
                                    11 => "翻译",
                                    12 => "剪贴板",
                                    13 => "无线设备",
                                    14 => "亮度",
                                    crate::app::BATTERY_PAGE => "笔记本电池",
                                    _ => "扩展功能",
                                }
                            };
                            settings_card(ui,|ui|{
                                ui.horizontal(|ui|{
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("「{}」已关闭，不会在后台同步或提醒",mod_name))).size(12.5));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{enable=ui.button(crate::locale::tx("开启")).clicked();});
                                });
                            });
                            if enable {self.enable_module_and_page(page);}
                            ui.add_space(6.0);
                            if !self.module_on(page) {ui.disable();}
                        }
                    }
                    match self.settings_tab {
                    12=>crate::auralsle_ai_status::ui::draw_settings(ui),  // [ai-status-mod]
                    13 | SETTINGS_TAB_BATTERY => {
                        let sys_sub = sysmon_sub_tab;
                        if sys_sub == 0 {
                            let perf_on = self.module_on(9);
                            if !perf_on {
                                let mut enable_perf = false;
                                settings_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("「性能」已关闭，不会在后台同步或提醒")).size(12.5));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            enable_perf = ui.button(crate::locale::tx("开启")).clicked();
                                        });
                                    });
                                });
                                if enable_perf {
                                    self.enable_module_and_page(9);
                                }
                                ui.add_space(6.0);
                            }
                            let perf_active = self.module_on(9);
                            ui.add_enabled_ui(perf_active, |ui| {
                                self.performance_settings(ui);
                            });
                        } else {
                            let bat_mod_on = cfg!(test) || crate::auralsle_ai_status::config::get().notebook_battery_enabled;
                            if !bat_mod_on {
                                let mut enable_bat = false;
                                settings_card(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("「笔记本电池」已在「功能模块」中关闭，不会在后台采样或上岛")).size(12.5));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            enable_bat = ui.button(crate::locale::tx("开启")).clicked();
                                        });
                                    });
                                });
                                if enable_bat {
                                    self.enable_module_and_page(crate::app::BATTERY_PAGE);
                                }
                                ui.add_space(6.0);
                            }
                            let bat_active = cfg!(test) || crate::auralsle_ai_status::config::get().notebook_battery_enabled;
                            ui.add_enabled_ui(bat_active, |ui| {
                                crate::notebook_battery::draw_settings_section(ui);
                            });
                            ui.add_space(8.0);
                            settings_label(ui, "顶栏电池显示与图标样式");
                            let mut mcfg = crate::auralsle_ai_status::config::get();
                            let prev_m = mcfg.clone();
                            setting_row_card(
                                ui,
                                "收起时显示本机电量",
                                "在顶栏显示电池百分比与充电状态",
                                &mut self.settings.show_battery,
                            );
                            ui.add_space(6.0);
                            let bat_lbl = match mcfg.battery_style {
                                0 => "经典圆环",
                                1 => "iOS 胶囊",
                                2 => "立式能量柱",
                                4 => "闪电护盾",
                                _ => "经典圆环",
                            };
                            ui.add_enabled_ui(self.settings.show_battery, |ui| {
                                setting_select_card(
                                    ui,
                                    "电量图标样式",
                                    "选择灵动岛顶栏与展开面板中的电池矢量图标样式。",
                                    "island-battery-style",
                                    bat_lbl,
                                    &mut mcfg.battery_style,
                                    &[
                                        (0u8, "经典圆环"),
                                        (1u8, "iOS 胶囊"),
                                        (2u8, "立式能量柱"),
                                        (4u8, "闪电护盾"),
                                    ],
                                );
                            });
                            if mcfg != prev_m {
                                crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                            }
                        }
                    },
                    14=>crate::auralsle_ai_status::course_ui::draw_settings(ui),  // [ai-status-mod] 课程表独立页
                    15=>crate::auralsle_ai_status::plugins::draw(ui),  // [ai-status-mod] 功能：插件总览
                    17=>{
                        let mut mcfg_pet = crate::auralsle_ai_status::config::get();
                        let prev_mi = (
                            mcfg_pet.mascot_interact_enabled,
                            mcfg_pet.mascot_jump_out_enabled,
                            mcfg_pet.mascot_music_dance_enabled,
                            mcfg_pet.mascot_stay_outside_enabled,
                            mcfg_pet.mascot_island_roam_enabled,
                            mcfg_pet.mascot_weather_interact_enabled,
                            mcfg_pet.mascot_mini_outside_enabled,
                            mcfg_pet.mascot_headphone_style,
                            mcfg_pet.mascot_hat_style,
                            mcfg_pet.ai_work_display_mode,
                            mcfg_pet.mascot_dual_ai_buddy_enabled,
                            mcfg_pet.mascot_multi_ai_squad_enabled,
                        );
                        let prev_focus_care = mcfg_pet.mascot_focus_care_enabled;
                        let prev_pet_sandbox = (
                            mcfg_pet.pet_gravity_sandbox_enabled,
                            mcfg_pet.pet_window_perch_enabled,
                        );
                        let mood = crate::pet_interact::PetMood::from_stats(
                            mcfg_pet.mascot_today_interactions,
                            mcfg_pet.mascot_affinity,
                        );

                        settings_card(ui, |ui| {
                            let mut pet_on = self.settings.pet;
                            setting_row(
                                ui,
                                "显示灵屿岛仔",
                                "开启后在收起态与悬浮通知左侧显示互动岛仔；关闭后隐藏岛仔并锁定下方全部岛仔设置",
                                &mut pet_on,
                            );
                            if pet_on != self.settings.pet {
                                self.set_pet(pet_on);
                            }
                            twinkle_card_break(ui);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} · {}   |   {}: {}   |   {}: {}   |   {}: {}   |   今日并肩: {} 次",
                                        crate::locale::tx("心情"),
                                        crate::locale::tx(mood.label()),
                                        crate::locale::tx("陪伴"),
                                        format!("{} 天", mcfg_pet.mascot_companion_days.max(1)),
                                        crate::locale::tx("今日互动"),
                                        mcfg_pet.mascot_today_interactions,
                                        crate::locale::tx("亲密度"),
                                        mcfg_pet.mascot_affinity,
                                        mcfg_pet.ai_daily_tasks_done
                                    ))
                                    .size(11.5)
                                    .color(ui.visuals().weak_text_color()),
                                );
                                if mcfg_pet.mod_daozai_house_enabled {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if twinkle_button(ui, "打开岛仔小屋 (Alt+H)", true).clicked() {
                                            crate::onboarding::open_daozai_house_tab(ui.ctx(), 0);
                                        }
                                    });
                                }
                            });
                        });
                        ui.add_space(6.0);

                        ui.add_enabled_ui(self.settings.pet, |ui| {
                            match mascot_sub_tab {
                                0 => {
                                    crate::auralsle_ai_status::aora_ui::draw_mascot_appearance_tab(ui);
                                    ui.add_space(6.0);
                                    settings_card(ui, |ui| {
                                        egui::CollapsingHeader::new(
                                            egui::RichText::new(crate::locale::tx("配饰穿戴（帽子 / 耳机）"))
                                                .size(13.0)
                                                .strong(),
                                        )
                                        .id_salt("mascot_acc_bubble_collapse")
                                        .default_open(false)
                                        .show(ui, |ui| {
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                ui.add_sized(
                                                    [72.0, 22.0],
                                                    egui::Label::new(egui::RichText::new(crate::locale::tx("穿戴与帽子")).size(13.0).strong()),
                                                );
                                                let is_off = !mcfg_pet.mascot_weather_interact_enabled
                                                    && matches!(mcfg_pet.mascot_hat_style, 0 | 3 | 5);
                                                if ui.selectable_label(is_off, crate::locale::tx("关闭")).clicked() {
                                                    mcfg_pet.mascot_weather_interact_enabled = false;
                                                    mcfg_pet.mascot_hat_style = 0;
                                                }
                                                let is_weather = mcfg_pet.mascot_weather_interact_enabled
                                                    && matches!(mcfg_pet.mascot_hat_style, 0 | 3 | 5);
                                                if ui
                                                    .selectable_label(is_weather, crate::locale::tx("跟随天气换装"))
                                                    .on_hover_text(crate::locale::tx("按实时天气与温度自动穿衣、戴帽、围围巾或打伞"))
                                                    .clicked()
                                                {
                                                    mcfg_pet.mascot_weather_interact_enabled = true;
                                                    mcfg_pet.mascot_hat_style = 0;
                                                }
                                                for (idx, name) in [
                                                    (1u8, "暖冬毛线帽"),
                                                    (2u8, "魔法尖顶帽"),
                                                    (4u8, "小皇冠"),
                                                    (6u8, "晴雨渔夫帽"),
                                                ] {
                                                    if ui
                                                        .selectable_label(mcfg_pet.mascot_hat_style == idx, crate::locale::tx(name))
                                                        .clicked()
                                                    {
                                                        mcfg_pet.mascot_weather_interact_enabled = false;
                                                        mcfg_pet.mascot_hat_style = idx;
                                                    }
                                                }
                                            });
                                            twinkle_card_break(ui);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                ui.add_sized(
                                                    [72.0, 22.0],
                                                    egui::Label::new(egui::RichText::new(crate::locale::tx("耳机样式")).size(13.0).strong()),
                                                );
                                                for (idx, name) in [
                                                    (0u8, "经典蓝白"),
                                                    (1u8, "赛博霓虹"),
                                                    (2u8, "复古焦糖"),
                                                    (3u8, "萌系猫耳"),
                                                    (4u8, "极简曜石"),
                                                ] {
                                                    if ui.selectable_label(mcfg_pet.mascot_headphone_style == idx, crate::locale::tx(name)).clicked() {
                                                        mcfg_pet.mascot_headphone_style = idx;
                                                    }
                                                }
                                            });
                                        });
                                    });
                                    #[cfg(feature="sdk-js")]
                                    {
                                        use crate::sdk_spike::local::appearance_assets::Kind;
                                        self.plugins.appearance_picker(ui, Kind::PetBody, None);
                                        if self.plugins.appearance_id(Kind::PetBody).is_none() {
                                            self.plugins.appearance_picker(ui, Kind::Pet, None);
                                        }
                                    }
                                }
                                1 => {
                                    settings_card(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("互动与问候"))
                                                .size(13.0)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "岛仔主动互动",
                                            "支持摸头、戳一戳连击、右键菜单、拖文件投喂与打卡",
                                            &mut mcfg_pet.mascot_interact_enabled,
                                        );
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "专注 45 分钟主动递咖啡休息提醒",
                                            "连续活跃或编码达 45 分钟时，Ollama 端来热咖啡陪你小憩",
                                            &mut mcfg_pet.mascot_focus_care_enabled,
                                        );
                                    });
                                    ui.add_space(6.0);
                                    settings_card(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("位置与外显"))
                                                .size(13.0)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        setting_row(
                                            ui,
                                            "岛仔常驻岛外",
                                            "收起与展开态均常驻岛外陪伴，自动避让副岛与悬浮球",
                                            &mut mcfg_pet.mascot_stay_outside_enabled,
                                        );
                                        if mcfg_pet.mascot_stay_outside_enabled {
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "极简岛下在岛外显示岛仔",
                                                "极简模式下依然在岛外显示岛仔",
                                                &mut mcfg_pet.mascot_mini_outside_enabled,
                                            );
                                        } else {
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "展开时跳出岛外",
                                                "展开主岛时跳到岛外陪伴并避让副岛",
                                                &mut mcfg_pet.mascot_jump_out_enabled,
                                            );
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "岛仔在岛内自由走动",
                                                "沿左/中/右缓慢行走并与胶囊元素互动",
                                                &mut mcfg_pet.mascot_island_roam_enabled,
                                            );
                                        }
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "听歌时跳出歌词岛随节奏舞动",
                                            "播放音乐时在歌词岛旁随节拍摇摆并飘出音符",
                                            &mut mcfg_pet.mascot_music_dance_enabled,
                                        );
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "重力桌宠物理沙盒",
                                            "拖出岛外松手后受重力自然下落，落地可散步与坐着荡腿",
                                            &mut mcfg_pet.pet_gravity_sandbox_enabled,
                                        );
                                        if mcfg_pet.pet_gravity_sandbox_enabled {
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "停靠在桌面窗口标题栏",
                                                "让自由下落的岛仔识别并站立在可见窗口顶边或任务栏上（窗口移动时跟随）",
                                                &mut mcfg_pet.pet_window_perch_enabled,
                                            );
                                        }
                                    });
                                    ui.add_space(6.0);
                                    settings_card(ui, |ui| {
                                        let gal_open_id = egui::Id::new("tw_pet_gallery_open");
                                        let mut gal_open = ui.data(|d| d.get_temp::<bool>(gal_open_id).unwrap_or(false));
                                        let gal_anim_id = egui::Id::new("tw_pet_gallery_anim");
                                        let mut gal_anim = ui.data(|d| d.get_temp::<f32>(gal_anim_id)).unwrap_or(0.0);
                                        if settings_expand_header(
                                            ui,
                                            "tw-pet-gallery-hdr",
                                            "双仔互动动作图鉴与桌面试演",
                                            "展开浏览 27 项互动动画，支持按分类静默与一键「桌面试演 5s」",
                                            &mut gal_open,
                                        ) {
                                            ui.data_mut(|d| d.insert_temp(gal_open_id, gal_open));
                                        }
                                        settings_subpanel(ui, &mut gal_anim, gal_open, "tw-pet-gallery-sub", |ui| {
                                            crate::pet::gallery::draw_pet_interaction_svg_gallery(ui);
                                        });
                                        ui.data_mut(|d| d.insert_temp(gal_anim_id, gal_anim));
                                    });
                                }
                                _ => {
                                    settings_card(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("AI 仔与协同搭档"))
                                                .size(13.0)
                                                .strong(),
                                        );
                                        ui.add_space(4.0);
                                        settings_control_row_right(ui, "AI 工作显示方式", |ui| {
                                            settings_segmented(
                                                ui,
                                                &mut mcfg_pet.ai_work_display_mode,
                                                &[
                                                    (0u8, "普通工作提示"),
                                                    (1u8, "AI 仔"),
                                                    (2u8, "同时显示"),
                                                ],
                                                96.0,
                                            );
                                        });
                                        if mcfg_pet.ai_work_display_mode != 0 {
                                            let prev_wf_fallback = mcfg_pet.ai_workflow_cloud_fallback;
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "AI 拖入与消息提炼允许云端兜底",
                                                "拖入文件给 AI 仔或点击「✨ 提炼」时优先本地 Ollama，未启动时自动回落已配密钥的云端模型",
                                                &mut mcfg_pet.ai_workflow_cloud_fallback,
                                            );
                                            if mcfg_pet.ai_workflow_cloud_fallback != prev_wf_fallback {
                                                let nv = mcfg_pet.ai_workflow_cloud_fallback;
                                                crate::auralsle_ai_status::config::update(|c| c.ai_workflow_cloud_fallback = nv);
                                            }
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "多 AI 并发时多只 AI 仔出场",
                                                "按实际运行的 AI 工具精准匹配造型，最多同屏 4 只",
                                                &mut mcfg_pet.mascot_multi_ai_squad_enabled,
                                            );
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "无 AI 任务时常驻 AI 仔陪伴",
                                                "默认 Claude 螃蟹与 Ollama 小羊驼同排协作待命，支持丰富双仔闲置互动",
                                                &mut mcfg_pet.mascot_dual_ai_buddy_enabled,
                                            );
                                            twinkle_card_break(ui);
                                            let prev_studio = (
                                                mcfg_pet.mascot_idle_ai_buddy_shape,
                                                mcfg_pet.ai_buddy_accessory,
                                                mcfg_pet.ai_buddy_color_idx,
                                                mcfg_pet.ai_buddy_idle_cadence,
                                            );
                                            let dual_enabled = mcfg_pet.mascot_dual_ai_buddy_enabled;
                                            let studio_changed = crate::auralsle_ai_status::aora_ui::draw_ai_buddy_studio_panel(
                                                ui,
                                                &mut mcfg_pet,
                                                dual_enabled,
                                            );
                                            let mut idle_name = mcfg_pet.mascot_idle_ai_buddy_name.clone();
                                            let mut idle_status = mcfg_pet.mascot_idle_ai_buddy_status.clone();
                                            if mcfg_pet.mascot_dual_ai_buddy_enabled {
                                                twinkle_card_break(ui);
                                                settings_control_row_right(ui, "自定义称呼", |ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut idle_name)
                                                            .desired_width(208.0)
                                                            .min_size(egui::vec2(208.0, 26.0))
                                                            .margin(egui::Margin::symmetric(10, 5))
                                                            .vertical_align(egui::Align::Center)
                                                            .char_limit(24)
                                                            .hint_text(crate::locale::tx("默认跟随造型名称")),
                                                    );
                                                });
                                                settings_control_row_right(ui, "自定义待命状态", |ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut idle_status)
                                                            .desired_width(208.0)
                                                            .min_size(egui::vec2(208.0, 26.0))
                                                            .margin(egui::Margin::symmetric(10, 5))
                                                            .vertical_align(egui::Align::Center)
                                                            .char_limit(32)
                                                            .hint_text(crate::locale::tx("默认：工位待命中")),
                                                    );
                                                });
                                            }
                                            if studio_changed
                                                || (
                                                    mcfg_pet.mascot_idle_ai_buddy_shape,
                                                    mcfg_pet.ai_buddy_accessory,
                                                    mcfg_pet.ai_buddy_color_idx,
                                                    mcfg_pet.ai_buddy_idle_cadence,
                                                ) != prev_studio
                                                || idle_name != mcfg_pet.mascot_idle_ai_buddy_name
                                                || idle_status != mcfg_pet.mascot_idle_ai_buddy_status
                                            {
                                                let next_shape = mcfg_pet.mascot_idle_ai_buddy_shape;
                                                let next_acc = mcfg_pet.ai_buddy_accessory;
                                                let next_col = mcfg_pet.ai_buddy_color_idx;
                                                let next_cad = mcfg_pet.ai_buddy_idle_cadence;
                                                mcfg_pet.mascot_idle_ai_buddy_name = idle_name.clone();
                                                mcfg_pet.mascot_idle_ai_buddy_status = idle_status.clone();
                                                crate::auralsle_ai_status::config::update(|c| {
                                                    c.mascot_idle_ai_buddy_shape = next_shape;
                                                    c.ai_buddy_accessory = next_acc;
                                                    c.ai_buddy_color_idx = next_col;
                                                    c.ai_buddy_idle_cadence = next_cad;
                                                    c.mascot_idle_ai_buddy_name = idle_name;
                                                    c.mascot_idle_ai_buddy_status = idle_status;
                                                });
                                            }
                                        }
                                        twinkle_card_break(ui);
                                        egui::CollapsingHeader::new(
                                            egui::RichText::new(crate::locale::tx("高功耗与温控阈值（暖琥珀光边 / CPU & GPU 扇风阈值）"))
                                                .size(13.0)
                                                .strong(),
                                        )
                                        .id_salt("mascot_thermal_collapse")
                                        .default_open(false)
                                        .show(ui, |ui| {
                                            let mut th_w = mcfg_pet.thermal_power_watts;
                                            let mut th_cpu = mcfg_pet.thermal_cpu_temp;
                                            let mut th_gpu = mcfg_pet.thermal_gpu_temp;
                                            setting_number(ui, "高功耗暖琥珀光边 / 扇风阈值", &mut th_w, 25, 220, " W", 1.0);
                                            setting_number(ui, "CPU 高温触发阈值", &mut th_cpu, 50, 105, " ℃", 1.0);
                                            setting_number(ui, "GPU 高温触发阈值", &mut th_gpu, 50, 105, " ℃", 1.0);
                                            if th_w != mcfg_pet.thermal_power_watts
                                                || th_cpu != mcfg_pet.thermal_cpu_temp
                                                || th_gpu != mcfg_pet.thermal_gpu_temp
                                            {
                                                mcfg_pet.thermal_power_watts = th_w;
                                                mcfg_pet.thermal_cpu_temp = th_cpu;
                                                mcfg_pet.thermal_gpu_temp = th_gpu;
                                                crate::auralsle_ai_status::config::update(|c| {
                                                    c.thermal_power_watts = th_w;
                                                    c.thermal_cpu_temp = th_cpu;
                                                    c.thermal_gpu_temp = th_gpu;
                                                });
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                    crate::auralsle_ai_status::aora_ui::draw_mascot_ai_link_card(ui);
                                }
                            }
                            if (
                                mcfg_pet.mascot_interact_enabled,
                                mcfg_pet.mascot_jump_out_enabled,
                                mcfg_pet.mascot_music_dance_enabled,
                                mcfg_pet.mascot_stay_outside_enabled,
                                mcfg_pet.mascot_island_roam_enabled,
                                mcfg_pet.mascot_weather_interact_enabled,
                                mcfg_pet.mascot_mini_outside_enabled,
                                mcfg_pet.mascot_headphone_style,
                                mcfg_pet.mascot_hat_style,
                            ) != (
                                prev_mi.0, prev_mi.1, prev_mi.2, prev_mi.3,
                                prev_mi.4, prev_mi.5, prev_mi.6, prev_mi.7,
                                prev_mi.8,
                            ) || mcfg_pet.ai_work_display_mode != prev_mi.9
                                || mcfg_pet.mascot_dual_ai_buddy_enabled != prev_mi.10
                                || mcfg_pet.mascot_multi_ai_squad_enabled != prev_mi.11
                                || mcfg_pet.mascot_focus_care_enabled != prev_focus_care
                                || (mcfg_pet.pet_gravity_sandbox_enabled, mcfg_pet.pet_window_perch_enabled) != prev_pet_sandbox
                            {
                                crate::auralsle_ai_status::config::update(|c| {
                                    c.ai_work_display_mode = mcfg_pet.ai_work_display_mode;
                                    c.mascot_interact_enabled = mcfg_pet.mascot_interact_enabled;
                                    c.mascot_jump_out_enabled = mcfg_pet.mascot_jump_out_enabled;
                                    c.mascot_music_dance_enabled = mcfg_pet.mascot_music_dance_enabled;
                                    c.mascot_stay_outside_enabled = mcfg_pet.mascot_stay_outside_enabled;
                                    c.mascot_island_roam_enabled = mcfg_pet.mascot_island_roam_enabled;
                                    c.mascot_weather_interact_enabled = mcfg_pet.mascot_weather_interact_enabled;
                                    c.mascot_mini_outside_enabled = mcfg_pet.mascot_mini_outside_enabled;
                                    c.mascot_headphone_style = mcfg_pet.mascot_headphone_style;
                                    c.mascot_hat_style = mcfg_pet.mascot_hat_style;
                                    c.mascot_dual_ai_buddy_enabled = mcfg_pet.mascot_dual_ai_buddy_enabled;
                                    c.mascot_multi_ai_squad_enabled = mcfg_pet.mascot_multi_ai_squad_enabled;
                                    c.mascot_focus_care_enabled = mcfg_pet.mascot_focus_care_enabled;
                                    c.pet_gravity_sandbox_enabled = mcfg_pet.pet_gravity_sandbox_enabled;
                                    c.pet_window_perch_enabled = mcfg_pet.pet_window_perch_enabled;
                                });
                            }
                        });
                    },  // [aora] 吉祥物
                    18=>{
                        let mut mcfg_w = crate::auralsle_ai_status::config::get();
                        let prev_w_mode = mcfg_w.weather_ui_mode;
                        if !cfg!(test) {
                            self.sync_weather_with_street_state();
                            if self.weather.snapshot.is_none() {
                                crate::auralsle_ai_status::plugins::ensure_initial_weather_fetch(&self.settings.weather_city);
                            }
                            if crate::auralsle_ai_status::plugins::is_weather_busy() {
                                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                            }
                        }
                        if cfg!(test) {
                            settings_label(ui, "天气界面方案");
                            settings_card(ui, |ui| {
                                settings_control_row_right(ui, "岛上天气样式", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_w.weather_ui_mode,
                                        &[
                                            (1u8, "经典七日版"),
                                            (0u8, "Breezy 街道版"),
                                            (2u8, "现代卡片"),
                                        ],
                                        108.0,
                                    );
                                });
                            });
                            if mcfg_w.weather_ui_mode != prev_w_mode {
                                let nm = mcfg_w.weather_ui_mode;
                                crate::auralsle_ai_status::config::update(|c| c.weather_ui_mode = nm);
                            }
                            crate::auralsle_ai_status::plugins::draw_weather_island_preview_card(self, ui);
                            self.weather_settings(ui);
                        } else {
                            let w_src = crate::auralsle_ai_status::config::get().weather_source;
                            self.weather_source.selected = if w_src == 1 {
                                crate::weather_source_ui::Provider::Qweather
                            } else {
                                crate::weather_source_ui::Provider::OpenMeteo
                            };

                            // 1) 样式与预览
                            settings_label(ui, "样式与预览");
                            settings_card(ui, |ui| {
                                settings_control_row_right(ui, "岛上天气样式", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut mcfg_w.weather_ui_mode,
                                        &[
                                            (1u8, "经典七日版"),
                                            (0u8, "Breezy 街道版"),
                                            (2u8, "现代卡片"),
                                        ],
                                        108.0,
                                    );
                                });
                                if mcfg_w.weather_ui_mode != prev_w_mode {
                                    let nm = mcfg_w.weather_ui_mode;
                                    crate::auralsle_ai_status::config::update(|c| c.weather_ui_mode = nm);
                                }
                                twinkle_card_break(ui);
                                crate::auralsle_ai_status::plugins::draw_weather_island_preview_inner(self, ui);
                            });

                            // 2) 城市与定位
                            settings_label(ui, "城市与定位");
                            settings_card(ui, |ui| {
                                self.weather_city_and_add_inner(ui);
                                twinkle_card_break(ui);
                                crate::auralsle_ai_status::plugins::draw_weather_street_quick_bar(ui);
                            });

                            // 3) 刷新与显示
                            settings_label(ui, "刷新与显示");
                            settings_card(ui, |ui| {
                                self.weather_refresh_and_source_inner(ui);
                                twinkle_card_break(ui);
                                crate::auralsle_ai_status::plugins::draw_weather_display_toggles_inner(ui);
                            });

                            // 4) 默认折叠：高级设置与数据源
                            settings_card(ui, |ui| {
                                let w_adv_id = egui::Id::new("tw_weather_adv_open");
                                let mut w_adv_open = ui.data(|d| d.get_temp::<bool>(w_adv_id).unwrap_or(false));
                                let w_adv_anim_id = egui::Id::new("tw_weather_adv_anim");
                                let mut w_adv_anim = ui.data(|d| d.get_temp::<f32>(w_adv_anim_id)).unwrap_or(0.0);
                                if settings_expand_header(
                                    ui,
                                    "tw-weather-adv-hdr",
                                    "高级设置与数据源",
                                    "切换天气数据源、配置和风 / 彩云 / 自定义 API 接口，或微调街道经纬度",
                                    &mut w_adv_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(w_adv_id, w_adv_open));
                                }
                                settings_subpanel(ui, &mut w_adv_anim, w_adv_open, "tw-weather-adv-sub", |ui| {
                                    crate::auralsle_ai_status::plugins::draw_weather_advanced_drawer_content(ui);
                                    if crate::auralsle_ai_status::config::get().weather_source == 1
                                        || self.weather_source.selected == crate::weather_source_ui::Provider::Qweather
                                    {
                                        twinkle_card_break(ui);
                                        self.weather_source_settings(ui);
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(w_adv_anim_id, w_adv_anim));
                            });
                            self.sync_weather_with_street_state();
                        }
                        #[cfg(feature="sdk-js")]
                        {
                            let w_on = self.module_on(crate::app::WEATHER_PAGE);
                            self.plugins.settings(ui, "weather", w_on);
                        }
                    },
                    #[cfg(feature="sdk-js")]
                    SETTINGS_TAB_PLUGINS=>{
                        let on = self.module_on(crate::app::TODO_PAGE);
                        let calendar_on = self.module_on(crate::app::CALENDAR_PAGE);
                        let quota_on = self.quota_active();
                        let route = self.plugins.manage(
                            ui,
                            on,
                            calendar_on,
                            quota_on,
                            #[cfg(all(windows, feature="sdk-material"))]
                            self.material_active_id.as_deref().filter(|_| self.material_capture_forced),
                        );
                        if let Some(route) = route {
                            self.apply_settings_navigation(ctx, route);
                        }
                    },
                    19=>crate::translation::draw_settings_page(ui),  // [wisland] 独立翻译设置页
                    // [需求 12] 统一「设备」分类页：显示器与亮度 / 无线外设与胶囊 / 局域网快传
                    20=>{
                        let dev_sub = dev_sub_tab;
                        if dev_sub == 0 {
                            crate::twinkle_page::draw_settings(ui, &mut self.displays);
                        } else if dev_sub == 1 {
                            self.draw_wireless_device_settings(ui);
                        } else if dev_sub == 2 {
                            let jump_audio = crate::lan_share::ui::draw_lan_share_settings(self, ui);
                            if jump_audio {
                                ui.data_mut(|d| d.insert_temp(dev_sub_id, 3usize));
                            }
                        } else {
                            crate::lan_share::ui::draw_audio_sharing_settings_page(self, ui);
                        }
                    },
                    21=>{
                        ctx.request_repaint_after(std::time::Duration::from_millis(1500));
                        let mut mcfg = crate::auralsle_ai_status::config::get();
                        let mut before_m = mcfg.clone();
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let title_col = settings_color(ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
                        let desc_col = settings_color(ctx, Color32::from_rgb(182, 182, 182), Color32::from_rgb(90, 92, 98));
                        let tile_fill = settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xf1, 0xf3, 0xf9));
                        let tile_stroke = settings_color(ctx, Color32::from_rgb(0x26, 0x26, 0x26), Color32::from_rgb(0xe2, 0xe4, 0xea));

                        let scrolling_now = ctx.input(|i| {
                            i.raw_scroll_delta.length_sq() > 0.1
                                || i.smooth_scroll_delta.length_sq() > 0.1
                                || i.pointer.any_down()
                        });
                        let snap_cache_id = egui::Id::new("mod_res_snap_cache_v1");
                        let snap = {
                            let cached = ctx.data(|d| {
                                d.get_temp::<(std::time::Instant, crate::resources::Snapshot)>(snap_cache_id)
                            });
                            match cached {
                                Some((ts, s))
                                    if scrolling_now || ts.elapsed() < std::time::Duration::from_millis(1400) =>
                                {
                                    s
                                }
                                _ => {
                                    let fresh = crate::resources::snapshot().unwrap_or_default();
                                    ctx.data_mut(|d| {
                                        d.insert_temp(snap_cache_id, (std::time::Instant::now(), fresh));
                                    });
                                    fresh
                                }
                            }
                        };
                        let priv_mb = snap.private_bytes as f64 / (1024.0 * 1024.0);
                        let work_mb = snap.working_bytes as f64 / (1024.0 * 1024.0);
                        let tex_cnt = crate::resources::TEXTURES.load(std::sync::atomic::Ordering::Relaxed);
                        let tex_mb = crate::resources::TEXTURE_BYTES.load(std::sync::atomic::Ordering::Relaxed) as f64 / (1024.0 * 1024.0);
                        let gal_cnt = crate::resources::GALLEYS.load(std::sync::atomic::Ordering::Relaxed);
                        let oppo_installed = !cfg!(test) && crate::oppo_bridge::sync_config_for_install_state();
                        let mut mod_flags = vec![
                            mcfg.mod_music_enabled,
                            mcfg.mod_focus_enabled,
                            mcfg.mod_health_enabled,
                            mcfg.mod_shelf_enabled,
                            mcfg.mod_clipboard_enabled,
                            mcfg.mod_mail_enabled,
                            mcfg.mod_calendar_enabled,
                            mcfg.mod_course_enabled,
                            mcfg.mod_ai_status_enabled,
                            mcfg.mod_ai_quota_enabled,
                            mcfg.mod_widgets_sysmon_enabled,
                            mcfg.mod_weather_enabled,
                            mcfg.mod_translate_enabled,
                            mcfg.mod_display_brightness_enabled,
                            mcfg.mod_bt_devices_enabled,
                            mcfg.notebook_battery_enabled,
                            mcfg.mod_daozai_house_enabled,
                            mcfg.mod_time_island_enabled,
                            mcfg.mod_lan_share_enabled,
                        ];
                        if oppo_installed {
                            mod_flags.push(mcfg.mod_oppo_connect_enabled);
                        }
                        let total_mods = mod_flags.len();
                        let enabled_count = mod_flags.into_iter().filter(|&v| v).count();

                        settings_label(ui, "内存与资源实时占用");
                        settings_card(ui, |ui| {
                            let avail_w = layout_avail_w(ui).max(200.0);
                            let cols = if avail_w >= 580.0 { 4 } else { 2 };
                            let gap = 8.0_f32;
                            let tile_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32 - 0.5).floor().max(80.0);
                            let metrics = [
                                ("专用提交内存", format!("{priv_mb:.1} MB"), acc),
                                ("物理工作集", format!("{work_mb:.1} MB"), title_col),
                                ("线程 / 句柄", format!("{} / {}", snap.threads, snap.handles), title_col),
                                ("纹理 / 排版缓存", format!("{tex_cnt} ({tex_mb:.1} MB) · {gal_cnt}"), title_col),
                            ];
                            let draw_tile = |ui: &mut egui::Ui, label: &str, val: &str, val_col: Color32| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(tile_w, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(tile_w);
                                        ui.set_max_width(tile_w);
                                        let mut tile_clip = ui.clip_rect();
                                        tile_clip.max.x = tile_clip.max.x.min(ui.cursor().left() + tile_w);
                                        ui.set_clip_rect(tile_clip);
                                        let frame = egui::Frame::new()
                                            .fill(tile_fill)
                                            .stroke(egui::Stroke::new(1.0_f32, tile_stroke))
                                            .corner_radius(egui::CornerRadius::same(4))
                                            .inner_margin(egui::Margin::symmetric(10, 9));
                                        frame.show(ui, |ui| {
                                            let inner_tw = (tile_w - 22.0).max(58.0);
                                            ui.set_width(inner_tw);
                                            ui.set_max_width(inner_tw);
                                            ui.add(egui::Label::new(egui::RichText::new(label).size(11.5).color(desc_col)).truncate());
                                            ui.add_space(3.0);
                                            ui.add(egui::Label::new(egui::RichText::new(val).size(14.0).strong().color(val_col)).truncate());
                                        });
                                    },
                                );
                            };
                            if cols == 4 {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for (lbl, val, col) in &metrics {
                                        draw_tile(ui, lbl, val, *col);
                                    }
                                });
                            } else {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    draw_tile(ui, metrics[0].0, &metrics[0].1, metrics[0].2);
                                    draw_tile(ui, metrics[1].0, &metrics[1].1, metrics[1].2);
                                });
                                ui.add_space(gap);
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    draw_tile(ui, metrics[2].0, &metrics[2].1, metrics[2].2);
                                    draw_tile(ui, metrics[3].0, &metrics[3].1, metrics[3].2);
                                });
                            }

                            twinkle_card_break(ui);

                            let msg_id = egui::Id::new("mod_mem_clean_status");
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                                if twinkle_button(ui, "清理缓存并释放内存", true).clicked() {
                                    self.music_artwork = None;
                                    ctx.forget_all_images();
                                    crate::resources::trim_working_set_async();
                                    ui.data_mut(|d| {
                                        d.insert_temp(
                                            msg_id,
                                            "已释放图片与媒体缓存，正在后台压缩空闲工作集（不阻塞界面）".to_owned(),
                                        );
                                    });
                                }
                                if twinkle_button(ui, "一键低占用精简模式", false).clicked() {
                                    mcfg.mod_music_enabled = false;
                                    mcfg.mod_focus_enabled = true;
                                    mcfg.mod_health_enabled = false;
                                    mcfg.mod_shelf_enabled = false;
                                    mcfg.mod_clipboard_enabled = false;
                                    mcfg.mod_mail_enabled = false;
                                    mcfg.mod_calendar_enabled = false;
                                    mcfg.mod_course_enabled = false;
                                    mcfg.mod_ai_status_enabled = false;
                                    mcfg.mod_ai_quota_enabled = false;
                                    mcfg.mod_widgets_sysmon_enabled = false;
                                    mcfg.mod_weather_enabled = false;
                                    mcfg.mod_translate_enabled = false;
                                    mcfg.mod_display_brightness_enabled = false;
                                    mcfg.mod_bt_devices_enabled = false;
                                    mcfg.notebook_battery_enabled = false;
                                    mcfg.mod_oppo_connect_enabled = false;
                                    mcfg.mod_daozai_house_enabled = false;
                                    mcfg.mod_lan_share_enabled = false;
                                    self.music_artwork = None;
                                    self.mail.recent.clear();
                                    self.mail.reading = None;
                                    self.weather.snapshot = None;
                                    crate::resources::trim_working_set_async();
                                    ui.data_mut(|d| {
                                        d.insert_temp(msg_id, "已切换为低占用精简模式，仅保留番茄专注，已停用所有高消耗后台轮询".to_owned());
                                    });
                                }
                                if enabled_count < total_mods && twinkle_button(ui, "恢复全部模块", false).clicked() {
                                    mcfg.mod_music_enabled = true;
                                    mcfg.mod_focus_enabled = true;
                                    mcfg.mod_health_enabled = true;
                                    mcfg.mod_shelf_enabled = true;
                                    mcfg.mod_clipboard_enabled = true;
                                    mcfg.mod_mail_enabled = true;
                                    mcfg.mod_calendar_enabled = true;
                                    mcfg.mod_course_enabled = true;
                                    mcfg.mod_ai_status_enabled = true;
                                    mcfg.mod_ai_quota_enabled = true;
                                    mcfg.mod_widgets_sysmon_enabled = true;
                                    mcfg.mod_weather_enabled = true;
                                    mcfg.mod_translate_enabled = true;
                                    mcfg.mod_display_brightness_enabled = true;
                                    mcfg.mod_bt_devices_enabled = true;
                                    mcfg.notebook_battery_enabled = true;
                                    mcfg.mod_lan_share_enabled = true;
                                    mcfg.mod_oppo_connect_enabled = oppo_installed;
                                    ui.data_mut(|d| {
                                        d.insert_temp(msg_id, format!("已恢复全部 {total_mods} 个功能模块"));
                                    });
                                }
                            });
                            if let Some(note) = ui.data(|d| d.get_temp::<String>(msg_id)) {
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new(crate::locale::tx(&note)).size(12.0).color(acc));
                            }
                        });

                        ui.add_space(6.0);
                        settings_label(ui, &format!("功能模块总开关（已启用 {enabled_count}/{total_mods}）"));
                        settings_card(ui, |ui| {
                            let mut rows: Vec<(&str, &str, &mut bool)> = vec![
                                ("音乐与歌词", "SMTC 媒体监听、封面取色与歌词抓取", &mut mcfg.mod_music_enabled),
                                ("番茄专注", "番茄钟专注计时与专注状态指示", &mut mcfg.mod_focus_enabled),
                                ("饮水与久坐健康", "每日饮水记录与久坐起身提醒", &mut mcfg.mod_health_enabled),
                                ("置物架", "拖放文件临时收纳架与快捷拖出", &mut mcfg.mod_shelf_enabled),
                                ("剪贴板历史", "图文剪贴板历史捕获与快捷粘贴", &mut mcfg.mod_clipboard_enabled),
                                ("邮箱提醒", "IMAP/POP3 邮件拉取与未读统计", &mut mcfg.mod_mail_enabled),
                                ("日程安排", "系统/日历日程同步与会前提醒", &mut mcfg.mod_calendar_enabled),
                                ("课程表", "学期课程表展示与上课倒计时", &mut mcfg.mod_course_enabled),
                                ("AI 工作状态", "AI 工具状态探测与权限审批面板", &mut mcfg.mod_ai_status_enabled),
                                ("AI 额度", "主流 AI 平台额度与重置倒计时", &mut mcfg.mod_ai_quota_enabled),
                                ("插件与系统监控", "CPU / GPU / 内存 / 磁盘 / 网速实时采样", &mut mcfg.mod_widgets_sysmon_enabled),
                                ("实时天气", "城市与街道实况天气与空气质量", &mut mcfg.mod_weather_enabled),
                                ("快捷翻译", "多语种快捷文本翻译与一键复制", &mut mcfg.mod_translate_enabled),
                                ("显示器亮度", "外接 DDC/CI 与内置 LCD 亮度控制", &mut mcfg.mod_display_brightness_enabled),
                                ("蓝牙与无线外设", "蓝牙耳机与 2.4GHz 外设电量监听", &mut mcfg.mod_bt_devices_enabled),
                                ("笔记本电池", "实时电量、续航、功率与 24h 曲线", &mut mcfg.notebook_battery_enabled),
                                ("岛仔小屋", "在岛体上开启专属岛仔小屋互动页（默认关闭）", &mut mcfg.mod_daozai_house_enabled),
                                ("时光岛", "微缩海湾灯塔天气演示、时间轴滑动与日程待办聚合", &mut mcfg.mod_time_island_enabled),
                                ("局域网快传", "同局域网 PC 与手机文件互传、二维码快连与剪贴板共享", &mut mcfg.mod_lan_share_enabled),
                            ];
                            if oppo_installed {
                                rows.push((
                                    "OPPO 互联适配",
                                    "拖拽传文件悬浮球与手机通知镜像",
                                    &mut mcfg.mod_oppo_connect_enabled,
                                ));
                            }
                            let avail = ui.available_width();
                            let two_cols = avail >= 420.0;
                            if two_cols {
                                let gap = 36.0;
                                let col_w = ((avail - gap) * 0.5).floor();
                                let mut it = rows.into_iter();
                                let mut row_idx = 0usize;
                                loop {
                                    let Some(left) = it.next() else { break; };
                                    let right = it.next();
                                    if row_idx > 0 {
                                        twinkle_card_break(ui);
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(col_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                setting_row(ui, left.0, left.1, left.2);
                                            },
                                        );
                                        if let Some(r_item) = right {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(col_w, 0.0),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    setting_row(ui, r_item.0, r_item.1, r_item.2);
                                                },
                                            );
                                        }
                                    });
                                    row_idx += 1;
                                }
                            } else {
                                for (i, (lbl, desc, flag)) in rows.into_iter().enumerate() {
                                    if i > 0 {
                                        twinkle_card_break(ui);
                                    }
                                    setting_row(ui, lbl, desc, flag);
                                }
                            }
                        });

                        if oppo_installed {
                            ui.add_space(8.0);
                            settings_label(ui, "OPPO 互联适配");
                            settings_card(ui, |ui| {
                                let oppo_master_on = mcfg.mod_oppo_connect_enabled;
                                if !oppo_master_on {
                                    settings_status(ui, "当前「OPPO 互联适配」总开关已关闭，请先在上方开启后再配置子功能。", false);
                                    twinkle_card_break(ui);
                                }
                                ui.add_enabled_ui(oppo_master_on, |ui| {
                                    setting_row(
                                        ui,
                                        "拖放文件到 OPPO 互联悬浮球",
                                        "拖动文件靠近灵屿时弹出 OPPO 互联悬浮球，支持连接状态指示、纯后台静默传输与环形进度展示",
                                        &mut mcfg.oppo_drag_transfer_enabled,
                                    );
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "开启 OPPO 互联「手机通知镜像」",
                                        "仅同步手机微信与 QQ（含应用分身）通知到灵屿；不镜像其他手机应用通知。同一条通知只显示一次。",
                                        &mut mcfg.oppo_notify_mirror_enabled,
                                    );
                                    if !self.settings.notifications && mcfg.oppo_notify_mirror_enabled {
                                        settings_status(ui, "注意：需同时开启「通知、邮箱与日程 -> 允许读取通知」总开关，手机镜像通知才会弹出。", false);
                                    }
                                    if mcfg.oppo_notify_mirror_enabled {
                                        twinkle_card_break(ui);
                                        let prev_suppress = mcfg.oppo_suppress_native;
                                        setting_row(
                                            ui,
                                            "关闭 OPPO 互联原生通知",
                                            "避免 O+ 与灵屿重复弹窗。关闭上方开关后，可点“恢复 OPPO 原生通知”还原；正常退出灵屿时也会恢复。",
                                            &mut mcfg.oppo_suppress_native,
                                        );
                                        let restore_fb_id = egui::Id::new("oppo_native_restore_feedback_v1");
                                        if prev_suppress && !mcfg.oppo_suppress_native {
                                            let saved = mcfg.clone();
                                            crate::auralsle_ai_status::config::update(|c| *c = saved);
                                            before_m = mcfg.clone();
                                            let msg = match crate::oppo_notify::restore_oppo_native_now() {
                                                Ok(s) => s,
                                                Err(e) => format!("恢复失败：{e}"),
                                            };
                                            ctx.data_mut(|d| d.insert_temp(restore_fb_id, msg));
                                        }
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.small_button(crate::locale::tx("恢复 OPPO 原生通知")).clicked() {
                                                mcfg.oppo_suppress_native = false;
                                                before_m.oppo_suppress_native = false;
                                                let saved = mcfg.clone();
                                                crate::auralsle_ai_status::config::update(|c| *c = saved);
                                                let msg = match crate::oppo_notify::restore_oppo_native_now() {
                                                    Ok(s) => s,
                                                    Err(e) => format!("恢复失败：{e}"),
                                                };
                                                ctx.data_mut(|d| d.insert_temp(restore_fb_id, msg));
                                            }
                                            if ui.small_button(crate::locale::tx("打开系统通知设置")).clicked() {
                                                crate::oppo_notify::open_system_notification_settings();
                                            }
                                        });
                                        if let Some(fb) = ctx.data(|d| d.get_temp::<String>(restore_fb_id)) {
                                            if !fb.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(fb)
                                                        .size(11.0)
                                                        .color(Color32::from_rgb(52, 211, 153)),
                                                );
                                            }
                                        }
                                        let mst = crate::oppo_notify::status_snapshot();
                                        let conn_text = if mst.log_found {
                                            "已连接 OPPO 互联通知日志"
                                        } else if mst.active {
                                            "等待 OPPO 互联启动"
                                        } else {
                                            "未启动"
                                        };
                                        let native_text = match mst.oppo_setting.as_str() {
                                            "Enabled" => "已开启",
                                            "" | "Unknown" => "检测中",
                                            _ => "已关闭",
                                        };
                                        let status_col = settings_color(ctx, Color32::from_gray(165), Color32::from_gray(95));
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!(
                                                "镜像状态：{conn_text} · 本次已镜像 {} 条",
                                                mst.mirrored_count
                                            )))
                                            .size(11.0)
                                            .color(status_col),
                                        );
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!("OPPO 原生通知：{native_text}")))
                                                .size(11.0)
                                                .color(status_col),
                                        );
                                    }
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "电脑端登录账号去重",
                                        "电脑端已登录的微信/QQ 账号，其手机通知不再镜像；手机主应用或分身中的其他账号继续镜像。",
                                        &mut mcfg.oppo_wechat_dedup,
                                    );
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "OPPO 互联更新后自动适配",
                                        "检测到 OPPO 互联升级或未适配时，后台自动备份并适配微信/QQ 分身通知",
                                        &mut mcfg.oppo_auto_adapt,
                                    );
                                    twinkle_card_break(ui);
                                    crate::oppo_compat::ensure_initial_detect(ctx);
                                    let cs = crate::oppo_compat::snapshot();
                                    let status_col = match cs.report.status {
                                        crate::oppo_compat::CompatStatus::Adapted => Color32::from_rgb(52, 211, 153),
                                        crate::oppo_compat::CompatStatus::SupportedUnpatched => Color32::from_rgb(96, 165, 250),
                                        crate::oppo_compat::CompatStatus::NeedsReadaptAfterUpdate => Color32::from_rgb(251, 191, 36),
                                        crate::oppo_compat::CompatStatus::FailedRolledBack => Color32::from_rgb(248, 113, 113),
                                        _ => settings_color(ctx, Color32::from_gray(165), Color32::from_gray(95)),
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(egui::RichText::new(crate::locale::tx("适配状态：")).size(12.0).strong());
                                        ui.label(egui::RichText::new(crate::locale::tx(cs.report.status.label())).size(12.0).strong().color(status_col));
                                    });
                                    let muted = settings_color(ctx, Color32::from_gray(170), Color32::from_gray(90));
                                    let path_str = cs
                                        .report
                                        .exe_path
                                        .as_ref()
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| "未检测到安装路径".to_owned());
                                    let ver_str = if cs.report.version.is_empty() {
                                        "未知".to_owned()
                                    } else {
                                        cs.report.version.clone()
                                    };
                                    let sha_str = if cs.report.current_sha256.is_empty() {
                                        "无".to_owned()
                                    } else {
                                        cs.report.current_sha256.clone()
                                    };
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("O+ 路径：{path_str}"))).size(11.0).color(muted));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("版本：{ver_str}"))).size(11.0).color(muted));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("校验哈希：{sha_str}"))).size(11.0).color(muted));
                                    if !cs.last_error.is_empty() {
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&cs.last_error))
                                                .size(11.0)
                                                .color(Color32::from_rgb(248, 113, 113)),
                                        );
                                    } else {
                                        let note = if !cs.last_message.is_empty() {
                                            cs.last_message.as_str()
                                        } else {
                                            cs.report.detail.as_str()
                                        };
                                        if !note.is_empty() {
                                            ui.label(egui::RichText::new(crate::locale::tx(note)).size(11.0).color(muted));
                                        }
                                    }
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.add_enabled(!cs.busy, egui::Button::new(crate::locale::tx("自动检测")).small()).clicked() {
                                            crate::oppo_compat::trigger_detect(ctx.clone());
                                        }
                                        if ui
                                            .add_enabled(cs.report.can_patch && !cs.busy, egui::Button::new(crate::locale::tx("一键适配")).small())
                                            .clicked()
                                        {
                                            crate::oppo_compat::set_confirm_patch(true);
                                        }
                                        if ui
                                            .add_enabled(cs.report.can_restore && !cs.busy, egui::Button::new(crate::locale::tx("恢复官方文件")).small())
                                            .clicked()
                                        {
                                            crate::oppo_compat::set_confirm_restore(true);
                                        }
                                    });
                                    if cs.confirm_patch && !cs.busy {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("确认关闭 OPPO 互联、备份官方文件并执行分身放行适配？"))
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(251, 191, 36)),
                                            );
                                            if ui.small_button(crate::locale::tx("确认适配")).clicked() {
                                                crate::oppo_compat::trigger_adapt(ctx.clone());
                                            }
                                            if ui.small_button(crate::locale::tx("取消")).clicked() {
                                                crate::oppo_compat::set_confirm_patch(false);
                                            }
                                        });
                                    }
                                    if cs.confirm_restore && !cs.busy {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                egui::RichText::new(crate::locale::tx("确认关闭 OPPO 互联并从备份还原官方文件？"))
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(251, 191, 36)),
                                            );
                                            if ui.small_button(crate::locale::tx("确认恢复")).clicked() {
                                                crate::oppo_compat::trigger_restore(ctx.clone());
                                            }
                                            if ui.small_button(crate::locale::tx("取消")).clicked() {
                                                crate::oppo_compat::set_confirm_restore(false);
                                            }
                                        });
                                    }
                                });
                            });
                        }

                        if mcfg != before_m {
                            mcfg.mod_focus_health_enabled = mcfg.mod_focus_enabled || mcfg.mod_health_enabled;
                            mcfg.mod_shelf_clipboard_enabled = mcfg.mod_shelf_enabled || mcfg.mod_clipboard_enabled;
                            mcfg.mod_mail_calendar_enabled = mcfg.mod_mail_enabled || mcfg.mod_calendar_enabled;
                            mcfg.mod_ai_suite_enabled = mcfg.mod_ai_status_enabled || mcfg.mod_ai_quota_enabled;
                            mcfg.mod_weather_translate_enabled = mcfg.mod_weather_enabled || mcfg.mod_translate_enabled;
                            mcfg.mod_display_bt_enabled = mcfg.mod_display_brightness_enabled || mcfg.mod_bt_devices_enabled;
                            let dis_any = (!mcfg.mod_music_enabled && before_m.mod_music_enabled)
                                || (!mcfg.mod_shelf_enabled && before_m.mod_shelf_enabled)
                                || (!mcfg.mod_clipboard_enabled && before_m.mod_clipboard_enabled)
                                || (!mcfg.mod_mail_enabled && before_m.mod_mail_enabled)
                                || (!mcfg.mod_calendar_enabled && before_m.mod_calendar_enabled)
                                || (!mcfg.mod_course_enabled && before_m.mod_course_enabled)
                                || (!mcfg.mod_ai_status_enabled && before_m.mod_ai_status_enabled)
                                || (!mcfg.mod_ai_quota_enabled && before_m.mod_ai_quota_enabled)
                                || (!mcfg.mod_widgets_sysmon_enabled && before_m.mod_widgets_sysmon_enabled)
                                || (!mcfg.mod_weather_enabled && before_m.mod_weather_enabled)
                                || (!mcfg.mod_translate_enabled && before_m.mod_translate_enabled)
                                || (!mcfg.mod_display_brightness_enabled && before_m.mod_display_brightness_enabled)
                                || (!mcfg.mod_bt_devices_enabled && before_m.mod_bt_devices_enabled)
                                || (!mcfg.notebook_battery_enabled && before_m.notebook_battery_enabled)
                                || (!mcfg.mod_oppo_connect_enabled && before_m.mod_oppo_connect_enabled);
                            if !mcfg.mod_focus_enabled {
                                self.pomo.running = false;
                            }
                            if !mcfg.mod_music_enabled {
                                self.music_artwork = None;
                            }
                            if !mcfg.mod_mail_enabled {
                                self.mail.recent.clear();
                                self.mail.reading = None;
                            }
                            if !mcfg.mod_weather_enabled {
                                self.weather.snapshot = None;
                            }
                            crate::monitors::set_module_enabled(mcfg.mod_display_brightness_enabled);
                            crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                            let _ = self.ensure_valid_active_page();
                            if dis_any {
                                crate::resources::trim_working_set_async();
                            }
                        }
                    },
                    16=>{  // [需求 2] 通知中心：按软件智能归并分类 + 软件筛选条 + 最新优先排序 + 展开折叠
                        let now_ts = chrono::Local::now().timestamp();
                        let is_dnd = crate::auralsle_ai_status::dnd_active(now_ts);
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let sel_filter_id = egui::Id::new("win11_notif_sw_filter");
                        let mut sel_filter: String = ui
                            .data(|d| d.get_temp::<String>(sel_filter_id))
                            .unwrap_or_default();
                        let src_mode_id = egui::Id::new("win11_notif_source_mode");
                        let mut src_mode: u8 = ui
                            .data(|d| d.get_temp::<u8>(src_mode_id))
                            .unwrap_or(0)
                            .min(2);

                        fn notif_software_info(r: &crate::model::NotificationRecord) -> (String, String) {
                            let id_low = r.app_id.trim().to_ascii_lowercase();
                            let name_low = r.app_name.trim().to_ascii_lowercase();
                            let title_low = r.title.trim().to_ascii_lowercase();
                            let has = |kw: &str| id_low.contains(kw) || name_low.contains(kw);
                            if has("wechat") || has("weixin") || r.app_name.contains("微信") {
                                return ("sw:wechat".to_owned(), "微信".to_owned());
                            }
                            if has("tencent.qq") || has("qq.exe") || id_low == "qq" || name_low == "qq" || name_low.starts_with("qq ") || has("tim") {
                                return ("sw:qq".to_owned(), "QQ".to_owned());
                            }
                            if has("wxwork") || has("wecom") || r.app_name.contains("企业微信") {
                                return ("sw:wecom".to_owned(), "企业微信".to_owned());
                            }
                            if has("dingtalk") || r.app_name.contains("钉钉") {
                                return ("sw:dingtalk".to_owned(), "钉钉".to_owned());
                            }
                            if has("feishu") || has("lark") || r.app_name.contains("飞书") {
                                return ("sw:feishu".to_owned(), "飞书".to_owned());
                            }
                            if has("douyin") || has("tiktok") || r.app_name.contains("抖音") || title_low.contains("抖音") {
                                return ("sw:douyin".to_owned(), "抖音".to_owned());
                            }
                            if has("doubao") || r.app_name.contains("豆包") {
                                return ("sw:doubao".to_owned(), "豆包".to_owned());
                            }
                            if has("telegram") {
                                return ("sw:telegram".to_owned(), "Telegram".to_owned());
                            }
                            if has("discord") {
                                return ("sw:discord".to_owned(), "Discord".to_owned());
                            }
                            if has("slack") {
                                return ("sw:slack".to_owned(), "Slack".to_owned());
                            }
                            if has("msedge") || has("microsoft edge") || name_low == "edge" {
                                return ("sw:edge".to_owned(), "Microsoft Edge".to_owned());
                            }
                            if has("chrome") {
                                return ("sw:chrome".to_owned(), "Google Chrome".to_owned());
                            }
                            if has("auralsle") || has("auraisle") || r.app_name.contains("岛仔") || r.app_name.contains("灵屿") {
                                return ("sw:auralsle".to_owned(), "灵屿 AuraIsle".to_owned());
                            }
                            if has("antigravity") {
                                return ("sw:antigravity".to_owned(), "Antigravity".to_owned());
                            }
                            if has("oppo") {
                                return ("sw:oppo".to_owned(), "OPPO".to_owned());
                            }
                            let label = if !r.app_name.trim().is_empty() {
                                r.app_name.trim().to_owned()
                            } else if !r.app_id.trim().is_empty() {
                                r.app_id
                                    .trim()
                                    .rsplit(['\\', '/', '.'])
                                    .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe"))
                                    .unwrap_or(r.app_id.trim())
                                    .to_owned()
                            } else {
                                "其他应用".to_owned()
                            };
                            (format!("raw:{}", label.to_ascii_lowercase()), label)
                        }

                        // ── 1) 通知顶栏：左「通知 · 按软件分类」+ 右「免打扰」「全部清除」──
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(crate::locale::tx("通知中心"))
                                    .size(17.5)
                                    .strong()
                                    .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(24, 26, 32))),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let clear_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx("全部清除"))
                                        .size(12.0)
                                        .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
                                )
                                .fill(settings_color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 22), Color32::from_rgb(224, 226, 232)))
                                .stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                                .corner_radius(6.0);
                                if ui.add_sized([76.0, 28.0], clear_btn).clicked() {
                                    self.notification_log.clear();
                                    sel_filter.clear();
                                    ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                }

                                let dnd_btn = egui::Button::new(
                                    egui::RichText::new(crate::locale::tx(if is_dnd { "免打扰 · 已开启" } else { "免打扰" }))
                                        .size(12.0)
                                        .color(if is_dnd { Color32::WHITE } else { settings_color(ctx, Color32::from_gray(230), Color32::from_rgb(40, 44, 52)) }),
                                )
                                .fill(if is_dnd {
                                    acc
                                } else {
                                    settings_color(ctx, Color32::from_rgba_unmultiplied(255, 255, 255, 22), Color32::from_rgb(224, 226, 232))
                                })
                                .stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                                .corner_radius(6.0);
                                if ui
                                    .add_sized([if is_dnd { 96.0 } else { 62.0 }, 28.0], dnd_btn)
                                    .clicked()
                                {
                                    self.notice_general.toggle_pause_1h(now_ts);
                                }
                            });
                        });

                        ui.add_space(8.0);

                        if self.notification_log.items.is_empty() {
                            settings_card(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(18.0);
                                    ui.label(egui::RichText::new(crate::locale::tx("暂无通知")).size(15.0).strong());
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("连接系统通知后，收到的通知会按软件自动归类展示在这里。"))
                                            .size(11.5)
                                            .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(105))),
                                    );
                                    ui.add_space(18.0);
                                });
                            });
                        } else {
                            struct SwGroup {
                                key: String,
                                label: String,
                                is_mirror: bool,
                                latest_at: i64,
                                records: Vec<crate::model::NotificationRecord>,
                            }
                            let mut pc_total = 0usize;
                            let mut mirror_total = 0usize;
                            let mut groups_map: std::collections::BTreeMap<String, SwGroup> = std::collections::BTreeMap::new();
                            for r in &self.notification_log.items {
                                let is_mirror = crate::pages::is_mirrored_notification_record(r);
                                if is_mirror {
                                    mirror_total += 1;
                                } else {
                                    pc_total += 1;
                                }
                                let (sw_key, sw_label) = notif_software_info(r);
                                let group_key = format!(
                                    "{}:{sw_key}",
                                    if is_mirror { "mirror" } else { "pc" }
                                );
                                let entry = groups_map.entry(group_key.clone()).or_insert_with(|| SwGroup {
                                    key: group_key,
                                    label: sw_label,
                                    is_mirror,
                                    latest_at: r.at,
                                    records: Vec::new(),
                                });
                                if r.at > entry.latest_at {
                                    entry.latest_at = r.at;
                                }
                                entry.records.push(r.clone());
                            }
                            let mut groups: Vec<SwGroup> = groups_map
                                .into_values()
                                .filter(|g| match src_mode {
                                    1 => !g.is_mirror,
                                    2 => g.is_mirror,
                                    _ => true,
                                })
                                .collect();
                            for g in &mut groups {
                                g.records.sort_by(|a, b| b.at.cmp(&a.at));
                            }
                            groups.sort_by(|a, b| b.latest_at.cmp(&a.latest_at).then_with(|| a.label.cmp(&b.label)));

                            if !sel_filter.is_empty() && !groups.iter().any(|g| g.key == sel_filter) {
                                sel_filter.clear();
                                ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                            }

                            let draw_filter_chip = |ui: &mut egui::Ui, label: &str, active: bool| -> egui::Response {
                                let bg = if active {
                                    acc
                                } else {
                                    settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xe2, 0xe4, 0xea))
                                };
                                let fg = if active {
                                    Color32::WHITE
                                } else {
                                    settings_color(ctx, Color32::from_rgb(225, 225, 228), Color32::from_rgb(36, 38, 44))
                                };
                                let label_tr = crate::locale::tx(label);
                                let galley_w = ui.fonts(|f| f.layout_no_wrap(label_tr.clone(), egui::FontId::proportional(11.5), fg).size().x);
                                let w = (galley_w + 22.0).max(52.0);
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 26.0), egui::Sense::click());
                                let fill = if resp.hovered() && !active {
                                    settings_color(ctx, Color32::from_rgb(0x3f, 0x3f, 0x42), Color32::from_rgb(0xd6, 0xd9, 0xe2))
                                } else {
                                    bg
                                };
                                ui.painter().rect_filled(rect, 4.0, fill);
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label_tr, egui::FontId::proportional(11.5), fg);
                                resp
                            };
                            let draw_source_pill = |ui: &mut egui::Ui, is_mirror: bool| {
                                let label = if is_mirror { "手机镜像" } else { "电脑通知" };
                                let (bg_col, fg_col) = if is_mirror {
                                    (
                                        settings_color(ctx, Color32::from_rgba_unmultiplied(16, 185, 129, 44), Color32::from_rgba_unmultiplied(16, 185, 129, 32)),
                                        settings_color(ctx, Color32::from_rgb(110, 231, 183), Color32::from_rgb(5, 122, 85)),
                                    )
                                } else {
                                    (
                                        settings_color(ctx, Color32::from_rgba_unmultiplied(96, 165, 250, 38), Color32::from_rgba_unmultiplied(59, 130, 246, 26)),
                                        settings_color(ctx, Color32::from_rgb(147, 197, 253), Color32::from_rgb(29, 78, 216)),
                                    )
                                };
                                let label_tr = crate::locale::tx(label);
                                let pw = (ui.fonts(|f| f.layout_no_wrap(label_tr.clone(), egui::FontId::proportional(10.0), fg_col).size().x) + 12.0).max(54.0);
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(pw, 18.0), egui::Sense::hover());
                                ui.painter().rect_filled(rect, 4.0, bg_col);
                                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label_tr, egui::FontId::proportional(10.0), fg_col);
                            };

                            // ── 1.5) 来源筛选条：全部 / 电脑通知 / 手机镜像 ──
                            let all_total = pc_total + mirror_total;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                for (mode_id, mode_label) in [
                                    (0u8, format!("全部来源 ({all_total})")),
                                    (1u8, format!("电脑通知 ({pc_total})")),
                                    (2u8, format!("手机镜像 ({mirror_total})")),
                                ] {
                                    if draw_filter_chip(ui, &mode_label, src_mode == mode_id).clicked() && src_mode != mode_id {
                                        src_mode = mode_id;
                                        sel_filter.clear();
                                        ui.data_mut(|d| {
                                            d.insert_temp(src_mode_id, src_mode);
                                            d.insert_temp(sel_filter_id, sel_filter.clone());
                                        });
                                    }
                                }
                            });
                            ui.add_space(6.0);

                            // ── 2) 按软件分类筛选栏 ──
                            let total_cnt: usize = groups.iter().map(|g| g.records.len()).sum();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                if draw_filter_chip(ui, &format!("全部 ({total_cnt})"), sel_filter.is_empty()).clicked() {
                                    sel_filter.clear();
                                    ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                }
                                for g in &groups {
                                    let active = sel_filter == g.key;
                                    let src_short = if g.is_mirror { "手机" } else { "电脑" };
                                    if draw_filter_chip(ui, &format!("{}·{src_short} ({})", g.label, g.records.len()), active).clicked() {
                                        sel_filter = if active { String::new() } else { g.key.clone() };
                                        ui.data_mut(|d| d.insert_temp(sel_filter_id, sel_filter.clone()));
                                    }
                                }
                            });
                            ui.add_space(10.0);

                            let mut remove_single: Option<(String, i64, String)> = None;
                            let mut remove_group_key: Option<String> = None;

                            if groups.is_empty() {
                                settings_card(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(if src_mode == 2 {
                                                "暂无手机镜像通知记录"
                                            } else {
                                                "暂无电脑通知记录"
                                            }))
                                            .size(13.5)
                                            .strong(),
                                        );
                                        ui.add_space(14.0);
                                    });
                                });
                            }

                            for g in groups {
                                if !sel_filter.is_empty() && g.key != sel_filter {
                                    continue;
                                }
                                let Some(first) = g.records.first() else { continue };
                                let exp_id = egui::Id::new(("win11_notif_group_exp", &g.key));
                                let mut expanded = ui.data(|d| d.get_temp::<bool>(exp_id)).unwrap_or(!sel_filter.is_empty());
                                let rest_count = g.records.len().saturating_sub(1);
                                let exp_anim = if cfg!(test) {
                                    if expanded { 1.0 } else { 0.0 }
                                } else {
                                    ctx.animate_bool_with_time(exp_id.with("rb-notif-acc"), expanded, 0.28)
                                };
                                if !cfg!(test) && exp_anim > 0.002 && exp_anim < 0.998 {
                                    ctx.request_repaint();
                                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_child_busy"), true));
                                }

                                settings_card(ui, |ui| {
                                    let row_w = layout_avail_w(ui).max(160.0);
                                    ui.set_width(row_w);
                                    ui.set_max_width(row_w);
                                    ui.spacing_mut().item_spacing.y = 0.0;

                                    // 软件分类头行：应用图标 + 软件名称 + 来源标签 + 数量标签 + 右侧「展开/收起」+「清除该软件」
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (badge_r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                                        draw_notif_app_icon(ui, badge_r, &first.app_id, &g.label, &first.title, acc);
                                        ui.label(
                                            egui::RichText::new(&g.label)
                                                .size(14.5)
                                                .strong()
                                                .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(24, 26, 32))),
                                        );
                                        draw_source_pill(ui, g.is_mirror);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx(&format!("{} 条", g.records.len())))
                                                .size(11.5)
                                                .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(105))),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let grp_x = egui::Button::new(
                                                egui::RichText::new(crate::locale::tx("清空")).size(11.5).color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(90))),
                                            )
                                            .fill(settings_color(ctx, Color32::from_rgb(0x33, 0x33, 0x33), Color32::from_rgb(0xe2, 0xe4, 0xea)))
                                            .stroke(egui::Stroke::NONE)
                                            .corner_radius(4.0);
                                            if ui.add_sized([44.0, 22.0], grp_x).clicked() {
                                                remove_group_key = Some(g.key.clone());
                                            }
                                            if rest_count > 0 {
                                                let pill_label = if expanded {
                                                    "收起".to_owned()
                                                } else {
                                                    format!("展开全部 (+{rest_count})")
                                                };
                                                let pill_label_tr = crate::locale::tx(&pill_label);
                                                let pw = (ui.fonts(|f| f.layout_no_wrap(pill_label_tr.clone(), egui::FontId::proportional(11.0), Color32::WHITE).size().x) + 18.0).max(54.0);
                                                let (p_rect, p_resp) = ui.allocate_exact_size(egui::vec2(pw, 22.0), egui::Sense::click());
                                                let p_fill = if p_resp.hovered() {
                                                    settings_color(ctx, Color32::from_rgb(70, 72, 80), Color32::from_rgb(214, 218, 226))
                                                } else {
                                                    settings_color(ctx, Color32::from_rgb(54, 56, 62), Color32::from_rgb(228, 230, 236))
                                                };
                                                ui.painter().rect_filled(p_rect, 4.0, p_fill);
                                                ui.painter().text(
                                                    p_rect.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    pill_label_tr,
                                                    egui::FontId::proportional(11.0),
                                                    settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41)),
                                                );
                                                if p_resp.clicked() {
                                                    expanded = !expanded;
                                                    ui.data_mut(|d| d.insert_temp(exp_id, expanded));
                                                }
                                            }
                                        });
                                    });
                                    ui.add_space(6.0);
                                    crate::extras::twinkle_card_break(ui);

                                    let draw_notif_record_row = |ui: &mut egui::Ui, r_idx: usize, record: &crate::model::NotificationRecord, remove_single: &mut Option<(String, i64, String)>| {
                                        let detail_id = egui::Id::new(("win11_notif_detail", &g.key, record.at, r_idx));
                                        let mut show_full = ui.data(|d| d.get_temp::<bool>(detail_id)).unwrap_or(false);
                                        let time_str = chrono::DateTime::from_timestamp(record.at, 0)
                                            .map(|t| t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                                            .unwrap_or_else(|| "刚刚".to_owned());
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 10.0;
                                            let (av_r, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                                            draw_notif_app_icon(ui, av_r, &record.app_id, &record.app_name, &record.title, acc);
                                            ui.vertical(|ui| {
                                                let text_col_w = (row_w - 36.0).max(80.0);
                                                ui.set_max_width(text_col_w);
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                let title_w = (row_w - 86.0).max(60.0);
                                                ui.horizontal(|ui| {
                                                    ui.set_max_width(text_col_w);
                                                    let max_chars = (title_w / 12.0).floor() as usize;
                                                    let display_title = if record.title.chars().count() > max_chars.max(4) {
                                                        format!("{}…", record.title.chars().take(max_chars.max(4) - 1).collect::<String>())
                                                    } else {
                                                        record.title.clone()
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(display_title)
                                                            .size(13.0)
                                                            .strong()
                                                            .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(22, 24, 30))),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(time_str)
                                                            .size(10.8)
                                                            .color(settings_color(ctx, Color32::from_gray(155), Color32::from_gray(110))),
                                                    );
                                                    draw_source_pill(ui, crate::pages::is_mirrored_notification_record(record));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        ui.spacing_mut().item_spacing.x = 2.0;
                                                        let del_btn = egui::Button::new(
                                                            egui::RichText::new("×")
                                                                .size(13.0)
                                                                .color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(85))),
                                                        )
                                                        .fill(Color32::TRANSPARENT)
                                                        .stroke(egui::Stroke::NONE);
                                                        if ui.add_sized([20.0, 18.0], del_btn).clicked() {
                                                            *remove_single = Some((record.app_id.clone(), record.at, record.title.clone()));
                                                        }
                                                        if record.body.chars().count() > 68 {
                                                            let more_btn = egui::Button::new(
                                                                egui::RichText::new(crate::locale::tx(if show_full { "收起" } else { "···" }))
                                                                    .size(11.5)
                                                                    .color(settings_color(ctx, Color32::from_gray(190), Color32::from_gray(85))),
                                                            )
                                                            .fill(Color32::TRANSPARENT)
                                                            .stroke(egui::Stroke::NONE);
                                                            if ui.add_sized([26.0, 18.0], more_btn).clicked() {
                                                                show_full = !show_full;
                                                                ui.data_mut(|d| d.insert_temp(detail_id, show_full));
                                                            }
                                                        }
                                                    });
                                                });
                                                if !record.body.is_empty() {
                                                    let body_str = if show_full || record.body.chars().count() <= 68 {
                                                        record.body.clone()
                                                    } else {
                                                        let s: String = record.body.chars().take(68).collect();
                                                        format!("{s}…")
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(body_str)
                                                                .size(11.5)
                                                                .color(settings_color(ctx, Color32::from_gray(192), Color32::from_gray(85))),
                                                        )
                                                        .wrap(),
                                                    );
                                                }
                                            });
                                        });
                                        ui.add_space(8.0);
                                    };

                                    draw_notif_record_row(ui, 0, first, &mut remove_single);

                                    if rest_count > 0 && exp_anim > 0.002 {
                                        let ease = if cfg!(test) {
                                            1.0
                                        } else {
                                            1.0 - (1.0 - exp_anim).powi(3)
                                        };
                                        let h_id = exp_id.with("rb-notif-acc-h");
                                        let cached_h = ui.data(|d| d.get_temp::<f32>(h_id))
                                            .unwrap_or_else(|| (rest_count as f32 * 56.0).clamp(48.0, 640.0));
                                        let vis_h = (cached_h * ease).max(1.0);
                                        let outer_min = ui.cursor().min;
                                        let clip_r = egui::Rect::from_min_size(outer_min, egui::vec2(row_w, vis_h))
                                            .intersect(ui.clip_rect());
                                        let trans_y = if ease < 0.999 { -14.0 * (1.0 - ease) } else { 0.0 };
                                        let content_max = egui::Rect::from_min_size(
                                            egui::pos2(outer_min.x, outer_min.y + trans_y),
                                            egui::vec2(row_w, 4096.0),
                                        );
                                        let mut child_ui = ui.new_child(
                                            egui::UiBuilder::new()
                                                .max_rect(content_max)
                                                .layout(egui::Layout::top_down(egui::Align::Min)),
                                        );
                                        child_ui.set_clip_rect(clip_r);
                                        child_ui.set_width(row_w);
                                        child_ui.set_max_width(row_w);
                                        if ease < 0.999 {
                                            child_ui.multiply_opacity(ease);
                                        }
                                        let y0 = child_ui.cursor().top();
                                        for (idx_off, record) in g.records.iter().skip(1).enumerate() {
                                            crate::extras::twinkle_card_break(&mut child_ui);
                                            draw_notif_record_row(&mut child_ui, idx_off + 1, record, &mut remove_single);
                                        }
                                        let measured_h = (child_ui.cursor().top() - y0).max(1.0);
                                        ui.data_mut(|d| d.insert_temp(h_id, measured_h));
                                        ui.allocate_space(egui::vec2(row_w, if ease >= 0.999 { measured_h } else { vis_h }));
                                    }
                                });
                                ui.add_space(8.0);
                            }

                            if let Some((aid, at, title)) = remove_single {
                                if let Some(pos) = self
                                    .notification_log
                                    .items
                                    .iter()
                                    .position(|x| x.app_id == aid && x.at == at && x.title == title)
                                {
                                    self.notification_log.items.remove(pos);
                                    self.notification_log.save();
                                }
                            }
                            if let Some(rm_key) = remove_group_key {
                                self.notification_log.items.retain(|x| {
                                    let is_m = crate::pages::is_mirrored_notification_record(x);
                                    let gk = format!("{}:{}", if is_m { "mirror" } else { "pc" }, notif_software_info(x).0);
                                    gk != rm_key
                                });
                                self.notification_log.save();
                            }
                        }
                    }
                    11=>{
                        self.quota_settings(ui);
                        #[cfg(feature="sdk-js")]
                        {
                            let q_on = self.module_on(crate::app::QUOTA_PAGE);
                            self.plugins.settings(ui, "quota", q_on);
                        }
                    }
                    10=>{
                        settings_label(ui,"收起态常驻元素排列与显隐");
                        settings_card(ui,|ui|self.resident_order_settings(ui));
                        if !cfg!(test) {
                            settings_label(ui, "底部标签与导航");
                            settings_card(ui, |ui| {
                                let active_pages: Vec<usize> = self.active_page_order();
                                let preview_accents: Vec<Color32> = active_pages
                                    .iter()
                                    .take(10)
                                    .map(|&p| self.page_accent_color(p))
                                    .collect();
                                let mut mcfg_nav = crate::auralsle_ai_status::config::get();
                                let prev_nav = (
                                    mcfg_nav.nav_bar_style,
                                    mcfg_nav.expanded_top_drawer,
                                    mcfg_nav.nav_badge_pos,
                                    mcfg_nav.hide_nav_arrows,
                                );
                                let avail_w = layout_avail_w(ui).max(200.0);
                                let acc = if cfg!(test) {
                                    Color32::from_rgb(56, 189, 248)
                                } else {
                                    crate::auralsle_ai_status::plugins::active_accent_color()
                                };
                                let dark = ctx.style().visuals.dark_mode;
                                let gap = 10.0_f32;
                                let three_cols = avail_w >= 540.0;
                                let two_cols = avail_w >= 380.0;
                                let card_w = if three_cols {
                                    ((avail_w - gap * 2.0) / 3.0).floor().max(150.0)
                                } else if two_cols {
                                    ((avail_w - gap) * 0.5).floor().max(150.0)
                                } else {
                                    avail_w
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("底部标签样式"))
                                            .size(13.0)
                                            .strong()
                                            .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(24, 28, 36))),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("实时同步当前岛体皮肤与页签，点击卡片直接切换"))
                                            .size(11.0)
                                            .color(settings_color(ctx, Color32::from_gray(158), Color32::from_rgb(100, 106, 118))),
                                    );
                                });
                                ui.add_space(8.0);
                                let skin_theme = current_settings_skin_theme(ctx);
                                let draw_nav_preview = |ui: &mut egui::Ui, mode: u8, selected: bool, title: &str, desc: &str| -> bool {
                                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(card_w, 88.0), egui::Sense::click());
                                    let bg = if dark {
                                        if selected {
                                            crate::paint::mix(skin_theme.bg_ctrl, acc, 0.14)
                                        } else {
                                            Color32::from_rgb(0x24, 0x24, 0x26)
                                        }
                                    } else if selected {
                                        crate::paint::mix(Color32::WHITE, acc, 0.10)
                                    } else {
                                        Color32::from_rgb(0xF6, 0xF7, 0xFA)
                                    };
                                    let stroke_col = if selected {
                                        acc
                                    } else if resp.hovered() {
                                        settings_color(ctx, Color32::from_gray(88), Color32::from_gray(170))
                                    } else {
                                        settings_color(ctx, Color32::from_rgb(0x36, 0x36, 0x38), Color32::from_rgb(0xDC, 0xDF, 0xE6))
                                    };
                                    ui.painter().rect(
                                        rect,
                                        10.0,
                                        bg,
                                        egui::Stroke::new(if selected { 1.5 } else { 1.0_f32 }, stroke_col),
                                        egui::StrokeKind::Inside,
                                    );
                                    if selected {
                                        let chk_c = egui::pos2(rect.right() - 15.0, rect.top() + 15.0);
                                        ui.painter().circle_filled(chk_c, 7.5, acc);
                                        ui.painter().line_segment(
                                            [chk_c + egui::vec2(-3.2, 0.1), chk_c + egui::vec2(-0.8, 2.5)],
                                            egui::Stroke::new(1.5_f32, Color32::WHITE),
                                        );
                                        ui.painter().line_segment(
                                            [chk_c + egui::vec2(-0.8, 2.5), chk_c + egui::vec2(3.5, -2.5)],
                                            egui::Stroke::new(1.5_f32, Color32::WHITE),
                                        );
                                    }
                                    let title_col = settings_color(ctx, Color32::from_gray(238), Color32::from_rgb(24, 28, 36));
                                    let desc_col = settings_color(ctx, Color32::from_gray(160), Color32::from_rgb(100, 106, 118));
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 10.0),
                                        egui::Align2::LEFT_TOP,
                                        crate::locale::tx(title),
                                        egui::FontId::proportional(12.2),
                                        title_col,
                                    );
                                    ui.painter().text(
                                        egui::pos2(rect.left() + 12.0, rect.top() + 28.0),
                                        egui::Align2::LEFT_TOP,
                                        crate::locale::tx(desc),
                                        egui::FontId::proportional(10.0),
                                        desc_col,
                                    );
                                    // 1:1 真实岛体材质与底部导航预览条
                                    let island_r = egui::Rect::from_min_max(
                                        egui::pos2(rect.left() + 10.0, rect.bottom() - 36.0),
                                        egui::pos2(rect.right() - 10.0, rect.bottom() - 10.0),
                                    );
                                    self.paint_preview_island_body(ui.painter(), island_r, true, 1.0);
                                    let cy = island_r.center().y;
                                    let ptr_hover = resp.hover_pos();
                                    let drawer_style = self.top_drawer_style();
                                    if mode == 3 {
                                        let demo_pages: Vec<usize> = if active_pages.is_empty() {
                                            vec![0, 1, 2, 3, 4]
                                        } else {
                                            active_pages.clone()
                                        };
                                        let len = demo_pages.len();
                                        let idx_id = egui::Id::new("settings_nav_style3_preview_idx");
                                        let mut target_idx = ui.data(|d| d.get_temp::<f32>(idx_id)).unwrap_or(0.0);
                                        if resp.hovered() {
                                            let wheel = ui.ctx().input(|i| i.raw_scroll_delta.x - i.raw_scroll_delta.y);
                                            if wheel.abs() >= 18.0 {
                                                target_idx += if wheel > 0.0 { 1.0 } else { -1.0 };
                                                ui.data_mut(|d| d.insert_temp(idx_id, target_idx));
                                            }
                                        }
                                        let vis_idx = ui.ctx().animate_value_with_time(idx_id.with("vis"), target_idx, 0.22);
                                        if (vis_idx - target_idx).abs() > 0.005 {
                                            ui.ctx().request_repaint();
                                        }
                                        let center_x = island_r.center().x;
                                        let clip_r = island_r.shrink2(egui::vec2(6.0, 0.0));
                                        let cp = ui.painter().with_clip_rect(clip_r);
                                        let half_w = clip_r.width() * 0.5;
                                        let slot_step = 48.0_f32;
                                        let center_slot = vis_idx.round() as isize;
                                        let center_page = demo_pages[center_slot.rem_euclid(len as isize) as usize];
                                        let center_lbl = self.tab_short_label_for(center_page);
                                        let center_acc = self.page_accent_color(center_page);
                                        let lbl_font = crate::theme::font(8.8, crate::theme::W::Bold);
                                        let center_tw = cp.layout_no_wrap(center_lbl.clone(), lbl_font.clone(), Color32::WHITE).size().x;
                                        let ring_w = (center_tw + 18.0).clamp(38.0, 74.0);
                                        let ring_r = egui::Rect::from_center_size(egui::pos2(center_x, cy), egui::vec2(ring_w, 17.0));
                                        // 与真实岛体一致：仅描边空心果冻框，无填充色
                                        cp.rect_stroke(
                                            ring_r,
                                            8.5,
                                            egui::Stroke::new(1.15_f32, Color32::from_rgba_unmultiplied(center_acc.r(), center_acc.g(), center_acc.b(), 235)),
                                            egui::StrokeKind::Inside,
                                        );
                                        for offset in -3isize..=3 {
                                            let slot = center_slot + offset;
                                            let p_idx = slot.rem_euclid(len as isize) as usize;
                                            let p = demo_pages[p_idx];
                                            let rel = slot as f32 - vis_idx;
                                            let item_cx = center_x + rel * slot_step;
                                            let dist = (item_cx - center_x).abs();
                                            if dist > half_w + 16.0 {
                                                continue;
                                            }
                                            let edge_a = ((half_w - dist + 8.0) / 34.0).clamp(0.0, 1.0);
                                            if edge_a <= 0.03 {
                                                continue;
                                            }
                                            let focus = (1.0 - rel.abs()).clamp(0.0, 1.0);
                                            let lbl = self.tab_short_label_for(p);
                                            let font = crate::theme::font(8.6, if focus > 0.5 { crate::theme::W::Bold } else { crate::theme::W::Semibold });
                                            let tw = cp.layout_no_wrap(lbl.clone(), font.clone(), Color32::WHITE).size().x;
                                            let content_w = 4.6 + 4.0 + tw;
                                            let start_x = item_cx - content_w * 0.5;
                                            let item_acc = self.page_accent_color(p);
                                            let alpha_mul = edge_a * (0.62 + 0.38 * focus);
                                            let dot_r = 1.9 + 0.7 * focus;
                                            cp.circle_filled(
                                                egui::pos2(start_x + 2.3, cy - 0.4 * focus),
                                                dot_r,
                                                Color32::from_rgba_unmultiplied(item_acc.r(), item_acc.g(), item_acc.b(), (255.0 * alpha_mul) as u8),
                                            );
                                            let base_fg = if focus > 0.5 { drawer_style.text_active } else { drawer_style.text_idle };
                                            let fg = Color32::from_rgba_unmultiplied(
                                                base_fg.r(),
                                                base_fg.g(),
                                                base_fg.b(),
                                                ((base_fg.a() as f32) * alpha_mul).round() as u8,
                                            );
                                            cp.text(
                                                egui::pos2(start_x + 8.6, cy - 0.4 * focus),
                                                egui::Align2::LEFT_CENTER,
                                                lbl,
                                                font,
                                                fg,
                                            );
                                        }
                                    } else {
                                        let count = preview_accents.len().clamp(5, 9);
                                        let active_idx = 2usize.min(count - 1);
                                        let dot_gap = if mode == 1 { 4.2_f32 } else { 5.2_f32 };
                                        let mut widths = Vec::with_capacity(count);
                                        let mut total_dots_w = 0.0_f32;
                                        for i in 0..count {
                                            let w = if mode == 1 {
                                                if i == active_idx { 16.0 } else { 4.0 }
                                            } else if i == active_idx {
                                                18.0
                                            } else {
                                                10.0
                                            };
                                            total_dots_w += w;
                                            widths.push(w);
                                        }
                                        total_dots_w += dot_gap * (count as f32 - 1.0);
                                        let mut x = island_r.center().x - total_dots_w * 0.5;
                                        let near_strip = ptr_hover.is_some_and(|pt| island_r.expand(6.0).contains(pt));
                                        for i in 0..count {
                                            let is_cur = i == active_idx;
                                            let base_w = widths[i];
                                            let dot_cx = x + base_w * 0.5;
                                            let dock_mag = if near_strip {
                                                let dx = (ptr_hover.unwrap().x - dot_cx).abs();
                                                (-(dx * dx) / (2.0 * 14.0 * 14.0)).exp()
                                            } else {
                                                0.0
                                            };
                                            let w = base_w * (1.0 + if mode == 1 { 0.42 } else { 0.20 } * dock_mag);
                                            let base_h = if mode == 1 { 4.0 } else if is_cur { 8.2 } else { 6.0 };
                                            let h = base_h * (1.0 + if mode == 1 { 0.58 } else { 0.16 } * dock_mag);
                                            let lift = if mode == 1 { -2.8 } else { -2.0 } * dock_mag;
                                            let dr = egui::Rect::from_center_size(egui::pos2(dot_cx, cy + lift), egui::vec2(w, h));
                                            if mode == 1 {
                                                let t = (if is_cur { 1.0 } else { 0.0 } + dock_mag * 0.65).clamp(0.0, 1.0);
                                                let col = crate::paint::mix(Color32::from_rgb(92, 92, 96), Color32::WHITE, t);
                                                ui.painter().rect_filled(dr, h * 0.5, col);
                                            } else {
                                                let c_rgb = *preview_accents.get(i).unwrap_or(&acc);
                                                let col = if is_cur || dock_mag > 0.35 {
                                                    c_rgb
                                                } else {
                                                    crate::paint::mix(c_rgb, Color32::from_rgb(148, 152, 164), 0.18).gamma_multiply(0.86)
                                                };
                                                if is_cur || dock_mag > 0.3 {
                                                    let glow_a = ((if is_cur { 0.42 } else { 0.0 } + dock_mag * 0.22).clamp(0.0, 0.55) * 255.0) as u8;
                                                    ui.painter().rect_stroke(
                                                        dr.expand(1.1),
                                                        (h + 2.2) * 0.5,
                                                        egui::Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(c_rgb.r(), c_rgb.g(), c_rgb.b(), glow_a)),
                                                        egui::StrokeKind::Outside,
                                                    );
                                                }
                                                ui.painter().rect_filled(dr, h * 0.5, col);
                                            }
                                            x += base_w + dot_gap;
                                        }
                                    }
                                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                                };
                                let cur_nav_style = mcfg_nav.nav_bar_style;
                                if three_cols {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "极简白胶囊当前页 · 悬停放大") {
                                            mcfg_nav.nav_bar_style = 1;
                                        }
                                        if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩主题灯 · 柔光外环") {
                                            mcfg_nav.nav_bar_style = 2;
                                        }
                                        if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "居中空心果冻框 · 滚轮循环切页") {
                                            mcfg_nav.nav_bar_style = 3;
                                        }
                                    });
                                } else if two_cols {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "极简白胶囊当前页 · 悬停放大") {
                                            mcfg_nav.nav_bar_style = 1;
                                        }
                                        if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩主题灯 · 柔光外环") {
                                            mcfg_nav.nav_bar_style = 2;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "居中空心果冻框 · 滚轮循环切页") {
                                        mcfg_nav.nav_bar_style = 3;
                                    }
                                } else {
                                    if draw_nav_preview(ui, 1, cur_nav_style == 1, "样式 1 · 经典纯白", "极简白胶囊当前页 · 悬停放大") {
                                        mcfg_nav.nav_bar_style = 1;
                                    }
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 2, cur_nav_style == 2, "样式 2 · 主题彩灯", "多彩主题灯 · 柔光外环") {
                                        mcfg_nav.nav_bar_style = 2;
                                    }
                                    ui.add_space(6.0);
                                    if draw_nav_preview(ui, 3, cur_nav_style == 3, "样式 3 · 紧凑页签", "居中空心果冻框 · 滚轮循环切页") {
                                        mcfg_nav.nav_bar_style = 3;
                                    }
                                }
                                if mcfg_nav.nav_bar_style != 3 {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "悬浮页名位置", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_nav.nav_badge_pos,
                                            &[
                                                (0u8, "指示点上方"),
                                                (1u8, "底栏右侧留白区"),
                                            ],
                                            118.0,
                                        );
                                    });
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "顶栏标题悬浮切换抽屉",
                                    "点击展开岛左上角标题弹出页面抽屉",
                                    &mut mcfg_nav.expanded_top_drawer,
                                );
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "隐藏左右切页箭头",
                                    "支持滚轮、方向键及底部导航切换",
                                    &mut mcfg_nav.hide_nav_arrows,
                                );
                                #[cfg(feature="sdk-js")]
                                if self.plugins.page_shortcut_settings(ui, &mut self.settings.show_page_shortcuts, &mut self.settings.hide_page_arrows) {
                                    twinkle_card_break(ui);
                                }
                                if (
                                    mcfg_nav.nav_bar_style,
                                    mcfg_nav.expanded_top_drawer,
                                    mcfg_nav.nav_badge_pos,
                                    mcfg_nav.hide_nav_arrows,
                                ) != prev_nav
                                {
                                    let ns = mcfg_nav.nav_bar_style;
                                    let etd = mcfg_nav.expanded_top_drawer;
                                    let np = mcfg_nav.nav_badge_pos;
                                    let ha = mcfg_nav.hide_nav_arrows;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.nav_bar_style = ns;
                                        c.expanded_bottom_tabs = ns == 3;
                                        c.expanded_top_drawer = etd;
                                        c.nav_badge_pos = np;
                                        c.hide_nav_arrows = ha;
                                    });
                                }
                            });
                        }
                        #[cfg(feature="sdk-js")] self.plugins.settings(ui, "pages", true);
                        if !cfg!(test) {
                            settings_label(ui, "快捷页面预设");
                            settings_card(ui, |ui| {
                                let mut mcfg_pre = crate::auralsle_ai_status::config::get();
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("一键应用常见工作流页面组合与推荐排序，联动开启所需功能模块，应用后仍可自由增删与拖拽排序"))
                                        .size(11.5)
                                        .color(ui.visuals().weak_text_color()),
                                );
                                ui.add_space(6.0);
                                let mut clicked_preset: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                    for &(pid, pname, pdesc, _) in &ISLAND_PAGE_PRESETS {
                                        let active = matches_island_page_preset(
                                            pid,
                                            &mcfg_pre,
                                            &self.settings.visible_pages,
                                            self.settings.clipboard_history,
                                        );
                                        if twinkle_button(ui, pname, active)
                                            .on_hover_text(crate::locale::tx(pdesc))
                                            .clicked()
                                        {
                                            clicked_preset = Some(pid);
                                        }
                                    }
                                });
                                if let Some(pid) = clicked_preset {
                                    apply_island_page_preset(
                                        pid,
                                        &mut mcfg_pre,
                                        &mut self.settings.visible_pages,
                                        &mut self.settings.page_order,
                                        &mut self.settings.clipboard_history,
                                    );
                                    if self.settings.clipboard_history {
                                        self.clipboard.set_enabled(true);
                                    }
                                    crate::auralsle_ai_status::config::update(|c| *c = mcfg_pre);
                                    self.settings.save();
                                    let pname = ISLAND_PAGE_PRESETS.get(pid).map(|p| p.1).unwrap_or("");
                                    self.say(format!("{} {}", crate::locale::tx("已应用页面预设："), crate::locale::tx(pname)));
                                    ctx.request_repaint();
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            });
                        }
                        settings_label(ui,"展开态功能页面");
                        settings_card(ui,|ui|{
                            let descriptions=["音乐播放控制、封面流光与同步歌词","番茄钟专注与休息计时","每日饮水进度记录与定时提醒",if cfg!(test) { "临时文件收纳架与历史剪贴板" } else { "临时文件拖放收纳架" },"待办任务清单与到期提醒","邮箱新邮件摘要与验证码一键复制","AI 服务剩余额度与多账号切换","月历视图、课程表与工作日程","AI 助手实时工作阶段与完成提醒","硬件性能、电源、时间与课表定制组件"];
                            // [窄宽排版] 这行原来是 `ui.available_width()`（窄窗会虚胖成 900+），
                            // 于是每张行卡都按虚胖宽度铺、整排被窗口右缘裁掉（图三）。
                            let row_w = layout_avail_w(ui);
                            if cfg!(test) {
                                #[cfg(feature = "sdk-js")]
                                if self.plugins.page_shortcut_settings(ui, &mut self.settings.show_page_shortcuts, &mut self.settings.hide_page_arrows) {
                                    twinkle_card_break(ui);
                                }
                                use crate::model::OrderedPage;
                                #[derive(Clone)]
                                struct PageDrag(egui::Id);
                                #[cfg(feature = "sdk-js")]
                                let plugins: Vec<_> = self.plugins.independent_status_page_preferences()
                                    .filter(|(_, _, enabled, _)| *enabled)
                                    .map(|(id, _, _, _)| id.to_owned()).collect();
                                #[cfg(not(feature = "sdk-js"))]
                                let plugins: Vec<String> = Vec::new();
                                let builtin = self.settings.page_order;
                                let saved_plugins = self.settings.plugin_page_order.clone();
                                let mut order: Vec<_> = crate::model::ordered_pages(&builtin, &saved_plugins, plugins.iter().map(String::as_str)).collect();
                                let rows: Vec<_> = order.iter().copied().enumerate().filter(|(_, page)| match page {
                                    OrderedPage::Builtin(_) => true,
                                    OrderedPage::Plugin(id) => plugins.iter().any(|installed| installed == id),
                                }).collect();
                                let drag_index = |payload: &PageDrag| rows.iter().find_map(|(index, page)| {
                                    (egui::Id::new(page) == payload.0).then_some(*index)
                                });
                                let mut movement = None;
                                let mut jump: Option<(usize, Option<usize>)> = None;
                                let mut nav_route = None;
                                for (row_index, &(index, page)) in rows.iter().enumerate() {
                                    if row_index > 0 { twinkle_card_break(ui); }
                                    let row = ui.push_id(("page-order", page), |ui| ui.horizontal(|ui| {
                                        ui.set_max_width(row_w);
                                        let (rect, handle) = ui.allocate_exact_size(egui::vec2(20.0, 40.0), egui::Sense::drag());
                                        for x in [-3.0, 3.0] {
                                            for y in [-6.0, 0.0, 6.0] {
                                                ui.painter().circle_filled(rect.center() + egui::vec2(x, y), 1.4, settings_color(ctx, Color32::from_gray(155), Color32::from_gray(100)));
                                            }
                                        }
                                        handle.on_hover_cursor(egui::CursorIcon::Grab).dnd_set_drag_payload(PageDrag(egui::Id::new(page)));
                                        match page {
                                            OrderedPage::Builtin(page) => {
                                                let mut visible = self.settings.visible_pages[page];
                                                let hidden = self.settings.hidden_settings_pages[page];
                                                let can_disable = !visible || self.settings.visible_pages.iter().filter(|enabled| **enabled).count() > 1;
                                                let jump_w = 58.0;
                                                let text_w = (ui.available_width() - jump_w - SETTINGS_SWITCH_W - PAGE_VISIBILITY_ACTION_WIDTH - 3.0 * ui.spacing().item_spacing.x).max(40.0);
                                                ui.vertical(|ui| {
                                                    ui.set_width(text_w);
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    if ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(PAGE_NAMES[page])
                                                                    .size(13.0)
                                                                    .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
                                                            )
                                                            .wrap()
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                        .clicked()
                                                    {
                                                        jump = Some(page_jump_target(page));
                                                    }
                                                    if !descriptions[page].is_empty() {
                                                        ui.add(egui::Label::new(egui::RichText::new(descriptions[page]).size(11.5).color(settings_color(ctx, Color32::from_gray(185), Color32::from_gray(82)))).wrap());
                                                    }
                                                });
                                                ui.add_enabled_ui(can_disable, |ui| switch(ui, &mut visible));
                                                let change_hidden = page_visibility_action(ui, visible, hidden, can_disable);
                                                if ui
                                                    .add_sized([jump_w, 26.0], egui::Button::new(egui::RichText::new(crate::locale::tx("设置 ›")).size(12.0)).frame(false))
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(crate::locale::tx(&format!("打开「{}」设置", PAGE_NAMES[page])))
                                                    .clicked()
                                                {
                                                    jump = Some(page_jump_target(page));
                                                }
                                                if change_hidden {
                                                    self.set_page_settings_hidden(page, !hidden);
                                                } else if visible != self.settings.visible_pages[page] {
                                                    self.set_page_visible(page, visible);
                                                    ctx.request_repaint();
                                                }
                                            }
                                            OrderedPage::Plugin(_id) => {
                                                #[cfg(feature = "sdk-js")]
                                                if let Some(route) = self.plugins.status_page_settings(ui, _id) {
                                                    nav_route = Some(route);
                                                }
                                            }
                                        }
                                    })).inner.response;
                                    if let Some(from) = row.dnd_hover_payload::<PageDrag>()
                                        .and_then(|payload| drag_index(&payload)).filter(|from| *from != index)
                                    {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                        let y = if from < index { row.rect.bottom() } else { row.rect.top() };
                                        ui.painter().line_segment([egui::pos2(row.rect.left(), y), egui::pos2(row.rect.right(), y)], egui::Stroke::new(2.0_f32, Color32::from_rgb(70, 150, 255)));
                                    }
                                    if let Some(from) = row.dnd_release_payload::<PageDrag>().and_then(|payload| drag_index(&payload)) {
                                        movement = Some((from, index));
                                    }
                                }
                                if let Some((tab, sub)) = jump {
                                    self.settings_tab = tab;
                                    #[cfg(feature="sdk-js")] { self.settings_plugin = None; }
                                    if tab == 13 {
                                        self.pending_sysmon_subtab = sub;
                                        if let Some(s) = sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), s));
                                        }
                                    } else if tab == 20 {
                                        if let Some(s) = sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), s));
                                        }
                                    }
                                }
                                #[cfg(feature = "sdk-js")]
                                if let Some(route) = nav_route { self.apply_settings_navigation(ctx, route); }
                                if let Some((from, to)) = movement.filter(|(from, to)| from != to) {
                                    if from < to { order[from..=to].rotate_left(1); }
                                    else { order[to..=from].rotate_right(1); }
                                    self.settings.plugin_page_order.clear();
                                    let mut slot = 0;
                                    for page in order {
                                        match page {
                                            OrderedPage::Builtin(page) => {
                                                self.settings.page_order[slot] = page;
                                                slot += 1;
                                            }
                                            OrderedPage::Plugin(id) => self.settings.plugin_page_order.push((id.to_owned(), slot)),
                                        }
                                    }
                                    ctx.request_repaint();
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                            } else {
                                // 统一将全部内置功能页（0..15）与启用的插件状态页纳入同一套可拖拽排序列表（双向同步 full_page_order / page_order / plugin_page_order）
                                use crate::model::OrderedPage;
                                #[derive(Clone, Copy, PartialEq, Eq, Hash)]
                                struct UnifiedPageDrag(egui::Id);
                                #[derive(Clone, PartialEq, Eq, Hash)]
                                enum UnifiedRow {
                                    Builtin(usize),
                                    Plugin(String),
                                }
                                impl UnifiedRow {
                                    fn dnd_id(&self) -> egui::Id {
                                        match self {
                                            Self::Builtin(p) => egui::Id::new(("rb-builtin", *p)),
                                            Self::Plugin(id) => egui::Id::new(("rb-plugin", id.as_str())),
                                        }
                                    }
                                }

                                let mut mcfg = crate::auralsle_ai_status::config::get();
                                let before_m = mcfg.clone();
                                let mut builtin_order = Vec::with_capacity(crate::app::BUILTIN_PAGE_COUNT);
                                for &p in &mcfg.full_page_order {
                                    if p < crate::app::BUILTIN_PAGE_COUNT && !builtin_order.contains(&p) {
                                        builtin_order.push(p);
                                    }
                                }
                                for &def_p in &[0usize, 1, 2, 3, 12, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 18] {
                                    if !builtin_order.contains(&def_p) {
                                        builtin_order.push(def_p);
                                    }
                                }
                                #[cfg(feature = "sdk-js")]
                                let plugin_ids: Vec<String> = self.plugins.independent_status_page_preferences()
                                    .filter(|(_, _, enabled, _)| *enabled)
                                    .map(|(id, _, _, _)| id.to_owned())
                                    .collect();
                                #[cfg(not(feature = "sdk-js"))]
                                let plugin_ids: Vec<String> = Vec::new();
                                let mut unified_order: Vec<UnifiedRow> = crate::model::ordered_pages(
                                    &builtin_order,
                                    &self.settings.plugin_page_order,
                                    plugin_ids.iter().map(String::as_str),
                                )
                                .filter_map(|p| match p {
                                    OrderedPage::Builtin(page) => Some(UnifiedRow::Builtin(page)),
                                    OrderedPage::Plugin(id) if plugin_ids.iter().any(|k| k == id) => {
                                        Some(UnifiedRow::Plugin(id.to_owned()))
                                    }
                                    OrderedPage::Plugin(_) => None,
                                })
                                .collect();

                                let mut swap_req: Option<(usize, usize)> = None;
                                let mut plugin_route = None;
                                let mut jump: Option<(usize, Option<usize>)> = None;
                                let dragged_id = egui::DragAndDrop::payload::<UnifiedPageDrag>(ctx).map(|p| p.0);
                                let drag_from_idx = dragged_id.and_then(|did| unified_order.iter().position(|x| x.dnd_id() == did));
                                let ptr_pos = ctx.pointer_interact_pos();
                                let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                                let total_enabled = (0..crate::app::BUILTIN_PAGE_COUNT).filter(|&p| self.is_page_currently_visible(p)).count();

                                let skin_t = ctx
                                    .data(|d| d.get_temp::<SettingsSkinTheme>(egui::Id::new("auralsle_settings_skin_theme")))
                                    .unwrap_or_else(|| twinkle_settings_skin(ctx.style().visuals.dark_mode));
                                let avail_grid_w = row_w.min(ui.available_width()).max(200.0);
                                let col_gap = 10.0_f32;
                                let col_count = if avail_grid_w >= 460.0 { 2usize } else { 1usize };
                                let col_w = if col_count == 2 {
                                    ((avail_grid_w - col_gap) * 0.5).floor().max(160.0)
                                } else {
                                    avail_grid_w
                                };
                                let row_pairs = unified_order.len().div_ceil(col_count);
                                for pair_idx in 0..row_pairs {
                                    if pair_idx > 0 {
                                        ui.add_space(6.0);
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.set_max_width(avail_grid_w);
                                        ui.spacing_mut().item_spacing.x = col_gap;
                                        for c_idx in 0..col_count {
                                            let index = pair_idx * col_count + c_idx;
                                            if index >= unified_order.len() {
                                                break;
                                            }
                                            let row_id = unified_order[index].dnd_id();
                                            let is_being_dragged = dragged_id == Some(row_id);
                                            let row_hover = ui.rect_contains_pointer(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(col_w, 46.0)));
                                            let row_fill = if is_being_dragged {
                                                crate::paint::mix(skin_t.bg_card, acc, 0.16)
                                            } else if row_hover {
                                                settings_color(ctx, Color32::from_rgb(0x31, 0x31, 0x31), Color32::from_rgb(0xF5, 0xF5, 0xF7))
                                            } else {
                                                skin_t.bg_card
                                            };
                                            let row_stroke = egui::Stroke::new(
                                                1.0_f32,
                                                if is_being_dragged {
                                                    acc
                                                } else {
                                                    skin_t.border
                                                },
                                            );
                                            let row_frame = egui::Frame::new()
                                                .fill(row_fill)
                                                .stroke(row_stroke)
                                                .corner_radius(TW_CARD_RADIUS)
                                                .inner_margin(egui::Margin::symmetric(8, 5))
                                                .show(ui, |ui| {
                                                    let inner_rw = (col_w - 18.0).max(120.0);
                                                    ui.set_width(inner_rw);
                                                    ui.set_max_width(inner_rw);
                                                    ui.spacing_mut().item_spacing.y = 0.0;
                                                    let row_content = ui.horizontal(|ui| {
                                                        ui.set_width(inner_rw);
                                                        ui.set_max_width(inner_rw);
                                                        ui.spacing_mut().item_spacing.x = 8.0;
                                                        let (slot_r, handle) = ui.allocate_exact_size(egui::vec2(18.0, 36.0), egui::Sense::click_and_drag());
                                                        push_layout_width(ui, CTL_W_STACK, (inner_rw - 26.0).max(96.0));
                                                        match &unified_order[index] {
                                                            UnifiedRow::Builtin(page) => {
                                                                let page = *page;
                                                                let (page_title, page_desc) = match page {
                                                                    9 => ("系统性能", "CPU、GPU、内存、磁盘与网络实时监控"),
                                                                    10 => ("天气", "街道级实况气象、逐时趋势与多日预报"),
                                                                    11 => ("翻译", "多语种互译与剪贴板自动识别"),
                                                                    12 => ("剪贴板", "图文剪贴板历史、搜索备注与一键粘贴"),
                                                                    13 => ("无线设备", "蓝牙、星闪、2.4G 接收器与无线外设电量"),
                                                                    14 => ("亮度", "外接显示器 DDC/CI 与内置屏幕亮度快速调节"),
                                                                    15 => ("笔记本电池", "收起态续航/电量、健康度、容量与 24h 曲线"),
                                                                    16 => ("岛仔小屋", "放大版岛仔养成互动页、亲密度进度与快捷动作"),
                                                                    17 => ("时光岛", "海湾灯塔天气演示、24h 时间轴与日程待办聚合"),
                                                                    18 => ("局域网快传", "同局域网 PC 与手机文件互传、二维码快连与图文剪贴板同步"),
                                                                    p if p < 10 => (PAGE_NAMES[p], descriptions[p]),
                                                                    _ => ("扩展页面", ""),
                                                                };
                                                                let mod_on = cfg!(test) || Self::module_master_enabled_for(&mcfg, page);
                                                                let mut visible = if !mod_on {
                                                                    false
                                                                } else {
                                                                    match page {
                                                                        10 => mcfg.weather_page_visible,
                                                                        11 => mcfg.translate_page_visible,
                                                                        12 => mcfg.clipboard_page_visible && self.settings.clipboard_history,
                                                                        13 => mcfg.device_page_visible && mcfg.show_bt_battery_on_island && (!mcfg.device_auto_hide_when_empty || self.has_connected_wireless_devices()),
                                                                        14 => mcfg.brightness_page_visible,
                                                                        15 => mcfg.notebook_battery_page_visible,
                                                                        16 => mcfg.mod_daozai_house_enabled,
                                                                        17 => mcfg.mod_time_island_enabled,
                                                                        18 => mcfg.lan_share_page_visible,
                                                                        p if p < 10 => self.settings.visible_pages[p],
                                                                        _ => true,
                                                                    }
                                                                };
                                                                let can_change = mod_on && (!visible || total_enabled > 1);
                                                                let shown_desc = if mod_on {
                                                                    page_desc.to_owned()
                                                                } else {
                                                                    format!("{page_desc}（已在「功能模块」中关闭）")
                                                                };
                                                                if setting_row_with_clickable_title(ui, page_title, &shown_desc, &mut visible, can_change) {
                                                                    jump = Some(page_jump_target(page));
                                                                }
                                                                if mod_on {
                                                                    match page {
                                                                        10 => mcfg.weather_page_visible = visible,
                                                                        11 => mcfg.translate_page_visible = visible,
                                                                        12 => {
                                                                            mcfg.clipboard_page_visible = visible;
                                                                            if visible {
                                                                                self.settings.clipboard_history = true;
                                                                                self.clipboard.set_enabled(true);
                                                                            }
                                                                        }
                                                                        13 => {
                                                                            mcfg.device_page_visible = visible;
                                                                            if visible {
                                                                                mcfg.show_bt_battery_on_island = true;
                                                                            }
                                                                        }
                                                                        14 => mcfg.brightness_page_visible = visible,
                                                                        15 => mcfg.notebook_battery_page_visible = visible,
                                                                        16 => mcfg.mod_daozai_house_enabled = visible,
                                                                        17 => mcfg.mod_time_island_enabled = visible,
                                                                        18 => mcfg.lan_share_page_visible = visible,
                                                                        p if p < 10 => {
                                                                            if visible != self.settings.visible_pages[p] {
                                                                                self.set_page_visible(p, visible);
                                                                            }
                                                                        }
                                                                        _ => {}
                                                                    }
                                                                }
                                                            }
                                                            UnifiedRow::Plugin(id) => {
                                                                #[cfg(feature = "sdk-js")]
                                                                if let Some(route) = self.plugins.status_page_settings(ui, id) {
                                                                    plugin_route = Some(route);
                                                                }
                                                                #[cfg(not(feature = "sdk-js"))]
                                                                let _ = id;
                                                            }
                                                        }
                                                        pop_layout_width(ui, CTL_W_STACK);
                                                        (slot_r, handle)
                                                    });
                                                    let (slot_r, handle) = row_content.inner;
                                                    let row_mid_y = row_content.response.rect.center().y;
                                                    let dot_col = if is_being_dragged || handle.hovered() {
                                                        acc
                                                    } else {
                                                        settings_color(ctx, Color32::from_gray(145), Color32::from_gray(115))
                                                    };
                                                    let cx = slot_r.center().x;
                                                    let cy = row_mid_y;
                                                    for gx in [-3.5_f32, 0.0, 3.5] {
                                                        for gy in [-3.5_f32, 0.0, 3.5] {
                                                            ui.painter().circle_filled(egui::pos2(cx + gx, cy + gy), 1.2, dot_col);
                                                        }
                                                    }
                                                    handle.on_hover_cursor(egui::CursorIcon::Grab).dnd_set_drag_payload(UnifiedPageDrag(row_id));
                                                });

                                            let r_rect = row_frame.response.rect;
                                            if let (Some(from_i), Some(p)) = (drag_from_idx, ptr_pos) {
                                                if from_i != index && r_rect.contains(p) && ui.input(|i| i.pointer.primary_down()) {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    swap_req = Some((from_i, index));
                                                }
                                            }
                                            if let Some(payload) = row_frame.response.dnd_release_payload::<UnifiedPageDrag>() {
                                                if let Some(from_i) = unified_order.iter().position(|x| x.dnd_id() == payload.0) {
                                                    if from_i != index {
                                                        swap_req = Some((from_i, index));
                                                    }
                                                }
                                            }
                                        }
                                    });
                                }

                                if let Some((from_i, to_i)) = swap_req {
                                    if from_i < unified_order.len() && to_i < unified_order.len() && from_i != to_i {
                                        let item = unified_order.remove(from_i);
                                        unified_order.insert(to_i, item);
                                        let mut new_full = Vec::with_capacity(crate::app::BUILTIN_PAGE_COUNT);
                                        let mut new_plugins = Vec::new();
                                        let mut legacy = [0usize; 10];
                                        let mut k = 0usize;
                                        for entry in &unified_order {
                                            match entry {
                                                UnifiedRow::Builtin(p) => {
                                                    new_full.push(*p);
                                                    if *p < 10 && k < 10 {
                                                        legacy[k] = *p;
                                                        k += 1;
                                                    }
                                                }
                                                UnifiedRow::Plugin(id) => {
                                                    new_plugins.push((id.clone(), new_full.len()));
                                                }
                                            }
                                        }
                                        mcfg.full_page_order = new_full;
                                        if k == 10 {
                                            self.settings.page_order = legacy;
                                        }
                                        self.settings.plugin_page_order = new_plugins;
                                        self.settings.save();
                                        ctx.request_repaint();
                                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                                    }
                                }
                                if mcfg != before_m {
                                    crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                                }
                                if let Some((target_tab, target_sub)) = jump {
                                    let _prev_t = self.settings_tab;
                                    self.settings_tab = target_tab;
                                    #[cfg(feature = "sdk-js")]
                                    { self.settings_plugin = None; }
                                    if target_tab == 13 {
                                        self.pending_sysmon_subtab = target_sub;
                                        if let Some(s) = target_sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_sysmon_subtab"), s));
                                        }
                                    } else if target_tab == 20 {
                                        if let Some(s) = target_sub {
                                            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_device_subtab"), s));
                                        }
                                    }
                                    ctx.data_mut(|d| {
                                        d.insert_temp(egui::Id::new("auraisle_search_jump_top"), true);
                                    });
                                }
                                #[cfg(feature = "sdk-js")]
                                if let Some(route) = plugin_route {
                                    self.apply_settings_navigation(ctx, route);
                                }
                            }
                            if self.settings.visible_pages.iter().filter(|enabled|**enabled).count()==1 {
                                ui.add_space(5.0);
                                ui.label(egui::RichText::new(crate::locale::tx("至少保留一个页面。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            }
                        });
                    }
                    0=>{
                        let gen_tab = gen_sub_tab;
                        if gen_tab == 0 {
                        // ── Section 1: 常规（直接跟在顶部 28px `.sectionTitle`「常规」下方，复刻 Twinkle Tray `id="general"`）──
                        {
                            use crate::model::AutostartState;
                            let enabled = autostart == AutostartState::On;
                            let mut a = enabled;
                            let hint = if autostart == AutostartState::DisabledByWindows {
                                "Windows 已禁用此启动项。点击开关前往系统设置。"
                            } else {
                                "登录 Windows 时自动打开灵屿 AuraIsle"
                            };
                            setting_row_card(ui, "开机启动", hint, &mut a);
                            if a != enabled {
                                self.pending.push(Cmd::SetAutostart(a));
                            }
                        }
                        settings_card(ui, |ui| {
                            let mut cfg_as = crate::auralsle_ai_status::config::get();
                            let before_mode = cfg_as.autostart_mode;
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx("自启动方式")).size(13.5).strong());
                                    ui.label(
                                        egui::RichText::new(match cfg_as.autostart_mode {
                                            1 => "优先自启动：随系统首批拉起并提升初始化调度优先级",
                                            2 => "滞后自启动：登录后延迟约 20 秒启动，避开开机桌面卡顿",
                                            _ => "正常：随系统登录常规顺序启动（默认）",
                                        })
                                        .size(11.5)
                                        .color(theme::GRAY),
                                    );
                                });
                            });
                            ui.add_space(6.0);
                            let mut mode_idx = cfg_as.autostart_mode.min(2);
                            settings_segmented(
                                ui,
                                &mut mode_idx,
                                &[
                                    (1u8, "优先自启动"),
                                    (0u8, "正常"),
                                    (2u8, "滞后自启动"),
                                ],
                                92.0,
                            );
                            if mode_idx != before_mode {
                                cfg_as.autostart_mode = mode_idx;
                                crate::auralsle_ai_status::config::update(|c| c.autostart_mode = mode_idx);
                                #[cfg(windows)]
                                if autostart == crate::model::AutostartState::On {
                                    let mode = crate::tray::AutostartMode::from_u8(mode_idx);
                                    if let Err(e) = crate::tray::set_autostart_mode(true, mode) {
                                        self.say(e);
                                    } else {
                                        self.say(match mode {
                                            crate::tray::AutostartMode::Priority => "已切换为优先自启动",
                                            crate::tray::AutostartMode::Delayed => "已切换为滞后自启动",
                                            crate::tray::AutostartMode::Normal => "已切换为正常自启动",
                                        });
                                    }
                                }
                            }
                        });
                        {
                            draw_auralsle_appearance_cards(ui, &mut self.settings.settings_theme);
                        }
                        settings_card(ui, |ui| {
                            let prev_lang = self.settings.language;
                            let lang_options: Vec<(crate::locale::Language, &'static str)> = crate::locale::Language::ALL
                                .into_iter()
                                .map(|lang| (lang, lang.display_name()))
                                .collect();
                            setting_select_row(
                                ui,
                                crate::tr!("界面语言", "Display language"),
                                crate::tr!(
                                    "选择灵屿 AuraIsle 的显示语言（即时生效，部分系统托盘与天气数据将在下次刷新后更新）。",
                                    "Choose the display language for AuraIsle (applies immediately; tray and weather data update on next refresh)."
                                ),
                                "app-language-select",
                                self.settings.language.display_name(),
                                &mut self.settings.language,
                                &lang_options,
                            );
                            if self.settings.language != prev_lang {
                                crate::locale::set(self.settings.language);
                            }
                        });
                        settings_card(ui, |ui| {
                            let before = self.settings.render_compat;
                            setting_row(
                                ui,
                                if cfg!(test) { "兼容渲染（Direct3D 12）" } else { "Direct3D 12 兼容渲染" },
                                "画面闪烁或黑框时开启，重启后生效",
                                &mut self.settings.render_compat,
                            );
                            if before != self.settings.render_compat {
                                self.settings.render_compat_reason.clear();
                            }
                            if !self.settings.render_compat_reason.is_empty() {
                                settings_status(ui, &self.settings.render_compat_reason, false);
                            }
                            let gpu_mode_now = crate::auralsle_ai_status::config::get().gpu_backend;
                            let show_compat_restart = self.settings.render_compat != self.render_compat_running
                                && !(gpu_mode_now == 3 && !self.settings.render_compat);
                            if show_compat_restart {
                                twinkle_card_break(ui);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx("重启灵屿 AuraIsle 后生效")).size(13.0).color(Color32::from_rgb(230, 150, 40)));
                                    if twinkle_button(ui, "立即重启", true).clicked() {
                                        self.pending.push(Cmd::RestartApp);
                                    }
                                });
                            }
                        });
                        settings_card(ui, |ui| {
                            let mut mcfg = crate::auralsle_ai_status::config::get();
                            let prev_gpu = mcfg.gpu_backend;
                            let gpu_lbl = match mcfg.gpu_backend {
                                1 => "Vulkan",
                                2 => "OpenGL（默认）",
                                3 => "Direct3D 12",
                                _ => "自动选择",
                            };
                            setting_select_row(
                                ui,
                                "硬件渲染后端",
                                "选择 GPU 硬件加速图形接口（默认 OpenGL；已强制开启硬件加速，禁止 CPU 软件光栅化）。",
                                "gpu-backend-select",
                                gpu_lbl,
                                &mut mcfg.gpu_backend,
                                &[
                                    (2u8, "OpenGL（默认）"),
                                    (0u8, "自动选择"),
                                    (1u8, "Vulkan"),
                                    (3u8, "Direct3D 12"),
                                ],
                            );
                            if mcfg.gpu_backend != prev_gpu {
                                let gb = mcfg.gpu_backend;
                                crate::auralsle_ai_status::config::update(|c| c.gpu_backend = gb);
                                crate::graphics::apply_gpu_backend_choice(gb);
                            }
                            if !cfg!(test)
                                && crate::graphics::needs_restart_for_gpu_backend(self.settings.render_compat, mcfg.gpu_backend)
                            {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx("已切换 GPU 图形接口，重启灵屿 AuraIsle 后正式切换底层的渲染后端"))
                                            .size(12.0)
                                            .color(Color32::from_rgb(248, 198, 96)),
                                    );
                                    if twinkle_button(ui, "立即重启", true).clicked() {
                                        self.pending.push(Cmd::RestartApp);
                                    }
                                });
                            }
                            if !cfg!(test) {
                                twinkle_card_break(ui);
                                let gpu_open_id = egui::Id::new("tw_gpu_diag_open");
                                let mut gpu_open = ui.data(|d| d.get_temp::<bool>(gpu_open_id)).unwrap_or(false);
                                let gpu_anim_id = egui::Id::new("tw_gpu_diag_anim");
                                let mut gpu_anim = ui.data(|d| d.get_temp::<f32>(gpu_anim_id)).unwrap_or(0.0);
                                let gpu_info = crate::graphics::probe_gpu_hardware_info();
                                let gpu_summary = format!("当前显卡：{} ({}) · 管线：{}", gpu_info.adapter_name, gpu_info.adapter_kind, gpu_info.active_backend);
                                if settings_expand_header(ui, "tw-gpu-diag-hdr", "显卡与图形驱动详情", &gpu_summary, &mut gpu_open) {
                                    ui.data_mut(|d| d.insert_temp(gpu_open_id, gpu_open));
                                }
                                settings_subpanel(ui, &mut gpu_anim, gpu_open, "tw-gpu-diag-sub", |ui| {
                                    let desc_col = settings_color(ctx, Color32::from_rgb(185, 185, 185), Color32::from_rgb(90, 92, 98));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("处理器：{}", gpu_info.cpu_name))).size(13.0));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("物理显卡：{} · {}", gpu_info.adapter_name, gpu_info.adapter_kind))).size(13.0));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("当前管线：{}", gpu_info.active_backend))).size(12.5).color(desc_col));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("Vulkan 驱动：{}", gpu_info.vulkan_status))).size(12.5).color(desc_col));
                                    ui.label(egui::RichText::new(crate::locale::tx(&format!("OpenGL 驱动：{}", gpu_info.opengl_status))).size(12.5).color(desc_col));
                                });
                                ui.data_mut(|d| d.insert_temp(gpu_anim_id, gpu_anim));
                            }
                        });
                        settings_card(ui, |ui| {
                            let mut cfg_pwr = crate::auralsle_ai_status::config::get();
                            let prev_fps_120 = cfg_pwr.fps_120;
                            let mon_hz = crate::display_layout::selected(&self.displays, &self.settings.display_id)
                                .map(|d| (d.refresh_millihertz + 500) / 1000)
                                .filter(|&hz| hz > 1);
                            let fps_desc = match mon_hz {
                                Some(hz) if cfg_pwr.fps_120 => format!("当前屏幕 {hz}Hz · 目标 120fps（插电/交互满帧，离电按电池策略节能）"),
                                Some(hz) => format!("当前屏幕 {hz}Hz · 已限制为 60fps 节能模式"),
                                None if cfg_pwr.fps_120 => "目标 120fps（插电/交互满帧，离电按电池策略节能）".to_owned(),
                                None => "已限制为 60fps 节能模式".to_owned(),
                            };
                            setting_row(ui, "全局 120Hz 高刷渲染", &fps_desc, &mut cfg_pwr.fps_120);
                            if cfg_pwr.fps_120 != prev_fps_120 {
                                let next_fps = cfg_pwr.fps_120;
                                crate::auralsle_ai_status::config::update(|c| c.fps_120 = next_fps);
                            }
                            twinkle_card_break(ui);
                            let prev_pol = cfg_pwr.battery_power_policy;
                            let pol_now = crate::app::power_budget::BatteryPowerPolicy::from_u8(cfg_pwr.battery_power_policy);
                            let opts: Vec<(u8, &'static str)> = crate::app::power_budget::BatteryPowerPolicy::ALL
                                .into_iter()
                                .map(|p| (p.as_u8(), p.label()))
                                .collect();
                            setting_select_row(
                                ui,
                                "电池模式省电与帧率调度",
                                pol_now.description(),
                                "battery-power-policy-select",
                                pol_now.label(),
                                &mut cfg_pwr.battery_power_policy,
                                &opts,
                            );
                            if cfg_pwr.battery_power_policy != prev_pol {
                                let next_pol = cfg_pwr.battery_power_policy;
                                crate::auralsle_ai_status::config::update(|c| c.battery_power_policy = next_pol);
                            }
                            twinkle_card_break(ui);
                            let tier_txt = crate::app::power_budget::tier_status_label(
                                pol_now,
                                self.resident_power.0,
                                self.resident_power.1,
                            );
                            settings_status(ui, &tier_txt, false);
                        });
                        settings_card(ui, |ui| {
                            setting_row(ui, "全屏时隐藏", "同屏应用进入全屏时自动隐藏灵动岛", &mut self.settings.hide_fullscreen);
                            twinkle_card_break(ui);
                            setting_row(ui, "游戏全屏防误触", "识别到同屏全屏游戏时收起灵屿，鼠标经过也不会展开", &mut self.settings.fullscreen_game_guard);
                            twinkle_card_break(ui);
                            #[cfg(windows)]
                            let supported = crate::native::Window::capture_exclusion_supported();
                            #[cfg(not(windows))]
                            let supported = false;
                            #[cfg(all(windows, feature="sdk-material"))]
                            let material_forced = self.material_capture_forced;
                            #[cfg(not(all(windows, feature="sdk-material")))]
                            let material_forced = false;
                            let mut enabled = self.settings.exclude_from_capture || material_forced;
                            ui.add_enabled_ui(supported && !material_forced, |ui| {
                                setting_row(ui, "在截图和录屏中隐藏 AuraIsle", "开启后，截图与录屏中不显示灵动岛", &mut enabled);
                            });
                            if material_forced {
                                settings_status(ui, "插件材质生效时需隐藏岛仔自身，才能读取它背后的画面。停用材质后恢复原设置。", false);
                            } else if enabled != self.settings.exclude_from_capture {
                                self.capture_exclusion_request = Some(enabled);
                                self.capture_exclusion_error = None;
                            }
                            let error = self.capture_exclusion_error.as_deref()
                                .or((!supported).then_some("当前系统不支持在截图和录屏中隐藏 AuraIsle。"));
                            if let Some(error) = error {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error)
                                            .size(11.5)
                                            .color(settings_color(ctx, Color32::from_rgb(238, 181, 91), Color32::from_rgb(139, 88, 12))),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                        settings_label(ui, crate::tr!("全局快捷键", "Global hotkeys"));
                        {
                            let mut hk = crate::hotkeys::get_config();
                            let prev_hk = hk.clone();
                            let hk_st = crate::hotkeys::get_status();
                            let rec_id = egui::Id::new("auraisle_app_hotkey_rec_slot");
                            let mut rec_slot: Option<u8> = ui.data(|d| d.get_temp::<Option<u8>>(rec_id)).unwrap_or(None);
                            if let Some(slot) = rec_slot {
                                if let Some(chord) = crate::hotkeys::capture_egui_chord(ui) {
                                    match slot {
                                        1 => hk.translate_hotkey = chord,
                                        2 => hk.launcher_hotkey = chord,
                                        _ => {}
                                    }
                                    rec_slot = None;
                                    ui.data_mut(|d| d.insert_temp(rec_id, None::<u8>));
                                }
                            }
                            settings_card(ui, |ui| {
                                setting_row(
                                    ui,
                                    "划词 / 剪贴板快捷翻译热键",
                                    "任意窗口选中文本后按下热键，自动复制并呼出灵动岛翻译",
                                    &mut hk.translate_enabled,
                                );
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "划词翻译快捷键", |ui| {
                                    let is_rec = rec_slot == Some(1);
                                    let lbl = if is_rec {
                                        "请按键… (Esc 清空)".to_owned()
                                    } else if hk.translate_hotkey.trim().is_empty() {
                                        "点击录入快捷键".to_owned()
                                    } else {
                                        hk.translate_hotkey.clone()
                                    };
                                    if twinkle_button(ui, &lbl, is_rec).clicked() {
                                        rec_slot = if is_rec { None } else { Some(1) };
                                        ui.data_mut(|d| d.insert_temp(rec_id, rec_slot));
                                    }
                                });
                                if let Some(err) = hk_st.translate_err {
                                    ui.add_space(2.0);
                                    settings_status(ui, &format!("⚠ {err}"), true);
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "全局快捷命令面板热键 (Spotlight)",
                                    "随时呼出居中命令面板：算式求值、tr 翻译、explain 代码解释、直达岛页与开关",
                                    &mut hk.launcher_enabled,
                                );
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "命令面板快捷键", |ui| {
                                    let is_rec = rec_slot == Some(2);
                                    let lbl = if is_rec {
                                        "请按键… (Esc 清空)".to_owned()
                                    } else if hk.launcher_hotkey.trim().is_empty() {
                                        "点击录入快捷键".to_owned()
                                    } else {
                                        hk.launcher_hotkey.clone()
                                    };
                                    if twinkle_button(ui, &lbl, is_rec).clicked() {
                                        rec_slot = if is_rec { None } else { Some(2) };
                                        ui.data_mut(|d| d.insert_temp(rec_id, rec_slot));
                                    }
                                });
                                if let Some(err) = hk_st.launcher_err {
                                    ui.add_space(2.0);
                                    settings_status(ui, &format!("⚠ {err}"), true);
                                }
                            });
                            if hk != prev_hk {
                                crate::hotkeys::update_config(hk);
                            }
                        }
                        if !cfg!(test) {
                            settings_label(ui, "智能场景模式与自动切换");
                            settings_card(ui, |ui| {
                                let store = crate::scenes::store_snapshot();
                                let mut tmode = store.trigger_mode as u8;
                                settings_control_row_right(ui, "自动触发方式", |ui| {
                                    settings_segmented(
                                        ui,
                                        &mut tmode,
                                        &[
                                            (0u8, "静默自动切换"),
                                            (1u8, "弹窗询问确认"),
                                            (2u8, "仅手动切换"),
                                        ],
                                        112.0,
                                    );
                                });
                                if tmode != store.trigger_mode as u8 {
                                    crate::scenes::set_trigger_mode(
                                        crate::scenes::SceneAutoTriggerMode::from_u8(tmode),
                                    );
                                }
                                twinkle_card_break(ui);
                                ui.label(
                                    egui::RichText::new(crate::locale::tx("快捷切换预设场景（会议软件 23:00–06:00 支持自动联动，退出后自动恢复）："))
                                        .size(12.0)
                                        .color(theme::GRAY),
                                );
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    for profile in &store.profiles {
                                        let active = profile.id == store.active_scene_id;
                                        if twinkle_button(ui, &profile.name, active)
                                            .on_hover_text(crate::locale::tx(&profile.subtitle))
                                            .clicked()
                                        {
                                            self.activate_scene(&profile.id, false);
                                        }
                                    }
                                });
                            });
                        }
                        {
                            let mut mcfg_lp = crate::auralsle_ai_status::config::get();
                            let prev_lp = mcfg_lp.idle_low_power_enabled;
                            settings_card(ui, |ui| {
                                setting_row(
                                    ui,
                                    "空闲/离电自动降频采样",
                                    "收起态全屏或电池供电时自动降低后台采样频率以省电",
                                    &mut mcfg_lp.idle_low_power_enabled,
                                );
                            });
                            if mcfg_lp.idle_low_power_enabled != prev_lp {
                                let nv = mcfg_lp.idle_low_power_enabled;
                                crate::auralsle_ai_status::config::update(|c| c.idle_low_power_enabled = nv);
                            }
                        }
                        #[cfg(windows)]
                        {
                            settings_label(ui, crate::tr!("系统托盘", "System tray"));
                            settings_card(ui, |ui| {
                                let before = self.settings.show_tray_shortcut;
                                setting_row(ui, crate::tr!("在岛上显示托盘按钮", "Show tray button on the island"),
                                    "", &mut self.settings.show_tray_shortcut);
                                if self.settings.show_tray_shortcut != before {
                                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                                }
                                twinkle_card_break(ui);
                                crate::settings_window::hidden_icons_action(ui);
                            });
                            settings_card(ui, |ui| {
                                setting_row(ui, crate::tr!("鼠标穿透", "Mouse click-through"),
                                    crate::tr!("开启后，按住下方快捷键再点击，可操作灵屿下方的应用。", "Enable to hold the key below and click through to the app behind AuraIsle."),
                                    &mut self.mouse_passthrough_enabled);
                                twinkle_card_break(ui);
                                let key = &mut self.settings.mouse_passthrough_key;
                                settings_control_row_right(ui, crate::tr!("鼠标穿透快捷键", "Click-through key"), |ui| {
                                    egui::ComboBox::from_id_salt("mouse-passthrough-key").width(100.0)
                                        .selected_text(key.name()).show_ui(ui, |ui| {
                                            for &(name, choice) in crate::model::MousePassthroughKey::CHOICES {
                                                ui.selectable_value(key, choice, name);
                                            }
                                        });
                                });
                            });
                        }
                        {
                            settings_card(ui, |ui| {
                                let macro_open_id = egui::Id::new("tw_macro_capsule_open");
                                let mut macro_open = ui.data(|d| d.get_temp::<bool>(macro_open_id)).unwrap_or(false);
                                let macro_anim_id = egui::Id::new("tw_macro_capsule_anim");
                                let mut macro_anim = ui.data(|d| d.get_temp::<f32>(macro_anim_id)).unwrap_or(0.0);
                                if settings_expand_header(
                                    ui,
                                    "tw-macro-capsule-hdr",
                                    "自然语言宏流水线与日终时光胶囊",
                                    "管理内置/自定义一键宏（Alt+Space 直呼），配置 Ollama 自动拆解与每日人生小票提醒",
                                    &mut macro_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(macro_open_id, macro_open));
                                }
                                settings_subpanel(ui, &mut macro_anim, macro_open, "tw-macro-capsule-sub", |ui| {
                                    let mut mcfg_v6 = crate::auralsle_ai_status::config::get();
                                    let prev_v6 = (
                                        mcfg_v6.macro_ollama_enabled,
                                        mcfg_v6.macro_ollama_model.clone(),
                                        mcfg_v6.capsule_reminder_enabled,
                                        mcfg_v6.capsule_reminder_hour,
                                    );
                                    let macros = crate::macro_pipeline::all_macros();
                                    let mut run_macro: Option<crate::macro_pipeline::MacroPipeline> = None;
                                    let mut del_macro_id: Option<String> = None;
                                    for m in macros {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(&m.name).size(12.5).strong());
                                            if !m.triggers.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(format!("（{}）", m.triggers.join(" / ")))
                                                        .size(11.0)
                                                        .color(theme::GRAY),
                                                );
                                            }
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if !m.builtin && ui.small_button(crate::locale::tx("删除")).clicked() {
                                                    del_macro_id = Some(m.id.clone());
                                                }
                                                if ui.small_button(crate::locale::tx("立即运行")).clicked() {
                                                    run_macro = Some(m.clone());
                                                }
                                            });
                                        });
                                    }
                                    if let Some(mid) = del_macro_id {
                                        crate::macro_pipeline::delete_custom_macro(&mid);
                                    }
                                    if let Some(m) = run_macro {
                                        self.execute_macro_pipeline(&m);
                                    }
                                    ui.add_space(4.0);
                                    // 可视化新建自定义宏编辑器
                                    {
                                        let m_open_id = egui::Id::new("tw-macro-builder-open");
                                        let m_name_id = egui::Id::new("tw-macro-builder-name");
                                        let m_trig_id = egui::Id::new("tw-macro-builder-trig");
                                        let m_kind_id = egui::Id::new("tw-macro-builder-kind");
                                        let m_num_id = egui::Id::new("tw-macro-builder-num");
                                        let m_str_id = egui::Id::new("tw-macro-builder-str");
                                        let m_steps_id = egui::Id::new("tw-macro-builder-steps");
                                        let mut b_open = ui.ctx().data(|d| d.get_temp::<bool>(m_open_id).unwrap_or(false));
                                        if twinkle_button(
                                            ui,
                                            if b_open { "收起自定义宏编辑器" } else { "＋ 新建自定义宏" },
                                            false,
                                        )
                                        .clicked()
                                        {
                                            b_open = !b_open;
                                            ui.ctx().data_mut(|d| d.insert_temp(m_open_id, b_open));
                                        }
                                        if b_open {
                                            let mut b_name = ui.ctx().data(|d| d.get_temp::<String>(m_name_id).unwrap_or_default());
                                            let mut b_trig = ui.ctx().data(|d| d.get_temp::<String>(m_trig_id).unwrap_or_default());
                                            let mut b_kind = ui.ctx().data(|d| d.get_temp::<usize>(m_kind_id).unwrap_or(0));
                                            let mut b_num = ui.ctx().data(|d| d.get_temp::<i32>(m_num_id).unwrap_or(30));
                                            let mut b_str = ui.ctx().data(|d| d.get_temp::<String>(m_str_id).unwrap_or_default());
                                            let mut b_steps = ui.ctx().data(|d| {
                                                d.get_temp::<Vec<crate::macro_pipeline::MacroStep>>(m_steps_id)
                                                    .unwrap_or_default()
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(crate::locale::tx("宏名称")).size(11.5));
                                                ui.add(egui::TextEdit::singleline(&mut b_name).desired_width(130.0).hint_text(crate::locale::tx("如：晚间阅读")));
                                                ui.label(egui::RichText::new(crate::locale::tx("触发词")).size(11.5));
                                                ui.add(egui::TextEdit::singleline(&mut b_trig).desired_width(150.0).hint_text(crate::locale::tx("逗号分隔，如：阅读,读书")));
                                            });
                                            const STEP_LABELS: [&str; 11] = [
                                                "开启勿扰",
                                                "关闭勿扰",
                                                "启动专注 (分钟)",
                                                "屏幕亮度 (%)",
                                                "启动应用",
                                                "播放 / 暂停音乐",
                                                "切换麦克风静音",
                                                "打开岛页编号",
                                                "打开 AI 编队黑板",
                                                "打开今日时光胶囊",
                                                "整屏热力灯带模式",
                                            ];
                                            ui.horizontal(|ui| {
                                                egui::ComboBox::from_id_salt("tw-macro-step-kind")
                                                    .selected_text(crate::locale::tx(STEP_LABELS[b_kind.min(10)]))
                                                    .width(142.0)
                                                    .show_ui(ui, |ui| {
                                                        for (idx, lbl) in STEP_LABELS.iter().enumerate() {
                                                            ui.selectable_value(&mut b_kind, idx, crate::locale::tx(lbl));
                                                        }
                                                    });
                                                if matches!(b_kind, 2 | 3 | 7 | 10) {
                                                    ui.add(egui::DragValue::new(&mut b_num).range(0..=180));
                                                } else if b_kind == 4 {
                                                    ui.add(egui::TextEdit::singleline(&mut b_str).desired_width(120.0).hint_text("notepad.exe"));
                                                }
                                                if twinkle_button(ui, "添加步骤", false).clicked() {
                                                    use crate::macro_pipeline::MacroStep;
                                                    let step = match b_kind {
                                                        0 => MacroStep::SetDnd(true),
                                                        1 => MacroStep::SetDnd(false),
                                                        2 => MacroStep::StartFocus { mins: b_num.clamp(1, 180) as u32 },
                                                        3 => MacroStep::SetBrightness { pct: b_num.clamp(5, 100) as u8 },
                                                        4 => MacroStep::LaunchApp(b_str.trim().to_owned()),
                                                        5 => MacroStep::MediaPlayPause,
                                                        6 => MacroStep::ToggleMicMute,
                                                        7 => MacroStep::OpenIslandPage(b_num.clamp(0, 18) as usize),
                                                        8 => MacroStep::OpenFleetBoard,
                                                        9 => MacroStep::OpenTimeCapsule,
                                                        _ => MacroStep::SetAmbientMode(b_num.clamp(0, 2) as u8),
                                                    };
                                                    if !matches!(&step, MacroStep::LaunchApp(s) if s.is_empty()) {
                                                        b_steps.push(step);
                                                    }
                                                }
                                            });
                                            let mut rm_idx: Option<usize> = None;
                                            for (si, st) in b_steps.iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    ui.label(egui::RichText::new(format!("{}. {}", si + 1, st.summary())).size(11.2));
                                                    if ui.small_button("×").clicked() {
                                                        rm_idx = Some(si);
                                                    }
                                                });
                                            }
                                            if let Some(ri) = rm_idx {
                                                b_steps.remove(ri);
                                            }
                                            ui.horizontal(|ui| {
                                                if twinkle_button(ui, "保存自定义宏", true).clicked()
                                                    && !b_name.trim().is_empty()
                                                    && !b_steps.is_empty()
                                                {
                                                    let triggers: Vec<String> = b_trig
                                                        .split([',', '，'])
                                                        .map(str::trim)
                                                        .filter(|s| !s.is_empty())
                                                        .map(str::to_owned)
                                                        .collect();
                                                    crate::macro_pipeline::save_custom_macro(
                                                        crate::macro_pipeline::MacroPipeline {
                                                            id: String::new(),
                                                            name: b_name.trim().to_owned(),
                                                            triggers,
                                                            steps: b_steps.clone(),
                                                            builtin: false,
                                                        },
                                                    );
                                                    b_name.clear();
                                                    b_trig.clear();
                                                    b_str.clear();
                                                    b_steps.clear();
                                                    b_open = false;
                                                    ui.ctx().data_mut(|d| d.insert_temp(m_open_id, false));
                                                }
                                            });
                                            ui.ctx().data_mut(|d| {
                                                d.insert_temp(m_name_id, b_name);
                                                d.insert_temp(m_trig_id, b_trig);
                                                d.insert_temp(m_kind_id, b_kind);
                                                d.insert_temp(m_num_id, b_num);
                                                d.insert_temp(m_str_id, b_str);
                                                d.insert_temp(m_steps_id, b_steps);
                                            });
                                        }
                                    }
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "启用本地 Ollama 宏拆解",
                                        "当本地规则未命中复杂指令时，异步调用本机 Ollama 拆解为宏步骤",
                                        &mut mcfg_v6.macro_ollama_enabled,
                                    );
                                    if mcfg_v6.macro_ollama_enabled {
                                        settings_control_row_right(ui, "Ollama 模型名", |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut mcfg_v6.macro_ollama_model)
                                                    .desired_width(180.0)
                                                    .hint_text("qwen2.5:7b"),
                                            );
                                        });
                                    }
                                    twinkle_card_break(ui);
                                    setting_row(
                                        ui,
                                        "晚间自动弹出日终时光胶囊",
                                        "到点自动提醒并打开今日专注、AI 战绩与硬件峰值人生小票",
                                        &mut mcfg_v6.capsule_reminder_enabled,
                                    );
                                    let mut cap_hr = mcfg_v6.capsule_reminder_hour as i32;
                                    setting_number(ui, "提醒时间（整点）", &mut cap_hr, 18, 23, " :00", 1.0);
                                    mcfg_v6.capsule_reminder_hour = cap_hr.clamp(18, 23) as u8;
                                    ui.add_space(4.0);
                                    if twinkle_button(ui, "预览今日时光胶囊", false).clicked() {
                                        crate::time_capsule::open_capsule_window();
                                    }
                                    if (
                                        mcfg_v6.macro_ollama_enabled,
                                        mcfg_v6.macro_ollama_model.as_str(),
                                        mcfg_v6.capsule_reminder_enabled,
                                        mcfg_v6.capsule_reminder_hour,
                                    ) != (
                                        prev_v6.0,
                                        prev_v6.1.as_str(),
                                        prev_v6.2,
                                        prev_v6.3,
                                    ) {
                                        let ne = mcfg_v6.macro_ollama_enabled;
                                        let nm = mcfg_v6.macro_ollama_model.clone();
                                        let cr = mcfg_v6.capsule_reminder_enabled;
                                        let ch = mcfg_v6.capsule_reminder_hour;
                                        crate::auralsle_ai_status::config::update(|c| {
                                            c.macro_ollama_enabled = ne;
                                            c.macro_ollama_model = nm;
                                            c.capsule_reminder_enabled = cr;
                                            c.capsule_reminder_hour = ch;
                                        });
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(macro_anim_id, macro_anim));
                            });
                        }

                        } else if gen_tab == 1 {
                        // ── Section 2: 岛体外观（每项独立一张 `.settings-option-elem` 卡片，间距 6px）──
                        settings_label(ui, "岛体外观");
                        {
                            use crate::model::{self as model, Skin};
                                let mut mcfg = crate::auralsle_ai_status::config::get();
                                let before_m = mcfg.clone();
                                let prev_skin = self.settings.skin;
                                let test_skins = [Skin::Fluid, Skin::Cream, Skin::GlassLight, Skin::GlassDark, Skin::LiquidGlass];
                                let skins: Vec<(Skin, &str)> = if cfg!(test) {
                                    test_skins.iter().map(|s| (*s, s.label())).collect()
                                } else {
                                    Skin::UI_SKINS.iter().map(|s| (*s, s.label())).collect()
                                };

                                // 卡片：皮肤
                                settings_card(ui, |ui| {
                                    #[cfg(feature="sdk-js")]
                                    let plugin_picker = self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Skin, Some(&mut self.settings.skin));
                                    #[cfg(not(feature="sdk-js"))]
                                    let plugin_picker = false;
                                    if !plugin_picker {
                                        if cfg!(test) {
                                            settings_control_row_right(ui, "皮肤", |ui| {
                                                settings_segmented(ui, &mut self.settings.skin, &skins, 68.0);
                                            });
                                            settings_hint(ui, self.settings.skin.description());
                                        } else {
                                            let skin_desc = self.settings.skin.description();
                                            let skin_lbl = self.settings.skin.label();
                                            setting_select_row(
                                                ui,
                                                "皮肤",
                                                skin_desc,
                                                "island-skin-select",
                                                skin_lbl,
                                                &mut self.settings.skin,
                                                &skins,
                                            );
                                        }
                                    }
                                    if self.settings.skin != prev_skin {
                                        mcfg.win_theme = 0;
                                    }
                                    #[cfg(all(windows, feature="sdk-js", feature="sdk-material"))]
                                    {
                                        let active = self.material_active_id.as_deref().filter(|_| self.material_capture_forced);
                                        if self.plugins.material_settings(ui, active, self.settings.render_compat) {
                                            self.settings.render_compat = true;
                                            self.settings.render_compat_reason.clear();
                                            self.pending.push(Cmd::RestartApp);
                                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                                        }
                                    }
                                    #[cfg(feature="sdk-js")]
                                    self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Icon, None);
                                    if self.settings.skin.supports_album_bg_tint() {
                                        twinkle_card_break(ui);
                                        setting_row(
                                            ui,
                                            "跟随音乐专辑封面取色",
                                            "展开岛背景在播放时随专辑封面或自定义取色渐变（除液态玻璃外均支持）",
                                            &mut mcfg.fluid_cover_tint,
                                        );
                                    }
                                    if self.settings.skin == Skin::LiquidGlass && !cfg!(test) {
                                        twinkle_card_break(ui);
                                        settings_control_row_right(ui, "液态玻璃 · 轻九九九（@cayww）社区材质 (v1.0.2)", |ui| {
                                            if twinkle_button(ui, "恢复默认", false).clicked() {
                                                crate::auralsle_ai_status::config::reset_liquid_glass_params(&mut mcfg);
                                            }
                                        });
                                        let mut lg_slider = |label: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64, decimals: usize, suffix: &str| {
                                            settings_control_row_right(ui, label, |ui| {
                                                ui.add_sized(
                                                    egui::vec2(210.0, 22.0),
                                                    egui::Slider::new(val, range)
                                                        .step_by(step)
                                                        .fixed_decimals(decimals)
                                                        .suffix(suffix),
                                                );
                                            });
                                        };
                                        lg_slider("折射", &mut mcfg.lg_refract, 0.0..=120.0, 1.0, 0, " px");
                                        lg_slider("色散", &mut mcfg.lg_chroma, 0.0..=30.0, 1.0, 0, " px");
                                        lg_slider("内部模糊", &mut mcfg.lg_blur, 0.0..=4.0, 0.1, 1, " px");
                                        lg_slider("折射带宽", &mut mcfg.lg_band, 10.0..=140.0, 1.0, 0, " px");
                                        lg_slider("白边宽度", &mut mcfg.lg_edge_width, 0.0..=4.0, 0.1, 1, " px");
                                        lg_slider("白边不透明度", &mut mcfg.lg_edge_opacity, 0.0..=1.0, 0.05, 2, "");
                                        lg_slider("形变", &mut mcfg.lg_morph, 0.0..=3.0, 0.05, 2, "");
                                    }
                                });

                                // 卡片：形状
                                let shapes: Vec<(model::IslandShape, &str)> = model::IslandShape::ALL.iter().map(|s| (*s, s.label())).collect();
                                settings_card(ui, |ui| {
                                    if cfg!(test) {
                                        settings_control_row_right(ui, "形状", |ui| {
                                            settings_segmented(ui, &mut self.settings.island_shape, &shapes, 64.0);
                                        });
                                        settings_hint(ui, self.settings.island_shape.description());
                                    } else {
                                        let shape_desc = self.settings.island_shape.description();
                                        let shape_lbl = self.settings.island_shape.label();
                                        setting_select_row(
                                            ui,
                                            "形状",
                                            shape_desc,
                                            "island-shape-select",
                                            shape_lbl,
                                            &mut self.settings.island_shape,
                                            &shapes,
                                        );
                                    }
                                });

                                // 卡片：背景模糊
                                if self.settings.skin.supports_blur() {
                                    let mut blur = self.settings.glass_blur;
                                    let blur_desc = if cfg!(test) {
                                        "使用 Windows 合成引擎的实时模糊，严格贴合岛体形状（需开启系统“透明效果”）；关闭后改为烟熏半透明"
                                    } else {
                                        "启用实时毛玻璃背景模糊；关闭后改为半透明底色"
                                    };
                                    setting_row_card(ui, "背景模糊", blur_desc, &mut blur);
                                    self.settings.glass_blur = blur;
                                }

                                // 卡片：大小
                                settings_card(ui, |ui| {
                                    if cfg!(test) {
                                        settings_control_row(ui, "大小", 56.0, |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().slider_width = (ui.available_width() - 135.0).clamp(85.0, 180.0);
                                                island_size_slider(ui, &mut self.settings.island_size);
                                                if ui.add_enabled(self.settings.island_size != 100, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                    self.settings.island_size = 100;
                                                }
                                            }).response
                                        });
                                        settings_hint(ui, "文字、图标和岛仔按实际像素重新绘制，放大后依旧清晰；只影响岛体，不影响设置窗口。");
                                    } else {
                                        let mut sz_f = self.settings.island_size as f32;
                                        twinkle_parent_panel(
                                            ui,
                                            "大小",
                                            "文字、图标和岛仔按实际像素重新绘制，放大后依旧清晰；只影响岛体，不影响设置窗口。",
                                            230.0,
                                            30.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(
                                                        ui,
                                                        "tw-island-size-slider",
                                                        &mut sz_f,
                                                        (crate::model::ISLAND_SIZE_MIN as f32)..=(crate::model::ISLAND_SIZE_MAX as f32),
                                                        true,
                                                        "%",
                                                    ) {
                                                        self.settings.island_size = crate::model::island_size_value(sz_f.round() as u32);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                });

                                // 卡片：主题强调色（可展开）
                                settings_card(ui, |ui| {
                                    let acc_open_id = egui::Id::new("tw_accent_subpanel_open");
                                    let mut acc_open = ui.data(|d| d.get_temp::<bool>(acc_open_id)).unwrap_or(false);
                                    let acc_anim_id = egui::Id::new("tw_accent_subpanel_anim");
                                    let mut acc_anim = ui.data(|d| d.get_temp::<f32>(acc_anim_id)).unwrap_or(0.0);
                                    let acc_desc = format!("当前强调色：{}。点击展开选择预设强调色或使用 RGBA 拾色器自定义。", mcfg.custom_accent);
                                    if settings_expand_header(ui, "tw-accent-expand", "主题强调色", &acc_desc, &mut acc_open) {
                                        ui.data_mut(|d| d.insert_temp(acc_open_id, acc_open));
                                    }
                                    settings_subpanel(ui, &mut acc_anim, acc_open, "tw-accent-subpanel", |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().interact_size.y = 24.0;
                                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                                            rgba_color_picker_inline(ui, "custom-accent-main", &mut mcfg.custom_accent);
                                            for (name, hex) in crate::auralsle_ai_status::plugins::ACCENT_PRESETS {
                                                if let Some([r, g, b]) = crate::auralsle_ai_status::plugins::parse_hex_rgb(hex) {
                                                    let (sr, sresp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                                                    ui.painter().rect_filled(sr, 5.0, Color32::from_rgb(r, g, b));
                                                    if mcfg.custom_accent.eq_ignore_ascii_case(hex) {
                                                        ui.painter().rect_stroke(sr, 5.0, egui::Stroke::new(2.0_f32, Color32::WHITE), egui::StrokeKind::Inside);
                                                    }
                                                    if sresp.on_hover_text(format!("{name} ({hex})")).clicked() {
                                                        mcfg.custom_accent = hex.to_owned();
                                                    }
                                                }
                                            }
                                        });
                                    });
                                    ui.data_mut(|d| d.insert_temp(acc_anim_id, acc_anim));
                                });

                                if mcfg.page_switch_anim == 2 {
                                    mcfg.page_switch_anim = 3;
                                }

                                // 卡片：页面切换动画
                                let anim_lbl = match mcfg.page_switch_anim {
                                    0 => "平滑滑动",
                                    1 => "流光渐显",
                                    _ => "磁吸回弹",
                                };
                                setting_select_card(
                                    ui,
                                    "页面切换动画",
                                    "切换灵动岛展开面板内部页面时的过渡动画曲线。",
                                    "island-page-switch-anim",
                                    anim_lbl,
                                    &mut mcfg.page_switch_anim,
                                    &[
                                        (0u8, "平滑滑动"),
                                        (1u8, "流光渐显"),
                                        (3u8, "磁吸回弹"),
                                    ],
                                );

                                // 卡片：显示展开岛左上角标题
                                let prev_show_title = mcfg.show_island_page_title;
                                setting_row_card(
                                    ui,
                                    "显示展开岛左上角标题",
                                    "展开面板时在左上角显示当前页面标题",
                                    &mut mcfg.show_island_page_title,
                                );
                                if mcfg.show_island_page_title != prev_show_title {
                                    let n_st = mcfg.show_island_page_title;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.show_island_page_title = n_st;
                                    });
                                }

                                // 卡片：麦克风 / 摄像头占用指示灯
                                let prev_priv = mcfg.privacy_indicator_enabled;
                                setting_row_card(
                                    ui,
                                    "麦克风 / 摄像头占用指示灯",
                                    "顶栏显示实时录音/录像状态灯，左键静音麦克风、右键切换音频输出",
                                    &mut mcfg.privacy_indicator_enabled,
                                );
                                if mcfg.privacy_indicator_enabled != prev_priv {
                                    let n_pv = mcfg.privacy_indicator_enabled;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.privacy_indicator_enabled = n_pv;
                                    });
                                }

                                if mcfg != before_m {
                                    crate::auralsle_ai_status::config::update(|c| *c = mcfg);
                                }
                        }

                        } else if gen_tab == 2 || gen_tab == 3 {
                            if gen_tab == 2 {
                                settings_label(ui, "岛体显示");
                            } else {
                                settings_label(ui, "时钟与极简");
                            }
                            if gen_tab == 2 {
                            let selected = self.displays.iter().find(|d| d.id == self.settings.display_id);
                            let label = if self.settings.display_id.is_empty() {
                                "跟随主屏".to_owned()
                            } else {
                                selected.map_or_else(|| "所选屏幕未连接".to_owned(), |d| d.label.clone())
                            };
                            let edge = self.settings.dock.label();
                            let disp_desc = if !self.settings.display_id.is_empty() && selected.is_none() {
                                "暂时显示在主屏，重新连接所选屏幕后自动恢复。".to_owned()
                            } else {
                                format!("显示在所选屏幕{edge}；断开时暂时回到主屏。")
                            };
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row(ui, "显示屏", 56.0, |ui| {
                                        egui::ComboBox::from_id_salt("island-display")
                                            .selected_text(&label)
                                            .width(ui.available_width().min(300.0))
                                            .truncate()
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut self.settings.display_id, String::new(), crate::locale::tx("跟随主屏"));
                                                for display in &self.displays {
                                                    ui.selectable_value(&mut self.settings.display_id, display.id.clone(), &display.label);
                                                }
                                            })
                                            .response
                                    });
                                    ui.label(egui::RichText::new(&disp_desc).size(11.0).color(ui.visuals().weak_text_color()));
                                } else {
                                    let mut disp_opts: Vec<(String, &str)> = Vec::with_capacity(self.displays.len() + 1);
                                    disp_opts.push((String::new(), "跟随主屏"));
                                    for d in &self.displays {
                                        disp_opts.push((d.id.clone(), d.label.as_str()));
                                    }
                                    setting_select_row(
                                        ui,
                                        "显示屏",
                                        &disp_desc,
                                        "island-display",
                                        &label,
                                        &mut self.settings.display_id,
                                        &disp_opts,
                                    );
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(crate::locale::tx(&format!("已连接 {} 台显示设备", self.displays.len())))
                                            .size(12.0)
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if twinkle_button(ui, "刷新设备", false).clicked() {
                                            self.displays = crate::display_layout::connected();
                                            crate::monitors::request_refresh();
                                        }
                                    });
                                });
                            });

                            // 卡片：停靠边缘
                            let docks: Vec<(crate::model::Dock, &str)> = crate::model::Dock::ALL.iter().map(|d| (*d, d.label())).collect();
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "停靠", |ui| {
                                        if settings_segmented(ui, &mut self.settings.dock, &docks, 64.0) {
                                            self.settings.island_offset = 0;
                                        }
                                    });
                                    if self.settings.dock.is_side() {
                                        ui.label(egui::RichText::new(crate::locale::tx("收起时竖向排列时间、电池、播放、专注和 AI 额度；展开面板从屏幕边缘滑出。岛仔和岛上歌词只在顶部停靠时显示。")).size(11.0).color(ui.visuals().weak_text_color()));
                                    }
                                } else {
                                    let dock_lbl = self.settings.dock.label();
                                    let dock_desc = if self.settings.dock.is_side() {
                                        "收起时竖向排列时间、电池、播放、专注和 AI 额度；展开面板从屏幕边缘滑出。"
                                    } else {
                                        "选择灵动岛停靠在屏幕顶部、底部、左侧或右侧边缘。"
                                    };
                                    if setting_select_row(ui, "停靠", dock_desc, "island-dock-select", dock_lbl, &mut self.settings.dock, &docks) {
                                        self.settings.island_offset = 0;
                                    }
                                }
                            });

                            let mut mcfg_pos = crate::auralsle_ai_status::config::get();
                            let before_pos = mcfg_pos.clone();

                            // 卡片：锁定岛体位置与回到原点
                            settings_card(ui, |ui| {
                                setting_row(
                                    ui,
                                    "锁定岛体位置",
                                    "锁定灵动岛在屏幕上的停靠与自由拖拽位置，防止日常误拖",
                                    &mut mcfg_pos.island_pos_locked,
                                );
                                twinkle_card_break(ui);
                                let pos_desc = if let Some((fx, fy)) = self.settings.free_pos {
                                    format!("当前自由位置：{:.0}%, {:.0}%", fx * 100.0, fy * 100.0)
                                } else {
                                    format!("当前停靠：{} · 偏移 {}", self.settings.dock.label(), self.settings.island_offset)
                                };
                                settings_control_row_right(ui, &pos_desc, |ui| {
                                    if twinkle_button(ui, "回到原点", self.is_island_displaced()).clicked() {
                                        self.reset_island_to_origin();
                                    }
                                });
                            });

                            // 卡片：展开面板高度比例
                            if !cfg!(test) {
                                settings_card(ui, |ui| {
                                    let mut h_scale_f = mcfg_pos.expanded_h_scale as f32;
                                    twinkle_parent_panel(
                                        ui,
                                        "展开面板高度比例",
                                        "调节灵动岛展开态面板的纵向高度比例（80% – 135%）。",
                                        230.0,
                                        30.0,
                                        |ui| {
                                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                if twinkle_slider_f32(ui, "tw-expanded-h-scale", &mut h_scale_f, 80.0..=135.0, true, "%") {
                                                    mcfg_pos.expanded_h_scale = (h_scale_f.round().clamp(80.0, 135.0)) as u8;
                                                }
                                            });
                                        },
                                    );
                                });
                            }
                            if mcfg_pos != before_pos {
                                crate::auralsle_ai_status::config::update(|c| *c = mcfg_pos.clone());
                            }

                            // 卡片：水平 / 上下位置偏移
                            let side = self.settings.dock.is_side();
                            settings_card(ui, |ui| {
                                ui.add_enabled_ui(!mcfg_pos.island_pos_locked, |ui| {
                                    let limit = crate::model::ISLAND_OFFSET_MAX;
                                    let offset = &mut self.settings.island_offset;
                                    let (less_lbl, more_lbl) = if side { ("偏上", "偏下") } else { ("偏左", "偏右") };
                                    let position = match *offset {
                                        0 => "居中".to_string(),
                                        o if o < 0 => format!("{less_lbl} {}%", -o),
                                        o => format!("{more_lbl} {o}%"),
                                    };
                                    if cfg!(test) {
                                        settings_control_row(ui, if side { "上下位置" } else { "水平位置" }, 56.0, |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                let (less, more, less_tip, more_tip) = if side {
                                                    ("↑", "↓", "向上微调", "向下微调")
                                                } else {
                                                    ("←", "→", "向左微调", "向右微调")
                                                };
                                                if ui.add_enabled(*offset > -limit, egui::Button::new(less).min_size(egui::vec2(26.0, 22.0))).on_hover_text(less_tip).clicked() {
                                                    *offset = (*offset - 5).max(-limit);
                                                }
                                                ui.spacing_mut().slider_width = (ui.available_width() - 155.0).clamp(75.0, 150.0);
                                                ui.add(egui::Slider::new(&mut *offset, -limit..=limit).show_value(false));
                                                if ui.add_enabled(*offset < limit, egui::Button::new(more).min_size(egui::vec2(26.0, 22.0))).on_hover_text(more_tip).clicked() {
                                                    *offset = (*offset + 5).min(limit);
                                                }
                                                if ui.add_enabled(*offset != 0, egui::Button::new(crate::locale::tx("恢复居中"))).clicked() {
                                                    *offset = 0;
                                                }
                                            }).response
                                        });
                                        ui.label(egui::RichText::new(crate::locale::tx(&format!("当前：{position}{}。也可以展开后按住日期时间，拖到屏幕顶部、左侧或右侧；展开面板和通知始终留在屏幕内，换屏或调整大小后保持相对位置。", if mcfg_pos.island_pos_locked { "（已锁定位置）" } else { "" }))).size(11.0).color(ui.visuals().weak_text_color()));
                                    } else {
                                        let mut off_f = *offset as f32;
                                        let pos_desc = format!("当前：{position}。也可以展开后按住日期时间直接拖动位置。");
                                        twinkle_parent_panel(
                                            ui,
                                            if side { "上下位置" } else { "水平位置" },
                                            &pos_desc,
                                            230.0,
                                            30.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(ui, "tw-island-offset-slider", &mut off_f, (-limit as f32)..=(limit as f32), true, "%") {
                                                        *offset = (off_f.round() as i32).clamp(-limit, limit);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                });
                            });

                            // 卡片：OLED 像素偏移
                            settings_card(ui, |ui| {
                                setting_row(
                                    ui,
                                    "OLED 像素偏移",
                                    "收起静止时让岛体每 45 秒沿边缘移动 1 像素（单向最多 3 像素，顶部左右移、左右上下移），减轻 OLED 烧屏且不改动保存位置；展开、点击或拖拽时保持当前位置",
                                    &mut self.settings.oled_shift,
                                );
                            });

                            // 卡片：顶栏适配
                            settings_card(ui, |ui| {
                                setting_row(ui, "顶栏适配", "顶部有菜单栏类软件或任务栏时，选择岛体的显示方式", &mut self.settings.avoid_top_bar);
                                twinkle_card_break(ui);
                                ui.add_enabled_ui(self.settings.avoid_top_bar, |ui| {
                                    settings_control_row_right(ui, "显示方式", |ui| {
                                        settings_segmented(ui, &mut self.settings.top_bar_on_top, &[(false, "避开顶栏"), (true, "灵屿置顶")], 90.0);
                                    });
                                });
                                if self.settings.avoid_top_bar && !self.settings.top_bar_on_top {
                                    let reserved = crate::display_layout::selected(&self.displays, &self.settings.display_id).map_or(0, |d| {
                                        let b = crate::display_layout::placement_bounds(d, true);
                                        (b.top - d.bounds.top).max(0)
                                    });
                                    settings_status(ui, &if reserved > 0 {
                                        format!("已检测到顶栏，岛体下移 {reserved} 像素。")
                                    } else {
                                        "未检测到顶栏；未向系统登记占用区域的顶栏可尝试“灵屿置顶”。".to_string()
                                    }, false);
                                }
                            });

                            // 卡片：岛内键盘导航
                            {
                                let mut mcfg_kb = crate::auralsle_ai_status::config::get();
                                let prev_kb = mcfg_kb.island_keyboard_nav_enabled;
                                settings_card(ui, |ui| {
                                    setting_row(
                                        ui,
                                        "岛内键盘导航",
                                        "展开态鼠标悬停灵屿时支持 ←/→ 切页、1–9 直达、Esc 收起、Space 控制专注",
                                        &mut mcfg_kb.island_keyboard_nav_enabled,
                                    );
                                });
                                if mcfg_kb.island_keyboard_nav_enabled != prev_kb {
                                    let nv = mcfg_kb.island_keyboard_nav_enabled;
                                    crate::auralsle_ai_status::config::update(|c| c.island_keyboard_nav_enabled = nv);
                                }
                            }
                        } else {
                            // 卡片：时间制式
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "时间制式", |ui| {
                                        settings_segmented(ui, &mut self.settings.clock_12h, &[(false, "24 小时"), (true, "12 小时")], 72.0);
                                    });
                                } else {
                                    let c12_lbl = if self.settings.clock_12h { "12 小时" } else { "24 小时" };
                                    setting_select_row(
                                        ui,
                                        "时间制式",
                                        "切换顶栏时钟显示为 24 小时制或 12 小时制。",
                                        "island-clock-12h",
                                        c12_lbl,
                                        &mut self.settings.clock_12h,
                                        &[(false, "24 小时"), (true, "12 小时")],
                                    );
                                }
                            });

                            // 卡片：时段文字
                            settings_card(ui, |ui| {
                                if cfg!(test) {
                                    settings_control_row_right(ui, "时段文字", |ui| {
                                        settings_segmented(ui, &mut self.settings.clock_period, &[(0, "不显示"), (1, "上午 / 下午"), (2, "详细时段")], 72.0);
                                    });
                                    settings_hint(ui, "详细时段：凌晨、上午、中午、下午、傍晚、晚上");
                                } else {
                                    let cp_lbl = match self.settings.clock_period {
                                        1 => "上午 / 下午",
                                        2 => "详细时段",
                                        _ => "不显示",
                                    };
                                    setting_select_row(
                                        ui,
                                        "时段文字",
                                        "详细时段：凌晨、上午、中午、下午、傍晚、晚上。",
                                        "island-clock-period",
                                        cp_lbl,
                                        &mut self.settings.clock_period,
                                        &[(0, "不显示"), (1, "上午 / 下午"), (2, "详细时段")],
                                    );
                                }
                            });

                            // 卡片：日期常驻
                            settings_card(ui, |ui| {
                                let mut date_modes = |ui: &mut egui::Ui| {
                                    use crate::model::ResidentDate;
                                    let modes = [
                                        (ResidentDate::Off, "关闭"),
                                        (ResidentDate::LunarOnly, "仅农历"),
                                        (ResidentDate::Gregorian, "仅公历"),
                                        (ResidentDate::Lunar, "公历＋农历"),
                                    ];
                                    if settings_segmented(ui, &mut self.settings.resident_date, &modes, 52.0) {
                                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                                    }
                                };
                                if ui.available_width() < 360.0 {
                                    ui.label(crate::locale::tx("日期常驻"));
                                    date_modes(ui);
                                } else {
                                    settings_control_row_right(ui, "日期常驻", date_modes);
                                }
                            });

                            // 卡片：显示秒数
                            setting_row_card(ui, "显示秒数", "时间显示为 14:32:08", &mut self.settings.clock_seconds);

                            // 卡片：Mini 胶囊（合并原极简刘海与 Mini 胶囊）
                            settings_card(ui, |ui| {
                                let mut minimal = self.settings.minimal;
                                setting_row(ui, "Mini 胶囊", "收起时化为紧凑 Mini 时间胶囊", &mut minimal);
                                if minimal != self.settings.minimal {
                                    self.set_minimal(minimal);
                                }
                                if !cfg!(test) {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "大胶囊展开方式", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut self.settings.island_open_mode,
                                            &[(0u8, "点击展开"), (1u8, "悬停展开")],
                                            88.0,
                                        );
                                    });
                                }
                                if !cfg!(test) {
                                    let mut mcfg_t = crate::auralsle_ai_status::config::get();
                                    let prev_mode = mcfg_t.hidden_display_mode;
                                    let prev_t = mcfg_t.minimal_time_pill;
                                    let prev_w = mcfg_t.minimal_pill_width;
                                    let pill_len_enabled = self.settings.minimal || mcfg_t.temp_avoid_enabled;
                                    twinkle_card_break(ui);
                                    ui.add_enabled_ui(pill_len_enabled, |ui| {
                                        setting_row(
                                            ui,
                                            "Mini 胶囊显示时间",
                                            "开启后在 Mini 胶囊内显示时间；关闭时保留无文字极简胶囊",
                                            &mut mcfg_t.minimal_time_pill,
                                        );
                                    });
                                    twinkle_card_break(ui);
                                    let mut pw_f = mcfg_t.minimal_pill_width as f32;
                                    ui.add_enabled_ui(pill_len_enabled, |ui| {
                                        twinkle_parent_panel(
                                            ui,
                                            "Mini 胶囊长度",
                                            "顶部时间与 AI 状态 Mini 胶囊宽度（48px–120px）",
                                            220.0,
                                            28.0,
                                            |ui| {
                                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                                    if twinkle_slider_f32(ui, "tw-min-pill-w", &mut pw_f, 48.0..=120.0, true, "px") {
                                                        mcfg_t.minimal_pill_width = (pw_f.round().clamp(48.0, 120.0)) as u8;
                                                    }
                                                });
                                            },
                                        );
                                    });
                                    mcfg_t.hidden_display_mode = 2;
                                    if mcfg_t.hidden_display_mode != prev_mode || mcfg_t.minimal_time_pill != prev_t || mcfg_t.minimal_pill_width != prev_w {
                                        let show_time = mcfg_t.minimal_time_pill;
                                        let nw = mcfg_t.minimal_pill_width;
                                        crate::auralsle_ai_status::config::update(|c| {
                                            c.hidden_display_mode = 2;
                                            c.minimal_time_pill = show_time;
                                            c.minimal_pill_width = nw;
                                        });
                                    }
                                }
                                if cfg!(test) {
                                    twinkle_card_break(ui);
                                    let mut pet = self.settings.pet;
                                    setting_row(ui, "灵屿岛仔", "收起时常驻，播放音乐时一起唱歌", &mut pet);
                                    if pet != self.settings.pet {
                                        self.set_pet(pet);
                                    }
                                }
                            });
                        }
                        if gen_tab == 2 {
                            self.avoidance.settings(ui, &mut self.settings);
                        }
                        } else {

                        // ── Section 5: 故障排除（对齐 Twinkle Tray `SETTINGS_GENERAL_TROUBLESHOOTING`）──
                        if !cfg!(test) {
                            settings_label(ui, "故障排除");

                            // 卡片：诊断报告与运行日志（可展开）
                            settings_card(ui, |ui| {
                                let diag_open_id = egui::Id::new("tw_diag_log_open");
                                let mut diag_open = ui.data(|d| d.get_temp::<bool>(diag_open_id)).unwrap_or(false);
                                let diag_anim_id = egui::Id::new("tw_diag_log_anim");
                                let mut diag_anim = ui.data(|d| d.get_temp::<f32>(diag_anim_id)).unwrap_or(0.0);
                                let install_log_dir = crate::frame_watch::default_log_dir();
                                if settings_expand_header(
                                    ui,
                                    "tw-diag-log-hdr",
                                    "诊断与 Log 提取中心",
                                    "提取运行日志分析卡顿/崩溃原因，或一键打包完整系统环境诊断压缩包。",
                                    &mut diag_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(diag_open_id, diag_open));
                                }
                                settings_subpanel(ui, &mut diag_anim, diag_open, "tw-diag-log-sub", |ui| {
                                    let rep_id = egui::Id::new("auralsle_log_diag_report_v30");
                                    let mut report_text = ui.data(|d| d.get_temp::<String>(rep_id)).unwrap_or_default();
                                    let rec_active = crate::frame_watch::is_user_log_active();
                                    ui.horizontal_wrapped(|ui| {
                                        let rec_btn_txt = if rec_active { "结束并保存日志" } else { "开始记录运行日志" };
                                        if twinkle_button(ui, rec_btn_txt, rec_active).clicked() {
                                            if rec_active {
                                                if let Some((saved, sec, lines)) = crate::frame_watch::stop_user_log() {
                                                    report_text = format!("运行日志已保存（共记录 {} 秒，{} 条事件）：\n{}", sec, lines, saved.display());
                                                    ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                                }
                                            } else {
                                                let p = crate::frame_watch::start_user_log();
                                                report_text = format!("已开始记录运行日志，复现问题后点击「结束并保存日志」：\n{}", p.display());
                                                ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                            }
                                        }
                                        if twinkle_button(ui, "提取并分析 Log 报告", false).clicked() {
                                            let (saved_path, summary) = crate::frame_watch::extract_and_analyze_log_report();
                                            report_text = format!("已导出至：{}\n{}", saved_path.display(), summary);
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                        if twinkle_button(ui, "收集完整诊断包", false).clicked() {
                                            if crate::diagnostics_tool::launch().is_err() {
                                                report_text = "无法启动诊断收集，请从开始菜单打开「收集灵屿诊断」。".to_owned();
                                            } else {
                                                report_text = "已拉起系统诊断收集脚本，完成后将在桌面生成诊断 ZIP 包。".to_owned();
                                            }
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                        if twinkle_button(ui, "打开日志目录", false).clicked() {
                                            #[cfg(target_os = "windows")]
                                            {
                                                let _ = std::process::Command::new("explorer").arg(&install_log_dir).spawn();
                                            }
                                        }
                                        if !report_text.is_empty() && twinkle_button(ui, "复制报告", false).clicked() {
                                            ui.ctx().copy_text(report_text.clone());
                                        }
                                        if twinkle_button(ui, "清空旧日志", false).clicked() {
                                            crate::frame_watch::clear_all_logs();
                                            report_text = "已清空旧诊断日志。".to_owned();
                                            ui.data_mut(|d| d.insert_temp(rep_id, report_text.clone()));
                                        }
                                    });
                                    if !report_text.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(egui::RichText::new(&report_text).size(11.5).monospace());
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(diag_anim_id, diag_anim));
                            });

                            // 卡片：设置备份与恢复（可展开）
                            settings_card(ui, |ui| {
                                let bak_open_id = egui::Id::new("tw_backup_restore_open");
                                let mut bak_open = ui.data(|d| d.get_temp::<bool>(bak_open_id)).unwrap_or(false);
                                let bak_anim_id = egui::Id::new("tw_backup_restore_anim");
                                let mut bak_anim = ui.data(|d| d.get_temp::<f32>(bak_anim_id)).unwrap_or(0.0);
                                if settings_expand_header(
                                    ui,
                                    "tw-backup-restore-hdr",
                                    "备份与恢复设置",
                                    "将当前全部设置导出为 ZIP 或 JSON 归档，或从已有备份文件中恢复。",
                                    &mut bak_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(bak_open_id, bak_open));
                                }
                                settings_subpanel(ui, &mut bak_anim, bak_open, "tw-backup-restore-sub", |ui| {
                                    let status_id = egui::Id::new("auralsle_backup_restore_status");
                                    let mut status_msg: String = ui.data_mut(|d| d.get_temp::<String>(status_id).unwrap_or_default());
                                    let bcfg = crate::auralsle_ai_status::config::get();
                                    let target_backup_dir = if !bcfg.custom_backup_dir.trim().is_empty() {
                                        std::path::PathBuf::from(bcfg.custom_backup_dir.trim())
                                    } else {
                                        crate::model::config_dir()
                                    };
                                    let zip_name = format!("AuraIsle-backup-v{}.zip", env!("CARGO_PKG_VERSION"));
                                    let json_name = format!("AuraIsle-backup-v{}.json", env!("CARGO_PKG_VERSION"));
                                    ui.horizontal_wrapped(|ui| {
                                        if twinkle_button(ui, "导出 ZIP 备份", false).clicked() {
                                            self.save_all_for_backup();
                                            let dest_path = target_backup_dir.join(&zip_name);
                                            match crate::auralsle_ai_status::config::export_settings_backup(&dest_path) {
                                                Ok(m) => status_msg = m,
                                                Err(e) => status_msg = e,
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        if twinkle_button(ui, "导出 JSON 备份", false).clicked() {
                                            self.save_all_for_backup();
                                            let dest_path = target_backup_dir.join(&json_name);
                                            match crate::auralsle_ai_status::config::export_settings_backup(&dest_path) {
                                                Ok(m) => status_msg = m,
                                                Err(e) => status_msg = e,
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        if twinkle_button(ui, "从备份恢复", false).clicked() {
                                            let pick = if !bcfg.custom_restore_file.trim().is_empty() {
                                                Some(std::path::PathBuf::from(bcfg.custom_restore_file.trim()))
                                            } else {
                                                let candidates = [
                                                    target_backup_dir.join(&zip_name),
                                                    target_backup_dir.join(&json_name),
                                                    target_backup_dir.join("auralsle-settings-backup.zip"),
                                                    target_backup_dir.join("auralsle-settings-backup.json"),
                                                ];
                                                let latest = candidates
                                                    .into_iter()
                                                    .filter(|p| p.is_file())
                                                    .max_by_key(|p| {
                                                        p.metadata()
                                                            .and_then(|m| m.modified())
                                                            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                                                    });
                                                #[cfg(windows)]
                                                let picked = latest.or_else(|| {
                                                    if cfg!(test) {
                                                        None
                                                    } else {
                                                        crate::system::pick_files_for("选择灵屿 AuraIsle 备份文件（.zip / .json）", false)
                                                            .ok()
                                                            .and_then(|v| v.into_iter().next())
                                                    }
                                                });
                                                #[cfg(not(windows))]
                                                let picked = latest;
                                                picked
                                            };
                                            match pick {
                                                Some(file) => match crate::auralsle_ai_status::config::import_settings_backup(&file) {
                                                    Ok(m) => {
                                                        self.reload_all_after_restore();
                                                        status_msg = format!("{m}（来源：{}）", file.display());
                                                    }
                                                    Err(e) => status_msg = e,
                                                },
                                                None => status_msg = "未找到备份文件，请先导出备份或点击「选择备份文件…」".to_owned(),
                                            }
                                            ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                        }
                                        #[cfg(windows)]
                                        if !cfg!(test) && twinkle_button(ui, "选择备份文件…", false).clicked() {
                                            if let Ok(files) = crate::system::pick_files_for("选择灵屿 AuraIsle 备份文件（.zip / .json）", false) {
                                                if let Some(file) = files.into_iter().next() {
                                                    match crate::auralsle_ai_status::config::import_settings_backup(&file) {
                                                        Ok(m) => {
                                                            self.reload_all_after_restore();
                                                            status_msg = format!("{m}（来源：{}）", file.display());
                                                        }
                                                        Err(e) => status_msg = e,
                                                    }
                                                    ui.data_mut(|d| d.insert_temp(status_id, status_msg.clone()));
                                                }
                                            }
                                        }
                                        if twinkle_button(ui, "打开备份目录", false).clicked() {
                                            let _ = std::fs::create_dir_all(&target_backup_dir);
                                            #[cfg(target_os = "windows")]
                                            {
                                                let _ = std::process::Command::new("explorer").arg(&target_backup_dir).spawn();
                                            }
                                        }
                                    });
                                    twinkle_card_break(ui);
                                    ui.horizontal_wrapped(|ui| {
                                        if twinkle_button(ui, "恢复默认外观", false).clicked() {
                                            crate::stability::reset_non_destructive_defaults();
                                            self.say("已恢复默认设置（保留语言与陪伴记录）");
                                        }
                                    });
                                    if self.offline_state.is_offline {
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(crate::locale::tx("离线模式 · 显示本地缓存"))
                                                .size(11.5)
                                                .color(Color32::from_rgb(251, 191, 36)),
                                        );
                                    }
                                    if !status_msg.is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(&status_msg).size(12.0));
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(bak_anim_id, bak_anim));
                            });
                            if !cfg!(test) {
                                settings_card(ui, |ui| {
                                    let sync_open_id = egui::Id::new("tw_cloud_sync_open");
                                    let mut sync_open = ui.data(|d| d.get_temp::<bool>(sync_open_id)).unwrap_or(false);
                                    let sync_anim_id = egui::Id::new("tw_cloud_sync_anim");
                                    let mut sync_anim = ui.data(|d| d.get_temp::<f32>(sync_anim_id)).unwrap_or(0.0);
                                    if settings_expand_header(
                                        ui,
                                        "tw-cloud-sync-hdr",
                                        "跨设备加密同步",
                                        "通过同步目录（OneDrive/坚果云）或 WebDAV 自动同步设置、模板、场景、待办与本机日程（可选 AES-256 端到端加密，不含密钥与剪贴板历史）。",
                                        &mut sync_open,
                                    ) {
                                        ui.data_mut(|d| d.insert_temp(sync_open_id, sync_open));
                                    }
                                    settings_subpanel(ui, &mut sync_anim, sync_open, "tw-cloud-sync-sub", |ui| {
                                        let mut scfg = crate::cloud_sync::get_config();
                                        let before_scfg = scfg.clone();
                                        let mut mode_u8 = scfg.mode as u8;
                                        settings_control_row_right(ui, "同步方式", |ui| {
                                            settings_segmented(
                                                ui,
                                                &mut mode_u8,
                                                &[(0u8, "关闭"), (1u8, "同步文件夹"), (2u8, "WebDAV")],
                                                92.0,
                                            );
                                        });
                                        scfg.mode = crate::cloud_sync::SyncMode::from_u8(mode_u8);

                                        let e2e_draft_id = egui::Id::new("sync_e2e_pass_draft");
                                        let wd_draft_id = egui::Id::new("sync_wd_pass_draft");
                                        let mut e2e_draft = ui.data(|d| d.get_temp::<String>(e2e_draft_id).unwrap_or_default());
                                        let mut wd_draft = ui.data(|d| d.get_temp::<String>(wd_draft_id).unwrap_or_default());

                                        if scfg.mode == crate::cloud_sync::SyncMode::LocalFolder {
                                            twinkle_card_break(ui);
                                            settings_control_row_right(ui, "同步文件夹路径", |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut scfg.local_folder)
                                                        .desired_width(220.0)
                                                        .hint_text(crate::locale::tx("如 D:\\OneDrive\\AuraIsle")),
                                                );
                                            });
                                        } else if scfg.mode == crate::cloud_sync::SyncMode::WebDav {
                                            twinkle_card_break(ui);
                                            settings_control_row_right(ui, "WebDAV 服务器地址", |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut scfg.webdav_url)
                                                        .desired_width(220.0)
                                                        .hint_text("https://dav.jianguoyun.com/dav/AuraIsle"),
                                                );
                                            });
                                            settings_control_row_right(ui, "WebDAV 用户名", |ui| {
                                                ui.add(egui::TextEdit::singleline(&mut scfg.webdav_username).desired_width(220.0));
                                            });
                                            settings_control_row_right(ui, "WebDAV 应用密码（存凭据管理器）", |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut wd_draft)
                                                        .password(true)
                                                        .desired_width(152.0)
                                                        .hint_text(crate::locale::tx("已加密存储，重输可更新")),
                                                );
                                                if ui.button(crate::locale::tx("保存")).clicked() && !wd_draft.trim().is_empty() {
                                                    let _ = crate::cloud_sync::save_secret("webdav_password", &wd_draft);
                                                    wd_draft.clear();
                                                    self.say("WebDAV 密码已写入系统凭据管理器");
                                                }
                                            });
                                        }

                                        if scfg.mode != crate::cloud_sync::SyncMode::Disabled {
                                            twinkle_card_break(ui);
                                            setting_row(
                                                ui,
                                                "AES-256 端到端加密",
                                                "开启后使用 PBKDF2 + AES-256-GCM 加密远端数据，口令仅存 Windows 凭据管理器",
                                                &mut scfg.e2e_enabled,
                                            );
                                            if scfg.e2e_enabled {
                                                settings_control_row_right(ui, "端到端加密口令", |ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(&mut e2e_draft)
                                                            .password(true)
                                                            .desired_width(152.0)
                                                            .hint_text(crate::locale::tx("多台设备填写相同口令")),
                                                    );
                                                    if ui.button(crate::locale::tx("保存")).clicked() && !e2e_draft.trim().is_empty() {
                                                        let _ = crate::cloud_sync::save_secret("e2e_passphrase", &e2e_draft);
                                                        e2e_draft.clear();
                                                        self.say("E2E 加密口令已保存到系统凭据管理器");
                                                    }
                                                });
                                            }
                                            setting_number(ui, "自动推送间隔（每 N 分钟）", &mut scfg.auto_sync_interval_mins, 5, 1440, " 分", 1.0);
                                        }

                                        ui.data_mut(|d| {
                                            d.insert_temp(e2e_draft_id, e2e_draft.clone());
                                            d.insert_temp(wd_draft_id, wd_draft.clone());
                                        });
                                        if scfg != before_scfg {
                                            crate::cloud_sync::save_config(scfg.clone());
                                        }

                                        let rstatus = crate::cloud_sync::runtime_status();
                                        twinkle_card_break(ui);
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.add_enabled(!rstatus.busy, egui::Button::new(crate::locale::tx("立即推送到云端/目录"))).clicked() {
                                                self.save_all_for_backup();
                                                crate::cloud_sync::trigger_sync_async(
                                                    crate::cloud_sync::SyncOp::Push,
                                                    (!e2e_draft.trim().is_empty()).then_some(e2e_draft.clone()),
                                                    (!wd_draft.trim().is_empty()).then_some(wd_draft.clone()),
                                                    ctx.clone(),
                                                );
                                            }
                                            if ui.add_enabled(!rstatus.busy, egui::Button::new(crate::locale::tx("从云端/目录拉取"))).clicked() {
                                                crate::cloud_sync::trigger_sync_async(
                                                    crate::cloud_sync::SyncOp::Pull,
                                                    (!e2e_draft.trim().is_empty()).then_some(e2e_draft.clone()),
                                                    (!wd_draft.trim().is_empty()).then_some(wd_draft.clone()),
                                                    ctx.clone(),
                                                );
                                            }
                                        });
                                        if !rstatus.status_msg.is_empty() {
                                            ui.add_space(4.0);
                                            ui.label(
                                                egui::RichText::new(&rstatus.status_msg)
                                                    .size(12.0)
                                                    .color(if rstatus.is_error { Color32::from_rgb(248, 113, 113) } else { theme::GREEN }),
                                            );
                                        }

                                        let rollbacks = crate::cloud_sync::list_rollbacks();
                                        if !rollbacks.is_empty() {
                                            ui.add_space(4.0);
                                            ui.label(egui::RichText::new(crate::locale::tx("拉取前回滚快照（最多保留 5 份）：")).size(11.5).color(theme::GRAY));
                                            for (lbl, path) in rollbacks {
                                                ui.horizontal(|ui| {
                                                    ui.label(egui::RichText::new(&lbl).small().monospace());
                                                    if ui.small_button(crate::locale::tx("回滚此版本")).clicked() {
                                                        match crate::cloud_sync::restore_rollback_file(&path) {
                                                            Ok(n) => {
                                                                self.reload_all_after_restore();
                                                                self.say(format!("已回滚 {n} 个配置文件"));
                                                            }
                                                            Err(e) => self.say(e),
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                    });
                                    ui.data_mut(|d| d.insert_temp(sync_anim_id, sync_anim));
                                });
                            }
                        }
                        }
                    }
                    1=>{
                        let mut mcfg = crate::auralsle_ai_status::config::get();
                        if music_sub_tab == 1 {
                            settings_label(ui, "播放与歌词");
                            settings_card(ui, |ui| {
                                let mut mh_toggle = mcfg.music_auto_hide_when_idle;
                                setting_row(
                                    ui,
                                    "仅在有媒体播放时显示音乐岛",
                                    "有媒体播放时自动显示音乐页，空闲时隐藏",
                                    &mut mh_toggle,
                                );
                                if mh_toggle != mcfg.music_auto_hide_when_idle {
                                    mcfg.music_auto_hide_when_idle = mh_toggle;
                                    crate::auralsle_ai_status::config::update(|c| c.music_auto_hide_when_idle = mh_toggle);
                                    self.dots_target();
                                }
                                twinkle_card_break(ui);
                                setting_row(ui, "岛上歌词", "收起时显示当前句；无同步歌词时显示封面和歌名", &mut self.settings.island_lyrics);
                                twinkle_card_break(ui);
                                setting_row(ui, "展开时显示歌词", "启用同步歌词抓取与展开页歌词显示", &mut self.settings.lyrics_enabled);
                                self.show_lyrics = self.settings.lyrics_enabled;
                                twinkle_card_break(ui);
                                let mut wh = mcfg.auralsle_word_highlight;
                                setting_row(ui, "逐字高亮与发光", "跟随演唱进度点亮并辉光渲染当前歌词原文", &mut wh);
                                if wh != mcfg.auralsle_word_highlight {
                                    mcfg.auralsle_word_highlight = wh;
                                    crate::auralsle_ai_status::config::update(|c| c.auralsle_word_highlight = wh);
                                }
                            });

                            settings_card(ui, |ui| {
                                settings_control_row_right(ui, "歌词翻译", |ui| {
                                    let mut tr_mode: u8 = if !mcfg.auralsle_show_translation && !mcfg.auralsle_compact_translation {
                                        0
                                    } else if mcfg.auralsle_compact_translation {
                                        2
                                    } else {
                                        1
                                    };
                                    if settings_segmented(
                                        ui,
                                        &mut tr_mode,
                                        &[(0u8, "关闭"), (1u8, "仅展开"), (2u8, "收起+展开")],
                                        74.0,
                                    ) {
                                        let (sh, co) = match tr_mode {
                                            0 => (false, false),
                                            2 => (true, true),
                                            _ => (true, false),
                                        };
                                        mcfg.auralsle_show_translation = sh;
                                        mcfg.auralsle_compact_translation = co;
                                        crate::auralsle_ai_status::config::update(|c| {
                                            c.auralsle_show_translation = sh;
                                            c.auralsle_compact_translation = co;
                                        });
                                    }
                                });
                                twinkle_card_break(ui);
                                let mut advance = -self.settings.lyric_delay_ms as f64 / 1000.0;
                                if setting_number(ui, "时间偏移（正数提前，负数延后）", &mut advance, -5.0, 5.0, " 秒", 0.1) {
                                    self.settings.lyric_delay_ms = (-advance * 1000.0).round() as i32;
                                }
                            });

                            settings_card(ui, |ui| {
                                settings_control_row_right(ui, "逐字动效", |ui| {
                                    let cur_wm = crate::lyric_fx::WordMotion::from_u8(mcfg.lyric_word_motion);
                                    egui::ComboBox::from_id_salt("lyric-word-motion-combo")
                                        .selected_text(crate::locale::tx(cur_wm.label_zh()))
                                        .width(120.0)
                                        .show_ui(ui, |ui| {
                                            for m in crate::lyric_fx::WordMotion::ALL {
                                                let active = m as u8 == mcfg.lyric_word_motion;
                                                if ui.selectable_label(active, crate::locale::tx(m.label_zh())).clicked() {
                                                    let v = m as u8;
                                                    mcfg.lyric_word_motion = v;
                                                    crate::auralsle_ai_status::config::update(|c| c.lyric_word_motion = v);
                                                }
                                            }
                                        });
                                });
                                twinkle_card_break(ui);
                                settings_control_row_right(ui, "换行动效", |ui| {
                                    let cur_tr = crate::lyric_fx::LyricTransition::from_u8(mcfg.lyric_transition);
                                    egui::ComboBox::from_id_salt("lyric-transition-combo")
                                        .selected_text(crate::locale::tx(cur_tr.label_zh()))
                                        .width(120.0)
                                        .show_ui(ui, |ui| {
                                            for t in crate::lyric_fx::LyricTransition::ALL {
                                                let active = t as u8 == mcfg.lyric_transition;
                                                if ui.selectable_label(active, crate::locale::tx(t.label_zh())).clicked() {
                                                    let v = t as u8;
                                                    mcfg.lyric_transition = v;
                                                    crate::auralsle_ai_status::config::update(|c| c.lyric_transition = v);
                                                }
                                            }
                                        });
                                });
                                twinkle_card_break(ui);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new(crate::locale::tx("歌词粒子（可叠加）")).size(12.5));
                                    ui.add_space(6.0);
                                    let mut dirty_p = false;
                                    dirty_p |= ui.toggle_value(&mut mcfg.lyric_particle_emoji, crate::locale::tx("音符 Emoji")).changed();
                                    dirty_p |= ui.toggle_value(&mut mcfg.lyric_particle_snow, crate::locale::tx("飘雪")).changed();
                                    dirty_p |= ui.toggle_value(&mut mcfg.lyric_particle_petals, crate::locale::tx("樱花")).changed();
                                    dirty_p |= ui.toggle_value(&mut mcfg.lyric_particle_stars, crate::locale::tx("星芒")).changed();
                                    if dirty_p {
                                        let (e, s, pe, st) = (mcfg.lyric_particle_emoji, mcfg.lyric_particle_snow, mcfg.lyric_particle_petals, mcfg.lyric_particle_stars);
                                        crate::auralsle_ai_status::config::update(|c| {
                                            c.lyric_particle_emoji = e;
                                            c.lyric_particle_snow = s;
                                            c.lyric_particle_petals = pe;
                                            c.lyric_particle_stars = st;
                                        });
                                    }
                                });
                                twinkle_card_break(ui);
                                let mut sat_en = mcfg.satellite_island_enabled;
                                setting_row(ui, "右侧卫星岛", "多个活跃任务时在主岛右侧显示圆形进度环副任务岛", &mut sat_en);
                                if sat_en != mcfg.satellite_island_enabled {
                                    mcfg.satellite_island_enabled = sat_en;
                                    crate::auralsle_ai_status::config::update(|c| c.satellite_island_enabled = sat_en);
                                }
                            });

                            settings_card(ui, |ui| {
                                let adv_open_id = egui::Id::new("auralsle_music_adv_open");
                                let adv_anim_id = egui::Id::new("auralsle_music_adv_anim");
                                let mut adv_open = ui.data(|d| d.get_temp::<bool>(adv_open_id).unwrap_or(false));
                                let mut adv_anim = ui.data(|d| d.get_temp::<f32>(adv_anim_id).unwrap_or(0.0));
                                if settings_expand_header(
                                    ui,
                                    "tw-music-adv-hdr",
                                    "更多与微调",
                                    "切回时长、歌词岛长度、AI 状态、双行预告、翻译按钮与插件样式",
                                    &mut adv_open,
                                ) {
                                    ui.data_mut(|d| d.insert_temp(adv_open_id, adv_open));
                                }
                                settings_subpanel(ui, &mut adv_anim, adv_open, "tw-music-adv-sub", |ui| {
                                    let mut p_ret = mcfg.music_pause_return_secs;
                                    if setting_number(ui, "暂停多少秒后自动切回默认页面（0 = 不切回）", &mut p_ret, 0, 3600, " 秒", 1.0) {
                                        mcfg.music_pause_return_secs = p_ret;
                                        crate::auralsle_ai_status::config::update(|c| c.music_pause_return_secs = p_ret);
                                    }
                                    twinkle_card_break(ui);
                                    ui.add_enabled_ui(self.settings.island_lyrics, |ui| {
                                        let mut ly_w = mcfg.lyric_island_width.clamp(200, 440) as u32;
                                        if setting_number(ui, "歌词岛长度（默认 300 px）", &mut ly_w, 200, 440, " px", 10.0) {
                                            let w16 = ly_w.clamp(200, 440) as u16;
                                            mcfg.lyric_island_width = w16;
                                            crate::auralsle_ai_status::config::update(|c| c.lyric_island_width = w16);
                                        }
                                        let mut m_ai = mcfg.music_show_ai_status;
                                        setting_row(ui, "歌词岛显示 AI 工作状态", "AI 运行时在收起态歌词岛显示图标与状态灯", &mut m_ai);
                                        if m_ai != mcfg.music_show_ai_status {
                                            mcfg.music_show_ai_status = m_ai;
                                            crate::auralsle_ai_status::config::update(|c| c.music_show_ai_status = m_ai);
                                        }
                                        let mut ly_tc = mcfg.lyric_island_time_capsule;
                                        setting_row(ui, "歌词岛左侧显示时间胶囊", "收起态歌词岛左侧显示同材质时间胶囊", &mut ly_tc);
                                        if ly_tc != mcfg.lyric_island_time_capsule {
                                            mcfg.lyric_island_time_capsule = ly_tc;
                                            crate::auralsle_ai_status::config::update(|c| c.lyric_island_time_capsule = ly_tc);
                                        }
                                        let mut ly_foc = mcfg.lyric_island_show_focus;
                                        setting_row(ui, "歌词胶囊内嵌番茄钟倒计时", "收起态歌词岛右侧显示番茄钟倒计时与图标", &mut ly_foc);
                                        if ly_foc != mcfg.lyric_island_show_focus {
                                            mcfg.lyric_island_show_focus = ly_foc;
                                            crate::auralsle_ai_status::config::update(|c| c.lyric_island_show_focus = ly_foc);
                                        }
                                    });
                                    twinkle_card_break(ui);
                                    crate::auralsle_music_editor::show_auralsle_music_tab(ui, self, &mut mcfg, 1);
                                    #[cfg(feature="sdk-js")]
                                    if self.settings.lyrics_enabled || self.settings.island_lyrics {
                                        if self.plugins.appearance_picker(ui, crate::sdk_spike::local::appearance_assets::Kind::Lyrics, None) {
                                            if self.plugins.lyrics_surface(true).is_some() {
                                                if crate::sdk_spike::local::plugin_setting_switch_row(
                                                    ui,
                                                    "island-lyric-style",
                                                    "岛上歌词样式",
                                                    "收起时使用所选插件样式",
                                                    self.settings.island_lyric_style,
                                                    true,
                                                ) {
                                                    self.settings.island_lyric_style = !self.settings.island_lyric_style;
                                                }
                                            }
                                            if self.plugins.lyrics_surface(false).is_some() {
                                                if crate::sdk_spike::local::plugin_setting_switch_row(
                                                    ui,
                                                    "expanded-lyric-style",
                                                    "展开页歌词样式",
                                                    "展开时使用所选插件样式",
                                                    self.settings.expanded_lyric_style,
                                                    true,
                                                ) {
                                                    self.settings.expanded_lyric_style = !self.settings.expanded_lyric_style;
                                                }
                                            }
                                        }
                                    }
                                });
                                ui.data_mut(|d| d.insert_temp(adv_anim_id, adv_anim));
                            });
                        } else {
                            crate::auralsle_music_editor::show_auralsle_music_tab(ui, self, &mut mcfg, music_sub_tab);
                        }
                    }
                    2=>{
                        settings_card(ui,|ui|{
                            setting_number(ui,"专注时长",&mut self.settings.focus_minutes,1,180," 分钟",1.0);
                        });
                        settings_card(ui,|ui|{
                            setting_number(ui,"休息时长",&mut self.settings.rest_minutes,1,60," 分钟",1.0);
                        });
                    }
                    3=>{
                        settings_card(ui,|ui|{
                            let old_remind=self.water.remind;
                            setting_row(ui,"定时喝水提醒","达到每日目标后停止提醒",&mut self.water.remind);
                            if self.water.remind!=old_remind{self.water.save();self.confirm_health_reminder(HealthReminder::Water);}
                            twinkle_card_break(ui);
                            if setting_number(ui,"每日目标",&mut self.water.goal_ml,500,6000," ml",50.0){self.water.save();}
                            setting_number(ui,"每次记录",&mut self.settings.serving_ml,50,1000," ml",25.0);
                            ui.add_enabled_ui(self.water.remind, |ui| {
                                setting_number(ui,"提醒间隔",&mut self.settings.water_minutes,5,180," 分钟",1.0);
                            });
                        });
                        settings_label(ui,"久坐提醒");
                        settings_card(ui,|ui|{
                            let old_sit=self.settings.sit_remind;
                            setting_row(ui,"定时久坐提醒","锁屏或确认「知道了 / 起身了」后重新计时；只看屏幕不动鼠标也照样计时",&mut self.settings.sit_remind);
                            if self.settings.sit_remind!=old_sit {self.confirm_health_reminder(HealthReminder::Sit);}
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.sit_remind, |ui| {
                                setting_number(ui,"久坐时长",&mut self.settings.sit_minutes,15,180," 分钟",1.0);
                            });
                        });
                        settings_label(ui,"提醒时段");
                        settings_card(ui,|ui|{
                            twinkle_parent_panel(ui, "提醒时段", "喝水和久坐提醒仅在此时间段内弹出。", 264.0, 30.0, |ui| {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        number_stepper(ui,&mut self.settings.water_start,0,23," 时",1,36.0);
                                        ui.label(crate::locale::tx("至"));
                                        number_stepper(ui,&mut self.settings.water_end,0,24," 时",1,36.0);
                                    });
                                });
                            });
                            twinkle_card_break(ui);
                            setting_row(ui,"午休不提醒","午休时间内喝水和久坐都不弹提醒",&mut self.settings.lunch_rest);
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.lunch_rest, |ui| {
                                twinkle_parent_panel(ui, "午休时间", "", 264.0, 30.0, |ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            time_stepper(ui,&mut self.settings.lunch_start,"lunch-start");
                                            ui.label(crate::locale::tx("至"));
                                            time_stepper(ui,&mut self.settings.lunch_end,"lunch-end");
                                        });
                                    });
                                });
                            });
                        });
                    }
                    4=>{
                        settings_label(ui,"待办清单");
                        settings_card(ui,|ui|{
                            ui.label(egui::RichText::new(crate::locale::tx("在待办页添加、编辑任务并设置提醒时间。")).size(13.0));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开待办页"))).clicked(){self.settings_open=false;self.show_page(4);}
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let tasks_on = self.module_on(crate::app::TODO_PAGE);
                            crate::sdk_spike::live_settings(ui);
                    self.plugins.settings(ui, "tasks", tasks_on);
                        }
                    }
                    5=>{
                        settings_label(ui,"置物架");
                        settings_card(ui,|ui|{
                            ui.label(egui::RichText::new(crate::locale::tx("保存文件位置，移除条目不会删除原文件。")).size(13.0));
                            ui.label(egui::RichText::new(crate::locale::tx(&format!("当前 {} 项",self.shelf.items.len()))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开置物架"))).clicked(){self.settings_open=false;self.shelf_tab=0;self.show_page(3);}
                            if !cfg!(test) {
                                twinkle_card_break(ui);
                                let mut mcfg_sc = crate::auralsle_ai_status::config::get();
                                let prev_sc = mcfg_sc.shelf_auto_capture_screenshots;
                                setting_row(
                                    ui,
                                    "截图自动收入置物架",
                                    "剪贴板捕获新截图时自动放入置物架首位方便拖出",
                                    &mut mcfg_sc.shelf_auto_capture_screenshots,
                                );
                                if mcfg_sc.shelf_auto_capture_screenshots != prev_sc {
                                    let nv = mcfg_sc.shelf_auto_capture_screenshots;
                                    crate::auralsle_ai_status::config::update(|c| c.shelf_auto_capture_screenshots = nv);
                                }
                            }
                        });
                        settings_label(ui,"剪贴板");
                        settings_card(ui,|ui|{
                            setting_row(ui,if cfg!(test){"记录剪贴板"}else{"记录剪贴板文字与图片"},if cfg!(test){"在置物架的「剪贴板」里查看最近复制的文字，点一下再次复制"}else{"自动保存复制的文字与图片，点击即可再次粘贴"},&mut self.settings.clipboard_history);
                            if !cfg!(test) {
                                let mut mcfg_c = crate::auralsle_ai_status::config::get();
                                let prev_auto = mcfg_c.copy_auto_open_clipboard;
                                let prev_secs = mcfg_c.copy_auto_open_secs;
                                let prev_cmode = mcfg_c.clipboard_ui_mode;
                                let prev_apaste = mcfg_c.clipboard_auto_paste;
                                let prev_close_mode = mcfg_c.clipboard_close_mode;
                                let prev_close_delay = mcfg_c.clipboard_close_delay_secs;
                                let prev_secret_mode = mcfg_c.clipboard_secret_mode;
                                twinkle_card_break(ui);
                                ui.add_enabled_ui(self.settings.clipboard_history, |ui| {
                                    settings_control_row_right(ui, "剪贴板界面方案", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_c.clipboard_ui_mode,
                                            &[
                                                (0u8, "图文卡片"),
                                                (1u8, "紧凑列表"),
                                            ],
                                            124.0,
                                        );
                                    });
                                    setting_row(
                                        ui,
                                        "点击条目直接粘贴到当前窗口",
                                        "点击文字或图片卡片后自动写回剪贴板并粘贴",
                                        &mut mcfg_c.clipboard_auto_paste,
                                    );
                                    twinkle_card_break(ui);
                                    let close_lbl = match mcfg_c.clipboard_close_mode {
                                        0 => "鼠标离开就收起",
                                        2 => "粘贴后 N 秒后收起",
                                        _ => "点击空白区域后收起",
                                    };
                                    setting_select_row(
                                        ui,
                                        "粘贴/复制后收起方式",
                                        "选择在剪贴板点击粘贴或复制条目后的灵动岛收起策略（鼠标离开、点击空白处或延时收起）",
                                        "clipboard-close-mode",
                                        close_lbl,
                                        &mut mcfg_c.clipboard_close_mode,
                                        &[
                                            (0u8, "鼠标离开就收起"),
                                            (1u8, "点击空白区域后收起"),
                                            (2u8, "粘贴后 N 秒后收起"),
                                        ],
                                    );
                                    ui.add_space(2.0);
                                    ui.add_enabled_ui(mcfg_c.clipboard_close_mode == 2, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(egui::RichText::new(crate::locale::tx("粘贴后停留秒数")).size(12.0));
                                            ui.spacing_mut().slider_width = (layout_avail_w(ui) - 190.0).clamp(90.0, 180.0);
                                            ui.add(egui::Slider::new(&mut mcfg_c.clipboard_close_delay_secs, 1..=15).suffix(crate::locale::tx(" 秒")));
                                            if ui.add_enabled(mcfg_c.clipboard_close_delay_secs != 3, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                mcfg_c.clipboard_close_delay_secs = 3;
                                            }
                                        });
                                    });
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "敏感凭据防护（Key / JWT / 私钥）", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_c.clipboard_secret_mode,
                                            &[
                                                (0u8, "60秒脱敏"),
                                                (1u8, "彻底跳过"),
                                            ],
                                            136.0,
                                        );
                                    });
                                    setting_row(
                                        ui,
                                        "复制后打开岛优先展开剪贴板",
                                        "复制内容后在有效秒数内打开灵动岛时默认展开剪贴板",
                                        &mut mcfg_c.copy_auto_open_clipboard,
                                    );
                                    ui.add_enabled_ui(mcfg_c.copy_auto_open_clipboard, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(egui::RichText::new(crate::locale::tx("有效时间窗口")).size(12.0));
                                            ui.spacing_mut().slider_width = (layout_avail_w(ui) - 190.0).clamp(90.0, 180.0);
                                            ui.add(egui::Slider::new(&mut mcfg_c.copy_auto_open_secs, 1..=60).suffix(crate::locale::tx(" 秒")));
                                            if ui.add_enabled(mcfg_c.copy_auto_open_secs != 10, egui::Button::new(crate::locale::tx("恢复默认"))).clicked() {
                                                mcfg_c.copy_auto_open_secs = 10;
                                            }
                                        });
                                    });
                                });
                                if mcfg_c.clipboard_ui_mode != prev_cmode
                                    || mcfg_c.clipboard_auto_paste != prev_apaste
                                    || mcfg_c.clipboard_close_mode != prev_close_mode
                                    || mcfg_c.clipboard_close_delay_secs != prev_close_delay
                                    || mcfg_c.clipboard_secret_mode != prev_secret_mode
                                {
                                    let ncm = mcfg_c.clipboard_ui_mode;
                                    let nap = mcfg_c.clipboard_auto_paste;
                                    let nclm = mcfg_c.clipboard_close_mode;
                                    let ncld = mcfg_c.clipboard_close_delay_secs;
                                    let nsec = mcfg_c.clipboard_secret_mode;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.clipboard_ui_mode = ncm;
                                        c.clipboard_auto_paste = nap;
                                        c.clipboard_close_mode = nclm;
                                        c.clipboard_close_delay_secs = ncld;
                                        c.clipboard_secret_mode = nsec;
                                    });
                                }
                                if mcfg_c.copy_auto_open_clipboard != prev_auto || mcfg_c.copy_auto_open_secs != prev_secs {
                                    let na = mcfg_c.copy_auto_open_clipboard;
                                    let ns = mcfg_c.copy_auto_open_secs;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.copy_auto_open_clipboard = na;
                                        c.copy_auto_open_secs = ns;
                                    });
                                }
                                twinkle_card_break(ui);
                            }
                            ui.label(egui::RichText::new(crate::locale::tx(&format!("本机保存最近 {} 条文本及最多 {} 张未固定图片，重新打开后可继续使用。API Key / JWT / 私钥默认仅内存脱敏 60 秒自毁，永不落盘。",crate::clipboard::MAX_RECENT,crate::clipboard::MAX_CLIP_IMAGES))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.add_space(5.0);
                            if ui.add_sized([120.0,32.0],egui::Button::new(crate::locale::tx("打开剪贴板"))).clicked(){self.settings_open=false;if cfg!(test){self.shelf_tab=1;self.show_page(3);}else{self.show_page(12);}}
                            if !cfg!(test) {
                                ui.add_space(8.0);
                                ui.collapsing(crate::locale::tx("可复用模板片段（支持 {date} / {time} / {datetime} / {weekday}）"), |ui| {
                                    let draft_id = egui::Id::new("clip-snip-settings-draft");
                                    let (mut d_title, mut d_trig, mut d_body) = ui.ctx().data(|d| {
                                        d.get_temp::<(String, String, String)>(draft_id).unwrap_or_default()
                                    });
                                    for snip in crate::clipboard::snippets_snapshot() {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(&snip.trigger).small().monospace());
                                            ui.label(egui::RichText::new(&snip.title).strong());
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button("×").clicked() {
                                                    crate::clipboard::remove_snippet(&snip.id);
                                                }
                                            });
                                        });
                                    }
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut d_title).desired_width(110.0).hint_text(crate::locale::tx("模板标题")));
                                        ui.add(egui::TextEdit::singleline(&mut d_trig).desired_width(72.0).hint_text("/tag"));
                                    });
                                    ui.add(egui::TextEdit::singleline(&mut d_body).desired_width(layout_avail_w(ui) - 16.0).hint_text(crate::locale::tx("正文内容，如：【{date} {weekday}】")));
                                    if ui.button(crate::locale::tx("添加模板片段")).clicked() {
                                        if let Ok(_) = crate::clipboard::add_snippet(&d_title, &d_trig, &d_body) {
                                            d_title.clear();
                                            d_trig.clear();
                                            d_body.clear();
                                        }
                                    }
                                    ui.ctx().data_mut(|d| d.insert_temp(draft_id, (d_title, d_trig, d_body)));
                                });
                            }
                        });
                    }
                    6=>{
                        settings_segmented(
                            ui,
                            &mut self.notice_tab_sub,
                            &[(0u8, "通用"), (1u8, "应用与来源")],
                            96.0,
                        );
                        ui.add_space(10.0);
                        if self.notice_tab_sub == 0 {
                            self.draw_notice_general_settings(ui);
                        } else {
                            self.draw_notice_apps_settings(ui);
                        }
                    }
                    7=>{
                        settings_label(ui,"邮件提醒");
                        settings_card(ui,|ui|{
                            setting_row(ui,"新邮件提醒","新邮件到达时显示提醒；岛上歌词模式显示右侧图标",&mut self.settings.mail_enabled);
                            twinkle_card_break(ui);
                            setting_row(ui,"仅提醒验证码邮件","所有邮箱共用。其他邮件静默收进列表，可随时查看。",&mut self.settings.mail_code_only_notifications);
                            twinkle_card_break(ui);
                            let sync_before=self.settings.mail_sync_operations;
                            ui.add_enabled_ui(self.mail.manage.pending.is_empty(),|ui|{
                                setting_row(ui,"同步邮件操作到邮箱","开启后同步已读、删除和恢复；关闭时仅整理灵屿 AuraIsle 中的记录",&mut self.settings.mail_sync_operations);
                            });
                            if sync_before!=self.settings.mail_sync_operations{self.mail_manage_mode_changed();}
                            ui.label(egui::RichText::new(crate::locale::tx("切换开关不会补交之前的本机操作。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                            twinkle_card_break(ui);
                            setting_row(ui,"验证码高亮","识别到验证码时在岛上放大显示，点击即复制",&mut self.settings.mail_code);
                            twinkle_card_break(ui);
                            ui.add_enabled_ui(self.settings.mail_code,|ui|{
                                setting_row(ui,"避让时弹出验证码","自动避让时短暂显示新收到的验证码，点击即可复制",&mut self.settings.mail_code_popup);
                            });
                            twinkle_card_break(ui);
                            setting_choices(ui,"验证码隐藏",&mut self.settings.mail_code_hide_seconds,[30,60,300],"秒");
                            ui.label(crate::locale::tx("默认 60 秒。明确有效时长更短时提前隐藏；历史邮件默认隐藏。隐藏不代表失效，主动查看后 15 秒再次隐藏。"));
                            setting_choices(ui,"检查间隔",&mut self.settings.mail_interval,[60,120,300],"秒");
                            ui.label(egui::RichText::new(crate::locale::tx("支持推送时实时收信，并每 10 秒补查；以上间隔仅用于不支持推送的邮箱。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                            twinkle_card_break(ui);
                            setting_choices(ui,"会议提前",&mut self.settings.mail_ics,[5,15,30],"分钟");
                            ui.label(egui::RichText::new(crate::locale::tx("根据邮件中的日历邀请提醒，与日程设置共用。")).size(11.5).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));
                        });
                        settings_label(ui,"已添加的邮箱");
                        settings_card(ui,|ui|{
                            if self.mail.accounts.is_empty(){ui.label(egui::RichText::new(crate::locale::tx("还没有邮箱。在下面添加，保存后自动连接。")).size(12.0).color(settings_color(ctx,Color32::from_gray(195),Color32::from_gray(60))));}
                            let total=self.mail.accounts.len();
                            let(mut changed,mut remove,mut test)=(false,None,None);
                            for i in 0..total{
                                let(email,provider)=(self.mail.accounts[i].email.clone(),self.mail.accounts[i].provider);
                                let status=self.mail.status_of(&email).label();
                                let mut on=self.mail.accounts[i].enabled;
                                if i>0{twinkle_card_break(ui);}
                                ui.label(egui::RichText::new(&email).size(13.0).color(settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))));
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("{} · {}",provider.label(),status))).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                                if provider == crate::mail::Provider::Gmail
                                    && mail_connection_choice(ui, ("mail-account-connection", email.as_str()), &mut self.mail.accounts[i].use_windows_proxy)
                                {
                                    changed = true;
                                    self.mail.note = format!("{email}：连接方式已更新");
                                }
                                ui.horizontal(|ui|{
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::locale::tx("测试"))).clicked(){test=Some(i);}
                                    if ui.add_sized([66.0,30.0],egui::Button::new(crate::locale::tx("删除"))).clicked(){remove=Some(i);}
                                    ui.add_space(8.0);
                                    ui.label(egui::RichText::new(crate::locale::tx("启用")).size(12.0).color(settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))));
                                    if switch(ui,&mut on){self.mail.accounts[i].enabled=on;changed=true;}
                                });
                            }
                            if changed{self.mail_accounts_changed();}
                            if let Some(i)=remove{
                                let email=self.mail.accounts[i].email.clone();
                                let credential=self.mail.accounts[i].credential_key();
                                self.mail.accounts.remove(i);
                                crate::mail::secrets::delete(&credential);
                                self.mail.status.remove(&email.to_ascii_lowercase());
                                self.mail.note=format!("{email}：已移除，凭据已从系统凭据管理器删除");
                                self.mail_accounts_changed();
                            }
                            if let Some(i)=test{
                                let account=self.mail.accounts[i].clone();
                                if let Err(error)=account.endpoint(){
                                    self.mail.note=error;
                                }else{
                                match crate::mail::secrets::load(&account.credential_key()){
                                    Ok(pass)=>{self.mail.testing=Some(account.email.clone());self.mail.note=format!("{}：正在测试连接…",account.email);self.pending.push(Cmd::MailTest(account,pass));}
                                    Err(e)=>self.mail.note=format!("{}：{e}",account.email),
                                }
                                }
                            }
                        });
                        settings_label(ui,"添加邮箱");
                        settings_card(ui,|ui|{
                            settings_control_row(ui,"邮箱服务",56.0,|ui|{
                                ui.horizontal(|ui| {
                                    let p_opts: Vec<(crate::mail::Provider, &str)> = crate::mail::Provider::ALL.iter().map(|p| (*p, p.label())).collect();
                                    react_bits_combo(ui, "mail-provider", self.mail.form.provider.label(), 160.0, &mut self.mail.form.provider, &p_opts);
                                }).response
                            });
                            ui.add_space(5.0);
                            let microsoft=self.mail.form.provider==crate::mail::Provider::Microsoft;
                            ui.label(egui::RichText::new(crate::locale::tx(if microsoft{"连接微软邮箱"}else{"获取授权码或专用密码"})).size(12.5).strong());
                            ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(self.mail.form.provider.hint())).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55)))).wrap());
                            let (label,url)=self.mail.form.provider.setup_link();
                            if !url.is_empty() && ui.link(crate::locale::tx(label)).clicked(){self.pending.push(Cmd::OpenUrl(url.into()));}
                            ui.add_space(8.0);
                            if self.mail.form.provider==crate::mail::Provider::Custom {
                                settings_control_row(ui,"IMAP 主机",80.0,|ui|{ui.text_edit_singleline(&mut self.mail.form.custom.host)});
                                settings_control_row(ui,"TLS 端口",80.0,|ui|{ui.add(egui::DragValue::new(&mut self.mail.form.custom.port).range(1..=65535))});
                                settings_control_row(ui,"登录用户名",80.0,|ui|{ui.add(egui::TextEdit::singleline(&mut self.mail.form.custom.username).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("留空使用邮箱地址")))});
                            }
                            if !microsoft{
                            let gmail = self.mail.form.provider == crate::mail::Provider::Gmail;
                            if gmail {
                                mail_connection_choice(ui, "mail-form-connection", &mut self.mail.form.use_windows_proxy);
                            }
                            settings_control_row(ui,"邮箱",56.0,|ui|{
                                let iw = ui.available_width().max(100.0);
                                ui.add_sized([iw,30.0],egui::TextEdit::singleline(&mut self.mail.form.email).vertical_align(egui::Align::Center).hint_text(crate::locale::tx("输入邮箱地址")))
                            });
                            let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:self.mail.form.email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                            let unsupported=target.endpoint().err().as_deref()==Some(crate::mail::MICROSOFT_UNSUPPORTED);
                            if unsupported{ui.add(egui::Label::new(crate::locale::tx(crate::mail::MICROSOFT_UNSUPPORTED)).wrap());}
                            ui.add_enabled_ui(!unsupported,|ui|{
                            settings_control_row(ui,"授权码",56.0,|ui|{
                                let show_w = 56.0_f32;
                                let iw = (ui.available_width() - show_w - ui.spacing().item_spacing.x).max(100.0);
                                if ui.add_sized([show_w,30.0],egui::Button::new(crate::locale::tx(if self.mail.form.show{"隐藏"}else{"显示"}))).clicked(){self.mail.form.show=!self.mail.form.show;}
                                ui.add_sized([iw,30.0],egui::TextEdit::singleline(&mut self.mail.form.password).vertical_align(egui::Align::Center).password(!self.mail.form.show).hint_text(crate::locale::tx("输入邮箱授权码")))
                            });
                            ui.horizontal(|ui|{
                                if ui.button(crate::locale::tx("测试连接")).clicked(){
                                    let email=self.mail.form.email.trim().to_string();
                                    let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                    if !email.contains('@'){self.mail.note="请先填邮箱地址".into();}
                                    else if let Err(error)=target.endpoint(){self.mail.note=error;}
                                    else if self.mail.form.password.is_empty(){self.mail.note="请先填授权码（不是邮箱登录密码）".into();}
                                    else{
                                        self.mail.testing=Some(email.clone());
                                        self.mail.note=format!("{email}：正在测试连接…");
                                        self.pending.push(Cmd::MailTest(crate::mail::Account {custom: (self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()), email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy},self.mail.form.password.clone()));
                                    }
                                }
                                if ui.button(crate::locale::tx("保存并开始监控")).clicked(){
                                    let email=self.mail.form.email.trim().to_string();
                                    let target=crate::mail::Account{custom:(self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()),email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                    if !email.contains('@'){self.mail.note="请先填邮箱地址".into();}
                                    else if let Err(error)=target.endpoint(){self.mail.note=error;}
                                    else if self.mail.form.password.is_empty(){self.mail.note="请先填授权码（不是邮箱登录密码）".into();}
                                    else{
                                        match crate::mail::secrets::save(&target.credential_key(),&self.mail.form.password){
                                            Ok(())=>{
                                                let account=crate::mail::Account {custom: (self.mail.form.provider==crate::mail::Provider::Custom).then(||self.mail.form.custom.clone()), email:email.clone(),provider:self.mail.form.provider,enabled:true,use_windows_proxy:gmail&&self.mail.form.use_windows_proxy};
                                                if let Some(slot)=self.mail.accounts.iter_mut().find(|a|a.email.eq_ignore_ascii_case(&email)){*slot=account;}else{self.mail.accounts.push(account);}
                                                self.mail.form.password.clear();
                                                self.mail.form.use_windows_proxy=false;
                                                self.mail.note=format!("{email}：已保存，正在连接…");
                                                self.mail_accounts_changed();
                                            }
                                            Err(e)=>self.mail.note=e,
                                        }
                                    }
                                }
                            });
                            ui.label(egui::RichText::new(crate::locale::tx("授权码存储在 Windows 凭据管理器中。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            });
                            }
                            ui.label(egui::RichText::new(crate::locale::tx("图片中的验证码请在邮箱查看。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            if !self.mail.note.is_empty(){ui.add_space(3.0);ui.add(egui::Label::new(egui::RichText::new(&self.mail.note).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());}
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let mail_on = self.module_on(crate::app::MAIL_PAGE);
                            self.plugins.settings(ui, "mail", mail_on);
                        }
                    }
                    8=>{
                        ui.spacing_mut().item_spacing.y=4.0;
                        // v0.5.6 日程：状态在最上面，后面才是平台、账号和提醒。
                        // 只读；服务器地址由平台决定，用户不用抄。
                        if let Some(cfg)=self.calendar.config.clone(){
                            settings_card(ui,|ui|{
                                let n=self.calendar.events.len();
                                ui.horizontal(|ui|{
                                    ui.label(egui::RichText::new(if self.calendar.connected{format!("● 已连接 · 未来 24 小时 {n} 个日程")}else if self.calendar.failures==0{"● 正在连接…".into()}else{format!("● 上次连接失败 · 已知 {n} 个日程")}).size(13.0).strong().color(if self.calendar.connected{settings_color(ctx,Color32::from_rgb(120,220,160),Color32::from_rgb(24,121,64))}else{settings_color(ctx,Color32::from_rgb(240,180,110),Color32::from_rgb(145,89,12))}));
                                });
                                ui.horizontal(|ui|{
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        if ui.add_enabled(!self.calendar.testing,egui::Button::new(crate::locale::tx("断开")).small()).clicked(){self.pending.push(Cmd::CalendarForget);}
                                        if ui.small_button(crate::locale::tx("立即同步")).clicked(){self.calendar.note="正在同步…".into();self.calendar.note_error=false;self.pending.push(Cmd::CalendarSync);}
                                    });
                                });
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("{} · 最后同步 {}",cfg.provider.label(),if self.calendar.last_sync.is_empty(){"—".to_string()}else{self.calendar.last_sync.clone()}))).size(11.0).color(settings_color(ctx,Color32::from_gray(150),Color32::from_gray(105))));
                                if let Some(feed)=self.calendar.feeds.iter().find(|feed|feed.config==cfg) {
                                    let status=if feed.month.loading {"正在同步本月日程…".to_owned()}
                                        else if !feed.month.error.is_empty(){format!("本月同步失败：{}",feed.month.error)}
                                        else if feed.month.loaded==Some(self.calendar.view.month){format!("{} {} {} 个日程",self.calendar.view.month.format("%Y-%m"),if feed.month.warning.is_empty(){"已同步"}else{"已读取"},feed.month.events.len())}
                                        else {String::new()};
                                    if !status.is_empty(){ui.add(egui::Label::new(egui::RichText::new(status).size(12.0)).wrap());}
                                    if !feed.month.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(&format!("本月部分日程未同步：{}",feed.month.warning))).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                }
                                setting_row(ui,"自动同步","每 5 分钟更新日程；关闭后可点「立即同步」",&mut self.settings.calendar_auto_sync);
                                if !self.calendar.warning.is_empty(){ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx(&format!("同步提示：{}",self.calendar.warning))).size(12.0).color(settings_color(ctx,Color32::from_rgb(238,181,91),Color32::from_rgb(139,88,12)))).wrap());}
                                if !self.calendar.error.is_empty(){
                                    ui.add(egui::Label::new(egui::RichText::new(&self.calendar.error).size(12.0).color(settings_color(ctx,Color32::from_rgb(240,96,96),Color32::from_rgb(184,34,34)))).wrap());
                                }
                            });
                        }
                        if ui.add_sized([layout_avail_w(ui),34.0],egui::Button::new(crate::locale::tx("打开日程"))).clicked(){self.open_calendar(None);}
                        settings_label(ui,"选择日历平台");
                        settings_card(ui,|ui|{
                            egui::Frame::new().fill(settings_color(ctx,Color32::from_rgb(29,29,31),Color32::from_rgb(236,239,244))).corner_radius(8.0).inner_margin(3).show(ui,|ui|{
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.x=2.0;
                                // 六个平台分两行：飞书 / 钉钉 / 企业微信，iCloud / CalDAV / Exchange。
                                let width=((layout_avail_w(ui)-4.0)/3.0).max(80.0);
                                for row in crate::calendar::Provider::ALL.chunks(3){
                                    ui.horizontal(|ui|{
                                        for &p in row{
                                            let selected=self.calendar.form.provider==p;
                                            let button=egui::Button::new(egui::RichText::new(p.label()).size(13.0).color(if selected{settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41))}else{settings_color(ctx,Color32::from_gray(190),Color32::from_gray(65))}))
                                                .fill(if selected{settings_color(ctx,Color32::from_rgb(81,81,85),Color32::from_rgb(208,217,231))}else{Color32::TRANSPARENT})
                                                .stroke(egui::Stroke::NONE).corner_radius(6.0);
                                            let button=ui.add_enabled_ui(!self.calendar.testing,|ui|ui.add_sized([width,30.0],button)).inner;
                                            let button=match p{
                                                crate::calendar::Provider::ICloud=>button.on_hover_text(crate::locale::tx("苹果日历：Apple ID + App 专用密码")),
                                                crate::calendar::Provider::Custom=>button.on_hover_text(crate::locale::tx("任意 CalDAV 日历：Nextcloud、群晖、Fastmail 等")),
                                                crate::calendar::Provider::Exchange=>button.on_hover_text(crate::locale::tx("公司自建或第三方 Exchange 日历（ActiveSync），只读同步")),
                                                _=>button,
                                            };
                                            if button.clicked() && !selected{
                                                self.select_calendar_provider(p);
                                            }
                                        }
                                    });
                                }
                            });
                            ui.add_space(7.0);
                            ui.horizontal_top(|ui|{
                                ui.allocate_ui_with_layout(egui::vec2(50.0,18.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,18.0));ui.label(egui::RichText::new(crate::locale::tx("服务器")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));});
                                if self.calendar.form.provider.custom_server(){
                                    ui.add_sized([layout_avail_w(ui),22.0],egui::TextEdit::singleline(&mut self.calendar.form.server).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(self.calendar.form.provider.server_hint()).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                }else{
                                    ui.add(egui::Label::new(egui::RichText::new(self.calendar.form.provider.server()).size(12.0).color(settings_color(ctx,Color32::from_gray(205),Color32::from_gray(55)))).wrap());
                                }
                            });
                        });
                        settings_label(ui,"连接账号");
                        settings_card(ui,|ui|{
                            ui.scope(|ui|{
                                ui.visuals_mut().extreme_bg_color=settings_color(ctx,Color32::from_rgb(0x23,0x23,0x25),Color32::WHITE);
                            let input_width=(layout_avail_w(ui)-50.0-48.0-2.0*ui.spacing().item_spacing.x).max(80.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::locale::tx("用户名")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    let user=ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.username).vertical_align(egui::Align::Center)
                                        .hint_text(egui::RichText::new(crate::locale::tx("输入用户名或粘贴账号信息")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if user.changed(){
                                        let pasted=self.calendar.form.username.clone();
                                        if let Some((u,p))=crate::calendar::parse_paste(&pasted){
                                            self.calendar.form.username=u;
                                            self.calendar.form.password=p;
                                            self.calendar.note="已从粘贴内容中填入用户名和密码".into();
                                            self.calendar.note_error=false;
                                        }
                                    }
                                });
                                ui.add_space(5.0);
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,30.0));ui.label(egui::RichText::new(crate::locale::tx("密码")).size(13.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))));});
                                    ui.add_sized([input_width,30.0],egui::TextEdit::singleline(&mut self.calendar.form.password).vertical_align(egui::Align::Center)
                                        .password(!self.calendar.form.show).hint_text(egui::RichText::new(crate::locale::tx("输入平台生成的密码")).color(settings_color(ctx,Color32::from_gray(155),Color32::from_gray(100)))));
                                    if ui.add_sized([48.0,30.0],egui::Button::new(crate::locale::tx(if self.calendar.form.show{"隐藏"}else{"显示"}))).clicked(){self.calendar.form.show=!self.calendar.form.show;}
                                });
                            });
                            ui.add_space(7.0);
                            let guide=if self.calendar.form.guide_open{"收起获取方法"}else{"如何获取用户名和密码？"};
                            if ui.link(egui::RichText::new(guide).color(settings_color(ctx,Color32::from_rgb(120,185,245),Color32::from_rgb(26,100,177)))).clicked(){self.calendar.form.guide_open=!self.calendar.form.guide_open;}
                            if self.calendar.form.guide_open{
                                ui.add_space(4.0);
                                for(i,step)in self.calendar.form.provider.guide().iter().enumerate(){
                                    ui.label(egui::RichText::new(format!("{}. {}",i+1,step)).size(12.0).color(settings_color(ctx,Color32::from_gray(200),Color32::from_gray(55))));
                                }
                            }
                            ui.add_space(9.0);
                            let busy=self.calendar.testing;
                            let label=if busy{"正在测试连接…"}else{"测试并保存"};
                            let btn=egui::Button::new(egui::RichText::new(label).size(13.0).strong().color(Color32::WHITE))
                                .fill(if busy{settings_color(ctx,Color32::from_rgb(70,70,76),Color32::from_rgb(213,219,227))}else{Color32::from_rgb(45,105,165)})
                                .corner_radius(7.0);
                            if ui.add_enabled_ui(!busy,|ui|ui.add_sized([130.0,32.0],btn)).inner.clicked(){
                                let user=self.calendar.form.username.trim().to_string();
                                let custom=self.calendar.form.provider.custom_server();
                                let server=crate::calendar::normalize_server(&self.calendar.form.server);
                                if custom && server.is_none(){self.calendar.note="请填写以 https:// 开头的 CalDAV 服务器地址".into();self.calendar.note_error=true;}
                                else if user.is_empty(){self.calendar.note="请先填用户名".into();self.calendar.note_error=true;}
                                else if self.calendar.form.password.is_empty(){self.calendar.note="请先填密码".into();self.calendar.note_error=true;}
                                else{
                                    let cfg=crate::calendar::Config{provider:self.calendar.form.provider,username:user,href:None,server:if custom{server}else{None}};
                                    self.calendar.testing=true;
                                    self.calendar.test_password=self.calendar.form.password.clone();
                                    self.calendar.note="正在连接日历…".into();
                                    self.calendar.note_error=false;
                                    self.pending.push(Cmd::CalendarTest(cfg,self.calendar.form.password.clone()));
                                }
                            }
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(crate::locale::tx("连接成功后保存，密码存储在 Windows 凭据管理器中。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            if !self.calendar.note.is_empty(){
                                ui.add_space(5.0);
                                let color=if self.calendar.note_error{settings_color(ctx,Color32::from_rgb(255,125,125),Color32::from_rgb(184,34,34))}else{settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55))};
                                ui.add(egui::Label::new(egui::RichText::new(&self.calendar.note).size(12.0).color(color)).wrap());
                            }
                        });
                        settings_label(ui,"导入日历文件");
                        settings_card(ui,|ui|{
                            ui.add(egui::Label::new(egui::RichText::new(crate::locale::tx("把 .ics 文件里的日程导入到本机日程，例如苹果「日历」App 里「文件 → 导出」得到的文件。重复日程会按未来一年展开；再次导入同一文件不会重复添加。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75)))).wrap());
                            ui.add_space(5.0);
                            if ui.add_sized([150.0,30.0],egui::Button::new(crate::locale::tx("选择 .ics 文件…"))).clicked(){self.pending.push(Cmd::CalendarImport);}
                            if !self.calendar.import_note.is_empty(){
                                ui.add_space(3.0);
                                ui.add(egui::Label::new(egui::RichText::new(&self.calendar.import_note).size(12.0).color(settings_color(ctx,Color32::from_gray(210),Color32::from_gray(55)))).wrap());
                            }
                        });
                        settings_label(ui,"会议提醒");
                        settings_card(ui,|ui|{
                            if cfg!(test) {
                                ui.horizontal(|ui|{
                                    ui.allocate_ui_with_layout(egui::vec2(50.0,32.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_size(egui::vec2(50.0,32.0));ui.label(egui::RichText::new(crate::locale::tx("提前")).size(13.0));});
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                        for minutes in [30,15,5]{let selected=self.settings.mail_ics==minutes;
                                            if ui.add_sized([62.0,32.0],egui::Button::new(format!("{minutes} 分钟")).selected(selected)).clicked(){self.settings.mail_ics=minutes;}
                                        }
                                    });
                                });
                            } else {
                                setting_choices(ui, "提前", &mut self.settings.mail_ics, [5, 15, 30], "分钟");
                            }
                            ui.add_space(5.0);
                            ui.label(egui::RichText::new(crate::locale::tx("与邮件中的会议邀请共用提醒，同一场会议只提醒一次。")).size(11.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                        });
                        #[cfg(feature="sdk-js")]
                        {
                            let cal_on = self.module_on(crate::app::CALENDAR_PAGE);
                            self.plugins.settings(ui, "calendar", cal_on);
                        }
                    }
                    _=>{
                        settings_label(ui,"灵屿 AuraIsle");
                        settings_card(ui,|ui|{
                            ui.horizontal(|ui|{
                                ui.label(egui::RichText::new(crate::locale::tx(&format!("版本 {}",env!("CARGO_PKG_VERSION")))).size(13.0));
                                ui.add_space(8.0);
                                let toggle = ui.add_enabled(crate::updates::AUTO_UPDATE_AVAILABLE, egui::Checkbox::new(
                                    &mut self.settings.auto_update, crate::tr!("自动更新", "Automatic updates")));
                                if toggle.changed() {
                                    self.updates.set_auto_update(self.settings.auto_update);
                                }
                                toggle.on_hover_text(crate::tr!("后台下载，从托盘退出灵屿时安装，下次打开即生效。", "Download updates in the background and install when you quit from the tray."))
                                    .on_disabled_hover_text(crate::tr!("自动更新仅在 Windows 正式版中可用。", "Automatic updates are available in Windows release builds."));
                                ui.vertical(|ui|self.updates.ui(ui));
                            });
                            if !cfg!(test) {
                                let mut mcfg_upd = crate::auralsle_ai_status::config::get();
                                let prev_upd = (
                                    mcfg_upd.auto_check_updates,
                                    mcfg_upd.update_check_interval_hours,
                                    mcfg_upd.auto_open_settings_on_update,
                                    mcfg_upd.opening_splash_enabled,
                                    mcfg_upd.opening_splash_every_open,
                                );
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "定时自动检查更新",
                                    "开启后在后台按设定周期检查 GitHub 新版本；关闭后仅在手动点击时检查",
                                    &mut mcfg_upd.auto_check_updates,
                                );
                                if mcfg_upd.auto_check_updates {
                                    twinkle_card_break(ui);
                                    settings_control_row_right(ui, "检查周期", |ui| {
                                        settings_segmented(
                                            ui,
                                            &mut mcfg_upd.update_check_interval_hours,
                                            &[(12u32, "12 小时"), (24u32, "24 小时"), (72u32, "3 天"), (168u32, "7 天")],
                                            68.0,
                                        );
                                    });
                                }
                                twinkle_card_break(ui);
                                setting_row(
                                    ui,
                                    "更新后自动打开设置并展示更新引导",
                                    "每次更新到新版本后首次启动自动打开设置，并逐步带你了解本次新功能",
                                    &mut mcfg_upd.auto_open_settings_on_update,
                                );
                                twinkle_card_break(ui);
                                let mut splash_mode: u8 = if !mcfg_upd.opening_splash_enabled {
                                    0
                                } else if mcfg_upd.opening_splash_every_open {
                                    2
                                } else {
                                    1
                                };
                                settings_control_row_right(ui, "开屏动画", |ui| {
                                    if settings_segmented(
                                        ui,
                                        &mut splash_mode,
                                        &[(0u8, "关闭"), (1u8, "仅启动首次"), (2u8, "每次打开设置")],
                                        96.0,
                                    ) {
                                        mcfg_upd.opening_splash_enabled = splash_mode != 0;
                                        mcfg_upd.opening_splash_every_open = splash_mode == 2;
                                    }
                                });
                                if (
                                    mcfg_upd.auto_check_updates,
                                    mcfg_upd.update_check_interval_hours,
                                    mcfg_upd.auto_open_settings_on_update,
                                    mcfg_upd.opening_splash_enabled,
                                    mcfg_upd.opening_splash_every_open,
                                ) != prev_upd
                                {
                                    let na = mcfg_upd.auto_check_updates;
                                    let nh = mcfg_upd.update_check_interval_hours;
                                    let nu = mcfg_upd.auto_open_settings_on_update;
                                    let ns = mcfg_upd.opening_splash_enabled;
                                    let ne = mcfg_upd.opening_splash_every_open;
                                    crate::auralsle_ai_status::config::update(|c| {
                                        c.auto_check_updates = na;
                                        c.update_check_interval_hours = nh;
                                        c.auto_open_settings_on_update = nu;
                                        c.opening_splash_enabled = ns;
                                        c.opening_splash_every_open = ne;
                                    });
                                }
                                twinkle_card_break(ui);
                            }
                            ui.label(egui::RichText::new(crate::locale::tx("桌面顶部的音乐、专注、提醒与日程小助手。")).size(12.0).color(settings_color(ctx,Color32::from_gray(180),Color32::from_gray(75))));
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(crate::locale::tx("版本更新亮点引导")).clicked() {
                                    crate::onboarding::open_whats_new(ctx);
                                    self.settings_tab = crate::onboarding::UPDATE_GUIDE_TABS[0];
                                    #[cfg(feature = "sdk-js")]
                                    {
                                        self.settings_plugin = None;
                                    }
                                }
                                if ui.button(crate::locale::tx("新手功能引导")).clicked() {
                                    crate::onboarding::open_quick_tour(ctx);
                                    self.settings_tab = crate::onboarding::NEW_USER_TOUR_TABS[0];
                                    #[cfg(feature = "sdk-js")]
                                    {
                                        self.settings_plugin = None;
                                    }
                                }
                                if ui.button(crate::locale::tx("重播开屏动画")).clicked() {
                                    crate::opening_splash::request_replay(ctx);
                                }
                                if ui.button(crate::locale::tx("快捷键速查")).clicked() {
                                    crate::onboarding::open_shortcuts_guide(ctx);
                                }
                                ui.add_space(6.0);
                                if ui.button(crate::locale::tx("打开本地数据目录")).clicked(){self.pending.push(Cmd::Open(crate::model::config_dir()));}
                                ui.add_space(6.0);
                                ui.hyperlink_to(crate::locale::tx("GitHub 项目主页"), "https://github.com/Eternal3240/Auralsle");
                            });
                        });
                        settings_label(ui,"致谢与参考开源项目");
                        settings_card(ui,|ui|{
                            ui.label(
                                egui::RichText::new(crate::locale::tx("灵屿 AuraIsle 在设计与演进过程中参考并致谢以下优秀开源项目（点击名称可访问项目主页）："))
                                    .size(11.5)
                                    .color(settings_color(ctx, Color32::from_gray(180), Color32::from_gray(75))),
                            );
                            ui.add_space(4.0);
                            for (proj_name, proj_url, proj_desc) in [
                                ("xiaotang-daozai (Renly1994/xiaotang-daozai)", "https://github.com/Renly1994/xiaotang-daozai", "灵屿 AuraIsle 原生桌面灵动岛核心底座、物理弹簧动画与系统服务架构"),
                                ("DotIsle 点屿 (Heiamer/DotIsle)", "https://github.com/Heiamer/DotIsle", "Windows 桌面歌词、音乐控制、通知提醒与曜光玻璃/亚克力/Mini 形态灵感"),
                                ("BrimDeck (MoFeng2223/BrimDeck)", "https://github.com/MoFeng2223/BrimDeck", "图文混合剪贴板（支持保存复制图片与一键粘贴）及鼠标/键盘/耳机/手柄四合一无线外设低电告警设备岛"),
                                ("fly-island (flyl1u/fly-island)", "https://github.com/flyl1u/fly-island", "剪贴板历史、待办清单、聚合消息岛、快捷翻译、多彩胶囊指示器与 AgentAI 生命周期权限审批钩子设计"),
                                ("React Bits (DavidHDev/react-bits)", "https://www.reactbits.dev/", "AnimatedContent 流光渐显、BlurText 柔焦分词、Magnet 磁吸指针、GlareHover 镜面扫光与 ClickSpark 点击火花动效"),
                                ("AiNiee (NEKOparapa/AiNiee)", "https://github.com/NEKOparapa/AiNiee", "多服务商 AI 大模型 API（DeepSeek / OpenAI / 硅基流动 / Gemini / Claude）翻译引擎架构参考"),
                                ("Aora Bot (sam70361/aora-bot)", "https://github.com/sam70361/aora-bot", "44 态参数化岛仔表情引擎、21 种画风与角色系统（Aora Bot License 1.1）"),
                                ("Venu - Dynamic Notch for Windows", "https://github.com/imnakul/venu---Dynamic-Notch-for-Windows", "灵动岛环绕流光边框特效与外观面板交互灵感"),
                                ("eIsland (JNTMTMTM/eIsland)", "https://github.com/JNTMTMTM/eIsland", "灵动音律播放器布局、封面自适应流光与实时音频频谱灵感"),
                                ("ShiGuangSchedule (拾光课程表)", "https://github.com/ShiGuangSchedule/shiguangschedule", "高校课表导入解析、周次计算与周视图网格交互参考"),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.hyperlink_to(egui::RichText::new(proj_name).size(11.8).strong(), proj_url);
                                    ui.label(
                                        egui::RichText::new(format!("— {}", crate::locale::tx(proj_desc)))
                                            .size(11.2)
                                            .color(settings_color(ctx, Color32::from_gray(172), Color32::from_gray(85))),
                                    );
                                });
                            }
                        });
                        if cfg!(test) {
                            settings_label(ui,"支持作者");
                            settings_card(ui,support_author);
                        }
                    }
                    }
                    });
                    (ui.min_rect().bottom() - content_rect.top()).max(0.0)
                    };
                    outer_ui.allocate_space(egui::vec2(avail_scroll_w, used_h));
                    });
                });
                #[cfg(all(windows, feature="sdk-js"))]
                if self.settings_tab == SETTINGS_TAB_PLUGINS && self.settings_plugin.is_none() && self.plugins.market_visible(ui) {
                    self.plugins.market_return_top(ui, &_scroll_out);
                }
                ui.set_opacity(1.0);
            });
            crate::frame_watch::mark_stage("settings:body");
            let probe_body_ms = probe_t0.elapsed().as_secs_f64() * 1000.0;
            if !cfg!(test) && crate::frame_watch::is_user_log_active() {
                let scrolling = ctx.input(|i| {
                    i.smooth_scroll_delta != egui::Vec2::ZERO || i.raw_scroll_delta != egui::Vec2::ZERO
                });
                let n = ctx
                    .data(|d| d.get_temp::<u32>(egui::Id::new("auralsle_scroll_probe_n")))
                    .unwrap_or(0)
                    .saturating_add(1);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_scroll_probe_n"), n));
                let t_now = ctx.input(|i| i.time);
                let last_scroll_id = egui::Id::new("auralsle_scroll_probe_last_scroll");
                if scrolling {
                    ctx.data_mut(|d| d.insert_temp(last_scroll_id, t_now));
                }
                let since_scroll = t_now
                    - ctx
                        .data(|d| d.get_temp::<f64>(last_scroll_id))
                        .unwrap_or(f64::NEG_INFINITY);
                if scrolling || since_scroll < 0.35 {
                    // [卡顿定位] 除了本帧 UI 成本，还记录与上一帧滚动之间的间隔：
                    // 只有 dt≈16ms 才是真 60fps；若 dt 稳定在 33/50ms，说明掉帧发生在
                    // 出帧节拍/呈现链路，而不是 egui 布局。
                    let t_now = ctx.input(|i| i.time);
                    let last_id = egui::Id::new("auralsle_scroll_probe_t");
                    let prev_t = ctx.data(|d| d.get_temp::<f64>(last_id));
                    ctx.data_mut(|d| d.insert_temp(last_id, t_now));
                    let dt_ms = prev_t.map(|p| (t_now - p) * 1000.0).unwrap_or(0.0);
                    crate::frame_watch::append_log_line(&format!(
                        "[SCROLL-PROBE] n={} tab={} dt_ms={:.1} total_ms={:.1} sidebar_ms={:.1} body_ms={:.1}",
                        n,
                        self.settings_tab,
                        dt_ms,
                        probe_t0.elapsed().as_secs_f64() * 1000.0,
                        probe_side_ms,
                        probe_body_ms
                    ));
                }
            }
            let guide_action = crate::onboarding::draw_guide(ctx, &mut self.settings, dark);
            if let Some(tab) = guide_action.jump_tab {
                self.settings_tab = tab;
                #[cfg(feature = "sdk-js")]
                {
                    self.settings_plugin = None;
                }
                ctx.request_repaint();
            }
            if let Some(sub) = guide_action.jump_mascot_subtab {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("auraisle_mascot_subtab"), sub.min(2)));
                ctx.request_repaint();
            }
            self.avoidance.dialog(ctx,&mut self.settings);
            if !cfg!(test) {
                crate::opening_splash::draw_overlay(ctx, dark);
            }
            let settings_changed = self.settings != before;
            if settings_changed {
                self.settings.save();
            }
            if !cfg!(test) && !ctx.input(|i| i.pointer.any_down()) {
                static LAST_UNDO_REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let cur_rev = crate::auralsle_ai_status::config::revision();
                let prev_rev = LAST_UNDO_REV.swap(cur_rev, std::sync::atomic::Ordering::Relaxed);
                if settings_changed || cur_rev != prev_rev {
                    if let Ok(mut undo_st) = UNDO_SLOT.get_or_init(|| std::sync::Mutex::new(PageUndoState::default())).lock() {
                        let after_snap = (self.settings.clone(), crate::auralsle_ai_status::config::get());
                        let prev_opt = undo_st.last_committed.clone();
                        if let Some(prev) = prev_opt {
                            if prev != after_snap {
                                undo_st.undo_stack.push(prev);
                                if undo_st.undo_stack.len() > 30 {
                                    undo_st.undo_stack.remove(0);
                                }
                                undo_st.redo_stack.clear();
                                undo_st.last_committed = Some(after_snap);
                            }
                        } else {
                            undo_st.last_committed = Some(after_snap);
                        }
                    }
                }
            }
            if !cfg!(test) {
                // [Twinkle Tray `page.4cb0fe87.css` `#base[data-izeros-border="true"]:after`]
                // 无边框窗口外围 1px 实线描边；放大/缩小/最大化切换时叠一层轻量化强调光边过渡，最大化时直角贴合工作区。
                let (vp_rect, is_max_vp) = ctx.input(|i| {
                    (
                        i.viewport()
                            .inner_rect
                            .map(|r| egui::Rect::from_min_size(egui::Pos2::ZERO, r.size()))
                            .unwrap_or_else(|| i.screen_rect()),
                        i.viewport().maximized.unwrap_or(false),
                    )
                });
                let resize_at = ctx.data(|d| d.get_temp::<f64>(egui::Id::new("auralsle_settings_resize_at"))).unwrap_or(f64::MIN);
                let resize_dt = (self.t - resize_at).max(0.0) as f32;
                let resize_glow = if resize_dt < 0.35 && !opening {
                    ctx.request_repaint();
                    (1.0 - resize_dt / 0.35).powi(2)
                } else {
                    0.0
                };
                let border_r = if is_max_vp { 0.0 } else { 8.0 };
                #[cfg(windows)]
                {
                    // Win11 原生 DWMWA_BORDER_COLOR 已沿 DWMWCP_ROUND (8px) 外缘精准绘制 1px 边框；
                    // 客户区不再叠加 12px 前景黑框，避免斜切右上角悬停红底关闭按钮；仅在缩放反馈瞬间绘制 8px 强调色微光。
                    if resize_glow > 0.01 {
                        let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                        let glow_col = Color32::from_rgba_unmultiplied(
                            acc.r(),
                            acc.g(),
                            acc.b(),
                            (resize_glow * 165.0).round().clamp(0.0, 255.0) as u8,
                        );
                        let border_w = 1.0 + resize_glow * 0.8;
                        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tw_win_border")))
                            .rect_stroke(vp_rect, border_r, egui::Stroke::new(border_w, glow_col), egui::StrokeKind::Inside);
                    }
                }
                #[cfg(not(windows))]
                {
                    let base_border = if dark {
                        Color32::from_rgb(0x30, 0x30, 0x30)
                    } else {
                        Color32::from_rgb(0xd2, 0xd4, 0xda)
                    };
                    let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                    let win_border = if resize_glow > 0.01 {
                        crate::paint::mix(base_border, acc, resize_glow * 0.65)
                    } else {
                        base_border
                    };
                    let border_w = 1.0 + resize_glow * 0.8;
                    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tw_win_border")))
                        .rect_stroke(vp_rect, border_r, egui::Stroke::new(border_w, win_border), egui::StrokeKind::Inside);
                }
            }
            // [设置页滚动修复] 记下子视口是否还需要下一帧，供下一帧的重绘闸门使用：
            // `requested_repaint_last_pass` 只认「立即重绘」请求（滚动惯性/悬停/切页动画），
            // 设置页里的定时刷新（如 request_repaint_after(1s)）不会把帧率拉满。
            let resize_anim_active = !cfg!(test)
                && (self.t - ctx.data(|d| d.get_temp::<f64>(egui::Id::new("auralsle_settings_resize_at"))).unwrap_or(f64::MIN)).abs() < 0.36;
            let child_busy_next = ctx.requested_repaint_last_pass()
                || scrolling_now
                || settings_sizing_now()
                || resize_anim_active
                || ctx.input(|i| {
                    i.pointer.any_down()
                        || i.smooth_scroll_delta != egui::Vec2::ZERO
                        || i.raw_scroll_delta != egui::Vec2::ZERO
                });
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_child_busy"), child_busy_next));
            if cfg!(test) {
                ctx.set_style((*original_style).clone());
            }
            // [需求 8] 运行时不再每帧 `ctx.set_style(original_style)`：那会把 Style 版本号再顶一次，
            // 等于把上面省掉的样式失效又加回去。本视口 Context 专属，无其它消费者。
            #[cfg(not(windows))]
            settings_resize_hit_zones(ctx);
        });
        crate::frame_watch::mark_stage("settings:vp_after");
        if !self.settings_open{self.window_layout().close();self.weather_source.close();}else{self.weather_tutorial_ui(ctx);}
    }
}

const DEFAULT_FULL_PAGE_ORDER: [usize; 19] = [0, 1, 2, 3, 12, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 18];

const ISLAND_PAGE_PRESETS: [(usize, &str, &str, &[usize]); 5] = [
    (0, "极简轻量", "音乐、实时天气、待办、剪贴板与无线设备", &[0, 10, 4, 12, 13]),
    (1, "AI 开发者", "Agent、AI 额度、系统性能、剪贴板、待办、翻译与音乐", &[8, 6, 9, 12, 4, 11, 0]),
    (2, "学生专注", "日程课表、番茄专注、待办、饮水健康、翻译、天气与音乐", &[7, 1, 4, 2, 11, 10, 0]),
    (3, "办公全能", "邮箱、日程、待办、置物架、剪贴板、翻译、天气、无线设备、亮度与快传", &[5, 7, 4, 3, 12, 11, 10, 13, 14, 18]),
    (4, "恢复全部", "恢复并开启全部 19 项灵屿内置功能页面与默认排序", &DEFAULT_FULL_PAGE_ORDER),
];

fn enable_required_module_for_page(
    mcfg: &mut crate::auralsle_ai_status::config::Config,
    page: usize,
    clipboard_history: &mut bool,
) {
    match page {
        0 => mcfg.mod_music_enabled = true,
        1 => mcfg.mod_focus_enabled = true,
        2 => mcfg.mod_health_enabled = true,
        3 => mcfg.mod_shelf_enabled = true,
        4 => mcfg.mod_course_enabled = true,
        5 => mcfg.mod_mail_enabled = true,
        6 => mcfg.mod_ai_quota_enabled = true,
        7 => mcfg.mod_calendar_enabled = true,
        8 => mcfg.mod_ai_status_enabled = true,
        9 => mcfg.mod_widgets_sysmon_enabled = true,
        10 => mcfg.mod_weather_enabled = true,
        11 => mcfg.mod_translate_enabled = true,
        12 => {
            mcfg.mod_clipboard_enabled = true;
            *clipboard_history = true;
        }
        13 => {
            mcfg.mod_bt_devices_enabled = true;
            mcfg.show_bt_battery_on_island = true;
        }
        14 => mcfg.mod_display_brightness_enabled = true,
        15 => mcfg.notebook_battery_enabled = true,
        16 => mcfg.mod_daozai_house_enabled = true,
        17 => mcfg.mod_time_island_enabled = true,
        18 => mcfg.mod_lan_share_enabled = true,
        _ => {}
    }
}

pub(crate) fn apply_island_page_preset(
    preset_id: usize,
    mcfg: &mut crate::auralsle_ai_status::config::Config,
    visible_pages: &mut [bool; 10],
    page_order: &mut [usize; 10],
    clipboard_history: &mut bool,
) {
    let pages = ISLAND_PAGE_PRESETS
        .get(preset_id)
        .map(|p| p.3)
        .unwrap_or(&DEFAULT_FULL_PAGE_ORDER);
    visible_pages.fill(false);
    mcfg.weather_page_visible = false;
    mcfg.translate_page_visible = false;
    mcfg.clipboard_page_visible = false;
    mcfg.device_page_visible = false;
    mcfg.brightness_page_visible = false;
    mcfg.notebook_battery_page_visible = false;
    mcfg.lan_share_page_visible = false;

    let mut new_full = Vec::with_capacity(DEFAULT_FULL_PAGE_ORDER.len());
    for &p in pages {
        enable_required_module_for_page(mcfg, p, clipboard_history);
        match p {
            0..=9 => visible_pages[p] = true,
            10 => mcfg.weather_page_visible = true,
            11 => mcfg.translate_page_visible = true,
            12 => mcfg.clipboard_page_visible = true,
            13 => mcfg.device_page_visible = true,
            14 => mcfg.brightness_page_visible = true,
            15 => mcfg.notebook_battery_page_visible = true,
            18 => mcfg.lan_share_page_visible = true,
            _ => {}
        }
        if !new_full.contains(&p) {
            new_full.push(p);
        }
    }
    if preset_id == 2 {
        mcfg.mod_course_enabled = true;
    }
    for &def_p in &DEFAULT_FULL_PAGE_ORDER {
        if !new_full.contains(&def_p) {
            new_full.push(def_p);
        }
    }
    let mut k = 0usize;
    for &p in &new_full {
        if p < 10 && k < 10 {
            page_order[k] = p;
            k += 1;
        }
    }
    mcfg.full_page_order = new_full;
}

pub(crate) fn matches_island_page_preset(
    preset_id: usize,
    mcfg: &crate::auralsle_ai_status::config::Config,
    visible_pages: &[bool; 10],
    clipboard_history: bool,
) -> bool {
    let Some((_, _, _, target)) = ISLAND_PAGE_PRESETS.get(preset_id) else {
        return false;
    };
    if !mcfg.full_page_order.starts_with(target) {
        return false;
    }
    for p in 0..10usize {
        if visible_pages[p] != target.contains(&p) {
            return false;
        }
    }
    let ext_checks = [
        (10usize, mcfg.mod_weather_enabled && mcfg.weather_page_visible),
        (11usize, mcfg.mod_translate_enabled && mcfg.translate_page_visible),
        (12usize, mcfg.mod_clipboard_enabled && mcfg.clipboard_page_visible && clipboard_history),
        (13usize, mcfg.mod_bt_devices_enabled && mcfg.device_page_visible && mcfg.show_bt_battery_on_island),
        (14usize, mcfg.mod_display_brightness_enabled && mcfg.brightness_page_visible),
        (15usize, mcfg.notebook_battery_enabled && mcfg.notebook_battery_page_visible),
        (18usize, mcfg.mod_lan_share_enabled && mcfg.lan_share_page_visible),
    ];
    for (p, actual) in ext_checks {
        if actual != target.contains(&p) {
            return false;
        }
    }
    if preset_id == 4 && !(mcfg.mod_daozai_house_enabled && mcfg.mod_time_island_enabled) {
        return false;
    }
    true
}

#[cfg(test)]
mod page_preset_tests {
    use super::*;

    #[test]
    fn island_page_presets_enable_only_needed_modules_and_sync_order() {
        for pid in 0..ISLAND_PAGE_PRESETS.len() {
            let mut mcfg = crate::auralsle_ai_status::config::Config::default();
            mcfg.mod_music_enabled = false;
            mcfg.mod_weather_enabled = false;
            mcfg.mod_ai_status_enabled = false;
            mcfg.mod_course_enabled = false;
            mcfg.mod_daozai_house_enabled = true;
            let mut vis = [true; 10];
            let mut ord = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
            let mut clip_hist = false;

            apply_island_page_preset(pid, &mut mcfg, &mut vis, &mut ord, &mut clip_hist);
            assert!(
                matches_island_page_preset(pid, &mcfg, &vis, clip_hist),
                "preset {pid} must match immediately after apply"
            );
            assert!(mcfg.mod_daozai_house_enabled, "presets must never turn off unrelated master modules");
            if pid == 2 {
                assert!(mcfg.mod_course_enabled, "student focus preset must enable course module");
            }
            if pid == 0 {
                assert!(!mcfg.mod_ai_status_enabled, "minimal preset should not enable unrequested AI status module");
                assert!(mcfg.mod_music_enabled && mcfg.mod_weather_enabled);
            }
            assert_eq!(mcfg.full_page_order.len(), DEFAULT_FULL_PAGE_ORDER.len());
        }
    }
}
