//! BrimDeck 云端与 CLI/浏览器账号类 AI 额度读取器：
//! - Kimi (`Kimi` / `KimiApi` / `KimiPlatform`)
//! - OpenCode (`OpenCode` / `OpenCodeGo`)
//! - CodeAgent (`CodeAgent`, DPAPI + `CreditHours`/`CreditPeriod`)
//! - Command Code (`CommandCode` / `CommandCodeApi`)
//! - WorkBuddy (`WorkBuddy` / `WorkBuddyAi`, 含 Token 续期与 `KindTimes`)
//! - Xiaomi MiMo (`MiMo` / `MiMoLinked` / `MiMoApi` / `MiMoTokenPlan`)
//! - Qianwen / QwenCloud (`Qianwen` / `QwenCloud`, `DataV2`/`BssOpenAPI-V3`)
//! - Doubao / Dola (`Doubao` / `Dola`, 个人/团队/企业订阅与额度包)

use crate::crypto_win::dpapi_unprotect;
use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{
    CreditHours, CreditPeriod, MetricKind, ProviderResult, UsageMetric, now_epoch_secs,
    parse_datetime_secs,
};
use crate::quota_brim::providers::{
    FetchOutcome, decode_obfuscated_ascii, http_agent, jwt_claim_sub, num_f64, parse_json_loose,
    send_json_get, send_json_post,
};
use crate::quota_brim::vault::{
    EntrySecrets, codeagent_home, env_dir, kimi_home, mimo_data_dir, opencode_data_dir, user_home,
};
use crate::winsqlite::SqliteDb;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use ring::digest;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;

// ============================================================================
// Kimi (Kimi Code CLI / Kimi Code API / Kimi Open Platform)
// ============================================================================

const KIMI_DEFAULT_BASE: &str = "https://api.kimi.com/coding/v1";
const KIMI_GLOBAL_BASE: &str = "https://api.kimi.ai/coding/v1";
const KIMI_DEFAULT_OAUTH: &str = "https://auth.kimi.com";
const KIMI_PLATFORM_CHINA: &str = "https://api.moonshot.cn";
const KIMI_PLATFORM_GLOBAL: &str = "https://api.moonshot.ai";

pub fn fetch_kimi(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let agent = http_agent();
    match source {
        BrimSource::KimiPlatform => fetch_kimi_platform(&agent, secrets),
        BrimSource::KimiApi => fetch_kimi_api(&agent, secrets),
        _ => fetch_kimi_local(&agent),
    }
}

fn fetch_kimi_api(agent: &ureq::Agent, secrets: &EntrySecrets) -> FetchOutcome {
    let key = secrets.api_key.trim();
    if key.is_empty() {
        return FetchOutcome::err("请在设置中填写 Kimi Code API 密钥。");
    }
    let auth = format!("Bearer {key}");
    let mut base = KIMI_DEFAULT_BASE;
    let mut resp = send_json_get(
        agent,
        &format!("{base}/usages"),
        &[("Authorization", &auth)],
    );
    if let Ok((401, _, _)) = resp {
        base = KIMI_GLOBAL_BASE;
        resp = send_json_get(
            agent,
            &format!("{base}/usages"),
            &[("Authorization", &auth)],
        );
    }
    let (status, body, retry) = match resp {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 401 {
        return FetchOutcome::err(
            "Kimi Code 拒绝了这个 API 密钥，请确认它是在 Kimi Code 控制台创建的密钥（sk-kimi-…），且未被删除。",
        );
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("Kimi Code 返回的额度无法识别。");
    };
    let me = send_json_get(agent, &format!("{base}/me"), &[("Authorization", &auth)])
        .ok()
        .filter(|(s, _, _)| (200..300).contains(s))
        .and_then(|(_, b, _)| parse_json_loose(&b))
        .unwrap_or(serde_json::Value::Null);
    let global = kimi_global_region(&me).unwrap_or(base == KIMI_GLOBAL_BASE);
    let metrics = parse_kimi_usages(&root, if global { "USD" } else { "CNY" });
    if metrics.is_empty() {
        return FetchOutcome::err("这个密钥所属的账户没有 Kimi Code 会员套餐额度。");
    }
    let plan = parse_kimi_plan(&me);
    let src = if global {
        "Kimi Code API · kimi.ai"
    } else {
        "Kimi Code API · kimi.com"
    };
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan,
        scope: "plan".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: src.into(),
    })
}

fn fetch_kimi_platform(agent: &ureq::Agent, secrets: &EntrySecrets) -> FetchOutcome {
    let key = secrets.api_key.trim();
    if key.is_empty() {
        return FetchOutcome::err("请在设置中填写 Kimi 开放平台 API 密钥。");
    }
    let auth = format!("Bearer {key}");
    let mut global = false;
    let mut resp = send_json_get(
        agent,
        &format!("{KIMI_PLATFORM_CHINA}/v1/users/me/balance"),
        &[("Authorization", &auth)],
    );
    if let Ok((401, _, _)) = resp {
        global = true;
        resp = send_json_get(
            agent,
            &format!("{KIMI_PLATFORM_GLOBAL}/v1/users/me/balance"),
            &[("Authorization", &auth)],
        );
    }
    let (status, body, retry) = match resp {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 401 {
        return FetchOutcome::err(
            "Kimi 开放平台拒绝了这个 API 密钥，请确认来自 platform.kimi.com / platform.kimi.ai；sk-kimi-… 密钥请选择 Kimi Code API。",
        );
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("Kimi 开放平台返回的余额无法识别。");
    };
    match parse_kimi_platform_balance(&root, if global { "USD" } else { "CNY" }) {
        Ok((metrics, available)) => FetchOutcome::ok(ProviderResult {
            metrics,
            plan: String::new(),
            scope: "account".into(),
            details: BTreeMap::new(),
            warnings: if available {
                Vec::new()
            } else {
                vec!["余额不足，Kimi 开放平台暂时无法调用。".into()]
            },
            memory: None,
            source: if global {
                "Kimi 开放平台 · kimi.ai".into()
            } else {
                "Kimi 开放平台 · kimi.com".into()
            },
        }),
        Err(e) => FetchOutcome::err(e),
    }
}

fn fetch_kimi_local(agent: &ureq::Agent) -> FetchOutcome {
    let mut homes = Vec::new();
    if let Some(kh) = kimi_home() {
        homes.push(kh);
    }
    if let Some(h) = user_home() {
        homes.push(h.join(".kimi"));
        homes.push(h.join(".kimi-code"));
    }
    let mut chosen: Option<(String, String, bool)> = None;
    for home in homes {
        let (cred_name, base_url, global) = resolve_kimi_service(&home);
        let cred_path = home.join("credentials").join(format!("{cred_name}.json"));
        let Ok(raw) = std::fs::read_to_string(&cred_path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let token = v["access_token"].as_str().unwrap_or_default().trim().to_owned();
        if !token.is_empty() {
            chosen = Some((token, base_url, global));
            break;
        }
    }
    let Some((token, base, global)) = chosen else {
        return FetchOutcome::err("请先登录 Kimi Code");
    };
    let auth = format!("Bearer {token}");
    let (status, body, retry) = match send_json_get(
        agent,
        &format!("{base}/usages"),
        &[("Authorization", &auth)],
    ) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 402 {
        return FetchOutcome::err("未订阅 Kimi Code 套餐");
    }
    if status == 401 {
        return FetchOutcome::err("Kimi Code 登录已失效，请在 Kimi Code 中重新登录");
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("Kimi Code 返回的额度无法识别");
    };
    let me = send_json_get(agent, &format!("{base}/me"), &[("Authorization", &auth)])
        .ok()
        .filter(|(s, _, _)| (200..300).contains(s))
        .and_then(|(_, b, _)| parse_json_loose(&b))
        .unwrap_or(serde_json::Value::Null);
    let is_global = kimi_global_region(&me).unwrap_or(global);
    let metrics = parse_kimi_usages(&root, if is_global { "USD" } else { "CNY" });
    if metrics.is_empty() {
        return FetchOutcome::err("未订阅 Kimi Code 套餐");
    }
    let _ = jwt_claim_sub(&token);
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan: parse_kimi_plan(&me),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: if is_global {
            "Kimi Code · kimi.ai".into()
        } else {
            "Kimi Code · kimi.com".into()
        },
    })
}

fn resolve_kimi_service(home: &PathBuf) -> (String, String, bool) {
    let mut base = std::env::var("KIMI_CODE_BASE_URL")
        .ok()
        .filter(|s| s.starts_with("https://"))
        .unwrap_or_else(|| KIMI_DEFAULT_BASE.to_owned());
    let mut oauth_host = std::env::var("KIMI_CODE_OAUTH_HOST")
        .or_else(|_| std::env::var("KIMI_OAUTH_HOST"))
        .ok()
        .filter(|s| !s.is_empty());
    let mut cred_key: Option<String> = None;

    if let Ok(toml_raw) = std::fs::read_to_string(home.join("config.toml")) {
        if let Some(cfg_base) = extract_toml_string(&toml_raw, "base_url") {
            if cfg_base.starts_with("https://") {
                base = cfg_base.trim_end_matches('/').to_owned();
            }
        }
        if let Some(k) = extract_toml_string(&toml_raw, "key") {
            cred_key = Some(k);
        }
        if let Some(oh) = extract_toml_string(&toml_raw, "oauth_host")
            .or_else(|| extract_toml_string(&toml_raw, "oauthHost"))
        {
            oauth_host = Some(oh);
        }
    }

    let base_clean = base.trim_end_matches('/').to_owned();
    let oauth_clean = oauth_host
        .as_deref()
        .unwrap_or(KIMI_DEFAULT_OAUTH)
        .trim_end_matches('/');
    let cred_name = cred_key.unwrap_or_else(|| {
        if oauth_clean == KIMI_DEFAULT_OAUTH && base_clean == KIMI_DEFAULT_BASE {
            "kimi-code".to_owned()
        } else {
            let payload = format!(r#"{{"oauthHost":"{oauth_clean}","baseUrl":"{base_clean}"}}"#);
            let hash = digest::digest(&digest::SHA256, payload.as_bytes());
            let hex: String = hash.as_ref().iter().take(8).map(|b| format!("{b:02x}")).collect();
            format!("kimi-code-env-{hex}")
        }
    });
    let mut global = base_clean.contains("kimi.ai");
    if let Some(oh) = oauth_host.as_deref() {
        if oh.contains("kimi.ai") {
            global = true;
        } else if oh.contains("kimi.com") {
            global = false;
        }
    } else if !base_clean.contains("kimi.ai") {
        if let Ok(marker) = std::fs::read_to_string(home.join("region")) {
            match marker.trim() {
                "global" => global = true,
                "mainland-cn" => global = false,
                _ => {}
            }
        }
    }
    (cred_name, base_clean, global)
}

fn extract_toml_string(toml: &str, key_name: &str) -> Option<String> {
    for raw in toml.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim().trim_matches('"').trim_matches('\'') == key_name {
            let trimmed = v.trim();
            if (trimmed.starts_with('"') && trimmed.ends_with('"'))
                || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
            {
                return Some(trimmed[1..trimmed.len() - 1].to_owned());
            }
        }
    }
    None
}

fn kimi_global_region(me: &serde_json::Value) -> Option<bool> {
    let reg = me["region"]
        .as_str()
        .or_else(|| me["data"]["region"].as_str())
        .unwrap_or_default()
        .trim();
    if reg.eq_ignore_ascii_case("REGION_CN") {
        return Some(false);
    }
    if reg.starts_with("REGION_") {
        return Some(true);
    }
    let low = reg.to_ascii_lowercase();
    if low.contains("global") || low.contains("intl") || low == "oversea" {
        Some(true)
    } else if low == "cn" || low == "china" {
        Some(false)
    } else {
        None
    }
}

fn parse_kimi_plan(me: &serde_json::Value) -> String {
    let name = me["user_level_name"]
        .as_str()
        .or_else(|| me["membership"]["level"].as_str())
        .unwrap_or_default()
        .trim();
    if name.len() <= 40 {
        name.to_owned()
    } else {
        String::new()
    }
}

