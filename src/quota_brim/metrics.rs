//! BrimDeck `UsageMetric`、`MetricParser`、`QuotaRing` 与 `UsageLastSeen` 的完整 Rust 实现。

use crate::quota_brim::catalog::BrimSource;
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use ring::digest;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

pub const MAX_METRICS: usize = 100;
pub const MAX_TEXT_LEN: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetricKind {
    Percent,
    Balance,
    Spend,
    Count,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CreditPeriod {
    Busy,
    Normal,
    Idle,
}

impl CreditPeriod {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Busy => "忙时",
            Self::Normal => "平时",
            Self::Idle => "闲时",
        }
    }
}

/// CodeAgent 闲忙时系数定义（中国标准时间 UTC+8）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CreditHours {
    pub rates: HashMap<CreditPeriod, f64>,
    pub weekday_busy: Vec<(f64, f64)>,
    pub weekday_normal: Vec<(f64, f64)>,
    pub weekend_busy: Vec<(f64, f64)>,
    pub weekend_normal: Vec<(f64, f64)>,
}

impl CreditHours {
    pub fn parse(root: &serde_json::Value) -> Option<Self> {
        let mut out = Self::default();
        for (field, period) in [
            ("busy_period", CreditPeriod::Busy),
            ("normal_period", CreditPeriod::Normal),
            ("idle_period", CreditPeriod::Idle),
        ] {
            let part = root.get(field)?;
            if let Some(coeff) = part.get("coefficient").and_then(|v| v.as_str()) {
                if let Ok(rate) = coeff.trim_end_matches(['x', 'X']).parse::<f64>() {
                    out.rates.insert(period, rate);
                }
            }
            for (list_key, weekend) in [("weekday_coeff", false), ("weekend_coeff", true)] {
                if let Some(arr) = part.get(list_key).and_then(|v| v.as_array()) {
                    for r in arr {
                        let Some(from) = r.get("min").and_then(|v| v.as_f64()) else {
                            continue;
                        };
                        let Some(to) = r.get("max").and_then(|v| v.as_f64()) else {
                            continue;
                        };
                        if (0.0..24.0).contains(&from) && to <= 24.0 && from < to {
                            match (period, weekend) {
                                (CreditPeriod::Busy, false) => out.weekday_busy.push((from, to)),
                                (CreditPeriod::Busy, true) => out.weekend_busy.push((from, to)),
                                (CreditPeriod::Normal, false) => out.weekday_normal.push((from, to)),
                                (CreditPeriod::Normal, true) => out.weekend_normal.push((from, to)),
                                (CreditPeriod::Idle, _) => {}
                            }
                        }
                    }
                }
            }
        }
        if out.weekday_busy.is_empty() && out.weekend_busy.is_empty() {
            return None;
        }
        Some(out)
    }

