//! BrimDeck 本机 AI 工具会话 Token 与费用统计扫描器（Claude / Codex / WorkBuddy / Qoder / CommandCode / CodeAgent / OpenCode / Kimi / Pi）。

use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::pricing::{CostSummary, PricingTable, TokenEntry};
use crate::quota_brim::vault::{
    appdata_roaming, claude_home, codex_home, kimi_home, user_home,
};
use crate::winsqlite::SqliteDb;
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Timelike};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_JSONL_LINE_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, Default)]
pub struct TrendBucket {
    pub start_secs: i64,
    pub label: String,
    pub full_label: String,
    pub tokens: u64,
    pub cost: CostSummary,
}

#[derive(Clone, Debug, Default)]
pub struct ModelBreakdownRow {
    pub model: String,
    pub tokens: u64,
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub cost: CostSummary,
}

#[derive(Clone, Debug, Default)]
pub struct LocalUsageSummary {
    pub available: bool,
    pub note: String,
    pub today_tokens: u64,
    pub today_cost: CostSummary,
    pub week_tokens: u64,
    pub week_cost: CostSummary,
    pub daily_7d: Vec<TrendBucket>,
    pub hourly_today: Vec<TrendBucket>,
    pub models_today: Vec<ModelBreakdownRow>,
    pub models_week: Vec<ModelBreakdownRow>,
}

pub fn scan_local_usage(sources: &[BrimSource], pricing: &PricingTable, now_secs: i64) -> HashMap<BrimSource, LocalUsageSummary> {
    let mut out = HashMap::new();
    let seen_srcs: HashSet<BrimSource> = sources.iter().copied().collect();
    for src in seen_srcs {
        let summary = scan_single_source(src, pricing, now_secs);
        out.insert(src, summary);
    }
    out
}

pub fn scan_single_source(source: BrimSource, pricing: &PricingTable, now_secs: i64) -> LocalUsageSummary {
    let today = local_date_from_epoch(now_secs);
    let cutoff_date = today - Duration::days(6);
    let cutoff_secs = local_midnight_epoch(cutoff_date);

    let (available, note, mut entries) = match source {
        BrimSource::Antigravity => scan_antigravity_conversations(cutoff_secs),
        BrimSource::Claude => scan_claude_projects(cutoff_secs),
        BrimSource::Codex => scan_codex_sessions(cutoff_secs),
        BrimSource::CodeAgent => scan_claude_like_projects(&[".codeagent"], "cac:", cutoff_secs),
        BrimSource::CommandCode => scan_command_code_logs(cutoff_secs),
        BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => {
            scan_workbuddy_logs(source, cutoff_secs)
        }
        BrimSource::Qoder | BrimSource::QoderCn => scan_qoder_logs(source, cutoff_secs),
        BrimSource::OpenCode | BrimSource::OpenCodeGo => scan_opencode_db(cutoff_secs),
        BrimSource::Cursor => scan_cursor_local_usage(cutoff_secs),
        BrimSource::Kimi | BrimSource::KimiApi => scan_kimi_logs(cutoff_secs),
        _ => (false, "此来源仅提供额度状态，无本机会话 Token 日志。".into(), Vec::new()),
    };

    entries.retain(|e| e.time_secs >= cutoff_secs && e.time_secs <= now_secs + 60 && e.total() > 0);
    build_summary(available, note, &entries, pricing, today, now_secs)
}

pub fn build_summary(
    available: bool,
    note: String,
    entries: &[TokenEntry],
    pricing: &PricingTable,
    today: NaiveDate,
    now_secs: i64,
) -> LocalUsageSummary {
    let today_start = local_midnight_epoch(today);
    let week_start = local_midnight_epoch(today - Duration::days(6));

    let mut today_entries: Vec<&TokenEntry> = Vec::new();
    let mut week_entries: Vec<&TokenEntry> = Vec::new();
    for e in entries {
        if e.time_secs >= week_start {
            week_entries.push(e);
            if e.time_secs >= today_start {
                today_entries.push(e);
            }
        }
    }

    let today_tokens: u64 = today_entries.iter().map(|e| e.total()).sum();
    let week_tokens: u64 = week_entries.iter().map(|e| e.total()).sum();
    let today_cost = pricing.summarize(today_entries.iter().copied());
    let week_cost = pricing.summarize(week_entries.iter().copied());

    // 7-day trend buckets (oldest -> today)
    let mut daily_7d = Vec::with_capacity(7);
    for d_off in (0..=6).rev() {
        let day = today - Duration::days(d_off);
        let ds = local_midnight_epoch(day);
        let de = ds + 86_400;
        let bucket_entries: Vec<&TokenEntry> = week_entries
            .iter()
            .copied()
            .filter(|e| e.time_secs >= ds && e.time_secs < de)
            .collect();
        let tokens = bucket_entries.iter().map(|e| e.total()).sum();
        let cost = pricing.summarize(bucket_entries);
        daily_7d.push(TrendBucket {
            start_secs: ds,
            label: day.format("%m/%d").to_string(),
            full_label: day.format("%Y-%m-%d").to_string(),
            tokens,
            cost,
        });
    }

    // Today's hourly trend buckets (00:00 -> current hour)
    let cur_hour = DateTime::from_timestamp(now_secs, 0)
        .map(|u| u.with_timezone(&Local).hour() as i64)
        .unwrap_or(23)
        .clamp(0, 23);
    let mut hourly_today = Vec::with_capacity((cur_hour + 1) as usize);
    for h in 0..=cur_hour {
        let hs = today_start + h * 3600;
        let he = hs + 3600;
        let bucket_entries: Vec<&TokenEntry> = today_entries
            .iter()
            .copied()
            .filter(|e| e.time_secs >= hs && e.time_secs < he)
            .collect();
        let tokens = bucket_entries.iter().map(|e| e.total()).sum();
        let cost = pricing.summarize(bucket_entries);
        hourly_today.push(TrendBucket {
            start_secs: hs,
            label: format!("{h:02}"),
            full_label: format!("{} {h:02}:00–{:02}:00", today.format("%Y-%m-%d"), (h + 1) % 24),
            tokens,
            cost,
        });
    }

    let models_today = aggregate_models(&today_entries, pricing);
    let models_week = aggregate_models(&week_entries, pricing);

    LocalUsageSummary {
        available,
        note,
        today_tokens,
        today_cost,
        week_tokens,
        week_cost,
        daily_7d,
        hourly_today,
        models_today,
        models_week,
    }
}

