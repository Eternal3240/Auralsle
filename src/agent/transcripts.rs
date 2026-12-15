//! 本地盘转录尾随与会话名称读取（1:1 移植自 `AgentTranscripts.cs` 与 `AgentTitles.cs`）。
//!
//! 安全边界：只读取本机本地盘符路径（`X:\...` 或 `X:/...`），绝不打开 UNC 网络路径。

use crate::agent::protocol::call_stamp;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const INTERRUPT_MARK: &str = "\"[Request interrupted by user";
const CLAUDE_TITLE_MARK: &str = "\"type\":\"custom-title\"";
const CLAUDE_PROMPT_MARK: &str = "\"type\":\"last-prompt\"";
const TAIL_BYTES: u64 = 256 * 1024;
const WHOLE_LIMIT: u64 = 16 * 1024 * 1024;
const READ_LIMIT: u64 = 512 * 1024;

pub fn is_local_drive_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

pub fn file_length(path: &str) -> Option<u64> {
    if !is_local_drive_path(path) {
        return None;
    }
    std::fs::metadata(path).ok().map(|m| m.len())
}

pub fn read_lines_range(path: &str, start: u64, end: u64) -> Vec<String> {
    if !is_local_drive_path(path) || end <= start || (end - start) > WHOLE_LIMIT {
        return Vec::new();
    }
    let Ok(mut f) = OpenOptions::new().read(true).open(path) else {
        return Vec::new();
    };
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let len = (end - start) as usize;
    let mut buf = vec![0u8; len];
    let mut read = 0usize;
    while read < len {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => break,
        }
    }
    buf.truncate(read);
    String::from_utf8_lossy(&buf)
        .lines()
        .map(str::trim_end)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub struct TranscriptTail {
    pub file: String,
    pub position: u64,
}

impl TranscriptTail {
    pub fn new(file: String, position: u64) -> Self {
        Self { file, position }
    }

    pub fn read_new_lines(&mut self) -> Vec<String> {
        let Some(len) = file_length(&self.file) else {
            return Vec::new();
        };
        if len < self.position {
            self.position = len;
            return Vec::new();
        }
        if len == self.position {
            return Vec::new();
        }
        let end = len.min(self.position.saturating_add(READ_LIMIT));
        let lines = read_lines_range(&self.file, self.position, end);
        self.position = end;
        lines
    }
}

pub fn is_interrupted_record(val: &Value) -> bool {
    if val.get("isMeta").and_then(|v| v.as_bool()) == Some(true) {
        return false;
    }
    if val.get("type").and_then(|v| v.as_str()) != Some("user") {
        return false;
    }
    let Some(content) = val.get("message").and_then(|m| m.get("content")) else {
        return false;
    };
    if let Some(s) = content.as_str() {
        return s.starts_with("[Request interrupted by user");
    }
    if let Some(arr) = content.as_array() {
        return arr.iter().any(|part| {
            part.get("type").and_then(|t| t.as_str()) == Some("text")
                && part
                    .get("text")
                    .and_then(|t| t.as_str())
                    .is_some_and(|s| s.starts_with("[Request interrupted by user"))
        });
    }
    false
}

/// 检查转录新增行中是否有当前等待调用已完成结果的记录（供独立 `aura` 等待进程检测用户在工具内回答）。
pub fn call_has_result_in_lines(lines: &[String], tool: &str, call: &str) -> bool {
    for line in lines {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if val.get("type").and_then(|t| t.as_str()) == Some("assistant") {
            if let Some(arr) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                for item in arr {
                    if item.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                        && item.get("name").and_then(|t| t.as_str()) == Some(tool)
                    {
                        let input = item.get("input").unwrap_or(&Value::Null);
                        if call_stamp(Some(tool), input).as_deref() == Some(call) {
                            return false; // 还在发出 tool_use
                        }
                    }
                }
            }
        }
        if val.get("type").and_then(|t| t.as_str()) == Some("user") {
            if let Some(arr) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_array())
            {
                if arr
                    .iter()
                    .any(|p| p.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
                {
                    return true;
                }
            }
        }
    }
    false
}

