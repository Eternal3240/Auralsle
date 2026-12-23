//! 灵屿 AuraIsle 的多语言支持，在窗口和托盘线程间共享。
//! 内置简中、繁中、英语、日语、韩语五套语言包，并支持在配置目录 `locales/<lang>.json` 覆盖或扩展译文。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    Auto,
    #[default]
    Chinese,
    TraditionalChinese,
    English,
    Japanese,
    Korean,
}

impl Language {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Chinese,
        Self::TraditionalChinese,
        Self::English,
        Self::Japanese,
        Self::Korean,
    ];

    /// 检测操作系统界面语言，返回具体语言（永不返回 `Auto`）。
    pub fn detect_system() -> Self {
        #[cfg(windows)]
        {
            extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            let lang_id = unsafe { GetUserDefaultUILanguage() };
            let primary = lang_id & 0x03ff;
            let sub = lang_id >> 10;
            return match primary {
                0x04 => match sub {
                    0x01 | 0x03 | 0x05 => Self::TraditionalChinese,
                    _ => Self::Chinese,
                },
                0x11 => Self::Japanese,
                0x12 => Self::Korean,
                0x09 => Self::English,
                _ => Self::English,
            };
        }
        #[cfg(not(windows))]
        {
            for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
                if let Ok(raw) = std::env::var(var) {
                    let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
                    if norm.is_empty() || norm == "c" || norm == "posix" {
                        continue;
                    }
                    if norm.starts_with("zh-tw")
                        || norm.starts_with("zh-hk")
                        || norm.starts_with("zh-mo")
                        || norm.starts_with("zh-hant")
                    {
                        return Self::TraditionalChinese;
                    }
                    if norm.starts_with("zh") {
                        return Self::Chinese;
                    }
                    if norm.starts_with("ja") {
                        return Self::Japanese;
                    }
                    if norm.starts_with("ko") {
                        return Self::Korean;
                    }
                    if norm.starts_with("en") {
                        return Self::English;
                    }
                }
            }
            Self::Chinese
        }
    }

    /// 将 `Auto` 解析为实际生效语言；其他语言原样返回。
    pub fn resolve(self) -> Self {
        match self {
            Self::Auto => Self::detect_system(),
            other => other,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Chinese => "zh-CN",
            Self::TraditionalChinese => "zh-TW",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "跟随系统",
            Self::Chinese => "简体中文",
            Self::TraditionalChinese => "繁體中文",
            Self::English => "English",
            Self::Japanese => "日本語",
            Self::Korean => "한국어",
        }
    }

    pub fn bcp47(self) -> &'static str {
        match self.resolve() {
            Self::Chinese | Self::Auto => "zh-CN",
            Self::TraditionalChinese => "zh-TW",
            Self::English => "en-US",
            Self::Japanese => "ja-JP",
            Self::Korean => "ko-KR",
        }
    }

    pub fn qweather_lang(self) -> &'static str {
        match self.resolve() {
            Self::Chinese | Self::Auto => "zh",
            Self::TraditionalChinese => "zh-hant",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    pub fn open_meteo_lang(self) -> &'static str {
        match self.resolve() {
            Self::Chinese | Self::TraditionalChinese | Self::Auto => "zh",
            Self::English => "en",
            Self::Japanese => "ja",
            Self::Korean => "ko",
        }
    }

    pub(crate) fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" | "system" | "default" => Self::Auto,
            "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" => Self::TraditionalChinese,
            "en" | "en-us" | "en-gb" => Self::English,
            "ja" | "ja-jp" | "jp" => Self::Japanese,
            "ko" | "ko-kr" | "kr" => Self::Korean,
            _ => Self::Chinese,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::Chinese => 0,
            Self::TraditionalChinese => 1,
            Self::English => 2,
            Self::Japanese => 3,
            Self::Korean => 4,
            Self::Auto => 5,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::TraditionalChinese,
            2 => Self::English,
            3 => Self::Japanese,
            4 => Self::Korean,
            5 => Self::Auto,
            _ => Self::Chinese,
        }
    }
}

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(not(test))]
static CURRENT: AtomicU8 = AtomicU8::new(0);

// 界面测试可并行运行，语言切换只影响当前测试。
#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub fn set(language: Language) {
    let raw = language.to_u8();
    #[cfg(not(test))]
    CURRENT.store(raw, Ordering::Relaxed);
    #[cfg(test)]
    CURRENT.set(raw);
}

pub fn current() -> Language {
    #[cfg(not(test))]
    return Language::from_u8(CURRENT.load(Ordering::Relaxed)).resolve();
    #[cfg(test)]
    Language::from_u8(CURRENT.get()).resolve()
}

pub fn is_english() -> bool {
    current() == Language::English
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

fn load_pack(embedded: &str, key: &str) -> HashMap<String, String> {
#[cfg_attr(test, allow(unused_mut))]
    let mut map: HashMap<String, String> = serde_json::from_str(embedded).unwrap_or_default();
    #[cfg(not(test))]
    {
        let override_path = crate::model::config_dir().join("locales").join(format!("{key}.json"));
        if let Ok(text) = std::fs::read_to_string(override_path) {
            if let Ok(extra) = serde_json::from_str::<HashMap<String, String>>(&text) {
                map.extend(extra);
            }
        }
    }
    #[cfg(test)]
    let _ = key;
    map
}

fn pack(language: Language) -> &'static HashMap<String, String> {
    static ZH_CN: OnceLock<HashMap<String, String>> = OnceLock::new();
    static ZH_TW: OnceLock<HashMap<String, String>> = OnceLock::new();
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    static JA: OnceLock<HashMap<String, String>> = OnceLock::new();
    static KO: OnceLock<HashMap<String, String>> = OnceLock::new();
    match language.resolve() {
        Language::Chinese | Language::Auto => ZH_CN.get_or_init(|| load_pack(include_str!("../locales/zh-CN.json"), "zh-CN")),
        Language::TraditionalChinese => ZH_TW.get_or_init(|| load_pack(include_str!("../locales/zh-TW.json"), "zh-TW")),
        Language::English => EN.get_or_init(|| load_pack(include_str!("../locales/en.json"), "en")),
        Language::Japanese => JA.get_or_init(|| load_pack(include_str!("../locales/ja.json"), "ja")),
        Language::Korean => KO.get_or_init(|| load_pack(include_str!("../locales/ko.json"), "ko")),
    }
}

/// 按键查表获取当前语言的译文，缺失时按语言回退链回退，最终返回原键。
pub fn t(key: &'static str) -> &'static str {
    let lang = current();
    if let Some(v) = pack(lang).get(key) {
        return v.as_str();
    }
    let fallbacks: &[Language] = match lang {
        Language::Chinese | Language::Auto => &[],
        Language::TraditionalChinese => &[Language::Chinese, Language::English],
        Language::English => &[Language::Chinese],
        Language::Japanese | Language::Korean => &[Language::English, Language::Chinese],
    };
    for &fb in fallbacks {
        if let Some(v) = pack(fb).get(key) {
            return v.as_str();
        }
    }
    key
}

/// 带命名占位符（`{name}`）的多语言格式化。
pub fn tf(key: &'static str, args: &[(&str, &str)]) -> String {
    let mut out = t(key).to_owned();
    for (name, value) in args {
        let placeholder = format!("{{{name}}}");
        out = out.replace(&placeholder, value);
    }
    out
}

/// 兼容现有 `tr!("中文", "English")` 宏：自动从五语语言包查表，未收录时平滑回退。
pub fn translate_literal(chinese: &'static str, english: &'static str) -> &'static str {
    match current() {
        Language::Chinese | Language::Auto => pack(Language::Chinese).get(chinese).map(String::as_str).unwrap_or(chinese),
        Language::TraditionalChinese => pack(Language::TraditionalChinese).get(chinese).map(String::as_str).unwrap_or(chinese),
        Language::English => pack(Language::English).get(chinese).map(String::as_str).unwrap_or(english),
        Language::Japanese => pack(Language::Japanese).get(chinese).map(String::as_str).unwrap_or(english),
        Language::Korean => pack(Language::Korean).get(chinese).map(String::as_str).unwrap_or(english),
    }
}

fn lookup_exact(lang: Language, text: &str) -> Option<&'static str> {
    pack(lang).get(text).map(String::as_str)
}

