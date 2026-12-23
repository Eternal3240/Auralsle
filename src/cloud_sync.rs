//! 跨设备自动加密同步与回滚快照：
//! - 支持本地同步文件夹（OneDrive / 坚果云目录）与 WebDAV（Basic Auth + 凭据管理器）
//! - 可选 AES-256-GCM + PBKDF2-HMAC-SHA256 端到端加密（口令仅存 Windows 凭据管理器）
//! - 严格剥离一切 API Key / Token / 邮箱日历凭据 / 剪贴板原文，拉取前自动生成最近 5 份回滚快照

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use eframe::egui;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_ROLLBACKS: usize = 5;
const PBKDF2_ITERS: u32 = 100_000;
const BUNDLE_FILE_NAME: &str = "auraisle-sync-bundle.json";
const KEYRING_SERVICE: &str = "Auralsle.CloudSync";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum SyncMode {
    #[default]
    Disabled = 0,
    LocalFolder = 1,
    WebDav = 2,
}

impl SyncMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::LocalFolder,
            2 => Self::WebDav,
            _ => Self::Disabled,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    pub mode: SyncMode,
    #[serde(default)]
    pub local_folder: String,
    #[serde(default)]
    pub webdav_url: String,
    #[serde(default)]
    pub webdav_username: String,
    #[serde(default = "default_interval_mins")]
    pub auto_sync_interval_mins: u32,
    #[serde(default = "default_true")]
    pub e2e_enabled: bool,
}

fn default_interval_mins() -> u32 {
    30
}

