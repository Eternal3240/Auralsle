//! 完整引入 `wangzhaode/clawdicons` 全部 65 态开发/工具/状态/生活上下文图标体系：
//! - Tools (10): Read, Edit, Write, Bash, Glob, Grep, LSP, WebFetch, WebSearch, Notebook
//! - Dev Actions (21): Git, Commit, Merge, PR, Diff, Debug, Test, Build, Deploy, Install, Lint, Review, HTTP, Docker, SSH, Database, API, Logs, CI/CD, Config, Env Vars
//! - States (12): Agent, Explore, Plan, Think, Answer, Ask, Wait, Error, Success, Confused, Eureka, Focus
//! - Life (22): Rest, Run, Sleep, Drink, Eat, Coffee, Happy, Sad, Music, Game, Book, Wave, Meditate, Rain, Love, Workout, Cook, Travel, Photo, Dance, Pet, Birthday

use eframe::egui::Color32;
use std::f32::consts::TAU;
use crate::paint::Card;
use super::aora_face::ClawdMood;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ClawdIconKind {
    // Tools (10)
    Read = 0,
    Edit = 1,
    Write = 2,
    Bash = 3,
    Glob = 4,
    Grep = 5,
    Lsp = 6,
    WebFetch = 7,
    WebSearch = 8,
    Notebook = 9,
    // Dev Actions (21)
    Git = 10,
    Commit = 11,
    Merge = 12,
    Pr = 13,
    Diff = 14,
    Debug = 15,
    Test = 16,
    Build = 17,
    Deploy = 18,
    Install = 19,
    Lint = 20,
    Review = 21,
    Http = 22,
    Docker = 23,
    Ssh = 24,
    Database = 25,
    Api = 26,
    Logs = 27,
    CiCd = 28,
    Config = 29,
    EnvVars = 30,
    // States (12)
    Agent = 31,
    Explore = 32,
    Plan = 33,
    Think = 34,
    Answer = 35,
    Ask = 36,
    Wait = 37,
    Error = 38,
    Success = 39,
    Confused = 40,
    Eureka = 41,
    Focus = 42,
    // Life (22)
    Rest = 43,
    Run = 44,
    Sleep = 45,
    Drink = 46,
    Eat = 47,
    Coffee = 48,
    Happy = 49,
    Sad = 50,
    Music = 51,
    Game = 52,
    Book = 53,
    Wave = 54,
    Meditate = 55,
    Rain = 56,
    Love = 57,
    Workout = 58,
    Cook = 59,
    Travel = 60,
    Photo = 61,
    Dance = 62,
    Pet = 63,
    Birthday = 64,
}

impl ClawdIconKind {
    pub const COUNT: usize = 65;

