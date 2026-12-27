//! Windows PnP 与 BLE 分开读取；慢 GATT 请求不能阻塞连接状态和系统电量。
//! 融合 WinRT DeviceWatcher 事件唤醒、GATT BAS 持久 Notify/Indicate 订阅、PnP 缓存读取、
//! Phone Link、Apple 广播、手柄、Logitech HID++、厂商协议与标准 HID。
use super::{device_kind, state::*};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*},
    Foundation::HWND,
    System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};
use windows::{
    core::{GUID, HSTRING, Interface, PCWSTR, RuntimeType},
    Devices::{
        Bluetooth::{
            BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
            GenericAttributeProfile::{
                GattCharacteristic, GattCharacteristicProperties,
                GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
                GattDeviceService, GattValueChangedEventArgs,
            },
        },
        Enumeration::{DeviceInformation, DeviceInformationUpdate, DeviceWatcher},
    },
    Foundation::{
        AsyncStatus, Collections::IIterable, EventRegistrationToken, IAsyncOperation,
        IPropertyValue, TypedEventHandler,
    },
    Storage::Streams::{DataReader, IBuffer},
};

pub(super) struct Apartment;
impl Apartment {
    pub(super) fn new() -> Option<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED).ok()?;
        }
        Some(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

fn wait<T: RuntimeType + 'static>(
    op: windows::core::Result<IAsyncOperation<T>>,
    stop: &AtomicBool,
) -> Option<T> {
    let op = op.ok()?;
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) || start.elapsed() > Duration::from_secs(3) {
            let _ = op.Cancel();
            return None;
        }
        match op.Status().ok()? {
            AsyncStatus::Completed => return op.GetResults().ok(),
            AsyncStatus::Started => std::thread::sleep(Duration::from_millis(40)),
            _ => return None,
        }
    }
}

#[derive(Clone, Default)]
struct WakeSignal {
    state: Arc<(Mutex<bool>, Condvar)>,
    watcher_dirty: Arc<AtomicBool>,
}

impl WakeSignal {
    fn notify(&self, watcher_event: bool) {
        if watcher_event {
            self.watcher_dirty.store(true, Ordering::Release);
        }
        if let Ok(mut pending) = self.state.0.lock() {
            *pending = true;
            self.state.1.notify_all();
        }
    }

    fn take_watcher_dirty(&self) -> bool {
        self.watcher_dirty.swap(false, Ordering::AcqRel)
    }

    fn wait_timeout(&self, duration: Duration, stop: &AtomicBool) {
        let deadline = Instant::now() + duration;
        let Ok(mut pending) = self.state.0.lock() else {
            std::thread::sleep(duration.min(Duration::from_millis(100)));
            return;
        };
        while !*pending && !stop.load(Ordering::Relaxed) {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if rem.is_zero() {
                break;
            }
            let slice = rem.min(Duration::from_millis(200));
            pending = match self.state.1.wait_timeout(pending, slice) {
                Ok((guard, _)) => guard,
                Err(_) => return,
            };
        }
        *pending = false;
    }
}

struct WatcherSlot {
    watcher: DeviceWatcher,
    added: Option<EventRegistrationToken>,
    updated: Option<EventRegistrationToken>,
    removed: Option<EventRegistrationToken>,
}

impl WatcherSlot {
    fn start(selector: &HSTRING, wake: WakeSignal) -> Option<Self> {
        let watcher = DeviceInformation::CreateWatcherAqsFilter(selector).ok()?;
        let w1 = wake.clone();
        let added = watcher
            .Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
                move |_, _| {
                    w1.notify(true);
                    Ok(())
                },
            ))
            .ok();
        let w2 = wake.clone();
        let updated = watcher
            .Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
                move |_, _| {
                    w2.notify(true);
                    Ok(())
                },
            ))
            .ok();
        let w3 = wake;
        let removed = watcher
            .Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(
                move |_, _| {
                    w3.notify(true);
                    Ok(())
                },
            ))
            .ok();
        if watcher.Start().is_err() {
            if let Some(t) = added {
                let _ = watcher.RemoveAdded(t);
            }
            if let Some(t) = updated {
                let _ = watcher.RemoveUpdated(t);
            }
            if let Some(t) = removed {
                let _ = watcher.RemoveRemoved(t);
            }
            return None;
        }
        Some(Self {
            watcher,
            added,
            updated,
            removed,
        })
    }
}

impl Drop for WatcherSlot {
    fn drop(&mut self) {
        let _ = self.watcher.Stop();
        if let Some(t) = self.added.take() {
            let _ = self.watcher.RemoveAdded(t);
        }
        if let Some(t) = self.updated.take() {
            let _ = self.watcher.RemoveUpdated(t);
        }
        if let Some(t) = self.removed.take() {
            let _ = self.watcher.RemoveRemoved(t);
        }
    }
}