pub fn parse_kimi_usages(root: &serde_json::Value, currency: &str) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    let usages = &root["usages"];
    if usages.is_object() {
        for (key, label, minutes) in [
            ("limit_5h", "5 小时额度", Some(300u32)),
            ("limit_7d", "每周额度", Some(10080u32)),
            ("limit_month_total", "每月额度", Some(43200u32)),
        ] {
            let w = &usages[key];
            let Some(ratio) = num_f64(&w["used_ratio"]) else {
                continue;
            };
            let mut m = UsageMetric::percent(key, label, ratio * 100.0);
            m.window = minutes;
            m.reset_at = parse_datetime_secs(&w["reset_time"]);
            metrics.push(m);
        }
    }
    if metrics.is_empty() && root["usage"].is_object() {
        let u = &root["usage"];
        let detail = u.get("detail").unwrap_or(u);
        if let Some(lim) = num_f64(&detail["limit"]).filter(|&l| l > 0.0) {
            let used = num_f64(&detail["used"]).or_else(|| {
                num_f64(&detail["remaining"]).map(|rem| (lim - rem).max(0.0))
            });
            if let Some(uval) = used {
                let mut m = UsageMetric::percent("usage-main", "每周额度", (uval / lim * 100.0).clamp(0.0, 100.0));
                m.window = Some(10080);
                m.reset_at = parse_datetime_secs(&detail["resetTime"])
                    .or_else(|| parse_datetime_secs(&detail["reset_time"]));
                metrics.push(m);
            }
        }
    }
    if let Some(arr) = root["limits"].as_array() {
        for (i, item) in arr.iter().enumerate() {
            let detail = item.get("detail").unwrap_or(item);
            let limit = num_f64(&detail["limit"]).unwrap_or(0.0);
            let used = num_f64(&detail["used"]);
            let remaining = num_f64(&detail["remaining"]);
            let pct = if let Some(p) = num_f64(&detail["used_ratio"]).map(|r| r * 100.0) {
                p
            } else if limit > 0.0 {
                if let Some(u) = used {
                    u / limit * 100.0
                } else if let Some(rem) = remaining {
                    (limit - rem) / limit * 100.0
                } else {
                    continue;
                }
            } else {
                continue;
            };
            let dur = item["window"]["duration"].as_u64().unwrap_or(0);
            let unit = item["window"]["timeUnit"].as_str().unwrap_or_default();
            let minutes = if unit.contains("HOUR") && dur > 0 {
                Some((dur * 60) as u32)
            } else if unit.contains("DAY") && dur > 0 {
                Some((dur * 1440) as u32)
            } else if unit.contains("MINUTE") && dur > 0 {
                Some(dur as u32)
            } else {
                None
            };
            let label = match minutes {
                Some(300) => "5 小时额度".to_owned(),
                Some(10080) => "每周额度".to_owned(),
                Some(43200) => "每月额度".to_owned(),
                Some(m) if m >= 60 && m % 60 == 0 => format!("{} 小时额度", m / 60),
                _ => format!("套餐额度 {}", i + 1),
            };
            let mut m = UsageMetric::percent(format!("limit-{i}"), label, pct);
            m.window = minutes;
            m.reset_at = parse_datetime_secs(&detail["resetTime"])
                .or_else(|| parse_datetime_secs(&detail["reset_time"]));
            metrics.push(m);
        }
    }
    let bw = &root["boosterWallet"];
    let bal = &bw["balance"];
    if bal["type"].as_str() == Some("BOOSTER") {
        let fixed_amt = |v: &serde_json::Value| -> Option<f64> {
            let n = v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))?;
            Some((n / 1_000_000.0).trunc() / 100.0)
        };
        if let Some(total) = fixed_amt(&bal["amount"]).filter(|&t| t > 0.0) {
            let lim_cur = bw["monthlyChargeLimit"]["currency"].as_str().filter(|s| !s.is_empty());
            let used_cur = bw["monthlyUsed"]["currency"].as_str().filter(|s| !s.is_empty());
            let cur = lim_cur.or(used_cur).unwrap_or(currency);
            let left = fixed_amt(&bal["amountLeft"]).unwrap_or(0.0).max(0.0);
            metrics.push(UsageMetric::balance("booster", "加油包", left, Some(total), cur));
            if bw["monthlyChargeLimitEnabled"].as_bool() == Some(true) {
                if let Some(cap_c) = num_f64(&bw["monthlyChargeLimit"]["priceInCents"]).filter(|&c| c > 0.0) {
                    let used_c = num_f64(&bw["monthlyUsed"]["priceInCents"]).unwrap_or(0.0).max(0.0);
                    metrics.push(UsageMetric::spend(
                        "booster-month",
                        "本月加油包",
                        used_c / 100.0,
                        Some(cap_c / 100.0),
                        cur,
                    ));
                }
            }
        }
    }
    metrics
}

pub fn parse_kimi_platform_balance(
    root: &serde_json::Value,
    currency: &str,
) -> Result<(Vec<UsageMetric>, bool), String> {
    if root["code"].as_i64() != Some(0) {
        return Err("Kimi 开放平台返回的余额无法识别。".into());
    }
    let data = &root["data"];
    let Some(total) = num_f64(&data["available_balance"]) else {
        return Err("Kimi 开放平台返回的余额无法识别。".into());
    };
    let available = total > 0.0;
    let mut metrics = vec![UsageMetric::balance("total", "账户余额", total, None, currency)];
    if let Some(cash) = num_f64(&data["cash_balance"]) {
        metrics.push(UsageMetric::balance("cash", "现金余额", cash, None, currency));
    }
    if let Some(voucher) = num_f64(&data["voucher_balance"]) {
        metrics.push(UsageMetric::balance(
            "voucher",
            "代金券余额",
            voucher,
            None,
            currency,
        ));
    }
    Ok((metrics, available))
}

// ============================================================================
// OpenCode / OpenCode Go
// ============================================================================

const OPENCODE_DEFAULT_SERVER: &str = "https://opencode.ai/console";

pub fn fetch_opencode(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let agent = http_agent();
    if source == BrimSource::OpenCodeGo {
        let key = secrets.api_key.trim();
        if key.is_empty() {
            return FetchOutcome::err("请在设置中填写 OpenCode Console API 密钥。");
        }
        return query_opencode_go(
            &agent,
            "https://opencode.ai/zen/go/v1/usage",
            key,
            "",
            true,
        );
    }

    let Some(data_dir) = opencode_data_dir() else {
        return FetchOutcome::err("未找到 OpenCode 数据目录");
    };
    let db_path = env_dir("OPENCODE_DB")
        .map(|p| if p.is_absolute() { p } else { data_dir.join(p) })
        .unwrap_or_else(|| data_dir.join("opencode.db"));
    let Some((token, expires_at, workspace, server)) = read_opencode_credential(&db_path, &data_dir)
    else {
        return FetchOutcome::err("请先在 OpenCode 中登录 OpenCode Console");
    };
    if expires_at.is_some_and(|e| e <= now_epoch_secs()) {
        return FetchOutcome::err("OpenCode 的登录已过期，在 OpenCode 中使用一次即可续期");
    }
    let Some(usage_url) = opencode_usage_url(&server) else {
        return FetchOutcome::err("OpenCode 服务地址无效");
    };
    query_opencode_go(&agent, &usage_url, &token, &workspace, false)
}

fn read_opencode_credential(
    db_path: &PathBuf,
    data_dir: &PathBuf,
) -> Option<(String, Option<i64>, String, String)> {
    if db_path.is_file() {
        if let Ok(db) = SqliteDb::open_readonly(db_path) {
            if let Ok(rows) = db.query_rows(
                "SELECT value FROM credential WHERE active = 1 AND integration_id = 'opencode' ORDER BY time_updated DESC",
                &[],
            ) {
                for row in rows {
                    if let Some(raw) = row.first().and_then(|o| o.as_deref()) {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
                            let typ = v["type"].as_str().unwrap_or_default();
                            if typ == "oauth" {
                                let token = v["access"].as_str().unwrap_or_default().trim().to_owned();
                                if !token.is_empty() {
                                    let exp = parse_datetime_secs(&v["expires"]);
                                    let org = v["metadata"]["orgID"].as_str().unwrap_or_default().to_owned();
                                    let srv = v["metadata"]["server"]
                                        .as_str()
                                        .filter(|s| s.starts_with("https://"))
                                        .unwrap_or(OPENCODE_DEFAULT_SERVER)
                                        .to_owned();
                                    return Some((token, exp, org, srv));
                                }
                            } else if typ == "key" {
                                let token = v["key"].as_str().unwrap_or_default().trim().to_owned();
                                if !token.is_empty() {
                                    return Some((token, None, String::new(), OPENCODE_DEFAULT_SERVER.into()));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let auth_path = data_dir.join("auth.json");
    if let Ok(raw) = std::fs::read_to_string(&auth_path) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            for k in ["opencode-go", "opencode"] {
                if let Some(tok) = v[k]["key"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some((tok.to_owned(), None, String::new(), OPENCODE_DEFAULT_SERVER.into()));
                }
            }
        }
    }
    None
}

fn opencode_usage_url(server: &str) -> Option<String> {
    let url = url::Url::parse(server).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    let eff_host = if host.eq_ignore_ascii_case("console.opencode.ai") {
        "opencode.ai"
    } else {
        host
    };
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("https://{eff_host}{port}/zen/go/v1/usage"))
}

fn query_opencode_go(
    agent: &ureq::Agent,
    url: &str,
    token: &str,
    workspace: &str,
    by_key: bool,
) -> FetchOutcome {
    let auth = format!("Bearer {token}");
    let mut headers = vec![("Authorization", auth.as_str()), ("User-Agent", "BrimDeck/0.1")];
    if !workspace.is_empty() {
        headers.push(("x-opencode-org-id", workspace));
    }
    let (status, body, retry) = match send_json_get(agent, url, &headers) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 401 {
        return FetchOutcome::err(if by_key {
            "OpenCode 拒绝了这个 API 密钥，请确认它是在 OpenCode Console 创建的密钥（oc_sk_…），且未被撤销或过期。"
        } else {
            "OpenCode 登录已失效，请在 OpenCode 中重新登录。"
        });
    }
    if status == 403 {
        if body.contains("\"cloudflare_error\"") {
            return FetchOutcome::err("Cloudflare 暂时拦截了请求，请稍后重试。");
        }
        return FetchOutcome::err("该工作区未订阅 OpenCode Go，或密钥无权读取用量。");
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("OpenCode 返回的 Go 用量无法识别。");
    };
    let (metrics, limited) = parse_opencode_allowance(&root);
    if metrics.is_empty() {
        return FetchOutcome::err("OpenCode 返回的 Go 用量无法识别。");
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan: String::new(),
        scope: "plan".into(),
        details: BTreeMap::new(),
        warnings: if limited {
            vec!["已达到 OpenCode Go 的用量上限，重置前请求会被拒绝".into()]
        } else {
            Vec::new()
        },
        memory: None,
        source: "OpenCode Go".into(),
    })
}

pub fn parse_opencode_allowance(root: &serde_json::Value) -> (Vec<UsageMetric>, bool) {
    let mut metrics = Vec::new();
    let mut limited = false;
    let usage = &root["usage"];
    for (field, label, window) in [
        ("rolling", "5 小时额度", Some(300u32)),
        ("weekly", "每周额度", Some(10080u32)),
        ("monthly", "每月额度", None),
    ] {
        let meter = &usage[field];
        let Some(pct) = num_f64(&meter["percent"]) else {
            continue;
        };
        limited |= meter["status"].as_str() == Some("rate-limited");
        let mut m = UsageMetric::percent(field, label, pct);
        m.window = window;
        m.reset_at = parse_datetime_secs(&meter["resetsAt"]);
        metrics.push(m);
    }
    (metrics, limited)
}

// ============================================================================
// CodeAgent (DPAPI + CreditHours + CreditPeriod)
// ============================================================================

const CODEAGENT_QUOTA_URL_ENC: &str =
    "MhUcHwVHq6Th98HXy9vbqqS09ryPiZXVYWp1OW5XQ1cXMjI5ezpKDwAY5+jgu+jMxd3Lka64tayHgN6UkWgjcmpIB1kHEjU+PS0BSBsGHeTv";
const CODEAGENT_HOURS_URL_ENC: &str =
    "MhUcHwVHq6Ti68/K3sHfpqSlva3IjJ2WcSdzdHsLXEFVJWYrJDwDBBxX9Ojh+e+NwsTZyKOk+riNhN+njGphY25iTUFCWDYYNysWDg0QU/W7vvvtw8ndz++qv7K4g4WQk2Rmezl/UVhLFCkjIjBxBw8XERHv+f30zJbd2NqgoIyzhdWImpJman5GR0JAUE4iJg41MAIIGA==";

pub fn fetch_codeagent() -> FetchOutcome {
    let Some(home) = codeagent_home() else {
        return FetchOutcome::err("请先登录 CodeAgent");
    };
    let cred_path = home.join(".credentials.json");
    let Ok(raw) = std::fs::read_to_string(&cred_path) else {
        return FetchOutcome::err("请先登录 CodeAgent");
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return FetchOutcome::err("CodeAgent 凭据格式无效");
    };
    let auth = &v["idaasOAuth"];
    let Some(enc_b64) = auth["xAuthToken"].as_str().filter(|s| !s.is_empty()) else {
        return FetchOutcome::err("请先登录 CodeAgent");
    };
    let Ok(enc_bytes) = base64::engine::general_purpose::STANDARD.decode(enc_b64.trim()) else {
        return FetchOutcome::err("CodeAgent 凭据无法解码");
    };
    let Ok(plain_bytes) = dpapi_unprotect(&enc_bytes, None) else {
        return FetchOutcome::err("无法使用 DPAPI 解密 CodeAgent 登录凭据");
    };
    let token = String::from_utf8_lossy(&plain_bytes).trim().to_owned();
    if token.is_empty() {
        return FetchOutcome::err("请先登录 CodeAgent");
    }
    let exp = parse_datetime_secs(&auth["xAuthExpires"]);
    if exp.is_some_and(|e| e <= now_epoch_secs()) {
        return FetchOutcome::err("CodeAgent 登录已过期，请在 CodeAgent 中使用或重新登录");
    }
    let Some(quota_url) = decode_obfuscated_ascii(CODEAGENT_QUOTA_URL_ENC) else {
        return FetchOutcome::err("CodeAgent 接口地址解码失败");
    };
    let agent = http_agent();
    let (status, body, retry) =
        match send_json_get(&agent, &quota_url, &[("X-Auth-Token", &token)]) {
            Ok(ok) => ok,
            Err(e) => return FetchOutcome::err(e),
        };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err("CodeAgent 登录已失效，请在 CodeAgent 中重新登录");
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
        return FetchOutcome::err("CodeAgent 返回内容无效");
    };
    let hours = decode_obfuscated_ascii(CODEAGENT_HOURS_URL_ENC)
        .and_then(|u| send_json_get(&agent, &u, &[("X-Auth-Token", &token)]).ok())
        .filter(|(s, _, _)| (200..300).contains(s))
        .and_then(|(_, b, _)| parse_json_loose(&b))
        .and_then(|v| CreditHours::parse(&v));
    let metrics = parse_codeagent_quotas(&root, hours.as_ref());
    if metrics.is_empty() {
        return FetchOutcome::err("CodeAgent 没有返回额度");
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan: String::new(),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: "CodeAgent 账户".into(),
    })
}

pub fn parse_codeagent_quotas(
    root: &serde_json::Value,
    hours: Option<&CreditHours>,
) -> Vec<UsageMetric> {
    let mut result = Vec::new();
    for (field, group) in [
        ("quotas", ""),
        ("external_quotas", "外部模型"),
        ("internal_quotas", "内部模型"),
    ] {
        let mut items = root[field].as_array().cloned().unwrap_or_default();
        items.sort_by_key(|item| match item["type"].as_str().unwrap_or_default() {
            "CPM" => 0,
            "CPD_Peak" => 1,
            "CPD_Valley" => 2,
            _ => 3,
        });
        for item in items {
            let typ = item["type"].as_str().unwrap_or_default();
            let Some(total) = num_f64(&item["total_quota"]).filter(|&t| t > 0.0) else {
                continue;
            };
            let Some(used) = num_f64(&item["used_quota"]) else {
                continue;
            };
            let (name, window, period) = match typ {
                "CPM" => ("每月额度", None, None),
                "CPD_Peak" => ("忙时每日额度", Some(1440), Some(CreditPeriod::Busy)),
                "CPD_Valley" => ("闲时每日额度", Some(1440), Some(CreditPeriod::Idle)),
                other => (other, None, None),
            };
            let label = if group.is_empty() {
                name.to_owned()
            } else {
                format!("{group} · {name}")
            };
            let mut m = UsageMetric::count(
                format!("{field}:{typ}").to_ascii_lowercase(),
                label,
                used.max(0.0),
                total,
                "积分",
            );
            m.window = window;
            m.period = period;
            m.hours = hours.cloned();
            if let Some(rt) = item["reset_at"].as_str() {
                if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(rt.trim(), "%Y-%m-%d %H:%M:%S") {
                    m.reset_at = Some(naive.and_utc().timestamp() - 8 * 3600);
                }
            }
            result.push(m);
        }
    }
    result
}

// ============================================================================
// Command Code
// ============================================================================

const COMMANDCODE_API: &str = "https://api.commandcode.ai";

pub fn fetch_commandcode(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let token = if source == BrimSource::CommandCodeApi {
        secrets.api_key.trim().to_owned()
    } else {
        read_commandcode_token().unwrap_or_default()
    };
    if token.is_empty() {
        return FetchOutcome::err(if source == BrimSource::CommandCodeApi {
            "请在设置中填写 Command Code API 密钥。"
        } else {
            "请先登录 Command Code"
        });
    }
    let agent = http_agent();
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str()), ("User-Agent", "BrimDeck/0.1")];

    let (status, body, retry) = match send_json_get(&agent, &format!("{COMMANDCODE_API}/alpha/whoami"), &headers) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 401 {
        return FetchOutcome::err(if source == BrimSource::CommandCodeApi {
            "Command Code 拒绝了这个 API 密钥，请检查是否正确且未被删除。"
        } else {
            "Command Code 登录已失效，请在 Command Code 中重新登录。"
        });
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(whoami) = parse_json_loose(&body) else {
        return FetchOutcome::err("Command Code 返回的用户信息无法识别。");
    };
    let org_id = whoami["org"]["id"].as_str().unwrap_or_default();
    let org_query = if org_id.is_empty() {
        String::new()
    } else {
        format!("?orgId={}", crate::quota_brim::providers::ark::rfc3986_encode(org_id))
    };

    let fetch_opt = |path: &str| -> serde_json::Value {
        send_json_get(&agent, &format!("{COMMANDCODE_API}{path}"), &headers)
            .ok()
            .filter(|(s, _, _)| (200..300).contains(s))
            .and_then(|(_, b, _)| parse_json_loose(&b))
            .unwrap_or(serde_json::Value::Null)
    };

    let credits = fetch_opt(&format!("/alpha/credits{org_query}"));
    let sub = fetch_opt(&format!("/alpha/subscription{org_query}"));
    let summary = fetch_opt(&format!("/alpha/credits/summary{org_query}"));

    match parse_commandcode_reading(&credits, &sub, &summary) {
        Ok(mut res) => {
            res.source = source.name().to_owned();
            FetchOutcome::ok(res)
        }
        Err(e) => FetchOutcome::err(e),
    }
}

