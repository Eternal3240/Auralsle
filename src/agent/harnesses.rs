//! 16 种 AI 编程工具的 Hook 安全检测、安装、卸载与手动连接文本生成
//! （1:1 移植自 BrimDeck `AgentHarnesses.cs` / `OpenCodePlugin.cs` / `CommandCodeMod.cs` / `AgentConnect.cs`）。
//!
//! 关键安全机制：
//! - JSON/TOML 无法解析时绝不覆盖（返回 `HookState::Unreadable` / 错误原因）。
//! - 修改既有配置文件前自动创建 `<file>.auraisle-backup` 备份。
//! - 原子临时文件写入替换；Windows Shell/Cmd 调用带空格路径时自动转换 `GetShortPathNameW` 8.3 短路径。

use crate::agent::protocol::{
    agent_states, approval_holds, hook_formats, question_holds, MAX_TIMEOUT_MS,
};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const WAITING_TIMEOUT_SECONDS: i64 = (MAX_TIMEOUT_MS / 1000) + 60;
pub const HOOK_NAME: &str = "auraisle";
pub const BACKUP_SUFFIX: &str = ".auraisle-backup";
pub const OPENCODE_PLUGIN_FILE: &str = "auraisle.js";
pub const OPENCODE_PLUGIN_MARKER: &str = "// AuraIsle plugin for OpenCode";
pub const COMMANDCODE_MOD_FILE: &str = "auraisle.ts";
pub const COMMANDCODE_MOD_MARKER: &str = "// AuraIsle mod for Command Code";
pub const DSH_PLUGIN_FILE: &str = "auraisle.mjs";
pub const DSH_PLUGIN_MARKER: &str = "// AuraIsle plugin for DeepSeek Harness";
pub const DSH_PATCH_FILE: &str = "cordis.patch.yml";
pub const DSH_PATCH_MARKER: &str = "# AuraIsle: loads auraisle.mjs, which shows these sessions on the AuraIsle island. Turning DeepSeek Harness off in AuraIsle removes these lines.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookFileShape {
    Nested,
    Flat,
    Events,
    Named,
    PluginFile,
    Toml,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookCommandStyle {
    Exec,
    Process,
    PowerShell,
    Cmd,
    Shell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookState {
    Missing,
    Installed,
    Outdated,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentAnswer {
    None,
    Notice,
    Both,
    Choice,
}

#[derive(Clone, Debug)]
pub struct AgentForm {
    pub app_name: Option<&'static str>,
    pub approvals: AgentAnswer,
    pub questions: AgentAnswer,
    pub questions_note: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct HookEntry {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    pub waits: bool,
    pub inline: bool,
    pub timeout: i64,
}

impl HookEntry {
    const fn new(event: &'static str, matcher: Option<&'static str>, waits: bool) -> Self {
        Self {
            event,
            matcher,
            waits,
            inline: false,
            timeout: 10,
        }
    }
    const fn with_opts(
        event: &'static str,
        matcher: Option<&'static str>,
        waits: bool,
        inline: bool,
        timeout: i64,
    ) -> Self {
        Self {
            event,
            matcher,
            waits,
            inline,
            timeout,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AgentPaths {
    pub home: PathBuf,
    pub roaming: PathBuf,
    pub local: PathBuf,
    pub path_env: String,
    pub env_overrides: Vec<(String, String)>,
}

impl AgentPaths {
    pub fn current() -> Self {
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"));
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"));
        let path_env = std::env::var("PATH").unwrap_or_default();
        Self {
            home,
            roaming,
            local,
            path_env,
            env_overrides: Vec::new(),
        }
    }

    pub fn var(&self, name: &str) -> Option<String> {
        if let Some((_, v)) = self.env_overrides.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
            return (!v.is_empty()).then(|| v.clone());
        }
        std::env::var(name).ok().filter(|s| !s.is_empty())
    }

    pub fn under(&self, env_var: Option<&str>, parts: &[&str]) -> PathBuf {
        if let Some(var) = env_var {
            if let Some(set) = self.var(var) {
                let mut p = PathBuf::from(set);
                for seg in parts.iter().skip(1) {
                    p.push(seg);
                }
                return p;
            }
        }
        let mut p = self.home.clone();
        for seg in parts {
            p.push(seg);
        }
        p
    }

    pub fn on_path(&self, exe_name: &str) -> Vec<PathBuf> {
        self.path_env
            .split(';')
            .map(|s| s.trim().trim_matches('"'))
            .filter(|s| !s.is_empty())
            .map(Path::new)
            .filter(|p| p.is_absolute())
            .map(|p| p.join(exe_name))
            .collect()
    }
}

#[derive(Clone, Copy)]
pub enum PluginTemplate {
    OpenCodeDefault,
    MiMoLegacy,
    CommandCodeMod,
    DeepSeekHarness,
}

impl PluginTemplate {
    pub fn marker(self) -> &'static str {
        match self {
            PluginTemplate::OpenCodeDefault | PluginTemplate::MiMoLegacy => OPENCODE_PLUGIN_MARKER,
            PluginTemplate::CommandCodeMod => COMMANDCODE_MOD_MARKER,
            PluginTemplate::DeepSeekHarness => DSH_PLUGIN_MARKER,
        }
    }

    pub fn ours(self, text: &str) -> bool {
        text.starts_with(self.marker())
    }

    pub fn render(self, aura_exe: &str) -> String {
        let exe_json = serde_json::to_string(aura_exe).unwrap_or_else(|_| "\"aura.exe\"".into());
        match self {
            PluginTemplate::OpenCodeDefault => {
                let args = serde_json::to_string(&["hook", "opencode"]).unwrap();
                let body = OPENCODE_TEMPLATE
                    .replace("__AURA__", &exe_json)
                    .replace("__ARGS__", &args)
                    .replace(
                        "__EXPORTS__",
                        "export default { id: \"auraisle\", setup, server: legacy }",
                    )
                    .replace("\r\n", "\n");
                format!("{OPENCODE_PLUGIN_MARKER}\n{body}")
            }
            PluginTemplate::MiMoLegacy => {
                let args = serde_json::to_string(&[
                    "hook",
                    "opencode",
                    "--name",
                    "MiMo Code",
                    "--id",
                    "mimo",
                ])
                .unwrap();
                let body = OPENCODE_TEMPLATE
                    .replace("__AURA__", &exe_json)
                    .replace("__ARGS__", &args)
                    .replace("__EXPORTS__", "export const AuraIsle = legacy")
                    .replace("\r\n", "\n");
                format!("{OPENCODE_PLUGIN_MARKER}\n{body}")
            }
            PluginTemplate::CommandCodeMod => {
                let body = COMMANDCODE_TEMPLATE
                    .replace("__AURA__", &exe_json)
                    .replace("\r\n", "\n");
                format!("{COMMANDCODE_MOD_MARKER}\n{body}")
            }
            PluginTemplate::DeepSeekHarness => {
                let body = DSH_TEMPLATE
                    .replace("__BRIM__", &exe_json)
                    .replace("\r\n", "\n");
                format!("{DSH_PLUGIN_MARKER}\n{body}")
            }
        }
    }
}

#[derive(Clone)]
pub struct AgentHarness {
    pub id: &'static str,
    pub name: &'static str,
    pub format: &'static str,
    pub components: &'static str,
    pub shape: HookFileShape,
    pub style: HookCommandStyle,
    pub hooks: &'static [HookEntry],
    pub approvals: bool,
    pub questions: bool,
    pub async_hooks: bool,
    pub versioned: bool,
    pub tells: bool,
    pub plugin: Option<PluginTemplate>,
    pub after_install: &'static [&'static str],
    pub custom_forms: Option<&'static [AgentForm]>,
}

impl AgentHarness {
    pub fn holds_approvals(&self) -> bool {
        self.approvals && approval_holds(self.format, self.id, true)
    }

    pub fn holds_questions(&self) -> bool {
        self.questions && question_holds(self.format, self.id)
    }

    fn default_answer(&self, answers: bool, holds: bool) -> AgentAnswer {
        if answers {
            if holds {
                AgentAnswer::Choice
            } else {
                AgentAnswer::Both
            }
        } else if self.tells {
            AgentAnswer::Notice
        } else {
            AgentAnswer::None
        }
    }

    pub fn rows(&self) -> Vec<AgentForm> {
        if let Some(forms) = self.custom_forms {
            return forms.to_vec();
        }
        vec![AgentForm {
            app_name: None,
            approvals: self.default_answer(self.approvals, self.holds_approvals()),
            questions: self.default_answer(self.questions, self.holds_questions()),
            questions_note: None,
        }]
    }

    pub fn settings_file(&self, p: &AgentPaths) -> PathBuf {
        match self.id {
            "claude" => p.under(Some("CLAUDE_CONFIG_DIR"), &[".claude"]).join("settings.json"),
            "codex" => p.under(Some("CODEX_HOME"), &[".codex"]).join("hooks.json"),
            "antigravity" => p.home.join(".gemini").join("config").join("hooks.json"),
            "cursor" => p.home.join(".cursor").join("hooks.json"),
            "codeagent" => p.under(Some("CODEAGENT3_CONFIG_DIR"), &[".cac"]).join("settings.json"),
            "qoder" => p.under(Some("QODER_CONFIG_DIR"), &[".qoder"]).join("settings.json"),
            "qoder-cn" => p.under(Some("QODERCN_CONFIG_DIR"), &[".qoder-cn"]).join("settings.json"),
            "workbuddy" => p.home.join(".workbuddy").join("settings.json"),
            "workbuddy-ai" => p.home.join(".workbuddy-ai").join("settings.json"),
            "opencode" => p
                .under(Some("XDG_CONFIG_HOME"), &[".config", "opencode", "plugins"])
                .join(OPENCODE_PLUGIN_FILE),
            "kimi" => p.under(Some("KIMI_CODE_HOME"), &[".kimi-code"]).join("config.toml"),
            "commandcode" => p.home.join(".commandcode").join("mods").join(COMMANDCODE_MOD_FILE),
            "mimo" => {
                let dir = if let Some(h) = p.var("MIMOCODE_HOME") {
                    PathBuf::from(h).join("config")
                } else {
                    p.under(Some("XDG_CONFIG_HOME"), &[".config", "mimocode"])
                };
                dir.join("plugins").join(OPENCODE_PLUGIN_FILE)
            }
            "trae" => p.home.join(".trae").join("hooks.json"),
            "trae-cn" => p.home.join(".trae-cn").join("hooks.json"),
            "zcode" => p.home.join(".zcode").join("cli").join("config.json"),
            "dsh" => p.under(Some("DSH_HOME"), &[".dsh"]).join(DSH_PLUGIN_FILE),
            _ => p.home.join(format!(".{}", self.id)).join("settings.json"),
        }
    }

    pub fn evidence(&self, p: &AgentPaths) -> Vec<PathBuf> {
        match self.id {
            "claude" => {
                let mut v = vec![
                    p.under(Some("CLAUDE_CONFIG_DIR"), &[".claude"]).join("settings.json"),
                    p.under(Some("CLAUDE_CONFIG_DIR"), &[".claude"]).join("projects"),
                    p.home.join(".local").join("bin").join("claude.exe"),
                ];
                v.extend(p.on_path("claude.exe"));
                v
            }
            "codex" => vec![
                p.under(Some("CODEX_HOME"), &[".codex"]).join("config.toml"),
                p.under(Some("CODEX_HOME"), &[".codex"]).join("sessions"),
            ],
            "antigravity" => vec![
                p.local.join("agy").join("bin").join("agy.exe"),
                p.local.join("Programs").join("antigravity").join("Antigravity.exe"),
                p.home.join(".gemini").join("antigravity"),
                p.home.join(".gemini").join("antigravity-ide"),
                p.home.join(".gemini").join("antigravity-cli"),
            ],
            "cursor" => {
                let mut v = vec![
                    p.local.join("Programs").join("cursor").join("Cursor.exe"),
                    p.home.join(".cursor").join("cli-config.json"),
                ];
                v.extend(p.on_path("cursor-agent.cmd"));
                v.extend(p.on_path("cursor-agent.exe"));
                v.extend(p.on_path("cursor.cmd"));
                v
            }
            "codeagent" => {
                let pf = std::env::var_os("ProgramFiles")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
                let mut v = vec![
                    p.under(Some("CODEAGENT3_CONFIG_DIR"), &[".cac"]).join("settings.json"),
                    pf.join("CodeAgentCLI"),
                ];
                v.extend(p.on_path("codeagent.exe"));
                v
            }
            "qoder" => vec![
                p.under(Some("QODER_CONFIG_DIR"), &[".qoder"]).join("bin").join("qodercli"),
                p.under(Some("QODER_CONFIG_DIR"), &[".qoder"]).join("settings.json"),
            ],
            "qoder-cn" => vec![
                p.under(Some("QODERCN_CONFIG_DIR"), &[".qoder-cn"]).join("bin"),
                p.under(Some("QODERCN_CONFIG_DIR"), &[".qoder-cn"]).join("settings.json"),
            ],
            "workbuddy" => vec![
                p.home.join(".workbuddy").join("settings.json"),
                p.home.join(".workbuddy").join("projects"),
            ],
            "workbuddy-ai" => vec![
                p.home.join(".workbuddy-ai").join("settings.json"),
                p.home.join(".workbuddy-ai").join("projects"),
            ],
            "opencode" => {
                let mut v = vec![
                    p.under(Some("XDG_CONFIG_HOME"), &[".config", "opencode"]),
                    p.home.join(".local").join("share").join("opencode").join("opencode.db"),
                ];
                v.extend(p.on_path("opencode.cmd"));
                v.extend(p.on_path("opencode.exe"));
                v
            }
            "kimi" => vec![
                p.under(Some("KIMI_CODE_HOME"), &[".kimi-code"]).join("config.toml"),
                p.under(Some("KIMI_CODE_HOME"), &[".kimi-code"]).join("sessions"),
            ],
            "commandcode" => vec![
                p.home.join(".commandcode").join("auth.json"),
                p.home.join(".commandcode").join("projects"),
            ],
            "mimo" => {
                let mut v = vec![p.home.join(".mimocode").join("bin").join("mimo.exe")];
                v.extend(p.on_path("mimo.exe"));
                v
            }
            "trae" => vec![
                p.roaming.join("Trae"),
                p.home.join(".trae").join("argv.json"),
            ],
            "trae-cn" => vec![
                p.roaming.join("Trae CN"),
                p.home.join(".trae-cn").join("argv.json"),
            ],
            "zcode" => vec![
                p.home.join(".zcode").join("cli").join("config.json"),
                p.home.join(".zcode").join("cli"),
            ],
            "dsh" => {
                let mut v = vec![
                    p.under(Some("DSH_HOME"), &[".dsh"]).join("profiles"),
                    p.under(Some("DSH_HOME"), &[".dsh"]).join("sessions"),
                ];
                v.extend(p.on_path("dsh.cmd"));
                v
            }
            _ => Vec::new(),
        }
    }

    pub fn detected(&self, p: &AgentPaths) -> bool {
        self.evidence(p).iter().any(|path| path.exists())
    }
}

static CLAUDE_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", Some("*"), false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("StopFailure", None, false),
    HookEntry::new("Notification", None, false),
    HookEntry::new("SessionEnd", None, false),
    HookEntry::new("PermissionRequest", Some("*"), true),
];

static CLAUDE_LIKE_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", Some("*"), false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("Notification", None, false),
    HookEntry::new("SessionEnd", None, false),
    HookEntry::new("PermissionRequest", Some("*"), true),
    HookEntry::new("PreToolUse", Some("AskUserQuestion"), true),
];

static CODEX_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", None, false),
    HookEntry::new("Stop", None, false),
    HookEntry::with_opts("SessionEnd", None, false, true, 3),
    HookEntry::with_opts("Interrupt", None, false, false, 3),
    HookEntry::new("PreToolUse", Some("request_user_input"), false),
    HookEntry::new("PermissionRequest", None, true),
];