fn default_true() -> bool {
    true
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            mode: SyncMode::Disabled,
            local_folder: String::new(),
            webdav_url: String::new(),
            webdav_username: String::new(),
            auto_sync_interval_mins: 30,
            e2e_enabled: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncBundle {
    pub format_version: u32,
    pub exported_at: i64,
    pub device_name: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct SyncEnvelope {
    encrypted: bool,
    v: u32,
    #[serde(default)]
    salt_b64: String,
    #[serde(default)]
    nonce_b64: String,
    #[serde(default)]
    payload_b64: String,
    #[serde(default)]
    bundle: Option<SyncBundle>,
}

#[derive(Clone, Debug, Default)]
pub struct SyncRuntimeStatus {
    pub busy: bool,
    pub status_msg: String,
    pub is_error: bool,
    pub needs_reload: bool,
    pub last_sync_unix: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncOp {
    Push,
    Pull,
}

static SYNC_CFG: OnceLock<Mutex<SyncConfig>> = OnceLock::new();
static SYNC_STATUS: OnceLock<Mutex<SyncRuntimeStatus>> = OnceLock::new();

fn config_path() -> PathBuf {
    crate::model::config_dir().join("sync_config.json")
}

fn rollback_dir() -> PathBuf {
    crate::model::config_dir().join("sync_rollback")
}

fn cfg_mtx() -> &'static Mutex<SyncConfig> {
    SYNC_CFG.get_or_init(|| {
        let loaded = std::fs::read(config_path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<SyncConfig>(&raw).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

fn status_mtx() -> &'static Mutex<SyncRuntimeStatus> {
    SYNC_STATUS.get_or_init(|| Mutex::new(SyncRuntimeStatus::default()))
}

pub fn get_config() -> SyncConfig {
    cfg_mtx().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn save_config(mut next: SyncConfig) {
    next.auto_sync_interval_mins = next.auto_sync_interval_mins.clamp(5, 1440);
    if let Ok(mut g) = cfg_mtx().lock() {
        *g = next.clone();
    }
    let bytes = serde_json::to_vec_pretty(&next).unwrap_or_default();
    let path = config_path();
    if cfg!(test) {
        if let Some(p) = path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = crate::model::atomic_write(&path, &bytes);
    } else {
        std::thread::spawn(move || {
            if let Some(p) = path.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let _ = crate::model::atomic_write(&path, &bytes);
        });
    }
}

pub fn runtime_status() -> SyncRuntimeStatus {
    status_mtx().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn take_reload_pending() -> bool {
    if let Ok(mut g) = status_mtx().lock() {
        if g.needs_reload {
            g.needs_reload = false;
            return true;
        }
    }
    false
}

#[cfg(windows)]
pub fn read_secret(slot: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, slot)
        .map_err(|e| format!("无法访问系统凭据管理器：{e}"))?;
    match entry.get_password() {
        Ok(pw) if !pw.is_empty() => Ok(Some(pw)),
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("读取凭据 {slot} 失败：{e}")),
    }
}

#[cfg(windows)]
pub fn save_secret(slot: &str, value: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, slot)
        .map_err(|e| format!("无法访问系统凭据管理器：{e}"))?;
    if value.trim().is_empty() {
        let _ = entry.delete_credential();
        return Ok(());
    }
    entry
        .set_password(value.trim())
        .map_err(|e| format!("保存凭据 {slot} 失败：{e}"))
}

#[cfg(not(windows))]
pub fn read_secret(_slot: &str) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(not(windows))]
pub fn save_secret(_slot: &str, _value: &str) -> Result<(), String> {
    Err("当前平台暂不支持系统凭据管理器".to_string())
}

pub fn is_sensitive_field_name(key: &str) -> bool {
    let low = key.trim().to_ascii_lowercase();
    low.contains("key")
        || low.contains("secret")
        || low.contains("token")
        || low.contains("password")
        || low.contains("passwd")
        || low.contains("cookie")
        || low.contains("credential")
        || low.contains("passphrase")
        || low.contains("sessionid")
}

fn sanitize_settings_txt(raw: &str) -> String {
    raw.lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return true;
            }
            if let Some((k, _)) = trimmed.split_once('=') {
                !is_sensitive_field_name(k)
            } else {
                true
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn sanitize_json_str(raw: &str) -> String {
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    fn strip_obj(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(map) => {
                map.retain(|k, _| !is_sensitive_field_name(k));
                for child in map.values_mut() {
                    strip_obj(child);
                }
            }
            serde_json::Value::Array(arr) => {
                for child in arr.iter_mut() {
                    strip_obj(child);
                }
            }
            _ => {}
        }
    }
    strip_obj(&mut val);
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw.to_string())
}

const WHITELIST_SYNC_FILES: &[&str] = &[
    "settings.txt",
    "ai-status-mod.json",
    "snippets.json",
    "scenes.json",
    "todo.txt",
    "local-calendar.json",
    "courses.json",
    "launcher_frecency.json",
    "translation.json",
];

/// 构建仅含个人偏好与工作流数据的无密钥同步包（严禁含剪贴板历史、API Key、Token 与邮箱/日历密码）。
pub fn build_bundle_from_dir(dir: &Path) -> SyncBundle {
    let mut files = BTreeMap::new();
    for &fname in WHITELIST_SYNC_FILES {
        let path = dir.join(fname);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let sanitized = if fname == "settings.txt" {
            sanitize_settings_txt(&raw)
        } else if fname.ends_with(".json") {
            sanitize_json_str(&raw)
        } else {
            raw
        };
        files.insert(fname.to_string(), sanitized);
    }
    let device_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "AuraIsle-PC".to_string());
    SyncBundle {
        format_version: 1,
        exported_at: chrono::Utc::now().timestamp(),
        device_name,
        files,
    }
}

/// 将同步包内容写回目标配置目录，仅写入白名单内安全文件名。
pub fn apply_bundle_to_dir(dir: &Path, bundle: &SyncBundle) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let mut written = 0usize;
    for (fname, content) in &bundle.files {
        if !WHITELIST_SYNC_FILES.contains(&fname.as_str()) {
            continue;
        }
        let target = dir.join(fname);
        let clean = if fname == "settings.txt" {
            sanitize_settings_txt(content)
        } else if fname.ends_with(".json") {
            sanitize_json_str(content)
        } else {
            content.clone()
        };
        crate::model::atomic_write(&target, clean.as_bytes())
            .map_err(|e| format!("写入 {fname} 失败：{e}"))?;
        written += 1;
    }
    Ok(written)
}

