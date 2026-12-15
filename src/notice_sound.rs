//! BrimDeck 通知提示音合成引擎、自定义音频导入管理与后台播放器：
//! - 纯数学合成全部 14 种「闪动」短音（drop/ding/duo/arp/knock/chord/pluck/soft/glass/blip/bloom/finish/request/query）
//!   与全部 11 种「常驻」无缝循环提示音（marimba/chimes/morning/phone/beeps/sonar/ask/door/pager/harp/waiting）
//! - 支持导入本地 `.wav` / `.mp3` / `.m4a` / `.aac` / `.flac` / `.wma`（单文件 <= 50 MB）到 `%APPDATA%\Auralsle\sounds\{flash,stay}\`
//! - 后台线程单声道抢占播放、120ms 平滑淡出、二次方感知音量 `(volume/100)^2`

use std::collections::HashSet;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

pub const SYNTH_SAMPLE_RATE: u32 = 44_100;
const TAIL_SECS: f64 = 2.2;
pub const DEFAULT_SHORT_SOUND: &str = "drop";
pub const DEFAULT_LOOP_SOUND: &str = "marimba";
pub const SOUND_NONE: &str = "";
pub const FILE_PREFIX: &str = "file:";
pub const DEFAULT_VOLUME: u8 = 70;
pub const MAX_IMPORT_BYTES: u64 = 50 * 1024 * 1024;
pub const ONCE_LIMIT_SECS: f64 = 10.0;
pub const SUPPORTED_EXTENSIONS: &[&str] = &[".wav", ".mp3", ".m4a", ".aac", ".flac", ".wma"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundKind {
    Short,
    Loop,
}

impl SoundKind {
    pub fn folder_name(self) -> &'static str {
        match self {
            Self::Short => "flash",
            Self::Loop => "stay",
        }
    }

    pub fn default_id(self) -> &'static str {
        match self {
            Self::Short => DEFAULT_SHORT_SOUND,
            Self::Loop => DEFAULT_LOOP_SOUND,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuiltInSoundInfo {
    pub id: &'static str,
    pub kind: SoundKind,
    pub zh: &'static str,
    pub en: &'static str,
}

impl BuiltInSoundInfo {
    pub fn display_name(&self) -> &'static str {
        self.zh
    }
}

pub const BUILTIN_SOUNDS: &[BuiltInSoundInfo] = &[
    // 14 种「闪动」短音
    BuiltInSoundInfo { id: "drop", kind: SoundKind::Short, zh: "水滴", en: "Drop" },
    BuiltInSoundInfo { id: "ding", kind: SoundKind::Short, zh: "叮", en: "Ding" },
    BuiltInSoundInfo { id: "duo", kind: SoundKind::Short, zh: "双音", en: "Two notes" },
    BuiltInSoundInfo { id: "arp", kind: SoundKind::Short, zh: "琶音", en: "Arpeggio" },
    BuiltInSoundInfo { id: "knock", kind: SoundKind::Short, zh: "轻敲", en: "Knock" },
    BuiltInSoundInfo { id: "chord", kind: SoundKind::Short, zh: "和弦", en: "Chord" },
    BuiltInSoundInfo { id: "pluck", kind: SoundKind::Short, zh: "拨弦", en: "Pluck" },
    BuiltInSoundInfo { id: "soft", kind: SoundKind::Short, zh: "柔和", en: "Soft" },
    BuiltInSoundInfo { id: "glass", kind: SoundKind::Short, zh: "玻璃", en: "Glass" },
    BuiltInSoundInfo { id: "blip", kind: SoundKind::Short, zh: "电子", en: "Digital" },
    BuiltInSoundInfo { id: "bloom", kind: SoundKind::Short, zh: "绽放", en: "Bloom" },
    BuiltInSoundInfo { id: "finish", kind: SoundKind::Short, zh: "完成", en: "Finished" },
    BuiltInSoundInfo { id: "request", kind: SoundKind::Short, zh: "请求", en: "Request" },
    BuiltInSoundInfo { id: "query", kind: SoundKind::Short, zh: "提问", en: "Query" },
    // 11 种「常驻」循环提示音
    BuiltInSoundInfo { id: "marimba", kind: SoundKind::Loop, zh: "木琴", en: "Marimba" },
    BuiltInSoundInfo { id: "chimes", kind: SoundKind::Loop, zh: "钟琴", en: "Chimes" },
    BuiltInSoundInfo { id: "morning", kind: SoundKind::Loop, zh: "晨曲", en: "Morning" },
    BuiltInSoundInfo { id: "phone", kind: SoundKind::Loop, zh: "电话铃", en: "Phone" },
    BuiltInSoundInfo { id: "beeps", kind: SoundKind::Loop, zh: "嘀嘀", en: "Beeps" },
    BuiltInSoundInfo { id: "sonar", kind: SoundKind::Loop, zh: "声呐", en: "Sonar" },
    BuiltInSoundInfo { id: "ask", kind: SoundKind::Loop, zh: "询问", en: "Ask" },
    BuiltInSoundInfo { id: "door", kind: SoundKind::Loop, zh: "敲门", en: "Knocking" },
    BuiltInSoundInfo { id: "pager", kind: SoundKind::Loop, zh: "电子铃", en: "Digital bell" },
    BuiltInSoundInfo { id: "harp", kind: SoundKind::Loop, zh: "竖琴", en: "Harp" },
    BuiltInSoundInfo { id: "waiting", kind: SoundKind::Loop, zh: "静候", en: "Waiting" },
];

pub fn sounds_root_dir() -> PathBuf {
    crate::model::config_dir().join("sounds")
}

pub fn sound_group_dir(kind: SoundKind) -> PathBuf {
    sounds_root_dir().join(kind.folder_name())
}

pub fn gain_for_volume(volume_pct: u8) -> f32 {
    let p = (volume_pct.min(100) as f32) / 100.0;
    p * p
}

pub fn parse_imported_id(sound: &str) -> Option<(SoundKind, &str)> {
    let rest = sound.strip_prefix(FILE_PREFIX)?;
    let (group, name) = rest.split_once('/')?;
    if !is_safe_file_name(name) {
        return None;
    }
    match group {
        "flash" => Some((SoundKind::Short, name)),
        "stay" => Some((SoundKind::Loop, name)),
        _ => None,
    }
}

pub fn format_imported_id(kind: SoundKind, file_name: &str) -> String {
    format!("{FILE_PREFIX}{}/{file_name}", kind.folder_name())
}

pub fn normalize_sound_id(sound: Option<&str>, kind: SoundKind) -> String {
    let Some(raw) = sound else {
        return kind.default_id().to_string();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some((file_kind, _)) = parse_imported_id(trimmed) {
        return if file_kind == kind {
            trimmed.to_string()
        } else {
            kind.default_id().to_string()
        };
    }
    if BUILTIN_SOUNDS.iter().any(|s| s.id == trimmed && s.kind == kind) {
        trimmed.to_string()
    } else {
        kind.default_id().to_string()
    }
}

pub fn is_safe_file_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 120 || name.starts_with('.') || name.trim() != name {
        return false;
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

pub fn list_imported_files(kind: SoundKind) -> Vec<String> {
    let dir = sound_group_dir(kind);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| is_safe_file_name(n))
        .collect();
    files.sort_by_key(|n| n.to_ascii_lowercase());
    files
}

fn import_target_name(source: &Path, existing: &[String]) -> String {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_else(|| ".wav".to_string());
    let mut stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sound")
        .trim()
        .trim_start_matches('.')
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    if stem.is_empty() {
        stem = "sound".to_string();
    }
    if stem.chars().count() > 80 {
        stem = stem.chars().take(80).collect::<String>().trim().to_string();
    }
    let taken: HashSet<String> = existing.iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut candidate = format!("{stem}{ext}");
    let mut num = 2usize;
    while taken.contains(&candidate.to_ascii_lowercase()) {
        candidate = format!("{stem} ({num}){ext}");
        num += 1;
    }
    candidate
}

pub fn import_sound_file(kind: SoundKind, source: &Path) -> Result<String, String> {
    let meta = fs::metadata(source).map_err(|e| format!("无法读取文件: {e}"))?;
    if !meta.is_file() {
        return Err("所选路径不是有效文件".to_string());
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err("文件超过 50 MB，无法导入。".to_string());
    }
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default();
    if !SUPPORTED_EXTENSIONS.contains(&ext.as_str()) {
        return Err("无法播放这个文件。支持 WAV、MP3、M4A、AAC、FLAC、WMA。".to_string());
    }
    let folder = sound_group_dir(kind);
    fs::create_dir_all(&folder).map_err(|e| format!("无法创建音频目录: {e}"))?;
    let initial_name = import_target_name(source, &[]);
    let initial_target = folder.join(&initial_name);
    if let (Ok(canon_src), Ok(canon_dst)) = (fs::canonicalize(source), fs::canonicalize(&initial_target)) {
        if canon_src == canon_dst {
            return Ok(format_imported_id(kind, &initial_name));
        }
    }
    if initial_target.is_file()
        && fs::metadata(&initial_target).is_ok_and(|m| m.len() == meta.len())
    {
        return Ok(format_imported_id(kind, &initial_name));
    }
    let existing = list_imported_files(kind);
    let final_name = import_target_name(source, &existing);
    let target = folder.join(&final_name);
    fs::copy(source, &target).map_err(|e| format!("无法复制文件: {e}"))?;
    Ok(format_imported_id(kind, &final_name))
}

#[cfg(windows)]
pub fn open_sounds_folder() {
    let root = sounds_root_dir();
    let _ = fs::create_dir_all(root.join("flash"));
    let _ = fs::create_dir_all(root.join("stay"));
    let wide: Vec<u16> = root
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

#[cfg(not(windows))]
pub fn open_sounds_folder() {}

// =========================================================================
// Pure-Math Synth (NoticeSoundSynth 精确移植)
// =========================================================================

#[derive(Clone, Debug)]
pub struct SoundClip {
    /// 44.1kHz 立体声交织样本 [-1.0, 1.0]
    pub samples: Vec<f32>,
    pub is_loop: bool,
}

impl SoundClip {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }
}

struct Track {
    left: Vec<f32>,
    right: Vec<f32>,
    ring: bool,
}

impl Track {
    fn new(seconds: f64, ring: bool) -> Self {
        let len = ((seconds * SYNTH_SAMPLE_RATE as f64).round() as usize).max(1);
        Self {
            left: vec![0.0; len],
            right: vec![0.0; len],
            ring,
        }
    }

    fn len(&self) -> usize {
        self.left.len()
    }

    fn add(&mut self, index: usize, l: f64, r: f64) {
        let len = self.left.len();
        let idx = if self.ring {
            index % len
        } else if index < len {
            index
        } else {
            return;
        };
        self.left[idx] += l as f32;
        self.right[idx] += r as f32;
    }

    fn finish(mut self, peak: f64) -> Vec<f32> {
        let mut loudest = 0.0f32;
        for i in 0..self.left.len() {
            loudest = loudest.max(self.left[i].abs().max(self.right[i].abs()));
        }
        if loudest <= 0.0 {
            return vec![0.0; self.left.len() * 2];
        }
        let mut length = self.left.len();
        if !self.ring {
            let mut last = self.left.len() - 1;
            let threshold = loudest * 0.01;
            while last > 0 && self.left[last].abs() < threshold && self.right[last].abs() < threshold {
                last -= 1;
            }
            length = self
                .left
                .len()
                .min(last + 1 + (0.06 * SYNTH_SAMPLE_RATE as f64) as usize);
            let fade = length.min((0.06 * SYNTH_SAMPLE_RATE as f64) as usize);
            if fade > 0 {
                for i in 0..fade {
                    let part = (i as f32) / (fade as f32);
                    let idx = length - 1 - i;
                    self.left[idx] *= part;
                    self.right[idx] *= part;
                }
            }
        }
        let scale = (peak as f32) / loudest;
        let mut samples = Vec::with_capacity(length * 2);
        for i in 0..length {
            samples.push(self.left[i] * scale);
            samples.push(self.right[i] * scale);
        }
        samples
    }
}

#[inline]
fn hz(midi: i32) -> f64 {
    440.0 * 2.0f64.powf((midi as f64 - 69.0) / 12.0)
}

#[inline]
fn pan(gain: f64, p: f64) -> (f64, f64) {
    (gain * ((p + 1.0) * PI / 4.0).cos(), gain * ((p + 1.0) * PI / 4.0).sin())
}

const PARTIAL_BELL: &[(f64, f64, f64)] =
    &[(1.0, 1.0, 0.55), (2.756, 0.32, 0.28), (5.404, 0.16, 0.14), (8.933, 0.07, 0.07)];
const PARTIAL_MARIMBA: &[(f64, f64, f64)] = &[(1.0, 1.0, 0.32), (4.0, 0.22, 0.07), (10.0, 0.06, 0.025)];
const PARTIAL_KALIMBA: &[(f64, f64, f64)] =
    &[(1.0, 1.0, 0.45), (2.0, 0.16, 0.22), (3.0, 0.07, 0.12), (5.42, 0.14, 0.035)];
const PARTIAL_GLASS: &[(f64, f64, f64)] = &[(1.0, 1.0, 0.38), (2.0, 0.1, 0.2), (3.0, 0.03, 0.1)];
const PARTIAL_WOOD: &[(f64, f64, f64)] = &[(1.0, 1.0, 0.055), (2.57, 0.35, 0.03), (5.2, 0.15, 0.015)];
const PARTIAL_TRILL: &[(f64, f64, f64)] = &[(1.0, 1.0, 0.07), (2.0, 0.3, 0.045), (3.0, 0.12, 0.03)];
const PARTIAL_PLUCKED: &[(f64, f64, f64)] = &[
    (1.0, 1.0, 0.45),
    (2.0, 0.45, 0.28),
    (3.0, 0.25, 0.18),
    (4.0, 0.14, 0.12),
    (5.0, 0.08, 0.08),
    (6.0, 0.05, 0.05),
];
const PARTIAL_SINE: &[(f64, f64, f64)] = &[(1.0, 1.0, 0.3), (2.0, 0.06, 0.15)];
const PARTIAL_TINK: &[(f64, f64, f64)] =
    &[(1.0, 1.0, 0.3), (2.32, 0.35, 0.14), (4.25, 0.18, 0.07), (6.63, 0.08, 0.035)];
const PARTIAL_BLIP: &[(f64, f64, f64)] =
    &[(1.0, 1.0, 0.06), (3.0, 0.3, 0.045), (5.0, 0.15, 0.03), (7.0, 0.08, 0.02)];

fn tone(
    track: &mut Track,
    at: f64,
    freq: f64,
    gain: f64,
    pan_pos: f64,
    partials: &[(f64, f64, f64)],
    stretch: f64,
) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let (left, right) = pan(gain, pan_pos);
    let first = (at * rate).round() as usize;
    let shorter = (660.0 / freq).powf(0.35).clamp(0.5, 1.6);
    let rise = (0.003 * rate) as usize;
    for &(ratio, amp, tau) in partials {
        let f = freq * ratio;
        let lasts = tau * stretch * shorter;
        if f >= rate * 0.45 {
            continue;
        }
        let count = (lasts * 6.9 * rate) as usize;
        let step = 2.0 * PI * f / rate;
        let decay = (-1.0 / (lasts * rate)).exp();
        let mut level = amp;
        for i in 0..count {
            let env = if i < rise { (i as f64) / (rise as f64) } else { 1.0 };
            let val = (step * i as f64).sin() * level * env;
            level *= decay;
            track.add(first + i, val * left, val * right);
        }
    }
}

fn glide(
    track: &mut Track,
    at: f64,
    from: f64,
    to: f64,
    bend: f64,
    tau: f64,
    gain: f64,
    pan_pos: f64,
) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let (left, right) = pan(gain, pan_pos);
    let first = (at * rate).round() as usize;
    let count = (tau * 6.9 * rate) as usize;
    let rise = (0.004 * rate) as usize;
    let mut phase = 0.0;
    let mut level = 1.0;
    let decay = (-1.0 / (tau * rate)).exp();
    let mut offset = from - to;
    let slide = (-1.0 / (bend * rate)).exp();
    for i in 0..count {
        phase += 2.0 * PI * (to + offset) / rate;
        offset *= slide;
        let env = if i < rise { (i as f64) / (rise as f64) } else { 1.0 };
        let val = phase.sin() * level * env;
        level *= decay;
        track.add(first + i, val * left, val * right);
    }
}