static CURSOR_HOOKS: &[HookEntry] = &[
    HookEntry::new("sessionStart", None, false),
    HookEntry::new("beforeSubmitPrompt", None, false),
    HookEntry::new("postToolUse", None, false),
    HookEntry::new("stop", None, false),
    HookEntry::new("sessionEnd", None, false),
];

static ZCODE_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", None, false),
    HookEntry::new("PostToolUseFailure", None, false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("PermissionRequest", None, true),
    HookEntry::new("PreToolUse", Some("AskUserQuestion"), true),
];

static CODEBUDDY_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", Some("*"), false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("Notification", None, false),
    HookEntry::new("SessionEnd", None, false),
    HookEntry::new("PermissionRequest", Some("*"), true),
];

static KIMI_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", None, false),
    HookEntry::new("PostToolUseFailure", None, false),
    HookEntry::new("PermissionRequest", None, false),
    HookEntry::new("PermissionResult", None, false),
    HookEntry::new("PreToolUse", Some("^AskUserQuestion$"), false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("StopFailure", None, false),
    HookEntry::new("Interrupt", None, false),
    HookEntry::new("SessionEnd", None, false),
];

static TRAE_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("UserPromptSubmit", None, false),
    HookEntry::new("PostToolUse", None, false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("Notification", None, false),
];

static ANTIGRAVITY_HOOKS: &[HookEntry] = &[
    HookEntry::new("SessionStart", None, false),
    HookEntry::new("PreInvocation", None, false),
    HookEntry::new("Stop", None, false),
    HookEntry::new("PreToolUse", Some("ask_question"), false),
];

static QODER_FORMS: &[AgentForm] = &[
    AgentForm {
        app_name: Some("命令行"),
        approvals: AgentAnswer::Both,
        questions: AgentAnswer::Both,
        questions_note: None,
    },
    AgentForm {
        app_name: Some("桌面版"),
        approvals: AgentAnswer::Both,
        questions: AgentAnswer::Choice,
        questions_note: None,
    },
    AgentForm {
        app_name: Some("IDE"),
        approvals: AgentAnswer::Choice,
        questions: AgentAnswer::Notice,
        questions_note: None,
    },
];

static CODEX_FORMS: &[AgentForm] = &[AgentForm {
    app_name: None,
    approvals: AgentAnswer::Choice,
    questions: AgentAnswer::Notice,
    questions_note: Some("计划模式下提问时岛上显示提醒，需在 Codex 中回答"),
}];

static ANTIGRAVITY_FORMS: &[AgentForm] = &[AgentForm {
    app_name: None,
    approvals: AgentAnswer::None,
    questions: AgentAnswer::Notice,
    questions_note: None,
}];

static WORKBUDDY_AI_FORMS: &[AgentForm] = &[AgentForm {
    app_name: None,
    approvals: AgentAnswer::Choice,
    questions: AgentAnswer::Notice,
    questions_note: None,
}];

static OPENCODE_FORMS: &[AgentForm] = &[
    AgentForm {
        app_name: Some("1.x"),
        approvals: AgentAnswer::Both,
        questions: AgentAnswer::Both,
        questions_note: None,
    },
    AgentForm {
        app_name: Some("2.x"),
        approvals: AgentAnswer::Both,
        questions: AgentAnswer::Notice,
        questions_note: None,
    },
];