    pub const ALL: [Self; 65] = [
        Self::Read, Self::Edit, Self::Write, Self::Bash, Self::Glob,
        Self::Grep, Self::Lsp, Self::WebFetch, Self::WebSearch, Self::Notebook,
        Self::Git, Self::Commit, Self::Merge, Self::Pr, Self::Diff,
        Self::Debug, Self::Test, Self::Build, Self::Deploy, Self::Install,
        Self::Lint, Self::Review, Self::Http, Self::Docker, Self::Ssh,
        Self::Database, Self::Api, Self::Logs, Self::CiCd, Self::Config,
        Self::EnvVars,
        Self::Agent, Self::Explore, Self::Plan, Self::Think, Self::Answer,
        Self::Ask, Self::Wait, Self::Error, Self::Success, Self::Confused,
        Self::Eureka, Self::Focus,
        Self::Rest, Self::Run, Self::Sleep, Self::Drink, Self::Eat,
        Self::Coffee, Self::Happy, Self::Sad, Self::Music, Self::Game,
        Self::Book, Self::Wave, Self::Meditate, Self::Rain, Self::Love,
        Self::Workout, Self::Cook, Self::Travel, Self::Photo, Self::Dance,
        Self::Pet, Self::Birthday,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    /// 0=Tools(10), 1=Dev(21), 2=States(12), 3=Life(22)
    pub fn category(self) -> usize {
        let i = self as usize;
        if i < 10 {
            0
        } else if i < 31 {
            1
        } else if i < 43 {
            2
        } else {
            3
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Read => "读取 Read",
            Self::Edit => "编辑 Edit",
            Self::Write => "写入 Write",
            Self::Bash => "终端 Bash",
            Self::Glob => "通配 Glob",
            Self::Grep => "检索 Grep",
            Self::Lsp => "语义 LSP",
            Self::WebFetch => "抓取 Fetch",
            Self::WebSearch => "搜索 Search",
            Self::Notebook => "笔记本 NB",
            Self::Git => "Git 分支",
            Self::Commit => "提交 Commit",
            Self::Merge => "合并 Merge",
            Self::Pr => "拉取请求 PR",
            Self::Diff => "差异 Diff",
            Self::Debug => "调试 Debug",
            Self::Test => "测试 Test",
            Self::Build => "构建 Build",
            Self::Deploy => "部署 Deploy",
            Self::Install => "安装 Install",
            Self::Lint => "检查 Lint",
            Self::Review => "评审 Review",
            Self::Http => "请求 HTTP",
            Self::Docker => "容器 Docker",
            Self::Ssh => "远程 SSH",
            Self::Database => "数据库 DB",
            Self::Api => "接口 API",
            Self::Logs => "日志 Logs",
            Self::CiCd => "流水线 CI",
            Self::Config => "配置 Config",
            Self::EnvVars => "环境 Env",
            Self::Agent => "智能体",
            Self::Explore => "探索",
            Self::Plan => "规划",
            Self::Think => "思考",
            Self::Answer => "回复",
            Self::Ask => "提问",
            Self::Wait => "等待",
            Self::Error => "报错",
            Self::Success => "成功",
            Self::Confused => "困惑",
            Self::Eureka => "灵光一现",
            Self::Focus => "专注",
            Self::Rest => "休息",
            Self::Run => "奔跑",
            Self::Sleep => "睡眠",
            Self::Drink => "喝水",
            Self::Eat => "干饭",
            Self::Coffee => "咖啡",
            Self::Happy => "开心",
            Self::Sad => "难过",
            Self::Music => "听歌",
            Self::Game => "游戏",
            Self::Book => "阅读",
            Self::Wave => "挥手",
            Self::Meditate => "冥想",
            Self::Rain => "雨天",
            Self::Love => "比心",
            Self::Workout => "健身",
            Self::Cook => "下厨",
            Self::Travel => "旅行",
            Self::Photo => "拍照",
            Self::Dance => "跳舞",
            Self::Pet => "撸宠",
            Self::Birthday => "生日",
        }
    }

    pub fn mood(self) -> ClawdMood {
        match self {
            Self::Read | Self::Edit | Self::Write | Self::Bash | Self::Lsp | Self::Notebook
            | Self::Git | Self::Commit | Self::Merge | Self::Pr | Self::Diff
            | Self::Build | Self::Install | Self::Lint | Self::Review | Self::Http
            | Self::Docker | Self::Ssh | Self::Database | Self::Api | Self::Logs
            | Self::CiCd | Self::Config | Self::EnvVars | Self::Agent
            | Self::Run | Self::Workout | Self::Cook => ClawdMood::Working,

            Self::Focus | Self::Meditate => ClawdMood::Focus,
            Self::Glob | Self::Grep | Self::WebFetch | Self::WebSearch | Self::Explore
            | Self::Plan | Self::Think | Self::Book => ClawdMood::Thinking,

            Self::Confused | Self::Wait => ClawdMood::Confused,
            Self::Deploy | Self::Test | Self::Game | Self::Travel | Self::Photo => ClawdMood::Juggling,
            Self::Ask => ClawdMood::Alert,
            Self::Error | Self::Debug | Self::Sad => ClawdMood::Dizzy,
            Self::Eureka => ClawdMood::Eureka,
            Self::Success | Self::Answer | Self::Birthday => ClawdMood::Celebrate,
            Self::Happy | Self::Wave => ClawdMood::Happy,
            Self::Love | Self::Pet => ClawdMood::Petted,
            Self::Music | Self::Dance => ClawdMood::Dance,
            Self::Sleep => ClawdMood::Sleeping,
            Self::Rest | Self::Rain => ClawdMood::Yawn,
            Self::Coffee | Self::Drink | Self::Eat => ClawdMood::Coffee,
        }
    }

    pub fn palette(self) -> (Color32, Color32) {
        match self.category() {
            0 => (Color32::from_rgb(20, 34, 52), Color32::from_rgb(56, 189, 248)),  // Tools: 天青
            1 => (Color32::from_rgb(22, 42, 36), Color32::from_rgb(52, 211, 153)),  // Dev: 翠绿
            2 => match self {
                Self::Error => (Color32::from_rgb(62, 22, 28), Color32::from_rgb(248, 113, 113)),
                Self::Success | Self::Eureka => (Color32::from_rgb(20, 48, 34), Color32::from_rgb(74, 222, 128)),
                Self::Ask | Self::Confused => (Color32::from_rgb(58, 40, 16), Color32::from_rgb(251, 191, 36)),
                _ => (Color32::from_rgb(38, 28, 62), Color32::from_rgb(192, 132, 252)),
            },
            _ => match self {
                Self::Love | Self::Birthday => (Color32::from_rgb(60, 22, 42), Color32::from_rgb(244, 114, 182)),
                Self::Coffee | Self::Cook | Self::Eat => (Color32::from_rgb(52, 34, 22), Color32::from_rgb(245, 178, 96)),
                Self::Music | Self::Dance => (Color32::from_rgb(42, 24, 62), Color32::from_rgb(167, 139, 250)),
                Self::Rain | Self::Drink | Self::Sleep => (Color32::from_rgb(22, 36, 58), Color32::from_rgb(125, 211, 252)),
                _ => (Color32::from_rgb(48, 36, 22), Color32::from_rgb(251, 191, 36)),
            },
        }
    }
}

/// 根据当前 AI 会话上下文关键词、情绪与状态自动推断最贴切的 ClawdIcons 徽章。
pub fn infer_from_context(mood: ClawdMood, hint_lower: &str) -> Option<ClawdIconKind> {
    if !hint_lower.is_empty() {
        if hint_lower.contains("bash") || hint_lower.contains("shell") || hint_lower.contains("term") { return Some(ClawdIconKind::Bash); }
        if hint_lower.contains("grep") || hint_lower.contains("search") { return Some(ClawdIconKind::Grep); }
        if hint_lower.contains("glob") { return Some(ClawdIconKind::Glob); }
        if hint_lower.contains("read") { return Some(ClawdIconKind::Read); }
        if hint_lower.contains("edit") { return Some(ClawdIconKind::Edit); }
        if hint_lower.contains("write") { return Some(ClawdIconKind::Write); }
        if hint_lower.contains("web") || hint_lower.contains("fetch") { return Some(ClawdIconKind::WebFetch); }
        if hint_lower.contains("git") || hint_lower.contains("commit") { return Some(ClawdIconKind::Git); }
        if hint_lower.contains("docker") { return Some(ClawdIconKind::Docker); }
        if hint_lower.contains("test") { return Some(ClawdIconKind::Test); }
        if hint_lower.contains("build") || hint_lower.contains("cargo") { return Some(ClawdIconKind::Build); }
        if hint_lower.contains("deploy") { return Some(ClawdIconKind::Deploy); }
        if hint_lower.contains("debug") { return Some(ClawdIconKind::Debug); }
        if hint_lower.contains("sql") || hint_lower.contains("db") { return Some(ClawdIconKind::Database); }
        if hint_lower.contains("ssh") { return Some(ClawdIconKind::Ssh); }
    }
    match mood {
        ClawdMood::Working => Some(ClawdIconKind::Bash),
        ClawdMood::Thinking => Some(ClawdIconKind::Think),
        ClawdMood::Juggling => Some(ClawdIconKind::Build),
        ClawdMood::Alert => Some(ClawdIconKind::Ask),
        ClawdMood::Dizzy => Some(ClawdIconKind::Error),
        ClawdMood::Coffee => Some(ClawdIconKind::Coffee),
        _ => None,
    }
}

/// 绘制指定 `ClawdIconKind` 的完整圆形像素徽章与内部专属矢量图元。
pub fn draw_clawd_icon_badge(
    c: &Card,
    bx: f32,
    by: f32,
    br: f32,
    kind: ClawdIconKind,
    anim_t: f32,
) {
    let (bg, rim) = kind.palette();
    c.circle(bx, by + br * 0.08, br + 0.45, Color32::from_black_alpha(58));
    c.circle(bx, by, br, bg);
    c.stroke(bx - br, by - br, br * 2.0, br * 2.0, br, (br * 0.16).clamp(0.75, 1.35), rim);
    draw_clawd_icon_glyph(c, bx, by, br * 0.62, kind, rim, anim_t);
}

/// 绘制 65 个 ClawdIcons 各自独立的迷你矢量图标图形。
pub fn draw_clawd_icon_glyph(
    c: &Card,
    x: f32,
    y: f32,
    r: f32,
    kind: ClawdIconKind,
    fg: Color32,
    anim_t: f32,
) {
    let sw = (r * 0.24).clamp(0.85, 1.6);
    let hi = Color32::WHITE;
    match kind {
        // --- Tools (10) ---
        ClawdIconKind::Read | ClawdIconKind::Book => {
            c.stroke(x - r * 0.8, y - r * 0.58, r * 0.78, r * 1.16, 0.7, sw, fg);
            c.stroke(x + r * 0.02, y - r * 0.58, r * 0.78, r * 1.16, 0.7, sw, fg);
            c.seg((x - r * 0.55, y - r * 0.2), (x - r * 0.18, y - r * 0.2), sw * 0.75, hi);
            c.seg((x + r * 0.2, y - r * 0.2), (x + r * 0.55, y - r * 0.2), sw * 0.75, hi);
        }
        ClawdIconKind::Edit => {
            c.seg((x - r * 0.62, y + r * 0.62), (x + r * 0.48, y - r * 0.48), sw * 1.35, fg);
            c.circle(x + r * 0.56, y - r * 0.56, r * 0.2, hi);
            c.seg((x - r * 0.72, y + r * 0.72), (x - r * 0.45, y + r * 0.58), sw, hi);
        }
        ClawdIconKind::Write | ClawdIconKind::Logs => {
            c.stroke(x - r * 0.65, y - r * 0.78, r * 1.3, r * 1.56, 0.9, sw, fg);
            c.seg((x - r * 0.35, y - r * 0.3), (x + r * 0.35, y - r * 0.3), sw * 0.85, hi);
            c.seg((x - r * 0.35, y + r * 0.05), (x + r * 0.35, y + r * 0.05), sw * 0.85, fg);
            c.seg((x - r * 0.35, y + r * 0.4), (x + r * 0.15, y + r * 0.4), sw * 0.85, fg);
        }
        ClawdIconKind::Bash | ClawdIconKind::Ssh => {
            c.seg((x - r * 0.65, y - r * 0.42), (x - r * 0.1, y), sw, fg);
            c.seg((x - r * 0.1, y), (x - r * 0.65, y + r * 0.42), sw, fg);
            c.seg((x + r * 0.08, y + r * 0.42), (x + r * 0.68, y + r * 0.42), sw, hi);
        }
        ClawdIconKind::Glob => {
            for k in 0..3 {
                let a = k as f32 * (TAU / 6.0);
                c.seg((x - a.cos() * r * 0.68, y - a.sin() * r * 0.68), (x + a.cos() * r * 0.68, y + a.sin() * r * 0.68), sw, fg);
            }
            c.circle(x, y, r * 0.18, hi);
        }
        ClawdIconKind::Grep | ClawdIconKind::WebSearch | ClawdIconKind::Review => {
            let mr = r * 0.48;
            c.stroke(x - r * 0.18 - mr, y - r * 0.18 - mr, mr * 2.0, mr * 2.0, mr, sw, fg);
            c.seg((x + r * 0.16, y + r * 0.16), (x + r * 0.68, y + r * 0.68), sw * 1.15, hi);
        }
        ClawdIconKind::Lsp | ClawdIconKind::Api => {
            c.circle(x - r * 0.52, y, r * 0.24, fg);
            c.circle(x + r * 0.52, y - r * 0.45, r * 0.22, hi);
            c.circle(x + r * 0.52, y + r * 0.45, r * 0.22, fg);
            c.seg((x - r * 0.28, y - r * 0.08), (x + r * 0.3, y - r * 0.38), sw * 0.9, fg);
            c.seg((x - r * 0.28, y + r * 0.08), (x + r * 0.3, y + r * 0.38), sw * 0.9, fg);
        }
        ClawdIconKind::WebFetch | ClawdIconKind::Http => {
            c.stroke(x - r * 0.68, y - r * 0.68, r * 1.36, r * 1.36, r * 0.68, sw, fg);
            c.seg((x - r * 0.66, y), (x + r * 0.66, y), sw * 0.8, fg);
            c.seg((x, y - r * 0.66), (x, y + r * 0.66), sw * 0.8, hi);
        }
        ClawdIconKind::Notebook | ClawdIconKind::Plan => {
            c.stroke(x - r * 0.65, y - r * 0.72, r * 1.3, r * 1.44, 0.9, sw, fg);
            c.fill(x - r * 0.38, y - r * 0.38, r * 0.32, r * 0.32, 0.3, hi);
            c.seg((x + r * 0.05, y - r * 0.22), (x + r * 0.42, y - r * 0.22), sw * 0.85, fg);
            c.fill(x - r * 0.38, y + r * 0.08, r * 0.32, r * 0.32, 0.3, fg);
            c.seg((x + r * 0.05, y + r * 0.24), (x + r * 0.42, y + r * 0.24), sw * 0.85, fg);
        }
        // --- Dev Actions (21) ---
        ClawdIconKind::Git | ClawdIconKind::Merge | ClawdIconKind::Pr => {
            c.seg((x - r * 0.42, y - r * 0.55), (x - r * 0.42, y + r * 0.55), sw, fg);
            c.seg((x - r * 0.42, y + r * 0.1), (x + r * 0.42, y - r * 0.35), sw, hi);
            c.circle(x - r * 0.42, y - r * 0.55, r * 0.22, fg);
            c.circle(x - r * 0.42, y + r * 0.55, r * 0.22, fg);
            c.circle(x + r * 0.42, y - r * 0.35, r * 0.22, hi);
        }
        ClawdIconKind::Commit => {
            c.seg((x - r * 0.75, y), (x - r * 0.32, y), sw, fg);
            c.seg((x + r * 0.32, y), (x + r * 0.75, y), sw, fg);
            c.stroke(x - r * 0.34, y - r * 0.34, r * 0.68, r * 0.68, r * 0.34, sw, hi);
        }
        ClawdIconKind::Diff => {
            c.seg((x - r * 0.38, y - r * 0.34), (x + r * 0.38, y - r * 0.34), sw, Color32::from_rgb(74, 222, 128));
            c.seg((x, y - r * 0.68), (x, y), sw, Color32::from_rgb(74, 222, 128));
            c.seg((x - r * 0.38, y + r * 0.44), (x + r * 0.38, y + r * 0.44), sw, Color32::from_rgb(248, 113, 113));
        }
        ClawdIconKind::Debug => {
            c.circle(x, y + r * 0.08, r * 0.42, fg);
            c.circle(x, y - r * 0.42, r * 0.24, hi);
            for dy in [-0.15_f32, 0.18, 0.45] {
                c.seg((x - r * 0.72, y + dy * r), (x - r * 0.35, y + dy * r), sw * 0.8, fg);
                c.seg((x + r * 0.35, y + dy * r), (x + r * 0.72, y + dy * r), sw * 0.8, fg);
            }
        }
        ClawdIconKind::Test => {
            c.poly(&[(x - r * 0.58, y + r * 0.68), (x + r * 0.58, y + r * 0.68), (x + r * 0.22, y - r * 0.15), (x - r * 0.22, y - r * 0.15)], fg);
            c.seg((x - r * 0.24, y - r * 0.65), (x + r * 0.24, y - r * 0.65), sw, hi);
            c.seg((x, y - r * 0.65), (x, y - r * 0.15), sw, hi);
        }
        ClawdIconKind::Build | ClawdIconKind::Config | ClawdIconKind::CiCd => {
            let spin = if kind == ClawdIconKind::CiCd { anim_t * 3.5 } else { anim_t * 1.8 };
            c.stroke(x - r * 0.42, y - r * 0.42, r * 0.84, r * 0.84, r * 0.42, sw, fg);
            for k in 0..4 {
                let a = spin + k as f32 * (TAU / 4.0);
                c.circle(x + a.cos() * r * 0.62, y + a.sin() * r * 0.62, r * 0.18, hi);
            }
        }
        ClawdIconKind::Deploy | ClawdIconKind::Travel => {
            c.poly(&[(x, y - r * 0.78), (x + r * 0.42, y + r * 0.35), (x - r * 0.42, y + r * 0.35)], fg);
            c.circle(x, y - r * 0.12, r * 0.18, hi);
            c.seg((x, y + r * 0.42), (x, y + r * 0.78), sw, Color32::from_rgb(251, 191, 36));
        }
        ClawdIconKind::Install => {
            c.seg((x, y - r * 0.68), (x, y + r * 0.28), sw, hi);
            c.seg((x - r * 0.36, y - r * 0.04), (x, y + r * 0.32), sw, hi);
            c.seg((x + r * 0.36, y - r * 0.04), (x, y + r * 0.32), sw, hi);
            c.seg((x - r * 0.62, y + r * 0.64), (x + r * 0.62, y + r * 0.64), sw, fg);
        }
        ClawdIconKind::Lint | ClawdIconKind::Success => {
            c.seg((x - r * 0.56, y + r * 0.02), (x - r * 0.12, y + r * 0.48), sw * 1.15, fg);
            c.seg((x - r * 0.12, y + r * 0.48), (x + r * 0.62, y - r * 0.46), sw * 1.15, hi);
        }
        ClawdIconKind::Docker => {
            c.fill(x - r * 0.65, y + r * 0.08, r * 1.3, r * 0.55, r * 0.25, fg);
            c.fill(x - r * 0.45, y - r * 0.42, r * 0.36, r * 0.36, 0.3, hi);
            c.fill(x + r * 0.05, y - r * 0.42, r * 0.36, r * 0.36, 0.3, fg);
        }
        ClawdIconKind::Database => {
            c.fill(x - r * 0.58, y - r * 0.58, r * 1.16, r * 0.38, r * 0.18, hi);
            c.fill(x - r * 0.58, y - r * 0.12, r * 1.16, r * 0.34, r * 0.14, fg);
            c.fill(x - r * 0.58, y + r * 0.3, r * 1.16, r * 0.34, r * 0.14, fg);
        }
        ClawdIconKind::EnvVars => {
            c.seg((x - r * 0.55, y - r * 0.22), (x + r * 0.55, y - r * 0.22), sw, fg);
            c.seg((x - r * 0.55, y + r * 0.22), (x + r * 0.55, y + r * 0.22), sw, hi);
            c.seg((x - r * 0.22, y - r * 0.58), (x - r * 0.22, y + r * 0.58), sw * 0.85, fg);
        }
        // --- States (12) ---
        ClawdIconKind::Agent => {
            c.fill(x - r * 0.58, y - r * 0.46, r * 1.16, r * 0.92, r * 0.28, fg);
            c.circle(x - r * 0.24, y, r * 0.16, Color32::from_rgb(20, 24, 34));
            c.circle(x + r * 0.24, y, r * 0.16, Color32::from_rgb(20, 24, 34));
        }
        ClawdIconKind::Explore => {
            c.stroke(x - r * 0.68, y - r * 0.68, r * 1.36, r * 1.36, r * 0.68, sw, fg);
            c.poly(&[(x + r * 0.42, y - r * 0.42), (x + r * 0.12, y + r * 0.12), (x - r * 0.42, y + r * 0.42), (x - r * 0.12, y - r * 0.12)], hi);
        }
        ClawdIconKind::Think => {
            c.circle(x - r * 0.45, y + r * 0.05, r * 0.18, fg);
            c.circle(x, y - r * 0.05, r * 0.22, hi);
            c.circle(x + r * 0.45, y + r * 0.05, r * 0.18, fg);
        }
        ClawdIconKind::Answer | ClawdIconKind::Wave => {
            c.fill(x - r * 0.66, y - r * 0.52, r * 1.32, r * 0.88, r * 0.36, fg);
            c.poly(&[(x - r * 0.28, y + r * 0.32), (x + r * 0.08, y + r * 0.32), (x - r * 0.36, y + r * 0.72)], fg);
            c.circle(x - r * 0.24, y - r * 0.08, r * 0.12, hi);
            c.circle(x + r * 0.24, y - r * 0.08, r * 0.12, hi);
        }
        ClawdIconKind::Ask => {
            c.seg((x, y - r * 0.62), (x, y + r * 0.14), sw * 1.2, fg);
            c.circle(x, y + r * 0.52, r * 0.18, hi);
        }
        ClawdIconKind::Confused => {
            c.path(&[(x - r * 0.28, y - r * 0.42), (x + r * 0.02, y - r * 0.62), (x + r * 0.34, y - r * 0.34), (x, y + r * 0.06)], sw, fg);
            c.circle(x, y + r * 0.5, r * 0.18, hi);
        }
        ClawdIconKind::Wait => {
            c.poly(&[(x - r * 0.5, y - r * 0.64), (x + r * 0.5, y - r * 0.64), (x, y)], fg);
            c.poly(&[(x - r * 0.5, y + r * 0.64), (x + r * 0.5, y + r * 0.64), (x, y)], hi);
        }
        ClawdIconKind::Error => {
            c.seg((x - r * 0.52, y - r * 0.52), (x + r * 0.52, y + r * 0.52), sw * 1.15, fg);
            c.seg((x + r * 0.52, y - r * 0.52), (x - r * 0.52, y + r * 0.52), sw * 1.15, fg);
        }
        ClawdIconKind::Eureka => {
            c.circle(x, y - r * 0.18, r * 0.44, Color32::from_rgb(253, 224, 71));
            c.fill(x - r * 0.24, y + r * 0.3, r * 0.48, r * 0.32, 0.5, hi);
        }
        ClawdIconKind::Focus => {
            c.stroke(x - r * 0.68, y - r * 0.68, r * 1.36, r * 1.36, r * 0.68, sw, fg);
            c.circle(x, y, r * 0.26, hi);
        }
        // --- Life (22) ---
        ClawdIconKind::Coffee | ClawdIconKind::Drink => {
            c.fill(x - r * 0.52, y - r * 0.18, r * 0.96, r * 0.82, 0.9, fg);
            c.seg((x - r * 0.18, y - r * 0.34), (x - r * 0.18, y - r * 0.68), sw * 0.8, hi);
            c.seg((x + r * 0.18, y - r * 0.34), (x + r * 0.18, y - r * 0.64), sw * 0.8, hi);
        }
        ClawdIconKind::Sleep | ClawdIconKind::Rest => {
            c.circle(x - r * 0.08, y, r * 0.58, fg);
            c.circle(x + r * 0.24, y - r * 0.18, r * 0.48, Color32::from_rgb(22, 36, 58));
        }
        ClawdIconKind::Music | ClawdIconKind::Dance => {
            c.circle(x - r * 0.36, y + r * 0.42, r * 0.26, fg);
            c.circle(x + r * 0.32, y + r * 0.28, r * 0.26, hi);
            c.seg((x - r * 0.14, y + r * 0.36), (x - r * 0.14, y - r * 0.52), sw, fg);
            c.seg((x + r * 0.52, y + r * 0.22), (x + r * 0.52, y - r * 0.62), sw, hi);
            c.seg((x - r * 0.14, y - r * 0.52), (x + r * 0.52, y - r * 0.62), sw, fg);
        }
        ClawdIconKind::Love => {
            c.circle(x - r * 0.28, y - r * 0.18, r * 0.34, fg);
            c.circle(x + r * 0.28, y - r * 0.18, r * 0.34, fg);
            c.poly(&[(x - r * 0.6, y - r * 0.08), (x + r * 0.6, y - r * 0.08), (x, y + r * 0.66)], fg);
        }
        ClawdIconKind::Rain => {
            c.circle(x - r * 0.28, y - r * 0.26, r * 0.34, hi);
            c.circle(x + r * 0.26, y - r * 0.26, r * 0.34, hi);
            c.seg((x - r * 0.26, y + r * 0.22), (x - r * 0.38, y + r * 0.64), sw, fg);
            c.seg((x + r * 0.22, y + r * 0.22), (x + r * 0.1, y + r * 0.64), sw, fg);
        }
        ClawdIconKind::Game => {
            c.fill(x - r * 0.72, y - r * 0.36, r * 1.44, r * 0.76, r * 0.32, fg);
            c.circle(x - r * 0.32, y, r * 0.14, hi);
            c.circle(x + r * 0.32, y - r * 0.08, r * 0.12, hi);
            c.circle(x + r * 0.32, y + r * 0.14, r * 0.12, Color32::from_rgb(248, 113, 113));
        }
        ClawdIconKind::Birthday => {
            c.fill(x - r * 0.58, y - r * 0.08, r * 1.16, r * 0.72, 0.8, fg);
            c.seg((x, y - r * 0.1), (x, y - r * 0.52), sw, hi);
            c.circle(x, y - r * 0.64, r * 0.18, Color32::from_rgb(253, 224, 71));
        }
        ClawdIconKind::Happy | ClawdIconKind::Meditate => {
            c.stroke(x - r * 0.64, y - r * 0.64, r * 1.28, r * 1.28, r * 0.64, sw, fg);
            c.circle(x - r * 0.22, y - r * 0.16, r * 0.12, hi);
            c.circle(x + r * 0.22, y - r * 0.16, r * 0.12, hi);
            c.path(&[(x - r * 0.28, y + r * 0.14), (x, y + r * 0.34), (x + r * 0.28, y + r * 0.14)], sw * 0.85, hi);
        }
        ClawdIconKind::Sad => {
            c.stroke(x - r * 0.64, y - r * 0.64, r * 1.28, r * 1.28, r * 0.64, sw, fg);
            c.path(&[(x - r * 0.28, y + r * 0.34), (x, y + r * 0.14), (x + r * 0.28, y + r * 0.34)], sw * 0.85, hi);
        }
        ClawdIconKind::Workout => {
            c.seg((x - r * 0.56, y), (x + r * 0.56, y), sw, hi);
            c.fill(x - r * 0.74, y - r * 0.42, r * 0.28, r * 0.84, 0.5, fg);
            c.fill(x + r * 0.46, y - r * 0.42, r * 0.28, r * 0.84, 0.5, fg);
        }
        ClawdIconKind::Photo => {
            c.fill(x - r * 0.68, y - r * 0.42, r * 1.36, r * 0.92, 0.9, fg);
            c.circle(x, y + r * 0.04, r * 0.28, hi);
        }
        ClawdIconKind::Pet => {
            c.circle(x, y + r * 0.24, r * 0.34, fg);
            c.circle(x - r * 0.4, y - r * 0.22, r * 0.18, hi);
            c.circle(x, y - r * 0.38, r * 0.18, hi);
            c.circle(x + r * 0.4, y - r * 0.22, r * 0.18, hi);
        }
        ClawdIconKind::Eat | ClawdIconKind::Cook | ClawdIconKind::Run => {
            c.fill(x - r * 0.62, y, r * 1.24, r * 0.58, r * 0.28, fg);
            c.seg((x - r * 0.38, y - r * 0.32), (x + r * 0.38, y - r * 0.32), sw, hi);
        }
    }
}
