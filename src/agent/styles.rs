//! Agent 提示样式配置（1:1 对标 `AgentStyles.cs`）。
//!
//! 每个工具绑定一个样式（默认为 `"default"`）；每个样式为四个时刻（开始处理指令 /
//! 本轮完成 / 等待审批 / 等待回答）单独配置显示方式与辉光/液态/声音效果。

use crate::notice_general::{NoticeEffect, NoticeStyleConfig};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_STYLE_ID: &str = "default";
pub const MAX_STYLE_NAME: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentMoment {
    Start,
    Done,
    Approval,
    Question,
}

impl AgentMoment {
    pub const ALL: [AgentMoment; 4] = [
        AgentMoment::Start,
        AgentMoment::Done,
        AgentMoment::Approval,
        AgentMoment::Question,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AgentMoment::Start => "开始处理指令",
            AgentMoment::Done => "本轮完成",
            AgentMoment::Approval => "等待审批",
            AgentMoment::Question => "等待回答",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            AgentMoment::Start => "工具开始处理一条新指令时，显示这条指令。",
            AgentMoment::Done => "工具完成一轮对话或因出错停止时。",
            AgentMoment::Approval => "工具运行命令或修改文件前请求许可时。",
            AgentMoment::Question => "工具向你提问时。",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentShow {
    None,
    Text,
    Flash,
    Stay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentMomentLook {
    pub show: AgentShow,
    pub own: bool,
    pub stay_seconds: u32,
    pub look: NoticeStyleConfig,
}

impl AgentMomentLook {
    pub const STAY_STEPS: [u32; 8] = [15, 30, 60, 120, 180, 300, 600, 900];
    pub const FLASH_STEPS: [f32; 7] = [1.0, 2.0, 3.0, 4.0, 5.0, 8.0, 10.0];

    pub fn fresh(moment: AgentMoment, show: AgentShow) -> Self {
        let mut look = if show == AgentShow::Stay {
            NoticeStyleConfig::default_stay()
        } else {
            NoticeStyleConfig::default()
        };
        if matches!(moment, AgentMoment::Approval | AgentMoment::Question) {
            look.effect = NoticeEffect::Glow;
            look.color = if moment == AgentMoment::Approval {
                "#EDA067".to_string()
            } else {
                crate::notice_general::APP_COLOR_KEY.to_string()
            };
        } else if moment == AgentMoment::Done {
            look.color = "#6CC892".to_string();
        }
        Self {
            show,
            own: false,
            stay_seconds: 120,
            look,
        }
    }

    pub fn mode_index(&self) -> usize {
        match (self.show, self.own) {
            (AgentShow::None, _) => 0,
            (AgentShow::Text, _) => 1,
            (AgentShow::Flash, false) => 2,
            (AgentShow::Stay, false) => 3,
            (AgentShow::Flash, true) => 4,
            (AgentShow::Stay, true) => 5,
        }
    }

    pub fn set_mode_index(&mut self, idx: usize, moment: AgentMoment) {
        match idx {
            0 => self.show = AgentShow::None,
            1 => {
                self.show = AgentShow::Text;
                self.own = false;
            }
            2 => {
                self.show = AgentShow::Flash;
                self.own = false;
            }
            3 => {
                self.show = AgentShow::Stay;
                self.own = false;
            }
            4 => {
                if self.show != AgentShow::Flash {
                    let fresh = Self::fresh(moment, AgentShow::Flash);
                    self.look.effect = fresh.look.effect;
                    self.look.sound = fresh.look.sound;
                    self.show = AgentShow::Flash;
                }
                self.own = true;
            }
            5 => {
                if self.show != AgentShow::Stay {
                    let fresh = Self::fresh(moment, AgentShow::Stay);
                    self.look.effect = fresh.look.effect;
                    self.look.sound = fresh.look.sound;
                    self.show = AgentShow::Stay;
                }
                self.own = true;
            }
            _ => {}
        }
    }
}

impl Default for AgentMomentLook {
    fn default() -> Self {
        Self::fresh(AgentMoment::Done, AgentShow::Flash)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentStyle {
    pub id: String,
    pub name: String,
    pub start: AgentMomentLook,
    pub done: AgentMomentLook,
    pub approval: AgentMomentLook,
    pub question: AgentMomentLook,
}

impl AgentStyle {
    pub fn default_style() -> Self {
        Self {
            id: DEFAULT_STYLE_ID.to_string(),
            name: "默认".to_string(),
            start: AgentMomentLook::fresh(AgentMoment::Start, AgentShow::Text),
            done: AgentMomentLook::fresh(AgentMoment::Done, AgentShow::Flash),
            approval: AgentMomentLook::fresh(AgentMoment::Approval, AgentShow::Stay),
            question: AgentMomentLook::fresh(AgentMoment::Question, AgentShow::Stay),
        }
    }

    pub fn is_default(&self) -> bool {
        self.id == DEFAULT_STYLE_ID
    }

    pub fn of(&self, m: AgentMoment) -> &AgentMomentLook {
        match m {
            AgentMoment::Start => &self.start,
            AgentMoment::Done => &self.done,
            AgentMoment::Approval => &self.approval,
            AgentMoment::Question => &self.question,
        }
    }

    pub fn of_mut(&mut self, m: AgentMoment) -> &mut AgentMomentLook {
        match m {
            AgentMoment::Start => &mut self.start,
            AgentMoment::Done => &mut self.done,
            AgentMoment::Approval => &mut self.approval,
            AgentMoment::Question => &mut self.question,
        }
    }
}

impl Default for AgentStyle {
    fn default() -> Self {
        Self::default_style()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub harnesses_found: Vec<String>,
    pub harnesses_seen: BTreeSet<String>,
    pub asks: super::asks::AgentAsksConfig,
    pub styles: Vec<AgentStyle>,
    pub style_of: BTreeMap<String, String>,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            harnesses_found: Vec::new(),
            harnesses_seen: BTreeSet::new(),
            asks: super::asks::AgentAsksConfig::default(),
            styles: vec![AgentStyle::default_style()],
            style_of: BTreeMap::new(),
        }
    }
}

impl AgentSettings {
    pub fn style_for(&self, harness_id: &str) -> &AgentStyle {
        if let Some(sid) = self.style_of.get(harness_id) {
            if let Some(st) = self.styles.iter().find(|s| s.id == *sid) {
                return st;
            }
        }
        self.styles
            .iter()
            .find(|s| s.is_default())
            .or_else(|| self.styles.first())
            .expect("styles non-empty")
    }

    pub fn normalize(&mut self) {
        if !self.styles.iter().any(|s| s.is_default()) {
            self.styles.insert(0, AgentStyle::default_style());
        }
        let normalize_look = |m: &mut AgentMomentLook| {
            if matches!(m.look.effect, NoticeEffect::Liquid | NoticeEffect::LiquidOnly) {
                m.look.effect = NoticeEffect::Glow;
            }
        };
        for st in &mut self.styles {
            normalize_look(&mut st.start);
            normalize_look(&mut st.done);
            normalize_look(&mut st.approval);
            normalize_look(&mut st.question);
        }
    }

    pub fn path() -> std::path::PathBuf {
        crate::model::config_dir().join("agent-settings.json")
    }

    pub fn load() -> Self {
        let p = Self::path();
        if let Ok(raw) = std::fs::read_to_string(&p) {
            if let Ok(mut cfg) = serde_json::from_str::<Self>(&raw) {
                cfg.normalize();
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let p = Self::path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = crate::model::atomic_write(&p, json.as_bytes());
        }
    }
}