static ALL_HARNESSES: &[AgentHarness] = &[
    AgentHarness {
        id: "claude",
        name: "Claude Code",
        format: hook_formats::CLAUDE,
        components: "命令行、桌面版、IDE 扩展",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Exec,
        hooks: CLAUDE_HOOKS,
        approvals: true,
        questions: true,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: None,
    },
    AgentHarness {
        id: "codex",
        name: "Codex",
        format: hook_formats::CODEX,
        components: "命令行、桌面版",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::PowerShell,
        hooks: CODEX_HOOKS,
        approvals: true,
        questions: false,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &["在 Codex 中输入 /hooks（桌面版在“设置 › 钩子”），审阅并信任灵屿的 Hooks。"],
        custom_forms: Some(CODEX_FORMS),
    },
    AgentHarness {
        id: "antigravity",
        name: "Antigravity",
        format: hook_formats::ANTIGRAVITY,
        components: "桌面版、IDE、命令行",
        shape: HookFileShape::Named,
        style: HookCommandStyle::Cmd,
        hooks: ANTIGRAVITY_HOOKS,
        approvals: false,
        questions: false,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: Some(ANTIGRAVITY_FORMS),
    },
    AgentHarness {
        id: "cursor",
        name: "Cursor",
        format: hook_formats::CURSOR,
        components: "编辑器、命令行",
        shape: HookFileShape::Flat,
        style: HookCommandStyle::PowerShell,
        hooks: CURSOR_HOOKS,
        approvals: false,
        questions: false,
        async_hooks: true,
        versioned: true,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: None,
    },
    AgentHarness {
        id: "codeagent",
        name: "CodeAgent",
        format: hook_formats::CLAUDE,
        components: "命令行",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Shell,
        hooks: CLAUDE_LIKE_HOOKS,
        approvals: true,
        questions: true,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: None,
    },
    AgentHarness {
        id: "qoder",
        name: "Qoder",
        format: hook_formats::CLAUDE,
        components: "命令行、桌面版、IDE",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Shell,
        hooks: CLAUDE_LIKE_HOOKS,
        approvals: true,
        questions: true,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: Some(QODER_FORMS),
    },
    AgentHarness {
        id: "qoder-cn",
        name: "Qoder CN",
        format: hook_formats::CLAUDE,
        components: "命令行、桌面版、IDE",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Shell,
        hooks: CLAUDE_LIKE_HOOKS,
        approvals: true,
        questions: true,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: Some(QODER_FORMS),
    },
    AgentHarness {
        id: "workbuddy",
        name: "WorkBuddy",
        format: hook_formats::CODEBUDDY,
        components: "桌面版（内置 CodeBuddy Code）",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Shell,
        hooks: CODEBUDDY_HOOKS,
        approvals: true,
        questions: false,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: None,
    },
    AgentHarness {
        id: "workbuddy-ai",
        name: "WorkBuddy AI",
        format: hook_formats::CODEBUDDY,
        components: "桌面版（内置 CodeBuddy Code）",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::Shell,
        hooks: CODEBUDDY_HOOKS,
        approvals: true,
        questions: false,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: Some(WORKBUDDY_AI_FORMS),
    },
    AgentHarness {
        id: "opencode",
        name: "OpenCode",
        format: hook_formats::OPENCODE,
        components: "命令行、桌面版",
        shape: HookFileShape::PluginFile,
        style: HookCommandStyle::Exec,
        hooks: &[],
        approvals: true,
        questions: true,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: Some(PluginTemplate::OpenCodeDefault),
        after_install: &["重新启动 OpenCode。"],
        custom_forms: Some(OPENCODE_FORMS),
    },
    AgentHarness {
        id: "kimi",
        name: "Kimi Code",
        format: hook_formats::KIMI,
        components: "桌面版、命令行",
        shape: HookFileShape::Toml,
        style: HookCommandStyle::Cmd,
        hooks: KIMI_HOOKS,
        approvals: false,
        questions: false,
        async_hooks: false,
        versioned: false,
        tells: true,
        plugin: None,
        after_install: &["重新启动 Kimi Code。"],
        custom_forms: None,
    },
    AgentHarness {
        id: "commandcode",
        name: "Command Code",
        format: hook_formats::CLAUDE,
        components: "桌面版、命令行",
        shape: HookFileShape::PluginFile,
        style: HookCommandStyle::Exec,
        hooks: &[],
        approvals: true,
        questions: true,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: Some(PluginTemplate::CommandCodeMod),
        after_install: &["在 Command Code 中新开一个会话。"],
        custom_forms: None,
    },
    AgentHarness {
        id: "mimo",
        name: "MiMo Code",
        format: hook_formats::OPENCODE,
        components: "命令行",
        shape: HookFileShape::PluginFile,
        style: HookCommandStyle::Exec,
        hooks: &[],
        approvals: true,
        questions: true,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: Some(PluginTemplate::MiMoLegacy),
        after_install: &["重新启动 MiMo Code。"],
        custom_forms: None,
    },
    AgentHarness {
        id: "trae",
        name: "TRAE",
        format: hook_formats::TRAE,
        components: "TRAE、TRAE SOLO",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::PowerShell,
        hooks: TRAE_HOOKS,
        approvals: false,
        questions: false,
        async_hooks: false,
        versioned: true,
        tells: true,
        plugin: None,
        after_install: &[
            "打开 TRAE 的“设置 › Hooks”，打开“已配置的 Hooks”。",
            "把“Hooks 命令运行方式”改为“本地自动运行”。",
        ],
        custom_forms: None,
    },
    AgentHarness {
        id: "trae-cn",
        name: "TRAE CN",
        format: hook_formats::TRAE,
        components: "TRAE CN、TRAE SOLO CN",
        shape: HookFileShape::Nested,
        style: HookCommandStyle::PowerShell,
        hooks: TRAE_HOOKS,
        approvals: false,
        questions: false,
        async_hooks: false,
        versioned: true,
        tells: true,
        plugin: None,
        after_install: &[
            "打开 TRAE CN 的“设置 › Hooks”，打开“已配置的 Hooks”。",
            "把“Hooks 命令运行方式”改为“本地自动运行”。",
        ],
        custom_forms: None,
    },
    AgentHarness {
        id: "zcode",
        name: "ZCode",
        format: hook_formats::CLAUDE,
        components: "桌面版",
        shape: HookFileShape::Events,
        style: HookCommandStyle::Process,
        hooks: ZCODE_HOOKS,
        approvals: true,
        questions: true,
        async_hooks: false,
        versioned: false,
        tells: false,
        plugin: None,
        after_install: &[],
        custom_forms: None,
    },
    AgentHarness {
        id: "dsh",
        name: "DeepSeek Harness",
        format: hook_formats::CLAUDE,
        components: "桌面版、Web、Headless",
        shape: HookFileShape::PluginFile,
        style: HookCommandStyle::Exec,
        hooks: &[],
        approvals: true,
        questions: true,
        async_hooks: true,
        versioned: false,
        tells: false,
        plugin: Some(PluginTemplate::DeepSeekHarness),
        after_install: &["重新启动 DeepSeek Harness。"],
        custom_forms: None,
    },
];

pub fn all_harnesses() -> &'static [AgentHarness] {
    ALL_HARNESSES
}

pub fn find_harness(id: &str) -> Option<&'static AgentHarness> {
    ALL_HARNESSES.iter().find(|h| h.id == id)
}

pub fn unsupported_names() -> &'static [&'static str] {
    &["千问办公", "QwenWork"]
}

/// 同级目录下寻找 `aura.exe`，允许 `AURALSLE_HOOK_AURA` 覆盖调试路径。
pub fn aura_exe_path() -> PathBuf {
    if let Ok(over) = std::env::var("AURALSLE_HOOK_AURA") {
        let trimmed = over.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("aura.exe");
        }
    }
    PathBuf::from("aura.exe")
}

pub fn is_aura_on_path() -> bool {
    let target = aura_exe_path();
    let Some(target_dir) = target.parent() else {
        return false;
    };
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(';').any(|p| {
        let p = p.trim().trim_matches('"').trim_end_matches(['/', '\\']);
        p.eq_ignore_ascii_case(&target_dir.to_string_lossy().trim_end_matches(['/', '\\']))
    })
}

/// 将 `aura.exe` 所在目录写入 `HKCU\Environment\Path` 并广播环境变量变更。
#[cfg(windows)]
pub fn add_aura_dir_to_user_path() -> Result<String, String> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, RegCloseKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::PCWSTR;

    let aura = aura_exe_path();
    let Some(dir) = aura.parent().and_then(|p| p.to_str()) else {
        return Err("无法解析 aura.exe 所在目录".into());
    };
    let dir_clean = dir.trim_end_matches(['\\', '/']);

    let sub: Vec<u16> = "Environment\0".encode_utf16().collect();
    let val_name: Vec<u16> = "Path\0".encode_utf16().collect();
    let mut hkey = Default::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
    };
    if open_res.is_err() {
        return Err("无法打开注册表 HKCU\\Environment".into());
    }

    let mut cur_bytes = vec![0u8; 32768];
    let mut cb = cur_bytes.len() as u32;
    let q = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            None,
            Some(cur_bytes.as_mut_ptr()),
            Some(&mut cb),
        )
    };
    let cur = if q.is_ok() && cb >= 2 {
        let slice = unsafe {
            std::slice::from_raw_parts(cur_bytes.as_ptr().cast::<u16>(), (cb as usize) / 2)
        };
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        String::from_utf16_lossy(&slice[..end])
    } else {
        String::new()
    };

    if cur.split(';').any(|s| {
        s.trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(dir_clean)
    }) {
        unsafe { let _ = RegCloseKey(hkey); }
        return Ok("已经在系统用户 PATH 中".into());
    }

    let next = if cur.trim().is_empty() {
        dir_clean.to_string()
    } else {
        format!("{};{}", cur.trim_end_matches(';'), dir_clean)
    };
    let next_u16: Vec<u16> = next.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(next_u16.as_ptr().cast::<u8>(), next_u16.len() * 2)
    };
    let sres = unsafe {
        RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_EXPAND_SZ, Some(bytes))
    };
    unsafe { let _ = RegCloseKey(hkey); }
    if sres.is_err() {
        return Err("写入 HKCU\\Environment\\Path 失败".into());
    }

    let env_w: Vec<u16> = "Environment\0".encode_utf16().collect();
    let mut _res = 0usize;
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(env_w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            Some(&mut _res),
        );
    }
    Ok("已添加到用户 PATH，新开终端即可直接使用 aura".into())
}

