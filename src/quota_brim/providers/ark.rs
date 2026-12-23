//! 火山方舟 (`VolcengineArk`) 与 `BytePlus ModelArk` 完整支持：
//! - V4 HMAC-SHA256 签名（无 AWS4 前缀，精确复刻 `VolcengineArkUsage.cs`）
//! - 个人 Agent Plan / Coding Plan、团队/企业席位计划、账户余额
//! - OAuth 2.0 设备码会话刷新与凭据轮换

use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{ProviderResult, UsageMetric};
use crate::quota_brim::providers::{FetchOutcome, http_agent, num_f64};
use crate::quota_brim::vault::EntrySecrets;
use ring::{digest, hmac};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct ArkEdition {
    pub source: BrimSource,
    pub name: &'static str,
    pub region: &'static str,
    pub currency: &'static str,
    pub ark_host: &'static str,
    pub billing_host: &'static str,
    pub sign_in_origin: &'static str,
    pub sign_in_host: &'static str,
}

pub const VOLCENGINE_EDITION: ArkEdition = ArkEdition {
    source: BrimSource::VolcengineArk,
    name: "火山方舟",
    region: "cn-beijing",
    currency: "CNY",
    ark_host: "open.volcengineapi.com",
    billing_host: "billing.volcengineapi.com",
    sign_in_origin: "https://console.volcengine.com",
    sign_in_host: "console.volcengine.com",
};

pub const BYTEPLUS_EDITION: ArkEdition = ArkEdition {
    source: BrimSource::BytePlusArk,
    name: "BytePlus ModelArk",
    region: "ap-southeast-1",
    currency: "USD",
    ark_host: "open.byteplusapi.com",
    billing_host: "billing.byteplusapi.com",
    sign_in_origin: "https://console.byteplus.com",
    sign_in_host: "console.byteplus.com",
};

pub const CLIENT_ID: &str = "a54a7bb7-48e0-45f9-9430-6b4e93db1168";
pub const OAUTH_SCOPE: &str = "ark:readonly billing:readonly";
pub const DEVICE_AUTH_PATH: &str = "/oauth/device/code";
pub const TOKEN_PATH: &str = "/oauth/token";
const ARK_SERVICE: &str = "ark";
const ARK_VERSION: &str = "2024-01-01";
const BILLING_SERVICE: &str = "billing";
const BILLING_VERSION: &str = "2022-01-01";
const BILLING_RUNNING: i64 = 2;

pub fn edition_for(source: BrimSource) -> ArkEdition {
    if source == BrimSource::BytePlusArk {
        BYTEPLUS_EDITION
    } else {
        VOLCENGINE_EDITION
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArkCreds {
    pub ak: String,
    pub sk: String,
    pub session_token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArkSession {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub client_id: String,
}

impl ArkSession {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let s: Self = serde_json::from_str(trimmed).ok()?;
        if s.access_key_id.is_empty() || s.secret_access_key.is_empty() {
            return None;
        }
        Some(s)
    }

    pub fn needs_refresh(&self, now_secs: i64) -> bool {
        self.expires_at.is_some_and(|e| e - 60 <= now_secs)
    }

    pub fn to_creds(&self) -> ArkCreds {
        ArkCreds {
            ak: self.access_key_id.clone(),
            sk: self.secret_access_key.clone(),
            session_token: self.session_token.clone(),
        }
    }
}

pub fn parse_static_secret(secrets: &EntrySecrets) -> Option<ArkCreds> {
    let ak = secrets.api_key.trim();
    let sk = secrets.secret_key.trim();
    if !ak.is_empty() && !sk.is_empty() {
        return Some(ArkCreds {
            ak: ak.to_owned(),
            sk: sk.to_owned(),
            session_token: String::new(),
        });
    }
    let raw = ak;
    if raw.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
            let jak = v["ak"].as_str().unwrap_or_default().trim();
            let jsk = v["sk"].as_str().unwrap_or_default().trim();
            if !jak.is_empty() && !jsk.is_empty() {
                return Some(ArkCreds {
                    ak: jak.to_owned(),
                    sk: jsk.to_owned(),
                    session_token: String::new(),
                });
            }
        }
    }
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() == 2 {
        return Some(ArkCreds {
            ak: lines[0].to_owned(),
            sk: lines[1].to_owned(),
            session_token: String::new(),
        });
    }
    if let Some((a, b)) = raw.split_once(':') {
        let a = a.trim();
        let b = b.trim();
        if !a.is_empty() && !b.is_empty() {
            return Some(ArkCreds {
                ak: a.to_owned(),
                sk: b.to_owned(),
                session_token: String::new(),
            });
        }
    }
    None
}

