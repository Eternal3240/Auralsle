//! 稳定性与视觉一致性工具模块（#Q1–#Q4）：
//! - `#Q1` 多显示器 / 高 DPI 动态切换自愈检测
//! - `#Q2` 配置一键导出 / 导入（自动脱敏敏感凭证）
//! - `#Q3` 全局崩溃兜底（`panic_hook`）与诊断日志包导出
//! - `#Q4` 离线 / 弱网状态跟踪与优雅降级文案

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn logs_dir() -> PathBuf {
    crate::model::config_dir().join("logs")
}

pub fn exports_dir() -> PathBuf {
    crate::model::config_dir().join("exports")
}

pub fn crash_log_path() -> PathBuf {
    logs_dir().join("crash.log")
}

/// `#Q3` 安装全局 panic_hook，把崩溃信息追加写入本地 `logs/crash.log`。
pub fn install_panic_hook() {
    if cfg!(test) {
        return;
    }
    if PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let dir = logs_dir();
        let _ = fs::create_dir_all(&dir);
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".into()
        };
        let bt = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "[{}] version={} loc={}\nmessage={}\nbacktrace:\n{}\n---\n",
            unix_secs(),
            env!("CARGO_PKG_VERSION"),
            loc,
            msg,
            bt
        );
        if let Ok(mut existing) = fs::read_to_string(crash_log_path()) {
            // 仅保留最近 256 KB，避免日志无限膨胀
            if existing.len() > 262_144 {
                let keep_from = existing.len() - 131_072;
                existing = existing[keep_from..].to_owned();
            }
            existing.push_str(&entry);
            let _ = fs::write(crash_log_path(), existing);
        } else {
            let _ = fs::write(crash_log_path(), entry);
        }
        prev(info);
    }));
}

fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.contains("token")
        || k.contains("secret")
        || k.contains("password")
        || k.contains("passwd")
        || k.contains("api_key")
        || k.contains("apikey")
        || k.contains("cookie")
        || k.contains("credential")
}

/// 递归脱敏 JSON 中的敏感字段，确保导出的配置与诊断包安全可分享。
pub fn redact_json(val: &mut serde_json::Value) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_sensitive_key(k) {
                    if let serde_json::Value::String(s) = v {
                        if !s.is_empty() {
                            *s = "<REDACTED>".to_owned();
                        }
                    }
                } else {
                    redact_json(v);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_json(item);
            }
        }
        _ => {}
    }
}

/// `#Q2` 导出脱敏配置快照到 `exports/` 目录并返回路径。
pub fn export_config_snapshot() -> Result<PathBuf, String> {
    let dir = exports_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create exports dir: {e}"))?;
    let mut val = crate::auralsle_ai_status::config::get().to_json_value();
    redact_json(&mut val);
    let out = dir.join(format!("auralsle-config-{}.json", unix_secs()));
    let text = serde_json::to_string_pretty(&val).map_err(|e| format!("serialize: {e}"))?;
    fs::write(&out, text).map_err(|e| format!("write: {e}"))?;
    Ok(out)
}

/// `#Q2` 从指定 JSON 文件导入配置（兼容旧版本缺省字段）。
pub fn import_config_from_path(path: &std::path::Path) -> Result<(), String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
    let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("parse json: {e}"))?;
    if !val.is_object() {
        return Err("config root must be a JSON object".into());
    }
    let parsed = crate::auralsle_ai_status::config::Config::from_json_value(&val);
    crate::auralsle_ai_status::config::update(|c| {
        *c = parsed.clone();
    });
    Ok(())
}

/// `#Q2` 恢复默认外观与交互设置（保留语言与吉祥物陪伴记录）。
pub fn reset_non_destructive_defaults() {
    crate::auralsle_ai_status::config::update(|c| {
        let days = c.mascot_companion_days;
        let affinity = c.mascot_affinity;
        *c = crate::auralsle_ai_status::config::Config::default();
        c.mascot_companion_days = days;
        c.mascot_affinity = affinity;
    });
}

