//! BrimDeck 本机桌面版与 CLI AI 额度读取器：
//! - Claude (`Claude Code` + `Claude Desktop` DPAPI `oauth:tokenCacheV2` + 多组织合并 + 本地 `plan-usage-history.json`)
//! - Codex (`~/.codex/auth.json`)
//! - Antigravity (`iphlpapi::GetExtendedTcpTable` + `hub_*.json` RPC + 可选 `agy.exe -p /usage`)
//! - Cursor (`state.vscdb` SQLite + `cursor-safe-storage:v1:` DPAPI 解密)
//! - Grok Bot (`sand-secrets.json` DPAPI + 本地 `weekly-usage.cache`)
//! - ZCode (`v2/credentials.json` `enc:v1:`/`enc:v2:` AES-256-GCM + Credential Manager + Coding/MCP/Start)
//! - DeepSeek Harness (`Dsh`, `.credentials.yaml` + DeepSeek Platform 摘要 / API Key 回退)
//! - TRAE / TRAE CN (`storage.json` + `byteCrypto` AES-128-CBC)
//! - Qoder / Qoder CN (`auth.v1.dat` + `~/.qoder/.auth/user`)
//! - QwenWork / 千问办公 (`auth-v2.dat` + `account-context` / `wallets`)

use crate::crypto_win::{
    decrypt_aes_256_gcm, decrypt_aes_cbc_pkcs7, decrypt_chromium_utf8, read_generic_credential,
};
use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{MetricKind, ProviderResult, UsageMetric, now_epoch_secs, parse_datetime_secs};
use crate::quota_brim::providers::cloud::parse_kimi_platform_balance;
use crate::quota_brim::providers::{
    FetchOutcome, http_agent, num_f64, parse_json_loose, send_json_get,
    send_json_post,
};
use crate::quota_brim::script::{SCRIPT_GLM_CHINA, SCRIPT_GLM_GLOBAL, ScriptInput, run_script};
use crate::quota_brim::vault::{
    BrimEntry, EntrySecrets, appdata_roaming, claude_home, codex_home, dsh_candidate_dirs,
    dsh_home, user_home, zcode_home,
};
use crate::winsqlite::SqliteDb;
use base64::Engine as _;
use ring::digest;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

// ============================================================================
// Claude (Code + Desktop multi-org + local-only fallback)
// ============================================================================

#[derive(Clone)]
struct ClaudeCred {
    token: String,
    plan: String,
    source_name: String,
    account: String,
    org: String,
}

pub fn fetch_claude(entry: &BrimEntry) -> FetchOutcome {
    if !entry.quota_online {
        return fetch_claude_local_only();
    }
    let creds = discover_claude_credentials();
    if creds.is_empty() {
        return FetchOutcome::err("请先在 Claude Code 或 Claude 桌面版中登录");
    }

    let agent = http_agent();
    let mut seen_keys = HashSet::new();
    let mut org_results: Vec<(String, Vec<UsageMetric>, String, String)> = Vec::new();
    let mut last_err: Option<String> = None;

    for cred in creds {
        let key = if cred.org.is_empty() {
            format!("acct:{}", cred.account)
        } else {
            cred.org.clone()
        };
        if !seen_keys.insert(key) {
            continue;
        }
        let auth = format!("Bearer {}", cred.token);
        let (status, body, retry) = match send_json_get(
            &agent,
            "https://api.anthropic.com/api/oauth/usage",
            &[
                ("Authorization", &auth),
                ("anthropic-beta", "oauth-2025-04-20"),
                ("User-Agent", "BrimDeck/1.0"),
            ],
        ) {
            Ok(ok) => ok,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        };
        if matches!(status, 401 | 403) {
            last_err = Some("Claude 登录已过期或无权访问，请重新登录".into());
            continue;
        }
        if status == 429 {
            let mut out = FetchOutcome::err("Claude 请求频繁，稍后自动重试");
            out.retry_after_secs = retry;
            return out;
        }
        if !(200..300).contains(&status) {
            last_err = Some(format!("HTTP {status}"));
            continue;
        }
        let Some(root) = parse_json_loose(&body) else {
            last_err = Some("Claude 返回内容无法解析".into());
            continue;
        };
        let quotas = parse_claude_usage(&root);
        if quotas.is_empty() {
            continue;
        }
        let mut plan = cred.plan.clone();
        let mut org_name = String::new();
        if let Ok((200, pbody, _)) = send_json_get(
            &agent,
            "https://api.anthropic.com/api/oauth/profile",
            &[("Authorization", &auth), ("User-Agent", "BrimDeck/1.0")],
        ) {
            if let Some(pjson) = parse_json_loose(&pbody) {
                let (p, n) = parse_claude_org_profile(&pjson);
                if !p.is_empty() {
                    plan = p;
                }
                if !n.is_empty() {
                    org_name = n;
                }
            }
        }
        org_results.push((org_name, quotas, plan, cred.source_name));
    }

    if org_results.is_empty() {
        // 如果在线均失败，尝试读取桌面版本地缓存记录。
        let local_res = fetch_claude_local_only();
        if local_res.result.is_ok() {
            return local_res;
        }
        return FetchOutcome::err(last_err.unwrap_or_else(|| "暂时无法读取 Claude 配额".into()));
    }

    if org_results.len() == 1 {
        let (_, metrics, plan, src) = org_results.remove(0);
        return FetchOutcome::ok(ProviderResult {
            metrics,
            plan,
            scope: "account".into(),
            details: BTreeMap::new(),
            warnings: Vec::new(),
            memory: None,
            source: src,
        });
    }

    let mut merged_metrics = Vec::new();
    let mut plans = Vec::new();
    for (idx, (org_name, mut metrics, plan, _)) in org_results.into_iter().enumerate() {
        let prefix = if !org_name.is_empty() {
            org_name
        } else if !plan.is_empty() {
            plan.clone()
        } else {
            format!("组织 {}", idx + 1)
        };
        if !plan.is_empty() && !plans.contains(&plan) {
            plans.push(plan);
        }
        for m in &mut metrics {
            m.id = format!("org{idx}:{}", m.id);
            m.label = format!("{prefix} · {}", m.label);
        }
        merged_metrics.extend(metrics);
    }

    FetchOutcome::ok(ProviderResult {
        metrics: merged_metrics,
        plan: plans.join(" / "),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "Claude 多组织".into(),
    })
}

fn fetch_claude_local_only() -> FetchOutcome {
    for prof in claude_desktop_profiles() {
        let hist_path = prof.join("plan-usage-history.json");
        let Ok(raw) = std::fs::read_to_string(&hist_path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let mut latest: Option<(i64, f64, f64)> = None;
        for sample in v["samples"].as_array().into_iter().flatten() {
            let Some(t) = parse_datetime_secs(&sample["t"]) else {
                continue;
            };
            let Some(fh) = num_f64(&sample["u"]["fh"]) else {
                continue;
            };
            let Some(sd) = num_f64(&sample["u"]["sd"]) else {
                continue;
            };
            if latest.is_none_or(|(pt, _, _)| t > pt) {
                latest = Some((t, fh.clamp(0.0, 100.0), sd.clamp(0.0, 100.0)));
            }
        }
        if let Some((_, fh, sd)) = latest {
            let mut m5 = UsageMetric::percent("5h", "5 小时额度", fh);
            m5.window = Some(300);
            let mut m7 = UsageMetric::percent("7d", "每周额度", sd);
            m7.window = Some(10080);
            return FetchOutcome::ok(ProviderResult {
                metrics: vec![m5, m7],
                plan: String::new(),
                scope: "local".into(),
                details: BTreeMap::new(),
                warnings: Vec::new(),
                memory: None,
                source: "Claude 桌面版 · 本地记录".into(),
            })
            .with_flags(true, false);
        }
    }
    FetchOutcome::err("Claude 桌面版尚未在本机记录额度")
}

fn claude_desktop_profiles() -> Vec<PathBuf> {
    let Some(roaming) = appdata_roaming() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let direct = roaming.join("Claude");
    if direct.is_dir() {
        out.push(direct);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let packages = PathBuf::from(local).join("Packages");
        if let Ok(entries) = std::fs::read_dir(packages) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("Claude_") {
                    let p = e.path().join("LocalCache").join("Roaming").join("Claude");
                    if p.is_dir() {
                        out.push(p);
                    }
                }
            }
        }
    }
    out
}

fn discover_claude_credentials() -> Vec<ClaudeCred> {
    let mut list = Vec::new();
    // 1. Claude Code CLI
    if let Some(ch) = claude_home() {
        let mut local_plan = String::new();
        let mut acct_uuid = String::new();
        let mut org_uuid = String::new();
        let profile_path = {
            let c1 = ch.join(".claude.json");
            if c1.is_file() {
                c1
            } else {
                user_home()
                    .map(|h| h.join(".claude.json"))
                    .unwrap_or(c1)
            }
        };
        if let Ok(raw) = std::fs::read_to_string(&profile_path) {
            if let Ok(pv) = serde_json::from_str::<serde_json::Value>(&raw) {
                let acc = &pv["oauthAccount"];
                acct_uuid = acc["accountUuid"].as_str().unwrap_or_default().to_owned();
                org_uuid = acc["organizationUuid"].as_str().unwrap_or_default().to_owned();
                local_plan = claude_tier_name(
                    acc["userRateLimitTier"]
                        .as_str()
                        .or_else(|| acc["organizationRateLimitTier"].as_str())
                        .unwrap_or_default(),
                    acc["organizationType"].as_str().unwrap_or_default(),
                );
            }
        }

        let cred_path = ch.join(".credentials.json");
        if let Ok(raw) = std::fs::read_to_string(&cred_path) {
            if let Ok(cv) = serde_json::from_str::<serde_json::Value>(&raw) {
                let oa = &cv["claudeAiOauth"];
                let tok = oa["accessToken"].as_str().unwrap_or_default().trim();
                let exp = parse_datetime_secs(&oa["expiresAt"]);
                if !tok.is_empty() && exp.is_none_or(|e| e > now_epoch_secs()) {
                    let tier_plan = claude_tier_name(
                        oa["rateLimitTier"].as_str().unwrap_or_default(),
                        oa["subscriptionType"].as_str().unwrap_or_default(),
                    );
                    let plan = if !local_plan.is_empty() {
                        local_plan
                    } else {
                        tier_plan
                    };
                    list.push(ClaudeCred {
                        token: tok.to_owned(),
                        plan,
                        source_name: "Claude Code · 账户配额".into(),
                        account: acct_uuid,
                        org: org_uuid,
                    });
                }
            }
        }
    }

    // 2. Claude Desktop (Chromium os_crypt in config.json)
    let now_ms = now_epoch_secs() * 1000;
    for prof in claude_desktop_profiles() {
        let cfg_path = prof.join("config.json");
        let local_state = prof.join("Local State");
        let Ok(raw) = std::fs::read_to_string(&cfg_path) else {
            continue;
        };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let enc_b64 = root
            .get("oauth:tokenCacheV2")
            .and_then(|v| v.as_str())
            .or_else(|| root.get("oauth:tokenCache").and_then(|v| v.as_str()))
            .unwrap_or_default();
        if enc_b64.is_empty() {
            continue;
        }
        let Ok(enc_bytes) = base64::engine::general_purpose::STANDARD.decode(enc_b64.trim()) else {
            continue;
        };
        let Ok(plain) = decrypt_chromium_utf8(&local_state, &enc_bytes) else {
            continue;
        };
        let Ok(cache) = serde_json::from_str::<serde_json::Value>(&plain) else {
            continue;
        };
        let last_acct = root["lastKnownAccountUuid"].as_str().unwrap_or_default();
        if let Some(obj) = cache.as_object() {
            for (k, v) in obj {
                if k.starts_with("acct:")
                    && !last_acct.is_empty()
                    && !k.starts_with(&format!("acct:{last_acct}|"))
                {
                    continue;
                }
                let Some(idx) = k.find(":https://api.anthropic.com:") else {
                    continue;
                };
                let scopes = &k[idx + ":https://api.anthropic.com:".len()..];
                if !scopes.split_whitespace().any(|s| s == "user:profile") {
                    continue;
                }
                let tok = v["token"].as_str().unwrap_or_default().trim();
                let exp = num_f64(&v["expiresAt"]).unwrap_or(0.0);
                if tok.is_empty() || exp <= now_ms as f64 {
                    continue;
                }
                let owner = &k[..idx];
                let org = owner.rsplit(':').next().unwrap_or_default().to_owned();
                let plan = claude_tier_name(
                    v["rateLimitTier"].as_str().unwrap_or_default(),
                    v["subscriptionType"].as_str().unwrap_or_default(),
                );
                list.push(ClaudeCred {
                    token: tok.to_owned(),
                    plan,
                    source_name: "Claude 桌面版 · 账户配额".into(),
                    account: last_acct.to_owned(),
                    org,
                });
            }
        }
    }
    list
}

fn claude_tier_name(tier: &str, sub: &str) -> String {
    let lower_tier = tier.to_ascii_lowercase();
    let lower_sub = sub.to_ascii_lowercase();
    if lower_sub.contains("enterprise") || lower_tier.contains("enterprise") {
        return "Enterprise".into();
    }
    if lower_sub.contains("team") || lower_tier.contains("team") {
        return "Team".into();
    }
    if lower_tier.contains("max_20x") || lower_tier.contains("ultra") {
        return "Ultra".into();
    }
    if lower_tier.contains("max_5x") || lower_tier.contains("claude_max") || lower_sub == "max" {
        return "Max".into();
    }
    if lower_tier.contains("pro") || lower_sub == "pro" {
        return "Pro".into();
    }
    sub.trim().to_owned()
}