pub fn rfc3986_encode(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for b in val.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

pub fn sha256_lower_hex(data: &[u8]) -> String {
    lower_hex(digest::digest(&digest::SHA256, data).as_ref())
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&k, msg).as_ref().to_vec()
}

fn lower_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

pub struct SignedArkRequest {
    pub url: String,
    pub host: String,
    pub x_date: String,
    pub x_content_sha256: String,
    pub authorization: String,
    pub session_token: String,
}

pub fn sign_v4_request(
    edition: ArkEdition,
    creds: &ArkCreds,
    service: &str,
    version: &str,
    action: &str,
    body_json: &str,
    utc_secs: i64,
) -> SignedArkRequest {
    let dt = chrono::DateTime::<chrono::Utc>::from_timestamp(utc_secs, 0)
        .unwrap_or_else(chrono::Utc::now);
    let x_date = dt.format("%Y%m%dT%H%M%SZ").to_string();
    let short_date = dt.format("%Y%m%d").to_string();
    let region = edition.region;
    let host = if service == BILLING_SERVICE {
        edition.billing_host
    } else {
        edition.ark_host
    };
    let query = format!(
        "Action={}&Version={}",
        rfc3986_encode(action),
        rfc3986_encode(version)
    );
    let payload_hash = sha256_lower_hex(body_json.as_bytes());
    let mut headers = BTreeMap::new();
    headers.insert("content-type", "application/json");
    headers.insert("host", host);
    headers.insert("x-content-sha256", &payload_hash);
    headers.insert("x-date", &x_date);
    if !creds.session_token.is_empty() {
        headers.insert("x-security-token", &creds.session_token);
    }
    let mut canonical_headers = String::new();
    let mut signed_keys = Vec::with_capacity(headers.len());
    for (k, v) in &headers {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v.trim());
        canonical_headers.push('\n');
        signed_keys.push(*k);
    }
    let signed_headers = signed_keys.join(";");
    let canonical_request =
        format!("POST\n/\n{query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}");
    let canonical_hash = sha256_lower_hex(canonical_request.as_bytes());
    let credential_scope = format!("{short_date}/{region}/{service}/request");
    let string_to_sign = format!("HMAC-SHA256\n{x_date}\n{credential_scope}\n{canonical_hash}");

    // Volcengine/BytePlus V4 uses raw secret_access_key without "AWS4" prefix.
    let k_date = hmac_sha256(creds.sk.as_bytes(), short_date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"request");
    let signature = lower_hex(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    let authorization = format!(
        "HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
        creds.ak
    );

    SignedArkRequest {
        url: format!("https://{host}/?{query}"),
        host: host.to_owned(),
        x_date,
        x_content_sha256: payload_hash,
        authorization,
        session_token: creds.session_token.clone(),
    }
}

fn is_auth_error(status: u16, code: &str) -> bool {
    status == 401
        || ["InvalidAccessKey", "SignatureDoesNotMatch", "ExpiredToken", "InvalidSecurityToken", "InvalidCredential"]
            .iter()
            .any(|p| code.to_ascii_lowercase().contains(&p.to_ascii_lowercase()))
        || code.eq_ignore_ascii_case("Unauthenticated")
}

fn is_unavailable_or_unentitled(status: u16, code: &str) -> bool {
    matches!(status, 403 | 404)
        || [
            "AccessDenied",
            "Unauthorized",
            "NotFound",
            "InvalidAction",
            "NotSubscribed",
            "NoSubscription",
        ]
        .iter()
        .any(|p| code.to_ascii_lowercase().contains(&p.to_ascii_lowercase()))
}

enum CallErr {
    Rejected(String),
    Warning(String),
    Skip,
}

