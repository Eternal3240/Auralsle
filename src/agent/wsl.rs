//! WSL (Windows Subsystem for Linux) Agent 桥接与 Hook 管理。
//!
//! 对齐 BrimDeck `WslAgentHarnesses`：
//! - 异步发现本机已安装的 WSL 发行版 (`wsl.exe -l -q`)
//! - 检查各发行版中是否安装了 Claude Code (`~/.claude`) 与 Codex (`~/.codex`)
//! - 一键将 Windows 侧 `aura.exe` 转换为 `/mnt/<drive>/...` 路径并写入/卸载 WSL 侧 Hook 配置

use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WslDistroStatus {
    pub distro: String,
    pub claude_found: bool,
    pub claude_enabled: bool,
    pub codex_found: bool,
    pub codex_enabled: bool,
}

#[derive(Default)]
struct WslCache {
    distros: Vec<WslDistroStatus>,
    scanned: bool,
    scanning: bool,
    last_error: Option<String>,
}

fn cache() -> &'static Mutex<WslCache> {
    static CACHE: OnceLock<Mutex<WslCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(WslCache::default()))
}

pub fn cached_distros() -> Vec<WslDistroStatus> {
    cache().lock().map(|g| g.distros.clone()).unwrap_or_default()
}

pub fn last_error() -> Option<String> {
    cache().lock().ok().and_then(|g| g.last_error.clone())
}

pub fn is_scanning() -> bool {
    cache().lock().map(|g| g.scanning).unwrap_or(false)
}

/// 将 Windows 绝对路径（如 `D:\AuraIsle\aura.exe`）转换为 WSL `/mnt/d/AuraIsle/aura.exe`。
pub fn win_path_to_wsl(win_path: &str) -> Option<String> {
    let p = win_path.trim().trim_matches('"');
    let bytes = p.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let drive = (bytes[0] as char).to_ascii_lowercase();
    let rest = p[2..].replace('\\', "/");
    let rest = rest.trim_start_matches('/');
    Some(format!("/mnt/{drive}/{rest}"))
}

/// 触发一次后台 WSL 发行版扫描（若已扫描且 `force == false` 则直接跳过）。
pub fn trigger_scan(force: bool) {
    if cfg!(test) {
        return;
    }
    {
        let Ok(mut g) = cache().lock() else { return };
        if g.scanning || (g.scanned && !force) {
            return;
        }
        g.scanning = true;
    }
    let _ = std::thread::Builder::new()
        .name("aura-wsl-scan".into())
        .spawn(|| {
            let res = scan_wsl_blocking();
            if let Ok(mut g) = cache().lock() {
                g.distros = res;
                g.scanned = true;
                g.scanning = false;
            }
        });
}

#[cfg(windows)]
fn run_wsl_hidden(args: &[&str]) -> Option<Vec<u8>> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("wsl.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        None
    }
}

#[cfg(windows)]
fn decode_wsl_list_output(raw: &[u8]) -> Vec<String> {
    // `wsl.exe -l -q` 在 Windows 上默认输出 UTF-16LE
    let text = if raw.len() >= 2 && raw.len() % 2 == 0 && raw.iter().skip(1).step_by(2).take(16).any(|&b| b == 0) {
        let u16s: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}'))
        .filter(|l| !l.is_empty() && !l.starts_with("docker-desktop"))
        .map(str::to_string)
        .collect()
}

