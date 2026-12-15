//! BrimDeck 通知与 Agent Hook 通信协议（1:1 移植自 `NoticeWire.cs` 与 `AgentHook.cs`）。
//!
//! 帧格式：4 字节小端长度前缀（上限 64 KiB）+ UTF-8 JSON。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME: usize = 64 * 1024;
pub const MAX_TIMEOUT_MS: i64 = 15 * 60 * 1000;
pub const MIN_TIMEOUT_MS: i64 = 1000;
pub const MAX_TITLE: usize = 256;
pub const MAX_BODY: usize = 4096;
pub const MAX_CODE: usize = 16 * 1024;
pub const MAX_FIELD: usize = 256;
pub const MAX_ACTIONS: usize = 8;
pub const MAX_QUESTIONS: usize = 8;
pub const MAX_OPTIONS: usize = 16;
pub const MAX_OFFERS: usize = 3;
pub const MESSAGE_LIMIT: usize = 600;

pub const KEY_ALLOW: &str = "allow";
pub const KEY_ALWAYS_ALLOW: &str = "always";
pub const KEY_DENY: &str = "deny";
pub const KEY_TERMINAL: &str = "terminal";

pub const QUESTION_TOOL: &str = "AskUserQuestion";
pub const CODEX_QUESTION_TOOL: &str = "request_user_input";

pub mod msg_type {
    pub const NOTIFY: &str = "notify";
    pub const CLOSE: &str = "close";
    pub const STATUS: &str = "status";
    pub const ACTION: &str = "action";
    pub const DISMISSED: &str = "dismissed";
    pub const REPLY: &str = "reply";
    pub const RESULT: &str = "result";
    pub const LIST: &str = "list";
    pub const REMOVE: &str = "remove";
    pub const AGENT: &str = "agent";
}

pub mod msg_result {
    pub const ACCEPTED: &str = "accepted";
    pub const UPDATED: &str = "updated";
    pub const DUPLICATE: &str = "duplicate";
    pub const FILTERED: &str = "filtered";
    pub const REJECTED: &str = "rejected";
}

pub mod wait_result {
    pub const ACTION: &str = "action";
    pub const DISMISSED: &str = "dismissed";
    pub const EXPIRED: &str = "expired";
    pub const REPLACED: &str = "replaced";
}

pub mod agent_states {
    pub const STARTED: &str = "started";
    pub const WORKING: &str = "working";
    pub const APPROVAL: &str = "approval";
    pub const QUESTION: &str = "question";
    pub const DONE: &str = "done";
    pub const IDLE: &str = "idle";
    pub const ENDED: &str = "ended";

    pub fn is_valid(s: &str) -> bool {
        matches!(
            s,
            STARTED | WORKING | APPROVAL | QUESTION | DONE | IDLE | ENDED
        )
    }
}

pub mod hook_formats {
    pub const CLAUDE: &str = "claude";
    pub const CODEX: &str = "codex";
    pub const CURSOR: &str = "cursor";
    pub const ANTIGRAVITY: &str = "antigravity";
    pub const OPENCODE: &str = "opencode";
    pub const CODEBUDDY: &str = "codebuddy";
    pub const KIMI: &str = "kimi";
    pub const TRAE: &str = "trae";

    pub fn is_valid(s: &str) -> bool {
        matches!(
            s,
            CLAUDE | CODEX | CURSOR | ANTIGRAVITY | OPENCODE | CODEBUDDY | KIMI | TRAE
        )
    }

