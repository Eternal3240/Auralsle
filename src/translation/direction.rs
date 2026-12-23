//! 移植自 fly-island (`src-tauri/src/translation/direction.rs`)：
//! 25 种语言定义与自动中英方向判定（忽略反引号代码、URL 和邮箱地址）。

/// 全部支持的语言列表：(API 语言代码, 英文名, 中文显示名)。
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("zh-CN", "Simplified Chinese", "简体中文"),
    ("zh-TW", "Traditional Chinese", "繁体中文"),
    ("en", "English", "英语"),
    ("ja", "Japanese", "日语"),
    ("ko", "Korean", "韩语"),
    ("es", "Spanish", "西班牙语"),
    ("fr", "French", "法语"),
    ("de", "German", "德语"),
    ("it", "Italian", "意大利语"),
    ("pt", "Portuguese", "葡萄牙语"),
    ("ru", "Russian", "俄语"),
    ("uk", "Ukrainian", "乌克兰语"),
    ("ar", "Arabic", "阿拉伯语"),
    ("hi", "Hindi", "印地语"),
    ("id", "Indonesian", "印度尼西亚语"),
    ("vi", "Vietnamese", "越南语"),
    ("th", "Thai", "泰语"),
    ("tr", "Turkish", "土耳其语"),
    ("nl", "Dutch", "荷兰语"),
    ("pl", "Polish", "波兰语"),
    ("ms", "Malay", "马来语"),
    ("sv", "Swedish", "瑞典语"),
    ("cs", "Czech", "捷克语"),
    ("fa", "Persian", "波斯语"),
    ("he", "Hebrew", "希伯来语"),
];

pub fn display_label(code: &str) -> &'static str {
    if code == "auto" {
        return "自动";
    }
    LANGUAGES
        .iter()
        .find(|(id, _, _)| *id == code)
        .map_or("自动", |(_, _, zh)| *zh)
}

pub fn languages(direction: &str, text: &str) -> Option<(&'static str, &'static str)> {
    if let Some((source, target)) = direction.split_once('/') {
        let source = if source == "auto" {
            "auto"
        } else {
            language(source)?.0
        };
        let target = match target {
            "auto" if source == "auto" => return languages("auto", text),
            "auto" if matches!(source, "zh-CN" | "zh-TW") => "en",
            "auto" => "zh-CN",
            _ => language(target)?.0,
        };
        return Some((source, target));
    }
    Some(match direction {
        "auto" if auto_target(text) == "en" => ("zh-CN", "en"),
        "auto" | "en-zh" => ("en", "zh-CN"),
        "zh-en" => ("zh-CN", "en"),
        "es-en" => ("es", "en"),
        "en-es" => ("en", "es"),
        "ja-en" => ("ja", "en"),
        "en-ja" => ("en", "ja"),
        "ko-en" => ("ko", "en"),
        "en-ko" => ("en", "ko"),
        _ => return None,
    })
}

pub fn language_name(code: &str) -> &str {
    language(code).map_or(code, |(_, name)| name)
}

fn language(code: &str) -> Option<(&'static str, &'static str)> {
    LANGUAGES
        .iter()
        .find(|(id, _, _)| *id == code)
        .map(|(id, name, _)| (*id, *name))
}

/// 汉字信息密度约为英文单词的 1.5 倍：汉字数 >= 英文词数 * 1.5 判为中文文本。
const HAN_PER_WORD: f64 = 1.5;

/// "auto" 模式下的目标语言："en" 或 "zh"。
pub fn auto_target(text: &str) -> &'static str {
    let (han, words) = count_scripts(text);
    let is_chinese = if han == 0 && words == 0 {
        text.chars().any(is_han)
    } else {
        han as f64 >= words as f64 * HAN_PER_WORD
    };
    if is_chinese {
        "en"
    } else {
        "zh"
    }
}

