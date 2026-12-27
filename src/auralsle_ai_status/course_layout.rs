//! 课程岛「灵动模板」可视自定义布局模型（参考 `auralsle_music.rs` 的模块/槽位/坐标覆写架构）。
//!
//! - 卡片逻辑尺寸固定 `232 × 140`，所有元素支持 4px 网格吸附拖动、显隐开关、模块顺序调整与一键预设。
//! - 向后兼容持久化在现有 `config.course_layout` 字段中（以 `"v2:"` 前缀区分 JSON 布局与旧版文本模板）。

use serde::{Deserialize, Serialize};

pub const COURSE_CARD_W: f32 = 232.0;
pub const COURSE_CARD_H: f32 = 140.0;

pub const EL_TITLE: u8 = 0;
pub const EL_TIME: u8 = 1;
pub const EL_PLACE: u8 = 2;
pub const EL_META: u8 = 3;
pub const EL_COUNTDOWN: u8 = 4;
pub const EL_DND: u8 = 5;
pub const EL_PROGRESS: u8 = 6;
pub const EL_STATUS: u8 = 7;

pub const ALL_ELEMENT_IDS: [u8; 8] = [
    EL_TITLE,
    EL_TIME,
    EL_PLACE,
    EL_META,
    EL_COUNTDOWN,
    EL_DND,
    EL_PROGRESS,
    EL_STATUS,
];

pub fn element_label(id: u8) -> &'static str {
    match id {
        EL_TITLE => "课程名",
        EL_TIME => "时间段",
        EL_PLACE => "地点教室",
        EL_META => "教师与日期",
        EL_COUNTDOWN => "倒计时",
        EL_DND => "免打扰按钮",
        EL_PROGRESS => "课堂进度条",
        EL_STATUS => "状态标签",
        _ => "元素",
    }
}

