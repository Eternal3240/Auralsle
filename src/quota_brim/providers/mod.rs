//! 原生配额读取器总调度与共享 HTTP / Redact 工具（覆盖全部 40 个 BrimDeck 配额来源）。

pub mod ark;
pub mod auth;
pub mod cloud;
pub mod local;

use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{ProviderResult, clip};
use crate::quota_brim::script::{ScriptInput, redact_secrets, run_script};
use crate::quota_brim::vault::{BrimEntry, EntrySecrets, format_now_iso};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Debug)]
pub struct FetchOutcome {
    pub result: Result<ProviderResult, String>,
    pub retry_after_secs: Option<u64>,
    pub updated_memory: Option<String>,
    pub updated_session: Option<String>,
    pub antigravity_cli_used: bool,
    pub local_quota_used: bool,
    pub logs: Vec<String>,
}

impl FetchOutcome {
    pub fn ok(res: ProviderResult) -> Self {
        let updated_memory = res.memory.clone();
        Self {
            result: Ok(res),
            retry_after_secs: None,
            updated_memory,
            updated_session: None,
            antigravity_cli_used: false,
            local_quota_used: false,
            logs: Vec::new(),
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            result: Err(msg.into()),
            retry_after_secs: None,
            updated_memory: None,
            updated_session: None,
            antigravity_cli_used: false,
            local_quota_used: false,
            logs: Vec::new(),
        }
    }

    pub fn with_session(mut self, session: Option<String>) -> Self {
        self.updated_session = session;
        self
    }

    pub fn with_flags(mut self, local_quota: bool, antigravity_cli: bool) -> Self {
        self.local_quota_used = local_quota;
        self.antigravity_cli_used = antigravity_cli;
        self
    }
}

pub fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(15))
        .user_agent("BrimDeck/1.0 AuraIsle/4.4")
        .build()
}

pub fn http_agent_short(secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(secs))
        .user_agent("BrimDeck/1.0 AuraIsle/4.4")
        .build()
}

pub fn parse_retry_after(resp: &ureq::Response) -> Option<u64> {
    resp.header("retry-after")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|s| s.clamp(1, 3600))
}

