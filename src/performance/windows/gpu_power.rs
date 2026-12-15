//! NVIDIA GPU 功耗与温度直读：
//! 1. 优先直接动态加载 `nvml.dll`（零子进程开销、毫秒级读取功耗与 GPU 温度）；
//! 2. 找不到 `nvml.dll` 或初始化失败时自动回退到 `System32\nvidia-smi.exe` 异步轮询。

use super::cpu_temperature::valid_watts;
use ::windows::core::{PCSTR, PCWSTR};
use ::windows::Win32::Foundation::{FreeLibrary, HMODULE};
use ::windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use ::windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use std::{
    ffi::CString,
    io::Read,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const NVML_SUCCESS: i32 = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

type FnNvmlInit = unsafe extern "system" fn() -> i32;
type FnNvmlShutdown = unsafe extern "system" fn() -> i32;
type FnNvmlDeviceByPci =
    unsafe extern "system" fn(*const std::ffi::c_char, *mut usize) -> i32;
type FnNvmlDevicePower = unsafe extern "system" fn(usize, *mut u32) -> i32;
type FnNvmlDeviceTemp = unsafe extern "system" fn(usize, u32, *mut u32) -> i32;

struct NvmlSession {
    module: HMODULE,
    device: usize,
    fn_power: Option<FnNvmlDevicePower>,
    fn_temp: Option<FnNvmlDeviceTemp>,
    fn_shutdown: Option<FnNvmlShutdown>,
}

unsafe impl Send for NvmlSession {}

impl Drop for NvmlSession {
    fn drop(&mut self) {
        unsafe {
            if let Some(shutdown) = self.fn_shutdown {
                let _ = shutdown();
            }
            if !self.module.is_invalid() {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

impl NvmlSession {
    fn open(address: [u32; 3]) -> Option<Self> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        let mut sys_buf = [0u16; 512];
        let len = unsafe { GetSystemDirectoryW(Some(&mut sys_buf)) } as usize;
        if len > 0 && len < sys_buf.len() {
            let sys_dir = PathBuf::from(std::ffi::OsString::from_wide(&sys_buf[..len]));
            candidates.push(sys_dir.join("nvml.dll"));
        }
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            candidates.push(
                PathBuf::from(pf)
                    .join("NVIDIA Corporation")
                    .join("NVSMI")
                    .join("nvml.dll"),
            );
        }

        let dll_path = candidates.into_iter().find(|p| p.is_file())?;
        let wide: Vec<u16> = dll_path.as_os_str().encode_wide().chain([0]).collect();
        let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }.ok()?;

        unsafe {
            let init_ptr = GetProcAddress(module, PCSTR(c"nvmlInit_v2".as_ptr().cast()))
                .or_else(|| GetProcAddress(module, PCSTR(c"nvmlInit".as_ptr().cast())));
            let by_pci_ptr =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetHandleByPciBusId_v2".as_ptr().cast()))
                    .or_else(|| {
                        GetProcAddress(
                            module,
                            PCSTR(c"nvmlDeviceGetHandleByPciBusId".as_ptr().cast()),
                        )
                    });
            let (Some(init_ptr), Some(by_pci_ptr)) = (init_ptr, by_pci_ptr) else {
                let _ = FreeLibrary(module);
                return None;
            };

            let fn_init: FnNvmlInit = std::mem::transmute(init_ptr);
            let fn_by_pci: FnNvmlDeviceByPci = std::mem::transmute(by_pci_ptr);
            let fn_shutdown: Option<FnNvmlShutdown> =
                GetProcAddress(module, PCSTR(c"nvmlShutdown".as_ptr().cast()))
                    .map(|p| std::mem::transmute(p));
            let fn_power: Option<FnNvmlDevicePower> =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetPowerUsage".as_ptr().cast()))
                    .map(|p| std::mem::transmute(p));
            let fn_temp: Option<FnNvmlDeviceTemp> =
                GetProcAddress(module, PCSTR(c"nvmlDeviceGetTemperature".as_ptr().cast()))
                    .map(|p| std::mem::transmute(p));

            if fn_init() != NVML_SUCCESS {
                let _ = FreeLibrary(module);
                return None;
            }

            let [bus, device, function] = address;
            let pci = CString::new(format!("00000000:{bus:02X}:{device:02X}.{function}")).ok()?;
            let mut dev_handle = 0usize;
            if fn_by_pci(pci.as_ptr(), &mut dev_handle) != NVML_SUCCESS || dev_handle == 0 {
                if let Some(shutdown) = fn_shutdown {
                    let _ = shutdown();
                }
                let _ = FreeLibrary(module);
                return None;
            }

            Some(Self {
                module,
                device: dev_handle,
                fn_power,
                fn_temp,
                fn_shutdown,
            })
        }
    }

    fn power_watts(&self) -> Option<f32> {
        let f = self.fn_power?;
        let mut mw = 0u32;
        if unsafe { f(self.device, &mut mw) } == NVML_SUCCESS {
            valid_watts(mw as f32 / 1000.0)
        } else {
            None
        }
    }

    fn temperature_celsius(&self) -> Option<f32> {
        let f = self.fn_temp?;
        let mut temp = 0u32;
        if unsafe { f(self.device, NVML_TEMPERATURE_GPU, &mut temp) } == NVML_SUCCESS {
            let t = temp as f32;
            (1.0..=130.0).contains(&t).then_some(t)
        } else {
            None
        }
    }
}

pub(super) struct NvidiaPower {
    address: [u32; 3],
    nvml: Option<NvmlSession>,
    nvml_retry_at: Option<Instant>,
    executable: Option<PathBuf>,
    in_flight: Option<(Instant, Child)>,
    retry_at: Option<Instant>,
    recent: Option<(Instant, f32)>,
}

impl NvidiaPower {
    pub(super) fn new(address: [u32; 3]) -> Option<Self> {
        if !valid_pci_address(address) {
            return None;
        }
        let nvml = NvmlSession::open(address);
        let executable = if nvml.is_some() {
            None
        } else {
            find_nvidia_smi()
        };
        if nvml.is_none() && executable.is_none() {
            return None;
        }
        Some(Self {
            address,
            nvml,
            nvml_retry_at: None,
            executable,
            in_flight: None,
            retry_at: None,
            recent: None,
        })
    }

    pub(super) fn has_nvml(&self) -> bool {
        self.nvml.is_some()
    }

    pub(super) fn temperature(&mut self, now: Instant) -> Option<f32> {
        self.ensure_nvml(now);
        self.nvml.as_ref()?.temperature_celsius()
    }

    fn ensure_nvml(&mut self, now: Instant) {
        if self.nvml.is_none() && self.nvml_retry_at.is_none_or(|at| now >= at) {
            self.nvml = NvmlSession::open(self.address);
            if self.nvml.is_none() {
                self.nvml_retry_at = Some(now + Duration::from_secs(30));
            }
        }
    }

    pub(super) fn poll(&mut self, now: Instant, wanted: bool) -> Option<f32> {
        if !wanted {
            self.cancel();
            self.recent = None;
            return None;
        }

        // 1. 优先使用 NVML 直连读取（无子进程开销）
        self.ensure_nvml(now);
        if let Some(nvml) = &self.nvml {
            if let Some(w) = nvml.power_watts() {
                self.recent = Some((now, w));
                return Some(w);
            }
        }

        // 2. 回退 nvidia-smi.exe 子进程异步轮询
        let executable = self
            .executable
            .get_or_insert_with(|| find_nvidia_smi().unwrap_or_default())
            .clone();
        if executable.as_os_str().is_empty() || !executable.is_file() {
            return None;
        }

        let mut stale = false;

        if let Some((started, child)) = &mut self.in_flight {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() {
                        let mut data = String::new();
                        if let Some(stdout) = child.stdout.take() {
                            if stdout.take(512).read_to_string(&mut data).is_ok()
                                && data.len() < 512
                            {
                                self.recent = parse_power(&data, self.address).map(|w| (now, w));
                            } else {
                                self.recent = None;
                            }
                        }
                    } else {
                        self.recent = None;
                        self.retry_at = Some(now + Duration::from_secs(30));
                    }
                    self.in_flight = None;
                }
                Ok(None) if now.saturating_duration_since(*started) <= Duration::from_secs(2) => {
                }
                _ => {
                    stale = true;
                }
            }
        }
        if stale {
            self.cancel();
            self.recent = None;
            self.retry_at = Some(now + Duration::from_secs(30));
        }
        if self.in_flight.is_none() && self.retry_at.is_none_or(|at| now >= at) {
            let [bus, device, function] = self.address;
            let pci = format!("00000000:{bus:02X}:{device:02X}.{function}");
            let child = Command::new(&executable)
                .args([
                    "-i",
                    &pci,
                    "--query-gpu=pci.bus_id,power.draw",
                    "--format=csv,noheader,nounits",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(0x08000000)
                .spawn();
            let delay = if child.is_ok() { 3 } else { 30 };
            self.in_flight = child.ok().map(|child| (now, child));
            self.retry_at = Some(now + Duration::from_secs(delay));
        }
        self.recent
            .filter(|(at, _)| now.saturating_duration_since(*at) <= Duration::from_secs(4))
            .map(|(_, watts)| watts)
    }

    fn cancel(&mut self) {
        if let Some((_, mut child)) = self.in_flight.take() {
            let _ = child.kill();
        }
    }
}

impl Drop for NvidiaPower {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn find_nvidia_smi() -> Option<PathBuf> {
    let mut buf = [0u16; 512];
    let length = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if length == 0 || length >= buf.len() {
        return None;
    }
    let executable =
        PathBuf::from(std::ffi::OsString::from_wide(&buf[..length])).join("nvidia-smi.exe");
    executable.is_file().then_some(executable)
}

fn valid_pci_address([bus, device, function]: [u32; 3]) -> bool {
    bus <= 0xff && device <= 0x1f && function <= 7 && [bus, device, function] != [0, 0, 0]
}

fn parse_power(csv: &str, address: [u32; 3]) -> Option<f32> {
    let mut rows = csv.lines().filter(|s| !s.trim().is_empty());
    let (pci, power) = rows.next()?.split_once(',')?;
    if rows.next().is_some() {
        return None;
    }
    let (domain, tail) = pci.trim().split_once(':')?;
    let (bus, tail) = tail.split_once(':')?;
    let (device, function) = tail.split_once('.')?;
    let hex = |s| u32::from_str_radix(s, 16).ok();
    if hex(domain)? != 0 || [hex(bus)?, hex(device)?, hex(function)?] != address {
        return None;
    }
    valid_watts(power.trim().parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nvidia_power_requires_a_matching_single_pci_row_and_valid_watts() {
        let card = [1, 0, 0];
        assert_eq!(parse_power("00000000:01:00.0, 37.50\n", card), Some(37.5));
        assert_eq!(parse_power("00000001:01:00.0, 37.50\n", card), None);
        assert_eq!(parse_power("00000000:02:00.0, 37.50\n", card), None);
        assert_eq!(parse_power("00000000:01:00.0, [N/A]\n", card), None);
        assert_eq!(parse_power("0000:01:00.0, 15\n0000:02:00.0, 20\n", card), None);
        assert_eq!(parse_power("0000:01:00.0, NaN\n", card), None);
        assert!(!valid_pci_address([0, 0, 0]));
    }
}
