//! 灵屿快速翻译与代码解释模块（源自 `flyl1u/fly-island` 并扩展 Ollama 本地推理与对照大窗）：
//! - 10 个翻译服务（MyMemory / Google 翻译免密钥 + Ollama 本地模型 + DeepSeek / 火山方舟 / 通义千问 / Kimi / 硅基流动 / OpenAI / 自定义接口）
//! - 25 种语言与自动源文本/代码语种徽标识别（忽略反引号代码、URL 和邮箱）
//! - Windows 凭据管理器按服务隔离保存 API 密钥，绝不落盘明文
//! - 支持「翻译 / 代码解释」双模式、sRGB 校准岛内卡片与独立 Always-On-Top 对照大窗

pub mod chat;
pub mod direction;
pub mod free;
pub mod provider;

use crate::paint::Card;
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_CHARACTERS: usize = 5_000;
const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";

/// 岛内快捷循环切换的常用语言列表（设置页下拉框支持全部 25 种语言）。
const QUICK_LANGS: &[&str] = &["auto", "zh-CN", "en", "ja", "ko", "fr", "de", "es", "ru"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranslationConfig {
    pub provider_id: String,
    pub models: HashMap<String, String>,
    pub custom_base_url: String,
    pub ollama_base_url: String,
    pub source_lang: String,
    pub target_lang: String,
    pub pin_island: bool,
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            provider_id: provider::DEFAULT_PROVIDER_ID.to_string(),
            models: HashMap::new(),
            custom_base_url: String::new(),
            ollama_base_url: DEFAULT_OLLAMA_URL.to_string(),
            source_lang: "auto".to_string(),
            target_lang: "auto".to_string(),
            pin_island: false,
        }
    }
}

impl TranslationConfig {
    fn path() -> PathBuf {
        crate::model::config_dir().join("translation.json")
    }

    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let path = Self::path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(|mut c| {
                if provider::find_provider(Some(&c.provider_id)).is_err() {
                    c.provider_id = provider::DEFAULT_PROVIDER_ID.to_string();
                }
                if c.ollama_base_url.trim().is_empty() {
                    c.ollama_base_url = DEFAULT_OLLAMA_URL.to_string();
                }
                c
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        if let Ok(raw) = serde_json::to_vec_pretty(self) {
            let _ = crate::model::atomic_write(&Self::path(), &raw);
        }
    }
}

#[derive(Default)]
struct RuntimeState {
    config: TranslationConfig,
    mode: chat::TranslationMode,
    input: String,
    output: String,
    error: Option<String>,
    busy: bool,
    request_seq: u64,
    copied_until: Option<Instant>,
    expanded_window_open: bool,
    expanded_focus_pending: bool,
    key_draft: String,
    key_draft_provider: String,
    key_status: Option<(String, bool)>,
    has_key_cache: HashMap<String, bool>,
    ollama_models_cache: Vec<String>,
    ollama_probe_status: Option<(String, bool)>,
    ollama_probing: bool,
}

static STATE: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

fn state() -> &'static Mutex<RuntimeState> {
    STATE.get_or_init(|| {
        let config = TranslationConfig::load();
        Mutex::new(RuntimeState {
            config,
            ..Default::default()
        })
    })
}

pub fn is_island_pinned() -> bool {
    state()
        .lock()
        .map(|s| s.config.pin_island)
        .unwrap_or(false)
}

/// 打开岛内翻译页时：仅当原文为空时填入最新剪贴板文本（fly-island 规范：不覆盖已有原文，不隐式自动发送）。
pub fn on_island_open_with_clipboard(clip: String) {
    let trimmed = clip.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut st) = state().lock() {
        if st.input.trim().is_empty() {
            st.input = trimmed.chars().take(MAX_CHARACTERS).collect();
            st.output.clear();
            st.error = None;
        }
    }
}

/// 当选择「代码解释」且当前为仅支持翻译的免密钥服务时，优先切到已配密钥的大模型或本地 Ollama。
fn ensure_llm_provider_for_explain(cfg: &mut TranslationConfig) {
    let cur_is_llm = provider::find_provider(Some(&cfg.provider_id)).is_ok_and(|p| {
        matches!(
            p.kind,
            provider::ProviderKind::Chat | provider::ProviderKind::Ollama
        )
    });
    if cur_is_llm {
        return;
    }
    let configured_chat = provider::PROVIDERS
        .iter()
        .find(|p| p.kind == provider::ProviderKind::Chat && chat::has_secret(p.id))
        .map(|p| p.id);
    cfg.provider_id = configured_chat.unwrap_or("ollama").to_string();
    cfg.save();
}

/// 外部入口（划词热键 / 命令面板 / AI 气泡）：写入文本、切换模式并立即执行翻译或代码解释。
pub fn open_with_text_and_run(text: String, mode: chat::TranslationMode) {
    let trimmed = text.trim();
    if let Ok(mut st) = state().lock() {
        st.mode = mode;
        if mode == chat::TranslationMode::ExplainCode {
            ensure_llm_provider_for_explain(&mut st.config);
        }
        if trimmed.is_empty() {
            return;
        }
        st.input = trimmed.chars().take(MAX_CHARACTERS).collect();
        st.output.clear();
        st.error = None;
    }
    trigger_translate();
}

pub fn is_expanded_window_open() -> bool {
    state()
        .lock()
        .map(|s| s.expanded_window_open)
        .unwrap_or(false)
}

pub fn trigger_ollama_probe(base_url: String) {
    if cfg!(test) {
        return;
    }
    if let Ok(mut st) = state().lock() {
        if st.ollama_probing {
            return;
        }
        st.ollama_probing = true;
        st.ollama_probe_status = Some(("正在探测本地 Ollama 模型…".to_string(), false));
    }
    std::thread::spawn(move || {
        let res = provider::fetch_ollama_models(Some(&base_url));
        if let Ok(mut st) = state().lock() {
            st.ollama_probing = false;
            match res {
                Ok(models) => {
                    let count = models.len();
                    let cur_model = st
                        .config
                        .models
                        .get("ollama")
                        .map(|s| s.trim())
                        .unwrap_or("");
                    if cur_model.is_empty() {
                        if let Some(first) = models.first() {
                            st.config.models.insert("ollama".to_string(), first.clone());
                            st.config.save();
                        }
                    }
                    st.ollama_models_cache = models;
                    st.ollama_probe_status =
                        Some((format!("已发现 {count} 个本地 Ollama 模型"), false));
                }
                Err(err) => {
                    st.ollama_probe_status = Some((err, true));
                }
            }
        }
    });
}