fn call_ark_optional(
    agent: &ureq::Agent,
    edition: ArkEdition,
    creds: &ArkCreds,
    service: &str,
    version: &str,
    action: &str,
    body_json: &str,
    part_zh: &str,
    now_secs: i64,
) -> Result<serde_json::Value, CallErr> {
    let signed = sign_v4_request(edition, creds, service, version, action, body_json, now_secs);
    let mut req = agent
        .post(&signed.url)
        .set("Content-Type", "application/json")
        .set("Host", &signed.host)
        .set("X-Date", &signed.x_date)
        .set("X-Content-Sha256", &signed.x_content_sha256)
        .set("Authorization", &signed.authorization)
        .timeout(Duration::from_secs(15));
    if !signed.session_token.is_empty() {
        req = req.set("X-Security-Token", &signed.session_token);
    }
    let resp = match req.send_string(body_json) {
        Ok(ok) => ok,
        Err(ureq::Error::Status(_code, r)) => r,
        Err(_) => return Err(CallErr::Warning(format!("{part_zh}暂时无法读取"))),
    };
    let status = resp.status();
    let raw = resp.into_string().unwrap_or_default();
    let doc: Option<serde_json::Value> = serde_json::from_str(&raw).ok();
    if let Some(ref root) = doc {
        if let Some(err) = root.get("ResponseMetadata").and_then(|m| m.get("Error")).filter(|e| e.is_object()) {
            let code = err.get("Code").and_then(|v| v.as_str()).unwrap_or_default();
            let msg = err.get("Message").and_then(|v| v.as_str()).unwrap_or_default();
            if is_auth_error(status, code) {
                return Err(CallErr::Rejected(if msg.is_empty() { code.to_owned() } else { msg.to_owned() }));
            }
            if is_unavailable_or_unentitled(status, code) {
                return Err(CallErr::Skip);
            }
            return Err(CallErr::Warning(format!("{part_zh}暂时无法读取")));
        }
    }
    if status == 401 {
        return Err(CallErr::Rejected("HTTP 401".into()));
    }
    if matches!(status, 403 | 404) {
        return Err(CallErr::Skip);
    }
    if !(200..300).contains(&status) {
        return Err(CallErr::Warning(format!("{part_zh}暂时无法读取")));
    }
    doc.ok_or_else(|| CallErr::Warning(format!("{part_zh}返回内容无效")))
}

pub fn refresh_session(
    agent: &ureq::Agent,
    edition: ArkEdition,
    session: &ArkSession,
    now_secs: i64,
) -> Result<Option<ArkSession>, String> {
    if session.refresh_token.trim().is_empty() {
        return Ok(None);
    }
    let cid = if session.client_id.trim().is_empty() {
        CLIENT_ID
    } else {
        session.client_id.trim()
    };
    let resp = agent
        .post(&format!("{}{TOKEN_PATH}", edition.sign_in_origin))
        .send_form(&[
            ("grant_type", "refresh_token"),
            ("client_id", cid),
            ("refresh_token", &session.refresh_token),
            ("scope", OAUTH_SCOPE),
        ]);
    let (status, raw) = match resp {
        Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(s, r)) => (s, r.into_string().unwrap_or_default()),
        Err(ureq::Error::Transport(t)) => return Err(format!("刷新登录失败: {t}")),
    };
    if matches!(status, 400 | 401 | 403) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                if matches!(
                    err,
                    "invalid_grant" | "invalid_token" | "expired_token" | "access_denied"
                ) {
                    return Err("rejected".into());
                }
            }
        }
        if matches!(status, 401 | 403) {
            return Err("rejected".into());
        }
    }
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    Ok(parse_token_response(&v, now_secs, cid).map(|mut s| {
        if s.refresh_token.is_empty() {
            s.refresh_token = session.refresh_token.clone();
        }
        s
    }))
}

pub fn parse_token_response(
    root: &serde_json::Value,
    now_secs: i64,
    client_id: &str,
) -> Option<ArkSession> {
    let raw_access = root.get("access_token")?.as_str()?;
    let sts: serde_json::Value = serde_json::from_str(raw_access).ok()?;
    let ak = sts.get("access_key_id")?.as_str()?.trim().to_owned();
    let sk = sts.get("secret_access_key")?.as_str()?.trim().to_owned();
    let st = sts
        .get("session_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    if ak.is_empty() || sk.is_empty() {
        return None;
    }
    let expires_in = root.get("expires_in").and_then(num_f64).filter(|&n| n > 0.0);
    let expires_at = expires_in.map(|s| now_secs + s as i64);
    let refresh_token = root
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    Some(ArkSession {
        access_key_id: ak,
        secret_access_key: sk,
        session_token: st,
        refresh_token,
        expires_at,
        client_id: client_id.to_owned(),
    })
}

