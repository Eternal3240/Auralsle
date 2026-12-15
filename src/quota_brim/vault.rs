//! 配额配置 (`quota-brim.json`)、DPAPI `SecretVault` 密钥读写、旧 `ai-quota.json` 一次性迁移与本机工具自动发现。

use crate::crypto_win::SecretVault;
use crate::quota_brim::catalog::{BUILTIN_SOURCES, BrimSource};
use crate::quota_brim::metrics::{QuotaRingStyle, now_epoch_secs};
use serde::{Deserialize, Serialize};
use ring::digest;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = "quota-brim.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntrySecrets {
    pub api_key: String,
    pub secret_key: String,
    pub session: String,
}

impl EntrySecrets {
    pub fn combined_ak_sk(&self) -> String {
        if self.secret_key.is_empty() {
            self.api_key.clone()
        } else {
            format!("{}\n{}", self.api_key.trim(), self.secret_key.trim())
        }
    }

    pub fn redacted_terms(&self) -> Vec<String> {
        let mut terms = Vec::new();
        for t in [&self.api_key, &self.secret_key, &self.session] {
            let trimmed = t.trim();
            if trimmed.len() >= 4 {
                terms.push(trimmed.to_owned());
            }
        }
        terms
    }

    pub fn revision_hash(&self) -> String {
        let mut h = digest::Context::new(&digest::SHA256);
        h.update(self.api_key.as_bytes());
        h.update(b"\0");
        h.update(self.secret_key.as_bytes());
        h.update(b"\0");
        h.update(self.session.as_bytes());
        let d = h.finish();
        let b = d.as_ref();
        format!("{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3])
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrimEntry {
    pub id: String,
    pub source: BrimSource,
    #[serde(default)]
    pub alias: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub pinned: bool,
    /// 自定义站点地址（New API / Sub2API / Custom）。
    #[serde(default)]
    pub site: String,
    /// 自定义站点用户 ID（如 New API `New-Api-User` 或内部脚本附加标识）。
    #[serde(default)]
    pub user_id: String,
    /// 允许自定义/中转站使用非本机纯 HTTP。
    #[serde(default)]
    pub allow_http: bool,
    /// 自定义 JS 脚本 (`Custom` 使用；内置脚本来源忽略此字段)。
    #[serde(default)]
    pub script: String,
    /// Claude / Grok Bot：是否在线查询账号 API（false = 仅读本机用量记录）。
    #[serde(default = "default_true")]
    pub quota_online: bool,
    /// Antigravity：桌面版与 IDE 都未运行时是否回退通过 CLI 读取。
    #[serde(default)]
    pub antigravity_cli: bool,
    /// 余额型配额（无官方总额时）用户设定的目标余额。
    #[serde(default)]
    pub balance_target: Option<f64>,
    /// 单个非账户余额/消费指标的自定义目标值（metric.id -> target）。
    #[serde(default)]
    pub quota_targets: BTreeMap<String, f64>,
    /// 嵌套环模式下用户指定的最多 3 个指标 ID（空串表示留空该环）。
    #[serde(default)]
    pub ring_quotas: Vec<String>,
    /// 单环模式下用户指定的指标 ID。
    #[serde(default)]
    pub single_ring_quota: String,
    /// 持久化跨轮次记忆体（如 New API 今日消费基准）。
    #[serde(default)]
    pub memory: Option<String>,
    /// 本机源文件/槽位提示（兼容迁移用）。
    #[serde(default)]
    pub local_hint: String,
    /// 密钥变更版本号，改变时触发配置键失效与刷新。
    #[serde(default)]
    pub secret_revision: u64,
}

impl BrimEntry {
    pub fn new(source: BrimSource) -> Self {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self {
            id: format!("{}-{}", source.key(), ts),
            source,
            alias: source.name().to_owned(),
            enabled: true,
            pinned: true,
            site: source.default_site().to_owned(),
            user_id: String::new(),
            allow_http: false,
            script: if source == BrimSource::Custom {
                crate::quota_brim::script::EXAMPLE_CHINESE.to_owned()
            } else {
                String::new()
            },
            quota_online: true,
            antigravity_cli: false,
            balance_target: None,
            quota_targets: BTreeMap::new(),
            ring_quotas: Vec::new(),
            single_ring_quota: String::new(),
            memory: None,
            local_hint: String::new(),
            secret_revision: 0,
        }
    }

    pub fn display_name(&self) -> String {
        let trimmed = self.alias.trim();
        if trimmed.is_empty() || trimmed == self.source.name() {
            self.source.name().to_owned()
        } else {
            format!("{} · {trimmed}", self.source.name())
        }
    }

    pub fn reads_local_quota(&self) -> bool {
        self.source.has_online_switch() && !self.quota_online
    }

    pub fn request_key(&self, secrets: &EntrySecrets) -> String {
        let payload = format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.source.key(),
            self.site.trim(),
            self.user_id.trim(),
            self.script,
            secrets.revision_hash(),
            self.reads_local_quota(),
            self.antigravity_cli
        );
        let d = digest::digest(&digest::SHA256, payload.as_bytes());
        let mut hex = String::with_capacity(64);
        for b in d.as_ref() {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02X}");
        }
        if self.allow_http {
            format!("{hex}:http")
        } else {
            hex
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrimQuotaConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub compact: bool,
    #[serde(default)]
    pub selected: String,
    #[serde(default)]
    pub ring_style: QuotaRingStyle,
    #[serde(default)]
    pub ring_remaining: bool,
    #[serde(default = "default_refresh_secs")]
    pub refresh_interval_secs: u64,
    #[serde(default)]
    pub migrated_from_legacy: bool,
    #[serde(default)]
    pub entries: Vec<BrimEntry>,
}

impl Default for BrimQuotaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            compact: true,
            selected: String::new(),
            ring_style: QuotaRingStyle::Nested,
            ring_remaining: false,
            refresh_interval_secs: default_refresh_secs(),
            migrated_from_legacy: false,
            entries: Vec::new(),
        }
    }
}

