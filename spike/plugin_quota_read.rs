//! 仅共享用户逐个授权的宿主额度快照。

use super::*;

#[derive(PartialEq)]
pub(super) struct Share {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) value: Value,
}

impl Share {
    fn from_account(account: &crate::quota::Account, state: &crate::quota_ui::State, active: bool) -> Self {
        let row = state.rows.get(&account.id);
        let snapshot = row.and_then(|row| row.as_ref().ok());
        let reason = if !active || !account.enabled { Some("paused") }
            else if row.is_some_and(|row| row.is_err()) { Some("unavailable") }
            else if snapshot.is_none() { Some("pending") }
            else if state.stale.contains_key(&account.id) { Some("stale") }
            else { None };
        let name = if account.alias.trim().is_empty() { account.provider.display_name() }
            else { account.alias.as_str() }.chars().take(80).collect::<String>();
        let safe_snapshot = snapshot.map(|snapshot| {
            json!({
                "plan": snapshot.plan.chars().take(80).collect::<String>(),
                "windows": snapshot.windows.iter().take(32).collect::<Vec<_>>(),
                "extra": snapshot.extra.iter().take(32).collect::<Vec<_>>(),
                "at": snapshot.at,
                "relay": snapshot.relay.as_ref().map(|relay| json!({
                    "amounts": relay.amounts.iter().take(32).collect::<Vec<_>>(),
                    "expiresAt": relay.expires_at,
                })),
            })
        });
        let value = json!({
            "name": name, "provider": account.provider.name(), "snapshot": safe_snapshot,
            "stale": reason.is_some(), "reason": reason,
        });
        Self { id: account.id.clone(), name, value }
    }

