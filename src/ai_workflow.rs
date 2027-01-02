//! AI 助手文件拖入分析与通知/邮件动作提炼工作流：
//! - 优先调用本地 Ollama 推理（低延迟 4s 连接超时），失败且允许回落时自动选用已配密钥云端大模型
//! - 64 KB 头尾智能截断读取文本文档/日志/代码，安全防止大文件卡顿与爆窗
//! - Fluent 浮窗展示摘要、待办列表与日程卡片，一键加入本机待办或日程

use crate::translation::provider::{find_provider, ProviderKind, PROVIDERS};
use crate::translation::{chat, TranslationConfig};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const MAX_PREVIEW_BYTES: usize = 64 * 1024;
const HEAD_BYTES: usize = 44 * 1024;
const TAIL_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedEvent {
    pub title: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub end_time: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiWorkflowResult {
    pub source_title: String,
    pub summary: String,
    pub todos: Vec<String>,
    pub events: Vec<ExtractedEvent>,
    pub provider_used: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiResultAction {
    CopySummary(String),
    AddTodo(String),
    AddEvent(ExtractedEvent),
}

#[derive(Default)]
struct WorkflowUiState {
    open: bool,
    busy: bool,
    title: String,
    error: Option<String>,
    result: Option<AiWorkflowResult>,
}

static WORKFLOW_STATE: OnceLock<Mutex<WorkflowUiState>> = OnceLock::new();

fn state() -> &'static Mutex<WorkflowUiState> {
    WORKFLOW_STATE.get_or_init(|| Mutex::new(WorkflowUiState::default()))
}

pub fn is_busy() -> bool {
    state().lock().map(|s| s.busy).unwrap_or(false)
}

fn is_supported_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "markdown"
            | "log"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "csv"
            | "xml"
            | "html"
            | "htm"
            | "ini"
            | "cfg"
            | "conf"
            | "rs"
            | "py"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "c"
            | "cpp"
            | "cc"
            | "h"
            | "hpp"
            | "java"
            | "go"
            | "sh"
            | "ps1"
            | "sql"
            | "bat"
            | "cmd"
    )
}

/// 以 64 KB 头尾截断方式安全读取文件预览；二进制文件返回可读元信息说明。
pub fn read_file_smart_preview(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("文件不存在：{}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let meta = std::fs::metadata(path).map_err(|e| format!("读取文件信息失败：{e}"))?;
    let size = meta.len();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");

    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
        if let Ok(text) = crate::ocr::recognize_png_file(path) {
            let clean = text.trim();
            if !clean.is_empty() {
                return Ok(format!("[图片 OCR 提取文字 · {name}]\n{clean}"));
            }
        }
        return Ok(format!(
            "[图片文件] 名称：{name} · 大小：{size} 字节（未提取到文字）"
        ));
    }
    if !is_supported_text_ext(&ext) && size > 256 * 1024 {
        return Ok(format!(
            "[文件元信息] 名称：{name} · 类型：.{ext} · 大小：{size} 字节（非纯文本大文件，已跳过字节读取）"
        ));
    }

    let raw = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    if raw.iter().take(4096).filter(|&&b| b == 0).count() > 8 {
        return Ok(format!(
            "[二进制文件] 名称：{name} · 大小：{size} 字节（请使用文本或日志/代码文件获得逐行摘要）"
        ));
    }
    if raw.len() <= MAX_PREVIEW_BYTES {
        return Ok(String::from_utf8_lossy(&raw).to_string());
    }

    let head = String::from_utf8_lossy(&raw[..HEAD_BYTES.min(raw.len())]);
    let tail_start = raw.len().saturating_sub(TAIL_BYTES);
    let tail = String::from_utf8_lossy(&raw[tail_start..]);
    let omitted = raw.len().saturating_sub(HEAD_BYTES + TAIL_BYTES);
    Ok(format!(
        "{head}\n\n... [文件较大 ({} 字节)，已省略中间 {omitted} 字节以聚焦关键上下文] ...\n\n{tail}",
        raw.len()
    ))
}

#[derive(Deserialize)]
struct RawWorkflowJson {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    todos: Vec<String>,
    #[serde(default)]
    events: Vec<ExtractedEvent>,
}