pub fn read_session_title(harness: &str, session: &str, transcript: Option<&str>) -> Option<String> {
    if harness == "codex" {
        return codex_title_cached(session);
    }
    let file = transcript?;
    if !file.to_ascii_lowercase().ends_with(".jsonl") {
        return None;
    }
    claude_title_of(file)
}

pub fn read_last_prompt(transcript: Option<&str>) -> Option<String> {
    let file = transcript?;
    if !file.to_ascii_lowercase().ends_with(".jsonl") {
        return None;
    }
    let len = file_length(file)?;
    if len == 0 {
        return None;
    }
    let from = len.saturating_sub(TAIL_BYTES);
    let lines = read_lines_range(file, from, len);
    last_prompt_in_lines(&lines)
}

pub fn claude_title_in_lines(lines: &[String]) -> Option<String> {
    let mut title = None;
    for line in lines {
        if !line.contains(CLAUDE_TITLE_MARK) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|x| x.as_str()) == Some("custom-title") {
            if let Some(t) = v.get("customTitle").and_then(|x| x.as_str()).filter(|s| !s.is_empty())
            {
                title = Some(t.to_string());
            }
        }
    }
    title
}

pub fn last_prompt_in_lines(lines: &[String]) -> Option<String> {
    let mut prompt = None;
    for line in lines {
        if !line.contains(CLAUDE_PROMPT_MARK) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if v.get("type").and_then(|x| x.as_str()) == Some("last-prompt") {
            if let Some(p) = v.get("lastPrompt").and_then(|x| x.as_str()).filter(|s| !s.is_empty())
            {
                prompt = Some(p.to_string());
            }
        }
    }
    prompt
}

fn claude_title_of(file: &str) -> Option<String> {
    let len = file_length(file)?;
    if len == 0 {
        return None;
    }
    let from = len.saturating_sub(TAIL_BYTES);
    if let Some(t) = claude_title_in_lines(&read_lines_range(file, from, len)) {
        return Some(t);
    }
    if from > 0 && len <= WHOLE_LIMIT {
        return claude_title_in_lines(&read_lines_range(file, 0, from));
    }
    None
}

#[derive(Default)]
struct CodexIndexCache {
    path: String,
    len: u64,
    titles: HashMap<String, String>,
}

fn codex_title_cached(session: &str) -> Option<String> {
    static GATE: OnceLock<Mutex<CodexIndexCache>> = OnceLock::new();
    let home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".codex")
        });
    let file = home.join("session_index.jsonl");
    let meta = match std::fs::metadata(&file) {
        Ok(m) if m.len() > 0 && m.len() <= WHOLE_LIMIT => m,
        _ => return None,
    };
    let len = meta.len();
    let path_str = file.to_string_lossy().to_string();

    let lock = GATE.get_or_init(|| Mutex::new(CodexIndexCache::default()));
    let mut cache = lock.lock().ok()?;
    if cache.path != path_str || cache.len != len {
        cache.titles.clear();
        if let Ok(f) = File::open(&file) {
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let (Some(id), Some(name)) = (
                    v.get("id").and_then(|x| x.as_str()),
                    v.get("thread_name").and_then(|x| x.as_str()),
                ) {
                    if !name.is_empty() {
                        cache.titles.insert(id.to_string(), name.to_string());
                    }
                }
            }
        }
        cache.path = path_str;
        cache.len = len;
    }
    cache.titles.get(session).cloned()
}


// ──────────────────────────────────────────────────────────────────────────────
// Phase 2：免 Hook 本地 JSONL 增量转录扫描（融合 Fly Island `session_scan.rs`）
// 扫描最近 2 小时活跃的 Claude Code (`~/.claude/projects/*/*.jsonl`) 与
// Codex (`~/.codex/sessions/**/*.jsonl`) 转录，提取模型名、上下文 Token、权限模式、
// 子 Agent 数量、Todo 进度及实时状态，并通过 (mtime, len) 缓存实现零重复磁盘读取。
// ──────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct TranscriptSnapshot {
    pub harness: String,
    pub session_id: String,
    pub transcript_path: String,
    pub project: String,
    pub cwd: Option<String>,
    pub pid: Option<u32>,
    pub state: crate::agent::sessions::AgentState,
    pub prompt: String,
    pub message: String,
    pub model: Option<String>,
    pub context_tokens: Option<u64>,
    pub permission_mode: Option<String>,
    pub subagent_count: u16,
    pub todo_done: u16,
    pub todo_total: u16,
    pub updated_at: i64,
}

