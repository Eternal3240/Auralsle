//! BrimDeck 配额后台调度服务：去重队列、429 退避、`UsageLastSeen` 防抖持久化、测试连接诊断与浏览器登录轮询。

use crate::quota_brim::catalog::BrimSource;
use crate::quota_brim::metrics::{
    ComputedRing, ProviderSnapshot, QuotaRing, UsageLastSeen, now_epoch_secs,
};
use crate::quota_brim::pricing::PricingTable;
use crate::quota_brim::providers::auth::{AuthFlowHandle, AuthProgress, start_browser_auth};
use crate::quota_brim::providers::fetch_entry;
use crate::quota_brim::usage::{LocalUsageSummary, scan_local_usage};
use crate::quota_brim::vault::{
    BrimEntry, BrimQuotaConfig, EntrySecrets, discover_local_sources, load_secrets,
    load_shared_session, remove_secrets, save_secrets,
};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct TestFeedback {
    pub ok: bool,
    pub summary: String,
    pub elapsed_secs: f64,
    pub logs: Vec<String>,
}

pub struct ActiveAuthFlow {
    pub status: String,
    pub device_code: Option<String>,
    pub done: bool,
    pub failed: bool,
    pub handle: AuthFlowHandle,
}

struct FetchJob {
    request_key: String,
    target_ids: Vec<String>,
    entry: BrimEntry,
    secrets: EntrySecrets,
    is_test: bool,
}

struct FetchDone {
    target_ids: Vec<String>,
    source: BrimSource,
    is_test: bool,
    elapsed_secs: f64,
    outcome: crate::quota_brim::providers::FetchOutcome,
}

pub struct BrimQuotaState {
    pub config: BrimQuotaConfig,
    pub snapshots: HashMap<String, ProviderSnapshot>,
    pub errors: HashMap<String, String>,
    pub busy: HashSet<String>,
    pub testing: HashSet<String>,
    pub backoff_until: HashMap<String, i64>,
    pub test_results: HashMap<String, TestFeedback>,
    pub auth_flows: HashMap<BrimSource, ActiveAuthFlow>,
    pub secret_drafts: HashMap<String, EntrySecrets>,
    pub add_picker_open: bool,
    pub add_search: String,
    pub expanded_entry: Option<String>,
    pub note: String,
    pub local_usage: HashMap<BrimSource, LocalUsageSummary>,
    pub quota_pages: HashMap<String, usize>,
    /// `(entry_id, days 1|7, show_chart)`：点击「今日 / 七日」明细时在原分区内展开模型用量或趋势图。
    pub detail_view: Option<(String, u8, bool)>,
    last_refresh_at: Option<Instant>,
    last_usage_scan_at: Option<Instant>,
    usage_scan_busy: bool,
    last_seen_saved_hash: Option<[u8; 32]>,
    last_seen_saved_at: i64,
    job_tx: Option<mpsc::Sender<FetchJob>>,
    done_rx: Option<mpsc::Receiver<FetchDone>>,
    usage_tx: Option<mpsc::Sender<Vec<BrimSource>>>,
    usage_rx: Option<mpsc::Receiver<HashMap<BrimSource, LocalUsageSummary>>>,
}

impl Default for BrimQuotaState {
    fn default() -> Self {
        Self::default_empty()
    }
}

impl BrimQuotaState {
    pub fn default_empty() -> Self {
        Self {
            config: BrimQuotaConfig::default(),
            snapshots: HashMap::new(),
            errors: HashMap::new(),
            busy: HashSet::new(),
            testing: HashSet::new(),
            backoff_until: HashMap::new(),
            test_results: HashMap::new(),
            auth_flows: HashMap::new(),
            secret_drafts: HashMap::new(),
            add_picker_open: false,
            add_search: String::new(),
            expanded_entry: None,
            note: String::new(),
            local_usage: HashMap::new(),
            quota_pages: HashMap::new(),
            detail_view: None,
            last_refresh_at: None,
            last_usage_scan_at: None,
            usage_scan_busy: false,
            last_seen_saved_hash: None,
            last_seen_saved_at: 0,
            job_tx: None,
            done_rx: None,
            usage_tx: None,
            usage_rx: None,
        }
    }

