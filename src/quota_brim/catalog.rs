//! BrimDeck 40 个 AI 额度来源目录与 URL/站点校验工具。

use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use ring::digest;

/// 额度来源分组（与 BrimDeck `ProviderCatalog` 一致）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceGroup {
    /// 25 个自动读取 / 桌面端 / 浏览器登录来源。
    Automatic,
    /// 15 个手动填写密钥 / 中转站 / 自定义脚本来源。
    Manual,
}

impl SourceGroup {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "自动检测与桌面工具",
            Self::Manual => "手动密钥 / 中转站 / 自定义",
        }
    }
}

/// BrimDeck 全量 40 个额度来源（不含仅统计会话的 Pi / Hermes）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BrimSource {
    // --- 25 Automatic / Local + Browser Sign-in sources ---
    Claude,
    Codex,
    Antigravity,
    Cursor,
    ZCode,
    Dsh,
    GrokBot,
    Kimi,
    OpenCode,
    CodeAgent,
    CommandCode,
    WorkBuddy,
    WorkBuddyAi,
    MiMo,
    MiMoLinked,
    Qoder,
    QoderCn,
    Qianwen,
    QwenCloud,
    QwenWorkCn,
    QwenWork,
    Trae,
    TraeCn,
    Doubao,
    Dola,
    // --- 15 Manual / API / AK-SK / Script / Custom sources ---
    GlmChina,
    GlmGlobal,
    NewApi,
    Sub2Api,
    DeepSeek,
    OpenRouter,
    KimiApi,
    KimiPlatform,
    OpenCodeGo,
    CommandCodeApi,
    MiMoApi,
    MiMoTokenPlan,
    VolcengineArk,
    BytePlusArk,
    Custom,
}

pub const AUTOMATIC_SOURCES: [BrimSource; 25] = [
    BrimSource::Claude,
    BrimSource::Codex,
    BrimSource::Antigravity,
    BrimSource::Cursor,
    BrimSource::GrokBot,
    BrimSource::ZCode,
    BrimSource::Dsh,
    BrimSource::Kimi,
    BrimSource::OpenCode,
    BrimSource::CodeAgent,
    BrimSource::CommandCode,
    BrimSource::WorkBuddy,
    BrimSource::WorkBuddyAi,
    BrimSource::MiMo,
    BrimSource::MiMoLinked,
    BrimSource::Qoder,
    BrimSource::QoderCn,
    BrimSource::QwenWorkCn,
    BrimSource::QwenWork,
    BrimSource::Trae,
    BrimSource::TraeCn,
    BrimSource::Qianwen,
    BrimSource::QwenCloud,
    BrimSource::Doubao,
    BrimSource::Dola,
];

pub const MANUAL_SOURCES: [BrimSource; 15] = [
    BrimSource::GlmChina,
    BrimSource::GlmGlobal,
    BrimSource::MiMoApi,
    BrimSource::MiMoTokenPlan,
    BrimSource::DeepSeek,
    BrimSource::KimiApi,
    BrimSource::KimiPlatform,
    BrimSource::OpenCodeGo,
    BrimSource::CommandCodeApi,
    BrimSource::OpenRouter,
    BrimSource::NewApi,
    BrimSource::Sub2Api,
    BrimSource::VolcengineArk,
    BrimSource::BytePlusArk,
    BrimSource::Custom,
];

pub const ALL_SOURCES: [BrimSource; 40] = [
    BrimSource::Claude,
    BrimSource::Codex,
    BrimSource::Antigravity,
    BrimSource::Cursor,
    BrimSource::GrokBot,
    BrimSource::ZCode,
    BrimSource::Dsh,
    BrimSource::Kimi,
    BrimSource::OpenCode,
    BrimSource::CodeAgent,
    BrimSource::CommandCode,
    BrimSource::WorkBuddy,
    BrimSource::WorkBuddyAi,
    BrimSource::MiMo,
    BrimSource::MiMoLinked,
    BrimSource::Qoder,
    BrimSource::QoderCn,
    BrimSource::QwenWorkCn,
    BrimSource::QwenWork,
    BrimSource::Trae,
    BrimSource::TraeCn,
    BrimSource::Qianwen,
    BrimSource::QwenCloud,
    BrimSource::Doubao,
    BrimSource::Dola,
    BrimSource::GlmChina,
    BrimSource::GlmGlobal,
    BrimSource::MiMoApi,
    BrimSource::MiMoTokenPlan,
    BrimSource::DeepSeek,
    BrimSource::KimiApi,
    BrimSource::KimiPlatform,
    BrimSource::OpenCodeGo,
    BrimSource::CommandCodeApi,
    BrimSource::OpenRouter,
    BrimSource::NewApi,
    BrimSource::Sub2Api,
    BrimSource::VolcengineArk,
    BrimSource::BytePlusArk,
    BrimSource::Custom,
];

