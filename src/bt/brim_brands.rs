//! BrimDeck 扩展品牌无线外设电量协议簇。
//!
//! 全权移植自 BrimDeck (`BrimDeck.Core/Brands/`)，覆盖 Keychron、HyperX、SteelSeries 耳机、
//! Corsair Void、Razer BlackShark V3、Lofree、Logitech Centurion、AULA 狼蛛、ATK/VGN、
//! MCHOSE、Scyrox、Darmoshark 达摩鲨、Flydigi 飞智、WOBKEY Rainy、Sony INZONE/PULSE、
//! Edifier 漫步者、Ninjutso 与 RK 键盘，统一配合 `ReadBook` 退避与 `seen_groups` 去重。

use super::read_book::{user_away, PlanKind, ReadBook};
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use super::usb_hid::{enumerate_hid_paths, is_bluetooth_path, parse_ids, query_hid_info, Handle, HidInfo};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const KEYCHRON_VID: u16 = 0x3434;
const HYPERX_HP_VID: u16 = 0x03F0;
const HYPERX_KINGSTON_VID: u16 = 0x0951;
const STEELSERIES_VID: u16 = 0x1038;
const CORSAIR_VID: u16 = 0x1B1C;
const RAZER_VID: u16 = 0x1532;
const LOFREE_VID: u16 = 0x05AC;
const LOGITECH_VID: u16 = 0x046D;
const AULA_VID: u16 = 0x38A6;
const ATK_VID: u16 = 0x373B;
const VGN_VID: u16 = 0x391D;
const MCHOSE_VID: u16 = 0x291D;
const SCYROX_VID: u16 = 0x395A;
const TELINK_VID: u16 = 0x248A;
const NORDIC_VID: u16 = 0x1915;
const FLYDIGI_VID: u16 = 0x37D7;
const WOB_VID: u16 = 0x36B0;
const SONY_VID: u16 = 0x054C;
const EDIFIER_VID: u16 = 0x2D99;
const NINJUTSO_VID: u16 = 0x093A;
const SINOWEALTH_VID: u16 = 0x258A;
const COMPX_VID: u16 = 0x3554;
const VGN_KB_VID: u16 = 0x320F;
const ENDGAME_VID: u16 = 0x3367;
const VAXEE_VID: u16 = 0x3057;
const PULSAR_VID: u16 = 0x3710;
const BEKEN_VID: u16 = 0x1D57;
const RAPOO_VID: u16 = 0x24AE;
const JBL_VID: u16 = 0x0ECB;
const LAMZU_VID: u16 = 0x373E;
const ZAOPIN_VID: u16 = 0x37B0;
const DAREU_VID: u16 = 0x260D;
const HECATE_VID: u16 = 0x35BB;
const HITSCAN_VID: u16 = 0x3770;
const CHERRY_VID: u16 = 0x046A;

fn is_supported_vid(vid: u16) -> bool {
    matches!(
        vid,
        KEYCHRON_VID
            | HYPERX_HP_VID
            | HYPERX_KINGSTON_VID
            | STEELSERIES_VID
            | CORSAIR_VID
            | RAZER_VID
            | LOFREE_VID
            | LOGITECH_VID
            | AULA_VID
            | ATK_VID
            | VGN_VID
            | MCHOSE_VID
            | SCYROX_VID
            | TELINK_VID
            | NORDIC_VID
            | FLYDIGI_VID
            | WOB_VID
            | SONY_VID
            | EDIFIER_VID
            | NINJUTSO_VID
            | SINOWEALTH_VID
            | COMPX_VID
            | VGN_KB_VID
            | ENDGAME_VID
            | VAXEE_VID
            | PULSAR_VID
            | BEKEN_VID
            | RAPOO_VID
            | JBL_VID
            | LAMZU_VID
            | ZAOPIN_VID
            | DAREU_VID
            | HECATE_VID
            | HITSCAN_VID
            | CHERRY_VID
    )
}

fn strip_zero(r: &[u8]) -> &[u8] {
    if r.len() > 1 && r[0] == 0 {
        &r[1..]
    } else {
        r
    }
}

fn padded_frame(len: usize, prefix: &[u8]) -> Vec<u8> {
    let mut f = vec![0u8; len.max(prefix.len())];
    f[..prefix.len()].copy_from_slice(prefix);
    f
}

fn write_read(
    handle: &mut Handle,
    req: &[u8],
    timeout_ms: u64,
    matcher: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    handle.flush_queue();
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    if !handle.write(req, deadline) {
        return None;
    }
    while Instant::now() < deadline {
        let rep = handle.read(deadline)?;
        if matcher(&rep) {
            return Some(rep);
        }
    }
    None
}

fn feature_write_read(
    handle: &mut Handle,
    req: &[u8],
    report_id: u8,
    delay_ms: u64,
    timeout_ms: u64,
) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    if !handle.set_feature(req, deadline) {
        return None;
    }
    if delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(delay_ms));
    }
    handle.get_feature(report_id, Instant::now() + Duration::from_millis(timeout_ms))
}

fn make_device(
    id_prefix: &str,
    hw: &str,
    info: &HidInfo,
    fallback_name: &str,
    kind: DeviceKind,
    pct: u8,
    charging: Option<bool>,
    now: Instant,
) -> Device {
    let pct = pct.min(100);
    let name = if info.product_name.trim().is_empty() {
        fallback_name.to_owned()
    } else {
        info.product_name.clone()
    };
    Device {
        id: format!("{id_prefix}:{hw}"),
        name,
        battery: Some(pct),
        kind,
        reading: Some(BatteryReading::new(pct, BatterySource::UsbReceiver, now, charging)),
        connected: true,
        ..Default::default()
    }
}

// ---------- 纯解析函数（便于静态验证与单元测试） ----------

pub(super) fn parse_keychron_b4(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 21 || r[0] != 0xB4 || r[1] != 0x06 {
        return None;
    }
    let level = r[20] & 0x7F;
    (level > 0 && level <= 100).then_some((level, (r[20] & 0x80) != 0))
}

pub(super) fn parse_corsair_void(r: &[u8]) -> Option<(u8, bool)> {
    let s = strip_zero(r);
    if s.len() < 5 || s[0] != 0x64 || s[3] != 0xB1 {
        return None;
    }
    let pct = s[2] & 0x7F;
    let chg = (s[2] & 0x80) != 0;
    (pct > 0 && pct <= 100).then_some((pct, chg))
}

pub(super) fn parse_lofree(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 8 || r[0] != 0x08 || r[1] != 0x04 {
        return None;
    }
    let pct = r[6];
    (pct > 0 && pct <= 100).then_some((pct, r[7] == 1))
}

pub(super) fn parse_logitech_centurion(r: &[u8]) -> Option<(u8, bool)> {
    let s = strip_zero(r);
    if s.len() < 13 || s[0] != 0x51 || s[1] != 0x0B || s[8] != 0x04 {
        return None;
    }
    let pct = s[10];
    (pct > 0 && pct <= 100).then_some((pct, s[12] == 0x02))
}

pub(super) fn parse_aula_81(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 19 || r[0] != 0x0A || r[1] != 0x81 {
        return None;
    }
    let pct = r[18];
    (pct > 0 && pct <= 100).then_some((pct, r[17] == 1))
}

pub(super) fn parse_flydigi_info(r: &[u8], is_apex6_pid: bool) -> Option<(u8, Option<bool>)> {
    let s = if r.len() >= 13 && r[0] == 0x5A && r[1] == 0xA5 {
        r
    } else if r.len() >= 14 && r[1] == 0x5A && r[2] == 0xA5 {
        &r[1..]
    } else {
        return None;
    };
    if s.len() < 12 || s[2] != 0x01 {
        return None;
    }
    let dev_id = s[5];
    let bat = s[11];
    let step = bat & 0x0F;
    let hi = (bat >> 4) & 0x0F;
    let apex6 = is_apex6_pid || matches!(dev_id, 149 | 150 | 152);
    let pct = if apex6 {
        if step > 10 {
            return None;
        }
        step * 10
    } else {
        if step > 5 {
            return None;
        }
        step * 20
    };
    if pct == 0 && hi == 0 {
        return None;
    }
    let chg = match hi {
        0 => Some(false),
        1 | 2 => Some(true),
        _ => None,
    };
    Some((pct.min(100), chg))
}