    fn brim_provider_name(source: crate::quota_brim::BrimSource) -> &'static str {
        use crate::quota_brim::BrimSource;
        match source {
            BrimSource::Kimi | BrimSource::KimiApi | BrimSource::KimiPlatform => "Kimi",
            BrimSource::GlmChina | BrimSource::GlmGlobal => "GLM",
            BrimSource::WorkBuddy | BrimSource::WorkBuddyAi => "WorkBuddy",
            BrimSource::Custom => "自定义查询",
            _ => source.name(),
        }
    }

    fn from_brim_entry(
        entry: &crate::quota_brim::BrimEntry,
        state: &crate::quota_ui::State,
        active: bool,
    ) -> Self {
        use crate::quota_brim::{BrimSource, MetricKind};
        let brim = &state.brim;
        let snapshot = brim.snapshots.get(&entry.id);
        let has_err = brim.errors.contains_key(&entry.id);
        let reason = if !active || !entry.enabled {
            Some("paused")
        } else if snapshot.is_none() && has_err {
            Some("unavailable")
        } else if snapshot.is_none() {
            Some("pending")
        } else if has_err || snapshot.is_some_and(|s| s.is_stale) {
            Some("stale")
        } else {
            None
        };
        let name = if entry.alias.trim().is_empty() {
            entry.source.name().to_owned()
        } else {
            entry.alias.clone()
        }
        .chars()
        .take(80)
        .collect::<String>();
        let safe_snapshot = snapshot.map(|snap| {
            let mut windows = Vec::new();
            let mut extra = Vec::new();
            let mut amounts = Vec::new();
            let mut expires_at: Option<i64> = None;
            let mut ag_groups: Vec<(String, Vec<Value>)> = Vec::new();
            for m in snap.metrics.iter().take(32) {
                if let Some(exp) = m.expires_at {
                    expires_at = Some(expires_at.map_or(exp, |cur| cur.min(exp)));
                }
                match m.kind {
                    MetricKind::Balance | MetricKind::Spend => {
                        let unit = if !m.currency.is_empty() {
                            m.currency.as_str()
                        } else if !m.unit.is_empty() {
                            m.unit.as_str()
                        } else {
                            "USD"
                        };
                        let remaining = (m.kind == MetricKind::Balance).then_some(m.amount).flatten();
                        let used = (m.kind == MetricKind::Spend).then_some(m.amount).flatten();
                        amounts.push(json!({
                            "scope": "Unknown",
                            "label": m.label,
                            "unit": unit,
                            "remaining": remaining,
                            "limit": m.total,
                            "used": used,
                            "unlimited": m.unlimited,
                        }));
                    }
                    MetricKind::Percent | MetricKind::Count => {
                        let used_pct = m.used_percent().unwrap_or(0.0);
                        let remaining_pct = (100.0 - used_pct).clamp(0.0, 100.0);
                        let seconds = m.window.filter(|&w| w > 0).map(|w| i64::from(w) * 60);
                        let amount = if m.kind == MetricKind::Count {
                            m.total.filter(|&t| t > 0.0).map(|total| {
                                json!({ "remaining": m.count_left(), "limit": total })
                            })
                        } else {
                            None
                        };
                        let win_json = json!({
                            "label": m.label,
                            "seconds": seconds,
                            "remaining": remaining_pct,
                            "reset": m.reset_at,
                            "amount": amount,
                        });
                        if windows.len() < 4 || m.window.is_some() {
                            windows.push(win_json);
                        } else {
                            extra.push(win_json);
                        }
                        if snap.source == BrimSource::Antigravity {
                            let group_name = m
                                .label
                                .split(" · ")
                                .next()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("Antigravity");
                            let ag_win = json!({
                                "id": m.id,
                                "label": m.label,
                                "seconds": seconds,
                                "reset": m.reset_at,
                                "remaining_pct": remaining_pct,
                                "remaining_amount": Value::Null,
                                "disabled": false,
                            });
                            if let Some((_, list)) = ag_groups.iter_mut().find(|(g, _)| g == group_name) {
                                list.push(ag_win);
                            } else {
                                ag_groups.push((group_name.to_owned(), vec![ag_win]));
                            }
                        }
                    }
                    MetricKind::Text => {}
                }
            }
            let relay = if !amounts.is_empty() || expires_at.is_some() {
                Some(json!({ "amounts": amounts, "expiresAt": expires_at }))
            } else {
                None
            };
            let mut value = json!({
                "plan": snap.plan.chars().take(80).collect::<String>(),
                "windows": windows,
                "extra": extra,
                "at": snap.fetched_at,
                "relay": relay,
            });
            if !ag_groups.is_empty() {
                let groups: Vec<_> = ag_groups
                    .into_iter()
                    .map(|(gname, wins)| {
                        let gid = gname.to_ascii_lowercase().replace(' ', "_");
                        json!({ "id": gid, "name": gname, "windows": wins })
                    })
                    .collect();
                value["groups"] = json!(groups);
            }
            value
        });
        let value = json!({
            "name": name,
            "provider": Self::brim_provider_name(entry.source),
            "snapshot": safe_snapshot,
            "stale": reason.is_some(),
            "reason": reason,
        });
        Self { id: entry.id.clone(), name, value }
    }
}

