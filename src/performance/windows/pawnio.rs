//! 通过 PawnIO 驱动 (`PawnIOLib.dll` + 官方签名模块) 直接在进程内读取详细的 CPU / 封装性能传感器。
//!
//! 支持：
//! - Intel (`IntelMSR.bin`): 封装温度、核心温度回退、RAPL 封装/核心/核显/内存功耗、核心电压、实时倍频频率
//! - AMD Zen (`AMDFamily17.bin`): SMN Tctl/Tdie 封装温度、RAPL 封装/核心功耗、P-State 核心电压与频率
use std::ffi::c_char;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

type FnVersion = unsafe extern "system" fn(*mut u32) -> i32;
type FnOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnExecute = unsafe extern "system" fn(
    HANDLE,
    *const c_char,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type FnClose = unsafe extern "system" fn(HANDLE) -> i32;

const MSR_IA32_THERM_STATUS: u64 = 0x19C;
const MSR_IA32_PERF_STATUS: u64 = 0x198;
const MSR_TEMPERATURE_TARGET: u64 = 0x1A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x1B1;
const MSR_RAPL_POWER_UNIT: u64 = 0x606;
const MSR_PKG_ENERGY_STATUS: u64 = 0x611;
const MSR_DRAM_ENERGY_STATUS: u64 = 0x619;
const MSR_PP0_ENERGY_STATUS: u64 = 0x639;
const MSR_PP1_ENERGY_STATUS: u64 = 0x641;

const MSR_AMD_PSTATE_STATUS: u64 = 0xC001_0293;
const MSR_AMD_RAPL_POWER_UNIT: u64 = 0xC001_0299;
const MSR_AMD_CORE_ENERGY_STAT: u64 = 0xC001_029A;
const MSR_AMD_PKG_ENERGY_STAT: u64 = 0xC001_029B;
const AMD_F17H_THM_TCON_CUR_TMP: u64 = 0x0005_9800;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PawnIoReading {
    pub cpu_temp: Option<f32>,
    pub cpu_package_temp: bool,
    pub cpu_watts: Option<f32>,
    pub cpu_core_watts: Option<f32>,
    pub dram_watts: Option<f32>,
    pub igpu_watts: Option<f32>,
    pub cpu_voltage: Option<f32>,
    pub cpu_mhz: Option<f32>,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CpuVendor {
    Intel,
    AmdZen,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PawnIoInitError {
    DriverNotInstalled,
    LibraryMissing,
    ModuleMissing,
    AccessDenied,
    UnsupportedCpu,
    OpenFailed,
}

impl PawnIoInitError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::DriverNotInstalled => crate::tr!("请先安装 PawnIO 驱动", "Install the PawnIO driver first"),
            Self::LibraryMissing => crate::tr!("未找到 PawnIOLib.dll，请重新安装 PawnIO", "PawnIOLib.dll not found"),
            Self::ModuleMissing => crate::tr!(
                "缺少 PawnIO 模块文件（请将 IntelMSR.bin 或 AMDFamily17.bin 放入数据目录 pawnio 文件夹）",
                "Missing PawnIO module (.bin) in pawnio folder"
            ),
            Self::AccessDenied => crate::tr!(
                "打开 PawnIO 驱动权限不足，请以管理员身份运行 AuraIsle",
                "Administrator privileges required for PawnIO"
            ),
            Self::UnsupportedCpu => crate::tr!("当前处理器暂不支持 PawnIO 直读", "CPU not supported by PawnIO reader"),
            Self::OpenFailed => crate::tr!("无法初始化 PawnIO 硬件采集", "Could not initialize PawnIO reader"),
        }
    }
}


#[derive(Clone, Debug)]
pub(crate) struct PawnIoStatus {
    pub(crate) cpu_vendor: CpuVendor,
    pub(crate) driver_installed: bool,
    pub(crate) library_found: bool,
    pub(crate) module_found: bool,
    pub(crate) last_error: Option<PawnIoInitError>,
    pub(crate) modules_dir: PathBuf,
}

/// 官方签名 PawnIO CPU 模块（来源：namazso/PawnIO.Modules v0.2.12，原样内嵌，外部 pawnio 目录同名文件优先覆盖）。
const EMBEDDED_INTEL_MSR_BIN: &[u8] = include_bytes!("../../../assets/pawnio/IntelMSR.bin");
const EMBEDDED_AMD_FAMILY17_BIN: &[u8] = include_bytes!("../../../assets/pawnio/AMDFamily17.bin");

