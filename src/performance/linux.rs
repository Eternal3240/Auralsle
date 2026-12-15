//! Linux 原生系统性能采样器：
//! 仅依赖标准库直接读取 `/proc` 与 `/sys`（以及可选的 `nvidia-smi`），
//! 无需管理员权限即可采集 CPU/逐核占用、频率、封装温度、RAPL 功耗、内存、磁盘、网络、显卡与进程排行。

use super::{GpuPowerKind, Metric, Process, Reading, Volume, LIST_LEN};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Sampler {
    prev_cpu: Option<CpuTimes>,
    prev_cores: Vec<CpuTimes>,
    prev_net: Option<(Instant, [u64; 2])>,
    prev_disk: Option<(Instant, [u64; 2])>,
    prev_rapl: Option<(Instant, u64)>,
    prev_procs: Option<(Instant, HashMap<usize, u64>)>,
    nvidia_cache: Option<(Instant, NvidiaSnapshot)>,
    nvidia_unavailable: bool,
    volumes_cache: Option<(Instant, Vec<Volume>)>,
}

#[derive(Clone, Copy, Default)]
struct CpuTimes {
    total: u64,
    idle: u64,
    system: u64,
}

#[derive(Clone, Default)]
struct NvidiaSnapshot {
    name: String,
    util: Option<f32>,
    vram: Option<(u64, u64)>,
    temp: Option<f32>,
    watts: Option<f32>,
}

impl Sampler {
    pub(super) fn read_requested(
        &mut self,
        now: Instant,
        detail: bool,
        temperature: bool,
        power: u16,
    ) -> Reading {
        let cpu_power = detail || power & Metric::CpuPower.bit() != 0;
        let gpu_power = detail || power & Metric::GpuPower.bit() != 0;
        let mut r = Reading::default();

        // 1. CPU 总占用、内核态与逐核占用 (/proc/stat)
        if let Some((total, cores)) = read_proc_stat() {
            if let Some(prev) = self.prev_cpu {
                let dt = total.total.saturating_sub(prev.total);
                if dt > 0 {
                    let idle = total.idle.saturating_sub(prev.idle);
                    let sys = total.system.saturating_sub(prev.system);
                    r.cpu = Some(((dt.saturating_sub(idle)) as f32 * 100.0 / dt as f32).clamp(0.0, 100.0));
                    r.cpu_kernel = Some((sys as f32 * 100.0 / dt as f32).clamp(0.0, 100.0));
                }
            }
            if self.prev_cores.len() == cores.len() && !cores.is_empty() {
                r.cores = cores
                    .iter()
                    .zip(&self.prev_cores)
                    .map(|(cur, prev)| {
                        let dt = cur.total.saturating_sub(prev.total);
                        if dt == 0 {
                            0.0
                        } else {
                            let idle = cur.idle.saturating_sub(prev.idle);
                            ((dt.saturating_sub(idle)) as f32 * 100.0 / dt as f32).clamp(0.0, 100.0)
                        }
                    })
                    .collect();
            }
            self.prev_cpu = Some(total);
            self.prev_cores = cores;
        }

        // 2. CPU 频率
        if detail {
            r.cpu_mhz = read_cpu_mhz();
        }

        // 3. CPU 温度 & 功耗
        if temperature {
            if let Some((temp, is_pkg)) = read_cpu_temp() {
                r.cpu_temp = Some(temp);
                r.cpu_package_temp = is_pkg;
                r.native_sensor_active = true;
            }
        }
        if cpu_power {
            if let Some(energy_uj) = read_rapl_energy_uj() {
                if let Some((prev_at, prev_uj)) = self.prev_rapl {
                    let dt = now.duration_since(prev_at).as_secs_f64();
                    if dt > 0.1 && dt <= 10.0 && energy_uj >= prev_uj {
                        let watts = ((energy_uj - prev_uj) as f64 / 1e6 / dt) as f32;
                        if (0.1..=1000.0).contains(&watts) {
                            r.cpu_watts = Some(watts);
                            r.native_sensor_active = true;
                        }
                    }
                }
                self.prev_rapl = Some((now, energy_uj));
            }
        }

        // 4. 内存 (/proc/meminfo)
        if let Some(mem) = read_meminfo() {
            let used = mem.total.saturating_sub(mem.available);
            r.memory = Some((used, mem.total));
            if detail {
                r.memory_cache = Some(mem.cached);
                r.memory_kernel = Some(mem.slab);
                r.memory_free = Some(mem.free);
            }
        }

        // 5. 网络 (/proc/net/dev)
        if let Some(totals) = read_net_dev() {
            if let Some((prev_at, prev)) = self.prev_net {
                let dt = now.duration_since(prev_at).as_secs_f64();
                if dt > 0.05 && dt <= 10.0 {
                    let rx = (totals[0].saturating_sub(prev[0]) as f64 / dt) as f32;
                    let tx = (totals[1].saturating_sub(prev[1]) as f64 / dt) as f32;
                    r.network = [Some(rx.max(0.0)), Some(tx.max(0.0))];
                }
            }
            r.net_total = Some(totals);
            self.prev_net = Some((now, totals));
        }

        // 6. 磁盘 I/O (/proc/diskstats)
        if let Some(io) = read_diskstats() {
            if let Some((prev_at, prev)) = self.prev_disk {
                let dt = now.duration_since(prev_at).as_secs_f64();
                if dt > 0.05 && dt <= 10.0 {
                    let rd = (io[0].saturating_sub(prev[0]) as f64 / dt) as f32;
                    let wr = (io[1].saturating_sub(prev[1]) as f64 / dt) as f32;
                    r.disk = [Some(rd.max(0.0)), Some(wr.max(0.0))];
                }
            }
            self.prev_disk = Some((now, io));
        }

        // 7. GPU（DRM sysfs 优先，NVIDIA nvidia-smi 回退，核显温度回退 CPU Package）
        self.read_gpu(now, &mut r, temperature, gpu_power);

        // 8. 展开页详情：进程排行与磁盘分区
        if detail {
            let (by_cpu, by_mem) = self.read_processes(now);
            r.by_cpu = by_cpu;
            r.by_memory = by_mem;
            let refresh_vol = self
                .volumes_cache
                .as_ref()
                .is_none_or(|(at, _)| now.duration_since(*at) >= Duration::from_secs(10));
            if refresh_vol {
                self.volumes_cache = Some((now, read_volumes()));
            }
            if let Some((_, vols)) = &self.volumes_cache {
                r.volumes = vols.clone();
            }
        } else {
            self.prev_procs = None;
        }

        r
    }

