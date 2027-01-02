//! Agent 折叠态徽标、横幅内联审批/提问、展开态详情与多问题表单、以及设置 Tab 12 (`Agent`) 界面
//! （1:1 移植自 BrimDeck `MainWindow.AgentStrip.cs`, `MainWindow.NoticeSessions.cs`,
//! `MainWindow.NoticeQuestions.cs`, `MainWindow.Notices.cs`, `SettingsAgents*.cs`）。

use crate::agent::center::{center, PendingAsk};
use crate::agent::harnesses::{
    add_aura_dir_to_user_path, all_harnesses, aura_exe_path, connect, find_harness, hook_state,
    install_harness, is_aura_on_path, uninstall_harness, unsupported_names, AgentAnswer,
    AgentHarness, AgentPaths, HookState,
};
use crate::agent::protocol::{
    agent_ask_parts, agent_done_parts, agent_start_parts, clip_chars, NoticeAnswer, KEY_ALLOW,
    KEY_DENY, KEY_TERMINAL,
};
use crate::agent::sessions::{
    AgentLabel, AgentSession, AgentStack, AgentState, AgentTurnEnd,
};
use crate::agent::styles::{AgentMoment, AgentShow, AgentStyle, DEFAULT_STYLE_ID, MAX_STYLE_NAME};
use crate::app::{Cmd, PW};
use crate::notice_general::{swatch_display_color, NoticeEffect, SWATCH_COLORS};
use crate::notice_sound::{self, BUILTIN_SOUNDS, SoundKind};
use crate::paint::{Card, H};
use crate::theme::{self, size, W};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

pub const COMPACT_RING_D: f32 = 17.5;
pub const COMPACT_STEP: f32 = 13.5;
pub const HOVER_DELAY_FOR_BUTTONS_SECS: f64 = 0.5;

#[derive(Default)]
struct UiState {
    selected_session_key: Option<String>,
    turns_open_for: Option<String>,
    selected_turn_idx: usize,
    more_offers_open_for: Option<u64>,
    question_forms: HashMap<u64, QuestionFormState>,

    // Settings Tab 12 states
    agents_looked: bool,
    hook_problems: HashMap<String, (bool, String)>,
    open_status_card: Option<String>,
    selected_style_id: Option<String>,
    renaming_style: bool,
    rename_buf: String,
    open_moment_form: Option<AgentMoment>,
    add_tool_popup_open: bool,

    connect_open: bool,
    connect_tab_script: bool,
    connect_tool_name: String,
    connect_script_state: String,
    #[allow(dead_code)]
    connect_copied_until: f64,
    connect_path_msg: Option<(String, bool)>,
}

#[derive(Clone, Default)]
struct QuestionFormState {
    picks: HashMap<String, BTreeSet<String>>,
    typed: HashMap<String, String>,
}

fn ui_state() -> &'static Mutex<UiState> {
    static STATE: OnceLock<Mutex<UiState>> = OnceLock::new();
    STATE.get_or_init(|| {
        let mut s = UiState::default();
        s.connect_tool_name = "My Agent".into();
        s.connect_script_state = "working".into();
        Mutex::new(s)
    })
}

pub fn harness_color(harness: &str) -> Color32 {
    match harness {
        "claude" => Color32::from_rgb(217, 119, 87),
        "codex" => Color32::from_rgb(16, 163, 127),
        "cursor" => Color32::from_rgb(56, 189, 248),
        "antigravity" => Color32::from_rgb(99, 102, 241),
        "codeagent" => Color32::from_rgb(139, 92, 246),
        "qoder" | "qoder-cn" => Color32::from_rgb(16, 185, 129),
        "workbuddy" | "workbuddy-ai" => Color32::from_rgb(52, 211, 153),
        "zcode" => Color32::from_rgb(59, 130, 246),
        "opencode" => Color32::from_rgb(6, 182, 212),
        "kimi" => Color32::from_rgb(56, 189, 248),
        "commandcode" => Color32::from_rgb(245, 158, 11),
        "mimo" => Color32::from_rgb(255, 105, 0),
        "trae" | "trae-cn" => Color32::from_rgb(34, 197, 94),
        "doubao" => Color32::from_rgb(0, 196, 204),
        _ => Color32::from_rgb(142, 142, 147),
    }
}

pub fn state_color(state: AgentState) -> Color32 {
    match state {
        AgentState::Approval | AgentState::Question => Color32::from_rgb(245, 158, 11),
        AgentState::Working => Color32::from_rgb(56, 189, 248),
        AgentState::Done => Color32::from_rgb(52, 211, 153),
        _ => Color32::from_gray(145),
    }
}

/// 绘制圆形工具徽章与状态光环（`CompactStacks.State`）。
pub fn draw_tool_badge(
    c: &Card,
    harness: &str,
    tool_name: &str,
    state: Option<AgentState>,
    cx: f32,
    cy: f32,
    diam: f32,
    t: f64,
    show_state_ring: bool,
) {
    let base_col = harness_color(harness);
    let r = diam * 0.5;

    let ctx = c.ui.ctx();
    let ppp = ctx.pixels_per_point();
    let draw_diam = (diam * 0.94).max(1.0);
    let tex_px = ((draw_diam * c.s * ppp * 2.0).round() as u32).clamp(64, 256);
    let icon_key = match harness {
        "qoder-cn" => "qoder",
        "workbuddy-ai" => "workbuddy",
        "trae-cn" => "trae",
        other => other,
    };
    if let Some(tex) = crate::auralsle_ai_status::ui::icon_texture(ctx, icon_key, tex_px) {
        let half = (draw_diam * c.s) * 0.5;
        let center = c.pos(cx, cy);
        let rect = Rect::from_min_size(center - Vec2::splat(half), Vec2::splat(half * 2.0));
        c.painter.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        c.circle(cx, cy, r, Color32::from_rgb(26, 30, 38));
        let ch: String = tool_name
            .chars()
            .find(|ch| !ch.is_whitespace())
            .map(|ch| ch.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| "A".into());
        c.centered_text(cx, cy, &ch, diam * 0.44, W::Bold, base_col, H::Center);
    }

    if !show_state_ring {
        return;
    }
    let Some(st) = state else {
        return;
    };
    let ring_col = state_color(st);
    match st {
        AgentState::Working => {
            let a0 = (t * 4.2) as f32;
            c.ring(cx, cy, r + 1.0, 1.1, ring_col.gamma_multiply(0.24));
            c.arc(cx, cy, r + 1.0, a0, a0 + 2.2, 1.5, ring_col);
            if !cfg!(test) {
                c.ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        AgentState::Approval | AgentState::Question => {
            let pulse = ((t * 6.0).sin() * 0.5 + 0.5) as f32;
            c.ring(
                cx,
                cy,
                r + 1.1,
                1.5,
                ring_col.gamma_multiply(0.55 + 0.45 * pulse),
            );
            let mark = if st == AgentState::Question { "?" } else { "!" };
            let bx = cx + r * 0.68;
            let by = cy - r * 0.68;
            c.circle(bx, by, 4.2, ring_col);
            c.centered_text(bx, by, mark, 6.2, W::Bold, Color32::from_rgb(20, 22, 26), H::Center);
            if !cfg!(test) {
                c.ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
        }
        AgentState::Done => {
            c.ring(cx, cy, r + 1.0, 1.2, ring_col.gamma_multiply(0.75));
        }
        _ => {}
    }
}

/// 折叠态药丸当前应展示的 Agent 叠放条所需宽度（0 = 无活跃会话或开关关闭）。
pub fn compact_strip_width(strip_agents: bool, strip_icons: bool) -> f32 {
    if !strip_agents {
        return 0.0;
    }
    let cfg = crate::auralsle_ai_status::config::get();
    if !cfg.enabled || !cfg.compact || !cfg.mod_ai_status_enabled || cfg.ai_work_display_mode == 1 {
        return 0.0;
    }
    let now_unix = chrono::Utc::now().timestamp();
    let active = center().active_sessions(now_unix);
    let Some(stack) = AgentStack::of(&active, now_unix) else {
        return 0.0;
    };
    let n = if strip_icons { stack.shown.len().max(1) } else { 1 };
    let icons_w = COMPACT_RING_D + COMPACT_STEP * (n.saturating_sub(1) as f32);
    let raw_text = stack.label.text();
    let text = crate::locale::translate_text(&raw_text);
    let txt_w = text
        .chars()
        .map(|ch| if ch.is_ascii() { 0.56 } else { 1.0 })
        .sum::<f32>()
        * 12.5;
    icons_w + 6.0 + txt_w
}

pub fn draw_compact_strip(
    c: &Card,
    left: f32,
    alpha: f32,
    strip_agents: bool,
    strip_icons: bool,
    t: f64,
) {
    if !strip_agents || alpha <= 0.004 {
        return;
    }
    let cfg = crate::auralsle_ai_status::config::get();
    if !cfg.enabled || !cfg.compact || !cfg.mod_ai_status_enabled || cfg.ai_work_display_mode == 1 {
        return;
    }
    let now_unix = chrono::Utc::now().timestamp();
    let active = center().active_sessions(now_unix);
    let Some(stack) = AgentStack::of(&active, now_unix) else {
        return;
    };

    let c = c.faded(alpha.clamp(0.0, 1.0));
    let shown: Vec<&AgentSession> = if strip_icons {
        stack.shown.iter().collect()
    } else {
        vec![&stack.front]
    };
    let cy = crate::auralsle_ai_status::ICON_CY;
    let mut x = left + COMPACT_RING_D * 0.5;
    for s in &shown {
        draw_tool_badge(
            &c,
            &s.harness,
            &s.name,
            Some(s.state),
            x,
            cy,
            COMPACT_RING_D,
            t,
            true,
        );
        x += COMPACT_STEP;
    }
    let text_x = left + COMPACT_RING_D + COMPACT_STEP * (shown.len().saturating_sub(1) as f32) + 6.0;
    let words = stack.label.text();
    let text_col = if stack.label.is_waiting() {
        Color32::from_rgb(251, 191, 36)
    } else {
        theme::WHITE
    };
    c.text(
        text_x,
        crate::auralsle_ai_status::TEXT_BASE,
        &words,
        12.5,
        W::Bold,
        text_col,
        H::Left,
    );
    if matches!(stack.label, AgentLabel::Elapsed(_)) && !cfg!(test) {
        c.ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1000));
    }
    let _w = compact_strip_width(strip_agents, strip_icons);
}

pub fn draw_compact_icon_only(c: &Card, cx: f32, cy: f32, alpha: f32, t: f64) {
    let cfg = crate::auralsle_ai_status::config::get();
    if !cfg.enabled || cfg.ai_work_display_mode == 1 || alpha <= 0.004 {
        return;
    }
    let now_unix = chrono::Utc::now().timestamp();
    let active = center().active_sessions(now_unix);
    let Some(stack) = AgentStack::of(&active, now_unix) else {
        return;
    };
    let c = c.faded(alpha.clamp(0.0, 1.0));
    draw_tool_badge(
        &c,
        &stack.front.harness,
        &stack.front.name,
        Some(stack.front.state),
        cx,
        cy,
        19.0,
        t,
        true,
    );
}

/// 当前横幅若正在展示待审批/待回答的 Agent 请求，强制悬停延迟至少 `500 ms`（`HoverDelayForButtons`）。
pub fn banner_hover_delay(open_delay: f64, dedupe_key: Option<&str>) -> f64 {
    let is_ask = dedupe_key.is_some_and(|k| {
        center()
            .ask_by_replace_key(k)
            .is_some_and(|a| !a.only_told && a.awaited)
    });
    if is_ask {
        open_delay.max(HOVER_DELAY_FOR_BUTTONS_SECS)
    } else {
        open_delay
    }
}

pub(crate) fn sanitize_banner_single_line(raw: &str) -> String {
    let mut parts = Vec::new();
    for line in raw.lines() {
        let mut s = line.trim();
        if s.is_empty() {
            continue;
        }
        // Strip leading Markdown headings / list bullets / blockquotes
        loop {
            let trimmed = s
                .trim_start_matches('#')
                .trim_start_matches('>')
                .trim_start();
            let after_bullet = if let Some(r) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                r.trim_start()
            } else {
                trimmed
            };
            if after_bullet.len() == s.len() {
                break;
            }
            s = after_bullet;
        }
        let cleaned = s
            .replace("**", "")
            .replace("__", "")
            .replace('`', "");
        let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            parts.push(collapsed);
        }
    }
    parts.join(" · ")
}