fn aggregate_models(entries: &[&TokenEntry], pricing: &PricingTable) -> Vec<ModelBreakdownRow> {
    let mut by_model: BTreeMap<String, Vec<&TokenEntry>> = BTreeMap::new();
    for &e in entries {
        let name = if e.model.trim().is_empty() {
            "unknown".to_owned()
        } else {
            e.model.clone()
        };
        by_model.entry(name).or_default().push(e);
    }
    let mut rows: Vec<ModelBreakdownRow> = by_model
        .into_iter()
        .map(|(model, list)| {
            let mut input = 0u64;
            let mut cache_read = 0u64;
            let mut cache_write = 0u64;
            let mut output = 0u64;
            for e in &list {
                input += e.input;
                cache_read += e.cache_read;
                cache_write += e.cache_write + e.cache_write_hour;
                output += e.output;
            }
            let tokens = input + cache_read + cache_write + output;
            let cost = pricing.summarize(list.iter().copied());
            ModelBreakdownRow {
                model,
                tokens,
                input,
                cache_read,
                cache_write,
                output,
                cost,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.tokens
            .cmp(&a.tokens)
            .then_with(|| a.model.cmp(&b.model))
    });
    rows
}

fn local_date_from_epoch(epoch_secs: i64) -> NaiveDate {
    DateTime::from_timestamp(epoch_secs, 0)
        .map(|u| u.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

fn local_midnight_epoch(date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).unwrap_or_default();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| Local.from_local_datetime(&naive).latest())
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| naive.and_utc().timestamp())
}

fn collect_jsonl_files(root: &Path, cutoff_secs: i64, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let cutoff_sys = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(cutoff_secs.max(0) as u64);
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            collect_jsonl_files(&path, cutoff_secs, out);
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let recent = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .is_none_or(|mod_t| mod_t >= cutoff_sys);
            if recent {
                out.push(path);
            }
        }
    }
}

fn read_jsonl_lines_matching(
    path: &Path,
    needles: &[&[u8]],
    mut on_line: impl FnMut(&serde_json::Value),
) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut buf = Vec::with_capacity(8192);
    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        if buf.len() > MAX_JSONL_LINE_BYTES {
            continue;
        }
        let slice = buf
            .strip_prefix(&[0xEF, 0xBB, 0xBF])
            .unwrap_or(&buf);
        if !needles
            .iter()
            .any(|needle| slice.windows(needle.len()).any(|w| w == *needle))
        {
            continue;
        }
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(slice) {
            on_line(&val);
        }
    }
}

fn parse_ts(v: &serde_json::Value) -> Option<i64> {
    crate::quota_brim::metrics::parse_datetime_secs(v)
}

fn cnt(v: &serde_json::Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as u64))
        .unwrap_or(0)
        .min(1_000_000_000_000_000)
}

fn scan_claude_projects(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let mut roots = Vec::new();
    if let Some(ch) = claude_home() {
        roots.push(ch.join("projects"));
    }
    scan_claude_folders(&roots, "claude:", cutoff_secs)
}

fn scan_claude_like_projects(
    dir_names: &[&str],
    prefix: &str,
    cutoff_secs: i64,
) -> (bool, String, Vec<TokenEntry>) {
    let mut roots = Vec::new();
    if let Some(h) = user_home() {
        for dn in dir_names {
            roots.push(h.join(dn).join("projects"));
        }
    }
    scan_claude_folders(&roots, prefix, cutoff_secs)
}

fn scan_claude_folders(
    roots: &[PathBuf],
    prefix: &str,
    cutoff_secs: i64,
) -> (bool, String, Vec<TokenEntry>) {
    let mut files = Vec::new();
    let mut any_dir = false;
    for r in roots {
        if r.is_dir() {
            any_dir = true;
            collect_jsonl_files(r, cutoff_secs, &mut files);
        }
    }
    if !any_dir {
        return (false, "未找到本机会话记录。".into(), Vec::new());
    }
    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        read_jsonl_lines_matching(path, &[b"\"usage\""], |obj| {
            let typ = obj["type"].as_str().unwrap_or_default();
            if typ != "assistant" {
                return;
            }
            let Some(t) = parse_ts(&obj["timestamp"]) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let msg = &obj["message"];
            let usage = &msg["usage"];
            if !usage.is_object() {
                return;
            }
            let creation = cnt(&usage["cache_creation_input_tokens"]);
            let hour = creation.min(cnt(&usage["cache_creation"]["ephemeral_1h_input_tokens"]));
            let msg_id = msg["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| obj["uuid"].as_str())
                .unwrap_or_default();
            let key = if msg_id.is_empty() {
                format!("{prefix}{t}:{}", cnt(&usage["output_tokens"]))
            } else {
                format!("{prefix}{msg_id}")
            };
            let entry = TokenEntry {
                key: key.clone(),
                time_secs: t,
                model: msg["model"].as_str().unwrap_or("unknown").to_owned(),
                price_model: None,
                input: cnt(&usage["input_tokens"]),
                cache_read: cnt(&usage["cache_read_input_tokens"]),
                cache_write: creation.saturating_sub(hour),
                cache_write_hour: hour,
                output: cnt(&usage["output_tokens"]),
                reported_cost_usd: None,
            };
            match dedup.get_mut(&key) {
                Some(old) if entry.total() >= old.total() => *old = entry,
                None => {
                    dedup.insert(key, entry);
                }
                _ => {}
            }
        });
    }
    let note = format!("本机最近 7 日 · {} 个记录文件", files.len());
    (true, note, dedup.into_values().collect())
}

