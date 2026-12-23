//! 笔记本内置电池监测、续航估算、24 小时充电曲线与灵动岛面板（参照 fly-island PR #126）。
use crate::auralsle_ai_status::config::Config;
use crate::paint::{self, alpha, Card, H};
use crate::theme::W;
use eframe::egui::{self, Color32, Stroke};
use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub(crate) const ACCENT: Color32 = Color32::from_rgb(0x8f, 0xd9, 0xa8);

const BATTERY_FLAG_CHARGING: u8 = 8;
const BATTERY_FLAG_NO_BATTERY: u8 = 128;
const BATTERY_FLAG_UNKNOWN: u8 = u8::MAX;
const BATTERY_LIFE_UNKNOWN: u32 = u32::MAX;

#[allow(dead_code)]
const MIN_SAMPLE_SPACING_MS: u64 = 1_000;
const MIN_ESTIMATE_SPAN_MS: u64 = 10_000;
const STEP_WINDOW_MAX_MS: u64 = 300_000;
const STEP_TARGET_WINDOW_MS: u64 = 45_000;
const MAX_SAMPLE_GAP_MS: u64 = 120_000;
const HOUR_MS: i64 = 3_600_000;

pub(crate) const MAX_HISTORY_POINTS: usize = 1440;
pub(crate) const BATTERY_HISTORY_HOURS: u64 = 24;
const BASE_HISTORY_INTERVAL_MS: u64 = 30_000;
const POLL_INTERVAL_MS: u64 = 1_000;