    pub fn period_at_epoch(&self, epoch_secs: i64) -> CreditPeriod {
        // UTC+8
        let cst_secs = epoch_secs + 8 * 3600;
        let days_since_epoch = cst_secs.div_euclid(86_400);
        // 1970-01-01 was Thursday (4) -> (days + 4) % 7; 0=Sun, 6=Sat
        let dow = (days_since_epoch + 4).rem_euclid(7);
        let weekend = dow == 0 || dow == 6;
        let hour = cst_secs.rem_euclid(86_400) as f64 / 3600.0;
        let (busy, normal) = if weekend {
            (&self.weekend_busy, &self.weekend_normal)
        } else {
            (&self.weekday_busy, &self.weekday_normal)
        };
        if busy.iter().any(|&(a, b)| hour >= a && hour < b) {
            CreditPeriod::Busy
        } else if normal.iter().any(|&(a, b)| hour >= a && hour < b) {
            CreditPeriod::Normal
        } else {
            CreditPeriod::Idle
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageMetric {
    pub kind: MetricKind,
    pub label: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub window: Option<u32>,
    #[serde(default)]
    pub percent: Option<f64>,
    #[serde(default)]
    pub amount: Option<f64>,
    #[serde(default)]
    pub total: Option<f64>,
    #[serde(default)]
    pub used: Option<f64>,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub unlimited: bool,
    /// UTC epoch seconds.
    #[serde(default)]
    pub reset_at: Option<i64>,
    /// UTC epoch seconds.
    #[serde(default)]
    pub expires_at: Option<i64>,
    #[serde(default)]
    pub at_least: bool,
    #[serde(default)]
    pub total_is_target: bool,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub reset_text: String,
    #[serde(default)]
    pub period: Option<CreditPeriod>,
    #[serde(skip)]
    pub hours: Option<CreditHours>,
}

impl UsageMetric {
    pub fn percent(id: impl Into<String>, label: impl Into<String>, pct: f64) -> Self {
        Self {
            kind: MetricKind::Percent,
            label: label.into(),
            id: id.into(),
            window: None,
            percent: Some(pct.clamp(0.0, 100.0)),
            amount: None,
            total: None,
            used: None,
            currency: String::new(),
            unit: String::new(),
            unlimited: false,
            reset_at: None,
            expires_at: None,
            at_least: false,
            total_is_target: false,
            value: String::new(),
            suffix: String::new(),
            note: String::new(),
            reset_text: String::new(),
            period: None,
            hours: None,
        }
    }

    pub fn balance(
        id: impl Into<String>,
        label: impl Into<String>,
        amount: f64,
        total: Option<f64>,
        currency: impl Into<String>,
    ) -> Self {
        Self {
            kind: MetricKind::Balance,
            label: label.into(),
            id: id.into(),
            window: None,
            percent: None,
            amount: Some(amount),
            total,
            used: None,
            currency: currency.into(),
            unit: String::new(),
            unlimited: false,
            reset_at: None,
            expires_at: None,
            at_least: false,
            total_is_target: false,
            value: String::new(),
            suffix: String::new(),
            note: String::new(),
            reset_text: String::new(),
            period: None,
            hours: None,
        }
    }

    pub fn spend(
        id: impl Into<String>,
        label: impl Into<String>,
        amount: f64,
        total: Option<f64>,
        currency: impl Into<String>,
    ) -> Self {
        Self {
            kind: MetricKind::Spend,
            label: label.into(),
            id: id.into(),
            window: None,
            percent: None,
            amount: Some(amount),
            total,
            used: None,
            currency: currency.into(),
            unit: String::new(),
            unlimited: false,
            reset_at: None,
            expires_at: None,
            at_least: false,
            total_is_target: false,
            value: String::new(),
            suffix: String::new(),
            note: String::new(),
            reset_text: String::new(),
            period: None,
            hours: None,
        }
    }

    pub fn count(
        id: impl Into<String>,
        label: impl Into<String>,
        used: f64,
        total: f64,
        unit: impl Into<String>,
    ) -> Self {
        Self {
            kind: MetricKind::Count,
            label: label.into(),
            id: id.into(),
            window: None,
            percent: None,
            amount: None,
            total: Some(total),
            used: Some(used),
            currency: String::new(),
            unit: unit.into(),
            unlimited: false,
            reset_at: None,
            expires_at: None,
            at_least: false,
            total_is_target: false,
            value: String::new(),
            suffix: String::new(),
            note: String::new(),
            reset_text: String::new(),
            period: None,
            hours: None,
        }
    }

    pub fn is_account_balance(&self) -> bool {
        self.kind == MetricKind::Balance
            && self.label == "账户余额"
            && (self.total.is_none() || self.total_is_target)
    }

    pub fn takes_target(&self) -> bool {
        matches!(self.kind, MetricKind::Balance | MetricKind::Spend)
            && self.amount.is_some()
            && !self.is_account_balance()
    }

    pub fn used_percent(&self) -> Option<f64> {
        match self.kind {
            MetricKind::Percent | MetricKind::Text => self.percent.filter(|p| p.is_finite()),
            MetricKind::Balance => {
                let amount = self.amount?;
                match self.total {
                    Some(t) if t > 0.0 => Some((t - amount) / t * 100.0),
                    Some(t) if t <= 0.0 && amount <= 0.0 => Some(100.0),
                    None if amount <= 0.0 => Some(100.0),
                    _ => None,
                }
            }
            MetricKind::Count => {
                let total = self.total?;
                let used = self.used?;
                if total > 0.0 {
                    Some(used / total * 100.0)
                } else {
                    None
                }
            }
            MetricKind::Spend => {
                let total = self.total?;
                let spent = self.amount?;
                if total > 0.0 {
                    Some(spent / total * 100.0)
                } else {
                    None
                }
            }
        }
    }

    pub fn count_left(&self) -> f64 {
        (self.total.unwrap_or(0.0) - self.used.unwrap_or(0.0)).max(0.0)
    }

    pub fn count_figure(&self, remaining: bool) -> String {
        if self.kind != MetricKind::Count {
            return String::new();
        }
        let Some(total) = self.total else {
            return String::new();
        };
        let shown = if remaining {
            self.count_left()
        } else {
            self.used.unwrap_or(0.0)
        };
        format!("{} / {}", format_number(shown), format_number(total))
    }

    pub fn value_text(&self) -> String {
        if self.kind == MetricKind::Text {
            return self.value.clone();
        }
        if matches!(self.kind, MetricKind::Balance | MetricKind::Spend) {
            let Some(amount) = self.amount else {
                return "—".into();
            };
            let prefix = if self.at_least { "≥" } else { "" };
            let body = if self.currency.is_empty() && !self.unit.is_empty() {
                format_number(amount)
            } else {
                Self::money(amount, &self.currency)
            };
            return format!("{prefix}{body}");
        }
        match self.used_percent() {
            Some(p) => format_pct(p),
            None => "—".into(),
        }
    }

    pub fn value_text_clean(&self) -> String {
        if self.kind == MetricKind::Percent || self.kind == MetricKind::Count {
            if let Some(p) = self.used_percent() {
                return format_pct(p);
            }
            return "—".into();
        }
        self.value_text()
    }

    pub fn value_suffix(&self) -> String {
        match self.kind {
            MetricKind::Text => {
                if self.value.is_empty() {
                    String::new()
                } else {
                    self.suffix.clone()
                }
            }
            MetricKind::Balance => "可用".into(),
            _ => "已用".into(),
        }
    }

    pub fn amount_text(&self, amount: f64) -> String {
        if self.currency.is_empty() && !self.unit.is_empty() {
            format!("{} {}", format_number(amount), self.unit)
        } else {
            Self::money(amount, &self.currency)
        }
    }

    pub fn money(amount: f64, currency: &str) -> String {
        let sign = if amount < 0.0 { "−" } else { "" };
        let abs = amount.abs();
        let sym = match currency {
            "USD" => "$",
            "CNY" => "¥",
            "" => "",
            other => other,
        };
        let space = if sym.is_empty() || matches!(currency, "USD" | "CNY") {
            ""
        } else {
            " "
        };
        format!("{sign}{sym}{space}{abs:.2}")
    }

    pub fn compact_balance(&self) -> String {
        if self.kind == MetricKind::Text {
            return self.value.clone();
        }
        if let Some(amount) = self.amount {
            let sign = if amount < 0.0 { "-" } else { "" };
            let abs = amount.abs();
            let sym = match self.currency.as_str() {
                "USD" => "$",
                "CNY" => "¥",
                _ => "",
            };
            if abs >= 10_000.0 {
                return format!("{sign}{sym}{:.1}万", abs / 10_000.0);
            }
            if abs >= 100.0 {
                return format!("{sign}{sym}{abs:.0}");
            }
            if sym.is_empty() && !self.unit.is_empty() {
                return format!("{sign}{}", format_number(abs));
            }
            let s = format!("{abs:.2}");
            let trimmed = s.trim_end_matches('0').trim_end_matches('.');
            return format!("{sign}{sym}{trimmed}");
        }
        self.value_text_clean()
    }
}

pub fn format_pct(v: f64) -> String {
    let clamped = v.clamp(0.0, 100.0);
    let s = format!("{clamped:.1}");
    if let Some(whole) = s.strip_suffix(".0") {
        format!("{whole}%")
    } else {
        format!("{s}%")
    }
}

pub fn format_number(v: f64) -> String {
    let sign = if v < 0.0 { "−" } else { "" };
    let abs = v.abs();
    if (abs - abs.round()).abs() < 1e-6 {
        return format!("{sign}{}", abs.round() as i64);
    }
    let s = format!("{abs:.2}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    format!("{sign}{trimmed}")
}

pub fn format_reset_countdown(reset_epoch_secs: i64, now_epoch_secs: i64) -> String {
    let diff = reset_epoch_secs - now_epoch_secs;
    if diff <= 0 {
        return "已重置".into();
    }
    let mins = diff / 60;
    if mins < 60 {
        return format!("{} 分钟后重置", mins.max(1));
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if hours < 24 {
        if rem_mins > 0 {
            return format!("{hours} 小时 {rem_mins} 分后重置");
        }
        return format!("{hours} 小时后重置");
    }
    let days = hours / 24;
    let rem_hours = hours % 24;
    if rem_hours > 0 {
        format!("{days} 天 {rem_hours} 小时后重置")
    } else {
        format!("{days} 天后重置")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProviderResult {
    pub metrics: Vec<UsageMetric>,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub details: BTreeMap<String, String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub memory: Option<String>,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderSnapshot {
    pub entry_id: String,
    pub source: BrimSource,
    pub metrics: Vec<UsageMetric>,
    pub plan: String,
    pub scope: String,
    pub details: BTreeMap<String, String>,
    pub warnings: Vec<String>,
    pub source_label: String,
    pub status_label: String,
    pub status: String,
    pub fetched_at: i64,
    pub quota_time: Option<i64>,
    pub last_seen_at: Option<i64>,
    pub is_stale: bool,
    pub live_quota: bool,
    pub antigravity_cli: bool,
    pub local_quota: bool,
}

impl ProviderSnapshot {
    pub fn from_result(
        entry_id: &str,
        source: BrimSource,
        res: ProviderResult,
        now: i64,
        local_quota: bool,
        antigravity_cli: bool,
    ) -> Self {
        let source_label = if res.source.trim().is_empty() {
            source.name().to_owned()
        } else {
            res.source.trim().to_owned()
        };
        let status = if res.warnings.is_empty() {
            "已连接".to_owned()
        } else {
            format!("已连接；{}", res.warnings.join("；"))
        };
        Self {
            entry_id: entry_id.to_owned(),
            source,
            metrics: res.metrics,
            plan: res.plan,
            scope: res.scope,
            details: res.details,
            warnings: res.warnings,
            source_label,
            status_label: "已连接".to_owned(),
            status,
            fetched_at: now,
            quota_time: Some(now),
            last_seen_at: None,
            is_stale: false,
            live_quota: true,
            antigravity_cli,
            local_quota,
        }
    }

    pub fn waiting(entry_id: &str, source: BrimSource) -> Self {
        Self {
            entry_id: entry_id.to_owned(),
            source,
            metrics: Vec::new(),
            plan: String::new(),
            scope: String::new(),
            details: BTreeMap::new(),
            warnings: Vec::new(),
            source_label: source.name().to_owned(),
            status_label: "等待更新".to_owned(),
            status: "等待更新".to_owned(),
            fetched_at: 0,
            quota_time: None,
            last_seen_at: None,
            is_stale: false,
            live_quota: false,
            antigravity_cli: false,
            local_quota: false,
        }
    }
}

pub fn parse_datetime_secs(val: &serde_json::Value) -> Option<i64> {
    if let Some(n) = val.as_f64() {
        if !n.is_finite() || n <= 0.0 {
            return None;
        }
        // Heuristic matching BrimDeck: > 100_000_000_000 is ms, else seconds.
        let secs = if n > 100_000_000_000.0 {
            n / 1000.0
        } else {
            n
        };
        return Some(secs as i64);
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(num) = trimmed.parse::<f64>() {
            if num.is_finite() && num > 0.0 {
                let secs = if num > 100_000_000_000.0 {
                    num / 1000.0
                } else {
                    num
                };
                return Some(secs as i64);
            }
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp());
        }
        for fmt in ["%Y-%m-%d %H:%M:%S", "%Y/%m/%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
            if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, fmt) {
                return Some(naive.and_utc().timestamp());
            }
        }
    }
    None
}

pub struct MetricParser;

impl MetricParser {
    pub fn parse(root: &serde_json::Value) -> Result<ProviderResult, String> {
        if let Some(arr) = root.as_array() {
            return Self::parse_custom_array(arr);
        }
        let Some(obj) = root.as_object() else {
            return Err("fetchUsage 必须返回数组或包含 metrics 的对象。".into());
        };
        let Some(items) = obj.get("metrics").and_then(|v| v.as_array()) else {
            return Err("fetchUsage 必须返回数组，每一项是一条配额。".into());
        };
        let mut metrics = Vec::new();
        let mut warnings = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if index >= MAX_METRICS {
                warnings.push("最多显示 100 项指标。".into());
                break;
            }
            match Self::parse_typed_metric(item, index) {
                Ok(m) => metrics.push(m),
                Err(e) => warnings.push(format!("metrics[{index}].{e}")),
            }
        }
        if metrics.is_empty() {
            return Err(warnings
                .into_iter()
                .next()
                .unwrap_or_else(|| "metrics 为空，未返回可显示的额度。".into()));
        }
        let mut details = BTreeMap::new();
        if let Some(det) = obj.get("details").and_then(|v| v.as_object()) {
            for (k, v) in det.iter().take(30) {
                let vs = match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                details.insert(clip(k, MAX_TEXT_LEN), clip(&vs, MAX_TEXT_LEN));
            }
        }
        if let Some(ws) = obj.get("warnings").and_then(|v| v.as_array()) {
            for w in ws.iter().filter_map(|v| v.as_str()).take(10) {
                warnings.push(clip(w, MAX_TEXT_LEN));
            }
        }
        let plan = obj
            .get("plan")
            .and_then(|v| v.as_str())
            .map(|s| clip(s, MAX_TEXT_LEN))
            .unwrap_or_default();
        let scope = obj
            .get("scope")
            .and_then(|v| v.as_str())
            .map(|s| clip(s, MAX_TEXT_LEN))
            .unwrap_or_default();
        let memory = obj.get("memory").and_then(|v| {
            if v.is_object() {
                let raw = v.to_string();
                if raw.len() > 16_000 {
                    warnings.push("memory 超过 16 KB，未保留。".into());
                    None
                } else {
                    Some(raw)
                }
            } else {
                None
            }
        });
        Ok(ProviderResult {
            metrics,
            plan,
            scope,
            details,
            warnings,
            memory,
            source: String::new(),
        })
    }

    fn parse_custom_array(items: &[serde_json::Value]) -> Result<ProviderResult, String> {
        if items.is_empty() {
            return Err("返回的数组为空，至少需要一项。".into());
        }
        let mut metrics = Vec::new();
        let mut warnings = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if index >= MAX_METRICS {
                warnings.push("最多显示 100 项。".into());
                break;
            }
            match Self::parse_text_item(item, index) {
                Ok(m) => metrics.push(m),
                Err(e) => warnings.push(format!("第 {} 项：{e}", index + 1)),
            }
        }
        if metrics.is_empty() {
            return Err(warnings.into_iter().next().unwrap_or_else(|| "无有效指标。".into()));
        }
        Ok(ProviderResult {
            metrics,
            plan: String::new(),
            scope: String::new(),
            details: BTreeMap::new(),
            warnings,
            memory: None,
            source: String::new(),
        })
    }

    fn parse_text_item(item: &serde_json::Value, index: usize) -> Result<UsageMetric, String> {
        let Some(obj) = item.as_object() else {
            return Err("必须是对象。".into());
        };
        let opt_str = |key: &str| -> Result<String, String> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => Ok(String::new()),
                Some(serde_json::Value::String(s)) => Ok(clip(s.trim(), MAX_TEXT_LEN)),
                Some(_) => Err(format!("{key} 必须是字符串。")),
            }
        };
        let title = if obj.contains_key("title") {
            let t = opt_str("title")?;
            if t.is_empty() {
                return Err("title 为必填项，不能为空。".into());
            }
            t
        } else {
            let l = opt_str("label")?;
            if l.is_empty() {
                return Err("title 为必填项。".into());
            }
            l
        };
        let mut percent = None;
        if let Some(p_val) = obj
            .get("percent")
            .or_else(|| obj.get("usedPercent"))
            .filter(|v| !v.is_null())
        {
            let Some(v) = p_val.as_f64() else {
                return Err("percent 必须是数字。".into());
            };
            if !v.is_finite() || !(0.0..=100.0).contains(&v) {
                return Err("percent 必须在 0 到 100 之间。".into());
            }
            percent = Some(v);
        } else if let Some(rp_val) = obj.get("remainingPercent").filter(|v| !v.is_null()) {
            if let Some(rp) = rp_val.as_f64().filter(|v| v.is_finite() && (0.0..=100.0).contains(v)) {
                percent = Some(100.0 - rp);
            }
        }
        let reset_val = obj.get("resetAt").or_else(|| obj.get("resetsAt"));
        let reset_text = match reset_val {
            None | Some(serde_json::Value::Null) => String::new(),
            Some(serde_json::Value::String(s)) => clip(s.trim(), MAX_TEXT_LEN),
            Some(v) => parse_datetime_secs(v)
                .map(|secs| format_reset_countdown(secs, now_epoch_secs()))
                .unwrap_or_default(),
        };
        let value = opt_str("value")?;
        let suffix = opt_str("suffix")?;
        let note = opt_str("note").or_else(|_| opt_str("detail"))?;
        Ok(UsageMetric {
            kind: MetricKind::Text,
            label: title,
            id: index.to_string(),
            window: None,
            percent,
            amount: None,
            total: None,
            used: None,
            currency: String::new(),
            unit: String::new(),
            unlimited: false,
            reset_at: reset_val.and_then(parse_datetime_secs),
            expires_at: None,
            at_least: false,
            total_is_target: false,
            value,
            suffix,
            note,
            reset_text,
            period: None,
            hours: None,
        })
    }

    fn parse_typed_metric(item: &serde_json::Value, index: usize) -> Result<UsageMetric, String> {
        let Some(obj) = item.as_object() else {
            return Err("必须是对象。".into());
        };
        let kind_str = obj
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let kind = match kind_str {
            "percent" => MetricKind::Percent,
            "balance" => MetricKind::Balance,
            "spend" => MetricKind::Spend,
            "count" => MetricKind::Count,
            _ => return Err("kind 必须是 percent、balance、spend 或 count。".into()),
        };
        let label = obj
            .get("label")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or_default();
        if label.is_empty() {
            return Err("label 缺失。".into());
        }
        let num = |key: &str, required: bool| -> Result<Option<f64>, String> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => {
                    if required {
                        Err(format!("{key} 缺失。"))
                    } else {
                        Ok(None)
                    }
                }
                Some(v) => {
                    let Some(n) = v.as_f64() else {
                        return Err(format!("{key} 不是有效数字。"));
                    };
                    if !n.is_finite() || n.abs() > 1e18 {
                        return Err(format!("{key} 超出范围。"));
                    }
                    Ok(Some(n))
                }
            }
        };
        let flag = |key: &str| -> Result<bool, String> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => Ok(false),
                Some(serde_json::Value::Bool(b)) => Ok(*b),
                Some(_) => Err(format!("{key} 必须是布尔值。")),
            }
        };
        let date = |key: &str| -> Result<Option<i64>, String> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(v) => match parse_datetime_secs(v) {
                    Some(ts) => Ok(Some(ts)),
                    None => Err(format!("{key} 必须是 ISO 时间或毫秒时间戳。")),
                },
            }
        };

        let percent = num("percent", kind == MetricKind::Percent)?;
        let amount = num("amount", matches!(kind, MetricKind::Balance | MetricKind::Spend))?;
        let total = num("total", kind == MetricKind::Count)?;
        let used = num("used", kind == MetricKind::Count)?;
        let window_f = num("window", false)?;
        let window = match window_f {
            Some(w) => {
                if w <= 0.0 || w > 5_256_000.0 || (w - w.trunc()).abs() > 1e-6 {
                    return Err("window 必须是正整数分钟。".into());
                }
                Some(w as u32)
            }
            None => None,
        };
        if percent.is_some_and(|p| p < 0.0)
            || total.is_some_and(|t| t < 0.0)
            || used.is_some_and(|u| u < 0.0)
            || (kind == MetricKind::Spend && amount.is_some_and(|a| a < 0.0))
        {
            return Err("额度或已用量不能为负数。".into());
        }
        if kind == MetricKind::Count && total.is_some_and(|t| t <= 0.0) {
            return Err("total 必须大于 0。".into());
        }
        let id = obj
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| clip(s, MAX_TEXT_LEN))
            .unwrap_or_else(|| index.to_string());
        Ok(UsageMetric {
            kind,
            label: clip(label, MAX_TEXT_LEN),
            id,
            window,
            percent,
            amount,
            total,
            used,
            currency: obj
                .get("currency")
                .and_then(|v| v.as_str())
                .map(|s| clip(s, MAX_TEXT_LEN))
                .unwrap_or_default(),
            unit: obj
                .get("unit")
                .and_then(|v| v.as_str())
                .map(|s| clip(s, MAX_TEXT_LEN))
                .unwrap_or_default(),
            unlimited: flag("unlimited")?,
            at_least: flag("atLeast")?,
            total_is_target: flag("totalIsTarget")?,
            reset_at: date("resetAt")?,
            expires_at: date("expiresAt")?,
            value: String::new(),
            suffix: String::new(),
            note: String::new(),
            reset_text: String::new(),
            period: None,
            hours: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum QuotaRingStyle {
    #[default]
    Nested,
    Single,
}

#[derive(Clone, Debug)]
pub struct RingArc {
    /// `None` => missing slot bare track; `Some(v)` in `0.0..=1.0` => fill share.
    pub fraction: Option<f32>,
    pub skipped: bool,
    pub color: Color32,
    pub label: String,
    pub short_text: String,
    pub resets_text: String,
}

#[derive(Clone, Debug)]
pub struct ComputedRing {
    /// Outer-to-inner shares (up to 3): `Some(f64::NAN)` = omit slot, `None` = bare track, `Some(0..=100)` = fill.
    pub shares: Vec<Option<f64>>,
    pub arcs: Vec<RingArc>,
    pub balance_text: Option<String>,
    pub detail: String,
    pub tooltip_lines: Vec<String>,
}

pub struct QuotaRing;

impl QuotaRing {
    pub const MAXIMUM_RINGS: usize = 3;
    pub const NESTED_DIAMETER: f32 = 20.0;
    pub const SINGLE_DIAMETER: f32 = 12.0;

    pub fn color_for_used_pct(used_pct: f64, brand: Color32) -> Color32 {
        if used_pct >= 90.0 {
            Color32::from_rgb(239, 68, 68)
        } else if used_pct >= 70.0 {
            Color32::from_rgb(245, 158, 11)
        } else {
            brand
        }
    }

    pub fn used(
        metric: &UsageMetric,
        quota_targets: &BTreeMap<String, f64>,
        balance_target: Option<f64>,
    ) -> Option<f64> {
        if metric.is_account_balance() {
            if let (Some(amount), Some(target)) = (metric.amount, balance_target) {
                if target > 0.0 {
                    return Some(((target - amount) / target * 100.0).clamp(0.0, 100.0));
                }
            }
        }
        if metric.takes_target() {
            if let (Some(amount), Some(&target)) = (metric.amount, quota_targets.get(&metric.id)) {
                if target > 0.0 {
                    let raw = if metric.kind == MetricKind::Balance {
                        (target - amount) / target * 100.0
                    } else {
                        amount / target * 100.0
                    };
                    return Some(raw.clamp(0.0, 100.0));
                }
            }
        }
        metric
            .used_percent()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 100.0))
    }

    /// BrimDeck `Choices` 排序：账户余额最前 -> `'·'` 前分组遇到顺序 -> 窗口时长升序 -> 原序号。
    pub fn ordered_choices<'a>(metrics: &'a [UsageMetric]) -> Vec<&'a UsageMetric> {
        let mut seen = HashSet::new();
        let mut group_order: HashMap<String, usize> = HashMap::new();
        let mut items: Vec<(&UsageMetric, u8, usize, u32, usize)> = Vec::new();
        for metric in metrics {
            if metric.id.is_empty() || !seen.insert(metric.id.clone()) {
                continue;
            }
            let eligible = metric.used_percent().is_some_and(|p| p.is_finite())
                || (matches!(metric.kind, MetricKind::Balance | MetricKind::Spend)
                    && metric.amount.is_some());
            if !eligible {
                continue;
            }
            let group = match metric.label.split_once('·') {
                Some((prefix, _)) => prefix.trim().to_owned(),
                None => String::new(),
            };
            let next_rank = group_order.len();
            let g_rank = *group_order.entry(group).or_insert(next_rank);
            let b_rank = if metric.is_account_balance() { 0 } else { 1 };
            let w_rank = metric.window.filter(|&w| w > 0).unwrap_or(u32::MAX);
            items.push((metric, b_rank, g_rank, w_rank, items.len()));
        }
        items.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then(a.2.cmp(&b.2))
                .then(a.3.cmp(&b.3))
                .then(a.4.cmp(&b.4))
        });
        items.into_iter().map(|t| t.0).collect()
    }

    pub fn normalize_slots(raw: &[String]) -> Vec<String> {
        let mut slots = Vec::new();
        let mut seen = HashSet::new();
        for q in raw.iter().take(Self::MAXIMUM_RINGS) {
            let id = q.trim().to_owned();
            if id.len() > 500 || id.is_empty() || !seen.insert(id.clone()) {
                slots.push(String::new());
            } else {
                slots.push(id);
            }
        }
        while slots.last().is_some_and(|s| s.is_empty()) {
            slots.pop();
        }
        slots
    }

    pub fn compute(
        snapshot: &ProviderSnapshot,
        style: QuotaRingStyle,
        ring_quotas: &[String],
        single_ring_quota: &str,
        quota_targets: &BTreeMap<String, f64>,
        balance_target: Option<f64>,
        show_remaining: bool,
        brand: Color32,
        now_secs: i64,
    ) -> ComputedRing {
        let metrics = &snapshot.metrics;
        let choices = Self::ordered_choices(metrics);
        let compute_used = |m: &UsageMetric| Self::used(m, quota_targets, balance_target);
        let compute_shown = |m: &UsageMetric| {
            compute_used(m).map(|u| if show_remaining { 100.0 - u } else { u })
        };
        let share_text = |shown: f64| {
            if show_remaining {
                format!("剩余 {}", format_pct(shown))
            } else {
                format!("已用 {}", format_pct(shown))
            }
        };
        let metric_text = |m: &UsageMetric| {
            let vt = m.value_text_clean();
            if !vt.is_empty() && vt != "—" {
                format!("{} {}", vt, m.value_suffix()).trim().to_owned()
            } else {
                m.label.clone()
            }
        };

        let mut listed: Vec<(&UsageMetric, Option<f64>)> = Vec::new();
        for m in metrics {
            let shown = compute_shown(m);
            if shown.is_some()
                || (matches!(m.kind, MetricKind::Balance | MetricKind::Spend) && m.amount.is_some())
            {
                listed.push((m, shown));
            }
        }

        let detail = if metrics.is_empty() {
            snapshot.status_label.clone()
        } else if listed.is_empty() {
            metrics
                .iter()
                .map(metric_text)
                .collect::<Vec<_>>()
                .join("；")
        } else if listed.len() == 1 && listed[0].1.is_some() {
            share_text(listed[0].1.unwrap())
        } else {
            listed
                .iter()
                .map(|(m, shown)| match shown {
                    Some(s) => format!("{} {}", m.label, share_text(*s)),
                    None => metric_text(m),
                })
                .collect::<Vec<_>>()
                .join("；")
        };

        let mut tooltip_lines = Vec::new();
        if !snapshot.plan.is_empty() {
            tooltip_lines.push(format!("{} · {}", snapshot.source_label, snapshot.plan));
        } else {
            tooltip_lines.push(snapshot.source_label.clone());
        }
        for (m, shown) in &listed {
            let figure = match shown {
                Some(s) => share_text(*s),
                None => metric_text(m),
            };
            let reset = m
                .reset_at
                .map(|ts| format!(" ({})", format_reset_countdown(ts, now_secs)))
                .unwrap_or_else(|| {
                    if m.reset_text.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", m.reset_text)
                    }
                });
            tooltip_lines.push(format!("{}: {figure}{reset}", m.label));
        }
        if listed.is_empty() && !snapshot.status.is_empty() {
            tooltip_lines.push(snapshot.status.clone());
        }

        let balance_text = Self::pick_compact_balance(metrics, &choices);

        let build_arc = |m: Option<&UsageMetric>, share: Option<f64>| -> RingArc {
            match m {
                None => RingArc {
                    fraction: share.filter(|v| v.is_finite()).map(|v| (v / 100.0) as f32),
                    skipped: share.is_some_and(|v| v.is_nan()),
                    color: brand,
                    label: String::new(),
                    short_text: String::new(),
                    resets_text: String::new(),
                },
                Some(metric) => {
                    let used = compute_used(metric).unwrap_or(0.0);
                    RingArc {
                        fraction: share.filter(|v| v.is_finite()).map(|v| (v / 100.0) as f32),
                        skipped: false,
                        color: Self::color_for_used_pct(used, brand),
                        label: metric.label.clone(),
                        short_text: share.map(format_pct).unwrap_or_else(|| metric.value_text_clean()),
                        resets_text: metric
                            .reset_at
                            .map(|ts| format_reset_countdown(ts, now_secs))
                            .unwrap_or_else(|| metric.reset_text.clone()),
                    }
                }
            }
        };

        let find_choice = |id: &str| choices.iter().copied().find(|m| m.id == id);

        if style == QuotaRingStyle::Single {
            let chosen = if !single_ring_quota.is_empty() {
                find_choice(single_ring_quota)
            } else {
                None
            };
            let target = chosen
                .or_else(|| choices.iter().copied().find(|m| m.is_account_balance()))
                .or_else(|| {
                    choices
                        .iter()
                        .copied()
                        .filter_map(|m| compute_used(m).map(|u| (m, u)))
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(m, _)| m)
                });
            let (shares, arcs) = match target {
                Some(m) => match compute_shown(m) {
                    Some(s) => (vec![Some(s)], vec![build_arc(Some(m), Some(s))]),
                    None => {
                        let fallback = if metrics.is_empty() { 0.0 } else { 100.0 };
                        (vec![Some(fallback)], vec![build_arc(Some(m), Some(fallback))])
                    }
                },
                None => {
                    let fallback = if metrics.is_empty() { 0.0 } else { 100.0 };
                    (vec![Some(fallback)], vec![build_arc(None, Some(fallback))])
                }
            };
            return ComputedRing {
                shares,
                arcs,
                balance_text,
                detail,
                tooltip_lines,
            };
        }

        // Nested mode (up to 3 rings)
        let has_picked_match = !ring_quotas.is_empty()
            && ring_quotas.iter().any(|id| !id.is_empty() && find_choice(id).is_some());
        if has_picked_match {
            let mut shares = Vec::with_capacity(Self::MAXIMUM_RINGS);
            let mut arcs = Vec::with_capacity(Self::MAXIMUM_RINGS);
            for id in ring_quotas.iter().take(Self::MAXIMUM_RINGS) {
                if id.is_empty() {
                    shares.push(Some(f64::NAN));
                    arcs.push(RingArc {
                        fraction: None,
                        skipped: true,
                        color: Color32::TRANSPARENT,
                        label: String::new(),
                        short_text: String::new(),
                        resets_text: String::new(),
                    });
                } else if let Some(m) = find_choice(id) {
                    let s = compute_shown(m);
                    shares.push(s);
                    arcs.push(build_arc(Some(m), s));
                } else {
                    shares.push(None);
                    arcs.push(build_arc(None, None));
                }
            }
            return ComputedRing {
                shares,
                arcs,
                balance_text,
                detail,
                tooltip_lines,
            };
        }

        let mut shares = Vec::with_capacity(Self::MAXIMUM_RINGS);
        let mut arcs = Vec::with_capacity(Self::MAXIMUM_RINGS);
        let mut any_valid = false;
        for m in choices.into_iter().take(Self::MAXIMUM_RINGS) {
            let s = compute_shown(m);
            if s.is_some_and(|v| v.is_finite()) {
                any_valid = true;
            }
            shares.push(s);
            arcs.push(build_arc(Some(m), s));
        }
        if !any_valid {
            let fallback = if metrics.is_empty() { 0.0 } else { 100.0 };
            shares = vec![Some(fallback)];
            arcs = vec![build_arc(metrics.first(), Some(fallback))];
        }
        ComputedRing {
            shares,
            arcs,
            balance_text,
            detail,
            tooltip_lines,
        }
    }

    fn pick_compact_balance(
        metrics: &[UsageMetric],
        choices: &[&UsageMetric],
    ) -> Option<String> {
        let has_percent_or_count = metrics
            .iter()
            .any(|m| matches!(m.kind, MetricKind::Percent | MetricKind::Count));
        if has_percent_or_count {
            return None;
        }
        if let Some(m) = choices.iter().copied().find(|m| m.is_account_balance()) {
            return Some(m.compact_balance());
        }
        metrics
            .iter()
            .find(|m| matches!(m.kind, MetricKind::Balance | MetricKind::Spend) && m.amount.is_some())
            .map(UsageMetric::compact_balance)
    }
}