fn start_bt_watchers(wake: &WakeSignal) -> Vec<WatcherSlot> {
    let mut slots = Vec::new();
    if let Ok(sel) = BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
        BluetoothConnectionStatus::Connected,
    ) {
        let aqs = HSTRING::from(format!(
            "({sel}) AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True"
        ));
        if let Some(slot) = WatcherSlot::start(&aqs, wake.clone()) {
            slots.push(slot);
        }
    }
    if let Ok(sel) = BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(
        BluetoothConnectionStatus::Connected,
    ) {
        let aqs = HSTRING::from(format!(
            "({sel}) AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True"
        ));
        if let Some(slot) = WatcherSlot::start(&aqs, wake.clone()) {
            slots.push(slot);
        }
    }
    let hid_aqs = HSTRING::from(
        "System.Devices.InterfaceClassGuid:=\"{4D1E55B2-F16F-11CF-88CB-001111000030}\" AND System.Devices.InterfaceEnabled:=System.StructuredQueryType.Boolean#True",
    );
    if let Some(slot) = WatcherSlot::start(&hid_aqs, wake.clone()) {
        slots.push(slot);
    }
    slots
}

#[derive(Clone)]
struct PnpNode {address:String,container:Option<String>,battery:Option<u8>}
struct DeviceSet(HDEVINFO);
impl Drop for DeviceSet {fn drop(&mut self){unsafe {let _=SetupDiDestroyDeviceInfoList(self.0);}}}

fn property(set:HDEVINFO,data:&SP_DEVINFO_DATA,key:&DEVPROPKEY)->Option<(DEVPROPTYPE,Vec<u8>)> {
    let mut kind=DEVPROPTYPE::default();let mut bytes=[0u8;512];let mut size=0;
    unsafe {SetupDiGetDevicePropertyW(set,data,key,&mut kind,Some(&mut bytes),Some(&mut size),0).ok()?;}
    Some((kind,bytes.get(..size as usize)?.to_vec()))
}
fn pnp_nodes()->Option<Vec<PnpNode>> {
    const BATTERY:DEVPROPKEY=DEVPROPKEY{fmtid:GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),pid:2};
    let set=DeviceSet(unsafe {SetupDiGetClassDevsW(None,PCWSTR::null(),HWND::default(),DIGCF_PRESENT|DIGCF_ALLCLASSES).ok()?});
    let mut nodes=vec![];
    for i in 0..u32::MAX {
        let mut data=SP_DEVINFO_DATA{cbSize:std::mem::size_of::<SP_DEVINFO_DATA>() as u32,..Default::default()};
        if unsafe {SetupDiEnumDeviceInfo(set.0,i,&mut data)}.is_err(){break;}
        let mut text=[0u16;512];let mut size=0;
        if unsafe {SetupDiGetDeviceInstanceIdW(set.0,&data,Some(&mut text),Some(&mut size))}.is_err(){continue;}
        let instance=String::from_utf16_lossy(&text[..(size as usize).saturating_sub(1).min(text.len())]);
        let Some(address)=pnp_address(&instance) else {continue};
        let root = instance.split('\\').nth(1).is_some_and(|s| s.to_ascii_uppercase().starts_with("DEV_"));
        let container=root.then(||property(set.0,&data,&DEVPKEY_Device_ContainerId)).flatten().and_then(|(ty,bytes)|{
            (ty==DEVPROP_TYPE_GUID&&bytes.len()==16&&bytes.iter().any(|b|*b!=0)).then(||bytes.iter().map(|b|format!("{b:02X}")).collect())
        });
        let battery=property(set.0,&data,&BATTERY).and_then(|(ty,bytes)|{
            if ty==DEVPROP_TYPE_BYTE && bytes.len()==1 {
                Some(bytes[0]).filter(|v|*v<=100)
            } else if (ty==DEVPROP_TYPE_UINT32 || ty==DEVPROP_TYPE_INT32) && bytes.len()==4 {
                let v = u32::from_le_bytes([bytes[0],bytes[1],bytes[2],bytes[3]]);
                (v<=100).then_some(v as u8)
            } else {
                None
            }
        });
        nodes.push(PnpNode{address,container,battery});
    }
    Some(nodes)
}

const BLUETOOTH_MAJOR_CLASS:&str="System.Devices.Aep.Bluetooth.Cod.Major";
const BLUETOOTH_LE_CATEGORY:&str="System.Devices.Aep.Bluetooth.Le.Appearance.Category";

fn uint16_property(info:&DeviceInformation,name:&str)->Option<u16> {
    info.Properties().ok()?.Lookup(&HSTRING::from(name)).ok()?.cast::<IPropertyValue>().ok()?.GetUInt16().ok()
}