/// 过滤无效或异常尖峰的硬件功率读数（排除 `0`、`-1`、`BATTERY_UNKNOWN_RATE = i32::MIN`、`i32::MAX`、`< 100 mW` 与 `> 300 W` 噪声）。
pub fn sanitize_hw_rate(rate_mw: i32) -> Option<i32> {
    let mag = rate_mw.unsigned_abs();
    if rate_mw == i32::MIN || rate_mw == i32::MAX || rate_mw == -1 || mag < 100 || mag > 300_000 {
        None
    } else {
        Some(rate_mw)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BatteryStatus {
    Charging,
    Discharging,
    Idle,
    #[default]
    NotPresent,
    Unknown,
}

impl BatteryStatus {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Charging => "正在充电",
            Self::Discharging => "使用电池",
            Self::Idle => "已充满 · 接通电源",
            Self::NotPresent => "未检测到内置电池",
            Self::Unknown => "电池状态未知",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SupplyMode {
    BatteryDirect,
    AcDirect,
    #[default]
    Unknown,
}

impl SupplyMode {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::BatteryDirect => "电池直供",
            Self::AcDirect => "电源直供",
            Self::Unknown => "供电待采样",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BatteryCellType {
    /// 单节串联（标称约 3.6–4.4V，单电芯直连供电常见于轻薄设备/平板）
    SingleCell,
    /// 双节串联（标称约 7.2–8.8V，双电芯 2S）
    DualCell,
    /// 三节串联（标称约 10.8–13.1V，三电芯 3S）
    TriCell,
    /// 四节串联（标称约 14.4–17.6V，双通道对称双电芯/4S 串联电池组）
    DualCellSeries4S,
    #[default]
    Unknown,
}

impl BatteryCellType {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::SingleCell => "单电芯 (1S)",
            Self::DualCell => "双电芯 (2S)",
            Self::TriCell => "三电芯 (3S)",
            Self::DualCellSeries4S => "双电芯 (4S)",
            Self::Unknown => "电芯待识别",
        }
    }

    /// 判断是否属于双电芯串联/双通道计量架构（2S 或对称双电芯 4S 电池组，部分 EC/EMI 仅回报单路功率）。
    pub fn is_dual_cell_architecture(self) -> bool {
        matches!(self, Self::DualCell | Self::DualCellSeries4S)
    }
}

/// 根据 SMBIOS Type 22 设计电压与实时端电压识别电池电芯串联架构（单电芯 1S / 双电芯 2S / 3S / 4S）。
pub fn detect_cell_type(
    design_voltage_mv: Option<u32>,
    live_voltage_mv: Option<u32>,
    charging_or_full: bool,
) -> BatteryCellType {
    let ref_mv = design_voltage_mv
        .filter(|&v| (2_500..=25_000).contains(&v))
        .or_else(|| {
            live_voltage_mv
                .filter(|&v| (2_500..=25_000).contains(&v))
                .map(|v| {
                    if charging_or_full {
                        ((v as f32) * 0.92).round() as u32
                    } else {
                        v
                    }
                })
        });
    let Some(mv) = ref_mv else {
        return BatteryCellType::Unknown;
    };
    if mv < 5_500 {
        BatteryCellType::SingleCell
    } else if mv < 10_200 {
        BatteryCellType::DualCell
    } else if mv < 13_800 {
        BatteryCellType::TriCell
    } else {
        BatteryCellType::DualCellSeries4S
    }
}

/// 对不含整机 `PSYS` 总线通道的 EMI（仅含 CPU PKG + DRAM）读数按电芯架构/用户设置校准为全系统功耗。
/// `cell_mode`: `0 = 自动识别`, `1 = 强制单电芯 (×1)`, `2 = 强制双电芯 (×2)`。
pub fn calibrate_emi_system_power_mw(
    raw_mw: u32,
    has_psys: bool,
    cell_type: BatteryCellType,
    cell_mode: u8,
) -> (u32, bool) {
    match cell_mode {
        1 => (raw_mw, false),
        2 => {
            if has_psys {
                (raw_mw, false)
            } else {
                (raw_mw.saturating_mul(2), true)
            }
        }
        _ => {
            if !has_psys && cell_type.is_dual_cell_architecture() {
                (raw_mw.saturating_mul(2), true)
            } else {
                (raw_mw, false)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatterySnapshot {
    pub is_present: bool,
    pub percentage: Option<u8>,
    pub plugged_in: Option<bool>,
    pub charging: Option<bool>,
    pub status: BatteryStatus,
    pub seconds_remaining: Option<u32>,
    pub full_life_seconds: Option<u32>,
    pub charge_rate_mw: Option<i32>,
    /// 由 Windows Energy Meter Interface (EMI / RAPL) 实时采样的整机功耗（已按电芯架构校准，mW）。
    pub system_power_mw: Option<u32>,
    /// 未倍乘前的原始 EMI 采样功耗（mW），用于诊断与电芯模式即时重算。
    pub raw_system_power_mw: Option<u32>,
    pub emi_has_psys: bool,
    pub power_scale_x2: bool,
    pub remaining_capacity_mwh: Option<u32>,
    pub full_charge_capacity_mwh: Option<u32>,
    pub design_capacity_mwh: Option<u32>,
    pub design_voltage_mv: Option<u32>,
    pub cell_type: BatteryCellType,
    pub voltage_mv: Option<u32>,
    pub cycle_count: Option<u32>,
    pub hw_rate_zero: bool,
    pub granularity_mwh: Option<u32>,
}

impl Default for BatterySnapshot {
    fn default() -> Self {
        Self {
            is_present: false,
            percentage: None,
            plugged_in: None,
            charging: None,
            status: BatteryStatus::NotPresent,
            seconds_remaining: None,
            full_life_seconds: None,
            charge_rate_mw: None,
            system_power_mw: None,
            raw_system_power_mw: None,
            emi_has_psys: false,
            power_scale_x2: false,
            remaining_capacity_mwh: None,
            full_charge_capacity_mwh: None,
            design_capacity_mwh: None,
            design_voltage_mv: None,
            cell_type: BatteryCellType::Unknown,
            voltage_mv: None,
            cycle_count: None,
            hw_rate_zero: false,
            granularity_mwh: None,
        }
    }
}

impl BatterySnapshot {
    pub fn health_percent(&self) -> Option<f32> {
        let full = self.full_charge_capacity_mwh?;
        let design = self.design_capacity_mwh?;
        (design > 0).then(|| (full as f32 * 100.0 / design as f32).clamp(0.0, 120.0))
    }

    pub fn supply_mode(&self) -> SupplyMode {
        if !self.is_present {
            SupplyMode::Unknown
        } else if self.plugged_in == Some(true)
            || self.charging == Some(true)
            || matches!(self.status, BatteryStatus::Charging | BatteryStatus::Idle)
        {
            SupplyMode::AcDirect
        } else if self.plugged_in == Some(false) || self.status == BatteryStatus::Discharging {
            SupplyMode::BatteryDirect
        } else {
            SupplyMode::Unknown
        }
    }
}

/// 电源直供（插电）时的总输入功率估算（mW）：电池充电功率 + 整机功耗；满电/养护时等于整机功耗。
/// 统一对外提供与「电池岛」完全一致的实时整机/放电功率（单位：W，非负绝对值），供性能页与常驻整机功率直接复用。
pub fn island_display_power_watts(st: &BatteryState) -> Option<f32> {
    let snap = &st.snapshot;
    let supply = snap.supply_mode();
    let ac_chg_mw = st.estimate.rate_mw.filter(|&r| r > 0).map(|r| r as u32);
    let ac_total_mw = ac_input_power_mw(snap, &st.estimate);
    match supply {
        SupplyMode::AcDirect => {
            // 插电时：与电池岛显示保持一致，优先使用已校准的整机功耗，再回退输入功率/充电功率
            snap.system_power_mw
                .filter(|&v| v > 0)
                .or_else(|| ac_total_mw.filter(|&v| v > 0))
                .or_else(|| ac_chg_mw.filter(|&v| v > 0))
                .map(|mw| mw as f32 / 1000.0)
        }
        SupplyMode::BatteryDirect | SupplyMode::Unknown => {
            // 电池供电时：与电池岛主读数严格一致——优先校准平滑后的电池放电功率 estimate.rate_mw，再回退 system_power_mw
            st.estimate
                .rate_mw
                .map(|r| r.unsigned_abs())
                .filter(|&v| v > 0)
                .or_else(|| snap.system_power_mw.filter(|&v| v > 0))
                .map(|mw| mw as f32 / 1000.0)
        }
    }
}

pub fn ac_input_power_mw(snap: &BatterySnapshot, est: &PowerEstimate) -> Option<u32> {
    if snap.supply_mode() != SupplyMode::AcDirect {
        return None;
    }
    let charge_mw = est.rate_mw.filter(|&r| r > 0).map(|r| r as u32);
    match (snap.system_power_mw, charge_mw) {
        (Some(sys), Some(chg)) => Some(sys.saturating_add(chg)),
        (Some(sys), None) => Some(sys),
        (None, Some(chg)) => Some(chg),
        (None, None) => None,
    }
}

/// 解析 `EMI_METADATA_V2` 原始字节流（header=68B，紧接不对齐填充的 `6 + ChannelNameSize` 通道块）。
pub fn parse_emi_metadata_v2(buf: &[u8]) -> Vec<(usize, String, u32)> {
    if buf.len() < 68 {
        return Vec::new();
    }
    let ch_count = u16::from_le_bytes([buf[66], buf[67]]) as usize;
    let mut off = 68usize;
    let mut out = Vec::with_capacity(ch_count.min(32));
    for idx in 0..ch_count {
        if off + 6 > buf.len() {
            break;
        }
        let unit = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        let name_bytes = u16::from_le_bytes([buf[off + 4], buf[off + 5]]) as usize;
        let name_start = off + 6;
        let name_end = name_start.saturating_add(name_bytes);
        if name_end > buf.len() {
            break;
        }
        let u16s: Vec<u16> = buf[name_start..name_end]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&v| v != 0)
            .collect();
        let name = String::from_utf16_lossy(&u16s).trim().to_string();
        out.push((idx, name, unit));
        off = name_end;
    }
    out
}

/// 筛选互补不重叠的 EMI 计量通道（避免将 `PP0`/`PP1` 等子域与 `PKG` 重复累加）。
pub fn select_emi_channels(channels: &[(usize, String, u32)]) -> Vec<usize> {
    let pwh: Vec<(usize, String)> = channels
        .iter()
        .filter(|(_, _, unit)| *unit == 0)
        .map(|(i, n, _)| (*i, n.to_ascii_uppercase()))
        .collect();
    if pwh.is_empty() {
        return Vec::new();
    }
    let is_subdomain = |u: &str| {
        u.contains("PP0")
            || u.contains("PP1")
            || u.contains("_IA")
            || u.contains("_GT")
            || u.contains("CORE")
            || u.contains("GFX")
    };
    let psys: Vec<usize> = pwh
        .iter()
        .filter(|(_, u)| u.contains("PSYS") || u.contains("PLATFORM"))
        .map(|(i, _)| *i)
        .collect();
    if !psys.is_empty() {
        return psys;
    }
    if pwh.iter().any(|(_, u)| u.contains("PKG")) {
        let pkg_and_mem: Vec<usize> = pwh
            .iter()
            .filter(|(_, u)| {
                !is_subdomain(u)
                    && (u.contains("PKG")
                        || u.contains("DRAM")
                        || u.contains("MEM")
                        || u.contains("SOC")
                        || u.contains("APU"))
            })
            .map(|(i, _)| *i)
            .collect();
        if !pkg_and_mem.is_empty() {
            return pkg_and_mem;
        }
    }
    let non_sub: Vec<usize> = pwh
        .iter()
        .filter(|(_, u)| !is_subdomain(u))
        .map(|(i, _)| *i)
        .collect();
    if !non_sub.is_empty() {
        non_sub
    } else {
        vec![pwh[0].0]
    }
}

/// 将 `EMI_CHANNEL_MEASUREMENT_DATA` 前后采样差值（pWh + 100ns ticks）换算为瞬时功耗（mW）。
pub fn emi_delta_to_mw(prev_e: u64, prev_t: u64, cur_e: u64, cur_t: u64) -> Option<f64> {
    if cur_t <= prev_t || cur_e < prev_e {
        return None;
    }
    let dt = cur_t - prev_t;
    if !(5_000_000..=600_000_000).contains(&dt) {
        return None;
    }
    let mw = ((cur_e - prev_e) as f64) * 36.0 / (dt as f64);
    (mw.is_finite() && (0.0..=400_000.0).contains(&mw)).then_some(mw)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergySample {
    pub ts_ms: u64,
    pub remaining_mwh: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PowerEstimate {
    pub rate_mw: Option<i32>,
    pub remaining_minutes: Option<u32>,
    pub trickle_hold: bool,
}

#[derive(Clone, Debug)]
pub struct BatteryEnergySamples {
    plugged_in: Option<bool>,
    charging: Option<bool>,
    first_seen: Option<EnergySample>,
    latest: Option<EnergySample>,
    step_edges: VecDeque<EnergySample>,
    granularity_mwh: u32,
    recent_raw_hw: VecDeque<(u64, i32)>,
    hw_rate_is_ma: bool,
    hw_rate_scale: f32,
    slope_verified: bool,
    hw_rate_untrusted: bool,
}

impl Default for BatteryEnergySamples {
    fn default() -> Self {
        Self {
            plugged_in: None,
            charging: None,
            first_seen: None,
            latest: None,
            step_edges: VecDeque::new(),
            granularity_mwh: 16,
            recent_raw_hw: VecDeque::new(),
            hw_rate_is_ma: false,
            hw_rate_scale: 1.0,
            slope_verified: false,
            hw_rate_untrusted: false,
        }
    }
}

impl BatteryEnergySamples {
    fn reset_state(&mut self) {
        self.first_seen = None;
        self.latest = None;
        self.step_edges.clear();
        self.recent_raw_hw.clear();
        self.hw_rate_is_ma = false;
        self.hw_rate_scale = 1.0;
        self.slope_verified = false;
        self.hw_rate_untrusted = false;
    }

    pub fn push(&mut self, ts_ms: u64, snap: &BatterySnapshot) {
        if !snap.is_present || self.plugged_in != snap.plugged_in || self.charging != snap.charging {
            self.reset_state();
            self.plugged_in = snap.plugged_in;
            self.charging = snap.charging;
        }
        if let Some(g) = snap.granularity_mwh.filter(|&v| v > 0) {
            self.granularity_mwh = g.clamp(1, 5_000);
        }
        if let Some(raw) = snap.charge_rate_mw.and_then(sanitize_hw_rate) {
            self.recent_raw_hw.push_back((ts_ms, raw));
            while let Some(&(t0, _)) = self.recent_raw_hw.front() {
                if ts_ms.saturating_sub(t0) > STEP_WINDOW_MAX_MS && self.recent_raw_hw.len() > 4 {
                    self.recent_raw_hw.pop_front();
                } else {
                    break;
                }
            }
        }
        let Some(remaining_mwh) = snap.remaining_capacity_mwh else {
            return;
        };
        if let Some(last) = self.latest {
            let delta_t = ts_ms.saturating_sub(last.ts_ms);
            if delta_t > MAX_SAMPLE_GAP_MS || ts_ms < last.ts_ms {
                self.reset_state();
                self.plugged_in = snap.plugged_in;
                self.charging = snap.charging;
            }
        }
        let sample = EnergySample { ts_ms, remaining_mwh };
        if self.first_seen.is_none() {
            self.first_seen = Some(sample);
        }
        if let Some(prev) = self.latest {
            if prev.remaining_mwh != remaining_mwh {
                self.step_edges.push_back(sample);
                while let Some(front) = self.step_edges.front() {
                    if ts_ms.saturating_sub(front.ts_ms) > STEP_WINDOW_MAX_MS && self.step_edges.len() > 2 {
                        self.step_edges.pop_front();
                    } else {
                        break;
                    }
                }
            }
        }
        self.latest = Some(sample);
        self.calibrate_hw_rate(snap);
    }

    fn slope_window(&self, snap: &BatterySnapshot) -> Option<(i32, bool, u64, u64)> {
        let latest = self.latest?;
        let is_charging = snap.charging == Some(true) || snap.status == BatteryStatus::Charging;
        let is_discharging = snap.plugged_in == Some(false) || snap.status == BatteryStatus::Discharging;
        let gran = self.granularity_mwh.max(8) as i64;

        if self.step_edges.len() >= 2 {
            let to = *self.step_edges.back()?;
            let flat_age = latest.ts_ms.saturating_sub(to.ts_ms);
            let min_delta_recent = (gran.max(16) * 2).max(30);
            let mut chosen: Option<(EnergySample, usize, i64)> = None;
            let n = self.step_edges.len();
            // 从最新跳变向回找最近的满足足够跨度与分辨率的窗口（目标约 15..45s，而非 10 分钟平均）
            for idx in (0..n - 1).rev() {
                let cand = self.step_edges[idx];
                let span = to.ts_ms.saturating_sub(cand.ts_ms);
                let delta = to.remaining_mwh as i64 - cand.remaining_mwh as i64;
                if span >= 15_000 && delta.abs() >= min_delta_recent {
                    chosen = Some((cand, n - 1 - idx, delta));
                    if span >= STEP_TARGET_WINDOW_MS {
                        break;
                    }
                }
            }
            if chosen.is_none() {
                let first = self.step_edges[0];
                let span = to.ts_ms.saturating_sub(first.ts_ms);
                let delta = to.remaining_mwh as i64 - first.remaining_mwh as i64;
                if span >= 15_000 && delta.abs() >= gran {
                    chosen = Some((first, n - 1, delta));
                }
            }
            if let Some((from, step_cnt, delta_mwh)) = chosen {
                let bad_sign = (delta_mwh > 0 && is_discharging) || (delta_mwh < 0 && is_charging);
                if !bad_sign {
                    let span = to.ts_ms.saturating_sub(from.ts_ms);
                    if span > 0 {
                        let avg_step_ms = span / (step_cnt.max(1) as u64);
                        let flat_limit = if snap.hw_rate_zero {
                            (avg_step_ms.clamp(8_000, 35_000) * 2).clamp(20_000, 45_000)
                        } else {
                            (avg_step_ms * 3).clamp(35_000, 90_000)
                        };
                        if flat_age <= flat_limit {
                            let calc = (delta_mwh * HOUR_MS) / span as i64;
                            if let Some(valid) = i32::try_from(calc).ok().and_then(sanitize_hw_rate) {
                                let high_conf = step_cnt >= 2
                                    && span >= 20_000
                                    && delta_mwh.abs() >= (gran * 2).max(60)
                                    && flat_age <= 20_000;
                                return Some((valid, high_conf, from.ts_ms, to.ts_ms));
                            }
                        }
                    }
                }
            }
            return None;
        }

        // 单次跳变冷启动兜底（仅当变化量足够大时才外推，防止 EC 量化噪声放大 10 倍）
        if self.step_edges.len() == 1 {
            let to = self.step_edges[0];
            let first = self.first_seen?;
            let flat_age = latest.ts_ms.saturating_sub(to.ts_ms);
            let span = to.ts_ms.saturating_sub(first.ts_ms);
            let delta_mwh = to.remaining_mwh as i64 - first.remaining_mwh as i64;
            let min_single_delta = (gran.max(16) * 3).max(48);
            let bad_sign = (delta_mwh > 0 && is_discharging) || (delta_mwh < 0 && is_charging);
            if !bad_sign && flat_age <= 25_000 && span >= MIN_ESTIMATE_SPAN_MS && delta_mwh.abs() >= min_single_delta {
                let calc = (delta_mwh * HOUR_MS) / span as i64;
                if let Some(valid) = i32::try_from(calc).ok().and_then(sanitize_hw_rate) {
                    return Some((valid, false, first.ts_ms, to.ts_ms));
                }
            }
        }
        None
    }

    fn calibrate_hw_rate(&mut self, snap: &BatterySnapshot) {
        let Some((slope_mw, true, win_from, win_to)) = self.slope_window(snap) else {
            return;
        };
        let mut window_raws: Vec<i32> = self
            .recent_raw_hw
            .iter()
            .filter(|(t, _)| *t >= win_from && *t <= win_to)
            .map(|(_, r)| *r)
            .collect();
        if window_raws.len() < 3 {
            window_raws = self.recent_raw_hw.iter().map(|(_, r)| *r).collect();
        }
        if window_raws.len() < 3 {
            return;
        }
        window_raws.sort_unstable();
        let med_raw = window_raws[window_raws.len() / 2];
        let raw_mag = med_raw.unsigned_abs() as f64;
        let slope_mag = slope_mw.unsigned_abs() as f64;
        if slope_mag < 500.0 {
            return;
        }
        let raw_err = (raw_mag - slope_mag).abs() / slope_mag;
        let raw_x2_err = (raw_mag * 2.0 - slope_mag).abs() / slope_mag;
        if raw_err < 0.30 && raw_err <= raw_x2_err {
            self.hw_rate_is_ma = false;
            self.hw_rate_scale = 1.0;
            self.slope_verified = true;
            self.hw_rate_untrusted = false;
            return;
        }
        if raw_x2_err <= 0.30 && raw_x2_err < raw_err {
            self.hw_rate_is_ma = false;
            self.hw_rate_scale = 2.0;
            self.slope_verified = true;
            self.hw_rate_untrusted = false;
            return;
        }
        if let Some(mv) = snap.voltage_mv.filter(|&v| (2_500..=30_000).contains(&v)) {
            let ma_mw = (raw_mag * mv as f64) / 1000.0;
            let ma_err = (ma_mw - slope_mag).abs() / slope_mag;
            let ma_x2_err = (ma_mw * 2.0 - slope_mag).abs() / slope_mag;
            if ma_err < 0.35 && raw_err > 0.70 && ma_err <= ma_x2_err {
                self.hw_rate_is_ma = true;
                self.hw_rate_scale = 1.0;
                self.slope_verified = true;
                self.hw_rate_untrusted = false;
                return;
            }
            if ma_x2_err < 0.35 && raw_err > 0.70 {
                self.hw_rate_is_ma = true;
                self.hw_rate_scale = 2.0;
                self.slope_verified = true;
                self.hw_rate_untrusted = false;
                return;
            }
            if raw_err < 0.50 {
                self.hw_rate_is_ma = false;
                self.hw_rate_scale = 1.0;
                self.slope_verified = true;
                self.hw_rate_untrusted = false;
                return;
            }
            if raw_x2_err < 0.45 {
                self.hw_rate_is_ma = false;
                self.hw_rate_scale = 2.0;
                self.slope_verified = true;
                self.hw_rate_untrusted = false;
                return;
            }
            if raw_err > 2.0 && ma_err > 0.60 && ma_x2_err > 0.60 {
                self.hw_rate_untrusted = true;
            }
        } else if raw_err < 0.50 {
            self.hw_rate_is_ma = false;
            self.hw_rate_scale = 1.0;
            self.slope_verified = true;
            self.hw_rate_untrusted = false;
        } else if raw_err > 2.0 {
            self.hw_rate_untrusted = true;
        }
    }

    pub fn estimate(&self, snap: &BatterySnapshot) -> PowerEstimate {
        self.estimate_with_mode(snap, 0)
    }

    pub fn estimate_with_mode(&self, snap: &BatterySnapshot, cell_mode: u8) -> PowerEstimate {
        if !snap.is_present {
            return PowerEstimate::default();
        }
        let is_charging = snap.charging == Some(true) || snap.status == BatteryStatus::Charging;
        let is_discharging = snap.plugged_in == Some(false) || snap.status == BatteryStatus::Discharging;

        // Tier 1: 直接硬件遥测功率（自动按校准系数修正 OEM 的 mA 与双电芯半功率问题）
        let mut rate_mw = if self.hw_rate_untrusted {
            None
        } else {
            snap.charge_rate_mw
                .and_then(sanitize_hw_rate)
                .and_then(|r| {
                    let base_mw = if self.hw_rate_is_ma {
                        let mv = snap.voltage_mv.unwrap_or(15_600) as i64;
                        (r as i64 * mv) / 1000
                    } else {
                        r as i64
                    };
                    let scale = if cell_mode == 1 {
                        1.0_f64
                    } else if cell_mode == 2 {
                        2.0_f64
                    } else if self.slope_verified {
                        self.hw_rate_scale as f64
                    } else if is_discharging
                        && snap.cell_type.is_dual_cell_architecture()
                        && snap
                            .raw_system_power_mw
                            .is_some_and(|raw_emi| (base_mw.unsigned_abs()) * 100 < (raw_emi as u64) * 135)
                    {
                        2.0_f64
                    } else {
                        self.hw_rate_scale as f64
                    };
                    let scaled = (base_mw as f64 * scale).round() as i64;
                    i32::try_from(scaled).ok().and_then(sanitize_hw_rate)
                })
                .map(|valid| {
                    let mag = valid.unsigned_abs() as i32;
                    if is_discharging {
                        -mag
                    } else if is_charging {
                        mag
                    } else {
                        valid
                    }
                })
        };

        // Tier 2: 基于最近 mWh 跳变沿的高置信斜率（不吃 10 分钟陈旧均值，无 3 分钟假挂）
        if rate_mw.is_none() {
            if let Some((slope_mw, _, _, _)) = self.slope_window(snap) {
                rate_mw = Some(slope_mw);
            }
        }

        // Tier 3: 放电态若无硬件速率且斜率未就绪，使用系统估算续航反推
        if rate_mw.is_none() && is_discharging {
            if let (Some(rem), Some(secs)) = (snap.remaining_capacity_mwh, snap.seconds_remaining.filter(|&s| s >= 60)) {
                let derived = -((rem as i64 * 3_600) / secs as i64);
                if let Some(valid) = i32::try_from(derived).ok().and_then(sanitize_hw_rate) {
                    rate_mw = Some(valid);
                }
            }
        }

        // Tier 4: 检测电源直供 / 养护 / 涓流稳压（兼容 60%~99% 智能充电阈值与 100% 满电浮充）
        let flat_since = self.step_edges.back().copied().or(self.first_seen);
        let flat_span = self
            .latest
            .zip(flat_since)
            .map(|(cur, anchor)| cur.ts_ms.saturating_sub(anchor.ts_ms))
            .unwrap_or(0);
        let trickle_hold = rate_mw.is_none()
            && snap.plugged_in == Some(true)
            && !is_discharging
            && ((snap.hw_rate_zero && flat_span >= 8_000) || flat_span >= 20_000);

        let remaining_minutes = estimate_minutes(snap, rate_mw);
        PowerEstimate {
            rate_mw,
            remaining_minutes,
            trickle_hold,
        }
    }
}

fn estimate_minutes(snap: &BatterySnapshot, rate_mw: Option<i32>) -> Option<u32> {
    if snap.plugged_in == Some(false) || snap.status == BatteryStatus::Discharging {
        if let Some(secs) = snap.seconds_remaining.filter(|&s| s > 0) {
            return Some(((secs + 59) / 60).clamp(1, 99 * 60));
        }
        let rem = snap.remaining_capacity_mwh?;
        let mw = rate_mw?.unsigned_abs();
        if mw >= 250 {
            return Some(((rem as u64 * 60) / mw as u64).clamp(1, 99 * 60) as u32);
        }
        return None;
    }
    if snap.charging == Some(true) || snap.status == BatteryStatus::Charging {
        let rem = snap.remaining_capacity_mwh?;
        let full = snap.full_charge_capacity_mwh?;
        let missing = full.saturating_sub(rem);
        if missing == 0 {
            return None;
        }
        let mw = rate_mw.filter(|&r| r > 250)? as u64;
        return Some(((missing as u64 * 60) / mw).clamp(1, 99 * 60) as u32);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BatteryHistoryPoint {
    pub ts_ms: u64,
    pub unix_ms: i64,
    pub percentage: u8,
    pub charging: bool,
    pub plugged_in: bool,
    pub power_mw: Option<i32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct BatteryHistoryFile {
    #[serde(default)]
    cleared_at_unix_ms: i64,
    #[serde(default)]
    points: Vec<BatteryHistoryPoint>,
}

#[derive(Clone, Debug)]
pub struct BatteryHistory {
    pub points: Vec<BatteryHistoryPoint>,
    pub interval_ms: u64,
    pub session_start_ms: Option<u64>,
    pub cleared_at_unix_ms: i64,
}

impl Default for BatteryHistory {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            interval_ms: BASE_HISTORY_INTERVAL_MS,
            session_start_ms: None,
            cleared_at_unix_ms: 0,
        }
    }
}

fn history_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join("battery-history.json")
}

/// 解析 `diagnostics/battery.log` / `battery.previous.log` 历史行，恢复最近 24 小时电量采样点。
pub fn parse_battery_log_lines(
    raw: &str,
    cutoff_unix_ms: i64,
    now_unix_ms: i64,
) -> Vec<BatteryHistoryPoint> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.len() < 20 {
            continue;
        }
        let Some((ts_str, rest)) = line.as_bytes().get(..19).and_then(|_| {
            line.is_char_boundary(19).then(|| (&line[..19], &line[19..]))
        }) else {
            continue;
        };
        let Ok(naive) = chrono::NaiveDateTime::parse_from_str(ts_str, "%Y-%m-%d %H:%M:%S") else {
            continue;
        };
        let Some(unix_ms) = chrono::Local
            .from_local_datetime(&naive)
            .earliest()
            .or_else(|| chrono::Local.from_local_datetime(&naive).latest())
            .map(|dt| dt.timestamp_millis())
        else {
            continue;
        };
        if unix_ms < cutoff_unix_ms || unix_ms > now_unix_ms.saturating_add(60_000) {
            continue;
        }
        let Some(pct) = rest
            .split("pct=Some(")
            .nth(1)
            .and_then(|s| s.split(')').next())
            .and_then(|s| s.parse::<u8>().ok())
        else {
            continue;
        };
        if rest.contains("status=NotPresent") {
            continue;
        }
        let charging = rest.contains("status=Charging");
        let plugged_in = charging || rest.contains("status=Idle") || rest.contains("supply=电源直供");
        let power_mw = rest
            .split("final_mw=Some(")
            .nth(1)
            .and_then(|s| s.split(')').next())
            .and_then(|s| s.parse::<i32>().ok());
        out.push(BatteryHistoryPoint {
            ts_ms: unix_ms.max(0) as u64,
            unix_ms,
            percentage: pct.min(100),
            charging,
            plugged_in,
            power_mw,
        });
    }
    out
}

impl BatteryHistory {
    pub fn clear(&mut self) {
        self.points.clear();
        self.interval_ms = BASE_HISTORY_INTERVAL_MS;
        self.session_start_ms = None;
    }

    pub fn load_from_disk_and_logs(config_dir: &Path, now_unix_ms: i64) -> Self {
        let mut hist = Self::default();
        let file_path = history_file_path(config_dir);
        let file_data = std::fs::read_to_string(&file_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BatteryHistoryFile>(&raw).ok());
        let mut merged = Vec::new();
        if let Some(data) = file_data {
            hist.cleared_at_unix_ms = data.cleared_at_unix_ms;
            merged.extend(data.points);
        }
        let window_ms = (BATTERY_HISTORY_HOURS as i64) * 3_600_000;
        let cutoff = (now_unix_ms - window_ms).max(hist.cleared_at_unix_ms);

        let diag_dir = config_dir.join("diagnostics");
        for name in ["battery.previous.log", "battery.log"] {
            if let Ok(raw) = std::fs::read_to_string(diag_dir.join(name)) {
                merged.extend(parse_battery_log_lines(&raw, cutoff, now_unix_ms));
            }
        }

        merged.retain(|p| p.unix_ms >= cutoff && p.unix_ms <= now_unix_ms.saturating_add(60_000));
        merged.sort_by_key(|p| p.unix_ms);

        let mut deduped: Vec<BatteryHistoryPoint> = Vec::with_capacity(merged.len());
        for pt in merged {
            if let Some(last) = deduped.last_mut() {
                let state_same = last.charging == pt.charging
                    && last.plugged_in == pt.plugged_in
                    && last.percentage == pt.percentage;
                if state_same && pt.unix_ms.saturating_sub(last.unix_ms) < 45_000 {
                    // 优先保留带更精细功率或更新的记录
                    if last.power_mw.is_none() && pt.power_mw.is_some() {
                        *last = pt;
                    }
                    continue;
                }
            }
            deduped.push(pt);
        }

        while deduped.len() > MAX_HISTORY_POINTS {
            hist.interval_ms = hist.interval_ms.saturating_mul(2);
            let last_idx = deduped.len().saturating_sub(1);
            let mut thinned = Vec::with_capacity(deduped.len() / 2 + 2);
            for (idx, pt) in deduped.iter().copied().enumerate() {
                if idx == 0 || idx == last_idx || idx % 2 == 0 {
                    thinned.push(pt);
                }
            }
            deduped = thinned;
        }
        hist.points = deduped;
        hist
    }

    pub fn save_to_disk(&self, config_dir: &Path) {
        let payload = BatteryHistoryFile {
            cleared_at_unix_ms: self.cleared_at_unix_ms,
            points: self.points.clone(),
        };
        if let Ok(json) = serde_json::to_string(&payload) {
            let _ = crate::model::atomic_write(&history_file_path(config_dir), json.as_bytes());
        }
    }

    pub fn push(&mut self, ts_ms: u64, unix_ms: i64, snap: &BatterySnapshot, rate_mw: Option<i32>) {
        if !snap.is_present {
            return;
        }
        let Some(pct) = snap.percentage else {
            return;
        };
        let charging = snap.charging == Some(true) || snap.status == BatteryStatus::Charging;
        let plugged_in = snap.plugged_in == Some(true);
        if self.session_start_ms.is_none() {
            self.session_start_ms = Some(ts_ms);
        }
        let window_ms = BATTERY_HISTORY_HOURS * 3_600_000;
        let use_unix = unix_ms > 86_400_000
            && self.points.last().is_none_or(|p| p.unix_ms > 86_400_000);
        if use_unix {
            let cutoff = (unix_ms - window_ms as i64).max(self.cleared_at_unix_ms);
            if self.points.first().is_some_and(|p| p.unix_ms < cutoff) {
                self.points.retain(|p| p.unix_ms >= cutoff);
            }
        } else if let Some(&first_ts) = self.points.first().map(|p| &p.ts_ms) {
            if ts_ms.saturating_sub(first_ts) > window_ms {
                let cutoff = ts_ms.saturating_sub(window_ms);
                self.points.retain(|p| p.ts_ms >= cutoff);
            }
        }
        let state_changed = self
            .points
            .last()
            .is_some_and(|p| p.charging != charging || p.plugged_in != plugged_in || p.percentage != pct);
        if let Some(last) = self.points.last() {
            let elapsed = if use_unix {
                unix_ms.saturating_sub(last.unix_ms).max(0) as u64
            } else {
                ts_ms.saturating_sub(last.ts_ms)
            };
            if !state_changed && elapsed < self.interval_ms {
                return;
            }
        }
        self.points.push(BatteryHistoryPoint {
            ts_ms,
            unix_ms,
            percentage: pct.min(100),
            charging,
            plugged_in,
            power_mw: rate_mw,
        });
        if self.points.len() >= MAX_HISTORY_POINTS {
            self.interval_ms = self.interval_ms.saturating_mul(2);
            let last_idx = self.points.len().saturating_sub(1);
            let mut thinned = Vec::with_capacity(self.points.len() / 2 + 2);
            for (idx, &pt) in self.points.iter().enumerate() {
                if idx == 0 || idx == last_idx || idx % 2 == 0 {
                    thinned.push(pt);
                }
            }
            self.points = thinned;
        }
    }

    pub fn nearest_sample(&self, target_ts_ms: u64) -> Option<BatteryHistoryPoint> {
        let len = self.points.len();
        if len == 0 {
            return None;
        }
        let idx = self.points.partition_point(|p| p.ts_ms < target_ts_ms);
        if idx == 0 {
            return Some(self.points[0]);
        }
        if idx >= len {
            return Some(self.points[len - 1]);
        }
        let left = self.points[idx - 1];
        let right = self.points[idx];
        let mid = left.ts_ms + (right.ts_ms.saturating_sub(left.ts_ms)) / 2;
        if target_ts_ms <= mid {
            Some(left)
        } else {
            Some(right)
        }
    }

    pub fn nearest_sample_unix(&self, target_unix_ms: i64) -> Option<BatteryHistoryPoint> {
        let len = self.points.len();
        if len == 0 {
            return None;
        }
        let idx = self.points.partition_point(|p| p.unix_ms < target_unix_ms);
        if idx == 0 {
            return Some(self.points[0]);
        }
        if idx >= len {
            return Some(self.points[len - 1]);
        }
        let left = self.points[idx - 1];
        let right = self.points[idx];
        let mid = left.unix_ms + (right.unix_ms.saturating_sub(left.unix_ms)) / 2;
        if target_unix_ms <= mid {
            Some(left)
        } else {
            Some(right)
        }
    }
}

pub fn normalize_status(
    is_present: bool,
    charging: Option<bool>,
    plugged_in: Option<bool>,
    percentage: Option<u8>,
    winrt_status: Option<BatteryStatus>,
) -> BatteryStatus {
    if !is_present {
        return BatteryStatus::NotPresent;
    }
    if let Some(st) = winrt_status.filter(|&s| s != BatteryStatus::NotPresent && s != BatteryStatus::Unknown) {
        return st;
    }
    if charging == Some(true) {
        return BatteryStatus::Charging;
    }
    if plugged_in == Some(false) {
        return BatteryStatus::Discharging;
    }
    if plugged_in == Some(true) && charging == Some(false) {
        let _ = percentage;
        return BatteryStatus::Idle;
    }
    BatteryStatus::Unknown
}

/// PR #126 满电自动隐藏带滞回：仅在 `>=100%` 且插电非放电时隐藏；降至 `<=97%` 或拔电立即重新显示。
pub fn should_hide_readout(snap: &BatterySnapshot, hide_when_full: bool, latched_full: &mut bool) -> bool {
    if !snap.is_present {
        *latched_full = false;
        return true;
    }
    if !hide_when_full {
        *latched_full = false;
        return false;
    }
    let Some(pct) = snap.percentage else {
        return false;
    };
    if snap.plugged_in == Some(false) || pct <= 97 || snap.status == BatteryStatus::Discharging {
        *latched_full = false;
    } else if pct >= 100 && snap.plugged_in == Some(true) && snap.charging != Some(true) {
        *latched_full = true;
    }
    *latched_full
}

pub fn format_duration_hm(minutes: u32) -> String {
    let mins = minutes.max(1);
    let h = mins / 60;
    let m = mins % 60;
    format!("{h}:{m:02}")
}

pub fn format_duration_zh(minutes: u32) -> String {
    let mins = minutes.max(1);
    let h = mins / 60;
    let m = mins % 60;
    if h == 0 {
        format!("{m} 分钟")
    } else if m == 0 {
        format!("{h} 小时")
    } else {
        format!("{h} 小时 {m} 分钟")
    }
}

#[derive(Clone, Debug)]
pub struct BatteryState {
    pub snapshot: BatterySnapshot,
    pub estimate: PowerEstimate,
    pub history: BatteryHistory,
    pub latched_full: bool,
    pub last_poll_ms: u64,
    pub has_polled: bool,
}

impl Default for BatteryState {
    fn default() -> Self {
        Self {
            snapshot: BatterySnapshot::default(),
            estimate: PowerEstimate::default(),
            history: BatteryHistory::default(),
            latched_full: false,
            last_poll_ms: 0,
            has_polled: false,
        }
    }
}

struct Runtime {
    start: std::time::Instant,
    samples: BatteryEnergySamples,
    rate_filter: VecDeque<i32>,
    last_plugged_in: Option<bool>,
    last_charging: Option<bool>,
    last_cell_mode: u8,
    #[cfg(not(test))]
    last_log_sig: Option<(BatteryStatus, BatteryCellType, u8, bool, bool, bool, bool, bool, bool)>,
    #[cfg(not(test))]
    last_log_ms: u64,
    #[cfg(not(test))]
    last_history_save_ms: u64,
    #[cfg(not(test))]
    last_saved_history_len: usize,
    state: BatteryState,
}

static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();

#[cfg(not(test))]
static POLLER_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn runtime() -> &'static Mutex<Runtime> {
    RUNTIME.get_or_init(|| {
        #[cfg(not(test))]
        let history = BatteryHistory::load_from_disk_and_logs(
            &crate::model::config_dir(),
            chrono::Local::now().timestamp_millis(),
        );
        #[cfg(test)]
        let history = BatteryHistory::default();
        Mutex::new(Runtime {
            start: std::time::Instant::now(),
            samples: BatteryEnergySamples::default(),
            rate_filter: VecDeque::with_capacity(4),
            last_plugged_in: None,
            last_charging: None,
            last_cell_mode: 0,
            #[cfg(not(test))]
            last_log_sig: None,
            #[cfg(not(test))]
            last_log_ms: 0,
            #[cfg(not(test))]
            last_history_save_ms: 0,
            #[cfg(not(test))]
            last_saved_history_len: history.points.len(),
            state: BatteryState {
                history,
                ..BatteryState::default()
            },
        })
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct RawPowerDiag {
    ioctl_rate: Option<i32>,
    sbs_rate: Option<i32>,
    winrt_rate: Option<i32>,
    raw_emi_mw: Option<u32>,
    emi_mw: Option<u32>,
}

impl Runtime {
    fn recalibrate_cached(&mut self, cfg: &Config) {
        let mode = cfg.notebook_battery_cell_mode.min(2);
        if mode != self.last_cell_mode {
            self.rate_filter.clear();
            self.last_cell_mode = mode;
        }
        let mut snap = self.state.snapshot.clone();
        let mut x2 = false;
        if let Some(raw_emi) = snap.raw_system_power_mw {
            let (cal_emi, emi_x2) = calibrate_emi_system_power_mw(raw_emi, snap.emi_has_psys, snap.cell_type, mode);
            snap.system_power_mw = Some(cal_emi);
            x2 |= emi_x2;
        }
        let mut estimate = self.samples.estimate_with_mode(&snap, mode);
        if !self.samples.slope_verified
            && snap.charge_rate_mw.and_then(sanitize_hw_rate).is_some()
            && (mode == 2
                || (mode == 0
                    && snap.plugged_in == Some(false)
                    && snap.cell_type.is_dual_cell_architecture()
                    && snap.charge_rate_mw.zip(snap.raw_system_power_mw).is_some_and(|(r, e)| {
                        (r.unsigned_abs() as u64) * 100 < (e as u64) * 135
                    })))
        {
            x2 = true;
        } else if self.samples.slope_verified && self.samples.hw_rate_scale >= 1.9 {
            x2 = true;
        }
        snap.power_scale_x2 = x2;
        let has_trusted_hw = !self.samples.hw_rate_untrusted && snap.charge_rate_mw.and_then(sanitize_hw_rate).is_some();
        if has_trusted_hw {
            if let Some(raw_mw) = estimate.rate_mw.and_then(sanitize_hw_rate) {
                self.rate_filter.push_back(raw_mw);
                while self.rate_filter.len() > 3 {
                    self.rate_filter.pop_front();
                }
                let smoothed = match self.rate_filter.len() {
                    3 => {
                        let mut buf = [self.rate_filter[0], self.rate_filter[1], self.rate_filter[2]];
                        buf.sort_unstable();
                        buf[1]
                    }
                    2 => ((self.rate_filter[0] as i64 + self.rate_filter[1] as i64) / 2) as i32,
                    _ => raw_mw,
                };
                estimate.rate_mw = Some(smoothed);
                estimate.remaining_minutes = estimate_minutes(&snap, Some(smoothed));
            } else {
                self.rate_filter.clear();
            }
        } else {
            self.rate_filter.clear();
        }
        self.state.snapshot = snap;
        self.state.estimate = estimate;
    }

    fn ingest_snapshot(&mut self, cfg: &Config, mut snap: BatterySnapshot, mut raw_diag: RawPowerDiag) {
        let now_ms = self.start.elapsed().as_millis() as u64;
        self.state.last_poll_ms = now_ms;
        self.state.has_polled = true;
        let mode = cfg.notebook_battery_cell_mode.min(2);
        if snap.plugged_in != self.last_plugged_in
            || snap.charging != self.last_charging
            || mode != self.last_cell_mode
        {
            self.rate_filter.clear();
            self.last_plugged_in = snap.plugged_in;
            self.last_charging = snap.charging;
            self.last_cell_mode = mode;
        }
        let mut x2 = false;
        if let Some(raw_emi) = snap.raw_system_power_mw {
            let (cal_emi, emi_x2) = calibrate_emi_system_power_mw(raw_emi, snap.emi_has_psys, snap.cell_type, mode);
            snap.system_power_mw = Some(cal_emi);
            raw_diag.emi_mw = Some(cal_emi);
            x2 |= emi_x2;
        }
        self.samples.push(now_ms, &snap);
        let mut estimate = self.samples.estimate_with_mode(&snap, mode);
        if (self.samples.slope_verified && self.samples.hw_rate_scale >= 1.9)
            || (!self.samples.slope_verified
                && snap.charge_rate_mw.and_then(sanitize_hw_rate).is_some()
                && (mode == 2
                    || (mode == 0
                        && snap.plugged_in == Some(false)
                        && snap.cell_type.is_dual_cell_architecture()
                        && snap.charge_rate_mw.zip(snap.raw_system_power_mw).is_some_and(|(r, e)| {
                            (r.unsigned_abs() as u64) * 100 < (e as u64) * 135
                        }))))
        {
            x2 = true;
        }
        snap.power_scale_x2 = x2;
        let has_trusted_hw = !self.samples.hw_rate_untrusted && snap.charge_rate_mw.and_then(sanitize_hw_rate).is_some();
        if has_trusted_hw {
            if let Some(raw_mw) = estimate.rate_mw.and_then(sanitize_hw_rate) {
                self.rate_filter.push_back(raw_mw);
                while self.rate_filter.len() > 3 {
                    self.rate_filter.pop_front();
                }
                let smoothed = match self.rate_filter.len() {
                    3 => {
                        let mut buf = [self.rate_filter[0], self.rate_filter[1], self.rate_filter[2]];
                        buf.sort_unstable();
                        buf[1]
                    }
                    2 => ((self.rate_filter[0] as i64 + self.rate_filter[1] as i64) / 2) as i32,
                    _ => raw_mw,
                };
                estimate.rate_mw = Some(smoothed);
                estimate.remaining_minutes = estimate_minutes(&snap, Some(smoothed));
            } else {
                self.rate_filter.clear();
            }
        } else {
            self.rate_filter.clear();
        }
        if cfg.notebook_battery_history_enabled {
            let unix_ms = chrono::Local::now().timestamp_millis();
            self.state.history.push(now_ms, unix_ms, &snap, estimate.rate_mw);
            #[cfg(not(test))]
            {
                let len = self.state.history.points.len();
                let save_due = self.last_history_save_ms == 0
                    || now_ms.saturating_sub(self.last_history_save_ms) >= 60_000
                    || len < self.last_saved_history_len;
                if save_due && len > 0 {
                    self.state.history.save_to_disk(&crate::model::config_dir());
                    self.last_history_save_ms = now_ms;
                    self.last_saved_history_len = len;
                }
            }
        }
        let _ = should_hide_readout(
            &snap,
            cfg.notebook_battery_hide_when_full,
            &mut self.state.latched_full,
        );
        #[cfg(not(test))]
        {
            let sig = (
                snap.status,
                snap.cell_type,
                mode,
                snap.hw_rate_zero,
                snap.system_power_mw.is_some(),
                snap.power_scale_x2,
                self.samples.hw_rate_is_ma,
                self.samples.hw_rate_untrusted,
                estimate.trickle_hold,
            );
            let due_periodic = now_ms.saturating_sub(self.last_log_ms) >= 60_000;
            if self.last_log_sig != Some(sig) || due_periodic {
                self.last_log_sig = Some(sig);
                self.last_log_ms = now_ms;
                let ac_in_mw = ac_input_power_mw(&snap, &estimate);
                let line = format!(
                    "{} status={:?} cell={:?} mode={} supply={} pct={:?}% rem={:?}mWh full={:?}mWh gran={:?}mWh design_v={:?}mV volt={:?}mV psys={} raw_emi={:?} emi_mw={:?} x2={} ioctl={:?} sbs={:?} winrt={:?} hw0={} ma={} scale={:.1} untrusted={} final_mw={:?} ac_in={:?} eta={:?}m trickle={}",
                    chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                    snap.status,
                    snap.cell_type,
                    mode,
                    snap.supply_mode().label_zh(),
                    snap.percentage,
                    snap.remaining_capacity_mwh,
                    snap.full_charge_capacity_mwh,
                    snap.granularity_mwh,
                    snap.design_voltage_mv,
                    snap.voltage_mv,
                    snap.emi_has_psys,
                    raw_diag.raw_emi_mw,
                    raw_diag.emi_mw,
                    snap.power_scale_x2,
                    raw_diag.ioctl_rate,
                    raw_diag.sbs_rate,
                    raw_diag.winrt_rate,
                    snap.hw_rate_zero,
                    self.samples.hw_rate_is_ma,
                    self.samples.hw_rate_scale,
                    self.samples.hw_rate_untrusted,
                    estimate.rate_mw,
                    ac_in_mw,
                    estimate.remaining_minutes,
                    estimate.trickle_hold,
                );
                crate::resources::append_log(&crate::model::config_dir().join("diagnostics"), "battery.log", &line);
            }
        }
        let _ = raw_diag;
        self.state.snapshot = snap;
        self.state.estimate = estimate;
    }
}

pub fn reapply_cell_mode_to_cache(cfg: &Config) {
    if let Ok(mut rt) = runtime().lock() {
        if rt.state.has_polled {
            rt.recalibrate_cached(cfg);
        }
    }
}

#[cfg(not(test))]
fn ensure_background_poller() {
    use std::sync::atomic::Ordering;
    if POLLER_STARTED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("auralsle-battery".into())
        .spawn(|| loop {
            let cfg = crate::auralsle_ai_status::config::get();
            if cfg.notebook_battery_enabled {
                let (snap, diag) = read_system_battery_snapshot_with_diag();
                if let Ok(mut rt) = runtime().lock() {
                    rt.ingest_snapshot(&cfg, snap, diag);
                }
                std::thread::sleep(std::time::Duration::from_millis(POLL_INTERVAL_MS));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5_000));
            }
        });
    if spawned.is_err() {
        POLLER_STARTED.store(false, Ordering::Release);
    }
}

pub fn tick_and_snapshot(cfg: &Config) -> BatteryState {
    tick_and_snapshot_interval(cfg, POLL_INTERVAL_MS)
}

pub fn tick_and_snapshot_interval(cfg: &Config, poll_interval_ms: u64) -> BatteryState {
    #[cfg(not(test))]
    {
        let _ = poll_interval_ms;
        ensure_background_poller();
        let Ok(mut rt) = runtime().lock() else {
            return BatteryState::default();
        };
        let snap = rt.state.snapshot.clone();
        let _ = should_hide_readout(
            &snap,
            cfg.notebook_battery_hide_when_full,
            &mut rt.state.latched_full,
        );
        return rt.state.clone();
    }
    #[cfg(test)]
    {
        let Ok(mut rt) = runtime().lock() else {
            return BatteryState::default();
        };
        let now_ms = rt.start.elapsed().as_millis() as u64;
        let due = !rt.state.has_polled || now_ms.saturating_sub(rt.state.last_poll_ms) >= poll_interval_ms;
        if due {
            let (snap, diag) = read_system_battery_snapshot_with_diag();
            rt.ingest_snapshot(cfg, snap, diag);
        } else {
            let snap = rt.state.snapshot.clone();
            let _ = should_hide_readout(
                &snap,
                cfg.notebook_battery_hide_when_full,
                &mut rt.state.latched_full,
            );
        }
        rt.state.clone()
    }
}

pub fn clear_history() {
    if let Ok(mut rt) = runtime().lock() {
        rt.state.history.clear();
        rt.state.history.cleared_at_unix_ms = chrono::Local::now().timestamp_millis();
        #[cfg(not(test))]
        {
            rt.state.history.save_to_disk(&crate::model::config_dir());
            rt.last_saved_history_len = 0;
        }
    }
}

pub fn cached_snapshot() -> BatteryState {
    runtime()
        .lock()
        .map(|rt| rt.state.clone())
        .unwrap_or_default()
}

/// 判断顶栏电池是否应显示，并统一返回百分比简标；不可见（桌面端/满电隐藏）返回 `None`。
pub fn collapsed_readout(cfg: &Config, st: &BatteryState) -> Option<(String, f32)> {
    if !cfg.notebook_battery_enabled || !st.snapshot.is_present {
        return None;
    }
    let mut latched = st.latched_full;
    if should_hide_readout(&st.snapshot, cfg.notebook_battery_hide_when_full, &mut latched) {
        return None;
    }
    let pct = st.snapshot.percentage?;
    Some((format!("{pct}%"), 24.0))
}

/// 兼容保留的旧版收起态电量徽章绘制器（现已统一使用顶栏矢量电池图标样式）。
#[allow(dead_code)]
pub fn draw_collapsed_readout(
    c: &Card,
    cx: f32,
    cy: f32,
    width: f32,
    label: &str,
    snap: &BatterySnapshot,
    style: u8,
    light_surface: bool,
) {
    let pct = snap.percentage.unwrap_or(100);
    let charging = snap.charging == Some(true) || snap.status == BatteryStatus::Charging;
    if style == 2 {
        paint::battery(c, cx, cy, Some(pct), charging, 1.0);
        return;
    }
    let level = (pct as f32 / 100.0).clamp(0.0, 1.0);
    let low = pct <= 20 && !charging;
    let fill_col = if charging {
        if light_surface { Color32::from_rgb(22, 163, 74) } else { ACCENT }
    } else if low {
        Color32::from_rgb(248, 113, 113)
    } else if light_surface {
        Color32::from_rgb(55, 65, 81)
    } else {
        Color32::from_rgb(235, 240, 245)
    };
    let pill_h = 18.0;
    let x = cx - width * 0.5;
    let y = cy - pill_h * 0.5;
    let r = pill_h * 0.5;
    if style == 0 {
        // 经典反色：亮底深字 + 左侧状态点/闪电（由调用方排除出 recolor_layer 以防白底白字）
        let bg = if charging {
            Color32::from_rgba_unmultiplied(0x8f, 0xd9, 0xa8, 232)
        } else if low {
            Color32::from_rgba_unmultiplied(248, 113, 113, 234)
        } else {
            Color32::from_rgba_unmultiplied(242, 244, 248, 236)
        };
        c.fill(x, y, width, pill_h, r, bg);
        if light_surface && !charging && !low {
            c.stroke(x, y, width, pill_h, r, 0.85, Color32::from_black_alpha(38));
        }
        let ink = Color32::from_rgb(18, 20, 24);
        draw_mini_glyph(c, x + 9.0, cy, charging, ink);
        c.text(x + width - 6.0, cy + 3.4, label, 9.2, W::Bold, ink, H::Right);
    } else {
        // 半透明底：柔和轨道底 + 左侧电量填充条 + 高对比文字
        let track_bg = if light_surface {
            Color32::from_black_alpha(18)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 24)
        };
        c.fill(x, y, width, pill_h, r, track_bg);
        let prog_w = ((width - 2.0) * level).max(8.0);
        c.fill(
            x + 1.0,
            y + 1.0,
            prog_w,
            pill_h - 2.0,
            r - 1.0,
            alpha(fill_col, if light_surface { 0.24 } else { 0.28 }),
        );
        c.stroke(
            x,
            y,
            width,
            pill_h,
            r,
            0.9,
            alpha(fill_col, if light_surface { 0.44 } else { 0.52 }),
        );
        let text_col = if charging {
            if light_surface { Color32::from_rgb(16, 138, 72) } else { ACCENT }
        } else if low {
            if light_surface { Color32::from_rgb(208, 42, 42) } else { Color32::from_rgb(252, 165, 165) }
        } else if light_surface {
            Color32::from_rgb(24, 28, 36)
        } else {
            Color32::WHITE
        };
        draw_mini_glyph(c, x + 9.0, cy, charging, text_col);
        c.text(x + width - 6.0, cy + 3.4, label, 9.2, W::Bold, text_col, H::Right);
    }
}

fn draw_mini_glyph(c: &Card, x: f32, cy: f32, charging: bool, col: Color32) {
    if charging {
        c.path(
            &[
                (x + 1.0, cy - 4.2),
                (x - 2.2, cy + 0.3),
                (x + 0.4, cy + 0.3),
                (x - 1.2, cy + 4.2),
                (x + 2.3, cy - 0.5),
                (x - 0.3, cy - 0.5),
            ],
            1.35,
            col,
        );
    } else {
        c.stroke(x - 4.2, cy - 3.0, 8.2, 6.0, 1.5, 1.0, col);
        c.fill(x + 4.2, cy - 1.3, 1.2, 2.6, 0.4, col);
        c.fill(x - 2.8, cy - 1.6, 5.2, 3.2, 0.6, alpha(col, 0.78));
    }
}

/// 展开态「笔记本电池岛」(`BATTERY_PAGE = 15`，419 × expanded_height，长岛 278px)。
/// 所有内容锚定在 `x = 38..381`、`y = 34..254`，避开左右翻页箭头 (`6..36` / `383..413`) 与底部导航栏 (`y >= 262`)。
pub fn draw_island_page(c: &Card, env: &crate::app::Env, cfg: &Config) {
    let st = if cfg!(test) {
        let mut s = cached_snapshot();
        if !s.has_polled {
            s.snapshot = BatterySnapshot {
                is_present: env.battery.is_some(),
                percentage: env.battery,
                plugged_in: Some(env.charging),
                charging: Some(env.charging && env.battery.unwrap_or(0) < 100),
                status: normalize_status(
                    env.battery.is_some(),
                    Some(env.charging),
                    Some(env.charging),
                    env.battery,
                    None,
                ),
                seconds_remaining: Some(8100),
                full_life_seconds: Some(18000),
                charge_rate_mw: Some(if env.charging { 24500 } else { -13200 }),
                system_power_mw: Some(25600),
                raw_system_power_mw: Some(12800),
                emi_has_psys: false,
                power_scale_x2: true,
                remaining_capacity_mwh: Some(46200),
                full_charge_capacity_mwh: Some(54600),
                design_capacity_mwh: Some(58000),
                design_voltage_mv: Some(15640),
                cell_type: BatteryCellType::DualCellSeries4S,
                voltage_mv: Some(17371),
                cycle_count: Some(35),
                hw_rate_zero: false,
                granularity_mwh: None,
            };
            s.estimate = PowerEstimate {
                rate_mw: s.snapshot.charge_rate_mw,
                remaining_minutes: Some(135),
                trickle_hold: false,
            };
        }
        s
    } else {
        c.ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        tick_and_snapshot_interval(cfg, 1_000)
    };

    let snap = &st.snapshot;
    let pal = crate::theme::IslandSurfacePalette::dark();
    let card_bg = pal.card_bg;
    let card_border = pal.card_border;
    let muted = pal.text_muted;
    const CX_LEFT: f32 = 38.0;
    const CARD_W: f32 = 343.0;
    const CX_MID: f32 = CX_LEFT + CARD_W * 0.5;
    const CX_RIGHT: f32 = CX_LEFT + CARD_W;

    if !snap.is_present {
        c.fill(CX_LEFT, 36.0, CARD_W, 214.0, 12.0, card_bg);
        c.stroke(CX_LEFT, 36.0, CARD_W, 214.0, 12.0, 0.9, card_border);
        c.circle(CX_MID, 114.0, 19.0, alpha(ACCENT, 0.14));
        draw_mini_glyph(c, CX_MID, 114.0, false, ACCENT);
        c.text(
            CX_MID,
            152.0,
            "未检测到内置电池，岛上将不显示笔记本电池。",
            10.2,
            W::Semibold,
            Color32::WHITE,
            H::Center,
        );
        c.text(
            CX_MID,
            174.0,
            "适用于配备内置电池的笔记本或便携 Windows 设备",
            8.6,
            W::Regular,
            muted,
            H::Center,
        );
        return;
    }

    // 1. 顶部主览卡片 (y = 34..106, h = 72)
    let pct_val = snap.percentage.unwrap_or(0);
    let pct_str = snap.percentage.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
    let charging = snap.charging == Some(true) || snap.status == BatteryStatus::Charging;
    let low = snap.percentage.is_some_and(|p| p <= 20) && !charging;
    let tone = if low {
        Color32::from_rgb(248, 113, 113)
    } else if charging {
        ACCENT
    } else if snap.status == BatteryStatus::Idle {
        Color32::from_rgb(125, 211, 252)
    } else {
        Color32::from_rgb(226, 232, 240)
    };

    c.fill(CX_LEFT, 34.0, CARD_W, 72.0, 10.5, card_bg);
    c.stroke(CX_LEFT, 34.0, CARD_W, 72.0, 10.5, 0.85, card_border);

    c.text(49.0, 62.5, &pct_str, 23.0, W::Bold, tone, H::Left);
    let supply = snap.supply_mode();
    let badge_x = 49.0 + c.text_w(&pct_str, 23.0, W::Bold) + 10.0;
    let status_lbl = match supply {
        SupplyMode::AcDirect => {
            if charging && st.estimate.rate_mw.is_some_and(|r| r > 0) {
                "电源直供 · 充电"
            } else if snap.percentage.is_some_and(|p| p >= 99) {
                "电源直供 · 已满"
            } else {
                "电源直供 · 养护"
            }
        }
        SupplyMode::BatteryDirect => "电池直供",
        SupplyMode::Unknown => snap.status.label_zh(),
    };
    let badge_w = (c.text_w(status_lbl, 8.2, W::Semibold) + 16.0).clamp(62.0, 108.0);
    c.fill(badge_x, 42.5, badge_w, 16.5, 8.25, alpha(tone, 0.16));
    c.text(badge_x + badge_w * 0.5, 53.8, status_lbl, 8.1, W::Semibold, tone, H::Center);

    let mode_base = match supply {
        SupplyMode::AcDirect => "电源直供",
        SupplyMode::BatteryDirect => "电池直供",
        SupplyMode::Unknown => "供电状态未知",
    };
    let mut sub_parts: Vec<String> = vec![mode_base.to_owned()];
    if snap.cell_type != BatteryCellType::Unknown {
        sub_parts.push(snap.cell_type.label_zh().to_owned());
    }
    if let Some(mv) = snap.voltage_mv {
        sub_parts.push(format!("{:.1}V", mv as f32 / 1000.0));
    }
    if let Some(cyc) = snap.cycle_count {
        sub_parts.push(format!("{cyc}次循环"));
    }
    let sub_mode = sub_parts.join(" · ");
    c.text(49.0, 77.5, &sub_mode, 7.9, W::Regular, muted, H::Left);

    let ac_chg_mw = st.estimate.rate_mw.filter(|&r| r > 0).map(|r| r as u32);
    let ac_total_mw = ac_input_power_mw(snap, &st.estimate);
    let right_main = match supply {
        SupplyMode::AcDirect => {
            if let Some(chg) = ac_chg_mw {
                if let Some(sys) = snap.system_power_mw {
                    if let Some(mins) = st.estimate.remaining_minutes {
                        format!(
                            "充+{:.1}W · 机{:.1}W · {}",
                            chg as f32 / 1000.0,
                            sys as f32 / 1000.0,
                            format_duration_zh(mins)
                        )
                    } else {
                        format!("充 +{:.1} W · 整机 {:.1} W", chg as f32 / 1000.0, sys as f32 / 1000.0)
                    }
                } else if let Some(mins) = st.estimate.remaining_minutes {
                    format!("距充满 {}", format_duration_zh(mins))
                } else {
                    "电源直供 · 正在充电".to_owned()
                }
            } else if snap.system_power_mw.is_some() {
                if snap.status == BatteryStatus::Idle && snap.percentage.is_some_and(|p| p >= 99) {
                    "电源直供 · 已充满".to_owned()
                } else {
                    "电源直供 · 整机功耗".to_owned()
                }
            } else if snap.status == BatteryStatus::Idle && snap.percentage.is_some_and(|p| p >= 99) {
                "电源直供 · 电量已满".to_owned()
            } else {
                "电源直供 · 采样中".to_owned()
            }
        }
        SupplyMode::BatteryDirect => {
            if let Some(mins) = st.estimate.remaining_minutes {
                format!("预计可用 {}", format_duration_zh(mins))
            } else if st.estimate.rate_mw.is_some() || snap.system_power_mw.is_some() {
                "电池直供 · 实时功耗".to_owned()
            } else {
                "电池直供 · 采样中".to_owned()
            }
        }
        SupplyMode::Unknown => "正在采样功耗…".to_owned(),
    };
    let rate_str = match supply {
        SupplyMode::AcDirect => {
            if ac_chg_mw.is_some() && snap.system_power_mw.is_some() {
                format!("输入 {:.1} W", ac_total_mw.unwrap_or(0) as f32 / 1000.0)
            } else if let Some(mw) = ac_chg_mw {
                format!("+{:.1} W", mw as f32 / 1000.0)
            } else if let Some(sys) = snap.system_power_mw {
                format!("{:.1} W", sys as f32 / 1000.0)
            } else if let Some(mv) = snap.voltage_mv {
                format!("{:.1} V · 监测中", mv as f32 / 1000.0)
            } else {
                "功耗待采样".to_owned()
            }
        }
        SupplyMode::BatteryDirect => {
            if let Some(mw) = st.estimate.rate_mw {
                format!("{:.1} W", mw as f32 / 1000.0)
            } else if let Some(sys) = snap.system_power_mw {
                format!("-{:.1} W", sys as f32 / 1000.0)
            } else if let Some(mv) = snap.voltage_mv {
                format!("{:.1} V · 监测中", mv as f32 / 1000.0)
            } else {
                "功耗待采样".to_owned()
            }
        }
        SupplyMode::Unknown => st
            .estimate
            .rate_mw
            .map(|mw| format!("{:+.1} W", mw as f32 / 1000.0))
            .unwrap_or_else(|| "功耗待采样".to_owned()),
    };
    c.text(CX_RIGHT - 11.0, 52.5, &right_main, 9.0, W::Semibold, Color32::WHITE, H::Right);
    c.text(CX_RIGHT - 11.0, 72.0, &rate_str, 11.2, W::Bold, tone, H::Right);

    // 底部水平电量进度条 (y = 88.5..96.0)
    let bar_x = 49.0;
    let bar_y = 88.5;
    let bar_w = CARD_W - 22.0;
    let bar_h = 7.0;
    c.fill(bar_x, bar_y, bar_w, bar_h, bar_h * 0.5, Color32::from_white_alpha(20));
    let frac = (pct_val as f32 / 100.0).clamp(0.0, 1.0);
    let fill_w = (bar_w * frac).max(if pct_val > 0 { bar_h } else { 0.0 });
    if fill_w > 0.5 {
        c.fill(bar_x, bar_y, fill_w, bar_h, bar_h * 0.5, tone);
    }
    for tick in [0.25_f32, 0.5, 0.75] {
        let tx = bar_x + bar_w * tick;
        c.fill(tx - 0.4, bar_y + 1.0, 0.8, bar_h - 2.0, 0.0, Color32::from_black_alpha(65));
    }

    // 2. 4 项容量与健康卡 (y = 112..154, h = 42)
    let fmt_wh = |mwh: Option<u32>| -> String {
        mwh.map(|v| format!("{:.1} Wh", v as f32 / 1000.0))
            .unwrap_or_else(|| "--".into())
    };
    let health_str = snap
        .health_percent()
        .map(|h| format!("{h:.0}%"))
        .unwrap_or_else(|| "--".into());
    let metrics = [
        ("电池健康", health_str, tone),
        ("当前容量", fmt_wh(snap.remaining_capacity_mwh), Color32::WHITE),
        ("满电容量", fmt_wh(snap.full_charge_capacity_mwh), Color32::WHITE),
        ("设计容量", fmt_wh(snap.design_capacity_mwh), muted),
    ];
    let col_gap = 6.0;
    let col_w = (CARD_W - col_gap * 3.0) / 4.0;
    for (idx, (label, val, val_col)) in metrics.into_iter().enumerate() {
        let x = CX_LEFT + idx as f32 * (col_w + col_gap);
        c.fill(x, 112.0, col_w, 42.0, 8.5, card_bg);
        c.stroke(x, 112.0, col_w, 42.0, 8.5, 0.75, card_border);
        c.text(x + 8.5, 126.5, label, 7.6, W::Regular, muted, H::Left);
        c.text(x + 8.5, 144.5, &val, 10.6, W::Bold, val_col, H::Left);
    }

    // 3. 24 小时电量曲线 (y = 160..254, h = 94)
    c.fill(CX_LEFT, 160.0, CARD_W, 94.0, 10.0, card_bg);
    c.stroke(CX_LEFT, 160.0, CARD_W, 94.0, 10.0, 0.8, card_border);
    c.text(48.0, 174.5, "24 小时电量曲线", 8.6, W::Semibold, Color32::from_gray(236), H::Left);

    if !cfg.notebook_battery_history_enabled {
        c.text(CX_MID, 214.0, "已在设置中关闭电量历史曲线记录", 8.8, W::Regular, muted, H::Center);
        return;
    }

    let pts = &st.history.points;
    let window_ms: i64 = (BATTERY_HISTORY_HOURS as i64) * 3_600_000;
    let now_unix = chrono::Local::now().timestamp_millis();
    let t_end = now_unix.max(pts.last().map(|p| p.unix_ms).unwrap_or(now_unix));
    let t_start = t_end - window_ms;
    let visible: Vec<&BatteryHistoryPoint> = pts
        .iter()
        .filter(|p| p.unix_ms >= t_start && p.unix_ms <= t_end)
        .collect();
    if visible.is_empty() {
        c.text(CX_MID, 214.0, "正在记录电量变化…", 8.8, W::Regular, muted, H::Center);
        return;
    }

    let gx = 68.0;
    let gy = 183.0;
    let gw = 303.0;
    let gh = 52.0;

    // Y 轴刻度标签与参考横线
    for (frac, lbl) in [(0.0_f32, "100%"), (0.5_f32, "50%"), (1.0_f32, "0%")] {
        let yy = gy + gh * frac;
        c.fill(gx, yy, gw, 0.7, 0.0, Color32::from_white_alpha(18));
        c.text(gx - 5.0, yy + 2.5, lbl, 6.8, W::Regular, Color32::from_gray(138), H::Right);
    }

    let x_for_unix = |unix_ms: i64| -> f32 {
        let u = ((unix_ms - t_start) as f64 / window_ms as f64).clamp(0.0, 1.0) as f32;
        gx + u * gw
    };
    let y_for_pct = |pct: u8| -> f32 {
        gy + gh * (1.0 - (pct as f32 / 100.0).clamp(0.0, 1.0))
    };

    const MAX_CONTIGUOUS_GAP_MS: i64 = 30 * 60_000;
    let mut segments: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut prev_unix: Option<i64> = None;
    for pt in &visible {
        if prev_unix.is_some_and(|pu| pt.unix_ms.saturating_sub(pu) > MAX_CONTIGUOUS_GAP_MS) {
            if !segments.last().is_some_and(Vec::is_empty) {
                segments.push(Vec::new());
            }
        }
        if segments.is_empty() {
            segments.push(Vec::new());
        }
        segments.last_mut().unwrap().push((x_for_unix(pt.unix_ms), y_for_pct(pt.percentage)));
        prev_unix = Some(pt.unix_ms);
    }

    let base_y = gy + gh;
    for seg in &segments {
        if seg.len() >= 2 {
            // 抽稀过密采样点并拼合为单块连续多边形，彻底消除相邻梯形抗锯齿拼接产生的竖向线条感
            let mut smooth: Vec<(f32, f32)> = Vec::with_capacity(seg.len());
            for &(px, py) in seg {
                if let Some(&(lx, ly)) = smooth.last() {
                    if (px - lx).abs() < 1.8 && (py - ly).abs() < 0.8 {
                        continue;
                    }
                }
                smooth.push((px, py));
            }
            if let Some(&last_pt) = seg.last() {
                if smooth.last().copied() != Some(last_pt) {
                    smooth.push(last_pt);
                }
            }
            if smooth.len() >= 2 {
                // 使用三角带 Mesh 逐段填充曲线下方至底线，避免凹凸折线被 convex_polygon 跨弦误填
                let fill_col = alpha(ACCENT, 0.13);
                let mut mesh = egui::Mesh::default();
                for (idx, &(px, py)) in smooth.iter().enumerate() {
                    mesh.colored_vertex(c.pos(px, py), fill_col);
                    mesh.colored_vertex(c.pos(px, base_y), fill_col);
                    if idx > 0 {
                        let base_i = ((idx - 1) * 2) as u32;
                        mesh.add_triangle(base_i, base_i + 2, base_i + 3);
                        mesh.add_triangle(base_i, base_i + 3, base_i + 1);
                    }
                }
                c.painter.add(egui::Shape::mesh(mesh));
                c.path(&smooth, 1.9, ACCENT);
            }
        } else if let Some(&(sx, sy)) = seg.first() {
            c.circle(sx, sy, 2.2, ACCENT);
        }
    }
    if let Some(&(lx, ly)) = segments.last().and_then(|seg| seg.last()) {
        c.circle(lx, ly, 4.8, alpha(ACCENT, 0.25));
        c.circle(lx, ly, 3.0, ACCENT);
    }

    // X 轴固定 24 小时时间刻度
    let fmt_hhmm = |unix_ms: i64| -> String {
        chrono::DateTime::from_timestamp_millis(unix_ms)
            .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_owned())
    };
    c.text(gx, 247.5, &fmt_hhmm(t_start), 6.9, W::Regular, Color32::from_gray(140), H::Left);
    c.text(gx + gw * 0.5, 247.5, &fmt_hhmm(t_end - 12 * 3_600_000), 6.9, W::Regular, Color32::from_gray(140), H::Center);
    c.text(gx + gw, 247.5, "现在", 6.9, W::Regular, Color32::from_gray(140), H::Right);

    let today_date = chrono::Local::now().date_naive();
    let mut hovered_text: Option<String> = None;
    if c.live {
        if let Some(local_ptr) = c.ui.ctx().input(|i| i.pointer.hover_pos()).map(|p| p - c.origin) {
            if local_ptr.x >= gx && local_ptr.x <= gx + gw && local_ptr.y >= gy - 4.0 && local_ptr.y <= gy + gh + 8.0 {
                let u = ((local_ptr.x - gx) / gw).clamp(0.0, 1.0);
                let target_unix = t_start + (window_ms as f64 * u as f64) as i64;
                if let Some(sample) = st.history.nearest_sample_unix(target_unix) {
                    if sample.unix_ms >= t_start && sample.unix_ms <= t_end {
                        let hx = x_for_unix(sample.unix_ms);
                        if (hx - local_ptr.x).abs() <= 18.0 {
                            let hy = y_for_pct(sample.percentage);
                            c.fill(hx - 0.5, gy, 1.0, gh, 0.0, Color32::from_white_alpha(95));
                            c.circle(hx, hy, 3.4, Color32::WHITE);
                            let t_label = chrono::DateTime::from_timestamp_millis(sample.unix_ms)
                                .map(|dt| {
                                    let local = dt.with_timezone(&chrono::Local);
                                    if local.date_naive() == today_date {
                                        local.format("%H:%M").to_string()
                                    } else {
                                        local.format("%m-%d %H:%M").to_string()
                                    }
                                })
                                .unwrap_or_else(|| "--:--".to_owned());
                            let state_lbl = if sample.charging { "充电" } else { "放电" };
                            let pw_part = sample
                                .power_mw
                                .map(|mw| {
                                    let w = mw as f32 / 1000.0;
                                    if mw > 0 { format!(" · +{w:.1}W") } else { format!(" · {w:.1}W") }
                                })
                                .unwrap_or_default();
                            hovered_text = Some(format!("{t_label} · {}% · {state_lbl}{pw_part}", sample.percentage));
                        }
                    }
                }
            }
        }
    }
    if let Some(ht) = hovered_text {
        c.text(371.0, 174.5, &ht, 7.8, W::Semibold, ACCENT, H::Right);
    } else {
        c.text(371.0, 174.5, &format!("24 小时 · {} 点", visible.len()), 7.5, W::Regular, muted, H::Right);
    }
}

pub fn draw_settings_section(ui: &mut egui::Ui) {
    let mut cfg = crate::auralsle_ai_status::config::get();
    if !cfg!(test) {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }
    let st = tick_and_snapshot_interval(&cfg, 1_000);
    let dark = ui.visuals().dark_mode;
    let supply = st.snapshot.supply_mode();
    let ac_chg_mw = st.estimate.rate_mw.filter(|&r| r > 0).map(|r| r as u32);
    let ac_total_mw = ac_input_power_mw(&st.snapshot, &st.estimate);
    let (pill_text, pill_tone) = if !st.snapshot.is_present {
        ("未检测到电池".to_owned(), Color32::from_gray(145))
    } else {
        let watt = match supply {
            SupplyMode::AcDirect => {
                if ac_chg_mw.is_some() && st.snapshot.system_power_mw.is_some() {
                    format!(" · 输入 {:.1} W", ac_total_mw.unwrap_or(0) as f32 / 1000.0)
                } else if let Some(mw) = ac_chg_mw {
                    format!(" · +{:.1} W", mw as f32 / 1000.0)
                } else if let Some(sys) = st.snapshot.system_power_mw {
                    format!(" · {:.1} W", sys as f32 / 1000.0)
                } else {
                    String::new()
                }
            }
            SupplyMode::BatteryDirect => {
                if let Some(mw) = st.estimate.rate_mw {
                    format!(" · {:.1} W", mw as f32 / 1000.0)
                } else if let Some(sys) = st.snapshot.system_power_mw {
                    format!(" · -{:.1} W", sys as f32 / 1000.0)
                } else {
                    String::new()
                }
            }
            SupplyMode::Unknown => String::new(),
        };
        let tone = match supply {
            SupplyMode::AcDirect => Color32::from_rgb(0x38, 0xbd, 0xf8),
            SupplyMode::BatteryDirect => ACCENT,
            SupplyMode::Unknown => Color32::from_gray(150),
        };
        (format!("{}{watt}", supply.label_zh()), tone)
    };
    let summary = if st.snapshot.is_present {
        let pct = st.snapshot.percentage.map(|p| format!("{p}%")).unwrap_or_else(|| "--".into());
        let sys_extra = if supply == SupplyMode::AcDirect {
            match (ac_chg_mw, st.snapshot.system_power_mw) {
                (Some(chg), Some(sys)) => {
                    format!(" · 充 +{:.1} W · 整机 {:.1} W", chg as f32 / 1000.0, sys as f32 / 1000.0)
                }
                (None, Some(sys)) => format!(" · 整机 {:.1} W", sys as f32 / 1000.0),
                _ => String::new(),
            }
        } else if st.estimate.rate_mw.is_some() {
            st.snapshot
                .system_power_mw
                .map(|mw| format!(" · 整机 {:.1} W", mw as f32 / 1000.0))
                .unwrap_or_default()
        } else {
            String::new()
        };
        let eta = st
            .estimate
            .remaining_minutes
            .map(|m| format!(" · {}", format_duration_zh(m)))
            .unwrap_or_default();
        let volt = st
            .snapshot
            .voltage_mv
            .map(|mv| format!(" · {:.1}V", mv as f32 / 1000.0))
            .unwrap_or_default();
        let cell = if st.snapshot.cell_type != BatteryCellType::Unknown {
            format!(" · {}", st.snapshot.cell_type.label_zh())
        } else {
            String::new()
        };
        let health = st
            .snapshot
            .health_percent()
            .map(|h| format!(" · 健康度 {h:.0}%"))
            .unwrap_or_default();
        format!("{pct}{cell} · {}{sys_extra}{eta}{volt}{health}", st.snapshot.status.label_zh())
    } else {
        "未检测到内置电池（台式机或外接 UPS 环境自动隐藏）".to_owned()
    };

    crate::extras::settings_card(ui, |ui| {
        crate::extras::twinkle_parent_panel(ui, "笔记本电池实时状态", &summary, 158.0, 26.0, |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(148.0, 24.0), egui::Sense::hover());
            let fill = if dark {
                alpha(pill_tone, 0.16)
            } else {
                alpha(pill_tone, 0.14)
            };
            let stroke_col = alpha(pill_tone, 0.55);
            let txt_col = if dark {
                crate::paint::mix(pill_tone, Color32::WHITE, 0.25)
            } else {
                crate::paint::mix(pill_tone, Color32::from_rgb(16, 24, 40), 0.35)
            };
            ui.painter().rect_filled(rect, 12.0, fill);
            ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.0_f32, stroke_col), egui::StrokeKind::Inside);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                &pill_text,
                egui::FontId::proportional(11.5),
                txt_col,
            );
        });
    });

    crate::extras::setting_row_card(
        ui,
        "启用笔记本电池岛",
        "在灵动岛顶栏展示本机电池图标，并启用第 16 页笔记本电池详情与 24h 曲线",
        &mut cfg.notebook_battery_enabled,
    );
    ui.add_enabled_ui(cfg.notebook_battery_enabled, |ui| {
        crate::extras::setting_row_card(
            ui,
            "满电自动隐藏",
            "接通电源且电量达到 100% 时自动收起顶栏电量指示，低于 98% 或拔掉电源时自动恢复",
            &mut cfg.notebook_battery_hide_when_full,
        );
        crate::extras::setting_row_card(
            ui,
            "记录 24 小时电量曲线",
            "在扩展电池页中持续采样并绘制最近 24 小时的充放电曲线",
            &mut cfg.notebook_battery_history_enabled,
        );
        let can_clear = cfg.notebook_battery_history_enabled || !st.history.points.is_empty();
        ui.add_enabled_ui(can_clear, |ui| {
            crate::extras::settings_card(ui, |ui| {
                crate::extras::twinkle_parent_panel(
                    ui,
                    "清空 24 小时电量曲线",
                    "清除当前已记录的充放电轨迹并从此刻重新开始采样",
                    108.0,
                    28.0,
                    |ui| {
                        let btn = egui::Button::new(egui::RichText::new(crate::locale::tx("立即清空")).size(12.5))
                            .corner_radius(egui::CornerRadius::same(6))
                            .min_size(egui::vec2(92.0, 26.0));
                        if ui
                            .add(btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            clear_history();
                        }
                    },
                );
            });
        });
        crate::extras::settings_card(ui, |ui| {
            let detected = if st.snapshot.cell_type != BatteryCellType::Unknown {
                format!("当前识别：{}（可手动覆盖功率倍乘系数，解决双电芯只报一半功耗的问题）", st.snapshot.cell_type.label_zh())
            } else {
                "自动依据 SMBIOS / 电池电压识别单电芯或双电芯；若实际功耗偏低一半可手动切换".to_owned()
            };
            ui.label(egui::RichText::new(crate::locale::tx("电池电芯类型与功率校准")).size(13.5).strong());
            ui.label(
                egui::RichText::new(detected)
                    .size(11.5)
                    .color(crate::theme::GRAY),
            );
            ui.add_space(6.0);
            crate::extras::settings_segmented(
                ui,
                &mut cfg.notebook_battery_cell_mode,
                &[
                    (0u8, "自动识别"),
                    (1u8, "单电芯 (×1)"),
                    (2u8, "双电芯 (×2)"),
                ],
                96.0,
            );
        });
    });

    let prev = crate::auralsle_ai_status::config::get();
    if cfg.notebook_battery_enabled != prev.notebook_battery_enabled
        || cfg.notebook_battery_hide_when_full != prev.notebook_battery_hide_when_full
        || cfg.notebook_battery_history_enabled != prev.notebook_battery_history_enabled
        || cfg.notebook_battery_cell_mode != prev.notebook_battery_cell_mode
    {
        crate::auralsle_ai_status::config::update(|c| {
            c.notebook_battery_enabled = cfg.notebook_battery_enabled;
            c.notebook_battery_hide_when_full = cfg.notebook_battery_hide_when_full;
            c.notebook_battery_history_enabled = cfg.notebook_battery_history_enabled;
            c.notebook_battery_cell_mode = cfg.notebook_battery_cell_mode;
        });
        if cfg.notebook_battery_cell_mode != prev.notebook_battery_cell_mode {
            reapply_cell_mode_to_cache(&cfg);
        }
    }
}