fn draw_agent_info_banner(
    nc: &Card,
    panel: Rect,
    harness: &str,
    tool_name: &str,
    state: AgentState,
    title: &str,
    body: &str,
    body_col: Color32,
    show_summary: bool,
    t: f64,
    session_key: Option<String>,
    on_view: impl FnOnce(),
    on_dismiss: impl FnOnce(),
) {
    let cy = (panel.height() * 0.5).max(17.0);
    draw_tool_badge(nc, harness, tool_name, Some(state), 19.0, cy, 20.0, t, true);
    let btn2_w = 44.0;
    let btn1_w = 46.0;
    let btn2_x = (panel.width() - btn2_w - 8.0).max(140.0);
    let btn1_x = (btn2_x - btn1_w - 6.0).max(90.0);
    let text_max = (btn1_x - 37.0 - 6.0).clamp(72.0, 170.0);
    let clean_title = sanitize_banner_single_line(title);
    let clean_body = sanitize_banner_single_line(body);
    nc.centered_text(
        37.0,
        if show_summary { cy - 6.5 } else { cy },
        &nc.fit(&clean_title, 10.5, W::Semibold, text_max),
        10.5,
        W::Semibold,
        theme::WHITE,
        H::Left,
    );
    if show_summary {
        nc.centered_text(
            37.0,
            cy + 6.5,
            &nc.fit(&clean_body, 9.6, W::Regular, text_max),
            9.6,
            W::Regular,
            body_col,
            H::Left,
        );
    }
    if notice_pill_btn(nc, btn1_x, cy - 9.0, btn1_w, "查看", false, "agent-banner-view") {
        if let Some(sk) = session_key {
            ui_state().lock().unwrap().selected_session_key = Some(sk);
        }
        on_view();
    }
    if notice_pill_btn(nc, btn2_x, cy - 9.0, btn2_w, "关闭", false, "agent-banner-close") {
        on_dismiss();
    }
}