    fn read_gpu(&mut self, now: Instant, r: &mut Reading, temperature: bool, gpu_power: bool) {
        let mut is_integrated = false;
        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            let mut cards: Vec<_> = entries
                .flatten()
                .filter(|e| {
                    let name = e.file_name();
                    let s = name.to_string_lossy();
                    s.starts_with("card") && !s.contains('-')
                })
                .collect();
            cards.sort_by_key(|e| e.file_name());

            for card in cards {
                let dev = card.path().join("device");
                if !dev.exists() {
                    continue;
                }
                let vendor = read_trimmed(&dev.join("vendor")).unwrap_or_default();
                if r.gpu_name.is_empty() {
                    r.gpu_name = match vendor.as_str() {
                        "0x10de" => "NVIDIA GPU".into(),
                        "0x1002" => "AMD Radeon GPU".into(),
                        "0x8086" => "Intel Graphics".into(),
                        _ => "Linux GPU".into(),
                    };
                }
                if r.gpu.is_none() {
                    if let Some(pct) = read_u64(&dev.join("gpu_busy_percent")) {
                        r.gpu = Some((pct as f32).clamp(0.0, 100.0));
                    }
                }
                if r.video_memory.is_none() {
                    if let (Some(used), Some(total)) = (
                        read_u64(&dev.join("mem_info_vram_used")),
                        read_u64(&dev.join("mem_info_vram_total")),
                    ) {
                        if total > 0 {
                            r.video_memory = Some((used, total));
                        }
                    }
                }
                if matches!(vendor.as_str(), "0x8086" | "0x1002")
                    && r.video_memory.is_none_or(|(_, tot)| tot <= 512 * 1024 * 1024)
                {
                    is_integrated = true;
                }
                if let Ok(hwmons) = fs::read_dir(dev.join("hwmon")) {
                    for hw in hwmons.flatten() {
                        let p = hw.path();
                        if temperature && r.gpu_temp.is_none() {
                            if let Some(mc) = read_i64(&p.join("temp1_input")) {
                                let c = mc as f32 / 1000.0;
                                if (1.0..=130.0).contains(&c) {
                                    r.gpu_temp = Some(c);
                                }
                            }
                        }
                        if gpu_power && r.gpu_watts.is_none() {
                            let uw = read_u64(&p.join("power1_average"))
                                .or_else(|| read_u64(&p.join("power1_input")));
                            if let Some(uw) = uw {
                                let w = uw as f32 / 1_000_000.0;
                                if (0.1..=1000.0).contains(&w) {
                                    r.gpu_watts = Some(w);
                                    r.gpu_power_kind = Some(GpuPowerKind::Board);
                                }
                            }
                        }
                    }
                }
            }
        }

