//! 浏览器与 OAuth 设备码登录流（火山方舟 / BytePlus / 千问 / QwenCloud / WorkBuddy / 小米 MiMo / 豆包 / Dola）。

use crate::crypto_win::decrypt_chromium_utf8;
use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::now_epoch_secs;
use crate::quota_brim::providers::ark::{self, ArkEdition, ArkSession};
use crate::quota_brim::providers::cloud::{
    DOUBAO_CHINA, DOUBAO_INTL, QIANWEN_CHINA, QIANWEN_INTL, WORKBUDDY_CHINA, WORKBUDDY_INTL,
    DoubaoEdition, QianwenEdition, QianwenSession, WorkBuddyEdition, WorkBuddySession,
    mimo_cookie_value, validate_doubao_session, validate_mimo_session,
};
use crate::quota_brim::providers::http_agent;
use crate::quota_brim::vault::{clear_shared_session, save_shared_session};
use crate::winsqlite::SqliteDb;
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::json;
use ring::digest;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum AuthProgress {
    Waiting { message: String, device_code: Option<String> },
    Success(String),
    Failed(String),
}

pub struct AuthFlowHandle {
    pub cancel: Arc<AtomicBool>,
    pub rx: std::sync::mpsc::Receiver<AuthProgress>,
}

pub fn open_browser_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("无效的登录地址".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开浏览器: {e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        Err("仅支持 Windows 浏览器启动".into())
    }
}

pub fn start_browser_auth(source: BrimSource) -> AuthFlowHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = cancel.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let send = |p: AuthProgress| {
            let _ = tx.send(p);
        };
        let res = match source {
            BrimSource::VolcengineArk | BrimSource::BytePlusArk => {
                run_ark_device_flow(ark::edition_for(source), &cancel_bg, &send)
            }
            BrimSource::Qianwen | BrimSource::QwenCloud => {
                let ed = if source == BrimSource::QwenCloud {
                    QIANWEN_INTL
                } else {
                    QIANWEN_CHINA
                };
                run_qianwen_pkce_flow(ed, &cancel_bg, &send)
            }
            BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => {
                let ed = if source == BrimSource::WorkBuddyAi {
                    WORKBUDDY_INTL
                } else {
                    WORKBUDDY_CHINA
                };
                run_workbuddy_flow(ed, &cancel_bg, &send)
            }
            BrimSource::MiMo => run_isolated_browser_cookie_flow(
                source,
                "https://mimo-server-cn.xiaomimimo.com/api/user/xiaomi/me",
                &[".xiaomimimo.com", "mimo-server-cn.xiaomimimo.com", ".xiaomi.com", "account.xiaomi.com"],
                &cancel_bg,
                &send,
            ),
            BrimSource::Doubao => run_isolated_browser_cookie_flow(
                source,
                DOUBAO_CHINA.login_url,
                &[".doubao.com", "www.doubao.com", "doubao.com"],
                &cancel_bg,
                &send,
            ),
            BrimSource::Dola => run_isolated_browser_cookie_flow(
                source,
                DOUBAO_INTL.login_url,
                &[".dola.com", "www.dola.com", "dola.com"],
                &cancel_bg,
                &send,
            ),
            _ => Err("该来源不支持浏览器登录".into()),
        };
        match res {
            Ok(msg) => send(AuthProgress::Success(msg)),
            Err(err) => {
                if !cancel_bg.load(Ordering::Relaxed) {
                    send(AuthProgress::Failed(err));
                }
            }
        }
    });
    AuthFlowHandle { cancel, rx }
}

pub fn sign_out(source: BrimSource) {
    let _ = clear_shared_session(source);
}

