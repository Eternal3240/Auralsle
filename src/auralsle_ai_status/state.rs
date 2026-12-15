//! AuraIsle AI 工具运行状态兼容桥：全权由 BrimDeck Agent (`crate::agent::center`) 驱动。
//!
//! 已移除旧版 ZenDesktop / Fly-Island JSONL 轮询、`wb-hook.ps1` 及 `keybd_event` 快捷键注入，
//! 对外保留 `Phase`、`Agent`、`Finished`、`snapshot()` 等接口，使灵动岛托盘/吉祥物/插件组件无缝读取 Agent 会话。

use crate::agent::center::center;
use crate::agent::harnesses::{
    all_harnesses, aura_exe_path, find_harness, install_harness, AgentPaths,
};
use crate::agent::sessions::{AgentSession, AgentStack, AgentState};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Working,
    Tool,
    Waiting,
    Error,
    Running,
    Done,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Working | Self::Tool => "工作中",
            Self::Waiting => "等待确认",
            Self::Error => "异常",
            Self::Running => "运行中",
            Self::Done => "已完成",
        }
    }

    pub fn active(self) -> bool {
        !matches!(self, Self::Done | Self::Error)
    }
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub key: String,
    pub name: String,
    pub phase: Phase,
    pub message: String,
    pub detail: String,
    pub project: String,
    pub updated: i64,
    pub age_secs: i64,
    pub step: String,
    pub step_index: u32,
    pub step_total: u32,
    pub progress: f32,
    pub elapsed: i64,
    pub quiet: bool,
    pub provider_key: String,
    pub title: String,
    pub model: String,
    pub effort: String,
    pub is_cli: bool,
    pub cwd: String,
}

impl Agent {
    pub fn doing(&self) -> String {
        if !self.message.trim().is_empty() {
            self.message.clone()
        } else if !self.detail.trim().is_empty() {
            self.detail.clone()
        } else if !self.title.trim().is_empty() {
            self.title.clone()
        } else {
            self.phase.label().to_owned()
        }
    }

    pub fn step_text(&self) -> String {
        if !self.step.is_empty() {
            self.step.clone()
        } else if self.step_total > 0 {
            format!("{}/{}", self.step_index.min(self.step_total), self.step_total)
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Finished {
    pub key: String,
    pub name: String,
    pub provider_key: String,
    pub ended_at: i64,
}

#[derive(Default)]
pub struct State;

impl State {
    pub fn tick(&mut self, _now: f64) {}
}

pub fn tick(_now: f64) {
    // 真实生命周期 tick 与日志尾随已在 `App::frame` 中由 `AgentCenter::tick` 统一驱动。
}

fn hook_status_slot() -> &'static Mutex<String> {
    static SLOT: OnceLock<Mutex<String>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(String::new()))
}

pub fn hook_action_status() -> String {
    if let Some(err) = center().pipe_error() {
        return err;
    }
    hook_status_slot()
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

pub fn set_hook_action_status(msg: impl Into<String>) {
    if let Ok(mut slot) = hook_status_slot().lock() {
        *slot = msg.into();
    }
}

fn archived_slot() -> &'static Mutex<HashMap<String, i64>> {
    static SLOT: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn archive_agent_session(key: &str, updated: i64) {
    if let Ok(mut slot) = archived_slot().lock() {
        slot.insert(key.to_owned(), updated);
    }
    if let Some((harness, id)) = key.split_once('\u{0001}') {
        center().forget_session(harness, id);
    }
}

pub fn clear_archived_sessions() {
    if let Ok(mut slot) = archived_slot().lock() {
        slot.clear();
    }
}

pub fn is_session_archived(key: &str, updated: i64) -> bool {
    archived_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.get(key).copied())
        .is_some_and(|saved_ts| updated <= saved_ts)
}

pub fn resolve_agent_approval(agent_key: &str, decision: &'static str) {
    if let Some((harness, id)) = agent_key.split_once('\u{0001}') {
        if let Some(ask) = center().ask_for_session(harness, id) {
            center().answer_action(ask.id, decision);
            return;
        }
    }
    for ask in center().pending_asks() {
        if ask.session_id == agent_key || ask.harness == agent_key {
            center().answer_action(ask.id, decision);
            break;
        }
    }
}

pub fn install_or_repair_agent_hooks() -> String {
    let paths = AgentPaths::current();
    let aura = aura_exe_path().to_string_lossy().into_owned();
    let mut ok = 0usize;
    let mut errs = Vec::new();
    for h in all_harnesses() {
        if !h.detected(&paths) {
            continue;
        }
        match install_harness(h, &paths, &aura) {
            Ok(()) => ok += 1,
            Err(e) => errs.push(format!("{}: {e}", h.name)),
        }
    }
    let msg = if !errs.is_empty() {
        format!("已配置 {ok} 个工具，部分失败：{}", errs.join("；"))
    } else if ok == 0 {
        "本机未检测到已支持的 Agent 工具，可在设置 › Agent 中手动安装。".to_owned()
    } else {
        format!("已为 {ok} 个检测到的 Agent 工具安装/修复灵屿联动钩子。")
    };
    set_hook_action_status(&msg);
    msg
}

pub fn build_fly_island_demo_sessions(now_u: i64) -> Vec<Agent> {
    vec![
        Agent {
            key: "claude\u{0001}demo-1".into(),
            name: "Claude Code".into(),
            phase: Phase::Waiting,
            message: "请求执行测试命令".into(),
            detail: "cargo test --offline --locked".into(),
            project: "AuraIsle".into(),
            updated: now_u,
            age_secs: 2,
            step: "Bash".into(),
            step_index: 3,
            step_total: 4,
            progress: -1.0,
            elapsed: 48,
            quiet: false,
            provider_key: "claude".into(),
            title: "重构灵动岛通知模块".into(),
            model: String::new(),
            effort: String::new(),
            is_cli: true,
            cwd: "AuraIsle".into(),
        },
        Agent {
            key: "codex\u{0001}demo-2".into(),
            name: "Codex".into(),
            phase: Phase::Working,
            message: "正在修改代码".into(),
            detail: "src/agent/ui.rs".into(),
            project: "AuraIsle".into(),
            updated: now_u,
            age_secs: 1,
            step: "Edit".into(),
            step_index: 2,
            step_total: 3,
            progress: -1.0,
            elapsed: 21,
            quiet: false,
            provider_key: "codex".into(),
            title: "对齐 Agent 会话详情".into(),
            model: String::new(),
            effort: String::new(),
            is_cli: true,
            cwd: "AuraIsle".into(),
        },
        Agent {
            key: "cursor\u{0001}demo-3".into(),
            name: "Cursor".into(),
            phase: Phase::Done,
            message: "本轮任务已完成".into(),
            detail: "已更新 3 个文件".into(),
            project: "AuraIsle".into(),
            updated: now_u.saturating_sub(10),
            age_secs: 10,
            step: String::new(),
            step_index: 5,
            step_total: 5,
            progress: 1.0,
            elapsed: 95,
            quiet: false,
            provider_key: "cursor".into(),
            title: "检查构建脚本".into(),
            model: String::new(),
            effort: String::new(),
            is_cli: false,
            cwd: "AuraIsle".into(),
        },
    ]
}

fn map_phase(s: AgentState) -> Phase {
    match s {
        AgentState::Started => Phase::Working,
        AgentState::Working => Phase::Tool,
        AgentState::Approval | AgentState::Question => Phase::Waiting,
        AgentState::Done | AgentState::Idle | AgentState::Ended => Phase::Done,
    }
}

fn session_to_agent(s: &AgentSession, now_unix: i64) -> Agent {
    let phase = map_phase(s.page_state());
    let detail = s
        .turns
        .last()
        .map(|t| t.reply.clone())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| s.message.clone());
    let step = s.turns.last().map(|t| t.prompt.clone()).unwrap_or_default();
    let is_cli = find_harness(&s.harness).is_some_and(|h| h.components.contains("CLI"));
    Agent {
        key: s.key(),
        name: s.name.clone(),
        phase,
        message: if !s.message.is_empty() {
            s.message.clone()
        } else {
            s.shown_title().to_owned()
        },
        detail,
        project: s.project.clone(),
        updated: s.updated_at,
        age_secs: (now_unix - s.updated_at).max(0),
        step,
        step_index: s.turns.len() as u32,
        step_total: s.turns.len() as u32,
        progress: if phase == Phase::Done { 1.0 } else { -1.0 },
        elapsed: (now_unix - s.since).max(0),
        quiet: false,
        provider_key: s.harness.clone(),
        title: s.shown_title().to_owned(),
        model: String::new(),
        effort: String::new(),
        is_cli,
        cwd: s.project.clone(),
    }
}

