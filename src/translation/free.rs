//! 移植自 fly-island (`src-tauri/src/translation/free.rs`)：
//! 免密钥翻译服务（Google 翻译 GTX POST 表单 + MyMemory 480 字节自然断句分片）。

use super::provider::{Provider, ProviderKind};
use std::time::Duration;
use url::Url;

const GOOGLE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
const MYMEMORY_ENDPOINT: &str = "https://api.mymemory.translated.net/get";
/// MyMemory 单次查询限制 500 UTF-8 字节，预留 20 字节安全边界。
pub const MYMEMORY_CHUNK: usize = 480;

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .timeout_write(Duration::from_secs(10))
        .build()
}

pub fn translate(
    provider: &Provider,
    text: &str,
    source: &str,
    target: &str,
) -> Result<String, String> {
    let missing = || format!("{} 未返回译文。", provider.name);
    let agent = http_agent();
    match provider.kind {
        ProviderKind::Google => google(&agent, provider.name, text, source, target)?
            .ok_or_else(missing),
        ProviderKind::MyMemory => {
            let mut output = String::new();
            for piece in split_chunks(text, MYMEMORY_CHUNK) {
                let part = mymemory(&agent, provider.name, &piece, source, target)?
                    .ok_or_else(missing)?;
                output.push_str(&part);
            }
            Ok(output.trim().to_string())
        }
        ProviderKind::Chat | ProviderKind::Ollama => {
            Err(format!("{} 请走大模型对话接口。", provider.name))
        }
    }
}

fn transport_error(name: &str, error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, _) => {
            format!("{name} 返回 HTTP {code}，可能请求过于频繁，请稍后重试或换一个翻译服务。")
        }
        ureq::Error::Transport(_) => {
            format!("无法连接 {name}，当前网络可能无法访问该服务，请稍后重试或换一个翻译服务。")
        }
    }
}

fn google(
    agent: &ureq::Agent,
    name: &str,
    text: &str,
    source: &str,
    target: &str,
) -> Result<Option<String>, String> {
    let url = Url::parse_with_params(
        GOOGLE_ENDPOINT,
        [("client", "gtx"), ("sl", source), ("tl", target), ("dt", "t")],
    )
    .map_err(|error| error.to_string())?;
    let body = Url::parse_with_params("http://localhost/", [("q", text)])
        .map_err(|error| error.to_string())?
        .query()
        .unwrap_or_default()
        .to_string();

    let resp = agent
        .post(url.as_str())
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_string(&body)
        .map_err(|e| transport_error(name, e))?;

    let raw = resp
        .into_string()
        .map_err(|e| format!("无法读取 {name} 结果：{e}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("无法读取 {name} 结果：{e}"))?;
    Ok(parse_google(&value))
}

fn parse_google(value: &serde_json::Value) -> Option<String> {
    let output: String = value
        .get(0)
        .and_then(|segments| segments.as_array())
        .map(|segments| {
            segments
                .iter()
                .filter_map(|segment| segment.get(0)?.as_str())
                .collect()
        })
        .unwrap_or_default();
    let output = output.trim();
    (!output.is_empty()).then(|| output.to_string())
}

fn mymemory(
    agent: &ureq::Agent,
    name: &str,
    text: &str,
    source: &str,
    target: &str,
) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(Some(text.to_string()));
    }
    let pair_source = if source == "auto" { "autodetect" } else { source };
    let pair = format!("{pair_source}|{target}");
    let url = Url::parse_with_params(MYMEMORY_ENDPOINT, [("q", text), ("langpair", pair.as_str())])
        .map_err(|error| error.to_string())?;

    let resp = agent
        .get(url.as_str())
        .call()
        .map_err(|e| transport_error(name, e))?;

    let raw = resp
        .into_string()
        .map_err(|e| format!("无法读取 {name} 结果：{e}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("无法读取 {name} 结果：{e}"))?;

    if source == "auto"
        && value["responseDetails"].as_str() == Some("PLEASE SELECT TWO DISTINCT LANGUAGES")
    {
        return Ok(Some(text.to_owned()));
    }
    parse_mymemory(name, &value).map(|translated| {
        translated.map(|translated| {
            let trailing: String = text
                .chars()
                .rev()
                .take_while(|c| c.is_whitespace())
                .collect();
            format!("{translated}{}", trailing.chars().rev().collect::<String>())
        })
    })
}

fn parse_mymemory(name: &str, value: &serde_json::Value) -> Result<Option<String>, String> {
    if value.get("quotaFinished").and_then(|q| q.as_bool()) == Some(true) {
        return Err(format!("{name} 今日免费额度已用完，请明天再试或换一个翻译服务。"));
    }
    let status = value.get("responseStatus");
    let ok = status.and_then(|s| s.as_i64()) == Some(200)
        || status.and_then(|s| s.as_str()) == Some("200");
    let translated = value
        .get("responseData")
        .and_then(|data| data.get("translatedText"))
        .and_then(|text| text.as_str())
        .unwrap_or_default()
        .trim();
    if !ok {
        let details = value
            .get("responseDetails")
            .and_then(|d| d.as_str())
            .unwrap_or_default();
        return Err(if details.is_empty() {
            format!("{name} 未返回译文。")
        } else {
            format!("{name} 未返回译文：{details}")
        });
    }
    Ok((!translated.is_empty()).then(|| translated.to_string()))
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// 按换行 -> 句末标点 -> 空格/逗号的自然边界把文本切分为不超过 `limit` 字节的片段。
fn split_chunks(text: &str, limit: usize) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while rest.len() > limit {
        let end = floor_char_boundary(rest, limit);
        let window = &rest[..end];
        let cut = [
            (|c: char| c == '\n') as fn(char) -> bool,
            |c: char| ".!?。！？；;".contains(c),
            |c: char| c.is_whitespace() || "，,".contains(c),
        ]
        .iter()
        .find_map(|is_break| {
            window
                .char_indices()
                .rev()
                .find(|&(at, c)| at > limit / 4 && is_break(c))
                .map(|(at, c)| at + c.len_utf8())
        })
        .unwrap_or(end);
        pieces.push(rest[..cut].to_owned());
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        pieces.push(rest.to_owned());
    }
    pieces
}
