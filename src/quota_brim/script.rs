//! BrimDeck 嵌入式脚本引擎 (`rquickjs 0.8.1`) 与 6 个官方内置站点脚本 + Custom 模板。

use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{MetricParser, ProviderResult, clip};
use crate::quota_brim::vault::{EntrySecrets, format_now_iso};
use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const MAX_SCRIPT_CHARS: usize = 128_000;
pub const MAX_BODY_BYTES: usize = 1_000_000;
pub const MAX_PICK_BODY_BYTES: usize = 8_000_000;
pub const MAX_MEMORY_BYTES: usize = 16_000;
pub const MAX_REQUESTS_PER_RUN: usize = 16;

pub const EXAMPLE_CHINESE: &str = r#"// 定义 fetchUsage(ctx)，返回数组（必填，至少一项）。每项是一条配额，每页两条，点击翻页。
async function fetchUsage(ctx) {
  // ctx.site：站点地址，字符串，未填写时为空。
  // ctx.secrets.key：API 密钥，字符串，未填写时为空。
  // ctx.language：界面语言，"zh-CN" 或 "en-US"。
  // 读取接口：const res = await ctx.http.get(地址, { headers: { ... } }); res.json() 取内容。
  return [
    {
      title: "5 小时",         // 字符串，必填。显示在左上方。
      percent: 35,             // 数字，选填，0–100。决定进度条长度；达到 70 和 90 时分别使用提示色和告警色，并触发额度提醒。
      value: "$12.50",         // 字符串，选填。显示在 title 下方、进度条上方；不填或为空时不显示。
      suffix: "已用",          // 字符串，选填。显示在 value 右侧的灰色小字。
      note: "无上限",          // 字符串，选填。与 title 同一行，靠右显示。
      resetAt: "2 时 13 分后"  // 字符串，选填。与 value 同一行，靠右显示，位于进度条上方。
    }
  ];
}
"#;

pub const SCRIPT_GLM_CHINA: &str = r#"async function fetchUsage(ctx) {
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const res = await ctx.http.get("https://open.bigmodel.cn/api/monitor/usage/quota/limit", {
    headers: { Authorization: ctx.secrets.key }
  });
  if (res.status !== 200) throw new Error("HTTP " + res.status);
  const body = res.json();
  if (body.success === false || (body.code != null && ![0, 200, "0", "200"].includes(body.code)))
    throw new Error(body.msg || t("套餐查询失败，请检查凭据或套餐权限。", "The plan query failed. Check the credentials or the plan's permissions."));
  const data = body.data || {};
  if (!Array.isArray(data.limits)) throw new Error(t("data.limits 缺失。", "data.limits is missing."));
  if (data.limits.length === 0) throw new Error(t("接口没有返回套餐额度，团队套餐暂不支持。", "The API returned no plan quota. Team plans are not supported yet."));
  const level = typeof data.level === "string" ? data.level.trim() : "";
  const now = Date.parse(ctx.now);
  const metrics = [];
  data.limits.forEach((limit, i) => {
    const type = String(limit.type || "").toUpperCase();
    const reset = typeof limit.nextResetTime === "number" && limit.nextResetTime > 0 ? limit.nextResetTime : null;
    if (type === "TIME_LIMIT") {
      if (typeof limit.usage === "number" && limit.usage > 0)
        metrics.push({ id: "tools", kind: "count", label: "工具调用", used: limit.currentValue || 0, total: limit.usage, unit: "次", resetAt: reset });
      return;
    }
    if (type !== "TOKENS_LIMIT" && type !== "CREDIT_LIMIT") return;
    let label = "套餐额度", window = null;
    if (limit.unit === 3 && limit.number > 0) { label = limit.number + " 小时"; window = limit.number * 60; }
    else if (limit.unit === 6) { label = "每周"; window = 10080; }
    const credits = type === "CREDIT_LIMIT" && limit.usage > 0 && typeof limit.currentValue === "number";
    if (!credits && typeof limit.percentage !== "number") return;
    const resetAt = reset && window && reset > now + window * 60000 ? null : reset;
    const metric = { id: [type, limit.unit, limit.number, i].join(":"), label, window, resetAt };
    metrics.push(credits ? { ...metric, kind: "count", used: limit.currentValue, total: limit.usage, unit: "积分" }
      : { ...metric, kind: "percent", percent: Math.max(0, Math.min(100, limit.percentage)) });
  });
  if (metrics.length === 0) throw new Error(t("没有可识别的套餐额度。", "No recognizable plan quota was returned."));
  return { plan: level && level[0].toUpperCase() + level.slice(1), scope: "plan", metrics };
}
"#;