pub const BUILTIN_SOURCES: [BrimSource; 4] = [
    BrimSource::Claude,
    BrimSource::Codex,
    BrimSource::Antigravity,
    BrimSource::Cursor,
];

const FRONTEND_PAGES: [&str; 6] = ["console", "dashboard", "panel", "login", "pricing", "keys"];

impl BrimSource {
    pub const fn all() -> &'static [BrimSource; 40] {
        &ALL_SOURCES
    }

    pub const fn automatic_all() -> &'static [BrimSource; 25] {
        &AUTOMATIC_SOURCES
    }

    pub const fn manual_all() -> &'static [BrimSource; 15] {
        &MANUAL_SOURCES
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
            Self::ZCode => "zcode",
            Self::Dsh => "dsh",
            Self::GrokBot => "grokbot",
            Self::Kimi => "kimi",
            Self::OpenCode => "opencode",
            Self::CodeAgent => "codeagent",
            Self::CommandCode => "commandcode",
            Self::WorkBuddy => "workbuddy",
            Self::WorkBuddyAi => "workbuddyai",
            Self::MiMo => "mimo",
            Self::MiMoLinked => "mimo-linked",
            Self::Qoder => "qoder",
            Self::QoderCn => "qoder-cn",
            Self::Qianwen => "qianwen",
            Self::QwenCloud => "qwencloud",
            Self::QwenWorkCn => "qwenwork-cn",
            Self::QwenWork => "qwenwork",
            Self::Trae => "trae",
            Self::TraeCn => "trae-cn",
            Self::Doubao => "doubao",
            Self::Dola => "dola",
            Self::GlmChina => "glm-cn",
            Self::GlmGlobal => "glm-global",
            Self::NewApi => "newapi",
            Self::Sub2Api => "sub2api",
            Self::DeepSeek => "deepseek",
            Self::OpenRouter => "openrouter",
            Self::KimiApi => "kimi-api",
            Self::KimiPlatform => "kimi-platform",
            Self::OpenCodeGo => "opencode-go",
            Self::CommandCodeApi => "commandcode-api",
            Self::MiMoApi => "mimo-api",
            Self::MiMoTokenPlan => "mimo-token-plan",
            Self::VolcengineArk => "volcengine-ark",
            Self::BytePlusArk => "byteplus-ark",
            Self::Custom => "custom",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Ok(num) = trimmed.parse::<i32>() {
            return Self::from_brim_id(num);
        }
        let lower = trimmed.to_ascii_lowercase();
        for &src in &ALL_SOURCES {
            if src.key() == lower {
                return Some(src);
            }
        }
        match lower.as_str() {
            "glm" | "glmchina" | "zhipu" => Some(Self::GlmChina),
            "glmglobal" | "zai" => Some(Self::GlmGlobal),
            "new-api" | "oneapi" | "relay" => Some(Self::NewApi),
            "sub2-api" => Some(Self::Sub2Api),
            "kimiapi" => Some(Self::KimiApi),
            "kimiplatform" => Some(Self::KimiPlatform),
            "opencodego" => Some(Self::OpenCodeGo),
            "commandcodeapi" => Some(Self::CommandCodeApi),
            "mimoapi" => Some(Self::MiMoApi),
            "mimolinked" => Some(Self::MiMoLinked),
            "mimotokenplan" => Some(Self::MiMoTokenPlan),
            "qodercn" => Some(Self::QoderCn),
            "qwenworkcn" => Some(Self::QwenWorkCn),
            "traecn" => Some(Self::TraeCn),
            "volcengineark" | "volcengine" => Some(Self::VolcengineArk),
            "byteplusark" | "byteplus" => Some(Self::BytePlusArk),
            _ => None,
        }
    }

    /// 兼容 BrimDeck `ProviderId` 枚举数字（含 8/9 已合并回 Claude）。
    pub const fn from_brim_id(id: i32) -> Option<Self> {
        match id {
            0 | 8 | 9 => Some(Self::Claude),
            1 => Some(Self::Codex),
            2 => Some(Self::Antigravity),
            3 => Some(Self::Cursor),
            4 => Some(Self::GlmChina),
            5 => Some(Self::NewApi),
            6 => Some(Self::Sub2Api),
            7 => Some(Self::Custom),
            10 => Some(Self::ZCode),
            11 => Some(Self::GlmGlobal),
            12 => Some(Self::Dsh),
            13 => Some(Self::DeepSeek),
            14 => Some(Self::GrokBot),
            15 => Some(Self::Kimi),
            16 => Some(Self::KimiApi),
            17 => Some(Self::OpenCode),
            18 => Some(Self::OpenCodeGo),
            19 => Some(Self::OpenRouter),
            21 => Some(Self::CodeAgent),
            22 => Some(Self::CommandCode),
            23 => Some(Self::CommandCodeApi),
            24 => Some(Self::WorkBuddy),
            25 => Some(Self::WorkBuddyAi),
            26 => Some(Self::MiMo),
            27 => Some(Self::MiMoApi),
            28 => Some(Self::MiMoTokenPlan),
            29 => Some(Self::MiMoLinked),
            30 => Some(Self::KimiPlatform),
            31 => Some(Self::Qoder),
            32 => Some(Self::QoderCn),
            33 => Some(Self::Qianwen),
            34 => Some(Self::QwenCloud),
            35 => Some(Self::QwenWorkCn),
            36 => Some(Self::QwenWork),
            37 => Some(Self::Trae),
            38 => Some(Self::TraeCn),
            39 => Some(Self::Doubao),
            40 => Some(Self::Dola),
            41 => Some(Self::VolcengineArk),
            42 => Some(Self::BytePlusArk),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
            Self::ZCode => "ZCode",
            Self::Dsh => "DeepSeek Harness",
            Self::GrokBot => "Grok Bot",
            Self::Kimi => "Kimi Code",
            Self::OpenCode => "OpenCode",
            Self::CodeAgent => "CodeAgent",
            Self::CommandCode => "Command Code",
            Self::WorkBuddy => "WorkBuddy",
            Self::WorkBuddyAi => "WorkBuddy AI",
            Self::MiMo => "Xiaomi MiMo 桌面订阅",
            Self::MiMoLinked => "Xiaomi MiMo",
            Self::Qoder => "Qoder",
            Self::QoderCn => "Qoder CN",
            Self::Qianwen => "千问",
            Self::QwenCloud => "QwenCloud",
            Self::QwenWorkCn => "千问办公",
            Self::QwenWork => "QwenWork",
            Self::Trae => "TRAE",
            Self::TraeCn => "TRAE CN",
            Self::Doubao => "豆包",
            Self::Dola => "Dola",
            Self::GlmChina => "智谱 GLM",
            Self::GlmGlobal => "Z.ai GLM",
            Self::NewApi => "New API",
            Self::Sub2Api => "Sub2API",
            Self::DeepSeek => "DeepSeek",
            Self::OpenRouter => "OpenRouter",
            Self::KimiApi => "Kimi Code API",
            Self::KimiPlatform => "Kimi 开放平台",
            Self::OpenCodeGo => "OpenCode Go",
            Self::CommandCodeApi => "Command Code API",
            Self::MiMoApi => "Xiaomi MiMo API",
            Self::MiMoTokenPlan => "Xiaomi MiMo Token Plan",
            Self::VolcengineArk => "火山方舟",
            Self::BytePlusArk => "BytePlus ModelArk",
            Self::Custom => "自定义",
        }
    }

    pub const fn group(self) -> SourceGroup {
        if self.is_automatic() {
            SourceGroup::Automatic
        } else {
            SourceGroup::Manual
        }
    }

    pub const fn is_automatic(self) -> bool {
        matches!(
            self,
            Self::Claude
                | Self::Codex
                | Self::Antigravity
                | Self::Cursor
                | Self::GrokBot
                | Self::ZCode
                | Self::Dsh
                | Self::Kimi
                | Self::OpenCode
                | Self::CodeAgent
                | Self::CommandCode
                | Self::WorkBuddy
                | Self::WorkBuddyAi
                | Self::MiMo
                | Self::MiMoLinked
                | Self::Qoder
                | Self::QoderCn
                | Self::QwenWorkCn
                | Self::QwenWork
                | Self::Trae
                | Self::TraeCn
                | Self::Qianwen
                | Self::QwenCloud
                | Self::Doubao
                | Self::Dola
        )
    }

    pub const fn uses_embedded_script(self) -> bool {
        matches!(
            self,
            Self::GlmChina
                | Self::GlmGlobal
                | Self::NewApi
                | Self::Sub2Api
                | Self::DeepSeek
                | Self::OpenRouter
                | Self::Custom
        )
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Claude => "读取 Claude Code 与 Claude 桌面版登录账户的多组织 5h/每周用量；可切换仅读本机记录",
            Self::Codex => "读取 Codex CLI / 桌面版 ~/.codex/auth.json 的 5 小时与每周额度",
            Self::Antigravity => "优先读取运行中的 Antigravity 桌面版/IDE，关闭后保留上次读数，可选开启通过 CLI 读取",
            Self::Cursor => "读取 Cursor 本地凭据并查询包含其它设备在内的账户用量与预算",
            Self::ZCode => "读取 ZCode 桌面应用的编码套餐额度与本机请求记录",
            Self::Dsh => "DeepSeek Harness 桌面版或本地 Web 版登录的 DeepSeek 账户余额或其中保存的 API 密钥",
            Self::GrokBot => "读取 Grok Bot 桌面版登录账户的每周额度，可切换仅读本机记录",
            Self::Kimi => "Kimi Code CLI/桌面版/VS Code 扩展登录账户的会员套餐额度",
            Self::OpenCode => "OpenCode 登录 OpenCode Console 工作区的 OpenCode Go 额度",
            Self::CodeAgent => "CodeAgent 登录账户的共享积分与闲/忙时日额度；过期时可由 CLI 续期",
            Self::CommandCode => "Command Code 登录账户的 5 小时、每周、每月额度与额外积分",
            Self::WorkBuddy => "WorkBuddy 国内版账户积分，需在设置中通过浏览器登录或导入官网会话",
            Self::WorkBuddyAi => "WorkBuddy 国际版 (WorkBuddy AI) 账户积分，需在设置中登录国际版官网",
            Self::MiMo => "Xiaomi MiMo 桌面版会员的每周额度，需在设置中登录小米账号（不含 Token Plan）",
            Self::MiMoLinked => "自动读取 Xiaomi MiMo 桌面版与 MiMo Code CLI 已关联的 API 密钥或 Token Plan",
            Self::Qoder => "Qoder 登录账户的积分额度，依次读取桌面版、CLI 与 IDE 的登录凭据",
            Self::QoderCn => "Qoder CN 登录账户的积分额度，依次读取桌面版、CLI 与 IDE 的登录凭据",
            Self::Qianwen => "千问平台账户的 Token Plan、余额与本月扣费，需在设置中登录",
            Self::QwenCloud => "QwenCloud 国际版账户的 Token Plan 与本月扣费，需在设置中登录",
            Self::QwenWorkCn => "千问办公 (QwenWork CN) 桌面版账户的剩余积分",
            Self::QwenWork => "QwenWork 国际版桌面版账户的剩余积分",
            Self::Trae => "TRAE 国际版账户的美元套餐额度与按量消费",
            Self::TraeCn => "TRAE CN 国内版账户的积分额度",
            Self::Doubao => "豆包与豆包工作账户的订阅额度与额度包，需在设置中登录",
            Self::Dola => "Dola 国际版账户的订阅额度与额度包，需在设置中登录",
            Self::GlmChina => "智谱 BigModel 开放平台编码套餐额度（使用官方 API 密钥）",
            Self::GlmGlobal => "Z.ai 全球版编码套餐额度（使用官方 API 密钥）",
            Self::NewApi => "基于 New API / One API 兼容站点，使用访问令牌读取密钥余额、今日扣费与账户余额",
            Self::Sub2Api => "基于 Sub2API 站点，读取窗口限额、订阅限额或账户余额",
            Self::DeepSeek => "DeepSeek 官方开放平台按量计费账户余额（人民币 / 美元）",
            Self::OpenRouter => "OpenRouter API 密钥所属账户余额、密钥限额与今日/本月扣费",
            Self::KimiApi => "用 Kimi Code 控制台密钥 (sk-kimi-…) 读取会员套餐额度",
            Self::KimiPlatform => "Kimi 开放平台按量计费的账户余额，与会员额度分开计算",
            Self::OpenCodeGo => "用 OpenCode Console API 密钥读取所属工作区的 OpenCode Go 额度",
            Self::CommandCodeApi => "用 Command Code Studio API 密钥读取所属账户的套餐额度",
            Self::MiMoApi => "按量计费 API 密钥所属的小米 MiMo 开放平台账户余额与本月扣费",
            Self::MiMoTokenPlan => "Xiaomi MiMo Token Plan 密钥 (tp-…) 的会员套餐额度",
            Self::VolcengineArk => "火山方舟账户的 Coding Plan、Agent Plan 与余额，支持 AK/SK 或 OAuth 登录",
            Self::BytePlusArk => "BytePlus ModelArk 账户的 Coding Plan、Agent Plan 与余额，支持 AK/SK 或 OAuth 登录",
            Self::Custom => "编写 fetchUsage(ctx) JavaScript 脚本对接任意自定义 HTTPS/本机接口",
        }
    }

    pub const fn brand_color(self) -> Color32 {
        match self {
            Self::Claude => Color32::from_rgb(217, 119, 87),
            Self::Codex => Color32::from_rgb(16, 163, 127),
            Self::Antigravity => Color32::from_rgb(76, 141, 246),
            Self::Cursor => Color32::from_rgb(56, 189, 248),
            Self::ZCode => Color32::from_rgb(59, 130, 246),
            Self::Dsh | Self::DeepSeek => Color32::from_rgb(77, 107, 254),
            Self::GrokBot => Color32::from_rgb(228, 228, 231),
            Self::Kimi | Self::KimiApi | Self::KimiPlatform => Color32::from_rgb(14, 165, 233),
            Self::OpenCode | Self::OpenCodeGo => Color32::from_rgb(244, 114, 182),
            Self::CodeAgent => Color32::from_rgb(34, 197, 94),
            Self::CommandCode | Self::CommandCodeApi => Color32::from_rgb(168, 85, 247),
            Self::WorkBuddy | Self::WorkBuddyAi => Color32::from_rgb(16, 185, 129),
            Self::MiMo | Self::MiMoLinked | Self::MiMoApi | Self::MiMoTokenPlan => {
                Color32::from_rgb(255, 105, 0)
            }
            Self::Qoder | Self::QoderCn => Color32::from_rgb(124, 58, 237),
            Self::Qianwen | Self::QwenCloud | Self::QwenWorkCn | Self::QwenWork => {
                Color32::from_rgb(99, 102, 241)
            }
            Self::Trae | Self::TraeCn => Color32::from_rgb(16, 214, 130),
            Self::Doubao | Self::Dola => Color32::from_rgb(0, 196, 204),
            Self::GlmChina | Self::GlmGlobal => Color32::from_rgb(59, 130, 246),
            Self::NewApi => Color32::from_rgb(139, 92, 246),
            Self::Sub2Api => Color32::from_rgb(245, 158, 11),
            Self::OpenRouter => Color32::from_rgb(100, 103, 242),
            Self::VolcengineArk | Self::BytePlusArk => Color32::from_rgb(37, 99, 235),
            Self::Custom => Color32::from_rgb(148, 163, 184),
        }
    }

    pub const fn short_badge(self) -> &'static str {
        match self {
            Self::Claude => "CL",
            Self::Codex => "CX",
            Self::Antigravity => "AG",
            Self::Cursor => "CU",
            Self::ZCode => "ZC",
            Self::Dsh => "DH",
            Self::GrokBot => "GK",
            Self::Kimi | Self::KimiApi => "KM",
            Self::KimiPlatform => "KP",
            Self::OpenCode | Self::OpenCodeGo => "OC",
            Self::CodeAgent => "CA",
            Self::CommandCode | Self::CommandCodeApi => "CC",
            Self::WorkBuddy | Self::WorkBuddyAi => "WB",
            Self::MiMo | Self::MiMoLinked | Self::MiMoApi | Self::MiMoTokenPlan => "MM",
            Self::Qoder | Self::QoderCn => "QD",
            Self::Qianwen | Self::QwenCloud => "QW",
            Self::QwenWorkCn | Self::QwenWork => "QB",
            Self::Trae | Self::TraeCn => "TR",
            Self::Doubao => "DB",
            Self::Dola => "DL",
            Self::GlmChina | Self::GlmGlobal => "GL",
            Self::NewApi => "NA",
            Self::Sub2Api => "S2",
            Self::DeepSeek => "DS",
            Self::OpenRouter => "OR",
            Self::VolcengineArk => "VA",
            Self::BytePlusArk => "BP",
            Self::Custom => "JS",
        }
    }

    pub const fn needs_site(self) -> bool {
        matches!(self, Self::NewApi | Self::Sub2Api | Self::Custom)
    }

    pub const fn default_site(self) -> &'static str {
        match self {
            Self::NewApi | Self::Sub2Api => "https://",
            Self::Custom => "",
            _ => "",
        }
    }

    pub const fn needs_api_key(self) -> bool {
        matches!(
            self,
            Self::GlmChina
                | Self::GlmGlobal
                | Self::NewApi
                | Self::Sub2Api
                | Self::DeepSeek
                | Self::OpenRouter
                | Self::KimiApi
                | Self::KimiPlatform
                | Self::OpenCodeGo
                | Self::CommandCodeApi
                | Self::MiMoApi
                | Self::MiMoTokenPlan
                | Self::Custom
        )
    }

    pub const fn needs_ak_sk(self) -> bool {
        matches!(self, Self::VolcengineArk | Self::BytePlusArk)
    }

    pub const fn needs_browser_signin(self) -> bool {
        matches!(
            self,
            Self::WorkBuddy
                | Self::WorkBuddyAi
                | Self::MiMo
                | Self::Qianwen
                | Self::QwenCloud
                | Self::Doubao
                | Self::Dola
                | Self::VolcengineArk
                | Self::BytePlusArk
        )
    }

    pub const fn has_online_switch(self) -> bool {
        matches!(self, Self::Claude | Self::GrokBot)
    }

    pub const fn has_account_balance(self) -> bool {
        matches!(
            self,
            Self::Dsh
                | Self::DeepSeek
                | Self::KimiPlatform
                | Self::MiMoApi
                | Self::MiMoLinked
                | Self::Qianwen
                | Self::VolcengineArk
                | Self::BytePlusArk
                | Self::OpenRouter
                | Self::NewApi
                | Self::Sub2Api
        )
    }

    /// 归一化中转站/自定义站点地址（去掉 `/console` 等前端页后缀和末尾 `/v1`）。
    pub fn normalize_site(site: &str, remove_v1: bool) -> String {
        let mut s = site.trim().trim_end_matches('/').to_string();
        if remove_v1 {
            if let Ok(parsed) = url::Url::parse(&s) {
                if matches!(parsed.scheme(), "http" | "https") {
                    let segs: Vec<&str> = parsed
                        .path_segments()
                        .map(|it| it.filter(|seg| !seg.is_empty()).collect())
                        .unwrap_or_default();
                    if let Some(pos) = segs.iter().position(|seg| {
                        FRONTEND_PAGES
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case(seg))
                    }) {
                        let authority = format!(
                            "{}://{}{}",
                            parsed.scheme(),
                            parsed.host_str().unwrap_or_default(),
                            parsed
                                .port()
                                .map(|p| format!(":{p}"))
                                .unwrap_or_default()
                        );
                        let prefix: String = segs[..pos].iter().map(|p| format!("/{p}")).collect();
                        s = format!("{authority}{prefix}");
                    }
                }
            }
        }
        if remove_v1 && s.len() >= 3 && s[s.len() - 3..].eq_ignore_ascii_case("/v1") {
            s = s[..s.len() - 3].trim_end_matches('/').to_string();
        }
        s
    }

    /// 校验站点或请求 URL（默认仅允许 HTTPS 或本机 loopback HTTP；勾选 `allow_http` 后允许任意 HTTP）。
    pub fn validate_url(raw: &str, allow_http: bool) -> Result<String, String> {
        let trimmed = raw.trim();
        let Ok(uri) = url::Url::parse(trimmed) else {
            return Err(if allow_http {
                "请填写有效的 HTTP 或 HTTPS 站点地址，不要包含用户名、密码或 # 及其后的内容。".into()
            } else {
                "请填写有效的 HTTPS 站点地址，不要包含用户名、密码或 # 及其后的内容。".into()
            });
        };
        if !matches!(uri.scheme(), "https" | "http")
            || !uri.username().is_empty()
            || uri.password().is_some()
            || uri.fragment().is_some()
            || uri.host_str().is_none_or(|h| h.is_empty())
        {
            return Err(if allow_http {
                "请填写有效的 HTTP 或 HTTPS 站点地址，不要包含用户名、密码或 # 及其后的内容。".into()
            } else {
                "请填写有效的 HTTPS 站点地址，不要包含用户名、密码或 # 及其后的内容。".into()
            });
        }
        if uri.scheme() == "http" && !allow_http && !is_loopback_url(&uri) {
            return Err("须使用 HTTPS；HTTP 仅限本机地址（或在该条目勾选允许 HTTP）".into());
        }
        Ok(uri.to_string())
    }
}

