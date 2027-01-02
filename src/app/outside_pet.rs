use super::*;

impl App {
    /// 展开岛后让岛仔跳出岛外、长出四肢并与当前页面及副岛（课程岛 / 通知球 / 设备胶囊）智能避让与联动；
    /// 岛体收起时沿抛物线顺滑缩回原位。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_outside_jumping_pet(
        &mut self,
        ui: &egui::Ui,
        _painter: &egui::Painter,
        win: Rect,
        panel: Rect,
        pc: f32,
        actual_course_rect: Option<Rect>,
        outside_badge: Option<Rect>,
        left_time_cap: Option<Rect>,
        notice_rect: Option<Rect>,
        satellite_rect: Option<Rect>,
        _env: &Env,
    ) {
        let cfg = crate::auralsle_ai_status::config::get();
        let mini_outside_allowed = self.settings.pet
            && !self.is_auto_mini_active()
            && !self.side()
            && self.effective_minimal()
            && cfg.mascot_mini_outside_enabled;
        let active_ai_entries = crate::auralsle_ai_status::aora_face::active_ai_buddy_entries(&cfg);
        let mut working_ai_entries: Vec<_> = if cfg.ai_work_display_mode != 0 {
            active_ai_entries.iter().filter(|e| e.is_working).cloned().collect()
        } else {
            Vec::new()
        };
        if !cfg.mascot_multi_ai_squad_enabled && working_ai_entries.len() > 1 {
            working_ai_entries.truncate(1);
        } else if working_ai_entries.len() > 4 {
            working_ai_entries.truncate(4);
        }
        // 半屏探头态下：有工作中的 AI 仔优先展示；若当前无工作任务但开启了常驻 AI 仔陪伴，也让常驻 AI 仔同步进半屏
        let mut peek_ai_entries = working_ai_entries.clone();
        if peek_ai_entries.is_empty() && cfg.ai_work_display_mode != 0 && cfg.mascot_dual_ai_buddy_enabled {
            use crate::auralsle_ai_status::aora_face::{ActiveAiBuddyEntry, AiWorkActionKind, BodyShape, ClawdMood};
            let main_shape = crate::auralsle_ai_status::aora_face::effective_body_shape(&cfg);
            let custom_idx = cfg.mascot_idle_ai_buddy_shape as usize;
            let fallback_shape = if (72..BodyShape::COUNT).contains(&custom_idx) {
                BodyShape(custom_idx)
            } else if main_shape == BodyShape::Clawd {
                BodyShape::Ollama
            } else {
                BodyShape::Clawd
            };
            peek_ai_entries.push(ActiveAiBuddyEntry {
                shape: fallback_shape,
                tool_name: fallback_shape.label_zh().to_owned(),
                mood: ClawdMood::Idle,
                is_working: false,
                action: AiWorkActionKind::Idle,
                step_text: String::new(),
                elapsed_secs: 0,
                harness: String::new(),
                pid: None,
                project: String::new(),
                cwd: None,
            });
        }
        let in_mini_capsule = self.effective_minimal() && !self.minimal_stage1 && pc <= 0.08;
        let auto_avoid_peek = self.is_auto_mini_active();
        let mini_ai_working_peek = in_mini_capsule && !working_ai_entries.is_empty();
        // 自动避让（含浏览器/顶栏自动避让、全屏/临时避让）或「有 AI 工作时进入极简 mini 胶囊」：岛仔与 AI 仔均进入顶边半屏探头态
        if !cfg!(test)
            && !self.side()
            && self.settings.pet
            && !_env.screen_locked
            && (auto_avoid_peek || mini_ai_working_peek)
        {
            self.outside_pet_bubble_rect = None;
            self.outside_pet_pos = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
            let body_r = 12.6 * (cfg.aora_scale as f32 / 100.0).clamp(0.75, 1.2);
            let peek_w = (body_r * 3.2).max(44.0);
            let peek_h = (body_r * 1.95).max(24.0);
            let peek_only = self.fullscreen_peek_only();
            // 收集 mini/半屏探头态下的所有外部悬浮球与副岛障碍（微信通知球、OPPO 球、课程岛、时间胶囊）
            let mut peek_obs: Vec<Rect> = Vec::with_capacity(8);
            if let Some(br) = outside_badge {
                peek_obs.push(br);
                peek_obs.extend(self.outside_badge_body_rects(br));
            }
            for r in [self.oppo_orb_rect, actual_course_rect, left_time_cap].into_iter().flatten() {
                peek_obs.push(r);
            }
            // 仅偷看模式居中探头；若当前同时显示极简时间胶囊，则避开胶囊文字与悬浮球在左侧顶边探头
            let mut px = if peek_only {
                panel.center().x.clamp(win.left() + peek_w * 0.5 + 8.0, win.right() - peek_w * 0.5 - 8.0)
            } else if panel.left() - win.left() >= peek_w * 0.5 + 14.0 {
                (panel.left() - peek_w * 0.5 - 4.0).max(win.left() + peek_w * 0.5 + 6.0)
            } else {
                (panel.right() + peek_w * 0.5 + 4.0).min(win.right() - peek_w * 0.5 - 6.0)
            };
            if !peek_only {
                for obs in &peek_obs {
                    if px >= obs.left() - body_r - 10.0 && px <= obs.right() + body_r + 10.0 {
                        if px < panel.center().x {
                            px = (obs.left() - body_r - 12.0).max(win.left() + peek_w * 0.5 + 6.0);
                        } else {
                            px = (obs.right() + body_r + 12.0).min(win.right() - peek_w * 0.5 - 6.0);
                        }
                    }
                }
            }
            let peek_rect = Rect::from_min_size(Pos2::new(px - peek_w * 0.5, win.top()), Vec2::new(peek_w, peek_h));
            // 命中区严格贴合岛仔实时可见高度，避免害羞缩回顶边后下方空白区域仍可点到岛仔
            let vis_w = (body_r * 2.3).max(28.0).min(peek_w);
            let base_vis_h = (body_r * 1.56).max(18.0).min(peek_h);
            let shy_sense_rect = Rect::from_min_size(Pos2::new(px - vis_w * 0.5, win.top()), Vec2::new(vis_w, base_vis_h));
            let target_shy = if _env.cursor.is_some_and(|c| shy_sense_rect.contains(c)) { 1.0_f32 } else { 0.0_f32 };
            let dt_p = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.05);
            self.pet_interact.fullscreen_peek_shy += (target_shy - self.pet_interact.fullscreen_peek_shy) * (1.0 - (-11.0 * dt_p).exp());
            let shy = self.pet_interact.fullscreen_peek_shy;
            let tf_p = self.t as f32;
            let breathe = (tf_p * 2.2).sin() * 0.8;
            let head_cy = body_r * 0.48 + breathe - shy * (body_r * 0.78);
            let live_vis_h = (head_cy + body_r * 1.06).clamp(8.0, base_vis_h);
            let live_hit_rect = Rect::from_min_size(Pos2::new(px - vis_w * 0.5, win.top()), Vec2::new(vis_w, live_vis_h));
            // 裁剪顶边严格对齐 win.top()，让岛仔与 AI 仔自然从屏幕顶端边缘探出并在害羞时缩回顶边
            let clip_rect = Rect::from_min_max(Pos2::new(win.left(), win.top()), Pos2::new(win.right(), win.bottom()));
            let mut pcard = Card::new(ui, peek_rect.min, clip_rect);
            pcard.live = true;
            let phit = pcard
                .hit((peek_w - vis_w) * 0.5, 0.0, vis_w, live_vis_h, "fullscreen-peek-daozai")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let weather_outfit = self.pet_weather_outfit();
            crate::auralsle_ai_status::aora_face::draw_daozai_outside_with_limbs_ex(
                &pcard,
                peek_w * 0.5,
                head_cy,
                body_r,
                0.0,
                self.t,
                phit.hovered(),
                self.pet_interact.forced_sleep,
                if peek_only { 0.0 } else { 1.0 },
                crate::auralsle_ai_status::aora_face::OutsideLink::IdleWave,
                crate::pet_interact::PetProp::None,
                weather_outfit,
                false,
                false,
            );
            // 场景感知轻提醒：半屏探头时若 AI 急需审批或低电量 <= 15%，在头侧闪一颗迷你琥珀感叹号
            let urgent_ai = active_ai_entries
                .iter()
                .any(|e| matches!(e.action, crate::auralsle_ai_status::aora_face::AiWorkActionKind::Alert));
            let urgent_bat = !_env.charging && _env.battery.is_some_and(|b| b <= 15);
            if urgent_ai || urgent_bat {
                let pulse = (tf_p * 5.5).sin() * 0.5 + 0.5;
                let col = if urgent_ai { Color32::from_rgb(251, 191, 36) } else { Color32::from_rgb(248, 113, 113) };
                let bx = peek_w * 0.5 + body_r * 0.92;
                let by = (6.0 - shy * 2.0).max(4.0);
                pcard.circle(bx, by, 4.0 + pulse * 0.7, col);
                pcard.text(bx, by + 2.5, "!", 7.2, theme::W::Bold, Color32::from_rgb(15, 23, 42), paint::H::Center);
            }
            if phit.clicked() {
                self.fullscreen_avoid_dismissed = true;
                self.temp_avoid_active = false;
                self.browser_minimal_dismissed = true;
                self.pet.react(PetState::Happy);
            }
            self.outside_pet_rect = Some(live_hit_rect);

            // 在极简 mini 胶囊 / 自动避让半屏态下，同步让工作中的或常驻陪伴的 AI 仔进入顶边半屏探头态（与岛仔同尺同水平线）
            if !peek_ai_entries.is_empty() {
                let ai_r = body_r;
                let ai_step = (ai_r * 2.35).max(30.0);
                let mut shifted_right = self
                    .pet_interact
                    .ai_buddy_preferred_right
                    .or(self.pet_interact.ai_buddy_side_right)
                    .unwrap_or(px >= panel.center().x || peek_only);
                let right_start_x = || -> f32 {
                    let mut sx = if peek_only || px >= panel.center().x {
                        px + peek_w * 0.5 + ai_r * 0.9
                    } else {
                        panel.right() + ai_r * 1.35 + 6.0
                    };
                    for _ in 0..4 {
                        let mut moved = false;
                        for obs in &peek_obs {
                            if sx >= obs.left() - ai_r - 10.0 && sx <= obs.right() + ai_r + 10.0 {
                                sx = obs.right() + ai_r + 12.0;
                                moved = true;
                            }
                        }
                        if !moved {
                            break;
                        }
                    }
                    sx
                };
                let left_start_x = || -> f32 {
                    let mut lx = if !peek_only && px < panel.center().x {
                        px - ai_step
                    } else {
                        panel.left() - ai_r * 1.35 - 6.0
                    };
                    for _ in 0..4 {
                        let mut moved = false;
                        for obs in &peek_obs {
                            if lx >= obs.left() - ai_r - 10.0 && lx <= obs.right() + ai_r + 10.0 {
                                lx = obs.left() - ai_r - 12.0;
                                moved = true;
                            }
                        }
                        if !moved {
                            break;
                        }
                    }
                    lx
                };
                let ai_start_x = if shifted_right {
                    let rx = right_start_x();
                    if rx <= win.right() - ai_r - 8.0 {
                        rx
                    } else {
                        let lx = left_start_x();
                        if lx >= win.left() + ai_r + 8.0 {
                            shifted_right = false;
                            lx
                        } else {
                            win.right() - ai_r - 8.0
                        }
                    }
                } else {
                    let lx = left_start_x();
                    if lx >= win.left() + ai_r + 8.0 {
                        lx
                    } else {
                        let rx = right_start_x();
                        if rx <= win.right() - ai_r - 8.0 {
                            shifted_right = true;
                            rx
                        } else {
                            win.left() + ai_r + 8.0
                        }
                    }
                };
                self.pet_interact.ai_buddy_side_right = Some(shifted_right);
                let ai_dir = if shifted_right { 1.0_f32 } else { -1.0_f32 };
                let mut ai_union: Option<Rect> = None;
                for (k, entry) in peek_ai_entries.iter().enumerate() {
                    let ax = (ai_start_x + ai_dir * k as f32 * ai_step).clamp(win.left() + ai_r + 6.0, win.right() - ai_r - 6.0);
                    let ai_card_rect = Rect::from_min_size(Pos2::new(ax - peek_w * 0.5, win.top()), Vec2::new(peek_w, peek_h));
                    let ai_cy = body_r * 0.48 + breathe;
                    let ai_vis_h = (ai_cy + ai_r * 1.06).clamp(10.0, base_vis_h);
                    let ai_hit_r = Rect::from_min_size(Pos2::new(ax - vis_w * 0.5, win.top()), Vec2::new(vis_w, ai_vis_h));
                    let mut acard = Card::new(ui, ai_card_rect.min, clip_rect);
                    acard.live = true;
                    let ahit = acard
                        .hit((peek_w - vis_w) * 0.5, 0.0, vis_w, ai_vis_h, ("mini-peek-ai-buddy", k))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let peek_music = self.media.playing && self.media.is_music();
                    let peek_night = {
                        let h = chrono::Timelike::hour(&chrono::Local::now());
                        h >= 22 || h < 6
                    };
                    let buddy_col = crate::auralsle_ai_status::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(
                        entry.shape,
                        cfg.ai_buddy_color_idx,
                    );
                    let anim_peek_t = tf_p + k as f32 * 0.45;
                    crate::auralsle_ai_status::aora_face::draw_ai_agent_mascot(
                        &acard,
                        peek_w * 0.5,
                        ai_cy,
                        ai_r,
                        entry.shape,
                        entry.mood,
                        anim_peek_t,
                        [0.0, 0.15],
                        buddy_col,
                        None,
                        true,
                    );
                    let peek_acc = crate::auralsle_ai_status::ai_buddy_extras::resolve_effective_accessory(
                        cfg.ai_buddy_accessory,
                        peek_music,
                        entry.action,
                        entry.mood,
                        peek_night,
                    );
                    crate::auralsle_ai_status::ai_buddy_extras::draw_ai_buddy_accessory(
                        &acard,
                        peek_w * 0.5,
                        ai_cy,
                        ai_r,
                        entry.shape,
                        entry.mood,
                        anim_peek_t,
                        peek_acc,
                    );
                    if ahit.clicked() {
                        self.fullscreen_avoid_dismissed = true;
                        self.temp_avoid_active = false;
                        self.browser_minimal_dismissed = true;
                        let target = if cfg.ai_island_scheme == 2 { 6 } else { 8 };
                        if self.is_page_currently_visible(target) {
                            self.show_page(target);
                        }
                    }
                    ai_union = Some(match ai_union {
                        Some(u) => u.union(ai_hit_r),
                        None => ai_hit_r,
                    });
                }
                self.outside_ai_buddy_rect = ai_union;
            }

            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            return;
        }
        if cfg!(test) || self.side() || (!self.pet_enabled() && !mini_outside_allowed) {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            self.outside_pet_pos = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
            return;
        }
        let music_playing = self.media.playing && self.media.is_music();
        let lyric_dance_mode = pc <= 0.08
            && self.island_lyrics_active()
            && music_playing
            && cfg.mascot_music_dance_enabled;
        // 岛内走动由 resident_order 在主胶囊内部完成；此处仅处理岛外常驻、歌词态跳出舞动与展开态跳出
        let island_roam_mode = false;
        let free_drag_active = self.pet_interact.dragged_pos.is_some()
            || self.pet_interact.dragging
            || self.pet_interact.returning_home;
        let in_mini_mode = self.effective_minimal() && !self.minimal_stage1 && pc <= 0.08;
        if in_mini_mode && !cfg.mascot_mini_outside_enabled && !free_drag_active {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
            return;
        }
        let tour_outside_active = !cfg!(test) && crate::onboarding::is_interactive_tour_active() && !in_mini_mode;
        let compact_outside_mode = pc <= 0.08
            && (lyric_dance_mode
                || cfg.mascot_stay_outside_enabled
                || free_drag_active
                || tour_outside_active
                || (in_mini_mode && cfg.mascot_mini_outside_enabled));
        let expanded_jump_mode = pc > 0.08
            && !matches!(self.page, DAOZAI_HOUSE_PAGE | TIME_ISLAND_PAGE)
            && (cfg.mascot_stay_outside_enabled
                || cfg.mascot_jump_out_enabled
                || free_drag_active
                || tour_outside_active
                || (music_playing && cfg.mascot_music_dance_enabled && self.page == 0));
        if !compact_outside_mode && !expanded_jump_mode {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            self.outside_pet_pos = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
            return;
        }

        let eff_pc = if compact_outside_mode || cfg.mascot_stay_outside_enabled || free_drag_active || tour_outside_active { 1.0_f32 } else { pc };
        let u = smoothstep(0.08, 0.90, eff_pc);
        let base_r = if island_roam_mode { 12.6 } else if compact_outside_mode { 13.6 } else { 15.0 };
        let target_guide_s = crate::onboarding::guide_mascot_scale_multiplier();
        let dt_gs = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.05);
        self.guide_scale_smooth += (target_guide_s - self.guide_scale_smooth) * (1.0 - (-10.0 * dt_gs).exp());
        if (target_guide_s - self.guide_scale_smooth).abs() > 0.004 {
            ui.ctx().request_repaint();
        } else {
            self.guide_scale_smooth = target_guide_s;
        }
        let body_r = lerp(12.2, base_r, u)
            * (cfg.aora_scale as f32 / 100.0).clamp(0.75, 1.3)
            * self.guide_scale_smooth;
        let min_pet_y = win.top() + (body_r * 1.28 + 2.0).max(19.0);
        let max_pet_y = (win.bottom() - (body_r * 0.9 + 6.0).max(22.0)).max(min_pet_y);

        // 统一双仔外侧扩展画布（并按当前屏幕可见区裁剪，保证有充足水平空间且不会因展开宽岛迫使岛仔/AI仔下沉换行）
        let mut pet_canvas = ui.max_rect().union(win);
        if let Some(scr) = _env.screen {
            let min_x = pet_canvas.left().max(scr.left());
            let max_x = pet_canvas.right().min(scr.right());
            if max_x - min_x >= 120.0 {
                pet_canvas.min.x = min_x;
                pet_canvas.max.x = max_x;
            }
        }
        let pet_left_bound = pet_canvas.left() + 28.0;
        let pet_right_bound = pet_canvas.right() - 28.0;

        // 检测左右两侧是否已有副岛（课程岛、通知球、设备胶囊等），实现智能避让与联动姿态选择
        let pill_rects = crate::auralsle_ai_status::ui::pill_hover_rects();
        let left_pill = pill_rects.iter().copied().find(|r| r.center().x < panel.center().x);
        let right_pill = pill_rects.iter().copied().find(|r| r.center().x > panel.center().x);
        let left_course = actual_course_rect.filter(|r| r.center().x < panel.center().x);
        let right_course = actual_course_rect.filter(|r| r.center().x > panel.center().x);
        let left_busy = left_course.is_some() || left_pill.is_some() || left_time_cap.is_some();
        let right_busy = outside_badge.is_some()
            || self.oppo_orb_rect.is_some()
            || right_pill.is_some()
            || right_course.is_some()
            || notice_rect.is_some()
            || satellite_rect.is_some();
        let mut left_edge_anchor = panel.left();
        for r in [left_time_cap, left_pill, left_course].into_iter().flatten() {
            left_edge_anchor = left_edge_anchor.min(r.left());
        }
        let mut right_edge_anchor = panel.right();
        if let Some(br) = outside_badge {
            right_edge_anchor = right_edge_anchor.max(br.right());
            for orb_r in self.outside_badge_body_rects(br) {
                right_edge_anchor = right_edge_anchor.max(orb_r.right());
            }
        }
        for r in [notice_rect, satellite_rect, self.oppo_orb_rect, right_pill, right_course].into_iter().flatten() {
            right_edge_anchor = right_edge_anchor.max(r.right());
        }
        let left_room = left_edge_anchor - pet_canvas.left() >= 46.0;
        let right_room = pet_canvas.right() - right_edge_anchor >= 46.0;

        let page_link = if self.drag_hot || matches!(self.page, 3 | 12) {
            crate::auralsle_ai_status::aora_face::OutsideLink::CatchDrop
        } else if (self.open && self.page == 0 && self.media.playing) || (self.media.playing && self.media.is_music()) {
            crate::auralsle_ai_status::aora_face::OutsideLink::MusicDance
        } else if self.page == 1 && self.pomo.running {
            crate::auralsle_ai_status::aora_face::OutsideLink::FocusStudy
        } else if self.page == 2
            || self.health_pending[crate::extras::HealthReminder::Water as usize]
            || self.health_pending[crate::extras::HealthReminder::Sit as usize]
        {
            crate::auralsle_ai_status::aora_face::OutsideLink::HealthNudge
        } else if matches!(self.page, 9 | 13 | BATTERY_PAGE) {
            crate::auralsle_ai_status::aora_face::OutsideLink::TechPulse
        } else {
            crate::auralsle_ai_status::aora_face::OutsideLink::IdleWave
        };

        // 统一双仔水平基线高度：与岛体垂直居中/顶栏锚点严格对齐，同时顶部留足帽子/安全帽余量不裁切
        let shared_row_y = if compact_outside_mode {
            panel.center().y.clamp(min_pet_y, max_pet_y)
        } else {
            (panel.top() + 34.0)
                .min(panel.center().y.max(panel.top() + 30.0))
                .clamp(min_pet_y, max_pet_y)
        };
        let side_y = shared_row_y;
        let side_edge_gap = 30.0 + (self.guide_scale_smooth - 1.0).max(0.0) * 14.0;
        let (target_pos, facing_dir, link) = if left_busy && !right_busy && right_room {
            let lk = if left_course.is_some() {
                crate::auralsle_ai_status::aora_face::OutsideLink::CourseBuddy
            } else {
                page_link
            };
            (Pos2::new(right_edge_anchor + side_edge_gap, side_y), -1.0_f32, lk)
        } else if right_busy && !left_busy && left_room {
            let lk = if outside_badge.is_some() {
                crate::auralsle_ai_status::aora_face::OutsideLink::NoticeWave
            } else if right_pill.is_some() {
                crate::auralsle_ai_status::aora_face::OutsideLink::DeviceSpark
            } else {
                page_link
            };
            (Pos2::new(left_edge_anchor - side_edge_gap, side_y), 1.0_f32, lk)
        } else if left_busy && right_busy {
            // 两侧均有副岛/通知悬浮球：优先保持在水平基线 side_y 避让到最外侧，确无横向空间再兜底
            if right_room {
                (
                    Pos2::new(right_edge_anchor + side_edge_gap, side_y),
                    -1.0_f32,
                    crate::auralsle_ai_status::aora_face::OutsideLink::NoticeWave,
                )
            } else if left_room {
                (
                    Pos2::new(left_edge_anchor - side_edge_gap, side_y),
                    1.0_f32,
                    page_link,
                )
            } else if let Some(cr) = left_course.filter(|r| r.top() - win.top() >= 28.0) {
                (
                    Pos2::new(cr.center().x, cr.top() - 16.0),
                    1.0_f32,
                    crate::auralsle_ai_status::aora_face::OutsideLink::CourseRoof,
                )
            } else {
                let anchor_r = outside_badge.or(right_pill).unwrap_or(panel);
                let below_y = (anchor_r.bottom() + 24.0).min(win.bottom() - 24.0);
                (
                    Pos2::new(anchor_r.center().x, below_y),
                    -1.0_f32,
                    crate::auralsle_ai_status::aora_face::OutsideLink::NoticeWave,
                )
            }
        } else if left_room && right_room {
            // 两侧均空闲时优先停在能并排容纳双仔的一侧（默认右侧），让岛仔与 AI 仔始终并肩在一起不分离
            let right_fits_pair = pet_canvas.right() - right_edge_anchor >= 96.0;
            let left_fits_pair = left_edge_anchor - pet_canvas.left() >= 96.0;
            let prefer_right = if right_fits_pair {
                true
            } else if left_fits_pair {
                false
            } else {
                true
            };
            if prefer_right {
                (Pos2::new(right_edge_anchor + side_edge_gap, side_y), -1.0_f32, page_link)
            } else {
                (Pos2::new(left_edge_anchor - side_edge_gap, side_y), 1.0_f32, page_link)
            }
        } else if right_room {
            (Pos2::new(right_edge_anchor + side_edge_gap, side_y), -1.0_f32, page_link)
        } else if left_room {
            (Pos2::new(left_edge_anchor - side_edge_gap, side_y), 1.0_f32, page_link)
        } else {
            let below_y = (panel.bottom() + 24.0).min(win.bottom() - 24.0);
            (Pos2::new(panel.center().x, below_y), 1.0_f32, page_link)
        };

        // 岛上自由走动模式：沿主岛边缘随意漫步，依次拜访电量、时钟、天气、性能、AI Agent 与音乐元素并互动
        let mut roam_walking = false;
        let mut roam_look_up = false;
        let mut roam_facing = facing_dir;
        let mut roam_target_now: Option<crate::pet_interact::IslandRoamTarget> = None;
        let final_target = if island_roam_mode {
            use crate::pet_interact::IslandRoamTarget;
            let dock_bottom = self.settings.dock == model::Dock::Bottom;
            let rim_y = if dock_bottom {
                (panel.top() - 16.0).max(win.top() + 18.0)
            } else {
                (panel.bottom() + 14.0).min(win.bottom() - 22.0)
            };
            let mut stops: Vec<(IslandRoamTarget, f32)> = Vec::with_capacity(8);
            if self.resident.target.x.get(bar::BATTERY).and_then(|v| *v).is_some() {
                stops.push((IslandRoamTarget::Battery, panel.center().x + self.resident.position(bar::BATTERY)));
            }
            if self.resident.target.x.get(bar::CLOCK).and_then(|v| *v).is_some() {
                stops.push((IslandRoamTarget::Clock, panel.center().x + self.resident.position(bar::CLOCK)));
            }
            if self.resident.target.x.get(bar::WEATHER).and_then(|v| *v).is_some() || self.weather.snapshot.is_some() {
                let wx = if self.resident.target.x.get(bar::WEATHER).and_then(|v| *v).is_some() {
                    panel.center().x + self.resident.position(bar::WEATHER)
                } else {
                    panel.center().x + 26.0
                };
                stops.push((IslandRoamTarget::Weather, wx));
            }
            if self.resident.target.x.get(bar::PERFORMANCE).and_then(|v| *v).is_some() {
                stops.push((IslandRoamTarget::Performance, panel.center().x + self.resident.position(bar::PERFORMANCE)));
            }
            if !crate::agent::center::center().all_sessions().is_empty() {
                stops.push((IslandRoamTarget::Agent, (panel.right() - 28.0).max(panel.left() + 28.0)));
            }
            if music_playing {
                stops.push((IslandRoamTarget::Music, (panel.left() + 26.0).min(panel.right() - 26.0)));
            }
            if stops.is_empty() {
                stops.push((IslandRoamTarget::LeftEdge, panel.left() + 28.0));
                stops.push((IslandRoamTarget::RightEdge, panel.right() - 28.0));
            }
            if self.t - self.pet_interact.roam_last_switch_t >= 6.8 || self.pet_interact.roam_last_switch_t <= 0.0 {
                self.pet_interact.roam_last_switch_t = self.t;
                self.pet_interact.roam_target_idx = (self.pet_interact.roam_target_idx + 1) % stops.len();
            }
            let (tgt_kind, raw_tx) = stops[self.pet_interact.roam_target_idx % stops.len()];
            let tx = raw_tx.clamp(panel.left() + 18.0, panel.right() - 18.0);
            let cur_rx = self.pet_interact.roam_x.unwrap_or(tx);
            let dx = tx - cur_rx;
            let step = (self.dt * 54.0).max(0.5);
            let next_rx = if dx.abs() <= step {
                roam_walking = false;
                roam_look_up = !dock_bottom;
                tx
            } else {
                roam_walking = true;
                roam_facing = if dx > 0.0 { 1.0 } else { -1.0 };
                cur_rx + dx.signum() * step
            };
            self.pet_interact.roam_x = Some(next_rx);
            self.pet_interact.roam_facing = roam_facing;
            self.pet_interact.roam_active_target = Some(tgt_kind);
            self.pet_interact.roam_walking = roam_walking;
            roam_target_now = Some(tgt_kind);
            Pos2::new(next_rx, rim_y)
        } else {
            self.pet_interact.roam_walking = false;
            self.pet_interact.roam_active_target = None;
            target_pos
        };

        let home_pos = Pos2::new(panel.center().x - BAR_W * 0.5 + 24.0, panel.top() + BAR_H * 0.5);
        // 自由拖动 / 三击缓慢走回家 / 岛外缓慢步行换边（彻底消除左右瞬移）
        let mut outside_walking = false;
        let smoothed_target = if self.pet_interact.dragging {
            let dp = self.pet_interact.dragged_pos.unwrap_or([final_target.x, final_target.y]);
            outside_walking = true;
            Pos2::new(dp[0], dp[1])
        } else if self.pet_interact.returning_home {
            let cur_p = self
                .pet_interact
                .dragged_pos
                .map(|p| Pos2::new(p[0], p[1]))
                .or(self.outside_pet_pos)
                .unwrap_or(final_target);
            let goal = if cfg.mascot_stay_outside_enabled || pc > 0.08 {
                final_target
            } else {
                home_pos
            };
            let diff = goal - cur_p;
            let dist = diff.length();
            let step = (self.dt * 86.0).max(0.8);
            if dist <= step {
                self.pet_interact.returning_home = false;
                self.pet_interact.dragged_pos = None;
                self.pet_interact.show_bubble(
                    crate::locale::tx("我走回来啦~"),
                    crate::pet_interact::BubbleAction::None,
                    2.6,
                    self.t,
                );
                goal
            } else {
                outside_walking = true;
                if diff.x.abs() > 1.0 {
                    roam_facing = if diff.x > 0.0 { 1.0 } else { -1.0 };
                }
                let np = cur_p + diff * (step / dist);
                self.pet_interact.dragged_pos = Some([np.x, np.y]);
                np
            }
        } else if let Some(dp) = self.pet_interact.dragged_pos {
            // 用户手动放置到任意位置，乖乖待在原地陪伴
            Pos2::new(dp[0], dp[1])
        } else {
            match self.outside_pet_pos {
                Some(prev) => {
                    let dx = final_target.x - prev.x;
                    let dy = final_target.y - prev.y;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let step = (self.dt * 74.0).max(0.75);
                    if dist <= step {
                        final_target
                    } else {
                        outside_walking = true;
                        if dx.abs() > 2.0 {
                            roam_facing = if dx > 0.0 { 1.0 } else { -1.0 };
                        }
                        // 换边时始终保持与主岛平齐（绝不向下掉出胶囊下方区域）
                        let target_y_step = final_target.y;
                        let adx = final_target.x - prev.x;
                        let ady = target_y_step - prev.y;
                        let adist = (adx * adx + ady * ady).sqrt().max(1.0);
                        Pos2::new(prev.x + adx * (step / adist), prev.y + ady * (step / adist))
                    }
                }
                None => final_target,
            }
        };
        if outside_walking {
            roam_walking = true;
        }
        self.outside_pet_pos = Some(smoothed_target);
        if !self.pet_interact.pos_restored_from_cfg {
            self.pet_interact.pos_restored_from_cfg = true;
            let bounds = _env.screen.unwrap_or(win);
            if self.pet_interact.dragged_pos.is_none() {
                if let Some([dx, dy]) = cfg.mascot_offset_xy {
                    self.pet_interact.dragged_pos = Some([
                        (panel.center().x + dx).clamp(bounds.left() + 24.0, bounds.right() - 24.0),
                        (panel.center().y + dy).clamp(bounds.top() + 22.0, bounds.bottom() - 26.0),
                    ]);
                }
            }
            if self.pet_interact.ai_buddy_dragged_pos.is_none() {
                if let Some([dx, dy]) = cfg.ai_buddy_offset_xy {
                    self.pet_interact.ai_buddy_dragged_pos = Some([
                        (panel.center().x + dx).clamp(pet_canvas.left() + 34.0, pet_canvas.right() - 34.0),
                        (panel.center().y + dy).clamp(min_pet_y, win.bottom() - 22.0),
                    ]);
                }
            }
        }
        if let Some(rgb) = crate::pet_utils::tick(self.pet_interact.ai_buddy_was_working) {
            let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            self.pet_interact.show_bubble(
                format!("{} {} 🎨", crate::locale::tx("已吸取色值并复制"), hex),
                crate::pet_interact::BubbleAction::None,
                3.4,
                self.t,
            );
        }
        if crate::pet_utils::poll_alt_h_edge() {
            self.toggle_island_daozai_house(ui.ctx(), true);
        }
        let mut house_action: Option<u8> = None;
        let house_prop = self.pet_prop();
        crate::onboarding::draw_daozai_house(
            ui.ctx(),
            self.t,
            house_prop,
            &mut self.pet_interact,
            &mut house_action,
        );
        if let Some(act) = house_action {
            self.handle_daozai_house_action(act);
        }
        let quiet_override = (cfg.mascot_fullscreen_quiet
            && (_env.fullscreen_hidden || self.fullscreen_avoid_active))
            || crate::pet_utils::is_quiet_scene();
        let arc_h = 4.0 * u * (1.0 - u) * 30.0;
        let land_t = smoothstep(0.76, 1.0, eff_pc);
        let land_bounce = (land_t * std::f32::consts::PI).sin() * 2.6 * (1.0 - land_t * 0.65);
        let tf = (self.t % 86400.0) as f32;
        let dancing = music_playing && cfg.mascot_music_dance_enabled && matches!(link, crate::auralsle_ai_status::aora_face::OutsideLink::MusicDance);
        // 岛外动态巡游与律动：走动时欢快小碎步弹跳，停留时始终保持与 AI 仔同一水平基线（不上下漂移）
        let (wander_x, wander_y) = if self.pet_interact.dragging {
            (0.0, 0.0)
        } else if roam_walking {
            let step_hop = (tf * 11.0).sin().abs() * 3.4;
            (0.0, -step_hop * u)
        } else if self.pet_interact.dragged_pos.is_some() {
            let idle_bob = (tf * 2.4).sin() * 1.4;
            (0.0, idle_bob * u)
        } else if dancing {
            let (live_peak, live_bass) = crate::lan_share::live_music_beat_energy(true);
            let beat = if live_peak > 0.015 || live_bass > 0.015 {
                let raw = (live_bass * 0.72 + live_peak * 0.28).clamp(0.0, 1.0);
                let atk = if raw > self.pet_interact.audio_beat_smooth { 0.45 } else { 0.14 };
                self.pet_interact.audio_beat_smooth += (raw - self.pet_interact.audio_beat_smooth) * atk;
                (self.pet_interact.audio_beat_smooth * 1.15).clamp(0.08, 1.0)
            } else {
                self.pet_interact.audio_beat_smooth *= 0.88;
                (tf * 4.2).sin().abs().powf(1.55) * 0.68 + (tf * 8.4 + 0.65).sin().abs() * 0.32
            };
            let hop = beat * if compact_outside_mode { 6.6 } else { 9.8 };
            let sway_x = (tf * 3.1).sin() * if compact_outside_mode { 4.2 } else { 5.4 } * (0.65 + beat * 0.45);
            (sway_x * u, -hop * u)
        } else if !self.current_power_budget(_env, free_drag_active || tour_outside_active || self.open).allow_idle_roam {
            (0.0, 0.0)
        } else {
            let hop_phase = ((tf % 4.2) / 0.44).clamp(0.0, 1.0);
            let mini_hop = (hop_phase * std::f32::consts::PI).sin() * if compact_outside_mode { 3.8 } else { 6.4 };
            let peek_x = (tf * 1.15).sin() * if island_roam_mode { 2.0 } else { 3.4 };
            let idle_bob = (tf * 2.6).sin() * 1.3;
            (peek_x * u, (-mini_hop + idle_bob) * u)
        };
        let raw_x = lerp(home_pos.x, smoothed_target.x, u) + wander_x;
        let raw_y = lerp(home_pos.y, smoothed_target.y, u) - arc_h - land_bounce + wander_y;
        // 岛屿基准水平线：始终锚定岛体默认站位，不受岛仔拖拽影响，确保 AI 仔纹丝不动。
        let island_row_y = lerp(home_pos.y, final_target.y, u).clamp(min_pet_y, win.bottom() - 22.0);
        // 若岛仔已被拖出主窗口范围，则交由独立全屏透明浮动视口渲染，但继续保留下方 AI 仔渲染
        let main_in_floating_vp = free_drag_active && !win.expand(-12.0).contains(Pos2::new(raw_x, raw_y));
        let mut cur_x = if self.pet_interact.dragging {
            raw_x.clamp(win.left() + 24.0, win.right() - 24.0)
        } else {
            raw_x.clamp(pet_left_bound, pet_right_bound)
        };
        let mut cur_y = raw_y.clamp(min_pet_y, win.bottom() - 22.0);
        let mut daozai_row_y = if let Some([_, dy]) = self.pet_interact.dragged_pos {
            dy.clamp(min_pet_y, win.bottom() - 22.0)
        } else {
            island_row_y
        };
        let alpha = smoothstep(0.08, 0.30, eff_pc);
        let weather_outfit = self.pet_weather_outfit();
        let mut idle_gather_seg: Option<(f32, f32)> = None;
        if main_in_floating_vp {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
        } else {
        // 多显示器岛仔跨屏巡逻感知 + 轻柔鼠标引力（不干扰自由拖拽）
        if !cfg!(test) && !self.pet_interact.dragging && self.pet_interact.dragged_pos.is_none() {
            let mut target_gx = 0.0_f32;
            let mut cs_dir = 0.0_f32;
            let mut cs_target: Option<String> = None;
            if self.displays.len() > 1 {
                if let (Some(point), Some(active)) = (
                    _env.desktop_cursor,
                    crate::display_layout::selected(&self.displays, &self.settings.display_id),
                ) {
                    let zoom = self.settings.island_scale() * ui.ctx().zoom_factor();
                    let tgt = crate::display_layout::drag_target(&self.displays, active, point, zoom);
                    if tgt.id != active.id {
                        let a_cx = (active.bounds.left + active.bounds.right) / 2;
                        let t_cx = (tgt.bounds.left + tgt.bounds.right) / 2;
                        cs_dir = if t_cx >= a_cx { 1.0 } else { -1.0 };
                        cs_target = Some(tgt.id.clone());
                        target_gx = cs_dir * 9.5;
                    }
                }
            }
            if cs_dir != 0.0 {
                self.pet_interact.cross_screen_dir = cs_dir;
                self.pet_interact.cross_screen_target_id = cs_target.clone();
                self.pet_interact.cross_screen_stay_secs = (self.pet_interact.cross_screen_stay_secs + self.dt).min(30.0);
                if self.pet_interact.cross_screen_stay_secs >= 1.2 {
                    if let Some(tid) = cs_target {
                        self.pet_interact.cross_screen_offer = Some((tid, cs_dir, self.t + 5.0));
                    }
                }
                roam_facing = cs_dir;
            } else {
                self.pet_interact.cross_screen_dir = 0.0;
                self.pet_interact.cross_screen_target_id = None;
                self.pet_interact.cross_screen_stay_secs = 0.0;
                if self.pet_interact.cross_screen_offer.as_ref().is_some_and(|(_, _, exp)| self.t >= *exp) {
                    self.pet_interact.cross_screen_offer = None;
                }
                // 同屏微距鼠标引力：光标靠近岛仔 150px 内时，岛仔轻倾 ±4.5px 望向光标
                if let Some(cpos) = _env.cursor {
                    let dx = cpos.x - cur_x;
                    let dist = cpos.distance(Pos2::new(cur_x, cur_y));
                    if dist < 150.0 && dist > 18.0 {
                        let pull = (1.0 - dist / 150.0).clamp(0.0, 1.0);
                        target_gx = (dx / 150.0).clamp(-1.0, 1.0) * 4.5 * pull;
                    }
                }
            }
            let dt_g = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.05);
            self.pet_interact.mouse_gravity_x += (target_gx - self.pet_interact.mouse_gravity_x) * (1.0 - (-7.0 * dt_g).exp());
            cur_x = (cur_x + self.pet_interact.mouse_gravity_x).clamp(pet_left_bound, pet_right_bound);
        }
        // 用户手动移动岛仔后永久停留在新工位，不再自动退回初始位置（互动期间会临时走过去，结束后走回新工位）
        // 收集所有动态通知悬浮球障碍区域（供平时站位、双仔互动选位与最终防重叠兜底共用）
        let mut float_orb_obs: Vec<Rect> = Vec::with_capacity(6);
        if let Some(br) = outside_badge {
            float_orb_obs.push(br);
            float_orb_obs.extend(self.outside_badge_body_rects(br));
        }
        if let Some(or) = self.oppo_orb_rect {
            float_orb_obs.push(or);
        }
        // 稳定避让动态通知悬浮球与主岛面板（即使用户刚手动移动过岛仔，只要未按住拖拽也会实时避让）
        if !self.pet_interact.dragging {
            let mut orb_obs = float_orb_obs.clone();
            if self.pet_interact.dragged_pos.is_some() {
                orb_obs.push(panel);
            }
            for orb in &orb_obs {
                if cur_x >= orb.left() - 24.0
                    && cur_x <= orb.right() + 24.0
                    && cur_y >= orb.top() - 18.0
                    && cur_y <= orb.bottom() + 18.0
                {
                    let push_r = orb.right() + 28.0;
                    let push_l = orb.left() - 28.0;
                    if push_r <= pet_right_bound && cur_x >= orb.center().x {
                        cur_x = push_r;
                    } else if push_l >= pet_left_bound && cur_x < orb.center().x {
                        cur_x = push_l;
                    } else if push_r <= pet_right_bound {
                        cur_x = push_r;
                    } else if push_l >= pet_left_bound {
                        cur_x = push_l;
                    } else {
                        cur_y = (orb.bottom() + 24.0).min(win.bottom() - 24.0);
                        daozai_row_y = cur_y.clamp(min_pet_y, win.bottom() - 22.0);
                    }
                }
            }
        }
        // 双仔闲置近距离互动聚拢：猜拳/下午茶/伸懒腰/看流星/击掌贴贴时，岛仔主动小跑走到 AI 仔身旁在一块互动
        let idle_cycle_gather = (self.t % 84.0) as f32;
        idle_gather_seg = if !self.pet_interact.dragging
            && !self.open
            && self.notice.is_none()
            && !music_playing
            && !self.pet_interact.ai_buddy_was_working
            && self.pet_interact.ai_buddy_prev_count > 0
            && self.t >= self.pet_interact.care_until
            && self.t >= self.pet_interact.ai_buddy_celebrate_until
            && self.pet_interact.scene_mode != 2
            && !quiet_override
            && cfg.mascot_interact_dual_enabled
        {
            if idle_cycle_gather >= 20.0 && idle_cycle_gather < 27.0 {
                Some((20.0, 27.0))
            } else if idle_cycle_gather >= 34.0 && idle_cycle_gather < 41.0 {
                Some((34.0, 41.0))
            } else if idle_cycle_gather >= 48.0 && idle_cycle_gather < 55.0 {
                Some((48.0, 55.0))
            } else if idle_cycle_gather >= 62.0 && idle_cycle_gather < 69.0 {
                Some((62.0, 69.0))
            } else if idle_cycle_gather >= 76.0 && idle_cycle_gather < 83.0 {
                Some((76.0, 83.0))
            } else {
                None
            }
        } else {
            None
        };
        let pick_beside_x = |from_x: f32, target_x: f32, target_y: f32, gap: f32| -> f32 {
            let pref = if from_x <= target_x { -gap } else { gap };
            let c1 = target_x + pref;
            let c2 = target_x - pref;
            let valid = |x: f32| {
                x >= pet_left_bound
                    && x <= pet_right_bound
                    && !panel.expand2(Vec2::new(14.0, 10.0)).contains(Pos2::new(x, target_y))
                    && !float_orb_obs.iter().any(|r| {
                        x >= r.left() - 24.0
                            && x <= r.right() + 24.0
                            && target_y >= r.top() - 18.0
                            && target_y <= r.bottom() + 18.0
                    })
            };
            if valid(c1) {
                c1
            } else if valid(c2) {
                c2
            } else {
                c1.clamp(pet_left_bound, pet_right_bound)
            }
        };
        let mut active_visit_now = false;
        if let (Some((seg_s, seg_e)), Some(ai_pos)) = (idle_gather_seg, self.pet_interact.ai_buddy_pos) {
            // 仅当双仔在同侧或近距离（<= 175px）时才缓步聚拢，防止岛仔每隔十几秒横跨整座灵动岛高速来回闪现
            if (ai_pos[0] - cur_x).abs() <= 175.0 {
                active_visit_now = true;
                let gp = ((idle_cycle_gather - seg_s) / (seg_e - seg_s)).clamp(0.0, 1.0);
                let gather_blend = if gp < 0.26 {
                    smoothstep(0.0, 0.26, gp)
                } else if gp > 0.76 {
                    1.0 - smoothstep(0.76, 1.0, gp)
                } else {
                    1.0
                };
                let gap = if seg_s == 34.0 { 56.0 } else { 40.0 };
                let visit_y = if self.pet_interact.ai_buddy_dragged_pos.is_some() {
                    ai_pos[1].clamp(min_pet_y, win.bottom() - 22.0)
                } else {
                    daozai_row_y
                };
                let visit_x = pick_beside_x(cur_x, ai_pos[0], visit_y, gap);
                if gp < 0.26 || gp > 0.76 {
                    roam_walking = true;
                    cur_y -= (tf * 9.0).sin().abs() * 1.8;
                }
                roam_facing = if ai_pos[0] >= cur_x { 1.0 } else { -1.0 };
                cur_x = lerp(cur_x, visit_x, gather_blend);
                cur_y = lerp(cur_y, visit_y, gather_blend).clamp(min_pet_y, win.bottom() - 22.0);
                // 石头剪刀布惩罚阶段（rp >= 0.54）：按实际双仔间距区分「近距离贴身 6 式」与「远距离隔空/自罚 6 式」
                if seg_s == 34.0 {
                    let rps_rp = ((idle_cycle_gather - 34.0) / 7.0).clamp(0.0, 1.0);
                    if rps_rp >= 0.54 {
                        let pp = ((rps_rp - 0.54) / 0.46).clamp(0.0, 1.0);
                        let round_idx = ((self.t / 84.0) as usize) % 12;
                        let a_wins = round_idx % 2 == 0;
                        let penalty_kind = (round_idx / 2) % 6;
                        let pair_dist = (ai_pos[0] - cur_x).abs();
                        let is_close = pair_dist <= 96.0 && (ai_pos[1] - cur_y).abs() <= 36.0;
                        let dir_to_ai = if ai_pos[0] >= cur_x { 1.0_f32 } else { -1.0_f32 };
                        if a_wins {
                            if is_close {
                                match penalty_kind {
                                    0 => {
                                        // 近身软锤：前冲挥锤敲击后回弹
                                        let lunge = if pp < 0.32 { smoothstep(0.0, 0.32, pp) } else { 1.0 - smoothstep(0.32, 0.72, pp) };
                                        cur_x = (cur_x + dir_to_ai * 11.0 * lunge).clamp(pet_left_bound, pet_right_bound);
                                        cur_y = (cur_y - 3.6 * lunge).clamp(min_pet_y, win.bottom() - 22.0);
                                    }
                                    1 | 2 | 4 => {
                                        // 弹脑门 / 贴纸条 / 递酸柠檬：轻探身 + 小跳
                                        let nudge = (pp * std::f32::consts::PI).sin();
                                        cur_x = (cur_x + dir_to_ai * 7.2 * nudge).clamp(pet_left_bound, pet_right_bound);
                                        cur_y = (cur_y - (tf * 14.0).sin().abs() * 3.8 * nudge).clamp(min_pet_y, win.bottom() - 22.0);
                                    }
                                    3 => {
                                        // 挠痒痒：贴近高频轻抖
                                        let env = (pp * std::f32::consts::PI).sin();
                                        cur_x = (cur_x + dir_to_ai * 8.5 * env + (tf * 26.0).sin() * 1.4 * env).clamp(pet_left_bound, pet_right_bound);
                                    }
                                    _ => {
                                        // 撒彩带：原地开心连跳庆祝
                                        let env = (pp * std::f32::consts::PI).sin();
                                        cur_y = (cur_y - (tf * 12.5).sin().abs() * 5.2 * env).clamp(min_pet_y, win.bottom() - 22.0);
                                    }
                                }
                            } else {
                                // 远距离绝不跨岛前冲：原地抛雪球后坐或得意鼓掌小跳
                                if penalty_kind == 0 {
                                    let wind = if pp < 0.22 { -smoothstep(0.0, 0.22, pp) } else { (1.0 - smoothstep(0.22, 0.55, pp)) * 0.6 };
                                    cur_x = (cur_x + dir_to_ai * 3.5 * wind).clamp(pet_left_bound, pet_right_bound);
                                } else {
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_y = (cur_y - (tf * 11.5).sin().abs() * 4.4 * env).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                            }
                        } else if is_close {
                            match penalty_kind {
                                0 => {
                                    // 软锤命中：压扁后仰 + 哆嗦回弹
                                    if pp >= 0.24 {
                                        let hit_t = ((pp - 0.24) / 0.76).clamp(0.0, 1.0);
                                        let recoil = (1.0 - hit_t).powf(1.4);
                                        let shiver = (tf * 38.0).sin() * 1.9 * recoil;
                                        cur_x = (cur_x - dir_to_ai * 6.5 * recoil + shiver).clamp(pet_left_bound, pet_right_bound);
                                        cur_y = (cur_y + 3.8 * recoil).clamp(min_pet_y, win.bottom() - 22.0);
                                    }
                                }
                                1 | 4 => {
                                    // 弹脑门 / 吃酸柠檬：委屈后退缩起 + 左右哆嗦
                                    let shrink = (pp * std::f32::consts::PI).sin();
                                    let shiver = (tf * 30.0).sin() * 2.0 * shrink;
                                    cur_x = (cur_x - dir_to_ai * 5.2 * shrink + shiver).clamp(pet_left_bound, pet_right_bound);
                                    cur_y = (cur_y + 2.6 * shrink).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                                2 => {
                                    // 被贴纸条：原地害羞小晃
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 10.0).sin() * 2.6 * env).clamp(pet_left_bound, pet_right_bound);
                                }
                                3 => {
                                    // 被挠痒痒：笑得左右打滚乱跳
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 24.0).sin() * 4.5 * env).clamp(pet_left_bound, pet_right_bound);
                                    cur_y = (cur_y - (tf * 18.0).sin().abs() * 3.0 * env).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                                _ => {
                                    // 晕眩转圈：原地画 8 字摇晃
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 14.0).sin() * 4.2 * env).clamp(pet_left_bound, pet_right_bound);
                                    cur_y = (cur_y + (tf * 28.0).sin() * 1.6 * env).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                            }
                        } else {
                            // 远距离自罚/远程惩罚动作（符合空间逻辑）
                            match penalty_kind {
                                0 => {
                                    // 被隔空抛来的雪球砸中后仰一哆嗦
                                    if pp >= 0.42 {
                                        let hit_t = ((pp - 0.42) / 0.58).clamp(0.0, 1.0);
                                        let recoil = (1.0 - hit_t).powf(1.5);
                                        cur_x = (cur_x + (tf * 32.0).sin() * 2.0 * recoil).clamp(pet_left_bound, pet_right_bound);
                                        cur_y = (cur_y + 3.2 * recoil).clamp(min_pet_y, win.bottom() - 22.0);
                                    }
                                }
                                1 => {
                                    // 头顶小乌云：缩身瑟瑟发抖
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 22.0).sin() * 1.3 * env).clamp(pet_left_bound, pet_right_bound);
                                    cur_y = (cur_y + 2.2 * env).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                                2 => {
                                    // 罚站举小木牌：乖乖原地立正微抖
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 8.0).sin() * 0.9 * env).clamp(pet_left_bound, pet_right_bound);
                                }
                                3 => {
                                    // 原地深蹲/俯卧撑：有节奏上下起蹲
                                    let squat = ((pp * std::f32::consts::PI * 6.0).sin().abs()) * 4.4;
                                    cur_y = (cur_y + squat).clamp(min_pet_y, win.bottom() - 22.0);
                                }
                                4 => {
                                    // 头顶平衡小橘子：左右轻晃找平衡
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 7.5).sin() * 3.2 * env).clamp(pet_left_bound, pet_right_bound);
                                }
                                _ => {
                                    // 害羞套纸袋：轻幅左右摇摆
                                    let env = (pp * std::f32::consts::PI).sin();
                                    cur_x = (cur_x + (tf * 9.0).sin() * 2.2 * env).clamp(pet_left_bound, pet_right_bound);
                                }
                            }
                        }
                    }
                }
            }
        }
        // AI 仔工作中，岛仔亲自端冰美式/递水/擦汗/加油走过去照顾，结束后满意走回当前工位
        if self.t < self.pet_interact.care_until
            && self.pet_interact.care_kind != 0
            && !self.pet_interact.dragging
        {
            if let Some(ai_pos) = self.pet_interact.ai_buddy_pos {
                active_visit_now = true;
                let total = (self.pet_interact.care_until - self.pet_interact.care_start_t).max(1.0) as f32;
                let cp = ((self.t - self.pet_interact.care_start_t) as f32 / total).clamp(0.0, 1.0);
                let walk_blend = if cp < 0.30 {
                    smoothstep(0.0, 0.30, cp)
                } else if cp > 0.74 {
                    1.0 - smoothstep(0.74, 1.0, cp)
                } else {
                    1.0
                };
                let visit_y = ai_pos[1].clamp(min_pet_y, win.bottom() - 22.0);
                let visit_x = pick_beside_x(cur_x, ai_pos[0], visit_y, 34.0);
                if cp < 0.30 || cp > 0.74 {
                    roam_walking = true;
                    cur_y -= (tf * 11.5).sin().abs() * 2.4;
                }
                roam_facing = if ai_pos[0] >= cur_x { 1.0 } else { -1.0 };
                cur_x = lerp(cur_x, visit_x, walk_blend);
                cur_y = lerp(cur_y, visit_y, walk_blend).clamp(min_pet_y, win.bottom() - 22.0);
            }
        }
        // 多路/单路 AI 报错时，岛仔立刻小跑去拍触发报错的那只 AI 仔肩膀安慰，结束后走回原工位
        if self.t < self.pet_interact.ai_comfort_until && !self.pet_interact.dragging && !active_visit_now {
            if let Some(err_pos) = self.pet_interact.ai_comfort_target_pos.or(self.pet_interact.ai_buddy_pos) {
                active_visit_now = true;
                let rem = (self.pet_interact.ai_comfort_until - self.t).clamp(0.0, 4.8) as f32;
                let cp = (1.0 - rem / 4.8).clamp(0.0, 1.0);
                let walk_blend = if cp < 0.24 {
                    smoothstep(0.0, 0.24, cp)
                } else if cp > 0.78 {
                    1.0 - smoothstep(0.78, 1.0, cp)
                } else {
                    1.0
                };
                let visit_y = err_pos[1].clamp(min_pet_y, win.bottom() - 22.0);
                let visit_x = pick_beside_x(cur_x, err_pos[0], visit_y, 34.0);
                if cp < 0.24 || cp > 0.78 {
                    roam_walking = true;
                    cur_y -= (tf * 12.0).sin().abs() * 2.4;
                }
                roam_facing = if err_pos[0] >= cur_x { 1.0 } else { -1.0 };
                cur_x = lerp(cur_x, visit_x, walk_blend);
                cur_y = lerp(cur_y, visit_y, walk_blend).clamp(min_pet_y, win.bottom() - 22.0);
            }
        }
        // 高功耗/高温扇风降温互动：主动小跑靠近灵动岛边缘并始终朝向发烫的岛体吹风降温，降温后平滑回到原位
        let want_thermal_visit = self.pet_interact.high_thermal_active
            && !self.pet_interact.dragging
            && !active_visit_now
            && !self.open;
        let dt_tv = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.05);
        let tv_step = dt_tv * 0.48;
        if want_thermal_visit {
            self.pet_interact.thermal_visit_t = (self.pet_interact.thermal_visit_t + tv_step).min(1.0);
        } else {
            self.pet_interact.thermal_visit_t = (self.pet_interact.thermal_visit_t - tv_step).max(0.0);
        }
        let fan_target_x = panel.center().x;
        if self.pet_interact.thermal_visit_t > 0.005 && !self.pet_interact.dragging && !active_visit_now {
            let tb = smoothstep(0.0, 1.0, self.pet_interact.thermal_visit_t);
            let cool_y = shared_row_y;
            // 始终在当前同侧内缘缓步靠近灵动岛扇风（不与 AI 仔互相推挤，避免同侧 60fps 闪烁死循环）
            let on_left_side = cur_x <= panel.center().x;
            let cool_x = if on_left_side {
                (panel.left() - 32.0).max(pet_left_bound)
            } else {
                (panel.right() + 32.0).min(pet_right_bound)
            };
            let tgt_x = panel.center().x;
            if self.pet_interact.thermal_visit_t > 0.03 && self.pet_interact.thermal_visit_t < 0.97 && (cool_x - cur_x).abs() > 3.0 {
                roam_walking = true;
                cur_y -= (tf * 11.0).sin().abs() * 2.2;
            }
            roam_facing = if tgt_x >= cur_x { 1.0 } else { -1.0 };
            cur_x = lerp(cur_x, cool_x, tb);
            cur_y = lerp(cur_y, cool_y, tb).clamp(min_pet_y, win.bottom() - 22.0);
        }
        // 互动/递水/扇风结束后再做一次悬浮球防重叠兜底，确保岛仔绝不会叠在微信/通知悬浮球上
        if !self.pet_interact.dragging && !float_orb_obs.is_empty() {
            for orb in &float_orb_obs {
                if cur_x >= orb.left() - 24.0
                    && cur_x <= orb.right() + 24.0
                    && cur_y >= orb.top() - 18.0
                    && cur_y <= orb.bottom() + 18.0
                {
                    let push_r = orb.right() + 28.0;
                    let push_l = orb.left() - 28.0;
                    let ok_r = push_r <= pet_right_bound && !(push_r >= panel.left() - 16.0 && push_r <= panel.right() + 16.0);
                    let ok_l = push_l >= pet_left_bound && !(push_l >= panel.left() - 16.0 && push_l <= panel.right() + 16.0);
                    if ok_r && (!ok_l || cur_x >= orb.center().x) {
                        cur_x = push_r;
                    } else if ok_l {
                        cur_x = push_l;
                    }
                }
            }
        }
        let alpha = smoothstep(0.08, 0.30, eff_pc);
        let limb_t = smoothstep(0.32, 0.84, eff_pc);
        cur_y = cur_y.clamp(min_pet_y, max_pet_y);

        let pet_rect = Rect::from_min_max(
            Pos2::new(cur_x - (body_r + 3.0), cur_y - (body_r + 8.0)),
            Pos2::new(cur_x + (body_r + 3.0), cur_y + body_r + 1.0),
        );
        self.outside_pet_rect = if u > 0.3 { Some(pet_rect) } else { None };
        self.outside_pet_bubble_rect = None;

        if self.guide_scale_smooth > 1.04 && alpha > 0.1 {
            let acc = crate::auralsle_ai_status::plugins::active_accent_color();
            let pulse = ((self.t as f32) * 3.8).sin() * 0.5 + 0.5;
            let ring_r = body_r + 5.5 + pulse * 3.0;
            let ring_a = ((0.38 + pulse * 0.42) * 255.0 * alpha) as u8;
            let p_halo = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
            p_halo.circle_stroke(
                Pos2::new(cur_x, cur_y),
                ring_r,
                egui::Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), ring_a)),
            );
            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
        }
        // 跨设备旅居中：显示低存在感可点击回归胶囊（无白描边、无阴影、精确避让卫星环与 AI 仔）
        let mut daozai_traveling_hide = false;
        if self.pet_interact.pet_traveling_to_phone {
            daozai_traveling_hide = true;
            let (bg_c, _, hov_c, txt_c) = self.pet_menu_theme_colors();
            let tr_label = "🧳 旅居中";
            let tr_font = theme::font(9.2, theme::W::Semibold);
            let tr_tw = ui.painter().layout_no_wrap(tr_label.to_owned(), tr_font.clone(), txt_c).size().x;
            let pw = (tr_tw + 16.0).clamp(58.0, 90.0);
            let ph = 20.0_f32;
            let mut tr_cx = cur_x;
            let tr_cy = cur_y + 1.0;
            // 主动避让面板、通知悬浮球、卫星环（如 25m 专注环）以及 AI 仔
            let min_gap = 8.0_f32;
            let mut obs: Vec<Rect> = vec![panel];
            if let Some(sat) = satellite_rect { obs.push(sat); }
            if let Some(nr) = notice_rect { obs.push(nr); }
            for fo in &float_orb_obs { obs.push(*fo); }
            if let Some(ap) = self.pet_interact.ai_buddy_pos {
                obs.push(Rect::from_center_size(Pos2::new(ap[0], ap[1]), Vec2::new(34.0, 34.0)));
            }
            for o in &obs {
                let candidate = Rect::from_center_size(Pos2::new(tr_cx, tr_cy), Vec2::new(pw, ph));
                if candidate.intersects(o.expand(min_gap - 1.0)) {
                    let push_r = o.right() + min_gap + pw * 0.5;
                    let push_l = o.left() - min_gap - pw * 0.5;
                    let can_r = push_r + pw * 0.5 <= win.right() - 6.0;
                    let can_l = push_l - pw * 0.5 >= win.left() + 6.0;
                    if cur_x >= panel.center().x {
                        if can_r { tr_cx = push_r; } else if can_l { tr_cx = push_l; }
                    } else if can_l {
                        tr_cx = push_l;
                    } else if can_r {
                        tr_cx = push_r;
                    }
                }
            }
            tr_cx = tr_cx.clamp(win.left() + pw * 0.5 + 6.0, (win.right() - pw * 0.5 - 6.0).max(win.left() + pw * 0.5 + 6.0));
            let pill_r = Rect::from_center_size(Pos2::new(tr_cx, tr_cy), Vec2::new(pw, ph));
            let p_tr = ui.painter().with_clip_rect(pet_canvas.expand(24.0));
            let resp = ui.interact(pill_r, egui::Id::new("daozai-travel-return-pill"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let fill = Color32::from_rgba_unmultiplied(bg_c.r(), bg_c.g(), bg_c.b(), bg_c.a().max(236));
            let hov_fill = Color32::from_rgba_unmultiplied(
                hov_c.r().saturating_add(16),
                hov_c.g().saturating_add(16),
                hov_c.b().saturating_add(16),
                fill.a(),
            );
            p_tr.rect_filled(pill_r, 10.0, if resp.hovered() { hov_fill } else { fill });
            let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
            self.paint_card_body_themed(&p_tr, pill_r, 10.0, feather, 0.72, win, false, false);
            p_tr.text(pill_r.center(), egui::Align2::CENTER_CENTER, tr_label, tr_font, txt_c);
            self.pet_bubble_glass_rects.push((pill_r, 10.0));
            if resp.clicked() {
                self.pet_interact.pet_traveling_to_phone = false;
                self.pet_interact.pet_travel_anim_t = self.t;
                let _ = self.pet_interact.record_interaction(3);
                self.pet.react(PetState::Happy);
                self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
            }
            self.outside_pet_rect = Some(pill_r);
        }
        // 庆祝彩屑 + 报错安慰扳手微剧场（已按要求移除音乐外围蓝色脉冲圈，保留弹跳与音符；旅居中严禁绘制岛仔道具与鱼竿）
        if !daozai_traveling_hide {
            let p_fx = ui.painter().with_clip_rect(pet_canvas.expand(44.0));
            if self.t < self.pet_interact.ai_buddy_celebrate_until && alpha > 0.1 {
                let colors = [
                    Color32::from_rgb(245, 158, 11),
                    Color32::from_rgb(56, 189, 248),
                    Color32::from_rgb(52, 211, 153),
                    Color32::from_rgb(244, 114, 182),
                ];
                for i in 0..6 {
                    let ph = (tf * 3.1 + i as f32 * 0.7).fract();
                    let cx_i = cur_x + ((i as f32 - 2.5) * 9.5) + (tf * 4.0 + i as f32).sin() * 3.5;
                    let cy_i = cur_y - body_r - 2.0 - ph * 16.0;
                    p_fx.circle_filled(Pos2::new(cx_i, cy_i), 1.7, Color32::from_rgba_unmultiplied(colors[i % 4].r(), colors[i % 4].g(), colors[i % 4].b(), ((1.0 - ph) * 235.0 * alpha) as u8));
                }
            }
            if self.t < self.pet_interact.ai_comfort_until && alpha > 0.1 {
                let wx = cur_x + if cur_x >= panel.center().x { -body_r - 7.0 } else { body_r + 7.0 };
                let wy = cur_y - 3.0 + (tf * 6.0).sin() * 1.8;
                p_fx.text(Pos2::new(wx, wy), egui::Align2::CENTER_CENTER, "🔧", egui::FontId::proportional(9.5), Color32::from_rgba_unmultiplied(248, 250, 252, (230.0 * alpha) as u8));
            }
            // 专注垂钓鱼竿与浮标 + 完成时跃出彩色小鱼
            if self.pomo.running && self.pomo.phase == Phase::Focus && !self.pet_interact.dragging && alpha > 0.15 {
                let dir = if cur_x >= panel.center().x { -1.0_f32 } else { 1.0_f32 };
                let rod_base = Pos2::new(cur_x + dir * (body_r * 0.7), cur_y + 1.5);
                let rod_tip = Pos2::new(rod_base.x + dir * 16.0, rod_base.y - 9.0);
                let near_done = (self.pomo.remaining / self.phase_secs(Phase::Focus).max(1.0)) < 0.1;
                let bob = (tf * if near_done { 9.5 } else { 2.6 }).sin() * if near_done { 2.8 } else { 1.2 };
                let bob_pos = Pos2::new(rod_tip.x + dir * 2.0, rod_tip.y + 14.0 + bob);
                p_fx.line_segment([rod_base, rod_tip], egui::Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(203, 213, 225, (210.0 * alpha) as u8)));
                p_fx.line_segment([rod_tip, bob_pos], egui::Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(148, 163, 184, (170.0 * alpha) as u8)));
                p_fx.circle_filled(bob_pos, 2.0, Color32::from_rgba_unmultiplied(248, 113, 113, (230.0 * alpha) as u8));
            }
            if self.t < self.pet_interact.fish_catch_until && alpha > 0.1 {
                let prog = (1.0 - (self.pet_interact.fish_catch_until - self.t) as f32 / 5.5).clamp(0.0, 1.0);
                let arc_y = (prog * std::f32::consts::PI).sin() * 22.0;
                let fx = cur_x + (prog - 0.5) * 26.0;
                let fy = cur_y - body_r - 2.0 - arc_y;
                let fish_col = match self.pet_interact.fish_last_species % 6 {
                    0 => Color32::from_rgb(249, 115, 22),
                    1 => Color32::from_rgb(167, 139, 250),
                    2 => Color32::from_rgb(56, 189, 248),
                    3 => Color32::from_rgb(250, 204, 21),
                    4 => Color32::from_rgb(96, 165, 250),
                    _ => Color32::from_rgb(244, 114, 182),
                };
                p_fx.circle_filled(Pos2::new(fx, fy), 4.0, fish_col);
                p_fx.line_segment([Pos2::new(fx - 3.5, fy), Pos2::new(fx - 7.0, fy - 2.6)], egui::Stroke::new(1.5_f32, fish_col));
                p_fx.line_segment([Pos2::new(fx - 3.5, fy), Pos2::new(fx - 7.0, fy + 2.6)], egui::Stroke::new(1.5_f32, fish_col));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            }
            // 胶囊弹球小游戏（鼠标靠近弹球作为球拍反弹计分）
            if self.pet_interact.pong_active {
                let dt_p = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.033);
                let mut bx = self.pet_interact.pong_ball[0] + self.pet_interact.pong_vel[0] * dt_p;
                let mut by = self.pet_interact.pong_ball[1] + self.pet_interact.pong_vel[1] * dt_p;
                let mut vx = self.pet_interact.pong_vel[0];
                let mut vy = self.pet_interact.pong_vel[1];
                let top_b = (panel.top() - 8.0).max(min_pet_y - 10.0);
                let bot_b = (panel.bottom() + 18.0).min(win.bottom() - 10.0);
                if by <= top_b { by = top_b; vy = vy.abs(); }
                if by >= bot_b { by = bot_b; vy = -vy.abs(); }
                if bx <= pet_left_bound { bx = pet_left_bound; vx = vx.abs(); }
                if bx >= pet_right_bound { bx = pet_right_bound; vx = -vx.abs(); }
                if Pos2::new(bx, by).distance(Pos2::new(cur_x, cur_y)) < body_r + 6.0 && (self.t - self.pet_interact.pong_last_hit_t) > 0.16 {
                    vx = if bx >= cur_x { vx.abs().max(125.0) } else { -vx.abs().max(125.0) };
                    self.pet_interact.pong_last_hit_t = self.t;
                    self.pet.react(PetState::Happy);
                }
                if let Some(ap) = self.pet_interact.ai_buddy_pos {
                    if Pos2::new(bx, by).distance(Pos2::new(ap[0], ap[1])) < 20.0 && (self.t - self.pet_interact.pong_last_hit_t) > 0.16 {
                        vx = if bx >= ap[0] { vx.abs().max(125.0) } else { -vx.abs().max(125.0) };
                        self.pet_interact.pong_last_hit_t = self.t;
                        self.pet_interact.ai_buddy_wave_until = self.t + 0.5;
                    }
                }
                if let Some(cpos) = _env.cursor {
                    if Pos2::new(bx, by).distance(cpos) < 24.0 && (self.t - self.pet_interact.pong_last_hit_t) > 0.16 {
                        vx = if bx >= cpos.x { (vx.abs() * 1.04).min(240.0) } else { -(vx.abs() * 1.04).min(240.0) };
                        vy = ((by - cpos.y) * 3.5).clamp(-135.0, 135.0);
                        self.pet_interact.pong_last_hit_t = self.t;
                        self.pet_interact.pong_score = self.pet_interact.pong_score.saturating_add(1);
                        let sc_now = self.pet_interact.pong_score;
                        crate::auralsle_ai_status::config::update(|c| {
                            if sc_now > c.pet_pong_best_score {
                                c.pet_pong_best_score = sc_now;
                            }
                        });
                        p_fx.circle_stroke(Pos2::new(bx, by), 10.0, egui::Stroke::new(1.5_f32, crate::auralsle_ai_status::plugins::active_accent_color()));
                    }
                }
                self.pet_interact.pong_ball = [bx, by];
                self.pet_interact.pong_vel = [vx, vy];
                let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                p_fx.circle_filled(Pos2::new(bx - vx * 0.018, by - vy * 0.018), 3.0, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 100));
                p_fx.circle_filled(Pos2::new(bx, by), 5.0, acc);
                let sp_r = Rect::from_center_size(Pos2::new(cur_x, cur_y - body_r - 12.0), Vec2::new(28.0, 15.0));
                let (bg_c, _, _, txt_c) = self.pet_menu_theme_colors();
                p_fx.rect_filled(sp_r, 7.5, bg_c);
                p_fx.text(sp_r.center(), egui::Align2::CENTER_CENTER, format!("{}", self.pet_interact.pong_score), egui::FontId::proportional(9.2), txt_c);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(8));
            }
        }

        if !daozai_traveling_hide {
        let mut pet_card = Card::new(ui, Pos2::new(cur_x - 36.0, cur_y - 36.0), pet_canvas.expand(40.0)).faded(alpha);
        pet_card.live = u > 0.55;
        let hit_pad = ((self.guide_scale_smooth - 1.0) * 14.0).max(0.0);
        let hit = pet_card
            .hit_drag(18.0 - hit_pad, 13.0 - hit_pad, 36.0 + hit_pad * 2.0, 37.0 + hit_pad * 2.0, "outside-jumping-pet")
            .on_hover_cursor(if self.pet_interact.dragging { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        let hovered = hit.hovered();
        if hit.dragged() {
            self.pet_interact.cancel_pending_clicks();
            if let Some(pos) = hit.interact_pointer_pos() {
                if !self.pet_interact.dragging {
                    self.pet_interact.show_bubble(
                        crate::locale::tx("哇，被提起来啦！把我放哪儿呀~"),
                        crate::pet_interact::BubbleAction::None,
                        2.5,
                        self.t,
                    );
                }
                self.pet_interact.dragging = true;
                self.pet_interact.returning_home = false;
                let drag_bounds = _env.screen.unwrap_or(win);
                self.pet_interact.dragged_pos = Some([
                    pos.x.clamp(drag_bounds.left() + 24.0, drag_bounds.right() - 24.0),
                    pos.y.clamp(drag_bounds.top() + 22.0, drag_bounds.bottom() - 26.0),
                ]);
            }
        }
        if hit.drag_stopped() && self.pet_interact.dragging {
            self.pet_interact.dragging = false;
            self.pet_interact.drag_settle_t = self.t;
            if let Some([px, py]) = self.pet_interact.dragged_pos {
                let off = [px - panel.center().x, py - panel.center().y];
                crate::auralsle_ai_status::config::update(|c| c.mascot_offset_xy = Some(off));
            }
            self.pet_interact.show_bubble(
                crate::locale::tx("好呀~ 我就待在这里陪你，互动完也会自己回来哦"),
                crate::pet_interact::BubbleAction::None,
                3.2,
                self.t,
            );
        }
        // 光标靠近时自动扭头看向用户
        if let Some(cur) = _env.cursor {
            let d_cur = cur - Pos2::new(cur_x, cur_y);
            if d_cur.length() < 85.0 && !roam_walking {
                roam_facing = if d_cur.x >= 0.0 { 1.0 } else { -1.0 };
            }
        }
        let active_prop = self.pet_prop();
        let weather_outfit = self.pet_weather_outfit();

        crate::auralsle_ai_status::aora_face::draw_daozai_outside_with_limbs_ex(
            &pet_card,
            36.0,
            36.0,
            body_r,
            limb_t,
            self.t,
            hovered,
            self.pet_interact.forced_sleep,
            roam_facing,
            link,
            active_prop,
            weather_outfit,
            roam_walking,
            roam_look_up,
        );
        {
            let low_bat_now = _env.battery.is_some_and(|b| b <= 20) && !_env.charging;
            let long_wait_now = self.pet_interact.ai_buddy_was_working
                && self.pet_interact.ai_work_streak_start_t > 0.0
                && (self.t - self.pet_interact.ai_work_streak_start_t) >= 120.0;
            let squad_cmd_now = self.pet_interact.ai_buddy_prev_count >= 2 && self.pet_interact.ai_buddy_was_working;
            // 岛上时钟整点报时（每整点前 12 秒摇金铃 + 弹一次轻巧报时气泡）
            let now_dt = chrono::Local::now();
            let hourly_chime_now = !cfg!(test) && chrono::Timelike::minute(&now_dt) == 0 && chrono::Timelike::second(&now_dt) < 12;
            if hourly_chime_now {
                let h_key = (chrono::Datelike::ordinal(&now_dt) as i32) * 24 + (chrono::Timelike::hour(&now_dt) as i32);
                if self.pet_interact.last_hourly_chime_hour != h_key {
                    self.pet_interact.last_hourly_chime_hour = h_key;
                    self.pet.react(PetState::Happy);
                    self.pet_interact.show_bubble(
                        format!("铛铛~ 整点报时 {:02}:00 啦，伸个懒腰吧 🔔", chrono::Timelike::hour(&now_dt)),
                        crate::pet_interact::BubbleAction::None,
                        4.2,
                        self.t,
                    );
                }
            }
            // 插拔电源瞬间彩蛋：插电满血蹦起冒绿电，拔电切回乖巧省电态
            if !cfg!(test) {
                if let Some(prev_ch) = self.pet_interact.last_charging_state {
                    if _env.charging && !prev_ch {
                        self.pet_interact.charge_burst_until = self.t + 3.2;
                        self.pet.react(PetState::Happy);
                    } else if !_env.charging && prev_ch {
                        self.pet.react(PetState::Satisfied);
                    }
                }
                self.pet_interact.last_charging_state = Some(_env.charging);
            }
            let water_remind_now = self.health_pending[crate::extras::HealthReminder::Water as usize];
            let sit_remind_now = self.health_pending[crate::extras::HealthReminder::Sit as usize];
            let net_down_bps = self.performance.latest.network[0].unwrap_or(0.0);
            let net_up_bps = self.performance.latest.network[1].unwrap_or(0.0);
            let high_net_now = net_down_bps >= 5_000_000.0 || net_up_bps >= 5_000_000.0;
            let toward_island = cur_x < panel.center().x;
            let full_bat_now = _env.charging && _env.battery.is_some_and(|b| b >= 100);
            let course_due_now = actual_course_rect.is_some();
            let late_night_now = !cfg!(test)
                && ((chrono::Timelike::hour(&now_dt) == 23 && chrono::Timelike::minute(&now_dt) >= 30)
                    || chrono::Timelike::hour(&now_dt) < 5);
            let oppo_toward_r = self.oppo_orb_rect.map_or(toward_island, |r| r.center().x >= cur_x);
            let (sys_vol_pct, sys_muted_now) = _env.volume.unwrap_or((50, false));
            let loud_music_now = !sys_muted_now && sys_vol_pct >= 85 && music_playing;
            let active_mail_code = self.mail.code_item().and_then(|item| {
                if !self.mail_code_hidden(item) { item.code.clone() } else { None }
            });
            let camera_flash_rem = (self.pet_interact.camera_flash_until - self.t).max(0.0) as f32;
            let holiday_kind: u8 = if cfg!(test) {
                0
            } else {
                let m = chrono::Datelike::month(&now_dt);
                let d = chrono::Datelike::day(&now_dt);
                let wd = chrono::Datelike::weekday(&now_dt);
                let hr = chrono::Timelike::hour(&now_dt);
                if m == 12 && (24..=26).contains(&d) {
                    1
                } else if (m == 1 && d <= 3) || (m == 2 && d <= 20) {
                    2
                } else if matches!(wd, chrono::Weekday::Sat | chrono::Weekday::Sun) && (9..=18).contains(&hr) {
                    3
                } else {
                    0
                }
            };
            // 打字节律跟拍 & 停手 15 秒放松打哈欠
            if let Some(idle_s) = _env.idle_seconds {
                if idle_s < 1.2 {
                    self.pet_interact.was_typing_active = true;
                } else if self.pet_interact.was_typing_active && idle_s >= 15.0 {
                    self.pet_interact.was_typing_active = false;
                    self.pet_interact.idle_yawn_until = self.t + 3.2;
                }
            }
            if active_mail_code.is_some() && hit.clicked() {
                if let Some(code_txt) = active_mail_code.as_ref() {
                    ui.ctx().copy_text(code_txt.clone());
                    self.pet.react(PetState::Happy);
                    self.pet_interact.show_bubble(
                        format!("验证码 {} 已帮你复制好啦 ✉️", code_txt),
                        crate::pet_interact::BubbleAction::None,
                        3.6,
                        self.t,
                    );
                }
            }

            let hw_ok = cfg.mascot_interact_hw_enabled && !quiet_override;
            let daily_ok = cfg.mascot_interact_daily_enabled && !quiet_override;
            let hide_private = crate::pet_utils::is_presentation_mode();
            if let Some((demo_id, _rem)) = crate::pet::gallery::active_desktop_demo() {
                crate::pet::gallery::draw_action_overlay_effect(
                    &pet_card,
                    36.0,
                    36.0,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    demo_id,
                    self.t as f32,
                );
            } else if hw_ok && self.oppo_sending {
                crate::auralsle_ai_status::aora_face::draw_buddy_oppo_beam(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    oppo_toward_r,
                    self.t as f32,
                );
            } else if daily_ok && camera_flash_rem > 0.0 {
                crate::auralsle_ai_status::aora_face::draw_daozai_camera_flash(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    camera_flash_rem,
                );
            } else if daily_ok && !hide_private && active_mail_code.is_some() {
                crate::auralsle_ai_status::aora_face::draw_daozai_mail_envelope(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if hw_ok && self.pet_interact.mic_active_calm {
                crate::auralsle_ai_status::aora_face::draw_daozai_on_air_sign(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if hw_ok && self.pet_interact.high_thermal_active {
                // 风扇与折扇始终朝向发烫的灵动岛本体吹风降温
                crate::auralsle_ai_status::aora_face::draw_mascot_cooling_fan(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    cur_x < fan_target_x,
                    self.t as f32,
                    self.pet_interact.high_thermal_level,
                );
            } else if hw_ok && !self.network_online {
                crate::auralsle_ai_status::aora_face::draw_daozai_offline_router(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if low_bat_now {
                let toward_r = self.pet_interact.ai_buddy_pos.map_or(toward_island, |ap| ap[0] >= cur_x);
                crate::auralsle_ai_status::aora_face::draw_daozai_low_battery_charger(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_r,
                    self.t as f32,
                );
            } else if hourly_chime_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_hourly_bell(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if water_remind_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_water_cup(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if high_net_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_net_packet_catch(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    net_down_bps >= net_up_bps,
                    self.t as f32,
                );
            } else if self.pomo.running {
                crate::auralsle_ai_status::aora_face::draw_daozai_pomo_hourglass(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if squad_cmd_now {
                let toward_r = self.pet_interact.ai_buddy_pos.map_or(toward_island, |ap| ap[0] >= cur_x);
                crate::auralsle_ai_status::aora_face::draw_daozai_squad_commander(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_r,
                    self.t as f32,
                );
            } else if long_wait_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_waiting_stool(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    self.t as f32,
                );
            } else if full_bat_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_full_battery_flag(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if course_due_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_schoolbag(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if late_night_now {
                crate::auralsle_ai_status::aora_face::draw_daozai_night_lamp(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    self.t as f32,
                );
            } else if holiday_kind != 0 {
                crate::auralsle_ai_status::aora_face::draw_daozai_holiday_charm(
                    &pet_card,
                    36.0,
                    36.0,
                    body_r,
                    toward_island,
                    holiday_kind,
                    self.t as f32,
                );
            }
            if sys_muted_now {
                crate::auralsle_ai_status::aora_face::draw_buddy_muted_ears(&pet_card, 36.0, 36.0, body_r, self.t as f32);
            } else if loud_music_now {
                crate::auralsle_ai_status::aora_face::draw_buddy_loud_waves(&pet_card, 36.0, 36.0, body_r, self.t as f32);
            } else if _env.idle_seconds.is_some_and(|s| s < 0.7) && !music_playing {
                // 高频打字节奏跟拍微光点（严格在头顶紧贴处）
                let beat = ((self.t as f32) * 9.5).sin().abs();
                pet_card.circle(
                    36.0 + if toward_island { -body_r * 0.68 } else { body_r * 0.68 },
                    36.0 - body_r * 0.96 - beat * 2.0,
                    1.35,
                    Color32::from_rgba_unmultiplied(125, 211, 252, (110.0 + beat * 110.0) as u8),
                );
            }
            if self.t < self.pet_interact.charge_burst_until {
                let cp = ((self.t as f32) * 3.5) % 1.0;
                let ca = ((1.0 - cp) * 235.0) as u8;
                pet_card.text(
                    36.0,
                    36.0 - body_r * 1.05 - cp * 6.0,
                    "⚡",
                    10.0,
                    theme::W::Bold,
                    Color32::from_rgba_unmultiplied(74, 222, 128, ca),
                    paint::H::Center,
                );
            } else if self.oppo_done_ok == Some(false) {
                pet_card.text(
                    36.0 + if oppo_toward_r { body_r * 0.82 } else { -body_r * 0.82 },
                    36.0 - body_r * 0.92,
                    "?",
                    9.5,
                    theme::W::Bold,
                    Color32::from_rgb(251, 191, 36),
                    paint::H::Center,
                );
            }
            // 久坐提醒活力波纹 / 音乐播放律动音符（均严格画在 pet_card 内，零额外窗区）
            if sit_remind_now {
                let sp = ((self.t as f32) * 4.5).sin().abs();
                pet_card.text(
                    36.0 + if toward_island { -body_r * 0.78 } else { body_r * 0.78 },
                    36.0 - body_r * 0.92 - sp * 2.5,
                    "↗",
                    9.0,
                    theme::W::Bold,
                    Color32::from_rgba_unmultiplied(52, 211, 153, (175.0 + sp * 70.0) as u8),
                    paint::H::Center,
                );
            } else if music_playing {
                let np = ((self.t as f32) * 1.35) % 1.0;
                let na = ((np * std::f32::consts::PI).sin() * 225.0) as u8;
                let nx = 36.0 + if toward_island { -body_r * 0.85 } else { body_r * 0.85 } + (np * 6.0).sin() * 1.8;
                let ny = 36.0 - body_r * 0.72 - np * 7.5;
                pet_card.text(
                    nx,
                    ny,
                    if ((self.t as u64) % 2) == 0 { "♪" } else { "♫" },
                    9.2,
                    theme::W::Bold,
                    Color32::from_rgba_unmultiplied(125, 211, 252, na),
                    paint::H::Center,
                );
            }
            if self.pet_interact.daozai_drop_hovered {
                let pulse = ((self.t as f32) * 6.0).sin() * 0.5 + 0.5;
                pet_card.painter.circle_stroke(
                    pet_card.pos(36.0, 36.0),
                    (body_r + 5.0 + pulse * 2.0) * pet_card.s,
                    egui::Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(52, 211, 153, (175.0 + pulse * 75.0) as u8)),
                );
                pet_card.text(
                    36.0,
                    36.0 + body_r + 11.5,
                    "松手存中转站",
                    8.8,
                    theme::W::Bold,
                    Color32::from_rgb(110, 231, 183),
                    paint::H::Center,
                );
            }
            // 场景感知自动变身（Context-Aware 灵动岛）常驻轻量场景角标（编码态青色 </> / 阅读态薄荷 📖）
            if self.pet_interact.scene_mode != 0 {
                let (tag_txt, tag_bg, tag_fg) = if self.pet_interact.scene_mode == 1 {
                    ("</>", Color32::from_rgba_unmultiplied(14, 116, 144, (220.0 * alpha) as u8), Color32::from_rgb(207, 250, 254))
                } else {
                    ("读", Color32::from_rgba_unmultiplied(15, 118, 110, (220.0 * alpha) as u8), Color32::from_rgb(204, 251, 241))
                };
                let pulse_hi = if self.t < self.pet_interact.scene_badge_until { 1.0 } else { 0.78 };
                let bx_s = 36.0 + if cur_x < panel.center().x { -body_r * 0.92 } else { body_r * 0.92 };
                let by_s = 36.0 - body_r * 0.85;
                pet_card.fill(bx_s - 9.0, by_s - 5.5, 18.0, 11.0, 5.5, Color32::from_rgba_unmultiplied(tag_bg.r(), tag_bg.g(), tag_bg.b(), (tag_bg.a() as f32 * pulse_hi) as u8));
                pet_card.text(bx_s, by_s + 2.6, tag_txt, 7.2, theme::W::Bold, tag_fg, paint::H::Center);
            }
            // 今日陪伴时长累计（每满 60 秒写入一次今日战报统计，按自然日自动归零）
            self.pet_interact.daily_focus_accum_secs += self.dt.clamp(0.0, 0.25);
            if self.pet_interact.daily_focus_accum_secs >= 60.0 {
                self.pet_interact.daily_focus_accum_secs -= 60.0;
                let today_str = chrono::Local::now().format("%Y-%m-%d").to_string();
                crate::auralsle_ai_status::config::update(|c| {
                    if c.ai_daily_stats_date != today_str {
                        c.ai_daily_stats_date = today_str;
                        c.ai_daily_tasks_done = 0;
                        c.ai_daily_terminal_runs = 0;
                        c.mascot_daily_focus_mins = 1;
                    } else {
                        c.mascot_daily_focus_mins = c.mascot_daily_focus_mins.saturating_add(1);
                    }
                });
            }
        }
        // 岛上元素停驻互动微徽标（走到电量/天气/性能/AI/时钟旁时冒出轻巧互动符号）
        if island_roam_mode && !roam_walking && !cfg!(test) {
            if let Some(tgt) = roam_target_now {
                let (sym, scol) = match tgt {
                    crate::pet_interact::IslandRoamTarget::Battery => {
                        if _env.charging {
                            ("⚡", Color32::from_rgb(74, 222, 128))
                        } else if _env.battery.is_some_and(|b| b <= 20) {
                            ("!", Color32::from_rgb(248, 113, 113))
                        } else {
                            ("♥", Color32::from_rgb(244, 114, 182))
                        }
                    }
                    crate::pet_interact::IslandRoamTarget::Weather => match weather_outfit {
                        crate::pet_interact::WeatherOutfit::RainUmbrella => ("☂", Color32::from_rgb(96, 165, 250)),
                        crate::pet_interact::WeatherOutfit::SnowWinter | crate::pet_interact::WeatherOutfit::ColdCoat => ("❄", Color32::from_rgb(186, 230, 253)),
                        crate::pet_interact::WeatherOutfit::HotSun => ("☀", Color32::from_rgb(250, 204, 21)),
                        _ => ("☁", Color32::from_rgb(203, 213, 225)),
                    },
                    crate::pet_interact::IslandRoamTarget::Performance => ("✦", Color32::from_rgb(56, 189, 248)),
                    crate::pet_interact::IslandRoamTarget::Agent => ("···", Color32::from_rgb(251, 191, 36)),
                    crate::pet_interact::IslandRoamTarget::Music => ("♪", Color32::from_rgb(244, 114, 182)),
                    crate::pet_interact::IslandRoamTarget::Clock => ("•", Color32::from_rgb(226, 232, 240)),
                    _ => ("", Color32::TRANSPARENT),
                };
                if !sym.is_empty() {
                    let sy_off = 22.0 + (tf * 3.8).sin() * 1.8;
                    pet_card.centered_text(36.0 + body_r * 0.95, sy_off, sym, 8.8, theme::W::Bold, scol, paint::H::Left);
                }
            }
        }
        if dancing && u > 0.6 {
            let note_col = crate::auralsle_ai_status::plugins::active_accent_color();
            for (ni, (glyph, phase_off, side_off)) in [("♪", 0.0_f32, -16.0_f32), ("♫", 0.52_f32, 16.0_f32)].into_iter().enumerate() {
                let p = (tf * 0.85 + phase_off).fract();
                let na = ((p * 4.0).min(1.0) * (1.0 - p)).clamp(0.0, 1.0);
                if na > 0.04 {
                    let nx = 36.0 + side_off + (tf * 3.5 + ni as f32 * 2.1).sin() * 3.2;
                    let ny = 24.0 - p * 18.0;
                    let nc = paint::alpha(paint::mix(note_col, theme::WHITE, 0.35), na * 0.92);
                    pet_card.centered_text(nx, ny, glyph, 9.5, theme::W::Bold, nc, paint::H::Center);
                }
            }
        }

        // 处理延迟判定的双击（0.28s 内无第 3 次点击才打开岛仔小屋，避免与三击归位冲突）
        if self.pet_interact.take_ready_double_click(self.t) {
            self.pet_interact.menu_open = false;
            self.pet_interact.ai_buddy_wave_until = self.t + 2.4;
            self.pet.react(PetState::Happy);
            self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
            self.pet_interact.record_interaction(2);
            self.toggle_island_daozai_house(ui.ctx(), false);
        } else if self.pet_interact.pending_double_click_at.is_some() {
            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
        }

        // 点击岛外岛仔：三击缓慢走回原位 / 原地转圈彩蛋；双击延迟 280ms 切换岛仔小屋；单击互动
        if hit.clicked() {
            match self.pet_interact.register_click(self.t) {
                crate::pet_interact::PetClickOutcome::Triple => {
                    self.pet_interact.forced_sleep = false;
                    self.pet.react(PetState::Happy);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Heart);
                    self.pet_interact.record_interaction(3);
                    if self.pet_interact.dragged_pos.is_some() {
                        self.pet_interact.dragging = false;
                        self.pet_interact.returning_home = true;
                        self.pet_interact.show_bubble(
                            crate::locale::tx("好哒，我慢慢走回去啦~"),
                            crate::pet_interact::BubbleAction::None,
                            3.2,
                            self.t,
                        );
                    } else {
                        self.pet_interact.spin_until = self.t + 1.1;
                        self.pet_interact.show_bubble(
                            crate::locale::tx("转圈圈~ 今天也要元气满满！"),
                            crate::pet_interact::BubbleAction::None,
                            3.2,
                            self.t,
                        );
                    }
                }
                crate::pet_interact::PetClickOutcome::PendingDouble => {
                    self.pet.react(PetState::Happy);
                    self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                    let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                }
                crate::pet_interact::PetClickOutcome::Single => {
                    if self.pet_interact.mic_active_calm {
                        let muted = crate::audio_privacy::toggle_mic_mute();
                        let app_tag = crate::audio_privacy::active_mic_app()
                            .map(|a| format!("（{a}）"))
                            .unwrap_or_default();
                        let msg = if muted {
                            format!("{}{} 🔇", crate::locale::tx("麦克风已一键静音"), app_tag)
                        } else {
                            format!("{}{} 🎙️", crate::locale::tx("麦克风已恢复开启"), app_tag)
                        };
                        self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 3.2, self.t);
                    } else if self.health_pending[crate::extras::HealthReminder::Water as usize] {
                        self.health_pending[crate::extras::HealthReminder::Water as usize] = false;
                        self.pet.react(PetState::Satisfied);
                        self.pet_interact.record_interaction(2);
                        self.pet_interact.show_bubble(crate::locale::tx("干杯！喝水打卡完成~"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
                    } else if self.health_pending[crate::extras::HealthReminder::Sit as usize] {
                        self.health_pending[crate::extras::HealthReminder::Sit as usize] = false;
                        self.pet.react(PetState::Happy);
                        self.pet_interact.record_interaction(2);
                        self.pet_interact.show_bubble(crate::locale::tx("伸个懒腰，起身打卡完成~"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
                    } else {
                        self.pet_interact.forced_sleep = false;
                        self.pet.react(PetState::Happy);
                        self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                        self.pet_interact.record_interaction(2);
                        let custom_tip: Option<String> = match roam_target_now {
                            Some(crate::pet_interact::IslandRoamTarget::Battery) => {
                                let pct = _env.battery.map(|b| format!("{b}%")).unwrap_or_else(|| "满满".to_owned());
                                Some(if _env.charging {
                                    format!("正在充电中（{pct}），我帮你守着能量条~")
                                } else {
                                    format!("当前电量 {pct}，我帮你盯着呢~")
                                })
                            }
                            Some(crate::pet_interact::IslandRoamTarget::Weather) => {
                                let sn = self.weather.snapshot.as_ref();
                                Some(weather_outfit.bubble_tip(sn.map(|w| w.temp), sn.and_then(|w| w.condition.as_deref())))
                            }
                            Some(crate::pet_interact::IslandRoamTarget::Performance) => {
                                Some("网速与整机功率都很稳，我在旁边巡逻中~".to_owned())
                            }
                            Some(crate::pet_interact::IslandRoamTarget::Agent) => {
                                Some("AI 助手正在干活，我在旁边给它打气~".to_owned())
                            }
                            Some(crate::pet_interact::IslandRoamTarget::Clock) => {
                                Some("看看时间啦，劳逸结合喝口水吧~".to_owned())
                            }
                            _ => None,
                        };
                        let tip_txt = custom_tip.unwrap_or_else(|| crate::locale::tx(link.tap_bubble()).to_owned());
                        self.pet_interact.show_bubble(tip_txt, crate::pet_interact::BubbleAction::None, 3.6, self.t);
                    }
                }
            }
        }
        if hit.secondary_clicked() {
            self.pet_interact.cancel_pending_clicks();
            self.pet_interact.menu_open = !self.pet_interact.menu_open;
            self.pet_interact.menu_opened_at = self.t;
        }
        // 岛外岛仔右键快捷互动条（Mintu 日常互动 + 一键归位 + 岛仔小屋）
        if self.pet_interact.menu_open && (self.pet_interact.dragging || self.t - self.pet_interact.menu_opened_at > 15.0) {
            self.pet_interact.menu_open = false;
        }
        if self.pet_interact.menu_open && u > 0.55 {
            let sleep_lbl = if self.pet_interact.forced_sleep { "叫醒" } else { "哄睡" };
            let pong_lbl = if self.pet_interact.pong_active { "停球" } else { "弹球" };
            let items = [("饼干", 3u8), ("暖茶", 4u8), ("流星", 5u8), (pong_lbl, 8u8), ("夸夸", 0u8), (sleep_lbl, 1u8), ("出差", 9u8), ("归位", 6u8), ("小屋", 7u8)];
            let item_w = 34.0_f32;
            let gap = 3.0_f32;
            let total_w = items.len() as f32 * item_w + (items.len() - 1) as f32 * gap + 12.0;
            let mh = 24.0_f32;
            let mx0 = (cur_x - total_w * 0.5).clamp(pet_canvas.left() + 6.0, (pet_canvas.right() - total_w - 6.0).max(pet_canvas.left() + 6.0));
            let my0 = (cur_y + body_r + 8.0).min(win.bottom() - mh - 4.0);
            let m_rect = Rect::from_min_size(Pos2::new(mx0, my0), Vec2::new(total_w, mh));
            self.outside_pet_bubble_rect = Some(match self.outside_pet_bubble_rect {
                Some(r) => r.union(m_rect.expand(4.0)),
                None => m_rect.expand(4.0),
            });
            self.pet_bubble_glass_rects.push((m_rect, mh * 0.5));
            let (_, _, m_hover, m_text) = self.pet_menu_theme_colors();
            let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
            let m_painter = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
            if !self.glassy() {
                m_painter.rect_filled(m_rect.translate(Vec2::new(0.0, 1.5)).expand(0.8), mh * 0.5 + 0.8, Color32::from_black_alpha((32.0 * alpha) as u8));
            }
            self.paint_card_body_themed(&m_painter, m_rect, mh * 0.5, feather, alpha, win, true, false);
            let mut mcard = Card::new(ui, Pos2::new(mx0, my0), pet_canvas.expand(40.0)).faded(alpha);
            mcard.live = true;
            for (idx, (lbl, act)) in items.into_iter().enumerate() {
                let bx = 6.0 + idx as f32 * (item_w + gap);
                let br = mcard
                    .hit(bx, 3.0, item_w, mh - 6.0, ("outside-pet-menu", act))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, _) = mcard.hover_t(&br);
                if bh > 0.02 {
                    let hc = Color32::from_rgba_unmultiplied(m_hover.r(), m_hover.g(), m_hover.b(), (m_hover.a() as f32 * bh) as u8);
                    mcard.fill(bx, 3.0, item_w, mh - 6.0, 9.0, hc);
                }
                mcard.text(bx + item_w * 0.5, 15.2, &crate::locale::tx(lbl), 9.2, theme::W::Semibold, m_text, paint::H::Center);
                if br.clicked() {
                    self.pet_interact.menu_open = false;
                    match act {
                        3 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_cookie_until = self.t + 4.2;
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.0;
                            self.pet.react(PetState::Satisfied);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                            self.pet_interact.record_interaction(3);
                            self.pet_interact.show_bubble(crate::locale::tx("咔嚓咔嚓！巧克力饼干真香，分 AI 仔一半~"), crate::pet_interact::BubbleAction::None, 3.8, self.t);
                        }
                        4 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_tea_until = self.t + 5.5;
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.2;
                            self.pet.react(PetState::Satisfied);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.record_interaction(3);
                            self.pet_interact.show_bubble(crate::locale::tx("捧一杯热茶暖呼呼的~ 也请你歇一口气"), crate::pet_interact::BubbleAction::None, 4.0, self.t);
                        }
                        5 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_star_start = self.t;
                            self.pet_interact.mintu_star_until = self.t + 5.0;
                            self.pet.react(PetState::Happy);
                            self.pet_interact.show_bubble(crate::locale::tx("快看！有许愿流星划过，点一下接住它 ✨"), crate::pet_interact::BubbleAction::None, 3.6, self.t);
                        }
                        0 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet.react(PetState::Happy);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.record_interaction(3);
                            let reply = crate::pet_interact::PetInteractState::praise_reply(self.t);
                            self.pet_interact.show_bubble(crate::locale::tx(reply), crate::pet_interact::BubbleAction::None, 3.5, self.t);
                        }
                        1 => {
                            self.pet_interact.forced_sleep = !self.pet_interact.forced_sleep;
                            if self.pet_interact.forced_sleep {
                                self.pet_interact.show_bubble(crate::locale::tx("晚安，我先眯一会儿…"), crate::pet_interact::BubbleAction::None, 2.6, self.t);
                            } else {
                                self.pet.waking_until = self.t + 2.2;
                                self.pet_interact.show_bubble(crate::locale::tx("早呀，我醒啦~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                            }
                        }
                        6 => {
                            self.pet_interact.dragged_pos = None;
                            self.pet_interact.ai_buddy_dragged_pos = None;
                            self.pet_interact.ai_buddy_preferred_right = None;
                            crate::auralsle_ai_status::config::update(|c| {
                                c.mascot_offset_xy = None;
                                c.ai_buddy_offset_xy = None;
                            });
                            self.pet_interact.show_bubble(crate::locale::tx("双仔已一键回到默认工位~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                        }
                        7 => {
                            self.open_island_daozai_house(ui.ctx(), true);
                        }
                        8 => {
                            if self.pet_interact.pong_active {
                                let _ = self.pet_interact.stop_pong();
                            } else {
                                self.pet_interact.start_pong(cur_x + 28.0, cur_y - 10.0, self.t);
                            }
                        }
                        9 => {
                            self.pet_interact.pet_traveling_to_phone = true;
                            self.pet_interact.pet_travel_anim_t = self.t;
                        }
                        _ => {
                            self.pet_interact.forced_sleep = false;
                            self.pet.expressions.play(crate::pet_expressions::Expression::Smug);
                            self.pet_interact.record_interaction(1);
                            let fortune = crate::pet_interact::PetInteractState::draw_fortune(self.t);
                            self.pet_interact.show_bubble(crate::locale::tx(fortune), crate::pet_interact::BubbleAction::None, 4.5, self.t);
                        }
                    }
                }
            }
        }
        // Mintu 日常互动动画道具渲染：喂饼干（巧克力曲奇 + 金色碎屑）/ 递暖茶（热茶杯 + 袅袅蒸汽）/ 接流星（可点击划过流星）
        {
            let p_mintu = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
            if self.t < self.pet_interact.mintu_cookie_until {
                let rem = (self.pet_interact.mintu_cookie_until - self.t) as f32;
                let prog = (1.0 - rem / 4.2).clamp(0.0, 1.0);
                let munch = (tf * 11.0).sin().abs();
                let ck_x = cur_x + if cur_x >= panel.center().x { -13.0 } else { 13.0 };
                let ck_y = cur_y + 3.0 - munch * 2.2;
                let r_ck = (4.6 * (1.0 - prog * 0.45)).max(1.8);
                p_mintu.circle_filled(Pos2::new(ck_x, ck_y), r_ck, Color32::from_rgba_unmultiplied(217, 152, 78, (240.0 * alpha) as u8));
                p_mintu.circle_stroke(Pos2::new(ck_x, ck_y), r_ck, egui::Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(146, 86, 36, (220.0 * alpha) as u8)));
                // 巧克力豆与蹦跳饼干碎屑
                p_mintu.circle_filled(Pos2::new(ck_x - r_ck * 0.35, ck_y - r_ck * 0.2), 0.9, Color32::from_rgba_unmultiplied(78, 42, 22, (235.0 * alpha) as u8));
                p_mintu.circle_filled(Pos2::new(ck_x + r_ck * 0.3, ck_y + r_ck * 0.25), 0.85, Color32::from_rgba_unmultiplied(78, 42, 22, (235.0 * alpha) as u8));
                let crumb_a = ((1.0 - munch) * 210.0 * alpha) as u8;
                p_mintu.circle_filled(Pos2::new(ck_x - 3.5, ck_y - 5.0 - munch * 4.0), 1.1, Color32::from_rgba_unmultiplied(245, 188, 108, crumb_a));
                p_mintu.circle_filled(Pos2::new(ck_x + 4.0, ck_y - 4.0 - munch * 3.0), 0.9, Color32::from_rgba_unmultiplied(245, 188, 108, crumb_a));
            }
            if self.t < self.pet_interact.mintu_tea_until {
                let tx = cur_x + if cur_x >= panel.center().x { -15.0 } else { 15.0 };
                let ty = cur_y + 4.0;
                let cup = Rect::from_center_size(Pos2::new(tx, ty), Vec2::new(9.0, 7.2));
                p_mintu.rect_filled(cup, 2.2, Color32::from_rgba_unmultiplied(248, 244, 236, (235.0 * alpha) as u8));
                p_mintu.rect_filled(Rect::from_min_max(Pos2::new(cup.left() + 1.0, cup.top() + 1.0), Pos2::new(cup.right() - 1.0, cup.top() + 3.0)), 1.0, Color32::from_rgba_unmultiplied(134, 197, 126, (230.0 * alpha) as u8));
                p_mintu.circle_stroke(Pos2::new(cup.right() + 1.2, ty), 2.1, egui::Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(235, 228, 214, (220.0 * alpha) as u8)));
                // 两缕袅袅上升的热茶蒸汽
                for si in 0..2 {
                    let phase = (tf * 1.4 + si as f32 * 0.5) % 1.0;
                    let sx = tx - 1.8 + si as f32 * 3.6 + (phase * 6.28).sin() * 1.4;
                    let sy = cup.top() - 2.0 - phase * 9.0;
                    let sa = (((phase * std::f32::consts::PI).sin()) * 175.0 * alpha) as u8;
                    p_mintu.circle_filled(Pos2::new(sx, sy), 1.3 + phase * 0.8, Color32::from_rgba_unmultiplied(255, 255, 255, sa));
                }
            }

            // #M14 Claude × Ollama 昼夜节律与连续专注 45 分钟主动递咖啡/牛奶关怀
            if self.pet_interact.session_start_t <= 0.0 {
                self.pet_interact.session_start_t = self.t;
            }
            if cfg.mascot_focus_care_enabled && !self.is_dnd_active() && !_env.fullscreen_hidden {
                if _env.idle_seconds.is_some_and(|s| s > 300.0) {
                    self.pet_interact.focus_coding_secs = 0.0;
                } else {
                    self.pet_interact.focus_coding_secs += (self.dt.clamp(0.0, 0.25)) as f32;
                }
                if self.pet_interact.focus_coding_secs >= 2700.0
                    && cfg.mascot_bubble_enabled
                    && self.pet_interact.bubble.is_none()
                {
                    self.pet_interact.focus_coding_secs = 0.0;
                    self.pet_interact.last_care_nudge_t = self.t;
                    self.pet_interact.ai_coffee_supply_until = self.t + 6.5;
                    self.pet_interact.show_bubble(
                        crate::locale::tx("连续专注 45 分钟啦，Ollama 递来热咖啡，歇 2 分钟吧 ☕"),
                        crate::pet_interact::BubbleAction::None,
                        5.0,
                        self.t,
                    );
                }
            }
            if cfg.mascot_bubble_enabled
                && !self.is_dnd_active()
                && !_env.fullscreen_hidden
                && self.pet_interact.bubble.is_none()
                && (self.t - self.pet_interact.last_care_nudge_t) > 1200.0
            {
                let hour = chrono::Timelike::hour(&chrono::Local::now());
                if hour < 5 && (self.t - self.pet_interact.session_start_t) > 180.0 {
                    self.pet_interact.last_care_nudge_t = self.t;
                    self.pet_interact.mintu_tea_until = self.t + 5.5;
                    self.pet_interact.show_bubble(
                        crate::locale::tx("夜深啦，岛仔给你端杯热牛奶，早点休息哦~"),
                        crate::pet_interact::BubbleAction::None,
                        4.5,
                        self.t,
                    );
                } else if !cfg.mascot_focus_care_enabled && (self.t - self.pet_interact.session_start_t) > 3300.0 {
                    self.pet_interact.last_care_nudge_t = self.t;
                    self.pet_interact.session_start_t = self.t;
                    self.pet_interact.mintu_tea_until = self.t + 5.5;
                    self.pet_interact.show_bubble(
                        crate::locale::tx("连续专注快 1 小时啦，站起来伸个懒腰喝口暖茶吧~"),
                        crate::pet_interact::BubbleAction::None,
                        4.5,
                        self.t,
                    );
                }
            }
            // 偶发或手动触发的「接流星」彩蛋
            if self.t < self.pet_interact.mintu_star_until {
                let dur = (self.pet_interact.mintu_star_until - self.pet_interact.mintu_star_start).max(1.0);
                let sp = ((self.t - self.pet_interact.mintu_star_start) / dur).clamp(0.0, 1.0) as f32;
                let sx = lerp(pet_canvas.left() + 26.0, pet_canvas.right() - 26.0, sp);
                let sy = (win.top() + 12.0 + (sp * std::f32::consts::PI).sin() * 20.0).min(win.bottom() - 16.0);
                let star_pos = Pos2::new(sx, sy);
                // 渐细金色流星尾迹 + 十字星芒璀璨星核
                let m_dir = Vec2::new(-18.0, -5.5);
                for seg in 0..4 {
                    let t0 = seg as f32 / 4.0;
                    let t1 = (seg + 1) as f32 / 4.0;
                    let sa = (((1.0 - t0).powf(1.6) * 165.0) * alpha) as u8;
                    let sw = 1.8 - t0 * 1.15;
                    p_mintu.line_segment(
                        [Pos2::new(sx + m_dir.x * t0, sy + m_dir.y * t0), Pos2::new(sx + m_dir.x * t1, sy + m_dir.y * t1)],
                        egui::Stroke::new(sw, Color32::from_rgba_unmultiplied(253, 224, 71, sa)),
                    );
                }
                p_mintu.circle_filled(star_pos, 6.0, Color32::from_rgba_unmultiplied(253, 224, 71, (60.0 * alpha) as u8));
                let m_ray = Color32::from_rgba_unmultiplied(255, 251, 235, (220.0 * alpha) as u8);
                p_mintu.line_segment([Pos2::new(sx - 4.8, sy), Pos2::new(sx + 4.8, sy)], egui::Stroke::new(1.0_f32, m_ray));
                p_mintu.line_segment([Pos2::new(sx, sy - 4.8), Pos2::new(sx, sy + 4.8)], egui::Stroke::new(1.0_f32, m_ray));
                p_mintu.circle_filled(star_pos, 2.2, Color32::from_rgba_unmultiplied(255, 253, 235, (248.0 * alpha) as u8));
                let star_rect = Rect::from_center_size(star_pos, Vec2::new(26.0, 26.0));
                self.outside_pet_bubble_rect = Some(match self.outside_pet_bubble_rect {
                    Some(r) => r.union(star_rect),
                    None => star_rect,
                });
                let mut scard = Card::new(ui, star_rect.min, pet_canvas.expand(40.0));
                scard.live = true;
                let shit = scard.hit(0.0, 0.0, 26.0, 26.0, "mintu-falling-star").on_hover_cursor(egui::CursorIcon::PointingHand);
                if shit.clicked() || (star_pos.distance(Pos2::new(cur_x, cur_y)) < 22.0) {
                    self.pet_interact.mintu_star_until = 0.0;
                    self.pet_interact.ai_buddy_celebrate_until = self.t + 2.8;
                    self.pet.react(PetState::Happy);
                    self.pet_interact.record_interaction(3);
                    self.pet_interact.show_bubble(
                        crate::locale::tx("接住一颗许愿流星！✨"),
                        crate::pet_interact::BubbleAction::None,
                        3.5,
                        self.t,
                    );
                }
            }
        }
        } // end if !daozai_traveling_hide
        } // end if !main_in_floating_vp

        // 独立 AI 仔 × 岛仔互动系统（参考 PlayPets / Shimeji2 / VSCode-Pets / Pixel-Pet）：
        // 1) 硬防重叠：主岛仔与 AI 仔同高同侧时自动切到异侧或拉开 >= 38px 安全间距，彻底杜绝重叠；
        // 2) 开工打气：AI 工具启动瞬间，岛仔欢呼递咖啡、AI 仔点头开工；
        // 3) 审批联动：AI 等待审批/提问时，AI 仔高亮晃动，岛仔同步注目提醒；
        // 4) 完工撒花：AI 任务完成时双方同步跃起 + 金蓝星花粒子击掌庆祝；
        // 5) 空闲跨岛小剧场：双方空闲时支持跨岛抛接发光星尘球（双侧眼神追球）+ 同步挥手冒爱心。
        self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
        if cfg.ai_work_display_mode != 0 && !cfg!(test) && alpha > 0.25 {
            use crate::auralsle_ai_status::{
                ai_buddy_extras,
                aora_face::{self, ActiveAiBuddyEntry, BodyShape, ClawdMood},
            };
            let main_shape = aora_face::effective_body_shape(&cfg);
            let mut entries = aora_face::active_ai_buddy_entries(&cfg);
            let ai_working_now = entries.iter().any(|e| e.is_working);
            let ai_alert_now = entries.iter().any(|e| matches!(e.mood, ClawdMood::Alert));
            let ai_error_now = entries.iter().any(|e| matches!(e.action, aora_face::AiWorkActionKind::Error));
            let ai_terminal_now = entries.iter().any(|e| matches!(e.action, aora_face::AiWorkActionKind::Terminal));
            let ai_done_now = !entries.is_empty() && entries.iter().any(|e| matches!(e.mood, ClawdMood::Happy) && !e.is_working);

            // 记录终端执行次数（用于今日并肩战报）
            if ai_terminal_now && !self.pet_interact.ai_last_terminal_counted {
                self.pet_interact.ai_last_terminal_counted = true;
                let today_str = chrono::Local::now().format("%Y-%m-%d").to_string();
                crate::auralsle_ai_status::config::update(|c| {
                    if c.ai_daily_stats_date != today_str {
                        c.ai_daily_stats_date = today_str;
                        c.ai_daily_tasks_done = 0;
                        c.ai_daily_terminal_runs = 1;
                        c.mascot_daily_focus_mins = 0;
                    } else {
                        c.ai_daily_terminal_runs = c.ai_daily_terminal_runs.saturating_add(1);
                    }
                });
            } else if !ai_terminal_now {
                self.pet_interact.ai_last_terminal_counted = false;
            }

            // AI 仔工作期间：岛仔每 24 秒轮流亲自走过去加油 / 递矿泉水 / 拿毛巾擦汗 / 端冰美式续命
            if ai_working_now {
                if self.pet_interact.ai_work_streak_start_t <= 0.0 {
                    self.pet_interact.ai_work_streak_start_t = self.t;
                }
                let streak_secs = self.t - self.pet_interact.ai_work_streak_start_t;
                if streak_secs >= 10.0
                    && self.t >= self.pet_interact.care_until
                    && (self.t - self.pet_interact.ai_last_coffee_supply_t) >= 24.0
                {
                    self.pet_interact.ai_last_coffee_supply_t = self.t;
                    let next_kind = (self.pet_interact.care_cycle_idx % 4) + 1;
                    self.pet_interact.care_cycle_idx = self.pet_interact.care_cycle_idx.wrapping_add(1);
                    self.pet_interact.care_kind = next_kind;
                    self.pet_interact.care_start_t = self.t;
                    self.pet_interact.care_until = self.t + 6.4;
                    if next_kind == 1 {
                        self.pet_interact.ai_coffee_supply_until = self.t + 6.4;
                    }
                    self.pet.react(PetState::Happy);
                    if cfg.mascot_bubble_enabled && self.pet_interact.bubble.is_none() {
                        let msg = match next_kind {
                            1 => crate::locale::tx("岛仔端着冰美式走过来啦，喝一口提提神 ☕"),
                            2 => crate::locale::tx("忙活这么久，岛仔给你递瓶冰水补补水 💧"),
                            3 => crate::locale::tx("辛苦啦~ 岛仔拿小毛巾过来帮你擦擦汗"),
                            _ => crate::locale::tx("加油加油！岛仔在旁边为你挥彩球打气 ✨"),
                        };
                        self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 3.6, self.t);
                    }
                }
            } else {
                self.pet_interact.ai_work_streak_start_t = 0.0;
                if self.t >= self.pet_interact.care_until {
                    self.pet_interact.care_kind = 0;
                }
            }

            // 报错拍拍肩安慰：触发 Error 时清零零报错连胜，岛仔递出安慰波纹与暖心气泡
            if ai_error_now && !self.pet_interact.ai_buddy_was_error {
                self.pet_interact.ai_comfort_until = self.t + 4.8;
                self.pet.react(PetState::Satisfied);

                if cfg.mascot_bubble_enabled {
                    self.pet_interact.show_bubble(
                        crate::locale::tx("报错别慌~ 岛仔过来拍拍肩，咱们一起修好它！"),
                        crate::pet_interact::BubbleAction::None,
                        4.2,
                        self.t,
                    );
                }
            }
            self.pet_interact.ai_buddy_was_error = ai_error_now;

            // 状态沿边触发：开工打气 / 完工撒花庆祝 + 战报累计 + 连续 3 次零报错解锁「金牌打工人小皇冠」
            if ai_working_now && !self.pet_interact.ai_buddy_was_working {
                self.pet_interact.ai_buddy_cheer_until = self.t + 3.2;
                self.pet.react(PetState::Happy);
                if cfg.mascot_bubble_enabled && self.pet_interact.bubble.is_none() {
                    if let Some(first) = entries.first() {
                        self.pet_interact.show_bubble(
                            format!("{} 开工啦！岛仔在旁边给你加油~", first.tool_name),
                            crate::pet_interact::BubbleAction::None,
                            3.2,
                            self.t,
                        );
                    }
                }
            } else if (!ai_working_now && self.pet_interact.ai_buddy_was_working) || (ai_done_now && !self.pet_interact.ai_buddy_was_done) {
                if self.t > self.pet_interact.ai_buddy_celebrate_until {
                    self.pet_interact.ai_buddy_celebrate_until = self.t + 3.2;
                    self.pet_interact.ai_last_done_t = self.t;
                    self.pet.react(PetState::Satisfied);
                    let today_str = chrono::Local::now().format("%Y-%m-%d").to_string();
                    crate::auralsle_ai_status::config::update(|c| {
                        if c.ai_daily_stats_date != today_str {
                            c.ai_daily_stats_date = today_str;
                            c.ai_daily_tasks_done = 1;
                            c.ai_daily_terminal_runs = 0;
                            c.mascot_daily_focus_mins = 0;
                        } else {
                            c.ai_daily_tasks_done = c.ai_daily_tasks_done.saturating_add(1);
                        }
                    });
                    if cfg.mascot_bubble_enabled && self.pet_interact.bubble.is_none() {
                        let tname = entries.first().map(|e| e.tool_name.as_str()).unwrap_or("AI 仔");
                        self.pet_interact.show_bubble(
                            format!("{} 任务完成！和岛仔击掌撒花庆祝~", tname),
                            crate::pet_interact::BubbleAction::None,
                            3.4,
                            self.t,
                        );
                    }
                }
            }
            self.pet_interact.ai_buddy_was_working = ai_working_now;
            self.pet_interact.ai_buddy_was_done = ai_done_now;

            if !cfg.mascot_multi_ai_squad_enabled && entries.len() > 1 {
                entries.truncate(1);
            }
            if entries.is_empty() && cfg.mascot_dual_ai_buddy_enabled {
                let custom_idx = cfg.mascot_idle_ai_buddy_shape as usize;
                let fallback_shape = if (72..BodyShape::COUNT).contains(&custom_idx) {
                    BodyShape(custom_idx)
                } else if main_shape == BodyShape::Clawd {
                    BodyShape::Ollama
                } else {
                    BodyShape::Clawd
                };
                let custom_name = cfg.mascot_idle_ai_buddy_name.trim();
                let tool_name = if custom_name.is_empty() {
                    fallback_shape.label_zh().to_owned()
                } else {
                    custom_name.to_owned()
                };
                let custom_status = cfg.mascot_idle_ai_buddy_status.trim();
                let step_text = if custom_status.is_empty() {
                    "工位待命中".to_owned()
                } else {
                    custom_status.to_owned()
                };
                entries.push(ActiveAiBuddyEntry {
                    shape: fallback_shape,
                    tool_name,
                    mood: ClawdMood::Idle,
                    is_working: false,
                    action: aora_face::AiWorkActionKind::Idle,
                    step_text,
                    elapsed_secs: 0,
                    harness: String::new(),
                    pid: None,
                    project: String::new(),
                    cwd: None,
                });
            }
            if entries.len() > 4 {
                entries.truncate(4);
            }
            // AI 仔入场 / 退场沿边触发 + 岛仔同步迎接/告别表情
            let cur_ai_count = entries.len();
            if cur_ai_count > 0 && self.pet_interact.ai_buddy_prev_count == 0 {
                self.pet_interact.ai_buddy_enter_t = self.t;
                self.pet_interact.ai_buddy_wave_until = self.t + 2.2;
                self.pet.react(PetState::Happy);
                if cfg.mascot_bubble_enabled && self.pet_interact.bubble.is_none() {
                    self.pet_interact.show_bubble(
                        crate::locale::tx("AI 搭档闪亮登场！岛仔挥手欢迎~ ✨"),
                        crate::pet_interact::BubbleAction::None,
                        3.0,
                        self.t,
                    );
                }
            } else if cur_ai_count == 0 && self.pet_interact.ai_buddy_prev_count > 0 {
                self.pet_interact.ai_buddy_exit_t = self.t;
                self.pet_interact.ai_buddy_wave_until = self.t + 2.0;
                self.pet.react(PetState::Satisfied);
                if cfg.mascot_bubble_enabled && self.pet_interact.bubble.is_none() {
                    self.pet_interact.show_bubble(
                        crate::locale::tx("AI 搭档下班啦，岛仔挥手道别~ 👋"),
                        crate::pet_interact::BubbleAction::None,
                        2.8,
                        self.t,
                    );
                }
            }
            self.pet_interact.ai_buddy_prev_count = cur_ai_count;

            // AI 仔退场 0.85 秒挥手淡出残影动画
            if entries.is_empty() {
                self.pet_interact.ai_buddy_peer_pos = [None; 4];
            }
            if entries.is_empty() && self.pet_interact.ai_buddy_exit_t > 0.0 && (self.t - self.pet_interact.ai_buddy_exit_t) < 0.85 {
                if let Some(last_p) = self.pet_interact.ai_buddy_last_pos {
                    let ep = ((self.t - self.pet_interact.ai_buddy_exit_t) / 0.85) as f32;
                    let ea = (1.0 - ep).clamp(0.0, 1.0) * alpha;
                    let ex = last_p[0];
                    let ey = (last_p[1] - ep * 12.0).max(win.top() + 26.0);
                    let exit_r = (body_r * 0.88 * (1.0 - ep * 0.25)).clamp(7.0, 14.5);
                    let exit_card = Card::new(ui, Pos2::new(ex - 32.0, ey - 32.0), pet_canvas.expand(40.0)).faded(ea);
                    let exit_shape = if main_shape == BodyShape::Clawd { BodyShape::Ollama } else { BodyShape::Clawd };
                    let exit_col = ai_buddy_extras::resolve_ai_buddy_color_for_cfg(exit_shape, cfg.ai_buddy_color_idx);
                    aora_face::draw_ai_agent_mascot(&exit_card, 32.0, 32.0, exit_r, exit_shape, ClawdMood::Petted, tf, [0.0, -0.3], exit_col, None, true);
                    exit_card.text(32.0, 14.0 - ep * 5.0, "👋", 10.5, theme::W::Bold, Color32::from_rgba_unmultiplied(255, 255, 255, (230.0 * ea) as u8), paint::H::Center);
                }
            }

            if !entries.is_empty() {
                let celebrating = self.t < self.pet_interact.ai_buddy_celebrate_until;
                let cheering = self.t < self.pet_interact.ai_buddy_cheer_until;
                let waving_back = self.t < self.pet_interact.ai_buddy_wave_until;

                // 智能场景自适应站位：
                // 1) 与岛仔共用统一水平基线 daozai_row_y（绝不下沉掉队），用户手动拖拽/右键换侧后锁定偏好；
                // 2) 通过 resolve_ai_buddy_side 带 1.8s 冷却与主岛仔已落位才跟随的滞回防抖，彻底消除左右闪现；
                // 3) 跨主岛换侧全程由 step_ai_buddy_anchor 连续小碎步/平滑滑出，绝不 1 帧瞬移；
                // 4) 若同侧被通知球/副岛挤占，保持同一水平高度移向空余一侧。
                let ai_canvas = pet_canvas;
                let ai_left_bound = pet_left_bound;
                let ai_right_bound = pet_right_bound;
                let right_space = (ai_canvas.right() - 22.0) - (panel.right() + 22.0);
                let left_space = (panel.left() - 22.0) - (ai_canvas.left() + 22.0);
                let main_is_right = cur_x >= panel.center().x;

                let mut right_obs_all: Vec<Rect> = Vec::with_capacity(10);
                for r in [notice_rect, satellite_rect, self.oppo_orb_rect, right_pill, right_course, outside_badge].into_iter().flatten() {
                    right_obs_all.push(r);
                }
                if let Some(br) = outside_badge {
                    right_obs_all.extend(self.outside_badge_body_rects(br));
                }
                let lyric_time_tc = self.lyric_time_capsule_with_t(ui.ctx(), win, panel, 0.0).1;
                let compute_side_x = |on_right: bool| -> (f32, bool) {
                    if on_right {
                        let mut rx = panel.right() + 28.0;
                        for r in &right_obs_all {
                            if rx < r.right() + 26.0 && rx > r.left() - 26.0 {
                                rx = rx.max(r.right() + 26.0);
                            }
                        }
                        let fits = rx <= ai_right_bound;
                        (rx.min(ai_right_bound), fits)
                    } else {
                        let mut lx = panel.left() - 28.0;
                        for r in [left_pill, left_course].into_iter().flatten() {
                            if lx > r.left() - 26.0 && lx < r.right() + 26.0 {
                                lx = lx.min(r.left() - 26.0);
                            }
                        }
                        if let Some((tc_r, _, _)) = lyric_time_tc {
                            if lx > tc_r.left() - 26.0 && lx < tc_r.right() + 26.0 {
                                lx = lx.min(tc_r.left() - 26.0);
                            }
                        }
                        let fits = lx >= ai_left_bound;
                        (lx.max(ai_left_bound), fits)
                    }
                };

                let (_, right_fits) = compute_side_x(true);
                let (_, left_fits) = compute_side_x(false);
                let main_free = self.pet_interact.dragging || self.pet_interact.dragged_pos.is_some();
                let daozai_committed_right = if main_free || (final_target.x - panel.center().x).abs() < 12.0 {
                    None
                } else {
                    Some(final_target.x >= panel.center().x)
                };
                let daozai_settled_on_committed = !main_free && daozai_committed_right.is_some_and(|r| {
                    (cur_x - panel.center().x) * (if r { 1.0 } else { -1.0 }) >= 14.0
                        && (final_target.x - cur_x).abs() <= 22.0
                });
                let committed_pair_space_ok = match daozai_committed_right {
                    Some(true) => right_space >= 86.0 && right_fits,
                    Some(false) => left_space >= 86.0 && left_fits,
                    None => false,
                };
                let care_visiting_now = !main_free && ((self.t < self.pet_interact.care_until && self.pet_interact.care_kind != 0)
                    || self.t < self.pet_interact.ai_comfort_until
                    || idle_gather_seg.is_some());
                let prev_is_r = self.pet_interact.ai_buddy_side_right.unwrap_or(true);
                let prev_fits = if prev_is_r { right_fits } else { left_fits };
                let alt_fits = if prev_is_r { left_fits } else { right_fits };
                let (mut desired_right, switched) = crate::pet_interact::resolve_ai_buddy_side(
                    self.pet_interact.ai_buddy_side_right,
                    self.pet_interact.ai_buddy_preferred_right,
                    daozai_committed_right,
                    daozai_settled_on_committed,
                    care_visiting_now,
                    prev_fits,
                    alt_fits,
                    right_fits,
                    left_fits,
                    committed_pair_space_ok,
                    right_space,
                    left_space,
                    self.t,
                    self.pet_interact.ai_buddy_side_switched_at,
                );
                if switched {
                    self.pet_interact.ai_buddy_side_switched_at = self.t;
                }

                // AI 仔未手动固定位置时锚定岛屿默认水平基线 island_row_y，拖动岛仔时不跟随移动
                let mut station_y = if let Some(adp) = self.pet_interact.ai_buddy_dragged_pos {
                    adp[1].clamp(min_pet_y, win.bottom() - 22.0)
                } else {
                    island_row_y
                };
                let (cand_x, cand_fits) = compute_side_x(desired_right);
                let mut station_x = if let Some(adp) = self.pet_interact.ai_buddy_dragged_pos {
                    adp[0].clamp(ai_left_bound, ai_right_bound)
                } else if care_visiting_now {
                    let prev_x = self.pet_interact.ai_buddy_pos.map_or(cand_x, |p| p[0]);
                    if prev_x > panel.left() - 22.0 && prev_x < panel.right() + 22.0 {
                        cand_x
                    } else {
                        prev_x.clamp(ai_left_bound, ai_right_bound)
                    }
                } else if cand_fits {
                    cand_x
                } else {
                    let (alt_x, alt_side_fits) = compute_side_x(!desired_right);
                    if alt_side_fits {
                        desired_right = !desired_right;
                        self.pet_interact.ai_buddy_side_switched_at = self.t;
                        alt_x
                    } else {
                        cand_x
                    }
                };
                // AI 仔实时横向避让悬浮球（微信/喝水/久坐等），保持与岛仔同一水平线绝不向下掉队
                if !self.pet_interact.ai_buddy_dragging {
                    for obs in &right_obs_all {
                        if station_x >= obs.left() - 22.0
                            && station_x <= obs.right() + 22.0
                            && station_y >= obs.top() - 20.0
                            && station_y <= obs.bottom() + 20.0
                        {
                            let pr = obs.right() + 28.0;
                            let pl = obs.left() - 28.0;
                            if pr <= ai_right_bound {
                                station_x = pr;
                            } else if pl >= ai_left_bound && !(pl >= panel.left() - 18.0 && pl <= panel.right() + 18.0) {
                                station_x = pl;
                            } else if self.pet_interact.ai_buddy_dragged_pos.is_some() {
                                station_y = (obs.bottom() + 28.0).min(win.bottom() - 22.0);
                            }
                        }
                    }
                }

                // 同侧防重叠：AI 仔未手动固定位置时，稳定保留在当前同侧外侧/近侧稳定空位，绝不跨越岛仔来回 80px 闪现
                let allow_cuddle = self.pet_interact.ai_buddy_dragged_pos.is_some() && entries.len() <= 1;
                if !care_visiting_now
                    && !self.pet_interact.ai_buddy_dragging
                    && !allow_cuddle
                    && desired_right == main_is_right
                    && (station_y - cur_y).abs() < 34.0
                {
                    let prev_ai_x = self.pet_interact.ai_buddy_pos.map_or(station_x, |p| p[0]);
                    let hits_orb = |x: f32| right_obs_all.iter().any(|r| x >= r.left() - 22.0 && x <= r.right() + 22.0);
                    let hits_panel = |x: f32| x >= panel.left() - 20.0 && x <= panel.right() + 20.0;
                    let slot_ok = |x: f32| !hits_orb(x) && !hits_panel(x) && x >= ai_left_bound && x <= ai_right_bound;
                    let pair_gap = 42.0 * self.guide_scale_smooth.max(1.0);
                    let outer_x = if desired_right {
                        (cur_x + pair_gap).max(station_x)
                    } else {
                        (cur_x - pair_gap).min(station_x)
                    };
                    let inner_x = if desired_right {
                        (cur_x - pair_gap).min(station_x)
                    } else {
                        (cur_x + pair_gap).max(station_x)
                    };
                    // 只要目标位与岛仔距离不足 pair_gap，或 AI 仔当前就在外侧（带 12px 滞回防抖），就稳定锁在外侧避免跨越闪现
                    let prev_is_outer = if desired_right { prev_ai_x >= cur_x } else { prev_ai_x <= cur_x };
                    let need_sep = (station_x - cur_x).abs() < pair_gap
                        || (prev_is_outer && (station_x - cur_x).abs() < pair_gap + 12.0);
                    if need_sep {
                        let outer_valid = slot_ok(outer_x);
                        let inner_valid = slot_ok(inner_x);
                        if outer_valid && inner_valid {
                            station_x = if prev_is_outer || (prev_ai_x - outer_x).abs() <= (prev_ai_x - inner_x).abs() + 16.0 {
                                outer_x
                            } else {
                                inner_x
                            };
                        } else if outer_valid {
                            station_x = outer_x;
                        } else if inner_valid {
                            station_x = inner_x;
                        } else {
                            station_x = if desired_right {
                                ai_right_bound.max(panel.right() + 26.0)
                            } else {
                                ai_left_bound.min(panel.left() - 26.0)
                            };
                        }
                    }
                }
                self.pet_interact.ai_buddy_side_right = Some(desired_right);

                // 丰富双仔闲置互动剧场（借鉴 vscode-pets / Shimeji / PlayPets 经典桌宠互动，84 秒 6 幕轮演）：
                // 幕 0 (6..13s)：跨岛抛接发光星尘球  | 幕 1 (20..27s)：走近击掌贴贴冒双份爱心
                // 幕 2 (34..41s)：石头剪刀布猜拳对决  | 幕 3 (48..55s)：下午茶双杯碰杯冒热气
                // 幕 4 (62..69s)：同步伸懒腰打哈欠    | 幕 5 (76..83s)：共同仰望流星许愿
                let cycle = (self.t % 84.0) as f32;
                let idle_play_ok = !ai_working_now
                    && !celebrating
                    && !cheering
                    && !music_playing
                    && self.pet_interact.scene_mode != 2
                    && !self.pet_interact.dragging
                    && self.notice.is_none()
                    && !self.open
                    && !quiet_override
                    && cfg.mascot_interact_dual_enabled;
                let tossing_ball = idle_play_ok && cycle >= 6.0 && cycle < 13.0;
                let greeting_wave = idle_play_ok && cycle >= 20.0 && cycle < 27.0;
                let rps_game = idle_play_ok && cycle >= 34.0 && cycle < 41.0;
                let tea_clink = idle_play_ok && cycle >= 48.0 && cycle < 55.0;
                let sync_stretch = idle_play_ok && cycle >= 62.0 && cycle < 69.0;
                let wish_meteor = idle_play_ok && cycle >= 76.0 && cycle < 83.0;

                // 击掌/猜拳/碰杯/伸懒腰/看流星期间由主岛仔主动走近 AI 仔并肩互动，AI 仔保持平稳不抽动

                let dt_ai = ui.ctx().input(|i| i.stable_dt).clamp(0.004, 0.05);
                let auto_pos = self.pet_interact.ai_buddy_dragged_pos.is_none()
                    && !self.pet_interact.ai_buddy_dragging;
                let (anchor, ai_walking_across) = crate::pet_interact::step_ai_buddy_anchor(
                    self.pet_interact.ai_buddy_pos,
                    station_x,
                    station_y,
                    panel.left(),
                    panel.right(),
                    auto_pos,
                    dt_ai,
                    auto_pos,
                );
                let ai_mid_glide = auto_pos
                    && anchor[0] > panel.left() - 22.0
                    && anchor[0] < panel.right() + 22.0;
                if ai_walking_across || ai_mid_glide {
                    ui.ctx().request_repaint();
                } else if self.pet_interact.ai_buddy_returning_home {
                    self.pet_interact.ai_buddy_returning_home = false;
                }
                self.pet_interact.ai_buddy_pos = Some(anchor);
                for slot in self.pet_interact.ai_buddy_peer_pos.iter_mut().skip(entries.len()) {
                    *slot = None;
                }

                self.pet_interact.ai_buddy_last_pos = Some(anchor);
                let buddies_dist = Pos2::new(cur_x, cur_y).distance(Pos2::new(anchor[0], anchor[1]));
                let cuddle_mode = buddies_dist < 36.0
                    && !ai_working_now
                    && !celebrating
                    && !self.pet_interact.dragging
                    && !self.pet_interact.ai_buddy_dragging
                    && !self.open;
                let paper_plane_mode = buddies_dist > 140.0
                    && idle_play_ok
                    && cycle >= 14.0
                    && cycle < 19.0;
                // 跨岛抛接星尘球轨迹（抛物线高弧越过胶囊上方）
                let star_ball: Option<Pos2> = if tossing_ball {
                    let t_ball = ((cycle - 6.0) / 7.0).clamp(0.0, 1.0);
                    let ping = if t_ball < 0.5 { t_ball * 2.0 } else { (1.0 - t_ball) * 2.0 };
                    let bx = lerp(cur_x, anchor[0], ping);
                    let span = (anchor[0] - cur_x).abs();
                    let arc_h = (16.0 + span * 0.08).clamp(16.0, 34.0);
                    let by = (lerp(cur_y, anchor[1], ping) - 10.0 - (ping * std::f32::consts::PI).sin() * arc_h)
                        .max(win.top() + 5.0);
                    Some(Pos2::new(bx, by))
                } else {
                    None
                };

                let buddy_r = body_r;
                let sep_mul = self.guide_scale_smooth.max(1.0);
                let step = 42.0_f32 * sep_mul;
                let min_pet_sep = 44.0_f32 * sep_mul;
                let peer_sep = 36.0_f32 * sep_mul;
                let outward_dir = if desired_right { 1.0_f32 } else { -1.0_f32 };
                let total_ai = entries.len();
                let (alt_anchor_x, _) = compute_side_x(!desired_right);
                let alt_dir = -outward_dir;
                let mut placed_ai: Vec<(f32, f32)> = Vec::with_capacity(total_ai);

                for (k, entry) in entries.iter().enumerate() {
                    // 全部 AI 仔始终与主岛仔保持同一水平基线（本侧横向放不下时只水平分流到另一侧同排）
                    let mut bx = anchor[0] + outward_dir * (k as f32) * step;
                    let mut by = anchor[1];
                    let skip_pet_avoid = k == 0;

                    // 1) 同侧先避让岛仔（利用完整扩展画布宽度，轻松容纳多只仔同侧一字水平排开）
                    if !skip_pet_avoid && (bx - cur_x).abs() < min_pet_sep && (by - cur_y).abs() < 34.0 {
                        let jump_x = cur_x + outward_dir * min_pet_sep;
                        if jump_x >= ai_left_bound && jump_x <= ai_right_bound {
                            bx = jump_x;
                        } else {
                            let mut ox = alt_anchor_x;
                            for _ in 0..4 {
                                let o_peer = placed_ai.iter().any(|&(px, py)| (ox - px).abs() < 36.0 && (by - py).abs() < 34.0);
                                let o_pet = (ox - cur_x).abs() < min_pet_sep && (by - cur_y).abs() < 34.0;
                                if !o_peer && !o_pet {
                                    break;
                                }
                                ox += alt_dir * step;
                            }
                            if ox >= ai_left_bound && ox <= ai_right_bound {
                                bx = ox;
                            }
                        }
                    }

                    bx = bx.clamp(ai_left_bound, ai_right_bound);

                    // 2) 若靠近画布边界夹紧后仍与同伴或岛仔重叠，优先同侧继续外延，满员再水平分流到另一侧同排
                    for _ in 0..4 {
                        let hit_peer = placed_ai.iter().any(|&(px, py)| (bx - px).abs() < peer_sep && (by - py).abs() < 34.0);
                        let hit_pet = !skip_pet_avoid && (bx - cur_x).abs() < min_pet_sep && (by - cur_y).abs() < 34.0;
                        if !hit_peer && !hit_pet {
                            break;
                        }
                        let next_x = bx + outward_dir * step;
                        if next_x >= ai_left_bound && next_x <= ai_right_bound {
                            bx = next_x;
                        } else {
                            let mut ox = alt_anchor_x;
                            for _ in 0..4 {
                                let o_peer = placed_ai.iter().any(|&(px, py)| (ox - px).abs() < peer_sep && (by - py).abs() < 34.0);
                                let o_pet = (ox - cur_x).abs() < min_pet_sep && (by - cur_y).abs() < 34.0;
                                if !o_peer && !o_pet {
                                    break;
                                }
                                ox += alt_dir * step;
                            }
                            if ox >= ai_left_bound && ox <= ai_right_bound {
                                bx = ox;
                            }
                            break;
                        }
                    }
                    let (peer_mid_glide, buddy_walking_across) = if k > 0 && k < self.pet_interact.ai_buddy_peer_pos.len() {
                        let (p_pos, p_walk) = crate::pet_interact::step_ai_buddy_anchor(
                            self.pet_interact.ai_buddy_peer_pos[k],
                            bx,
                            by,
                            panel.left(),
                            panel.right(),
                            auto_pos,
                            dt_ai,
                            auto_pos,
                        );
                        self.pet_interact.ai_buddy_peer_pos[k] = Some(p_pos);
                        bx = p_pos[0];
                        by = p_pos[1];
                        let p_mid = auto_pos && bx > panel.left() - 22.0 && bx < panel.right() + 22.0;
                        if p_walk || p_mid {
                            ui.ctx().request_repaint();
                        }
                        (p_mid, p_walk)
                    } else {
                        (false, ai_walking_across)
                    };
                    let buddy_mid_glide = if k == 0 { ai_mid_glide } else { peer_mid_glide };
                    if !buddy_mid_glide
                        && self.pet_interact.ai_buddy_dragged_pos.is_none()
                        && !self.pet_interact.ai_buddy_dragging
                        && bx > panel.left() - 22.0
                        && bx < panel.right() + 22.0
                    {
                        bx = if desired_right {
                            (panel.right() + 28.0).min(ai_right_bound)
                        } else {
                            (panel.left() - 28.0).max(ai_left_bound)
                        };
                    }
                    placed_ai.push((bx, by));
                    let buddy_rect = Rect::from_center_size(Pos2::new(bx, by), Vec2::new(56.0, 48.0));

                    let gaze_x = if buddy_walking_across {
                        if station_x >= bx { 1.35 } else { -1.35 }
                    } else if let Some(bp) = star_ball {
                        ((bp.x - bx) / 28.0).clamp(-1.5, 1.5)
                    } else if greeting_wave || cheering || waving_back {
                        if cur_x >= bx { 1.35 } else { -1.35 }
                    } else if entry.is_working {
                        if panel.center().x >= bx { 1.1 } else { -1.1 }
                    } else {
                        (tf * 0.85 + k as f32).sin() * 0.5
                    };
                    let gaze_y = if let Some(bp) = star_ball {
                        ((bp.y - by) / 22.0).clamp(-1.2, 0.5)
                    } else if entry.is_working {
                        -0.05
                    } else {
                        0.0
                    };
                    let bob = if buddy_walking_across {
                        -((tf * 13.0 + k as f32).sin().abs() * 2.6)
                    } else if celebrating {
                        -((tf * 8.0 - k as f32 * 0.6).sin().abs() * 2.2)
                    } else if ai_alert_now {
                        -((tf * 7.0 + k as f32).sin().abs() * 1.8)
                    } else if music_playing && !entry.is_working {
                        -((tf * 8.6 - k as f32 * 0.5).sin().abs() * 2.5)
                    } else if greeting_wave || cheering || waving_back {
                        -((tf * 5.2 + k as f32).sin().abs() * 1.6)
                    } else if entry.is_working {
                        (tf * 3.0 + k as f32 * 0.8).sin() * 0.9
                    } else {
                        (tf * 1.8 + k as f32 * 0.9).sin() * 0.7
                    };
                    // 入场弹性降落动画（0.85 秒 + 顶部安全线防裁切）
                    let enter_prog = if self.pet_interact.ai_buddy_enter_t > 0.0 {
                        ((self.t - self.pet_interact.ai_buddy_enter_t) / 0.85).clamp(0.0, 1.0) as f32
                    } else {
                        1.0
                    };
                    let enter_drop = if enter_prog < 1.0 { -(1.0 - enter_prog).powi(2) * 14.0 } else { 0.0 };
                    let enter_alpha = if enter_prog < 1.0 { (enter_prog * 1.4).clamp(0.0, 1.0) * alpha } else { alpha };
                    let (mut rps_dx, mut rps_dy, mut rps_ai_mood): (f32, f32, Option<ClawdMood>) = (0.0, 0.0, None);
                    if k == 0 && rps_game {
                        let rps_rp = ((cycle - 34.0) / 7.0).clamp(0.0, 1.0);
                        if rps_rp >= 0.54 {
                            let pp = ((rps_rp - 0.54) / 0.46).clamp(0.0, 1.0);
                            let round_idx = ((self.t / 84.0) as usize) % 6;
                            let ai_wins = round_idx % 2 == 1;
                            let penalty_kind = round_idx % 3;
                            let dir_to_pet = if cur_x >= bx { 1.0_f32 } else { -1.0_f32 };
                            if ai_wins {
                                rps_ai_mood = Some(if penalty_kind == 2 { ClawdMood::Dance } else { ClawdMood::Happy });
                                match penalty_kind {
                                    0 => {
                                        let lunge = if pp < 0.32 { smoothstep(0.0, 0.32, pp) } else { 1.0 - smoothstep(0.32, 0.72, pp) };
                                        rps_dx = dir_to_pet * 11.0 * lunge;
                                        rps_dy = -3.6 * lunge;
                                    }
                                    1 => {
                                        let nudge = (pp * std::f32::consts::PI).sin();
                                        rps_dx = dir_to_pet * 7.5 * nudge;
                                        rps_dy = -(tf * 14.0).sin().abs() * 4.2 * nudge;
                                    }
                                    _ => {
                                        let env = (pp * std::f32::consts::PI).sin();
                                        rps_dy = -(tf * 12.5).sin().abs() * 5.2 * env;
                                    }
                                }
                            } else {
                                rps_ai_mood = Some(if penalty_kind == 1 { ClawdMood::Sleeping } else { ClawdMood::Dizzy });
                                match penalty_kind {
                                    0 => {
                                        if pp >= 0.24 {
                                            let hit_t = ((pp - 0.24) / 0.76).clamp(0.0, 1.0);
                                            let recoil = (1.0 - hit_t).powf(1.4);
                                            rps_dx = -dir_to_pet * 6.5 * recoil + (tf * 38.0).sin() * 1.9 * recoil;
                                            rps_dy = 3.8 * recoil;
                                        }
                                    }
                                    1 => {
                                        let shrink = (pp * std::f32::consts::PI).sin();
                                        rps_dx = -dir_to_pet * 6.0 * shrink + (tf * 26.0).sin() * 2.0 * shrink;
                                        rps_dy = 2.6 * shrink;
                                    }
                                    _ => {
                                        let env = (pp * std::f32::consts::PI).sin();
                                        rps_dx = (tf * 14.0).sin() * 4.2 * env;
                                        rps_dy = (tf * 28.0).sin() * 1.6 * env;
                                    }
                                }
                            }
                        }
                    }
                    let mut draw_x = (bx + rps_dx).clamp(ai_left_bound, ai_right_bound);
                    if !buddy_mid_glide
                        && self.pet_interact.ai_buddy_dragged_pos.is_none()
                        && !self.pet_interact.ai_buddy_dragging
                        && draw_x > panel.left() - 20.0
                        && draw_x < panel.right() + 20.0
                    {
                        draw_x = if draw_x >= panel.center().x {
                            (panel.right() + 24.0).min(ai_right_bound)
                        } else {
                            (panel.left() - 24.0).max(ai_left_bound)
                        };
                    }
                    let draw_y = (by + bob + enter_drop + rps_dy).clamp(min_pet_y, max_pet_y);
                    if k == 0 && rps_game {
                        // 让后续猜拳惩罚特效严格对齐 AI 仔实时的交互位移
                        placed_ai[0] = (draw_x, draw_y);
                    }

                    let mut buddy_card = Card::new(
                        ui,
                        Pos2::new(draw_x - 32.0, draw_y - 32.0),
                        ai_canvas.expand(40.0),
                    )
                    .faded(enter_alpha);
                    if enter_prog < 0.95 {
                        let ring_a = ((1.0 - enter_prog) * 195.0 * alpha) as u8;
                        buddy_card.painter.circle_stroke(
                            buddy_card.pos(32.0, 32.0),
                            (buddy_r + enter_prog * 14.0) * buddy_card.s,
                            egui::Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(56, 189, 248, ring_a)),
                        );
                    }
                    if self.guide_scale_smooth > 1.04 && enter_alpha > 0.1 {
                        let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                        let pulse = (tf * 3.8 + k as f32 * 0.9).sin() * 0.5 + 0.5;
                        let ring_r = buddy_r + 5.0 + pulse * 3.0;
                        let ring_a = ((0.36 + pulse * 0.40) * 255.0 * enter_alpha) as u8;
                        buddy_card.painter.circle_stroke(
                            buddy_card.pos(32.0, 32.0),
                            ring_r * buddy_card.s,
                            egui::Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), ring_a)),
                        );
                        let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                    }
                    buddy_card.live = u > 0.55;
                    let ai_hit_pad = ((self.guide_scale_smooth - 1.0) * 14.0).max(0.0);
                    let buddy_hit = buddy_card
                        .hit_drag(16.0 - ai_hit_pad, 14.0 - ai_hit_pad, 32.0 + ai_hit_pad * 2.0, 34.0 + ai_hit_pad * 2.0, ("dual-ai-buddy-pet", k))
                        .on_hover_cursor(if self.pet_interact.ai_buddy_dragging { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                    if k == 0 && buddy_hit.dragged() {
                        if let Some(pos) = buddy_hit.interact_pointer_pos() {
                            if !self.pet_interact.ai_buddy_dragging {
                                self.pet_interact.show_bubble(
                                    crate::locale::tx("哎呀，AI 仔被提起来啦！要放我去哪儿呀~"),
                                    crate::pet_interact::BubbleAction::None,
                                    2.4,
                                    self.t,
                                );
                            }
                            self.pet_interact.ai_buddy_dragging = true;
                            let np = [
                                pos.x.clamp(pet_canvas.left() + 34.0, pet_canvas.right() - 34.0),
                                pos.y.clamp(min_pet_y, win.bottom() - 22.0),
                            ];
                            self.pet_interact.ai_buddy_dragged_pos = Some(np);
                            self.pet_interact.ai_buddy_pos = Some(np);
                        }
                    }
                    if k == 0 && buddy_hit.drag_stopped() && self.pet_interact.ai_buddy_dragging {
                        self.pet_interact.ai_buddy_dragging = false;
                        self.pet_interact.ai_buddy_drag_settle_t = self.t;
                        if let Some([apx, apy]) = self.pet_interact.ai_buddy_dragged_pos {
                            let off = [apx - panel.center().x, apy - panel.center().y];
                            crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = Some(off));
                        }
                        self.pet_interact.show_bubble(
                            crate::locale::tx("AI 仔就位！三击或右键可随时归位~"),
                            crate::pet_interact::BubbleAction::None,
                            2.8,
                            self.t,
                        );
                    }
                    if k == 0 && buddy_hit.secondary_clicked() {
                        self.pet_interact.ai_buddy_menu_open = !self.pet_interact.ai_buddy_menu_open;
                    }
                    if k == 0 && self.pet_interact.ai_buddy_dragging {
                        self.pet_interact.ai_buddy_menu_open = false;
                    }
                    if k == 0 && self.pet_interact.ai_buddy_menu_open && u > 0.55 {
                        let ai_rows = [
                            [("夸夸", 10u8), ("表情秀", 11u8), ("换配饰", 12u8), ("投喂", 13u8)],
                            [("换侧", 2u8), ("归位", 0u8), ("双仔归位", 1u8), ("小屋", 3u8)],
                        ];
                        let iw = 46.0_f32;
                        let igap = 4.0_f32;
                        let tw = 4.0 * iw + 3.0 * igap + 12.0; // 208.0
                        let row_h = 19.0_f32;
                        let row_gap = 4.0_f32;
                        let mh = 50.0_f32;
                        let card_r = 12.0_f32;
                        let mx0 = (bx - tw * 0.5).clamp(pet_canvas.left() + 6.0, (pet_canvas.right() - tw - 6.0).max(pet_canvas.left() + 6.0));
                        let my0 = (draw_y + buddy_r + 8.0).min(win.bottom() - mh - 4.0);
                        let mrect = Rect::from_min_size(Pos2::new(mx0, my0), Vec2::new(tw, mh));
                        self.outside_ai_tip_rect = Some(match self.outside_ai_tip_rect {
                            Some(r) => r.union(mrect.expand(4.0)),
                            None => mrect.expand(4.0),
                        });
                        self.pet_bubble_glass_rects.push((mrect, card_r));
                        let (_, _, m_hover, m_text) = self.pet_menu_theme_colors();
                        let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
                        let a_painter = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
                        if !self.glassy() {
                            a_painter.rect_filled(mrect.translate(Vec2::new(0.0, 1.5)).expand(0.8), card_r + 0.8, Color32::from_black_alpha((32.0 * alpha) as u8));
                        }
                        self.paint_card_body_themed(&a_painter, mrect, card_r, feather, alpha, win, true, false);
                        let mut acard = Card::new(ui, Pos2::new(mx0, my0), pet_canvas.expand(40.0)).faded(alpha);
                        acard.live = true;
                        for (row_idx, row_items) in ai_rows.into_iter().enumerate() {
                            let ry = 4.0 + row_idx as f32 * (row_h + row_gap);
                            for (col_idx, (lbl, act)) in row_items.into_iter().enumerate() {
                                let ix = 6.0 + col_idx as f32 * (iw + igap);
                                let br = acard
                                    .hit(ix, ry, iw, row_h, ("outside-ai-menu", act))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let (bh, _) = acard.hover_t(&br);
                                if bh > 0.02 {
                                    let hc = Color32::from_rgba_unmultiplied(m_hover.r(), m_hover.g(), m_hover.b(), (m_hover.a() as f32 * bh) as u8);
                                    acard.fill(ix, ry, iw, row_h, 8.0, hc);
                                }
                                acard.text(ix + iw * 0.5, ry + row_h * 0.5 + 3.2, &crate::locale::tx(lbl), 9.0, theme::W::Semibold, m_text, paint::H::Center);
                                if br.clicked() {
                                    self.pet_interact.ai_buddy_menu_open = false;
                                    match act {
                                        0 => {
                                            self.pet_interact.ai_buddy_dragged_pos = None;
                                            self.pet_interact.ai_buddy_preferred_right = None;
                                            crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = None);
                                            self.pet_interact.show_bubble(crate::locale::tx("AI 仔已一键归位~"), crate::pet_interact::BubbleAction::None, 2.6, self.t);
                                        }
                                        1 => {
                                            self.pet_interact.dragged_pos = None;
                                            self.pet_interact.ai_buddy_dragged_pos = None;
                                            self.pet_interact.ai_buddy_preferred_right = None;
                                            crate::auralsle_ai_status::config::update(|c| {
                                                c.mascot_offset_xy = None;
                                                c.ai_buddy_offset_xy = None;
                                            });
                                            self.pet_interact.show_bubble(crate::locale::tx("双仔已一键回到默认工位~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                                        }
                                        2 => {
                                            self.pet_interact.ai_buddy_dragged_pos = None;
                                            let cur_side = self.pet_interact.ai_buddy_side_right.unwrap_or(desired_right);
                                            let next_side = !cur_side;
                                            self.pet_interact.ai_buddy_preferred_right = Some(next_side);
                                            self.pet_interact.ai_buddy_side_switched_at = self.t;
                                            crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = None);
                                        }
                                        10 => {
                                            self.pet_interact.ai_buddy_praise_streak = self.pet_interact.ai_buddy_praise_streak.saturating_add(1);
                                            let shy = self.pet_interact.ai_buddy_praise_streak % 2 == 1;
                                            self.pet_interact.ai_buddy_wave_until = self.t + 3.2;
                                            self.pet_interact.ai_buddy_emote_show_until = self.t + 3.2;
                                            self.pet_interact.ai_buddy_emote_show_idx = if shy { 14 } else { 12 };
                                            let msg = if shy {
                                                crate::locale::tx("被你夸得有点不好意思啦~ 继续全力以赴 ✨")
                                            } else {
                                                crate::locale::tx("收到夸夸！干劲瞬间拉满 🎉")
                                            };
                                            self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 3.0, self.t);
                                        }
                                        11 => {
                                            let next_idx = ((self.pet_interact.ai_buddy_emote_show_idx as usize) + 1) % ClawdMood::ALL.len();
                                            self.pet_interact.ai_buddy_emote_show_idx = next_idx as u8;
                                            self.pet_interact.ai_buddy_emote_show_until = self.t + 4.5;
                                            let m = ClawdMood::ALL[next_idx];
                                            self.pet_interact.show_bubble(
                                                format!("{} {}", crate::locale::tx("表情秀："), crate::locale::tx(m.label_zh())),
                                                crate::pet_interact::BubbleAction::None,
                                                2.8,
                                                self.t,
                                            );
                                        }
                                        12 => {
                                            let mut next_acc = 0u8;
                                            crate::auralsle_ai_status::config::update(|c| {
                                                next_acc = (c.ai_buddy_accessory + 1) % (ai_buddy_extras::AI_ACCESSORY_LABELS.len() as u8);
                                                c.ai_buddy_accessory = next_acc;
                                            });
                                            self.pet_interact.show_bubble(
                                                format!(
                                                    "{} {}",
                                                    crate::locale::tx("AI 仔配饰："),
                                                    crate::locale::tx(ai_buddy_extras::AI_ACCESSORY_LABELS[next_acc as usize]),
                                                ),
                                                crate::pet_interact::BubbleAction::None,
                                                2.8,
                                                self.t,
                                            );
                                        }
                                        13 => {
                                            self.pet_interact.ai_buddy_snack_until = self.t + 4.2;
                                            self.pet.react(PetState::Happy);
                                            self.pet_interact.show_bubble(
                                                crate::locale::tx("收到小零食投喂，能量满满继续陪伴你~ 🍪"),
                                                crate::pet_interact::BubbleAction::None,
                                                3.2,
                                                self.t,
                                            );
                                        }
                                        _ => {
                                            self.open_island_daozai_house(ui.ctx(), true);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if matches!(entry.action, aora_face::AiWorkActionKind::Error)
                        || matches!(entry.mood, ClawdMood::Dizzy)
                    {
                        self.pet_interact.ai_comfort_target_pos = Some([bx, by]);
                    }
                    if let Some(summary) = self.pet_interact.take_ready_ai_buddy_double_click(self.t) {
                        let target = if cfg.ai_island_scheme == 2 { 6 } else { 8 };
                        if self.is_page_currently_visible(target) {
                            self.show_page(target);
                        }
                        if !summary.is_empty() {
                            self.pet_interact.show_bubble(summary, crate::pet_interact::BubbleAction::None, 4.0, self.t);
                        }
                    }
                    if self.pet_interact.ai_buddy_pending_double_click_at.is_some() {
                        let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                    }
                    if buddy_hit.clicked() {
                        let is_displaced = self.pet_interact.ai_buddy_dragged_pos.is_some()
                            || self.pet_interact.ai_buddy_preferred_right.is_some();
                        let click_kind = if k == 0 && !self.pet_interact.ai_buddy_dragging {
                            self.pet_interact.register_ai_buddy_click(self.t, is_displaced)
                        } else {
                            1
                        };
                        if click_kind == 3 {
                            self.pet_interact.ai_buddy_dragged_pos = None;
                            self.pet_interact.ai_buddy_preferred_right = None;
                            self.pet_interact.ai_buddy_returning_home = true;
                            crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = None);
                            ui.ctx().request_repaint();
                        } else if click_kind == 2 {
                            let summary = if !entry.step_text.trim().is_empty() {
                                format!("{} 最新进展：{}", entry.tool_name, entry.step_text.trim())
                            } else {
                                format!("{} 当前{}，已为你打开状态总览 ✨", entry.tool_name, if entry.is_working { "工作中" } else { "待命中" })
                            };
                            self.pet_interact.ai_buddy_pending_double_click_summary = Some(summary);
                            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                        } else {
                            self.pet_interact.record_interaction(1);
                            self.pet.react(PetState::Happy);
                            self.pet_interact.ai_buddy_wave_until = self.t + 2.2;
                            let focused_win = if !is_displaced
                                && (entry.is_working || matches!(entry.mood, ClawdMood::Alert))
                            {
                                crate::agent::focus::focus_agent_window(
                                    &entry.harness,
                                    entry.pid,
                                    &entry.project,
                                    entry.cwd.as_deref(),
                                )
                            } else {
                                false
                            };
                            if !focused_win && ai_working_now && !is_displaced {
                                let target = if cfg.ai_island_scheme == 2 { 6 } else { 8 };
                                if self.is_page_currently_visible(target) {
                                    self.show_page(target);
                                }
                            }
                            let msg = if focused_win {
                            if matches!(entry.mood, ClawdMood::Alert) {
                                format!("已一键切回 {} 窗口，直接审批吧 ⚡", entry.tool_name)
                            } else {
                                format!("已切回 {} 所在终端/IDE 窗口 ⚡", entry.tool_name)
                            }
                        } else if entries.len() > 1 {
                            format!("{} 正在并行工作（当前共 {} 路 AI），岛仔在旁加油~", entry.tool_name, entries.len())
                        } else if ai_working_now {
                            format!("{} 正在专注处理任务，点我查看详情~", entry.tool_name)
                        } else {
                            format!("AI 仔 {}：在工位待命中，拖文件给我可直接生成提示词~", entry.tool_name)
                        };
                        self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 3.6, self.t);
                        }
                    }
                    let buddy_col = ai_buddy_extras::resolve_ai_buddy_color_for_cfg(entry.shape, cfg.ai_buddy_color_idx);
                    let ai_workflow_busy = k == 0 && crate::ai_workflow::is_busy();
                    let eff_working = entry.is_working || ai_workflow_busy;
                    let eff_action = if !entry.is_working && ai_workflow_busy {
                        aora_face::AiWorkActionKind::Auto
                    } else {
                        entry.action
                    };
                    let coffee_supplying = self.t < self.pet_interact.ai_coffee_supply_until;
                    let post_work_age = if self.pet_interact.ai_last_done_t > 0.0 {
                        self.t - self.pet_interact.ai_last_done_t
                    } else {
                        999.0
                    };
                    let post_work_nap = !eff_working
                        && !music_playing
                        && !celebrating
                        && post_work_age >= 6.0
                        && post_work_age <= 22.0;
                    let concert_cheer = music_playing && !eff_working && !celebrating;
                    let is_night = {
                        let h = chrono::Timelike::hour(&chrono::Local::now());
                        h >= 22 || h < 6
                    };
                    let power_throttled = !self
                        .current_power_budget(_env, self.open || self.pet_interact.ai_buddy_dragging)
                        .allow_idle_roam;
                    let can_idle_life = !eff_working
                        && !music_playing
                        && !celebrating
                        && !greeting_wave
                        && !waving_back
                        && !cuddle_mode
                        && !post_work_nap
                        && self.t >= self.pet_interact.ai_buddy_emote_show_until
                        && self.t >= self.pet_interact.ai_buddy_snack_until;
                    let (idle_life_act, idle_life_mood) = if can_idle_life {
                        ai_buddy_extras::pick_idle_life_action(self.t + k as f64 * 4.5, cfg.ai_buddy_idle_cadence, power_throttled)
                    } else {
                        (ai_buddy_extras::AiIdleLifeAction::None, None)
                    };
                    let emote_active = k == 0 && !eff_working && self.t < self.pet_interact.ai_buddy_emote_show_until;
                    let snack_active = k == 0 && !eff_working && self.t < self.pet_interact.ai_buddy_snack_until;
                    let draw_mood = if let Some(rm) = rps_ai_mood {
                        rm
                    } else if celebrating {
                        ClawdMood::Celebrate
                    } else if emote_active {
                        ClawdMood::ALL[(self.pet_interact.ai_buddy_emote_show_idx as usize) % ClawdMood::ALL.len()]
                    } else if snack_active {
                        ClawdMood::Happy
                    } else if ai_workflow_busy && !entry.is_working {
                        ClawdMood::Working
                    } else if concert_cheer || (!eff_working && self.health_pending[crate::extras::HealthReminder::Sit as usize]) {
                        ClawdMood::Dance
                    } else if post_work_nap && post_work_age >= 10.0 {
                        ClawdMood::Sleeping
                    } else if cuddle_mode {
                        if ((self.t / 12.0) as u64) % 2 == 0 { ClawdMood::Petted } else { ClawdMood::Sleeping }
                    } else if greeting_wave || waving_back {
                        ClawdMood::Petted
                    } else if tossing_ball {
                        ClawdMood::Juggling
                    } else if let Some(im) = idle_life_mood {
                        im
                    } else {
                        entry.mood
                    };
                    let action_anim_t = if coffee_supplying && eff_working {
                        tf * 1.65 + k as f32 * 0.45
                    } else {
                        tf + k as f32 * 0.45
                    };
                    let music_act_ai = if concert_cheer {
                        Some(aora_face::music_action_index(tf + k as f32 * 0.15, true))
                    } else {
                        None
                    };
                    let (amx, amy) = music_act_ai
                        .map(|a| aora_face::music_action_motion(a, tf + k as f32 * 0.45, buddy_r))
                        .unwrap_or((0.0, 0.0));
                    aora_face::draw_ai_agent_mascot(
                        &buddy_card,
                        32.0 + amx,
                        32.0 + amy,
                        buddy_r,
                        entry.shape,
                        draw_mood,
                        action_anim_t,
                        [gaze_x, gaze_y],
                        buddy_col,
                        None,
                        eff_working || celebrating || greeting_wave || cheering || waving_back || concert_cheer,
                    );
                    if let Some(mact) = music_act_ai {
                        // 听歌轮换 6 款动作（与岛仔错拍/合拍演出），一来任务瞬间收起切回搬砖
                        aora_face::draw_music_action_fx(
                            &buddy_card,
                            32.0 + amx,
                            32.0 + amy,
                            buddy_r,
                            mact,
                            tf + k as f32 * 0.45,
                        );
                    } else if eff_working || matches!(draw_mood, ClawdMood::Alert | ClawdMood::Dizzy | ClawdMood::Thinking | ClawdMood::Juggling) {
                        aora_face::draw_ai_work_action(
                            &buddy_card,
                            32.0,
                            32.0,
                            buddy_r,
                            entry.shape,
                            draw_mood,
                            eff_action,
                            action_anim_t,
                        );
                    } else if idle_life_act != ai_buddy_extras::AiIdleLifeAction::None {
                        ai_buddy_extras::draw_ai_idle_life_action(
                            &buddy_card,
                            32.0,
                            32.0,
                            buddy_r,
                            action_anim_t,
                            idle_life_act,
                        );
                    }
                    if snack_active {
                        let sp = (tf * 2.1).fract();
                        let sa = ((1.0 - sp) * 230.0 * alpha) as u8;
                        buddy_card.text(
                            32.0 + buddy_r * 0.72,
                            (25.0 - sp * 7.5).max(15.0),
                            "🍪",
                            8.6,
                            theme::W::Bold,
                            Color32::from_rgba_unmultiplied(255, 255, 255, sa),
                            paint::H::Center,
                        );
                    }
                    let eff_acc = ai_buddy_extras::resolve_effective_accessory(
                        cfg.ai_buddy_accessory,
                        concert_cheer || music_playing,
                        eff_action,
                        draw_mood,
                        is_night,
                    );
                    ai_buddy_extras::draw_ai_buddy_accessory(
                        &buddy_card,
                        32.0,
                        32.0,
                        buddy_r,
                        entry.shape,
                        draw_mood,
                        action_anim_t,
                        eff_acc,
                    );
                    // OPPO 互传发射波 / 隐私放哨嘘手势 / 断网天线 / 低电量闪电 / 同步天气装扮 / 音乐音符（均严格画在 buddy_card 内）
                    if k == 0 && self.oppo_sending {
                        let ai_oppo_r = self.oppo_orb_rect.map_or(bx < panel.center().x, |r| r.center().x >= bx);
                        aora_face::draw_buddy_oppo_beam(&buddy_card, 32.0, 32.0, buddy_r, ai_oppo_r, tf);
                    } else if k == 0 && self.pet_interact.mic_active_calm {
                        aora_face::draw_ai_shush_badge(&buddy_card, 32.0, 32.0, buddy_r, tf);
                    } else if k == 0 && !self.network_online {
                        aora_face::draw_ai_offline_antenna(&buddy_card, 32.0, 32.0, buddy_r, tf);
                    } else if k == 0 && _env.battery.is_some_and(|b| b <= 20) && !_env.charging {
                        let bp = (tf * 5.0).sin() * 0.5 + 0.5;
                        let ba = (135.0 + bp * 115.0) as u8;
                        buddy_card.text(
                            32.0 + buddy_r * 0.72,
                            21.0 - bp * 2.0,
                            "⚡",
                            8.8,
                            theme::W::Bold,
                            Color32::from_rgba_unmultiplied(74, 222, 128, ba),
                            paint::H::Center,
                        );
                    } else if !entry.is_working && !concert_cheer {
                        aora_face::draw_ai_weather_accessory(&buddy_card, 32.0, 32.0, buddy_r, weather_outfit, tf + k as f32 * 0.6);
                    }
                    if k == 0 && _env.volume.is_some_and(|(_, muted)| muted) {
                        aora_face::draw_buddy_muted_ears(&buddy_card, 32.0, 32.0, buddy_r, tf);
                    } else if k == 0 && music_playing && _env.volume.is_some_and(|(v, m)| !m && v >= 85) {
                        aora_face::draw_buddy_loud_waves(&buddy_card, 32.0, 32.0, buddy_r, tf);
                    }
                    if music_playing && k == 0 {
                        let np = (tf * 1.45 + 0.45) % 1.0;
                        let na = ((np * std::f32::consts::PI).sin() * 225.0) as u8;
                        let nx = 32.0 + buddy_r * 0.85 + (np * 6.0).sin() * 1.6;
                        let ny = 32.0 - buddy_r * 0.70 - np * 7.5;
                        buddy_card.text(
                            nx,
                            ny,
                            if ((self.t as u64) % 2) == 1 { "♪" } else { "♫" },
                            9.0,
                            theme::W::Bold,
                            Color32::from_rgba_unmultiplied(244, 114, 182, na),
                            paint::H::Center,
                        );
                    }
                    // 长任务 >100 秒额头冒小汗珠
                    if entry.is_working && self.pet_interact.ai_work_streak_start_t > 0.0 && (self.t - self.pet_interact.ai_work_streak_start_t) >= 100.0 && !coffee_supplying {
                        let drop_p = (tf * 1.8) % 1.0;
                        let sy = 23.0 + drop_p * 5.0;
                        let sa = ((1.0 - drop_p) * 210.0 * alpha) as u8;
                        buddy_card.circle(32.0 + buddy_r * 0.68, sy, 1.5, Color32::from_rgba_unmultiplied(56, 189, 248, sa));
                    }
                    // 完工下班后轻度伸懒腰/小盹 Zzz 气泡
                    if post_work_nap {
                        let zp = (tf * 0.9 + k as f32 * 0.3) % 1.0;
                        let za = ((zp * std::f32::consts::PI).sin() * 190.0 * alpha) as u8;
                        buddy_card.text(
                            32.0 + buddy_r * 0.72 + zp * 3.0,
                            (23.0 - zp * 7.0).max(15.0),
                            "z",
                            8.2 + zp * 1.5,
                            theme::W::Bold,
                            Color32::from_rgba_unmultiplied(186, 230, 253, za),
                            paint::H::Center,
                        );
                    }

                    // 悬停 AI 仔弹出轻量毛玻璃状态 + 今日并肩战报微卡
                    if buddy_hit.hovered() && u > 0.55 {
                        let time_str = if entry.elapsed_secs > 0 {
                            format!("{}:{:02}", entry.elapsed_secs / 60, entry.elapsed_secs % 60)
                        } else if entry.is_working {
                            "进行中".to_owned()
                        } else if concert_cheer {
                            "荧光棒应援中".to_owned()
                        } else {
                            "待命中".to_owned()
                        };
                        let status_col = match entry.action {
                            aora_face::AiWorkActionKind::Alert => Color32::from_rgb(251, 191, 36),
                            aora_face::AiWorkActionKind::Error => Color32::from_rgb(248, 113, 113),
                            aora_face::AiWorkActionKind::Idle => Color32::from_rgb(52, 211, 153),
                            _ => Color32::from_rgb(56, 189, 248),
                        };
                        let scene_tag = match self.pet_interact.scene_mode {
                            1 => "编码态",
                            2 => "阅读态",
                            _ => "日常态",
                        };
                        let report_line = if matches!(entry.action, aora_face::AiWorkActionKind::Alert) {
                            "⚡ 点击 AI 仔一键切回终端审批".to_owned()
                        } else {
                            format!(
                                "{} · 完工 {} · 终端 {} · {}m",
                                scene_tag,
                                cfg.ai_daily_tasks_done,
                                cfg.ai_daily_terminal_runs,
                                cfg.mascot_daily_focus_mins
                            )
                        };
                        let cw = 188.0_f32;
                        let ch = 52.0_f32;
                        let cx0 = (bx - cw * 0.5).clamp(pet_canvas.left() + 6.0, (pet_canvas.right() - cw - 6.0).max(pet_canvas.left() + 6.0));
                        let cy0 = (draw_y + buddy_r + 8.0).min(win.bottom() - ch - 4.0);
                        let tip_rect = Rect::from_min_size(Pos2::new(cx0, cy0), Vec2::new(cw, ch));
                        self.outside_ai_tip_rect = Some(match self.outside_ai_tip_rect {
                            Some(r) => r.union(tip_rect.expand(5.0)),
                            None => tip_rect.expand(5.0),
                        });
                        self.pet_bubble_glass_rects.push((tip_rect, 9.5));
                        let p_tip = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
                        let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
                        if !self.glassy() {
                            p_tip.rect_filled(tip_rect.translate(Vec2::new(0.0, 2.0)).expand(1.0), 10.0, Color32::from_black_alpha((36.0 * alpha) as u8));
                        }
                        self.paint_card_body_themed(&p_tip, tip_rect, 9.5, feather, alpha, win, true, false);
                        let ink = self.skin_palette().map_or(theme::WHITE, |p| Color32::from_rgb(p.ink[0], p.ink[1], p.ink[2]));
                        p_tip.text(Pos2::new(cx0 + 10.0, cy0 + 11.0), egui::Align2::LEFT_CENTER, &entry.tool_name, theme::font(10.0, theme::W::Bold), ink);
                        p_tip.text(Pos2::new(cx0 + cw - 10.0, cy0 + 11.0), egui::Align2::RIGHT_CENTER, &time_str, theme::font(9.2, theme::W::Bold), status_col);
                        p_tip.text(Pos2::new(cx0 + 10.0, cy0 + 24.5), egui::Align2::LEFT_CENTER, &entry.step_text, theme::font(8.6, theme::W::Regular), ink.gamma_multiply(0.78));
                        p_tip.line_segment(
                            [Pos2::new(cx0 + 10.0, cy0 + 33.5), Pos2::new(cx0 + cw - 10.0, cy0 + 33.5)],
                            egui::Stroke::new(0.6_f32, ink.gamma_multiply(0.18)),
                        );
                        p_tip.text(Pos2::new(cx0 + 10.0, cy0 + 42.5), egui::Align2::LEFT_CENTER, &report_line, theme::font(8.2, theme::W::Regular), ink.gamma_multiply(0.68));
                    }
                    if celebrating {
                        let s_a = (((tf * 7.0 + k as f32).sin().abs()) * 235.0 * alpha) as u8;
                        let min_ly = (win.top() + 5.0 - (draw_y - 32.0)).max(18.0);
                        buddy_card.circle(18.0, (22.0_f32).max(min_ly), 1.7, Color32::from_rgba_unmultiplied(253, 224, 71, s_a));
                        buddy_card.circle(46.0, (21.0_f32).max(min_ly), 1.5, Color32::from_rgba_unmultiplied(56, 189, 248, s_a));
                        buddy_card.circle(44.0, (31.0_f32).max(min_ly), 1.4, Color32::from_rgba_unmultiplied(244, 114, 182, s_a));
                    } else if (greeting_wave || waving_back) && k == 0 {
                        let p_t = if greeting_wave { ((cycle - 20.0) / 5.0).clamp(0.0, 1.0) } else { 0.5 };
                        let lift = p_t * 5.0;
                        let min_ly = (win.top() + 5.0 - (draw_y - 32.0)).max(17.0);
                        let hy = (22.0 - lift).max(min_ly);
                        let a_p = ((p_t * std::f32::consts::PI).sin() * 225.0 * alpha) as u8;
                        buddy_card.circle(44.5, hy, 1.6, Color32::from_rgba_unmultiplied(244, 114, 182, a_p));
                        buddy_card.circle(47.3, hy, 1.6, Color32::from_rgba_unmultiplied(244, 114, 182, a_p));
                        buddy_card.circle(45.9, hy + 1.8, 1.5, Color32::from_rgba_unmultiplied(251, 113, 133, a_p));
                    }
                    if self.pet_interact.ai_buddy_drop_hovered && k == 0 {
                        let pulse = (tf * 6.0).sin() * 0.5 + 0.5;
                        let p_drop = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
                        p_drop.circle_stroke(
                            Pos2::new(bx, draw_y),
                            buddy_r + 5.5 + pulse * 2.2,
                            egui::Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(56, 189, 248, (175.0 + pulse * 75.0) as u8)),
                        );
                        p_drop.text(
                            Pos2::new(bx, (draw_y + buddy_r + 13.0).min(win.bottom() - 8.0)),
                            egui::Align2::CENTER_CENTER,
                            "松手丢给 AI 仔",
                            theme::font(9.2, theme::W::Bold),
                            Color32::from_rgb(125, 211, 252),
                        );
                    }
                    self.outside_ai_buddy_rect = Some(match self.outside_ai_buddy_rect {
                        Some(r) => r.union(buddy_rect),
                        None => buddy_rect,
                    });
                }

                // 绘制跨岛抛接的发光星尘球 + 完工时主岛仔双肩侧同步撒花 / 挥手爱心（严格钳制在屏幕顶部安全线以内）
                let p_fx = ui.painter().with_clip_rect(pet_canvas.expand(40.0));
                if let Some(bp) = star_ball {
                    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                    p_fx.circle_filled(bp, 5.0, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), (75.0 * alpha) as u8));
                    p_fx.circle_filled(bp, 2.5, Color32::from_rgba_unmultiplied(255, 255, 255, (238.0 * alpha) as u8));
                }
                // AI 仔工作中，岛仔端着道具亲自走过去照顾（1=端冰美式，2=递矿泉水，3=拿毛巾擦汗，4=举彩球加油）
                if self.t < self.pet_interact.care_until && self.pet_interact.care_kind != 0 {
                    let total = (self.pet_interact.care_until - self.pet_interact.care_start_t).max(1.0) as f32;
                    let cp = ((self.t - self.pet_interact.care_start_t) as f32 / total).clamp(0.0, 1.0);
                    let dir_to_ai = if anchor[0] >= cur_x { 1.0_f32 } else { -1.0_f32 };
                    let hand_x = cur_x + dir_to_ai * 13.5;
                    let hand_y = (cur_y + 1.0).max(win.top() + 16.0);
                    match self.pet_interact.care_kind {
                        1 => {
                            let give_t = smoothstep(0.30, 0.50, cp) * (1.0 - smoothstep(0.70, 0.78, cp));
                            let cx_c = lerp(hand_x, anchor[0] - dir_to_ai * 15.0, give_t);
                            let cy_c = lerp(hand_y, anchor[1] + 2.5, give_t).max(win.top() + 14.0);
                            if cp < 0.74 {
                                p_fx.circle_filled(Pos2::new(cx_c, cy_c), 7.2, Color32::from_rgba_unmultiplied(251, 191, 36, (44.0 * alpha) as u8));
                                let cup_r = Rect::from_center_size(Pos2::new(cx_c, cy_c + 0.5), Vec2::new(9.2, 11.4));
                                p_fx.rect_filled(cup_r, 2.0, Color32::from_rgba_unmultiplied(154, 88, 42, (244.0 * alpha) as u8));
                                let espresso_r = Rect::from_min_max(Pos2::new(cup_r.left() + 0.9, cup_r.center().y - 0.5), Pos2::new(cup_r.right() - 0.9, cup_r.bottom() - 0.9));
                                p_fx.rect_filled(espresso_r, 1.5, Color32::from_rgba_unmultiplied(78, 38, 16, (248.0 * alpha) as u8));
                                let ice_col = Color32::from_rgba_unmultiplied(240, 249, 255, (238.0 * alpha) as u8);
                                p_fx.rect_filled(Rect::from_center_size(Pos2::new(cx_c - 1.9, cy_c - 1.8), Vec2::new(2.4, 2.2)), 0.6, ice_col);
                                p_fx.rect_filled(Rect::from_center_size(Pos2::new(cx_c + 1.5, cy_c - 1.3), Vec2::new(2.2, 2.1)), 0.6, ice_col);
                                p_fx.rect_stroke(cup_r, 2.0, egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(241, 245, 249, (238.0 * alpha) as u8)), egui::StrokeKind::Inside);
                                p_fx.rect_filled(Rect::from_center_size(Pos2::new(cx_c, cup_r.top() - 0.3), Vec2::new(10.6, 2.2)), 1.1, Color32::from_rgba_unmultiplied(248, 250, 252, (242.0 * alpha) as u8));
                                p_fx.line_segment([Pos2::new(cx_c + 1.0, cup_r.top() + 0.8), Pos2::new(cx_c + 3.2, cup_r.top() - 4.4)], egui::Stroke::new(1.4_f32, Color32::from_rgb(16, 185, 129)));
                            }
                        }
                        2 => {
                            let give_t = smoothstep(0.30, 0.50, cp) * (1.0 - smoothstep(0.70, 0.78, cp));
                            let wx = lerp(hand_x, anchor[0] - dir_to_ai * 15.0, give_t);
                            let wy = lerp(hand_y, anchor[1] + 2.5, give_t).max(win.top() + 14.0);
                            if cp < 0.74 {
                                let bot_r = Rect::from_center_size(Pos2::new(wx, wy + 1.0), Vec2::new(7.6, 11.2));
                                p_fx.rect_filled(bot_r, 2.2, Color32::from_rgba_unmultiplied(125, 211, 252, (235.0 * alpha) as u8));
                                p_fx.rect_filled(Rect::from_center_size(Pos2::new(wx, wy + 1.2), Vec2::new(7.6, 3.6)), 0.8, Color32::from_rgba_unmultiplied(14, 165, 233, (235.0 * alpha) as u8));
                                p_fx.rect_stroke(bot_r, 2.2, egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(240, 249, 255, (235.0 * alpha) as u8)), egui::StrokeKind::Inside);
                                p_fx.rect_filled(Rect::from_center_size(Pos2::new(wx, bot_r.top() - 1.4), Vec2::new(3.8, 2.4)), 0.8, Color32::from_rgb(56, 189, 248));
                            }
                        }
                        3 => {
                            let dab = if cp >= 0.30 && cp <= 0.72 { (tf * 12.0).sin() * 2.4 } else { 0.0 };
                            let tx = if cp >= 0.30 && cp <= 0.72 { anchor[0] - dir_to_ai * 11.0 + dab } else { hand_x };
                            let ty = if cp >= 0.30 && cp <= 0.72 { (anchor[1] - 5.0).max(win.top() + 14.0) } else { hand_y };
                            let tow = Rect::from_center_size(Pos2::new(tx, ty), Vec2::new(9.5, 7.2));
                            p_fx.rect_filled(tow, 2.8, Color32::from_rgba_unmultiplied(248, 250, 252, (242.0 * alpha) as u8));
                            p_fx.rect_stroke(tow, 2.8, egui::Stroke::new(1.1_f32, Color32::from_rgb(148, 163, 184)), egui::StrokeKind::Inside);
                            p_fx.line_segment([Pos2::new(tow.left() + 2.0, tow.bottom() - 2.6), Pos2::new(tow.right() - 2.0, tow.bottom() - 2.6)], egui::Stroke::new(1.2_f32, Color32::from_rgb(56, 189, 248)));
                        }
                        _ => {
                            let wave = (tf * 10.0).sin() * 4.5;
                            let p1 = Pos2::new(cur_x - 13.0, (cur_y - 7.0 + wave).max(win.top() + 12.0));
                            let p2 = Pos2::new(cur_x + 13.0, (cur_y - 7.0 - wave).max(win.top() + 12.0));
                            p_fx.circle_filled(p1, 5.2, Color32::from_rgba_unmultiplied(251, 191, 36, (230.0 * alpha) as u8));
                            p_fx.circle_filled(p2, 5.2, Color32::from_rgba_unmultiplied(244, 114, 182, (230.0 * alpha) as u8));
                            p_fx.circle_filled(p1, 2.4, Color32::WHITE);
                            p_fx.circle_filled(p2, 2.4, Color32::WHITE);
                        }
                    }
                    if cp >= 0.35 && cp <= 0.75 {
                        let sp = ((cp - 0.35) / 0.40).clamp(0.0, 1.0);
                        let sa = ((sp * std::f32::consts::PI).sin() * 235.0 * alpha) as u8;
                        p_fx.circle_filled(Pos2::new(anchor[0] - 9.0, (anchor[1] - 12.0 - sp * 5.0).max(win.top() + 8.0)), 2.2, Color32::from_rgba_unmultiplied(253, 224, 71, sa));
                        p_fx.circle_filled(Pos2::new(anchor[0] + 9.0, (anchor[1] - 11.0 - sp * 6.0).max(win.top() + 8.0)), 2.0, Color32::from_rgba_unmultiplied(244, 114, 182, sa));
                    }
                }
                // 闲置互动新剧场：猜拳 / 下午茶碰杯 / 同步伸懒腰 / 共看流星
                if rps_game {
                    let rp = ((cycle - 34.0) / 7.0).clamp(0.0, 1.0);
                    let round_idx = ((self.t / 84.0) as usize) % 12;
                    let a_wins = round_idx % 2 == 0;
                    // 0 = ✊ 石头, 1 = ✌️ 剪刀, 2 = ✋ 布；12 轮交替胜负，双仔轮流赢与体验全部 6 种惩罚
                    let (kind_a, kind_b) = match round_idx % 6 {
                        0 => (0u8, 1u8),
                        1 => (1u8, 0u8),
                        2 => (2u8, 0u8),
                        3 => (0u8, 2u8),
                        4 => (1u8, 2u8),
                        _ => (2u8, 1u8),
                    };
                    let show_a = if rp < 0.30 { 0u8 } else { kind_a };
                    let show_b = if rp < 0.30 { 0u8 } else { kind_b };
                    let shake = if rp < 0.30 { (tf * 14.0).sin() * 2.0 } else { 0.0 };
                    let dir_ab = if anchor[0] >= cur_x { 1.0_f32 } else { -1.0_f32 };
                    let dist_ab = (anchor[0] - cur_x).abs();
                    // 手势摆在双仔面对面的身侧中线处，绝不压在帽子或头顶上，彼此保持安全间距不重叠
                    let (gx_a, gx_b) = if dist_ab >= 48.0 {
                        let off = (body_r + 8.5).min(dist_ab * 0.33);
                        (cur_x + dir_ab * off, anchor[0] - dir_ab * off)
                    } else {
                        let off = body_r + 9.5;
                        (cur_x - dir_ab * off, anchor[0] + dir_ab * off)
                    };
                    let gy_a = (cur_y + 2.0 + shake).clamp(win.top() + 12.0, win.bottom() - 10.0);
                    let gy_b = (anchor[1] + 2.0 + shake).clamp(win.top() + 12.0, win.bottom() - 10.0);
                    let draw_rps_emoji = |pos: Pos2, kind: u8, fade: f32| {
                        let icon = match kind {
                            0 => egui::include_image!("../../assets/emoji/rps_rock.svg"),
                            1 => egui::include_image!("../../assets/emoji/rps_scissors.svg"),
                            _ => egui::include_image!("../../assets/emoji/rps_paper.svg"),
                        };
                        let rect = Rect::from_center_size(pos, Vec2::splat(14.5));
                        if let egui::ImageSource::Bytes { uri, bytes } = icon {
                            let pixels = (rect.width() * ui.ctx().pixels_per_point()).ceil() as u32;
                            let img = egui::Image::from_bytes(format!("{uri}/{pixels}.svg"), bytes);
                            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                                img.fit_to_exact_size(rect.size()).load_for_size(ui.ctx(), rect.size())
                            {
                                p_fx.image(
                                    texture.id,
                                    rect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::from_white_alpha((255.0 * alpha * fade) as u8),
                                );
                            }
                        }
                    };
                    if rp < 0.62 {
                        let fade = if rp > 0.54 { (1.0 - (rp - 0.54) / 0.08).clamp(0.0, 1.0) } else { 1.0 };
                        draw_rps_emoji(Pos2::new(gx_a, gy_a), show_a, fade);
                        draw_rps_emoji(Pos2::new(gx_b, gy_b), show_b, fade);
                    }
                    // 胜负揭晓后的双仔联动惩罚（0.54..1.0）：赢家主动出击/欢呼，输家同步压扁躲闪/委屈哆嗦/晕眩晃动
                    if rp >= 0.54 {
                        let pp = ((rp - 0.54) / 0.46).clamp(0.0, 1.0);
                        let pa = ((pp * std::f32::consts::PI).sin().powf(0.45) * 245.0 * alpha) as u8;
                        let ai_live = placed_ai.first().map_or(Pos2::new(anchor[0], anchor[1]), |&(x, y)| Pos2::new(x, y));
                        let (win_p, lose_p) = if a_wins {
                            (Pos2::new(cur_x, cur_y), ai_live)
                        } else {
                            (ai_live, Pos2::new(cur_x, cur_y))
                        };
                        let w_dir = if lose_p.x >= win_p.x { 1.0_f32 } else { -1.0_f32 };
                        let gold = Color32::from_rgba_unmultiplied(250, 204, 21, pa);
                        let pink = Color32::from_rgba_unmultiplied(244, 114, 182, pa);
                        let sky = Color32::from_rgba_unmultiplied(56, 189, 248, pa);
                        // 赢家身侧欢呼星芒（绝不盖在帽子上，避免误以为换帽）
                        for si in 0..2 {
                            let sp = (tf * 2.6 + si as f32 * 0.5) % 1.0;
                            let sx = win_p.x - w_dir * (body_r + 4.5 + si as f32 * 3.5);
                            let sy = (win_p.y - 4.0 - sp * 10.0).max(win.top() + 5.0);
                            let sa = (((1.0 - sp) * pa as f32) as u8).max(20);
                            let scol = if si == 0 {
                                Color32::from_rgba_unmultiplied(250, 204, 21, sa)
                            } else {
                                Color32::from_rgba_unmultiplied(244, 114, 182, sa)
                            };
                            p_fx.line_segment([Pos2::new(sx - 2.6, sy), Pos2::new(sx + 2.6, sy)], egui::Stroke::new(1.1_f32, scol));
                            p_fx.line_segment([Pos2::new(sx, sy - 2.6), Pos2::new(sx, sy + 2.6)], egui::Stroke::new(1.1_f32, scol));
                        }

                        let pair_dist = (win_p.x - lose_p.x).abs();
                        let is_close = pair_dist <= 96.0 && (win_p.y - lose_p.y).abs() <= 36.0;
                        let penalty_kind = (round_idx / 2) % 6;
                        let ly = (lose_p.y - body_r - 2.5).max(win.top() + 7.0);
                        let green = Color32::from_rgba_unmultiplied(74, 222, 128, pa);
                        let cream = Color32::from_rgba_unmultiplied(254, 243, 199, pa);
                        let red = Color32::from_rgba_unmultiplied(239, 68, 68, pa);
                        let kraft = Color32::from_rgba_unmultiplied(196, 154, 108, pa);
                        let kraft_dark = Color32::from_rgba_unmultiplied(120, 82, 48, pa);
                        if is_close {
                            // ── 近距离贴身互动惩罚（6 种，绝不跨岛拉长道具） ──
                            match penalty_kind {
                                0 => {
                                    // 惩罚 1：充气玩具软锤轻敲 + 撞击星芒与小红肿包
                                    let hand = Pos2::new(win_p.x + w_dir * (body_r * 0.72), win_p.y + 1.0);
                                    let impact_t = if pp < 0.24 {
                                        smoothstep(0.0, 0.24, pp)
                                    } else if pp < 0.48 {
                                        1.0 - smoothstep(0.24, 0.48, pp) * 0.35
                                    } else {
                                        0.65 * (1.0 - smoothstep(0.48, 1.0, pp))
                                    };
                                    let raised = Pos2::new(hand.x - w_dir * 4.0, (win_p.y - body_r - 9.0).max(win.top() + 5.0));
                                    let target = Pos2::new(lose_p.x - w_dir * 2.0, (ly + 2.5).max(win.top() + 6.0));
                                    let head_pos = Pos2::new(
                                        lerp(raised.x, target.x, impact_t),
                                        lerp(raised.y, target.y, impact_t) - (impact_t * std::f32::consts::PI).sin() * 5.0,
                                    );
                                    p_fx.line_segment([hand, head_pos], egui::Stroke::new(2.0_f32, gold));
                                    p_fx.rect_filled(Rect::from_center_size(head_pos, Vec2::new(8.2, 5.2)), 1.8, red);
                                    p_fx.rect_filled(Rect::from_center_size(head_pos, Vec2::new(2.4, 5.4)), 0.8, gold);
                                    if pp >= 0.22 && pp <= 0.56 {
                                        let burst = ((pp - 0.22) / 0.34).clamp(0.0, 1.0);
                                        let ba = ((1.0 - burst) * pa as f32) as u8;
                                        let bcol = Color32::from_rgba_unmultiplied(254, 240, 138, ba);
                                        for ray in 0..5 {
                                            let ang = -std::f32::consts::PI * 0.9 + ray as f32 * 0.45;
                                            let r0 = 3.0 + burst * 2.5;
                                            let r1 = 6.5 + burst * 5.5;
                                            p_fx.line_segment(
                                                [Pos2::new(target.x + ang.cos() * r0, target.y + ang.sin() * r0),
                                                 Pos2::new(target.x + ang.cos() * r1, target.y + ang.sin() * r1)],
                                                egui::Stroke::new(1.3_f32, bcol),
                                            );
                                        }
                                    }
                                    if pp >= 0.26 {
                                        let bump_r = 2.6 + (tf * 14.0).sin().abs() * 0.65;
                                        p_fx.circle_filled(Pos2::new(lose_p.x, ly + 1.5), bump_r, Color32::from_rgba_unmultiplied(251, 113, 133, pa));
                                        p_fx.circle_filled(Pos2::new(lose_p.x - 5.5, ly - 1.0), 1.5, gold);
                                        p_fx.circle_filled(Pos2::new(lose_p.x + 5.5, ly - 1.5), 1.3, gold);
                                    }
                                }
                                1 => {
                                    // 惩罚 2：俏皮弹脑门 + 委屈黑线与蓝色大汗滴
                                    let poke_t = (pp * std::f32::consts::PI).sin();
                                    let from_p = Pos2::new(win_p.x + w_dir * (body_r * 0.8), win_p.y - 2.0);
                                    let to_p = Pos2::new(lose_p.x - w_dir * (body_r * 0.6), lose_p.y - 4.0);
                                    let mid_p = Pos2::new(lerp(from_p.x, to_p.x, poke_t), lerp(from_p.y, to_p.y, poke_t) - poke_t * 3.0);
                                    p_fx.circle_filled(mid_p, 2.2, pink);
                                    p_fx.circle_stroke(mid_p, 3.6 + poke_t * 2.0, egui::Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(244, 114, 182, pa / 2)));
                                    let gloom = Color32::from_rgba_unmultiplied(148, 163, 184, pa);
                                    for lx in [-4.5_f32, 0.0, 4.5] {
                                        p_fx.line_segment([Pos2::new(lose_p.x + lx, ly - 3.0), Pos2::new(lose_p.x + lx, ly + 3.2)], egui::Stroke::new(1.25_f32, gloom));
                                    }
                                    let drop_y = (lose_p.y - 6.0 + pp * 9.0).min(win.bottom() - 8.0);
                                    let drop_x = lose_p.x + w_dir * (body_r + 3.0);
                                    p_fx.circle_filled(Pos2::new(drop_x, drop_y), 2.3, sky);
                                    p_fx.circle_filled(Pos2::new(drop_x - 0.6, drop_y - 0.7), 0.75, Color32::from_rgba_unmultiplied(240, 249, 255, pa));
                                }
                                2 => {
                                    // 惩罚 3：额头贴「×」搞笑小便签纸条 + 微晃
                                    let note_y = (lose_p.y - body_r * 0.45).max(win.top() + 8.0);
                                    let note_x = lose_p.x + (tf * 10.0).sin() * 1.2;
                                    let nr = Rect::from_center_size(Pos2::new(note_x, note_y), Vec2::new(9.5, 11.0));
                                    p_fx.rect_filled(nr, 1.4, cream);
                                    p_fx.rect_filled(Rect::from_min_size(nr.min, Vec2::new(9.5, 2.2)), 0.8, red);
                                    p_fx.line_segment([Pos2::new(note_x - 2.3, note_y - 0.8), Pos2::new(note_x + 2.3, note_y + 3.6)], egui::Stroke::new(1.2_f32, red));
                                    p_fx.line_segment([Pos2::new(note_x + 2.3, note_y - 0.8), Pos2::new(note_x - 2.3, note_y + 3.6)], egui::Stroke::new(1.2_f32, red));
                                }
                                3 => {
                                    // 惩罚 4：伸爪挠痒痒波纹 + 笑出粉色小音点
                                    let mx = (win_p.x + lose_p.x) * 0.5;
                                    let my = (win_p.y + lose_p.y) * 0.5;
                                    for i in 0..3 {
                                        let wy = my - 4.0 + i as f32 * 4.0 + (tf * 26.0 + i as f32).sin() * 1.4;
                                        p_fx.line_segment([Pos2::new(mx - 3.5, wy), Pos2::new(mx + 3.5, wy - 1.5)], egui::Stroke::new(1.2_f32, pink));
                                    }
                                    for k in 0..3 {
                                        let lift = ((tf * 3.0 + k as f32 * 0.33) % 1.0) * 10.0;
                                        let lx = lose_p.x + (k as f32 - 1.0) * 6.5;
                                        p_fx.circle_filled(Pos2::new(lx, (ly - lift).max(win.top() + 5.0)), 1.6, pink);
                                    }
                                }
                                4 => {
                                    // 惩罚 5：递酸柠檬 + 酸爽波纹
                                    let lemon_t = smoothstep(0.0, 0.35, pp);
                                    let lmx = lerp(win_p.x + w_dir * (body_r + 2.0), lose_p.x - w_dir * (body_r + 2.0), lemon_t);
                                    let lmy = lerp(win_p.y, lose_p.y - 1.0, lemon_t);
                                    p_fx.add(egui::epaint::EllipseShape::filled(Pos2::new(lmx, lmy), Vec2::new(4.2, 3.1), gold));
                                    p_fx.circle_filled(Pos2::new(lmx + w_dir * 2.2, lmy - 3.0), 1.4, green);
                                    if pp >= 0.35 {
                                        for k in 0..2 {
                                            let sx = lose_p.x + (if k == 0 { -1.0 } else { 1.0 }) * (body_r + 4.0);
                                            let sy = lose_p.y - 3.0 + (tf * 22.0 + k as f32).sin() * 2.5;
                                            p_fx.circle_stroke(Pos2::new(sx, sy), 2.2, egui::Stroke::new(1.0_f32, gold));
                                        }
                                    }
                                }
                                _ => {
                                    // 惩罚 6：赢家撒彩色礼花庆祝 + 输家晕乎乎头顶 3 颗金星转圈
                                    for ci in 0..4 {
                                        let ang = -std::f32::consts::PI * 0.85 + ci as f32 * 0.55;
                                        let dist = 7.0 + pp * 10.0;
                                        let cx_p = win_p.x + ang.cos() * dist;
                                        let cy_p = (win_p.y - 6.0 + ang.sin() * dist + pp * 4.0).clamp(win.top() + 5.0, win.bottom() - 6.0);
                                        let ccol = match ci % 3 { 0 => gold, 1 => pink, _ => sky };
                                        p_fx.circle_filled(Pos2::new(cx_p, cy_p), 1.6, ccol);
                                    }
                                    for si in 0..3 {
                                        let ang = tf * 7.5 + si as f32 * (std::f32::consts::TAU / 3.0);
                                        let sx = lose_p.x + ang.cos() * 8.5;
                                        let sy = (ly + ang.sin() * 2.6).max(win.top() + 5.0);
                                        p_fx.circle_filled(Pos2::new(sx, sy), 2.0, gold);
                                        p_fx.circle_filled(Pos2::new(sx, sy), 0.9, Color32::from_rgba_unmultiplied(255, 255, 255, pa));
                                    }
                                }
                            }
                        } else {
                            // ── 远距离隔空/自罚惩罚（6 种，绝不违背空间逻辑画跨岛木棍） ──
                            match penalty_kind {
                                0 => {
                                    // 远程 1：隔空高弧抛小雪球（飞越岛体顶部）命中起小红肿包
                                    let fly = (pp / 0.45).clamp(0.0, 1.0);
                                    if pp < 0.52 {
                                        let start = Pos2::new(win_p.x + w_dir * 4.0, (win_p.y - body_r).max(win.top() + 8.0));
                                        let end = Pos2::new(lose_p.x, (ly + 3.0).max(win.top() + 8.0));
                                        let arc_h = (win_p.y - win.top() - 8.0).clamp(14.0, 32.0);
                                        let bx = lerp(start.x, end.x, fly);
                                        let by = (lerp(start.y, end.y, fly) - (fly * std::f32::consts::PI).sin() * arc_h).max(win.top() + 4.0);
                                        for tr in 1..=3 {
                                            let tfly = (fly - tr as f32 * 0.08).max(0.0);
                                            let tx = lerp(start.x, end.x, tfly);
                                            let ty = (lerp(start.y, end.y, tfly) - (tfly * std::f32::consts::PI).sin() * arc_h).max(win.top() + 4.0);
                                            p_fx.circle_filled(Pos2::new(tx, ty), 1.4 - tr as f32 * 0.25, Color32::from_rgba_unmultiplied(226, 232, 240, pa / (tr as u8 + 1)));
                                        }
                                        p_fx.circle_filled(Pos2::new(bx, by), 3.3, Color32::from_rgba_unmultiplied(248, 250, 252, pa));
                                    }
                                    if pp >= 0.42 {
                                        let burst = ((pp - 0.42) / 0.30).clamp(0.0, 1.0);
                                        if burst < 1.0 {
                                            for ray in 0..5 {
                                                let ang = ray as f32 * (std::f32::consts::TAU / 5.0) + 0.3;
                                                p_fx.circle_filled(
                                                    Pos2::new(lose_p.x + ang.cos() * (3.0 + burst * 8.0), (ly + 2.0 + ang.sin() * (2.5 + burst * 6.0)).max(win.top() + 5.0)),
                                                    1.4,
                                                    Color32::from_rgba_unmultiplied(241, 245, 249, ((1.0 - burst) * pa as f32) as u8),
                                                );
                                            }
                                        }
                                        p_fx.circle_filled(Pos2::new(lose_p.x, ly + 1.5), 2.5, Color32::from_rgba_unmultiplied(251, 113, 133, pa));
                                    }
                                }
                                1 => {
                                    // 远程 2：输家头顶专属小乌云 + 小雨丝 + 迷你闪电
                                    let cy_c = (ly - 5.5).max(win.top() + 5.5);
                                    let cloud = Color32::from_rgba_unmultiplied(100, 116, 139, pa);
                                    p_fx.circle_filled(Pos2::new(lose_p.x - 4.5, cy_c + 1.0), 4.0, cloud);
                                    p_fx.circle_filled(Pos2::new(lose_p.x + 4.5, cy_c + 1.0), 3.6, cloud);
                                    p_fx.circle_filled(Pos2::new(lose_p.x, cy_c - 1.0), 4.6, cloud);
                                    for rx in [-4.0_f32, 0.0, 4.0] {
                                        let fall = ((tf * 5.0 + rx * 0.15) % 1.0) * 6.0;
                                        p_fx.line_segment(
                                            [Pos2::new(lose_p.x + rx, cy_c + 3.5 + fall), Pos2::new(lose_p.x + rx - 1.0, cy_c + 6.5 + fall)],
                                            egui::Stroke::new(1.1_f32, sky),
                                        );
                                    }
                                    if (tf * 6.0).sin() > 0.65 {
                                        p_fx.line_segment([Pos2::new(lose_p.x + 1.0, cy_c + 2.5), Pos2::new(lose_p.x - 1.5, cy_c + 6.5)], egui::Stroke::new(1.4_f32, gold));
                                        p_fx.line_segment([Pos2::new(lose_p.x - 1.5, cy_c + 6.5), Pos2::new(lose_p.x + 1.0, cy_c + 6.5)], egui::Stroke::new(1.4_f32, gold));
                                        p_fx.line_segment([Pos2::new(lose_p.x + 1.0, cy_c + 6.5), Pos2::new(lose_p.x - 0.8, cy_c + 10.0)], egui::Stroke::new(1.4_f32, gold));
                                    }
                                }
                                2 => {
                                    // 远程 3：输家原地罚站高举迷你木牌（红叉 ×）+ 委屈汗滴
                                    let sy_p = (ly - 4.0).max(win.top() + 7.0);
                                    let board = Rect::from_center_size(Pos2::new(lose_p.x, sy_p), Vec2::new(13.0, 9.5));
                                    p_fx.line_segment([Pos2::new(lose_p.x, sy_p + 4.5), Pos2::new(lose_p.x, lose_p.y - body_r + 2.0)], egui::Stroke::new(1.5_f32, kraft_dark));
                                    p_fx.rect_filled(board, 1.8, cream);
                                    p_fx.rect_stroke(board, 1.8, egui::Stroke::new(1.0_f32, kraft_dark), egui::StrokeKind::Outside);
                                    p_fx.line_segment([Pos2::new(lose_p.x - 2.8, sy_p - 2.3), Pos2::new(lose_p.x + 2.8, sy_p + 2.3)], egui::Stroke::new(1.4_f32, red));
                                    p_fx.line_segment([Pos2::new(lose_p.x + 2.8, sy_p - 2.3), Pos2::new(lose_p.x - 2.8, sy_p + 2.3)], egui::Stroke::new(1.4_f32, red));
                                    p_fx.circle_filled(Pos2::new(lose_p.x + body_r + 3.0, lose_p.y - 4.0 + pp * 5.0), 2.0, sky);
                                }
                                3 => {
                                    // 远程 4：输家原地深蹲汗珠飞溅 + 赢家对面挥星计数
                                    for side in [-1.0_f32, 1.0] {
                                        let sp = (tf * 3.8 + if side > 0.0 { 0.4 } else { 0.0 }) % 1.0;
                                        let dx = lose_p.x + side * (body_r + 2.5 + sp * 5.0);
                                        let dy = (lose_p.y - 4.0 - (sp * std::f32::consts::PI).sin() * 5.0).max(win.top() + 5.0);
                                        p_fx.circle_filled(Pos2::new(dx, dy), 1.8, sky);
                                    }
                                    for ci in 0..2 {
                                        let sp = (tf * 3.0 + ci as f32 * 0.5) % 1.0;
                                        let cx_p = win_p.x + (ci as f32 - 0.5) * 14.0;
                                        let cy_p = (win_p.y - body_r - sp * 7.0).max(win.top() + 5.0);
                                        p_fx.circle_filled(Pos2::new(cx_p, cy_p), 1.5, gold);
                                    }
                                }
                                4 => {
                                    // 远程 5：输家头顶晃晃悠悠平衡一颗小橘子 + 紧张小汗滴
                                    let ox = lose_p.x + (tf * 7.5).sin() * 2.2;
                                    let oy = (ly - 1.5).max(win.top() + 5.5);
                                    p_fx.circle_filled(Pos2::new(ox, oy), 3.6, Color32::from_rgba_unmultiplied(249, 115, 22, pa));
                                    p_fx.circle_filled(Pos2::new(ox - 1.0, oy - 1.1), 1.0, Color32::from_rgba_unmultiplied(254, 215, 170, pa));
                                    p_fx.circle_filled(Pos2::new(ox + 0.8, oy - 3.6), 1.3, green);
                                    p_fx.circle_filled(Pos2::new(lose_p.x - body_r - 2.5, lose_p.y - 2.0 + pp * 4.5), 1.7, sky);
                                }
                                _ => {
                                    // 远程 6：输家害羞套上牛皮纸小袋子（带圆眼小孔）
                                    let bag_w = (body_r * 1.9).clamp(15.0, 22.0);
                                    let bag_h = (body_r * 1.55).clamp(13.0, 19.0);
                                    let bx = lose_p.x + (tf * 9.0).sin() * 1.0;
                                    let by = (lose_p.y - 2.0).max(win.top() + bag_h * 0.5 + 2.0);
                                    let bag = Rect::from_center_size(Pos2::new(bx, by), Vec2::new(bag_w, bag_h));
                                    p_fx.rect_filled(bag, 2.0, kraft);
                                    p_fx.rect_stroke(bag, 2.0, egui::Stroke::new(0.9_f32, kraft_dark), egui::StrokeKind::Inside);
                                    p_fx.circle_filled(Pos2::new(bx - 3.0, by - 0.5), 1.5, Color32::from_rgba_unmultiplied(30, 22, 16, pa));
                                    p_fx.circle_filled(Pos2::new(bx + 3.0, by - 0.5), 1.5, Color32::from_rgba_unmultiplied(30, 22, 16, pa));
                                }
                            }
                        }
                    }
                } else if tea_clink {
                    let tp = ((cycle - 48.0) / 7.0).clamp(0.0, 1.0);
                    let ta = ((tp * std::f32::consts::PI).sin() * 235.0 * alpha) as u8;
                    let cup_col = Color32::from_rgba_unmultiplied(254, 240, 138, ta);
                    let tea_col = Color32::from_rgba_unmultiplied(217, 119, 6, ta);
                    for &(tx, ty) in &[(cur_x + if anchor[0] >= cur_x { 11.0 } else { -11.0 }, cur_y + 2.0), (anchor[0] + if cur_x >= anchor[0] { 11.0 } else { -11.0 }, anchor[1] + 2.0)] {
                        let cr = Rect::from_center_size(Pos2::new(tx, ty), Vec2::new(8.5, 9.5));
                        p_fx.rect_filled(cr, 2.0, cup_col);
                        p_fx.rect_filled(Rect::from_center_size(Pos2::new(tx, ty - 2.2), Vec2::new(6.8, 2.6)), 1.0, tea_col);
                        p_fx.circle_filled(Pos2::new(tx, (ty - 8.0 - (tf * 2.0).sin().abs() * 3.0).max(win.top() + 8.0)), 1.6, Color32::from_rgba_unmultiplied(255, 255, 255, ta / 2));
                    }
                } else if sync_stretch {
                    // 仅保留同步伸懒腰动作姿态，不在双仔头顶叠加文字
                } else if wish_meteor {
                    let mp = ((cycle - 76.0) / 7.0).clamp(0.0, 1.0);
                    let mid_x = (cur_x + anchor[0]) * 0.5;
                    let sky_y = (cur_y.min(anchor[1]) - 22.0).max(win.top() + 8.0);
                    // 仅在双仔所在一侧的岛外空白天区划过一颗纤细流星，绝不穿过岛体文字或戳出胶囊边缘
                    let on_left = mid_x < panel.center().x;
                    let (zone_l, zone_r) = if on_left {
                        (win.left() + 10.0, (panel.left() - 8.0).max(win.left() + 10.0))
                    } else {
                        ((panel.right() + 8.0).min(win.right() - 10.0), win.right() - 10.0)
                    };
                    if zone_r - zone_l >= 34.0 && mp >= 0.14 && mp <= 0.56 {
                        let sp = ((mp - 0.14) / 0.42).clamp(0.0, 1.0);
                        let span_l = (mid_x - 18.0).clamp(zone_l + 6.0, zone_r - 28.0);
                        let span_r = (span_l + 24.0).min(zone_r - 6.0);
                        let (mx, dir) = if on_left {
                            (lerp(span_l, span_r, sp), Vec2::new(-14.0, -3.8))
                        } else {
                            (lerp(span_r, span_l, sp), Vec2::new(14.0, -3.8))
                        };
                        let my = (sky_y - 3.0 + sp * 7.5).clamp(win.top() + 6.0, win.bottom() - 18.0);
                        let ma_f = (sp * std::f32::consts::PI).sin() * alpha;
                        // 渐细渐隐 4 段尾迹（从尾端 0.5px 过渡到星核前 1.4px，始终朝外不触碰岛体）
                        for seg in 0..4 {
                            let t0 = seg as f32 / 4.0;
                            let t1 = (seg + 1) as f32 / 4.0;
                            let seg_a = (((1.0 - t0).powf(1.7) * 165.0) * ma_f) as u8;
                            let seg_w = 1.45 - t0 * 0.95;
                            p_fx.line_segment(
                                [Pos2::new(mx + dir.x * t0, my + dir.y * t0), Pos2::new(mx + dir.x * t1, my + dir.y * t1)],
                                egui::Stroke::new(seg_w, Color32::from_rgba_unmultiplied(186, 230, 253, seg_a)),
                            );
                        }
                        // 柔和星晕 + 十字星芒 + 亮白星核
                        p_fx.circle_filled(Pos2::new(mx, my), 4.2, Color32::from_rgba_unmultiplied(254, 240, 138, (55.0 * ma_f) as u8));
                        let ray_col = Color32::from_rgba_unmultiplied(255, 251, 235, (210.0 * ma_f) as u8);
                        p_fx.line_segment([Pos2::new(mx - 3.6, my), Pos2::new(mx + 3.6, my)], egui::Stroke::new(0.9_f32, ray_col));
                        p_fx.line_segment([Pos2::new(mx, my - 3.6), Pos2::new(mx, my + 3.6)], egui::Stroke::new(0.9_f32, ray_col));
                        p_fx.circle_filled(Pos2::new(mx, my), 1.6, Color32::from_rgba_unmultiplied(255, 253, 240, (245.0 * ma_f) as u8));
                    }
                    // 许愿微光星芒（轻柔漂浮在双仔头顶附近，不侵占岛体）
                    if mp >= 0.42 && mp <= 0.95 {
                        let wp = ((mp - 0.42) / 0.53).clamp(0.0, 1.0);
                        let wa_f = (wp * std::f32::consts::PI).sin() * alpha;
                        for &(sx, sy_off, phase) in &[(cur_x - 8.0, -17.0, 0.0_f32), (anchor[0] + 8.0, -19.0, 1.8_f32)] {
                            let tw = 0.55 + 0.45 * (tf * 6.0 + phase).sin().abs();
                            let sa = (205.0 * wa_f * tw) as u8;
                            let sy = (cur_y.min(anchor[1]) + sy_off - wp * 3.5).max(win.top() + 6.0);
                            if panel.expand(3.0).contains(Pos2::new(sx, sy)) {
                                continue;
                            }
                            let sc = Color32::from_rgba_unmultiplied(254, 240, 138, sa);
                            p_fx.line_segment([Pos2::new(sx - 2.6, sy), Pos2::new(sx + 2.6, sy)], egui::Stroke::new(0.85_f32, sc));
                            p_fx.line_segment([Pos2::new(sx, sy - 2.6), Pos2::new(sx, sy + 2.6)], egui::Stroke::new(0.85_f32, sc));
                            p_fx.circle_filled(Pos2::new(sx, sy), 1.0, Color32::from_rgba_unmultiplied(255, 255, 255, sa));
                        }
                    }
                }
                // 拖拽贴贴彩蛋（间距 < 36px）：双仔靠在一起冒粉红小爱心或共享小饼干，完全在紧凑区域内
                if cuddle_mode {
                    let mx = (cur_x + anchor[0]) * 0.5;
                    let my = (cur_y.min(anchor[1]) - 14.0).max(win.top() + 7.0);
                    let cp = (tf * 0.85) % 1.0;
                    let ca = ((cp * std::f32::consts::PI).sin() * 225.0 * alpha) as u8;
                    if ((self.t / 12.0) as u64) % 2 == 0 {
                        let hy = (my - cp * 5.0).max(win.top() + 6.0);
                        p_fx.circle_filled(Pos2::new(mx - 1.5, hy), 1.8, Color32::from_rgba_unmultiplied(244, 114, 182, ca));
                        p_fx.circle_filled(Pos2::new(mx + 1.5, hy), 1.8, Color32::from_rgba_unmultiplied(244, 114, 182, ca));
                        p_fx.circle_filled(Pos2::new(mx, hy + 1.6), 1.6, Color32::from_rgba_unmultiplied(251, 113, 133, ca));
                    } else {
                        let cy_s = (cur_y + anchor[1]) * 0.5 + 3.0;
                        p_fx.circle_filled(Pos2::new(mx, cy_s), 3.2, Color32::from_rgba_unmultiplied(217, 155, 84, ca));
                        p_fx.circle_filled(Pos2::new(mx - 1.0, cy_s - 0.8), 0.8, Color32::from_rgba_unmultiplied(92, 51, 23, ca));
                        p_fx.circle_filled(Pos2::new(mx + 1.1, cy_s + 0.7), 0.8, Color32::from_rgba_unmultiplied(92, 51, 23, ca));
                    }
                }
                // 远距离分居纸飞机传纸条（间距 > 140px）：沿岛体上缘已有窗区轻盈滑翔，零额外鼠标拦截
                if paper_plane_mode {
                    let pp = ((cycle - 14.0) / 5.0).clamp(0.0, 1.0);
                    let px = lerp(cur_x, anchor[0], pp);
                    let py = (panel.top() + 5.0 - (pp * std::f32::consts::PI).sin() * 4.5).max(win.top() + 5.0);
                    let pa = ((pp * std::f32::consts::PI).sin() * 235.0 * alpha) as u8;
                    let dir = if anchor[0] >= cur_x { 1.0_f32 } else { -1.0_f32 };
                    let plane_pts = vec![
                        Pos2::new(px + dir * 6.0, py),
                        Pos2::new(px - dir * 5.0, py - 3.2),
                        Pos2::new(px - dir * 4.5, py + 3.2),
                    ];
                    p_fx.add(egui::Shape::convex_polygon(
                        plane_pts,
                        Color32::from_rgba_unmultiplied(240, 249, 255, pa),
                        egui::Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(56, 189, 248, pa)),
                    ));
                    p_fx.line_segment(
                        [Pos2::new(px + dir * 5.5, py), Pos2::new(px - dir * 4.2, py + 0.4)],
                        egui::Stroke::new(0.75_f32, Color32::from_rgba_unmultiplied(125, 211, 252, pa)),
                    );
                }
                // 低电量且双仔靠近时（<68px）连接迷你能量充电线
                if _env.battery.is_some_and(|b| b <= 20) && !_env.charging && buddies_dist < 68.0 {
                    let p0 = Pos2::new(cur_x, cur_y + 3.0);
                    let p1 = Pos2::new(anchor[0], anchor[1] + 3.0);
                    let mid = Pos2::new((p0.x + p1.x) * 0.5, (p0.y + p1.y) * 0.5 + 5.0);
                    let pulse = (tf * 6.0).sin() * 0.5 + 0.5;
                    let ca = (135.0 + pulse * 100.0) as u8;
                    p_fx.add(egui::Shape::line(
                        vec![p0, mid, p1],
                        egui::Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(74, 222, 128, ca)),
                    ));
                }
                // 完工瞬间近距离击掌欢呼
                if celebrating && buddies_dist < 64.0 {
                    let mx = (cur_x + anchor[0]) * 0.5;
                    let my = (cur_y.min(anchor[1]) - 16.0 - (tf * 10.0).sin().abs() * 3.0).max(win.top() + 8.0);
                    let ha = (225.0 * alpha) as u8;
                    p_fx.text(Pos2::new(mx, my), egui::Align2::CENTER_CENTER, "✋", egui::FontId::proportional(10.5), Color32::from_rgba_unmultiplied(254, 240, 138, ha));
                }
                // 报错拍拍肩暖心安慰波纹（柔和珊瑚粉爱心从岛仔飘向触发报错的 AI 仔）
                if self.t < self.pet_interact.ai_comfort_until {
                    let rem = (self.pet_interact.ai_comfort_until - self.t) as f32;
                    let p_c = (1.0 - rem / 4.8).clamp(0.0, 1.0);
                    let err_t = self.pet_interact.ai_comfort_target_pos.unwrap_or(anchor);
                    for wi in 0..2 {
                        let wp = (p_c * 1.6 + wi as f32 * 0.45) % 1.0;
                        let hx = lerp(cur_x, err_t[0], wp);
                        let hy = (lerp(cur_y, err_t[1], wp) - (wp * std::f32::consts::PI).sin() * 10.0).max(win.top() + 7.0);
                        let ha = ((wp * std::f32::consts::PI).sin() * 220.0 * alpha) as u8;
                        p_fx.circle_filled(Pos2::new(hx - 1.4, hy), 1.7, Color32::from_rgba_unmultiplied(251, 113, 133, ha));
                        p_fx.circle_filled(Pos2::new(hx + 1.4, hy), 1.7, Color32::from_rgba_unmultiplied(251, 113, 133, ha));
                        p_fx.circle_filled(Pos2::new(hx, hy + 1.6), 1.6, Color32::from_rgba_unmultiplied(253, 164, 175, ha));
                    }
                }
                let safe_top = win.top() + 5.5;
                if celebrating {
                    let s_a = (((tf * 7.0).sin().abs()) * 230.0 * alpha) as u8;
                    p_fx.circle_filled(Pos2::new(cur_x - 14.0, (cur_y - 9.0).max(safe_top)), 1.7, Color32::from_rgba_unmultiplied(253, 224, 71, s_a));
                    p_fx.circle_filled(Pos2::new(cur_x + 14.0, (cur_y - 10.0).max(safe_top)), 1.5, Color32::from_rgba_unmultiplied(56, 189, 248, s_a));
                    p_fx.circle_filled(Pos2::new(cur_x - 13.0, (cur_y + 1.0).max(safe_top)), 1.4, Color32::from_rgba_unmultiplied(244, 114, 182, s_a));
                } else if greeting_wave {
                    let p_t = ((cycle - 20.0) / 5.0).clamp(0.0, 1.0);
                    let lift = p_t * 5.0;
                    let hy = (cur_y - 10.0 - lift).max(safe_top);
                    let a_p = ((p_t * std::f32::consts::PI).sin() * 215.0 * alpha) as u8;
                    p_fx.circle_filled(Pos2::new(cur_x - 13.5, hy), 1.6, Color32::from_rgba_unmultiplied(244, 114, 182, a_p));
                    p_fx.circle_filled(Pos2::new(cur_x - 10.7, hy), 1.6, Color32::from_rgba_unmultiplied(244, 114, 182, a_p));
                }
            }
        }
        // 多显示器跨屏巡逻轻胶囊：在副屏停留 >= 1.2 秒后锁存 5 秒（光标回主屏点击期间不消失）
        if !cfg!(test) && alpha > 0.35 {
            if let Some((target_id, offer_dir, expires_at)) = self.pet_interact.cross_screen_offer.clone() {
                if self.t < expires_at {
                    let to_right = offer_dir > 0.0;
                    let lbl = if to_right { "切到副屏 →" } else { "← 切到副屏" };
                    let bw = 74.0_f32;
                    let bh = 20.0_f32;
                    let bx0 = (cur_x - bw * 0.5).clamp(win.left() + 6.0, (win.right() - bw - 6.0).max(win.left() + 6.0));
                    let by0 = (cur_y + body_r + 7.0).min(win.bottom() - bh - 4.0);
                    let cs_rect = Rect::from_min_size(Pos2::new(bx0, by0), Vec2::new(bw, bh));
                    self.outside_pet_bubble_rect = Some(match self.outside_pet_bubble_rect {
                        Some(r) => r.union(cs_rect.expand(4.0)),
                        None => cs_rect.expand(4.0),
                    });
                    let p_cs = ui.painter().with_clip_rect(win.expand(40.0));
                    let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
                    self.paint_card_body_themed(&p_cs, cs_rect, 10.0, feather, alpha, win, false, false);
                    p_cs.rect_stroke(cs_rect.shrink(0.5), 9.5, egui::Stroke::new(0.85_f32, Color32::from_rgba_unmultiplied(56, 189, 248, (145.0 * alpha) as u8)), egui::StrokeKind::Inside);
                    let ink = self.skin_palette().map_or(theme::WHITE, |p| Color32::from_rgb(p.ink[0], p.ink[1], p.ink[2]));
                    p_cs.text(cs_rect.center(), egui::Align2::CENTER_CENTER, lbl, theme::font(8.8, theme::W::Semibold), ink);
                    let mut cscard = Card::new(ui, cs_rect.min, win.expand(40.0)).faded(alpha);
                    cscard.live = true;
                    let hit = cscard
                        .hit(0.0, 0.0, bw, bh, "cross-screen-patrol-btn")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if hit.hovered() {
                        self.pet_interact.cross_screen_offer = Some((target_id.clone(), offer_dir, (self.t + 1.5).max(expires_at)));
                    }
                    if hit.clicked() {
                        self.settings.display_id = target_id;
                        self.settings.save();
                        self.crossed_at = self.t;
                        self.center_locked = false;
                        self.pet_interact.dragged_pos = None;
                        self.pet_interact.dragging = false;
                        self.pet_interact.cross_screen_offer = None;
                        self.pet_interact.cross_screen_stay_secs = 0.0;
                        self.pet_interact.cross_screen_dir = 0.0;
                        self.pet.react(PetState::Happy);
                        self.say("岛仔已切换到副屏");
                    }
                } else {
                    self.pet_interact.cross_screen_offer = None;
                }
            }
        }
        let pet_budget = self.current_power_budget(
            _env,
            self.open
                || free_drag_active
                || self.pet_interact.ai_buddy_dragging
                || tour_outside_active,
        );
        if let Some(ms) = pet_budget.ambient_repaint_ms {
            let fps_120 = crate::auralsle_ai_status::config::get().fps_120;
            let min_ms = if self.pet_interact.forced_sleep || self.pet.state == PetState::Sleeping {
                100
            } else if fps_120 {
                8
            } else {
                16
            };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(ms.max(min_ms)));
        }
    }

    /// 剪贴板时间/链接/报错/万能秒算/跨端 URL 智能胶囊（Foreground 独立层、明确「打开」按钮、高不透明主题底、零白边、零阴影）。
    pub(crate) fn draw_clip_smart_pill(&mut self, ui: &egui::Ui, win: Rect, panel: Rect) {
        if self.pet_interact.clip_smart_kind == 0 || self.t >= self.pet_interact.clip_smart_until {
            return;
        }
        // 折叠态已由顶部「跨端链接卫星岛」直观呈现，避免下方再出现重复胶囊
        if self.pet_interact.clip_smart_kind == 7 && !self.open && !self.side() && self.satellite_rect.is_some() {
            return;
        }
        let kind = self.pet_interact.clip_smart_kind;
        let is_url_kind = matches!(kind, 1 | 7);
        let (raw_label, swatch_rgb): (String, Option<[u8; 3]>) = match kind {
            1 | 7 if !self.pet_interact.clip_smart_label.is_empty() => {
                (self.pet_interact.clip_smart_label.clone(), None)
            }
            1 => ("🔗 打开刚复制的链接".to_owned(), None),
            2 => ("📅 一键转为待办".to_owned(), None),
            4 => ("🌐 点我快捷翻译".to_owned(), None),
            5 => ("🧠 点我代码解释".to_owned(), None),
            6 => (self.pet_interact.clip_smart_label.clone(), self.pet_interact.clip_smart_color),
            7 => ("🔗 跨端链接接力".to_owned(), None),
            _ => ("🛠 丢给 AI 排查报错".to_owned(), None),
        };
        let (bg_c, _, hov_c, ink) = self.pet_menu_theme_colors();
        let acc = crate::auralsle_ai_status::plugins::active_accent_color();
        let font_id = theme::font(9.6, theme::W::Semibold);
        let left_pad = if swatch_rgb.is_some() { 24.0 } else { 12.0 };
        let open_w = if is_url_kind { 40.0_f32 } else { 0.0_f32 };
        let close_w = 24.0_f32;
        let max_pill_w = (win.width() - 24.0).clamp(180.0, 340.0);
        let max_text_w = (max_pill_w - left_pad - open_w - close_w - 10.0).max(60.0);
        let mut label = raw_label.clone();
        let mut text_w = ui.painter().layout_no_wrap(label.clone(), font_id.clone(), ink).size().x;
        if text_w > max_text_w {
            let mut chars: Vec<char> = raw_label.chars().collect();
            while !chars.is_empty() {
                chars.pop();
                let cand = format!("{}…", chars.iter().collect::<String>());
                let w = ui.painter().layout_no_wrap(cand.clone(), font_id.clone(), ink).size().x;
                if w <= max_text_w {
                    label = cand;
                    text_w = w;
                    break;
                }
            }
        }
        let ph = 28.0_f32;
        let pw = (left_pad + text_w + 10.0 + open_w + close_w).clamp(112.0, max_pill_w);
        let px0 = (panel.center().x - pw * 0.5).clamp(win.left() + 8.0, (win.right() - pw - 8.0).max(win.left() + 8.0));
        let py0 = if self.settings.dock == model::Dock::Bottom {
            (panel.top().min(win.bottom() - 10.0) - ph - 8.0).max(win.top() + 4.0)
        } else {
            (panel.bottom().max(win.top() + 10.0) + 8.0).min(win.bottom() - ph - 4.0)
        };
        let pill_rect = Rect::from_min_size(Pos2::new(px0, py0), Vec2::new(pw, ph));
        let rad = ph * 0.5;
        self.clip_smart_pill_rect = Some(pill_rect);
        self.pet_bubble_glass_rects.push((pill_rect, rad));

        let solid_base = Color32::from_rgba_unmultiplied(bg_c.r(), bg_c.g(), bg_c.b(), bg_c.a().max(246));
        let p_sp = ui.painter().with_clip_rect(pill_rect.expand(4.0));
        let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
        // 直接绘制于主 ui.painter() 并由 keep_colors 保护（对齐 toast_layer，避免独立 Area 被材质/裁剪层遮挡），零白边、零阴影
        shape::fill_pill(&p_sp, pill_rect, rad, solid_base, feather);
        let act_r = Rect::from_min_size(pill_rect.min, Vec2::new(pw - close_w, ph));
        let close_r = Rect::from_min_size(Pos2::new(pill_rect.left() + pw - close_w, pill_rect.top()), Vec2::new(close_w, ph));
        let act_hit = ui
            .interact(act_r, egui::Id::new("clip-smart-pill-act"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let close_hit = ui
            .interact(close_r, egui::Id::new("clip-smart-pill-close"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if act_hit.hovered() && !is_url_kind {
            shape::fill_pill(&p_sp, act_r, rad, hov_c.gamma_multiply(0.55), feather);
        }
        if is_url_kind {
            let ob_r = Rect::from_min_size(
                Pos2::new(pill_rect.right() - close_w - open_w + 2.0, pill_rect.top() + 4.0),
                Vec2::new(open_w - 4.0, ph - 8.0),
            );
            let ob_fill = if act_hit.hovered() {
                Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 240)
            } else {
                Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 210)
            };
            shape::fill_pill(&p_sp, ob_r, (ph - 8.0) * 0.5, ob_fill, feather);
            p_sp.text(ob_r.center(), egui::Align2::CENTER_CENTER, "打开", theme::font(9.2, theme::W::Bold), Color32::WHITE);
        }
        if close_hit.hovered() {
            p_sp.circle_filled(Pos2::new(pill_rect.left() + pw - 12.0, pill_rect.top() + ph * 0.5), 8.0, hov_c);
        }
        let tx_x = if let Some([r, g, b]) = swatch_rgb {
            p_sp.circle_filled(Pos2::new(pill_rect.left() + 13.0, pill_rect.top() + ph * 0.5), 5.0, Color32::from_rgb(r, g, b));
            pill_rect.left() + left_pad
        } else {
            pill_rect.left() + left_pad
        };
        p_sp.text(Pos2::new(tx_x, pill_rect.top() + ph * 0.5), egui::Align2::LEFT_CENTER, &label, font_id, ink);
        p_sp.text(
            Pos2::new(pill_rect.left() + pw - 12.0, pill_rect.top() + ph * 0.5 - 0.5),
            egui::Align2::CENTER_CENTER,
            "×",
            theme::font(10.5, theme::W::Bold),
            ink.gamma_multiply(if close_hit.hovered() { 0.95 } else { 0.62 }),
        );
        let close_clicked = close_hit.clicked();
        let act_clicked = act_hit.clicked();
        if close_clicked {
            self.pet_interact.clip_smart_until = 0.0;
            self.pet_interact.clip_smart_kind = 0;
        } else if act_clicked {
            let txt = self.pet_interact.clip_smart_text.clone();
            self.pet_interact.clip_smart_until = 0.0;
            self.pet_interact.clip_smart_kind = 0;
            match kind {
                1 | 7 => {
                    let url = crate::clipboard::extract_first_url(&txt)
                        .unwrap_or_else(|| txt.split_whitespace().next().unwrap_or(&txt).to_owned());
                    #[cfg(windows)]
                    unsafe {
                        use windows::core::{w, PCWSTR};
                        use windows::Win32::UI::Shell::ShellExecuteW;
                        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                        let mut wide: Vec<u16> = url.encode_utf16().collect();
                        wide.push(0);
                        let _ = ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                    }
                    #[cfg(not(windows))]
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    self.pet.react(PetState::Happy);
                }
                6 => {
                    ui.ctx().copy_text(txt);
                    self.say("已复制换算结果");
                    self.pet.react(PetState::Happy);
                }
                2 => {
                    let summary: String = txt.lines().next().unwrap_or(&txt).trim().chars().take(48).collect();
                    if !summary.is_empty() {
                        self.todo_first = 0;
                        self.todos.items.insert(0, model::TodoItem::new(summary.clone()));
                        self.todos.save();
                        self.pet.react(PetState::Happy);
                        self.pet_interact.show_bubble(
                            format!("已一键加入待办：{}", summary),
                            crate::pet_interact::BubbleAction::None,
                            3.6,
                            self.t,
                        );
                    }
                }
                4 => {
                    self.open_translate_with_text(txt, crate::translation::chat::TranslationMode::Translate);
                    self.pet.react(PetState::Happy);
                }
                5 => {
                    self.open_translate_with_text(txt, crate::translation::chat::TranslationMode::ExplainCode);
                    self.pet.react(PetState::Happy);
                }
                _ => {
                    let cfg = crate::auralsle_ai_status::config::get();
                    let prompt = format!("请帮我分析并修复下面这段报错：\n```\n{}\n```", txt);
                    ui.ctx().copy_text(prompt);
                    let mut focused_ai = false;
                    if let Some(first) = crate::auralsle_ai_status::aora_face::active_ai_buddy_entries(&cfg).first() {
                        focused_ai = crate::agent::focus::focus_agent_window(
                            &first.harness,
                            first.pid,
                            &first.project,
                            first.cwd.as_deref(),
                        );
                    }
                    self.pet.react(PetState::Happy);
                    let msg = if focused_ai {
                        "报错排查提示词已复制并切回 AI 窗口，Ctrl+V 即可发送 ⚡"
                    } else {
                        "报错排查提示词已复制到剪贴板，Ctrl+V 发给 AI 吧 ⚡"
                    };
                    self.pet_interact.show_bubble(crate::locale::tx(msg), crate::pet_interact::BubbleAction::None, 3.8, self.t);
                }
            }
        }
    }

}