    pub fn load() -> Self {
        let cfg_dir = crate::model::config_dir();
        let config = BrimQuotaConfig::load_or_migrate(&cfg_dir);
        let active_ids: HashSet<String> = config
            .entries
            .iter()
            .filter(|e| e.enabled)
            .map(|e| e.id.clone())
            .collect();
        let last_seen_path = cfg_dir.join(UsageLastSeen::FILE_NAME);
        let snapshots =
            UsageLastSeen::load_from_path(&last_seen_path, now_epoch_secs(), &active_ids);

        let (job_tx, job_rx) = mpsc::channel::<FetchJob>();
        let (done_tx, done_rx) = mpsc::channel::<FetchDone>();
        std::thread::Builder::new()
            .name("brim-quota-worker".into())
            .spawn(move || worker_loop(job_rx, done_tx))
            .ok();

        let (usage_tx, usage_job_rx) = mpsc::channel::<Vec<BrimSource>>();
        let (usage_done_tx, usage_rx) = mpsc::channel::<HashMap<BrimSource, LocalUsageSummary>>();
        let cfg_dir_u = cfg_dir.clone();
        std::thread::Builder::new()
            .name("brim-usage-scanner".into())
            .spawn(move || {
                let mut pricing = PricingTable::load_with_cache(&cfg_dir_u);
                let mut last_catalog_sync = 0i64;
                while let Ok(srcs) = usage_job_rx.recv() {
                    let mut latest = srcs;
                    while let Ok(more) = usage_job_rx.try_recv() {
                        latest = more;
                    }
                    let now_s = now_epoch_secs();
                    if now_s.saturating_sub(last_catalog_sync) >= 3600 {
                        last_catalog_sync = now_s;
                        if PricingTable::refresh_openrouter_catalog_if_stale(&cfg_dir_u) {
                            pricing = PricingTable::load_with_cache(&cfg_dir_u);
                        }
                    }
                    let out = scan_local_usage(&latest, &pricing, now_s);
                    let _ = usage_done_tx.send(out);
                }
            })
            .ok();

        let mut state = Self {
            config,
            snapshots,
            errors: HashMap::new(),
            busy: HashSet::new(),
            testing: HashSet::new(),
            backoff_until: HashMap::new(),
            test_results: HashMap::new(),
            auth_flows: HashMap::new(),
            secret_drafts: HashMap::new(),
            add_picker_open: false,
            add_search: String::new(),
            expanded_entry: None,
            note: String::new(),
            local_usage: HashMap::new(),
            quota_pages: HashMap::new(),
            detail_view: None,
            last_refresh_at: None,
            last_usage_scan_at: None,
            usage_scan_busy: false,
            last_seen_saved_hash: None,
            last_seen_saved_at: 0,
            job_tx: Some(job_tx),
            done_rx: Some(done_rx),
            usage_tx: Some(usage_tx),
            usage_rx: Some(usage_rx),
        };
        if state.config.enabled && !state.config.entries.is_empty() {
            state.trigger_refresh();
            state.trigger_usage_scan(true);
        }
        state
    }

    pub fn trigger_usage_scan(&mut self, force: bool) {
        if self.usage_scan_busy || !self.config.enabled {
            return;
        }
        if !force
            && self
                .last_usage_scan_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        let sources: Vec<BrimSource> = self
            .config
            .entries
            .iter()
            .filter(|e| e.enabled)
            .map(|e| e.source)
            .collect();
        if sources.is_empty() {
            return;
        }
        if let Some(tx) = &self.usage_tx {
            self.usage_scan_busy = true;
            self.last_usage_scan_at = Some(Instant::now());
            let _ = tx.send(sources);
        }
    }

    pub fn enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn entry_secrets(&mut self, entry: &BrimEntry) -> EntrySecrets {
        if let Some(d) = self.secret_drafts.get(&entry.id) {
            return d.clone();
        }
        let loaded = load_secrets(&entry.id, entry.source);
        self.secret_drafts.insert(entry.id.clone(), loaded.clone());
        loaded
    }

    pub fn save_entry_secrets(&mut self, id: &str, secrets: EntrySecrets) -> Result<(), String> {
        save_secrets(id, &secrets)?;
        self.secret_drafts.insert(id.to_owned(), secrets);
        if let Some(entry) = self.config.entries.iter_mut().find(|e| e.id == id) {
            entry.secret_revision = entry.secret_revision.wrapping_add(1);
        }
        self.save_config();
        Ok(())
    }

