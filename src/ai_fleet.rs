//! #2 AI 编队黑板 & 撞文件冲突预警
//! 汇总所有并发活跃的 AI 编码会话，展示实时甘特进度条、跨 AI 撞文件红灯预警、
//! 一键切回对应终端/IDE 窗口，以及内联 Allow / Deny 权限审批按钮。

use crate::agent::center::center;
use crate::agent::sessions::AgentState;
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetAgentRow {
    pub harness: String,
    pub tool_name: String,
    pub project: String,
    pub cwd: Option<String>,
    pub target_file: Option<String>,
    pub state: AgentState,
    pub elapsed_secs: u64,
    pub pid: Option<u32>,
    pub pending_ask_id: Option<u64>,
    pub pending_ask_title: Option<String>,
    pub context_tokens: Option<u64>,
    pub step_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileConflict {
    pub path: String,
    pub agents: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct FleetSnapshot {
    pub rows: Vec<FleetAgentRow>,
    pub conflicts: Vec<FileConflict>,
}

static FLEET_OPEN: AtomicBool = AtomicBool::new(false);

pub fn open_fleet_board() {
    FLEET_OPEN.store(true, Ordering::Release);
}

pub fn close_fleet_board() {
    FLEET_OPEN.store(false, Ordering::Release);
}

pub fn is_open() -> bool {
    FLEET_OPEN.load(Ordering::Acquire)
}

/// 规范化目标文件路径：相对路径/纯文件名结合 `cwd` 拼成绝对路径，统一 `/` 并折叠 `.` / `..`，避免跨仓库误报。
pub fn normalize_target_path(raw: &str, cwd: Option<&str>) -> String {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | ',' | ';' | '(' | ')'))
        .replace('\\', "/");
    let is_abs = cleaned.starts_with('/')
        || (cleaned.len() >= 3
            && cleaned.as_bytes()[0].is_ascii_alphabetic()
            && cleaned.as_bytes()[1] == b':'
            && cleaned.as_bytes()[2] == b'/');
    let joined = if !is_abs {
        if let Some(base) = cwd.map(str::trim).filter(|s| !s.is_empty()) {
            format!("{}/{}", base.replace('\\', "/").trim_end_matches('/'), cleaned)
        } else {
            cleaned
        }
    } else {
        cleaned
    };
    let mut prefix = String::new();
    let rest = if joined.len() >= 2 && joined.as_bytes()[1] == b':' && joined.as_bytes()[0].is_ascii_alphabetic() {
        prefix = joined[..2].to_ascii_lowercase();
        &joined[2..]
    } else {
        joined.as_str()
    };
    let abs_slash = rest.starts_with('/');
    let mut segs: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if !segs.is_empty() {
                segs.pop();
            }
        } else {
            segs.push(seg);
        }
    }
    let body = segs.join("/");
    let out = if !prefix.is_empty() {
        format!("{prefix}/{body}")
    } else if abs_slash {
        format!("/{body}")
    } else {
        body
    };
    out.to_ascii_lowercase()
}

/// 从工具调用字符串中尽力提取正在编辑的文件路径（存在 `cwd` 时也匹配纯文件名）。
fn extract_target_file(call: Option<&str>, msg: &str, cwd: Option<&str>) -> Option<String> {
    let hay = call.unwrap_or(msg);
    let has_cwd = cwd.is_some_and(|s| !s.trim().is_empty());
    for token in hay.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | ',')) {
        let t = token.trim();
        let has_sep = t.contains('/') || t.contains('\\');
        if t.len() >= 4
            && (has_sep || has_cwd)
            && !t.starts_with("http")
            && t.rsplit('.').next().is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "json" | "toml" | "md" | "html" | "css" | "wgsl" | "nsi"
                )
            })
        {
            return Some(t.replace('\\', "/"));
        }
    }
    None
}

/// 检测多个并发活跃 AI 会话是否同时触碰相同文件（结合 `cwd` 规范化绝对路径，杜绝跨仓库误报）。
pub fn detect_file_conflicts(rows: &[FleetAgentRow]) -> Vec<FileConflict> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for r in rows {
        if !r.state.busy() {
            continue;
        }
        let Some(ref file) = r.target_file else {
            continue;
        };
        let norm = normalize_target_path(file, r.cwd.as_deref());
        let entry = map.entry(norm).or_default();
        if !entry.contains(&r.tool_name) {
            entry.push(r.tool_name.clone());
        }
    }
    let mut conflicts: Vec<FileConflict> = map
        .into_iter()
        .filter(|(_, agents)| agents.len() >= 2)
        .map(|(path, agents)| FileConflict { path, agents })
        .collect();
    conflicts.sort_by(|a, b| a.path.cmp(&b.path));
    conflicts
}