fn scan_codex_sessions(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let Some(home) = codex_home() else {
        return (false, "未找到本机 Codex 会话目录。".into(), Vec::new());
    };
    let dirs = [home.join("sessions"), home.join("archived_sessions")];
    let mut files = Vec::new();
    let mut any_dir = false;
    for d in &dirs {
        if d.is_dir() {
            any_dir = true;
            collect_jsonl_files(d, cutoff_secs, &mut files);
        }
    }
    if !any_dir {
        return (false, "未找到本机 Codex 会话记录。".into(), Vec::new());
    }

    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        let mut cur_model = "gpt-5-codex".to_owned();
        let mut last_total = String::new();
        read_jsonl_lines_matching(path, &[b"\"token_count\"", b"\"turn_context\""], |obj| {
            let typ = obj["type"].as_str().unwrap_or_default();
            let payload = &obj["payload"];
            if typ == "turn_context" {
                if let Some(m) = payload["model"].as_str().filter(|s| !s.trim().is_empty()) {
                    cur_model = m.trim().to_owned();
                }
                return;
            }
            if typ != "event_msg" || payload["type"].as_str() != Some("token_count") {
                return;
            }
            let Some(t) = parse_ts(&obj["timestamp"]) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let info = &payload["info"];
            let cumulative = &info["total_token_usage"];
            let total_key = if cumulative.is_object() {
                cumulative.to_string()
            } else {
                String::new()
            };
            if !total_key.is_empty() {
                if total_key == last_total {
                    return;
                }
                last_total = total_key.clone();
            }
            let usage = &info["last_token_usage"];
            if !usage.is_object() {
                return;
            }
            let inp = cnt(&usage["input_tokens"]);
            let cached = inp.min(cnt(&usage["cached_input_tokens"]));
            let write = cnt(&usage["cache_write_input_tokens"]);
            let out = cnt(&usage["output_tokens"]);
            let key = format!(
                "codex:{t}:{}:{}:{out}",
                if total_key.is_empty() { &cur_model } else { &total_key },
                inp
            );
            dedup.entry(key.clone()).or_insert(TokenEntry {
                key,
                time_secs: t,
                model: cur_model.clone(),
                price_model: None,
                input: inp.saturating_sub(cached),
                cache_read: cached,
                cache_write: write,
                cache_write_hour: 0,
                output: out,
                reported_cost_usd: None,
            });
        });
    }
    let note = format!("本机 Codex · {} 个记录文件", files.len());
    (true, note, dedup.into_values().collect())
}

fn scan_command_code_logs(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let Some(h) = user_home() else {
        return (false, "未找到本机 Command Code 目录。".into(), Vec::new());
    };
    let proj = h.join(".commandcode").join("projects");
    if !proj.is_dir() {
        return (false, "未找到 Command Code 会话记录。".into(), Vec::new());
    }
    let mut files = Vec::new();
    collect_jsonl_files(&proj, cutoff_secs, &mut files);
    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        read_jsonl_lines_matching(path, &[b"\"usage\""], |obj| {
            if obj["type"].as_str() != Some("message") {
                return;
            }
            let Some(t) = parse_ts(&obj["timestamp"]) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let usage = &obj["usage"];
            if !usage.is_object() {
                return;
            }
            let inp = cnt(&usage["inputTokens"]);
            let read = cnt(&usage["cacheReadTokens"]);
            let write = cnt(&usage["cacheWriteTokens"]);
            let hour = write.min(cnt(&usage["cacheWriteTokens1h"]));
            let out = cnt(&usage["outputTokens"]);
            let rep = usage["costUsd"].as_f64().filter(|c| c.is_finite() && *c >= 0.0);
            let key = obj["message"]["meta"]["messageId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| obj["id"].as_str())
                .map(|s| format!("cmd:{s}"))
                .unwrap_or_else(|| format!("cmd:{t}:{inp}:{out}"));
            dedup.entry(key.clone()).or_insert(TokenEntry {
                key,
                time_secs: t,
                model: obj["model"].as_str().unwrap_or("unknown").to_owned(),
                price_model: None,
                input: inp.saturating_sub(read).saturating_sub(write),
                cache_read: read,
                cache_write: write.saturating_sub(hour),
                cache_write_hour: hour,
                output: out,
                reported_cost_usd: rep,
            });
        });
    }
    (true, format!("Command Code · {} 个文件", files.len()), dedup.into_values().collect())
}

fn scan_workbuddy_logs(source: BrimSource, cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let Some(h) = user_home() else {
        return (false, "未找到 WorkBuddy 目录。".into(), Vec::new());
    };
    let dir_name = if source == BrimSource::WorkBuddyAi {
        ".workbuddyai"
    } else {
        ".workbuddy"
    };
    let proj = h.join(dir_name).join("projects");
    let proj2 = h.join(dir_name);
    let root = if proj.is_dir() { proj } else { proj2 };
    if !root.is_dir() {
        return (false, "未找到 WorkBuddy 会话记录。".into(), Vec::new());
    }
    let prefix = if source == BrimSource::WorkBuddyAi { "wbai:" } else { "wb:" };
    let mut files = Vec::new();
    collect_jsonl_files(&root, cutoff_secs, &mut files);
    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        read_jsonl_lines_matching(path, &[b"\"rawUsage\"", b"\"usage\""], |obj| {
            if obj["type"].as_str() != Some("message") || obj["role"].as_str() != Some("assistant") {
                return;
            }
            let Some(t) = parse_ts(&obj["timestamp"]) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let data = &obj["providerData"];
            let raw = &data["rawUsage"];
            let (inp, read, write, out) = if raw.is_object() {
                let i = cnt(&raw["prompt_tokens"]);
                let r = cnt(&raw["prompt_tokens_details"]["cached_tokens"])
                    .max(cnt(&raw["prompt_cache_hit_tokens"]))
                    .max(cnt(&raw["cache_read_input_tokens"]));
                let w = cnt(&raw["cache_creation_input_tokens"])
                    .max(cnt(&raw["prompt_cache_write_tokens"]));
                let o = cnt(&raw["completion_tokens"]);
                (i, r.min(i), w, o)
            } else {
                let u = &data["usage"];
                if !u.is_object() {
                    return;
                }
                let i = cnt(&u["inputTokens"]);
                let r = u["inputTokensDetails"]
                    .as_array()
                    .map(|arr| arr.iter().map(|d| cnt(&d["cached_tokens"])).max().unwrap_or(0))
                    .unwrap_or(0);
                let o = cnt(&u["outputTokens"]);
                (i, r.min(i), 0, o)
            };
            let w_capped = write.min(inp.saturating_sub(read));
            let msg_id = data["messageId"].as_str().unwrap_or_default();
            let key = if !msg_id.is_empty() {
                format!("{prefix}{msg_id}:{}", data["stepSeq"].as_i64().unwrap_or(0))
            } else {
                format!("{prefix}{t}:{inp}:{read}:{out}")
            };
            let priced = data["requestModelName"]
                .as_str()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            dedup.entry(key.clone()).or_insert(TokenEntry {
                key,
                time_secs: t,
                model: data["model"].as_str().unwrap_or("unknown").to_owned(),
                price_model: priced,
                input: inp.saturating_sub(read).saturating_sub(w_capped),
                cache_read: read,
                cache_write: w_capped,
                cache_write_hour: 0,
                output: out,
                reported_cost_usd: None,
            });
        });
    }
    (true, format!("WorkBuddy · {} 个文件", files.len()), dedup.into_values().collect())
}