fn derive_aes_key(passphrase: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    let iters = NonZeroU32::new(PBKDF2_ITERS).unwrap();
    pbkdf2::derive(PBKDF2_HMAC_SHA256, iters, salt, passphrase.as_bytes(), &mut key);
    key
}

pub fn encode_bundle(bundle: &SyncBundle, e2e_passphrase: Option<&str>) -> Result<Vec<u8>, String> {
    let clean_pass = e2e_passphrase.map(str::trim).filter(|s| !s.is_empty());
    let Some(pass) = clean_pass else {
        let env = SyncEnvelope {
            encrypted: false,
            v: 1,
            salt_b64: String::new(),
            nonce_b64: String::new(),
            payload_b64: String::new(),
            bundle: Some(bundle.clone()),
        };
        return serde_json::to_vec_pretty(&env).map_err(|e| format!("序列化同步包失败：{e}"));
    };

    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut salt)
        .map_err(|_| "生成加密随机盐失败".to_string())?;
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "生成随机向量失败".to_string())?;

    let raw_key = derive_aes_key(pass, &salt);
    let unbound = UnboundKey::new(&AES_256_GCM, &raw_key)
        .map_err(|_| "初始化 AES-256-GCM 密钥失败".to_string())?;
    let key = LessSafeKey::new(unbound);
    let mut in_out =
        serde_json::to_vec(bundle).map_err(|e| format!("序列化同步包失败：{e}"))?;
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(b"auraisle-sync-v1".as_slice()),
        &mut in_out,
    )
    .map_err(|_| "AES-256-GCM 加密失败".to_string())?;

    let env = SyncEnvelope {
        encrypted: true,
        v: 1,
        salt_b64: BASE64.encode(salt),
        nonce_b64: BASE64.encode(nonce_bytes),
        payload_b64: BASE64.encode(in_out),
        bundle: None,
    };
    serde_json::to_vec_pretty(&env).map_err(|e| format!("序列化加密信封失败：{e}"))
}

pub fn decode_bundle(raw: &[u8], e2e_passphrase: Option<&str>) -> Result<SyncBundle, String> {
    let env: SyncEnvelope =
        serde_json::from_slice(raw).map_err(|e| format!("远端同步文件格式无效：{e}"))?;
    if !env.encrypted {
        return env
            .bundle
            .ok_or_else(|| "明文同步信封缺少内容".to_string());
    }
    let pass = e2e_passphrase
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "远端数据已启用端到端加密，请先填写 E2E 解密口令".to_string())?;

    let salt = BASE64
        .decode(env.salt_b64.as_bytes())
        .map_err(|_| "同步盐值解码失败".to_string())?;
    let nonce_vec = BASE64
        .decode(env.nonce_b64.as_bytes())
        .map_err(|_| "同步向量解码失败".to_string())?;
    let nonce_bytes: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| "同步向量长度无效".to_string())?;
    let mut ct = BASE64
        .decode(env.payload_b64.as_bytes())
        .map_err(|_| "同步密文解码失败".to_string())?;

    let raw_key = derive_aes_key(pass, &salt);
    let unbound = UnboundKey::new(&AES_256_GCM, &raw_key)
        .map_err(|_| "初始化解密密钥失败".to_string())?;
    let key = LessSafeKey::new(unbound);
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(b"auraisle-sync-v1".as_slice()),
            &mut ct,
        )
        .map_err(|_| "解密失败：端到端加密口令错误或数据已被篡改".to_string())?;
    serde_json::from_slice(plain).map_err(|e| format!("解析同步内容失败：{e}"))
}

/// 生成本机回滚快照并按最新时间仅保留最近 5 份。
pub fn save_rollback_snapshot(cfg_dir: &Path, rdir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(rdir).map_err(|e| format!("创建回滚目录失败：{e}"))?;
    let bundle = build_bundle_from_dir(cfg_dir);
    let ts_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = rdir.join(format!("rollback-{ts_ms}.json"));
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|e| format!("序列化回滚失败：{e}"))?;
    crate::model::atomic_write(&path, &bytes).map_err(|e| format!("写入回滚失败：{e}"))?;
    prune_rollbacks(rdir, MAX_ROLLBACKS);
    Ok(path)
}