pub const SCRIPT_GLM_GLOBAL: &str = r#"async function fetchUsage(ctx) {
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const res = await ctx.http.get("https://api.z.ai/api/monitor/usage/quota/limit", {
    headers: { Authorization: ctx.secrets.key }
  });
  if (res.status !== 200) throw new Error("HTTP " + res.status);
  const body = res.json();
  if (body.success === false || (body.code != null && ![0, 200, "0", "200"].includes(body.code)))
    throw new Error(body.msg || t("套餐查询失败，请检查凭据或套餐权限。", "The plan query failed. Check the credentials or the plan's permissions."));
  const data = body.data || {};
  if (!Array.isArray(data.limits)) throw new Error(t("data.limits 缺失。", "data.limits is missing."));
  if (data.limits.length === 0) throw new Error(t("接口没有返回套餐额度，团队套餐暂不支持。", "The API returned no plan quota. Team plans are not supported yet."));
  const level = typeof data.level === "string" ? data.level.trim() : "";
  const now = Date.parse(ctx.now);
  const metrics = [];
  data.limits.forEach((limit, i) => {
    const type = String(limit.type || "").toUpperCase();
    const reset = typeof limit.nextResetTime === "number" && limit.nextResetTime > 0 ? limit.nextResetTime : null;
    if (type === "TIME_LIMIT") {
      if (typeof limit.usage === "number" && limit.usage > 0)
        metrics.push({ id: "tools", kind: "count", label: "工具调用", used: limit.currentValue || 0, total: limit.usage, unit: "次", resetAt: reset });
      return;
    }
    if (type !== "TOKENS_LIMIT" && type !== "CREDIT_LIMIT") return;
    let label = "套餐额度", window = null;
    if (limit.unit === 3 && limit.number > 0) { label = limit.number + " 小时"; window = limit.number * 60; }
    else if (limit.unit === 6) { label = "每周"; window = 10080; }
    const credits = type === "CREDIT_LIMIT" && limit.usage > 0 && typeof limit.currentValue === "number";
    if (!credits && typeof limit.percentage !== "number") return;
    const resetAt = reset && window && reset > now + window * 60000 ? null : reset;
    const metric = { id: [type, limit.unit, limit.number, i].join(":"), label, window, resetAt };
    metrics.push(credits ? { ...metric, kind: "count", used: limit.currentValue, total: limit.usage, unit: "积分" }
      : { ...metric, kind: "percent", percent: Math.max(0, Math.min(100, limit.percentage)) });
  });
  if (metrics.length === 0) throw new Error(t("没有可识别的套餐额度。", "No recognizable plan quota was returned."));
  return { plan: level && level[0].toUpperCase() + level.slice(1), scope: "plan", metrics };
}
"#;

pub const SCRIPT_DEEPSEEK: &str = r#"async function fetchUsage(ctx) {
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const res = await ctx.http.get("https://api.deepseek.com/user/balance", {
    headers: { Authorization: "Bearer " + ctx.secrets.key, Accept: "application/json" }
  });
  if (res.status === 401) throw new Error(t("DeepSeek 拒绝了这个 API 密钥，请检查密钥是否正确或已被删除。", "DeepSeek rejected this API key. Check that it is correct and has not been deleted."));
  if (res.status !== 200) throw new Error("HTTP " + res.status);
  const body = res.json();
  if (!body || !Array.isArray(body.balance_infos)) throw new Error(t("balance_infos 缺失。", "balance_infos is missing."));
  const amount = (info, field) => {
    const value = Number(info[field]);
    if (typeof info[field] !== "string" || !Number.isFinite(value)) throw new Error(field + t(" 缺失或不是数字。", " is missing or not a number."));
    return value;
  };
  const metrics = [];
  for (const info of body.balance_infos) {
    const currency = info.currency;
    if (currency !== "CNY" && currency !== "USD") continue;
    metrics.push({ id: "total:" + currency, kind: "balance", label: "账户余额", amount: amount(info, "total_balance"), currency });
    metrics.push({ id: "granted:" + currency, kind: "balance", label: "赠送余额", amount: amount(info, "granted_balance"), currency });
  }
  if (metrics.length === 0) throw new Error(t("接口没有返回人民币或美元余额。", "The API returned no balance in CNY or USD."));
  const warnings = body.is_available === false ? [t("余额不足，DeepSeek API 暂时无法调用。", "The balance is insufficient, so the DeepSeek API cannot be called for now.")] : [];
  return { scope: "account", metrics, warnings };
}
"#;

pub const SCRIPT_OPENROUTER: &str = r#"async function fetchUsage(ctx) {
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const auth = { headers: { Authorization: "Bearer " + ctx.secrets.key, Accept: "application/json" } };
  function json(res) { try { return res.json(); } catch (e) { return null; } }
  async function tryGet(url) { try { return await ctx.http.get(url, auth); } catch (e) { return null; } }
  const [res, credits] = await Promise.all([ctx.http.get("https://openrouter.ai/api/v1/key", auth), tryGet("https://openrouter.ai/api/v1/credits")]);
  if (res.status === 401) throw new Error(t("OpenRouter 拒绝了这个 API 密钥，请检查密钥是否正确或已被删除。", "OpenRouter rejected this API key. Check that it is correct and has not been deleted."));
  if (res.status !== 200) throw new Error("HTTP " + res.status);
  const body = json(res), data = body && body.data;
  if (!data || typeof data.usage_daily !== "number" || typeof data.usage_monthly !== "number") throw new Error(t("密钥用量字段缺失。", "The key's usage fields are missing."));
  const now = new Date(ctx.now), day = 86400000;
  const today = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  const nextDay = today + day, nextMonth = Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1);
  const nextWeek = today + ((8 - now.getUTCDay()) % 7 || 7) * day;
  const metrics = [];
  const account = credits && credits.status === 200 ? json(credits) : null;
  if (account && account.data && typeof account.data.total_credits === "number" && typeof account.data.total_usage === "number")
    metrics.push({ id: "account", kind: "balance", label: "账户余额", amount: account.data.total_credits - account.data.total_usage, currency: "USD" });
  const budget = data.effective_budget;
  if (budget && typeof budget.limit_usd === "number" && typeof budget.remaining_usd === "number")
    metrics.push({ id: "budget", kind: "balance", label: budget.scope === "key_limit" ? "密钥余额" : "预算余额",
      amount: budget.remaining_usd, total: budget.limit_usd, currency: "USD", resetAt: budget.resets_at || null, expiresAt: data.expires_at || null });
  else if (typeof data.limit === "number" && typeof data.limit_remaining === "number")
    metrics.push({ id: "key", kind: "balance", label: "密钥余额", amount: data.limit_remaining, total: data.limit, currency: "USD",
      resetAt: { daily: nextDay, weekly: nextWeek, monthly: nextMonth }[data.limit_reset] || null, expiresAt: data.expires_at || null });
  metrics.push({ id: "today", kind: "spend", label: "今日扣费", amount: Math.max(0, data.usage_daily), currency: "USD", resetAt: nextDay });
  metrics.push({ id: "month", kind: "spend", label: "本月扣费", amount: Math.max(0, data.usage_monthly), currency: "USD", resetAt: nextMonth });
  return { scope: metrics[0].id === "account" ? "account" : "key", metrics };
}
"#;