    pub fn save_config(&self) {
        if cfg!(test) {
            return;
        }
        let cfg = self.config.clone();
        std::thread::spawn(move || {
            let _ = cfg.save_to_dir(&crate::model::config_dir());
        });
    }

    pub fn trigger_refresh(&mut self) {
        if !self.config.enabled {
            return;
        }
        let now = now_epoch_secs();
        let mut groups: HashMap<String, (Vec<String>, BrimEntry, EntrySecrets)> = HashMap::new();
        for entry in &self.config.entries {
            if !entry.enabled || self.busy.contains(&entry.id) {
                continue;
            }
            if self
                .backoff_until
                .get(&entry.id)
                .is_some_and(|&until| now < until)
            {
                continue;
            }
            let secrets = self
                .secret_drafts
                .get(&entry.id)
                .cloned()
                .unwrap_or_else(|| load_secrets(&entry.id, entry.source));
            let rkey = entry.request_key(&secrets);
            groups
                .entry(rkey)
                .and_modify(|(ids, _, _)| ids.push(entry.id.clone()))
                .or_insert_with(|| (vec![entry.id.clone()], entry.clone(), secrets));
        }

        let Some(tx) = &self.job_tx else {
            return;
        };
        for (rkey, (target_ids, entry, secrets)) in groups {
            for id in &target_ids {
                self.busy.insert(id.clone());
            }
            let _ = tx.send(FetchJob {
                request_key: rkey,
                target_ids,
                entry,
                secrets,
                is_test: false,
            });
        }
        self.last_refresh_at = Some(Instant::now());
        self.trigger_usage_scan(true);
    }

    pub fn trigger_entry_refresh(&mut self, entry_id: &str) {
        self.backoff_until.remove(entry_id);
        let Some(entry) = self
            .config
            .entries
            .iter()
            .find(|e| e.id == entry_id)
            .cloned()
        else {
            return;
        };
        let secrets = self
            .secret_drafts
            .get(entry_id)
            .cloned()
            .unwrap_or_else(|| load_secrets(entry_id, entry.source));
        let Some(tx) = &self.job_tx else {
            return;
        };
        self.busy.insert(entry_id.to_owned());
        let _ = tx.send(FetchJob {
            request_key: entry.request_key(&secrets),
            target_ids: vec![entry_id.to_owned()],
            entry,
            secrets,
            is_test: false,
        });
    }

    pub fn test_connection(&mut self, entry_id: &str) {
        let Some(entry) = self
            .config
            .entries
            .iter()
            .find(|e| e.id == entry_id)
            .cloned()
        else {
            return;
        };
        let secrets = self
            .secret_drafts
            .get(entry_id)
            .cloned()
            .unwrap_or_else(|| load_secrets(entry_id, entry.source));
        let Some(tx) = &self.job_tx else {
            return;
        };
        self.testing.insert(entry_id.to_owned());
        let _ = tx.send(FetchJob {
            request_key: entry.request_key(&secrets),
            target_ids: vec![entry_id.to_owned()],
            entry,
            secrets,
            is_test: true,
        });
    }

