//! 只读解析 Windows「手机连接 (Phone Link)」本地卡片状态文件，获取手机实时电量与充电状态。
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

const PACKAGE_PREFIX: &str = "Microsoft.YourPhone_";
const UNVERIFIED_AGE: Duration = Duration::from_secs(30 * 60);
const MAX_AGE: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PhoneLinkReading {
    pub name: String,
    pub percent: u8,
    pub charging: bool,
}

pub(super) fn parse_card_json(json: &str) -> Option<PhoneLinkReading> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut texts = Vec::new();
    let mut spoken = Vec::new();
    collect_texts(&val, &mut texts, &mut spoken);

    let percent = texts.iter().find_map(|t| parse_percent(t))?;
    let name = pick_phone_name(&texts, &spoken);
    let charging = detect_charging(&texts);
    Some(PhoneLinkReading {
        name,
        percent,
        charging,
    })
}

fn collect_texts(val: &serde_json::Value, texts: &mut Vec<String>, spoken: &mut Vec<String>) {
    match val {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if let Some(s) = v.as_str() {
                    if matches!(
                        k.to_ascii_lowercase().as_str(),
                        "text" | "title" | "tooltip" | "alttext" | "speak"
                    ) {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            texts.push(trimmed.to_owned());
                            if k.eq_ignore_ascii_case("speak") {
                                spoken.push(trimmed.to_owned());
                            }
                        }
                    }
                } else {
                    collect_texts(v, texts, spoken);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_texts(item, texts, spoken);
            }
        }
        _ => {}
    }
}

fn parse_percent(text: &str) -> Option<u8> {
    let t = text.trim();
    let num = t.strip_suffix('%')?.trim();
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val: u16 = num.parse().ok()?;
    (val <= 100).then_some(val as u8)
}

fn detect_charging(texts: &[String]) -> bool {
    const NOT_CHARGING: &[&str] = &[
        "discharging",
        "not charging",
        "未充电",
        "未充電",
        "不充电",
        "没有充电",
        "放电",
        "放電",
    ];
    const CHARGING: &[&str] = &[
        "charging",
        "正在充电",
        "正在充電",
        "充电中",
        "充電中",
        "已接通电源",
        "已接通電源",
    ];
    for t in texts {
        let low = t.to_ascii_lowercase();
        if NOT_CHARGING.iter().any(|w| low.contains(w)) {
            return false;
        }
    }
    for t in texts {
        let low = t.to_ascii_lowercase();
        if CHARGING.iter().any(|w| low.contains(w)) {
            return true;
        }
    }
    false
}

fn pick_phone_name(texts: &[String], spoken: &[String]) -> String {
    for line in spoken {
        if let Some(pos) = line.find(" - ").or_else(|| line.find(" – ")) {
            let head = line[..pos].trim();
            if looks_like_phone_name(head) {
                return head.to_owned();
            }
        }
    }
    for t in texts {
        if looks_like_phone_name(t) {
            return t.clone();
        }
    }
    "手机".to_owned()
}

fn looks_like_phone_name(text: &str) -> bool {
    let len = text.chars().count();
    if !(2..=60).contains(&len) || parse_percent(text).is_some() {
        return false;
    }
    let low = text.to_ascii_lowercase();
    if low.contains("charging")
        || low.contains("discharging")
        || low.contains("充电")
        || low.contains("放電")
    {
        return false;
    }
    if text.ends_with('。') || text.ends_with('.') || text.ends_with('!') || text.ends_with('！') {
        return false;
    }
    if is_interface_text(&low) {
        return false;
    }
    text.chars().any(|c| c.is_alphanumeric())
}

fn is_interface_text(low: &str) -> bool {
    const CJK_UI: &[&str] = &[
        "手机连接",
        "打开",
        "设置",
        "电池",
        "蓝牙",
        "短信",
        "呼叫",
        "照片",
        "发送文件",
        "最近",
        "功能",
        "连接",
        "不可用",
    ];
    const ASCII_UI: &[&str] = &[
        "phone link",
        "open",
        "settings",
        "battery",
        "bluetooth",
        "messages",
        "call",
        "photos",
        "send files",
        "recent",
        "features",
        "connect",
        "unavailable",
    ];
    let letters: usize = low.chars().filter(|c| c.is_alphanumeric()).count();
    if letters == 0 {
        return true;
    }
    let mut claimed = 0usize;
    for w in CJK_UI {
        if low.contains(w) {
            claimed += w.chars().count();
        }
    }
    for w in ASCII_UI {
        if let Some(pos) = low.find(w) {
            let before_ok = pos == 0
                || !low.as_bytes()[pos - 1].is_ascii_alphanumeric();
            let after_idx = pos + w.len();
            let after_ok = after_idx >= low.len()
                || !low.as_bytes()[after_idx].is_ascii_alphanumeric();
            if before_ok && after_ok {
                claimed += w.len();
            }
        }
    }
    claimed > 0 && claimed * 2 >= letters
}

pub(super) fn read_phone_link(now: Instant) -> Vec<Device> {
    let Some(path) = newest_card_path() else {
        return Vec::new();
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    let Ok(modified) = meta.modified() else {
        return Vec::new();
    };
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO);
    if age > MAX_AGE {
        return Vec::new();
    }
    if age > UNVERIFIED_AGE && !phone_link_process_alive() {
        return Vec::new();
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Some(reading) = parse_card_json(&raw) else {
        return Vec::new();
    };
    let id = format!("phonelink:{}", reading.name.to_ascii_lowercase());
    vec![Device {
        id,
        name: reading.name,
        battery: Some(reading.percent),
        kind: DeviceKind::Phone,
        reading: Some(BatteryReading::new(
            reading.percent,
            BatterySource::PhoneLink,
            now,
            Some(reading.charging),
        )),
        connected: true,
        ..Default::default()
    }]
}

fn newest_card_path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let packages = Path::new(&local).join("Packages");
    let entries = std::fs::read_dir(packages).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if !name_s.starts_with(PACKAGE_PREFIX) {
            continue;
        }
        let candidate = entry
            .path()
            .join("LocalState")
            .join("StartMenu")
            .join("StartMenuCompanion.json");
        if let Ok(m) = std::fs::metadata(&candidate) {
            if let Ok(t) = m.modified() {
                if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                    best = Some((t, candidate));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(windows)]
fn phone_link_process_alive() -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let _guard = unsafe { windows::core::Owned::new(snap) };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            if name.eq_ignore_ascii_case("PhoneExperienceHost.exe") {
                return true;
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    false
}

#[cfg(not(windows))]
fn phone_link_process_alive() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_phone_link_adaptive_card_percent_name_and_charging() {
        let json = r#"{
            "type": "AdaptiveCard",
            "speak": "Xiaomi 15 Ultra - connected to your PC",
            "body": [
                { "type": "TextBlock", "text": "手机连接" },
                { "type": "TextBlock", "text": "84%", "tooltip": "正在充电" }
            ]
        }"#;
        let parsed = parse_card_json(json).expect("应解析 Phone Link 电量卡片");
        assert_eq!(parsed.name, "Xiaomi 15 Ultra");
        assert_eq!(parsed.percent, 84);
        assert!(parsed.charging);

        let discharging = r#"{
            "body": [
                { "text": "OnePlus Open" },
                { "text": "63%", "tooltip": "Discharging" }
            ]
        }"#;
        let p2 = parse_card_json(discharging).unwrap();
        assert_eq!(p2.name, "OnePlus Open");
        assert_eq!(p2.percent, 63);
        assert!(!p2.charging);
    }
}