pub const SCRIPT_NEWAPI: &str = r#"async function fetchUsage(ctx) {
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const headers = { Authorization: "Bearer " + ctx.secrets.key };
  if (ctx.userId) headers["New-Api-User"] = ctx.userId;
  const auth = { headers };
  function json(res) { try { return res.json(); } catch (e) { return null; } }
  async function tryGet(url, options) { try { return await ctx.http.get(url, options); } catch (e) { return null; } }
  function blocked(res) { return res.status === 403 && /^\s*</.test(res.text()); }
  let usage = await tryGet(ctx.site + "/api/usage/token/", auth);
  if (!usage || usage.status === 404 || usage.status === 301) usage = await ctx.http.get(ctx.site + "/api/usage/token", auth);
  const body = json(usage);
  if (usage.status === 401) throw new Error(t("密钥无效或已被禁用。", "The key is invalid or disabled."));
  if (blocked(usage)) throw new Error(t("站点拦截了程序请求。", "The site blocked the request from this program."));
  if (!body || !(body.code === true || body.success === true) || !body.data) {
    const other = json(await tryGet(ctx.site + "/v1/usage", auth) || { json: () => null });
    if (other && (typeof other.mode === "string" || typeof other.isValid === "boolean")) throw new Error(t("这个站点是 Sub2API。请把配额来源改为 Sub2API。", "This site runs Sub2API. Change the quota source to Sub2API."));
    if (body && typeof body.message === "string" && body.message) throw new Error(body.message);
    throw new Error(usage.status === 200 ? t("站点返回的内容无法识别。", "The site's response is not recognized.") : "HTTP " + usage.status);
  }
  const data = body.data;
  if (typeof data.unlimited_quota !== "boolean" || typeof data.total_used !== "number") throw new Error(t("密钥额度字段缺失。", "The key's quota fields are missing."));

  const day = ctx.now.slice(0, 10), midnight = Date.parse(day + "T00:00:00" + ctx.now.slice(-6)) / 1000;
  const memory = ctx.memory && ctx.memory.day === day && typeof ctx.memory.base === "number" && data.total_used >= ctx.memory.base ? ctx.memory : null;
  const [status, subscription, billing, logs] = await Promise.all([
    tryGet(ctx.site + "/api/status"),
    tryGet(ctx.site + "/v1/dashboard/billing/subscription", auth),
    tryGet(ctx.site + "/v1/dashboard/billing/usage", auth),
    memory ? null : tryGet(ctx.site + "/api/log/token", { ...auth, pick: { path: "data", fields: ["type", "quota", "created_at"] } })
  ]);

  const warnings = [];
  let config = status && status.status === 200 ? json(status) : null;
  config = config && config.success === true && config.data ? config.data : null;
  let display = config && config.quota_display_type;
  if (config && display == null && typeof config.display_in_currency === "boolean") display = config.display_in_currency ? "USD" : "TOKENS";
  let perUnit = config && config.quota_per_unit;
  if (!["USD", "CNY", "TOKENS", "CUSTOM"].includes(display) || (display !== "TOKENS" && !(typeof perUnit === "number" && perUnit > 0))) {
    display = "USD"; perUnit = 500000; warnings.push(t("站点单位未确认，按美元显示。", "The site's unit is not confirmed; amounts are shown in US dollars."));
  }
  let exchange = 1, currency = display === "TOKENS" ? "" : display;
  if (display === "CNY") exchange = typeof config.usd_exchange_rate === "number" && config.usd_exchange_rate > 0 ? config.usd_exchange_rate : 1;
  if (display === "CUSTOM") {
    exchange = typeof config.custom_currency_exchange_rate === "number" && config.custom_currency_exchange_rate > 0 ? config.custom_currency_exchange_rate : 1;
    currency = config.custom_currency_symbol || "¤";
  }
  const money = raw => display === "TOKENS" ? raw : raw / perUnit * exchange;
  function amount(field) {
    if (typeof data[field] !== "number" || !Number.isFinite(data[field])) throw new Error(field + t(" 缺失或不是数字。", " is missing or not a number."));
    return money(data[field]);
  }
  const expiresAt = data.expires_at > 0 ? data.expires_at * 1000 : null;
  const metrics = [];

  const sub = subscription && subscription.status === 200 ? json(subscription) : null;
  const used = billing && billing.status === 200 ? json(billing) : null;
  if (sub && used && typeof sub.hard_limit_usd === "number" && typeof used.total_usage === "number" && !(display === "CNY" && exchange !== 1)) {
    const toBilling = raw => display === "TOKENS" ? raw : display === "CNY" ? raw / perUnit * exchange : raw / perUnit;
    const account = data.unlimited_quota ? Math.abs(sub.hard_limit_usd - 100000000) > 0.5
      : typeof data.total_granted === "number" && Math.abs(sub.hard_limit_usd - toBilling(data.total_granted)) > 0.01;
    if (account) metrics.push({ id: "account", kind: "balance", label: "账户余额",
      amount: (sub.hard_limit_usd - used.total_usage / 100) * (display === "CUSTOM" ? exchange : 1), currency });
  }
  if (!data.unlimited_quota)
    metrics.push({ id: "key", kind: "balance", label: "密钥余额", amount: amount("total_available"), total: amount("total_granted"), currency, expiresAt });

  let remember = null, today = null;
  if (memory) { today = { raw: data.total_used - memory.base, atLeast: memory.atLeast }; remember = memory; }
  else {
    const rows = logs && logs.status === 200 ? json(logs) : null;
    if (Array.isArray(rows) && rows.length > 0) {
      let sum = 0, oldest = Infinity;
      for (const row of rows) {
        if (typeof row.created_at === "number") oldest = Math.min(oldest, row.created_at);
        if (typeof row.quota !== "number" || !(row.created_at >= midnight)) continue;
        if (row.type === 2) sum += row.quota; else if (row.type === 6) sum -= row.quota;
      }
      const atLeast = rows.length >= 100 && oldest >= midnight;
      today = { raw: sum, atLeast };
      remember = { day, base: data.total_used - sum, atLeast };
    }
  }
  if (today) metrics.push({ id: "today", kind: "spend", label: "今日扣费", amount: Math.max(0, money(today.raw)), atLeast: today.atLeast, currency });
  if (data.unlimited_quota)
    metrics.push({ id: "total", kind: "spend", label: "密钥累计", amount: amount("total_used"), unlimited: true, currency, expiresAt });
  return { scope: metrics.some(m => m.id === "account") ? "account" : "key", metrics, warnings, memory: remember };
}
"#;

