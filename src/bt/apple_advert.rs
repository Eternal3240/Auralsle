//! Apple AirPods & Beats BLE Proximity Pairing 广播电量解析与按需被动扫描（RSSI >= -60 dBm）。
use super::state::{BatteryReading, BatterySource, Device, DeviceKind};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(super) const APPLE_COMPANY_ID: u16 = 0x004C;
pub(super) const STRONG_SIGNAL_DBM: i16 = -60;
const FRESH_ADVERT_WINDOW: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AppleProximity {
    pub product: Option<&'static str>,
    pub family: &'static str,
    pub kind: DeviceKind,
    pub percent: u8,
    pub charging: bool,
    pub approximate: bool,
    pub parts: Vec<(String, Option<u8>, bool)>,
}

fn nibble_level(nibble: u8) -> Option<u8> {
    (nibble <= 10).then_some(nibble * 10)
}

fn apple_model_info(code: u16) -> Option<(&'static str, &'static str, DeviceKind, bool)> {
    // (Exact product name, family, DeviceKind, is_single_unit)
    Some(match code {
        0x0220 => ("AirPods 1", "AirPods", DeviceKind::EarbudsStem, false),
        0x0F20 => ("AirPods 2", "AirPods", DeviceKind::EarbudsStem, false),
        0x1320 => ("AirPods 3", "AirPods", DeviceKind::EarbudsStem, false),
        0x1920 => ("AirPods 4", "AirPods", DeviceKind::EarbudsStem, false),
        0x1B20 => ("AirPods 4 降噪款", "AirPods", DeviceKind::EarbudsStemTips, false),
        0x0E20 => ("AirPods Pro 1", "AirPods", DeviceKind::EarbudsStemTips, false),
        0x1420 => ("AirPods Pro 2", "AirPods", DeviceKind::EarbudsStemTips, false),
        0x2420 => ("AirPods Pro 2 USB-C", "AirPods", DeviceKind::EarbudsStemTips, false),
        0x2720 => ("AirPods Pro 3", "AirPods", DeviceKind::EarbudsStemTips, false),
        0x0A20 => ("AirPods Max", "AirPods", DeviceKind::Headphones, true),
        0x1F20 => ("AirPods Max USB-C", "AirPods", DeviceKind::Headphones, true),
        0x0B20 => ("Powerbeats Pro", "Beats", DeviceKind::Earbuds, false),
        0x0520 => ("BeatsX", "Beats", DeviceKind::Earbuds, true),
        0x1020 => ("Beats Flex", "Beats", DeviceKind::Earbuds, true),
        0x0620 => ("Beats Solo", "Beats", DeviceKind::Headphones, true),
        0x0C20 => ("Beats Solo Pro", "Beats", DeviceKind::Headphones, true),
        0x0920 => ("Beats Studio", "Beats", DeviceKind::Headphones, true),
        0x1720 => ("Beats Studio Pro", "Beats", DeviceKind::Headphones, true),
        0x1120 | 0x1620 => ("Beats Studio Buds", "Beats", DeviceKind::Earbuds, false),
        0x1220 => ("Beats Fit Pro", "Beats", DeviceKind::Earbuds, false),
        0x0320 => ("Powerbeats", "Beats", DeviceKind::Earbuds, true),
        _ => return None,
    })
}

