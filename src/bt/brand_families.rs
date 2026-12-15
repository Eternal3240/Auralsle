//! BrimDeck 品牌无线外设协议簇：Razer / Corsair / ASUS ROG / SteelSeries / HyperX，配合 `ReadBook` 退避与离开抑制。
use super::read_book::{user_away, PlanKind, ReadBook};
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use super::usb_hid::{enumerate_hid_paths, query_hid_info, Handle, HidInfo};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const RAZER_VID: u16 = 0x1532;
const CORSAIR_VID: u16 = 0x1B1C;
const ASUS_VID: u16 = 0x0B05;
const STEELSERIES_VID: u16 = 0x1038;
const HYPERX_HP_VID: u16 = 0x03F0;
const HYPERX_KINGSTON_VID: u16 = 0x0951;

// ---------- 1. Razer 90-byte checksummed protocol ----------

pub(super) fn razer_checksum(buf: &[u8]) -> u8 {
    let end = buf.len().min(88);
    let mut crc = 0u8;
    for &b in &buf[2..end] {
        crc ^= b;
    }
    crc
}

pub(super) fn razer_request(tx: u8, cmd_class: u8, cmd_id: u8) -> [u8; 90] {
    let mut req = [0u8; 90];
    req[1] = tx;
    req[5] = 0x02;
    req[6] = cmd_class;
    req[7] = cmd_id;
    req[88] = razer_checksum(&req);
    req
}

pub(super) fn parse_razer_reply(buf: &[u8], cmd_class: u8, cmd_id: u8) -> Option<(u8, u8)> {
    let offset = if buf.len() == 91 && buf[0] == 0 {
        1usize
    } else if buf.len() == 90 {
        0usize
    } else {
        return None;
    };
    let slice = &buf[offset..];
    if slice.len() != 90
        || razer_checksum(slice) != slice[88]
        || slice[6] != cmd_class
        || slice[7] != cmd_id
    {
        return None;
    }
    Some((slice[0], ((slice[9] as u16 * 100) / 255) as u8))
}

fn razer_catalog_tx(pid: u16) -> Option<(&'static str, u8, DeviceKind, bool)> {
    // (Name, tx_id, kind, asks_charging)
    Some(match pid {
        0x001F | 0x0024 | 0x0025 | 0x0032 | 0x003E | 0x003F | 0x0044 | 0x0045 | 0x007A
        | 0x007B | 0x0083 | 0x008F => ("Razer 无线鼠标", 0xFF, DeviceKind::Mouse, !matches!(pid, 0x0083)),
        0x0059 | 0x005A | 0x0072 | 0x0073 | 0x007C | 0x007D => {
            ("Razer 无线鼠标", 0x3F, DeviceKind::Mouse, true)
        }
        0x0062 | 0x0094 | 0x00E0 | 0x009C | 0x00B4 | 0x00B8 | 0x00B9 | 0x00D3 | 0x00D4 => {
            ("Razer 无线鼠标", 0x1F, DeviceKind::Mouse, false)
        }
        0x006F..=0x00E6 => ("Razer 无线鼠标", 0x1F, DeviceKind::Mouse, true),
        _ => return None,
    })
}

fn razer_is_unlisted(pid: u16, name: &str) -> bool {
    if matches!(pid, 0x052E | 0x053A | 0x0095 | 0x00CB | 0x0552) {
        return false;
    }
    let low = name.to_ascii_lowercase();
    ["hyperspeed", "wireless", "receiver", "dongle", "dock", "blackshark", "barracuda", "nari"]
        .iter()
        .any(|w| low.contains(w))
}

// ---------- 2. Corsair SLIPSTREAM / Virtuoso / Void protocol ----------

pub(super) fn parse_corsair_value(reply: &[u8], route: u8) -> Option<u16> {
    let r = if reply.len() >= 65 && reply[0] == 0 {
        &reply[1..]
    } else {
        reply
    };
    if r.len() < 5 || r[0] != 0x01 {
        return None;
    }
    if r[1] == 0x02 && r[2] == 0x00 {
        return Some((r[3] as u16) | ((r[4] as u16) << 8));
    }
    if r.len() >= 6 && (r[1] == 0x01 || (route == 0x08 && r[1] == 0x00)) && r[2] == 0x02 && r[3] == 0x00 {
        return Some((r[4] as u16) | ((r[5] as u16) << 8));
    }
    None
}

