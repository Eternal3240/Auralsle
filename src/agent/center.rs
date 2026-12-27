//! Agent 运行协调中心（对标 `BrimDeck/AgentCenter.cs` + `NoticeCenter.cs` Agent 部分）。
//!
//! 统一维护：
//! - 命名管道服务端生命周期与接入分发
//! - 所有 Agent 会话状态与 20 轮对话历史
//! - 阻塞等待审批与提问的挂起请求队列（支持“仅在岛上处理”与“仅提醒”）
//! - 3 秒间隔本地盘转录监控（识别用户终端中断）与后台会话命名读取
//! - UI 状态通知与样例触发

use crate::agent::harnesses::find_harness;
use crate::agent::pipe::{
    create_signal_event, notify_wait_ready, NoticePipeServer, PipeAnswer, WaitHandle,
};
use crate::agent::protocol::{
    agent_ask_parts, agent_done_parts, agent_key_done, agent_key_for, agent_key_start,
    clean_single_line, msg_result, msg_type, wait_result, NoticeActionInfo, NoticeAnswer,
    NoticeMessage, NoticeOption, NoticeQuestion, KEY_ALLOW, KEY_DENY, KEY_TERMINAL,
};
use crate::agent::sessions::{AgentSession, AgentSessions, AgentState};
use crate::agent::styles::{AgentMoment, AgentMomentLook, AgentSettings, AgentShow, AgentStyle};
use crate::agent::transcripts::{
    file_length, is_interrupted_record, is_local_drive_path, read_last_prompt, read_session_title,
    TranscriptTail, INTERRUPT_MARK,
};
use crate::notice_general::HistoryRetention;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct PendingAsk {
    pub id: u64,
    pub replace_key: String,
    pub harness: String,
    pub session_id: String,
    pub tool_name: String,
    pub project: String,
    pub title: String,
    pub body: String,
    pub code: String,
    pub actions: Vec<NoticeActionInfo>,
    pub questions: Vec<NoticeQuestion>,
    pub only_told: bool,
    pub awaited: bool,
    pub sample: bool,
    pub created_at_unix: i64,
}

#[derive(Clone, Debug)]
pub struct AgentNoticeEvent {
    pub stop: bool,
    pub replace_key: String,
    pub ask_id: Option<u64>,
    pub harness: String,
    pub app_name: String,
    pub context: String,
    pub title: String,
    pub body: String,
    pub code: String,
    pub moment: AgentMoment,
    pub look: AgentMomentLook,
    pub is_question: bool,
    pub only_told: bool,
    pub actions: Vec<NoticeActionInfo>,
    pub questions: Vec<NoticeQuestion>,
}

struct AskEntry {
    ask: PendingAsk,
    reply_tx: Option<(mpsc::Sender<NoticeMessage>, usize)>,
}

pub struct AgentCenter {
    sessions: Mutex<AgentSessions>,
    settings: Mutex<AgentSettings>,
    asks: Mutex<Vec<AskEntry>>,
    outbound: Mutex<Vec<AgentNoticeEvent>>,
    starting: Mutex<HashSet<String>>,
    tails: Mutex<HashMap<String, TranscriptTail>>,
    titling: Mutex<HashSet<String>>,
    prompt_read: Mutex<HashMap<String, i64>>,
    pipe: Mutex<Option<NoticePipeServer>>,
    pipe_error: Mutex<Option<String>>,
    next_ask_id: AtomicU64,
    last_watch_t: Mutex<f64>,
    last_age_t: Mutex<f64>,
    watching: Mutex<bool>,
}

pub fn center() -> &'static AgentCenter {
    static CENTER: OnceLock<AgentCenter> = OnceLock::new();
    CENTER.get_or_init(AgentCenter::init)
}

impl AgentCenter {
    fn init() -> Self {
        let now_unix = chrono::Utc::now().timestamp();
        let (settings, sessions) = if cfg!(test) {
            (AgentSettings::default(), AgentSessions::default())
        } else {
            (
                AgentSettings::load(),
                AgentSessions::load(now_unix, HistoryRetention::Days1),
            )
        };
        Self {
            sessions: Mutex::new(sessions),
            settings: Mutex::new(settings),
            asks: Mutex::new(Vec::new()),
            outbound: Mutex::new(Vec::new()),
            starting: Mutex::new(HashSet::new()),
            tails: Mutex::new(HashMap::new()),
            titling: Mutex::new(HashSet::new()),
            prompt_read: Mutex::new(HashMap::new()),
            pipe: Mutex::new(None),
            pipe_error: Mutex::new(None),
            next_ask_id: AtomicU64::new(1),
            last_watch_t: Mutex::new(0.0),
            last_age_t: Mutex::new(0.0),
            watching: Mutex::new(false),
        }
    }

    pub fn start_server_if_needed(&self) {
        if cfg!(test) {
            return;
        }
        let mut guard = self.pipe.lock().unwrap();
        if guard.is_some() {
            return;
        }
        let handler = Arc::new(|msg: &NoticeMessage| center().handle_pipe_message(msg));
        match NoticePipeServer::start(handler, None) {
            Ok(srv) => {
                *guard = Some(srv);
                *self.pipe_error.lock().unwrap() = None;
            }
            Err(e) => {
                *self.pipe_error.lock().unwrap() = Some(format!("无法启动命名管道：{e}"));
            }
        }
    }