fn scan_qoder_logs(source: BrimSource, cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let global = source == BrimSource::Qoder;
    let Some(h) = user_home().map(|u| u.join(if global { ".qoder" } else { ".qodercn" })) else {
        return (false, "未找到 Qoder 会话记录。".into(), Vec::new());
    };
    let proj = h.join("projects");
    if !proj.is_dir() {
        return (false, "未找到 Qoder 会话记录。".into(), Vec::new());
    }
    let prefix = if global { "qoder:" } else { "qodercn:" };
    let mut files = Vec::new();
    collect_jsonl_files(&proj, cutoff_secs, &mut files);
    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        let mut cur_model = "unknown".to_owned();
        read_jsonl_lines_matching(path, &[b"\"usage\"", b"\"businessModelKey\""], |obj| {
            let typ = obj["type"].as_str().unwrap_or_default();
            if typ == "user" {
                if let Some(m) = obj["businessModelKey"].as_str().filter(|s| !s.is_empty()) {
                    cur_model = m.to_owned();
                }
                return;
            }
            if typ != "assistant" {
                return;
            }
            let Some(t) = parse_ts(&obj["timestamp"]) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let msg = &obj["message"];
            let usage = &msg["usage"];
            if !usage.is_object() {
                return;
            }
            let req_id = obj["requestTokenAnchor"]["requestId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| msg["id"].as_str())
                .unwrap_or_default();
            let key = format!("{prefix}{}:{req_id}:{t}", obj["sessionId"].as_str().unwrap_or_default());
            let creation = cnt(&usage["cache_creation_input_tokens"]);
            let hour = creation.min(cnt(&usage["cache_creation"]["ephemeral_1h_input_tokens"]));
            let model = if cur_model != "unknown" {
                cur_model.clone()
            } else {
                msg["model"].as_str().unwrap_or("unknown").to_owned()
            };
            dedup.entry(key.clone()).or_insert(TokenEntry {
                key,
                time_secs: t,
                model,
                price_model: None,
                input: cnt(&usage["input_tokens"]),
                cache_read: cnt(&usage["cache_read_input_tokens"]),
                cache_write: creation.saturating_sub(hour),
                cache_write_hour: hour,
                output: cnt(&usage["output_tokens"]),
                reported_cost_usd: None,
            });
        });
    }
    (true, format!("Qoder · {} 个文件", files.len()), dedup.into_values().collect())
}

fn scan_kimi_logs(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let mut dirs = Vec::new();
    if let Some(kh) = kimi_home() {
        dirs.push(kh.join("sessions"));
    }
    if let Some(h) = user_home() {
        dirs.push(h.join(".kimi").join("sessions"));
        dirs.push(h.join(".kimi-code").join("sessions"));
    }
    let mut files = Vec::new();
    let mut any_dir = false;
    for d in &dirs {
        if d.is_dir() {
            any_dir = true;
            collect_jsonl_files(d, cutoff_secs, &mut files);
        }
    }
    if !any_dir {
        return (false, "未找到 Kimi 本机会话记录。".into(), Vec::new());
    }
    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    for path in &files {
        read_jsonl_lines_matching(path, &[b"\"usage\""], |obj| {
            let Some(t) = parse_ts(&obj["timestamp"])
                .or_else(|| parse_ts(&obj["created_at"])) else {
                return;
            };
            if t < cutoff_secs {
                return;
            }
            let usage = if obj["usage"].is_object() {
                &obj["usage"]
            } else {
                &obj["message"]["usage"]
            };
            if !usage.is_object() {
                return;
            }
            let model_raw = obj["model"]
                .as_str()
                .or_else(|| obj["message"]["model"].as_str())
                .unwrap_or("kimi-k2.5");
            let model = normalize_kimi_model(model_raw);
            let inp = cnt(&usage["input_other"]).max(cnt(&usage["prompt_tokens"]));
            let cr = cnt(&usage["input_cache_read"]);
            let cw = cnt(&usage["input_cache_creation"]);
            let out = cnt(&usage["output"]).max(cnt(&usage["completion_tokens"]));
            let key = format!("kimi:{t}:{model}:{inp}:{out}");
            let pm = if model == "k3-256k" { Some("kimi-k3".to_owned()) } else { None };
            dedup.entry(key.clone()).or_insert(TokenEntry {
                key,
                time_secs: t,
                model,
                price_model: pm,
                input: inp,
                cache_read: cr,
                cache_write: cw,
                cache_write_hour: 0,
                output: out,
                reported_cost_usd: None,
            });
        });
    }
    (true, format!("Kimi · {} 个文件", files.len()), dedup.into_values().collect())
}