pub fn resizable(id: u8) -> bool {
    matches!(
        id,
        EL_TITLE | EL_TIME | EL_PLACE | EL_META | EL_COUNTDOWN | EL_PROGRESS
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl CRect {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
    };

    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_visible(self) -> bool {
        self.w > 0.5 && self.h > 0.5
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CourseModule {
    Header,
    Title,
    Details,
    Progress,
    Footer,
}

impl CourseModule {
    pub const ALL: [Self; 5] = [
        Self::Header,
        Self::Title,
        Self::Details,
        Self::Progress,
        Self::Footer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Header => "顶栏信息",
            Self::Title => "课程名主标题",
            Self::Details => "地点与教师",
            Self::Progress => "课堂进度条",
            Self::Footer => "底部操作栏",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseSlot {
    pub kind: CourseModule,
    pub visible: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoursePlacement {
    pub element: u8,
    pub x: f32,
    pub y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CourseGeometry {
    pub slots: [CRect; 8],
    pub sep_y: Option<f32>,
    pub align: f32,
}

impl CourseGeometry {
    pub fn elements_of(&self) -> Vec<(u8, CRect)> {
        ALL_ELEMENT_IDS
            .iter()
            .copied()
            .filter_map(|id| {
                let r = self.slots[id as usize];
                r.is_visible().then_some((id, r))
            })
            .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseCustomLayout {
    pub version: u8,
    pub alignment: u8,
    pub gap: f32,
    pub show_sep: bool,
    pub show_badges: bool,
    pub modules: Vec<CourseSlot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<CoursePlacement>,
}

impl Default for CourseCustomLayout {
    fn default() -> Self {
        Self::preset_balanced()
    }
}

impl CourseCustomLayout {
    /// 预设 1：均衡卡片（全部 5 模块可见，清晰分层）。
    pub fn preset_balanced() -> Self {
        Self {
            version: 1,
            alignment: 0,
            gap: 6.0,
            show_sep: true,
            show_badges: true,
            modules: CourseModule::ALL
                .map(|kind| CourseSlot {
                    kind,
                    visible: true,
                })
                .to_vec(),
            elements: Vec::new(),
        }
    }

    /// 预设 2：极简专注（居中标题 + 进度轨 + 倒计时，去除多余徽章）。
    pub fn preset_minimal() -> Self {
        Self {
            version: 1,
            alignment: 1,
            gap: 8.0,
            show_sep: false,
            show_badges: false,
            modules: vec![
                CourseSlot {
                    kind: CourseModule::Header,
                    visible: false,
                },
                CourseSlot {
                    kind: CourseModule::Title,
                    visible: true,
                },
                CourseSlot {
                    kind: CourseModule::Details,
                    visible: false,
                },
                CourseSlot {
                    kind: CourseModule::Progress,
                    visible: true,
                },
                CourseSlot {
                    kind: CourseModule::Footer,
                    visible: true,
                },
            ],
            elements: vec![
                CoursePlacement {
                    element: EL_DND,
                    x: 156.0,
                    y: 96.0,
                    width: None,
                    visible: Some(false),
                },
                CoursePlacement {
                    element: EL_STATUS,
                    x: 164.0,
                    y: 52.0,
                    width: None,
                    visible: Some(false),
                },
            ],
        }
    }

    /// 预设 3：紧凑效率（省略进度条，收紧间距，强化时间/地点/倒计时/操作）。
    pub fn preset_compact() -> Self {
        Self {
            version: 1,
            alignment: 0,
            gap: 4.0,
            show_sep: true,
            show_badges: true,
            modules: vec![
                CourseSlot {
                    kind: CourseModule::Header,
                    visible: true,
                },
                CourseSlot {
                    kind: CourseModule::Title,
                    visible: true,
                },
                CourseSlot {
                    kind: CourseModule::Details,
                    visible: true,
                },
                CourseSlot {
                    kind: CourseModule::Progress,
                    visible: false,
                },
                CourseSlot {
                    kind: CourseModule::Footer,
                    visible: true,
                },
            ],
            elements: Vec::new(),
        }
    }

    /// 判断 `cfg.course_layout` 是否应走新版可视自定义布局渲染器（保留旧版手写文本模板兼容）。
    pub fn should_use_custom(raw: &str) -> bool {
        let trimmed = raw.trim();
        trimmed.is_empty()
            || trimmed == crate::auralsle_ai_status::config::DEFAULT_COURSE_LAYOUT
            || trimmed.starts_with("v2:")
            || trimmed.starts_with("{\"")
    }

    pub fn from_setting(raw: &str) -> Self {
        let trimmed = raw.trim();
        let json_str = trimmed.strip_prefix("v2:").unwrap_or(trimmed);
        if json_str.is_empty() || !json_str.starts_with('{') {
            return Self::default();
        }
        serde_json::from_str::<Self>(json_str)
            .ok()
            .filter(|l| l.validate().is_ok())
            .unwrap_or_default()
    }

    pub fn to_setting_string(&self) -> String {
        format!("v2:{}", serde_json::to_string(self).unwrap_or_default())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.alignment > 2
            || !self.gap.is_finite()
            || !(4.0..=14.0).contains(&self.gap)
        {
            return Err("布局版本、对齐或间距无效".into());
        }
        if self.modules.len() != CourseModule::ALL.len()
            || CourseModule::ALL
                .iter()
                .any(|kind| self.modules.iter().filter(|s| s.kind == *kind).count() != 1)
        {
            return Err("模块列表不完整".into());
        }
        if self.elements.len() > 16 {
            return Err("元素覆写数量异常".into());
        }
        for (idx, p) in self.elements.iter().enumerate() {
            if !ALL_ELEMENT_IDS.contains(&p.element) || !p.x.is_finite() || !p.y.is_finite() {
                return Err("元素坐标无效".into());
            }
            if self.elements[idx + 1..]
                .iter()
                .any(|other| other.element == p.element)
            {
                return Err("存在重复的元素覆写项".into());
            }
        }
        Ok(())
    }

    pub fn set_element(&mut self, element: u8, x: f32, y: f32, width: Option<f32>) {
        if !ALL_ELEMENT_IDS.contains(&element) {
            return;
        }
        let sx = ((x / 4.0).round() * 4.0).clamp(8.0, COURSE_CARD_W - 16.0);
        let sy = ((y / 4.0).round() * 4.0).clamp(6.0, COURSE_CARD_H - 12.0);
        let sw = width
            .filter(|_| resizable(element))
            .map(|w| ((w / 4.0).round() * 4.0).clamp(36.0, COURSE_CARD_W - 16.0));
        if let Some(slot) = self.elements.iter_mut().find(|p| p.element == element) {
            slot.x = sx;
            slot.y = sy;
            if sw.is_some() {
                slot.width = sw;
            }
        } else {
            self.elements.push(CoursePlacement {
                element,
                x: sx,
                y: sy,
                width: sw,
                visible: None,
            });
        }
    }

    pub fn set_element_visible(&mut self, element: u8, visible: bool) {
        if !ALL_ELEMENT_IDS.contains(&element) {
            return;
        }
        if let Some(slot) = self.elements.iter_mut().find(|p| p.element == element) {
            slot.visible = Some(visible);
        } else {
            let geom = self.geometry(COURSE_CARD_W, COURSE_CARD_H);
            let r = geom.slots[element as usize];
            let (dx, dy) = if r.is_visible() {
                (r.x, r.y)
            } else {
                (12.0, 12.0)
            };
            self.elements.push(CoursePlacement {
                element,
                x: dx,
                y: dy,
                width: None,
                visible: Some(visible),
            });
        }
    }

    pub fn is_element_visible(&self, element: u8) -> bool {
        if let Some(p) = self.elements.iter().find(|p| p.element == element) {
            if let Some(vis) = p.visible {
                return vis;
            }
        }
        let owner = match element {
            EL_TIME | EL_PLACE => CourseModule::Header,
            EL_TITLE => CourseModule::Title,
            EL_META | EL_STATUS => CourseModule::Details,
            EL_PROGRESS => CourseModule::Progress,
            EL_COUNTDOWN | EL_DND => CourseModule::Footer,
            _ => return false,
        };
        self.modules
            .iter()
            .find(|s| s.kind == owner)
            .is_some_and(|s| s.visible)
    }

    pub fn has_element_override(&self, element: u8) -> bool {
        self.elements.iter().any(|p| p.element == element)
    }

    pub fn reset_element(&mut self, element: u8) {
        self.elements.retain(|p| p.element != element);
    }

    pub fn move_module(&mut self, from: usize, to: usize) {
        if from < self.modules.len() && to < self.modules.len() && from != to {
            self.modules.swap(from, to);
        }
    }

    pub fn geometry(&self, w: f32, h: f32) -> CourseGeometry {
        let mut slots = [CRect::ZERO; 8];
        let pad_x = 12.0_f32;
        let inner_w = (w - pad_x * 2.0).max(80.0);
        let align = (self.alignment.min(2) as f32) * 0.5;
        let visible_mods: Vec<CourseModule> = self
            .modules
            .iter()
            .filter(|s| s.visible)
            .map(|s| s.kind)
            .collect();

        let mod_height = |m: CourseModule| -> f32 {
            match m {
                CourseModule::Header => 18.0,
                CourseModule::Title => 26.0,
                CourseModule::Details => 17.0,
                CourseModule::Progress => 10.0,
                CourseModule::Footer => 22.0,
            }
        };

        let footer_pos = visible_mods.iter().position(|&m| m == CourseModule::Footer);
        let sep_extra = if self.show_sep && footer_pos.is_some_and(|i| i > 0) {
            8.0
        } else {
            0.0
        };
        let base_sum: f32 = visible_mods.iter().copied().map(mod_height).sum();
        let gaps_count = visible_mods.len().saturating_sub(1) as f32;
        let max_gap_space = (h - 16.0 - base_sum - sep_extra).max(0.0);
        let eff_gap = if gaps_count > 0.0 {
            self.gap
                .clamp(4.0, 14.0)
                .min(max_gap_space / gaps_count)
                .max(1.5)
        } else {
            0.0
        };
        let total_h = base_sum + eff_gap * gaps_count + sep_extra;
        let mut y = ((h - total_h) * 0.5).clamp(7.0, 22.0);
        let mut sep_y = None;

        for (idx, m) in visible_mods.iter().copied().enumerate() {
            if self.show_sep && m == CourseModule::Footer && idx > 0 {
                sep_y = Some(y + 1.5);
                y += 8.0;
            }
            let mh = mod_height(m);
            match m {
                CourseModule::Header => {
                    let tw = 82.0_f32.min(inner_w * 0.44);
                    let pw = 92.0_f32.min(inner_w * 0.48);
                    match self.alignment {
                        1 => {
                            let group_w = tw + 6.0 + pw;
                            let start_x = pad_x + (inner_w - group_w).max(0.0) * 0.5;
                            slots[EL_TIME as usize] = CRect::new(start_x, y + 0.5, tw, 17.0);
                            slots[EL_PLACE as usize] =
                                CRect::new(start_x + tw + 6.0, y + 0.5, pw, 17.0);
                        }
                        2 => {
                            slots[EL_PLACE as usize] =
                                CRect::new(w - pad_x - pw, y + 0.5, pw, 17.0);
                            slots[EL_TIME as usize] =
                                CRect::new(w - pad_x - pw - 6.0 - tw, y + 0.5, tw, 17.0);
                        }
                        _ => {
                            slots[EL_TIME as usize] = CRect::new(pad_x, y + 0.5, tw, 17.0);
                            slots[EL_PLACE as usize] =
                                CRect::new(w - pad_x - pw, y + 0.5, pw, 17.0);
                        }
                    }
                }
                CourseModule::Title => {
                    slots[EL_TITLE as usize] = CRect::new(pad_x, y + 1.0, inner_w, 24.0);
                }
                CourseModule::Details => {
                    let st_w = 52.0_f32;
                    let meta_w = (inner_w - st_w - 6.0).max(60.0);
                    match self.alignment {
                        2 => {
                            slots[EL_STATUS as usize] =
                                CRect::new(pad_x, y + 0.5, st_w, 16.0);
                            slots[EL_META as usize] =
                                CRect::new(w - pad_x - meta_w, y + 0.5, meta_w, 16.0);
                        }
                        _ => {
                            slots[EL_META as usize] = CRect::new(pad_x, y + 0.5, meta_w, 16.0);
                            slots[EL_STATUS as usize] =
                                CRect::new(w - pad_x - st_w, y + 0.5, st_w, 16.0);
                        }
                    }
                }
                CourseModule::Progress => {
                    slots[EL_PROGRESS as usize] = CRect::new(pad_x, y + 1.0, inner_w, 8.0);
                }
                CourseModule::Footer => {
                    let dnd_w = 64.0_f32;
                    let dnd_vis = self
                        .elements
                        .iter()
                        .find(|p| p.element == EL_DND)
                        .and_then(|p| p.visible)
                        .unwrap_or(true);
                    let cd_w = if dnd_vis {
                        (inner_w - dnd_w - 6.0).max(64.0)
                    } else {
                        inner_w
                    };
                    match self.alignment {
                        1 if !dnd_vis => {
                            slots[EL_COUNTDOWN as usize] =
                                CRect::new(pad_x, y + 2.0, inner_w, 18.0);
                        }
                        2 => {
                            slots[EL_DND as usize] = CRect::new(pad_x, y + 1.0, dnd_w, 20.0);
                            slots[EL_COUNTDOWN as usize] =
                                CRect::new(w - pad_x - cd_w, y + 2.0, cd_w, 18.0);
                        }
                        _ => {
                            slots[EL_COUNTDOWN as usize] =
                                CRect::new(pad_x, y + 2.0, cd_w, 18.0);
                            slots[EL_DND as usize] =
                                CRect::new(w - pad_x - dnd_w, y + 1.0, dnd_w, 20.0);
                        }
                    }
                }
            }
            y += mh + eff_gap;
        }

        // 应用逐元素覆写（显隐 / 坐标 / 宽度），并严格钳制在卡片安全边距内
        for p in &self.elements {
            let idx = p.element as usize;
            if idx >= slots.len() {
                continue;
            }
            if p.visible == Some(false) {
                slots[idx] = CRect::ZERO;
                continue;
            }
            let base = if slots[idx].is_visible() {
                slots[idx]
            } else if p.visible == Some(true) {
                default_element_size(p.element)
            } else {
                continue;
            };
            let target_w = if resizable(p.element) {
                p.width
                    .unwrap_or(base.w)
                    .clamp(36.0, (w - 16.0).max(36.0))
            } else {
                base.w
            };
            let cx = p.x.clamp(8.0, (w - target_w - 8.0).max(8.0));
            let cy = p.y.clamp(6.0, (h - base.h - 6.0).max(6.0));
            slots[idx] = CRect::new(cx, cy, target_w, base.h);
        }

        CourseGeometry {
            slots,
            sep_y,
            align,
        }
    }
}

fn default_element_size(element: u8) -> CRect {
    match element {
        EL_TITLE => CRect::new(12.0, 38.0, 208.0, 24.0),
        EL_TIME => CRect::new(12.0, 12.0, 82.0, 17.0),
        EL_PLACE => CRect::new(128.0, 12.0, 92.0, 17.0),
        EL_META => CRect::new(12.0, 68.0, 150.0, 16.0),
        EL_COUNTDOWN => CRect::new(12.0, 108.0, 134.0, 18.0),
        EL_DND => CRect::new(156.0, 107.0, 64.0, 20.0),
        EL_PROGRESS => CRect::new(12.0, 88.0, 208.0, 8.0),
        EL_STATUS => CRect::new(168.0, 68.0, 52.0, 16.0),
        _ => CRect::ZERO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn course_custom_layout_roundtrip_validation_and_presets_fit_card() {
        for preset in [
            CourseCustomLayout::preset_balanced(),
            CourseCustomLayout::preset_minimal(),
            CourseCustomLayout::preset_compact(),
        ] {
            assert!(preset.validate().is_ok());
            let raw = preset.to_setting_string();
            assert!(raw.starts_with("v2:"));
            assert!(CourseCustomLayout::should_use_custom(&raw));
            let parsed = CourseCustomLayout::from_setting(&raw);
            assert_eq!(parsed, preset);

            let g = preset.geometry(COURSE_CARD_W, COURSE_CARD_H);
            for (_id, r) in g.elements_of() {
                assert!(r.x >= 7.5 && r.y >= 5.5, "rect out of top-left: {r:?}");
                assert!(
                    r.x + r.w <= COURSE_CARD_W - 7.5 && r.y + r.h <= COURSE_CARD_H - 5.5,
                    "rect out of bottom-right: {r:?}"
                );
            }
        }

        // 旧版手写模板走回退渲染器，默认值与空值走新版可视布局
        assert!(CourseCustomLayout::should_use_custom(""));
        assert!(CourseCustomLayout::should_use_custom(
            crate::auralsle_ai_status::config::DEFAULT_COURSE_LAYOUT
        ));
        assert!(!CourseCustomLayout::should_use_custom("{title}\n{teacher}"));

        // 4px 网格吸附与边界钳制
        let mut l = CourseCustomLayout::preset_balanced();
        l.set_element(EL_TITLE, 500.0, -20.0, Some(999.0));
        let p = l.elements.iter().find(|e| e.element == EL_TITLE).unwrap();
        assert_eq!(p.x, COURSE_CARD_W - 16.0);
        assert_eq!(p.y, 6.0);
        assert_eq!(p.width, Some(COURSE_CARD_W - 16.0));
        let g = l.geometry(COURSE_CARD_W, COURSE_CARD_H);
        let tr = g.slots[EL_TITLE as usize];
        assert!(tr.x >= 8.0 && tr.x + tr.w <= COURSE_CARD_W - 8.0 + 0.01);

        // 模块移动与单元素显隐
        l.move_module(0, 1);
        assert_eq!(l.modules[0].kind, CourseModule::Title);
        assert_eq!(l.modules[1].kind, CourseModule::Header);
        l.set_element_visible(EL_DND, false);
        assert!(!l.is_element_visible(EL_DND));
        assert!(!l.geometry(COURSE_CARD_W, COURSE_CARD_H).slots[EL_DND as usize].is_visible());

        // 非法 JSON 验证拒绝
        let mut bad = CourseCustomLayout::preset_balanced();
        bad.version = 99;
        assert!(bad.validate().is_err());
    }
}
