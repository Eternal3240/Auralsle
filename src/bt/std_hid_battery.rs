//! 标准 HID 电量 Usage（0x06/0x20, 0x0D/0x3B, 0x85/0x64..0x66, 0x85/0x44 充电）与 Apple Magic Trackpad/Mouse/Keyboard (`0x90`)。
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use super::usb_hid::{enumerate_hid_paths, parent_bluetooth_address, parse_ids, query_hid_info, HidInfo};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

pub(super) const APPLE_BT_VENDOR: u16 = 0x004C;
pub(super) const APPLE_USB_VENDOR: u16 = 0x05AC;
const APPLE_MAGIC_REPORT: u8 = 0x90;
const APPLE_EXTERNAL_POWER: u8 = 0x02;

struct MagicModel {
    product: u16,
    name: &'static str,
    kind: DeviceKind,
}

const MAGIC_MODELS: &[MagicModel] = &[
    MagicModel { product: 0x0265, name: "Magic Trackpad", kind: DeviceKind::Trackpad },
    MagicModel { product: 0x0324, name: "Magic Trackpad", kind: DeviceKind::Trackpad },
    MagicModel { product: 0x0269, name: "Magic Mouse", kind: DeviceKind::Mouse },
    MagicModel { product: 0x0323, name: "Magic Mouse", kind: DeviceKind::Mouse },
    MagicModel { product: 0x0267, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x026C, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x029C, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x029A, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x029F, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x0320, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x0321, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
    MagicModel { product: 0x0322, name: "Magic Keyboard", kind: DeviceKind::Keyboard },
];

pub(super) fn find_apple_magic(vendor: u16, product: u16) -> Option<(&'static str, DeviceKind)> {
    if vendor != APPLE_BT_VENDOR && vendor != APPLE_USB_VENDOR {
        return None;
    }
    MAGIC_MODELS
        .iter()
        .find(|m| m.product == product)
        .map(|m| (m.name, m.kind))
}

pub(super) fn parse_apple_magic_report(report: &[u8]) -> Option<(u8, bool)> {
    if report.len() < 3 || report[0] != APPLE_MAGIC_REPORT || report[2] > 100 {
        return None;
    }
    Some((report[2], (report[1] & APPLE_EXTERNAL_POWER) != 0))
}

pub(super) fn scale_hid_battery_percent(value: i32, logical_min: i32, mut logical_max: i32) -> Option<u8> {
    if logical_max <= logical_min {
        logical_max = logical_min + 100;
    }
    if value < logical_min || value > logical_max {
        return None;
    }
    if logical_min == 0 && logical_max == 100 {
        Some(value as u8)
    } else {
        let pct = ((value - logical_min) as f64 * 100.0 / (logical_max - logical_min) as f64)
            .round() as i32;
        Some(pct.clamp(0, 100) as u8)
    }
}

fn device_group_key(info: &HidInfo) -> String {
    let low = info.path.to_ascii_lowercase();
    let trimmed = low.rsplit_once("#{").map(|(l, _)| l).unwrap_or(&low);
    let mut parts: Vec<&str> = trimmed.split('&').collect();
    parts.retain(|p| !p.starts_with("mi_") && !p.starts_with("col"));
    parts.join("&")
}

fn kind_from_hid(info: &HidInfo) -> DeviceKind {
    super::device_kind(&info.product_name, false, None)
}

#[cfg(windows)]
pub(super) fn read_std_hid_and_magic(now: Instant, seen_groups: &mut HashSet<String>) -> Vec<Device> {
    let paths = enumerate_hid_paths();
    let mut infos: Vec<HidInfo> = Vec::new();
    for p in &paths {
        let (vid, pid) = parse_ids(p);
        if find_apple_magic(vid, pid).is_some() {
            if let Some(info) = query_hid_info(p, false) {
                infos.push(info);
            }
            continue;
        }
        // 标准 HID 电池 Usage 仅在非蓝牙集合上安全探测
        if !super::usb_hid::is_bluetooth_path(p) {
            if let Some(info) = query_hid_info(p, true) {
                if info.has_standard_battery() || !seen_groups.contains(&device_group_key(&info)) {
                    infos.push(info);
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut magic_groups_done: HashSet<String> = HashSet::new();
    let mut group_kinds: HashMap<String, DeviceKind> = HashMap::new();
    for info in &infos {
        let k = kind_from_hid(info);
        if k != DeviceKind::Other {
            group_kinds.entry(device_group_key(info)).or_insert(k);
        } else {
            let usage_kind = match (info.usage_page, info.usage) {
                (0x01, 0x06) => DeviceKind::Keyboard,
                (0x01, 0x02) => DeviceKind::Mouse,
                (0x01, 0x04 | 0x05) => DeviceKind::Gamepad,
                (0x0D, _) => DeviceKind::Pen,
                _ => DeviceKind::Other,
            };
            if usage_kind != DeviceKind::Other {
                group_kinds.entry(device_group_key(info)).or_insert(usage_kind);
            }
        }
    }

    for info in &infos {
        let grp = device_group_key(info);
        // 1. Apple Magic (Bluetooth 004C or USB 05AC)
        if let Some((default_name, default_kind)) = find_apple_magic(info.vendor, info.product) {
            if info.input_ids.contains(&APPLE_MAGIC_REPORT) && info.input_len >= 3 {
                if magic_groups_done.contains(&grp) {
                    continue;
                }
                if let Some(mut handle) = info.open_fallback() {
                    let deadline = Instant::now() + Duration::from_millis(400);
                    if let Some(report) = handle.get_input_report(APPLE_MAGIC_REPORT, deadline) {
                        if let Some((pct, charging)) = parse_apple_magic_report(&report) {
                            magic_groups_done.insert(grp.clone());
                            let bt_addr = if info.is_bluetooth {
                                parent_bluetooth_address(&info.path)
                            } else {
                                None
                            };
                            let id = bt_addr
                                .as_deref()
                                .map(|a| format!("mac:{a}"))
                                .unwrap_or_else(|| format!("hid:{:04X}:{:04X}", info.vendor, info.product));
                            let name = if info.product_name.trim().is_empty() {
                                default_name.to_owned()
                            } else {
                                info.product_name.clone()
                            };
                            out.push(Device {
                                id,
                                name,
                                battery: Some(pct),
                                kind: default_kind,
                                reading: Some(BatteryReading::new(
                                    pct,
                                    BatterySource::Hid,
                                    now,
                                    Some(charging),
                                )),
                                connected: true,
                                ..Default::default()
                            });
                            continue;
                        }
                    }
                }
            }
        }

        // 2. 标准 HID Battery Strength / Power Device usages（支持跨 Collection 合并电量与充电状态）
        if !info.has_standard_battery() {
            continue;
        }
        let existing_idx = out.iter().position(|d| d.id == format!("hid:{grp}"));
        if seen_groups.contains(&grp) && existing_idx.is_none() {
            continue;
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        let mut level_pct: Option<u8> = None;
        let mut charging: Option<bool> = None;
        for field in &info.battery_fields {
            if field.is_charging_button() {
                if let Some(v) = info.read_battery_field(field, deadline) {
                    charging = Some(v != 0);
                }
            } else if level_pct.is_none() {
                if let Some(v) = info.read_battery_field(field, deadline) {
                    level_pct = scale_hid_battery_percent(v, field.logical_min, field.logical_max);
                }
            }
        }
        if let Some(idx) = existing_idx {
            let dev = &mut out[idx];
            if let Some(chg) = charging {
                if let Some(ref mut r) = dev.reading {
                    if r.charging.is_none() || chg {
                        r.charging = Some(chg);
                    }
                } else {
                    dev.charging_only = Some((chg, now));
                }
            }
            if dev.battery.is_none() {
                if let Some(pct) = level_pct {
                    let known_chg = charging.or_else(|| dev.charging_only.map(|c| c.0));
                    dev.battery = Some(pct);
                    dev.reading = Some(BatteryReading::new(pct, BatterySource::Hid, now, known_chg));
                }
            }
        } else if let Some(pct) = level_pct {
            let kind = group_kinds.get(&grp).copied().unwrap_or(DeviceKind::Other);
            let name = if info.product_name.trim().is_empty() {
                format!("HID 设备 ({:04X}:{:04X})", info.vendor, info.product)
            } else {
                info.product_name.clone()
            };
            seen_groups.insert(grp.clone());
            out.push(Device {
                id: format!("hid:{grp}"),
                name,
                battery: Some(pct),
                kind,
                reading: Some(BatteryReading::new(pct, BatterySource::Hid, now, charging)),
                connected: true,
                ..Default::default()
            });
        } else if let Some(chg) = charging {
            let kind = group_kinds.get(&grp).copied().unwrap_or(DeviceKind::Other);
            let name = if info.product_name.trim().is_empty() {
                format!("HID 设备 ({:04X}:{:04X})", info.vendor, info.product)
            } else {
                info.product_name.clone()
            };
            seen_groups.insert(grp.clone());
            out.push(Device {
                id: format!("hid:{grp}"),
                name,
                battery: None,
                kind,
                reading: None,
                charging_only: Some((chg, now)),
                connected: true,
                ..Default::default()
            });
        }
    }
    out
}

#[cfg(not(windows))]
pub(super) fn read_std_hid_and_magic(_now: Instant, _seen_groups: &mut HashSet<String>) -> Vec<Device> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_magic_report_and_scales_standard_hid() {
        assert_eq!(parse_apple_magic_report(&[0x90, 0x03, 100]), Some((100, true)));
        assert_eq!(parse_apple_magic_report(&[0x90, 0x00, 62]), Some((62, false)));
        assert_eq!(parse_apple_magic_report(&[0x90, 0x00, 101]), None);

        assert_eq!(scale_hid_battery_percent(5, 0, 10), Some(50));
        assert_eq!(scale_hid_battery_percent(87, 0, 100), Some(87));
        assert_eq!(scale_hid_battery_percent(105, 0, 100), None);
    }
}