    pub fn stop_server(&self) {
        let srv = self.pipe.lock().unwrap().take();
        if let Some(mut s) = srv {
            s.stop();
        }
        self.sessions.lock().unwrap().save();
    }

    pub fn pipe_error(&self) -> Option<String> {
        self.pipe_error.lock().unwrap().clone()
    }

    pub fn settings_snapshot(&self) -> AgentSettings {
        self.settings.lock().unwrap().clone()
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut AgentSettings)) {
        let mut g = self.settings.lock().unwrap();
        f(&mut g);
        g.normalize();
        g.save();
    }

    pub fn all_sessions(&self) -> Vec<AgentSession> {
        self.sessions.lock().unwrap().all()
    }

    pub fn active_sessions(&self, now_unix: i64) -> Vec<AgentSession> {
        self.sessions.lock().unwrap().active(now_unix)
    }

    pub fn find_session(&self, harness: &str, id: &str) -> Option<AgentSession> {
        self.sessions.lock().unwrap().find(harness, id).cloned()
    }

    pub fn pending_asks(&self) -> Vec<PendingAsk> {
        self.asks
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.ask.clone())
            .collect()
    }

    pub fn ask_for_session(&self, harness: &str, session_id: &str) -> Option<PendingAsk> {
        let asks = self.asks.lock().unwrap();
        asks.iter()
            .find(|e| e.ask.harness == harness && e.ask.session_id == session_id)
            .map(|e| e.ask.clone())
    }

    pub fn ask_by_id(&self, id: u64) -> Option<PendingAsk> {
        self.asks
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.ask.id == id)
            .map(|e| e.ask.clone())
    }

    pub fn ask_by_replace_key(&self, key: &str) -> Option<PendingAsk> {
        self.asks
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.ask.replace_key == key)
            .map(|e| e.ask.clone())
    }

    pub fn front_ask(&self) -> Option<PendingAsk> {
        let asks = self.asks.lock().unwrap();
        asks.iter()
            .find(|e| e.ask.awaited)
            .or_else(|| asks.first())
            .map(|e| e.ask.clone())
    }

    pub fn drain_outbound(&self) -> Vec<AgentNoticeEvent> {
        let mut g = self.outbound.lock().unwrap();
        std::mem::take(&mut *g)
    }

    pub fn mark_seen(&self, harness: &str) {
        if find_harness(harness).is_none() {
            return;
        }
        let mut g = self.settings.lock().unwrap();
        if g.harnesses_seen.insert(harness.to_string()) {
            g.save();
        }
    }

    pub fn clear_seen(&self, harness_ids: &[String]) {
        if harness_ids.is_empty() {
            return;
        }
        let mut g = self.settings.lock().unwrap();
        let mut changed = false;
        for id in harness_ids {
            if g.harnesses_seen.remove(id) {
                changed = true;
            }
        }
        if changed {
            g.save();
        }
    }

    pub fn handle_pipe_message(&self, msg: &NoticeMessage) -> PipeAnswer {
        let mut validated = msg.clone();
        if let Some(reason) = validated.validate() {
            return PipeAnswer::immediate(NoticeMessage::reply(
                msg_result::REJECTED,
                Some(reason),
                validated.event_id.as_deref(),
            ));
        }

        let now_unix = chrono::Utc::now().timestamp();
        match validated.msg_type.as_str() {
            msg_type::AGENT => {
                let reply = self.handle_agent_report(&validated, now_unix);
                PipeAnswer::immediate(reply)
            }
            msg_type::CLOSE => {
                if let Some(rep) = validated.replace_id.as_deref() {
                    self.close_ask_by_key(rep, false);
                }
                PipeAnswer::immediate(NoticeMessage::reply(
                    msg_result::ACCEPTED,
                    None,
                    validated.event_id.as_deref(),
                ))
            }
            msg_type::REMOVE => {
                let key = validated
                    .replace_id
                    .as_deref()
                    .or(validated.notice_id.as_deref());
                if let Some(k) = key {
                    self.close_ask_by_key(k, false);
                }
                PipeAnswer::immediate(NoticeMessage::reply(
                    msg_result::ACCEPTED,
                    None,
                    validated.event_id.as_deref(),
                ))
            }
            msg_type::NOTIFY => self.handle_notify(&validated, now_unix),
            msg_type::STATUS => PipeAnswer::immediate(NoticeMessage {
                msg_type: msg_type::REPLY.into(),
                result: Some(msg_result::ACCEPTED.into()),
                state: Some("server".into()),
                event_id: validated.event_id,
                ..Default::default()
            }),
            _ => PipeAnswer::immediate(NoticeMessage::reply(
                msg_result::ACCEPTED,
                None,
                validated.event_id.as_deref(),
            )),
        }
    }

    fn handle_agent_report(&self, msg: &NoticeMessage, now_unix: i64) -> NoticeMessage {
        let harness = msg.app_id.as_deref().unwrap_or("").trim().to_string();
        let id = msg.session.as_deref().unwrap_or("").trim().to_string();
        if AgentState::parse(msg.state.as_deref()).is_some() && !id.is_empty() {
            self.mark_seen(&harness);
        }

        let (before, after) = {
            let mut store = self.sessions.lock().unwrap();
            let before = store.find(&harness, &id).cloned();
            let _changed = store.apply(msg, now_unix);
            let after = store.find(&harness, &id).cloned();
            (before, after)
        };

        let key_internal = format!("{harness}\u{0001}{id}");
        let prompted = msg.title.as_deref().is_some_and(|s| !s.is_empty())
            && after.as_ref().is_some_and(|s| s.state == AgentState::Working)
            && !(before.as_ref().is_some_and(|b| b.state.busy())
                && before.as_ref().map(|b| &b.prompt) == after.as_ref().map(|a| &a.prompt));

        match &after {
            None => {
                self.starting.lock().unwrap().remove(&key_internal);
                self.tails.lock().unwrap().remove(&key_internal);
            }
            Some(sess) => {
                if before.is_none() && sess.state == AgentState::Started {
                    self.starting.lock().unwrap().insert(key_internal.clone());
                } else if sess.state.busy() {
                    let first = self.starting.lock().unwrap().remove(&key_internal)
                        || before.is_none();
                    if first || prompted {
                        self.post_agent_prompt(sess, first, prompted);
                    }
                } else if sess.state == AgentState::Done {
                    self.starting.lock().unwrap().remove(&key_internal);
                }

                if !sess.state.waits() {
                    self.close_ask_by_key(&agent_key_for(&harness, &id), false);
                }

                if (msg.title.as_deref().is_some_and(|s| !s.is_empty())
                    && sess.state == AgentState::Working)
                    || !before.as_ref().is_some_and(|b| b.state.busy())
                    || !self.tails.lock().unwrap().contains_key(&key_internal)
                {
                    self.follow_transcript(sess);
                }

                if before.is_none()
                    || (sess.state == AgentState::Done
                        && before.as_ref().is_some_and(|b| b.state != AgentState::Done))
                {
                    self.spawn_title_read(sess);
                }

                if sess
                    .turns
                    .last()
                    .is_some_and(|t| t.prompt.is_empty())
                    && sess.transcript.is_some()
                {
                    self.spawn_last_prompt_read(sess);
                }
            }
        }

        NoticeMessage::reply(msg_result::ACCEPTED, None, msg.event_id.as_deref())
    }

    fn post_agent_prompt(&self, sess: &AgentSession, first: bool, prompted: bool) {
        let look = self
            .settings
            .lock()
            .unwrap()
            .style_for(&sess.harness)
            .of(AgentMoment::Start)
            .clone();
        if look.show == AgentShow::None {
            return;
        }
        let body = if prompted {
            sess.prompt.clone()
        } else {
            String::new()
        };
        let title = if first {
            "会话开始".to_string()
        } else {
            "开始处理指令".to_string()
        };
        self.outbound.lock().unwrap().push(AgentNoticeEvent {
            stop: false,
            replace_key: agent_key_start(&sess.harness, &sess.id),
            ask_id: None,
            harness: sess.harness.clone(),
            app_name: sess.name.clone(),
            context: sess.project.clone(),
            title,
            body,
            code: String::new(),
            moment: AgentMoment::Start,
            look,
            is_question: false,
            only_told: false,
            actions: Vec::new(),
            questions: Vec::new(),
        });
    }

    fn handle_notify(&self, msg: &NoticeMessage, now_unix: i64) -> PipeAnswer {
        if msg.stop == Some(true) {
            if let Some(rep) = msg.replace_id.as_deref() {
                self.close_ask_by_key(rep, false);
            }
            return PipeAnswer::immediate(NoticeMessage::reply(
                msg_result::ACCEPTED,
                None,
                msg.event_id.as_deref(),
            ));
        }

        let replace_key = msg.replace_id.clone().unwrap_or_default();
        if let Some((harness, session_id)) = agent_done_parts(Some(&replace_key)) {
            let look = self
                .settings
                .lock()
                .unwrap()
                .style_for(harness)
                .of(AgentMoment::Done)
                .clone();
            if look.show != AgentShow::None {
                self.outbound.lock().unwrap().push(AgentNoticeEvent {
                    stop: false,
                    replace_key: replace_key.clone(),
                    ask_id: None,
                    harness: harness.to_string(),
                    app_name: msg
                        .app_name
                        .clone()
                        .unwrap_or_else(|| harness.to_string()),
                    context: msg.context.clone().unwrap_or_default(),
                    title: msg.title.clone().unwrap_or_else(|| "已完成".into()),
                    body: msg.body.clone().unwrap_or_default(),
                    code: String::new(),
                    moment: AgentMoment::Done,
                    look,
                    is_question: false,
                    only_told: false,
                    actions: Vec::new(),
                    questions: Vec::new(),
                });
            }
            let _ = session_id;
            return PipeAnswer::immediate(NoticeMessage::reply(
                msg_result::ACCEPTED,
                None,
                msg.event_id.as_deref(),
            ));
        }

        if msg.wait == Some(true) {
            let (harness, session_id) = agent_ask_parts(Some(&replace_key))
                .map(|(h, s)| (h.to_string(), s.to_string()))
                .unwrap_or_else(|| {
                    (
                        msg.app_id
                            .clone()
                            .or_else(|| msg.app_name.clone())
                            .unwrap_or_else(|| "custom".into()),
                        msg.session
                            .clone()
                            .unwrap_or_else(|| replace_key.clone()),
                    )
                });
            let questions = msg.questions.clone().unwrap_or_default();
            let actions = msg.actions.clone().unwrap_or_default();
            let is_question = !questions.is_empty();
            let moment = if is_question {
                AgentMoment::Question
            } else {
                AgentMoment::Approval
            };

            let (wait_on_island, look) = {
                let g = self.settings.lock().unwrap();
                let wait = g.asks.wait_on_island(&harness, msg.holds, is_question);
                let look = g.style_for(&harness).of(moment).clone();
                (wait, look)
            };

            let ask_id = self.next_ask_id.fetch_add(1, Ordering::Relaxed);
            let tool_name = msg
                .app_name
                .clone()
                .unwrap_or_else(|| harness.clone());
            let title = msg
                .title
                .clone()
                .unwrap_or_else(|| if is_question { "需要你选择" } else { "请求操作" }.into());
            let body = if wait_on_island {
                msg.body.clone().unwrap_or_default()
            } else if is_question {
                msg.body
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("请在 {tool_name} 中回答"))
            } else {
                msg.body
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("请在 {tool_name} 中处理"))
            };
            let code = msg.code.clone().unwrap_or_default();
            let context = msg.context.clone().unwrap_or_default();

            let ask = PendingAsk {
                id: ask_id,
                replace_key: replace_key.clone(),
                harness: harness.clone(),
                session_id: session_id.clone(),
                tool_name: tool_name.clone(),
                project: context.clone(),
                title: title.clone(),
                body: body.clone(),
                code: code.clone(),
                actions: if wait_on_island { actions.clone() } else { Vec::new() },
                questions: if wait_on_island { questions.clone() } else { Vec::new() },
                only_told: !wait_on_island,
                awaited: wait_on_island,
                sample: false,
                created_at_unix: now_unix,
            };

            if look.show != AgentShow::None {
                self.outbound.lock().unwrap().push(AgentNoticeEvent {
                    stop: false,
                    replace_key: replace_key.clone(),
                    ask_id: Some(ask_id),
                    harness: harness.clone(),
                    app_name: tool_name,
                    context,
                    title,
                    body,
                    code,
                    moment,
                    look,
                    is_question,
                    only_told: !wait_on_island,
                    actions: ask.actions.clone(),
                    questions: ask.questions.clone(),
                });
            }

            if !wait_on_island {
                // OnlyTold 模式：关闭旧同名挂起项、保存纯展示 Ask 并立刻返回 waiting: false
                self.close_existing_asks(&replace_key, Some(ask_id));
                self.asks.lock().unwrap().push(AskEntry {
                    ask,
                    reply_tx: None,
                });
                return PipeAnswer::immediate(NoticeMessage {
                    msg_type: msg_type::REPLY.into(),
                    result: Some(msg_result::ACCEPTED.into()),
                    waiting: Some(false),
                    event_id: msg.event_id.clone(),
                    ..Default::default()
                });
            }

            self.close_existing_asks(&replace_key, Some(ask_id));
            let (tx, rx) = mpsc::channel();
            let ready_event = create_signal_event();
            self.asks.lock().unwrap().push(AskEntry {
                ask,
                reply_tx: Some((tx, ready_event)),
            });

            let abandon_key = replace_key.clone();
            let abandon_h = harness.clone();
            let abandon_s = session_id.clone();
            let abandon = Box::new(move || {
                center().abandon_ask(ask_id, &abandon_key, &abandon_h, &abandon_s);
            });

            return PipeAnswer {
                reply: NoticeMessage {
                    msg_type: msg_type::REPLY.into(),
                    result: Some(msg_result::ACCEPTED.into()),
                    waiting: Some(true),
                    event_id: msg.event_id.clone(),
                    ..Default::default()
                },
                wait: Some(WaitHandle {
                    receiver: rx,
                    abandon,
                    #[cfg(windows)]
                    ready_event,
                }),
            };
        }

        // 无 Wait 的普通通知（例如 TRAE/Kimi/Antigravity/WorkBuddy 的 Told 通知）
        let (harness, moment) = if let Some((h, _)) = agent_ask_parts(Some(&replace_key)) {
            let m = if msg.category.as_deref() == Some("warning") {
                AgentMoment::Approval
            } else {
                AgentMoment::Question
            };
            (h.to_string(), m)
        } else {
            (
                msg.app_id
                    .clone()
                    .or_else(|| msg.app_name.clone())
                    .unwrap_or_else(|| "custom".into()),
                AgentMoment::Done,
            )
        };
        let look = self
            .settings
            .lock()
            .unwrap()
            .style_for(&harness)
            .of(moment)
            .clone();
        if look.show != AgentShow::None {
            self.outbound.lock().unwrap().push(AgentNoticeEvent {
                stop: false,
                replace_key,
                ask_id: None,
                harness,
                app_name: msg.app_name.clone().unwrap_or_else(|| "通知".into()),
                context: msg.context.clone().unwrap_or_default(),
                title: msg.title.clone().unwrap_or_default(),
                body: msg.body.clone().unwrap_or_default(),
                code: msg.code.clone().unwrap_or_default(),
                moment,
                look,
                is_question: moment == AgentMoment::Question,
                only_told: true,
                actions: Vec::new(),
                questions: Vec::new(),
            });
        }
        PipeAnswer::immediate(NoticeMessage::reply(
            msg_result::ACCEPTED,
            None,
            msg.event_id.as_deref(),
        ))
    }

    fn close_existing_asks(&self, replace_key: &str, except_id: Option<u64>) {
        if replace_key.is_empty() {
            return;
        }
        let mut guard = self.asks.lock().unwrap();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].ask.replace_key == replace_key
                && Some(guard[i].ask.id) != except_id
            {
                let removed = guard.remove(i);
                if let Some((tx, ev)) = removed.reply_tx {
                    let _ = tx.send(NoticeMessage {
                        msg_type: msg_type::RESULT.into(),
                        result: Some(wait_result::REPLACED.into()),
                        ..Default::default()
                    });
                    notify_wait_ready(ev);
                }
            } else {
                i += 1;
            }
        }
    }

    pub fn close_ask_by_key(&self, replace_key: &str, emit_stop: bool) {
        if replace_key.is_empty() {
            return;
        }
        let mut removed_any = false;
        let mut guard = self.asks.lock().unwrap();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].ask.replace_key == replace_key {
                let removed = guard.remove(i);
                removed_any = true;
                if let Some((tx, ev)) = removed.reply_tx {
                    let _ = tx.send(NoticeMessage {
                        msg_type: msg_type::RESULT.into(),
                        result: Some(wait_result::DISMISSED.into()),
                        ..Default::default()
                    });
                    notify_wait_ready(ev);
                }
            } else {
                i += 1;
            }
        }
        drop(guard);
        if removed_any || emit_stop {
            self.outbound.lock().unwrap().push(AgentNoticeEvent {
                stop: true,
                replace_key: replace_key.to_string(),
                ask_id: None,
                harness: String::new(),
                app_name: String::new(),
                context: String::new(),
                title: String::new(),
                body: String::new(),
                code: String::new(),
                moment: AgentMoment::Done,
                look: AgentMomentLook::default(),
                is_question: false,
                only_told: false,
                actions: Vec::new(),
                questions: Vec::new(),
            });
        }
    }

    fn abandon_ask(&self, ask_id: u64, replace_key: &str, harness: &str, session_id: &str) {
        let mut removed = false;
        {
            let mut guard = self.asks.lock().unwrap();
            if let Some(pos) = guard.iter().position(|e| e.ask.id == ask_id) {
                guard.remove(pos);
                removed = true;
            }
        }
        if removed {
            let now_unix = chrono::Utc::now().timestamp();
            self.sessions
                .lock()
                .unwrap()
                .answered(harness, session_id, now_unix);
            self.outbound.lock().unwrap().push(AgentNoticeEvent {
                stop: true,
                replace_key: replace_key.to_string(),
                ask_id: Some(ask_id),
                harness: harness.to_string(),
                app_name: String::new(),
                context: String::new(),
                title: String::new(),
                body: String::new(),
                code: String::new(),
                moment: AgentMoment::Done,
                look: AgentMomentLook::default(),
                is_question: false,
                only_told: false,
                actions: Vec::new(),
                questions: Vec::new(),
            });
        }
    }

    pub fn answer_action(&self, ask_id: u64, action_key: &str) -> bool {
        let removed = {
            let mut guard = self.asks.lock().unwrap();
            let Some(pos) = guard.iter().position(|e| e.ask.id == ask_id) else {
                return false;
            };
            guard.remove(pos)
        };

        if let Some((tx, ev)) = removed.reply_tx {
            let result_kind = if action_key == KEY_TERMINAL {
                wait_result::DISMISSED
            } else {
                wait_result::ACTION
            };
            let _ = tx.send(NoticeMessage {
                msg_type: msg_type::RESULT.into(),
                result: Some(result_kind.into()),
                action_key: Some(action_key.to_string()),
                ..Default::default()
            });
            notify_wait_ready(ev);
        }

        if action_key != KEY_TERMINAL && !removed.ask.sample {
            let now_unix = chrono::Utc::now().timestamp();
            self.sessions
                .lock()
                .unwrap()
                .answered(&removed.ask.harness, &removed.ask.session_id, now_unix);
        }
        self.outbound.lock().unwrap().push(AgentNoticeEvent {
            stop: true,
            replace_key: removed.ask.replace_key,
            ask_id: Some(ask_id),
            harness: removed.ask.harness,
            app_name: String::new(),
            context: String::new(),
            title: String::new(),
            body: String::new(),
            code: String::new(),
            moment: AgentMoment::Done,
            look: AgentMomentLook::default(),
            is_question: false,
            only_told: false,
            actions: Vec::new(),
            questions: Vec::new(),
        });
        true
    }

    pub fn answer_questions(&self, ask_id: u64, answers: Vec<NoticeAnswer>) -> bool {
        if answers.is_empty() {
            return false;
        }
        let removed = {
            let mut guard = self.asks.lock().unwrap();
            let Some(pos) = guard.iter().position(|e| e.ask.id == ask_id) else {
                return false;
            };
            guard.remove(pos)
        };
        if let Some((tx, ev)) = removed.reply_tx {
            let _ = tx.send(NoticeMessage {
                msg_type: msg_type::RESULT.into(),
                result: Some(wait_result::ACTION.into()),
                answers: Some(answers),
                ..Default::default()
            });
            notify_wait_ready(ev);
        }
        if !removed.ask.sample {
            let now_unix = chrono::Utc::now().timestamp();
            self.sessions
                .lock()
                .unwrap()
                .answered(&removed.ask.harness, &removed.ask.session_id, now_unix);
        }
        self.outbound.lock().unwrap().push(AgentNoticeEvent {
            stop: true,
            replace_key: removed.ask.replace_key,
            ask_id: Some(ask_id),
            harness: removed.ask.harness,
            app_name: String::new(),
            context: String::new(),
            title: String::new(),
            body: String::new(),
            code: String::new(),
            moment: AgentMoment::Done,
            look: AgentMomentLook::default(),
            is_question: true,
            only_told: false,
            actions: Vec::new(),
            questions: Vec::new(),
        });
        true
    }

    pub fn dismiss_ask(&self, ask_id: u64) {
        self.answer_action(ask_id, KEY_TERMINAL);
    }

    /// 当用户点击屏幕且对应 Agent 应用位于前台时，自动收起匹配的等待审批 / 提问提示（不视为拒绝）。
    pub fn dismiss_foreground_clicked_asks(
        &self,
        fg_pid: Option<u32>,
        fg_exe_lower: &str,
        fg_title: &str,
    ) -> Vec<String> {
        let candidates: Vec<(u64, String, String, String, String)> = {
            let asks = self.asks.lock().unwrap();
            asks.iter()
                .filter(|e| !e.ask.sample)
                .map(|e| {
                    (
                        e.ask.id,
                        e.ask.replace_key.clone(),
                        e.ask.harness.clone(),
                        e.ask.session_id.clone(),
                        e.ask.project.clone(),
                    )
                })
                .collect()
        };
        if candidates.is_empty() {
            return Vec::new();
        }
        let mut dismissed_keys = Vec::new();
        for (ask_id, replace_key, harness, session_id, ask_project) in candidates {
            let (sess_pid, sess_project, sess_cwd) = {
                let store = self.sessions.lock().unwrap();
                store
                    .find(&harness, &session_id)
                    .map(|s| (s.pid, s.project.clone(), s.cwd.clone()))
                    .unwrap_or((None, String::new(), None))
            };
            let project = if sess_project.is_empty() {
                ask_project.as_str()
            } else {
                sess_project.as_str()
            };
            let ancestors = sess_pid
                .map(crate::agent::focus::process_ancestor_pids)
                .unwrap_or_default();
            if crate::agent::focus::foreground_matches_agent_window(
                &harness,
                sess_pid,
                project,
                sess_cwd.as_deref(),
                fg_pid,
                fg_exe_lower,
                fg_title,
                &ancestors,
            ) {
                self.dismiss_ask(ask_id);
                {
                    let mut store = self.sessions.lock().unwrap();
                    let _ = store.mark_read_for_foreground(fg_pid, fg_title);
                }
                dismissed_keys.push(replace_key);
            }
        }
        dismissed_keys
    }

    pub fn forget_session(&self, harness: &str, session_id: &str) {
        self.close_ask_by_key(&agent_key_for(harness, session_id), true);
        let key_internal = format!("{harness}\u{0001}{session_id}");
        self.tails.lock().unwrap().remove(&key_internal);
        self.starting.lock().unwrap().remove(&key_internal);
        let mut store = self.sessions.lock().unwrap();
        if store.forget(harness, session_id) {
            store.save();
        }
    }

    pub fn send_sample(&self, style: &AgentStyle, moment: AgentMoment, harness_id: Option<&str>) {
        let look = style.of(moment).clone();
        if look.show == AgentShow::None {
            return;
        }
        let harness = harness_id.unwrap_or("claude").to_string();
        let name = find_harness(&harness)
            .map(|h| h.name)
            .unwrap_or("Claude Code")
            .to_string();
        let sample_id = format!(
            "sample-{}",
            self.next_ask_id.fetch_add(1, Ordering::Relaxed)
        );
        let replace_key = match moment {
            AgentMoment::Start => agent_key_start(&harness, &sample_id),
            AgentMoment::Done => agent_key_done(&harness, &sample_id),
            AgentMoment::Approval | AgentMoment::Question => agent_key_for(&harness, &sample_id),
        };
        let ask_id = if matches!(moment, AgentMoment::Approval | AgentMoment::Question) {
            Some(self.next_ask_id.fetch_add(1, Ordering::Relaxed))
        } else {
            None
        };

        let (title, body, code, actions, questions): (
            String,
            String,
            String,
            Vec<NoticeActionInfo>,
            Vec<NoticeQuestion>,
        ) = match moment {
            AgentMoment::Start => (
                "开始处理指令".into(),
                "修复登录页的表单校验，并补充对应的测试".into(),
                String::new(),
                Vec::new(),
                Vec::new(),
            ),
            AgentMoment::Done => (
                "已完成".into(),
                "已修复登录页的表单校验，并补充了对应的测试。".into(),
                String::new(),
                Vec::new(),
                Vec::new(),
            ),
            AgentMoment::Approval => (
                "请求运行命令".into(),
                String::new(),
                "npm test".into(),
                vec![
                    NoticeActionInfo {
                        key: KEY_ALLOW.into(),
                        label: "允许".into(),
                        style: Some("primary".into()),
                        ..Default::default()
                    },
                    NoticeActionInfo {
                        key: KEY_DENY.into(),
                        label: "拒绝".into(),
                        ..Default::default()
                    },
                ],
                Vec::new(),
            ),
            AgentMoment::Question => (
                "需要你选择".into(),
                "接下来先处理哪一项？".into(),
                String::new(),
                Vec::new(),
                vec![NoticeQuestion {
                    id: "0".into(),
                    header: Some("下一步".into()),
                    question: "接下来先处理哪一项？".into(),
                    multi_select: Some(false),
                    allow_other: Some(true),
                    options: Some(vec![
                        NoticeOption {
                            key: "0".into(),
                            label: "编写测试".into(),
                            description: None,
                        },
                        NoticeOption {
                            key: "1".into(),
                            label: "修复警告".into(),
                            description: None,
                        },
                        NoticeOption {
                            key: "2".into(),
                            label: "更新文档".into(),
                            description: None,
                        },
                    ]),
                }],
            ),
        };

        if let Some(aid) = ask_id {
            let ask = PendingAsk {
                id: aid,
                replace_key: replace_key.clone(),
                harness: harness.clone(),
                session_id: sample_id,
                tool_name: name.clone(),
                project: "示例项目".into(),
                title: title.clone(),
                body: body.clone(),
                code: code.clone(),
                actions: actions.clone(),
                questions: questions.clone(),
                only_told: false,
                awaited: true,
                sample: true,
                created_at_unix: chrono::Utc::now().timestamp(),
            };
            self.asks.lock().unwrap().push(AskEntry {
                ask,
                reply_tx: None,
            });
        }

        self.outbound.lock().unwrap().push(AgentNoticeEvent {
            stop: false,
            replace_key,
            ask_id,
            harness,
            app_name: name,
            context: "示例项目".into(),
            title,
            body,
            code,
            moment,
            look,
            is_question: moment == AgentMoment::Question,
            only_told: false,
            actions,
            questions,
        });
    }

    #[cfg(test)]
    pub fn inject_test_approval(
        &self,
        id: u64,
        harness: &str,
        title: &str,
        code: &str,
        replace_key: &str,
    ) {
        let ask = PendingAsk {
            id,
            replace_key: replace_key.to_string(),
            harness: harness.to_string(),
            session_id: format!("test-sess-{id}"),
            tool_name: harness.to_string(),
            project: "test-proj".into(),
            title: title.to_string(),
            body: String::new(),
            code: code.to_string(),
            actions: vec![
                NoticeActionInfo {
                    key: KEY_ALLOW.into(),
                    label: "允许".into(),
                    style: Some("primary".into()),
                    ..Default::default()
                },
                NoticeActionInfo {
                    key: KEY_DENY.into(),
                    label: "拒绝".into(),
                    ..Default::default()
                },
            ],
            questions: Vec::new(),
            only_told: false,
            awaited: true,
            sample: true,
            created_at_unix: chrono::Utc::now().timestamp(),
        };
        let mut asks = self.asks.lock().unwrap();
        asks.retain(|a| a.ask.id != id);
        asks.push(AskEntry {
            ask,
            reply_tx: None,
        });
    }

    pub fn tick(&self, now_t: f64, now_unix: i64, retention: HistoryRetention) {
        if cfg!(test) {
            return;
        }
        {
            let mut last_age = self.last_age_t.lock().unwrap();
            if now_t - *last_age >= 60.0 {
                *last_age = now_t;
                let mut store = self.sessions.lock().unwrap();
                if store.age(now_unix, retention) {
                    store.save();
                }
            }
        }
        {
            let mut last_w = self.last_watch_t.lock().unwrap();
            if now_t - *last_w < 3.0 {
                return;
            }
            *last_w = now_t;
        }

        let mut watching = self.watching.lock().unwrap();
        if *watching {
            return;
        }
        *watching = true;
        drop(watching);

        let _ = std::thread::Builder::new()
            .name("aura-transcript-watch".into())
            .spawn(move || {
                center().poll_transcripts_bg();
                *center().watching.lock().unwrap() = false;
            });
    }

    fn poll_transcripts_bg(&self) {
        let now_unix = chrono::Utc::now().timestamp();
        if let Some(doubao_msg) = crate::agent::doubao::poll_doubao_session() {
            let _ = self.handle_pipe_message(&doubao_msg);
        }

        // Phase 1：前台窗口自动已读 + 进程存活校验（防异常退出卡死）
        let (fg_pid, fg_title) = crate::agent::focus::foreground_window_info();
        let dead_closed = {
            let mut store = self.sessions.lock().unwrap();
            let _ = store.mark_read_for_foreground(fg_pid, &fg_title);
            store.close_dead_pid_sessions(now_unix, crate::agent::focus::is_process_alive)
        };
        for (h, sid) in dead_closed {
            self.close_ask_by_key(&agent_key_for(&h, &sid), true);
        }

        // Phase 2：免 Hook 增量扫描最近 2 小时 Claude Code / Codex 本地转录（Hook > Transcript 仲裁）
        let snaps = crate::agent::transcripts::scan_recent_transcripts(now_unix);
        if !snaps.is_empty() {
            let mut store = self.sessions.lock().unwrap();
            for snap in &snaps {
                let _ = store.merge_transcript_snapshot(snap, now_unix);
            }
        }
        let pairs: Vec<(String, String, String, String, u64)> = {
            let store = self.sessions.lock().unwrap();
            let tails = self.tails.lock().unwrap();
            tails
                .iter()
                .filter_map(|(k, tail)| {
                    let s = store.find_by_key(k)?;
                    s.state
                        .busy()
                        .then(|| (k.clone(), s.harness.clone(), s.id.clone(), tail.file.clone(), tail.position))
                })
                .collect()
        };
        if pairs.is_empty() {
            return;
        }

        for (key, harness, sid, file, pos) in pairs {
            let mut local_tail = TranscriptTail::new(file.clone(), pos);
            let lines = local_tail.read_new_lines();
            let new_pos = local_tail.position;
            let mut stopped = false;
            for line in &lines {
                if !line.contains(INTERRUPT_MARK) {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(line) {
                    if is_interrupted_record(&val) {
                        stopped = true;
                        break;
                    }
                }
            }

            // 更新偏移量（仅当文件未切换）
            {
                let mut tails = self.tails.lock().unwrap();
                if let Some(t) = tails.get_mut(&key) {
                    if t.file == file && t.position == pos {
                        t.position = new_pos;
                    }
                }
            }

            if stopped {
                let now_unix = chrono::Utc::now().timestamp();
                let moved = self.sessions.lock().unwrap().interrupted(&harness, &sid, now_unix);
                if moved {
                    self.close_ask_by_key(&agent_key_for(&harness, &sid), true);
                }
            }
        }
    }

    fn follow_transcript(&self, sess: &AgentSession) {
        let key = sess.key();
        let mut tails = self.tails.lock().unwrap();
        tails.remove(&key);
        let Some(ref file) = sess.transcript else {
            return;
        };
        if !is_local_drive_path(file) {
            return;
        }
        if let Some(len) = file_length(file) {
            tails.insert(key, TranscriptTail::new(file.clone(), len));
        }
    }

    fn spawn_title_read(&self, sess: &AgentSession) {
        let key = sess.key();
        {
            let mut g = self.titling.lock().unwrap();
            if !g.insert(key.clone()) {
                return;
            }
        }
        let harness = sess.harness.clone();
        let sid = sess.id.clone();
        let tr = sess.transcript.clone();
        let _ = std::thread::Builder::new()
            .name("aura-title-read".into())
            .spawn(move || {
                let title = read_session_title(&harness, &sid, tr.as_deref());
                if title.is_some() {
                    let _ = center()
                        .sessions
                        .lock()
                        .unwrap()
                        .set_title(&harness, &sid, title);
                }
                center().titling.lock().unwrap().remove(&key);
            });
    }

    fn spawn_last_prompt_read(&self, sess: &AgentSession) {
        let Some(turn_at) = sess.turns.last().map(|t| t.started_at) else {
            return;
        };
        let key = sess.key();
        {
            let mut g = self.prompt_read.lock().unwrap();
            if g.get(&key).copied() == Some(turn_at) {
                return;
            }
            g.insert(key, turn_at);
        }
        let harness = sess.harness.clone();
        let sid = sess.id.clone();
        let tr = sess.transcript.clone();
        let _ = std::thread::Builder::new()
            .name("aura-prompt-read".into())
            .spawn(move || {
                let p = read_last_prompt(tr.as_deref());
                if p.is_some() {
                    let _ = center()
                        .sessions
                        .lock()
                        .unwrap()
                        .set_last_prompt(&harness, &sid, p);
                }
            });
    }

    /// 供设置页判断某已开启工具是否需要清理“已连接”标记或有正在运行的会话。
    pub fn reset_if_all_empty(&self) {
        self.asks.lock().unwrap().clear();
    }

    pub fn inject_test_session(&self, msg: &NoticeMessage, now_unix: i64) {
        self.handle_agent_report(msg, now_unix);
    }

    pub fn clean_text(s: &str) -> String {
        clean_single_line(s)
    }
}