#[cfg(not(windows))]
pub fn add_aura_dir_to_user_path() -> Result<String, String> {
    Err("仅支持 Windows".into())
}

pub fn arguments_for(harness: &AgentHarness) -> Vec<String> {
    if harness.format == harness.id && hook_formats::default_name(harness.format) == harness.name {
        vec!["hook".into(), harness.format.into()]
    } else {
        vec![
            "hook".into(),
            harness.format.into(),
            "--name".into(),
            harness.name.into(),
            "--id".into(),
            harness.id.into(),
        ]
    }
}

pub fn program_for(harness: &AgentHarness, aura: &str) -> String {
    if matches!(harness.style, HookCommandStyle::Shell | HookCommandStyle::Cmd) && aura.contains(' ')
    {
        if let Some(s) = short_path(aura) {
            if !s.contains(' ') {
                return s;
            }
        }
    }
    aura.to_string()
}

#[cfg(windows)]
fn short_path(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetShortPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf)) };
    if len > 0 && (len as usize) < buf.len() {
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn short_path(_path: &str) -> Option<String> {
    None
}

pub fn command_line_for(harness: &AgentHarness, aura: &str) -> String {
    let args: Vec<String> = arguments_for(harness)
        .into_iter()
        .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a })
        .collect();
    let joined = args.join(" ");
    let spaces = aura.contains(' ');
    match harness.style {
        HookCommandStyle::PowerShell => {
            if spaces {
                format!("& '{}' {joined}", aura.replace('\'', "''"))
            } else {
                format!("{aura} {joined}")
            }
        }
        HookCommandStyle::Shell => {
            let clean = aura.replace('\\', "/");
            if spaces {
                format!("\"{clean}\" {joined}")
            } else {
                format!("{clean} {joined}")
            }
        }
        _ => {
            if spaces {
                format!("\"{aura}\" {joined}")
            } else {
                format!("{aura} {joined}")
            }
        }
    }
}

pub fn is_our_command_str(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    if let Some(pos) = lower.find("aura.exe") {
        let rest = &cmd[pos + "aura.exe".len()..];
        let trimmed = rest.trim_start_matches(['"', '\'', ' ']);
        return trimmed.starts_with("hook ") || trimmed == "hook";
    }
    false
}

fn is_our_handler(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    let cmd = obj.get("command").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(arr) = obj.get("args").and_then(|v| v.as_array()) {
        let base = cmd
            .trim()
            .trim_matches('"')
            .replace('/', "\\");
        let file = base.rsplit('\\').next().unwrap_or("");
        return file.eq_ignore_ascii_case("aura.exe")
            && arr.first().and_then(|v| v.as_str()) == Some("hook");
    }
    is_our_command_str(cmd)
}

/// 剥离 `//` / `/* */` 注释与尾逗号以兼容 JSONC（如 VSCode/Claude 设置文件）。
fn parse_json_object(text: Option<&str>) -> Result<Map<String, Value>, ()> {
    let Some(raw) = text else {
        return Ok(Map::new());
    };
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let clean = strip_jsonc(raw);
    match serde_json::from_str::<Value>(&clean) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(()),
    }
}

fn strip_jsonc(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(c);
        i += 1;
    }
    // 清理尾逗号 `,]` / `,}`
    let out_chars: Vec<char> = out.chars().collect();
    let mut clean = String::with_capacity(out.len());
    let mut j = 0;
    in_str = false;
    esc = false;
    while j < out_chars.len() {
        let c = out_chars[j];
        if in_str {
            clean.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            clean.push(c);
            j += 1;
            continue;
        }
        if c == ',' {
            let mut k = j + 1;
            while k < out_chars.len() && out_chars[k].is_whitespace() {
                k += 1;
            }
            if k < out_chars.len() && matches!(out_chars[k], '}' | ']') {
                j += 1;
                continue;
            }
        }
        clean.push(c);
        j += 1;
    }
    clean
}

pub fn inspect_state_text(harness: &AgentHarness, text: Option<&str>, aura: &str) -> HookState {
    if let Some(plugin) = harness.plugin {
        return match text {
            None => HookState::Missing,
            Some(t) if t == plugin.render(aura) => HookState::Installed,
            Some(t) if plugin.ours(t) => HookState::Outdated,
            _ => HookState::Unreadable,
        };
    }
    if harness.shape == HookFileShape::Toml {
        return toml_state(harness, text, aura);
    }
    let Ok(root) = parse_json_object(text) else {
        return HookState::Unreadable;
    };
    let found = collect_ours(harness, &root);
    if found.is_empty() {
        return HookState::Missing;
    }
    let expected_root = apply_install_map(harness, root.clone(), aura);
    let wanted = collect_ours(harness, &expected_root);
    if found == wanted {
        HookState::Installed
    } else {
        HookState::Outdated
    }
}

pub fn installed_text(harness: &AgentHarness, text: Option<&str>, aura: &str) -> Option<String> {
    if let Some(plugin) = harness.plugin {
        return match text {
            None => Some(plugin.render(aura)),
            Some(t) if plugin.ours(t) => Some(plugin.render(aura)),
            _ => None,
        };
    }
    if harness.shape == HookFileShape::Toml {
        return toml_installed(harness, text, aura);
    }
    let root = parse_json_object(text).ok()?;
    let next = apply_install_map(harness, root, aura);
    serde_json::to_string_pretty(&Value::Object(next))
        .ok()
        .map(|s| format!("{s}\n"))
}

pub fn removed_text(harness: &AgentHarness, text: Option<&str>) -> Option<String> {
    if let Some(plugin) = harness.plugin {
        return match text {
            None => Some(String::new()),
            Some(t) if plugin.ours(t) => Some(String::new()),
            _ => None,
        };
    }
    if harness.shape == HookFileShape::Toml {
        return Some(toml_removed(text.unwrap_or("")));
    }
    let root = parse_json_object(text).ok()?;
    let next = apply_remove_map(harness, root);
    serde_json::to_string_pretty(&Value::Object(next))
        .ok()
        .map(|s| format!("{s}\n"))
}

fn events_map_mut<'a>(harness: &AgentHarness, root: &'a mut Map<String, Value>) -> &'a mut Map<String, Value> {
    if harness.shape == HookFileShape::Events {
        if !root.get("hooks").is_some_and(|v| v.is_object()) {
            root.insert("hooks".into(), Value::Object(Map::new()));
        }
        let block = root.get_mut("hooks").unwrap().as_object_mut().unwrap();
        block.insert("enabled".into(), Value::Bool(true));
        if !block.get("events").is_some_and(|v| v.is_object()) {
            block.insert("events".into(), Value::Object(Map::new()));
        }
        return block.get_mut("events").unwrap().as_object_mut().unwrap();
    }
    let key = if harness.shape == HookFileShape::Named {
        HOOK_NAME
    } else {
        "hooks"
    };
    if !root.get(key).is_some_and(|v| v.is_object()) {
        let mut m = Map::new();
        if harness.shape == HookFileShape::Named {
            m.insert("enabled".into(), Value::Bool(true));
        }
        root.insert(key.into(), Value::Object(m));
    }
    root.get_mut(key).unwrap().as_object_mut().unwrap()
}

fn make_handler(harness: &AgentHarness, entry: &HookEntry, aura: &str) -> Value {
    let mut h = Map::new();
    if harness.shape != HookFileShape::Flat {
        h.insert("type".into(), Value::String("command".into()));
    }
    if harness.style == HookCommandStyle::Process {
        h.insert("type".into(), Value::String("process".into()));
        h.insert("command".into(), Value::String(aura.to_string()));
        h.insert(
            "args".into(),
            Value::Array(arguments_for(harness).into_iter().map(Value::String).collect()),
        );
        let ms = if entry.waits {
            WAITING_TIMEOUT_SECONDS
        } else {
            entry.timeout
        } * 1000;
        h.insert("timeoutMs".into(), Value::Number(ms.into()));
        return Value::Object(h);
    }
    if harness.style == HookCommandStyle::Exec {
        h.insert("command".into(), Value::String(aura.to_string()));
        h.insert(
            "args".into(),
            Value::Array(arguments_for(harness).into_iter().map(Value::String).collect()),
        );
    } else {
        h.insert(
            "command".into(),
            Value::String(command_line_for(harness, aura)),
        );
    }
    if entry.waits {
        h.insert(
            "timeout".into(),
            Value::Number(WAITING_TIMEOUT_SECONDS.into()),
        );
    } else if harness.shape == HookFileShape::Nested && harness.async_hooks && !entry.inline {
        h.insert("async".into(), Value::Bool(true));
        h.insert("timeout".into(), Value::Number(entry.timeout.into()));
    } else {
        h.insert("timeout".into(), Value::Number(entry.timeout.into()));
    }
    if harness.shape == HookFileShape::Flat {
        if let Some(m) = entry.matcher {
            h.insert("matcher".into(), Value::String(m.into()));
        }
    }
    Value::Object(h)
}

fn make_group(harness: &AgentHarness, entry: &HookEntry, aura: &str) -> Value {
    let mut g = Map::new();
    if let Some(m) = entry.matcher {
        g.insert("matcher".into(), Value::String(m.into()));
    }
    g.insert(
        "hooks".into(),
        Value::Array(vec![make_handler(harness, entry, aura)]),
    );
    Value::Object(g)
}