fn key_tone(track: &mut Track, at: f64, freq: f64, gain: f64, pan_pos: f64, tau: f64) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let (left, right) = pan(gain, pan_pos);
    let first = (at * rate).round() as usize;
    let count = (tau * 6.2 * rate) as usize;
    let rise = (0.004 * rate) as usize;
    let step = 2.0 * PI * freq / rate;
    let mut level = 1.0;
    let decay = (-1.0 / (tau * rate)).exp();
    let mut bend = 1.1;
    let bend_decay = (-1.0 / (0.22 * rate)).exp();
    let mut strike = 0.12;
    let strike_decay = (-1.0 / (0.05 * rate)).exp();
    for i in 0..count {
        let theta = step * i as f64;
        let env = if i < rise { (i as f64) / (rise as f64) } else { 1.0 };
        let val = ((theta + (bend + 0.15) * theta.sin()).sin() + strike * (theta * 7.0).sin())
            * level
            * env;
        level *= decay;
        bend *= bend_decay;
        strike *= strike_decay;
        track.add(first + i, val * left, val * right);
    }
}

fn pad(
    track: &mut Track,
    at: f64,
    freq: f64,
    attack: f64,
    lasts: f64,
    gain: f64,
    pan_pos: f64,
) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let (left, right) = pan(gain, pan_pos);
    let first = (at * rate).round() as usize;
    let rise = ((attack * rate) as usize).max(1);
    let count = rise + (lasts * 6.9 * rate) as usize;
    let low = 2.0 * PI * freq * 2.0f64.powf(-4.0 / 1200.0) / rate;
    let high = 2.0 * PI * freq * 2.0f64.powf(4.0 / 1200.0) / rate;
    let mut level = 1.0;
    let decay = (-1.0 / (lasts * rate)).exp();
    for i in 0..count {
        let shape = if i < rise {
            0.5 - 0.5 * (PI * i as f64 / rise as f64).cos()
        } else {
            let s = level;
            level *= decay;
            s
        };
        let fi = i as f64;
        let val = (0.5 * (low * fi).sin() + 0.5 * (high * fi).sin() + 0.12 * (2.0 * low * fi).sin())
            * shape;
        track.add(first + i, val * left, val * right);
    }
}