fn run_ark_device_flow(
    edition: ArkEdition,
    cancel: &AtomicBool,
    send: &dyn Fn(AuthProgress),
) -> Result<String, String> {
    let agent = http_agent();
    let start_url = format!("{}{}", edition.sign_in_origin, ark::DEVICE_AUTH_PATH);
    let resp = agent
        .post(&start_url)
        .send_form(&[
            ("client_id", ark::CLIENT_ID),
            ("scope", ark::OAUTH_SCOPE),
            ("device_info", "BrimDeck"),
        ])
        .map_err(|e| format!("无法发起 {} 设备登录: {e}", edition.name))?;
    let body = resp.into_string().unwrap_or_default();
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| "暂时无法解析设备码响应".to_owned())?;
    let device_code = v["device_code"].as_str().unwrap_or_default().to_owned();
    let user_code = v["user_code"].as_str().unwrap_or_default().to_owned();
    let verify_url = v["verification_uri_complete"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| v["verification_uri"].as_str())
        .unwrap_or_default()
        .to_owned();
    if device_code.is_empty() || verify_url.is_empty() {
        return Err("暂时无法创建登录请求".into());
    }
    open_browser_url(&verify_url)?;
    send(AuthProgress::Waiting {
        message: format!("已在浏览器打开 {} 登录页，请确认授权。", edition.name),
        device_code: (!user_code.is_empty()).then_some(user_code),
    });

    let mut interval = v["interval"].as_u64().unwrap_or(5).clamp(2, 30);
    let expires_in = v["expires_in"].as_u64().unwrap_or(300).clamp(30, 1800);
    let deadline = Instant::now() + Duration::from_secs(expires_in);
    let token_url = format!("{}{}", edition.sign_in_origin, ark::TOKEN_PATH);

    while Instant::now() < deadline {
        for _ in 0..(interval * 4) {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消登录".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let poll = agent.post(&token_url).send_form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", ark::CLIENT_ID),
            ("device_code", &device_code),
            ("scope", ark::OAUTH_SCOPE),
        ]);
        let (status, raw) = match poll {
            Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
            Err(ureq::Error::Status(s, r)) => (s, r.into_string().unwrap_or_default()),
            Err(_) => continue,
        };
        let Ok(tv) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if !(200..300).contains(&status) || tv["error"].as_str().is_some_and(|e| !e.is_empty()) {
            let err = tv["error"].as_str().unwrap_or_default().to_ascii_lowercase();
            if err == "authorization_pending" {
                continue;
            }
            if err == "slow_down" {
                interval = (interval + 5).min(30);
                continue;
            }
            if err == "access_denied" {
                return Err("登录已被拒绝".into());
            }
            if err == "expired_token" || err == "invalid_device_code" {
                return Err("登录请求已过期，请重试。".into());
            }
            if status >= 500 || err == "server_error" || err == "temporarily_unavailable" {
                continue;
            }
            return Err("登录失败，请重试。".into());
        }
        let Some(session) = ark::parse_token_response(&tv, now_epoch_secs(), ark::CLIENT_ID)
        else {
            return Err("未返回有效的临时凭证".into());
        };
        let raw_sess = serde_json::to_string(&session).map_err(|e| e.to_string())?;
        save_shared_session(edition.source, &raw_sess)?;
        return Ok(format!("{} 已登录", edition.name));
    }
    Err("登录超时，请重试。".into())
}

fn random_bytes_32() -> [u8; 32] {
    let mut buf = [0u8; 32];
    let _ = SystemRandom::new().fill(&mut buf);
    buf
}

