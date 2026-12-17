//! BrimDeck 模型 Token 单价表、费用估算与配额/用量展示格式化工具。

use chrono::{DateTime, Datelike, FixedOffset, Timelike, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TokenPrices {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_hour: Option<f64>,
}

impl TokenPrices {
    pub const fn per_million(input: f64, output: f64, cache_read: f64, cache_write: f64) -> Self {
        Self {
            input: input / 1_000_000.0,
            output: output / 1_000_000.0,
            cache_read: Some(cache_read / 1_000_000.0),
            cache_write: Some(cache_write / 1_000_000.0),
            cache_write_hour: Some((cache_write * 1.6) / 1_000_000.0),
        }
    }

    pub const fn per_million_flat(input: f64, output: f64, cache_read: f64) -> Self {
        Self {
            input: input / 1_000_000.0,
            output: output / 1_000_000.0,
            cache_read: Some(cache_read / 1_000_000.0),
            cache_write: Some(input / 1_000_000.0),
            cache_write_hour: Some(input / 1_000_000.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PriceTier {
    pub min_prompt_tokens: u64,
    pub prices: TokenPrices,
}

#[derive(Clone, Debug)]
pub struct ModelPrice {
    pub model: String,
    pub prices: TokenPrices,
    pub tiers: Vec<PriceTier>,
    pub off_peak: Option<TokenPrices>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenEntry {
    pub key: String,
    pub time_secs: i64,
    pub model: String,
    pub price_model: Option<String>,
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cache_write_hour: u64,
    pub output: u64,
    pub reported_cost_usd: Option<f64>,
}

impl TokenEntry {
    pub fn total(&self) -> u64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
            .saturating_add(self.cache_write_hour)
            .saturating_add(self.output)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CostSummary {
    pub amount_usd: f64,
    pub reported: usize,
    pub estimated: usize,
    pub unpriced: usize,
}

impl CostSummary {
    pub fn has_value(&self) -> bool {
        self.reported + self.estimated > 0
    }
}

pub struct PricingTable {
    exact: HashMap<String, ModelPrice>,
}

impl Default for PricingTable {
    fn default() -> Self {
        Self::new()
    }
}

impl PricingTable {
    pub fn new() -> Self {
        let mut table = Self {
            exact: HashMap::new(),
        };
        table.insert_builtins();
        table
    }

    pub fn load_with_cache(cfg_dir: &Path) -> Self {
        let mut table = Self::new();
        let cache = cfg_dir.join("model-prices.json");
        if let Ok(raw) = std::fs::read_to_string(&cache) {
            table.merge_openrouter_cache(&raw);
        } else if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
            let brim_cache = roaming.join("BrimDeck").join("model-prices.json");
            if let Ok(raw) = std::fs::read_to_string(brim_cache) {
                table.merge_openrouter_cache(&raw);
            }
        }
        table
    }

    /// 参照 BrimDeck `Pricing.RefreshCatalogAsync`：每 24 小时从 OpenRouter 拉取最新模型单价并缓存到本地。
    pub fn refresh_openrouter_catalog_if_stale(cfg_dir: &Path) -> bool {
        let cache = cfg_dir.join("model-prices.json");
        if let Ok(meta) = std::fs::metadata(&cache) {
            if let Ok(modified) = meta.modified() {
                if let Ok(age) = std::time::SystemTime::now().duration_since(modified) {
                    if age.as_secs() < 86_400 && meta.len() > 2048 {
                        return false;
                    }
                }
            }
        }
        let agent = crate::quota_brim::providers::http_agent_short(12);
        let Ok(resp) = agent
            .get("https://openrouter.ai/api/v1/models")
            .set("User-Agent", concat!("AuraIsle/", env!("CARGO_PKG_VERSION")))
            .call()
        else {
            return false;
        };
        let Ok(body) = resp.into_string() else {
            return false;
        };
        if !body.contains("\"data\"") || body.len() < 1024 {
            return false;
        }
        let _ = std::fs::create_dir_all(cfg_dir);
        let tmp = cfg_dir.join("model-prices.json.tmp");
        if std::fs::write(&tmp, &body).is_ok() {
            if std::fs::rename(&tmp, &cache).is_err() {
                let _ = std::fs::write(&cache, &body);
                let _ = std::fs::remove_file(&tmp);
            }
            return true;
        }
        false
    }

    fn insert_price(&mut self, mut p: ModelPrice) {
        let norm = normalize_model_key(&p.model);
        p.model = norm.clone();
        self.exact.insert(norm.clone(), p.clone());
        if let Some((_, bare)) = norm.split_once('/') {
            self.exact.entry(bare.to_owned()).or_insert(p);
        }
    }

    fn insert_builtins(&mut self) {
        let deepseek_half = |id: &str, inp: f64, out: f64, cr: f64| ModelPrice {
            model: id.to_owned(),
            prices: TokenPrices::per_million_flat(inp, out, cr),
            tiers: Vec::new(),
            off_peak: Some(TokenPrices::per_million_flat(inp * 0.5, out * 0.5, cr * 0.5)),
        };
        for p in [
            deepseek_half("deepseek/deepseek-flash", 0.30, 1.20, 0.006),
            deepseek_half("deepseek/deepseek-v4.1-flash", 0.30, 1.20, 0.006),
            deepseek_half("deepseek/deepseek-v4-flash", 0.30, 1.20, 0.006),
            deepseek_half("deepseek/deepseek-v4-pro", 1.32, 3.96, 0.044),
            deepseek_half("deepseek/deepseek-chat", 0.27, 1.10, 0.07),
            deepseek_half("deepseek/deepseek-reasoner", 0.55, 2.19, 0.14),
            deepseek_half("deepseek/deepseek-r1", 0.55, 2.19, 0.14),
            deepseek_half("deepseek/deepseek-v3", 0.27, 1.10, 0.07),
            deepseek_half("deepseek/deepseek-v3.2", 0.28, 0.42, 0.028),
        ] {
            self.insert_price(p);
        }

        // ByteDance Seed
        self.insert_price(ModelPrice {
            model: "bytedance-seed/seed-2.1-pro".into(),
            prices: TokenPrices::per_million_flat(1.00, 5.00, 0.20),
            tiers: Vec::new(),
            off_peak: None,
        });
        self.insert_price(ModelPrice {
            model: "bytedance-seed/seed-2.0-code".into(),
            prices: TokenPrices::per_million_flat(0.50, 3.00, 0.10),
            tiers: vec![PriceTier {
                min_prompt_tokens: 128_000,
                prices: TokenPrices::per_million_flat(1.00, 6.00, 0.20),
            }],
            off_peak: None,
        });

        let flat = |id: &str, inp: f64, out: f64, cr: f64, cw: f64| ModelPrice {
            model: id.to_owned(),
            prices: TokenPrices::per_million(inp, out, cr, cw),
            tiers: Vec::new(),
            off_peak: None,
        };
        for p in [
            // Anthropic Claude
            flat("anthropic/claude-opus-4-6", 5.00, 25.00, 0.50, 6.25),
            flat("anthropic/claude-opus-4-5", 5.00, 25.00, 0.50, 6.25),
            flat("anthropic/claude-opus-4-1", 15.00, 75.00, 1.50, 18.75),
            flat("anthropic/claude-opus-4", 15.00, 75.00, 1.50, 18.75),
            flat("anthropic/claude-sonnet-4-6", 3.00, 15.00, 0.30, 3.75),
            flat("anthropic/claude-sonnet-4-5", 3.00, 15.00, 0.30, 3.75),
            flat("anthropic/claude-sonnet-4", 3.00, 15.00, 0.30, 3.75),
            flat("anthropic/claude-3-7-sonnet", 3.00, 15.00, 0.30, 3.75),
            flat("anthropic/claude-3-5-sonnet", 3.00, 15.00, 0.30, 3.75),
            flat("anthropic/claude-haiku-4-5", 1.00, 5.00, 0.10, 1.25),
            flat("anthropic/claude-3-5-haiku", 0.80, 4.00, 0.08, 1.00),
            // OpenAI / Codex
            flat("openai/gpt-5.4", 2.50, 15.00, 0.25, 2.50),
            flat("openai/gpt-5.4-mini", 0.75, 4.50, 0.075, 0.75),
            flat("openai/gpt-5.3-codex", 1.75, 14.00, 0.175, 1.75),
            flat("openai/gpt-5.2-codex", 1.75, 14.00, 0.175, 1.75),
            flat("openai/gpt-5.2", 1.75, 14.00, 0.175, 1.75),
            flat("openai/gpt-5.1-codex", 1.25, 10.00, 0.125, 1.25),
            flat("openai/gpt-5.1", 1.25, 10.00, 0.125, 1.25),
            flat("openai/gpt-5-codex", 1.25, 10.00, 0.125, 1.25),
            flat("openai/gpt-5", 1.25, 10.00, 0.125, 1.25),
            flat("openai/gpt-5-mini", 0.25, 2.00, 0.025, 0.25),
            flat("openai/gpt-5-nano", 0.05, 0.40, 0.005, 0.05),
            flat("openai/codex-mini", 1.50, 6.00, 0.375, 1.50),
            flat("openai/o3", 2.00, 8.00, 0.50, 2.00),
            flat("openai/o4-mini", 1.10, 4.40, 0.275, 1.10),
            flat("openai/gpt-4.1", 2.00, 8.00, 0.50, 2.00),
            flat("openai/gpt-4.1-mini", 0.40, 1.60, 0.10, 0.40),
            flat("openai/gpt-4o", 2.50, 10.00, 1.25, 2.50),
            flat("openai/gpt-4o-mini", 0.15, 0.60, 0.075, 0.15),
            flat("openai/gpt-oss-120b", 0.15, 0.60, 0.04, 0.15),
            // Google Gemini
            flat("google/gemini-2.5-pro", 1.25, 10.00, 0.31, 1.25),
            flat("google/gemini-2.5-flash", 0.30, 2.50, 0.075, 0.30),
            flat("google/gemini-2.5-flash-lite", 0.10, 0.40, 0.025, 0.10),
            flat("google/gemini-3-pro", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-3-pro-preview", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-3-flash", 0.50, 3.00, 0.05, 0.50),
            flat("google/gemini-3.1-pro", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-3.1-pro-preview", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-3.5-flash", 0.40, 2.50, 0.04, 0.40),
            flat("google/gemini-3.5-flash-lite", 0.10, 0.40, 0.01, 0.10),
            flat("google/gemini-3-flash-preview", 0.50, 3.00, 0.05, 0.50),
            flat("google/gemini-3.1-flash", 0.40, 2.50, 0.04, 0.40),
            flat("google/gemini-3.1-flash-lite", 0.10, 0.40, 0.01, 0.10),
            flat("google/gemini-3.8-flash", 0.40, 2.50, 0.04, 0.40),
            flat("google/gemini-4-pro", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-4-flash", 0.50, 3.00, 0.05, 0.50),
            flat("google/gemini-4-carbon", 2.00, 12.00, 0.20, 2.00),
            flat("google/gemini-4-hydrogen", 1.25, 10.00, 0.20, 1.25),
            // Moonshot / Kimi
            flat("moonshotai/kimi-k2", 0.60, 2.50, 0.15, 0.60),
            flat("moonshotai/kimi-k2.5", 0.60, 3.00, 0.15, 0.60),
            flat("moonshotai/kimi-k3", 0.85, 3.40, 0.17, 0.85),
            flat("moonshotai/kimi-k3.1-pro", 1.15, 4.60, 0.23, 1.15),
            flat("moonshotai/kimi-k3.1-pro-highspeed", 2.30, 9.20, 0.46, 2.30),
            // Zhipu GLM
            flat("z-ai/glm-4.7", 0.60, 2.20, 0.11, 0.60),
            flat("z-ai/glm-5", 1.00, 3.20, 0.20, 1.00),
            flat("z-ai/glm-5.2", 1.20, 3.80, 0.24, 1.20),
            flat("z-ai/glm-5.3", 1.40, 4.40, 0.28, 1.40),
            // MiniMax / Qwen / xAI
            flat("minimax/minimax-m2", 0.30, 1.20, 0.03, 0.375),
            flat("minimax/minimax-m2.5", 0.30, 1.20, 0.03, 0.375),
            flat("qwen/qwen3-coder", 0.30, 1.20, 0.06, 0.30),
            flat("qwen/qwen3-max", 1.20, 6.00, 0.24, 1.20),
            flat("x-ai/grok-3", 3.00, 15.00, 0.75, 3.00),
            flat("x-ai/grok-4", 3.00, 15.00, 0.75, 3.00),
        ] {
            self.insert_price(p);
        }
    }

    fn merge_openrouter_cache(&mut self, raw: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
            return;
        };
        let arr = v["models"]
            .as_array()
            .or_else(|| v["data"].as_array());
        let Some(items) = arr else {
            return;
        };
        for item in items {
            let model_name = item["Model"]
                .as_str()
                .or_else(|| item["model"].as_str())
                .or_else(|| item["id"].as_str())
                .unwrap_or_default()
                .trim();
            if model_name.is_empty() {
                continue;
            }
            let p_obj = if item["Prices"].is_object() {
                &item["Prices"]
            } else {
                &item["pricing"]
            };
            let parse_num = |v: &serde_json::Value| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                    .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 1.0)
            };
            let Some(inp) = parse_num(&p_obj["Input"]).or_else(|| parse_num(&p_obj["prompt"])) else {
                continue;
            };
            let Some(out) = parse_num(&p_obj["Output"]).or_else(|| parse_num(&p_obj["completion"])) else {
                continue;
            };
            let cr = parse_num(&p_obj["CacheRead"]).or_else(|| parse_num(&p_obj["input_cache_read"]));
            let cw = parse_num(&p_obj["CacheWrite"]).or_else(|| parse_num(&p_obj["input_cache_write"]));
            let cwh = parse_num(&p_obj["CacheWriteHour"]);
            let norm = normalize_model_key(model_name);
            if !self.exact.contains_key(&norm) {
                self.insert_price(ModelPrice {
                    model: norm,
                    prices: TokenPrices {
                        input: inp,
                        output: out,
                        cache_read: cr,
                        cache_write: cw,
                        cache_write_hour: cwh.or(cw),
                    },
                    tiers: Vec::new(),
                    off_peak: None,
                });
            }
        }
    }

    pub fn find(&self, model: &str) -> Option<&ModelPrice> {
        let key = normalize_model_key(model);
        if key.is_empty() || key == "unknown" {
            return None;
        }
        if let Some(m) = self.exact.get(&key) {
            return Some(m);
        }
        // Strip trailing 8-digit date e.g. claude-sonnet-4-6-20250929
        if key.len() > 9 {
            let suffix = &key[key.len() - 9..];
            if suffix.starts_with('-') && suffix[1..].bytes().all(|b| b.is_ascii_digit()) {
                let undated = &key[..key.len() - 9];
                if let Some(m) = self.exact.get(undated) {
                    return Some(m);
                }
            }
        }
        // Kimi k3-256k fallback -> kimi-k3
        if key == "k3-256k" {
            if let Some(m) = self.exact.get("kimi-k3") {
                return Some(m);
            }
        }
        // MaaS route stripping ("maas-glm-5.3-volcano" / "glm-5.3-auto(...)")
        if let Some(maas) = strip_maas_name(&key) {
            if let Some(m) = self.find_prefix_match(&maas) {
                return Some(m);
            }
        }
        // Qualifier suffix stripping ("claude-opus-4-6-thinking", "gemini-3.8-flash-control", "gpt-5.3-codex-spark")
        self.find_prefix_match(&key)
            .or_else(|| self.find_gemini_family(&key))
    }

    /// Antigravity 编排器模型按纯家族名匹配最新版本的 `google/gemini-<ver>-<family>`（如 `carbon`、`flash`、`pro`）。
    fn find_gemini_family(&self, family: &str) -> Option<&ModelPrice> {
        if family.is_empty() || !family.bytes().all(|b| b.is_ascii_lowercase()) {
            return None;
        }
        let suffix = format!("-{family}");
        let mut best: Option<(Vec<u32>, &ModelPrice)> = None;
        for (k, price) in &self.exact {
            let bare = k.strip_prefix("google/").unwrap_or(k.as_str());
            let Some(rest) = bare.strip_prefix("gemini-") else {
                continue;
            };
            let Some(ver_str) = rest.strip_suffix(&suffix) else {
                continue;
            };
            if ver_str.is_empty() || !ver_str.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                continue;
            }
            let ver: Vec<u32> = ver_str
                .split('.')
                .map(|s| s.parse::<u32>().unwrap_or(0))
                .collect();
            if best.as_ref().is_none_or(|(prev, _)| ver > *prev) {
                best = Some((ver, price));
            }
        }
        best.map(|(_, p)| p)
    }

    fn find_prefix_match(&self, key: &str) -> Option<&ModelPrice> {
        let bare = key.split_once('/').map(|(_, b)| b).unwrap_or(key);
        let segs: Vec<&str> = bare.split('-').collect();
        if segs.len() < 2 {
            return None;
        }
        let ver_idx = segs.iter().position(|s| s.bytes().next().is_some_and(|b| b.is_ascii_digit()))?;
        for len in (ver_idx + 1..=segs.len()).rev() {
            if len < segs.len() && segs[len].bytes().next().is_some_and(|b| b.is_ascii_digit()) {
                continue;
            }
            let cand = segs[..len].join("-");
            if len < segs.len() {
                if let Some(m) = self.exact.get(&cand) {
                    return Some(m);
                }
            }
            if let Some(m) = self.exact.get(&format!("{cand}-preview")) {
                return Some(m);
            }
        }
        None
    }

    pub fn estimate(&self, entry: &TokenEntry) -> Option<f64> {
        if let Some(rep) = entry.reported_cost_usd.filter(|c| c.is_finite() && *c >= 0.0) {
            return Some(rep);
        }
        let model = entry
            .price_model
            .as_deref()
            .and_then(|pm| self.find(pm))
            .or_else(|| self.find(&entry.model))?;

        let prices = if let Some(off) = model.off_peak {
            if !is_deepseek_peak(entry.time_secs) {
                off
            } else {
                model.prices
            }
        } else if !model.tiers.is_empty() {
            let prompt = entry
                .input
                .saturating_add(entry.cache_read)
                .saturating_add(entry.cache_write)
                .saturating_add(entry.cache_write_hour);
            model
                .tiers
                .iter()
                .rev()
                .find(|t| prompt >= t.min_prompt_tokens)
                .map(|t| t.prices)
                .unwrap_or(model.prices)
        } else {
            model.prices
        };

        let cost = (entry.input as f64) * prices.input
            + (entry.output as f64) * prices.output
            + (entry.cache_read as f64) * prices.cache_read.unwrap_or(0.0)
            + (entry.cache_write as f64) * prices.cache_write.unwrap_or(prices.input)
            + (entry.cache_write_hour as f64) * prices.cache_write_hour.unwrap_or(prices.input);
        Some(cost)
    }

    pub fn summarize<'a>(&self, entries: impl IntoIterator<Item = &'a TokenEntry>) -> CostSummary {
        let mut out = CostSummary::default();
        for e in entries {
            if e.model.trim().is_empty() && e.total() == 0 && e.reported_cost_usd.is_none() {
                continue;
            }
            match self.estimate(e) {
                Some(c) => {
                    out.amount_usd += c;
                    if e.reported_cost_usd.is_some() {
                        out.reported += 1;
                    } else {
                        out.estimated += 1;
                    }
                }
                None => out.unpriced += 1,
            }
        }
        out
    }
}

pub fn normalize_model_key(model: &str) -> String {
    let raw = model.trim().to_ascii_lowercase();
    let raw = raw.strip_prefix("models/").unwrap_or(&raw);
    // Strip trailing parenthetical qualifiers e.g. "gemini 3 pro (high)" / "claude opus 4.6 (thinking)"
    let stripped = if let Some(open) = raw.find('(') {
        if raw.ends_with(')') && !raw[..open].trim().is_empty() {
            raw[..open].trim()
        } else {
            raw
        }
    } else {
        raw
    };
    // Slugify spaces -> '-' so human display names match catalog IDs
    let s: String = if stripped.contains(char::is_whitespace) {
        stripped.split_whitespace().collect::<Vec<_>>().join("-")
    } else {
        stripped.to_owned()
    };
    // Normalize Claude 4.6 -> 4-6 so both dotted and dashed forms match
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let is_claude = s.contains("claude");
    for i in 0..bytes.len() {
        let b = bytes[i];
        if is_claude
            && b == b'.'
            && i > 0
            && i + 1 < bytes.len()
            && bytes[i - 1].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
        {
            out.push('-');
        } else {
            out.push(b as char);
        }
    }
    if let Some(rest) = out.strip_prefix("kimi-code/") {
        return rest.to_owned();
    }
    out
}

fn strip_maas_name(key: &str) -> Option<String> {
    let base = if let Some(pos) = key.find("-auto(") {
        &key[..pos]
    } else if let Some(rest) = key.strip_prefix("maas-") {
        rest
    } else {
        return None;
    };
    Some(base.trim_end_matches("-ga").to_owned())
}

fn is_deepseek_peak(epoch_secs: i64) -> bool {
    let Some(utc) = DateTime::from_timestamp(epoch_secs, 0) else {
        return true;
    };
    let Some(cst) = FixedOffset::east_opt(8 * 3600) else {
        return true;
    };
    let bj = utc.with_timezone(&cst);
    if matches!(bj.weekday(), Weekday::Sat | Weekday::Sun) {
        return false;
    }
    let h = bj.hour();
    (9..12).contains(&h) || (14..18).contains(&h)
}

/// BrimDeck `UI.Number`: >=1B -> `0.##B`, >=1M -> `0.##M`, >=1000 -> `0.#K`, else千分位整数。
pub fn format_tokens_compact(n: u64) -> String {
    if n >= 1_000_000_000 {
        format_trimmed_dec(n as f64 / 1_000_000_000.0, 2, "B")
    } else if n >= 1_000_000 {
        format_trimmed_dec(n as f64 / 1_000_000.0, 2, "M")
    } else if n >= 1_000 {
        format_trimmed_dec(n as f64 / 1_000.0, 1, "K")
    } else {
        format_with_commas(n)
    }
}

fn format_trimmed_dec(v: f64, places: usize, suffix: &str) -> String {
    let raw = format!("{v:.places$}");
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}{suffix}")
}

pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_usd(cost: &CostSummary) -> String {
    let amt = if cost.amount_usd.is_finite() && cost.amount_usd >= 0.0 {
        cost.amount_usd
    } else {
        0.0
    };
    let s = if cost.unpriced > 0 { " +" } else { "" };
    format!("${amt:.2}{s}")
}

pub fn format_usd_plain(amount: f64) -> String {
    let amt = if amount.is_finite() && amount >= 0.0 {
        amount
    } else {
        0.0
    };
    format!("${amt:.2}")
}

/// BrimDeck `UI.ShortReset`：`待重置` / `N 天 H 时后` / `H 时 M 分后` / `M 分后`
pub fn short_reset(reset_at: Option<i64>, now_secs: i64) -> String {
    let Some(ts) = reset_at else {
        return String::new();
    };
    let rem = ts - now_secs;
    if rem <= 0 {
        return "待重置".to_owned();
    }
    let days = rem / 86_400;
    let hours = (rem % 86_400) / 3600;
    let mins = ((rem % 3600) + 59) / 60;
    if days >= 1 {
        format!("{days} 天 {hours} 时后")
    } else if hours >= 1 {
        format!("{hours} 时 {} 分后", (rem % 3600) / 60)
    } else {
        format!("{} 分后", mins.max(1))
    }
}

/// BrimDeck `UI.DisplayPlan`：套餐简称芯片文案
pub fn display_plan(plan: &str) -> String {
    match plan.trim().to_ascii_lowercase().as_str() {
        "prolite" | "pro lite" => "Pro Lite".to_owned(),
        "pro" | "google ai pro" => "Pro".to_owned(),
        "google ai ultra" | "ultra" => "Ultra".to_owned(),
        "plus" => "Plus".to_owned(),
        "free" => "Free".to_owned(),
        "max" => "Max".to_owned(),
        "team" => "Team".to_owned(),
        "business" => "Business".to_owned(),
        "ent26" | "enterprise" => "Enterprise".to_owned(),
        other => {
            if other.is_empty() {
                String::new()
            } else {
                plan.trim().to_owned()
            }
        }
    }
}

/// BrimDeck `UI.QuotaGroup` & `UI.QuotaLabel`
pub fn quota_group(label: &str) -> &str {
    label
        .split_once('·')
        .map(|(g, _)| g.trim())
        .unwrap_or("")
}

pub fn quota_display_label(label: &str) -> String {
    let period = label
        .rsplit_once('·')
        .map(|(_, p)| p.trim())
        .unwrap_or(label.trim())
        .replace("额度", "")
        .trim()
        .to_owned();
    let group = quota_group(label);
    if group.is_empty() {
        period
    } else if period == "每周" {
        format!("{group} 每周")
    } else {
        format!("{group} {period}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_estimates_claude_codex_and_deepseek_peak_offpeak() {
        let pt = PricingTable::new();
        let claude = TokenEntry {
            key: "k1".into(),
            time_secs: 1_750_000_000,
            model: "claude-sonnet-4-6-20260101".into(),
            price_model: None,
            input: 100_000,
            cache_read: 200_000,
            cache_write: 0,
            cache_write_hour: 0,
            output: 10_000,
            reported_cost_usd: None,
        };
        let c = pt.estimate(&claude).expect("claude price");
        // 0.1*3 + 0.2*0.3 + 0.01*15 = 0.30 + 0.06 + 0.15 = 0.51
        assert!((c - 0.51).abs() < 1e-6);

        // DeepSeek peak (Mon 10:00 Beijing = 02:00 UTC on 2025-06-16 -> 1749952800? Wait verify exact weekday)
        // Let's use explicit chrono to check peak vs off-peak
        let peak_ts = chrono::NaiveDate::from_ymd_opt(2025, 6, 16)
            .unwrap()
            .and_hms_opt(2, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp(); // Mon 10:00 UTC+8
        let off_ts = chrono::NaiveDate::from_ymd_opt(2025, 6, 16)
            .unwrap()
            .and_hms_opt(15, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp(); // Mon 23:00 UTC+8
        let ds_peak = TokenEntry {
            key: "d1".into(),
            time_secs: peak_ts,
            model: "deepseek-v4.1-flash".into(),
            price_model: None,
            input: 1_000_000,
            cache_read: 0,
            cache_write: 0,
            cache_write_hour: 0,
            output: 0,
            reported_cost_usd: None,
        };
        let mut ds_off = ds_peak.clone();
        ds_off.time_secs = off_ts;
        assert!((pt.estimate(&ds_peak).unwrap() - 0.30).abs() < 1e-6);
        assert!((pt.estimate(&ds_off).unwrap() - 0.15).abs() < 1e-6);

        assert_eq!(format_tokens_compact(1_250_000), "1.25M");
        assert_eq!(format_tokens_compact(9_540), "9.5K");
        assert_eq!(short_reset(Some(10_000), 10_000), "待重置");
        assert_eq!(short_reset(Some(19_000), 10_000), "2 时 30 分后");
        assert_eq!(display_plan("google ai pro"), "Pro");
        assert_eq!(quota_display_label("Gemini · 5 小时"), "Gemini 5 小时");
    }
}