/// 在灵动岛收起横幅中绘制 Agent 审批 / 提问 / 通知条目（若命中则返回 `true`）。
pub fn draw_agent_banner_if_match(
    c: &Card,
    panel: Rect,
    dedupe_key: Option<&str>,
    fallback_title: &str,
    fallback_body: &str,
    show_summary: bool,
    t: f64,
    on_open_page_8: &mut dyn FnMut(),
    on_dismiss: &mut dyn FnMut(),
) -> bool {
    let Some(key) = dedupe_key else {
        return false;
    };
    let nc = c.clipped(0.0, 0.0, panel.width(), panel.height());
    let Some(ask) = center().ask_by_replace_key(key) else {
        let parsed = agent_start_parts(Some(key))
            .map(|(h, sid)| (h, sid, AgentState::Working, Color32::from_rgb(203, 213, 225)))
            .or_else(|| {
                agent_done_parts(Some(key))
                    .map(|(h, sid)| (h, sid, AgentState::Done, theme::GRAY))
            })
            .or_else(|| {
                agent_ask_parts(Some(key))
                    .map(|(h, sid)| (h, sid, AgentState::Approval, theme::GRAY))
            });
        let Some((harness, session_id, state, body_col)) = parsed else {
            return false;
        };
        let tool_name = center()
            .active_sessions(chrono::Utc::now().timestamp())
            .into_iter()
            .find(|s| s.harness == harness && s.id == session_id)
            .map(|s| s.name)
            .unwrap_or_default();
        draw_agent_info_banner(
            &nc,
            panel,
            harness,
            &tool_name,
            state,
            fallback_title,
            fallback_body,
            body_col,
            show_summary,
            t,
            Some(format!("{harness}\u{0001}{session_id}")),
            on_open_page_8,
            on_dismiss,
        );
        return true;
    };

    let st = if ask.questions.is_empty() {
        AgentState::Approval
    } else {
        AgentState::Question
    };

    if ask.only_told {
        let title = if ask.title.is_empty() {
            fallback_title
        } else {
            &ask.title
        };
        let body = if !ask.code.is_empty() {
            ask.code.as_str()
        } else if !ask.body.is_empty() {
            ask.body.as_str()
        } else {
            fallback_body
        };
        draw_agent_info_banner(
            &nc,
            panel,
            &ask.harness,
            &ask.tool_name,
            st,
            title,
            body,
            Color32::from_rgb(251, 191, 36),
            show_summary,
            t,
            Some(format!("{}\u{0001}{}", ask.harness, ask.session_id)),
            on_open_page_8,
            || {
                center().dismiss_ask(ask.id);
                on_dismiss();
            },
        );
        return true;
    }

    let cy = (panel.height() * 0.5).max(17.0);
    draw_tool_badge(
        &nc,
        &ask.harness,
        &ask.tool_name,
        Some(st),
        19.0,
        cy,
        20.0,
        t,
        true,
    );

    let title = if ask.title.is_empty() {
        fallback_title
    } else {
        &ask.title
    };
    let body = if !ask.code.is_empty() {
        ask.code.as_str()
    } else if !ask.body.is_empty() {
        ask.body.as_str()
    } else {
        fallback_body
    };

    // 检查问题是否可直接内联：单问题、非多选、1..=3 选项且文本短小
    let inline_opts: Option<Vec<(String, String, String)>> = if ask.questions.len() == 1 {
        let q = &ask.questions[0];
        if q.multi_select != Some(true) {
            if let Some(ref opts) = q.options {
                if (1..=3).contains(&opts.len()) {
                    Some(
                        opts.iter()
                            .map(|o| (q.id.clone(), o.key.clone(), o.label.clone()))
                            .collect(),
                    )
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let clean_title = sanitize_banner_single_line(title);
    let clean_body = sanitize_banner_single_line(body);

    if let Some(opts) = inline_opts {
        let btn_room = (opts.len() as f32) * 52.0;
        let text_max = (panel.width() - 41.0 - btn_room - 10.0).clamp(48.0, 160.0);
        nc.centered_text(
            37.0,
            if show_summary { cy - 6.5 } else { cy },
            &nc.fit(&clean_title, 10.5, W::Semibold, text_max),
            10.5,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        if show_summary {
            nc.centered_text(
                37.0,
                cy + 6.5,
                &nc.fit(&clean_body, 9.6, W::Regular, text_max),
                9.6,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
        let mut bx = panel.width() - 8.0 - btn_room;
        for (idx, (qid, okey, label)) in opts.into_iter().enumerate() {
            let short = clip_chars(&label, 6);
            if notice_pill_btn(
                &nc,
                bx,
                cy - 9.0,
                48.0,
                &short,
                idx == 0,
                ("agent-banner-opt", ask.id, idx),
            ) {
                center().answer_questions(
                    ask.id,
                    vec![NoticeAnswer {
                        id: qid,
                        keys: Some(vec![okey]),
                        text: None,
                    }],
                );
                on_dismiss();
                return true;
            }
            bx += 52.0;
        }
        return true;
    }

    if !ask.questions.is_empty() {
        // 多题/多选/复杂提问：右侧显示「去回答」跳转到展开岛表单
        let text_max = (panel.width() - 37.0 - 74.0).clamp(72.0, 168.0);
        nc.centered_text(
            37.0,
            if show_summary { cy - 6.5 } else { cy },
            &nc.fit(&clean_title, 10.5, W::Semibold, text_max),
            10.5,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        if show_summary {
            nc.centered_text(
                37.0,
                cy + 6.5,
                &nc.fit(&clean_body, 9.6, W::Regular, text_max),
                9.6,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
        }
        if notice_pill_btn(
            &nc,
            panel.width() - 66.0,
            cy - 9.0,
            58.0,
            "去回答",
            true,
            ("agent-banner-goto", ask.id),
        ) {
            {
                let mut ui_st = ui_state().lock().unwrap();
                ui_st.selected_session_key =
                    Some(format!("{}\u{0001}{}", ask.harness, ask.session_id));
            }
            on_open_page_8();
        }
        return true;
    }

    // 审批横幅：「允许」「拒绝」
    let deny_x = (panel.width() - 54.0).max(140.0);
    let allow_x = (deny_x - 52.0).max(88.0);
    let text_max = (allow_x - 37.0 - 6.0).clamp(72.0, 168.0);
    nc.centered_text(
        37.0,
        if show_summary { cy - 6.5 } else { cy },
        &nc.fit(&clean_title, 10.5, W::Semibold, text_max),
        10.5,
        W::Semibold,
        theme::WHITE,
        H::Left,
    );
    if show_summary {
        nc.centered_text(
            37.0,
            cy + 6.5,
            &nc.fit(&clean_body, 9.6, W::Regular, text_max),
            9.6,
            W::Regular,
            theme::GRAY,
            H::Left,
        );
    }
    if notice_pill_btn(
        &nc,
        allow_x,
        cy - 9.0,
        46.0,
        "允许",
        true,
        ("agent-banner-allow", ask.id),
    ) {
        center().answer_action(ask.id, KEY_ALLOW);
        on_dismiss();
        return true;
    }
    if notice_pill_btn(
        &nc,
        deny_x,
        cy - 9.0,
        46.0,
        "拒绝",
        false,
        ("agent-banner-deny", ask.id),
    ) {
        center().answer_action(ask.id, KEY_DENY);
        on_dismiss();
        return true;
    }
    if let Some((h, sid)) = agent_ask_parts(Some(key)) {
        let mut ui_st = ui_state().lock().unwrap();
        if ui_st.selected_session_key.is_none() {
            ui_st.selected_session_key = Some(format!("{h}\u{0001}{sid}"));
        }
    }
    true
}

fn notice_pill_btn(
    c: &Card,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    primary: bool,
    id: impl std::hash::Hash,
) -> bool {
    let h = 18.0;
    let hit = c
        .hit(x, y, w, h, id)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = if primary {
        if hit.hovered() {
            Color32::from_rgb(76, 148, 255)
        } else {
            Color32::from_rgb(48, 124, 246)
        }
    } else if hit.hovered() {
        Color32::from_white_alpha(44)
    } else {
        Color32::from_white_alpha(24)
    };
    c.fill(x, y, w, h, 9.0, bg);
    c.centered_text(
        x + w * 0.5,
        y + 9.0,
        &c.fit(label, 9.8, W::Semibold, (w - 8.0).max(16.0)),
        9.8,
        W::Semibold,
        Color32::WHITE,
        H::Center,
    );
    hit.clicked()
}

/// 展开岛第 9 页 (AI / Agent) 主绘制入口。
pub fn draw_page(c: &Card, _cmds: &mut Vec<Cmd>) {
    let sessions = center().all_sessions();
    let cfg = crate::auralsle_ai_status::config::get();
    if !cfg.enabled || !cfg.mod_ai_status_enabled {
        c.centered_text(
            PW * 0.5,
            68.0,
            "Agent 状态监控已关闭",
            size::BODY,
            W::Semibold,
            theme::WHITE,
            H::Center,
        );
        return;
    }

    if sessions.is_empty() {
        draw_empty_page(c);
        return;
    }

    let ordered = AgentStack::order(&sessions);
    let selected_key = {
        let mut st = ui_state().lock().unwrap();
        let valid = st
            .selected_session_key
            .as_ref()
            .is_some_and(|k| ordered.iter().any(|s| s.key() == *k));
        if !valid {
            st.selected_session_key = ordered.first().map(AgentSession::key);
        }
        st.selected_session_key.clone().unwrap()
    };

    // 顶部会话汇总条与横向会话切换胶囊（两侧留出 42px 安全边距，避让 `<` / `>` 翻页箭头热区）
    let agent_pal = crate::theme::IslandSurfacePalette::dark();
    const SAFE_X: f32 = 42.0;
    let mut sx = SAFE_X;
    let y_ribbon = 10.0_f32;
    let ribbon_h = 26.0_f32;
    for s in ordered.iter().take(6) {
        let is_sel = s.key() == selected_key;
        let label = clip_chars(&s.name, 9);
        let pill_w = (26.0_f32 + c.text_w(&label, 9.5, W::Semibold)).min(112.0);
        if sx + pill_w > PW - SAFE_X {
            break;
        }
        let hit = c
            .hit(sx, y_ribbon, pill_w, ribbon_h, ("agent-sess-tab", s.key()))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let bg = if is_sel {
            agent_pal.card_bg_alt
        } else if hit.hovered() {
            agent_pal.pill_hover
        } else {
            agent_pal.pill_bg
        };
        c.fill(sx, y_ribbon, pill_w, ribbon_h, 13.0, bg);
        if is_sel {
            c.stroke(
                sx,
                y_ribbon,
                pill_w,
                ribbon_h,
                13.0,
                1.0,
                state_color(s.page_state()).gamma_multiply(0.8),
            );
        }
        draw_tool_badge(
            c,
            &s.harness,
            &s.name,
            Some(s.page_state()),
            sx + 13.0,
            y_ribbon + 13.0,
            16.0,
            c.ui.input(|i| i.time),
            true,
        );
        c.text(
            sx + 25.0,
            y_ribbon + 17.0,
            &c.fit(&label, 9.5, W::Semibold, pill_w - 30.0),
            9.5,
            W::Semibold,
            if is_sel { theme::WHITE } else { theme::GRAY },
            H::Left,
        );
        if hit.clicked() {
            let mut st = ui_state().lock().unwrap();
            st.selected_session_key = Some(s.key());
            st.turns_open_for = None;
            st.selected_turn_idx = 0;
        }
        sx += pill_w + 6.0;
    }

    if let Some(sess) = ordered.iter().find(|s| s.key() == selected_key) {
        draw_session_focus(c, sess, 42.0);
    }
}

fn draw_empty_page(c: &Card) {
    c.centered_text(
        PW * 0.5,
        56.0,
        "暂无活动中的 Agent 会话",
        size::BODY,
        W::Semibold,
        theme::WHITE,
        H::Center,
    );
    c.centered_text(
        PW * 0.5,
        78.0,
        "请在“设置 › Agent”开启你使用的 AI 工具 Hooks",
        size::TINY,
        W::Regular,
        theme::GRAY,
        H::Center,
    );
    let mut st = ui_state().lock().unwrap();
    let sample_hit = c
        .hit(PW * 0.5 - 52.0, 98.0, 104.0, 24.0, "agent-empty-sample")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    c.fill(
        PW * 0.5 - 52.0,
        98.0,
        104.0,
        24.0,
        12.0,
        if sample_hit.hovered() {
            Color32::from_rgb(58, 134, 255)
        } else {
            Color32::from_rgb(42, 114, 232)
        },
    );
    c.centered_text(
        PW * 0.5,
        110.0,
        "发送示例审批",
        10.0,
        W::Semibold,
        Color32::WHITE,
        H::Center,
    );
    let _ = &mut st;
    if sample_hit.clicked() {
        let style = center().settings_snapshot().style_for("claude").clone();
        center().send_sample(&style, AgentMoment::Approval, Some("claude"));
    }
}

fn draw_session_focus(c: &Card, sess: &AgentSession, y0: f32) {
    let now_unix = chrono::Utc::now().timestamp();
    let ask = center().ask_for_session(&sess.harness, &sess.id);
    let (turns_open, turn_idx) = {
        let st = ui_state().lock().unwrap();
        (
            st.turns_open_for.as_deref() == Some(sess.key().as_str()),
            st.selected_turn_idx,
        )
    };

    let ps = sess.page_state();
    let (status_txt, status_col) = if let Some(ref a) = ask {
        if !a.questions.is_empty() {
            ("需要选择", state_color(AgentState::Question))
        } else {
            ("等待审批", state_color(AgentState::Approval))
        }
    } else {
        (ps.label(), state_color(ps))
    };

    // 状态行（两侧安全区 x = 42..377，避免被 `<` / `>` 翻页箭头遮挡）
    const SAFE_X: f32 = 42.0;
    c.circle(SAFE_X + 4.0, y0 + 8.0, 3.2, status_col);
    c.text(
        SAFE_X + 13.0,
        y0 + 12.0,
        status_txt,
        10.5,
        W::Semibold,
        status_col,
        H::Left,
    );
    let meta = match ps {
        AgentState::Approval | AgentState::Question => {
            format!("已等待 {}", minutes_text(now_unix - sess.updated_at))
        }
        AgentState::Working => format!("已运行 {}", minutes_text(now_unix - sess.since)),
        AgentState::Done => {
            if let Some(last) = sess.turns.last().and_then(|t| t.ended_at) {
                format!(
                    "用时 {}",
                    minutes_text(last - sess.turns.last().unwrap().started_at)
                )
            } else {
                String::new()
            }
        }
        _ => String::new(),
    };
    if !meta.is_empty() {
        c.text(PW - SAFE_X, y0 + 12.0, &meta, 10.0, W::Regular, theme::GRAY, H::Right);
    }

    // 英雄头部：徽标 + 工具 · 项目 + 会话标题
    let hy = y0 + 24.0;
    draw_tool_badge(
        c,
        &sess.harness,
        &sess.name,
        Some(ps),
        SAFE_X + 15.0,
        hy + 17.0,
        28.0,
        c.ui.input(|i| i.time),
        true,
    );
    let mut who_parts: Vec<String> = Vec::new();
    who_parts.push(sess.name.clone());
    if !sess.project.is_empty() {
        who_parts.push(sess.project.clone());
    }
    if let Some(ref m) = sess.model {
        let short_m = m.rsplit('/').next().unwrap_or(m);
        who_parts.push(short_m.to_string());
    }
    if let Some(tok) = sess.context_tokens.filter(|&v| v >= 1000) {
        who_parts.push(format!("{}k tok", tok / 1000));
    }
    if sess.todo_total > 0 {
        who_parts.push(format!("Todo {}/{}", sess.todo_done, sess.todo_total));
    }
    let who_sub = who_parts.join(" · ");
    let text_x = SAFE_X + 36.0;
    let del_x = PW - SAFE_X - 26.0;
    let turns_x = del_x - 32.0;
    let text_max_w = (turns_x - text_x - 10.0).max(80.0);
    let focus_hit = c
        .hit(SAFE_X, hy, text_x + text_max_w - SAFE_X, 34.0, ("agent-focus-win", sess.key()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::locale::tx("点击跳转到该 Agent 所在窗口"));
    if focus_hit.clicked() {
        let _ = crate::agent::focus::focus_agent_window(
            &sess.harness,
            sess.pid,
            &sess.project,
            sess.cwd.as_deref(),
        );
    }
    c.text(
        text_x,
        hy + 12.0,
        &c.fit(&who_sub, 10.0, W::Regular, text_max_w),
        10.0,
        W::Regular,
        theme::GRAY,
        H::Left,
    );
    c.text(
        text_x,
        hy + 29.0,
        &c.fit(sess.shown_title(), 13.0, W::Semibold, text_max_w),
        13.0,
        W::Semibold,
        theme::WHITE,
        H::Left,
    );

    // 顶部右侧功能按钮：轮次历史 + 删除
    let agent_pal = crate::theme::IslandSurfacePalette::dark();
    let del_hit = c
        .hit(del_x, hy + 4.0, 26.0, 22.0, ("agent-del", sess.key()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::locale::tx("从列表中移除该会话"));
    c.fill(
        del_x,
        hy + 4.0,
        26.0,
        22.0,
        6.0,
        if del_hit.hovered() {
            Color32::from_rgba_unmultiplied(239, 68, 68, 70)
        } else {
            agent_pal.pill_bg
        },
    );
    c.centered_text(del_x + 13.0, hy + 15.0, "✕", 10.5, W::Semibold, agent_pal.text_secondary, H::Center);
    if del_hit.clicked() {
        center().forget_session(&sess.harness, &sess.id);
        return;
    }

    let turns_hit = c
        .hit(turns_x, hy + 4.0, 28.0, 22.0, ("agent-turns-btn", sess.key()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::locale::tx(if turns_open { "返回当前详情" } else { "查看各轮记录" }));
    c.fill(
        turns_x,
        hy + 4.0,
        28.0,
        22.0,
        6.0,
        if turns_open {
            Color32::from_rgba_unmultiplied(56, 189, 248, 75)
        } else if turns_hit.hovered() {
            agent_pal.pill_hover
        } else {
            agent_pal.pill_bg
        },
    );
    c.centered_text(
        turns_x + 14.0,
        hy + 15.0,
        &format!("{}", sess.turns.len().max(1)),
        10.0,
        W::Semibold,
        theme::WHITE,
        H::Center,
    );
    if turns_hit.clicked() {
        let mut st = ui_state().lock().unwrap();
        st.turns_open_for = if turns_open { None } else { Some(sess.key()) };
        st.selected_turn_idx = 0;
    }

    // 内容主体区：ScrollArea（避免溢出现象，左右留白同样避让翻页箭头）
    let body_top = hy + 42.0;
    let body_rect = Rect::from_min_max(
        c.pos(SAFE_X, body_top),
        c.pos(PW - SAFE_X, 274.0),
    );
    let mut content = egui::Ui::new(
        c.ui.ctx().clone(),
        egui::Id::new(("agent-page-body", c.live)),
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layer_id(c.painter.layer_id())
            .style(c.ui.style().clone()),
    );
    content.set_clip_rect(body_rect.intersect(c.painter.clip_rect()));
    content.set_opacity(c.painter.opacity());
    if !c.live {
        content.disable();
    }
    egui::ScrollArea::vertical()
        .id_salt("agent-page-body-scroll")
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            if turns_open {
                draw_turns_list(ui, sess, turn_idx, now_unix);
            } else if let Some(ref a) = ask {
                if !a.questions.is_empty() && a.awaited {
                    draw_question_form_ui(ui, a);
                } else {
                    draw_approval_detail_ui(ui, a);
                }
            } else {
                draw_turn_detail_ui(ui, sess);
            }
        });
}

fn draw_approval_detail_ui(ui: &mut egui::Ui, ask: &PendingAsk) {
    if !ask.body.is_empty() {
        ui.label(RichText::new(&ask.body).size(12.0).color(Color32::from_gray(225)));
        ui.add_space(6.0);
    }
    if !ask.code.is_empty() {
        egui::Frame::NONE
            .fill(Color32::from_black_alpha(110))
            .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(32)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                let mut ro = ask.code.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut ro)
                        .font(egui::FontId::monospace(11.5))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .interactive(false),
                );
            });
        ui.add_space(8.0);
    }

    if ask.only_told {
        ui.label(
            RichText::new(crate::locale::tx(&format!("已在 {} 中等待处理", ask.tool_name)))
                .size(11.5)
                .color(Color32::from_rgb(251, 191, 36)),
        );
        return;
    }

    let main_act = ask
        .actions
        .iter()
        .find(|a| a.style.as_deref() == Some("primary"))
        .or_else(|| ask.actions.first());
    let second_act = ask
        .actions
        .iter()
        .find(|a| main_act.is_none_or(|m| m.key != a.key));
    let extra_offers: Vec<_> = ask
        .actions
        .iter()
        .filter(|a| {
            main_act.is_none_or(|m| m.key != a.key)
                && second_act.is_none_or(|s| s.key != a.key)
        })
        .cloned()
        .collect();

    ui.horizontal_wrapped(|ui| {
        if let Some(m) = main_act {
            if egui_pill_btn(ui, &m.label, true).clicked() {
                center().answer_action(ask.id, &m.key);
                return;
            }
        }
        if let Some(s) = second_act {
            if egui_pill_btn(ui, &s.label, false).clicked() {
                center().answer_action(ask.id, &s.key);
                return;
            }
        }
        if !extra_offers.is_empty() {
            let mut st = ui_state().lock().unwrap();
            let is_open = st.more_offers_open_for == Some(ask.id);
            if egui_pill_btn(ui, if is_open { "更多 ▴" } else { "更多 ▾" }, false).clicked() {
                st.more_offers_open_for = if is_open { None } else { Some(ask.id) };
            }
        }
    });

    let show_extra = ui_state().lock().unwrap().more_offers_open_for == Some(ask.id);
    if show_extra && !extra_offers.is_empty() {
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(Color32::from_white_alpha(14))
            .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                for off in extra_offers {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(&off.label).size(11.5).color(Color32::WHITE),
                            )
                            .fill(Color32::TRANSPARENT),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        ui_state().lock().unwrap().more_offers_open_for = None;
                        center().answer_action(ask.id, &off.key);
                        return;
                    }
                }
            });
    }
}

fn draw_question_form_ui(ui: &mut egui::Ui, ask: &PendingAsk) {
    let mut form_state = {
        let mut st = ui_state().lock().unwrap();
        let active_id = ask.id;
        st.question_forms.retain(|&id, _| id == active_id);
        st.question_forms.entry(ask.id).or_default().clone()
    };

    let mut enter_submit = false;
    for (idx, q) in ask.questions.iter().enumerate() {
        if idx > 0 {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);
        }
        if ask.questions.len() > 1 {
            if let Some(ref h) = q.header {
                if !h.is_empty() {
                    ui.label(RichText::new(h).size(10.5).color(theme::GRAY));
                }
            }
        }
        ui.label(
            RichText::new(&q.question)
                .size(12.5)
                .strong()
                .color(Color32::WHITE),
        );
        let multi = q.multi_select == Some(true);
        if multi {
            ui.label(RichText::new(crate::locale::tx("可多选")).size(10.5).color(theme::GRAY));
        }

        let picks = form_state.picks.entry(q.id.clone()).or_default();
        if let Some(ref opts) = q.options {
            for opt in opts {
                let picked = picks.contains(&opt.key);
                let resp = ui
                    .horizontal(|ui| {
                        let (mark_rect, _) = ui.allocate_exact_size(
                            Vec2::splat(16.0),
                            egui::Sense::hover(),
                        );
                        let mc = mark_rect.center();
                        let col = if picked {
                            Color32::from_rgb(56, 189, 248)
                        } else {
                            Color32::from_gray(135)
                        };
                        if multi {
                            ui.painter().rect_stroke(
                                Rect::from_center_size(mc, Vec2::splat(11.0)),
                                3.0,
                                Stroke::new(1.3_f32, col),
                                StrokeKind::Inside,
                            );
                            if picked {
                                ui.painter().rect_filled(
                                    Rect::from_center_size(mc, Vec2::splat(7.0)),
                                    2.0,
                                    col,
                                );
                            }
                        } else {
                            ui.painter().circle_stroke(mc, 5.5, Stroke::new(1.3_f32, col));
                            if picked {
                                ui.painter().circle_filled(mc, 3.2, col);
                            }
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&opt.label).size(12.0).color(Color32::WHITE));
                            if let Some(ref desc) = opt.description {
                                if !desc.is_empty() {
                                    ui.label(RichText::new(desc).size(10.5).color(theme::GRAY));
                                }
                            }
                        });
                    })
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    if multi {
                        if !picks.remove(&opt.key) {
                            picks.insert(opt.key.clone());
                        }
                    } else {
                        let again = picks.contains(&opt.key);
                        picks.clear();
                        if !again {
                            picks.insert(opt.key.clone());
                        }
                        form_state.typed.remove(&q.id);
                    }
                }
            }
        }

        if q.allow_other == Some(true) {
            let txt = form_state.typed.entry(q.id.clone()).or_default();
            let hint = if q.options.as_ref().is_some_and(|o| !o.is_empty()) {
                "其他：输入你的回答"
            } else {
                "输入你的回答"
            };
            let te = ui.add(
                egui::TextEdit::singleline(txt)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if te.changed() && !txt.trim().is_empty() && !multi {
                form_state.picks.entry(q.id.clone()).or_default().clear();
            }
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                enter_submit = true;
            }
        }
    }

    let all_answered = ask.questions.iter().all(|q| {
        form_state
            .picks
            .get(&q.id)
            .is_some_and(|s| !s.is_empty())
            || form_state
                .typed
                .get(&q.id)
                .is_some_and(|s| !s.trim().is_empty())
    });

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let submit = ui.add_enabled_ui(all_answered, |ui| egui_pill_btn(ui, "提交", true)).inner;
        if (submit.clicked() || (enter_submit && all_answered)) && all_answered {
            let answers: Vec<NoticeAnswer> = ask
                .questions
                .iter()
                .map(|q| {
                    let ks: Vec<String> = form_state
                        .picks
                        .get(&q.id)
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default();
                    let tx = form_state
                        .typed
                        .get(&q.id)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    NoticeAnswer {
                        id: q.id.clone(),
                        keys: (!ks.is_empty()).then_some(ks),
                        text: tx,
                    }
                })
                .collect();
            ui_state().lock().unwrap().question_forms.remove(&ask.id);
            center().answer_questions(ask.id, answers);
            return;
        }
        if let Some(term) = ask.actions.iter().find(|a| a.key == KEY_TERMINAL) {
            if egui_pill_btn(ui, &term.label, false).clicked() {
                ui_state().lock().unwrap().question_forms.remove(&ask.id);
                center().answer_action(ask.id, KEY_TERMINAL);
                return;
            }
        }
    });

    ui_state()
        .lock()
        .unwrap()
        .question_forms
        .insert(ask.id, form_state);
}

