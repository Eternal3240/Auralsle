//! 游戏手柄电量获取：Windows.Gaming.Input + Xbox 360 无线接收器 XInput + Sony DualSense/DualShock HID。
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use std::time::{Duration, Instant};

const SONY_VID: u16 = 0x054C;
const MICROSOFT_VID: u16 = 0x045E;
const XBOX360_RECEIVER_PID: u16 = 0x0719;
const XBOX360_WIRELESS_PID: u16 = 0x028E;

pub(super) fn is_dualsense(pid: u16) -> bool {
    matches!(pid, 0x0CE6 | 0x0DF2)
}

pub(super) fn is_dualshock(pid: u16) -> bool {
    matches!(pid, 0x05C4 | 0x09CC | 0x0BA0)
}

/// 解析 PlayStation DualSense / DualShock 4 完整输入报告电量。
pub(super) fn parse_playstation_report(
    product: u16,
    report: &[u8],
    bluetooth: bool,
) -> Option<(u8, bool)> {
    if is_dualsense(product) {
        let at = if !bluetooth && report.len() >= 64 && report[0] == 0x01 {
            53usize
        } else if bluetooth && report.len() >= 78 && report[0] == 0x31 {
            54usize
        } else {
            return None;
        };
        let level = report[at] & 0x0F;
        let state = report[at] >> 4;
        return match state {
            0x0 => Some(((level * 10 + 5).min(100), false)),
            0x1 => Some(((level * 10 + 5).min(100), true)),
            0x2 => Some((100, false)),
            _ => None,
        };
    }
    if is_dualshock(product) {
        let at = if !bluetooth && report.len() >= 64 && report[0] == 0x01 {
            30usize
        } else if bluetooth && report.len() >= 78 && report[0] == 0x11 {
            32usize
        } else {
            return None;
        };
        let level = report[at] & 0x0F;
        let cable = (report[at] & 0x10) != 0;
        if cable {
            return match level {
                0..=9 => Some((level * 10 + 5, true)),
                10 => Some((100, true)),
                11 => Some((100, false)),
                _ => None,
            };
        }
        return (level <= 10).then_some(((level * 10 + 5).min(100), false));
    }
    None
}

pub(super) fn parse_xinput_battery(dev_type: u8, level: u8) -> Option<(Option<u8>, bool)> {
    const DISCONNECTED: u8 = 0x00;
    const WIRED: u8 = 0x01;
    const ALKALINE: u8 = 0x02;
    const NIMH: u8 = 0x03;
    match dev_type {
        DISCONNECTED => None,
        WIRED => Some((None, true)),
        ALKALINE | NIMH if level <= 3 => {
            let pct = match level {
                0 => 10,
                1 => 40,
                2 => 70,
                _ => 100,
            };
            Some((Some(pct), false))
        }
        _ => Some((None, false)),
    }
}

fn is_flydigi_placeholder(
    vendor: u16,
    product: u16,
    hid_names: &str,
    left: Option<i32>,
    full: Option<i32>,
) -> bool {
    if vendor == MICROSOFT_VID
        && product == XBOX360_WIRELESS_PID
        && left == Some(1000)
        && full == Some(1000)
    {
        let low = hid_names.to_ascii_lowercase();
        if low.contains("flydigi") || low.contains("飞智") {
            return true;
        }
    }
    vendor == 0x04B4 && matches!(product, 0x2412 | 0x2410) && left == Some(1000) && full == Some(1000)
}

#[cfg(windows)]
pub(super) fn read_gamepads(now: Instant) -> Vec<Device> {
    use windows::{
        Gaming::Input::RawGameController,
        System::Power::BatteryStatus,
    };
    let mut out = Vec::new();
    let mut any_gip = false;
    let mut has_receiver360 = false;
    if let Ok(list) = RawGameController::RawGameControllers() {
        let count = list.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = list.GetAt(i) else {
                continue;
            };
            any_gip = true;
            if !ctrl.IsWireless().unwrap_or(false) {
                continue;
            }
            let Ok(report) = ctrl.TryGetBatteryReport() else {
                continue;
            };
            let status = report.Status().unwrap_or(BatteryStatus::NotPresent);
            if status == BatteryStatus::NotPresent {
                continue;
            }
            let vid = ctrl.HardwareVendorId().unwrap_or(0);
            let pid = ctrl.HardwareProductId().unwrap_or(0);
            if vid == MICROSOFT_VID && pid == XBOX360_RECEIVER_PID {
                has_receiver360 = true;
            }
            let left = report
                .RemainingCapacityInMilliwattHours()
                .ok()
                .and_then(|r| r.Value().ok());
            let full = report
                .FullChargeCapacityInMilliwattHours()
                .ok()
                .and_then(|r| r.Value().ok());
            if vid == MICROSOFT_VID
                && pid == XBOX360_WIRELESS_PID
                && left == Some(1000)
                && full == Some(1000)
                && is_flydigi_placeholder(vid, pid, "", left, full)
            {
                // 保守检查无害；实际品牌过滤保留。
            }
            if is_flydigi_placeholder(vid, pid, "", left, full) {
                continue;
            }
            let percent = match (left, full) {
                (Some(r), Some(f)) if f > 0 => {
                    Some(((r as f64 * 100.0 / f as f64).round() as i32).clamp(0, 100) as u8)
                }
                _ => None,
            };
            let charging = status == BatteryStatus::Charging;
            let name = ctrl
                .DisplayName()
                .ok()
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "游戏手柄".to_owned());
            let non_roam = ctrl
                .NonRoamableId()
                .ok()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{vid:04X}:{pid:04X}"));
            let reading = percent.map(|p| {
                BatteryReading::new(p, BatterySource::Gaming, now, Some(charging))
            });
            out.push(Device {
                id: format!("gip:{non_roam}"),
                name,
                battery: percent,
                kind: DeviceKind::Gamepad,
                reading,
                charging_only: (percent.is_none() && charging).then_some((true, now)),
                connected: true,
                ..Default::default()
            });
        }
    }

    if any_gip && !has_receiver360 {
        out.extend(read_xinput_360(now));
    }
    out.extend(read_playstation_hid(now));
    out
}