impl BrimQuotaConfig {
    pub fn load_or_migrate(config_dir: &Path) -> Self {
        let brim_path = config_dir.join(CONFIG_FILE_NAME);
        if brim_path.exists() {
            if let Ok(raw) = std::fs::read(&brim_path) {
                if let Ok(mut cfg) = serde_json::from_slice::<Self>(&raw) {
                    cfg.normalize();
                    return cfg;
                }
            }
        }
        if let Some(mut migrated) = migrate_from_legacy_ai_quota(config_dir) {
            migrated.normalize();
            let _ = migrated.save_to_dir(config_dir);
            return migrated;
        }
        let mut fresh = Self::default();
        for &src in &BUILTIN_SOURCES {
            if is_source_detected(src) {
                fresh.entries.push(BrimEntry::new(src));
            }
        }
        if let Some(first) = fresh.entries.first() {
            fresh.selected = first.id.clone();
        }
        fresh
    }

    pub fn normalize(&mut self) {
        self.refresh_interval_secs = self.refresh_interval_secs.clamp(30, 3600);
        let mut seen = HashSet::new();
        self.entries.retain(|e| !e.id.trim().is_empty() && seen.insert(e.id.clone()));
        if !self.entries.is_empty() && !self.entries.iter().any(|e| e.id == self.selected) {
            self.selected = self.entries[0].id.clone();
        }
    }

    pub fn save_to_dir(&self, config_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(config_dir).map_err(|e| format!("无法创建配置目录: {e}"))?;
        let raw = serde_json::to_vec_pretty(self).map_err(|e| format!("序列化失败: {e}"))?;
        crate::model::atomic_write(&config_dir.join(CONFIG_FILE_NAME), &raw).map_err(|e| e.to_string())
    }

    pub fn pinned_indices(&self) -> Vec<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (e.enabled && e.pinned).then_some(i))
            .collect()
    }
}

fn default_true() -> bool {
    true
}

fn default_refresh_secs() -> u64 {
    120
}

pub fn secret_key_api(id: &str) -> String {
    format!("quota.{id}.api_key")
}

pub fn secret_key_secret(id: &str) -> String {
    format!("quota.{id}.secret_key")
}

pub fn secret_key_session(id: &str) -> String {
    format!("quota.{id}.session")
}