pub fn fetch(source: BrimSource, secrets: &EntrySecrets) -> FetchOutcome {
    let edition = edition_for(source);
    let static_creds = parse_static_secret(secrets);
    let sign_in = ArkSession::parse(&secrets.session);
    if static_creds.is_none() && sign_in.is_none() {
        return FetchOutcome::err(format!(
            "请在设置中填写 AccessKey ID 和 Secret Access Key，或登录 {}。",
            edition.name
        ));
    }
    let agent = http_agent();
    let now_secs = crate::quota_brim::metrics::now_epoch_secs();
    let mut refused_static = false;

    if let Some(creds) = static_creds {
        match read_all(&agent, edition, &creds, now_secs) {
            Ok(mut res) => {
                res.source = edition.name.to_owned();
                return FetchOutcome::ok(res);
            }
            Err(ReadErr::Rejected(_)) => refused_static = true,
            Err(ReadErr::Msg(m)) => return FetchOutcome::err(m),
        }
    }

    if let Some(mut session) = sign_in {
        let mut updated_session_json: Option<String> = None;
        if session.needs_refresh(now_secs) && !session.refresh_token.is_empty() {
            if let Ok(Some(renewed)) = refresh_session(&agent, edition, &session, now_secs) {
                updated_session_json = serde_json::to_string(&renewed).ok();
                session = renewed;
            }
        }
        match read_all(&agent, edition, &session.to_creds(), now_secs) {
            Ok(mut res) => {
                res.source = edition.name.to_owned();
                return FetchOutcome::ok(res).with_session(updated_session_json);
            }
            Err(ReadErr::Rejected(_)) if !session.refresh_token.is_empty() => {
                if let Ok(Some(renewed)) = refresh_session(&agent, edition, &session, now_secs) {
                    let s_json = serde_json::to_string(&renewed).ok();
                    if let Ok(mut res) = read_all(&agent, edition, &renewed.to_creds(), now_secs) {
                        res.source = edition.name.to_owned();
                        return FetchOutcome::ok(res).with_session(s_json);
                    }
                }
            }
            Err(ReadErr::Rejected(_)) => {}
            Err(ReadErr::Msg(m)) => {
                return FetchOutcome::err(m).with_session(updated_session_json);
            }
        }
        let expired_msg = format!("{} 登录已失效，请在设置中重新登录。", edition.name);
        return if refused_static {
            FetchOutcome::err(format!(
                "{} 拒绝了这组 AccessKey，且{}",
                edition.name, expired_msg
            ))
        } else {
            FetchOutcome::err(expired_msg)
        };
    }

    FetchOutcome::err(format!(
        "{} 拒绝了这组 AccessKey，请核对 AccessKey ID 与 Secret Access Key。",
        edition.name
    ))
}

enum ReadErr {
    #[allow(dead_code)]
    Rejected(String),
    Msg(String),
}

