//! 全权移植自 `flyl1u/fly-island` 的翻译模块：
//! - 9 个翻译服务（MyMemory / Google 翻译免密钥 + DeepSeek / 火山方舟 / 通义千问 / Kimi / 硅基流动 / OpenAI / 自定义接口）
//! - 25 种语言与自动中英方向判定（忽略反引号代码、URL 和邮箱）
//! - Windows 凭据管理器按服务隔离保存 API 密钥，绝不落盘明文
//! - 中性炭灰岛内翻译面板（双语言栏、原文/译文分隔线、空内容可粘贴剪贴板、原位复制反馈）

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

/// 岛内快捷循环切换的常用语言列表（设置页下拉框支持全部 25 种语言）。
const QUICK_LANGS: &[&str] = &["auto", "zh-CN", "en", "ja", "ko", "fr", "de", "es", "ru"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TranslationConfig {
    pub provider_id: String,
    pub models: HashMap<String, String>,
    pub custom_base_url: String,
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
    input: String,
    output: String,
    error: Option<String>,
    busy: bool,
    request_seq: u64,
    copied_until: Option<Instant>,
    key_draft: String,
    key_draft_provider: String,
    key_status: Option<(String, bool)>,
    has_key_cache: HashMap<String, bool>,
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

pub fn trigger_translate() {
    let (seq, text, cfg) = {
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
        (st.request_seq, trimmed, st.config.clone())
    };

    std::thread::spawn(move || {
        let result = run_translation(&cfg, &text);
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

fn run_translation(cfg: &TranslationConfig, text: &str) -> Result<String, String> {
    let prov = provider::find_provider(Some(&cfg.provider_id))?;
    let dir = format!("{}/{}", cfg.source_lang, cfg.target_lang);
    let (source_code, target_code) =
        direction::languages(&dir, text).ok_or_else(|| "不支持的翻译语言方向。".to_string())?;

    match prov.kind {
        provider::ProviderKind::Google | provider::ProviderKind::MyMemory => {
            free::translate(prov, text, source_code, target_code)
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
            chat::translate(prov, custom_url, model, source_name, target_name, text)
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
    let resp = c.hit(x, y, w, h, id);
    let (ht, pt) = c.hover_t(&resp);
    let k = 1.0 - 0.05 * pt;
    let inner = c.scaled(x + w * 0.5, y + h * 0.5, k);
    inner.fill(x, y, w, h, r, crate::paint::mix(base, hover, ht));
    inner.stroke(x, y, w, h, r, 0.8, stroke_col);
    (resp, inner)
}

pub fn draw_island_page(c: &crate::paint::Card) {
    use crate::{
        paint::H,
        theme::{self, W},
    };

    let (mut input, output, error, busy, cfg, copied) = {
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
        )
    };

    if busy || copied {
        c.ui.ctx().request_repaint_after(Duration::from_millis(120));
    }

    let left_x = 34.0_f32;
    let total_w = 352.0_f32;
    let bar_y = 14.0_f32;
    let pill_h = 21.0_f32;

    let neutral_fill = Color32::from_white_alpha(16);
    let neutral_hover = Color32::from_white_alpha(26);
    let neutral_stroke = Color32::from_white_alpha(28);

    // 1. 顶部双语言选择栏：[源语言 ∨]  ⇄  [目标语言 ∨]   [服务名]  [固定]
    let src_w = 64.0_f32;
    let (src_r, src_c) = rounded_pill(
        c,
        left_x,
        bar_y,
        src_w,
        pill_h,
        7.0,
        "fly-tr-src",
        neutral_fill,
        neutral_hover,
        neutral_stroke,
    );
    src_c.text(
        left_x + src_w * 0.5,
        bar_y + 14.2,
        direction::display_label(&cfg.source_lang),
        9.4,
        W::Semibold,
        theme::WHITE,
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

    // 双向互换按钮 ⇄
    let swap_x = left_x + src_w + 4.0;
    let swap_w = 22.0_f32;
    let swap_r = c.hit(swap_x, bar_y, swap_w, pill_h, "fly-tr-swap");
    c.text(
        swap_x + swap_w * 0.5,
        bar_y + 14.2,
        "⇄",
        10.5,
        W::Bold,
        if swap_r.hovered() {
            theme::WHITE
        } else {
            theme::GRAY
        },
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

    // 目标语言胶囊
    let tgt_x = swap_x + swap_w + 4.0;
    let tgt_w = 64.0_f32;
    let (tgt_r, tgt_c) = rounded_pill(
        c,
        tgt_x,
        bar_y,
        tgt_w,
        pill_h,
        7.0,
        "fly-tr-tgt",
        neutral_fill,
        neutral_hover,
        neutral_stroke,
    );
    tgt_c.text(
        tgt_x + tgt_w * 0.5,
        bar_y + 14.2,
        direction::display_label(&cfg.target_lang),
        9.4,
        W::Semibold,
        theme::WHITE,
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

    // 右侧：服务商切换 + 固定岛体按钮（中性浅灰风格）
    let pin_w = 48.0_f32;
    let pin_x = left_x + total_w - pin_w;
    let (pin_r, pin_c) = rounded_pill(
        c,
        pin_x,
        bar_y,
        pin_w,
        pill_h,
        7.0,
        "fly-tr-pin",
        if cfg.pin_island {
            Color32::from_white_alpha(44)
        } else {
            neutral_fill
        },
        neutral_hover,
        neutral_stroke,
    );
    pin_c.text(
        pin_x + pin_w * 0.5,
        bar_y + 14.2,
        if cfg.pin_island { "已固定" } else { "固定" },
        8.8,
        W::Semibold,
        if cfg.pin_island {
            theme::WHITE
        } else {
            Color32::from_gray(205)
        },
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
    let prov_w = 78.0_f32;
    let prov_x = pin_x - prov_w - 6.0;
    let prov_r = c.hit(prov_x, bar_y, prov_w, pill_h, "fly-tr-prov");
    c.text(
        prov_x + prov_w - 2.0,
        bar_y + 14.2,
        prov.name,
        9.2,
        W::Semibold,
        if prov_r.hovered() {
            theme::WHITE
        } else {
            Color32::from_gray(185)
        },
        H::Right,
    );
    if prov_r.on_hover_text(crate::locale::tx("点击切换翻译服务")).clicked() {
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

    // 2. 主卡片区域（中性炭灰底板，上下分别为原文与译文，中间细分隔线）
    let box_y = 43.0_f32;
    let box_h = 178.0_f32;
    c.fill(
        left_x,
        box_y,
        total_w,
        box_h,
        10.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 10),
    );
    c.stroke(
        left_x,
        box_y,
        total_w,
        box_h,
        10.0,
        0.8,
        Color32::from_white_alpha(20),
    );

    let div_y = box_y + 82.0;
    c.seg(
        (left_x + 10.0, div_y),
        (left_x + total_w - 10.0, div_y),
        0.8,
        Color32::from_white_alpha(22),
    );

    // 上半区：原文输入（TextEdit）
    let input_rect = c.rect(left_x + 8.0, box_y + 6.0, total_w - 16.0, 70.0);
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
        ui.visuals_mut().override_text_color = Some(theme::WHITE);

        egui::ScrollArea::vertical()
            .id_salt("fly-tr-in-scroll")
            .max_height(68.0)
            .show(&mut ui, |ui| {
                let edit = egui::TextEdit::multiline(&mut input)
                    .frame(false)
                    .desired_width(input_rect.width())
                    .desired_rows(3)
                    .font(c.font(11.0, W::Regular))
                    .hint_text(
                        RichText::new(crate::locale::tx("输入要翻译的文本（Ctrl+Enter 翻译）"))
                            .color(Color32::from_gray(135)),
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

    // 下半区：译文 / 状态 / 错误显示
    let out_rect = c.rect(left_x + 10.0, div_y + 6.0, total_w - 20.0, 84.0);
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
            .max_height(82.0)
            .show(&mut ui, |ui| {
                if busy {
                    ui.label(
                        RichText::new(crate::locale::tx(&format!("正在通过 {} 翻译…", prov.name)))
                            .size(11.0)
                            .color(Color32::from_gray(175)),
                    );
                } else if let Some(ref err) = error {
                    ui.label(
                        RichText::new(err)
                            .size(10.8)
                            .color(Color32::from_rgb(248, 138, 138)),
                    );
                } else if output.is_empty() {
                    ui.label(
                        RichText::new(crate::locale::tx("译文将显示在这里"))
                            .size(11.0)
                            .color(Color32::from_gray(125)),
                    );
                } else {
                    ui.label(
                        RichText::new(&output)
                            .size(11.2)
                            .color(Color32::from_gray(242)),
                    );
                }
            });
    }

    // 3. 底部操作栏：左侧「粘贴」「清空」，右侧「复制译文」「翻译」
    let foot_y = box_y + box_h + 7.0;
    let btn_h = 22.0_f32;

    // 粘贴按钮
    let (paste_r, paste_c) = rounded_pill(
        c,
        left_x,
        foot_y,
        48.0,
        btn_h,
        6.0,
        "fly-tr-paste",
        neutral_fill,
        neutral_hover,
        neutral_stroke,
    );
    paste_c.text(
        left_x + 24.0,
        foot_y + 14.5,
        "粘贴",
        9.4,
        W::Semibold,
        Color32::from_gray(215),
        H::Center,
    );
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

    // 清空按钮
    let clear_x = left_x + 54.0;
    let (clear_r, clear_c) = rounded_pill(
        c,
        clear_x,
        foot_y,
        48.0,
        btn_h,
        6.0,
        "fly-tr-clear",
        neutral_fill,
        neutral_hover,
        neutral_stroke,
    );
    clear_c.text(
        clear_x + 24.0,
        foot_y + 14.5,
        "清空",
        9.4,
        W::Semibold,
        Color32::from_gray(195),
        H::Center,
    );
    if clear_r.clicked() {
        if let Ok(mut st) = state().lock() {
            st.input.clear();
            st.output.clear();
            st.error = None;
        }
    }

    // 翻译主按钮（浅灰中性主按钮，对齐 fly-island 视觉）
    let go_w = 62.0_f32;
    let go_x = left_x + total_w - go_w;
    let (go_r, go_c) = rounded_pill(
        c,
        go_x,
        foot_y,
        go_w,
        btn_h,
        6.0,
        "fly-tr-go",
        Color32::from_white_alpha(46),
        Color32::from_white_alpha(64),
        Color32::from_white_alpha(52),
    );
    go_c.text(
        go_x + go_w * 0.5,
        foot_y + 14.5,
        if busy { "翻译中" } else { "翻译" },
        9.6,
        W::Bold,
        theme::WHITE,
        H::Center,
    );
    if go_r.clicked() {
        trigger_now = true;
    }

    // 复制译文按钮（原位反馈「已复制」）
    let copy_w = 66.0_f32;
    let copy_x = go_x - copy_w - 6.0;
    let (copy_r, copy_c) = rounded_pill(
        c,
        copy_x,
        foot_y,
        copy_w,
        btn_h,
        6.0,
        "fly-tr-copy",
        neutral_fill,
        neutral_hover,
        neutral_stroke,
    );
    copy_c.text(
        copy_x + copy_w * 0.5,
        foot_y + 14.5,
        if copied { "已复制" } else { "复制译文" },
        9.4,
        W::Semibold,
        if copied {
            theme::WHITE
        } else if output.is_empty() {
            Color32::from_gray(120)
        } else {
            Color32::from_gray(220)
        },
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

    let (mut cfg, mut key_draft, key_status, has_saved_key) = {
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
            egui::ComboBox::from_id_salt("fly-tr-provider-combo")
                .selected_text(crate::locale::tx(prov.name))
                .width(180.0)
                .show_ui(ui, |ui| {
                    for p in provider::PROVIDERS {
                        let suffix = match p.kind {
                            provider::ProviderKind::MyMemory | provider::ProviderKind::Google => {
                                "（免密钥）"
                            }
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
                        "当前为免密钥服务，无需填写模型与 API 密钥；如遇网络不可达或限流，可随时切换到其他服务。",
                    )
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
                if let Some((msg, is_err)) = key_status {
                    ui.add_space(4.0);
                    crate::extras::settings_status(ui, &msg, is_err);
                }
            }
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
        let scale_k = ((avail_w - 8.0) / 419.0).clamp(0.46, 1.0);
        let draw_w = 419.0 * scale_k;
        let draw_h = 278.0 * scale_k;
        ui.vertical_centered(|ui| {
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, draw_h + 10.0), Sense::hover());
            let island_r = Rect::from_center_size(rect.center(), Vec2::new(draw_w, draw_h));
            let preview_bg = if dark {
                Color32::from_rgb(28, 29, 32)
            } else {
                Color32::from_rgb(38, 40, 44)
            };
            ui.painter()
                .rect_filled(island_r, 22.0 * scale_k, preview_bg);
            ui.painter().rect_stroke(
                island_r,
                22.0 * scale_k,
                Stroke::new(1.0_f32, Color32::from_white_alpha(32)),
                egui::StrokeKind::Inside,
            );
            let mut pcard =
                crate::paint::Card::new(ui, island_r.min, island_r).scaled(0.0, 0.0, scale_k);
            pcard.live = true;
            pcard.text(
                38.0,
                22.5,
                "翻译",
                14.5,
                crate::theme::W::Bold,
                Color32::WHITE,
                crate::paint::H::Left,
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