fn prune_rollbacks(rdir: &Path, keep: usize) {
    let mut files = list_rollback_paths_in(rdir);
    for old in files.drain(keep.min(files.len())..) {
        let _ = std::fs::remove_file(old);
    }
}

fn list_rollback_paths_in(rdir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(rdir) else {
        return Vec::new();
    };
    let mut items: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?.to_string();
            if name.starts_with("rollback-") && name.ends_with(".json") && p.is_file() {
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, p)| p).collect()
}

pub fn list_rollbacks() -> Vec<(String, PathBuf)> {
    list_rollback_paths_in(&rollback_dir())
        .into_iter()
        .map(|p| {
            let lbl = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("rollback")
                .to_string();
            (lbl, p)
        })
        .collect()
}

pub fn restore_rollback_to(cfg_dir: &Path, rollback_path: &Path) -> Result<usize, String> {
    let raw = std::fs::read(rollback_path).map_err(|e| format!("读取回滚快照失败：{e}"))?;
    let bundle: SyncBundle =
        serde_json::from_slice(&raw).map_err(|e| format!("回滚快照损坏：{e}"))?;
    apply_bundle_to_dir(cfg_dir, &bundle)
}

pub fn restore_rollback_file(path: &Path) -> Result<usize, String> {
    restore_rollback_to(&crate::model::config_dir(), path)
}

pub fn push_to_local_folder(
    cfg_dir: &Path,
    folder: &Path,
    passphrase: Option<&str>,
) -> Result<(), String> {
    if folder.as_os_str().is_empty() {
        return Err("请先选择同步文件夹路径".to_string());
    }
    std::fs::create_dir_all(folder).map_err(|e| format!("无法访问同步文件夹：{e}"))?;
    let bundle = build_bundle_from_dir(cfg_dir);
    let encoded = encode_bundle(&bundle, passphrase)?;
    let dest = folder.join(BUNDLE_FILE_NAME);
    crate::model::atomic_write(&dest, &encoded).map_err(|e| format!("写入同步文件失败：{e}"))
}

pub fn pull_from_local_folder(
    cfg_dir: &Path,
    rdir: &Path,
    folder: &Path,
    passphrase: Option<&str>,
) -> Result<usize, String> {
    let src = folder.join(BUNDLE_FILE_NAME);
    if !src.is_file() {
        return Err(format!("同步目录中未找到 {BUNDLE_FILE_NAME}"));
    }
    let raw = std::fs::read(&src).map_err(|e| format!("读取同步文件失败：{e}"))?;
    let bundle = decode_bundle(&raw, passphrase)?;
    let _ = save_rollback_snapshot(cfg_dir, rdir)?;
    apply_bundle_to_dir(cfg_dir, &bundle)
}

fn webdav_target_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || (!trimmed.starts_with("http://") && !trimmed.starts_with("https://")) {
        return Err("请输入合法的 WebDAV URL（http:// 或 https://）".to_string());
    }
    if trimmed.ends_with(".json") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("{trimmed}/{BUNDLE_FILE_NAME}"))
    }
}

fn webdav_auth_header(user: &str, pass: &str) -> String {
    format!("Basic {}", BASE64.encode(format!("{user}:{pass}")))
}