pub(super) fn parse_proximity_bytes(data: &[u8]) -> Option<AppleProximity> {
    if data.len() < 8 || data[0] != 0x07 || data[1] != 0x19 {
        return None;
    }
    let code = ((data[3] as u16) << 8) | (data[4] as u16);
    let model = apple_model_info(code);
    let case_raw = data[7] & 0x0F;
    let high = data[6] >> 4;
    let low = data[6] & 0x0F;

    let is_lone = model.is_none()
        && nibble_level(case_raw).is_none()
        && (nibble_level(low).is_some() != nibble_level(high).is_some());
    let is_single = model.is_some_and(|m| m.3) || is_lone;

    let family = model.map(|m| m.1).unwrap_or("AirPods");
    let kind = model
        .map(|m| m.2)
        .unwrap_or_else(|| if is_single { DeviceKind::Headphones } else { DeviceKind::EarbudsStem });

    if is_single {
        let (pct, charging) = if let Some(l) = nibble_level(low) {
            (l, (data[7] & 0x10) != 0)
        } else if is_lone {
            (nibble_level(high)?, (data[7] & 0x20) != 0)
        } else {
            return None;
        };
        return Some(AppleProximity {
            product: model.map(|m| m.0),
            family,
            kind,
            percent: pct,
            charging,
            approximate: true,
            parts: Vec::new(),
        });
    }

    let flipped = (data[5] & 0x20) == 0;
    let left_n = if flipped { high } else { low };
    let right_n = if flipped { low } else { high };
    let charge_bits = data[7] >> 4;
    let left_chg = (charge_bits & if flipped { 0x02 } else { 0x01 }) != 0;
    let right_chg = (charge_bits & if flipped { 0x01 } else { 0x02 }) != 0;
    let case_chg = (charge_bits & 0x04) != 0;

    let left_pct = nibble_level(left_n);
    let right_pct = nibble_level(right_n);
    let case_pct = nibble_level(case_raw);

    let mut parts = Vec::new();
    if left_pct.is_some() || right_pct.is_some() {
        parts.push(("左耳".to_owned(), left_pct, left_chg));
        parts.push(("右耳".to_owned(), right_pct, right_chg));
    }
    if case_pct.is_some() {
        parts.push(("仓".to_owned(), case_pct, case_chg));
    }
    if parts.is_empty() {
        return None;
    }
    let bud_min = [left_pct, right_pct].into_iter().flatten().min();
    let pct = bud_min.or(case_pct)?;
    let buds_chg = (left_pct.is_none() || left_chg)
        && (right_pct.is_none() || right_chg)
        && (left_pct.is_some() || right_pct.is_some());

    Some(AppleProximity {
        product: model.map(|m| m.0),
        family,
        kind,
        percent: pct,
        charging: buds_chg,
        approximate: true,
        parts,
    })
}

pub(super) fn owns_connected_apple_audio(dev: &Device) -> bool {
    if !dev.connected {
        return false;
    }
    let low = dev.name.to_ascii_lowercase();
    low.contains("airpods")
        || low.contains("beats")
        || matches!(
            dev.kind,
            DeviceKind::Earbuds
                | DeviceKind::EarbudsStem
                | DeviceKind::EarbudsStemTips
                | DeviceKind::Headphones
        ) && (low.contains("powerbeats") || low.contains("apple"))
}

fn fits_device_name(family: &str, name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    if low.contains("airpods") {
        family == "AirPods"
    } else if low.contains("beats") || low.contains("powerbeats") {
        family == "Beats"
    } else {
        true
    }
}

#[derive(Default)]
struct AdvertState {
    latest: Option<(AppleProximity, Instant)>,
}

#[cfg(windows)]
pub(super) struct AppleAdvertScanner {
    state: Arc<Mutex<AdvertState>>,
    watcher: Option<(
        windows::Devices::Bluetooth::Advertisement::BluetoothLEAdvertisementWatcher,
        windows::Foundation::EventRegistrationToken,
    )>,
}