/// 启动秒回填缓存：记住非 Custom 来源最近 24 小时内的配额快照。
pub struct UsageLastSeen;

impl UsageLastSeen {
    pub const FILE_NAME: &'static str = "quota-last-seen.json";
    pub const VERSION: u32 = 1;
    pub const MAX_FILE_BYTES: usize = 512 * 1024;
    pub const MAX_AGE_SECS: i64 = 24 * 3600;
    pub const REWRITE_AFTER_SECS: i64 = 600;

    pub fn load_from_path(
        path: &Path,
        now_secs: i64,
        active_entries: &HashSet<String>,
    ) -> HashMap<String, ProviderSnapshot> {
        let mut out = HashMap::new();
        let Ok(meta) = std::fs::metadata(path) else {
            return out;
        };
        if meta.len() > Self::MAX_FILE_BYTES as u64 {
            return out;
        }
        let Ok(raw) = std::fs::read(path) else {
            return out;
        };
        let Ok(file) = serde_json::from_slice::<StoredLastSeenFile>(&raw) else {
            return out;
        };
        if file.version != Self::VERSION {
            return out;
        }
        for item in file.entries {
            if item.source == BrimSource::Custom || !active_entries.contains(&item.entry_id) {
                continue;
            }
            if item.read_at > now_secs + 300 || now_secs - item.read_at > Self::MAX_AGE_SECS {
                continue;
            }
            let metrics: Vec<UsageMetric> = item
                .metrics
                .into_iter()
                .filter(|m| m.kind != MetricKind::Text && !m.label.trim().is_empty())
                .filter(|m| m.reset_at.is_none_or(|r| r > now_secs))
                .take(MAX_METRICS)
                .collect();
            if metrics.is_empty() {
                continue;
            }
            out.insert(
                item.entry_id.clone(),
                ProviderSnapshot {
                    entry_id: item.entry_id,
                    source: item.source,
                    metrics,
                    plan: item.plan,
                    scope: String::new(),
                    details: BTreeMap::new(),
                    warnings: Vec::new(),
                    source_label: if item.antigravity_cli {
                        "Antigravity CLI".into()
                    } else {
                        item.source.name().into()
                    },
                    status_label: "上次读数".into(),
                    status: "显示上次启动前缓存的配额，新数据到达后自动替换。".into(),
                    fetched_at: item.read_at,
                    quota_time: Some(item.read_at),
                    last_seen_at: Some(item.read_at),
                    is_stale: true,
                    live_quota: false,
                    antigravity_cli: item.antigravity_cli,
                    local_quota: item.local_quota,
                },
            );
        }
        out
    }