#[cfg(windows)]
fn scan_wsl_blocking() -> Vec<WslDistroStatus> {
    let Some(raw) = run_wsl_hidden(&["-l", "-q"]) else {
        return Vec::new();
    };
    let distros = decode_wsl_list_output(&raw);
    let mut out = Vec::new();
    for distro in distros {
        let script = r#"
c_f=0; c_e=0; x_f=0; x_e=0
if [ -d "$HOME/.claude" ] || command -v claude >/dev/null 2>&1; then c_f=1; fi
if [ -f "$HOME/.claude/settings.json" ] && grep -q "aura.exe" "$HOME/.claude/settings.json" 2>/dev/null; then c_e=1; fi
if [ -d "$HOME/.codex" ] || command -v codex >/dev/null 2>&1; then x_f=1; fi
if [ -f "$HOME/.codex/hooks.json" ] && grep -q "aura.exe" "$HOME/.codex/hooks.json" 2>/dev/null; then x_e=1; fi
echo "$c_f $c_e $x_f $x_e"
"#;
        let Some(probe_raw) = run_wsl_hidden(&["-d", &distro, "--", "sh", "-c", script]) else {
            continue;
        };
        let line = String::from_utf8_lossy(&probe_raw);
        let nums: Vec<&str> = line.split_whitespace().collect();
        if nums.len() >= 4 {
            let st = WslDistroStatus {
                distro: distro.clone(),
                claude_found: nums[0] == "1",
                claude_enabled: nums[1] == "1",
                codex_found: nums[2] == "1",
                codex_enabled: nums[3] == "1",
            };
            if st.claude_found || st.codex_found {
                out.push(st);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn scan_wsl_blocking() -> Vec<WslDistroStatus> {
    Vec::new()
}

/// 在指定 WSL 发行版中开启或关闭 Claude Code / Codex 的 AuraIsle 桥接 Hook。
#[cfg(windows)]
pub fn toggle_wsl_harness(distro: &str, harness: &str, enable: bool, aura_win_path: &str) {
    let Some(wsl_aura) = win_path_to_wsl(aura_win_path) else {
        if let Ok(mut g) = cache().lock() {
            g.last_error = Some("无法将 aura.exe 路径转换为 WSL /mnt 路径".into());
        }
        return;
    };
    let distro_owned = distro.to_string();
    let harness_owned = harness.to_string();
    let _ = std::thread::Builder::new()
        .name("aura-wsl-toggle".into())
        .spawn(move || {
            let py_script = if harness_owned == "claude" {
                format!(
                    r#"python3 - << 'PYEOF'
import json, os, shutil
p = os.path.expanduser("~/.claude/settings.json")
os.makedirs(os.path.dirname(p), exist_ok=True)
if os.path.exists(p):
    shutil.copy2(p, p + ".auralsle-backup")
    try:
        data = json.load(open(p, "r", encoding="utf-8"))
    except Exception:
        data = {{}}
else:
    data = {{}}
hooks = data.setdefault("hooks", {{}})
cmd_prefix = "{wsl_aura}"
events = ["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Notification", "Stop", "SessionEnd"]
for ev in events:
    arr = hooks.get(ev, [])
    if not isinstance(arr, list):
        arr = []
    arr = [item for item in arr if "aura.exe" not in json.dumps(item)]
    if {enable_py}:
        arr.append({{"hooks": [{{"type": "command", "command": f'"{{cmd_prefix}}" hook claude --wsl'}}]}})
    if arr:
        hooks[ev] = arr
    elif ev in hooks:
        del hooks[ev]
with open(p, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=2)
PYEOF"#,
                    wsl_aura = wsl_aura.replace('"', "\\\""),
                    enable_py = if enable { "True" } else { "False" }
                )
            } else {
                format!(
                    r#"python3 - << 'PYEOF'
import json, os, shutil
p = os.path.expanduser("~/.codex/hooks.json")
os.makedirs(os.path.dirname(p), exist_ok=True)
if os.path.exists(p):
    shutil.copy2(p, p + ".auralsle-backup")
    try:
        data = json.load(open(p, "r", encoding="utf-8"))
    except Exception:
        data = {{}}
else:
    data = {{}}
hooks = data.setdefault("hooks", {{}})
cmd_prefix = "{wsl_aura}"
events = ["SessionStart", "UserPromptSubmit", "Stop"]
for ev in events:
    arr = hooks.get(ev, [])
    if not isinstance(arr, list):
        arr = []
    arr = [item for item in arr if "aura.exe" not in json.dumps(item)]
    if {enable_py}:
        arr.append({{"hooks": [{{"type": "command", "command": f'"{{cmd_prefix}}" hook codex --wsl'}}]}})
    if arr:
        hooks[ev] = arr
    elif ev in hooks:
        del hooks[ev]
with open(p, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=2)
PYEOF"#,
                    wsl_aura = wsl_aura.replace('"', "\\\""),
                    enable_py = if enable { "True" } else { "False" }
                )
            };

            let ok = run_wsl_hidden(&["-d", &distro_owned, "--", "sh", "-c", &py_script]).is_some();
            if let Ok(mut g) = cache().lock() {
                if ok {
                    g.last_error = None;
                    for d in &mut g.distros {
                        if d.distro == distro_owned {
                            if harness_owned == "claude" {
                                d.claude_enabled = enable;
                            } else {
                                d.codex_enabled = enable;
                            }
                        }
                    }
                } else {
                    g.last_error = Some(format!("WSL ({distro_owned}) 写入 Hook 失败，请确认发行版内已安装 python3"));
                }
            }
        });
}

#[cfg(not(windows))]
pub fn toggle_wsl_harness(_distro: &str, _harness: &str, _enable: bool, _aura_win_path: &str) {}