#[cfg(windows)]
impl AppleAdvertScanner {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(AdvertState::default())),
            watcher: None,
        }
    }

    pub(super) fn sync(&mut self, connected: &[Device], now: Instant) -> Vec<Device> {
        let targets: Vec<&Device> = connected
            .iter()
            .filter(|d| owns_connected_apple_audio(d))
            .collect();
        if targets.is_empty() {
            self.stop_watcher();
            if let Ok(mut g) = self.state.lock() {
                g.latest = None;
            }
            return Vec::new();
        }
        self.ensure_started();

        let snap = self.state.lock().ok().and_then(|g| g.latest.clone());
        let Some((prox, at)) = snap else {
            return Vec::new();
        };
        if now.saturating_duration_since(at) > FRESH_ADVERT_WINDOW {
            return Vec::new();
        }
        let Some(target) = targets
            .into_iter()
            .find(|d| fits_device_name(prox.family, &d.name))
        else {
            return Vec::new();
        };

        let mut reading = BatteryReading::new(
            prox.percent,
            BatterySource::AppleAdvert,
            at,
            Some(prox.charging),
        );
        reading.approximate = prox.approximate;
        let shown_name = match prox.product {
            Some(p)
                if target.name.trim().eq_ignore_ascii_case("airpods")
                    || target.name.trim().eq_ignore_ascii_case("airpods pro")
                    || target.name.trim().eq_ignore_ascii_case("airpods max") =>
            {
                p.to_owned()
            }
            _ => target.name.clone(),
        };
        vec![Device {
            id: target.id.clone(),
            name: shown_name,
            battery: Some(prox.percent),
            kind: prox.kind,
            parts: prox.parts,
            reading: Some(reading),
            connected: true,
            ..Default::default()
        }]
    }

    fn ensure_started(&mut self) {
        if self.watcher.is_some() {
            return;
        }
        use windows::{
            core::Interface,
            Devices::Bluetooth::Advertisement::{
                BluetoothLEAdvertisementBytePattern, BluetoothLEAdvertisementReceivedEventArgs,
                BluetoothLEAdvertisementWatcher, BluetoothLEScanningMode,
            },
            Foundation::{IReference, PropertyValue, TypedEventHandler},
            Storage::Streams::{DataReader, DataWriter},
        };
        let Ok(watcher) = BluetoothLEAdvertisementWatcher::new() else {
            return;
        };
        let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Passive);
        if let Ok(w) = DataWriter::new() {
            let prefix = [
                APPLE_COMPANY_ID as u8,
                (APPLE_COMPANY_ID >> 8) as u8,
                0x07,
                0x19,
            ];
            if w.WriteBytes(&prefix).is_ok() {
                if let Ok(buf) = w.DetachBuffer() {
                    if let Ok(pat) = BluetoothLEAdvertisementBytePattern::Create(0xFF, 0, &buf) {
                        if let Ok(flt) = watcher.AdvertisementFilter() {
                            if let Ok(list) = flt.BytePatterns() {
                                let _ = list.Append(&pat);
                            }
                        }
                    }
                }
            }
        }
        if let Ok(sig) = watcher.SignalStrengthFilter() {
            if let Ok(pv) = PropertyValue::CreateInt16(STRONG_SIGNAL_DBM) {
                if let Ok(iref) = pv.cast::<IReference<i16>>() {
                    let _ = sig.SetInRangeThresholdInDBm(&iref);
                }
            }
        }

        let state = self.state.clone();
        let handler = TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_sender, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            if args.RawSignalStrengthInDBm().unwrap_or(-127) < STRONG_SIGNAL_DBM {
                return Ok(());
            }
            let Ok(adv) = args.Advertisement() else {
                return Ok(());
            };
            let Ok(mfgs) = adv.ManufacturerData() else {
                return Ok(());
            };
            for m in mfgs {
                if m.CompanyId().unwrap_or(0) != APPLE_COMPANY_ID {
                    continue;
                }
                let Ok(buf) = m.Data() else {
                    continue;
                };
                let len = buf.Length().unwrap_or(0) as usize;
                if !(8..=64).contains(&len) {
                    continue;
                }
                let Ok(reader) = DataReader::FromBuffer(&buf) else {
                    continue;
                };
                let mut bytes = vec![0u8; len];
                if reader.ReadBytes(&mut bytes).is_err() {
                    continue;
                }
                if let Some(prox) = parse_proximity_bytes(&bytes) {
                    if let Ok(mut g) = state.lock() {
                        g.latest = Some((prox, Instant::now()));
                    }
                    break;
                }
            }
            Ok(())
        });

        let Ok(token) = watcher.Received(&handler) else {
            return;
        };
        if watcher.Start().is_ok() {
            self.watcher = Some((watcher, token));
        } else {
            let _ = watcher.RemoveReceived(token);
        }
    }

    pub(super) fn stop_watcher(&mut self) {
        if let Some((w, tok)) = self.watcher.take() {
            let _ = w.RemoveReceived(tok);
            let _ = w.Stop();
        }
    }
}

#[cfg(windows)]
impl Drop for AppleAdvertScanner {
    fn drop(&mut self) {
        self.stop_watcher();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_airpods_pro_2_left_right_case_and_charging_bits() {
        // AirPods Pro 2 (0x1420), flipped=true (bit 0x20 == 0), byte 6: left=8, right=9, byte 7: case=7, chg=right(0x01)
        let pkt = [0x07, 0x19, 0x01, 0x14, 0x20, 0x0B, 0x89, 0x17];
        let parsed = parse_proximity_bytes(&pkt).expect("应解析 AirPods Pro 2 广播电量");
        assert_eq!(parsed.product, Some("AirPods Pro 2"));
        assert_eq!(parsed.family, "AirPods");
        assert_eq!(parsed.kind, DeviceKind::EarbudsStemTips);
        assert_eq!(parsed.percent, 80);
        assert_eq!(
            parsed.parts,
            vec![
                ("左耳".into(), Some(80), false),
                ("右耳".into(), Some(90), true),
                ("仓".into(), Some(70), false),
            ]
        );
    }

    #[test]
    fn parses_airpods_max_single_unit() {
        let pkt = [0x07, 0x19, 0x01, 0x0A, 0x20, 0x20, 0x06, 0x10];
        let parsed = parse_proximity_bytes(&pkt).expect("应解析 AirPods Max 广播");
        assert_eq!(parsed.product, Some("AirPods Max"));
        assert_eq!(parsed.percent, 60);
        assert!(parsed.charging);
        assert!(parsed.parts.is_empty());
    }
}