pub fn trigger_translate() {
    let (seq, text, cfg, mode) = {
        let Ok(mut st) = state().lock() else {
            return;
        };
        let trimmed = st.input.trim().to_string();
        if trimmed.is_empty() {
            st.output.clear();
            st.error = None;
            st.busy = false;
            return;
        }
        if trimmed.chars().count() > MAX_CHARACTERS {
            st.error = Some(format!("单次翻译文本不能超过 {MAX_CHARACTERS} 个字符。"));
            st.busy = false;
            return;
        }
        st.request_seq = st.request_seq.wrapping_add(1);
        st.busy = true;
        st.error = None;
        (st.request_seq, trimmed, st.config.clone(), st.mode)
    };

    std::thread::spawn(move || {
        let result = run_translation(&cfg, &text, mode);
        if let Ok(mut st) = state().lock() {
            if st.request_seq == seq {
                st.busy = false;
                match result {
                    Ok(translated) => {
                        st.output = translated;
                        st.error = None;
                    }
                    Err(err) => {
                        st.error = Some(err);
                    }
                }
            }
        }
    });
}

fn run_translation(
    cfg: &TranslationConfig,
    text: &str,
    mode: chat::TranslationMode,
) -> Result<String, String> {
    let prov = provider::find_provider(Some(&cfg.provider_id))?;
    let dir = format!("{}/{}", cfg.source_lang, cfg.target_lang);
    let (source_code, target_code) =
        direction::languages(&dir, text).ok_or_else(|| "不支持的翻译语言方向。".to_string())?;

    match prov.kind {
        provider::ProviderKind::Google | provider::ProviderKind::MyMemory => {
            if mode == chat::TranslationMode::ExplainCode {
                Err("代码解释需要大模型服务，请切换为「Ollama 本地」或其他大模型。".to_string())
            } else {
                free::translate(prov, text, source_code, target_code)
            }
        }
        provider::ProviderKind::Ollama => {
            let source_name = if source_code == "auto" {
                None
            } else {
                Some(direction::language_name(source_code))
            };
            let target_name = direction::language_name(target_code);
            let model = cfg.models.get(prov.id).map(String::as_str);
            let base = if cfg.ollama_base_url.trim().is_empty() {
                None
            } else {
                Some(cfg.ollama_base_url.as_str())
            };
            chat::translate(prov, base, model, source_name, target_name, text, mode)
        }
        provider::ProviderKind::Chat => {
            let source_name = if source_code == "auto" {
                None
            } else {
                Some(direction::language_name(source_code))
            };
            let target_name = direction::language_name(target_code);
            let model = cfg.models.get(prov.id).map(String::as_str);
            let custom_url = if cfg.custom_base_url.trim().is_empty() {
                None
            } else {
                Some(cfg.custom_base_url.as_str())
            };
            chat::translate(prov, custom_url, model, source_name, target_name, text, mode)
        }
    }
}

fn next_quick_lang(cur: &str, allow_auto: bool) -> String {
    let list: &[&str] = if allow_auto {
        QUICK_LANGS
    } else {
        &QUICK_LANGS[1..]
    };
    let idx = list.iter().position(|&c| c == cur).unwrap_or(0);
    list[(idx + 1) % list.len()].to_string()
}

fn write_clipboard(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_string());
}

/// 岛内翻译页面（对齐 fly-island：中性炭灰表面、双语言栏、原文/译文细分隔线、原位复制反馈）。
/// 圆角按钮：填充与描边使用同一圆角半径，避免胶囊填充与矩形描边产生四角空隙。
fn rounded_pill<'a>(
    c: &Card<'a>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    id: &str,
    base: Color32,
    hover: Color32,
    stroke_col: Color32,
) -> (egui::Response, Card<'a>) {
    let resp = c.hit(x, y, w, h, id).on_hover_cursor(egui::CursorIcon::PointingHand);
    let (ht, pt) = c.hover_t(&resp);
    let k = 1.0 - 0.04 * pt;
    let inner = c.scaled(x + w * 0.5, y + h * 0.5, k);
    inner.fill(x, y, w, h, r, crate::paint::mix(base, hover, ht));
    if stroke_col.a() > 0 {
        inner.stroke(x, y, w, h, r, 0.75, stroke_col);
    }
    (resp, inner)
}