fn discover(previous:&[Endpoint],nodes:&[PnpNode],stop:&AtomicBool)->Option<Vec<Endpoint>> {
    let selectors=[(false,BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected).ok()?),
        (true,BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected).ok()?)];
    let mut found=vec![];
    for (ble,selector) in selectors {
        let category=if ble {BLUETOOTH_LE_CATEGORY} else {BLUETOOTH_MAJOR_CLASS};
        let properties=IIterable::<HSTRING>::try_from(vec![HSTRING::from(category)]).ok();
        let selector=HSTRING::from(format!("({selector}) AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True"));
        // 任何一个传输枚举失败，都不把不完整快照当作设备断开。
        let infos=properties.as_ref().and_then(|properties| {
            wait(DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector,properties),stop)
        }).or_else(||wait(DeviceInformation::FindAllAsyncAqsFilter(&selector),stop))?;
        for index in 0..infos.Size().ok()? {
            let Ok(info)=infos.GetAt(index) else {continue};
            let Ok(id)=info.Id() else {continue};
            let native_id=id.to_string();
            let cached=previous.iter().find(|endpoint|endpoint.id==native_id);
            let name=info.Name().ok().map(|s|s.to_string()).filter(|s|!s.trim().is_empty())
                .or_else(||cached.map(|endpoint|endpoint.name.clone()));
            let Some(name)=name else {continue};
            let (address,kind)=if let Some(old)=cached.filter(|endpoint|endpoint.address.is_some()) {
                let kind=if old.kind==DeviceKind::Other {device_kind(&name,!ble,None)} else {old.kind};
                (old.address.clone(),kind)
            }else{
                let (address,class)=if ble {
                    if let Some(device)=wait(BluetoothLEDevice::FromIdAsync(&id),stop){
                        let result=(device.BluetoothAddress().ok(),device.Appearance().ok().and_then(|v|v.RawValue().ok()).map(u32::from));let _=device.Close();result
                    }else{(None,None)}
                }else if let Some(device)=wait(BluetoothDevice::FromIdAsync(&id),stop){
                    let result=(device.BluetoothAddress().ok(),device.ClassOfDevice().ok().and_then(|v|v.RawValue().ok()));let _=device.Close();result
                }else{(None,None)};
                let address=address.and_then(|a|normalize_address(&format!("{a:012X}"))).or_else(||normalize_address(native_id.rsplit('-').next().unwrap_or_default()));
                (address,device_kind(&name,!ble,class))
            };
            let kind=if uint16_property(&info,category)==Some(if ble {1} else {2}) {DeviceKind::Phone} else {kind};
            let container=address.as_ref().and_then(|a|nodes.iter().find(|n|&n.address==a&&n.container.is_some())).and_then(|n|n.container.clone());
            found.push(Endpoint{id:native_id,address,container,name,kind,ble});
        }
    }
    Some(found)
}