fn draw_turn_detail_ui(ui: &mut egui::Ui, sess: &AgentSession) {
    let shown_turn = sess.turns.last();
    let prompt = shown_turn
        .map(|t| t.prompt.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(sess.prompt.as_str());
    let ended = shown_turn.is_some_and(|t| t.end != AgentTurnEnd::Running)
        || matches!(sess.page_state(), AgentState::Done | AgentState::Idle);
    let reply = shown_turn
        .map(|t| t.reply.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(if ended { sess.message.as_str() } else { "" });

    if sess.page_state() == AgentState::Started && prompt.is_empty() {
        ui.label(
            RichText::new(crate::locale::tx("会话已开始，尚未收到指令。"))
                .size(12.0)
                .color(Color32::from_gray(220)),
        );
        return;
    }
    if !prompt.is_empty() {
        ui.label(RichText::new(crate::locale::tx("指令")).size(10.5).color(theme::GRAY));
        ui.label(RichText::new(prompt).size(12.0).color(Color32::WHITE));
    }
    if ended {
        ui.add_space(6.0);
        let stopped = shown_turn.is_some_and(|t| t.end == AgentTurnEnd::Stopped);
        let label = if stopped { "停止前的回复" } else { "回复" };
        ui.label(RichText::new(label).size(10.5).color(theme::GRAY));
        let body = if !reply.is_empty() {
            reply
        } else if stopped {
            "这一轮在回复前被停止。"
        } else if shown_turn.is_some_and(|t| t.end == AgentTurnEnd::Unknown) {
            "这一轮没有报告结束，结果未知。"
        } else {
            "这一轮没有回复。"
        };
        ui.label(RichText::new(body).size(12.0).color(Color32::from_gray(225)));
    }
}

fn draw_turns_list(ui: &mut egui::Ui, sess: &AgentSession, selected_idx: usize, now_unix: i64) {
    let total_secs: i64 = sess
        .turns
        .iter()
        .map(|t| t.ended_at.unwrap_or(now_unix).saturating_sub(t.started_at))
        .sum();
    ui.label(
        RichText::new(crate::locale::tx(&format!("共 {} 轮 · 合计 {}", sess.turns.len(), minutes_text(total_secs))))
            .size(11.0)
            .color(theme::GRAY),
    );
    ui.add_space(6.0);
    for (rev_i, t) in sess.turns.iter().rev().enumerate() {
        let end_lbl = match t.end {
            AgentTurnEnd::Done => "已完成",
            AgentTurnEnd::Stopped => "已停止",
            AgentTurnEnd::Unknown => "结果未知",
            AgentTurnEnd::Running => "运行中",
        };
        let dur = minutes_text(t.ended_at.unwrap_or(now_unix).saturating_sub(t.started_at));
        let bg = if rev_i == selected_idx {
            Color32::from_white_alpha(28)
        } else {
            Color32::from_white_alpha(10)
        };
        egui::Frame::NONE
            .fill(bg)
            .corner_radius(CornerRadius::same(7))
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if t.prompt.is_empty() { crate::locale::tx("（无指令内容）") } else { t.prompt.clone() })
                            .size(11.5)
                            .strong()
                            .color(Color32::WHITE),
                    );
                });
                ui.label(
                    RichText::new(crate::locale::tx(&format!("{end_lbl} · 用时 {dur}")))
                        .size(10.0)
                        .color(theme::GRAY),
                );
                if !t.reply.is_empty() {
                    ui.label(
                        RichText::new(clip_chars(&t.reply, 120))
                            .size(10.5)
                            .color(Color32::from_gray(205)),
                    );
                }
            });
        ui.add_space(4.0);
    }
}

