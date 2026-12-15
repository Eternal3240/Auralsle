//! 移植自 fly-island (`src-tauri/src/translation/provider.rs`)：
//! 9 个预设翻译服务（MyMemory / Google 翻译免密钥 + 7 个 OpenAI 兼容大模型服务）。

use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProviderKind {
    /// OpenAI 兼容 `/chat/completions` 接口（需要 API 密钥与模型名）。
    Chat,
    /// Google 翻译免密钥公共接口。
    Google,
    /// MyMemory 免密钥接口（每日免费额度）。
    MyMemory,
}

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ProviderKind,
    base_url: Option<&'static str>,
    pub default_model: Option<&'static str>,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "mymemory",
        name: "MyMemory",
        kind: ProviderKind::MyMemory,
        base_url: None,
        default_model: None,
    },
    Provider {
        id: "google",
        name: "Google 翻译",
        kind: ProviderKind::Google,
        base_url: None,
        default_model: None,
    },
    Provider {
        id: "deepseek",
        name: "DeepSeek",
        kind: ProviderKind::Chat,
        base_url: Some("https://api.deepseek.com"),
        default_model: Some("deepseek-flash"),
    },
    Provider {
        id: "volcengine",
        name: "火山方舟",
        kind: ProviderKind::Chat,
        base_url: Some("https://ark.cn-beijing.volces.com/api/v3"),
        default_model: None,
    },
    Provider {
        id: "dashscope",
        name: "通义千问",
        kind: ProviderKind::Chat,
        base_url: Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
        default_model: None,
    },
    Provider {
        id: "moonshot",
        name: "Kimi",
        kind: ProviderKind::Chat,
        base_url: Some("https://api.moonshot.cn/v1"),
        default_model: None,
    },
    Provider {
        id: "siliconflow",
        name: "硅基流动",
        kind: ProviderKind::Chat,
        base_url: Some("https://api.siliconflow.cn/v1"),
        default_model: None,
    },
    Provider {
        id: "openai",
        name: "OpenAI",
        kind: ProviderKind::Chat,
        base_url: Some("https://api.openai.com/v1"),
        default_model: None,
    },
    Provider {
        id: "custom",
        name: "自定义接口",
        kind: ProviderKind::Chat,
        base_url: None,
        default_model: None,
    },
];

/// fly-island 默认翻译服务为免密钥 MyMemory。
pub const DEFAULT_PROVIDER_ID: &str = "mymemory";

const MAX_BASE_URL_LENGTH: usize = 500;
const MAX_MODEL_LENGTH: usize = 200;

pub fn find_provider(id: Option<&str>) -> Result<&'static Provider, String> {
    let id = id.unwrap_or(DEFAULT_PROVIDER_ID);
    PROVIDERS
        .iter()
        .find(|provider| provider.id == id)
        .ok_or_else(|| format!("不支持的翻译服务：{id}"))
}

pub fn completions_url(
    provider: &Provider,
    custom_base_url: Option<&str>,
) -> Result<Url, String> {
    let base = match provider.base_url {
        Some(base) => base.to_string(),
        None => validate_custom_base_url(custom_base_url.unwrap_or_default())?,
    };
    let base = base.trim_end_matches('/');
    let endpoint = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    };
    Url::parse(&endpoint).map_err(|error| format!("接口地址无效：{error}"))
}

fn validate_custom_base_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("请填写自定义接口地址。".to_string());
    }
    if raw.len() > MAX_BASE_URL_LENGTH {
        return Err("接口地址过长。".to_string());
    }
    let url = Url::parse(raw)
        .map_err(|_| "接口地址无效，请填写完整的 https:// 地址。".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("接口地址中不能包含用户名或密码，密钥请填在密钥栏。".to_string());
    }
    let is_local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" => {}
        "http" if is_local => {}
        _ => return Err("接口地址必须使用 https（本机地址可用 http）。".to_string()),
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("接口地址不能带查询参数。".to_string());
    }
    Ok(url.to_string())
}

pub fn resolve_model(provider: &Provider, model: Option<&str>) -> Result<String, String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    if provider.id == "deepseek"
        && model.is_some_and(|name| {
            name.eq_ignore_ascii_case("DeepSeek-V4.1-Flash")
                || name.eq_ignore_ascii_case("DeepSeek-V4.1-Flash-1017")
        })
    {
        return Ok("deepseek-flash".into());
    }
    match model.or(provider.default_model) {
        Some(model) if model.chars().count() <= MAX_MODEL_LENGTH => Ok(model.to_string()),
        Some(_) => Err("模型名称过长。".to_string()),
        None => Err(format!("请先在翻译设置中填写{}的模型名称。", provider.name)),
    }
}

pub fn parse_completion(
    provider: &Provider,
    result: &serde_json::Value,
) -> Result<String, String> {
    let name = provider.name;
    let choice = result
        .get("choices")
        .and_then(|choices| choices.get(0))
        .ok_or_else(|| format!("{name} 未返回译文。"))?;
    match choice.get("finish_reason").and_then(|value| value.as_str()) {
        None | Some("stop") => {}
        Some("length") => return Err(format!("{name} 未完成翻译，请重试或缩短文本。")),
        Some(reason) => return Err(format!("{name} 未完成翻译（{reason}）。")),
    }
    let output = choice
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(|content| content.as_str())
        .unwrap_or_default()
        .trim();
    if output.is_empty() {
        return Err(format!("{name} 未返回译文。"));
    }
    Ok(output.to_string())
}