fn tap(track: &mut Track, at: f64, gain: f64, seed: u64) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let first = (at * rate).round() as usize;
    let count = (0.012 * rate) as usize;
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut dull = 0.0;
    let mut level = gain;
    let decay = (-1.0 / (0.0025 * rate)).exp();
    for i in 0..count {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let unit = ((state >> 11) as f64) / ((1u64 << 53) as f64);
        dull += 0.35 * (unit * 2.0 - 1.0 - dull);
        track.add(first + i, dull * level * 0.7, dull * level * 0.7);
        level *= decay;
    }
}

fn pluck(track: &mut Track, at: f64, freq: f64, gain: f64, pan_pos: f64, seed: u64, stretch: f64) {
    tap(track, at, gain * 0.12, seed);
    tone(track, at, freq, gain, pan_pos, PARTIAL_PLUCKED, stretch);
}

fn beep(track: &mut Track, at: f64, freq: f64, seconds: f64, gain: f64) {
    let rate = SYNTH_SAMPLE_RATE as f64;
    let (left, right) = pan(gain, 0.0);
    let first = (at * rate).round() as usize;
    let count = (seconds * rate) as usize;
    let edge = (0.008 * rate) as usize;
    let step = 2.0 * PI * freq / rate;
    for i in 0..count {
        let shape = if i < edge {
            0.5 - 0.5 * (PI * i as f64 / edge as f64).cos()
        } else if i >= count.saturating_sub(edge) && edge > 0 {
            0.5 - 0.5 * (PI * (count - i) as f64 / edge as f64).cos()
        } else {
            1.0
        };
        let theta = step * i as f64;
        let val = (theta.sin() + 0.22 * (2.0 * theta).sin() + 0.08 * (3.0 * theta).sin()) * shape;
        track.add(first + i, val * left, val * right);
    }
}