const SCAN_WINDOW_SECS: i64 = 2 * 3600;
const SCAN_TAIL_BYTES: u64 = 128 * 1024;

#[derive(Default)]
struct ScanCache {
    entries: HashMap<String, (u64, u64, TranscriptSnapshot)>,
}

fn scan_cache() -> &'static Mutex<ScanCache> {
    static CACHE: OnceLock<Mutex<ScanCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(ScanCache::default()))
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
}

fn read_claude_pid_map(home: &Path) -> HashMap<String, (u32, Option<String>)> {
    let mut map = HashMap::new();
    let dir = home.join(".claude").join("sessions");
    let Ok(rd) = std::fs::read_dir(dir) else {
        return map;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let pid = v
            .get("pid")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .or_else(|| p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse().ok()));
        let sid = v
            .get("sessionId")
            .or_else(|| v.get("session_id"))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let cwd = v
            .get("cwd")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let (Some(pid), Some(sid)) = (pid, sid) {
            map.insert(sid.to_string(), (pid, cwd));
        }
    }
    map
}

fn collect_recent_jsonl(root: &Path, depth: usize, cutoff_unix: i64, out: &mut Vec<(PathBuf, i64, u64)>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_recent_jsonl(&p, depth + 1, cutoff_unix, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") && meta.len() > 0 {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if mtime >= cutoff_unix {
                out.push((p, mtime, meta.len()));
            }
        }
    }
}

