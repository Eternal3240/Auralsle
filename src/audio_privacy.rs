//! 麦克风 / 摄像头实时占用检测、默认麦克风一键静音与音频输出快捷切换。
//!
//! - Windows 下通过 `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore`
//!   检测 `LastUsedTimeStop == 0` 的活跃条目，零驱动开销判断麦克风 / 摄像头是否正被应用占用；
//! - 通过 CoreAudio `IAudioEndpointVolume` 读取/切换默认录音设备的静音状态；
//! - 所有轮询均在独立低频后台线程中完成，UI 线程仅读取无锁缓存快照。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrivacySnapshot {
    pub mic_active: bool,
    pub cam_active: bool,
    pub mic_muted: bool,
}

static MIC_ACTIVE: AtomicBool = AtomicBool::new(false);
static CAM_ACTIVE: AtomicBool = AtomicBool::new(false);
static MIC_MUTED: AtomicBool = AtomicBool::new(false);
static STARTED: OnceLock<()> = OnceLock::new();

fn ensure_poller_started() {
    if cfg!(test) {
        return;
    }
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("auralsle-privacy-poller".into())
            .spawn(|| loop {
                let snap = platform::poll_now();
                MIC_ACTIVE.store(snap.mic_active, Ordering::Relaxed);
                CAM_ACTIVE.store(snap.cam_active, Ordering::Relaxed);
                MIC_MUTED.store(snap.mic_muted, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(2500));
            });
    });
}

/// 获取最新的麦克风 / 摄像头占用与静音状态（非阻塞）。
pub fn snapshot() -> PrivacySnapshot {
    ensure_poller_started();
    PrivacySnapshot {
        mic_active: MIC_ACTIVE.load(Ordering::Relaxed),
        cam_active: CAM_ACTIVE.load(Ordering::Relaxed),
        mic_muted: MIC_MUTED.load(Ordering::Relaxed),
    }
}

/// 切换默认麦克风静音状态并返回切换后的静音状态。
pub fn toggle_mic_mute() -> bool {
    let next = !MIC_MUTED.load(Ordering::Relaxed);
    MIC_MUTED.store(next, Ordering::Relaxed);
    if !cfg!(test) {
        let _ = std::thread::Builder::new()
            .name("auralsle-mic-mute".into())
            .spawn(move || {
                let actual = platform::set_default_mic_mute(next);
                MIC_MUTED.store(actual, Ordering::Relaxed);
            });
    }
    next
}

/// 打开系统音频输出设备快速切换面板（Windows `ms-settings:sound`）。
pub fn open_audio_output_switcher() {
    if cfg!(test) {
        return;
    }
    platform::open_sound_settings();
}

#[cfg(windows)]
mod platform {
    use super::PrivacySnapshot;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, REG_VALUE_TYPE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn key_has_active_session(root: HKEY, subkey: &str, depth: u8) -> bool {
        let wide = to_wide(subkey);
        let mut hkey = HKEY::default();
        let ok = unsafe {
            RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), 0, KEY_READ, &mut hkey).is_ok()
        };
        if !ok {
            return false;
        }
        let mut active = false;
        let stop_name = to_wide("LastUsedTimeStop");
        let start_name = to_wide("LastUsedTimeStart");
        let mut val_type = REG_VALUE_TYPE::default();
        let mut stop_val: u64 = 1;
        let mut cb = std::mem::size_of::<u64>() as u32;
        let has_stop = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(stop_name.as_ptr()),
                None,
                Some(&mut val_type),
                Some(&mut stop_val as *mut u64 as *mut u8),
                Some(&mut cb),
            )
            .is_ok()
        };
        if has_stop && stop_val == 0 {
            let mut start_val: u64 = 0;
            let mut cb2 = std::mem::size_of::<u64>() as u32;
            let has_start = unsafe {
                RegQueryValueExW(
                    hkey,
                    PCWSTR(start_name.as_ptr()),
                    None,
                    Some(&mut val_type),
                    Some(&mut start_val as *mut u64 as *mut u8),
                    Some(&mut cb2),
                )
                .is_ok()
            };
            if has_start && start_val > 0 {
                active = true;
            }
        }
        if !active && depth < 2 {
            let mut idx = 0u32;
            let mut buf = [0u16; 260];
            loop {
                let mut len = buf.len() as u32;
                let res = unsafe {
                    RegEnumKeyExW(
                        hkey,
                        idx,
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                        None,
                        PWSTR::null(),
                        None,
                        None,
                    )
                };
                if res.is_err() {
                    break;
                }
                let child = String::from_utf16_lossy(&buf[..len as usize]);
                if key_has_active_session(hkey, &child, depth + 1) {
                    active = true;
                    break;
                }
                idx += 1;
            }
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        active
    }

    fn default_mic_muted() -> bool {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return false;
            };
            let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) else {
                return false;
            };
            let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
                return false;
            };
            vol.GetMute().map(|b| b.as_bool()).unwrap_or(false)
        }
    }

    pub fn set_default_mic_mute(mute: bool) -> bool {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return mute;
            };
            let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) else {
                return mute;
            };
            let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
                return mute;
            };
            let _ = vol.SetMute(mute, std::ptr::null());
            vol.GetMute().map(|b| b.as_bool()).unwrap_or(mute)
        }
    }

    pub fn poll_now() -> PrivacySnapshot {
        let mic_active = key_has_active_session(
            HKEY_CURRENT_USER,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone",
            0,
        );
        let cam_active = key_has_active_session(
            HKEY_CURRENT_USER,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam",
            0,
        );
        let mic_muted = default_mic_muted();
        PrivacySnapshot {
            mic_active,
            cam_active,
            mic_muted,
        }
    }

    pub fn open_sound_settings() {
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.arg("ms-settings:sound");
        let _ = crate::child_process::spawn(&mut cmd);
    }
}

#[cfg(not(windows))]
mod platform {
    use super::PrivacySnapshot;
    pub fn poll_now() -> PrivacySnapshot {
        PrivacySnapshot::default()
    }
    pub fn set_default_mic_mute(mute: bool) -> bool {
        mute
    }
    pub fn open_sound_settings() {}
}