#[cfg(windows)]
#[derive(Default)]
struct IoctlBatteryMetrics {
    has_battery: bool,
    remaining_mwh: Option<u32>,
    full_charge_mwh: Option<u32>,
    design_mwh: Option<u32>,
    rate_mw: Option<i32>,
    raw_rate: Option<i32>,
    rate_zero: bool,
    granularity_mwh: Option<u32>,
    voltage_mv: Option<u32>,
    cycle_count: Option<u32>,
    estimated_secs: Option<u32>,
    plugged_in: Option<bool>,
    charging: Option<bool>,
    discharging: Option<bool>,
}

#[cfg(windows)]
fn read_ioctl_battery_metrics() -> IoctlBatteryMetrics {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        GUID_DEVCLASS_BATTERY, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Power::{
        BatteryEstimatedTime, BatteryGranularityInformation, BATTERY_CAPACITY_RELATIVE,
        BATTERY_CHARGING, BATTERY_DISCHARGING, BATTERY_INFORMATION, BATTERY_POWER_ON_LINE,
        BATTERY_QUERY_INFORMATION, BATTERY_REPORTING_SCALE, BATTERY_STATUS,
        BATTERY_UNKNOWN_CAPACITY, BATTERY_UNKNOWN_VOLTAGE, BATTERY_WAIT_STATUS, BatteryInformation,
        IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
    };

    struct DevInfoGuard(HDEVINFO);
    impl Drop for DevInfoGuard {
        fn drop(&mut self) {
            let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    let mut out = IoctlBatteryMetrics::default();
    let Ok(hdev) = (unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_BATTERY),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }) else {
        return out;
    };
    let _dev_guard = DevInfoGuard(hdev);

    let mut rem_sum: u64 = 0;
    let mut rem_any = false;
    let mut full_sum: u64 = 0;
    let mut full_any = false;
    let mut design_sum: u64 = 0;
    let mut design_any = false;
    let mut rate_sum: i64 = 0;
    let mut rate_any = false;
    let mut raw_rate_first: Option<i32> = None;
    let mut any_rate_zero = false;
    let mut min_granularity: Option<u32> = None;
    let mut volt_sum: u64 = 0;
    let mut volt_cnt: u64 = 0;
    let mut max_cycle: u32 = 0;
    let mut est_secs: Option<u32> = None;
    let mut any_on_line = false;
    let mut any_charging = false;
    let mut any_discharging = false;
    let mut saw_status = false;

    for member_index in 0u32..8 {
        let mut did = SP_DEVICE_INTERFACE_DATA {
            cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        if unsafe { SetupDiEnumDeviceInterfaces(hdev, None, &GUID_DEVCLASS_BATTERY, member_index, &mut did) }.is_err() {
            break;
        }
        let mut req_size = 0u32;
        let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(hdev, &did, None, 0, Some(&mut req_size), None) };
        let header_size = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        if req_size < header_size || req_size > 4096 {
            continue;
        }
        let words = (req_size as usize + 3) / 4;
        let mut buf = vec![0u32; words];
        let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*detail_ptr).cbSize = header_size;
        }
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(hdev, &did, Some(detail_ptr), req_size, None, None)
        }
        .is_err()
        {
            continue;
        }
        let path_ptr = unsafe { std::ptr::addr_of!((*detail_ptr).DevicePath).cast::<u16>() };
        let Ok(handle) = (unsafe {
            CreateFileW(
                PCWSTR(path_ptr),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .or_else(|_| {
                CreateFileW(
                    PCWSTR(path_ptr),
                    GENERIC_READ.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            })
        }) else {
            continue;
        };
        let _handle_guard = HandleGuard(handle);

        let wait_ms: u32 = 0;
        let mut tag: u32 = 0;
        let mut bytes: u32 = 0;
        if unsafe {
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_TAG,
                Some((&wait_ms as *const u32).cast()),
                std::mem::size_of::<u32>() as u32,
                Some((&mut tag as *mut u32).cast()),
                std::mem::size_of::<u32>() as u32,
                Some(&mut bytes),
                None,
            )
        }
        .is_err()
            || tag == 0
        {
            continue;
        }

        let bqi = BATTERY_QUERY_INFORMATION {
            BatteryTag: tag,
            InformationLevel: BatteryInformation,
            AtRate: 0,
        };
        let mut binfo = BATTERY_INFORMATION::default();
        let info_ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_INFORMATION,
                Some((&bqi as *const BATTERY_QUERY_INFORMATION).cast()),
                std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                Some((&mut binfo as *mut BATTERY_INFORMATION).cast()),
                std::mem::size_of::<BATTERY_INFORMATION>() as u32,
                Some(&mut bytes),
                None,
            )
        }
        .is_ok();
        let relative = info_ok && (binfo.Capabilities & BATTERY_CAPACITY_RELATIVE) != 0;
        if info_ok && !relative {
            if binfo.DesignedCapacity > 0 && binfo.DesignedCapacity != BATTERY_UNKNOWN_CAPACITY {
                design_sum += binfo.DesignedCapacity as u64;
                design_any = true;
            }
            if binfo.FullChargedCapacity > 0 && binfo.FullChargedCapacity != BATTERY_UNKNOWN_CAPACITY {
                full_sum += binfo.FullChargedCapacity as u64;
                full_any = true;
            }
            if binfo.CycleCount > 0 {
                max_cycle = max_cycle.max(binfo.CycleCount);
            }
            let bqi_gran = BATTERY_QUERY_INFORMATION {
                BatteryTag: tag,
                InformationLevel: BatteryGranularityInformation,
                AtRate: 0,
            };
            let mut scales = [BATTERY_REPORTING_SCALE::default(); 4];
            let mut gran_bytes = 0u32;
            if unsafe {
                DeviceIoControl(
                    handle,
                    IOCTL_BATTERY_QUERY_INFORMATION,
                    Some((&bqi_gran as *const BATTERY_QUERY_INFORMATION).cast()),
                    std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                    Some(scales.as_mut_ptr().cast()),
                    std::mem::size_of_val(&scales) as u32,
                    Some(&mut gran_bytes),
                    None,
                )
            }
            .is_ok()
            {
                let count = (gran_bytes as usize / std::mem::size_of::<BATTERY_REPORTING_SCALE>()).min(4);
                for sc in &scales[..count] {
                    if sc.Granularity > 0 && sc.Granularity <= 5_000 {
                        min_granularity = Some(min_granularity.map_or(sc.Granularity, |cur| cur.min(sc.Granularity)));
                    }
                }
            }
        }

        let bqi_eta = BATTERY_QUERY_INFORMATION {
            BatteryTag: tag,
            InformationLevel: BatteryEstimatedTime,
            AtRate: 0,
        };
        let mut raw_eta: u32 = 0;
        if unsafe {
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_INFORMATION,
                Some((&bqi_eta as *const BATTERY_QUERY_INFORMATION).cast()),
                std::mem::size_of::<BATTERY_QUERY_INFORMATION>() as u32,
                Some((&mut raw_eta as *mut u32).cast()),
                std::mem::size_of::<u32>() as u32,
                Some(&mut bytes),
                None,
            )
        }
        .is_ok()
            && raw_eta > 0
            && raw_eta != BATTERY_LIFE_UNKNOWN
        {
            est_secs = Some(est_secs.map_or(raw_eta, |cur| cur.saturating_add(raw_eta)));
        }

        let bws = BATTERY_WAIT_STATUS {
            BatteryTag: tag,
            Timeout: 0,
            PowerState: 0,
            LowCapacity: 0,
            HighCapacity: 0,
        };
        let mut bst = BATTERY_STATUS::default();
        if unsafe {
            DeviceIoControl(
                handle,
                IOCTL_BATTERY_QUERY_STATUS,
                Some((&bws as *const BATTERY_WAIT_STATUS).cast()),
                std::mem::size_of::<BATTERY_WAIT_STATUS>() as u32,
                Some((&mut bst as *mut BATTERY_STATUS).cast()),
                std::mem::size_of::<BATTERY_STATUS>() as u32,
                Some(&mut bytes),
                None,
            )
        }
        .is_ok()
        {
            out.has_battery = true;
            saw_status = true;
            if bst.Voltage > 0 && bst.Voltage != BATTERY_UNKNOWN_VOLTAGE {
                volt_sum += bst.Voltage as u64;
                volt_cnt += 1;
            }
            if !relative && bst.Capacity > 0 && bst.Capacity != BATTERY_UNKNOWN_CAPACITY {
                rem_sum += bst.Capacity as u64;
                rem_any = true;
            }
            if (bst.PowerState & BATTERY_POWER_ON_LINE) != 0 {
                any_on_line = true;
            }
            if (bst.PowerState & BATTERY_CHARGING) != 0 {
                any_charging = true;
            }
            if (bst.PowerState & BATTERY_DISCHARGING) != 0 {
                any_discharging = true;
            }
            if !relative {
                if raw_rate_first.is_none() {
                    raw_rate_first = Some(bst.Rate);
                }
                if bst.Rate == 0 {
                    any_rate_zero = true;
                } else if let Some(valid) = sanitize_hw_rate(bst.Rate) {
                    let mag = valid.unsigned_abs() as i32;
                    let is_dis = (bst.PowerState & BATTERY_DISCHARGING) != 0;
                    let is_chg = (bst.PowerState & BATTERY_CHARGING) != 0;
                    let signed = if is_dis && !is_chg {
                        -mag
                    } else if is_chg && !is_dis {
                        mag
                    } else {
                        valid
                    };
                    rate_sum += signed as i64;
                    rate_any = true;
                }
            }
        }
    }

    if rem_any {
        out.remaining_mwh = Some(rem_sum.min(u32::MAX as u64) as u32);
    }
    if full_any {
        out.full_charge_mwh = Some(full_sum.min(u32::MAX as u64) as u32);
    }
    if design_any {
        out.design_mwh = Some(design_sum.min(u32::MAX as u64) as u32);
    }
    out.raw_rate = raw_rate_first;
    out.granularity_mwh = min_granularity;
    if rate_any {
        if let Ok(r) = i32::try_from(rate_sum) {
            out.rate_mw = sanitize_hw_rate(r);
        }
    } else if any_rate_zero {
        out.rate_zero = true;
    }
    if volt_cnt > 0 {
        out.voltage_mv = Some((volt_sum / volt_cnt) as u32);
    }
    if max_cycle > 0 {
        out.cycle_count = Some(max_cycle);
    }
    out.estimated_secs = est_secs;
    if saw_status {
        out.plugged_in = Some(any_on_line);
        out.charging = Some(any_charging);
        out.discharging = Some(any_discharging);
    }
    out
}