fn embedded_module_bytes(vendor: CpuVendor) -> Option<&'static [u8]> {
    match vendor {
        CpuVendor::Intel => Some(EMBEDDED_INTEL_MSR_BIN),
        CpuVendor::AmdZen => Some(EMBEDDED_AMD_FAMILY17_BIN),
        CpuVendor::Other => None,
    }
}

static LAST_PAWNIO_ERROR: std::sync::Mutex<Option<PawnIoInitError>> = std::sync::Mutex::new(None);
static FORCE_RETRY_PAWNIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn record_last_error(err: Option<PawnIoInitError>) {
    if let Ok(mut g) = LAST_PAWNIO_ERROR.lock() {
        *g = err;
    }
}

pub(crate) fn request_reconnect() {
    FORCE_RETRY_PAWNIO.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub(crate) fn relaunch_as_admin() -> Result<(), &'static str> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = std::env::current_exe().map_err(|_| "无法获取当前程序路径")?;
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let args_w: Vec<u16> = "--settings".encode_utf16().chain([0]).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(args_w.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if res.0 as isize > 32 {
        Ok(())
    } else {
        Err("已取消管理员权限授权，无法重启")
    }
}

pub(crate) fn probe_status() -> PawnIoStatus {
    let cpu_vendor = detect_cpu_vendor();
    let driver_installed = is_driver_installed();
    let dirs = pawnio_install_dirs();
    let library_found = find_file_in_dirs(&dirs, &["PawnIOLib.dll"]).is_some();
    let module_names: &[&str] = match cpu_vendor {
        CpuVendor::Intel => &["IntelMSR.bin", "intel_msr.bin"],
        CpuVendor::AmdZen => &["AMDFamily17.bin", "amd_family_17.bin"],
        CpuVendor::Other => &[],
    };
    let module_found = (!module_names.is_empty() && find_file_in_dirs(&dirs, module_names).is_some())
        || embedded_module_bytes(cpu_vendor).is_some();
    let last_error = LAST_PAWNIO_ERROR.lock().ok().and_then(|g| *g);
    PawnIoStatus {
        cpu_vendor,
        driver_installed,
        library_found,
        module_found,
        last_error,
        modules_dir: crate::model::config_dir().join("pawnio"),
    }
}

pub(crate) fn is_driver_installed() -> bool {
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Services\\PawnIO"),
            w!("Type"),
            RRF_RT_REG_DWORD,
            None,
            None,
            Some(&mut size),
        )
        .is_ok()
    }
}

fn read_registry_string(subkey: PCWSTR, value_name: PCWSTR) -> Option<String> {
    let mut bytes = 0u32;
    unsafe {
        if RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            value_name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
        .is_err()
            || bytes < 2
        {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize + 1) / 2];
        if RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey,
            value_name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .is_err()
        {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim().trim_matches('"').to_owned();
        (!s.is_empty()).then_some(s)
    }
}

fn pawnio_install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.iter().any(|d: &PathBuf| d == &p) {
            dirs.push(p);
        }
    };
    push_unique(crate::model::config_dir().join("pawnio"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            push_unique(parent.join("pawnio"));
            push_unique(parent.to_path_buf());
        }
    }
    if let Some(loc) = read_registry_string(
        w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO"),
        w!("InstallLocation"),
    ) {
        let p = PathBuf::from(loc);
        push_unique(p.join("modules"));
        push_unique(p);
    }
    if let Some(img) = read_registry_string(
        w!("SYSTEM\\CurrentControlSet\\Services\\PawnIO"),
        w!("ImagePath"),
    ) {
        let cleaned = img.strip_prefix(r"\??\").unwrap_or(&img);
        if let Some(parent) = Path::new(cleaned).parent() {
            push_unique(parent.join("modules"));
            push_unique(parent.to_path_buf());
        }
    }
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key) {
            let p = PathBuf::from(base).join("PawnIO");
            push_unique(p.join("modules"));
            push_unique(p);
        }
    }
    dirs
}