fn read_all(
    agent: &ureq::Agent,
    edition: ArkEdition,
    creds: &ArkCreds,
    now_secs: i64,
) -> Result<ProviderResult, ReadErr> {
    let mut warnings = Vec::new();
    let unwrap_opt = |r: Result<serde_json::Value, CallErr>, warnings: &mut Vec<String>| -> Result<Option<serde_json::Value>, ReadErr> {
        match r {
            Ok(v) => Ok(Some(v)),
            Err(CallErr::Rejected(e)) => Err(ReadErr::Rejected(e)),
            Err(CallErr::Warning(w)) => {
                warnings.push(w);
                Ok(None)
            }
            Err(CallErr::Skip) => Ok(None),
        }
    };

    let afp_personal_doc = unwrap_opt(
        call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "GetAFPUsage",
            "{}",
            "个人 Agent Plan ",
            now_secs,
        ),
        &mut warnings,
    )?;
    let (afp_personal, afp_plan) = afp_personal_doc
        .as_ref()
        .map(|d| parse_afp_usage(&d["Result"], "afp-personal"))
        .unwrap_or_default();

    let coding_personal_doc = unwrap_opt(
        call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "GetCodingPlanUsage",
            "{}",
            "个人 Coding Plan ",
            now_secs,
        ),
        &mut warnings,
    )?;
    let coding_personal = coding_personal_doc
        .as_ref()
        .map(|d| parse_coding_plan_usage(&d["Result"], "coding-personal"))
        .unwrap_or_default();

    let coding_seats = read_coding_seats(agent, edition, creds, now_secs, &mut warnings)?;
    let afp_seats = read_afp_seats(agent, edition, creds, now_secs, &mut warnings)?;

    let balance_doc = unwrap_opt(
        call_ark_optional(
            agent,
            edition,
            creds,
            BILLING_SERVICE,
            BILLING_VERSION,
            "QueryBalanceAcct",
            "{}",
            "账户余额",
            now_secs,
        ),
        &mut warnings,
    )?;
    let balance = balance_doc
        .as_ref()
        .and_then(|d| parse_balance(&d["Result"], edition.currency));

    let active_groups = usize::from(!afp_personal.is_empty())
        + usize::from(!coding_personal.is_empty())
        + usize::from(!coding_seats.0.is_empty())
        + usize::from(!afp_seats.0.is_empty());

    let mut metrics = Vec::new();
    let mut plans = Vec::new();
    let prefix_push = |dst: &mut Vec<UsageMetric>, items: Vec<UsageMetric>, prefix: &str| {
        for mut m in items {
            if !prefix.is_empty() {
                m.label = format!("{prefix} · {}", m.label);
            }
            dst.push(m);
        }
    };

    if !afp_personal.is_empty() {
        plans.push(if afp_plan.is_empty() {
            "Agent Plan".into()
        } else {
            format!("Agent Plan {afp_plan}")
        });
        prefix_push(
            &mut metrics,
            afp_personal,
            if active_groups > 1 { "个人 Agent" } else { "" },
        );
    }
    if !coding_personal.is_empty() {
        plans.push("Coding Plan".into());
        prefix_push(
            &mut metrics,
            coding_personal,
            if active_groups > 1 { "个人 Coding" } else { "" },
        );
    }
    if !afp_seats.0.is_empty() {
        let tag = if afp_seats.2 > 1 {
            format!(" ({})", afp_seats.2)
        } else {
            String::new()
        };
        let name = if afp_seats.1.is_empty() {
            format!("团队/企业 Agent Plan{tag}")
        } else {
            format!("团队/企业 Agent {}{tag}", afp_seats.1)
        };
        plans.push(name);
        prefix_push(
            &mut metrics,
            afp_seats.0,
            if active_groups > 1 { "团队 Agent" } else { "团队版" },
        );
    }
    if !coding_seats.0.is_empty() {
        let tag = if coding_seats.1 > 1 {
            format!(" ({})", coding_seats.1)
        } else {
            String::new()
        };
        plans.push(format!("团队/企业 Coding Plan{tag}"));
        prefix_push(
            &mut metrics,
            coding_seats.0,
            if active_groups > 1 { "团队 Coding" } else { "团队版" },
        );
    }
    if let Some(bal) = balance {
        metrics.push(bal);
    }

    if metrics.is_empty() {
        if !warnings.is_empty() {
            return Err(ReadErr::Msg(warnings.join("；")));
        }
        return Err(ReadErr::Msg(format!(
            "这个 {} 账户没有生效中的 Coding Plan / Agent Plan，也没有可读取的余额。",
            edition.name
        )));
    }

    Ok(ProviderResult {
        metrics,
        plan: plans.join(" · "),
        scope: "account".into(),
        details: BTreeMap::new(),
        warnings,
        memory: None,
        source: edition.name.to_owned(),
    })
}

