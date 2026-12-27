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
    RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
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
                "需要管理员授权以自动配置免管理员后台采集（支持电池模式）",
                "Administrator permission needed to configure background sensor service"
            ),
            Self::UnsupportedCpu => crate::tr!("当前处理器暂不支持 PawnIO 直读", "CPU not supported by PawnIO reader"),
            Self::OpenFailed => crate::tr!("无法初始化 PawnIO 硬件采集", "Could not initialize PawnIO reader"),
        }
    }
}


#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct PawnIoStatus {
    pub(crate) cpu_vendor: CpuVendor,
    pub(crate) driver_installed: bool,
    pub(crate) library_found: bool,
    pub(crate) module_found: bool,
    pub(crate) helper_active: bool,
    pub(crate) helper_task_installed: bool,
    pub(crate) helper_task_needs_upgrade: bool,
    pub(crate) auto_setup_triggered: bool,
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
static AUTO_START_HELPER_TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SILENT_ELEVATED_REGISTER_TRIED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static AUTO_SETUP_TRIGGERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn record_last_error(err: Option<PawnIoInitError>) {
    if let Ok(mut g) = LAST_PAWNIO_ERROR.lock() {
        *g = err;
    }
}

pub(crate) fn request_reconnect() {
    FORCE_RETRY_PAWNIO.store(true, std::sync::atomic::Ordering::SeqCst);
    AUTO_START_HELPER_TRIED.store(false, std::sync::atomic::Ordering::SeqCst);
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
    let helper_active = read_shared_sample().is_some();
    let helper_task_installed = helper_active || is_helper_task_installed();
    let helper_task_needs_upgrade = !helper_active && helper_task_needs_upgrade();
    let auto_setup_triggered = AUTO_SETUP_TRIGGERED.load(std::sync::atomic::Ordering::SeqCst);
    let last_error = if helper_active {
        None
    } else {
        LAST_PAWNIO_ERROR.lock().ok().and_then(|g| *g)
    };
    PawnIoStatus {
        cpu_vendor,
        driver_installed,
        library_found,
        module_found,
        helper_active,
        helper_task_installed,
        helper_task_needs_upgrade,
        auto_setup_triggered,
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
        let leaf0 = std::arch::x86_64::__cpuid(0);
        let mut vendor = [0u8; 12];
        vendor[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
        vendor[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
        vendor[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());
        if &vendor == b"GenuineIntel" {
            return CpuVendor::Intel;
        }
        if &vendor == b"AuthenticAMD" {
            let leaf1 = std::arch::x86_64::__cpuid(1);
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
        let mut output = [0u64; 1];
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
                maybe_silent_register_when_elevated();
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
            if let Some(shared) = read_shared_sample() {
                record_last_error(None);
                return shared;
            }
            if is_helper_task_installed() && !helper_task_needs_upgrade() {
                maybe_auto_start_helper_task();
            }
        }
        self.poll_direct(now, need_temp, need_power, need_detail)
    }

    fn poll_direct(&mut self, now: Instant, need_temp: bool, need_power: bool, need_detail: bool) -> PawnIoReading {
        if self.session.is_none() {
            let forced = FORCE_RETRY_PAWNIO.swap(false, std::sync::atomic::Ordering::SeqCst);
            let can_retry = forced
                || self
                    .last_attempt
                    .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(30));
            if !can_retry {
                return PawnIoReading::default();
            }
            match self.try_connect(now) {
                Ok(()) => {}
                Err(PawnIoInitError::AccessDenied) => {
                    if !cfg!(test) && is_driver_installed() {
                        maybe_auto_setup_helper_once();
                    }
                    return PawnIoReading::default();
                }
                Err(_) => return PawnIoReading::default(),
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
    if read_shared_sample().is_some() {
        record_last_error(None);
        request_reconnect();
        return Ok(());
    }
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


// ── 免管理员后台采集助手（Task Scheduler + 共享内存） ────────────────────────────

const HELPER_TASK_NAME: &str = "AuraIsleSensorHelper";
const HELPER_TASK_SCHEMA_VERSION: u32 = 2;
const HKCU_SUBKEY: PCWSTR = w!("Software\\AuraIsle");
const HKCU_VAL_SCHEMA: PCWSTR = w!("PawnIoHelperSchema");
const HKCU_VAL_PATH: PCWSTR = w!("PawnIoHelperPath");
const HKCU_VAL_AUTO_TRIED: PCWSTR = w!("PawnIoAutoSetupTried");
const SHARED_MAPPING_VERSION: u32 = 1;

fn read_hkcu_dword(value_name: PCWSTR) -> Option<u32> {
    let mut val = 0u32;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            HKCU_SUBKEY,
            value_name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut bytes),
        )
        .is_ok()
        .then_some(val)
    }
}

fn read_hkcu_string(value_name: PCWSTR) -> Option<String> {
    let mut bytes = 0u32;
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            HKCU_SUBKEY,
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
            HKEY_CURRENT_USER,
            HKCU_SUBKEY,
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

fn write_hkcu_string(value_name: PCWSTR, value: &str) {
    if cfg!(test) {
        return;
    }
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2)
    };
    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            HKCU_SUBKEY,
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .0 != 0
        {
            return;
        }
        let _ = RegSetValueExW(key, value_name, 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
    }
}

fn current_exe_norm() -> Option<String> {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
}

fn helper_task_needs_upgrade() -> bool {
    if !is_helper_task_installed() {
        return true;
    }
    let schema = read_hkcu_dword(HKCU_VAL_SCHEMA).unwrap_or(0);
    if schema < HELPER_TASK_SCHEMA_VERSION {
        return true;
    }
    let Some(cur) = current_exe_norm() else {
        return false;
    };
    match read_hkcu_string(HKCU_VAL_PATH) {
        Some(saved) => !saved.eq_ignore_ascii_case(&cur),
        None => true,
    }
}

fn build_register_helper_ps_script(exe_path: &str) -> String {
    let exe_ps = exe_path.replace('\'', "''");
    format!(
        r#"$ErrorActionPreference = 'Continue'
$exe = '{exe_ps}'
$tn = '{HELPER_TASK_NAME}'
$ok = $false
try {{
    $a = New-ScheduledTaskAction -Execute $exe -Argument '--pawnio-helper'
    $t = New-ScheduledTaskTrigger -AtLogOn
    $p = New-ScheduledTaskPrincipal -UserId ([System.Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Highest
    $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
    Register-ScheduledTask -TaskName $tn -Action $a -Trigger $t -Principal $p -Settings $s -Force -ErrorAction Stop | Out-Null
    $ok = $true
}} catch {{
    $tr = "`"$exe`" --pawnio-helper"
    & schtasks.exe /Create /TN $tn /SC ONLOGON /RL HIGHEST /F /TR $tr | Out-Null
    if ($LASTEXITCODE -eq 0) {{ $ok = $true }}
}}
if ($ok) {{
    $tf = Join-Path $env:SystemRoot "System32\Tasks\$tn"
    if (Test-Path -LiteralPath $tf) {{ & icacls.exe $tf /grant '*S-1-5-11:(RX)' /Q | Out-Null }}
    $rk = 'HKCU:\Software\AuraIsle'
    if (-not (Test-Path -LiteralPath $rk)) {{ New-Item -Path $rk -Force | Out-Null }}
    New-ItemProperty -Path $rk -Name 'PawnIoHelperSchema' -PropertyType DWord -Value {HELPER_TASK_SCHEMA_VERSION} -Force | Out-Null
    New-ItemProperty -Path $rk -Name 'PawnIoHelperPath' -PropertyType String -Value $exe -Force | Out-Null
    try {{ Start-ScheduledTask -TaskName $tn -ErrorAction Stop }} catch {{ & schtasks.exe /Run /TN $tn | Out-Null }}
}}"#
    )
}

fn encoded_ps_cmd_args(script: &str) -> String {
    use base64::Engine as _;
    let utf16_bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16_bytes);
    format!("-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {encoded}")
}

/// 若当前进程本身已具备管理员权限且直连 PawnIO 成功，后台零弹窗自动创建/升级支持电池模式的计划任务并写入注册表状态。
fn maybe_silent_register_when_elevated() {
    if cfg!(test) || SILENT_ELEVATED_REGISTER_TRIED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("pawnio-helper-reg".into())
        .spawn(|| {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            if !helper_task_needs_upgrade() {
                return;
            }
            let Some(exe) = current_exe_norm() else {
                return;
            };
            let script = build_register_helper_ps_script(&exe);
            let args = encoded_ps_cmd_args(&script);
            let _ = std::process::Command::new("powershell.exe")
                .raw_arg(&args)
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
}

/// 非管理员首次遇到 `AccessDenied` 且当前程序与 schema 尚未尝试过时，自动拉起一次 UAC 注册任务。
/// 在弹出授权前写入 `PawnIoAutoSetupTried` 注册表标记，即使用户取消也绝不重复弹窗打扰。
fn maybe_auto_setup_helper_once() {
    if cfg!(test) || AUTO_SETUP_TRIGGERED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let Some(exe) = current_exe_norm() else {
        return;
    };
    let attempt_key = format!("{exe}|v{HELPER_TASK_SCHEMA_VERSION}");
    if read_hkcu_string(HKCU_VAL_AUTO_TRIED).as_deref() == Some(attempt_key.as_str()) {
        return;
    }
    write_hkcu_string(HKCU_VAL_AUTO_TRIED, &attempt_key);
    let _ = std::thread::Builder::new()
        .name("pawnio-auto-setup".into())
        .spawn(|| {
            let _ = install_helper_task();
        });
}

#[repr(C)]
struct SharedPawnIoSample {
    sequence: u32,
    version: u32,
    tick: u64,
    cpu_temp: f32,
    cpu_package_temp: u32,
    cpu_watts: f32,
    cpu_core_watts: f32,
    dram_watts: f32,
    igpu_watts: f32,
    cpu_voltage: f32,
    cpu_mhz: f32,
}

fn read_shared_sample() -> Option<PawnIoReading> {
    use std::sync::atomic::{fence, AtomicU32, Ordering};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Memory::{
        MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    };
    use windows::Win32::System::SystemInformation::GetTickCount64;

    let names = [
        w!("Global\\AuraIsle.PawnIoShared"),
        w!("Local\\AuraIsle.PawnIoShared"),
    ];
    for name in names {
        unsafe {
            let Ok(mapping) = OpenFileMappingW(FILE_MAP_READ.0, false, name) else {
                continue;
            };
            let view = MapViewOfFile(
                mapping,
                FILE_MAP_READ,
                0,
                0,
                std::mem::size_of::<SharedPawnIoSample>(),
            );
            let _ = CloseHandle(mapping);
            let ptr = view.Value.cast::<SharedPawnIoSample>();
            if ptr.is_null() {
                continue;
            }
            let seq = &*ptr.cast::<AtomicU32>();
            let before = seq.load(Ordering::Acquire);
            let s = ptr.read_volatile();
            fence(Ordering::AcqRel);
            let after = seq.load(Ordering::Acquire);
            let _ = UnmapViewOfFile(view);

            if before != after || before != s.sequence || (before & 1) != 0 {
                continue;
            }
            if s.version != SHARED_MAPPING_VERSION || s.tick == 0 {
                continue;
            }
            let now = GetTickCount64();
            if now.saturating_sub(s.tick) > 6_000 {
                continue;
            }
            let opt_temp = (s.cpu_temp > 0.0 && s.cpu_temp <= 150.0).then_some(s.cpu_temp);
            let opt_pos = |v: f32, max: f32| (v > 0.0 && v <= max).then_some(v);
            return Some(PawnIoReading {
                cpu_temp: opt_temp,
                cpu_package_temp: s.cpu_package_temp != 0,
                cpu_watts: opt_pos(s.cpu_watts, 1000.0),
                cpu_core_watts: opt_pos(s.cpu_core_watts, 1000.0),
                dram_watts: opt_pos(s.dram_watts, 500.0),
                igpu_watts: opt_pos(s.igpu_watts, 500.0),
                cpu_voltage: (0.3..=2.0).contains(&s.cpu_voltage).then_some(s.cpu_voltage),
                cpu_mhz: (400.0..=8000.0).contains(&s.cpu_mhz).then_some(s.cpu_mhz),
                active: true,
            });
        }
    }
    None
}

fn build_sddl_security(sddl: PCWSTR) -> Option<(windows::Win32::Security::SECURITY_ATTRIBUTES, usize)> {
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_security_descriptor: PCWSTR,
            string_sd_revision: u32,
            security_descriptor: *mut PSECURITY_DESCRIPTOR,
            security_descriptor_size: *mut u32,
        ) -> i32;
    }

    let mut sd = PSECURITY_DESCRIPTOR::default();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, 1, &mut sd, std::ptr::null_mut())
    };
    if ok == 0 || sd.0.is_null() {
        return None;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    Some((sa, sd.0 as usize))
}

fn build_shared_read_security() -> Option<(windows::Win32::Security::SECURITY_ATTRIBUTES, usize)> {
    // Everyone (WD) 只读，Administrators (BA) 与 SYSTEM (SY) 完全控制，确保普通权限 AuraIsle 无需提权即可读取。
    build_sddl_security(w!("D:(A;;GR;;;WD)(A;;GA;;;BA)(A;;GA;;;SY)"))
}

fn build_stop_event_security() -> Option<(windows::Win32::Security::SECURITY_ATTRIBUTES, usize)> {
    // 已登录用户 (AU) 可触发停止事件，确保非管理员安装/卸载程序能免 UAC 优雅停止后台采集助手。
    build_sddl_security(w!("D:(A;;GA;;;AU)(A;;GA;;;BA)(A;;GA;;;SY)"))
}

pub(crate) fn is_helper_task_installed() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks.exe")
        .args(["/Query", "/TN", HELPER_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// 若已配置免管理员计划任务但后台采集助手当前未运行（例如更新后刚重启），
/// 静默尝试免 UAC 唤醒计划任务（每个会话 / 手动重连仅触发一次）。
fn maybe_auto_start_helper_task() {
    if AUTO_START_HELPER_TRIED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("pawnio-helper-wake".into())
        .spawn(|| {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            if !is_helper_task_installed() {
                return;
            }
            let _ = std::process::Command::new("schtasks.exe")
                .args(["/Run", "/TN", HELPER_TASK_NAME])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
}

/// 一次性弹出 UAC，注册开机自动启动的最高权限计划任务（支持电池模式与不限时运行）并立即拉起后台采集助手。
/// 配置完成后，日常直接普通权限启动 AuraIsle 即可自动读取 PawnIO 传感器，无需每次以管理员身份运行。
pub(crate) fn install_helper_task() -> Result<(), &'static str> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = current_exe_norm().ok_or("无法获取当前程序路径")?;
    let attempt_key = format!("{exe}|v{HELPER_TASK_SCHEMA_VERSION}");
    write_hkcu_string(HKCU_VAL_AUTO_TRIED, &attempt_key);
    let ps_script = build_register_helper_ps_script(&exe);
    let cmd_args = encoded_ps_cmd_args(&ps_script);
    let args_w: Vec<u16> = cmd_args.encode_utf16().chain([0]).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("powershell.exe"),
            PCWSTR(args_w.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if res.0 as isize > 32 {
        request_reconnect();
        Ok(())
    } else {
        Err("已取消管理员权限授权，未配置后台采集服务")
    }
}

/// `AuraIsle.exe --pawnio-helper` 无窗口后台采集循环：
/// 以高权限在后台静默运行，每秒通过 PawnIO 采集一次传感器并写入只读共享内存，
/// 供普通权限的 AuraIsle 主进程免 UAC 直接读取。
pub(crate) fn run_helper_loop() -> std::process::ExitCode {
    use std::sync::atomic::{fence, AtomicU32, Ordering};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, HLOCAL, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE, PAGE_READWRITE,
    };
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, WaitForSingleObject};

    unsafe {
        // 单实例互斥量，避免重复启动多个采集助手
        let mutex = CreateMutexW(None, false, w!("Global\\AuraIsle.PawnIoHelper"))
            .or_else(|_| CreateMutexW(None, false, w!("Local\\AuraIsle.PawnIoHelper")));
        let Ok(_mutex_guard) = mutex else {
            return std::process::ExitCode::FAILURE;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(_mutex_guard);
            return std::process::ExitCode::SUCCESS;
        }

        let sec = build_shared_read_security();
        let sa_ptr = sec.as_ref().map(|(sa, _)| sa as *const _);
        let size = std::mem::size_of::<SharedPawnIoSample>() as u32;
        let mapping = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            sa_ptr,
            PAGE_READWRITE,
            0,
            size,
            w!("Global\\AuraIsle.PawnIoShared"),
        )
        .or_else(|_| {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                sa_ptr,
                PAGE_READWRITE,
                0,
                size,
                w!("Local\\AuraIsle.PawnIoShared"),
            )
        });
        if let Some((_, sd_raw)) = sec {
            if sd_raw != 0 {
                let _ = LocalFree(HLOCAL(sd_raw as *mut std::ffi::c_void));
            }
        }
        let Ok(mapping) = mapping else {
            let _ = CloseHandle(_mutex_guard);
            return std::process::ExitCode::FAILURE;
        };
        let view = MapViewOfFile(
            mapping,
            FILE_MAP_WRITE,
            0,
            0,
            std::mem::size_of::<SharedPawnIoSample>(),
        );
        let ptr = view.Value.cast::<SharedPawnIoSample>();
        if ptr.is_null() {
            let _ = CloseHandle(mapping);
            let _ = CloseHandle(_mutex_guard);
            return std::process::ExitCode::FAILURE;
        }

        // 优雅停止事件：安装程序覆盖 AuraIsle.exe 前触发此事件，助手立即退出释放文件句柄。
        let stop_sec = build_stop_event_security();
        let stop_sa_ptr = stop_sec.as_ref().map(|(sa, _)| sa as *const _);
        let stop_event = CreateEventW(
            stop_sa_ptr,
            true,
            false,
            w!("Global\\AuraIsle.PawnIoStop"),
        )
        .or_else(|_| {
            CreateEventW(
                stop_sa_ptr,
                true,
                false,
                w!("Local\\AuraIsle.PawnIoStop"),
            )
        })
        .ok();
        if let Some((_, sd_raw)) = stop_sec {
            if sd_raw != 0 {
                let _ = LocalFree(HLOCAL(sd_raw as *mut std::ffi::c_void));
            }
        }

        let mut reader = PawnIoReader::default();
        let mut seq_val = 0u32;
        loop {
            let reading = reader.poll_direct(Instant::now(), true, true, true);
            if reading.active {
                let seq = &*ptr.cast::<AtomicU32>();
                seq_val = seq_val.wrapping_add(1) | 1; // 奇数：写入中
                seq.store(seq_val, Ordering::Release);
                fence(Ordering::AcqRel);

                let sample = SharedPawnIoSample {
                    sequence: seq_val,
                    version: SHARED_MAPPING_VERSION,
                    tick: GetTickCount64(),
                    cpu_temp: reading.cpu_temp.unwrap_or(0.0),
                    cpu_package_temp: u32::from(reading.cpu_package_temp),
                    cpu_watts: reading.cpu_watts.unwrap_or(0.0),
                    cpu_core_watts: reading.cpu_core_watts.unwrap_or(0.0),
                    dram_watts: reading.dram_watts.unwrap_or(0.0),
                    igpu_watts: reading.igpu_watts.unwrap_or(0.0),
                    cpu_voltage: reading.cpu_voltage.unwrap_or(0.0),
                    cpu_mhz: reading.cpu_mhz.unwrap_or(0.0),
                };
                ptr.write_volatile(sample);
                fence(Ordering::Release);
                seq_val = seq_val.wrapping_add(1); // 偶数：发布完成
                seq.store(seq_val, Ordering::Release);
            }
            if let Some(ev) = stop_event {
                if WaitForSingleObject(ev, 1000) == WAIT_OBJECT_0 {
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_secs(1));
            }
        }

        if let Some(ev) = stop_event {
            let _ = CloseHandle(ev);
        }
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(mapping);
        let _ = CloseHandle(_mutex_guard);
        std::process::ExitCode::SUCCESS
    }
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

    #[test]
    fn register_helper_script_allows_battery_and_unlimited_runtime() {
        let s = build_register_helper_ps_script(r"C:\Program Files\O'Brien\AuraIsle.exe");
        assert!(s.contains("-AllowStartIfOnBatteries"));
        assert!(s.contains("-DontStopIfGoingOnBatteries"));
        assert!(s.contains("-ExecutionTimeLimit ([TimeSpan]::Zero)"));
        assert!(s.contains("AuraIsleSensorHelper"));
        assert!(s.contains("PawnIoHelperSchema"));
        assert!(s.contains("O''Brien"));
        assert!(!s.contains("ExecutionPolicy Bypass"));
    }
}