fn apply_install_map(
    harness: &AgentHarness,
    root: Map<String, Value>,
    aura: &str,
) -> Map<String, Value> {
    let mut root = apply_remove_map(harness, root);
    if harness.versioned && !root.contains_key("version") {
        root.insert("version".into(), Value::Number(1.into()));
    }
    let hooks = events_map_mut(harness, &mut root);
    for entry in harness.hooks {
        if !hooks.get(entry.event).is_some_and(|v| v.is_array()) {
            hooks.insert(entry.event.into(), Value::Array(Vec::new()));
        }
        let direct = harness.shape == HookFileShape::Flat
            || (harness.shape == HookFileShape::Named && entry.matcher.is_none());
        let item = if direct {
            make_handler(harness, entry, aura)
        } else {
            make_group(harness, entry, aura)
        };
        hooks
            .get_mut(entry.event)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(item);
    }
    root
}

fn apply_remove_map(harness: &AgentHarness, mut root: Map<String, Value>) -> Map<String, Value> {
    if harness.shape == HookFileShape::Named {
        if let Some(Value::Object(own)) = root.get(HOOK_NAME) {
            let has_ours = own.values().any(|v| {
                v.as_array().is_some_and(|arr| {
                    arr.iter().any(|item| {
                        item.get("hooks")
                            .and_then(|x| x.as_array())
                            .map(|hs| hs.iter().any(is_our_handler))
                            .unwrap_or_else(|| is_our_handler(item))
                    })
                })
            });
            let only_enabled = own.keys().all(|k| k == "enabled");
            if has_ours || only_enabled {
                root.remove(HOOK_NAME);
            }
        }
        return root;
    }

    if harness.shape == HookFileShape::Events {
        let remove_block = if let Some(Value::Object(block)) = root.get_mut("hooks") {
            if let Some(Value::Object(events)) = block.get_mut("events") {
                clean_event_entries(events, false);
                if events.is_empty() {
                    block.remove("events");
                }
            }
            block.keys().all(|k| k == "enabled")
        } else {
            false
        };
        if remove_block {
            root.remove("hooks");
        }
        return root;
    }

    let remove_hooks = if let Some(Value::Object(events)) = root.get_mut("hooks") {
        clean_event_entries(events, harness.shape == HookFileShape::Flat);
        events.is_empty()
    } else {
        false
    };
    if remove_hooks {
        root.remove("hooks");
    }
    root
}

fn clean_event_entries(events: &mut Map<String, Value>, flat: bool) {
    let keys: Vec<String> = events.keys().cloned().collect();
    for k in keys {
        if let Some(Value::Array(arr)) = events.get_mut(&k) {
            arr.retain_mut(|item| {
                if flat || (item.is_object() && item.get("hooks").is_none()) {
                    return !is_our_handler(item);
                }
                if let Some(hs) = item.get_mut("hooks").and_then(|v| v.as_array_mut()) {
                    hs.retain(|h| !is_our_handler(h));
                    !hs.is_empty()
                } else {
                    true
                }
            });
            if arr.is_empty() {
                events.remove(&k);
            }
        }
    }
}

fn collect_ours(harness: &AgentHarness, root: &Map<String, Value>) -> Vec<String> {
    let container_key = if harness.shape == HookFileShape::Named {
        HOOK_NAME
    } else {
        "hooks"
    };
    let Some(container) = root.get(container_key).and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let hooks = if harness.shape == HookFileShape::Events {
        match container.get("events").and_then(|v| v.as_object()) {
            Some(e) => e,
            None => return Vec::new(),
        }
    } else {
        container
    };
    let mut found = Vec::new();
    for (name, val) in hooks {
        let Some(arr) = val.as_array() else { continue };
        for item in arr {
            if item.is_object() && item.get("hooks").is_none() {
                if is_our_handler(item) {
                    found.push(serde_json::json!({ "event": name, "hook": item }).to_string());
                }
                continue;
            }
            if let Some(hs) = item.get("hooks").and_then(|v| v.as_array()) {
                for h in hs {
                    if is_our_handler(h) {
                        found.push(
                            serde_json::json!({
                                "event": name,
                                "matcher": item.get("matcher").cloned().unwrap_or(Value::Null),
                                "hook": h
                            })
                            .to_string(),
                        );
                    }
                }
            }
        }
    }
    if harness.shape == HookFileShape::Events && !found.is_empty() {
        found.push(
            serde_json::json!({
                "enabled": container.get("enabled").cloned().unwrap_or(Value::Null)
            })
            .to_string(),
        );
    }
    found.sort();
    found
}

const TOML_KEYS: &[&str] = &["event", "matcher", "command", "timeout"];

fn toml_tables(harness: &AgentHarness, aura: &str) -> Vec<Vec<String>> {
    let esc = |v: &str| {
        let s = v.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{s}\"")
    };
    harness
        .hooks
        .iter()
        .map(|entry| {
            let mut t = vec!["[[hooks]]".to_string(), format!("event = {}", esc(entry.event))];
            if let Some(m) = entry.matcher {
                t.push(format!("matcher = {}", esc(m)));
            }
            t.push(format!(
                "command = {}",
                esc(&command_line_for(harness, aura))
            ));
            let to = if entry.waits {
                WAITING_TIMEOUT_SECONDS.min(600)
            } else {
                entry.timeout
            };
            t.push(format!("timeout = {to}"));
            t
        })
        .collect()
}

fn toml_key(line: &str) -> Option<&str> {
    let eq = line.find('=')?;
    let k = line[..eq].trim();
    (!k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then_some(k)
}

fn toml_value(line: &str) -> String {
    let eq = match line.find('=') {
        Some(i) => i,
        None => return String::new(),
    };
    let val = line[eq + 1..].trim();
    if val.len() >= 2 && val.starts_with('\'') && val.ends_with('\'') {
        return val[1..val.len() - 1].to_string();
    }
    if val.len() < 2 || !val.starts_with('"') {
        return val.to_string();
    }
    let mut out = String::new();
    let mut chars = val[1..].chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            break;
        }
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn toml_ours(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() != "[[hooks]]" {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        let mut ours = false;
        while end < lines.len() {
            let Some(k) = toml_key(lines[end]) else {
                break;
            };
            if !TOML_KEYS.contains(&k) {
                break;
            }
            if k == "command" && is_our_command_str(&toml_value(lines[end])) {
                ours = true;
            }
            end += 1;
        }
        if ours {
            found.push((i, end));
        }
        i = end;
    }
    found
}

fn toml_state(harness: &AgentHarness, text: Option<&str>, aura: &str) -> HookState {
    let Some(t) = text else {
        return HookState::Missing;
    };
    let lines: Vec<&str> = t.lines().collect();
    let ours = toml_ours(&lines);
    if ours.is_empty() {
        return HookState::Missing;
    }
    let expected = toml_tables(harness, aura);
    if ours.len() != expected.len() {
        return HookState::Outdated;
    }
    for ((s, e), exp) in ours.iter().zip(expected.iter()) {
        let got: Vec<&str> = lines[*s..*e].iter().map(|l| l.trim()).collect();
        let exp_ref: Vec<&str> = exp.iter().map(String::as_str).collect();
        if got != exp_ref {
            return HookState::Outdated;
        }
    }
    HookState::Installed
}

fn toml_removed(text: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let ours = toml_ours(&lines);
    if ours.is_empty() {
        return text.to_string();
    }
    let mut keep: Vec<String> = Vec::new();
    let mut at = 0usize;
    for (s, e) in ours {
        keep.extend(lines[at..s].iter().map(|l| (*l).to_string()));
        while keep.last().is_some_and(|l| l.trim().is_empty()) {
            keep.pop();
        }
        at = e;
        while at < lines.len() && lines[at].trim().is_empty() {
            at += 1;
        }
        if at < lines.len() && !keep.is_empty() {
            keep.push(String::new());
        }
    }
    keep.extend(lines[at..].iter().map(|l| (*l).to_string()));
    while keep.last().is_some_and(|l| l.trim().is_empty()) {
        keep.pop();
    }
    if keep.is_empty() {
        String::new()
    } else {
        format!("{}{}", keep.join(newline), newline)
    }
}

fn toml_installed(harness: &AgentHarness, text: Option<&str>, aura: &str) -> Option<String> {
    let raw = text.unwrap_or("");
    let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let kept = toml_removed(raw);
    if kept
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .any(|l| toml_key(l) == Some("hooks"))
    {
        return None;
    }
    let mut out = kept.trim_end().to_string();
    for t in toml_tables(harness, aura) {
        if !out.is_empty() {
            out.push_str(newline);
            out.push_str(newline);
        }
        out.push_str(&t.join(newline));
    }
    out.push_str(newline);
    Some(out)
}


fn dsh_patch_path(paths: &AgentPaths) -> PathBuf {
    paths.under(Some("DSH_HOME"), &[".dsh"]).join(DSH_PATCH_FILE)
}

fn dsh_patch_row(plugin_path: &str) -> [String; 4] {
    [
        DSH_PATCH_MARKER.to_string(),
        "- insert:".to_string(),
        "    - id: auraisle".to_string(),
        format!("      name: '{}'", plugin_path.replace('\'', "''")),
    ]
}

fn dsh_patch_without(text: &str) -> (Vec<String>, &'static str) {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let mut kept: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim() != DSH_PATCH_MARKER {
            kept.push(lines[i].clone());
            i += 1;
            continue;
        }
        i += 1;
        if i < lines.len() && lines[i].trim_end() == "- insert:" {
            i += 1;
        }
        while i < lines.len() && lines[i].starts_with(|c: char| c.is_whitespace()) && !lines[i].trim().is_empty() {
            i += 1;
        }
        if kept.last().is_some_and(|l| l.trim().is_empty()) {
            kept.pop();
        }
    }
    (kept, nl)
}