impl LocalPlugins {
    pub(crate) fn update_quota_shares(&mut self, state: &crate::quota_ui::State, active: bool) {
        if self.quota_shares_updated.is_some_and(|(at, was_active)| was_active == active && at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.quota_shares_updated = Some((Instant::now(), active));
        if !self.records.values().any(|record| record.package.as_ref()
            .is_some_and(|package| package.manifest.has_capability("quota.read")))
        {
            self.quota_accounts.clear();
            return;
        }
        let mut shares: Vec<_> = state.config.accounts.iter().map(|account| Share::from_account(account, state, active)).collect();
        for entry in &state.brim.config.entries {
            if !shares.iter().any(|existing| existing.id == entry.id) {
                shares.push(Share::from_brim_entry(entry, state, active));
            }
        }
        if shares != self.quota_accounts {
            self.next.retain(|id, _| self.records.get(id).is_none_or(|record| record.quota_accounts.is_empty()));
            self.quota_accounts = shares;
        }
    }

    pub(super) fn shared_quota(&self, record: &Record) -> Option<Vec<Value>> {
        record.package.as_ref()?.manifest.has_capability("quota.read").then(|| {
            self.quota_accounts.iter().filter(|share| record.quota_accounts.contains(&share.id))
                .map(|share| share.value.clone()).collect()
        })
    }

    pub(super) fn set_quota_share(&mut self, plugin: &str, account: &str, allow: bool) -> Result<()> {
        let mut record = self.installed(plugin)?;
        if !record.package.as_ref().unwrap().manifest.has_capability("quota.read")
            || allow && !self.quota_accounts.iter().any(|share| share.id == account)
        {
            return Err(fail("请核对插件能力与 AI 额度账号"));
        }
        let changed = if allow { record.quota_accounts.insert(account.to_owned()) }
            else { record.quota_accounts.remove(account) };
        if changed {
            self.put(plugin, record)?;
            self.forget_view(plugin);
        }
        Ok(())
    }

    pub(crate) fn revoke_removed_quota_account(&mut self, account: &str) {
        self.quota_accounts.retain(|share| share.id != account);
        let grants: Vec<_> = self.records.iter().filter(|(_, record)| record.quota_accounts.contains(account))
            .map(|(id, _)| id.clone()).collect();
        for plugin in grants {
            if let Err(error) = self.set_quota_share(&plugin, account, false) {
                self.notice = error.to_string();
            }
        }
    }
}

#[cfg(test)]
#[test]
fn quota_share_contains_only_safe_snapshot_fields_when_paused() {
    use crate::quota::{Account, Provider, Snapshot};
    let account = Account { id: "internal-id".into(), provider: Provider::NewApi, alias: "自己的账号".into(),
        source: "private-path".into(), slot: Some("internal-slot".into()), enabled: true, pinned: false };
    let mut state = crate::quota_ui::State::default();
    state.rows.insert(account.id.clone(), Ok(Snapshot { at: 42, plan: "测试套餐".into(), ..Default::default() }));
    state.stale.insert(account.id.clone(), "private failure detail".into());
    let share = Share::from_account(&account, &state, false);
    assert_eq!(share.value, json!({
        "name":"自己的账号","provider":"New API","stale":true,"reason":"paused",
        "snapshot":{"plan":"测试套餐","windows":[],"extra":[],"at":42,"relay":null}
    }));
}

#[cfg(test)]
#[test]
fn quota_share_bridges_brim_entries_and_antigravity_groups() {
    use crate::quota_brim::{BrimEntry, BrimSource, ProviderResult, ProviderSnapshot, UsageMetric};
    let mut entry = BrimEntry::new(BrimSource::Antigravity);
    entry.id = "ag-brim".into();
    let mut m1 = UsageMetric::percent("g5", "Gemini · 5 小时", 25.0);
    m1.window = Some(300);
    m1.reset_at = Some(1_900_000_000);
    let mut m2 = UsageMetric::percent("c5", "Claude · 5 小时", 40.0);
    m2.window = Some(300);
    let mut state = crate::quota_ui::State::default();
    state.brim.config.entries.push(entry.clone());
    state.brim.snapshots.insert(
        entry.id.clone(),
        ProviderSnapshot::from_result(
            &entry.id,
            BrimSource::Antigravity,
            ProviderResult {
                plan: "Pro".into(),
                metrics: vec![m1, m2],
                ..Default::default()
            },
            1_800_000_000,
            true,
            false,
        ),
    );
    let share = Share::from_brim_entry(&entry, &state, true);
    assert_eq!(share.value["provider"], "Antigravity");
    assert_eq!(share.value["stale"], false);
    assert_eq!(share.value["snapshot"]["windows"][0]["remaining"], 75.0);
    assert_eq!(share.value["snapshot"]["windows"][0]["seconds"], 18000);
    assert_eq!(share.value["snapshot"]["groups"][0]["name"], "Gemini");
    assert_eq!(share.value["snapshot"]["groups"][1]["name"], "Claude");
    assert_eq!(share.value["snapshot"]["groups"][1]["windows"][0]["remaining_pct"], 60.0);
}