#[cfg(windows)]
mod emi_meter {
    use super::{emi_delta_to_mw, parse_emi_metadata_v2, select_emi_channels};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    const IOCTL_EMI_GET_VERSION: u32 = 0x0022_4000;
    const IOCTL_EMI_GET_METADATA_SIZE: u32 = 0x0022_4004;
    const IOCTL_EMI_GET_METADATA: u32 = 0x0022_4008;
    const IOCTL_EMI_GET_MEASUREMENT: u32 = 0x0022_400C;

    fn guid_energy_meter() -> GUID {
        GUID::from_values(
            0x45bd_8344,
            0x7ed6,
            0x49cf,
            [0xa4, 0x40, 0xc2, 0x76, 0xc9, 0x33, 0xb0, 0x53],
        )
    }

    struct EmiHandle(HANDLE);
    // Win32 设备句柄（非 overlapped）可在 Mutex 保护下安全跨线程查询与释放。
    unsafe impl Send for EmiHandle {}
    impl Drop for EmiHandle {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    struct EmiDevice {
        handle: EmiHandle,
        channel_count: usize,
        selected: Vec<usize>,
        has_psys: bool,
        prev: Vec<(u64, u64)>,
    }

    #[derive(Default)]
    struct EmiMeterState {
        initialized: bool,
        devices: Vec<EmiDevice>,
        last_mw: Option<u32>,
        last_has_psys: bool,
        last_at: Option<Instant>,
    }