        // NVIDIA 独显回退：每 2 秒查询一次 nvidia-smi（若存在）
        if !self.nvidia_unavailable && (r.gpu.is_none() || (temperature && r.gpu_temp.is_none()) || (gpu_power && r.gpu_watts.is_none())) {
            let need_query = self
                .nvidia_cache
                .as_ref()
                .is_none_or(|(at, _)| now.duration_since(*at) >= Duration::from_secs(2));
            if need_query {
                match query_nvidia_smi() {
                    Some(snap) => self.nvidia_cache = Some((now, snap)),
                    None => {
                        if self.nvidia_cache.is_none() {
                            self.nvidia_unavailable = true;
                        }
                    }
                }
            }
            if let Some((_, snap)) = &self.nvidia_cache {
                if !snap.name.is_empty() {
                    r.gpu_name = snap.name.clone();
                }
                r.gpu = r.gpu.or(snap.util);
                r.video_memory = r.video_memory.or(snap.vram);
                if temperature {
                    r.gpu_temp = r.gpu_temp.or(snap.temp);
                }
                if gpu_power && r.gpu_watts.is_none() {
                    if let Some(w) = snap.watts {
                        r.gpu_watts = Some(w);
                        r.gpu_power_kind = Some(GpuPowerKind::Board);
                    }
                }
            }
        }

        // 核显共享封装温度回退
        if temperature && r.gpu_temp.is_none() && is_integrated {
            if let Some(pkg) = r.cpu_temp.filter(|_| r.cpu_package_temp) {
                r.gpu_temp = Some(pkg);
            }
        }
    }

    fn read_processes(&mut self, now: Instant) -> (Vec<Process>, Vec<Process>) {
        let mut current_ticks: HashMap<usize, u64> = HashMap::new();
        let mut by_name: HashMap<String, Process> = HashMap::new();
        let dt_secs = self
            .prev_procs
            .as_ref()
            .map(|(at, _)| now.duration_since(*at).as_secs_f64())
            .filter(|&dt| dt > 0.1 && dt <= 10.0);
        let ncpus = self.prev_cores.len().max(1) as f64;
        // Linux 默认 USER_HZ = 100
        let clk_tck = 100.0_f64;

        let Ok(entries) = fs::read_dir("/proc") else {
            return (Vec::new(), Vec::new());
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Ok(pid) = fname.to_string_lossy().parse::<usize>() else {
                continue;
            };
            let dir = entry.path();
            let Some(comm) = read_trimmed(&dir.join("comm")) else {
                continue;
            };
            if comm.is_empty() {
                continue;
            }
            let mem_bytes = read_trimmed(&dir.join("statm"))
                .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
                .unwrap_or(0)
                .saturating_mul(4096);
            let ticks = read_proc_ticks(&dir.join("stat")).unwrap_or(0);
            current_ticks.insert(pid, ticks);

            let cpu_pct = match (dt_secs, self.prev_procs.as_ref().and_then(|(_, m)| m.get(&pid))) {
                (Some(dt), Some(&prev_t)) if ticks >= prev_t => {
                    let delta = (ticks - prev_t) as f64;
                    ((delta / (clk_tck * dt * ncpus)) * 100.0).clamp(0.0, 100.0) as f32
                }
                _ => 0.0,
            };

            let slot = by_name.entry(comm.clone()).or_insert_with(|| Process {
                name: comm,
                pid,
                ..Default::default()
            });
            slot.cpu = (slot.cpu + cpu_pct).clamp(0.0, 100.0);
            slot.memory = slot.memory.saturating_add(mem_bytes);
            if mem_bytes > slot.memory / 2 {
                slot.pid = pid;
            }
        }

        self.prev_procs = Some((now, current_ticks));

        let mut all: Vec<Process> = by_name.into_values().collect();
        let mut by_cpu = all.clone();
        by_cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| b.memory.cmp(&a.memory)));
        by_cpu.retain(|p| p.cpu > 0.05);
        by_cpu.truncate(LIST_LEN);

        all.sort_by(|a, b| b.memory.cmp(&a.memory));
        all.retain(|p| p.memory > 0);
        all.truncate(LIST_LEN);

        (by_cpu, all)
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