pub const SCRIPT_SUB2API: &str = r#"async function fetchUsage(ctx) {
  const auth = { headers: { Authorization: "Bearer " + ctx.secrets.key } };
  function json(res) { try { return res.json(); } catch (e) { return null; } }
  async function tryGet(url, options) { try { return await ctx.http.get(url, options); } catch (e) { return null; } }
  const t = (zh, en) => ctx.language === "en-US" ? en : zh;
  const [res, rate] = await Promise.all([ctx.http.get(ctx.site + "/v1/usage", auth), tryGet(ctx.site + "/v1/sub2api/billing", auth)]);
  const data = json(res);
  if (res.status === 401) throw new Error(t("密钥无效或已被禁用。", "The key is invalid or disabled."));
  if (res.status === 403 && /^\s*</.test(res.text())) throw new Error(t("站点拦截了程序请求。", "The site blocked the request from this program."));
  if (!data || (typeof data.mode !== "string" && typeof data.isValid !== "boolean")) {
    const other = await tryGet(ctx.site + "/api/usage/token/", auth);
    const token = other && json(other);
    if (token && token.data && token.data.object === "token_usage") throw new Error(t("这个站点是 New API。请把配额来源改为 New API。", "This site runs New API. Change the quota source to New API."));
    throw new Error(res.status === 200 ? t("站点返回的内容无法识别。", "The site's response is not recognized.") : "HTTP " + res.status);
  }
  if (data.isValid !== true) throw new Error(t("密钥无效或已被禁用。", "The key is invalid or disabled."));
  function number(value, field) {
    if (typeof value !== "number" || !Number.isFinite(value)) throw new Error(field + t(" 缺失或不是数字。", " is missing or not a number."));
    return value;
  }
  function windowMetric(id, label, minutes, used, limit, resetAt) {
    number(used, id + ".used"); number(limit, id + ".limit");
    if (limit <= 0) throw new Error(id + t(".limit 必须大于 0。", ".limit must be greater than 0."));
    return { id, kind: "percent", label, window: minutes, percent: used / limit * 100, resetAt: resetAt || null };
  }
  function expire(metrics, at) { if (at && metrics.length > 0) metrics[metrics.length - 1].expiresAt = at; }
  const billing = rate && rate.status === 200 ? json(rate) : null;
  const multiplier = billing && typeof billing.effective_rate_multiplier === "number" ? Number(billing.effective_rate_multiplier.toFixed(2)) + "×" : "";
  const metrics = [];
  if (data.mode === "quota_limited") {
    const periods = { "5h": ["5 小时", 300], "1d": ["每日", 1440], "7d": ["每周", 10080] };
    const windows = (data.rate_limits || []).filter(r => periods[r.window]).sort((a, b) => periods[a.window][1] - periods[b.window][1]);
    for (const r of windows) metrics.push(windowMetric("rate:" + r.window, periods[r.window][0], periods[r.window][1], r.used, r.limit, r.reset_at));
    if (data.quota) metrics.push({ id: "quota", kind: "balance", label: "密钥余额", amount: number(data.quota.remaining, "quota.remaining"),
      total: number(data.quota.limit, "quota.limit"), currency: data.quota.unit || "USD" });
    expire(metrics, data.expires_at);
    return { plan: multiplier, scope: "key", metrics };
  }
  if (data.mode !== "unrestricted") throw new Error(t("无法识别站点返回的 mode。", "The mode the site returned is not recognized."));
  if (data.subscription) {
    const s = data.subscription;
    for (const [key, label, minutes] of [["daily", "每日", 1440], ["weekly", "每周", 10080], ["monthly", "每月", 43200]]) {
      const limit = s[key + "_limit_usd"];
      if (limit == null || limit === 0) continue;
      const start = key === "weekly" && s.weekly_window_start ? new Date(s.weekly_window_start).getTime() : NaN;
      const reset = start + 7 * 86400000 > Date.parse(ctx.now) ? new Date(start + 7 * 86400000).toISOString() : null;
      metrics.push(windowMetric(key, label, minutes, s[key + "_usage_usd"], limit, reset));
    }
    expire(metrics, s.expires_at);
    return { plan: data.planName || "", scope: "plan", metrics };
  }
  metrics.push({ id: "wallet", kind: "balance", label: "账户余额", amount: number(data.balance, "balance"), currency: data.unit || "USD" });
  const today = data.usage && data.usage.today;
  if (today && typeof today.actual_cost === "number") metrics.push({ id: "today", kind: "spend", label: "今日扣费", amount: today.actual_cost, currency: data.unit || "USD" });
  return { plan: multiplier, scope: "account", metrics };
}
"#;

