//! 多设备局域网音频同步与共享引擎（v2：10ms UDP + 双线程自适应抖动缓冲）。
//!
//! GitHub 设计参考：
//! - `haop2922-ai/AudioMixing`: 10ms (480 帧) 超低延迟 UDP 分发 + 32 槽环形自适应抖动缓冲 +
//!   独立 RX/播放双线程 + 2ms 交叉淡化无爆音追赶 + WASAPI 10ms 周期对齐回退
//! - `mkckr0/audio-share` & `HEnquist/wasapi-rs`: WASAPI Loopback + 静音保活渲染流
//!
//! 全部使用 `Cargo.toml` 已启用的 `windows`、`ring`、`base64`、`serde_json` 与标准库，零新增依赖。

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

struct AudioDiagLogger {
    lines: VecDeque<String>,
}

const AUDIO_DIAG_CAP: usize = 160;
const AUDIO_DIAG_MAX_BYTES: u64 = 1_500_000;

static AUDIO_DIAG: OnceLock<Mutex<AudioDiagLogger>> = OnceLock::new();

pub fn diag_log_path() -> PathBuf {
    crate::frame_watch::default_log_dir().join("audio-share.log")
}

pub fn diag_log(line: impl AsRef<str>) {
    let ts = chrono::Local::now().format("%H:%M:%S%.3f");
    let entry = format!("[{ts}] {}", line.as_ref());
    let logger = AUDIO_DIAG.get_or_init(|| Mutex::new(AudioDiagLogger { lines: VecDeque::with_capacity(AUDIO_DIAG_CAP) }));
    if let Ok(mut g) = logger.lock() {
        if g.lines.len() >= AUDIO_DIAG_CAP {
            g.lines.pop_front();
        }
        g.lines.push_back(entry.clone());
    }
    if !cfg!(test) {
        let path = diag_log_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let truncate = std::fs::metadata(&path).is_ok_and(|m| m.len() > AUDIO_DIAG_MAX_BYTES);
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).write(true);
        if truncate {
            opts.truncate(true);
        } else {
            opts.append(true);
        }
        if let Ok(mut f) = opts.open(&path) {
            let _ = writeln!(f, "{entry}");
        }
    }
}

pub fn diag_recent_lines() -> Vec<String> {
    AUDIO_DIAG
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.lines.iter().cloned().collect()))
        .unwrap_or_default()
}

pub fn diag_clear() {
    if let Some(m) = AUDIO_DIAG.get() {
        if let Ok(mut g) = m.lock() {
            g.lines.clear();
        }
    }
    if !cfg!(test) {
        let _ = std::fs::write(diag_log_path(), b"");
    }
}

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
/// 10ms @ 48kHz（与 AudioMixing 一致，单包 UDP ~531B，远小于 1500B MTU，零 IP 分片）。
pub const FRAME_SAMPLES: usize = 480;
pub const FRAME_I16_COUNT: usize = FRAME_SAMPLES * CHANNELS as usize; // 960
pub const PCM_FRAME_BYTES: usize = FRAME_I16_COUNT * 2; // 1920
pub const PCM_F32_FRAME_BYTES: usize = FRAME_I16_COUNT * 4; // 3840
pub const ADPCM_FRAME_BYTES: usize = 8 + (FRAME_SAMPLES - 1); // 487
pub const HEADER_BYTES: usize = 16; // TCP 回退帧头

pub const UDP_MAGIC: u16 = 0x414D; // 'M','A'
pub const UDP_VER: u8 = 1;
pub const UDP_HEADER_BYTES: usize = 28;
pub const MAX_UDP_PACKET_BYTES: usize = UDP_HEADER_BYTES + PCM_F32_FRAME_BYTES + 128;

pub const PTYPE_AUDIO: u8 = 1;
pub const PTYPE_HELLO: u8 = 2;
pub const PTYPE_STATS: u8 = 3;
pub const PTYPE_PING: u8 = 4;
pub const PTYPE_PONG: u8 = 5;
pub const PTYPE_BYE: u8 = 6;
pub const PTYPE_UPLINK_AUDIO: u8 = 7;
pub const PTYPE_CTRL: u8 = 8;
pub const PTYPE_FEC: u8 = 9;
pub const FEC_GROUP_K: usize = 4;

pub const ROLE_STEREO: u8 = 0;
pub const ROLE_LEFT_ONLY: u8 = 1;
pub const ROLE_RIGHT_ONLY: u8 = 2;
pub const ROLE_MONO_MIX: u8 = 3;
pub const ROLE_SUBWOOFER: u8 = 4;
pub const ROLE_KARAOKE: u8 = 5;
pub const ROLE_MAX: u8 = ROLE_KARAOKE;

pub const EQ_FLAT: u8 = 0;
pub const EQ_BASS: u8 = 1;
pub const EQ_VOCAL: u8 = 2;
pub const EQ_BRIGHT: u8 = 3;
pub const EQ_CINEMA: u8 = 4;
pub const EQ_NIGHT: u8 = 5;

pub fn role_label(role: u8) -> &'static str {
    match role {
        ROLE_LEFT_ONLY => "左声道",
        ROLE_RIGHT_ONLY => "右声道",
        ROLE_MONO_MIX => "合声",
        ROLE_SUBWOOFER => "低音炮",
        ROLE_KARAOKE => "K歌伴奏",
        _ => "立体声",
    }
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AppVolumeSession {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    pub volume_pct: u8,
    pub muted: bool,
    pub peak: f32,
}

pub fn eq_preset_label(preset: u8) -> &'static str {
    match preset {
        EQ_BASS => "低音",
        EQ_VOCAL => "人声",
        EQ_BRIGHT => "通透",
        EQ_CINEMA => "影院",
        EQ_NIGHT => "夜间",
        _ => "原声",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AudioAppItem {
    pub pid: u32,
    pub name: String,
    pub exe: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct AutoAlignStatus {
    pub running: bool,
    pub message: String,
    pub last_lag_ms: Option<f32>,
    pub confidence: f32,
    #[serde(default)]
    pub snr_db: f32,
    #[serde(default)]
    pub detail: String,
}

pub const CODEC_PCM: u8 = 0;
pub const CODEC_ADPCM: u8 = 1;
pub const CODEC_PCM_F32: u8 = 2;

pub fn codec_name(codec: u8) -> &'static str {
    match codec {
        CODEC_PCM_F32 => "pcm_f32",
        CODEC_PCM => "pcm",
        _ => "adpcm",
    }
}

pub fn parse_codec_str(s: &str) -> Option<u8> {
    match s.trim().to_ascii_lowercase().as_str() {
        "pcm_f32" | "f32" => Some(CODEC_PCM_F32),
        "pcm" | "pcm16" | "s16" => Some(CODEC_PCM),
        "adpcm" => Some(CODEC_ADPCM),
        _ => None,
    }
}

pub fn normalize_codec(codec: u8) -> u8 {
    match codec {
        CODEC_PCM | CODEC_ADPCM | CODEC_PCM_F32 => codec,
        _ => CODEC_PCM,
    }
}

pub const FLAG_SILENT: u8 = 0x01;
pub const FLAG_UPLINK: u8 = 0x02;
pub const FLAG_ENCRYPTED: u8 = 0x04;

pub const MAX_AUDIO_LISTENERS: usize = 8;
pub const MIN_SYNC_DELAY_MS: u16 = 40;
pub const MAX_SYNC_DELAY_MS: u16 = 500;
pub const DEFAULT_SYNC_DELAY_MS: u16 = 55;
pub const FAST_SYNC_DELAY_MS: u16 = 40;
pub const STABLE_SYNC_DELAY_MS: u16 = 90;
pub const PLAY_START_MIN_MS: u16 = 25;
const LISTENER_QUEUE_CAP: usize = 8;
const RING_SLOTS: usize = 64; // 64 * 10ms = 640ms（支持蓝牙/音箱 +500ms 偏移校准）
const RING_MASK: usize = RING_SLOTS - 1;
const CROSSFADE_FRAMES: usize = 96; // 2ms @ 48kHz

/// `AudioMixing/rtprio.py` 移植：Windows `timeBeginPeriod(1)` + MMCSS `"Audio"` 实时调度优先级。
/// 零新增 Cargo 依赖（通过 `LoadLibraryA` / `GetProcAddress` 动态加载 `winmm.dll` 与 `avrt.dll`）。
#[cfg(windows)]
pub mod win_rtprio {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::PCSTR;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };

    static TIMER_RAISED: AtomicBool = AtomicBool::new(false);

    pub fn ensure_timer_resolution_1ms() {
        if TIMER_RAISED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        unsafe {
            if let Ok(h) = LoadLibraryA(PCSTR(b"winmm.dll\0".as_ptr())) {
                if let Some(p) = GetProcAddress(h, PCSTR(b"timeBeginPeriod\0".as_ptr())) {
                    let f: extern "system" fn(u32) -> u32 = std::mem::transmute(p);
                    let _ = f(1);
                }
            }
        }
    }

    /// 提升当前音频线程至 MMCSS `"Audio"` 任务（失败回退 `THREAD_PRIORITY_HIGHEST`）。
    pub fn boost_audio_thread() {
        ensure_timer_resolution_1ms();
        unsafe {
            if let Ok(h) = LoadLibraryA(PCSTR(b"avrt.dll\0".as_ptr())) {
                if let Some(p) =
                    GetProcAddress(h, PCSTR(b"AvSetMmThreadCharacteristicsW\0".as_ptr()))
                {
                    let f: extern "system" fn(*const u16, *mut u32) -> *mut c_void =
                        std::mem::transmute(p);
                    let task: [u16; 6] = [b'A' as u16, b'u' as u16, b'd' as u16, b'i' as u16, b'o' as u16, 0];
                    let mut idx = 0u32;
                    let handle = f(task.as_ptr(), &mut idx);
                    if !handle.is_null() {
                        return;
                    }
                }
            }
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }

    pub fn tune_udp_socket_buffers(sock: &std::net::UdpSocket, bytes: i32) {
        use std::os::windows::io::AsRawSocket;
        const SOL_SOCKET: i32 = 0xFFFF;
        const SO_SNDBUF: i32 = 0x1001;
        const SO_RCVBUF: i32 = 0x1002;
        let raw = sock.as_raw_socket() as usize;
        unsafe {
            if let Ok(h) = LoadLibraryA(PCSTR(b"ws2_32.dll\0".as_ptr())) {
                if let Some(p) = GetProcAddress(h, PCSTR(b"setsockopt\0".as_ptr())) {
                    let f: extern "system" fn(usize, i32, i32, *const i32, i32) -> i32 =
                        std::mem::transmute(p);
                    let _ = f(raw, SOL_SOCKET, SO_SNDBUF, &bytes, 4);
                    let _ = f(raw, SOL_SOCKET, SO_RCVBUF, &bytes, 4);
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub mod win_rtprio {
    pub fn ensure_timer_resolution_1ms() {}
    pub fn boost_audio_thread() {}
    pub fn tune_udp_socket_buffers(_sock: &std::net::UdpSocket, _bytes: i32) {}
}

// ============================================================================
// Pure-Rust Studio DSP (ported from haop2922-ai/AudioMixing format.py & wasapi.py)
// ============================================================================

/// 双声道 RBJ 双二阶滤波器（48kHz，f64 直接 II 转置型零量化底噪、零中间硬削波）。
#[derive(Clone, Copy)]
pub struct BiquadStereo {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1l: f64,
    z2l: f64,
    z1r: f64,
    z2r: f64,
}

impl Default for BiquadStereo {
    fn default() -> Self {
        Self {
            b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0,
            z1l: 0.0, z2l: 0.0, z1r: 0.0, z2r: 0.0,
        }
    }
}

impl BiquadStereo {
    #[inline]
    fn reset(&mut self) {
        self.z1l = 0.0;
        self.z2l = 0.0;
        self.z1r = 0.0;
        self.z2r = 0.0;
    }

    #[inline]
    fn is_bypass(&self) -> bool {
        (self.b0 - 1.0).abs() < 1e-9 && self.b1.abs() < 1e-9 && self.b2.abs() < 1e-9
    }

    fn set_bypass(&mut self) {
        self.b0 = 1.0;
        self.b1 = 0.0;
        self.b2 = 0.0;
        self.a1 = 0.0;
        self.a2 = 0.0;
        self.reset();
    }

    fn set_peaking(&mut self, freq: f64, q: f64, gain_db: f64, fs: f64) {
        if gain_db.abs() < 0.05 {
            self.set_bypass();
            return;
        }
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / fs;
        let cosw = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = (-2.0 * cosw) / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = (-2.0 * cosw) / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }

    fn set_low_shelf(&mut self, freq: f64, gain_db: f64, fs: f64) {
        if gain_db.abs() < 0.05 {
            self.set_bypass();
            return;
        }
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / fs;
        let cosw = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0f64.sqrt();
        let sa = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cosw + sa;
        self.b0 = (a * ((a + 1.0) - (a - 1.0) * cosw + sa)) / a0;
        self.b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cosw)) / a0;
        self.b2 = (a * ((a + 1.0) - (a - 1.0) * cosw - sa)) / a0;
        self.a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cosw)) / a0;
        self.a2 = ((a + 1.0) + (a - 1.0) * cosw - sa) / a0;
    }

    fn set_high_shelf(&mut self, freq: f64, gain_db: f64, fs: f64) {
        if gain_db.abs() < 0.05 {
            self.set_bypass();
            return;
        }
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / fs;
        let cosw = w0.cos();
        let alpha = w0.sin() / 2.0 * 2.0f64.sqrt();
        let sa = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cosw + sa;
        self.b0 = (a * ((a + 1.0) + (a - 1.0) * cosw + sa)) / a0;
        self.b1 = (-2.0 * a * ((a - 1.0) + (a + 1.0) * cosw)) / a0;
        self.b2 = (a * ((a + 1.0) + (a - 1.0) * cosw - sa)) / a0;
        self.a1 = (2.0 * ((a - 1.0) - (a + 1.0) * cosw)) / a0;
        self.a2 = ((a + 1.0) - (a - 1.0) * cosw - sa) / a0;
    }

    fn set_low_pass(&mut self, freq: f64, q: f64, fs: f64) {
        let w0 = 2.0 * std::f64::consts::PI * freq / fs;
        let cosw = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cosw) * 0.5) / a0;
        self.b1 = (1.0 - cosw) / a0;
        self.b2 = ((1.0 - cosw) * 0.5) / a0;
        self.a1 = (-2.0 * cosw) / a0;
        self.a2 = (1.0 - alpha) / a0;
        self.reset();
    }

    #[inline]
    fn process_mono_sample(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1l;
        self.z1l = self.b1 * x - self.a1 * y + self.z2l;
        self.z2l = self.b2 * x - self.a2 * y;
        if y.is_finite() { y } else { self.reset(); 0.0 }
    }

    #[inline]
    fn process_frame(&mut self, samples: &mut [f32]) {
        if self.is_bypass() {
            return;
        }
        for ch in samples.chunks_exact_mut(2) {
            let xl = ch[0] as f64;
            let yl = self.b0 * xl + self.z1l;
            self.z1l = self.b1 * xl - self.a1 * yl + self.z2l;
            self.z2l = self.b2 * xl - self.a2 * yl;

            let xr = ch[1] as f64;
            let yr = self.b0 * xr + self.z1r;
            self.z1r = self.b1 * xr - self.a1 * yr + self.z2r;
            self.z2r = self.b2 * xr - self.a2 * yr;

            if !yl.is_finite() || !yr.is_finite() {
                self.reset();
                ch[0] = 0.0;
                ch[1] = 0.0;
            } else {
                ch[0] = yl as f32;
                ch[1] = yr as f32;
            }
        }
    }
}

#[inline]
fn soft_limit_f32(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let a = x.abs();
    if a <= 0.95 {
        return x;
    }
    let over = (a - 0.95) / 0.045;
    let shaped = (0.95 + 0.045 * (over / (1.0 + over))).min(0.995);
    if x >= 0.0 { shaped } else { -shaped }
}

/// 声场角色分配（真左右声道隔离 + 级联 24dB/oct 165Hz 低音炮 + 相干 RBJ 人声凹陷 K歌）+ 5 段 f64 均衡器 + 软膝限幅。
pub struct SoundProcessorF32 {
    role: u8,
    eq_preset: u8,
    bands: [BiquadStereo; 5],
    sub_lpf1: BiquadStereo,
    sub_lpf2: BiquadStereo,
    karaoke_cut: BiquadStereo,
    switch_fade_rem: usize,
}

impl Default for SoundProcessorF32 {
    fn default() -> Self {
        let fs = SAMPLE_RATE as f64;
        let mut sub_lpf1 = BiquadStereo::default();
        let mut sub_lpf2 = BiquadStereo::default();
        sub_lpf1.set_low_pass(165.0, 0.7071, fs);
        sub_lpf2.set_low_pass(165.0, 0.7071, fs);
        let mut karaoke_cut = BiquadStereo::default();
        karaoke_cut.set_peaking(1100.0, 0.55, -18.0, fs);
        Self {
            role: ROLE_STEREO,
            eq_preset: EQ_FLAT,
            bands: [BiquadStereo::default(); 5],
            sub_lpf1,
            sub_lpf2,
            karaoke_cut,
            switch_fade_rem: 0,
        }
    }
}

impl SoundProcessorF32 {
    pub fn eq_gains_db(preset: u8) -> [f32; 5] {
        match preset {
            EQ_BASS => [4.5, 2.0, 0.0, -0.5, 0.5],
            EQ_VOCAL => [0.0, -0.5, 0.8, 1.5, 1.2],
            EQ_BRIGHT => [0.5, 0.0, 0.0, 1.5, 3.0],
            EQ_CINEMA => [3.5, 1.5, -0.5, 1.0, 2.0],
            EQ_NIGHT => [-4.0, -1.0, 1.5, -0.5, -2.5],
            _ => [0.0; 5],
        }
    }

    /// 预设前级衰减余量（线性），防止 EQ 增益推爆 -0.2dBFS 现代音乐导致低音破音或高音刺耳。
    #[inline]
    pub fn eq_preamp_linear(preset: u8) -> f32 {
        match preset {
            EQ_BASS => 0.668,   // -3.5 dB
            EQ_VOCAL => 0.891,  // -1.0 dB
            EQ_BRIGHT => 0.750, // -2.5 dB
            EQ_CINEMA => 0.708, // -3.0 dB
            EQ_NIGHT => 0.891,  // -1.0 dB
            _ => 1.0,
        }
    }

    pub fn configure(&mut self, role: u8, eq_preset: u8) {
        let fs = SAMPLE_RATE as f64;
        let next_role = role.min(ROLE_MAX);
        if self.role != next_role {
            if next_role == ROLE_SUBWOOFER {
                self.sub_lpf1.set_low_pass(165.0, 0.7071, fs);
                self.sub_lpf2.set_low_pass(165.0, 0.7071, fs);
            } else if next_role == ROLE_KARAOKE {
                self.karaoke_cut.set_peaking(1100.0, 0.55, -18.0, fs);
            }
            self.role = next_role;
            self.switch_fade_rem = 240; // 5ms 零爆音切换淡入
        }
        let next_eq = eq_preset.min(EQ_NIGHT);
        if self.eq_preset != next_eq {
            self.eq_preset = next_eq;
            let gains = Self::eq_gains_db(self.eq_preset);
            self.bands = [BiquadStereo::default(); 5];
            let freqs = match self.eq_preset {
                EQ_BASS => [55.0, 140.0, 1000.0, 3500.0, 10000.0],
                EQ_VOCAL => [60.0, 220.0, 1000.0, 3000.0, 10000.0],
                EQ_BRIGHT => [60.0, 220.0, 1000.0, 4500.0, 12000.0],
                EQ_CINEMA => [55.0, 180.0, 900.0, 3500.0, 11000.0],
                EQ_NIGHT => [60.0, 200.0, 1000.0, 3500.0, 10000.0],
                _ => [60.0, 230.0, 910.0, 3600.0, 12000.0],
            };
            self.bands[0].set_low_shelf(freqs[0], gains[0] as f64, fs);
            self.bands[1].set_peaking(freqs[1], 1.0, gains[1] as f64, fs);
            self.bands[2].set_peaking(freqs[2], 1.0, gains[2] as f64, fs);
            self.bands[3].set_peaking(freqs[3], 1.0, gains[3] as f64, fs);
            self.bands[4].set_high_shelf(freqs[4], gains[4] as f64, fs);
            self.switch_fade_rem = 240;
        }
    }

    pub fn process_stereo_frame(&mut self, samples: &mut [f32], role: u8, eq_preset: u8) {
        let prev_role = self.role;
        let prev_eq = self.eq_preset;
        self.configure(role, eq_preset);
        if self.role == ROLE_STEREO && self.eq_preset == EQ_FLAT {
            if prev_role != ROLE_STEREO || prev_eq != EQ_FLAT {
                self.switch_fade_rem = 240;
            }
            if self.switch_fade_rem > 0 {
                let total = 240.0f32;
                for ch in samples.chunks_exact_mut(2) {
                    if self.switch_fade_rem == 0 {
                        break;
                    }
                    let ramp = (total - self.switch_fade_rem as f32) / total;
                    let g = 0.25 + 0.75 * ramp;
                    ch[0] *= g;
                    ch[1] *= g;
                    self.switch_fade_rem -= 1;
                }
            }
            return;
        }
        if self.eq_preset != EQ_FLAT {
            let preamp = Self::eq_preamp_linear(self.eq_preset);
            for s in samples.iter_mut() {
                *s *= preamp;
            }
            for b in &mut self.bands {
                b.process_frame(samples);
            }
        }
        match self.role {
            ROLE_LEFT_ONLY => {
                // 真左声道隔离：右声道静音，左声道原样直出
                for ch in samples.chunks_exact_mut(2) {
                    ch[1] = 0.0;
                }
            }
            ROLE_RIGHT_ONLY => {
                // 真右声道隔离：左声道静音，右声道原样直出
                for ch in samples.chunks_exact_mut(2) {
                    ch[0] = 0.0;
                }
            }
            ROLE_MONO_MIX => {
                for ch in samples.chunks_exact_mut(2) {
                    let m = (ch[0] + ch[1]) * 0.5;
                    ch[0] = m;
                    ch[1] = m;
                }
            }
            ROLE_SUBWOOFER => {
                for ch in samples.chunks_exact_mut(2) {
                    let m = (ch[0] as f64 + ch[1] as f64) * 0.5;
                    let y1 = self.sub_lpf1.process_mono_sample(m);
                    let y2 = self.sub_lpf2.process_mono_sample(y1);
                    let out = (y2 * 1.22) as f32;
                    ch[0] = out;
                    ch[1] = out;
                }
            }
            ROLE_KARAOKE => {
                // 单级 f64 RBJ 峰值凹陷（1100Hz, Q=0.55, -18dB）仅作用于中置声道 Mid，零梳状发水失真
                for ch in samples.chunks_exact_mut(2) {
                    let l = ch[0] as f64;
                    let r = ch[1] as f64;
                    let mid = (l + r) * 0.5;
                    let side = (l - r) * 0.5;
                    let mid_cut = self.karaoke_cut.process_mono_sample(mid);
                    ch[0] = (mid_cut + side * 1.15) as f32;
                    ch[1] = (mid_cut - side * 1.15) as f32;
                }
            }
            _ => {}
        }
        let fade_total = 240.0f32;
        for ch in samples.chunks_exact_mut(2) {
            let g = if self.switch_fade_rem > 0 {
                let ramp = (fade_total - self.switch_fade_rem as f32) / fade_total;
                self.switch_fade_rem -= 1;
                0.25 + 0.75 * ramp
            } else {
                1.0
            };
            ch[0] = soft_limit_f32(ch[0] * g);
            ch[1] = soft_limit_f32(ch[1] * g);
        }
    }
}

/// 4+1 UDP XOR 奇偶纠错编码器：每 4 帧（`seq & !3`）生成 1 个 FEC 冗余包，单包丢包无损恢复。
pub struct FecEncoder {
    group_base: u32,
    count: u8,
    codec: u8,
    parity: Vec<u8>,
}

impl Default for FecEncoder {
    fn default() -> Self {
        Self {
            group_base: u32::MAX,
            count: 0,
            codec: CODEC_PCM_F32,
            parity: Vec::with_capacity(PCM_F32_FRAME_BYTES + 2),
        }
    }
}

impl FecEncoder {
    pub fn push(&mut self, seq: u32, codec: u8, payload: &[u8]) -> Option<(u32, u8, Vec<u8>)> {
        let base = seq & !(FEC_GROUP_K as u32 - 1);
        if base != self.group_base || codec != self.codec {
            self.group_base = base;
            self.count = 0;
            self.codec = codec;
            self.parity.clear();
        }
        let need = payload.len() + 2;
        if self.parity.len() < need {
            self.parity.resize(need, 0);
        }
        let len_bytes = (payload.len() as u16).to_le_bytes();
        self.parity[0] ^= len_bytes[0];
        self.parity[1] ^= len_bytes[1];
        for (dst, &src) in self.parity[2..need].iter_mut().zip(payload.iter()) {
            *dst ^= src;
        }
        self.count = self.count.saturating_add(1);
        if self.count >= FEC_GROUP_K as u8 {
            let out = self.parity.clone();
            self.count = 0;
            self.group_base = u32::MAX;
            self.parity.clear();
            Some((base, codec, out))
        } else {
            None
        }
    }
}

struct FecGroup {
    base: u32,
    codec: u8,
    mask: u8,
    frames: [Option<Vec<u8>>; FEC_GROUP_K],
    parity: Option<Vec<u8>>,
    recovered: bool,
}

impl FecGroup {
    fn new(base: u32, codec: u8) -> Self {
        Self {
            base,
            codec,
            mask: 0,
            frames: [None, None, None, None],
            parity: None,
            recovered: false,
        }
    }

    fn try_recover(&mut self) -> Option<(u32, u8, Vec<u8>)> {
        if self.recovered {
            return None;
        }
        let full_mask = (1u8 << FEC_GROUP_K) - 1;
        if self.mask.count_ones() as usize != FEC_GROUP_K - 1 {
            return None;
        }
        let parity = self.parity.as_ref()?;
        let missing_idx = (!self.mask & full_mask).trailing_zeros() as usize;
        if missing_idx >= FEC_GROUP_K || parity.len() < 2 {
            return None;
        }
        let mut rec = parity.clone();
        for (i, slot) in self.frames.iter().enumerate() {
            if i == missing_idx {
                continue;
            }
            let Some(data) = slot else { return None };
            let len_b = (data.len() as u16).to_le_bytes();
            rec[0] ^= len_b[0];
            rec[1] ^= len_b[1];
            let need = data.len() + 2;
            if rec.len() < need {
                return None;
            }
            for (dst, &src) in rec[2..need].iter_mut().zip(data.iter()) {
                *dst ^= src;
            }
        }
        let orig_len = u16::from_le_bytes([rec[0], rec[1]]) as usize;
        if orig_len > rec.len().saturating_sub(2) {
            return None;
        }
        self.recovered = true;
        Some((self.base + missing_idx as u32, self.codec, rec[2..2 + orig_len].to_vec()))
    }
}

/// 4 组滑动窗口 XOR FEC 解码器：同一组内任意 1 包丢失时位精确还原原始音频帧。
pub struct FecDecoder {
    groups: VecDeque<FecGroup>,
    pub recovered_count: u64,
}

impl Default for FecDecoder {
    fn default() -> Self {
        Self {
            groups: VecDeque::with_capacity(6),
            recovered_count: 0,
        }
    }
}

impl FecDecoder {
    fn group_mut(&mut self, base: u32, codec: u8) -> &mut FecGroup {
        if let Some(pos) = self.groups.iter().position(|g| g.base == base) {
            if self.groups[pos].codec != codec {
                self.groups[pos] = FecGroup::new(base, codec);
            }
            return &mut self.groups[pos];
        }
        if self.groups.len() >= 6 {
            self.groups.pop_front();
        }
        self.groups.push_back(FecGroup::new(base, codec));
        self.groups.back_mut().unwrap()
    }

    pub fn on_data_packet(&mut self, seq: u32, codec: u8, payload: &[u8]) -> Option<(u32, u8, Vec<u8>)> {
        let base = seq & !(FEC_GROUP_K as u32 - 1);
        let slot = (seq - base) as usize;
        let g = self.group_mut(base, codec);
        g.frames[slot] = Some(payload.to_vec());
        g.mask |= 1u8 << slot;
        let rec = g.try_recover();
        if rec.is_some() {
            self.recovered_count = self.recovered_count.saturating_add(1);
        }
        rec
    }

    pub fn on_fec_packet(&mut self, seq_base: u32, codec: u8, parity: &[u8]) -> Option<(u32, u8, Vec<u8>)> {
        let g = self.group_mut(seq_base, codec);
        g.parity = Some(parity.to_vec());
        let rec = g.try_recover();
        if rec.is_some() {
            self.recovered_count = self.recovered_count.saturating_add(1);
        }
        rec
    }
}

/// 三时间戳 NTP/Snapcast 时钟同步估计算法（9 样本滑窗 + RTT 毛刺剔除 + 中位数偏移）。
pub struct ClockSyncEstimator {
    samples: VecDeque<(u64, i64)>, // (rtt_us, offset_us = host_us - client_us)
    last_rtt_us: u64,
}

impl Default for ClockSyncEstimator {
    fn default() -> Self {
        Self {
            samples: VecDeque::with_capacity(9),
            last_rtt_us: 0,
        }
    }
}

impl ClockSyncEstimator {
    pub fn record(&mut self, t0_client_us: u64, t1_host_us: u64, t2_client_us: u64) {
        if t2_client_us < t0_client_us {
            return;
        }
        let rtt = t2_client_us - t0_client_us;
        let midpoint = t0_client_us as i128 + (rtt as i128) / 2;
        let offset = (t1_host_us as i128 - midpoint) as i64;
        self.last_rtt_us = rtt;
        if self.samples.len() >= 3 {
            let min_rtt = self.samples.iter().map(|&(r, _)| r).min().unwrap_or(rtt);
            if rtt > min_rtt.saturating_mul(2).saturating_add(8_000) {
                return;
            }
        }
        if self.samples.len() >= 9 {
            self.samples.pop_front();
        }
        self.samples.push_back((rtt, offset));
    }

    pub fn synced(&self) -> bool {
        self.samples.len() >= 2
    }

    pub fn median_offset_us(&self) -> i64 {
        if self.samples.is_empty() {
            return 0;
        }
        let mut offs: Vec<i64> = self.samples.iter().map(|&(_, o)| o).collect();
        offs.sort_unstable();
        offs[offs.len() / 2]
    }

    pub fn rtt_ms(&self) -> f32 {
        self.last_rtt_us as f32 / 1000.0
    }
}

pub fn pack_ping_payload(t0_us: u64, client_buf_ms: u32, flags: u32) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..8].copy_from_slice(&t0_us.to_le_bytes());
    b[8..12].copy_from_slice(&client_buf_ms.to_le_bytes());
    b[12..16].copy_from_slice(&flags.to_le_bytes());
    b
}

pub fn unpack_ping_payload(raw: &[u8]) -> Option<(u64, u32, u32)> {
    if raw.len() < 16 {
        return None;
    }
    let t0 = u64::from_le_bytes(raw[0..8].try_into().ok()?);
    let buf = u32::from_le_bytes(raw[8..12].try_into().ok()?);
    let flags = u32::from_le_bytes(raw[12..16].try_into().ok()?);
    Some((t0, buf, flags))
}

pub fn pack_pong_payload(
    echo_t0_us: u64,
    t1_host_us: u64,
    host_cur_seq: u32,
    group_target_ms: u16,
    host_seq_ts_us: u64,
) -> [u8; 32] {
    let mut b = [0u8; 32];
    b[0..8].copy_from_slice(&echo_t0_us.to_le_bytes());
    b[8..16].copy_from_slice(&t1_host_us.to_le_bytes());
    b[16..20].copy_from_slice(&host_cur_seq.to_le_bytes());
    b[20..22].copy_from_slice(&group_target_ms.to_le_bytes());
    b[24..32].copy_from_slice(&host_seq_ts_us.to_le_bytes());
    b
}

pub fn unpack_pong_payload(raw: &[u8]) -> Option<(u64, u64, u32, u16, u64)> {
    if raw.len() < 32 {
        return None;
    }
    let echo_t0 = u64::from_le_bytes(raw[0..8].try_into().ok()?);
    let t1_host = u64::from_le_bytes(raw[8..16].try_into().ok()?);
    let host_seq = u32::from_le_bytes(raw[16..20].try_into().ok()?);
    let grp_ms = u16::from_le_bytes(raw[20..22].try_into().ok()?);
    let seq_ts = u64::from_le_bytes(raw[24..32].try_into().ok()?);
    Some((echo_t0, t1_host, host_seq, grp_ms, seq_ts))
}

/// 纯 Rust 双啁啾差分声学自动对齐引擎（500–4000Hz 对数 Chirp + 迭代基 2 FFT + 带通 GCC-PHAT）。
pub mod acoustic_align {
    use super::SAMPLE_RATE;
    use std::f32::consts::PI;

    pub const CHIRP_MS: usize = 350;
    pub const CHIRP_SAMPLES: usize = (SAMPLE_RATE as usize * CHIRP_MS) / 1000; // 16_800
    pub const CHIRP_GAP_SAMPLES: usize = SAMPLE_RATE as usize; // 1.000s = 48_000

    #[derive(Clone, Copy, Debug)]
    pub struct AcousticAlignResult {
        pub lag_ms: f32,
        pub peak1_sample: usize,
        pub peak2_sample: usize,
        pub confidence: f32,
    }

    pub fn generate_log_chirp() -> Vec<f32> {
        let n = CHIRP_SAMPLES;
        let f0 = 500.0f64;
        let f1 = 4000.0f64;
        let dur = n as f64 / SAMPLE_RATE as f64;
        let k = (f1 / f0).ln() / dur;
        let fade = 480usize; // 10ms fade-in / fade-out
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f64 / SAMPLE_RATE as f64;
            let phase = 2.0 * std::f64::consts::PI * f0 * ((k * t).exp() - 1.0) / k;
            let win = if i < fade {
                0.5 * (1.0 - (PI * i as f32 / fade as f32).cos())
            } else if i + fade >= n {
                0.5 * (1.0 - (PI * (n - 1 - i) as f32 / fade as f32).cos())
            } else {
                1.0
            };
            out.push((phase.sin() as f32) * win * 0.42);
        }
        out
    }

    pub fn fft_radix2(re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = re.len();
        debug_assert!(n.is_power_of_two() && im.len() == n);
        let mut j = 0usize;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0f32 } else { -1.0f32 };
        let mut len = 2usize;
        while len <= n {
            let half = len >> 1;
            let ang = sign * 2.0 * PI / len as f32;
            let wlen_r = ang.cos();
            let wlen_i = ang.sin();
            let mut i = 0usize;
            while i < n {
                let mut wr = 1.0f32;
                let mut wi = 0.0f32;
                for k in 0..half {
                    let ur = re[i + k];
                    let ui = im[i + k];
                    let vr = re[i + k + half] * wr - im[i + k + half] * wi;
                    let vi = re[i + k + half] * wi + im[i + k + half] * wr;
                    re[i + k] = ur + vr;
                    im[i + k] = ui + vi;
                    re[i + k + half] = ur - vr;
                    im[i + k + half] = ui - vi;
                    let nwr = wr * wlen_r - wi * wlen_i;
                    wi = wr * wlen_i + wi * wlen_r;
                    wr = nwr;
                }
                i += len;
            }
            len <<= 1;
        }
        if inverse {
            let inv_n = 1.0 / n as f32;
            for x in re.iter_mut() {
                *x *= inv_n;
            }
            for x in im.iter_mut() {
                *x *= inv_n;
            }
        }
    }

    /// 定位双啁啾峰值 `S1`（主机扬声器）与 `S2`（远端设备扬声器），自动抵消麦克风采音延迟。
    pub fn gcc_phat_find_two_peaks(
        recording: &[f32],
        chirp: &[f32],
        expected_gap_samples: usize,
        min_lag_ms: f32,
        max_lag_ms: f32,
    ) -> Option<AcousticAlignResult> {
        if recording.len() < chirp.len() + expected_gap_samples / 2 || chirp.is_empty() {
            return None;
        }
        let n = (recording.len() + chirp.len()).next_power_of_two();
        let mut x_re = vec![0.0f32; n];
        let mut x_im = vec![0.0f32; n];
        let mut y_re = vec![0.0f32; n];
        let mut y_im = vec![0.0f32; n];
        x_re[..recording.len()].copy_from_slice(recording);
        y_re[..chirp.len()].copy_from_slice(chirp);

        fft_radix2(&mut x_re, &mut x_im, false);
        fft_radix2(&mut y_re, &mut y_im, false);

        let df = SAMPLE_RATE as f32 / n as f32;
        for k in 0..n {
            let bin = if k <= n / 2 { k } else { n - k };
            let freq = bin as f32 * df;
            let weight = if (450.0..=4200.0).contains(&freq) { 1.0 } else { 0.0 };
            let pr = x_re[k] * y_re[k] + x_im[k] * y_im[k];
            let pi = x_im[k] * y_re[k] - x_re[k] * y_im[k];
            let mag = (pr * pr + pi * pi).sqrt() + 1e-6;
            x_re[k] = (pr / mag) * weight;
            x_im[k] = (pi / mag) * weight;
        }
        fft_radix2(&mut x_re, &mut x_im, true);

        let limit = recording.len().saturating_sub(chirp.len() / 2);
        let mut g_max = 0.0f32;
        let mut sq_sum = 0.0f64;
        for &v in &x_re[..limit] {
            let a = v.abs();
            if a > g_max {
                g_max = a;
            }
            sq_sum += (v as f64) * (v as f64);
        }
        let rms = (sq_sum / limit.max(1) as f64).sqrt() as f32 + 1e-9;
        if g_max < rms * 5.0 {
            return None;
        }

        // 在前半段搜索第一个强峰 S1（阈值 0.40 * global_max，防止远端声音更大时把 S2 误认成 S1）
        let p1_search_end = (expected_gap_samples as isize + (min_lag_ms.max(-250.0) * 48.0) as isize)
            .max(24_000) as usize;
        let p1_end = p1_search_end.min(limit);
        let mut p1_idx = 0usize;
        let mut p1_val = 0.0f32;
        for i in 0..p1_end {
            let a = x_re[i].abs();
            if a > p1_val {
                p1_val = a;
                p1_idx = i;
            }
        }
        if p1_val < g_max * 0.40 {
            // 回退：扫描全段取最早超过 0.45 * g_max 的局部峰
            let mut found = None;
            for i in 0..limit {
                if x_re[i].abs() >= g_max * 0.45 {
                    let end = (i + 480).min(limit);
                    let mut bi = i;
                    let mut bv = 0.0f32;
                    for j in i..end {
                        if x_re[j].abs() > bv {
                            bv = x_re[j].abs();
                            bi = j;
                        }
                    }
                    found = Some((bi, bv));
                    break;
                }
            }
            let (bi, bv) = found?;
            p1_idx = bi;
            p1_val = bv;
        }

        let s2_lo = (p1_idx as isize + expected_gap_samples as isize + (min_lag_ms * 48.0) as isize)
            .max(p1_idx as isize + 4800) as usize;
        let s2_hi = ((p1_idx as isize + expected_gap_samples as isize + (max_lag_ms * 48.0) as isize)
            .max(s2_lo as isize + 1) as usize)
            .min(limit);
        if s2_lo >= s2_hi {
            return None;
        }
        let mut p2_idx = s2_lo;
        let mut p2_val = 0.0f32;
        for i in s2_lo..s2_hi {
            let a = x_re[i].abs();
            if a > p2_val {
                p2_val = a;
                p2_idx = i;
            }
        }
        let confidence = p1_val.min(p2_val) / rms;
        if confidence < 5.5 {
            return None;
        }
        let lag_ms = ((p2_idx as f64 - p1_idx as f64) - expected_gap_samples as f64) / 48.0;
        Some(AcousticAlignResult {
            lag_ms: lag_ms as f32,
            peak1_sample: p1_idx,
            peak2_sample: p2_idx,
            confidence,
        })
    }

    /// 5 轮同步脉冲周期：480ms @ 48kHz（无混叠覆盖 12..=430ms 多设备声学延迟差）。
    pub const MSEQ_PERIOD_SAMPLES: usize = 23_040;
    pub const MSEQ_PULSES: usize = 5;

    #[derive(Clone, Copy, Debug)]
    pub struct MultiPulseAlignResult {
        pub delta_ms: f32,
        pub snr_db: f32,
        pub peak_fast: usize,
        pub peak_slow: usize,
        pub pulses_folded: usize,
    }

    /// 生成 10 阶 LFSR 最大长度序列（1023 码片 × 3 采样点 ≈ 64ms）并施加汉明窗与简易带限，
    /// 兼具 `gavv/signal-estimator` 强抗噪自相关尖峰与扬声器友好频响。
    pub fn generate_mseq_pulse() -> Vec<f32> {
        let mut lfsr: u16 = 0x03FF; // 10-bit seed (x^10 + x^3 + 1)
        let chips = 1023usize;
        let spc = 3usize;
        let n = chips * spc;
        let mut raw = Vec::with_capacity(n);
        for _ in 0..chips {
            let bit = ((lfsr >> 0) ^ (lfsr >> 3)) & 1;
            let val = if (lfsr & 1) != 0 { 1.0f32 } else { -1.0f32 };
            lfsr = (lfsr >> 1) | (bit << 9);
            for _ in 0..spc {
                raw.push(val);
            }
        }
        // 简易一阶高通(~450Hz) + 低通(~4500Hz) + 汉明窗，抑制直流/低频炸音与高频杂散
        let hp_a = 0.94f32;
        let lp_a = 0.45f32;
        let mut prev_x = 0.0f32;
        let mut hp_y = 0.0f32;
        let mut lp_y = 0.0f32;
        let mut max_abs = 1e-6f32;
        for (i, s) in raw.iter_mut().enumerate() {
            let x = *s;
            hp_y = hp_a * (hp_y + x - prev_x);
            prev_x = x;
            lp_y += lp_a * (hp_y - lp_y);
            let w = 0.54 - 0.46 * (2.0 * PI * i as f32 / (n - 1) as f32).cos();
            let v = lp_y * w;
            *s = v;
            if v.abs() > max_abs {
                max_abs = v.abs();
            }
        }
        let scale = 0.55 / max_abs;
        for s in raw.iter_mut() {
            *s *= scale;
        }
        raw
    }

    /// 折叠平均多轮同步 M-Sequence 脉冲 → 带通 GCC-PHAT 双峰检测（剔除 ±12ms 早期反射）。
    pub fn analyze_simultaneous_mseq(recording: &[f32], pulse: &[f32]) -> Option<MultiPulseAlignResult> {
        let pulses = recording.len() / MSEQ_PERIOD_SAMPLES;
        if pulses < 2 || pulse.is_empty() || pulse.len() >= MSEQ_PERIOD_SAMPLES {
            return None;
        }
        let use_pulses = pulses.min(MSEQ_PULSES);
        let mut folded = vec![0.0f32; MSEQ_PERIOD_SAMPLES];
        for p in 0..use_pulses {
            let base = p * MSEQ_PERIOD_SAMPLES;
            for i in 0..MSEQ_PERIOD_SAMPLES {
                folded[i] += recording[base + i];
            }
        }
        let inv_p = 1.0 / use_pulses as f32;
        for x in folded.iter_mut() {
            *x *= inv_p;
        }

        // 循环互相关 FFT（2^15 = 32768）：把 folded 补齐至 nfft（或直接对周期做线性+循环折回）
        let nfft = (MSEQ_PERIOD_SAMPLES + pulse.len()).next_power_of_two();
        let mut x_re = vec![0.0f32; nfft];
        let mut x_im = vec![0.0f32; nfft];
        let mut y_re = vec![0.0f32; nfft];
        let mut y_im = vec![0.0f32; nfft];
        x_re[..MSEQ_PERIOD_SAMPLES].copy_from_slice(&folded);
        // 追加头部 wrap-around，保证靠近周期末尾的脉冲也被完整匹配
        let wrap = (nfft - MSEQ_PERIOD_SAMPLES).min(pulse.len());
        x_re[MSEQ_PERIOD_SAMPLES..MSEQ_PERIOD_SAMPLES + wrap].copy_from_slice(&folded[..wrap]);
        y_re[..pulse.len()].copy_from_slice(pulse);

        fft_radix2(&mut x_re, &mut x_im, false);
        fft_radix2(&mut y_re, &mut y_im, false);

        let df = SAMPLE_RATE as f32 / nfft as f32;
        for k in 0..nfft {
            let bin = if k <= nfft / 2 { k } else { nfft - k };
            let freq = bin as f32 * df;
            let weight = if (450.0..=4500.0).contains(&freq) { 1.0 } else { 0.0 };
            let pr = x_re[k] * y_re[k] + x_im[k] * y_im[k];
            let pi = x_im[k] * y_re[k] - x_re[k] * y_im[k];
            let mag = (pr * pr + pi * pi).sqrt() + 1e-6;
            x_re[k] = (pr / mag) * weight;
            x_im[k] = (pi / mag) * weight;
        }
        fft_radix2(&mut x_re, &mut x_im, true);

        let corr = &x_re[..MSEQ_PERIOD_SAMPLES];
        let mut p1_idx = 0usize;
        let mut p1_val = 0.0f32;
        for (i, &v) in corr.iter().enumerate() {
            let a = v.abs();
            if a > p1_val {
                p1_val = a;
                p1_idx = i;
            }
        }
        let guard = (SAMPLE_RATE as usize * 4) / 1000; // ±4ms 剔除近距直达瓣，保留 5ms+ 跨设备偏移
        let circ_dist = |a: usize, b: usize| -> usize {
            let d = if a >= b { a - b } else { b - a };
            d.min(MSEQ_PERIOD_SAMPLES - d)
        };
        let mut sq_sum = 0.0f64;
        let mut noise_n = 0usize;
        let mut p2_idx = 0usize;
        let mut p2_val = 0.0f32;
        for (i, &v) in corr.iter().enumerate() {
            if circ_dist(i, p1_idx) < guard {
                continue;
            }
            let a = v.abs();
            sq_sum += (v as f64) * (v as f64);
            noise_n += 1;
            if a > p2_val {
                p2_val = a;
                p2_idx = i;
            }
        }
        let rms = (sq_sum / noise_n.max(1) as f64).sqrt() as f32 + 1e-9;
        let snr_db = 20.0 * (p1_val.min(p2_val) / rms).max(1e-6).log10();
        if snr_db < 7.0 || p2_val < p1_val * 0.06 {
            return None;
        }
        let mut delta_samples = (p2_idx + MSEQ_PERIOD_SAMPLES - p1_idx) % MSEQ_PERIOD_SAMPLES;
        let (peak_fast, peak_slow) = if delta_samples <= MSEQ_PERIOD_SAMPLES / 2 {
            (p1_idx, p2_idx)
        } else {
            delta_samples = MSEQ_PERIOD_SAMPLES - delta_samples;
            (p2_idx, p1_idx)
        };
        let delta_ms = delta_samples as f32 / 48.0;
        if !(5.0..=430.0).contains(&delta_ms) {
            return None;
        }
        Some(MultiPulseAlignResult {
            delta_ms,
            snr_db,
            peak_fast,
            peak_slow,
            pulses_folded: use_pulses,
        })
    }
}

/// 借鉴 `roc-toolkit` / `snapcast`：连续 PI 闭环晶振漂移微重采样器（±14ms 宽死区完全直通，
/// 最大 ±150ppm 4 点 Catmull-Rom 三次 Hermite 插值，消除高频发糊与周期跳帧）。
pub struct DriftCompensator {
    ema_err_ms: f32,
    integ: f32,
    frac: f64,
    hl: [f32; 3],
    hr: [f32; 3],
    ratio: f64,
}

impl Default for DriftCompensator {
    fn default() -> Self {
        Self {
            ema_err_ms: 0.0,
            integ: 0.0,
            frac: 0.0,
            hl: [0.0; 3],
            hr: [0.0; 3],
            ratio: 1.0,
        }
    }
}

#[inline]
fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3)
}

impl DriftCompensator {
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    pub fn update_error_ms(&mut self, buf_ms: f32, target_ms: f32) {
        // 对齐 AudioMixing rtpaudio.py v2.54.16：以 target + 10ms 为中性深度、±15ms 宽死区完全直通，
        // 过深时最多 +100ppm（≈1.7 音分），欠载时允许 -300ppm 回填补满即停，杜绝高频变调与插值发糊。
        let err = buf_ms - (target_ms + 10.0);
        self.ema_err_ms += (err - self.ema_err_ms) * 0.04;
        if self.ema_err_ms.abs() <= 15.0 {
            self.integ *= 0.995;
            self.ratio = 1.0;
            return;
        }
        self.integ = (self.integ + self.ema_err_ms * 0.0005).clamp(-10.0, 10.0);
        let adj_ppm = (self.ema_err_ms * 3.5 + self.integ * 6.0).clamp(-300.0, 100.0);
        self.ratio = (1.0 + adj_ppm as f64 * 1e-6).clamp(0.9997, 1.0001);
    }

    pub fn process_frame(&mut self, in_stereo: &[f32], out_stereo: &mut Vec<f32>) {
        out_stereo.clear();
        let frames = in_stereo.len() / 2;
        if frames == 0 {
            return;
        }
        if (self.ratio - 1.0).abs() < 1e-6 {
            out_stereo.extend_from_slice(&in_stereo[..frames * 2]);
            let get = |idx: usize, ch: usize| in_stereo[idx * 2 + ch];
            if frames >= 3 {
                self.hl = [get(frames - 3, 0), get(frames - 2, 0), get(frames - 1, 0)];
                self.hr = [get(frames - 3, 1), get(frames - 2, 1), get(frames - 1, 1)];
            } else {
                self.hl = [self.hl[2], get(0, 0), get(frames - 1, 0)];
                self.hr = [self.hr[2], get(0, 1), get(frames - 1, 1)];
            }
            self.frac = 0.0;
            return;
        }
        out_stereo.reserve(frames * 2 + 4);
        let sample_at = |i: isize, hist: &[f32; 3], ch: usize| -> f32 {
            if i < 0 {
                let hi = (3 + i).clamp(0, 2) as usize;
                hist[hi]
            } else {
                let k = (i as usize).min(frames - 1);
                in_stereo[k * 2 + ch]
            }
        };
        let mut pos = self.frac;
        let max_pos = frames as f64;
        while pos < max_pos {
            let idx = pos.floor() as isize;
            let t = (pos - idx as f64) as f32;
            let l = catmull_rom(
                sample_at(idx - 1, &self.hl, 0),
                sample_at(idx, &self.hl, 0),
                sample_at(idx + 1, &self.hl, 0),
                sample_at(idx + 2, &self.hl, 0),
                t,
            );
            let r = catmull_rom(
                sample_at(idx - 1, &self.hr, 1),
                sample_at(idx, &self.hr, 1),
                sample_at(idx + 1, &self.hr, 1),
                sample_at(idx + 2, &self.hr, 1),
                t,
            );
            out_stereo.push(l.clamp(-1.0, 1.0));
            out_stereo.push(r.clamp(-1.0, 1.0));
            pos += self.ratio;
        }
        self.frac = (pos - max_pos).clamp(0.0, 1.0);
        let get = |idx: usize, ch: usize| in_stereo[idx * 2 + ch];
        if frames >= 3 {
            self.hl = [get(frames - 3, 0), get(frames - 2, 0), get(frames - 1, 0)];
            self.hr = [get(frames - 3, 1), get(frames - 2, 1), get(frames - 1, 1)];
        } else {
            self.hl = [self.hl[2], get(0, 0), get(frames - 1, 0)];
            self.hr = [self.hr[2], get(0, 1), get(frames - 1, 1)];
        }
    }
}

/// 快速 xorshift32 TPDF 三角概率抖动器（静音样本保持绝对零，低电平量化无谐波失真）。
pub struct TpdfDither {
    state: u32,
}

impl Default for TpdfDither {
    fn default() -> Self {
        Self::new(0x9E37_79B9)
    }
}

impl TpdfDither {
    pub fn new(seed: u32) -> Self {
        Self { state: if seed == 0 { 0x9E37_79B9 } else { seed } }
    }

    #[inline]
    fn next_unit_f32(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        (x >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    #[inline]
    pub fn quantize_i16(&mut self, sample: f32) -> i16 {
        if !sample.is_finite() || sample.abs() < 1e-7 {
            return 0;
        }
        let d = self.next_unit_f32() - self.next_unit_f32();
        (sample.clamp(-1.0, 1.0) * 32767.0 + d)
            .round()
            .clamp(-32768.0, 32767.0) as i16
    }

    pub fn quantize_slice_i16(&mut self, src: &[f32], dst: &mut [i16]) {
        for (d, &s) in dst.iter_mut().zip(src.iter()) {
            *d = self.quantize_i16(s);
        }
    }
}

/// 复刻 `AudioMixing/local.py::_apply_gain_ramp`：块内逐样本线性过渡增益 + 高于 0.85 软膝限幅，
/// 拖动音量滑杆零阶跃咔哒声、零设备重开。
pub struct GainRampF32 {
    current: f32,
}

impl Default for GainRampF32 {
    fn default() -> Self {
        Self { current: 1.0 }
    }
}

impl GainRampF32 {
    pub fn current(&self) -> f32 {
        self.current
    }

    pub fn apply_stereo_frame(&mut self, samples: &mut [f32], target_gain: f32) {
        let target = target_gain.clamp(0.0, 2.0);
        if (self.current - 1.0).abs() < 1e-4 && (target - 1.0).abs() < 1e-4 {
            self.current = 1.0;
            return;
        }
        let frames = samples.len() / 2;
        if frames == 0 {
            self.current = target;
            return;
        }
        let step = (target - self.current) / frames as f32;
        let knee = 0.85f32;
        let ceiling = 0.99f32;
        let span = ceiling - knee;
        let soft_limit = target > 1.0 || self.current > 1.0;
        for i in 0..frames {
            let g = self.current + step * i as f32;
            for ch in 0..2 {
                let idx = i * 2 + ch;
                let mut v = samples[idx] * g;
                if soft_limit {
                    let a = v.abs();
                    if a > knee {
                        let over = (a - knee) / span;
                        let shaped = knee + span * (over / (1.0 + over));
                        v = if v >= 0.0 { shaped } else { -shaped };
                    }
                }
                samples[idx] = v.clamp(-1.0, 1.0);
            }
        }
        self.current = target;
    }
}

/// 移植自 `haop2922-ai/AudioMixing`：20Hz 一阶隔直高通（消除直流偏置与低频闷糊）
/// + 块级快压慢放 AGC（0.98 阈值，快压 0.5× / 慢放 +0.03）+ 0.95 膝点 `tanh` 软限幅。
pub struct OutputStageF32 {
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    mix_agc: f32,
}

impl Default for OutputStageF32 {
    fn default() -> Self {
        Self {
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            mix_agc: 1.0,
        }
    }
}

impl OutputStageF32 {
    pub fn reset(&mut self) {
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.mix_agc = 1.0;
    }

    pub fn agc(&self) -> f32 {
        self.mix_agc
    }

    pub fn process_stereo_frame(&mut self, samples: &mut [f32]) {
        const DC_ALPHA: f32 = 0.998_037; // 1 - 2π*15/48000 (零低频滚降)
        let mut max_abs = 0.0f32;
        for ch in samples.chunks_exact_mut(2) {
            for c in 0..2 {
                let x = if ch[c].is_finite() { ch[c] } else { 0.0 };
                let y = DC_ALPHA * (self.dc_y[c] + x - self.dc_x[c]);
                self.dc_x[c] = x;
                self.dc_y[c] = y;
                ch[c] = y;
                let a = y.abs();
                if a > max_abs {
                    max_abs = a;
                }
            }
        }
        let target = if max_abs > 0.98 { 0.98 / max_abs } else { 1.0 };
        if target < self.mix_agc {
            self.mix_agc = target.max(self.mix_agc * 0.5);
        } else if self.mix_agc < target {
            self.mix_agc = target.min(self.mix_agc + 0.03);
        }
        let g = self.mix_agc;
        for s in samples.iter_mut() {
            let mut x = *s * g;
            if x > 0.95 {
                x = 0.95 + 0.05 * ((x - 0.95) / 0.05).tanh();
            } else if x < -0.95 {
                x = -(0.95 + 0.05 * ((-x - 0.95) / 0.05).tanh());
            }
            *s = x.clamp(-1.0, 1.0);
        }
    }
}

const SINC_TABLE_BITS: usize = 10;
const SINC_TABLE_SIZE: usize = 1 << SINC_TABLE_BITS;

/// 流式多相 Blackman 加窗 Sinc 重采样器（带抗混叠截止频率缩放，跨块连续无 100Hz 边沿杂音）。
pub struct SincResampler {
    channels: usize,
    ratio: f64,
    z: usize,
    span: usize,
    taps: Vec<f32>,
    buf: Vec<f32>,
    pos: f64,
    enabled: bool,
}

impl SincResampler {
    pub fn new(src_rate: u32, dst_rate: u32, channels: usize) -> Self {
        let ch = channels.max(1);
        let sr = src_rate.max(8000);
        let dr = dst_rate.max(8000);
        let enabled = sr != dr;
        let ratio = sr as f64 / dr as f64;
        let cutoff = (dr as f64 / sr as f64).min(1.0) * 0.92;
        let z = ((16.0 / cutoff).ceil() as usize).clamp(16, 48);
        let span = 2 * z;
        let taps = if enabled {
            let mut tbl = vec![0.0f32; (SINC_TABLE_SIZE + 1) * span];
            let pi = std::f64::consts::PI;
            for p in 0..=SINC_TABLE_SIZE {
                let frac = p as f64 / SINC_TABLE_SIZE as f64;
                let base = p * span;
                let mut sum = 0.0f64;
                for j in 0..span {
                    let k = j as isize - z as isize;
                    let x = k as f64 - frac;
                    let u = x / z as f64;
                    let blackman = if u.abs() >= 1.0 {
                        0.0
                    } else {
                        0.42 + 0.5 * (pi * u).cos() + 0.08 * (2.0 * pi * u).cos()
                    };
                    let xc = x * cutoff;
                    let sinc = if xc.abs() < 1e-12 {
                        1.0
                    } else {
                        let px = pi * xc;
                        px.sin() / px
                    };
                    let w = cutoff * sinc * blackman;
                    tbl[base + j] = w as f32;
                    sum += w;
                }
                if sum.abs() > 1e-9 {
                    let inv = (1.0 / sum) as f32;
                    for j in 0..span {
                        tbl[base + j] *= inv;
                    }
                }
            }
            tbl
        } else {
            Vec::new()
        };
        Self {
            channels: ch,
            ratio,
            z,
            span,
            taps,
            buf: vec![0.0f32; z * ch],
            pos: z as f64,
            enabled,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.buf.resize(self.z * self.channels, 0.0);
        self.pos = self.z as f64;
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if !self.enabled {
            out.extend_from_slice(input);
            return;
        }
        if !input.is_empty() {
            self.buf.extend_from_slice(input);
        }
        let ch = self.channels;
        let z = self.z;
        let span = self.span;
        let n_in = self.buf.len() / ch;
        let mut pos = self.pos;
        while {
            let i = pos.floor() as usize;
            i + z <= n_in
        } {
            let i = pos.floor() as usize;
            let frac = pos - i as f64;
            let fidx = frac * SINC_TABLE_SIZE as f64;
            let p0 = (fidx as usize).min(SINC_TABLE_SIZE - 1);
            let alpha = (fidx - p0 as f64) as f32;
            let row0 = &self.taps[p0 * span..(p0 + 1) * span];
            let row1 = &self.taps[(p0 + 1) * span..(p0 + 2) * span];
            let start_frame = i - z;
            for c in 0..ch {
                let mut acc = 0.0f32;
                let mut idx = start_frame * ch + c;
                for k in 0..span {
                    let w = row0[k] + (row1[k] - row0[k]) * alpha;
                    acc += self.buf[idx] * w;
                    idx += ch;
                }
                out.push(acc.clamp(-1.0, 1.0));
            }
            pos += self.ratio;
        }
        let drop_frames = (pos.floor() as usize).saturating_sub(z);
        if drop_frames > 0 {
            self.buf.drain(..drop_frames * ch);
            pos -= drop_frames as f64;
        }
        self.pos = pos;
    }

    pub fn flush(&mut self, out: &mut Vec<f32>) {
        if !self.enabled {
            return;
        }
        let pad = vec![0.0f32; self.z * self.channels];
        self.process(&pad, out);
        self.reset();
    }
}

fn fl_fr_indices(ch_count: usize, mask: u32) -> (usize, usize, Option<usize>) {
    if ch_count <= 1 {
        return (0, 0, None);
    }
    let mut left_pos = 0usize;
    let mut right_pos = 1usize;
    let mut center_pos = None;
    if mask > 0 {
        let mut bits = [0u8; 32];
        let mut n = 0usize;
        for b in 0..32u8 {
            if (mask & (1u32 << b)) != 0 {
                bits[n] = b;
                n += 1;
            }
        }
        if n >= ch_count {
            let active = &bits[..ch_count];
            left_pos = active.iter().position(|&b| b == 0).unwrap_or(0);
            right_pos = active.iter().position(|&b| b == 1).unwrap_or(1);
            if right_pos == left_pos {
                right_pos = if left_pos != 1 { 1 } else { 0 };
            }
            if let Some(cp) = active.iter().position(|&b| b == 2) {
                if cp != left_pos && cp != right_pos {
                    center_pos = Some(cp);
                }
            }
        }
    }
    (left_pos, right_pos, center_pos)
}

/// 复刻 `AudioMixing/format.py::channel_map`：按 `dwChannelMask` 精准定位 FL/FR（及中置下混），
/// 多声道输出（5.1/7.1/Dolby Atmos/Windows Sonic/LE Audio）其余声道严格填 0.0，避免发空变音。
pub fn channel_map_f32(samples: &[f32], src_ch: usize, dst_ch: usize, mask: u32, out: &mut Vec<f32>) {
    if src_ch == 0 || dst_ch == 0 {
        return;
    }
    let n_frames = samples.len() / src_ch;
    if n_frames == 0 {
        return;
    }
    if src_ch == dst_ch {
        out.extend_from_slice(&samples[..n_frames * src_ch]);
        return;
    }
    out.reserve(n_frames * dst_ch);
    if src_ch == 1 && dst_ch == 2 {
        for &v in &samples[..n_frames] {
            out.push(v);
            out.push(v);
        }
        return;
    }
    if src_ch == 2 && dst_ch == 1 {
        for i in 0..n_frames {
            out.push((samples[2 * i] + samples[2 * i + 1]) * 0.5);
        }
        return;
    }
    if dst_ch > 2 && src_ch <= 2 {
        let (l_pos, r_pos, _) = fl_fr_indices(dst_ch, mask);
        let base_out = out.len();
        out.resize(base_out + n_frames * dst_ch, 0.0);
        for i in 0..n_frames {
            let dst = base_out + i * dst_ch;
            if src_ch == 1 {
                let v = samples[i];
                out[dst + l_pos] = v;
                out[dst + r_pos] = v;
            } else {
                out[dst + l_pos] = samples[2 * i];
                out[dst + r_pos] = samples[2 * i + 1];
            }
        }
        return;
    }
    if src_ch > 2 && dst_ch == 2 {
        let (l_pos, r_pos, c_pos) = fl_fr_indices(src_ch, mask);
        for i in 0..n_frames {
            let src = i * src_ch;
            let mut l = samples[src + l_pos];
            let mut r = samples[src + r_pos];
            if let Some(cp) = c_pos {
                let cv = samples[src + cp] * std::f32::consts::FRAC_1_SQRT_2;
                l = (l + cv).clamp(-1.0, 1.0);
                r = (r + cv).clamp(-1.0, 1.0);
            }
            out.push(l);
            out.push(r);
        }
        return;
    }
    for i in 0..n_frames {
        let src = i * src_ch;
        for c in 0..dst_ch {
            out.push(samples[src + c.min(src_ch - 1)]);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RawMixFormat {
    pub rate: u32,
    pub channels: usize,
    pub bits: u16,
    pub valid_bits: u16,
    pub block_align: usize,
    pub channel_mask: u32,
    pub is_float: bool,
}

impl RawMixFormat {
    pub fn default_pcm48_stereo() -> Self {
        Self {
            rate: SAMPLE_RATE,
            channels: CHANNELS as usize,
            bits: 16,
            valid_bits: 16,
            block_align: (CHANNELS * 2) as usize,
            channel_mask: 0x3,
            is_float: false,
        }
    }

    pub fn sample_bytes(&self) -> usize {
        if self.channels > 0
            && self.block_align >= self.channels
            && self.block_align.is_multiple_of(self.channels)
        {
            let w = self.block_align / self.channels;
            if (1..=8).contains(&w) {
                return w;
            }
        }
        (self.bits / 8).max(1) as usize
    }

    pub fn frame_bytes(&self) -> usize {
        self.sample_bytes() * self.channels.max(1)
    }

    pub fn fmt_label(&self) -> &'static str {
        let w = self.sample_bytes();
        if self.is_float && w == 4 {
            "f32"
        } else if w == 2 {
            "s16"
        } else if w == 3 {
            "s24"
        } else if w == 4 {
            if self.bits == 24 || (self.valid_bits > 0 && self.valid_bits <= 24) {
                "s24_32"
            } else {
                "s32"
            }
        } else if w == 1 {
            "u8"
        } else {
            "unk"
        }
    }
}

pub fn decode_device_bytes_to_f32(raw: &[u8], frames: usize, fmt: RawMixFormat, out: &mut Vec<f32>) {
    let ch = fmt.channels.max(1);
    let width = fmt.sample_bytes();
    let total_bytes = frames * ch * width;
    if frames == 0 || raw.len() < total_bytes {
        return;
    }
    let slice = &raw[..total_bytes];
    out.reserve(frames * ch);
    if fmt.is_float && width == 4 {
        for c in slice.chunks_exact(4) {
            let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            out.push(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
        }
    } else if !fmt.is_float && width == 2 {
        for c in slice.chunks_exact(2) {
            out.push(i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0);
        }
    } else if !fmt.is_float && width == 4 {
        // 同时兼容 s32 与左对齐 24-in-32（有效位位于高 24 位）
        for c in slice.chunks_exact(4) {
            out.push(i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2147483648.0);
        }
    } else if !fmt.is_float && width == 3 {
        for c in slice.chunks_exact(3) {
            let v = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i8 as i32) << 16);
            out.push(v as f32 / 8388608.0);
        }
    } else if width == 1 {
        for &b in slice {
            out.push((b as f32 - 128.0) / 128.0);
        }
    } else {
        out.resize(out.len() + frames * ch, 0.0);
    }
}

pub fn encode_f32_to_device_bytes(samples: &[f32], fmt: RawMixFormat, dither: &mut TpdfDither, out: &mut Vec<u8>) {
    let width = fmt.sample_bytes();
    out.clear();
    out.reserve(samples.len() * width);
    if fmt.is_float && width == 4 {
        for &s in samples {
            let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            out.extend_from_slice(&v.to_le_bytes());
        }
    } else if !fmt.is_float && width == 2 {
        for &s in samples {
            out.extend_from_slice(&dither.quantize_i16(s).to_le_bytes());
        }
    } else if !fmt.is_float && width == 4 {
        let is_24_in_32 = fmt.bits == 24 || (fmt.valid_bits > 0 && fmt.valid_bits <= 24);
        if is_24_in_32 {
            // WAVEFORMATEXTENSIBLE 24-in-32 必须左对齐到高 24 位（否则音量低 48dB）
            for &s in samples {
                let c = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                let v = (c * 8388607.0).round().clamp(-8388608.0, 8388607.0) as i32;
                out.extend_from_slice(&(v << 8).to_le_bytes());
            }
        } else {
            for &s in samples {
                let c = if s.is_finite() { s.clamp(-1.0, 1.0) as f64 } else { 0.0 };
                let v = (c * 2147483647.0).round().clamp(-2147483648.0, 2147483647.0) as i32;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    } else if !fmt.is_float && width == 3 {
        for &s in samples {
            let c = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            let v = (c * 8388607.0).round().clamp(-8388608.0, 8388607.0) as i32;
            out.push((v & 0xFF) as u8);
            out.push(((v >> 8) & 0xFF) as u8);
            out.push(((v >> 16) & 0xFF) as u8);
        }
    } else if width == 1 {
        for &s in samples {
            let c = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
            let v = ((c * 127.0).round() as i32 + 128).clamp(0, 255) as u8;
            out.push(v);
        }
    }
}

pub fn compute_peak_f32(samples: &[f32]) -> f32 {
    let mut m = 0.0f32;
    for &s in samples {
        let a = s.abs();
        if a.is_finite() && a > m {
            m = a;
        }
    }
    m.clamp(0.0, 1.0)
}

pub fn pcm_i16_to_f32(src: &[i16], dst: &mut Vec<f32>) {
    dst.clear();
    dst.reserve(src.len());
    for &s in src {
        dst.push(s as f32 / 32768.0);
    }
}

pub fn encode_pcm_f32_le_bytes(samples: &[f32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 4);
    for &s in samples {
        let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        out.extend_from_slice(&v.to_le_bytes());
    }
}

pub fn decode_pcm_f32_le_bytes(data: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
    if data.len() < PCM_F32_FRAME_BYTES || !data.len().is_multiple_of(4) {
        return Err("PCM_F32 帧长度无效".to_owned());
    }
    out.clear();
    out.reserve(FRAME_I16_COUNT);
    for chunk in data[..PCM_F32_FRAME_BYTES].chunks_exact(4) {
        let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        out.push(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
    }
    Ok(())
}

pub fn decode_payload_to_f32(codec: u8, payload: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
    match codec {
        CODEC_PCM_F32 => decode_pcm_f32_le_bytes(payload, out),
        CODEC_PCM => {
            if payload.len() < PCM_FRAME_BYTES || !payload.len().is_multiple_of(2) {
                return Err("PCM 帧长度无效".to_owned());
            }
            out.clear();
            out.reserve(FRAME_I16_COUNT);
            for c in payload[..PCM_FRAME_BYTES].chunks_exact(2) {
                out.push(i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0);
            }
            Ok(())
        }
        _ => {
            let mut tmp = Vec::with_capacity(FRAME_I16_COUNT);
            decode_adpcm_stereo_frame(payload, &mut tmp)?;
            pcm_i16_to_f32(&tmp, out);
            Ok(())
        }
    }
}

/// 复刻 `AudioMixing/AudioRecv.java`：多路浮点混音 + 快压慢放 AGC + tanh 软限幅，避免多设备叠音削顶破音。
pub fn mix_i16_streams_soft(streams: &[&[i16; FRAME_I16_COUNT]], out: &mut [i16; FRAME_I16_COUNT], mix_agc: &mut f32) {
    if streams.is_empty() {
        out.fill(0);
        return;
    }
    let mut acc = [0.0f32; FRAME_I16_COUNT];
    for s in streams {
        for (dst, &v) in acc.iter_mut().zip(s.iter()) {
            *dst += v as f32 / 32768.0;
        }
    }
    let mut max_abs = 0.0f32;
    for &x in &acc {
        let a = x.abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    let target = if max_abs > 0.98 { 0.98 / max_abs } else { 1.0 };
    if target < *mix_agc {
        *mix_agc = target.max(*mix_agc * 0.5);
    } else if *mix_agc < target {
        *mix_agc = target.min(*mix_agc + 0.03);
    }
    let g = *mix_agc;
    for (dst, &raw) in out.iter_mut().zip(acc.iter()) {
        let mut x = raw * g;
        if x > 0.95 {
            x = 0.95 + 0.05 * ((x - 0.95) / 0.05).tanh();
        } else if x < -0.95 {
            x = -(0.95 + 0.05 * ((-x - 0.95) / 0.05).tanh());
        }
        *dst = (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AudioOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn default_gain_x100() -> u16 {
    100
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MultiOutDeviceCfg {
    pub device_id: String,
    pub name: String,
    /// 增益百分比（0..=150，100 = 1.0x）。使用整数便于 `LanShareConfig` 派生 `Eq`。
    #[serde(default = "default_gain_x100")]
    pub gain_pct: u16,
    /// 该路额外延迟补偿（0..=200ms），用于有线/蓝牙/无线多设备相位对齐。
    #[serde(default)]
    pub delay_ms: u16,
}

/// 复刻 `AudioMixing/multiout.py`：一份采集 → N 个独立输出线程（逐路 diff、改音量不重开、独立延迟线）。
struct MultiOutWorker {
    device_id: String,
    delay_ms: u16,
    gain_pct: Arc<AtomicU16>,
    channel_role: Arc<AtomicU8>,
    eq_preset: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    tx: Mutex<VecDeque<[f32; FRAME_I16_COUNT]>>,
    cv: Condvar,
}

impl MultiOutWorker {
    fn spawn(
        device_id: String,
        gain_pct: u16,
        delay_ms: u16,
        channel_role: Arc<AtomicU8>,
        eq_preset: Arc<AtomicU8>,
    ) -> Arc<Self> {
        let w = Arc::new(Self {
            device_id: device_id.clone(),
            delay_ms: delay_ms.min(500),
            gain_pct: Arc::new(AtomicU16::new(gain_pct.min(150))),
            channel_role,
            eq_preset,
            stop: Arc::new(AtomicBool::new(false)),
            tx: Mutex::new(VecDeque::with_capacity(8)),
            cv: Condvar::new(),
        });
        if !cfg!(test) {
            let wc = Arc::clone(&w);
            let _ = std::thread::Builder::new()
                .name(format!("auralsle-mo-{}", &device_id.chars().take(6).collect::<String>()))
                .spawn(move || wc.run_loop());
        }
        w
    }

    fn push_f32(&self, pcm: &[f32]) {
        if self.stop.load(Ordering::Acquire) {
            return;
        }
        let mut frame = [0.0f32; FRAME_I16_COUNT];
        let n = pcm.len().min(FRAME_I16_COUNT);
        frame[..n].copy_from_slice(&pcm[..n]);
        if let Ok(mut q) = self.tx.lock() {
            while q.len() >= 8 {
                q.pop_front();
            }
            q.push_back(frame);
            self.cv.notify_one();
        }
    }

    fn run_loop(&self) {
        win_rtprio::boost_audio_thread();
        let mut player = win_audio::WasapiPlayer::open_for_device(Some(&self.device_id)).ok();
        let delay_slots = (self.delay_ms as usize) / 10;
        let mut delay_line: VecDeque<[f32; FRAME_I16_COUNT]> = VecDeque::with_capacity(delay_slots + 2);
        let mut scaled = [0.0f32; FRAME_I16_COUNT];
        let mut sound_fx = SoundProcessorF32::default();
        let mut out_stage = OutputStageF32::default();
        while !self.stop.load(Ordering::Acquire) {
            let frame_opt = {
                if let Ok(mut q) = self.tx.lock() {
                    if q.is_empty() && !self.stop.load(Ordering::Acquire) {
                        let (q2, _) = self.cv.wait_timeout(q, Duration::from_millis(60)).unwrap_or_else(|e| e.into_inner());
                        q = q2;
                    }
                    q.pop_front()
                } else {
                    None
                }
            };
            let Some(frame) = frame_opt else { continue };
            let out_frame = if delay_slots > 0 {
                delay_line.push_back(frame);
                if delay_line.len() <= delay_slots {
                    [0.0f32; FRAME_I16_COUNT]
                } else {
                    delay_line.pop_front().unwrap_or(frame)
                }
            } else {
                frame
            };
            let g = self.gain_pct.load(Ordering::Relaxed) as f32 / 100.0;
            if (g - 1.0).abs() > 0.01 {
                for (dst, &src) in scaled.iter_mut().zip(out_frame.iter()) {
                    *dst = (src * g).clamp(-1.0, 1.0);
                }
            } else {
                scaled = out_frame;
            }
            sound_fx.process_stereo_frame(
                &mut scaled,
                self.channel_role.load(Ordering::Acquire),
                self.eq_preset.load(Ordering::Acquire),
            );
            out_stage.process_stereo_frame(&mut scaled);
            if let Some(pl) = player.as_mut() {
                pl.sync_output_device(Some(&self.device_id));
                if let Err(code) = pl.write_f32(&scaled) {
                    if win_audio::WasapiPlayer::is_device_invalidated(code) {
                        let _ = pl.reopen_for(Some(&self.device_id));
                    }
                }
            } else {
                player = win_audio::WasapiPlayer::open_for_device(Some(&self.device_id)).ok();
            }
        }
    }
}

pub struct MultiOutEngine {
    enabled: AtomicBool,
    channel_role: Arc<AtomicU8>,
    eq_preset: Arc<AtomicU8>,
    workers: Mutex<HashMap<String, Arc<MultiOutWorker>>>,
}

impl Default for MultiOutEngine {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            channel_role: Arc::new(AtomicU8::new(ROLE_STEREO)),
            eq_preset: Arc::new(AtomicU8::new(EQ_FLAT)),
            workers: Mutex::new(HashMap::new()),
        }
    }
}

impl MultiOutEngine {
    pub fn set_sound_fx(&self, role: u8, eq_preset: u8) {
        self.channel_role.store(role.min(ROLE_MAX), Ordering::Release);
        self.eq_preset.store(eq_preset.min(EQ_NIGHT), Ordering::Release);
    }
    pub fn is_active(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
            && self.workers.lock().ok().is_some_and(|m| !m.is_empty())
    }

    pub fn worker_count(&self) -> usize {
        if !self.enabled.load(Ordering::Acquire) {
            return 0;
        }
        self.workers.lock().ok().map(|m| m.len()).unwrap_or(0)
    }

    /// 逐路 diff 配置：仅增删设备或修改延迟时重开对应路；单纯调音量原子更新零断音。
    pub fn configure(&self, enabled: bool, devices: &[MultiOutDeviceCfg]) {
        self.enabled.store(enabled, Ordering::Release);
        let Ok(mut map) = self.workers.lock() else { return };
        if !enabled {
            for (_, w) in map.drain() {
                w.stop.store(true, Ordering::Release);
                w.cv.notify_all();
            }
            return;
        }
        let mut keep: HashMap<String, &MultiOutDeviceCfg> = HashMap::new();
        for d in devices {
            let id = d.device_id.trim();
            if !id.is_empty() {
                keep.insert(id.to_owned(), d);
            }
        }
        map.retain(|id, w| {
            if let Some(cfg) = keep.get(id) {
                if w.delay_ms == cfg.delay_ms.min(500) {
                    w.gain_pct.store(cfg.gain_pct.min(150), Ordering::Relaxed);
                    return true;
                }
            }
            w.stop.store(true, Ordering::Release);
            w.cv.notify_all();
            false
        });
        for (id, cfg) in keep {
            if !map.contains_key(&id) {
                map.insert(
                    id.clone(),
                    MultiOutWorker::spawn(
                        id,
                        cfg.gain_pct,
                        cfg.delay_ms,
                        Arc::clone(&self.channel_role),
                        Arc::clone(&self.eq_preset),
                    ),
                );
            }
        }
    }

    /// 将 PCM 扇出至全部已启用输出；若 `skip_device_id` 有值（如 PC 回环采集源），跳过以避免声学回声。
    pub fn feed_f32(&self, pcm: &[f32], skip_device_id: Option<&str>) {
        if !self.enabled.load(Ordering::Acquire) || pcm.is_empty() {
            return;
        }
        let snap: Vec<Arc<MultiOutWorker>> = self
            .workers
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .filter(|w| skip_device_id.is_none_or(|sk| !sk.eq_ignore_ascii_case(&w.device_id)))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for w in snap {
            w.push_f32(pcm);
        }
    }

    pub fn feed(&self, pcm: &[i16], skip_device_id: Option<&str>) {
        if !self.enabled.load(Ordering::Acquire) || pcm.is_empty() {
            return;
        }
        let mut f = Vec::with_capacity(pcm.len());
        pcm_i16_to_f32(pcm, &mut f);
        self.feed_f32(&f, skip_device_id);
    }
}

const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// 音频同步单调微秒时钟。
pub fn audio_clock_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    start.elapsed().as_micros() as u64
}

fn encode_query_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(char::from(b"0123456789ABCDEF"[(b >> 4) as usize]));
            out.push(char::from(b"0123456789ABCDEF"[(b & 0x0F) as usize]));
        }
    }
    out
}

pub fn origin_id_of(id: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in id.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    if h == 0 { 1 } else { h }
}

pub fn compute_peak(pcm: &[i16]) -> f32 {
    let mut max_abs = 0i32;
    for &s in pcm {
        let a = (s as i32).abs();
        if a > max_abs {
            max_abs = a;
        }
    }
    (max_abs as f32 / 32768.0).clamp(0.0, 1.0)
}

#[inline]
fn ima_encode_sample(sample: i16, pred: &mut i32, idx: &mut i32) -> u8 {
    let step = IMA_STEP_TABLE[*idx as usize];
    let mut diff = sample as i32 - *pred;
    let mut nibble = 0u8;
    if diff < 0 {
        nibble = 8;
        diff = -diff;
    }
    let mut vpdiff = step >> 3;
    if diff >= step {
        nibble |= 4;
        diff -= step;
        vpdiff += step;
    }
    if diff >= (step >> 1) {
        nibble |= 2;
        diff -= step >> 1;
        vpdiff += step >> 1;
    }
    if diff >= (step >> 2) {
        nibble |= 1;
        vpdiff += step >> 2;
    }
    if (nibble & 8) != 0 {
        *pred -= vpdiff;
    } else {
        *pred += vpdiff;
    }
    *pred = (*pred).clamp(-32768, 32767);
    *idx = (*idx + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);
    nibble
}

#[inline]
fn ima_decode_nibble(nibble: u8, pred: &mut i32, idx: &mut i32) -> i16 {
    let step = IMA_STEP_TABLE[*idx as usize];
    let mut vpdiff = step >> 3;
    if (nibble & 4) != 0 {
        vpdiff += step;
    }
    if (nibble & 2) != 0 {
        vpdiff += step >> 1;
    }
    if (nibble & 1) != 0 {
        vpdiff += step >> 2;
    }
    if (nibble & 8) != 0 {
        *pred -= vpdiff;
    } else {
        *pred += vpdiff;
    }
    *pred = (*pred).clamp(-32768, 32767);
    *idx = (*idx + IMA_INDEX_TABLE[(nibble & 0x0F) as usize]).clamp(0, 88);
    *pred as i16
}

fn estimate_initial_ima_idx(pcm: &[i16], ch: usize) -> i32 {
    let mut max_delta = 0i32;
    let check_n = FRAME_SAMPLES.min(16);
    for i in 1..check_n {
        let cur = pcm[i * 2 + ch] as i32;
        let prev = pcm[(i - 1) * 2 + ch] as i32;
        let d = (cur - prev).abs();
        if d > max_delta {
            max_delta = d;
        }
    }
    let target = max_delta / 3;
    let mut best = 0i32;
    for (idx, &step) in IMA_STEP_TABLE.iter().enumerate() {
        best = idx as i32;
        if step >= target {
            break;
        }
    }
    best.clamp(0, 88)
}

/// 编码 1 帧 10ms 立体声 PCM16（480 帧 = 960 i16）为自包含 487 字节 IMA-ADPCM 块。
/// 根据首段斜率估算初始 step index，消除每 10ms 从 step=7 重置导致的 100Hz 压摆过载嗡嗡声。
pub fn encode_adpcm_stereo_frame(pcm: &[i16], out: &mut Vec<u8>) {
    out.clear();
    if pcm.len() < FRAME_I16_COUNT {
        let mut padded = [0i16; FRAME_I16_COUNT];
        padded[..pcm.len()].copy_from_slice(pcm);
        encode_adpcm_stereo_frame(&padded, out);
        return;
    }
    out.reserve(ADPCM_FRAME_BYTES);
    let mut pred_l = pcm[0] as i32;
    let mut pred_r = pcm[1] as i32;
    let mut idx_l = estimate_initial_ima_idx(pcm, 0);
    let mut idx_r = estimate_initial_ima_idx(pcm, 1);

    out.extend_from_slice(&(pred_l as i16).to_le_bytes());
    out.push(idx_l as u8);
    out.push(0);
    out.extend_from_slice(&(pred_r as i16).to_le_bytes());
    out.push(idx_r as u8);
    out.push(0);

    for i in 1..FRAME_SAMPLES {
        let nl = ima_encode_sample(pcm[i * 2], &mut pred_l, &mut idx_l);
        let nr = ima_encode_sample(pcm[i * 2 + 1], &mut pred_r, &mut idx_r);
        out.push((nl & 0x0F) | ((nr & 0x0F) << 4));
    }
}

/// 解码 487 字节自包含 IMA-ADPCM 立体声块为 960 个 `i16` 样本。
pub fn decode_adpcm_stereo_frame(data: &[u8], out: &mut Vec<i16>) -> Result<(), String> {
    if data.len() < ADPCM_FRAME_BYTES {
        return Err("ADPCM 帧长度不足".to_owned());
    }
    let mut pred_l = i16::from_le_bytes([data[0], data[1]]) as i32;
    let mut idx_l = (data[2] as i32).clamp(0, 88);
    let mut pred_r = i16::from_le_bytes([data[4], data[5]]) as i32;
    let mut idx_r = (data[6] as i32).clamp(0, 88);

    out.clear();
    out.reserve(FRAME_I16_COUNT);
    out.push(pred_l as i16);
    out.push(pred_r as i16);
    for i in 0..(FRAME_SAMPLES - 1) {
        let b = data[8 + i];
        let l = ima_decode_nibble(b & 0x0F, &mut pred_l, &mut idx_l);
        let r = ima_decode_nibble((b >> 4) & 0x0F, &mut pred_r, &mut idx_r);
        out.push(l);
        out.push(r);
    }
    Ok(())
}

pub fn encode_pcm_le_bytes(pcm: &[i16], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(pcm.len() * 2);
    for &s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
}

pub fn decode_pcm_le_bytes(data: &[u8], out: &mut Vec<i16>) -> Result<(), String> {
    if data.len() < PCM_FRAME_BYTES || !data.len().is_multiple_of(2) {
        return Err("PCM 帧长度无效".to_owned());
    }
    out.clear();
    out.reserve(FRAME_I16_COUNT);
    for chunk in data[..PCM_FRAME_BYTES].chunks_exact(2) {
        out.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Ok(())
}

/// 28 字节小端 UDP 音频包头（确定性 AES-GCM nonce：`[seq:4B LE][session_id:8B LE]`，AAD=整 28 字节包头）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UdpAudioHeader {
    pub ptype: u8,
    pub flags: u8,
    pub codec: u8,
    pub target_ms: u16,
    pub seq: u32,
    pub session_id: u64,
    pub origin_id: u32,
    pub payload_len: u16,
}

#[inline]
pub fn udp_nonce(seq: u32, session_id: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0..4].copy_from_slice(&seq.to_le_bytes());
    n[4..12].copy_from_slice(&session_id.to_le_bytes());
    n
}

pub fn pack_udp_packet(
    mut hdr: UdpAudioHeader,
    payload: &[u8],
    enc_key: Option<&[u8; 32]>,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    out.clear();
    if let Some(key) = enc_key.filter(|_| !payload.is_empty()) {
        hdr.flags |= FLAG_ENCRYPTED;
        let expected_len = payload.len() + 16;
        hdr.payload_len = expected_len as u16;
        write_udp_header(&hdr, out);
        let nonce = udp_nonce(
            if hdr.ptype == PTYPE_FEC { hdr.seq ^ 0x8000_0000 } else { hdr.seq },
            hdr.session_id,
        );
        let ct = super::protocol::encrypt_aes_gcm(key, &nonce, &out[..UDP_HEADER_BYTES], payload)?;
        out.extend_from_slice(&ct);
    } else {
        hdr.flags &= !FLAG_ENCRYPTED;
        hdr.payload_len = payload.len() as u16;
        write_udp_header(&hdr, out);
        out.extend_from_slice(payload);
    }
    Ok(())
}

fn write_udp_header(hdr: &UdpAudioHeader, out: &mut Vec<u8>) {
    out.reserve(UDP_HEADER_BYTES + hdr.payload_len as usize);
    out.extend_from_slice(&UDP_MAGIC.to_le_bytes());
    out.push(UDP_VER);
    out.push(hdr.ptype);
    out.push(hdr.flags);
    out.push(hdr.codec);
    out.extend_from_slice(&hdr.target_ms.to_le_bytes());
    out.extend_from_slice(&hdr.seq.to_le_bytes());
    out.extend_from_slice(&hdr.session_id.to_le_bytes());
    out.extend_from_slice(&hdr.origin_id.to_le_bytes());
    out.extend_from_slice(&hdr.payload_len.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
}

pub fn unpack_udp_header(raw: &[u8]) -> Option<(UdpAudioHeader, &[u8])> {
    if raw.len() < UDP_HEADER_BYTES {
        return None;
    }
    let magic = u16::from_le_bytes([raw[0], raw[1]]);
    if magic != UDP_MAGIC || raw[2] != UDP_VER {
        return None;
    }
    let payload_len = u16::from_le_bytes([raw[24], raw[25]]) as usize;
    if raw.len() < UDP_HEADER_BYTES + payload_len {
        return None;
    }
    let hdr = UdpAudioHeader {
        ptype: raw[3],
        flags: raw[4],
        codec: raw[5],
        target_ms: u16::from_le_bytes([raw[6], raw[7]]),
        seq: u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
        session_id: u64::from_le_bytes([
            raw[12], raw[13], raw[14], raw[15], raw[16], raw[17], raw[18], raw[19],
        ]),
        origin_id: u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]),
        payload_len: payload_len as u16,
    };
    Some((hdr, &raw[UDP_HEADER_BYTES..UDP_HEADER_BYTES + payload_len]))
}

pub fn decrypt_udp_payload(
    raw_packet: &[u8],
    hdr: &UdpAudioHeader,
    payload: &[u8],
    key: &[u8; 32],
) -> Result<Vec<u8>, String> {
    if (hdr.flags & FLAG_ENCRYPTED) == 0 {
        return Ok(payload.to_vec());
    }
    let nonce = udp_nonce(
        if hdr.ptype == PTYPE_FEC { hdr.seq ^ 0x8000_0000 } else { hdr.seq },
        hdr.session_id,
    );
    super::protocol::decrypt_aes_gcm(key, &nonce, &raw_packet[..UDP_HEADER_BYTES], payload)
}

/// TCP 回退 16 字节大端帧头。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioFrameHeader {
    pub seq: u32,
    pub capture_us: u64,
    pub codec: u8,
    pub flags: u8,
    pub sync_delay_ms: u16,
}

pub fn pack_audio_frame(hdr: AudioFrameHeader, payload: &[u8], out: &mut Vec<u8>) {
    out.clear();
    let effective_payload = if (hdr.flags & FLAG_SILENT) != 0 {
        &[][..]
    } else {
        payload
    };
    out.reserve(HEADER_BYTES + effective_payload.len());
    out.extend_from_slice(&hdr.seq.to_be_bytes());
    out.extend_from_slice(&hdr.capture_us.to_be_bytes());
    out.push(hdr.codec);
    out.push(hdr.flags);
    out.extend_from_slice(&hdr.sync_delay_ms.to_be_bytes());
    out.extend_from_slice(effective_payload);
}

pub fn unpack_audio_frame(bytes: &[u8]) -> Result<(AudioFrameHeader, &[u8]), String> {
    if bytes.len() < HEADER_BYTES {
        return Err("音频帧头不足 16 字节".to_owned());
    }
    let seq = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let capture_us = u64::from_be_bytes([
        bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
    ]);
    let codec = bytes[12];
    let flags = bytes[13];
    let sync_delay_ms = u16::from_be_bytes([bytes[14], bytes[15]]);
    Ok((
        AudioFrameHeader {
            seq,
            capture_us,
            codec,
            flags,
            sync_delay_ms,
        },
        &bytes[HEADER_BYTES..],
    ))
}

/// 32 槽（320ms @ 10ms/槽）浮点自适应抖动缓冲环（直接复刻 AudioMixing 的无锁快路径思路）。
///
/// - 开播预缓冲：攒满 3~6 槽（30~60ms）再开播，首帧余弦平滑淡入
/// - 自适应目标：出现真实缺口时 `+20ms`（上限 220ms），连续 5 秒干净 `-5ms/s` 回落至基准（不低于基准）
/// - 漂移吸收：缓冲深度超过 `effective_target_ms + 45ms` 时平稳裁切并执行 2ms（96 帧）升余弦交叉淡化
/// - 短缺口掩蔽：缺 1 帧时末样本温和衰减，杜绝爆音/硬切零
pub struct AudioJitterRing {
    slots: Vec<[f32; FRAME_I16_COUNT]>,
    present: [bool; RING_SLOTS],
    slot_seq: [u32; RING_SLOTS],
    read_seq: u32,
    highest_seq: u32,
    has_seq: bool,
    primed: bool,
    first_pkt_at: Option<Instant>,
    last_pkt_at: Option<Instant>,
    base_target_ms: u16,
    auto_grow_ms: u16,
    last_adapt_at: Instant,
    gap_ticks_this_sec: u32,
    clean_secs: u32,
    pad_ticks: u32,
    last_arrival_us: u64,
    last_seq_ts: u32,
    jitter_us: f32,
    last_l: f32,
    last_r: f32,
    crossfade_from: Option<(f32, f32)>,
    pub received: u64,
    pub lost: u64,
    pub late: u64,
    pub trimmed: u64,
}

impl AudioJitterRing {
    pub fn new(base_target_ms: u16) -> Self {
        let base = base_target_ms.clamp(MIN_SYNC_DELAY_MS, MAX_SYNC_DELAY_MS);
        Self {
            slots: vec![[0.0f32; FRAME_I16_COUNT]; RING_SLOTS],
            present: [false; RING_SLOTS],
            slot_seq: [0u32; RING_SLOTS],
            read_seq: 0,
            highest_seq: 0,
            has_seq: false,
            primed: false,
            first_pkt_at: None,
            last_pkt_at: None,
            base_target_ms: base,
            auto_grow_ms: 0,
            last_adapt_at: Instant::now(),
            gap_ticks_this_sec: 0,
            clean_secs: 0,
            pad_ticks: 0,
            last_arrival_us: 0,
            last_seq_ts: 0,
            jitter_us: 0.0,
            last_l: 0.0,
            last_r: 0.0,
            crossfade_from: None,
            received: 0,
            lost: 0,
            late: 0,
            trimmed: 0,
        }
    }

    pub fn set_base_target_ms(&mut self, ms: u16) {
        self.base_target_ms = ms.clamp(MIN_SYNC_DELAY_MS, MAX_SYNC_DELAY_MS);
        let eff = self.effective_target_ms();
        if eff > MAX_SYNC_DELAY_MS {
            self.auto_grow_ms = MAX_SYNC_DELAY_MS.saturating_sub(self.base_target_ms);
        }
    }

    pub fn safe_floor_ms(&self) -> u16 {
        if self.jitter_us > 0.0 {
            (self.jitter_ms() * 3.0).ceil().clamp(20.0, 60.0) as u16
        } else {
            0
        }
    }

    pub fn effective_target_ms(&self) -> u16 {
        let floor = self.safe_floor_ms();
        self.base_target_ms
            .saturating_add(self.auto_grow_ms)
            .max(floor)
            .clamp(MIN_SYNC_DELAY_MS, MAX_SYNC_DELAY_MS)
    }

    pub fn jitter_ms(&self) -> f32 {
        self.jitter_us / 1000.0
    }

    pub fn buffered_slots(&self) -> usize {
        if !self.has_seq {
            return 0;
        }
        let diff = self.highest_seq.wrapping_sub(self.read_seq) as i32;
        if diff < 0 {
            0
        } else {
            (diff as usize + 1).min(RING_SLOTS)
        }
    }

    pub fn buffered_ms(&self) -> u16 {
        (self.buffered_slots() * 10) as u16
    }

    pub fn reset(&mut self) {
        self.present = [false; RING_SLOTS];
        self.has_seq = false;
        self.primed = false;
        self.first_pkt_at = None;
        self.last_pkt_at = None;
        self.auto_grow_ms = 0;
        self.gap_ticks_this_sec = 0;
        self.clean_secs = 0;
        self.pad_ticks = 0;
        self.crossfade_from = None;
        self.last_l = 0.0;
        self.last_r = 0.0;
    }

    pub fn push(&mut self, seq: u32, pcm: &[i16]) {
        let mut f = [0.0f32; FRAME_I16_COUNT];
        let copy_n = pcm.len().min(FRAME_I16_COUNT);
        for (dst, &s) in f[..copy_n].iter_mut().zip(pcm[..copy_n].iter()) {
            *dst = s as f32 / 32768.0;
        }
        self.push_f32(seq, &f);
    }

    pub fn push_f32(&mut self, seq: u32, pcm: &[f32]) {
        let now = Instant::now();
        let now_us = audio_clock_us();
        self.received += 1;

        if self.last_arrival_us > 0 {
            let expected_us = (seq.wrapping_sub(self.last_seq_ts) as i64) * 10_000;
            let actual_us = now_us.saturating_sub(self.last_arrival_us) as i64;
            if expected_us > 0 && expected_us < 200_000 {
                let d = (actual_us - expected_us).abs() as f32;
                self.jitter_us += (d - self.jitter_us) / 16.0;
            }
        }
        self.last_arrival_us = now_us;
        self.last_seq_ts = seq;
        self.last_pkt_at = Some(now);

        if !self.has_seq {
            self.has_seq = true;
            self.read_seq = seq;
            self.highest_seq = seq;
            self.first_pkt_at = Some(now);
            self.primed = false;
        } else {
            let delta_read = seq.wrapping_sub(self.read_seq) as i32;
            if delta_read < 0 {
                if delta_read < -16 {
                    // 发送端重启或 seq 跳变：重新同步
                    self.present = [false; RING_SLOTS];
                    self.read_seq = seq;
                    self.highest_seq = seq;
                    self.first_pkt_at = Some(now);
                    self.primed = false;
                } else {
                    self.late += 1;
                    return;
                }
            } else if delta_read >= RING_SLOTS as i32 {
                // 严重积压：前进 read_seq，保证缓冲不溢出
                let skip = (delta_read - (RING_SLOTS as i32 / 2)).max(1) as u32;
                for k in 0..skip.min(RING_SLOTS as u32) {
                    let s = self.read_seq.wrapping_add(k);
                    self.present[(s as usize) & RING_MASK] = false;
                }
                self.read_seq = self.read_seq.wrapping_add(skip);
                self.trimmed += u64::from(skip);
                self.crossfade_from = Some((self.last_l, self.last_r));
            }
            if (seq.wrapping_sub(self.highest_seq) as i32) > 0 {
                self.highest_seq = seq;
            }
        }

        let idx = (seq as usize) & RING_MASK;
        let slot = &mut self.slots[idx];
        let copy_n = pcm.len().min(FRAME_I16_COUNT);
        slot[..copy_n].copy_from_slice(&pcm[..copy_n]);
        if copy_n < FRAME_I16_COUNT {
            slot[copy_n..].fill(0.0);
        }
        self.slot_seq[idx] = seq;
        self.present[idx] = true;
    }

    pub fn pop(&mut self, out: &mut [i16; FRAME_I16_COUNT]) -> bool {
        self.pop_with_headroom(out, false)
    }

    pub fn pop_with_headroom(
        &mut self,
        out: &mut [i16; FRAME_I16_COUNT],
        hardware_has_headroom: bool,
    ) -> bool {
        let mut f = [0.0f32; FRAME_I16_COUNT];
        if !self.pop_f32_with_headroom(&mut f, hardware_has_headroom) {
            return false;
        }
        for (dst, &s) in out.iter_mut().zip(f.iter()) {
            *dst = (s.clamp(-1.0, 1.0) * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        }
        true
    }

    pub fn pop_f32_with_headroom(
        &mut self,
        out: &mut [f32; FRAME_I16_COUNT],
        hardware_has_headroom: bool,
    ) -> bool {
        let now = Instant::now();
        self.maybe_adapt(now);

        if !self.has_seq {
            return false;
        }
        // AudioMixing v2.49 padTicks：自适应扩深时真正垫平滑淡出静音块，让 FIFO 实际攒深。
        if self.pad_ticks > 0 {
            self.pad_ticks -= 1;
            out.fill(0.0);
            if self.last_l.abs() > 1e-5 || self.last_r.abs() > 1e-5 {
                let pl = self.last_l;
                let pr = self.last_r;
                for i in 0..CROSSFADE_FRAMES {
                    let k = 1.0 - (i as f32 + 1.0) / (CROSSFADE_FRAMES as f32 + 1.0);
                    out[i * 2] = pl * k;
                    out[i * 2 + 1] = pr * k;
                }
                self.last_l = 0.0;
                self.last_r = 0.0;
            }
            self.crossfade_from = Some((0.0, 0.0));
            return true;
        }
        if let Some(last) = self.last_pkt_at {
            if last.elapsed() > Duration::from_millis(260) && self.buffered_slots() == 0 {
                self.primed = false;
                return false;
            }
        }

        if !self.primed {
            let slots = self.buffered_slots();
            // 至少攒满 3~6 帧（30~60ms）再开播，避免 Wi-Fi 首包抖动导致起初几秒频繁欠载卡顿
            let need_slots = ((self.effective_target_ms() as usize) / 10).clamp(3, 6);
            let waited_ms = self.first_pkt_at.map_or(0, |t| t.elapsed().as_millis());
            if slots >= need_slots
                || (slots >= 2 && waited_ms >= 90)
                || (slots >= 1 && waited_ms >= 150)
            {
                self.primed = true;
                self.crossfade_from = Some((0.0, 0.0));
            } else {
                return false;
            }
        }

        // 漂移/积压裁切：保留 target + 45ms 余量；严重积压一次跳齐，轻微积压每次仅裁 1 槽配合 2ms 升余弦交叉淡化
        let max_slots = (((self.effective_target_ms() as usize) + 45) / 10).max(4);
        let mut trimmed_now = false;
        let buffered = self.buffered_slots();
        if buffered > max_slots {
            let limit = if buffered > max_slots + 10 {
                buffered - max_slots
            } else {
                1
            };
            for _ in 0..limit {
                let ridx = (self.read_seq as usize) & RING_MASK;
                self.present[ridx] = false;
                self.read_seq = self.read_seq.wrapping_add(1);
                self.trimmed += 1;
                trimmed_now = true;
            }
        }
        if trimmed_now {
            self.crossfade_from = Some((self.last_l, self.last_r));
        }

        let ridx = (self.read_seq as usize) & RING_MASK;
        if self.present[ridx] && self.slot_seq[ridx] == self.read_seq {
            out.copy_from_slice(&self.slots[ridx]);
            self.present[ridx] = false;
            self.read_seq = self.read_seq.wrapping_add(1);
            if let Some((pl, pr)) = self.crossfade_from.take() {
                for i in 0..CROSSFADE_FRAMES {
                    let t = 0.5
                        - 0.5
                            * (std::f32::consts::PI * (i as f32 + 1.0)
                                / (CROSSFADE_FRAMES as f32 + 1.0))
                                .cos();
                    out[i * 2] = pl + (out[i * 2] - pl) * t;
                    out[i * 2 + 1] = pr + (out[i * 2 + 1] - pr) * t;
                }
            }
            self.last_l = out[FRAME_I16_COUNT - 2];
            self.last_r = out[FRAME_I16_COUNT - 1];
            return true;
        }

        // 区分「消费端稍微跑在发送端时钟前」与「真实丢包」：
        // 若硬件缓冲仍有余量且下一帧仍在路上，绝不虚构丢包或超前推进 read_seq。
        let ahead_of_sender = (self.highest_seq.wrapping_sub(self.read_seq) as i32) < 0;
        let since_last_ms = self.last_pkt_at.map_or(u128::MAX, |t| t.elapsed().as_millis());
        if ahead_of_sender
            && ((hardware_has_headroom && since_last_ms <= 120) || since_last_ms <= 35)
        {
            return false;
        }
        if since_last_ms <= 200 {
            self.lost += 1;
            self.gap_ticks_this_sec += 1;
            let mut l = self.last_l;
            let mut r = self.last_r;
            for i in 0..FRAME_SAMPLES {
                l *= 0.985;
                r *= 0.985;
                out[i * 2] = l;
                out[i * 2 + 1] = r;
            }
            self.last_l = l;
            self.last_r = r;
            self.read_seq = self.read_seq.wrapping_add(1);
            self.crossfade_from = Some((self.last_l, self.last_r));
            true
        } else {
            self.primed = false;
            false
        }
    }

    fn maybe_adapt(&mut self, now: Instant) {
        if now.duration_since(self.last_adapt_at) < Duration::from_secs(1) {
            return;
        }
        self.last_adapt_at = now;
        let max_grow = MAX_SYNC_DELAY_MS.saturating_sub(self.base_target_ms).min(250u16.saturating_sub(self.base_target_ms));
        let cur_target = self.effective_target_ms();
        let jitter = self.jitter_ms();
        let mut grow = 0u16;
        if self.gap_ticks_this_sec > 0 {
            grow = if self.gap_ticks_this_sec >= 3 { 40 } else { 20 };
            self.gap_ticks_this_sec = 0;
            self.clean_secs = 0;
        } else if jitter >= 12.0 {
            let need = (jitter * 3.0).round() as u16 + 30;
            if need > cur_target {
                grow = (need - cur_target).min(40);
                self.clean_secs = 0;
            }
        }
        if grow > 0 {
            self.auto_grow_ms = self.auto_grow_ms.saturating_add(grow).min(max_grow);
            let new_target = self.effective_target_ms() as i32;
            let need_pad = new_target - self.buffered_ms() as i32 - 10;
            if need_pad >= 10 {
                self.pad_ticks = self.pad_ticks.saturating_add(((need_pad + 9) / 10).clamp(1, 6) as u32);
            }
        } else if self.auto_grow_ms > 0 && jitter < 10.0 {
            self.clean_secs += 1;
            if self.clean_secs >= 6 {
                self.clean_secs = 4; // 连续 6 秒干净后每 2 秒温和回落 5ms，避免临界震荡
                self.auto_grow_ms = self.auto_grow_ms.saturating_sub(5);
            }
        } else {
            self.clean_secs = 0;
        }
    }
}

#[derive(Clone, Debug)]
pub struct BroadcastFrame {
    pub seq: u32,
    pub silent: bool,
    pub adpcm_raw: Option<Vec<u8>>,
    pub pcm_raw: Option<Vec<u8>>,
    pub pcm_f32_raw: Option<Vec<u8>>,
    pub adpcm_packet: Option<Vec<u8>>,
    pub pcm_packet: Option<Vec<u8>>,
    pub pcm_f32_packet: Option<Vec<u8>>,
}

pub struct AudioListenerSlot {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub ip: String,
    pub codec: u8,
    pub gain_pct: AtomicU16,
    pub muted: AtomicBool,
    pub connected_at: Instant,
    queue: (Mutex<VecDeque<Arc<BroadcastFrame>>>, Condvar),
    pub kicked: AtomicBool,
}

impl AudioListenerSlot {
    fn new(id: String, name: String, kind: String, ip: String, codec: u8) -> Self {
        Self {
            id,
            name,
            kind,
            ip,
            codec,
            gain_pct: AtomicU16::new(100),
            muted: AtomicBool::new(false),
            connected_at: Instant::now(),
            queue: (Mutex::new(VecDeque::with_capacity(LISTENER_QUEUE_CAP)), Condvar::new()),
            kicked: AtomicBool::new(false),
        }
    }

    fn push(&self, frame: Arc<BroadcastFrame>) {
        let (lock, cv) = &self.queue;
        if let Ok(mut q) = lock.lock() {
            while q.len() >= LISTENER_QUEUE_CAP {
                q.pop_front();
            }
            q.push_back(frame);
            cv.notify_one();
        }
    }

    fn wake(&self) {
        let (_, cv) = &self.queue;
        cv.notify_all();
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<Arc<BroadcastFrame>> {
        let (lock, cv) = &self.queue;
        let mut q = lock.lock().ok()?;
        if q.is_empty() && !self.kicked.load(Ordering::Acquire) {
            let (q2, _) = cv.wait_timeout(q, timeout).ok()?;
            q = q2;
        }
        q.pop_front()
    }

    pub fn is_kicked(&self) -> bool {
        self.kicked.load(Ordering::Acquire)
    }
}

pub struct ListenerHandle {
    hub: Arc<AudioHub>,
    pub slot: Arc<AudioListenerSlot>,
}

impl ListenerHandle {
    pub fn recv_bytes(&self, timeout: Duration) -> Option<Vec<u8>> {
        let frame = self.slot.recv_timeout(timeout)?;
        match self.slot.codec {
            CODEC_PCM_F32 => frame.pcm_f32_packet.clone(),
            CODEC_PCM => frame.pcm_packet.clone(),
            _ => frame.adpcm_packet.clone(),
        }
    }

    pub fn is_kicked(&self) -> bool {
        self.slot.is_kicked() || self.hub.stop_all.load(Ordering::Acquire)
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.hub.remove_listener(&self.slot.id);
    }
}

#[derive(Clone, Debug)]
pub struct UdpSessionStats {
    pub rtt_ms: f32,
    pub buffered_ms: u16,
    pub jitter_ms: f32,
    pub loss: u64,
    pub peak: f32,
}

pub struct UdpSession {
    pub session_id: u64,
    pub id_label: String, // "udp-<session_id>"
    pub name: String,
    pub kind: String, // "mobile" | "pc"
    pub role: String, // "listener" | "uplink"
    pub ip: String,
    pub codec: u8,
    pub key: Option<[u8; 32]>,
    pub direct_udp: bool,
    pub gain_pct: AtomicU16,
    pub muted: AtomicBool,
    pub connected_at: Instant,
    pub addr: Mutex<Option<SocketAddr>>,
    pub last_seen: Mutex<Instant>,
    pub stats: Mutex<UdpSessionStats>,
    pub kicked: AtomicBool,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct UdpJoinInfo {
    pub session_id: u64,
    pub udp_port: u16,
    pub target_ms: u16,
    pub codec: String,
    pub origin_id: u32,
    pub e2ee: bool,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct AudioListenerInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub ip: String,
    pub codec: String,
    pub transport: String, // "udp" | "tcp"
    pub role: String,      // "listener" | "uplink"
    pub rtt_ms: f32,
    pub buffered_ms: u16,
    pub jitter_ms: f32,
    pub loss: u64,
    pub gain_pct: u16,
    pub muted: bool,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct AudioHubStatus {
    pub enabled: bool,
    pub capturing: bool,
    pub source_muted: bool,
    pub sync_delay_ms: u16,
    pub default_codec: String,
    pub udp_port: u16,
    pub host_peak: f32,
    pub bass_energy: f32,
    pub uplink_active: bool,
    pub uplink_from: String,
    pub fec_enabled: bool,
    pub fec_recovered: u64,
    pub capture_target_pid: u32,
    pub channel_role: u8,
    pub eq_preset: u8,
    pub auto_align: AutoAlignStatus,
    pub listeners: Vec<AudioListenerInfo>,
}

pub const QUALITY_PROBE_FRAMES: usize = SAMPLE_RATE as usize * 5; // 5 秒 @ 48kHz

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct QualityProbeStatus {
    pub running: bool,
    pub progress: f32,
    pub summary: String,
    pub wav_path: String,
}

struct QualityProbeState {
    active: bool,
    source_tag: String,
    codec: String,
    role: String,
    eq: String,
    samples: Vec<f32>, // interleaved stereo f32
    summary: String,
    wav_path: String,
}

impl Default for QualityProbeState {
    fn default() -> Self {
        Self {
            active: false,
            source_tag: String::new(),
            codec: String::new(),
            role: String::new(),
            eq: String::new(),
            samples: Vec::new(),
            summary: String::new(),
            wav_path: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QualityProbeReport {
    pub low_dbfs: f32,
    pub mid_dbfs: f32,
    pub high_dbfs: f32,
    pub air_dbfs: f32,
    pub high_mid_tilt_db: f32,
    pub peak_dbfs: f32,
    pub stereo_corr: f32,
    pub clip_count: usize,
    pub frames: usize,
}

/// 生成标准 48kHz 16-bit 立体声 RIFF/WAVE 字节流（纯标准库，零新增依赖）。
pub fn build_wav_i16_stereo(samples_f32: &[f32], sample_rate: u32) -> Vec<u8> {
    let frames = samples_f32.len() / 2;
    let data_bytes = (frames * 4) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sample_rate.saturating_mul(4);
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM tag
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..frames * 2 {
        let s = samples_f32[i];
        let clamped = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        let v = (clamped * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// 4096 点 Hann 加窗 FFT 频谱与相位诊断（20–250 / 250–4k / 4k–16k / 10k–18k Hz）。
pub fn analyze_quality_probe(samples_f32: &[f32]) -> Option<QualityProbeReport> {
    let frames = samples_f32.len() / 2;
    if frames < 4096 {
        return None;
    }
    let mut peak = 0.0f32;
    let mut clip_count = 0usize;
    let mut sum_ll = 0.0f64;
    let mut sum_rr = 0.0f64;
    let mut sum_lr = 0.0f64;
    for ch in samples_f32[..frames * 2].chunks_exact(2) {
        let l = if ch[0].is_finite() { ch[0] } else { 0.0 };
        let r = if ch[1].is_finite() { ch[1] } else { 0.0 };
        let al = l.abs();
        let ar = r.abs();
        if al > peak { peak = al; }
        if ar > peak { peak = ar; }
        if al >= 0.995 || ar >= 0.995 { clip_count += 1; }
        sum_ll += (l as f64) * (l as f64);
        sum_rr += (r as f64) * (r as f64);
        sum_lr += (l as f64) * (r as f64);
    }
    let stereo_corr = if sum_ll > 1e-12 && sum_rr > 1e-12 {
        (sum_lr / (sum_ll * sum_rr).sqrt()).clamp(-1.0, 1.0) as f32
    } else {
        1.0
    };
    let nfft = 4096usize;
    let hop = 2048usize;
    let mut win = vec![0.0f32; nfft];
    let mut win_sum = 0.0f64;
    for i in 0..nfft {
        let w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (nfft - 1) as f32).cos());
        win[i] = w;
        win_sum += w as f64;
    }
    let mut re = vec![0.0f32; nfft];
    let mut im = vec![0.0f32; nfft];
    let mut acc_low = 0.0f64;
    let mut acc_mid = 0.0f64;
    let mut acc_high = 0.0f64;
    let mut acc_air = 0.0f64;
    let mut blocks = 0usize;
    let df = SAMPLE_RATE as f32 / nfft as f32;
    let norm = (win_sum * 0.5).max(1.0);
    let mut pos = 0usize;
    while pos + nfft <= frames && blocks < 120 {
        for i in 0..nfft {
            let si = (pos + i) * 2;
            let mono = (samples_f32[si] + samples_f32[si + 1]) * 0.5;
            re[i] = mono * win[i];
            im[i] = 0.0;
        }
        acoustic_align::fft_radix2(&mut re, &mut im, false);
        for k in 1..=(nfft / 2) {
            let f = k as f32 * df;
            let mag = ((re[k] as f64).hypot(im[k] as f64)) / norm;
            let pwr = mag * mag;
            if (20.0..250.0).contains(&f) {
                acc_low += pwr;
            }
            if (250.0..4000.0).contains(&f) {
                acc_mid += pwr;
            }
            if (4000.0..16000.0).contains(&f) {
                acc_high += pwr;
            }
            if (10000.0..18000.0).contains(&f) {
                acc_air += pwr;
            }
        }
        blocks += 1;
        pos += hop;
    }
    let b = blocks.max(1) as f64;
    let to_dbfs = |acc: f64| -> f32 {
        let mean = acc / b;
        (10.0 * mean.max(1e-12).log10()) as f32
    };
    let low_dbfs = to_dbfs(acc_low);
    let mid_dbfs = to_dbfs(acc_mid);
    let high_dbfs = to_dbfs(acc_high);
    let air_dbfs = to_dbfs(acc_air);
    let peak_dbfs = (20.0 * peak.max(1e-6).log10()).max(-120.0);
    Some(QualityProbeReport {
        low_dbfs,
        mid_dbfs,
        high_dbfs,
        air_dbfs,
        high_mid_tilt_db: high_dbfs - mid_dbfs,
        peak_dbfs,
        stereo_corr,
        clip_count,
        frames,
    })
}

pub struct AudioHub {
    pub enabled: AtomicBool,
    pub sync_delay_ms: AtomicU16,
    pub local_offset_ms: AtomicI16,
    pub default_codec: AtomicU8,
    pub capture_source: AtomicU8, // 0 = 系统声音(Loopback), 1 = 麦克风, 2 = 指定应用(PROCESS_LOOPBACK)
    pub capture_target_pid: AtomicU32,
    pub fec_enabled: AtomicBool,
    pub clean_loopback: AtomicBool,
    pub channel_role: AtomicU8,
    pub eq_preset: AtomicU8,
    pub fec_recovered: AtomicU64,
    pub send_muted: AtomicBool,
    pub source_muted: AtomicBool,
    pub uplink_gain_pct: AtomicU16,
    pub uplink_muted: AtomicBool,
    pub capturing: AtomicBool,
    pub uplink_active: AtomicBool,
    pub cal_pulse_running: AtomicBool,
    pub cal_pulse_stop: AtomicBool,
    pub cal_probe_suppress: AtomicBool,
    pub stop_all: AtomicBool,
    pub udp_port: AtomicU16,
    host_peak_milli: AtomicU32,
    bass_energy_milli: AtomicU32,
    bass_lp_state: Mutex<f32>,
    peer_roles: Mutex<HashMap<String, u8>>,
    capture_mode_label: Mutex<String>,
    quality_probe: Mutex<QualityProbeState>,
    origin_id: AtomicU32,
    started_at: Instant,
    last_tx_seq: AtomicU32,
    last_tx_us: AtomicU64,
    capture_thread_running: AtomicBool,
    udp_thread_running: AtomicBool,
    uplink_play_running: AtomicBool,
    seq: AtomicU32,
    next_id: AtomicU32,
    next_session_id: AtomicU64,
    uplink_from: Mutex<Option<String>>,
    uplink_stop: Mutex<Option<Arc<AtomicBool>>>,
    uplink_last_pkt: Mutex<Option<Instant>>,
    uplink_ring: Arc<Mutex<AudioJitterRing>>,
    fec_enc: Mutex<HashMap<u8, FecEncoder>>,
    uplink_fec_dec: Mutex<FecDecoder>,
    cal_align_state: Mutex<AutoAlignStatus>,
    udp_socket: Mutex<Option<Arc<UdpSocket>>>,
    udp_sessions: Mutex<HashMap<u64, Arc<UdpSession>>>,
    listeners: Mutex<Vec<Arc<AudioListenerSlot>>>,
    output_device_id: Arc<Mutex<Option<String>>>,
    captured_device_id: Mutex<Option<String>>,
    pub multiout: MultiOutEngine,
    repaint: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    last_stats_repaint: Mutex<Instant>,
}

impl AudioHub {
    pub fn new(enabled: bool, sync_delay_ms: u16, default_codec: u8) -> Arc<Self> {
        let delay = sync_delay_ms.clamp(MIN_SYNC_DELAY_MS, MAX_SYNC_DELAY_MS);
        Arc::new(Self {
            enabled: AtomicBool::new(enabled),
            sync_delay_ms: AtomicU16::new(delay),
            local_offset_ms: AtomicI16::new(0),
            default_codec: AtomicU8::new(normalize_codec(default_codec)),
            capture_source: AtomicU8::new(0),
            capture_target_pid: AtomicU32::new(0),
            fec_enabled: AtomicBool::new(true),
            clean_loopback: AtomicBool::new(true),
            channel_role: AtomicU8::new(ROLE_STEREO),
            eq_preset: AtomicU8::new(EQ_FLAT),
            fec_recovered: AtomicU64::new(0),
            send_muted: AtomicBool::new(false),
            source_muted: AtomicBool::new(false),
            uplink_gain_pct: AtomicU16::new(100),
            uplink_muted: AtomicBool::new(false),
            capturing: AtomicBool::new(false),
            uplink_active: AtomicBool::new(false),
            cal_pulse_running: AtomicBool::new(false),
            cal_pulse_stop: AtomicBool::new(false),
            cal_probe_suppress: AtomicBool::new(false),
            stop_all: AtomicBool::new(false),
            udp_port: AtomicU16::new(0),
            host_peak_milli: AtomicU32::new(0),
            bass_energy_milli: AtomicU32::new(0),
            bass_lp_state: Mutex::new(0.0),
            peer_roles: Mutex::new(HashMap::new()),
            capture_mode_label: Mutex::new("idle".to_owned()),
            quality_probe: Mutex::new(QualityProbeState::default()),
            origin_id: AtomicU32::new(1),
            started_at: Instant::now(),
            last_tx_seq: AtomicU32::new(0),
            last_tx_us: AtomicU64::new(0),
            capture_thread_running: AtomicBool::new(false),
            udp_thread_running: AtomicBool::new(false),
            uplink_play_running: AtomicBool::new(false),
            seq: AtomicU32::new(1),
            next_id: AtomicU32::new(1),
            next_session_id: AtomicU64::new(
                ((audio_clock_us() ^ 0xA5A5_1234) & 0xFFFF_FFFF) | 0x1_0000_0000,
            ),
            uplink_from: Mutex::new(None),
            uplink_stop: Mutex::new(None),
            uplink_last_pkt: Mutex::new(None),
            uplink_ring: Arc::new(Mutex::new(AudioJitterRing::new(delay))),
            fec_enc: Mutex::new(HashMap::new()),
            uplink_fec_dec: Mutex::new(FecDecoder::default()),
            cal_align_state: Mutex::new(AutoAlignStatus::default()),
            udp_socket: Mutex::new(None),
            udp_sessions: Mutex::new(HashMap::new()),
            listeners: Mutex::new(Vec::new()),
            output_device_id: Arc::new(Mutex::new(None)),
            captured_device_id: Mutex::new(None),
            multiout: MultiOutEngine::default(),
            repaint: Mutex::new(None),
            last_stats_repaint: Mutex::new(Instant::now() - Duration::from_secs(2)),
        })
    }

    pub fn set_capture_mode_label(&self, mode: &str) {
        if let Ok(mut g) = self.capture_mode_label.lock() {
            *g = mode.to_owned();
        }
    }

    pub fn capture_mode_label(&self) -> String {
        self.capture_mode_label.lock().map(|g| g.clone()).unwrap_or_else(|_| "idle".to_owned())
    }

    pub fn start_quality_probe(&self, codec: String, role: String, eq: String) {
        if let Ok(mut g) = self.quality_probe.lock() {
            g.active = true;
            g.source_tag.clear();
            g.codec = codec;
            g.role = role;
            g.eq = eq;
            g.samples.clear();
            g.samples.reserve(QUALITY_PROBE_FRAMES * 2);
            g.summary = "正在采集 5 秒音频样本（请保持音乐正常播放）…".to_owned();
            g.wav_path.clear();
        }
        self.notify_repaint();
    }

    pub fn quality_probe_status(&self) -> QualityProbeStatus {
        self.quality_probe
            .lock()
            .map(|g| QualityProbeStatus {
                running: g.active,
                progress: ((g.samples.len() / 2) as f32 / QUALITY_PROBE_FRAMES as f32).clamp(0.0, 1.0),
                summary: g.summary.clone(),
                wav_path: g.wav_path.clone(),
            })
            .unwrap_or_default()
    }

    pub fn feed_quality_probe_f32(&self, pcm_f32: &[f32], source_tag: &str) {
        if pcm_f32.len() < 2 {
            return;
        }
        let finished = {
            let Ok(mut g) = self.quality_probe.try_lock() else {
                return;
            };
            if !g.active {
                return;
            }
            if g.source_tag.is_empty() {
                g.source_tag = source_tag.to_owned();
            } else if g.source_tag != source_tag {
                // 保持单一路探针，避免采音与播放混在一起污染频谱
                return;
            }
            let max_len = QUALITY_PROBE_FRAMES * 2;
            let remain = max_len.saturating_sub(g.samples.len());
            let take = pcm_f32.len().min(remain);
            let even = take & !1;
            g.samples.extend_from_slice(&pcm_f32[..even]);
            if g.samples.len() >= max_len {
                g.active = false;
                Some((
                    std::mem::take(&mut g.samples),
                    g.source_tag.clone(),
                    g.codec.clone(),
                    g.role.clone(),
                    g.eq.clone(),
                ))
            } else {
                None
            }
        };
        if let Some((samples, src, codec, role, eq)) = finished {
            let report = analyze_quality_probe(&samples);
            let mut wav_path_str = String::new();
            if !cfg!(test) {
                let path = diag_log_path()
                    .parent()
                    .map(|d| d.join("audio-quality-probe.wav"))
                    .unwrap_or_else(|| PathBuf::from("audio-quality-probe.wav"));
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let wav = build_wav_i16_stereo(&samples, SAMPLE_RATE);
                if std::fs::write(&path, &wav).is_ok() {
                    wav_path_str = path.display().to_string();
                }
            }
            let summary = if let Some(rep) = report {
                let line = format!(
                    "QUALITY_PROBE src={src} codec={codec} role={role} eq={eq} low={:.1}dB mid={:.1}dB high={:.1}dB air={:.1}dB tilt={:+.1}dB peak={:.1}dB corr={:.2} clips={} wav={}",
                    rep.low_dbfs, rep.mid_dbfs, rep.high_dbfs, rep.air_dbfs,
                    rep.high_mid_tilt_db, rep.peak_dbfs, rep.stereo_corr, rep.clip_count, wav_path_str
                );
                diag_log(&line);
                format!(
                    "源:{src} · 编码:{codec} · 角色:{role}/{eq} | 低:{:.1} 中:{:.1} 高:{:.1} 空气:{:.1} dBFS | 高中频差:{:+.1}dB · 峰值:{:.1}dB · 立体声相关:{:.2} · 削波:{}",
                    rep.low_dbfs, rep.mid_dbfs, rep.high_dbfs, rep.air_dbfs,
                    rep.high_mid_tilt_db, rep.peak_dbfs, rep.stereo_corr, rep.clip_count
                )
            } else {
                "有效音频不足（请保持音乐播放后重试）".to_owned()
            };
            if let Ok(mut g) = self.quality_probe.lock() {
                g.summary = summary;
                g.wav_path = wav_path_str;
            }
            self.notify_repaint();
        }
    }

    pub fn host_mono_us(&self) -> u64 {
        self.started_at.elapsed().as_micros() as u64
    }

    pub fn set_sound_fx(&self, role: u8, eq_preset: u8) {
        let r = role.min(ROLE_MAX);
        let eq = eq_preset.min(EQ_NIGHT);
        self.channel_role.store(r, Ordering::Release);
        self.eq_preset.store(eq, Ordering::Release);
        self.multiout.set_sound_fx(r, eq);
        self.notify_repaint();
    }

    pub fn bass_energy(&self) -> f32 {
        self.bass_energy_milli.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn peer_role(&self, peer_id: &str) -> u8 {
        let key = peer_id.trim();
        self.peer_roles
            .lock()
            .ok()
            .and_then(|m| m.get(key).copied())
            .unwrap_or(ROLE_STEREO)
    }

    pub fn set_peer_role(&self, peer_id: &str, role: u8) -> bool {
        let key = peer_id.trim();
        let mob_key = key.strip_prefix("mob:").unwrap_or(key);
        let r = role.min(ROLE_MAX);
        if let Ok(mut m) = self.peer_roles.lock() {
            m.insert(key.to_owned(), r);
            if mob_key != key {
                m.insert(mob_key.to_owned(), r);
            }
        }
        let mut targets: Vec<Arc<UdpSession>> = self
            .udp_sessions
            .lock()
            .ok()
            .map(|map| {
                map.values()
                    .filter(|s| {
                        !s.kicked.load(Ordering::Acquire)
                            && s.role == "listener"
                            && (s.id_label == key
                                || s.ip.eq_ignore_ascii_case(key)
                                || s.ip.eq_ignore_ascii_case(mob_key)
                                || s.name == key
                                || s.name == mob_key)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        // 单手机连接时兜底匹配，避免动态 IP 或名称微差异导致角色包发空
        if targets.is_empty() && key.starts_with("mob:") {
            if let Ok(map) = self.udp_sessions.lock() {
                let mobs: Vec<Arc<UdpSession>> = map
                    .values()
                    .filter(|s| !s.kicked.load(Ordering::Acquire) && s.role == "listener" && s.kind == "mobile")
                    .cloned()
                    .collect();
                if mobs.len() == 1 {
                    targets = mobs;
                }
            }
        }
        let mut matched = false;
        for s in &targets {
            if let Ok(mut m) = self.peer_roles.lock() {
                if !s.ip.is_empty() {
                    m.insert(s.ip.to_ascii_lowercase(), r);
                }
                if !s.name.is_empty() {
                    m.insert(s.name.clone(), r);
                }
            }
            let payload = serde_json::json!({ "role": r });
            let _ = self.send_ctrl_packet(s, payload.clone());
            let _ = self.send_ctrl_packet(s, payload);
            matched = true;
        }
        self.notify_repaint();
        matched
    }

    pub fn set_fec_enabled(&self, enabled: bool) {
        self.fec_enabled.store(enabled, Ordering::Release);
        self.notify_repaint();
    }

    pub fn set_capture_target_pid(&self, pid: u32) {
        self.capture_target_pid.store(pid, Ordering::Release);
        self.notify_repaint();
    }

    pub fn auto_align_status(&self) -> AutoAlignStatus {
        self.cal_align_state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn set_auto_align_status(
        &self,
        running: bool,
        message: impl Into<String>,
        last_lag_ms: Option<f32>,
        confidence: f32,
        snr_db: f32,
        detail: impl Into<String>,
    ) {
        if let Ok(mut g) = self.cal_align_state.lock() {
            *g = AutoAlignStatus {
                running,
                message: message.into(),
                last_lag_ms,
                confidence,
                snr_db,
                detail: detail.into(),
            };
        }
        self.notify_repaint();
    }

    pub fn uplink_safe_floor_ms(&self) -> u16 {
        self.uplink_ring.lock().ok().map(|r| r.safe_floor_ms()).unwrap_or(20)
    }

    pub fn group_target_ms(&self) -> u16 {
        let base = self.sync_delay_ms.load(Ordering::Acquire);
        let max_rtt = self
            .udp_sessions
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .filter(|s| s.role == "listener" && !s.kicked.load(Ordering::Acquire))
                    .filter_map(|s| s.stats.lock().ok().map(|st| st.rtt_ms))
                    .fold(0.0f32, f32::max)
            })
            .unwrap_or(0.0);
        let rtt_need = (max_rtt * 0.5 + 25.0).round() as u16;
        base.max(rtt_need).min(110)
    }

    /// 广播一帧检测啁啾直通至所有 UDP 远端收听者（不经过本机扬声器），用于差分声学对齐。
    pub fn broadcast_frame_direct(&self, pcm_f32: &[f32]) {
        self.publish_f32_inner(pcm_f32, audio_clock_us(), false, false, true);
    }

    /// 仅发射 5 轮同步加窗 M-Sequence 探测（PC 本地与远端同时播放同一脉冲流，零人工启动偏差）。
    /// 当 PC 处于 `uplink`（手机→PC）模式时返回 `Ok("uplink_local")` 指示手机本机直接播探测音。
    pub fn trigger_chirp_probe_only(self: &Arc<Self>) -> Result<&'static str, String> {
        if cfg!(test) {
            return Ok("ok");
        }
        #[cfg(windows)]
        {
            if self.listener_count() > 0 {
                let hub = Arc::clone(self);
                let _ = std::thread::Builder::new()
                    .name("auralsle-audio-mseq-probe".into())
                    .spawn(move || {
                        emit_simultaneous_mseq_sequence(&hub);
                    });
                return Ok("host_playing");
            }
            if self.uplink_active.load(Ordering::Acquire) {
                return Ok("uplink_local");
            }
            Err("当前无正在进行的音频同步会话".to_owned())
        }
        #[cfg(not(windows))]
        {
            Err("仅 Windows 支持声学探测发射".to_owned())
        }
    }

    /// 一键同步 5 轮 M-Sequence 声学自动对齐：同时支持 PC→手机（`listener`）与手机→PC（`uplink`）。
    /// 自动临时解除「静音送音」并在结束后恢复；只给出物理正确的正向延迟建议，避免负偏移拉穿缓冲。
    pub fn start_auto_acoustic_align(self: &Arc<Self>) {
        if cfg!(test) {
            return;
        }
        if self.auto_align_status().running {
            return;
        }
        #[cfg(windows)]
        {
            let has_listeners = self.listener_count() > 0;
            let is_uplink = self.uplink_active.load(Ordering::Acquire);
            if !has_listeners && !is_uplink {
                self.set_auto_align_status(
                    false,
                    "请先开始发送或接收音频后再执行自动对齐",
                    None,
                    0.0,
                    0.0,
                    "",
                );
                return;
            }
            self.set_auto_align_status(
                true,
                "正在执行 5 轮同步 M-Sequence 探测（约 2.8 秒）…",
                None,
                0.0,
                0.0,
                if is_uplink && !has_listeners { "手机→电脑双向模式" } else { "电脑→远端同步模式" },
            );
            let hub = Arc::clone(self);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-auto-align".into())
                .spawn(move || {
                    win_rtprio::boost_audio_thread();
                    let stop_rec = Arc::new(AtomicBool::new(false));
                    let stop_rec_t = Arc::clone(&stop_rec);
                    let rec_handle = std::thread::Builder::new()
                        .name("auralsle-align-mic".into())
                        .spawn(move || win_audio::capture_mic_mono_48k(2900, &stop_rec_t));
                    std::thread::sleep(Duration::from_millis(80));
                    if has_listeners {
                        emit_simultaneous_mseq_sequence(&hub);
                    } else {
                        super::queue_phone_command("audio_probe", "mseq5");
                        std::thread::sleep(Duration::from_millis(2600));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    let rec_res = rec_handle
                        .ok()
                        .and_then(|h| h.join().ok())
                        .unwrap_or_else(|| Err("录音线程失败".to_owned()));
                    match rec_res {
                        Ok(samples) => {
                            let pulse = acoustic_align::generate_mseq_pulse();
                            if let Some(res) = acoustic_align::analyze_simultaneous_mseq(&samples, &pulse) {
                                let safe_floor = hub.uplink_safe_floor_ms().max(20);
                                let detail = if has_listeners {
                                    format!(
                                        "5 轮平均 · 双端实测差 {:.1}ms · 信噪比 {:.1} dB（物理建议：给较快输出端增加 {:.0}ms 正向延迟，而非负偏移压缩缓冲）",
                                        res.delta_ms, res.snr_db, res.delta_ms
                                    )
                                } else {
                                    format!(
                                        "5 轮平均 · 手机 vs 电脑实测差 {:.1}ms · 信噪比 {:.1} dB（已保护本机缓冲下限 ≥{}ms）",
                                        res.delta_ms, res.snr_db, safe_floor
                                    )
                                };
                                let msg = format!(
                                    "✅ 测得声学差 {:.1}ms（SNR {:.1} dB）",
                                    res.delta_ms, res.snr_db
                                );
                                diag_log(format!(
                                    "ALIGN_OK mode={} delta={:.2}ms snr={:.1}dB pulses={}",
                                    if has_listeners { "host" } else { "uplink" },
                                    res.delta_ms,
                                    res.snr_db,
                                    res.pulses_folded
                                ));
                                hub.set_auto_align_status(false, msg, Some(res.delta_ms), res.snr_db, res.snr_db, detail);
                            } else {
                                diag_log("ALIGN_MISS low_snr");
                                hub.set_auto_align_status(
                                    false,
                                    "未识别到双设备脉冲峰，请调大双端音量并靠近麦克风重试",
                                    None,
                                    0.0,
                                    0.0,
                                    "提示：要求 SNR ≥ 11 dB，若电脑无麦或距离较远请改用手机端「自动对齐」",
                                );
                            }
                        }
                        Err(e) => {
                            diag_log(format!("ALIGN_ERR {e}"));
                            hub.set_auto_align_status(
                                false,
                                format!("未检测到电脑麦克风（{e}），请改用手机端「自动对齐」"),
                                None,
                                0.0,
                                0.0,
                                "",
                            );
                        }
                    }
                });
        }
        #[cfg(not(windows))]
        {
            self.set_auto_align_status(false, "仅 Windows 支持本机麦克风声学对齐", None, 0.0, 0.0, "");
        }
    }

    pub fn set_output_device_id(&self, id: &str) {
        if let Ok(mut g) = self.output_device_id.lock() {
            let trimmed = id.trim();
            *g = if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) };
        }
    }

    pub fn output_device_id(&self) -> Option<String> {
        self.output_device_id.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_captured_device_id(&self, id: Option<String>) {
        if let Ok(mut g) = self.captured_device_id.lock() {
            *g = id;
        }
    }

    pub fn configure_multiout(self: &Arc<Self>, enabled: bool, devices: &[MultiOutDeviceCfg]) {
        self.multiout.configure(enabled, devices);
        if self.multiout.is_active() {
            self.ensure_capture_thread();
        }
        self.notify_repaint();
    }

    pub fn has_any_sink(&self) -> bool {
        self.listener_count() > 0 || self.multiout.is_active()
    }

    pub fn set_origin_id(&self, id: &str) {
        self.origin_id.store(origin_id_of(id), Ordering::Release);
    }

    pub fn set_repaint(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut g) = self.repaint.lock() {
            *g = Some(cb);
        }
    }

    fn notify_repaint(&self) {
        if let Ok(g) = self.repaint.lock() {
            if let Some(cb) = g.as_ref() {
                cb();
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn host_peak(&self) -> f32 {
        self.host_peak_milli.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn listener_count(&self) -> usize {
        let tcp = self.listeners.lock().map(|g| g.len()).unwrap_or(0);
        let udp = self
            .udp_sessions
            .lock()
            .map(|m| m.values().filter(|s| s.role == "listener" && !s.kicked.load(Ordering::Acquire)).count())
            .unwrap_or(0);
        tcp + udp
    }

    pub fn uplink_from_name(&self) -> String {
        if !self.uplink_active.load(Ordering::Acquire) {
            return String::new();
        }
        self.uplink_from
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_default()
    }

    /// 绑定共享 UDP 音频端口（45823..=45833），测试模式下允许传入 `0` 自动挑端口。
    pub fn ensure_udp_server(self: &Arc<Self>, prefer_port: u16) -> Result<u16, String> {
        let cur = self.udp_port.load(Ordering::Acquire);
        if cur > 0 && self.udp_thread_running.load(Ordering::Acquire) {
            return Ok(cur);
        }
        let mut bound = None;
        if prefer_port == 0 {
            bound = UdpSocket::bind(("0.0.0.0", 0)).ok();
        } else {
            for p in prefer_port..=prefer_port.saturating_add(10) {
                if let Ok(s) = UdpSocket::bind(("0.0.0.0", p)) {
                    bound = Some(s);
                    break;
                }
            }
        }
        let sock = bound.ok_or_else(|| "无法绑定 UDP 音频端口".to_owned())?;
        win_rtprio::tune_udp_socket_buffers(&sock, 1024 * 1024);
        let actual = sock.local_addr().map_err(|e| e.to_string())?.port();
        let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
        let sock_arc = Arc::new(sock);
        if let Ok(mut g) = self.udp_socket.lock() {
            *g = Some(Arc::clone(&sock_arc));
        }
        self.udp_port.store(actual, Ordering::Release);
        self.stop_all.store(false, Ordering::Release);

        if self
            .udp_thread_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let hub = Arc::clone(self);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-udp-rx".into())
                .spawn(move || {
                    hub.run_udp_rx_loop(sock_arc);
                    hub.udp_thread_running.store(false, Ordering::Release);
                    hub.udp_port.store(0, Ordering::Release);
                });
        }
        Ok(actual)
    }

    pub fn register_udp_session(
        self: &Arc<Self>,
        name: String,
        kind: &str,
        ip: String,
        codec: u8,
        key: Option<[u8; 32]>,
        role: &str,
    ) -> Result<UdpJoinInfo, String> {
        self.register_udp_session_mode(name, kind, ip, codec, key, role, false)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_udp_session_mode(
        self: &Arc<Self>,
        name: String,
        kind: &str,
        ip: String,
        codec: u8,
        key: Option<[u8; 32]>,
        role: &str,
        direct_udp: bool,
    ) -> Result<UdpJoinInfo, String> {
        if !self.is_enabled() {
            return Err("电脑端已关闭局域网音频共享".to_owned());
        }
        let prefer = if cfg!(test) { 0 } else { super::protocol::AUDIO_UDP_PORT };
        let port = self.ensure_udp_server(prefer)?;
        let sid = self.next_session_id.fetch_add(1, Ordering::AcqRel);
        let clean_name: String = name.trim().chars().take(48).collect();
        let disp_name = if clean_name.is_empty() {
            if kind == "pc" { "配对电脑".to_owned() } else { "手机设备".to_owned() }
        } else {
            clean_name
        };
        let norm_role = if role == "uplink" { "uplink" } else { "listener" };
        let norm_codec = normalize_codec(codec);

        // 去重同一设备重连留下的旧 listener 会话，防止单台设备占用多倍 UDP 带宽
        if norm_role == "listener" {
            if let Ok(mut map) = self.udp_sessions.lock() {
                let mut deduped = 0usize;
                map.retain(|old_sid, s| {
                    let dup = s.role == "listener"
                        && s.kind == kind
                        && s.ip.eq_ignore_ascii_case(&ip)
                        && s.name == disp_name;
                    if dup {
                        s.kicked.store(true, Ordering::Release);
                        deduped += 1;
                        diag_log(format!("DEDUP sid={old_sid} kind={kind} name={disp_name} ip={ip}"));
                    }
                    !dup
                });
                let _ = deduped;
            }
        }

        if norm_role == "listener" && self.listener_count() >= MAX_AUDIO_LISTENERS {
            return Err(format!("已达最大同步设备数（{MAX_AUDIO_LISTENERS} 台）"));
        }

        let sess = Arc::new(UdpSession {
            session_id: sid,
            id_label: format!("udp-{sid}"),
            name: disp_name.clone(),
            kind: kind.to_owned(),
            role: norm_role.to_owned(),
            ip: ip.clone(),
            codec: norm_codec,
            key: if direct_udp { None } else { key },
            direct_udp,
            gain_pct: AtomicU16::new(100),
            muted: AtomicBool::new(false),
            connected_at: Instant::now(),
            addr: Mutex::new(None),
            last_seen: Mutex::new(Instant::now()),
            stats: Mutex::new(UdpSessionStats {
                rtt_ms: 0.0,
                buffered_ms: 0,
                jitter_ms: 0.0,
                loss: 0,
                peak: 0.0,
            }),
            kicked: AtomicBool::new(false),
        });

        // 必须先重置/启动 uplink 状态（其内部会清理旧 uplink 会话），再插入本次新注册的 session
        if norm_role == "uplink" {
            self.kick_all_listeners();
            let _ = self.begin_uplink(&disp_name);
            if let Ok(mut r) = self.uplink_ring.lock() {
                r.reset();
                let base = (self.sync_delay_ms.load(Ordering::Acquire).max(50) as i16
                    + self.local_offset_ms.load(Ordering::Acquire))
                    .clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
                r.set_base_target_ms(base);
            }
        }

        if let Ok(mut map) = self.udp_sessions.lock() {
            if norm_role == "uplink" {
                map.retain(|_, s| s.role != "uplink");
            }
            map.insert(sid, sess);
        }

        if norm_role == "listener" {
            self.ensure_capture_thread();
        } else {
            self.ensure_uplink_play_thread();
        }
        diag_log(format!(
            "JOIN sid={sid} role={norm_role} kind={kind} name={disp_name} ip={ip} codec={} direct={direct_udp} udp_port={port}",
            codec_name(norm_codec)
        ));
        self.notify_repaint();

        Ok(UdpJoinInfo {
            session_id: sid,
            udp_port: port,
            target_ms: self.sync_delay_ms.load(Ordering::Acquire),
            codec: codec_name(norm_codec).to_owned(),
            origin_id: self.origin_id.load(Ordering::Acquire),
            e2ee: !direct_udp && key.is_some(),
        })
    }

    pub fn remove_udp_session(&self, sid: u64) {
        let removed_role = self.udp_sessions.lock().ok().and_then(|mut map| {
            let r = map.remove(&sid)?;
            r.kicked.store(true, Ordering::Release);
            Some(r.role.clone())
        });
        if removed_role.as_deref() == Some("uplink") {
            self.stop_uplink();
        }
        self.notify_repaint();
    }

    pub fn subscribe(
        self: &Arc<Self>,
        name: String,
        kind: &str,
        ip: String,
        codec: u8,
    ) -> Result<ListenerHandle, String> {
        if !self.is_enabled() {
            return Err("电脑端已关闭局域网音频共享".to_owned());
        }
        self.stop_all.store(false, Ordering::Release);
        let id = format!("aud-{}", self.next_id.fetch_add(1, Ordering::AcqRel));
        let clean_name: String = name.trim().chars().take(48).collect();
        let slot = Arc::new(AudioListenerSlot::new(
            id,
            if clean_name.is_empty() {
                if kind == "pc" { "配对电脑".to_owned() } else { "手机设备".to_owned() }
            } else {
                clean_name
            },
            kind.to_owned(),
            ip,
            normalize_codec(codec),
        ));
        if self.listener_count() >= MAX_AUDIO_LISTENERS {
            return Err(format!("已达最大同步设备数（{MAX_AUDIO_LISTENERS} 台）"));
        }
        self.listeners
            .lock()
            .map_err(|_| "音频状态锁异常".to_owned())?
            .push(Arc::clone(&slot));
        self.ensure_capture_thread();
        self.notify_repaint();
        Ok(ListenerHandle {
            hub: Arc::clone(self),
            slot,
        })
    }

    fn remove_listener(&self, id: &str) {
        if let Ok(mut list) = self.listeners.lock() {
            list.retain(|s| s.id != id);
        }
        self.notify_repaint();
    }

    pub fn send_bye_packet(&self, s: &UdpSession, reason: &str) {
        let Some(addr) = s.addr.lock().ok().and_then(|g| *g) else {
            return;
        };
        let Some(sock) = self.udp_socket.lock().ok().and_then(|g| g.clone()) else {
            return;
        };
        let payload = serde_json::json!({ "reason": reason }).to_string();
        let hdr = UdpAudioHeader {
            ptype: PTYPE_BYE,
            flags: 0,
            codec: s.codec,
            target_ms: self.sync_delay_ms.load(Ordering::Acquire),
            seq: 0,
            session_id: s.session_id,
            origin_id: self.origin_id.load(Ordering::Acquire),
            payload_len: payload.len() as u16,
        };
        let mut pkt_buf = Vec::with_capacity(UDP_HEADER_BYTES + payload.len() + 16);
        if pack_udp_packet(hdr, payload.as_bytes(), None, &mut pkt_buf).is_ok() {
            let _ = sock.send_to(&pkt_buf, addr);
        }
    }

    pub fn kick_all_listeners(&self) {
        let mut kicked_udp = Vec::new();
        if let Ok(mut map) = self.udp_sessions.lock() {
            map.retain(|_, s| {
                let drop_it = s.role == "listener";
                if drop_it {
                    s.kicked.store(true, Ordering::Release);
                    kicked_udp.push(Arc::clone(s));
                }
                !drop_it
            });
        }
        for s in kicked_udp {
            self.send_bye_packet(&s, "superseded");
        }
        if let Ok(mut list) = self.listeners.lock() {
            for s in list.iter() {
                s.kicked.store(true, Ordering::Release);
                s.wake();
            }
            list.clear();
        }
        self.notify_repaint();
    }

    pub fn kick_listener(&self, id: &str) {
        if let Some(sid_str) = id.strip_prefix("udp-") {
            if let Ok(sid) = sid_str.parse::<u64>() {
                let kicked = self.udp_sessions.lock().ok().and_then(|map| map.get(&sid).cloned());
                if let Some(s) = kicked {
                    self.send_bye_packet(&s, "superseded");
                }
                self.remove_udp_session(sid);
                return;
            }
        }
        if let Ok(mut list) = self.listeners.lock() {
            for s in list.iter() {
                if s.id == id {
                    s.kicked.store(true, Ordering::Release);
                    s.wake();
                }
            }
            list.retain(|s| s.id != id);
        }
        self.notify_repaint();
    }

    pub fn kick_listeners_for_ip(&self, ip: &str) {
        let target = ip.trim();
        if target.is_empty() {
            return;
        }
        let mut kicked_udp = Vec::new();
        if let Ok(mut map) = self.udp_sessions.lock() {
            map.retain(|_, s| {
                let drop_it = s.role == "listener" && s.ip.eq_ignore_ascii_case(target);
                if drop_it {
                    s.kicked.store(true, Ordering::Release);
                    kicked_udp.push(Arc::clone(s));
                }
                !drop_it
            });
        }
        for s in kicked_udp {
            self.send_bye_packet(&s, "stopped");
        }
        if let Ok(mut list) = self.listeners.lock() {
            for s in list.iter() {
                if s.ip.eq_ignore_ascii_case(target) {
                    s.kicked.store(true, Ordering::Release);
                    s.wake();
                }
            }
            list.retain(|s| !s.ip.eq_ignore_ascii_case(target));
        }
        self.notify_repaint();
    }

    /// 按会话 ID、IP 或设备名（不区分大小写）踢出收听者，并下发 `PTYPE_BYE` 阻止远端自动重连。
    pub fn kick_listeners_matching(&self, needle: &str) {
        let target = needle.trim();
        if target.is_empty() {
            return;
        }
        let mut kicked_udp = Vec::new();
        if let Ok(mut map) = self.udp_sessions.lock() {
            map.retain(|_, s| {
                let hit = s.role == "listener"
                    && (s.id_label.eq_ignore_ascii_case(target)
                        || s.ip.eq_ignore_ascii_case(target)
                        || s.name.eq_ignore_ascii_case(target));
                if hit {
                    s.kicked.store(true, Ordering::Release);
                    kicked_udp.push(Arc::clone(s));
                }
                !hit
            });
        }
        for s in kicked_udp {
            self.send_bye_packet(&s, "stopped");
        }
        if let Ok(mut list) = self.listeners.lock() {
            for s in list.iter() {
                let hit = s.id.eq_ignore_ascii_case(target)
                    || s.ip.eq_ignore_ascii_case(target)
                    || s.name.eq_ignore_ascii_case(target);
                if hit {
                    s.kicked.store(true, Ordering::Release);
                    s.wake();
                }
            }
            list.retain(|s| {
                !(s.id.eq_ignore_ascii_case(target)
                    || s.ip.eq_ignore_ascii_case(target)
                    || s.name.eq_ignore_ascii_case(target))
            });
        }
        self.notify_repaint();
    }

    pub fn prepare_tcp_uplink(self: &Arc<Self>, from_name: &str, ip: &str) -> Arc<AtomicBool> {
        self.kick_listeners_for_ip(ip);
        let tok = self.begin_uplink(from_name);
        if let Ok(mut r) = self.uplink_ring.lock() {
            r.reset();
            let base = (self.sync_delay_ms.load(Ordering::Acquire).max(50) as i16
                + self.local_offset_ms.load(Ordering::Acquire))
                .clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
            r.set_base_target_ms(base);
        }
        self.ensure_uplink_play_thread();
        tok
    }

    pub fn push_uplink_f32(self: &Arc<Self>, seq: u32, pcm: &[f32], _is_silent: bool) {
        if let Ok(mut lp) = self.uplink_last_pkt.lock() {
            *lp = Some(Instant::now());
        }
        if let Ok(mut r) = self.uplink_ring.lock() {
            r.push_f32(seq, pcm);
        }
        // 不再将远端上行回灌 publish_f32，杜绝与 loopback 或其他广播叠加打架
    }

    pub fn push_uplink_pcm(self: &Arc<Self>, seq: u32, pcm: &[i16], is_silent: bool) {
        let mut f = Vec::with_capacity(pcm.len());
        pcm_i16_to_f32(pcm, &mut f);
        self.push_uplink_f32(seq, &f, is_silent);
    }

    pub fn kick_all(&self) {
        if let Ok(mut list) = self.listeners.lock() {
            for s in list.iter() {
                s.kicked.store(true, Ordering::Release);
                s.wake();
            }
            list.clear();
        }
        let mut kicked_udp = Vec::new();
        if let Ok(mut map) = self.udp_sessions.lock() {
            for s in map.values() {
                s.kicked.store(true, Ordering::Release);
                kicked_udp.push(Arc::clone(s));
            }
            map.clear();
        }
        for s in kicked_udp {
            self.send_bye_packet(&s, "superseded");
        }
        self.notify_repaint();
    }

    pub fn set_local_offset_ms(&self, ms: i16) {
        let clamped = ms.clamp(-200, 500);
        self.local_offset_ms.store(clamped, Ordering::Release);
        let base = (self.sync_delay_ms.load(Ordering::Acquire) as i16 + clamped)
            .clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
        if let Ok(mut r) = self.uplink_ring.lock() {
            r.set_base_target_ms(base);
        }
    }

    pub fn set_uplink_volume(&self, gain_pct: u16, muted: bool) {
        self.uplink_gain_pct.store(gain_pct.min(150), Ordering::Release);
        self.uplink_muted.store(muted, Ordering::Release);
        self.notify_repaint();
    }

    pub fn uplink_volume(&self) -> (u16, bool) {
        (
            self.uplink_gain_pct.load(Ordering::Acquire),
            self.uplink_muted.load(Ordering::Acquire),
        )
    }

    pub fn send_ctrl_packet(&self, s: &UdpSession, body: serde_json::Value) -> bool {
        let Some(addr) = s.addr.lock().ok().and_then(|g| *g) else {
            return false;
        };
        let Some(sock) = self.udp_socket.lock().ok().and_then(|g| g.clone()) else {
            return false;
        };
        let payload = body.to_string();
        let hdr = UdpAudioHeader {
            ptype: PTYPE_CTRL,
            flags: 0,
            codec: s.codec,
            target_ms: self.sync_delay_ms.load(Ordering::Acquire),
            // 控制包绝不能占用音频流 seq，否则客户端会判定丢包并触发卡顿/重采样
            seq: 0,
            session_id: s.session_id,
            origin_id: self.origin_id.load(Ordering::Acquire),
            payload_len: payload.len() as u16,
        };
        let mut pkt_buf = Vec::with_capacity(UDP_HEADER_BYTES + payload.len() + 16);
        if pack_udp_packet(hdr, payload.as_bytes(), None, &mut pkt_buf).is_ok() {
            return sock.send_to(&pkt_buf, addr).is_ok();
        }
        false
    }

    /// 实时更新指定远端收听会话的音量与静音，并通过 `PTYPE_CTRL` UDP 包 <5ms 下发。
    pub fn set_session_volume(&self, session_key: &str, gain_pct: u16, muted: bool) -> bool {
        let key = session_key.trim();
        let mob_key = key.strip_prefix("mob:").unwrap_or(key);
        let g = gain_pct.min(150);
        let mut matched = false;
        let ctrl_targets: Vec<Arc<UdpSession>> = self
            .udp_sessions
            .lock()
            .ok()
            .map(|map| {
                map.values()
                    .filter(|s| {
                        !s.kicked.load(Ordering::Acquire)
                            && (s.id_label == key
                                || s.ip.eq_ignore_ascii_case(key)
                                || s.ip.eq_ignore_ascii_case(mob_key)
                                || s.name == key
                                || s.name == mob_key)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for s in &ctrl_targets {
            s.gain_pct.store(g, Ordering::Release);
            s.muted.store(muted, Ordering::Release);
            if s.role == "listener" {
                let _ = self.send_ctrl_packet(s, serde_json::json!({ "gain_pct": g, "muted": muted }));
            }
            matched = true;
        }
        if let Ok(list) = self.listeners.lock() {
            for s in list.iter() {
                if !s.is_kicked()
                    && (s.id == key
                        || s.ip.eq_ignore_ascii_case(key)
                        || s.ip.eq_ignore_ascii_case(mob_key)
                        || s.name == key
                        || s.name == mob_key)
                {
                    s.gain_pct.store(g, Ordering::Release);
                    s.muted.store(muted, Ordering::Release);
                    matched = true;
                }
            }
        }
        self.notify_repaint();
        matched
    }

    pub fn is_calibration_pulse_active(&self) -> bool {
        self.cal_pulse_running.load(Ordering::Acquire)
    }

    pub fn stop_calibration_pulse(&self) {
        self.cal_pulse_stop.store(true, Ordering::Release);
        self.notify_repaint();
    }

    /// 在本机默认播放端播放 1kHz 15ms 升余弦节拍音（每 500ms 一次，持续 `duration_secs` 秒）。
    /// WASAPI Loopback 会同步采到完全相同硬件时刻的节拍音并广播至全部接收端，听感对齐为一声即校准完成。
    pub fn start_calibration_pulse(self: &Arc<Self>, duration_secs: u64) {
        if cfg!(test) {
            return;
        }
        #[cfg(windows)]
        {
            self.cal_pulse_stop.store(false, Ordering::Release);
            if self
                .cal_pulse_running
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            if self.has_any_sink() {
                self.ensure_capture_thread();
            }
            let hub = Arc::clone(self);
            let dur_s = duration_secs.clamp(2, 30);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-cal-pulse".into())
                .spawn(move || {
                    win_rtprio::boost_audio_thread();
                    let mut player = win_audio::WasapiPlayer::open_for_device(None).ok();
                    let total_samples = dur_s * u64::from(SAMPLE_RATE);
                    let period = (SAMPLE_RATE / 2) as u64; // 500ms
                    let burst = 720u64; // 15ms @ 48kHz
                    let mut sample_idx = 0u64;
                    let mut frame = [0.0f32; FRAME_I16_COUNT];
                    while sample_idx < total_samples
                        && !hub.stop_all.load(Ordering::Acquire)
                        && !hub.cal_pulse_stop.load(Ordering::Acquire)
                    {
                        for i in 0..FRAME_SAMPLES {
                            let p = (sample_idx + i as u64) % period;
                            let v = if p < burst {
                                let env = 0.5
                                    * (1.0
                                        - (2.0 * std::f32::consts::PI * p as f32 / burst as f32)
                                            .cos());
                                (2.0 * std::f32::consts::PI * 1000.0 * p as f32
                                    / SAMPLE_RATE as f32)
                                    .sin()
                                    * env
                                    * 0.38
                            } else {
                                0.0
                            };
                            frame[i * 2] = v;
                            frame[i * 2 + 1] = v;
                        }
                        if let Some(pl) = player.as_mut() {
                            while pl.is_pad_full_ms(30)
                                && !hub.cal_pulse_stop.load(Ordering::Acquire)
                                && !hub.stop_all.load(Ordering::Acquire)
                            {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            let _ = pl.write_f32(&frame);
                        } else {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        sample_idx += FRAME_SAMPLES as u64;
                    }
                    hub.cal_pulse_running.store(false, Ordering::Release);
                    hub.notify_repaint();
                });
            self.notify_repaint();
        }
        #[cfg(not(windows))]
        {
            let _ = duration_secs;
        }
    }

    pub fn apply_config(&self, enabled: bool, sync_delay_ms: u16, default_codec: u8) {
        let delay = sync_delay_ms.clamp(MIN_SYNC_DELAY_MS, MAX_SYNC_DELAY_MS);
        self.enabled.store(enabled, Ordering::Release);
        self.sync_delay_ms.store(delay, Ordering::Release);
        self.default_codec.store(normalize_codec(default_codec), Ordering::Release);
        let eff = (delay as i16 + self.local_offset_ms.load(Ordering::Acquire))
            .clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
        if let Ok(mut r) = self.uplink_ring.lock() {
            r.set_base_target_ms(eff);
        }
        if !enabled {
            self.kick_all();
        }
        self.notify_repaint();
    }

    pub fn begin_uplink(&self, from_name: &str) -> Arc<AtomicBool> {
        self.stop_uplink();
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut g) = self.uplink_stop.lock() {
            *g = Some(Arc::clone(&stop));
        }
        if let Ok(mut g) = self.uplink_from.lock() {
            *g = Some(from_name.chars().take(48).collect());
        }
        if let Ok(mut g) = self.uplink_last_pkt.lock() {
            *g = Some(Instant::now());
        }
        self.uplink_active.store(true, Ordering::Release);
        self.notify_repaint();
        stop
    }

    pub fn end_uplink(&self, token: &Arc<AtomicBool>) {
        token.store(true, Ordering::Release);
        let is_current = self
            .uplink_stop
            .lock()
            .ok()
            .is_some_and(|g| g.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, token)));
        if is_current {
            if let Ok(mut g) = self.uplink_stop.lock() {
                *g = None;
            }
            if let Ok(mut g) = self.uplink_from.lock() {
                *g = None;
            }
            if let Ok(mut g) = self.uplink_last_pkt.lock() {
                *g = None;
            }
            self.uplink_active.store(false, Ordering::Release);
            self.notify_repaint();
        }
    }

    pub fn stop_uplink(&self) {
        if let Ok(mut g) = self.uplink_stop.lock() {
            if let Some(flag) = g.take() {
                flag.store(true, Ordering::Release);
            }
        }
        if let Ok(mut g) = self.uplink_from.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.uplink_last_pkt.lock() {
            *g = None;
        }
        let mut kicked_uplink = Vec::new();
        if let Ok(mut map) = self.udp_sessions.lock() {
            map.retain(|_, s| {
                if s.role == "uplink" {
                    s.kicked.store(true, Ordering::Release);
                    kicked_uplink.push(Arc::clone(s));
                    false
                } else {
                    true
                }
            });
        }
        for s in kicked_uplink {
            self.send_bye_packet(&s, "superseded");
        }
        self.uplink_active.store(false, Ordering::Release);
        self.notify_repaint();
    }

    pub fn shutdown(&self) {
        self.stop_all.store(true, Ordering::Release);
        self.cal_pulse_stop.store(true, Ordering::Release);
        self.kick_all();
        self.stop_uplink();
        self.multiout.configure(false, &[]);
        self.capturing.store(false, Ordering::Release);
    }

    pub fn status_snapshot(&self) -> AudioHubStatus {
        let mut listeners = Vec::new();
        if let Ok(map) = self.udp_sessions.lock() {
            for s in map.values() {
                if s.kicked.load(Ordering::Acquire) {
                    continue;
                }
                let st = s.stats.lock().ok().map(|g| g.clone()).unwrap_or(UdpSessionStats {
                    rtt_ms: 0.0,
                    buffered_ms: 0,
                    jitter_ms: 0.0,
                    loss: 0,
                    peak: 0.0,
                });
                listeners.push(AudioListenerInfo {
                    id: s.id_label.clone(),
                    name: s.name.clone(),
                    kind: s.kind.clone(),
                    ip: s.ip.clone(),
                    codec: codec_name(s.codec).to_owned(),
                    transport: "udp".to_owned(),
                    role: s.role.clone(),
                    rtt_ms: st.rtt_ms,
                    buffered_ms: st.buffered_ms,
                    jitter_ms: st.jitter_ms,
                    loss: st.loss,
                    gain_pct: s.gain_pct.load(Ordering::Relaxed),
                    muted: s.muted.load(Ordering::Relaxed),
                    uptime_secs: s.connected_at.elapsed().as_secs(),
                });
            }
        }
        if let Ok(list) = self.listeners.lock() {
            for s in list.iter() {
                if s.is_kicked() {
                    continue;
                }
                listeners.push(AudioListenerInfo {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    kind: s.kind.clone(),
                    ip: s.ip.clone(),
                    codec: codec_name(s.codec).to_owned(),
                    transport: "tcp".to_owned(),
                    role: "listener".to_owned(),
                    rtt_ms: 0.0,
                    buffered_ms: 0,
                    jitter_ms: 0.0,
                    loss: 0,
                    gain_pct: s.gain_pct.load(Ordering::Relaxed),
                    muted: s.muted.load(Ordering::Relaxed),
                    uptime_secs: s.connected_at.elapsed().as_secs(),
                });
            }
        }
        listeners.sort_by(|a, b| a.role.cmp(&b.role).then_with(|| a.name.cmp(&b.name)));
        AudioHubStatus {
            enabled: self.is_enabled(),
            capturing: self.capturing.load(Ordering::Acquire),
            source_muted: self.source_muted.load(Ordering::Acquire),
            sync_delay_ms: self.sync_delay_ms.load(Ordering::Acquire),
            default_codec: codec_name(self.default_codec.load(Ordering::Acquire)).to_owned(),
            udp_port: self.udp_port.load(Ordering::Acquire),
            host_peak: self.host_peak(),
            bass_energy: self.bass_energy(),
            uplink_active: self.uplink_active.load(Ordering::Acquire),
            uplink_from: self.uplink_from_name(),
            fec_enabled: self.fec_enabled.load(Ordering::Acquire),
            fec_recovered: self.fec_recovered.load(Ordering::Acquire),
            capture_target_pid: self.capture_target_pid.load(Ordering::Acquire),
            channel_role: self.channel_role.load(Ordering::Acquire),
            eq_preset: self.eq_preset.load(Ordering::Acquire),
            auto_align: self.auto_align_status(),
            listeners,
        }
    }

    /// 广播一帧 10ms 立体声 f32 给所有 UDP（优先）与 TCP（回退）收听者，一次编码多路扇出。
    /// `CODEC_PCM_F32` 零量化直通；`CODEC_PCM` / `CODEC_ADPCM` 使用 TPDF 抖动量化至 16-bit。
    pub fn publish_f32(&self, pcm_f32: &[f32], capture_us: u64, silent: bool, is_uplink: bool) {
        self.publish_f32_inner(pcm_f32, capture_us, silent, is_uplink, false);
    }

    fn publish_f32_inner(&self, pcm_f32: &[f32], capture_us: u64, silent: bool, is_uplink: bool, is_probe: bool) {
        if !is_probe && self.cal_probe_suppress.load(Ordering::Acquire) {
            return;
        }
        if !is_probe && !silent && !pcm_f32.is_empty() {
            let tag = self.capture_mode_label();
            self.feed_quality_probe_f32(pcm_f32, &tag);
        }
        let peak = if silent { 0.0 } else { compute_peak_f32(pcm_f32) };
        self.host_peak_milli.store((peak * 1000.0) as u32, Ordering::Relaxed);
        let bass = if silent || pcm_f32.len() < 2 {
            0.0
        } else {
            let mut lp = self.bass_lp_state.try_lock().map(|g| *g).unwrap_or(0.0);
            let mut acc = 0.0f32;
            let mut cnt = 0u32;
            for ch in pcm_f32.chunks_exact(2) {
                let mono = (ch[0] + ch[1]) * 0.5;
                lp += 0.0205 * (mono - lp);
                acc += lp * lp;
                cnt += 1;
            }
            if let Ok(mut g) = self.bass_lp_state.try_lock() {
                *g = lp;
            }
            if cnt > 0 { ((acc / cnt as f32).sqrt() * 2.4).clamp(0.0, 1.0) } else { 0.0 }
        };
        self.bass_energy_milli.store((bass * 1000.0) as u32, Ordering::Relaxed);

        // 本机 MultiOut 扇出：PC 回环跳过采集源自身；远端上行跳过 uplink_play 已在播放的设备，防止双声道叠加回声
        if !silent && self.multiout.is_active() {
            let skip = if is_uplink {
                self.output_device_id().or_else(win_audio::default_render_device_id)
            } else {
                self.captured_device_id.lock().ok().and_then(|g| g.clone())
            };
            self.multiout.feed_f32(pcm_f32, skip.as_deref());
        }

        let uplink_ips: Vec<String> = if is_uplink {
            self.udp_sessions
                .lock()
                .ok()
                .map(|m| {
                    m.values()
                        .filter(|s| s.role == "uplink" && !s.kicked.load(Ordering::Acquire))
                        .map(|s| s.ip.clone())
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let tcp_snap: Vec<Arc<AudioListenerSlot>> = self
            .listeners
            .lock()
            .ok()
            .filter(|g| !g.is_empty())
            .map(|g| {
                g.iter()
                    .filter(|s| !is_uplink || !uplink_ips.iter().any(|uip| uip.eq_ignore_ascii_case(&s.ip)))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let udp_snap: Vec<Arc<UdpSession>> = self
            .udp_sessions
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .filter(|s| {
                        s.role == "listener"
                            && !s.kicked.load(Ordering::Acquire)
                            && (!is_uplink || !uplink_ips.iter().any(|uip| uip.eq_ignore_ascii_case(&s.ip)))
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if tcp_snap.is_empty() && udp_snap.is_empty() {
            return;
        }

        let need_f32 = tcp_snap.iter().any(|s| s.codec == CODEC_PCM_F32)
            || udp_snap.iter().any(|s| s.codec == CODEC_PCM_F32);
        let need_pcm16 = tcp_snap.iter().any(|s| s.codec == CODEC_PCM)
            || udp_snap.iter().any(|s| s.codec == CODEC_PCM);
        let need_adpcm = tcp_snap.iter().any(|s| s.codec == CODEC_ADPCM)
            || udp_snap.iter().any(|s| s.codec == CODEC_ADPCM);

        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        self.last_tx_seq.store(seq, Ordering::Release);
        self.last_tx_us.store(self.host_mono_us(), Ordering::Release);
        let delay = self.group_target_ms();
        let flags = (if silent { FLAG_SILENT } else { 0 }) | (if is_uplink { FLAG_UPLINK } else { 0 });
        let origin_id = self.origin_id.load(Ordering::Relaxed);

        let pcm_f32_raw = if need_f32 && !silent {
            let mut raw = Vec::with_capacity(PCM_F32_FRAME_BYTES);
            encode_pcm_f32_le_bytes(pcm_f32, &mut raw);
            Some(raw)
        } else {
            None
        };

        let i16_buf: Option<Vec<i16>> = if (need_pcm16 || need_adpcm) && !silent {
            thread_local! {
                static DITHER: std::cell::RefCell<TpdfDither> =
                    std::cell::RefCell::new(TpdfDither::new(0xC2B2_AE35));
            }
            let mut tmp = vec![0i16; pcm_f32.len()];
            DITHER.with(|d| d.borrow_mut().quantize_slice_i16(pcm_f32, &mut tmp));
            Some(tmp)
        } else {
            None
        };

        let adpcm_raw = if need_adpcm && !silent {
            let mut enc = Vec::with_capacity(ADPCM_FRAME_BYTES);
            encode_adpcm_stereo_frame(i16_buf.as_deref().unwrap_or(&[]), &mut enc);
            Some(enc)
        } else {
            None
        };
        let pcm_raw = if need_pcm16 && !silent {
            let mut raw = Vec::with_capacity(PCM_FRAME_BYTES);
            encode_pcm_le_bytes(i16_buf.as_deref().unwrap_or(&[]), &mut raw);
            Some(raw)
        } else {
            None
        };

        // 1) UDP 零阻塞高速分发（每台目标独立按会话密钥加密，静音包 28B）
        if !udp_snap.is_empty() {
            if let Some(sock) = self.udp_socket.lock().ok().and_then(|g| g.clone()) {
                let mut pkt_buf = Vec::with_capacity(UDP_HEADER_BYTES + PCM_F32_FRAME_BYTES + 32);
                for s in &udp_snap {
                    let Some(addr) = s.addr.lock().ok().and_then(|g| *g) else {
                        continue;
                    };
                    let raw_pay: &[u8] = if silent {
                        &[]
                    } else {
                        match s.codec {
                            CODEC_PCM_F32 => pcm_f32_raw.as_deref().unwrap_or(&[]),
                            CODEC_PCM => pcm_raw.as_deref().unwrap_or(&[]),
                            _ => adpcm_raw.as_deref().unwrap_or(&[]),
                        }
                    };
                    let hdr = UdpAudioHeader {
                        ptype: PTYPE_AUDIO,
                        flags,
                        codec: s.codec,
                        target_ms: delay,
                        seq,
                        session_id: s.session_id,
                        origin_id,
                        payload_len: raw_pay.len() as u16,
                    };
                    if pack_udp_packet(hdr, raw_pay, s.key.as_ref(), &mut pkt_buf).is_ok() {
                        let _ = sock.send_to(&pkt_buf, addr);
                    }
                }
                // 4+1 XOR 奇偶纠错包：每 4 帧额外发 1 个轻量 FEC 包，Wi-Fi 单包丢失零爆音恢复
                if !silent && self.fec_enabled.load(Ordering::Acquire) {
                    let mut fec_emitted: Vec<(u32, u8, Vec<u8>)> = Vec::new();
                    if let Ok(mut map) = self.fec_enc.lock() {
                        for codec_id in [CODEC_PCM_F32, CODEC_PCM, CODEC_ADPCM] {
                            let used = udp_snap.iter().any(|s| s.codec == codec_id);
                            if !used {
                                continue;
                            }
                            let raw_pay: &[u8] = match codec_id {
                                CODEC_PCM_F32 => pcm_f32_raw.as_deref().unwrap_or(&[]),
                                CODEC_PCM => pcm_raw.as_deref().unwrap_or(&[]),
                                _ => adpcm_raw.as_deref().unwrap_or(&[]),
                            };
                            if !raw_pay.is_empty() {
                                if let Some(item) = map.entry(codec_id).or_default().push(seq, codec_id, raw_pay) {
                                    fec_emitted.push(item);
                                }
                            }
                        }
                    }
                    for (fec_base, codec_id, parity) in fec_emitted {
                        for s in &udp_snap {
                            if s.codec != codec_id {
                                continue;
                            }
                            let Some(addr) = s.addr.lock().ok().and_then(|g| *g) else {
                                continue;
                            };
                            let fhdr = UdpAudioHeader {
                                ptype: PTYPE_FEC,
                                flags: if is_uplink { FLAG_UPLINK } else { 0 },
                                codec: codec_id,
                                target_ms: delay,
                                seq: fec_base,
                                session_id: s.session_id,
                                origin_id,
                                payload_len: parity.len() as u16,
                            };
                            if pack_udp_packet(fhdr, &parity, s.key.as_ref(), &mut pkt_buf).is_ok() {
                                let _ = sock.send_to(&pkt_buf, addr);
                            }
                        }
                    }
                }
            }
        }

        // 2) TCP 兼容回退分发
        if !tcp_snap.is_empty() {
            let adpcm_packet = if need_adpcm {
                let mut buf = Vec::with_capacity(HEADER_BYTES + if silent { 0 } else { ADPCM_FRAME_BYTES });
                pack_audio_frame(
                    AudioFrameHeader { seq, capture_us, codec: CODEC_ADPCM, flags, sync_delay_ms: delay },
                    adpcm_raw.as_deref().unwrap_or(&[]),
                    &mut buf,
                );
                Some(buf)
            } else {
                None
            };
            let pcm_packet = if need_pcm16 {
                let mut buf = Vec::with_capacity(HEADER_BYTES + if silent { 0 } else { PCM_FRAME_BYTES });
                pack_audio_frame(
                    AudioFrameHeader { seq, capture_us, codec: CODEC_PCM, flags, sync_delay_ms: delay },
                    pcm_raw.as_deref().unwrap_or(&[]),
                    &mut buf,
                );
                Some(buf)
            } else {
                None
            };
            let pcm_f32_packet = if need_f32 {
                let mut buf = Vec::with_capacity(HEADER_BYTES + if silent { 0 } else { PCM_F32_FRAME_BYTES });
                pack_audio_frame(
                    AudioFrameHeader { seq, capture_us, codec: CODEC_PCM_F32, flags, sync_delay_ms: delay },
                    pcm_f32_raw.as_deref().unwrap_or(&[]),
                    &mut buf,
                );
                Some(buf)
            } else {
                None
            };
            let frame = Arc::new(BroadcastFrame {
                seq,
                silent,
                adpcm_raw,
                pcm_raw,
                pcm_f32_raw,
                adpcm_packet,
                pcm_packet,
                pcm_f32_packet,
            });
            for s in tcp_snap {
                if !s.is_kicked() {
                    s.push(Arc::clone(&frame));
                }
            }
        }
    }

    pub fn publish_pcm(&self, pcm: &[i16], capture_us: u64, silent: bool, is_uplink: bool) {
        let mut f = Vec::with_capacity(pcm.len());
        pcm_i16_to_f32(pcm, &mut f);
        self.publish_f32(&f, capture_us, silent, is_uplink);
    }

    fn run_udp_rx_loop(self: &Arc<Self>, sock: Arc<UdpSocket>) {
        win_rtprio::boost_audio_thread();
        let mut buf = [0u8; MAX_UDP_PACKET_BYTES];
        let mut reply = Vec::with_capacity(128);
        let mut dec_f32 = Vec::with_capacity(FRAME_I16_COUNT);
        let mut last_gc = Instant::now();

        while !self.stop_all.load(Ordering::Acquire) {
            if last_gc.elapsed() >= Duration::from_secs(2) {
                last_gc = Instant::now();
                let mut expired_uplink = false;
                if let Ok(mut map) = self.udp_sessions.lock() {
                    map.retain(|_, s| {
                        let alive = !s.kicked.load(Ordering::Acquire)
                            && s.last_seen.lock().is_ok_and(|t| t.elapsed() <= Duration::from_secs(8));
                        if !alive && s.role == "uplink" {
                            expired_uplink = true;
                        }
                        alive
                    });
                }
                if expired_uplink {
                    self.stop_uplink();
                }
            }

            let Ok((n, src)) = sock.recv_from(&mut buf) else {
                continue;
            };
            let Some((hdr, payload)) = unpack_udp_header(&buf[..n]) else {
                continue;
            };
            let sess_opt = self
                .udp_sessions
                .lock()
                .ok()
                .and_then(|m| m.get(&hdr.session_id).cloned());
            let Some(sess) = sess_opt else {
                continue;
            };
            if let Ok(mut ts) = sess.last_seen.lock() {
                *ts = Instant::now();
            }

            match hdr.ptype {
                PTYPE_HELLO => {
                    if let Ok(mut a) = sess.addr.lock() {
                        *a = Some(src);
                    }
                    let pong = UdpAudioHeader {
                        ptype: PTYPE_PONG,
                        flags: 0,
                        codec: sess.codec,
                        target_ms: self.sync_delay_ms.load(Ordering::Acquire),
                        seq: hdr.seq,
                        session_id: sess.session_id,
                        origin_id: self.origin_id.load(Ordering::Acquire),
                        payload_len: 0,
                    };
                    if pack_udp_packet(pong, &[], None, &mut reply).is_ok() {
                        let _ = sock.send_to(&reply, src);
                    }
                    if sess.role == "listener" {
                        let saved_role = self.peer_roles.lock().ok().and_then(|m| {
                            m.get(&sess.id_label)
                                .or_else(|| m.get(&sess.ip.to_ascii_lowercase()))
                                .or_else(|| m.get(&sess.ip))
                                .or_else(|| m.get(&sess.name))
                                .copied()
                        });
                        if let Some(r) = saved_role {
                            let _ = self.send_ctrl_packet(&sess, serde_json::json!({ "role": r.min(ROLE_MAX) }));
                        }
                    }
                    self.notify_repaint();
                }
                PTYPE_PING => {
                    let t1_host_us = self.host_mono_us();
                    let host_seq = self.last_tx_seq.load(Ordering::Acquire);
                    let host_seq_ts_us = self.last_tx_us.load(Ordering::Acquire);
                    let grp_ms = self.group_target_ms();
                    let (reply_bytes_arr, reply_len): ([u8; 32], usize) =
                        if let Some((echo_t0, _cbuf, _flags)) = unpack_ping_payload(payload) {
                            (pack_pong_payload(echo_t0, t1_host_us, host_seq, grp_ms, host_seq_ts_us), 32)
                        } else {
                            let mut legacy = [0u8; 32];
                            let n = payload.len().min(32);
                            legacy[..n].copy_from_slice(&payload[..n]);
                            (legacy, n)
                        };
                    let pong = UdpAudioHeader {
                        ptype: PTYPE_PONG,
                        flags: 0,
                        codec: sess.codec,
                        target_ms: grp_ms,
                        seq: hdr.seq,
                        session_id: sess.session_id,
                        origin_id: self.origin_id.load(Ordering::Acquire),
                        payload_len: reply_len as u16,
                    };
                    if pack_udp_packet(pong, &reply_bytes_arr[..reply_len], None, &mut reply).is_ok() {
                        let _ = sock.send_to(&reply, src);
                    }
                }
                PTYPE_STATS => {
                    if let Ok(mut a) = sess.addr.lock() {
                        if a.is_none() {
                            *a = Some(src);
                        }
                    }
                    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(payload) {
                        if let Ok(mut st) = sess.stats.lock() {
                            if let Some(x) = v.get("rtt_ms").and_then(|v| v.as_f64()) { st.rtt_ms = x as f32; }
                            if let Some(x) = v.get("buf_ms").and_then(|v| v.as_u64()) { st.buffered_ms = x as u16; }
                            if let Some(x) = v.get("jitter_ms").and_then(|v| v.as_f64()) { st.jitter_ms = x as f32; }
                            if let Some(x) = v.get("loss").and_then(|v| v.as_u64()) { st.loss = x; }
                            if let Some(x) = v.get("peak").and_then(|v| v.as_f64()) { st.peak = x as f32; }
                        }
                        if let Ok(mut last) = self.last_stats_repaint.lock() {
                            if last.elapsed() >= Duration::from_secs(1) {
                                *last = Instant::now();
                                drop(last);
                                self.notify_repaint();
                            }
                        }
                    }
                }
                PTYPE_BYE => {
                    self.remove_udp_session(hdr.session_id);
                }
                PTYPE_UPLINK_AUDIO if sess.role == "uplink" => {
                    if let Ok(mut a) = sess.addr.lock() {
                        *a = Some(src);
                    }
                    if let Ok(mut lp) = self.uplink_last_pkt.lock() {
                        *lp = Some(Instant::now());
                    }
                    let is_silent = (hdr.flags & FLAG_SILENT) != 0;
                    let decoded_ok = if is_silent {
                        dec_f32.clear();
                        dec_f32.resize(FRAME_I16_COUNT, 0.0);
                        true
                    } else {
                        let plain_opt = if (hdr.flags & FLAG_ENCRYPTED) != 0 {
                            sess.key.as_ref().and_then(|k| decrypt_udp_payload(&buf[..n], &hdr, payload, k).ok())
                        } else {
                            Some(payload.to_vec())
                        };
                        if let Some(plain) = plain_opt {
                            let rec_opt = self
                                .uplink_fec_dec
                                .lock()
                                .ok()
                                .and_then(|mut f| f.on_data_packet(hdr.seq, hdr.codec, &plain));
                            if let Some((rec_seq, rec_codec, rec_pay)) = rec_opt {
                                self.fec_recovered.fetch_add(1, Ordering::Relaxed);
                                let mut rec_f32 = Vec::with_capacity(FRAME_I16_COUNT);
                                if decode_payload_to_f32(rec_codec, &rec_pay, &mut rec_f32).is_ok() {
                                    if let Ok(mut r) = self.uplink_ring.lock() {
                                        r.push_f32(rec_seq, &rec_f32);
                                    }
                                }
                            }
                            decode_payload_to_f32(hdr.codec, &plain, &mut dec_f32).is_ok()
                        } else {
                            false
                        }
                    };
                    if decoded_ok {
                        if let Ok(mut r) = self.uplink_ring.lock() {
                            r.push_f32(hdr.seq, &dec_f32);
                        }
                        // 手机上行广播仅经 uplink_ring 本地播放，不回灌 publish_f32 防叠加打架
                    }
                }
                PTYPE_FEC if sess.role == "uplink" => {
                    let plain_opt = if (hdr.flags & FLAG_ENCRYPTED) != 0 {
                        sess.key.as_ref().and_then(|k| decrypt_udp_payload(&buf[..n], &hdr, payload, k).ok())
                    } else {
                        Some(payload.to_vec())
                    };
                    if let Some(plain) = plain_opt {
                        let rec_opt = self
                            .uplink_fec_dec
                            .lock()
                            .ok()
                            .and_then(|mut f| f.on_fec_packet(hdr.seq, hdr.codec, &plain));
                        if let Some((rec_seq, rec_codec, rec_pay)) = rec_opt {
                            self.fec_recovered.fetch_add(1, Ordering::Relaxed);
                            if decode_payload_to_f32(rec_codec, &rec_pay, &mut dec_f32).is_ok() {
                                if let Ok(mut r) = self.uplink_ring.lock() {
                                    r.push_f32(rec_seq, &dec_f32);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn ensure_uplink_play_thread(self: &Arc<Self>) {
        if cfg!(test) {
            return;
        }
        #[cfg(windows)]
        {
            if self
                .uplink_play_running
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let hub = Arc::clone(self);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-uplink-play".into())
                .spawn(move || {
                    win_rtprio::boost_audio_thread();
                    // 由 WASAPI 硬件缓冲时钟自然配速（GetCurrentPadding），不再与墙钟 next_due 双重抢拍
                    let mut player: Option<win_audio::WasapiPlayer> = None;
                    let mut empty_since: Option<Instant> = None;
                    let mut pcm_out_f32 = [0.0f32; FRAME_I16_COUNT];
                    let mut drift_out = Vec::with_capacity(FRAME_I16_COUNT + 8);
                    let mut gain_ramp = GainRampF32::default();
                    let mut sound_fx = SoundProcessorF32::default();
                    let mut out_stage = OutputStageF32::default();
                    let mut drift_comp = DriftCompensator::default();
                    let mut stat_at = Instant::now();
                    let mut frames_played = 0u32;
                    let mut empty_waits = 0u32;
                    let mut write_max_ms = 0u128;
                    diag_log("UPLINK_PLAY start");
                    while !hub.stop_all.load(Ordering::Acquire) && hub.uplink_active.load(Ordering::Acquire) {
                        let desired = hub.output_device_id();
                        if let Some(pl) = player.as_ref() {
                            if pl.is_pad_full_ms(22) {
                                std::thread::sleep(Duration::from_millis(2));
                                continue;
                            }
                        }
                        let hw_headroom = player.as_ref().is_some_and(|p| p.has_headroom_ms(10));
                        let (has_frame, ring_ms, eff_ms, jit_ms, lost, late, trim) = hub
                            .uplink_ring
                            .lock()
                            .ok()
                            .map(|mut r| {
                                (
                                    r.pop_f32_with_headroom(&mut pcm_out_f32, hw_headroom),
                                    r.buffered_ms(),
                                    r.effective_target_ms(),
                                    r.jitter_ms(),
                                    r.lost,
                                    r.late,
                                    r.trimmed,
                                )
                            })
                            .unwrap_or((false, 0, 0, 0.0, 0, 0, 0));
                        if has_frame {
                            empty_since = None;
                            frames_played += 1;
                            if player.is_none() {
                                match win_audio::WasapiPlayer::open_for_device(desired.as_deref()) {
                                    Ok(pl) => {
                                        diag_log(format!("WASAPI_OPEN uplink dev={}", desired.as_deref().unwrap_or("default")));
                                        player = Some(pl);
                                    }
                                    Err(e) => {
                                        diag_log(format!("WASAPI_OPEN_ERR uplink err={e}"));
                                        std::thread::sleep(Duration::from_millis(20));
                                    }
                                }
                            }
                            if let Some(pl) = player.as_mut() {
                                pl.sync_output_device(desired.as_deref());
                                let target_g = if hub.uplink_muted.load(Ordering::Acquire) {
                                    0.0
                                } else {
                                    hub.uplink_gain_pct.load(Ordering::Acquire) as f32 / 100.0
                                };
                                gain_ramp.apply_stereo_frame(&mut pcm_out_f32, target_g);
                                sound_fx.process_stereo_frame(
                                    &mut pcm_out_f32,
                                    hub.channel_role.load(Ordering::Acquire),
                                    hub.eq_preset.load(Ordering::Acquire),
                                );
                                out_stage.process_stereo_frame(&mut pcm_out_f32);
                                hub.feed_quality_probe_f32(&pcm_out_f32, "uplink_rx");
                                drift_comp.update_error_ms(ring_ms as f32, eff_ms as f32);
                                drift_comp.process_frame(&pcm_out_f32, &mut drift_out);
                                let wt0 = Instant::now();
                                let res = pl.write_f32(&drift_out);
                                let wt_ms = wt0.elapsed().as_millis();
                                if wt_ms > write_max_ms { write_max_ms = wt_ms; }
                                if wt_ms > 18 {
                                    diag_log(format!("WASAPI_SLOW uplink write={wt_ms}ms pad={}ms", pl.current_padding_ms()));
                                }
                                if let Err(code) = res {
                                    if win_audio::WasapiPlayer::is_device_invalidated(code) {
                                        diag_log("WASAPI_INVALIDATED uplink reopen");
                                        let _ = pl.reopen_for(desired.as_deref());
                                    } else {
                                        diag_log(format!("WASAPI_WRITE_ERR uplink code=0x{:08x}", code as u32));
                                        std::thread::sleep(Duration::from_millis(4));
                                    }
                                }
                            }
                        } else {
                            empty_waits += 1;
                            if empty_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(600) {
                                if player.take().is_some() {
                                    diag_log("WASAPI_IDLE_CLOSE uplink");
                                }
                            }
                            let stale = hub
                                .uplink_last_pkt
                                .lock()
                                .ok()
                                .and_then(|g| *g)
                                .is_some_and(|t| t.elapsed() > Duration::from_secs(12));
                            if stale {
                                diag_log("UPLINK_EXPIRE stale>12s");
                                hub.stop_uplink();
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        if stat_at.elapsed() >= Duration::from_secs(1) {
                            let pad_ms = player.as_ref().map_or(0, |p| p.current_padding_ms());
                            diag_log(format!(
                                "[UPLINK] played={frames_played} ring={ring_ms}ms eff={eff_ms}ms jit={jit_ms:.1}ms lost={lost} late={late} trim={trim} pad={pad_ms}ms empty={empty_waits} wmax={write_max_ms}ms"
                            ));
                            frames_played = 0;
                            empty_waits = 0;
                            write_max_ms = 0;
                            stat_at = Instant::now();
                        }
                    }
                    diag_log("UPLINK_PLAY stop");
                    hub.uplink_play_running.store(false, Ordering::Release);
                });
        }
        #[cfg(not(windows))]
        {
            let _ = &self.uplink_play_running;
        }
    }

    fn ensure_capture_thread(self: &Arc<Self>) {
        if cfg!(test) {
            return;
        }
        #[cfg(windows)]
        {
            if self
                .capture_thread_running
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let hub = Arc::clone(self);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-loopback".into())
                .spawn(move || {
                    win_audio::run_loopback_thread(Arc::clone(&hub));
                    hub.capturing.store(false, Ordering::Release);
                    hub.capture_thread_running.store(false, Ordering::Release);
                    hub.notify_repaint();
                });
        }
        #[cfg(not(windows))]
        {
            let _ = &self.capture_thread_running;
        }
    }
}

#[cfg(windows)]
fn emit_simultaneous_mseq_sequence(hub: &Arc<AudioHub>) {
    struct SendMuteGuard {
        hub: Arc<AudioHub>,
        prior: bool,
    }
    impl Drop for SendMuteGuard {
        fn drop(&mut self) {
            self.hub.send_muted.store(self.prior, Ordering::Release);
            self.hub.cal_probe_suppress.store(false, Ordering::Release);
        }
    }
    let prior_mute = hub.send_muted.swap(false, Ordering::AcqRel);
    hub.cal_probe_suppress.store(false, Ordering::Release);
    let mut restored_ep_vol: Option<(win_audio::AutoAlignMuteRestore,)> = None;
    if let Ok(r) = win_audio::temp_unmute_default_render() {
        restored_ep_vol = r.map(|x| (x,));
    }
    if prior_mute || restored_ep_vol.is_some() {
        std::thread::sleep(Duration::from_millis(110));
    }
    let _guard = SendMuteGuard { hub: Arc::clone(hub), prior: prior_mute };
    let _ep_guard = restored_ep_vol;

    let pulse = acoustic_align::generate_mseq_pulse();
    let mut player = win_audio::WasapiPlayer::open_for_device(None).ok();
    let mut frame = [0.0f32; FRAME_I16_COUNT];
    // 同步通过 PC 正常默认输出播放 5 轮 M-Sequence（不屏蔽回环，两端经过真实硬件+网络同步发声）
    for _p in 0..acoustic_align::MSEQ_PULSES {
        if hub.stop_all.load(Ordering::Acquire) {
            break;
        }
        let mut idx = 0usize;
        while idx < acoustic_align::MSEQ_PERIOD_SAMPLES && !hub.stop_all.load(Ordering::Acquire) {
            frame.fill(0.0);
            for i in 0..FRAME_SAMPLES {
                let s_idx = idx + i;
                let v = if s_idx < pulse.len() { pulse[s_idx] } else { 0.0 };
                frame[i * 2] = v;
                frame[i * 2 + 1] = v;
            }
            if let Some(pl) = player.as_mut() {
                while pl.is_pad_full_ms(30) && !hub.stop_all.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let _ = pl.write_f32(&frame);
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
            idx += FRAME_SAMPLES;
        }
    }
    std::thread::sleep(Duration::from_millis(120));
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct PeerAudioRecvStatus {
    pub active: bool,
    pub peer_id: String,
    pub peer_name: String,
    pub codec: String,
    pub transport: String,
    pub rtt_ms: f32,
    pub buffered_ms: u16,
    pub drift_ms: f32,
    pub fec_recovered: u64,
    pub clock_synced: bool,
    pub clock_offset_us: i64,
    pub last_error: String,
}

pub struct PcAudioReceiver {
    stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    local_offset_ms: Arc<AtomicI16>,
    gain_pct: Arc<AtomicU16>,
    muted: Arc<AtomicBool>,
    channel_role: Arc<AtomicU8>,
    eq_preset: Arc<AtomicU8>,
    output_device_id: Arc<Mutex<Option<String>>>,
    status: Arc<Mutex<PeerAudioRecvStatus>>,
}

impl PcAudioReceiver {
    pub fn new(initial_offset_ms: i16) -> Arc<Self> {
        Arc::new(Self {
            stop_flag: Mutex::new(None),
            local_offset_ms: Arc::new(AtomicI16::new(initial_offset_ms.clamp(-200, 500))),
            gain_pct: Arc::new(AtomicU16::new(100)),
            muted: Arc::new(AtomicBool::new(false)),
            channel_role: Arc::new(AtomicU8::new(ROLE_STEREO)),
            eq_preset: Arc::new(AtomicU8::new(EQ_FLAT)),
            output_device_id: Arc::new(Mutex::new(None)),
            status: Arc::new(Mutex::new(PeerAudioRecvStatus::default())),
        })
    }

    pub fn set_sound_fx(&self, role: u8, eq_preset: u8) {
        self.channel_role.store(role.min(ROLE_MAX), Ordering::Release);
        self.eq_preset.store(eq_preset.min(EQ_NIGHT), Ordering::Release);
    }

    pub fn set_output_device_id(&self, id: &str) {
        if let Ok(mut g) = self.output_device_id.lock() {
            let trimmed = id.trim();
            *g = if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) };
        }
    }

    pub fn set_local_offset_ms(&self, ms: i16) {
        self.local_offset_ms.store(ms.clamp(-200, 500), Ordering::Release);
    }

    pub fn set_volume(&self, gain_pct: u16, muted: bool) {
        self.gain_pct.store(gain_pct.min(150), Ordering::Release);
        self.muted.store(muted, Ordering::Release);
    }

    pub fn volume(&self) -> (u16, bool) {
        (
            self.gain_pct.load(Ordering::Acquire),
            self.muted.load(Ordering::Acquire),
        )
    }

    pub fn status(&self) -> PeerAudioRecvStatus {
        self.status.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn leave(&self) {
        if let Ok(mut g) = self.stop_flag.lock() {
            if let Some(flag) = g.take() {
                flag.store(true, Ordering::Release);
            }
        }
        if let Ok(mut s) = self.status.lock() {
            s.active = false;
        }
        super::clear_synced_remote_media();
    }

    pub fn join_peer(
        &self,
        local_id: String,
        peer_id: String,
        peer_name: String,
        addr: String,
        psk: [u8; 32],
        codec: u8,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.leave();
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut g) = self.stop_flag.lock() {
            *g = Some(Arc::clone(&stop));
        }
        let codec_name_s = codec_name(codec);
        if let Ok(mut s) = self.status.lock() {
            *s = PeerAudioRecvStatus {
                active: true,
                peer_id: peer_id.clone(),
                peer_name: peer_name.clone(),
                codec: codec_name_s.to_owned(),
                transport: "udp".to_owned(),
                rtt_ms: 0.0,
                buffered_ms: 0,
                drift_ms: 0.0,
                fec_recovered: 0,
                clock_synced: false,
                clock_offset_us: 0,
                last_error: String::new(),
            };
        }
        repaint();

        let status_rx = Arc::clone(&self.status);
        let ring = Arc::new(Mutex::new(AudioJitterRing::new(DEFAULT_SYNC_DELAY_MS)));
        let ring_play = Arc::clone(&ring);
        let stop_play = Arc::clone(&stop);
        let off_play = Arc::clone(&self.local_offset_ms);
        let off_rx = Arc::clone(&self.local_offset_ms);
        let gain_play = Arc::clone(&self.gain_pct);
        let gain_rx = Arc::clone(&self.gain_pct);
        let mute_play = Arc::clone(&self.muted);
        let mute_rx = Arc::clone(&self.muted);
        let role_play = Arc::clone(&self.channel_role);
        let role_rx = Arc::clone(&self.channel_role);
        let eq_play = Arc::clone(&self.eq_preset);
        let eq_rx = Arc::clone(&self.eq_preset);
        let status_play = Arc::clone(&self.status);
        let out_dev_play = Arc::clone(&self.output_device_id);
        let repaint_play = Arc::clone(&repaint);

        // 歌曲信息同步轮询线程（PC → PC）：每 1.5s 拉取远端曲目，封面仅在 cover_hash 变化时下载
        if !cfg!(test) {
            let stop_media = Arc::clone(&stop);
            let local_id_m = local_id.clone();
            let addr_m = addr.clone();
            let repaint_m = Arc::clone(&repaint);
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-media-sync".into())
                .spawn(move || {
                    let agent = super::protocol::lan_http_agent(Duration::from_secs(3));
                    let mut last_hash = String::new();
                    while !stop_media.load(Ordering::Acquire) {
                        let nonce_b64 = base64::Engine::encode(
                            &base64::engine::general_purpose::STANDARD,
                            super::protocol::random_bytes::<12>(),
                        );
                        let sig = super::protocol::compute_peer_audio_sig(&psk, &local_id_m, &nonce_b64);
                        let url = format!(
                            "http://{addr_m}/api/peer/audio/media?cover_hash={}",
                            encode_query_value(&last_hash)
                        );
                        if let Ok(resp) = agent
                            .get(&url)
                            .set("X-Aura-Peer", &local_id_m)
                            .set("X-Aura-Auth-Nonce", &nonce_b64)
                            .set("X-Aura-Auth-Sig", &sig)
                            .call()
                        {
                            if let Ok(raw) = resp.into_string() {
                                if let Ok(info) = serde_json::from_str::<super::SyncedSongInfo>(&raw) {
                                    if !info.title.trim().is_empty() {
                                        last_hash = info.cover_hash.clone();
                                        super::update_synced_remote_media(info);
                                        repaint_m();
                                    } else {
                                        last_hash.clear();
                                        super::clear_synced_remote_media();
                                    }
                                }
                            }
                        }
                        for _ in 0..15 {
                            if stop_media.load(Ordering::Acquire) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                    super::clear_synced_remote_media();
                });
        }

        // 播放线程：严格按 WASAPI 硬件缓冲时钟自然配速，跟随 Windows 默认输出 eConsole 或用户指定设备
        let _ = std::thread::Builder::new()
            .name("auralsle-audio-peer-play".into())
            .spawn(move || {
                win_rtprio::boost_audio_thread();
                // 由 WASAPI 硬件缓冲时钟自然配速，消除与墙钟双重争抢造成的周期顿挫
                let mut player: Option<win_audio::WasapiPlayer> = None;
                let mut empty_since: Option<Instant> = None;
                let mut pcm_out_f32 = [0.0f32; FRAME_I16_COUNT];
                let mut drift_out = Vec::with_capacity(FRAME_I16_COUNT + 8);
                let mut gain_ramp = GainRampF32::default();
                let mut sound_fx = SoundProcessorF32::default();
                let mut out_stage = OutputStageF32::default();
                let mut drift_comp = DriftCompensator::default();
                let mut last_off = off_play.load(Ordering::Acquire);
                let mut stat_at = Instant::now();
                let mut frames_played = 0u32;
                let mut empty_waits = 0u32;
                let mut write_max_ms = 0u128;
                while !stop_play.load(Ordering::Acquire) {
                    let desired = out_dev_play.lock().ok().and_then(|g| g.clone());
                    let cur_off = off_play.load(Ordering::Acquire);
                    if cur_off != last_off {
                        last_off = cur_off;
                        if let Ok(mut r) = ring_play.lock() {
                            let base = (DEFAULT_SYNC_DELAY_MS as i16 + cur_off).clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
                            r.set_base_target_ms(base);
                        }
                    }
                    if let Some(pl) = player.as_ref() {
                        if pl.is_pad_full_ms(22) {
                            std::thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                    }
                    let hw_headroom = player.as_ref().is_some_and(|p| p.has_headroom_ms(10));
                    let (has_frame, buf_ms, eff_ms, jit_ms, lost, late, trim) = ring_play
                        .lock()
                        .ok()
                        .map(|mut r| {
                            (
                                r.pop_f32_with_headroom(&mut pcm_out_f32, hw_headroom),
                                r.buffered_ms(),
                                r.effective_target_ms(),
                                r.jitter_ms(),
                                r.lost,
                                r.late,
                                r.trimmed,
                            )
                        })
                        .unwrap_or((false, 0, 0, 0.0, 0, 0, 0));
                    if has_frame {
                        empty_since = None;
                        frames_played += 1;
                        if let Ok(mut st) = status_play.lock() {
                            st.buffered_ms = buf_ms;
                        }
                        if player.is_none() {
                            match win_audio::WasapiPlayer::open_for_device(desired.as_deref()) {
                                Ok(pl) => {
                                    diag_log(format!("WASAPI_OPEN peer_rx dev={}", desired.as_deref().unwrap_or("default")));
                                    player = Some(pl);
                                }
                                Err(e) => {
                                    diag_log(format!("WASAPI_OPEN_ERR peer_rx err={e}"));
                                    std::thread::sleep(Duration::from_millis(20));
                                }
                            }
                        }
                        if let Some(pl) = player.as_mut() {
                            pl.sync_output_device(desired.as_deref());
                            let target_g = if mute_play.load(Ordering::Acquire) {
                                0.0
                            } else {
                                gain_play.load(Ordering::Acquire) as f32 / 100.0
                            };
                            gain_ramp.apply_stereo_frame(&mut pcm_out_f32, target_g);
                            sound_fx.process_stereo_frame(
                                &mut pcm_out_f32,
                                role_play.load(Ordering::Acquire),
                                eq_play.load(Ordering::Acquire),
                            );
                            out_stage.process_stereo_frame(&mut pcm_out_f32);
                            if !cfg!(test) {
                                crate::lan_share::audio_probe_feed_if_active(&pcm_out_f32, "peer_rx");
                            }
                            drift_comp.update_error_ms(buf_ms as f32, eff_ms as f32);
                            drift_comp.process_frame(&pcm_out_f32, &mut drift_out);
                            let wt0 = Instant::now();
                            let res = pl.write_f32(&drift_out);
                            let wt_ms = wt0.elapsed().as_millis();
                            if wt_ms > write_max_ms { write_max_ms = wt_ms; }
                            if wt_ms > 18 {
                                diag_log(format!("WASAPI_SLOW peer_rx write={wt_ms}ms pad={}ms", pl.current_padding_ms()));
                            }
                            if let Err(code) = res {
                                if win_audio::WasapiPlayer::is_device_invalidated(code) {
                                    diag_log("WASAPI_INVALIDATED peer_rx reopen");
                                    let _ = pl.reopen_for(desired.as_deref());
                                } else {
                                    diag_log(format!("WASAPI_WRITE_ERR peer_rx code=0x{:08x}", code as u32));
                                    std::thread::sleep(Duration::from_millis(4));
                                }
                            }
                        }
                    } else {
                        empty_waits += 1;
                        if empty_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(600) {
                            if player.take().is_some() {
                                diag_log("WASAPI_IDLE_CLOSE peer_rx");
                            }
                        }
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    if stat_at.elapsed() >= Duration::from_secs(1) {
                        let (pname, tr, rtt) = status_play.lock().ok().map(|s| (s.peer_name.clone(), s.transport.clone(), s.rtt_ms)).unwrap_or_default();
                        let pad_ms = player.as_ref().map_or(0, |p| p.current_padding_ms());
                        diag_log(format!(
                            "[PEER_RX] peer={pname} tr={tr} played={frames_played} ring={buf_ms}ms eff={eff_ms}ms rtt={rtt:.1}ms jit={jit_ms:.1}ms lost={lost} late={late} trim={trim} pad={pad_ms}ms empty={empty_waits} wmax={write_max_ms}ms"
                        ));
                        frames_played = 0;
                        empty_waits = 0;
                        write_max_ms = 0;
                        stat_at = Instant::now();
                    }
                }
                if let Ok(mut st) = status_play.lock() {
                    st.active = false;
                }
                repaint_play();
            });

        // 接收线程：优先 UDP（/api/peer/audio/join），1.2s 内无响应自动降级 TCP
        let codec_q = codec_name_s.to_owned();
        let peer_name_log = peer_name.clone();
        let _ = std::thread::Builder::new()
            .name("auralsle-audio-peer-rx".into())
            .spawn(move || {
                win_rtprio::boost_audio_thread();
                diag_log(format!("PEER_JOIN_START peer={peer_name_log} addr={addr} codec={codec_q}"));
                let agent = super::protocol::lan_http_agent(Duration::from_secs(3));
                while !stop.load(Ordering::Acquire) {
                    let nonce_b64 = base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        super::protocol::random_bytes::<12>(),
                    );
                    let sig = super::protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
                    let join_url = format!("http://{addr}/api/peer/audio/join");
                    let join_res = agent
                        .post(&join_url)
                        .set("X-Aura-Peer", &local_id)
                        .set("X-Aura-Auth-Nonce", &nonce_b64)
                        .set("X-Aura-Auth-Sig", &sig)
                        .set("Content-Type", "application/json")
                        .send_string(&serde_json::json!({ "codec": codec_q, "direct": true }).to_string());

                    match join_res {
                        Ok(resp) => {
                            if let Ok(v) = resp.into_string().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|_| std::io::Error::other("bad json"))) {
                                let sid = v.get("session_id").and_then(|x| x.as_u64()).unwrap_or(0);
                                let uport = v.get("udp_port").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
                                let target_ms = v.get("target_ms").and_then(|x| x.as_u64()).unwrap_or(DEFAULT_SYNC_DELAY_MS as u64) as u16;
                                if sid > 0 && uport > 0 {
                                    if let Ok(mut r) = ring.lock() {
                                        r.reset();
                                        r.set_base_target_ms(target_ms);
                                    }
                                    if let Ok(mut st) = status_rx.lock() {
                                        st.transport = "udp".to_owned();
                                        st.last_error.clear();
                                    }
                                    repaint();
                                    let peer_ip = addr.split(':').next().unwrap_or(&addr);
                                    if let Ok(remote_addr) = format!("{peer_ip}:{uport}").parse::<SocketAddr>() {
                                        let got_udp = run_peer_udp_rx(
                                            remote_addr,
                                            sid,
                                            psk,
                                            codec,
                                            origin_id_of(&local_id),
                                            &stop,
                                            &ring,
                                            &status_rx,
                                            &gain_rx,
                                            &mute_rx,
                                            &off_rx,
                                            &role_rx,
                                            &eq_rx,
                                            &repaint,
                                        );
                                        if got_udp || stop.load(Ordering::Acquire) {
                                            continue;
                                        }
                                    }
                                } else {
                                    diag_log(format!("PEER_JOIN_ERR peer={peer_name_log} addr={addr} err=bad_join_payload"));
                                }
                            }
                        }
                        Err(e) => {
                            diag_log(format!("PEER_JOIN_ERR peer={peer_name_log} addr={addr} err={e}"));
                        }
                    }

                    // TCP 自动兜底
                    if !stop.load(Ordering::Acquire) {
                        if let Ok(mut st) = status_rx.lock() {
                            st.transport = "tcp".to_owned();
                        }
                        repaint();
                        run_peer_tcp_fallback(&local_id, &addr, psk, &codec_q, &stop, &ring, &status_rx, &repaint);
                    }
                    if !stop.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(900));
                    }
                }
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn run_peer_udp_rx(
    remote: SocketAddr,
    sid: u64,
    psk: [u8; 32],
    codec: u8,
    local_origin: u32,
    stop: &Arc<AtomicBool>,
    ring: &Arc<Mutex<AudioJitterRing>>,
    status: &Arc<Mutex<PeerAudioRecvStatus>>,
    gain_pct: &Arc<AtomicU16>,
    muted: &Arc<AtomicBool>,
    local_offset_ms: &Arc<AtomicI16>,
    channel_role: &Arc<AtomicU8>,
    eq_preset: &Arc<AtomicU8>,
    repaint: &Arc<dyn Fn() + Send + Sync>,
) -> bool {
    let Ok(sock) = UdpSocket::bind(("0.0.0.0", 0)) else { return false };
    win_rtprio::tune_udp_socket_buffers(&sock, 1024 * 1024);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let mut pkt = Vec::with_capacity(128);
    let mut rx_buf = [0u8; MAX_UDP_PACKET_BYTES];
    let mut dec_f32 = Vec::with_capacity(FRAME_I16_COUNT);
    let mut fec_dec = FecDecoder::default();
    let mut clock_sync = ClockSyncEstimator::default();
    let mut got_any = false;
    let start = Instant::now();
    let mut last_hello = Instant::now() - Duration::from_secs(1);
    let mut last_stats = Instant::now();
    let mut ping_seq = 1u32;
    let mut rtt_ms = 0.0f32;
    let mut last_pkt_at = Instant::now();

    while !stop.load(Ordering::Acquire) {
        if !got_any && start.elapsed() > Duration::from_millis(1200) {
            return false;
        }
        if got_any && last_pkt_at.elapsed() > Duration::from_secs(5) {
            return true;
        }
        if !got_any && last_hello.elapsed() >= Duration::from_millis(220) {
            last_hello = Instant::now();
            let h = UdpAudioHeader {
                ptype: PTYPE_HELLO, flags: 0, codec, target_ms: 0,
                seq: 0, session_id: sid, origin_id: 0, payload_len: 0,
            };
            if pack_udp_packet(h, &[], None, &mut pkt).is_ok() {
                let _ = sock.send_to(&pkt, remote);
            }
        } else if got_any && last_stats.elapsed() >= Duration::from_millis(1000) {
            last_stats = Instant::now();
            let (buf_ms, j_ms, loss) = ring.lock().ok().map(|r| (r.buffered_ms(), r.jitter_ms(), r.lost)).unwrap_or((0, 0.0, 0));
            let body = serde_json::json!({ "rtt_ms": rtt_ms, "buf_ms": buf_ms, "jitter_ms": j_ms, "loss": loss }).to_string();
            let hs = UdpAudioHeader {
                ptype: PTYPE_STATS, flags: 0, codec, target_ms: 0,
                seq: ping_seq, session_id: sid, origin_id: 0, payload_len: body.len() as u16,
            };
            if pack_udp_packet(hs, body.as_bytes(), None, &mut pkt).is_ok() {
                let _ = sock.send_to(&pkt, remote);
            }
            let ps = ping_seq;
            ping_seq = ping_seq.wrapping_add(1);
            let t0_us = start.elapsed().as_micros() as u64;
            let ping_pay = pack_ping_payload(t0_us, buf_ms as u32, 0);
            let hp = UdpAudioHeader {
                ptype: PTYPE_PING, flags: 0, codec, target_ms: 0,
                seq: ps, session_id: sid, origin_id: 0, payload_len: ping_pay.len() as u16,
            };
            if pack_udp_packet(hp, &ping_pay, None, &mut pkt).is_ok() {
                let _ = sock.send_to(&pkt, remote);
            }
        }

        let Ok((n, _)) = sock.recv_from(&mut rx_buf) else { continue };
        let Some((hdr, payload)) = unpack_udp_header(&rx_buf[..n]) else { continue };
        if hdr.session_id != sid { continue; }
        last_pkt_at = Instant::now();
        match hdr.ptype {
            PTYPE_PONG => {
                got_any = true;
                let t2_us = start.elapsed().as_micros() as u64;
                if let Some((echo_t0, t1_host, host_seq, grp_ms, host_seq_ts_us)) = unpack_pong_payload(payload) {
                    clock_sync.record(echo_t0, t1_host, t2_us);
                    rtt_ms = clock_sync.rtt_ms();
                    let cur_off = local_offset_ms.load(Ordering::Acquire);
                    let (read_seq, _buf_ms) = ring.lock().ok().map(|r| (r.read_seq, r.buffered_ms())).unwrap_or((host_seq, 0));
                    let host_now_us = t2_us as i64 + clock_sync.median_offset_us();
                    let seq_age_us = (host_now_us - host_seq_ts_us as i64).clamp(0, 500_000);
                    let expected_host_seq = host_seq as f64 + (seq_age_us as f64 / 10_000.0);
                    let skew_ms = (expected_host_seq - read_seq as f64) * 10.0 - grp_ms as f64 - cur_off as f64;
                    if clock_sync.synced() && grp_ms >= MIN_SYNC_DELAY_MS && grp_ms <= MAX_SYNC_DELAY_MS {
                        let target = (grp_ms as i16 + cur_off).clamp(MIN_SYNC_DELAY_MS as i16, MAX_SYNC_DELAY_MS as i16) as u16;
                        if let Ok(mut r) = ring.lock() {
                            if skew_ms.abs() > 6.0 {
                                r.set_base_target_ms(target);
                            }
                        }
                    }
                    if let Ok(mut st) = status.lock() {
                        st.rtt_ms = rtt_ms;
                        st.drift_ms = skew_ms.clamp(-999.0, 999.0) as f32;
                        st.clock_synced = clock_sync.synced();
                        st.clock_offset_us = clock_sync.median_offset_us();
                        st.fec_recovered = fec_dec.recovered_count;
                    }
                    repaint();
                }
            }
            PTYPE_AUDIO => {
                if local_origin != 0 && hdr.origin_id != 0 && hdr.origin_id == local_origin {
                    continue;
                }
                got_any = true;
                let ok = if (hdr.flags & FLAG_SILENT) != 0 {
                    dec_f32.clear();
                    dec_f32.resize(FRAME_I16_COUNT, 0.0);
                    true
                } else {
                    let plain_opt = if (hdr.flags & FLAG_ENCRYPTED) != 0 {
                        decrypt_udp_payload(&rx_buf[..n], &hdr, payload, &psk).ok()
                    } else {
                        Some(payload.to_vec())
                    };
                    if let Some(plain) = plain_opt {
                        if let Some((rec_seq, rec_codec, rec_pay)) = fec_dec.on_data_packet(hdr.seq, hdr.codec, &plain) {
                            let mut rec_f32 = Vec::with_capacity(FRAME_I16_COUNT);
                            if decode_payload_to_f32(rec_codec, &rec_pay, &mut rec_f32).is_ok() {
                                if let Ok(mut r) = ring.lock() {
                                    r.push_f32(rec_seq, &rec_f32);
                                }
                            }
                        }
                        decode_payload_to_f32(hdr.codec, &plain, &mut dec_f32).is_ok()
                    } else {
                        false
                    }
                };
                if ok {
                    if let Ok(mut r) = ring.lock() {
                        r.push_f32(hdr.seq, &dec_f32);
                    }
                }
            }
            PTYPE_FEC => {
                if local_origin != 0 && hdr.origin_id != 0 && hdr.origin_id == local_origin {
                    continue;
                }
                let plain_opt = if (hdr.flags & FLAG_ENCRYPTED) != 0 {
                    decrypt_udp_payload(&rx_buf[..n], &hdr, payload, &psk).ok()
                } else {
                    Some(payload.to_vec())
                };
                if let Some(plain) = plain_opt {
                    if let Some((rec_seq, rec_codec, rec_pay)) = fec_dec.on_fec_packet(hdr.seq, hdr.codec, &plain) {
                        if decode_payload_to_f32(rec_codec, &rec_pay, &mut dec_f32).is_ok() {
                            if let Ok(mut r) = ring.lock() {
                                r.push_f32(rec_seq, &dec_f32);
                            }
                        }
                        if let Ok(mut st) = status.lock() {
                            st.fec_recovered = fec_dec.recovered_count;
                        }
                    }
                }
            }
            PTYPE_CTRL => {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(payload) {
                    if let Some(g) = v.get("gain_pct").and_then(|x| x.as_u64()) {
                        gain_pct.store((g as u16).min(150), Ordering::Release);
                    }
                    if let Some(m) = v.get("muted").and_then(|x| x.as_bool()) {
                        muted.store(m, Ordering::Release);
                    }
                    if let Some(o) = v.get("offset_ms").and_then(|x| x.as_i64()) {
                        local_offset_ms.store((o as i16).clamp(-200, 500), Ordering::Release);
                    }
                    if let Some(role) = v.get("role").and_then(|x| x.as_u64()) {
                        channel_role.store((role as u8).min(ROLE_MAX), Ordering::Release);
                    }
                    if let Some(eq) = v.get("eq_preset").and_then(|x| x.as_u64()) {
                        eq_preset.store((eq as u8).min(EQ_NIGHT), Ordering::Release);
                    }
                    repaint();
                }
            }
            PTYPE_BYE => {
                diag_log("PEER_RX server_bye -> stop");
                stop.store(true, Ordering::Release);
                if let Ok(mut st) = status.lock() {
                    st.active = false;
                }
                repaint();
                return true;
            }
            _ => {}
        }
    }

    let bye = UdpAudioHeader {
        ptype: PTYPE_BYE, flags: 0, codec, target_ms: 0,
        seq: 0, session_id: sid, origin_id: 0, payload_len: 0,
    };
    if pack_udp_packet(bye, &[], None, &mut pkt).is_ok() {
        let _ = sock.send_to(&pkt, remote);
    }
    got_any
}

fn run_peer_tcp_fallback(
    local_id: &str,
    addr: &str,
    psk: [u8; 32],
    codec_q: &str,
    stop: &Arc<AtomicBool>,
    ring: &Arc<Mutex<AudioJitterRing>>,
    status: &Arc<Mutex<PeerAudioRecvStatus>>,
    repaint: &Arc<dyn Fn() + Send + Sync>,
) {
    use std::io::{BufRead, BufReader, Write};
    let Ok(sock_addr) = addr.parse::<SocketAddr>() else { return };
    let Ok(mut tcp) = std::net::TcpStream::connect_timeout(&sock_addr, Duration::from_secs(3)) else {
        return;
    };
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
    let nonce_b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        super::protocol::random_bytes::<12>(),
    );
    let sig = super::protocol::compute_peer_audio_sig(&psk, local_id, &nonce_b64);
    let req = format!(
        "GET /api/peer/audio/stream?codec={codec_q} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         X-Aura-Peer: {local_id}\r\n\
         X-Aura-Auth-Nonce: {nonce_b64}\r\n\
         X-Aura-Auth-Sig: {sig}\r\n\
         X-Aura-Accept-Enc: aes-256-gcm-chunked-v1\r\n\
         Connection: close\r\n\r\n"
    );
    if tcp.write_all(req.as_bytes()).is_err() || tcp.flush().is_err() {
        return;
    }
    let mut reader = BufReader::new(tcp);
    let mut status_line = String::new();
    if reader.read_line(&mut status_line).is_err() || !status_line.contains(" 200 ") {
        return;
    }
    let mut base_nonce_opt: Option<[u8; 12]> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("x-aura-nonce") {
                if let Ok(raw) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, v.trim()) {
                    if let Ok(arr) = <[u8; 12]>::try_from(raw) {
                        base_nonce_opt = Some(arr);
                    }
                }
            }
        }
    }
    let Some(base_nonce) = base_nonce_opt else { return };
    if let Ok(mut st) = status.lock() {
        st.last_error.clear();
    }
    repaint();
    let mut dec_f32 = Vec::with_capacity(FRAME_I16_COUNT);
    let mut idx = 0u64;
    while !stop.load(Ordering::Acquire) {
        let plain = match super::protocol::read_encrypted_chunk(
            &psk, &base_nonce, idx, b"peer-audio-stream", &mut reader, PCM_F32_FRAME_BYTES + HEADER_BYTES + 128,
        ) {
            Ok(Some(p)) => p,
            _ => break,
        };
        idx += 1;
        if plain.len() == 1 && plain[0] == 0 {
            continue;
        }
        let Ok((hdr, pay)) = unpack_audio_frame(&plain) else { continue };
        if (hdr.flags & FLAG_SILENT) != 0 {
            dec_f32.clear();
            dec_f32.resize(FRAME_I16_COUNT, 0.0);
        } else if decode_payload_to_f32(hdr.codec, pay, &mut dec_f32).is_err() {
            continue;
        }
        if let Ok(mut r) = ring.lock() {
            r.push_f32(hdr.seq, &dec_f32);
        }
    }
}

#[cfg(windows)]
pub mod win_audio {
    use super::*;
    use std::ptr;
    use windows::core::PCWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eMultimedia, eRender, AudioCategory_Media, AudioClientProperties,
        AudioSessionStateActive, AudioSessionStateInactive, IAudioCaptureClient, IAudioClient,
        IAudioClient2, IAudioRenderClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
        IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDCLNT_STREAMOPTIONS_NONE, DEVICE_STATE_ACTIVE,
        WAVEFORMATEX,
    };
    use windows::core::Interface;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows::Win32::System::Com::STGM_READ;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    // thread priority handled by win_rtprio::boost_audio_thread

    const AUDCLNT_E_DEVICE_INVALIDATED_I32: i32 = 0x8889_0004_u32 as i32;
    const AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED_I32: i32 = 0x8889_0019_u32 as i32;
    const AUDCLNT_STREAMFLAGS_NOPERSIST_U32: u32 = 0x0008_0000;
    const WAVE_FORMAT_PCM_TAG: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

    unsafe fn mm_device_id(dev: &IMMDevice) -> Option<String> {
        let pw = dev.GetId().ok()?;
        let s = pw.to_string().ok();
        CoTaskMemFree(Some(pw.as_ptr() as *const _));
        s.filter(|x| !x.is_empty())
    }

    unsafe fn mm_device_friendly_name(dev: &IMMDevice) -> Option<String> {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let txt = prop.to_string();
        let trimmed = txt.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    unsafe fn get_default_render_device(enumerator: &IMMDeviceEnumerator) -> windows::core::Result<IMMDevice> {
        enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))
    }

    pub fn default_render_device_id() -> Option<String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let dev = get_default_render_device(&enumerator).ok()?;
            mm_device_id(&dev)
        }
    }

    pub fn cached_default_render_device_id() -> Option<String> {
        static CACHE: OnceLock<Arc<Mutex<Option<String>>>> = OnceLock::new();
        let slot = CACHE.get_or_init(|| {
            let initial = default_render_device_id();
            let arc = Arc::new(Mutex::new(initial));
            if !cfg!(test) {
                let bg = Arc::clone(&arc);
                let _ = std::thread::Builder::new()
                    .name("auralsle-audio-dev-watch".into())
                    .spawn(move || unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        let mut enumerator: Option<IMMDeviceEnumerator> =
                            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
                        loop {
                            std::thread::sleep(Duration::from_millis(800));
                            if enumerator.is_none() {
                                enumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
                            }
                            let id = enumerator
                                .as_ref()
                                .and_then(|e| get_default_render_device(e).ok())
                                .and_then(|d| mm_device_id(&d));
                            if let Ok(mut g) = bg.lock() {
                                *g = id;
                            }
                        }
                    });
            }
            arc
        });
        slot.lock().ok().and_then(|g| g.clone())
    }

    pub fn list_output_devices() -> Vec<AudioOutputDevice> {
        let mut out = Vec::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return out;
            };
            let def_id = get_default_render_device(&enumerator)
                .ok()
                .and_then(|d| mm_device_id(&d));
            let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return out;
            };
            let count = coll.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = coll.Item(i) else { continue };
                let Some(id) = mm_device_id(&dev) else { continue };
                let name = mm_device_friendly_name(&dev).unwrap_or_else(|| id.clone());
                let is_default = def_id.as_deref() == Some(id.as_str());
                out.push(AudioOutputDevice { id, name, is_default });
            }
        }
        out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
        out
    }

    fn friendly_app_name(stem: &str) -> String {
        let low = stem.trim().to_ascii_lowercase();
        let mapped = match low.as_str() {
            "cloudmusic" => "网易云音乐",
            "qqmusic" => "QQ音乐",
            "sodamusic" => "汽水音乐",
            "kugou" => "酷狗音乐",
            "kwmusic" => "酷我音乐",
            "bodian_pc" => "波点音乐",
            "spotify" => "Spotify",
            "bilibili" => "哔哩哔哩",
            "chrome" => "Chrome",
            "msedge" => "Edge",
            "firefox" => "Firefox",
            "potplayermini64" | "potplayermini" | "potplayer" => "PotPlayer",
            "vlc" => "VLC",
            "foobar2000" => "foobar2000",
            "wechat" | "weixin" => "微信",
            "qq" => "QQ",
            "discord" => "Discord",
            "telegram" => "Telegram",
            "obs64" => "OBS",
            _ => "",
        };
        if !mapped.is_empty() {
            mapped.to_owned()
        } else if stem.trim().is_empty() {
            "未知应用".to_owned()
        } else {
            stem.trim().to_owned()
        }
    }

    unsafe fn process_exe_name(pid: u32) -> String {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/']).next().unwrap_or(&full).to_owned()
    }

    /// 枚举当前在默认播放设备上处于 Active 状态的音频会话进程（按 App 采音入口）。
    pub fn list_active_audio_apps() -> Vec<AudioAppItem> {
        let mut out = Vec::new();
        let own_pid = std::process::id();
        let mut seen = std::collections::HashSet::new();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return out;
            };
            let Ok(dev) = get_default_render_device(&enumerator) else {
                return out;
            };
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
                dev.Activate(CLSCTX_ALL, None)
            else {
                return out;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                return out;
            };
            let count = session_enum.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(ctrl) = session_enum.GetSession(i) else { continue };
                if ctrl.GetState().ok() != Some(AudioSessionStateActive) {
                    continue;
                }
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                if ctrl2.IsSystemSoundsSession().0 == 0 {
                    continue;
                }
                let pid = ctrl2.GetProcessId().unwrap_or(0);
                if pid == 0 || pid == 4 || pid == own_pid || !seen.insert(pid) {
                    continue;
                }
                let exe = process_exe_name(pid);
                let stem = exe
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or(exe.as_str());
                let name = if stem.is_empty() {
                    format!("进程 {pid}")
                } else {
                    friendly_app_name(stem)
                };
                out.push(AudioAppItem { pid, name, exe });
            }
        }
        out.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.pid.cmp(&b.pid))
        });
        out
    }

    static PEAK_METER_VAL: AtomicU32 = AtomicU32::new(0);
    static PEAK_METER_WANT_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
    static PEAK_METER_STARTED: AtomicBool = AtomicBool::new(false);

    #[inline]
    fn peak_now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    /// 无锁零阻塞读取默认播放端瞬时电平：由单一后台线程复用 COM `IAudioMeterInformation` 每 40ms 采样，
    /// 彻底消除 UI 线程高频 CoCreateInstance/Activate 造成的音频与界面卡顿。
    pub fn sample_default_render_peak() -> f32 {
        if cfg!(test) {
            return 0.0;
        }
        PEAK_METER_WANT_UNTIL_MS.store(peak_now_ms().saturating_add(1500), Ordering::Release);
        if !PEAK_METER_STARTED.swap(true, Ordering::AcqRel) {
            let _ = std::thread::Builder::new()
                .name("auralsle-peak-meter".into())
                .spawn(|| unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let mut cached_enum: Option<IMMDeviceEnumerator> = None;
                    let mut cached_meter: Option<IAudioMeterInformation> = None;
                    let mut refresh_at = Instant::now() - Duration::from_secs(10);
                    loop {
                        if peak_now_ms() > PEAK_METER_WANT_UNTIL_MS.load(Ordering::Acquire) {
                            PEAK_METER_VAL.store(0.0f32.to_bits(), Ordering::Relaxed);
                            std::thread::sleep(Duration::from_millis(150));
                            continue;
                        }
                        if cached_enum.is_none() {
                            cached_enum = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
                        }
                        if cached_meter.is_none() || refresh_at.elapsed() >= Duration::from_secs(4) {
                            cached_meter = cached_enum
                                .as_ref()
                                .and_then(|en| get_default_render_device(en).ok())
                                .and_then(|dev| dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).ok());
                            refresh_at = Instant::now();
                        }
                        let peak = if let Some(m) = cached_meter.as_ref() {
                            match m.GetPeakValue() {
                                Ok(v) => v.clamp(0.0, 1.0),
                                Err(_) => {
                                    cached_meter = None;
                                    cached_enum = None;
                                    0.0
                                }
                            }
                        } else {
                            0.0
                        };
                        PEAK_METER_VAL.store(peak.to_bits(), Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(40));
                    }
                });
        }
        f32::from_bits(PEAK_METER_VAL.load(Ordering::Relaxed))
    }

    /// 声学自动对齐期间临时解除 Windows 默认输出设备静音，析构时自动恢复原静音状态。
    pub struct AutoAlignMuteRestore {
        dev_id: Option<String>,
        prior_muted: bool,
    }

    impl Drop for AutoAlignMuteRestore {
        fn drop(&mut self) {
            if !self.prior_muted {
                return;
            }
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                else {
                    return;
                };
                let dev = if let Some(ref id) = self.dev_id {
                    let mut wide: Vec<u16> = id.encode_utf16().collect();
                    wide.push(0);
                    enumerator
                        .GetDevice(PCWSTR(wide.as_ptr()))
                        .or_else(|_| get_default_render_device(&enumerator))
                } else {
                    get_default_render_device(&enumerator)
                };
                if let Ok(dev) = dev {
                    if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = vol.SetMute(true, ptr::null());
                    }
                }
            }
        }
    }

    pub fn temp_unmute_default_render() -> windows::core::Result<Option<AutoAlignMuteRestore>> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = get_default_render_device(&enumerator)?;
            let dev_id = mm_device_id(&dev);
            let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
            let muted = vol.GetMute().ok().is_some_and(|b| b.as_bool());
            if !muted {
                return Ok(None);
            }
            vol.SetMute(false, ptr::null())?;
            Ok(Some(AutoAlignMuteRestore { dev_id, prior_muted: true }))
        }
    }

    /// 枚举当前播放设备上的活跃/静默应用音量会话（按 App 混音器）。
    pub fn list_app_volumes() -> Vec<AppVolumeSession> {
        let mut by_pid: HashMap<u32, (bool, AppVolumeSession)> = HashMap::new();
        let own_pid = std::process::id();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return Vec::new();
            };
            let Ok(dev) = get_default_render_device(&enumerator) else {
                return Vec::new();
            };
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
                dev.Activate(CLSCTX_ALL, None)
            else {
                return Vec::new();
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                return Vec::new();
            };
            let count = session_enum.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(ctrl) = session_enum.GetSession(i) else { continue };
                let state = ctrl.GetState().ok();
                let is_active = state == Some(AudioSessionStateActive);
                if !is_active && state != Some(AudioSessionStateInactive) {
                    continue;
                }
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                if ctrl2.IsSystemSoundsSession().0 == 0 {
                    continue;
                }
                let pid = ctrl2.GetProcessId().unwrap_or(0);
                if pid == 0 || pid == 4 || pid == own_pid {
                    continue;
                }
                let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                let v = (vol.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0) * 100.0).round() as u8;
                let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let peak = ctrl
                    .cast::<IAudioMeterInformation>()
                    .ok()
                    .and_then(|m| m.GetPeakValue().ok())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                if let Some((prev_active, prev)) = by_pid.get(&pid) {
                    if *prev_active && !is_active {
                        continue;
                    }
                    if *prev_active == is_active && prev.peak >= peak {
                        continue;
                    }
                }
                let exe = process_exe_name(pid);
                let stem = exe.rsplit_once('.').map(|(s, _)| s).unwrap_or(exe.as_str());
                let name = if stem.is_empty() {
                    format!("进程 {pid}")
                } else {
                    friendly_app_name(stem)
                };
                by_pid.insert(
                    pid,
                    (
                        is_active,
                        AppVolumeSession {
                            pid,
                            name,
                            exe,
                            volume_pct: v,
                            muted,
                            peak,
                        },
                    ),
                );
            }
        }
        let mut out: Vec<(bool, AppVolumeSession)> = by_pid.into_values().collect();
        out.sort_by(|(a_act, a), (b_act, b)| {
            b_act
                .cmp(a_act)
                .then_with(|| b.peak.partial_cmp(&a.peak).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// 调整指定进程 PID 的应用音量与静音状态。
    pub fn set_app_volume(target_pid: u32, volume_pct: Option<u8>, muted: Option<bool>) -> bool {
        if target_pid == 0 {
            return false;
        }
        let mut applied = false;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return false;
            };
            let Ok(dev) = get_default_render_device(&enumerator) else {
                return false;
            };
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
                dev.Activate(CLSCTX_ALL, None)
            else {
                return false;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                return false;
            };
            let count = session_enum.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(ctrl) = session_enum.GetSession(i) else { continue };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                if ctrl2.GetProcessId().unwrap_or(0) != target_pid {
                    continue;
                }
                let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else { continue };
                if let Some(pct) = volume_pct {
                    let _ = vol.SetMasterVolume((pct.min(100) as f32) / 100.0, ptr::null());
                    applied = true;
                }
                if let Some(m) = muted {
                    let _ = vol.SetMute(m, ptr::null());
                    applied = true;
                }
            }
        }
        applied
    }

    #[repr(C)]
    struct AudioClientActivationParams {
        activation_type: u32,
        target_process_id: u32,
        process_loopback_mode: u32,
    }

    #[repr(C)]
    struct PropVariantBlob {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        cb_size: u32,
        _pad: u32,
        p_blob_data: *mut u8,
    }

    #[repr(C)]
    struct HandlerVtbl {
        query_interface: extern "system" fn(*mut std::ffi::c_void, *const windows::core::GUID, *mut *mut std::ffi::c_void) -> i32,
        add_ref: extern "system" fn(*mut std::ffi::c_void) -> u32,
        release: extern "system" fn(*mut std::ffi::c_void) -> u32,
        activate_completed: extern "system" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> i32,
    }

    #[repr(C)]
    struct ProcessLoopbackHandler {
        vtbl: *const HandlerVtbl,
        refs: std::sync::atomic::AtomicU32,
        event: isize,
        operation: std::sync::atomic::AtomicPtr<std::ffi::c_void>,
    }

    const IID_IUNKNOWN: windows::core::GUID = windows::core::GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
    const IID_IAAGILE: windows::core::GUID = windows::core::GUID::from_u128(0x94EA2B94_E9CC_49E0_C0FF_EE64CA8F5B90);
    const IID_ICOMPLETION: windows::core::GUID = windows::core::GUID::from_u128(0x41D949AB_9862_444A_80F6_C261334DA5EB);

    extern "system" fn pl_query_interface(
        this: *mut std::ffi::c_void,
        riid: *const windows::core::GUID,
        ppv: *mut *mut std::ffi::c_void,
    ) -> i32 {
        unsafe {
            if ppv.is_null() || riid.is_null() {
                return 0x8000_4003_u32 as i32; // E_POINTER
            }
            let g = *riid;
            if g == IID_IUNKNOWN || g == IID_ICOMPLETION || g == IID_IAAGILE {
                *ppv = this;
                pl_add_ref(this);
                0
            } else {
                *ppv = ptr::null_mut();
                0x8000_4002_u32 as i32 // E_NOINTERFACE
            }
        }
    }

    extern "system" fn pl_add_ref(this: *mut std::ffi::c_void) -> u32 {
        unsafe {
            let h = &*(this as *const ProcessLoopbackHandler);
            h.refs.fetch_add(1, Ordering::AcqRel) + 1
        }
    }

    extern "system" fn pl_release(this: *mut std::ffi::c_void) -> u32 {
        unsafe {
            let h = &*(this as *const ProcessLoopbackHandler);
            let prev = h.refs.fetch_sub(1, Ordering::AcqRel);
            if prev == 1 {
                let _ = Box::from_raw(this as *mut ProcessLoopbackHandler);
                0
            } else {
                prev - 1
            }
        }
    }

    extern "system" fn pl_activate_completed(
        this: *mut std::ffi::c_void,
        op: *mut std::ffi::c_void,
    ) -> i32 {
        unsafe {
            let h = &*(this as *const ProcessLoopbackHandler);
            if !op.is_null() {
                let vtbl = *(op as *const *const extern "system" fn(*mut std::ffi::c_void) -> u32);
                let add_ref_fn = *vtbl.add(1);
                add_ref_fn(op);
            }
            h.operation.store(op, Ordering::Release);
            let _ = SetEvent(HANDLE(h.event as *mut std::ffi::c_void));
            0
        }
    }

    static PL_HANDLER_VTBL: HandlerVtbl = HandlerVtbl {
        query_interface: pl_query_interface,
        add_ref: pl_add_ref,
        release: pl_release,
        activate_completed: pl_activate_completed,
    };

    unsafe fn release_raw_com(ptr_com: *mut std::ffi::c_void) {
        if !ptr_com.is_null() {
            let vtbl = *(ptr_com as *const *const extern "system" fn(*mut std::ffi::c_void) -> u32);
            let rel_fn = *vtbl.add(2);
            rel_fn(ptr_com);
        }
    }

    /// Windows 10 2004+ `PROCESS_LOOPBACK`：按目标 PID（含/不含子进程树）激活独立采集 `IAudioClient`。
    /// 优先 48kHz 32-bit IEEE float 无 `AUTOCONVERTPCM` 直采，绕过扬声器末端 APO/Smart PA 二次调音。
    unsafe fn activate_process_loopback_client(pid: u32, include_tree: bool) -> Result<(IAudioClient, HANDLE, RawMixFormat), String> {
        let lib = LoadLibraryA(windows::core::PCSTR(b"mmdevapi.dll\0".as_ptr()))
            .map_err(|_| "加载 mmdevapi.dll 失败".to_owned())?;
        let proc_addr = GetProcAddress(lib, windows::core::PCSTR(b"ActivateAudioInterfaceAsync\0".as_ptr()))
            .ok_or_else(|| "当前系统不支持按应用采音（需要 Windows 10 2004+）".to_owned())?;
        type ActivateFn = extern "system" fn(
            PCWSTR,
            *const windows::core::GUID,
            *const PropVariantBlob,
            *mut std::ffi::c_void,
            *mut *mut std::ffi::c_void,
        ) -> i32;
        let activate_fn: ActivateFn = std::mem::transmute(proc_addr);

        let mut params = AudioClientActivationParams {
            activation_type: 1, // AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
            target_process_id: pid,
            process_loopback_mode: if include_tree { 0 } else { 1 },
        };
        let pv = PropVariantBlob {
            vt: 65, // VT_BLOB
            r1: 0,
            r2: 0,
            r3: 0,
            cb_size: std::mem::size_of::<AudioClientActivationParams>() as u32,
            _pad: 0,
            p_blob_data: (&mut params as *mut AudioClientActivationParams) as *mut u8,
        };
        let event = CreateEventW(None, true, false, None)
            .map_err(|e| format!("创建等待事件失败：{e}"))?;
        let handler_raw = Box::into_raw(Box::new(ProcessLoopbackHandler {
            vtbl: &PL_HANDLER_VTBL,
            refs: std::sync::atomic::AtomicU32::new(1),
            event: event.0 as isize,
            operation: std::sync::atomic::AtomicPtr::new(ptr::null_mut()),
        }));
        let dev_path: Vec<u16> = "VAD\\Process_Loopback\0".encode_utf16().collect();
        let mut async_op_out: *mut std::ffi::c_void = ptr::null_mut();
        let hr = activate_fn(
            PCWSTR(dev_path.as_ptr()),
            &IAudioClient::IID,
            &pv,
            handler_raw as *mut std::ffi::c_void,
            &mut async_op_out,
        );
        if !async_op_out.is_null() {
            release_raw_com(async_op_out);
        }
        if hr < 0 {
            pl_release(handler_raw as *mut std::ffi::c_void);
            let _ = CloseHandle(event);
            return Err(format!("ActivateAudioInterfaceAsync 失败: 0x{:08x}", hr as u32));
        }
        let waited = WaitForSingleObject(event, 4000);
        if waited != WAIT_OBJECT_0 {
            pl_release(handler_raw as *mut std::ffi::c_void);
            let _ = CloseHandle(event);
            return Err("按应用采音超时（该进程可能未在出声）".to_owned());
        }
        let op = (*handler_raw).operation.swap(ptr::null_mut(), Ordering::AcqRel);
        pl_release(handler_raw as *mut std::ffi::c_void);
        if op.is_null() {
            let _ = CloseHandle(event);
            return Err("按应用采音未返回操作对象".to_owned());
        }
        type GetResFn = extern "system" fn(*mut std::ffi::c_void, *mut i32, *mut *mut std::ffi::c_void) -> i32;
        let vtbl = *(op as *const *const *const std::ffi::c_void);
        let get_res: GetResFn = std::mem::transmute(*vtbl.add(3));
        let mut act_hr: i32 = 0;
        let mut iface_raw: *mut std::ffi::c_void = ptr::null_mut();
        let call_hr = get_res(op, &mut act_hr, &mut iface_raw);
        release_raw_com(op);
        if call_hr < 0 || act_hr < 0 || iface_raw.is_null() {
            let _ = CloseHandle(event);
            return Err(format!(
                "按应用采音激活失败: 0x{:08x} / 0x{:08x}",
                call_hr as u32, act_hr as u32
            ));
        }
        let client: IAudioClient = IAudioClient::from_raw(iface_raw);
        let f32_fmt = make_f32_48_stereo_fmt();
        let f32_raw = RawMixFormat {
            rate: SAMPLE_RATE,
            channels: CHANNELS as usize,
            bits: 32,
            valid_bits: 32,
            block_align: (CHANNELS * 4) as usize,
            channel_mask: 0x3,
            is_float: true,
        };
        let base_flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        let conv_flags = base_flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let chosen_fmt = if client.Initialize(AUDCLNT_SHAREMODE_SHARED, base_flags, 0, 0, &f32_fmt, None).is_ok() {
            f32_raw
        } else if client.Initialize(AUDCLNT_SHAREMODE_SHARED, conv_flags, 0, 0, &f32_fmt, None).is_ok() {
            f32_raw
        } else {
            let pcm_fmt = make_pcm48_stereo_fmt();
            if let Err(e) = client.Initialize(AUDCLNT_SHAREMODE_SHARED, conv_flags, 0, 0, &pcm_fmt, None) {
                let _ = CloseHandle(event);
                return Err(format!("按应用采音初始化失败：{e}"));
            }
            RawMixFormat::default_pcm48_stereo()
        };
        if let Err(e) = client.SetEventHandle(event) {
            let _ = CloseHandle(event);
            return Err(format!("按应用采音设置事件句柄失败：{e}"));
        }
        Ok((client, event, chosen_fmt))
    }

    /// 录制 `duration_ms` 毫秒 48kHz 单声道麦克风音频，供本机 GCC-PHAT 自动声学对齐。
    pub fn capture_mic_mono_48k(duration_ms: u32, stop: &AtomicBool) -> Result<Vec<f32>, String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("初始化枚举器失败：{e}"))?;
            let dev = enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia))
                .map_err(|_| "无可用默认麦克风".to_owned())?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("打开麦克风失败：{e}"))?;
            let (cap_fmt, _) = if let Ok(mix_ptr) = client.GetMixFormat() {
                let parsed = parse_mix_format(mix_ptr);
                let ok = init_shared_low_latency(&client, AUDCLNT_STREAMFLAGS_NOPERSIST_U32, mix_ptr, parsed.rate).is_ok();
                CoTaskMemFree(Some(mix_ptr as *const _));
                if ok {
                    (parsed, true)
                } else {
                    let fmt = make_pcm48_stereo_fmt();
                    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                    init_shared_low_latency(&client, flags, &fmt, SAMPLE_RATE)
                        .map_err(|e| format!("初始化麦克风失败：{e}"))?;
                    (RawMixFormat::default_pcm48_stereo(), false)
                }
            } else {
                let fmt = make_pcm48_stereo_fmt();
                let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                init_shared_low_latency(&client, flags, &fmt, SAMPLE_RATE)
                    .map_err(|e| format!("初始化麦克风失败：{e}"))?;
                (RawMixFormat::default_pcm48_stereo(), false)
            };
            let capture: IAudioCaptureClient = client.GetService()
                .map_err(|e| format!("获取采音服务失败：{e}"))?;
            let target_samples = (u64::from(SAMPLE_RATE) * u64::from(duration_ms.clamp(500, 6000)) / 1000) as usize;
            let mut mono_out = Vec::with_capacity(target_samples + 4096);
            let mut resampler = (cap_fmt.rate != SAMPLE_RATE)
                .then(|| SincResampler::new(cap_fmt.rate, SAMPLE_RATE, CHANNELS as usize));
            let mut decoded = Vec::with_capacity(2048);
            let mut stereo = Vec::with_capacity(2048);
            let mut resampled = Vec::with_capacity(2048);
            client.Start().map_err(|e| format!("启动麦克风失败：{e}"))?;
            let t0 = Instant::now();
            let max_dur = Duration::from_millis(u64::from(duration_ms) + 800);
            while mono_out.len() < target_samples && !stop.load(Ordering::Acquire) && t0.elapsed() < max_dur {
                let mut next_pkt = capture.GetNextPacketSize().unwrap_or(0);
                if next_pkt == 0 {
                    std::thread::sleep(Duration::from_millis(3));
                    continue;
                }
                while next_pkt > 0 {
                    let mut ptr_data: *mut u8 = ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    if capture.GetBuffer(&mut ptr_data, &mut frames, &mut flags, None, None).is_err() {
                        break;
                    }
                    let nf = frames as usize;
                    if nf > 0 {
                        let is_sil = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                        if is_sil || ptr_data.is_null() {
                            let est = if cap_fmt.rate != SAMPLE_RATE {
                                ((nf as u64 * u64::from(SAMPLE_RATE)) / u64::from(cap_fmt.rate.max(8000))) as usize
                            } else {
                                nf
                            };
                            mono_out.resize(mono_out.len() + est, 0.0);
                        } else {
                            let raw = std::slice::from_raw_parts(ptr_data, nf * cap_fmt.frame_bytes());
                            decoded.clear();
                            decode_device_bytes_to_f32(raw, nf, cap_fmt, &mut decoded);
                            let st_slice: &[f32] = if cap_fmt.channels == 2 {
                                &decoded
                            } else {
                                stereo.clear();
                                channel_map_f32(&decoded, cap_fmt.channels, 2, cap_fmt.channel_mask, &mut stereo);
                                &stereo
                            };
                            let final_st: &[f32] = if let Some(rs) = resampler.as_mut() {
                                resampled.clear();
                                rs.process(st_slice, &mut resampled);
                                &resampled
                            } else {
                                st_slice
                            };
                            for ch in final_st.chunks_exact(2) {
                                mono_out.push((ch[0] + ch[1]) * 0.5);
                            }
                        }
                    }
                    let _ = capture.ReleaseBuffer(frames);
                    next_pkt = capture.GetNextPacketSize().unwrap_or(0);
                }
            }
            let _ = client.Stop();
            if mono_out.len() > target_samples {
                mono_out.truncate(target_samples);
            }
            Ok(mono_out)
        }
    }

    fn make_f32_48_stereo_fmt() -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT_TAG,
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * CHANNELS as u32 * 4,
            nBlockAlign: CHANNELS * 4,
            wBitsPerSample: 32,
            cbSize: 0,
        }
    }

    fn make_pcm48_stereo_fmt() -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM_TAG,
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * CHANNELS as u32 * 2,
            nBlockAlign: CHANNELS * 2,
            wBitsPerSample: 16,
            cbSize: 0,
        }
    }

    unsafe fn init_shared_low_latency(
        client: &IAudioClient,
        flags: u32,
        fmt: *const WAVEFORMATEX,
        rate: u32,
    ) -> windows::core::Result<()> {
        let mut last_err = None;
        for hns in [100_000i64, 200_000i64, 0i64] {
            match client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, hns, 0, fmt, None) {
                Ok(()) => return Ok(()),
                Err(e) if e.code().0 == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED_I32 => {
                    if let Ok(frames) = client.GetBufferSize() {
                        let aligned = ((u64::from(frames) * 10_000_000) / u64::from(rate.max(8000))) as i64;
                        if client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, aligned.max(10_000), 0, fmt, None).is_ok() {
                            return Ok(());
                        }
                    }
                    last_err = Some(e);
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL)))
    }

    /// 渲染缓冲容量设置为 80~100ms（实际延迟仍由写入垫层 ~22ms 控制），防止小容量共享缓冲触发 AUDCLNT_E_BUFFER_TOO_LARGE。
    unsafe fn init_shared_render(
        client: &IAudioClient,
        flags: u32,
        fmt: *const WAVEFORMATEX,
        rate: u32,
    ) -> windows::core::Result<()> {
        let mut last_err = None;
        for hns in [800_000i64, 1_000_000i64, 400_000i64, 0i64] {
            match client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, hns, 0, fmt, None) {
                Ok(()) => return Ok(()),
                Err(e) if e.code().0 == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED_I32 => {
                    if let Ok(frames) = client.GetBufferSize() {
                        let aligned = ((u64::from(frames) * 10_000_000) / u64::from(rate.max(8000))) as i64;
                        if client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, aligned.max(400_000), 0, fmt, None).is_ok() {
                            return Ok(());
                        }
                    }
                    last_err = Some(e);
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL)))
    }

    unsafe fn parse_mix_format(ptr_fmt: *const WAVEFORMATEX) -> RawMixFormat {
        let f = ptr::read_unaligned(ptr_fmt);
        let tag = f.wFormatTag;
        let channels = (f.nChannels as usize).max(1);
        let rate = f.nSamplesPerSec.max(8000);
        let bits = f.wBitsPerSample;
        let block_align = f.nBlockAlign as usize;
        let mut valid_bits = bits;
        let mut channel_mask = if channels == 2 {
            0x3
        } else if channels == 1 {
            0x4
        } else {
            0
        };
        let mut is_float = tag == WAVE_FORMAT_IEEE_FLOAT_TAG;
        if tag == WAVE_FORMAT_EXTENSIBLE_TAG && f.cbSize >= 22 {
            let ext_ptr = (ptr_fmt as *const u8).add(std::mem::size_of::<WAVEFORMATEX>());
            valid_bits = u16::from_le_bytes([*ext_ptr, *ext_ptr.add(1)]);
            channel_mask = u32::from_le_bytes([
                *ext_ptr.add(2),
                *ext_ptr.add(3),
                *ext_ptr.add(4),
                *ext_ptr.add(5),
            ]);
            let sub_data1 = u32::from_le_bytes([
                *ext_ptr.add(6),
                *ext_ptr.add(7),
                *ext_ptr.add(8),
                *ext_ptr.add(9),
            ]);
            is_float = sub_data1 == 3;
        }
        RawMixFormat {
            rate,
            channels,
            bits,
            valid_bits,
            block_align,
            channel_mask,
            is_float,
        }
    }

    struct KeepaliveClient { client: IAudioClient }
    impl KeepaliveClient {
        unsafe fn start_silent_keepalive(dev: &windows::Win32::Media::Audio::IMMDevice) -> Option<Self> {
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).ok()?;
            // 优先使用原生 MixFormat 保活，避免在共享引擎内插入额外重采样/转换节点
            let inited = if let Ok(mix_ptr) = client.GetMixFormat() {
                let parsed = parse_mix_format(mix_ptr);
                let ok = init_shared_low_latency(&client, AUDCLNT_STREAMFLAGS_NOPERSIST_U32, mix_ptr, parsed.rate).is_ok();
                CoTaskMemFree(Some(mix_ptr as *const _));
                ok
            } else {
                false
            };
            if !inited {
                let fmt = make_pcm48_stereo_fmt();
                let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                if client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None).is_err() {
                    return None;
                }
            }
            let frames = client.GetBufferSize().ok()?;
            let render: IAudioRenderClient = client.GetService().ok()?;
            if render.GetBuffer(frames).is_ok() {
                let _ = render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
            }
            let _ = client.Start();
            Some(Self { client })
        }
    }
    impl Drop for KeepaliveClient {
        fn drop(&mut self) { unsafe { let _ = self.client.Stop(); } }
    }

    pub fn run_loopback_thread(hub: Arc<AudioHub>) {
        win_rtprio::boost_audio_thread();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut f32_accum: Vec<f32> = Vec::with_capacity(FRAME_I16_COUNT * 4);
        let mut idle_since: Option<Instant> = None;

        while !hub.stop_all.load(Ordering::Acquire) {
            if !hub.has_any_sink() {
                let since = *idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(3) { break; }
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }
            idle_since = None;
            let session_res = unsafe { run_one_loopback_session(&hub, &mut f32_accum) };
            hub.set_captured_device_id(None);
            hub.capturing.store(false, Ordering::Release);
            if session_res.is_err() && !hub.stop_all.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    unsafe fn run_one_loopback_session(
        hub: &Arc<AudioHub>,
        f32_accum: &mut Vec<f32>,
    ) -> windows::core::Result<()> {
        f32_accum.clear();
        let cur_src = hub.capture_source.load(Ordering::Acquire);
        let cur_pid = hub.capture_target_pid.load(Ordering::Acquire);
        let cur_clean = hub.clean_loopback.load(Ordering::Acquire);
        let want_mic = cur_src == 1;
        let want_app = cur_src == 2 && cur_pid > 0;
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let mut proc_event: Option<HANDLE> = None;
        let mut active_app_mode = false;
        let mut active_clean_mode = false;
        let dev = if want_mic {
            enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia))?
        } else {
            get_default_render_device(&enumerator)?
        };
        let opened_dev_id = mm_device_id(&dev);
        hub.set_captured_device_id(opened_dev_id.clone());
        let ep_vol: Option<IAudioEndpointVolume> = dev.Activate(CLSCTX_ALL, None).ok();
        let _keepalive = if want_mic || want_app {
            None
        } else {
            KeepaliveClient::start_silent_keepalive(&dev)
        };

        let (client, cap_fmt, native_mode): (IAudioClient, RawMixFormat, bool) = if want_app {
            match activate_process_loopback_client(cur_pid, true) {
                Ok((pl_client, ev, pl_fmt)) => {
                    proc_event = Some(ev);
                    active_app_mode = true;
                    diag_log(format!("PROCESS_LOOPBACK_START pid={cur_pid} fmt={}", pl_fmt.fmt_label()));
                    (pl_client, pl_fmt, true)
                }
                Err(err) => {
                    diag_log(format!("PROCESS_LOOPBACK_FALLBACK pid={cur_pid} err={err}"));
                    let c: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                    let base_flags = AUDCLNT_STREAMFLAGS_NOPERSIST_U32 | AUDCLNT_STREAMFLAGS_LOOPBACK;
                    if let Ok(mix_ptr) = c.GetMixFormat() {
                        let parsed = parse_mix_format(mix_ptr);
                        let ok = init_shared_low_latency(&c, base_flags, mix_ptr, parsed.rate).is_ok();
                        CoTaskMemFree(Some(mix_ptr as *const _));
                        if ok {
                            (c, parsed, true)
                        } else {
                            let target_fmt = make_pcm48_stereo_fmt();
                            let flags_conv = AUDCLNT_STREAMFLAGS_LOOPBACK
                                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                            init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                            (c, RawMixFormat::default_pcm48_stereo(), false)
                        }
                    } else {
                        let target_fmt = make_pcm48_stereo_fmt();
                        let flags_conv = AUDCLNT_STREAMFLAGS_LOOPBACK
                            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                        init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                        (c, RawMixFormat::default_pcm48_stereo(), false)
                    }
                }
            }
        } else if !want_mic && cur_clean {
            // 纯净采音：EXCLUDE 本进程树，在扬声器 APO/Smart PA (HONORAPO/AWINICAPO/Dolby/Nahimic) 之前获取全系统纯净音频
            match activate_process_loopback_client(std::process::id(), false) {
                Ok((pl_client, ev, pl_fmt)) => {
                    proc_event = Some(ev);
                    active_clean_mode = true;
                    diag_log(format!("CLEAN_LOOPBACK_START exclude_pid={} fmt={}", std::process::id(), pl_fmt.fmt_label()));
                    (pl_client, pl_fmt, true)
                }
                Err(err) => {
                    diag_log(format!("CLEAN_LOOPBACK_FALLBACK err={err}"));
                    let c: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                    let base_flags = AUDCLNT_STREAMFLAGS_NOPERSIST_U32 | AUDCLNT_STREAMFLAGS_LOOPBACK;
                    if let Ok(mix_ptr) = c.GetMixFormat() {
                        let parsed = parse_mix_format(mix_ptr);
                        let native_ok = init_shared_low_latency(&c, base_flags, mix_ptr, parsed.rate).is_ok();
                        CoTaskMemFree(Some(mix_ptr as *const _));
                        if native_ok {
                            (c, parsed, true)
                        } else {
                            let target_fmt = make_pcm48_stereo_fmt();
                            let flags_conv = AUDCLNT_STREAMFLAGS_LOOPBACK
                                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                            init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                            (c, RawMixFormat::default_pcm48_stereo(), false)
                        }
                    } else {
                        let target_fmt = make_pcm48_stereo_fmt();
                        let flags_conv = AUDCLNT_STREAMFLAGS_LOOPBACK
                            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                        init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                        (c, RawMixFormat::default_pcm48_stereo(), false)
                    }
                }
            }
        } else {
            let c: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let base_flags = AUDCLNT_STREAMFLAGS_NOPERSIST_U32
                | if want_mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK };

            // 复刻 AudioMixing：优先以声卡原生 MixFormat 打开（零 AUTOCONVERTPCM / 零劣质 SRC_DEFAULT_QUALITY）
            if let Ok(mix_ptr) = c.GetMixFormat() {
                let parsed = parse_mix_format(mix_ptr);
                let native_ok = init_shared_low_latency(&c, base_flags, mix_ptr, parsed.rate).is_ok();
                CoTaskMemFree(Some(mix_ptr as *const _));
                if native_ok {
                    (c, parsed, true)
                } else {
                    let target_fmt = make_pcm48_stereo_fmt();
                    let flags_conv = (if want_mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK })
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                    init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                    (c, RawMixFormat::default_pcm48_stereo(), false)
                }
            } else {
                let target_fmt = make_pcm48_stereo_fmt();
                let flags_conv = (if want_mic { 0 } else { AUDCLNT_STREAMFLAGS_LOOPBACK })
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                init_shared_low_latency(&c, flags_conv, &target_fmt, SAMPLE_RATE)?;
                (c, RawMixFormat::default_pcm48_stereo(), false)
            }
        };

        let src_label = if active_app_mode {
            "app"
        } else if want_mic {
            "mic"
        } else if active_clean_mode {
            "system_clean"
        } else {
            "system_device"
        };
        hub.set_capture_mode_label(src_label);

        let mut resampler = (cap_fmt.rate != SAMPLE_RATE)
            .then(|| SincResampler::new(cap_fmt.rate, SAMPLE_RATE, CHANNELS as usize));
        let mut decoded_f32: Vec<f32> = Vec::with_capacity(FRAME_SAMPLES * cap_fmt.channels * 2);
        let mut stereo_f32: Vec<f32> = Vec::with_capacity(FRAME_I16_COUNT * 2);
        let mut resampled_f32: Vec<f32> = Vec::with_capacity(FRAME_I16_COUNT * 2);

        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        hub.capturing.store(true, Ordering::Release);
        hub.notify_repaint();
        diag_log(format!(
            "LOOPBACK_START src={src_label} dev={} fmt={} ch={} rate={} mask=0x{:x} native={native_mode}",
            opened_dev_id.as_deref().unwrap_or("default"),
            cap_fmt.fmt_label(),
            cap_fmt.channels,
            cap_fmt.rate,
            cap_fmt.channel_mask
        ));

        let mut last_mute_poll = Instant::now() - Duration::from_secs(2);
        let mut last_def_poll = Instant::now();
        let mut empty_since = Instant::now();
        let mut idle_since: Option<Instant> = None;
        let mut applied_local_mute = false;
        let mut prior_mute = false;
        let mut cap_stat_at = Instant::now();
        let mut cap_last_frame_at: Option<Instant> = None;
        let mut cap_frames = 0u32;
        let mut cap_silent = 0u32;
        let mut cap_max_dt_ms = 0u128;

        let loop_res = loop {
            if hub.stop_all.load(Ordering::Acquire) { break Ok(()); }
            if hub.capture_source.load(Ordering::Acquire) != cur_src
                || (cur_src == 2 && hub.capture_target_pid.load(Ordering::Acquire) != cur_pid)
                || (cur_src == 0 && hub.clean_loopback.load(Ordering::Acquire) != cur_clean)
            {
                // 声源或纯净采音开关切换：退出本次会话立即重开
                break Ok(());
            }
            if !hub.has_any_sink() {
                let since = *idle_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(3) { break Ok(()); }
            } else {
                idle_since = None;
            }
            // 安全管理「静音送音」：仅在系统回环且有远端收听时静音，退出或关闭时必定恢复原状态
            if !want_mic {
                if let Some(ref v) = ep_vol {
                    let want_mute = hub.send_muted.load(Ordering::Acquire) && hub.listener_count() > 0;
                    if want_mute && !applied_local_mute {
                        prior_mute = v.GetMute().ok().is_some_and(|b| b.as_bool());
                        if v.SetMute(true, std::ptr::null()).is_ok() {
                            applied_local_mute = true;
                        }
                    } else if !want_mute && applied_local_mute {
                        let _ = v.SetMute(prior_mute, std::ptr::null());
                        applied_local_mute = false;
                    }
                }
            }
            if last_def_poll.elapsed() >= Duration::from_millis(800) {
                last_def_poll = Instant::now();
                let cur_def = if want_mic {
                    enumerator
                        .GetDefaultAudioEndpoint(eCapture, eConsole)
                        .ok()
                        .and_then(|d| mm_device_id(&d))
                } else {
                    cached_default_render_device_id()
                };
                if cur_def.is_some() && cur_def != opened_dev_id {
                    diag_log("LOOPBACK_INVALIDATED default_device_changed");
                    break Err(windows::core::Error::from_hresult(windows::core::HRESULT(AUDCLNT_E_DEVICE_INVALIDATED_I32)));
                }
            }
            if last_mute_poll.elapsed() >= Duration::from_secs(1) {
                last_mute_poll = Instant::now();
                let muted = if applied_local_mute {
                    false
                } else {
                    ep_vol.as_ref().and_then(|v| v.GetMute().ok()).is_some_and(|b| b.as_bool())
                };
                hub.source_muted.store(muted, Ordering::Release);
            }

            let mut got_any = false;
            let mut next_pkt = match capture.GetNextPacketSize() {
                Ok(n) => n,
                Err(e) if e.code().0 == AUDCLNT_E_DEVICE_INVALIDATED_I32 => {
                    diag_log("LOOPBACK_INVALIDATED capture_err");
                    break Err(e);
                }
                Err(_) => break Ok(()),
            };
            while next_pkt > 0 {
                got_any = true;
                empty_since = Instant::now();
                let mut data_ptr: *mut u8 = ptr::null_mut();
                let mut frames_read = 0u32;
                let mut buf_flags = 0u32;
                if capture.GetBuffer(&mut data_ptr, &mut frames_read, &mut buf_flags, None, None).is_err() {
                    break;
                }
                let is_silent_flag = (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                if frames_read > 0 {
                    let nf = frames_read as usize;
                    if is_silent_flag || data_ptr.is_null() {
                        if let Some(rs) = resampler.as_mut() {
                            stereo_f32.clear();
                            stereo_f32.resize(nf * CHANNELS as usize, 0.0);
                            resampled_f32.clear();
                            rs.process(&stereo_f32, &mut resampled_f32);
                            f32_accum.extend_from_slice(&resampled_f32);
                        } else {
                            f32_accum.resize(f32_accum.len() + nf * CHANNELS as usize, 0.0);
                        }
                    } else {
                        let byte_len = nf * cap_fmt.frame_bytes();
                        decoded_f32.clear();
                        decode_device_bytes_to_f32(
                            std::slice::from_raw_parts(data_ptr, byte_len),
                            nf,
                            cap_fmt,
                            &mut decoded_f32,
                        );
                        let stereo_slice: &[f32] = if cap_fmt.channels == CHANNELS as usize {
                            &decoded_f32
                        } else {
                            stereo_f32.clear();
                            channel_map_f32(
                                &decoded_f32,
                                cap_fmt.channels,
                                CHANNELS as usize,
                                cap_fmt.channel_mask,
                                &mut stereo_f32,
                            );
                            &stereo_f32
                        };
                        if let Some(rs) = resampler.as_mut() {
                            resampled_f32.clear();
                            rs.process(stereo_slice, &mut resampled_f32);
                            f32_accum.extend_from_slice(&resampled_f32);
                        } else {
                            f32_accum.extend_from_slice(stereo_slice);
                        }
                    }
                }
                let _ = capture.ReleaseBuffer(frames_read);

                while f32_accum.len() >= FRAME_I16_COUNT {
                    let all_zero = f32_accum[..FRAME_I16_COUNT].iter().all(|&s| s.abs() < 1e-7);
                    let now_f = Instant::now();
                    if let Some(prev) = cap_last_frame_at {
                        let dt = now_f.duration_since(prev).as_millis();
                        if dt > cap_max_dt_ms { cap_max_dt_ms = dt; }
                        if dt > 28 {
                            diag_log(format!("CAP_GAP dt={dt}ms listeners={}", hub.listener_count()));
                        }
                    }
                    cap_last_frame_at = Some(now_f);
                    cap_frames += 1;
                    if all_zero { cap_silent += 1; }
                    hub.publish_f32(&f32_accum[..FRAME_I16_COUNT], audio_clock_us(), all_zero, false);
                    f32_accum.drain(..FRAME_I16_COUNT);
                }

                next_pkt = match capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(e) if e.code().0 == AUDCLNT_E_DEVICE_INVALIDATED_I32 => {
                        diag_log("LOOPBACK_INVALIDATED next_pkt");
                        let _ = client.Stop();
                        return Err(e);
                    }
                    Err(_) => 0,
                };
            }
            if !got_any {
                if let Some(ev) = proc_event {
                    let _ = WaitForSingleObject(ev, 20);
                }
                if empty_since.elapsed() >= Duration::from_millis(60) && hub.listener_count() > 0 {
                    hub.publish_f32(&[], audio_clock_us(), true, false);
                    empty_since = Instant::now();
                    cap_silent += 1;
                } else if proc_event.is_none() {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            if cap_stat_at.elapsed() >= Duration::from_secs(1) {
                diag_log(format!(
                    "[CAP] fps={cap_frames} silent={cap_silent} max_dt={cap_max_dt_ms}ms listeners={} multiout={}",
                    hub.listener_count(),
                    hub.multiout.worker_count()
                ));
                cap_frames = 0;
                cap_silent = 0;
                cap_max_dt_ms = 0;
                cap_stat_at = Instant::now();
            }
        };
        let _ = client.Stop();
        if let Some(ev) = proc_event {
            let _ = CloseHandle(ev);
        }
        diag_log("LOOPBACK_STOP");
        if applied_local_mute {
            if let Some(ref v) = ep_vol {
                let _ = v.SetMute(prior_mute, std::ptr::null());
            }
        }
        loop_res
    }

    pub struct WasapiPlayer {
        client: IAudioClient,
        render: IAudioRenderClient,
        buffer_frames: u32,
        fmt: RawMixFormat,
        resampler: Option<SincResampler>,
        dither: TpdfDither,
        resampled_buf: Vec<f32>,
        mapped_buf: Vec<f32>,
        encode_buf: Vec<u8>,
        opened_device_id: String,
        target_device_id: Option<String>,
        last_dev_check: Instant,
        native_mode: bool,
    }

    impl WasapiPlayer {
        pub fn new() -> Result<Self, String> {
            Self::open_for_device(None)
        }

        pub fn open_for_device(target_id: Option<&str>) -> Result<Self, String> {
            win_rtprio::boost_audio_thread();
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                Self::open_inner(target_id).map_err(|e| format!("打开 WASAPI 播放设备失败：{e}"))
            }
        }

        unsafe fn open_inner(target_id: Option<&str>) -> windows::core::Result<Self> {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let wanted = target_id.map(str::trim).filter(|s| !s.is_empty());
            let dev = if let Some(id_str) = wanted {
                let mut wide: Vec<u16> = id_str.encode_utf16().collect();
                wide.push(0);
                enumerator
                    .GetDevice(PCWSTR(wide.as_ptr()))
                    .or_else(|_| get_default_render_device(&enumerator))?
            } else {
                get_default_render_device(&enumerator)?
            };
            let opened_device_id = mm_device_id(&dev).unwrap_or_default();
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            // 显式声明 AudioCategory_Media，匹配 Windows 媒体声学渲染曲线（避免落入 Other 导致发闷）
            let mut media_cat_ok = false;
            if let Ok(c2) = client.cast::<IAudioClient2>() {
                let props = AudioClientProperties {
                    cbSize: std::mem::size_of::<AudioClientProperties>() as u32,
                    bIsOffload: windows::Win32::Foundation::FALSE,
                    eCategory: AudioCategory_Media,
                    Options: AUDCLNT_STREAMOPTIONS_NONE,
                };
                media_cat_ok = c2.SetClientProperties(&props).is_ok();
            }

            // 复刻 AudioMixing：优先以声卡原生 MixFormat 打开（零 AUTOCONVERTPCM / 零劣质 SRC_DEFAULT_QUALITY）
            let (fmt, native_mode): (RawMixFormat, bool) = if let Ok(mix_ptr) = client.GetMixFormat() {
                let parsed = parse_mix_format(mix_ptr);
                let native_ok = init_shared_render(&client, AUDCLNT_STREAMFLAGS_NOPERSIST_U32, mix_ptr, parsed.rate).is_ok();
                CoTaskMemFree(Some(mix_ptr as *const _));
                if native_ok {
                    (parsed, true)
                } else {
                    let fb_fmt = make_pcm48_stereo_fmt();
                    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                    init_shared_render(&client, flags, &fb_fmt, SAMPLE_RATE)?;
                    (RawMixFormat::default_pcm48_stereo(), false)
                }
            } else {
                let fb_fmt = make_pcm48_stereo_fmt();
                let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
                init_shared_render(&client, flags, &fb_fmt, SAMPLE_RATE)?;
                (RawMixFormat::default_pcm48_stereo(), false)
            };

            let buffer_frames = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            // 按设备真实采样率垫 20ms 静音再 Start，消除首帧欠载 "哒" 声
            let prime = ((u64::from(fmt.rate) * 20) / 1000).min(u64::from(buffer_frames)) as u32;
            if prime > 0 {
                if let Ok(_dst) = render.GetBuffer(prime) {
                    let _ = render.ReleaseBuffer(prime, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
                }
            }
            client.Start()?;
            let resampler = (fmt.rate != SAMPLE_RATE)
                .then(|| SincResampler::new(SAMPLE_RATE, fmt.rate, CHANNELS as usize));
            diag_log(format!(
                "WASAPI_FORMAT dev={} fmt={} ch={} rate={} mask=0x{:x} buf_frames={} native={native_mode} media_cat={media_cat_ok}",
                opened_device_id,
                fmt.fmt_label(),
                fmt.channels,
                fmt.rate,
                fmt.channel_mask,
                buffer_frames
            ));
            Ok(Self {
                client,
                render,
                buffer_frames,
                fmt,
                resampler,
                dither: TpdfDither::new(0xA5A5_5A5A),
                resampled_buf: Vec::with_capacity(FRAME_I16_COUNT * 2),
                mapped_buf: Vec::with_capacity(FRAME_SAMPLES * fmt.channels * 2),
                encode_buf: Vec::with_capacity(FRAME_SAMPLES * fmt.frame_bytes() * 2),
                opened_device_id,
                target_device_id: wanted.map(str::to_owned),
                last_dev_check: Instant::now(),
                native_mode,
            })
        }

        /// 每 ~350ms 检查 Windows 默认输出 (`eConsole`) 或用户指定输出设备是否变化，变化即无感热切换。
        pub fn sync_output_device(&mut self, desired_id: Option<&str>) {
            let norm_desired = desired_id.map(str::trim).filter(|s| !s.is_empty());
            let want_changed = self.target_device_id.as_deref() != norm_desired;
            if !want_changed && self.last_dev_check.elapsed() < Duration::from_millis(350) {
                return;
            }
            self.last_dev_check = Instant::now();
            if want_changed {
                let _ = self.reopen_for(norm_desired);
                return;
            }
            if norm_desired.is_none() {
                if let Some(cur_def) = cached_default_render_device_id() {
                    if !self.opened_device_id.is_empty() && cur_def != self.opened_device_id {
                        if self.reopen_for(None).is_ok() && !cfg!(test) {
                            let _ = crate::lan_share::audio_apply_device_profile_for(&cur_def);
                        }
                    }
                }
            }
        }

        pub fn reopen(&mut self) -> Result<(), String> {
            let target = self.target_device_id.clone();
            self.reopen_for(target.as_deref())
        }

        pub fn reopen_for(&mut self, target_id: Option<&str>) -> Result<(), String> {
            unsafe {
                let _ = self.client.Stop();
                let next = Self::open_inner(target_id).map_err(|e| format!("重连播放设备失败：{e}"))?;
                *self = next;
            }
            Ok(())
        }

        pub fn current_padding_frames(&self) -> u32 {
            unsafe { self.client.GetCurrentPadding().unwrap_or(0) }
        }

        pub fn current_padding_us(&self) -> u64 {
            let pad = self.current_padding_frames();
            (u64::from(pad) * 1_000_000) / u64::from(self.fmt.rate.max(8000))
        }

        pub fn current_padding_ms(&self) -> u16 {
            (self.current_padding_us() / 1000).min(u16::MAX as u64) as u16
        }

        pub fn has_headroom_ms(&self, min_ms: u32) -> bool {
            self.current_padding_us() >= u64::from(min_ms) * 1000
        }

        pub fn is_pad_full_ms(&self, target_ms: u32) -> bool {
            self.current_padding_us() >= u64::from(target_ms) * 1000
        }

        pub fn is_native_mode(&self) -> bool {
            self.native_mode
        }

        pub fn write_f32(&mut self, stereo_48k: &[f32]) -> Result<(), i32> {
            let stereo: &[f32] = if let Some(rs) = self.resampler.as_mut() {
                self.resampled_buf.clear();
                rs.process(stereo_48k, &mut self.resampled_buf);
                if self.resampled_buf.is_empty() {
                    return Ok(());
                }
                &self.resampled_buf
            } else {
                stereo_48k
            };
            let mapped: &[f32] = if self.fmt.channels == CHANNELS as usize {
                stereo
            } else {
                self.mapped_buf.clear();
                channel_map_f32(
                    stereo,
                    CHANNELS as usize,
                    self.fmt.channels,
                    self.fmt.channel_mask,
                    &mut self.mapped_buf,
                );
                &self.mapped_buf
            };
            encode_f32_to_device_bytes(mapped, self.fmt, &mut self.dither, &mut self.encode_buf);
            let frame_bytes = self.fmt.frame_bytes().max(1);
            let total_frames = self.encode_buf.len() / frame_bytes;
            let buf_frames = self.buffer_frames.max(1);
            let min_chunk = ((self.fmt.rate / 200) as usize).max(1); // ~5ms
            let mut offset = 0usize;
            let mut wait_ms = 0u32;
            while offset < total_frames {
                let pad = unsafe { self.client.GetCurrentPadding().map_err(|e| e.code().0)? };
                let free = buf_frames.saturating_sub(pad) as usize;
                let rem = total_frames - offset;
                if free == 0 || free < rem.min(min_chunk) {
                    if wait_ms >= 250 {
                        return Err(0);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                    wait_ms += 2;
                    continue;
                }
                let take = free.min(rem);
                unsafe {
                    let dst = self.render.GetBuffer(take as u32).map_err(|e| e.code().0)?;
                    let byte_off = offset * frame_bytes;
                    let byte_len = take * frame_bytes;
                    std::ptr::copy_nonoverlapping(self.encode_buf[byte_off..].as_ptr(), dst, byte_len);
                    self.render.ReleaseBuffer(take as u32, 0).map_err(|e| e.code().0)?;
                }
                offset += take;
                wait_ms = 0;
            }
            Ok(())
        }

        pub fn write_pcm(&mut self, samples: &[i16]) -> Result<(), i32> {
            let mut f = Vec::with_capacity(samples.len());
            pcm_i16_to_f32(samples, &mut f);
            self.write_f32(&f)
        }

        pub fn is_device_invalidated(code: i32) -> bool {
            code == AUDCLNT_E_DEVICE_INVALIDATED_I32
        }
    }

    impl Drop for WasapiPlayer {
        fn drop(&mut self) { unsafe { let _ = self.client.Stop(); } }
    }
}

#[cfg(not(windows))]
pub mod win_audio {
    use super::{AppVolumeSession, AudioAppItem, AudioOutputDevice};
    use std::sync::atomic::AtomicBool;
    pub fn default_render_device_id() -> Option<String> { None }
    pub fn cached_default_render_device_id() -> Option<String> { None }
    pub fn list_output_devices() -> Vec<AudioOutputDevice> { Vec::new() }
    pub fn list_active_audio_apps() -> Vec<AudioAppItem> { Vec::new() }
    pub fn sample_default_render_peak() -> f32 { 0.0 }
    pub struct AutoAlignMuteRestore;
    pub fn temp_unmute_default_render() -> Result<Option<AutoAlignMuteRestore>, String> { Ok(None) }
    pub fn list_app_volumes() -> Vec<AppVolumeSession> { Vec::new() }
    pub fn set_app_volume(_target_pid: u32, _volume_pct: Option<u8>, _muted: Option<bool>) -> bool { false }
    pub fn capture_mic_mono_48k(_duration_ms: u32, _stop: &AtomicBool) -> Result<Vec<f32>, String> {
        Err("仅 Windows 支持麦克风录音校准".to_owned())
    }
    pub struct WasapiPlayer;
    impl WasapiPlayer {
        pub fn new() -> Result<Self, String> { Err("仅 Windows 支持 WASAPI 音频播放".to_owned()) }
        pub fn open_for_device(_target_id: Option<&str>) -> Result<Self, String> { Self::new() }
        pub fn sync_output_device(&mut self, _desired_id: Option<&str>) {}
        pub fn reopen(&mut self) -> Result<(), String> { Err("仅 Windows 支持".to_owned()) }
        pub fn reopen_for(&mut self, _target_id: Option<&str>) -> Result<(), String> { Err("仅 Windows 支持".to_owned()) }
        pub fn current_padding_frames(&self) -> u32 { 0 }
        pub fn current_padding_us(&self) -> u64 { 0 }
        pub fn current_padding_ms(&self) -> u16 { 0 }
        pub fn has_headroom_ms(&self, _min_ms: u32) -> bool { false }
        pub fn is_pad_full_ms(&self, _target_ms: u32) -> bool { false }
        pub fn is_native_mode(&self) -> bool { false }
        pub fn write_f32(&mut self, _stereo_48k: &[f32]) -> Result<(), i32> { Ok(()) }
        pub fn write_pcm(&mut self, _samples: &[i16]) -> Result<(), i32> { Ok(()) }
        pub fn is_device_invalidated(_code: i32) -> bool { false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mseq5_simultaneous_align_recovers_exact_delay_with_reverb_and_noise() {
        let pulse = acoustic_align::generate_mseq_pulse();
        let period = acoustic_align::MSEQ_PERIOD_SAMPLES;
        for target_delta_ms in [62.5f32, 185.0f32] {
            let mut rec = vec![0.0f32; period * acoustic_align::MSEQ_PULSES];
            let offset_a = 1500usize;
            let offset_b = offset_a + (target_delta_ms * 48.0).round() as usize;
            let reverb_off = 4 * 48; // +4ms early desk reflection (should be ignored!)
            for p in 0..acoustic_align::MSEQ_PULSES {
                let base = p * period;
                for (i, &c) in pulse.iter().enumerate() {
                    rec[base + offset_a + i] += c * 0.85;
                    if base + offset_a + reverb_off + i < rec.len() {
                        rec[base + offset_a + reverb_off + i] += c * 0.25;
                    }
                    if base + offset_b + i < rec.len() {
                        rec[base + offset_b + i] += c * 0.65;
                    }
                }
            }
            let mut rng = 0x9E37_79B9u32;
            for x in rec.iter_mut() {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                *x += ((rng & 0xFFFF) as f32 / 65535.0 - 0.5) * 0.05;
            }
            let res = acoustic_align::analyze_simultaneous_mseq(&rec, &pulse)
                .expect("should detect both speakers across 5 pulses");
            assert!(res.snr_db >= 11.0, "snr_db too low: {}", res.snr_db);
            assert!(
                (res.delta_ms - target_delta_ms).abs() <= 0.5,
                "expected {target_delta_ms}ms, got {}ms (snr={:.1}dB)",
                res.delta_ms,
                res.snr_db
            );
        }
    }

    #[test]
    fn drift_compensator_passthrough_and_micro_resample() {
        let mut dc = DriftCompensator::default();
        let src: Vec<f32> = (0..FRAME_I16_COUNT).map(|i| ((i as f32) * 0.03).sin() * 0.5).collect();
        let mut out = Vec::new();
        // Neutral target is target_ms + 10.0, deadzone is ±15ms => bit-exact passthrough
        dc.update_error_ms(74.0, 50.0);
        assert!((dc.ratio() - 1.0).abs() < 1e-9);
        dc.process_frame(&src, &mut out);
        assert_eq!(out, src);
        // Sustained excess => ratio > 1.0, bounded within +100ppm (≈1.7 cents)
        for _ in 0..80 {
            dc.update_error_ms(110.0, 50.0);
        }
        assert!(dc.ratio() > 1.0 && dc.ratio() <= 1.0001);
        dc.process_frame(&src, &mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(out.len() / 2 >= FRAME_SAMPLES - 2 && out.len() / 2 <= FRAME_SAMPLES + 2);
        // Sustained shallow buffer => gentle refill bounded at -300ppm
        let mut dc_low = DriftCompensator::default();
        for _ in 0..80 {
            dc_low.update_error_ms(10.0, 60.0);
        }
        assert!(dc_low.ratio() < 1.0 && dc_low.ratio() >= 0.9997);
    }

    #[test]
    fn output_stage_blocks_dc_and_soft_limits() {
        let mut stage = OutputStageF32::default();
        let mut dc_buf = vec![0.4f32; FRAME_I16_COUNT];
        for _ in 0..40 {
            stage.process_stereo_frame(&mut dc_buf);
            dc_buf.fill(0.4);
        }
        let mut probe = vec![0.4f32; FRAME_I16_COUNT];
        stage.process_stereo_frame(&mut probe);
        assert!(probe[probe.len() - 1].abs() < 0.25, "DC blocker should attenuate steady DC offset: {}", probe[probe.len() - 1]);

        let mut loud = vec![1.6f32; FRAME_I16_COUNT];
        let mut s2 = OutputStageF32::default();
        s2.process_stereo_frame(&mut loud);
        assert!(s2.agc() < 0.7, "block AGC should pull down loud peaks: {}", s2.agc());
        assert!(loud.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    #[test]
    fn jitter_ring_pad_ticks_emits_smooth_silence() {
        let mut ring = AudioJitterRing::new(55);
        assert_eq!(MIN_SYNC_DELAY_MS, 40);
        let frame = [0.5f32; FRAME_I16_COUNT];
        for seq in 1..=5u32 {
            ring.push_f32(seq, &frame);
        }
        let mut out = [0.0f32; FRAME_I16_COUNT];
        assert!(ring.pop_f32_with_headroom(&mut out, false));
        ring.pad_ticks = 2;
        assert!(ring.pop_f32_with_headroom(&mut out, false));
        assert!(out[0].abs() <= 0.5 && out[FRAME_I16_COUNT - 1].abs() < 1e-5, "first pad tick must fade out cleanly");
        assert!(ring.pop_f32_with_headroom(&mut out, false));
        assert!(out.iter().all(|&v| v == 0.0), "subsequent pad ticks must output silence without advancing read_seq");
        assert_eq!(ring.read_seq, 2);
    }

    #[test]
    fn jitter_ring_safe_floor_protects_against_negative_offset() {
        let mut ring = AudioJitterRing::new(40);
        ring.jitter_us = 18_000.0; // 18ms real Wi-Fi jitter
        assert_eq!(ring.safe_floor_ms(), 54);
        assert!(ring.effective_target_ms() >= 54);
    }

    #[test]
    fn gcc_phat_acoustic_align_recovers_positive_and_negative_lag() {
        let chirp = acoustic_align::generate_log_chirp();
        let gap = acoustic_align::CHIRP_GAP_SAMPLES;
        for target_lag_ms in [142.0f32, -45.0f32] {
            let mut rec = vec![0.0f32; 48_000 * 3];
            let s1 = 12_000usize;
            let s2 = (s1 as isize + gap as isize + (target_lag_ms * 48.0).round() as isize) as usize;
            for (i, &c) in chirp.iter().enumerate() {
                rec[s1 + i] += c * 0.8;
                rec[s2 + i] += c * 0.7;
            }
            // 添加轻微噪声验证抗噪能力
            let mut rng = 0x1234_5678u32;
            for x in rec.iter_mut() {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let n = ((rng & 0xFFFF) as f32 / 65535.0 - 0.5) * 0.03;
                *x += n;
            }
            let res = acoustic_align::gcc_phat_find_two_peaks(&rec, &chirp, gap, -220.0, 520.0)
                .expect("should detect two chirps");
            assert!(
                (res.lag_ms - target_lag_ms).abs() < 0.5,
                "expected {target_lag_ms}ms, got {}ms (conf={})",
                res.lag_ms,
                res.confidence
            );
        }
    }

    #[test]
    fn xor_fec_recovers_any_single_dropped_packet_bit_exact() {
        let packets: Vec<Vec<u8>> = (0..4u8)
            .map(|i| (0..120u8).map(|j| j.wrapping_mul(i + 3).wrapping_add(i * 17)).collect())
            .collect();
        for drop_idx in 0..4usize {
            let mut enc = FecEncoder::default();
            let mut parity_opt = None;
            for (i, p) in packets.iter().enumerate() {
                if let Some(item) = enc.push(100 + i as u32, CODEC_PCM, p) {
                    parity_opt = Some(item);
                }
            }
            let (base, codec, parity) = parity_opt.expect("emit parity on 4th packet");
            assert_eq!(base, 100);
            let mut dec = FecDecoder::default();
            let mut recovered = None;
            for (i, p) in packets.iter().enumerate() {
                if i == drop_idx {
                    continue;
                }
                if let Some(r) = dec.on_data_packet(100 + i as u32, codec, p) {
                    recovered = Some(r);
                }
            }
            if recovered.is_none() {
                recovered = dec.on_fec_packet(base, codec, &parity);
            }
            let (r_seq, r_codec, r_bytes) = recovered.expect("must recover dropped frame");
            assert_eq!(r_seq, 100 + drop_idx as u32);
            assert_eq!(r_codec, CODEC_PCM);
            assert_eq!(r_bytes, packets[drop_idx]);
            assert_eq!(dec.recovered_count, 1);
        }
    }

    #[test]
    fn sound_processor_channel_roles_and_bass_eq() {
        let mut proc = SoundProcessorF32::default();
        let mut warmup = vec![0.0f32; 480];
        let mut lr = vec![0.8f32, -0.4f32, 0.6f32, -0.2f32];
        proc.process_stereo_frame(&mut warmup, ROLE_LEFT_ONLY, EQ_FLAT);
        proc.process_stereo_frame(&mut lr, ROLE_LEFT_ONLY, EQ_FLAT);
        assert_eq!(lr, vec![0.8, 0.0, 0.6, 0.0]);

        let mut rr = vec![0.8f32, -0.4f32, 0.6f32, -0.2f32];
        proc.process_stereo_frame(&mut warmup, ROLE_RIGHT_ONLY, EQ_FLAT);
        proc.process_stereo_frame(&mut rr, ROLE_RIGHT_ONLY, EQ_FLAT);
        assert_eq!(rr, vec![0.0, -0.4, 0.0, -0.2]);

        let mut mm = vec![0.8f32, -0.4f32, 0.6f32, -0.2f32];
        proc.process_stereo_frame(&mut warmup, ROLE_MONO_MIX, EQ_FLAT);
        proc.process_stereo_frame(&mut mm, ROLE_MONO_MIX, EQ_FLAT);
        assert!((mm[0] - 0.2).abs() < 1e-5 && (mm[1] - 0.2).abs() < 1e-5);

        let mut bass_in: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 60.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.2;
                [s, s]
            })
            .collect();
        let mut mid_in: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.2;
                [s, s]
            })
            .collect();
        let tail = FRAME_SAMPLES * 4;
        proc.process_stereo_frame(&mut bass_in, ROLE_STEREO, EQ_BASS);
        let mut proc_mid = SoundProcessorF32::default();
        proc_mid.process_stereo_frame(&mut mid_in, ROLE_STEREO, EQ_BASS);
        let bass_rms: f32 = (bass_in[tail..].iter().map(|v| v * v).sum::<f32>() / (bass_in.len() - tail) as f32).sqrt();
        let mid_rms: f32 = (mid_in[tail..].iter().map(|v| v * v).sum::<f32>() / (mid_in.len() - tail) as f32).sqrt();
        assert!(bass_in.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(bass_rms > mid_rms * 1.25, "expected relative bass boost with preamp headroom: bass={bass_rms}, mid={mid_rms}");
    }

    #[test]
    fn ntp_clock_sync_median_filters_wifi_spikes() {
        let mut cs = ClockSyncEstimator::default();
        let true_offset = 50_000i64; // host is +50ms ahead
        for i in 0..7u64 {
            let t0 = 1_000_000 + i * 1_000_000;
            let rtt = 4_000; // 4ms normal RTT
            let t1 = (t0 + rtt / 2) as i64 + true_offset;
            cs.record(t0, t1 as u64, t0 + rtt);
        }
        // Inject 2 extreme asymmetric Wi-Fi spikes
        cs.record(9_000_000, 9_150_000, 9_200_000);
        cs.record(10_000_000, 10_180_000, 10_250_000);
        assert!(cs.synced());
        assert!((cs.median_offset_us() - true_offset).abs() < 500);
    }

    #[test]
    fn adpcm_stereo_roundtrip_preserves_length_and_sine_snr() {
        let mut src = Vec::with_capacity(FRAME_I16_COUNT);
        for i in 0..FRAME_SAMPLES {
            let t = i as f64 / SAMPLE_RATE as f64;
            let l = ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 14000.0).round() as i16;
            let r = ((2.0 * std::f64::consts::PI * 880.0 * t).sin() * 12000.0).round() as i16;
            src.push(l);
            src.push(r);
        }
        let mut enc = Vec::new();
        encode_adpcm_stereo_frame(&src, &mut enc);
        assert_eq!(enc.len(), ADPCM_FRAME_BYTES);
        let mut dec = Vec::new();
        decode_adpcm_stereo_frame(&enc, &mut dec).unwrap();
        assert_eq!(dec.len(), FRAME_I16_COUNT);
        let mut sig_pow = 0.0f64;
        let mut err_pow = 0.0f64;
        for (&s, &d) in src.iter().zip(dec.iter()) {
            sig_pow += (s as f64) * (s as f64);
            let e = s as f64 - d as f64;
            err_pow += e * e;
        }
        let snr_db = 10.0 * (sig_pow / err_pow.max(1.0)).log10();
        assert!(snr_db > 25.0, "ADPCM SNR too low: {snr_db:.2} dB");
    }

    #[test]
    fn udp_packet_header_and_e2ee_roundtrip() {
        let key = [42u8; 32];
        let payload = [9u8; ADPCM_FRAME_BYTES];
        let hdr = UdpAudioHeader {
            ptype: PTYPE_AUDIO,
            flags: 0,
            codec: CODEC_ADPCM,
            target_ms: 55,
            seq: 777,
            session_id: 0x1122_3344_5566_7788,
            origin_id: 12345,
            payload_len: 0,
        };
        let mut pkt = Vec::new();
        pack_udp_packet(hdr, &payload, Some(&key), &mut pkt).unwrap();
        assert_eq!(pkt.len(), UDP_HEADER_BYTES + ADPCM_FRAME_BYTES + 16);
        let (out_hdr, ct) = unpack_udp_header(&pkt).unwrap();
        assert_eq!(out_hdr.ptype, PTYPE_AUDIO);
        assert_eq!(out_hdr.seq, 777);
        assert_eq!(out_hdr.session_id, 0x1122_3344_5566_7788);
        assert!((out_hdr.flags & FLAG_ENCRYPTED) != 0);
        let dec = decrypt_udp_payload(&pkt, &out_hdr, ct, &key).unwrap();
        assert_eq!(dec, payload);
    }

    #[test]
    fn audio_jitter_ring_prebuffers_trims_and_adapts() {
        let mut ring = AudioJitterRing::new(35);
        let frame = [500i16; FRAME_I16_COUNT];
        let mut out = [0i16; FRAME_I16_COUNT];
        // 防首几秒卡顿预缓冲：下限 40ms（4 帧）攒满再开播，首帧从 0 平滑淡入
        ring.push(1, &frame);
        assert!(!ring.pop(&mut out));
        ring.push(2, &frame);
        assert!(!ring.pop(&mut out));
        ring.push(3, &frame);
        assert!(!ring.pop(&mut out));
        ring.push(4, &frame);
        assert!(ring.pop(&mut out));
        assert!(out[120] > 0 && out[120] < 500, "first frame should fade in smoothly from silence");
        assert_eq!(out[240], 500);
        // Push burst exceeding target + 30ms -> trims excess
        for seq in 5..18u32 {
            ring.push(seq, &frame);
        }
        assert!(ring.pop(&mut out));
        assert!(ring.trimmed > 0);
        // 低延迟档位同样被钳位到 40ms（4 帧）平滑起播，消除首包欠载顿挫
        let mut fast = AudioJitterRing::new(15);
        fast.push(1, &frame);
        assert!(!fast.pop(&mut out));
        fast.push(2, &frame);
        assert!(!fast.pop(&mut out));
        fast.push(3, &frame);
        assert!(!fast.pop(&mut out));
        fast.push(4, &frame);
        assert!(fast.pop(&mut out));
    }

    #[test]
    fn udp_uplink_registration_survives_begin_uplink() {
        let hub = AudioHub::new(true, 35, CODEC_ADPCM);
        let join = hub
            .register_udp_session_mode("Phone".into(), "mobile", "127.0.0.1".into(), CODEC_ADPCM, None, "uplink", true)
            .unwrap();
        assert!(hub.uplink_active.load(Ordering::Acquire));
        let contains = hub
            .udp_sessions
            .lock()
            .unwrap()
            .contains_key(&join.session_id);
        assert!(contains, "uplink session must remain registered after begin_uplink()");
        hub.shutdown();
    }

    #[test]
    fn direct_udp_hub_and_multiout_reconcile() {
        let hub = AudioHub::new(true, 20, CODEC_ADPCM);
        let join = hub
            .register_udp_session_mode("FindX8".into(), "mobile", "127.0.0.1".into(), CODEC_ADPCM, None, "listener", true)
            .unwrap();
        assert!(!join.e2ee);
        assert_eq!(join.target_ms, MIN_SYNC_DELAY_MS);
        hub.configure_multiout(
            true,
            &[
                MultiOutDeviceCfg { device_id: "dev-a".into(), name: "A".into(), gain_pct: 100, delay_ms: 0 },
                MultiOutDeviceCfg { device_id: "dev-b".into(), name: "B".into(), gain_pct: 80, delay_ms: 20 },
            ],
        );
        assert!(hub.multiout.is_active());
        assert_eq!(hub.multiout.worker_count(), 2);
        // Pure gain update preserves worker count without teardown
        hub.configure_multiout(
            true,
            &[
                MultiOutDeviceCfg { device_id: "dev-a".into(), name: "A".into(), gain_pct: 120, delay_ms: 0 },
                MultiOutDeviceCfg { device_id: "dev-b".into(), name: "B".into(), gain_pct: 60, delay_ms: 20 },
            ],
        );
        assert_eq!(hub.multiout.worker_count(), 2);
        hub.shutdown();
        assert!(!hub.multiout.is_active());
    }

    #[test]
    fn audio_hub_fanout_and_backpressure_drop_oldest() {
        let hub = AudioHub::new(true, 55, CODEC_ADPCM);
        let h_adpcm = hub.subscribe("PhoneA".into(), "mobile", "10.0.0.2".into(), CODEC_ADPCM).unwrap();
        let h_pcm = hub.subscribe("PcB".into(), "pc", "10.0.0.3".into(), CODEC_PCM).unwrap();
        assert_eq!(hub.listener_count(), 2);
        let pcm = vec![0i16; FRAME_I16_COUNT];
        for i in 0..(LISTENER_QUEUE_CAP as u64 + 2) {
            hub.publish_pcm(&pcm, 1000 + i * 10_000, false, false);
        }
        let raw_a = h_adpcm.recv_bytes(Duration::from_millis(50)).unwrap();
        let (hdr_a, pay_a) = unpack_audio_frame(&raw_a).unwrap();
        assert_eq!(hdr_a.codec, CODEC_ADPCM);
        assert_eq!(pay_a.len(), ADPCM_FRAME_BYTES);
        assert!(hdr_a.seq >= 3);
        let raw_p = h_pcm.recv_bytes(Duration::from_millis(50)).unwrap();
        let (hdr_p, pay_p) = unpack_audio_frame(&raw_p).unwrap();
        assert_eq!(hdr_p.codec, CODEC_PCM);
        assert_eq!(pay_p.len(), PCM_FRAME_BYTES);
        drop(h_adpcm);
        drop(h_pcm);
        assert_eq!(hub.listener_count(), 0);
    }

    #[test]
    fn udp_audio_hub_hello_and_fanout_work() {
        let hub = AudioHub::new(true, 55, CODEC_ADPCM);
        let key = [19u8; 32];
        let join = hub
            .register_udp_session("FindX8".into(), "mobile", "127.0.0.1".into(), CODEC_ADPCM, Some(key), "listener")
            .unwrap();
        let cli = UdpSocket::bind("127.0.0.1:0").unwrap();
        cli.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let dst: SocketAddr = format!("127.0.0.1:{}", join.udp_port).parse().unwrap();

        let mut pkt = Vec::new();
        pack_udp_packet(
            UdpAudioHeader {
                ptype: PTYPE_HELLO, flags: 0, codec: CODEC_ADPCM, target_ms: 0,
                seq: 1, session_id: join.session_id, origin_id: 0, payload_len: 0,
            },
            &[], None, &mut pkt,
        ).unwrap();
        cli.send_to(&pkt, dst).unwrap();

        let mut rx = [0u8; MAX_UDP_PACKET_BYTES];
        let (n1, _) = cli.recv_from(&mut rx).unwrap();
        let (h1, _) = unpack_udp_header(&rx[..n1]).unwrap();
        assert_eq!(h1.ptype, PTYPE_PONG);

        let pcm = vec![900i16; FRAME_I16_COUNT];
        hub.publish_pcm(&pcm, audio_clock_us(), false, false);
        let (n2, _) = cli.recv_from(&mut rx).unwrap();
        let (h2, ct) = unpack_udp_header(&rx[..n2]).unwrap();
        assert_eq!(h2.ptype, PTYPE_AUDIO);
        let plain = decrypt_udp_payload(&rx[..n2], &h2, ct, &key).unwrap();
        assert_eq!(plain.len(), ADPCM_FRAME_BYTES);
        hub.shutdown();
    }

    #[test]
    fn jitter_ring_waits_for_burst_when_hardware_has_headroom() {
        let mut ring = AudioJitterRing::new(50);
        let frame = [600i16; FRAME_I16_COUNT];
        let mut out = [0i16; FRAME_I16_COUNT];
        // Prime ring with 5 frames (seq 1..=5)
        for seq in 1..=5u32 {
            ring.push(seq, &frame);
        }
        // Drain all 5 frames smoothly while hardware holds cushion
        for _ in 0..5 {
            assert!(ring.pop_with_headroom(&mut out, true));
        }
        assert_eq!(ring.lost, 0);
        // Simulate Android 20ms burst gap while hardware DAC still has >=10ms queued
        assert!(!ring.pop_with_headroom(&mut out, true));
        assert_eq!(ring.lost, 0, "must not fabricate packet loss during in-flight burst gap");
        assert_eq!(ring.read_seq, 6, "read_seq must not race ahead of sender");
        // Next burst arrives in sequence and plays cleanly without reset/loss
        ring.push(6, &frame);
        assert!(ring.pop_with_headroom(&mut out, true));
        assert_eq!(ring.lost, 0);
    }

    #[test]
    fn soft_mix_prevents_hard_clipping() {
        let a = [24_000i16; FRAME_I16_COUNT];
        let b = [24_000i16; FRAME_I16_COUNT];
        let mut out = [0i16; FRAME_I16_COUNT];
        let mut agc = 1.0_f32;
        mix_i16_streams_soft(&[&a, &b], &mut out, &mut agc);
        assert!(agc < 0.8, "AGC should attenuate summed loud signals: {agc}");
        assert!(out[0] > 0);
    }

    fn measure_sine_snr_db(rate: u32, freq: f64, amp: f64, samples: &[f32], ch: usize, skip_frames: usize) -> f64 {
        let total = samples.len() / ch;
        let a = skip_frames.min(total);
        let b = total.saturating_sub(skip_frames);
        assert!(b > a + 128, "not enough frames to measure SNR");
        let mut sc = 0.0f64;
        let mut ss = 0.0f64;
        let mut cc = 0.0f64;
        let mut ssv = 0.0f64;
        let mut sig_p = 0.0f64;
        let mut cs = 0.0f64;
        let w = 2.0 * std::f64::consts::PI * freq / rate as f64;
        for i in a..b {
            let y = samples[i * ch] as f64;
            let c = (w * i as f64).cos();
            let s = (w * i as f64).sin();
            sc += y * c;
            ss += y * s;
            cc += c * c;
            ssv += s * s;
            cs += c * s;
            sig_p += y * y;
        }
        let det = cc * ssv - cs * cs;
        let ac = (sc * ssv - ss * cs) / det;
        let as_ = (ss * cc - sc * cs) / det;
        let fit_amp = (ac * ac + as_ * as_).sqrt();
        assert!((fit_amp - amp).abs() < amp * 0.05, "gain mismatch: fit={fit_amp:.4} exp={amp:.4}");
        let mut err_p = 0.0f64;
        for i in a..b {
            let y = samples[i * ch] as f64;
            let c = (w * i as f64).cos();
            let s = (w * i as f64).sin();
            let e = y - (ac * c + as_ * s);
            err_p += e * e;
        }
        10.0 * (sig_p / err_p.max(1e-18)).log10()
    }

    #[test]
    fn sinc_resampler_44k1_to_48k_and_96k_to_48k_high_snr() {
        for &src_rate in &[44_100u32, 96_000u32] {
            let frames_in = (src_rate / 10) as usize; // 100ms
            let mut input = Vec::with_capacity(frames_in * 2);
            for i in 0..frames_in {
                let v = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / src_rate as f64).sin() * 0.5;
                input.push(v as f32);
                input.push((v * 0.7) as f32);
            }
            let mut rs = SincResampler::new(src_rate, SAMPLE_RATE, 2);
            let mut out = Vec::new();
            // Feed in 10ms chunks to verify zero block-boundary clicks
            for chunk in input.chunks(960) {
                rs.process(chunk, &mut out);
            }
            rs.flush(&mut out);
            let snr = measure_sine_snr_db(SAMPLE_RATE, 1000.0, 0.5, &out, 2, 240);
            assert!(snr > 60.0, "SincResampler {src_rate}->48000 SNR too low: {snr:.2} dB");
        }
    }

    #[test]
    fn channel_map_8ch_mask_places_stereo_only_in_fl_fr() {
        let stereo = vec![0.4f32, -0.6f32, 0.25f32, 0.75f32];
        let mut out = Vec::new();
        // 7.1 surround mask = 0x63F (FL, FR, FC, LFE, BL, BR, SL, SR)
        channel_map_f32(&stereo, 2, 8, 0x63F, &mut out);
        assert_eq!(out.len(), 16);
        assert!((out[0] - 0.4).abs() < 1e-6);
        assert!((out[1] - -0.6).abs() < 1e-6);
        for c in 2..8 {
            assert_eq!(out[c], 0.0, "surround/center/LFE ch {c} must be silent");
        }
        // Non-standard mask where FL/FR aren't first (e.g. bits 0,1,2..7 -> verify downmix folds FC gently)
        let mut back = Vec::new();
        out[2] = 0.2; // FC = 0.2
        channel_map_f32(&out[..8], 8, 2, 0x63F, &mut back);
        assert!((back[0] - (0.4 + 0.2 * std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-5);
        assert!((back[1] - (-0.6 + 0.2 * std::f32::consts::FRAC_1_SQRT_2)).abs() < 1e-5);
    }

    #[test]
    fn pcm_f32_codec_and_tpdf_dither_roundtrip() {
        let mut dither = TpdfDither::default();
        assert_eq!(dither.quantize_i16(0.0), 0);
        assert_eq!(dither.quantize_i16(1e-8), 0);
        assert!(dither.quantize_i16(0.5) > 16000 && dither.quantize_i16(0.5) < 16800);

        let mut src_f32 = vec![0.0f32; FRAME_I16_COUNT];
        for i in 0..FRAME_SAMPLES {
            let v = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.65;
            src_f32[i * 2] = v;
            src_f32[i * 2 + 1] = -v;
        }
        let hub = AudioHub::new(true, 55, CODEC_PCM_F32);
        let h_tcp = hub.subscribe("PcF32".into(), "pc", "10.0.0.9".into(), CODEC_PCM_F32).unwrap();
        let join = hub
            .register_udp_session_mode("PcUdp".into(), "pc", "127.0.0.1".into(), CODEC_PCM_F32, None, "listener", true)
            .unwrap();
        assert_eq!(join.codec, "pcm_f32");
        let cli = UdpSocket::bind("127.0.0.1:0").unwrap();
        cli.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let dst: SocketAddr = format!("127.0.0.1:{}", join.udp_port).parse().unwrap();
        let mut pkt = Vec::new();
        pack_udp_packet(
            UdpAudioHeader {
                ptype: PTYPE_HELLO, flags: 0, codec: CODEC_PCM_F32, target_ms: 0,
                seq: 1, session_id: join.session_id, origin_id: 0, payload_len: 0,
            },
            &[], None, &mut pkt,
        ).unwrap();
        cli.send_to(&pkt, dst).unwrap();
        let mut rx = [0u8; MAX_UDP_PACKET_BYTES];
        let _ = cli.recv_from(&mut rx).unwrap(); // PONG

        hub.publish_f32(&src_f32, 4242, false, false);
        let (n_udp, _) = cli.recv_from(&mut rx).unwrap();
        let (hu, pu) = unpack_udp_header(&rx[..n_udp]).unwrap();
        assert_eq!(hu.codec, CODEC_PCM_F32);
        assert_eq!(pu.len(), PCM_F32_FRAME_BYTES);
        let mut dec_u = Vec::new();
        decode_payload_to_f32(hu.codec, pu, &mut dec_u).unwrap();
        assert_eq!(dec_u, src_f32);

        let tcp_raw = h_tcp.recv_bytes(Duration::from_millis(200)).unwrap();
        let (ht, pt) = unpack_audio_frame(&tcp_raw).unwrap();
        assert_eq!(ht.codec, CODEC_PCM_F32);
        let mut dec_t = Vec::new();
        decode_payload_to_f32(ht.codec, pt, &mut dec_t).unwrap();
        assert_eq!(dec_t, src_f32);

        drop(h_tcp);
        hub.shutdown();
    }

    #[test]
    fn adpcm_high_amplitude_fast_transient_snr_improved() {
        let mut src = Vec::with_capacity(FRAME_I16_COUNT);
        for i in 0..FRAME_SAMPLES {
            let t = i as f64 / SAMPLE_RATE as f64;
            let l = ((2.0 * std::f64::consts::PI * 3000.0 * t).sin() * 22000.0).round() as i16;
            let r = ((2.0 * std::f64::consts::PI * 3000.0 * t).cos() * 22000.0).round() as i16;
            src.push(l);
            src.push(r);
        }
        let mut enc = Vec::new();
        encode_adpcm_stereo_frame(&src, &mut enc);
        assert!(enc[2] > 0 && enc[6] > 0, "initial IMA step index should track fast transient");
        let mut dec = Vec::new();
        decode_adpcm_stereo_frame(&enc, &mut dec).unwrap();
        let mut sig_pow = 0.0f64;
        let mut err_pow = 0.0f64;
        for (&s, &d) in src.iter().zip(dec.iter()) {
            sig_pow += (s as f64) * (s as f64);
            let e = s as f64 - d as f64;
            err_pow += e * e;
        }
        let snr_db = 10.0 * (sig_pow / err_pow.max(1.0)).log10();
        assert!(snr_db > 24.0, "High-amplitude 3kHz ADPCM SNR too low: {snr_db:.2} dB");
    }

    #[test]
    fn udp_listener_deduplicates_same_device_reconnect() {
        let hub = AudioHub::new(true, 55, CODEC_PCM);
        let j1 = hub
            .register_udp_session_mode("WIN-TEST".into(), "pc", "10.1.1.2".into(), CODEC_PCM, None, "listener", true)
            .unwrap();
        let j2 = hub
            .register_udp_session_mode("WIN-TEST".into(), "pc", "10.1.1.2".into(), CODEC_PCM_F32, None, "listener", true)
            .unwrap();
        let j3 = hub
            .register_udp_session_mode("OTHER-PC".into(), "pc", "10.1.1.3".into(), CODEC_PCM, None, "listener", true)
            .unwrap();
        assert_eq!(hub.listener_count(), 2, "duplicate reconnect from same device must replace stale listener");
        let map = hub.udp_sessions.lock().unwrap();
        assert!(!map.contains_key(&j1.session_id));
        assert!(map.contains_key(&j2.session_id));
        assert!(map.contains_key(&j3.session_id));
        drop(map);
        hub.shutdown();
    }

    #[test]
    fn gain_ramp_smoothly_interpolates_without_steps_and_soft_limits() {
        let mut ramp = GainRampF32::default();
        let mut buf = [0.8f32; FRAME_I16_COUNT];
        ramp.apply_stereo_frame(&mut buf, 1.5);
        assert!((buf[0] - 0.8).abs() < 1e-4, "ramp must start smoothly from previous gain");
        assert!(buf[FRAME_I16_COUNT - 1] <= 0.99, "soft limiter must prevent clipping above 1.0");
        assert!(buf[FRAME_I16_COUNT - 1] > buf[0], "ramp must climb toward boosted target");
        let mut mute_buf = [0.5f32; FRAME_I16_COUNT];
        ramp.apply_stereo_frame(&mut mute_buf, 0.0);
        assert!(mute_buf[FRAME_I16_COUNT - 1].abs() < 0.01, "ramp to mute must fade cleanly near zero");
    }

    #[test]
    fn jitter_ring_supports_500ms_calibration_offset() {
        let mut ring = AudioJitterRing::new(500);
        assert_eq!(ring.effective_target_ms(), 500);
        let frame = [0.25f32; FRAME_I16_COUNT];
        for seq in 1..=52u32 {
            ring.push_f32(seq, &frame);
        }
        assert!(ring.buffered_ms() >= 500);
        let mut out = [0.0f32; FRAME_I16_COUNT];
        assert!(ring.pop_f32_with_headroom(&mut out, false));
    }

    #[test]
    fn udp_ctrl_volume_packet_reaches_listener_session() {
        let hub = AudioHub::new(true, 55, CODEC_PCM_F32);
        let join = hub
            .register_udp_session_mode("PhoneCtrl".into(), "mobile", "127.0.0.1".into(), CODEC_PCM_F32, None, "listener", true)
            .unwrap();
        let cli = UdpSocket::bind("127.0.0.1:0").unwrap();
        cli.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let dst: SocketAddr = format!("127.0.0.1:{}", join.udp_port).parse().unwrap();
        let mut pkt = Vec::new();
        pack_udp_packet(
            UdpAudioHeader {
                ptype: PTYPE_HELLO, flags: 0, codec: CODEC_PCM_F32, target_ms: 0,
                seq: 1, session_id: join.session_id, origin_id: 0, payload_len: 0,
            },
            &[], None, &mut pkt,
        ).unwrap();
        cli.send_to(&pkt, dst).unwrap();
        let mut rx = [0u8; MAX_UDP_PACKET_BYTES];
        let _ = cli.recv_from(&mut rx).unwrap(); // PONG

        assert!(hub.set_session_volume(&format!("udp-{}", join.session_id), 65, true));
        let (n, _) = cli.recv_from(&mut rx).unwrap();
        let (h, pay) = unpack_udp_header(&rx[..n]).unwrap();
        assert_eq!(h.ptype, PTYPE_CTRL);
        let v: serde_json::Value = serde_json::from_slice(pay).unwrap();
        assert_eq!(v["gain_pct"].as_u64(), Some(65));
        assert_eq!(v["muted"].as_bool(), Some(true));
        hub.shutdown();
    }

    #[test]
    fn sound_processor_subwoofer_and_karaoke_dsp() {
        let mut proc = SoundProcessorF32::default();
        // Low 60Hz vs High 4kHz through subwoofer LPF
        let mut low_in: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 60.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.4;
                [s, s]
            })
            .collect();
        let mut high_in: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 4000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.4;
                [s, s]
            })
            .collect();
        proc.process_stereo_frame(&mut low_in, ROLE_SUBWOOFER, EQ_FLAT);
        let mut proc_hi = SoundProcessorF32::default();
        proc_hi.process_stereo_frame(&mut high_in, ROLE_SUBWOOFER, EQ_FLAT);
        let tail = FRAME_SAMPLES * 4;
        let low_rms: f32 = (low_in[tail..].iter().map(|v| v * v).sum::<f32>() / (low_in.len() - tail) as f32).sqrt();
        let hi_rms: f32 = (high_in[tail..].iter().map(|v| v * v).sum::<f32>() / (high_in.len() - tail) as f32).sqrt();
        assert!(low_rms > hi_rms * 8.0, "subwoofer LPF must keep 60Hz and crush 4kHz: low={low_rms}, hi={hi_rms}");

        // Center-panned 1kHz vocal vs side-panned 1kHz guitar through karaoke vocal remover
        let mut vocal: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        let mut side: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, -s]
            })
            .collect();
        let mut pk1 = SoundProcessorF32::default();
        let mut pk2 = SoundProcessorF32::default();
        let mut pk_bass = SoundProcessorF32::default();
        let mut bass_vocal: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 80.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        pk1.process_stereo_frame(&mut vocal, ROLE_KARAOKE, EQ_FLAT);
        pk2.process_stereo_frame(&mut side, ROLE_KARAOKE, EQ_FLAT);
        pk_bass.process_stereo_frame(&mut bass_vocal, ROLE_KARAOKE, EQ_FLAT);
        let v_rms: f32 = (vocal[tail..].iter().map(|v| v * v).sum::<f32>() / (vocal.len() - tail) as f32).sqrt();
        let s_rms: f32 = (side[tail..].iter().map(|v| v * v).sum::<f32>() / (side.len() - tail) as f32).sqrt();
        let b_rms: f32 = (bass_vocal[tail..].iter().map(|v| v * v).sum::<f32>() / (bass_vocal.len() - tail) as f32).sqrt();
        assert!(s_rms > v_rms * 5.0, "karaoke must attenuate center vocal and keep stereo side: side={s_rms}, vocal={v_rms}");
        assert!(b_rms > v_rms * 3.0, "karaoke must preserve center bassline: bass={b_rms}, vocal={v_rms}");
        let mut hi_vocal: Vec<f32> = (0..FRAME_SAMPLES * 4)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * 8000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.5;
                [s, s]
            })
            .collect();
        let mut pk_hi = SoundProcessorF32::default();
        pk_hi.process_stereo_frame(&mut hi_vocal, ROLE_KARAOKE, EQ_FLAT);
        let h_rms: f32 = (hi_vocal[tail..].iter().map(|v| v * v).sum::<f32>() / (hi_vocal.len() - tail) as f32).sqrt();
        assert!(h_rms > v_rms * 3.0, "karaoke must preserve airy treble: hi={h_rms}, vocal={v_rms}");
        assert!(soft_limit_f32(2.5) <= 0.995 && soft_limit_f32(-2.5) >= -0.995);

        // Verify peer role matching works for IP/name/id_label and stores canonical keys
        let hub = AudioHub::new(true, 35, CODEC_PCM_F32);
        let join = hub
            .register_udp_session("PKJ110".into(), "mobile", "10.0.0.9".into(), CODEC_PCM_F32, None, "listener")
            .unwrap();
        let _ = join;
        assert!(hub.set_peer_role("10.0.0.9", ROLE_SUBWOOFER));
        assert_eq!(hub.peer_role("10.0.0.9"), ROLE_SUBWOOFER);
        assert_eq!(hub.peer_role("PKJ110"), ROLE_SUBWOOFER);
        hub.shutdown();

        // Non-panicking app volume mixer smoke test
        let _ = win_audio::list_app_volumes();
        assert!(!win_audio::set_app_volume(0, Some(50), None));
    }

    #[test]
    fn quality_probe_detects_muffled_tilt_and_builds_valid_wav() {
        let n_frames = 4096 * 3;
        let mut flat = Vec::with_capacity(n_frames * 2);
        let mut muffled = Vec::with_capacity(n_frames * 2);
        let mut lp = 0.0f32;
        for i in 0..n_frames {
            let t = i as f32 / SAMPLE_RATE as f32;
            // Mid (1kHz) + High (8kHz) equal amplitude
            let mid = (2.0 * std::f32::consts::PI * 1000.0 * t).sin() * 0.25;
            let hi = (2.0 * std::f32::consts::PI * 8000.0 * t).sin() * 0.25;
            let s = mid + hi;
            flat.push(s);
            flat.push(s);
            // Simple cascaded one-pole low-pass mimicking severe muffling
            lp += 0.14 * (s - lp);
            muffled.push(lp);
            muffled.push(lp);
        }
        let r_flat = analyze_quality_probe(&flat).expect("flat probe");
        let r_muf = analyze_quality_probe(&muffled).expect("muffled probe");
        assert!(r_flat.high_mid_tilt_db > -5.0, "flat tilt should be near 0dB: {}", r_flat.high_mid_tilt_db);
        assert!(r_muf.high_mid_tilt_db < -12.0, "muffled tilt should be strongly negative: {}", r_muf.high_mid_tilt_db);
        let wav = build_wav_i16_stereo(&flat[..4096 * 2], SAMPLE_RATE);
        assert!(wav.starts_with(b"RIFF") && &wav[8..12] == b"WAVE");
        assert_eq!(wav.len(), 44 + 4096 * 4);
    }

    #[test]
    fn kick_listeners_matching_drops_target_only() {
        let hub = AudioHub::new(true, 40, CODEC_PCM);
        let _ = hub.register_udp_session("PKJ110".into(), "mobile", "10.0.0.10".into(), CODEC_PCM, None, "listener").unwrap();
        let _ = hub.register_udp_session("PC-B".into(), "pc", "10.0.0.11".into(), CODEC_PCM, None, "listener").unwrap();
        assert_eq!(hub.listener_count(), 2);
        hub.kick_listeners_matching("pkj110");
        assert_eq!(hub.listener_count(), 1);
        hub.kick_listeners_for_ip("10.0.0.11");
        assert_eq!(hub.listener_count(), 0);
        hub.shutdown();
    }
}