fn egui_pill_btn(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    let fill = if primary {
        Color32::from_rgb(48, 124, 246)
    } else {
        Color32::from_white_alpha(26)
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).strong().color(Color32::WHITE))
            .fill(fill)
            .corner_radius(CornerRadius::same(14))
            .min_size(Vec2::new(56.0, 26.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 方案 2 合并视图底部多会话列表（替换原 ZenDesktop/fly-island 会话面板）。
pub fn draw_sessions_panel(c: &Card, y_top: f32, list_h: f32) {
    draw_sessions_panel_in(c, 34.0, y_top, 348.0, list_h);
}

pub fn draw_sessions_panel_in(c: &Card, left_x: f32, y_top: f32, row_w: f32, list_h: f32) {
    let cfg = crate::auralsle_ai_status::config::get();
    let sessions = center().all_sessions();
    let row_w = row_w.max(96.0);

    if !cfg.enabled || !cfg.mod_ai_status_enabled {
        c.text(
            left_x + 4.0,
            y_top + 28.0,
            &c.fit("Agent 状态监控已关闭", 10.5, W::Semibold, (row_w - 8.0).max(40.0)),
            10.5,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );
        return;
    }

    if sessions.is_empty() {
        let box_h = if row_w < 210.0 { 66.0 } else { 54.0 };
        c.fill(left_x, y_top + 4.0, row_w, box_h, 9.0, Color32::from_white_alpha(8));
        c.stroke(left_x, y_top + 4.0, row_w, box_h, 9.0, 0.85, Color32::from_white_alpha(16));
        c.circle(left_x + 12.0, y_top + 20.0, 3.2, Color32::from_rgb(110, 118, 129));
        c.text(
            left_x + 22.0,
            y_top + 24.0,
            &c.fit("暂无进行中的会话", 10.0, W::Bold, (row_w - 28.0).max(48.0)),
            10.0,
            W::Bold,
            theme::WHITE,
            H::Left,
        );
        let hint_rect = c.rect(left_x + 10.0, y_top + 30.0, (row_w - 20.0).max(48.0), box_h - 32.0);
        let mut hint_ui = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new(("agent-empty-hint-ui", left_x.to_bits())),
            egui::UiBuilder::new()
                .max_rect(hint_rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        hint_ui.set_clip_rect(hint_rect.intersect(c.painter.clip_rect()));
        hint_ui.set_opacity(c.painter.opacity());
        if !c.live {
            hint_ui.disable();
        }
        hint_ui.add(
            egui::Label::new(
                egui::RichText::new(crate::locale::tx("设置 › Agent 开启工具后自动同步"))
                    .size(9.0)
                    .color(theme::GRAY),
            )
            .wrap(),
        );
        return;
    }

    let ordered = AgentStack::order(&sessions);
    let now_unix = chrono::Utc::now().timestamp();
    let ui_rect = c.rect(left_x, y_top, row_w, list_h.max(56.0));
    let mut content = egui::Ui::new(
        c.ui.ctx().clone(),
        egui::Id::new(("agent-scheme2-ui", left_x.to_bits())),
        egui::UiBuilder::new()
            .max_rect(ui_rect)
            .layer_id(c.painter.layer_id())
            .style(c.ui.style().clone()),
    );
    content.set_clip_rect(ui_rect.intersect(c.painter.clip_rect()));
    content.set_opacity(c.painter.opacity());
    if !c.live {
        content.disable();
    }
    egui::ScrollArea::vertical()
        .id_salt("agent-scheme2-sessions")
        .scroll_bar_visibility(if c.painter.opacity() < 0.96 {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        } else {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        })
        .auto_shrink([false, false])
        .show(&mut content, |ui| {
            let narrow = row_w < 210.0;
            for s in ordered {
                let ask = center().ask_for_session(&s.harness, &s.id);
                let row_h = if ask.is_some() {
                    if narrow { 58.0 } else { 54.0 }
                } else if s.page_state() == AgentState::Done {
                    28.0
                } else {
                    42.0
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w * c.s, row_h * c.s), egui::Sense::hover());
                let mut rc = Card::new(ui, rect.min, ui.clip_rect());
                rc.s = c.s;
                rc.live = c.live;

                let dot_col = state_color(s.page_state());
                let row_hit = rc
                    .hit(0.0, 0.0, row_w, row_h, ("scheme2-sess", s.key()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::locale::tx("点击跳转到该会话窗口"));
                if row_hit.clicked() && ask.is_none() {
                    let _ = crate::agent::focus::focus_agent_window(
                        &s.harness,
                        s.pid,
                        &s.project,
                        s.cwd.as_deref(),
                    );
                }
                if s.page_state().busy() || row_hit.hovered() {
                    rc.fill(0.0, 1.0, row_w, row_h - 2.0, 8.0, Color32::from_rgb(24, 26, 31));
                    rc.stroke(0.0, 1.0, row_w, row_h - 2.0, 8.0, 0.85, Color32::from_rgb(44, 48, 56));
                }
                rc.circle(10.0, 15.0, 3.3, dot_col);
                let state_lbl = s.page_state().label();
                let state_w = rc.text_w(state_lbl, 8.8, W::Semibold);
                let title_max_w = (row_w - 28.0 - state_w - 8.0).max(32.0);
                rc.text(
                    18.0,
                    18.5,
                    &rc.fit(s.shown_title(), 9.8, W::Semibold, title_max_w),
                    9.8,
                    W::Semibold,
                    theme::WHITE,
                    H::Left,
                );
                rc.text(
                    row_w - 8.0,
                    18.5,
                    state_lbl,
                    8.8,
                    W::Semibold,
                    dot_col,
                    H::Right,
                );

                if let Some(ref a) = ask {
                    let snippet = if !a.code.is_empty() { &a.code } else { &a.body };
                    if !a.only_told && a.questions.is_empty() {
                        let btn_w = if narrow { ((row_w - 24.0) * 0.44).clamp(32.0, 44.0) } else { 46.0 };
                        let snip_w = if narrow { (row_w - 22.0).max(40.0) } else { (row_w - btn_w * 2.0 - 34.0).max(40.0) };
                        rc.text(
                            18.0,
                            if narrow { 32.0 } else { 36.0 },
                            &rc.fit(snippet, 8.8, W::Regular, snip_w),
                            8.8,
                            W::Regular,
                            theme::GRAY,
                            H::Left,
                        );
                        let btn_y = if narrow { 37.0 } else { 28.0 };
                        if notice_pill_btn(&rc, row_w - (btn_w * 2.0 + 10.0), btn_y, btn_w, "允许", true, ("s2-allow", a.id)) {
                            center().answer_action(a.id, KEY_ALLOW);
                        }
                        if notice_pill_btn(&rc, row_w - (btn_w + 6.0), btn_y, btn_w, "拒绝", false, ("s2-deny", a.id)) {
                            center().answer_action(a.id, KEY_DENY);
                        }
                    } else {
                        rc.text(
                            18.0,
                            35.0,
                            &rc.fit(snippet, 8.8, W::Regular, (row_w - 26.0).max(40.0)),
                            8.8,
                            W::Regular,
                            theme::GRAY,
                            H::Left,
                        );
                    }
                } else if s.page_state() != AgentState::Done {
                    let sub = if s.prompt.is_empty() {
                        format!("{} · {}", s.name, minutes_text(now_unix - s.since))
                    } else {
                        format!("{} · {}", s.name, s.prompt)
                    };
                    rc.text(
                        18.0,
                        33.5,
                        &rc.fit(&sub, 8.8, W::Regular, (row_w - 26.0).max(40.0)),
                        8.8,
                        W::Regular,
                        theme::GRAY,
                        H::Left,
                    );
                }
                if row_hit.clicked() {
                    ui_state().lock().unwrap().selected_session_key = Some(s.key());
                }
            }
        });
}

fn minutes_text(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 {
        "不到 1 分钟".into()
    } else if s < 3600 {
        format!("{} 分钟", s / 60)
    } else if s < 86400 {
        format!("{} 小时 {} 分钟", s / 3600, (s % 3600) / 60)
    } else {
        format!("{} 天 {} 小时", s / 86400, (s % 86400) / 3600)
    }
}

/// 设置 Tab 12 (`"Agent"`) 完整绘制（1:1 复刻 BrimDeck `SettingsAgents*.cs`）。
pub fn draw_settings(ui: &mut egui::Ui) {
    let paths = AgentPaths::current();
    let aura = aura_exe_path();
    let aura_str = aura.to_string_lossy().to_string();
    let aura_present = cfg!(test) || aura.exists();

    let supported: String = all_harnesses()
        .iter()
        .map(|h| h.name)
        .collect::<Vec<_>>()
        .join("、");
    let unsupported = unsupported_names().join("、");
    let tools_help = format!(
        "支持：{supported}。\n不支持：{unsupported}。\n开启时在工具的设置文件中加入 Hooks，关闭时删除。"
    );

    let mut cfg = center().settings_snapshot();
    let mut cfg_changed = false;

    // 段落一：本机的工具（完全对齐 BrimDeck SettingsAgents.Tools.cs 图 2 排版与图标提取）
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(crate::locale::tx("本机的工具"))
                .size(14.5)
                .strong()
                .color(settings_text_primary(ui)),
        );
        draw_agent_help_badge_i(ui, &tools_help);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !cfg.harnesses_found.is_empty() || ui_state().lock().unwrap().agents_looked {
                if crate::settings_theme::settings_button_sized(
                    ui,
                    "重新查找",
                    Vec2::new(78.0, 30.0),
                )
                .clicked()
                {
                    let found: Vec<String> = all_harnesses()
                        .iter()
                        .filter(|h| h.detected(&paths))
                        .map(|h| h.id.to_string())
                        .collect();
                    cfg.harnesses_found = found;
                    cfg_changed = true;
                    let mut st = ui_state().lock().unwrap();
                    st.agents_looked = true;
                    st.hook_problems.clear();
                    st.open_status_card = None;
                }
            }
        });
    });
    ui.add_space(6.0);

    if let Some(err) = center().pipe_error() {
        crate::extras::settings_status(ui, &err, true);
    }
    if !aura_present {
        crate::extras::settings_status(
            ui,
            "安装目录中缺少 aura.exe，无法开启 Hooks，请重新安装或构建。",
            true,
        );
    }

    let found_harnesses: Vec<&'static AgentHarness> = cfg
        .harnesses_found
        .iter()
        .filter_map(|id| find_harness(id))
        .collect();

    const ANSWERS_HELP: &str = "可在岛上审批、可在岛上回答：岛上与工具内都可以处理，以先作出的决定为准。\n\
仅在岛上审批、仅在岛上回答：只在岛上处理，工具内不显示确认框。提示离开岛后，可在通知页继续处理；30 分钟内未处理时，改为在工具内显示。\n\
仅提醒：岛上只显示提醒，需回到工具内处理。\n\
不提醒：该工具不报告这一事件，岛上没有提示。\n\
带箭头的项目可以选择：单击后在“仅提醒”与“仅在岛上”两种方式之间选择。";

    crate::extras::settings_card(ui, |ui| {
        if found_harnesses.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(16.0);
                let looked = ui_state().lock().unwrap().agents_looked;
                ui.label(
                    RichText::new(if looked {
                        "未找到支持的工具"
                    } else {
                        "查找本机安装的 Agent"
                    })
                    .size(14.0)
                    .strong()
                    .color(settings_text_primary(ui)),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(if looked {
                        format!("目前支持：{supported}。其他工具可按下方“其他工具”中的方法连接。")
                    } else {
                        format!("目前支持：{supported}。")
                    })
                    .size(12.0)
                    .color(theme::GRAY),
                );
                ui.add_space(12.0);
                if !looked
                    && ui
                        .button("查找已安装的工具")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    let found: Vec<String> = all_harnesses()
                        .iter()
                        .filter(|h| h.detected(&paths))
                        .map(|h| h.id.to_string())
                        .collect();
                    cfg.harnesses_found = found;
                    cfg_changed = true;
                    ui_state().lock().unwrap().agents_looked = true;
                }
                ui.add_space(14.0);
            });
        } else {
            let states: HashMap<&'static str, HookState> = found_harnesses
                .iter()
                .map(|h| (h.id, hook_state(h, &paths, &aura_str)))
                .collect();
            let all_off: Vec<&'static AgentHarness> = found_harnesses
                .iter()
                .copied()
                .filter(|h| !matches!(states[h.id], HookState::Installed | HookState::Outdated))
                .collect();
            let all_on: Vec<&'static AgentHarness> = found_harnesses
                .iter()
                .copied()
                .filter(|h| matches!(states[h.id], HookState::Installed | HookState::Outdated))
                .collect();

            // 对齐 BrimDeck SettingsAgents.Tools.cs：右侧固定四列（审批 / 提问 ⓘ / 状态 / 开启）像素级垂直对齐
            const COL_SWITCH_W: f32 = 46.0;
            const COL_STATUS_W: f32 = 104.0;
            const COL_ANSWER_W: f32 = 114.0;
            const COL_GAP: f32 = 8.0;

            fn table_cell(ui: &mut egui::Ui, w: f32, h: f32, add: impl FnOnce(&mut egui::Ui)) {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                child.set_clip_rect(rect.expand(4.0).intersect(ui.clip_rect()));
                add(&mut child);
            }

            // 表头行：N 个工具  全部开启  全部关闭  |   审批   |   提问 ⓘ   |   开启
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(
                    RichText::new(crate::locale::tx(&format!("{} 个工具", found_harnesses.len())))
                        .size(11.5)
                        .color(theme::GRAY),
                );
                let enable_on_all = aura_present && !all_off.is_empty();
                let on_col = if enable_on_all {
                    settings_text_primary(ui)
                } else {
                    Color32::from_gray(100)
                };
                if ui
                    .add_enabled(
                        enable_on_all,
                        egui::Button::new(RichText::new(crate::locale::tx("全部开启")).size(11.5).color(on_col))
                            .frame(false),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    turn_harnesses(&all_off, true, false, &paths, &aura_str, &mut cfg, &mut cfg_changed);
                }
                let enable_off_all = aura_present && !all_on.is_empty();
                let off_col = if enable_off_all {
                    settings_text_primary(ui)
                } else {
                    Color32::from_gray(100)
                };
                if ui
                    .add_enabled(
                        enable_off_all,
                        egui::Button::new(RichText::new(crate::locale::tx("全部关闭")).size(11.5).color(off_col))
                            .frame(false),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    turn_harnesses(&all_on, false, false, &paths, &aura_str, &mut cfg, &mut cfg_changed);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = COL_GAP;
                    let draw_col_hdr = |ui: &mut egui::Ui, w: f32, title: &str, tip: Option<&str>| {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), egui::Sense::hover());
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            title,
                            egui::FontId::proportional(11.5),
                            theme::GRAY,
                        );
                        if let Some(t) = tip {
                            resp.on_hover_text(t);
                        }
                    };
                    draw_col_hdr(ui, COL_SWITCH_W, "开启", None);
                    draw_col_hdr(ui, COL_STATUS_W, "状态", None);
                    {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(COL_ANSWER_W, 22.0), egui::Sense::hover());
                        let font = egui::FontId::proportional(11.5);
                        let galley = ui.painter().layout_no_wrap("提问".to_owned(), font, theme::GRAY);
                        let total_w = galley.size().x + 4.0 + 13.0;
                        let start_x = rect.center().x - total_w * 0.5;
                        ui.painter().galley(
                            Pos2::new(start_x, rect.center().y - galley.size().y * 0.5),
                            galley.clone(),
                            theme::GRAY,
                        );
                        let badge_rect = Rect::from_center_size(
                            Pos2::new(start_x + galley.size().x + 4.0 + 6.5, rect.center().y),
                            Vec2::splat(13.0),
                        );
                        let b_resp = ui.interact(badge_rect, ui.id().with("agent-hdr-q-help"), egui::Sense::hover());
                        let col = if b_resp.hovered() { settings_text_primary(ui) } else { theme::GRAY };
                        ui.painter().circle_stroke(badge_rect.center(), 5.8, egui::Stroke::new(1.0_f32, col));
                        ui.painter().text(
                            badge_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "i",
                            egui::FontId::proportional(9.0),
                            col,
                        );
                        b_resp.on_hover_text(ANSWERS_HELP);
                    }
                    draw_col_hdr(ui, COL_ANSWER_W, "审批", Some(ANSWERS_HELP));
                });
            });

            crate::extras::twinkle_card_break(ui);
            ui.add_space(6.0);
            ui.label(
                RichText::new("Windows")
                    .size(12.5)
                    .strong()
                    .color(settings_text_primary(ui)),
            );
            ui.add_space(4.0);

            for h in &found_harnesses {
                crate::extras::twinkle_card_break(ui);
                let hs = states[h.id];
                let is_on = matches!(hs, HookState::Installed | HookState::Outdated);
                let forms = h.rows();
                let apart = forms.first().is_some_and(|f| f.app_name.is_some());

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    // 1. 28×28 圆角方形真实品牌图标（AUMID Start Menu -> CLI exe -> 内置 BrimDeck PNG）
                    draw_agent_tool_icon(ui, h.id, h.name, 28.0);
                    ui.add_space(8.0);

                    // 2. 名称 + 覆盖形态副标题
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let name_rt = RichText::new(h.name)
                            .size(13.5)
                            .color(settings_text_primary(ui));
                        ui.label(if is_on { name_rt.strong() } else { name_rt });
                        ui.label(RichText::new(h.components).size(11.5).color(theme::GRAY));
                    });

                    // 3. 右侧固定四列：开启开关 / 状态 / 提问 / 审批
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = COL_GAP;
                        table_cell(ui, COL_SWITCH_W, 34.0, |ui| {
                            let mut toggled = is_on;
                            if ui
                                .add_enabled_ui(aura_present, |ui| {
                                    crate::extras::switch(ui, &mut toggled)
                                })
                                .inner
                            {
                                turn_harnesses(
                                    &[h],
                                    toggled,
                                    true,
                                    &paths,
                                    &aura_str,
                                    &mut cfg,
                                    &mut cfg_changed,
                                );
                            }
                        });
                        table_cell(ui, COL_STATUS_W, 34.0, |ui| {
                            draw_harness_status_cell(ui, h, hs, &paths, &aura_str);
                        });

                        if !apart {
                            table_cell(ui, COL_ANSWER_W, 34.0, |ui| {
                                draw_answer_cell(
                                    ui,
                                    h.id,
                                    forms[0].questions,
                                    true,
                                    is_on,
                                    forms[0].questions_note,
                                    &mut cfg,
                                    &mut cfg_changed,
                                );
                            });
                            table_cell(ui, COL_ANSWER_W, 34.0, |ui| {
                                draw_answer_cell(
                                    ui,
                                    h.id,
                                    forms[0].approvals,
                                    false,
                                    is_on,
                                    None,
                                    &mut cfg,
                                    &mut cfg_changed,
                                );
                            });
                        }
                    });
                });

                if apart {
                    for form in &forms {
                        if let Some(sub_name) = form.app_name {
                            ui.horizontal(|ui| {
                                ui.add_space(42.0);
                                ui.label(RichText::new(sub_name).size(12.0).color(theme::GRAY));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = COL_GAP;
                                    ui.allocate_exact_size(Vec2::new(COL_SWITCH_W + COL_GAP + COL_STATUS_W, 26.0), egui::Sense::hover());
                                    table_cell(ui, COL_ANSWER_W, 26.0, |ui| {
                                        draw_answer_cell(
                                            ui,
                                            h.id,
                                            form.questions,
                                            true,
                                            is_on,
                                            form.questions_note,
                                            &mut cfg,
                                            &mut cfg_changed,
                                        );
                                    });
                                    table_cell(ui, COL_ANSWER_W, 26.0, |ui| {
                                        draw_answer_cell(
                                            ui,
                                            h.id,
                                            form.approvals,
                                            false,
                                            is_on,
                                            None,
                                            &mut cfg,
                                            &mut cfg_changed,
                                        );
                                    });
                                });
                            });
                        }
                    }
                }
                ui.add_space(4.0);

                // 展开的状态卡片（出错原因 / 需更新 Hooks / 还需几步）
                draw_harness_card_if_open(ui, h, hs, &paths, &aura_str);
            }

            // Phase 3：WSL 发行版 Agent 桥接区（对齐 BrimDeck SettingsAgents.Tools.cs）
            crate::agent::wsl::trigger_scan(false);
            let wsl_distros = crate::agent::wsl::cached_distros();
            if !wsl_distros.is_empty() {
                crate::extras::twinkle_card_break(ui);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("WSL")
                            .size(12.5)
                            .strong()
                            .color(settings_text_primary(ui)),
                    );
                    if ui
                        .add(
                            egui::Button::new(RichText::new(crate::locale::tx("重新扫描")).size(11.0).color(theme::GRAY))
                                .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        crate::agent::wsl::trigger_scan(true);
                    }
                });
                ui.add_space(4.0);
                for wd in &wsl_distros {
                    for (hid, hname, found, enabled) in [
                        ("claude", "Claude Code", wd.claude_found, wd.claude_enabled),
                        ("codex", "Codex", wd.codex_found, wd.codex_enabled),
                    ] {
                        if !found {
                            continue;
                        }
                        crate::extras::twinkle_card_break(ui);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            draw_agent_tool_icon(ui, hid, hname, 28.0);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let rt = RichText::new(format!("{hname} ({})", wd.distro))
                                    .size(13.5)
                                    .color(settings_text_primary(ui));
                                ui.label(if enabled { rt.strong() } else { rt });
                                ui.label(
                                    RichText::new(crate::locale::tx("WSL 命令行 · 桥接至 Windows 命名管道"))
                                        .size(11.5)
                                        .color(theme::GRAY),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = COL_GAP;
                                table_cell(ui, COL_SWITCH_W, 34.0, |ui| {
                                    let mut toggled = enabled;
                                    if ui
                                        .add_enabled_ui(aura_present, |ui| {
                                            crate::extras::switch(ui, &mut toggled)
                                        })
                                        .inner
                                    {
                                        crate::agent::wsl::toggle_wsl_harness(
                                            &wd.distro,
                                            hid,
                                            toggled,
                                            &aura_str,
                                        );
                                    }
                                });
                                table_cell(ui, COL_STATUS_W, 34.0, |ui| {
                                    let (txt, col) = if enabled {
                                        ("● 已桥接", theme::GREEN)
                                    } else {
                                        ("○ 未开启", theme::GRAY)
                                    };
                                    ui.label(RichText::new(txt).size(11.5).color(col));
                                });
                                table_cell(ui, COL_ANSWER_W, 34.0, |ui| {
                                    ui.label(RichText::new(crate::locale::tx("仅提醒")).size(11.5).color(theme::GRAY));
                                });
                                table_cell(ui, COL_ANSWER_W, 34.0, |ui| {
                                    ui.label(RichText::new(crate::locale::tx("仅提醒")).size(11.5).color(theme::GRAY));
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                }
                if let Some(err) = crate::agent::wsl::last_error() {
                    ui.label(RichText::new(err).size(11.0).color(theme::RED));
                }
            }
        }
    });

    ui.add_space(14.0);

    // 段落二：提示样式
    let enabled_harnesses: Vec<&'static AgentHarness> = found_harnesses
        .iter()
        .copied()
        .filter(|h| {
            matches!(
                hook_state(h, &paths, &aura_str),
                HookState::Installed | HookState::Outdated
            )
        })
        .collect();
    draw_styles_section(ui, &enabled_harnesses, &mut cfg, &mut cfg_changed);

    ui.add_space(14.0);

    // 段落三：其他工具
    draw_other_tools_section(ui, &aura_str);

    if cfg_changed {
        center().update_settings(|s| *s = cfg);
    }
}