fn project_name_from_cwd(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn parse_claude_transcript(
    path: &Path,
    mtime: i64,
    len: u64,
    pid_map: &HashMap<String, (u32, Option<String>)>,
    now_unix: i64,
) -> Option<TranscriptSnapshot> {
    use crate::agent::sessions::AgentState;
    let path_str = path.to_string_lossy().to_string();
    let from = len.saturating_sub(SCAN_TAIL_BYTES);
    let lines = read_lines_range(&path_str, from, len);
    if lines.is_empty() {
        return None;
    }

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let mut cwd: Option<String> = None;
    let mut model: Option<String> = None;
    let mut context_tokens: Option<u64> = None;
    let mut permission_mode: Option<String> = None;
    let mut prompt = String::new();
    let mut message = String::new();
    let mut active_subagents: u16 = 0;
    let mut todo_done: u16 = 0;
    let mut todo_total: u16 = 0;
    let mut state = AgentState::Idle;

    for line in &lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(sid) = v.get("sessionId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            session_id = sid.to_string();
        }
        if let Some(c) = v.get("cwd").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            cwd = Some(c.to_string());
        }
        if let Some(pm) = v.get("permissionMode").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            permission_mode = Some(pm.to_string());
        }
        let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        if kind == "user" {
            if is_interrupted_record(&v) {
                state = AgentState::Idle;
                continue;
            }
            if v.get("isMeta").and_then(|x| x.as_bool()) == Some(true) {
                continue;
            }
            if let Some(content) = v.get("message").and_then(|m| m.get("content")) {
                if let Some(s) = content.as_str() {
                    let clean = crate::agent::protocol::clean_single_line(s);
                    if !clean.is_empty() {
                        prompt = clean;
                        state = AgentState::Working;
                    }
                } else if let Some(arr) = content.as_array() {
                    let has_tool_result = arr
                        .iter()
                        .any(|p| p.get("type").and_then(|t| t.as_str()) == Some("tool_result"));
                    if has_tool_result {
                        state = AgentState::Working;
                    } else if let Some(txt) = arr.iter().find_map(|p| {
                        (p.get("type").and_then(|t| t.as_str()) == Some("text"))
                            .then(|| p.get("text").and_then(|t| t.as_str()))
                            .flatten()
                    }) {
                        let clean = crate::agent::protocol::clean_single_line(txt);
                        if !clean.is_empty() {
                            prompt = clean;
                            state = AgentState::Working;
                        }
                    }
                }
            }
        } else if kind == "assistant" {
            if let Some(msg) = v.get("message") {
                if let Some(m) = msg.get("model").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    model = Some(m.to_string());
                }
                if let Some(u) = msg.get("usage") {
                    let inp = u.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                    let cr = u.get("cache_read_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                    let cc = u.get("cache_creation_input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                    let tot = inp + cr + cc;
                    if tot > 0 {
                        context_tokens = Some(tot);
                    }
                }
                let stop_reason = msg.get("stop_reason").and_then(|x| x.as_str()).unwrap_or("");
                let mut saw_tool_use = false;
                let mut saw_question = false;
                if let Some(arr) = msg.get("content").and_then(|c| c.as_array()) {
                    for item in arr {
                        let it = item.get("type").and_then(|x| x.as_str()).unwrap_or("");
                        if it == "text" {
                            if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                                let clean = crate::agent::protocol::clean_single_line(t);
                                if !clean.is_empty() {
                                    message = clean;
                                }
                            }
                        } else if it == "tool_use" {
                            saw_tool_use = true;
                            let tname = item.get("name").and_then(|x| x.as_str()).unwrap_or("");
                            if tname == "AskUserQuestion" {
                                saw_question = true;
                            } else if tname == "Task" || tname == "Agent" {
                                active_subagents = active_subagents.saturating_add(1);
                            } else if tname == "TodoWrite" {
                                if let Some(todos) = item
                                    .get("input")
                                    .and_then(|i| i.get("todos"))
                                    .and_then(|t| t.as_array())
                                {
                                    todo_total = todos.len() as u16;
                                    todo_done = todos
                                        .iter()
                                        .filter(|t| {
                                            t.get("status").and_then(|s| s.as_str()) == Some("completed")
                                        })
                                        .count() as u16;
                                }
                            }
                        }
                    }
                }
                if saw_question {
                    state = AgentState::Question;
                } else if stop_reason == "end_turn" && !saw_tool_use {
                    state = AgentState::Done;
                } else {
                    state = AgentState::Working;
                }
            }
        }
    }

    let (pid, pid_cwd) = pid_map
        .get(&session_id)
        .map(|(p, c)| (Some(*p), c.clone()))
        .unwrap_or((None, None));
    if cwd.is_none() {
        cwd = pid_cwd;
    }
    if state.busy() && now_unix.saturating_sub(mtime) >= crate::agent::sessions::WORKING_SILENCE_SECS {
        state = AgentState::Idle;
    }
    let project = cwd
        .as_deref()
        .map(project_name_from_cwd)
        .unwrap_or_default();

    Some(TranscriptSnapshot {
        harness: "claude".into(),
        session_id,
        transcript_path: path_str,
        project,
        cwd,
        pid,
        state,
        prompt,
        message,
        model,
        context_tokens,
        permission_mode,
        subagent_count: active_subagents,
        todo_done,
        todo_total,
        updated_at: mtime,
    })
}