pub fn embedded_script_for(source: BrimSource) -> Option<&'static str> {
    match source {
        BrimSource::GlmChina => Some(SCRIPT_GLM_CHINA),
        BrimSource::GlmGlobal => Some(SCRIPT_GLM_GLOBAL),
        BrimSource::DeepSeek => Some(SCRIPT_DEEPSEEK),
        BrimSource::OpenRouter => Some(SCRIPT_OPENROUTER),
        BrimSource::NewApi => Some(SCRIPT_NEWAPI),
        BrimSource::Sub2Api => Some(SCRIPT_SUB2API),
        BrimSource::Custom => Some(EXAMPLE_CHINESE),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct ScriptInput {
    pub source: BrimSource,
    pub site: String,
    pub user_id: String,
    pub allow_http: bool,
    pub script: String,
    pub secrets: EntrySecrets,
    pub memory: Option<String>,
    pub now_iso: String,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for ScriptInput {
    fn default() -> Self {
        Self {
            source: BrimSource::Custom,
            site: String::new(),
            user_id: String::new(),
            allow_http: false,
            script: EXAMPLE_CHINESE.to_owned(),
            secrets: EntrySecrets::default(),
            memory: None,
            now_iso: format_now_iso(),
            cancel: None,
        }
    }
}

#[derive(Debug)]
pub struct ScriptOutcome {
    pub result: Result<ProviderResult, String>,
    pub retry_after_secs: Option<u64>,
    pub logs: Vec<String>,
    pub failure_status: Option<u16>,
}

#[derive(Serialize, Deserialize)]
struct JsHttpReply {
    #[serde(default)]
    status: u16,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    error: String,
}

pub fn redact_secrets(text: &str, secrets: &EntrySecrets) -> String {
    let mut out = text.to_owned();
    for term in secrets.redacted_terms() {
        out = out.replace(&term, "[密钥已隐藏]");
        let encoded: String = term
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        if encoded != term {
            out = out.replace(&encoded, "[密钥已隐藏]");
        }
    }
    clip(&out, 500)
}

pub fn pick_json_array(body: &str, pick: &serde_json::Value) -> Result<String, String> {
    let path = pick.get("path").and_then(|v| v.as_str()).unwrap_or_default();
    let Some(fields_arr) = pick.get("fields").and_then(|v| v.as_array()) else {
        return Err("pick.fields 必须是 1 到 20 个字段名。".into());
    };
    if fields_arr.is_empty() || fields_arr.len() > 20 {
        return Err("pick.fields 必须是 1 到 20 个字段名。".into());
    }
    let mut names = Vec::with_capacity(fields_arr.len());
    for f in fields_arr {
        let Some(s) = f.as_str() else {
            return Err("pick.fields 必须是字符串数组。".into());
        };
        names.push(s);
    }
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(body) else {
        return Ok("null".into());
    };
    let mut node = &doc;
    for seg in path.split('.').filter(|s| !s.is_empty()).take(5) {
        node = node.get(seg).unwrap_or(&serde_json::Value::Null);
    }
    let Some(items) = node.as_array() else {
        return Ok("null".into());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let mut mapped = serde_json::Map::new();
        for &name in &names {
            if let Some(v) = obj.get(name) {
                mapped.insert(name.to_owned(), v.clone());
            }
        }
        out.push(serde_json::Value::Object(mapped));
    }
    Ok(serde_json::Value::Array(out).to_string())
}

pub fn execute_http_via_ureq(
    agent: &ureq::Agent,
    method: &str,
    arg_json: &str,
    allow_http: bool,
    request_count: &AtomicUsize,
    retry_after_out: &Mutex<Option<u64>>,
    status_out: &Mutex<Option<u16>>,
) -> String {
    let reply_err = |msg: String| {
        serde_json::to_string(&JsHttpReply {
            status: 0,
            headers: BTreeMap::new(),
            body: String::new(),
            error: msg,
        })
        .unwrap_or_else(|_| r#"{"error":"序列化失败"}"#.into())
    };
    if request_count.fetch_add(1, Ordering::Relaxed) >= MAX_REQUESTS_PER_RUN {
        return reply_err("一次刷新最多请求 16 次。".into());
    }
    let Ok(arg) = serde_json::from_str::<serde_json::Value>(arg_json) else {
        return reply_err("请求参数格式无效。".into());
    };
    let url_raw = arg.get("url").and_then(|v| v.as_str()).unwrap_or_default();
    let validated_url = match BrimSource::validate_url(url_raw, allow_http) {
        Ok(u) => u,
        Err(e) => return reply_err(e),
    };
    let options = arg.get("options").cloned().unwrap_or(serde_json::Value::Null);
    let timeout_ms = options
        .get("timeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(8000)
        .clamp(100, 10_000);

    let mut req = agent
        .request(method, &validated_url)
        .timeout(Duration::from_millis(timeout_ms));

    if let Some(headers) = options.get("headers").and_then(|v| v.as_object()) {
        for (name, value) in headers {
            let Some(val) = value.as_str() else {
                return reply_err("请求头无效。".into());
            };
            if name.eq_ignore_ascii_case("host")
                || name.eq_ignore_ascii_case("content-length")
                || val.contains('\r')
                || val.contains('\n')
            {
                return reply_err("请求头无效或包含非法换行。".into());
            }
            req = req.set(name, val);
        }
    }

    let response = if method == "POST" {
        if let Some(body) = options.get("body").filter(|v| !v.is_null()) {
            let (text, ctype) = if let Some(s) = body.as_str() {
                (s.to_owned(), "text/plain")
            } else {
                (body.to_string(), "application/json")
            };
            if text.len() > MAX_BODY_BYTES {
                return reply_err("请求正文超过 1 MB。".into());
            }
            req = req.set("Content-Type", ctype);
            req.send_string(&text)
        } else {
            req.call()
        }
    } else {
        req.call()
    };

    let resp = match response {
        Ok(r) => r,
        Err(ureq::Error::Status(_code, r)) => r,
        Err(ureq::Error::Transport(t)) => {
            return reply_err(format!("无法连接到站点: {t}"));
        }
    };

    let code = resp.status();
    if code >= 400 {
        if let Ok(mut guard) = status_out.lock() {
            if guard.is_none() {
                *guard = Some(code);
            }
        }
    }
    if code == 429 {
        let wait = resp
            .header("retry-after")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|s| s.clamp(1, 3600))
            .unwrap_or(60);
        if let Ok(mut guard) = retry_after_out.lock() {
            *guard = Some(wait);
        }
    }
    if (300..400).contains(&code) {
        if let Some(loc) = resp.header("location") {
            return reply_err(format!("地址跳转到了 {loc}，请填写最终地址。"));
        }
        return reply_err("站点发生重定向，请填写最终站点地址。".into());
    }

    let pick = options.get("pick").filter(|v| v.is_object());
    let limit = if pick.is_some() {
        MAX_PICK_BODY_BYTES
    } else {
        MAX_BODY_BYTES
    };
    let mut headers_map = BTreeMap::new();
    for name in resp.headers_names() {
        if let Some(v) = resp.header(&name) {
            headers_map.insert(name.to_ascii_lowercase(), v.to_owned());
        }
    }

    use std::io::Read as _;
    let mut buf = Vec::new();
    let mut reader = resp.into_reader().take((limit + 1) as u64);
    if let Err(e) = reader.read_to_end(&mut buf) {
        return reply_err(format!("读取响应失败: {e}"));
    }
    if buf.len() > limit {
        return reply_err(format!("响应超过 {} MB。", limit / 1_000_000));
    }
    let body_text = String::from_utf8_lossy(&buf).into_owned();
    let final_body = match pick {
        Some(p) => match pick_json_array(&body_text, p) {
            Ok(picked) => picked,
            Err(e) => return reply_err(e),
        },
        None => body_text,
    };

    serde_json::to_string(&JsHttpReply {
        status: code,
        headers: headers_map,
        body: final_body,
        error: String::new(),
    })
    .unwrap_or_else(|_| r#"{"error":"序列化响应失败"}"#.into())
}

pub fn run_script(input: &ScriptInput) -> ScriptOutcome {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(10))
        .user_agent("AuraIsle/4.4 BrimDeckCompat")
        .build();
    let allow_http = input.allow_http;
    run_script_with_transport(input, move |method, arg_json, count, retry, status| {
        execute_http_via_ureq(&agent, method, arg_json, allow_http, count, retry, status)
    })
}

pub fn run_script_with_transport<F>(input: &ScriptInput, transport: F) -> ScriptOutcome
where
    F: Fn(&str, &str, &AtomicUsize, &Mutex<Option<u64>>, &Mutex<Option<u16>>) -> String
        + Send
        + Sync
        + 'static,
{
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let retry_after: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let failure_status: Arc<Mutex<Option<u16>>> = Arc::new(Mutex::new(None));
    let req_count = Arc::new(AtomicUsize::new(0));

    let script_code = if input.source == BrimSource::Custom {
        input.script.clone()
    } else {
        embedded_script_for(input.source)
            .unwrap_or(input.script.as_str())
            .to_owned()
    };

    if script_code.trim().is_empty() {
        return ScriptOutcome {
            result: Err("请填写 fetchUsage(ctx) 函数。".into()),
            retry_after_secs: None,
            logs: Vec::new(),
            failure_status: None,
        };
    }
    if script_code.chars().count() > MAX_SCRIPT_CHARS {
        return ScriptOutcome {
            result: Err("脚本最多为 128,000 个字符。".into()),
            retry_after_secs: None,
            logs: Vec::new(),
            failure_status: None,
        };
    }

    let Ok(rt) = Runtime::new() else {
        return ScriptOutcome {
            result: Err("无法初始化 JS 脚本引擎。".into()),
            retry_after_secs: None,
            logs: Vec::new(),
            failure_status: None,
        };
    };
    rt.set_memory_limit(8 * 1024 * 1024);
    rt.set_max_stack_size(1024 * 1024);
    let started = Instant::now();
    let cancel_flag = input.cancel.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        started.elapsed() > Duration::from_secs(12)
            || cancel_flag
                .as_ref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
    })));

    let Ok(ctx) = Context::full(&rt) else {
        return ScriptOutcome {
            result: Err("无法创建 JS 上下文。".into()),
            retry_after_secs: None,
            logs: Vec::new(),
            failure_status: None,
        };
    };

    let memory_val: serde_json::Value = input
        .memory
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(serde_json::Value::Null);
    let ctx_json = serde_json::json!({
        "site": input.site,
        "userId": input.user_id,
        "secrets": { "key": input.secrets.api_key },
        "now": input.now_iso,
        "language": "zh-CN",
        "memory": memory_val,
    });
    let ctx_literal = serde_json::to_string(&ctx_json).unwrap_or_else(|_| "{}".into());

    let wrapper = format!(
        r#"(async function(send, logger) {{
  delete globalThis.__brim_request;
  delete globalThis.__brim_log;
  const ctx = {ctx_literal};
  async function request(method, url, options) {{
    const response = JSON.parse(send(method, JSON.stringify({{ url, options: options || {{}} }})));
    if (response.error) throw new Error(response.error);
    return {{
      status: response.status,
      headers: response.headers || {{}},
      text: () => response.body,
      json: () => JSON.parse(response.body)
    }};
  }}
  ctx.http = Object.freeze({{
    get: (url, options) => request("GET", url, options),
    post: (url, options) => request("POST", url, options)
  }});
  ctx.log = text => logger(String(text));
  Object.freeze(ctx.secrets);
  Object.freeze(ctx);
  const fetcher = (function() {{
    {script_code}
    if (typeof fetchUsage !== "function") throw new Error("脚本必须定义 fetchUsage(ctx)。");
    return fetchUsage;
  }})();
  return JSON.stringify(await fetcher(ctx));
}})(__brim_request, __brim_log)"#
    );

    let transport_arc = Arc::new(transport);
    let eval_res: Result<String, String> = ctx.with(|ctx| {
        let t = transport_arc.clone();
        let rc = req_count.clone();
        let ra = retry_after.clone();
        let fs = failure_status.clone();
        let send_fn = Function::new(ctx.clone(), move |method: String, arg: String| {
            t(&method, &arg, &rc, &ra, &fs)
        })
        .catch(&ctx)
        .map_err(|e| format!("{e:?}"))?;

        let logs_c = logs.clone();
        let sec_c = input.secrets.clone();
        let log_fn = Function::new(ctx.clone(), move |text: String| {
            if let Ok(mut g) = logs_c.lock() {
                if g.len() < 30 {
                    g.push(redact_secrets(&text, &sec_c));
                }
            }
        })
        .catch(&ctx)
        .map_err(|e| format!("{e:?}"))?;

        ctx.globals()
            .set("__brim_request", send_fn)
            .catch(&ctx)
            .map_err(|e| format!("{e:?}"))?;
        ctx.globals()
            .set("__brim_log", log_fn)
            .catch(&ctx)
            .map_err(|e| format!("{e:?}"))?;

        let val: Value = ctx
            .eval(wrapper)
            .catch(&ctx)
            .map_err(|e| format_caught_error(&e))?;

        let out_str = if let Some(promise) = val.as_promise() {
            promise
                .finish::<String>()
                .catch(&ctx)
                .map_err(|e| format_caught_error(&e))?
        } else if let Some(s) = val.as_string() {
            s.to_string().catch(&ctx).map_err(|e| format!("{e:?}"))?
        } else {
            return Err("fetchUsage 必须返回数组或包含 metrics 的对象。".into());
        };
        Ok(out_str)
    });

    let captured_logs = logs.lock().map(|g| g.clone()).unwrap_or_default();
    let captured_retry = retry_after.lock().ok().and_then(|g| *g);
    let captured_status = failure_status.lock().ok().and_then(|g| *g);

    let raw_json = match eval_res {
        Ok(s) => s,
        Err(e) => {
            let msg = redact_secrets(&e, &input.secrets);
            return ScriptOutcome {
                result: Err(msg),
                retry_after_secs: captured_retry,
                logs: captured_logs,
                failure_status: captured_status,
            };
        }
    };

    if raw_json.len() > MAX_BODY_BYTES {
        return ScriptOutcome {
            result: Err("返回内容超过 1 MB。".into()),
            retry_after_secs: captured_retry,
            logs: captured_logs,
            failure_status: captured_status,
        };
    }

    let parsed_doc = match serde_json::from_str::<serde_json::Value>(&raw_json) {
        Ok(v) => v,
        Err(_) => {
            return ScriptOutcome {
                result: Err("fetchUsage 必须返回可序列化的数组或对象。".into()),
                retry_after_secs: captured_retry,
                logs: captured_logs,
                failure_status: captured_status,
            };
        }
    };

    let result = MetricParser::parse(&parsed_doc).map(|mut r| {
        r.plan = redact_secrets(&r.plan, &input.secrets);
        r.details = r
            .details
            .into_iter()
            .map(|(k, v)| (redact_secrets(&k, &input.secrets), redact_secrets(&v, &input.secrets)))
            .collect();
        for m in &mut r.metrics {
            m.label = redact_secrets(&m.label, &input.secrets);
            m.id = redact_secrets(&m.id, &input.secrets);
            m.value = redact_secrets(&m.value, &input.secrets);
            m.suffix = redact_secrets(&m.suffix, &input.secrets);
            m.note = redact_secrets(&m.note, &input.secrets);
            m.reset_text = redact_secrets(&m.reset_text, &input.secrets);
        }
        r.warnings = r
            .warnings
            .into_iter()
            .map(|w| redact_secrets(&w, &input.secrets))
            .collect();
        r
    });

    ScriptOutcome {
        result,
        retry_after_secs: captured_retry,
        logs: captured_logs,
        failure_status: captured_status,
    }
}