fn random_uuid_v4() -> String {
    let mut b = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn b64_url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn url_encode_comp(s: &str) -> String {
    ark::rfc3986_encode(s)
}

fn run_qianwen_pkce_flow(
    edition: QianwenEdition,
    cancel: &AtomicBool,
    send: &dyn Fn(AuthProgress),
) -> Result<String, String> {
    let agent = http_agent();
    let client_id = random_uuid_v4();
    let verifier = b64_url(&random_bytes_32());
    let challenge = b64_url(digest::digest(&digest::SHA256, verifier.as_bytes()).as_ref());

    let code_url = format!(
        "{}/cli/device/code?client_id={}&code_challenge={}&code_challenge_method=S256",
        edition.auth, client_id, challenge
    );
    let resp = agent
        .post(&code_url)
        .set("Accept", "application/json")
        .send_string("")
        .map_err(|e| format!("创建 {} 登录失败: {e}", edition.name))?;
    let body = resp.into_string().unwrap_or_default();
    let doc: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| "返回数据格式无效".to_owned())?;
    if !doc["Success"].as_bool().unwrap_or(false) {
        return Err("暂时无法创建登录请求".into());
    }
    let data = &doc["Data"];
    let token = data["Token"].as_str().unwrap_or_default().to_owned();
    let verify_url = data["VerificationUrl"].as_str().unwrap_or_default().to_owned();
    if token.is_empty() || verify_url.is_empty() {
        return Err("登录参数缺失".into());
    }
    open_browser_url(&verify_url)?;
    send(AuthProgress::Waiting {
        message: format!("请在浏览器中确认授权 {}。", edition.name),
        device_code: None,
    });

    let interval = data["Interval"].as_u64().unwrap_or(2).clamp(1, 30);
    let expires_in = data["ExpiresIn"].as_u64().unwrap_or(300).clamp(30, 1800);
    let deadline = Instant::now() + Duration::from_secs(expires_in);

    while Instant::now() < deadline {
        for _ in 0..(interval * 4) {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消登录".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let poll_url = format!(
            "{}/cli/device/token?client_id={}&token={}&code_verifier={}",
            edition.auth,
            client_id,
            url_encode_comp(&token),
            verifier
        );
        let Ok(r) = agent.post(&poll_url).set("Accept", "application/json").send_string("") else {
            continue;
        };
        let raw = r.into_string().unwrap_or_default();
        let Ok(pv) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let d = &pv["Data"];
        let st = d["Status"].as_str().unwrap_or_default().to_ascii_lowercase();
        if st.is_empty() || st == "authorization_pending" || st == "slow_down" {
            continue;
        }
        if st == "access_denied" {
            return Err("登录已被拒绝".into());
        }
        if st != "complete" {
            return Err("登录请求已过期，请重试。".into());
        }
        let creds = &d["Credentials"];
        let access_token = creds["AccessToken"].as_str().unwrap_or_default().to_owned();
        if access_token.is_empty() {
            return Err("未返回有效的登录凭据".into());
        }
        let expires_at = crate::quota_brim::metrics::parse_datetime_secs(&creds["ExpireTime"]);
        let account = creds["User"]["Email"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| creds["User"]["AliyunId"].as_str())
            .unwrap_or_default()
            .to_owned();
        let session = QianwenSession {
            access_token,
            expires_at,
            account,
        };
        let raw_sess = serde_json::to_string(&session).map_err(|e| e.to_string())?;
        save_shared_session(edition.source, &raw_sess)?;
        return Ok(format!("{} 已登录", edition.name));
    }
    Err("登录超时，请重试。".into())
}