fn normalize_kimi_model(raw: &str) -> String {
    let bare = raw
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or(raw)
        .to_ascii_lowercase();
    match bare.as_str() {
        "k3" | "kimi-k3" => "kimi-k3".into(),
        "k3.1-pro" | "kimi-k3.1-pro" => "kimi-k3.1-pro".into(),
        "k3.1-pro-highspeed" | "kimi-k3.1-pro-highspeed" => "kimi-k3.1-pro-highspeed".into(),
        other => other.into(),
    }
}

fn scan_opencode_db(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let mut cands = Vec::new();
    if let Some(h) = user_home() {
        cands.push(h.join(".local").join("share").join("opencode").join("opencode.db"));
    }
    if let Some(r) = appdata_roaming() {
        cands.push(r.join("opencode").join("opencode.db"));
    }
    let Some(db_path) = cands.into_iter().find(|p| p.is_file()) else {
        return (false, "未找到 OpenCode 数据库。".into(), Vec::new());
    };
    let Ok(db) = SqliteDb::open_readonly(&db_path) else {
        return (false, "无法打开 OpenCode 数据库。".into(), Vec::new());
    };
    let cutoff_ms = cutoff_secs.saturating_mul(1000);
    let sql = format!(
        "SELECT id, time_created, data FROM message WHERE time_created >= {cutoff_ms} LIMIT 10000"
    );
    let Ok(rows) = db.query_rows(&sql, &[]) else {
        return (false, "OpenCode 消息表暂不可读。".into(), Vec::new());
    };
    let mut entries = Vec::new();
    for r in rows {
        let id = r.first().and_then(|v| v.as_deref()).unwrap_or_default();
        let ms = r
            .get(1)
            .and_then(|v| v.as_deref())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let Some(data_raw) = r.get(2).and_then(|v| v.as_deref()) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data_raw) else {
            continue;
        };
        if v["role"].as_str() != Some("assistant") {
            continue;
        }
        let tok = &v["tokens"];
        if !tok.is_object() {
            continue;
        }
        let inp = cnt(&tok["input"]);
        let out = cnt(&tok["output"]).saturating_add(cnt(&tok["reasoning"]));
        let cr = cnt(&tok["cache"]["read"]);
        let cw = cnt(&tok["cache"]["write"]);
        if inp + out + cr + cw == 0 {
            continue;
        }
        let cost = v["cost"].as_f64().filter(|c| c.is_finite() && *c >= 0.0);
        let model = v["modelID"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_owned();
        entries.push(TokenEntry {
            key: format!("opencode:{id}"),
            time_secs: ms / 1000,
            model,
            price_model: None,
            input: inp,
            cache_read: cr,
            cache_write: cw,
            cache_write_hour: 0,
            output: out,
            reported_cost_usd: cost,
        });
    }
    (true, format!("OpenCode · {} 条消息", entries.len()), entries)
}

fn scan_cursor_local_usage(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let Some(roaming) = appdata_roaming() else {
        return (false, "未找到 Cursor 数据目录。".into(), Vec::new());
    };
    let db_path = roaming.join("Cursor").join("User").join("globalStorage").join("state.vscdb");
    if !db_path.is_file() {
        return (false, "未找到 Cursor 本地数据库。".into(), Vec::new());
    }
    let Ok(db) = SqliteDb::open_readonly(&db_path) else {
        return (false, "无法打开 Cursor 本地数据库。".into(), Vec::new());
    };
    let Ok(rows) = db.query_rows(
        "SELECT value FROM ItemTable WHERE key='aiService.generations' LIMIT 1",
        &[],
    ) else {
        return (false, "Cursor 本地记录暂不可读。".into(), Vec::new());
    };
    let _ = cutoff_secs;
    let count = rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.as_deref())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.as_array().map(|a| a.len()))
        .unwrap_or(0);
    if count == 0 {
        return (false, "Cursor 本地未存储分请求 Token 计数。".into(), Vec::new());
    }
    (true, format!("Cursor 本机 · {count} 条最近生成"), Vec::new())
}

// ───────────────────────── Antigravity 2.x / CLI SQLite Protobuf 扫描 ─────────────────────────

#[derive(Clone)]
struct AgCacheEntry {
    modified: SystemTime,
    total_len: u64,
    cutoff_secs: i64,
    entries: Vec<TokenEntry>,
    complete: bool,
}

static AG_DB_CACHE: OnceLock<Mutex<HashMap<PathBuf, AgCacheEntry>>> = OnceLock::new();

#[derive(Clone)]
struct AgModelName {
    model: String,
    price: Option<String>,
}

fn scan_antigravity_conversations(cutoff_secs: i64) -> (bool, String, Vec<TokenEntry>) {
    let mut folders = Vec::new();
    if let Some(home) = user_home() {
        let base = home.join(".gemini");
        folders.push(base.join("antigravity").join("conversations"));
        folders.push(base.join("antigravity-cli").join("conversations"));
    }
    scan_antigravity_in_folders(&folders, cutoff_secs, true)
}