struct BleHandle(BluetoothLEDevice);
impl Drop for BleHandle {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
struct GattService(GattDeviceService);
impl Drop for GattService {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

const UUID_BAS_SERVICE: u128 = 0x0000180f_0000_1000_8000_00805f9b34fb;
const UUID_BATTERY_LEVEL: u128 = 0x00002a19_0000_1000_8000_00805f9b34fb;
const UUID_BATTERY_STATUS: u128 = 0x00002bed_0000_1000_8000_00805f9b34fb;
const UUID_BATTERY_POWER_STATE: u128 = 0x00002a1a_0000_1000_8000_00805f9b34fb;

fn buffer_bytes(buffer: &IBuffer) -> Option<Vec<u8>> {
    let length = buffer.Length().ok()? as usize;
    if !(1..=64).contains(&length) {
        return None;
    }
    let mut bytes = vec![0; length];
    DataReader::FromBuffer(buffer).ok()?.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

fn find_bas_services(device: &BluetoothLEDevice, stop: &AtomicBool) -> Option<Vec<GattService>> {
    let uuid = GUID::from_u128(UUID_BAS_SERVICE);
    let try_mode = |mode| -> Option<Vec<GattService>> {
        let res = wait(device.GetGattServicesForUuidWithCacheModeAsync(uuid, mode), stop)?;
        if res.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        let list: Vec<_> = res.Services().ok()?.into_iter().map(GattService).collect();
        (!list.is_empty()).then_some(list)
    };
    try_mode(BluetoothCacheMode::Cached).or_else(|| try_mode(BluetoothCacheMode::Uncached))
}

fn find_bas_characteristic(
    service: &GattDeviceService,
    uuid: u128,
    stop: &AtomicBool,
) -> Option<GattCharacteristic> {
    let guid = GUID::from_u128(uuid);
    let try_mode = |mode| -> Option<GattCharacteristic> {
        let res = wait(
            service.GetCharacteristicsForUuidWithCacheModeAsync(guid, mode),
            stop,
        )?;
        if res.Status().ok()? != GattCommunicationStatus::Success {
            return None;
        }
        res.Characteristics().ok()?.GetAt(0).ok()
    };
    try_mode(BluetoothCacheMode::Cached).or_else(|| try_mode(BluetoothCacheMode::Uncached))
}

fn read_characteristic_uncached(ch: &GattCharacteristic, stop: &AtomicBool) -> Option<Vec<u8>> {
    let result = wait(ch.ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached), stop)?;
    if result.Status().ok()? != GattCommunicationStatus::Success {
        return None;
    }
    buffer_bytes(&result.Value().ok()?)
}

// 每个服务独立读取。可选特征的访问错误只影响该特征。
fn characteristic_value(
    service: &GattDeviceService,
    uuid: u128,
    stop: &AtomicBool,
) -> Option<Vec<u8>> {
    let ch = find_bas_characteristic(service, uuid, stop)?;
    read_characteristic_uncached(&ch, stop)
}

fn read_gatt(target: &Target, stop: &AtomicBool) -> Option<Sample> {
    let device = BleHandle(wait(
        BluetoothLEDevice::FromIdAsync(&HSTRING::from(&target.endpoint.id)),
        stop,
    )?);
    if device.0.ConnectionStatus().ok()? != BluetoothConnectionStatus::Connected {
        return None;
    }
    let services = find_bas_services(&device.0, stop)?;
    let (percent, charging) = services
        .iter()
        .filter_map(|service| {
            let level = characteristic_value(&service.0, UUID_BATTERY_LEVEL, stop).and_then(|b| {
                match b.as_slice() {
                    [v] if *v <= 100 => Some(*v),
                    _ => None,
                }
            });
            let status = characteristic_value(&service.0, UUID_BATTERY_STATUS, stop)
                .and_then(|bytes| super::bas::parse_status(&bytes));
            let mut res = super::bas::service_level(level, status)?;
            if res.1.is_none() {
                if let Some(pstate) = characteristic_value(&service.0, UUID_BATTERY_POWER_STATE, stop)
                    .and_then(|bytes| super::bas::parse_power_state(&bytes))
                {
                    res.1 = Some(pstate);
                }
            }
            Some(res)
        })
        .min_by_key(|(percent, _)| *percent)?;
    Some(Sample {
        key: target.key.clone(),
        session: target.session,
        reading: BatteryReading::new(percent, BatterySource::Gatt, Instant::now(), charging),
    })
}

struct CharSub {
    ch: GattCharacteristic,
    token: EventRegistrationToken,
}

impl Drop for CharSub {
    fn drop(&mut self) {
        let _ = self.ch.RemoveValueChanged(self.token);
    }
}

struct GattSub {
    _device: BleHandle,
    _services: Vec<GattService>,
    _chars: Vec<CharSub>,
    notifying: bool,
}

fn cccd_for_properties(props: GattCharacteristicProperties) -> Option<GattClientCharacteristicConfigurationDescriptorValue> {
    if (props.0 & GattCharacteristicProperties::Notify.0) != 0 {
        Some(GattClientCharacteristicConfigurationDescriptorValue::Notify)
    } else if (props.0 & GattCharacteristicProperties::Indicate.0) != 0 {
        Some(GattClientCharacteristicConfigurationDescriptorValue::Indicate)
    } else {
        None
    }
}

fn subscribe_characteristic(
    ch: GattCharacteristic,
    is_status: bool,
    svc_idx: usize,
    levels: Arc<Mutex<Vec<(Option<u8>, Option<Vec<u8>>)>>>,
    key: String,
    session: u64,
    results: SyncSender<Sample>,
    wake: WakeSignal,
    stop: &AtomicBool,
) -> Option<CharSub> {
    let props = ch.CharacteristicProperties().ok()?;
    let cccd = cccd_for_properties(props)?;
    let token = ch
        .ValueChanged(&TypedEventHandler::<
            GattCharacteristic,
            GattValueChangedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let Ok(buf) = args.CharacteristicValue() else {
                return Ok(());
            };
            let Some(bytes) = buffer_bytes(&buf) else {
                return Ok(());
            };
            let best = {
                let Ok(mut guard) = levels.lock() else {
                    return Ok(());
                };
                if let Some(slot) = guard.get_mut(svc_idx) {
                    if is_status {
                        if super::bas::parse_status(&bytes).is_some() {
                            slot.1 = Some(bytes);
                        }
                    } else if let [v] = bytes.as_slice() {
                        if *v <= 100 {
                            slot.0 = Some(*v);
                        }
                    }
                }
                guard
                    .iter()
                    .filter_map(|(l, raw)| {
                        super::bas::service_level(*l, raw.as_deref().and_then(super::bas::parse_status))
                    })
                    .min_by_key(|(p, _)| *p)
            };
            if let Some((percent, charging)) = best {
                let _ = results.try_send(Sample {
                    key: key.clone(),
                    session,
                    reading: BatteryReading::new(
                        percent,
                        BatterySource::Gatt,
                        Instant::now(),
                        charging,
                    ),
                });
                wake.notify(false);
            }
            Ok(())
        }))
        .ok()?;
    let write_res = wait(
        ch.WriteClientCharacteristicConfigurationDescriptorAsync(cccd),
        stop,
    );
    if write_res == Some(GattCommunicationStatus::Success) {
        Some(CharSub { ch, token })
    } else {
        let _ = ch.RemoveValueChanged(token);
        None
    }
}