fn draw_agent_help_badge_i(ui: &mut egui::Ui, tip: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
    let c = rect.center();
    let col = if resp.hovered() {
        Color32::from_gray(215)
    } else {
        Color32::from_gray(135)
    };
    ui.painter().circle_stroke(c, 5.8, egui::Stroke::new(1.1_f32, col));
    ui.painter().text(
        c + Vec2::new(0.0, 0.2),
        egui::Align2::CENTER_CENTER,
        "i",
        egui::FontId::proportional(9.0),
        col,
    );
    resp.on_hover_text(tip);
}

fn draw_agent_tool_icon(ui: &mut egui::Ui, harness_id: &str, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size, size), egui::Sense::hover());
    let ctx = ui.ctx();
    let rounding = (size * 0.22).round();

    if let Some(tex) = crate::icons::extract_agent_harness_icon(ctx, harness_id) {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }

    // 回退到旧版内置 AI 图标
    let fallback_key = match harness_id {
        "qoder-cn" => "qoder",
        "workbuddy-ai" => "workbuddy",
        "trae-cn" => "trae",
        other => other,
    };
    let px = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
    if let Some(tex) = crate::auralsle_ai_status::ui::icon_texture(ctx, fallback_key, px) {
        ui.painter().rect_filled(rect, rounding, Color32::from_rgba_unmultiplied(255, 255, 255, 16));
        ui.painter().image(
            tex.id(),
            rect.shrink(size * 0.12),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }

    // 最终首字母圆角徽章
    ui.painter().rect_filled(rect, rounding, Color32::from_rgba_unmultiplied(120, 130, 150, 48));
    let ch: String = name
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "A".to_owned());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        ch,
        egui::FontId::proportional(size * 0.46),
        settings_text_primary(ui),
    );
}

fn turn_harnesses(
    list: &[&'static AgentHarness],
    on: bool,
    single: bool,
    paths: &AgentPaths,
    aura_str: &str,
    cfg: &mut crate::agent::styles::AgentSettings,
    cfg_changed: &mut bool,
) {
    let mut changed_ids = Vec::new();
    let mut open_steps_for: Option<String> = None;
    {
        let mut st = ui_state().lock().unwrap();
        st.open_status_card = None;
        for h in list {
            st.hook_problems.remove(h.id);
            let res = if on {
                install_harness(h, paths, aura_str)
            } else {
                uninstall_harness(h, paths)
            };
            match res {
                Ok(()) => {
                    changed_ids.push(h.id.to_string());
                    if single && on && !h.after_install.is_empty() {
                        open_steps_for = Some(h.id.to_string());
                    }
                }
                Err(reason) => {
                    st.hook_problems
                        .insert(h.id.to_string(), (on, reason));
                    st.open_status_card = Some(h.id.to_string());
                }
            }
        }
        if open_steps_for.is_some() {
            st.open_status_card = open_steps_for;
        }
    }
    for id in changed_ids {
        if cfg.harnesses_seen.remove(&id) {
            *cfg_changed = true;
        }
    }
}

fn draw_answer_cell(
    ui: &mut egui::Ui,
    harness_id: &str,
    kind: AgentAnswer,
    question: bool,
    on: bool,
    note: Option<&str>,
    cfg: &mut crate::agent::styles::AgentSettings,
    cfg_changed: &mut bool,
) {
    let held = kind == AgentAnswer::Choice
        && if question {
            cfg.asks.questions_held.contains(harness_id)
        } else {
            cfg.asks.approvals_held.contains(harness_id)
        };
    let both_lbl = if question { "可在岛上回答" } else { "可在岛上审批" };
    let island_lbl = if question { "仅在岛上回答" } else { "仅在岛上审批" };
    let tell_lbl = "仅提醒";
    let none_lbl = "不提醒";

    // (文案, 圆点样式: Some(true)=实心绿点 / Some(false)=空心圆环 / None=无圆点, 是否带下拉箭头)
    let (words, dot_kind, has_chevron) = match kind {
        AgentAnswer::Both => (both_lbl, Some(true), false),
        AgentAnswer::Notice => (tell_lbl, Some(false), false),
        AgentAnswer::Choice if held => (island_lbl, Some(true), true),
        AgentAnswer::Choice => (tell_lbl, Some(false), true),
        AgentAnswer::None => (none_lbl, None, false),
    };

    let primary = settings_text_primary(ui);
    let secondary = if ui.visuals().dark_mode {
        Color32::from_gray(175)
    } else {
        Color32::from_gray(90)
    };
    let tertiary = theme::GRAY;

    let text_col = if !on || kind == AgentAnswer::None {
        tertiary
    } else if dot_kind == Some(true) {
        primary
    } else {
        secondary
    };
    let dot_col = match dot_kind {
        Some(true) => {
            if on {
                Color32::from_rgb(64, 184, 107)
            } else {
                Color32::from_rgba_unmultiplied(64, 184, 107, 140)
            }
        }
        Some(false) => {
            if on {
                Color32::from_gray(140)
            } else {
                Color32::from_gray(100)
            }
        }
        None => Color32::TRANSPARENT,
    };

    let popup_id = ui.make_persistent_id(("agent_ans_popup", harness_id, question));
    let clickable = kind == AgentAnswer::Choice && on;
    let sense = if clickable { egui::Sense::click() } else { egui::Sense::hover() };

    let font_id = egui::FontId::proportional(12.0);
    let galley = ui.painter().layout_no_wrap(crate::locale::tx(words), font_id, text_col);
    let dot_w = if dot_kind.is_some() { 13.0 } else { 0.0 };
    let chev_w = if has_chevron { 13.0 } else { 0.0 };
    let total_w = dot_w + galley.size().x + chev_w;
    let box_size = Vec2::new((total_w + 14.0).min(130.0), 26.0);

    let (rect, resp) = ui.allocate_exact_size(box_size, sense);
    if clickable && resp.hovered() {
        let hover_bg = if ui.visuals().dark_mode {
            Color32::from_rgba_unmultiplied(255, 255, 255, 14)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 12)
        };
        ui.painter().rect_filled(rect, 6.0, hover_bg);
    }

    let mut x = rect.center().x - total_w * 0.5;
    let cy = rect.center().y;
    if let Some(filled) = dot_kind {
        let dc = Pos2::new(x + 3.5, cy);
        if filled {
            ui.painter().circle_filled(dc, 3.5, dot_col);
        } else {
            ui.painter().circle_stroke(dc, 3.2, egui::Stroke::new(1.4_f32, dot_col));
        }
        x += dot_w;
    }
    let text_pos = Pos2::new(x, cy - galley.size().y * 0.5);
    let text_w = galley.size().x;
    ui.painter().galley(text_pos, galley, text_col);
    x += text_w;
    if has_chevron {
        let cx = x + 6.5;
        let pts = vec![
            Pos2::new(cx - 3.2, cy - 1.5),
            Pos2::new(cx, cy + 1.8),
            Pos2::new(cx + 3.2, cy - 1.5),
        ];
        ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.3_f32, text_col)));
    }

    if let Some(tip) = note {
        resp.clone().on_hover_text(tip);
    }
    if clickable {
        let open_key = egui::Id::new("brim_agent_ans_open_popup");
        let ctx = ui.ctx().clone();
        let mut is_open = ctx.data(|d| d.get_temp::<Option<egui::Id>>(open_key)).flatten() == Some(popup_id);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            is_open = !is_open;
            ctx.data_mut(|d| d.insert_temp(open_key, if is_open { Some(popup_id) } else { None }));
        }
        if is_open {
            let mut close_now = false;
            let dark = ui.visuals().dark_mode;
            let bg = if dark { Color32::from_rgb(36, 38, 44) } else { Color32::from_rgb(252, 252, 254) };
            let border = if dark { Color32::from_gray(68) } else { Color32::from_gray(205) };
            let screen = ctx.screen_rect();
            let px = (rect.center().x - 74.0).clamp(screen.left() + 8.0, (screen.right() - 156.0).max(screen.left() + 8.0));
            let py = (rect.bottom() + 4.0).min((screen.bottom() - 80.0).max(screen.top() + 8.0));
            let area_resp = egui::Area::new(popup_id)
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::new(px, py))
                .movable(false)
                .show(&ctx, |ui| {
                    egui::Frame::NONE
                        .fill(bg)
                        .stroke(egui::Stroke::new(1.0_f32, border))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(5))
                        .show(ui, |ui| {
                            ui.set_width(138.0);
                            for (choice_held, label) in [(false, tell_lbl), (true, island_lbl)] {
                                let selected = choice_held == held;
                                let prefix = if selected { "✓  " } else { "    " };
                                let item = ui.add(
                                    egui::Button::new(
                                        RichText::new(format!("{prefix}{label}"))
                                            .size(12.0)
                                            .color(if selected { primary } else { secondary }),
                                    )
                                    .frame(false)
                                    .min_size(Vec2::new(134.0, 26.0)),
                                );
                                if item.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    if choice_held != held {
                                        if question {
                                            cfg.asks.set_question_held(harness_id, choice_held);
                                        } else {
                                            cfg.asks.set_approval_held(harness_id, choice_held);
                                        }
                                        *cfg_changed = true;
                                    }
                                    close_now = true;
                                }
                            }
                        });
                });
            let clicked_outside = !resp.clicked()
                && ctx.input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|pos| !area_resp.response.rect.contains(pos) && !rect.contains(pos))
                });
            if close_now || clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                ctx.data_mut(|d| d.insert_temp(open_key, Option::<egui::Id>::None));
            }
        }
    }
}

