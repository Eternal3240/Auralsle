//! BrimDeck `DeviceRoster`：多渠道设备去重与按来源可信度合并。
use super::state::{BatterySource, Device, DeviceKind};
use std::collections::HashMap;

/// 来源优先级：越小越优先（Phone Link > Apple Advert > UsbReceiver > Hid > Gaming > Gatt > Windows）。
pub(super) fn source_priority(source: BatterySource) -> u8 {
    match source {
        BatterySource::PhoneLink => 0,
        BatterySource::AppleAdvert => 1,
        BatterySource::UsbReceiver => 2,
        BatterySource::Hid => 3,
        BatterySource::Gaming => 4,
        BatterySource::Gatt => 5,
        BatterySource::Windows => 6,
    }
}

fn extract_mac(id: &str) -> Option<String> {
    let up = id.to_ascii_uppercase();
    for prefix in ["MAC:", "BT:"] {
        if let Some(rest) = up.strip_prefix(prefix) {
            let hex: String = rest
                .chars()
                .filter(|c| !matches!(c, ':' | '-'))
                .take(12)
                .collect();
            if hex.len() == 12 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(hex);
            }
        }
    }
    None
}

fn normalize_phone_name(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .replace(" 5g", "")
        .replace(" ultra", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
pub(super) struct Roster {
    phone_addresses: HashMap<String, String>,
}

impl Roster {
    /// 将基础蓝牙设备列表与 Phone Link、Apple 广播、手柄、Logitech HID++、标准 HID、厂商 HID 合并去重。
    pub(super) fn merge(&mut self, base: Vec<Device>, extras: Vec<Device>) -> Vec<Device> {
        let mut all = base;
        all.extend(extras);
        if all.is_empty() {
            return all;
        }

        // 记忆 Phone 地址以便 Phone Link 通过 Wi-Fi 汇报时也能保持相同设备标识
        for d in &all {
            if d.kind == DeviceKind::Phone && d.reading.as_ref().is_some_and(|r| r.source != BatterySource::PhoneLink) {
                if let Some(mac) = extract_mac(&d.id) {
                    self.phone_addresses.insert(normalize_phone_name(&d.name), mac);
                }
            }
        }

        // 把 Phone Link 设备关联到同手机的 MAC，从而替代重复的裸蓝牙条目
        for d in &mut all {
            if d.reading.as_ref().is_some_and(|r| r.source == BatterySource::PhoneLink) {
                let pkey = normalize_phone_name(&d.name);
                if let Some(mac) = self.phone_addresses.get(&pkey) {
                    d.id = format!("mac:{mac}");
                }
            }
        }

        // Union-Find 按明确身份分组：同 `mac:<12HEX>`、同 `id` 归为同一台物理设备
        let n = all.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut union = |a: usize, b: usize| {
            let ra = find(&mut parent, a);
            let rb = find(&mut parent, b);
            if ra != rb {
                parent[rb] = ra;
            }
        };

        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (idx, dev) in all.iter().enumerate() {
            let id_key = format!("id:{}", dev.id.to_ascii_lowercase());
            if let Some(&prev) = by_key.get(&id_key) {
                union(prev, idx);
            } else {
                by_key.insert(id_key, idx);
            }
            if let Some(mac) = extract_mac(&dev.id) {
                let mac_key = format!("mac:{mac}");
                if let Some(&prev) = by_key.get(&mac_key) {
                    union(prev, idx);
                } else {
                    by_key.insert(mac_key, idx);
                }
            }
        }

        // 同名蓝牙/Apple 设备如果都带有同型号 AirPods/Beats 且其中一个是 AppleAdvert（可能用 mac 或名义 key）
        let mut apple_names: HashMap<String, usize> = HashMap::new();
        for (idx, dev) in all.iter().enumerate() {
            if dev.reading.as_ref().is_some_and(|r| r.source == BatterySource::AppleAdvert) {
                apple_names.insert(dev.name.trim().to_ascii_lowercase(), idx);
            }
        }
        for (idx, dev) in all.iter().enumerate() {
            if dev.reading.as_ref().is_some_and(|r| r.source == BatterySource::Windows) {
                let k = dev.name.trim().to_ascii_lowercase();
                if let Some(&app_idx) = apple_names.get(&k) {
                    union(app_idx, idx);
                }
            }
        }

        // 跨传输去重：同一台设备在线 2.4GHz 与离线蓝牙条目同名且类型兼容时合并为在线条目
        let kinds_compatible = |a: DeviceKind, b: DeviceKind| -> bool {
            a == b
                || a == DeviceKind::Receiver24G
                || b == DeviceKind::Receiver24G
                || a == DeviceKind::Other
                || b == DeviceKind::Other
        };
        for i in 0..all.len() {
            if all[i].id.starts_with("mac:") || !all[i].connected {
                continue;
            }
            let ni = all[i].name.trim().to_ascii_lowercase();
            if ni.is_empty() {
                continue;
            }
            let ki = all[i].kind;
            for j in 0..all.len() {
                if i == j || !all[j].id.starts_with("mac:") || all[j].connected {
                    continue;
                }
                if all[j].name.trim().to_ascii_lowercase() == ni && kinds_compatible(ki, all[j].kind) {
                    union(i, j);
                }
            }
        }

        let mut groups: HashMap<usize, Vec<Device>> = HashMap::new();
        for (idx, dev) in all.into_iter().enumerate() {
            let root = find(&mut parent, idx);
            groups.entry(root).or_default().push(dev);
        }

        let mut out = Vec::with_capacity(groups.len());
        for (_root, mut grp) in groups {
            grp.sort_by_key(|d| {
                let has_pct = if d.battery.is_some_and(|v| v > 0) || !d.parts.is_empty() {
                    0u8
                } else if d.battery.is_some() {
                    1u8
                } else {
                    2u8
                };
                let prio = d
                    .reading
                    .as_ref()
                    .map(|r| source_priority(r.source))
                    .unwrap_or(7);
                (!d.connected, has_pct, prio)
            });

            let best = grp.remove(0);
            let stable_id = best
                .id
                .starts_with("mac:")
                .then(|| best.id.clone())
                .or_else(|| grp.iter().find_map(|d| d.id.starts_with("mac:").then(|| d.id.clone())))
                .unwrap_or_else(|| best.id.clone());
            let best_kind = if best.kind != DeviceKind::Other {
                best.kind
            } else {
                grp.iter()
                    .find(|d| d.kind != DeviceKind::Other)
                    .map(|d| d.kind)
                    .unwrap_or(DeviceKind::Other)
            };
            let known_charging: Option<bool> = best
                .reading
                .as_ref()
                .and_then(|r| r.charging)
                .or_else(|| {
                    grp.iter().find_map(|d| {
                        d.reading
                            .as_ref()
                            .and_then(|r| r.charging)
                            .or_else(|| d.charging_only.map(|c| c.0))
                    })
                });
            let any_charging = known_charging.unwrap_or(false)
                || grp.iter().any(|d| {
                    d.reading.as_ref().and_then(|r| r.charging).unwrap_or(false)
                        || d.charging_only.is_some_and(|c| c.0)
                });
            let mut merged = best;
            merged.id = stable_id;
            merged.kind = best_kind;
            if let Some(ref mut r) = merged.reading {
                if any_charging {
                    r.charging = Some(true);
                } else if r.charging.is_none() {
                    r.charging = known_charging;
                }
            }
            out.push(merged);
        }

        out.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bt::state::BatteryReading;
    use std::time::Instant;

    #[test]
    fn roster_prefers_apple_advert_over_windows_and_phone_link_over_bt_mac() {
        let now = Instant::now();
        let mut roster = Roster::default();
        let base = vec![
            Device {
                id: "mac:112233445566".into(),
                name: "AirPods Pro".into(),
                battery: Some(80),
                kind: DeviceKind::EarbudsStemTips,
                reading: Some(BatteryReading::new(80, BatterySource::Windows, now, None)),
                ..Default::default()
            },
            Device {
                id: "mac:AABBCCDDEEFF".into(),
                name: "Xiaomi 15".into(),
                battery: Some(72),
                kind: DeviceKind::Phone,
                reading: Some(BatteryReading::new(72, BatterySource::Windows, now, None)),
                ..Default::default()
            },
        ];
        let extras = vec![
            Device {
                id: "mac:112233445566".into(),
                name: "AirPods Pro 2".into(),
                battery: Some(90),
                kind: DeviceKind::EarbudsStemTips,
                parts: vec![("左耳".into(), Some(90), false), ("右耳".into(), Some(100), false), ("仓".into(), Some(70), true)],
                reading: Some(BatteryReading::new(90, BatterySource::AppleAdvert, now, Some(false))),
                ..Default::default()
            },
            Device {
                id: "phonelink:xiaomi 15".into(),
                name: "Xiaomi 15".into(),
                battery: Some(75),
                kind: DeviceKind::Phone,
                reading: Some(BatteryReading::new(75, BatterySource::PhoneLink, now, Some(true))),
                ..Default::default()
            },
        ];

        let merged = roster.merge(base, extras);
        assert_eq!(merged.len(), 2);
        let pods = merged.iter().find(|d| d.id == "mac:112233445566").unwrap();
        assert_eq!(pods.parts.len(), 3);
        assert_eq!(pods.reading.as_ref().unwrap().source, BatterySource::AppleAdvert);

        let phone = merged.iter().find(|d| d.id == "mac:AABBCCDDEEFF").unwrap();
        assert_eq!(phone.battery, Some(75));
        assert_eq!(phone.reading.as_ref().unwrap().source, BatterySource::PhoneLink);
    }

    #[test]
    fn roster_merges_online_24g_with_offline_bt_same_name() {
        let now = Instant::now();
        let mut roster = Roster::default();
        let base = vec![Device {
            id: "mac:112233445599".into(),
            name: "G3M PRO".into(),
            battery: None,
            kind: DeviceKind::Mouse,
            connected: false,
            ..Default::default()
        }];
        let extras = vec![Device {
            id: "hecate-g3m:320F:706E".into(),
            name: "G3M PRO".into(),
            battery: Some(82),
            kind: DeviceKind::Mouse,
            connected: true,
            reading: Some(BatteryReading::new(82, BatterySource::UsbReceiver, now, Some(false))),
            ..Default::default()
        }];
        let merged = roster.merge(base, extras);
        assert_eq!(merged.len(), 1);
        assert!(merged[0].connected);
        assert_eq!(merged[0].battery, Some(82));
    }
}