fn connect_and_subscribe_gatt(
    target: &Target,
    results: &SyncSender<Sample>,
    wake: &WakeSignal,
    stop: &AtomicBool,
) -> Option<(Option<Sample>, GattSub)> {
    let device = BleHandle(wait(
        BluetoothLEDevice::FromIdAsync(&HSTRING::from(&target.endpoint.id)),
        stop,
    )?);
    if device.0.ConnectionStatus().ok()? != BluetoothConnectionStatus::Connected {
        return None;
    }
    let services = find_bas_services(&device.0, stop)?;
    let levels = Arc::new(Mutex::new(vec![
        (None::<u8>, None::<Vec<u8>>);
        services.len()
    ]));
    let mut char_subs = Vec::new();
    let mut any_notifying = false;

    for (idx, service) in services.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let ch_level = find_bas_characteristic(&service.0, UUID_BATTERY_LEVEL, stop);
        let ch_status = find_bas_characteristic(&service.0, UUID_BATTERY_STATUS, stop);
        let ch_power = find_bas_characteristic(&service.0, UUID_BATTERY_POWER_STATE, stop);

        let level = ch_level
            .as_ref()
            .and_then(|c| read_characteristic_uncached(c, stop))
            .and_then(|b| match b.as_slice() {
                [v] if *v <= 100 => Some(*v),
                _ => None,
            });
        let status_raw = ch_status
            .as_ref()
            .and_then(|c| read_characteristic_uncached(c, stop))
            .filter(|bytes| super::bas::parse_status(bytes).is_some())
            .or_else(|| {
                let chg = ch_power
                    .as_ref()
                    .and_then(|c| read_characteristic_uncached(c, stop))
                    .and_then(|b| super::bas::parse_power_state(&b))?;
                let power_lo: u8 = if chg { 0x21 } else { 0x41 };
                Some(vec![0x00, power_lo, 0x00])
            });

        if let Ok(mut guard) = levels.lock() {
            if let Some(slot) = guard.get_mut(idx) {
                *slot = (level, status_raw);
            }
        }

        if let Some(ch) = ch_level {
            if let Some(sub) = subscribe_characteristic(
                ch,
                false,
                idx,
                Arc::clone(&levels),
                target.key.clone(),
                target.session,
                results.clone(),
                wake.clone(),
                stop,
            ) {
                any_notifying = true;
                char_subs.push(sub);
            }
        }
        if let Some(ch) = ch_status {
            if let Some(sub) = subscribe_characteristic(
                ch,
                true,
                idx,
                Arc::clone(&levels),
                target.key.clone(),
                target.session,
                results.clone(),
                wake.clone(),
                stop,
            ) {
                char_subs.push(sub);
            }
        }
    }

    let initial = levels
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .iter()
                .filter_map(|(l, raw)| {
                    super::bas::service_level(*l, raw.as_deref().and_then(super::bas::parse_status))
                })
                .min_by_key(|(p, _)| *p)
        })
        .map(|(percent, charging)| Sample {
            key: target.key.clone(),
            session: target.session,
            reading: BatteryReading::new(percent, BatterySource::Gatt, Instant::now(), charging),
        });

    let sub = GattSub {
        _device: device,
        _services: services,
        _chars: char_subs,
        notifying: any_notifying,
    };
    Some((initial, sub))
}

#[derive(Default)]
struct PollSchedule {
    last: Option<Instant>,
    targets: Vec<(String, u64)>,
}
impl PollSchedule {
    fn due(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(60))
    }
    fn begin_read(&mut self, now: Instant, targets: Vec<(String, u64)>) -> bool {
        if !self.due(now) && targets == self.targets {
            return false;
        }
        self.last = Some(now);
        self.targets = targets;
        true
    }
}

