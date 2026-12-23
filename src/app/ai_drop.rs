//! 主进程 AI 仔拖入工作流入口与 AI 提炼结果分发（写入待办 / 本机日程 / 剪贴板）。

use super::App;
use crate::ai_workflow::{self, AiResultAction};
use crate::local_calendar::{self, Draft};
use crate::model;
use chrono::{Local, NaiveDate, NaiveTime};
use eframe::egui;
use std::path::PathBuf;

impl App {
    /// 当用户将文件拖放到 AI 仔身上时，自动启动智能内容分析弹窗。
    pub(crate) fn start_ai_file_drop_workflow(&self, dropped: &[PathBuf], ctx: &egui::Context) {
        let files: Vec<PathBuf> = dropped.iter().filter(|p| p.is_file()).cloned().collect();
        if files.is_empty() {
            return;
        }
        ai_workflow::trigger_file_analysis(files, ctx.clone());
    }

    /// 消费 AI 提炼结果窗中的用户动作（复制摘要 / + 加入待办 / + 加入日程）。
    pub(crate) fn handle_ai_result_action(&mut self, ctx: &egui::Context, action: AiResultAction) {
        match action {
            AiResultAction::CopySummary(summary) => {
                if !crate::clipboard::copy_history(&summary) {
                    ctx.copy_text(summary);
                }
                self.say("已复制 AI 核心摘要");
            }
            AiResultAction::AddTodo(todo) => {
                let clean = todo.trim().to_string();
                if clean.is_empty() {
                    return;
                }
                self.todos.items.insert(0, model::TodoItem::new(clean.clone()));
                self.todos.save();
                self.todo_pop.vel += 5.0;
                self.say(format!("已加入待办：{clean}"));
            }
            AiResultAction::AddEvent(ev) => {
                if !self.calendar.local_error.is_empty() {
                    self.say(self.calendar.local_error.clone());
                    return;
                }
                let day = ev
                    .date
                    .as_deref()
                    .and_then(|d| NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok())
                    .unwrap_or_else(|| Local::now().date_naive());
                let mut draft = Draft::new(day);
                draft.title = ev.title.trim().to_string();
                if let Some(st) = ev
                    .start_time
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| NaiveTime::parse_from_str(s, "%H:%M").is_ok())
                {
                    draft.start_time = st.to_string();
                    draft.all_day = false;
                    if let Some(et) = ev
                        .end_time
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| NaiveTime::parse_from_str(s, "%H:%M").is_ok())
                    {
                        draft.end_time = et.to_string();
                    } else if let Ok(parsed_st) = NaiveTime::parse_from_str(st, "%H:%M") {
                        let end_t = parsed_st + chrono::Duration::hours(1);
                        draft.end_time = end_t.format("%H:%M").to_string();
                    }
                } else {
                    draft.all_day = true;
                }
                match draft.entry() {
                    Ok(mut entry) => {
                        if let Some(loc) = ev.location.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                            entry.event.at = format!("{} · {}", entry.event.at, loc);
                        }
                        let mut entries = self.calendar.local.clone();
                        entries.push(entry);
                        match local_calendar::save(&entries) {
                            Ok(()) => {
                                self.calendar.local = entries;
                                self.say(format!("已加入日程：{}", ev.title));
                            }
                            Err(e) => self.say(e),
                        }
                    }
                    Err(e) => self.say(e),
                }
            }
        }
    }
}