pub fn snapshot() -> (Vec<Agent>, Option<Finished>) {
    let now_unix = chrono::Utc::now().timestamp();
    let active = center().active_sessions(now_unix);
    let ordered = AgentStack::order(&active);
    let agents: Vec<Agent> = ordered
        .iter()
        .filter(|s| !is_session_archived(&s.key(), s.updated_at))
        .map(|s| session_to_agent(s, now_unix))
        .collect();

    let finished = center()
        .all_sessions()
        .into_iter()
        .filter(|s| {
            matches!(s.page_state(), AgentState::Done | AgentState::Ended)
                && (now_unix - s.updated_at).max(0) <= 60
        })
        .max_by_key(|s| s.updated_at)
        .map(|s| Finished {
            key: s.key(),
            name: s.name,
            provider_key: s.harness,
            ended_at: s.updated_at,
        });

    (agents, finished)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_labels_and_active_contract() {
        assert_eq!(Phase::Waiting.label(), "等待确认");
        assert_eq!(Phase::Error.label(), "异常");
        assert_eq!(Phase::Done.label(), "已完成");
        assert!(Phase::Working.active());
        assert!(Phase::Waiting.active());
        assert!(!Phase::Done.active());
        assert!(!Phase::Error.active());
    }

    #[test]
    fn demo_sessions_have_expected_phases() {
        let demo = build_fly_island_demo_sessions(1_700_000_000);
        assert_eq!(demo.len(), 3);
        assert_eq!(demo[0].phase, Phase::Waiting);
        assert_eq!(demo[1].phase, Phase::Working);
        assert_eq!(demo[2].phase, Phase::Done);
    }

    #[test]
    fn archive_roundtrip_works() {
        clear_archived_sessions();
        assert!(!is_session_archived("codex\u{0001}x", 100));
        archive_agent_session("codex\u{0001}x", 100);
        assert!(is_session_archived("codex\u{0001}x", 100));
        assert!(!is_session_archived("codex\u{0001}x", 101));
        clear_archived_sessions();
        assert!(!is_session_archived("codex\u{0001}x", 100));
    }
}