pub fn is_loopback_url(uri: &url::Url) -> bool {
    match uri.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

pub fn sha256_hex(text: &str) -> String {
    let digest = digest::digest(&digest::SHA256, text.as_bytes());
    let mut out = String::with_capacity(digest.as_ref().len() * 2);
    for b in digest.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_contains_40_unique_sources_split_25_and_15() {
        assert_eq!(ALL_SOURCES.len(), 40);
        assert_eq!(AUTOMATIC_SOURCES.len(), 25);
        assert_eq!(MANUAL_SOURCES.len(), 15);
        let keys: BTreeSet<&'static str> = ALL_SOURCES.iter().map(|s| s.key()).collect();
        assert_eq!(keys.len(), 40);
        for &src in &ALL_SOURCES {
            assert_eq!(BrimSource::from_key(src.key()), Some(src));
        }
        for &src in &AUTOMATIC_SOURCES {
            assert!(src.is_automatic());
        }
        for &src in &MANUAL_SOURCES {
            assert!(!src.is_automatic());
        }
    }

    #[test]
    fn normalize_site_strips_frontend_pages_and_v1() {
        assert_eq!(
            BrimSource::normalize_site("https://api.example.com/sub/dashboard/usage/", true),
            "https://api.example.com/sub"
        );
        assert_eq!(
            BrimSource::normalize_site("https://relay.example.com/v1/", true),
            "https://relay.example.com"
        );
    }

    #[test]
    fn validate_url_enforces_https_except_loopback_or_allow_http() {
        assert!(BrimSource::validate_url("https://relay.example.com/api", false).is_ok());
        assert!(BrimSource::validate_url("http://127.0.0.1:8080/api", false).is_ok());
        assert!(BrimSource::validate_url("http://localhost:3000/api", false).is_ok());
        assert!(BrimSource::validate_url("http://relay.example.com/api", false).is_err());
        assert!(BrimSource::validate_url("http://relay.example.com/api", true).is_ok());
        assert!(BrimSource::validate_url("https://user:pass@relay.example.com", false).is_err());
        assert!(BrimSource::validate_url("https://relay.example.com#frag", false).is_err());
    }
}