fn dsh_patch_state(text: Option<&str>, plugin_path: &str) -> HookState {
    let Some(t) = text else { return HookState::Missing; };
    let lines: Vec<&str> = t.lines().map(|l| l.trim_end_matches('\r')).collect();
    let Some(at) = lines.iter().position(|l| l.trim() == DSH_PATCH_MARKER) else {
        return HookState::Missing;
    };
    let row = dsh_patch_row(plugin_path);
    if lines.len() >= at + row.len()
        && lines[at..at + row.len()].iter().zip(row.iter()).all(|(a, b)| a.trim_end() == b.as_str())
    {
        HookState::Installed
    } else {
        HookState::Outdated
    }
}

fn dsh_patch_registered(text: Option<&str>, plugin_path: &str) -> Option<String> {
    let (mut kept, nl) = dsh_patch_without(text.unwrap_or(""));
    let content_idx: Vec<usize> = kept
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|(idx, _)| idx)
        .collect();
    if content_idx.len() == 1 && kept[content_idx[0]].trim() == "[]" {
        kept.remove(content_idx[0]);
    } else if !content_idx.is_empty() {
        let first = kept[content_idx[0]].as_str();
        if !first.starts_with("- ") && first.trim() != "-" {
            return None;
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    if !kept.is_empty() {
        kept.push(String::new());
    }
    kept.extend(dsh_patch_row(plugin_path));
    Some(format!("{}{}", kept.join(nl), nl))
}

fn dsh_patch_unregistered(text: &str) -> String {
    let (mut kept, nl) = dsh_patch_without(text);
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    if kept.is_empty() {
        return String::new();
    }
    if !kept.iter().any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')) {
        kept.push("[]".to_string());
    }
    format!("{}{}", kept.join(nl), nl)
}

pub fn hook_state(harness: &AgentHarness, paths: &AgentPaths, aura: &str) -> HookState {
    let file = harness.settings_file(paths);
    let text = match std::fs::read_to_string(&file) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return HookState::Unreadable,
    };
    let st = inspect_state_text(harness, text.as_deref(), &program_for(harness, aura));
    if harness.id == "dsh" && st == HookState::Installed {
        let pf = dsh_patch_path(paths);
        let ptxt = std::fs::read_to_string(&pf).ok();
        let pst = dsh_patch_state(ptxt.as_deref(), &file.to_string_lossy());
        if pst != HookState::Installed {
            return HookState::Outdated;
        }
    }
    st
}

pub fn install_harness(harness: &AgentHarness, paths: &AgentPaths, aura: &str) -> Result<(), String> {
    let file = harness.settings_file(paths);
    let prog = program_for(harness, aura);
    let plugin = harness.shape == HookFileShape::PluginFile;
    let cur = match std::fs::read_to_string(&file) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("无法读取文件：{e}")),
    };
    let next = installed_text(harness, cur.as_deref(), &prog).ok_or_else(|| {
        if plugin {
            "同名文件不是灵屿写入的，灵屿没有修改它。".to_string()
        } else {
            "设置文件不是有效的 JSON/TOML，灵屿没有修改它。".to_string()
        }
    })?;
    if cur.as_deref() == Some(next.as_str()) {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
    }
    if cur.is_some() && !plugin {
        let backup = PathBuf::from(format!("{}{}", file.display(), BACKUP_SUFFIX));
        if !backup.exists() {
            let _ = std::fs::copy(&file, &backup);
        }
    }
    let tmp = PathBuf::from(format!("{}.auraisle-tmp", file.display()));
    std::fs::write(&tmp, next.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("替换配置文件失败：{e}"))?;
    if harness.id == "dsh" {
        let pf = dsh_patch_path(paths);
        let pcur = std::fs::read_to_string(&pf).ok();
        if let Some(pnext) = dsh_patch_registered(pcur.as_deref(), &file.to_string_lossy()) {
            let ptmp = PathBuf::from(format!("{}.auraisle-tmp", pf.display()));
            std::fs::write(&ptmp, pnext.as_bytes()).map_err(|e| format!("写入 cordis.patch.yml 失败：{e}"))?;
            std::fs::rename(&ptmp, &pf).map_err(|e| format!("替换 cordis.patch.yml 失败：{e}"))?;
        }
    }
    Ok(())
}

pub fn uninstall_harness(harness: &AgentHarness, paths: &AgentPaths) -> Result<(), String> {
    let file = harness.settings_file(paths);
    let plugin = harness.shape == HookFileShape::PluginFile;
    let cur = match std::fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("无法读取文件：{e}")),
    };
    let next = removed_text(harness, Some(&cur)).ok_or_else(|| {
        if plugin {
            "同名文件不是灵屿写入的，灵屿没有删除它。".to_string()
        } else {
            "设置文件不是有效的 JSON/TOML，灵屿没有修改它。".to_string()
        }
    })?;
    if next == cur {
        return Ok(());
    }
    if plugin && next.is_empty() {
        std::fs::remove_file(&file).map_err(|e| format!("删除插件失败：{e}"))?;
        if harness.id == "dsh" {
            let pf = dsh_patch_path(paths);
            if let Ok(pcur) = std::fs::read_to_string(&pf) {
                let pnext = dsh_patch_unregistered(&pcur);
                if pnext.is_empty() {
                    let _ = std::fs::remove_file(&pf);
                } else if pnext != pcur {
                    let _ = std::fs::write(&pf, pnext.as_bytes());
                }
            }
        }
        return Ok(());
    }
    if cur.len() > 0 && !plugin {
        let backup = PathBuf::from(format!("{}{}", file.display(), BACKUP_SUFFIX));
        if !backup.exists() {
            let _ = std::fs::copy(&file, &backup);
        }
    }
    let tmp = PathBuf::from(format!("{}.auraisle-tmp", file.display()));
    std::fs::write(&tmp, next.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("替换配置文件失败：{e}"))
}

/// “其他工具”连接向导文本与 JSON 生成器（对标 `AgentConnect.cs`）。
pub mod connect {
    use super::*;

    pub const REPORT_TIMEOUT_SECONDS: i64 = 10;

    pub fn states() -> &'static [&'static str] {
        &[
            agent_states::STARTED,
            agent_states::WORKING,
            agent_states::APPROVAL,
            agent_states::QUESTION,
            agent_states::DONE,
            agent_states::IDLE,
            agent_states::ENDED,
        ]
    }

    pub fn clean_name(typed: &str, placeholder: &str) -> String {
        let s: String = typed
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let t = s.trim();
        if t.is_empty() {
            placeholder.to_string()
        } else {
            t.to_string()
        }
    }

    pub fn shell_quote(value: &str) -> String {
        if !value.contains(['"', '\\', '$', '`']) {
            format!("\"{value}\"")
        } else {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
    }

    pub fn win_arg(value: &str) -> String {
        let mut out = String::from("\"");
        let mut slashes = 0usize;
        for c in value.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            if c == '"' {
                for _ in 0..(slashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
            } else {
                for _ in 0..slashes {
                    out.push('\\');
                }
                out.push(c);
            }
            slashes = 0;
        }
        for _ in 0..(slashes * 2) {
            out.push('\\');
        }
        out.push('"');
        out
    }

    pub fn hooks_json(aura: &str, name: &str) -> String {
        let short = if aura.contains(' ') {
            super::short_path(aura).filter(|s| !s.contains(' ')).unwrap_or_else(|| aura.into())
        } else {
            aura.into()
        };
        let path = short.replace('\\', "/");
        let prog = if path.contains(' ') {
            format!("\"{path}\"")
        } else {
            path
        };
        let cmd = format!("{prog} hook claude --name {}", shell_quote(name));
        let mut events = Map::new();
        for entry in super::CLAUDE_LIKE_HOOKS {
            let mut g = Map::new();
            if let Some(m) = entry.matcher {
                g.insert("matcher".into(), Value::String(m.into()));
            }
            let h = serde_json::json!({
                "type": "command",
                "command": cmd,
                "timeout": if entry.waits { super::WAITING_TIMEOUT_SECONDS } else { REPORT_TIMEOUT_SECONDS }
            });
            g.insert("hooks".into(), Value::Array(vec![h]));
            events.insert(entry.event.into(), Value::Array(vec![Value::Object(g)]));
        }
        serde_json::to_string_pretty(&serde_json::json!({ "hooks": Value::Object(events) }))
            .unwrap_or_default()
    }

    pub fn report_command(aura: &str, name: &str, session: &str, state: &str) -> String {
        format!(
            "{} agent report --tool {} --session {session} --state {state}",
            win_arg(aura),
            win_arg(name)
        )
    }

    pub fn ask_command(aura: &str, name: &str, title: &str, body: &str) -> String {
        let src_flag = if name.starts_with('-') {
            "--source="
        } else {
            "-s "
        };
        format!(
            "{} notify send {} -b {} {}{} --action allow=允许 --action deny=拒绝 --timeout 5m",
            win_arg(aura),
            win_arg(title),
            win_arg(body),
            src_flag,
            win_arg(name)
        )
    }
}

const OPENCODE_TEMPLATE: &str = r#"// Written by AuraIsle (Settings > Agent); removing the hooks there deletes this file.
import { spawn } from "node:child_process"

const AURA = __AURA__
const ARGS = __ARGS__

function hook(input, started) {
  return new Promise((resolve) => {
    let out = ""
    let child
    try {
      child = spawn(AURA, ARGS, { windowsHide: true, stdio: ["pipe", "pipe", "ignore"] })
    } catch {
      resolve("")
      return
    }
    child.stdout.on("data", (data) => { out += data })
    child.on("error", () => resolve(""))
    child.on("close", () => resolve(out))
    child.stdin.on("error", () => {})
    child.stdin.end(JSON.stringify(input))
    if (started) started(child)
  })
}