pub(super) fn parse_edifier(r: &[u8]) -> Option<u8> {
    let s = strip_zero(r);
    if s.len() < 7
        || s[0] != 0x2F
        || s[1] != 0xBB
        || s[2] != 0xEC
        || s[3] != 0xD0
        || s[4] != 0x00
        || s[5] != 0x01
    {
        return None;
    }
    let pct = s[6] ^ 0xA5;
    (pct > 0 && pct <= 100).then_some(pct)
}

fn blackshark_v3_frame(transport: u8, cmd_class: u8) -> [u8; 64] {
    let mut f = [0u8; 64];
    f[0] = 0x02;
    f[2] = 0x60;
    f[6] = 0x04;
    f[9] = transport;
    f[10] = cmd_class;
    let mut xor = 0u8;
    for &b in &f[..62] {
        xor ^= b;
    }
    f[62] = xor;
    f
}

pub(super) fn parse_blackshark_v3(r: &[u8]) -> Option<u8> {
    let s = if r.len() >= 65 && r[0] == 0 {
        &r[1..]
    } else {
        r
    };
    if s.len() < 63 || s[0] != 0x02 || s[1] != 0x02 || s[2] != 0x60 || s[10] != 0x21 || s[11] != 0x01 {
        return None;
    }
    let val = s[13];
    if val == 0 || val > 100 {
        return None;
    }
    let xor_all = s[..62].iter().fold(0u8, |a, &b| a ^ b);
    let xor_skip0 = s[1..62].iter().fold(0u8, |a, &b| a ^ b);
    (s[62] == xor_all || s[62] == xor_skip0).then_some(val)
}

fn lofree_frame(cmd: u8) -> [u8; 17] {
    let mut f = [0u8; 17];
    f[0] = 0x08;
    f[1] = cmd;
    f[5] = 0x80;
    let sum: u8 = f[..16].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f[16] = 0x55u8.wrapping_sub(sum);
    f
}


fn compx_17_frame(cmd: u8) -> [u8; 17] {
    let mut f = [0u8; 17];
    f[0] = 0x08;
    f[1] = cmd;
    let sum: u8 = f[..16].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f[16] = 0x55u8.wrapping_sub(sum);
    f
}

pub(super) fn g3m_report4_frame(cmd: u8, length: u8, offset: u16) -> [u8; 64] {
    let mut b = [0u8; 64];
    b[0] = 0x04;
    b[3] = cmd;
    b[4] = length;
    let off = offset.to_le_bytes();
    b[5] = off[0];
    b[6] = off[1];
    let sum: u16 = b[3..64].iter().fold(0u16, |acc, &v| acc.wrapping_add(v as u16));
    let cs = sum.to_le_bytes();
    b[1] = cs[0];
    b[2] = cs[1];
    b
}

/// 扫描尚未被品牌协议认领的 2.4GHz USB 无线接收器，兜底显示其在线状态。
#[cfg(windows)]
pub(super) fn detect_unclaimed_24g_receivers(
    existing: &[Device],
    seen_groups: &HashSet<String>,
) -> Vec<Device> {
    let mut claimed_hw: HashSet<String> = HashSet::new();
    for d in existing {
        let up = d.id.to_ascii_uppercase();
        if let Some((_, rest)) = up.split_once(':') {
            if rest.len() >= 9 && rest.as_bytes()[4] == b':' {
                claimed_hw.insert(rest[..9].to_owned());
            }
        }
    }
    let is_known_wireless_vid = |vid: u16| -> bool {
        is_supported_vid(vid) || matches!(vid, 0x046D | 0x1532 | 0x1B1C | 0x0B05 | 0x1038 | 0x03F0 | 0x0951)
    };
    struct Candidate {
        vid: u16,
        pid: u16,
        name: String,
        has_vendor_coll: bool,
        usages: Vec<(u16, u16)>,
    }
    let mut by_hw: HashMap<String, Candidate> = HashMap::new();
    for p in enumerate_hid_paths() {
        let low = p.to_ascii_lowercase();
        if is_bluetooth_path(&p)
            || low.contains("acpi\\")
            || low.contains("virtual")
            || low.contains("tops010")
            || low.contains("i2c")
        {
            continue;
        }
        let grp = low.rsplit_once("#{").map(|(l, _)| l).unwrap_or(&low);
        if seen_groups.contains(grp) {
            continue;
        }
        let (vid, pid) = parse_ids(&p);
        if vid == 0 || pid == 0 {
            continue;
        }
        let hw = format!("{vid:04X}:{pid:04X}");
        if claimed_hw.contains(&hw) {
            continue;
        }
        let Some(info) = query_hid_info(&p, false) else {
            continue;
        };
        let entry = by_hw.entry(hw).or_insert_with(|| Candidate {
            vid,
            pid,
            name: String::new(),
            has_vendor_coll: false,
            usages: Vec::new(),
        });
        if entry.name.is_empty() && !info.product_name.trim().is_empty() {
            entry.name = info.product_name.trim().to_owned();
        }
        if info.usage_page >= 0xFF00 {
            entry.has_vendor_coll = true;
        }
        entry.usages.push((info.usage_page, info.usage));
    }

    let mut out = Vec::new();
    for (hw, cand) in by_hw {
        let name_low = cand.name.to_ascii_lowercase();
        let has_wireless_kw = [
            "2.4g", "wireless", "dongle", "receiver", "lightspeed", "hyperspeed", "slipstream", "g3m", "tri-mode",
        ]
        .iter()
        .any(|kw| name_low.contains(kw));
        if !(has_wireless_kw || (is_known_wireless_vid(cand.vid) && cand.has_vendor_coll)) {
            continue;
        }
        let mut kind = super::device_kind(&cand.name, false, None);
        if kind == DeviceKind::Other {
            if cand.usages.contains(&(0x01, 0x02)) {
                kind = DeviceKind::Mouse;
            } else if cand.usages.contains(&(0x01, 0x04)) || cand.usages.contains(&(0x01, 0x05)) {
                kind = DeviceKind::Gamepad;
            } else if cand.usages.contains(&(0x01, 0x06)) {
                kind = DeviceKind::Keyboard;
            } else {
                kind = DeviceKind::Receiver24G;
            }
        }
        let name = if cand.name.is_empty() {
            format!("2.4G 无线设备 ({:04X}:{:04X})", cand.vid, cand.pid)
        } else {
            cand.name
        };
        out.push(Device {
            id: format!("usb24g:{hw}"),
            name,
            battery: None,
            kind,
            reading: None,
            connected: true,
            ..Default::default()
        });
    }
    out
}

#[cfg(not(windows))]
pub(super) fn detect_unclaimed_24g_receivers(
    _existing: &[Device],
    _seen_groups: &HashSet<String>,
) -> Vec<Device> {
    Vec::new()
}

pub(super) fn parse_compx_17(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() >= 8 && r[0] == 0x08 && r[1] == 0x04 && r[6] > 0 && r[6] <= 100 {
        Some((r[6], r[7] == 1))
    } else {
        None
    }
}

fn read_passive_once(handle: &mut Handle, timeout_ms: u64, matcher: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        let rep = handle.read(deadline)?;
        if matcher(&rep) {
            return Some(rep);
        }
    }
    None
}

// ---------- 主扫描入口 ----------