fn windows_samples(targets: &[Target], nodes: &[PnpNode], now: Instant) -> Vec<Sample> {
    let mut levels = std::collections::BTreeMap::new();
    for target in targets {
        let Some(address) = &target.endpoint.address else {
            continue;
        };
        let vals: Vec<u8> = nodes
            .iter()
            .filter(|n| &n.address == address)
            .filter_map(|n| n.battery)
            .collect();
        if let Some(level) = vals.iter().copied().filter(|&v| v > 0).min().or_else(|| vals.into_iter().next()) {
            levels
                .entry((&target.key, target.session))
                .and_modify(|cur| {
                    if *cur == 0 && level > 0 {
                        *cur = level;
                    } else if level > 0 {
                        *cur = level.min(*cur);
                    }
                })
                .or_insert(level);
        }
    }
    levels
        .into_iter()
        .map(|((key, session), percent)| Sample {
            key: key.clone(),
            session,
            reading: BatteryReading::new(percent, BatterySource::Windows, now, None),
        })
        .collect()
}

pub(super) fn run(tx: SyncSender<Vec<super::Device>>, stop: Arc<AtomicBool>) {
    let Some(_apartment) = Apartment::new() else {
        return;
    };
    let main_wake = WakeSignal::default();
    let _watchers = start_bt_watchers(&main_wake);

    let (jobs, requests) = mpsc::sync_channel::<Vec<Target>>(1);
    let (results, readings) = mpsc::sync_channel::<Sample>(128);
    let gatt_stop = stop.clone();
    let gatt_wake = main_wake.clone();
    let gatt_results = results;
    let worker = std::thread::Builder::new()
        .name("daozai-bluetooth-gatt".into())
        .spawn(move || {
            let Some(_apartment) = Apartment::new() else {
                return;
            };
            let mut subs: HashMap<(String, u64), GattSub> = HashMap::new();
            while !gatt_stop.load(Ordering::Relaxed) {
                let Ok(mut targets) = requests.recv_timeout(Duration::from_millis(200)) else {
                    continue;
                };
                while let Ok(latest) = requests.try_recv() {
                    targets = latest;
                }
                let active: HashSet<(String, u64)> = targets
                    .iter()
                    .filter(|t| t.endpoint.ble)
                    .map(|t| (t.endpoint.id.clone(), t.session))
                    .collect();
                subs.retain(|k, _| active.contains(k));

                for target in targets.iter().filter(|t| t.endpoint.ble) {
                    if gatt_stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let key = (target.endpoint.id.clone(), target.session);
                    if let Some(sub) = subs.get(&key) {
                        if sub.notifying {
                            // 持久 GATT Notify/Indicate 订阅已挂载，由系统回调主动推送，无需重复轮询
                            continue;
                        }
                        if let Some(sample) = read_gatt(target, &gatt_stop) {
                            let _ = gatt_results.try_send(sample);
                            gatt_wake.notify(false);
                        }
                        continue;
                    }
                    if let Some((initial, sub)) =
                        connect_and_subscribe_gatt(target, &gatt_results, &gatt_wake, &gatt_stop)
                    {
                        if let Some(sample) = initial {
                            let _ = gatt_results.try_send(sample);
                            gatt_wake.notify(false);
                        }
                        subs.insert(key, sub);
                    }
                }
            }
        })
        .ok();

    let periph_wake = WakeSignal::default();
    let hook_wake = periph_wake.clone();
    super::register_rescan_hook(Box::new(move || {
        hook_wake.notify(true);
    }));
    let (periph_tx, periph_rx) = mpsc::sync_channel::<Vec<super::Device>>(4);
    let periph_stop = stop.clone();
    let periph_pw = periph_wake.clone();
    let periph_mw = main_wake.clone();
    periph_pw.notify(true);
    let periph_worker = std::thread::Builder::new()
        .name("daozai-peripheral-battery".into())
        .spawn(move || {
            let Some(_apartment) = Apartment::new() else {
                return;
            };
            let mut book = super::read_book::ReadBook::default();
            let mut last_24g_cache: HashMap<String, (super::Device, Instant)> = HashMap::new();
            let mut was_away = false;
            let mut first = true;
            while !periph_stop.load(Ordering::Relaxed) {
                periph_pw.wait_timeout(Duration::from_secs(20), &periph_stop);
                if periph_stop.load(Ordering::Relaxed) {
                    break;
                }
                let manual_reset = super::take_rescan_force_reset();
                let forced = periph_pw.take_watcher_dirty() || first || manual_reset;
                first = false;
                let away = super::read_book::user_away();
                let resumed_from_away = was_away && !away;
                was_away = away;
                if away && !forced {
                    continue;
                }

                let now = Instant::now();
                if resumed_from_away || manual_reset {
                    book.reset_all_backoff(now);
                }

                let mut list = super::phone_link::read_phone_link(now);
                list.extend(super::encodeck::read_encodeck(now));
                let mut seen_groups = HashSet::new();
                list.extend(super::gamepads::read_gamepads(now));
                list.extend(super::hidpp::read_logitech_hidpp(now, &mut seen_groups));
                list.extend(super::brim_brands::read_brim_brands(
                    now,
                    &mut book,
                    &mut seen_groups,
                ));
                list.extend(super::brand_families::read_brand_families(
                    now,
                    &mut book,
                    &mut seen_groups,
                ));
                list.extend(super::std_hid_battery::read_std_hid_and_magic(
                    now,
                    &mut seen_groups,
                ));
                list.extend(super::brim_brands::detect_unclaimed_24g_receivers(
                    &list,
                    &seen_groups,
                ));

                // 保留仍插在电脑上的 2.4GHz 接收器最近一次有效电量（防止鼠标短暂休眠时掉电/变空白）
                let present_hw: HashSet<String> = super::usb_hid::enumerate_hid_paths()
                    .into_iter()
                    .filter(|p| !super::usb_hid::is_bluetooth_path(p))
                    .map(|p| {
                        let (vid, pid) = super::usb_hid::parse_ids(&p);
                        format!("{vid:04X}:{pid:04X}")
                    })
                    .collect();
                last_24g_cache.retain(|id, (_, at)| {
                    now.saturating_duration_since(*at) <= FRESH_FOR
                        && {
                            let up = id.to_ascii_uppercase();
                            present_hw.iter().any(|hw| up.contains(hw))
                        }
                });
                for dev in &mut list {
                    if dev.battery.is_some() && dev.connected && !dev.id.starts_with("mac:") {
                        last_24g_cache.insert(dev.id.clone(), (dev.clone(), now));
                    } else if dev.connected && dev.battery.is_none() {
                        if let Some((cached, at)) = last_24g_cache.get(&dev.id) {
                            if now.saturating_duration_since(*at) <= FRESH_FOR {
                                dev.battery = cached.battery;
                                dev.reading = cached.reading.clone();
                            }
                        }
                    }
                }
                let _ = periph_tx.try_send(list);
                periph_mw.notify(false);
            }
        })
        .ok();

    let mut state = State::default();
    let mut nodes = vec![];
    let mut schedule = PollSchedule::default();
    let mut roster = super::roster::Roster::default();
    let mut apple_scanner = super::apple_advert::AppleAdvertScanner::new();
    let mut cached_peripherals: Vec<super::Device> = Vec::new();
    let mut prev_ids: Vec<(String, u64)> = Vec::new();
    let mut last_pnp: Option<Instant> = None;
    let mut discovered_once = false;
    let mut was_away_main = false;

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        let watcher_dirty = main_wake.take_watcher_dirty();
        let away = super::read_book::user_away();
        let resumed_from_away = was_away_main && !away;
        was_away_main = away;
        if resumed_from_away {
            periph_wake.notify(true);
        }

        let pnp_due = watcher_dirty
            || last_pnp.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(5));
        if watcher_dirty {
            periph_wake.notify(true);
        }
        let mut fresh_nodes = if pnp_due { pnp_nodes() } else { None };
        if let Some(found) = &fresh_nodes {
            nodes = found.clone();
            last_pnp = Some(now);
        }

        if let Some(found) = discover(state.endpoints(), &nodes, &stop) {
            discovered_once = true;
            state.discover(found, now);
            let targets = state.targets();
            let ids: Vec<_> = targets
                .iter()
                .map(|t| (t.endpoint.id.clone(), t.session))
                .collect();
            let ids_changed = ids != prev_ids;
            prev_ids = ids.clone();

            if ids_changed {
                periph_wake.notify(true);
            }

            if let Some(fresh) = fresh_nodes.take() {
                for sample in windows_samples(&targets, &fresh, Instant::now()) {
                    state.ingest(sample);
                }
                nodes = fresh;
            } else if ids_changed {
                if let Some(fresh) = pnp_nodes() {
                    last_pnp = Some(Instant::now());
                    for sample in windows_samples(&targets, &fresh, Instant::now()) {
                        state.ingest(sample);
                    }
                    nodes = fresh;
                }
            }

            if schedule.begin_read(now, ids) && (!away || ids_changed) {
                let _ = jobs.try_send(targets);
            }
        } else if let Some(fresh) = fresh_nodes {
            let targets = state.targets();
            for sample in windows_samples(&targets, &fresh, Instant::now()) {
                state.ingest(sample);
            }
            nodes = fresh;
        }

        while let Ok(reading) = readings.try_recv() {
            state.ingest(reading);
        }
        while let Ok(snapshot) = periph_rx.try_recv() {
            cached_peripherals = snapshot;
        }

        if discovered_once || !cached_peripherals.is_empty() {
            let cur = Instant::now();
            let base = state.devices(cur);
            let apple = apple_scanner.sync(&base, cur);
            let mut extras = Vec::with_capacity(cached_peripherals.len() + apple.len());
            extras.extend(cached_peripherals.iter().cloned());
            extras.extend(apple);
            let merged = roster.merge(base, extras);
            match tx.try_send(merged) {
                Ok(()) => super::wake_ui(),
                Err(mpsc::TrySendError::Disconnected(_)) => break,
                Err(mpsc::TrySendError::Full(_)) => {}
            }
        }

        main_wake.wait_timeout(Duration::from_secs(2), &stop);
    }

    stop.store(true, Ordering::Relaxed);
    main_wake.notify(false);
    periph_wake.notify(false);
    apple_scanner.stop_watcher();
    drop(jobs);
    if let Some(worker) = worker {
        let _ = worker.join();
    }
    if let Some(pw) = periph_worker {
        let _ = pw.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_poll_interval_and_reconnect() {
        let now=Instant::now();
        let ids=vec![("le".to_string(),1)];
        let mut schedule=PollSchedule::default();
        assert!(schedule.begin_read(now,ids.clone()));
        assert!(!schedule.begin_read(now+Duration::from_secs(59),ids.clone()));
        let next=now+Duration::from_secs(60);
        assert!(schedule.begin_read(next,ids));
        assert!(schedule.begin_read(next,vec![("le".into(),2)]));
        assert!(schedule.begin_read(next,vec![]));
    }

    #[test]
    fn bluetooth_poll_interval_advances_when_gatt_queue_is_full() {
        let now=Instant::now();
        let ids=vec![("le".to_string(),1)];
        let (jobs,_requests)=mpsc::sync_channel(1);
        jobs.try_send(()).unwrap();

        let mut schedule=PollSchedule::default();
        assert!(schedule.begin_read(now,ids.clone()));
        assert!(matches!(jobs.try_send(()),Err(mpsc::TrySendError::Full(()))));
        assert!(!schedule.begin_read(now+Duration::from_secs(2),ids.clone()));
        assert!(schedule.begin_read(now+Duration::from_secs(60),ids));
    }

    #[test]
    fn bluetooth_windows_nodes_merge_before_gatt_fallback() {
        let now=Instant::now();
        let mut state=State::default();
        let ep=|id:&str,addr:&str|Endpoint{id:id.into(),name:id.into(),address:Some(addr.into()),
            kind:DeviceKind::Other,container:Some("group".into()),ble:true};
        state.discover(vec![ep("a","001122334455"),ep("b","001122334456")],now);
        let targets=state.targets();
        let node=|addr:&str,battery|PnpNode{address:addr.into(),battery,container:None};
        let nodes=[node("001122334455",None),node("001122334456",Some(32)),node("001122334455",Some(70)),node("001122334457",Some(1))];
        let mut samples=windows_samples(&targets,&nodes,now);
        assert_eq!(samples.len(),1);
        let mut sample=samples.pop().unwrap();assert_eq!(sample.reading.percent,32);
        state.ingest(sample.clone());
        sample.reading=BatteryReading::new(35,BatterySource::Gatt,now,Some(true));
        state.ingest(sample);
        assert_eq!(state.devices(now)[0].battery,Some(35));
        let later=now+FRESH_FOR+Duration::from_secs(1);
        for s in windows_samples(&targets,&[node("001122334455",Some(30))],later) {state.ingest(s);}
        assert_eq!(state.devices(later)[0].battery,Some(30));
    }

    #[test]
    #[ignore="按需读取本机已连接设备，等待两个来源返回"]
    fn bluetooth_live_sources(){
        let service=crate::bt::spawn();let start=std::time::Instant::now();let mut snapshots=0;
        while start.elapsed()<std::time::Duration::from_secs(20){
            if let Ok(devices)=service.rx.recv_timeout(std::time::Duration::from_secs(1)){
                snapshots+=1;
                if snapshots==1||start.elapsed().as_secs()>=18 {
                    for device in &devices {println!("{} | connected={} | battery={:?} | source={:?} | charging={:?}",device.name,device.connected,device.battery,device.reading.as_ref().map(|r|r.source),device.reading.as_ref().and_then(|r|r.charging));}
                    println!("snapshot devices={}",devices.len());
                }
            }
        }
        assert!(snapshots>0,"Windows 设备枚举应返回完整快照");
    }
}