fn seat_ids(
    agent: &ureq::Agent,
    edition: ArkEdition,
    creds: &ArkCreds,
    scene: &str,
    part_zh: &str,
    now_secs: i64,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, ReadErr> {
    let mut ids = Vec::new();
    for page in 1..=20 {
        let body = serde_json::json!({
            "Scene": scene,
            "ProjectName": "default",
            "PageNum": page,
            "PageSize": 100,
            "Filter": { "BillingStatus": [BILLING_RUNNING] }
        })
        .to_string();
        let doc = match call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "ListSeatInfos",
            &body,
            part_zh,
            now_secs,
        ) {
            Ok(d) => d,
            Err(CallErr::Rejected(e)) => return Err(ReadErr::Rejected(e)),
            Err(CallErr::Warning(w)) => {
                warnings.push(w);
                break;
            }
            Err(CallErr::Skip) => break,
        };
        let result = &doc["Result"];
        let arr = result["Data"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        for item in arr {
            if item["BillingStatus"].as_i64().is_some_and(|b| b != BILLING_RUNNING) {
                continue;
            }
            if let Some(id) = item["SeatID"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                if !ids.contains(&id.to_owned()) {
                    ids.push(id.to_owned());
                }
            }
        }
        let total = result["Total"].as_i64().unwrap_or(0);
        if arr.len() < 100 || (total > 0 && page * 100 >= total) {
            break;
        }
    }
    Ok(ids)
}

fn read_coding_seats(
    agent: &ureq::Agent,
    edition: ArkEdition,
    creds: &ArkCreds,
    now_secs: i64,
    warnings: &mut Vec<String>,
) -> Result<(Vec<UsageMetric>, usize), ReadErr> {
    let ids = seat_ids(
        agent,
        edition,
        creds,
        "coding_plan_enterprise",
        "团队/企业 Coding Plan ",
        now_secs,
        warnings,
    )?;
    if ids.is_empty() {
        return Ok((Vec::new(), 0));
    }
    if ids.len() == 1 {
        let body = serde_json::json!({ "SeatID": ids[0], "ProjectName": "default" }).to_string();
        match call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "GetSeatInfoUsage",
            &body,
            "团队/企业 Coding Plan ",
            now_secs,
        ) {
            Ok(doc) => {
                let m = parse_coding_seat_usage(&doc["Result"]["SeatInfoUsage"]);
                let c = usize::from(!m.is_empty());
                return Ok((m, c));
            }
            Err(CallErr::Rejected(e)) => return Err(ReadErr::Rejected(e)),
            Err(CallErr::Warning(w)) => {
                warnings.push(w);
                return Ok((Vec::new(), 0));
            }
            Err(CallErr::Skip) => return Ok((Vec::new(), 0)),
        }
    }
    let mut items = Vec::new();
    for chunk in ids.chunks(1000) {
        let body = serde_json::json!({ "SeatIDs": chunk, "ProjectName": "default" }).to_string();
        match call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "ListSeatInfoUsages",
            &body,
            "团队/企业 Coding Plan ",
            now_secs,
        ) {
            Ok(doc) => {
                if let Some(arr) = doc["Result"]["Data"].as_array() {
                    items.extend(arr.iter().cloned());
                }
            }
            Err(CallErr::Rejected(e)) => return Err(ReadErr::Rejected(e)),
            Err(CallErr::Warning(w)) => {
                warnings.push(w);
                return Ok((Vec::new(), 0));
            }
            Err(CallErr::Skip) => return Ok((Vec::new(), 0)),
        }
    }
    Ok(parse_coding_seat_usages(&serde_json::json!({ "Data": items })))
}

fn read_afp_seats(
    agent: &ureq::Agent,
    edition: ArkEdition,
    creds: &ArkCreds,
    now_secs: i64,
    warnings: &mut Vec<String>,
) -> Result<(Vec<UsageMetric>, String, usize), ReadErr> {
    let ids = seat_ids(
        agent,
        edition,
        creds,
        "agent_plan_enterprise",
        "团队/企业 Agent Plan ",
        now_secs,
        warnings,
    )?;
    if ids.is_empty() {
        return Ok((Vec::new(), String::new(), 0));
    }
    let mut items = Vec::new();
    for chunk in ids.chunks(1000) {
        let body = serde_json::json!({ "SeatIDs": chunk }).to_string();
        match call_ark_optional(
            agent,
            edition,
            creds,
            ARK_SERVICE,
            ARK_VERSION,
            "GetSeatAFPUsage",
            &body,
            "团队/企业 Agent Plan ",
            now_secs,
        ) {
            Ok(doc) => {
                if let Some(arr) = doc["Result"]["SeatAFPUsages"].as_array() {
                    items.extend(arr.iter().cloned());
                }
            }
            Err(CallErr::Rejected(e)) => return Err(ReadErr::Rejected(e)),
            Err(CallErr::Warning(w)) => {
                warnings.push(w);
                return Ok((Vec::new(), String::new(), 0));
            }
            Err(CallErr::Skip) => return Ok((Vec::new(), String::new(), 0)),
        }
    }
    Ok(parse_seat_afp_usages(&serde_json::json!({ "SeatAFPUsages": items })))
}

pub fn parse_afp_usage(result: &serde_json::Value, id_prefix: &str) -> (Vec<UsageMetric>, String) {
    let mut metrics = Vec::new();
    if !result.is_object() {
        return (metrics, String::new());
    }
    let mut plan = result["PlanType"]
        .as_str()
        .or_else(|| result["Tier"].as_str())
        .unwrap_or_default()
        .trim()
        .to_owned();
    if let Some(first) = plan.chars().next() {
        plan = format!("{}{}", first.to_ascii_uppercase(), &plan[first.len_utf8()..]);
    }
    for (field, id, label, window) in [
        ("AFPFiveHour", "5h", "5 小时额度", Some(300)),
        ("AFPWeekly", "weekly", "每周额度", Some(10080)),
        ("AFPMonthly", "monthly", "每月额度", None),
    ] {
        let bucket = &result[field];
        if !bucket.is_object() {
            continue;
        }
        let Some(quota) = num_f64(&bucket["Quota"])
            .or_else(|| num_f64(&bucket["Total"]))
            .filter(|&q| q > 0.0)
        else {
            continue;
        };
        let used = num_f64(&bucket["Used"]).unwrap_or(0.0).max(0.0);
        let reset = crate::quota_brim::metrics::parse_datetime_secs(&bucket["ResetTime"]);
        let mut m = UsageMetric::count(format!("{id_prefix}-{id}"), label, used, quota.max(used), "AFP");
        m.window = window;
        m.reset_at = reset;
        metrics.push(m);
    }
    (metrics, plan)
}