fn translate_dynamic_pattern(text: &str, lang: Language) -> Option<String> {
    if let Some((md, wd_ch)) = text.split_once(" 周") {
        if let Some((m_str, d_rest)) = md.split_once('月') {
            if let Some(d_str) = d_rest.strip_suffix('日') {
                if let (Ok(m), Ok(d)) = (m_str.parse::<usize>(), d_str.parse::<usize>()) {
                    if (1..=12).contains(&m) && (1..=31).contains(&d) {
                        let (en_m, en_w, ja_w, ko_w) = (
                            ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m],
                            match wd_ch { "一" => "Mon", "二" => "Tue", "三" => "Wed", "四" => "Thu", "五" => "Fri", "六" => "Sat", "日" => "Sun", _ => wd_ch },
                            match wd_ch { "一" => "月", "二" => "火", "三" => "水", "四" => "木", "五" => "金", "六" => "土", "日" => "日", _ => wd_ch },
                            match wd_ch { "一" => "월", "二" => "화", "三" => "수", "四" => "목", "五" => "금", "六" => "토", "日" => "일", _ => wd_ch },
                        );
                        return Some(match lang {
                            Language::TraditionalChinese => format!("{m}月{d}日 週{wd_ch}"),
                            Language::English => format!("{en_m} {d}, {en_w}"),
                            Language::Japanese => format!("{m}月{d}日 ({ja_w})"),
                            Language::Korean => format!("{m}월 {d}일 ({ko_w})"),
                            Language::Chinese | Language::Auto => text.to_owned(),
                        });
                    }
                }
            }
        }
    }
    if let Some(n) = text.strip_suffix(" 块屏幕可调") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 塊螢幕可調"),
            Language::English => format!("{n} adjustable"),
            Language::Japanese => format!("{n} 台調整可"),
            Language::Korean => format!("{n}대 조절 가능"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some((a, b_rest)) = text.split_once(" 台设备 · ") {
        if let Some(b) = b_rest.strip_suffix(" 台可调") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{a} 台裝置 · {b} 台可調"),
                Language::English => format!("{a} displays · {b} adj."),
                Language::Japanese => format!("{a} 台 · {b} 台調整可"),
                Language::Korean => format!("{a}대 · {b}대 조절 가능"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("已收纳 ") {
        if let Some(n) = rest.strip_suffix(" 个文件 · 支持拖入/拖出") {
            return Some(match lang {
                Language::TraditionalChinese => format!("已收納 {n} 個檔案 · 支援拖入/拖出"),
                Language::English => if n == "1" {
                    "1 file · Drag in/out".to_owned()
                } else {
                    format!("{n} files · Drag in/out")
                },
                Language::Japanese => format!("{n} 件保管中 · D&D対応"),
                Language::Korean => format!("{n}개 파일 · 드래그 지원"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("共 ") {
        if let Some(n) = rest.strip_suffix(" 条") {
            return Some(match lang {
                Language::TraditionalChinese => format!("共 {n} 條"),
                Language::English => if n == "1" { "1 item".to_owned() } else { format!("{n} items") },
                Language::Japanese => format!("{n} 件"),
                Language::Korean => format!("{n}개"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 天") {
        if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 天"),
                Language::English => if n == "1" { "1 day".to_owned() } else { format!("{n} days") },
                Language::Japanese => format!("{n} 日"),
                Language::Korean => format!("{n}일"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 门课") {
        if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 門課"),
                Language::English => if n == "1" { "1 course".to_owned() } else { format!("{n} courses") },
                Language::Japanese => format!("{n} 科目"),
                Language::Korean => format!("{n}과목"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 节课") {
        if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 節課"),
                Language::English => if n == "1" { "1 class".to_owned() } else { format!("{n} classes") },
                Language::Japanese => format!("{n} コマ"),
                Language::Korean => format!("{n}교시"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("首节 第") {
        if let Some(n) = rest.strip_suffix("节起") {
            return Some(match lang {
                Language::TraditionalChinese => format!("首節 第{n}節起"),
                Language::English => format!("Starts P{n}"),
                Language::Japanese => format!("初回 第{n}限〜"),
                Language::Korean => format!("첫 수업 {n}교시부터"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("本周共 ") {
        if let Some(n) = rest.strip_suffix(" 门课") {
            return Some(match lang {
                Language::TraditionalChinese => format!("本週共 {n} 門課"),
                Language::English => format!("{n} courses this week"),
                Language::Japanese => format!("今週 {n} 科目"),
                Language::Korean => format!("이번 주 {n}과목"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("已检测到 ") {
        if let Some((a, b_rest)) = rest.split_once(" 台显示设备（") {
            if let Some(b) = b_rest.strip_suffix(" 台支持亮度调节）") {
                return Some(match lang {
                    Language::TraditionalChinese => format!("已偵測到 {a} 台顯示裝置（{b} 台支援亮度調節）"),
                    Language::English => if a == "1" {
                        format!("1 display detected ({b} supports brightness)")
                    } else {
                        format!("{a} displays detected ({b} support brightness)")
                    },
                    Language::Japanese => format!("{a} 台のディスプレイを検出（{b} 台が輝度調整に対応）"),
                    Language::Korean => format!("디스플레이 {a}대 감지됨({b}대 밝기 조절 지원)"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(n) = text.strip_suffix(" 个待处理") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 個待處理"),
            Language::English => format!("{n} pending"),
            Language::Japanese => format!("{n} 件待機中"),
            Language::Korean => format!("{n}건 대기 중"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 个运行中") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 個執行中"),
            Language::English => format!("{n} running"),
            Language::Japanese => format!("{n} 件実行中"),
            Language::Korean => format!("{n}건 실행 중"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("工作状态 · ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("工作狀態 · {n}"),
            Language::English => format!("Status · {n}"),
            Language::Japanese => format!("稼働状況 · {n}"),
            Language::Korean => format!("작업 상태 · {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix("% 剩余") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n}% 剩餘"),
            Language::English => format!("{n}% left"),
            Language::Japanese => format!("残り {n}%"),
            Language::Korean => format!("{n}% 남음"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix("% 已用") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n}% 已用"),
            Language::English => format!("{n}% used"),
            Language::Japanese => format!("{n}% 使用済み"),
            Language::Korean => format!("{n}% 사용됨"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("峰值 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("峰值 {n}"),
            Language::English => format!("Peak {n}"),
            Language::Japanese => format!("ピーク {n}"),
            Language::Korean => format!("최대 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("活动 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("活動 {n}"),
            Language::English => format!("Active {n}"),
            Language::Japanese => format!("アクティブ {n}"),
            Language::Korean => format!("활성 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("已等待 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("已等待 {rest}"),
            Language::English => format!("Waiting {rest}"),
            Language::Japanese => format!("待機中 {rest}"),
            Language::Korean => format!("대기 중 {rest}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("已运行 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("已執行 {rest}"),
            Language::English => format!("Running {rest}"),
            Language::Japanese => format!("実行中 {rest}"),
            Language::Korean => format!("실행 중 {rest}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("用时 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("用時 {rest}"),
            Language::English => format!("Took {rest}"),
            Language::Japanese => format!("所要 {rest}"),
            Language::Korean => format!("소요 {rest}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("发现新版本 ") {
        if let Some(ver) = rest.strip_suffix(" · 查看更新") {
            return Some(match lang {
                Language::TraditionalChinese => format!("發現新版本 {ver} · 檢視更新"),
                Language::English => format!("New version {ver} · View update"),
                Language::Japanese => format!("新バージョン {ver} · 更新を見る"),
                Language::Korean => format!("새 버전 {ver} · 업데이트 보기"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(pct) = text.strip_prefix("正在下载更新 · ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("正在下載更新 · {pct}"),
            Language::English => format!("Downloading update · {pct}"),
            Language::Japanese => format!("アップデートをダウンロード中 · {pct}"),
            Language::Korean => format!("업데이트 다운로드 중 · {pct}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("显示上次结果，本机 ") {
        if let Some(sec) = rest.strip_suffix(" 秒后可重新检查。") {
            return Some(match lang {
                Language::TraditionalChinese => format!("顯示上次結果，本機 {sec} 秒後可重新檢查。"),
                Language::English => format!("Showing last result. Retry in {sec}s."),
                Language::Japanese => format!("前回の結果を表示中。{sec} 秒後に再確認できます。"),
                Language::Korean => format!("이전 결과를 표시 중입니다. {sec}초 후 다시 확인할 수 있습니다."),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(val) = text.strip_prefix("当前电量 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("目前電量 {val}"),
            Language::English => format!("Battery {val}"),
            Language::Japanese => format!("バッテリー残量 {val}"),
            Language::Korean => format!("현재 배터리 {val}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(val) = text.strip_prefix("更新于 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("更新於 {val}"),
            Language::English => format!("Updated {val}"),
            Language::Japanese => format!("更新: {val}"),
            Language::Korean => format!("업데이트: {val}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 分钟") {
        if n.trim().bytes().all(|b| b.is_ascii_digit()) {
            let n = n.trim();
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 分鐘"),
                Language::English => format!("{n} min"),
                Language::Japanese => format!("{n} 分"),
                Language::Korean => format!("{n}분"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 秒") {
        if n.trim().bytes().all(|b| b.is_ascii_digit()) {
            let n = n.trim();
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 秒"),
                Language::English => format!("{n}s"),
                Language::Japanese => format!("{n} 秒"),
                Language::Korean => format!("{n}초"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 小时") {
        if n.trim().bytes().all(|b| b.is_ascii_digit()) {
            let n = n.trim();
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 小時"),
                Language::English => format!("{n}h"),
                Language::Japanese => format!("{n} 時間"),
                Language::Korean => format!("{n}시간"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("已连接 ") {
        if let Some(n) = rest.strip_suffix(" 台显示设备") {
            return Some(match lang {
                Language::TraditionalChinese => format!("已連線 {n} 台顯示器"),
                Language::English => {
                    if n.trim() == "1" {
                        "1 display connected".to_owned()
                    } else {
                        format!("{n} displays connected")
                    }
                }
                Language::Japanese => format!("{n} 台のディスプレイを接続中"),
                Language::Korean => format!("디스플레이 {n}대 연결됨"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("清空（") {
        if let Some(n) = rest.strip_suffix(" 条）") {
            return Some(match lang {
                Language::TraditionalChinese => format!("清空（{n} 則）"),
                Language::English => format!("Clear ({n})"),
                Language::Japanese => format!("すべて消去（{n} 件）"),
                Language::Korean => format!("지우기 ({n}개)"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 条") {
        if !n.is_empty() && n.trim().bytes().all(|b| b.is_ascii_digit()) {
            let n = n.trim();
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 則"),
                Language::English => format!("{n} items"),
                Language::Japanese => format!("{n} 件"),
                Language::Korean => format!("{n}개"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("当前 ") {
        if let Some(n) = rest.strip_suffix(" 项") {
            return Some(match lang {
                Language::TraditionalChinese => format!("目前 {n} 項"),
                Language::English => format!("{n} items"),
                Language::Japanese => format!("現在 {n} 件"),
                Language::Korean => format!("현재 {n}개"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(ver) = text.strip_prefix("版本 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("版本 {ver}"),
            Language::English => format!("Version {ver}"),
            Language::Japanese => format!("バージョン {ver}"),
            Language::Korean => format!("버전 {ver}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("打开「") {
        if let Some(name) = rest.strip_suffix("」设置") {
            let tname = lookup_exact(lang, name).unwrap_or(name);
            return Some(match lang {
                Language::TraditionalChinese => format!("開啟「{tname}」設定"),
                Language::English => format!("Open {tname} settings"),
                Language::Japanese => format!("「{tname}」の設定を開く"),
                Language::Korean => format!("'{tname}' 설정 열기"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("「") {
        if let Some(mod_name) = rest.strip_suffix("」已关闭，不会在后台同步或提醒") {
            let tname = lookup_exact(lang, mod_name).unwrap_or(mod_name);
            return Some(match lang {
                Language::TraditionalChinese => format!("「{tname}」已關閉，不會在背景同步或提醒"),
                Language::English => format!("\"{tname}\" is off and won't sync or alert in the background"),
                Language::Japanese => format!("「{tname}」はオフのため、バックグラウンド同期や通知は行われません"),
                Language::Korean => format!("'{tname}'이(가) 꺼져 있어 백그라운드 동기화나 알림을 보내지 않습니다"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("● 已连接 · 未来 24 小时 ") {
        if let Some(n) = rest.strip_suffix(" 个日程") {
            return Some(match lang {
                Language::TraditionalChinese => format!("● 已連線 · 未來 24 小時 {n} 個行程"),
                Language::English => format!("● Connected · {n} event(s) in next 24h"),
                Language::Japanese => format!("● 接続済み · 今後24時間に {n} 件の予定"),
                Language::Korean => format!("● 연결됨 · 향후 24시간 일정 {n}개"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("本机保存最近 ") {
        if let Some(n) = rest.strip_suffix(" 条，重新打开后可继续使用。关闭记录会暂停收集，手动清空会保留固定条目。密码管理器标记为敏感的内容不会记录。") {
            return Some(match lang {
                Language::TraditionalChinese => format!("本機保留最近 {n} 筆，重新開啟後可繼續使用。關閉記錄會暫停收集，手動清空會保留釘選項目。密碼管理員標記為敏感的內容不會記錄。"),
                Language::English => format!("Keeps the last {n} items locally across restarts. Turning off pauses capture; clearing keeps pinned items. Sensitive password manager entries are skipped."),
                Language::Japanese => format!("直近 {n} 件をローカルに保存し、再起動後も利用できます。オフにすると記録を一時停止し、手動消去でもピン留めは残ります。パスワードマネージャーの機密項目は記録されません。"),
                Language::Korean => format!("최근 {n}개 항목을 로컬에 보관하며 재시작 후에도 유지됩니다. 끄면 수집을 일시 중지하며, 수동 삭제 시 고정 항목은 유지됩니다. 비밀번호 관리자의 민감한 항목은 기록되지 않습니다."),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // 通知历史筛选与展开胶囊
    if let Some(rest) = text.strip_prefix("全部来源 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("全部來源 ({n})"),
                Language::English => format!("All Sources ({n})"),
                Language::Japanese => format!("すべてのソース ({n})"),
                Language::Korean => format!("모든 소스 ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("电脑通知 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("電腦通知 ({n})"),
                Language::English => format!("PC Alerts ({n})"),
                Language::Japanese => format!("PC 通知 ({n})"),
                Language::Korean => format!("PC 알림 ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("手机镜像 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("手機鏡像 ({n})"),
                Language::English => format!("Phone Mirror ({n})"),
                Language::Japanese => format!("スマホミラー ({n})"),
                Language::Korean => format!("휴대폰 미러링 ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("全部 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("全部 ({n})"),
                Language::English => format!("All ({n})"),
                Language::Japanese => format!("すべて ({n})"),
                Language::Korean => format!("전체 ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("展开全部 (+") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("展開全部 (+{n})"),
                Language::English => format!("Show all (+{n})"),
                Language::Japanese => format!("すべて表示 (+{n})"),
                Language::Korean => format!("모두 펼치기 (+{n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((app, rest)) = text.split_once("·电脑 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{app}·電腦 ({n})"),
                Language::English => format!("{app} · PC ({n})"),
                Language::Japanese => format!("{app}·PC ({n})"),
                Language::Korean => format!("{app}·PC ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((app, rest)) = text.split_once("·手机 (") {
        if let Some(n) = rest.strip_suffix(')') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{app}·手機 ({n})"),
                Language::English => format!("{app} · Phone ({n})"),
                Language::Japanese => format!("{app}·スマホ ({n})"),
                Language::Korean => format!("{app}·휴대폰 ({n})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // 功能模块总开关与恢复提示
    if let Some(rest) = text.strip_prefix("功能模块总开关（已启用 ") {
        if let Some(counts) = rest.strip_suffix('）') {
            return Some(match lang {
                Language::TraditionalChinese => format!("功能模組總開關（已啟用 {counts}）"),
                Language::English => format!("Feature Modules ({counts} enabled)"),
                Language::Japanese => format!("機能モジュール（{counts} 有効）"),
                Language::Korean => format!("기능 모듈 ({counts} 활성화됨)"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("已恢复全部 ") {
        if let Some(n) = rest.strip_suffix(" 个功能模块") {
            return Some(match lang {
                Language::TraditionalChinese => format!("已恢復全部 {n} 個功能模組"),
                Language::English => format!("Restored all {n} modules"),
                Language::Japanese => format!("全 {n} 個のモジュールを復元しました"),
                Language::Korean => format!("모든 {n}개 기능 모듈을 복원했습니다"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // 吉祥物分类标签、身体形态计数、表情分类说明
    for (prefix, tw, en, ja, ko) in [
        ("静息 ", "靜息 ", "Idle ", "待機 ", "대기 "),
        ("处理中 ", "處理中 ", "Working ", "処理中 ", "처리 중 "),
        ("情绪 ", "情緒 ", "Mood ", "感情 ", "감정 "),
        ("提示 ", "提示 ", "Notice ", "ヒント ", "알림 "),
        ("全部 ", "全部 ", "All ", "すべて ", "전체 "),
    ] {
        if let Some(n) = text.strip_prefix(prefix) {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                return Some(match lang {
                    Language::TraditionalChinese => format!("{tw}{n}"),
                    Language::English => format!("{en}{n}"),
                    Language::Japanese => format!("{ja}{n}"),
                    Language::Korean => format!("{ko}{n}"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(rest) = text.strip_prefix("身体形态（") {
        if let Some((n_part, cur_part)) = rest.split_once(" 款 · 当前：") {
            if let Some(cur_name) = cur_part.strip_suffix('）') {
                return Some(match lang {
                    Language::TraditionalChinese => format!("身體形態（{n_part} 款 · 目前：{cur_name}）"),
                    Language::English => format!("Body Shapes ({n_part} total · Current: {cur_name})"),
                    Language::Japanese => format!("ボディ形状（全 {n_part} 種 · 現在：{cur_name}）"),
                    Language::Korean => format!("바디 형태 ({n_part}종 · 현재: {cur_name})"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some((cat_part, rest)) = text.split_once('（') {
        if let Some(n) = rest.strip_suffix(" 项）· 点击固定表情，或选「自动」随状态切换") {
            let tcat = lookup_exact(lang, cat_part).unwrap_or(cat_part);
            return Some(match lang {
                Language::TraditionalChinese => format!("{tcat}（{n} 項）· 點擊固定表情，或選「自動」隨狀態切換"),
                Language::English => format!("{tcat} ({n}) · Click to pin an expression, or choose Auto to follow status"),
                Language::Japanese => format!("{tcat}（{n} 種）· クリックで表情を固定、または「自動」で状態に連動"),
                Language::Korean => format!("{tcat} ({n}종) · 클릭하여 표정 고정, 또는 '자동'으로 상태 연동"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // 课程表周次、月份、节次、课程计数
    if let Some(rest) = text.strip_prefix("第 ") {
        if let Some(w) = rest.strip_suffix(" 周") {
            return Some(match lang {
                Language::TraditionalChinese => format!("第 {w} 週"),
                Language::English => format!("Week {w}"),
                Language::Japanese => format!("第 {w} 週"),
                Language::Korean => format!("{w}주차"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
        if let Some((rng, tail)) = rest.split_once(" 节 · ") {
            return Some(match lang {
                Language::TraditionalChinese => format!("第 {rng} 節 · {tail}"),
                Language::English => format!("P{rng} · {tail}"),
                Language::Japanese => format!("{rng}限 · {tail}"),
                Language::Korean => format!("{rng}교시 · {tail}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("第") {
        if let Some(w) = rest.strip_suffix("周★") {
            return Some(match lang {
                Language::TraditionalChinese => format!("第{w}週★"),
                Language::English => format!("W{w}★"),
                Language::Japanese => format!("第{w}週★"),
                Language::Korean => format!("{w}주★"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
        if let Some(w) = rest.strip_suffix('周') {
            if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) {
                return Some(match lang {
                    Language::TraditionalChinese => format!("第{w}週"),
                    Language::English => format!("W{w}"),
                    Language::Japanese => format!("第{w}週"),
                    Language::Korean => format!("{w}주"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
        if let Some(rng) = rest.strip_suffix('节') {
            return Some(match lang {
                Language::TraditionalChinese => format!("第{rng}節"),
                Language::English => format!("P{rng}"),
                Language::Japanese => format!("{rng}限"),
                Language::Korean => format!("{rng}교시"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("校周:") {
        if let Some(w) = rest.strip_suffix('周') {
            return Some(match lang {
                Language::TraditionalChinese => format!("校週:{w}週"),
                Language::English => format!("Wk {w}"),
                Language::Japanese => format!("学期第{w}週"),
                Language::Korean => format!("학사 {w}주"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("非本周 · 当前第") {
        if let Some(w) = rest.strip_suffix('周') {
            return Some(match lang {
                Language::TraditionalChinese => format!("非本週 · 目前第{w}週"),
                Language::English => format!("Other week · Now W{w}"),
                Language::Japanese => format!("今週以外 · 現在第{w}週"),
                Language::Korean => format!("다른 주 · 현재 {w}주차"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(m_str) = text.strip_suffix('月') {
        if let Ok(m) = m_str.parse::<usize>() {
            if (1..=12).contains(&m) {
                const EN_MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                return Some(match lang {
                    Language::TraditionalChinese | Language::Japanese => format!("{m}月"),
                    Language::English => EN_MON[m - 1].to_owned(),
                    Language::Korean => format!("{m}월"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(n) = text.strip_suffix('门') {
        if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n}門"),
                Language::English => if n == "1" { "1 class".to_owned() } else { format!("{n} classes") },
                Language::Japanese => format!("{n}コマ"),
                Language::Korean => format!("{n}과목"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(w) = text.strip_suffix('周') {
        if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b',' | b' ')) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{w}週"),
                Language::English => format!("Wks {w}"),
                Language::Japanese => format!("{w}週"),
                Language::Korean => format!("{w}주차"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((rng, rest)) = text.split_once("节 ") {
        if !rng.is_empty() && rng.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{rng}節 {rest}"),
                Language::English => format!("P{rng} {rest}"),
                Language::Japanese => format!("{rng}限 {rest}"),
                Language::Korean => format!("{rng}교시 {rest}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("本周 7 日课程速览（第 ") {
        if let Some(w) = rest.strip_suffix(" 周 · 点击任意课程可跳转编辑）") {
            return Some(match lang {
                Language::TraditionalChinese => format!("本週 7 日課程速覽（第 {w} 週 · 點擊任意課程可跳轉編輯）"),
                Language::English => format!("7-Day Course Overview (Week {w} · Click any class to edit)"),
                Language::Japanese => format!("今週の7日間スケジュール（第 {w} 週 · クリックして編集）"),
                Language::Korean => format!("이번 주 7일 시간표 요약 ({w}주차 · 클릭하여 편집)"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("全局课程列表（共 ") {
        if let Some(n) = rest.strip_suffix(" 条上课记录）") {
            return Some(match lang {
                Language::TraditionalChinese => format!("全域課程列表（共 {n} 條上課記錄）"),
                Language::English => format!("All Courses ({n} entries)"),
                Language::Japanese => format!("全授業リスト（計 {n} 件）"),
                Language::Korean => format!("전체 강의 목록 (총 {n}건)"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("+ 新增课程（周") {
        if let Some((d, p_rest)) = rest.split_once(" 第") {
            if let Some(rng) = p_rest.strip_suffix("节）") {
                let wd_key = format!("周{d}");
                let twd = lookup_exact(lang, &wd_key).unwrap_or(&wd_key);
                return Some(match lang {
                    Language::TraditionalChinese => format!("+ 新增課程（{twd} 第{rng}節）"),
                    Language::English => format!("+ Add Course ({twd} P{rng})"),
                    Language::Japanese => format!("+ 授業を追加（{twd} {rng}限）"),
                    Language::Korean => format!("+ 강의 추가 ({twd} {rng}교시)"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(rest) = text.strip_prefix("☀ 今日课表 · ") {
        if let Some((md, wd_tail)) = rest.split_once(" (周") {
            if let Some(d) = wd_tail.strip_suffix(')') {
                let wd_key = format!("周{d}");
                let twd = lookup_exact(lang, &wd_key).unwrap_or(&wd_key);
                let md_en = md.replace('月', "/").replace('日', "");
                return Some(match lang {
                    Language::TraditionalChinese => format!("☀ 今日課表 · {md} ({twd})"),
                    Language::English => format!("☀ Today's Classes · {md_en} ({twd})"),
                    Language::Japanese => format!("☀ 今日の時間割 · {md} ({twd})"),
                    Language::Korean => format!("☀ 오늘의 시간표 · {md_en} ({twd})"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(rest) = text.strip_prefix("明日课程预告 · ") {
        if let Some((md, wd_tail)) = rest.split_once(" (周") {
            if let Some(d) = wd_tail.strip_suffix(')') {
                let wd_key = format!("周{d}");
                let twd = lookup_exact(lang, &wd_key).unwrap_or(&wd_key);
                let md_en = md.replace('月', "/").replace('日', "");
                return Some(match lang {
                    Language::TraditionalChinese => format!("明日課程預告 · {md} ({twd})"),
                    Language::English => format!("Tomorrow's Classes · {md_en} ({twd})"),
                    Language::Japanese => format!("明日の授業予定 · {md} ({twd})"),
                    Language::Korean => format!("내일의 강의 예고 · {md_en} ({twd})"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(d) = text.strip_suffix(" · 今天") {
        let twd = lookup_exact(lang, d).unwrap_or(d);
        return Some(match lang {
            Language::TraditionalChinese => format!("{twd} · 今天"),
            Language::English => format!("{twd} · Today"),
            Language::Japanese => format!("{twd} · 今日"),
            Language::Korean => format!("{twd} · 오늘"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(day) = text.strip_prefix("每周") {
        if let Some(tday) = lookup_exact(lang, day) {
            return Some(match lang {
                Language::TraditionalChinese => format!("每週{tday}"),
                Language::English => format!("Every {tday}"),
                Language::Japanese => format!("毎週{tday}"),
                Language::Korean => format!("매주 {tday}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // ── Island Comprehensive Dynamic Patterns (r5) ──────────────────────────
    // Helper closure for month short names in English
    let en_month = |m: &str| -> &'static str {
        match m.trim_start_matches('0') {
            "1" => "Jan", "2" => "Feb", "3" => "Mar", "4" => "Apr",
            "5" => "May", "6" => "Jun", "7" => "Jul", "8" => "Aug",
            "9" => "Sep", "10" => "Oct", "11" => "Nov", "12" => "Dec",
            _ => "",
        }
    };
    // Reset / Update / Expiry / Local record timestamps
    if let Some(t) = text.strip_prefix("今天 ").and_then(|s| s.strip_suffix(" 重置")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("今天 {t} 重置"),
            Language::English => format!("Resets today {t}"),
            Language::Japanese => format!("今日 {t} にリセット"),
            Language::Korean => format!("오늘 {t} 초기화"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_suffix(" 重置").filter(|s| !s.contains(" · ")) {
        if let Some((m, after_m)) = rest.split_once('月') {
            if let Some((d, t)) = after_m.split_once("日 ") {
                let mn = en_month(m);
                if !mn.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
                    return Some(match lang {
                        Language::TraditionalChinese => format!("{m}月{d}日 {t} 重置"),
                        Language::English => format!("Resets {mn} {d}, {t}"),
                        Language::Japanese => format!("{m}月{d}日 {t} リセット"),
                        Language::Korean => format!("{m}월 {d}일 {t} 초기화"),
                        Language::Chinese | Language::Auto => text.to_owned(),
                    });
                }
            }
        }
        return Some(match lang {
            Language::TraditionalChinese => format!("{rest} 重置"),
            Language::English => format!("Resets {rest}"),
            Language::Japanese => format!("{rest} リセット"),
            Language::Korean => format!("{rest} 초기화"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_suffix(" 更新").filter(|s| !s.contains(" · ")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("{t} 更新"),
            Language::English => format!("Updated {t}"),
            Language::Japanese => format!("{t} 更新"),
            Language::Korean => format!("{t} 업데이트"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_suffix(" 本地记录") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{t} 本機記錄"),
            Language::English => format!("Local log {t}"),
            Language::Japanese => format!("{t} ローカル記録"),
            Language::Korean => format!("{t} 로컬 기록"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_suffix(" 到期").filter(|s| !s.contains(" · ")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("{t} 到期"),
            Language::English => format!("Expires {t}"),
            Language::Japanese => format!("{t} まで"),
            Language::Korean => format!("{t} 만료"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("昨天 ").filter(|s| !s.contains(" · ") && !s.starts_with("· ")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("昨天 {t}"),
            Language::English => format!("Yesterday {t}"),
            Language::Japanese => format!("昨日 {t}"),
            Language::Korean => format!("어제 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("今天 ").filter(|s| !s.contains(" · ") && !s.starts_with("· ")) {
        if let Some(n) = t.strip_suffix(" 条") {
            return Some(match lang {
                Language::TraditionalChinese => format!("今天 {n} 條"),
                Language::English => format!("{n} today"),
                Language::Japanese => format!("今日 {n} 件"),
                Language::Korean => format!("오늘 {n}건"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
        return Some(match lang {
            Language::TraditionalChinese => format!("今天 {t}"),
            Language::English => format!("Today {t}"),
            Language::Japanese => format!("今日 {t}"),
            Language::Korean => format!("오늘 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Date formats: "{m}月{d}日 {t}" and "{m}月{d}日"
    if let Some((m, rest)) = text.split_once('月') {
        let mn = en_month(m);
        if !mn.is_empty() {
            if let Some((d, tail)) = rest.split_once("日 ") {
                if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) && !contains_cjk(tail) {
                    return Some(match lang {
                        Language::TraditionalChinese => format!("{m}月{d}日 {tail}"),
                        Language::English => format!("{mn} {d}, {tail}"),
                        Language::Japanese => format!("{m}月{d}日 {tail}"),
                        Language::Korean => format!("{m}월 {d}일 {tail}"),
                        Language::Chinese | Language::Auto => text.to_owned(),
                    });
                }
            }
            if let Some(d) = rest.strip_suffix('日') {
                if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
                    return Some(match lang {
                        Language::TraditionalChinese => format!("{m}月{d}日"),
                        Language::English => format!("{mn} {d}"),
                        Language::Japanese => format!("{m}月{d}日"),
                        Language::Korean => format!("{m}월 {d}일"),
                        Language::Chinese | Language::Auto => text.to_owned(),
                    });
                }
            }
        }
    }
    // Relative time & durations
    if let Some(age) = text.strip_suffix("前读取") {
        let tage = translate_dynamic_pattern(age.trim(), lang).unwrap_or_else(|| age.trim().to_owned());
        return Some(match lang {
            Language::TraditionalChinese => format!("{tage}前讀取"),
            Language::English => format!("Read {tage} ago"),
            Language::Japanese => format!("{tage}前に取得"),
            Language::Korean => format!("{tage} 전 측정"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(age) = text.strip_prefix("读数已保持 ") {
        let tage = translate_dynamic_pattern(age.trim(), lang).unwrap_or_else(|| age.trim().to_owned());
        return Some(match lang {
            Language::TraditionalChinese => format!("讀數已保持 {tage}"),
            Language::English => format!("Reading held {tage}"),
            Language::Japanese => format!("値を {tage} 維持中"),
            Language::Korean => format!("측정값 {tage} 유지 중"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 分钟前") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 分鐘前"),
            Language::English => format!("{n}m ago"),
            Language::Japanese => format!("{n}分前"),
            Language::Korean => format!("{n}분 전"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 分钟后") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 分鐘後"),
            Language::English => format!("in {n}m"),
            Language::Japanese => format!("{n}分後"),
            Language::Korean => format!("{n}분 후"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 小时前") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 小時前"),
            Language::English => format!("{n}h ago"),
            Language::Japanese => format!("{n}時間前"),
            Language::Korean => format!("{n}시간 전"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 小时后") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 小時後"),
            Language::English => format!("in {n}h"),
            Language::Japanese => format!("{n}時間後"),
            Language::Korean => format!("{n}시간 후"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some((d, rest)) = text.split_once(" 天 ") {
        if let Some(h) = rest.strip_suffix(" 小时") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{d} 天 {h} 小時"),
                Language::English => format!("{d}d {h}h"),
                Language::Japanese => format!("{d}日{h}時間"),
                Language::Korean => format!("{d}일 {h}시간"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((h, rest)) = text.split_once(" 小时 ") {
        if let Some(m) = rest.strip_suffix(" 分钟") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{h} 小時 {m} 分鐘"),
                Language::English => format!("{h}h {m}m"),
                Language::Japanese => format!("{h}時間{m}分"),
                Language::Korean => format!("{h}시간 {m}분"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(h) = text.strip_suffix(" 小时") {
        if !h.is_empty() && h.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{h} 小時"),
                Language::English => format!("{h}h"),
                Language::Japanese => format!("{h}時間"),
                Language::Korean => format!("{h}시간"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(m) = text.strip_suffix(" 分钟") {
        if !m.is_empty() && m.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{m} 分鐘"),
                Language::English => format!("{m}m"),
                Language::Japanese => format!("{m}分"),
                Language::Korean => format!("{m}분"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(s) = text.strip_suffix(" 秒") {
        if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{s} 秒"),
                Language::English => format!("{s}s"),
                Language::Japanese => format!("{s}秒"),
                Language::Korean => format!("{s}초"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // Weather Island patterns
    if let Some(v) = text.strip_prefix("体感 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("體感 {v}"),
            Language::English => format!("Feels {v}"),
            Language::Japanese => format!("体感 {v}"),
            Language::Korean => format!("체감 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("湿度 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("濕度 {v}"),
            Language::English => format!("Humidity {v}"),
            Language::Japanese => format!("湿度 {v}"),
            Language::Korean => format!("습도 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("风速 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("風速 {v}"),
            Language::English => format!("Wind {v}"),
            Language::Japanese => format!("風速 {v}"),
            Language::Korean => format!("풍속 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("最高 ") {
        if let Some((hi, lo)) = rest.split_once("  最低 ") {
            return Some(match lang {
                Language::TraditionalChinese => format!("最高 {hi}  最低 {lo}"),
                Language::English => format!("H {hi}  L {lo}"),
                Language::Japanese => format!("最高 {hi}  最低 {lo}"),
                Language::Korean => format!("최고 {hi}  최저 {lo}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
        return Some(match lang {
            Language::TraditionalChinese => format!("最高 {rest}"),
            Language::English => format!("High {rest}"),
            Language::Japanese => format!("最高 {rest}"),
            Language::Korean => format!("최고 {rest}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("最低 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("最低 {v}"),
            Language::English => format!("Low {v}"),
            Language::Japanese => format!("最低 {v}"),
            Language::Korean => format!("최저 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("日出 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("日出 {t}"),
            Language::English => format!("Sunrise {t}"),
            Language::Japanese => format!("日の出 {t}"),
            Language::Korean => format!("일출 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("日落 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("日落 {t}"),
            Language::English => format!("Sunset {t}"),
            Language::Japanese => format!("日の入 {t}"),
            Language::Korean => format!("일몰 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("白昼 ") {
        if let Some((h, m_part)) = rest.split_once("小时") {
            if let Some(m) = m_part.strip_suffix('分') {
                return Some(match lang {
                    Language::TraditionalChinese => format!("白晝 {h}小時{m}分"),
                    Language::English => format!("Daylight {h}h {m}m"),
                    Language::Japanese => format!("昼間 {h}時間{m}分"),
                    Language::Korean => format!("낮 {h}시간 {m}분"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(rest) = text.strip_prefix("夜晚 ") {
        if let Some((h, m_part)) = rest.split_once("小时") {
            if let Some(m) = m_part.strip_suffix('分') {
                return Some(match lang {
                    Language::TraditionalChinese => format!("夜晚 {h}小時{m}分"),
                    Language::English => format!("Night {h}h {m}m"),
                    Language::Japanese => format!("夜間 {h}時間{m}分"),
                    Language::Korean => format!("밤 {h}시간 {m}분"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(p) = text.strip_prefix("日照已过 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("日照已過 {p}"),
            Language::English => format!("Daylight {p} elapsed"),
            Language::Japanese => format!("日照 {p} 経過"),
            Language::Korean => format!("일조 {p} 경과"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("现在 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("現在 {t}"),
            Language::English => format!("Now {t}"),
            Language::Japanese => format!("現在 {t}"),
            Language::Korean => format!("현재 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(s) = text.strip_prefix("实况 ") {
        let ts = lookup_exact(lang, s).unwrap_or(s);
        return Some(match lang {
            Language::TraditionalChinese => format!("實況 {ts}"),
            Language::English => format!("Live {ts}"),
            Language::Japanese => format!("実況 {ts}"),
            Language::Korean => format!("실황 {ts}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(s) = text.strip_prefix("预报 ") {
        let ts = lookup_exact(lang, s).unwrap_or(s);
        return Some(match lang {
            Language::TraditionalChinese => format!("預報 {ts}"),
            Language::English => format!("Forecast {ts}"),
            Language::Japanese => format!("予報 {ts}"),
            Language::Korean => format!("예보 {ts}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(s) = text.strip_prefix("上次更新 ") {
        let ts = translate_dynamic_pattern(s, lang).unwrap_or_else(|| s.to_owned());
        return Some(match lang {
            Language::TraditionalChinese => format!("上次更新 {ts}"),
            Language::English => format!("Last updated {ts}"),
            Language::Japanese => format!("最終更新 {ts}"),
            Language::Korean => format!("마지막 업데이트 {ts}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(s) = text.strip_prefix("天气数据来自 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("天氣數據來自 {s}"),
            Language::English => format!("Weather data from {s}"),
            Language::Japanese => format!("天気データ提供: {s}"),
            Language::Korean => format!("날씨 데이터 제공: {s}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(s) = text.strip_prefix("预报上次获取：") {
        let ts = translate_dynamic_pattern(s, lang).unwrap_or_else(|| s.to_owned());
        return Some(match lang {
            Language::TraditionalChinese => format!("預報上次取得：{ts}"),
            Language::English => format!("Forecast updated: {ts}"),
            Language::Japanese => format!("予報の最終取得: {ts}"),
            Language::Korean => format!("예보 마지막 조회: {ts}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Performance Island patterns
    if let Some(v) = text.strip_prefix("最忙的核 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("最忙的核心 {v}"),
            Language::English => format!("Peak core {v}"),
            Language::Japanese => format!("最高負荷コア {v}"),
            Language::Korean => format!("최고 부하 코어 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("逻辑处理器 · ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("邏輯處理器 · {n}"),
            Language::English => format!("Logical cores · {n}"),
            Language::Japanese => format!("論理プロセッサ · {n}"),
            Language::Korean => format!("논리 프로세서 · {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("可用 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("可用 {v}"),
            Language::English => format!("Avail {v}"),
            Language::Japanese => format!("利用可能 {v}"),
            Language::Korean => format!("가용 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("刻度 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("刻度 {v}"),
            Language::English => format!("Scale {v}"),
            Language::Japanese => format!("目盛 {v}"),
            Language::Korean => format!("눈금 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("另有 ").and_then(|s| s.strip_suffix(" 个分区")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("另有 {n} 個分割區"),
            Language::English => format!("+{n} more drives"),
            Language::Japanese => format!("他 {n} パーティション"),
            Language::Korean => format!("외 {n}개 파티션"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(unit) = text.strip_suffix(" 上传") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{unit} 上傳"),
            Language::English => format!("{unit} UL"),
            Language::Japanese => format!("{unit} 送信"),
            Language::Korean => format!("{unit} 업로드"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Messages / Mail / Shelf / Clipboard / Calendar / Water / Music patterns
    if let Some(n) = text.strip_prefix("全部 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("全部 {n}"),
            Language::English => format!("All {n}"),
            Language::Japanese => format!("すべて {n}"),
            Language::Korean => format!("전체 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("未读 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("未讀 {n}"),
            Language::English => format!("Unread {n}"),
            Language::Japanese => format!("未読 {n}"),
            Language::Korean => format!("안 읽음 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    for (pfx, tw, en, ja, ko) in [
        ("全部(", "全部(", "All(", "すべて(", "전체("),
        ("电脑(", "電腦(", "PC(", "PC(", "PC("),
        ("手机(", "手機(", "Phone(", "スマホ(", "모바일("),
        ("主应用(", "主應用(", "Main(", "メイン(", "메인("),
        ("分身(", "分身(", "Clone(", "クローン(", "복제("),
    ] {
        if let Some(rest) = text.strip_prefix(pfx).and_then(|s| s.strip_suffix(')')) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{tw}{rest})"),
                Language::English => format!("{en}{rest})"),
                Language::Japanese => format!("{ja}{rest})"),
                Language::Korean => format!("{ko}{rest})"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix("条") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n}條"),
                Language::English => format!("{n}"),
                Language::Japanese => format!("{n}件"),
                Language::Korean => format!("{n}건"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_prefix("共 ").and_then(|s| s.strip_suffix(" 项 · 滚轮查看")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("共 {n} 項 · 滾輪檢視"),
            Language::English => format!("{n} items · Scroll to browse"),
            Language::Japanese => format!("計 {n} 件 · スクロールで表示"),
            Language::Korean => format!("총 {n}개 · 스크롤하여 보기"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(prefix) = text.strip_suffix(" · 滚轮查看更多文件") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{prefix} · 滾輪檢視更多檔案"),
            Language::English => format!("{prefix} · Scroll for more"),
            Language::Japanese => format!("{prefix} · スクロールで続きを表示"),
            Language::Korean => format!("{prefix} · 스크롤하여 더 보기"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(code) = text.strip_prefix("验证码 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("驗證碼 {code}"),
            Language::English => format!("Code {code}"),
            Language::Japanese => format!("認証コード {code}"),
            Language::Korean => format!("인증번호 {code}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("[已隐藏] ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("[已隱藏] {v}"),
            Language::English => format!("[Hidden] {v}"),
            Language::Japanese => format!("[非表示] {v}"),
            Language::Korean => format!("[숨김] {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("最多固定 ").and_then(|s| s.strip_suffix(" 条")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("最多釘選 {n} 條"),
            Language::English => format!("Up to {n} pinned"),
            Language::Japanese => format!("ピン留め上限 {n} 件"),
            Language::Korean => format!("최대 {n}개 고정"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("最多收藏 ").and_then(|s| s.strip_suffix(" 条")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("最多收藏 {n} 條"),
            Language::English => format!("Up to {n} starred"),
            Language::Japanese => format!("お気に入り上限 {n} 件"),
            Language::Korean => format!("최대 {n}개 즐겨찾기"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(range) = text.strip_suffix(" 外不提醒") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{range} 外不提醒"),
            Language::English => format!("Quiet outside {range}"),
            Language::Japanese => format!("{range} 外は通知しない"),
            Language::Korean => format!("{range} 외 알림 끔"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("音乐应用音量 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("音樂應用音量 {v}"),
            Language::English => format!("Music app volume {v}"),
            Language::Japanese => format!("音楽アプリ音量 {v}"),
            Language::Korean => format!("음악 앱 볼륨 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some((sign, n)) = text.split_once(" 已结束 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{sign} 已結束 {n}"),
            Language::English => format!("{sign} Ended {n}"),
            Language::Japanese => format!("{sign} 終了 {n}"),
            Language::Korean => format!("{sign} 종료됨 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // AI Quota / Agent / Codex / Translate patterns
    if let Some(v) = text.strip_prefix("剩余 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("剩餘 {v}"),
            Language::English => format!("{v} left"),
            Language::Japanese => format!("残り {v}"),
            Language::Korean => format!("남음 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(k) = text.strip_suffix("剩余") {
        if !k.is_empty() && !k.contains(' ') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{k}剩餘"),
                Language::English => format!("{k} left"),
                Language::Japanese => format!("{k} 残り"),
                Language::Korean => format!("{k} 남음"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(k) = text.strip_suffix("已用尽") {
        if !k.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{k}已用盡"),
                Language::English => format!("{k} depleted"),
                Language::Japanese => format!("{k} 使い切り"),
                Language::Korean => format!("{k} 소진됨"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_prefix("还有 ").and_then(|s| s.strip_suffix(" 个账号")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("還有 {n} 個帳號"),
            Language::English => format!("+{n} more accounts"),
            Language::Japanese => format!("他 {n} アカウント"),
            Language::Korean => format!("외 {n}개 계정"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 个账号") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 個帳號"),
            Language::English => format!("{n} accounts"),
            Language::Japanese => format!("{n} アカウント"),
            Language::Korean => format!("{n}개 계정"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix("共 ") {
        if let Some((n, d)) = rest.split_once(" 轮 · 合计 ") {
            let td = translate_dynamic_pattern(d, lang).unwrap_or_else(|| d.to_owned());
            return Some(match lang {
                Language::TraditionalChinese => format!("共 {n} 輪 · 合計 {td}"),
                Language::English => format!("{n} turns · Total {td}"),
                Language::Japanese => format!("計 {n} ターン · 合計 {td}"),
                Language::Korean => format!("총 {n}턴 · 합계 {td}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_prefix("待处理 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("待處理 {n}"),
            Language::English => format!("Pending {n}"),
            Language::Japanese => format!("保留中 {n}"),
            Language::Korean => format!("대기 중 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(id) = text.strip_prefix("会话 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("工作階段 {id}"),
            Language::English => format!("Session {id}"),
            Language::Japanese => format!("セッション {id}"),
            Language::Korean => format!("세션 {id}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("轮次 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("輪次 {n}"),
            Language::English => format!("Turn {n}"),
            Language::Japanese => format!("ターン {n}"),
            Language::Korean => format!("턴 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_prefix("样式 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("樣式 {n}"),
            Language::English => format!("Style {n}"),
            Language::Japanese => format!("スタイル {n}"),
            Language::Korean => format!("스타일 {n}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix(" 个工具") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{n} 個工具"),
            Language::English => format!("{n} tools"),
            Language::Japanese => format!("{n} ツール"),
            Language::Korean => format!("도구 {n}개"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(p) = text.strip_prefix("正在通过 ").and_then(|s| s.strip_suffix(" 翻译…")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("正在透過 {p} 翻譯…"),
            Language::English => format!("Translating via {p}…"),
            Language::Japanese => format!("{p} で翻訳中…"),
            Language::Korean => format!("{p}(으)로 번역 중…"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("余额 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("餘額 {v}"),
            Language::English => format!("Balance {v}"),
            Language::Japanese => format!("残高 {v}"),
            Language::Korean => format!("잔액 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("充值 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("儲值 {v}"),
            Language::English => format!("Top-up {v}"),
            Language::Japanese => format!("チャージ {v}"),
            Language::Korean => format!("충전 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(v) = text.strip_prefix("赠送 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("贈送 {v}"),
            Language::English => format!("Bonus {v}"),
            Language::Japanese => format!("ボーナス {v}"),
            Language::Korean => format!("보너스 {v}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Class Schedule Island patterns
    if let Some(n) = text.strip_suffix('门') {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n}門"),
                Language::English => format!("{n} cls"),
                Language::Japanese => format!("{n}科目"),
                Language::Korean => format!("{n}과목"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(w) = text.strip_prefix("第").and_then(|s| s.strip_suffix("周★")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("第{w}週★"),
            Language::English => format!("Wk {w}★"),
            Language::Japanese => format!("第{w}週★"),
            Language::Korean => format!("{w}주차★"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(n) = text.strip_suffix('周') {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n}週"),
                Language::English => format!("{n}w"),
                Language::Japanese => format!("{n}週"),
                Language::Korean => format!("{n}주"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(m) = text.strip_suffix('月') {
        let mn = en_month(m);
        if !mn.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{m}月"),
                Language::English => mn.to_owned(),
                Language::Japanese => format!("{m}月"),
                Language::Korean => format!("{m}월"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("第 ").and_then(|s| s.strip_suffix(" 节")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("第 {rest} 節"),
            Language::English => format!("Period {rest}"),
            Language::Japanese => format!("{rest} 限"),
            Language::Korean => format!("{rest}교시"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(rest) = text.strip_prefix('第').and_then(|s| s.strip_suffix('节')) {
        return Some(match lang {
            Language::TraditionalChinese => format!("第{rest}節"),
            Language::English => format!("P{rest}"),
            Language::Japanese => format!("{rest}限"),
            Language::Korean => format!("{rest}교시"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(name) = text.strip_prefix("[非本周]") {
        return Some(match lang {
            Language::TraditionalChinese => format!("[非本週]{name}"),
            Language::English => format!("[Off-week] {name}"),
            Language::Japanese => format!("[今週外] {name}"),
            Language::Korean => format!("[이번 주 외] {name}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some((rng, name)) = text.split_once("节 ") {
        if !rng.is_empty() && rng.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{rng}節 {name}"),
                Language::English => format!("P{rng} {name}"),
                Language::Japanese => format!("{rng}限 {name}"),
                Language::Korean => format!("{rng}교시 {name}"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // ── r8 Visual Polish Dynamic Patterns ───────────────────────────────────
    if let Some(rest) = text.strip_prefix("请到") {
        if let Some(app) = rest.strip_suffix("查看") {
            let app_t = app.trim();
            if !app_t.is_empty() {
                let app_loc = lookup_exact(lang, app_t).unwrap_or(app_t);
                return Some(match lang {
                    Language::TraditionalChinese => format!("請到 {app_loc} 查看"),
                    Language::English => format!("Open {app_loc} to view"),
                    Language::Japanese => format!("{app_loc}で確認"),
                    Language::Korean => format!("{app_loc}에서 확인"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(rest) = text.strip_prefix("还剩 ").or_else(|| text.strip_prefix("剩 ")) {
        if let Some(n) = rest.strip_suffix(" 分钟") {
            return Some(match lang {
                Language::TraditionalChinese => format!("剩 {n} 分鐘"),
                Language::English => format!("{n}m left"),
                Language::Japanese => format!("残り{n}分"),
                Language::Korean => format!("{n}분 남음"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(p) = text.strip_prefix("课堂进度 ").filter(|p| !p.contains(" · ")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("課堂進度 {p}"),
            Language::English => format!("Progress {p}"),
            Language::Japanese => format!("授業進捗 {p}"),
            Language::Korean => format!("수업 진행률 {p}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(w) = text.strip_prefix("充+").and_then(|r| r.strip_suffix('W')) {
        return Some(match lang {
            Language::TraditionalChinese => format!("充+{w}W"),
            Language::English => format!("Chg +{w}W"),
            Language::Japanese => format!("充電+{w}W"),
            Language::Korean => format!("충전+{w}W"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(w) = text.strip_prefix("充 +").and_then(|r| r.strip_suffix(" W")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("充 +{w} W"),
            Language::English => format!("Chg +{w} W"),
            Language::Japanese => format!("充電 +{w} W"),
            Language::Korean => format!("충전 +{w} W"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(w) = text.strip_prefix("机").and_then(|r| r.strip_suffix('W')) {
        if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(match lang {
                Language::TraditionalChinese => format!("機{w}W"),
                Language::English => format!("Sys {w}W"),
                Language::Japanese => format!("本体{w}W"),
                Language::Korean => format!("본체{w}W"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(w) = text.strip_prefix("整机 ").and_then(|r| r.strip_suffix(" W")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("整機 {w} W"),
            Language::English => format!("Sys {w} W"),
            Language::Japanese => format!("本体 {w} W"),
            Language::Korean => format!("본체 {w} W"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(w) = text.strip_prefix("输入 ").and_then(|r| r.strip_suffix(" W")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("輸入 {w} W"),
            Language::English => format!("Input {w} W"),
            Language::Japanese => format!("入力 {w} W"),
            Language::Korean => format!("입력 {w} W"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("距充满 ") {
        let sub = translate_text(t);
        return Some(match lang {
            Language::TraditionalChinese => format!("距充滿 {sub}"),
            Language::English => format!("Full in {sub}"),
            Language::Japanese => format!("満充電まで {sub}"),
            Language::Korean => format!("완충까지 {sub}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_prefix("预计可用 ") {
        let sub = translate_text(t);
        return Some(match lang {
            Language::TraditionalChinese => format!("預計可用 {sub}"),
            Language::English => format!("{sub} left"),
            Language::Japanese => format!("残り約 {sub}"),
            Language::Korean => format!("예상 사용 {sub}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // ── r7 Visual Polish Dynamic Patterns ───────────────────────────────────
    if let Some(t) = text.strip_prefix("下次 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("下次 {t}"),
            Language::English => format!("Next {t}"),
            Language::Japanese => format!("次回 {t}"),
            Language::Korean => format!("다음 {t}"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(t) = text.strip_suffix(" 提醒") {
        if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == ':') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{t} 提醒"),
                Language::English => format!("Remind {t}"),
                Language::Japanese => format!("{t} 通知"),
                Language::Korean => format!("{t} 알림"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_suffix(" 小时") {
        if let Some((prefix, n)) = rest.rsplit_once(' ') {
            if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
                return Some(match lang {
                    Language::TraditionalChinese => format!("{prefix} {n} 小時"),
                    Language::English => format!("{prefix} {n}h"),
                    Language::Japanese => format!("{prefix} {n}時間"),
                    Language::Korean => format!("{prefix} {n}시간"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(prefix) = text.strip_suffix(" 每周") {
        if !prefix.is_empty() {
            return Some(match lang {
                Language::TraditionalChinese => format!("{prefix} 每週"),
                Language::English => format!("{prefix} Weekly"),
                Language::Japanese => format!("{prefix} 週間"),
                Language::Korean => format!("{prefix} 주간"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(rest) = text.strip_prefix("in ") {
        if let Some((d, h_rest)) = rest.split_once(" 天 ") {
            if let Some(h) = h_rest.strip_suffix('h') {
                return Some(match lang {
                    Language::TraditionalChinese => format!("{d} 天 {h} 小時後"),
                    Language::English => format!("in {d}d {h}h"),
                    Language::Japanese => format!("{d}日{h}時間後"),
                    Language::Korean => format!("{d}일 {h}시간 후"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some((d, h_rest)) = text.split_once(" 天 ") {
        if let Some(h) = h_rest.strip_suffix('h') {
            if d.chars().all(|c| c.is_ascii_digit()) && !d.is_empty() {
                return Some(match lang {
                    Language::TraditionalChinese => format!("{d} 天 {h} 小時"),
                    Language::English => format!("{d}d {h}h"),
                    Language::Japanese => format!("{d}日{h}時間"),
                    Language::Korean => format!("{d}일 {h}시간"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    if let Some(n) = text.strip_suffix("次循环") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n}次循環"),
                Language::English => format!("{n} cycles"),
                Language::Japanese => format!("{n}回"),
                Language::Korean => format!("{n}회"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(n) = text.strip_suffix(" 点") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
            return Some(match lang {
                Language::TraditionalChinese => format!("{n} 點"),
                Language::English => format!("{n} pts"),
                Language::Japanese => format!("{n}点"),
                Language::Korean => format!("{n}개"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    // ── r6 Visual Polish Dynamic Patterns ───────────────────────────────────
    // Short hour/min reset countdowns: "10 时 30 分后", "10 小时 30 分后重置", "2 天 5 小时后重置"
    if let Some((h, rest)) = text.split_once(" 时 ") {
        if let Some(m) = rest.strip_suffix(" 分后") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{h} 時 {m} 分後"),
                Language::English => format!("in {h}h {m}m"),
                Language::Japanese => format!("{h}時間{m}分後"),
                Language::Korean => format!("{h}시간 {m}분 후"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((h, rest)) = text.split_once(" 小时 ") {
        if let Some(m) = rest.strip_suffix(" 分后重置") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{h} 小時 {m} 分後重置"),
                Language::English => format!("Resets in {h}h {m}m"),
                Language::Japanese => format!("{h}時間{m}分後にリセット"),
                Language::Korean => format!("{h}시간 {m}분 후 초기화"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some((d, rest)) = text.split_once(" 天 ") {
        if let Some(h) = rest.strip_suffix(" 小时后重置") {
            return Some(match lang {
                Language::TraditionalChinese => format!("{d} 天 {h} 小時後重置"),
                Language::English => format!("Resets in {d}d {h}h"),
                Language::Japanese => format!("{d}日{h}時間後にリセット"),
                Language::Korean => format!("{d}일 {h}시간 후 초기화"),
                Language::Chinese | Language::Auto => text.to_owned(),
            });
        }
    }
    if let Some(d) = text.strip_suffix(" 天后重置") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{d} 天後重置"),
            Language::English => format!("Resets in {d}d"),
            Language::Japanese => format!("{d}日後にリセット"),
            Language::Korean => format!("{d}일 후 초기화"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(h) = text.strip_suffix(" 小时后重置") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{h} 小時後重置"),
            Language::English => format!("Resets in {h}h"),
            Language::Japanese => format!("{h}時間後にリセット"),
            Language::Korean => format!("{h}시간 후 초기화"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(m) = text.strip_suffix(" 分钟后重置") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{m} 分鐘後重置"),
            Language::English => format!("Resets in {m}m"),
            Language::Japanese => format!("{m}分後にリセット"),
            Language::Korean => format!("{m}분 후 초기화"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(h) = text.strip_suffix(" 时后") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{h} 時後"),
            Language::English => format!("in {h}h"),
            Language::Japanese => format!("{h}時間後"),
            Language::Korean => format!("{h}시간 후"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(m) = text.strip_suffix(" 分后") {
        return Some(match lang {
            Language::TraditionalChinese => format!("{m} 分後"),
            Language::English => format!("in {m}m"),
            Language::Japanese => format!("{m}分後"),
            Language::Korean => format!("{m}분 후"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Todos placeholder: "添加 YYYY-MM-DD 的待办"
    if let Some(date) = text.strip_prefix("添加 ").and_then(|s| s.strip_suffix(" 的待办")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("新增 {date} 的待辦"),
            Language::English => format!("Add todo for {date}"),
            Language::Japanese => format!("{date} のタスクを追加"),
            Language::Korean => format!("{date} 할 일 추가"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Calendar year-month: "2026年12月"
    if let Some((y, rest)) = text.split_once('年') {
        if y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) {
            if let Some(m) = rest.strip_suffix('月') {
                let mn = en_month(m);
                if !mn.is_empty() {
                    return Some(match lang {
                        Language::TraditionalChinese => format!("{y}年{m}月"),
                        Language::English => format!("{mn} {y}"),
                        Language::Japanese => format!("{y}年{m}月"),
                        Language::Korean => format!("{y}년 {m}월"),
                        Language::Chinese | Language::Auto => text.to_owned(),
                    });
                }
            }
        }
    }
    // Calendar event end time: "16:10 结束" / "截至 12-17"
    if let Some(t) = text.strip_suffix(" 结束").filter(|s| !s.contains(" · ")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("{t} 結束"),
            Language::English => format!("Ends {t}"),
            Language::Japanese => format!("{t} 終了"),
            Language::Korean => format!("{t} 종료"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    if let Some(d) = text.strip_prefix("截至 ") {
        return Some(match lang {
            Language::TraditionalChinese => format!("截至 {d}"),
            Language::English => format!("Until {d}"),
            Language::Japanese => format!("{d} まで"),
            Language::Korean => format!("{d}까지"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    // Weather AQI quality prefix: "优 28", "良 62", "轻度 115"
    for (zh, tw, en, ja, ko) in [
        ("优 ", "優 ", "Good ", "良 ", "좋음 "),
        ("良 ", "良 ", "Fair ", "普通 ", "보통 "),
        ("轻度 ", "輕度 ", "Light ", "軽度 ", "약간 나쁨 "),
        ("中度 ", "中度 ", "Moderate ", "中度 ", "나쁨 "),
        ("重度 ", "重度 ", "Heavy ", "重度 ", "매우 나쁨 "),
    ] {
        if let Some(num) = text.strip_prefix(zh) {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                return Some(match lang {
                    Language::TraditionalChinese => format!("{tw}{num}"),
                    Language::English => format!("{en}{num}"),
                    Language::Japanese => format!("{ja}{num}"),
                    Language::Korean => format!("{ko}{num}"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    // "Active 活动赠送" etc.
    if let Some(rest) = text.strip_prefix("Active ") {
        if contains_cjk(rest) {
            let tr = lookup_exact(lang, rest).map(str::to_owned).or_else(|| translate_dynamic_pattern(rest, lang));
            if let Some(t) = tr {
                return Some(match lang {
                    Language::TraditionalChinese => format!("Active {t}"),
                    Language::English => format!("Active {t}"),
                    Language::Japanese => format!("有効 · {t}"),
                    Language::Korean => format!("활성 · {t}"),
                    Language::Chinese | Language::Auto => text.to_owned(),
                });
            }
        }
    }
    // OPPO mirror count: "本次已镜像 N 条"
    if let Some(n) = text.strip_prefix("本次已镜像 ").and_then(|s| s.strip_suffix(" 条")) {
        return Some(match lang {
            Language::TraditionalChinese => format!("本次已鏡像 {n} 條"),
            Language::English => format!("{n} mirrored this session"),
            Language::Japanese => format!("今回 {n} 件ミラー済み"),
            Language::Korean => format!("이번 세션 {n}건 미러링됨"),
            Language::Chinese | Language::Auto => text.to_owned(),
        });
    }
    None
}

/// 简体中文 → 繁体中文常用字表回退，用于动态文案或尚未收录进 `zh-TW.json` 的词条。
fn s2t_map() -> &'static HashMap<char, char> {
    static MAP: OnceLock<HashMap<char, char>> = OnceLock::new();
    MAP.get_or_init(|| {
        const PAIRS: &[(char, char)] = &[
            ('简', '簡'), ('语', '語'), ('体', '體'), ('设', '設'), ('关', '關'), ('闭', '閉'), ('开', '開'), ('启', '啟'), ('动', '動'), ('显', '顯'),
            ('隐', '隱'), ('顶', '頂'), ('栏', '欄'), ('页', '頁'), ('签', '簽'), ('图', '圖'), ('标', '標'), ('应', '應'), ('软', '軟'), ('统', '統'),
            ('盘', '盤'), ('项', '項'), ('选', '選'), ('择', '擇'), ('确', '確'), ('删', '刪'), ('复', '複'), ('制', '製'), ('贴', '貼'), ('辑', '輯'),
            ('历', '歷'), ('记', '記'), ('录', '錄'), ('邮', '郵'), ('课', '課'), ('专', '專'), ('计', '計'), ('时', '時'), ('饮', '飲'), ('办', '辦'),
            ('单', '單'), ('径', '徑'), ('乐', '樂'), ('词', '詞'), ('暂', '暫'), ('随', '隨'), ('环', '環'), ('气', '氣'), ('预', '預'), ('报', '報'),
            ('温', '溫'), ('风', '風'), ('湿', '濕'), ('质', '質'), ('译', '譯'), ('键', '鍵'), ('监', '監'), ('处', '處'), ('内', '內'), ('网', '網'),
            ('电', '電'), ('续', '續'), ('蓝', '藍'), ('无', '無'), ('机', '機'), ('观', '觀'), ('题', '題'), ('浅', '淺'), ('胶', '膠'), ('圆', '圓'),
            ('缩', '縮'), ('让', '讓'), ('游', '遊'), ('戏', '戲'), ('检', '檢'), ('载', '載'), ('装', '裝'), ('发', '發'), ('说', '說'), ('败', '敗'),
            ('连', '連'), ('断', '斷'), ('错', '錯'), ('误', '誤'), ('状', '狀'), ('态', '態'), ('导', '導'), ('备', '備'), ('还', '還'), ('诊', '診'),
            ('志', '誌'), ('缓', '緩'), ('占', '佔'), ('优', '優'), ('扩', '擴'), ('区', '區'), ('组', '組'), ('额', '額'), ('余', '餘'), ('账', '帳'),
            ('号', '號'), ('权', '權'), ('码', '碼'), ('验', '驗'), ('证', '證'), ('调', '調'), ('宽', '寬'), ('间', '間'), ('频', '頻'), ('阈', '閾'),
            ('详', '詳'), ('览', '覽'), ('编', '編'), ('滤', '濾'), ('并', '併'), ('独', '獨'), ('洁', '潔'), ('极', '極'), ('灵', '靈'), ('屿', '嶼'),
            ('岛', '島'), ('进', '進'), ('条', '條'), ('钮', '鈕'), ('块', '塊'), ('输', '輸'), ('弹', '彈'), ('横', '橫'), ('声', '聲'), ('静', '靜'),
            ('铃', '鈴'), ('闪', '閃'), ('辉', '輝'), ('边', '邊'), ('阴', '陰'), ('点', '點'), ('双', '雙'), ('击', '擊'), ('长', '長'), ('悬', '懸'),
            ('滚', '滾'), ('轮', '輪'), ('欢', '歡'), ('谢', '謝'), ('协', '協'), ('议', '議'), ('许', '許'), ('帮', '幫'), ('馈', '饋'), ('问', '問'),
            ('云', '雲'), ('务', '務'), ('链', '鏈'), ('浏', '瀏'), ('锁', '鎖'), ('唤', '喚'), ('离', '離'), ('线', '線'), ('刚', '剛'), ('仅', '僅'),
            ('经', '經'), ('请', '請'), ('试', '試'), ('后', '後'), ('运', '運'), ('结', '結'), ('准', '準'), ('周', '週'), ('里', '裡'), ('两', '兩'),
            ('侧', '側'), ('钟', '鐘'), ('与', '與'), ('为', '為'), ('从', '從'), ('义', '義'), ('个', '個'), ('习', '習'), ('书', '書'), ('买', '買'),
            ('乱', '亂'), ('争', '爭'), ('于', '於'), ('亚', '亞'), ('产', '產'), ('亲', '親'), ('亿', '億'), ('仓', '倉'), ('仪', '儀'), ('们', '們'),
            ('价', '價'), ('众', '眾'), ('伙', '夥'), ('会', '會'), ('传', '傳'), ('伤', '傷'), ('伦', '倫'), ('伪', '偽'), ('佣', '傭'), ('来', '來'),
            ('侣', '侶'), ('侦', '偵'), ('侨', '僑'), ('俩', '倆'), ('债', '債'), ('倾', '傾'), ('储', '儲'), ('儿', '兒'), ('兑', '兌'), ('党', '黨'),
            ('兰', '蘭'), ('兴', '興'), ('养', '養'), ('兽', '獸'), ('写', '寫'), ('军', '軍'), ('农', '農'), ('冲', '衝'), ('决', '決'), ('况', '況'),
            ('净', '淨'), ('凉', '涼'), ('减', '減'), ('凑', '湊'), ('凤', '鳳'), ('凭', '憑'), ('凯', '凱'), ('划', '劃'), ('刘', '劉'), ('则', '則'),
            ('创', '創'), ('别', '別'), ('刮', '颳'), ('剂', '劑'), ('剧', '劇'), ('劝', '勸'), ('励', '勵'), ('劲', '勁'), ('劳', '勞'), ('势', '勢'),
            ('勋', '勳'), ('匀', '勻'), ('医', '醫'), ('华', '華'), ('卖', '賣'), ('卫', '衛'), ('却', '卻'), ('厂', '廠'), ('厅', '廳'), ('压', '壓'),
            ('厌', '厭'), ('厕', '廁'), ('厢', '廂'), ('厦', '廈'), ('厨', '廚'), ('县', '縣'), ('参', '參'), ('变', '變'), ('叙', '敘'), ('叠', '疊'),
            ('叶', '葉'), ('叹', '嘆'), ('听', '聽'), ('吴', '吳'), ('员', '員'), ('咏', '詠'), ('响', '響'), ('哑', '啞'), ('啸', '嘯'), ('喷', '噴'),
            ('嘘', '噓'), ('嘱', '囑'), ('严', '嚴'), ('园', '園'), ('围', '圍'), ('团', '團'), ('国', '國'), ('圣', '聖'), ('场', '場'), ('坏', '壞'),
            ('坚', '堅'), ('坛', '壇'), ('坝', '壩'), ('坞', '塢'), ('坟', '墳'), ('坠', '墜'), ('垒', '壘'), ('垦', '墾'), ('垫', '墊'), ('垭', '埡'),
            ('执', '執'), ('扫', '掃'), ('扬', '揚'), ('扰', '擾'), ('抚', '撫'), ('抛', '拋'), ('抠', '摳'), ('抡', '掄'), ('抢', '搶'), ('护', '護'),
            ('拟', '擬'), ('拥', '擁'), ('挂', '掛'), ('挚', '摯'), ('挛', '攣'), ('挠', '撓'), ('挡', '擋'), ('挣', '掙'), ('挤', '擠'), ('挥', '揮'),
            ('捞', '撈'), ('损', '損'), ('换', '換'), ('据', '據'), ('掷', '擲'), ('揽', '攬'), ('搀', '攙'), ('搁', '擱'), ('搂', '摟'), ('搅', '攪'),
            ('携', '攜'), ('摄', '攝'), ('摆', '擺'), ('摇', '搖'), ('摊', '攤'), ('攒', '攢'), ('敌', '敵'), ('敛', '斂'), ('数', '數'), ('斋', '齋'),
            ('斗', '鬥'), ('斩', '斬'), ('旧', '舊'), ('旷', '曠'), ('晒', '曬'), ('晓', '曉'), ('晕', '暈'), ('术', '術'), ('杀', '殺'), ('杂', '雜'),
            ('杨', '楊'), ('杰', '傑'), ('构', '構'), ('枢', '樞'), ('枣', '棗'), ('枪', '槍'), ('枫', '楓'), ('柜', '櫃'), ('柠', '檸'), ('栈', '棧'),
            ('栋', '棟'), ('树', '樹'), ('栖', '棲'), ('样', '樣'), ('档', '檔'), ('桥', '橋'), ('桩', '樁'), ('梦', '夢'), ('椭', '橢'), ('楼', '樓'),
            ('岁', '歲'), ('归', '歸'), ('残', '殘'), ('歼', '殲'), ('毕', '畢'), ('汇', '匯'), ('汉', '漢'), ('汤', '湯'), ('汹', '洶'), ('沟', '溝'),
            ('没', '沒'), ('沪', '滬'), ('泽', '澤'), ('洼', '窪'), ('浇', '澆'), ('测', '測'), ('济', '濟'), ('浑', '渾'), ('浓', '濃'), ('涌', '湧'),
            ('涂', '塗'), ('涨', '漲'), ('涛', '濤'), ('涝', '澇'), ('涡', '渦'), ('润', '潤'), ('涧', '澗'), ('涩', '澀'), ('渊', '淵'), ('渐', '漸'),
            ('渔', '漁'), ('渗', '滲'), ('湾', '灣'), ('溃', '潰'), ('溅', '濺'), ('滞', '滯'), ('满', '滿'), ('滥', '濫'), ('滨', '濱'), ('滩', '灘'),
            ('灭', '滅'), ('灯', '燈'), ('灾', '災'), ('灿', '燦'), ('炉', '爐'), ('炼', '煉'), ('炽', '熾'), ('烁', '爍'), ('烂', '爛'), ('烃', '烴'),
            ('烛', '燭'), ('烟', '煙'), ('烦', '煩'), ('烧', '燒'), ('热', '熱'), ('爱', '愛'), ('爷', '爺'), ('牍', '牘'), ('牵', '牽'), ('牺', '犧'),
            ('犹', '猶'), ('狭', '狹'), ('狮', '獅'), ('狱', '獄'), ('猎', '獵'), ('猪', '豬'), ('猫', '貓'), ('献', '獻'), ('现', '現'), ('玺', '璽'),
            ('琐', '瑣'), ('瑶', '瑤'), ('画', '畫'), ('畅', '暢'), ('畴', '疇'), ('疗', '療'), ('疟', '瘧'), ('疯', '瘋'), ('痒', '癢'), ('痪', '瘓'),
            ('痹', '痺'), ('瘫', '癱'), ('皑', '皚'), ('皱', '皺'), ('盐', '鹽'), ('盖', '蓋'), ('盗', '盜'), ('睁', '睜'), ('睐', '睞'), ('瞒', '瞞'),
            ('瞩', '矚'), ('矫', '矯'), ('矿', '礦'), ('砖', '磚'), ('砚', '硯'), ('硕', '碩'), ('碱', '鹼'), ('碍', '礙'), ('礼', '禮'), ('视', '視'),
            ('祷', '禱'), ('祸', '禍'), ('秃', '禿'), ('种', '種'), ('积', '積'), ('称', '稱'), ('税', '稅'), ('稳', '穩'), ('穷', '窮'), ('窃', '竊'),
            ('窍', '竅'), ('窑', '窯'), ('窜', '竄'), ('窝', '窩'), ('窥', '窺'), ('竞', '競'), ('笔', '筆'), ('笋', '筍'), ('筑', '築'), ('筛', '篩'),
            ('节', '節'), ('范', '範'), ('篮', '籃'), ('篱', '籬'), ('类', '類'), ('粮', '糧'), ('粤', '粵'), ('粪', '糞'), ('紧', '緊'), ('纠', '糾'),
            ('红', '紅'), ('纤', '纖'), ('约', '約'), ('级', '級'), ('纪', '紀'), ('纬', '緯'), ('纯', '純'), ('纲', '綱'), ('纳', '納'), ('纵', '縱'),
            ('纷', '紛'), ('纸', '紙'), ('纹', '紋'), ('纺', '紡'), ('纽', '紐'), ('练', '練'), ('绅', '紳'), ('细', '細'), ('织', '織'), ('终', '終'),
            ('绊', '絆'), ('绑', '綁'), ('绕', '繞'), ('绘', '繪'), ('给', '給'), ('绚', '絢'), ('络', '絡'), ('绝', '絕'), ('维', '維'), ('绵', '綿'),
            ('综', '綜'), ('绿', '綠'), ('缀', '綴'), ('缅', '緬'), ('缆', '纜'), ('缘', '緣'), ('缝', '縫'), ('缴', '繳'), ('罗', '羅'), ('罚', '罰'),
            ('罢', '罷'), ('翘', '翹'), ('耸', '聳'), ('耻', '恥'), ('职', '職'), ('联', '聯'), ('聪', '聰'), ('肃', '肅'), ('肠', '腸'), ('肤', '膚'),
            ('肾', '腎'), ('肿', '腫'), ('胀', '脹'), ('胁', '脅'), ('胜', '勝'), ('脉', '脈'), ('脏', '臟'), ('脑', '腦'), ('脚', '腳'), ('脱', '脫'),
            ('脸', '臉'), ('腊', '臘'), ('腻', '膩'), ('腾', '騰'), ('舆', '輿'), ('舍', '捨'), ('舰', '艦'), ('舱', '艙'), ('艺', '藝'), ('芦', '蘆'),
            ('苏', '蘇'), ('苹', '蘋'), ('茎', '莖'), ('茧', '繭'), ('荐', '薦'), ('荣', '榮'), ('药', '藥'), ('获', '獲'), ('莹', '瑩'), ('莺', '鶯'),
            ('营', '營'), ('萧', '蕭'), ('萨', '薩'), ('蒋', '蔣'), ('蕴', '蘊'), ('虑', '慮'), ('虚', '虛'), ('虫', '蟲'), ('虽', '雖'), ('虾', '蝦'),
            ('蚀', '蝕'), ('蚁', '蟻'), ('蚂', '螞'), ('蚕', '蠶'), ('蛮', '蠻'), ('补', '補'), ('衬', '襯'), ('裤', '褲'), ('见', '見'), ('规', '規'),
            ('觅', '覓'), ('觉', '覺'), ('誉', '譽'), ('触', '觸'), ('订', '訂'), ('认', '認'), ('讨', '討'), ('训', '訓'), ('讯', '訊'), ('讲', '講'),
            ('讳', '諱'), ('论', '論'), ('访', '訪'), ('评', '評'), ('识', '識'), ('诉', '訴'), ('诗', '詩'), ('诚', '誠'), ('话', '話'), ('诞', '誕'),
            ('询', '詢'), ('诸', '諸'), ('诺', '諾'), ('读', '讀'), ('谁', '誰'), ('谅', '諒'), ('谈', '談'), ('谋', '謀'), ('谓', '謂'), ('谜', '謎'),
            ('谨', '謹'), ('谱', '譜'), ('谷', '穀'), ('贝', '貝'), ('贞', '貞'), ('负', '負'), ('贡', '貢'), ('财', '財'), ('责', '責'), ('贤', '賢'),
            ('货', '貨'), ('贪', '貪'), ('贫', '貧'), ('购', '購'), ('贯', '貫'), ('贱', '賤'), ('贵', '貴'), ('贷', '貸'), ('贸', '貿'), ('费', '費'),
            ('贺', '賀'), ('资', '資'), ('赏', '賞'), ('赐', '賜'), ('赔', '賠'), ('赖', '賴'), ('赚', '賺'), ('赛', '賽'), ('赞', '贊'), ('赠', '贈'),
            ('赢', '贏'), ('赶', '趕'), ('趋', '趨'), ('跃', '躍'), ('践', '踐'), ('踊', '踴'), ('踪', '蹤'), ('躯', '軀'), ('车', '車'), ('轧', '軋'),
            ('轨', '軌'), ('轩', '軒'), ('转', '轉'), ('轰', '轟'), ('轻', '輕'), ('较', '較'), ('辅', '輔'), ('辆', '輛'), ('辈', '輩'), ('辖', '轄'),
            ('辞', '辭'), ('辩', '辯'), ('辽', '遼'), ('达', '達'), ('迁', '遷'), ('过', '過'), ('迈', '邁'), ('这', '這'), ('远', '遠'), ('违', '違'),
            ('迟', '遲'), ('迹', '跡'), ('适', '適'), ('逊', '遜'), ('递', '遞'), ('逻', '邏'), ('遗', '遺'), ('遥', '遙'), ('邓', '鄧'), ('邻', '鄰'),
            ('郑', '鄭'), ('酿', '釀'), ('释', '釋'), ('针', '針'), ('钉', '釘'), ('钓', '釣'), ('钢', '鋼'), ('钥', '鑰'), ('钦', '欽'), ('钩', '鉤'),
            ('钱', '錢'), ('钻', '鑽'), ('铁', '鐵'), ('铅', '鉛'), ('铜', '銅'), ('铝', '鋁'), ('银', '銀'), ('铸', '鑄'), ('铺', '鋪'), ('销', '銷'),
            ('锅', '鍋'), ('锋', '鋒'), ('锦', '錦'), ('锡', '錫'), ('镇', '鎮'), ('镜', '鏡'), ('门', '門'), ('闯', '闖'), ('闰', '閏'), ('闲', '閒'),
            ('闷', '悶'), ('闸', '閘'), ('闹', '鬧'), ('闻', '聞'), ('闽', '閩'), ('阀', '閥'), ('阁', '閣'), ('阅', '閱'), ('阐', '闡'), ('队', '隊'),
            ('阳', '陽'), ('阵', '陣'), ('阶', '階'), ('际', '際'), ('陆', '陸'), ('陈', '陳'), ('陕', '陝'), ('陨', '隕'), ('险', '險'), ('隶', '隸'),
            ('难', '難'), ('雾', '霧'), ('顺', '順'), ('须', '須'), ('顽', '頑'), ('顾', '顧'), ('顿', '頓'), ('颁', '頒'), ('颂', '頌'), ('领', '領'),
            ('颇', '頗'), ('颗', '顆'), ('颜', '顏'), ('颠', '顛'), ('飘', '飄'), ('飞', '飛'), ('饥', '饑'), ('饭', '飯'), ('饰', '飾'), ('饱', '飽'),
            ('饲', '飼'), ('饼', '餅'), ('馆', '館'), ('马', '馬'), ('驳', '駁'), ('驻', '駐'), ('驼', '駝'), ('驾', '駕'), ('驶', '駛'), ('骑', '騎'),
            ('骗', '騙'), ('骚', '騷'), ('骤', '驟'), ('鱼', '魚'), ('鲁', '魯'), ('鲜', '鮮'), ('鸟', '鳥'), ('鸡', '雞'), ('鸣', '鳴'), ('鸭', '鴨'),
            ('鹅', '鵝'), ('鹰', '鷹'), ('麦', '麥'), ('黄', '黃'), ('齐', '齊'), ('齿', '齒'), ('龄', '齡'), ('龙', '龍'), ('龟', '龜'),
        ];
        PAIRS.iter().copied().collect()
    })
}

fn s2t_fallback(text: &str) -> String {
    let map = s2t_map();
    text.chars().map(|c| map.get(&c).copied().unwrap_or(c)).collect()
}

/// 统一渲染层动态文本翻译：
/// - 简体中文或无汉字文本零分配直接返回；
/// - 优先精确匹配内置/自定义语言包，其次匹配动态模板与 `·` / `：` 分段组合；
/// - 繁体中文未命中词表时自动通过简繁字表平滑转换。
pub fn translate_text<'a>(text: &'a str) -> Cow<'a, str> {
    let lang = current();
    if lang == Language::Chinese || text.is_empty() || !contains_cjk(text) {
        return Cow::Borrowed(text);
    }
    if let Some(hit) = lookup_exact(lang, text) {
        return Cow::Borrowed(hit);
    }
    let trimmed = text.trim();
    if trimmed != text {
        if let Some(hit) = lookup_exact(lang, trimmed) {
            let lead = &text[..text.len() - text.trim_start().len()];
            let trail = &text[text.trim_end().len()..];
            return Cow::Owned(format!("{lead}{hit}{trail}"));
        }
    }
    if let Some(pat) = translate_dynamic_pattern(trimmed, lang) {
        return Cow::Owned(pat);
    }
    if text.contains('\n') {
        let mut changed = false;
        let lines: Vec<String> = text
            .split('\n')
            .map(|line| {
                let translated = translate_text(line);
                if translated.as_ref() != line {
                    changed = true;
                }
                translated.into_owned()
            })
            .collect();
        if changed {
            return Cow::Owned(lines.join("\n"));
        }
    }
    for sep in ["  ·  ", " · ", " / ", "：", ": "] {
        if text.contains(sep) {
            let mut changed = false;
            let parts: Vec<String> = text
                .split(sep)
                .map(|part| {
                    let t = part.trim();
                    if t.is_empty() || !contains_cjk(t) {
                        return part.to_owned();
                    }
                    if t != text {
                        let sub = translate_text(t);
                        if sub.as_ref() != t {
                            changed = true;
                            return sub.into_owned();
                        }
                    }
                    if lang == Language::TraditionalChinese {
                        let conv = s2t_fallback(part);
                        if conv != part {
                            changed = true;
                        }
                        conv
                    } else {
                        part.to_owned()
                    }
                })
                .collect();
            if changed {
                let joiner = if sep == "：" && lang != Language::TraditionalChinese { ": " } else { sep };
                return Cow::Owned(parts.join(joiner));
            }
        }
    }
    if lang == Language::TraditionalChinese {
        return Cow::Owned(s2t_fallback(text));
    }
    Cow::Borrowed(text)
}

/// 面向 egui 控件的便捷封装：直接返回已翻译的 `String`（适配 `WidgetText` / `RichText` / `ToString`）。
#[inline]
pub fn tx(text: &str) -> String {
    translate_text(text).into_owned()
}

#[macro_export]
macro_rules! tr {
    ($chinese:literal, $english:literal $(,)?) => {
        $crate::locale::translate_literal($chinese, $english)
    };
    ($chinese:literal, $english:literal; $($args:tt)*) => {
        if matches!(
            $crate::locale::current(),
            $crate::locale::Language::Chinese | $crate::locale::Language::TraditionalChinese
        ) {
            format!($chinese, $($args)*)
        } else {
            format!($english, $($args)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_five_languages_and_roundtrips_keys() {
        for lang in Language::ALL {
            assert_eq!(Language::parse(lang.key()), lang);
            if lang != Language::Auto {
                assert_eq!(Language::parse(lang.bcp47()), lang);
            }
        }
        assert_eq!(Language::parse("system"), Language::Auto);
        assert_ne!(Language::Auto.resolve(), Language::Auto);
        assert_eq!(Language::parse("zh-Hant"), Language::TraditionalChinese);
        assert_eq!(Language::parse("unknown"), Language::Chinese);
    }

    #[test]
    fn all_embedded_locale_packs_load_and_translate() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for lang in Language::ALL {
            assert!(!pack(lang).is_empty(), "语言包 {:?} 不应为空", lang);
        }
        set(Language::Chinese);
        assert_eq!(crate::tr!("检查更新", "Check for updates"), "检查更新");
        set(Language::TraditionalChinese);
        assert_eq!(crate::tr!("检查更新", "Check for updates"), "檢查更新");
        assert_eq!(translate_text("无线键盘连接成功").as_ref(), "無線鍵盤連接成功");
        assert_eq!(translate_text("今天通知系统与剪贴板设置").as_ref(), "今天通知系統與剪貼板設置");
        set(Language::English);
        assert_eq!(crate::tr!("检查更新", "Check for updates"), "Check for updates");
        assert!(is_english());
        assert_eq!(translate_text("发现新版本 v4.7.4 · 查看更新").as_ref(), "New version v4.7.4 · View update");
        set(Language::Japanese);
        assert_eq!(crate::tr!("检查更新", "Check for updates"), "アップデートを確認");
        set(Language::Korean);
        assert_eq!(crate::tr!("检查更新", "Check for updates"), "업데이트 확인");
        set(Language::English);
        assert_eq!(translate_text("已连接 1 台显示设备").as_ref(), "1 display connected");
        assert_eq!(translate_text("已连接 2 台显示设备").as_ref(), "2 displays connected");
        assert_eq!(translate_text("关闭").as_ref(), "Off");
        assert_eq!(translate_text("关闭窗口").as_ref(), "Close");
        set(Language::Chinese);
    }

    #[test]
    fn five_language_island_regression_suite() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base_keys: std::collections::HashSet<&String> = pack(Language::Chinese).keys().collect();
        for lang in [
            Language::TraditionalChinese,
            Language::English,
            Language::Japanese,
            Language::Korean,
        ] {
            let keys: std::collections::HashSet<&String> = pack(lang).keys().collect();
            assert_eq!(keys, base_keys, "语言包 {:?} 与简体中文键集合不一致", lang);
            if matches!(lang, Language::English | Language::Korean) {
                for (k, v) in pack(lang) {
                    assert!(
                        !contains_cjk(v),
                        "语言包 {:?} 词条 {:?} 含残留汉字: {:?}",
                        lang,
                        k,
                        v
                    );
                }
            }
        }
        let samples = [
            "数据源：彩云街道源 · 14:01 更新",
            " · 下次 14:45",
            "15:01 提醒",
            "Gemini 5 小时",
            "Gemini 每周",
            "in 3 天 0h",
            "41次循环",
            "815 点",
            "有新消息 · 请到微信查看",
            "课堂进度 12% · 16:10 结束",
            "充+40.3W · 机37.9W · 14 分钟",
            "输入 78.3 W",
        ];
        for lang in [Language::English, Language::Korean] {
            set(lang);
            for s in samples {
                let out = translate_text(s);
                assert!(
                    !contains_cjk(out.as_ref()),
                    "动态文本 {:?} 在 {:?} 下仍有汉字残留: {:?}",
                    s,
                    lang,
                    out
                );
            }
        }
        set(Language::Chinese);
    }
}
