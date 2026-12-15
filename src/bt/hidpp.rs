//! BrimDeck Logitech HID++ 2.0 / 1.0 外设电量读取（0x1004 / 0x1000 / 0x1001 / 0x1F20 与 1.0 寄存器）。
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use super::usb_hid::{enumerate_hid_paths, query_hid_info, Handle, HidInfo};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(super) const LOGITECH_VID: u16 = 0x046D;
const SHORT_REPORT: u8 = 0x10;
const LONG_REPORT: u8 = 0x11;
const SHORT_LEN: usize = 7;
const LONG_LEN: usize = 20;
const SOFTWARE_ID: u8 = 0x0E;

const FEAT_DEVICE_INFO: u16 = 0x0003;
const FEAT_DEVICE_NAME: u16 = 0x0005;
const FEAT_BATTERY_STATUS: u16 = 0x1000;
const FEAT_BATTERY_VOLTAGE: u16 = 0x1001;
const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
const FEAT_ADC_MEASUREMENT: u16 = 0x1F20;

const VOLTAGE_CURVE: &[(i32, u8)] = &[
    (4186, 100),
    (4067, 90),
    (3989, 80),
    (3922, 70),
    (3859, 60),
    (3811, 50),
    (3778, 40),
    (3751, 30),
    (3717, 20),
    (3671, 10),
    (3646, 5),
    (3579, 2),
    (3500, 0),
];

const G535_CURVE: &[(i32, u8)] = &[
    (4175, 100),
    (3817, 50),
    (3766, 30),
    (3730, 20),
    (3664, 5),
    (3310, 0),
];