    pub fn save_to_path(
        path: &Path,
        snapshots: &HashMap<String, ProviderSnapshot>,
        now_secs: i64,
    ) -> Result<(), String> {
        let mut items: Vec<StoredLastSeenEntry> = snapshots
            .values()
            .filter(|s| {
                s.source != BrimSource::Custom
                    && s.live_quota
                    && !s.metrics.is_empty()
                    && (now_secs - s.fetched_at) <= Self::MAX_AGE_SECS
            })
            .map(|s| StoredLastSeenEntry {
                entry_id: s.entry_id.clone(),
                source: s.source,
                read_at: s.quota_time.unwrap_or(s.fetched_at),
                plan: clip(&s.plan, 200),
                antigravity_cli: s.antigravity_cli,
                local_quota: s.local_quota,
                metrics: s
                    .metrics
                    .iter()
                    .filter(|m| m.kind != MetricKind::Text && !m.label.is_empty())
                    .take(MAX_METRICS)
                    .cloned()
                    .collect(),
            })
            .collect();
        items.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));
        if items.is_empty() {
            let _ = std::fs::remove_file(path);
            return Ok(());
        }
        let file = StoredLastSeenFile {
            version: Self::VERSION,
            entries: items,
        };
        let raw = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
        if raw.len() > Self::MAX_FILE_BYTES {
            return Ok(());
        }
        crate::model::atomic_write(path, &raw).map_err(|e| e.to_string())
    }

    pub fn hash_entries(snapshots: &HashMap<String, ProviderSnapshot>) -> [u8; 32] {
        let keys: BTreeSet<&String> = snapshots.keys().collect();
        let mut hasher = digest::Context::new(&digest::SHA256);
        for k in keys {
            if let Some(s) = snapshots.get(k) {
                hasher.update(k.as_bytes());
                for m in &s.metrics {
                    hasher.update(m.id.as_bytes());
                    if let Some(p) = m.used_percent() {
                        hasher.update(&p.to_bits().to_le_bytes());
                    }
                    if let Some(a) = m.amount {
                        hasher.update(&a.to_bits().to_le_bytes());
                    }
                }
            }
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(hasher.finish().as_ref());
        out
    }
}