fn read_i64(path: &Path) -> Option<i64> {
    read_trimmed(path)?.parse().ok()
}

fn parse_cpu_line(line: &str) -> Option<CpuTimes> {
    let mut parts = line.split_whitespace();
    let _label = parts.next()?;
    let nums: Vec<u64> = parts.filter_map(|p| p.parse().ok()).collect();
    if nums.len() < 4 {
        return None;
    }
    let user = nums[0];
    let nice = nums[1];
    let system = nums[2];
    let idle = nums[3];
    let iowait = nums.get(4).copied().unwrap_or(0);
    let irq = nums.get(5).copied().unwrap_or(0);
    let softirq = nums.get(6).copied().unwrap_or(0);
    let steal = nums.get(7).copied().unwrap_or(0);
    let total = user + nice + system + idle + iowait + irq + softirq + steal;
    Some(CpuTimes {
        total,
        idle: idle + iowait,
        system: system + irq + softirq,
    })
}

fn read_proc_stat() -> Option<(CpuTimes, Vec<CpuTimes>)> {
    let text = fs::read_to_string("/proc/stat").ok()?;
    let mut total = None;
    let mut cores = Vec::new();
    for line in text.lines() {
        if line.starts_with("cpu ") {
            total = parse_cpu_line(line);
        } else if line.starts_with("cpu") {
            if let Some(c) = parse_cpu_line(line) {
                cores.push(c);
            }
        }
    }
    Some((total?, cores))
}

fn read_cpu_mhz() -> Option<f32> {
    if let Some(khz) = read_u64(Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")) {
        let mhz = khz as f32 / 1000.0;
        if (200.0..=9000.0).contains(&mhz) {
            return Some(mhz);
        }
    }
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    for line in text.lines() {
        if let Some(val) = line.strip_prefix("cpu MHz") {
            if let Some((_, num)) = val.split_once(':') {
                if let Ok(mhz) = num.trim().parse::<f32>() {
                    if (200.0..=9000.0).contains(&mhz) {
                        return Some(mhz);
                    }
                }
            }
        }
    }
    None
}

fn read_cpu_temp() -> Option<(f32, bool)> {
    const PREFERRED: &[&str] = &["coretemp", "k10temp", "zenpower", "fam15h_power", "cpu_thermal", "x86_pkg_temp"];
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        let mut fallback: Option<f32> = None;
        for entry in entries.flatten() {
            let p = entry.path();
            let name = read_trimmed(&p.join("name")).unwrap_or_default().to_lowercase();
            let is_pref = PREFERRED.iter().any(|k| name.contains(k));
            let is_acpi = name.contains("acpitz") || name.contains("thinkpad") || name.contains("dell_smm");
            if !is_pref && !is_acpi {
                continue;
            }
            if let Some(mc) = read_i64(&p.join("temp1_input")) {
                let c = mc as f32 / 1000.0;
                if (1.0..=150.0).contains(&c) {
                    if is_pref {
                        return Some((c, true));
                    }
                    fallback = fallback.or(Some(c));
                }
            }
        }
        if let Some(c) = fallback {
            return Some((c, false));
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        for entry in entries.flatten() {
            let p = entry.path();
            let kind = read_trimmed(&p.join("type")).unwrap_or_default().to_lowercase();
            if kind.contains("x86_pkg") || kind.contains("cpu") || kind.contains("acpi") {
                if let Some(mc) = read_i64(&p.join("temp")) {
                    let c = mc as f32 / 1000.0;
                    if (1.0..=150.0).contains(&c) {
                        return Some((c, kind.contains("pkg")));
                    }
                }
            }
        }
    }
    None
}

fn read_rapl_energy_uj() -> Option<u64> {
    read_u64(Path::new("/sys/class/powercap/intel-rapl/intel-rapl:0/energy_uj"))
        .or_else(|| read_u64(Path::new("/sys/class/powercap/intel-rapl:0/energy_uj")))
}

struct MemInfo {
    total: u64,
    available: u64,
    free: u64,
    cached: u64,
    slab: u64,
}

fn read_meminfo() -> Option<MemInfo> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total = 0u64;
    let mut available = 0u64;
    let mut free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    let mut slab = 0u64;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let kb = v
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match k {
            "MemTotal" => total = bytes,
            "MemAvailable" => available = bytes,
            "MemFree" => free = bytes,
            "Buffers" => buffers = bytes,
            "Cached" => cached = bytes,
            "Slab" => slab = bytes,
            _ => {}
        }
    }
    if total == 0 {
        return None;
    }
    if available == 0 {
        available = free.saturating_add(buffers).saturating_add(cached);
    }
    Some(MemInfo {
        total,
        available,
        free,
        cached: buffers.saturating_add(cached),
        slab,
    })
}