    pub fn start_auth(&mut self, source: BrimSource) {
        if let Some(prev) = self.auth_flows.remove(&source) {
            prev.handle
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let handle = start_browser_auth(source);
        self.auth_flows.insert(
            source,
            ActiveAuthFlow {
                status: format!("正在启动 {} 登录…", source.name()),
                device_code: None,
                done: false,
                failed: false,
                handle,
            },
        );
    }

    pub fn cancel_auth(&mut self, source: BrimSource) {
        if let Some(flow) = self.auth_flows.remove(&source) {
            flow.handle
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn add_entry(&mut self, source: BrimSource) -> String {
        let mut entry = BrimEntry::new(source);
        let same_count = self
            .config
            .entries
            .iter()
            .filter(|e| e.source == source)
            .count();
        if same_count > 0 {
            entry.alias = format!("{} · 账号 {}", source.name(), same_count + 1);
            entry.pinned = false;
        }
        let id = entry.id.clone();
        self.config.selected = id.clone();
        self.expanded_entry = Some(id.clone());
        self.config.entries.push(entry);
        self.save_config();
        if source.is_automatic() {
            self.trigger_entry_refresh(&id);
        }
        id
    }

    pub fn remove_entry(&mut self, entry_id: &str) {
        self.config.entries.retain(|e| e.id != entry_id);
        self.snapshots.remove(entry_id);
        self.errors.remove(entry_id);
        self.busy.remove(entry_id);
        self.testing.remove(entry_id);
        self.test_results.remove(entry_id);
        self.secret_drafts.remove(entry_id);
        if self.expanded_entry.as_deref() == Some(entry_id) {
            self.expanded_entry = None;
        }
        if self.config.selected == entry_id {
            self.config.selected = self
                .config
                .entries
                .first()
                .map(|e| e.id.clone())
                .unwrap_or_default();
        }
        remove_secrets(entry_id);
        self.save_config();
    }

    pub fn discover_and_merge(&mut self) -> usize {
        let detected = discover_local_sources();
        let mut added = 0;
        for src in detected {
            if !self.config.entries.iter().any(|e| e.source == src) {
                self.add_entry(src);
                added += 1;
            }
        }
        if added > 0 {
            self.save_config();
            self.trigger_refresh();
        }
        self.note = if added > 0 {
            format!("已扫描并添加 {added} 个本机 AI 工具额度源")
        } else {
            "未发现新的本机 AI 工具配置".into()
        };
        added
    }

    pub fn is_browser_signed_in(&self, entry: &BrimEntry) -> bool {
        if let Some(d) = self.secret_drafts.get(&entry.id) {
            if !d.session.trim().is_empty() {
                return true;
            }
        }
        load_shared_session(entry.source).is_some()
    }

    pub fn tick(&mut self, quota_module_on: bool) {
        // 1. Drain completed background fetches
        let mut completed = Vec::new();
        if let Some(rx) = &self.done_rx {
            while let Ok(item) = rx.try_recv() {
                completed.push(item);
            }
        }
        let now = now_epoch_secs();
        let mut any_live_update = false;
        let mut config_dirty = false;

        for item in completed {
            for id in &item.target_ids {
                self.busy.remove(id);
                self.testing.remove(id);
            }
            if let Some(wait) = item.outcome.retry_after_secs {
                for id in &item.target_ids {
                    self.backoff_until.insert(id.clone(), now + wait as i64);
                }
            }
            if let Some(ref mem) = item.outcome.updated_memory {
                for id in &item.target_ids {
                    if let Some(e) = self.config.entries.iter_mut().find(|x| &x.id == id) {
                        if e.memory.as_deref() != Some(mem.as_str()) {
                            e.memory = Some(mem.clone());
                            config_dirty = true;
                        }
                    }
                }
            }
            if let Some(ref updated_sess) = item.outcome.updated_session {
                if item.source.needs_browser_signin() {
                    let _ = crate::quota_brim::vault::save_shared_session(
                        item.source,
                        updated_sess,
                    );
                }
            }

            match item.outcome.result {
                Ok(res) => {
                    any_live_update = true;
                    let summary_txt = format!(
                        "已连接（{} 项指标，{:.2}s）",
                        res.metrics.len(),
                        item.elapsed_secs
                    );
                    for id in &item.target_ids {
                        self.errors.remove(id);
                        let snap = ProviderSnapshot::from_result(
                            id,
                            item.source,
                            res.clone(),
                            now,
                            item.outcome.local_quota_used,
                            item.outcome.antigravity_cli_used,
                        );
                        self.snapshots.insert(id.clone(), snap);
                        if item.is_test {
                            self.test_results.insert(
                                id.clone(),
                                TestFeedback {
                                    ok: true,
                                    summary: summary_txt.clone(),
                                    elapsed_secs: item.elapsed_secs,
                                    logs: item.outcome.logs.clone(),
                                },
                            );
                        }
                    }
                }
                Err(err) => {
                    for id in &item.target_ids {
                        self.errors.insert(id.clone(), err.clone());
                        if let Some(snap) = self.snapshots.get_mut(id) {
                            snap.live_quota = false;
                            snap.is_stale = !snap.metrics.is_empty();
                            snap.status_label = "暂不可用".into();
                            snap.status = err.clone();
                        }
                        if item.is_test {
                            self.test_results.insert(
                                id.clone(),
                                TestFeedback {
                                    ok: false,
                                    summary: format!("{err}（{:.2}s）", item.elapsed_secs),
                                    elapsed_secs: item.elapsed_secs,
                                    logs: item.outcome.logs.clone(),
                                },
                            );
                        }
                    }
                }
            }
        }

        if config_dirty {
            self.save_config();
        }
        if any_live_update && !cfg!(test) {
            let h = UsageLastSeen::hash_entries(&self.snapshots);
            let should_write = self.last_seen_saved_hash != Some(h)
                || (now - self.last_seen_saved_at) >= UsageLastSeen::REWRITE_AFTER_SECS;
            if should_write {
                let path = crate::model::config_dir().join(UsageLastSeen::FILE_NAME);
                let _ = UsageLastSeen::save_to_path(&path, &self.snapshots, now);
                self.last_seen_saved_hash = Some(h);
                self.last_seen_saved_at = now;
            }
        }

        // 1b. Drain local token/cost usage scan results
        if let Some(rx) = &self.usage_rx {
            while let Ok(scanned) = rx.try_recv() {
                self.local_usage = scanned;
                self.usage_scan_busy = false;
            }
        }

        // 2. Poll browser OAuth flows
        let mut finished_auth = Vec::new();
        for (&src, flow) in &mut self.auth_flows {
            while let Ok(prog) = flow.handle.rx.try_recv() {
                match prog {
                    AuthProgress::Waiting {
                        message,
                        device_code,
                    } => {
                        flow.status = message;
                        if device_code.is_some() {
                            flow.device_code = device_code;
                        }
                    }
                    AuthProgress::Success(msg) => {
                        flow.status = msg;
                        flow.device_code = None;
                        flow.done = true;
                        flow.failed = false;
                        finished_auth.push(src);
                    }
                    AuthProgress::Failed(err) => {
                        flow.status = err;
                        flow.device_code = None;
                        flow.done = true;
                        flow.failed = true;
                    }
                }
            }
        }
        for src in finished_auth {
            let ids: Vec<String> = self
                .config
                .entries
                .iter()
                .filter(|e| e.source == src)
                .map(|e| e.id.clone())
                .collect();
            for id in ids {
                self.secret_drafts.remove(&id);
                self.trigger_entry_refresh(&id);
            }
        }

        // 3. Periodic refresh timer
        if quota_module_on && self.config.enabled && !self.config.entries.is_empty() {
            let interval = Duration::from_secs(self.config.refresh_interval_secs.max(30));
            let due = self
                .last_refresh_at
                .is_none_or(|t| t.elapsed() >= interval);
            if due {
                self.trigger_refresh();
            }
        }
    }

    pub fn ring_for(&self, entry: &BrimEntry, brand: eframe::egui::Color32) -> ComputedRing {
        let now = now_epoch_secs();
        let owned_wait;
        let snap = match self.snapshots.get(&entry.id) {
            Some(s) => s,
            None => {
                owned_wait = ProviderSnapshot::waiting(&entry.id, entry.source);
                &owned_wait
            }
        };
        QuotaRing::compute(
            snap,
            self.config.ring_style,
            &entry.ring_quotas,
            &entry.single_ring_quota,
            &entry.quota_targets,
            entry.balance_target,
            self.config.ring_remaining,
            brand,
            now,
        )
    }

    pub fn pinned_bar_indices(&self) -> Vec<usize> {
        let mut seen = HashSet::new();
        self.config
            .pinned_indices()
            .into_iter()
            .filter(|&i| seen.insert(self.config.entries[i].source))
            .collect()
    }
}

fn worker_loop(rx: mpsc::Receiver<FetchJob>, tx: mpsc::Sender<FetchDone>) {
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        while let Ok(more) = rx.try_recv() {
            if !batch.iter().any(|b| {
                b.request_key == more.request_key && b.is_test == more.is_test
            }) {
                batch.push(more);
            }
        }
        std::thread::scope(|s| {
            for job in batch {
                let tx_c = tx.clone();
                s.spawn(move || {
                    let t0 = Instant::now();
                    let outcome = fetch_entry(&job.entry, &job.secrets, None);
                    let elapsed_secs = t0.elapsed().as_secs_f64();
                    let _ = tx_c.send(FetchDone {
                        target_ids: job.target_ids,
                        source: job.entry.source,
                        is_test: job.is_test,
                        elapsed_secs,
                        outcome,
                    });
                });
            }
        });
    }
}