fn parse_claude_org_profile(root: &serde_json::Value) -> (String, String) {
    let org = &root["organization"];
    let display = org["plan_display_name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let tier = org["rate_limit_tier"].as_str().unwrap_or_default();
    let typ = org["organization_type"].as_str().unwrap_or_default();
    let plan = if !display.is_empty() {
        display
    } else {
        claude_tier_name(tier, typ)
    };
    let name = org["name"].as_str().unwrap_or_default().trim().to_owned();
    (plan, name)
}

pub fn parse_claude_usage(root: &serde_json::Value) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    let mut push_pct = |id: &str, label: &str, pct: Option<f64>, reset: Option<i64>, win: Option<u32>| {
        let Some(p) = pct.filter(|&v| v >= 0.0) else {
            return;
        };
        if metrics.iter().any(|m: &UsageMetric| m.label == label) {
            return;
        }
        let mut m = UsageMetric::percent(id, label, p);
        m.reset_at = reset;
        m.window = win;
        metrics.push(m);
    };

    for (key, label, win) in [("five_hour", "5 小时额度", Some(300u32)), ("seven_day", "每周额度", Some(10080u32))]
    {
        let obj = &root[key];
        push_pct(
            key,
            label,
            num_f64(&obj["utilization"]),
            parse_datetime_secs(&obj["resets_at"]),
            win,
        );
    }
    if let Some(arr) = root["limits"].as_array() {
        for (i, limit) in arr.iter().enumerate() {
            let kind = limit["kind"].as_str().unwrap_or_default();
            let pct = num_f64(&limit["percent"]);
            let reset = parse_datetime_secs(&limit["resets_at"]);
            match kind {
                "session" => push_pct("session", "5 小时额度", pct, reset, Some(300)),
                "weekly_all" => push_pct("weekly_all", "每周额度", pct, reset, Some(10080)),
                _ => {
                    let model = limit["scope"]["model"]["display_name"]
                        .as_str()
                        .unwrap_or_default()
                        .trim();
                    let label = if !model.is_empty() {
                        format!("{model} · 每周")
                    } else {
                        continue;
                    };
                    push_pct(&format!("limit:{i}"), &label, pct, reset, Some(10080));
                }
            }
        }
    }
    for (k, v) in root.as_object().into_iter().flatten() {
        if let Some(model_raw) = k.strip_prefix("seven_day_") {
            let name = match model_raw {
                "sonnet" => "Sonnet · 每周".to_owned(),
                "opus" => "Opus · 每周".to_owned(),
                "haiku" => "Haiku · 每周".to_owned(),
                other => format!("{other} · 每周"),
            };
            push_pct(
                k,
                &name,
                num_f64(&v["utilization"]),
                parse_datetime_secs(&v["resets_at"]),
                Some(10080),
            );
        }
    }
    if root["extra_usage"]["is_enabled"].as_bool() == Some(true) {
        let eu = &root["extra_usage"];
        if let Some(pct) = num_f64(&eu["utilization"]) {
            push_pct(
                "extra_usage",
                "超额额度",
                Some(pct),
                parse_datetime_secs(&eu["resets_at"]),
                Some(43200),
            );
        } else if let Some(used_c) = num_f64(&eu["used_credits"]) {
            let lim = num_f64(&eu["monthly_limit"]).filter(|&l| l > 0.0);
            let mut m = UsageMetric::spend("extra_usage", "超额花费", used_c / 100.0, lim.map(|l| l / 100.0), "USD");
            m.reset_at = parse_datetime_secs(&eu["resets_at"]);
            metrics.push(m);
        }
    }
    metrics
}

// ============================================================================
// Codex
// ============================================================================

pub fn fetch_codex() -> FetchOutcome {
    let Some(home) = codex_home() else {
        return fetch_codex_local_fallback("请先登录 Codex".into());
    };
    let auth_path = home.join("auth.json");
    let Ok(raw) = std::fs::read_to_string(&auth_path) else {
        return fetch_codex_local_fallback("请先登录 Codex".into());
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return fetch_codex_local_fallback("Codex auth.json 无法解析".into());
    };
    let token = v["tokens"]["access_token"].as_str().unwrap_or_default().trim();
    if token.is_empty() {
        return fetch_codex_local_fallback("请先登录 Codex".into());
    }
    let account_id = v["tokens"]["account_id"].as_str().unwrap_or_default().trim();
    let agent = http_agent();
    let auth = format!("Bearer {token}");
    let mut headers = vec![("Authorization", auth.as_str())];
    if !account_id.is_empty() {
        headers.push(("ChatGPT-Account-Id", account_id));
    }
    let (status, body, retry) =
        match send_json_get(&agent, "https://chatgpt.com/backend-api/wham/usage", &headers) {
            Ok(ok) => ok,
            Err(e) => return fetch_codex_local_fallback(e),
        };
    if matches!(status, 401 | 403) {
        return fetch_codex_local_fallback("Codex 登录已过期或无权访问，请在 Codex 中重新登录".into());
    }
    if status == 429 {
        let mut out = FetchOutcome::err("Codex 请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return fetch_codex_local_fallback(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("Codex 返回内容无法识别");
    };
    let metrics = parse_codex_usage(&root, now_epoch_secs());
    if metrics.is_empty() {
        return fetch_codex_local_fallback("Codex 未返回有效额度".into());
    }
    let plan = root["plan_type"].as_str().unwrap_or_default().trim().to_owned();
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "Codex 账户".into(),
    })
}

fn fetch_codex_local_fallback(online_err: String) -> FetchOutcome {
    let Some(home) = codex_home() else {
        return FetchOutcome::err(online_err);
    };
    let mut newest_file: Option<(std::time::SystemTime, PathBuf)> = None;
    for sub in ["sessions", "archived_sessions"] {
        let dir = home.join(sub);
        collect_recent_jsonl(&dir, &mut newest_file);
    }
    let Some((_, path)) = newest_file else {
        return FetchOutcome::err(online_err);
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return FetchOutcome::err(online_err);
    };
    let mut best: Option<(i64, serde_json::Value)> = None;
    for line in raw.lines().rev() {
        if !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let limits = &obj["payload"]["rate_limits"];
        if limits.is_object() {
            let lid = limits["limit_id"].as_str().unwrap_or("");
            if lid.is_empty() || lid == "codex" {
                let ts = parse_datetime_secs(&obj["timestamp"]).unwrap_or_else(now_epoch_secs);
                best = Some((ts, limits.clone()));
                break;
            }
        }
    }
    let Some((ts, limits)) = best else {
        return FetchOutcome::err(online_err);
    };
    let metrics = parse_codex_usage(&serde_json::json!({ "rate_limit": limits }), ts);
    if metrics.is_empty() {
        return FetchOutcome::err(online_err);
    }
    let plan = limits["plan_type"].as_str().unwrap_or_default().trim().to_owned();
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "local".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "Codex · 本地会话配额".into(),
    })
    .with_flags(true, false)
}

fn collect_recent_jsonl(dir: &Path, best: &mut Option<(std::time::SystemTime, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else {
            continue;
        };
        let p = e.path();
        if ft.is_dir() && !ft.is_symlink() {
            collect_recent_jsonl(&p, best);
        } else if ft.is_file() && p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
            if let Ok(mtime) = e.metadata().and_then(|m| m.modified()) {
                if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                    *best = Some((mtime, p));
                }
            }
        }
    }
}

pub fn parse_codex_usage(root: &serde_json::Value, now_secs: i64) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    let limits = &root["rate_limit"];
    for field in ["primary_window", "secondary_window"] {
        let w = &limits[field];
        let Some(used) = num_f64(&w["used_percent"]) else {
            continue;
        };
        let mins = num_f64(&w["limit_window_seconds"]).map(|s| (s / 60.0).round() as u32);
        let reset = parse_datetime_secs(&w["reset_at"]).or_else(|| {
            num_f64(&w["reset_after_seconds"])
                .filter(|&a| (0.0..31_536_000.0).contains(&a))
                .map(|a| now_secs + a as i64)
        });
        let label = match mins {
            Some(300) => "5 小时额度".to_owned(),
            Some(10080) => "每周额度".to_owned(),
            Some(m) if m > 0 => format!("{m} 分钟额度"),
            _ => if field.starts_with("primary") {
                "主要额度".to_owned()
            } else {
                "次要额度".to_owned()
            },
        };
        let mut m = UsageMetric::percent(field, label, used.clamp(0.0, 100.0));
        m.window = mins;
        m.reset_at = reset;
        metrics.push(m);
    }
    if let Some(credits) = root.get("credits").filter(|c| c.is_object()) {
        if credits["has_credits"].as_bool() == Some(true) {
            if let Some(bal) = num_f64(&credits["balance"]) {
                metrics.push(UsageMetric::balance("credits", "余额点数", bal, None, "USD"));
            }
        }
    }
    metrics
}

// ============================================================================
// Antigravity (Win32 GetExtendedTcpTable + hub_*.json RPC + agy.exe CLI fallback)
// ============================================================================

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct MibTcpRowOwnerPid {
    dwState: u32,
    dwLocalAddr: u32,
    dwLocalPort: u32,
    dwRemoteAddr: u32,
    dwRemotePort: u32,
    dwOwningPid: u32,
}

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct MibTcp6RowOwnerPid {
    ucLocalAddr: [u8; 16],
    dwLocalScopeId: u32,
    dwLocalPort: u32,
    ucRemoteAddr: [u8; 16],
    dwRemoteScopeId: u32,
    dwRemotePort: u32,
    dwState: u32,
    dwOwningPid: u32,
}

#[cfg(windows)]
#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        pTcpTable: *mut u8,
        pdwSize: *mut u32,
        bOrder: i32,
        ulAf: u32,
        TableClass: u32,
        Reserved: u32,
    ) -> u32;
}