pub fn parse_coding_plan_usage(result: &serde_json::Value, id_prefix: &str) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    let Some(arr) = result["QuotaUsage"].as_array() else {
        return metrics;
    };
    for item in arr {
        let level = item["Level"].as_str().unwrap_or_default().to_ascii_lowercase();
        let Some(pct) = num_f64(&item["Percent"]) else {
            continue;
        };
        let (id, label, window) = match level.as_str() {
            "session" => ("5h", "5 小时额度", Some(300)),
            "weekly" => ("weekly", "每周额度", Some(10080)),
            "monthly" => ("monthly", "每月额度", None),
            other => (
                other,
                if other.is_empty() { "套餐额度" } else { other },
                None,
            ),
        };
        let mut m = UsageMetric::percent(format!("{id_prefix}-{id}"), label, pct);
        m.window = window;
        m.reset_at = crate::quota_brim::metrics::parse_datetime_secs(&item["ResetTimestamp"]);
        metrics.push(m);
    }
    metrics
}

pub fn parse_coding_seat_usage(item: &serde_json::Value) -> Vec<UsageMetric> {
    let mut metrics = Vec::new();
    if !item.is_object() {
        return metrics;
    }
    if let Some(st) = num_f64(&item["ShortTermUsage"]) {
        let mut m = UsageMetric::percent("coding-seat-5h", "5 小时额度", st);
        m.window = Some(300);
        m.reset_at =
            crate::quota_brim::metrics::parse_datetime_secs(&item["ShortTermResetMilestone"]);
        metrics.push(m);
    }
    if let Some(wk) = num_f64(&item["WeeklyUsage"]) {
        let mut m = UsageMetric::percent("coding-seat-weekly", "每周额度", wk);
        m.window = Some(10080);
        metrics.push(m);
    }
    if let Some(mo) = num_f64(&item["MonthlyUsage"]) {
        let mut m = UsageMetric::percent("coding-seat-monthly", "每月额度", mo);
        m.reset_at = crate::quota_brim::metrics::parse_datetime_secs(&item["MonthlyResetMilestone"]);
        metrics.push(m);
    }
    metrics
}

pub fn parse_coding_seat_usages(result: &serde_json::Value) -> (Vec<UsageMetric>, usize) {
    let items = result["Data"]
        .as_array()
        .or_else(|| result["Items"].as_array())
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        return (Vec::new(), 0);
    }
    if items.len() == 1 {
        return (parse_coding_seat_usage(&items[0]), 1);
    }
    let avg = |key: &str| -> Option<f64> {
        let vals: Vec<f64> = items.iter().filter_map(|i| num_f64(&i[key])).collect();
        if vals.is_empty() {
            None
        } else {
            Some(((vals.iter().sum::<f64>() / vals.len() as f64) * 100.0).round() / 100.0)
        }
    };
    let earliest = |key: &str| -> Option<i64> {
        items
            .iter()
            .filter_map(|i| crate::quota_brim::metrics::parse_datetime_secs(&i[key]))
            .min()
    };
    let mut metrics = Vec::new();
    if let Some(st) = avg("ShortTermUsage") {
        let mut m = UsageMetric::percent("coding-seat-5h", "5 小时额度", st);
        m.window = Some(300);
        m.reset_at = earliest("ShortTermResetMilestone");
        metrics.push(m);
    }
    if let Some(wk) = avg("WeeklyUsage") {
        let mut m = UsageMetric::percent("coding-seat-weekly", "每周额度", wk);
        m.window = Some(10080);
        metrics.push(m);
    }
    if let Some(mo) = avg("MonthlyUsage") {
        let mut m = UsageMetric::percent("coding-seat-monthly", "每月额度", mo);
        m.reset_at = earliest("MonthlyResetMilestone");
        metrics.push(m);
    }
    (metrics, items.len())
}