/// 跨行共享账号会话键（如火山方舟 OAuth、工作台/网页版浏览器登录）。
pub fn shared_session_vault_key(source: BrimSource) -> &'static str {
    match source {
        BrimSource::WorkBuddy => "quota.shared.workbuddy.session",
        BrimSource::WorkBuddyAi => "quota.shared.workbuddy_ai.session",
        BrimSource::MiMo => "quota.shared.mimo.session",
        BrimSource::Qianwen => "quota.shared.qianwen.session",
        BrimSource::QwenCloud => "quota.shared.qwencloud.session",
        BrimSource::Doubao => "quota.shared.doubao.session",
        BrimSource::Dola => "quota.shared.dola.session",
        BrimSource::VolcengineArk => "quota.shared.volcengine_ark.session",
        BrimSource::BytePlusArk => "quota.shared.byteplus_ark.session",
        _ => "quota.shared.generic.session",
    }
}

pub fn load_secrets(id: &str, source: BrimSource) -> EntrySecrets {
    if cfg!(test) {
        return EntrySecrets::default();
    }
    let api_key = SecretVault::get(&secret_key_api(id)).unwrap_or_default();
    let secret_key = SecretVault::get(&secret_key_secret(id)).unwrap_or_default();
    let session = SecretVault::get(&secret_key_session(id))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if source.needs_browser_signin() {
                SecretVault::get(shared_session_vault_key(source))
            } else {
                None
            }
        })
        .unwrap_or_default();
    EntrySecrets {
        api_key,
        secret_key,
        session,
    }
}

pub fn save_secrets(id: &str, secrets: &EntrySecrets) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    if secrets.api_key.is_empty() {
        SecretVault::remove(&secret_key_api(id))?;
    } else {
        SecretVault::set(&secret_key_api(id), secrets.api_key.trim())?;
    }
    if secrets.secret_key.is_empty() {
        SecretVault::remove(&secret_key_secret(id))?;
    } else {
        SecretVault::set(&secret_key_secret(id), secrets.secret_key.trim())?;
    }
    if secrets.session.is_empty() {
        SecretVault::remove(&secret_key_session(id))?;
    } else {
        SecretVault::set(&secret_key_session(id), secrets.session.trim())?;
    }
    Ok(())
}

pub fn remove_secrets(id: &str) {
    if cfg!(test) {
        return;
    }
    let _ = SecretVault::remove(&secret_key_api(id));
    let _ = SecretVault::remove(&secret_key_secret(id));
    let _ = SecretVault::remove(&secret_key_session(id));
}

pub fn save_shared_session(source: BrimSource, raw_json: &str) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    SecretVault::set(shared_session_vault_key(source), raw_json)
}

pub fn load_shared_session(source: BrimSource) -> Option<String> {
    if cfg!(test) {
        return None;
    }
    SecretVault::get(shared_session_vault_key(source)).filter(|s| !s.trim().is_empty())
}

pub fn clear_shared_session(source: BrimSource) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    SecretVault::remove(shared_session_vault_key(source))
}

/// 一次性从 AuraIsle 旧 `ai-quota.json` 迁移账号与设置到 `BrimQuotaConfig`。
pub fn migrate_from_legacy_ai_quota(config_dir: &Path) -> Option<BrimQuotaConfig> {
    let legacy_path = config_dir.join("ai-quota.json");
    let raw = std::fs::read(&legacy_path).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let mut cfg = BrimQuotaConfig {
        enabled: val["enabled"].as_bool().unwrap_or(true),
        compact: val["compact"].as_bool().unwrap_or(true),
        selected: val["selected"].as_str().unwrap_or_default().to_owned(),
        ring_style: QuotaRingStyle::Nested,
        ring_remaining: false,
        refresh_interval_secs: default_refresh_secs(),
        migrated_from_legacy: true,
        entries: Vec::new(),
    };
    if let Some(arr) = val["accounts"].as_array() {
        for item in arr {
            let Some(id) = item["id"].as_str().map(str::to_owned) else {
                continue;
            };
            let Some(prov_name) = item["provider"].as_str() else {
                continue;
            };
            let Some(source) = map_legacy_provider_name(prov_name) else {
                continue;
            };
            let alias = item["alias"].as_str().unwrap_or(source.name()).to_owned();
            let local_hint = item["source"].as_str().unwrap_or_default().to_owned();
            let enabled = item["enabled"].as_bool().unwrap_or(true);
            let pinned = item["pinned"].as_bool().unwrap_or(false);
            let mut entry = BrimEntry::new(source);
            entry.id = id.clone();
            entry.alias = alias;
            entry.local_hint = local_hint.clone();
            entry.enabled = enabled;
            entry.pinned = pinned;

            // 若旧 JSON 指向一个本地密钥 JSON 文件，尝试将 API Key / Session 迁入 DPAPI Vault。
            if !local_hint.is_empty() && !cfg!(test) {
                let p = PathBuf::from(&local_hint);
                if p.is_file() {
                    if let Ok(cred_raw) = std::fs::read_to_string(&p) {
                        if let Ok(cj) = serde_json::from_str::<serde_json::Value>(&cred_raw) {
                            if let Some(base) = cj["baseUrl"].as_str().or_else(|| cj["site"].as_str()) {
                                entry.site = BrimSource::normalize_site(base, true);
                            }
                            if let Some(uid) = cj["userId"].as_str() {
                                entry.user_id = uid.to_owned();
                            }
                            if let Some(script) = cj["script"].as_str() {
                                if source == BrimSource::Custom && !script.trim().is_empty() {
                                    entry.script = script.to_owned();
                                }
                            }
                            let key = cj["apiKey"]
                                .as_str()
                                .or_else(|| cj["api_key"].as_str())
                                .or_else(|| cj["accessToken"].as_str())
                                .or_else(|| cj["token"].as_str())
                                .unwrap_or_default()
                                .trim()
                                .to_owned();
                            if !key.is_empty() {
                                let _ = save_secrets(
                                    &id,
                                    &EntrySecrets {
                                        api_key: key,
                                        ..Default::default()
                                    },
                                );
                            }
                        }
                    }
                }
            }
            cfg.entries.push(entry);
        }
    }
    Some(cfg)
}