pub fn draw_island_page(c: &crate::paint::Card) {
    use crate::{
        paint::H,
        theme::{self, W},
    };

    let (mut input, output, error, busy, cfg, copied, mode) = {
        let Ok(mut st) = state().lock() else {
            return;
        };
        let copied = st
            .copied_until
            .is_some_and(|until| Instant::now() < until);
        if !copied {
            st.copied_until = None;
        }
        (
            st.input.clone(),
            st.output.clone(),
            st.error.clone(),
            st.busy,
            st.config.clone(),
            copied,
            st.mode,
        )
    };

    if busy || copied {
        c.ui.ctx().request_repaint_after(Duration::from_millis(120));
    }

    let pal = theme::IslandSurfacePalette::dark();
    let tr_emerald = Color32::from_rgb(16, 185, 129);
    let tr_emerald_hi = Color32::from_rgb(52, 211, 153);
    let tr_emerald_hover = Color32::from_rgb(32, 202, 145);

    let left_x = 34.0_f32;
    let total_w = 352.0_f32;
    let bar_y = 8.0_f32;
    let pill_h = 22.0_f32;

    let cap_bg = pal.pill_bg;
    let soft_hover = pal.pill_hover;
    let capsule_border = pal.pill_border;
    let clear_stroke = Color32::TRANSPARENT;

    // 1. 顶部一体化语言切换胶囊 + 模式切换 / 服务商 / 固定胶囊
    let lang_cap_w = 148.0_f32;
    c.fill(left_x, bar_y, lang_cap_w, pill_h, 11.0, cap_bg);
    c.stroke(left_x, bar_y, lang_cap_w, pill_h, 11.0, 0.75, capsule_border);

    let seg_w = 60.0_f32;
    let (src_r, src_c) = rounded_pill(
        c,
        left_x + 2.0,
        bar_y + 2.0,
        seg_w,
        pill_h - 4.0,
        9.0,
        "fly-tr-src",
        cap_bg,
        soft_hover,
        clear_stroke,
    );
    src_c.centered_text(
        left_x + 2.0 + seg_w * 0.5,
        bar_y + pill_h * 0.5,
        direction::display_label(&cfg.source_lang),
        9.0,
        W::Semibold,
        pal.text_primary,
        H::Center,
    );
    if src_r
        .on_hover_text(crate::locale::tx("点击切换源语言（自动识别 / 中 / 英 / 日 / 韩等）"))
        .clicked()
    {
        if let Ok(mut st) = state().lock() {
            st.config.source_lang = next_quick_lang(&st.config.source_lang, true);
            st.config.save();
        }
    }

    // 中间互换按钮
    let swap_x = left_x + 2.0 + seg_w + 2.0;
    let swap_w = 20.0_f32;
    let (swap_r, swap_c) = rounded_pill(
        c,
        swap_x,
        bar_y + 2.0,
        swap_w,
        pill_h - 4.0,
        9.0,
        "fly-tr-swap",
        cap_bg,
        crate::paint::mix(cap_bg, tr_emerald, 0.25),
        clear_stroke,
    );
    swap_c.centered_text(
        swap_x + swap_w * 0.5,
        bar_y + pill_h * 0.5,
        "⇄",
        9.8,
        W::Bold,
        if swap_r.hovered() { tr_emerald_hi } else { pal.text_secondary },
        H::Center,
    );
    if swap_r.on_hover_text(crate::locale::tx("互换源语言与目标语言")).clicked() {
        if let Ok(mut st) = state().lock() {
            let s = st.config.source_lang.clone();
            let t = st.config.target_lang.clone();
            st.config.source_lang = t;
            st.config.target_lang = s;
            st.config.save();
        }
    }

    let tgt_x = swap_x + swap_w + 2.0;
    let (tgt_r, tgt_c) = rounded_pill(
        c,
        tgt_x,
        bar_y + 2.0,
        seg_w,
        pill_h - 4.0,
        9.0,
        "fly-tr-tgt",
        cap_bg,
        soft_hover,
        clear_stroke,
    );
    tgt_c.centered_text(
        tgt_x + seg_w * 0.5,
        bar_y + pill_h * 0.5,
        direction::display_label(&cfg.target_lang),
        9.0,
        W::Semibold,
        pal.text_primary,
        H::Center,
    );
    if tgt_r
        .on_hover_text(crate::locale::tx("点击切换目标语言（自动 / 简体中文 / 英语 / 日语等）"))
        .clicked()
    {
        if let Ok(mut st) = state().lock() {
            st.config.target_lang = next_quick_lang(&st.config.target_lang, true);
            st.config.save();
        }
    }

    // 右侧：固定 + 服务商 + 双模式（翻译 / 代码解释）
    let pin_w = 46.0_f32;
    let pin_x = left_x + total_w - pin_w;
    let pin_base = if cfg.pin_island {
        crate::paint::mix(cap_bg, tr_emerald, 0.28)
    } else {
        cap_bg
    };
    let pin_hov = if cfg.pin_island {
        crate::paint::mix(cap_bg, tr_emerald, 0.40)
    } else {
        soft_hover
    };
    let pin_stroke = if cfg.pin_island {
        crate::paint::mix(capsule_border, tr_emerald, 0.55)
    } else {
        capsule_border
    };
    let (pin_r, pin_c) = rounded_pill(
        c,
        pin_x,
        bar_y,
        pin_w,
        pill_h,
        11.0,
        "fly-tr-pin",
        pin_base,
        pin_hov,
        pin_stroke,
    );
    pin_c.centered_text(
        pin_x + pin_w * 0.5,
        bar_y + pill_h * 0.5,
        if cfg.pin_island { "已固定" } else { "固定" },
        8.4,
        W::Semibold,
        if cfg.pin_island { tr_emerald_hi } else { pal.text_secondary },
        H::Center,
    );
    if pin_r
        .on_hover_text(crate::locale::tx("固定展开状态，鼠标移开时不自动收起"))
        .clicked()
    {
        if let Ok(mut st) = state().lock() {
            st.config.pin_island = !st.config.pin_island;
            st.config.save();
        }
    }

    let prov = provider::find_provider(Some(&cfg.provider_id))
        .unwrap_or_else(|_| &provider::PROVIDERS[0]);
    let prov_w = 84.0_f32;
    let prov_x = pin_x - prov_w - 5.0;
    let (prov_r, prov_c) = rounded_pill(
        c,
        prov_x,
        bar_y,
        prov_w,
        pill_h,
        11.0,
        "fly-tr-prov",
        cap_bg,
        soft_hover,
        capsule_border,
    );
    prov_c.circle(prov_x + 10.0, bar_y + pill_h * 0.5, 2.3, tr_emerald_hi);
    prov_c.centered_text(
        prov_x + 17.5,
        bar_y + pill_h * 0.5,
        prov.name,
        8.4,
        W::Semibold,
        if prov_r.hovered() { pal.text_primary } else { pal.text_secondary },
        H::Left,
    );
    if prov_r.on_hover_text(crate::locale::tx("点击切换翻译 / 大模型服务")).clicked() {
        if let Ok(mut st) = state().lock() {
            let idx = provider::PROVIDERS
                .iter()
                .position(|p| p.id == st.config.provider_id)
                .unwrap_or(0);
            st.config.provider_id =
                provider::PROVIDERS[(idx + 1) % provider::PROVIDERS.len()]
                    .id
                    .to_string();
            st.config.save();
        }
    }

    let is_explain = mode == chat::TranslationMode::ExplainCode;
    let mode_w = 54.0_f32;
    let mode_x = prov_x - mode_w - 5.0;
    let mode_base = if is_explain {
        crate::paint::mix(cap_bg, Color32::from_rgb(56, 189, 248), 0.24)
    } else {
        cap_bg
    };
    let mode_hov = if is_explain {
        crate::paint::mix(cap_bg, Color32::from_rgb(56, 189, 248), 0.36)
    } else {
        soft_hover
    };
    let mode_stroke = if is_explain {
        crate::paint::mix(capsule_border, Color32::from_rgb(56, 189, 248), 0.55)
    } else {
        capsule_border
    };
    let (mode_r, mode_c) = rounded_pill(
        c,
        mode_x,
        bar_y,
        mode_w,
        pill_h,
        11.0,
        "fly-tr-mode",
        mode_base,
        mode_hov,
        mode_stroke,
    );
    mode_c.centered_text(
        mode_x + mode_w * 0.5,
        bar_y + pill_h * 0.5,
        if is_explain { "代码解释" } else { "翻译" },
        8.2,
        W::Semibold,
        if is_explain { Color32::from_rgb(125, 211, 252) } else { pal.text_secondary },
        H::Center,
    );
    if mode_r
        .on_hover_text(crate::locale::tx("切换模式：语言翻译 / 代码与报错解释"))
        .clicked()
    {
        if let Ok(mut st) = state().lock() {
            st.mode = if st.mode == chat::TranslationMode::Translate {
                ensure_llm_provider_for_explain(&mut st.config);
                chat::TranslationMode::ExplainCode
            } else {
                chat::TranslationMode::Translate
            };
        }
    }

    // 2. 双层现代分层卡片区（采用 sRGB 校准炭灰表面与自动语种徽标）
    let in_y = 36.0_f32;
    let in_h = 78.0_f32;
    c.fill(left_x, in_y, total_w, in_h, 11.0, cap_bg);
    c.stroke(left_x, in_y, total_w, in_h, 11.0, 0.75, capsule_border);
    c.centered_text(left_x + 12.0, in_y + 10.0, "原文", 8.2, W::Semibold, pal.text_muted, H::Left);
    if let Some(badge) = direction::detect_source_badge(&input) {
        let bw = 32.0_f32;
        let bx = left_x + 40.0;
        let by = in_y + 4.0;
        let is_code = badge == "代码";
        let badge_bg = if is_code {
            Color32::from_rgb(30, 56, 78)
        } else {
            Color32::from_rgb(24, 62, 50)
        };
        let badge_fg = if is_code {
            Color32::from_rgb(125, 211, 252)
        } else {
            tr_emerald_hi
        };
        c.fill(bx, by, bw, 12.5, 6.0, badge_bg);
        c.centered_text(bx + bw * 0.5, by + 6.25, badge, 7.6, W::Semibold, badge_fg, H::Center);
    }
    let in_meta = if input.trim().is_empty() {
        if is_explain { "Ctrl+Enter 解释".to_string() } else { "Ctrl+Enter 翻译".to_string() }
    } else {
        format!("{} 字", input.chars().count())
    };
    c.centered_text(left_x + total_w - 12.0, in_y + 10.0, &in_meta, 8.0, W::Regular, pal.text_muted, H::Right);

    let input_rect = c.rect(left_x + 10.0, in_y + 18.0, total_w - 20.0, 54.0);
    let mut trigger_now = false;
    {
        let mut ui = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new("fly-tr-input-box"),
            egui::UiBuilder::new()
                .layer_id(c.ui.layer_id())
                .max_rect(input_rect)
                .style(c.ui.style().clone()),
        );
        ui.set_clip_rect(input_rect.intersect(c.painter.clip_rect()));
        ui.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
        ui.visuals_mut().override_text_color = Some(pal.text_primary);

        egui::ScrollArea::vertical()
            .id_salt("fly-tr-in-scroll")
            .max_height(52.0)
            .show(&mut ui, |ui| {
                let hint = if is_explain {
                    "输入或粘贴需要解析的代码或报错堆栈…"
                } else {
                    "输入或粘贴需要翻译的文本…"
                };
                let edit = egui::TextEdit::multiline(&mut input)
                    .frame(false)
                    .desired_width(input_rect.width())
                    .desired_rows(2)
                    .font(c.font(10.8, W::Regular))
                    .hint_text(
                        RichText::new(crate::locale::tx(hint))
                            .color(pal.text_muted),
                    );
                let resp = ui.add(edit);
                if resp.changed() {
                    if let Ok(mut st) = state().lock() {
                        st.input = input.clone();
                    }
                }
                if resp.has_focus()
                    && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
                {
                    trigger_now = true;
                }
            });
    }

    let out_y = 120.0_f32;
    let out_h = 84.0_f32;
    let base_out = pal.card_bg_alt;
    let out_fill = if busy || !output.is_empty() {
        crate::paint::mix(base_out, tr_emerald, 0.12)
    } else {
        base_out
    };
    c.fill(left_x, out_y, total_w, out_h, 11.0, out_fill);
    c.stroke(left_x, out_y, total_w, out_h, 11.0, 0.75, pal.card_border);
    let (out_tag, out_tag_col) = if busy {
        (if is_explain { "正在解析…" } else { "正在翻译…" }, tr_emerald_hi)
    } else if error.is_some() {
        (if is_explain { "解析遇到问题" } else { "翻译遇到问题" }, Color32::from_rgb(248, 138, 138))
    } else {
        (if is_explain { "代码解析" } else { "译文" }, pal.text_muted)
    };
    c.centered_text(left_x + 12.0, out_y + 10.0, out_tag, 8.2, W::Semibold, out_tag_col, H::Left);
    c.centered_text(left_x + total_w - 12.0, out_y + 10.0, prov.name, 8.0, W::Regular, pal.text_muted, H::Right);

    let out_rect = c.rect(left_x + 10.0, out_y + 18.0, total_w - 20.0, 60.0);
    {
        let mut ui = egui::Ui::new(
            c.ui.ctx().clone(),
            egui::Id::new("fly-tr-output-box"),
            egui::UiBuilder::new()
                .layer_id(c.ui.layer_id())
                .max_rect(out_rect)
                .style(c.ui.style().clone()),
        );
        ui.set_clip_rect(out_rect.intersect(c.painter.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt("fly-tr-out-scroll")
            .max_height(58.0)
            .show(&mut ui, |ui| {
                if busy {
                    ui.label(
                        RichText::new(crate::locale::tx(&format!("正在通过 {} 生成结果…", prov.name)))
                            .size(10.8)
                            .color(pal.text_secondary),
                    );
                } else if let Some(ref err) = error {
                    ui.label(
                        RichText::new(err)
                            .size(10.6)
                            .color(Color32::from_rgb(248, 138, 138)),
                    );
                } else if output.is_empty() {
                    let ph = if is_explain {
                        "代码解释与报错原因将在这里呈现"
                    } else {
                        "译文将在这里实时呈现"
                    };
                    ui.label(
                        RichText::new(crate::locale::tx(ph))
                            .size(10.8)
                            .color(pal.text_muted),
                    );
                } else {
                    ui.label(
                        RichText::new(&output)
                            .size(11.2)
                            .color(pal.text_primary),
                    );
                }
            });
    }

    // 3. 底部统一全圆角胶囊操作条：左「粘贴 | 清空」+「展开」对照大窗，右「复制译文」+ 翡翠绿「翻译 / 解释」
    let foot_y = 210.0_f32;
    let btn_h = 23.0_f32;

    let util_cap_w = 96.0_f32;
    c.fill(left_x, foot_y, util_cap_w, btn_h, 11.5, cap_bg);
    c.stroke(left_x, foot_y, util_cap_w, btn_h, 11.5, 0.75, capsule_border);
    c.seg(
        (left_x + util_cap_w * 0.5, foot_y + 6.0),
        (left_x + util_cap_w * 0.5, foot_y + btn_h - 6.0),
        0.8,
        capsule_border,
    );

    let (paste_r, paste_c) = rounded_pill(
        c,
        left_x + 2.0,
        foot_y + 2.0,
        44.0,
        btn_h - 4.0,
        9.5,
        "fly-tr-paste",
        cap_bg,
        soft_hover,
        clear_stroke,
    );
    paste_c.centered_text(left_x + 24.0, foot_y + btn_h * 0.5, "粘贴", 8.8, W::Semibold, pal.text_secondary, H::Center);
    if paste_r.clicked() {
        if let Some(clip) = crate::auralsle_ai_status::plugins::read_win32_clipboard_text() {
            if !clip.trim().is_empty() {
                if let Ok(mut st) = state().lock() {
                    st.input = clip.trim().chars().take(MAX_CHARACTERS).collect();
                    st.error = None;
                }
            }
        }
    }

    let (clear_r, clear_c) = rounded_pill(
        c,
        left_x + 50.0,
        foot_y + 2.0,
        44.0,
        btn_h - 4.0,
        9.5,
        "fly-tr-clear",
        cap_bg,
        soft_hover,
        clear_stroke,
    );
    clear_c.centered_text(left_x + 72.0, foot_y + btn_h * 0.5, "清空", 8.8, W::Semibold, pal.text_muted, H::Center);
    if clear_r.clicked() {
        if let Ok(mut st) = state().lock() {
            st.input.clear();
            st.output.clear();
            st.error = None;
        }
    }

    let exp_w = 50.0_f32;
    let exp_x = left_x + util_cap_w + 6.0;
    let (exp_r, exp_c) = rounded_pill(
        c,
        exp_x,
        foot_y,
        exp_w,
        btn_h,
        11.5,
        "fly-tr-expand",
        cap_bg,
        soft_hover,
        capsule_border,
    );
    exp_c.centered_text(
        exp_x + exp_w * 0.5,
        foot_y + btn_h * 0.5,
        "展开",
        8.8,
        W::Semibold,
        pal.text_secondary,
        H::Center,
    );
    if exp_r
        .on_hover_text(crate::locale::tx("打开独立双栏对照大窗，适合长文阅读与对比"))
        .clicked()
    {
        if let Ok(mut st) = state().lock() {
            st.expanded_window_open = true;
            st.expanded_focus_pending = true;
        }
    }

    // 翡翠绿主「翻译 / 解释」全圆角胶囊
    let go_w = 66.0_f32;
    let go_x = left_x + total_w - go_w;
    let (go_r, go_c) = rounded_pill(
        c,
        go_x,
        foot_y,
        go_w,
        btn_h,
        11.5,
        "fly-tr-go",
        tr_emerald,
        tr_emerald_hover,
        clear_stroke,
    );
    let go_lbl = if busy {
        if is_explain { "解析中" } else { "翻译中" }
    } else if is_explain {
        "解释"
    } else {
        "翻译"
    };
    go_c.centered_text(
        go_x + go_w * 0.5,
        foot_y + btn_h * 0.5,
        go_lbl,
        9.4,
        W::Bold,
        Color32::WHITE,
        H::Center,
    );
    if go_r.clicked() {
        trigger_now = true;
    }

    // 复制译文次胶囊（原位「✓ 已复制」反馈，空结果态柔和退让）
    let copy_w = 70.0_f32;
    let copy_x = go_x - copy_w - 6.0;
    let (copy_base, copy_hov, copy_stroke, copy_fg) = if copied {
        (
            Color32::from_rgb(20, 74, 58),
            Color32::from_rgb(26, 92, 72),
            crate::paint::mix(capsule_border, tr_emerald, 0.55),
            tr_emerald_hi,
        )
    } else if output.is_empty() {
        (pal.card_bg, pal.card_hover, pal.divider, pal.text_muted)
    } else {
        (cap_bg, soft_hover, capsule_border, pal.text_primary)
    };
    let (copy_r, copy_c) = rounded_pill(
        c,
        copy_x,
        foot_y,
        copy_w,
        btn_h,
        11.5,
        "fly-tr-copy",
        copy_base,
        copy_hov,
        copy_stroke,
    );
    copy_c.centered_text(
        copy_x + copy_w * 0.5,
        foot_y + btn_h * 0.5,
        if copied { "✓ 已复制" } else { "复制结果" },
        8.8,
        W::Semibold,
        copy_fg,
        H::Center,
    );
    if copy_r.clicked() && !output.is_empty() {
        write_clipboard(c.ui.ctx(), &output);
        if let Ok(mut st) = state().lock() {
            st.copied_until = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    if trigger_now && !busy {
        trigger_translate();
    }
}

/// 独立置顶双栏对照大窗（「展开」按钮唤醒）：适合长文本、文档与代码堆栈并排对比。
pub fn draw_expanded_window(ctx: &egui::Context, dark: bool) {
    if cfg!(test) {
        return;
    }
    let (is_open, focus, mut input, output, error, busy, cfg, copied, mode) = {
        let Ok(mut st) = state().lock() else {
            return;
        };
        if !st.expanded_window_open {
            return;
        }
        let copied = st
            .copied_until
            .is_some_and(|until| Instant::now() < until);
        if !copied {
            st.copied_until = None;
        }
        let focus = std::mem::take(&mut st.expanded_focus_pending);
        (
            st.expanded_window_open,
            focus,
            st.input.clone(),
            st.output.clone(),
            st.error.clone(),
            st.busy,
            st.config.clone(),
            copied,
            st.mode,
        )
    };
    if !is_open {
        return;
    }

    let pal = crate::theme::IslandSurfacePalette::for_dark(dark);
    let win_bg = if dark {
        Color32::from_rgb(24, 25, 30)
    } else {
        Color32::from_rgb(246, 247, 251)
    };
    let emerald = Color32::from_rgb(16, 185, 129);
    let mut close_now = false;
    let mut trigger_now = false;

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("auralsle-translate-expanded"),
        egui::ViewportBuilder::default()
            .with_title(crate::locale::tx("灵屿翻译与代码解释 · 对照大窗"))
            .with_inner_size([780.0, 468.0])
            .with_min_inner_size([560.0, 340.0])
            .with_always_on_top(),
        |vctx, _| {
            if focus {
                vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            crate::extras::drive_responsive_scroll(vctx);
            if busy || copied {
                vctx.request_repaint_after(Duration::from_millis(120));
            }
            close_now = vctx.input(|i| {
                i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)
            });

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(win_bg).inner_margin(18))
                .show(vctx, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);
                    let prov = provider::find_provider(Some(&cfg.provider_id))
                        .unwrap_or_else(|_| &provider::PROVIDERS[0]);
                    let is_explain = mode == chat::TranslationMode::ExplainCode;

                    // 顶部工具栏
                    ui.horizontal(|ui| {
                        let tr_btn = egui::Button::new(RichText::new(crate::locale::tx("语言翻译")).size(12.0))
                            .fill(if !is_explain { emerald } else { pal.pill_bg })
                            .corner_radius(8.0);
                        if ui.add(tr_btn).clicked() {
                            if let Ok(mut st) = state().lock() {
                                st.mode = chat::TranslationMode::Translate;
                            }
                        }
                        let ex_btn = egui::Button::new(RichText::new(crate::locale::tx("代码解释")).size(12.0))
                            .fill(if is_explain { Color32::from_rgb(14, 165, 233) } else { pal.pill_bg })
                            .corner_radius(8.0);
                        if ui.add(ex_btn).clicked() {
                            if let Ok(mut st) = state().lock() {
                                ensure_llm_provider_for_explain(&mut st.config);
                                st.mode = chat::TranslationMode::ExplainCode;
                            }
                        }

                        ui.separator();
                        if ui
                            .button(crate::locale::tx(direction::display_label(&cfg.source_lang)))
                            .clicked()
                        {
                            if let Ok(mut st) = state().lock() {
                                st.config.source_lang = next_quick_lang(&st.config.source_lang, true);
                                st.config.save();
                            }
                        }
                        if ui.button("⇄").clicked() {
                            if let Ok(mut st) = state().lock() {
                                let s = st.config.source_lang.clone();
                                let t = st.config.target_lang.clone();
                                st.config.source_lang = t;
                                st.config.target_lang = s;
                                st.config.save();
                            }
                        }
                        if ui
                            .button(crate::locale::tx(direction::display_label(&cfg.target_lang)))
                            .clicked()
                        {
                            if let Ok(mut st) = state().lock() {
                                st.config.target_lang = next_quick_lang(&st.config.target_lang, true);
                                st.config.save();
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(crate::locale::tx("关闭")).clicked() {
                                close_now = true;
                            }
                            if ui.button(crate::locale::tx(prov.name)).clicked() {
                                if let Ok(mut st) = state().lock() {
                                    let idx = provider::PROVIDERS
                                        .iter()
                                        .position(|p| p.id == st.config.provider_id)
                                        .unwrap_or(0);
                                    st.config.provider_id =
                                        provider::PROVIDERS[(idx + 1) % provider::PROVIDERS.len()]
                                            .id
                                            .to_string();
                                    st.config.save();
                                }
                            }
                            if let Some(badge) = direction::detect_source_badge(&input) {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(24, 62, 50))
                                    .corner_radius(6.0)
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(badge)
                                                .size(11.0)
                                                .color(Color32::from_rgb(52, 211, 153)),
                                        );
                                    });
                            }
                        });
                    });

                    // 中间双栏对照区
                    let body_h = (ui.available_height() - 42.0).max(160.0);
                    ui.columns(2, |cols| {
                        cols[0].set_min_height(body_h);
                        egui::Frame::new()
                            .fill(pal.card_bg)
                            .stroke(Stroke::new(1.0_f32, pal.card_border))
                            .corner_radius(10.0)
                            .inner_margin(12)
                            .show(&mut cols[0], |ui| {
                                ui.set_min_height(body_h - 24.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(crate::locale::tx("原文 / 代码")).size(12.0).strong().color(pal.text_secondary));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(format!("{} 字", input.chars().count())).size(11.0).color(pal.text_muted));
                                    });
                                });
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("fly-tr-exp-in")
                                    .max_height(body_h - 56.0)
                                    .show(ui, |ui| {
                                        let edit = egui::TextEdit::multiline(&mut input)
                                            .frame(false)
                                            .desired_width(f32::INFINITY)
                                            .desired_rows(12)
                                            .hint_text(crate::locale::tx("在此输入或粘贴长文本、代码或报错日志…"));
                                        let resp = ui.add(edit);
                                        if resp.changed() {
                                            if let Ok(mut st) = state().lock() {
                                                st.input = input.clone();
                                            }
                                        }
                                        if resp.has_focus()
                                            && ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
                                        {
                                            trigger_now = true;
                                        }
                                    });
                            });

                        cols[1].set_min_height(body_h);
                        egui::Frame::new()
                            .fill(pal.card_bg_alt)
                            .stroke(Stroke::new(1.0_f32, pal.card_border))
                            .corner_radius(10.0)
                            .inner_margin(12)
                            .show(&mut cols[1], |ui| {
                                ui.set_min_height(body_h - 24.0);
                                ui.horizontal(|ui| {
                                    let ttl = if is_explain { "代码解析结果" } else { "译文结果" };
                                    ui.label(RichText::new(crate::locale::tx(ttl)).size(12.0).strong().color(pal.text_secondary));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(RichText::new(prov.name).size(11.0).color(pal.text_muted));
                                    });
                                });
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("fly-tr-exp-out")
                                    .max_height(body_h - 56.0)
                                    .show(ui, |ui| {
                                        if busy {
                                            ui.label(RichText::new(crate::locale::tx("正在生成结果…")).size(13.0).color(pal.text_secondary));
                                        } else if let Some(ref err) = error {
                                            ui.label(RichText::new(err).size(12.5).color(Color32::from_rgb(248, 138, 138)));
                                        } else if output.is_empty() {
                                            ui.label(RichText::new(crate::locale::tx("点击右下角或按 Ctrl+Enter 开始")).size(13.0).color(pal.text_muted));
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&output).size(13.2).color(pal.text_primary),
                                                )
                                                .selectable(true)
                                                .wrap(),
                                            );
                                        }
                                    });
                            });
                    });

                    // 底部操作条
                    ui.horizontal(|ui| {
                        if ui.button(crate::locale::tx("粘贴")).clicked() {
                            if let Some(clip) = crate::auralsle_ai_status::plugins::read_win32_clipboard_text() {
                                if !clip.trim().is_empty() {
                                    if let Ok(mut st) = state().lock() {
                                        st.input = clip.trim().chars().take(MAX_CHARACTERS).collect();
                                        st.error = None;
                                    }
                                }
                            }
                        }
                        if ui.button(crate::locale::tx("清空")).clicked() {
                            if let Ok(mut st) = state().lock() {
                                st.input.clear();
                                st.output.clear();
                                st.error = None;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let go_lbl = if busy {
                                "生成中…"
                            } else if is_explain {
                                "开始解释 (Ctrl+Enter)"
                            } else {
                                "开始翻译 (Ctrl+Enter)"
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(crate::locale::tx(go_lbl)).color(Color32::WHITE))
                                        .fill(emerald)
                                        .corner_radius(8.0),
                                )
                                .clicked()
                            {
                                trigger_now = true;
                            }
                            if ui
                                .add_enabled(
                                    !output.is_empty(),
                                    egui::Button::new(crate::locale::tx(if copied { "✓ 已复制" } else { "复制结果" })),
                                )
                                .clicked()
                            {
                                write_clipboard(vctx, &output);
                                if let Ok(mut st) = state().lock() {
                                    st.copied_until = Some(Instant::now() + Duration::from_secs(2));
                                }
                            }
                        });
                    });
                });
        },
    );

    if close_now {
        if let Ok(mut st) = state().lock() {
            st.expanded_window_open = false;
        }
    }
    if trigger_now && !busy {
        trigger_translate();
    }
}

