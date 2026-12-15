//! BrimDeck `EncoDeckBattery` 命名管道桥接：
//! 连接 `\\.\pipe\EncoDeck.BatteryBridge`，发送 `read\n` 读取 JSON 电量快照，
//! 支持 OPPO Enco / OnePlus / Realme 等通过 EncoDeck 读取真实左/右耳与充电盒电量的蓝牙耳机。

use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use std::time::Instant;

const LIVE_CONNECTIONS: &[&str] = &[
    "ControlReady",
    "UsbReceiverConnected",
    "UsbHeadsetConnected",
];

fn normalize_bt_address(raw: &str) -> Option<String> {
    let hex: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() == 12 {
        Some(hex.to_ascii_uppercase())
    } else {
        None
    }
}

fn parse_part(battery: &serde_json::Value, key: &str) -> Option<(u8, Option<bool>)> {
    let obj = battery.get(key)?.as_object()?;
    let lvl = obj.get("level")?.as_u64()?;
    if lvl == 0 || lvl > 100 {
        return None;
    }
    let chg = obj.get("charging").and_then(|v| v.as_bool());
    Some((lvl as u8, chg))
}

/// 解析 EncoDeck.BatteryBridge 返回的单行 JSON（schema == 1）。
pub(super) fn parse_encodeck_json(json: &str, now: Instant) -> Option<Device> {
    let root: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    if root.get("schema").and_then(|v| v.as_i64()) != Some(1) {
        return None;
    }
    let dev = root.get("device")?.as_object()?;
    let conn = dev.get("connection")?.as_str()?;
    if !LIVE_CONNECTIONS.iter().any(|c| c.eq_ignore_ascii_case(conn)) {
        return None;
    }
    let name = dev.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let battery = root.get("battery")?;
    let left = parse_part(battery, "left");
    let right = parse_part(battery, "right");
    let case_bat = parse_part(battery, "case");

    let kind_str = dev.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let kind = if kind_str.eq_ignore_ascii_case("Headphones") {
        DeviceKind::Headphones
    } else if kind_str.eq_ignore_ascii_case("Earbuds") {
        DeviceKind::Earbuds
    } else {
        let inferred = super::device_kind(name, true, None);
        if inferred == DeviceKind::Other {
            DeviceKind::Earbuds
        } else {
            inferred
        }
    };

    let addr = dev
        .get("address")
        .and_then(|v| v.as_str())
        .and_then(normalize_bt_address);
    let id = match &addr {
        Some(a) => format!("bt:{a}"),
        None => format!("encodeck:{name}"),
    };

    let (pct, charging) = if kind == DeviceKind::Headphones {
        left.or(right)?
    } else {
        let mut buds: Vec<(u8, Option<bool>)> = Vec::new();
        if let Some(l) = left {
            buds.push(l);
        }
        if let Some(r) = right {
            buds.push(r);
        }
        if !buds.is_empty() {
            let min_pct = buds.iter().map(|(p, _)| *p).min().unwrap_or(0);
            let any_chg = if buds.iter().any(|(_, c)| *c == Some(true)) {
                Some(true)
            } else if buds.iter().all(|(_, c)| *c == Some(false)) {
                Some(false)
            } else {
                None
            };
            (min_pct, any_chg)
        } else {
            case_bat?
        }
    };

    let mut parts: Vec<(String, Option<u8>, bool)> = Vec::new();
    if kind != DeviceKind::Headphones {
        if let Some((l, c)) = left {
            parts.push(("左耳".into(), Some(l), c == Some(true)));
        }
        if let Some((r, c)) = right {
            parts.push(("右耳".into(), Some(r), c == Some(true)));
        }
        if let Some((b, c)) = case_bat {
            parts.push(("盒".into(), Some(b), c == Some(true)));
        }
    }

    Some(Device {
        id,
        name: name.to_owned(),
        battery: Some(pct),
        kind,
        reading: Some(BatteryReading::new(
            pct,
            BatterySource::Hid,
            now,
            charging,
        )),
        connected: true,
        parts,
        ..Default::default()
    })
}

#[cfg(windows)]
pub(super) fn read_encodeck(now: Instant) -> Vec<Device> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE,
        OPEN_EXISTING,
    };
    use windows::Win32::System::Pipes::WaitNamedPipeW;

    let pipe_wide: Vec<u16> = OsStr::new(r"\\.\pipe\EncoDeck.BatteryBridge")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        if WaitNamedPipeW(PCWSTR(pipe_wide.as_ptr()), 40).as_bool() == false {
            return Vec::new();
        }
        let Ok(handle) = CreateFileW(
            PCWSTR(pipe_wide.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return Vec::new();
        };

        let req = b"read\n";
        let mut written = 0u32;
        let ok_w = WriteFile(handle, Some(req), Some(&mut written), None).is_ok();
        let mut out = Vec::new();
        if ok_w {
            let mut buf = vec![0u8; 8192];
            let mut total = 0usize;
            while total < 64 * 1024 {
                let mut n = 0u32;
                if ReadFile(handle, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
                total += n as usize;
                if out.contains(&b'\n') {
                    break;
                }
            }
        }
        let _ = CloseHandle(handle);

        let Ok(text) = std::str::from_utf8(&out) else {
            return Vec::new();
        };
        let line = text.lines().next().unwrap_or("");
        parse_encodeck_json(line, now).into_iter().collect()
    }
}

#[cfg(not(windows))]
pub(super) fn read_encodeck(_now: Instant) -> Vec<Device> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_encodeck_bridge_json() {
        let j = r#"{"schema":1,"device":{"name":"OPPO Enco X3","address":"aa:bb:cc:dd:ee:ff","kind":"Earbuds","connection":"ControlReady"},"battery":{"left":{"level":85,"charging":false},"right":{"level":80,"charging":false},"case":{"level":60,"charging":true}}}"#;
        let d = parse_encodeck_json(j, Instant::now()).expect("parsed");
        assert_eq!(d.id, "bt:AABBCCDDEEFF");
        assert_eq!(d.name, "OPPO Enco X3");
        assert_eq!(d.battery, Some(80));
        assert_eq!(d.kind, DeviceKind::Earbuds);
    }
}