#[cfg(windows)]
#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        pszAgentW: *const u16,
        dwAccessType: u32,
        pszProxyW: *const u16,
        pszProxyBypassW: *const u16,
        dwFlags: u32,
    ) -> *mut std::ffi::c_void;
    fn WinHttpConnect(
        hSession: *mut std::ffi::c_void,
        pswzServerName: *const u16,
        nServerPort: u16,
        dwReserved: u32,
    ) -> *mut std::ffi::c_void;
    fn WinHttpOpenRequest(
        hConnect: *mut std::ffi::c_void,
        pwszVerb: *const u16,
        pwszObjectName: *const u16,
        pwszVersion: *const u16,
        pwszReferrer: *const u16,
        ppwszAcceptTypes: *const *const u16,
        dwFlags: u32,
    ) -> *mut std::ffi::c_void;
    fn WinHttpSetTimeouts(
        hInternet: *mut std::ffi::c_void,
        nResolveTimeout: i32,
        nConnectTimeout: i32,
        nSendTimeout: i32,
        nReceiveTimeout: i32,
    ) -> i32;
    fn WinHttpSetOption(
        hInternet: *mut std::ffi::c_void,
        dwOption: u32,
        lpBuffer: *const std::ffi::c_void,
        dwBufferLength: u32,
    ) -> i32;
    fn WinHttpAddRequestHeaders(
        hRequest: *mut std::ffi::c_void,
        lpszHeaders: *const u16,
        dwHeadersLength: u32,
        dwModifiers: u32,
    ) -> i32;
    fn WinHttpSendRequest(
        hRequest: *mut std::ffi::c_void,
        lpszHeaders: *const u16,
        dwHeadersLength: u32,
        lpOptional: *const std::ffi::c_void,
        dwOptionalLength: u32,
        dwTotalLength: u32,
        dwContext: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(
        hRequest: *mut std::ffi::c_void,
        lpReserved: *mut std::ffi::c_void,
    ) -> i32;
    fn WinHttpQueryHeaders(
        hRequest: *mut std::ffi::c_void,
        dwInfoLevel: u32,
        pwszName: *const u16,
        lpBuffer: *mut std::ffi::c_void,
        lpdwBufferLength: *mut u32,
        lpdwIndex: *mut u32,
    ) -> i32;
    fn WinHttpReadData(
        hRequest: *mut std::ffi::c_void,
        lpBuffer: *mut std::ffi::c_void,
        dwNumberOfBytesToRead: u32,
        lpdwNumberOfBytesRead: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(hInternet: *mut std::ffi::c_void) -> i32;
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// BrimDeck `AntigravityClient` 等价实现：仅对 `127.0.0.1` 环回端口放行自签名 HTTPS 证书。
#[cfg(windows)]
fn send_loopback_json_post(
    https: bool,
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<(u16, String), String> {
    const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
    const WINHTTP_FLAG_SECURE: u32 = 0x00800000;
    const WINHTTP_OPTION_SECURITY_FLAGS: u32 = 31;
    const SECURITY_FLAG_IGNORE_ALL_CERT_ERRORS: u32 = 0x00003300;
    const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x20000000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x20000000;

    unsafe {
        let agent = to_wide_z("BrimDeck/1.0");
        let h_session = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if h_session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(h_session, 2000, 2000, 3000, 4000);

        let host = to_wide_z("127.0.0.1");
        let h_connect = WinHttpConnect(h_session, host.as_ptr(), port, 0);
        if h_connect.is_null() {
            WinHttpCloseHandle(h_session);
            return Err("WinHttpConnect failed".into());
        }

        let verb = to_wide_z("POST");
        let obj = to_wide_z(path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { 0 };
        let h_req = WinHttpOpenRequest(
            h_connect,
            verb.as_ptr(),
            obj.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
            return Err("WinHttpOpenRequest failed".into());
        }

        if https {
            let mut sec_flags = SECURITY_FLAG_IGNORE_ALL_CERT_ERRORS;
            let _ = WinHttpSetOption(
                h_req,
                WINHTTP_OPTION_SECURITY_FLAGS,
                (&mut sec_flags as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }

        let mut hdr_block = String::from("Accept: application/json\r\nContent-Type: application/json\r\n");
        for (k, v) in headers {
            hdr_block.push_str(k);
            hdr_block.push_str(": ");
            hdr_block.push_str(v);
            hdr_block.push_str("\r\n");
        }
        let hdr_w = to_wide_z(&hdr_block);
        let _ = WinHttpAddRequestHeaders(
            h_req,
            hdr_w.as_ptr(),
            (hdr_w.len() - 1) as u32,
            WINHTTP_ADDREQ_FLAG_ADD,
        );

        let body_bytes = body.as_bytes();
        let sent = WinHttpSendRequest(
            h_req,
            std::ptr::null(),
            0,
            if body_bytes.is_empty() {
                std::ptr::null()
            } else {
                body_bytes.as_ptr().cast()
            },
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        );
        if sent == 0 || WinHttpReceiveResponse(h_req, std::ptr::null_mut()) == 0 {
            WinHttpCloseHandle(h_req);
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
            return Err("WinHttp request failed".into());
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut status_len,
            std::ptr::null_mut(),
        );

        let mut out = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(
                h_req,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            ) == 0
                || read == 0
            {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
            if out.len() > 2 * 1024 * 1024 {
                break;
            }
        }

        WinHttpCloseHandle(h_req);
        WinHttpCloseHandle(h_connect);
        WinHttpCloseHandle(h_session);
        Ok((status_code as u16, String::from_utf8_lossy(&out).into_owned()))
    }
}

/// 非 Windows：没有 WinHTTP / iphlpapi，环回探测直接返回不可用。
#[cfg(not(windows))]
fn send_loopback_json_post(
    _https: bool,
    _port: u16,
    _path: &str,
    _headers: &[(&str, &str)],
    _body: &str,
) -> Result<(u16, String), String> {
    Err("当前平台不支持环回 HTTPS 探测".into())
}

#[cfg(windows)]
fn read_tcp_listeners() -> HashMap<u32, Vec<u16>> {
    let mut map: HashMap<u32, Vec<u16>> = HashMap::new();
    // IPv4 listeners (AF_INET = 2, TCP_TABLE_OWNER_PID_LISTENER = 3)
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, 2, 3, 0);
    }
    if (4..=16 * 1024 * 1024).contains(&size) {
        let mut buf = vec![0u8; size as usize];
        if unsafe { GetExtendedTcpTable(buf.as_mut_ptr(), &mut size, 0, 2, 3, 0) } == 0
            && buf.len() >= 4
        {
            let count = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_sz = std::mem::size_of::<MibTcpRowOwnerPid>();
            if 4 + count * row_sz <= buf.len() {
                for i in 0..count {
                    let ptr = unsafe { buf.as_ptr().add(4 + i * row_sz) as *const MibTcpRowOwnerPid };
                    let row = unsafe { std::ptr::read_unaligned(ptr) };
                    let port = (((row.dwLocalPort & 0xff) << 8) | ((row.dwLocalPort >> 8) & 0xff)) as u16;
                    if port > 0 {
                        let entry = map.entry(row.dwOwningPid).or_default();
                        if !entry.contains(&port) {
                            entry.push(port);
                        }
                    }
                }
            }
        }
    }
    // IPv6 listeners (AF_INET6 = 23, TCP_TABLE_OWNER_PID_LISTENER = 3)
    let mut size6: u32 = 0;
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut size6, 0, 23, 3, 0);
    }
    if (4..=16 * 1024 * 1024).contains(&size6) {
        let mut buf = vec![0u8; size6 as usize];
        if unsafe { GetExtendedTcpTable(buf.as_mut_ptr(), &mut size6, 0, 23, 3, 0) } == 0
            && buf.len() >= 4
        {
            let count = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            let row_sz = std::mem::size_of::<MibTcp6RowOwnerPid>();
            if 4 + count * row_sz <= buf.len() {
                for i in 0..count {
                    let ptr = unsafe { buf.as_ptr().add(4 + i * row_sz) as *const MibTcp6RowOwnerPid };
                    let row = unsafe { std::ptr::read_unaligned(ptr) };
                    let port = (((row.dwLocalPort & 0xff) << 8) | ((row.dwLocalPort >> 8) & 0xff)) as u16;
                    if port > 0 {
                        let entry = map.entry(row.dwOwningPid).or_default();
                        if !entry.contains(&port) {
                            entry.push(port);
                        }
                    }
                }
            }
        }
    }
    map
}

#[cfg(not(windows))]
fn read_tcp_listeners() -> HashMap<u32, Vec<u16>> {
    HashMap::new()
}

fn find_antigravity_process_endpoints(
    listeners: &HashMap<u32, Vec<u16>>,
) -> (Vec<(u16, bool, String, String)>, bool) {
    // 仅当存在 language_server* 进程时再通过 CIM 读取命令行（对齐 BrimDeck FindAntigravityProcesses）。
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "Get-CimInstance Win32_Process -Filter \"Name LIKE '%language_server%'\" | ForEach-Object { \"$($_.ProcessId)|$($_.CommandLine)\" }",
    ])
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x08000000);
    }
    let Ok(output) = cmd.output() else {
        return (Vec::new(), false);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    let mut unreadable = false;
    for line in text.lines() {
        let Some((pid_s, cmdline)) = line.split_once('|') else {
            continue;
        };
        let Ok(pid) = pid_s.trim().parse::<u32>() else {
            continue;
        };
        let cmdline = cmdline.trim();
        if cmdline.is_empty() {
            unreadable = true;
            continue;
        }
        if !cmdline.to_ascii_lowercase().contains("antigravity") {
            continue;
        }
        let token = extract_csrf_token_arg(cmdline);
        if token.is_empty() {
            continue;
        }
        if let Some(ports) = listeners.get(&pid) {
            for &port in ports {
                out.push((port, true, token.clone(), String::new()));
                out.push((port, false, token.clone(), String::new()));
            }
        }
    }
    (out, unreadable)
}

fn extract_csrf_token_arg(cmdline: &str) -> String {
    let key = "--csrf_token";
    let Some(pos) = cmdline.find(key) else {
        return String::new();
    };
    let rest = &cmdline[pos + key.len()..];
    let rest = rest.trim_start_matches(|c: char| c == '=' || c.is_whitespace());
    if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next().unwrap_or_default().to_owned()
    } else {
        rest.split_whitespace().next().unwrap_or_default().to_owned()
    }
}

pub fn fetch_antigravity(entry: &BrimEntry) -> FetchOutcome {
    let mut logs: Vec<String> = Vec::new();
    let listeners = read_tcp_listeners();
    let mut rpc_candidates: Vec<(u16, bool, String, String)> = Vec::new();
    let mut seen_ep: HashSet<(u16, bool)> = HashSet::new();

    // 1. 读取 ~/.gemini/antigravity/daemon/hub_*.json（BrimDeck AntigravityUsage.ReadLanguageServers）
    if let Some(home) = user_home() {
        let daemon = home.join(".gemini").join("antigravity").join("daemon");
        if let Ok(rd) = std::fs::read_dir(&daemon) {
            let mut hub_files: Vec<(std::time::SystemTime, PathBuf)> = rd
                .flatten()
                .filter_map(|item| {
                    let name = item.file_name().to_string_lossy().to_string();
                    if !name.starts_with("hub_") || !name.ends_with(".json") {
                        return None;
                    }
                    let mtime = item
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((mtime, item.path()))
                })
                .collect();
            hub_files.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
            for (_, path) in hub_files.into_iter().take(8) {
                let Ok(raw) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{feff}')) else {
                    continue;
                };
                let pid = v["pid"].as_u64().unwrap_or(0) as u32;
                let token = v["csrfToken"].as_str().unwrap_or_default().trim().to_owned();
                let version = v["lsVersion"].as_str().unwrap_or_default().trim().to_owned();
                if pid == 0 || token.is_empty() {
                    continue;
                }
                let Some(ports) = listeners.get(&pid) else {
                    continue;
                };
                // 对齐 BrimDeck：优先尝试 httpsPort（环回自签名证书），再尝试 httpPort
                if let Some(sp) = v["httpsPort"].as_u64().map(|p| p as u16).filter(|p| *p > 0 && ports.contains(p)) {
                    if seen_ep.insert((sp, true)) {
                        rpc_candidates.push((sp, true, token.clone(), version.clone()));
                    }
                }
                if let Some(hp) = v["httpPort"].as_u64().map(|p| p as u16).filter(|p| *p > 0 && ports.contains(p)) {
                    if seen_ep.insert((hp, false)) {
                        rpc_candidates.push((hp, false, token.clone(), version.clone()));
                    }
                }
            }
        }
    }

    // 2. 若 hub_*.json 未命中活跃端口，扫描运行中的 language_server 进程命令行
    let mut admin_unreadable = false;
    if rpc_candidates.is_empty() {
        let (proc_eps, unreadable) = find_antigravity_process_endpoints(&listeners);
        admin_unreadable = unreadable;
        for ep in proc_eps {
            if seen_ep.insert((ep.0, ep.1)) {
                rpc_candidates.push(ep);
            }
        }
    }

    let had_local_endpoint = !rpc_candidates.is_empty();
    if had_local_endpoint {
        logs.push(format!("发现 {} 个 Antigravity 本地服务端点", rpc_candidates.len()));
    }

    for (port, https, token, _version) in rpc_candidates {
        let headers = [
            ("X-Codeium-Csrf-Token", token.as_str()),
            ("Connect-Protocol-Version", "1"),
        ];
        let mut plan = String::new();
        let mut metrics: Vec<UsageMetric> = Vec::new();

        // 对齐 BrimDeck UsageService.ReadAntigravityAsync：先 GetUserStatus，再 RetrieveUserQuotaSummary 覆盖权威额度
        if let Ok((200, ubody)) = send_loopback_json_post(
            https,
            port,
            "/exa.language_server_pb.LanguageServerService/GetUserStatus",
            &headers,
            "{}",
        ) {
            if let Some(v) = parse_json_loose(&ubody) {
                plan = parse_antigravity_plan(&v);
                metrics = parse_antigravity_rpc(&v);
            }
        }
        if let Ok((200, sbody)) = send_loopback_json_post(
            https,
            port,
            "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary",
            &headers,
            "{}",
        ) {
            if let Some(v) = parse_json_loose(&sbody) {
                let auth = parse_antigravity_rpc(&v);
                if !auth.is_empty() {
                    metrics = auth;
                }
            }
        }

        if !metrics.is_empty() {
            let mut out = FetchOutcome::ok(ProviderResult {
                metrics,
                plan,
                scope: "account".into(),
                details: BTreeMap::new(),
                warnings: Vec::new(),
                memory: None,
                source: "Antigravity 本地服务".into(),
            });
            out.logs = logs;
            return out;
        }
    }

    if had_local_endpoint {
        let mut out = FetchOutcome::err("检测到 Antigravity，但本地用量服务暂不可用");
        out.logs = logs;
        return out;
    }

    if entry.antigravity_cli {
        let mut out = read_antigravity_cli();
        if !logs.is_empty() {
            logs.extend(out.logs);
            out.logs = logs;
        }
        return out;
    }

    if admin_unreadable {
        return FetchOutcome::err(
            "Antigravity 以管理员身份运行，无法读取命令行；请以普通权限启动 Antigravity，或在设置中开启「通过 agy CLI 读取」",
        );
    }

    FetchOutcome::err("未检测到运行中的 Antigravity 应用或 IDE（可在下方开启「通过 agy CLI 读取」回退）")
}

fn looks_like_agy_auth_prompt(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "accounts.google.com",
        "oauth2",
        "not signed in",
        "not logged in",
        "not authenticated",
        "unauthenticated",
        "authentication required",
        "please sign in",
        "please log in",
        "please login",
        "login required",
        "sign in required",
        "open this url",
        "open the following url",
        "visit this url",
        "authorization code",
    ]
    .iter()
    .any(|pat| low.contains(pat))
        || (low.contains("authorize") && low.contains("http"))
}

fn looks_like_agy_network_error(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "dial tcp",
        "no such host",
        "connection refused",
        "connection reset",
        "network is unreachable",
        "i/o timeout",
        "context deadline exceeded",
        "tls handshake timeout",
        "proxyconnect",
        "unable to connect",
        "could not resolve host",
        "etimedout",
        "econnrefused",
        "enotfound",
    ]
    .iter()
    .any(|pat| low.contains(pat))
        || (low.contains("eof") && low.contains("http"))
}