fn parse_codex_transcript(path: &Path, mtime: i64, len: u64, now_unix: i64) -> Option<TranscriptSnapshot> {
    use crate::agent::sessions::AgentState;
    let path_str = path.to_string_lossy().to_string();
    let from = len.saturating_sub(SCAN_TAIL_BYTES);
    let lines = read_lines_range(&path_str, from, len);
    if lines.is_empty() {
        return None;
    }

    let mut session_id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let mut cwd: Option<String> = None;
    let mut model: Option<String> = None;
    let mut context_tokens: Option<u64> = None;
    let mut prompt = String::new();
    let mut message = String::new();
    let mut state = AgentState::Idle;

    for line in &lines {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let payload = v.get("payload").unwrap_or(&v);
        if kind == "session_meta" {
            if let Some(id) = payload.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                session_id = id.to_string();
            }
            if let Some(c) = payload.get("cwd").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                cwd = Some(c.to_string());
            }
            if let Some(m) = payload.get("model").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                model = Some(m.to_string());
            }
        } else if kind == "event_msg" {
            let ev = payload.get("type").and_then(|x| x.as_str()).unwrap_or("");
            match ev {
                "task_started" | "user_message" => {
                    state = AgentState::Working;
                    if let Some(m) = payload.get("message").and_then(|x| x.as_str()) {
                        let clean = crate::agent::protocol::clean_single_line(m);
                        if !clean.is_empty() {
                            prompt = clean;
                        }
                    }
                }
                "task_complete" | "agent_message" => {
                    state = AgentState::Done;
                    if let Some(m) = payload
                        .get("last_agent_message")
                        .or_else(|| payload.get("message"))
                        .and_then(|x| x.as_str())
                    {
                        let clean = crate::agent::protocol::clean_single_line(m);
                        if !clean.is_empty() {
                            message = clean;
                        }
                    }
                }
                "token_count" => {
                    if let Some(tot) = payload
                        .get("info")
                        .and_then(|i| i.get("total_token_usage"))
                        .and_then(|t| t.get("total_tokens"))
                        .and_then(|x| x.as_u64())
                    {
                        context_tokens = Some(tot);
                    }
                }
                _ => {}
            }
        }
    }

    if state.busy() && now_unix.saturating_sub(mtime) >= crate::agent::sessions::WORKING_SILENCE_SECS {
        state = AgentState::Idle;
    }
    let project = cwd
        .as_deref()
        .map(project_name_from_cwd)
        .unwrap_or_default();

    Some(TranscriptSnapshot {
        harness: "codex".into(),
        session_id,
        transcript_path: path_str,
        project,
        cwd,
        pid: None,
        state,
        prompt,
        message,
        model,
        context_tokens,
        permission_mode: None,
        subagent_count: 0,
        todo_done: 0,
        todo_total: 0,
        updated_at: mtime,
    })
}

/// 扫描最近 2 小时内活跃的 Claude Code 与 Codex 本地转录文件（带 mtime+size 缓存）。
pub fn scan_recent_transcripts(now_unix: i64) -> Vec<TranscriptSnapshot> {
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    let cutoff = now_unix.saturating_sub(SCAN_WINDOW_SECS);
    let pid_map = read_claude_pid_map(&home);

    let mut claude_files = Vec::new();
    collect_recent_jsonl(&home.join(".claude").join("projects"), 0, cutoff, &mut claude_files);
    claude_files.sort_by(|a, b| b.1.cmp(&a.1));
    claude_files.truncate(24);

    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let mut codex_files = Vec::new();
    collect_recent_jsonl(&codex_home.join("sessions"), 0, cutoff, &mut codex_files);
    codex_files.sort_by(|a, b| b.1.cmp(&a.1));
    codex_files.truncate(16);

    let mut out = Vec::new();
    let Ok(mut cache) = scan_cache().lock() else {
        return out;
    };

    for (path, mtime, len) in claude_files {
        let key = path.to_string_lossy().to_string();
        if let Some((cm, cl, snap)) = cache.entries.get(&key) {
            if *cm == mtime as u64 && *cl == len {
                out.push(snap.clone());
                continue;
            }
        }
        if let Some(snap) = parse_claude_transcript(&path, mtime, len, &pid_map, now_unix) {
            cache.entries.insert(key, (mtime as u64, len, snap.clone()));
            out.push(snap);
        }
    }

    for (path, mtime, len) in codex_files {
        let key = path.to_string_lossy().to_string();
        if let Some((cm, cl, snap)) = cache.entries.get(&key) {
            if *cm == mtime as u64 && *cl == len {
                out.push(snap.clone());
                continue;
            }
        }
        if let Some(snap) = parse_codex_transcript(&path, mtime, len, now_unix) {
            cache.entries.insert(key, (mtime as u64, len, snap.clone()));
            out.push(snap);
        }
    }

    out
}