/// 解析大模型输出的 JSON（兼容 Markdown ```json 围栏或纯文本降级摘要）。
pub fn parse_ai_workflow_json(
    raw: &str,
    source_title: &str,
    provider_used: &str,
) -> AiWorkflowResult {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```JSON"))
        .or_else(|| trimmed.strip_prefix("```"))
        .map(str::trim)
        .and_then(|s| s.strip_suffix("```").map(str::trim))
        .unwrap_or(trimmed);

    let json_candidate = if let (Some(l), Some(r)) = (stripped.find('{'), stripped.rfind('}')) {
        if r >= l {
            &stripped[l..=r]
        } else {
            stripped
        }
    } else {
        stripped
    };

    if let Ok(parsed) = serde_json::from_str::<RawWorkflowJson>(json_candidate) {
        let summary = parsed
            .summary
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| stripped.to_string());
        let todos = parsed
            .todos
            .into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        let events = parsed
            .events
            .into_iter()
            .filter(|e| !e.title.trim().is_empty())
            .collect();
        return AiWorkflowResult {
            source_title: source_title.to_string(),
            summary,
            todos,
            events,
            provider_used: provider_used.to_string(),
        };
    }

    AiWorkflowResult {
        source_title: source_title.to_string(),
        summary: stripped.to_string(),
        todos: Vec::new(),
        events: Vec::new(),
        provider_used: provider_used.to_string(),
    }
}

fn call_ollama_then_optional_cloud(
    system_prompt: &str,
    user_prompt: &str,
) -> Result<(String, String), String> {
    let tcfg = TranslationConfig::load();
    let allow_cloud = crate::auralsle_ai_status::config::get().ai_workflow_cloud_fallback;

    let mut last_err = String::new();
    if let Ok(ollama) = find_provider(Some("ollama")) {
        let model_override = tcfg.models.get("ollama").map(String::as_str);
        match chat::complete_custom_prompt(
            ollama,
            Some(tcfg.ollama_base_url.as_str()),
            model_override,
            system_prompt,
            user_prompt,
            4,
            45,
        ) {
            Ok(out) => return Ok((out, ollama.name.to_string())),
            Err(e) => last_err = e,
        }
    }

    if allow_cloud {
        for p in PROVIDERS.iter().filter(|p| p.kind == ProviderKind::Chat && chat::has_secret(p.id)) {
            let model_override = tcfg.models.get(p.id).map(String::as_str);
            let custom_url = (p.id == "custom").then_some(tcfg.custom_base_url.as_str());
            match chat::complete_custom_prompt(
                p,
                custom_url,
                model_override,
                system_prompt,
                user_prompt,
                8,
                30,
            ) {
                Ok(out) => return Ok((out, p.name.to_string())),
                Err(e) => last_err = e,
            }
        }
    }

    if last_err.is_empty() {
        Err("本地 Ollama 未启动且未配置云端大模型 API 密钥".to_string())
    } else {
        Err(last_err)
    }
}

const SYSTEM_EXTRACT_PROMPT: &str = concat!(
    "你是灵屿 AI 工作流助手。请阅读用户提供的文本、日志、代码或通知/邮件正文，用简体中文严格输出如下 JSON（不要附加任何多余解释）：\n",
    "{\"summary\":\"30~120字核心结论与重点\",\"todos\":[\"可执行待办事项1\"],\"events\":[{\"title\":\"日程标题\",\"date\":\"YYYY-MM-DD或空\",\"start_time\":\"HH:MM或空\",\"end_time\":\"HH:MM或空\",\"location\":\"地点或会议室\"}]}"
);

/// 后台分析拖到 AI 仔身上的文件内容并弹窗展示结果。
pub fn trigger_file_analysis(paths: Vec<PathBuf>, ctx: egui::Context) {
    if cfg!(test) || paths.is_empty() {
        return;
    }
    let title = if paths.len() == 1 {
        paths[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("文件分析")
            .to_string()
    } else {
        format!("{} 个文件联合分析", paths.len())
    };
    {
        let Ok(mut st) = state().lock() else {
            return;
        };
        st.open = true;
        st.busy = true;
        st.title = title.clone();
        st.error = None;
        st.result = None;
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let mut combined = String::new();
        for p in paths.iter().take(4) {
            let label = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            match read_file_smart_preview(p) {
                Ok(text) => {
                    combined.push_str(&format!("=== 文件：{label} ===\n{text}\n\n"));
                }
                Err(e) => {
                    combined.push_str(&format!("=== 文件：{label} ===\n[读取失败] {e}\n\n"));
                }
            }
        }
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let prompt = format!("当前日期：{today}\n\n{combined}");
        let res = call_ollama_then_optional_cloud(SYSTEM_EXTRACT_PROMPT, &prompt)
            .map(|(raw, provider)| parse_ai_workflow_json(&raw, &title, &provider));
        if let Ok(mut st) = state().lock() {
            st.busy = false;
            match res {
                Ok(r) => st.result = Some(r),
                Err(e) => st.error = Some(e),
            }
        }
        ctx.request_repaint();
    });
}