pub fn map_legacy_provider_name(name: &str) -> Option<BrimSource> {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "codex" => Some(BrimSource::Codex),
        "claude" | "claude code" => Some(BrimSource::Claude),
        "kimi" => Some(BrimSource::Kimi),
        "grok bot" | "grokbot" | "grok" => Some(BrimSource::GrokBot),
        "antigravity" => Some(BrimSource::Antigravity),
        "zcode" | "z-code" => Some(BrimSource::ZCode),
        "workbuddy" => Some(BrimSource::WorkBuddy),
        "deepseek" => Some(BrimSource::DeepSeek),
        "opencode go" | "opencodego" => Some(BrimSource::OpenCodeGo),
        "glm" | "zhipu" => Some(BrimSource::GlmChina),
        "new api" | "newapi" | "oneapi" | "one api" => Some(BrimSource::NewApi),
        "sub2api" | "sub2 api" => Some(BrimSource::Sub2Api),
        "doubao" | "豆包" => Some(BrimSource::Doubao),
        "通用中转站" | "relay" | "relaygeneral" | "自定义脚本" | "relaycustom" => {
            Some(BrimSource::Custom)
        }
        "minimax" => Some(BrimSource::Custom),
        _ => BrimSource::from_key(&lower),
    }
}

pub fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
}

pub fn appdata_roaming() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn appdata_local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn claude_home() -> Option<PathBuf> {
    env_dir("CLAUDE_CONFIG_DIR").or_else(|| user_home().map(|h| h.join(".claude")))
}

pub fn codex_home() -> Option<PathBuf> {
    env_dir("CODEX_HOME").or_else(|| user_home().map(|h| h.join(".codex")))
}

pub fn zcode_home() -> Option<PathBuf> {
    env_dir("ZCODE_HOME").or_else(|| user_home().map(|h| h.join(".zcode")))
}

pub fn dsh_home() -> Option<PathBuf> {
    env_dir("DSH_HOME").or_else(|| user_home().map(|h| h.join(".dsh")))
}

fn read_dsh_next_home(roaming: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(roaming.join("DSH NEXT").join("home").join("desktop-next-location.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let home = val["home"].as_str()?.trim();
    if home.is_empty() {
        return None;
    }
    let path = PathBuf::from(home);
    path.is_absolute().then_some(path)
}

fn read_dsh_desktop_state_home(roaming: &Path, folder: &str) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(roaming.join(folder).join("data-directory").join("state.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    if val["version"].as_u64() != Some(1) {
        return None;
    }
    let home = val["activeHome"].as_str()?.trim();
    if home.is_empty() {
        return None;
    }
    let path = PathBuf::from(home);
    path.is_absolute().then_some(path)
}

fn dsh_store_recency(dir: &Path) -> (bool, u64) {
    let has_cred = dir.join(".credentials.yaml").is_file();
    let sessions_dir = dir.join("storages").join("session_projcache").join("sessions");
    let mut newest = 0u64;
    if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                        newest = newest.max(dur.as_secs());
                    }
                }
            }
        }
    }
    if newest == 0 {
        if let Ok(meta) = std::fs::metadata(dir.join(".credentials.yaml")) {
            if let Ok(mtime) = meta.modified() {
                if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                    newest = dur.as_secs();
                }
            }
        }
    }
    (has_cred, newest)
}