    impl EmiMeterState {
        fn open_devices(&mut self) {
            self.devices.clear();
            struct DevInfoGuard(HDEVINFO);
            impl Drop for DevInfoGuard {
                fn drop(&mut self) {
                    let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
                }
            }
            let guid = guid_energy_meter();
            let Ok(hdev) = (unsafe {
                SetupDiGetClassDevsW(Some(&guid), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE)
            }) else {
                return;
            };
            let _dev_guard = DevInfoGuard(hdev);

            for member_index in 0u32..8 {
                let mut did = SP_DEVICE_INTERFACE_DATA {
                    cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..Default::default()
                };
                if unsafe { SetupDiEnumDeviceInterfaces(hdev, None, &guid, member_index, &mut did) }.is_err() {
                    break;
                }
                let mut req_size = 0u32;
                let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(hdev, &did, None, 0, Some(&mut req_size), None) };
                let header_size = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if req_size < header_size || req_size > 4096 {
                    continue;
                }
                let words = (req_size as usize + 3) / 4;
                let mut buf = vec![0u32; words];
                let detail_ptr = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                unsafe {
                    (*detail_ptr).cbSize = header_size;
                }
                if unsafe {
                    SetupDiGetDeviceInterfaceDetailW(hdev, &did, Some(detail_ptr), req_size, None, None)
                }
                .is_err()
                {
                    continue;
                }
                let path_ptr = unsafe { std::ptr::addr_of!((*detail_ptr).DevicePath).cast::<u16>() };
                let Ok(handle) = (unsafe {
                    CreateFileW(
                        PCWSTR(path_ptr),
                        GENERIC_READ.0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        None,
                        OPEN_EXISTING,
                        FILE_ATTRIBUTE_NORMAL,
                        None,
                    )
                }) else {
                    continue;
                };
                let handle = EmiHandle(handle);
                let mut ver_buf = [0u8; 2];
                let mut ret = 0u32;
                if unsafe {
                    DeviceIoControl(
                        handle.0,
                        IOCTL_EMI_GET_VERSION,
                        None,
                        0,
                        Some(ver_buf.as_mut_ptr().cast()),
                        ver_buf.len() as u32,
                        Some(&mut ret),
                        None,
                    )
                }
                .is_err()
                    || ret < 2
                {
                    continue;
                }
                let version = u16::from_le_bytes(ver_buf);
                let mut msz = 0u32;
                if unsafe {
                    DeviceIoControl(
                        handle.0,
                        IOCTL_EMI_GET_METADATA_SIZE,
                        None,
                        0,
                        Some((&mut msz as *mut u32).cast()),
                        4,
                        Some(&mut ret),
                        None,
                    )
                }
                .is_err()
                    || msz < 8
                    || msz > 65_536
                {
                    continue;
                }
                let mut meta = vec![0u8; msz as usize];
                if unsafe {
                    DeviceIoControl(
                        handle.0,
                        IOCTL_EMI_GET_METADATA,
                        None,
                        0,
                        Some(meta.as_mut_ptr().cast()),
                        msz,
                        Some(&mut ret),
                        None,
                    )
                }
                .is_err()
                {
                    continue;
                }
                let meta_slice = &meta[..(ret as usize).min(meta.len())];
                if version == 2 {
                    let channels = parse_emi_metadata_v2(meta_slice);
                    let selected = select_emi_channels(&channels);
                    let has_psys = selected.iter().any(|&i| {
                        let u = channels[i].1.to_ascii_uppercase();
                        u.contains("PSYS") || u.contains("PLATFORM")
                    });
                    if !channels.is_empty() && !selected.is_empty() {
                        self.devices.push(EmiDevice {
                            handle,
                            channel_count: channels.len(),
                            selected,
                            has_psys,
                            prev: Vec::new(),
                        });
                    }
                } else if version == 1 && meta_slice.len() >= 4 {
                    let unit = u32::from_le_bytes([meta_slice[0], meta_slice[1], meta_slice[2], meta_slice[3]]);
                    if unit == 0 {
                        self.devices.push(EmiDevice {
                            handle,
                            channel_count: 1,
                            selected: vec![0],
                            has_psys: false,
                            prev: Vec::new(),
                        });
                    }
                }
            }
        }