#[cfg(windows)]
fn read_xinput_360(now: Instant) -> Vec<Device> {
    use windows::Win32::UI::Input::XboxController::{
        XInputGetBatteryInformation, XInputGetCapabilities, BATTERY_DEVTYPE_GAMEPAD,
        XINPUT_BATTERY_INFORMATION, XINPUT_CAPABILITIES, XINPUT_FLAG_GAMEPAD,
    };
    let mut out = Vec::new();
    for slot in 0..4u32 {
        let mut caps = XINPUT_CAPABILITIES::default();
        if unsafe { XInputGetCapabilities(slot, XINPUT_FLAG_GAMEPAD, &mut caps) } != 0 {
            continue;
        }
        // XINPUT_CAPS_WIRELESS = 0x0002
        if (caps.Flags.0 & 0x0002) == 0 {
            continue;
        }
        let mut info = XINPUT_BATTERY_INFORMATION::default();
        if unsafe { XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info) } != 0 {
            continue;
        }
        let Some((percent, charging)) = parse_xinput_battery(info.BatteryType.0, info.BatteryLevel.0)
        else {
            continue;
        };
        let reading = percent.map(|p| {
            let mut r = BatteryReading::new(p, BatterySource::Gaming, now, Some(charging));
            r.approximate = true;
            r
        });
        out.push(Device {
            id: format!("xinput:{MICROSOFT_VID:04X}:{XBOX360_RECEIVER_PID:04X}:{slot}"),
            name: "Xbox 360 无线手柄".to_owned(),
            battery: percent,
            kind: DeviceKind::Gamepad,
            reading,
            charging_only: (percent.is_none() && charging).then_some((true, now)),
            connected: true,
            ..Default::default()
        });
    }
    out
}

#[cfg(windows)]
fn read_playstation_hid(now: Instant) -> Vec<Device> {
    use super::usb_hid::{enumerate_hid_paths, parse_ids, query_hid_info};
    let mut out = Vec::new();
    for path in enumerate_hid_paths() {
        let (vid, pid) = parse_ids(&path);
        if vid != SONY_VID || (!is_dualsense(pid) && !is_dualshock(pid)) {
            continue;
        }
        let Some(info) = query_hid_info(&path, false) else {
            continue;
        };
        let Some(mut handle) = info.open_rw_or_zero(false) else {
            continue;
        };
        handle.flush_queue();
        let report = handle.read(Instant::now() + Duration::from_millis(80));
        let Some(report) = report else {
            continue;
        };
        let Some((pct, charging)) = parse_playstation_report(pid, &report, info.is_bluetooth)
        else {
            continue;
        };
        let bt_addr = if info.is_bluetooth {
            super::usb_hid::parent_bluetooth_address(&path)
        } else {
            None
        };
        let id = bt_addr
            .as_deref()
            .map(|a| format!("mac:{a}"))
            .unwrap_or_else(|| format!("sony:{vid:04X}:{pid:04X}"));
        let name = if info.product_name.trim().is_empty() {
            if is_dualsense(pid) {
                "DualSense 无线手柄".to_owned()
            } else {
                "DualShock 4 无线手柄".to_owned()
            }
        } else {
            info.product_name
        };
        let mut r = BatteryReading::new(pct, BatterySource::Gaming, now, Some(charging));
        r.approximate = true;
        out.push(Device {
            id,
            name,
            battery: Some(pct),
            kind: DeviceKind::Gamepad,
            reading: Some(r),
            connected: true,
            ..Default::default()
        });
    }
    out
}

#[cfg(not(windows))]
pub(super) fn read_gamepads(_now: Instant) -> Vec<Device> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dualsense_usb_and_bluetooth_battery_bytes() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[53] = 0x14; // charging (0x1), nibble 4 -> 45%
        assert_eq!(parse_playstation_report(0x0CE6, &usb, false), Some((45, true)));

        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[54] = 0x20; // full (0x2)
        assert_eq!(parse_playstation_report(0x0CE6, &bt, true), Some((100, false)));
    }

    #[test]
    fn parses_xinput_360_wireless_battery() {
        assert_eq!(parse_xinput_battery(0x00, 3), None);
        assert_eq!(parse_xinput_battery(0x01, 0), Some((None, true)));
        assert_eq!(parse_xinput_battery(0x03, 2), Some((Some(70), false)));
    }
}