fn execute_sync_blocking(
    cfg: &SyncConfig,
    op: SyncOp,
    pass_override: Option<&str>,
    wd_pass_override: Option<&str>,
) -> Result<String, String> {
    let cfg_dir = crate::model::config_dir();
    let rdir = rollback_dir();
    let e2e_pass = if cfg.e2e_enabled {
        pass_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| read_secret("e2e_passphrase").ok().flatten())
    } else {
        None
    };

    match cfg.mode {
        SyncMode::Disabled => Err("同步尚未开启，请先选择同步方式".to_string()),
        SyncMode::LocalFolder => {
            let folder = PathBuf::from(cfg.local_folder.trim());
            match op {
                SyncOp::Push => {
                    push_to_local_folder(&cfg_dir, &folder, e2e_pass.as_deref())?;
                    Ok("已加密推送至本地同步目录".to_string())
                }
                SyncOp::Pull => {
                    let count =
                        pull_from_local_folder(&cfg_dir, &rdir, &folder, e2e_pass.as_deref())?;
                    Ok(format!("已拉取 {count} 个配置文件（已自动备份回滚点）"))
                }
            }
        }
        SyncMode::WebDav => {
            let url = webdav_target_url(&cfg.webdav_url)?;
            let user = cfg.webdav_username.trim();
            let wd_pass = wd_pass_override
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| read_secret("webdav_password").ok().flatten())
                .unwrap_or_default();
            if user.is_empty() || wd_pass.is_empty() {
                return Err("请填写 WebDAV 用户名并保存密码到系统凭据管理器".to_string());
            }
            let auth = webdav_auth_header(user, &wd_pass);
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(std::time::Duration::from_secs(10))
                .timeout_read(std::time::Duration::from_secs(20))
                .build();
            match op {
                SyncOp::Push => {
                    let bundle = build_bundle_from_dir(&cfg_dir);
                    let payload = encode_bundle(&bundle, e2e_pass.as_deref())?;
                    agent
                        .put(&url)
                        .set("Authorization", &auth)
                        .set("Content-Type", "application/json")
                        .send_bytes(&payload)
                        .map_err(|e| format!("WebDAV 上传失败：{e}"))?;
                    Ok("已加密推送至 WebDAV".to_string())
                }
                SyncOp::Pull => {
                    let resp = agent
                        .get(&url)
                        .set("Authorization", &auth)
                        .call()
                        .map_err(|e| format!("WebDAV 下载失败：{e}"))?;
                    let mut raw = Vec::new();
                    use std::io::Read;
                    resp.into_reader()
                        .take(8 * 1024 * 1024)
                        .read_to_end(&mut raw)
                        .map_err(|e| format!("读取 WebDAV 响应失败：{e}"))?;
                    let bundle = decode_bundle(&raw, e2e_pass.as_deref())?;
                    let _ = save_rollback_snapshot(&cfg_dir, &rdir)?;
                    let count = apply_bundle_to_dir(&cfg_dir, &bundle)?;
                    Ok(format!("已从 WebDAV 拉取 {count} 个文件（已自动备份回滚点）"))
                }
            }
        }
    }
}

pub fn trigger_sync_async(
    op: SyncOp,
    e2e_override: Option<String>,
    wd_override: Option<String>,
    ctx: egui::Context,
) {
    if cfg!(test) {
        return;
    }
    let cfg = get_config();
    {
        let Ok(mut st) = status_mtx().lock() else {
            return;
        };
        if st.busy {
            return;
        }
        st.busy = true;
        st.is_error = false;
        st.status_msg = match op {
            SyncOp::Push => "正在推送同步包…".to_string(),
            SyncOp::Pull => "正在拉取并校验同步包…".to_string(),
        };
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let res = execute_sync_blocking(
            &cfg,
            op,
            e2e_override.as_deref(),
            wd_override.as_deref(),
        );
        let now_unix = chrono::Utc::now().timestamp();
        if let Ok(mut st) = status_mtx().lock() {
            st.busy = false;
            st.last_sync_unix = now_unix;
            match res {
                Ok(msg) => {
                    st.is_error = false;
                    st.status_msg = msg;
                    if op == SyncOp::Pull {
                        st.needs_reload = true;
                    }
                }
                Err(err) => {
                    st.is_error = true;
                    st.status_msg = err;
                }
            }
        }
        ctx.request_repaint();
    });
}

