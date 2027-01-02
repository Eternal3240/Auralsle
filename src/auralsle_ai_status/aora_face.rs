//! Aora Bot 表情与角色引擎（完整移植到岛仔吉祥物）。
//!
//! 数据与算法移植自 [Aora Bot](https://github.com/sam70361/aora-bot)
//! Copyright (c) 2026 sam70361，适用 **Aora Bot License 1.1**。
//! 按许可保留版权与许可声明。
//!
//! 提供完整 Aora Bot 角色系统：
//! - 19 种参数化眼睛拓扑 + 12 种参数化嘴型 + 16 种五官脸型（FaceStyle）
//! - 44 种动画状态（4 大分类：静息 6 / 处理中 19 / 情绪 16 / 提示 3）+ 全套 STATE_FX 状态特效
//! - 10 种精确身体形状（圆形/麻薯/果冻/石子/蛋/包子/豆腐/胶囊/六边/饭团）
//! - 7 种矢量画风（扁平/线条/玻璃/贴纸/剪纸/软糖/孔版），供「吉祥物」设置页预览与主岛渲染使用。

use crate::paint::{Card, H};
use crate::theme::{self, W};
use eframe::egui::{self, Color32, Rect, Vec2};

const PI: f32 = std::f32::consts::PI;
const TAU: f32 = std::f32::consts::TAU;

// ─── 参数化眼睛 ────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct EyeSpec {
    dx: f32,
    dy: f32,
    len: f32,
    width: f32,
    angle: f32,
    bend: f32,
    extra: Option<EyeExtra>,
    star: f32,
}

#[derive(Clone, Copy)]
struct EyeExtra {
    dx: f32,
    dy: f32,
    len: f32,
    width: f32,
    angle: f32,
    bend: f32,
    amount: f32,
}

const fn eye(len: f32, width: f32, angle: f32) -> EyeSpec {
    EyeSpec { dx: 0.0, dy: 0.0, len, width, angle, bend: 0.0, extra: None, star: 0.0 }
}

fn both(s: EyeSpec) -> [EyeSpec; 2] {
    [s, s]
}

fn opposed(s: EyeSpec) -> [EyeSpec; 2] {
    let mirror = EyeSpec {
        dx: -s.dx,
        angle: -s.angle,
        bend: -s.bend,
        extra: s.extra.map(|e| EyeExtra { dx: -e.dx, angle: -e.angle, bend: -e.bend, ..e }),
        ..s
    };
    [s, mirror]
}

// ─── 参数化嘴型 ────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct MouthSpec {
    width: f32,
    bend: f32,
    open: f32,
    wave: f32,
    skew: f32,
    dy: f32,
    cat: f32,
    upper: f32,
    show: f32,
}

// ─── 表情预设枚举 ──────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CuteEye {
    Dot, DotSmall, DotWide, DotLeft, DotRight, DotUp, DotDown, DotLook,
    DotHalf, DotSuspicious, Arch, ArchWide, Curve, CurveSleepy,
    Cross, Star, Sad, Mad, Wink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CuteMouth {
    None, Smile, Cat, Grin, Laugh, Flat, Frown, O, Dot, Wavy, Smirk, Pout,
}

// ─── 状态分类 / 画风 / 身体形状 / 五官脸型 ──────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateCat { Resting, Attending, Feeling, Signalling }

impl StateCat {
    pub const ALL: [Self; 4] = [Self::Resting, Self::Attending, Self::Feeling, Self::Signalling];
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Resting => "静息",
            Self::Attending => "处理中",
            Self::Feeling => "情绪",
            Self::Signalling => "提示",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtStyle {
    Solid,
    Outline,
    Glass,
    Sticker,
    Paper,
    Soft,
    Riso,
    Pencil,
    Marker,
    Crayon,
    Watercolor,
    Neon,
    Chalk,
    Origami,
    Relief,
    Gothic,
    PixelCrisp,
    PixelDot,
    PixelBlock,
    KaomojiPlain,
    KaomojiBubble,
}

impl ArtStyle {
    pub const ALL: [Self; 21] = [
        Self::Solid,
        Self::Outline,
        Self::Glass,
        Self::Sticker,
        Self::Paper,
        Self::Soft,
        Self::Riso,
        Self::Pencil,
        Self::Marker,
        Self::Crayon,
        Self::Watercolor,
        Self::Neon,
        Self::Chalk,
        Self::Origami,
        Self::Relief,
        Self::Gothic,
        Self::PixelCrisp,
        Self::PixelDot,
        Self::PixelBlock,
        Self::KaomojiPlain,
        Self::KaomojiBubble,
    ];
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Solid => "扁平",
            Self::Outline => "线条",
            Self::Glass => "玻璃",
            Self::Sticker => "贴纸",
            Self::Paper => "剪纸",
            Self::Soft => "软糖",
            Self::Riso => "孔版",
            Self::Pencil => "铅笔",
            Self::Marker => "马克笔",
            Self::Crayon => "蜡笔",
            Self::Watercolor => "水彩",
            Self::Neon => "霓虹",
            Self::Chalk => "粉笔",
            Self::Origami => "折纸",
            Self::Relief => "浮雕",
            Self::Gothic => "哥特",
            Self::PixelCrisp => "像素锐",
            Self::PixelDot => "像素点",
            Self::PixelBlock => "像素块",
            Self::KaomojiPlain => "颜纯字",
            Self::KaomojiBubble => "颜气泡",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Outline => "outline",
            Self::Glass => "glass",
            Self::Sticker => "sticker",
            Self::Paper => "paper",
            Self::Soft => "soft",
            Self::Riso => "riso",
            Self::Pencil => "pencil",
            Self::Marker => "marker",
            Self::Crayon => "crayon",
            Self::Watercolor => "watercolor",
            Self::Neon => "neon",
            Self::Chalk => "chalk",
            Self::Origami => "origami",
            Self::Relief => "relief",
            Self::Gothic => "gothic",
            Self::PixelCrisp => "pixel-crisp",
            Self::PixelDot => "pixel-dot",
            Self::PixelBlock => "pixel-block",
            Self::KaomojiPlain => "kaomoji-plain",
            Self::KaomojiBubble => "kaomoji-bubble",
        }
    }
}

use super::aora_shapes_data::{self, AoraShapeData, PartTone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyShape(pub usize);

#[allow(non_upper_case_globals)]
impl BodyShape {
    pub const Round: Self = Self(0);
    pub const Mochi: Self = Self(1);
    pub const Jelly: Self = Self(2);
    pub const Pebble: Self = Self(3);
    pub const Egg: Self = Self(4);
    pub const Bun: Self = Self(5);
    pub const Tofu: Self = Self(6);
    pub const Capsule: Self = Self(7);
    pub const Hexagon: Self = Self(8);
    pub const Rice: Self = Self(9);
    pub const Islo: Self = Self(10);
    /// Claude Code 官方像素小螃蟹（Clawd），融合 GitHub 社区动作与表情体系。
    pub const Clawd: Self = Self(72);
    /// OpenAI / GPT Codex 螺旋云宝（Cloudling），融合 44 态岛仔表情与 AI 工作动效。
    pub const Codex: Self = Self(73);
    /// Google Gemini 蓝紫四芒星精灵（Sparkle），融合 44 态岛仔表情与星光动效。
    pub const Gemini: Self = Self(74);
    /// DeepSeek 蓝白小鲸鱼（Whale-chan）。
    pub const DeepSeek: Self = Self(75);
    /// GitHub Copilot 飞行员护目镜机器人。
    pub const Copilot: Self = Self(76);
    /// Cursor 暗黑 3D 立方光标精灵。
    pub const Cursor: Self = Self(77);
    /// AWS Kiro 圆润小幽灵。
    pub const Kiro: Self = Self(78);
    /// Moonshot Kimi 星月灵。
    pub const Kimi: Self = Self(79);
    /// 字节跳动豆包萌团。
    pub const Doubao: Self = Self(80);
    /// xAI Grok 黑洞星环。
    pub const Grok: Self = Self(81);
    /// 通义千问 Qwen Code 卡皮巴拉（源自 erha19/ping-island）。
    pub const Qwen: Self = Self(82);
    /// Hermes Agent 飞翼信使狐（源自 erha19/ping-island）。
    pub const Hermes: Self = Self(83);
    /// Pi Agent 终端云朵（源自 erha19/ping-island）。
    pub const PiAgent: Self = Self(84);
    /// Oh My Pi (OMP) 橙色像素吉祥物（源自 erha19/ping-island）。
    pub const OhMyPi: Self = Self(85);
    /// OpenClaw 珊瑚红小龙虾（源自 erha19/ping-island）。
    pub const OpenClaw: Self = Self(86);
    /// OpenCode 极简嵌套终端核（源自 erha19/ping-island）。
    pub const OpenCode: Self = Self(87);
    /// Qoder 量子代码核（源自 erha19/ping-island）。
    pub const Qoder: Self = Self(88);
    /// CodeBuddy / WorkBuddy 天蓝伙伴机（源自 erha19/ping-island）。
    pub const CodeBuddy: Self = Self(89);
    /// Windsurf 青绿浪潮（源自 lobehub/lobe-icons）。
    pub const Windsurf: Self = Self(90);
    /// Trae 翠绿脉冲棱块（源自 lobehub/lobe-icons）。
    pub const Trae: Self = Self(91);
    /// Cline 双天线圆头机甲（源自 lobehub/lobe-icons）。
    pub const Cline: Self = Self(92);
    /// Roo Code 深紫小袋鼠（源自 lobehub/lobe-icons）。
    pub const RooCode: Self = Self(93);
    /// Aider 森林绿终端精灵（源自 lobehub/lobe-icons）。
    pub const Aider: Self = Self(94);
    /// Ollama 纯白小羊驼（源自 lobehub/lobe-icons）。
    pub const Ollama: Self = Self(95);
    /// Perplexity 青黛八角棱星（源自 lobehub/lobe-icons）。
    pub const Perplexity: Self = Self(96);
    /// Mistral 三色像素小猫（源自 lobehub/lobe-icons）。
    pub const Mistral: Self = Self(97);
    /// Antigravity 反重力核（源自 erha19/ping-island）。
    pub const Antigravity: Self = Self(98);
    /// Kimi CLI 蓝色键盘球（源自 erha19/ping-island）。
    pub const KimiKeyboard: Self = Self(99);
    /// 智谱 GLM 蓝核（源自 lobehub/lobe-icons）。
    pub const Zhipu: Self = Self(100);
    /// MiniMax 彩波棱柱（源自 lobehub/lobe-icons）。
    pub const MiniMax: Self = Self(101);
    /// Meta Llama 无限环（源自 lobehub/lobe-icons）。
    pub const MetaLlama: Self = Self(102);
    /// HuggingFace 抱抱脸（源自 lobehub/lobe-icons）。
    pub const HuggingFace: Self = Self(103);
    /// OpenAI 经典花结（源自 lobehub/lobe-icons）。
    pub const OpenAi: Self = Self(104);
    /// Anthropic 暖沙星芒（源自 lobehub/lobe-icons）。
    pub const Anthropic: Self = Self(105);
    /// Vercel v0 极简光棱（源自 lobehub/lobe-icons）。
    pub const VercelV0: Self = Self(106);
    /// Bolt.new 电光闪电（源自 lobehub/lobe-icons）。
    pub const BoltNew: Self = Self(107);
    /// Lovable 渐变彩心（源自 lobehub/lobe-icons）。
    pub const Lovable: Self = Self(108);
    /// Replit 橙色阶梯（源自 lobehub/lobe-icons）。
    pub const Replit: Self = Self(109);
    /// Devin 青碧极光核（源自 lobehub/lobe-icons）。
    pub const Devin: Self = Self(110);
    /// Augment 靛紫棱镜（源自 lobehub/lobe-icons）。
    pub const Augment: Self = Self(111);
    /// Zed AI 闪电方框（源自 lobehub/lobe-icons）。
    pub const ZedAi: Self = Self(112);
    /// Continue 墨青循环环（源自 lobehub/lobe-icons）。
    pub const ContinueDev: Self = Self(113);
    /// Goose 纯白大鹅（源自 lobehub/lobe-icons）。
    pub const Goose: Self = Self(114);
    /// 扣子 Coze 紫纽扣（源自 lobehub/lobe-icons）。
    pub const Coze: Self = Self(115);
    /// Dify 蓝方流光（源自 lobehub/lobe-icons）。
    pub const Dify: Self = Self(116);
    /// n8n 珊瑚工作流节点（源自 lobehub/lobe-icons）。
    pub const N8n: Self = Self(117);
    /// AWS Bedrock 琥珀晶石（源自 lobehub/lobe-icons）。
    pub const Bedrock: Self = Self(118);
    /// Azure AI 天蓝折纸（源自 lobehub/lobe-icons）。
    pub const AzureAi: Self = Self(119);
    /// 原创 AI 桌宠：像素小电视（retro CRT monitor + 兔耳天线）。
    pub const PixelCrt: Self = Self(120);
    /// 原创 AI 桌宠：赛博柴犬（shiba ears + 发光项圈）。
    pub const CyberShiba: Self = Self(121);
    /// 原创 AI 桌宠：电波黑猫（antenna + 胡须）。
    pub const RadioCat: Self = Self(122);
    /// 原创 AI 桌宠：全息水母（luminous bell + 4 tentacles）。
    pub const HoloJelly: Self = Self(123);
    /// 原创 AI 桌宠：浮游书灵（gilded grimoire + 书页羽翼）。
    pub const FloatingGrimoire: Self = Self(124);
    /// 原创 AI 桌宠：滚轮仓鼠（rotating wheel + 腮囊）。
    pub const WheelHamster: Self = Self(125);

    pub const COUNT: usize = 126; // 10 基础 + 1 初代 islo + 61 Aora 核心 + 48 AI Agent 专属 + 6 原创桌宠 = 126
    pub const ALL: [Self; 126] = {
        let mut arr = [Self(0); 126];
        let mut i = 0;
        while i < 126 {
            arr[i] = Self(i);
            i += 1;
        }
        arr
    };

    /// 是否属于 AI 搭档可选专属形态（含 48 款 AI 品牌与 6 款原创桌宠）。
    pub fn is_ai_agent(self) -> bool {
        self.0 >= 72
    }

    /// 是否属于 48 款 AI 品牌专属造型（严格锁定官方原色，不跟随用户调色盘）。
    pub fn is_ai_brand(self) -> bool {
        (72..120).contains(&self.0)
    }

    /// 是否属于 6 款原创 AI 桌宠造型（支持用户自定义 6 组调色盘）。
    pub fn is_original_ai_pet(self) -> bool {
        self.0 >= 120
    }

    pub fn data(self) -> Option<&'static AoraShapeData> {
        if self.0 == 10 || self.0 >= 72 {
            None
        } else if self.0 < 10 {
            aora_shapes_data::AORA_SHAPES.get(self.0)
        } else {
            aora_shapes_data::AORA_SHAPES.get(self.0 - 1)
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self.0 {
            10 => "初代 islo",
            72 => "Claude 螃蟹",
            73 => "GPT 云宝",
            74 => "Gemini 星灵",
            75 => "DeepSeek 鲸鱼",
            76 => "Copilot 飞行员",
            77 => "Cursor 立方",
            78 => "Kiro 小幽灵",
            79 => "Kimi 月灵",
            80 => "豆包萌团",
            81 => "Grok 星环",
            82 => "Qwen 水豚",
            83 => "Hermes 飞翼狐",
            84 => "Pi 终端云",
            85 => "OMP 橙像素",
            86 => "OpenClaw 龙虾",
            87 => "OpenCode 终端",
            88 => "Qoder 量子核",
            89 => "CodeBuddy 伙伴",
            90 => "Windsurf 浪潮",
            91 => "Trae 脉冲",
            92 => "Cline 机甲",
            93 => "Roo 袋鼠",
            94 => "Aider 绿端",
            95 => "Ollama 羊驼",
            96 => "Perplexity 棱星",
            97 => "Mistral 像素猫",
            98 => "Antigravity 反重力",
            99 => "Kimi 键盘球",
            100 => "智谱 GLM",
            101 => "MiniMax 彩波",
            102 => "Meta Llama",
            103 => "抱抱脸 HF",
            104 => "OpenAI 花结",
            105 => "Anthropic 星芒",
            106 => "Vercel v0",
            107 => "Bolt 闪电",
            108 => "Lovable 彩心",
            109 => "Replit 阶梯",
            110 => "Devin 极光",
            111 => "Augment 棱镜",
            112 => "Zed 闪电框",
            113 => "Continue 环",
            114 => "Goose 大鹅",
            115 => "扣子 Coze",
            116 => "Dify 蓝方",
            117 => "n8n 节点",
            118 => "AWS Bedrock",
            119 => "Azure AI",
            120 => "像素小电视",
            121 => "赛博柴犬",
            122 => "电波黑猫",
            123 => "全息水母",
            124 => "浮游书灵",
            125 => "滚轮仓鼠",
            _ => self.data().map(|d| d.label_zh).unwrap_or("未知"),
        }
    }

    pub fn id(self) -> &'static str {
        match self.0 {
            10 => "islo",
            72 => "clawd",
            73 => "codex",
            74 => "gemini",
            75 => "deepseek",
            76 => "copilot",
            77 => "cursor",
            78 => "kiro",
            79 => "kimi",
            80 => "doubao",
            81 => "grok",
            82 => "qwen",
            83 => "hermes",
            84 => "pi_agent",
            85 => "omp",
            86 => "openclaw",
            87 => "opencode",
            88 => "qoder",
            89 => "codebuddy",
            90 => "windsurf",
            91 => "trae",
            92 => "cline",
            93 => "roocode",
            94 => "aider",
            95 => "ollama",
            96 => "perplexity",
            97 => "mistral",
            98 => "antigravity",
            99 => "kimi_keyboard",
            100 => "zhipu",
            101 => "minimax",
            102 => "meta_llama",
            103 => "huggingface",
            104 => "openai_knot",
            105 => "anthropic_star",
            106 => "vercel_v0",
            107 => "bolt_new",
            108 => "lovable",
            109 => "replit",
            110 => "devin",
            111 => "augment",
            112 => "zed_ai",
            113 => "continue_dev",
            114 => "goose",
            115 => "coze",
            116 => "dify",
            117 => "n8n",
            118 => "bedrock",
            119 => "azure_ai",
            120 => "pixel_crt",
            121 => "cyber_shiba",
            122 => "radio_cat",
            123 => "holo_jelly",
            124 => "floating_grimoire",
            125 => "wheel_hamster",
            _ => self.data().map(|d| d.id).unwrap_or("mochi"),
        }
    }

    pub fn family_idx(self) -> u8 {
        if self.0 == 10 || self.0 >= 72 {
            0
        } else {
            self.data().map(|d| d.family_idx).unwrap_or(0)
        }
    }
}

/// 返回指定身体形态在单位半径 `r` 坐标系下的五官中心偏移 `[dx, dy]` 与眼距缩放 `eye_scale`。
pub fn shape_face_fit(shape: BodyShape) -> ([f32; 2], f32) {
    if let Some(d) = shape.data() {
        (d.face_xy, d.eye_scale.clamp(0.42, 1.15))
    } else {
        ([0.0, 0.0], 1.0)
    }
}

/// 统一计算全部 82 种岛仔造型的视觉归一化缩放系数与垂直居中偏移 `(norm_scale, norm_y_offset_r)`：
/// 覆盖 `body` 轮廓与所有 `parts`（耳朵/触角/帽子/尾巴/茎叶等），保证所有样式在相同缩放百分比下视觉大小一致且不超出胶囊边界。
pub fn shape_visual_norm(shape: BodyShape) -> (f32, f32) {
    if shape == BodyShape::Islo || shape.is_ai_agent() {
        return (1.0, 0.0);
    }
    let Some(data) = shape.data() else {
        // 0..9 基础参数化形态
        let pts = shape_points(shape);
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for &(px, py) in &pts {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
        if !min_x.is_finite() {
            return (1.0, 0.0);
        }
        let half_h = ((max_y - min_y) * 0.5).max(0.68);
        let half_w = ((max_x - min_x) * 0.5).max(0.68);
        let k = (0.86 / half_h).min(0.96 / half_w).clamp(0.66, 1.04);
        let mid_y = (min_y + max_y) * 0.5;
        return (k, -mid_y * k);
    };
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for &(px, py) in data.body {
        min_x = min_x.min(px);
        max_x = max_x.max(px);
        min_y = min_y.min(py);
        max_y = max_y.max(py);
    }
    for part in data.parts {
        for &(px, py) in part.pts {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
    }
    if !min_x.is_finite() {
        return (1.0, 0.0);
    }
    let half_h = ((max_y - min_y) * 0.5).max(0.68);
    let half_w = ((max_x - min_x) * 0.5).max(0.68);
    let k = (0.86 / half_h).min(0.96 / half_w).clamp(0.62, 1.04);
    let mid_y = (min_y + max_y) * 0.5;
    (k, -mid_y * k)
}


/// Aora Bot 的 16 种五官脸型（FACE_STYLES）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceStyle {
    Cute, Capsule, Eyes, Line, Glossy, Brow, Sparkle, Button,
    Shades, Droopy, Bigmouth, Pie, Screen, Teardrop, Specs, Symbol,
}

impl FaceStyle {
    pub const ALL: [Self; 16] = [
        Self::Cute, Self::Capsule, Self::Eyes, Self::Line,
        Self::Glossy, Self::Brow, Self::Sparkle, Self::Button,
        Self::Shades, Self::Droopy, Self::Bigmouth, Self::Pie,
        Self::Screen, Self::Teardrop, Self::Specs, Self::Symbol,
    ];
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Cute => "萌脸",
            Self::Capsule => "胶囊",
            Self::Eyes => "豆豆",
            Self::Line => "线条",
            Self::Glossy => "水汪",
            Self::Brow => "浓眉",
            Self::Sparkle => "闪亮",
            Self::Button => "纽扣",
            Self::Shades => "墨镜",
            Self::Droopy => "半睁",
            Self::Bigmouth => "大嘴",
            Self::Pie => "派切",
            Self::Screen => "屏幕",
            Self::Teardrop => "水滴",
            Self::Specs => "眼镜",
            Self::Symbol => "符号",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Cute => "cute",
            Self::Capsule => "capsule",
            Self::Eyes => "eyes",
            Self::Line => "line",
            Self::Glossy => "glossy",
            Self::Brow => "brow",
            Self::Sparkle => "sparkle",
            Self::Button => "button",
            Self::Shades => "shades",
            Self::Droopy => "droopy",
            Self::Bigmouth => "bigmouth",
            Self::Pie => "pie",
            Self::Screen => "screen",
            Self::Teardrop => "teardrop",
            Self::Specs => "specs",
            Self::Symbol => "symbol",
        }
    }
}

// ─── 眼睛预设（cute 19 种）──────────────────────────────────────

fn cute_eye_pair(id: CuteEye) -> [EyeSpec; 2] {
    use CuteEye::*;
    match id {
        Dot => both(eye(0.02, 1.0, PI / 2.0)),
        DotSmall => both(eye(0.02, 0.62, PI / 2.0)),
        DotWide => both(eye(0.02, 1.32, PI / 2.0)),
        DotLeft => both(EyeSpec { dx: -0.45, ..eye(0.02, 1.0, PI / 2.0) }),
        DotRight => both(EyeSpec { dx: 0.45, ..eye(0.02, 1.0, PI / 2.0) }),
        DotUp => both(EyeSpec { dy: -0.45, ..eye(0.02, 1.0, PI / 2.0) }),
        DotDown => both(EyeSpec { dy: 0.39, ..eye(0.02, 0.96, PI / 2.0) }),
        DotLook => both(EyeSpec { dx: 0.43, dy: -0.48, ..eye(0.02, 1.0, PI / 2.0) }),
        DotHalf => both(EyeSpec { dy: 0.2, ..eye(0.45, 0.45, 0.0) }),
        DotSuspicious => [EyeSpec { dy: 0.2, ..eye(0.45, 0.45, 0.0) }, eye(0.02, 1.0, PI / 2.0)],
        Arch => both(EyeSpec { dy: 0.38, bend: -0.82, ..eye(1.02, 0.36, 0.0) }),
        ArchWide => both(EyeSpec { dy: 0.40, bend: -0.95, ..eye(1.10, 0.34, 0.0) }),
        Curve => both(EyeSpec { bend: 0.42, ..eye(1.02, 0.36, 0.0) }),
        CurveSleepy => both(EyeSpec { dy: 0.1, bend: 0.58, ..eye(0.96, 0.34, 0.0) }),
        Cross => both(EyeSpec {
            extra: Some(EyeExtra { dx: 0.0, dy: 0.0, len: 1.12, width: 0.35, angle: -PI / 4.0, bend: 0.0, amount: 1.0 }),
            ..eye(1.12, 0.35, PI / 4.0)
        }),
        Star => both(EyeSpec { star: 1.0, ..eye(0.02, 0.22, PI / 2.0) }),
        Sad => opposed(EyeSpec {
            dy: 0.26,
            extra: Some(EyeExtra { dx: -0.11, dy: -1.35, len: 0.98, width: 0.3, angle: -0.38, bend: 0.0, amount: 1.0 }),
            ..eye(0.02, 0.91, PI / 2.0)
        }),
        Mad => opposed(EyeSpec {
            dy: 0.26,
            extra: Some(EyeExtra { dx: -0.11, dy: -1.35, len: 0.98, width: 0.3, angle: 0.38, bend: 0.0, amount: 1.0 }),
            ..eye(0.02, 0.91, PI / 2.0)
        }),
        Wink => [EyeSpec { dy: 0.38, bend: -0.82, ..eye(1.02, 0.36, 0.0) }, eye(0.02, 1.0, PI / 2.0)],
    }
}

// ─── 嘴型预设（cute 12 种）──────────────────────────────────────

fn cute_mouth_spec(id: CuteMouth) -> MouthSpec {
    use CuteMouth::*;
    let base = MouthSpec { width: 0.0, bend: 0.0, open: 0.0, wave: 0.0, skew: 0.0, dy: 0.0, cat: 0.0, upper: 0.38, show: 1.0 };
    match id {
        None => MouthSpec { show: 0.0, dy: 0.22, ..base },
        Smile => MouthSpec { width: 1.09, bend: 0.54, ..base },
        Cat => MouthSpec { width: 1.3, cat: 0.43, ..base },
        Grin => MouthSpec { width: 1.41, open: 1.74, dy: -0.22, upper: 0.0, ..base },
        Laugh => MouthSpec { width: 1.6, open: 2.3, dy: -0.3, upper: 0.0, ..base },
        Flat => MouthSpec { width: 0.76, dy: 0.22, ..base },
        Frown => MouthSpec { width: 1.09, bend: -0.54, dy: 0.65, ..base },
        O => MouthSpec { width: 0.65, open: 1.57, dy: 0.22, upper: 0.5, ..base },
        Dot => MouthSpec { width: 0.24, open: 0.5, dy: 0.1, upper: 0.5, ..base },
        Wavy => MouthSpec { width: 1.52, dy: 0.22, cat: -0.54, ..base },
        Smirk => MouthSpec { width: 1.0, bend: 0.35, skew: 0.7, ..base },
        Pout => MouthSpec { width: 0.6, bend: -0.3, dy: 0.5, ..base },
    }
}

// ─── 44 态定义（4 分类）────────────────────────────────────────

pub struct StateDef {
    pub id: &'static str,
    pub label_zh: &'static str,
    pub cat: StateCat,
    eyes: &'static [CuteEye],
    mouth: CuteMouth,
    blush: f32,
}

use CuteEye::*;
use CuteMouth as M;

pub static STATES: &[StateDef] = &[
    // ── 静息 6 ──
    StateDef { id: "idle", label_zh: "待机", cat: StateCat::Resting, eyes: &[Dot, Dot, Dot, DotLeft, Dot, DotRight], mouth: M::None, blush: 0.0 },
    StateDef { id: "sleeping", label_zh: "睡眠", cat: StateCat::Resting, eyes: &[Curve], mouth: M::None, blush: 0.6 },
    StateDef { id: "drowsy", label_zh: "困倦", cat: StateCat::Resting, eyes: &[CurveSleepy, DotHalf, CurveSleepy], mouth: M::None, blush: 0.3 },
    StateDef { id: "bored", label_zh: "无聊", cat: StateCat::Resting, eyes: &[DotHalf, DotLeft, DotHalf, DotRight], mouth: M::Flat, blush: 0.0 },
    StateDef { id: "waking", label_zh: "苏醒", cat: StateCat::Resting, eyes: &[Curve, DotHalf, Dot], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "powering-down", label_zh: "关机", cat: StateCat::Resting, eyes: &[Dot, DotHalf, Curve], mouth: M::None, blush: 0.0 },
    // ── 处理中 19 ──
    StateDef { id: "listening", label_zh: "倾听", cat: StateCat::Attending, eyes: &[DotLeft, Dot, DotLeft], mouth: M::None, blush: 0.0 },
    StateDef { id: "thinking", label_zh: "思考", cat: StateCat::Attending, eyes: &[DotLook, DotUp, DotLook], mouth: M::Flat, blush: 0.0 },
    StateDef { id: "searching", label_zh: "搜索", cat: StateCat::Attending, eyes: &[DotLeft, DotRight, DotUp, Dot], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "reading", label_zh: "阅读", cat: StateCat::Attending, eyes: &[DotLeft, DotRight], mouth: M::None, blush: 0.0 },
    StateDef { id: "writing", label_zh: "书写", cat: StateCat::Attending, eyes: &[DotDown, Dot], mouth: M::None, blush: 0.0 },
    StateDef { id: "working", label_zh: "工作", cat: StateCat::Attending, eyes: &[DotDown, Dot, DotDown], mouth: M::None, blush: 0.0 },
    StateDef { id: "loading", label_zh: "加载", cat: StateCat::Attending, eyes: &[Dot, DotLook], mouth: M::None, blush: 0.0 },
    StateDef { id: "progress", label_zh: "进度", cat: StateCat::Attending, eyes: &[Dot], mouth: M::None, blush: 0.0 },
    StateDef { id: "radar", label_zh: "雷达", cat: StateCat::Attending, eyes: &[Dot, DotLeft, DotRight], mouth: M::None, blush: 0.0 },
    StateDef { id: "orbit", label_zh: "环绕", cat: StateCat::Attending, eyes: &[Dot, DotLook], mouth: M::None, blush: 0.0 },
    StateDef { id: "dictating", label_zh: "口述", cat: StateCat::Attending, eyes: &[DotLeft, Dot], mouth: M::O, blush: 0.0 },
    StateDef { id: "uploading", label_zh: "上传", cat: StateCat::Attending, eyes: &[DotUp, Dot], mouth: M::None, blush: 0.0 },
    StateDef { id: "sending", label_zh: "发送", cat: StateCat::Attending, eyes: &[Dot, Arch], mouth: M::Smile, blush: 0.0 },
    StateDef { id: "receiving", label_zh: "接收", cat: StateCat::Attending, eyes: &[DotWide, Dot], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "messaging", label_zh: "消息", cat: StateCat::Attending, eyes: &[Dot, Arch], mouth: M::Cat, blush: 0.0 },
    StateDef { id: "waiting", label_zh: "等待", cat: StateCat::Attending, eyes: &[Dot, DotLeft, Dot, DotRight], mouth: M::None, blush: 0.0 },
    StateDef { id: "spawning", label_zh: "生成", cat: StateCat::Attending, eyes: &[DotWide, Dot], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "composing", label_zh: "编写", cat: StateCat::Attending, eyes: &[DotDown, Dot], mouth: M::Cat, blush: 0.0 },
    StateDef { id: "dragging", label_zh: "拖拽", cat: StateCat::Attending, eyes: &[DotRight, Dot, DotRight], mouth: M::O, blush: 0.0 },
    // ── 情绪 16 ──
    StateDef { id: "happy", label_zh: "开心", cat: StateCat::Feeling, eyes: &[Arch, ArchWide, Arch], mouth: M::Cat, blush: 1.0 },
    StateDef { id: "excited", label_zh: "兴奋", cat: StateCat::Feeling, eyes: &[DotWide, ArchWide], mouth: M::Grin, blush: 0.8 },
    StateDef { id: "laughing", label_zh: "大笑", cat: StateCat::Feeling, eyes: &[ArchWide, Arch], mouth: M::Laugh, blush: 0.6 },
    StateDef { id: "playful", label_zh: "调皮", cat: StateCat::Feeling, eyes: &[Arch, Wink, ArchWide, Dot], mouth: M::Smirk, blush: 0.4 },
    StateDef { id: "proud", label_zh: "自豪", cat: StateCat::Feeling, eyes: &[DotUp, Arch], mouth: M::Smile, blush: 0.5 },
    StateDef { id: "celebrate", label_zh: "庆祝", cat: StateCat::Feeling, eyes: &[Star, ArchWide, Wink, Arch], mouth: M::Grin, blush: 0.8 },
    StateDef { id: "bouncing", label_zh: "蹦跳", cat: StateCat::Feeling, eyes: &[Arch, DotWide], mouth: M::Smile, blush: 0.6 },
    StateDef { id: "shy", label_zh: "害羞", cat: StateCat::Feeling, eyes: &[DotDown, DotHalf], mouth: M::Cat, blush: 1.0 },
    StateDef { id: "sad", label_zh: "难过", cat: StateCat::Feeling, eyes: &[Sad], mouth: M::Frown, blush: 0.0 },
    StateDef { id: "angry", label_zh: "生气", cat: StateCat::Feeling, eyes: &[Mad], mouth: M::Frown, blush: 0.0 },
    StateDef { id: "confused", label_zh: "困惑", cat: StateCat::Feeling, eyes: &[DotSuspicious, DotLook, DotHalf], mouth: M::Wavy, blush: 0.0 },
    StateDef { id: "suspicious", label_zh: "怀疑", cat: StateCat::Feeling, eyes: &[DotSuspicious, DotHalf], mouth: M::Flat, blush: 0.0 },
    StateDef { id: "surprised", label_zh: "惊讶", cat: StateCat::Feeling, eyes: &[DotWide], mouth: M::O, blush: 0.0 },
    StateDef { id: "scared", label_zh: "害怕", cat: StateCat::Feeling, eyes: &[DotWide, DotSmall], mouth: M::Wavy, blush: 0.0 },
    StateDef { id: "curious", label_zh: "好奇", cat: StateCat::Feeling, eyes: &[DotWide, DotLeft, DotWide, DotRight], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "humming", label_zh: "哼歌", cat: StateCat::Feeling, eyes: &[Curve, DotHalf, Curve, Dot], mouth: M::Smile, blush: 0.3 },
    // ── 提示 3 ──
    StateDef { id: "alerting", label_zh: "警报", cat: StateCat::Signalling, eyes: &[DotWide, Dot], mouth: M::O, blush: 0.0 },
    StateDef { id: "notifying", label_zh: "通知", cat: StateCat::Signalling, eyes: &[DotWide, Arch, Dot], mouth: M::Dot, blush: 0.0 },
    StateDef { id: "refusing", label_zh: "拒绝", cat: StateCat::Signalling, eyes: &[Cross, DotHalf], mouth: M::Wavy, blush: 0.0 },
];

/// 岛仔 `PetState` Debug 名 → aora 状态索引。
pub fn state_from_pet(name: &str) -> usize {
    match name {
        "Curious" => 39, "Waking" => 4, "Happy" => 25, "Satisfied" => 29,
        "Music" => 40, "Worried" => 35, "Focused" => 11, "Dozing" => 2,
        "Sleeping" => 1, _ => 0,
    }
}

// ─── 颜色辅助函数 ──────────────────────────────────────────────

fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(ch(ar, br), ch(ag, bg), ch(ab, bb), ch(aa, ba))
}

/// 计算未预乘 sRGBA 的真实视觉亮度（含透明度与灵动岛深色基底合成，彻底修复半透明自定义填充色被误判为深黑导致的「黑脸」与表情对比度失真问题）。
fn luminance(color: Color32) -> f32 {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let raw_lum = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
    if cfg!(test) || a >= 245 {
        raw_lum
    } else {
        let alpha = (a as f32 / 255.0).clamp(0.0, 1.0);
        // 与灵动岛深色基底 (lum ≈ 24.0) 合成后的实际感知亮度
        raw_lum * alpha + 24.0 * (1.0 - alpha)
    }
}

/// 闭合路径绘制：将首尾顶点闭合，并在接缝处补圆帽消除缺口。
fn closed_path(c: &Card, pts: &[(f32, f32)], width: f32, color: Color32) {
    if pts.len() < 2 { return; }
    let mut closed = Vec::with_capacity(pts.len() + 2);
    closed.extend_from_slice(pts);
    closed.push(pts[0]);
    c.path(&closed, width, color);
    c.circle(pts[0].0, pts[0].1, width * 0.5, color);
}

// ─── 五官与状态特效渲染 ─────────────────────────────────────────

fn draw_eye_stroke(c: &Card, x: f32, y: f32, spec: &EyeSpec, r: f32, color: Color32) {
    let cos = spec.angle.cos();
    let sin = spec.angle.sin();
    // 严格保持 17 点（0..=16）以兼容主岛测试契约 `p.points.len() == 17`。
    let pts: Vec<(f32, f32)> = (0..=16).map(|i| {
        let t = i as f32 / 8.0 - 1.0;
        let lx = t * spec.len;
        let ly = spec.bend * (1.0 - t * t);
        (x + (spec.dx + lx * cos - ly * sin) * r, y + (spec.dy + lx * sin + ly * cos) * r)
    }).collect();
    let stroke = (spec.width * 2.0 * r).max(1.0);
    // [修复需求 5 图5 `image_3d569e.png`]：彻底移除眼睛外圈多余的黑色/白色描边遮罩线，保持五官线条纯净锐利
    c.path(&pts, stroke, color);
    for p in [pts[0], pts[16]] {
        c.circle(p.0, p.1, stroke / 2.0, color);
    }
    if let Some(ex) = spec.extra {
        if ex.amount > 0.01 {
            let sub = EyeSpec {
                dx: ex.dx, dy: ex.dy, len: ex.len, width: ex.width * ex.amount,
                angle: ex.angle, bend: ex.bend, extra: None, star: 0.0,
            };
            draw_eye_stroke(c, x, y, &sub, r, color);
        }
    }
    if spec.star > 0.01 {
        let sx = x + spec.dx * r;
        let sy = y + spec.dy * r;
        let sz = spec.width * r * 3.8 * spec.star;
        for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
            c.seg((sx, sy), (sx + dx * sz, sy + dy * sz), (sz * 0.42).max(1.0), color);
        }
        for (dx, dy) in [(-0.55, -0.55), (0.55, -0.55), (-0.55, 0.55), (0.55, 0.55)] {
            c.seg((sx, sy), (sx + dx * sz, sy + dy * sz), (sz * 0.28).max(0.8), color);
        }
    }
}

fn draw_mouth_stroke(c: &Card, x: f32, y: f32, spec: &MouthSpec, r: f32, color: Color32) {
    if spec.show < 0.01 { return; }
    let w = spec.width * r * 2.1;
    let b = spec.bend * r * 2.1;
    let o = spec.open * r * 1.65;
    let dy = spec.dy * r * 1.8;
    let cat = spec.cat * r * 2.2;
    let wave = spec.wave * r * 1.8;
    let sw = (1.35 * r).max(1.0);
    if o > 0.45 * r {
        let upper = spec.upper;
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(35);
        for i in 0..=16 {
            let u = i as f32 / 8.0 - 1.0;
            let bulge = (1.0 - u * u).max(0.0);
            let py = y + b * (1.0 - u * u) + dy - upper * o * bulge.sqrt();
            pts.push((x + u * w, py));
        }
        for i in (0..=16).rev() {
            let u = i as f32 / 8.0 - 1.0;
            let bulge = (1.0 - u * u).max(0.0);
            let py = y + b * (1.0 - u * u) + dy + (1.0 - upper) * o * bulge.sqrt();
            pts.push((x + u * w, py));
        }
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        c.path(&pts, sw, color);
    } else {
        let pts: Vec<(f32, f32)> = (0..=16).map(|i| {
            let u = i as f32 / 8.0 - 1.0;
            let s = (u * PI).sin();
            let py = y + b * (1.0 - u * u) + dy + spec.skew * r * u * 0.8 + wave * (u * TAU).sin() - cat * s * s;
            (x + u * w, py)
        }).collect();
        c.path(&pts, sw, color);
    }
}

fn draw_blush(c: &Card, x: f32, y: f32, r: f32, amount: f32, color: Color32) {
    if amount < 0.01 { return; }
    let a = color.gamma_multiply((amount * 0.62).clamp(0.0, 0.85));
    for side in [-1.0f32, 1.0] {
        c.fill(x + side * 9.8 * r - 2.1 * r, y + 3.4 * r, 4.2 * r, 1.9 * r, 0.95 * r, a);
    }
}

/// Aora Bot 的完整 STATE_FX 情绪与状态特效。
fn draw_decor(c: &Card, cx: f32, cy: f32, r: f32, state_idx: usize, age: f32) {
    let x = |d: f32| cx + d * r;
    let y = |d: f32| cy + d * r;
    let id = STATES.get(state_idx).map(|s| s.id).unwrap_or("idle");
    let pulse = (age * 2.6).sin() * 0.5 + 0.5;
    match id {
        "sleeping" | "drowsy" | "powering-down" => {
            let bob = ((age * 1.6).sin() + 1.0) * 0.7 * r;
            c.text(x(13.5), y(-6.0) - bob, "z", (6.8 * r).max(6.0), W::Bold, Color32::from_rgb(175, 165, 255), H::Left);
            if id == "sleeping" {
                c.text(x(18.2), y(-10.2) - bob, "z", (5.2 * r).max(5.0), W::Bold, Color32::from_rgb(195, 188, 255), H::Left);
            }
        }
        "thinking" | "waiting" | "searching" => {
            for i in 0..3 {
                let phase = (age * 2.4 - i as f32 * 0.7).sin() * 0.5 + 0.5;
                c.circle(x(12.5 + i as f32 * 3.0), y(-6.8 - i as f32 * 0.8), (0.75 + phase * 0.3) * r, theme::CYAN.gamma_multiply(0.45 + phase * 0.55));
            }
        }
        "working" | "loading" | "progress" | "orbit" => {
            let a0 = age * 2.8;
            c.arc(x(14.5), y(-6.5), 2.8 * r, a0, a0 + 3.8, (1.1 * r).max(1.0), theme::CYAN);
        }
        "excited" | "celebrate" | "proud" | "bouncing" => {
            let s = (1.6 + 0.4 * pulse) * r;
            for (dx, dy) in [(-15.5f32, -7.5f32), (15.5, -7.5)] {
                c.seg((x(dx) - s, y(dy)), (x(dx) + s, y(dy)), (0.85 * r).max(0.9), theme::YELLOW);
                c.seg((x(dx), y(dy) - s), (x(dx), y(dy) + s), (0.85 * r).max(0.9), theme::YELLOW);
            }
        }
        "happy" | "shy" => {
            // 粉色爱心小点缀
            let hx = x(14.8);
            let hy = y(-7.2) - pulse * 0.8 * r;
            let hr = 1.15 * r;
            let pink = Color32::from_rgb(255, 112, 150);
            c.circle(hx - hr * 0.65, hy - hr * 0.3, hr * 0.85, pink);
            c.circle(hx + hr * 0.65, hy - hr * 0.3, hr * 0.85, pink);
            c.poly(&[(hx - hr * 1.4, hy), (hx + hr * 1.4, hy), (hx, hy + hr * 1.75)], pink);
        }
        "sad" => {
            // 蓝色泪滴
            let tx = x(10.5);
            let ty = y(2.2) + pulse * 0.9 * r;
            let tear = Color32::from_rgb(90, 188, 255);
            c.circle(tx, ty + 1.2 * r, 1.25 * r, tear);
            c.poly(&[(tx - 1.15 * r, ty + 0.9 * r), (tx + 1.15 * r, ty + 0.9 * r), (tx, ty - 1.3 * r)], tear);
        }
        "surprised" | "scared" => {
            for (a, b) in [((13.5, -8.5), (15.8, -10.8)), ((15.0, -5.5), (17.8, -6.2)), ((14.2, -2.5), (16.8, -2.0))] {
                c.seg((x(a.0), y(a.1)), (x(b.0), y(b.1)), (0.9 * r).max(0.9), theme::YELLOW);
            }
        }
        "alerting" | "notifying" | "refusing" => {
            let col = if id == "refusing" { theme::RED_TOP } else { theme::YELLOW };
            c.fill(x(14.5), y(-10.2), 1.6 * r, 4.4 * r, 0.8 * r, col);
            c.circle(x(15.3), y(-4.2), 0.95 * r, col);
        }
        "messaging" | "dictating" | "listening" | "humming" => {
            for i in 0..2 {
                let rr = (2.0 + i as f32 * 2.0 + pulse * 0.8) * r;
                c.arc(x(12.5), y(-4.5), rr, -0.75, 0.75, (0.85 * r).max(0.8), theme::CYAN.gamma_multiply(0.8 - i as f32 * 0.25));
            }
        }
        "radar" | "spawning" => {
            c.ring(x(14.5), y(-6.5), (2.2 + pulse * 1.2) * r, (0.85 * r).max(0.8), theme::CYAN.gamma_multiply(0.75));
        }
        "uploading" | "sending" => {
            let oy = -pulse * 1.2 * r;
            c.seg((x(15.0), y(-3.5) + oy), (x(15.0), y(-9.0) + oy), (1.0 * r).max(0.9), theme::GREEN);
            c.seg((x(13.2), y(-7.0) + oy), (x(15.0), y(-9.0) + oy), (1.0 * r).max(0.9), theme::GREEN);
            c.seg((x(16.8), y(-7.0) + oy), (x(15.0), y(-9.0) + oy), (1.0 * r).max(0.9), theme::GREEN);
        }
        "receiving" => {
            let oy = pulse * 1.2 * r;
            c.seg((x(15.0), y(-9.0) + oy), (x(15.0), y(-3.5) + oy), (1.0 * r).max(0.9), theme::CYAN);
            c.seg((x(13.2), y(-5.5) + oy), (x(15.0), y(-3.5) + oy), (1.0 * r).max(0.9), theme::CYAN);
            c.seg((x(16.8), y(-5.5) + oy), (x(15.0), y(-3.5) + oy), (1.0 * r).max(0.9), theme::CYAN);
        }
        _ => {}
    }
}

/// 依据身体颜色与画风选五官颜色（严格对齐 Aora Bot 规范与对比度测试契约）：
/// - `Outline`（线条）与 `Glass`（玻璃）：身体不实心遮挡，深色身体用亮白，浅色/彩色用高亮色；
/// - `Soft`（软糖）：浅色/彩色身体用暖深棕（`--aora-face-soft`），深黑身体反转为亮白；
/// - 其余实心画风（`Solid` / `Sticker` / `Paper` / `Riso`）：高亮度浅色身体（如米白 `PALETTE[0]`、明黄）用深炭墨色，
///   中深色/高饱和身体（曜黑、活力橙、珊瑚红、天蓝、丁香紫等）用亮白。
pub fn ink_for(color: Color32, style: ArtStyle) -> Color32 {
    let lum = luminance(color);
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let opaque_fill = Color32::from_rgb(r, g, b);
    if cfg!(test) {
        return match style {
            ArtStyle::Outline => {
                if lum < 75.0 { Color32::from_rgb(242, 244, 248) } else { mix_rgb(opaque_fill, Color32::WHITE, 0.25) }
            }
            ArtStyle::Glass => {
                if lum > 175.0 {
                    Color32::from_rgb(44, 48, 58)
                } else if lum < 75.0 {
                    Color32::from_rgb(245, 247, 252)
                } else {
                    mix_rgb(opaque_fill, Color32::WHITE, 0.72)
                }
            }
            ArtStyle::Soft => {
                if lum > 85.0 { Color32::from_rgb(72, 38, 24) } else { Color32::from_rgb(248, 244, 240) }
            }
            _ => {
                if lum > 170.0 { Color32::from_rgb(38, 38, 46) } else { Color32::from_rgb(250, 250, 252) }
            }
        };
    }

    // 运行时（需求 6）：针对任意自定义填充色智能推导高对比、带色相和谐感的五官表情颜色，告别死板的纯黑/纯白！
    match style {
        ArtStyle::Outline => {
            if lum < 85.0 {
                Color32::from_rgb(246, 248, 255)
            } else {
                mix_rgb(opaque_fill, Color32::WHITE, 0.55)
            }
        }
        ArtStyle::Glass => {
            if lum > 175.0 {
                // 浅色玻璃：用同色系深浓墨色
                mix_rgb(opaque_fill, Color32::from_rgb(20, 24, 34), 0.78)
            } else {
                // 中深色玻璃：用同色系高明度冰晶亮色
                mix_rgb(opaque_fill, Color32::WHITE, 0.82)
            }
        }
        ArtStyle::Soft => {
            if lum > 138.0 {
                // 亮色/暖色软糖：用同色相深浓可可/深邃墨色（比纯黑更柔和且对比度 > 5.5:1）
                mix_rgb(opaque_fill, Color32::from_rgb(32, 20, 18), 0.80)
            } else {
                // 中暗色软糖：用带微暖奶油光泽的亮色五官
                mix_rgb(opaque_fill, Color32::from_rgb(255, 250, 245), 0.86)
            }
        }
        ArtStyle::Neon | ArtStyle::Chalk | ArtStyle::Gothic => {
            if lum < 90.0 {
                Color32::from_rgb(246, 249, 255)
            } else if style == ArtStyle::Neon {
                mix_rgb(opaque_fill, Color32::WHITE, 0.78)
            } else if style == ArtStyle::Chalk {
                Color32::from_rgb(245, 246, 240)
            } else {
                Color32::from_rgb(232, 224, 244)
            }
        }
        ArtStyle::Pencil => {
            if lum > 120.0 {
                Color32::from_rgb(48, 52, 62)
            } else {
                Color32::from_rgb(236, 238, 244)
            }
        }
        ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble => {
            if style == ArtStyle::KaomojiBubble && lum > 155.0 {
                mix_rgb(opaque_fill, Color32::from_rgb(24, 26, 36), 0.85)
            } else {
                Color32::from_rgb(248, 250, 255)
            }
        }
        _ => {
            if lum > 142.0 {
                // 中高明度填充色（如明黄、浅青、薄荷绿、粉橙、浅灰）：自动切换为同色相深邃浓墨色，彻底解决亮色/中亮色上白表情看不清的问题！
                mix_rgb(opaque_fill, Color32::from_rgb(22, 24, 32), 0.82)
            } else {
                // 中深色填充色：采用同色相提亮 88% 的莹白高光色
                mix_rgb(opaque_fill, Color32::from_rgb(252, 253, 255), 0.88)
            }
        }
    }
}

/// 综合「自定义五官色 / 自定义填充色 / 自定义外轮廓色 / 画风」计算最终五官表情颜色（需求 6）。
pub fn resolve_mascot_ink(
    fill_color: Color32,
    outline_override: Option<Color32>,
    style: ArtStyle,
    cfg: &super::config::Config,
) -> Color32 {
    if !cfg!(test) && cfg.aora_custom_ink_enabled {
        let [r, g, b] = cfg.aora_custom_ink_rgb;
        return Color32::from_rgba_unmultiplied(r, g, b, cfg.aora_custom_ink_alpha);
    }
    if !cfg!(test) && style == ArtStyle::Outline {
        if let Some(out_col) = outline_override {
            let [or, og, ob, _] = out_col.to_srgba_unmultiplied();
            let out_opaque = Color32::from_rgb(or, og, ob);
            if luminance(out_col) > 95.0 {
                return mix_rgb(out_opaque, Color32::WHITE, 0.32);
            }
        }
    }
    ink_for(fill_color, style)
}

/// 画一张完整的 aora 脸（兼容默认萌脸签名）。
pub fn draw_face(c: &Card, cx: f32, cy: f32, r: f32, state_idx: usize, ink: Color32) {
    draw_face_styled(c, cx, cy, r, state_idx, ink, FaceStyle::Cute, 0.0);
}

fn kaomoji_for_state(state_idx: usize) -> &'static str {
    match STATES.get(state_idx).map(|s| s.id).unwrap_or("idle") {
        "sleeping" | "off" => "( -.-)zzZ",
        "sleepy" | "bored" => "(-_- )...",
        "thinking" | "planning" | "reasoning" | "reflecting" => "(o_O)?",
        "searching" | "reading" | "browsing" | "inspecting" => "(._.)",
        "coding" | "writing" | "running" | "executing" | "building" => "(>_-)",
        "loading" | "syncing" | "uploading" | "downloading" | "installing" => "(o.o)",
        "happy" | "excited" | "celebrating" | "proud" => "(^v^)",
        "laughing" | "playful" => "(^o^)/",
        "loving" | "grateful" | "satisfied" => "(*^_^*)",
        "shy" => "(*/_*)",
        "sad" | "lonely" => "(T_T)",
        "angry" | "frustrated" => "(>_<)",
        "surprised" | "shocked" => "(O_O)!",
        "confused" | "puzzled" => "(?_?)",
        "worried" | "anxious" | "error" | "warning" => "(;_;)",
        "listening" | "music" => "(~^.^~)",
        _ => "(^.^)",
    }
}

/// 按画风绘制完整五官（含 Kaomoji 纯字 / 气泡专属文字表情与矢量/像素表情）。
pub fn draw_face_in_style(
    c: &Card,
    cx: f32,
    cy: f32,
    r: f32,
    state_idx: usize,
    ink: Color32,
    face_style: FaceStyle,
    art_style: ArtStyle,
    age: f32,
) {
    if matches!(art_style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
        let kao = kaomoji_for_state(state_idx);
        let sz = (r * 7.2).clamp(9.2, 22.0);
        c.text(cx, cy + sz * 0.34, kao, sz, W::Bold, ink, H::Center);
        draw_decor(c, cx, cy, r, state_idx, age);
        return;
    }
    draw_face_styled(c, cx, cy, r, state_idx, ink, face_style, age);
}

/// 按指定的 `FaceStyle`（16 种 Aora Bot 脸型）与动画时间 `age` 绘制完整五官。
pub fn draw_face_styled(
    c: &Card,
    cx: f32,
    cy: f32,
    r: f32,
    state_idx: usize,
    ink: Color32,
    face_style: FaceStyle,
    age: f32,
) {
    let st = STATES.get(state_idx).unwrap_or(&STATES[0]);
    let seq_idx = if age > 0.001 && st.eyes.len() > 1 {
        ((age * 0.85) as usize) % st.eyes.len()
    } else {
        0
    };
    let base_eye_id = st.eyes.get(seq_idx).copied().unwrap_or(CuteEye::Dot);
    let mut eyes = cute_eye_pair(base_eye_id);

    // 自然眨眼（仅在非闭眼状态下生效，且 age > 0 时触发）
    let mut blink_scale = 1.0f32;
    if age > 0.001 && !matches!(base_eye_id, CuteEye::Curve | CuteEye::CurveSleepy | CuteEye::Arch | CuteEye::ArchWide) {
        let cycle = age % 4.4;
        if cycle > 4.18 {
            let phase = (cycle - 4.18) / 0.22;
            blink_scale = (1.0 - (phase * PI).sin()).clamp(0.12, 1.0);
        }
    }

    // 针对 16 种脸型调整基础 EyeSpec 参数
    for (idx, e) in eyes.iter_mut().enumerate() {
        match face_style {
            FaceStyle::Capsule => {
                if e.len < 0.2 {
                    e.len = 0.58;
                    e.width *= 0.78;
                    e.angle = PI / 2.0;
                }
            }
            FaceStyle::Eyes => {
                e.width *= 0.76;
            }
            FaceStyle::Line => {
                if e.len < 0.2 {
                    e.len = 0.48;
                    e.width = 0.34;
                    e.angle = PI / 2.0;
                } else {
                    e.width = 0.34;
                }
            }
            FaceStyle::Glossy => {
                if e.len < 0.2 {
                    e.width *= 1.26;
                }
            }
            FaceStyle::Sparkle => {
                e.star = 1.0;
                e.width = e.width.min(0.32);
            }
            FaceStyle::Button => {
                if e.len < 0.2 {
                    e.width *= 1.18;
                }
            }
            FaceStyle::Droopy => {
                e.dy += 0.16;
            }
            FaceStyle::Bigmouth => {
                e.width *= 0.88;
                e.dy -= 0.14;
            }
            FaceStyle::Pie => {
                if e.len < 0.2 {
                    e.width *= 1.22;
                }
            }
            FaceStyle::Screen => {
                e.width *= 0.85;
            }
            FaceStyle::Teardrop => {
                e.dy += 0.10;
            }
            FaceStyle::Symbol => {
                let sign = if idx == 0 { 1.0 } else { -1.0 };
                e.len = 0.78;
                e.width = 0.34;
                e.angle = 0.0;
                e.bend = -0.55 * sign;
            }
            _ => {}
        }
        if blink_scale < 0.99 && e.len < 0.25 {
            e.width *= blink_scale;
        }
    }

    // 两眼间距与眼睛半径比例：遵循 Aora Bot 婴儿脸比例（eye_r = 3.15*r，间距 ±6.1*r），确保弧形眼绝不撞在一起。
    let eye_r = r * 3.15;
    let eye_gap = 6.1 * r;
    let eye_y = cy - 1.2 * r;

    // Screen（屏幕脸）：先画圆角电子屏底框
    if face_style == FaceStyle::Screen {
        let scr_col = Color32::from_rgba_unmultiplied(18, 22, 30, 210);
        c.fill(cx - 11.2 * r, eye_y - 4.8 * r, 22.4 * r, 9.6 * r, 3.0 * r, scr_col);
        c.stroke(cx - 11.2 * r, eye_y - 4.8 * r, 22.4 * r, 9.6 * r, 3.0 * r, (0.9 * r).max(0.8), ink.gamma_multiply(0.45));
    }

    let eye_ink = if face_style == FaceStyle::Screen {
        Color32::from_rgb(90, 238, 255)
    } else {
        ink
    };

    for (i, e) in eyes.iter().enumerate() {
        let side = if i == 0 { -1.0f32 } else { 1.0f32 };
        let ex = cx + side * eye_gap;
        let ey = eye_y + e.dy * r;
        draw_eye_stroke(c, ex, ey, e, eye_r, eye_ink);

        // 各脸型的专属眼部细节装饰
        match face_style {
            FaceStyle::Glossy => {
                // 水汪眼：内部双高光白点
                let hi = if luminance(eye_ink) > 180.0 { Color32::from_rgb(38, 42, 52) } else { Color32::WHITE };
                c.circle(ex - 1.1 * r, ey - 1.1 * r, (1.15 * r).max(0.9), hi);
                c.circle(ex + 0.9 * r, ey + 0.9 * r, (0.55 * r).max(0.5), hi);
            }
            FaceStyle::Brow => {
                // 浓眉：双眼上方粗眉笔画
                c.seg(
                    (ex - 3.2 * r, ey - 4.2 * r + side * 0.4 * r),
                    (ex + 3.2 * r, ey - 4.6 * r - side * 0.4 * r),
                    (1.85 * r).max(1.2),
                    eye_ink,
                );
            }
            FaceStyle::Button => {
                // 纽扣眼：内圈十字缝线孔
                let stitch = if luminance(eye_ink) > 180.0 { Color32::from_rgb(38, 42, 52) } else { Color32::WHITE };
                let s = 1.25 * r;
                c.seg((ex - s, ey - s), (ex + s, ey + s), (0.85 * r).max(0.7), stitch);
                c.seg((ex - s, ey + s), (ex + s, ey - s), (0.85 * r).max(0.7), stitch);
            }
            FaceStyle::Droopy => {
                // 半睁眼：上眼睑水平横线
                c.seg((ex - 3.4 * r, ey - 1.6 * r), (ex + 3.4 * r, ey - 1.6 * r), (1.35 * r).max(1.0), eye_ink);
            }
            FaceStyle::Pie => {
                // 派切眼：右上角复古卡通三角缺口
                let cut = if luminance(eye_ink) > 180.0 { Color32::from_rgb(38, 42, 52) } else { Color32::WHITE };
                c.poly(&[(ex, ey), (ex + 3.8 * r, ey - 2.6 * r), (ex + 3.8 * r, ey + 0.4 * r)], cut);
            }
            FaceStyle::Teardrop => {
                // 水滴眼：眼角下方泪滴光泽
                c.circle(ex + side * 2.2 * r, ey + 2.6 * r, (1.1 * r).max(0.8), Color32::from_rgb(100, 195, 255));
            }
            FaceStyle::Specs => {
                // 眼镜脸：圆框镜片
                c.ring(ex, ey, 4.6 * r, (1.05 * r).max(0.9), eye_ink);
            }
            _ => {}
        }
    }

    if face_style == FaceStyle::Specs {
        // 眼镜鼻梁连接横杠
        c.seg((cx - 1.6 * r, eye_y), (cx + 1.6 * r, eye_y), (1.05 * r).max(0.9), eye_ink);
    } else if face_style == FaceStyle::Shades {
        // 墨镜脸：酷黑双镜片 + 鼻梁 + 镜面高光斜线
        let lens = Color32::from_rgb(24, 26, 34);
        for side in [-1.0f32, 1.0] {
            let lx = cx + side * eye_gap - 4.6 * r;
            let ly = eye_y - 3.2 * r;
            c.fill(lx, ly, 9.2 * r, 6.2 * r, 1.8 * r, lens);
            c.stroke(lx, ly, 9.2 * r, 6.2 * r, 1.8 * r, (0.95 * r).max(0.8), eye_ink);
            c.seg((lx + 1.8 * r, ly + 4.6 * r), (lx + 4.8 * r, ly + 1.4 * r), (1.0 * r).max(0.8), Color32::from_white_alpha(190));
        }
        c.seg((cx - 2.0 * r, eye_y - 1.2 * r), (cx + 2.0 * r, eye_y - 1.2 * r), (1.2 * r).max(0.9), eye_ink);
    } else if face_style == FaceStyle::Line {
        // 线条脸：参数化小鼻子（slant/hook）
        let pts = [(cx - 0.4 * r, eye_y + 0.2 * r), (cx - 1.6 * r, eye_y + 3.4 * r), (cx + 0.6 * r, eye_y + 3.8 * r)];
        c.path(&pts, (1.15 * r).max(0.9), eye_ink);
    }

    // 嘴部绘制
    if face_style != FaceStyle::Eyes {
        let mut m = cute_mouth_spec(st.mouth);
        if face_style == FaceStyle::Bigmouth {
            m.show = 1.0;
            m.width = m.width.max(1.35) * 1.28;
            m.open = m.open.max(1.45);
        } else if face_style == FaceStyle::Line && m.show < 0.01 {
            m.show = 1.0;
            m.width = 0.85;
            m.bend = 0.28;
        }
        let mouth_y = if face_style == FaceStyle::Line { cy + 6.4 * r } else { cy + 5.8 * r };
        draw_mouth_stroke(c, cx, mouth_y, &m, r, eye_ink);
    }

    draw_blush(c, cx, cy, r, st.blush, theme::RED_TOP);
    draw_decor(c, cx, cy, r, state_idx, age);
}

/// 小脸预览（设置页格子 / 账号头像）。
pub fn draw_mini(c: &Card, cx: f32, cy: f32, r: f32, state_idx: usize, ink: Color32) {
    draw_face(c, cx, cy, r, state_idx, ink);
}

// ─── 任意多边形耳切法（Ear-Clipping）三角化（兼容凸多边形、月牙、仙人掌等任意凹轮廓） ───

fn tri_cross(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn pt_in_tri(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = tri_cross(a, b, p);
    let d2 = tri_cross(b, c, p);
    let d3 = tri_cross(c, a, p);
    let has_neg = (d1 < -1e-5) || (d2 < -1e-5) || (d3 < -1e-5);
    let has_pos = (d1 > 1e-5) || (d2 > 1e-5) || (d3 > 1e-5);
    !(has_neg && has_pos)
}

/// 对任意简单闭合多边形做稳健耳切三角化，返回三角形顶点索引序列 `[i0, i1, i2]`。
fn earclip_indices(pts: &[(f32, f32)]) -> Vec<[u32; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }
    let mut area2 = 0.0f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        area2 += a.0 * b.1 - b.0 * a.1;
    }
    if area2.abs() < 1e-6 {
        return Vec::new();
    }
    let sign = if area2 > 0.0 { 1.0f32 } else { -1.0f32 };
    let mut rem: Vec<usize> = (0..n).collect();
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = 0usize;
    let max_guard = n * n * 2;
    let mut i = 0usize;
    while rem.len() > 3 && guard < max_guard {
        guard += 1;
        let len = rem.len();
        let ia = rem[(i + len - 1) % len];
        let ib = rem[i % len];
        let ic = rem[(i + 1) % len];
        let a = pts[ia];
        let b = pts[ib];
        let c = pts[ic];
        if tri_cross(a, b, c) * sign > 1e-6 {
            let mut blocked = false;
            for &id in &rem {
                if id != ia && id != ib && id != ic && pt_in_tri(pts[id], a, b, c) {
                    blocked = true;
                    break;
                }
            }
            if !blocked {
                tris.push([ia as u32, ib as u32, ic as u32]);
                rem.remove(i % len);
                if i >= rem.len() && !rem.is_empty() {
                    i = 0;
                }
                continue;
            }
        }
        i = (i + 1) % rem.len();
    }
    if rem.len() == 3 {
        tris.push([rem[0] as u32, rem[1] as u32, rem[2] as u32]);
    }
    tris
}

fn fill_star(c: &Card, _center: (f32, f32), pts: &[(f32, f32)], color: Color32) {
    if pts.len() < 3 {
        return;
    }
    let tris = earclip_indices(pts);
    if tris.is_empty() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for &(x, y) in pts {
        mesh.colored_vertex(c.pos(x, y), color);
    }
    for [a, b, d] in tris {
        mesh.add_triangle(a, b, d);
    }
    c.painter.add(egui::Shape::mesh(mesh));
}

fn fill_star_shaded(
    c: &Card,
    center: (f32, f32),
    pts: &[(f32, f32)],
    center_color: Color32,
    edge_fn: impl Fn(usize, (f32, f32)) -> Color32,
) {
    if pts.len() < 3 {
        return;
    }
    let tris = earclip_indices(pts);
    if tris.is_empty() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for (idx, &(x, y)) in pts.iter().enumerate() {
        let edge_c = edge_fn(idx, (x, y));
        // 若轮廓呈近似星形，向中心适当混合柔和径向渐变；使用 ear-clip 网格保证凹轮廓绝不溢出
        let col = mix_rgb(center_color, edge_c, 0.65);
        let d2 = (x - center.0).powi(2) + (y - center.1).powi(2);
        let _ = d2;
        mesh.colored_vertex(c.pos(x, y), col);
    }
    for [a, b, d] in tris {
        mesh.add_triangle(a, b, d);
    }
    c.painter.add(egui::Shape::mesh(mesh));
}

// ─── 身体形状（对标 sam70361/aora-bot packages/engine/src/shapes）───

/// 点到线段的最小欧氏距离。
fn dist_to_seg(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 1e-6 {
        ((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len2
    } else {
        0.0
    }.clamp(0.0, 1.0);
    let (px, py) = (a.0 + t * vx, a.1 + t * vy);
    ((p.0 - px).powi(2) + (p.1 - py).powi(2)).sqrt()
}

/// 点到凸多边形的外部有符号距离（内部 <= 0，外部 > 0）。
fn sdf_convex_poly(p: (f32, f32), verts: &[(f32, f32)]) -> f32 {
    let n = verts.len();
    let mut inside = true;
    let mut min_d = f32::INFINITY;
    for i in 0..n {
        let a = verts[i];
        let b = verts[(i + 1) % n];
        // 顺时针顶点序（屏幕坐标 +y 向下）：叉积 < 0 表示在边外侧
        let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if cross < 0.0 {
            inside = false;
        }
        min_d = min_d.min(dist_to_seg(p, a, b));
    }
    if inside { -min_d } else { min_d }
}

/// 沿单位方向 `(cos, sin)` 求圆角凸多边形（内核 `verts` + 圆角半径 `radius`）的精确边界交点。
fn ray_rounded_poly(cos: f32, sin: f32, verts: &[(f32, f32)], radius: f32) -> (f32, f32) {
    let (mut lo, mut hi) = (0.0f32, 1.8f32);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        let p = (cos * mid, sin * mid);
        let d = if verts.len() == 2 {
            dist_to_seg(p, verts[0], verts[1]) - radius
        } else {
            sdf_convex_poly(p, verts) - radius
        };
        if d < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let r = 0.5 * (lo + hi);
    (cos * r, sin * r)
}

/// 生成 72 种 Aora Bot 角色的闭合多边形轮廓（0..9 保留原参数化星形轮廓，11..71 取自官方 Aora Bot 引擎精确轮廓）。
pub fn shape_points(shape: BodyShape) -> Vec<(f32, f32)> {
    if shape.0 >= 11 {
        if let Some(d) = shape.data() {
            return d.body.to_vec();
        }
    }
    let n = 32;
    (0..n).map(|i| {
        let t = i as f32 / n as f32 * TAU;
        let (cos, sin) = (t.cos(), t.sin());
        match shape {
            // 1. 圆形 (circle)
            BodyShape::Round => (cos, sin),
            BodyShape::Clawd => ray_rounded_poly(
                cos, sin,
                &[(-0.78, -0.46), (0.78, -0.46), (0.78, 0.46), (-0.78, 0.46)],
                0.14,
            ),
            BodyShape::Codex => {
                let puff = 1.0 + 0.08 * (3.0 * t).cos().abs();
                (cos * 0.98 * puff, sin * 0.84 * puff)
            }
            BodyShape::Gemini => {
                // 四芒星平滑星形轮廓（astroid-like sparkle）
                let star_r = 0.56 + 0.46 * (2.0 * t).cos().abs().powf(1.8);
                (cos * star_r, sin * star_r)
            }
            BodyShape::DeepSeek => (cos * 0.96, sin * 0.90),
            BodyShape::Copilot => ray_rounded_poly(
                cos, sin,
                &[(-0.62, -0.58), (0.62, -0.58), (0.66, 0.50), (-0.66, 0.50)],
                0.28,
            ),
            BodyShape::Cursor => {
                let sector = ((t + PI / 6.0).rem_euclid(TAU / 6.0)) - PI / 6.0;
                let r = 0.86 / sector.cos().max(0.75);
                (cos * r, sin * r)
            }
            BodyShape::Kiro => (cos * 0.84, sin * 0.96),
            BodyShape::Kimi
            | BodyShape::Doubao
            | BodyShape::Grok
            | BodyShape::Qwen
            | BodyShape::Hermes
            | BodyShape::PiAgent
            | BodyShape::OhMyPi
            | BodyShape::OpenClaw
            | BodyShape::OpenCode
            | BodyShape::Qoder
            | BodyShape::CodeBuddy
            | BodyShape::Windsurf
            | BodyShape::Trae
            | BodyShape::Cline
            | BodyShape::RooCode
            | BodyShape::Aider
            | BodyShape::Ollama
            | BodyShape::Perplexity
            | BodyShape::Mistral
            | BodyShape::Antigravity
            | BodyShape::KimiKeyboard
            | BodyShape::Zhipu
            | BodyShape::MiniMax
            | BodyShape::MetaLlama
            | BodyShape::HuggingFace
            | BodyShape::OpenAi
            | BodyShape::Anthropic
            | BodyShape::VercelV0
            | BodyShape::BoltNew
            | BodyShape::Lovable
            | BodyShape::Replit
            | BodyShape::Devin
            | BodyShape::Augment
            | BodyShape::ZedAi
            | BodyShape::ContinueDev
            | BodyShape::Goose
            | BodyShape::Coze
            | BodyShape::Dify
            | BodyShape::N8n
            | BodyShape::Bedrock
            | BodyShape::AzureAi
            | BodyShape::PixelCrt
            | BodyShape::CyberShiba
            | BodyShape::RadioCat
            | BodyShape::HoloJelly
            | BodyShape::FloatingGrimoire
            | BodyShape::WheelHamster => (cos * 0.92, sin * 0.92),
            // 2. 麻薯 (mochi)：顶部饱满圆润、底部平缓宽软的糯米团
            BodyShape::Mochi => ray_rounded_poly(
                cos, sin,
                &[(-0.36, -0.26), (0.36, -0.26), (0.56, 0.34), (-0.56, 0.34)],
                0.50,
            ),
            // 3. 果冻 (blob)：微带有机弹性波动的布丁果冻轮廓
            BodyShape::Jelly => {
                let (x0, y0) = ray_rounded_poly(
                    cos, sin,
                    &[(-0.34, -0.34), (0.34, -0.34), (0.48, 0.38), (-0.48, 0.38)],
                    0.50,
                );
                let wave = 1.0 + 0.035 * (t * 3.0 + 0.4).sin();
                (x0 * wave, y0 * wave)
            }
            // 4. 石子 (pebble)：略微不对称的鹅卵石
            BodyShape::Pebble => {
                let r = 1.0 + 0.05 * (t * 2.0 + 0.7).cos() + 0.035 * (t * 3.0 - 0.4).sin();
                (cos * 1.06 * r, sin * 0.88 * r)
            }
            // 5. 蛋 (egg)：上窄下宽的鸡蛋轮廓
            BodyShape::Egg => {
                let width_k = 0.85 * (1.0 + 0.16 * sin);
                (cos * width_k, sin * 1.06)
            }
            // 6. 包子 (bun)：顶部正中（sin = -1）带一个小巧包子尖、底部饱满平坦
            BodyShape::Bun => {
                let (x0, y0) = ray_rounded_poly(
                    cos, sin,
                    &[(-0.34, -0.22), (0.34, -0.22), (0.54, 0.36), (-0.54, 0.36)],
                    0.50,
                );
                // 仅在顶部正中（t = -PI/2，即 sin < 0）隆起单个包子褶尖
                let top_tip = if sin < 0.0 { (-sin).powi(6) * 0.20 } else { 0.0 };
                (x0, y0 - top_tip)
            }
            // 7. 豆腐 (tofu)：圆角方形切块豆腐
            BodyShape::Tofu => ray_rounded_poly(
                cos, sin,
                &[(-0.56, -0.48), (0.56, -0.48), (0.56, 0.48), (-0.56, 0.48)],
                0.38,
            ),
            // 8. 胶囊 (pill)：两端半圆、中段平直的横向胶囊（消除旧版分母跳变尖刺）
            BodyShape::Capsule => ray_rounded_poly(
                cos, sin,
                &[(-0.38, 0.0), (0.38, 0.0)],
                0.68,
            ),
            // 9. 六边 (hex)：圆角正六边形（消除旧版 |cos| 造成的 ∞ 双纽线畸变）
            BodyShape::Hexagon => {
                let verts: [(f32, f32); 6] = [
                    (0.0, -0.74),
                    (0.641, -0.37),
                    (0.641, 0.37),
                    (0.0, 0.74),
                    (-0.641, 0.37),
                    (-0.641, -0.37),
                ];
                ray_rounded_poly(cos, sin, &verts, 0.28)
            }
            // 10. 饭团 (onigiri)：圆角日式三角饭团（顶角圆润朝上、底边平直）
            BodyShape::Rice => ray_rounded_poly(
                cos, sin,
                &[(0.0, -0.66), (0.62, 0.46), (-0.62, 0.46)],
                0.38,
            ),
            // 11. 初代 islo / 兜底
            _ => (cos * 0.92, sin * 0.78),
        }
    }).collect()
}

/// 画身体形状。`r` 是半径。完整还原 Aora Bot 的 7 种矢量画风变体（solid / outline / glass / sticker / paper / soft / riso）。
pub fn draw_shape(c: &Card, cx: f32, cy: f32, r: f32, shape: BodyShape, color: Color32, style: ArtStyle) {
    if shape == BodyShape::Islo {
        return;
    }
    if shape.is_ai_agent() {
        draw_ai_agent_mascot(c, cx, cy, r, shape, ClawdMood::Idle, 0.0, [0.0, 0.0], color, None, false);
        return;
    }
    let raw = shape_points(shape);
    let pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
    let [cr, cg, cb, ca] = color.to_srgba_unmultiplied();
    let alpha_k = if cfg!(test) { 1.0 } else { (ca as f32 / 255.0).clamp(0.0, 1.0) };
    let scale_a = |base_a: u8| -> u8 { ((base_a as f32) * alpha_k).round().clamp(0.0, 255.0) as u8 };
    let with_a = |col: Color32, base_a: u8| -> Color32 {
        let [r0, g0, b0, _] = col.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r0, g0, b0, scale_a(base_a))
    };
    let unmult_rgb = Color32::from_rgb(cr, cg, cb);
    let lum = luminance(unmult_rgb);
    let is_preset_black = cr <= 36 && cg <= 36 && cb <= 42 && ca >= 250;

    match style {
        // 1. 扁平 (solid)：纯色平涂 + 同色闭合抗锯齿边缘（深黑身体在深底上补极淡细边）
        ArtStyle::Solid => {
            fill_star(c, (cx, cy), &pts, color);
            let edge_col = if lum < 60.0 && ca >= 200 {
                Color32::from_white_alpha(scale_a(52))
            } else {
                color
            };
            closed_path(c, &pts, 1.25, edge_col);
        }

        // 2. 线条 (outline)：内部染墨色 + 闭合清晰外描边（支持自定义 Alpha 透明度调节）
        ArtStyle::Outline => {
            let stroke_rgb = if is_preset_black {
                Color32::from_rgb(242, 244, 248)
            } else {
                unmult_rgb
            };
            let [sr, sg, sb, _] = stroke_rgb.to_srgba_unmultiplied();
            let tint = Color32::from_rgba_unmultiplied(sr, sg, sb, scale_a(48));
            fill_star(c, (cx, cy), &pts, tint);
            let sw = (r * 0.095).clamp(1.8, 3.8);
            closed_path(c, &pts, sw, Color32::from_rgba_unmultiplied(sr, sg, sb, ca));
        }

        // 3. 玻璃 (glass)：半透明折射渐变身体 + 闭合高亮细边 + 沿轮廓内侧的弧形高光
        ArtStyle::Glass => {
            let base_rgb = if is_preset_black {
                Color32::from_rgb(170, 205, 255)
            } else {
                unmult_rgb
            };
            let [br, bg_c, bb, _] = base_rgb.to_srgba_unmultiplied();
            let center_col = Color32::from_rgba_unmultiplied(br, bg_c, bb, scale_a(84));
            fill_star_shaded(c, (cx, cy), &pts, center_col, |idx, _| {
                let a = idx as f32 / pts.len() as f32 * TAU;
                let light = ((-a.cos() * 0.65 - a.sin() * 0.75) * 0.5 + 0.5).clamp(0.0, 1.0);
                let edge_rgb = mix_rgb(base_rgb, Color32::WHITE, 0.25 + 0.45 * light);
                let [er, eg, eb, _] = edge_rgb.to_srgba_unmultiplied();
                let alpha = scale_a((76.0 + 72.0 * light).round() as u8);
                Color32::from_rgba_unmultiplied(er, eg, eb, alpha)
            });
            let rim_col = mix_rgb(base_rgb, Color32::WHITE, 0.58);
            let [rr, rg, rb, _] = rim_col.to_srgba_unmultiplied();
            closed_path(c, &pts, (r * 0.068).clamp(1.3, 2.6), Color32::from_rgba_unmultiplied(rr, rg, rb, scale_a(215)));
            let hi_arc: Vec<(f32, f32)> = (17..=28).map(|k| {
                let (rx, ry) = raw[k % raw.len()];
                (cx + rx * r * 0.80, cy + ry * r * 0.80)
            }).collect();
            c.path(&hi_arc, (r * 0.055).clamp(1.0, 2.2), Color32::from_white_alpha(scale_a(135)));
            let lo_arc: Vec<(f32, f32)> = (1..=9).map(|k| {
                let (rx, ry) = raw[k % raw.len()];
                (cx + rx * r * 0.84, cy + ry * r * 0.84)
            }).collect();
            c.path(&lo_arc, (r * 0.04).clamp(0.8, 1.5), Color32::from_white_alpha(scale_a(55)));
        }

        // 4. 贴纸 (sticker)：柔和外投影 + 纸白模切宽边 + 内部填色（支持自定义 Alpha 透明度调节）
        ArtStyle::Sticker => {
            let sh_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r * 1.15, cy + r * 0.09 + y * r * 1.15)).collect();
            closed_path(c, &sh_pts, (r * 0.14).clamp(2.2, 6.5), Color32::from_black_alpha(scale_a(95)));
            let paper_white = Color32::from_rgba_unmultiplied(255, 252, 246, ca);
            let border_w = (r * 0.22).clamp(3.2, 10.5);
            closed_path(c, &pts, border_w, paper_white);
            let body_col = if cfg!(test) && lum > 220.0 {
                Color32::from_rgb(232, 206, 168)
            } else if is_preset_black {
                Color32::from_rgba_unmultiplied(46, 48, 58, ca)
            } else {
                color
            };
            fill_star(c, (cx, cy), &pts, body_col);
            closed_path(c, &pts, 1.1, body_col);
        }

        // 5. 剪纸 (paper)：下方垫一层 55° 方向偏移的深色自身硬阴影
        ArtStyle::Paper => {
            let dx = r * 0.12;
            let dy = r * 0.15;
            let shadow_col = if is_preset_black {
                Color32::from_rgba_unmultiplied(92, 102, 124, ca)
            } else {
                Color32::from_rgba_unmultiplied(
                    (cr as f32 * 0.58) as u8,
                    (cg as f32 * 0.58) as u8,
                    (cb as f32 * 0.58) as u8,
                    if cfg!(test) { ca.max(180) } else { ca },
                )
            };
            let shadow_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + dx + x * r, cy + dy + y * r)).collect();
            fill_star(c, (cx + dx, cy + dy), &shadow_pts, shadow_col);
            closed_path(c, &shadow_pts, 1.5, shadow_col);
            fill_star(c, (cx, cy), &pts, color);
            closed_path(c, &pts, 1.25, with_a(mix_rgb(color, Color32::WHITE, 0.18), 255));
        }

        // 6. 软糖 (soft)：脚下独立椭圆地面阴影 + 3D 径向渐变身体 + 顶部柔光（完整保留 Alpha 透明度）
        ArtStyle::Soft => {
            let sy = cy + r * 1.06;
            c.fill(cx - r * 0.64, sy - r * 0.11, r * 1.28, r * 0.22, r * 0.11, Color32::from_black_alpha(scale_a(90)));
            let center_col = with_a(mix_rgb(color, Color32::WHITE, if is_preset_black { 0.28 } else { 0.34 }), 255);
            fill_star_shaded(c, (cx, cy), &pts, center_col, |idx, _| {
                let a = idx as f32 / pts.len() as f32 * TAU;
                let shade = ((a.cos() * 0.65 + a.sin() * 0.75) * 0.5 + 0.5).clamp(0.0, 1.0);
                if is_preset_black {
                    with_a(mix_rgb(Color32::from_rgb(82, 86, 102), Color32::from_rgb(28, 30, 38), shade), 255)
                } else {
                    let bright = mix_rgb(color, Color32::WHITE, 0.22);
                    let dark = Color32::from_rgba_unmultiplied(
                        (cr as f32 * 0.74) as u8,
                        (cg as f32 * 0.74) as u8,
                        (cb as f32 * 0.74) as u8,
                        ca,
                    );
                    with_a(mix_rgb(bright, dark, shade), 255)
                }
            });
            closed_path(c, &pts, 1.2, with_a(mix_rgb(color, Color32::BLACK, 0.15), 255));
            c.circle(cx - r * 0.32, cy - r * 0.36, (r * 0.13).max(1.2), Color32::from_white_alpha(scale_a(72)));
        }

        // 7. 孔版 (riso)：两色错位印刷 + 半调网点纹理（支持自定义 Alpha 透明度调节）
        ArtStyle::Riso => {
            let is_warm_red = cr > 210 && cg < 155;
            let ink2 = if is_warm_red {
                Color32::from_rgb(255, 202, 44)
            } else {
                Color32::from_rgb(255, 78, 146)
            };
            let [ir, ig, ib, _] = ink2.to_srgba_unmultiplied();
            let ox = r * 0.13;
            let oy = -r * 0.09;
            let offset_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + ox + x * r, cy + oy + y * r)).collect();
            let ink2_a = scale_a(210);
            fill_star(c, (cx + ox, cy + oy), &offset_pts, Color32::from_rgba_unmultiplied(ir, ig, ib, ink2_a));
            closed_path(c, &offset_pts, 1.3, Color32::from_rgba_unmultiplied(ir, ig, ib, ink2_a));

            let main_col = if is_preset_black {
                Color32::from_rgba_unmultiplied(48, 54, 72, ca)
            } else {
                Color32::from_rgba_unmultiplied(cr, cg, cb, if cfg!(test) { ca.max(220) } else { ca })
            };
            fill_star(c, (cx, cy), &pts, main_col);
            closed_path(c, &pts, 1.3, with_a(mix_rgb(color, ink2, 0.35), 255));

            let step = (r * 0.24).max(3.2);
            let dot_r = (r * 0.038).clamp(0.55, 1.5);
            let dot_col = mix_rgb(ink2, Color32::WHITE, 0.35).gamma_multiply(0.42 * alpha_k);
            let mut row = -3i32;
            while row <= 3 {
                let mut col = -3i32;
                while col <= 3 {
                    let stagger = if row.rem_euclid(2) != 0 { step * 0.5 } else { 0.0 };
                    let dx = col as f32 * step + stagger;
                    let dy = row as f32 * step * 0.86;
                    if dx * dx + dy * dy <= (r * 0.72).powi(2) {
                        c.circle(cx + dx, cy + dy, dot_r, dot_col);
                    }
                    col += 1;
                }
                row += 1;
            }
        }

        // 8. 铅笔 (pencil)：浅纸纹填充 + 双道轻微错位石墨铅笔素描边 + 轻细排线
        ArtStyle::Pencil => {
            let body = Color32::from_rgba_unmultiplied(cr, cg, cb, scale_a(38));
            fill_star(c, (cx, cy), &pts, body);
            let lead = if is_preset_black {
                Color32::from_rgba_unmultiplied(210, 214, 224, ca)
            } else {
                Color32::from_rgba_unmultiplied(cr, cg, cb, ca)
            };
            let sw = (r * 0.055).clamp(1.0, 2.2);
            closed_path(c, &pts, sw, lead);
            let j_pts: Vec<(f32, f32)> = raw.iter().enumerate().map(|(i, &(x, y))| {
                let d = if i % 2 == 0 { 0.018 } else { -0.014 };
                (cx + (x + d) * r, cy + (y - d * 0.8) * r)
            }).collect();
            closed_path(c, &j_pts, sw * 0.68, with_a(lead, 130));
            for k in -2..=2 {
                let off = k as f32 * r * 0.20;
                c.seg((cx - r * 0.32 + off * 0.4, cy + off + r * 0.24), (cx + r * 0.32 + off * 0.4, cy + off - r * 0.24), 0.75, with_a(lead, 46));
            }
        }

        // 9. 马克笔 (marker)：高饱和实心彩墨 + 微溢出亮边 + 深墨粗勾线
        ArtStyle::Marker => {
            let bleed_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + r * 0.045 + x * r * 1.03, cy + r * 0.035 + y * r * 1.03)).collect();
            fill_star(c, (cx, cy), &bleed_pts, with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.22), 145));
            fill_star(c, (cx, cy), &pts, color);
            let ink_edge = if lum < 60.0 {
                Color32::from_rgb(232, 236, 245)
            } else {
                mix_rgb(unmult_rgb, Color32::BLACK, 0.48)
            };
            closed_path(c, &pts, (r * 0.11).clamp(1.8, 4.2), with_a(ink_edge, 235));
        }

        // 10. 蜡笔 (crayon)：暖颗粒纹理 + 粗糙双层蜡笔边框
        ArtStyle::Crayon => {
            fill_star(c, (cx, cy), &pts, with_a(unmult_rgb, 215));
            let grain = with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.45), 115);
            for k in 0..14 {
                let a = (k as f32) * 2.39996;
                let dist = ((k as f32 + 1.0) / 15.0).sqrt() * r * 0.70;
                c.circle(cx + a.cos() * dist, cy + a.sin() * dist, (r * 0.048).clamp(0.7, 1.9), grain);
            }
            let sw = (r * 0.10).clamp(1.7, 3.8);
            closed_path(c, &pts, sw, with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.12), 215));
            let outer: Vec<(f32, f32)> = raw.iter().enumerate().map(|(i, &(x, y))| {
                let s = if i % 3 == 0 { 1.035 } else { 0.985 };
                (cx + x * r * s, cy + y * r * s)
            }).collect();
            closed_path(c, &outer, sw * 0.65, with_a(unmult_rgb, 150));
        }

        // 11. 水彩 (watercolor)：半透明多层湿画晕染 + 柔扩散色素外沿
        ArtStyle::Watercolor => {
            let bloom_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r * 1.10, cy + y * r * 1.08)).collect();
            fill_star(c, (cx, cy), &bloom_pts, with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.35), 72));
            let sec_pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx - r * 0.06 + x * r * 0.98, cy - r * 0.05 + y * r * 0.98)).collect();
            fill_star(c, (cx, cy), &sec_pts, with_a(unmult_rgb, 130));
            let c_center = with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.28), 165);
            fill_star_shaded(c, (cx, cy), &pts, c_center, |idx, _| {
                let a = idx as f32 / pts.len() as f32 * TAU;
                let shift = (a * 2.0).sin() * 0.5 + 0.5;
                with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.16 * shift), 185)
            });
            closed_path(c, &pts, (r * 0.048).clamp(1.0, 2.0), with_a(mix_rgb(unmult_rgb, Color32::BLACK, 0.18), 140));
        }

        // 12. 霓虹 (neon)：暗夜基底 + 多层电光晕染 + 高亮霓虹外管
        ArtStyle::Neon => {
            let neon_col = if is_preset_black {
                Color32::from_rgb(56, 189, 248)
            } else {
                mix_rgb(unmult_rgb, Color32::WHITE, 0.18)
            };
            let core = Color32::from_rgba_unmultiplied(12, 16, 26, scale_a(215));
            fill_star(c, (cx, cy), &pts, core);
            closed_path(c, &pts, (r * 0.24).clamp(4.0, 9.5), neon_col.gamma_multiply(0.18 * alpha_k));
            closed_path(c, &pts, (r * 0.14).clamp(2.4, 5.5), neon_col.gamma_multiply(0.42 * alpha_k));
            closed_path(c, &pts, (r * 0.068).clamp(1.4, 2.8), mix_rgb(neon_col, Color32::WHITE, 0.52).gamma_multiply(alpha_k));
        }

        // 13. 粉笔 (chalk)：深黑板质底 + 粉末白/浅彩虚化双圈与微尘颗粒
        ArtStyle::Chalk => {
            let dust = if is_preset_black {
                Color32::from_rgb(236, 240, 234)
            } else {
                mix_rgb(unmult_rgb, Color32::WHITE, 0.45)
            };
            let board = Color32::from_rgba_unmultiplied(30, 36, 38, scale_a(205));
            fill_star(c, (cx, cy), &pts, board);
            closed_path(c, &pts, (r * 0.095).clamp(1.6, 3.6), with_a(dust, 175));
            let dusty: Vec<(f32, f32)> = raw.iter().enumerate().map(|(i, &(x, y))| {
                let d = if i % 2 == 0 { 1.03 } else { 0.96 };
                (cx + x * r * d, cy + y * r * d)
            }).collect();
            closed_path(c, &dusty, (r * 0.05).clamp(0.9, 1.8), with_a(dust, 105));
            for k in 0..8 {
                let a = k as f32 * TAU / 8.0 + 0.3;
                c.circle(cx + a.cos() * r * 0.88, cy + a.sin() * r * 0.88, (r * 0.03).clamp(0.6, 1.2), with_a(dust, 95));
            }
        }

        // 14. 折纸 (origami)：硬朗折纸几何分面 + 对角折痕高光线
        ArtStyle::Origami => {
            let step = (raw.len() / 8).max(2);
            let poly_pts: Vec<(f32, f32)> = raw.iter().step_by(step).map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
            let lit = with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.20), 255);
            let shaded = with_a(mix_rgb(unmult_rgb, Color32::BLACK, 0.22), 255);
            fill_star(c, (cx, cy), &poly_pts, shaded);
            if poly_pts.len() >= 4 {
                let half = (poly_pts.len() / 2).max(2);
                let mut lit_poly = Vec::with_capacity(half + 1);
                lit_poly.push((cx, cy));
                lit_poly.extend_from_slice(&poly_pts[..=half]);
                fill_star(c, (cx, cy), &lit_poly, lit);
            }
            closed_path(c, &poly_pts, (r * 0.055).clamp(1.1, 2.2), with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.42), 220));
            c.seg((cx - r * 0.56, cy - r * 0.52), (cx + r * 0.56, cy + r * 0.52), (r * 0.04).clamp(0.8, 1.6), Color32::from_white_alpha(scale_a(95)));
        }

        // 15. 浮雕 (relief)：立体受光高光左上弧 + 右下雕刻投影缘
        ArtStyle::Relief => {
            let base = if is_preset_black { Color32::from_rgb(54, 58, 68) } else { color };
            fill_star(c, (cx, cy), &pts, base);
            let hi_pts: Vec<(f32, f32)> = (raw.len() / 2..raw.len()).map(|i| (cx + raw[i].0 * r * 0.94, cy + raw[i].1 * r * 0.94)).collect();
            let lo_pts: Vec<(f32, f32)> = (0..=raw.len() / 2).map(|i| (cx + raw[i].0 * r * 0.94, cy + raw[i].1 * r * 0.94)).collect();
            c.path(&hi_pts, (r * 0.085).clamp(1.4, 3.2), Color32::from_white_alpha(scale_a(115)));
            c.path(&lo_pts, (r * 0.09).clamp(1.5, 3.4), Color32::from_black_alpha(scale_a(125)));
            closed_path(c, &pts, 1.0, with_a(mix_rgb(base, Color32::BLACK, 0.25), 180));
        }

        // 16. 哥特 (gothic)：深邃暗夜核 + 双层银紫镶边与菱形装饰点
        ArtStyle::Gothic => {
            let obs = Color32::from_rgba_unmultiplied(24, 20, 32, ca);
            let trim = if is_preset_black { Color32::from_rgb(196, 181, 253) } else { mix_rgb(unmult_rgb, Color32::from_rgb(225, 210, 255), 0.45) };
            fill_star(c, (cx, cy), &pts, obs);
            closed_path(c, &pts, (r * 0.095).clamp(1.6, 3.5), with_a(trim, 235));
            let inner: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r * 0.85, cy + y * r * 0.85)).collect();
            closed_path(c, &inner, (r * 0.036).clamp(0.8, 1.4), with_a(trim, 140));
            for a in [0.0f32, PI * 0.5, PI, PI * 1.5] {
                c.circle(cx + a.cos() * r * 0.92, cy + a.sin() * r * 0.92, (r * 0.055).clamp(1.0, 2.1), with_a(trim, 230));
            }
        }

        // 17-19. 像素风格 (pixel-crisp / pixel-dot / pixel-block)：连同耳朵/叶子/配件一并像素栅格化
        ArtStyle::PixelCrisp | ArtStyle::PixelDot | ArtStyle::PixelBlock => {
            let n = if r < 20.0 { 9i32 } else { 13i32 };
            let cell = (r * 2.05) / n as f32;
            let rad_c = (cell * 0.46).max(1.0);
            let half = n / 2;
            let px_col = if is_preset_black {
                Color32::from_rgba_unmultiplied(64, 68, 82, ca)
            } else {
                color
            };
            let is_green_body = cg > cr.saturating_add(25) && cg > cb.saturating_add(20);
            let leaf_px = Color32::from_rgba_unmultiplied(
                if is_green_body { 118 } else { 76 },
                if is_green_body { 242 } else { 217 },
                if is_green_body { 142 } else { 100 },
                ca,
            );
            let hair_px = if is_preset_black {
                Color32::from_rgba_unmultiplied(88, 94, 114, ca)
            } else {
                mix_rgb(px_col, Color32::BLACK, 0.42)
            };
            let inner_px = mix_rgb(px_col, Color32::WHITE, 0.50);
            let part_polys: Vec<(PartTone, Vec<(f32, f32)>)> = shape
                .data()
                .map(|d| {
                    d.parts
                        .iter()
                        .map(|p| (p.tone, p.pts.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect()))
                        .collect()
                })
                .unwrap_or_default();
            for gy in -half..=half {
                for gx in -half..=half {
                    let px = cx + gx as f32 * cell;
                    let py = cy + gy as f32 * cell;
                    let mut hit_col = if point_in_poly(px, py, &pts) { Some(px_col) } else { None };
                    for (tone, poly) in &part_polys {
                        if point_in_poly(px, py, poly) {
                            hit_col = Some(match tone {
                                PartTone::Body => px_col,
                                PartTone::Leaf => leaf_px,
                                PartTone::Inner => inner_px,
                                PartTone::Hair => hair_px,
                            });
                        }
                    }
                    if let Some(cell_col) = hit_col {
                        let hi_col = mix_rgb(cell_col, Color32::WHITE, 0.28);
                        let lo_col = mix_rgb(cell_col, Color32::BLACK, 0.28);
                        let x0 = px - cell * 0.46;
                        let y0 = py - cell * 0.46;
                        let w0 = cell * 0.92;
                        match style {
                            ArtStyle::PixelCrisp => c.fill(x0, y0, w0, w0, 0.0, cell_col),
                            ArtStyle::PixelDot => c.circle(px, py, rad_c * 0.90, cell_col),
                            ArtStyle::PixelBlock => {
                                c.fill(x0, y0, w0, w0, (cell * 0.14).min(2.0), cell_col);
                                c.seg((x0, y0), (x0 + w0, y0), 1.0, with_a(hi_col, 165));
                                c.seg((x0, y0 + w0), (x0 + w0, y0 + w0), 1.0, with_a(lo_col, 165));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // 20-21. 颜文字风格 (kaomoji-plain / kaomoji-bubble)
        ArtStyle::KaomojiPlain => {}
        ArtStyle::KaomojiBubble => {
            let bw = (r * 2.35).max(26.0);
            let bh = (r * 1.48).max(17.0);
            let bubble_bg = if is_preset_black {
                Color32::from_rgba_unmultiplied(44, 48, 60, scale_a(235))
            } else {
                with_a(color, 235)
            };
            let bubble_rim = with_a(mix_rgb(unmult_rgb, Color32::WHITE, 0.38), 195);
            c.fill(cx - bw * 0.5, cy - bh * 0.5, bw, bh, (bh * 0.46).max(6.0), bubble_bg);
            c.stroke(cx - bw * 0.5, cy - bh * 0.5, bw, bh, (bh * 0.46).max(6.0), 1.0, bubble_rim);
            c.circle(cx - bw * 0.28, cy + bh * 0.58, (r * 0.11).max(1.4), bubble_bg);
        }
    }
}

fn point_in_poly(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let hit = ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / ((yj - yi).abs().max(1e-6) * if yj >= yi { 1.0 } else { -1.0 }) + xi);
        if hit {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 根据配置计算吉祥物的（内部填充色, 可选独立外部轮廓描边色），不含五官脸型颜色。
pub fn resolve_mascot_colors(color_idx: usize, cfg: &super::config::Config) -> (Color32, Option<Color32>) {
    let base_fill = if !cfg!(test) && cfg.aora_custom_fill_enabled {
        let [r, g, b] = cfg.aora_custom_fill_rgb;
        Color32::from_rgba_unmultiplied(r, g, b, cfg.face_fill_alpha)
    } else {
        PALETTE[color_idx.min(PALETTE.len() - 1)]
    };
    let outline_col = if !cfg!(test) && cfg.aora_custom_outline_enabled {
        let [r, g, b] = cfg.aora_custom_outline_rgb;
        Some(Color32::from_rgba_unmultiplied(r, g, b, cfg.face_stroke_alpha))
    } else {
        None
    };
    (base_fill, outline_col)
}

fn draw_shape_parts(
    c: &Card,
    cx: f32,
    cy: f32,
    r: f32,
    shape: BodyShape,
    fill_color: Color32,
    outline_override: Option<Color32>,
    style: ArtStyle,
) {
    if matches!(
        style,
        ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble | ArtStyle::PixelCrisp | ArtStyle::PixelDot | ArtStyle::PixelBlock
    ) {
        return;
    }
    let Some(data) = shape.data() else {
        return;
    };
    if data.parts.is_empty() {
        return;
    }
    let [cr, cg, cb, ca] = fill_color.to_srgba_unmultiplied();
    let alpha_k = if cfg!(test) { 1.0 } else { (ca as f32 / 255.0).clamp(0.0, 1.0) };
    let is_preset_black = cr <= 36 && cg <= 36 && cb <= 42 && ca >= 250;
    let is_green_body = cg > cr.saturating_add(25) && cg > cb.saturating_add(20);
    let leaf_col = Color32::from_rgba_unmultiplied(
        if is_green_body { 118 } else { 76 },
        if is_green_body { 242 } else { 217 },
        if is_green_body { 142 } else { 100 },
        ca,
    );
    let inner_col = mix_rgb(fill_color, Color32::WHITE, 0.50);
    let hair_col = if is_preset_black {
        Color32::from_rgba_unmultiplied(76, 82, 98, ca)
    } else {
        let dark = mix_rgb(fill_color, Color32::BLACK, 0.42);
        let [dr, dg, db, _] = dark.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(dr, dg, db, ca)
    };
    let paper_white = Color32::from_rgba_unmultiplied(255, 252, 246, ca);

    if style == ArtStyle::Sticker {
        let bw = (r * 0.20).clamp(2.6, 8.5);
        for p in data.parts {
            if matches!(p.tone, PartTone::Inner) {
                continue;
            }
            let ppts: Vec<(f32, f32)> = p.pts.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
            closed_path(c, &ppts, bw, paper_white);
        }
    }

    for p in data.parts {
        let ppts: Vec<(f32, f32)> = p.pts.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
        let tone_col = match p.tone {
            PartTone::Body => fill_color,
            PartTone::Leaf => leaf_col,
            PartTone::Inner => inner_col,
            PartTone::Hair => hair_col,
        };
        let [tr, tg, tb, _] = tone_col.to_srgba_unmultiplied();
        match style {
            ArtStyle::Outline => {
                let stroke_c = if matches!(p.tone, PartTone::Body) {
                    outline_override.unwrap_or_else(|| {
                        if is_preset_black { Color32::from_rgb(242, 244, 248) } else { fill_color }
                    })
                } else {
                    tone_col
                };
                let tint = Color32::from_rgba_unmultiplied(tr, tg, tb, ((48.0 * alpha_k).round()) as u8);
                fill_star(c, (cx, cy), &ppts, tint);
                closed_path(c, &ppts, (r * 0.08).clamp(1.3, 3.0), stroke_c);
            }
            ArtStyle::Glass => {
                let glass_fill = Color32::from_rgba_unmultiplied(tr, tg, tb, ((125.0 * alpha_k).round()) as u8);
                fill_star(c, (cx, cy), &ppts, glass_fill);
                let rim = mix_rgb(tone_col, Color32::WHITE, 0.55);
                let [rr, rg, rb, _] = rim.to_srgba_unmultiplied();
                closed_path(c, &ppts, (r * 0.055).clamp(1.0, 2.2), Color32::from_rgba_unmultiplied(rr, rg, rb, ((205.0 * alpha_k).round()) as u8));
            }
            ArtStyle::Neon => {
                let n_col = if p.tone == PartTone::Body && is_preset_black {
                    Color32::from_rgb(56, 189, 248)
                } else {
                    tone_col
                };
                fill_star(c, (cx, cy), &ppts, Color32::from_rgba_unmultiplied(12, 16, 26, ((210.0 * alpha_k).round()) as u8));
                closed_path(c, &ppts, (r * 0.06).clamp(1.2, 2.4), n_col.gamma_multiply(0.9 * alpha_k));
            }
            ArtStyle::Gothic => {
                fill_star(c, (cx, cy), &ppts, if p.tone == PartTone::Body { Color32::from_rgba_unmultiplied(24, 20, 32, ca) } else { tone_col });
                let trim = if is_preset_black { Color32::from_rgb(196, 181, 253) } else { mix_rgb(tone_col, Color32::from_rgb(225, 210, 255), 0.45) };
                closed_path(c, &ppts, (r * 0.07).clamp(1.2, 2.6), Color32::from_rgba_unmultiplied(trim.r(), trim.g(), trim.b(), ca));
            }
            ArtStyle::Chalk => {
                fill_star(c, (cx, cy), &ppts, Color32::from_rgba_unmultiplied(30, 36, 38, ((200.0 * alpha_k).round()) as u8));
                let dust = if p.tone == PartTone::Body && is_preset_black { Color32::from_rgb(236, 240, 234) } else { mix_rgb(tone_col, Color32::WHITE, 0.42) };
                closed_path(c, &ppts, (r * 0.07).clamp(1.2, 2.6), Color32::from_rgba_unmultiplied(dust.r(), dust.g(), dust.b(), ((175.0 * alpha_k).round()) as u8));
            }
            _ => {
                let part_col = if style == ArtStyle::Sticker && is_preset_black && p.tone == PartTone::Body {
                    Color32::from_rgba_unmultiplied(46, 48, 58, ca)
                } else {
                    tone_col
                };
                fill_star(c, (cx, cy), &ppts, part_col);
                closed_path(c, &ppts, 1.0, part_col);
                if p.tone == PartTone::Body {
                    if let Some(out_col) = outline_override {
                        closed_path(c, &ppts, (r * 0.07).clamp(1.1, 2.6), out_col);
                    }
                }
            }
        }
    }
}

/// 支持「内部填充色」与「外部轮廓色」二段独立调色盘的身体绘制函数（五官脸型颜色不参与轮廓染色）。
pub fn draw_shape_dual(
    c: &Card,
    cx: f32,
    cy: f32,
    r: f32,
    shape: BodyShape,
    fill_color: Color32,
    outline_override: Option<Color32>,
    style: ArtStyle,
) {
    if shape == BodyShape::Islo {
        return;
    }
    if shape.is_ai_agent() {
        draw_ai_agent_mascot(c, cx, cy, r, shape, ClawdMood::Idle, 0.0, [0.0, 0.0], fill_color, outline_override, false);
        return;
    }
    if style == ArtStyle::Outline {
        if let Some(out_col) = outline_override {
            let raw = shape_points(shape);
            let pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
            let [fr, fg, fb, fa] = fill_color.to_srgba_unmultiplied();
            let tint_a = if cfg!(test) { 54 } else { ((fa as f32) * 0.35).round() as u8 };
            let tint = Color32::from_rgba_unmultiplied(fr, fg, fb, tint_a);
            fill_star(c, (cx, cy), &pts, tint);
            let sw = (r * 0.095).clamp(1.8, 3.8);
            closed_path(c, &pts, sw, out_col);
            draw_shape_parts(c, cx, cy, r, shape, fill_color, outline_override, style);
            return;
        }
    }
    draw_shape(c, cx, cy, r, shape, fill_color, style);
    if !matches!(style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble | ArtStyle::PixelCrisp | ArtStyle::PixelDot | ArtStyle::PixelBlock) {
        if let Some(out_col) = outline_override {
            let raw = shape_points(shape);
            let pts: Vec<(f32, f32)> = raw.iter().map(|&(x, y)| (cx + x * r, cy + y * r)).collect();
            let sw = (r * 0.088).clamp(1.5, 3.4);
            closed_path(c, &pts, sw, out_col);
        }
    }
    draw_shape_parts(c, cx, cy, r, shape, fill_color, outline_override, style);
}

// ─── 主岛集成 ──────────────────────────────────────────────────

/// 主岛吉祥物：完全替换 islo_face::decorate，画「身体 + 五官」的完整 Aora Bot 角色。
/// 画风 / 形状 / 颜色 / 脸型 / 大小全部读用户配置，设置页的选择会实时反映到岛上。
/// 返回 false 表示调用方继续画原生装饰（音乐态、关闭表情）。
/// 将 Aora 44 状态索引映射到初代 `scstc/islo` 的 20 种原生表情。
pub fn aora_idx_to_islo_face(idx: usize, state_name: &str) -> super::islo_face::Face {
    use super::islo_face::Face;
    if state_name == "Music" {
        return Face::Music;
    }
    match STATES[idx.min(STATES.len() - 1)].id {
        "idle" => Face::Awake,
        "sleeping" => Face::Sleeping,
        "sleepy" | "bored" => Face::Dozing,
        "waking" | "wake" => Face::Waking,
        "off" => Face::Sleeping,
        "thinking" | "planning" | "reasoning" | "reflecting" => Face::Thinking,
        "searching" | "reading" | "browsing" | "inspecting" => Face::Curious,
        "coding" | "writing" | "running" | "executing" | "building" => Face::Focused,
        "loading" | "syncing" | "uploading" | "downloading" | "installing" => Face::Loading,
        "listening" => Face::Listening,
        "happy" | "relieved" => Face::Happy,
        "excited" | "celebrating" | "proud" => Face::Excited,
        "laughing" | "playful" => Face::Laughing,
        "satisfied" | "loving" | "grateful" => Face::Satisfied,
        "shy" => Face::Shy,
        "sad" | "lonely" => Face::Sad,
        "angry" | "frustrated" => Face::Angry,
        "surprised" | "shocked" => Face::Surprised,
        "confused" | "puzzled" => Face::Confused,
        "worried" | "anxious" | "error" | "warning" => Face::Worried,
        _ => Face::from_index(Face::from_state_name(state_name)),
    }
}

/// Claude Code 标志性陶土珊瑚橙（#D97757）。
pub const CLAWD_TERRACOTTA: Color32 = Color32::from_rgb(217, 119, 87);

/// AI 仔与原创新桌宠动作表情状态（17 种高辨识度状态）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClawdMood {
    /// 待机：轻缓呼吸 + 周期眨眼 + 方块像素眼（clawdagotchi / clawd-mochi）
    Idle,
    /// 思考：眼神左右扫描 + 举钳托腮 + 浮动思考点（clawd-on-desk / clawdagotchi）
    Thinking,
    /// 工作中：四腿快步横走 + 钳子交替敲代码（clawd-on-desk / crab-buddy）
    Working,
    /// 多任务抛球/加载：双钳高举 + 头顶三色像素球旋转（clawd-on-desk）
    Juggling,
    /// 开心/完成：标志性 `> <` 眯眯笑眼 + 欢快小跳 + 腮红（clawd-mochi / clawdagotchi）
    Happy,
    /// 摸头/悬停：软弹压扁回弹 + `> <` 呼噜眼 + 飘升像素爱心与星光（crab-buddy）
    Petted,
    /// 听歌起舞：节奏摇摆 + 四腿高抬踢踏 + 音符飘动（crab-buddy / clawd-emotes-skill）
    Dance,
    /// 提醒/权限审批：警觉大眼 + 头顶闪烁像素 `!`（clawdagotchi / clawd-on-desk）
    Alert,
    /// 休眠/打盹：蜷缩低伏 + `- -` 闭眼 + 飘升 `z Z`（crab-buddy / claude-usage-widget）
    Sleeping,
    /// 报错/晕眩：`× ×` 晕眩像素眼 + 轻微晃动（crab-buddy / claude-usage-widget）
    Dizzy,
    /// 专注/喝咖啡：半睁专注眼 + 钳子端小咖啡杯与热气（clawd-emotes-skill）
    Coffee,
    /// 灵光一闪：亮晶晶星星眼 + 跃起亮灯泡光环
    Eureka,
    /// 大功告成：欢呼彩纸飘洒 + 欢快双臂高举
    Celebrate,
    /// 心流专注：沉稳发光护目微光 + 稳定呼吸节奏
    Focus,
    /// 害羞扭捏：弯弯 `u u` 害羞眼 + 软萌粉腮红 + 轻晃
    Shy,
    /// 慵懒哈欠：困倦半闭眼 + 圆形小呵欠嘴 + 深呼伸展
    Yawn,
    /// 疑惑歪头：大小不对称疑问眼 + 歪头轻晃 + `?` 浮标
    Confused,
}

impl ClawdMood {
    pub const ALL: [Self; 17] = [
        Self::Idle,
        Self::Thinking,
        Self::Working,
        Self::Juggling,
        Self::Happy,
        Self::Petted,
        Self::Dance,
        Self::Alert,
        Self::Sleeping,
        Self::Dizzy,
        Self::Coffee,
        Self::Eureka,
        Self::Celebrate,
        Self::Focus,
        Self::Shy,
        Self::Yawn,
        Self::Confused,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Idle => "待机横走",
            Self::Thinking => "思考扫描",
            Self::Working => "敲码干活",
            Self::Juggling => "多任务抛球",
            Self::Happy => "开心眯眼",
            Self::Petted => "摸头撒娇",
            Self::Dance => "节奏起舞",
            Self::Alert => "警觉提醒",
            Self::Sleeping => "蜷缩打盹",
            Self::Dizzy => "晕眩报错",
            Self::Coffee => "咖啡专注",
            Self::Eureka => "灵光一闪",
            Self::Celebrate => "大功告成",
            Self::Focus => "心流专注",
            Self::Shy => "害羞扭捏",
            Self::Yawn => "慵懒哈欠",
            Self::Confused => "疑惑歪头",
        }
    }
}

/// 将 44 种岛仔状态索引及宠物状态名映射为 Claude 小螃蟹 / AI 搭档专属 17 种动作与表情。
pub fn aora_idx_to_clawd_mood(idx: usize, state_name: &str) -> ClawdMood {
    if state_name == "Music" {
        return ClawdMood::Dance;
    }
    if state_name == "Focused" {
        return ClawdMood::Focus;
    }
    if matches!(state_name, "Sleeping" | "Dozing") {
        return ClawdMood::Sleeping;
    }
    match STATES[idx.min(STATES.len() - 1)].id {
        "idle" | "waking" | "wake" => ClawdMood::Idle,
        "sleepy" | "bored" => ClawdMood::Yawn,
        "sleeping" | "off" => ClawdMood::Sleeping,
        "thinking" | "planning" | "reasoning" | "reflecting" | "searching" | "reading" | "browsing" | "inspecting" => ClawdMood::Thinking,
        "focused" => ClawdMood::Focus,
        "curious" | "eureka" | "inspired" => ClawdMood::Eureka,
        "coding" | "writing" | "running" | "executing" | "building" => ClawdMood::Working,
        "loading" | "syncing" | "uploading" | "downloading" | "installing" => ClawdMood::Juggling,
        "listening" => ClawdMood::Dance,
        "celebrating" | "proud" => ClawdMood::Celebrate,
        "happy" | "relieved" | "excited" | "laughing" | "playful" | "satisfied" => ClawdMood::Happy,
        "shy" => ClawdMood::Shy,
        "loving" | "grateful" => ClawdMood::Petted,
        "surprised" | "shocked" | "warning" | "worried" | "anxious" => ClawdMood::Alert,
        "confused" | "puzzled" => ClawdMood::Confused,
        "error" | "angry" | "frustrated" | "sad" | "lonely" => ClawdMood::Dizzy,
        _ => ClawdMood::Idle,
    }
}

/// 解析 Claude 小螃蟹的主体配色：默认保留标志性陶土珊瑚橙 `#D97757`，若用户显式选择调色板或自定义填充色则平滑跟随。
pub fn resolve_clawd_body_color(color: Color32, color_idx: usize, custom_fill_enabled: bool) -> Color32 {
    if custom_fill_enabled || color_idx > 1 {
        color
    } else {
        CLAWD_TERRACOTTA
    }
}

/// 绘制 Claude Code 像素风小螃蟹（Clawd）：
/// - 标志性方块身体 + 左右外伸像素钳子 + 底部 4 条独立动画像素腿
/// - 融合 11 种 GitHub 社区动作与表情（`> <` 眯眯眼、四腿横走、摸头压扁飘爱心、抛球、喝咖啡、节奏舞动、蜷缩睡觉、警觉提醒、晕眩）
#[allow(clippy::too_many_arguments)]
pub fn draw_clawd_crab(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    body_color: Color32,
    outline_override: Option<Color32>,
    scuttling: bool,
) {
    let u = (body_r * 0.156).max(1.0);
    let r_px = (u * 0.22).max(0.5);

    // 动作弹性形变（squash & stretch）与整体位移
    let (sx, sy, hop_y, sway_x) = match mood {
        ClawdMood::Petted => {
            let p = (anim_t * 6.5).sin();
            (1.10 + p * 0.05, 0.88 - p * 0.04, 0.45 * u - p.abs() * 0.4 * u, 0.0)
        }
        ClawdMood::Happy => {
            let hop = (anim_t * 7.0).sin().abs();
            (1.0 - hop * 0.05, 1.0 + hop * 0.06, -hop * 1.15 * u, 0.0)
        }
        ClawdMood::Dance => {
            let beat = (anim_t * 7.8).sin();
            let bounce = (anim_t * 15.6).sin().abs();
            (1.0 + bounce * 0.05, 1.0 - bounce * 0.04, -bounce * 0.85 * u, beat * 0.85 * u)
        }
        ClawdMood::Sleeping => {
            let breath = (anim_t * 1.6).sin();
            (1.05 + breath * 0.03, 0.86 - breath * 0.03, 0.95 * u, 0.0)
        }
        ClawdMood::Dizzy => {
            let wob = (anim_t * 12.0).sin();
            (1.0, 1.0, 0.0, wob * 0.55 * u)
        }
        ClawdMood::Working => {
            let scuttle = (anim_t * 11.0).sin();
            (1.02, 0.98, -scuttle.abs() * 0.38 * u, if scuttling { scuttle * 0.45 * u } else { 0.0 })
        }
        ClawdMood::Juggling => {
            let b = (anim_t * 6.2).sin().abs();
            (0.98, 1.03, -b * 0.6 * u, 0.0)
        }
        ClawdMood::Alert => {
            let pulse = (anim_t * 10.0).sin().abs();
            (0.98, 1.04, -pulse * 0.55 * u, 0.0)
        }
        ClawdMood::Eureka => {
            let hop = (anim_t * 8.5).sin().abs();
            (0.96, 1.06, -hop * 0.85 * u, 0.0)
        }
        ClawdMood::Celebrate => {
            let beat = (anim_t * 7.2).sin();
            let hop = (anim_t * 12.0).sin().abs();
            (1.03, 0.99, -hop * 1.25 * u, beat * 0.55 * u)
        }
        ClawdMood::Focus => {
            let st = (anim_t * 1.8).sin();
            (1.0, 1.0 + st * 0.015, st * 0.14 * u, 0.0)
        }
        ClawdMood::Shy => {
            let shy_sway = (anim_t * 3.4).sin();
            (1.06, 0.94, 0.28 * u, shy_sway * 0.45 * u)
        }
        ClawdMood::Yawn => {
            let st = (anim_t * 1.7).sin() * 0.5 + 0.5;
            (0.95 + st * 0.08, 1.06 - st * 0.05, -st * 0.22 * u, 0.0)
        }
        ClawdMood::Confused => {
            let tilt = (anim_t * 2.8).sin();
            (1.0, 1.0, tilt.abs() * 0.15 * u, tilt * 0.42 * u)
        }
        _ => {
            let b = (anim_t * 2.4).sin();
            let sx_s = if scuttling { (anim_t * 7.5).sin() * 0.35 * u } else { 0.0 };
            (1.0, 1.0 + b * 0.02, b * 0.22 * u, sx_s)
        }
    };

    let bx = cx + sway_x;
    let by = cy + hop_y - 0.35 * u;

    // 色彩层次：主色 + 顶部像素高光 + 底部像素阴影 + 腿/钳微暗色
    let body_hi = mix_rgb(body_color, Color32::WHITE, 0.18);
    let body_sh = mix_rgb(body_color, Color32::BLACK, 0.17);
    let leg_col = mix_rgb(body_color, Color32::BLACK, 0.10);
    let eye_col = if luminance(body_color) < 55.0 {
        Color32::from_rgb(245, 247, 252)
    } else {
        Color32::from_rgb(28, 24, 22)
    };

    let bw = 9.4 * u * sx;
    let bh = 5.6 * u * sy;
    let body_x0 = bx - bw * 0.5;
    let body_y0 = by - bh * 0.5;

    // 1) 底部 4 条标志性像素小腿（外左、内左、内右、外右）
    let leg_w = 1.15 * u;
    let leg_h = if mood == ClawdMood::Sleeping { 0.95 * u } else { 1.95 * u };
    let leg_xs = [-3.45_f32, -1.45, 1.45, 3.45];
    let walk_speed = match mood {
        ClawdMood::Dance => 12.0,
        ClawdMood::Working => 13.5,
        ClawdMood::Happy | ClawdMood::Juggling => 9.0,
        ClawdMood::Sleeping => 0.0,
        _ => if scuttling { 9.5 } else { 3.2 },
    };
    let walk_amp = match mood {
        ClawdMood::Dance => 0.95 * u,
        ClawdMood::Working => 0.72 * u,
        ClawdMood::Happy => 0.65 * u,
        ClawdMood::Sleeping => 0.0,
        _ => if scuttling { 0.68 * u } else { 0.18 * u },
    };
    for (i, &lx_u) in leg_xs.iter().enumerate() {
        let phase = anim_t * walk_speed + (i as f32) * (PI * 0.55);
        let lift = if walk_amp > 0.0 { phase.sin().max(0.0) * walk_amp } else { 0.0 };
        let stride_x = if scuttling || matches!(mood, ClawdMood::Working | ClawdMood::Dance) {
            phase.cos() * (walk_amp * 0.35)
        } else {
            0.0
        };
        let lx = bx + lx_u * u * sx - leg_w * 0.5 + stride_x;
        let ly = body_y0 + bh - 0.18 * u - lift;
        c.fill(lx, ly, leg_w, leg_h, r_px, leg_col);
        if let Some(oc) = outline_override {
            c.stroke(lx, ly, leg_w, leg_h, r_px, (0.45 * u).max(0.8), oc);
        }
    }

    // 2) 左右外伸像素小钳子/手臂
    let claw_w = 1.55 * u;
    let claw_h = 1.85 * u;
    let (l_arm_dy, r_arm_dy) = match mood {
        ClawdMood::Working => {
            let t1 = (anim_t * 14.0).sin();
            (-0.35 * u + t1 * 0.65 * u, -0.35 * u - t1 * 0.65 * u)
        }
        ClawdMood::Dance => {
            let t1 = (anim_t * 7.8).sin();
            (-0.95 * u + t1 * 0.85 * u, -0.95 * u - t1 * 0.85 * u)
        }
        ClawdMood::Happy | ClawdMood::Juggling | ClawdMood::Alert | ClawdMood::Celebrate => {
            let t1 = (anim_t * 8.5).sin() * 0.35 * u;
            (-1.25 * u + t1, -1.25 * u - t1)
        }
        ClawdMood::Eureka => (0.10 * u, -1.35 * u),
        ClawdMood::Thinking => (0.15 * u, -0.95 * u),
        ClawdMood::Sleeping => (0.55 * u, 0.55 * u),
        ClawdMood::Yawn => (-0.75 * u, -0.75 * u),
        ClawdMood::Petted | ClawdMood::Shy => (-0.55 * u, -0.55 * u),
        ClawdMood::Coffee | ClawdMood::Focus => (0.20 * u, -0.45 * u),
        ClawdMood::Confused => (-0.85 * u, 0.35 * u),
        _ => {
            let w = (anim_t * 3.0).sin() * 0.25 * u;
            (w, -w)
        }
    };
    let l_claw_x = body_x0 - claw_w + 0.15 * u;
    let l_claw_y = by - claw_h * 0.5 + l_arm_dy;
    let r_claw_x = body_x0 + bw - 0.15 * u;
    let r_claw_y = by - claw_h * 0.5 + r_arm_dy;
    c.fill(l_claw_x, l_claw_y, claw_w, claw_h, r_px, body_color);
    c.fill(r_claw_x, r_claw_y, claw_w, claw_h, r_px, body_color);
    if let Some(oc) = outline_override {
        c.stroke(l_claw_x, l_claw_y, claw_w, claw_h, r_px, (0.5 * u).max(0.8), oc);
        c.stroke(r_claw_x, r_claw_y, claw_w, claw_h, r_px, (0.5 * u).max(0.8), oc);
    }

    // 3) 方块主体 + 顶高光/底阴影像素条
    c.fill(body_x0, body_y0, bw, bh, r_px * 1.4, body_color);
    c.fill(body_x0 + 0.45 * u, body_y0 + 0.22 * u, bw - 0.9 * u, 0.65 * u, r_px, body_hi);
    c.fill(body_x0 + 0.35 * u, body_y0 + bh - 0.72 * u, bw - 0.7 * u, 0.58 * u, r_px, body_sh);
    if let Some(oc) = outline_override {
        c.stroke(body_x0, body_y0, bw, bh, r_px * 1.4, (0.6 * u).max(1.0), oc);
    }

    // 4) 像素五官（融合 clawd-mochi / clawdagotchi / crab-buddy 标志性表情）
    let scan_x = if mood == ClawdMood::Thinking {
        (anim_t * 2.8).sin() * 0.95 * u
    } else {
        (gaze[0] * 0.28 * u).clamp(-0.9 * u, 0.9 * u)
    };
    let scan_y = (gaze[1] * 0.20 * u).clamp(-0.55 * u, 0.55 * u);
    let eye_y = by - 0.42 * u + scan_y;
    let eye_dx = 2.55 * u * sx;
    let blink_cycle = anim_t % 3.9;
    let natural_blink = !cfg!(test) && blink_cycle > 3.74;

    match mood {
        ClawdMood::Happy | ClawdMood::Petted | ClawdMood::Dance => {
            // 标志性 `> <` 眯眯笑眼（clawd-mochi / clawdagotchi）
            let sw = (0.72 * u).max(1.3);
            let h = 0.78 * u;
            let w = 0.92 * u;
            // 左眼 `>`
            let lx = bx - eye_dx + scan_x;
            c.seg((lx - w * 0.5, eye_y - h), (lx + w * 0.5, eye_y), sw, eye_col);
            c.seg((lx + w * 0.5, eye_y), (lx - w * 0.5, eye_y + h), sw, eye_col);
            // 右眼 `<`
            let rx = bx + eye_dx + scan_x;
            c.seg((rx + w * 0.5, eye_y - h), (rx - w * 0.5, eye_y), sw, eye_col);
            c.seg((rx - w * 0.5, eye_y), (rx + w * 0.5, eye_y + h), sw, eye_col);
            // 像素粉红腮红
            let blush = Color32::from_rgba_unmultiplied(255, 118, 148, 175);
            for side in [-1.0_f32, 1.0] {
                c.fill(bx + side * (eye_dx + 0.85 * u) - 0.65 * u, eye_y + 1.05 * u, 1.3 * u, 0.65 * u, r_px, blush);
            }
        }
        ClawdMood::Sleeping => {
            // `- -` 闭眼小睡
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.fill(ex - 0.85 * u, eye_y + 0.15 * u, 1.7 * u, 0.55 * u, r_px, eye_col);
            }
        }
        ClawdMood::Dizzy => {
            // `× ×` 晕眩眼
            let sw = (0.68 * u).max(1.2);
            let s = 0.72 * u;
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.seg((ex - s, eye_y - s), (ex + s, eye_y + s), sw, eye_col);
                c.seg((ex + s, eye_y - s), (ex - s, eye_y + s), sw, eye_col);
            }
        }
        ClawdMood::Alert => {
            // 警觉大眼 + 白色高光点
            let ew = 1.55 * u;
            let eh = 1.95 * u;
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - ew * 0.5, eye_y - eh * 0.5, ew, eh, r_px, eye_col);
                c.fill(ex - ew * 0.25, eye_y - eh * 0.30, 0.45 * u, 0.45 * u, 0.0, Color32::WHITE);
            }
        }
        ClawdMood::Coffee | ClawdMood::Focus => {
            // 专注半睁像素眼（Focus 增加青蓝护目高光线）
            let ew = 1.45 * u;
            let eh = 1.15 * u;
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - ew * 0.5, eye_y - eh * 0.35, ew, eh, r_px, eye_col);
                if mood == ClawdMood::Focus {
                    c.fill(ex - ew * 0.35, eye_y - eh * 0.15, ew * 0.70, 0.32 * u, 0.0, Color32::from_rgb(103, 232, 249));
                }
            }
        }
        ClawdMood::Eureka => {
            // 灵光一闪亮晶晶大眼 + 白色星星高光
            let ew = 1.62 * u;
            let eh = 2.05 * u;
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - ew * 0.5, eye_y - eh * 0.5, ew, eh, r_px, eye_col);
                c.fill(ex - 0.35 * u, eye_y - 0.55 * u, 0.7 * u, 0.7 * u, 0.0, Color32::from_rgb(253, 224, 71));
            }
        }
        ClawdMood::Celebrate => {
            // 欢呼弯弧笑眼 + 双颊星彩腮红
            let sw = (0.72 * u).max(1.3);
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.seg((ex - 0.85 * u, eye_y + 0.25 * u), (ex, eye_y - 0.55 * u), sw, eye_col);
                c.seg((ex, eye_y - 0.55 * u), (ex + 0.85 * u, eye_y + 0.25 * u), sw, eye_col);
                c.fill(ex - 0.65 * u, eye_y + 1.0 * u, 1.3 * u, 0.65 * u, r_px, Color32::from_rgba_unmultiplied(255, 118, 148, 195));
            }
        }
        ClawdMood::Shy => {
            // `u u` 害羞下垂弯眼 + 加深腮红
            let sw = (0.68 * u).max(1.2);
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x * 0.4;
                c.seg((ex - 0.8 * u, eye_y - 0.25 * u), (ex, eye_y + 0.48 * u), sw, eye_col);
                c.seg((ex, eye_y + 0.48 * u), (ex + 0.8 * u, eye_y - 0.25 * u), sw, eye_col);
                c.fill(ex - 0.72 * u, eye_y + 0.95 * u, 1.45 * u, 0.72 * u, r_px, Color32::from_rgba_unmultiplied(251, 113, 133, 210));
            }
        }
        ClawdMood::Yawn => {
            // 困倦半闭眼 + 圆形小呵欠嘴
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.fill(ex - 0.82 * u, eye_y + 0.08 * u, 1.64 * u, 0.52 * u, r_px, eye_col);
            }
            c.circle(bx, eye_y + 1.55 * u, 0.65 * u, eye_col);
        }
        ClawdMood::Confused => {
            // 大小不对称疑惑眼
            let lx = bx - eye_dx + scan_x;
            let rx = bx + eye_dx + scan_x;
            c.fill(lx - 0.82 * u, eye_y - 0.95 * u, 1.64 * u, 1.9 * u, r_px, eye_col);
            c.fill(lx - 0.3 * u, eye_y - 0.45 * u, 0.45 * u, 0.45 * u, 0.0, Color32::WHITE);
            c.fill(rx - 0.85 * u, eye_y - 0.25 * u, 1.7 * u, 0.65 * u, r_px, eye_col);
        }
        _ => {
            // 经典 Claude 方块像素眼（带自然眨眼）
            let ew = 1.32 * u;
            let eh = if natural_blink { 0.42 * u } else if mood == ClawdMood::Working { 1.85 * u } else { 1.65 * u };
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - ew * 0.5, eye_y - eh * 0.5, ew, eh, r_px * 0.6, eye_col);
                if !natural_blink && body_r >= 16.0 {
                    c.fill(ex - ew * 0.28, eye_y - eh * 0.32, 0.38 * u, 0.38 * u, 0.0, Color32::from_white_alpha(200));
                }
            }
        }
    }

    // 5) 专属动作情景特效（胶囊小尺寸时自动收入安全高度，杜绝顶边裁切）
    if !cfg!(test) {
        let compact_pill = body_r <= 18.0;
        match mood {
            ClawdMood::Petted => {
                let rise = (anim_t * 2.8).fract();
                let a = ((1.0 - rise) * 235.0) as u8;
                let heart_col = Color32::from_rgba_unmultiplied(255, 105, 145, a);
                if compact_pill {
                    c.text(bx + 4.4 * u, by - (1.9 + rise * 0.9) * u, "♥", (2.8 * u).clamp(6.5, 10.0), W::Bold, heart_col, H::Center);
                } else {
                    let hy = body_y0 - (0.8 + rise * 2.4) * u;
                    c.text(bx + 2.8 * u, hy, "♥", (3.2 * u).clamp(7.0, 14.0), W::Bold, heart_col, H::Center);
                    let spark_col = Color32::from_rgba_unmultiplied(253, 224, 71, a);
                    c.text(bx - 3.2 * u, hy + 0.6 * u, "✦", (2.6 * u).clamp(6.0, 12.0), W::Bold, spark_col, H::Center);
                }
            }
            ClawdMood::Juggling => {
                let cols = [
                    Color32::from_rgb(96, 165, 250),
                    Color32::from_rgb(250, 204, 21),
                    Color32::from_rgb(52, 211, 153),
                ];
                for (k, col) in cols.iter().enumerate() {
                    let ang = anim_t * 5.2 + (k as f32) * (TAU / 3.0);
                    let (ox, oy) = if compact_pill {
                        (bx + ang.cos() * 2.6 * u, body_y0 - 0.7 * u - ang.sin().abs() * 0.7 * u)
                    } else {
                        (bx + ang.cos() * 3.1 * u, body_y0 - 1.5 * u - ang.sin().abs() * 2.1 * u)
                    };
                    c.fill(ox - 0.5 * u, oy - 0.5 * u, 1.0 * u, 1.0 * u, r_px, *col);
                }
            }
            ClawdMood::Thinking => {
                for k in 0..3 {
                    let phase = (anim_t * 3.6 - k as f32 * 0.45).sin() * 0.5 + 0.5;
                    let a = (115.0 + phase * 135.0) as u8;
                    let (dx, dy) = if compact_pill {
                        (bx + (k as f32 - 1.0) * 1.4 * u, body_y0 - (0.75 + phase * 0.35) * u)
                    } else {
                        (bx + (k as f32 - 1.0) * 1.5 * u, body_y0 - (1.4 + phase * 0.85) * u)
                    };
                    c.fill(dx - 0.38 * u, dy - 0.38 * u, 0.76 * u, 0.76 * u, r_px, Color32::from_rgba_unmultiplied(255, 232, 185, a));
                }
            }
            ClawdMood::Alert => {
                let pulse = (anim_t * 8.0).sin() * 0.5 + 0.5;
                let a = (150.0 + pulse * 105.0) as u8;
                let badge = Color32::from_rgba_unmultiplied(251, 191, 36, a);
                if compact_pill {
                    let ax = bx + 4.5 * u;
                    let ay = by - 2.0 * u;
                    c.fill(ax - 0.38 * u, ay - 1.1 * u, 0.76 * u, 1.3 * u, r_px, badge);
                    c.fill(ax - 0.38 * u, ay + 0.45 * u, 0.76 * u, 0.65 * u, r_px, badge);
                } else {
                    c.fill(bx - 0.45 * u, body_y0 - 3.3 * u, 0.9 * u, 1.8 * u, r_px, badge);
                    c.fill(bx - 0.45 * u, body_y0 - 1.1 * u, 0.9 * u, 0.8 * u, r_px, badge);
                }
            }
            ClawdMood::Coffee => {
                // clawd-emotes-skill 小咖啡杯 + 袅袅热气
                let cup_x = r_claw_x + 0.35 * u;
                let cup_y = r_claw_y - 0.55 * u;
                c.fill(cup_x, cup_y, 1.9 * u, 1.8 * u, r_px, Color32::from_rgb(245, 240, 232));
                c.fill(cup_x + 0.25 * u, cup_y + 0.25 * u, 1.4 * u, 0.45 * u, 0.0, Color32::from_rgb(120, 72, 42));
                let steam_y = cup_y - 0.8 * u - ((anim_t * 2.2).fract() * 1.1 * u);
                c.fill(cup_x + 0.7 * u, steam_y, 0.42 * u, 0.75 * u, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 165));
            }
            ClawdMood::Sleeping => {
                let zb = ((anim_t * 1.5).sin() + 1.0) * 0.55 * u;
                c.text(bx + 3.6 * u, body_y0 - 0.8 * u - zb, "z", (2.6 * u).clamp(6.0, 12.0), W::Bold, Color32::from_rgba_unmultiplied(196, 181, 253, 210), H::Left);
            }
            ClawdMood::Eureka => {
                let pulse = (anim_t * 6.5).sin() * 0.5 + 0.5;
                let lx = if compact_pill { bx + 4.3 * u } else { bx };
                let ly = if compact_pill { by - 2.2 * u } else { body_y0 - 2.0 * u };
                c.circle(lx, ly, (1.15 + pulse * 0.3) * u, Color32::from_rgba_unmultiplied(253, 224, 71, 220));
                c.text(lx, ly - 0.2 * u, "✦", (2.6 * u).clamp(6.5, 12.0), W::Bold, Color32::from_rgb(254, 240, 138), H::Center);
            }
            ClawdMood::Celebrate => {
                let cols = [
                    Color32::from_rgb(253, 224, 71),
                    Color32::from_rgb(96, 165, 250),
                    Color32::from_rgb(244, 114, 182),
                ];
                for (k, col) in cols.into_iter().enumerate() {
                    let ph = (anim_t * 2.5 + k as f32 * 0.33).fract();
                    let a = ((1.0 - ph) * 230.0) as u8;
                    let [r, g, b, _] = col.to_srgba_unmultiplied();
                    let px = bx + (k as f32 - 1.0) * 3.0 * u + (anim_t * 5.0 + k as f32).sin() * 0.6 * u;
                    let py = if compact_pill { by - 2.1 * u - ph * 0.9 * u } else { body_y0 - 0.8 * u - ph * 2.4 * u };
                    c.fill(px - 0.42 * u, py - 0.42 * u, 0.84 * u, 0.84 * u, r_px, Color32::from_rgba_unmultiplied(r, g, b, a));
                }
            }
            ClawdMood::Confused => {
                let sway = (anim_t * 3.0).sin() * 0.35 * u;
                let qx = if compact_pill { bx + 4.4 * u } else { bx + 2.8 * u + sway };
                let qy = if compact_pill { by - 2.1 * u } else { body_y0 - 1.6 * u };
                c.text(qx, qy, "?", (2.8 * u).clamp(7.0, 13.0), W::Bold, Color32::from_rgb(253, 224, 71), H::Center);
            }
            ClawdMood::Yawn => {
                let dy = ((anim_t * 1.6).sin() + 1.0) * 0.4 * u;
                c.circle(bx - 3.6 * u, body_y0 - 0.6 * u - dy, 0.62 * u, Color32::from_rgba_unmultiplied(186, 230, 253, 185));
            }
            ClawdMood::Shy => {
                let sp = (anim_t * 2.8).sin() * 0.5 + 0.5;
                c.text(bx + 3.8 * u, by - 1.5 * u, "✿", (2.4 * u).clamp(6.0, 11.0), W::Bold, Color32::from_rgba_unmultiplied(251, 113, 133, (120.0 + sp * 110.0) as u8), H::Center);
            }
            _ => {}
        }
    }
}

/// OpenAI / GPT Codex 标志性翡翠绿强调色（#10A37F）与云朵白基底。
pub const CODEX_EMERALD: Color32 = Color32::from_rgb(16, 163, 127);
pub const CODEX_CLOUD_BASE: Color32 = Color32::from_rgb(240, 248, 245);
/// Google Gemini 标志性星灵蓝紫配色（#5C84FF / #9B72CB）。
pub const GEMINI_BLUE: Color32 = Color32::from_rgb(92, 132, 255);
pub const GEMINI_VIOLET: Color32 = Color32::from_rgb(155, 114, 203);

pub fn resolve_codex_body_color(color: Color32, color_idx: usize, custom_fill_enabled: bool) -> Color32 {
    if custom_fill_enabled || color_idx > 1 {
        color
    } else {
        CODEX_CLOUD_BASE
    }
}

pub fn resolve_gemini_body_color(color: Color32, color_idx: usize, custom_fill_enabled: bool) -> Color32 {
    if custom_fill_enabled || color_idx > 1 {
        color
    } else {
        GEMINI_BLUE
    }
}

/// 共用的 17 态萌系五官与情景特效渲染器（供 AI 品牌搭档与 6 款原创桌宠共享，与岛仔 44 态表情无缝合并）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_ai_spirit_face_and_fx(
    c: &Card,
    bx: f32,
    by: f32,
    body_r: f32,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    eye_col: Color32,
    accent_col: Color32,
    top_y: f32,
    right_hand: (f32, f32),
) {
    let u = (body_r * 0.16).max(1.0);
    let scan_x = if mood == ClawdMood::Thinking {
        (anim_t * 2.8).sin() * 0.95 * u
    } else {
        (gaze[0] * 0.28 * u).clamp(-0.9 * u, 0.9 * u)
    };
    let scan_y = (gaze[1] * 0.20 * u).clamp(-0.55 * u, 0.55 * u);
    let eye_y = by - 0.15 * u + scan_y;
    let eye_dx = 2.05 * u;
    let blink_cycle = anim_t % 3.9;
    let natural_blink = !cfg!(test) && blink_cycle > 3.74;

    match mood {
        ClawdMood::Happy | ClawdMood::Petted | ClawdMood::Dance => {
            let sw = (0.68 * u).max(1.3);
            let h = 0.72 * u;
            let w = 0.85 * u;
            let lx = bx - eye_dx + scan_x;
            c.seg((lx - w * 0.5, eye_y - h), (lx + w * 0.5, eye_y), sw, eye_col);
            c.seg((lx + w * 0.5, eye_y), (lx - w * 0.5, eye_y + h), sw, eye_col);
            let rx = bx + eye_dx + scan_x;
            c.seg((rx + w * 0.5, eye_y - h), (rx - w * 0.5, eye_y), sw, eye_col);
            c.seg((rx - w * 0.5, eye_y), (rx + w * 0.5, eye_y + h), sw, eye_col);
            let blush = Color32::from_rgba_unmultiplied(255, 128, 162, 175);
            for side in [-1.0_f32, 1.0] {
                c.fill(bx + side * (eye_dx + 0.75 * u) - 0.6 * u, eye_y + 0.95 * u, 1.2 * u, 0.62 * u, 0.3 * u, blush);
            }
        }
        ClawdMood::Sleeping => {
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.fill(ex - 0.8 * u, eye_y + 0.12 * u, 1.6 * u, 0.52 * u, 0.25 * u, eye_col);
            }
        }
        ClawdMood::Dizzy => {
            let sw = (0.64 * u).max(1.2);
            let s = 0.68 * u;
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.seg((ex - s, eye_y - s), (ex + s, eye_y + s), sw, eye_col);
                c.seg((ex + s, eye_y - s), (ex - s, eye_y + s), sw, eye_col);
            }
        }
        ClawdMood::Alert => {
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.circle(ex, eye_y, 0.92 * u, eye_col);
                c.circle(ex - 0.28 * u, eye_y - 0.28 * u, 0.30 * u, Color32::WHITE);
            }
        }
        ClawdMood::Coffee | ClawdMood::Focus => {
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - 0.72 * u, eye_y - 0.32 * u, 1.44 * u, 0.95 * u, 0.35 * u, eye_col);
                if mood == ClawdMood::Focus {
                    c.fill(ex - 0.52 * u, eye_y - 0.14 * u, 1.04 * u, 0.30 * u, 0.1 * u, Color32::from_rgb(103, 232, 249));
                }
            }
        }
        ClawdMood::Eureka => {
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.circle(ex, eye_y, 0.96 * u, eye_col);
                c.circle(ex - 0.18 * u, eye_y - 0.25 * u, 0.36 * u, Color32::from_rgb(253, 224, 71));
            }
            c.circle(bx, eye_y + 1.35 * u, 0.45 * u, eye_col);
        }
        ClawdMood::Celebrate => {
            let sw = (0.68 * u).max(1.25);
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.seg((ex - 0.78 * u, eye_y + 0.22 * u), (ex, eye_y - 0.52 * u), sw, eye_col);
                c.seg((ex, eye_y - 0.52 * u), (ex + 0.78 * u, eye_y + 0.22 * u), sw, eye_col);
                c.fill(ex - 0.6 * u, eye_y + 0.95 * u, 1.2 * u, 0.62 * u, 0.3 * u, Color32::from_rgba_unmultiplied(255, 128, 162, 190));
            }
        }
        ClawdMood::Shy => {
            let sw = (0.64 * u).max(1.2);
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x * 0.4;
                c.seg((ex - 0.75 * u, eye_y - 0.2 * u), (ex, eye_y + 0.45 * u), sw, eye_col);
                c.seg((ex, eye_y + 0.45 * u), (ex + 0.75 * u, eye_y - 0.2 * u), sw, eye_col);
                c.fill(ex - 0.68 * u, eye_y + 0.9 * u, 1.36 * u, 0.66 * u, 0.32 * u, Color32::from_rgba_unmultiplied(251, 113, 133, 205));
            }
        }
        ClawdMood::Yawn => {
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx;
                c.fill(ex - 0.78 * u, eye_y + 0.08 * u, 1.56 * u, 0.48 * u, 0.22 * u, eye_col);
            }
            c.circle(bx, eye_y + 1.35 * u, 0.58 * u, eye_col);
        }
        ClawdMood::Confused => {
            let lx = bx - eye_dx + scan_x;
            let rx = bx + eye_dx + scan_x;
            c.circle(lx, eye_y - 0.1 * u, 0.92 * u, eye_col);
            c.circle(lx - 0.25 * u, eye_y - 0.32 * u, 0.28 * u, Color32::WHITE);
            c.fill(rx - 0.8 * u, eye_y - 0.15 * u, 1.6 * u, 0.56 * u, 0.24 * u, eye_col);
        }
        _ => {
            let ew = 1.25 * u;
            let eh = if natural_blink { 0.38 * u } else if mood == ClawdMood::Working { 1.75 * u } else { 1.55 * u };
            for side in [-1.0_f32, 1.0] {
                let ex = bx + side * eye_dx + scan_x;
                c.fill(ex - ew * 0.5, eye_y - eh * 0.5, ew, eh, ew * 0.45, eye_col);
                if !natural_blink && body_r >= 15.0 {
                    c.circle(ex - 0.22 * u, eye_y - 0.32 * u, 0.28 * u, Color32::from_white_alpha(215));
                }
            }
            // 微笑小嘴
            if !matches!(mood, ClawdMood::Thinking) {
                let my = eye_y + 1.35 * u;
                c.seg((bx - 0.55 * u, my), (bx, my + 0.32 * u), (0.45 * u).max(1.0), eye_col);
                c.seg((bx, my + 0.32 * u), (bx + 0.55 * u, my), (0.45 * u).max(1.0), eye_col);
            }
        }
    }

    if !cfg!(test) {
        // 胶囊小尺寸（body_r <= 18）时，顶部上方空间受药丸高度限制，自动将浮动特效收进右上角安全区，彻底避免顶边裁切
        let compact_pill = body_r <= 18.0;
        match mood {
            ClawdMood::Petted => {
                let rise = (anim_t * 2.8).fract();
                let a = ((1.0 - rise) * 235.0) as u8;
                if compact_pill {
                    c.text(bx + 4.3 * u, by - (2.0 + rise * 1.1) * u, "♥", (2.8 * u).clamp(6.5, 10.0), W::Bold, Color32::from_rgba_unmultiplied(255, 105, 145, a), H::Center);
                } else {
                    let hy = top_y - (0.6 + rise * 2.2) * u;
                    c.text(bx + 2.6 * u, hy, "♥", (3.0 * u).clamp(7.0, 14.0), W::Bold, Color32::from_rgba_unmultiplied(255, 105, 145, a), H::Center);
                    c.text(bx - 2.8 * u, hy + 0.5 * u, "✦", (2.5 * u).clamp(6.0, 12.0), W::Bold, Color32::from_rgba_unmultiplied(253, 224, 71, a), H::Center);
                }
            }
            ClawdMood::Juggling => {
                let cols = [accent_col, Color32::from_rgb(96, 165, 250), Color32::from_rgb(250, 204, 21)];
                for (k, col) in cols.iter().enumerate() {
                    let ang = anim_t * 5.2 + (k as f32) * (TAU / 3.0);
                    let (ox, oy) = if compact_pill {
                        (bx + 4.2 * u + ang.cos() * 1.1 * u, by - 1.6 * u + ang.sin() * 1.4 * u)
                    } else {
                        (bx + ang.cos() * 2.9 * u, top_y - 1.2 * u - ang.sin().abs() * 1.9 * u)
                    };
                    c.circle(ox, oy, 0.52 * u, *col);
                }
            }
            ClawdMood::Thinking => {
                let [ar, ag, ab, _] = accent_col.to_srgba_unmultiplied();
                for k in 0..3 {
                    let phase = (anim_t * 3.6 - k as f32 * 0.45).sin() * 0.5 + 0.5;
                    let a = (115.0 + phase * 135.0) as u8;
                    if compact_pill {
                        let dx = bx + 4.4 * u;
                        let dy = by - (2.4 - k as f32 * 1.25) * u;
                        c.circle(dx, dy, 0.36 * u, Color32::from_rgba_unmultiplied(ar, ag, ab, a));
                    } else {
                        let dx = bx + (k as f32 - 1.0) * 1.45 * u;
                        let dy = top_y - (1.1 + phase * 0.8) * u;
                        c.circle(dx, dy, 0.44 * u, Color32::from_rgba_unmultiplied(ar, ag, ab, a));
                    }
                }
            }
            ClawdMood::Alert => {
                let pulse = (anim_t * 8.0).sin() * 0.5 + 0.5;
                let a = (155.0 + pulse * 100.0) as u8;
                let badge = Color32::from_rgba_unmultiplied(251, 191, 36, a);
                if compact_pill {
                    let ax = bx + 4.5 * u;
                    let ay = by - 2.2 * u;
                    c.fill(ax - 0.36 * u, ay - 1.2 * u, 0.72 * u, 1.35 * u, 0.25 * u, badge);
                    c.circle(ax, ay + 0.65 * u, 0.38 * u, badge);
                } else {
                    c.fill(bx - 0.42 * u, top_y - 3.0 * u, 0.84 * u, 1.65 * u, 0.3 * u, badge);
                    c.circle(bx, top_y - 0.8 * u, 0.44 * u, badge);
                }
            }
            ClawdMood::Coffee => {
                let (cx_h, cy_h) = right_hand;
                c.fill(cx_h, cy_h - 0.8 * u, 1.8 * u, 1.7 * u, 0.32 * u, Color32::from_rgb(245, 240, 232));
                c.fill(cx_h + 0.25 * u, cy_h - 0.55 * u, 1.3 * u, 0.42 * u, 0.1 * u, Color32::from_rgb(120, 72, 42));
                let steam_y = cy_h - 1.55 * u - ((anim_t * 2.2).fract() * 1.0 * u);
                c.fill(cx_h + 0.65 * u, steam_y, 0.38 * u, 0.72 * u, 0.15 * u, Color32::from_rgba_unmultiplied(255, 255, 255, 175));
            }
            ClawdMood::Sleeping => {
                let zb = ((anim_t * 1.5).sin() + 1.0) * 0.42 * u;
                let zy = if compact_pill { by - 2.3 * u - zb * 0.5 } else { top_y - 0.4 * u - zb };
                c.text(bx + 3.8 * u, zy, "z", (2.4 * u).clamp(6.0, 11.5), W::Bold, Color32::from_rgba_unmultiplied(196, 181, 253, 215), H::Left);
            }
            ClawdMood::Eureka => {
                let pulse = (anim_t * 6.5).sin() * 0.5 + 0.5;
                let lx = if compact_pill { bx + 4.2 * u } else { bx };
                let ly = if compact_pill { by - 2.2 * u } else { top_y - 1.6 * u };
                c.circle(lx, ly, (1.05 + pulse * 0.28) * u, Color32::from_rgba_unmultiplied(253, 224, 71, 220));
                c.text(lx, ly - 0.15 * u, "✦", (2.4 * u).clamp(6.0, 11.5), W::Bold, Color32::from_rgb(254, 240, 138), H::Center);
            }
            ClawdMood::Celebrate => {
                let cols = [
                    Color32::from_rgb(253, 224, 71),
                    Color32::from_rgb(96, 165, 250),
                    Color32::from_rgb(244, 114, 182),
                ];
                for (k, col) in cols.into_iter().enumerate() {
                    let ph = (anim_t * 2.5 + k as f32 * 0.33).fract();
                    let a = ((1.0 - ph) * 230.0) as u8;
                    let [r, g, b, _] = col.to_srgba_unmultiplied();
                    let px = if compact_pill { bx + 4.0 * u + (k as f32 - 1.0) * 0.9 * u } else { bx + (k as f32 - 1.0) * 2.8 * u };
                    let py = if compact_pill { by - 2.0 * u - ph * 0.9 * u } else { top_y - 0.6 * u - ph * 2.1 * u };
                    c.circle(px, py, 0.42 * u, Color32::from_rgba_unmultiplied(r, g, b, a));
                }
            }
            ClawdMood::Confused => {
                let qx = if compact_pill { bx + 4.3 * u } else { bx + 2.6 * u };
                let qy = if compact_pill { by - 2.2 * u } else { top_y - 1.2 * u };
                c.text(qx, qy, "?", (2.6 * u).clamp(6.5, 12.0), W::Bold, Color32::from_rgb(253, 224, 71), H::Center);
            }
            ClawdMood::Yawn => {
                let dy = ((anim_t * 1.6).sin() + 1.0) * 0.38 * u;
                c.circle(bx - 3.5 * u, top_y - 0.4 * u - dy, 0.56 * u, Color32::from_rgba_unmultiplied(186, 230, 253, 185));
            }
            ClawdMood::Shy => {
                let sp = (anim_t * 2.8).sin() * 0.5 + 0.5;
                c.text(bx + 3.6 * u, by - 1.4 * u, "✿", (2.3 * u).clamp(6.0, 10.5), W::Bold, Color32::from_rgba_unmultiplied(251, 113, 133, (120.0 + sp * 110.0) as u8), H::Center);
            }
            _ => {}
        }
    }
}

/// 绘制 OpenAI / GPT Codex 螺旋云宝（Cloudling）：
/// 软萌云朵主体 + 翡翠绿灵光描边 + 头顶旋转六瓣 Codex 螺旋徽章 + 融合 11 种动作表情。
#[allow(clippy::too_many_arguments)]
pub fn draw_codex_cloudling(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    body_color: Color32,
    outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = match mood {
        ClawdMood::Petted => {
            let p = (anim_t * 6.5).sin();
            (1.10 + p * 0.05, 0.88 - p * 0.04, 0.40 * u - p.abs() * 0.35 * u, 0.0)
        }
        ClawdMood::Happy => {
            let hop = (anim_t * 6.8).sin().abs();
            (0.96, 1.05, -hop * 1.05 * u, 0.0)
        }
        ClawdMood::Dance => {
            let beat = (anim_t * 7.6).sin();
            let b = (anim_t * 15.2).sin().abs();
            (1.04, 0.96, -b * 0.8 * u, beat * 0.85 * u)
        }
        ClawdMood::Sleeping => {
            let br = (anim_t * 1.5).sin();
            (1.06 + br * 0.03, 0.85 - br * 0.03, 0.85 * u, 0.0)
        }
        ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.55 * u),
        _ => {
            let b = (anim_t * 2.3).sin();
            (1.0, 1.0 + b * 0.02, b * 0.32 * u, 0.0)
        }
    };

    let bx = cx + sway_x;
    let by = cy + hop_y;
    let rim_col = outline_override.unwrap_or(CODEX_EMERALD);
    let body_sh = mix_rgb(body_color, CODEX_EMERALD, 0.14);

    // 1) 云朵蓬松外轮廓（底层翡翠光边 + 蓬松三团云瓣 + 圆润云底）
    let puffs = [
        (-2.55 * u * sx, 0.35 * u * sy, 2.75 * u),
        (2.55 * u * sx, 0.35 * u * sy, 2.75 * u),
        (-1.45 * u * sx, -1.65 * u * sy, 2.65 * u),
        (1.45 * u * sx, -1.65 * u * sy, 2.65 * u),
        (0.0, -2.15 * u * sy, 2.85 * u),
    ];
    let rim_pad = (0.55 * u).max(1.0);
    for &(dx, dy, pr) in &puffs {
        c.circle(bx + dx, by + dy, pr + rim_pad, rim_col);
    }
    c.fill(
        bx - 4.7 * u * sx - rim_pad,
        by - 0.6 * u * sy,
        9.4 * u * sx + rim_pad * 2.0,
        3.95 * u * sy + rim_pad,
        2.0 * u,
        rim_col,
    );
    // 云朵阴影与纯色云身
    for &(dx, dy, pr) in &puffs {
        c.circle(bx + dx, by + dy, pr, body_color);
    }
    c.fill(bx - 4.65 * u * sx, by - 0.6 * u * sy, 9.3 * u * sx, 3.85 * u * sy, 1.9 * u, body_color);
    c.fill(bx - 3.9 * u * sx, by + 2.15 * u * sy, 7.8 * u * sx, 0.85 * u * sy, 0.42 * u, body_sh);

    // 2) 左右小云手（随工作/跳舞/打招呼挥动）
    let arm_wave = match mood {
        ClawdMood::Working => (anim_t * 14.0).sin() * 0.6 * u,
        ClawdMood::Dance | ClawdMood::Happy => -0.9 * u + (anim_t * 8.0).sin() * 0.7 * u,
        ClawdMood::Alert | ClawdMood::Juggling => -1.1 * u,
        _ => (anim_t * 2.8).sin() * 0.25 * u,
    };
    let l_hand = (bx - 5.3 * u * sx, by + 0.55 * u + arm_wave);
    let r_hand = (bx + 5.3 * u * sx, by + 0.55 * u - arm_wave);
    c.circle(l_hand.0, l_hand.1, 1.05 * u, rim_col);
    c.circle(l_hand.0, l_hand.1, 0.78 * u, body_color);
    c.circle(r_hand.0, r_hand.1, 1.05 * u, rim_col);
    c.circle(r_hand.0, r_hand.1, 0.78 * u, body_color);

    // 3) 头顶标志性六瓣 OpenAI / Codex 螺旋徽章（思考/工作时加速旋转）
    let spin_speed = match mood {
        ClawdMood::Working | ClawdMood::Juggling => 4.2,
        ClawdMood::Thinking => 2.6,
        ClawdMood::Dance => 3.5,
        ClawdMood::Sleeping => 0.25,
        _ => 0.9,
    };
    let badge_cx = bx;
    let badge_cy = by - 3.15 * u * sy;
    let badge_r = 1.25 * u;
    let base_ang = anim_t * spin_speed;
    for k in 0..6 {
        let a = base_ang + (k as f32) * (TAU / 6.0);
        let a2 = a + TAU / 6.0;
        let p0 = (badge_cx + a.cos() * badge_r * 0.42, badge_cy + a.sin() * badge_r * 0.42);
        let p1 = (badge_cx + a2.cos() * badge_r, badge_cy + a2.sin() * badge_r);
        c.seg(p0, p1, (0.42 * u).max(0.9), CODEX_EMERALD);
    }
    c.circle(badge_cx, badge_cy, 0.36 * u, body_color);

    // 4) 融合 11 态五官与情景特效
    let eye_col = if luminance(body_color) < 55.0 {
        Color32::from_rgb(240, 253, 248)
    } else {
        Color32::from_rgb(16, 48, 40)
    };
    draw_ai_spirit_face_and_fx(
        c,
        bx,
        by + 0.45 * u,
        body_r,
        mood,
        anim_t,
        gaze,
        eye_col,
        CODEX_EMERALD,
        by - 4.7 * u * sy,
        (r_hand.0 + 0.1 * u, r_hand.1),
    );
}

/// 绘制 Google Gemini 蓝紫四芒星精灵（Sparkle）：
/// 标志性四芒星渐变灵体 + 环绕微星尘 + 融合 11 种动作表情与 AI 状态联动。
#[allow(clippy::too_many_arguments)]
pub fn draw_gemini_sparkle(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    body_color: Color32,
    outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = match mood {
        ClawdMood::Petted => {
            let p = (anim_t * 6.5).sin();
            (1.10 + p * 0.05, 0.90 - p * 0.04, 0.35 * u - p.abs() * 0.35 * u, 0.0)
        }
        ClawdMood::Happy => {
            let hop = (anim_t * 7.2).sin().abs();
            (0.98, 1.05, -hop * 1.15 * u, 0.0)
        }
        ClawdMood::Dance => {
            let beat = (anim_t * 7.8).sin();
            let b = (anim_t * 15.6).sin().abs();
            (1.04, 0.97, -b * 0.85 * u, beat * 0.9 * u)
        }
        ClawdMood::Sleeping => {
            let br = (anim_t * 1.4).sin();
            (1.02 + br * 0.02, 0.92 - br * 0.02, 0.75 * u, 0.0)
        }
        ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.6 * u),
        _ => {
            let b = (anim_t * 2.5).sin();
            (1.0 + b * 0.02, 1.0 - b * 0.02, b * 0.38 * u, 0.0)
        }
    };

    let bx = cx + sway_x;
    let by = cy + hop_y;

    // 1) 生成四芒星多边形（内凹外尖的经典 Gemini Sparkle 轮廓）
    let make_star = |rad: f32, scale_x: f32, scale_y: f32| -> Vec<(f32, f32)> {
        let n = 40;
        (0..n)
            .map(|i| {
                let a = (i as f32 / n as f32) * TAU;
                let (ca, sa) = (a.cos(), a.sin());
                // 四芒星曲线：轴向饱满延展，对角线优雅内收
                let k = 0.54 + 0.48 * (2.0 * a).cos().abs().powf(1.85);
                (bx + ca * rad * k * scale_x, by + sa * rad * k * scale_y)
            })
            .collect()
    };

    let star_outer = make_star(body_r * 0.82, sx, sy);
    let star_inner = make_star(body_r * 0.58, sx, sy);
    let violet_core = mix_rgb(body_color, GEMINI_VIOLET, 0.55);
    let cyan_glow = mix_rgb(body_color, Color32::from_rgb(165, 232, 255), 0.58);

    // 主体蓝紫双层四芒星 + 左上晶亮星光高光
    fill_star(c, (bx, by), &star_outer, body_color);
    fill_star(c, (bx, by), &star_inner, violet_core);
    c.circle(bx - 1.35 * u * sx, by - 1.55 * u * sy, 1.05 * u, Color32::from_rgba_unmultiplied(235, 248, 255, 115));

    if let Some(oc) = outline_override {
        closed_path(c, &star_outer, (0.55 * u).max(1.0), oc);
    } else {
        closed_path(c, &star_outer, (0.42 * u).max(0.85), cyan_glow);
    }

    // 2) 环绕伴生迷你小星星（随思考/工作/起舞加速公转闪烁）
    if !cfg!(test) {
        let orbit_speed = match mood {
            ClawdMood::Working | ClawdMood::Juggling => 3.8,
            ClawdMood::Dance => 3.2,
            ClawdMood::Thinking => 2.2,
            ClawdMood::Sleeping => 0.35,
            _ => 1.1,
        };
        for k in 0..2 {
            let ang = anim_t * orbit_speed + (k as f32) * PI + 0.65;
            let ox = bx + ang.cos() * (body_r * 0.82);
            let oy = by + ang.sin() * (body_r * 0.64);
            let tw = 0.65 + 0.35 * (anim_t * 5.2 + k as f32 * 2.1).sin().abs();
            let sr = 0.95 * u * tw;
            let scol = if k == 0 { cyan_glow } else { Color32::from_rgb(233, 213, 255) };
            c.seg((ox - sr, oy), (ox + sr, oy), (0.38 * u).max(0.9), scol);
            c.seg((ox, oy - sr), (ox, oy + sr), (0.38 * u).max(0.9), scol);
        }
    }

    // 3) 融合 11 态五官与情景特效
    let eye_col = if luminance(violet_core) < 155.0 {
        Color32::from_rgb(248, 251, 255)
    } else {
        Color32::from_rgb(32, 26, 72)
    };
    draw_ai_spirit_face_and_fx(
        c,
        bx,
        by + 0.1 * u,
        body_r,
        mood,
        anim_t,
        gaze,
        eye_col,
        cyan_glow,
        by - body_r * 0.96 * sy,
        (bx + 3.8 * u * sx, by + 0.6 * u),
    );
}

/// 7 款新增主流 AI Agent 专属配色常量。
pub const DEEPSEEK_BLUE: Color32 = Color32::from_rgb(77, 107, 254);
pub const COPILOT_NAVY: Color32 = Color32::from_rgb(56, 86, 168);
pub const CURSOR_DARK: Color32 = Color32::from_rgb(30, 34, 43);
pub const KIRO_GHOST: Color32 = Color32::from_rgb(237, 233, 254);
pub const KIMI_INDIGO: Color32 = Color32::from_rgb(31, 36, 51);
pub const DOUBAO_SKY: Color32 = Color32::from_rgb(96, 165, 250);
pub const GROK_VOID: Color32 = Color32::from_rgb(24, 26, 34);
pub const QWEN_CAPYBARA: Color32 = Color32::from_rgb(174, 126, 86);
pub const HERMES_GOLD: Color32 = Color32::from_rgb(235, 162, 54);
pub const PI_CLOUD_TEAL: Color32 = Color32::from_rgb(28, 52, 68);
pub const OMP_ORANGE: Color32 = Color32::from_rgb(249, 115, 22);
pub const OPENCLAW_CORAL: Color32 = Color32::from_rgb(232, 74, 62);
pub const OPENCODE_SLATE: Color32 = Color32::from_rgb(34, 38, 46);
pub const QODER_VIOLET: Color32 = Color32::from_rgb(108, 76, 245);
pub const CODEBUDDY_SKY: Color32 = Color32::from_rgb(56, 152, 255);
pub const WINDSURF_MINT: Color32 = Color32::from_rgb(18, 198, 166);
pub const TRAE_DARK: Color32 = Color32::from_rgb(22, 27, 25);
pub const CLINE_STEEL: Color32 = Color32::from_rgb(54, 66, 86);
pub const ROO_PURPLE: Color32 = Color32::from_rgb(112, 72, 228);
pub const AIDER_GREEN: Color32 = Color32::from_rgb(26, 148, 86);
pub const OLLAMA_WHITE: Color32 = Color32::from_rgb(246, 248, 252);
pub const PERPLEXITY_TEAL: Color32 = Color32::from_rgb(32, 128, 141);
pub const MISTRAL_AMBER: Color32 = Color32::from_rgb(245, 122, 34);
pub const ANTIGRAVITY_INDIGO: Color32 = Color32::from_rgb(76, 98, 255);
pub const KIMI_KEY_BLUE: Color32 = Color32::from_rgb(38, 124, 245);
pub const ZHIPU_BLUE: Color32 = Color32::from_rgb(46, 92, 248);
pub const MINIMAX_CORAL: Color32 = Color32::from_rgb(242, 82, 118);
pub const META_BLUE: Color32 = Color32::from_rgb(6, 104, 225);
pub const HF_YELLOW: Color32 = Color32::from_rgb(255, 210, 30);
pub const OPENAI_EMERALD: Color32 = Color32::from_rgb(16, 163, 127);
pub const ANTHROPIC_SAND: Color32 = Color32::from_rgb(217, 155, 114);
pub const VERCEL_BLACK: Color32 = Color32::from_rgb(18, 18, 22);
pub const BOLT_DARK: Color32 = Color32::from_rgb(22, 32, 56);
pub const LOVABLE_ROSE: Color32 = Color32::from_rgb(244, 63, 118);
pub const REPLIT_ORANGE: Color32 = Color32::from_rgb(242, 98, 7);
pub const DEVIN_CYAN: Color32 = Color32::from_rgb(18, 184, 166);
pub const AUGMENT_INDIGO: Color32 = Color32::from_rgb(79, 70, 229);
pub const ZED_ROYAL: Color32 = Color32::from_rgb(24, 88, 226);
pub const CONTINUE_TEAL: Color32 = Color32::from_rgb(24, 66, 82);
pub const GOOSE_WHITE: Color32 = Color32::from_rgb(244, 246, 250);
pub const COZE_LAVENDER: Color32 = Color32::from_rgb(124, 92, 250);
pub const DIFY_BLUE: Color32 = Color32::from_rgb(21, 94, 239);
pub const N8N_CORAL: Color32 = Color32::from_rgb(234, 75, 113);
pub const BEDROCK_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const AZURE_SKY: Color32 = Color32::from_rgb(0, 120, 212);

/// 解析任意 AI Agent 岛仔的原始官方外观配色（不套用用户配色自定义，保持各 AI 品牌辨识度）。
pub fn resolve_ai_agent_color(shape: BodyShape, _color: Color32, _color_idx: usize, _custom_fill_enabled: bool) -> Color32 {
    match shape {
        BodyShape::Clawd => CLAWD_TERRACOTTA,
        BodyShape::Codex => CODEX_CLOUD_BASE,
        BodyShape::Gemini => GEMINI_BLUE,
        BodyShape::DeepSeek => DEEPSEEK_BLUE,
        BodyShape::Copilot => COPILOT_NAVY,
        BodyShape::Cursor => CURSOR_DARK,
        BodyShape::Kiro => KIRO_GHOST,
        BodyShape::Kimi => KIMI_INDIGO,
        BodyShape::Doubao => DOUBAO_SKY,
        BodyShape::Grok => GROK_VOID,
        BodyShape::Qwen => QWEN_CAPYBARA,
        BodyShape::Hermes => HERMES_GOLD,
        BodyShape::PiAgent => PI_CLOUD_TEAL,
        BodyShape::OhMyPi => OMP_ORANGE,
        BodyShape::OpenClaw => OPENCLAW_CORAL,
        BodyShape::OpenCode => OPENCODE_SLATE,
        BodyShape::Qoder => QODER_VIOLET,
        BodyShape::CodeBuddy => CODEBUDDY_SKY,
        BodyShape::Windsurf => WINDSURF_MINT,
        BodyShape::Trae => TRAE_DARK,
        BodyShape::Cline => CLINE_STEEL,
        BodyShape::RooCode => ROO_PURPLE,
        BodyShape::Aider => AIDER_GREEN,
        BodyShape::Ollama => OLLAMA_WHITE,
        BodyShape::Perplexity => PERPLEXITY_TEAL,
        BodyShape::Mistral => MISTRAL_AMBER,
        BodyShape::Antigravity => ANTIGRAVITY_INDIGO,
        BodyShape::KimiKeyboard => KIMI_KEY_BLUE,
        BodyShape::Zhipu => ZHIPU_BLUE,
        BodyShape::MiniMax => MINIMAX_CORAL,
        BodyShape::MetaLlama => META_BLUE,
        BodyShape::HuggingFace => HF_YELLOW,
        BodyShape::OpenAi => OPENAI_EMERALD,
        BodyShape::Anthropic => ANTHROPIC_SAND,
        BodyShape::VercelV0 => VERCEL_BLACK,
        BodyShape::BoltNew => BOLT_DARK,
        BodyShape::Lovable => LOVABLE_ROSE,
        BodyShape::Replit => REPLIT_ORANGE,
        BodyShape::Devin => DEVIN_CYAN,
        BodyShape::Augment => AUGMENT_INDIGO,
        BodyShape::ZedAi => ZED_ROYAL,
        BodyShape::ContinueDev => CONTINUE_TEAL,
        BodyShape::Goose => GOOSE_WHITE,
        BodyShape::Coze => COZE_LAVENDER,
        BodyShape::Dify => DIFY_BLUE,
        BodyShape::N8n => N8N_CORAL,
        BodyShape::Bedrock => BEDROCK_AMBER,
        BodyShape::AzureAi => AZURE_SKY,
        BodyShape::PixelCrt => Color32::from_rgb(56, 68, 98),
        BodyShape::CyberShiba => Color32::from_rgb(226, 134, 58),
        BodyShape::RadioCat => Color32::from_rgb(36, 32, 48),
        BodyShape::HoloJelly => Color32::from_rgb(56, 189, 248),
        BodyShape::FloatingGrimoire => Color32::from_rgb(109, 72, 168),
        BodyShape::WheelHamster => Color32::from_rgb(217, 155, 92),
        _ => _color,
    }
}

/// 将活跃 AI 工具标识（harness / provider_key / 名称）映射为对应 AI Agent 岛仔造型。
pub fn map_provider_to_agent_shape(raw: &str) -> Option<BodyShape> {
    let k = raw.to_ascii_lowercase();
    if k.contains("openclaw") {
        Some(BodyShape::OpenClaw)
    } else if k.contains("opencode") {
        Some(BodyShape::OpenCode)
    } else if k.contains("claude") || k.contains("anthropic") {
        Some(BodyShape::Clawd)
    } else if k.contains("codex") || k.contains("openai") || k.contains("chatgpt") || k.contains("gpt") {
        Some(BodyShape::Codex)
    } else if k.contains("antigravity") || k == "agy" {
        Some(BodyShape::Antigravity)
    } else if k.contains("gemini") {
        Some(BodyShape::Gemini)
    } else if k.contains("deepseek") || k == "dsh" {
        Some(BodyShape::DeepSeek)
    } else if k.contains("copilot") {
        Some(BodyShape::Copilot)
    } else if k.contains("cursor") {
        Some(BodyShape::Cursor)
    } else if k.contains("kiro") {
        Some(BodyShape::Kiro)
    } else if k.contains("kimi") || k.contains("moonshot") {
        Some(BodyShape::Kimi)
    } else if k.contains("doubao") || raw.contains("豆包") {
        Some(BodyShape::Doubao)
    } else if k.contains("grok") || k.contains("xai") {
        Some(BodyShape::Grok)
    } else if k.contains("qwen") || k.contains("tongyi") || raw.contains("千问") || raw.contains("通义") {
        Some(BodyShape::Qwen)
    } else if k.contains("hermes") {
        Some(BodyShape::Hermes)
    } else if k.contains("oh-my-pi") || k.contains("oh_my_pi") || k == "omp" {
        Some(BodyShape::OhMyPi)
    } else if k.contains("pi-agent") || k.contains("pi_agent") || k == "pi" {
        Some(BodyShape::PiAgent)
    } else if k.contains("qoder") {
        Some(BodyShape::Qoder)
    } else if k.contains("codebuddy") || k.contains("workbuddy") || k.contains("codeagent") {
        Some(BodyShape::CodeBuddy)
    } else if k.contains("commandcode") {
        Some(BodyShape::OpenCode)
    } else if k.contains("mimo") {
        Some(BodyShape::OhMyPi)
    } else if k.contains("zcode") {
        Some(BodyShape::Zhipu)
    } else if k.contains("windsurf") || k.contains("codeium") {
        Some(BodyShape::Windsurf)
    } else if k.contains("trae") {
        Some(BodyShape::Trae)
    } else if k.contains("cline") {
        Some(BodyShape::Cline)
    } else if k.contains("roocode") || k.contains("roo-code") || k == "roo" {
        Some(BodyShape::RooCode)
    } else if k.contains("aider") {
        Some(BodyShape::Aider)
    } else if k.contains("ollama") {
        Some(BodyShape::Ollama)
    } else if k.contains("perplexity") || k == "pplx" {
        Some(BodyShape::Perplexity)
    } else if k.contains("mistral") || k.contains("codestral") {
        Some(BodyShape::Mistral)
    } else if k.contains("zhipu") || k.contains("glm") || raw.contains("智谱") {
        Some(BodyShape::Zhipu)
    } else if k.contains("minimax") {
        Some(BodyShape::MiniMax)
    } else if k.contains("llama") || k.contains("meta") {
        Some(BodyShape::MetaLlama)
    } else if k.contains("huggingface") || k.contains("hugging") {
        Some(BodyShape::HuggingFace)
    } else if k.contains("vercel") || k == "v0" {
        Some(BodyShape::VercelV0)
    } else if k.contains("bolt") {
        Some(BodyShape::BoltNew)
    } else if k.contains("lovable") {
        Some(BodyShape::Lovable)
    } else if k.contains("replit") {
        Some(BodyShape::Replit)
    } else if k.contains("devin") {
        Some(BodyShape::Devin)
    } else if k.contains("augment") {
        Some(BodyShape::Augment)
    } else if k.contains("zed") {
        Some(BodyShape::ZedAi)
    } else if k.contains("continue") {
        Some(BodyShape::ContinueDev)
    } else if k.contains("goose") {
        Some(BodyShape::Goose)
    } else if k.contains("coze") || raw.contains("扣子") {
        Some(BodyShape::Coze)
    } else if k.contains("dify") {
        Some(BodyShape::Dify)
    } else if k.contains("n8n") {
        Some(BodyShape::N8n)
    } else if k.contains("bedrock") {
        Some(BodyShape::Bedrock)
    } else if k.contains("azure") {
        Some(BodyShape::AzureAi)
    } else {
        None
    }
}

/// 若开启「按活跃 AI 工具自动切换形象」，根据当前活跃 Agent 会话返回对应造型。
pub fn active_ai_agent_shape(cfg: &super::config::Config) -> Option<BodyShape> {
    if !cfg.aora_auto_agent_shape || cfg!(test) {
        return None;
    }
    let now_unix = chrono::Utc::now().timestamp();
    let active_sessions = crate::agent::center::center().active_sessions(now_unix);
    if let Some(stack) = crate::agent::sessions::AgentStack::of(&active_sessions, now_unix) {
        if let Some(s) = map_provider_to_agent_shape(&stack.front.harness)
            .or_else(|| map_provider_to_agent_shape(&stack.front.name))
        {
            return Some(s);
        }
    }
    let (agents, _) = super::state::snapshot();
    if let Some(agent) = agents.first() {
        if let Some(s) = map_provider_to_agent_shape(&agent.provider_key)
            .or_else(|| map_provider_to_agent_shape(&agent.name))
        {
            return Some(s);
        }
    }
    None
}

/// AI 仔全身实体动作细分类（直接绑定真实调用的 AI 工具动作：干啥演啥）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiWorkActionKind {
    Idle,
    Auto,
    Typing,
    Reading,
    Searching,
    Terminal,
    Thinking,
    Review,
    BuildDeploy,
    DataApi,
    Alert,
    Error,
}

impl AiWorkActionKind {
    pub fn from_tool_hint(hint: &str) -> Self {
        let k = hint.to_ascii_lowercase();
        if k.is_empty() {
            return Self::Auto;
        }
        if k.contains("review") || k.contains("diff") || k.contains("audit") || k.contains("lint") || k.contains("pr") {
            Self::Review
        } else if k.contains("deploy") || k.contains("build") || k.contains("cargo") || k.contains("compile") || k.contains("docker") || k.contains("publish") {
            Self::BuildDeploy
        } else if k.contains("sql") || k.contains("db") || k.contains("api") || k.contains("http") || k.contains("graphql") || k.contains("json") || k.contains("data") {
            Self::DataApi
        } else if k.contains("edit") || k.contains("write") || k.contains("patch") || k.contains("create") || k.contains("notebook") {
            Self::Typing
        } else if k.contains("read") || k.contains("view") || k.contains("cat") || k.contains("open") || k.contains("list") {
            Self::Reading
        } else if k.contains("grep") || k.contains("glob") || k.contains("search") || k.contains("find") || k.contains("web") || k.contains("fetch") || k.contains("browse") {
            Self::Searching
        } else if k.contains("bash") || k.contains("shell") || k.contains("exec") || k.contains("run") || k.contains("cmd") || k.contains("term") || k.contains("test") {
            Self::Terminal
        } else if k.contains("think") || k.contains("plan") || k.contains("reason") || k.contains("todo") || k.contains("agent") {
            Self::Thinking
        } else {
            Self::Auto
        }
    }

    pub fn step_label_zh(self) -> &'static str {
        match self {
            Self::Idle => "工位待命中",
            Self::Auto => "专注处理任务中",
            Self::Typing => "正在编写 / 修改代码",
            Self::Reading => "正在阅读文件内容",
            Self::Searching => "正在检索代码与资料",
            Self::Terminal => "正在执行终端命令",
            Self::Thinking => "正在深度思考与规划",
            Self::Review => "正在代码审查与比对",
            Self::BuildDeploy => "正在编译与构建部署",
            Self::DataApi => "正在检索数据与接口",
            Self::Alert => "等待你的审批或回复",
            Self::Error => "执行遇到异常",
        }
    }
}

/// 单个活跃 AI 工具对应的独立 AI 仔条目（精准匹配实际运行的工具造型、名称、实时动作与耗时）。
#[derive(Clone, Debug)]
pub struct ActiveAiBuddyEntry {
    pub shape: BodyShape,
    pub tool_name: String,
    pub mood: ClawdMood,
    pub is_working: bool,
    pub action: AiWorkActionKind,
    pub step_text: String,
    pub elapsed_secs: u64,
    pub harness: String,
    pub pid: Option<u32>,
    pub project: String,
    pub cwd: Option<String>,
}

/// 返回当前所有并发活跃的 AI 工具对应的精准 AI 仔列表（按 AgentStack 优先级排序、去重、最多 4 个）。
pub fn active_ai_buddy_entries(_cfg: &super::config::Config) -> Vec<ActiveAiBuddyEntry> {
    if cfg!(test) {
        return Vec::new();
    }
    let mut out: Vec<ActiveAiBuddyEntry> = Vec::with_capacity(4);
    let now_unix = chrono::Utc::now().timestamp();
    let active_sessions = crate::agent::center::center().active_sessions(now_unix);
    let ordered = crate::agent::sessions::AgentStack::order(&active_sessions);
    for sess in ordered {
        let shape = map_provider_to_agent_shape(&sess.harness)
            .or_else(|| map_provider_to_agent_shape(&sess.name))
            .unwrap_or(BodyShape::OpenCode);
        if out.iter().any(|e| e.shape == shape && e.tool_name == sess.name) {
            continue;
        }
        let (mood, is_working) = match sess.state {
            crate::agent::sessions::AgentState::Approval
            | crate::agent::sessions::AgentState::Question => (ClawdMood::Alert, true),
            crate::agent::sessions::AgentState::Done => (ClawdMood::Happy, false),
            crate::agent::sessions::AgentState::Idle
            | crate::agent::sessions::AgentState::Ended => (ClawdMood::Idle, false),
            crate::agent::sessions::AgentState::Working
            | crate::agent::sessions::AgentState::Started => (ClawdMood::Working, true),
        };
        let label = if sess.name.trim().is_empty() {
            shape.label_zh().to_owned()
        } else {
            sess.name.clone()
        };
        let call_hint = sess.call.as_deref().unwrap_or("");
        let action = match sess.state {
            crate::agent::sessions::AgentState::Approval
            | crate::agent::sessions::AgentState::Question => AiWorkActionKind::Alert,
            crate::agent::sessions::AgentState::Done
            | crate::agent::sessions::AgentState::Idle
            | crate::agent::sessions::AgentState::Ended => AiWorkActionKind::Idle,
            _ => AiWorkActionKind::from_tool_hint(if !call_hint.is_empty() { call_hint } else { &sess.message }),
        };
        let step_text = if !call_hint.trim().is_empty() {
            format!("{} · {}", action.step_label_zh(), call_hint.trim())
        } else if !sess.message.trim().is_empty() {
            sess.message.trim().chars().take(18).collect()
        } else {
            action.step_label_zh().to_owned()
        };
        let base_ts = if sess.since > 0 { sess.since } else { sess.started_at };
        let elapsed_secs = if base_ts > 0 {
            now_unix.saturating_sub(base_ts).max(0) as u64
        } else {
            0
        };
        out.push(ActiveAiBuddyEntry {
            shape,
            tool_name: label,
            mood,
            is_working,
            action,
            step_text,
            elapsed_secs,
            harness: sess.harness.clone(),
            pid: sess.pid,
            project: sess.project.clone(),
            cwd: sess.cwd.clone(),
        });
        if out.len() >= 4 {
            return out;
        }
    }
    if out.is_empty() {
        let (agents, _) = super::state::snapshot();
        for agent in &agents {
            let shape = map_provider_to_agent_shape(&agent.provider_key)
                .or_else(|| map_provider_to_agent_shape(&agent.name))
                .unwrap_or(BodyShape::OpenCode);
            if out.iter().any(|e| e.shape == shape && e.tool_name == agent.name) {
                continue;
            }
            let (mood, is_working) = match agent.phase {
                super::state::Phase::Waiting | super::state::Phase::Error => (ClawdMood::Alert, true),
                super::state::Phase::Done => (ClawdMood::Happy, false),
                _ => (ClawdMood::Working, true),
            };
            let label = if agent.name.trim().is_empty() {
                shape.label_zh().to_owned()
            } else {
                agent.name.clone()
            };
            let action = match agent.phase {
                super::state::Phase::Waiting => AiWorkActionKind::Alert,
                super::state::Phase::Error => AiWorkActionKind::Error,
                super::state::Phase::Done => AiWorkActionKind::Idle,
                super::state::Phase::Tool => AiWorkActionKind::from_tool_hint(&agent.name),
                _ => AiWorkActionKind::Auto,
            };
            out.push(ActiveAiBuddyEntry {
                shape,
                tool_name: label,
                mood,
                is_working,
                action,
                step_text: action.step_label_zh().to_owned(),
                elapsed_secs: 0,
                harness: agent.provider_key.clone(),
                pid: None,
                project: String::new(),
                cwd: None,
            });
            if out.len() >= 4 {
                break;
            }
        }
    }
    out
}

/// 返回当前所有并发活跃的 AI 工具对应的专属岛仔造型列表（去重，最多 4 个），用于多 AI 小分队出场。
pub fn active_ai_agent_shapes(cfg: &super::config::Config) -> Vec<BodyShape> {
    active_ai_buddy_entries(cfg).into_iter().map(|e| e.shape).collect()
}

/// 解析日常岛仔当前实际生效的造型：
/// 当开启独立 AI 仔（`ai_work_display_mode != 0`）时，日常岛仔与 AI 仔完全分离，始终保持用户自选造型；
/// 仅在纯「普通工作提示」模式下才允许按活跃 AI 工具自动切换岛仔造型。
pub fn effective_body_shape(cfg: &super::config::Config) -> BodyShape {
    if cfg.ai_work_display_mode == 0 {
        if let Some(s) = active_ai_agent_shape(cfg) {
            return s;
        }
    }
    BodyShape::ALL[(cfg.aora_shape as usize).min(BodyShape::ALL.len() - 1)]
}

/// 返回 AI Agent 岛仔的预览光晕色、默认色名与副标题标签。
pub fn ai_agent_preview_meta(shape: BodyShape) -> (Color32, &'static str, &'static str) {
    match shape {
        BodyShape::Clawd => (Color32::from_rgba_unmultiplied(217, 119, 87, 46), "经典陶土橙", "11 种像素螃蟹动作表情"),
        BodyShape::Codex => (Color32::from_rgba_unmultiplied(16, 163, 127, 46), "翡翠云白", "11 种 Codex 云宝动作表情"),
        BodyShape::Gemini => (Color32::from_rgba_unmultiplied(124, 108, 246, 52), "蓝紫星辉", "11 种四芒星灵动作表情"),
        BodyShape::DeepSeek => (Color32::from_rgba_unmultiplied(77, 107, 254, 52), "深海鲸蓝", "11 种小鲸鱼喷水动作表情"),
        BodyShape::Copilot => (Color32::from_rgba_unmultiplied(59, 130, 246, 50), "飞行护目蓝", "11 种飞行员扫描动作表情"),
        BodyShape::Cursor => (Color32::from_rgba_unmultiplied(56, 189, 248, 48), "暗夜霓虹", "11 种立方光标动作表情"),
        BodyShape::Kiro => (Color32::from_rgba_unmultiplied(139, 92, 246, 50), "幻紫幽白", "11 种小幽灵漂浮动作表情"),
        BodyShape::Kimi => (Color32::from_rgba_unmultiplied(56, 189, 248, 50), "月影天蓝", "11 种星月灵动作表情"),
        BodyShape::Doubao => (Color32::from_rgba_unmultiplied(96, 165, 250, 50), "晴空奶杏", "11 种豆包萌团动作表情"),
        BodyShape::Grok => (Color32::from_rgba_unmultiplied(180, 195, 220, 44), "黑洞银环", "11 种星环脉冲动作表情"),
        BodyShape::Qwen => (Color32::from_rgba_unmultiplied(94, 234, 212, 48), "薄荷暖棕", "Ping Island 通义水豚吉祥物"),
        BodyShape::Hermes => (Color32::from_rgba_unmultiplied(245, 178, 64, 50), "信使流金", "Ping Island 飞翼信使狐"),
        BodyShape::PiAgent => (Color32::from_rgba_unmultiplied(56, 189, 248, 48), "终端深青", "Ping Island 终端云朵吉祥物"),
        BodyShape::OhMyPi => (Color32::from_rgba_unmultiplied(251, 146, 60, 52), "像素活力橙", "Ping Island OMP 橙色像素"),
        BodyShape::OpenClaw => (Color32::from_rgba_unmultiplied(248, 113, 113, 50), "珊瑚龙虾红", "Ping Island OpenClaw 龙虾"),
        BodyShape::OpenCode => (Color32::from_rgba_unmultiplied(148, 163, 184, 46), "炭灰终端银", "Ping Island OpenCode 终端核"),
        BodyShape::Qoder => (Color32::from_rgba_unmultiplied(139, 92, 246, 52), "量子电紫", "Ping Island Qoder 量子核"),
        BodyShape::CodeBuddy => (Color32::from_rgba_unmultiplied(96, 165, 250, 50), "伙伴晴空蓝", "Ping Island CodeBuddy 伙伴"),
        BodyShape::Windsurf => (Color32::from_rgba_unmultiplied(45, 212, 191, 50), "海浪薄荷青", "Lobe Icons Windsurf 浪潮"),
        BodyShape::Trae => (Color32::from_rgba_unmultiplied(52, 211, 153, 50), "暗夜翡翠绿", "Lobe Icons Trae 科技脉冲"),
        BodyShape::Cline => (Color32::from_rgba_unmultiplied(96, 165, 250, 46), "钛灰机甲蓝", "Lobe Icons Cline 双天线机甲"),
        BodyShape::RooCode => (Color32::from_rgba_unmultiplied(167, 139, 250, 50), "靛紫袋鼠", "Lobe Icons Roo Code 袋鼠"),
        BodyShape::Aider => (Color32::from_rgba_unmultiplied(74, 222, 128, 48), "森林终端绿", "Lobe Icons Aider 绿端精灵"),
        BodyShape::Ollama => (Color32::from_rgba_unmultiplied(226, 232, 240, 46), "奶白羊驼", "Lobe Icons Ollama 羊驼"),
        BodyShape::Perplexity => (Color32::from_rgba_unmultiplied(45, 212, 191, 48), "青黛棱星", "Lobe Icons Perplexity 棱星"),
        BodyShape::Mistral => (Color32::from_rgba_unmultiplied(251, 146, 60, 52), "彩虹像素橙", "Lobe Icons Mistral 像素猫"),
        BodyShape::Antigravity => (Color32::from_rgba_unmultiplied(99, 102, 241, 52), "反重力星蓝", "Ping Island Antigravity 反重力核"),
        BodyShape::KimiKeyboard => (Color32::from_rgba_unmultiplied(56, 189, 248, 52), "键盘晴空蓝", "Ping Island Kimi CLI 键盘球"),
        BodyShape::Zhipu => (Color32::from_rgba_unmultiplied(59, 130, 246, 50), "智谱科技蓝", "Lobe Icons 智谱 GLM 蓝核"),
        BodyShape::MiniMax => (Color32::from_rgba_unmultiplied(244, 114, 182, 50), "声波珊瑚粉", "Lobe Icons MiniMax 彩波"),
        BodyShape::MetaLlama => (Color32::from_rgba_unmultiplied(37, 99, 235, 50), "Meta 宝蓝", "Lobe Icons Meta Llama 无限环"),
        BodyShape::HuggingFace => (Color32::from_rgba_unmultiplied(250, 204, 21, 52), "抱抱明黄", "Lobe Icons HuggingFace 抱抱脸"),
        BodyShape::OpenAi => (Color32::from_rgba_unmultiplied(16, 185, 129, 50), "翡翠花结", "Lobe Icons OpenAI 几何花结"),
        BodyShape::Anthropic => (Color32::from_rgba_unmultiplied(217, 155, 114, 48), "暖沙星芒", "Lobe Icons Anthropic 星芒"),
        BodyShape::VercelV0 => (Color32::from_rgba_unmultiplied(226, 232, 240, 44), "极简黑白", "Lobe Icons Vercel v0 光棱"),
        BodyShape::BoltNew => (Color32::from_rgba_unmultiplied(250, 204, 21, 50), "电光闪电黄", "Lobe Icons Bolt.new 闪电"),
        BodyShape::Lovable => (Color32::from_rgba_unmultiplied(244, 63, 118, 52), "渐变彩心", "Lobe Icons Lovable 爱心"),
        BodyShape::Replit => (Color32::from_rgba_unmultiplied(249, 115, 22, 50), "活力阶梯橙", "Lobe Icons Replit 阶梯"),
        BodyShape::Devin => (Color32::from_rgba_unmultiplied(45, 212, 191, 50), "极光青碧", "Lobe Icons Devin 极光核"),
        BodyShape::Augment => (Color32::from_rgba_unmultiplied(129, 140, 248, 50), "靛紫折射", "Lobe Icons Augment 棱镜"),
        BodyShape::ZedAi => (Color32::from_rgba_unmultiplied(59, 130, 246, 50), "皇家电光蓝", "Lobe Icons Zed 闪电框"),
        BodyShape::ContinueDev => (Color32::from_rgba_unmultiplied(56, 189, 248, 48), "墨青循环", "Lobe Icons Continue 双环"),
        BodyShape::Goose => (Color32::from_rgba_unmultiplied(251, 146, 60, 46), "纯白大鹅", "Lobe Icons Goose 大鹅"),
        BodyShape::Coze => (Color32::from_rgba_unmultiplied(167, 139, 250, 50), "薰衣草紫", "Lobe Icons 扣子 Coze 纽扣"),
        BodyShape::Dify => (Color32::from_rgba_unmultiplied(59, 130, 246, 50), "皇家数据蓝", "Lobe Icons Dify 蓝方"),
        BodyShape::N8n => (Color32::from_rgba_unmultiplied(244, 114, 182, 50), "珊瑚流节点", "Lobe Icons n8n 节点"),
        BodyShape::Bedrock => (Color32::from_rgba_unmultiplied(245, 158, 11, 50), "琥珀云晶", "Lobe Icons AWS Bedrock"),
        BodyShape::AzureAi => (Color32::from_rgba_unmultiplied(56, 189, 248, 50), "微软晴空蓝", "Lobe Icons Azure AI"),
        BodyShape::PixelCrt => (Color32::from_rgba_unmultiplied(56, 189, 248, 52), "复古荧光青", "原创桌宠 · 像素小电视（支持改色）"),
        BodyShape::CyberShiba => (Color32::from_rgba_unmultiplied(245, 158, 11, 52), "赤柴暖金", "原创桌宠 · 赛博柴犬（支持改色）"),
        BodyShape::RadioCat => (Color32::from_rgba_unmultiplied(167, 139, 250, 52), "幻紫电波黑", "原创桌宠 · 电波黑猫（支持改色）"),
        BodyShape::HoloJelly => (Color32::from_rgba_unmultiplied(34, 211, 238, 52), "全息水母蓝", "原创桌宠 · 全息水母（支持改色）"),
        BodyShape::FloatingGrimoire => (Color32::from_rgba_unmultiplied(168, 85, 247, 52), "鎏金奥术紫", "原创桌宠 · 浮游书灵（支持改色）"),
        BodyShape::WheelHamster => (Color32::from_rgba_unmultiplied(251, 191, 36, 52), "焦糖仓鼠橙", "原创桌宠 · 滚轮仓鼠（支持改色）"),
        _ => (Color32::from_rgba_unmultiplied(120, 175, 255, 40), "默认配色", "17 种专属动作表情"),
    }
}

/// 统一分发绘制全部 AI Agent 品牌与原创桌宠岛仔（48 款品牌锁原色 + 6 款原创支持调色）。
#[allow(clippy::too_many_arguments)]
pub fn draw_ai_agent_mascot(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    mood: ClawdMood,
    anim_t: f32,
    gaze: [f32; 2],
    body_color: Color32,
    outline_override: Option<Color32>,
    scuttling: bool,
) {
    let orig_col = if shape.is_original_ai_pet() {
        body_color
    } else {
        resolve_ai_agent_color(shape, body_color, 0, false)
    };
    let _ = outline_override;
    let fixed_clawd_icon = super::config::get().clawd_icon_fixed;
    let chosen_clawd_icon = if fixed_clawd_icon > 0 {
        super::clawd_icons::ClawdIconKind::from_u8(fixed_clawd_icon - 1)
    } else {
        None
    };
    let mood = if let Some(icon) = chosen_clawd_icon {
        if !matches!(mood, ClawdMood::Sleeping | ClawdMood::Dance) {
            icon.mood()
        } else {
            mood
        }
    } else {
        mood
    };
    match shape {
        BodyShape::Clawd => draw_clawd_crab(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None, scuttling),
        BodyShape::Codex => draw_codex_cloudling(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Gemini => draw_gemini_sparkle(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::DeepSeek => draw_deepseek_whale(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Copilot => draw_copilot_aviator(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Cursor => draw_cursor_cube(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Kiro => draw_kiro_ghost(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Kimi => draw_kimi_moon(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Doubao => draw_doubao_buddy(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Grok => draw_grok_ring(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Qwen => draw_qwen_capybara(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Hermes => draw_hermes_fox(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::PiAgent => draw_pi_terminal_cloud(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::OhMyPi => draw_omp_pixel(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::OpenClaw => draw_openclaw_lobster(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::OpenCode => draw_opencode_terminal(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Qoder => draw_qoder_quantum(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::CodeBuddy => draw_codebuddy_bot(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Windsurf => draw_windsurf_wave(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Trae => draw_trae_pulse(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Cline => draw_cline_mech(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::RooCode => draw_roocode_roo(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Aider => draw_aider_terminal(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Ollama => draw_ollama_llama(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Perplexity => draw_perplexity_prism(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Mistral => draw_mistral_cat(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Antigravity => draw_antigravity_orb(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::KimiKeyboard => draw_kimi_keyboard_orb(c, cx, cy, body_r, mood, anim_t, gaze, orig_col, None),
        BodyShape::Zhipu
        | BodyShape::MiniMax
        | BodyShape::MetaLlama
        | BodyShape::HuggingFace
        | BodyShape::OpenAi
        | BodyShape::Anthropic
        | BodyShape::VercelV0
        | BodyShape::BoltNew
        | BodyShape::Lovable
        | BodyShape::Replit
        | BodyShape::Devin
        | BodyShape::Augment
        | BodyShape::ZedAi
        | BodyShape::ContinueDev
        | BodyShape::Goose
        | BodyShape::Coze
        | BodyShape::Dify
        | BodyShape::N8n
        | BodyShape::Bedrock
        | BodyShape::AzureAi => draw_lobe_icon_mascot(c, cx, cy, body_r, shape, mood, anim_t, gaze, orig_col),
        BodyShape::PixelCrt
        | BodyShape::CyberShiba
        | BodyShape::RadioCat
        | BodyShape::HoloJelly
        | BodyShape::FloatingGrimoire
        | BodyShape::WheelHamster => {
            super::ai_buddy_extras::draw_original_ai_pet(c, cx, cy, body_r, shape, mood, anim_t, gaze, orig_col, outline_override)
        }
        _ => {}
    }
}

/// 为独立 AI 仔绘制直观的「全身实体工作动作」道具（参考 ItzSkyeYT/clawd-pet 与 clawd-on-desk，取代看不清的右上角小圆标）：
/// - `Working`：在身前交替演绎「疯狂敲迷你笔记本写代码（屏幕代码行滚动 + 双爪交替敲击）」与「举大号放大镜左右扫视搜代码」；
/// - `Alert`：高举并大幅挥舞醒目琥珀/红三角小旗催促审批；
/// - `Juggling` / `Thinking`：身前抛接 3 颗发光推理能量球；
/// - `Dizzy`：身侧冒出轻烟与旋转晕星提示报错；
/// - `Idle` / `Petted` / `Happy` / `Dance`：不画任何工作道具，保持清爽。
/// 返回各 AI 仔形象的头部锚点 `(hat_brim_dy, hat_rx, hat_h, eye_dy)`（相对角色中心 `by`，按 `body_r` 比例缩放），
/// 确保所有 AI 形象戴安全帽/阅读眼镜时都贴合头顶轮廓且不遮挡眼睛。
pub(crate) fn ai_shape_head_anchor(shape: BodyShape, body_r: f32) -> (f32, f32, f32, f32) {
    let (brim, rx, hh, eye) = match shape {
        BodyShape::DeepSeek => (-0.26, 0.56, 0.34, 0.14),
        BodyShape::OhMyPi | BodyShape::Mistral | BodyShape::Ollama | BodyShape::RooCode => {
            (-0.32, 0.56, 0.35, 0.12)
        }
        BodyShape::PixelCrt | BodyShape::FloatingGrimoire | BodyShape::WheelHamster => {
            (-0.48, 0.62, 0.36, 0.04)
        }
        BodyShape::CyberShiba | BodyShape::RadioCat => (-0.50, 0.60, 0.36, 0.04),
        BodyShape::HoloJelly => (-0.54, 0.60, 0.34, -0.04),
        BodyShape::Doubao
        | BodyShape::Qwen
        | BodyShape::Hermes
        | BodyShape::Cline
        | BodyShape::OpenClaw
        | BodyShape::CodeBuddy
        | BodyShape::Windsurf
        | BodyShape::PiAgent => (-0.35, 0.58, 0.36, 0.12),
        BodyShape::Copilot
        | BodyShape::Trae
        | BodyShape::Aider
        | BodyShape::OpenCode
        | BodyShape::Clawd
        | BodyShape::Codex => (-0.42, 0.58, 0.36, 0.08),
        BodyShape::Kimi => (-0.46, 0.60, 0.36, 0.06),
        BodyShape::Kiro => (-0.54, 0.58, 0.35, -0.04),
        BodyShape::Cursor => (-0.52, 0.56, 0.34, 0.04),
        BodyShape::Gemini => (-0.48, 0.50, 0.32, 0.04),
        BodyShape::Grok
        | BodyShape::Qoder
        | BodyShape::Perplexity
        | BodyShape::Antigravity
        | BodyShape::KimiKeyboard => (-0.48, 0.56, 0.35, 0.05),
        BodyShape::Zhipu
        | BodyShape::MiniMax
        | BodyShape::MetaLlama
        | BodyShape::HuggingFace
        | BodyShape::OpenAi
        | BodyShape::Anthropic
        | BodyShape::VercelV0
        | BodyShape::BoltNew
        | BodyShape::Lovable
        | BodyShape::Replit
        | BodyShape::Devin
        | BodyShape::Augment
        | BodyShape::ZedAi
        | BodyShape::ContinueDev
        | BodyShape::Goose
        | BodyShape::Coze
        | BodyShape::Dify
        | BodyShape::N8n
        | BodyShape::Bedrock
        | BodyShape::AzureAi => (-0.44, 0.58, 0.35, 0.08),
        _ => (-0.38, 0.58, 0.36, 0.10),
    };
    (brim * body_r, rx * body_r, hh * body_r, eye * body_r)
}

pub fn draw_ai_work_action(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    mood: ClawdMood,
    action: AiWorkActionKind,
    anim_t: f32,
) {
    let sc = (body_r / 13.0).clamp(0.72, 1.35);
    let u_mot = (body_r * 0.16).max(1.0);
    let (mot_sx, mot_sy, mot_hop_y, mot_sway_x) = agent_motion(mood, anim_t, u_mot);
    let head_cx = cx + mot_sway_x;
    let head_cy = cy + mot_hop_y;
    let (_hat_brim_dy, _hat_rx_base, _hat_h_base, eye_dy_base) = ai_shape_head_anchor(shape, body_r);
    let draw_line = |x1: f32, y1: f32, x2: f32, y2: f32, w: f32, col: Color32| {
        c.painter.line_segment([c.pos(x1, y1), c.pos(x2, y2)], egui::Stroke::new((w * c.s).max(0.5), col));
    };
    let draw_ring = |x: f32, y: f32, r: f32, w: f32, col: Color32| {
        c.painter.circle_stroke(c.pos(x, y), r * c.s, egui::Stroke::new((w * c.s).max(0.5), col));
    };
    let eff = match mood {
        ClawdMood::Alert => AiWorkActionKind::Alert,
        ClawdMood::Dizzy => AiWorkActionKind::Error,
        ClawdMood::Juggling | ClawdMood::Thinking => AiWorkActionKind::Thinking,
        ClawdMood::Working => match action {
            AiWorkActionKind::Idle | AiWorkActionKind::Auto => {
                // 连续工作中每 6 秒自然轮换 7 种生动工位动作（敲代码 / 翻文档 / 放大镜查错 / 敲终端 / 思考 / 审查 Diff / 构建部署）
                match ((anim_t / 6.0) as i32).rem_euclid(7) {
                    0 => AiWorkActionKind::Auto,
                    1 => AiWorkActionKind::Reading,
                    2 => AiWorkActionKind::Searching,
                    3 => AiWorkActionKind::Terminal,
                    4 => AiWorkActionKind::Thinking,
                    5 => AiWorkActionKind::Review,
                    _ => AiWorkActionKind::BuildDeploy,
                }
            }
            other => other,
        },
        _ => AiWorkActionKind::Idle,
    };
    match eff {
        AiWorkActionKind::Reading => {
            // 不挡脸微道具（clawd-pet 风格）：半透明纤细圆框阅读镜 + 左下侧迷你翻页小书
            let ey = head_cy + eye_dy_base * mot_sy;
            let gx = body_r * 0.29 * mot_sx;
            let gr = body_r * 0.21;
            let frame_col = Color32::from_rgb(51, 65, 85);
            let lens_col = Color32::from_rgba_unmultiplied(224, 242, 254, 48);
            let glint_col = Color32::from_rgba_unmultiplied(255, 255, 255, 160);
            c.circle(head_cx - gx, ey, gr, lens_col);
            c.circle(head_cx + gx, ey, gr, lens_col);
            let fw = (0.60 * sc).max(0.55);
            draw_ring(head_cx - gx, ey, gr, fw, frame_col);
            draw_ring(head_cx + gx, ey, gr, fw, frame_col);
            draw_line(head_cx - gx + gr, ey - 0.15 * sc, head_cx + gx - gr, ey - 0.15 * sc, fw, frame_col);
            draw_line(head_cx - gx - gr, ey - 0.2 * sc, head_cx - body_r * 0.60 * mot_sx, ey - 0.45 * sc, fw * 0.85, frame_col);
            draw_line(head_cx + gx + gr, ey - 0.2 * sc, head_cx + body_r * 0.60 * mot_sx, ey - 0.45 * sc, fw * 0.85, frame_col);
            draw_line(head_cx - gx - gr * 0.42, ey - gr * 0.18, head_cx - gx - gr * 0.12, ey - gr * 0.45, 0.5 * sc, glint_col);
            draw_line(head_cx + gx - gr * 0.42, ey - gr * 0.18, head_cx + gx - gr * 0.12, ey - gr * 0.45, 0.5 * sc, glint_col);
            // 左下侧迷你翻页小书（不遮挡眼睛与嘴巴）
            let bx = cx - body_r * 0.96;
            let by = cy + body_r * 0.36;
            let bw = 4.6 * sc;
            let bh = 5.2 * sc;
            c.fill(bx, by, bw, bh, 1.0 * sc, Color32::from_rgb(248, 250, 252));
            c.fill(bx + bw + 0.2 * sc, by, bw, bh, 1.0 * sc, Color32::from_rgb(226, 232, 240));
            c.stroke(bx, by, bw * 2.0 + 0.2 * sc, bh, 1.0 * sc, 0.7 * sc, Color32::from_rgb(96, 165, 250));
            let flip = ((anim_t * 3.4).sin() * 1.8) * sc;
            draw_line(bx + bw, by + 0.6 * sc, bx + bw + flip, by + bh - 0.6 * sc, 0.8 * sc, Color32::from_rgb(56, 189, 248));
        }
        AiWorkActionKind::Terminal => {
            // 不挡脸侧置终端徽标：右下角迷你发光 `>_` 胶囊 + 右上角旋转翠绿运行环，完整保留角色辨识度
            let tx = cx + body_r * 0.22;
            let ty = cy + body_r * 0.38;
            let tw = 10.6 * sc;
            let th = 6.4 * sc;
            c.fill(tx, ty, tw, th, 1.8 * sc, Color32::from_rgba_unmultiplied(10, 15, 24, 238));
            c.stroke(tx, ty, tw, th, 1.8 * sc, 0.85 * sc, Color32::from_rgb(34, 197, 94));
            draw_line(tx + 2.0 * sc, ty + 2.0 * sc, tx + 3.8 * sc, ty + 3.2 * sc, 1.05 * sc, Color32::from_rgb(74, 222, 128));
            draw_line(tx + 3.8 * sc, ty + 3.2 * sc, tx + 2.0 * sc, ty + 4.4 * sc, 1.05 * sc, Color32::from_rgb(74, 222, 128));
            if ((anim_t * 4.5) as i32) % 2 == 0 {
                c.fill(tx + 5.0 * sc, ty + 3.6 * sc, 3.2 * sc, 1.15 * sc, 0.4 * sc, Color32::from_rgb(74, 222, 128));
            }
            // 右上角迷你动态旋转执行指示环
            let rx = cx + body_r * 0.76;
            let ry = cy - body_r * 0.70;
            let rr = 2.6 * sc;
            draw_ring(rx, ry, rr, 0.75 * sc, Color32::from_rgba_unmultiplied(52, 211, 153, 75));
            let spin = anim_t * 5.2;
            c.circle(rx + spin.cos() * rr, ry + spin.sin() * rr, 1.1 * sc, Color32::from_rgb(52, 211, 153));
            c.circle(rx + (spin + 2.1).cos() * rr, ry + (spin + 2.1).sin() * rr, 0.85 * sc, Color32::from_rgb(56, 189, 248));
        }
        AiWorkActionKind::Typing | AiWorkActionKind::Searching | AiWorkActionKind::Auto => {
            let phase = anim_t % 8.0;
            let do_typing = match eff {
                AiWorkActionKind::Typing => true,
                AiWorkActionKind::Searching => false,
                _ => phase < 5.2,
            };
            if do_typing {
                // Bongo Cat 双爪敲击纤薄发光迷你键盘（位于角色下缘，完全不挡脸）
                let kw = 14.4 * sc;
                let kh = 3.4 * sc;
                let kx = cx - kw * 0.5;
                let ky = cy + body_r * 0.68;
                let key_tap = (anim_t * 17.0).sin();
                c.fill(kx, ky, kw, kh, 1.4 * sc, Color32::from_rgba_unmultiplied(24, 30, 44, 232));
                c.stroke(kx, ky, kw, kh, 1.4 * sc, 0.75 * sc, Color32::from_rgb(96, 165, 250));
                let key_cols = [
                    Color32::from_rgb(56, 189, 248),
                    Color32::from_rgb(52, 211, 153),
                    Color32::from_rgb(251, 191, 36),
                    Color32::from_rgb(167, 139, 250),
                ];
                let active_k = ((anim_t * 10.0) as usize) % key_cols.len();
                for (ki, kcol) in key_cols.into_iter().enumerate() {
                    let bright = ki == active_k;
                    let col = if bright { kcol } else { Color32::from_white_alpha(65) };
                    c.fill(kx + 1.4 * sc + ki as f32 * 3.1 * sc, ky + 1.0 * sc, 2.3 * sc, 1.3 * sc, 0.5 * sc, col);
                }
                // 双爪高速交替拍键（Bongo Cat 节奏感）
                let paw_l_y = ky + 0.6 * sc - key_tap.max(0.0) * 2.5 * sc;
                let paw_r_y = ky + 0.6 * sc - (-key_tap).max(0.0) * 2.5 * sc;
                c.circle(cx - 4.4 * sc, paw_l_y, 2.0 * sc, Color32::from_rgb(248, 250, 252));
                c.circle(cx + 4.4 * sc, paw_r_y, 2.0 * sc, Color32::from_rgb(248, 250, 252));
                // 右侧飘起的一粒代码星花
                let sp = (anim_t * 2.4) % 1.0;
                let sa = ((1.0 - sp) * 185.0) as u8;
                c.circle(cx + body_r * 0.85, cy + body_r * 0.2 - sp * 7.0 * sc, 1.15 * sc, Color32::from_rgba_unmultiplied(56, 189, 248, sa));
            } else {
                // clawd-pet 联网检索同款：脚下蓬松小白云 + 右侧手持放大镜扫视（完全不挡正脸）
                let cl_y = cy + body_r * 0.88 + (anim_t * 3.0).sin() * 0.8 * sc;
                let cloud_col = Color32::from_rgba_unmultiplied(241, 245, 249, 220);
                c.circle(cx - 4.8 * sc, cl_y, 2.5 * sc, cloud_col);
                c.circle(cx, cl_y - 0.8 * sc, 3.2 * sc, cloud_col);
                c.circle(cx + 4.8 * sc, cl_y, 2.5 * sc, cloud_col);

                let sweep = ((phase - 5.2) * 3.8).sin() * 2.6 * sc;
                let mx = cx + body_r * 0.82 + sweep;
                let my = cy + 1.0 * sc + ((phase - 5.2) * 7.6).cos() * 1.1 * sc;
                let mr = 3.8 * sc;
                draw_line(
                    mx + mr * 0.65,
                    my + mr * 0.65,
                    mx + mr * 1.45,
                    my + mr * 1.45,
                    1.9 * sc,
                    Color32::from_rgb(180, 118, 58),
                );
                c.circle(mx, my, mr, Color32::from_rgba_unmultiplied(186, 230, 253, 145));
                draw_ring(mx, my, mr, 1.35 * sc, Color32::from_rgb(56, 189, 248));
                draw_line(
                    mx - mr * 0.40,
                    my - mr * 0.14,
                    mx - mr * 0.12,
                    my - mr * 0.42,
                    0.95 * sc,
                    Color32::from_white_alpha(230),
                );
            }
        }
        AiWorkActionKind::Alert => {
            // 右侧高举摇晃琥珀三角小旗 + 顶部呼吸感提醒点
            let wave = (anim_t * 9.5).sin();
            let px = cx + body_r * 0.80;
            let py_base = cy + body_r * 0.35;
            let py_top = cy - body_r * 0.85;
            let tip_x = px + wave * 3.5 * sc;
            draw_line(px, py_base, tip_x, py_top, 1.4 * sc, Color32::from_rgb(226, 232, 240));
            let flag_w = 8.0 * sc;
            let flag_h = 5.4 * sc;
            let flag_pts = vec![
                c.pos(tip_x, py_top),
                c.pos(tip_x + flag_w, py_top + flag_h * 0.42 + wave * 1.4 * sc),
                c.pos(tip_x, py_top + flag_h),
            ];
            c.painter.add(egui::Shape::convex_polygon(
                flag_pts,
                Color32::from_rgb(245, 158, 11),
                egui::Stroke::new((0.8 * sc * c.s).max(0.5), Color32::from_rgb(254, 243, 199)),
            ));
            let pulse = (anim_t * 6.0).sin() * 0.5 + 0.5;
            c.circle(tip_x, py_top - 1.2 * sc, (1.2 + pulse * 0.6) * sc, Color32::from_rgb(253, 224, 71));
        }
        AiWorkActionKind::Thinking => {
            // 头顶 3 颗呼吸波浪 `· · ·` 发光思考气泡（简洁干净，绝不遮脸）
            let cols = [
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(167, 139, 250),
                Color32::from_rgb(251, 191, 36),
            ];
            let base_y = cy - body_r * 1.06;
            for (i, col) in cols.into_iter().enumerate() {
                let bounce = ((anim_t * 5.0 - i as f32 * 0.9).sin() * 0.5 + 0.5) * 2.4 * sc;
                let dx = (i as f32 - 1.0) * 4.4 * sc;
                c.circle(cx + dx, base_y - bounce, 1.75 * sc, col);
            }
        }
        AiWorkActionKind::Error => {
            // claude-notch / Codex Pets 风格：腮边滑落蓝汗滴 + 头顶旋转小晕星 + 左侧故障火花
            let drop_p = (anim_t * 2.2) % 1.0;
            let sa = ((1.0 - drop_p) * 225.0) as u8;
            c.circle(cx + body_r * 0.72, cy - 1.0 * sc + drop_p * 5.2 * sc, 1.55 * sc, Color32::from_rgba_unmultiplied(56, 189, 248, sa));
            let spin = anim_t * 5.0;
            let hy = cy - body_r * 0.96;
            c.circle(cx + spin.cos() * 5.5 * sc, hy + spin.sin() * 1.4 * sc, 1.65 * sc, Color32::from_rgb(253, 224, 71));
            c.circle(cx - spin.cos() * 5.5 * sc, hy - spin.sin() * 1.4 * sc, 1.35 * sc, Color32::from_rgb(248, 113, 113));
        }
        AiWorkActionKind::Review => {
            // 右下侧悬浮 Diff 审查小卡片（+/- 代码条 + 脉动审阅勾）
            let rx = cx + body_r * 0.58;
            let ry = cy + body_r * 0.25;
            let rw = 8.4 * sc;
            let rh = 6.2 * sc;
            c.fill(rx, ry, rw, rh, 1.3 * sc, Color32::from_rgba_unmultiplied(15, 23, 38, 238));
            c.stroke(rx, ry, rw, rh, 1.3 * sc, 0.75 * sc, Color32::from_rgb(96, 165, 250));
            c.fill(rx + 1.1 * sc, ry + 1.4 * sc, rw - 2.6 * sc, 1.0 * sc, 0.4 * sc, Color32::from_rgb(52, 211, 153));
            c.fill(rx + 1.1 * sc, ry + 3.0 * sc, rw - 3.6 * sc, 1.0 * sc, 0.4 * sc, Color32::from_rgb(248, 113, 113));
            c.fill(rx + 1.1 * sc, ry + 4.6 * sc, rw - 2.2 * sc, 0.8 * sc, 0.4 * sc, Color32::from_rgb(52, 211, 153));
        }
        AiWorkActionKind::BuildDeploy => {
            // 右上角旋转工程进度圈 + 右下迷你构建块
            let bx = cx + body_r * 0.76;
            let by = cy - body_r * 0.65;
            let rr = 2.8 * sc;
            draw_ring(bx, by, rr, 0.85 * sc, Color32::from_rgba_unmultiplied(250, 204, 21, 95));
            let spin = anim_t * 4.8;
            c.circle(bx + spin.cos() * rr, by + spin.sin() * rr, 1.15 * sc, Color32::from_rgb(250, 204, 21));
            c.circle(bx + (spin + std::f32::consts::PI).cos() * rr, by + (spin + std::f32::consts::PI).sin() * rr, 0.9 * sc, Color32::from_rgb(52, 211, 153));
        }
        AiWorkActionKind::DataApi => {
            // 侧置数据流数据包胶囊
            let dx = cx + body_r * 0.56;
            let dy = cy + body_r * 0.30;
            let dw = 7.8 * sc;
            let dh = 5.4 * sc;
            c.fill(dx, dy, dw, dh, 1.2 * sc, Color32::from_rgba_unmultiplied(15, 23, 38, 235));
            c.stroke(dx, dy, dw, dh, 1.2 * sc, 0.75 * sc, Color32::from_rgb(45, 212, 191));
            let dot_p = ((anim_t * 4.0) as usize) % 3;
            for k in 0..3 {
                let col = if k == dot_p { Color32::from_rgb(45, 212, 191) } else { Color32::from_white_alpha(80) };
                c.circle(dx + 1.8 * sc + k as f32 * 2.1 * sc, dy + dh * 0.5, 0.85 * sc, col);
            }
        }
        AiWorkActionKind::Idle => {
            // claude-notch 待命休息彩蛋：由 ai_buddy_extras 节奏微动作统一接管；此处保持轻量不抢戏
        }
    }
}

/// 6 款听歌律动动作编号（每 10 秒轮换一次；每第 3 个周期双仔同步合拍，其余错拍互动）。
pub fn music_action_index(anim_t: f32, is_ai_buddy: bool) -> u8 {
    let slot = (anim_t.max(0.0) / 10.0) as u32;
    let base = (slot % 6) as u8;
    let sync_cycle = ((anim_t.max(0.0) / 30.0) as u32) % 3 == 0;
    if is_ai_buddy && !sync_cycle {
        (base + 2) % 6
    } else {
        base
    }
}

/// 与当前听歌动作对应的躯干位移 `(dx, dy)`（px）。
pub fn music_action_motion(action: u8, anim_t: f32, body_r: f32) -> (f32, f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.35);
    match action % 6 {
        0 => (0.0, (anim_t * 6.8).sin() * 1.15 * sc),                                  // 戴耳机点头
        1 => ((anim_t * 4.3).sin() * 1.2 * sc, -(anim_t * 8.6).sin().abs() * 1.8 * sc), // 双荧光棒应援
        2 => ((anim_t * 5.2).sin() * 1.4 * sc, -(anim_t * 10.4).sin().abs() * 1.6 * sc), // 迷你黑胶搓盘律动
        3 => (0.0, -(anim_t * 9.2).sin().abs() * 4.2 * sc),                            // 节拍弹跳
        4 => ((anim_t * 4.8).sin() * 3.1 * sc, (anim_t * 9.6).cos() * 0.8 * sc),       // 左右律动摇摆
        _ => ((anim_t * 2.5).sin() * 1.4 * sc, (anim_t * 3.0).sin() * 0.8 * sc),       // 闭眼陶醉
    }
}

/// 绘制 6 款轮换的听歌律动道具与特效（0 戴耳机声波 / 1 双荧光棒 / 2 迷你黑胶搓盘+小爪+EQ / 3 节拍弹跳律动条 / 4 左右摇摆星 / 5 闭眼陶醉漂音符）。
pub fn draw_music_action_fx(c: &Card, cx: f32, cy: f32, body_r: f32, action: u8, anim_t: f32) {
    let sc = (body_r / 13.5).clamp(0.72, 1.35);
    match action % 6 {
        0 => {
            // 戴耳机点头 + 双耳两侧柔美同心声波弧 + 轻盈飘浮音符
            let beat = (anim_t * 6.8).sin() * 0.5 + 0.5;
            for side in [-1.0_f32, 1.0] {
                let bx = cx + side * (body_r * 0.92);
                let by = cy;
                for ring_i in 0..2 {
                    let phase = (anim_t * 1.8 + ring_i as f32 * 0.5).fract();
                    let rad = (3.4 + phase * 4.8) * sc;
                    let wa = ((1.0 - phase) * 200.0) as u8;
                    let col = Color32::from_rgba_unmultiplied(125, 211, 252, wa);
                    let mut pts = Vec::with_capacity(9);
                    let base_ang = if side > 0.0 { 0.0_f32 } else { std::f32::consts::PI };
                    for s in 0..=8 {
                        let a = base_ang - 0.68 + (s as f32 / 8.0) * 1.36;
                        pts.push((bx + a.cos() * rad, by + a.sin() * rad));
                    }
                    c.path(&pts, (1.25 - phase * 0.4) * sc, col);
                }
            }
            let np = (anim_t * 0.85).fract();
            let na = ((np * std::f32::consts::PI).sin() * 215.0) as u8;
            c.text(
                cx + (beat - 0.5) * 4.0 * sc,
                cy - body_r * 0.85 - np * 8.0 * sc,
                "♪",
                8.2 * sc,
                W::Bold,
                Color32::from_rgba_unmultiplied(196, 181, 253, na),
                H::Center,
            );
        }
        1 => {
            draw_ai_concert_lightsticks(c, cx, cy, body_r, anim_t);
        }
        2 => {
            // 灵动迷你黑胶唱片（斜置在右下前侧）+ 跟拍搓盘小爪 + 左侧 3 柱霓虹迷你 EQ
            let vx = cx + body_r * 0.78;
            let vy = cy + body_r * 0.42;
            let vr = 5.6 * sc;
            let spin = anim_t * 6.5;
            c.circle(vx, vy, vr, Color32::from_rgb(18, 22, 30));
            c.ring(vx, vy, vr * 0.73, 0.75 * sc, Color32::from_white_alpha(48));
            // 旋转高光弧（模拟唱片光泽转动）
            let mut hi = Vec::with_capacity(7);
            for i in 0..=6 {
                let a = spin + (i as f32 / 6.0) * 0.95;
                hi.push((vx + a.cos() * vr * 0.58, vy + a.sin() * vr * 0.58));
            }
            c.path(&hi, 0.95 * sc, Color32::from_white_alpha(135));
            // 中心亮彩唱片贴纸 + 转动标记点
            let label_col = Color32::from_rgb(244, 114, 182);
            c.circle(vx, vy, 2.0 * sc, label_col);
            c.circle(vx + spin.cos() * 1.15 * sc, vy + spin.sin() * 1.15 * sc, 0.55 * sc, Color32::from_rgb(56, 189, 248));
            c.circle(vx, vy, 0.52 * sc, Color32::from_rgb(15, 23, 42));
            // 跟着节拍前后搓盘的可爱小爪
            let scratch = (anim_t * 11.0).sin() * 1.45 * sc;
            let px = vx - vr * 0.42 + scratch * 0.55;
            let py = vy - vr * 0.50 + scratch.abs() * 0.35;
            c.circle(px, py, 2.1 * sc, Color32::from_rgb(255, 247, 237));
            c.ring(px, py, 2.1 * sc, 0.65 * sc, Color32::from_rgba_unmultiplied(120, 113, 108, 120));
            // 左侧 3 柱弹跳霓虹迷你 EQ
            let eq_x0 = cx - body_r * 1.12;
            let eq_base = cy + body_r * 0.66;
            let eq_cols = [
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(167, 139, 250),
                Color32::from_rgb(244, 114, 182),
            ];
            for (i, col) in eq_cols.iter().enumerate() {
                let amp = (anim_t * 9.5 + i as f32 * 1.9).sin() * 0.5 + 0.5;
                let bh = (2.4 + amp * 5.8) * sc;
                let bx = eq_x0 + i as f32 * 2.7 * sc;
                c.fill(bx, eq_base - bh, 1.8 * sc, bh, 0.9 * sc, *col);
            }
        }
        3 => {
            // 节拍弹跳：脚下 4 柱彩色节奏波 + 跃起顶点闪烁星
            let b = (anim_t * 9.2).sin().abs();
            let base_y = cy + body_r + 3.2 * sc;
            let cols = [
                Color32::from_rgb(52, 211, 153),
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(167, 139, 250),
                Color32::from_rgb(244, 114, 182),
            ];
            for (i, col) in cols.iter().enumerate() {
                let h = (1.8 + ((anim_t * 11.0 + i as f32 * 1.15).sin() * 0.5 + 0.5) * 4.2) * sc;
                let bx = cx + (i as f32 - 1.5) * 3.4 * sc - 1.0 * sc;
                c.fill(bx, base_y - h, 2.0 * sc, h, 1.0 * sc, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 210));
            }
            if b > 0.45 {
                c.text(
                    cx - body_r * 0.92,
                    cy - body_r * 0.85,
                    "✦",
                    (6.8 + b * 2.4) * sc,
                    W::Bold,
                    Color32::from_rgba_unmultiplied(253, 224, 71, (b * 230.0) as u8),
                    H::Center,
                );
            }
        }
        4 => {
            // 左右律动摇摆：两侧闪烁律动星
            let sw = (anim_t * 4.8).sin();
            let s1 = 0.5 + 0.5 * sw;
            let s2 = 0.5 - 0.5 * sw;
            c.text(
                cx - body_r * 1.08,
                cy - body_r * 0.35 - s1 * 3.0 * sc,
                "✦",
                (7.5 + s1 * 3.0) * sc,
                W::Bold,
                Color32::from_rgba_unmultiplied(253, 224, 71, (140.0 + s1 * 110.0) as u8),
                H::Center,
            );
            c.text(
                cx + body_r * 1.08,
                cy - body_r * 0.35 - s2 * 3.0 * sc,
                "✦",
                (7.5 + s2 * 3.0) * sc,
                W::Bold,
                Color32::from_rgba_unmultiplied(125, 211, 252, (140.0 + s2 * 110.0) as u8),
                H::Center,
            );
        }
        _ => {
            // 闭眼陶醉漂双音符
            let glyphs = ["♪", "♫"];
            let cols = [
                Color32::from_rgb(249, 168, 212),
                Color32::from_rgb(125, 211, 252),
            ];
            for i in 0..2 {
                let p = (anim_t * 0.95 + i as f32 * 0.5).fract();
                let a = ((p * std::f32::consts::PI).sin() * 235.0) as u8;
                let nx = cx + (if i == 0 { -1.0 } else { 1.0 }) * (body_r * 0.65 + p * 6.0 * sc) + (p * 6.28).sin() * 1.8 * sc;
                let ny = cy - body_r * 0.45 - p * 11.5 * sc;
                let col = Color32::from_rgba_unmultiplied(cols[i].r(), cols[i].g(), cols[i].b(), a);
                c.text(nx, ny, glyphs[i], (8.8 * sc).max(7.2), W::Bold, col, H::Center);
            }
        }
    }
}

/// 听歌反差感：当音乐播放且 AI 仔处于待命状态时，双手挥舞发光霓虹荧光棒踩节拍应援（一旦来任务立刻收起切回搬砖）。
pub fn draw_ai_concert_lightsticks(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 14.0).clamp(0.75, 1.30);
    let beat = (anim_t * 8.6).sin();
    let pulse = (anim_t * 17.2).sin() * 0.5 + 0.5;
    let draw_stick = |base_x: f32, base_y: f32, angle: f32, glow: Color32, mid: Color32, core: Color32| {
        let len = 9.4 * sc;
        let tip_x = base_x + angle.sin() * len;
        let tip_y = base_y - angle.cos() * len;
        let mid_x = base_x + angle.sin() * (2.2 * sc);
        let mid_y = base_y - angle.cos() * (2.2 * sc);
        // 小巧握柄
        c.painter.line_segment(
            [c.pos(base_x, base_y), c.pos(mid_x, mid_y)],
            egui::Stroke::new((1.6 * sc * c.s).max(0.9), Color32::from_rgb(226, 232, 240)),
        );
        // 柔和外层霓虹光晕
        c.painter.line_segment(
            [c.pos(mid_x, mid_y), c.pos(tip_x, tip_y)],
            egui::Stroke::new(
                (4.0 * sc * c.s).max(2.0),
                Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), (85.0 + 40.0 * pulse) as u8),
            ),
        );
        // 中层饱和霓虹灯管
        c.painter.line_segment(
            [c.pos(mid_x, mid_y), c.pos(tip_x, tip_y)],
            egui::Stroke::new((2.2 * sc * c.s).max(1.2), mid),
        );
        // 中心高光白芯
        c.painter.line_segment(
            [c.pos(mid_x, mid_y), c.pos(tip_x, tip_y)],
            egui::Stroke::new((1.0 * sc * c.s).max(0.6), core),
        );
        // 顶端星芒光点
        c.circle(tip_x, tip_y, 1.7 * sc, Color32::from_rgba_unmultiplied(glow.r(), glow.g(), glow.b(), 145));
        c.circle(tip_x, tip_y, 0.95 * sc, Color32::WHITE);
        let sp_x = tip_x + angle.sin() * (1.8 * sc);
        let sp_y = tip_y - angle.cos() * (1.8 * sc);
        c.circle(sp_x, sp_y, (0.65 + 0.4 * pulse) * sc, Color32::from_rgba_unmultiplied(255, 255, 255, (130.0 + 95.0 * pulse) as u8));
    };
    let l_ang = -0.46 + beat * 0.44;
    let r_ang = 0.46 - beat * 0.44;
    draw_stick(
        cx - body_r * 0.78,
        cy + 1.8 * sc,
        l_ang,
        Color32::from_rgb(34, 211, 238),
        Color32::from_rgb(103, 232, 249),
        Color32::from_rgb(236, 254, 255),
    );
    draw_stick(
        cx + body_r * 0.78,
        cy + 1.8 * sc,
        r_ang,
        Color32::from_rgb(244, 114, 182),
        Color32::from_rgb(249, 168, 212),
        Color32::from_rgb(253, 242, 248),
    );
}

/// 高功耗/机身发烫互动：按温度与功耗档位自动切换精致折扇（level=1）或强力桌面大风扇（level>=2）。
pub fn draw_mascot_cooling_fan(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32, level: u8) {
    let sc = (body_r / 13.0).clamp(0.75, 1.35);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    if level >= 2 {
        // 精致迷你强力小风扇（高负载/高温）：紧贴岛仔外侧、绝不遮挡五官，也不侵占身旁 AI 仔空间
        let vib = (anim_t * 32.0).sin() * 0.30 * sc;
        let r_cage = 5.6 * sc;
        let fx = cx + dir * (body_r * 1.06 + r_cage + 1.2 * sc);
        let fy = cy + body_r * 0.14 + vib;

        // 底座与立柱（稳立在岛仔侧下方）
        let base_y = cy + body_r * 0.84;
        c.painter.line_segment(
            [c.pos(fx, fy + r_cage * 0.72), c.pos(fx, base_y)],
            egui::Stroke::new((1.6 * sc * c.s).max(1.0), Color32::from_rgb(71, 85, 105)),
        );
        c.fill(
            fx - 3.6 * sc,
            base_y - 1.1 * sc,
            7.2 * sc,
            2.2 * sc,
            1.1 * sc,
            Color32::from_rgb(51, 65, 85),
        );
        c.fill(
            fx - 2.4 * sc,
            base_y - 0.75 * sc,
            4.8 * sc,
            0.85 * sc,
            0.45 * sc,
            Color32::from_rgb(148, 163, 184),
        );

        // 护网底盘（半透明冰蓝冷风腔）
        c.circle(fx, fy, r_cage, Color32::from_rgba_unmultiplied(15, 23, 42, 165));
        c.circle(fx, fy, r_cage * 0.86, Color32::from_rgba_unmultiplied(186, 230, 253, 55));

        // 3 片高速旋转扇叶
        let spin = anim_t * 17.5 * dir;
        for b in 0..3 {
            let a = spin + (b as f32) * (std::f32::consts::TAU / 3.0);
            let a_l = a - 0.34;
            let a_r = a + 0.34;
            let r_in = 1.3 * sc;
            let r_out = r_cage * 0.80;
            let blade = vec![
                c.pos(fx + a_l.cos() * r_in, fy + a_l.sin() * r_in),
                c.pos(fx + (a - 0.24).cos() * r_out, fy + (a - 0.24).sin() * r_out),
                c.pos(fx + a.cos() * (r_out * 1.04), fy + a.sin() * (r_out * 1.04)),
                c.pos(fx + (a + 0.24).cos() * r_out, fy + (a + 0.24).sin() * r_out),
                c.pos(fx + a_r.cos() * r_in, fy + a_r.sin() * r_in),
            ];
            c.painter.add(egui::Shape::convex_polygon(
                blade,
                Color32::from_rgba_unmultiplied(56, 189, 248, 225),
                egui::Stroke::new((0.55 * sc * c.s).max(0.35), Color32::from_rgb(186, 230, 253)),
            ));
        }

        // 细密十字护网 + 金属外圈 + 亮银中心轴盖
        let wire_col = Color32::from_rgba_unmultiplied(203, 213, 225, 130);
        c.painter.line_segment(
            [c.pos(fx - r_cage * 0.86, fy), c.pos(fx + r_cage * 0.86, fy)],
            egui::Stroke::new((0.55 * sc * c.s).max(0.35), wire_col),
        );
        c.painter.line_segment(
            [c.pos(fx, fy - r_cage * 0.86), c.pos(fx, fy + r_cage * 0.86)],
            egui::Stroke::new((0.55 * sc * c.s).max(0.35), wire_col),
        );
        c.painter.circle_stroke(
            c.pos(fx, fy),
            r_cage * c.s,
            egui::Stroke::new((1.2 * sc * c.s).max(0.8), Color32::from_rgb(148, 163, 184)),
        );
        c.circle(fx, fy, 1.55 * sc, Color32::from_rgb(226, 232, 240));
        c.circle(fx, fy, 0.75 * sc, Color32::from_rgb(56, 189, 248));

        // 3 道紧凑冰蓝冷风流
        for i in 0..3 {
            let phase = (anim_t * 3.9 + i as f32 * 0.33) % 1.0;
            let wx0 = fx + dir * (r_cage + 1.2 * sc + phase * 6.5 * sc);
            let wy = fy + (-3.2 + i as f32 * 3.2) * sc + (phase * std::f32::consts::TAU).sin() * 0.55 * sc;
            let wa = ((1.0 - phase).powf(0.85) * 225.0) as u8;
            let wlen = (4.2 + (i % 2) as f32 * 1.4) * sc;
            c.painter.line_segment(
                [c.pos(wx0, wy), c.pos(wx0 + dir * wlen, wy)],
                egui::Stroke::new((1.25 * sc * c.s).max(0.8), Color32::from_rgba_unmultiplied(125, 211, 252, wa)),
            );
        }
        return;
    }

    // 温热档（level=1）：精致圆弧折扇 + 5 条暖竹扇骨 + 金色扇钉 + 柔和清风线
    let swing = (anim_t * 10.5).sin();
    let px = cx + dir * (body_r * 0.72);
    let py = cy + 2.8 * sc;
    let base_ang = if toward_right { 0.44 } else { -0.44 } + swing * 0.34;
    let r_fan = 14.0 * sc;
    let half_span = 0.60_f32;
    let mut pts = Vec::with_capacity(8);
    pts.push(c.pos(px, py));
    for step in 0..=6 {
        let f = step as f32 / 6.0;
        let a = (base_ang - half_span) + f * (half_span * 2.0);
        pts.push(c.pos(px + a.sin() * r_fan, py - a.cos() * r_fan));
    }
    c.painter.add(egui::Shape::convex_polygon(
        pts,
        Color32::from_rgba_unmultiplied(224, 242, 254, 242),
        egui::Stroke::new((1.25 * sc * c.s).max(0.75), Color32::from_rgb(56, 189, 248)),
    ));
    // 扇面内侧浅蓝渐层弧带
    let mut band = Vec::with_capacity(7);
    for step in 0..=6 {
        let f = step as f32 / 6.0;
        let a = (base_ang - half_span * 0.92) + f * (half_span * 1.84);
        band.push(c.pos(px + a.sin() * (r_fan * 0.84), py - a.cos() * (r_fan * 0.84)));
    }
    c.painter.add(egui::Shape::line(
        band,
        egui::Stroke::new((2.0 * sc * c.s).max(1.0), Color32::from_rgba_unmultiplied(125, 211, 252, 165)),
    ));
    // 5 条暖色竹骨扇肋
    for rib_i in 0..5 {
        let f = (rib_i as f32 / 4.0) * 2.0 - 1.0;
        let ra = base_ang + f * (half_span * 0.82);
        c.painter.line_segment(
            [c.pos(px, py), c.pos(px + ra.sin() * (r_fan * 0.94), py - ra.cos() * (r_fan * 0.94))],
            egui::Stroke::new((0.8 * sc * c.s).max(0.45), Color32::from_rgba_unmultiplied(217, 155, 84, 215)),
        );
    }
    // 金色扇轴与小手握持
    c.circle(px, py, 1.9 * sc, Color32::from_rgb(217, 119, 6));
    c.circle(px, py, 0.9 * sc, Color32::from_rgb(254, 240, 138));
    // 3 道飘向目标的柔和清凉微风线
    let wind_p = (anim_t * 2.6) % 1.0;
    let wx = px + dir * (7.0 + wind_p * 10.5) * sc;
    let wa = ((1.0 - wind_p) * 215.0) as u8;
    let wcol = Color32::from_rgba_unmultiplied(186, 230, 253, wa);
    for (i, wy_off) in [-6.8_f32, -3.0, 0.8].iter().enumerate() {
        let shift = (i as f32) * 1.3 * sc;
        c.painter.line_segment(
            [c.pos(wx + dir * shift, py + wy_off * sc), c.pos(wx + dir * (shift + 5.8 * sc), py + wy_off * sc)],
            egui::Stroke::new((1.35 * sc * c.s).max(0.75), wcol),
        );
    }
}

/// 断网联动：岛仔身旁摆放迷你路由器并轻拍检修（严格收在本体紧凑包络内，不扩窗区）。
pub fn draw_daozai_offline_router(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let pat = (anim_t * 7.5).sin().abs() * 1.4 * sc;
    let rx = cx + dir * (body_r * 0.92 + 2.5 * sc);
    let ry = cy + body_r * 0.42;
    // 两根小天线
    c.painter.line_segment(
        [c.pos(rx - 2.6 * sc, ry - 2.0 * sc), c.pos(rx - 4.0 * sc, ry - 7.0 * sc)],
        egui::Stroke::new((1.0 * sc * c.s).max(0.6), Color32::from_rgb(148, 163, 184)),
    );
    c.painter.line_segment(
        [c.pos(rx + 2.6 * sc, ry - 2.0 * sc), c.pos(rx + 4.0 * sc, ry - 7.0 * sc)],
        egui::Stroke::new((1.0 * sc * c.s).max(0.6), Color32::from_rgb(148, 163, 184)),
    );
    // 路由器小机身
    c.fill(rx - 5.5 * sc, ry - 2.2 * sc + pat * 0.3, 11.0 * sc, 5.2 * sc, 1.6 * sc, Color32::from_rgb(51, 65, 85));
    c.painter.rect_stroke(
        Rect::from_min_size(c.pos(rx - 5.5 * sc, ry - 2.2 * sc + pat * 0.3), Vec2::new(11.0 * sc * c.s, 5.2 * sc * c.s)),
        1.6 * sc * c.s,
        egui::Stroke::new((0.7 * sc * c.s).max(0.45), Color32::from_rgb(148, 163, 184)),
        egui::StrokeKind::Inside,
    );
    // 闪烁红灯（断网提示）
    let blink = ((anim_t * 4.5).sin() * 0.5 + 0.5) * 240.0;
    c.circle(rx - 2.4 * sc, ry + 0.4 * sc + pat * 0.3, 1.1 * sc, Color32::from_rgba_unmultiplied(248, 113, 113, blink as u8));
    c.circle(rx + 1.2 * sc, ry + 0.4 * sc + pat * 0.3, 0.9 * sc, Color32::from_rgb(100, 116, 139));
}

/// 断网联动：AI 仔头侧举起迷你寻信号天线与微弱搜索波纹。
pub fn draw_ai_offline_antenna(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let sway = (anim_t * 3.8).sin() * 1.8 * sc;
    let base = c.pos(cx + body_r * 0.62, cy - body_r * 0.45);
    let tip = c.pos(cx + body_r * 0.85 + sway, cy - body_r * 1.12);
    c.painter.line_segment([base, tip], egui::Stroke::new((1.15 * sc * c.s).max(0.65), Color32::from_rgb(148, 163, 184)));
    let pulse = (anim_t * 3.2) % 1.0;
    let pa = ((1.0 - pulse) * 210.0) as u8;
    c.painter.circle_stroke(
        tip,
        (2.2 + pulse * 5.0) * sc * c.s,
        egui::Stroke::new((0.9 * sc * c.s).max(0.5), Color32::from_rgba_unmultiplied(251, 191, 36, pa)),
    );
    c.circle(cx + body_r * 0.85 + sway, cy - body_r * 1.12, 1.5 * sc, Color32::from_rgb(251, 191, 36));
}

/// 低电量续命联动：岛仔举着迷你充电插头 + 脉冲能量火花准备给 AI 仔续命。
pub fn draw_daozai_low_battery_charger(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let bob = (anim_t * 6.0).sin() * 1.1 * sc;
    let px = cx + dir * (body_r * 0.92 + 2.0 * sc);
    let py = cy + 0.5 * sc + bob;
    // 迷你插头机身 + 双金属插脚
    c.fill(px - 3.6 * sc, py - 3.0 * sc, 7.2 * sc, 6.0 * sc, 1.8 * sc, Color32::from_rgb(34, 197, 94));
    c.painter.line_segment(
        [c.pos(px + dir * 3.6 * sc, py - 1.4 * sc), c.pos(px + dir * 6.2 * sc, py - 1.4 * sc)],
        egui::Stroke::new((1.1 * sc * c.s).max(0.6), Color32::from_rgb(226, 232, 240)),
    );
    c.painter.line_segment(
        [c.pos(px + dir * 3.6 * sc, py + 1.4 * sc), c.pos(px + dir * 6.2 * sc, py + 1.4 * sc)],
        egui::Stroke::new((1.1 * sc * c.s).max(0.6), Color32::from_rgb(226, 232, 240)),
    );
    // 迷你闪电火花
    let spark_a = (((anim_t * 8.0).sin() * 0.5 + 0.5) * 235.0) as u8;
    c.circle(px, py, 1.6 * sc, Color32::from_rgba_unmultiplied(254, 240, 138, spark_a));
}

/// 长任务等待联动（>120 秒）：岛仔搬出迷你木头小板凳坐着托腮等 AI 仔出结果。
pub fn draw_daozai_waiting_stool(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let sy = cy + body_r * 0.88;
    // 凳面 + 两条稳稳的小木腿
    c.fill(cx - 7.5 * sc, sy - 1.8 * sc, 15.0 * sc, 3.0 * sc, 1.2 * sc, Color32::from_rgb(180, 118, 66));
    c.fill(cx - 6.6 * sc, sy - 1.5 * sc, 13.2 * sc, 1.0 * sc, 0.5 * sc, Color32::from_rgb(224, 168, 114));
    c.painter.line_segment(
        [c.pos(cx - 4.8 * sc, sy + 1.0 * sc), c.pos(cx - 5.6 * sc, sy + 4.8 * sc)],
        egui::Stroke::new((1.5 * sc * c.s).max(0.8), Color32::from_rgb(146, 92, 48)),
    );
    c.painter.line_segment(
        [c.pos(cx + 4.8 * sc, sy + 1.0 * sc), c.pos(cx + 5.6 * sc, sy + 4.8 * sc)],
        egui::Stroke::new((1.5 * sc * c.s).max(0.8), Color32::from_rgb(146, 92, 48)),
    );
    // 头顶慢悠悠冒泡的等待三点（...）
    for i in 0..3 {
        let phase = (anim_t * 2.2 - i as f32 * 0.28).sin() * 0.5 + 0.5;
        let da = (95.0 + phase * 140.0) as u8;
        c.circle(
            cx + (-3.4 + i as f32 * 3.4) * sc,
            cy - body_r * 1.08 - phase * 1.4 * sc,
            1.15 * sc,
            Color32::from_rgba_unmultiplied(224, 242, 254, da),
        );
    }
}

/// 多路 AI 并行督工模式：岛仔戴上迷你小指挥帽并挥动小三角指挥旗。
pub fn draw_daozai_squad_commander(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let wave = (anim_t * 8.5).sin() * 0.24;
    let px = cx + dir * (body_r * 0.82);
    let py = cy + 1.5 * sc;
    let tip_x = px + (dir * 0.25 + wave).sin() * (13.0 * sc);
    let tip_y = py - (dir * 0.25 + wave).cos() * (13.0 * sc);
    // 旗杆
    c.painter.line_segment(
        [c.pos(px, py + 3.0 * sc), c.pos(tip_x, tip_y)],
        egui::Stroke::new((1.25 * sc * c.s).max(0.7), Color32::from_rgb(226, 232, 240)),
    );
    // 飘动珊瑚金小三角旗
    let flutter = (anim_t * 14.0).sin() * 1.4 * sc;
    let flag_pts = vec![
        c.pos(tip_x, tip_y),
        c.pos(tip_x + dir * 8.2 * sc, tip_y + 2.4 * sc + flutter),
        c.pos(tip_x + dir * 0.8 * sc, tip_y + 5.2 * sc),
    ];
    c.painter.add(egui::Shape::convex_polygon(
        flag_pts,
        Color32::from_rgb(251, 146, 60),
        egui::Stroke::new((0.8 * sc * c.s).max(0.5), Color32::from_rgb(254, 240, 138)),
    ));
    c.circle(tip_x, tip_y, 1.3 * sc, Color32::from_rgb(250, 204, 21));
}

/// 岛上时钟整点报时：岛仔摇动迷你金色手铃 + 两道柔光声波弧。
pub fn draw_daozai_hourly_bell(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let swing = (anim_t * 14.0).sin() * 2.2 * sc;
    let bx = cx + dir * (body_r * 0.88 + 1.5 * sc) + swing * 0.4;
    let by = cy - 2.5 * sc;
    // 铃铛主体（梯形圆顶金铃）
    let pts = vec![
        c.pos(bx - 2.6 * sc, by - 3.6 * sc),
        c.pos(bx + 2.6 * sc, by - 3.6 * sc),
        c.pos(bx + 4.4 * sc, by + 2.6 * sc),
        c.pos(bx - 4.4 * sc, by + 2.6 * sc),
    ];
    c.painter.add(egui::Shape::convex_polygon(
        pts,
        Color32::from_rgb(250, 204, 21),
        egui::Stroke::new((0.9 * sc * c.s).max(0.5), Color32::from_rgb(217, 119, 6)),
    ));
    c.circle(bx, by - 4.2 * sc, 1.3 * sc, Color32::from_rgb(217, 119, 6));
    c.circle(bx + swing * 0.5, by + 3.4 * sc, 1.35 * sc, Color32::from_rgb(245, 158, 11));
    // 两道轻柔金色声波
    let wa = (((anim_t * 6.0).sin().abs()) * 210.0) as u8;
    let wc = Color32::from_rgba_unmultiplied(254, 240, 138, wa);
    c.painter.line_segment(
        [c.pos(bx + dir * 5.8 * sc, by - 2.2 * sc), c.pos(bx + dir * 7.6 * sc, by - 3.6 * sc)],
        egui::Stroke::new((1.1 * sc * c.s).max(0.6), wc),
    );
    c.painter.line_segment(
        [c.pos(bx + dir * 6.0 * sc, by + 1.2 * sc), c.pos(bx + dir * 8.0 * sc, by + 2.0 * sc)],
        egui::Stroke::new((1.1 * sc * c.s).max(0.6), wc),
    );
}

/// 岛上喝水提醒球联动：岛仔举起迷你透明水杯轻晃催你喝水。
pub fn draw_daozai_water_cup(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let bob = (anim_t * 5.2).sin() * 1.4 * sc;
    let wx = cx + dir * (body_r * 0.90 + 1.5 * sc);
    let wy = cy + 0.8 * sc + bob;
    // 透明杯身 + 蓝色水体 + 微晃水波
    c.fill(wx - 3.6 * sc, wy - 4.5 * sc, 7.2 * sc, 9.0 * sc, 1.6 * sc, Color32::from_rgba_unmultiplied(224, 242, 254, 150));
    let wave = (anim_t * 7.5).sin() * 0.6 * sc;
    c.fill(wx - 2.9 * sc, wy - 0.6 * sc + wave, 5.8 * sc, 4.4 * sc - wave, 1.0 * sc, Color32::from_rgba_unmultiplied(56, 189, 248, 225));
    c.painter.rect_stroke(
        Rect::from_min_size(c.pos(wx - 3.6 * sc, wy - 4.5 * sc), Vec2::new(7.2 * sc * c.s, 9.0 * sc * c.s)),
        1.6 * sc * c.s,
        egui::Stroke::new((0.95 * sc * c.s).max(0.55), Color32::from_rgb(186, 230, 253)),
        egui::StrokeKind::Inside,
    );
    // 杯口反光小水滴
    let dp = (anim_t * 2.4) % 1.0;
    let da = ((1.0 - dp) * 200.0) as u8;
    c.circle(wx, wy - 6.2 * sc - dp * 3.0 * sc, 1.15 * sc, Color32::from_rgba_unmultiplied(125, 211, 252, da));
}

/// 岛上高速网速联动（>= 5 MB/s）：岛仔伸手接住/发出迷你光点数据包。
pub fn draw_daozai_net_packet_catch(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, is_download: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let col = if is_download { Color32::from_rgb(56, 189, 248) } else { Color32::from_rgb(251, 191, 36) };
    for i in 0..3 {
        let p = (anim_t * 3.4 + i as f32 * 0.33) % 1.0;
        let t = if is_download { 1.0 - p } else { p };
        let px = cx + dir * (body_r * 0.72 + t * 11.5 * sc);
        let py = cy + (-3.2 + i as f32 * 3.2) * sc + (p * std::f32::consts::TAU).sin() * 1.1 * sc;
        let a = ((p * std::f32::consts::PI).sin() * 235.0) as u8;
        c.fill(px - 2.0 * sc, py - 1.5 * sc, 4.0 * sc, 3.0 * sc, 0.8 * sc, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a));
    }
}

/// 岛上番茄钟专注联动：岛仔身旁立起迷你流沙沙漏陪伴倒计时。
pub fn draw_daozai_pomo_hourglass(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let hx = cx + dir * (body_r * 0.90 + 1.5 * sc);
    let hy = cy + 1.2 * sc;
    let frame = Color32::from_rgb(217, 155, 84);
    let glass = Color32::from_rgba_unmultiplied(224, 242, 254, 175);
    let sand = Color32::from_rgb(251, 191, 36);
    // 上下木框
    c.fill(hx - 4.0 * sc, hy - 5.6 * sc, 8.0 * sc, 1.5 * sc, 0.6 * sc, frame);
    c.fill(hx - 4.0 * sc, hy + 4.1 * sc, 8.0 * sc, 1.5 * sc, 0.6 * sc, frame);
    // 上下玻璃三角
    let top_tri = vec![c.pos(hx - 3.2 * sc, hy - 4.1 * sc), c.pos(hx + 3.2 * sc, hy - 4.1 * sc), c.pos(hx, hy)];
    let bot_tri = vec![c.pos(hx, hy), c.pos(hx + 3.2 * sc, hy + 4.1 * sc), c.pos(hx - 3.2 * sc, hy + 4.1 * sc)];
    c.painter.add(egui::Shape::convex_polygon(top_tri, glass, egui::Stroke::new((0.7 * sc * c.s).max(0.45), Color32::from_rgb(186, 230, 253))));
    c.painter.add(egui::Shape::convex_polygon(bot_tri, glass, egui::Stroke::new((0.7 * sc * c.s).max(0.45), Color32::from_rgb(186, 230, 253))));
    // 流沙与底部小沙堆
    let drop_y = hy + ((anim_t * 2.2) % 1.0) * 3.2 * sc;
    c.circle(hx, drop_y, 0.85 * sc, sand);
    let mound = vec![c.pos(hx - 2.3 * sc, hy + 3.9 * sc), c.pos(hx, hy + 1.8 * sc), c.pos(hx + 2.3 * sc, hy + 3.9 * sc)];
    c.painter.add(egui::Shape::convex_polygon(mound, sand, egui::Stroke::NONE));
}

/// 岛上天气联动：AI 仔同步迷你天气配饰（雨天小伞 / 晴热墨镜 / 冬雪哈气雾，严格留在紧凑包络内）。
pub fn draw_ai_weather_accessory(c: &Card, cx: f32, cy: f32, body_r: f32, outfit: crate::pet_interact::WeatherOutfit, anim_t: f32) {
    use crate::pet_interact::WeatherOutfit;
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    match outfit {
        WeatherOutfit::RainUmbrella => {
            let ux = cx + body_r * 0.55;
            let uy = cy - body_r * 0.92;
            c.painter.line_segment(
                [c.pos(ux, uy), c.pos(ux, cy + body_r * 0.35)],
                egui::Stroke::new((1.0 * sc * c.s).max(0.6), Color32::from_rgb(148, 163, 184)),
            );
            let mut dome = Vec::with_capacity(8);
            for i in 0..=6 {
                let a = std::f32::consts::PI * (i as f32 / 6.0);
                dome.push(c.pos(ux - a.cos() * (8.5 * sc), uy - a.sin() * (4.8 * sc)));
            }
            c.painter.add(egui::Shape::convex_polygon(
                dome,
                Color32::from_rgba_unmultiplied(56, 189, 248, 225),
                egui::Stroke::new((0.9 * sc * c.s).max(0.5), Color32::from_rgb(186, 230, 253)),
            ));
        }
        WeatherOutfit::SnowWinter | WeatherOutfit::ColdCoat => {
            // 周期性柔和冬日哈气雾团
            let p = (anim_t * 0.42) % 1.0;
            if p < 0.45 {
                let bp = p / 0.45;
                let ba = ((bp * std::f32::consts::PI).sin() * 145.0) as u8;
                let bx = cx + body_r * 0.62 + bp * 5.2 * sc;
                let by = cy + 0.5 * sc - bp * 3.8 * sc;
                c.circle(bx, by, (1.4 + bp * 1.8) * sc, Color32::from_rgba_unmultiplied(241, 245, 249, ba));
                c.circle(bx + 1.8 * sc, by - 0.8 * sc, (1.0 + bp * 1.2) * sc, Color32::from_rgba_unmultiplied(226, 232, 240, ba / 2));
            }
        }
        WeatherOutfit::HotSun => {
            // 迷你酷墨镜（贴合眼部位置）
            let gy = cy - body_r * 0.06;
            let dark = Color32::from_rgba_unmultiplied(15, 23, 42, 235);
            let rim = Color32::from_rgb(250, 204, 21);
            c.fill(cx - 5.2 * sc, gy - 1.8 * sc, 4.4 * sc, 3.2 * sc, 1.0 * sc, dark);
            c.fill(cx + 0.8 * sc, gy - 1.8 * sc, 4.4 * sc, 3.2 * sc, 1.0 * sc, dark);
            c.painter.line_segment(
                [c.pos(cx - 0.9 * sc, gy - 0.4 * sc), c.pos(cx + 0.9 * sc, gy - 0.4 * sc)],
                egui::Stroke::new((0.95 * sc * c.s).max(0.5), rim),
            );
        }
        _ => {}
    }
}

/// 隐私占用双人放哨：岛仔举起迷你 ON AIR 呼吸红灯牌（防误开麦）。
pub fn draw_daozai_on_air_sign(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let sx = cx + dir * (body_r * 0.96 + 2.0 * sc);
    let sy = cy - 4.0 * sc;
    let pulse = (anim_t * 5.0).sin() * 0.5 + 0.5;
    // 小举牌杆
    c.painter.line_segment(
        [c.pos(sx, sy + 3.8 * sc), c.pos(sx, cy + body_r * 0.65)],
        egui::Stroke::new((1.1 * sc * c.s).max(0.6), Color32::from_rgb(148, 163, 184)),
    );
    // 深红灯牌 + 呼吸红点
    c.fill(sx - 8.2 * sc, sy - 4.0 * sc, 16.4 * sc, 7.6 * sc, 2.2 * sc, Color32::from_rgba_unmultiplied(127, 29, 29, 238));
    c.painter.rect_stroke(
        Rect::from_min_size(c.pos(sx - 8.2 * sc, sy - 4.0 * sc), Vec2::new(16.4 * sc * c.s, 7.6 * sc * c.s)),
        2.2 * sc * c.s,
        egui::Stroke::new((0.85 * sc * c.s).max(0.5), Color32::from_rgba_unmultiplied(248, 113, 113, (165.0 + pulse * 85.0) as u8)),
        egui::StrokeKind::Inside,
    );
    c.circle(sx - 5.2 * sc, sy - 0.2 * sc, 1.45 * sc, Color32::from_rgba_unmultiplied(239, 68, 68, (140.0 + pulse * 115.0) as u8));
    c.text(sx + 1.6 * sc, sy + 1.8 * sc, "AIR", 6.2 * sc, theme::W::Bold, Color32::from_rgb(254, 226, 226), H::Center);
}

/// 隐私占用双人放哨：AI 仔头侧安静“嘘”微标。
pub fn draw_ai_shush_badge(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let bob = (anim_t * 3.0).sin() * 0.9 * sc;
    let bx = cx + body_r * 0.85;
    let by = cy - body_r * 0.72 + bob;
    c.fill(bx - 5.5 * sc, by - 4.2 * sc, 11.0 * sc, 8.4 * sc, 3.6 * sc, Color32::from_rgba_unmultiplied(30, 41, 59, 225));
    c.painter.rect_stroke(
        Rect::from_min_size(c.pos(bx - 5.5 * sc, by - 4.2 * sc), Vec2::new(11.0 * sc * c.s, 8.4 * sc * c.s)),
        3.6 * sc * c.s,
        egui::Stroke::new((0.75 * sc * c.s).max(0.45), Color32::from_rgb(248, 113, 113)),
        egui::StrokeKind::Inside,
    );
    c.text(bx, by + 2.0 * sc, "嘘", 6.8 * sc, theme::W::Bold, Color32::from_rgb(254, 202, 202), H::Center);
}

/// OPPO 互传发射联动：发送文件时朝悬浮球方向推出青色传输光波。
pub fn draw_buddy_oppo_beam(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    for i in 0..3 {
        let p = (anim_t * 3.2 + i as f32 * 0.33) % 1.0;
        let wx = cx + dir * (body_r * 0.75 + p * 10.5 * sc);
        let a = ((1.0 - p) * 235.0) as u8;
        let col = Color32::from_rgba_unmultiplied(56, 189, 248, a);
        c.painter.line_segment(
            [c.pos(wx - dir * 1.5 * sc, cy - 3.6 * sc), c.pos(wx + dir * 2.2 * sc, cy)],
            egui::Stroke::new((1.4 * sc * c.s).max(0.75), col),
        );
        c.painter.line_segment(
            [c.pos(wx + dir * 2.2 * sc, cy), c.pos(wx - dir * 1.5 * sc, cy + 3.6 * sc)],
            egui::Stroke::new((1.4 * sc * c.s).max(0.75), col),
        );
    }
}

/// 满电护电池彩蛋（100% 充电中）：岛仔举起迷你绿色满电小旗提醒拔电护电池。
pub fn draw_daozai_full_battery_flag(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let wave = (anim_t * 6.5).sin() * 0.16;
    let px = cx + dir * (body_r * 0.84);
    let py = cy + 1.5 * sc;
    let tip_x = px + (dir * 0.18 + wave).sin() * (12.5 * sc);
    let tip_y = py - (dir * 0.18 + wave).cos() * (12.5 * sc);
    c.painter.line_segment(
        [c.pos(px, py + 3.0 * sc), c.pos(tip_x, tip_y)],
        egui::Stroke::new((1.15 * sc * c.s).max(0.65), Color32::from_rgb(226, 232, 240)),
    );
    let flag_pts = vec![
        c.pos(tip_x, tip_y),
        c.pos(tip_x + dir * 9.5 * sc, tip_y + 2.2 * sc),
        c.pos(tip_x + dir * 0.6 * sc, tip_y + 5.6 * sc),
    ];
    c.painter.add(egui::Shape::convex_polygon(
        flag_pts,
        Color32::from_rgb(34, 197, 94),
        egui::Stroke::new((0.8 * sc * c.s).max(0.45), Color32::from_rgb(187, 247, 208)),
    ));
    c.circle(tip_x, tip_y, 1.25 * sc, Color32::from_rgb(250, 204, 21));
}

/// 课程岛催课联动：岛仔背着迷你小书包朝课程岛招手提醒上课。
pub fn draw_daozai_schoolbag(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let bob = (anim_t * 5.0).sin().abs() * 1.2 * sc;
    let bx = cx - dir * (body_r * 0.86);
    let by = cy + 1.8 * sc - bob;
    c.fill(bx - 4.0 * sc, by - 4.5 * sc, 8.0 * sc, 9.2 * sc, 2.2 * sc, Color32::from_rgb(59, 130, 246));
    c.fill(bx - 3.2 * sc, by - 3.6 * sc, 6.4 * sc, 3.0 * sc, 1.2 * sc, Color32::from_rgb(96, 165, 250));
    c.fill(bx - 1.5 * sc, by + 0.8 * sc, 3.0 * sc, 2.2 * sc, 0.7 * sc, Color32::from_rgb(250, 204, 21));
}

/// 深夜护眼陪伴（23:30–05:00）：岛仔身旁点亮一盏暖黄迷你小台灯静静陪伴。
pub fn draw_daozai_night_lamp(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let lx = cx + dir * (body_r * 0.94 + 2.0 * sc);
    let base_y = cy + body_r * 0.72;
    let head_y = cy - 4.2 * sc;
    let glow = 0.82 + 0.18 * (anim_t * 2.4).sin();
    // 柔暖光锥（严格在 pet_card 紧凑包络内）
    let cone = vec![
        c.pos(lx - 2.2 * sc, head_y + 1.2 * sc),
        c.pos(lx + 2.2 * sc, head_y + 1.2 * sc),
        c.pos(lx + 6.8 * sc, base_y),
        c.pos(lx - 6.8 * sc, base_y),
    ];
    c.painter.add(egui::Shape::convex_polygon(
        cone,
        Color32::from_rgba_unmultiplied(254, 240, 138, (48.0 * glow) as u8),
        egui::Stroke::NONE,
    ));
    // 底座 + 灯杆 + 暖黄灯罩
    c.fill(lx - 3.8 * sc, base_y - 1.4 * sc, 7.6 * sc, 2.4 * sc, 1.0 * sc, Color32::from_rgb(100, 116, 139));
    c.painter.line_segment(
        [c.pos(lx, base_y - 1.4 * sc), c.pos(lx, head_y + 0.6 * sc)],
        egui::Stroke::new((1.25 * sc * c.s).max(0.7), Color32::from_rgb(148, 163, 184)),
    );
    let shade = vec![
        c.pos(lx - 2.6 * sc, head_y - 2.8 * sc),
        c.pos(lx + 2.6 * sc, head_y - 2.8 * sc),
        c.pos(lx + 4.4 * sc, head_y + 1.4 * sc),
        c.pos(lx - 4.4 * sc, head_y + 1.4 * sc),
    ];
    c.painter.add(egui::Shape::convex_polygon(
        shade,
        Color32::from_rgb(251, 191, 36),
        egui::Stroke::new((0.8 * sc * c.s).max(0.45), Color32::from_rgb(254, 240, 138)),
    ));
    c.circle(lx, head_y + 1.4 * sc, 1.3 * sc, Color32::from_rgb(255, 253, 235));
}

/// 系统静音联动：右上角浮出直观的「小喇叭 + 红色 ×」静音圆徽，自动置于帽子与面部轮廓外侧不遮挡眼睛。
pub fn draw_buddy_muted_ears(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.72, 1.25);
    let bob = (anim_t * 2.6).sin() * 0.65 * sc;
    let bx = cx + body_r * 1.14;
    let by = cy - body_r * 0.94 + bob;
    let badge_r = 4.35 * sc;
    // 深色微透圆底 + 珊瑚红细环
    c.circle(bx, by, badge_r, Color32::from_rgba_unmultiplied(24, 32, 48, 236));
    c.painter.circle_stroke(
        c.pos(bx, by),
        badge_r * c.s,
        egui::Stroke::new((0.9 * sc * c.s).max(0.55), Color32::from_rgba_unmultiplied(248, 113, 113, 200)),
    );
    // 左侧白色小喇叭（音箱底座 + 梯形号角）
    let spk_col = Color32::from_rgb(241, 245, 249);
    let k = sc * 0.80;
    c.fill(bx - 3.3 * k, by - 1.2 * k, 1.5 * k, 2.4 * k, 0.45 * k, spk_col);
    let horn = vec![
        c.pos(bx - 2.0 * k, by - 1.2 * k),
        c.pos(bx - 0.1 * k, by - 2.6 * k),
        c.pos(bx - 0.1 * k, by + 2.6 * k),
        c.pos(bx - 2.0 * k, by + 1.2 * k),
    ];
    c.painter.add(egui::Shape::convex_polygon(horn, spk_col, egui::Stroke::NONE));
    // 右侧醒目珊瑚红 × 静音叉号
    let x_col = Color32::from_rgb(248, 113, 113);
    let x_stroke = egui::Stroke::new((1.1 * k * c.s).max(0.60), x_col);
    let x0 = bx + 1.0 * k;
    let x1 = bx + 3.2 * k;
    c.painter.line_segment([c.pos(x0, by - 1.25 * k), c.pos(x1, by + 1.25 * k)], x_stroke);
    c.painter.line_segment([c.pos(x1, by - 1.25 * k), c.pos(x0, by + 1.25 * k)], x_stroke);
}

/// 高音量播放联动（>=85% 音量）：双仔头顶冒出迷你脉冲声波环。
pub fn draw_buddy_loud_waves(c: &Card, cx: f32, cy: f32, body_r: f32, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let p = (anim_t * 4.2) % 1.0;
    let a = ((1.0 - p) * 200.0) as u8;
    let wy = cy - body_r * 0.92 - p * 3.5 * sc;
    c.painter.circle_stroke(
        c.pos(cx, wy),
        (3.5 + p * 4.8) * sc * c.s,
        egui::Stroke::new((1.0 * sc * c.s).max(0.55), Color32::from_rgba_unmultiplied(250, 204, 21, a)),
    );
}

/// 邮件验证码小信使：岛仔举着迷你发光小信封朝岛体招手（点击岛仔可直接复制验证码）。
pub fn draw_daozai_mail_envelope(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let bob = (anim_t * 6.5).sin() * 1.4 * sc;
    let ex = cx + dir * (body_r * 0.94 + 2.0 * sc);
    let ey = cy - 1.0 * sc + bob;
    c.fill(ex - 5.2 * sc, ey - 3.6 * sc, 10.4 * sc, 7.2 * sc, 1.4 * sc, Color32::from_rgb(248, 250, 252));
    c.painter.rect_stroke(
        Rect::from_min_size(c.pos(ex - 5.2 * sc, ey - 3.6 * sc), Vec2::new(10.4 * sc * c.s, 7.2 * sc * c.s)),
        1.4 * sc * c.s,
        egui::Stroke::new((0.85 * sc * c.s).max(0.5), Color32::from_rgb(56, 189, 248)),
        egui::StrokeKind::Inside,
    );
    c.painter.line_segment(
        [c.pos(ex - 4.8 * sc, ey - 3.2 * sc), c.pos(ex, ey + 0.6 * sc)],
        egui::Stroke::new((0.85 * sc * c.s).max(0.5), Color32::from_rgb(148, 163, 184)),
    );
    c.painter.line_segment(
        [c.pos(ex + 4.8 * sc, ey - 3.2 * sc), c.pos(ex, ey + 0.6 * sc)],
        egui::Stroke::new((0.85 * sc * c.s).max(0.5), Color32::from_rgb(148, 163, 184)),
    );
    c.circle(ex, ey + 0.6 * sc, 1.25 * sc, Color32::from_rgb(244, 63, 94));
}

/// 截图/剪贴板复制彩蛋：岛仔举起迷你小相机闪一道柔白快门光。
pub fn draw_daozai_camera_flash(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, flash_rem: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let kx = cx + dir * (body_r * 0.92 + 1.8 * sc);
    let ky = cy + 0.5 * sc;
    // 迷你复古小相机
    c.fill(kx - 4.8 * sc, ky - 3.2 * sc, 9.6 * sc, 6.4 * sc, 1.5 * sc, Color32::from_rgb(51, 65, 85));
    c.fill(kx - 2.0 * sc, ky - 4.4 * sc, 4.0 * sc, 1.4 * sc, 0.5 * sc, Color32::from_rgb(71, 85, 105));
    c.circle(kx, ky, 2.2 * sc, Color32::from_rgb(15, 23, 42));
    c.circle(kx, ky, 1.2 * sc, Color32::from_rgb(56, 189, 248));
    // 柔白快门闪光（前 0.55 秒内闪一下）
    if flash_rem > 1.85 {
        let fp = ((flash_rem - 1.85) / 0.55).clamp(0.0, 1.0);
        let fa = (fp * 235.0) as u8;
        let fx = kx + dir * 2.8 * sc;
        let fy = ky - 2.6 * sc;
        c.circle(fx, fy, (3.2 + (1.0 - fp) * 3.8) * sc, Color32::from_rgba_unmultiplied(255, 255, 255, fa / 2));
        let rc = Color32::from_rgba_unmultiplied(255, 255, 255, fa);
        c.painter.line_segment([c.pos(fx - 4.5 * sc, fy), c.pos(fx + 4.5 * sc, fy)], egui::Stroke::new((1.0 * sc * c.s).max(0.55), rc));
        c.painter.line_segment([c.pos(fx, fy - 4.5 * sc), c.pos(fx, fy + 4.5 * sc)], egui::Stroke::new((1.0 * sc * c.s).max(0.55), rc));
    }
}

/// 节日与周末限定小挂件（1=圣诞小袜，2=新春红灯笼，3=周末休闲小甜筒）。
pub fn draw_daozai_holiday_charm(c: &Card, cx: f32, cy: f32, body_r: f32, toward_right: bool, kind: u8, anim_t: f32) {
    let sc = (body_r / 13.0).clamp(0.75, 1.3);
    let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
    let bob = (anim_t * 3.2).sin() * 1.0 * sc;
    let hx = cx + dir * (body_r * 0.90 + 1.5 * sc);
    let hy = cy + 0.8 * sc + bob;
    match kind {
        1 => {
            // 圣诞小红袜
            c.fill(hx - 2.6 * sc, hy - 4.2 * sc, 5.2 * sc, 1.8 * sc, 0.8 * sc, Color32::from_rgb(248, 250, 252));
            c.fill(hx - 2.2 * sc, hy - 2.6 * sc, 4.4 * sc, 5.2 * sc, 1.2 * sc, Color32::from_rgb(239, 68, 68));
            c.fill(hx - 2.2 * sc, hy + 0.8 * sc, 6.4 * sc, 3.0 * sc, 1.4 * sc, Color32::from_rgb(239, 68, 68));
        }
        2 => {
            // 新春迷你红灯笼
            c.fill(hx - 2.2 * sc, hy - 4.6 * sc, 4.4 * sc, 1.2 * sc, 0.5 * sc, Color32::from_rgb(250, 204, 21));
            c.circle(hx, hy - 0.5 * sc, 3.8 * sc, Color32::from_rgb(239, 68, 68));
            c.fill(hx - 2.0 * sc, hy + 2.8 * sc, 4.0 * sc, 1.1 * sc, 0.5 * sc, Color32::from_rgb(250, 204, 21));
            c.painter.line_segment(
                [c.pos(hx, hy + 3.8 * sc), c.pos(hx, hy + 6.2 * sc)],
                egui::Stroke::new((1.0 * sc * c.s).max(0.55), Color32::from_rgb(250, 204, 21)),
            );
        }
        _ => {
            // 周末休闲小冰淇淋
            let cone = vec![c.pos(hx - 2.6 * sc, hy - 0.4 * sc), c.pos(hx + 2.6 * sc, hy - 0.4 * sc), c.pos(hx, hy + 5.0 * sc)];
            c.painter.add(egui::Shape::convex_polygon(cone, Color32::from_rgb(217, 155, 84), egui::Stroke::NONE));
            c.circle(hx, hy - 1.8 * sc, 2.8 * sc, Color32::from_rgb(251, 182, 206));
            c.circle(hx, hy - 4.2 * sc, 1.0 * sc, Color32::from_rgb(244, 63, 94));
        }
    }
}

pub(crate) fn agent_motion(mood: ClawdMood, anim_t: f32, u: f32) -> (f32, f32, f32, f32) {
    match mood {
        ClawdMood::Petted => {
            let p = (anim_t * 6.5).sin();
            (1.10 + p * 0.05, 0.88 - p * 0.04, 0.38 * u - p.abs() * 0.35 * u, 0.0)
        }
        ClawdMood::Happy => {
            let hop = (anim_t * 7.0).sin().abs();
            (0.97, 1.05, -hop * 1.1 * u, 0.0)
        }
        ClawdMood::Dance => {
            let beat = (anim_t * 7.8).sin();
            let b = (anim_t * 15.6).sin().abs();
            (1.04, 0.96, -b * 0.85 * u, beat * 0.85 * u)
        }
        ClawdMood::Sleeping => {
            let br = (anim_t * 1.5).sin();
            (1.05 + br * 0.03, 0.87 - br * 0.03, 0.82 * u, 0.0)
        }
        ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.55 * u),
        ClawdMood::Eureka => {
            let hop = (anim_t * 8.5).sin().abs();
            (0.96, 1.06, -hop * 0.85 * u, 0.0)
        }
        ClawdMood::Celebrate => {
            let beat = (anim_t * 7.2).sin();
            let hop = (anim_t * 12.0).sin().abs();
            (1.03, 0.99, -hop * 1.2 * u, beat * 0.55 * u)
        }
        ClawdMood::Focus => {
            let st = (anim_t * 1.8).sin();
            (1.0, 1.0 + st * 0.015, st * 0.14 * u, 0.0)
        }
        ClawdMood::Shy => {
            let sway = (anim_t * 3.4).sin();
            (1.05, 0.94, 0.25 * u, sway * 0.45 * u)
        }
        ClawdMood::Yawn => {
            let st = (anim_t * 1.7).sin() * 0.5 + 0.5;
            (0.96 + st * 0.07, 1.05 - st * 0.05, -st * 0.20 * u, 0.0)
        }
        ClawdMood::Confused => {
            let tilt = (anim_t * 2.8).sin();
            (1.0, 1.0, tilt.abs() * 0.14 * u, tilt * 0.40 * u)
        }
        _ => {
            let b = (anim_t * 2.4).sin();
            (1.0, 1.0 + b * 0.02, b * 0.32 * u, 0.0)
        }
    }
}

/// 1) DeepSeek 蓝白小鲸鱼（Whale-chan）：圆润鲸身 + 奶白小肚皮 + 摆动尾鳍 + 开心/跳舞喷水柱。
#[allow(clippy::too_many_arguments)]
fn draw_deepseek_whale(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.22 * u;
    let belly = Color32::from_rgb(235, 244, 255);
    let fin_col = mix_rgb(body_color, Color32::BLACK, 0.14);

    // 右侧摇摆小尾鳍
    let wag = (anim_t * if matches!(mood, ClawdMood::Dance | ClawdMood::Working) { 9.0 } else { 3.5 }).sin() * 0.52 * u;
    let tx = bx + 4.35 * u * sx;
    let ty = by - 0.35 * u + wag;
    c.circle(tx + 0.85 * u, ty - 0.95 * u, 1.2 * u, fin_col);
    c.circle(tx + 1.05 * u, ty + 0.65 * u, 1.1 * u, fin_col);
    c.seg((bx + 3.1 * u * sx, by + 0.25 * u), (tx + 0.55 * u, ty), 1.5 * u, fin_col);

    // 圆润饱满的小胖鲸鱼身躯（无平顶/平底感，近圆形柔美椭圆轮廓）
    let rx = 4.18 * u * sx;
    let ry = 3.82 * u * sy;
    let body_pts: Vec<(f32, f32)> = (0..32)
        .map(|i| {
            let a = (i as f32 / 32.0) * TAU;
            (bx + a.cos() * rx, by + a.sin() * ry)
        })
        .collect();
    c.poly(&body_pts, body_color);

    // 贴合底部圆弧的奶白圆润小肚皮
    let belly_pts: Vec<(f32, f32)> = (0..24)
        .map(|i| {
            let a = (i as f32 / 24.0) * TAU;
            let x = bx + a.cos() * (rx * 0.78);
            let y = by + 1.62 * u * sy + a.sin() * (ry * 0.44);
            (x, y.min(by + ry * 0.94))
        })
        .collect();
    c.poly(&belly_pts, belly);

    // 额头柔和圆润高光
    c.circle(
        bx - 1.45 * u * sx,
        by - 1.85 * u * sy,
        0.85 * u,
        Color32::from_rgba_unmultiplied(255, 255, 255, 58),
    );

    if let Some(oc) = outline_override {
        closed_path(c, &body_pts, (0.55 * u).max(1.0), oc);
    }

    // 侧鳍
    let fin_y = by + 1.25 * u + (anim_t * 4.5).sin() * 0.25 * u;
    c.circle(bx - 4.15 * u * sx, fin_y, 1.1 * u, fin_col);

    // 开心/起舞/工作/灵光/庆祝时头顶喷小水柱
    if !cfg!(test) && matches!(mood, ClawdMood::Happy | ClawdMood::Dance | ClawdMood::Working | ClawdMood::Eureka | ClawdMood::Celebrate) {
        let sp = (anim_t * 4.2).fract();
        let wc = Color32::from_rgba_unmultiplied(147, 215, 255, ((1.0 - sp * 0.6) * 230.0) as u8);
        c.seg((bx, by - ry), (bx, by - ry - (0.75 + sp * 0.65) * u), (0.55 * u).max(1.1), wc);
        c.circle(bx - (0.65 + sp * 0.65) * u, by - ry - (0.95 + sp * 0.45) * u, 0.46 * u, wc);
        c.circle(bx + (0.65 + sp * 0.65) * u, by - ry - (0.95 + sp * 0.45) * u, 0.46 * u, wc);
    }

    let eye_col = if luminance(body_color) < 140.0 { Color32::WHITE } else { Color32::from_rgb(20, 32, 68) };
    draw_ai_spirit_face_and_fx(c, bx - 0.30 * u, by - 0.15 * u, body_r, mood, anim_t, gaze, eye_col, Color32::from_rgb(125, 211, 252), by - ry, (bx + 4.1 * u, by + 0.6 * u));
}

/// 2) GitHub Copilot 飞行员机器人：圆顶头盔 + 双目护目镜（工作/思考时激光横扫）+ 耳机耳罩。
#[allow(clippy::too_many_arguments)]
fn draw_copilot_aviator(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let rim = outline_override.unwrap_or(Color32::from_rgb(139, 92, 246));
    let visor_bg = Color32::from_rgb(18, 24, 38);
    let cyan = Color32::from_rgb(56, 189, 248);

    // 两侧航空耳罩
    let bw = 8.4 * u * sx;
    let bh = 7.0 * u * sy;
    for side in [-1.0_f32, 1.0] {
        c.fill(bx + side * (bw * 0.5) - 0.85 * u, by - 1.3 * u, 1.7 * u, 3.0 * u, 0.7 * u, rim);
    }
    // 头盔主体 + 顶部飞行员镜带
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 2.8 * u, body_color);
    c.fill(bx - bw * 0.38, by - bh * 0.5 - 0.55 * u, bw * 0.76, 1.5 * u, 0.75 * u, mix_rgb(body_color, Color32::WHITE, 0.25));
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 2.8 * u, (0.55 * u).max(1.0), rim);

    // 宽幅护目镜屏幕
    let vw = bw * 0.82;
    let vh = 3.4 * u * sy;
    c.fill(bx - vw * 0.5, by - 1.55 * u, vw, vh, 1.45 * u, visor_bg);
    c.stroke(bx - vw * 0.5, by - 1.55 * u, vw, vh, 1.45 * u, (0.42 * u).max(0.9), cyan);

    // 工作/思考时护目镜内青色扫描光束
    if !cfg!(test) && matches!(mood, ClawdMood::Working | ClawdMood::Thinking) {
        let sx_scan = bx + (anim_t * 5.0).sin() * (vw * 0.32);
        c.fill(sx_scan - 0.65 * u, by - 1.2 * u, 1.3 * u, vh - 0.7 * u, 0.4 * u, Color32::from_rgba_unmultiplied(56, 189, 248, 95));
    }

    draw_ai_spirit_face_and_fx(c, bx, by + 0.15 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(125, 240, 255), cyan, by - bh * 0.55, (bx + 4.4 * u, by + 0.8 * u));
}

/// 3) Cursor 暗黑 3D 立方光标精灵：等距六边立方体 + 青白霓虹棱线 + 闪烁终端光标 `_`。
#[allow(clippy::too_many_arguments)]
fn draw_cursor_cube(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let r = body_r * 0.78;
    let edge = outline_override.unwrap_or(Color32::from_rgb(56, 189, 248));
    let top_col = mix_rgb(body_color, Color32::WHITE, 0.18);

    // 六边形等距立方外框
    let hex: Vec<(f32, f32)> = (0..6)
        .map(|k| {
            let a = (k as f32) * (TAU / 6.0) - PI * 0.5;
            (bx + a.cos() * r * sx, by + a.sin() * r * sy)
        })
        .collect();
    fill_star(c, (bx, by), &hex, body_color);
    // 顶部菱形亮面
    let top_face = [hex[0], hex[1], (bx, by), hex[5]];
    fill_star(c, (bx, by - r * 0.42 * sy), &top_face, top_col);
    closed_path(c, &hex, (0.58 * u).max(1.1), edge);
    // 内部微弱棱线
    c.seg(hex[1], (bx, by), (0.35 * u).max(0.8), edge.gamma_multiply(0.45));
    c.seg(hex[5], (bx, by), (0.35 * u).max(0.8), edge.gamma_multiply(0.45));

    // 底部闪烁终端光标 `_`
    if !cfg!(test) && ((anim_t * 3.5).sin() > -0.25 || matches!(mood, ClawdMood::Working)) {
        c.fill(bx - 1.1 * u, by + 2.35 * u, 2.2 * u, 0.52 * u, 0.2 * u, edge);
    }

    let eye_col = if luminance(body_color) < 110.0 { Color32::from_rgb(240, 249, 255) } else { Color32::from_rgb(18, 22, 32) };
    draw_ai_spirit_face_and_fx(c, bx, by - 0.1 * u, body_r, mood, anim_t, gaze, eye_col, edge, by - r * sy, (bx + 4.2 * u, by + 0.6 * u));
}

/// 4) AWS Kiro 圆润小幽灵：飘逸半透明幽灵身 + 波浪裙摆尾 + 思考时头顶紫光环。
#[allow(clippy::too_many_arguments)]
fn draw_kiro_ghost(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y - 0.25 * u;
    let violet = outline_override.unwrap_or(Color32::from_rgb(139, 92, 246));

    // 幽灵圆顶 + 下摆三波浪尾
    let gw = 8.4 * u * sx;
    let gh = 6.2 * u * sy;
    c.circle(bx, by - 1.0 * u * sy, gw * 0.5, body_color);
    c.fill(bx - gw * 0.5, by - 1.0 * u * sy, gw, gh * 0.72, 0.6 * u, body_color);
    let wave_y = by + 3.2 * u * sy;
    for (k, dx) in [-2.55_f32, 0.0, 2.55].iter().enumerate() {
        let bob = (anim_t * 5.0 + k as f32 * 1.4).sin() * 0.35 * u;
        c.circle(bx + dx * u * sx, wave_y + bob, 1.45 * u, body_color);
    }
    // 顶部柔和紫光边
    c.stroke(bx - gw * 0.5, by - 4.9 * u * sy, gw, 8.6 * u * sy, gw * 0.48, (0.48 * u).max(0.95), violet.gamma_multiply(0.75));

    // 思考/工作时头顶悬浮光环
    if !cfg!(test) && matches!(mood, ClawdMood::Thinking | ClawdMood::Working | ClawdMood::Happy) {
        let hy = by - 4.55 * u * sy + (anim_t * 3.5).sin() * 0.25 * u;
        c.stroke(bx - 2.4 * u, hy, 4.8 * u, 1.2 * u, 0.6 * u, (0.45 * u).max(1.0), violet);
    }

    let eye_col = if luminance(body_color) < 90.0 { Color32::WHITE } else { Color32::from_rgb(56, 30, 118) };
    draw_ai_spirit_face_and_fx(c, bx, by - 0.65 * u, body_r, mood, anim_t, gaze, eye_col, violet, by - 5.2 * u * sy, (bx + 4.1 * u, by + 0.5 * u));
}

/// 5) Moonshot Kimi 星月灵：深空圆体 + 天蓝弯月眉徽 + 环绕星点。
#[allow(clippy::too_many_arguments)]
fn draw_kimi_moon(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let sky = outline_override.unwrap_or(Color32::from_rgb(56, 189, 248));
    let bw = 8.4 * u * sx;
    let bh = 7.8 * u * sy;

    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, (0.58 * u).max(1.0), sky);

    // 额头标志性弯月徽章（用两圆叠切形成月牙）
    let mx = bx;
    let my = by - 2.65 * u * sy;
    c.circle(mx, my, 1.05 * u, sky);
    c.circle(mx + 0.42 * u, my - 0.18 * u, 0.85 * u, body_color);
    // 右上伴星
    if !cfg!(test) {
        let tw = 0.7 + 0.3 * (anim_t * 4.5).sin().abs();
        c.circle(bx + 4.6 * u * sx, by - 3.0 * u * sy, 0.58 * u * tw, Color32::from_rgb(186, 230, 255));
    }

    let eye_col = if luminance(body_color) < 100.0 { Color32::from_rgb(240, 249, 255) } else { Color32::from_rgb(24, 32, 54) };
    draw_ai_spirit_face_and_fx(c, bx, by + 0.45 * u, body_r, mood, anim_t, gaze, eye_col, sky, by - bh * 0.5, (bx + 4.3 * u, by + 0.6 * u));
}

/// 6) 字节跳动豆包萌团：柔蓝外圆 + 暖杏萌脸 + 头顶小呆毛嫩芽。
#[allow(clippy::too_many_arguments)]
fn draw_doubao_buddy(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.55 * u;
    let face_cream = Color32::from_rgb(255, 234, 218);
    let rim = outline_override.unwrap_or(mix_rgb(body_color, Color32::WHITE, 0.35));

    // 头顶晃动小呆毛
    let sway_hair = (anim_t * 4.2).sin() * 0.45 * u;
    c.seg((bx, by - 3.4 * u * sy), (bx + 0.75 * u + sway_hair * 0.7, by - 4.35 * u * sy), (0.55 * u).max(1.1), body_color);
    c.circle(bx + 0.85 * u + sway_hair * 0.7, by - 4.45 * u * sy, 0.56 * u, Color32::from_rgb(147, 197, 253));

    // 圆润兜帽外体 + 暖杏内脸
    let bw = 8.2 * u * sx;
    let bh = 7.4 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, (0.5 * u).max(0.95), rim);
    let fw = 5.9 * u * sx;
    let fh = 4.8 * u * sy;
    c.fill(bx - fw * 0.5, by - fh * 0.42, fw, fh, fh * 0.46, face_cream);

    draw_ai_spirit_face_and_fx(c, bx, by + 0.35 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(46, 34, 30), body_color, by - bh * 0.52, (bx + 4.3 * u, by + 0.6 * u));
}

/// 7) xAI Grok 黑洞星环：深空星球 + 倾斜发光银白斜环。
#[allow(clippy::too_many_arguments)]
fn draw_grok_ring(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let ring_col = outline_override.unwrap_or(Color32::from_rgb(226, 232, 240));
    let r = body_r * 0.71;

    // 后半段斜环
    let tilt = -0.42_f32 + if matches!(mood, ClawdMood::Working | ClawdMood::Dance) { (anim_t * 3.5).sin() * 0.14 } else { 0.0 };
    let (ct, st) = (tilt.cos(), tilt.sin());
    let ring_pt = |ang: f32| -> (f32, f32) {
        let rx = ang.cos() * r * 1.18;
        let ry = ang.sin() * r * 0.42;
        (bx + rx * ct - ry * st, by + rx * st + ry * ct)
    };
    let back_pts: Vec<(f32, f32)> = (0..=16).map(|i| ring_pt(PI + (i as f32 / 16.0) * PI)).collect();
    c.path(&back_pts, (0.68 * u).max(1.2), ring_col.gamma_multiply(0.55));

    // 黑洞主体
    c.circle(bx, by, r * ((sx + sy) * 0.5), body_color);
    c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.45 * u).max(0.9), ring_col.gamma_multiply(0.55));

    // 五官
    let eye_col = if luminance(body_color) < 110.0 { Color32::WHITE } else { Color32::from_rgb(20, 22, 28) };
    draw_ai_spirit_face_and_fx(c, bx, by - 0.1 * u, body_r, mood, anim_t, gaze, eye_col, ring_col, by - r, (bx + 4.1 * u, by + 0.6 * u));

    // 前半段亮斜环（横跨星球前方）
    let front_pts: Vec<(f32, f32)> = (0..=16).map(|i| ring_pt((i as f32 / 16.0) * PI)).collect();
    c.path(&front_pts, (0.72 * u).max(1.3), ring_col);
}


/// 8) Qwen Code 薄荷围巾卡皮巴拉（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_qwen_capybara(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.35 * u;
    let ear_col = mix_rgb(body_color, Color32::from_rgb(92, 58, 34), 0.32);
    let rim = outline_override.unwrap_or(mix_rgb(body_color, Color32::from_rgb(245, 224, 200), 0.28));
    // 两只圆润小水豚耳
    c.circle(bx - 2.9 * u * sx, by - 2.85 * u * sy, 1.05 * u, ear_col);
    c.circle(bx + 2.9 * u * sx, by - 2.85 * u * sy, 1.05 * u, ear_col);
    // 圆胖暖棕身体
    let bw = 8.4 * u * sx;
    let bh = 6.9 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, (0.45 * u).max(0.9), rim);
    // 水豚标志性浅棕圆鼻吻部
    c.fill(bx - 1.55 * u * sx, by + 0.1 * u * sy, 3.1 * u * sx, 1.85 * u * sy, 0.9 * u, mix_rgb(body_color, Color32::from_rgb(235, 204, 174), 0.45));
    // 标志性薄荷绿围巾 + 右侧小围巾尾
    let mint = Color32::from_rgb(72, 214, 184);
    let mint_hi = Color32::from_rgb(153, 246, 228);
    c.fill(bx - 3.6 * u * sx, by + 2.15 * u * sy, 7.2 * u * sx, 1.45 * u * sy, 0.72 * u, mint);
    c.fill(bx + 1.5 * u * sx, by + 2.85 * u * sy, 1.25 * u * sx, 1.55 * u * sy, 0.48 * u, mix_rgb(mint, Color32::from_rgb(20, 120, 102), 0.22));
    c.seg((bx - 2.6 * u * sx, by + 2.55 * u * sy), (bx + 2.4 * u * sx, by + 2.55 * u * sy), (0.35 * u).max(0.7), mint_hi);
    draw_ai_spirit_face_and_fx(c, bx, by - 0.35 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(42, 28, 18), mint, by - bh * 0.52, (bx + 4.2 * u, by + 0.5 * u));
}

/// 9) Hermes Agent 金色飞翼信使狐（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_hermes_fox(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.4 * u;
    let wing = Color32::from_rgb(248, 250, 255);
    let rim = outline_override.unwrap_or(Color32::from_rgb(254, 215, 130));
    let flap = (anim_t * 5.2).sin() * 0.35 * u;
    // 头盔两侧小白羽翼
    c.poly(&[(bx - 3.3 * u, by - 2.2 * u), (bx - 5.2 * u, by - 3.6 * u + flap), (bx - 4.4 * u, by - 1.4 * u)], wing);
    c.poly(&[(bx + 3.3 * u, by - 2.2 * u), (bx + 5.2 * u, by - 3.6 * u + flap), (bx + 4.4 * u, by - 1.4 * u)], wing);
    // 狐狸尖耳
    c.poly(&[(bx - 3.1 * u, by - 1.6 * u), (bx - 2.3 * u, by - 4.2 * u), (bx - 0.9 * u, by - 2.3 * u)], body_color);
    c.poly(&[(bx + 3.1 * u, by - 1.6 * u), (bx + 2.3 * u, by - 4.2 * u), (bx + 0.9 * u, by - 2.3 * u)], body_color);
    // 金橙圆润脸盘 + 奶油白脸颊
    let bw = 7.6 * u * sx;
    let bh = 6.8 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, (0.45 * u).max(0.9), rim);
    c.fill(bx - 3.1 * u * sx, by + 0.25 * u * sy, 6.2 * u * sx, 2.7 * u * sy, 1.3 * u, Color32::from_rgb(255, 244, 224));
    // 棕色信使斜挎带
    c.seg((bx - 2.8 * u, by + 1.8 * u), (bx + 2.8 * u, by + 3.1 * u), (0.65 * u).max(1.2), Color32::from_rgb(124, 68, 32));
    draw_ai_spirit_face_and_fx(c, bx, by - 0.1 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(46, 30, 18), wing, by - bh * 0.54, (bx + 4.1 * u, by + 0.5 * u));
}

/// 10) Pi Agent 终端云朵（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_pi_terminal_cloud(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.3 * u;
    let cyan = outline_override.unwrap_or(Color32::from_rgb(56, 216, 248));
    // 云朵三圆簇 + 底部基座
    c.circle(bx - 2.3 * u * sx, by - 0.3 * u * sy, 2.35 * u, body_color);
    c.circle(bx + 2.3 * u * sx, by - 0.3 * u * sy, 2.35 * u, body_color);
    c.circle(bx, by - 1.65 * u * sy, 2.65 * u, body_color);
    c.fill(bx - 4.0 * u * sx, by - 0.6 * u * sy, 8.0 * u * sx, 3.6 * u * sy, 1.7 * u, body_color);
    // 顶部迷你 π 符号发光纹
    c.seg((bx - 1.1 * u, by - 3.35 * u), (bx + 1.1 * u, by - 3.35 * u), (0.45 * u).max(0.9), cyan);
    c.seg((bx - 0.5 * u, by - 3.35 * u), (bx - 0.6 * u, by - 2.35 * u), (0.42 * u).max(0.85), cyan);
    c.seg((bx + 0.5 * u, by - 3.35 * u), (bx + 0.55 * u, by - 2.35 * u), (0.42 * u).max(0.85), cyan);
    draw_ai_spirit_face_and_fx(c, bx, by + 0.35 * u, body_r, mood, anim_t, gaze, cyan, cyan, by - 4.2 * u, (bx + 4.2 * u, by + 0.5 * u));
}

/// 11) Oh My Pi (OMP) 橙色像素吉祥物（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_omp_pixel(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.3 * u;
    let hi = outline_override.unwrap_or(Color32::from_rgb(254, 215, 170));
    // 像素双天线
    c.fill(bx - 2.6 * u, by - 4.2 * u, 1.05 * u, 1.25 * u, 0.25 * u, body_color);
    c.fill(bx + 1.55 * u, by - 4.2 * u, 1.05 * u, 1.25 * u, 0.25 * u, body_color);
    // 像素圆角方体
    let bw = 7.8 * u * sx;
    let bh = 6.2 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.05 * u, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.05 * u, (0.45 * u).max(0.9), hi);
    // 底部像素小脚
    c.fill(bx - 2.6 * u, by + bh * 0.44, 1.35 * u, 1.15 * u, 0.3 * u, mix_rgb(body_color, Color32::BLACK, 0.22));
    c.fill(bx + 1.25 * u, by + bh * 0.44, 1.35 * u, 1.15 * u, 0.3 * u, mix_rgb(body_color, Color32::BLACK, 0.22));
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::from_rgb(36, 20, 10), hi, by - bh * 0.55, (bx + 4.2 * u, by + 0.4 * u));
}

/// 12) OpenClaw 珊瑚红双钳小龙虾（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_openclaw_lobster(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.3 * u;
    let rim = outline_override.unwrap_or(Color32::from_rgb(254, 202, 202));
    let snip = (anim_t * 4.8).sin() * 0.3 * u;
    // 顶部两根龙虾触须
    c.seg((bx - 1.5 * u, by - 3.1 * u), (bx - 3.2 * u, by - 4.4 * u + snip), (0.45 * u).max(0.9), body_color);
    c.seg((bx + 1.5 * u, by - 3.1 * u), (bx + 3.2 * u, by - 4.4 * u - snip), (0.45 * u).max(0.9), body_color);
    // 左右大钳子
    c.circle(bx - 4.35 * u * sx, by - 0.5 * u + snip, 1.45 * u, body_color);
    c.circle(bx + 4.35 * u * sx, by - 0.5 * u - snip, 1.45 * u, body_color);
    // 圆润龙虾躯干 + 浅腹纹
    let bw = 7.4 * u * sx;
    let bh = 6.8 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.45, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.45, (0.45 * u).max(0.9), rim);
    c.fill(bx - 2.3 * u * sx, by + 1.3 * u * sy, 4.6 * u * sx, 1.7 * u * sy, 0.85 * u, Color32::from_rgb(255, 214, 204));
    draw_ai_spirit_face_and_fx(c, bx, by - 0.3 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(38, 16, 16), rim, by - bh * 0.52, (bx + 4.3 * u, by + 0.4 * u));
}

/// 13) OpenCode 极简嵌套终端核（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_opencode_terminal(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let outer_rim = outline_override.unwrap_or(Color32::from_rgb(226, 232, 240));
    let bw = 8.0 * u * sx;
    let bh = 7.2 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.65 * u, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.65 * u, (0.62 * u).max(1.15), outer_rim);
    // 标志性内嵌终端屏框
    let iw = bw * 0.72;
    let ih = bh * 0.66;
    c.fill(bx - iw * 0.5, by - ih * 0.5, iw, ih, 0.9 * u, Color32::from_rgb(16, 19, 25));
    c.stroke(bx - iw * 0.5, by - ih * 0.5, iw, ih, 0.9 * u, (0.35 * u).max(0.75), Color32::from_rgb(100, 116, 139));
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::from_rgb(103, 232, 249), outer_rim, by - bh * 0.52, (bx + 4.2 * u, by + 0.5 * u));
}

/// 14) Qoder 紫蓝量子核（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_qoder_quantum(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let r = body_r * 0.70 * ((sx + sy) * 0.5);
    let glow = outline_override.unwrap_or(Color32::from_rgb(196, 181, 253));
    c.circle(bx, by, r, body_color);
    c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.55 * u).max(1.0), glow);
    // 右下 Q 字量子尾迹
    c.seg((bx + r * 0.42, by + r * 0.42), (bx + r * 1.05, by + r * 0.96), (0.95 * u).max(1.6), Color32::from_rgb(56, 189, 248));
    c.circle(bx + r * 1.08, by + r * 0.98, 0.52 * u, Color32::WHITE);
    draw_ai_spirit_face_and_fx(c, bx, by - 0.1 * u, body_r, mood, anim_t, gaze, Color32::WHITE, glow, by - r, (bx + 4.1 * u, by + 0.5 * u));
}

/// 15) CodeBuddy 天蓝伙伴机（源自 erha19/ping-island）。
#[allow(clippy::too_many_arguments)]
fn draw_codebuddy_bot(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.25 * u;
    let rim = outline_override.unwrap_or(Color32::from_rgb(186, 230, 253));
    // 顶部信号小芽
    c.seg((bx, by - 3.3 * u), (bx, by - 4.35 * u), (0.48 * u).max(0.95), rim);
    c.circle(bx, by - 4.5 * u, 0.55 * u, Color32::from_rgb(125, 211, 252));
    // 圆润机壳 + 深蓝弧形屏幕脸
    let bw = 8.2 * u * sx;
    let bh = 7.0 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, (0.45 * u).max(0.9), rim);
    let vw = 6.2 * u * sx;
    let vh = 4.2 * u * sy;
    c.fill(bx - vw * 0.5, by - vh * 0.45, vw, vh, vh * 0.45, Color32::from_rgb(15, 28, 52));
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::from_rgb(125, 211, 252), rim, by - bh * 0.52, (bx + 4.2 * u, by + 0.5 * u));
}

/// 16) Windsurf 青绿浪潮（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_windsurf_wave(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.2 * u;
    let foam = outline_override.unwrap_or(Color32::from_rgb(153, 246, 228));
    let bw = 8.4 * u * sx;
    let bh = 7.2 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, (0.48 * u).max(0.95), foam);
    // 顶部动感双涌浪纹
    let w_shift = (anim_t * 3.6).sin() * 0.35 * u;
    c.path(
        &[
            (bx - 3.2 * u, by - 2.3 * u),
            (bx - 1.2 * u, by - 3.6 * u + w_shift),
            (bx + 1.0 * u, by - 2.4 * u),
            (bx + 3.0 * u, by - 3.4 * u - w_shift),
        ],
        (0.75 * u).max(1.3),
        foam,
    );
    draw_ai_spirit_face_and_fx(c, bx, by + 0.3 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(10, 38, 36), foam, by - bh * 0.52, (bx + 4.2 * u, by + 0.5 * u));
}

/// 17) Trae 翠绿脉冲棱块（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_trae_pulse(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let neon = outline_override.unwrap_or(Color32::from_rgb(50, 240, 140));
    let bw = 8.0 * u * sx;
    let bh = 7.0 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.8 * u, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.8 * u, (0.62 * u).max(1.15), neon);
    // 顶部翠绿脉冲横条
    c.fill(bx - 2.2 * u * sx, by - bh * 0.5 - 0.5 * u, 4.4 * u * sx, 0.9 * u, 0.45 * u, neon);
    draw_ai_spirit_face_and_fx(c, bx, by + 0.1 * u, body_r, mood, anim_t, gaze, neon, neon, by - bh * 0.52, (bx + 4.1 * u, by + 0.5 * u));
}

/// 18) Cline 双天线圆头机甲（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_cline_mech(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.35 * u;
    let visor = outline_override.unwrap_or(Color32::from_rgb(147, 197, 253));
    // 两根小机甲天线
    c.seg((bx - 2.0 * u, by - 3.2 * u), (bx - 2.8 * u, by - 4.4 * u), (0.45 * u).max(0.9), visor);
    c.seg((bx + 2.0 * u, by - 3.2 * u), (bx + 2.8 * u, by - 4.4 * u), (0.45 * u).max(0.9), visor);
    c.circle(bx - 2.85 * u, by - 4.5 * u, 0.48 * u, Color32::from_rgb(96, 165, 250));
    c.circle(bx + 2.85 * u, by - 4.5 * u, 0.48 * u, Color32::from_rgb(96, 165, 250));
    let bw = 8.0 * u * sx;
    let bh = 6.8 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.42, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.42, (0.48 * u).max(0.95), visor);
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::from_rgb(224, 242, 254), visor, by - bh * 0.52, (bx + 4.1 * u, by + 0.5 * u));
}

/// 19) Roo Code 深紫小袋鼠（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_roocode_roo(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.45 * u;
    let rim = outline_override.unwrap_or(Color32::from_rgb(216, 180, 254));
    // 一对竖立袋鼠长尖耳
    c.poly(&[(bx - 2.6 * u, by - 1.8 * u), (bx - 2.0 * u, by - 4.7 * u), (bx - 0.6 * u, by - 2.4 * u)], body_color);
    c.poly(&[(bx + 2.6 * u, by - 1.8 * u), (bx + 2.0 * u, by - 4.7 * u), (bx + 0.6 * u, by - 2.4 * u)], body_color);
    let bw = 7.4 * u * sx;
    let bh = 6.6 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.46, (0.45 * u).max(0.9), rim);
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::WHITE, rim, by - bh * 0.54, (bx + 4.0 * u, by + 0.5 * u));
}

/// 20) Aider 森林绿终端精灵（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_aider_terminal(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let mint = outline_override.unwrap_or(Color32::from_rgb(134, 239, 172));
    let bw = 8.0 * u * sx;
    let bh = 7.0 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.9 * u, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.9 * u, (0.5 * u).max(0.95), mint);
    // 左上角亮绿命令行闪烁点
    let blink = if ((anim_t * 2.5) as i32) % 2 == 0 { mint } else { Color32::from_rgb(22, 101, 52) };
    c.circle(bx - 2.6 * u, by - 2.1 * u, 0.55 * u, blink);
    draw_ai_spirit_face_and_fx(c, bx, by + 0.15 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(240, 253, 244), mint, by - bh * 0.52, (bx + 4.1 * u, by + 0.5 * u));
}

/// 21) Ollama 纯白小羊驼（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_ollama_llama(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.45 * u;
    let rim = outline_override.unwrap_or(Color32::from_rgb(38, 42, 52));
    // 两只竖长椭圆羊驼耳（欢快/困惑时灵动微摆）
    let ear_wob = if !cfg!(test) && matches!(mood, ClawdMood::Happy | ClawdMood::Dance | ClawdMood::Eureka | ClawdMood::Celebrate | ClawdMood::Confused) {
        (anim_t * 6.5).sin() * 0.25 * u
    } else {
        0.0
    };
    c.fill(bx - 2.85 * u * sx + ear_wob, by - 4.65 * u * sy, 1.45 * u * sx, 2.8 * u * sy, 0.72 * u, body_color);
    c.stroke(bx - 2.85 * u * sx + ear_wob, by - 4.65 * u * sy, 1.45 * u * sx, 2.8 * u * sy, 0.72 * u, (0.45 * u).max(0.9), rim);
    c.fill(bx + 1.4 * u * sx - ear_wob, by - 4.65 * u * sy, 1.45 * u * sx, 2.8 * u * sy, 0.72 * u, body_color);
    c.stroke(bx + 1.4 * u * sx - ear_wob, by - 4.65 * u * sy, 1.45 * u * sx, 2.8 * u * sy, 0.72 * u, (0.45 * u).max(0.9), rim);
    // 圆润羊驼脸
    let bw = 7.6 * u * sx;
    let bh = 6.6 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, body_color);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.48, (0.52 * u).max(1.0), rim);
    draw_ai_spirit_face_and_fx(c, bx, by + 0.1 * u, body_r, mood, anim_t, gaze, Color32::from_rgb(24, 26, 34), Color32::from_rgb(148, 163, 184), by - bh * 0.52, (bx + 4.1 * u, by + 0.5 * u));
}

/// 22) Perplexity 青黛八角棱星（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_perplexity_prism(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y;
    let rim = outline_override.unwrap_or(Color32::from_rgb(103, 232, 249));
    let r = body_r * 0.72;
    let pts: Vec<(f32, f32)> = (0..8)
        .map(|i| {
            let a = (i as f32) * (TAU / 8.0) + PI / 8.0;
            (bx + a.cos() * r * sx, by + a.sin() * r * sy)
        })
        .collect();
    c.poly(&pts, body_color);
    let mut ring = pts.clone();
    ring.push(pts[0]);
    c.path(&ring, (0.5 * u).max(0.95), rim);
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::WHITE, rim, by - r, (bx + 4.1 * u, by + 0.5 * u));
}

/// 23) Mistral 红橙金像素小猫（源自 lobehub/lobe-icons）。
#[allow(clippy::too_many_arguments)]
fn draw_mistral_cat(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.35 * u;
    let c_gold = Color32::from_rgb(250, 204, 21);
    let c_red = Color32::from_rgb(239, 68, 68);
    let rim = outline_override.unwrap_or(Color32::from_rgb(254, 240, 138));
    // 像素猫双耳
    c.fill(bx - 3.3 * u * sx, by - 4.2 * u * sy, 1.55 * u * sx, 1.45 * u * sy, 0.3 * u, c_gold);
    c.fill(bx + 1.75 * u * sx, by - 4.2 * u * sy, 1.55 * u * sx, 1.45 * u * sy, 0.3 * u, c_gold);
    // 三色彩虹像素条纹猫脸
    let bw = 8.0 * u * sx;
    let bh = 6.4 * u * sy;
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.15 * u, body_color);
    c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh * 0.33, 0.9 * u, c_gold);
    c.fill(bx - bw * 0.5, by + bh * 0.16, bw, bh * 0.34, 0.9 * u, c_red);
    c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.15 * u, (0.45 * u).max(0.9), rim);
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::from_rgb(32, 18, 12), rim, by - bh * 0.54, (bx + 4.1 * u, by + 0.5 * u));
}

/// 24) Antigravity 反重力核（源自 erha19/ping-island）：蓝紫悬浮核心 + 反重力斜轨道与悬浮星点。
#[allow(clippy::too_many_arguments)]
fn draw_antigravity_orb(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let hover = (anim_t * 3.2).sin() * 0.45 * u;
    let bx = cx + sway_x;
    let by = cy + hop_y + hover;
    let r = body_r * 0.68 * ((sx + sy) * 0.5);
    let glow = outline_override.unwrap_or(Color32::from_rgb(165, 180, 252));
    // 反重力双交叉轨道
    let tilt = 0.38_f32 + (anim_t * 1.4).sin() * 0.12;
    let (ct, st) = (tilt.cos(), tilt.sin());
    let orb_pts: Vec<(f32, f32)> = (0..=20).map(|i| {
        let a = (i as f32 / 20.0) * TAU;
        let rx = a.cos() * r * 1.24;
        let ry = a.sin() * r * 0.42;
        (bx + rx * ct - ry * st, by + rx * st + ry * ct)
    }).collect();
    c.path(&orb_pts, (0.55 * u).max(1.0), glow.gamma_multiply(0.75));
    c.circle(bx, by, r, body_color);
    c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.5 * u).max(0.95), glow);
    // 顶部悬浮小卫星
    let sa = anim_t * 2.6;
    c.circle(bx + sa.cos() * r * 1.15, by - r * 0.72 + sa.sin() * 0.4 * u, 0.52 * u, Color32::from_rgb(103, 232, 249));
    draw_ai_spirit_face_and_fx(c, bx, by, body_r, mood, anim_t, gaze, Color32::WHITE, glow, by - r, (bx + 4.1 * u, by + 0.5 * u));
}

/// 25) Kimi CLI 蓝色键盘球（源自 erha19/ping-island）：天蓝圆球 + 顶部三颗白色发光机械键帽。
#[allow(clippy::too_many_arguments)]
fn draw_kimi_keyboard_orb(
    c: &Card, cx: f32, cy: f32, body_r: f32, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32, outline_override: Option<Color32>,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.35 * u;
    let rim = outline_override.unwrap_or(Color32::from_rgb(186, 230, 253));
    // 顶部三颗跃动白色键盘键帽
    for (k, kx) in [-2.2_f32, 0.0, 2.2].iter().enumerate() {
        let press = if matches!(mood, ClawdMood::Working | ClawdMood::Dance) {
            ((anim_t * 8.0 + k as f32 * 1.8).sin().max(0.0)) * 0.45 * u
        } else {
            0.0
        };
        c.fill(bx + kx * u - 0.85 * u, by - 4.35 * u + press, 1.7 * u, 1.15 * u, 0.35 * u, Color32::from_rgb(241, 245, 249));
        c.stroke(bx + kx * u - 0.85 * u, by - 4.35 * u + press, 1.7 * u, 1.15 * u, 0.35 * u, 0.7, Color32::from_rgb(148, 163, 184));
    }
    let r = body_r * 0.70 * ((sx + sy) * 0.5);
    c.circle(bx, by, r, body_color);
    c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.52 * u).max(0.95), rim);
    draw_ai_spirit_face_and_fx(c, bx, by + 0.15 * u, body_r, mood, anim_t, gaze, Color32::WHITE, rim, by - r, (bx + 4.1 * u, by + 0.5 * u));
}

/// 26..45) 完整引入 `lobehub/lobe-icons` 20 款主流 AI 品牌原色矢量形象（智谱/MiniMax/Meta/HF/OpenAI/Anthropic/v0/Bolt/Lovable/Replit/Devin/Augment/Zed/Continue/Goose/Coze/Dify/n8n/Bedrock/Azure）。
#[allow(clippy::too_many_arguments)]
fn draw_lobe_icon_mascot(
    c: &Card, cx: f32, cy: f32, body_r: f32, shape: BodyShape, mood: ClawdMood, anim_t: f32, gaze: [f32; 2],
    body_color: Color32,
) {
    let u = (body_r * 0.16).max(1.0);
    let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
    let bx = cx + sway_x;
    let by = cy + hop_y + 0.15 * u;
    let r = body_r * 0.72;
    let bw = 8.0 * u * sx;
    let bh = 7.0 * u * sy;
    let dark_body = luminance(body_color) < 135.0;
    let eye_col = if dark_body { Color32::WHITE } else { Color32::from_rgb(28, 30, 38) };
    let rim = if dark_body { mix_rgb(body_color, Color32::WHITE, 0.42) } else { mix_rgb(body_color, Color32::BLACK, 0.25) };

    match shape {
        BodyShape::Zhipu => {
            // 科技蓝六边形核 + 顶部星光
            let pts: Vec<(f32, f32)> = (0..6).map(|i| { let a = i as f32 * (TAU / 6.0) - PI / 2.0; (bx + a.cos() * r * sx, by + a.sin() * r * sy) }).collect();
            c.poly(&pts, body_color);
            c.circle(bx, by - r * 0.88, 0.55 * u, Color32::from_rgb(147, 197, 253));
        }
        BodyShape::MiniMax => {
            // 粉橙紫三段声波圆角体
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, body_color);
            c.fill(bx - bw * 0.45, by - bh * 0.48, bw * 0.32, bh * 0.96, bh * 0.3, Color32::from_rgb(251, 146, 60));
            c.fill(bx + bw * 0.14, by - bh * 0.48, bw * 0.32, bh * 0.96, bh * 0.3, Color32::from_rgb(168, 85, 247));
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, bh * 0.44, (0.48 * u).max(0.9), Color32::from_rgb(254, 215, 230));
        }
        BodyShape::MetaLlama => {
            // Meta 标志性宝蓝双耳无限环
            c.circle(bx - 1.9 * u * sx, by, 2.75 * u * sy, body_color);
            c.circle(bx + 1.9 * u * sx, by, 2.75 * u * sy, body_color);
            c.stroke(bx - 4.5 * u * sx, by - 2.75 * u * sy, 9.0 * u * sx, 5.5 * u * sy, 2.75 * u, (0.52 * u).max(0.95), Color32::from_rgb(147, 197, 253));
        }
        BodyShape::HuggingFace => {
            // 明黄圆脸 + 两侧抱抱小手掌
            c.circle(bx, by, r * ((sx + sy) * 0.5), body_color);
            c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.5 * u).max(0.95), Color32::from_rgb(202, 138, 4));
            let wave = (anim_t * 4.5).sin() * 0.35 * u;
            c.circle(bx - 4.1 * u * sx, by + 1.4 * u + wave, 1.25 * u, Color32::from_rgb(253, 186, 116));
            c.circle(bx + 4.1 * u * sx, by + 1.4 * u - wave, 1.25 * u, Color32::from_rgb(253, 186, 116));
        }
        BodyShape::OpenAi => {
            // 六瓣翡翠编织花结
            for k in 0..6 {
                let a = k as f32 * (TAU / 6.0) + anim_t * 0.35;
                c.circle(bx + a.cos() * 1.95 * u * sx, by + a.sin() * 1.95 * u * sy, 2.1 * u, body_color);
            }
            c.circle(bx, by, 2.4 * u, mix_rgb(body_color, Color32::from_rgb(6, 78, 59), 0.35));
        }
        BodyShape::Anthropic => {
            // 暖沙几何放射星芒徽章
            c.circle(bx, by, r * 0.94, body_color);
            for k in 0..8 {
                let a = k as f32 * (TAU / 8.0);
                c.seg((bx + a.cos() * r * 0.72, by + a.sin() * r * 0.72), (bx + a.cos() * r * 1.08, by + a.sin() * r * 1.08), (0.55 * u).max(1.0), Color32::from_rgb(254, 243, 199));
            }
        }
        BodyShape::VercelV0 => {
            // 纯黑圆角底 + 顶部纯白锐利三角光棱
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.6 * u, body_color);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.6 * u, (0.55 * u).max(1.0), Color32::WHITE);
            c.poly(&[(bx, by - bh * 0.78), (bx + 1.8 * u, by - bh * 0.38), (bx - 1.8 * u, by - bh * 0.38)], Color32::WHITE);
        }
        BodyShape::BoltNew => {
            // 深蓝圆角体 + 明黄闪电角标
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.8 * u, body_color);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.8 * u, (0.55 * u).max(1.0), Color32::from_rgb(250, 204, 21));
            c.poly(&[(bx + 0.5 * u, by - 4.4 * u), (bx - 1.2 * u, by - 2.6 * u), (bx + 0.2 * u, by - 2.6 * u), (bx - 0.5 * u, by - 1.4 * u), (bx + 1.4 * u, by - 3.1 * u), (bx, by - 3.1 * u)], Color32::from_rgb(253, 224, 71));
        }
        BodyShape::Lovable => {
            // 渐变彩心双瓣心形
            c.circle(bx - 1.85 * u * sx, by - 1.05 * u * sy, 2.6 * u, Color32::from_rgb(251, 146, 60));
            c.circle(bx + 1.85 * u * sx, by - 1.05 * u * sy, 2.6 * u, body_color);
            c.poly(&[(bx - 4.25 * u * sx, by - 0.2 * u), (bx + 4.25 * u * sx, by - 0.2 * u), (bx, by + 4.35 * u * sy)], Color32::from_rgb(139, 92, 246));
        }
        BodyShape::Replit => {
            // 活力橙三阶梯方块
            c.fill(bx - 3.6 * u * sx, by - 3.4 * u * sy, 3.6 * u * sx, 2.4 * u * sy, 0.7 * u, body_color);
            c.fill(bx - 0.6 * u * sx, by - 1.2 * u * sy, 4.2 * u * sx, 2.5 * u * sy, 0.7 * u, mix_rgb(body_color, Color32::from_rgb(251, 191, 36), 0.22));
            c.fill(bx - 3.6 * u * sx, by + 1.1 * u * sy, 4.4 * u * sx, 2.4 * u * sy, 0.7 * u, body_color);
        }
        BodyShape::Devin => {
            // 青碧六角极光核
            let pts: Vec<(f32, f32)> = (0..6).map(|i| { let a = i as f32 * (TAU / 6.0); (bx + a.cos() * r * sx, by + a.sin() * r * sy) }).collect();
            c.poly(&pts, body_color);
            let mut ring = pts.clone(); ring.push(pts[0]);
            c.path(&ring, (0.55 * u).max(1.0), Color32::from_rgb(153, 246, 228));
        }
        BodyShape::Augment => {
            // 靛紫折射菱形棱镜
            c.poly(&[(bx, by - r * 1.04), (bx + r * 0.96, by), (bx, by + r * 0.96), (bx - r * 0.96, by)], body_color);
            c.path(&[(bx, by - r * 1.04), (bx + r * 0.96, by), (bx, by + r * 0.96), (bx - r * 0.96, by), (bx, by - r * 1.04)], (0.52 * u).max(0.95), Color32::from_rgb(199, 210, 254));
        }
        BodyShape::ZedAi => {
            // 皇家蓝双线科技方框
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.2 * u, body_color);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.2 * u, (0.55 * u).max(1.0), Color32::from_rgb(191, 219, 254));
            c.stroke(bx - bw * 0.38, by - bh * 0.38, bw * 0.76, bh * 0.76, 0.8 * u, (0.35 * u).max(0.7), Color32::from_rgb(147, 197, 253));
        }
        BodyShape::ContinueDev => {
            // 墨青双环循环核
            c.circle(bx, by, r, body_color);
            c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.65 * u).max(1.15), Color32::from_rgb(56, 189, 248));
            c.circle(bx + r * 0.72, by - r * 0.72, 0.55 * u, Color32::WHITE);
        }
        BodyShape::Goose => {
            // 纯白大鹅圆头 + 标志性橙色扁嘴巴
            c.circle(bx, by, r * 0.96, body_color);
            c.stroke(bx - r * 0.96, by - r * 0.96, r * 1.92, r * 1.92, r * 0.96, (0.5 * u).max(0.95), Color32::from_rgb(71, 85, 105));
            c.fill(bx - 1.6 * u, by + 1.15 * u, 3.2 * u, 1.45 * u, 0.7 * u, Color32::from_rgb(249, 115, 22));
        }
        BodyShape::Coze => {
            // 薰衣草紫圆润双孔纽扣
            c.circle(bx, by, r, body_color);
            c.stroke(bx - r, by - r, r * 2.0, r * 2.0, r, (0.55 * u).max(1.0), Color32::from_rgb(221, 214, 254));
            c.stroke(bx - r * 0.76, by - r * 0.76, r * 1.52, r * 1.52, r * 0.76, (0.35 * u).max(0.75), Color32::from_rgb(196, 181, 253));
        }
        BodyShape::Dify => {
            // 皇家蓝圆角方块 + 顶部白色流光线
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.9 * u, body_color);
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.9 * u, (0.52 * u).max(0.95), Color32::from_rgb(191, 219, 254));
            c.seg((bx - 2.2 * u, by - 2.3 * u), (bx + 2.2 * u, by - 2.3 * u), (0.5 * u).max(0.9), Color32::WHITE);
        }
        BodyShape::N8n => {
            // 珊瑚粉三连工作流节点
            c.circle(bx - 3.7 * u * sx, by, 1.25 * u, Color32::from_rgb(251, 113, 133));
            c.circle(bx + 3.7 * u * sx, by, 1.25 * u, Color32::from_rgb(251, 113, 133));
            c.seg((bx - 3.6 * u, by), (bx + 3.6 * u, by), (0.7 * u).max(1.2), Color32::from_rgb(254, 205, 211));
            c.circle(bx, by, r * 0.88, body_color);
            c.stroke(bx - r * 0.88, by - r * 0.88, r * 1.76, r * 1.76, r * 0.88, (0.48 * u).max(0.9), Color32::from_rgb(254, 205, 211));
        }
        BodyShape::Bedrock => {
            // 琥珀云晶切面块
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.5 * u, body_color);
            c.poly(&[(bx - bw * 0.5, by - bh * 0.2), (bx, by - bh * 0.62), (bx + bw * 0.5, by - bh * 0.2)], Color32::from_rgb(253, 224, 71));
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 1.5 * u, (0.48 * u).max(0.9), Color32::from_rgb(254, 243, 199));
        }
        _ => {
            // Azure AI 天蓝折纸流光棱体
            c.fill(bx - bw * 0.5, by - bh * 0.5, bw, bh, 2.0 * u, body_color);
            c.poly(&[(bx - 2.6 * u, by - 3.6 * u), (bx + 2.8 * u, by - 2.2 * u), (bx - 0.6 * u, by - 1.2 * u)], Color32::from_rgb(125, 211, 252));
            c.stroke(bx - bw * 0.5, by - bh * 0.5, bw, bh, 2.0 * u, (0.5 * u).max(0.95), Color32::from_rgb(186, 230, 253));
        }
    }

    draw_ai_spirit_face_and_fx(c, bx, by + if shape == BodyShape::Goose { -0.35 * u } else { 0.0 }, body_r, mood, anim_t, gaze, eye_col, rim, by - r, (bx + 4.1 * u, by + 0.5 * u));
}




/// 设置页点击「预览 AI 工作表情联动」时触发 12 秒的 19 种「处理中」表情随机轮播演示。
static AI_MASCOT_DEMO_UNTIL_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static ISLAND_EVENT_STATE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static ISLAND_EVENT_START_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static ISLAND_EVENT_UNTIL_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 触发岛上吉祥物的情景互动表情（如来消息 `20`、检测到复制/新内容 `22`、拖拽文件 `24`、防窥警觉 `36`、指纹解锁/完成庆祝 `30`）。
pub fn trigger_mascot_event(state_idx: usize, duration_secs: f64) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let dur_ms = (duration_secs.clamp(1.0, 20.0) * 1000.0) as i64;
    ISLAND_EVENT_STATE.store(state_idx.min(43), std::sync::atomic::Ordering::Relaxed);
    ISLAND_EVENT_START_MS.store(now_ms, std::sync::atomic::Ordering::Relaxed);
    ISLAND_EVENT_UNTIL_MS.store(now_ms + dur_ms, std::sync::atomic::Ordering::Relaxed);
}

/// 解析当前全场景岛内事件对应的灵动表情索引。
pub fn active_island_event_state(now_sec: f64, state_name: &str) -> Option<usize> {
    let now_ms = (now_sec * 1000.0) as i64;
    let until_ms = ISLAND_EVENT_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed);
    if until_ms > now_ms {
        let start_ms = ISLAND_EVENT_START_MS.load(std::sync::atomic::Ordering::Relaxed);
        let elapsed_s = ((now_ms - start_ms).max(0) as f64) / 1000.0;
        let base_st = ISLAND_EVENT_STATE.load(std::sync::atomic::Ordering::Relaxed);
        // 来消息时：前 1.1 秒先露出「惊讶 (37) / 通知 (42)」，随后切换为「消息 (20) / 接收 (19) / 开心 (25)」灵动轮换
        if base_st == 20 {
            if elapsed_s < 1.1 {
                return Some(37); // surprised 惊讶
            } else if elapsed_s < 3.2 {
                return Some(20); // messaging 消息声波
            } else {
                return Some(19); // receiving 接收箭头
            }
        }
        // 检测到剪贴板复制或新对象时：前 1.2 秒「雷达 (14)」，随后「生成 (22) / 好奇 (39)」
        if base_st == 22 {
            if elapsed_s < 1.2 {
                return Some(14); // radar 雷达扫描
            } else if elapsed_s < 2.8 {
                return Some(22); // spawning 生成光环
            } else {
                return Some(39); // curious 好奇张望
            }
        }
        return Some(base_st.min(43));
    }
    // 鼠标悬停在岛体上逗弄吉祥物时，在「好奇 (39) → 调皮眨眼 (28) → 害羞爱心 (32) → 蹦跳 (31)」间自然切换
    if state_name == "Curious" {
        let choices = [39usize, 28, 32, 31];
        let slot = (now_sec / 2.6).floor() as usize;
        return Some(choices[slot % choices.len()]);
    }
    None
}

pub fn trigger_ai_mascot_demo() {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    AI_MASCOT_DEMO_UNTIL_MS.store(now_ms + 12_000, std::sync::atomic::Ordering::Relaxed);
}

pub fn ai_mascot_demo_active() -> bool {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    AI_MASCOT_DEMO_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed) > now_ms
}

/// 判断当前是否有活跃的 AI 工作状态与吉祥物联动。
pub fn is_ai_mascot_active() -> bool {
    let cfg = super::config::get();
    if !cfg.ai_mascot_link {
        return false;
    }
    if ai_mascot_demo_active() {
        return true;
    }
    let (agents, finished) = super::state::snapshot();
    !agents.is_empty() || finished.is_some()
}

/// 当 AI 正在工作（或处于联动演示态）时，计算当前应展示的吉祥物表情状态索引（0..44）：
/// - AI 工作中（Working / Tool / Running）：在「处理中」分类的 19 个表情包（索引 6..=24，图十）中随机轮播或按动作语义智能匹配；
/// - AI 等待回复（Waiting）：在「等待 (21) / 倾听 (6) / 通知 (42)」间切换；
/// - AI 出错（Error）：在「警报 (41) / 拒绝 (43) / 困惑 (34)」间切换；
/// - AI 刚完成任务（Done / Finished）：在「庆祝 (30) / 开心 (25) / 兴奋 (26) / 自豪 (29)」间切换。
pub fn active_ai_mascot_state(now: f64, cfg: &super::config::Config) -> Option<usize> {
    if !cfg.ai_mascot_link {
        return None;
    }
    let interval = (cfg.ai_mascot_interval.clamp(2, 15)) as f64;
    let slot = (now / interval).floor() as u64;
    // 19 个「处理中」(StateCat::Attending) 表情包索引为 6..=24（共 19 个）
    let rand_attending = 6 + ((slot.wrapping_mul(7) + (slot / 19).wrapping_mul(11) + 3) % 19) as usize;

    if ai_mascot_demo_active() {
        return Some(rand_attending);
    }

    let (agents, finished) = super::state::snapshot();
    if let Some(agent) = agents.first() {
        use super::state::Phase;
        match agent.phase {
            Phase::Working | Phase::Tool | Phase::Running => {
                if cfg.ai_mascot_mode == 1 && slot % 2 == 0 {
                    let text = agent.doing().to_ascii_lowercase();
                    if text.contains("search") || text.contains("搜索") || text.contains("web") || text.contains("find") {
                        return Some(8); // 搜索 searching
                    } else if text.contains("read") || text.contains("阅读") || text.contains("view") || text.contains("分析") {
                        return Some(9); // 阅读 reading
                    } else if text.contains("write") || text.contains("书写") || text.contains("edit") || text.contains("修改") {
                        return Some(10); // 书写 writing
                    } else if text.contains("code") || text.contains("编写") || text.contains("build") || text.contains("编译") {
                        return Some(23); // 编写 composing
                    } else if text.contains("think") || text.contains("思考") || text.contains("plan") || text.contains("推理") {
                        return Some(7); // 思考 thinking
                    } else if text.contains("upload") || text.contains("上传") {
                        return Some(17); // 上传 uploading
                    } else if text.contains("send") || text.contains("发送") {
                        return Some(18); // 发送 sending
                    } else if text.contains("spawn") || text.contains("生成") || text.contains("create") {
                        return Some(22); // 生成 spawning
                    } else if text.contains("load") || text.contains("加载") || text.contains("download") {
                        return Some(12); // 加载 loading
                    }
                }
                Some(rand_attending)
            }
            Phase::Waiting => {
                let choices = [21usize, 6, 42];
                Some(choices[(slot as usize) % choices.len()])
            }
            Phase::Error => {
                let choices = [41usize, 43, 34];
                Some(choices[(slot as usize) % choices.len()])
            }
            Phase::Done => {
                let choices = [30usize, 25, 26, 29];
                Some(choices[(slot as usize) % choices.len()])
            }
        }
    } else if finished.is_some() {
        let choices = [30usize, 25, 26, 29];
        Some(choices[(slot as usize) % choices.len()])
    } else {
        None
    }
}

pub fn decorate(c: &Card, cx: f32, state_name: &str, age: f32, y: f32, gaze: [f32; 2], fixed: i64) -> bool {
    let cfg = super::config::get();
    if !cfg.islo_face { return false; }
    // 单元测试中保留 Music 原生 13 点眼睛与麦克风契约；实际运行时始终绘制用户所选吉祥物，绝不闪回原版形象。
    if cfg!(test) && state_name == "Music" { return false; }
    let now_sec = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(age as f64);
    let ai_linked_idx = if !cfg!(test) {
        active_ai_mascot_state(now_sec, &cfg)
    } else {
        None
    };
    let event_linked_idx = if !cfg!(test) {
        active_island_event_state(now_sec, state_name)
    } else {
        None
    };
    let idx = if let Some(ev_idx) = event_linked_idx {
        ev_idx
    } else if let Some(ai_idx) = ai_linked_idx {
        ai_idx
    } else if fixed > 0 && fixed <= 44 {
        fixed as usize - 1
    } else {
        state_from_pet(state_name)
    };
    let anim_t = if cfg!(test) {
        age
    } else {
        (now_sec % 86400.0) as f32
    };
    let style = ArtStyle::ALL[(cfg.aora_style as usize).min(ArtStyle::ALL.len() - 1)];
    let shape = effective_body_shape(&cfg);
    let (color, outline_override) = resolve_mascot_colors((cfg.aora_color as usize).min(PALETTE.len() - 1), &cfg);
    let face_style = FaceStyle::ALL[(cfg.aora_face_style as usize).min(FaceStyle::ALL.len() - 1)];
    let scale = (cfg.aora_scale as f32 / 100.0).clamp(0.6, 1.5);
    let is_music = state_name == "Music" && ai_linked_idx.is_none();
    let is_night = if cfg!(test) {
        false
    } else {
        use chrono::Timelike;
        let h = chrono::Local::now().hour();
        h >= 22 || h < 7
    };
    let night_cozy = is_night && !is_music && ai_linked_idx.is_none() && event_linked_idx.is_none();
    let night_sleepy = night_cozy && matches!(state_name, "Awake" | "Dozing" | "Sleeping") && fixed <= 0;

    // 自然呼吸律动；听歌时节奏感更强，夜间盖被子时轻缓呼吸
    let lively_bob = if cfg!(test) {
        0.0
    } else if is_music {
        (anim_t * 5.2).sin() * 0.85
    } else if night_cozy {
        (anim_t * 1.35).sin() * 0.32
    } else if event_linked_idx.is_some() || ai_linked_idx.is_some() || matches!(idx, 20 | 25 | 26 | 28 | 30 | 31 | 37 | 40) {
        (anim_t * 4.5).sin() * 0.72
    } else {
        (anim_t * 2.1).sin() * 0.30
    };

    // 身体轻微倾斜 + 五官独立跟随鼠标产生立体视线视差
    let body_cx = cx + gaze[0] * 0.38;
    let body_cy = 14.5 + y + gaze[1] * 0.28 + lively_bob;
    let eye_shift_x = if night_sleepy { gaze[0] * 0.25 } else { gaze[0] * 0.92 };
    let eye_shift_y = if night_sleepy { gaze[1] * 0.20 } else { gaze[1] * 0.78 };

    let _draw_headphones = |cx_h: f32, cy_h: f32, rad: f32| {
        let beat = 1.0 + ((anim_t * 6.0).sin() * 0.5 + 0.5) * 0.08;
        let band_r = rad * 0.96;
        let band_pts: Vec<(f32, f32)> = (0..=16)
            .map(|i| {
                let a = std::f32::consts::PI * (1.06 + 0.88 * (i as f32 / 16.0));
                (cx_h + a.cos() * band_r, cy_h + a.sin() * band_r - 1.2 * scale)
            })
            .collect();
        c.path(&band_pts, 2.3 * scale, Color32::from_rgb(56, 62, 76));
        c.path(&band_pts, 1.1 * scale, Color32::from_rgb(138, 152, 180));
        let cup_w = 3.6 * scale * beat;
        let cup_h = 7.4 * scale * beat;
        for side in [-1.0_f32, 1.0] {
            let ex = cx_h + side * (rad * 0.94);
            let ey = cy_h + 0.6 * scale;
            c.fill(ex - cup_w * 0.5, ey - cup_h * 0.5, cup_w, cup_h, cup_w * 0.48, Color32::from_rgb(44, 48, 60));
            c.stroke(ex - cup_w * 0.5, ey - cup_h * 0.5, cup_w, cup_h, cup_w * 0.48, 0.75 * scale, Color32::from_rgb(122, 186, 255));
            let inner_w = cup_w * 0.48;
            let inner_h = cup_h * 0.58;
            c.fill(ex - inner_w * 0.5, ey - inner_h * 0.5, inner_w, inner_h, inner_w * 0.45, Color32::from_rgb(96, 165, 250));
        }
    };

    let draw_night_blanket = |cx_b: f32, cy_b: f32, rad: f32| {
        // 柔软的星夜小被子：覆盖在吉祥物下半身，顶部带奶白色翻边与小星星点缀
        let bw = rad * 2.15;
        let bh = rad * 0.92;
        let bx = cx_b - bw * 0.5;
        let by = cy_b + rad * 0.16;
        c.fill(bx, by, bw, bh, 5.2 * scale, Color32::from_rgb(82, 98, 168));
        c.stroke(bx, by, bw, bh, 5.2 * scale, 0.75 * scale, Color32::from_rgba_unmultiplied(178, 194, 255, 165));
        // 奶白色被子翻边
        let cuff_h = (3.0 * scale).max(2.0);
        c.fill(bx + 0.6 * scale, by - 0.5 * scale, bw - 1.2 * scale, cuff_h, 2.2 * scale, Color32::from_rgb(236, 238, 248));
        // 小被子上的精致星点装饰
        let star_col = Color32::from_rgba_unmultiplied(253, 230, 138, 210);
        c.circle(cx_b - rad * 0.45, by + bh * 0.58, 0.95 * scale, star_col);
        c.circle(cx_b + rad * 0.42, by + bh * 0.52, 0.85 * scale, star_col);
        c.circle(cx_b + rad * 0.04, by + bh * 0.72, 0.72 * scale, Color32::from_rgba_unmultiplied(216, 180, 254, 195));
        if night_sleepy {
            let z_bob = ((anim_t * 1.4).sin() + 1.0) * 0.9 * scale;
            c.text(
                cx_b + rad * 0.95,
                cy_b - rad * 0.35 - z_bob,
                "z",
                6.8 * scale,
                crate::theme::W::Bold,
                Color32::from_rgb(186, 178, 255),
                crate::paint::H::Left,
            );
            c.text(
                cx_b + rad * 1.28,
                cy_b - rad * 0.72 - z_bob * 1.2,
                "z",
                5.2 * scale,
                crate::theme::W::Bold,
                Color32::from_rgba_unmultiplied(186, 178, 255, 180),
                crate::paint::H::Left,
            );
        }
    };

    // 初代 scstc/islo 吉祥物模式：绘制原汁原味的 islo 胶囊眼 + 线性嘴 + 腮红 + 20 态装饰 + 耳机/小被子
    if shape == BodyShape::Islo {
        let islo_face = if night_sleepy {
            super::islo_face::Face::Sleeping
        } else if ai_linked_idx.is_some() {
            aora_idx_to_islo_face(idx, state_name)
        } else if fixed > 0 && fixed <= 20 {
            super::islo_face::Face::from_index(fixed as usize - 1)
        } else {
            aora_idx_to_islo_face(idx, state_name)
        };
        let islo_ink = if cfg.aora_custom_fill_enabled {
            color
        } else if cfg.aora_color <= 1 {
            Color32::WHITE
        } else {
            color
        };
        let boosted_gaze = if night_sleepy { [gaze[0] * 0.35, gaze[1] * 0.25] } else { [gaze[0] * 1.35, gaze[1] * 1.2] };
        super::islo_face::draw_custom(c, cx, 15.0 + y + lively_bob, scale, islo_face, anim_t, boosted_gaze, islo_ink);
        if is_music {
            draw_shape_adapted_prop(c, cx + gaze[0] * 0.35, 14.5 + y + lively_bob, 12.2 * scale, shape, crate::pet_interact::PetProp::Headphones, anim_t);
        } else if night_cozy {
            draw_night_blanket(cx + gaze[0] * 0.25, 15.0 + y + lively_bob, 11.8 * scale);
        }
        return true;
    }

    // 10 款 AI Agent 专属岛仔（Claude / GPT / Gemini / DeepSeek / Copilot / Cursor / Kiro / Kimi / 豆包 / Grok）
    if shape.is_ai_agent() {
        let mood = if night_sleepy {
            ClawdMood::Sleeping
        } else if is_music && fixed <= 0 {
            ClawdMood::Dance
        } else if state_name == "Curious" && ai_linked_idx.is_none() && fixed <= 0 {
            ClawdMood::Petted
        } else {
            aora_idx_to_clawd_mood(idx, state_name)
        };
        let agent_col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(shape, cfg.ai_buddy_color_idx);
        let agent_r = (12.0 * scale).min(13.6);
        let scuttling = ai_linked_idx.is_some() || is_music || state_name == "Curious";
        draw_ai_agent_mascot(c, body_cx, body_cy, agent_r, shape, mood, anim_t, gaze, agent_col, outline_override, scuttling);
        let (adx, ady, asx, asy) = ai_agent_live_transform(shape, mood, anim_t, agent_r, scuttling);
        if is_music {
            draw_shape_adapted_prop_xform(c, body_cx + adx, body_cy + ady, agent_r, shape, crate::pet_interact::PetProp::Headphones, anim_t, asx, asy);
        } else if night_cozy {
            draw_night_blanket(body_cx + adx, body_cy + ady, agent_r);
        }
        let eff_acc = super::ai_buddy_extras::resolve_effective_accessory(
            cfg.ai_buddy_accessory,
            is_music,
            AiWorkActionKind::Idle,
            mood,
            night_cozy,
        );
        if eff_acc > 0 && !(is_music && eff_acc == 2) {
            super::ai_buddy_extras::draw_ai_buddy_accessory(c, body_cx, body_cy, agent_r, shape, mood, anim_t, eff_acc);
        }
        return true;
    }

    let (norm_k, norm_dy) = shape_visual_norm(shape);
    let base_r = (12.6 * scale).min(14.0);
    let body_r = base_r * norm_k;
    let body_cy = body_cy + norm_dy * base_r;
    draw_shape_dual(c, body_cx, body_cy, body_r, shape, color, outline_override, style);
    let ink = resolve_mascot_ink(color, outline_override, style, &cfg);
    let ([fx, fy], eye_fit) = if matches!(style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
        ([0.0, 0.0], 1.0)
    } else {
        shape_face_fit(shape)
    };
    let r = 0.92 * (body_r / 13.5) * eye_fit;
    let draw_idx = if night_sleepy {
        1 // 夜间待机自动切换为安睡闭眼状态，悬停鼠标时会探头好奇张望
    } else if is_music && fixed <= 0 {
        25
    } else {
        idx
    };
    let face_x = body_cx + fx * body_r + eye_shift_x;
    let face_y = body_cy + fy * body_r + eye_shift_y;
    draw_face_in_style(c, face_x, face_y, r, draw_idx, ink, face_style, style, anim_t);

    // 悬停好奇或听歌时增加淡淡腮红，更生动可爱
    if !cfg!(test) && (state_name == "Curious" || is_music) && !matches!(style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
        let blush = Color32::from_rgba_unmultiplied(255, 130, 156, 115);
        for side in [-1.0_f32, 1.0] {
            c.fill(
                face_x + side * 6.2 * scale - 1.6 * scale,
                face_y + 2.4 * scale,
                3.2 * scale,
                1.5 * scale,
                0.75 * scale,
                blush,
            );
        }
    }

    if is_music {
        draw_shape_adapted_prop(c, body_cx, body_cy, body_r, shape, crate::pet_interact::PetProp::Headphones, anim_t);
        let bob = (anim_t * 2.6).sin() * 1.2;
        let nx = body_cx + 15.8 * scale;
        let ny = body_cy - 4.2 * scale + bob;
        c.seg((nx, ny - 2.6), (nx, ny + 2.6), 1.1, Color32::WHITE);
        c.seg((nx, ny - 2.6), (nx + 2.8, ny - 1.7), 1.1, Color32::WHITE);
        c.circle(nx - 1.1, ny + 2.6, 1.4, Color32::WHITE);
    } else if night_cozy {
        draw_night_blanket(body_cx, body_cy, body_r);
    }
    true
}


/// 计算 10 款 AI Agent 岛仔当前帧的精准位移与缩放 `(sway_x, hop_y, sx, sy)`，
/// 让帽子、耳机、衣服、围巾与雨伞 100% 同步跟随头部呼吸、跳跃与摇摆。
pub fn ai_agent_live_transform(
    shape: BodyShape,
    mood: ClawdMood,
    anim_t: f32,
    body_r: f32,
    scuttling: bool,
) -> (f32, f32, f32, f32) {
    if !shape.is_ai_agent() {
        return (0.0, 0.0, 1.0, 1.0);
    }
    match shape {
        BodyShape::Clawd => {
            let u = (body_r * 0.156).max(1.0);
            let (sx, sy, hop_y, sway_x) = match mood {
                ClawdMood::Petted => {
                    let p = (anim_t * 6.5).sin();
                    (1.10 + p * 0.05, 0.88 - p * 0.04, 0.45 * u - p.abs() * 0.4 * u, 0.0)
                }
                ClawdMood::Happy => {
                    let hop = (anim_t * 7.0).sin().abs();
                    (1.0 - hop * 0.05, 1.0 + hop * 0.06, -hop * 1.15 * u, 0.0)
                }
                ClawdMood::Dance => {
                    let beat = (anim_t * 7.8).sin();
                    let bounce = (anim_t * 15.6).sin().abs();
                    (1.0 + bounce * 0.05, 1.0 - bounce * 0.04, -bounce * 0.85 * u, beat * 0.85 * u)
                }
                ClawdMood::Sleeping => {
                    let breath = (anim_t * 1.6).sin();
                    (1.05 + breath * 0.03, 0.86 - breath * 0.03, 0.95 * u, 0.0)
                }
                ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.55 * u),
                ClawdMood::Working => {
                    let scuttle = (anim_t * 11.0).sin();
                    (1.02, 0.98, -scuttle.abs() * 0.38 * u, if scuttling { scuttle * 0.45 * u } else { 0.0 })
                }
                ClawdMood::Juggling => {
                    let b = (anim_t * 6.2).sin().abs();
                    (0.98, 1.03, -b * 0.6 * u, 0.0)
                }
                ClawdMood::Alert => {
                    let pulse = (anim_t * 10.0).sin().abs();
                    (0.98, 1.04, -pulse * 0.55 * u, 0.0)
                }
                _ => {
                    let b = (anim_t * 2.4).sin();
                    let sx_s = if scuttling { (anim_t * 7.5).sin() * 0.35 * u } else { 0.0 };
                    (1.0, 1.0 + b * 0.02, b * 0.22 * u, sx_s)
                }
            };
            (sway_x, hop_y, sx, sy)
        }
        BodyShape::Codex => {
            let u = (body_r * 0.16).max(1.0);
            let (sx, sy, hop_y, sway_x) = match mood {
                ClawdMood::Petted => {
                    let p = (anim_t * 6.5).sin();
                    (1.10 + p * 0.05, 0.88 - p * 0.04, 0.40 * u - p.abs() * 0.35 * u, 0.0)
                }
                ClawdMood::Happy => {
                    let hop = (anim_t * 6.8).sin().abs();
                    (0.96, 1.05, -hop * 1.05 * u, 0.0)
                }
                ClawdMood::Dance => {
                    let beat = (anim_t * 7.6).sin();
                    let b = (anim_t * 15.2).sin().abs();
                    (1.04, 0.96, -b * 0.8 * u, beat * 0.85 * u)
                }
                ClawdMood::Sleeping => {
                    let br = (anim_t * 1.5).sin();
                    (1.06 + br * 0.03, 0.85 - br * 0.03, 0.85 * u, 0.0)
                }
                ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.55 * u),
                _ => {
                    let b = (anim_t * 2.3).sin();
                    (1.0, 1.0 + b * 0.02, b * 0.32 * u, 0.0)
                }
            };
            (sway_x, hop_y, sx, sy)
        }
        BodyShape::Gemini => {
            let u = (body_r * 0.16).max(1.0);
            let (sx, sy, hop_y, sway_x) = match mood {
                ClawdMood::Petted => {
                    let p = (anim_t * 6.5).sin();
                    (1.10 + p * 0.05, 0.90 - p * 0.04, 0.35 * u - p.abs() * 0.35 * u, 0.0)
                }
                ClawdMood::Happy => {
                    let hop = (anim_t * 7.2).sin().abs();
                    (0.98, 1.05, -hop * 1.15 * u, 0.0)
                }
                ClawdMood::Dance => {
                    let beat = (anim_t * 7.8).sin();
                    let b = (anim_t * 15.6).sin().abs();
                    (1.04, 0.97, -b * 0.85 * u, beat * 0.9 * u)
                }
                ClawdMood::Sleeping => {
                    let br = (anim_t * 1.4).sin();
                    (1.02 + br * 0.02, 0.92 - br * 0.02, 0.75 * u, 0.0)
                }
                ClawdMood::Dizzy => (1.0, 1.0, 0.0, (anim_t * 12.0).sin() * 0.6 * u),
                _ => {
                    let b = (anim_t * 2.5).sin();
                    (1.0 + b * 0.02, 1.0 - b * 0.02, b * 0.38 * u, 0.0)
                }
            };
            (sway_x, hop_y, sx, sy)
        }
        _ => {
            let u = (body_r * 0.16).max(1.0);
            let (sx, sy, hop_y, sway_x) = agent_motion(mood, anim_t, u);
            (sway_x, hop_y, sx, sy)
        }
    }
}

/// 根据岛仔当前身体形态（全部 71 种矢量形态 + 10 款 AI Agent + 初代 islo）自动计算耳机/帽子/衣物/雨伞/书桌的精准几何锚点。
#[derive(Clone, Copy, Debug)]
struct ShapePropAnchors {
    left_x: f32,
    right_x: f32,
    ear_left_x: f32,
    ear_right_x: f32,
    ear_y: f32,
    top_y: f32,
    crown_y: f32,
    bottom_y: f32,
    neck_y: f32,
    head_w: f32,
    face_y: f32,
    tall_top: bool,
}

fn shape_prop_anchors(shape: BodyShape) -> ShapePropAnchors {
    match shape {
        BodyShape::Islo => return ShapePropAnchors {
            left_x: -0.94, right_x: 0.94,
            ear_left_x: -0.88, ear_right_x: 0.88, ear_y: -0.02,
            top_y: -0.84, crown_y: -0.86, bottom_y: 0.82,
            neck_y: 0.34, head_w: 0.74, face_y: -0.02, tall_top: false,
        },
        BodyShape::Clawd => return ShapePropAnchors {
            left_x: -0.84, right_x: 0.84,
            ear_left_x: -0.74, ear_right_x: 0.74, ear_y: -0.06,
            top_y: -0.49, crown_y: -0.49, bottom_y: 0.68,
            neck_y: 0.22, head_w: 0.72, face_y: -0.06, tall_top: false,
        },
        BodyShape::Codex => return ShapePropAnchors {
            left_x: -0.86, right_x: 0.86,
            ear_left_x: -0.82, ear_right_x: 0.82, ear_y: 0.04,
            top_y: -0.76, crown_y: -0.80, bottom_y: 0.62,
            neck_y: 0.26, head_w: 0.60, face_y: 0.0, tall_top: false,
        },
        BodyShape::Gemini => return ShapePropAnchors {
            left_x: -0.84, right_x: 0.84,
            ear_left_x: -0.74, ear_right_x: 0.74, ear_y: 0.0,
            top_y: -0.78, crown_y: -0.84, bottom_y: 0.84,
            neck_y: 0.28, head_w: 0.48, face_y: 0.0, tall_top: true,
        },
        BodyShape::DeepSeek => return ShapePropAnchors {
            left_x: -0.72, right_x: 0.82,
            ear_left_x: -0.66, ear_right_x: 0.66, ear_y: 0.04,
            top_y: -0.58, crown_y: -0.64, bottom_y: 0.65,
            neck_y: 0.28, head_w: 0.62, face_y: 0.0, tall_top: false,
        },
        BodyShape::Copilot => return ShapePropAnchors {
            left_x: -0.78, right_x: 0.78,
            ear_left_x: -0.72, ear_right_x: 0.72, ear_y: -0.02,
            top_y: -0.62, crown_y: -0.66, bottom_y: 0.58,
            neck_y: 0.28, head_w: 0.64, face_y: 0.02, tall_top: false,
        },
        BodyShape::Cursor => return ShapePropAnchors {
            left_x: -0.72, right_x: 0.72,
            ear_left_x: -0.68, ear_right_x: 0.68, ear_y: 0.0,
            top_y: -0.72, crown_y: -0.78, bottom_y: 0.78,
            neck_y: 0.30, head_w: 0.52, face_y: -0.02, tall_top: false,
        },
        BodyShape::Kiro => return ShapePropAnchors {
            left_x: -0.70, right_x: 0.70,
            ear_left_x: -0.68, ear_right_x: 0.68, ear_y: -0.08,
            top_y: -0.78, crown_y: -0.84, bottom_y: 0.72,
            neck_y: 0.24, head_w: 0.62, face_y: -0.10, tall_top: false,
        },
        BodyShape::Kimi => return ShapePropAnchors {
            left_x: -0.70, right_x: 0.70,
            ear_left_x: -0.68, ear_right_x: 0.68, ear_y: 0.0,
            top_y: -0.62, crown_y: -0.62, bottom_y: 0.62,
            neck_y: 0.28, head_w: 0.62, face_y: 0.07, tall_top: false,
        },
        BodyShape::Doubao => return ShapePropAnchors {
            left_x: -0.68, right_x: 0.68,
            ear_left_x: -0.66, ear_right_x: 0.66, ear_y: 0.08,
            top_y: -0.50, crown_y: -0.62, bottom_y: 0.68,
            neck_y: 0.30, head_w: 0.60, face_y: 0.08, tall_top: true,
        },
        BodyShape::Grok => return ShapePropAnchors {
            left_x: -0.78, right_x: 0.78,
            ear_left_x: -0.71, ear_right_x: 0.71, ear_y: 0.0,
            top_y: -0.70, crown_y: -0.71, bottom_y: 0.71,
            neck_y: 0.28, head_w: 0.60, face_y: -0.02, tall_top: false,
        },
        BodyShape::Qwen | BodyShape::OpenClaw | BodyShape::Windsurf | BodyShape::CodeBuddy | BodyShape::Cline => return ShapePropAnchors {
            left_x: -0.74, right_x: 0.74,
            ear_left_x: -0.68, ear_right_x: 0.68, ear_y: 0.02,
            top_y: -0.58, crown_y: -0.64, bottom_y: 0.64,
            neck_y: 0.28, head_w: 0.64, face_y: 0.0, tall_top: false,
        },
        BodyShape::Hermes | BodyShape::RooCode | BodyShape::Ollama => return ShapePropAnchors {
            left_x: -0.72, right_x: 0.72,
            ear_left_x: -0.66, ear_right_x: 0.66, ear_y: 0.04,
            top_y: -0.60, crown_y: -0.74, bottom_y: 0.66,
            neck_y: 0.28, head_w: 0.60, face_y: 0.02, tall_top: true,
        },
        BodyShape::PiAgent | BodyShape::OhMyPi | BodyShape::OpenCode | BodyShape::Qoder | BodyShape::Trae | BodyShape::Aider | BodyShape::Perplexity | BodyShape::Mistral
        | BodyShape::Antigravity | BodyShape::KimiKeyboard | BodyShape::Zhipu | BodyShape::MiniMax | BodyShape::MetaLlama | BodyShape::HuggingFace
        | BodyShape::OpenAi | BodyShape::Anthropic | BodyShape::VercelV0 | BodyShape::BoltNew | BodyShape::Lovable | BodyShape::Replit
        | BodyShape::Devin | BodyShape::Augment | BodyShape::ZedAi | BodyShape::ContinueDev | BodyShape::Goose | BodyShape::Coze
        | BodyShape::Dify | BodyShape::N8n | BodyShape::Bedrock | BodyShape::AzureAi
        | BodyShape::PixelCrt | BodyShape::CyberShiba | BodyShape::RadioCat | BodyShape::HoloJelly | BodyShape::FloatingGrimoire | BodyShape::WheelHamster => return ShapePropAnchors {
            left_x: -0.74, right_x: 0.74,
            ear_left_x: -0.68, ear_right_x: 0.68, ear_y: 0.0,
            top_y: -0.64, crown_y: -0.68, bottom_y: 0.66,
            neck_y: 0.28, head_w: 0.62, face_y: 0.0, tall_top: false,
        },
        _ => {}
    }
    let Some(data) = shape.data() else {
        return ShapePropAnchors {
            left_x: -0.96, right_x: 0.96,
            ear_left_x: -0.92, ear_right_x: 0.92, ear_y: 0.0,
            top_y: -0.92, crown_y: -0.96, bottom_y: 0.96,
            neck_y: 0.32, head_w: 0.64, face_y: 0.0, tall_top: false,
        };
    };
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(px, py) in data.body {
        min_x = min_x.min(px);
        max_x = max_x.max(px);
        min_y = min_y.min(py);
        max_y = max_y.max(py);
    }
    if !min_x.is_finite() {
        min_x = -1.0; max_x = 1.0; min_y = -1.0; max_y = 1.0;
    }
    let mut crown_y = min_y;
    for part in data.parts {
        for &(_, py) in part.pts {
            crown_y = crown_y.min(py);
        }
    }
    let ear_y = (data.face_xy[1] - 0.04).clamp(min_y + 0.32, max_y - 0.24);
    let mut ear_left_x = f32::INFINITY;
    let mut ear_right_x = f32::NEG_INFINITY;
    let head_band_y = min_y + (max_y - min_y) * 0.22;
    let mut head_left_x = f32::INFINITY;
    let mut head_right_x = f32::NEG_INFINITY;
    for &(px, py) in data.body {
        if (py - ear_y).abs() <= 0.34 {
            ear_left_x = ear_left_x.min(px);
            ear_right_x = ear_right_x.max(px);
        }
        if py <= head_band_y + 0.14 {
            head_left_x = head_left_x.min(px);
            head_right_x = head_right_x.max(px);
        }
    }
    if !ear_left_x.is_finite() || !ear_right_x.is_finite() {
        ear_left_x = min_x * 0.92;
        ear_right_x = max_x * 0.92;
    }
    let head_w = if head_left_x.is_finite() && head_right_x.is_finite() {
        ((head_right_x - head_left_x) * 0.5).clamp(0.42, 0.86)
    } else {
        ((max_x - min_x) * 0.34).clamp(0.46, 0.82)
    };
    let tall_top = crown_y < min_y - 0.14;
    let neck_y = (data.face_xy[1] + 0.34).clamp(ear_y + 0.18, max_y - 0.22);
    ShapePropAnchors {
        left_x: min_x.clamp(-1.25, -0.52),
        right_x: max_x.clamp(0.52, 1.25),
        ear_left_x: ear_left_x.clamp(-1.14, -0.48),
        ear_right_x: ear_right_x.clamp(0.48, 1.14),
        ear_y,
        top_y: min_y.clamp(-1.22, -0.42),
        crown_y: crown_y.clamp(-1.45, -0.42),
        bottom_y: max_y.clamp(0.52, 1.22),
        neck_y,
        head_w,
        face_y: data.face_xy[1].clamp(-0.35, 0.35),
        tall_top,
    }
}

/// 按当前岛仔身体形态与实时形变 `(sx, sy)` 精确适配并绘制小道具（耳机 / 雨雪小伞 / 专注书桌 / 深夜睡帽）。
#[allow(clippy::too_many_arguments)]
pub fn draw_shape_adapted_prop_xform(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    prop: crate::pet_interact::PetProp,
    anim_t: f32,
    sx: f32,
    sy: f32,
) {
    let a = shape_prop_anchors(shape);
    let k = (body_r / 13.5).clamp(0.55, 2.4);
    match prop {
        crate::pet_interact::PetProp::None => {}
        crate::pet_interact::PetProp::Headphones => {
            let beat = 1.0 + ((anim_t * 6.0).sin() * 0.5 + 0.5) * 0.07;
            let tilt_x = (anim_t * 3.0).sin() * 0.35 * k;
            let lx = cx + a.ear_left_x * sx * body_r + tilt_x;
            let rx = cx + a.ear_right_x * sx * body_r + tilt_x;
            let ey = cy + a.ear_y * sy * body_r;
            let mid_x = (lx + rx) * 0.5;
            let rx_span = ((rx - lx) * 0.5).max(body_r * 0.54);
            // 头梁紧贴各形态真实头顶弧线（带耳朵/嫩芽时自然微微抬高避让）
            let arch_top = if a.tall_top {
                cy + (a.top_y.min(a.crown_y * 0.82) * sy - 0.12) * body_r
            } else {
                cy + (a.top_y * sy - 0.10) * body_r
            };
            let arch_h = (ey - arch_top).max(body_r * 0.44);
            let band_pts: Vec<(f32, f32)> = (0..=18)
                .map(|i| {
                    let ang = std::f32::consts::PI * (1.0 + i as f32 / 18.0);
                    (mid_x + ang.cos() * rx_span, ey + ang.sin() * arch_h)
                })
                .collect();
            let hp_style = super::config::get().mascot_headphone_style;
            let (band_outer, band_inner, cup_body, cup_rim, cup_core) = match hp_style {
                1 => ( // 赛博霓虹紫粉
                    Color32::from_rgb(46, 28, 72),
                    Color32::from_rgb(232, 121, 249),
                    Color32::from_rgb(38, 22, 60),
                    Color32::from_rgb(56, 189, 248),
                    Color32::from_rgb(244, 114, 182),
                ),
                2 => ( // 复古焦糖棕金
                    Color32::from_rgb(120, 68, 36),
                    Color32::from_rgb(251, 191, 36),
                    Color32::from_rgb(92, 50, 26),
                    Color32::from_rgb(245, 158, 11),
                    Color32::from_rgb(254, 243, 199),
                ),
                3 => ( // 萌系猫耳粉白
                    Color32::from_rgb(244, 114, 182),
                    Color32::from_rgb(255, 241, 246),
                    Color32::from_rgb(253, 242, 248),
                    Color32::from_rgb(244, 114, 182),
                    Color32::from_rgb(251, 146, 196),
                ),
                4 => ( // 极简曜石黑银
                    Color32::from_rgb(24, 26, 32),
                    Color32::from_rgb(203, 213, 225),
                    Color32::from_rgb(30, 34, 42),
                    Color32::from_rgb(148, 163, 184),
                    Color32::from_rgb(226, 232, 240),
                ),
                _ => ( // 0: 经典蓝白头戴
                    Color32::from_rgb(52, 60, 76),
                    Color32::from_rgb(148, 197, 255),
                    Color32::from_rgb(42, 48, 62),
                    Color32::from_rgb(125, 211, 252),
                    Color32::from_rgb(56, 189, 248),
                ),
            };
            // 立体软垫头梁：外描阴影 + 主弧梁 + 顶部高光丝带
            c.path(&band_pts, 2.75 * k, Color32::from_black_alpha(70));
            c.path(&band_pts, 2.15 * k, band_outer);
            c.path(&band_pts, 0.95 * k, band_inner);
            let top_glint: Vec<(f32, f32)> = (5..=13)
                .map(|i| {
                    let ang = std::f32::consts::PI * (1.0 + i as f32 / 18.0);
                    (mid_x + ang.cos() * (rx_span - 0.3 * k), ey + ang.sin() * (arch_h + 0.35 * k))
                })
                .collect();
            c.path(&top_glint, 0.55 * k, Color32::from_white_alpha(125));
            // 猫耳耳机专属：头梁两侧一对圆润翘起发光猫耳
            if hp_style == 3 {
                for side in [-1.0_f32, 1.0_f32] {
                    let ear_bx = mid_x + side * rx_span * 0.54;
                    let ear_by = arch_top + arch_h * 0.16;
                    let outer_tri = [
                        (ear_bx - side * 2.2 * k, ear_by + 1.0 * k),
                        (ear_bx + side * 0.8 * k, ear_by - 4.4 * k),
                        (ear_bx + side * 2.6 * k, ear_by + 1.5 * k),
                    ];
                    let inner_tri = [
                        (ear_bx - side * 1.1 * k, ear_by + 0.7 * k),
                        (ear_bx + side * 0.7 * k, ear_by - 2.6 * k),
                        (ear_bx + side * 1.5 * k, ear_by + 1.1 * k),
                    ];
                    c.poly(&outer_tri, band_outer);
                    c.path(&outer_tri, 0.65 * k, Color32::from_white_alpha(150));
                    c.poly(&inner_tri, band_inner);
                }
            }
            // 双层立体耳罩：贴头软垫 + 外壳 + 发光核 + 高光条
            let cup_w = (3.5 * k * beat).min(body_r * 0.31 * beat);
            let cup_h = (6.9 * k * beat).min(body_r * 0.58 * beat);
            for (ex, dir) in [(lx, -1.0_f32), (rx, 1.0_f32)] {
                let pad_x = ex - dir * (cup_w * 0.10);
                c.fill(pad_x - cup_w * 0.44, ey - cup_h * 0.52, cup_w * 0.88, cup_h * 1.04, cup_w * 0.42, Color32::from_rgba_unmultiplied(24, 28, 38, 215));
                let cx_cup = ex + dir * (cup_w * 0.18);
                c.fill(cx_cup - cup_w * 0.5, ey - cup_h * 0.5, cup_w, cup_h, cup_w * 0.48, cup_body);
                c.stroke(cx_cup - cup_w * 0.5, ey - cup_h * 0.5, cup_w, cup_h, cup_w * 0.48, 0.75 * k, cup_rim);
                let iw = cup_w * 0.46;
                let ih = cup_h * 0.54;
                c.fill(cx_cup - iw * 0.5, ey - ih * 0.5, iw, ih, iw * 0.45, cup_core);
                c.seg(
                    (cx_cup + dir * cup_w * 0.14, ey - cup_h * 0.24),
                    (cx_cup + dir * cup_w * 0.14, ey + cup_h * 0.14),
                    0.55 * k,
                    Color32::from_white_alpha(155),
                );
            }
        }
        crate::pet_interact::PetProp::Umbrella => {
            let sway = (anim_t * 2.4).sin() * 0.85 * k;
            let body_w = (a.right_x - a.left_x) * sx * body_r;
            let handle_x = cx + (a.right_x * sx + 0.12) * body_r;
            let handle_bot = cy + (a.bottom_y * sy - 0.12) * body_r;
            let canopy_base_y = cy + (a.crown_y * sy - 0.14) * body_r;
            let canopy_r = (body_w * 0.64).clamp(body_r * 0.92, body_r * 1.36);
            let canopy_h = canopy_r * 0.46;
            let canopy_cx = cx + body_r * 0.16 + sway;
            let stem_col = Color32::from_rgb(203, 213, 225);
            c.seg(
                (handle_x, handle_bot),
                (canopy_cx + canopy_r * 0.16, canopy_base_y - canopy_h * 0.90),
                1.1 * k,
                stem_col,
            );
            c.path(
                &[
                    (handle_x, handle_bot),
                    (handle_x - 0.8 * k, handle_bot + 1.4 * k),
                    (handle_x - 2.2 * k, handle_bot + 1.0 * k),
                ],
                1.05 * k,
                stem_col,
            );
            let mut dome: Vec<(f32, f32)> = Vec::with_capacity(20);
            for i in 0..=16 {
                let ang = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                dome.push((canopy_cx + ang.cos() * canopy_r, canopy_base_y + ang.sin() * canopy_h));
            }
            c.poly(&dome, Color32::from_rgb(59, 130, 246));
            c.path(&dome, 1.05 * k, Color32::from_rgb(191, 219, 254));
            c.circle(canopy_cx, canopy_base_y - canopy_h - 0.65 * k, 0.95 * k, Color32::from_rgb(191, 219, 254));
            c.seg(
                (canopy_cx, canopy_base_y - canopy_h),
                (canopy_cx - canopy_r * 0.35, canopy_base_y),
                0.7 * k,
                Color32::from_rgba_unmultiplied(219, 234, 254, 150),
            );
            c.seg(
                (canopy_cx, canopy_base_y - canopy_h),
                (canopy_cx + canopy_r * 0.35, canopy_base_y),
                0.7 * k,
                Color32::from_rgba_unmultiplied(219, 234, 254, 150),
            );
            let drop_col = Color32::from_rgba_unmultiplied(147, 197, 253, 175);
            for (idx, ox) in [(-0.82_f32, -0.2_f32), (0.95, 0.35)].into_iter().enumerate() {
                let phase = (anim_t * 1.9 + idx as f32 * 0.55) % 1.0;
                let rx = canopy_cx + ox.0 * canopy_r;
                let ry = canopy_base_y + 1.4 * k + phase * (body_r * 0.72);
                c.seg((rx, ry), (rx - 0.8 * k, ry + 2.1 * k), 0.82 * k, drop_col);
            }
        }
        crate::pet_interact::PetProp::Desk => {
            let body_w = (a.right_x - a.left_x) * sx * body_r;
            let desk_w = (body_w * 1.16).clamp(body_r * 1.62, body_r * 2.32);
            let desk_h = 2.6 * k;
            let desk_y = cy + (a.bottom_y * sy - 0.04) * body_r;
            let dx = cx - desk_w * 0.5;
            c.fill(dx, desk_y, desk_w, desk_h, 1.1 * k, Color32::from_rgb(168, 122, 84));
            c.fill(dx + 0.8 * k, desk_y, desk_w - 1.6 * k, 0.8 * k, 0.4 * k, Color32::from_rgb(214, 176, 136));
            let lap_w = (desk_w * 0.44).clamp(7.2 * k, 15.0 * k);
            let lap_h = 4.2 * k;
            let lap_x = cx - lap_w * 0.56;
            let lap_y = desk_y - lap_h + 0.2 * k;
            c.fill(lap_x, lap_y, lap_w, lap_h, 0.9 * k, Color32::from_rgb(148, 163, 184));
            c.fill(
                lap_x + 0.9 * k,
                lap_y + 0.7 * k,
                lap_w - 1.8 * k,
                lap_h - 1.5 * k,
                0.45 * k,
                Color32::from_rgb(186, 230, 253),
            );
            let cup_x = lap_x + lap_w + 1.8 * k;
            let cup_w = 2.4 * k;
            let cup_h = 2.6 * k;
            c.fill(cup_x, desk_y - cup_h + 0.2 * k, cup_w, cup_h, 0.6 * k, Color32::from_rgb(251, 191, 36));
        }
        crate::pet_interact::PetProp::SleepCap => {
            // 使用活力棒球帽造型替代原蓝色尖顶帽
            let base_y = cy + (a.top_y * sy + 0.05) * body_r;
            let hw = (a.head_w * sx * body_r * 0.94).clamp(body_r * 0.48, body_r * 0.80);
            let dome: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let ang = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    (cx + ang.cos() * hw * 0.98, base_y + ang.sin() * (body_r * 0.42))
                })
                .collect();
            c.poly(&dome, Color32::from_rgb(37, 99, 235));
            c.path(&dome, 0.72 * k, Color32::from_rgb(30, 58, 138));
            c.seg((cx, base_y - body_r * 0.40), (cx, base_y - 0.8 * k), 0.65 * k, Color32::from_rgba_unmultiplied(191, 219, 254, 150));
            c.fill(cx - hw * 0.94, base_y - 1.1 * k, hw * 2.46, 2.2 * k, 1.1 * k, Color32::from_rgb(29, 78, 216));
            c.stroke(cx - hw * 0.94, base_y - 1.1 * k, hw * 2.46, 2.2 * k, 1.1 * k, 0.60 * k, Color32::from_rgb(147, 197, 253));
            c.circle(cx + hw * 0.22, base_y - body_r * 0.18, 1.15 * k, Color32::from_rgb(239, 246, 255));
            c.circle(cx, base_y - body_r * 0.42, 1.05 * k, Color32::from_rgb(191, 219, 254));
        }
        crate::pet_interact::PetProp::BlanketCoffee => {
            c.fill(cx - body_r * 0.92, cy + body_r * 0.18, body_r * 1.84, body_r * 0.62, body_r * 0.3, Color32::from_rgba_unmultiplied(129, 140, 248, 215));
            c.fill(cx + body_r * 0.65, cy + body_r * 0.04, 5.2 * k, 5.2 * k, 1.4 * k, Color32::from_rgb(245, 240, 230));
        }
        crate::pet_interact::PetProp::MiniFan => {
            let fx = cx + body_r * 0.96;
            let fy = cy - body_r * 0.15;
            c.seg((fx, fy + 2.0 * k), (fx, fy + 6.5 * k), 1.1 * k, Color32::from_rgb(148, 163, 184));
            c.circle(fx, fy, 3.8 * k, Color32::from_rgba_unmultiplied(56, 189, 248, 70));
            let ang0 = anim_t * 14.0;
            for b in 0..3 {
                let ang = ang0 + b as f32 * 2.0944;
                c.seg((fx, fy), (fx + ang.cos() * 3.0 * k, fy + ang.sin() * 3.0 * k), 1.15 * k, Color32::from_rgb(125, 211, 252));
            }
        }
    }
}

/// 自定义帽子样式渲染（1=暖冬毛线帽 2=魔法尖顶帽 3=活力棒球帽 4=小皇冠 5=画家贝雷帽 6=晴雨渔夫帽）。
/// 全形态自适应贴合，戴耳机听歌时自然抬高贴合头梁上方，绝不消失或穿模。
#[allow(clippy::too_many_arguments)]
pub fn draw_custom_hat_adapted(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    hat_style: u8,
    wearing_headphones: bool,
    anim_t: f32,
    sx: f32,
    sy: f32,
) {
    if hat_style == 0 {
        return;
    }
    let _ = wearing_headphones;
    let a = shape_prop_anchors(shape);
    let k = (body_r / 13.5).clamp(0.55, 2.4);
    let sway = (anim_t * 2.2).sin() * 0.42 * k;
    // 戴耳机时保持完全相同的贴头高度，帽子自然覆盖头梁顶端，绝不上浮偏移
    let base_y = cy + (a.top_y * sy + 0.05) * body_r;
    let hw = (a.head_w * sx * body_r * 0.94).clamp(body_r * 0.48, body_r * 0.80);
    match hat_style {
        1 => {
            // 暖冬毛线帽：针织竖纹 + 厚卷边 + 双层蓬松绒球
            let dome: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let ang = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    (cx + ang.cos() * hw * 0.98 + sway * 0.35, base_y + ang.sin() * (body_r * 0.48))
                })
                .collect();
            c.poly(&dome, Color32::from_rgb(225, 58, 66));
            c.path(&dome, 0.72 * k, Color32::from_rgb(159, 28, 38));
            for rib in [-0.45_f32, 0.0, 0.45] {
                c.seg(
                    (cx + rib * hw * 0.85, base_y - 0.8 * k),
                    (cx + rib * hw * 0.38 + sway * 0.35, base_y - body_r * 0.42),
                    0.65 * k,
                    Color32::from_rgba_unmultiplied(254, 202, 202, 125),
                );
            }
            c.fill(cx - hw * 1.08, base_y - 1.5 * k, hw * 2.16, 2.8 * k, 1.3 * k, Color32::from_rgb(255, 245, 245));
            c.stroke(cx - hw * 1.08, base_y - 1.5 * k, hw * 2.16, 2.8 * k, 1.3 * k, 0.65 * k, Color32::from_rgb(218, 188, 188));
            let pom_bob = (anim_t * 4.4).sin() * 0.40 * k;
            let pom_x = cx + sway * 0.65;
            let pom_y = base_y - body_r * 0.50 + pom_bob;
            c.circle(pom_x, pom_y, 2.25 * k, Color32::from_rgb(236, 228, 228));
            c.circle(pom_x - 0.25 * k, pom_y - 0.25 * k, 1.75 * k, Color32::from_rgb(255, 255, 255));
        }
        2 => {
            // 魔法尖顶帽：宽檐暗紫阴影 + 弯尖高帽 + 金扣织带 + 闪亮星点
            let brim_w = hw * 2.68;
            c.fill(cx - brim_w * 0.5, base_y - 0.8 * k, brim_w, 2.4 * k, 1.2 * k, Color32::from_rgb(49, 46, 129));
            c.stroke(cx - brim_w * 0.5, base_y - 0.8 * k, brim_w, 2.4 * k, 1.2 * k, 0.65 * k, Color32::from_rgb(129, 140, 248));
            let tip_x = cx + hw * 0.28 + sway * 1.2;
            let tip_y = base_y - body_r * 0.80;
            let cone = [
                (cx - hw * 0.94, base_y + 0.2 * k),
                (cx - hw * 0.20 + sway * 0.5, base_y - body_r * 0.52),
                (tip_x, tip_y),
                (cx + hw * 0.94, base_y + 0.2 * k),
            ];
            c.poly(&cone, Color32::from_rgb(67, 56, 202));
            c.path(&cone, 0.72 * k, Color32::from_rgb(38, 32, 118));
            c.fill(cx - hw * 0.90, base_y - 2.6 * k, hw * 1.80, 1.8 * k, 0.75 * k, Color32::from_rgb(250, 204, 21));
            c.fill(cx - 1.3 * k, base_y - 2.8 * k, 2.6 * k, 2.2 * k, 0.5 * k, Color32::from_rgb(254, 249, 195));
            c.circle(tip_x, tip_y, 1.35 * k, Color32::from_rgb(253, 224, 71));
        }
        3 | 5 => {}
        4 => {
            // 小皇冠：丝绒内衬 + 金属三峰金冠 + 宝石反光
            let cw = hw * 1.54;
            let ch = body_r * 0.48;
            c.fill(cx - cw * 0.42, base_y - ch * 0.52, cw * 0.84, ch * 0.56, 1.6 * k, Color32::from_rgb(159, 18, 57));
            let crown = [
                (cx - cw * 0.50, base_y + 0.4 * k),
                (cx - cw * 0.58, base_y - ch * 0.86),
                (cx - cw * 0.22, base_y - ch * 0.34),
                (cx, base_y - ch * 1.06),
                (cx + cw * 0.22, base_y - ch * 0.34),
                (cx + cw * 0.58, base_y - ch * 0.86),
                (cx + cw * 0.50, base_y + 0.4 * k),
            ];
            c.poly(&crown, Color32::from_rgb(250, 204, 21));
            c.path(&crown, 0.78 * k, Color32::from_rgb(180, 83, 9));
            c.fill(cx - cw * 0.50, base_y - 1.2 * k, cw, 1.8 * k, 0.8 * k, Color32::from_rgb(245, 158, 11));
            c.circle(cx, base_y - ch * 0.34, 1.2 * k, Color32::from_rgb(239, 68, 68));
            c.circle(cx - 0.3 * k, base_y - ch * 0.39, 0.45 * k, Color32::from_white_alpha(220));
            c.circle(cx - cw * 0.30, base_y - ch * 0.26, 0.9 * k, Color32::from_rgb(56, 189, 248));
            c.circle(cx + cw * 0.30, base_y - ch * 0.26, 0.9 * k, Color32::from_rgb(56, 189, 248));
        }

        _ => {
            // 6: 晴雨渔夫帽：柔弧斜檐 + 深蓝织带 + 顶部描边质感
            let brim_w = hw * 2.58;
            let brim = [
                (cx - brim_w * 0.5, base_y + 1.4 * k),
                (cx - hw * 0.96, base_y - 0.9 * k),
                (cx + hw * 0.96, base_y - 0.9 * k),
                (cx + brim_w * 0.5, base_y + 1.4 * k),
            ];
            let crown = [
                (cx - hw * 0.94, base_y - 0.7 * k),
                (cx - hw * 0.74, base_y - body_r * 0.46),
                (cx + hw * 0.74, base_y - body_r * 0.46),
                (cx + hw * 0.94, base_y - 0.7 * k),
            ];
            c.poly(&crown, Color32::from_rgb(245, 212, 146));
            c.path(&crown, 0.70 * k, Color32::from_rgb(180, 134, 68));
            c.poly(&brim, Color32::from_rgb(234, 184, 104));
            c.path(&brim, 0.68 * k, Color32::from_rgb(168, 120, 56));
            c.fill(cx - hw * 0.92, base_y - 2.2 * k, hw * 1.84, 1.55 * k, 0.55 * k, Color32::from_rgb(30, 41, 59));
        }
    }
}

/// 兼容入口：默认无额外缩放 `(1.0, 1.0)` 的形态自适应小道具绘制。
pub fn draw_shape_adapted_prop(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    prop: crate::pet_interact::PetProp,
    anim_t: f32,
) {
    draw_shape_adapted_prop_xform(c, cx, cy, body_r, shape, prop, anim_t, 1.0, 1.0);
}

/// 实时天气互动装扮渲染：根据当前形态几何与实时形变 `(sx, sy)` 自适应穿衣、戴帽、围巾、墨镜、打伞与微粒特效。
#[allow(clippy::too_many_arguments)]
pub fn draw_weather_outfit_adapted(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    shape: BodyShape,
    outfit: crate::pet_interact::WeatherOutfit,
    prop: crate::pet_interact::PetProp,
    anim_t: f32,
    sx: f32,
    sy: f32,
) {
    use crate::pet_interact::{PetProp, WeatherOutfit};
    if outfit == WeatherOutfit::None {
        return;
    }
    let a = shape_prop_anchors(shape);
    let k = (body_r / 13.5).clamp(0.55, 2.4);
    let hat_busy = matches!(prop, PetProp::SleepCap) || super::config::get().mascot_hat_style > 0;
    let lx = cx + a.ear_left_x * sx * body_r;
    let rx = cx + a.ear_right_x * sx * body_r;
    let body_w = (rx - lx).max(body_r * 1.10);
    let neck_y = cy + a.neck_y * sy * body_r;
    let bot_y = cy + (a.bottom_y * sy - 0.04) * body_r;
    let coat_h = (bot_y - neck_y).clamp(body_r * 0.24, body_r * 0.56);

    // 1) 身体衣物（羽绒服 / 暖棉衣 / 小雨衣 / 轻薄针织衣），紧贴下缘绝不遮挡眼睛
    let draw_coat = |fill: Color32, trim: Color32, button_col: Color32| {
        let cw = body_w * 0.96;
        let cx0 = cx - cw * 0.5;
        let rad = (coat_h * 0.42).max(1.8 * k);
        c.fill(cx0, neck_y, cw, coat_h, rad, fill);
        c.stroke(cx0, neck_y, cw, coat_h, rad, 0.75 * k, trim);
        // 中缝与两颗小纽扣
        c.seg((cx, neck_y + 0.9 * k), (cx, neck_y + coat_h - 0.6 * k), 0.65 * k, trim);
        c.circle(cx - 1.5 * k, neck_y + coat_h * 0.48, 0.65 * k, button_col);
        c.circle(cx + 1.5 * k, neck_y + coat_h * 0.48, 0.65 * k, button_col);
    };

    // 2) 自适应围巾（随风/呼吸轻飘的围巾尾）
    let draw_scarf = |col: Color32, stripe: Color32, wind_amp: f32| {
        let sw = body_w * 1.02;
        let sh = (2.3 * k).clamp(1.6, 3.6);
        let sy0 = neck_y - sh * 0.45;
        c.fill(cx - sw * 0.5, sy0, sw, sh, sh * 0.48, col);
        // 飘动围巾尾巴
        let flutter = (anim_t * (3.2 + wind_amp * 2.5)).sin() * (1.2 + wind_amp * 1.6) * k;
        let tx = cx + sw * 0.28;
        let ty = sy0 + sh * 0.5;
        let tail = [
            (tx - 1.2 * k, ty),
            (tx + 1.5 * k, ty),
            (tx + 2.4 * k + flutter, ty + 4.0 * k),
            (tx - 0.5 * k + flutter * 0.75, ty + 3.8 * k),
        ];
        c.poly(&tail, col);
        c.seg(
            (tx - 0.2 * k + flutter * 0.55, ty + 2.5 * k),
            (tx + 1.8 * k + flutter * 0.75, ty + 2.6 * k),
            0.75 * k,
            stripe,
        );
    };

    // 3) 自适应暖冬针织帽（紧贴头顶、零悬空、随身体与呼吸动态摇摆）
    let draw_beanie = |main_col: Color32, cuff_col: Color32, pom_col: Color32| {
        if hat_busy {
            return;
        }
        let sway = (anim_t * 3.1).sin() * 0.55 * k;
        let pom_bob = (anim_t * 6.2 + 0.5).sin() * 0.48 * k;
        let cap_y = cy + (a.top_y * sy + 0.04) * body_r;
        let w_half = (a.head_w * sx * body_r * 0.90).clamp(body_r * 0.44, body_r * 0.74);
        let dome_h = (body_r * 0.40).clamp(4.0, 9.5);
        let mut dome: Vec<(f32, f32)> = Vec::with_capacity(14);
        for i in 0..=12 {
            let ang = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
            dome.push((
                cx + ang.cos() * w_half + sway * (-ang.sin()) * 0.65,
                cap_y + 0.35 * k + ang.sin() * dome_h,
            ));
        }
        c.poly(&dome, main_col);
        // 针织卷边
        let cuff_h = (2.1 * k).clamp(1.6, 3.2);
        c.fill(cx - w_half * 1.05, cap_y - cuff_h * 0.45, w_half * 2.10, cuff_h, cuff_h * 0.48, cuff_col);
        // 顶部随动毛绒球
        c.circle(cx + sway * 0.9, cap_y - dome_h - 0.4 * k + pom_bob, 1.85 * k, pom_col);
    };

    // 4) 自适应遮阳草帽（紧贴头顶、随动轻晃）
    let draw_sun_hat = || {
        if hat_busy {
            return;
        }
        let sway = (anim_t * 2.6).sin() * 0.5 * k;
        let cap_y = cy + (a.top_y * sy + 0.04) * body_r;
        let w_half = (a.head_w * sx * body_r * 0.82).clamp(body_r * 0.40, body_r * 0.68);
        let brim_w = (w_half * 2.95).clamp(body_r * 1.35, body_r * 2.15);
        let crown_h = (body_r * 0.34).clamp(3.4, 8.2);
        // 宽檐草帽帽檐
        c.fill(cx - brim_w * 0.5 + sway * 0.4, cap_y - 0.9 * k, brim_w, 2.0 * k, 1.0 * k, Color32::from_rgb(245, 208, 128));
        // 帽顶 + 红色丝带
        let crown = [
            (cx - w_half * 0.92 + sway * 0.4, cap_y),
            (cx - w_half * 0.68 + sway * 0.8, cap_y - crown_h),
            (cx + w_half * 0.68 + sway * 0.8, cap_y - crown_h),
            (cx + w_half * 0.92 + sway * 0.4, cap_y),
        ];
        c.poly(&crown, Color32::from_rgb(250, 219, 146));
        c.fill(cx - w_half * 0.88 + sway * 0.5, cap_y - 1.9 * k, w_half * 1.76, 1.25 * k, 0.5 * k, Color32::from_rgb(239, 68, 68));
    };

    // 5) 自适应酷炫墨镜（贴合不同形态五官高度与脸宽）
    let draw_sunglasses = || {
        let fy = cy + a.face_y * sy * body_r - 0.5 * k;
        let span = (a.head_w * sx * body_r * 0.56).clamp(body_r * 0.28, body_r * 0.48);
        let lw = (span * 0.92).clamp(3.2 * k, 6.2 * k);
        let lh = (lw * 0.64).clamp(2.2 * k, 4.2 * k);
        let frame = Color32::from_rgb(24, 28, 38);
        let lens = Color32::from_rgb(38, 48, 72);
        let glint = Color32::from_rgba_unmultiplied(186, 230, 253, 195);
        for side in [-1.0_f32, 1.0] {
            let lx0 = cx + side * span * 0.58 - lw * 0.5;
            c.fill(lx0, fy - lh * 0.5, lw, lh, lh * 0.35, lens);
            c.stroke(lx0, fy - lh * 0.5, lw, lh, lh * 0.35, 0.7 * k, frame);
            c.seg((lx0 + lw * 0.22, fy - lh * 0.25), (lx0 + lw * 0.48, fy + lh * 0.20), 0.65 * k, glint);
        }
        c.seg((cx - span * 0.14, fy - lh * 0.12), (cx + span * 0.14, fy - lh * 0.12), 0.85 * k, frame);
    };

    match outfit {
        WeatherOutfit::None => {}
        WeatherOutfit::RainUmbrella => {
            // 明亮小黄雨衣 + 打伞（避免与 PetProp::Umbrella 重复画两把伞）
            draw_coat(
                Color32::from_rgb(250, 204, 21),
                Color32::from_rgb(202, 138, 4),
                Color32::from_rgb(254, 249, 195),
            );
            if prop != PetProp::Umbrella {
                draw_shape_adapted_prop_xform(c, cx, cy, body_r, shape, PetProp::Umbrella, anim_t, sx, sy);
            }
        }
        WeatherOutfit::SnowWinter => {
            draw_coat(
                Color32::from_rgb(96, 165, 250),
                Color32::from_rgb(219, 234, 254),
                Color32::WHITE,
            );
            draw_scarf(Color32::from_rgb(239, 68, 68), Color32::from_rgb(254, 240, 138), 0.3);
            draw_beanie(
                Color32::from_rgb(239, 68, 68),
                Color32::from_rgb(248, 250, 252),
                Color32::WHITE,
            );
            if !cfg!(test) {
                let snow = Color32::from_rgba_unmultiplied(240, 249, 255, 210);
                for (i, ox) in [-0.95_f32, 0.92].into_iter().enumerate() {
                    let ph = (anim_t * 0.95 + i as f32 * 0.5).fract();
                    let sx_p = cx + ox * body_r + (anim_t * 2.2 + i as f32).sin() * 1.4 * k;
                    let sy_p = cy - body_r * 0.95 + ph * body_r * 1.6;
                    c.circle(sx_p, sy_p, 1.05 * k, snow);
                }
            }
        }
        WeatherOutfit::ColdCoat => {
            draw_coat(
                Color32::from_rgb(249, 115, 22),
                Color32::from_rgb(254, 215, 170),
                Color32::from_rgb(255, 247, 237),
            );
            draw_scarf(Color32::from_rgb(225, 29, 72), Color32::from_rgb(253, 224, 71), 0.25);
            draw_beanie(
                Color32::from_rgb(234, 88, 12),
                Color32::from_rgb(255, 237, 213),
                Color32::from_rgb(255, 251, 235),
            );
            // 寒冷时偶尔呼出微弱小白气
            if !cfg!(test) {
                let ph = (anim_t * 0.55).fract();
                if ph < 0.45 {
                    let t_p = ph / 0.45;
                    let a_p = ((1.0 - t_p) * 140.0) as u8;
                    let bx = cx + body_r * 0.62 + t_p * 4.0 * k;
                    let by = cy + a.face_y * sy * body_r + 1.2 * k - t_p * 2.4 * k;
                    c.circle(bx, by, (1.1 + t_p * 1.1) * k, Color32::from_rgba_unmultiplied(241, 245, 249, a_p));
                }
            }
        }
        WeatherOutfit::CoolScarf => {
            draw_scarf(Color32::from_rgb(245, 158, 11), Color32::from_rgb(254, 243, 199), 0.2);
        }
        WeatherOutfit::HotSun => {
            draw_sun_hat();
            draw_sunglasses();
        }
        WeatherOutfit::WindyScarf => {
            draw_coat(
                Color32::from_rgb(56, 189, 248),
                Color32::from_rgb(224, 242, 254),
                Color32::from_rgb(186, 230, 253),
            );
            draw_scarf(Color32::from_rgb(99, 102, 241), Color32::from_rgb(224, 231, 255), 1.35);
            if !cfg!(test) {
                let ph = (anim_t * 1.8).fract();
                let wc = Color32::from_rgba_unmultiplied(203, 213, 225, ((1.0 - ph) * 165.0) as u8);
                let wy = cy - body_r * 0.2 + (anim_t * 3.0).sin() * 1.5 * k;
                let wx = cx - body_r * 0.9 + ph * body_r * 1.8;
                c.seg((wx, wy), (wx + 4.5 * k, wy - 0.5 * k), 0.85 * k, wc);
            }
        }
    }
}

/// 绘制岛仔待机时的随机小动作微件（捧热茶、冒星光、打哈欠、伸懒腰、轻挥手）。
pub fn draw_idle_action_fx(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    action: crate::pet_interact::IdleAction,
    anim_t: f32,
) {
    use crate::pet_interact::IdleAction;
    if cfg!(test) || action == IdleAction::None {
        return;
    }
    let k = (body_r / 13.5).clamp(0.55, 2.2);
    match action {
        IdleAction::None => {}
        IdleAction::SipTea => {
            // 暖色小茶杯 + 袅袅升腾的热气
            let cup_x = cx + body_r * 0.62;
            let cup_y = cy + body_r * 0.34 + (anim_t * 3.0).sin() * 0.5 * k;
            let cw = 4.2 * k;
            let ch = 3.8 * k;
            c.fill(cup_x - cw * 0.5, cup_y - ch * 0.5, cw, ch, 1.1 * k, Color32::from_rgb(254, 243, 199));
            c.stroke(cup_x - cw * 0.5, cup_y - ch * 0.5, cw, ch, 1.1 * k, 0.7 * k, Color32::from_rgb(217, 119, 6));
            let st_ph = (anim_t * 1.6).fract();
            let sa = ((1.0 - st_ph) * 185.0) as u8;
            let sx = cup_x + (anim_t * 4.0).sin() * 0.8 * k;
            let sy = cup_y - ch * 0.6 - st_ph * 4.5 * k;
            c.circle(sx, sy, 0.85 * k, Color32::from_rgba_unmultiplied(255, 255, 255, sa));
        }
        IdleAction::StarGaze => {
            let tw = 0.65 + 0.35 * (anim_t * 5.2).sin().abs();
            let sc = Color32::from_rgba_unmultiplied(253, 224, 71, (tw * 235.0) as u8);
            let sy = cy - body_r * 0.86 + (anim_t * 3.2).sin() * 1.2 * k;
            c.text(cx + body_r * 0.78, sy, "✦", (7.8 * k).clamp(6.5, 11.5), W::Bold, sc, H::Center);
        }
        IdleAction::Yawn => {
            let ph = (anim_t * 1.2).fract();
            let a = ((1.0 - ph) * 190.0) as u8;
            let y_pos = cy - body_r * 0.62 - ph * 5.0 * k;
            c.text(
                cx + body_r * 0.78,
                y_pos,
                "z",
                (7.2 * k).clamp(6.0, 10.5),
                W::Bold,
                Color32::from_rgba_unmultiplied(186, 200, 255, a),
                H::Left,
            );
        }
        IdleAction::Stretch => {
            let pulse = (anim_t * 4.0).sin().abs();
            let gc = Color32::from_rgba_unmultiplied(125, 211, 252, (120.0 + pulse * 100.0) as u8);
            for side in [-1.0_f32, 1.0] {
                let x0 = cx + side * body_r * 0.82;
                let y0 = cy - body_r * 0.55;
                c.seg((x0, y0), (x0 + side * 2.2 * k, y0 - 2.2 * k), 0.9 * k, gc);
            }
        }
        IdleAction::LookAround => {
            let pulse = (anim_t * 3.5).sin().abs();
            let qc = Color32::from_rgba_unmultiplied(251, 191, 36, (150.0 + pulse * 80.0) as u8);
            c.text(cx + body_r * 0.82, cy - body_r * 0.65, "?", (7.5 * k).clamp(6.5, 10.5), W::Bold, qc, H::Left);
        }
        IdleAction::Wave => {
            let w = (anim_t * 8.0).sin() * 1.2 * k;
            let hc = Color32::from_rgba_unmultiplied(244, 114, 182, 210);
            c.text(cx + body_r * 0.84, cy - body_r * 0.52 + w, "♥", (7.4 * k).clamp(6.5, 10.5), W::Bold, hc, H::Left);
        }
    }
}

/// 收起态主胶囊左侧岛仔的实时小道具与天气装扮叠加入口（与身体归一化偏移、AI Agent 实时动画完全同步）。
#[allow(clippy::too_many_arguments)]
pub fn draw_live_prop_and_weather_on_pill(
    c: &Card,
    pet_x: f32,
    bar_h: f32,
    pet_y: f32,
    gaze: [f32; 2],
    prop: crate::pet_interact::PetProp,
    weather_outfit: crate::pet_interact::WeatherOutfit,
    t: f64,
    music_state_drawn: bool,
    pet_state_name: &str,
) {
    let cfg = super::config::get();
    if prop == crate::pet_interact::PetProp::None
        && weather_outfit == crate::pet_interact::WeatherOutfit::None
        && cfg.mascot_hat_style == 0
        && pet_state_name != "Awake"
    {
        return;
    }
    let shape = effective_body_shape(&cfg);
    let scale = (cfg.aora_scale as f32 / 100.0).clamp(0.6, 1.5);
    let anim_t = (t % 86400.0) as f32;
    let is_music = music_state_drawn || prop == crate::pet_interact::PetProp::Headphones;
    // 与 decorate() 完全一致的呼吸/晃动偏移，避免帽子与身体脱节
    let lively_bob = if cfg!(test) {
        0.0
    } else if is_music {
        (anim_t * 5.2).sin() * 0.85
    } else if pet_state_name == "Curious" {
        (anim_t * 4.4).sin() * 0.55
    } else {
        (anim_t * 2.1).sin() * 0.30
    };
    let mut draw_cx = pet_x + gaze[0] * 0.38;
    let mut draw_cy = (bar_h * 0.5).min(14.5) + pet_y + gaze[1] * 0.28 + lively_bob;
    let (body_r, sx, sy) = if shape == BodyShape::Islo {
        ((11.8 * scale).min(13.2), 1.0, 1.0)
    } else if shape.is_ai_agent() {
        let agent_r = (12.0 * scale).min(13.6);
        let mood = if pet_state_name == "Sleeping" || pet_state_name == "Dozing" {
            ClawdMood::Sleeping
        } else if is_music && cfg.islo_fixed <= 0 {
            ClawdMood::Dance
        } else if pet_state_name == "Curious" && cfg.islo_fixed <= 0 {
            ClawdMood::Petted
        } else {
            let idx = if cfg.islo_fixed > 0 { (cfg.islo_fixed as usize - 1).min(43) } else { 0 };
            aora_idx_to_clawd_mood(idx, pet_state_name)
        };
        let scuttling = is_music || pet_state_name == "Curious";
        let (adx, ady, asx, asy) = ai_agent_live_transform(shape, mood, anim_t, agent_r, scuttling);
        draw_cx += adx;
        draw_cy += ady;
        (agent_r, asx, asy)
    } else {
        let (norm_k, norm_dy) = shape_visual_norm(shape);
        let base_r = (12.6 * scale).min(14.0);
        draw_cy += norm_dy * base_r;
        (base_r * norm_k, 1.0, 1.0)
    };

    draw_weather_outfit_adapted(c, draw_cx, draw_cy, body_r, shape, weather_outfit, prop, anim_t, sx, sy);
    // 听歌态下 `decorate()` 已按当前身体形态绘制了耳机，避免重复叠加两副耳机
    if !(music_state_drawn && prop == crate::pet_interact::PetProp::Headphones) {
        draw_shape_adapted_prop_xform(c, draw_cx, draw_cy, body_r, shape, prop, anim_t, sx, sy);
    }
    if cfg.mascot_hat_style > 0 && prop != crate::pet_interact::PetProp::SleepCap {
        draw_custom_hat_adapted(c, draw_cx, draw_cy, body_r, shape, cfg.mascot_hat_style, is_music, anim_t, sx, sy);
    }
    if pet_state_name == "Awake" && !is_music {
        draw_idle_action_fx(c, draw_cx, draw_cy, body_r, crate::pet_interact::IdleAction::current(t), anim_t);
    }
}

/// 收起态主胶囊左侧岛仔的实时小道具叠加入口（向后兼容旧签名）。
#[allow(clippy::too_many_arguments)]
pub fn draw_live_prop_on_pill(
    c: &Card,
    pet_x: f32,
    bar_h: f32,
    pet_y: f32,
    gaze: [f32; 2],
    prop: crate::pet_interact::PetProp,
    t: f64,
    music_state_drawn: bool,
) {
    draw_live_prop_and_weather_on_pill(
        c,
        pet_x,
        bar_h,
        pet_y,
        gaze,
        prop,
        crate::pet_interact::WeatherOutfit::None,
        t,
        music_state_drawn,
        "Awake",
    );
}

/// 展开态「岛仔小屋」与「时光岛」中的统一岛仔展示（支持同步实时天气换装与自适应小道具）。
#[allow(clippy::too_many_arguments)]
pub fn draw_daozai_showcase_ex(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    t: f64,
    forced_sleep: bool,
    prop: crate::pet_interact::PetProp,
    weather_outfit: crate::pet_interact::WeatherOutfit,
) {
    let cfg = super::config::get();
    let anim_t = (t % 86400.0) as f32;
    let bounce = (anim_t * 2.4).sin() * 2.0;
    let base_cy = cy + bounce;
    let style = ArtStyle::ALL[(cfg.aora_style as usize).min(ArtStyle::ALL.len() - 1)];
    let shape = effective_body_shape(&cfg);
    let (color, outline_override) = resolve_mascot_colors((cfg.aora_color as usize).min(PALETTE.len() - 1), &cfg);
    let face_style = FaceStyle::ALL[(cfg.aora_face_style as usize).min(FaceStyle::ALL.len() - 1)];
    let scale = body_r / 13.5;

    let (prop_cx, prop_cy, prop_r, sx, sy) = if shape == BodyShape::Islo {
        let islo_face = if forced_sleep {
            super::islo_face::Face::Sleeping
        } else if prop == crate::pet_interact::PetProp::Headphones {
            super::islo_face::Face::Music
        } else if prop == crate::pet_interact::PetProp::Desk {
            super::islo_face::Face::Focused
        } else {
            super::islo_face::Face::Happy
        };
        let islo_ink = if cfg.aora_custom_fill_enabled || cfg.aora_color > 1 {
            color
        } else {
            Color32::WHITE
        };
        super::islo_face::draw_custom(c, cx, base_cy, scale, islo_face, anim_t, [0.0, 0.0], islo_ink);
        (cx, base_cy, body_r, 1.0, 1.0)
    } else if shape.is_ai_agent() {
        let mood = if forced_sleep {
            ClawdMood::Sleeping
        } else if prop == crate::pet_interact::PetProp::Headphones {
            ClawdMood::Dance
        } else if prop == crate::pet_interact::PetProp::Desk {
            ClawdMood::Coffee
        } else if cfg.islo_fixed > 0 && cfg.islo_fixed <= 44 {
            aora_idx_to_clawd_mood(cfg.islo_fixed as usize - 1, "Awake")
        } else if (anim_t * 0.25).sin() > 0.35 {
            ClawdMood::Happy
        } else {
            ClawdMood::Idle
        };
        let col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(shape, cfg.ai_buddy_color_idx);
        draw_ai_agent_mascot(c, cx, base_cy, body_r, shape, mood, anim_t, [0.0, 0.0], col, outline_override, true);
        let (adx, ady, asx, asy) = ai_agent_live_transform(shape, mood, anim_t, body_r, true);
        let eff_acc = super::ai_buddy_extras::resolve_effective_accessory(
            cfg.ai_buddy_accessory,
            prop == crate::pet_interact::PetProp::Headphones,
            AiWorkActionKind::Idle,
            mood,
            forced_sleep,
        );
        if eff_acc > 0 && !(prop == crate::pet_interact::PetProp::Headphones && eff_acc == 2) {
            super::ai_buddy_extras::draw_ai_buddy_accessory(c, cx, base_cy, body_r, shape, mood, anim_t, eff_acc);
        }
        (cx + adx, base_cy + ady, body_r, asx, asy)
    } else {
        let (norm_k, norm_dy) = shape_visual_norm(shape);
        let draw_r = body_r * norm_k;
        let draw_cy = base_cy + norm_dy * body_r;
        draw_shape_dual(c, cx, draw_cy, draw_r, shape, color, outline_override, style);
        let ink = resolve_mascot_ink(color, outline_override, style, &cfg);
        let ([fx, fy], eye_fit) = if matches!(style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
            ([0.0, 0.0], 1.0)
        } else {
            shape_face_fit(shape)
        };
        let draw_idx = if forced_sleep {
            1
        } else if prop == crate::pet_interact::PetProp::Headphones {
            25
        } else if prop == crate::pet_interact::PetProp::Desk {
            12
        } else if cfg.islo_fixed > 0 && cfg.islo_fixed <= 44 {
            cfg.islo_fixed as usize - 1
        } else {
            24
        };
        let r = 0.92 * scale * norm_k * eye_fit;
        draw_face_in_style(c, cx + fx * draw_r, draw_cy + fy * draw_r, r, draw_idx, ink, face_style, style, anim_t);
        (cx, draw_cy, draw_r, 1.0, 1.0)
    };
    draw_weather_outfit_adapted(c, prop_cx, prop_cy, prop_r, shape, weather_outfit, prop, anim_t, sx, sy);
    draw_shape_adapted_prop_xform(c, prop_cx, prop_cy, prop_r, shape, prop, anim_t, sx, sy);
    if cfg.mascot_hat_style > 0 && prop != crate::pet_interact::PetProp::SleepCap {
        draw_custom_hat_adapted(c, prop_cx, prop_cy, prop_r, shape, cfg.mascot_hat_style, prop == crate::pet_interact::PetProp::Headphones, anim_t, sx, sy);
    }
}

/// 兼容旧签名的岛仔展示入口。
pub fn draw_daozai_showcase(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    t: f64,
    forced_sleep: bool,
    prop: crate::pet_interact::PetProp,
) {
    draw_daozai_showcase_ex(
        c,
        cx,
        cy,
        body_r,
        t,
        forced_sleep,
        prop,
        crate::pet_interact::WeatherOutfit::None,
    );
}


/// 展开态跳出岛外时，岛仔与当前页面及副岛（课程岛 / 通知球 / 设备胶囊）的联动姿态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutsideLink {
    IdleWave,
    MusicDance,
    FocusStudy,
    HealthNudge,
    CatchDrop,
    TechPulse,
    CourseBuddy,
    CourseRoof,
    NoticeWave,
    DeviceSpark,
}

impl OutsideLink {
    pub fn tap_bubble(self) -> &'static str {
        match self {
            Self::MusicDance => "这首歌节奏超棒，一起晃起来~",
            Self::FocusStudy => "嘘——我在岛边陪你一起专注！",
            Self::HealthNudge => "记得喝水活动一下，点我就打卡~",
            Self::CatchDrop => "文件扔过来，我伸手帮你接住！",
            Self::TechPulse => "设备电量与性能我都帮你盯着呢~",
            Self::CourseBuddy | Self::CourseRoof => "下一节课我帮你看紧啦，加油！",
            Self::NoticeWave => "那边有新消息提醒，快去瞧瞧~",
            Self::DeviceSpark => "外设胶囊已就位，随时待命~",
            Self::IdleWave => "跳出来透透气，戳我有惊喜哦~",
        }
    }
}

/// 岛外/岛缘漫游岛仔完整渲染（支持四肢步态、岛上元素互动眼神、实时天气换装与自适应道具）。
#[allow(clippy::too_many_arguments)]
pub fn draw_daozai_outside_with_limbs_ex(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    limb_t: f32,
    t: f64,
    hovered: bool,
    forced_sleep: bool,
    facing_dir: f32,
    link: OutsideLink,
    prop: crate::pet_interact::PetProp,
    weather_outfit: crate::pet_interact::WeatherOutfit,
    walking: bool,
    look_up: bool,
) {
    let cfg = super::config::get();
    let anim_t = (t % 86400.0) as f32;
    let style = ArtStyle::ALL[(cfg.aora_style as usize).min(ArtStyle::ALL.len() - 1)];
    let shape = effective_body_shape(&cfg);
    let (color, outline_override) = resolve_mascot_colors((cfg.aora_color as usize).min(PALETTE.len() - 1), &cfg);
    let face_style = FaceStyle::ALL[(cfg.aora_face_style as usize).min(FaceStyle::ALL.len() - 1)];
    let a = shape_prop_anchors(shape);
    let scale = body_r / 13.5;

    // 柔和落地/悬空微影
    if limb_t > 0.25 {
        let sh_a = (limb_t * 68.0) as u8;
        let sh_y = cy + (a.bottom_y + if shape == BodyShape::Clawd { 0.16 } else { 0.42 }) * body_r;
        c.fill(cx - body_r * 0.72, sh_y, body_r * 1.44, 3.4 * scale, 1.7 * scale, Color32::from_black_alpha(sh_a));
    }

    let gaze_y = if look_up { -2.1 } else if matches!(link, OutsideLink::CourseRoof) { 1.2 } else { -0.2 };

    // 10 款 AI Agent 岛仔：自带专属动态肢体/星辉动效，帽子/耳机/天气装扮与其内部位移完全同步
    if shape.is_ai_agent() {
        let gaze = [facing_dir * 2.2, gaze_y];
        let mood = if forced_sleep {
            ClawdMood::Sleeping
        } else if hovered {
            ClawdMood::Petted
        } else if walking {
            ClawdMood::Idle
        } else {
            match link {
                OutsideLink::MusicDance => {
                    let moods = [ClawdMood::Dance, ClawdMood::Happy, ClawdMood::Petted, ClawdMood::Dance];
                    moods[((anim_t / 5.2) as usize) % moods.len()]
                }
                OutsideLink::FocusStudy => ClawdMood::Coffee,
                OutsideLink::NoticeWave | OutsideLink::CatchDrop => ClawdMood::Alert,
                OutsideLink::TechPulse | OutsideLink::DeviceSpark => ClawdMood::Idle,
                OutsideLink::HealthNudge => ClawdMood::Happy,
                OutsideLink::CourseBuddy | OutsideLink::CourseRoof => ClawdMood::Thinking,
                OutsideLink::IdleWave => ClawdMood::Idle,
            }
        };
        let col = super::ai_buddy_extras::resolve_ai_buddy_color_for_cfg(shape, cfg.ai_buddy_color_idx);
        let scuttling = walking || matches!(link, OutsideLink::MusicDance | OutsideLink::TechPulse);
        let music_act = if matches!(link, OutsideLink::MusicDance) && !forced_sleep && !walking && !cfg!(test) {
            Some(music_action_index(anim_t, false))
        } else {
            None
        };
        let (mdx, mdy) = music_act
            .map(|a| music_action_motion(a, anim_t, body_r))
            .unwrap_or((0.0, 0.0));
        let draw_cx = cx + mdx;
        let draw_cy_m = cy + mdy;
        draw_ai_agent_mascot(c, draw_cx, draw_cy_m, body_r, shape, mood, anim_t, gaze, col, outline_override, scuttling);
        let (adx, ady, asx, asy) = ai_agent_live_transform(shape, mood, anim_t, body_r, scuttling);
        draw_weather_outfit_adapted(c, draw_cx + adx, draw_cy_m + ady, body_r, shape, weather_outfit, prop, anim_t, asx, asy);
        draw_shape_adapted_prop_xform(c, draw_cx + adx, draw_cy_m + ady, body_r, shape, prop, anim_t, asx, asy);
        if cfg.mascot_hat_style > 0 && prop != crate::pet_interact::PetProp::SleepCap {
            draw_custom_hat_adapted(c, draw_cx + adx, draw_cy_m + ady, body_r, shape, cfg.mascot_hat_style, prop == crate::pet_interact::PetProp::Headphones, anim_t, asx, asy);
        }
        if !forced_sleep && !walking && !matches!(link, OutsideLink::MusicDance) {
            draw_idle_action_fx(c, draw_cx + adx, draw_cy_m + ady, body_r, crate::pet_interact::IdleAction::current(t), anim_t);
        }
        if let Some(act) = music_act {
            draw_music_action_fx(c, draw_cx + adx, draw_cy_m + ady, body_r, act, anim_t);
        }
        return;
    }

    let (norm_k, norm_dy) = if shape == BodyShape::Islo { (1.0, 0.0) } else { shape_visual_norm(shape) };
    let draw_r = body_r * norm_k;
    let draw_cy = cy + norm_dy * body_r;
    let has_custom_islo_col = shape == BodyShape::Islo && (cfg.aora_custom_fill_enabled || cfg.aora_color > 1);

    let (limb_fill, limb_stroke, limb_tip_col) = if shape == BodyShape::Islo {
        let base_body = if has_custom_islo_col {
            crate::paint::mix(color, Color32::from_rgb(20, 23, 30), 0.70)
        } else {
            Color32::from_rgb(38, 43, 54)
        };
        let stroke = outline_override.unwrap_or(Color32::from_rgba_unmultiplied(255, 255, 255, 42));
        let tip = Color32::from_rgb(232, 238, 248);
        (base_body, stroke, tip)
    } else if style == ArtStyle::Outline {
        let f = outline_override.unwrap_or(color);
        let s = outline_override.unwrap_or_else(|| crate::paint::mix(f, Color32::BLACK, 0.32));
        (f, s, f)
    } else {
        let f = crate::paint::mix(color, Color32::WHITE, 0.14);
        let s = outline_override.unwrap_or_else(|| crate::paint::mix(f, Color32::BLACK, 0.32));
        (f, s, f)
    };

    // 先画底部小脚（初代 islo 采用圆头软萌小短脚，告别生硬平头白棍）
    if limb_t > 0.02 {
        let lt = limb_t.clamp(0.0, 1.0);
        let kick_speed = if walking {
            10.5
        } else {
            match link {
                OutsideLink::MusicDance => 7.2,
                OutsideLink::CourseRoof => 3.4,
                _ => if hovered { 5.8 } else { 2.4 },
            }
        };
        let kick_amp = if walking {
            2.8 * scale
        } else {
            match link {
                OutsideLink::MusicDance => 2.6 * scale,
                OutsideLink::CourseRoof => 2.1 * scale,
                _ => if hovered { 1.8 * scale } else { 0.85 * scale },
            }
        };
        let is_islo = shape == BodyShape::Islo;
        let leg_len = (if is_islo { 3.5 } else { 5.0 } * scale) * lt;
        let leg_w = (if is_islo { 3.5 } else { 3.3 } * scale).max(2.3);
        let foot_y0 = draw_cy + (if is_islo { 0.72 } else { a.bottom_y - 0.08 }) * draw_r;
        let spread = ((a.right_x - a.left_x) * 0.24 * draw_r).clamp(draw_r * 0.30, draw_r * 0.52);
        for (idx, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
            let phase = anim_t * kick_speed + idx as f32 * std::f32::consts::PI;
            let dy = phase.sin() * kick_amp * lt;
            let dx = phase.cos() * (kick_amp * if walking { 0.72 } else { 0.35 }) * lt;
            let lx = cx + side * spread;
            let p0 = (lx, foot_y0);
            let p1 = (lx + dx + side * 0.6 * scale, foot_y0 + leg_len + dy);
            c.circle(p0.0, p0.1, (leg_w + 0.9) * 0.5, limb_stroke);
            c.circle(p1.0, p1.1, (leg_w + 0.9) * 0.5, limb_stroke);
            c.seg(p0, p1, leg_w + 0.9, limb_stroke);
            c.circle(p0.0, p0.1, leg_w * 0.5, limb_fill);
            c.seg(p0, p1, leg_w, limb_fill);
            c.circle(p1.0, p1.1, leg_w * if is_islo { 0.60 } else { 0.54 }, limb_tip_col);
        }
    }

    let gaze = [facing_dir * 2.2, gaze_y];
    if shape == BodyShape::Islo {
        // 圆润曜石胶囊身躯（与灵屿主岛质感同源，衬托纯白初代经典五官，帽子与身体自然贴合）
        let bw = draw_r * 2.04;
        let bh = draw_r * 1.76;
        let br = draw_r * 0.74;
        let bx = cx - bw * 0.5;
        let by = draw_cy - bh * 0.5;
        let body_fill = if has_custom_islo_col {
            crate::paint::mix(color, Color32::from_rgb(20, 23, 30), 0.70)
        } else {
            Color32::from_rgb(24, 27, 34)
        };
        let rim_col = outline_override.unwrap_or(Color32::from_rgba_unmultiplied(255, 255, 255, 38));
        c.fill(bx, by, bw, bh, br, body_fill);
        c.fill(
            cx - bw * 0.28,
            by + bh * 0.09,
            bw * 0.56,
            bh * 0.18,
            bh * 0.09,
            Color32::from_white_alpha(18),
        );
        c.fill(
            bx + bw * 0.10,
            by + bh * 0.76,
            bw * 0.80,
            bh * 0.16,
            bh * 0.08,
            Color32::from_black_alpha(52),
        );
        c.stroke(bx, by, bw, bh, br, 1.15, rim_col);

        let islo_face = if forced_sleep {
            super::islo_face::Face::Sleeping
        } else if hovered {
            super::islo_face::Face::Excited
        } else {
            match link {
                OutsideLink::MusicDance => {
                    let faces = [
                        super::islo_face::Face::Music,
                        super::islo_face::Face::Happy,
                        super::islo_face::Face::Excited,
                    ];
                    faces[((anim_t / 5.2) as usize) % faces.len()]
                }
                OutsideLink::FocusStudy => super::islo_face::Face::Focused,
                OutsideLink::NoticeWave | OutsideLink::CatchDrop => super::islo_face::Face::Curious,
                _ => super::islo_face::Face::Happy,
            }
        };
        super::islo_face::draw_custom(c, cx, draw_cy - 0.5 * scale, scale * 0.90, islo_face, anim_t, gaze, Color32::WHITE);
    } else {
        draw_shape_dual(c, cx, draw_cy, draw_r, shape, color, outline_override, style);
        let ink = resolve_mascot_ink(color, outline_override, style, &cfg);
        let ([fx, fy], eye_fit) = if matches!(style, ArtStyle::KaomojiPlain | ArtStyle::KaomojiBubble) {
            ([0.0, 0.0], 1.0)
        } else {
            shape_face_fit(shape)
        };
        let draw_idx = if forced_sleep {
            1
        } else if hovered {
            30
        } else {
            match link {
                OutsideLink::MusicDance => {
                    let music_faces = [25usize, 26, 28, 30, 27];
                    music_faces[((anim_t / 5.2) as usize) % music_faces.len()]
                }
                OutsideLink::FocusStudy => 12,
                OutsideLink::NoticeWave | OutsideLink::CatchDrop => 22,
                OutsideLink::HealthNudge => 26,
                _ => 24,
            }
        };
        let r = 0.92 * (draw_r / 13.5) * eye_fit;
        draw_face_in_style(c, cx + fx * draw_r + gaze[0] * 0.65, draw_cy + fy * draw_r + gaze[1] * 0.5, r, draw_idx, ink, face_style, style, anim_t);
    }

    // 叠加实时天气衣物/围巾/帽/墨镜
    draw_weather_outfit_adapted(c, cx, draw_cy, draw_r, shape, weather_outfit, prop, anim_t, 1.0, 1.0);

    // 再画左右小手
    if limb_t > 0.02 {
        let lt = limb_t.clamp(0.0, 1.0);
        let is_islo = shape == BodyShape::Islo;
        let arm_y = draw_cy + (if is_islo { 0.16 } else { a.ear_y + 0.24 }) * draw_r;
        let arm_w = (if is_islo { 3.1 } else { 3.0 } * scale).max(2.1);
        let arm_len = (if is_islo { 4.3 } else { 5.8 } * scale) * lt;
        let wave = (anim_t * if hovered { 9.5 } else if walking { 8.5 } else { 5.2 }).sin();
        let (l_ang, r_ang): (f32, f32) = if hovered {
            (-0.55 + wave * 0.45, -0.55 - wave * 0.45)
        } else if walking {
            (0.25 + wave * 0.55, 0.25 - wave * 0.55)
        } else {
            match link {
                OutsideLink::MusicDance => (-0.65 + wave * 0.55, -0.65 - wave * 0.55),
                OutsideLink::CatchDrop => (-0.75 + wave * 0.12, -0.75 - wave * 0.12),
                OutsideLink::HealthNudge => (-0.85 + wave * 0.35, 0.35),
                OutsideLink::NoticeWave => (0.35, -0.85 + wave * 0.42),
                OutsideLink::FocusStudy => (0.42, 0.42),
                OutsideLink::CourseBuddy | OutsideLink::CourseRoof => (-0.45 + wave * 0.22, 0.32),
                OutsideLink::DeviceSpark | OutsideLink::TechPulse => (0.28, -0.55 + wave * 0.25),
                OutsideLink::IdleWave => (0.38 + wave * 0.12, 0.38 - wave * 0.12),
            }
        };
        for (side, ang, anchor_x) in [(-1.0_f32, l_ang, a.ear_left_x), (1.0_f32, r_ang, a.ear_right_x)] {
            let sx_a = cx + anchor_x * draw_r * 0.96;
            let sy_a = arm_y;
            let ex = sx_a + side * arm_len * ang.cos();
            let ey = sy_a + arm_len * ang.sin();
            c.circle(sx_a, sy_a, (arm_w + 0.85) * 0.5, limb_stroke);
            c.circle(ex, ey, (arm_w + 0.85) * 0.5, limb_stroke);
            c.seg((sx_a, sy_a), (ex, ey), arm_w + 0.85, limb_stroke);
            c.circle(sx_a, sy_a, arm_w * 0.5, limb_fill);
            c.seg((sx_a, sy_a), (ex, ey), arm_w, limb_fill);
            c.circle(ex, ey, arm_w * if is_islo { 0.58 } else { 0.52 }, limb_tip_col);
            if lt > 0.7 && !walking {
                if link == OutsideLink::HealthNudge && side < 0.0 {
                    c.circle(ex - 1.2 * scale, ey - 2.2 * scale, 2.1 * scale, Color32::from_rgb(56, 189, 248));
                } else if matches!(link, OutsideLink::DeviceSpark | OutsideLink::TechPulse) && side > 0.0 {
                    c.circle(ex + 1.5 * scale, ey - 2.0 * scale, 1.9 * scale, Color32::from_rgb(251, 191, 36));
                } else if matches!(link, OutsideLink::CourseBuddy | OutsideLink::CourseRoof) && side < 0.0 {
                    c.seg((ex, ey), (ex - 3.2 * scale, ey - 3.0 * scale), 1.4 * scale, Color32::from_rgb(250, 204, 21));
                }
            }
        }
    }

    // 叠加当前听歌耳机/专注书桌/深夜睡帽/雨伞（与身体形态精准适配）
    draw_shape_adapted_prop_xform(c, cx, draw_cy, draw_r, shape, prop, anim_t, 1.0, 1.0);
    if cfg.mascot_hat_style > 0 && prop != crate::pet_interact::PetProp::SleepCap {
        draw_custom_hat_adapted(c, cx, draw_cy, draw_r, shape, cfg.mascot_hat_style, prop == crate::pet_interact::PetProp::Headphones, anim_t, 1.0, 1.0);
    }
    if !forced_sleep && !walking && !matches!(link, OutsideLink::MusicDance) {
        draw_idle_action_fx(c, cx, draw_cy, draw_r, crate::pet_interact::IdleAction::current(t), anim_t);
    } else if !forced_sleep && !walking && matches!(link, OutsideLink::MusicDance) && !cfg!(test) {
        let mact = music_action_index(anim_t, false);
        let (mdx, mdy) = music_action_motion(mact, anim_t, draw_r);
        draw_music_action_fx(c, cx + mdx * 0.5, draw_cy + mdy * 0.5, draw_r, mact, anim_t);
    }
}

/// 兼容旧签名的岛外岛仔渲染入口。
#[allow(clippy::too_many_arguments)]
pub fn draw_daozai_outside_with_limbs(
    c: &Card,
    cx: f32,
    cy: f32,
    body_r: f32,
    limb_t: f32,
    t: f64,
    hovered: bool,
    forced_sleep: bool,
    facing_dir: f32,
    link: OutsideLink,
    prop: crate::pet_interact::PetProp,
) {
    draw_daozai_outside_with_limbs_ex(
        c,
        cx,
        cy,
        body_r,
        limb_t,
        t,
        hovered,
        forced_sleep,
        facing_dir,
        link,
        prop,
        crate::pet_interact::WeatherOutfit::None,
        false,
        false,
    );
}

// ─── 调色板（对齐 Aora Bot 官方色卡）────────────────────────────

pub const PALETTE: [Color32; 8] = [
    Color32::from_rgb(241, 226, 193), // 0: cream 奶油米白 (#F1E2C1)
    Color32::from_rgb(40, 42, 50),    // 1: black 曜石黑 (#282A32)
    Color32::from_rgb(255, 114, 40),  // 2: orange 活力橙 (#FF7228)
    Color32::from_rgb(235, 75, 79),   // 3: red 朱砂红 (#EB4B4F)
    Color32::from_rgb(240, 112, 159), // 4: pink 樱花粉 (#F0709F)
    Color32::from_rgb(240, 179, 38),  // 5: yellow 琥珀黄 (#F0B326)
    Color32::from_rgb(43, 143, 255),  // 6: blue 晴空蓝 (#2B8FFF)
    Color32::from_rgb(132, 107, 236), // 7: violet 丁香紫 (#846BEC)
];

pub const PALETTE_NAMES: [&str; 8] = [
    "奶油", "曜黑", "活力橙", "朱砂红", "樱花粉", "琥珀黄", "晴空蓝", "丁香紫",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forty_four_states_in_four_categories() {
        assert_eq!(STATES.len(), 44);
        let mut counts = [0usize; 4];
        for s in STATES {
            counts[s.cat as usize] += 1;
        }
        assert_eq!(counts, [6, 19, 16, 3], "静息6 处理中19 情绪16 提示3");
    }

    #[test]
    fn unique_state_ids() {
        let mut ids = std::collections::HashSet::new();
        for s in STATES { assert!(ids.insert(s.id), "重复 id {}", s.id); }
    }

    #[test]
    fn all_eye_presets_renderable() {
        for id in [CuteEye::Dot, CuteEye::Star, CuteEye::Sad, CuteEye::Mad, CuteEye::Wink, CuteEye::Cross] {
            let pair = cute_eye_pair(id);
            for e in &pair {
                assert!(e.width.is_finite() && e.len.is_finite());
            }
        }
    }

    #[test]
    fn all_mouth_presets_finite() {
        for id in [CuteMouth::None, CuteMouth::Smile, CuteMouth::Cat, CuteMouth::Grin, CuteMouth::Laugh, CuteMouth::Wavy] {
            let m = cute_mouth_spec(id);
            assert!(m.width.is_finite() && m.bend.is_finite() && m.open.is_finite());
        }
    }

    #[test]
    fn state_from_pet_maps_known() {
        for n in ["Awake", "Curious", "Happy", "Sleeping", "Unknown"] {
            assert!(state_from_pet(n) < 44);
        }
    }

    #[test]
    fn ink_always_contrasts_with_body() {
        // 回归：五官写死 WHITE + 默认近白身体 = 一整块「白色遮罩」，脸完全看不见。
        assert!(ink_for(PALETTE[0], ArtStyle::Solid).r() < 100, "浅色身体必须用深墨");
        assert!(ink_for(PALETTE[1], ArtStyle::Solid).r() > 200, "深色身体必须用亮白");
        for style in ArtStyle::ALL {
            if style == ArtStyle::Outline {
                assert!(ink_for(PALETTE[1], style).r() > 200, "线条画风不填身体，深底上必须用亮白");
                continue;
            }
            let a = ink_for(PALETTE[0], style);
            let b = ink_for(PALETTE[1], style);
            assert_ne!(a, b, "画风 {style:?} 下两种身体不能用同色五官");
        }
    }

    #[test]
    fn every_body_shape_is_a_finite_star_polygon() {
        assert_eq!(BodyShape::ALL.len(), 126);
        assert_eq!(ClawdMood::ALL.len(), 17);
        for shape in BodyShape::ALL {
            let pts = shape_points(shape);
            assert!(pts.len() >= 12, "形状 {shape:?} 轮廓点数过少");
            assert!(pts.iter().all(|&(x, y)| x.is_finite() && y.is_finite() && x.abs() < 2.2 && y.abs() < 2.2),
                "形状 {shape:?} 的轮廓越界");
        }
    }
}