const toolInput = (permission, patterns) => {
  const words = (patterns || []).join(" ")
  if (permission === "bash" || permission === "shell") return { command: words }
  if (permission === "edit" || permission === "write") return { file_path: words }
  if (permission === "webfetch") return { url: words }
  return { patterns: patterns || [] }
}

const waiting = new Map()

const ask = async (id, input, answer) => {
  const out = await hook(input, (child) => waiting.set(id, child))
  waiting.delete(id)
  let reply
  try { reply = JSON.parse(out) } catch { return }
  try { await answer(reply) } catch {}
}

const settle = (id) => {
  const child = waiting.get(id)
  if (!child) return
  waiting.delete(id)
  try { child.kill() } catch {}
}

const alive = { hook_event_name: "PostToolUse", tool_name: "session" }

const legacy = async (ctx) => {
  const directory = ctx.directory
  const stopped = new Set()
  const idle = new Set()
  const post = async (url, requestID, body) => {
    const client = ctx.client && ctx.client._client
    try {
      if (client && client.post) {
        await client.post({ url, path: { requestID }, query: { directory }, body, headers: { "Content-Type": "application/json" } })
        return
      }
    } catch {}
    try {
      const target = new URL(url.replace("{requestID}", encodeURIComponent(requestID)), ctx.serverUrl)
      target.searchParams.set("directory", directory)
      await fetch(target, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) })
    } catch {}
  }
  return {
    event: async ({ event }) => {
      const p = (event && event.properties) || {}
      const base = { session_id: p.sessionID, cwd: directory }
      switch (event && event.type) {
        case "session.status":
          if (p.status && p.status.type === "busy") {
            idle.delete(p.sessionID)
            void hook({ ...base, ...alive })
          }
          break
        case "session.error":
          if (p.error && p.error.name === "MessageAbortedError") stopped.add(p.sessionID)
          break
        case "session.idle":
          if (idle.has(p.sessionID)) break
          idle.add(p.sessionID)
          void hook({ ...base, hook_event_name: "Stop", status: stopped.delete(p.sessionID) ? "aborted" : undefined })
          break
        case "permission.asked":
          idle.delete(p.sessionID)
          void ask(p.id, {
            ...base, hook_event_name: "PermissionRequest", tool_name: p.permission, tool_input: toolInput(p.permission, p.patterns),
            permission_suggestions: (p.always || []).length > 0 ? p.always : undefined
          }, (reply) => reply.reply && post("/permission/{requestID}/reply", p.id, { reply: reply.reply }))
          break
        case "question.asked":
          idle.delete(p.sessionID)
          void ask(p.id, {
            ...base, hook_event_name: "PreToolUse", tool_name: "AskUserQuestion",
            tool_input: { questions: (p.questions || []).map((q) => ({ question: q.question, header: q.header, options: q.options || [], multiSelect: q.multiple === true })) }
          }, (reply) => reply.answers && post("/question/{requestID}/reply", p.id, { answers: reply.answers }))
          break
        case "permission.replied":
          if (p.reply === "reject") stopped.add(p.sessionID)
          settle(p.requestID)
          break
        case "question.replied":
        case "question.rejected":
          settle(p.requestID)
          break
      }
    }
  }
}

const setup = (ctx) => {
  const controller = new AbortController()
  const here = ctx.location && ctx.location.directory
  const handle = (event) => {
    const d = event.data || {}
    const form = event.type === "form.created" ? d.form : undefined
    const sessionID = form ? form.sessionID : d.sessionID
    if (!sessionID) return
    const base = { session_id: sessionID, cwd: (event.location && event.location.directory) || here }
    switch (event.type) {
      case "session.execution.started":
        void hook({ ...base, hook_event_name: "UserPromptSubmit" })
        break
      case "session.execution.succeeded":
        void hook({ ...base, hook_event_name: "Stop" })
        break
      case "session.execution.failed":
        void hook({ ...base, hook_event_name: "Stop", status: "error" })
        break
      case "session.execution.interrupted":
        void hook({ ...base, hook_event_name: "Stop", status: "aborted" })
        break
      case "permission.asked":
        void ask(d.id, {
          ...base, hook_event_name: "PermissionRequest", tool_name: d.action, tool_input: toolInput(d.action, d.resources),
          permission_suggestions: (d.save || []).length > 0 ? d.save : undefined
        }, (reply) => reply.reply && ctx.permission.reply({ sessionID: d.sessionID, requestID: d.id, decision: reply.reply }))
        break
      case "permission.replied":
        settle(d.requestID)
        break
      case "session.tool.success":
        void hook({ ...base, ...alive })
        break
      case "form.created": {
        if (!form.metadata || form.metadata.kind !== "question") break
        const field = (form.fields || [])[0] || {}
        void hook({ ...base, hook_event_name: "Notification", notification_type: "ask_user_question", title: field.title, message: field.description || field.title })
        break
      }
      case "form.replied":
        void hook({ ...base, hook_event_name: "PostToolUse" })
        break
    }
  }
  void (async () => {
    try {
      for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
        try { handle(event) } catch {}
      }
    } catch {}
  })()
  return () => controller.abort()
}

__EXPORTS__
"#;

const COMMANDCODE_TEMPLATE: &str = r#"// Written by AuraIsle (Settings > Agent); removing the hooks there deletes this file.
import { spawn } from "node:child_process"

const AURA = __AURA__
const ARGS = ["hook", "claude", "--name", "Command Code", "--id", "commandcode"]

function hook(input) {
  return new Promise((resolve) => {
    let out = ""
    let child
    try {
      child = spawn(AURA, ARGS, { windowsHide: true, stdio: ["pipe", "pipe", "ignore"] })
    } catch {
      resolve("")
      return
    }
    child.stdout.on("data", (data) => { out += data })
    child.on("error", () => resolve(""))
    child.on("close", () => resolve(out))
    child.stdin.on("error", () => {})
    child.stdin.end(JSON.stringify(input))
  })
}