/// 后台定时自动同步判定（锁屏及 20% 以下低电不触发）。
pub fn tick_auto_sync(
    now_unix: i64,
    screen_locked: bool,
    battery_pct: u8,
    battery_charging: bool,
    ctx: &egui::Context,
) {
    if cfg!(test) || screen_locked || (!battery_charging && battery_pct > 0 && battery_pct <= 20) {
        return;
    }
    let cfg = get_config();
    if cfg.mode == SyncMode::Disabled {
        return;
    }
    let interval_secs = (cfg.auto_sync_interval_mins.max(5) as i64) * 60;
    let should_run = status_mtx()
        .lock()
        .map(|st| !st.busy && (st.last_sync_unix == 0 || now_unix - st.last_sync_unix >= interval_secs))
        .unwrap_or(false);
    if should_run {
        trigger_sync_async(SyncOp::Push, None, None, ctx.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e2e_aes256_gcm_roundtrip_and_wrong_passphrase_fails() {
        let mut files = BTreeMap::new();
        files.insert("todo.txt".to_string(), "o|-|测试待办\n".to_string());
        let bundle = SyncBundle {
            format_version: 1,
            exported_at: 1700000000,
            device_name: "DEV-A".to_string(),
            files,
        };
        let sealed = encode_bundle(&bundle, Some("my-secret-pass-2026")).unwrap();
        let plain_str = String::from_utf8_lossy(&sealed).to_string();
        assert!(!plain_str.contains("测试待办"), "E2E 密文中不能含明文数据");

        assert!(decode_bundle(&sealed, Some("wrong-pass")).is_err());
        let unsealed = decode_bundle(&sealed, Some("my-secret-pass-2026")).unwrap();
        assert_eq!(unsealed, bundle);
    }

    #[test]
    fn sync_bundle_excludes_secret_keys_and_tokens() {
        let dir = std::env::temp_dir().join(format!("auralsle-sync-sec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.txt"),
            "skin=dark\nqweather_key=SECRET123\napi_token=ABC\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("ai-status-mod.json"),
            r#"{"aora_shape":72,"qweather_api_key":"TOPSECRET","secret_token":"XYZ"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("clipboard.json"), r#"[{"text":"should not sync"}]"#).unwrap();

        let bundle = build_bundle_from_dir(&dir);
        let _ = std::fs::remove_dir_all(&dir);

        assert!(!bundle.files.contains_key("clipboard.json"));
        let stxt = &bundle.files["settings.txt"];
        assert!(stxt.contains("skin=dark"));
        assert!(!stxt.contains("SECRET123"));
        assert!(!stxt.contains("ABC"));

        let sjson = &bundle.files["ai-status-mod.json"];
        assert!(sjson.contains("72"));
        assert!(!sjson.contains("TOPSECRET"));
        assert!(!sjson.contains("XYZ"));
    }

    #[test]
    fn local_folder_push_pull_and_rollback_prunes_to_5() {
        let base = std::env::temp_dir().join(format!("auralsle-sync-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("dev_a");
        let dst_dir = base.join("dev_b");
        let cloud_dir = base.join("cloud");
        let rb_dir = base.join("rollback");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        std::fs::write(src_dir.join("todo.txt"), "o|-|来自A的待办\n").unwrap();
        std::fs::write(dst_dir.join("todo.txt"), "o|-|原有B待办\n").unwrap();

        push_to_local_folder(&src_dir, &cloud_dir, Some("sync-pass-1")).unwrap();
        std::fs::create_dir_all(&rb_dir).unwrap();
        for i in 0..7u64 {
            std::fs::write(rb_dir.join(format!("rollback-{i:04}.json")), "{}").unwrap();
        }
        let pulled = pull_from_local_folder(&dst_dir, &rb_dir, &cloud_dir, Some("sync-pass-1")).unwrap();
        assert!(pulled >= 1);
        let dst_todo = std::fs::read_to_string(dst_dir.join("todo.txt")).unwrap();
        assert!(dst_todo.contains("来自A的待办"));

        let rollbacks = list_rollback_paths_in(&rb_dir);
        assert_eq!(rollbacks.len(), MAX_ROLLBACKS);
        let _ = std::fs::remove_dir_all(&base);
    }
}