fn interpolate_mv(mv: i32, curve: &[(i32, u8)]) -> u8 {
    if mv >= curve[0].0 {
        return 100;
    }
    for w in curve.windows(2) {
        let (hi_v, hi_p) = w[0];
        let (lo_v, lo_p) = w[1];
        if mv >= lo_v {
            let p = lo_p as f64
                + (hi_p - lo_p) as f64 * (mv - lo_v) as f64 / (hi_v - lo_v).max(1) as f64;
            return p.round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

pub(super) fn voltage_to_percent(mv: i32, g535: bool) -> u8 {
    interpolate_mv(mv, if g535 { G535_CURVE } else { VOLTAGE_CURVE })
}

pub(super) fn build_long_request(device: u8, feature_idx: u8, func: u8, params: &[u8]) -> [u8; LONG_LEN] {
    let mut msg = [0u8; LONG_LEN];
    msg[0] = LONG_REPORT;
    msg[1] = device;
    msg[2] = feature_idx;
    msg[3] = ((func & 0x0F) << 4) | (SOFTWARE_ID & 0x0F);
    let n = params.len().min(LONG_LEN - 4);
    msg[4..4 + n].copy_from_slice(&params[..n]);
    msg
}

pub(super) fn build_short_register(device: u8, reg: u8) -> [u8; SHORT_LEN] {
    [SHORT_REPORT, device, 0x81, reg, 0, 0, 0]
}

pub(super) fn match_reply(
    report: &[u8],
    device: u8,
    feature_idx: u8,
    func: u8,
) -> (Option<&[u8]>, Option<u8>) {
    let fsw = ((func & 0x0F) << 4) | (SOFTWARE_ID & 0x0F);
    if report.len() < 6 || !matches!(report[0], SHORT_REPORT | LONG_REPORT) || report[1] != device
    {
        return (None, None);
    }
    if report[2] == feature_idx && report[3] == fsw {
        return (Some(&report[4..]), None);
    }
    if report[0] == LONG_REPORT && report[2] == 0xFF && report[3] == feature_idx && report[4] == fsw
    {
        return (None, Some(report[5]));
    }
    if report[0] == SHORT_REPORT && report[2] == 0x8F && report[3] == feature_idx && report[4] == fsw
    {
        return (None, Some(report[5]));
    }
    (None, None)
}

pub(super) fn parse_unified_1004(reply: &[u8]) -> Option<(u8, bool, bool)> {
    if reply.len() < 3 {
        return None;
    }
    let chg = matches!(reply[2], 1..=4);
    if (1..=100).contains(&reply[0]) {
        return Some((reply[0], chg, false));
    }
    if reply[0] == 0 {
        let step = match reply[1] {
            8 => Some(90),
            4 => Some(50),
            2 => Some(20),
            1 => Some(5),
            _ => None,
        }?;
        return Some((step, chg, true));
    }
    None
}

pub(super) fn parse_status_1000(reply: &[u8]) -> Option<(u8, bool)> {
    if reply.len() < 3 {
        return None;
    }
    if reply[2] == 3 {
        return Some((100, true));
    }
    if (1..=100).contains(&reply[0]) {
        return Some((reply[0], matches!(reply[2], 1..=4)));
    }
    None
}

pub(super) fn parse_voltage_1001(reply: &[u8]) -> Option<(u8, bool)> {
    if reply.len() < 3 {
        return None;
    }
    let mv = ((reply[0] as i32) << 8) | reply[1] as i32;
    if mv < 2500 {
        return None;
    }
    Some((voltage_to_percent(mv, false), (reply[2] & 0x80) != 0))
}

pub(super) fn parse_adc_1f20(reply: &[u8], g535: bool) -> Option<(u8, bool)> {
    if reply.len() < 3 || (reply[2] & 0x01) == 0 {
        return None;
    }
    let mv = ((reply[0] as i32) << 8) | reply[1] as i32;
    if mv < 2500 {
        return None;
    }
    Some((voltage_to_percent(mv, g535), (reply[2] & 0x02) != 0))
}

pub(super) fn parse_reg_0d_mileage(reply: &[u8]) -> Option<(u8, bool)> {
    if reply.len() < 3 || reply[0] == 0 || reply[0] > 100 {
        return None;
    }
    let chg = matches!(reply[2] & 0xF0, 0x50 | 0x90);
    Some((reply[0], chg))
}

pub(super) fn parse_reg_07_level(reply: &[u8]) -> Option<(u8, bool)> {
    if reply.len() < 2 {
        return None;
    }
    let pct = match reply[0] {
        7 => 90,
        5 | 6 => 50,
        3 | 4 => 20,
        1 | 2 => 5,
        _ => return None,
    };
    let chg = matches!(reply[1], 0x21 | 0x22 | 0x24 | 0x25 | 0x26);
    Some((pct, chg))
}

fn kind_from_type(t: u8) -> DeviceKind {
    match t {
        0 | 2 => DeviceKind::Keyboard,
        3..=5 => DeviceKind::Mouse,
        8 => DeviceKind::Headphones,
        11 | 12 => DeviceKind::Gamepad,
        _ => DeviceKind::Other,
    }
}

fn headset_name(pid: u16) -> Option<&'static str> {
    Some(match pid {
        0x0A66 => "Logitech G533",
        0x0AC4 => "Logitech G535",
        0x0A5C => "Logitech G633",
        0x0A89 => "Logitech G635",
        0x0A5B => "Logitech G933",
        0x0A87 => "Logitech G935",
        0x0AB5 | 0x0AFE | 0x0B1F => "Logitech G733",
        0x0AA7 => "Logitech G PRO",
        0x0AAA | 0x0ABA => "Logitech G PRO X",
        0x0AFB | 0x0AFC => "Logitech G PRO X 2",
        _ => return None,
    })
}

fn send_and_wait<'a>(
    handle: &mut Handle,
    req: &[u8],
    dev: u8,
    feat: u8,
    func: u8,
    timeout: Duration,
    buf: &'a mut Vec<u8>,
) -> Option<(Option<&'a [u8]>, Option<u8>)> {
    handle.flush_queue();
    let deadline = Instant::now() + timeout;
    if !handle.write(req, deadline) {
        return None;
    }
    while Instant::now() < deadline {
        let Some(rep) = handle.read(deadline) else {
            return None;
        };
        let (ok, err) = match_reply(&rep, dev, feat, func);
        if ok.is_some() || err.is_some() {
            *buf = rep;
            let (ok2, err2) = match_reply(buf, dev, feat, func);
            return Some((ok2, err2));
        }
    }
    None
}

fn get_feature_idx(handle: &mut Handle, dev: u8, feat_id: u16) -> Option<u8> {
    let req = build_long_request(dev, 0, 0, &[(feat_id >> 8) as u8, feat_id as u8]);
    let mut buf = Vec::new();
    let (Some(rep), _) = send_and_wait(handle, &req, dev, 0, 0, Duration::from_millis(600), &mut buf)?
    else {
        return None;
    };
    let idx = *rep.first()?;
    (idx != 0).then_some(idx)
}

#[cfg(windows)]
pub(super) fn read_logitech_hidpp(now: Instant, seen_groups: &mut HashSet<String>) -> Vec<Device> {
    let paths = enumerate_hid_paths();
    let mut by_parent: std::collections::HashMap<String, Vec<HidInfo>> = std::collections::HashMap::new();
    for p in paths {
        if super::usb_hid::parse_ids(&p).0 != LOGITECH_VID {
            continue;
        }
        let Some(info) = query_hid_info(&p, false) else {
            continue;
        };
        let is_headset = headset_name(info.product).is_some()
            && ((info.product == 0x0AC4 && info.usage_page == 0x000C && info.usage == 0x0001)
                || (info.usage_page == 0xFF43 && info.usage == 0x0202)
                || (info.usage_page == 0x43FF && info.usage == 0x0202))
            && info.input_len >= LONG_LEN
            && info.output_ids.contains(&LONG_REPORT);
        let is_hidpp = (info.usage_page == 0xFF00 || info.usage_page == 0x00FF)
            && info.output_len >= SHORT_LEN;
        if !is_headset && !is_hidpp {
            continue;
        }
        let grp = info
            .path
            .rsplit_once("#{")
            .map(|(l, _)| l.to_ascii_lowercase())
            .unwrap_or_else(|| info.path.to_ascii_lowercase());
        by_parent.entry(grp).or_default().push(info);
    }

    let mut out = Vec::new();
    for (grp, cols) in by_parent {
        let long_info = cols
            .iter()
            .find(|c| c.output_ids.contains(&LONG_REPORT) && c.input_len >= LONG_LEN);
        let short_info = cols
            .iter()
            .find(|c| c.output_ids.contains(&SHORT_REPORT) && c.input_len >= SHORT_LEN);
        let Some(long_c) = long_info else {
            continue;
        };
        let mut handle = match long_c.open_rw_or_zero(true) {
            Some(h) => h,
            None => continue,
        };
        let is_rx = (0xC500..=0xC5FF).contains(&long_c.product)
            || long_c.product_name.to_ascii_lowercase().contains("receiver");
        let slots: &[u8] = if is_rx { &[1, 2, 3, 4, 5, 6] } else { &[0xFF] };
        let g535 = long_c.product == 0x0AC4;

        for &dev in slots {
            // 先 Ping / 查询 Root(0) 的 0x0005 设备名，判断槽位是否有在线设备
            let ping = build_long_request(dev, 0, 1, &[0, 0, 0xAA]);
            let mut ping_buf = Vec::new();
            let ping_res = send_and_wait(
                &mut handle,
                &ping,
                dev,
                0,
                1,
                Duration::from_millis(600),
                &mut ping_buf,
            );
            let legacy_10 = match ping_res {
                Some((_, Some(0x08 | 0x04 | 0x09))) => continue,
                Some((_, Some(0x01))) => true,
                Some((Some(_), _)) => false,
                _ => {
                    if is_rx {
                        continue;
                    }
                    false
                }
            };

            let mut dev_name = headset_name(long_c.product)
                .map(str::to_owned)
                .unwrap_or_else(|| long_c.product_name.clone());
            let mut dev_kind = if headset_name(long_c.product).is_some() {
                DeviceKind::Headphones
            } else {
                super::device_kind(&dev_name, false, None)
            };

            if !legacy_10 {
                if let Some(name_idx) = get_feature_idx(&mut handle, dev, FEAT_DEVICE_NAME) {
                    let req = build_long_request(dev, name_idx, 2, &[]);
                    let mut buf = Vec::new();
                    if let Some((Some(rep), _)) = send_and_wait(
                        &mut handle,
                        &req,
                        dev,
                        name_idx,
                        2,
                        Duration::from_millis(600),
                        &mut buf,
                    ) {
                        if let Some(&t) = rep.first() {
                            let k = kind_from_type(t);
                            if k != DeviceKind::Other {
                                dev_kind = k;
                            }
                        }
                    }
                    let req_len = build_long_request(dev, name_idx, 0, &[]);
                    if let Some((Some(rep), _)) = send_and_wait(
                        &mut handle,
                        &req_len,
                        dev,
                        name_idx,
                        0,
                        Duration::from_millis(600),
                        &mut buf,
                    ) {
                        let name_len = (*rep.first().unwrap_or(&0) as usize).min(48);
                        if name_len > 0 {
                            let mut name_bytes = Vec::new();
                            let mut off = 0u8;
                            while name_bytes.len() < name_len {
                                let req_c = build_long_request(dev, name_idx, 1, &[off]);
                                let mut cbuf = Vec::new();
                                if let Some((Some(chunk), _)) = send_and_wait(
                                    &mut handle,
                                    &req_c,
                                    dev,
                                    name_idx,
                                    1,
                                    Duration::from_millis(500),
                                    &mut cbuf,
                                ) {
                                    name_bytes.extend_from_slice(chunk);
                                    off = name_bytes.len() as u8;
                                } else {
                                    break;
                                }
                            }
                            name_bytes.truncate(name_len);
                            if let Ok(s) = String::from_utf8(name_bytes) {
                                let trimmed = s.trim();
                                if !trimmed.is_empty() {
                                    dev_name = trimmed.to_owned();
                                }
                            }
                        }
                    }
                }
            }

            let mut reading: Option<BatteryReading> = None;
            if !legacy_10 {
                // 0x1004 UnifiedBattery
                if let Some(idx) = get_feature_idx(&mut handle, dev, FEAT_UNIFIED_BATTERY) {
                    let req = build_long_request(dev, idx, 1, &[]);
                    let mut buf = Vec::new();
                    if let Some((Some(rep), _)) = send_and_wait(
                        &mut handle,
                        &req,
                        dev,
                        idx,
                        1,
                        Duration::from_millis(600),
                        &mut buf,
                    ) {
                        if let Some((pct, chg, approx)) = parse_unified_1004(rep) {
                            let mut r = BatteryReading::new(
                                pct,
                                BatterySource::UsbReceiver,
                                now,
                                Some(chg),
                            );
                            r.approximate = approx;
                            reading = Some(r);
                        }
                    }
                }
                // 0x1000 BatteryStatus
                if reading.is_none() {
                    if let Some(idx) = get_feature_idx(&mut handle, dev, FEAT_BATTERY_STATUS) {
                        let req = build_long_request(dev, idx, 0, &[]);
                        let mut buf = Vec::new();
                        if let Some((Some(rep), _)) = send_and_wait(
                            &mut handle,
                            &req,
                            dev,
                            idx,
                            0,
                            Duration::from_millis(600),
                            &mut buf,
                        ) {
                            if let Some((pct, chg)) = parse_status_1000(rep) {
                                reading = Some(BatteryReading::new(
                                    pct,
                                    BatterySource::UsbReceiver,
                                    now,
                                    Some(chg),
                                ));
                            }
                        }
                    }
                }
                // 0x1001 BatteryVoltage
                if reading.is_none() {
                    if let Some(idx) = get_feature_idx(&mut handle, dev, FEAT_BATTERY_VOLTAGE) {
                        let req = build_long_request(dev, idx, 0, &[]);
                        let mut buf = Vec::new();
                        if let Some((Some(rep), _)) = send_and_wait(
                            &mut handle,
                            &req,
                            dev,
                            idx,
                            0,
                            Duration::from_millis(600),
                            &mut buf,
                        ) {
                            if let Some((pct, chg)) = parse_voltage_1001(rep) {
                                let mut r = BatteryReading::new(
                                    pct,
                                    BatterySource::UsbReceiver,
                                    now,
                                    Some(chg),
                                );
                                r.approximate = true;
                                reading = Some(r);
                            }
                        }
                    }
                }
                // 0x1F20 Headset ADC
                if reading.is_none() {
                    if let Some(idx) = get_feature_idx(&mut handle, dev, FEAT_ADC_MEASUREMENT) {
                        let req = build_long_request(dev, idx, 0, &[]);
                        let mut buf = Vec::new();
                        if let Some((Some(rep), _)) = send_and_wait(
                            &mut handle,
                            &req,
                            dev,
                            idx,
                            0,
                            Duration::from_millis(600),
                            &mut buf,
                        ) {
                            if let Some((pct, chg)) = parse_adc_1f20(rep, g535) {
                                let mut r = BatteryReading::new(
                                    pct,
                                    BatterySource::UsbReceiver,
                                    now,
                                    Some(chg),
                                );
                                r.approximate = true;
                                reading = Some(r);
                            }
                        }
                    }
                }
            } else if let Some(short_c) = short_info {
                if let Some(mut sh) = short_c.open_rw_or_zero(true) {
                    for reg in [0x0Du8, 0x07u8] {
                        let req = build_short_register(dev, reg);
                        let mut buf = Vec::new();
                        if let Some((Some(rep), _)) = send_and_wait(
                            &mut sh,
                            &req,
                            dev,
                            0x81,
                            reg & 0x0F,
                            Duration::from_millis(500),
                            &mut buf,
                        ) {
                            let parsed = if reg == 0x0D {
                                parse_reg_0d_mileage(rep)
                            } else {
                                parse_reg_07_level(rep)
                            };
                            if let Some((pct, chg)) = parsed {
                                let mut r = BatteryReading::new(
                                    pct,
                                    BatterySource::UsbReceiver,
                                    now,
                                    Some(chg),
                                );
                                r.approximate = reg == 0x07;
                                reading = Some(r);
                                break;
                            }
                        }
                    }
                }
            }

            if let Some(r) = reading {
                let pct = r.percent;
                seen_groups.insert(grp.clone());
                let _ = FEAT_DEVICE_INFO;
                out.push(Device {
                    id: format!(
                        "logitech:{:04X}:{:04X}:slot{dev}",
                        long_c.vendor, long_c.product
                    ),
                    name: dev_name,
                    battery: Some(pct),
                    kind: dev_kind,
                    reading: Some(r),
                    connected: true,
                    ..Default::default()
                });
            }
        }
    }
    out
}

#[cfg(not(windows))]
pub(super) fn read_logitech_hidpp(_now: Instant, _seen_groups: &mut HashSet<String>) -> Vec<Device> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_hidpp_unified_status_and_voltage_curves() {
        assert_eq!(parse_unified_1004(&[88, 0, 2]), Some((88, true, false)));
        assert_eq!(parse_unified_1004(&[0, 4, 0]), Some((50, false, true)));
        assert_eq!(parse_status_1000(&[0, 0, 3]), Some((100, true)));
        assert_eq!(parse_voltage_1001(&[0x0F, 0x95, 0x00]), Some((80, false)));
        assert_eq!(parse_adc_1f20(&[0x10, 0x4F, 0x03], true), Some((100, true)));
        assert_eq!(parse_reg_0d_mileage(&[72, 0, 0x50]), Some((72, true)));
        assert_eq!(parse_reg_07_level(&[5, 0x00]), Some((50, false)));
    }
}