#[derive(Serialize, Deserialize)]
struct StoredLastSeenFile {
    version: u32,
    entries: Vec<StoredLastSeenEntry>,
}

#[derive(Serialize, Deserialize)]
struct StoredLastSeenEntry {
    entry_id: String,
    source: BrimSource,
    read_at: i64,
    plan: String,
    antigravity_cli: bool,
    local_quota: bool,
    metrics: Vec<UsageMetric>,
}

pub fn clip(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        s.chars().take(max_chars).collect()
    }
}

pub fn now_epoch_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn metric_parser_handles_typed_and_custom_arrays() {
        let typed = json!({
            "plan": "Max",
            "scope": "plan",
            "metrics": [
                { "id": "5h", "kind": "percent", "label": "5 小时", "window": 300, "percent": 25.5, "resetAt": "2099-01-01T00:00:00Z" },
                { "id": "tools", "kind": "count", "label": "工具调用", "used": 10, "total": 100, "unit": "次" }
            ],
            "warnings": ["hint1"]
        });
        let parsed = MetricParser::parse(&typed).unwrap();
        assert_eq!(parsed.plan, "Max");
        assert_eq!(parsed.metrics.len(), 2);
        assert_eq!(parsed.metrics[1].count_left(), 90.0);

        let custom = json!([
            { "title": "5 小时", "percent": 40, "value": "$12.00", "suffix": "已用", "note": "无上限", "resetAt": "2小时后" }
        ]);
        let parsed_custom = MetricParser::parse(&custom).unwrap();
        assert_eq!(parsed_custom.metrics.len(), 1);
        assert_eq!(parsed_custom.metrics[0].kind, MetricKind::Text);
        assert_eq!(parsed_custom.metrics[0].value, "$12.00");
        assert_eq!(parsed_custom.metrics[0].reset_text, "2小时后");

        assert!(MetricParser::parse(&json!([])).is_err());
        assert!(MetricParser::parse(&json!([{ "title": "x", "percent": 150 }])).is_err());
    }

    #[test]
    fn quota_ring_computes_nested_three_and_single_and_remaining() {
        let mut m_account = UsageMetric::balance("account", "账户余额", 20.0, None, "USD");
        let mut m_5h = UsageMetric::percent("5h", "5 小时", 30.0);
        m_5h.window = Some(300);
        let mut m_week = UsageMetric::percent("7d", "每周", 65.0);
        m_week.window = Some(10080);
        let mut m_month = UsageMetric::percent("30d", "每月", 10.0);
        m_month.window = Some(43200);

        let snap = ProviderSnapshot::from_result(
            "test-1",
            BrimSource::Sub2Api,
            ProviderResult {
                metrics: vec![m_month, m_account, m_week, m_5h],
                plan: "Pro".into(),
                ..Default::default()
            },
            1_700_000_000,
            false,
            false,
        );

        let targets = BTreeMap::new();
        // Default nested order puts account balance (against balance_target=100 -> 80% used), then 5h (30%), then 7d (65%)
        let nested = QuotaRing::compute(
            &snap,
            QuotaRingStyle::Nested,
            &[],
            "",
            &targets,
            Some(100.0),
            false,
            Color32::WHITE,
            1_700_000_000,
        );
        assert_eq!(nested.shares.len(), 3);
        assert_eq!(nested.shares[0], Some(80.0));
        assert_eq!(nested.shares[1], Some(30.0));
        assert_eq!(nested.shares[2], Some(65.0));

        // Remaining flips percentages
        let rem = QuotaRing::compute(
            &snap,
            QuotaRingStyle::Nested,
            &[],
            "",
            &targets,
            Some(100.0),
            true,
            Color32::WHITE,
            1_700_000_000,
        );
        assert_eq!(rem.shares[0], Some(20.0));
        assert_eq!(rem.shares[1], Some(70.0));

        // Single ring prioritizes account balance when present
        let single = QuotaRing::compute(
            &snap,
            QuotaRingStyle::Single,
            &[],
            "",
            &targets,
            Some(100.0),
            false,
            Color32::WHITE,
            1_700_000_000,
        );
        assert_eq!(single.shares, vec![Some(80.0)]);
    }

    #[test]
    fn usage_last_seen_round_trips_and_drops_expired_windows() {
        let dir = std::env::temp_dir().join(format!(
            "auraisle-last-seen-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("last-seen.json");
        let now = 2_000_000_000i64;
        let mut live_m = UsageMetric::percent("5h", "5 小时", 45.0);
        live_m.reset_at = Some(now + 3600);
        let mut expired_m = UsageMetric::percent("old", "过期", 90.0);
        expired_m.reset_at = Some(now - 10);

        let snap = ProviderSnapshot::from_result(
            "claude-1",
            BrimSource::Claude,
            ProviderResult {
                metrics: vec![live_m, expired_m],
                plan: "Pro".into(),
                ..Default::default()
            },
            now - 120,
            false,
            false,
        );
        let mut map = HashMap::new();
        map.insert("claude-1".into(), snap);
        UsageLastSeen::save_to_path(&path, &map, now).unwrap();

        let mut active = HashSet::new();
        active.insert("claude-1".into());
        let loaded = UsageLastSeen::load_from_path(&path, now, &active);
        let restored = loaded.get("claude-1").expect("restored snapshot");
        assert!(restored.is_stale);
        assert_eq!(restored.metrics.len(), 1);
        assert_eq!(restored.metrics[0].id, "5h");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