fn draw_harness_status_cell(
    ui: &mut egui::Ui,
    h: &'static AgentHarness,
    hs: HookState,
    _paths: &AgentPaths,
    _aura_str: &str,
) {
    let problem = ui_state().lock().unwrap().hook_problems.get(h.id).cloned();
    let seen = center().settings_snapshot().harnesses_seen.contains(h.id);
    if let Some((is_on, _)) = problem {
        let label = if is_on { "开启失败 ▾" } else { "关闭失败 ▾" };
        if ui
            .button(RichText::new(label).size(11.5).color(theme::RED))
            .clicked()
        {
            toggle_status_card(h.id);
        }
    } else {
        match hs {
            HookState::Unreadable => {
                if ui
                    .button(RichText::new(crate::locale::tx("无法读取设置 ▾")).size(11.5).color(theme::RED))
                    .clicked()
                {
                    toggle_status_card(h.id);
                }
            }
            HookState::Outdated => {
                if ui
                    .button(RichText::new(crate::locale::tx("需要更新 ▾")).size(11.5).color(Color32::from_rgb(251, 191, 36)))
                    .clicked()
                {
                    toggle_status_card(h.id);
                }
            }
            HookState::Installed if seen => {
                ui.label(
                    RichText::new(crate::locale::tx("● 已连接"))
                        .size(11.5)
                        .color(Color32::from_rgb(52, 211, 153)),
                );
            }
            HookState::Installed if !h.after_install.is_empty() => {
                let lbl = if h.after_install.len() == 1 {
                    "还需完成一步 ▾"
                } else {
                    "还需完成两步 ▾"
                };
                if ui
                    .button(RichText::new(crate::locale::tx(lbl)).size(11.5).color(Color32::from_rgb(251, 191, 36)))
                    .clicked()
                {
                    toggle_status_card(h.id);
                }
            }
            HookState::Installed => {
                ui.label(
                    RichText::new(crate::locale::tx("○ 尚未收到会话"))
                        .size(11.5)
                        .color(Color32::from_rgb(251, 191, 36)),
                );
            }
            HookState::Missing => {}
        }
    }
}

fn toggle_status_card(id: &str) {
    let mut st = ui_state().lock().unwrap();
    if st.open_status_card.as_deref() == Some(id) {
        st.open_status_card = None;
    } else {
        st.open_status_card = Some(id.to_string());
    }
}

fn draw_harness_card_if_open(
    ui: &mut egui::Ui,
    h: &'static AgentHarness,
    hs: HookState,
    paths: &AgentPaths,
    aura_str: &str,
) {
    let open = ui_state().lock().unwrap().open_status_card.as_deref() == Some(h.id);
    if !open {
        return;
    }
    let problem = ui_state().lock().unwrap().hook_problems.get(h.id).cloned();
    let file_redacted = h
        .settings_file(paths)
        .to_string_lossy()
        .replace(&paths.home.to_string_lossy().to_string(), "%USERPROFILE%");

    egui::Frame::NONE
        .fill(Color32::from_white_alpha(12))
        .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            if let Some((_, reason)) = problem {
                crate::extras::settings_status(ui, &reason, true);
                ui.label(
                    RichText::new(&file_redacted)
                        .monospace()
                        .size(11.0)
                        .color(theme::GRAY),
                );
            } else if hs == HookState::Unreadable {
                crate::extras::settings_status(
                    ui,
                    "设置文件无法读取，灵屿未修改该文件。请检查后重试。",
                    true,
                );
                ui.label(
                    RichText::new(&file_redacted)
                        .monospace()
                        .size(11.0)
                        .color(theme::GRAY),
                );
            } else if hs == HookState::Outdated {
                ui.label(
                    RichText::new(crate::locale::tx("灵屿位置或 Hooks 格式已更新，点击下方按钮更新配置文件。"))
                        .size(12.0)
                        .color(settings_text_primary(ui)),
                );
                ui.add_space(4.0);
                if ui.button(crate::locale::tx("更新 Hooks")).clicked() {
                    let _ = install_harness(h, paths, aura_str);
                    ui_state().lock().unwrap().open_status_card = None;
                }
            } else if !h.after_install.is_empty() {
                for (i, step) in h.after_install.iter().enumerate() {
                    ui.label(
                        RichText::new(format!("{}. {}", i + 1, step))
                            .size(12.0)
                            .color(settings_text_primary(ui)),
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(crate::locale::tx(&format!("完成后在 {} 中开始一轮对话即可自动连接。", h.name)))
                        .size(11.0)
                        .color(theme::GRAY),
                );
            }
        });
}

fn draw_styles_section(
    ui: &mut egui::Ui,
    enabled: &[&'static AgentHarness],
    cfg: &mut crate::agent::styles::AgentSettings,
    cfg_changed: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(crate::locale::tx("提示样式"))
                .size(16.0)
                .strong()
                .color(settings_text_primary(ui)),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::locale::tx("＋ 新建样式")).clicked() {
                let mut n = cfg.styles.len().max(1);
                while cfg.styles.iter().any(|s| s.name == format!("样式 {n}")) {
                    n += 1;
                }
                let mut created = AgentStyle::default_style();
                created.id = format!(
                    "style-{}-{}",
                    n,
                    chrono::Utc::now().timestamp_millis() % 100_000
                );
                created.name = format!("样式 {n}");
                ui_state().lock().unwrap().selected_style_id = Some(created.id.clone());
                cfg.styles.push(created);
                *cfg_changed = true;
            }
        });
    });
    ui.add_space(6.0);

    let sel_id = {
        let mut st = ui_state().lock().unwrap();
        let valid = st
            .selected_style_id
            .as_ref()
            .is_some_and(|id| cfg.styles.iter().any(|s| s.id == *id));
        if !valid {
            st.selected_style_id = Some(DEFAULT_STYLE_ID.into());
        }
        st.selected_style_id.clone().unwrap()
    };

    crate::extras::settings_card(ui, |ui| {
        if cfg.styles.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for s in &cfg.styles {
                    let active = s.id == sel_id;
                    if ui
                        .selectable_label(active, crate::locale::tx(&s.name))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        let mut st = ui_state().lock().unwrap();
                        st.selected_style_id = Some(s.id.clone());
                        st.renaming_style = false;
                    }
                }
                if sel_id != DEFAULT_STYLE_ID {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(crate::locale::tx("删除")).clicked() {
                            cfg.styles.retain(|s| s.id != sel_id);
                            cfg.style_of.retain(|_, v| v != &sel_id);
                            let mut st = ui_state().lock().unwrap();
                            st.selected_style_id = Some(DEFAULT_STYLE_ID.into());
                            st.renaming_style = false;
                            *cfg_changed = true;
                        }
                        if ui.small_button(crate::locale::tx("重命名")).clicked() {
                            let mut st = ui_state().lock().unwrap();
                            st.renaming_style = !st.renaming_style;
                            if let Some(cur) = cfg.styles.iter().find(|s| s.id == sel_id) {
                                st.rename_buf = cur.name.clone();
                            }
                        }
                    });
                }
            });

            if ui_state().lock().unwrap().renaming_style && sel_id != DEFAULT_STYLE_ID {
                ui.horizontal(|ui| {
                    let mut buf = ui_state().lock().unwrap().rename_buf.clone();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .char_limit(MAX_STYLE_NAME)
                            .desired_width(180.0),
                    );
                    if r.changed() {
                        ui_state().lock().unwrap().rename_buf = buf.clone();
                    }
                    if ui.small_button(crate::locale::tx("确定")).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        let clean = buf.trim();
                        if !clean.is_empty() {
                            if let Some(st_mut) = cfg.styles.iter_mut().find(|s| s.id == sel_id) {
                                st_mut.name = clean.to_string();
                                *cfg_changed = true;
                            }
                        }
                        ui_state().lock().unwrap().renaming_style = false;
                    }
                });
            }

            crate::extras::twinkle_card_break(ui);
            // 使用此样式的工具
            let users: Vec<&'static AgentHarness> = enabled
                .iter()
                .copied()
                .filter(|h| cfg.style_for(h.id).id == sel_id)
                .collect();
            let others: Vec<&'static AgentHarness> = enabled
                .iter()
                .copied()
                .filter(|h| cfg.style_for(h.id).id != sel_id)
                .collect();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::locale::tx("使用此样式的工具"))
                        .size(12.5)
                        .strong()
                        .color(settings_text_primary(ui)),
                );
                if !others.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut st = ui_state().lock().unwrap();
                        if ui.small_button(crate::locale::tx("＋ 添加工具")).clicked() {
                            st.add_tool_popup_open = !st.add_tool_popup_open;
                        }
                    });
                }
            });
            if users.is_empty() {
                ui.label(
                    RichText::new(if enabled.is_empty() {
                        "尚未开启任何工具。"
                    } else {
                        "暂无工具使用此样式。"
                    })
                    .size(11.5)
                    .color(theme::GRAY),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for u in users {
                        if sel_id == DEFAULT_STYLE_ID {
                            ui.label(RichText::new(u.name).size(12.0));
                        } else if ui.small_button(format!("{} ×", u.name)).clicked() {
                            cfg.style_of.remove(u.id);
                            *cfg_changed = true;
                        }
                    }
                });
            }
            if ui_state().lock().unwrap().add_tool_popup_open && !others.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for o in others {
                        if ui.small_button(o.name).clicked() {
                            if sel_id == DEFAULT_STYLE_ID {
                                cfg.style_of.remove(o.id);
                            } else {
                                cfg.style_of.insert(o.id.to_string(), sel_id.clone());
                            }
                            ui_state().lock().unwrap().add_tool_popup_open = false;
                            *cfg_changed = true;
                        }
                    }
                });
            }
            crate::extras::twinkle_card_break(ui);
        }

        let sample_tool = enabled
            .iter()
            .copied()
            .find(|h| cfg.style_for(h.id).id == sel_id);
        let style_snap = cfg
            .styles
            .iter()
            .find(|s| s.id == sel_id)
            .cloned()
            .unwrap_or_else(AgentStyle::default_style);
        let Some(style_mut) = cfg.styles.iter_mut().find(|s| s.id == sel_id) else {
            return;
        };

        let mode_labels: [(usize, &str); 6] = [
            (0, "不提示"),
            (1, "仅显示文字"),
            (2, "通用样式 · 闪动"),
            (3, "通用样式 · 常驻"),
            (4, "单独设置 · 闪动"),
            (5, "单独设置 · 常驻"),
        ];

        for (idx, moment) in AgentMoment::ALL.iter().copied().enumerate() {
            if idx > 0 {
                crate::extras::twinkle_card_break(ui);
            }
            let look = style_mut.of_mut(moment);
            let mut mode_idx = look.mode_index();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::locale::tx(moment.label()))
                        .size(13.0)
                        .strong()
                        .color(settings_text_primary(ui)),
                )
                .on_hover_text(crate::locale::tx(moment.description()));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if look.show != AgentShow::None
                        && draw_play_sample_button(ui, ("agent-moment-sample", &sel_id, idx))
                            .on_hover_text(crate::locale::tx("发送示例"))
                            .clicked()
                    {
                        center().send_sample(&style_snap, moment, sample_tool.map(|h| h.id));
                    }
                    let prev = mode_idx;
                    let sel_lbl = mode_labels
                        .get(mode_idx)
                        .map(|x| x.1)
                        .unwrap_or("不提示");
                    crate::extras::react_bits_combo(
                        ui,
                        ("agent-moment-mode", &sel_id, idx),
                        sel_lbl,
                        156.0,
                        &mut mode_idx,
                        &mode_labels,
                    );
                    if mode_idx != prev {
                        look.set_mode_index(mode_idx, moment);
                        *cfg_changed = true;
                        ui_state().lock().unwrap().open_moment_form =
                            look.own.then_some(moment);
                    }
                });
            });

            if look.own && matches!(look.show, AgentShow::Flash | AgentShow::Stay) {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(Color32::from_white_alpha(10))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        // 停留时间 / 最长停留时间
                        ui.horizontal(|ui| {
                            if look.show == AgentShow::Flash {
                                ui.label(crate::locale::tx("停留时间"));
                                if ui
                                    .add(egui::Slider::new(&mut look.look.seconds, 0.5..=10.0).step_by(0.5).suffix(crate::locale::tx(" 秒")))
                                    .changed()
                                {
                                    *cfg_changed = true;
                                }
                            } else {
                                ui.label(crate::locale::tx("最长停留时间"))
                                    .on_hover_text(crate::locale::tx("超过此时间仍未处理时，提示从岛上移除，设“仅在岛上处理”的工具随后将在工具内显示。"));
                                if ui
                                    .add(egui::Slider::new(&mut look.stay_seconds, 15..=900).step_by(15.0).suffix(crate::locale::tx(" 秒")))
                                    .changed()
                                {
                                    *cfg_changed = true;
                                }
                            }
                        });
                        // 效果
                        ui.horizontal(|ui| {
                            ui.label(crate::locale::tx("效果"));
                            let eff_opts = [
                                (NoticeEffect::Still, "无动效"),
                                (NoticeEffect::Glow, "外圈呼吸辉光"),
                            ];
                            let mut eff_idx = eff_opts
                                .iter()
                                .position(|&(e, _)| e == look.look.effect)
                                .unwrap_or(1);
                            if ui
                                .horizontal(|ui| {
                                    let mut chg = false;
                                    for (i, &(_, lbl)) in eff_opts.iter().enumerate() {
                                        if ui.selectable_label(eff_idx == i, crate::locale::tx(lbl)).clicked() {
                                            eff_idx = i;
                                            chg = true;
                                        }
                                    }
                                    chg
                                })
                                .inner
                            {
                                look.look.effect = eff_opts[eff_idx].0;
                                *cfg_changed = true;
                            }
                        });
                        // 辉光颜色
                        if look.look.effect.flags().1 {
                            ui.horizontal(|ui| {
                                ui.label(crate::locale::tx("辉光颜色"));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let strip_w = (SWATCH_COLORS.len() as f32) * 24.0
                                        + (SWATCH_COLORS.len().saturating_sub(1) as f32) * 6.0
                                        + 2.0;
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(strip_w, 24.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            for &(sw, label) in SWATCH_COLORS {
                                                let col = swatch_display_color(sw);
                                                let sel = look.look.color.eq_ignore_ascii_case(sw);
                                                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
                                                ui.painter().circle_filled(rect.center(), 7.8, col);
                                                if sw.is_empty() {
                                                    ui.painter().circle_stroke(rect.center(), 7.8, Stroke::new(1.0_f32, Color32::from_gray(140)));
                                                }
                                                if sel {
                                                    ui.painter().circle_stroke(rect.center(), 10.2, Stroke::new(1.8_f32, Color32::WHITE));
                                                }
                                                if resp.on_hover_text(label).clicked() {
                                                    look.look.color = sw.to_string();
                                                    *cfg_changed = true;
                                                }
                                            }
                                            ui.add_space(2.0);
                                        },
                                    );
                                });
                            });
                        }
                        // 提示音
                        ui.horizontal(|ui| {
                            ui.label(crate::locale::tx("提示音"));
                            let is_stay = look.show == AgentShow::Stay;
                            let kind = if is_stay { SoundKind::Loop } else { SoundKind::Short };
                            let mut opts: Vec<(String, String)> = vec![(String::new(), "无".to_string())];
                            for info in BUILTIN_SOUNDS.iter().filter(|s| s.kind == kind) {
                                opts.push((info.id.to_string(), info.display_name().to_string()));
                            }
                            let imported_files = notice_sound::list_imported_files(kind);
                            for fname in &imported_files {
                                opts.push((notice_sound::format_imported_id(kind, fname), fname.clone()));
                            }
                            if let Some((ik, iname)) = notice_sound::parse_imported_id(&look.look.sound) {
                                if ik == kind && !imported_files.iter().any(|f| f.eq_ignore_ascii_case(iname)) {
                                    opts.push((look.look.sound.clone(), format!("{iname}（文件不存在）")));
                                }
                            }
                            let mut s_idx = opts
                                .iter()
                                .position(|(k, _)| k == &look.look.sound)
                                .unwrap_or(0);
                            let names: Vec<(usize, &str)> = opts
                                .iter()
                                .enumerate()
                                .map(|(i, (_, l))| (i, l.as_str()))
                                .collect();
                            let sel_s = names.get(s_idx).map(|x| x.1).unwrap_or("无");
                            let prev_s = s_idx;
                            crate::extras::react_bits_combo(
                                ui,
                                ("agent-moment-sound", &sel_id, idx),
                                sel_s,
                                156.0,
                                &mut s_idx,
                                &names,
                            );
                            if s_idx != prev_s {
                                look.look.sound = opts[s_idx].0.clone();
                                *cfg_changed = true;
                                notice_sound::player().preview(&look.look.sound, 70);
                            }
                        });
                    });
            }
        }
    });
}