        fn sample(&mut self) -> Option<(u32, bool)> {
            if !self.initialized {
                self.initialized = true;
                self.open_devices();
            }
            if self.devices.is_empty() {
                return None;
            }
            let mut sum_mw = 0.0_f64;
            let mut any_valid = false;
            let mut saw_psys = false;
            let mut any_failed = false;
            for dev in &mut self.devices {
                let need_bytes = dev.channel_count * 16;
                let mut buf = vec![0u8; need_bytes];
                let mut ret = 0u32;
                if unsafe {
                    DeviceIoControl(
                        dev.handle.0,
                        IOCTL_EMI_GET_MEASUREMENT,
                        None,
                        0,
                        Some(buf.as_mut_ptr().cast()),
                        need_bytes as u32,
                        Some(&mut ret),
                        None,
                    )
                }
                .is_err()
                    || (ret as usize) < need_bytes
                {
                    any_failed = true;
                    continue;
                }
                let mut cur = Vec::with_capacity(dev.channel_count);
                for ch in 0..dev.channel_count {
                    let off = ch * 16;
                    let e = u64::from_le_bytes(buf[off..off + 8].try_into().unwrap_or([0; 8]));
                    let t = u64::from_le_bytes(buf[off + 8..off + 16].try_into().unwrap_or([0; 8]));
                    cur.push((e, t));
                }
                if dev.prev.len() != dev.channel_count {
                    dev.prev = cur;
                    continue;
                }
                let max_dt = dev
                    .selected
                    .iter()
                    .filter_map(|&idx| {
                        let (_, pt) = dev.prev[idx];
                        let (_, ct) = cur[idx];
                        ct.checked_sub(pt)
                    })
                    .max()
                    .unwrap_or(0);
                // 避免并发短间隔（<500ms）覆写基准点；若计数器归零/休眠回退则重置基准。
                let rolled_back = dev
                    .selected
                    .iter()
                    .any(|&idx| cur[idx].0 < dev.prev[idx].0 || cur[idx].1 < dev.prev[idx].1);
                if rolled_back || max_dt > 600_000_000 {
                    dev.prev = cur;
                    continue;
                }
                if max_dt < 5_000_000 {
                    continue;
                }
                let mut dev_mw = 0.0_f64;
                let mut dev_any = false;
                for &idx in &dev.selected {
                    let (pe, pt) = dev.prev[idx];
                    let (ce, ct) = cur[idx];
                    if let Some(mw) = emi_delta_to_mw(pe, pt, ce, ct) {
                        dev_mw += mw;
                        dev_any = true;
                    }
                }
                dev.prev = cur;
                if dev_any && dev_mw >= 100.0 && dev_mw <= 300_000.0 {
                    sum_mw += dev_mw;
                    any_valid = true;
                    if dev.has_psys {
                        saw_psys = true;
                    }
                }
            }
            if any_failed {
                self.devices.clear();
                self.initialized = false;
            }
            let now = Instant::now();
            if any_valid && (100.0..=300_000.0).contains(&sum_mw) {
                let rounded = sum_mw.round() as u32;
                self.last_mw = Some(rounded);
                self.last_has_psys = saw_psys;
                self.last_at = Some(now);
                return Some((rounded, saw_psys));
            }
            if let (Some(prev), Some(at)) = (self.last_mw, self.last_at) {
                if now.duration_since(at).as_secs() <= 10 {
                    return Some((prev, self.last_has_psys));
                }
            }
            None
        }
    }

