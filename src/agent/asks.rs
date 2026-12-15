//! Agent 审批与提问模式配置（`仅提醒` vs `仅在岛上处理`）（对标 `AgentAsks.cs`）。

use crate::agent::harnesses::find_harness;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentAsksConfig {
    pub approvals_held: BTreeSet<String>,
    pub questions_held: BTreeSet<String>,
}

impl AgentAsksConfig {
    pub fn approval_held(&self, harness_id: &str) -> bool {
        let Some(h) = find_harness(harness_id) else {
            return false;
        };
        if !h.holds_approvals() {
            return false;
        }
        self.approvals_held.contains(harness_id)
    }

    pub fn question_held(&self, harness_id: &str) -> bool {
        let Some(h) = find_harness(harness_id) else {
            return false;
        };
        if !h.holds_questions() {
            return false;
        }
        self.questions_held.contains(harness_id)
    }

    /// 根据某条等待请求的 `holds` 与工具设置判断此次是否在岛上阻塞等候用户响应。
    pub fn wait_on_island(&self, harness_id: &str, holds: Option<bool>, is_question: bool) -> bool {
        if holds != Some(true) {
            // 工具本身也会弹窗（不阻塞）：灵屿可显示并直接代答（先答者生效）
            return true;
        }
        if is_question {
            self.question_held(harness_id)
        } else {
            self.approval_held(harness_id)
        }
    }

    pub fn set_approval_held(&mut self, harness_id: &str, held: bool) {
        if held {
            self.approvals_held.insert(harness_id.to_string());
        } else {
            self.approvals_held.remove(harness_id);
        }
    }

    pub fn set_question_held(&mut self, harness_id: &str, held: bool) {
        if held {
            self.questions_held.insert(harness_id.to_string());
        } else {
            self.questions_held.remove(harness_id);
        }
    }
}