/// 设置 -> 翻译页面（全权采用 fly-island 翻译配置模型与交互）。
pub fn draw_settings_page(ui: &mut egui::Ui) {
    let dark = ui.visuals().dark_mode;
    let dim = if dark {
        Color32::from_gray(165)
    } else {
        Color32::from_gray(105)
    };
    let primary = if dark {
        Color32::WHITE
    } else {
        Color32::from_rgb(24, 28, 36)
    };

    let mut mcfg = crate::auralsle_ai_status::config::get();
    let before_mcfg = mcfg.clone();

    let (mut cfg, mut key_draft, key_status, has_saved_key, ollama_models, ollama_probe, ollama_probing) = {
        let Ok(mut st) = state().lock() else {
            return;
        };
        let pid = st.config.provider_id.clone();
        if st.key_draft_provider != pid {
            st.key_draft.clear();
            st.key_draft_provider = pid.clone();
            st.key_status = None;
        }
        let has_key = *st
            .has_key_cache
            .entry(pid.clone())
            .or_insert_with(|| chat::has_secret(&pid));
        (
            st.config.clone(),
            st.key_draft.clone(),
            st.key_status.clone(),
            has_key,
            st.ollama_models_cache.clone(),
            st.ollama_probe_status.clone(),
            st.ollama_probing,
        )
    };
    let before_cfg = cfg.clone();

    // 1. 基础设置卡片
    crate::extras::settings_label(ui, "岛内翻译");
    crate::extras::settings_card(ui, |ui| {
        crate::extras::setting_row(
            ui,
            "在灵动岛启用「翻译」页面",
            "开启后可在展开岛中切换到翻译页；打开且原文为空时自动填入最新剪贴板文本",
            &mut mcfg.translate_page_visible,
        );
        crate::extras::twinkle_card_break(ui);
        crate::extras::setting_row(
            ui,
            "在翻译页面固定展开状态",
            "开启后鼠标移开岛体也不会自动收起，方便对照阅读与连续翻译",
            &mut cfg.pin_island,
        );
    });

    // 2. 翻译服务与凭据卡片
    let prov = provider::find_provider(Some(&cfg.provider_id))
        .unwrap_or_else(|_| &provider::PROVIDERS[0]);

    crate::extras::settings_label(ui, "翻译服务");
    crate::extras::settings_card(ui, |ui| {
        crate::extras::settings_control_row_right(ui, "当前服务", |ui| {
            if crate::settings_theme::settings_button_sized(
                ui,
                "从 AI 模块复用",
                Vec2::new(112.0, 26.0),
            )
            .on_hover_text(crate::locale::tx("导入「AI」设置中填写的大模型接口、模型名与密钥"))
            .clicked()
            {
                let mapped_id = match mcfg.translate_ai_provider {
                    0 => "deepseek",
                    1 => "openai",
                    2 => "siliconflow",
                    5 => "ollama",
                    _ => "custom",
                };
                cfg.provider_id = mapped_id.to_string();
                let model = mcfg.translate_ai_model.trim();
                if !model.is_empty() {
                    cfg.models.insert(mapped_id.to_string(), model.to_string());
                }
                let url = mcfg.translate_ai_base_url.trim();
                if mapped_id == "ollama" && !url.is_empty() {
                    cfg.ollama_base_url = url.to_string();
                } else if mapped_id == "custom" && !url.is_empty() {
                    cfg.custom_base_url = url.to_string();
                }
                let api_key = mcfg.translate_ai_api_key.trim();
                if mapped_id != "ollama" && !api_key.is_empty() {
                    if chat::save_secret(mapped_id, api_key).is_ok() {
                        if let Ok(mut st) = state().lock() {
                            st.has_key_cache.insert(mapped_id.to_string(), true);
                            st.key_status = Some(("已从 AI 设置同步模型与 API 密钥".into(), false));
                        }
                    }
                } else if let Ok(mut st) = state().lock() {
                    st.key_status = Some(("已同步 AI 模块配置".into(), false));
                }
            }
            egui::ComboBox::from_id_salt("fly-tr-provider-combo")
                .selected_text(crate::locale::tx(prov.name))
                .width(180.0)
                .show_ui(ui, |ui| {
                    for p in provider::PROVIDERS {
                        let suffix = match p.kind {
                            provider::ProviderKind::MyMemory | provider::ProviderKind::Google => {
                                "（免密钥）"
                            }
                            provider::ProviderKind::Ollama => "（本地免密钥）",
                            provider::ProviderKind::Chat => "",
                        };
                        let label = format!("{}{}", crate::locale::tx(p.name), crate::locale::tx(suffix));
                        ui.selectable_value(&mut cfg.provider_id, p.id.to_string(), label);
                    }
                });
        });

        match prov.kind {
            provider::ProviderKind::MyMemory | provider::ProviderKind::Google => {
                crate::extras::twinkle_card_break(ui);
                ui.label(
                    RichText::new(
                        "当前为免密钥服务，无需填写模型与 API 密钥；如遇网络不可达或限流，可随时切换「Ollama 本地」或其他服务。",
                    )
                    .size(11.5)
                    .color(dim),
                );
            }
            provider::ProviderKind::Ollama => {
                crate::extras::twinkle_card_break(ui);
                crate::extras::settings_control_row_right(ui, "Ollama 服务地址", |ui| {
                    if crate::settings_theme::settings_button_sized(
                        ui,
                        if ollama_probing { "探测中…" } else { "探测模型" },
                        Vec2::new(82.0, 26.0),
                    )
                    .clicked()
                    && !ollama_probing
                    {
                        trigger_ollama_probe(cfg.ollama_base_url.clone());
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut cfg.ollama_base_url)
                            .desired_width(210.0)
                            .hint_text(DEFAULT_OLLAMA_URL),
                    );
                });

                crate::extras::twinkle_card_break(ui);
                let model_entry = cfg
                    .models
                    .entry(prov.id.to_string())
                    .or_default();
                let model_hint = prov.default_model.unwrap_or("qwen2.5:7b");
                crate::extras::settings_control_row_right(ui, "本地模型名", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(model_entry)
                            .desired_width(210.0)
                            .hint_text(model_hint),
                    );
                });

                if !ollama_models.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("本机已发现模型：").size(11.5).color(dim));
                        let cur_model = cfg.models.get("ollama").cloned().unwrap_or_default();
                        for m in ollama_models.iter().take(8) {
                            let active = cur_model == *m;
                            let btn = egui::Button::new(RichText::new(m).size(11.0))
                                .fill(if active { Color32::from_rgb(16, 185, 129) } else { Color32::from_gray(if dark { 46 } else { 228 }) })
                                .corner_radius(6.0);
                            if ui.add(btn).clicked() {
                                cfg.models.insert("ollama".to_string(), m.clone());
                            }
                        }
                    });
                }
                if let Some((msg, is_err)) = ollama_probe {
                    ui.add_space(4.0);
                    crate::extras::settings_status(ui, &msg, is_err);
                }
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Ollama 本地运行无需 API 密钥，可直接用于双语翻译与「代码解释」分析。")
                        .size(11.5)
                        .color(dim),
                );
            }
            provider::ProviderKind::Chat => {
                if prov.id == "custom" {
                    crate::extras::twinkle_card_break(ui);
                    crate::extras::settings_control_row_right(ui, "自定义接口地址", |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut cfg.custom_base_url)
                                .desired_width(260.0)
                                .hint_text("https://api.example.com/v1"),
                        );
                    });
                }

                crate::extras::twinkle_card_break(ui);
                let model_entry = cfg
                    .models
                    .entry(prov.id.to_string())
                    .or_default();
                let model_hint = prov.default_model.unwrap_or("填写该服务的模型 ID");
                crate::extras::settings_control_row_right(ui, "模型名称", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(model_entry)
                            .desired_width(240.0)
                            .hint_text(model_hint),
                    );
                });

                crate::extras::twinkle_card_break(ui);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(crate::locale::tx(&format!("{} API 密钥", prov.name)))
                                .size(13.0)
                                .color(primary),
                        );
                        ui.label(
                            RichText::new(if has_saved_key {
                                "已安全保存在 Windows 凭据管理器中"
                            } else {
                                "尚未保存密钥（仅保存在本机 Windows 凭据管理器）"
                            })
                            .size(11.5)
                            .color(if has_saved_key {
                                Color32::from_rgb(74, 210, 130)
                            } else {
                                dim
                            }),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_saved_key
                            && crate::settings_theme::settings_button_sized(
                                ui,
                                "清除密钥",
                                Vec2::new(76.0, 28.0),
                            )
                            .clicked()
                        {
                            let res = chat::delete_secret(prov.id);
                            if let Ok(mut st) = state().lock() {
                                match res {
                                    Ok(()) => {
                                        st.has_key_cache.insert(prov.id.to_string(), false);
                                        st.key_draft.clear();
                                        st.key_status = Some(("已清除密钥".into(), false));
                                    }
                                    Err(e) => {
                                        st.key_status = Some((e, true));
                                    }
                                }
                            }
                        }
                        if crate::settings_theme::settings_button_sized(
                            ui,
                            "保存密钥",
                            Vec2::new(76.0, 28.0),
                        )
                        .clicked()
                        {
                            let res = chat::save_secret(prov.id, &key_draft);
                            if let Ok(mut st) = state().lock() {
                                match res {
                                    Ok(()) => {
                                        let saved = !key_draft.trim().is_empty();
                                        st.has_key_cache.insert(prov.id.to_string(), saved);
                                        st.key_draft.clear();
                                        st.key_status = Some((
                                            if saved {
                                                "密钥已保存到 Windows 凭据管理器".into()
                                            } else {
                                                "已清除密钥".into()
                                            },
                                            false,
                                        ));
                                    }
                                    Err(e) => {
                                        st.key_status = Some((e, true));
                                    }
                                }
                            }
                        }
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut key_draft)
                                .password(true)
                                .desired_width(170.0)
                                .hint_text(if has_saved_key {
                                    "输入新密钥以替换"
                                } else {
                                    "输入 API 密钥"
                                }),
                        );
                        if resp.changed() {
                            if let Ok(mut st) = state().lock() {
                                st.key_draft = key_draft.clone();
                            }
                        }
                    });
                });
            }
        }
        if let Some((msg, is_err)) = key_status {
            ui.add_space(4.0);
            crate::extras::settings_status(ui, &msg, is_err);
        }
    });

    // 3. 默认语言方向卡片
    crate::extras::settings_label(ui, "默认语言方向");
    crate::extras::settings_card(ui, |ui| {
        crate::extras::settings_control_row_right(ui, "源语言", |ui| {
            egui::ComboBox::from_id_salt("fly-tr-src-combo")
                .selected_text(crate::locale::tx(direction::display_label(&cfg.source_lang)))
                .width(150.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cfg.source_lang, "auto".to_string(), crate::locale::tx("自动"));
                    for &(code, _, zh) in direction::LANGUAGES {
                        ui.selectable_value(&mut cfg.source_lang, code.to_string(), crate::locale::tx(zh));
                    }
                });
        });
        crate::extras::twinkle_card_break(ui);
        crate::extras::settings_control_row_right(ui, "目标语言", |ui| {
            egui::ComboBox::from_id_salt("fly-tr-tgt-combo")
                .selected_text(crate::locale::tx(direction::display_label(&cfg.target_lang)))
                .width(150.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cfg.target_lang, "auto".to_string(), crate::locale::tx("自动（中英互译）"));
                    for &(code, _, zh) in direction::LANGUAGES {
                        ui.selectable_value(&mut cfg.target_lang, code.to_string(), crate::locale::tx(zh));
                    }
                });
        });
    });

    // 4. 岛内实时预览卡片
    crate::extras::settings_label(ui, "岛内翻译预览");
    crate::extras::settings_card(ui, |ui| {
        let avail_w = (crate::extras::layout_avail_w(ui) - 8.0).max(180.0);
        let scale_k = ((avail_w - 16.0) / 419.0).clamp(0.46, 1.0);
        let draw_w = 419.0 * scale_k;
        let draw_h = 264.0 * scale_k;
        ui.vertical_centered(|ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, draw_h + 24.0), Sense::hover());
            let backdrop_col = if dark {
                Color32::from_rgb(31, 33, 39)
            } else {
                Color32::from_rgb(233, 237, 245)
            };
            ui.painter().rect_filled(rect, 14.0, backdrop_col);
            let island_r = Rect::from_center_size(rect.center(), Vec2::new(draw_w, draw_h));
            let corner = 24.0 * scale_k;
            ui.painter().rect_filled(
                island_r.translate(Vec2::new(0.0, 5.0 * scale_k)).expand(1.5 * scale_k),
                corner + 1.5 * scale_k,
                if dark { Color32::from_rgb(16, 18, 22) } else { Color32::from_rgb(206, 212, 224) },
            );
            let preview_bg = Color32::from_rgb(24, 26, 32);
            ui.painter().rect_filled(island_r, corner, preview_bg);
            ui.painter().rect_stroke(
                island_r,
                corner,
                Stroke::new(1.0_f32, Color32::from_white_alpha(26)),
                egui::StrokeKind::Inside,
            );
            let mut pcard =
                crate::paint::Card::new(ui, island_r.min, island_r).scaled(0.0, 0.0, scale_k);
            pcard.live = true;
            pcard.text(
                36.0,
                21.5,
                "翻译",
                14.0,
                crate::theme::W::Bold,
                Color32::WHITE,
                crate::paint::H::Left,
            );
            pcard.fill(326.0, 9.5, 60.0, 16.0, 8.0, Color32::from_white_alpha(12));
            pcard.centered_text(
                356.0,
                17.5,
                "实时预览",
                8.2,
                crate::theme::W::Semibold,
                Color32::from_gray(172),
                crate::paint::H::Center,
            );
            let body_card = pcard.shifted(0.0, 22.0);
            draw_island_page(&body_card);
        });
    });

    if cfg != before_cfg {
        cfg.save();
        if let Ok(mut st) = state().lock() {
            st.config = cfg;
        }
    }
    if mcfg != before_mcfg {
        crate::auralsle_ai_status::config::update(|c| {
            c.translate_page_visible = mcfg.translate_page_visible;
        });
    }
}