    pub fn default_name(format: &str) -> &'static str {
        match format {
            CODEX => "Codex",
            CURSOR => "Cursor",
            ANTIGRAVITY => "Antigravity",
            OPENCODE => "OpenCode",
            CODEBUDDY => "WorkBuddy",
            KIMI => "Kimi Code",
            TRAE => "TRAE",
            _ => "Claude Code",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeActionInfo {
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeOption {
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeQuestion {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub question: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_select: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_other: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<NoticeOption>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeAnswer {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NoticeMessage {
    pub version: u32,
    #[serde(rename = "type")]
    pub msg_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replace_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transient: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<NoticeActionInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub questions: Option<Vec<NoticeQuestion>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Vec<NoticeAnswer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<bool>,
}

impl Default for NoticeMessage {
    fn default() -> Self {
        Self {
            version: PROTOCOL_VERSION,
            msg_type: msg_type::NOTIFY.to_string(),
            event_id: None,
            replace_id: None,
            native_id: None,
            origin: None,
            app_name: None,
            app_id: None,
            session: None,
            icon: None,
            title: None,
            body: None,
            category: None,
            level: None,
            progress: None,
            stop: None,
            transient: None,
            actions: None,
            action_key: None,
            state: None,
            detail: None,
            result: None,
            glow: None,
            context: None,
            wait: None,
            timeout_ms: None,
            waiting: None,
            notice_id: None,
            questions: None,
            code: None,
            answers: None,
            call: None,
            transcript: None,
            holds: None,
        }
    }
}

impl NoticeMessage {
    pub fn reply(result: &str, reason: Option<&str>, id: Option<&str>) -> Self {
        Self {
            msg_type: msg_type::REPLY.to_string(),
            result: Some(result.to_string()),
            detail: reason.map(str::to_string),
            event_id: id.map(str::to_string),
            ..Default::default()
        }
    }

    pub fn validate(&mut self) -> Option<&'static str> {
        if self.version < 1 || self.version > PROTOCOL_VERSION {
            return Some("unsupported-version");
        }
        if !matches!(
            self.msg_type.as_str(),
            msg_type::NOTIFY
                | msg_type::CLOSE
                | msg_type::STATUS
                | msg_type::ACTION
                | msg_type::DISMISSED
                | msg_type::REPLY
                | msg_type::RESULT
                | msg_type::LIST
                | msg_type::REMOVE
                | msg_type::AGENT
        ) {
            return Some("unknown-type");
        }
        if self.msg_type == msg_type::AGENT {
            let ok = self.app_id.as_deref().is_some_and(|s| !s.trim().is_empty())
                && self.session.as_deref().is_some_and(|s| !s.trim().is_empty())
                && self.state.as_deref().is_some_and(agent_states::is_valid);
            if !ok {
                return Some("bad-agent");
            }
        }
        if self.msg_type == msg_type::REMOVE
            && self.notice_id.as_deref().map_or(true, |s| s.trim().is_empty())
            && self.replace_id.as_deref().map_or(true, |s| s.trim().is_empty())
        {
            return Some("no-target");
        }
        if self.msg_type == msg_type::NOTIFY
            && self.title.as_deref().map_or(true, |s| s.trim().is_empty())
            && self.body.as_deref().map_or(true, |s| s.trim().is_empty())
            && !self.stop.unwrap_or(false)
        {
            return Some("empty");
        }
        if let Some(p) = self.progress {
            if !p.is_finite() || !(0.0..=1.0).contains(&p) {
                return Some("bad-progress");
            }
        }
        if let Some(t) = self.timeout_ms {
            if !(MIN_TIMEOUT_MS..=MAX_TIMEOUT_MS).contains(&t) {
                return Some("bad-timeout");
            }
        }
        self.clip_texts();
        None
    }

    pub fn clip_texts(&mut self) {
        self.title = self.title.as_deref().map(|s| clip_chars(s, MAX_TITLE));
        self.body = self.body.as_deref().map(|s| clip_chars(s, MAX_BODY));
        self.event_id = self.event_id.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.replace_id = self.replace_id.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.native_id = self.native_id.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.app_name = self.app_name.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.app_id = self.app_id.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.session = self.session.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.context = self.context.as_deref().map(|s| clip_chars(s, MAX_FIELD));
        self.detail = self.detail.as_deref().map(|s| clip_chars(s, 1024));
        self.action_key = self.action_key.as_deref().map(|s| clip_chars(s, 64));
        self.code = self.code.as_deref().map(|s| clip_chars(s, MAX_CODE));
        self.call = self.call.as_deref().map(|s| clip_chars(s, 64));
        self.transcript = self.transcript.as_deref().map(|s| clip_chars(s, 1024));
        if let Some(ref mut qs) = self.questions {
            qs.retain(|q| !q.question.trim().is_empty());
            qs.truncate(MAX_QUESTIONS);
            for (i, q) in qs.iter_mut().enumerate() {
                if q.id.trim().is_empty() {
                    q.id = i.to_string();
                } else {
                    q.id = clip_chars(&q.id, 64);
                }
                q.header = q.header.as_deref().map(|s| clip_chars(s, 64));
                q.question = clip_chars(&q.question, 1024);
                if let Some(ref mut opts) = q.options {
                    opts.retain(|o| !o.label.trim().is_empty());
                    opts.truncate(MAX_OPTIONS);
                    for (j, o) in opts.iter_mut().enumerate() {
                        if o.key.trim().is_empty() {
                            o.key = j.to_string();
                        } else {
                            o.key = clip_chars(&o.key, 64);
                        }
                        o.label = clip_chars(&o.label, 1024);
                        o.description = o.description.as_deref().map(|s| clip_chars(s, 1024));
                    }
                }
            }
        }
        if let Some(ref mut ans) = self.answers {
            ans.retain(|a| !a.id.trim().is_empty());
            ans.truncate(MAX_QUESTIONS);
            for a in ans.iter_mut() {
                a.id = clip_chars(&a.id, 64);
                if let Some(ref mut ks) = a.keys {
                    ks.retain(|k| !k.trim().is_empty());
                    ks.truncate(MAX_OPTIONS);
                    for k in ks.iter_mut() {
                        *k = clip_chars(k, 64);
                    }
                }
                a.text = a.text.as_deref().map(|s| clip_chars(s, MAX_BODY));
            }
        }
        if let Some(ref mut acts) = self.actions {
            acts.retain(|a| !a.key.trim().is_empty() && !a.label.trim().is_empty());
            acts.truncate(MAX_ACTIONS);
            for a in acts.iter_mut() {
                a.key = clip_chars(&a.key, 64);
                a.label = clip_chars(&a.label, 64);
                a.value = a.value.as_deref().map(|s| clip_chars(s, 1024));
            }
        }
    }
}

pub fn clip_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut out = String::with_capacity(text.len().min(max_chars * 3));
    for (n, ch) in text.chars().enumerate() {
        if n >= max_chars {
            break;
        }
        if ch == '\r' || is_unwanted_format_char(ch) {
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_unwanted_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{115F}'
            | '\u{1160}'
            | '\u{3164}'
            | '\u{FFA0}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

pub fn clean_single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\r' || is_unwanted_format_char(ch) {
            continue;
        }
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

pub fn write_frame<W: Write>(stream: &mut W, msg: &NoticeMessage) -> io::Result<()> {
    let payload = serde_json::to_vec(msg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if payload.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame exceeds MAX_FRAME",
        ));
    }
    let len = (payload.len() as u32).to_le_bytes();
    stream.write_all(&len)?;
    stream.write_all(&payload)?;
    stream.flush()
}

pub fn read_frame<R: Read>(stream: &mut R) -> io::Result<Option<NoticeMessage>> {
    let mut header = [0u8; 4];
    let mut read = 0usize;
    while read < 4 {
        let n = stream.read(&mut header[read..])?;
        if n == 0 {
            if read == 0 {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "eof inside frame header",
            ));
        }
        read += n;
    }
    let len = i32::from_le_bytes(header);
    if len < 0 || (len as usize) > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame length {len} outside limit"),
        ));
    }
    let len = len as usize;
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload)?;
    let msg = serde_json::from_slice::<NoticeMessage>(&payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(msg))
}

pub fn exchange_frame<S: Read + Write>(
    stream: &mut S,
    msg: &NoticeMessage,
) -> io::Result<NoticeMessage> {
    write_frame(stream, msg)?;
    read_frame(stream)?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::UnexpectedEof, "server closed without reply")
    })
}

pub fn agent_key_for(harness: &str, session: &str) -> String {
    format!("agent:{harness}:{session}")
}

pub fn agent_key_done(harness: &str, session: &str) -> String {
    format!("agent-done:{harness}:{session}")
}

pub fn agent_key_start(harness: &str, session: &str) -> String {
    format!("agent-start:{harness}:{session}")
}

pub fn agent_ask_parts(replace_key: Option<&str>) -> Option<(&str, &str)> {
    let rest = replace_key?.strip_prefix("agent:")?;
    let colon = rest.find(':')?;
    let h = &rest[..colon];
    let s = &rest[colon + 1..];
    if h.is_empty() || s.is_empty() {
        None
    } else {
        Some((h, s))
    }
}

pub fn agent_done_parts(replace_key: Option<&str>) -> Option<(&str, &str)> {
    let rest = replace_key?.strip_prefix("agent-done:")?;
    let colon = rest.find(':')?;
    let h = &rest[..colon];
    let s = &rest[colon + 1..];
    if h.is_empty() || s.is_empty() {
        None
    } else {
        Some((h, s))
    }
}

pub fn agent_start_parts(replace_key: Option<&str>) -> Option<(&str, &str)> {
    let rest = replace_key?.strip_prefix("agent-start:")?;
    let colon = rest.find(':')?;
    let h = &rest[..colon];
    let s = &rest[colon + 1..];
    if h.is_empty() || s.is_empty() {
        None
    } else {
        Some((h, s))
    }
}