fn draw_other_tools_section(ui: &mut egui::Ui, aura_str: &str) {
    ui.label(
        RichText::new(crate::locale::tx("其他工具"))
            .size(16.0)
            .strong()
            .color(settings_text_primary(ui)),
    );
    ui.add_space(6.0);

    crate::extras::settings_card(ui, |ui| {
        let is_open = ui_state().lock().unwrap().connect_open;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::locale::tx("未列出的工具"))
                    .size(13.0)
                    .strong()
                    .color(settings_text_primary(ui)),
            )
            .on_hover_text(
                "使用 aura 命令行将兼容 Claude Code 格式的 Hooks 接入灵屿，或在脚本中报告会话状态。",
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(crate::locale::tx(if is_open { "收起方法" } else { "查看连接方法" }))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    ui_state().lock().unwrap().connect_open = !is_open;
                }
            });
        });

        if !is_open {
            return;
        }
        crate::extras::twinkle_card_break(ui);

        let (mut script_tab, mut tool_name, mut sc_state, path_msg) = {
            let st = ui_state().lock().unwrap();
            (
                st.connect_tab_script,
                st.connect_tool_name.clone(),
                st.connect_script_state.clone(),
                st.connect_path_msg.clone(),
            )
        };

        ui.horizontal(|ui| {
            if ui.selectable_label(!script_tab, crate::locale::tx("Hooks 格式与 Claude Code 相同")).clicked() {
                script_tab = false;
            }
            if ui.selectable_label(script_tab, crate::locale::tx("在脚本中报告状态")).clicked() {
                script_tab = true;
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(crate::locale::tx("1. 为工具命名"));
            ui.add(
                egui::TextEdit::singleline(&mut tool_name)
                    .hint_text(crate::locale::tx("工具名称"))
                    .desired_width(200.0),
            );
        });
        let clean_name = connect::clean_name(&tool_name, "My Agent");
        ui.add_space(6.0);

        if !script_tab {
            ui.label(RichText::new(crate::locale::tx("2. 将以下内容加入该工具的 Hooks 设置文件：")).size(12.0));
            let mut json = connect::hooks_json(aura_str, &clean_name);
            ui.add(
                egui::TextEdit::multiline(&mut json)
                    .font(egui::FontId::monospace(11.0))
                    .desired_rows(6)
                    .desired_width(f32::INFINITY),
            );
            if ui.small_button(crate::locale::tx("复制 Hooks JSON")).clicked() {
                ui.ctx().copy_text(json);
            }
        } else {
            ui.horizontal(|ui| {
                ui.label(crate::locale::tx("2. 选择要报告的时刻："));
                for &st_val in connect::states() {
                    if ui.selectable_label(sc_state == st_val, crate::locale::tx(st_val)).clicked() {
                        sc_state = st_val.to_string();
                    }
                }
            });
            let mut rep_cmd = connect::report_command(aura_str, &clean_name, "SESSION_ID", &sc_state);
            ui.add(
                egui::TextEdit::multiline(&mut rep_cmd)
                    .font(egui::FontId::monospace(11.0))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if ui.small_button(crate::locale::tx("复制报告命令")).clicked() {
                ui.ctx().copy_text(rep_cmd);
            }
            ui.add_space(4.0);
            ui.label(RichText::new(crate::locale::tx("3. 需要在岛上审批时，运行带按钮的通知（退出码 0=允许/拒绝 4=关闭 5=超时）：")).size(11.5));
            let mut ask_cmd = connect::ask_command(aura_str, &clean_name, "请求运行命令", "npm test");
            ui.add(
                egui::TextEdit::multiline(&mut ask_cmd)
                    .font(egui::FontId::monospace(11.0))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if ui.small_button(crate::locale::tx("复制审批命令")).clicked() {
                ui.ctx().copy_text(ask_cmd);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if !is_aura_on_path() && ui.small_button(crate::locale::tx("将 aura 所在目录加入用户 PATH")).clicked() {
                    let msg = match add_aura_dir_to_user_path() {
                        Ok(ok) => (ok, false),
                        Err(err) => (err, true),
                    };
                    ui_state().lock().unwrap().connect_path_msg = Some(msg);
                }
            });
            if let Some((txt, err)) = path_msg {
                crate::extras::settings_status(ui, &txt, err);
            }
        }

        ui.add_space(6.0);
        let arrived = center()
            .all_sessions()
            .iter()
            .any(|s| s.name == clean_name);
        crate::extras::settings_status(
            ui,
            &if arrived {
                format!("● 已连接「{clean_name}」")
            } else {
                format!("○ 正在等待「{clean_name}」的第一个会话")
            },
            false,
        );

        let mut st = ui_state().lock().unwrap();
        st.connect_tab_script = script_tab;
        st.connect_tool_name = tool_name;
        st.connect_script_state = sc_state;
    });
}

fn draw_play_sample_button(ui: &mut egui::Ui, id_salt: impl std::hash::Hash) -> egui::Response {
    let desired = Vec2::new(28.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let dark = ui.visuals().dark_mode;
    let hovered = resp.hovered();
    let down = hovered && ui.input(|i| i.pointer.primary_down());
    let fill = if down {
        if dark { Color32::from_gray(60) } else { Color32::from_gray(208) }
    } else if hovered {
        if dark { Color32::from_gray(52) } else { Color32::from_gray(218) }
    } else if dark {
        Color32::from_gray(42)
    } else {
        Color32::from_gray(232)
    };
    let stroke = if dark {
        Color32::from_white_alpha(if hovered { 34 } else { 18 })
    } else {
        Color32::from_black_alpha(if hovered { 34 } else { 18 })
    };
    let icon_col = if dark {
        Color32::from_gray(if hovered { 255 } else { 235 })
    } else {
        Color32::from_gray(if hovered { 20 } else { 42 })
    };
    let _ = ui.make_persistent_id(id_salt);
    ui.painter().rect_filled(rect, 7.0, fill);
    ui.painter().rect_stroke(rect, 7.0, Stroke::new(1.0_f32, stroke), StrokeKind::Inside);
    // 三角重心略偏右，视觉居中有 +0.8px 光学补偿，上下完全对称
    let c = rect.center();
    let tri = vec![
        Pos2::new(c.x - 3.6, c.y - 4.8),
        Pos2::new(c.x + 4.8, c.y),
        Pos2::new(c.x - 3.6, c.y + 4.8),
    ];
    ui.painter().add(egui::Shape::convex_polygon(tri, icon_col, Stroke::NONE));
    resp
}

fn settings_text_primary(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::WHITE
    } else {
        Color32::from_rgb(24, 24, 28)
    }
}

#[cfg(test)]
mod banner_tests {
    use super::*;

    #[test]
    fn sanitize_banner_single_line_strips_markdown_and_newlines() {
        let out = sanitize_banner_single_line("## 结果：核心目标已完成\n\n已完成离线全量编译");
        assert!(!out.contains('\n'));
        assert!(!out.starts_with('#'));
        assert_eq!(out, "结果：核心目标已完成 · 已完成离线全量编译");
    }
}