fn read_commandcode_token() -> Option<String> {
    let path = user_home()?.join(".commandcode").join("auth.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v["accessToken"]
        .as_str()
        .or_else(|| v["token"].as_str())
        .or_else(|| v["apiKey"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn parse_commandcode_reading(
    credits: &serde_json::Value,
    subscription: &serde_json::Value,
    _summary: &serde_json::Value,
) -> Result<ProviderResult, String> {
    if !credits["credits"].is_object() {
        return Err("Command Code 没有返回额度。".into());
    }
    let mut metrics = Vec::new();
    let mut warnings = Vec::new();
    let limits = &credits["windowLimits"];
    for (field, label, minutes) in [("fiveHour", "5 小时额度", 300u32), ("weekly", "每周额度", 10080u32)]
    {
        let w = &limits[field];
        let Some(cap) = num_f64(&w["cap"]).filter(|&c| c > 0.0) else {
            continue;
        };
        let used = num_f64(&w["used"]).unwrap_or(0.0).max(0.0);
        let mut m = UsageMetric::percent(field, label, used / cap * 100.0);
        m.window = Some(minutes);
        m.reset_at = parse_datetime_secs(&w["resetAt"]);
        m.note = format!("${used:.2} / ${cap:.2}");
        metrics.push(m);
        if w["exceeded"].as_bool() == Some(true) {
            warnings.push(if minutes == 300 {
                "已用完 5 小时额度，重置前只能使用额外积分".into()
            } else {
                "已用完每周额度，重置前只能使用额外积分".into()
            });
        }
    }
    let bal = &credits["credits"];
    if let (Some(total), Some(left)) = (
        num_f64(&bal["monthlyLimit"]).or_else(|| num_f64(&bal["total"])),
        num_f64(&bal["remaining"]).or_else(|| num_f64(&bal["balance"])),
    ) {
        if total > 0.0 {
            let mut m = UsageMetric::balance("extra", "额外积分", left, Some(total), "USD");
            m.reset_at = parse_datetime_secs(&bal["resetAt"]);
            metrics.push(m);
        }
    } else if let Some(left) = num_f64(&bal["remaining"]).or_else(|| num_f64(&bal["balance"])) {
        metrics.push(UsageMetric::balance("extra", "额外积分", left, None, "USD"));
    }
    if metrics.is_empty() {
        return Err("Command Code 没有返回可识别的额度。".into());
    }
    let plan = subscription["planName"]
        .as_str()
        .or_else(|| subscription["tier"].as_str())
        .or_else(|| credits["plan"].as_str())
        .unwrap_or_default()
        .trim()
        .to_owned();
    Ok(ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings,
        memory: None,
        source: String::new(),
    })
}

// ============================================================================
// WorkBuddy / WorkBuddy AI
// ============================================================================

#[derive(Clone, Copy)]
pub struct WorkBuddyEdition {
    pub source: BrimSource,
    pub name: &'static str,
    pub origin: &'static str,
    pub platform: &'static str,
    pub international: bool,
}

pub const WORKBUDDY_CHINA: WorkBuddyEdition = WorkBuddyEdition {
    source: BrimSource::WorkBuddy,
    name: "WorkBuddy",
    origin: "https://www.codebuddy.cn",
    platform: "auralsle",
    international: false,
};

pub const WORKBUDDY_INTL: WorkBuddyEdition = WorkBuddyEdition {
    source: BrimSource::WorkBuddyAi,
    name: "WorkBuddy AI",
    origin: "https://www.workbuddy.ai",
    platform: "cli",
    international: true,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkBuddySession {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    pub uid: String,
    #[serde(default)]
    pub domain: String,
}

fn workbuddy_package_kind(code: &str, international: bool) -> Option<&'static str> {
    match code {
        "TCACA_code_002_AkiJS3ZHF5"
        | "TCACA_code_005_maRGyrHhw1"
        | "TCACA_code_003_FAnt7lcmRT"
        | "TCACA_code_023_4xbGhMrE6q"
        | "TCACA_code_026_BaESVICNoi"
        | "TCACA_code_027_0FCGVA6vSa"
        | "TCACA_code_043_6oIkxT7Z0S"
        | "TCACA_code_035_ArVxJcGDsm"
        | "TCACA_code_039_KRcQj7wUat"
        | "TCACA_code_040_mi9rCYg46x" => Some("plan_base"),
        "TCACA_code_028_NtpWi0jzXs" | "TCACA_code_037_WxOD3MpI2o" => Some("plan_bonus"),
        "TCACA_code_009_0XmEQc2xOf"
        | "TCACA_code_038_OhvqZtiPKr"
        | "TCACA_code_036_lupO5WgNdG" => Some("addon"),
        "TCACA_code_007_nzdH5h4Nl0"
        | "TCACA_code_029_6wCGEWquYy"
        | "TCACA_code_030_BjSt89qTvr" => Some("benefit"),
        "TCACA_code_008_cfWoLwvjU4" => Some(if international { "benefit" } else { "plan_base" }),
        "TCACA_code_006_DbXS0lrypC" if international => Some("benefit"),
        _ => None,
    }
}

fn read_local_workbuddy_session() -> Option<WorkBuddySession> {
    let local_app_data = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    let auth_dir = PathBuf::from(local_app_data)
        .join("CodeBuddyExtension")
        .join("Data")
        .join("Public")
        .join("auth");
    for file_name in ["workbuddy-desktop-ai.info", "workbuddy-desktop.info"] {
        let path = auth_dir.join(file_name);
        if !path.is_file() || path.with_extension("info.logged-out").exists() {
            continue;
        }
        let Ok(raw) = std::fs::read(&path) else {
            continue;
        };
        let Ok(root) = serde_json::from_slice::<serde_json::Value>(&raw) else {
            continue;
        };
        if root.pointer("/account/isCurrentOneIdEnterprise") == Some(&serde_json::Value::Bool(true)) {
            continue;
        }
        let Some(uid) = root
            .pointer("/account/uid")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(access_token) = root
            .pointer("/auth/accessToken")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let refresh_token = root
            .pointer("/auth/refreshToken")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        let domain = root
            .pointer("/auth/domain")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_owned();
        return Some(WorkBuddySession {
            access_token: access_token.to_owned(),
            refresh_token,
            uid: uid.to_owned(),
            domain,
        });
    }
    None
}

pub fn fetch_workbuddy(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let ed = if source == BrimSource::WorkBuddyAi {
        WORKBUDDY_INTL
    } else {
        WORKBUDDY_CHINA
    };
    let mut from_local = false;
    let mut session = serde_json::from_str::<WorkBuddySession>(&secrets.session)
        .ok()
        .filter(|s| !s.access_token.is_empty() && !s.uid.is_empty());
    if session.is_none() && !ed.international {
        session = read_local_workbuddy_session();
        from_local = session.is_some();
    }
    let Some(mut session) = session else {
        return FetchOutcome::err(format!("请在设置中登录 {} 官网账号", ed.name));
    };
    let agent = http_agent();
    let mut updated_session = None;
    match query_workbuddy_once(&agent, ed, &session) {
        Ok(res) => FetchOutcome::ok(res),
        Err(WbErr::Rejected) => {
            if !session.refresh_token.is_empty() {
                if let Ok(renewed) = renew_workbuddy(&agent, ed, &session) {
                    updated_session = serde_json::to_string(&renewed).ok();
                    session = renewed;
                    match query_workbuddy_once(&agent, ed, &session) {
                        Ok(res) => return FetchOutcome::ok(res).with_session(updated_session),
                        Err(WbErr::Msg(m)) => return FetchOutcome::err(m).with_session(updated_session),
                        Err(WbErr::Rejected) => {}
                    }
                }
            }
            if !from_local && !ed.international {
                if let Some(local) = read_local_workbuddy_session() {
                    if let Ok(res) = query_workbuddy_once(&agent, ed, &local) {
                        let next = serde_json::to_string(&local).ok();
                        return FetchOutcome::ok(res).with_session(next);
                    }
                }
            }
            FetchOutcome::err("WorkBuddy 登录已过期，请重新登录。")
        }
        Err(WbErr::Msg(m)) => FetchOutcome::err(m),
    }
}

enum WbErr {
    Rejected,
    Msg(String),
}

fn wb_post(
    agent: &ureq::Agent,
    ed: WorkBuddyEdition,
    path: &str,
    session: &WorkBuddySession,
    body: &str,
) -> Result<serde_json::Value, WbErr> {
    let url = format!("{}{path}", ed.origin);
    let auth = format!("Bearer {}", session.access_token);
    let mut headers = vec![
        ("Authorization", auth.as_str()),
        ("X-User-Id", session.uid.as_str()),
        ("X-Client-Platform", "web"),
        ("Accept-Language", "zh"),
        ("User-Agent", "BrimDeck/1.0"),
    ];
    if !session.domain.is_empty() {
        headers.push(("X-Domain", session.domain.as_str()));
    }
    let (status, raw, _) = send_json_post(agent, &url, &headers, body).map_err(WbErr::Msg)?;
    if matches!(status, 401 | 403) {
        return Err(WbErr::Rejected);
    }
    if !(200..300).contains(&status) {
        return Err(WbErr::Msg(format!("HTTP {status}")));
    }
    parse_json_loose(&raw).ok_or_else(|| WbErr::Msg("WorkBuddy 返回数据无法解析".into()))
}

fn renew_workbuddy(
    agent: &ureq::Agent,
    ed: WorkBuddyEdition,
    session: &WorkBuddySession,
) -> Result<WorkBuddySession, String> {
    let url = format!("{}/v2/plugin/auth/token/refresh", ed.origin);
    let auth = format!("Bearer {}", session.access_token);
    let mut headers = vec![
        ("Authorization", auth.as_str()),
        ("X-Refresh-Token", session.refresh_token.as_str()),
        ("X-Auth-Refresh-Source", "plugin"),
        ("X-User-Id", session.uid.as_str()),
        ("Accept", "application/json"),
    ];
    let domain = if session.domain.is_empty() && !ed.international {
        "www.codebuddy.cn"
    } else {
        session.domain.as_str()
    };
    if !domain.is_empty() {
        headers.push(("X-Domain", domain));
    }
    let (status, raw, _) = send_json_post(agent, &url, &headers, "{}")?;
    if matches!(status, 401 | 403) {
        return Err("WorkBuddy 登录已过期，请重新登录。".into());
    }
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    let v = parse_json_loose(&raw).ok_or_else(|| "WorkBuddy 刷新返回无效".to_owned())?;
    let data = &v["data"];
    let tok = data["accessToken"].as_str().unwrap_or_default().to_owned();
    let code = v["code"].as_i64();
    if !matches!(code, Some(0) | Some(200)) || tok.is_empty() {
        return Err("WorkBuddy 刷新令牌失效，请重新登录。".into());
    }
    let rf = data["refreshToken"].as_str().unwrap_or_default();
    let dm = data["domain"].as_str().unwrap_or_default();
    Ok(WorkBuddySession {
        access_token: tok,
        refresh_token: if rf.is_empty() {
            session.refresh_token.clone()
        } else {
            rf.to_owned()
        },
        uid: session.uid.clone(),
        domain: if dm.is_empty() {
            domain.to_owned()
        } else {
            dm.to_owned()
        },
    })
}

/// 按 fly-island `workbuddy_curl.rs` 方案，使用系统自带 `System32\curl.exe`（WinSSL 指纹）
/// 调用腾讯计费网关 `https://copilot.tencent.com/v2/billing/meter/get-user-resource`，
/// 避免 rustls TLS 指纹触发网关 403 / 10085 拦截；凭据经 stdin 传入而不暴露于命令行。
fn workbuddy_curl_billing(session: &WorkBuddySession) -> Result<Vec<u8>, WbErr> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    let domain = if session.domain.trim().is_empty() {
        "www.codebuddy.cn"
    } else {
        session.domain.trim()
    };
    if [session.access_token.as_str(), session.uid.as_str(), domain]
        .into_iter()
        .any(|v| v.is_empty() || v.len() > 4096 || v.chars().any(char::is_control))
    {
        return Err(WbErr::Msg("WorkBuddy 凭据格式无效".into()));
    }

    let now_local = chrono::Local::now();
    let end_local = now_local + chrono::Duration::days(101 * 365);
    let body = serde_json::json!({
        "PageNumber": 1,
        "PageSize": 100,
        "ProductCode": "p_tcaca",
        "Status": [0, 3],
        "PackageEndTimeRangeBegin": now_local.format("%Y-%m-%d %H:%M:%S").to_string(),
        "PackageEndTimeRangeEnd": end_local.format("%Y-%m-%d %H:%M:%S").to_string(),
    })
    .to_string();

    let quote = |value: &str| value.replace('\\', "\\\\").replace('"', "\\\"");
    let config = format!(
        "url = \"https://copilot.tencent.com/v2/billing/meter/get-user-resource\"\n         request = \"POST\"\n         header = \"Authorization: Bearer {}\"\n         header = \"X-User-Id: {}\"\n         header = \"X-Domain: {}\"\n         header = \"Accept: application/json\"\n         header = \"Content-Type: application/json\"\n         data-binary = \"{}\"\n",
        quote(&session.access_token),
        quote(&session.uid),
        quote(domain),
        quote(&body),
    );

    let program = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("System32").join("curl.exe"))
        .filter(|p| p.is_file())
        .ok_or_else(|| WbErr::Msg("系统未找到 curl.exe".into()))?;

    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args([
            "--disable",
            "--config",
            "-",
            "--silent",
            "--proto",
            "=https",
            "--connect-timeout",
            "4",
            "--max-time",
            "10",
            "--max-filesize",
            "524288",
            "--write-out",
            "\n%{http_code}",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| WbErr::Msg(format!("启动 curl 失败: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let mut output = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.take(524288 + 16).read_to_end(&mut output);
    }
    let status = child
        .wait()
        .map_err(|e| WbErr::Msg(format!("等待 curl 失败: {e}")))?;
    if !status.success() {
        return Err(WbErr::Msg("请求 WorkBuddy 计费网关失败".into()));
    }
    let status_start = output
        .len()
        .checked_sub(4)
        .ok_or_else(|| WbErr::Msg("WorkBuddy 计费响应不完整".into()))?;
    if output[status_start] != b'\n' {
        return Err(WbErr::Msg("WorkBuddy 计费响应格式无效".into()));
    }
    match &output[status_start + 1..] {
        b"200" => {
            output.truncate(status_start);
            Ok(output)
        }
        b"401" | b"403" => Err(WbErr::Rejected),
        b"429" => Err(WbErr::Msg("WorkBuddy 请求频繁，稍后自动重试".into())),
        _ => Err(WbErr::Msg("WorkBuddy 计费网关返回异常状态".into())),
    }
}

/// 按 fly-island `workbuddy_official.rs::parse_usage` 聚合所有有效 (`Status == 0`) 积分资源包。
fn parse_workbuddy_official_billing(body: &[u8], source_name: &str) -> Result<ProviderResult, WbErr> {
    let payload: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| WbErr::Msg("WorkBuddy 计费响应无效".into()))?;
    if let Some(code) = payload["code"]
        .as_i64()
        .or_else(|| payload["code"].as_str().and_then(|s| s.parse().ok()))
    {
        if matches!(code, 401 | 403) {
            return Err(WbErr::Rejected);
        }
        if code == 429 {
            return Err(WbErr::Msg("WorkBuddy 请求频繁，稍后自动重试".into()));
        }
    }
    let paths: &[&[&str]] = &[
        &["data", "Accounts"],
        &["data", "data", "Accounts"],
        &["Accounts"],
        &["data", "Response", "Data", "Accounts"],
        &["data", "data", "Response", "Data", "Accounts"],
        &["Response", "Data", "Accounts"],
        &["data", "response", "data", "accounts"],
        &["response", "data", "accounts"],
    ];
    let mut accounts_opt = None;
    for path in paths {
        let mut cur = &payload;
        let mut ok = true;
        for key in *path {
            match cur.get(*key) {
                Some(next) => cur = next,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && cur.is_array() {
            accounts_opt = cur.as_array();
            break;
        }
    }
    let accounts = accounts_opt.ok_or_else(|| WbErr::Msg("WorkBuddy 未返回资源包列表".into()))?;
    let mut total = 0.0_f64;
    let mut remaining = 0.0_f64;
    let mut active = 0usize;
    for acc in accounts {
        let st = acc
            .get("Status")
            .or_else(|| acc.get("status"))
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
        if st.is_some_and(|s| s != 0) {
            continue;
        }
        let cap = acc
            .get("CycleCapacitySizePrecise")
            .or_else(|| acc.get("cycleCapacitySizePrecise"))
            .and_then(num_f64);
        let left = acc
            .get("CycleCapacityRemainPrecise")
            .or_else(|| acc.get("cycleCapacityRemainPrecise"))
            .and_then(num_f64);
        if let (Some(c), Some(l)) = (cap, left) {
            if c >= 0.0 && l >= 0.0 {
                active += 1;
                total += c;
                remaining += l.min(c);
            }
        }
    }
    if active == 0 || !total.is_finite() || !remaining.is_finite() {
        return Err(WbErr::Msg("WorkBuddy 暂无生效中的积分包".into()));
    }
    let eff_total = total.max(remaining);
    let used = (eff_total - remaining).max(0.0);
    Ok(ProviderResult {
        metrics: vec![UsageMetric::count("credits", "可用积分", used, eff_total, "积分")],
        plan: String::new(),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source_name.to_owned(),
    })
}

fn query_workbuddy_once(
    agent: &ureq::Agent,
    ed: WorkBuddyEdition,
    session: &WorkBuddySession,
) -> Result<ProviderResult, WbErr> {
    // CN 个人账号优先采用 fly-island 官方 WinSSL curl 计费网关方案
    if !ed.international {
        match workbuddy_curl_billing(session)
            .and_then(|body| parse_workbuddy_official_billing(&body, ed.name))
        {
            Ok(res) => return Ok(res),
            Err(WbErr::Rejected) => return Err(WbErr::Rejected),
            Err(_) => {}
        }
    }

    let summary = wb_post(
        agent,
        ed,
        "/billing/meter/get-user-resource-summary",
        session,
        "{}",
    )?;
    if summary["code"].as_i64() != Some(0) {
        return Err(WbErr::Msg("WorkBuddy 没有返回积分".into()));
    }
    let data = &summary["data"];
    let mut codes = Vec::new();
    for p in data["Packages"].as_array().into_iter().flatten() {
        if let Some(code) = p["PackageCode"].as_str() {
            if workbuddy_package_kind(code, ed.international).is_some()
                && !codes.iter().any(|c: &String| c == code)
            {
                codes.push(code.to_owned());
            }
        }
    }
    let times = if codes.is_empty() {
        HashMap::new()
    } else {
        fetch_workbuddy_times(agent, ed, session, &codes).unwrap_or_default()
    };
    Ok(parse_workbuddy_summary(data, &times, ed.name))
}

fn fetch_workbuddy_times(
    agent: &ureq::Agent,
    ed: WorkBuddyEdition,
    session: &WorkBuddySession,
    codes: &[String],
) -> Option<HashMap<String, (Option<i64>, Option<i64>)>> {
    let now_cst = (chrono::Utc::now() + chrono::Duration::hours(8)).format("%Y-%m-%d");
    let paid_body = serde_json::json!({
        "PageNumber": 1,
        "PageSize": 200,
        "PackageCodes": codes,
        "Status": [0, 3],
        "NeedRenewInfo": true,
    })
    .to_string();
    let free_body = serde_json::json!({
        "PageNumber": 1,
        "PageSize": 200,
        "PackageCodes": codes,
        "Status": [0, 3],
        "SlicePeriodStartTime": format!("{now_cst} 00:00:00"),
        "SlicePeriodEndTime": format!("{now_cst} 23:59:59"),
    })
    .to_string();

    let mut out: HashMap<String, (Option<i64>, Option<i64>)> = HashMap::new();
    for (path, body) in [
        ("/billing/meter/get-user-resource-paid-packages", paid_body),
        ("/billing/meter/get-user-resource-free-packages", free_body),
    ] {
        let Ok(doc) = wb_post(agent, ed, path, session, &body) else {
            continue;
        };
        for acc in doc["data"]["Accounts"].as_array().into_iter().flatten() {
            let Some(code) = acc["PackageCode"].as_str() else {
                continue;
            };
            let Some(kind) = workbuddy_package_kind(code, ed.international) else {
                continue;
            };
            let cycle_end = acc["CycleEndTime"]
                .as_str()
                .and_then(|s| chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S").ok())
                .map(|n| n.and_utc().timestamp() - 8 * 3600 + 1);
            let expires = parse_datetime_secs(&acc["DeductionEndTime"]);
            let entry = out.entry(kind.to_owned()).or_insert((None, None));
            if let Some(c) = cycle_end {
                entry.0 = Some(entry.0.map_or(c, |prev| prev.min(c)));
            }
            if let Some(e) = expires {
                entry.1 = Some(entry.1.map_or(e, |prev| prev.min(e)));
            }
        }
    }
    Some(out)
}

pub fn parse_workbuddy_summary(
    data: &serde_json::Value,
    times: &HashMap<String, (Option<i64>, Option<i64>)>,
    source_name: &str,
) -> ProviderResult {
    let mut metrics = Vec::new();
    fn add_metric(
        metrics: &mut Vec<UsageMetric>,
        times: &HashMap<String, (Option<i64>, Option<i64>)>,
        id: &str,
        label: &str,
        total: f64,
        left: f64,
    ) {
        if total <= 0.0 && left <= 0.0 {
            return;
        }
        let eff_total = total.max(left);
        let mut m = UsageMetric::count(id, label, eff_total - left, eff_total, "积分");
        if let Some((rst, exp)) = times.get(id) {
            if matches!(id, "plan_base" | "plan_bonus") {
                m.reset_at = *rst;
            }
            m.expires_at = *exp;
        }
        metrics.push(m);
    }

    if let Some(groups) = data["CreditGroups"].as_array() {
        for group in groups {
            let kind = group["Kind"].as_str().unwrap_or_default();
            let label = match kind {
                "plan_base" => "套餐积分",
                "plan_bonus" => "套餐赠送积分",
                "addon" => "购买积分",
                "benefit" => "奖励积分",
                _ => group["Name"].as_str().unwrap_or_default(),
            };
            if label.is_empty() {
                continue;
            }
            let total = num_f64(&group["CycleTotalCapacity"]).unwrap_or(0.0).max(0.0);
            let left = num_f64(&group["CycleRemainCapacity"]).unwrap_or(0.0).max(0.0);
            let id = if kind.is_empty() { label } else { kind };
            add_metric(&mut metrics, times, id, label, total, left);
        }
    }
    if metrics.is_empty() {
        if let Some(packages) = data["Packages"].as_array() {
            let mut by_kind: BTreeMap<&'static str, (f64, f64)> = BTreeMap::new();
            let mut unknown_total = 0.0_f64;
            let mut unknown_left = 0.0_f64;
            let intl = source_name.contains("AI");
            for pkg in packages {
                let left = num_f64(&pkg["CycleRemainCapacity"]).unwrap_or(0.0).max(0.0);
                let total = num_f64(&pkg["CycleTotalCapacity"])
                    .filter(|&t| t > 0.0)
                    .unwrap_or(left)
                    .max(left);
                if total <= 0.0 && left <= 0.0 {
                    continue;
                }
                let code = pkg["PackageCode"].as_str().unwrap_or_default();
                if let Some(kind) = workbuddy_package_kind(code, intl) {
                    let e = by_kind.entry(kind).or_insert((0.0, 0.0));
                    e.0 += total;
                    e.1 += left;
                } else {
                    unknown_total += total;
                    unknown_left += left;
                }
            }
            for (kind, (total, left)) in by_kind {
                let label = match kind {
                    "plan_base" => "套餐积分",
                    "plan_bonus" => "套餐赠送积分",
                    "addon" => "购买积分",
                    "benefit" => "奖励积分",
                    _ => "可用积分",
                };
                add_metric(&mut metrics, times, kind, label, total, left);
            }
            if unknown_total > 0.0 || unknown_left > 0.0 {
                add_metric(&mut metrics, times, "packages", "资源包积分", unknown_total, unknown_left);
            }
        }
    }
    if metrics.is_empty() {
        if let Some(total) = num_f64(&data["TotalCredits"]).filter(|&t| t > 0.0) {
            let remain = num_f64(&data["RemainCredits"]).unwrap_or(total);
            add_metric(&mut metrics, times, "total", "可用积分", total, remain);
        }
    }

    let plan = data["SubscriptionPackageName"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    ProviderResult {
        metrics,
        plan,
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source_name.to_owned(),
    }
}

// ============================================================================
// Xiaomi MiMo (Desktop Subscription / Linked / API / Token Plan)
// ============================================================================

const MIMO_API_SERVER: &str = "https://mimo-server-cn.xiaomimimo.com/api";
const MIMO_SIGN_IN_URL: &str = "https://mimo-server-cn.xiaomimimo.com/api/user/xiaomi/me";
const MIMO_SUBSCRIPTION_URL: &str =
    "https://mimo-server-cn.xiaomimimo.com/api/user/xiaomi/subscription/self";
const MIMO_PLATFORM_API: &str = "https://api.xiaomimimo.com";
const MIMO_TOKEN_PLAN_HOSTS: [&str; 3] = [
    "https://token-plan-cn.xiaomimimo.com",
    "https://token-plan-sgp.xiaomimimo.com",
    "https://token-plan-ams.xiaomimimo.com",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MiMoSession {
    pub cookie: String,
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub agent: String,
}

pub fn mimo_cookie_value(header: &str, name: &str) -> String {
    for part in header.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == name {
                return v.trim().to_owned();
            }
        }
    }
    String::new()
}

pub fn validate_mimo_session(session_json: &str) -> bool {
    let Ok(s) = serde_json::from_str::<MiMoSession>(session_json) else {
        return false;
    };
    if s.cookie.trim().is_empty() {
        return false;
    }
    let agent = http_agent();
    let Ok(r) = agent
        .get(MIMO_SUBSCRIPTION_URL)
        .set("Cookie", &s.cookie)
        .call()
    else {
        return false;
    };
    r.status() == 200
}

pub fn fetch_mimo(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let agent = http_agent();
    match source {
        BrimSource::MiMoApi => {
            let key = secrets.api_key.trim();
            if key.is_empty() {
                return FetchOutcome::err("请在设置中填写 Xiaomi MiMo API 密钥。");
            }
            if key.starts_with("tp-") || key.starts_with("ttp-") {
                return FetchOutcome::err("这是 Token Plan 密钥，请选择 Xiaomi MiMo Token Plan。");
            }
            fetch_mimo_platform_balance(&agent, MIMO_PLATFORM_API, key, source.name())
        }
        BrimSource::MiMoTokenPlan => {
            let key = secrets.api_key.trim();
            if key.is_empty() {
                return FetchOutcome::err("请在设置中填写 Xiaomi MiMo Token Plan 密钥。");
            }
            if !key.starts_with("tp-") && !key.starts_with("ttp-") {
                return FetchOutcome::err(
                    "这不是 Token Plan 密钥（tp-…），按量计费密钥请选择 Xiaomi MiMo API。",
                );
            }
            fetch_mimo_token_plan_any_host(&agent, key, source.name())
        }
        BrimSource::MiMoLinked => fetch_mimo_linked(&agent),
        _ => fetch_mimo_desktop_subscription(&agent, secrets),
    }
}

fn fetch_mimo_platform_balance(
    agent: &ureq::Agent,
    host: &str,
    key: &str,
    source_name: &str,
) -> FetchOutcome {
    let auth = format!("Bearer {key}");
    let (status, body, retry) = match send_json_get(
        agent,
        &format!("{host}/v1/platform/balance"),
        &[("Authorization", &auth)],
    ) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if matches!(status, 401 | 403) {
        return FetchOutcome::err("小米 MiMo 开放平台拒绝了这个 API 密钥，请确认密钥正确且未被删除。");
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("MiMo 返回的余额无法识别。");
    };
    let Ok((mut metrics, available, currency)) = parse_mimo_balance(&root) else {
        return FetchOutcome::err("MiMo 返回的余额字段缺失。");
    };
    let mut warnings = if available {
        Vec::new()
    } else {
        vec!["余额不足，小米 MiMo 开放平台暂时无法调用。".into()]
    };
    let utc = chrono::Utc::now();
    let usage_q = format!(
        "start_date={}&end_date={}",
        utc.format("%Y-%m-01"),
        utc.format("%Y-%m-%d")
    );
    if let Ok((200, ubody, _)) = send_json_get(
        agent,
        &format!("{host}/v1/platform/usage/daily?{usage_q}"),
        &[("Authorization", &auth)],
    ) {
        if let Some(ujson) = parse_json_loose(&ubody) {
            if let Some(spend) = parse_mimo_month_spend(&ujson, &currency) {
                metrics.push(spend);
            }
        }
    } else {
        warnings.push("本月扣费暂时无法读取".into());
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan: String::new(),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings,
        memory: None,
        source: source_name.to_owned(),
    })
}

fn fetch_mimo_token_plan_any_host(
    agent: &ureq::Agent,
    key: &str,
    source_name: &str,
) -> FetchOutcome {
    let auth = format!("Bearer {key}");
    for host in MIMO_TOKEN_PLAN_HOSTS {
        let Ok((status, body, retry)) = send_json_get(
            agent,
            &format!("{host}/v1/platform/token_plan"),
            &[("Authorization", &auth)],
        ) else {
            continue;
        };
        if matches!(status, 401 | 403) {
            continue;
        }
        if status == 429 {
            let mut out = FetchOutcome::err("请求频繁，稍后自动重试。");
            out.retry_after_secs = retry;
            return out;
        }
        if !(200..300).contains(&status) {
            return FetchOutcome::err(format!("HTTP {status}"));
        }
        let Some(root) = parse_json_loose(&body) else {
            return FetchOutcome::err("MiMo Token Plan 返回格式无法识别。");
        };
        let Some((plan, quota)) = parse_mimo_token_plan(&root) else {
            return FetchOutcome::err("这个密钥所属的账户没有生效中的 Token Plan。");
        };
        return FetchOutcome::ok(ProviderResult {
            metrics: vec![quota],
            plan,
            scope: "plan".into(),
            details: BTreeMap::new(),
            warnings: Vec::new(),
            memory: None,
            source: source_name.to_owned(),
        });
    }
    FetchOutcome::err("小米 MiMo 开放平台拒绝了这个 Token Plan 密钥。")
}

fn fetch_mimo_linked(agent: &ureq::Agent) -> FetchOutcome {
    let Some(dir) = mimo_data_dir() else {
        return FetchOutcome::err("未找到本机 Xiaomi MiMo / MiMo Code 配置目录");
    };
    let auth_path = dir.join("auth.json");
    let Ok(raw) = std::fs::read_to_string(&auth_path) else {
        return FetchOutcome::err("请先在 MiMo Code CLI 或 Xiaomi MiMo 桌面版中关联密钥");
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return FetchOutcome::err("MiMo auth.json 无法解析");
    };
    let mut token_plans = Vec::new();
    let mut api_keys = Vec::new();
    if let Some(obj) = v.as_object() {
        for (name, val) in obj {
            if !name.starts_with("xiaomi") || val["type"].as_str() != Some("api") {
                continue;
            }
            let key = val["key"].as_str().unwrap_or_default().trim().to_owned();
            let base = val["metadata"]["base_url"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_owned();
            if key.is_empty()
                || !base.starts_with("https://")
                || !base.contains(".xiaomimimo.com")
            {
                continue;
            }
            if base.contains("token-plan-") {
                token_plans.push((key, base));
            } else {
                api_keys.push((key, base));
            }
        }
    }
    for (k, host) in token_plans {
        let auth = format!("Bearer {k}");
        if let Ok((200, body, _)) =
            send_json_get(agent, &format!("{host}/v1/platform/token_plan"), &[("Authorization", &auth)])
        {
            if let Some(root) = parse_json_loose(&body) {
                if let Some((plan, quota)) = parse_mimo_token_plan(&root) {
                    return FetchOutcome::ok(ProviderResult {
                        metrics: vec![quota],
                        plan,
                        scope: "plan".into(),
                        details: BTreeMap::new(),
                        warnings: Vec::new(),
                        memory: None,
                        source: "Xiaomi MiMo".into(),
                    });
                }
            }
        }
    }
    for (k, host) in api_keys {
        return fetch_mimo_platform_balance(agent, &host, &k, "Xiaomi MiMo");
    }
    FetchOutcome::err("请先在 MiMo Code CLI 或 Xiaomi MiMo 桌面版中关联密钥")
}

fn fetch_mimo_desktop_subscription(agent: &ureq::Agent, secrets: &EntrySecrets) -> FetchOutcome {
    let Ok(session) = serde_json::from_str::<MiMoSession>(&secrets.session) else {
        return FetchOutcome::err("请在设置中登录小米账号");
    };
    if session.cookie.trim().is_empty() {
        return FetchOutcome::err("请在设置中登录小米账号");
    }
    let query_sub = |cookie: &str| {
        let mut req = agent.get(MIMO_SUBSCRIPTION_URL).set("Cookie", cookie);
        if !session.agent.is_empty() {
            req = req.set("User-Agent", &session.agent);
        }
        match req.call() {
            Ok(r) => Ok((r.status(), r.into_string().unwrap_or_default())),
            Err(ureq::Error::Status(s, r)) => Ok((s, r.into_string().unwrap_or_default())),
            Err(e) => Err(format!("读取 MiMo 订阅失败: {e}")),
        }
    };

    let (status, body) = match query_sub(&session.cookie) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    if status == 401 {
        if !mimo_cookie_value(&session.account, "passToken").is_empty() {
            if let Some(renewed) = renew_mimo_cookies(&session) {
                let sess_json = serde_json::to_string(&renewed).ok();
                if let Ok((200, rbody)) = query_sub(&renewed.cookie) {
                    if let Some(v) = parse_json_loose(&rbody) {
                        if let Ok((plan, quota)) = parse_mimo_subscription(&v) {
                            return FetchOutcome::ok(ProviderResult {
                                metrics: quota.into_iter().collect(),
                                plan,
                                scope: "account".into(),
                                details: BTreeMap::new(),
                                warnings: Vec::new(),
                                memory: None,
                                source: "Xiaomi MiMo 桌面订阅".into(),
                            })
                            .with_session(sess_json);
                        }
                    }
                }
            }
        }
        return FetchOutcome::err("小米账号登录已过期，请在设置中重新登录");
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(root) = parse_json_loose(&body) else {
        return FetchOutcome::err("MiMo 订阅返回格式无法识别");
    };
    match parse_mimo_subscription(&root) {
        Ok((plan, Some(quota))) => FetchOutcome::ok(ProviderResult {
            metrics: vec![quota],
            plan,
            scope: "account".into(),
            details: BTreeMap::new(),
            warnings: Vec::new(),
            memory: None,
            source: "Xiaomi MiMo 桌面订阅".into(),
        }),
        Ok((_, None)) => FetchOutcome::err("当前小米账号未开通 Xiaomi MiMo 桌面订阅"),
        Err(e) => FetchOutcome::err(e),
    }
}

fn renew_mimo_cookies(session: &MiMoSession) -> Option<MiMoSession> {
    let no_redir = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(15))
        .build();
    let r1 = no_redir.get(MIMO_SIGN_IN_URL).call();
    let loc1 = match r1 {
        Ok(r) | Err(ureq::Error::Status(_, r)) if (300..400).contains(&r.status()) => {
            r.header("location")?.to_owned()
        }
        _ => return None,
    };
    let r2 = no_redir
        .get(&loc1)
        .set("Cookie", &session.account)
        .call();
    let loc2 = match r2 {
        Ok(r) | Err(ureq::Error::Status(_, r)) if (300..400).contains(&r.status()) => {
            r.header("location")?.to_owned()
        }
        _ => return None,
    };
    let r3 = no_redir.get(&loc2).call();
    let resp3 = match r3 {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return None,
    };
    let new_cookies: Vec<String> = resp3
        .all("set-cookie")
        .into_iter()
        .filter_map(|s| s.split(';').next().map(|kv| kv.trim().to_owned()))
        .filter(|kv| kv.contains('='))
        .collect();
    if new_cookies.is_empty() {
        return None;
    }
    let _ = MIMO_API_SERVER;
    Some(MiMoSession {
        cookie: new_cookies.join("; "),
        account: session.account.clone(),
        agent: session.agent.clone(),
    })
}

pub fn parse_mimo_balance(root: &serde_json::Value) -> Result<(Vec<UsageMetric>, bool, String), String> {
    let available = root["is_available"].as_bool() != Some(false);
    let Some(info) = root["balance_infos"].as_array().and_then(|a| a.first()) else {
        return Err("balance_infos 缺失".into());
    };
    let Some(total) = num_f64(&info["total_available"]) else {
        return Err("total_available 缺失".into());
    };
    let currency = info["currency"]
        .as_str()
        .unwrap_or("CNY")
        .to_ascii_uppercase();
    let mut metrics = vec![UsageMetric::balance("total", "账户余额", total, None, &currency)];
    if let Some(cash) = num_f64(&info["cash_balance"]) {
        metrics.push(UsageMetric::balance("cash", "充值余额", cash, None, &currency));
    }
    if let Some(gift) = num_f64(&info["gift_balance"]) {
        metrics.push(UsageMetric::balance("gift", "赠送余额", gift, None, &currency));
    }
    if let Some(frozen) = num_f64(&info["frozen_balance"]).filter(|&f| f > 0.0) {
        metrics.push(UsageMetric::balance("frozen", "冻结金额", frozen, None, &currency));
    }
    Ok((metrics, available, currency))
}

pub fn parse_mimo_month_spend(root: &serde_json::Value, currency: &str) -> Option<UsageMetric> {
    let arr = root["data"].as_array()?;
    let spent: f64 = arr
        .iter()
        .filter(|d| {
            d["currency"]
                .as_str()
                .is_some_and(|c| c.eq_ignore_ascii_case(currency))
        })
        .filter_map(|d| num_f64(&d["consumed_amount"]))
        .sum();
    Some(UsageMetric::spend("month", "本月扣费", spent.max(0.0), None, currency))
}

pub fn parse_mimo_token_plan(root: &serde_json::Value) -> Option<(String, UsageMetric)> {
    let code = root["plan_code"].as_str().unwrap_or_default().trim();
    if code.is_empty() {
        return None;
    }
    let q = &root["quota"];
    let total = num_f64(&q["total_credits"]).filter(|&t| t > 0.0)?;
    let used = num_f64(&q["used_credits"])?;
    let plan = code
        .split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut ch = w.chars();
            match ch.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), ch.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut m = UsageMetric::count("token-plan", "套餐额度", used.max(0.0), total, "Credits");
    m.reset_at = parse_datetime_secs(&root["period"]["end_at"]);
    Some((plan, m))
}

pub fn parse_mimo_subscription(
    root: &serde_json::Value,
) -> Result<(String, Option<UsageMetric>), String> {
    if root["code"].as_i64() != Some(0) || !root["data"].is_object() {
        return Err("MiMo 订阅返回格式异常".into());
    }
    let cur = &root["data"]["current"];
    if !cur.is_object() {
        return Ok((String::new(), None));
    }
    let plan = match cur["planTier"].as_i64().unwrap_or(0) {
        1 => "入门".into(),
        2 => "进阶".into(),
        3 => "高阶".into(),
        4 => "尊享".into(),
        _ => cur["title"].as_str().unwrap_or_default().trim().to_owned(),
    };
    let Some(left) = num_f64(&cur["percent"]) else {
        return Ok((plan, None));
    };
    let mut m = UsageMetric::percent("weekly", "每周额度", (100.0 - left).clamp(0.0, 100.0));
    m.window = Some(10080);
    m.reset_at = parse_datetime_secs(&cur["nextResetTime"]);
    Ok((plan, Some(m)))
}

// ============================================================================
// Qianwen & QwenCloud
// ============================================================================

#[derive(Clone, Copy)]
pub struct QianwenEdition {
    pub source: BrimSource,
    pub name: &'static str,
    pub auth: &'static str,
    pub api: &'static str,
    pub region: &'static str,
    pub currency: &'static str,
    pub team_code: &'static str,
    pub personal_code: &'static str,
    pub addon_code: &'static str,
    pub china: bool,
}

pub const QIANWEN_CHINA: QianwenEdition = QianwenEdition {
    source: BrimSource::Qianwen,
    name: "千问",
    auth: "https://t.qianwenai.com",
    api: "https://cli.qianwenai.com",
    region: "cn-beijing",
    currency: "CNY",
    team_code: "sfm_tokenplanteams_dp_cn",
    personal_code: "sfm_tokenplanpersonal_dp_cn",
    addon_code: "sfm_tokenplanteamsaddon_dp_cn",
    china: true,
};

pub const QIANWEN_INTL: QianwenEdition = QianwenEdition {
    source: BrimSource::QwenCloud,
    name: "QwenCloud",
    auth: "https://t.qwencloud.com",
    api: "https://cli.qwencloud.com",
    region: "ap-southeast-1",
    currency: "USD",
    team_code: "sfm_tokenplanteams_dp_intl",
    personal_code: "sfm_tokenplanpersonal_dp_intl",
    addon_code: "sfm_tokenplanteamsaddon_dp_intl",
    china: false,
};

const QIANWEN_CS_DATA: &str = "https://cs-data.qianwenai.com/cli/api.json";
const QIANWEN_SOLO_CODE: &str = "sfm_tokenplansolo_public_cn";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QianwenSession {
    pub access_token: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub account: String,
}

pub fn fetch_qianwen(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let ed = if source == BrimSource::QwenCloud {
        QIANWEN_INTL
    } else {
        QIANWEN_CHINA
    };
    let Ok(session) = serde_json::from_str::<QianwenSession>(&secrets.session) else {
        return FetchOutcome::err(format!("请在设置中登录 {} 账号", ed.name));
    };
    if session.access_token.is_empty() {
        return FetchOutcome::err(format!("请在设置中登录 {} 账号", ed.name));
    }
    if session.expires_at.is_some_and(|e| e <= now_epoch_secs()) {
        return FetchOutcome::err(format!("{} 登录已过期，请在设置中重新登录", ed.name));
    }
    let agent = http_agent();
    let gw_call = |product: &str,
                   action: &str,
                   params: serde_json::Value,
                   version: Option<&str>|
     -> Result<serde_json::Value, String> {
        let mut payload = serde_json::json!({
            "product": product,
            "action": action,
            "region": ed.region,
            "params": params,
        });
        if let Some(ver) = version {
            payload["version"] = serde_json::Value::String(ver.to_owned());
        }
        let auth = format!("Bearer {}", session.access_token);
        let (status, raw, _) = send_json_post(
            &agent,
            &format!("{}/data/v2/api.json", ed.api),
            &[("Authorization", &auth), ("User-Agent", "BrimDeck/1.0")],
            &payload.to_string(),
        )?;
        if status == 401 {
            return Err("rejected".into());
        }
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status}"));
        }
        let doc = parse_json_loose(&raw).ok_or_else(|| "JSON 解析失败".to_owned())?;
        let code = doc["code"].as_str().unwrap_or_default();
        if matches!(code, "ConsoleNeedLogin" | "NotLogin" | "TokenExpired") {
            return Err("rejected".into());
        }
        if code != "200" {
            return Err(code.to_owned());
        }
        Ok(doc["data"].clone())
    };

    let plan_query = |code: &str, size: usize| {
        serde_json::json!({
            "Group": "tokenPlan",
            "CommodityCode": code,
            "PageNum": "1",
            "PageSize": size.to_string(),
        })
    };

    let mut metrics = Vec::new();
    let mut plans: Vec<String> = Vec::new();
    let mut warnings = Vec::new();

    // 1. Personal Token Plan
    match gw_call("BssOpenAPI-V3", "DescribeFrInstances", plan_query(ed.personal_code, 10), None) {
        Ok(data) => {
            if let Some((pname, mut m)) = parse_qianwen_instances(&data, "个人版") {
                m.id = "personal-older".into();
                plans.push(pname);
                metrics.push(m);
            }
        }
        Err(e) if e == "rejected" => {
            return FetchOutcome::err(format!("{} 登录已失效，请在设置中重新登录", ed.name));
        }
        Err(_) => warnings.push("个人版 Token Plan 暂时无法读取".into()),
    }
    if ed.china {
        if let Ok(cli_tok_data) = gw_call(
            "ModelStudioRegional",
            "GenerateCLIAccessToken",
            serde_json::json!({}),
            Some("2026-02-10"),
        ) {
            if let Some(cs_tok) = cli_tok_data["cliAccessToken"].as_str().filter(|s| !s.is_empty()) {
                let cs_call = |api: &str, body_params: serde_json::Value| -> Option<serde_json::Value> {
                    let mut p = body_params;
                    p["cornerstoneParam"] = serde_json::json!({
                        "protocol": "V2",
                        "console": "ONE_CONSOLE",
                        "productCode": "p_efm",
                        "switchUserType": 3,
                        "consoleSite": "QIANWENAI"
                    });
                    let json_param = serde_json::json!({
                        "Api": api,
                        "V": "1.0",
                        "Data": p
                    })
                    .to_string();
                    let url = format!(
                        "{QIANWEN_CS_DATA}?action=BroadScopeAspnGateway&product=sfm_bailian&api={}",
                        crate::quota_brim::providers::ark::rfc3986_encode(api)
                    );
                    let r = agent
                        .post(&url)
                        .set("Authorization", &format!("Bearer {cs_tok}"))
                        .send_form(&[("params", &json_param), ("region", ed.region)])
                        .ok()?;
                    let txt = r.into_string().ok()?;
                    let doc: serde_json::Value = serde_json::from_str(&txt).ok()?;
                    Some(doc["data"]["DataV2"]["data"]["data"].clone())
                };
                if let Some(sub) = cs_call(
                    "zeldaHttp.apikeyMgr./tokenplan/personal/api/v2/subscription",
                    serde_json::json!({ "commodityCode": QIANWEN_SOLO_CODE }),
                ) {
                    if sub.is_object() {
                        let cfg = cs_call(
                            "zeldaHttp.apikeyMgr./tokenplan/personal/api/v2/quota-config",
                            serde_json::json!({}),
                        )
                        .unwrap_or(serde_json::Value::Null);
                        let usg = cs_call(
                            "zeldaHttp.apikeyMgr./tokenplan/personal/api/v2/usage",
                            serde_json::json!({}),
                        )
                        .unwrap_or(serde_json::Value::Null);
                        if let Some((pname, m)) = parse_qianwen_solo(&sub, &cfg, &usg) {
                            plans.push(pname);
                            metrics.push(m);
                        }
                    }
                }
            }
        }
    }

    // 2. Team Token Plan & Addons
    let gray_seats = ed.china
        || gw_call("BssOpenAPI-V3", "QuerySubscriptionGray", serde_json::json!({}), None)
            .ok()
            .and_then(|v| v["IsGray"].as_bool())
            .unwrap_or(false);
    let mut team = if gray_seats {
        gw_call(
            "BssOpenAPI-V3",
            "GetSeatSubscriptionSummary",
            serde_json::json!({ "productCode": ed.team_code }),
            None,
        )
        .ok()
        .and_then(|d| parse_qianwen_seats(&d))
    } else {
        None
    };
    if team.is_none() {
        if let Ok(d) = gw_call(
            "BssOpenAPI-V3",
            "DescribeFrInstances",
            plan_query(ed.team_code, 10),
            None,
        ) {
            team = parse_qianwen_instances(&d, "团队版");
        }
    }
    if let Some((pname, m)) = team {
        plans.push(pname);
        metrics.push(m);
    }
    if let Ok(addon_doc) = gw_call(
        "BssOpenAPI-V3",
        "DescribeFrInstances",
        plan_query(ed.addon_code, 100),
        None,
    ) {
        if let Some(addon) = parse_qianwen_addons(&addon_doc) {
            metrics.push(addon);
        }
    }

    // 3. Balance (China) & Month charge
    if ed.china {
        match gw_call(
            "BssOpenAPI-V3",
            "GetFundAccountAvailableAmount",
            serde_json::json!({}),
            None,
        ) {
            Ok(d) => {
                if let Some(bal) = parse_qianwen_balance(&d, ed.currency) {
                    metrics.push(bal);
                }
            }
            Err(_) => warnings.push("账户余额暂时无法读取".into()),
        }
        let month = chrono::Utc::now().format("%Y%m").to_string();
        if let Ok(d) = gw_call(
            "BssOpenAPI-V3",
            "MaasDescribeCostAnalysis",
            serde_json::json!({
                "BizType": "MAAS_CONSUME_ANALYSIS",
                "ChargeTypes": r#"["postpaid"]"#,
                "Granularity": "MONTH",
                "TimePeriod": format!(r#"{{"Start":"{month}","End":"{month}"}}"#),
                "TopNum": "20",
                "GroupBy": r#"[{"Code":"BASE_MODEL","Type":"Dimensions"}]"#,
                "Filter": r#"{"Dimensions":[{"Code":"LINE_ITEM_CATEGORY","Values":["TaxFee"],"SelectType":"NOT"}]}"#,
            }),
            None,
        ) {
            if let Some(total) = parse_qianwen_cost_analysis(&d) {
                metrics.push(UsageMetric::spend("month", "本月扣费", total, None, ed.currency));
            }
        }
    } else {
        let now_utc = chrono::Utc::now();
        let start = now_utc.format("%Y-%m-01").to_string();
        let end = now_utc.format("%Y-%m-%d").to_string();
        if let Ok(d) = gw_call(
            "BssOpenAPI-V3",
            "MaasListConsumeSummary",
            serde_json::json!({
                "Console": "true",
                "Granularity": "DAILY",
                "ChargeTypes": r#"["postpaid"]"#,
                "StartBillingDate": start,
                "EndBillingDate": end,
                "MaxResults": "100",
                "CurrentPage": "1",
                "SortName": "BillingDate",
                "SortOrder": "DESC",
            }),
            None,
        ) {
            let total = parse_qwencloud_consume_total(&d);
            metrics.push(UsageMetric::spend("month", "本月扣费", total, None, ed.currency));
        }
    }

    if metrics.is_empty() {
        return FetchOutcome::err(if warnings.is_empty() {
            format!("{} 没有可显示的额度", ed.name)
        } else {
            warnings.join("；")
        });
    }
    FetchOutcome::ok(ProviderResult {
        metrics,
        plan: plans.join(" · "),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings,
        memory: None,
        source: ed.name.to_owned(),
    })
}

pub fn parse_qianwen_instances(data: &serde_json::Value, edition: &str) -> Option<(String, UsageMetric)> {
    let arr = data["Data"].as_array()?;
    let item = arr.iter().find(|i| {
        let st = i["Status"]["Code"]
            .as_str()
            .or_else(|| i["Status"].as_str())
            .unwrap_or_default();
        st.eq_ignore_ascii_case("valid")
    })?;
    let total = num_f64(&item["InitCapacityBaseValue"]).filter(|&v| v > 0.0)?;
    let left = if item["CapacityTypeCode"].as_str() == Some("periodMonthlyShift") {
        num_f64(&item["periodCapacityBaseValue"]).or_else(|| num_f64(&item["CurrCapacityBaseValue"]))
    } else {
        num_f64(&item["CurrCapacityBaseValue"])
    }
    .unwrap_or(0.0);
    let name = item["TemplateName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| item["CommodityName"].as_str())
        .unwrap_or(edition)
        .to_owned();
    let mut m = UsageMetric::count(
        if edition == "团队版" { "team" } else { "personal" },
        format!("{edition} · 套餐额度"),
        (total - left).max(0.0),
        total,
        "积分",
    );
    m.expires_at = parse_datetime_secs(&item["EndTime"]);
    Some((name, m))
}

pub fn parse_qianwen_solo(
    sub: &serde_json::Value,
    config: &serde_json::Value,
    usage: &serde_json::Value,
) -> Option<(String, UsageMetric)> {
    let status = sub["status"].as_str().unwrap_or_default();
    if !status.is_empty() && !status.eq_ignore_ascii_case("VALID") {
        return None;
    }
    let spec = sub["specCode"].as_str().unwrap_or_default();
    let name = match spec.to_ascii_lowercase().as_str() {
        "lite" => "Lite".to_owned(),
        "essential" => "Essential".to_owned(),
        "standard" => "Standard".to_owned(),
        "pro" => "Pro".to_owned(),
        _ => spec.to_owned(),
    };
    let (label, ratio, reset) = if let Some(r) = num_f64(&usage["per1MonthPercentage"]) {
        ("每月额度", r, parse_datetime_secs(&usage["per1MonthResetTime"]))
    } else if let Some(r) = num_f64(&usage["per1WeekPercentage"]) {
        ("每周额度", r, parse_datetime_secs(&usage["per1WeekResetTime"]))
    } else {
        ("每月额度", 0.0, None)
    };
    let credits = &config[spec];
    let total = if label == "每周额度" {
        num_f64(&credits["weekly"]).or_else(|| num_f64(&credits["monthly"]))
    } else {
        num_f64(&credits["monthly"]).or_else(|| num_f64(&credits["weekly"]))
    };
    let full = format!("个人版 · {label}");
    let mut m = match total.filter(|&t| t > 0.0) {
        Some(t) => UsageMetric::count("personal", full, (t * ratio).round(), t, "积分"),
        None => UsageMetric::percent("personal", full, ratio * 100.0),
    };
    m.reset_at = reset;
    m.expires_at = parse_datetime_secs(&sub["endTime"]);
    Some((name, m))
}

pub fn parse_qianwen_seats(data: &serde_json::Value) -> Option<(String, UsageMetric)> {
    let root = if data["Data"].is_object() { &data["Data"] } else { data };
    let mut total = 0.0;
    let mut left = 0.0;
    let mut reset: Option<i64> = None;
    for group in root["SubscriptionGroupList"].as_array().into_iter().flatten() {
        let eq = group["EquityList"].as_array().and_then(|a| a.first());
        total += eq
            .and_then(|e| num_f64(&e["TotalValue"]))
            .or_else(|| num_f64(&group["TotalValue"]))
            .unwrap_or(0.0);
        left += eq
            .and_then(|e| num_f64(&e["SurplusValue"]))
            .or_else(|| num_f64(&group["SurplusValue"]))
            .unwrap_or(0.0);
        if reset.is_none() {
            reset = parse_datetime_secs(&group["NextCycleFlushTime"]);
        }
    }
    if total <= 0.0 {
        return None;
    }
    let mut m = UsageMetric::count("team", "团队版 · 每月额度", (total - left).max(0.0), total, "积分");
    m.reset_at = reset;
    m.expires_at = parse_datetime_secs(&root["PeriodEnd"]).or_else(|| parse_datetime_secs(&root["EndTime"]));
    Some(("团队版".into(), m))
}

pub fn parse_qianwen_addons(data: &serde_json::Value) -> Option<UsageMetric> {
    let mut total = 0.0;
    let mut left = 0.0;
    let mut expires: Option<i64> = None;
    for item in data["Data"].as_array().into_iter().flatten() {
        let st = item["Status"]["Code"]
            .as_str()
            .or_else(|| item["Status"].as_str())
            .unwrap_or_default();
        if !st.eq_ignore_ascii_case("valid") {
            continue;
        }
        total += num_f64(&item["InitCapacityBaseValue"]).unwrap_or(0.0);
        let rem = if item["CapacityTypeCode"].as_str() == Some("periodMonthlyShift") {
            num_f64(&item["periodCapacityBaseValue"]).or_else(|| num_f64(&item["CurrCapacityBaseValue"]))
        } else {
            num_f64(&item["CurrCapacityBaseValue"])
        }
        .unwrap_or(0.0);
        left += rem;
        if let Some(e) = parse_datetime_secs(&item["EndTime"]) {
            expires = Some(expires.map_or(e, |p| p.min(e)));
        }
    }
    if total <= 0.0 {
        return None;
    }
    let mut m = UsageMetric::count("addon", "团队版 · 加油包", (total - left).max(0.0), total, "积分");
    m.expires_at = expires;
    Some(m)
}

pub fn parse_qianwen_balance(data: &serde_json::Value, currency: &str) -> Option<UsageMetric> {
    let amount = num_f64(&data["AvailableAmount"])?;
    let unit = data["Currency"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .unwrap_or_else(|| currency.to_owned());
    Some(UsageMetric::balance("balance", "账户余额", amount, None, unit))
}

pub fn parse_qianwen_cost_analysis(data: &serde_json::Value) -> Option<f64> {
    if let Some(arr) = data["GroupByTotal"].as_array() {
        return Some(arr.iter().filter_map(|g| num_f64(&g["Amount"])).sum());
    }
    num_f64(&data["CostTotals"]["Amount"])
}

pub fn parse_qwencloud_consume_total(data: &serde_json::Value) -> f64 {
    data["Data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            let cat = row["LineItemCategory"].as_str().unwrap_or_default();
            !matches!(cat, "Rounding Adjustment" | "Refund" | "Credit Adjustment")
                && !cat.to_ascii_lowercase().contains("free")
        })
        .filter_map(|row| {
            num_f64(&row["RequireAmount"])
                .or_else(|| num_f64(&row["Amount"]))
                .or_else(|| num_f64(&row["Cost"]))
                .or_else(|| num_f64(&row["ListPrice"]))
        })
        .sum()
}

// ============================================================================
// Doubao & Dola
// ============================================================================

#[derive(Clone, Copy)]
pub struct DoubaoEdition {
    pub source: BrimSource,
    pub name: &'static str,
    pub origin: &'static str,
    pub login_url: &'static str,
}

pub const DOUBAO_CHINA: DoubaoEdition = DoubaoEdition {
    source: BrimSource::Doubao,
    name: "豆包",
    origin: "https://www.doubao.com",
    login_url: "https://www.doubao.com/chat/",
};

pub const DOUBAO_INTL: DoubaoEdition = DoubaoEdition {
    source: BrimSource::Dola,
    name: "Dola",
    origin: "https://www.dola.com",
    login_url: "https://www.dola.com/chat/",
};

const DOUBAO_SUMMARY_PATH: &str = "/alice/commerce/sale/subscription/quota/summary/";
const DOUBAO_OVERVIEW_PATH: &str = "/alice/commerce/sale/subscription/overview/";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DoubaoSession {
    cookie: String,
}

const DOUBAO_SUMMARY_BODY: &str = r#"{"product_line":"membership"}"#;
const DOUBAO_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

fn doubao_i64(v: &serde_json::Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn doubao_amount(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| {
            v.as_str()
                .and_then(|s| s.replace(',', "").trim().parse::<f64>().ok())
        })
        .filter(|n| n.is_finite() && *n >= 0.0)
}

fn normalize_cookie_header(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .split_once(':')
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.trim())
        .unwrap_or(trimmed)
        .to_owned()
}

fn read_local_doubao_cookie() -> Option<String> {
    let local_app_data = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    let base = PathBuf::from(local_app_data);
    for app in ["Doubao", "DoubaoWork"] {
        let root = base.join(app).join("User Data");
        let local_state = root.join("Local State");
        if !local_state.is_file() {
            continue;
        }
        let profile = std::fs::read(&local_state)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| {
                v.pointer("/profile/last_used")
                    .and_then(|p| p.as_str())
                    .map(str::to_owned)
            })
            .filter(|p| !p.is_empty() && !p.contains(['/', '\\', ':']) && p != "." && p != "..")
            .unwrap_or_else(|| "Default".to_owned());
        let cookie_db = [
            root.join(&profile).join("Network").join("Cookies"),
            root.join(&profile).join("Cookies"),
            root.join("Default").join("Network").join("Cookies"),
            root.join("Default").join("Cookies"),
        ]
        .into_iter()
        .find(|p| p.is_file());
        let Some(cookie_db) = cookie_db else {
            continue;
        };
        let snap = std::env::temp_dir().join(format!(
            "auralsle-doubao-cookies-{}-{}.db",
            std::process::id(),
            app
        ));
        if std::fs::copy(&cookie_db, &snap).is_err() {
            continue;
        }
        let mut pairs: BTreeMap<String, String> = BTreeMap::new();
        if let Ok(db) = SqliteDb::open_readonly(&snap) {
            if let Ok(rows) = db.query_blobs(
                "SELECT host_key, name, value, encrypted_value FROM cookies WHERE host_key LIKE '%doubao.com'",
                &[],
            ) {
                for row in rows {
                    let host = row
                        .first()
                        .and_then(|c| c.as_ref())
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                        .unwrap_or_default();
                    if !matches!(
                        host.as_str(),
                        ".doubao.com" | "www.doubao.com" | ".www.doubao.com" | "doubao.com"
                    ) {
                        continue;
                    }
                    let name = row
                        .get(1)
                        .and_then(|c| c.as_ref())
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                        .unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let plain = row
                        .get(2)
                        .and_then(|c| c.as_ref())
                        .map(|b| String::from_utf8_lossy(b).into_owned())
                        .unwrap_or_default();
                    let val = if !plain.is_empty() {
                        plain
                    } else if let Some(enc) =
                        row.get(3).and_then(|c| c.as_ref()).filter(|b| !b.is_empty())
                    {
                        match crate::crypto_win::decrypt_chromium_utf8(&local_state, enc) {
                            Ok(v) => v,
                            Err(_) => continue,
                        }
                    } else {
                        continue;
                    };
                    if !val.is_empty() && !val.contains(';') {
                        pairs.insert(name, val);
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&snap);
        if pairs.contains_key("sessionid") {
            let header = pairs
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ");
            return Some(header);
        }
    }
    None
}

fn post_doubao_summary(
    agent: &ureq::Agent,
    ed: DoubaoEdition,
    cookie: &str,
) -> Result<(u16, String, Option<u64>), String> {
    let referer = format!("{}/member/quota-management", ed.origin);
    let headers = [
        ("Cookie", cookie),
        ("Origin", ed.origin),
        ("Referer", referer.as_str()),
        ("User-Agent", DOUBAO_USER_AGENT),
    ];
    send_json_post(
        agent,
        &format!("{}{DOUBAO_SUMMARY_PATH}", ed.origin),
        &headers,
        DOUBAO_SUMMARY_BODY,
    )
}

pub fn validate_doubao_session(ed: DoubaoEdition, session_json: &str) -> bool {
    let cookie = serde_json::from_str::<DoubaoSession>(session_json)
        .map(|s| normalize_cookie_header(&s.cookie))
        .unwrap_or_else(|_| normalize_cookie_header(session_json));
    if cookie.is_empty() {
        return false;
    }
    let agent = http_agent();
    let Ok((status, raw, _)) = post_doubao_summary(&agent, ed, &cookie) else {
        return false;
    };
    status == 200
        && parse_json_loose(&raw)
            .and_then(|v| doubao_i64(&v["code"]))
            .is_some_and(|c| c == 0)
}

pub fn fetch_doubao(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let ed = if source == BrimSource::Dola {
        DOUBAO_INTL
    } else {
        DOUBAO_CHINA
    };
    let mut from_local = false;
    let mut cookie = serde_json::from_str::<DoubaoSession>(&secrets.session)
        .map(|s| normalize_cookie_header(&s.cookie))
        .unwrap_or_else(|_| normalize_cookie_header(&secrets.session));
    if cookie.is_empty() && source == BrimSource::Doubao {
        if let Some(local) = read_local_doubao_cookie() {
            cookie = local;
            from_local = true;
        }
    }
    if cookie.is_empty() {
        return FetchOutcome::err(format!("请在设置中登录 {} 账号", ed.name));
    }
    let agent = http_agent();
    let mut updated_session = None;
    let (mut status, mut body, retry) = match post_doubao_summary(&agent, ed, &cookie) {
        Ok(ok) => ok,
        Err(e) => return FetchOutcome::err(e),
    };
    let is_expired_payload = |s: u16, raw: &str| -> bool {
        matches!(s, 401 | 403)
            || parse_json_loose(raw)
                .and_then(|v| doubao_i64(&v["code"]))
                .is_some_and(|c| c == 710012001)
    };
    if !from_local && source == BrimSource::Doubao && is_expired_payload(status, &body) {
        if let Some(local) = read_local_doubao_cookie().filter(|c| c != &cookie) {
            if let Ok((s2, b2, _)) = post_doubao_summary(&agent, ed, &local) {
                if (200..300).contains(&s2) && !is_expired_payload(s2, &b2) {
                    cookie = local;
                    status = s2;
                    body = b2;
                    updated_session = serde_json::to_string(&DoubaoSession {
                        cookie: cookie.clone(),
                    })
                    .ok();
                }
            }
        }
    }
    if matches!(status, 401 | 403) {
        return FetchOutcome::err(format!("{} 登录已过期，请在设置中重新登录", ed.name));
    }
    if status == 429 {
        let mut out = FetchOutcome::err("请求频繁，稍后自动重试");
        out.retry_after_secs = retry;
        return out;
    }
    if !(200..300).contains(&status) {
        return FetchOutcome::err(format!("HTTP {status}"));
    }
    let Some(summary) = parse_json_loose(&body) else {
        return FetchOutcome::err(format!("{} 返回的额度格式无效", ed.name));
    };
    let referer = format!("{}/member/quota-management", ed.origin);
    let headers = [
        ("Cookie", cookie.as_str()),
        ("Origin", ed.origin),
        ("Referer", referer.as_str()),
        ("User-Agent", DOUBAO_USER_AGENT),
    ];
    let overview = send_json_post(
        &agent,
        &format!("{}{DOUBAO_OVERVIEW_PATH}", ed.origin),
        &headers,
        DOUBAO_SUMMARY_BODY,
    )
    .ok()
    .filter(|(s, _, _)| (200..300).contains(s))
    .and_then(|(_, b, _)| parse_json_loose(&b))
    .unwrap_or(serde_json::Value::Null);

    match parse_doubao_summary(&summary, &overview, ed.name) {
        Ok(res) => FetchOutcome::ok(res).with_session(updated_session),
        Err(e) => FetchOutcome::err(e),
    }
}

fn parse_doubao_limit_groups(
    groups: &[serde_json::Value],
    sec_key: &str,
    prefix: Option<&str>,
    sec_exhausted: bool,
) -> Vec<UsageMetric> {
    let mut out = Vec::new();
    for group in groups {
        let group_name = group["feature_group_name"].as_str().unwrap_or_default().trim();
        for item in group["window_limits"].as_array().into_iter().flatten() {
            let wtype = doubao_i64(&item["window_type"]).unwrap_or(0);
            let (wlabel, wmins) = match wtype {
                1 => ("5 小时额度", Some(300u32)),
                2 => ("每周额度", Some(10080u32)),
                3 => (
                    if group_name.is_empty() { "每月额度" } else { group_name },
                    None,
                ),
                4 => (
                    if group_name.is_empty() { "创作额度包" } else { group_name },
                    None,
                ),
                _ => continue,
            };
            let exempt = wtype == 1 && item["exemption"]["active"].as_bool().unwrap_or(false);
            let unlimited = exempt || item["unlimited"].as_bool().unwrap_or(false);
            let used_amt = doubao_amount(&item["used_amount"]);
            let total_amt = doubao_amount(&item["total_amount"]);
            let exhausted = !unlimited
                && (sec_exhausted
                    || item["usage_exhausted"].as_bool().unwrap_or(false)
                    || item["exhausted"].as_bool().unwrap_or(false));
            if !exhausted && total_amt == Some(0.0) && doubao_amount(&item["used_percent"]).is_none()
            {
                continue;
            }
            let mut used_pct = doubao_amount(&item["used_percent"])
                .or_else(|| {
                    let u = used_amt?;
                    let t = total_amt.filter(|&v| v > 0.0)?;
                    Some(u / t * 100.0)
                })
                .unwrap_or(0.0)
                .clamp(0.0, 100.0);
            if exhausted || (!unlimited && used_pct >= 100.0) {
                used_pct = 100.0;
            }
            if unlimited {
                used_pct = 0.0;
            }
            let raw_end = if wtype == 1 && exempt {
                &item["exemption"]["end_time"]
            } else {
                &item["end_time"]
            };
            let reset_at = doubao_i64(raw_end)
                .filter(|&t| t > 0)
                .map(|t| if t >= 100_000_000_000 { t / 1000 } else { t })
                .or_else(|| parse_datetime_secs(raw_end));
            let label = match prefix {
                Some(p) if !p.is_empty() => format!("{p} · {wlabel}"),
                _ if !group_name.is_empty() && wlabel != group_name => {
                    format!("{group_name} · {wlabel}")
                }
                _ => wlabel.to_owned(),
            };
            let id = format!("{sec_key}:{wtype}:{}", out.len());
            if let (Some(u), Some(t)) = (used_amt, total_amt.filter(|&v| v > 0.0)) {
                let mut m = UsageMetric::count(id, label, u.max(0.0), t.max(u), "");
                m.window = wmins;
                m.reset_at = reset_at;
                m.unlimited = unlimited;
                out.push(m);
            } else {
                let mut m = UsageMetric::percent(id, label, used_pct);
                m.window = wmins;
                m.reset_at = reset_at;
                m.unlimited = unlimited;
                out.push(m);
            }
        }
    }
    out
}

pub fn parse_doubao_summary(
    summary: &serde_json::Value,
    overview: &serde_json::Value,
    source_name: &str,
) -> Result<ProviderResult, String> {
    if let Some(code_val) = summary.get("code") {
        match doubao_i64(code_val) {
            Some(0) => {}
            Some(710012001) => {
                return Err(format!("{source_name} 登录已过期，请在设置中重新登录"));
            }
            Some(code) => {
                return Err(format!("{source_name} 额度服务返回错误（{code}）"));
            }
            None => return Err(format!("{source_name} 登录已失效或无订阅数据")),
        }
    }
    let data = &summary["data"];
    if !data.is_object() {
        return Err(format!("{source_name} 登录已失效或无订阅数据"));
    }
    let mut metrics = Vec::new();
    let mut plans = Vec::new();

    // 1. 当前豆包网页接口结构：window_limit_section / incentive_quota_section
    for (sec_key, prefix) in [
        ("window_limit_section", None),
        ("incentive_quota_section", Some("活动")),
    ] {
        if let Some(groups) = data
            .pointer(&format!("/{sec_key}/window_limit_groups"))
            .and_then(|v| v.as_array())
        {
            metrics.extend(parse_doubao_limit_groups(groups, sec_key, prefix, false));
        }
    }
    if !metrics.is_empty() {
        let sub_plan = [
            "/current_subscription/display/short_name",
            "/current_subscription/display/product_name",
        ]
        .into_iter()
        .find_map(|p| {
            data.pointer(p)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });
        if let Some(p) = sub_plan {
            let p = p.strip_prefix("豆包").map(str::trim).unwrap_or(p);
            if !p.is_empty() {
                plans.push(p.to_owned());
            }
        }
    }

    // 2. 兼容旧版 / 多账户分段结构：personal / team / enterprise
    if metrics.is_empty() {
        for (sec_key, fallback_prefix) in [
            ("personal", "个人版"),
            ("team", "团队版"),
            ("enterprise", "企业版"),
        ] {
            let sec = &data[sec_key];
            if !sec.is_object() {
                continue;
            }
            let sec_exhausted = sec["exhausted"].as_bool().unwrap_or(false);
            let Some(groups) = sec["window_limit_groups"].as_array() else {
                continue;
            };
            let sec_metrics =
                parse_doubao_limit_groups(groups, sec_key, Some(fallback_prefix), sec_exhausted);
            if !sec_metrics.is_empty() {
                let pname = ["plan_name", "planName", "subscription_name", "tier_name"]
                    .iter()
                    .filter_map(|k| {
                        overview["data"]["member_info"][k]
                            .as_str()
                            .or_else(|| sec[k].as_str())
                    })
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or(fallback_prefix);
                plans.push(pname.to_owned());
                metrics.extend(sec_metrics);
            }
        }
    }

    if metrics.is_empty() {
        return Err(format!("{source_name} 当前没有可显示的订阅或额度包"));
    }
    Ok(ProviderResult {
        metrics,
        plan: plans.join(" · "),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings: Vec::new(),
        memory: None,
        source: source_name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kimi_platform_and_usages_parse_correctly() {
        let usages = json!({
            "usages": {
                "limit_5h": { "used_ratio": 0.42, "reset_time": 1_800_000_000 },
                "limit_7d": { "used_ratio": 0.15 }
            }
        });
        let m = parse_kimi_usages(&usages, "CNY");
        assert_eq!(m.len(), 2);
        assert!((m[0].used_percent().unwrap() - 42.0).abs() < 1e-6);

        let plat = json!({
            "code": 0,
            "data": { "available_balance": 12.5, "cash_balance": 10.0, "voucher_balance": 2.5 }
        });
        let (pm, ok) = parse_kimi_platform_balance(&plat, "CNY").unwrap();
        assert!(ok);
        assert_eq!(pm[0].amount, Some(12.5));
        assert_eq!(pm[0].currency, "CNY");
    }

    #[test]
    fn opencode_codeagent_commandcode_workbuddy_mimo_doubao_qianwen_parse() {
        let oc = json!({ "usage": { "rolling": { "status": "ok", "percent": 33.5 }, "weekly": { "status": "rate-limited", "percent": 100 } } });
        let (om, limited) = parse_opencode_allowance(&oc);
        assert!(limited);
        assert_eq!(om.len(), 2);

        let cc = parse_commandcode_reading(
            &json!({
                "credits": { "monthlyLimit": 20.0, "remaining": 15.0 },
                "windowLimits": { "fiveHour": { "cap": 5.0, "used": 1.0, "exceeded": false } }
            }),
            &json!({ "planName": "Pro" }),
            &json!({}),
        )
        .unwrap();
        assert_eq!(cc.plan, "Pro");
        assert_eq!(cc.metrics.len(), 2);

        let wb = parse_workbuddy_summary(
            &json!({ "SubscriptionPackageName": "Max", "CreditGroups": [{ "Kind": "plan_base", "CycleTotalCapacity": 1000, "CycleRemainCapacity": 400 }] }),
            &HashMap::new(),
            "WorkBuddy",
        );
        assert_eq!(wb.plan, "Max");
        assert_eq!(wb.metrics[0].used, Some(600.0));

        let (mplan, mq) = parse_mimo_subscription(&json!({ "code": 0, "data": { "current": { "planTier": 3, "percent": 75 } } })).unwrap();
        assert_eq!(mplan, "高阶");
        assert_eq!(mq.unwrap().used_percent(), Some(25.0));

        let db = parse_doubao_summary(
            &json!({ "code": 0, "data": { "personal": { "window_limit_groups": [{ "feature_group_name": "对话", "window_limits": [{ "window_type": 1, "used_percent": 20 }] }] } } }),
            &json!({}),
            "豆包",
        )
        .unwrap();
        assert_eq!(db.metrics[0].used_percent(), Some(20.0));

        let qbal = parse_qianwen_balance(&json!({ "AvailableAmount": 88.5, "Currency": "CNY" }), "CNY").unwrap();
        assert_eq!(qbal.amount, Some(88.5));
    }
}