const COMB_DELAYS: &[usize] = &[1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const PASS_DELAYS: &[usize] = &[556, 441, 341, 225];

fn reverberate(track: &mut Track, wet: f64) {
    if wet <= 0.0 {
        return;
    }
    const FEEDBACK: f32 = 0.72;
    const DAMP: f32 = 0.35;
    let length = track.len();
    let rounds = if track.ring {
        1 + ((2.0 * SYNTH_SAMPLE_RATE as f64) / length as f64).ceil() as usize
    } else {
        1
    };
    let mut input = vec![0.0f32; length];
    for i in 0..length {
        input[i] = (track.left[i] + track.right[i]) * 0.015;
    }
    for ear in 0..2 {
        let mut combs: Vec<Vec<f32>> = COMB_DELAYS.iter().map(|&d| vec![0.0; d + ear * 23]).collect();
        let mut passes: Vec<Vec<f32>> = PASS_DELAYS.iter().map(|&d| vec![0.0; d + ear * 23]).collect();
        let mut comb_at = vec![0usize; combs.len()];
        let mut pass_at = vec![0usize; passes.len()];
        let mut kept = vec![0.0f32; combs.len()];
        let mut added = vec![0.0f32; length];
        for round in 0..rounds {
            for i in 0..length {
                let mut sum = 0.0f32;
                for c in 0..combs.len() {
                    let line = &mut combs[c];
                    let idx = comb_at[c];
                    let delayed = line[idx];
                    let held = delayed * (1.0 - DAMP) + kept[c] * DAMP;
                    kept[c] = if held.abs() < 1e-18 { 0.0 } else { held };
                    line[idx] = input[i] + kept[c] * FEEDBACK;
                    comb_at[c] = (idx + 1) % line.len();
                    sum += delayed;
                }
                for p in 0..passes.len() {
                    let line = &mut passes[p];
                    let idx = pass_at[p];
                    let delayed = line[idx];
                    line[idx] = sum + delayed * 0.5;
                    pass_at[p] = (idx + 1) % line.len();
                    sum = delayed - sum;
                }
                if round == rounds - 1 {
                    added[i] = sum;
                }
            }
        }
        let target = if ear == 0 { &mut track.left } else { &mut track.right };
        let amount = (wet * 3.0) as f32;
        for i in 0..length {
            target[i] += added[i] * amount;
        }
    }
}

pub fn render_sound(id: &str, once: bool) -> SoundClip {
    let info = BUILTIN_SOUNDS
        .iter()
        .find(|s| s.id == id)
        .unwrap_or(&BUILTIN_SOUNDS[0]);
    let ring = info.kind == SoundKind::Loop && !once;
    let (seconds, wet, peak): (f64, f64, f64) = match info.id {
        "ding" => (0.1, 0.4, 0.7),
        "duo" => (0.3, 0.35, 0.7),
        "arp" => (0.4, 0.4, 0.7),
        "knock" => (0.3, 0.2, 0.75),
        "chord" => (0.2, 0.45, 0.65),
        "pluck" => (0.12, 0.35, 0.7),
        "soft" => (0.1, 0.4, 0.6),
        "glass" => (0.11, 0.45, 0.65),
        "blip" => (0.14, 0.25, 0.6),
        "bloom" => (0.06, 0.5, 0.6),
        "finish" => (0.13, 0.4, 0.7),
        "request" => (0.41, 0.3, 0.7),
        "query" => (0.36, 0.4, 0.7),
        "marimba" => (4.0, 0.35, 0.7),
        "chimes" => (6.0, 0.5, 0.65),
        "morning" => (8.0, 0.45, 0.65),
        "phone" => (3.0, 0.3, 0.6),
        "beeps" => (1.2, 0.12, 0.5),
        "sonar" => (2.4, 0.6, 0.6),
        "ask" => (2.4, 0.45, 0.65),
        "door" => (2.6, 0.2, 0.75),
        "pager" => (2.0, 0.25, 0.55),
        "harp" => (3.2, 0.45, 0.65),
        "waiting" => (4.0, 0.5, 0.6),
        _ => (0.2, 0.35, 0.7),
    };
    let mut track = Track::new(if ring { seconds } else { seconds + TAIL_SECS }, ring);
    match info.id {
        "ding" => {
            tone(&mut track, 0.0, hz(88), 1.0, 0.0, PARTIAL_BELL, 0.6);
            tone(&mut track, 0.0, hz(76), 0.25, 0.0, PARTIAL_GLASS, 0.6);
        }
        "duo" => {
            tone(&mut track, 0.0, hz(79), 0.9, -0.15, PARTIAL_MARIMBA, 0.7);
            tone(&mut track, 0.0, hz(79), 0.2, -0.15, PARTIAL_BELL, 0.3);
            tone(&mut track, 0.14, hz(84), 1.0, 0.15, PARTIAL_MARIMBA, 0.8);
            tone(&mut track, 0.14, hz(84), 0.22, 0.15, PARTIAL_BELL, 0.35);
        }
        "arp" => {
            for (i, &m) in [74, 81, 86, 90].iter().enumerate() {
                tone(&mut track, i as f64 * 0.085, hz(m), 0.75 + i as f64 * 0.08, -0.3 + i as f64 * 0.2, PARTIAL_KALIMBA, 0.6);
            }
        }
        "knock" => {
            tap(&mut track, 0.0, 0.3, 7);
            tone(&mut track, 0.0, hz(60), 1.0, -0.1, PARTIAL_WOOD, 1.0);
            tone(&mut track, 0.0, hz(72), 0.45, -0.1, PARTIAL_WOOD, 1.0);
            tap(&mut track, 0.15, 0.26, 11);
            tone(&mut track, 0.15, hz(62), 0.9, 0.1, PARTIAL_WOOD, 1.0);
            tone(&mut track, 0.15, hz(74), 0.4, 0.1, PARTIAL_WOOD, 1.0);
        }
        "chord" => {
            for (i, &m) in [72, 79, 84, 88].iter().enumerate() {
                key_tone(&mut track, i as f64 * 0.025, hz(m), 0.7, -0.3 + i as f64 * 0.2, 0.28);
            }
        }
        "pluck" => {
            pluck(&mut track, 0.0, hz(76), 0.85, -0.15, 3, 0.6);
            pluck(&mut track, 0.12, hz(83), 1.0, 0.15, 5, 0.65);
        }
        "soft" => {
            tone(&mut track, 0.0, hz(86), 0.65, -0.1, PARTIAL_SINE, 0.8);
            tone(&mut track, 0.1, hz(81), 1.0, 0.1, PARTIAL_SINE, 0.85);
            tone(&mut track, 0.1, hz(69), 0.25, 0.1, PARTIAL_SINE, 0.85);
        }
        "glass" => {
            tone(&mut track, 0.0, hz(93), 0.85, -0.2, PARTIAL_TINK, 1.0);
            tone(&mut track, 0.11, hz(98), 1.0, 0.2, PARTIAL_TINK, 1.0);
        }
        "blip" => {
            for (i, &m) in [84, 88, 91].iter().enumerate() {
                tone(&mut track, i as f64 * 0.07, hz(m), 0.8 + i as f64 * 0.1, -0.2 + i as f64 * 0.2, PARTIAL_BLIP, 1.0);
            }
        }
        "bloom" => {
            for (i, &m) in [60, 67, 71, 74, 79].iter().enumerate() {
                pad(&mut track, i as f64 * 0.015, hz(m), 0.06, 0.24, if i == 0 { 0.7 } else { 0.5 }, -0.4 + i as f64 * 0.2);
            }
            tone(&mut track, 0.05, hz(91), 0.3, 0.2, PARTIAL_BELL, 0.5);
        }
        "finish" => {
            key_tone(&mut track, 0.0, hz(79), 0.75, -0.15, 0.26);
            key_tone(&mut track, 0.13, hz(84), 1.0, 0.15, 0.3);
            tone(&mut track, 0.13, hz(91), 0.2, 0.15, PARTIAL_SINE, 0.8);
        }
        "request" => {
            for &(start, gain) in &[(0.0, 1.0), (0.3, 0.72)] {
                tone(&mut track, start, hz(84), gain, -0.15, PARTIAL_MARIMBA, 0.8);
                tone(&mut track, start + 0.11, hz(79), gain * 0.9, 0.15, PARTIAL_MARIMBA, 0.8);
            }
        }
        "query" => {
            tone(&mut track, 0.0, hz(76), 0.75, -0.2, PARTIAL_GLASS, 0.8);
            tone(&mut track, 0.14, hz(83), 1.0, 0.2, PARTIAL_GLASS, 0.85);
            tone(&mut track, 0.36, hz(83), 0.3, 0.3, PARTIAL_GLASS, 0.7);
        }
        "marimba" => {
            let notes = [72, 79, 76, 79, 84, 79, 76, 79, 69, 77, 72, 77, 81, 77, 72, 77];
            for (i, &m) in notes.iter().enumerate() {
                let g = if i % 4 == 0 { 1.0 } else if i % 2 == 0 { 0.8 } else { 0.62 };
                let p = if i % 2 == 0 { -0.2 } else { 0.2 };
                tone(&mut track, i as f64 * 0.25, hz(m), g, p, PARTIAL_MARIMBA, 1.3);
            }
            tone(&mut track, 0.0, hz(60), 0.5, 0.0, PARTIAL_MARIMBA, 2.0);
            tone(&mut track, 2.0, hz(65), 0.5, 0.0, PARTIAL_MARIMBA, 2.0);
        }
        "chimes" => {
            let notes = [88, 83, 85, 0, 80, 83, 85, 88, 90, 0, 85, 83];
            for (i, &m) in notes.iter().enumerate() {
                if m > 0 {
                    let g = if i % 4 == 0 { 0.9 } else { 0.7 };
                    let p = if i % 2 == 0 { -0.25 } else { 0.25 };
                    tone(&mut track, i as f64 * 0.5, hz(m), g, p, PARTIAL_BELL, 1.5);
                }
            }
            tone(&mut track, 0.0, hz(64), 0.35, 0.0, PARTIAL_GLASS, 4.0);
            tone(&mut track, 3.0, hz(69), 0.35, 0.0, PARTIAL_GLASS, 4.0);
        }
        "morning" => {
            let chords = [[60, 64, 67, 71], [57, 60, 64, 67], [53, 57, 60, 64], [55, 59, 62, 67]];
            for (c, chord) in chords.iter().enumerate() {
                let seq = [chord[0], chord[1], chord[2], chord[3], chord[1] + 12, chord[3], chord[2], chord[1]];
                for (i, &m) in seq.iter().enumerate() {
                    let g = if i == 0 { 1.0 } else if i == 4 { 0.85 } else { 0.65 };
                    let p = if i % 2 == 0 { -0.2 } else { 0.2 };
                    key_tone(&mut track, c as f64 * 2.0 + i as f64 * 0.25, hz(m), g, p, 0.55);
                }
            }
        }
        "phone" => {
            for &start in &[0.0, 0.6] {
                for i in 0..10 {
                    tone(&mut track, start + i as f64 * 0.04, hz(if i % 2 == 0 { 88 } else { 91 }), 0.8, 0.0, PARTIAL_TRILL, 1.0);
                }
            }
        }
        "beeps" => {
            for i in 0..4 {
                beep(&mut track, i as f64 * 0.13, hz(91), 0.075, 1.0);
            }
        }
        "sonar" => {
            tone(&mut track, 0.0, hz(79), 1.0, 0.0, PARTIAL_SINE, 2.6);
            tone(&mut track, 0.32, hz(79), 0.32, 0.5, PARTIAL_SINE, 2.0);
            tone(&mut track, 0.64, hz(79), 0.14, -0.5, PARTIAL_SINE, 1.6);
        }
        "ask" => {
            key_tone(&mut track, 0.0, hz(74), 0.8, -0.2, 0.4);
            key_tone(&mut track, 0.18, hz(81), 1.0, 0.2, 0.5);
            key_tone(&mut track, 0.9, hz(81), 0.3, 0.3, 0.45);
        }
        "door" => {
            for (i, &m) in [60, 62, 60].iter().enumerate() {
                let at = i as f64 * 0.17;
                tap(&mut track, at, 0.3, 13 + i as u64);
                tone(&mut track, at, hz(m), if i == 2 { 1.0 } else { 0.85 }, -0.1 + i as f64 * 0.1, PARTIAL_WOOD, 1.0);
                tone(&mut track, at, hz(m + 12), 0.4, -0.1 + i as f64 * 0.1, PARTIAL_WOOD, 1.0);
            }
        }
        "pager" => {
            let notes = [88, 91, 96];
            for &(start, gain) in &[(0.0, 1.0), (0.5, 0.65)] {
                for (i, &m) in notes.iter().enumerate() {
                    tone(&mut track, start + i as f64 * 0.09, hz(m), gain * (0.8 + i as f64 * 0.1), -0.2 + i as f64 * 0.2, PARTIAL_BLIP, 1.2);
                }
            }
        }
        "harp" => {
            let runs = [[69, 72, 76, 81], [65, 69, 72, 77]];
            for (r, run) in runs.iter().enumerate() {
                for (i, &m) in run.iter().enumerate() {
                    pluck(&mut track, r as f64 * 1.6 + i as f64 * 0.11, hz(m), 0.7 + i as f64 * 0.1, -0.3 + i as f64 * 0.2, 17 + 4 * r as u64 + i as u64, 1.2);
                }
            }
        }
        "waiting" => {
            let chords = [[53, 60, 64, 69], [55, 62, 67, 71]];
            let bells = [84, 86];
            for (c, chord) in chords.iter().enumerate() {
                for (i, &m) in chord.iter().enumerate() {
                    pad(&mut track, c as f64 * 2.0 + i as f64 * 0.02, hz(m), 0.25, 0.7, if i == 0 { 0.7 } else { 0.5 }, -0.3 + i as f64 * 0.2);
                }
                tone(&mut track, c as f64 * 2.0 + 0.1, hz(bells[c]), 0.35, if c == 0 { 0.3 } else { -0.3 }, PARTIAL_BELL, 1.4);
            }
        }
        _ => {
            glide(&mut track, 0.0, 520.0, 1080.0, 0.035, 0.085, 0.9, -0.1);
            glide(&mut track, 0.13, 760.0, 1560.0, 0.03, 0.07, 0.5, 0.15);
        }
    }
    reverberate(&mut track, wet);
    SoundClip {
        samples: track.finish(peak),
        is_loop: ring,
    }
}

pub fn encode_pcm16_wav(samples: &[f32], gain: f32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // Stereo
    out.extend_from_slice(&SYNTH_SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SYNTH_SAMPLE_RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits/sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let clamped = (s * gain).clamp(-1.0, 1.0);
        let q = (clamped * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

// =========================================================================
// 后台提示音播放器（单声道抢占、120ms 淡出、支持内置合成 + 导入 WAV/MP3/M4A/FLAC/WMA）
// =========================================================================

enum SoundCmd {
    PlayOnce { id: String, volume: u8 },
    StartLoop { id: String, volume: u8 },
    StopLoop,
}

pub struct NoticeSoundPlayer {
    tx: mpsc::Sender<SoundCmd>,
    active_loop: Mutex<Option<String>>,
}

static PLAYER: OnceLock<NoticeSoundPlayer> = OnceLock::new();

pub fn player() -> &'static NoticeSoundPlayer {
    PLAYER.get_or_init(NoticeSoundPlayer::start)
}

impl NoticeSoundPlayer {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel::<SoundCmd>();
        #[cfg(windows)]
        let _ = std::thread::Builder::new()
            .name("auralsle-notice-sound".into())
            .spawn(move || audio_worker(rx));
        #[cfg(not(windows))]
        drop(rx);
        Self {
            tx,
            active_loop: Mutex::new(None),
        }
    }

    pub fn play_once(&self, sound_id: &str, volume_pct: u8) {
        if sound_id.trim().is_empty() || gain_for_volume(volume_pct) <= 0.0001 {
            return;
        }
        // 循环播放期间不被普通短音打断。
        if self.active_loop.lock().is_ok_and(|g| g.is_some()) {
            return;
        }
        let _ = self.tx.send(SoundCmd::PlayOnce {
            id: sound_id.to_string(),
            volume: volume_pct,
        });
    }

    pub fn preview(&self, sound_id: &str, volume_pct: u8) {
        if sound_id.trim().is_empty() || gain_for_volume(volume_pct) <= 0.0001 {
            return;
        }
        *self.active_loop.lock().unwrap() = None;
        let _ = self.tx.send(SoundCmd::PlayOnce {
            id: sound_id.to_string(),
            volume: volume_pct,
        });
    }

    pub fn start_loop(&self, sound_id: &str, volume_pct: u8) {
        if sound_id.trim().is_empty() || gain_for_volume(volume_pct) <= 0.0001 {
            self.stop_loop();
            return;
        }
        {
            let mut guard = self.active_loop.lock().unwrap();
            if guard.as_deref() == Some(sound_id) {
                return;
            }
            *guard = Some(sound_id.to_string());
        }
        let _ = self.tx.send(SoundCmd::StartLoop {
            id: sound_id.to_string(),
            volume: volume_pct,
        });
    }

    pub fn stop_loop(&self) {
        {
            let mut guard = self.active_loop.lock().unwrap();
            if guard.take().is_none() {
                return;
            }
        }
        let _ = self.tx.send(SoundCmd::StopLoop);
    }
}

#[cfg(windows)]
fn cached_clip(id: &str, once: bool) -> Arc<SoundClip> {
    static CLIP_CACHE: OnceLock<Mutex<Vec<((String, bool), Arc<SoundClip>)>>> = OnceLock::new();
    let cache = CLIP_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut list) = cache.lock() {
        if let Some(pos) = list.iter().position(|((k, o), _)| k == id && *o == once) {
            let entry = list.remove(pos);
            let clip = entry.1.clone();
            list.push(entry);
            return clip;
        }
    }
    let built = Arc::new(render_sound(id, once));
    if let Ok(mut list) = cache.lock() {
        list.retain(|((k, o), _)| !(k == id && *o == once));
        list.push(((id.to_string(), once), built.clone()));
        while list.len() > 4 {
            list.remove(0);
        }
    }
    built
}

#[cfg(windows)]
mod win_audio {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::AtomicUsize;

    const WAVE_MAPPER: u32 = u32::MAX;
    const CALLBACK_NULL: u32 = 0;
    const WHDR_DONE: u32 = 0x0000_0001;
    const WHDR_BEGINLOOP: u32 = 0x0000_0004;
    const WHDR_ENDLOOP: u32 = 0x0000_0008;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(
            phwo: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutReset(hwo: *mut c_void) -> u32;
        fn waveOutClose(hwo: *mut c_void) -> u32;
        fn mciSendStringW(
            lpsz_command: *const u16,
            lpsz_return_string: *mut u16,
            cch_return: u32,
            hwnd_callback: *mut c_void,
        ) -> u32;
    }

    fn mci(cmd: &str) -> bool {
        let wide: Vec<u16> = cmd.encode_utf16().chain(Some(0)).collect();
        unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) == 0 }
    }

    fn short_path_string(path: &Path) -> String {
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut buf = vec![0u16; 1024];
        let len = unsafe {
            windows::Win32::Storage::FileSystem::GetShortPathNameW(
                windows::core::PCWSTR(wide.as_ptr()),
                Some(&mut buf),
            )
        };
        if len > 0 && (len as usize) < buf.len() {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            path.to_string_lossy().into_owned()
        }
    }

    pub struct ActiveVoice {
        cancel: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl ActiveVoice {
        pub fn stop(mut self) {
            self.cancel.store(true, Ordering::SeqCst);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    pub fn spawn_voice(sound_id: &str, volume: u8, looping: bool) -> ActiveVoice {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let sound_id = sound_id.to_string();
        let handle = std::thread::Builder::new()
            .name("auralsle-sound-voice".into())
            .spawn(move || {
                let gain = gain_for_volume(volume);
                if gain <= 0.0001 {
                    return;
                }
                if let Some((kind, name)) = parse_imported_id(&sound_id) {
                    let path = sound_group_dir(kind).join(name);
                    if path.is_file() {
                        if path
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
                        {
                            if play_wav_file(&path, gain, looping, &cancel_bg) {
                                return;
                            }
                        } else if play_mci_file(&path, volume, looping, &cancel_bg) {
                            return;
                        }
                    }
                    let fallback = if looping {
                        DEFAULT_LOOP_SOUND
                    } else {
                        DEFAULT_SHORT_SOUND
                    };
                    play_builtin(fallback, gain, looping, &cancel_bg);
                    return;
                }
                play_builtin(&sound_id, gain, looping, &cancel_bg);
            })
            .ok();
        ActiveVoice { cancel, handle }
    }

    fn play_builtin(id: &str, gain: f32, looping: bool, cancel: &AtomicBool) {
        let clip = cached_clip(id, !looping);
        let mut pcm = Vec::with_capacity(clip.samples.len() * 2);
        for &s in &clip.samples {
            let q = ((s * gain).clamp(-1.0, 1.0) * 32767.0).round() as i16;
            pcm.extend_from_slice(&q.to_le_bytes());
        }
        play_pcm_buffer(
            pcm,
            2,
            SYNTH_SAMPLE_RATE,
            16,
            looping && clip.is_loop,
            cancel,
        );
    }

    fn play_wav_file(path: &Path, gain: f32, looping: bool, cancel: &AtomicBool) -> bool {
        let Ok(raw) = fs::read(path) else {
            return false;
        };
        if raw.len() < 44 || &raw[0..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
            return play_mci_file(path, ((gain.sqrt()) * 100.0).round() as u8, looping, cancel);
        }
        let mut pos = 12usize;
        let mut fmt_channels = 0u16;
        let mut fmt_rate = 0u32;
        let mut fmt_bits = 0u16;
        let mut fmt_tag = 0u16;
        let mut data_slice: Option<&[u8]> = None;
        while pos + 8 <= raw.len() {
            let id = &raw[pos..pos + 4];
            let sz = u32::from_le_bytes(raw[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(sz).min(raw.len());
            if id == b"fmt " && body_end - body_start >= 16 {
                let b = &raw[body_start..body_end];
                fmt_tag = u16::from_le_bytes([b[0], b[1]]);
                fmt_channels = u16::from_le_bytes([b[2], b[3]]);
                fmt_rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                fmt_bits = u16::from_le_bytes([b[14], b[15]]);
            } else if id == b"data" {
                data_slice = Some(&raw[body_start..body_end]);
                break;
            }
            pos = body_start + sz + (sz & 1);
        }
        let Some(data) = data_slice else {
            return false;
        };
        if fmt_tag != 1 || fmt_channels == 0 || fmt_rate < 8000 || fmt_bits != 16 {
            return play_mci_file(path, ((gain.sqrt()) * 100.0).round() as u8, looping, cancel);
        }
        let mut scaled = Vec::with_capacity(data.len());
        for ch in data.chunks_exact(2) {
            let sample = i16::from_le_bytes([ch[0], ch[1]]) as f32 * gain;
            let clamped = sample.round().clamp(-32768.0, 32767.0) as i16;
            scaled.extend_from_slice(&clamped.to_le_bytes());
        }
        play_pcm_buffer(scaled, fmt_channels, fmt_rate, 16, looping, cancel);
        true
    }

    fn play_pcm_buffer(
        mut pcm: Vec<u8>,
        channels: u16,
        sample_rate: u32,
        bits_per_sample: u16,
        looping: bool,
        cancel: &AtomicBool,
    ) {
        if pcm.is_empty() {
            return;
        }
        if !looping {
            let max_bytes =
                (ONCE_LIMIT_SECS * sample_rate as f64) as usize * channels as usize * (bits_per_sample as usize / 8);
            if pcm.len() > max_bytes {
                pcm.truncate(max_bytes);
                // 120ms 尾部平滑淡出
                let fade_samples = ((0.12 * sample_rate as f64) as usize * channels as usize).min(pcm.len() / 2);
                let total_samples = pcm.len() / 2;
                for i in 0..fade_samples {
                    let s_idx = total_samples - 1 - i;
                    let scale = (i as f32) / (fade_samples as f32);
                    let raw = i16::from_le_bytes([pcm[s_idx * 2], pcm[s_idx * 2 + 1]]) as f32 * scale;
                    let q = raw.round().clamp(-32768.0, 32767.0) as i16;
                    let bytes = q.to_le_bytes();
                    pcm[s_idx * 2] = bytes[0];
                    pcm[s_idx * 2 + 1] = bytes[1];
                }
            }
        }

        let block_align = channels * (bits_per_sample / 8);
        let fmt = WaveFormatEx {
            w_format_tag: 1,
            n_channels: channels,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: sample_rate * block_align as u32,
            n_block_align: block_align,
            w_bits_per_sample: bits_per_sample,
            cb_size: 0,
        };
        let mut hwo: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL) };
        if rc != 0 || hwo.is_null() {
            return;
        }

        let mut hdr = WaveHdr {
            lp_data: pcm.as_mut_ptr(),
            dw_buffer_length: pcm.len() as u32,
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: if looping { WHDR_BEGINLOOP | WHDR_ENDLOOP } else { 0 },
            dw_loops: if looping { u32::MAX } else { 0 },
            lp_next: std::ptr::null_mut(),
            reserved: 0,
        };

        unsafe {
            if waveOutPrepareHeader(hwo, &mut hdr, std::mem::size_of::<WaveHdr>() as u32) != 0 {
                let _ = waveOutClose(hwo);
                return;
            }
            if waveOutWrite(hwo, &mut hdr, std::mem::size_of::<WaveHdr>() as u32) != 0 {
                let _ = waveOutUnprepareHeader(hwo, &mut hdr, std::mem::size_of::<WaveHdr>() as u32);
                let _ = waveOutClose(hwo);
                return;
            }
            loop {
                if cancel.load(Ordering::Relaxed) {
                    let _ = waveOutReset(hwo);
                    break;
                }
                if !looping && (std::ptr::read_volatile(&hdr.dw_flags) & WHDR_DONE) != 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let _ = waveOutUnprepareHeader(hwo, &mut hdr, std::mem::size_of::<WaveHdr>() as u32);
            let _ = waveOutClose(hwo);
        }
    }

    fn play_mci_file(path: &Path, volume: u8, looping: bool, cancel: &AtomicBool) -> bool {
        static ALIAS_SEQ: AtomicUsize = AtomicUsize::new(1);
        let alias = format!("aura_snd_{}", ALIAS_SEQ.fetch_add(1, Ordering::Relaxed));
        let spath = short_path_string(path);
        if !mci(&format!("open \"{spath}\" type mpegvideo alias {alias}")) {
            return false;
        }
        let vol_mci = ((gain_for_volume(volume) * 1000.0).round() as u32).min(1000);
        let _ = mci(&format!("setaudio {alias} volume to {vol_mci}"));
        let started = mci(&format!(
            "play {alias}{}",
            if looping { " repeat" } else { "" }
        ));
        if !started {
            let _ = mci(&format!("close {alias}"));
            return false;
        }
        let max_wait = if looping {
            std::time::Duration::from_secs(3600)
        } else {
            std::time::Duration::from_secs_f64(ONCE_LIMIT_SECS)
        };
        let t0 = std::time::Instant::now();
        while !cancel.load(Ordering::Relaxed) && t0.elapsed() < max_wait {
            std::thread::sleep(std::time::Duration::from_millis(60));
            if !looping && !mci_is_playing(&alias) {
                break;
            }
        }
        let _ = mci(&format!("stop {alias}"));
        let _ = mci(&format!("close {alias}"));
        true
    }

    fn mci_is_playing(alias: &str) -> bool {
        let cmd: Vec<u16> = format!("status {alias} mode")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut buf = [0u16; 64];
        let rc = unsafe { mciSendStringW(cmd.as_ptr(), buf.as_mut_ptr(), 64, std::ptr::null_mut()) };
        if rc != 0 {
            return false;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).eq_ignore_ascii_case("playing")
    }
}

#[cfg(windows)]
fn audio_worker(rx: mpsc::Receiver<SoundCmd>) {
    let mut current: Option<win_audio::ActiveVoice> = None;
    let mut is_looping = false;
    while let Ok(first) = rx.recv() {
        let mut next = first;
        while let Ok(newer) = rx.try_recv() {
            next = newer;
        }
        match next {
            SoundCmd::PlayOnce { id, volume } => {
                if let Some(prev) = current.take() {
                    prev.stop();
                }
                is_looping = false;
                current = Some(win_audio::spawn_voice(&id, volume, false));
            }
            SoundCmd::StartLoop { id, volume } => {
                if let Some(prev) = current.take() {
                    prev.stop();
                }
                is_looping = true;
                current = Some(win_audio::spawn_voice(&id, volume, true));
            }
            SoundCmd::StopLoop => {
                if is_looping {
                    if let Some(prev) = current.take() {
                        prev.stop();
                    }
                    is_looping = false;
                }
            }
        }
    }
    if let Some(prev) = current.take() {
        prev.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesize_all_builtin_sounds_valid_and_loop_exact() {
        for info in BUILTIN_SOUNDS {
            let clip = render_sound(info.id, false);
            assert!(
                clip.frames() > SYNTH_SAMPLE_RATE as usize / 20,
                "sound {} too short: {} frames",
                info.id,
                clip.frames()
            );
            assert_eq!(clip.is_loop, info.kind == SoundKind::Loop, "sound {}", info.id);
            assert!(
                clip.samples.iter().all(|s| s.is_finite() && s.abs() <= 1.001),
                "sound {} has non-finite or clipped samples",
                info.id
            );
            let peak = clip.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.2, "sound {} peak too quiet: {peak}", info.id);
        }
    }

    #[test]
    fn wav_encoding_and_gain_math() {
        let clip = render_sound("drop", true);
        let wav = encode_pcm16_wav(&clip.samples, gain_for_volume(DEFAULT_VOLUME));
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert!((gain_for_volume(50) - 0.25).abs() < 1e-6);
        assert!((gain_for_volume(100) - 1.0).abs() < 1e-6);
        assert!((gain_for_volume(0) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn normalize_sound_preserves_matching_kind_or_falls_back() {
        assert_eq!(normalize_sound_id(Some("drop"), SoundKind::Short), "drop");
        assert_eq!(normalize_sound_id(Some("marimba"), SoundKind::Short), "drop");
        assert_eq!(normalize_sound_id(Some("marimba"), SoundKind::Loop), "marimba");
        assert_eq!(normalize_sound_id(Some(""), SoundKind::Short), "");
        assert_eq!(normalize_sound_id(None, SoundKind::Loop), "marimba");
        assert_eq!(
            normalize_sound_id(Some("file:flash/ding.mp3"), SoundKind::Short),
            "file:flash/ding.mp3"
        );
        assert_eq!(
            normalize_sound_id(Some("file:flash/ding.mp3"), SoundKind::Loop),
            "marimba"
        );
    }
}