/// 按 fly-island `workbuddy_official.rs` 官方插件 3 步协议完成登录：
/// 1) POST /v2/plugin/auth/state?platform=workbuddy
/// 2) 轮询 GET /v2/plugin/auth/token?state=... (pending=11217)
/// 3) 轮询 GET /v2/plugin/login/account?state=... (pending=12151) 获取 uid（失败再回退 /v2/plugin/accounts）
fn run_workbuddy_flow(
    edition: WorkBuddyEdition,
    cancel: &AtomicBool,
    send: &dyn Fn(AuthProgress),
) -> Result<String, String> {
    let agent = http_agent();
    let referer = format!("{}/", edition.origin);
    let state_url = format!("{}/v2/plugin/auth/state?platform={}", edition.origin, edition.platform);
    let resp = agent
        .post(&state_url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .set("Origin", edition.origin)
        .set("Referer", &referer)
        .send_string("{}")
        .map_err(|e| format!("无法连接 {} 登录接口: {e}", edition.name))?;
    let body = resp.into_string().unwrap_or_default();
    let doc: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| "返回格式无效".to_owned())?;
    let data = &doc["data"];
    let state = data["state"].as_str().unwrap_or_default().to_owned();
    let auth_url = data["authUrl"].as_str().unwrap_or_default().to_owned();
    if state.is_empty() || auth_url.is_empty() {
        return Err("未能生成 WorkBuddy 登录链接".into());
    }
    open_browser_url(&auth_url)?;
    send(AuthProgress::Waiting {
        message: format!("已在浏览器打开 {} 登录页，请完成登录。", edition.name),
        device_code: None,
    });

    let deadline = Instant::now() + Duration::from_secs(600);
    while Instant::now() < deadline {
        for _ in 0..4 {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消登录".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let poll_url = format!(
            "{}/v2/plugin/auth/token?state={}",
            edition.origin,
            url_encode_comp(&state)
        );
        let resp = agent
            .get(&poll_url)
            .set("Accept", "application/json")
            .set("Origin", edition.origin)
            .set("Referer", &referer)
            .call();
        let raw = match resp {
            Ok(r) => r.into_string().unwrap_or_default(),
            Err(ureq::Error::Status(400, r)) => r.into_string().unwrap_or_default(),
            Err(_) => continue,
        };
        let Ok(pv) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if pv["code"].as_i64() == Some(11217) {
            continue;
        }
        let d = &pv["data"];
        let access_token = d["accessToken"].as_str().unwrap_or_default().to_owned();
        if access_token.is_empty() {
            continue;
        }
        let refresh_token = d["refreshToken"].as_str().unwrap_or_default().to_owned();
        let raw_domain = d["domain"].as_str().unwrap_or_default().trim();
        let domain = if !raw_domain.is_empty() {
            raw_domain.to_owned()
        } else if edition.source == BrimSource::WorkBuddy {
            "www.codebuddy.cn".to_owned()
        } else {
            String::new()
        };
        let uid = poll_workbuddy_login_account(&agent, edition, &state, &access_token, &domain, cancel)
            .or_else(|_| fetch_workbuddy_personal_uid(&agent, edition, &access_token, &domain))?;
        let session = WorkBuddySession {
            access_token,
            refresh_token,
            uid,
            domain,
        };
        let raw_sess = serde_json::to_string(&session).map_err(|e| e.to_string())?;
        save_shared_session(edition.source, &raw_sess)?;
        return Ok(format!("{} 已登录", edition.name));
    }
    Err("10 分钟内没有完成登录，请重试。".into())
}

fn poll_workbuddy_login_account(
    agent: &ureq::Agent,
    edition: WorkBuddyEdition,
    state: &str,
    token: &str,
    domain: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let url = format!(
        "{}/v2/plugin/login/account?state={}",
        edition.origin,
        url_encode_comp(state)
    );
    let referer = format!("{}/", edition.origin);
    let auth = format!("Bearer {token}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消登录".into());
        }
        let mut req = agent
            .get(&url)
            .set("Accept", "application/json")
            .set("Origin", edition.origin)
            .set("Referer", &referer)
            .set("Authorization", &auth)
            .set("X-No-User-Id", "true")
            .set("X-No-Enterprise-Id", "true")
            .set("X-No-Department-Info", "true");
        if !domain.is_empty() {
            req = req.set("X-Domain", domain);
        }
        let raw = match req.call() {
            Ok(r) => r.into_string().unwrap_or_default(),
            Err(ureq::Error::Status(400, r)) => r.into_string().unwrap_or_default(),
            Err(e) => return Err(format!("读取 WorkBuddy 账号失败: {e}")),
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Err("WorkBuddy 账号响应无效".into());
        };
        let code = v["code"].as_i64();
        if code == Some(12151) {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if matches!(code, Some(0) | Some(200)) {
            let d = &v["data"];
            if let Some(uid) = d["uid"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| d["userId"].as_str().filter(|s| !s.is_empty()))
            {
                return Ok(uid.to_owned());
            }
            if let Some(n) = d["uid"].as_i64().or_else(|| d["userId"].as_i64()) {
                return Ok(n.to_string());
            }
        }
        break;
    }
    Err("未能从登录状态获取 WorkBuddy 用户 ID".into())
}