/// 按 fly-island dsh_desktop::roots 方案枚举所有 DSH 桌面端与 CLI 数据目录，
/// 优先按最近会话/凭证更新时间排序。
pub fn dsh_candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if !dirs.iter().any(|existing: &PathBuf| existing == &p) {
            dirs.push(p);
        }
    };
    if let Some(d) = env_dir("DSH_HOME") {
        push(d);
    }
    if let Some(r) = appdata_roaming() {
        if let Some(next_home) = read_dsh_next_home(&r) {
            push(next_home);
        }
        for folder in ["DSH Desktop", "DSH Desktop Beta"] {
            if let Some(active) = read_dsh_desktop_state_home(&r, folder) {
                push(active);
            }
        }
        push(r.join("dsh-desktop").join("harness"));
    }
    if let Some(h) = user_home() {
        push(h.join(".dsh"));
        push(h.join(".dsh-beta"));
    }
    if let Some(r) = appdata_roaming() {
        push(r.join("dsh"));
        push(r.join("deepseek-harness"));
    }
    if let Some(l) = env_dir("LOCALAPPDATA") {
        push(l.join("dsh"));
        push(l.join("deepseek-harness"));
    }
    dirs.sort_by(|a, b| {
        let (ac, at) = dsh_store_recency(a);
        let (bc, bt) = dsh_store_recency(b);
        bc.cmp(&ac).then_with(|| bt.cmp(&at))
    });
    dirs
}

pub fn kimi_home() -> Option<PathBuf> {
    env_dir("KIMI_CODE_HOME").or_else(|| user_home().map(|h| h.join(".kimi-code")))
}

pub fn codeagent_home() -> Option<PathBuf> {
    env_dir("CODEAGENT3_CONFIG_DIR").or_else(|| user_home().map(|h| h.join(".cac")))
}

pub fn opencode_data_dir() -> Option<PathBuf> {
    env_dir("XDG_DATA_HOME")
        .map(|d| d.join("opencode"))
        .or_else(|| user_home().map(|h| h.join(".local").join("share").join("opencode")))
}

pub fn mimo_data_dir() -> Option<PathBuf> {
    env_dir("XDG_DATA_HOME")
        .map(|d| d.join("mimocode"))
        .or_else(|| user_home().map(|h| h.join(".local").join("share").join("mimocode")))
}

/// 扫描本机已安装的自动读取工具/桌面端凭据，返回探测到的 `BrimSource` 列表。
pub fn discover_local_sources() -> Vec<BrimSource> {
    let mut found = Vec::new();
    for &src in BrimSource::automatic_all() {
        if is_source_detected(src) {
            found.push(src);
        }
    }
    found
}

