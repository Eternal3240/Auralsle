//! 智能场景模式与双模式自动触发（静默自动切换 / 询问横幅确认 / 仅手动）。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum SceneAutoTriggerMode {
    #[default]
    SilentAuto = 0,
    AskBanner = 1,
    ManualOnly = 2,
}

impl SceneAutoTriggerMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::AskBanner,
            2 => Self::ManualOnly,
            _ => Self::SilentAuto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SilentAuto => "静默自动切换",
            Self::AskBanner => "弹窗询问确认",
            Self::ManualOnly => "仅手动切换",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneProfile {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub dnd_mode: bool,
    pub battery_power_policy: u8,
    pub mascot_bubble_enabled: bool,
    pub privacy_hide_mail: bool,
    pub minimal_pill: bool,
    #[serde(default)]
    pub trigger_exes: Vec<String>,
    #[serde(default)]
    pub trigger_hours: Option<(u8, u8)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneSnapshot {
    pub previous_scene_id: String,
    pub dnd_mode: bool,
    pub battery_power_policy: u8,
    pub mascot_bubble_enabled: bool,
    pub mail_code_reveal_require_click: bool,
}

impl SceneSnapshot {
    pub fn capture(
        previous_scene_id: &str,
        dnd_mode: bool,
        battery_power_policy: u8,
        mascot_bubble_enabled: bool,
        mail_code_reveal_require_click: bool,
    ) -> Self {
        Self {
            previous_scene_id: previous_scene_id.to_string(),
            dnd_mode,
            battery_power_policy,
            mascot_bubble_enabled,
            mail_code_reveal_require_click,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneStore {
    pub active_scene_id: String,
    pub trigger_mode: SceneAutoTriggerMode,
    pub profiles: Vec<SceneProfile>,
}

impl Default for SceneStore {
    fn default() -> Self {
        Self {
            active_scene_id: "default".to_string(),
            trigger_mode: SceneAutoTriggerMode::SilentAuto,
            profiles: builtin_profiles(),
        }
    }
}

pub fn builtin_profiles() -> Vec<SceneProfile> {
    vec![
        SceneProfile {
            id: "default".to_string(),
            name: "日常均衡".to_string(),
            subtitle: "智能节能、正常提醒、完整通知展示".to_string(),
            dnd_mode: false,
            battery_power_policy: 0,
            mascot_bubble_enabled: true,
            privacy_hide_mail: false,
            minimal_pill: false,
            trigger_exes: Vec::new(),
            trigger_hours: None,
        },
        SceneProfile {
            id: "deep_coding".to_string(),
            name: "深度编码".to_string(),
            subtitle: "开启勿扰、静默岛仔气泡、保持专注工作流".to_string(),
            dnd_mode: true,
            battery_power_policy: 0,
            mascot_bubble_enabled: false,
            privacy_hide_mail: false,
            minimal_pill: false,
            trigger_exes: Vec::new(),
            trigger_hours: None,
        },
        SceneProfile {
            id: "meeting_present".to_string(),
            name: "会议演示".to_string(),
            subtitle: "识别腾讯会议/Zoom/Teams/飞书/钉钉自动勿扰与防窥".to_string(),
            dnd_mode: true,
            battery_power_policy: 0,
            mascot_bubble_enabled: false,
            privacy_hide_mail: true,
            minimal_pill: false,
            trigger_exes: vec![
                "wemeetapp.exe".to_string(),
                "zoom.exe".to_string(),
                "ms-teams.exe".to_string(),
                "teams.exe".to_string(),
                "feishu.exe".to_string(),
                "dingtalk.exe".to_string(),
            ],
            trigger_hours: None,
        },
        SceneProfile {
            id: "night_eyecare".to_string(),
            name: "深夜护眼".to_string(),
            subtitle: "23:00–06:00 自动启用极致省电与柔和低打扰模式".to_string(),
            dnd_mode: false,
            battery_power_policy: 1,
            mascot_bubble_enabled: true,
            privacy_hide_mail: false,
            minimal_pill: false,
            trigger_exes: Vec::new(),
            trigger_hours: Some((23, 6)),
        },
        SceneProfile {
            id: "gaming".to_string(),
            name: "游戏勿扰".to_string(),
            subtitle: "开启勿扰、满帧响应并收起繁杂交互干扰".to_string(),
            dnd_mode: true,
            battery_power_policy: 2,
            mascot_bubble_enabled: false,
            privacy_hide_mail: true,
            minimal_pill: true,
            trigger_exes: Vec::new(),
            trigger_hours: None,
        },
    ]
}

fn store_path() -> PathBuf {
    crate::model::config_dir().join("scenes.json")
}

static SCENES_CACHE: OnceLock<Mutex<SceneStore>> = OnceLock::new();

fn store_mtx() -> &'static Mutex<SceneStore> {
    SCENES_CACHE.get_or_init(|| {
        let mut s = std::fs::read(store_path())
            .ok()
            .and_then(|raw| serde_json::from_slice::<SceneStore>(&raw).ok())
            .unwrap_or_default();
        if s.profiles.is_empty() {
            s.profiles = builtin_profiles();
        }
        if !s.profiles.iter().any(|p| p.id == s.active_scene_id) {
            s.active_scene_id = "default".to_string();
        }
        Mutex::new(s)
    })
}

fn persist_store(s: &SceneStore) {
    let bytes = serde_json::to_vec_pretty(s).unwrap_or_default();
    let path = store_path();
    if cfg!(test) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = crate::model::atomic_write(&path, &bytes);
    } else {
        std::thread::spawn(move || {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = crate::model::atomic_write(&path, &bytes);
        });
    }
}

pub fn store_snapshot() -> SceneStore {
    store_mtx().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn scenes_snapshot() -> Vec<(String, String, bool)> {
    let s = store_snapshot();
    s.profiles
        .into_iter()
        .map(|p| {
            let active = p.id == s.active_scene_id;
            (p.id, p.name, active)
        })
        .collect()
}

pub fn find_profile(id: &str) -> Option<SceneProfile> {
    let s = store_snapshot();
    s.profiles.into_iter().find(|p| p.id == id)
}

pub fn set_active_scene_id(scene_id: &str) -> bool {
    if let Ok(mut g) = store_mtx().lock() {
        if g.profiles.iter().any(|p| p.id == scene_id) && g.active_scene_id != scene_id {
            g.active_scene_id = scene_id.to_string();
            persist_store(&g);
            return true;
        }
    }
    false
}

pub fn set_trigger_mode(mode: SceneAutoTriggerMode) {
    if let Ok(mut g) = store_mtx().lock() {
        if g.trigger_mode != mode {
            g.trigger_mode = mode;
            persist_store(&g);
        }
    }
}

/// 判断 24 小时制本地钟点 `hour` (0..=23) 是否落在 `[start, end)`（支持跨零点，如 `23..6`）。
pub fn hour_in_window(hour: u8, start: u8, end: u8) -> bool {
    let h = hour % 24;
    let s = start % 24;
    let e = end % 24;
    if s == e {
        return false;
    }
    if s < e {
        h >= s && h < e
    } else {
        h >= s || h < e
    }
}

/// 根据前台进程 exe 名称（小写）和当前小时评估应触发的目标场景 ID。
pub fn evaluate_trigger(
    store: &SceneStore,
    fg_exe_lower: &str,
    hour: u8,
    ignored_once: Option<&str>,
) -> Option<String> {
    if store.trigger_mode == SceneAutoTriggerMode::ManualOnly {
        return None;
    }
    let exe_clean = fg_exe_lower.trim();
    if !exe_clean.is_empty() {
        for p in &store.profiles {
            if ignored_once == Some(p.id.as_str()) {
                continue;
            }
            if p.trigger_exes
                .iter()
                .any(|cand| cand.eq_ignore_ascii_case(exe_clean))
            {
                return Some(p.id.clone());
            }
        }
    }
    for p in &store.profiles {
        if ignored_once == Some(p.id.as_str()) {
            continue;
        }
        if let Some((start, end)) = p.trigger_hours {
            if hour_in_window(hour, start, end) {
                return Some(p.id.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meeting_process_triggers_and_honors_ignore_once() {
        let store = SceneStore::default();
        assert_eq!(
            evaluate_trigger(&store, "WeMeetApp.exe", 14, None).as_deref(),
            Some("meeting_present")
        );
        assert_eq!(
            evaluate_trigger(&store, "wemeetapp.exe", 14, Some("meeting_present")),
            None
        );
        let mut manual = store.clone();
        manual.trigger_mode = SceneAutoTriggerMode::ManualOnly;
        assert_eq!(evaluate_trigger(&manual, "zoom.exe", 14, None), None);
    }

    #[test]
    fn night_window_wraps_midnight() {
        assert!(hour_in_window(23, 23, 6));
        assert!(hour_in_window(0, 23, 6));
        assert!(hour_in_window(5, 23, 6));
        assert!(!hour_in_window(6, 23, 6));
        assert!(!hour_in_window(15, 23, 6));

        let store = SceneStore::default();
        assert_eq!(
            evaluate_trigger(&store, "code.exe", 23, None).as_deref(),
            Some("night_eyecare")
        );
        assert_eq!(evaluate_trigger(&store, "code.exe", 15, None), None);
    }

    #[test]
    fn snapshot_capture_preserves_previous_fields() {
        let snap = SceneSnapshot::capture("default", false, 0, true, false);
        assert_eq!(snap.previous_scene_id, "default");
        assert!(!snap.dnd_mode);
        assert_eq!(snap.battery_power_policy, 0);
        assert!(snap.mascot_bubble_enabled);
        assert!(!snap.mail_code_reveal_require_click);
    }
}