#[cfg(windows)]
pub(super) fn read_brim_brands(
    now: Instant,
    book: &mut ReadBook,
    seen_groups: &mut HashSet<String>,
) -> Vec<Device> {
    if user_away() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let paths = enumerate_hid_paths();
    let mut infos: Vec<HidInfo> = Vec::new();
    for p in paths {
        let (vid, _) = parse_ids(&p);
        if !is_supported_vid(vid) {
            continue;
        }
        if let Some(info) = query_hid_info(&p, false) {
            infos.push(info);
        }
    }

    let mut groups_done: HashSet<String> = HashSet::new();

    for info in &infos {
        let grp = info
            .path
            .rsplit_once("#{")
            .map(|(l, _)| l.to_ascii_lowercase())
            .unwrap_or_else(|| info.path.to_ascii_lowercase());
        if groups_done.contains(&grp) || seen_groups.contains(&grp) {
            continue;
        }
        let hw = format!("{:04X}:{:04X}", info.vendor, info.product);
        let coll_key = format!(
            "{:04x}:{:04x}:{}",
            info.usage_page,
            info.usage,
            info.interface.map(|i| i as i32).unwrap_or(-1)
        );
        let kept_present = book.kept_collection(&hw).is_some_and(|k| k == coll_key);

        macro_rules! commit {
            ($way:expr, $dev:expr $(,)?) => {{
                book.answered(&hw, &coll_key, $way);
                groups_done.insert(grp.clone());
                seen_groups.insert(grp.clone());
                out.push($dev);
            }};
        }

        // 1. Keychron 8K Mice (0x3434, 0xFFC1/0x0001)
        if info.vendor == KEYCHRON_VID
            && info.usage_page == 0xFFC1
            && info.usage == 0x0001
            && !matches!(info.product, 0xD077 | 0x2801 | 0xD05B | 0xD078)
            && (info.output_len >= 64 || info.feature_len >= 64)
        {
            let ways = ["keychron.b3"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    if info.supports_report(0xB3, true) {
                        let req = padded_frame(info.output_len.max(64), &[0xB3, 0x06]);
                        if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_keychron_b4(r).is_some()) {
                            found = parse_keychron_b4(&rep);
                        }
                    } else if info.supports_feature(0xB3) {
                        let req = padded_frame(info.feature_len.max(64), &[0xB3, 0x06]);
                        let deadline = Instant::now() + Duration::from_millis(450);
                        handle.flush_queue();
                        if handle.set_feature(&req, deadline) {
                            while Instant::now() < deadline {
                                let Some(rep) = handle.read(deadline) else { break };
                                if let Some(v) = parse_keychron_b4(&rep) {
                                    found = Some(v);
                                    break;
                                }
                            }
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "keychron.b3",
                        make_device("keychron", &hw, info, "Keychron 无线鼠标", DeviceKind::Mouse, pct, Some(chg), now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 2. HyperX Pulsefire Mice (Haste / Dart / Haste 2 Wireless)
        if matches!(info.vendor, HYPERX_HP_VID | HYPERX_KINGSTON_VID)
            && info.usage_page == 0xFF00
            && info.usage == 0x0001
            && info.output_len >= 64
        {
            let is_heartbeat = matches!(
                (info.vendor, info.product),
                (HYPERX_KINGSTON_VID, 0x1727 | 0x16E1 | 0x16E2)
                    | (HYPERX_HP_VID, 0x0F8F | 0x048E | 0x028E)
            );
            let is_haste2 = info.vendor == HYPERX_HP_VID && matches!(info.product, 0x0D97 | 0x0F98);
            if is_heartbeat || is_haste2 {
                let way_name = if is_haste2 { "hyperx.50" } else { "hyperx.51" };
                let ways = [way_name];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let mut found: Option<(u8, Option<bool>)> = None;
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        if is_heartbeat {
                            let link_req = padded_frame(info.output_len.max(65), &[0x00, 0x46]);
                            let linked = write_read(&mut handle, &link_req, 300, |r| {
                                let s = strip_zero(r);
                                s.len() >= 5 && s[0] == 0x46
                            })
                            .map(|r| strip_zero(&r).get(4).copied().unwrap_or(0) == 1)
                            .unwrap_or(true);
                            if linked {
                                let bat_req = padded_frame(info.output_len.max(65), &[0x00, 0x51]);
                                if let Some(rep) = write_read(&mut handle, &bat_req, 400, |r| {
                                    let s = strip_zero(r);
                                    s.len() >= 6 && s[0] == 0x51 && s[3] == 0x03
                                }) {
                                    let s = strip_zero(&rep);
                                    let pct = s[4];
                                    if pct > 0 && pct <= 100 {
                                        found = Some((pct, Some(s[5] == 1 || s[5] == 2)));
                                    }
                                }
                            }
                        } else {
                            let bat_req = padded_frame(info.output_len.max(64), &[0x50, 0x02]);
                            if let Some(rep) = write_read(&mut handle, &bat_req, 400, |r| {
                                r.len() >= 4 && r[0] == 0x51 && r[1] == 0x02
                            }) {
                                let pct = rep[2];
                                if pct > 0 && pct <= 100 {
                                    let chg = match rep[3] {
                                        0 => Some(false),
                                        1 | 2 => Some(true),
                                        _ => None,
                                    };
                                    found = Some((pct, chg));
                                }
                            }
                        }
                    }
                    if let Some((pct, chg)) = found {
                        commit!(
                            way_name,
                            make_device("hyperx", &hw, info, "HyperX 无线鼠标", DeviceKind::Mouse, pct, chg, now),
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // 3. SteelSeries Headsets (Arctis 1/7X/7P/7+/Nova 3/5/Elite/Omni/GameBuds)
        if info.vendor == STEELSERIES_VID && info.output_len > 0 {
            let is_arctis_06 = info.usage_page == 0xFF43
                && matches!(info.product, 0x12B3 | 0x12B6 | 0x12D5 | 0x12D7);
            let is_b0 = info.usage_page == 0xFFC0
                && matches!(
                    info.product,
                    0x220E | 0x2212 | 0x2216 | 0x2236 | 0x2269 | 0x226D | 0x2232 | 0x2253 | 0x230A | 0x2244 | 0x2290
                );
            if is_arctis_06 || is_b0 {
                let way_name = if is_arctis_06 { "ss.hs.06" } else { "ss.hs.b0" };
                let ways = [way_name];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let mut found: Option<(u8, Option<bool>)> = None;
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        if is_arctis_06 {
                            let req = padded_frame(info.output_len.max(31), &[0x06, 0x12]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                                r.len() >= 4 && r[0] == 0x06 && r[1] == 0x12
                            }) {
                                if rep[2] != 0x01 && rep[3] > 0 && rep[3] <= 100 {
                                    found = Some((rep[3], None));
                                }
                            }
                        } else if matches!(info.product, 0x2244 | 0x2290) {
                            let req = padded_frame(info.output_len.max(64), &[0x01, 0xB0]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                                r.len() >= 16 && r[0] == 0x01 && r[1] == 0xB0
                            }) {
                                let pct = rep[6];
                                let offline = if info.product == 0x2244 { rep[14] == 0x01 } else { rep[15] == 0x01 };
                                let chg = if info.product == 0x2244 {
                                    rep[14] == 0x02 || rep[15] == 0x02
                                } else {
                                    rep[15] == 0x02
                                };
                                if !offline && pct > 0 && pct <= 100 {
                                    found = Some((pct, Some(chg)));
                                }
                            }
                        } else {
                            let req = padded_frame(info.output_len.max(65), &[0x00, 0xB0]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                                let s = strip_zero(r);
                                s.len() >= 7 && s[0] == 0xB0
                            }) {
                                let s = strip_zero(&rep);
                                match info.product {
                                    0x220E | 0x2212 | 0x2216 | 0x2236 => {
                                        if s[1] != 0x01 && s[2] <= 4 {
                                            let pct = (s[2] * 25).max(5);
                                            found = Some((pct, Some(s[3] == 0x01)));
                                        }
                                    }
                                    0x230A => {
                                        let l_out = s[3] == 0x03 && s[5] > 0 && s[5] <= 100;
                                        let r_out = s[4] == 0x03 && s[6] > 0 && s[6] <= 100;
                                        let pct = match (l_out, r_out) {
                                            (true, true) => Some(s[5].min(s[6])),
                                            (true, false) => Some(s[5]),
                                            (false, true) => Some(s[6]),
                                            _ => None,
                                        };
                                        if let Some(p) = pct {
                                            found = Some((p, None));
                                        }
                                    }
                                    _ => {
                                        // Nova 3P/3X/5/5X
                                        if s[1] != 0x02 && s[3] > 0 && s[3] <= 100 {
                                            found = Some((s[3], Some(s[4] == 0x01)));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some((pct, chg)) = found {
                        let kind = if info.product == 0x230A {
                            DeviceKind::Earbuds
                        } else {
                            DeviceKind::Headphones
                        };
                        commit!(
                            way_name,
                            make_device("steelseries-hs", &hw, info, "SteelSeries 无线耳机", kind, pct, chg, now),
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // 4. Corsair Void Headsets (0x1B1C)
        if info.vendor == CORSAIR_VID
            && info.usage_page >= 0xFF00
            && info.output_len > 0
            && matches!(
                info.product,
                0x0A55 | 0x0A0C | 0x0A2B | 0x1B23 | 0x1B25 | 0x1B27 | 0x0A14 | 0x0A16 | 0x0A1A | 0x0A51
            )
        {
            let ways = ["corsair.void"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(64), &[0xC9, 0x64]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_corsair_void(r).is_some()) {
                        found = parse_corsair_void(&rep);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "corsair.void",
                        make_device("corsair-void", &hw, info, "Corsair Void 无线耳机", DeviceKind::Headphones, pct, Some(chg), now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 5. Razer BlackShark V3 Family (0x1532, 0xFF14/0x0001)
        if info.vendor == RAZER_VID
            && info.usage_page == 0xFF14
            && info.usage == 0x0001
            && info.output_len >= 64
            && matches!(
                info.product,
                0x057A | 0x0579 | 0x0577 | 0x0576 | 0x101B | 0x101C | 0x0A55 | 0x0A4E | 0x0A58 | 0x0A51 | 0x101E | 0x101F
            )
        {
            let ways = ["razer.bsv3"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let is_cable = matches!(info.product, 0x0579 | 0x0576 | 0x101C | 0x0A4E | 0x0A51 | 0x101F);
                let transport = if is_cable { 0x00u8 } else { 0x80u8 };
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    if !is_cable {
                        let init = blackshark_v3_frame(0x00, 0x02);
                        let _ = handle.write(&init, Instant::now() + Duration::from_millis(200));
                        let chg_req = blackshark_v3_frame(0x00, 0x2A);
                        let _ = handle.write(&chg_req, Instant::now() + Duration::from_millis(200));
                    }
                    let req = blackshark_v3_frame(transport, 0x21);
                    if let Some(rep) = write_read(&mut handle, &req, 600, |r| parse_blackshark_v3(r).is_some()) {
                        found = parse_blackshark_v3(&rep);
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "razer.bsv3",
                        make_device("razer-bsv3", &hw, info, "Razer BlackShark V3", DeviceKind::Headphones, pct, None, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 6. Lofree (0x05AC:0x024F, 0xFF00/0x0002)
        if info.vendor == LOFREE_VID
            && info.product == 0x024F
            && info.usage_page == 0xFF00
            && info.usage == 0x0002
            && info.output_len >= 17
        {
            let ways = ["lofree.08"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let gate = lofree_frame(0x03);
                    let _ = write_read(&mut handle, &gate, 250, |r| r.len() >= 2 && r[0] == 0x08 && r[1] == 0x03);
                    let req = lofree_frame(0x04);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_lofree(r).is_some()) {
                        found = parse_lofree(&rep);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "lofree.08",
                        make_device("lofree", &hw, info, "Lofree 无线键盘", DeviceKind::Keyboard, pct, Some(chg), now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 7. Logitech Centurion Headsets (0x046D:0x0AF7, 0xFFA0)
        if info.vendor == LOGITECH_VID
            && info.product == 0x0AF7
            && info.usage_page == 0xFFA0
            && info.output_len >= 64
        {
            let ways = ["logi.centurion"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(
                        info.output_len.max(64),
                        &[0x51, 0x08, 0x00, 0x03, 0x1A, 0x00, 0x03, 0x00, 0x04, 0x0A],
                    );
                    if let Some(rep) = write_read(&mut handle, &req, 500, |r| parse_logitech_centurion(r).is_some()) {
                        found = parse_logitech_centurion(&rep);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "logi.centurion",
                        make_device("logi-centurion", &hw, info, "Logitech 无线耳机", DeviceKind::Headphones, pct, Some(chg), now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 8. AULA 狼蛛 Mice (0x38A6, 0xFFA8/0x0002)
        if info.vendor == AULA_VID
            && info.usage_page == 0xFFA8
            && info.usage == 0x0002
            && !matches!(info.product, 0x0030 | 0x28ED)
            && !info.product_name.to_ascii_lowercase().contains("boot")
            && info.output_len > 0
        {
            let ways = ["aula.81"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(32), &[0x0B, 0x81]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_aula_81(r).is_some()) {
                        found = parse_aula_81(&rep);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "aula.81",
                        make_device("aula", &hw, info, "AULA 狼蛛无线鼠标", DeviceKind::Mouse, pct, Some(chg), now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 9. ATK / VGN Official Families
        if info.vendor == VGN_VID && info.product == 0x1A01 && info.usage_page == 0xFF01 && info.output_len >= 64 {
            let ways = ["vgn.df3se"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(65), &[0x00, 0x55, 0x30]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        r.len() >= 10 && r[1] == 0x30 && r[9] != 1 && r[8] > 0 && r[8] <= 100
                    }) {
                        found = Some(rep[8]);
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "vgn.df3se",
                        make_device("vgn", &hw, info, "VGN 蜻蜓无线鼠标", DeviceKind::Mouse, pct, None, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        if info.vendor == ATK_VID && info.output_len > 0 {
            let is_hfd = info.usage_page == 0xFF60
                && info.usage == 0x0061
                && matches!(info.product, 0x111F | 0x114E | 0x1152 | 0x111E | 0x114D | 0x1151 | 0x1231);
            let is_nearlink = info.usage_page == 0xFFB2
                && info.usage == 0x0001
                && matches!(info.product, 0x108B | 0x108C | 0x1156 | 0x1179 | 0x11B5);
            let is_a9pm = info.usage_page == 0xFFA0
                && info.usage == 0x0002
                && matches!(info.product, 0x1147 | 0x1148 | 0x1196);
            if is_hfd || is_nearlink || is_a9pm {
                let way_name = if is_hfd {
                    "atk.hfd"
                } else if is_nearlink {
                    "atk.nearlink"
                } else {
                    "atk.a9pm"
                };
                let ways = [way_name];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let mut found: Option<(u8, Option<bool>, DeviceKind)> = None;
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        if is_hfd {
                            let req = padded_frame(info.output_len.max(33), &[0x00, 0x02, 0x96, 0x24]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                                let s = strip_zero(r);
                                s.len() >= 5 && s[0] == 0x02 && s[1] == 0x96 && s[2] == 0x24
                            }) {
                                let s = strip_zero(&rep);
                                if s[3] > 0 && s[3] <= 100 {
                                    found = Some((s[3], Some(s[4] != 0), DeviceKind::Keyboard));
                                }
                            }
                        } else if is_nearlink {
                            let rep_id = if info.supports_report(5, true) { 5u8 } else { 4u8 };
                            let req = padded_frame(info.output_len.max(16), &[rep_id, 0x00, 0x00, 0x1A]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| r.len() >= 10 && r[3] == 0x1A) {
                                if rep[8] > 0 && rep[8] <= 100 {
                                    found = Some((rep[8], Some(rep[9] != 0), DeviceKind::Mouse));
                                }
                            }
                        } else {
                            let req = padded_frame(info.output_len.max(32), &[0x0B, 0x13]);
                            if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                                r.len() >= 21 && r[0] == 0x0B && r[1] == 0x13
                            }) {
                                let is_rx = matches!(info.product, 0x1148 | 0x1196);
                                if (!is_rx || rep[20] == 1) && rep[18] > 0 && rep[18] <= 100 {
                                    found = Some((rep[18], Some(rep[17] != 0), DeviceKind::Mouse));
                                }
                            }
                        }
                    }
                    if let Some((pct, chg, kind)) = found {
                        commit!(
                            way_name,
                            make_device("atk", &hw, info, "ATK 无线外设", kind, pct, chg, now),
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // 10. MCHOSE V9 Pro (0x291D:0x385D)
        if info.vendor == MCHOSE_VID && info.product == 0x385D && info.output_len >= 64 {
            let ways = ["mchose.v9"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(64), &[0x55, 0x65, 0x01]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        let s = strip_zero(r);
                        s.len() >= 6 && s[0] == 0x55 && s[1] == 0x65
                    }) {
                        let s = strip_zero(&rep);
                        let pct = s[4];
                        if pct > 0 && pct <= 100 {
                            found = Some((pct, Some(s[5] == 1)));
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "mchose.v9",
                        make_device("mchose", &hw, info, "MCHOSE 无线耳机", DeviceKind::Headphones, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 11. Scyrox Mice (0x395A, 0xFF00/0x02)
        if info.vendor == SCYROX_VID
            && info.usage_page == 0xFF00
            && info.usage == 0x0002
            && matches!(info.product, 0x0006 | 0x000B | 0x000C | 0x000E)
            && info.output_len >= 64
        {
            let ways = ["scyrox.08"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(64), &[0x08, 0x2E, 0x00, 0x03]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        let s = strip_zero(r);
                        s.len() >= 8 && s[0] == 0x08 && s[1] == 0x2E
                    }) {
                        let s = strip_zero(&rep);
                        let pct = s[6];
                        if pct > 0 && pct <= 100 {
                            found = Some((pct, Some(s[7] == 1)));
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "scyrox.08",
                        make_device("scyrox", &hw, info, "Scyrox 无线鼠标", DeviceKind::Mouse, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 12. Darmoshark 达摩鲨 (Telink 0x248A & Nordic 0x1915)
        if info.vendor == TELINK_VID
            && matches!(info.product, 0xFF30 | 0xFF12 | 0xFF10)
            && info.usage_page == 0x008C
            && info.usage == 0x0001
            && info.feature_len >= 20
        {
            let ways = ["darmoshark.51"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let is_rx = info.product == 0xFF30;
                    if is_rx {
                        let bond = padded_frame(info.feature_len.max(20), &[0x51, 0x03]);
                        let _ = feature_write_read(&mut handle, &bond, 0x51, 20, 300);
                    }
                    let req = padded_frame(info.feature_len.max(20), &[0x51, 0x06]);
                    if let Some(rep) = feature_write_read(&mut handle, &req, 0x51, 80, 450) {
                        if rep.len() >= 13 && rep[0] == 0x51 && rep[1] == 0x06 && rep[4] == 0x8A && rep[5] == 0x24 {
                            let pct = rep[11];
                            if pct > 0 && pct <= 100 {
                                let chg = Some((rep[12] & 0x03) == 1 || (rep[12] & 0x03) == 2);
                                found = Some((pct, chg));
                            }
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "darmoshark.51",
                        make_device("darmoshark", &hw, info, "Darmoshark 无线鼠标", DeviceKind::Mouse, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        if info.vendor == NORDIC_VID
            && matches!(info.product, 0x0723 | 0x073C)
            && info.usage_page == 0xFF0A
            && info.usage == 0x0001
            && info.output_len >= 64
        {
            let ways = ["darmoshark.m3s"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req_type = if info.product == 0x0723 { 0x41u8 } else { 0x01u8 };
                    let mut payload = [0u8; 64];
                    payload[0] = req_type;
                    payload[2] = 0x81;
                    payload[3] = 0x01;
                    let sum: u8 = payload[..63].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                    payload[63] = 0xA1u8.wrapping_sub(sum);
                    let mut req = vec![0u8; info.output_len.max(65)];
                    if req.len() >= 65 {
                        req[1..65].copy_from_slice(&payload);
                    } else {
                        req[..64].copy_from_slice(&payload);
                    }
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        let s = strip_zero(r);
                        s.len() >= 12 && (s[0] & 0xBF) == 0x01 && s[3] == 0x01
                    }) {
                        let s = strip_zero(&rep);
                        let pct = if s[6] == 0x15 && s[7] == 0x19 { s[11] } else { s[6] };
                        if pct > 0 && pct <= 100 {
                            found = Some(pct);
                        }
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "darmoshark.m3s",
                        make_device("darmoshark-m3s", &hw, info, "Darmoshark M3S Pro", DeviceKind::Mouse, pct, None, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 13. Flydigi 飞智 Controllers (0x37D7, excluding CD2 dock 0x6001)
        if info.vendor == FLYDIGI_VID
            && info.product != 0x6001
            && matches!(info.usage_page, 0xFFA0 | 0xA0FF)
            && info.usage == 0x0001
            && info.output_len > 0
        {
            let ways = ["flydigi.info"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let rep_id = if info.supports_report(0x03, true) { 0x03u8 } else { 0x00u8 };
                    let req = padded_frame(info.output_len.max(32), &[rep_id, 0x5A, 0xA5, 0x01, 0x02, 0x00]);
                    if let Some(rep) = write_read(&mut handle, &req, 500, |r| {
                        parse_flydigi_info(r, info.product == 0x2502).is_some()
                    }) {
                        found = parse_flydigi_info(&rep, info.product == 0x2502);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "flydigi.info",
                        make_device("flydigi", &hw, info, "飞智无线手柄", DeviceKind::Gamepad, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 14. WOBKEY Rainy75 V2 / Rainy98 (0x36B0, 0xFF60/0x0061)
        if info.vendor == WOB_VID
            && matches!(info.product, 0x3071 | 0x3075 | 0x3091 | 0x3098)
            && info.usage_page == 0xFF60
            && info.usage == 0x0061
            && info.output_len >= 64
        {
            let ways = ["wob.be"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let is_rx = matches!(info.product, 0x3071 | 0x3091);
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let flen = info.output_len.max(257);
                    if is_rx {
                        let open = padded_frame(flen, &[0x00, 0xBE, 0x93, 0x05, 0x01, 0xED]);
                        let _ = handle.write(&open, Instant::now() + Duration::from_millis(250));
                        std::thread::sleep(Duration::from_millis(180));
                    }
                    let req = padded_frame(flen, &[0x00, 0xBE, 0xBB, 0x04, 0xED]);
                    if let Some(rep) = write_read(&mut handle, &req, 600, |r| {
                        let s = strip_zero(r);
                        s.len() >= 6 && s[0] == 0xBE && s[1] == 0xBB && (s[2] == 0x04 || s[2] == 0x06)
                    }) {
                        let s = strip_zero(&rep);
                        let pct = s[3];
                        if pct > 0 && pct <= 100 {
                            let chg = match s[4] {
                                0 => Some(false),
                                1 | 2 => Some(true),
                                _ => None,
                            };
                            found = Some((pct, chg));
                        }
                    }
                    if is_rx {
                        let close = padded_frame(flen, &[0x00, 0xBE, 0x93, 0x05, 0x00, 0xED]);
                        let _ = handle.write(&close, Instant::now() + Duration::from_millis(200));
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "wob.be",
                        make_device("wob", &hw, info, "WOBKEY Rainy 键盘", DeviceKind::Keyboard, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 15. Sony INZONE & PULSE (0x054C)
        if info.vendor == SONY_VID {
            if info.usage_page == 0xFF04
                && matches!(info.product, 0x0EBF | 0x0FA8 | 0x0EC2)
                && info.output_len >= 14
            {
                let ways = ["sony.inzone"];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let mut found = None;
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        let req = padded_frame(
                            info.output_len.max(14),
                            &[0x02, 0x0C, 0x01, 0x00, 0xFC, 0x08, 0x96, 0xC3, 0x41, 0x04, 0x01, 0x02, 0x00],
                        );
                        if let Some(rep) = write_read(&mut handle, &req, 500, |r| {
                            r.len() >= 15 && r[0] == 0x02 && r[4] == 0xFD
                        }) {
                            let pct = rep[12];
                            if pct > 0 && pct <= 100 {
                                found = Some((pct, Some(rep[13] != 0)));
                            }
                        }
                    }
                    if let Some((pct, chg)) = found {
                        let kind = if info.product == 0x0EC2 {
                            DeviceKind::Earbuds
                        } else {
                            DeviceKind::Headphones
                        };
                        commit!(
                            "sony.inzone",
                            make_device("sony-inzone", &hw, info, "Sony INZONE 无线耳机", kind, pct, chg, now),
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            } else if matches!(info.product, 0x0ECC | 0x0ED0) && info.supports_feature(0xB0) {
                let ways = ["sony.pulse"];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let mut found = None;
                    if let Some(mut handle) = info.open_rw_or_zero(false) {
                        if let Some(rep) = handle.get_feature(0xB0, Instant::now() + Duration::from_millis(400)) {
                            if rep.len() >= 10 && rep[0] == 0xB0 {
                                let pct = rep[5];
                                if pct > 0 && pct <= 100 {
                                    found = Some((pct, Some(rep[6] != 0)));
                                }
                            }
                        }
                    }
                    if let Some((pct, chg)) = found {
                        commit!(
                            "sony.pulse",
                            make_device("sony-pulse", &hw, info, "Sony PULSE 无线耳机", DeviceKind::Headphones, pct, chg, now),
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // 16. Edifier 漫步者 (0x2D99:0xE049, 0xFF14)
        if info.vendor == EDIFIER_VID && info.product == 0xE049 && info.usage_page == 0xFF14 && info.output_len > 0 {
            let ways = ["edifier.2e"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(16), &[0x2E, 0xAA, 0xEC, 0xD0, 0x00, 0x00, 0x66]);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_edifier(r).is_some()) {
                        found = parse_edifier(&rep);
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "edifier.2e",
                        make_device("edifier", &hw, info, "Edifier 无线耳机", DeviceKind::Headphones, pct, None, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 17. Ninjutso Mice (0x093A)
        if info.vendor == NINJUTSO_VID
            && matches!(info.product, 0xEB01 | 0xEB02 | 0xEB03 | 0xE010 | 0xE020 | 0xE021 | 0xEA01)
            && info.feature_len >= 8
        {
            let ways = ["ninjutso.06"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.feature_len.max(8), &[0x06, 0x12, 0x00, 0x00, 0x01]);
                    if let Some(rep) = feature_write_read(&mut handle, &req, 0x06, 30, 400) {
                        if rep.len() >= 8 && rep[0] == 0x06 && rep[1] == 0x12 {
                            let pct = rep[5];
                            if pct > 0 && pct <= 100 {
                                found = Some((pct, Some(rep[6] != 0)));
                            }
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "ninjutso.06",
                        make_device("ninjutso", &hw, info, "Ninjutso 无线鼠标", DeviceKind::Mouse, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 18. RK Keyboard (0x258A: 0x01BB / 0x0233, 0xFF02)
        if info.vendor == SINOWEALTH_VID
            && matches!(info.product, 0x01BB | 0x0233)
            && info.usage_page == 0xFF02
            && info.output_len >= 20
        {
            let ways = ["rk.13"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let mut req = vec![0u8; info.output_len.max(20)];
                    req[0] = 0x13;
                    req[1] = 0x4A;
                    req[2] = 0x01;
                    let sum: u8 = req[..19].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                    req[19] = sum;
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        r.len() >= 8 && r[0] == 0x13 && r[1] == 0x4A
                    }) {
                        let pct = rep[5];
                        if pct > 0 && pct <= 100 {
                            found = Some((pct, Some(rep[6] != 0)));
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "rk.13",
                        make_device("rk", &hw, info, "RK 无线键盘", DeviceKind::Keyboard, pct, chg, now),
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 19. BrimDeck Dongles: Compx 17-byte 0x08/0x04 (ATK/VXE/VGN/Pulsar/Lamzu/Zaopin/Scyrox/Dareu/Corsair Sabre v2 Pro)
        if matches!(
            info.vendor,
            ATK_VID | VGN_VID | PULSAR_VID | LAMZU_VID | ZAOPIN_VID | SCYROX_VID | DAREU_VID | COMPX_VID | CORSAIR_VID
        ) && ((info.usage_page == 0xFF02 && info.usage == 0x0002 && info.output_len >= 17 && info.supports_report(0x08, true))
            || (info.vendor == ATK_VID && matches!(info.product, 0x1119 | 0x111A) && info.usage_page == 0xFF04 && info.supports_feature(0x08)))
        {
            let ways = ["dongle.compx17"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                let frame = compx_17_frame(0x04);
                if info.usage_page == 0xFF04 {
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        if let Some(rep) = feature_write_read(&mut handle, &frame, 0x08, 35, 450) {
                            found = parse_compx_17(&rep);
                        }
                    }
                } else if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.output_len.max(17), &frame);
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| parse_compx_17(r).is_some()) {
                        found = parse_compx_17(&rep);
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "dongle.compx17",
                        make_device("compx", &hw, info, "2.4G 无线鼠标", DeviceKind::Mouse, pct, Some(chg), now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 20. BrimDeck Dongles: AULA / MCHOSE / LINGBAO / KZZI 2.4GHz Keyboards (3554:FA09, 0xFF02/0x0002, report 0x13)
        if info.vendor == COMPX_VID
            && info.product == 0xFA09
            && info.usage_page == 0xFF02
            && info.usage == 0x0002
            && info.output_len >= 20
        {
            let ways = ["dongle.aula3554"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let mut req = vec![0u8; info.output_len.max(20)];
                    req[0] = 0x13;
                    req[1] = 0x04;
                    let sum: u8 = req[..19].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                    req[19] = 0x55u8.wrapping_sub(sum);
                    if let Some(rep) = write_read(&mut handle, &req, 500, |r| {
                        r.len() >= 9 && r[0] == 0x13 && r[1] == 0x04 && r[7] > 0 && r[7] <= 100
                    }) {
                        found = Some((rep[7], Some(rep[8] == 1)));
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "dongle.aula3554",
                        make_device("aula-kb", &hw, info, "2.4G 无线机械键盘", DeviceKind::Keyboard, pct, chg, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 21. BrimDeck Dongles: ATK / VXE / VGN Nordic 64-byte 0x08 0x72 (0x373B, 0xFF05)
        if info.vendor == ATK_VID
            && info.usage_page == 0xFF05
            && info.output_len >= 64
            && info.supports_report(0x08, true)
        {
            let ways = ["dongle.atk72"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let mut req = vec![0u8; info.output_len.max(64)];
                    req[0] = 0x08;
                    req[1] = 0x72;
                    req[4] = 0x01;
                    req[5] = 0x02;
                    if let Some(rep) = write_read(&mut handle, &req, 450, |r| {
                        r.len() >= 9 && r[1] == 0x72 && r[2] == 0x00 && r[7] > 0 && r[7] <= 100
                    }) {
                        found = Some(rep[7]);
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "dongle.atk72",
                        make_device("atk-nordic", &hw, info, "ATK 无线鼠标", DeviceKind::Mouse, pct, None, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 22. BrimDeck Dongles: VGN / ATK Evision 64-byte Keyboards (320F:5088 & 373B on 0xFF1C, report 0x04)
        if ((info.vendor == VGN_KB_VID && info.product == 0x5088) || info.vendor == ATK_VID)
            && info.usage_page == 0xFF1C
            && info.output_len >= 64
        {
            let ways = ["dongle.evision1a"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let mut req = vec![0u8; info.output_len.max(64)];
                    req[0] = 0x04;
                    req[3] = 0x1A;
                    req[4] = 0x06;
                    if let Some(rep) = write_read(&mut handle, &req, 1200, |r| {
                        r.len() >= 10 && r[0] == 0x04 && r[3] == 0x1A && r[8] > 0 && r[8] <= 100 && r != req.as_slice()
                    }) {
                        found = Some((rep[8], Some(rep[9] != 0)));
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "dongle.evision1a",
                        make_device("evision-kb", &hw, info, "无线机械键盘", DeviceKind::Keyboard, pct, chg, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 23. BrimDeck Dongles: Endgame Gear (3367, 0xFF01, feature 0xA1 B4)
        if info.vendor == ENDGAME_VID && info.usage_page == 0xFF01 && info.supports_feature(0xA1) {
            let ways = ["dongle.endgame"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.feature_len.max(17), &[0xA1, 0xB4]);
                    if let Some(rep) = feature_write_read(&mut handle, &req, 0xA1, 35, 450) {
                        if rep.len() >= 17 && rep[0] == 0xA1 && rep[1] == 0x01 && rep[16] > 0 && rep[16] <= 100 {
                            found = Some(rep[16]);
                        }
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "dongle.endgame",
                        make_device("endgame", &hw, info, "Endgame Gear 无线鼠标", DeviceKind::Mouse, pct, None, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 24. BrimDeck Dongles: VAXEE & Pulsar vMouse (3057 / 3710, 0xFF05, feature 0x0E)
        if (info.vendor == VAXEE_VID
            || (info.vendor == PULSAR_VID && matches!(info.product, 0x9604 | 0x5602 | 0x9605)))
            && info.usage_page == 0xFF05
            && info.supports_feature(0x0E)
        {
            let ways = ["dongle.vaxee"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.feature_len.max(8), &[0x0E, 0xA5, 0x0B, 0x01, 0x01]);
                    if let Some(rep) = feature_write_read(&mut handle, &req, 0x0E, 35, 450) {
                        if rep.len() >= 6 && rep[0] == 0x0E && rep[5] > 0 && rep[5] <= 20 {
                            found = Some(rep[5] * 5);
                        }
                    }
                }
                if let Some(pct) = found {
                    commit!(
                        "dongle.vaxee",
                        make_device("vaxee", &hw, info, "无线鼠标", DeviceKind::Mouse, pct, None, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 25. BrimDeck Dongles: Nordic Sora V2 / Sprime PM1 (1915, 0xFFA0, feature 0x05)
        if info.vendor == NORDIC_VID
            && matches!(
                info.product,
                0xAE1C | 0xAE11 | 0xAE12 | 0xAE13 | 0xAE14 | 0xAE15 | 0xAE16 | 0xAE8A | 0xAE8C
                    | 0xAC1C | 0xAD8C | 0xAC11 | 0xAC12 | 0xAC13
            )
            && info.usage_page == 0xFFA0
            && info.supports_feature(0x05)
        {
            let ways = ["dongle.nordic05"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let is_cable = matches!(
                    info.product,
                    0xAE11 | 0xAE12 | 0xAE13 | 0xAE14 | 0xAE15 | 0xAE16 | 0xAC11 | 0xAC12 | 0xAC13
                );
                let mut found = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let req = padded_frame(info.feature_len.max(32), &[0x05, 0x15, 0x00, 0x00, 0x01]);
                    if let Some(rep) = feature_write_read(&mut handle, &req, 0x05, 90, 450) {
                        if rep.len() >= 13 && rep[0] == 0x05 && rep[9] <= 100 {
                            let full = rep[11] != 0;
                            if is_cable || rep[12] != 0 {
                                let pct = if rep[9] == 0 && (full || (is_cable && rep[10] != 0)) {
                                    100
                                } else {
                                    rep[9]
                                };
                                if pct > 0 {
                                    found = Some((pct, Some(rep[10] != 0 || full)));
                                }
                            }
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "dongle.nordic05",
                        make_device("nordic", &hw, info, "Ninjutso / Sprime 无线鼠标", DeviceKind::Mouse, pct, chg, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 27. BrimDeck Report04Status: HECATE G3M PRO (320F:706E 2.4G / 320F:706B 有线), AULA V9Pro+/Vision, CHERRY MX 2.0S
        if info.usage_page == 0xFF1C && info.usage == 0x0092 && info.input_len >= 64 && info.output_len >= 64 {
            let trimmed_name = info.product_name.trim();
            let is_hecate_g3m = info.vendor == VGN_KB_VID && matches!(info.product, 0x706E | 0x706B);
            let is_aula_v9p = info.vendor == VGN_KB_VID
                && info.product == 0x22BA
                && trimmed_name.eq_ignore_ascii_case("AULA-V9Pro+");
            let is_aula_vision = info.vendor == VGN_KB_VID
                && !is_aula_v9p
                && trimmed_name.len() >= 4
                && trimmed_name[..4].eq_ignore_ascii_case("AULA")
                && matches!(info.product, 0x22BA | 0x22A0 | 0x22B6 | 0x22B7 | 0x22B8);
            let is_cherry_mx2 = info.vendor == CHERRY_VID
                && matches!(info.product, 0x01E0 | 0x01DE)
                && (trimmed_name.eq_ignore_ascii_case("MX 2.0S Pro Dongle")
                    || trimmed_name.eq_ignore_ascii_case("MX 2.0S WL Pro")
                    || trimmed_name.is_empty());

            if is_hecate_g3m {
                let is_receiver = info.product == 0x706E;
                let frame_len = info.output_len.max(64);
                let mut found: Option<(u8, Option<bool>)> = None;
                let mut standby = false;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let mut should_query = true;
                    if is_receiver {
                        let ping = padded_frame(frame_len, &g3m_report4_frame(0xAA, 0, 0));
                        if let Some(rep) = write_read(&mut handle, &ping, 350, |r| {
                            r.len() >= 9 && r[0] == 0x04 && r[3] == 0xAA
                        }) {
                            if rep[8] == 0x00 {
                                // 接收器健康但鼠标处于休眠/待机态：不要写入 ReadBook 失败退避
                                standby = true;
                                should_query = false;
                            }
                        }
                    }
                    if should_query {
                        let bat_req = padded_frame(frame_len, &g3m_report4_frame(0x1A, 6, 0));
                        let rep_opt = write_read(&mut handle, &bat_req, 500, |r| {
                            r.len() >= 10 && r[0] == 0x04 && (r[3] == 0x1A || r[3] == 0xFF)
                        });
                        let final_rep = match rep_opt {
                            Some(ref r) if r[3] == 0xFF => {
                                let open_req = padded_frame(frame_len, &g3m_report4_frame(0x01, 0, 0));
                                let _ = write_read(&mut handle, &open_req, 350, |r| {
                                    r.len() >= 4 && r[0] == 0x04
                                });
                                let r2 = write_read(&mut handle, &bat_req, 500, |r| {
                                    r.len() >= 10 && r[0] == 0x04 && (r[3] == 0x1A || r[3] == 0xFF)
                                });
                                let close_req = padded_frame(frame_len, &g3m_report4_frame(0x02, 0, 0));
                                let _ = handle.write(&close_req, Instant::now() + Duration::from_millis(200));
                                r2
                            }
                            other => other,
                        };
                        if let Some(rep) = final_rep {
                            if rep[3] == 0x1A && rep[7] != 0xFE && rep[7] != 0xFF && rep[8] > 0 && rep[8] <= 100 {
                                let chg = (rep.len() > 9 && rep[9] <= 1).then_some(rep[9] == 1);
                                found = Some((rep[8], chg));
                            } else {
                                standby = true;
                            }
                        } else if is_receiver {
                            standby = true;
                        }
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "report04.status",
                        make_device("hecate-g3m", &hw, info, "G3M PRO", DeviceKind::Mouse, pct, chg, now)
                    );
                    continue;
                } else if standby {
                    groups_done.insert(grp.clone());
                    seen_groups.insert(grp.clone());
                    let name = if trimmed_name.is_empty() {
                        "G3M PRO".to_owned()
                    } else {
                        trimmed_name.to_owned()
                    };
                    out.push(Device {
                        id: format!("hecate-g3m:{hw}"),
                        name,
                        battery: None,
                        kind: DeviceKind::Mouse,
                        reading: None,
                        connected: true,
                        ..Default::default()
                    });
                    continue;
                }
            } else if is_aula_v9p || is_aula_vision || is_cherry_mx2 {
                let ways = ["report04.status"];
                let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
                if plan.kind != PlanKind::None {
                    let frame_len = info.output_len.max(64);
                    let req: Vec<u8> = if is_cherry_mx2 {
                        padded_frame(frame_len, &g3m_report4_frame(0x1A, 6, 0))
                    } else if is_aula_v9p {
                        padded_frame(frame_len, &[0x04, 0x00, 0x00, 0x1A, 0x00])
                    } else {
                        let is_cable = matches!(info.product, 0x22B6 | 0x22B7 | 0x22B8);
                        padded_frame(frame_len, &[0x04, 0x00, 0x00, 0x1A, if is_cable { 0x38 } else { 0x18 }])
                    };
                    let mut found: Option<(u8, Option<bool>)> = None;
                    if let Some(mut handle) = info.open_rw_or_zero(true) {
                        let timeout = if is_cherry_mx2 { 1000 } else { 700 };
                        if let Some(rep) = write_read(&mut handle, &req, timeout, |r| {
                            r.len() >= 10 && r[0] == 0x04 && r[3] == 0x1A && r[8] > 0 && r[8] <= 100
                        }) {
                            if is_cherry_mx2 {
                                if rep[1] == 0x20 && rep[2] == 0x00 && rep[4] == 0x06 && rep[7] == 0 && rep[9] <= 1 {
                                    found = Some((rep[8], Some(rep[9] == 1)));
                                }
                            } else if is_aula_v9p {
                                if rep[1] == 0x00 && rep[2] == 0x00 && rep[9] <= 1 {
                                    found = Some((rep[8], Some(rep[9] == 1)));
                                }
                            } else if rep[1] == 0x00 && rep[2] == 0x00 {
                                found = Some((rep[8], Some(rep[9] == 1)));
                            }
                        }
                    }
                    if let Some((pct, chg)) = found {
                        let (prefix, fb, kind) = if is_cherry_mx2 {
                            ("cherry-mx2s", "CHERRY MX 2.0S WL Pro", DeviceKind::Keyboard)
                        } else if is_aula_v9p {
                            ("aula-v9", "AULA V9Pro+", DeviceKind::Mouse)
                        } else {
                            ("aula-v9", "AULA 无线鼠标", DeviceKind::Mouse)
                        };
                        commit!(
                            "report04.status",
                            make_device(prefix, &hw, info, fb, kind, pct, chg, now)
                        );
                        continue;
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // 28. BrimDeck Dongles.StatusBlock: HECATE G5M Pro (35BB:D00B) & CHERRY PIXIU75 (046A:01E4/01E2)
        if info.usage_page == 0xFF1C
            && info.usage == 0x0092
            && info.output_len >= 64
            && ((info.vendor == HECATE_VID && info.product == 0xD00B)
                || (info.vendor == CHERRY_VID && matches!(info.product, 0x01E4 | 0x01E2)))
        {
            let ways = ["dongle.status_block"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let is_cherry = info.vendor == CHERRY_VID;
                let req = padded_frame(info.output_len.max(64), &[0x04, 0x00, 0x00, 0x1A, if is_cherry { 0x04 } else { 0x00 }]);
                let mut found: Option<(u8, Option<bool>)> = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    if let Some(rep) = write_read(&mut handle, &req, 700, |r| {
                        r.len() >= 10 && r[0] == 0x04 && r[3] == 0x1A && r[8] <= 100
                    }) {
                        let chg = if is_cherry { (rep[9] & 0x01) != 0 } else { rep[9] == 1 };
                        found = Some((rep[8], Some(chg)));
                    }
                }
                if let Some((pct, chg)) = found {
                    let (prefix, fb, kind) = if is_cherry {
                        ("cherry-pixiu", "CHERRY PIXIU75", DeviceKind::Keyboard)
                    } else {
                        ("hecate-g5m", "HECATE G5M Pro", DeviceKind::Mouse)
                    };
                    commit!(
                        "dongle.status_block",
                        make_device(prefix, &hw, info, fb, kind, pct, chg, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 29. BrimDeck RapooGen1 (24AE:1231/4431) & Rapoo Office Receivers (0xBA query on 0xFF00..0xFFFF, usage 0x000E)
        if info.vendor == RAPOO_VID
            && info.usage_page >= 0xFF00
            && info.output_len >= 8
            && (matches!(info.product, 0x1231 | 0x4431)
                || info.usage == 0x000E
                || info.output_ids.contains(&0xBA))
        {
            let ways = ["dongle.rapoo_ba"];
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                let is_cable = info.product == 0x4431;
                let req = padded_frame(info.output_len.max(8), &[0xBA, if is_cable { 0xFF } else { 0xA5 }, 0xAA]);
                let mut found: Option<(u8, Option<bool>)> = None;
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    if let Some(rep) = write_read(&mut handle, &req, 700, |r| {
                        let at = if r.len() > 1 && r[0] == 0xBA { 1 } else { 0 };
                        r.len() >= at + 3 && r[at] == 0x01 && matches!(r[at + 1], 1 | 2)
                    }) {
                        let at = if rep.len() > 1 && rep[0] == 0xBA { 1 } else { 0 };
                        found = Some((rep[at + 2].min(100), Some(rep[at + 1] == 2)));
                    }
                }
                if let Some((pct, chg)) = found {
                    commit!(
                        "dongle.rapoo_ba",
                        make_device("rapoo", &hw, info, "雷柏无线鼠标", DeviceKind::Mouse, pct, chg, now)
                    );
                    continue;
                } else {
                    book.silent(&hw, &coll_key, plan.kind, now);
                }
            }
        }

        // 26. BrimDeck Pushes: ATTACK SHARK / DELUX / Inphic / AULA SC650 (1D57:FA60/FA62/FA65) & Rapoo (24AE) & JBL / Pulse3D / AulaG9
        if (info.vendor == BEKEN_VID && matches!(info.product, 0xFA60 | 0xFA62 | 0xFA65))
            || (info.vendor == RAPOO_VID && info.input_len >= 9)
            || (info.vendor == AULA_VID && info.product == 0x0030 && info.usage_page == 0xFFAB)
            || (info.vendor == JBL_VID && info.product == 0x2088 && info.usage_page == 0xFF13)
            || (info.vendor == SONY_VID && info.product == 0x0D5E && info.usage_page == 0xFF01)
            || (info.vendor == HYPERX_HP_VID && info.product == 0x0AC1 && info.usage_page == 0xFF90)
        {
            if let Some(mut handle) = info.open_read_only() {
                if let Some(rep) = read_passive_once(&mut handle, 180, |r| {
                    if info.vendor == BEKEN_VID {
                        r.len() >= 5 && r[0] == 0x03 && (r[2] == 0x40 || r[2] == 0x41) && r[4] > 0 && r[4] <= 100
                    } else if info.vendor == RAPOO_VID {
                        (r.len() >= 9 && r[0] == 0x07 && r[8] >= 2 && r[8] <= 100)
                            || (r.len() >= 9 && r[0] == 0xBD && r[1] == 0x01 && r[8] > 0 && r[8] <= 100)
                    } else if info.vendor == AULA_VID {
                        r.len() >= 8 && r[0] == 0xAB && r[1] == 0x47 && r[2] == 0x4D && r[3] == 0x86 && r[6] > 0 && r[6] <= 100
                    } else if info.vendor == JBL_VID {
                        r.len() >= 2 && r[0] == 0x08 && r[1] > 0 && r[1] <= 100
                    } else if info.vendor == SONY_VID {
                        r.len() >= 5 && r[0] == 0xB0 && (r[4] & 0x08) != 0 && r[3] > 0 && r[3] <= 100
                    } else {
                        r.len() >= 4 && ((r[0] == 0xFB && r[1] == 0x13 && r[3] > 0 && r[3] <= 100) || (r[0] == 0x51 && r[1] == 0x02 && r[2] > 0 && r[2] <= 100))
                    }
                }) {
                    let parsed = if info.vendor == BEKEN_VID {
                        let tenths = matches!(rep[1], 0x10 | 0x85) && rep[4] <= 10;
                        let pct = if tenths { rep[4] * 10 } else { rep[4] };
                        let chg = Some(matches!(rep[3], 0x02 | 0x03 | 0x80));
                        Some((pct, chg, DeviceKind::Mouse, "2.4G 无线鼠标"))
                    } else if info.vendor == RAPOO_VID {
                        let (pct, chg) = if rep[0] == 0x07 {
                            (rep[8], Some(rep[7] == 2 || rep[7] == 3))
                        } else {
                            (rep[8], Some(rep[7] == 2))
                        };
                        Some((pct, chg, DeviceKind::Mouse, "雷柏无线外设"))
                    } else if info.vendor == AULA_VID {
                        Some((rep[6], Some(rep[7] == 0x02), DeviceKind::Mouse, "AULA G9"))
                    } else if info.vendor == JBL_VID {
                        Some((rep[1], None, DeviceKind::Headphones, "JBL 无线耳机"))
                    } else if info.vendor == SONY_VID {
                        Some((rep[3], None, DeviceKind::Headphones, "Sony PULSE 3D"))
                    } else {
                        let pct = if rep[0] == 0xFB { rep[3] } else { rep[2] };
                        Some((pct, None, DeviceKind::Headphones, "HyperX Cloud Flight 2"))
                    };
                    if let Some((pct, chg, kind, fb)) = parsed {
                        commit!(
                            "push.passive",
                            make_device("push", &hw, info, fb, kind, pct, chg, now)
                        );
                        continue;
                    }
                }
            }
        }
    }

    out
}

#[cfg(not(windows))]
pub(super) fn read_brim_brands(
    _now: Instant,
    _book: &mut ReadBook,
    _seen_groups: &mut HashSet<String>,
) -> Vec<Device> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_brim_brand_frames() {
        let mut kc = [0u8; 21];
        kc[0] = 0xB4;
        kc[1] = 0x06;
        kc[20] = 0x80 | 76;
        assert_eq!(parse_keychron_b4(&kc), Some((76, true)));

        assert_eq!(parse_corsair_void(&[0x00, 0x64, 0x00, 0x80 | 64, 0xB1, 0x00]), Some((64, true)));
        assert_eq!(parse_lofree(&[0x08, 0x04, 0, 0, 0, 0, 88, 1]), Some((88, true)));
        assert_eq!(parse_edifier(&[0x2F, 0xBB, 0xEC, 0xD0, 0x00, 0x01, 75 ^ 0xA5]), Some(75));

        let mut fg = [0u8; 16];
        fg[0] = 0x5A;
        fg[1] = 0xA5;
        fg[2] = 0x01;
        fg[11] = 0x14; // charging, step 4 -> 80%
        assert_eq!(parse_flydigi_info(&fg, false), Some((80, Some(true))));
    }

    #[test]
    fn builds_g3m_report4_checksum_frames() {
        let ping = g3m_report4_frame(0xAA, 0, 0);
        assert_eq!(&ping[0..6], &[0x04, 0xAA, 0x00, 0xAA, 0x00, 0x00]);
        let bat = g3m_report4_frame(0x1A, 6, 0);
        assert_eq!(&bat[0..6], &[0x04, 0x20, 0x00, 0x1A, 0x06, 0x00]);
        let open = g3m_report4_frame(0x01, 0, 0);
        assert_eq!(&open[0..6], &[0x04, 0x01, 0x00, 0x01, 0x00, 0x00]);
    }
}