fn find_file_in_dirs(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn detect_cpu_vendor() -> CpuVendor {
    #[cfg(target_arch = "x86_64")]
    {
        let leaf0 = unsafe { std::arch::x86_64::__cpuid(0) };
        let mut vendor = [0u8; 12];
        vendor[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
        vendor[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
        vendor[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
        if &vendor == b"GenuineIntel" {
            return CpuVendor::Intel;
        }
        if &vendor == b"AuthenticAMD" {
            let leaf1 = unsafe { std::arch::x86_64::__cpuid(1) };
            let base_family = (leaf1.eax >> 8) & 0xF;
            let ext_family = (leaf1.eax >> 20) & 0xFF;
            let family = if base_family == 0xF {
                base_family + ext_family
            } else {
                base_family
            };
            if family >= 0x17 {
                return CpuVendor::AmdZen;
            }
        }
    }
    CpuVendor::Other
}

struct PawnIoSession {
    module: HMODULE,
    handle: HANDLE,
    execute: FnExecute,
    close: FnClose,
}

// PawnIO handles are safe to hold and use from the dedicated performance worker thread.
unsafe impl Send for PawnIoSession {}

impl Drop for PawnIoSession {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_invalid() {
                let _ = (self.close)(self.handle);
            }
            if !self.module.is_invalid() {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

impl PawnIoSession {
    fn open(vendor: CpuVendor) -> Result<Self, PawnIoInitError> {
        if !is_driver_installed() {
            return Err(PawnIoInitError::DriverNotInstalled);
        }
        let module_names: &[&str] = match vendor {
            CpuVendor::Intel => &["IntelMSR.bin", "intel_msr.bin"],
            CpuVendor::AmdZen => &["AMDFamily17.bin", "amd_family_17.bin"],
            CpuVendor::Other => return Err(PawnIoInitError::UnsupportedCpu),
        };
        let dirs = pawnio_install_dirs();
        let dll_path = find_file_in_dirs(&dirs, &["PawnIOLib.dll"]);
        let blob: Vec<u8> = if let Some(module_path) = find_file_in_dirs(&dirs, module_names) {
            std::fs::read(&module_path).map_err(|_| PawnIoInitError::ModuleMissing)?
        } else if let Some(embedded) = embedded_module_bytes(vendor) {
            embedded.to_vec()
        } else {
            return Err(PawnIoInitError::ModuleMissing);
        };
        if blob.is_empty() {
            return Err(PawnIoInitError::ModuleMissing);
        }

        let dll_wide: Vec<u16> = match &dll_path {
            Some(p) => p.as_os_str().encode_wide().chain([0]).collect(),
            None => "PawnIOLib.dll".encode_utf16().chain([0]).collect(),
        };
        let module = unsafe { LoadLibraryW(PCWSTR(dll_wide.as_ptr())) }
            .map_err(|_| PawnIoInitError::LibraryMissing)?;

        let load_fn = |name: PCSTR| -> Result<*const (), PawnIoInitError> {
            unsafe { GetProcAddress(module, name) }
                .map(|f| f as *const ())
                .ok_or(PawnIoInitError::LibraryMissing)
        };

        let open_ptr = match load_fn(PCSTR(c"pawnio_open".as_ptr().cast())) {
            Ok(p) => p,
            Err(e) => {
                unsafe { let _ = FreeLibrary(module); }
                return Err(e);
            }
        };
        let load_ptr = match load_fn(PCSTR(c"pawnio_load".as_ptr().cast())) {
            Ok(p) => p,
            Err(e) => {
                unsafe { let _ = FreeLibrary(module); }
                return Err(e);
            }
        };
        let exec_ptr = match load_fn(PCSTR(c"pawnio_execute".as_ptr().cast())) {
            Ok(p) => p,
            Err(e) => {
                unsafe { let _ = FreeLibrary(module); }
                return Err(e);
            }
        };
        let close_ptr = match load_fn(PCSTR(c"pawnio_close".as_ptr().cast())) {
            Ok(p) => p,
            Err(e) => {
                unsafe { let _ = FreeLibrary(module); }
                return Err(e);
            }
        };

        let f_open: FnOpen = unsafe { std::mem::transmute(open_ptr) };
        let f_load: FnLoad = unsafe { std::mem::transmute(load_ptr) };
        let f_exec: FnExecute = unsafe { std::mem::transmute(exec_ptr) };
        let f_close: FnClose = unsafe { std::mem::transmute(close_ptr) };

        // Optional version probe
        if let Ok(ver_ptr) = load_fn(PCSTR(c"pawnio_version".as_ptr().cast())) {
            let f_ver: FnVersion = unsafe { std::mem::transmute(ver_ptr) };
            let mut ver = 0u32;
            let _ = unsafe { f_ver(&mut ver) };
        }

        let mut handle = HANDLE::default();
        let hr = unsafe { f_open(&mut handle) };
        if hr < 0 || handle.is_invalid() {
            unsafe { let _ = FreeLibrary(module); }
            // HRESULT_FROM_WIN32(ERROR_ACCESS_DENIED) = 0x80070005 as i32
            if hr == -2147024891_i32 || hr == 5 {
                return Err(PawnIoInitError::AccessDenied);
            }
            return Err(PawnIoInitError::OpenFailed);
        }

        let load_hr = unsafe { f_load(handle, blob.as_ptr(), blob.len()) };
        if load_hr < 0 {
            unsafe {
                let _ = f_close(handle);
                let _ = FreeLibrary(module);
            }
            return Err(PawnIoInitError::OpenFailed);
        }

        Ok(Self {
            module,
            handle,
            execute: f_exec,
            close: f_close,
        })
    }

    fn exec_u64(&self, fn_name: &std::ffi::CStr, arg: u64) -> Option<u64> {
        let input = [arg];
        let mut output = [0u64; 2];
        let mut returned = 0usize;
        let hr = unsafe {
            (self.execute)(
                self.handle,
                fn_name.as_ptr(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                output.len(),
                &mut returned,
            )
        };
        (hr >= 0 && returned >= 1).then_some(output[0])
    }

    fn read_msr(&self, msr: u64) -> Option<u64> {
        self.exec_u64(c"ioctl_read_msr", msr)
    }

    fn read_smn(&self, addr: u64) -> Option<u64> {
        self.exec_u64(c"ioctl_read_smn", addr)
    }
}

#[derive(Default)]
struct EnergyCounter {
    last: Option<(Instant, u32)>,
}

impl EnergyCounter {
    fn sample(&mut self, now: Instant, raw: u64, energy_unit: f64) -> Option<f32> {
        let cur = (raw & 0xFFFF_FFFF) as u32;
        let prev = self.last.replace((now, cur))?;
        let dt = now.duration_since(prev.0).as_secs_f64();
        if dt < 0.1 || dt > 10.0 || energy_unit <= 0.0 {
            return None;
        }
        let delta = cur.wrapping_sub(prev.1) as f64;
        let watts = (delta * energy_unit / dt) as f32;
        super::cpu_temperature::valid_watts(watts)
    }
}

pub(super) struct PawnIoReader {
    vendor: CpuVendor,
    session: Option<PawnIoSession>,
    last_attempt: Option<Instant>,
    tj_max: f32,
    energy_unit: f64,
    pkg_energy: EnergyCounter,
    core_energy: EnergyCounter,
    dram_energy: EnergyCounter,
    igpu_energy: EnergyCounter,
}

impl Default for PawnIoReader {
    fn default() -> Self {
        Self {
            vendor: detect_cpu_vendor(),
            session: None,
            last_attempt: None,
            tj_max: 100.0,
            energy_unit: 0.0,
            pkg_energy: EnergyCounter::default(),
            core_energy: EnergyCounter::default(),
            dram_energy: EnergyCounter::default(),
            igpu_energy: EnergyCounter::default(),
        }
    }
}

impl PawnIoReader {
    pub(super) fn try_connect(&mut self, now: Instant) -> Result<(), PawnIoInitError> {
        if self.session.is_some() {
            return Ok(());
        }
        self.last_attempt = Some(now);
        let session = match PawnIoSession::open(self.vendor) {
            Ok(sess) => {
                record_last_error(None);
                sess
            }
            Err(err) => {
                record_last_error(Some(err));
                return Err(err);
            }
        };
        match self.vendor {
            CpuVendor::Intel => {
                if let Some(target) = session.read_msr(MSR_TEMPERATURE_TARGET) {
                    let tj = ((target >> 16) & 0xFF) as f32;
                    if (60.0..=125.0).contains(&tj) {
                        self.tj_max = tj;
                    }
                }
                if let Some(unit_msr) = session.read_msr(MSR_RAPL_POWER_UNIT) {
                    self.energy_unit = rapl_energy_unit(unit_msr);
                }
            }
            CpuVendor::AmdZen => {
                if let Some(unit_msr) = session.read_msr(MSR_AMD_RAPL_POWER_UNIT) {
                    self.energy_unit = rapl_energy_unit(unit_msr);
                }
            }
            CpuVendor::Other => {}
        }
        self.session = Some(session);
        Ok(())
    }

    pub(super) fn poll(&mut self, now: Instant, need_temp: bool, need_power: bool, need_detail: bool) -> PawnIoReading {
        if !need_temp && !need_power && !need_detail {
            return PawnIoReading::default();
        }
        if self.session.is_none() {
            let forced = FORCE_RETRY_PAWNIO.swap(false, std::sync::atomic::Ordering::SeqCst);
            let can_retry = forced
                || self
                    .last_attempt
                    .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(30));
            if !can_retry || self.try_connect(now).is_err() {
                return PawnIoReading::default();
            }
        }
        let Some(session) = &self.session else {
            return PawnIoReading::default();
        };

        let mut out = PawnIoReading {
            active: true,
            ..Default::default()
        };

        match self.vendor {
            CpuVendor::Intel => {
                if need_temp {
                    if let Some(pkg) = session.read_msr(MSR_IA32_PACKAGE_THERM_STATUS).and_then(|v| intel_therm_celsius(v, self.tj_max)) {
                        out.cpu_temp = Some(pkg);
                        out.cpu_package_temp = true;
                    } else if let Some(core) = session.read_msr(MSR_IA32_THERM_STATUS).and_then(|v| intel_therm_celsius(v, self.tj_max)) {
                        out.cpu_temp = Some(core);
                        out.cpu_package_temp = false;
                    }
                }
                if (need_power || need_detail) && self.energy_unit > 0.0 {
                    if let Some(raw) = session.read_msr(MSR_PKG_ENERGY_STATUS) {
                        out.cpu_watts = self.pkg_energy.sample(now, raw, self.energy_unit);
                    }
                    if need_detail {
                        if let Some(raw) = session.read_msr(MSR_PP0_ENERGY_STATUS) {
                            out.cpu_core_watts = self.core_energy.sample(now, raw, self.energy_unit);
                        }
                        if let Some(raw) = session.read_msr(MSR_DRAM_ENERGY_STATUS) {
                            out.dram_watts = self.dram_energy.sample(now, raw, self.energy_unit);
                        }
                    }
                    if let Some(raw) = session.read_msr(MSR_PP1_ENERGY_STATUS) {
                        out.igpu_watts = self.igpu_energy.sample(now, raw, self.energy_unit);
                    }
                }
                if need_detail {
                    if let Some(perf) = session.read_msr(MSR_IA32_PERF_STATUS) {
                        out.cpu_voltage = intel_perf_vcore(perf);
                        out.cpu_mhz = intel_perf_mhz(perf);
                    }
                }
            }
            CpuVendor::AmdZen => {
                if need_temp {
                    if let Some(raw) = session.read_smn(AMD_F17H_THM_TCON_CUR_TMP) {
                        if let Some(t) = amd_zen_smn_celsius(raw) {
                            out.cpu_temp = Some(t);
                            out.cpu_package_temp = true;
                        }
                    }
                }
                if (need_power || need_detail) && self.energy_unit > 0.0 {
                    if let Some(raw) = session.read_msr(MSR_AMD_PKG_ENERGY_STAT) {
                        out.cpu_watts = self.pkg_energy.sample(now, raw, self.energy_unit);
                    }
                    if need_detail {
                        if let Some(raw) = session.read_msr(MSR_AMD_CORE_ENERGY_STAT) {
                            out.cpu_core_watts = self.core_energy.sample(now, raw, self.energy_unit);
                        }
                    }
                }
                if need_detail {
                    if let Some(pstate) = session.read_msr(MSR_AMD_PSTATE_STATUS) {
                        let (mhz, vcore) = amd_pstate_mhz_vcore(pstate);
                        out.cpu_mhz = mhz;
                        out.cpu_voltage = vcore;
                    }
                }
            }
            CpuVendor::Other => {
                out.active = false;
            }
        }

        out
    }
}

pub(crate) fn probe_connection() -> Result<(), &'static str> {
    let vendor = detect_cpu_vendor();
    match PawnIoSession::open(vendor) {
        Ok(_) => {
            record_last_error(None);
            request_reconnect();
            Ok(())
        }
        Err(err) => {
            record_last_error(Some(err));
            Err(err.message())
        }
    }
}

fn rapl_energy_unit(unit_msr: u64) -> f64 {
    let esu = ((unit_msr >> 8) & 0x1F) as i32;
    if esu == 0 || esu > 31 {
        return 0.0;
    }
    0.5_f64.powi(esu)
}

fn intel_therm_celsius(msr_val: u64, tj_max: f32) -> Option<f32> {
    // Bit 31: Reading Valid
    if (msr_val & (1 << 31)) == 0 {
        return None;
    }
    let delta = ((msr_val >> 16) & 0x7F) as f32;
    let temp = tj_max - delta;
    (0.0..=150.0).contains(&temp).then_some(temp)
}

fn intel_perf_vcore(msr_val: u64) -> Option<f32> {
    let raw = ((msr_val >> 32) & 0xFFFF) as f32;
    if raw <= 0.0 {
        return None;
    }
    let v = raw / 8192.0;
    (0.3..=2.0).contains(&v).then_some(v)
}

fn intel_perf_mhz(msr_val: u64) -> Option<f32> {
    let ratio = ((msr_val >> 8) & 0xFF) as f32;
    let mhz = ratio * 100.0;
    (400.0..=8000.0).contains(&mhz).then_some(mhz)
}

fn amd_zen_smn_celsius(smn_val: u64) -> Option<f32> {
    let raw = ((smn_val >> 21) & 0x7FF) as f32;
    let mut temp = raw * 0.125;
    // Bit 19 indicates -49°C temperature range offset (Zen / Zen2 / Zen3 / Zen4)
    if (smn_val & 0x8_0000) != 0 {
        temp -= 49.0;
    }
    (0.0..=150.0).contains(&temp).then_some(temp)
}

fn amd_pstate_mhz_vcore(pstate_msr: u64) -> (Option<f32>, Option<f32>) {
    let fid = (pstate_msr & 0xFF) as f32;
    let did = ((pstate_msr >> 8) & 0x3F) as f32;
    let vid = ((pstate_msr >> 14) & 0xFF) as f32;
    let mhz = if fid > 0.0 && did > 0.0 {
        let val = (fid * 25.0) / (did / 8.0);
        (400.0..=8000.0).contains(&val).then_some(val)
    } else {
        None
    };
    let vcore = if vid > 0.0 && vid < 248.0 {
        let v = 1.55 - vid * 0.00625;
        (0.3..=2.0).contains(&v).then_some(v)
    } else {
        None
    };
    (mhz, vcore)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intel_therm_and_perf_decoding() {
        // Bit 31 set, delta = 35, TjMax = 100 -> 65°C
        let therm = (1u64 << 31) | (35u64 << 16);
        assert_eq!(intel_therm_celsius(therm, 100.0), Some(65.0));
        assert_eq!(intel_therm_celsius(35u64 << 16, 100.0), None);

        // Vcore = 1.25V -> 10240 << 32, ratio = 42 -> 4200 MHz
        let perf = (10240u64 << 32) | (42u64 << 8);
        assert!((intel_perf_vcore(perf).unwrap() - 1.25).abs() < 1e-4);
        assert_eq!(intel_perf_mhz(perf), Some(4200.0));
    }

    #[test]
    fn amd_zen_smn_and_pstate_decoding() {
        // 60.0°C without offset -> raw = 480
        let smn_no_off = 480u64 << 21;
        assert_eq!(amd_zen_smn_celsius(smn_no_off), Some(60.0));
        // 60.0°C with -49°C offset -> raw = (60 + 49) / 0.125 = 872
        let smn_off = (872u64 << 21) | 0x8_0000;
        assert_eq!(amd_zen_smn_celsius(smn_off), Some(60.0));

        // FID = 0x90 (144), DID = 8 -> 144 * 25 / 1 = 3600 MHz; VID = 48 -> 1.55 - 0.30 = 1.25V
        let pstate = 144u64 | (8u64 << 8) | (48u64 << 14);
        let (mhz, vcore) = amd_pstate_mhz_vcore(pstate);
        assert_eq!(mhz, Some(3600.0));
        assert!((vcore.unwrap() - 1.25).abs() < 1e-4);
    }

    #[test]
    fn rapl_energy_counter_handles_u32_wraparound() {
        let unit = rapl_energy_unit(14u64 << 8); // 2^-14 J
        let mut c = EnergyCounter::default();
        let t0 = Instant::now();
        assert_eq!(c.sample(t0, u32::MAX as u64 - 100, unit), None);
        // Delta = 16384 ticks = 1.0 J over 1.0 s = 1.0 W -> let's use 16384 * 25 = 25 W
        let ticks: u32 = 16384 * 25;
        let next = (u32::MAX - 100).wrapping_add(ticks);
        let w = c.sample(t0 + Duration::from_secs(1), next as u64, unit).unwrap();
        assert!((w - 25.0).abs() < 0.05);
    }
}