/// 后台提炼单条通知或邮件正文中的摘要、待办与日程。
pub fn trigger_message_extract(source_title: String, body: String, ctx: egui::Context) {
    if cfg!(test) {
        return;
    }
    {
        let Ok(mut st) = state().lock() else {
            return;
        };
        st.open = true;
        st.busy = true;
        st.title = source_title.clone();
        st.error = None;
        st.result = None;
    }
    ctx.request_repaint();

    std::thread::spawn(move || {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let prompt = format!("当前日期：{today}\n来源标题：{source_title}\n\n正文：\n{body}");
        let res = call_ollama_then_optional_cloud(SYSTEM_EXTRACT_PROMPT, &prompt)
            .map(|(raw, provider)| parse_ai_workflow_json(&raw, &source_title, &provider));
        if let Ok(mut st) = state().lock() {
            st.busy = false;
            match res {
                Ok(r) => st.result = Some(r),
                Err(e) => st.error = Some(e),
            }
        }
        ctx.request_repaint();
    });
}

/// 绘制 Fluent 风格 Always-On-Top AI 分析/提炼结果浮窗，并返回用户点击的动作。
pub fn draw_result_window(ctx: &egui::Context, dark: bool) -> Vec<AiResultAction> {
    if cfg!(test) {
        return Vec::new();
    }
    let (open, busy, title, error, result) = {
        let Ok(st) = state().lock() else {
            return Vec::new();
        };
        if !st.open {
            return Vec::new();
        }
        (
            st.open,
            st.busy,
            st.title.clone(),
            st.error.clone(),
            st.result.clone(),
        )
    };
    if !open {
        return Vec::new();
    }

    let pal = crate::theme::IslandSurfacePalette::for_dark(dark);
    let win_bg = if dark {
        Color32::from_rgb(24, 26, 33)
    } else {
        Color32::from_rgb(248, 249, 253)
    };
    let accent = crate::auralsle_ai_status::plugins::active_accent_color();
    let mut should_close = false;
    let mut actions = Vec::new();

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("auralsle-ai-workflow-result"),
        egui::ViewportBuilder::default()
            .with_title(crate::locale::tx("灵屿 AI 智能提炼"))
            .with_inner_size(Vec2::new(470.0, 380.0))
            .with_min_inner_size([380.0, 240.0])
            .with_decorations(true)
            .with_always_on_top(),
        |vctx, _| {
            vctx.input(|i| {
                if i.viewport().close_requested() || i.key_pressed(egui::Key::Escape) {
                    should_close = true;
                }
            });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(win_bg).inner_margin(egui::Margin::same(16)))
                .show(vctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("✨ {}", title))
                                .size(15.0)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(crate::locale::tx("关闭")).clicked() {
                                should_close = true;
                            }
                            if let Some(ref r) = result {
                                ui.label(
                                    RichText::new(&r.provider_used)
                                        .size(11.0)
                                        .color(accent),
                                );
                            }
                        });
                    });
                    ui.add_space(8.0);

                    if busy {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.spinner();
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(crate::locale::tx("正在优先调用本地 Ollama 提炼摘要、待办与日程…"))
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                        });
                        vctx.request_repaint_after(std::time::Duration::from_millis(80));
                        return;
                    }

                    if let Some(ref err) = error {
                        egui::Frame::new()
                            .fill(pal.card_bg)
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(239, 68, 68)))
                            .corner_radius(10.0)
                            .inner_margin(egui::Margin::same(12))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("分析失败：{err}"))
                                        .size(12.5)
                                        .color(Color32::from_rgb(248, 113, 113)),
                                );
                            });
                        return;
                    }

                    if let Some(ref r) = result {
                        egui::ScrollArea::vertical().max_height(310.0).show(ui, |ui| {
                            egui::Frame::new()
                                .fill(pal.card_bg)
                                .stroke(Stroke::new(1.0_f32, pal.card_border))
                                .corner_radius(10.0)
                                .inner_margin(egui::Margin::same(12))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(crate::locale::tx("核心摘要")).size(12.5).strong().color(accent));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button(crate::locale::tx("复制摘要")).clicked() {
                                                actions.push(AiResultAction::CopySummary(r.summary.clone()));
                                            }
                                        });
                                    });
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(&r.summary).size(12.5).color(pal.text_primary));
                                });

                            if !r.todos.is_empty() {
                                ui.add_space(8.0);
                                egui::Frame::new()
                                    .fill(pal.card_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.card_border))
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(crate::locale::tx("提炼待办事项")).size(12.5).strong().color(pal.text_primary));
                                        ui.add_space(4.0);
                                        for todo in &r.todos {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(format!("• {todo}")).size(12.0).color(pal.text_secondary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.small_button(crate::locale::tx("＋ 加入待办")).clicked() {
                                                        actions.push(AiResultAction::AddTodo(todo.clone()));
                                                    }
                                                });
                                            });
                                        }
                                    });
                            }

                            if !r.events.is_empty() {
                                ui.add_space(8.0);
                                egui::Frame::new()
                                    .fill(pal.card_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.card_border))
                                    .corner_radius(10.0)
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(crate::locale::tx("识别潜在日程")).size(12.5).strong().color(pal.text_primary));
                                        ui.add_space(4.0);
                                        for ev in &r.events {
                                            let meta = [
                                                ev.date.as_deref().unwrap_or(""),
                                                ev.start_time.as_deref().unwrap_or(""),
                                                ev.location.as_deref().unwrap_or(""),
                                            ]
                                            .into_iter()
                                            .filter(|s| !s.is_empty())
                                            .collect::<Vec<_>>()
                                            .join(" · ");
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.label(RichText::new(&ev.title).size(12.0).strong().color(pal.text_primary));
                                                    if !meta.is_empty() {
                                                        ui.label(RichText::new(meta).size(10.5).color(pal.text_muted));
                                                    }
                                                });
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if ui.small_button(crate::locale::tx("＋ 加入日程")).clicked() {
                                                        actions.push(AiResultAction::AddEvent(ev.clone()));
                                                    }
                                                });
                                            });
                                        }
                                    });
                            }
                        });
                    }
                });
        },
    );

    if should_close {
        if let Ok(mut st) = state().lock() {
            st.open = false;
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_file_smart_preview_truncates_head_and_tail() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("auralsle-ai-preview-{}.log", std::process::id()));
        let mut big = "HEAD_MARKER\n".to_string();
        big.push_str(&"X".repeat(90 * 1024));
        big.push_str("\nTAIL_MARKER");
        std::fs::write(&path, big.as_bytes()).unwrap();
        let preview = read_file_smart_preview(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(preview.contains("HEAD_MARKER"));
        assert!(preview.contains("TAIL_MARKER"));
        assert!(preview.contains("已省略中间"));
        assert!(preview.len() < big.len());
    }

    #[test]
    fn parse_ai_workflow_json_handles_fences_and_plain_fallback() {
        let fenced = "```json\n{\"summary\":\"明天下午评审\",\"todos\":[\"准备 PPT\"],\"events\":[{\"title\":\"架构评审\",\"date\":\"2026-12-24\",\"start_time\":\"14:00\"}]}\n```";
        let res = parse_ai_workflow_json(fenced, "note.md", "Ollama");
        assert_eq!(res.summary, "明天下午评审");
        assert_eq!(res.todos, vec!["准备 PPT".to_string()]);
        assert_eq!(res.events.len(), 1);
        assert_eq!(res.events[0].title, "架构评审");

        let plain = parse_ai_workflow_json("这是一段纯文本结论", "msg", "DeepSeek");
        assert_eq!(plain.summary, "这是一段纯文本结论");
        assert!(plain.todos.is_empty());
        assert!(plain.events.is_empty());
    }

    #[test]
    fn read_file_smart_preview_handles_missing_image_cleanly() {
        let missing = std::env::temp_dir().join("auralsle-nonexistent-m4.png");
        assert!(read_file_smart_preview(&missing).is_err());
        let fake_img = std::env::temp_dir().join(format!("auralsle-m4-img-{}.png", std::process::id()));
        std::fs::write(&fake_img, b"not-a-real-png").unwrap();
        let res = read_file_smart_preview(&fake_img).unwrap();
        let _ = std::fs::remove_file(&fake_img);
        assert!(res.contains("[图片文件]"));
    }
}