pub fn collect_fleet_snapshot() -> FleetSnapshot {
    if cfg!(test) {
        return FleetSnapshot::default();
    }
    let now_unix = chrono::Utc::now().timestamp();
    let sessions = center().active_sessions(now_unix);
    let asks = center().pending_asks();
    let mut rows = Vec::with_capacity(sessions.len());
    for sess in sessions {
        let matched_ask = asks
            .iter()
            .find(|a| a.harness == sess.harness && a.session_id == sess.id);
        let step_text = if !sess.message.trim().is_empty() {
            sess.message.clone()
        } else if let Some(ref c) = sess.call {
            c.clone()
        } else {
            sess.prompt.clone()
        };
        let elapsed_secs = now_unix.saturating_sub(sess.since.max(sess.started_at)).max(0) as u64;
        rows.push(FleetAgentRow {
            harness: sess.harness.clone(),
            tool_name: if sess.name.trim().is_empty() {
                sess.harness.clone()
            } else {
                sess.name.clone()
            },
            project: sess.project.clone(),
            cwd: sess.cwd.clone(),
            target_file: extract_target_file(sess.call.as_deref(), &step_text, sess.cwd.as_deref()),
            state: sess.state,
            elapsed_secs,
            pid: sess.pid,
            pending_ask_id: matched_ask.map(|a| a.id),
            pending_ask_title: matched_ask.map(|a| a.title.clone()),
            context_tokens: sess.context_tokens,
            step_text,
        });
    }
    rows.sort_by_key(|r| (r.state.rank(), std::cmp::Reverse(r.elapsed_secs)));
    let conflicts = detect_file_conflicts(&rows);
    FleetSnapshot { rows, conflicts }
}