export default function (cmd) {
  let session = ""
  const send = (event, more) => session ? hook({ session_id: session, cwd: cmd.cwd, hook_event_name: event, ...more }) : Promise.resolve("")
  const answer = async (event, more) => {
    try { return JSON.parse(await send(event, more)).hookSpecificOutput } catch { return undefined }
  }
  cmd.hooks({
    onSessionStart: ({ source, sessionId }) => {
      if (sessionId) session = sessionId
      if (source !== "reload") void send("SessionStart")
    },
    onSessionEnd: ({ reason }) => {
      if (reason === "reload") return
      void send("SessionEnd")
      session = ""
    },
    transformInput: ({ text }) => {
      void send("UserPromptSubmit", { prompt: text })
      return undefined
    },
    onStop: ({ lastAssistantText }) => {
      void send("Stop", { last_assistant_message: lastAssistantText })
      return undefined
    },
    onPermissionRequest: async ({ toolName, input, description, isSafetyPrompt }) => {
      if (isSafetyPrompt) return undefined
      const reply = await answer("PermissionRequest", { tool_name: toolName, tool_input: { description, ...(input || {}) } })
      const behavior = reply && reply.decision && reply.decision.behavior
      return behavior === "allow" || behavior === "deny" ? behavior : undefined
    },
    beforeToolCall: async ({ toolName, input }) => {
      if (toolName !== "ask_user_question") return undefined
      const reply = await answer("PreToolUse", { tool_name: "AskUserQuestion", tool_input: input })
      const answers = reply && reply.updatedInput && reply.updatedInput.answers
      if (!answers) return undefined
      const lines = ((input && input.questions) || []).filter((q) => answers[q.question]).map((q) => q.question + " -> " + answers[q.question])
      if (lines.length === 0) return undefined
      return { result: [{ type: "text", text: lines.join("\n") + "\n\nContinue with the user's answers in mind." }] }
    }
  })
  cmd.on("run_start", (event) => { if (!session && event && event.sessionId) session = event.sessionId })
  cmd.on("tool_running", () => { void send("PostToolUse") })
  cmd.on("interrupted", () => { void send("Stop", { status: "aborted" }) })
  cmd.on("run_error", () => { void send("Stop", { status: "error" }) })
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(tag: &str) -> AgentPaths {
        let base = std::env::temp_dir().join(format!(
            "auraisle_harness_test_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        AgentPaths {
            home: base.clone(),
            roaming: base.join("roaming"),
            local: base.join("local"),
            path_env: String::new(),
            env_overrides: vec![
                ("CLAUDE_CONFIG_DIR".into(), String::new()),
                ("CODEX_HOME".into(), String::new()),
                ("KIMI_CODE_HOME".into(), String::new()),
                ("XDG_CONFIG_HOME".into(), String::new()),
            ],
        }
    }

    #[test]
    fn install_update_backup_uninstall_claude_and_kimi_and_protect_corrupt_json() {
        let p = temp_paths("c");
        let claude = find_harness("claude").unwrap();
        let file = claude.settings_file(&p);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{\n  \"theme\": \"dark\",\n}\n").unwrap();

        assert_eq!(hook_state(claude, &p, r"D:\App\aura.exe"), HookState::Missing);
        install_harness(claude, &p, r"D:\App\aura.exe").unwrap();
        assert_eq!(hook_state(claude, &p, r"D:\App\aura.exe"), HookState::Installed);
        assert!(PathBuf::from(format!("{}{}", file.display(), BACKUP_SUFFIX)).exists());
        assert_eq!(hook_state(claude, &p, r"E:\Moved\aura.exe"), HookState::Outdated);

        uninstall_harness(claude, &p).unwrap();
        assert_eq!(hook_state(claude, &p, r"D:\App\aura.exe"), HookState::Missing);
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(after.contains("dark"));
        assert!(!after.contains("hooks"));

        // 损坏 JSON 不得被修改或损坏状态提示
        std::fs::write(&file, "{ not valid json").unwrap();
        assert_eq!(hook_state(claude, &p, r"D:\App\aura.exe"), HookState::Unreadable);
        assert!(install_harness(claude, &p, r"D:\App\aura.exe").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not valid json");

        // Kimi TOML 安装与清理保留用户原有键
        let kimi = find_harness("kimi").unwrap();
        let kf = kimi.settings_file(&p);
        std::fs::create_dir_all(kf.parent().unwrap()).unwrap();
        std::fs::write(&kf, "# my kimi config\nmodel = \"kimi-k2\"\n").unwrap();
        install_harness(kimi, &p, r"D:\App\aura.exe").unwrap();
        assert_eq!(hook_state(kimi, &p, r"D:\App\aura.exe"), HookState::Installed);
        uninstall_harness(kimi, &p).unwrap();
        assert_eq!(hook_state(kimi, &p, r"D:\App\aura.exe"), HookState::Missing);
        assert!(std::fs::read_to_string(&kf).unwrap().contains("kimi-k2"));

        // OpenCode 插件安全：第三方同名文件不动
        let oc = find_harness("opencode").unwrap();
        let of = oc.settings_file(&p);
        std::fs::create_dir_all(of.parent().unwrap()).unwrap();
        std::fs::write(&of, "// user plugin").unwrap();
        assert_eq!(hook_state(oc, &p, r"D:\App\aura.exe"), HookState::Unreadable);
        assert!(install_harness(oc, &p, r"D:\App\aura.exe").is_err());

        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn all_sixteen_harnesses_present() {
        assert_eq!(all_harnesses().len(), 16);
    }
}

const DSH_TEMPLATE: &str = r#####"// Written by AuraIsle (Settings › Notices › Agent); turning DeepSeek Harness off there deletes this file and its row in
// cordis.patch.yml. Shows DeepSeek Harness's sessions on the AuraIsle island, and lets approvals and questions be answered there.
import { spawn } from "node:child_process"

const BRIM = __BRIM__
const ARGS = ["hook", "claude", "--name", "DeepSeek Harness", "--id", "dsh"]

// Hands one event to brim and gives back what it prints. An aborted signal stops brim, which closes the notice.
function hook(input, signal) {
  return new Promise((resolve) => {
    let out = ""
    let child
    try {
      child = spawn(BRIM, ARGS, { windowsHide: true, stdio: ["pipe", "pipe", "ignore"] })
    } catch {
      resolve("")
      return
    }
    const stop = () => { try { child.kill() } catch {} }
    if (signal) {
      if (signal.aborted) stop()
      else signal.addEventListener("abort", stop, { once: true })
    }
    child.stdout.on("data", (data) => { out += data })
    child.on("error", () => resolve(""))
    child.on("close", () => {
      if (signal) signal.removeEventListener("abort", stop)
      resolve(out)
    })
    child.stdin.on("error", () => {})
    child.stdin.end(JSON.stringify(input))
  })
}

// A map that keeps its latest entries only.
const LIMIT = 500
const remember = (map, key, value) => {
  map.delete(key)
  map.set(key, value)
  if (map.size > LIMIT) map.delete(map.keys().next().value)
}

const words = (content) => (Array.isArray(content) ? content : [])
  .filter((block) => block && block.type === "text" && typeof block.text === "string").map((block) => block.text).join("\n").trim()

const parsed = (text) => {
  try {
    const value = JSON.parse(text)
    return value && typeof value === "object" && !Array.isArray(value) ? value : {}
  } catch {
    return {}
  }
}

export const name = "auraisle"

export function apply(ctx) {
  // Tool calls by their id: the tool and its arguments.
  const calls = new Map()
  // Sessions in a turn: whether the turn was told.
  const turns = new Map()
  // The model's last words in each session's turn, and each session's working directory once it changed.
  const last = new Map()
  const folders = new Map()

  const header = (session) => (session && session.header) || {}
  const child = (session) => header(session).origin === "subagent"
  // A subagent asks nothing: DeepSeek Harness pins its approvals to "never" and refuses its questions, before any plugin
  // hears of them.
  const owner = (agent) => agent && agent.session && agent.session.id
  const base = (id, session) => ({ session_id: id, cwd: folders.get(id) || header(session).cwd })

  // A report of a session, after the session's reports before it: each runs brim of its own, and one started later could
  // arrive first.
  const queues = new Map()
  const report = (input) => {
    const key = input.session_id
    const next = (queues.get(key) || Promise.resolve()).then(() => hook(input))
    queues.set(key, next)
    void next.then(() => { if (queues.get(key) === next) queues.delete(key) })
    return next
  }

  // A turn no prompt of the user's started (a goal's round, a subagent's result), told once the model is asked: the
  // user's messages of a turn come after its first step started, before the step's request.
  const begun = (id, session) => {
    if (turns.get(id) !== false) return
    turns.set(id, true)
    void report({ ...base(id, session), hook_event_name: "UserPromptSubmit" })
  }

  ctx.on("session/event", (session, event) => {
    try {
      const d = (event && event.data) || {}
      const id = session && session.id
      if (!id) return
      // A subagent's work is told as the call of its parent's that started it.
      if (child(session)) return
      if (event.type === "tool/call") remember(calls, d.callId, { name: d.name, input: parsed(d.arguments) })
      switch (event.type) {
        case "working-directory/change":
          if (typeof d.cwd === "string") remember(folders, id, d.cwd)
          break
        case "turn/start":
          remember(turns, id, false)
          last.delete(id)
          break
        case "user/message":
          if (!d.source || d.source.kind !== "user" || !turns.has(id)) break
          turns.set(id, true)
          void report({ ...base(id, session), hook_event_name: "UserPromptSubmit", prompt: words(d.content) })
          break
        case "request/header":
        case "tool/call":
          begun(id, session)
          break
        case "tool/result": {
          const call = d.message && calls.get(d.message.toolCallId)
          if (call) void report({ ...base(id, session), hook_event_name: "PostToolUse", tool_name: call.name, tool_input: call.input })
          break
        }
        case "assistant/message": {
          begun(id, session)
          const said = words(d.message && d.message.content)
          if (said) remember(last, id, said)
          break
        }
        case "turn/end": {
          const told = turns.get(id) === true
          turns.delete(id)
          const said = last.get(id)
          last.delete(id)
          if (!told) break
          const reason = (d.reason && d.reason.kind) || ""
          if (reason === "aborted" || reason === "blocked") void report({ ...base(id, session), hook_event_name: "Stop", status: "aborted" })
          else if (reason === "error") void report({ ...base(id, session), hook_event_name: "Stop", status: "error", last_assistant_message: (d.reason.error && d.reason.error.message) || said })
          else void report({ ...base(id, session), hook_event_name: "Stop", last_assistant_message: said })
          break
        }
      }
    } catch {}
  })

  // An approval: answered on the island, or handed to DeepSeek Harness's own card (next) when brim gives no answer.
  ctx.on("approval/request", async (req, next) => {
    let input
    try {
      const agent = req.agent
      const id = owner(agent)
      if (!id) return next()
      const call = req.callId ? calls.get(req.callId) : undefined
      const args = { ...(call ? call.input : {}) }
      if (!args.description && req.reason) args.description = req.reason
      input = { ...base(id, agent.session), hook_event_name: "PermissionRequest", tool_name: call ? call.name : req.toolName, tool_input: args }
    } catch {
      return next()
    }
    const out = await hook(input, req.signal)
    if (req.signal && req.signal.aborted) return "cancelled"
    let behavior
    try { behavior = JSON.parse(out).hookSpecificOutput.decision.behavior } catch {}
    if (behavior === "allow") return "allowed-once"
    if (behavior === "deny") return "rejected"
    try {
      return await next()
    } finally {
      // Answered in DeepSeek Harness: the island stops waiting for it.
      void report({ ...input, hook_event_name: "PostToolUse" })
    }
  }, { prepend: true })

  // Questions: answered on the island, or handed to DeepSeek Harness's own card. A question presented as a plan to review
  // or as a permission (intent) is left to the card, which shows what it is about.
  ctx.on("user-questions/request", async (req, next) => {
    let input
    let items
    try {
      items = Array.isArray(req.questions) ? req.questions : []
      const id = owner(req.agent)
      if (!id || items.length === 0 || items.some((q) => q.intent)) return next()
      input = {
        ...base(id, req.agent.session), hook_event_name: "PreToolUse", tool_name: "AskUserQuestion",
        tool_input: { questions: items.map((q) => ({ question: q.question, header: q.header, options: (q.options || []).map((o) => ({ label: o.label, description: o.description })), multiSelect: q.multiSelect === true })) }
      }
    } catch {
      return next()
    }
    const out = await hook(input, req.signal)
    if (req.signal && req.signal.aborted) throw new Error("The question was withdrawn.")
    let answers
    try { answers = JSON.parse(out).hookSpecificOutput.updatedInput.answers } catch {}
    // brim gives each answer by its question's words: the labels picked, joined by ", ", and words typed.
    const batch = answers && typeof answers === "object" ? items.map((q) => {
      const given = answers[q.question]
      if (typeof given !== "string" || given.length === 0) return null
      const labels = (q.options || []).map((o) => o.label)
      if (labels.includes(given)) return { id: q.id, selected: [given] }
      if (q.multiSelect !== true) return { id: q.id, selected: [], custom: given }
      const parts = given.split(", ")
      const typed = parts.filter((part) => !labels.includes(part)).join(", ")
      return { id: q.id, selected: parts.filter((part) => labels.includes(part)), ...(typed ? { custom: typed } : {}) }
    }) : []
    if (batch.length > 0 && batch.every(Boolean)) return { answers: batch }
    try {
      return await next()
    } finally {
      void report({ ...input, hook_event_name: "PostToolUse" })
    }
  }, { prepend: true })
}"#####;