fn scan_antigravity_in_folders(
    folders: &[PathBuf],
    cutoff_secs: i64,
    use_cache: bool,
) -> (bool, String, Vec<TokenEntry>) {
    let existing: Vec<&PathBuf> = folders.iter().filter(|d| d.is_dir()).collect();
    if existing.is_empty() {
        return (false, "未找到本机 Antigravity 会话记录。".into(), Vec::new());
    }

    let cutoff_sys = UNIX_EPOCH + std::time::Duration::from_secs(cutoff_secs.max(0) as u64);
    let mut visited = HashSet::new();
    let mut fresh_parsed: Vec<(PathBuf, AgCacheEntry)> = Vec::new();
    let mut db_count = 0usize;
    let mut failed = 0usize;

    for folder in existing {
        let Ok(rd) = std::fs::read_dir(folder) else {
            continue;
        };
        for ent in rd.flatten() {
            let path = ent.path();
            if path.extension().and_then(|e| e.to_str()) != Some("db") {
                continue;
            }
            let Ok(meta) = ent.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let db_mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            let wal_path = {
                let mut os = path.as_os_str().to_os_string();
                os.push("-wal");
                PathBuf::from(os)
            };
            let wal_meta = std::fs::metadata(&wal_path).ok();
            let modified = wal_meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .filter(|wm| *wm > db_mtime)
                .unwrap_or(db_mtime);
            if modified < cutoff_sys {
                continue;
            }
            let total_len = meta.len().saturating_add(wal_meta.as_ref().map_or(0, |m| m.len()));
            visited.insert(path.clone());
            db_count += 1;

            let cached_hit = if use_cache {
                let cache = AG_DB_CACHE
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                cache
                    .get(&path)
                    .filter(|c| {
                        c.modified == modified
                            && c.total_len == total_len
                            && c.cutoff_secs <= cutoff_secs
                    })
                    .cloned()
            } else {
                None
            };

            let item = match cached_hit {
                Some(hit) => hit,
                None => {
                    let parsed = parse_antigravity_db(&path, cutoff_secs, modified, total_len);
                    fresh_parsed.push((path.clone(), parsed.clone()));
                    parsed
                }
            };
            if !item.complete {
                failed += 1;
            }
            if !use_cache && !fresh_parsed.iter().any(|(p, _)| p == &path) {
                fresh_parsed.push((path, item));
            }
        }
    }

    let mut dedup: HashMap<String, TokenEntry> = HashMap::new();
    if use_cache {
        let mut cache = AG_DB_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (p, item) in fresh_parsed {
            cache.insert(p, item);
        }
        cache.retain(|p, _| visited.contains(p));
        for p in &visited {
            if let Some(item) = cache.get(p) {
                for e in &item.entries {
                    if e.time_secs >= cutoff_secs {
                        dedup.entry(e.key.clone()).or_insert_with(|| e.clone());
                    }
                }
            }
        }
    } else {
        for (_, item) in fresh_parsed {
            for e in item.entries {
                if e.time_secs >= cutoff_secs {
                    dedup.entry(e.key.clone()).or_insert(e);
                }
            }
        }
    }

    let mut entries: Vec<TokenEntry> = dedup.into_values().collect();
    entries.sort_by_key(|e| e.time_secs);
    let since_str = local_date_from_epoch(cutoff_secs).format("%Y-%m-%d").to_string();
    let mut note = format!("本机 Antigravity {since_str} 起 · {db_count} 个会话");
    if failed > 0 {
        note.push_str(&format!(" · {failed} 个会话暂时无法读取"));
    }
    (true, note, entries)
}

fn parse_antigravity_db(
    database: &Path,
    cutoff_secs: i64,
    modified: SystemTime,
    total_len: u64,
) -> AgCacheEntry {
    let Ok(db) = SqliteDb::open_readonly_live(database) else {
        return AgCacheEntry {
            modified,
            total_len,
            cutoff_secs,
            entries: Vec::new(),
            complete: false,
        };
    };
    let Ok(steps) = db.query_blobs("SELECT metadata FROM steps WHERE metadata IS NOT NULL", &[])
    else {
        return AgCacheEntry {
            modified,
            total_len,
            cutoff_secs,
            entries: Vec::new(),
            complete: false,
        };
    };

    let mut models: HashMap<String, AgModelName> = HashMap::new();
    let mut by_enum: HashMap<u64, AgModelName> = HashMap::new();
    if let Ok(gen_rows) = db.query_blobs("SELECT data FROM gen_metadata WHERE data IS NOT NULL", &[])
    {
        for row in gen_rows {
            let Some(Some(raw)) = row.first() else {
                continue;
            };
            let Some(chat) = pb_read_bytes(raw, 1) else {
                continue;
            };
            let (usage, response, display) = pb_read_chat_metadata(chat);
            let resp_s = std::str::from_utf8(response).unwrap_or_default();
            let disp_s = std::str::from_utf8(display).unwrap_or_default();
            let Some(name) = ag_model_name(resp_s, disp_s) else {
                continue;
            };
            let (model_enum, id_bytes) = pb_read_usage_header(usage);
            if !id_bytes.is_empty() {
                if let Ok(id_s) = std::str::from_utf8(id_bytes) {
                    models.insert(id_s.to_owned(), name.clone());
                }
            }
            if let Some(num) = model_enum {
                by_enum.entry(num).or_insert(name);
            }
        }
    }

    let mut entries = Vec::new();
    for row in steps {
        let Some(Some(metadata)) = row.first() else {
            continue;
        };
        let (created_at, usage) = pb_read_step_metadata(metadata);
        if usage.is_empty() {
            continue;
        }
        let Some(unix_u64) = pb_read_varint(created_at, 1) else {
            continue;
        };
        let Ok(unix_secs) = i64::try_from(unix_u64) else {
            continue;
        };
        let (model_enum, input, output, cache_write, cache_read, id_bytes) =
            pb_read_usage_stats(usage);
        if id_bytes.is_empty() {
            continue;
        }
        let Ok(id_str) = std::str::from_utf8(id_bytes) else {
            continue;
        };
        let name = models
            .get(id_str)
            .or_else(|| model_enum.and_then(|num| by_enum.get(&num)));
        let entry = TokenEntry {
            key: format!("ag:{id_str}"),
            time_secs: unix_secs,
            model: name.map(|n| n.model.clone()).unwrap_or_default(),
            price_model: name.and_then(|n| n.price.clone()),
            input: input.min(1_000_000_000_000_000),
            cache_read: cache_read.min(1_000_000_000_000_000),
            cache_write: cache_write.min(1_000_000_000_000_000),
            cache_write_hour: 0,
            output: output.min(1_000_000_000_000_000),
            reported_cost_usd: None,
        };
        if entry.total() > 0 && unix_secs >= cutoff_secs {
            entries.push(entry);
        }
    }

    AgCacheEntry {
        modified,
        total_len,
        cutoff_secs,
        entries,
        complete: true,
    }
}