/// 生成工具调用 `call` 唯一指纹（16 字符 hex SHA-256），键序无关。
pub fn call_stamp(tool: Option<&str>, args: &Value) -> Option<String> {
    let tool = tool.filter(|s| !s.is_empty())?;
    let target = if tool == QUESTION_TOOL {
        args.as_object()
            .and_then(|m| m.get("questions"))
            .unwrap_or(args)
    } else {
        args
    };
    let canonical = serde_json::to_vec(&serde_json::json!([tool, canonicalize_json(target)])).ok()?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &canonical);
    let mut hex = String::with_capacity(16);
    for b in digest.as_ref().iter().take(8) {
        hex.push_str(&format!("{b:02X}"));
    }
    Some(hex)
}

fn canonicalize_json(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k.clone(), canonicalize_json(val));
            }
            Value::Object(sorted.into_iter().collect())
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

pub fn approval_holds(format: &str, id: &str, ide: bool) -> bool {
    let base = matches!(format, hook_formats::CODEX | hook_formats::CODEBUDDY)
        || matches!(id, "commandcode" | "qoder" | "qoder-cn");
    base && (ide || !matches!(id, "qoder" | "qoder-cn"))
}

pub fn question_holds(format: &str, id: &str) -> bool {
    format == hook_formats::CLAUDE && questions_at(format, id).0
}

pub fn questions_at(format: &str, id: &str) -> (bool, bool) {
    if format != hook_formats::CLAUDE {
        return (true, false);
    }
    match id {
        "claude" => (false, true),
        "qoder" | "qoder-cn" => (true, true),
        _ => (true, false),
    }
}

pub fn normalize_event_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub enum AskReplyKind {
    Approval {
        format: String,
        ide: bool,
        offers: HashMap<String, Value>,
        has_opencode_suggestions: bool,
    },
    Question {
        format: String,
        original_args: Value,
        question_texts: Vec<(String, Vec<String>)>,
        questions: Vec<NoticeQuestion>,
        at_permission: bool,
    },
}

pub struct AgentCallWatch {
    pub file: String,
    pub tool: String,
    pub call: String,
    pub moved: NoticeMessage,
    pub interrupted: NoticeMessage,
}

#[derive(Default)]
pub struct AgentHookPlan {
    pub report: Option<NoticeMessage>,
    pub notice: Option<NoticeMessage>,
    pub ask: Option<NoticeMessage>,
    pub answered: Option<NoticeMessage>,
    pub quiet: Option<String>,
    pub watch: Option<AgentCallWatch>,
    pub reply_kind: Option<AskReplyKind>,
}

impl AgentHookPlan {
    pub fn build_stdout_reply(&self, result: Option<&NoticeMessage>) -> Option<String> {
        let reply = result?;
        if reply.result.as_deref() != Some(wait_result::ACTION) {
            return None;
        }
        match self.reply_kind.as_ref()? {
            AskReplyKind::Approval {
                format,
                ide,
                offers,
                has_opencode_suggestions,
            } => {
                let key = reply.action_key.as_deref()?;
                let known = matches!(key, KEY_ALLOW | KEY_DENY)
                    || offers.contains_key(key)
                    || (format == hook_formats::OPENCODE
                        && key == KEY_ALWAYS_ALLOW
                        && *has_opencode_suggestions);
                if !known {
                    return None;
                }
                if format == hook_formats::OPENCODE {
                    let word = if key == KEY_DENY {
                        "reject"
                    } else if key == KEY_ALWAYS_ALLOW {
                        "always"
                    } else {
                        "once"
                    };
                    Some(format!("{{\"reply\":\"{word}\"}}"))
                } else if *ide {
                    Some(ide_decision_json(key))
                } else {
                    Some(decision_json(key, offers.get(key)))
                }
            }
            AskReplyKind::Question {
                format,
                original_args,
                question_texts,
                questions,
                at_permission,
            } => {
                let answers = reply.answers.as_deref().filter(|a| !a.is_empty())?;
                if format == hook_formats::OPENCODE {
                    opencode_answers_json(question_texts, questions, answers)
                } else {
                    question_reply_json(
                        original_args,
                        question_texts,
                        questions,
                        answers,
                        *at_permission,
                    )
                }
            }
        }
    }
}

struct Scope {
    format: String,
    id: String,
    name: String,
    session: String,
    project: String,
    transcript: Option<String>,
    ide: bool,
}

impl Scope {
    fn key(&self) -> String {
        agent_key_for(&self.id, &self.session)
    }

    fn context(&self) -> Option<String> {
        if self.project.is_empty() {
            None
        } else {
            Some(self.project.clone())
        }
    }

    fn state(
        &self,
        state: &str,
        title: Option<String>,
        body: Option<String>,
        call: Option<String>,
    ) -> NoticeMessage {
        NoticeMessage {
            msg_type: msg_type::AGENT.to_string(),
            app_id: Some(self.id.clone()),
            app_name: Some(self.name.clone()),
            session: Some(self.session.clone()),
            state: Some(state.to_string()),
            context: self.context(),
            title,
            body: body.map(|b| cut_chars(&b, MESSAGE_LIMIT)),
            call,
            transcript: self.transcript.clone(),
            ..Default::default()
        }
    }