fn format_caught_error(err: &rquickjs::CaughtError<'_>) -> String {
    match err {
        rquickjs::CaughtError::Exception(exc) => exc
            .message()
            .unwrap_or_else(|| format!("{exc:?}")),
        rquickjs::CaughtError::Value(val) => {
            if let Some(obj) = val.as_object() {
                if let Ok(msg) = obj.get::<_, String>("message") {
                    if !msg.trim().is_empty() {
                        return msg;
                    }
                }
            }
            if let Some(s) = val.as_string() {
                if let Ok(txt) = s.to_string() {
                    return txt;
                }
            }
            format!("{val:?}")
        }
        rquickjs::CaughtError::Error(e) => format!("脚本执行失败: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_script_runs_promise_pick_memory_and_redacts_secrets() {
        let script = r#"
          async function fetchUsage(ctx) {
            ctx.log("secret=" + ctx.secrets.key);
            const r = await ctx.http.get("https://relay.example/api/log", {
              headers: { Authorization: "Bearer " + ctx.secrets.key },
              pick: { path: "data", fields: ["quota"] }
            });
            const picked = r.json();
            return {
              plan: "TestPlan " + ctx.secrets.key,
              scope: "key",
              metrics: [{ id: "q", kind: "balance", label: "密钥余额", amount: picked[0].quota, currency: "USD" }],
              memory: { count: (ctx.memory ? ctx.memory.count : 0) + 1 }
            };
          }
        "#;
        let input = ScriptInput {
            source: BrimSource::Custom,
            site: "https://relay.example".into(),
            script: script.into(),
            secrets: EntrySecrets {
                api_key: "sk-secret-9999".into(),
                ..Default::default()
            },
            memory: Some(r#"{"count":2}"#.into()),
            now_iso: "2026-12-09T12:00:00+08:00".into(),
            ..Default::default()
        };

        let out = run_script_with_transport(&input, |method, arg_json, _, _, _| {
            assert_eq!(method, "GET");
            let v: serde_json::Value = serde_json::from_str(arg_json).unwrap();
            let raw_body = r#"{"data":[{"quota":42.5,"secret":"ignore"}]}"#;
            let picked = pick_json_array(raw_body, &v["options"]["pick"]).unwrap();
            serde_json::to_string(&JsHttpReply {
                status: 200,
                headers: BTreeMap::new(),
                body: picked,
                error: String::new(),
            })
            .unwrap()
        });

        let res = out.result.expect("script succeeded");
        assert!(res.plan.contains("[密钥已隐藏]"));
        assert!(!res.plan.contains("sk-secret-9999"));
        assert_eq!(res.metrics[0].amount, Some(42.5));
        assert_eq!(res.memory.as_deref(), Some(r#"{"count":3}"#));
        assert!(out.logs[0].contains("[密钥已隐藏]"));
    }

    #[test]
    fn memory_exceeding_16kb_is_dropped_with_warning() {
        let script = r#"
          async function fetchUsage(ctx) {
            return {
              metrics: [{ id: "x", kind: "percent", label: "用量", percent: 12 }],
              memory: { big: "x".repeat(20000) }
            };
          }
        "#;
        let input = ScriptInput {
            source: BrimSource::Custom,
            script: script.into(),
            ..Default::default()
        };
        let out = run_script_with_transport(&input, |_, _, _, _, _| String::new());
        let res = out.result.unwrap();
        assert!(res.memory.is_none());
        assert!(res.warnings.iter().any(|w| w.contains("16 KB")));
    }

    #[test]
    fn newapi_embedded_script_computes_local_midnight_and_balance() {
        let input = ScriptInput {
            source: BrimSource::NewApi,
            site: "https://relay.example".into(),
            secrets: EntrySecrets {
                api_key: "sk-newapi-test".into(),
                ..Default::default()
            },
            now_iso: "2026-12-09T12:00:00+08:00".into(),
            ..Default::default()
        };
        let out = run_script_with_transport(&input, |_, arg_json, _, _, _| {
            let v: serde_json::Value = serde_json::from_str(arg_json).unwrap();
            let url = v["url"].as_str().unwrap();
            let body = if url.ends_with("/api/usage/token/") {
                r#"{"code":true,"data":{"object":"token_usage","unlimited_quota":false,"total_granted":1000000,"total_used":250000,"total_available":750000,"expires_at":0}}"#
            } else if url.ends_with("/api/status") {
                r#"{"success":true,"data":{"quota_display_type":"USD","quota_per_unit":500000}}"#
            } else {
                r#"{"success":false}"#
            };
            serde_json::to_string(&JsHttpReply {
                status: 200,
                headers: BTreeMap::new(),
                body: body.into(),
                error: String::new(),
            })
            .unwrap()
        });
        let res = out.result.expect("newapi script ok");
        assert_eq!(res.metrics[0].label, "密钥余额");
        assert_eq!(res.metrics[0].amount, Some(1.5));
        assert_eq!(res.metrics[0].total, Some(2.0));
    }
}