fn count_scripts(text: &str) -> (usize, usize) {
    let mut prose = String::with_capacity(text.len());
    let mut in_code = false;
    for ch in text.chars() {
        if ch == '`' {
            in_code = !in_code;
            prose.push(' ');
        } else if in_code {
            continue;
        } else if matches!(
            ch,
            '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FF0F}' | '\u{FF1A}'..='\u{FF20}'
        ) {
            prose.push(' ');
        } else {
            prose.push(ch);
        }
    }

    let (mut han, mut words) = (0, 0);
    for token in prose
        .split_whitespace()
        .filter(|token| !is_link_or_address(token))
    {
        let mut in_word = false;
        for ch in token.chars() {
            if is_han(ch) {
                han += 1;
                in_word = false;
            } else if is_latin_letter(ch) {
                if !in_word {
                    words += 1;
                }
                in_word = true;
            } else {
                in_word = false;
            }
        }
    }
    (han, words)
}

fn is_link_or_address(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("://")
        || lower.starts_with("www.")
        || token
            .split_once('@')
            .is_some_and(|(name, domain)| !name.is_empty() && domain.contains('.'))
}

fn is_latin_letter(ch: char) -> bool {
    ch.is_ascii_alphabetic() || (ch.is_alphabetic() && ('\u{00C0}'..='\u{024F}').contains(&ch))
}

fn is_han(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2EBEF}'
    )
}

fn is_kana(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

fn is_hangul(ch: char) -> bool {
    matches!(ch, '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}')
}

fn is_cyrillic(ch: char) -> bool {
    matches!(ch, '\u{0400}'..='\u{04FF}')
}

fn looks_like_code(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let has_error_or_stack = low.contains("traceback")
        || low.contains("exception:")
        || low.contains("panicked at")
        || low.contains("error[")
        || low.contains("syntaxerror")
        || low.contains("typeerror")
        || low.contains("referenceerror")
        || low.contains("nullpointerexception");
    if has_error_or_stack {
        return true;
    }

    let mut score = 0usize;
    for kw in [
        "fn ", "pub fn ", "impl ", "struct ", "enum ", "def ", "class ", "function ",
        "const ", "let mut ", "import ", "#include", "-> ", " => ", "::", "&&", "||",
        "ORG ", "MOV ", "LOOP:", "JMP ", "SELECT ", "FROM ",
    ] {
        if text.contains(kw) {
            score += 2;
        }
    }
    let braces = text.chars().filter(|c| matches!(c, '{' | '}' | ';')).count();
    let lines = text.lines().count();
    if braces >= 2 && lines >= 2 {
        score += 2;
    } else if text.contains('(') && text.contains(')') && text.contains(';') {
        score += 2;
    }
    score >= 2
}

/// 自动检测输入文本徽标（代码 / 日语 / 韩语 / 俄语 / 中文 / 英文）。
pub fn detect_source_badge(text: &str) -> Option<&'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if looks_like_code(trimmed) {
        return Some("代码");
    }
    if trimmed.chars().any(is_kana) {
        return Some("日语");
    }
    if trimmed.chars().any(is_hangul) {
        return Some("韩语");
    }
    if trimmed.chars().any(is_cyrillic) {
        return Some("俄语");
    }
    let (han, words) = count_scripts(trimmed);
    if (han == 0 && words == 0 && trimmed.chars().any(is_han))
        || (han > 0 && han as f64 >= words as f64 * HAN_PER_WORD)
    {
        Some("中文")
    } else if words > 0 {
        Some("英文")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_source_badge_identifies_languages_and_code() {
        assert_eq!(detect_source_badge("   "), None);
        assert_eq!(detect_source_badge("你好，世界"), Some("中文"));
        assert_eq!(detect_source_badge("Good morning, how are you today?"), Some("英文"));
        assert_eq!(detect_source_badge("おはようございます"), Some("日语"));
        assert_eq!(detect_source_badge("안녕하세요"), Some("韩语"));
        assert_eq!(detect_source_badge("Привет мир"), Some("俄语"));
        assert_eq!(
            detect_source_badge("fn main() {\n    println!(\"hi\");\n}"),
            Some("代码")
        );
        assert_eq!(
            detect_source_badge("ORG 0000H\n    MOV R0,#7FH\nLOOP: MOV @R0,#0"),
            Some("代码")
        );
    }
}
