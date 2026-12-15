//! BrimDeck 全套 AI 额度体系的原生 Rust 移植。
//!
//! 覆盖 BrimDeck 全部 40 个配额来源（25 个自动/桌面/浏览器登录来源 + 15 个手动/API/AK-SK/脚本/自定义来源）、
//! DPAPI `SecretVault` 密钥托管、`rquickjs` 嵌入式脚本沙盒、多层同心圆配额环 (`QuotaRing`)、
//! 启动回填缓存 (`UsageLastSeen`) 与后台轮询服务。

pub mod catalog;
pub mod metrics;
pub mod pricing;
pub mod providers;
pub mod script;
pub mod service;
pub mod ui;
pub mod usage;
pub mod vault;

pub use catalog::{BrimSource, SourceGroup};
pub use metrics::{
    ComputedRing, CreditPeriod, MetricKind, ProviderResult, ProviderSnapshot, QuotaRing,
    QuotaRingStyle, RingArc, UsageLastSeen, UsageMetric,
};
pub use service::BrimQuotaState;
pub use vault::{BrimEntry, BrimQuotaConfig, EntrySecrets};