fn locate_agy_cli() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local_p = PathBuf::from(local);
        candidates.push(local_p.join("agy").join("bin").join("agy.exe"));
        candidates.push(local_p.join("Programs").join("antigravity").join("bin").join("agy.exe"));
    }
    if let Some(home) = user_home() {
        candidates.push(home.join(".local").join("bin").join("agy.exe"));
        candidates.push(home.join(".antigravity").join("bin").join("agy.exe"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            candidates.push(dir.join("agy.exe"));
            candidates.push(dir.join("agy.cmd"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn read_antigravity_cli() -> FetchOutcome {
    let Some(exe) = locate_agy_cli() else {
        let mut out = FetchOutcome::err(
            "未检测到 Antigravity 应用或 IDE 的本地服务，且未找到 agy CLI（请先安装 agy 或确认其在 PATH / %LOCALAPPDATA%\\agy\\bin 中）",
        );
        out.logs.push("agy.exe 未找到".into());
        return out;
    };

    let mut logs = vec![format!("调用 CLI: {}", exe.display())];
    let is_cmd = exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));

    let mut cmd = if is_cmd {
        let mut c = std::process::Command::new("cmd.exe");
        c.args(["/C", &exe.to_string_lossy(), "-p", "/usage"]);
        c
    } else {
        let mut c = std::process::Command::new(&exe);
        c.args(["-p", "/usage"]);
        c
    };
    cmd.current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("NoDefaultCurrentDirectoryInExePath", "1");
    if !is_cmd {
        // 对齐 BrimDeck：阻止 agy.exe 调起 rundll32 打开 OAuth 浏览器窗口
        cmd.env("PATH", "");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x08000000);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let mut out = FetchOutcome::err(format!("启动 agy CLI 失败：{e}"));
            out.logs = logs;
            return out;
        }
    };

    // 最多等待 25 秒，避免 OAuth 提示或网络卡死阻塞线程池
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let timed_out = loop {
        match child.try_wait() {
            Ok(Some(_)) => break false,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    break true;
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            Err(_) => break false,
        }
    };

    if timed_out {
        let _ = child.wait();
        let mut out = FetchOutcome::err("Antigravity CLI 响应超时，请稍后重试");
        logs.push("agy -p /usage 超时（>25s）".into());
        out.logs = logs;
        return out;
    }

    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => {
            let mut out = FetchOutcome::err(format!("读取 agy CLI 输出失败：{e}"));
            out.logs = logs;
            return out;
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let code = output.status.code().unwrap_or(-1);
    logs.push(format!("agy 退出码={code}，stdout={}B，stderr={}B", stdout.len(), stderr.len()));

    if output.status.success() {
        let metrics = parse_antigravity_cli(&stdout);
        if !metrics.is_empty() {
            let mut out = FetchOutcome::ok(ProviderResult {
                metrics,
                plan: String::new(),
                scope: "account".into(),
                details: BTreeMap::new(),
                warnings: Vec::new(),
                memory: None,
                source: "Antigravity CLI".into(),
            })
            .with_flags(false, true);
            out.logs = logs;
            return out;
        }
    }

    // 对齐 BrimDeck AntigravityUsage.ClassifyCliOutput & AntigravityCliFailureText
    let msg = if looks_like_agy_network_error(&stderr) || looks_like_agy_network_error(&stdout) {
        "Antigravity CLI 无法连接服务，请检查网络或代理设置"
    } else if looks_like_agy_auth_prompt(&stderr) || looks_like_agy_auth_prompt(&stdout) {
        "Antigravity CLI 需要重新登录，请在终端运行 agy 登录"
    } else {
        "未检测到 Antigravity 应用或 IDE 的本地服务，CLI 也未返回额度。请检查 agy 是否已安装并登录"
    };
    let mut out = FetchOutcome::err(msg);
    out.logs = logs;
    out
}

pub fn parse_antigravity_plan(root: &serde_json::Value) -> String {
    let status = &root["userStatus"];
    let tier = status["userTier"]["name"].as_str().unwrap_or_default().trim();
    if !tier.is_empty() {
        return tier.to_owned();
    }
    status["planStatus"]["planInfo"]["planName"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub fn parse_antigravity_rpc(root: &serde_json::Value) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    let groups = root["response"]["groups"]
        .as_array()
        .or_else(|| root["groups"].as_array());
    if let Some(gs) = groups {
        for g in gs {
            let group_raw = g["displayName"].as_str().unwrap_or_default().trim();
            for (i, b) in g["buckets"].as_array().into_iter().flatten().enumerate() {
                if b["disabled"].as_bool() == Some(true) {
                    continue;
                }
                let Some(rem_frac) = num_f64(&b["remainingFraction"]) else {
                    continue;
                };
                let used_pct = (1.0 - rem_frac.clamp(0.0, 1.0)) * 100.0;
                // 对齐 BrimDeck QuotaParser.AntigravityBucket
                let bucket_id = b["bucketId"].as_str().unwrap_or_default().trim();
                let mut win_str = b["window"]
                    .as_str()
                    .or_else(|| b["windowSize"].as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase();
                if win_str.is_empty() {
                    let id_low = bucket_id.to_ascii_lowercase();
                    if id_low.ends_with("-5h") {
                        win_str = "5h".into();
                    } else if id_low.ends_with("-weekly") {
                        win_str = "weekly".into();
                    }
                }
                let (wlabel, win): (String, Option<u32>) = match win_str.as_str() {
                    "5h" => ("5 小时".into(), Some(300)),
                    "daily" | "1d" => ("每日".into(), Some(1440)),
                    "weekly" | "7d" => ("每周".into(), Some(10080)),
                    s if s.contains("week") || s.contains("7d") => ("每周".into(), Some(10080)),
                    s if s.contains("five") || s.contains("5h") => ("5 小时".into(), Some(300)),
                    s if s.contains("day") || s.contains("daily") => ("每日".into(), Some(1440)),
                    _ => {
                        let dn = b["displayName"].as_str().unwrap_or_default().trim();
                        (if !dn.is_empty() { dn.to_owned() } else { bucket_id.to_owned() }, None)
                    }
                };
                let id_low = bucket_id.to_ascii_lowercase();
                let group_name = if id_low.contains("argon") {
                    "Argon".to_owned()
                } else if id_low.starts_with("gemini-") {
                    "Gemini".to_owned()
                } else if id_low.starts_with("3p-") {
                    "Claude".to_owned()
                } else {
                    match group_raw {
                        "Gemini Models" => "Gemini".to_owned(),
                        "Claude and GPT models" => "Claude".to_owned(),
                        "Gemini 4 Argon" => "Argon".to_owned(),
                        other => other.replace('·', " ").trim().to_owned(),
                    }
                };
                let clean_w = wlabel.replace('·', " ").trim().to_owned();
                let label = if group_name.is_empty() {
                    clean_w
                } else if clean_w.is_empty() {
                    group_name.clone()
                } else {
                    format!("{group_name} · {clean_w}")
                };
                let key = if !bucket_id.is_empty() {
                    bucket_id.to_owned()
                } else {
                    format!("{group_name}:{i}")
                };
                let mut m = UsageMetric::percent(key, label, used_pct);
                m.window = win;
                m.reset_at = parse_datetime_secs(&b["resetTime"]);
                metrics.push(m);
            }
        }
    }
    if !metrics.is_empty() {
        return metrics;
    }
    if let Some(configs) = root["userStatus"]["cascadeModelConfigData"]["clientModelConfigs"].as_array() {
        for (i, model) in configs.iter().enumerate() {
            let Some(rem) = num_f64(&model["quotaInfo"]["remainingFraction"]) else {
                continue;
            };
            let label = model["label"].as_str().unwrap_or_default().trim();
            if label.is_empty() {
                continue;
            }
            let mut m = UsageMetric::percent(format!("model:{i}"), label, (1.0 - rem.clamp(0.0, 1.0)) * 100.0);
            m.reset_at = parse_datetime_secs(&model["quotaInfo"]["resetTime"]);
            metrics.push(m);
        }
    }
    metrics
}

pub fn parse_antigravity_cli(report: &str) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    for (i, line) in report.lines().enumerate() {
        let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
        if fields.len() != 4 || fields[0].is_empty() || fields[1].is_empty() {
            continue;
        }
        let Some(pct_str) = fields[2].strip_suffix('%') else {
            continue;
        };
        let Ok(rem) = pct_str.parse::<f64>() else {
            continue;
        };
        if !(0.0..=100.0).contains(&rem) {
            continue;
        }
        let Some(reset_secs) = parse_datetime_secs(&serde_json::Value::String(fields[3].to_owned())) else {
            continue;
        };
        let group = match fields[0] {
            "Gemini Models" => "Gemini",
            "Claude and GPT models" => "Claude",
            "Gemini 4 Argon" => "Argon",
            other => other,
        };
        let low = fields[1].to_ascii_lowercase();
        let (period, mins) = if low.contains("weekly") {
            ("每周", Some(10080u32))
        } else if low.contains("five hour") {
            ("5 小时", Some(300u32))
        } else if low.contains("daily") {
            ("每日", Some(1440u32))
        } else {
            (fields[1], None)
        };
        let mut m = UsageMetric::percent(
            format!("cli:{i}"),
            format!("{group} · {period}"),
            (100.0 - rem).clamp(0.0, 100.0),
        );
        m.window = mins;
        m.reset_at = Some(reset_secs);
        metrics.push(m);
    }
    metrics
}

// ============================================================================
// Cursor
// ============================================================================

pub fn fetch_cursor() -> FetchOutcome {
    let Some(roaming) = appdata_roaming() else {
        return FetchOutcome::err("未找到 Cursor 数据目录");
    };
    let cursor_dir = roaming.join("Cursor");
    let db_path = cursor_dir.join("User").join("globalStorage").join("state.vscdb");
    if !db_path.is_file() {
        return FetchOutcome::err("未找到 Cursor 本地登录状态，请先登录 Cursor");
    }
    let Ok(db) = SqliteDb::open_readonly(&db_path) else {
        return FetchOutcome::err("无法打开 Cursor state.vscdb");
    };
    let rows = match db.query_rows(
        "SELECT value FROM ItemTable WHERE key='cursorAuth/accessToken' LIMIT 1",
        &[],
    ) {
        Ok(r) => r,
        Err(e) => return FetchOutcome::err(format!("读取 Cursor 凭据失败: {e}")),
    };
    let Some(raw_val) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_deref()) else {
        return FetchOutcome::err("请先登录 Cursor");
    };
    let token = if let Some(b64) = raw_val.strip_prefix("cursor-safe-storage:v1:") {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
            return FetchOutcome::err("Cursor 安全凭据无法解码");
        };
        match decrypt_chromium_utf8(&cursor_dir.join("Local State"), &bytes) {
            Ok(t) => t.trim().to_owned(),
            Err(e) => return FetchOutcome::err(format!("解密 Cursor 登录凭据失败: {e}")),
        }
    } else {
        raw_val.trim().to_owned()
    };
    if token.is_empty() {
        return FetchOutcome::err("请先登录 Cursor");
    }

    let agent = http_agent();
    let auth = format!("Bearer {token}");
    let (status, body, retry) = match send_json_get(
        &agent,
        "https://cursor.com/api/usage-summary",
        &[("Authorization", &auth)],
    ) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err("Cursor 登录已失效，请在 Cursor 中重新登录");
    }
    if status == 429 {
        let mut out = FetchOutcome::err("Cursor 请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(summary) = parse_json_loose(&body) else {
        return FetchOutcome::err("Cursor 返回内容无法识别");
    };

    let unified_status = send_json_get(
        &agent,
        "https://cursor.com/api/dashboard/v2/usage-status?scope=user",
        &[("Authorization", &auth)],
    )
    .ok()
    .filter(|(s, _, _)| (200..300).contains(s))
    .and_then(|(_, b, _)| parse_json_loose(&b));

    let plan = summary["membershipType"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let metrics = if let Some(ref st) = unified_status {
        let m = parse_cursor_usage(st, true);
        if m.is_empty() {
            parse_cursor_usage(&summary, false)
        } else {
            m
        }
    } else {
        parse_cursor_usage(&summary, false)
    };
    if metrics.is_empty() {
        return FetchOutcome::err("Cursor 账户暂无可读额度");
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "Cursor 账户".into(),
    })
}

pub fn parse_cursor_usage(root: &serde_json::Value, unified: bool) -> Vec<UsageMetric> {
    let plan = if root["planUsage"].is_object() {
        &root["planUsage"]
    } else {
        &root["individualUsage"]["plan"]
    };
    let reset = parse_datetime_secs(&root["billingCycleEnd"]);
    let mut metrics = Vec::new();
    if unified {
        if let Some(used) = num_f64(&plan["totalPercentUsed"]) {
            let mins = parse_datetime_secs(&root["billingCycleStart"]).and_then(|begin| {
                reset
                    .filter(|&end| end > begin)
                    .map(|end| ((end - begin) / 60) as u32)
            });
            let label = if mins == Some(10080) {
                "每周额度"
            } else {
                "账期额度"
            };
            let mut m = UsageMetric::percent("plan", label, used.clamp(0.0, 100.0));
            m.window = mins;
            m.reset_at = reset;
            metrics.push(m);
            return metrics;
        }
    }
    for (k, label) in [("autoPercentUsed", "Cursor 模型"), ("apiPercentUsed", "其他模型")] {
        if let Some(pct) = num_f64(&plan[k]) {
            let mut m = UsageMetric::percent(k, label, pct.clamp(0.0, 100.0));
            m.reset_at = reset;
            metrics.push(m);
        }
    }
    if metrics.is_empty() {
        if let Some(total) = num_f64(&plan["totalPercentUsed"]) {
            let mut m = UsageMetric::percent("total", "账期额度", total.clamp(0.0, 100.0));
            m.reset_at = reset;
            metrics.push(m);
        }
    }
    let od = &root["individualUsage"]["onDemand"];
    if od["enabled"].as_bool() == Some(true) {
        if let Some(used_c) = num_f64(&od["used"]) {
            let lim_c = num_f64(&od["limit"]).filter(|&l| l > 0.0);
            let mut m = UsageMetric::spend("on_demand", "按量付费", used_c / 100.0, lim_c.map(|l| l / 100.0), "USD");
            m.reset_at = reset;
            metrics.push(m);
        }
    }
    metrics
}

// ============================================================================
// Grok Bot
// ============================================================================

const GROK_STATUS_URL: &str = "https://api2.cursor.sh/aiserver.v1.DashboardService/GetSandUsageStatus";

pub fn fetch_grok_bot(entry: &BrimEntry) -> FetchOutcome {
    if !entry.quota_online {
        return fetch_grok_bot_local_cache();
    }
    let Some(token) = read_grok_bot_desktop_token() else {
        let cached = fetch_grok_bot_local_cache();
        if cached.result.is_ok() {
            return cached;
        }
        return FetchOutcome::err("请先登录 Grok Bot 桌面版");
    };
    let agent = http_agent();
    let auth = format!("Bearer {token}");
    let (status, body, retry) = match send_json_post(
        &agent,
        GROK_STATUS_URL,
        &[("Authorization", &auth)],
        "{}",
    ) {
        Ok(ok) => ok,
        Err(e) => {
            let cached = fetch_grok_bot_local_cache();
            if cached.result.is_ok() {
                return cached;
            }
            return FetchOutcome::err(e);
        }
    };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err("Grok Bot 登录已失效，请打开 Grok Bot 桌面版重新登录");
    }
    if status == 429 {
        let mut out = FetchOutcome::err("Grok Bot 请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("Grok Bot 返回内容无法解析");
    };
    let Some(pct) = num_f64(&root["usagePercent"]) else {
        let cached = fetch_grok_bot_local_cache();
        if cached.result.is_ok() {
            return cached;
        }
        return FetchOutcome::err("Grok Bot 返回中缺少 usagePercent");
    };
    let mut m = UsageMetric::percent("weekly", "每周额度", pct.clamp(0.0, 100.0));
    m.window = Some(10080);
    m.reset_at = parse_datetime_secs(&root["nextResetTimestampUtc"]);
    let plan = root["grokPlanLabel"].as_str().unwrap_or_default().trim().to_owned();
    FetchOutcome::ok(ProviderResult {
        metrics: vec![m],
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "Grok Bot 账户 · 每周额度".into(),
    })
}

fn read_grok_bot_desktop_token() -> Option<String> {
    let roaming = appdata_roaming()?;
    let folder = roaming.join("Grok Bot");
    let folder = if folder.is_dir() {
        folder
    } else {
        roaming.join("GrokBot")
    };
    let secrets_path = folder.join("sand-secrets.json");
    let raw = std::fs::read_to_string(&secrets_path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let accounts_text = v["cursor-accounts"].as_str()?;
    let accounts_doc: serde_json::Value = serde_json::from_str(accounts_text).ok()?;
    let active = accounts_doc["active"].as_str()?;
    let enc_b64 = accounts_doc["accounts"][active]["cursor-access-token"].as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(enc_b64.trim())
        .ok()?;
    let plain = decrypt_chromium_utf8(&folder.join("Local State"), &bytes).ok()?;
    let tok = plain.trim().to_owned();
    (!tok.is_empty()).then_some(tok)
}

fn fetch_grok_bot_local_cache() -> FetchOutcome {
    let Some(roaming) = appdata_roaming() else {
        return FetchOutcome::err("未找到 Grok Bot 桌面版数据");
    };
    for dir_name in ["Grok Bot", "GrokBot"] {
        let dir = roaming.join(dir_name);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            if !name.ends_with(".weekly-usage.cache") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(item.path()) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            if v["value"]["kind"].as_str() != Some("present") {
                continue;
            }
            let usage = &v["value"]["reading"]["usage"];
            if let Some(pct) = num_f64(&usage["percentUsed"]) {
                let mut m = UsageMetric::percent("weekly", "每周额度", pct.clamp(0.0, 100.0));
                m.window = Some(10080);
                m.reset_at = parse_datetime_secs(&usage["nextResetMs"]);
                let plan = usage["grokPlanLabel"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                return FetchOutcome::ok(ProviderResult {
                    metrics: vec![m],
                    plan,
                    scope: "local".into(),
                    details: BTreeMap::new(),
                    warnings: Vec::new(),
                    memory: None,
                    source: "Grok Bot 桌面版 · 本地缓存".into(),
                })
                .with_flags(true, false);
            }
        }
    }
    FetchOutcome::err("Grok Bot 桌面版尚未在本机记录每周额度")
}

// ============================================================================
// ZCode (AES-256-GCM enc:v1 / enc:v2 + Windows Credential Manager)
// ============================================================================

pub fn fetch_zcode() -> FetchOutcome {
    let Some(home) = zcode_home() else {
        return FetchOutcome::err("请先登录 ZCode");
    };
    let cred_path = home.join("v2").join("credentials.json");
    if !cred_path.is_file() {
        return FetchOutcome::err("请先登录 ZCode");
    }
    let account = match read_zcode_account(&home, &cred_path, None) {
        Ok(Some(a)) => a,
        Ok(None) => return FetchOutcome::err("请先登录 ZCode"),
        Err(e) => return FetchOutcome::err(e),
    };
    if account.api_key.is_empty() && account.jwt.is_empty() {
        return FetchOutcome::err("请先登录 ZCode");
    }

    let mut all_metrics = Vec::new();
    let mut plan = String::new();
    let mut warnings = Vec::new();
    let agent = http_agent();

    if !account.api_key.is_empty() {
        let is_zai = account.family == "zai";
        let outcome = run_script(&ScriptInput {
            source: if is_zai { BrimSource::GlmGlobal } else { BrimSource::GlmChina },
            script: if is_zai { SCRIPT_GLM_GLOBAL } else { SCRIPT_GLM_CHINA }.to_owned(),
            secrets: EntrySecrets {
                api_key: account.api_key.clone(),
                ..Default::default()
            },
            ..Default::default()
        });
        if let Ok(r) = outcome.result {
            plan = r.plan;
            all_metrics.extend(r.metrics);
        }
    }

    if !account.jwt.is_empty() {
        let mut mcp_headers = vec![("Authorization", format!("Bearer {}", account.jwt))];
        if !account.access_token.is_empty() {
            mcp_headers.push(("X-Bigmodel-Authorization", format!("Bearer {}", account.access_token)));
        }
        mcp_headers.push(("Bigmodel-Target-Type", "PERSONAL".into()));
        let hdr_refs: Vec<(&str, &str)> = mcp_headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        if let Ok((200, body, _)) = send_json_get(&agent, "https://zcode.z.ai/api/v1/mcp/usage", &hdr_refs) {
            if let Some(v) = parse_json_loose(&body) {
                if let Some(mcp) = parse_zcode_mcp(&v) {
                    all_metrics.push(mcp);
                }
            }
        }
        if !account.device_mid.is_empty() {
            let start_hdrs = [
                ("Authorization", mcp_headers[0].1.as_str()),
                ("X-Device-Mid", account.device_mid.as_str()),
            ];
            if let Ok((200, body, _)) = send_json_get(
                &agent,
                "https://zcode.z.ai/api/v1/zcode-plan/billing/balance",
                &start_hdrs,
            ) {
                if let Some(v) = parse_json_loose(&body) {
                    let (splan, smetrics) = parse_zcode_start_plan(&v);
                    if plan.is_empty() {
                        plan = splan;
                    }
                    all_metrics.extend(smetrics);
                }
            }
        }
    }

    if all_metrics.is_empty() {
        warnings.push("未能读取到 ZCode 套餐或活动额度".into());
        return FetchOutcome::err("ZCode 套餐额度暂不可用");
    }
    FetchOutcome::ok(ProviderResult {
        metrics: all_metrics,
        plan,
        scope: "plan".into(),
        details: BTreeMap::new(),
        warnings,
        memory: None,
        source: "ZCode".into(),
    })
}

pub struct ZCodeAccount {
    pub family: String,
    pub api_key: String,
    pub jwt: String,
    pub access_token: String,
    pub device_mid: String,
}

pub fn read_zcode_account(
    home: &Path,
    cred_path: &Path,
    override_secret: Option<&str>,
) -> Result<Option<ZCodeAccount>, String> {
    let raw = match std::fs::read_to_string(cred_path) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let doc: serde_json::Value = serde_json::from_str(&raw).map_err(|_| "ZCode 凭据格式无法识别。".to_owned())?;
    let Some(obj) = doc.as_object() else {
        return Err("ZCode 凭据格式无法识别。".into());
    };
    let profile = user_home()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let user_name = std::env::var("USERNAME").unwrap_or_default();
    let managed_env = override_secret
        .map(str::to_owned)
        .or_else(|| std::env::var("ZCODE_CREDENTIAL_SECRET").ok().filter(|s| !s.is_empty()));
    let fallback_seed = managed_env
        .clone()
        .unwrap_or_else(|| format!("zcode-credential-fallback:win32:{profile}:{user_name}"));
    let key_v1: [u8; 32] = digest::digest(&digest::SHA256, fallback_seed.as_bytes())
        .as_ref()
        .try_into()
        .unwrap();

    let canonical_cred = std::fs::canonicalize(cred_path)
        .unwrap_or_else(|_| cred_path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let os_target = format!(
        "{}.ZCode Credential Encryption",
        digest::digest(&digest::SHA256, canonical_cred.as_bytes())
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );

    let key_v2 = |src: &str| -> Option<[u8; 32]> {
        if src == "os" {
            let bytes = read_generic_credential(&os_target)?;
            let text = String::from_utf16(
                &bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect::<Vec<_>>(),
            )
            .ok()?;
            let trimmed = text.trim_end_matches('\0').trim();
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(trimmed)
                .ok()?;
            decoded.try_into().ok()
        } else if src == "env" {
            let sec = managed_env.clone().or_else(|| {
                let f = std::env::var("ZCODE_CREDENTIAL_SECRET_FILE")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| cred_path.parent().unwrap().join("credential-secret"));
                std::fs::read_to_string(f).ok().map(|s| s.trim().to_owned())
            })?;
            Some(
                digest::digest(&digest::SHA256, sec.as_bytes())
                    .as_ref()
                    .try_into()
                    .unwrap(),
            )
        } else {
            None
        }
    };

    let decrypt_val = |val: &serde_json::Value| -> Result<String, String> {
        let Some(s) = val.as_str() else {
            return Ok(String::new());
        };
        if let Some(rest) = s.strip_prefix("enc:v1:") {
            return decrypt_gcm_parts(rest, &key_v1);
        }
        if let Some(rest) = s.strip_prefix("enc:v2:") {
            let mut parts = rest.splitn(3, ':');
            let src = parts.next().unwrap_or_default();
            let _fp = parts.next().unwrap_or_default();
            let payload = parts.next().unwrap_or_default();
            let key = key_v2(src).ok_or_else(|| "未能取得 ZCode 凭据的密钥。".to_owned())?;
            return decrypt_gcm_parts(payload, &key);
        }
        Ok(s.to_owned())
    };

    let mut family = obj
        .get("oauth:active_provider")
        .map(decrypt_val)
        .transpose()?
        .unwrap_or_default()
        .trim()
        .to_owned();
    let coding_names: Vec<&String> = obj
        .keys()
        .filter(|n| n.starts_with("account-provider:coding-plan:account:") && n.ends_with(":api-key"))
        .collect();
    if family != "bigmodel" && family != "zai" {
        let has_bigmodel = coding_names
            .iter()
            .any(|n| n.contains(":bigmodel-individual-coding-plan:"));
        let has_zai = coding_names
            .iter()
            .any(|n| n.contains(":zai-individual-coding-plan:"));
        family = if !has_bigmodel && has_zai {
            "zai".into()
        } else {
            "bigmodel".into()
        };
    }
    let api_key_name = coding_names
        .iter()
        .find(|n| n.contains(&format!(":{family}-individual-coding-plan:")))
        .copied();
    let api_key = match api_key_name.and_then(|n| obj.get(n)) {
        Some(v) => decrypt_val(v)?.trim().to_owned(),
        None => String::new(),
    };
    let jwt = match obj.get("zcodejwttoken") {
        Some(v) => decrypt_val(v)?.trim().to_owned(),
        None => String::new(),
    };
    let oauth_key = format!("oauth:{family}:access_token");
    let access_token = match obj.get(&oauth_key) {
        Some(v) => decrypt_val(v)?.trim().to_owned(),
        None => String::new(),
    };
    let device_mid = std::fs::read_to_string(home.join("v2").join("telemetry-state.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["device_mid"].as_str().map(str::to_owned))
        .unwrap_or_default();

    Ok(Some(ZCodeAccount {
        family,
        api_key,
        jwt,
        access_token,
        device_mid,
    }))
}

fn decrypt_gcm_parts(payload: &str, key: &[u8; 32]) -> Result<String, String> {
    let segs: Vec<&str> = payload.split('.').collect();
    if segs.len() != 3 {
        return Err("ZCode 凭据格式无法识别。".into());
    }
    let iv = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segs[0])
        .map_err(|_| "ZCode 凭据 IV 无效".to_owned())?;
    let tag = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segs[1])
        .map_err(|_| "ZCode 凭据 Tag 无效".to_owned())?;
    let cipher = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(segs[2])
        .map_err(|_| "ZCode 凭据密文无效".to_owned())?;
    let mut cipher_with_tag = Vec::with_capacity(cipher.len() + tag.len());
    cipher_with_tag.extend_from_slice(&cipher);
    cipher_with_tag.extend_from_slice(&tag);
    let plain = decrypt_aes_256_gcm(key, &iv, &cipher_with_tag)?;
    String::from_utf8(plain).map_err(|_| "ZCode 凭据不是有效 UTF-8".into())
}

fn parse_zcode_mcp(root: &serde_json::Value) -> Option<UsageMetric> {
    if root["code"].as_i64() != Some(0) {
        return None;
    }
    let data = &root["data"];
    let usage = &data["total_usage"];
    let total = num_f64(&usage["limit"]).filter(|&l| l > 0.0)?;
    let used = num_f64(&usage["used"]).unwrap_or(0.0).max(0.0);
    let mut m = UsageMetric::count("zcode-mcp", "ZCode MCP", used, total.max(used), "次");
    m.reset_at = parse_datetime_secs(&data["next_refresh_at"]);
    Some(m)
}

fn parse_zcode_start_plan(root: &serde_json::Value) -> (String, Vec<UsageMetric>) {
    if root["code"].as_i64() != Some(0) {
        return (String::new(), Vec::new());
    }
    let mut out = Vec::new();
    let plan = root["data"]["plans"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(|p| p["name"].as_str())
        .unwrap_or_default()
        .trim()
        .to_owned();
    for (i, bal) in root["data"]["balances"].as_array().into_iter().flatten().enumerate() {
        let Some(total) = num_f64(&bal["total"]).filter(|&t| t > 0.0) else {
            continue;
        };
        let remain = num_f64(&bal["remaining"]).unwrap_or(0.0).max(0.0);
        let label = bal["name"].as_str().unwrap_or("Start Plan 额度");
        let mut m = UsageMetric::count(format!("start-{i}"), label, (total - remain).max(0.0), total, "次");
        m.expires_at = parse_datetime_secs(&bal["expire_at"]);
        out.push(m);
    }
    (plan, out)
}

// ============================================================================
// DeepSeek Harness (Dsh)
// ============================================================================

fn load_dsh_credentials() -> (Option<String>, Option<String>, bool) {
    let _ = dsh_home;
    let mut token = None;
    let mut api_key = None;
    let mut found_file = false;
    let file_names = [
        ".credentials.yaml",
        "credentials.yaml",
        ".credentials.yml",
        "credentials.yml",
        ".credentials.json",
        "credentials.json",
        "config.yaml",
        "config.json",
    ];
    for dir in dsh_candidate_dirs() {
        if !dir.is_dir() {
            continue;
        }
        for name in file_names {
            let path = dir.join(name);
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            found_file = true;
            let (t, k) = parse_dsh_credentials_yaml(&raw);
            if token.is_none() {
                token = t;
            }
            if api_key.is_none() {
                api_key = k;
            }
            if token.is_some() && api_key.is_some() {
                return (token, api_key, true);
            }
        }
    }
    if api_key.is_none() {
        if let Ok(env_key) = std::env::var("DEEPSEEK_API_KEY") {
            let trimmed = env_key.trim();
            if !trimmed.is_empty() {
                api_key = Some(trimmed.to_owned());
            }
        }
    }
    (token, api_key, found_file)
}

/// 按 fly-island `dsh_usage.rs` 方案查询 DeepSeek Harness 余额：
/// - 优先使用 `DEEPSEEK_API_KEY` 请求 `https://api.deepseek.com/user/balance` (`Authorization: Bearer`)；
/// - 其次（或 API Key 不可用时）使用账户 grant 令牌请求 `https://platform.deepseek.com/api/v0/users/get_user_summary`，
///   必须使用 `x-dsh-auth-token` 请求头而非 Bearer。
pub fn fetch_dsh() -> FetchOutcome {
    let (token, api_key, found_file) = load_dsh_credentials();
    if token.is_none() && api_key.is_none() {
        return FetchOutcome::err(if found_file {
            "DeepSeek Harness 凭证文件中未找到有效的登录令牌或 DEEPSEEK_API_KEY"
        } else {
            "请先在 DeepSeek Harness 中登录 DeepSeek 或保存 API 密钥"
        });
    }
    let agent = http_agent();
    let mut last_err: Option<String> = None;

    // 1. 优先尝试 API Key（不会像账号 grant 那样过期）
    if let Some(key) = api_key {
        let auth = format!("Bearer {key}");
        match send_json_get(
            &agent,
            "https://api.deepseek.com/user/balance",
            &[("Authorization", &auth)],
        ) {
            Ok((status, body, _)) if (200..300).contains(&status) => {
                if let Some(root) = parse_json_loose(&body) {
                    if let Some(metrics) = parse_deepseek_fallback_balance(&root) {
                        return FetchOutcome::ok(ProviderResult {
                            metrics,
                            plan: String::new(),
                            scope: "account".into(),
                            details: BTreeMap::new(),
                            warnings: Vec::new(),
                            memory: None,
                            source: "DeepSeek Harness · API".into(),
                        });
                    }
                }
                last_err = Some("DeepSeek API 余额返回格式无法解析".into());
            }
            Ok((401 | 403, _, _)) => {
                last_err = Some("DeepSeek Harness 保存的 API 密钥已失效".into());
            }
            Ok((429, _, retry)) => {
                if token.is_none() {
                    let mut out = FetchOutcome::err("DeepSeek 请求频繁，稍后自动重试");
                    out.retry_after_secs = retry;
                    return out;
                }
                last_err = Some("DeepSeek 请求频繁，稍后自动重试".into());
            }
            Ok((status, _, _)) => {
                last_err = Some(format!("DeepSeek API 返回 HTTP {status}"));
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }

    // 2. 使用 DSH 账号 grant 令牌（必须携带 x-dsh-auth-token 请求头）
    if let Some(tok) = token {
        match send_json_get(
            &agent,
            "https://platform.deepseek.com/api/v0/users/get_user_summary",
            &[("x-dsh-auth-token", &tok)],
        ) {
            Ok((status, body, _)) if (200..300).contains(&status) => {
                if let Some(root) = parse_json_loose(&body) {
                    if let Some(metrics) = parse_dsh_summary(&root) {
                        return FetchOutcome::ok(ProviderResult {
                            metrics,
                            plan: String::new(),
                            scope: "account".into(),
                            details: BTreeMap::new(),
                            warnings: Vec::new(),
                            memory: None,
                            source: "DeepSeek Harness".into(),
                        });
                    }
                    last_err = Some("DeepSeek 平台未返回可解析的余额数据".into());
                } else {
                    last_err = Some("DeepSeek 平台返回的余额格式无效".into());
                }
            }
            Ok((401 | 403, _, _)) => {
                last_err = Some("DeepSeek Harness 登录令牌已失效，请重新登录".into());
            }
            Ok((429, _, retry)) => {
                let mut out = FetchOutcome::err("DeepSeek 请求频繁，稍后自动重试");
                out.retry_after_secs = retry;
                return out;
            }
            Ok((status, _, _)) => {
                last_err = Some(format!("DeepSeek 平台返回 HTTP {status}"));
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }

    FetchOutcome::err(
        last_err.unwrap_or_else(|| "请先在 DeepSeek Harness 中登录 DeepSeek 账户".to_owned()),
    )
}

fn collect_dsh_json_creds(
    val: &serde_json::Value,
    token: &mut Option<String>,
    api_key: &mut Option<String>,
) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let key_lc = k.trim().to_ascii_lowercase();
                    if matches!(
                        key_lc.as_str(),
                        "access_token"
                            | "token"
                            | "user_token"
                            | "deepseek_token"
                            | "deepseek_access_token"
                            | "auth_token"
                            | "session_token"
                    ) && token.is_none()
                    {
                        *token = Some(s.to_owned());
                    } else if matches!(
                        key_lc.as_str(),
                        "api_key" | "deepseek_api_key" | "deepseek_key" | "key"
                    ) && api_key.is_none()
                    {
                        *api_key = Some(s.to_owned());
                    }
                } else {
                    collect_dsh_json_creds(v, token, api_key);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_dsh_json_creds(item, token, api_key);
            }
        }
        _ => {}
    }
}

fn dsh_unquote_scalar(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s == "null" || s == "~" {
        return None;
    }
    if s.starts_with('&') || s.starts_with('*') || s.starts_with('!') {
        return None;
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        return (!out.trim().is_empty()).then_some(out);
    }
    if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        let out = s[1..s.len() - 1].replace("''", "'");
        return (!out.trim().is_empty()).then_some(out);
    }
    let clean = s.split(" #").next().unwrap_or(s).trim();
    (!clean.is_empty() && clean != "null" && clean != "~").then(|| clean.to_owned())
}

/// 按 fly-island `dsh_credentials.rs` 精确解析 `.credentials.yaml`：
/// 支持 `version: 1` 下的 `refs.DEEPSEEK_API_KEY` 与 `records.deepseek-account-platform/default`。
fn parse_dsh_structured_yaml(yaml: &str) -> Option<(Option<String>, Option<String>)> {
    let text = yaml.strip_prefix('\u{feff}').unwrap_or(yaml);
    let mut saw_version_1 = false;
    let mut section = "";
    let mut in_account_record = false;
    let mut in_account_payload = false;
    let mut record_indent: Option<usize> = None;
    let mut payload_indent: Option<usize> = None;
    let mut grant_kind_ok = false;
    let mut grant_ver_ok = false;
    let mut grant_issuer_ok = false;
    let mut grant_token: Option<String> = None;
    let mut api_key: Option<String> = None;

    for raw in text.lines() {
        if raw.contains('\t') {
            return None;
        }
        let indent = raw.bytes().take_while(|&b| b == b' ').count();
        let line = raw[indent..].trim_end();
        if line.is_empty() || line.starts_with('#') || line.starts_with("- ") {
            continue;
        }
        let Some((k_raw, v_raw)) = line.split_once(':') else {
            continue;
        };
        let key = k_raw.trim().trim_matches('"').trim_matches('\'');
        let val = dsh_unquote_scalar(v_raw);

        if indent == 0 {
            in_account_record = false;
            in_account_payload = false;
            record_indent = None;
            payload_indent = None;
            match key {
                "version" => {
                    if val.as_deref() == Some("1") {
                        saw_version_1 = true;
                    }
                    section = "";
                }
                "refs" => section = "refs",
                "records" => section = "records",
                _ => section = "",
            }
            continue;
        }

        if section == "refs" && key == "DEEPSEEK_API_KEY" {
            if let Some(k) = val {
                api_key = Some(k);
            }
            continue;
        }

        if section == "records" {
            if let Some(ri) = record_indent {
                if indent <= ri {
                    in_account_record = false;
                    in_account_payload = false;
                    record_indent = None;
                    payload_indent = None;
                }
            }
            if !in_account_record {
                if key == "deepseek-account-platform/default" {
                    in_account_record = true;
                    record_indent = Some(indent);
                }
                continue;
            }
            if let Some(pi) = payload_indent {
                if indent <= pi {
                    in_account_payload = false;
                    payload_indent = None;
                }
            }
            if !in_account_payload {
                match key {
                    "kind" => grant_kind_ok = val.as_deref() == Some("grant"),
                    "payload" => {
                        in_account_payload = true;
                        payload_indent = Some(indent);
                    }
                    _ => {}
                }
            } else {
                match key {
                    "version" => grant_ver_ok = val.as_deref() == Some("1"),
                    "token" => {
                        if let Some(t) = val {
                            grant_token = Some(t);
                        }
                    }
                    "issuer" => {
                        grant_issuer_ok = val.as_deref().is_some_and(|u| {
                            u.trim_end_matches('/') == "https://platform.deepseek.com"
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    if !saw_version_1 {
        return None;
    }
    let valid_token = if grant_kind_ok && grant_ver_ok && grant_issuer_ok {
        grant_token
    } else {
        None
    };
    if valid_token.is_some() || api_key.is_some() {
        Some((valid_token, api_key))
    } else {
        None
    }
}

pub fn parse_dsh_credentials_yaml(yaml: &str) -> (Option<String>, Option<String>) {
    if let Some(parsed) = parse_dsh_structured_yaml(yaml) {
        return parsed;
    }
    let mut token = None;
    let mut api_key = None;
    let trimmed = yaml.strip_prefix('\u{feff}').unwrap_or(yaml).trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Some(root) = parse_json_loose(trimmed) {
            collect_dsh_json_creds(&root, &mut token, &mut api_key);
            if token.is_some() || api_key.is_some() {
                return (token, api_key);
            }
        }
    }
    for raw in yaml.lines() {
        let line = raw.trim().trim_start_matches("- ").trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key_lc = k
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_ascii_lowercase();
        let val = v
            .split(" #")
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_owned();
        if val.is_empty() || val == "null" || val == "~" {
            continue;
        }
        if matches!(
            key_lc.as_str(),
            "access_token"
                | "token"
                | "user_token"
                | "deepseek_token"
                | "deepseek_access_token"
                | "auth_token"
                | "session_token"
        ) && token.is_none()
        {
            token = Some(val);
        } else if matches!(
            key_lc.as_str(),
            "api_key" | "deepseek_api_key" | "deepseek_key" | "key"
        ) && api_key.is_none()
        {
            api_key = Some(val);
        }
    }
    let _ = parse_kimi_platform_balance;
    (token, api_key)
}

pub fn parse_dsh_summary(root: &serde_json::Value) -> Option<Vec<UsageMetric>> {
    if root["code"].as_i64().is_some_and(|c| c != 0)
        || root["data"]["biz_code"].as_i64().is_some_and(|c| c != 0)
    {
        return None;
    }
    let data = if root["data"]["biz_data"].is_object() {
        &root["data"]["biz_data"]
    } else if root["data"].is_object() {
        &root["data"]
    } else {
        root
    };
    let sum_wallets = |arr_name: &str, field: &str| -> HashMap<String, f64> {
        let mut sums: HashMap<String, f64> = HashMap::new();
        for w in data[arr_name].as_array().into_iter().flatten() {
            let cur = w["currency"].as_str().unwrap_or_default();
            if cur != "CNY" && cur != "USD" {
                continue;
            }
            if let Some(amt) = num_f64(&w[field]) {
                *sums.entry(cur.to_owned()).or_insert(0.0) += amt;
            }
        }
        sums
    };
    let normal = sum_wallets("normal_wallets", "balance");
    let bonus = sum_wallets("bonus_wallets", "balance");
    let costs = sum_wallets("total_costs", "amount");
    let trunc2 = |v: f64| (v * 100.0).trunc() / 100.0;
    let mut metrics = Vec::new();
    for cur in ["CNY", "USD"] {
        if !normal.contains_key(cur) && !bonus.contains_key(cur) {
            continue;
        }
        let paid = trunc2(normal.get(cur).copied().unwrap_or(0.0));
        let granted = trunc2(bonus.get(cur).copied().unwrap_or(0.0));
        metrics.push(UsageMetric::balance(
            format!("total:{cur}"),
            "账户余额",
            paid + granted,
            None,
            cur,
        ));
        metrics.push(UsageMetric::balance(
            format!("granted:{cur}"),
            "赠送余额",
            granted,
            None,
            cur,
        ));
        if let Some(cost) = costs.get(cur).copied() {
            metrics.push(UsageMetric::spend(
                format!("cost:{cur}"),
                "累计消费",
                trunc2(cost).max(0.0),
                None,
                cur,
            ));
        }
    }
    if metrics.is_empty() {
        return parse_deepseek_fallback_balance(data)
            .or_else(|| parse_deepseek_fallback_balance(root));
    }
    Some(metrics)
}

fn parse_deepseek_fallback_balance(root: &serde_json::Value) -> Option<Vec<UsageMetric>> {
    let arr = root["balance_infos"].as_array()?;
    let mut metrics = Vec::new();
    for info in arr {
        let cur = info["currency"].as_str().unwrap_or_default();
        if cur != "CNY" && cur != "USD" {
            continue;
        }
        if let Some(tot) = num_f64(&info["total_balance"]) {
            metrics.push(UsageMetric::balance(format!("total:{cur}"), "账户余额", tot, None, cur));
        }
        if let Some(gr) = num_f64(&info["granted_balance"]) {
            metrics.push(UsageMetric::balance(format!("granted:{cur}"), "赠送余额", gr, None, cur));
        }
    }
    (!metrics.is_empty()).then_some(metrics)
}

// ============================================================================
// TRAE & TRAE CN (byteCrypto AES-128-CBC + SHA-512)
// ============================================================================

const TRAE_HEADER_STD: [u8; 6] = [116, 99, 5, 16, 0, 0];
const TRAE_HEADER_PRIV: [u8; 6] = [18, 57, 32, 32, 2, 3];
const TRAE_OPE: [u8; 64] = [
    82, 9, 106, 213, 48, 54, 165, 56, 191, 64, 163, 158, 129, 243, 215, 251, 124, 227, 57, 130,
    155, 47, 255, 135, 52, 142, 67, 68, 196, 222, 233, 203, 84, 123, 148, 50, 166, 194, 35, 61,
    238, 76, 149, 11, 66, 250, 195, 78, 8, 46, 161, 102, 40, 217, 36, 178, 118, 91, 162, 73, 109,
    139, 209, 37,
];
const TRAE_APE: [u8; 64] = [
    31, 221, 168, 51, 136, 7, 199, 49, 177, 18, 16, 89, 39, 128, 236, 95, 96, 81, 127, 169, 25,
    181, 74, 13, 45, 229, 122, 159, 147, 201, 156, 239, 160, 224, 59, 77, 174, 42, 245, 176, 200,
    235, 187, 60, 131, 83, 153, 97, 23, 43, 4, 126, 186, 119, 214, 38, 225, 105, 20, 99, 85, 33,
    12, 125,
];
const TRAE_RPE: [u8; 64] = [
    191, 192, 216, 250, 122, 246, 220, 97, 31, 254, 98, 27, 8, 72, 71, 176, 135, 99, 96, 18, 127,
    101, 203, 104, 211, 102, 191, 125, 37, 72, 150, 156, 51, 229, 121, 35, 17, 153, 141, 177, 110,
    131, 150, 128, 172, 255, 254, 6, 18, 140, 55, 62, 236, 249, 135, 64, 135, 12, 117, 4, 89, 149,
    168, 209,
];
const TRAE_NPE: [u8; 64] = [
    246, 204, 26, 232, 232, 70, 129, 109, 223, 146, 169, 242, 23, 241, 105, 145, 50, 196, 165, 42,
    254, 120, 3, 54, 244, 207, 209, 85, 53, 6, 138, 106, 175, 148, 31, 204, 186, 186, 165, 182, 87,
    142, 49, 10, 39, 110, 26, 154, 86, 56, 173, 125, 18, 64, 198, 225, 99, 99, 83, 82, 191, 134,
    76, 170,
];

pub fn decrypt_trae_auth(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.starts_with('{') {
        return Some(trimmed.to_owned());
    }
    let raw = base64::engine::general_purpose::STANDARD.decode(trimmed).ok()?;
    if raw.len() < 6 + 32 + 16 || !(raw.len() - 38).is_multiple_of(16) {
        return None;
    }
    let (left, right) = if raw[..6] == TRAE_HEADER_STD {
        (&TRAE_OPE, &TRAE_APE)
    } else if raw[..6] == TRAE_HEADER_PRIV {
        (&TRAE_RPE, &TRAE_NPE)
    } else {
        return None;
    };
    let mut buf = [0u8; 128];
    buf[..64].copy_from_slice(digest::digest(&digest::SHA512, &raw[6..38]).as_ref());
    for i in 0..64 {
        buf[64 + i] = left[i] ^ right[i];
    }
    let derived_digest = digest::digest(&digest::SHA512, &buf);
    let derived = derived_digest.as_ref();
    let plain = decrypt_aes_cbc_pkcs7(&derived[..16], &derived[16..32], &raw[38..]).ok()?;
    if plain.len() < 64 {
        return None;
    }
    let payload = &plain[64..];
    if digest::digest(&digest::SHA512, payload).as_ref() != &plain[..64] {
        return None;
    }
    String::from_utf8(payload.to_vec()).ok()
}

pub fn fetch_trae(source: BrimSource) -> FetchOutcome {
    let china = source == BrimSource::TraeCn;
    let folders: [&str; 2] = if china {
        ["Trae CN", "TRAE SOLO CN"]
    } else {
        ["Trae", "TRAE SOLO"]
    };
    let default_api = if china {
        "https://api.trae.cn"
    } else {
        "https://api-sg-central.trae.ai"
    };
    let usage_path = if china {
        "/trae/api/v2/pay/ide_user_ent_usage"
    } else {
        "/trae/api/v1/pay/ide_user_ent_usage"
    };
    let Some(roaming) = appdata_roaming() else {
        return FetchOutcome::err("未找到 TRAE 数据目录");
    };
    let mut files: Vec<PathBuf> = folders
        .iter()
        .map(|f| roaming.join(f).join("User").join("globalStorage").join("storage.json"))
        .filter(|p| p.is_file())
        .collect();
    files.sort_by_key(|p| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .map(std::cmp::Reverse)
    });
    let mut sign_in: Option<(String, String)> = None;
    for file in files {
        let Ok(raw) = std::fs::read_to_string(&file) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let Some(enc) = v["iCubeAuthInfo://icube.cloudide"].as_str() else {
            continue;
        };
        let Some(decrypted) = decrypt_trae_auth(enc) else {
            continue;
        };
        let Ok(auth) = serde_json::from_str::<serde_json::Value>(&decrypted) else {
            continue;
        };
        let tok = auth["token"].as_str().unwrap_or_default().trim().to_owned();
        if tok.is_empty() {
            continue;
        }
        let api = auth["apiHost"]
            .as_str()
            .filter(|s| s.starts_with("https://"))
            .unwrap_or(default_api)
            .trim_end_matches('/')
            .to_owned();
        sign_in = Some((tok, api));
        break;
    }
    let Some((token, api)) = sign_in else {
        return FetchOutcome::err(format!("请先登录 {}", source.name()));
    };
    let agent = http_agent();
    let url = format!("{api}{usage_path}");
    let (status, body, retry) =
        match send_json_post(&agent, &url, &[("x-cloudide-token", &token)], "{}") {
            Ok(ok) => ok,
            Err(e) => return FetchOutcome::err(e),
        };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err(format!("{} 登录已过期，请在应用中重新登录", source.name()));
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err(format!("{} 返回格式无效", source.name()));
    };
    match parse_trae_usage(&root, china, source.name()) {
        Ok(res) => FetchOutcome::ok(res),
        Err(e) => FetchOutcome::err(e),
    }
}

pub fn parse_trae_usage(
    root: &serde_json::Value,
    china: bool,
    source_name: &str,
) -> Result<ProviderResult, String> {
    if let Some(code) = root["code"].as_i64().filter(|&c| c != 0) {
        let msg = root["message"].as_str().unwrap_or_default();
        return Err(if msg.is_empty() {
            format!("错误码 {code}")
        } else {
            msg.to_owned()
        });
    }
    let Some(raw_packs) = root["user_entitlement_pack_list"].as_array() else {
        return Err("未返回订阅套餐列表".into());
    };
    let packs: Vec<&serde_json::Value> = raw_packs
        .iter()
        .filter(|p| {
            p.is_object()
                && p["is_hide"].as_bool() != Some(true)
                && p["entitlement_base_info"]["product_type"].as_i64() != Some(5)
        })
        .collect();
    if packs.is_empty() {
        return Err("当前账号没有可用订阅套餐".into());
    }
    let primary_type = packs
        .iter()
        .filter_map(|p| p["entitlement_base_info"]["product_type"].as_i64())
        .next()
        .unwrap_or(-1);
    let plan = match primary_type {
        6 => "Ultra",
        4 => "Pro+",
        1 => "Pro",
        8 => "Lite",
        100 => "Express",
        0 => "Free",
        _ => packs[0]["display_desc"].as_str().unwrap_or_default().trim(),
    }
    .to_owned();

    let dollar_billing = root["is_dollar_usage_billing"].as_bool() == Some(true) || !china;
    let mut metrics = Vec::new();
    let mut total_limit = 0.0;
    let mut total_used = 0.0;
    let mut reset: Option<i64> = None;

    for p in &packs {
        let q = &p["entitlement_base_info"]["quota"];
        if reset.is_none() {
            reset = parse_datetime_secs(&p["entitlement_base_info"]["end_time"])
                .or_else(|| parse_datetime_secs(&p["expire_time"]));
        }
        if dollar_billing {
            total_limit += num_f64(&q["basic_usage_limit"]).unwrap_or(0.0);
            total_used += num_f64(&p["usage"]["basic_usage"]).unwrap_or(0.0);
        } else {
            total_limit += num_f64(&q["credits_limit"]).unwrap_or(0.0);
            total_used += num_f64(&p["usage"]["credits_usage"]).unwrap_or(0.0);
        }
    }
    if total_limit > 0.0 {
        let mut m = if dollar_billing {
            UsageMetric::spend("basic", "套餐消费", total_used.max(0.0), Some(total_limit), "USD")
        } else {
            UsageMetric::count("credits", "积分额度", total_used.max(0.0), total_limit, "积分")
        };
        m.reset_at = reset;
        metrics.push(m);
    } else {
        // Legacy fast-request fallback
        let mut f_total = 0.0;
        let mut f_used = 0.0;
        for p in &packs {
            let q = &p["entitlement_base_info"]["quota"];
            if let Some(lim) = num_f64(&q["premium_model_fast_request_limit"]).filter(|&v| v > 0.0)
            {
                f_total += lim;
                f_used += num_f64(&p["usage"]["premium_model_fast_request_amount"]).unwrap_or(0.0);
            }
        }
        if f_total > 0.0 {
            let mut m = UsageMetric::count("fast", "快速请求", f_used.max(0.0), f_total, "次");
            m.reset_at = reset;
            metrics.push(m);
        }
    }
    if metrics.is_empty() {
        return Err("当前账户没有可读的 TRAE 额度".into());
    }
    Ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source_name.to_owned(),
    })
}

// ============================================================================
// Qoder & Qoder CN
// ============================================================================

pub fn fetch_qoder(source: BrimSource) -> FetchOutcome {
    let china = source == BrimSource::QoderCn;
    let folder_name = if china { "QoderCN" } else { "Qoder" };
    let cli_home_name = if china { ".qoder-cn" } else { ".qoder" };
    let default_api = if china {
        "https://openapi.qoder.com.cn"
    } else {
        "https://openapi.qoder.sh"
    };
    let mut token = String::new();
    let mut api = default_api.to_owned();

    if let Some(roaming) = appdata_roaming() {
        for cand in [folder_name, if china { "Qoder CN" } else { "Qoder" }] {
            let dir = roaming.join(cand);
            let auth_file = dir.join("auth.v1.dat");
            if let Ok(enc) = std::fs::read(&auth_file) {
                if let Ok(plain) = decrypt_chromium_utf8(&dir.join("Local State"), &enc) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&plain) {
                        if let Some(t) = v["token"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            token = t.to_owned();
                            if let Some(a) = v["authenticationContext"]["apiOrigin"]
                                .as_str()
                                .or_else(|| v["apiOrigin"].as_str())
                                .filter(|s| s.starts_with("https://"))
                            {
                                api = a.trim_end_matches('/').to_owned();
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    if token.is_empty() {
        if let Some(home) = user_home() {
            let cli_file = home.join(cli_home_name).join(".auth").join("user");
            if let Ok(raw) = std::fs::read_to_string(&cli_file) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(t) = v["token"]
                        .as_str()
                        .or_else(|| v["accessToken"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        token = t.to_owned();
                    }
                }
            }
        }
    }
    if token.is_empty() {
        return FetchOutcome::err(format!("请先登录 {} 桌面版或 CLI", source.name()));
    }

    let agent = http_agent();
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str())];
    let (status, body, retry) =
        match send_json_get(&agent, &format!("{api}/sash/api/v2/me/usage"), &headers) {
            Ok(ok) => ok,
            Err(e) => return FetchOutcome::err(e),
        };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err(format!("{} 登录已过期，请在原应用中重新登录", source.name()));
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(usage) = parse_json_loose(&body) else {
        return FetchOutcome::err(format!("{} 返回格式无效", source.name()));
    };
    let plan = send_json_get(&agent, &format!("{api}/api/v2/user/plan"), &headers)
        .ok()
        .filter(|(s, _, _)| (200..300).contains(s))
        .and_then(|(_, b, _)| parse_json_loose(&b))
        .and_then(|v| v["plan_tier_name"].as_str().map(str::to_owned))
        .unwrap_or_default();

    if usage["displayMode"].as_str() != Some("qoder") {
        return FetchOutcome::err(format!("暂不支持该 {} 账户类型（企业版布局）", source.name()));
    }
    let qu = &usage["qoderUsage"];
    let mut metrics = Vec::new();
    for (field, label) in [
        ("credits", "积分额度"),
        ("planCredits", "套餐积分"),
        ("addonCredits", "加油包积分"),
    ] {
        let node = if qu[field].is_object() { &qu[field] } else { continue };
        let total = num_f64(&node["total"]).unwrap_or(0.0);
        let used = num_f64(&node["used"]).unwrap_or(0.0);
        if total > 0.0 {
            let mut m = UsageMetric::count(field, label, used.max(0.0), total, "积分");
            m.reset_at = parse_datetime_secs(&node["resetAt"]);
            metrics.push(m);
        }
    }
    if metrics.is_empty() {
        if let Some(rem) = num_f64(&qu["remaining"]).or_else(|| num_f64(&qu["totalRemaining"])) {
            metrics.push(UsageMetric::balance("qoder", "剩余积分", rem, None, ""));
            metrics[0].unit = "积分".into();
        }
    }
    if metrics.is_empty() {
        return FetchOutcome::err(format!("{} 未返回可读积分", source.name()));
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source.name().to_owned(),
    })
}

// ============================================================================
// QwenWork & 千问办公 (QwenWorkCN)
// ============================================================================

pub fn fetch_qwen_work(source: BrimSource) -> FetchOutcome {
    let china = source == BrimSource::QwenWorkCn;
    let folder = if china { "QwenWorkCN" } else { "QwenWork" };
    let default_api = if china {
        "https://gateway.qwenwork.cn"
    } else {
        "https://gateway.qwenwork.ai"
    };
    let Some(roaming) = appdata_roaming() else {
        return FetchOutcome::err("未找到 QwenWork 数据目录");
    };
    let dir = roaming.join(folder);
    let auth_file = dir.join("auth-v2.dat");
    let Ok(enc) = std::fs::read(&auth_file) else {
        return FetchOutcome::err(format!("请先登录 {} 桌面版", source.name()));
    };
    let Ok(plain) = decrypt_chromium_utf8(&dir.join("Local State"), &enc) else {
        return FetchOutcome::err(format!("无法解密 {} 登录凭据", source.name()));
    };
    let Ok(auth) = serde_json::from_str::<serde_json::Value>(&plain) else {
        return FetchOutcome::err(format!("{} 登录凭据无法解析", source.name()));
    };
    let token = auth["token"].as_str().unwrap_or_default().trim().to_owned();
    if token.is_empty() {
        return FetchOutcome::err(format!("请先登录 {}", source.name()));
    }
    let api = auth["endpoints"]["apiOrigin"]
        .as_str()
        .filter(|s| s.starts_with("https://"))
        .unwrap_or(default_api)
        .trim_end_matches('/')
        .to_owned();
    let agent = http_agent();
    let bearer = format!("Bearer {token}");
    let headers = [("Authorization", bearer.as_str())];

    let ctx_url = format!("{api}/api/v1/adapter/user/account-context?include=user,plan,quota");
    let (status, body, retry) = match send_json_get(&agent, &ctx_url, &headers) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err(format!("{} 登录已过期，请在桌面版重新登录", source.name()));
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(ctx_doc) = parse_json_loose(&body) else {
        return FetchOutcome::err(format!("{} 返回格式无效", source.name()));
    };
    let ctx_data = if ctx_doc["data"].is_object() {
        &ctx_doc["data"]
    } else {
        &ctx_doc
    };
    let plan = ctx_data["plan"]["name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let mut metrics = Vec::new();

    if let Ok((200, wbody, _)) = send_json_get(&agent, &format!("{api}/api/v1/adapter/user/wallets"), &headers) {
        if let Some(wjson) = parse_json_loose(&wbody) {
            let wd = if wjson["data"].is_object() { &wjson["data"] } else { &wjson };
            let exp_soon = wd["expiring_soon"]["wallets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| parse_datetime_secs(&w["valid_to"]))
                .min();
            for (key, id, label) in [
                ("daily_credits", "daily", "每日积分"),
                ("monthly_credits", "monthly", "每月积分"),
                ("longterm_credits", "longterm", "长期积分"),
            ] {
                if let Some(amt) = num_f64(&wd[key]["total_balance"]).filter(|&v| v > 0.0) {
                    let mut m = UsageMetric::balance(id, label, amt, None, "");
                    m.unit = "积分".into();
                    if id != "longterm" {
                        m.expires_at = exp_soon;
                    }
                    metrics.push(m);
                }
            }
        }
    }

    if metrics.is_empty() {
        if let Some(left) = num_f64(&ctx_data["quota"]["remaining"])
            .or_else(|| num_f64(&ctx_data["quota"]["credits"]))
            .or_else(|| num_f64(&ctx_data["quota"]["balance"]))
        {
            let mut m = UsageMetric::balance("credits", "剩余积分", left, None, "");
            m.unit = "积分".into();
            metrics.push(m);
        }
    }
    if metrics.is_empty() {
        return FetchOutcome::err(format!("{} 当前没有可显示的积分", source.name()));
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source.name().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::{SecureRandom, SystemRandom};
    use serde_json::json;

    #[cfg(windows)]
    fn encrypt_aes_cbc_pkcs7_test(key: &[u8], iv16: &[u8], plain: &[u8]) -> Vec<u8> {
        use windows::Win32::Security::Cryptography::{
            BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptEncrypt,
            BCryptGenerateSymmetricKey, BCryptOpenAlgorithmProvider, BCryptSetProperty,
            BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE, BCRYPT_BLOCK_PADDING, BCRYPT_CHAINING_MODE,
            BCRYPT_CHAIN_MODE_CBC, BCRYPT_HANDLE, BCRYPT_KEY_HANDLE,
        };
        unsafe {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, None, Default::default())
                .ok()
                .unwrap();
            let mode_wide: Vec<u16> = BCRYPT_CHAIN_MODE_CBC
                .as_wide()
                .iter()
                .copied()
                .chain(Some(0))
                .collect();
            let mode_bytes: &[u8] = std::slice::from_raw_parts(
                mode_wide.as_ptr().cast::<u8>(),
                mode_wide.len() * std::mem::size_of::<u16>(),
            );
            BCryptSetProperty(BCRYPT_HANDLE(alg.0), BCRYPT_CHAINING_MODE, mode_bytes, 0)
                .ok()
                .unwrap();
            let mut kh = BCRYPT_KEY_HANDLE::default();
            BCryptGenerateSymmetricKey(alg, &mut kh, None, key, 0)
                .ok()
                .unwrap();
            let mut iv = [0u8; 16];
            iv.copy_from_slice(iv16);
            let mut out = vec![0u8; plain.len() + 32];
            let mut written = 0u32;
            BCryptEncrypt(
                kh,
                Some(plain),
                None,
                Some(&mut iv),
                Some(&mut out),
                &mut written,
                BCRYPT_BLOCK_PADDING,
            )
            .ok()
            .unwrap();
            let _ = BCryptDestroyKey(kh);
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            out.truncate(written as usize);
            out
        }
    }

    #[cfg(windows)]
    #[test]
    fn trae_byte_crypto_round_trips() {
        let payload = br#"{"token":"tok-123","apiHost":"https://api.trae.cn"}"#;
        let mut salt = [0u8; 32];
        SystemRandom::new().fill(&mut salt).unwrap();
        let mut buf = [0u8; 128];
        buf[..64].copy_from_slice(digest::digest(&digest::SHA512, &salt).as_ref());
        for i in 0..64 {
            buf[64 + i] = TRAE_OPE[i] ^ TRAE_APE[i];
        }
        let derived_digest = digest::digest(&digest::SHA512, &buf);
        let derived = derived_digest.as_ref();
        let mut plain = Vec::with_capacity(64 + payload.len());
        plain.extend_from_slice(digest::digest(&digest::SHA512, payload).as_ref());
        plain.extend_from_slice(payload);
        let cipher = encrypt_aes_cbc_pkcs7_test(&derived[..16], &derived[16..32], &plain);
        let mut out = Vec::new();
        out.extend_from_slice(&TRAE_HEADER_STD);
        out.extend_from_slice(&salt);
        out.extend_from_slice(&cipher);
        let b64 = base64::engine::general_purpose::STANDARD.encode(out);
        let dec = decrypt_trae_auth(&b64).expect("decrypted");
        assert!(dec.contains("tok-123"));
    }

    #[test]
    fn zcode_dsh_claude_codex_antigravity_cursor_parsers_work() {
        let claude = parse_claude_usage(&json!({
            "five_hour": { "utilization": 18.5, "resets_at": "2099-01-01T00:00:00Z" },
            "seven_day": { "utilization": 42.0 },
            "seven_day_sonnet": { "utilization": 11.0 }
        }));
        assert_eq!(claude.len(), 3);
        assert_eq!(claude[2].label, "Sonnet · 每周");

        let codex = parse_codex_usage(
            &json!({
                "rate_limit": {
                    "primary_window": { "used_percent": 25.0, "limit_window_seconds": 18000 }
                }
            }),
            1_700_000_000,
        );
        assert_eq!(codex[0].label, "5 小时额度");

        let ag = parse_antigravity_rpc(&json!({
            "response": {
                "groups": [{ "displayName": "Gemini", "buckets": [{ "remainingFraction": 0.75, "windowSize": "5h" }] }]
            }
        }));
        assert_eq!(ag[0].used_percent(), Some(25.0));

        let cur = parse_cursor_usage(
            &json!({
                "individualUsage": { "plan": { "autoPercentUsed": 15.0, "apiPercentUsed": 35.0 } }
            }),
            false,
        );
        assert_eq!(cur.len(), 2);

        let dsh = parse_dsh_summary(&json!({
            "code": 0,
            "data": { "biz_code": 0, "biz_data": {
                "normal_wallets": [{ "currency": "CNY", "balance": "10.00" }],
                "bonus_wallets": [{ "currency": "CNY", "balance": "5.00" }],
                "total_costs": [{ "currency": "CNY", "amount": "1.23" }]
            } }
        }))
        .unwrap();
        assert_eq!(dsh[0].amount, Some(15.0));
        assert_eq!(dsh[2].amount, Some(1.23));
    }
}