pub fn send_json_get(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<(u16, String, Option<u64>), String> {
    send_json_req(agent, "GET", url, headers, None)
}

pub fn send_json_post(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<(u16, String, Option<u64>), String> {
    send_json_req(agent, "POST", url, headers, Some(body))
}

fn send_json_req(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<(u16, String, Option<u64>), String> {
    let mut req = agent.request(method, url).set("Accept", "application/json");
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = match body {
        Some(b) => req.set("Content-Type", "application/json").send_string(b),
        None => req.call(),
    };
    let r = match resp {
        Ok(ok) => ok,
        Err(ureq::Error::Status(_code, err_resp)) => err_resp,
        Err(ureq::Error::Transport(t)) => return Err(format!("网络请求失败: {t}")),
    };
    let status = r.status();
    let retry = if status == 429 {
        parse_retry_after(&r).or(Some(60))
    } else {
        None
    };
    use std::io::Read as _;
    let mut buf = Vec::new();
    let mut reader = r.into_reader().take(4 * 1024 * 1024);
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应失败: {e}"))?;
    Ok((status, String::from_utf8_lossy(&buf).into_owned(), retry))
}

pub fn parse_json_loose(raw: &str) -> Option<serde_json::Value> {
    serde_json::from_str(raw).ok()
}

pub fn epoch_secs_from_value(v: &serde_json::Value) -> Option<i64> {
    crate::quota_brim::metrics::parse_datetime_secs(v)
}

pub fn num_f64(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite()).or_else(|| {
        v.as_str()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
    })
}

pub fn decode_obfuscated_ascii(encoded: &str) -> Option<String> {
    use base64::Engine as _;
    let mut bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    for (i, b) in bytes.iter_mut().enumerate() {
        *b ^= 0x5Au8.wrapping_add((i as u8).wrapping_mul(7));
    }
    String::from_utf8(bytes).ok()
}

pub fn jwt_claim_sub(token: &str) -> String {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || parts[1].is_empty() || parts[1].len() > 8192 {
        return String::new();
    }
    let mut b64 = parts[1].replace('-', "+").replace('_', "/");
    let pad = (4 - (b64.len() % 4)) % 4;
    for _ in 0..pad {
        b64.push('=');
    }
    use base64::Engine as _;
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return String::new();
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return String::new();
    };
    val.get("user_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| val.get("sub").and_then(|v| v.as_str()))
        .unwrap_or_default()
        .to_owned()
}

/// 分发单个条目到对应的 BrimDeck 原生实现或 `rquickjs` 脚本引擎。
pub fn fetch_entry(
    entry: &BrimEntry,
    secrets: &EntrySecrets,
    cancel: Option<Arc<AtomicBool>>,
) -> FetchOutcome {
    if entry.source.uses_embedded_script() {
        if entry.source != BrimSource::Custom && secrets.api_key.trim().is_empty() {
            return FetchOutcome::err("请在设置中填写此来源的 API 密钥。");
        }
        if entry.source.needs_site()
            && (!entry.site.trim().is_empty() || entry.source != BrimSource::Custom)
        {
            if let Err(e) = BrimSource::validate_url(&entry.site, entry.allow_http) {
                return FetchOutcome::err(e);
            }
        }
        let outcome = run_script(&ScriptInput {
            source: entry.source,
            site: entry.site.clone(),
            user_id: entry.user_id.clone(),
            allow_http: entry.allow_http,
            script: entry.script.clone(),
            secrets: secrets.clone(),
            memory: entry.memory.clone(),
            now_iso: format_now_iso(),
            cancel,
        });
        let updated_memory = outcome.result.as_ref().ok().and_then(|r| r.memory.clone());
        let status_mapped = outcome.result.map_err(|e| match outcome.failure_status {
            Some(401) if e.starts_with("HTTP ") => "站点拒绝了这个密钥，请在设置中更新。".into(),
            Some(403) if e.starts_with("HTTP ") => "站点拒绝访问，请检查密钥权限。".into(),
            Some(429) if e.starts_with("HTTP ") => "请求频繁，稍后自动重试。".into(),
            _ => clip(&redact_secrets(&e, secrets), 220),
        });
        return FetchOutcome {
            result: status_mapped,
            retry_after_secs: outcome.retry_after_secs,
            updated_memory,
            updated_session: None,
            antigravity_cli_used: false,
            local_quota_used: false,
            logs: outcome.logs,
        };
    }

    match entry.source {
        BrimSource::VolcengineArk | BrimSource::BytePlusArk => {
            ark::fetch(entry.source, secrets)
        }
        BrimSource::Claude => local::fetch_claude(entry),
        BrimSource::Codex => local::fetch_codex(),
        BrimSource::Antigravity => local::fetch_antigravity(entry),
        BrimSource::Cursor => local::fetch_cursor(),
        BrimSource::GrokBot => local::fetch_grok_bot(entry),
        BrimSource::ZCode => local::fetch_zcode(),
        BrimSource::Dsh => local::fetch_dsh(),
        BrimSource::Trae | BrimSource::TraeCn => local::fetch_trae(entry.source),
        BrimSource::Qoder | BrimSource::QoderCn => local::fetch_qoder(entry.source),
        BrimSource::QwenWork | BrimSource::QwenWorkCn => local::fetch_qwen_work(entry.source),
        BrimSource::Kimi | BrimSource::KimiApi | BrimSource::KimiPlatform => {
            cloud::fetch_kimi(entry.source, secrets)
        }
        BrimSource::OpenCode | BrimSource::OpenCodeGo => {
            cloud::fetch_opencode(entry.source, secrets)
        }
        BrimSource::CodeAgent => cloud::fetch_codeagent(),
        BrimSource::CommandCode | BrimSource::CommandCodeApi => {
            cloud::fetch_commandcode(entry.source, secrets)
        }
        BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => {
            cloud::fetch_workbuddy(entry.source, secrets)
        }
        BrimSource::MiMo | BrimSource::MiMoLinked | BrimSource::MiMoApi | BrimSource::MiMoTokenPlan => {
            cloud::fetch_mimo(entry.source, secrets)
        }
        BrimSource::Qianwen | BrimSource::QwenCloud => {
            cloud::fetch_qianwen(entry.source, secrets)
        }
        BrimSource::Doubao | BrimSource::Dola => {
            cloud::fetch_doubao(entry.source, secrets)
        }
        BrimSource::GlmChina
        | BrimSource::GlmGlobal
        | BrimSource::NewApi
        | BrimSource::Sub2Api
        | BrimSource::DeepSeek
        | BrimSource::OpenRouter
        | BrimSource::Custom => unreachable!("handled above"),
    }
}