    fn finished(&self, failed: bool, last: Option<String>, quiet: Option<String>) -> AgentHookPlan {
        AgentHookPlan {
            report: Some(self.state(agent_states::DONE, None, last.clone(), None)),
            quiet,
            notice: Some(NoticeMessage {
                app_name: Some(self.name.clone()),
                context: self.context(),
                replace_id: Some(agent_key_done(&self.id, &self.session)),
                category: Some(if failed { "error" } else { "success" }.to_string()),
                title: Some(if failed { "出错停止" } else { "已完成" }.to_string()),
                body: last
                    .filter(|s| !s.is_empty())
                    .map(|s| cut_chars(&s, MESSAGE_LIMIT)),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn told(
        &self,
        state: &str,
        title: String,
        body: Option<String>,
        code: Option<String>,
        call: Option<String>,
    ) -> AgentHookPlan {
        AgentHookPlan {
            report: Some(self.state(state, Some(title.clone()), None, call)),
            notice: Some(NoticeMessage {
                app_name: Some(self.name.clone()),
                context: self.context(),
                replace_id: Some(self.key()),
                category: Some(
                    if state == agent_states::APPROVAL {
                        "warning"
                    } else {
                        "info"
                    }
                    .to_string(),
                ),
                level: Some("persistent".to_string()),
                title: Some(title),
                body: Some(
                    body.filter(|s| !s.is_empty())
                        .map(|s| cut_chars(&s, MESSAGE_LIMIT))
                        .unwrap_or_else(|| format!("请在 {} 中处理", self.name)),
                ),
                code: code
                    .filter(|s| !s.is_empty())
                    .map(|c| cut_chars(&c, MAX_CODE)),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

pub fn quiet_for(format: &str, evt: &str) -> Option<String> {
    if format != hook_formats::ANTIGRAVITY || evt == "pretooluse" {
        None
    } else if evt == "stop" {
        Some("{\"decision\":\"stop\"}".to_string())
    } else {
        Some("{}".to_string())
    }
}

pub fn plan_hook(format: &str, id: &str, name: &str, input: &Value) -> AgentHookPlan {
    let Some(obj) = input.as_object() else {
        return AgentHookPlan::default();
    };
    let evt = normalize_event_name(
        json_text(input, "hook_event_name")
            .or_else(|| json_text(input, "hookEventName"))
            .unwrap_or(""),
    );
    let session = json_text(input, "session_id")
        .or_else(|| json_text(input, "conversation_id"))
        .or_else(|| json_text(input, "conversationId"))
        .or_else(|| json_text(input, "sessionId"))
        .or_else(|| json_text(input, "thread_id"));
    let Some(session) = session else {
        return AgentHookPlan {
            quiet: quiet_for(format, &evt),
            ..Default::default()
        };
    };
    if evt.is_empty() {
        return AgentHookPlan {
            quiet: quiet_for(format, &evt),
            ..Default::default()
        };
    }

    let ide = format == hook_formats::CLAUDE
        && matches!(id, "qoder" | "qoder-cn")
        && obj.get("extra").is_some_and(|v| v.is_object());
    let transcript = if format == hook_formats::CLAUDE {
        json_text(input, "transcript_path").map(str::to_string)
    } else {
        None
    };
    let scope = Scope {
        format: format.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        session: session.to_string(),
        project: project_name(input),
        transcript,
        ide,
    };

    if format == hook_formats::ANTIGRAVITY {
        return plan_antigravity(&scope, &evt, input);
    }
    // Cursor 也会触发第三方 Claude hook，若非 cursor 格式则忽略以免重复
    if format != hook_formats::CURSOR && obj.contains_key("cursor_version") {
        return AgentHookPlan::default();
    }
    if format == hook_formats::CODEX
        && scope.project == "memories"
        && json_text(input, "transcript_path").is_none()
    {
        return AgentHookPlan::default();
    }
    if format == hook_formats::CODEX
        && ((evt == "sessionstart" && json_text(input, "source") == Some("fork"))
            || (evt == "userpromptsubmit"
                && json_text(input, "transcript_path").is_none()
                && json_text(input, "prompt")
                    .is_some_and(|p| p.starts_with("This is an app-generated request"))))
    {
        return AgentHookPlan::default();
    }
    if matches!(format, hook_formats::KIMI | hook_formats::TRAE) {
        return plan_watched(&scope, &evt, input);
    }

    let tool = json_text(input, "tool_name").or_else(|| json_text(input, "toolName"));
    let args = input
        .get("tool_input")
        .or_else(|| input.get("toolInput"))
        .unwrap_or(&Value::Null);

    match evt.as_str() {
        "sessionstart" => AgentHookPlan {
            report: Some(scope.state(agent_states::STARTED, None, None, None)),
            ..Default::default()
        },
        "sessionend" => AgentHookPlan {
            report: Some(scope.state(
                if scope.ide {
                    agent_states::IDLE
                } else {
                    agent_states::ENDED
                },
                None,
                None,
                None,
            )),
            ..Default::default()
        },
        "interrupt" => AgentHookPlan {
            report: Some(scope.state(agent_states::IDLE, None, None, None)),
            ..Default::default()
        },
        "userpromptsubmit" | "beforesubmitprompt" => {
            let prompt = one_line(json_text(input, "prompt").unwrap_or(""), 200);
            AgentHookPlan {
                report: Some(scope.state(agent_states::WORKING, Some(prompt), None, None)),
                ..Default::default()
            }
        }
        "posttooluse" | "posttoolusefailure" | "afterfileedit" | "aftershellexecution"
        | "aftermcpexecution" => AgentHookPlan {
            report: Some(scope.state(agent_states::WORKING, None, None, call_stamp(tool, args))),
            ..Default::default()
        },
        "stop" | "agentstop" => {
            let status = json_text(input, "status");
            let last = json_text(input, "last_assistant_message");
            let stopped = status == Some("aborted")
                || (format == hook_formats::CODEBUDDY && last == Some("Interrupted by user"));
            if stopped {
                AgentHookPlan {
                    report: Some(scope.state(agent_states::IDLE, None, None, None)),
                    ..Default::default()
                }
            } else {
                scope.finished(status == Some("error"), last.map(str::to_string), None)
            }
        }
        "stopfailure" => {
            let err = json_text(input, "last_assistant_message")
                .or_else(|| json_text(input, "error_details"))
                .or_else(|| json_text(input, "error"))
                .map(str::to_string);
            scope.finished(true, err, None)
        }
        "notification" => match json_text(input, "notification_type") {
            Some("idle_prompt") => AgentHookPlan {
                report: Some(scope.state(agent_states::IDLE, None, None, None)),
                ..Default::default()
            },
            Some("ask_user_question") if format == hook_formats::OPENCODE => scope.told(
                agent_states::QUESTION,
                json_text(input, "title").unwrap_or("需要你选择").to_string(),
                json_text(input, "message").map(str::to_string),
                None,
                None,
            ),
            Some("permission_prompt")
                if format == hook_formats::CODEBUDDY
                    && json_text(input, "message")
                        .is_some_and(|m| m.ends_with(&format!(" {QUESTION_TOOL}"))) =>
            {
                scope.told(
                    agent_states::QUESTION,
                    "需要你选择".to_string(),
                    None,
                    None,
                    None,
                )
            }
            _ => AgentHookPlan::default(),
        },
        "permissionrequest" if format != hook_formats::CURSOR => {
            if tool != Some(QUESTION_TOOL) {
                if bypass_permission_ask(&scope, input) {
                    AgentHookPlan::default()
                } else {
                    plan_approval(&scope, input, tool.unwrap_or(""), args)
                }
            } else if scope.ide {
                scope.told(
                    agent_states::QUESTION,
                    first_header(args).unwrap_or("需要你选择").to_string(),
                    first_question(args).map(str::to_string),
                    None,
                    call_stamp(tool, args),
                )
            } else if questions_at(format, id).1 {
                plan_question(&scope, args, true)
            } else {
                AgentHookPlan::default()
            }
        }
        "pretooluse" if scope.ide => AgentHookPlan::default(),
        "pretooluse"
            if matches!(format, hook_formats::CLAUDE | hook_formats::OPENCODE)
                && tool == Some(QUESTION_TOOL)
                && questions_at(format, id).0 =>
        {
            plan_question(&scope, args, false)
        }
        "pretooluse" if format == hook_formats::CODEX && tool == Some(CODEX_QUESTION_TOOL) => {
            scope.told(
                agent_states::QUESTION,
                first_header(args).unwrap_or("需要你选择").to_string(),
                first_question(args).map(str::to_string),
                None,
                call_stamp(tool, args),
            )
        }
        _ => AgentHookPlan::default(),
    }
}

fn bypass_permission_ask(scope: &Scope, input: &Value) -> bool {
    scope.format == hook_formats::CLAUDE
        && scope.id == "claude"
        && json_text(input, "permission_mode") == Some("bypassPermissions")
}

fn plan_antigravity(scope: &Scope, evt: &str, input: &Value) -> AgentHookPlan {
    let quiet = quiet_for(hook_formats::ANTIGRAVITY, evt);
    match evt {
        "sessionstart" => AgentHookPlan {
            report: Some(scope.state(agent_states::STARTED, None, None, None)),
            quiet,
            ..Default::default()
        },
        "preinvocation" => {
            let prompt = json_text(input, "lastUserInput").map(|w| one_line(w, 200));
            AgentHookPlan {
                report: Some(scope.state(agent_states::WORKING, prompt, None, None)),
                quiet,
                ..Default::default()
            }
        }
        "pretooluse" => {
            if let Some(call) = input.get("toolCall") {
                if json_text(call, "name") == Some("ask_question") {
                    let body = call
                        .get("args")
                        .and_then(first_question)
                        .map(str::to_string);
                    return scope.told(
                        agent_states::QUESTION,
                        "需要你选择".to_string(),
                        body,
                        None,
                        None,
                    );
                }
            }
            AgentHookPlan {
                quiet,
                ..Default::default()
            }
        }
        "stop" => {
            let reason = normalize_event_name(json_text(input, "terminationReason").unwrap_or(""));
            if reason == "usercanceled" {
                return AgentHookPlan {
                    report: Some(scope.state(agent_states::IDLE, None, None, None)),
                    quiet,
                    ..Default::default()
                };
            }
            if json_bool(input, "fullyIdle") == Some(false)
                || json_bool(input, "continuationActive") == Some(true)
            {
                return AgentHookPlan {
                    report: Some(scope.state(agent_states::WORKING, None, None, None)),
                    quiet,
                    ..Default::default()
                };
            }
            let err = json_text(input, "error");
            let failed = reason == "error" || err.is_some();
            scope.finished(
                failed,
                if failed { err.map(str::to_string) } else { None },
                quiet,
            )
        }
        _ => AgentHookPlan {
            quiet,
            ..Default::default()
        },
    }
}

fn plan_watched(scope: &Scope, evt: &str, input: &Value) -> AgentHookPlan {
    let tool = json_text(input, "tool_name").or_else(|| json_text(input, "toolName"));
    let args = input
        .get("tool_input")
        .or_else(|| input.get("toolInput"))
        .unwrap_or(&Value::Null);
    match evt {
        "sessionstart" => AgentHookPlan {
            report: Some(scope.state(agent_states::STARTED, None, None, None)),
            ..Default::default()
        },
        "sessionend" => AgentHookPlan {
            report: Some(scope.state(agent_states::ENDED, None, None, None)),
            ..Default::default()
        },
        "userpromptsubmit" => {
            let prompt = one_line(&extract_words(input, "prompt"), 200);
            AgentHookPlan {
                report: Some(scope.state(agent_states::WORKING, Some(prompt), None, None)),
                ..Default::default()
            }
        }
        "permissionresult" => AgentHookPlan {
            report: Some(scope.state(agent_states::WORKING, None, None, None)),
            ..Default::default()
        },
        "posttooluse" | "posttoolusefailure" => AgentHookPlan {
            report: Some(scope.state(agent_states::WORKING, None, None, call_stamp(tool, args))),
            ..Default::default()
        },
        "stop" => scope.finished(
            false,
            json_text(input, "last_assistant_message").map(str::to_string),
            None,
        ),
        "stopfailure" => scope.finished(
            true,
            json_text(input, "error_message").map(str::to_string),
            None,
        ),
        "interrupt" => AgentHookPlan {
            report: Some(scope.state(agent_states::IDLE, None, None, None)),
            ..Default::default()
        },
        "permissionrequest" if scope.format == hook_formats::KIMI => {
            let (title, code) = wanted(tool.unwrap_or(""), args);
            scope.told(
                agent_states::APPROVAL,
                title,
                json_text(args, "description").map(str::to_string),
                Some(code),
                call_stamp(tool, args),
            )
        }
        "pretooluse" if scope.format == hook_formats::KIMI && tool == Some(QUESTION_TOOL) => {
            scope.told(
                agent_states::QUESTION,
                "需要你选择".to_string(),
                first_question(args).map(str::to_string),
                None,
                call_stamp(tool, args),
            )
        }
        "notification" if scope.format == hook_formats::TRAE => {
            match json_text(input, "notification_type") {
                Some("idle_prompt") => AgentHookPlan {
                    report: Some(scope.state(agent_states::IDLE, None, None, None)),
                    ..Default::default()
                },
                Some("permission_prompt") => scope.told(
                    agent_states::APPROVAL,
                    "等待审批".to_string(),
                    json_text(input, "message").map(str::to_string),
                    None,
                    None,
                ),
                Some("ask_user_question") => scope.told(
                    agent_states::QUESTION,
                    "需要你选择".to_string(),
                    json_text(input, "message").map(str::to_string),
                    None,
                    None,
                ),
                Some("document_review" | "browser_interaction") => scope.told(
                    agent_states::QUESTION,
                    "等待你处理".to_string(),
                    json_text(input, "message").map(str::to_string),
                    None,
                    None,
                ),
                _ => AgentHookPlan::default(),
            }
        }
        _ => AgentHookPlan::default(),
    }
}

fn wanted(tool: &str, args: &Value) -> (String, String) {
    let command = json_text(args, "command");
    let file = json_text(args, "file_path")
        .or_else(|| json_text(args, "path"))
        .or_else(|| json_text(args, "notebook_path"));
    let url = json_text(args, "url");
    let title = if tool == "apply_patch" {
        "请求修改文件".to_string()
    } else if command.is_some() {
        "请求运行命令".to_string()
    } else if file.is_some() {
        "请求修改文件".to_string()
    } else if url.is_some() {
        "请求访问网页".to_string()
    } else {
        format!("请求使用 {tool}")
    };
    let code = command
        .or(file)
        .or(url)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if args.is_object() {
                args.to_string()
            } else {
                String::new()
            }
        });
    (title, code)
}

fn plan_approval(scope: &Scope, input: &Value, tool: &str, args: &Value) -> AgentHookPlan {
    let (title, code) = wanted(tool, args);
    let mut actions = vec![
        NoticeActionInfo {
            key: KEY_ALLOW.to_string(),
            label: "允许".to_string(),
            style: Some("primary".to_string()),
            ..Default::default()
        },
        NoticeActionInfo {
            key: KEY_DENY.to_string(),
            label: "拒绝".to_string(),
            ..Default::default()
        },
    ];
    let suggestions: Vec<Value> = if matches!(
        scope.format.as_str(),
        hook_formats::CLAUDE | hook_formats::OPENCODE
    ) {
        input
            .get("permission_suggestions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut offered = HashMap::new();
    if scope.format == hook_formats::OPENCODE {
        let patterns: Vec<&str> = suggestions.iter().filter_map(|v| v.as_str()).collect();
        if !suggestions.is_empty() {
            let label = if patterns.is_empty() {
                "总是允许".to_string()
            } else {
                cut_chars(&format!("总是允许 {}", patterns.join(" ")), 40)
            };
            actions.push(NoticeActionInfo {
                key: KEY_ALWAYS_ALLOW.to_string(),
                label,
                ..Default::default()
            });
        }
    } else {
        let mut add_offer = |sug: Value, suffix: &str| {
            if offered.len() >= MAX_OFFERS {
                return;
            }
            let Some(offer) = format_offer(&sug) else {
                return;
            };
            let label = format!("{offer}{suffix}");
            if actions.iter().any(|a| a.label == label) {
                return;
            }
            let key = if offered.is_empty() {
                KEY_ALWAYS_ALLOW.to_string()
            } else {
                format!("{KEY_ALWAYS_ALLOW}:{}", offered.len())
            };
            offered.insert(key.clone(), sug);
            actions.push(NoticeActionInfo {
                key,
                label,
                ..Default::default()
            });
        };
        for s in &suggestions {
            add_offer(s.clone(), "");
        }
        if let Some(auto) = auto_mode_suggestion(scope, input, &suggestions) {
            add_offer(auto, "");
        }
        if suggestions.is_empty() {
            if let Some(rule) = zcode_rule_suggestion(scope, input, tool, args) {
                add_offer(rule, "（本项目）");
            }
        }
    }
    let holds = approval_holds(&scope.format, &scope.id, scope.ide);
    if holds {
        actions.push(NoticeActionInfo {
            key: KEY_TERMINAL.to_string(),
            label: format!("在 {} 中处理", scope.name),
            ..Default::default()
        });
    }
    let ask = NoticeMessage {
        app_name: Some(scope.name.clone()),
        context: scope.context(),
        replace_id: Some(scope.key()),
        category: Some("warning".to_string()),
        title: Some(title.clone()),
        body: json_text(args, "description").map(|w| cut_chars(w, MESSAGE_LIMIT)),
        code: Some(cut_chars(&code, MAX_CODE)),
        actions: Some(actions),
        wait: Some(true),
        holds: holds.then_some(true),
        ..Default::default()
    };
    let call = call_stamp(Some(tool), args);
    let watch = match (&scope.transcript, &call) {
        (Some(file), Some(c)) => Some(AgentCallWatch {
            file: file.clone(),
            tool: tool.to_string(),
            call: c.clone(),
            moved: scope.state(agent_states::WORKING, None, None, Some(c.clone())),
            interrupted: scope.state(agent_states::IDLE, None, None, None),
        }),
        _ => None,
    };
    AgentHookPlan {
        report: Some(scope.state(agent_states::APPROVAL, Some(title), None, call.clone())),
        ask: Some(ask),
        answered: Some(scope.state(agent_states::WORKING, None, None, call)),
        watch,
        reply_kind: Some(AskReplyKind::Approval {
            format: scope.format.clone(),
            ide: scope.ide,
            offers: offered,
            has_opencode_suggestions: !suggestions.is_empty(),
        }),
        ..Default::default()
    }
}

fn format_offer(sug: &Value) -> Option<String> {
    if !sug.is_object() {
        return None;
    }
    let scope = match json_text(sug, "destination") {
        Some("session") => "（本会话）",
        Some("localSettings") => "（本项目）",
        Some("projectSettings") => "（本项目，共享）",
        Some("userSettings") => "（所有项目）",
        _ => "",
    };
    let what = match json_text(sug, "type") {
        Some("addRules")
            if matches!(json_text(sug, "behavior"), None | Some("allow")) =>
        {
            let rules = sug.get("rules")?.as_array()?;
            if rules.is_empty() {
                return None;
            }
            let joined: Vec<&str> = rules
                .iter()
                .filter_map(|r| json_text(r, "ruleContent").or_else(|| json_text(r, "toolName")))
                .collect();
            format!("总是允许 {}", cut_chars(&joined.join(", "), 24))
        }
        Some("addDirectories") => {
            let dirs = sug.get("directories")?.as_array()?;
            if dirs.is_empty() {
                return None;
            }
            let joined: Vec<&str> = dirs.iter().filter_map(|d| d.as_str()).collect();
            format!("允许访问 {}", tail_chars(&joined.join(", "), 32))
        }
        Some("setMode") => {
            let mode = json_text(sug, "mode")?;
            format!("允许并切换到{}模式", mode_name(mode))
        }
        _ => return None,
    };
    Some(format!("{what}{scope}"))
}

fn mode_name(mode: &str) -> String {
    match mode {
        "auto" => "自动".to_string(),
        "acceptEdits" => "自动接受编辑".to_string(),
        "plan" => "计划".to_string(),
        "default" | "manual" => "默认".to_string(),
        other => cut_chars(other, 20),
    }
}

fn auto_mode_suggestion(scope: &Scope, input: &Value, existing: &[Value]) -> Option<Value> {
    if scope.format != hook_formats::CLAUDE
        || scope.id != "claude"
        || !matches!(
            json_text(input, "permission_mode"),
            Some("default" | "acceptEdits")
        )
    {
        return None;
    }
    if existing.iter().any(|s| {
        json_text(s, "type") == Some("setMode") && json_text(s, "mode") == Some("auto")
    }) {
        return None;
    }
    Some(serde_json::json!({
        "type": "setMode",
        "mode": "auto",
        "destination": "session"
    }))
}

fn zcode_rule_suggestion(scope: &Scope, input: &Value, tool: &str, args: &Value) -> Option<Value> {
    if scope.format != hook_formats::CLAUDE || scope.id != "zcode" || tool.is_empty() {
        return None;
    }
    if json_text(input, "mode") == Some("guarded")
        || json_text(input, "permission_mode") == Some("guarded")
    {
        return None;
    }
    let content = ["command", "url", "file_path", "path", "pattern"]
        .iter()
        .find_map(|k| json_text(args, k).filter(|s| !s.trim().is_empty()))?;
    Some(serde_json::json!({
        "type": "addRules",
        "behavior": "allow",
        "rules": [{ "toolName": tool, "ruleContent": content }]
    }))
}

fn decision_json(key: &str, suggestion: Option<&Value>) -> String {
    let mut decision = serde_json::Map::new();
    decision.insert(
        "behavior".to_string(),
        Value::String(if key == KEY_DENY { "deny" } else { "allow" }.to_string()),
    );
    if key == KEY_DENY {
        decision.insert(
            "message".to_string(),
            Value::String("用户在灵屿中拒绝了这个操作。".to_string()),
        );
    } else if key != KEY_ALLOW {
        if let Some(sug) = suggestion {
            decision.insert("updatedPermissions".to_string(), Value::Array(vec![sug.clone()]));
        }
    }
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision
        }
    })
    .to_string()
}

fn ide_decision_json(key: &str) -> String {
    let mut out = serde_json::Map::new();
    out.insert(
        "hookEventName".to_string(),
        Value::String("PermissionRequest".to_string()),
    );
    out.insert(
        "permissionDecision".to_string(),
        Value::String(if key == KEY_DENY { "deny" } else { "allow" }.to_string()),
    );
    if key == KEY_DENY {
        out.insert(
            "permissionDecisionReason".to_string(),
            Value::String("用户在灵屿中拒绝了这个操作。".to_string()),
        );
    }
    serde_json::json!({ "hookSpecificOutput": out }).to_string()
}

fn plan_question(scope: &Scope, args: &Value, at_permission: bool) -> AgentHookPlan {
    let Some(list) = args.get("questions").and_then(|v| v.as_array()) else {
        return AgentHookPlan::default();
    };
    if list.is_empty() {
        return AgentHookPlan::default();
    }
    let mut questions = Vec::new();
    let mut question_texts = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let Some(text) = json_text(item, "question") else {
            continue;
        };
        let mut labels = Vec::new();
        let mut options = Vec::new();
        if let Some(choices) = item.get("options").and_then(|v| v.as_array()) {
            for c in choices {
                if let Some(label) = json_text(c, "label") {
                    options.push(NoticeOption {
                        key: labels.len().to_string(),
                        label: label.to_string(),
                        description: json_text(c, "description").map(str::to_string),
                    });
                    labels.push(label.to_string());
                }
            }
        }
        questions.push(NoticeQuestion {
            id: index.to_string(),
            header: json_text(item, "header").map(str::to_string),
            question: text.to_string(),
            multi_select: Some(json_bool(item, "multiSelect") == Some(true)),
            allow_other: Some(true),
            options: Some(options),
        });
        question_texts.push((text.to_string(), labels));
    }
    if questions.is_empty() {
        return AgentHookPlan::default();
    }
    let title = questions[0]
        .header
        .as_deref()
        .filter(|h| !h.is_empty())
        .unwrap_or("需要你选择")
        .to_string();
    let holds = !at_permission && question_holds(&scope.format, &scope.id);
    let body = if questions.len() == 1 {
        questions[0].question.clone()
    } else {
        questions
            .iter()
            .map(|q| format!("· {}", q.question))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let ask = NoticeMessage {
        app_name: Some(scope.name.clone()),
        context: scope.context(),
        replace_id: Some(scope.key()),
        category: Some("info".to_string()),
        title: Some(title.clone()),
        body: Some(body),
        questions: Some(questions.clone()),
        actions: holds.then(|| {
            vec![NoticeActionInfo {
                key: KEY_TERMINAL.to_string(),
                label: format!("在 {} 中回答", scope.name),
                ..Default::default()
            }]
        }),
        wait: Some(true),
        holds: holds.then_some(true),
        ..Default::default()
    };
    let call = call_stamp(Some(QUESTION_TOOL), args);
    let watch = match (&scope.transcript, &call) {
        (Some(file), Some(c)) => Some(AgentCallWatch {
            file: file.clone(),
            tool: QUESTION_TOOL.to_string(),
            call: c.clone(),
            moved: scope.state(agent_states::WORKING, None, None, Some(c.clone())),
            interrupted: scope.state(agent_states::IDLE, None, None, None),
        }),
        _ => None,
    };
    AgentHookPlan {
        report: Some(scope.state(agent_states::QUESTION, Some(title), None, call.clone())),
        ask: Some(ask),
        answered: Some(scope.state(agent_states::WORKING, None, None, call)),
        watch,
        reply_kind: Some(AskReplyKind::Question {
            format: scope.format.clone(),
            original_args: args.clone(),
            question_texts,
            questions,
            at_permission,
        }),
        ..Default::default()
    }
}

fn collect_given(
    question_texts: &[(String, Vec<String>)],
    questions: &[NoticeQuestion],
    answers: &[NoticeAnswer],
) -> Option<Vec<Vec<String>>> {
    let mut given = Vec::with_capacity(questions.len());
    for (i, q) in questions.iter().enumerate() {
        let answer = answers.iter().find(|a| a.id == q.id);
        let mut labels: Vec<String> = answer
            .and_then(|a| a.keys.as_ref())
            .into_iter()
            .flatten()
            .filter_map(|k| k.parse::<usize>().ok())
            .filter_map(|idx| question_texts.get(i).and_then(|qt| qt.1.get(idx)).cloned())
            .collect();
        if let Some(typed) = answer.and_then(|a| a.text.as_deref()) {
            let trimmed = typed.trim();
            if !trimmed.is_empty() {
                labels.push(trimmed.to_string());
            }
        }
        if labels.is_empty() {
            return None;
        }
        given.push(labels);
    }
    Some(given)
}

fn opencode_answers_json(
    question_texts: &[(String, Vec<String>)],
    questions: &[NoticeQuestion],
    answers: &[NoticeAnswer],
) -> Option<String> {
    let given = collect_given(question_texts, questions, answers)?;
    Some(serde_json::json!({ "answers": given }).to_string())
}

fn question_reply_json(
    original_args: &Value,
    question_texts: &[(String, Vec<String>)],
    questions: &[NoticeQuestion],
    answers: &[NoticeAnswer],
    at_permission: bool,
) -> Option<String> {
    let given = collect_given(question_texts, questions, answers)?;
    let mut updated = serde_json::Map::new();
    if let Some(orig) = original_args.as_object() {
        for (k, v) in orig {
            if k != "answers" {
                updated.insert(k.clone(), v.clone());
            }
        }
    }
    let mut ans_map = serde_json::Map::new();
    for (i, labels) in given.iter().enumerate() {
        if let Some((qtext, _)) = question_texts.get(i) {
            ans_map.insert(qtext.clone(), Value::String(labels.join(", ")));
        }
    }
    updated.insert("answers".to_string(), Value::Object(ans_map));

    let mut out = serde_json::Map::new();
    out.insert(
        "hookEventName".to_string(),
        Value::String(
            if at_permission {
                "PermissionRequest"
            } else {
                "PreToolUse"
            }
            .to_string(),
        ),
    );
    if at_permission {
        out.insert(
            "decision".to_string(),
            serde_json::json!({
                "behavior": "allow",
                "updatedInput": updated
            }),
        );
    } else {
        out.insert(
            "permissionDecision".to_string(),
            Value::String("allow".to_string()),
        );
        out.insert("updatedInput".to_string(), Value::Object(updated));
    }
    Some(serde_json::json!({ "hookSpecificOutput": out }).to_string())
}

fn json_text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.as_object()?
        .get(key)?
        .as_str()
        .filter(|s| !s.is_empty())
}

fn json_bool(v: &Value, key: &str) -> Option<bool> {
    v.as_object()?.get(key)?.as_bool()
}

fn extract_words(v: &Value, key: &str) -> String {
    let Some(val) = v.get(key) else {
        return String::new();
    };
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    let Some(arr) = val.as_array() else {
        return String::new();
    };
    arr.iter()
        .filter_map(|part| {
            part.as_str()
                .or_else(|| json_text(part, "text"))
                .filter(|s| !s.is_empty())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn project_name(input: &Value) -> String {
    let folder = json_text(input, "cwd").or_else(|| {
        input
            .get("workspace_roots")
            .or_else(|| input.get("workspacePaths"))
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str())
    });
    let Some(folder) = folder else {
        return String::new();
    };
    let trimmed = folder.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.rfind(['/', '\\']) {
        Some(idx) => trimmed[idx + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

fn first_question(args: &Value) -> Option<&str> {
    args.get("questions")?
        .as_array()?
        .first()
        .and_then(|q| json_text(q, "question"))
}

fn first_header(args: &Value) -> Option<&str> {
    args.get("questions")?
        .as_array()?
        .first()
        .and_then(|q| json_text(q, "header"))
}

fn one_line(text: &str, max_chars: usize) -> String {
    let collapsed: Vec<&str> = text
        .split(['\r', '\n', '\t'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    cut_chars(&collapsed.join(" "), max_chars)
}

fn cut_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let prefix: String = text.chars().take(max_chars - 1).collect();
        format!("{prefix}…")
    }
}

fn tail_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let suffix: String = text.chars().skip(count - (max_chars - 1)).collect();
        format!("…{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frame_codec_roundtrip_and_limit() {
        let mut msg = NoticeMessage {
            msg_type: msg_type::AGENT.to_string(),
            app_id: Some("claude".into()),
            app_name: Some("Claude Code".into()),
            session: Some("sess-1".into()),
            state: Some(agent_states::WORKING.into()),
            ..Default::default()
        };
        assert_eq!(msg.validate(), None);
        let mut buf = Vec::new();
        write_frame(&mut buf, &msg).unwrap();
        let mut cur = Cursor::new(buf);
        let back = read_frame(&mut cur).unwrap().unwrap();
        assert_eq!(back, msg);

        // 超过 MAX_FRAME 的帧头应被拒绝
        let mut bad = Vec::new();
        bad.extend_from_slice(&((MAX_FRAME as i32 + 1).to_le_bytes()));
        assert!(read_frame(&mut Cursor::new(bad)).is_err());
    }

    #[test]
    fn call_stamp_is_key_order_independent() {
        let a = serde_json::json!({"command":"cargo test","timeout":30});
        let b = serde_json::json!({"timeout":30,"command":"cargo test"});
        assert_eq!(call_stamp(Some("Bash"), &a), call_stamp(Some("Bash"), &b));
    }

    #[test]
    fn claude_permission_and_question_plans_build_exact_stdout() {
        let perm_input = serde_json::json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "s1",
            "cwd": "E:\\Repo\\MyApp",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test", "description": "运行测试" },
            "permission_mode": "default"
        });
        let plan = plan_hook(hook_formats::CLAUDE, "claude", "Claude Code", &perm_input);
        let ask = plan.ask.as_ref().unwrap();
        assert_eq!(ask.title.as_deref(), Some("请求运行命令"));
        assert_eq!(ask.context.as_deref(), Some("MyApp"));
        assert_eq!(ask.holds, None);
        assert!(ask.actions.as_ref().unwrap().iter().any(|a| a.key == KEY_ALWAYS_ALLOW));

        let reply = NoticeMessage {
            msg_type: msg_type::RESULT.into(),
            result: Some(wait_result::ACTION.into()),
            action_key: Some(KEY_ALLOW.into()),
            ..Default::default()
        };
        let stdout = plan.build_stdout_reply(Some(&reply)).unwrap();
        let v: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PermissionRequest");
        assert_eq!(v["hookSpecificOutput"]["decision"]["behavior"], "allow");

        let q_input = serde_json::json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "s1",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [{
                    "header": "方案",
                    "question": "选择哪一项？",
                    "options": [{ "label": "选项 A" }, { "label": "选项 B" }]
                }]
            }
        });
        let q_plan = plan_hook(hook_formats::CLAUDE, "claude", "Claude Code", &q_input);
        let q_reply = NoticeMessage {
            msg_type: msg_type::RESULT.into(),
            result: Some(wait_result::ACTION.into()),
            answers: Some(vec![NoticeAnswer {
                id: "0".into(),
                keys: Some(vec!["1".into()]),
                text: None,
            }]),
            ..Default::default()
        };
        let q_stdout = q_plan.build_stdout_reply(Some(&q_reply)).unwrap();
        let qv: Value = serde_json::from_str(&q_stdout).unwrap();
        assert_eq!(
            qv["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["选择哪一项？"],
            "选项 B"
        );
    }

    #[test]
    fn qoder_ide_detection_and_opencode_answers() {
        let ide_input = serde_json::json!({
            "hook_event_name": "PermissionRequest",
            "session_id": "q1",
            "extra": { "uid": "u" },
            "tool_name": "Edit",
            "tool_input": { "file_path": "src/main.rs" }
        });
        let plan = plan_hook(hook_formats::CLAUDE, "qoder", "Qoder", &ide_input);
        assert_eq!(plan.ask.as_ref().unwrap().holds, Some(true));
        let deny = NoticeMessage {
            msg_type: msg_type::RESULT.into(),
            result: Some(wait_result::ACTION.into()),
            action_key: Some(KEY_DENY.into()),
            ..Default::default()
        };
        let v: Value = serde_json::from_str(&plan.build_stdout_reply(Some(&deny)).unwrap()).unwrap();
        assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");

        let oc_q = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": "o1",
            "tool_name": "AskUserQuestion",
            "tool_input": {
                "questions": [{
                    "question": "Continue?",
                    "options": [{ "label": "Yes" }]
                }]
            }
        });
        let oc_plan = plan_hook(hook_formats::OPENCODE, "opencode", "OpenCode", &oc_q);
        let ans = NoticeMessage {
            msg_type: msg_type::RESULT.into(),
            result: Some(wait_result::ACTION.into()),
            answers: Some(vec![NoticeAnswer {
                id: "0".into(),
                keys: Some(vec!["0".into()]),
                text: None,
            }]),
            ..Default::default()
        };
        let oc_out: Value = serde_json::from_str(&oc_plan.build_stdout_reply(Some(&ans)).unwrap()).unwrap();
        assert_eq!(oc_out["answers"][0][0], "Yes");
    }
}