fn ag_model_name(response: &str, display: &str) -> Option<AgModelName> {
    let display = display.trim();
    let response = response.trim();
    if display.is_empty() {
        return (!response.is_empty()).then(|| AgModelName {
            model: response.to_owned(),
            price: None,
        });
    }
    let mut price = (!response.is_empty() && response != display).then(|| response.to_owned());
    if let Some(open_pos) = display.find('(') {
        if display.ends_with(')') {
            let outer = display[..open_pos].trim();
            let inner = display[open_pos + 1..display.len() - 1].trim();
            if !outer.is_empty()
                && !inner.is_empty()
                && !outer.contains(['(', ')'])
                && !inner.contains(['(', ')'])
            {
                let slug = |s: &str| -> String {
                    s.split_whitespace()
                        .collect::<Vec<_>>()
                        .join("-")
                        .to_ascii_lowercase()
                };
                let is_placeholder_resp = response.is_empty()
                    || response.starts_with("MODEL_PLACEHOLDER")
                    || response.contains("orchestrator")
                    || response.contains("worker");
                if outer.len() >= 7 && outer[..7].eq_ignore_ascii_case("Gemini ") {
                    price = Some(slug(outer));
                } else if inner.len() >= 7 && inner[..7].eq_ignore_ascii_case("Gemini ") {
                    price = Some(slug(inner));
                } else if is_placeholder_resp
                    && (outer.to_ascii_lowercase().starts_with("claude ")
                        || outer.to_ascii_lowercase().starts_with("gpt")
                        || outer.to_ascii_lowercase().starts_with("o3")
                        || outer.to_ascii_lowercase().starts_with("o4"))
                {
                    price = Some(slug(outer));
                } else if !outer.chars().any(|c| c.is_ascii_digit())
                    && inner.bytes().all(|b| b.is_ascii_alphabetic())
                {
                    price = Some(inner.to_ascii_lowercase());
                }
            }
        }
    }
    Some(AgModelName {
        model: display.to_owned(),
        price,
    })
}

fn pb_try_varint(data: &[u8], i: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while shift < 64 && *i < data.len() {
        let b = data[*i];
        *i += 1;
        if shift == 63 && b > 1 {
            return None;
        }
        value |= u64::from(b & 0x7F) << shift;
        if b < 0x80 {
            return Some(value);
        }
        shift += 7;
    }
    None
}

fn pb_next_field<'a>(data: &'a [u8], i: &mut usize) -> Option<(u32, u8, u64, &'a [u8])> {
    if *i >= data.len() {
        return None;
    }
    let key = pb_try_varint(data, i)?;
    let number = (key >> 3) as u32;
    let wire = (key & 7) as u8;
    match wire {
        0 => {
            let val = pb_try_varint(data, i)?;
            Some((number, wire, val, &[]))
        }
        1 => {
            if data.len().saturating_sub(*i) < 8 {
                return None;
            }
            *i += 8;
            Some((number, wire, 0, &[]))
        }
        2 => {
            let size = pb_try_varint(data, i)?;
            let size_usize = usize::try_from(size).ok()?;
            if size_usize > data.len().saturating_sub(*i) {
                return None;
            }
            let slice = &data[*i..*i + size_usize];
            *i += size_usize;
            Some((number, wire, 0, slice))
        }
        5 => {
            if data.len().saturating_sub(*i) < 4 {
                return None;
            }
            *i += 4;
            Some((number, wire, 0, &[]))
        }
        _ => None,
    }
}

fn pb_read_bytes<'a>(data: &'a [u8], target: u32) -> Option<&'a [u8]> {
    let mut i = 0;
    while let Some((num, wire, _, slice)) = pb_next_field(data, &mut i) {
        if num == target && wire == 2 {
            return Some(slice);
        }
    }
    None
}

fn pb_read_varint(data: &[u8], target: u32) -> Option<u64> {
    let mut i = 0;
    while let Some((num, wire, val, _)) = pb_next_field(data, &mut i) {
        if num == target && wire == 0 {
            return Some(val);
        }
    }
    None
}

fn pb_read_chat_metadata<'a>(chat: &'a [u8]) -> (&'a [u8], &'a [u8], &'a [u8]) {
    let (mut usage, mut response, mut display): (&[u8], &[u8], &[u8]) = (&[], &[], &[]);
    let (mut has_u, mut has_r, mut has_d) = (false, false, false);
    let mut i = 0;
    while let Some((num, wire, _, slice)) = pb_next_field(chat, &mut i) {
        if wire != 2 {
            continue;
        }
        if num == 4 && !has_u {
            usage = slice;
            has_u = true;
        } else if num == 19 && !has_r {
            response = slice;
            has_r = true;
        } else if num == 21 && !has_d {
            display = slice;
            has_d = true;
        }
        if has_u && has_r && has_d {
            break;
        }
    }
    (usage, response, display)
}

fn pb_read_step_metadata<'a>(metadata: &'a [u8]) -> (&'a [u8], &'a [u8]) {
    let (mut created_at, mut usage): (&[u8], &[u8]) = (&[], &[]);
    let (mut has_c, mut has_u) = (false, false);
    let mut i = 0;
    while let Some((num, wire, _, slice)) = pb_next_field(metadata, &mut i) {
        if wire != 2 {
            continue;
        }
        if num == 1 && !has_c {
            created_at = slice;
            has_c = true;
        } else if num == 9 && !has_u {
            usage = slice;
            has_u = true;
        }
        if has_c && has_u {
            break;
        }
    }
    (created_at, usage)
}

fn pb_read_usage_header<'a>(usage: &'a [u8]) -> (Option<u64>, &'a [u8]) {
    let mut model_enum = None;
    let mut id: &[u8] = &[];
    let mut has_id = false;
    let mut i = 0;
    while let Some((num, wire, val, slice)) = pb_next_field(usage, &mut i) {
        if num == 1 && wire == 0 && model_enum.is_none() {
            model_enum = Some(val);
        } else if num == 7 && wire == 2 && !has_id {
            id = slice;
            has_id = true;
        }
        if model_enum.is_some() && has_id {
            break;
        }
    }
    (model_enum, id)
}

