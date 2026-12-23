//! Agent 会话状态机、20 轮对话历史与紧凑条聚合排序（1:1 移植自 `AgentSessions.cs` 与 `AgentStacks.cs`）。

use crate::agent::protocol::{agent_states, clean_single_line, msg_type, NoticeMessage};
use crate::notice_general::HistoryRetention;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

pub const LIMIT_SESSIONS: usize = 64;
pub const LIMIT_TURNS: usize = 20;
pub const DONE_FOR_SECS: i64 = 10 * 60;
pub const WORKING_SILENCE_SECS: i64 = 30 * 60;
pub const RECORD_AFTER_SECS: i64 = 24 * 3600;
pub const DEAD_PID_QUIET_SECS: i64 = 30;
pub const HOOK_PRIORITY_WINDOW_SECS: i64 = 120;
pub const MAX_STACK_SHOWN: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentState {
    Started,
    Working,
    Approval,
    Question,
    Done,
    Idle,
    Ended,
}

impl AgentState {
    pub fn parse(s: Option<&str>) -> Option<Self> {
        match s? {
            agent_states::STARTED => Some(Self::Started),
            agent_states::WORKING => Some(Self::Working),
            agent_states::APPROVAL => Some(Self::Approval),
            agent_states::QUESTION => Some(Self::Question),
            agent_states::DONE => Some(Self::Done),
            agent_states::IDLE => Some(Self::Idle),
            agent_states::ENDED => Some(Self::Ended),
            _ => None,
        }
    }

    pub fn waits(self) -> bool {
        matches!(self, Self::Approval | Self::Question)
    }

    pub fn busy(self) -> bool {
        matches!(self, Self::Working | Self::Approval | Self::Question)
    }