    pub(super) fn sample_system_power_mw() -> Option<(u32, bool)> {
        static METER: OnceLock<Mutex<EmiMeterState>> = OnceLock::new();
        let mtx = METER.get_or_init(|| Mutex::new(EmiMeterState::default()));
        let Ok(mut st) = mtx.lock() else {
            return None;
        };
        st.sample()
    }
}

#[cfg(windows)]
fn read_smbios_battery_design_voltage_mv() -> Option<u32> {
    use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
    static CACHED: OnceLock<Option<u32>> = OnceLock::new();
    *CACHED.get_or_init(|| {
        let needed = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
        if !(12..=1_048_576).contains(&needed) {
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let got = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) };
        if got < 12 || (got as usize) > buf.len() {
            return None;
        }
        let table_len = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
        let end = (got as usize).min(8usize.saturating_add(table_len));
        let mut pos = 8usize;
        while pos + 4 <= end {
            let typ = buf[pos];
            let len = buf[pos + 1] as usize;
            if len < 4 || pos + len > end {
                break;
            }
            if typ == 22 && len >= 0x0E {
                let design_volt = u16::from_le_bytes([buf[pos + 0x0C], buf[pos + 0x0D]]) as u32;
                if (2_500..=25_000).contains(&design_volt) {
                    return Some(design_volt);
                }
            }
            let mut p = pos + len;
            while p + 1 < end && !(buf[p] == 0 && buf[p + 1] == 0) {
                p += 1;
            }
            if p + 1 >= end {
                break;
            }
            pos = p + 2;
        }
        None
    })
}

#[cfg(windows)]
pub fn read_system_battery_snapshot() -> BatterySnapshot {
    read_system_battery_snapshot_with_diag().0
}