fn pb_read_usage_stats<'a>(usage: &'a [u8]) -> (Option<u64>, u64, u64, u64, u64, &'a [u8]) {
    let mut model_enum = None;
    let (mut inp, mut out, mut cw, mut cr) = (0u64, 0u64, 0u64, 0u64);
    let (mut has_in, mut has_out, mut has_cw, mut has_cr, mut has_id) =
        (false, false, false, false, false);
    let mut id: &[u8] = &[];
    let mut i = 0;
    while let Some((num, wire, val, slice)) = pb_next_field(usage, &mut i) {
        if wire == 0 {
            match num {
                1 if model_enum.is_none() => model_enum = Some(val),
                2 if !has_in => {
                    inp = val;
                    has_in = true;
                }
                3 if !has_out => {
                    out = val;
                    has_out = true;
                }
                4 if !has_cw => {
                    cw = val;
                    has_cw = true;
                }
                5 if !has_cr => {
                    cr = val;
                    has_cr = true;
                }
                _ => {}
            }
        } else if wire == 2 && num == 7 && !has_id {
            id = slice;
            has_id = true;
        }
    }
    (model_enum, inp, out, cw, cr, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarize_buckets_today_and_7d_usage_with_model_breakdown() {
        let pricing = PricingTable::new();
        let today = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap();
        let today_10am = local_midnight_epoch(today) + 10 * 3600;
        let yesterday = local_midnight_epoch(today - Duration::days(1)) + 9 * 3600;
        let entries = vec![
            TokenEntry {
                key: "a1".into(),
                time_secs: today_10am,
                model: "claude-sonnet-4-6".into(),
                price_model: None,
                input: 100_000,
                cache_read: 0,
                cache_write: 0,
                cache_write_hour: 0,
                output: 10_000,
                reported_cost_usd: None,
            },
            TokenEntry {
                key: "a2".into(),
                time_secs: yesterday,
                model: "gpt-5-codex".into(),
                price_model: None,
                input: 200_000,
                cache_read: 0,
                cache_write: 0,
                cache_write_hour: 0,
                output: 20_000,
                reported_cost_usd: None,
            },
        ];
        let sum = build_summary(true, "test".into(), &entries, &pricing, today, today_10am + 60);
        assert_eq!(sum.today_tokens, 110_000);
        assert_eq!(sum.week_tokens, 330_000);
        assert!(sum.today_cost.amount_usd > 0.44);
        assert!(sum.week_cost.amount_usd > sum.today_cost.amount_usd);
        assert_eq!(sum.daily_7d.len(), 7);
        assert_eq!(sum.models_week.len(), 2);
        assert_eq!(sum.models_week[0].model, "gpt-5-codex");
    }

    fn pb_encode_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn pb_field_varint(out: &mut Vec<u8>, num: u32, v: u64) {
        pb_encode_varint(out, u64::from(num) << 3);
        pb_encode_varint(out, v);
    }

    fn pb_field_bytes(out: &mut Vec<u8>, num: u32, data: &[u8]) {
        pb_encode_varint(out, (u64::from(num) << 3) | 2);
        pb_encode_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    #[test]
    fn antigravity_protobuf_parser_decodes_steps_and_orchestrator_names() {
        let mut usage_hdr = Vec::new();
        pb_field_varint(&mut usage_hdr, 1, 42);
        pb_field_bytes(&mut usage_hdr, 7, b"msg-1");

        let mut chat_meta = Vec::new();
        pb_field_bytes(&mut chat_meta, 4, &usage_hdr);
        pb_field_bytes(&mut chat_meta, 19, b"gemini-pro-orchestrator");
        pb_field_bytes(&mut chat_meta, 21, b"Gemini 3.1 Pro (Orchestrator)");

        let mut gen_data = Vec::new();
        pb_field_bytes(&mut gen_data, 1, &chat_meta);

        let chat_parsed = pb_read_bytes(&gen_data, 1).unwrap();
        let (u, r, d) = pb_read_chat_metadata(chat_parsed);
        assert_eq!(pb_read_usage_header(u), (Some(42), b"msg-1".as_slice()));
        let resolved = ag_model_name(
            std::str::from_utf8(r).unwrap(),
            std::str::from_utf8(d).unwrap(),
        )
        .unwrap();
        assert_eq!(resolved.model, "Gemini 3.1 Pro (Orchestrator)");
        assert_eq!(resolved.price.as_deref(), Some("gemini-3.1-pro"));

        let orch_carbon = ag_model_name("worker", "Orchestrator (Carbon)").unwrap();
        assert_eq!(orch_carbon.model, "Orchestrator (Carbon)");
        assert_eq!(orch_carbon.price.as_deref(), Some("carbon"));

        let mut ts = Vec::new();
        pb_field_varint(&mut ts, 1, 1_797_210_000);
        let mut usage_stats = Vec::new();
        pb_field_varint(&mut usage_stats, 1, 42);
        pb_field_varint(&mut usage_stats, 2, 1200);
        pb_field_varint(&mut usage_stats, 3, 450);
        pb_field_varint(&mut usage_stats, 4, 80);
        pb_field_varint(&mut usage_stats, 5, 5000);
        pb_field_bytes(&mut usage_stats, 7, b"msg-1");

        let mut step_meta = Vec::new();
        pb_field_bytes(&mut step_meta, 1, &ts);
        pb_field_bytes(&mut step_meta, 9, &usage_stats);

        let (c, us) = pb_read_step_metadata(&step_meta);
        assert_eq!(pb_read_varint(c, 1), Some(1_797_210_000));
        let (me, inp, out, cw, cr, id) = pb_read_usage_stats(us);
        assert_eq!((me, inp, out, cw, cr, id), (Some(42), 1200, 450, 80, 5000, b"msg-1".as_slice()));

        // Verify live user Antigravity DB if present without failing clean CI environments
        let ag_dir = user_home().map(|h| h.join(".gemini").join("antigravity").join("conversations"));
        if let Some(dir) = ag_dir.filter(|p| p.is_dir()) {
            let now = crate::quota_brim::metrics::now_epoch_secs();
            let (avail, note, list) = scan_antigravity_in_folders(&[dir], now - 7 * 86_400, false);
            assert!(avail, "note={note}");
            assert!(!list.is_empty(), "expected local Antigravity conversation entries, note={note}");
        }
    }
}
