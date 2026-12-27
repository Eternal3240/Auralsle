//! #9 全局命令中心 × 自然语言宏流水线
//! 零延迟本地中文/英文意图引擎 + 6 套内置宏 + 自定义宏持久化 + 可选本地 Ollama 自动拆解。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MacroStep {
    ActivateScene(String),
    SetDnd(bool),
    StartFocus { mins: u32 },
    SetBrightness { pct: u8 },
    LaunchApp(String),
    MediaPlayPause,
    ToggleMicMute,
    OpenIslandPage(usize),
    OpenFleetBoard,
    OpenTimeCapsule,
    SetAmbientMode(u8),
}

impl MacroStep {
    pub fn summary(&self) -> String {
        match self {
            Self::ActivateScene(id) => format!("切换场景：{id}"),
            Self::SetDnd(on) => if *on { "开启勿扰" } else { "关闭勿扰" }.to_owned(),
            Self::StartFocus { mins } => format!("启动 {mins} 分钟专注"),
            Self::SetBrightness { pct } => format!("屏幕亮度 → {pct}%"),
            Self::LaunchApp(app) => format!("启动应用：{app}"),
            Self::MediaPlayPause => "播放 / 暂停音乐".to_owned(),
            Self::ToggleMicMute => "切换麦克风静音".to_owned(),
            Self::OpenIslandPage(p) => format!("打开岛页 #{p}"),
            Self::OpenFleetBoard => "打开 AI 编队黑板".to_owned(),
            Self::OpenTimeCapsule => "打开今日时光胶囊".to_owned(),
            Self::SetAmbientMode(m) => format!("氛围灯带模式 → {m}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroPipeline {
    pub id: String,
    pub name: String,
    pub triggers: Vec<String>,
    pub steps: Vec<MacroStep>,
    pub builtin: bool,
}

impl Default for MacroPipeline {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            triggers: Vec::new(),
            steps: Vec::new(),
            builtin: false,
        }
    }
}

pub fn builtin_macros() -> Vec<MacroPipeline> {
    vec![
        MacroPipeline {
            id: "builtin_homework".to_owned(),
            name: "开始写作业".to_owned(),
            triggers: vec!["写作业", "学习模式", "开始自习", "study"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::ActivateScene("focus_meeting".to_owned()),
                MacroStep::SetDnd(true),
                MacroStep::StartFocus { mins: 45 },
                MacroStep::SetBrightness { pct: 68 },
                MacroStep::OpenIslandPage(1),
            ],
            builtin: true,
        },
        MacroPipeline {
            id: "builtin_coding".to_owned(),
            name: "进入深潜编码".to_owned(),
            triggers: vec!["开始写代码", "编码模式", "coding", "深潜"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::ActivateScene("deep_coding".to_owned()),
                MacroStep::SetDnd(true),
                MacroStep::StartFocus { mins: 50 },
                MacroStep::SetAmbientMode(2),
                MacroStep::OpenFleetBoard,
            ],
            builtin: true,
        },
        MacroPipeline {
            id: "builtin_wrapup".to_owned(),
            name: "下班收尾".to_owned(),
            triggers: vec!["下班", "收工", "晚安总结", "wrap up"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::SetDnd(false),
                MacroStep::SetAmbientMode(1),
                MacroStep::OpenTimeCapsule,
            ],
            builtin: true,
        },
        MacroPipeline {
            id: "builtin_sleep".to_owned(),
            name: "睡前放松".to_owned(),
            triggers: vec!["睡前", "休息", "护眼", "night"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::ActivateScene("night_eyecare".to_owned()),
                MacroStep::SetDnd(true),
                MacroStep::SetBrightness { pct: 35 },
                MacroStep::MediaPlayPause,
            ],
            builtin: true,
        },
        MacroPipeline {
            id: "builtin_meeting".to_owned(),
            name: "准备开会".to_owned(),
            triggers: vec!["开会", "会议模式", "meeting"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::SetDnd(true),
                MacroStep::ToggleMicMute,
                MacroStep::SetBrightness { pct: 75 },
                MacroStep::OpenIslandPage(7),
            ],
            builtin: true,
        },
        MacroPipeline {
            id: "builtin_class".to_owned(),
            name: "课前就绪".to_owned(),
            triggers: vec!["上课", "课表", "去教室", "class"].into_iter().map(str::to_owned).collect(),
            steps: vec![
                MacroStep::SetDnd(true),
                MacroStep::SetBrightness { pct: 70 },
                MacroStep::OpenIslandPage(16),
            ],
            builtin: true,
        },
    ]
}

fn macros_path() -> PathBuf {
    crate::model::config_dir().join("macros.json")
}

static CUSTOM_MACROS: OnceLock<Mutex<Vec<MacroPipeline>>> = OnceLock::new();

fn load_custom_macros() -> Vec<MacroPipeline> {
    if cfg!(test) {
        return Vec::new();
    }
    std::fs::read(macros_path())
        .ok()
        .and_then(|raw| serde_json::from_slice::<Vec<MacroPipeline>>(&raw).ok())
        .unwrap_or_default()
}

pub fn all_macros() -> Vec<MacroPipeline> {
    let mut out = builtin_macros();
    let custom = CUSTOM_MACROS
        .get_or_init(|| Mutex::new(load_custom_macros()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    out.extend(custom);
    out
}

pub fn save_custom_macro(mut m: MacroPipeline) {
    m.builtin = false;
    if m.id.trim().is_empty() {
        m.id = format!("custom_{}", chrono::Utc::now().timestamp_millis());
    }
    let mutex = CUSTOM_MACROS.get_or_init(|| Mutex::new(load_custom_macros()));
    let mut g = mutex.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = g.iter_mut().find(|x| x.id == m.id) {
        *existing = m;
    } else {
        g.push(m);
    }
    if !cfg!(test) {
        let p = macros_path();
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&*g) {
            let _ = crate::model::atomic_write(&p, &bytes);
        }
    }
}

pub fn delete_custom_macro(id: &str) {
    let mutex = CUSTOM_MACROS.get_or_init(|| Mutex::new(load_custom_macros()));
    let mut g = mutex.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|m| m.id != id);
    if !cfg!(test) {
        if let Ok(bytes) = serde_json::to_vec_pretty(&*g) {
            let _ = crate::model::atomic_write(&macros_path(), &bytes);
        }
    }
}

/// 零延迟本地自然语言意图解析：将一句话拆解为可立即执行的 `MacroPipeline`。
pub fn parse_natural_language_macro(input: &str) -> Option<MacroPipeline> {
    let raw = input.trim();
    if raw.chars().count() < 2 {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    // 1) 优先匹配内置或自定义宏触发短语
    for m in all_macros() {
        if m.name.eq_ignore_ascii_case(raw)
            || m.triggers.iter().any(|t| lower.contains(&t.to_ascii_lowercase()) || raw.contains(t))
        {
            return Some(m);
        }
    }

    // 2) 动态解析组合步骤
    let mut steps = Vec::new();
    if raw.contains("勿扰") || raw.contains("免打扰") || lower.contains("dnd") {
        let turn_off = raw.contains("关") || lower.contains("off");
        steps.push(MacroStep::SetDnd(!turn_off));
    }
    if let Some(mins) = extract_number_before(raw, &["分钟", "min", "分"]) {
        if (1..=180).contains(&mins) && (raw.contains("专注") || raw.contains("番茄") || lower.contains("focus") || raw.contains("作业")) {
            steps.push(MacroStep::StartFocus { mins });
        }
    } else if raw.contains("专注") || raw.contains("番茄") {
        steps.push(MacroStep::StartFocus { mins: 25 });
    }
    if let Some(pct) = extract_number_before(raw, &["%", "％"]) {
        if raw.contains("亮度") || raw.contains("屏幕") || lower.contains("bright") {
            steps.push(MacroStep::SetBrightness { pct: pct.clamp(10, 100) as u8 });
        }
    }
    if raw.contains("静音") && (raw.contains("麦") || lower.contains("mic")) {
        steps.push(MacroStep::ToggleMicMute);
    }
    if raw.contains("音乐") || raw.contains("切歌") || raw.contains("播放") || lower.contains("music") {
        steps.push(MacroStep::MediaPlayPause);
    }
    if raw.contains("快传") {
        steps.push(MacroStep::OpenIslandPage(18));
    }
    if raw.contains("编队") || raw.contains("黑板") {
        steps.push(MacroStep::OpenFleetBoard);
    }
    if raw.contains("胶囊") || raw.contains("胶片") || raw.contains("日报") {
        steps.push(MacroStep::OpenTimeCapsule);
    }
    if raw.contains("整屏灯") || raw.contains("热力边") {
        steps.push(MacroStep::SetAmbientMode(2));
    }
    if steps.is_empty() {
        return None;
    }
    Some(MacroPipeline {
        id: "nl_adhoc".to_owned(),
        name: raw.chars().take(24).collect(),
        triggers: vec![raw.to_owned()],
        steps,
        builtin: false,
    })
}

fn extract_number_before(text: &str, units: &[&str]) -> Option<u32> {
    for u in units {
        if let Some(pos) = text.find(u) {
            let prefix = &text[..pos];
            let digits: String = prefix
                .chars()
                .rev()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if let Ok(n) = digits.parse::<u32>() {
                return Some(n);
            }
        }
    }
    None
}

/// 可选本地 Ollama 自然语言宏拆解（在后台线程运行，绝不阻塞 UI）。
pub fn decompose_with_ollama_async(
    prompt: String,
    model: String,
    endpoint: String,
) -> std::sync::mpsc::Receiver<Result<MacroPipeline, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("auralsle-macro-ollama".into())
        .spawn(move || {
            let url = format!("{}/api/generate", endpoint.trim_end_matches('/'));
            let sys = "你是灵屿桌面助手宏流水线编译器。将用户中文指令输出为纯 JSON 数组，每个元素为 {\"type\":\"set_dnd\",...} 之一：activate_scene/set_dnd/start_focus/set_brightness/media_play_pause/toggle_mic_mute/open_fleet_board/open_time_capsule/set_ambient_mode。不要输出解释。";
            let body = serde_json::json!({
                "model": if model.trim().is_empty() { "qwen2.5:7b" } else { model.trim() },
                "prompt": format!("{sys}\n指令：{prompt}"),
                "stream": false,
            });
            let res = ureq::post(&url)
                .timeout(std::time::Duration::from_secs(12))
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
                .map_err(|e| format!("Ollama 请求失败：{e}"))
                .and_then(|r| {
                    let raw = r.into_string().map_err(|e| e.to_string())?;
                    let v: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                    let txt = v.get("response").and_then(|x| x.as_str()).unwrap_or("");
                    let s = txt.find('[').ok_or_else(|| "未返回 JSON 数组".to_owned())?;
                    let e = txt.rfind(']').ok_or_else(|| "JSON 数组不完整".to_owned())?;
                    let steps: Vec<MacroStep> = serde_json::from_str(&txt[s..=e])
                        .map_err(|err| format!("宏步骤解析失败：{err}"))?;
                    Ok(MacroPipeline {
                        id: format!("ollama_{}", chrono::Utc::now().timestamp_millis()),
                        name: prompt.chars().take(24).collect(),
                        triggers: vec![prompt],
                        steps,
                        builtin: false,
                    })
                });
            let _ = tx.send(res);
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_language_parser_builds_multi_step_pipeline_and_saves() {
        let hw = parse_natural_language_macro("开始写作业").unwrap();
        assert!(hw.builtin);
        assert!(hw.steps.len() >= 4);

        let custom = parse_natural_language_macro("开启勿扰 专注 35 分钟 亮度 60%").unwrap();
        assert!(custom.steps.contains(&MacroStep::SetDnd(true)));
        assert!(custom.steps.contains(&MacroStep::StartFocus { mins: 35 }));
        assert!(custom.steps.contains(&MacroStep::SetBrightness { pct: 60 }));

        save_custom_macro(custom.clone());
        assert!(all_macros().iter().any(|m| m.name == custom.name));
        delete_custom_macro(&custom.id);
    }
}