fn fetch_workbuddy_personal_uid(
    agent: &ureq::Agent,
    edition: WorkBuddyEdition,
    token: &str,
    domain: &str,
) -> Result<String, String> {
    let url = format!("{}/v2/plugin/accounts", edition.origin);
    let mut req = agent
        .get(&url)
        .set("Accept", "application/json")
        .set("X-Client-Platform", "web")
        .set("Authorization", &format!("Bearer {token}"));
    if !domain.is_empty() {
        req = req.set("X-Domain", domain);
    }
    let resp = req
        .call()
        .map_err(|e| format!("读取 WorkBuddy 账号信息失败: {e}"))?;
    let raw = resp.into_string().unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    for acc in v["data"]["accounts"].as_array().into_iter().flatten() {
        let is_ent = acc["isCurrentOneIdEnterprise"].as_bool().unwrap_or(false)
            || !acc["enterpriseId"].as_str().unwrap_or_default().is_empty();
        if !is_ent {
            if let Some(uid) = acc["uid"].as_str().filter(|s| !s.is_empty()) {
                return Ok(uid.to_owned());
            }
        }
    }
    Err("请使用 WorkBuddy 个人账号登录".into())
}

fn find_chromium_browser() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(p) = std::env::var_os(var).filter(|s| !s.is_empty()) {
            roots.push(PathBuf::from(p));
        }
    }
    for root in roots {
        for rel in [
            r"Microsoft\Edge\Application\msedge.exe",
            r"Google\Chrome\Application\chrome.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
        ] {
            let candidate = root.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn run_isolated_browser_cookie_flow(
    source: BrimSource,
    login_url: &str,
    domains: &[&str],
    cancel: &AtomicBool,
    send: &dyn Fn(AuthProgress),
) -> Result<String, String> {
    let Some(browser) = find_chromium_browser() else {
        open_browser_url(login_url)?;
        return Err("未找到 Edge 或 Chrome 自动回读浏览器；已在默认浏览器打开登录页，请在设置中粘贴 Cookie。".into());
    };
    let profile_dir = std::env::temp_dir().join(format!(
        "auraisle-login-{}-{}",
        source.key(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let _ = std::fs::create_dir_all(&profile_dir);

    let mut child = std::process::Command::new(&browser)
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .args([
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-mode",
            "--new-window",
            login_url,
        ])
        .spawn()
        .map_err(|e| format!("无法启动浏览器窗口: {e}"))?;

    send(AuthProgress::Waiting {
        message: format!("请在弹出的浏览器窗口中登录 {}，完成后关闭该窗口（或等待自动检测）。", source.name()),
        device_code: None,
    });

    let deadline = Instant::now() + Duration::from_secs(600);
    let mut captured: Option<String> = None;
    let mut cdp_endpoint: Option<(u16, String)> = None;

    while Instant::now() < deadline {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err("已取消登录".into());
        }
        let exited = child.try_wait().ok().flatten().is_some();
        if !exited && cdp_endpoint.is_none() {
            cdp_endpoint = std::fs::read_to_string(profile_dir.join("DevToolsActivePort"))
                .ok()
                .and_then(|raw| parse_cdp_devtools_port(&raw));
        }
        let candidate = cdp_endpoint
            .as_ref()
            .filter(|_| !exited)
            .and_then(|(port, ws_url)| try_read_cdp_cookies(source, *port, ws_url, domains))
            .or_else(|| try_read_profile_cookies(source, &profile_dir, domains));
        if let Some(session_json) = candidate {
            let valid = match source {
                BrimSource::MiMo => validate_mimo_session(&session_json),
                BrimSource::Doubao | BrimSource::Dola => validate_doubao_session(
                    if source == BrimSource::Dola { DOUBAO_INTL } else { DOUBAO_CHINA },
                    &session_json,
                ),
                _ => false,
            };
            if valid {
                captured = Some(session_json);
                if !exited {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                break;
            }
        }
        if exited {
            // 浏览器已关闭：再等待 500ms 确保 Cookies 落盘后再读一次。
            std::thread::sleep(Duration::from_millis(500));
            if let Some(session_json) = try_read_profile_cookies(source, &profile_dir, domains) {
                let valid = match source {
                    BrimSource::MiMo => validate_mimo_session(&session_json),
                    BrimSource::Doubao | BrimSource::Dola => validate_doubao_session(
                        if source == BrimSource::Dola { DOUBAO_INTL } else { DOUBAO_CHINA },
                        &session_json,
                    ),
                    _ => false,
                };
                if valid {
                    captured = Some(session_json);
                }
            }
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }

    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = std::fs::remove_dir_all(&profile_dir);

    let Some(sess) = captured else {
        return Err(format!("未检测到有效的 {} 登录凭据，请完成登录后再试（或直接粘贴 Cookie）。", source.name()));
    };
    save_shared_session(source, &sess)?;
    Ok(format!("{} 已登录", source.name()))
}

fn parse_cdp_devtools_port(raw: &str) -> Option<(u16, String)> {
    let mut lines = raw.lines();
    let port: u16 = lines.next()?.trim().parse().ok().filter(|&p| p > 0)?;
    let path = lines
        .next()
        .map(str::trim)
        .filter(|p| p.starts_with("/devtools/browser/") && !p.contains(['?', '#', '\r', '\n']))?;
    Some((port, format!("ws://127.0.0.1:{port}{path}")))
}

#[cfg(not(windows))]
fn try_read_cdp_cookies(
    _source: BrimSource,
    _port: u16,
    _ws_url: &str,
    _domains: &[&str],
) -> Option<String> {
    None
}

#[cfg(windows)]
fn try_read_cdp_cookies(
    source: BrimSource,
    port: u16,
    ws_url: &str,
    domains: &[&str],
) -> Option<String> {
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use tungstenite::{Message, client::client_with_config, protocol::WebSocketConfig};

    let stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_secs(2),
    )
    .ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let config = WebSocketConfig::default()
        .read_buffer_size(8192)
        .max_message_size(Some(4 * 1024 * 1024))
        .max_frame_size(Some(4 * 1024 * 1024));
    let (mut socket, _) = client_with_config(ws_url, stream, Some(config)).ok()?;
    socket
        .send(Message::Text(
            json!({"id": 1, "method": "Storage.getCookies", "params": {}})
                .to_string()
                .into(),
        ))
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut result_val = None;
    while Instant::now() < deadline {
        match socket.read() {
            Ok(Message::Text(raw)) => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if v["id"] == 1 {
                        result_val = v.get("result").cloned();
                        break;
                    }
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            _ => {}
        }
    }
    let _ = socket.close(None);
    let cookies = result_val?.get("cookies")?.as_array()?.clone();
    let mut mimo_api_cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut mimo_acct_cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut site_cookies: BTreeMap<String, String> = BTreeMap::new();
    for entry in cookies {
        let host = entry["domain"].as_str().unwrap_or_default();
        if !domains
            .iter()
            .any(|d| host.eq_ignore_ascii_case(d) || host.ends_with(d))
        {
            continue;
        }
        let name = entry["name"].as_str().unwrap_or_default();
        let val = entry["value"].as_str().unwrap_or_default();
        if name.is_empty() || val.is_empty() || val.contains(';') {
            continue;
        }
        if source == BrimSource::MiMo {
            if host.contains("xiaomi.com") {
                mimo_acct_cookies.insert(name.to_owned(), val.to_owned());
            } else {
                mimo_api_cookies.insert(name.to_owned(), val.to_owned());
            }
        } else {
            site_cookies.insert(name.to_owned(), val.to_owned());
        }
    }
    if source == BrimSource::MiMo {
        let join = |m: BTreeMap<String, String>| -> String {
            m.into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let cookie = join(mimo_api_cookies);
        let account = join(mimo_acct_cookies);
        if cookie.is_empty() {
            return None;
        }
        return serde_json::to_string(&json!({
            "cookie": cookie,
            "account": account,
            "agent": "Mozilla/5.0"
        }))
        .ok();
    }
    if site_cookies.is_empty() {
        return None;
    }
    let cookie_str = site_cookies
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    serde_json::to_string(&json!({ "cookie": cookie_str })).ok()
}

fn try_read_profile_cookies(
    source: BrimSource,
    profile_dir: &Path,
    domains: &[&str],
) -> Option<String> {
    let local_state = profile_dir.join("Local State");
    let cookie_db = [
        profile_dir.join("Default").join("Network").join("Cookies"),
        profile_dir.join("Default").join("Cookies"),
    ]
    .into_iter()
    .find(|p| p.is_file())?;

    // 复制到临时文件以避开运行中的 Chromium WAL/锁。
    let snap = profile_dir.join("cookies.snap.db");
    if std::fs::copy(&cookie_db, &snap).is_err() {
        return None;
    }
    let res = read_cookies_from_snap(source, &local_state, &snap, domains);
    let _ = std::fs::remove_file(&snap);
    res
}

fn read_cookies_from_snap(
    source: BrimSource,
    local_state: &Path,
    cookie_db: &Path,
    domains: &[&str],
) -> Option<String> {
    let db = SqliteDb::open_readonly(cookie_db).ok()?;
    let rows = db
        .query_blobs(
            "SELECT host_key, name, value, encrypted_value FROM cookies",
            &[],
        )
        .ok()?;
    let mut mimo_api_cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut mimo_acct_cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut site_cookies: BTreeMap<String, String> = BTreeMap::new();

    for row in rows {
        let host = row
            .first()
            .and_then(|c| c.as_ref())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        if !domains
            .iter()
            .any(|d| host.eq_ignore_ascii_case(d) || host.ends_with(d))
        {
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
        } else if let Some(enc) = row.get(3).and_then(|c| c.as_ref()).filter(|b| !b.is_empty()) {
            match decrypt_chromium_utf8(local_state, enc) {
                Ok(v) => v,
                Err(_) => continue,
            }
        } else {
            continue;
        };
        if val.is_empty() {
            continue;
        }
        if source == BrimSource::MiMo {
            if host.contains("xiaomi.com") {
                mimo_acct_cookies.insert(name, val);
            } else {
                mimo_api_cookies.insert(name, val);
            }
        } else {
            site_cookies.insert(name, val);
        }
    }

    if source == BrimSource::MiMo {
        let join = |m: BTreeMap<String, String>| -> String {
            m.into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let cookie = join(mimo_api_cookies);
        let account = join(mimo_acct_cookies);
        if cookie.is_empty() {
            return None;
        }
        let _ = mimo_cookie_value(&cookie, "serviceToken");
        return serde_json::to_string(&json!({
            "cookie": cookie,
            "account": account,
            "agent": "Mozilla/5.0"
        }))
        .ok();
    }

    if site_cookies.is_empty() {
        return None;
    }
    let cookie_str = site_cookies
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    serde_json::to_string(&json!({ "cookie": cookie_str })).ok()
}