/// `#Q3` 导出脱敏诊断包（系统信息 + 脱敏配置 + 最近崩溃日志）。
pub fn export_diagnostics_bundle() -> Result<PathBuf, String> {
    let dir = exports_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create exports dir: {e}"))?;
    let mut cfg_val = crate::auralsle_ai_status::config::get().to_json_value();
    redact_json(&mut cfg_val);
    let crash_tail = fs::read_to_string(crash_log_path())
        .map(|s| {
            if s.len() > 32_768 {
                s[s.len() - 32_768..].to_owned()
            } else {
                s
            }
        })
        .unwrap_or_default();
    let bundle = serde_json::json!({
        "app": "AuraIsle",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "timestamp_unix": unix_secs(),
        "config_redacted": cfg_val,
        "crash_log_tail": crash_tail,
    });
    let out = dir.join(format!("auralsle-diagnostics-{}.json", unix_secs()));
    let text = serde_json::to_string_pretty(&bundle).map_err(|e| format!("serialize: {e}"))?;
    fs::write(&out, text).map_err(|e| format!("write: {e}"))?;
    Ok(out)
}

/// 在系统文件管理器中打开目录（Windows 下用 explorer.exe）。
pub fn open_folder(dir: &std::path::Path) {
    if cfg!(test) {
        return;
    }
    let _ = fs::create_dir_all(dir);
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.arg(dir);
        let _ = crate::child_process::spawn(&mut cmd);
    }
    #[cfg(target_os = "linux")]
    {
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(dir);
        let _ = crate::child_process::spawn(&mut cmd);
    }
}

/// `#Q1` 多显示器 / 高 DPI 动态切换检测器。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DisplayGuard {
    last_sig: Option<(i32, i32, i32, i32, u32)>,
}

impl DisplayGuard {
    /// 返回是否检测到屏幕分辨率 / 位置 / DPI 缩放比例变化。
    pub fn check_changed(&mut self, screen_x: f32, screen_y: f32, screen_w: f32, screen_h: f32, ppp: f32) -> bool {
        let sig = (
            screen_x.round() as i32,
            screen_y.round() as i32,
            screen_w.round() as i32,
            screen_h.round() as i32,
            (ppp * 100.0).round() as u32,
        );
        if let Some(prev) = self.last_sig {
            if prev != sig {
                self.last_sig = Some(sig);
                return true;
            }
            false
        } else {
            self.last_sig = Some(sig);
            false
        }
    }
}

/// `#Q4` 离线 / 弱网状态优雅降级追踪。
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineState {
    pub is_offline: bool,
    pub just_reconnected: bool,
    pub offline_since: Option<f64>,
}

impl OfflineState {
    pub fn update(&mut self, network_online: Option<bool>, now: f64) {
        let offline_now = network_online == Some(false);
        self.just_reconnected = self.is_offline && !offline_now;
        if offline_now && !self.is_offline {
            self.offline_since = Some(now);
        } else if !offline_now {
            self.offline_since = None;
        }
        self.is_offline = offline_now;
    }

    pub fn banner_text(&self) -> &'static str {
        if self.is_offline {
            "离线模式 · 显示本地缓存"
        } else {
            ""
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_strips_sensitive_keys() {
        let mut v = serde_json::json!({
            "api_key": "sk-secret-123",
            "nested": { "auth_token": "tok-abc", "theme": "dark" }
        });
        redact_json(&mut v);
        assert_eq!(v["api_key"], "<REDACTED>");
        assert_eq!(v["nested"]["auth_token"], "<REDACTED>");
        assert_eq!(v["nested"]["theme"], "dark");
    }

    #[test]
    fn display_guard_detects_dpi_and_resolution_changes() {
        let mut g = DisplayGuard::default();
        assert!(!g.check_changed(0.0, 0.0, 1920.0, 1080.0, 1.0));
        assert!(!g.check_changed(0.0, 0.0, 1920.0, 1080.0, 1.0));
        assert!(g.check_changed(0.0, 0.0, 1920.0, 1080.0, 1.5));
        assert!(g.check_changed(1920.0, 0.0, 2560.0, 1440.0, 1.5));
    }
}