    pub fn rank(self) -> u8 {
        match self {
            Self::Approval | Self::Question => 0,
            Self::Working => 1,
            Self::Done => 2,
            Self::Started | Self::Idle => 3,
            Self::Ended => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Approval => "待批准",
            Self::Question => "待回答",
            Self::Working => "运行中",
            Self::Started => "已启动",
            Self::Done => "已完成",
            Self::Idle => "空闲",
            Self::Ended => "已结束",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentTurnEnd {
    Running,
    Done,
    Stopped,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentTurn {
    pub prompt: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub end: AgentTurnEnd,
    pub reply: String,
}

impl Default for AgentTurn {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            started_at: 0,
            ended_at: None,
            end: AgentTurnEnd::Running,
            reply: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSession {
    pub harness: String,
    pub name: String,
    pub id: String,
    pub state: AgentState,
    pub project: String,
    pub prompt: String,
    pub message: String,
    pub started_at: i64,
    pub updated_at: i64,
    pub since: i64,
    pub call: Option<String>,
    pub transcript: Option<String>,
    pub title: Option<String>,
    pub first_prompt: String,
    pub turns: Vec<AgentTurn>,
    // 融合增强字段（Phase 1 & 2，均带 #[serde(default)] 保持向后兼容）
    pub pid: Option<u32>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub context_tokens: Option<u64>,
    pub permission_mode: Option<String>,
    pub subagent_count: u16,
    pub todo_done: u16,
    pub todo_total: u16,
    pub unseen: bool,
    pub from_transcript: bool,
    pub hook_updated_at: i64,
}

impl Default for AgentSession {
    fn default() -> Self {
        Self {
            harness: String::new(),
            name: String::new(),
            id: String::new(),
            state: AgentState::Started,
            project: String::new(),
            prompt: String::new(),
            message: String::new(),
            started_at: 0,
            updated_at: 0,
            since: 0,
            call: None,
            transcript: None,
            title: None,
            first_prompt: String::new(),
            turns: Vec::new(),
            pid: None,
            cwd: None,
            model: None,
            context_tokens: None,
            permission_mode: None,
            subagent_count: 0,
            todo_done: 0,
            todo_total: 0,
            unseen: false,
            from_transcript: false,
            hook_updated_at: 0,
        }
    }
}

impl AgentSession {
    pub fn key(&self) -> String {
        format!("{}\u{0001}{}", self.harness, self.id)
    }

    pub fn shown_title(&self) -> &str {
        if let Some(t) = self.title.as_deref().filter(|s| !s.is_empty()) {
            return t;
        }
        if !self.first_prompt.is_empty() {
            return &self.first_prompt;
        }
        if !self.prompt.is_empty() {
            return &self.prompt;
        }
        &self.name
    }

    /// 展开列表与详情显示的状态（曾完成过但仍在空闲窗口内视为 Done/Idle，遵循 BrimDeck 规则）。
    pub fn page_state(&self) -> AgentState {
        if self.state == AgentState::Idle
            && self
                .turns
                .last()
                .is_some_and(|t| matches!(t.end, AgentTurnEnd::Done | AgentTurnEnd::Stopped))
        {
            AgentState::Done
        } else {
            self.state
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSessions {
    sessions: HashMap<String, AgentSession>,
}

impl AgentSessions {
    pub fn storage_path() -> PathBuf {
        crate::model::config_dir().join("agent-sessions.json")
    }

    pub fn load(now_unix: i64, retention: HistoryRetention) -> Self {
        let p = Self::storage_path();
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(list) = serde_json::from_str::<Vec<AgentSession>>(&raw) {
                let mut store = Self::default();
                store.restore(list, now_unix, retention);
                return store;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let p = Self::storage_path();
        if let Ok(json) = serde_json::to_string(&self.all()) {
            let _ = crate::model::atomic_write(&p, json.as_bytes());
        }
    }

    pub fn restore(
        &mut self,
        kept: Vec<AgentSession>,
        now_unix: i64,
        retention: HistoryRetention,
    ) -> bool {
        let keep_secs = retention_secs(retention);
        let before = self.sessions.len();
        for mut s in kept {
            if s.harness.is_empty() || s.id.is_empty() {
                continue;
            }
            if let Some(secs) = keep_secs {
                if now_unix.saturating_sub(s.updated_at) > secs {
                    continue;
                }
            }
            // 重启恢复时不再等待未完成的用户审批/工作态，收敛为 Idle/Unknown
            if s.state.busy() {
                s.state = AgentState::Idle;
                s.call = None;
                for t in &mut s.turns {
                    if t.end == AgentTurnEnd::Running {
                        t.end = AgentTurnEnd::Unknown;
                        t.ended_at = Some(s.updated_at);
                    }
                }
            }
            let key = s.key();
            self.sessions.entry(key).or_insert(s);
        }
        self.age(now_unix, retention) || self.sessions.len() != before
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn all(&self) -> Vec<AgentSession> {
        let mut v: Vec<AgentSession> = self.sessions.values().cloned().collect();
        v.sort_by(|a, b| {
            a.state
                .rank()
                .cmp(&b.state.rank())
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.harness.cmp(&b.harness))
                .then_with(|| a.id.cmp(&b.id))
        });
        v
    }

    pub fn active(&self, now_unix: i64) -> Vec<AgentSession> {
        self.all()
            .into_iter()
            .filter(|s| {
                s.state.busy()
                    || (s.state == AgentState::Done
                        && now_unix.saturating_sub(s.updated_at) < DONE_FOR_SECS)
            })
            .collect()
    }

    pub fn find(&self, harness: &str, id: &str) -> Option<&AgentSession> {
        self.sessions.get(&format!("{harness}\u{0001}{id}"))
    }

    pub fn find_by_key(&self, key: &str) -> Option<&AgentSession> {
        self.sessions.get(key)
    }

    pub fn apply(&mut self, msg: &NoticeMessage, now_unix: i64) -> bool {
        if msg.msg_type != msg_type::AGENT {
            return false;
        }
        let Some(state) = AgentState::parse(msg.state.as_deref()) else {
            return false;
        };
        let harness = msg.app_id.as_deref().unwrap_or("").trim();
        let id = msg.session.as_deref().unwrap_or("").trim();
        if harness.is_empty() || id.is_empty() {
            return false;
        }
        let key = format!("{harness}\u{0001}{id}");
        if state == AgentState::Ended {
            return self.sessions.remove(&key).is_some();
        }

        let before = self.sessions.get(&key).cloned();
        let title_str = msg
            .title
            .as_deref()
            .map(clean_single_line)
            .unwrap_or_default();
        let fresh = state == AgentState::Working && !title_str.is_empty();

        // 若正在等待某个 tool call 的审批/回答，其它无关 tool call 的 Working 报告仅续期，不结束等待
        if !fresh && state == AgentState::Working {
            if let Some(ref b) = before {
                if b.state.waits() {
                    if let (Some(pending), Some(incoming)) = (
                        b.call.as_deref().filter(|s| !s.is_empty()),
                        msg.call.as_deref().filter(|s| !s.is_empty()),
                    ) {
                        if incoming != pending {
                            let mut kept = b.clone();
                            kept.updated_at = now_unix;
                            self.sessions.insert(key, kept);
                            return false;
                        }
                    }
                }
            }
        }

        if state == AgentState::Started {
            if let Some(ref b) = before {
                if b.state.busy() {
                    let mut kept = b.clone();
                    kept.updated_at = now_unix;
                    self.sessions.insert(key, kept);
                }
                return false;
            }
        }

        if state == AgentState::Idle
            && before.as_ref().is_some_and(|b| b.state == AgentState::Done)
        {
            return false;
        }

        let pick = |new_val: Option<&str>, kept: Option<&str>| -> String {
            match new_val.map(|s| clean_single_line(s)).filter(|s| !s.is_empty()) {
                Some(s) => s,
                None => kept.unwrap_or("").to_string(),
            }
        };

        let b_ref = before.as_ref();
        let name = pick(msg.app_name.as_deref(), Some(b_ref.map_or(harness, |b| b.name.as_str())));
        let project = pick(msg.context.as_deref(), b_ref.map(|b| b.project.as_str()));
        let prompt = pick(msg.title.as_deref(), b_ref.map(|b| b.prompt.as_str()));
        let message = if fresh {
            pick(msg.body.as_deref(), Some(""))
        } else {
            pick(msg.body.as_deref(), b_ref.map(|b| b.message.as_str()))
        };
        let since = if b_ref.is_some_and(|b| state.waits() || b.state.busy()) && !fresh {
            b_ref.unwrap().since
        } else {
            now_unix
        };
        let call = if state.waits() {
            msg.call
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        let transcript = msg
            .transcript
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| b_ref.and_then(|b| b.transcript.clone()));
        let first_prompt = b_ref
            .map(|b| b.first_prompt.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| if fresh { title_str } else { String::new() });

        let mut next = AgentSession {
            harness: harness.to_string(),
            name,
            id: id.to_string(),
            state,
            project,
            prompt,
            message,
            started_at: b_ref.map_or(now_unix, |b| b.started_at),
            updated_at: now_unix,
            since,
            call,
            transcript,
            title: b_ref.and_then(|b| b.title.clone()),
            first_prompt,
            turns: turn_step(b_ref, state, fresh, now_unix, since),
            pid: b_ref.and_then(|b| b.pid),
            cwd: b_ref.and_then(|b| b.cwd.clone()),
            model: b_ref.and_then(|b| b.model.clone()),
            context_tokens: b_ref.and_then(|b| b.context_tokens),
            permission_mode: b_ref.and_then(|b| b.permission_mode.clone()),
            subagent_count: b_ref.map_or(0, |b| b.subagent_count),
            todo_done: b_ref.map_or(0, |b| b.todo_done),
            todo_total: b_ref.map_or(0, |b| b.todo_total),
            unseen: state == AgentState::Done || state.waits() || b_ref.is_some_and(|b| b.unseen),
            from_transcript: false,
            hook_updated_at: now_unix,
        };
        // 将最新 prompt / message 更新进 Turn 记录
        if let Some(last) = next.turns.last_mut() {
            if fresh {
                last.prompt = next.prompt.clone();
            } else if last.prompt.is_empty() && !next.prompt.is_empty() {
                last.prompt = next.prompt.clone();
            }
            if state == AgentState::Done {
                last.reply = next.message.clone();
            }
        }

        let changed = match &before {
            None => true,
            Some(b) => {
                let mut cmp = b.clone();
                cmp.updated_at = now_unix;
                cmp != next
            }
        };
        self.sessions.insert(key, next);
        self.trim_limit();
        changed
    }

    pub fn answered(&mut self, harness: &str, id: &str, now_unix: i64) -> bool {
        let key = format!("{harness}\u{0001}{id}");
        let Some(cur) = self.sessions.get_mut(&key) else {
            return false;
        };
        if !cur.state.waits() {
            return false;
        }
        cur.state = AgentState::Working;
        cur.call = None;
        cur.updated_at = now_unix;
        true
    }

    pub fn interrupted(&mut self, harness: &str, id: &str, now_unix: i64) -> bool {
        let key = format!("{harness}\u{0001}{id}");
        let Some(cur) = self.sessions.get_mut(&key) else {
            return false;
        };
        if !cur.state.busy() {
            return false;
        }
        cur.state = AgentState::Idle;
        cur.call = None;
        cur.updated_at = now_unix;
        if let Some(last) = cur.turns.last_mut().filter(|t| t.end == AgentTurnEnd::Running) {
            last.end = AgentTurnEnd::Stopped;
            last.ended_at = Some(now_unix);
            if last.reply.is_empty() {
                last.reply = cur.message.clone();
            }
        }
        true
    }

    pub fn set_title(&mut self, harness: &str, id: &str, title: Option<String>) -> bool {
        let key = format!("{harness}\u{0001}{id}");
        let Some(cur) = self.sessions.get_mut(&key) else {
            return false;
        };
        let cleaned = title
            .as_deref()
            .map(clean_single_line)
            .filter(|s| !s.is_empty());
        if cur.title == cleaned {
            return false;
        }
        cur.title = cleaned;
        true
    }

    pub fn set_last_prompt(&mut self, harness: &str, id: &str, prompt: Option<String>) -> bool {
        let key = format!("{harness}\u{0001}{id}");
        let Some(cur) = self.sessions.get_mut(&key) else {
            return false;
        };
        let Some(cleaned) = prompt
            .as_deref()
            .map(clean_single_line)
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        if let Some(last) = cur.turns.last_mut() {
            if last.prompt.is_empty() {
                last.prompt = cleaned.clone();
                if cur.first_prompt.is_empty() {
                    cur.first_prompt = cleaned.clone();
                }
                if cur.prompt.is_empty() {
                    cur.prompt = cleaned;
                }
                return true;
            }
        }
        false
    }

    pub fn forget(&mut self, harness: &str, id: &str) -> bool {
        self.sessions.remove(&format!("{harness}\u{0001}{id}")).is_some()
    }

    pub fn clear(&mut self) {
        self.sessions.clear();
    }

    /// Phase 1 防卡死老化：
    /// - Working / Approval / Question 静默超过 30 分钟自动收敛为 Idle 并关闭未结束轮次；
    /// - Done 超过 10 分钟转为 Idle；
    /// - 超过保留期（默认 24 小时）的空闲会话自动清理。
    pub fn age(&mut self, now_unix: i64, retention: HistoryRetention) -> bool {
        let mut changed = false;
        for s in self.sessions.values_mut() {
            let silent = now_unix.saturating_sub(s.updated_at);
            if s.state.busy() && silent >= WORKING_SILENCE_SECS {
                s.state = AgentState::Idle;
                s.call = None;
                if let Some(last) = s.turns.last_mut().filter(|t| t.end == AgentTurnEnd::Running) {
                    last.end = AgentTurnEnd::Stopped;
                    last.ended_at = Some(now_unix);
                }
                changed = true;
            } else if s.state == AgentState::Done && silent >= DONE_FOR_SECS {
                s.state = AgentState::Idle;
                changed = true;
            }
        }
        let keep_secs = retention_secs(retention).unwrap_or(RECORD_AFTER_SECS);
        let before = self.sessions.len();
        self.sessions
            .retain(|_, s| s.state.busy() || now_unix.saturating_sub(s.updated_at) <= keep_secs);
        changed || self.sessions.len() != before
    }

    /// Phase 1 进程存活校验：活跃会话静默 >= 30s 且关联 PID 已退出时，自动收尾并返还 `(harness, id)` 以清理挂起审批。
    pub fn close_dead_pid_sessions<F>(&mut self, now_unix: i64, is_alive: F) -> Vec<(String, String)>
    where
        F: Fn(u32) -> bool,
    {
        let mut closed = Vec::new();
        for s in self.sessions.values_mut() {
            if !s.state.busy() {
                continue;
            }
            let Some(pid) = s.pid else { continue };
            if now_unix.saturating_sub(s.updated_at) < DEAD_PID_QUIET_SECS {
                continue;
            }
            if !is_alive(pid) {
                s.state = AgentState::Idle;
                s.call = None;
                s.updated_at = now_unix;
                if let Some(last) = s.turns.last_mut().filter(|t| t.end == AgentTurnEnd::Running) {
                    last.end = AgentTurnEnd::Stopped;
                    last.ended_at = Some(now_unix);
                }
                closed.push((s.harness.clone(), s.id.clone()));
            }
        }
        closed
    }

    /// Phase 1 前台窗口自动已读：当用户切回对应 Agent 窗口或项目目录时自动清除 `unseen`。
    pub fn mark_read_for_foreground(&mut self, fg_pid: Option<u32>, fg_title: &str) -> bool {
        let low_title = fg_title.trim().to_ascii_lowercase();
        let mut changed = false;
        for s in self.sessions.values_mut() {
            if !s.unseen {
                continue;
            }
            let pid_hit = fg_pid.is_some() && s.pid == fg_pid;
            let proj_hit = !low_title.is_empty()
                && !s.project.is_empty()
                && s.project.len() >= 2
                && low_title.contains(&s.project.to_ascii_lowercase());
            if pid_hit || proj_hit {
                s.unseen = false;
                changed = true;
            }
        }
        changed
    }

    /// Phase 2 免 Hook 转录融合（严格遵循 Hook 优先于 Transcript 仲裁）。
    pub fn merge_transcript_snapshot(
        &mut self,
        snap: &crate::agent::transcripts::TranscriptSnapshot,
        now_unix: i64,
    ) -> bool {
        if snap.harness.is_empty() || snap.session_id.is_empty() {
            return false;
        }
        let key = format!("{}\u{0001}{}", snap.harness, snap.session_id);
        if let Some(cur) = self.sessions.get_mut(&key) {
            let mut changed = false;
            if snap.pid.is_some() && cur.pid != snap.pid {
                cur.pid = snap.pid;
                changed = true;
            }
            if snap.cwd.is_some() && cur.cwd != snap.cwd {
                cur.cwd = snap.cwd.clone();
                changed = true;
            }
            if snap.model.is_some() && cur.model != snap.model {
                cur.model = snap.model.clone();
                changed = true;
            }
            if snap.context_tokens.is_some() && cur.context_tokens != snap.context_tokens {
                cur.context_tokens = snap.context_tokens;
                changed = true;
            }
            if snap.permission_mode.is_some() && cur.permission_mode != snap.permission_mode {
                cur.permission_mode = snap.permission_mode.clone();
                changed = true;
            }
            if cur.subagent_count != snap.subagent_count {
                cur.subagent_count = snap.subagent_count;
                changed = true;
            }
            if cur.todo_done != snap.todo_done || cur.todo_total != snap.todo_total {
                cur.todo_done = snap.todo_done;
                cur.todo_total = snap.todo_total;
                changed = true;
            }
            if cur.transcript.is_none() && !snap.transcript_path.is_empty() {
                cur.transcript = Some(snap.transcript_path.clone());
                changed = true;
            }
            if cur.project.is_empty() && !snap.project.is_empty() {
                cur.project = snap.project.clone();
                changed = true;
            }
            // Hook 近期活跃时（120 秒内），保留 Hook 状态权威，仅做字段增强；否则允许转录接管状态
            let hook_fresh = !cur.from_transcript
                && cur.hook_updated_at > 0
                && now_unix.saturating_sub(cur.hook_updated_at) < HOOK_PRIORITY_WINDOW_SECS;
            if !hook_fresh && snap.updated_at >= cur.updated_at {
                if cur.state != snap.state {
                    cur.state = snap.state;
                    changed = true;
                }
                if !snap.prompt.is_empty() && cur.prompt != snap.prompt {
                    cur.prompt = snap.prompt.clone();
                    if cur.first_prompt.is_empty() {
                        cur.first_prompt = snap.prompt.clone();
                    }
                    changed = true;
                }
                if !snap.message.is_empty() && cur.message != snap.message {
                    cur.message = snap.message.clone();
                    changed = true;
                }
                cur.updated_at = snap.updated_at;
            }
            return changed;
        }

        let name = if snap.harness == "codex" {
            "Codex".to_string()
        } else {
            "Claude Code".to_string()
        };
        let sess = AgentSession {
            harness: snap.harness.clone(),
            name,
            id: snap.session_id.clone(),
            state: snap.state,
            project: snap.project.clone(),
            prompt: snap.prompt.clone(),
            message: snap.message.clone(),
            started_at: snap.updated_at,
            updated_at: snap.updated_at,
            since: snap.updated_at,
            call: None,
            transcript: Some(snap.transcript_path.clone()),
            title: None,
            first_prompt: snap.prompt.clone(),
            turns: vec![AgentTurn {
                prompt: snap.prompt.clone(),
                started_at: snap.updated_at,
                ended_at: if snap.state.busy() { None } else { Some(snap.updated_at) },
                end: if snap.state.busy() {
                    AgentTurnEnd::Running
                } else if snap.state == AgentState::Done {
                    AgentTurnEnd::Done
                } else {
                    AgentTurnEnd::Stopped
                },
                reply: snap.message.clone(),
            }],
            pid: snap.pid,
            cwd: snap.cwd.clone(),
            model: snap.model.clone(),
            context_tokens: snap.context_tokens,
            permission_mode: snap.permission_mode.clone(),
            subagent_count: snap.subagent_count,
            todo_done: snap.todo_done,
            todo_total: snap.todo_total,
            unseen: snap.state == AgentState::Done || snap.state.waits(),
            from_transcript: true,
            hook_updated_at: 0,
        };
        self.sessions.insert(key, sess);
        self.trim_limit();
        true
    }

    fn trim_limit(&mut self) {
        if self.sessions.len() <= LIMIT_SESSIONS {
            return;
        }
        let mut by_time: Vec<(String, i64)> = self
            .sessions
            .iter()
            .map(|(k, s)| (k.clone(), s.updated_at))
            .collect();
        by_time.sort_by_key(|(_, t)| *t);
        let remove = self.sessions.len() - LIMIT_SESSIONS;
        for (k, _) in by_time.into_iter().take(remove) {
            self.sessions.remove(&k);
        }
    }
}

fn turn_step(
    before: Option<&AgentSession>,
    state: AgentState,
    fresh: bool,
    now_unix: i64,
    since: i64,
) -> Vec<AgentTurn> {
    let mut turns = before.map(|b| b.turns.clone()).unwrap_or_default();
    let has_open = turns.last().is_some_and(|t| t.end == AgentTurnEnd::Running);

    if fresh {
        if has_open {
            if let Some(last) = turns.last_mut() {
                last.end = AgentTurnEnd::Done;
                last.ended_at = Some(now_unix);
            }
        }
        turns.push(AgentTurn {
            started_at: now_unix,
            ..Default::default()
        });
    } else if state.busy() {
        if !has_open {
            turns.push(AgentTurn {
                started_at: since,
                ..Default::default()
            });
        }
    } else if state == AgentState::Done {
        if !has_open {
            turns.push(AgentTurn {
                started_at: before.map_or(now_unix, |b| b.since),
                ..Default::default()
            });
        }
        if let Some(last) = turns.last_mut() {
            last.end = AgentTurnEnd::Done;
            last.ended_at = Some(now_unix);
        }
    } else if state == AgentState::Idle && has_open {
        let msg = before.map(|b| b.message.clone()).unwrap_or_default();
        if let Some(last) = turns.last_mut() {
            last.end = AgentTurnEnd::Stopped;
            last.ended_at = Some(now_unix);
            if last.reply.is_empty() {
                last.reply = msg;
            }
        }
    }

    if turns.len() > LIMIT_TURNS {
        let drop_n = turns.len() - LIMIT_TURNS;
        turns.drain(0..drop_n);
    }
    turns
}

fn retention_secs(r: HistoryRetention) -> Option<i64> {
    r.max_age_secs()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentLabel {
    Approval,
    Question,
    Waiting(usize),
    Elapsed(i64),
    Working(usize),
    Done,
}

impl AgentLabel {
    pub fn text(self) -> String {
        match self {
            AgentLabel::Approval => "待批准".into(),
            AgentLabel::Question => "待回答".into(),
            AgentLabel::Waiting(n) => format!("{n} 个待处理"),
            AgentLabel::Elapsed(secs) => format_elapsed(secs.max(0)),
            AgentLabel::Working(n) => format!("{n} 个运行中"),
            AgentLabel::Done => "已完成".into(),
        }
    }

    pub fn is_waiting(self) -> bool {
        matches!(
            self,
            AgentLabel::Approval | AgentLabel::Question | AgentLabel::Waiting(_)
        )
    }
}

pub fn format_elapsed(secs: i64) -> String {
    let s = secs.max(0);
    let hours = s / 3600;
    let mins = (s % 3600) / 60;
    let rem = s % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        format!("{mins}:{rem:02}")
    }
}

#[derive(Clone, Debug)]
pub struct AgentStack {
    pub shown: Vec<AgentSession>,
    pub front: AgentSession,
    pub label: AgentLabel,
    pub count: usize,
}

impl AgentStack {
    pub fn order(active: &[AgentSession]) -> Vec<AgentSession> {
        let mut sorted: Vec<AgentSession> = active.to_vec();
        sorted.sort_by(|a, b| {
            a.state
                .rank()
                .cmp(&b.state.rank())
                .then_with(|| {
                    if a.state.waits() {
                        a.updated_at.cmp(&b.updated_at)
                    } else {
                        b.updated_at.cmp(&a.updated_at)
                    }
                })
                .then_with(|| a.harness.cmp(&b.harness))
                .then_with(|| a.id.cmp(&b.id))
        });
        // 同一工具的会话聚合在一起，按最紧急出现顺序排
        let mut group_order: Vec<String> = Vec::new();
        for s in &sorted {
            if !group_order.contains(&s.harness) {
                group_order.push(s.harness.clone());
            }
        }
        let mut out = Vec::with_capacity(sorted.len());
        for h in group_order {
            for s in &sorted {
                if s.harness == h {
                    out.push(s.clone());
                }
            }
        }
        out
    }

    pub fn of(active: &[AgentSession], now_unix: i64) -> Option<Self> {
        if active.is_empty() {
            return None;
        }
        let ordered = Self::order(active);
        let front = ordered[0].clone();
        let mut shown: Vec<AgentSession> = ordered.into_iter().take(MAX_STACK_SHOWN).collect();
        shown.reverse(); // 左低优先、右高优先（最紧急在最右最上层）

        let waiting = active.iter().filter(|s| s.state.waits()).count();
        let working = active
            .iter()
            .filter(|s| s.state == AgentState::Working)
            .count();
        let (label, count) = if waiting > 1 {
            (AgentLabel::Waiting(waiting), waiting)
        } else if waiting == 1 {
            (
                if front.state == AgentState::Question {
                    AgentLabel::Question
                } else {
                    AgentLabel::Approval
                },
                1,
            )
        } else if working > 1 {
            (AgentLabel::Working(working), working)
        } else if working == 1 {
            (
                AgentLabel::Elapsed(now_unix.saturating_sub(front.since)),
                1,
            )
        } else {
            (AgentLabel::Done, active.len())
        };
        Some(Self {
            shown,
            front,
            label,
            count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_msg(harness: &str, sess: &str, state: &str, title: Option<&str>, call: Option<&str>) -> NoticeMessage {
        NoticeMessage {
            msg_type: msg_type::AGENT.into(),
            app_id: Some(harness.into()),
            app_name: Some(harness.into()),
            session: Some(sess.into()),
            state: Some(state.into()),
            title: title.map(str::to_string),
            call: call.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn waiting_call_guard_ignores_unrelated_tool_calls() {
        let mut s = AgentSessions::default();
        s.apply(&agent_msg("claude", "s1", agent_states::WORKING, Some("fix tests"), None), 100);
        s.apply(&agent_msg("claude", "s1", agent_states::APPROVAL, Some("请求运行"), Some("CALL_WAIT")), 105);
        assert_eq!(s.find("claude", "s1").unwrap().state, AgentState::Approval);

        // 其他并行 call 完成不解除审批等待
        assert!(!s.apply(&agent_msg("claude", "s1", agent_states::WORKING, None, Some("OTHER_CALL")), 108));
        assert_eq!(s.find("claude", "s1").unwrap().state, AgentState::Approval);

        // 同 call 结束则恢复 Working
        assert!(s.apply(&agent_msg("claude", "s1", agent_states::WORKING, None, Some("CALL_WAIT")), 110));
        assert_eq!(s.find("claude", "s1").unwrap().state, AgentState::Working);
    }

    #[test]
    fn turn_history_caps_at_twenty_and_stack_prioritizes_waiting() {
        let mut s = AgentSessions::default();
        for i in 0..25 {
            let t = i * 10;
            s.apply(&agent_msg("claude", "s1", agent_states::WORKING, Some(&format!("p{i}")), None), t);
            s.apply(&agent_msg("claude", "s1", agent_states::DONE, None, None), t + 5);
        }
        let sess = s.find("claude", "s1").unwrap();
        assert_eq!(sess.turns.len(), LIMIT_TURNS);
        assert_eq!(sess.turns.first().unwrap().prompt, "p5");
        assert_eq!(sess.turns.last().unwrap().prompt, "p24");

        // 加入等待审批会话应排在最前面
        s.apply(&agent_msg("codex", "s2", agent_states::APPROVAL, Some("approve"), Some("C2")), 300);
        let active = s.active(305);
        let stack = AgentStack::of(&active, 305).unwrap();
        assert_eq!(stack.front.harness, "codex");
        assert_eq!(stack.shown.last().unwrap().harness, "codex");
        assert_eq!(stack.label, AgentLabel::Approval);
    }
}