// ---------- 3. ASUS ROG / TUF protocol ----------

pub(super) fn parse_asus_reply(
    reply: &[u8],
    report_id: u8,
    cmd: u8,
    level_at: usize,
    steps: bool,
    is_kb: bool,
    is_mouse: bool,
) -> Option<(Option<u8>, Option<bool>, bool)> {
    // -> Some((percent, charging, valid))
    if reply.len() <= level_at.max(10) || reply[0] != report_id {
        return None;
    }
    if (reply[1] == 0xFF && reply[2] == 0xAA) || (reply[1] == 0 && reply[2] == 0 && reply[3] == 0) {
        return None;
    }
    if reply[1] != 0x12 || reply[2] != cmd {
        return None;
    }
    let raw = reply[level_at];
    if is_mouse && raw == 0 && reply[10] == 0 {
        return Some((None, Some(false), true));
    }
    if is_mouse && steps {
        return (raw <= 4).then_some((Some(raw * 25), Some(reply[10] != 0), true));
    }
    if raw > 100 {
        return None;
    }
    let chg = if is_mouse {
        Some(reply[10] != 0)
    } else if is_kb {
        Some(reply[9] == 1)
    } else {
        None
    };
    Some((Some(raw), chg, true))
}

// ---------- 4. SteelSeries Mice & SteelSeries/HyperX Headsets ----------

pub(super) fn parse_steelseries_aerox_reply(reply: &[u8], echo: u8) -> Option<(u8, bool)> {
    let m = usize::from(reply.len() > 1 && reply[0] == 0);
    if reply.len() < m + 2 || reply[m] != echo {
        return None;
    }
    let val = reply[m + 1] & 0x7F;
    if val == 0 {
        return None;
    }
    let chg = (reply[m + 1] & 0x80) != 0;
    let pct = if val > 21 { val.min(100) } else { (val - 1) * 5 };
    Some((pct, chg))
}