fn read_net_dev() -> Option<[u64; 2]> {
    let text = fs::read_to_string("/proc/net/dev").ok()?;
    let mut rx_sum = 0u64;
    let mut tx_sum = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else { continue };
        let iface = iface.trim();
        if iface == "lo" || iface.is_empty() {
            continue;
        }
        let nums: Vec<u64> = rest.split_whitespace().filter_map(|p| p.parse().ok()).collect();
        if nums.len() >= 9 {
            rx_sum = rx_sum.saturating_add(nums[0]);
            tx_sum = tx_sum.saturating_add(nums[8]);
        }
    }
    Some([rx_sum, tx_sum])
}

fn is_physical_disk(name: &str) -> bool {
    if name.starts_with("nvme") {
        // nvme0n1 是整盘，nvme0n1p1 是分区
        name.contains('n') && !name.contains('p')
    } else if name.starts_with("sd") || name.starts_with("vd") || name.starts_with("hd") {
        name.chars().last().is_some_and(|c| c.is_ascii_alphabetic())
    } else if name.starts_with("mmcblk") {
        !name.contains('p')
    } else {
        false
    }
}

fn read_diskstats() -> Option<[u64; 2]> {
    let text = fs::read_to_string("/proc/diskstats").ok()?;
    let mut read_bytes = 0u64;
    let mut write_bytes = 0u64;
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        if !is_physical_disk(cols[2]) {
            continue;
        }
        let sectors_read = cols[5].parse::<u64>().unwrap_or(0);
        let sectors_written = cols[9].parse::<u64>().unwrap_or(0);
        read_bytes = read_bytes.saturating_add(sectors_read.saturating_mul(512));
        write_bytes = write_bytes.saturating_add(sectors_written.saturating_mul(512));
    }
    Some([read_bytes, write_bytes])
}

fn read_proc_ticks(stat_path: &Path) -> Option<u64> {
    let text = fs::read_to_string(stat_path).ok()?;
    let rparen = text.rfind(')')?;
    let rest = text.get(rparen + 2..)?;
    let cols: Vec<&str> = rest.split_whitespace().collect();
    // utime is field 14 (index 11 after ')'), stime is field 15 (index 12)
    let utime = cols.get(11)?.parse::<u64>().ok()?;
    let stime = cols.get(12)?.parse::<u64>().ok()?;
    Some(utime.saturating_add(stime))
}

fn query_nvidia_smi() -> Option<NvidiaSnapshot> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim();
    let cols: Vec<&str> = line.split(',').map(str::trim).collect();
    if cols.len() < 6 {
        return None;
    }
    let name = cols[0].to_owned();
    let util = cols[1].parse::<f32>().ok().map(|v| v.clamp(0.0, 100.0));
    let used_mb = cols[2].parse::<u64>().ok();
    let total_mb = cols[3].parse::<u64>().ok();
    let vram = match (used_mb, total_mb) {
        (Some(u), Some(t)) if t > 0 => Some((u * 1024 * 1024, t * 1024 * 1024)),
        _ => None,
    };
    let temp = cols[4].parse::<f32>().ok().filter(|t| (1.0..=130.0).contains(t));
    let watts = cols[5].parse::<f32>().ok().filter(|w| (0.1..=1000.0).contains(w));
    Some(NvidiaSnapshot {
        name,
        util,
        vram,
        temp,
        watts,
    })
}

fn read_volumes() -> Vec<Volume> {
    let Ok(output) = Command::new("df")
        .args(["-B1", "-P", "-x", "tmpfs", "-x", "devtmpfs", "-x", "squashfs", "-x", "overlay"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 || !cols[0].starts_with('/') {
            continue;
        }
        if !seen.insert(cols[0].to_owned()) {
            continue;
        }
        let Ok(total) = cols[1].parse::<u64>() else { continue };
        let Ok(used) = cols[2].parse::<u64>() else { continue };
        if total == 0 {
            continue;
        }
        let mount = cols[5];
        let letter = if mount == "/" {
            '/'
        } else {
            mount
                .trim_start_matches('/')
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase())
                .unwrap_or('/')
        };
        out.push(Volume { letter, used, total });
    }
    out
}