#[cfg(windows)]
fn read_system_battery_snapshot_with_diag() -> (BatterySnapshot, RawPowerDiag) {
    use windows::Win32::System::Power::{
        CallNtPowerInformation, GetPwrCapabilities, GetSystemPowerStatus, SystemBatteryState,
        BATTERY_UNKNOWN_CAPACITY, SYSTEM_BATTERY_STATE, SYSTEM_POWER_CAPABILITIES,
        SYSTEM_POWER_STATUS,
    };

    let mut diag = RawPowerDiag::default();
    let mut sps = SYSTEM_POWER_STATUS::default();
    let sps_ok = unsafe { GetSystemPowerStatus(&mut sps) }.is_ok();
    let mut cap = SYSTEM_POWER_CAPABILITIES::default();
    let cap_ok = unsafe { GetPwrCapabilities(&mut cap) }.as_bool();

    let no_sys_battery = (sps_ok && (sps.BatteryFlag == BATTERY_FLAG_UNKNOWN || (sps.BatteryFlag & BATTERY_FLAG_NO_BATTERY) != 0))
        || (cap_ok && (!cap.SystemBatteriesPresent.as_bool() || cap.BatteriesAreShortTerm.as_bool()));

    let percentage = if sps_ok && sps.BatteryLifePercent <= 100 {
        Some(sps.BatteryLifePercent)
    } else {
        None
    };
    let mut plugged_in = if sps_ok {
        match sps.ACLineStatus {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    } else {
        None
    };
    let mut charging = if sps_ok && sps.BatteryFlag != BATTERY_FLAG_UNKNOWN {
        Some((sps.BatteryFlag & BATTERY_FLAG_CHARGING) != 0)
    } else {
        None
    };
    let mut seconds_remaining = if sps_ok
        && plugged_in == Some(false)
        && charging != Some(true)
        && sps.BatteryLifeTime != 0
        && sps.BatteryLifeTime != BATTERY_LIFE_UNKNOWN
    {
        Some(sps.BatteryLifeTime)
    } else {
        None
    };
    let full_life_seconds = if sps_ok && sps.BatteryFullLifeTime != 0 && sps.BatteryFullLifeTime != BATTERY_LIFE_UNKNOWN {
        Some(sps.BatteryFullLifeTime)
    } else {
        None
    };

    let mut remaining_capacity_mwh = None;
    let mut full_charge_capacity_mwh = None;
    let mut design_capacity_mwh = None;
    let mut charge_rate_mw = None;
    let mut voltage_mv = None;
    let mut cycle_count = None;
    let mut winrt_status = None;
    let mut hw_rate_zero = false;
    let mut granularity_mwh = None;

    if !no_sys_battery {
        // 优先级 1：直采物理电池驱动 IOCTL_BATTERY_QUERY_STATUS / INFORMATION（精确瞬时功耗与 mWh）
        let ioctl = read_ioctl_battery_metrics();
        diag.ioctl_rate = ioctl.raw_rate;
        if ioctl.has_battery {
            if ioctl.remaining_mwh.is_some() {
                remaining_capacity_mwh = ioctl.remaining_mwh;
            }
            if ioctl.full_charge_mwh.is_some() {
                full_charge_capacity_mwh = ioctl.full_charge_mwh;
            }
            if ioctl.design_mwh.is_some() {
                design_capacity_mwh = ioctl.design_mwh;
            }
            if ioctl.rate_mw.is_some() {
                charge_rate_mw = ioctl.rate_mw;
            }
            hw_rate_zero |= ioctl.rate_zero;
            if ioctl.granularity_mwh.is_some() {
                granularity_mwh = ioctl.granularity_mwh;
            }
            if ioctl.voltage_mv.is_some() {
                voltage_mv = ioctl.voltage_mv;
            }
            if ioctl.cycle_count.is_some() {
                cycle_count = ioctl.cycle_count;
            }
            if plugged_in.is_none() {
                plugged_in = ioctl.plugged_in;
            }
            if charging.is_none() || (ioctl.charging == Some(true) && charging != Some(true)) {
                if ioctl.charging.is_some() {
                    charging = ioctl.charging;
                }
            }
            if seconds_remaining.is_none() && ioctl.discharging == Some(true) && ioctl.charging != Some(true) {
                seconds_remaining = ioctl.estimated_secs;
            }
            if ioctl.discharging == Some(true) && charging != Some(true) {
                winrt_status = Some(BatteryStatus::Discharging);
            } else if ioctl.charging == Some(true) {
                winrt_status = Some(BatteryStatus::Charging);
            }
        }

        // 优先级 2：CallNtPowerInformation(SystemBatteryState) 填补任何缺失字段（不因 WinRT Some(0) 被跳过）
        let mut sbs = SYSTEM_BATTERY_STATE::default();
        let nt_ok = unsafe {
            CallNtPowerInformation(
                SystemBatteryState,
                None,
                0,
                Some((&mut sbs as *mut SYSTEM_BATTERY_STATE).cast()),
                std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32,
            )
        }
        .0 >= 0;
        if nt_ok && sbs.BatteryPresent.as_bool() {
            diag.sbs_rate = Some(sbs.Rate as i32);
            if remaining_capacity_mwh.is_none() && sbs.RemainingCapacity > 0 && sbs.RemainingCapacity != BATTERY_UNKNOWN_CAPACITY {
                remaining_capacity_mwh = Some(sbs.RemainingCapacity);
            }
            if full_charge_capacity_mwh.is_none() && sbs.MaxCapacity > 0 && sbs.MaxCapacity != BATTERY_UNKNOWN_CAPACITY {
                full_charge_capacity_mwh = Some(sbs.MaxCapacity);
            }
            if charge_rate_mw.is_none() {
                if sbs.Rate == 0 {
                    hw_rate_zero = true;
                } else if let Some(valid) = sanitize_hw_rate(sbs.Rate as i32) {
                    let mag = valid.unsigned_abs() as i32;
                    charge_rate_mw = Some(if sbs.Discharging.as_bool() && !sbs.Charging.as_bool() {
                        -mag
                    } else if sbs.Charging.as_bool() && !sbs.Discharging.as_bool() {
                        mag
                    } else {
                        valid
                    });
                }
            }
            if plugged_in.is_none() {
                plugged_in = Some(sbs.AcOnLine.as_bool());
            }
            if charging.is_none() {
                charging = Some(sbs.Charging.as_bool());
            }
            if seconds_remaining.is_none()
                && sbs.Discharging.as_bool()
                && sbs.EstimatedTime > 0
                && sbs.EstimatedTime != BATTERY_LIFE_UNKNOWN
            {
                seconds_remaining = Some(sbs.EstimatedTime);
            }
        }

        // 优先级 3：WinRT AggregateBattery（补充设计容量或硬件功率与状态）
        if let Ok(agg) = windows::Devices::Power::Battery::AggregateBattery() {
            if let Ok(report) = agg.GetReport() {
                if remaining_capacity_mwh.is_none() {
                    remaining_capacity_mwh = report
                        .RemainingCapacityInMilliwattHours()
                        .ok()
                        .and_then(|v| v.Value().ok())
                        .filter(|&v| v > 0)
                        .map(|v| v as u32);
                }
                if full_charge_capacity_mwh.is_none() {
                    full_charge_capacity_mwh = report
                        .FullChargeCapacityInMilliwattHours()
                        .ok()
                        .and_then(|v| v.Value().ok())
                        .filter(|&v| v > 0)
                        .map(|v| v as u32);
                }
                if design_capacity_mwh.is_none() {
                    design_capacity_mwh = report
                        .DesignCapacityInMilliwattHours()
                        .ok()
                        .and_then(|v| v.Value().ok())
                        .filter(|&v| v > 0)
                        .map(|v| v as u32);
                }
                if let Ok(raw_winrt) = report.ChargeRateInMilliwatts().and_then(|v| v.Value()) {
                    diag.winrt_rate = Some(raw_winrt);
                    if charge_rate_mw.is_none() {
                        if raw_winrt == 0 {
                            hw_rate_zero = true;
                        } else {
                            charge_rate_mw = sanitize_hw_rate(raw_winrt);
                        }
                    }
                }
                if winrt_status.is_none() {
                    if let Some(r) = charge_rate_mw {
                        winrt_status = if r > 0 {
                            Some(BatteryStatus::Charging)
                        } else if r < 0 {
                            Some(BatteryStatus::Discharging)
                        } else {
                            None
                        };
                    }
                }
            }
        }
    }

    let percentage = percentage.or_else(|| {
        let (rem, full) = (remaining_capacity_mwh?, full_charge_capacity_mwh?);
        (full > 0).then(|| ((rem as u64 * 100) / full as u64).min(100) as u8)
    });

    let is_present = !no_sys_battery
        && winrt_status != Some(BatteryStatus::NotPresent)
        && (percentage.is_some() || remaining_capacity_mwh.is_some() || full_charge_capacity_mwh.is_some());

    let status = normalize_status(is_present, charging, plugged_in, percentage, winrt_status);

    let design_voltage_mv = if is_present && !cfg!(test) {
        read_smbios_battery_design_voltage_mv()
    } else {
        None
    };
    let cell_type = if is_present {
        let charging_or_full = charging == Some(true)
            || plugged_in == Some(true)
            || matches!(status, BatteryStatus::Charging | BatteryStatus::Idle);
        detect_cell_type(design_voltage_mv, voltage_mv, charging_or_full)
    } else {
        BatteryCellType::Unknown
    };

    let (raw_system_power_mw, emi_has_psys) = if is_present && !cfg!(test) {
        match emi_meter::sample_system_power_mw() {
            Some((mw, psys)) => (Some(mw), psys),
            None => (None, false),
        }
    } else {
        (None, false)
    };
    let (system_power_mw, power_scale_x2) = match raw_system_power_mw {
        Some(raw_mw) => {
            let mode = crate::auralsle_ai_status::config::get().notebook_battery_cell_mode;
            let (cal, x2) = calibrate_emi_system_power_mw(raw_mw, emi_has_psys, cell_type, mode);
            (Some(cal), x2)
        }
        None => (None, false),
    };
    diag.raw_emi_mw = raw_system_power_mw;
    diag.emi_mw = system_power_mw;

    let snap = BatterySnapshot {
        is_present,
        percentage,
        plugged_in,
        charging,
        status,
        seconds_remaining,
        full_life_seconds,
        charge_rate_mw,
        system_power_mw,
        raw_system_power_mw,
        emi_has_psys,
        power_scale_x2,
        remaining_capacity_mwh,
        full_charge_capacity_mwh,
        design_capacity_mwh,
        design_voltage_mv,
        cell_type,
        voltage_mv,
        cycle_count,
        hw_rate_zero: charge_rate_mw.is_none() && hw_rate_zero,
        granularity_mwh,
    };
    (snap, diag)
}

#[cfg(not(windows))]
pub fn read_system_battery_snapshot() -> BatterySnapshot {
    BatterySnapshot::default()
}

#[cfg(not(windows))]
fn read_system_battery_snapshot_with_diag() -> (BatterySnapshot, RawPowerDiag) {
    (BatterySnapshot::default(), RawPowerDiag::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snap(pct: u8, plugged_in: bool, charging: bool) -> BatterySnapshot {
        BatterySnapshot {
            is_present: true,
            percentage: Some(pct),
            plugged_in: Some(plugged_in),
            charging: Some(charging),
            status: if charging {
                BatteryStatus::Charging
            } else if !plugged_in {
                BatteryStatus::Discharging
            } else {
                BatteryStatus::Idle
            },
            seconds_remaining: None,
            full_life_seconds: None,
            charge_rate_mw: None,
            system_power_mw: None,
            remaining_capacity_mwh: Some(pct as u32 * 500),
            full_charge_capacity_mwh: Some(50_000),
            design_capacity_mwh: Some(55_000),
            ..Default::default()
        }
    }

    #[test]
    fn desktop_or_short_term_ups_normalizes_to_not_present() {
        assert_eq!(
            normalize_status(false, Some(false), Some(true), Some(100), None),
            BatteryStatus::NotPresent
        );
    }

    #[test]
    fn power_rate_estimator_computes_eta_from_delta_samples() {
        let mut tracker = BatteryEnergySamples::default();
        let mut s1 = sample_snap(80, false, false);
        s1.remaining_capacity_mwh = Some(40_000);
        tracker.push(0, &s1);

        let mut s2 = sample_snap(79, false, false);
        s2.remaining_capacity_mwh = Some(39_950); // -50 mWh over 12s => -15_000 mW
        tracker.push(12_000, &s2);

        let est = tracker.estimate(&s2);
        assert_eq!(est.rate_mw, Some(-15_000));
        // 39_950 mWh / 15_000 mW * 60 = 159 min
        assert_eq!(est.remaining_minutes, Some(159));
        assert_eq!(format_duration_hm(159), "2:39");
    }

    #[test]
    fn hide_when_full_hysteresis_behaves_per_pr126() {
        let mut latched = false;
        let full_ac = sample_snap(100, true, false);
        assert!(should_hide_readout(&full_ac, true, &mut latched));
        assert!(latched);

        // 99%..98% stays latched while still plugged in
        let near_full = sample_snap(98, true, false);
        assert!(should_hide_readout(&near_full, true, &mut latched));

        // Drops to 97% -> reveals again
        let below_98 = sample_snap(97, true, false);
        assert!(!should_hide_readout(&below_98, true, &mut latched));
        assert!(!latched);

        // Re-latch then unplug -> immediately reveals
        assert!(should_hide_readout(&full_ac, true, &mut latched));
        let unplugged = sample_snap(100, false, false);
        assert!(!should_hide_readout(&unplugged, true, &mut latched));
    }

    #[test]
    fn history_keeps_max_1440_points_and_finds_nearest() {
        let mut hist = BatteryHistory::default();
        let mut ts = 0u64;
        for i in 0..1600 {
            ts += 30_000;
            let snap = sample_snap(((i % 90) + 10) as u8, false, false);
            hist.push(ts, ts as i64, &snap, Some(-12000));
        }
        assert!(hist.points.len() <= MAX_HISTORY_POINTS);
        assert!(hist.interval_ms > BASE_HISTORY_INTERVAL_MS);
        let mid = hist.points[hist.points.len() / 2];
        assert_eq!(hist.nearest_sample(mid.ts_ms + 1).map(|p| p.ts_ms), Some(mid.ts_ms));
    }

    #[test]
    fn sanitize_hw_rate_filters_unknown_and_spikes() {
        assert_eq!(sanitize_hw_rate(0), None);
        assert_eq!(sanitize_hw_rate(-1), None);
        assert_eq!(sanitize_hw_rate(i32::MAX), None);
        assert_eq!(sanitize_hw_rate(50), None);
        assert_eq!(sanitize_hw_rate(i32::MIN), None);
        assert_eq!(sanitize_hw_rate(300_001), None);
        assert_eq!(sanitize_hw_rate(-300_001), None);
        assert_eq!(sanitize_hw_rate(65_000), Some(65_000));
        assert_eq!(sanitize_hw_rate(-18_400), Some(-18_400));
    }

    #[test]
    fn estimate_ignores_unknown_rate_and_tiny_or_wrong_sign_deltas() {
        let mut tracker = BatteryEnergySamples::default();
        let mut s1 = sample_snap(80, false, false);
        s1.remaining_capacity_mwh = Some(40_000);
        s1.charge_rate_mw = Some(i32::MIN);
        tracker.push(0, &s1);

        let mut s2 = sample_snap(80, false, false);
        s2.remaining_capacity_mwh = Some(39_995); // < 8 mWh jump should not extrapolate
        s2.charge_rate_mw = Some(i32::MIN);
        tracker.push(11_000, &s2);
        assert_eq!(tracker.estimate(&s2).rate_mw, None);

        let mut chg_bad = sample_snap(80, true, true);
        chg_bad.remaining_capacity_mwh = Some(39_900);
        chg_bad.charge_rate_mw = None;
        assert_eq!(tracker.estimate(&chg_bad).rate_mw, None);
    }

    #[test]
    fn conservation_mode_plugged_not_charging_normalizes_to_idle() {
        assert_eq!(
            normalize_status(true, Some(false), Some(true), Some(80), None),
            BatteryStatus::Idle
        );
    }

    #[test]
    fn long_window_step_estimator_holds_rate_across_flat_plateaus_and_detects_trickle() {
        let mut tracker = BatteryEnergySamples::default();
        let mut s = sample_snap(60, true, true);
        s.remaining_capacity_mwh = Some(30_000);
        tracker.push(0, &s);

        // Two steps of +250 mWh every 30s (= +30_000 mW)
        s.remaining_capacity_mwh = Some(30_250);
        tracker.push(30_000, &s);
        s.remaining_capacity_mwh = Some(30_500);
        tracker.push(60_000, &s);
        assert_eq!(tracker.estimate(&s).rate_mw, Some(30_000));

        // Remains flat for 90s: rate stays held instead of dropping to None at 24s
        tracker.push(150_000, &s);
        let held = tracker.estimate(&s);
        assert_eq!(held.rate_mw, Some(30_000));
        assert!(!held.trickle_hold);

        // Unplugging resets sample history and derives rate from OS remaining time
        let mut dis = sample_snap(59, false, false);
        dis.remaining_capacity_mwh = Some(30_000);
        dis.seconds_remaining = Some(7_200);
        tracker.push(152_000, &dis);
        let est_dis = tracker.estimate(&dis);
        assert_eq!(est_dis.rate_mw, Some(-15_000));
        assert_eq!(est_dis.remaining_minutes, Some(120));

        // Near-full AC charging with flat EC rate triggers trickle_hold after 45s
        let mut trickle = sample_snap(90, true, true);
        trickle.remaining_capacity_mwh = Some(82_376);
        tracker.push(200_000, &trickle);
        tracker.push(250_000, &trickle);
        let est_trickle = tracker.estimate(&trickle);
        assert_eq!(est_trickle.rate_mw, None);
        assert!(est_trickle.trickle_hold);
    }

    #[test]
    fn power_estimator_calibrates_ma_to_mw_and_tracks_recent_slope_and_conservation() {
        // 1) 若固件在 Rate 字段上报 mA (~2000 mA @ 16V = 32_000 mW)，3 次真实跳变后应自动换算为 ~32 W
        let mut tracker = BatteryEnergySamples::default();
        let mut s = sample_snap(50, true, true);
        s.voltage_mv = Some(16_000);
        s.granularity_mwh = Some(78);
        s.charge_rate_mw = Some(2_000); // mA mislabeled as mW
        s.remaining_capacity_mwh = Some(40_000);
        tracker.push(0, &s);

        // 每 15 秒增加 133 mWh ≈ 31.9 W
        for step in 1..=3 {
            s.remaining_capacity_mwh = Some(40_000 + step * 133);
            tracker.push(step as u64 * 15_000, &s);
        }
        let est = tracker.estimate(&s);
        let rate = est.rate_mw.expect("校准后应输出换算功率");
        assert!((rate - 32_000).abs() < 1_000, "2000mA @ 16V 应校准为 ~32W，实际 {rate} mW");

        // 2) 当功率从 32W 切换到 64W（每 15s +267mWh）时，滑窗应迅速跟上而不是拖慢
        let mut step_tracker = BatteryEnergySamples::default();
        let mut cs = sample_snap(40, true, true);
        cs.granularity_mwh = Some(78);
        cs.remaining_capacity_mwh = Some(30_000);
        step_tracker.push(0, &cs);
        for k in 1..=3 {
            cs.remaining_capacity_mwh = Some(30_000 + k * 133);
            step_tracker.push(k as u64 * 15_000, &cs);
        }
        for k in 1..=3 {
            cs.remaining_capacity_mwh = Some(30_399 + k * 267);
            step_tracker.push(45_000 + k as u64 * 15_000, &cs);
        }
        let fast_est = step_tracker.estimate(&cs).rate_mw.unwrap();
        assert!(fast_est > 55_000 && fast_est < 68_000, "最近窗口应快速反映升功率至 ~64W，实际 {fast_est}");

        // 3) 荣耀/联想等机型 70%/80%/89% 养护直供时 Rate=0 且电量不变，应在 8s 后判定为电源直供维持
        let mut hold_tracker = BatteryEnergySamples::default();
        let mut hold = sample_snap(89, true, true);
        hold.hw_rate_zero = true;
        hold.remaining_capacity_mwh = Some(82_376);
        hold_tracker.push(0, &hold);
        hold_tracker.push(10_000, &hold);
        let hold_est = hold_tracker.estimate(&hold);
        assert_eq!(hold_est.rate_mw, None);
        assert!(hold_est.trickle_hold, "70~99% 养护模式 Rate=0 保持 10s 应识别为电源直供维持");
    }

    #[test]
    fn emi_metadata_parser_and_channel_selector_avoid_subdomain_double_count() {
        let mut meta = vec![0u8; 68];
        meta[64..66].copy_from_slice(&1u16.to_le_bytes());
        meta[66..68].copy_from_slice(&4u16.to_le_bytes());
        for name in [
            "RAPL_Package0_PKG",
            "RAPL_Package0_DRAM",
            "RAPL_Package0_PP0",
            "RAPL_Package0_PP1",
        ] {
            let mut u16_bytes = Vec::with_capacity(100);
            for ch in name.encode_utf16() {
                u16_bytes.extend_from_slice(&ch.to_le_bytes());
            }
            u16_bytes.resize(100, 0);
            meta.extend_from_slice(&0u32.to_le_bytes());
            meta.extend_from_slice(&100u16.to_le_bytes());
            meta.extend_from_slice(&u16_bytes);
        }
        assert_eq!(meta.len(), 492);
        let channels = parse_emi_metadata_v2(&meta);
        assert_eq!(channels.len(), 4);
        assert_eq!(channels[0].1, "RAPL_Package0_PKG");
        assert_eq!(channels[1].1, "RAPL_Package0_DRAM");
        assert_eq!(select_emi_channels(&channels), vec![0, 1]);

        let mw = emi_delta_to_mw(0, 0, 6_944_444_444, 10_000_000).unwrap();
        assert!((mw - 25_000.0).abs() < 2.0, "1s delta should map to 25W, got {mw}");
    }

    #[test]
    fn supply_mode_distinguishes_ac_direct_and_battery_direct() {
        let mut ac = sample_snap(89, true, false);
        ac.system_power_mw = Some(24_800);
        assert_eq!(ac.supply_mode(), SupplyMode::AcDirect);
        assert_eq!(ac.supply_mode().label_zh(), "电源直供");

        let bat = sample_snap(64, false, false);
        assert_eq!(bat.supply_mode(), SupplyMode::BatteryDirect);
        assert_eq!(bat.supply_mode().label_zh(), "电池直供");

        let mut none = sample_snap(0, false, false);
        none.is_present = false;
        assert_eq!(none.supply_mode(), SupplyMode::Unknown);
    }

    #[test]
    fn cell_type_detection_and_dual_cell_power_calibration() {
        // 1) 电芯类型识别（SMBIOS 设计电压优先，无设计电压时按实时端电压归一化推断）
        assert_eq!(detect_cell_type(Some(3_850), None, false), BatteryCellType::SingleCell);
        assert_eq!(detect_cell_type(Some(7_680), None, false), BatteryCellType::DualCell);
        assert_eq!(detect_cell_type(Some(11_400), None, false), BatteryCellType::TriCell);
        assert_eq!(detect_cell_type(Some(15_640), Some(17_366), true), BatteryCellType::DualCellSeries4S);
        assert_eq!(detect_cell_type(None, Some(17_366), true), BatteryCellType::DualCellSeries4S);
        assert_eq!(detect_cell_type(None, Some(8_700), true), BatteryCellType::DualCell);
        assert_eq!(detect_cell_type(None, None, false), BatteryCellType::Unknown);

        // 2) 不含 PSYS 的 PKG+DRAM EMI 在双电芯下按 ×2 校准，PSYS 或单电芯不翻倍
        assert_eq!(calibrate_emi_system_power_mw(12_800, false, BatteryCellType::DualCellSeries4S, 0), (25_600, true));
        assert_eq!(calibrate_emi_system_power_mw(12_800, true, BatteryCellType::DualCellSeries4S, 0), (12_800, false));
        assert_eq!(calibrate_emi_system_power_mw(6_400, false, BatteryCellType::SingleCell, 0), (6_400, false));
        assert_eq!(calibrate_emi_system_power_mw(12_800, false, BatteryCellType::DualCellSeries4S, 1), (12_800, false));
        assert_eq!(calibrate_emi_system_power_mw(6_400, false, BatteryCellType::SingleCell, 2), (12_800, true));

        // 3) 双电芯 EC 仅回报一半充电/放电功率时，经 ΔmWh/Δt 真实斜率校验后自动锁定 ×2
        let mut dual_tracker = BatteryEnergySamples::default();
        let mut s = sample_snap(50, true, true);
        s.design_voltage_mv = Some(15_640);
        s.cell_type = BatteryCellType::DualCellSeries4S;
        s.granularity_mwh = Some(78);
        s.charge_rate_mw = Some(16_000); // 仅回报单路一半功率，实际斜率为 +32 W
        s.remaining_capacity_mwh = Some(40_000);
        dual_tracker.push(0, &s);
        for step in 1..=3 {
            s.remaining_capacity_mwh = Some(40_000 + step * 133); // +133 mWh / 15s = 31.92 W
            dual_tracker.push(step as u64 * 15_000, &s);
        }
        let est = dual_tracker.estimate_with_mode(&s, 0);
        assert_eq!(est.rate_mw, Some(32_000), "双电芯半功率上报经斜率校准后应输出 ×2 = 32W");

        // 4) 双电芯放电首帧即可按 raw PKG+DRAM 下限（< 1.35×）识别半功率并倍乘
        let inst_tracker = BatteryEnergySamples::default();
        let mut dis = sample_snap(70, false, false);
        dis.cell_type = BatteryCellType::DualCellSeries4S;
        dis.charge_rate_mw = Some(-12_500);
        dis.raw_system_power_mw = Some(11_800);
        assert_eq!(inst_tracker.estimate_with_mode(&dis, 0).rate_mw, Some(-25_000));
        assert_eq!(inst_tracker.estimate_with_mode(&dis, 1).rate_mw, Some(-12_500));
    }

    #[test]
    fn ac_input_power_sums_system_and_charge_when_charging() {
        let mut chg = sample_snap(85, true, true);
        chg.system_power_mw = Some(28_400);
        let est_chg = PowerEstimate {
            rate_mw: Some(61_600),
            remaining_minutes: Some(12),
            trickle_hold: false,
        };
        assert_eq!(ac_input_power_mw(&chg, &est_chg), Some(90_000));

        // 满电/养护停充时总输入等于整机功耗
        let mut hold = sample_snap(89, true, false);
        hold.status = BatteryStatus::Idle;
        hold.system_power_mw = Some(24_800);
        let est_hold = PowerEstimate {
            rate_mw: None,
            remaining_minutes: None,
            trickle_hold: true,
        };
        assert_eq!(ac_input_power_mw(&hold, &est_hold), Some(24_800));

        // 无 EMI 时回退到电池充电功率
        chg.system_power_mw = None;
        assert_eq!(ac_input_power_mw(&chg, &est_chg), Some(61_600));

        // 电池直供（放电）无电源输入
        let mut dis = sample_snap(70, false, false);
        dis.system_power_mw = Some(18_000);
        let est_dis = PowerEstimate {
            rate_mw: Some(-18_000),
            remaining_minutes: Some(180),
            trickle_hold: false,
        };
        assert_eq!(ac_input_power_mw(&dis, &est_dis), None);
    }

    #[test]
    fn battery_history_parses_logs_merges_persisted_and_respects_clear_watermark() {
        let now_dt = chrono::NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(11, 30, 0)
            .unwrap();
        let now_ms = chrono::Local
            .from_local_datetime(&now_dt)
            .earliest()
            .unwrap()
            .timestamp_millis();
        let cutoff = now_ms - 24 * 3_600_000;

        let raw = "\
2026-12-13 10:00:00 status=Discharging cell=DualCellSeries4S pct=Some(90)% final_mw=Some(-18000) eta=Some(100)m
2026-12-13 18:00:00 status=Discharging cell=DualCellSeries4S pct=Some(60)% final_mw=Some(-22000) eta=Some(80)m
2026-12-14 08:30:00 status=Idle cell=DualCellSeries4S supply=电源直供 pct=Some(80)% final_mw=None eta=Nonem
2026-12-14 11:00:00 status=Charging cell=DualCellSeries4S pct=Some(52)% final_mw=Some(54000) eta=Some(40)m
";
        let parsed = parse_battery_log_lines(raw, cutoff, now_ms);
        assert_eq!(parsed.len(), 3, "older than 24h point should be filtered out");
        assert_eq!(parsed[0].percentage, 60);
        assert!(!parsed[0].charging);
        assert_eq!(parsed[0].power_mw, Some(-22000));
        assert!(parsed[1].plugged_in && !parsed[1].charging);
        assert!(parsed[2].charging && parsed[2].plugged_in);
        assert_eq!(parsed[2].power_mw, Some(54000));

        let dir = std::env::temp_dir().join(format!("auralsle-bathist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let diag = dir.join("diagnostics");
        std::fs::create_dir_all(&diag).unwrap();
        std::fs::write(diag.join("battery.log"), raw).unwrap();

        let loaded = BatteryHistory::load_from_disk_and_logs(&dir, now_ms);
        assert_eq!(loaded.points.len(), 3);
        assert_eq!(
            loaded.nearest_sample_unix(parsed[1].unix_ms + 10_000).map(|p| p.percentage),
            Some(80)
        );

        // Save with cleared_at_unix_ms between 08:30 and 11:00 -> only 11:00 remains on reload.
        let wm = (parsed[1].unix_ms + parsed[2].unix_ms) / 2;
        let cleared_hist = BatteryHistory {
            points: Vec::new(),
            interval_ms: BASE_HISTORY_INTERVAL_MS,
            session_start_ms: None,
            cleared_at_unix_ms: wm,
        };
        cleared_hist.save_to_disk(&dir);
        let reloaded = BatteryHistory::load_from_disk_and_logs(&dir, now_ms);
        assert_eq!(reloaded.points.len(), 1);
        assert_eq!(reloaded.points[0].percentage, 52);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