pub fn is_source_detected(source: BrimSource) -> bool {
    let home = user_home();
    let roaming = appdata_roaming();
    match source {
        BrimSource::Claude => {
            claude_home()
                .is_some_and(|c| c.join(".credentials.json").is_file() || c.join(".claude.json").is_file())
                || home.as_ref().is_some_and(|h| h.join(".claude.json").is_file())
                || roaming
                    .as_ref()
                    .is_some_and(|r| r.join("Claude").join("Network").join("Cookies").is_file() || r.join("Claude").join("Cookies").is_file())
        }
        BrimSource::Codex => codex_home().is_some_and(|d| d.join("auth.json").is_file()),
        BrimSource::Antigravity => home.as_ref().is_some_and(|h| {
            let gemini = h.join(".gemini").join("antigravity");
            gemini.join("daemon").is_dir()
                || gemini.join("oauth_creds.json").is_file()
                || h.join(".antigravity").is_dir()
        }),
        BrimSource::Cursor => roaming
            .as_ref()
            .is_some_and(|r| r.join("Cursor").join("User").join("globalStorage").join("state.vscdb").is_file()),
        BrimSource::GrokBot => roaming
            .as_ref()
            .is_some_and(|r| r.join("GrokBot").is_dir() || r.join("Grok").is_dir()),
        BrimSource::ZCode => zcode_home().is_some_and(|z| z.is_dir())
            || roaming.as_ref().is_some_and(|r| r.join("ZCode").is_dir()),
        BrimSource::Dsh => dsh_candidate_dirs().into_iter().any(|d| d.is_dir())
            || std::env::var("DEEPSEEK_API_KEY").is_ok_and(|v| !v.trim().is_empty()),
        BrimSource::Kimi => kimi_home().is_some_and(|k| k.join("credentials").join("kimi-code.json").is_file())
            || home
                .as_ref()
                .is_some_and(|h| h.join(".kimi").join("credentials").join("kimi-code.json").is_file()),
        BrimSource::OpenCode => opencode_data_dir().is_some_and(|d| {
            env_dir("OPENCODE_DB")
                .map(|p| if p.is_absolute() { p } else { d.join(p) })
                .unwrap_or_else(|| d.join("opencode.db"))
                .is_file()
                || d.join("auth.json").is_file()
        }),
        BrimSource::CodeAgent => codeagent_home().is_some_and(|d| d.join(".credentials.json").is_file()),
        BrimSource::CommandCode => home
            .as_ref()
            .is_some_and(|h| h.join(".commandcode").join("auth.json").is_file() || h.join(".commandcode").is_dir()),
        BrimSource::Qoder => roaming
            .as_ref()
            .is_some_and(|r| r.join("Qoder").is_dir())
            || home.as_ref().is_some_and(|h| h.join(".qoder").is_dir()),
        BrimSource::QoderCn => roaming
            .as_ref()
            .is_some_and(|r| r.join("QoderCN").is_dir() || r.join("Qoder CN").is_dir())
            || home.as_ref().is_some_and(|h| h.join(".qoder-cn").is_dir()),
        BrimSource::QwenWorkCn => roaming
            .as_ref()
            .is_some_and(|r| r.join("QwenWorkCN").is_dir())
            || home.as_ref().is_some_and(|h| h.join(".qwenworkcn").is_dir()),
        BrimSource::QwenWork => roaming
            .as_ref()
            .is_some_and(|r| r.join("QwenWork").is_dir())
            || home.as_ref().is_some_and(|h| h.join(".qwenwork").is_dir()),
        BrimSource::Trae => roaming
            .as_ref()
            .is_some_and(|r| r.join("Trae").is_dir() || r.join("TRAE SOLO").is_dir()),
        BrimSource::TraeCn => roaming
            .as_ref()
            .is_some_and(|r| r.join("Trae CN").is_dir() || r.join("TRAE SOLO CN").is_dir()),
        BrimSource::MiMoLinked => mimo_data_dir().is_some_and(|d| d.join("auth.json").is_file() || d.join("mimocode.db").is_file()),
        _ => false,
    }
}

pub fn format_now_iso() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_key_naming_is_stable() {
        assert_eq!(secret_key_api("row-1"), "quota.row-1.api_key");
        assert_eq!(secret_key_secret("row-1"), "quota.row-1.secret_key");
        assert_eq!(secret_key_session("row-1"), "quota.row-1.session");
    }

    #[test]
    fn legacy_ai_quota_migrates_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "auraisle-migrate-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = serde_json::json!({
            "enabled": true,
            "compact": false,
            "selected": "a1",
            "accounts": [
                { "id": "a1", "provider": "Claude", "alias": "主账号", "source": "C:\\\\tmp\\\\c.json", "enabled": true, "pinned": true },
                { "id": "a2", "provider": "New API", "alias": "中转", "source": "", "enabled": true, "pinned": false },
                { "id": "a3", "provider": "豆包", "alias": "豆包号", "source": "", "enabled": false, "pinned": false }
            ]
        });
        std::fs::write(dir.join("ai-quota.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();

        let cfg = BrimQuotaConfig::load_or_migrate(&dir);
        assert!(cfg.migrated_from_legacy);
        assert!(!cfg.compact);
        assert_eq!(cfg.selected, "a1");
        assert_eq!(cfg.entries.len(), 3);
        assert_eq!(cfg.entries[0].source, BrimSource::Claude);
        assert_eq!(cfg.entries[1].source, BrimSource::NewApi);
        assert_eq!(cfg.entries[2].source, BrimSource::Doubao);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