pub fn parse_seat_afp_usages(result: &serde_json::Value) -> (Vec<UsageMetric>, String, usize) {
    let items = result["SeatAFPUsages"]
        .as_array()
        .or_else(|| result["Items"].as_array())
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        return (Vec::new(), String::new(), 0);
    }
    let mut plan_names: Vec<String> = Vec::new();
    for item in &items {
        if let Some(p) = item["PlanType"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let cap = format!(
                "{}{}",
                p.chars().next().unwrap().to_ascii_uppercase(),
                &p[p.chars().next().unwrap().len_utf8()..]
            );
            if !plan_names.iter().any(|x| x.eq_ignore_ascii_case(&cap)) {
                plan_names.push(cap);
            }
        }
    }
    let mut metrics = Vec::new();
    for (field, id, label, window) in [
        ("AFPFiveHour", "5h", "5 小时额度", Some(300)),
        ("AFPWeekly", "weekly", "每周额度", Some(10080)),
        ("AFPMonthly", "monthly", "每月额度", None),
    ] {
        let mut total_quota = 0.0;
        let mut total_used = 0.0;
        let mut earliest_reset: Option<i64> = None;
        for item in &items {
            let bucket = &item[field];
            if !bucket.is_object() {
                continue;
            }
            let Some(q) = num_f64(&bucket["Quota"])
                .or_else(|| num_f64(&bucket["Total"]))
                .filter(|&v| v > 0.0)
            else {
                continue;
            };
            total_quota += q;
            total_used += num_f64(&bucket["Used"]).unwrap_or(0.0).max(0.0);
            if let Some(r) = crate::quota_brim::metrics::parse_datetime_secs(&bucket["ResetTime"]) {
                earliest_reset = Some(match earliest_reset {
                    Some(prev) => prev.min(r),
                    None => r,
                });
            }
        }
        if total_quota > 0.0 {
            let mut m = UsageMetric::count(
                format!("afp-seat-{id}"),
                label,
                total_used,
                total_quota.max(total_used),
                "AFP",
            );
            m.window = window;
            m.reset_at = earliest_reset;
            metrics.push(m);
        }
    }
    (metrics, plan_names.join("/"), items.len())
}

pub fn parse_balance(result: &serde_json::Value, currency: &str) -> Option<UsageMetric> {
    if !result.is_object() {
        return None;
    }
    let amount = num_f64(&result["AvailableBalance"])
        .or_else(|| num_f64(&result["CashBalance"]))
        .or_else(|| num_f64(&result["TotalBalance"]))?;
    Some(UsageMetric::balance(
        "balance",
        "账户余额",
        (amount * 100.0).round() / 100.0,
        None,
        currency,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ark_v4_signing_is_deterministic_and_uses_raw_secret() {
        let creds = ArkCreds {
            ak: "AKTP123456".into(),
            sk: "SKSECRET999".into(),
            session_token: String::new(),
        };
        let s = sign_v4_request(
            VOLCENGINE_EDITION,
            &creds,
            "ark",
            "2024-01-01",
            "GetAFPUsage",
            "{}",
            1_700_000_000,
        );
        assert_eq!(s.x_date, "20231114T221320Z");
        assert!(s.authorization.starts_with(
            "HMAC-SHA256 Credential=AKTP123456/20231114/cn-beijing/ark/request, SignedHeaders=content-type;host;x-content-sha256;x-date, Signature="
        ));
        assert_eq!(s.url, "https://open.volcengineapi.com/?Action=GetAFPUsage&Version=2024-01-01");
    }

    #[test]
    fn ark_parsers_extract_afp_coding_and_balance() {
        let afp = serde_json::json!({
            "PlanType": "pro",
            "AFPFiveHour": { "Quota": 1000, "Used": 250, "ResetTime": 1_800_000_000 },
            "AFPWeekly": { "Quota": 5000, "Used": 1000 }
        });
        let (metrics, plan) = parse_afp_usage(&afp, "afp-personal");
        assert_eq!(plan, "Pro");
        assert_eq!(metrics.len(), 2);
        assert_eq!(metrics[0].used, Some(250.0));
        assert_eq!(metrics[0].total, Some(1000.0));

        let bal = parse_balance(&serde_json::json!({ "AvailableBalance": "123.456" }), "CNY").unwrap();
        assert_eq!(bal.amount, Some(123.46));
        assert_eq!(bal.currency, "CNY");
    }
}