fn transact_write_read(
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

#[cfg(windows)]
pub(super) fn read_brand_families(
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
        let (vid, _) = super::usb_hid::parse_ids(&p);
        if !matches!(
            vid,
            RAZER_VID | CORSAIR_VID | ASUS_VID | STEELSERIES_VID | HYPERX_HP_VID | HYPERX_KINGSTON_VID
        ) {
            continue;
        }
        if let Some(info) = query_hid_info(&p, false) {
            infos.push(info);
        }
    }

    let mut groups_done: HashSet<String> = HashSet::new();
    let mut corsair_seen: HashMap<u16, Device> = HashMap::new();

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

        // --- Razer ---
        if info.vendor == RAZER_VID && info.feature_len >= 90 {
            let tx_candidates: Vec<u8> = if let Some((_, tx, _, _)) = razer_catalog_tx(info.product)
            {
                vec![tx]
            } else if razer_is_unlisted(info.product, &info.product_name) {
                vec![0x1F, 0x3F, 0xFF, 0x9F, 0x08]
            } else {
                Vec::new()
            };
            if !tx_candidates.is_empty() {
                let ways: Vec<String> = tx_candidates
                    .iter()
                    .map(|t| format!("razer.{t:02x}"))
                    .collect();
                let way_refs: Vec<&str> = ways.iter().map(String::as_str).collect();
                let kept_present = book.kept_collection(&hw).is_some_and(|k| k == coll_key);
                let plan = book.plan(&hw, &coll_key, &way_refs, now, kept_present);
                if plan.kind != PlanKind::None {
                    if let Some(mut handle) = info.open_rw_or_zero(false) {
                        for way in &plan.ways {
                            let tx = way
                                .strip_prefix("razer.")
                                .and_then(|s| u8::from_str_radix(s, 16).ok())
                                .unwrap_or(0x1F);
                            let req = razer_request(tx, 0x07, 0x80);
                            let mut feat_buf = vec![0u8; info.feature_len];
                            if info.feature_len == 91 {
                                feat_buf[1..91].copy_from_slice(&req);
                            } else {
                                let n = feat_buf.len().min(90);
                                feat_buf[..n].copy_from_slice(&req[..n]);
                            }
                            let deadline = Instant::now() + Duration::from_millis(500);
                            if handle.set_feature(&feat_buf, deadline) {
                                std::thread::sleep(Duration::from_millis(40));
                                if let Some(rep) = handle.get_feature(
                                    if info.feature_len == 91 { 0 } else { 0 },
                                    Instant::now() + Duration::from_millis(400),
                                ) {
                                    if let Some((0x02, pct)) = parse_razer_reply(&rep, 0x07, 0x80) {
                                        if pct > 0 {
                                            book.answered(&hw, &coll_key, way);
                                            groups_done.insert(grp.clone());
                                            seen_groups.insert(grp.clone());
                                            let name = if info.product_name.is_empty() {
                                                "Razer 无线外设".to_owned()
                                            } else {
                                                info.product_name.clone()
                                            };
                                            out.push(Device {
                                                id: format!("razer:{hw}"),
                                                name,
                                                battery: Some(pct),
                                                kind: super::device_kind(&info.product_name, false, None),
                                                reading: Some(BatteryReading::new(
                                                    pct,
                                                    BatterySource::UsbReceiver,
                                                    now,
                                                    None,
                                                )),
                                                connected: true,
                                                ..Default::default()
                                            });
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        if !groups_done.contains(&grp) {
                            book.silent(&hw, &coll_key, plan.kind, now);
                        }
                    }
                }
            }
        }

        // --- Corsair ---
        if info.vendor == CORSAIR_VID && info.usage_page == 0xFF42 && info.output_len >= 64 {
            let ways = ["corsair.dev"];
            let kept_present = book.kept_collection(&hw).is_some_and(|k| k == coll_key);
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None && !corsair_seen.contains_key(&info.product) {
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let bare = info.output_len == 64;
                    let req = if bare {
                        let mut f = vec![0u8; 64];
                        f[0] = 0x02;
                        f[1] = 0x09;
                        f[2] = 0x02;
                        f[3] = 0x0F;
                        f
                    } else {
                        let mut f = vec![0u8; 65];
                        f[1] = 0x09;
                        f[2] = 0x02;
                        f[3] = 0x0F;
                        f
                    };
                    if let Some(rep) = transact_write_read(&mut handle, &req, 1200, |r| {
                        parse_corsair_value(r, 0x09).is_some()
                    }) {
                        if let Some(val) = parse_corsair_value(&rep, 0x09) {
                            if (1..=1000).contains(&val) {
                                let pct = (val / 10) as u8;
                                book.answered(&hw, &coll_key, "corsair.dev");
                                groups_done.insert(grp.clone());
                                seen_groups.insert(grp.clone());
                                let name = if info.product_name.is_empty() {
                                    "Corsair 无线外设".to_owned()
                                } else {
                                    info.product_name.clone()
                                };
                                corsair_seen.insert(
                                    info.product,
                                    Device {
                                        id: format!("corsair:{hw}"),
                                        name,
                                        battery: Some(pct),
                                        kind: super::device_kind(&info.product_name, false, None),
                                        reading: Some(BatteryReading::new(
                                            pct,
                                            BatterySource::UsbReceiver,
                                            now,
                                            None,
                                        )),
                                        connected: true,
                                        ..Default::default()
                                    },
                                );
                            }
                        }
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // --- ASUS ROG / TUF ---
        if info.vendor == ASUS_VID && info.output_len >= 64 && info.usage_page >= 0xFF00 {
            let ways = ["asus.07", "asus.01"];
            let kept_present = book.kept_collection(&hw).is_some_and(|k| k == coll_key);
            let plan = book.plan(&hw, &coll_key, &ways, now, kept_present);
            if plan.kind != PlanKind::None {
                if let Some(mut handle) = info.open_rw_or_zero(true) {
                    let is_kb = info.product_name.to_ascii_lowercase().contains("azoth")
                        || info.product_name.to_ascii_lowercase().contains("falchion")
                        || info.product_name.to_ascii_lowercase().contains("scope")
                        || info.product_name.to_ascii_lowercase().contains("claymore");
                    let cmd = if is_kb { 0x01u8 } else { 0x07u8 };
                    let level_at = if is_kb { 6 } else { 5 };
                    let mut frame = vec![0u8; 65];
                    frame[1] = 0x12;
                    frame[2] = cmd;
                    if let Some(rep) = transact_write_read(&mut handle, &frame, 500, |r| {
                        parse_asus_reply(r, 0, cmd, level_at, false, is_kb, !is_kb).is_some()
                    }) {
                        if let Some((Some(pct), chg, _)) =
                            parse_asus_reply(&rep, 0, cmd, level_at, false, is_kb, !is_kb)
                        {
                            book.answered(&hw, &coll_key, if is_kb { "asus.01" } else { "asus.07" });
                            groups_done.insert(grp.clone());
                            seen_groups.insert(grp.clone());
                            let name = if info.product_name.is_empty() {
                                "ASUS 无线外设".to_owned()
                            } else {
                                info.product_name.clone()
                            };
                            out.push(Device {
                                id: format!("asus:{hw}"),
                                name,
                                battery: Some(pct),
                                kind: if is_kb {
                                    DeviceKind::Keyboard
                                } else {
                                    DeviceKind::Mouse
                                },
                                reading: Some(BatteryReading::new(
                                    pct,
                                    BatterySource::UsbReceiver,
                                    now,
                                    chg,
                                )),
                                connected: true,
                                ..Default::default()
                            });
                        }
                    } else {
                        book.silent(&hw, &coll_key, plan.kind, now);
                    }
                }
            }
        }

        // --- SteelSeries Aerox / Prime mice (extra PIDs not in compat table) ---
        if info.vendor == STEELSERIES_VID
            && info.usage_page >= 0xFF00
            && info.output_len > 0
            && matches!(
                info.product,
                0x1838 | 0x183A | 0x1878 | 0x187A | 0x1852 | 0x1854 | 0x1858 | 0x185A | 0x1840
                    | 0x1842 | 0x1848 | 0x184A
            )
        {
            let echo = if info.product & 0x02 == 0 { 0xD2u8 } else { 0x92u8 };
            if let Some(mut handle) = info.open_rw_or_zero(true) {
                if let Some(rep) = transact_write_read(&mut handle, &[0x00, echo], 500, |r| {
                    parse_steelseries_aerox_reply(r, echo).is_some()
                }) {
                    if let Some((pct, chg)) = parse_steelseries_aerox_reply(&rep, echo) {
                        groups_done.insert(grp.clone());
                        seen_groups.insert(grp.clone());
                        let name = if info.product_name.is_empty() {
                            "SteelSeries 无线鼠标".to_owned()
                        } else {
                            info.product_name.clone()
                        };
                        out.push(Device {
                            id: format!("steelseries:{hw}"),
                            name,
                            battery: Some(pct),
                            kind: DeviceKind::Mouse,
                            reading: Some(BatteryReading::new(
                                pct,
                                BatterySource::UsbReceiver,
                                now,
                                Some(chg),
                            )),
                            connected: true,
                            ..Default::default()
                        });
                    }
                }
            }
        }

        let _ = (HYPERX_HP_VID, HYPERX_KINGSTON_VID);
    }

    out.extend(corsair_seen.into_values());
    out.extend(super::brim_brands::read_brim_brands(now, book, seen_groups));
    out
}

#[cfg(not(windows))]
pub(super) fn read_brand_families(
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
    fn validates_razer_corsair_and_steelseries_frames() {
        let req = razer_request(0x1F, 0x07, 0x80);
        assert_eq!(req[88], razer_checksum(&req));

        let mut reply = req;
        reply[0] = 0x02;
        reply[9] = 204; // 204 * 100 / 255 = 80%
        reply[88] = razer_checksum(&reply);
        assert_eq!(parse_razer_reply(&reply, 0x07, 0x80), Some((0x02, 80)));

        let corsair = [0x01, 0x02, 0x00, 0xF4, 0x01]; // 500 -> 50%
        assert_eq!(parse_corsair_value(&corsair, 0x09), Some(500));

        assert_eq!(parse_steelseries_aerox_reply(&[0x00, 0xD2, 0x80 | 85], 0xD2), Some((85, true)));
    }
}