pub fn draw_fleet_board_window(ctx: &egui::Context, dark: bool) {
    if !is_open() {
        return;
    }
    let id = egui::ViewportId::from_hash_of("auraisle_ai_fleet_board");
    let builder = egui::ViewportBuilder::default()
        .with_title("AI 编队黑板 · 实时协作指挥台")
        .with_inner_size([560.0, 440.0])
        .with_min_inner_size([460.0, 320.0])
        .with_resizable(true)
        .with_always_on_top();
    let snap = collect_fleet_snapshot();
    let bg = if dark { Color32::from_rgb(20, 22, 28) } else { Color32::from_rgb(244, 246, 250) };
    let card_bg = if dark { Color32::from_rgb(30, 34, 42) } else { Color32::WHITE };
    let ink = if dark { Color32::from_rgb(238, 242, 248) } else { Color32::from_rgb(24, 28, 36) };
    let muted = if dark { Color32::from_gray(160) } else { Color32::from_rgb(100, 106, 118) };
    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
    let t = ctx.input(|i| i.time);

    ctx.show_viewport_immediate(id, builder, |vctx, _| {
        if vctx.input(|i| i.viewport().close_requested()) {
            close_fleet_board();
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg).inner_margin(Margin::same(14)))
            .show(vctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::locale::tx("AI 编队黑板")).size(18.0).strong().color(ink));
                    ui.label(
                        RichText::new(format!("· {} 个活跃会话", snap.rows.len()))
                            .size(12.0)
                            .color(muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::locale::tx("关闭")).clicked() {
                            close_fleet_board();
                        }
                    });
                });
                ui.add_space(8.0);

                if !snap.conflicts.is_empty() {
                    let pulse = ((t * 5.0).sin() * 0.5 + 0.5) as f32;
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(239, 68, 68, (42.0 + pulse * 24.0) as u8))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(248, 113, 113)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(crate::locale::tx("撞文件冲突预警"))
                                    .size(12.5)
                                    .strong()
                                    .color(Color32::from_rgb(252, 165, 165)),
                            );
                            for c in &snap.conflicts {
                                ui.label(
                                    RichText::new(format!("{}  ←  {}", c.path, c.agents.join(" / ")))
                                        .size(11.2)
                                        .color(ink),
                                );
                            }
                        });
                    ui.add_space(8.0);
                }

                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if snap.rows.is_empty() {
                        egui::Frame::NONE
                            .fill(card_bg)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(20))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(crate::locale::tx("当前暂无活跃 AI 会话。启动 Claude / Cursor / Codex / Ollama 后将自动编队入列。"))
                                        .size(12.5)
                                        .color(muted),
                                );
                            });
                        return;
                    }
                    for row in &snap.rows {
                        let st_col = match row.state {
                            AgentState::Approval | AgentState::Question => Color32::from_rgb(245, 158, 11),
                            AgentState::Working => Color32::from_rgb(56, 189, 248),
                            AgentState::Done => Color32::from_rgb(52, 211, 153),
                            _ => Color32::from_gray(145),
                        };
                        egui::Frame::NONE
                            .fill(card_bg)
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(st_col.r(), st_col.g(), st_col.b(), 95)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&row.tool_name).size(13.5).strong().color(ink));
                                    ui.label(RichText::new(row.state.label()).size(11.0).strong().color(st_col));
                                    if let Some(tok) = row.context_tokens {
                                        ui.label(RichText::new(format!("· {:.1}k tok", tok as f32 / 1000.0)).size(10.8).color(muted));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(format!("{}s", row.elapsed_secs)).size(11.0).color(muted));
                                        if ui.small_button(crate::locale::tx("切回窗口")).clicked() {
                                            let _ = crate::agent::focus::focus_agent_window(
                                                &row.harness,
                                                row.pid,
                                                &row.project,
                                                row.cwd.as_deref(),
                                            );
                                        }
                                    });
                                });
                                if !row.step_text.trim().is_empty() {
                                    let preview: String = row.step_text.chars().take(90).collect();
                                    ui.label(RichText::new(preview).size(11.2).color(muted));
                                }
                                if let Some(ref f) = row.target_file {
                                    ui.label(RichText::new(format!("文件：{f}")).size(10.8).color(acc));
                                }
                                // 甘特流星进度条
                                let progress = if row.state.busy() {
                                    ((t * 0.45 + row.elapsed_secs as f64 * 0.03).sin() * 0.35 + 0.55) as f32
                                } else if row.state == AgentState::Done {
                                    1.0
                                } else {
                                    0.15
                                };
                                let (bar_r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
                                ui.painter().rect_filled(bar_r, 3.0, Color32::from_white_alpha(20));
                                let fill_r = egui::Rect::from_min_size(bar_r.min, egui::vec2(bar_r.width() * progress.clamp(0.05, 1.0), 6.0));
                                ui.painter().rect_filled(fill_r, 3.0, st_col);

                                if let Some(ask_id) = row.pending_ask_id {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(row.pending_ask_title.as_deref().unwrap_or("等待权限审批"))
                                                .size(11.2)
                                                .strong()
                                                .color(Color32::from_rgb(251, 191, 36)),
                                        );
                                        if ui.button(crate::locale::tx("允许")).clicked() {
                                            center().answer_action(ask_id, crate::agent::protocol::KEY_ALLOW);
                                        }
                                        if ui.button(crate::locale::tx("拒绝")).clicked() {
                                            center().answer_action(ask_id, crate::agent::protocol::KEY_DENY);
                                        }
                                    });
                                }
                            });
                        ui.add_space(8.0);
                    }
                });
                vctx.request_repaint_after(std::time::Duration::from_millis(250));
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_file_conflicts_flags_overlapping_paths_and_ignores_single_agent() {
        let mk = |name: &str, file: &str, state: AgentState| FleetAgentRow {
            harness: name.to_lowercase(),
            tool_name: name.to_owned(),
            project: "Dao".to_owned(),
            cwd: None,
            target_file: Some(file.to_owned()),
            state,
            elapsed_secs: 10,
            pid: None,
            pending_ask_id: None,
            pending_ask_title: None,
            context_tokens: None,
            step_text: String::new(),
        };
        let rows = vec![
            mk("Claude", r"src\app\mod.rs", AgentState::Working),
            mk("Cursor", "src/app/mod.rs", AgentState::Approval),
            mk("Ollama", "src/lan_share/ui.rs", AgentState::Working),
            mk("Codex", "src/lan_share/ui.rs", AgentState::Done),
        ];
        let conflicts = detect_file_conflicts(&rows);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, "src/app/mod.rs");
        assert_eq!(conflicts[0].agents.len(), 2);
    }

    #[test]
    fn detect_file_conflicts_normalizes_cwd_and_distinguishes_different_repos() {
        let mk = |name: &str, cwd: &str, file: &str| FleetAgentRow {
            harness: name.to_lowercase(),
            tool_name: name.to_owned(),
            project: "proj".to_owned(),
            cwd: Some(cwd.to_owned()),
            target_file: Some(file.to_owned()),
            state: AgentState::Working,
            elapsed_secs: 5,
            pid: None,
            pending_ask_id: None,
            pending_ask_title: None,
            context_tokens: None,
            step_text: String::new(),
        };
        let diff_repos = vec![
            mk("Claude", r"E:\repoA", "src/main.rs"),
            mk("Codex", r"E:\repoB", "src/main.rs"),
        ];
        assert!(detect_file_conflicts(&diff_repos).is_empty());

        let same_repo = vec![
            mk("Claude", r"E:\repoA", "src/./main.rs"),
            mk("Codex", r"E:\repoA", r"E:\repoA\src\sub\..\main.rs"),
        ];
        let conflicts = detect_file_conflicts(&same_repo);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, "e:/repoa/src/main.rs");
    }
}
