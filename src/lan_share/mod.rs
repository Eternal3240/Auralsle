//! 灵屿局域网快传模块（PC ↔ PC 加密直传 + 手机零安装 PWA 扫码 + 快捷指令 API + 图文剪贴板双向共享）。

pub mod audio_sync;
pub mod protocol;
pub mod qr;
pub mod screen_stream;
pub mod server;
pub mod ui;

use protocol::{
    add_windows_firewall_rules_elevated, check_windows_firewall_allowed,
    compress_clipboard_image_if_needed, default_device_name, default_receive_dir,
    detect_lan_interface_labels, detect_lan_interfaces, encode_rgba_for_clipboard_sync, format_bytes, is_usable_lan_ipv4,
    lan_http_agent, os_label, pack_folder_to_temp_zip, pair_with_peer, probe_peer,
    push_clipboard_to_peer, random_hex, random_pin_6, random_token_url_safe, sanitize_filename,
    scan_lan_subnet, send_file_to_peer_cancellable, send_files_to_localsend_peer_cancellable,
    sha256_hex, LocalIdentity, OnlinePeer, PeerProtocol,
    TrustedPeer, DEFAULT_HTTP_PORT, MAX_CLIP_IMAGE_BYTES, MAX_CLIP_TEXT_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const CONFIG_FILE: &str = "lan-share.json";
const MAX_OUTBOX: usize = 20;
const MAX_CLIPS: usize = 16;
const MAX_TRANSFERS: usize = 24;
const ECHO_TTL_SECS: u64 = 10;
/// 显式广播到「手机快传队列 + 所有在线已配对电脑」（仅用于共享置物架镜像等明确群发场景）。
pub const TARGET_ALL_PEERS: &str = "__all_peers__";

#[derive(Clone, Debug)]
pub struct PendingPeerPairRequest {
    pub id: String,
    pub peer_id: String,
    pub name: String,
    pub os: String,
    pub addr: String,
    pub remote_ip: String,
    pub status: String, // "pending" | "approved" | "rejected"
    pub psk_b64: Option<String>,
    pub created_at: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedMobile {
    pub id: String,
    pub name: String,
    pub token: String,
    pub added_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingTrustRequest {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub created_at: String,
    #[serde(skip_serializing)]
    pub status: String, // "pending" | "approved" | "rejected"
    #[serde(skip_serializing)]
    pub issued_token: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAiAsk {
    pub id: u64,
    pub tool: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTodoItem {
    pub index: usize,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAiAgent {
    pub tool: String,
    pub project: String,
    pub state: String,
    pub elapsed_secs: u64,
    pub step: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteAiQuotaWindow {
    pub label: String,
    #[serde(default)]
    pub remaining_pct: Option<f32>,
    #[serde(default)]
    pub value_text: String,
    #[serde(default)]
    pub reset_text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteAiQuota {
    pub id: String,
    pub provider: String,
    pub alias: String,
    pub plan: String,
    #[serde(default)]
    pub accent_rgb: [u8; 3],
    #[serde(default)]
    pub windows: Vec<RemoteAiQuotaWindow>,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub busy: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteSnapshot {
    pub cpu_temp: Option<f32>,
    pub cpu_pct: Option<f32>,
    #[serde(default)]
    pub cpu_watts: Option<f32>,
    #[serde(default)]
    pub cpu_mhz: Option<f32>,
    #[serde(default)]
    pub cpu_cores: Vec<u8>,
    pub ram_pct: Option<f32>,
    #[serde(default)]
    pub ram_used_mb: Option<u64>,
    #[serde(default)]
    pub ram_total_mb: Option<u64>,
    pub gpu_pct: Option<f32>,
    pub gpu_temp: Option<f32>,
    #[serde(default)]
    pub gpu_name: String,
    #[serde(default)]
    pub gpu_watts: Option<f32>,
    #[serde(default)]
    pub vram_used_mb: Option<u64>,
    #[serde(default)]
    pub vram_total_mb: Option<u64>,
    #[serde(default)]
    pub disk_read_bps: Option<u64>,
    #[serde(default)]
    pub disk_write_bps: Option<u64>,
    #[serde(default)]
    pub disk_active_pct: Option<f32>,
    pub net_down_bps: Option<u64>,
    pub net_up_bps: Option<u64>,
    pub power_w: Option<f32>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub device_name: String,
    pub media_title: String,
    pub media_artist: String,
    pub media_playing: bool,
    #[serde(default)]
    pub media_lyric: String,
    #[serde(default)]
    pub media_lyric_sub: String,
    #[serde(default)]
    pub media_pos_ms: u64,
    #[serde(default)]
    pub media_dur_ms: u64,
    #[serde(default)]
    pub media_cover_hash: String,
    pub volume_pct: Option<u8>,
    pub volume_muted: bool,
    #[serde(default)]
    pub brightness_pct: Option<u8>,
    pub pending_asks: Vec<RemoteAiAsk>,
    pub pet_state: String,
    #[serde(default)]
    pub pet_shape: u8,
    #[serde(default)]
    pub pet_color_rgb: [u8; 3],
    #[serde(default)]
    pub pet_face_style: u8,
    #[serde(default)]
    pub pet_hat_style: u8,
    #[serde(default)]
    pub pet_headphone_style: u8,
    #[serde(default)]
    pub pet_outline_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub pet_ink_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub pet_ai_buddy_shape: u8,
    #[serde(default)]
    pub pet_ai_buddy_enabled: bool,
    #[serde(default)]
    pub pet_affinity: u32,
    #[serde(default)]
    pub pet_companion_days: u32,
    #[serde(default)]
    pub pet_today_interactions: u32,
    #[serde(default)]
    pub pet_sleeping: bool,
    #[serde(default)]
    pub pet_on_phone: bool,
    #[serde(default)]
    pub pet_fish_caught: u32,
    #[serde(default)]
    pub pet_fish_species_count: u32,
    #[serde(default)]
    pub pet_pong_best: u32,
    #[serde(default)]
    pub ambient_rgb: [u8; 3],
    #[serde(default)]
    pub ambient_alpha: f32,
    #[serde(default)]
    pub audio_peak: f32,
    #[serde(default)]
    pub audio_bass: f32,
    pub pomo_running: bool,
    pub pomo_phase: String,
    pub pomo_remaining_secs: u32,
    pub pomo_total_secs: u32,
    pub water_drunk_ml: u32,
    pub water_goal_ml: u32,
    pub todos: Vec<RemoteTodoItem>,
    pub mac_addr: Option<String>,
    #[serde(default)]
    pub ai_agents: Vec<RemoteAiAgent>,
    #[serde(default)]
    pub ai_conflicts: Vec<String>,
    #[serde(default)]
    pub ai_quotas: Vec<RemoteAiQuota>,
    #[serde(default)]
    pub pc_dnd: bool,
    #[serde(default)]
    pub audio_listeners: u8,
    #[serde(default)]
    pub audio_uplink_from: String,
    #[serde(default)]
    pub audio_sync_delay_ms: u16,
    #[serde(default)]
    pub screen_locked: bool,
    #[serde(default)]
    pub hangup_active: bool,
    #[serde(default)]
    pub unlock_helper_ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyPresence {
    pub from_id: String,
    pub from_name: String,
    pub activity: String, // "idle" | "coding" | "focus" | "water" | "music"
    pub focus_remaining_secs: u32,
    pub updated_unix: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanShareConfig {
    pub device_id: String,
    pub device_fingerprint: String,
    pub device_name: String,
    pub port: u16,
    pub preferred_ip: String,
    pub mobile_token: String,
    pub clipboard_sync_enabled: bool,
    pub clipboard_sync_images: bool,
    pub clipboard_privacy_filter: bool,
    pub receive_dir: String,
    pub auto_add_to_shelf: bool,
    pub trusted_peers: Vec<TrustedPeer>,
    // #1 跨屏传送门
    pub portal_enabled: bool,
    pub portal_edge: u8, // 0 = 右边缘, 1 = 左边缘
    pub portal_target_peer_id: String,
    pub portal_auto_unzip: bool,
    pub shared_shelf_enabled: bool,
    // #6 手机遥控 PWA 2.0 信任设备与分级权限
    pub trusted_mobiles: Vec<TrustedMobile>,
    pub mobile_power_control_for_guests: bool,
    // #8 共享自习室 / 双人同频专注岛
    pub study_room_enabled: bool,
    pub study_room_mode: u8, // 0 = 局域网直连, 1 = 自定义 HTTP 中继
    pub study_room_relay_url: String,
    pub study_room_code: String,
    pub study_room_peer_id: String,
    // 多设备音频同步与共享（AudioMixing 对等角色/路由模型）
    pub audio_share_enabled: bool,
    pub audio_sync_delay_ms: u16,
    pub audio_default_codec: u8, // 0 = PCM16 无损, 1 = IMA-ADPCM 省流, 2 = PCM 32-bit 原声
    pub audio_codec_v2_migrated: bool,
    pub audio_codec_v3_migrated: bool,
    #[serde(default)]
    pub audio_codec_v4_migrated: bool,
    #[serde(default)]
    pub audio_eq_v5_migrated: bool,
    #[serde(default)]
    pub audio_auto_accept_offer: bool,
    pub audio_local_offset_ms: i16,
    pub audio_output_device_id: String,
    pub audio_multiout_enabled: bool,
    pub audio_multiout_devices: Vec<audio_sync::MultiOutDeviceCfg>,
    pub audio_capture_source: u8, // 0 = 本机系统声音(Loopback), 1 = 麦克风, 2 = 指定应用(PROCESS_LOOPBACK)
    #[serde(default)]
    pub audio_capture_pid: u32,
    #[serde(default)]
    pub audio_capture_app_name: String,
    #[serde(default = "default_true")]
    pub audio_fec_enabled: bool,
    #[serde(default = "default_true")]
    pub audio_clean_loopback: bool,
    #[serde(default)]
    pub audio_channel_role: u8, // 0=立体声 1=左声道 2=右声道 3=合声
    #[serde(default)]
    pub audio_eq_preset: u8,    // 0=原声 1=低音 2=人声 3=通透 4=影院 5=夜间
    #[serde(default)]
    pub audio_device_profiles: HashMap<String, AudioDeviceProfile>,
    #[serde(skip)]
    pub audio_send_muted: bool,   // 静音送音（仅本次会话生效，重启自动恢复本机发声）
    pub audio_broadcast_mode: u8, // 0 = 点对点/空闲, 1 = 广播本机声音, 2 = 只听主机（1 与 2 严格互斥）
    pub audio_send_targets: Vec<String>,
    pub audio_listen_sources: Vec<String>,
    #[serde(default = "default_audio_gain_pct")]
    pub audio_recv_gain_pct: u16,
    #[serde(default)]
    pub audio_recv_muted: bool,
    #[serde(default)]
    pub audio_peer_volumes: HashMap<String, u16>,
    #[serde(default)]
    pub audio_peer_mutes: HashMap<String, bool>,
    #[serde(default)]
    pub audio_peer_roles: HashMap<String, u8>,
    // v6.20 离席自动锁屏与唤醒（严格遵守 Windows 安全边界，绝不绕过 LogonUI）
    #[serde(default)]
    pub proximity_auto_lock: bool,
    #[serde(default = "default_proximity_secs")]
    pub proximity_timeout_secs: u16,
    #[serde(default = "default_true")]
    pub proximity_pause_media: bool,
    #[serde(default)]
    pub proximity_auto_resume: bool,
    // v6.2.0 LocalSend 本机共存策略：0=智能共存(推荐，不占TCP 53317)，1=完整兼容(仅本机未运行LocalSend时监听53317)，2=关闭LocalSend互通
    #[serde(default)]
    pub localsend_compat_mode: u8,
    // v6.2.1 纯黑息屏时是否额外发送硬件 DPMS 断电信号（SC_MONITORPOWER=2）；现代待机(S0)笔记本默认关闭以避免触发自动锁屏
    #[serde(default)]
    pub hangup_dpms_off: bool,
}

fn default_proximity_secs() -> u16 {
    45
}

fn default_audio_gain_pct() -> u16 {
    100
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceProfile {
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub offset_ms: i16,
    #[serde(default = "default_audio_gain_pct")]
    pub gain_pct: u16,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub channel_role: u8,
    #[serde(default)]
    pub eq_preset: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncedSongInfo {
    #[serde(default)]
    pub source_device: String,
    #[serde(default)]
    pub source_peer_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub position_secs: f64,
    #[serde(default)]
    pub duration_secs: f64,
    #[serde(default)]
    pub position_ms: u64,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub lyric_line: String,
    #[serde(default)]
    pub lyric_sub: String,
    #[serde(default)]
    pub lyric_hash: String,
    #[serde(default)]
    pub cover_hash: String,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub cover_b64: Option<String>,
    #[serde(default)]
    pub updated_unix_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncedLyricsPayload {
    #[serde(rename = "songName", default)]
    pub song_name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(rename = "songId", default)]
    pub song_id: String,
    #[serde(rename = "lyricType", default)]
    pub lyric_type: u8,
    #[serde(default)]
    pub lyric: String,
    #[serde(rename = "rawLyric", default)]
    pub raw_lyric: String,
    #[serde(rename = "translationLyric", default)]
    pub translation_lyric: String,
    #[serde(rename = "noLyric", default)]
    pub no_lyric: bool,
    #[serde(rename = "noLyricReason", default)]
    pub no_lyric_reason: String,
}

impl Default for LanShareConfig {
    fn default() -> Self {
        let device_id = random_hex(8);
        let device_fingerprint = sha256_hex(format!("auraisle-fp-v1|{device_id}|{}", random_hex(16)).as_bytes());
        Self {
            device_id,
            device_fingerprint,
            device_name: default_device_name(),
            port: DEFAULT_HTTP_PORT,
            preferred_ip: String::new(),
            mobile_token: random_token_url_safe(),
            clipboard_sync_enabled: true,
            clipboard_sync_images: true,
            clipboard_privacy_filter: true,
            receive_dir: String::new(),
            auto_add_to_shelf: true,
            trusted_peers: Vec::new(),
            portal_enabled: true,
            portal_edge: 0,
            portal_target_peer_id: String::new(),
            portal_auto_unzip: false,
            shared_shelf_enabled: false,
            trusted_mobiles: Vec::new(),
            mobile_power_control_for_guests: false,
            study_room_enabled: false,
            study_room_mode: 0,
            study_room_relay_url: String::new(),
            study_room_code: String::new(),
            study_room_peer_id: String::new(),
            audio_share_enabled: true,
            audio_sync_delay_ms: audio_sync::DEFAULT_SYNC_DELAY_MS,
            audio_default_codec: audio_sync::CODEC_PCM,
            audio_codec_v2_migrated: true,
            audio_codec_v3_migrated: true,
            audio_codec_v4_migrated: true,
            audio_eq_v5_migrated: true,
            audio_auto_accept_offer: false,
            audio_local_offset_ms: 0,
            audio_output_device_id: String::new(),
            audio_multiout_enabled: false,
            audio_multiout_devices: Vec::new(),
            audio_capture_source: 0,
            audio_capture_pid: 0,
            audio_capture_app_name: String::new(),
            audio_fec_enabled: true,
            audio_clean_loopback: true,
            audio_channel_role: audio_sync::ROLE_STEREO,
            audio_eq_preset: audio_sync::EQ_FLAT,
            audio_device_profiles: HashMap::new(),
            audio_send_muted: false,
            audio_broadcast_mode: 0,
            audio_send_targets: Vec::new(),
            audio_listen_sources: Vec::new(),
            audio_recv_gain_pct: 100,
            audio_recv_muted: false,
            audio_peer_volumes: HashMap::new(),
            audio_peer_mutes: HashMap::new(),
            audio_peer_roles: HashMap::new(),
            proximity_auto_lock: false,
            proximity_timeout_secs: 45,
            proximity_pause_media: true,
            proximity_auto_resume: false,
            localsend_compat_mode: 0,
            hangup_dpms_off: false,
        }
    }
}

impl LanShareConfig {
    pub fn effective_receive_dir(&self) -> PathBuf {
        let trimmed = self.receive_dir.trim();
        if trimmed.is_empty() {
            default_receive_dir()
        } else {
            PathBuf::from(trimmed)
        }
    }

    pub fn load() -> Self {
        let path = crate::model::config_dir().join(CONFIG_FILE);
        let mut cfg = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Self>(&raw).ok())
            .unwrap_or_default();
        let mut dirty = false;
        if cfg.device_id.trim().is_empty() {
            cfg.device_id = random_hex(8);
            dirty = true;
        }
        if cfg.device_fingerprint.trim().is_empty() {
            cfg.device_fingerprint = sha256_hex(
                format!("auraisle-fp-v1|{}|{}", cfg.device_id, random_hex(16)).as_bytes(),
            );
            dirty = true;
        }
        if cfg.device_name.trim().is_empty() {
            cfg.device_name = default_device_name();
        }
        if cfg.mobile_token.trim().len() < 12 {
            cfg.mobile_token = random_token_url_safe();
            dirty = true;
        }
        if cfg.port < 1024 {
            cfg.port = DEFAULT_HTTP_PORT;
        }
        if !cfg.audio_codec_v2_migrated {
            cfg.audio_codec_v2_migrated = true;
            if cfg.audio_default_codec == audio_sync::CODEC_ADPCM {
                cfg.audio_default_codec = audio_sync::CODEC_PCM;
            }
            dirty = true;
        }
        if !cfg.audio_codec_v4_migrated {
            cfg.audio_codec_v4_migrated = true;
            if cfg.audio_default_codec == audio_sync::CODEC_PCM_F32 {
                cfg.audio_default_codec = audio_sync::CODEC_PCM;
            }
            if cfg.audio_sync_delay_ms < audio_sync::MIN_SYNC_DELAY_MS {
                cfg.audio_sync_delay_ms = audio_sync::DEFAULT_SYNC_DELAY_MS;
            }
            dirty = true;
        }
        if !cfg.audio_eq_v5_migrated {
            cfg.audio_eq_v5_migrated = true;
            cfg.audio_eq_preset = audio_sync::EQ_FLAT;
            cfg.audio_channel_role = audio_sync::ROLE_STEREO;
            for prof in cfg.audio_device_profiles.values_mut() {
                prof.eq_preset = audio_sync::EQ_FLAT;
                prof.channel_role = audio_sync::ROLE_STEREO;
            }
            dirty = true;
        }
        // 启动时清空瞬态广播/收听路由，避免重启或配对后自动把声音拉到手机/对端
        if !cfg!(test)
            && (cfg.audio_broadcast_mode != 0
                || !cfg.audio_send_targets.is_empty()
                || !cfg.audio_listen_sources.is_empty())
        {
            cfg.audio_broadcast_mode = 0;
            cfg.audio_send_targets.clear();
            cfg.audio_listen_sources.clear();
            dirty = true;
        }
        if cfg.audio_sync_delay_ms < audio_sync::MIN_SYNC_DELAY_MS {
            cfg.audio_sync_delay_ms = audio_sync::MIN_SYNC_DELAY_MS;
            dirty = true;
        }
        if cfg.audio_recv_gain_pct > 150 {
            cfg.audio_recv_gain_pct = 100;
            dirty = true;
        }
        if dirty && !cfg!(test) {
            cfg.save();
        }
        cfg
    }

    pub fn save(&self) {
        let path = crate::model::config_dir().join(CONFIG_FILE);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = crate::model::atomic_write(&path, &bytes);
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SyncedClip {
    pub id: String,
    pub kind: String, // "text" | "image"
    pub text: String,
    pub at: String,
    pub from: String,
    #[serde(skip_serializing)]
    pub image_bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OutboxFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub at: String,
    #[serde(skip_serializing)]
    pub path: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct TransferRecord {
    pub id: String,
    pub name: String,
    pub peer_name: String,
    pub direction: String, // "in" | "out"
    pub done: u64,
    pub total: u64,
    pub status: String, // "active" | "done" | "error"
    pub path: Option<String>,
    pub at: String,
    #[serde(default)]
    pub speed_bps: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PhoneTelemetry {
    pub device_name: String,
    pub battery: u8,
    pub charging: bool,
    pub temp_c: Option<f32>,
    pub root_ksu: bool,
    pub updated_unix: i64,
    #[serde(default)]
    pub dnd: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ConnectedMobileInfo {
    pub key: String,
    pub device_name: String,
    pub ip: String,
    pub trusted: bool,
    pub sse_count: usize,
    pub last_seen_unix: i64,
    pub telemetry: Option<PhoneTelemetry>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LanDiagnostics {
    pub last_heartbeat_unix: i64,
    pub last_notif_unix: i64,
    pub last_clip_img_unix: i64,
    pub last_clip_text_unix: i64,
    pub last_call_unix: i64,
    pub last_error: String,
    pub mobile_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneCommand {
    pub id: String,
    pub kind: String, // "open_url" | "find_phone" | "media_key" | "wake_screen" | "dismiss_notif" | "reply_notif"
    pub payload: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(skip_serializing, default)]
    pub target_client: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchContact {
    pub id: u8,
    /// 0 = down, 1 = move, 2 = up, 3 = cancel
    pub state: u8,
    pub x_bp: u16,
    pub y_bp: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteInputEvent {
    Move { dx: i32, dy: i32 },
    MoveAbs { x_bp: u16, y_bp: u16, monitor: usize },
    Click { button: String }, // "left" | "right" | "double"
    AbsClick { x_bp: u16, y_bp: u16, button: String, monitor: usize }, // 0..=10000 basis points
    MouseDown { button: String },
    MouseUp { button: String },
    Scroll { dy: i32 },
    HScroll { dx: i32 },
    TouchFrame { monitor: usize, contacts: Vec<TouchContact> },
    Key { code: String }, // "page_up" | "page_down" | "f1".."f12" | "esc" | ...
    Combo { mods: Vec<String>, key: String },
    Text { text: String },
}

#[derive(Clone, Debug)]
pub enum LanEvent {
    ClipboardText {
        text: String,
        from_name: String,
    },
    ClipboardImage {
        png_bytes: Vec<u8>,
        from_name: String,
        already_written: bool,
    },
    FileReceived {
        path: PathBuf,
        file_name: String,
        size: u64,
        from_name: String,
        auto_shelf: bool,
    },
    RemoteMedia(String),
    RemoteSeek(f64),
    RemoteVolume(u8),
    RemoteBrightness(u8),
    RemotePower(String),
    RemoteInput(RemoteInputEvent),
    RemotePetInteract(String),
    RemotePetMessage(String),
    RemotePomo(String),
    RemoteWater(u32),
    RemoteTodo {
        action: String,
        index: usize,
        text: String,
    },
    RemoteOpenUrl(String),
    RemoteAiAsk {
        ask_id: u64,
        action: String,
    },
    RemoteQuotaRefresh,
    CrossScreenHighFive {
        from_name: String,
    },
    TrustRequestReceived {
        req_id: String,
        name: String,
        ip: String,
    },
    MobilePairRequest {
        req_id: String,
        name: String,
        ip: String,
    },
    PeerPairRequest {
        req_id: String,
        name: String,
        ip: String,
    },
    PhoneNotification {
        pkg: String,
        app: String,
        title: String,
        body: String,
        code: Option<String>,
        device_name: String,
        icon_png: Option<Vec<u8>>,
        sbn_key: String,
        can_reply: bool,
    },
    PhoneCall {
        state: String,
        caller: String,
        detail: String,
    },
    Toast(String),
    RemoteMediaCmd(String),
    CameraPasteText {
        text: String,
        auto_paste: bool,
    },
    CameraPasteImage {
        png_bytes: Vec<u8>,
        auto_paste: bool,
    },
    WatcherTriggered {
        message: String,
    },
    RemoteAiPrompt {
        tool: String,
        project: String,
        pid: Option<u32>,
        prompt: String,
        auto_enter: bool,
    },
}

#[derive(Clone, Debug)]
pub struct LocalSendFileSpec {
    pub token: String,
    pub file_name: String,
    pub size: u64,
    pub file_type: String,
    pub sha256: Option<String>,
    pub preview: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LocalSendSession {
    pub session_id: String,
    pub sender_alias: String,
    pub sender_ip: IpAddr,
    pub created_at: Instant,
    pub cancelled: Arc<AtomicBool>,
    pub files: HashMap<String, LocalSendFileSpec>,
}

#[derive(Clone, Debug)]
pub struct GuestShareEntry {
    pub token: String,
    pub path: PathBuf,
    pub file_name: String,
    pub expires_unix: i64,
}

pub struct SyncedRemoteMediaState {
    pub info: SyncedSongInfo,
    pub cover_img: Option<Arc<eframe::egui::ColorImage>>,
    pub cover_jpeg: Option<Vec<u8>>,
    pub updated_at: Instant,
    pub raw_pos_secs: f64,
}

pub struct LanRuntime {
    pub cfg: Mutex<LanShareConfig>,
    pub pairing_pin: Mutex<String>,
    pub bound_port: AtomicU16,
    pub running: AtomicBool,
    pub stop_flag: Mutex<Option<Arc<AtomicBool>>>,
    pub detected_ips: Arc<Mutex<Vec<String>>>,
    pub detected_iface_labels: Arc<Mutex<Vec<(String, String)>>>,
    pub scanning_lan: AtomicBool,
    pub firewall_allowed: Mutex<Option<bool>>,
    pub identity: Arc<Mutex<LocalIdentity>>,
    pub online_peers: Arc<Mutex<HashMap<String, OnlinePeer>>>,
    pub selected_target: Mutex<Option<String>>, // None = 手机/全部中转
    pub mobile_clients: AtomicUsize,
    pub last_remote_poll_unix: AtomicI64,
    pub sse_rev: AtomicU64,
    pub audio_peer_role_rev: AtomicU64,
    pub outbox: Mutex<Vec<OutboxFile>>,
    pub shelf_files: Mutex<Vec<OutboxFile>>,
    pub recent_clips: Mutex<Vec<SyncedClip>>,
    pub transfers: Mutex<Vec<TransferRecord>>,
    pub events: Mutex<VecDeque<LanEvent>>,
    pub recent_remote_hashes: Mutex<VecDeque<(String, Instant)>>,
    pub auth_failures: Mutex<HashMap<IpAddr, Vec<Instant>>>,
    pub repaint: Mutex<Arc<dyn Fn() + Send + Sync>>,
    pub status_error: Mutex<Option<String>>,
    pub pending_trusts: Mutex<Vec<PendingTrustRequest>>,
    pub pending_peer_pairs: Mutex<Vec<PendingPeerPairRequest>>,
    pub remote_snapshot: Mutex<RemoteSnapshot>,
    pub study_partner: Mutex<Option<StudyPresence>>,
    pub last_study_push: Mutex<Option<Instant>>,
    pub cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub transfer_starts: Mutex<HashMap<String, Instant>>,
    pub phone_telemetry: Mutex<Option<PhoneTelemetry>>,
    pub connected_mobiles: Mutex<HashMap<String, ConnectedMobileInfo>>,
    pub cmd_seq: AtomicU64,
    pub client_cmd_cursors: Mutex<HashMap<String, u64>>,
    pub notif_key_owners: Mutex<HashMap<String, String>>,
    pub phone_commands: Mutex<VecDeque<PhoneCommand>>,
    pub mobile_sessions: Mutex<HashMap<String, (String, Instant)>>,
    pub primary_mac: Option<String>,
    pub media_cover_jpeg: Mutex<Option<(String, Vec<u8>)>>,
    pub local_song_info: Mutex<SyncedSongInfo>,
    pub local_lyrics: Mutex<Option<(String, SyncedLyricsPayload)>>,
    pub synced_remote_media: Mutex<Option<SyncedRemoteMediaState>>,
    pub media_enrich_cache: Mutex<HashMap<String, Option<(Option<Vec<u8>>, f64)>>>,
    pub media_enrich_inflight: Mutex<HashSet<String>>,
    pub diagnostics: Mutex<LanDiagnostics>,
    pub pair_signal: (Mutex<u64>, std::sync::Condvar),
    pub sse_signal: (Mutex<u64>, std::sync::Condvar),
    pub repaint_bound: AtomicBool,
    pub audio_hub: Arc<audio_sync::AudioHub>,
    pub audio_receiver: Arc<audio_sync::PcAudioReceiver>,
    pub guest_shares: Mutex<HashMap<String, GuestShareEntry>>,
    pub active_guest_qr: Mutex<Option<(String, String, i64)>>,
    pub last_trusted_presence_unix: AtomicI64,
    pub trusted_away_signal: AtomicBool,
    pub active_trusted_sse_count: AtomicUsize,
    pub active_audio_broadcaster: Mutex<Option<(String, String, u64)>>,
    pub audio_broadcaster_epoch: AtomicU64,
    pub localsend_sessions: Mutex<HashMap<String, LocalSendSession>>,
    pub local_localsend_detected: Arc<AtomicBool>,
    pub secondary_ls_bound: AtomicBool,
}

impl LanRuntime {
    pub fn new(cfg: LanShareConfig) -> Arc<Self> {
        let port = cfg.port;
        let identity = LocalIdentity {
            id: cfg.device_id.clone(),
            name: cfg.device_name.clone(),
            os: os_label().to_owned(),
            http_port: port,
        };
        let (ips, iface_labels) = if cfg!(test) {
            (
                vec!["127.0.0.1".to_owned()],
                vec![("127.0.0.1".to_owned(), "127.0.0.1".to_owned())],
            )
        } else {
            let labels = detect_lan_interface_labels();
            let ips = labels.iter().map(|(ip, _)| ip.clone()).collect();
            (ips, labels)
        };
        let audio_hub = audio_sync::AudioHub::new(
            cfg.audio_share_enabled,
            cfg.audio_sync_delay_ms,
            cfg.audio_default_codec,
        );
        audio_hub.set_origin_id(&cfg.device_id);
        audio_hub.set_output_device_id(&cfg.audio_output_device_id);
        audio_hub.set_local_offset_ms(cfg.audio_local_offset_ms);
        audio_hub.set_uplink_volume(cfg.audio_recv_gain_pct, cfg.audio_recv_muted);
        audio_hub.configure_multiout(cfg.audio_multiout_enabled, &cfg.audio_multiout_devices);
        let audio_receiver = audio_sync::PcAudioReceiver::new(cfg.audio_local_offset_ms);
        audio_receiver.set_output_device_id(&cfg.audio_output_device_id);
        audio_receiver.set_volume(cfg.audio_recv_gain_pct, cfg.audio_recv_muted);
        Arc::new(Self {
            cfg: Mutex::new(cfg),
            pairing_pin: Mutex::new(random_pin_6()),
            bound_port: AtomicU16::new(port),
            running: AtomicBool::new(false),
            stop_flag: Mutex::new(None),
            detected_ips: Arc::new(Mutex::new(ips)),
            detected_iface_labels: Arc::new(Mutex::new(iface_labels)),
            scanning_lan: AtomicBool::new(false),
            firewall_allowed: Mutex::new(None),
            identity: Arc::new(Mutex::new(identity)),
            online_peers: Arc::new(Mutex::new(HashMap::new())),
            selected_target: Mutex::new(None),
            mobile_clients: AtomicUsize::new(0),
            last_remote_poll_unix: AtomicI64::new(0),
            sse_rev: AtomicU64::new(1),
            audio_peer_role_rev: AtomicU64::new(0),
            outbox: Mutex::new(Vec::new()),
            shelf_files: Mutex::new(Vec::new()),
            recent_clips: Mutex::new(Vec::new()),
            transfers: Mutex::new(Vec::new()),
            events: Mutex::new(VecDeque::new()),
            recent_remote_hashes: Mutex::new(VecDeque::new()),
            auth_failures: Mutex::new(HashMap::new()),
            repaint: Mutex::new(Arc::new(|| {})),
            status_error: Mutex::new(None),
            pending_trusts: Mutex::new(Vec::new()),
            pending_peer_pairs: Mutex::new(Vec::new()),
            remote_snapshot: Mutex::new(RemoteSnapshot::default()),
            study_partner: Mutex::new(None),
            last_study_push: Mutex::new(None),
            cancel_flags: Mutex::new(HashMap::new()),
            transfer_starts: Mutex::new(HashMap::new()),
            phone_telemetry: Mutex::new(None),
            connected_mobiles: Mutex::new(HashMap::new()),
            cmd_seq: AtomicU64::new(1),
            client_cmd_cursors: Mutex::new(HashMap::new()),
            notif_key_owners: Mutex::new(HashMap::new()),
            phone_commands: Mutex::new(VecDeque::new()),
            mobile_sessions: Mutex::new(HashMap::new()),
            primary_mac: if cfg!(test) {
                Some("AA:BB:CC:DD:EE:FF".to_owned())
            } else {
                protocol::detect_primary_mac()
            },
            media_cover_jpeg: Mutex::new(None),
            local_song_info: Mutex::new(SyncedSongInfo::default()),
            local_lyrics: Mutex::new(None),
            synced_remote_media: Mutex::new(None),
            media_enrich_cache: Mutex::new(HashMap::new()),
            media_enrich_inflight: Mutex::new(HashSet::new()),
            diagnostics: Mutex::new(LanDiagnostics::default()),
            pair_signal: (Mutex::new(0), std::sync::Condvar::new()),
            sse_signal: (Mutex::new(0), std::sync::Condvar::new()),
            repaint_bound: AtomicBool::new(false),
            audio_hub,
            audio_receiver,
            guest_shares: Mutex::new(HashMap::new()),
            active_guest_qr: Mutex::new(None),
            last_trusted_presence_unix: AtomicI64::new(0),
            trusted_away_signal: AtomicBool::new(false),
            active_trusted_sse_count: AtomicUsize::new(0),
            active_audio_broadcaster: Mutex::new(None),
            audio_broadcaster_epoch: AtomicU64::new(1),
            localsend_sessions: Mutex::new(HashMap::new()),
            local_localsend_detected: Arc::new(AtomicBool::new(false)),
            secondary_ls_bound: AtomicBool::new(false),
        })
    }

    pub fn notify_repaint(&self) {
        let cb = self.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cb();
    }

    pub fn bump_sse(&self) {
        let rev = self.sse_rev.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let (lock, cv) = &self.sse_signal;
        if let Ok(mut g) = lock.lock() {
            *g = rev;
            cv.notify_all();
        }
        self.notify_repaint();
    }
}

pub fn bump_sse_external() {
    runtime().bump_sse();
}

impl LanRuntime {

    pub fn record_notif_owner(&self, sbn_key: &str, client_key: &str) {
        if sbn_key.is_empty() || client_key.is_empty() {
            return;
        }
        if let Ok(mut map) = self.notif_key_owners.lock() {
            if map.len() >= 128 && !map.contains_key(sbn_key) {
                if let Some(first) = map.keys().next().cloned() {
                    map.remove(&first);
                }
            }
            map.insert(sbn_key.to_owned(), client_key.to_owned());
        }
    }

    pub fn touch_mobile_client(
        &self,
        key: &str,
        device_name: Option<&str>,
        ip: Option<&str>,
        trusted: Option<bool>,
        sse_delta: isize,
        telemetry: Option<PhoneTelemetry>,
    ) {
        let now_ts = chrono::Utc::now().timestamp();
        if let Ok(mut map) = self.connected_mobiles.lock() {
            let entry = map.entry(key.to_owned()).or_insert_with(|| ConnectedMobileInfo {
                key: key.to_owned(),
                device_name: String::new(),
                ip: String::new(),
                trusted: false,
                sse_count: 0,
                last_seen_unix: now_ts,
                telemetry: None,
            });
            entry.last_seen_unix = now_ts;
            if let Some(n) = device_name {
                let t = n.trim();
                if !t.is_empty() {
                    entry.device_name = t.chars().take(48).collect();
                }
            }
            if let Some(addr) = ip {
                if !addr.is_empty() {
                    entry.ip = addr.to_owned();
                }
            }
            if let Some(tr) = trusted {
                entry.trusted = tr;
            }
            if sse_delta > 0 {
                entry.sse_count = entry.sse_count.saturating_add(sse_delta as usize);
            } else if sse_delta < 0 {
                entry.sse_count = entry.sse_count.saturating_sub((-sse_delta) as usize);
            }
            if let Some(tel) = telemetry {
                if entry.device_name.is_empty() && !tel.device_name.is_empty() {
                    entry.device_name = tel.device_name.clone();
                }
                entry.telemetry = Some(tel);
            }
            if map.len() > 24 {
                map.retain(|_, v| v.sse_count > 0 || now_ts.saturating_sub(v.last_seen_unix) <= 600);
            }
        }
    }

    pub fn enqueue_command(&self, kind: &str, payload: &str, target_client: Option<String>) {
        let seq = self.cmd_seq.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut q) = self.phone_commands.lock() {
            while q.len() >= 32 {
                q.pop_front();
            }
            q.push_back(PhoneCommand {
                id: random_hex(5),
                kind: kind.to_owned(),
                payload: payload.to_owned(),
                seq,
                target_client,
            });
        }
        self.bump_sse();
    }

    pub fn has_pending_commands_for(&self, client_key: &str) -> bool {
        let cursor = self
            .client_cmd_cursors
            .lock()
            .ok()
            .and_then(|m| m.get(client_key).copied())
            .unwrap_or(0);
        self.phone_commands.lock().is_ok_and(|q| {
            q.iter().any(|c| {
                c.seq > cursor
                    && c.target_client
                        .as_deref()
                        .is_none_or(|t| t == client_key)
            })
        })
    }

    pub fn take_commands_for(&self, client_key: &str) -> Vec<PhoneCommand> {
        let cursor = self
            .client_cmd_cursors
            .lock()
            .ok()
            .and_then(|m| m.get(client_key).copied())
            .unwrap_or(0);
        let mut max_seq = cursor;
        let out: Vec<PhoneCommand> = self
            .phone_commands
            .lock()
            .map(|q| {
                q.iter()
                    .filter(|c| {
                        let effective_seq = if c.seq == 0 {
                            self.cmd_seq.load(Ordering::Acquire)
                        } else {
                            c.seq
                        };
                        if effective_seq > max_seq {
                            max_seq = effective_seq;
                        }
                        effective_seq > cursor
                            && c.target_client
                                .as_deref()
                                .is_none_or(|t| t == client_key)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(mut cursors) = self.client_cmd_cursors.lock() {
            cursors.insert(client_key.to_owned(), max_seq);
            if cursors.len() > 32 {
                let min_keep = self.cmd_seq.load(Ordering::Acquire).saturating_sub(200);
                cursors.retain(|_, v| *v >= min_keep);
            }
        }
        out
    }

    pub fn push_event(&self, ev: LanEvent) {
        if let Ok(mut q) = self.events.lock() {
            q.push_back(ev);
        }
        self.notify_repaint();
    }

    pub fn record_clip_entry(
        &self,
        kind: &str,
        text: String,
        from: String,
        image_bytes: Option<Vec<u8>>,
    ) {
        let at = chrono::Local::now().format("%H:%M").to_string();
        if let Ok(mut list) = self.recent_clips.lock() {
            if kind == "text" {
                list.retain(|c| !(c.kind == "text" && c.text == text));
            }
            list.insert(
                0,
                SyncedClip {
                    id: random_hex(6),
                    kind: kind.to_owned(),
                    text,
                    at,
                    from,
                    image_bytes,
                },
            );
            list.truncate(MAX_CLIPS);
        }
        self.bump_sse();
    }

    pub fn add_outbox_file(&self, path: &Path) -> Option<OutboxFile> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(sanitize_filename)
            .unwrap_or_else(|| "file.bin".to_owned());
        let entry = OutboxFile {
            id: random_hex(6),
            name,
            size: meta.len(),
            at: chrono::Local::now().format("%H:%M").to_string(),
            path: path.to_path_buf(),
        };
        if let Ok(mut list) = self.outbox.lock() {
            list.retain(|f| f.path != entry.path);
            list.insert(0, entry.clone());
            list.truncate(MAX_OUTBOX);
        }
        self.bump_sse();
        Some(entry)
    }

    pub fn upsert_transfer(
        &self,
        id: &str,
        name: &str,
        peer_name: &str,
        direction: &str,
        done: u64,
        total: u64,
        status: &str,
        path: Option<String>,
    ) {
        let at = chrono::Local::now().format("%H:%M").to_string();
        let speed_bps = {
            if status == "active" {
                let mut starts = self.transfer_starts.lock().unwrap_or_else(|e| e.into_inner());
                let st = *starts.entry(id.to_owned()).or_insert_with(Instant::now);
                let secs = st.elapsed().as_secs_f64().max(0.05);
                if done > 0 { (done as f64 / secs) as u64 } else { 0 }
            } else {
                if let Ok(mut starts) = self.transfer_starts.lock() {
                    starts.remove(id);
                }
                if let Ok(mut flags) = self.cancel_flags.lock() {
                    flags.remove(id);
                }
                0
            }
        };
        if let Ok(mut list) = self.transfers.lock() {
            if let Some(existing) = list.iter_mut().find(|r| r.id == id) {
                existing.done = done;
                existing.total = total;
                existing.status = status.to_owned();
                existing.speed_bps = speed_bps;
                if path.is_some() {
                    existing.path = path;
                }
            } else {
                list.insert(
                    0,
                    TransferRecord {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        peer_name: peer_name.to_owned(),
                        direction: direction.to_owned(),
                        done,
                        total,
                        status: status.to_owned(),
                        path,
                        at,
                        speed_bps,
                    },
                );
                list.truncate(MAX_TRANSFERS);
            }
        }
        self.notify_repaint();
    }

    pub fn state_snapshot_json(&self) -> serde_json::Value {
        let (dev_name, os) = {
            let id = self.identity.lock().unwrap_or_else(|e| e.into_inner());
            (id.name.clone(), id.os.clone())
        };
        let clips = self
            .recent_clips
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let outbox = self.outbox.lock().map(|g| g.clone()).unwrap_or_default();
        let shelf_files = self.shelf_files.lock().map(|g| g.clone()).unwrap_or_default();
        let transfers = self
            .transfers
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        serde_json::json!({
            "device_name": dev_name,
            "os": os,
            "clipboard": clips,
            "outbox": outbox,
            "shelf_files": shelf_files,
            "transfers": transfers,
            "now_playing": current_local_song_info(Some("skip")),
        })
    }

    pub fn check_rate_limit(&self, ip: IpAddr) -> bool {
        let Ok(mut map) = self.auth_failures.lock() else {
            return true;
        };
        let list = map.entry(ip).or_default();
        list.retain(|t| t.elapsed() < Duration::from_secs(60));
        list.len() < 5
    }

    pub fn record_auth_failure(&self, ip: IpAddr) {
        if let Ok(mut map) = self.auth_failures.lock() {
            let list = map.entry(ip).or_default();
            list.retain(|t| t.elapsed() < Duration::from_secs(60));
            list.push(Instant::now());
        }
    }

    pub fn clear_auth_failures(&self, ip: IpAddr) {
        if let Ok(mut map) = self.auth_failures.lock() {
            map.remove(&ip);
        }
    }

    pub fn mark_remote_echo(&self, text_or_key: &str) {
        let hash = sha256_hex(text_or_key.as_bytes());
        if let Ok(mut q) = self.recent_remote_hashes.lock() {
            q.retain(|(_, t)| t.elapsed() < Duration::from_secs(ECHO_TTL_SECS));
            q.push_back((hash, Instant::now()));
        }
    }

    pub fn is_recent_remote_echo(&self, text_or_key: &str) -> bool {
        let hash = sha256_hex(text_or_key.as_bytes());
        let Ok(mut q) = self.recent_remote_hashes.lock() else {
            return false;
        };
        q.retain(|(_, t)| t.elapsed() < Duration::from_secs(ECHO_TTL_SECS));
        q.iter().any(|(h, _)| h == &hash)
    }

    pub fn active_ip(&self) -> String {
        let detected = self
            .detected_ips
            .lock()
            .ok()
            .map(|v| v.clone())
            .unwrap_or_default();
        let preferred = self
            .cfg
            .lock()
            .map(|c| c.preferred_ip.trim().to_owned())
            .unwrap_or_default();
        if !preferred.is_empty() {
            if let Ok(v4) = preferred.parse::<std::net::Ipv4Addr>() {
                if is_usable_lan_ipv4(v4)
                    && (detected.is_empty() || detected.iter().any(|ip| ip == &preferred))
                {
                    return preferred;
                }
            }
        }
        detected
            .into_iter()
            .next()
            .unwrap_or_else(|| "127.0.0.1".to_owned())
    }

    pub fn insert_guest_share(&self, path: &Path, ttl_secs: i64) -> Result<(String, String), String> {
        if !path.is_file() {
            return Err("文件不存在或暂不支持共享文件夹".to_owned());
        }
        let now = chrono::Utc::now().timestamp();
        let exp = now + ttl_secs.clamp(60, 3600);
        let tok = random_hex(6);
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file.bin")
            .to_owned();
        if let Ok(mut map) = self.guest_shares.lock() {
            map.retain(|_, v| v.expires_unix > now);
            map.insert(
                tok.clone(),
                GuestShareEntry {
                    token: tok.clone(),
                    path: path.to_path_buf(),
                    file_name: file_name.clone(),
                    expires_unix: exp,
                },
            );
        }
        let port = self.bound_port.load(Ordering::Acquire).max(1);
        let url = format!("http://{}:{port}/api/guest/dl/{tok}", self.active_ip());
        if let Ok(mut g) = self.active_guest_qr.lock() {
            *g = Some((url.clone(), file_name, exp));
        }
        Ok((url, tok))
    }

    pub fn lookup_guest_share(&self, token: &str) -> Option<GuestShareEntry> {
        let tok = token.trim();
        if tok.is_empty() || !tok.chars().all(|c| c.is_ascii_hexdigit() || c.is_ascii_alphanumeric()) {
            return None;
        }
        let now = chrono::Utc::now().timestamp();
        let entry = self.guest_shares.lock().ok()?.get(tok)?.clone();
        if entry.expires_unix <= now || !entry.path.is_file() {
            if let Ok(mut map) = self.guest_shares.lock() {
                map.remove(tok);
            }
            return None;
        }
        Some(entry)
    }
}

pub fn create_guest_share_link(path: &Path, ttl_secs: i64) -> Result<(String, String), String> {
    runtime().insert_guest_share(path, ttl_secs)
}

pub fn lookup_guest_share(token: &str) -> Option<GuestShareEntry> {
    runtime().lookup_guest_share(token)
}

pub fn active_guest_qr() -> Option<(String, String, i64)> {
    let now = chrono::Utc::now().timestamp();
    let rt = runtime();
    let mut g = rt.active_guest_qr.lock().ok()?;
    if let Some((_, _, exp)) = g.as_ref() {
        if *exp <= now {
            *g = None;
            return None;
        }
    }
    g.clone()
}

pub fn clear_active_guest_qr() {
    if let Ok(mut g) = runtime().active_guest_qr.lock() {
        *g = None;
    }
}

static RUNTIME: OnceLock<Arc<LanRuntime>> = OnceLock::new();

pub fn runtime() -> &'static Arc<LanRuntime> {
    RUNTIME.get_or_init(|| LanRuntime::new(LanShareConfig::load()))
}

pub fn config() -> LanShareConfig {
    runtime()
        .cfg
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn update_config(f: impl FnOnce(&mut LanShareConfig)) {
    let rt = runtime();
    let (new_name, new_port) = {
        let mut cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut cfg);
        cfg.port = cfg.port.max(1024);
        cfg.save();
        (cfg.device_name.clone(), cfg.port)
    };
    if let Ok(mut id) = rt.identity.lock() {
        id.name = new_name;
        if !rt.running.load(Ordering::Acquire) {
            id.http_port = new_port;
        }
    }
    rt.bump_sse();
}

pub fn mobile_url() -> String {
    let rt = runtime();
    let ip = rt.active_ip();
    let port = rt.bound_port.load(Ordering::Acquire);
    let token = rt
        .cfg
        .lock()
        .map(|c| c.mobile_token.clone())
        .unwrap_or_default();
    format!("http://{ip}:{port}/?t={token}")
}

pub fn mobile_base_url() -> String {
    let rt = runtime();
    let ip = rt.active_ip();
    let port = rt.bound_port.load(Ordering::Acquire);
    format!("http://{ip}:{port}")
}

pub fn pairing_pin() -> String {
    runtime()
        .pairing_pin
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn regenerate_pin() -> String {
    let pin = random_pin_6();
    *runtime()
        .pairing_pin
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = pin.clone();
    pin
}

pub fn regenerate_mobile_token() -> String {
    let tok = random_token_url_safe();
    update_config(|c| c.mobile_token = tok.clone());
    tok
}

pub fn refresh_ips() -> Vec<String> {
    let labels = detect_lan_interface_labels();
    let ips: Vec<String> = labels.iter().map(|(ip, _)| ip.clone()).collect();
    let rt = runtime();
    *rt.detected_ips.lock().unwrap_or_else(|e| e.into_inner()) = ips.clone();
    *rt.detected_iface_labels
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = labels;
    ips
}

pub fn detected_interface_labels() -> Vec<(String, String)> {
    runtime()
        .detected_iface_labels
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}

pub fn is_scanning_lan() -> bool {
    runtime().scanning_lan.load(Ordering::Acquire)
}

pub fn firewall_allowed() -> Option<bool> {
    *runtime()
        .firewall_allowed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn refresh_firewall_status_async() {
    if cfg!(test) {
        return;
    }
    let rt = Arc::clone(runtime());
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-fw-check".into())
        .spawn(move || {
            let st = check_windows_firewall_allowed();
            *rt.firewall_allowed.lock().unwrap_or_else(|e| e.into_inner()) = st;
            rt.notify_repaint();
        });
}

pub fn fix_firewall_async() {
    if cfg!(test) {
        return;
    }
    let rt = Arc::clone(runtime());
    let port = bound_port();
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-fw-fix".into())
        .spawn(move || match add_windows_firewall_rules_elevated(port) {
            Ok(()) => {
                rt.push_event(LanEvent::Toast("已申请防火墙放行权限，请确认系统提示".to_owned()));
                std::thread::sleep(Duration::from_millis(2200));
                let st = check_windows_firewall_allowed();
                *rt.firewall_allowed.lock().unwrap_or_else(|e| e.into_inner()) = st;
                rt.notify_repaint();
            }
            Err(err) => {
                rt.push_event(LanEvent::Toast(err));
            }
        });
}

pub fn scan_lan_async() {
    if cfg!(test) {
        return;
    }
    let rt = Arc::clone(runtime());
    if rt
        .scanning_lan
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let rep = rt.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let peers = Arc::clone(&rt.online_peers);
    rt.notify_repaint();
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-scan".into())
        .spawn(move || {
            let ifaces = detect_lan_interfaces();
            let compat_mode = config().localsend_compat_mode;
            let count = scan_lan_subnet(local, ifaces, peers, rep, compat_mode != 2);
            rt.scanning_lan.store(false, Ordering::Release);
            if count > 0 {
                rt.push_event(LanEvent::Toast(format!("扫描完成，新发现 {count} 台局域网设备")));
            }
            rt.notify_repaint();
        });
}

pub fn local_localsend_detected() -> bool {
    runtime().local_localsend_detected.load(Ordering::Acquire)
}

pub fn secondary_localsend_bound() -> bool {
    runtime().secondary_ls_bound.load(Ordering::Acquire)
}

/// 检测本机是否已运行官方 LocalSend 客户端（进程名或回环 53317 TCP 监听，灵屿自身未占 53317 时零干扰探测）。
pub fn detect_local_localsend_running(own_ls_bound: bool) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut pe = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                if Process32FirstW(snap, &mut pe).is_ok() {
                    loop {
                        let end = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                        let name = String::from_utf16_lossy(&pe.szExeFile[..end]).to_ascii_lowercase();
                        if name == "localsend_app.exe" || name == "localsend.exe" {
                            let _ = CloseHandle(snap);
                            return true;
                        }
                        if Process32NextW(snap, &mut pe).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap);
            }
        }
    }
    if !own_ls_bound {
        let addr: std::net::SocketAddr = ([127, 0, 0, 1], protocol::LOCALSEND_PORT).into();
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(60)).is_ok() {
            return true;
        }
    }
    false
}

pub fn is_running() -> bool {
    runtime().running.load(Ordering::Acquire)
}

pub fn bound_port() -> u16 {
    runtime().bound_port.load(Ordering::Acquire)
}

pub fn last_error() -> Option<String> {
    runtime()
        .status_error
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn mobile_client_count() -> usize {
    runtime().mobile_clients.load(Ordering::Acquire)
}

pub fn online_peers() -> Vec<OnlinePeer> {
    let mut peers: Vec<OnlinePeer> = runtime()
        .online_peers
        .lock()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    peers.sort_by(|a, b| a.name.cmp(&b.name));
    peers
}

pub fn transfers() -> Vec<TransferRecord> {
    runtime()
        .transfers
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn selected_target() -> Option<String> {
    runtime()
        .selected_target
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn cancel_transfer(tx_id: &str) {
    if let Ok(map) = runtime().cancel_flags.lock() {
        if let Some(flag) = map.get(tx_id) {
            flag.store(true, Ordering::Release);
        }
    }
}

pub fn phone_telemetry() -> Option<PhoneTelemetry> {
    let now = chrono::Utc::now().timestamp();
    let from_map = runtime()
        .connected_mobiles
        .lock()
        .ok()
        .and_then(|m| {
            m.values()
                .filter_map(|info| info.telemetry.as_ref())
                .filter(|t| now.saturating_sub(t.updated_unix) <= 180)
                .max_by_key(|t| t.updated_unix)
                .cloned()
        });
    if from_map.is_some() {
        return from_map;
    }
    runtime()
        .phone_telemetry
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|t| now.saturating_sub(t.updated_unix) <= 180)
}

pub fn connected_mobile_list() -> Vec<ConnectedMobileInfo> {
    let now = chrono::Utc::now().timestamp();
    let mut list: Vec<ConnectedMobileInfo> = runtime()
        .connected_mobiles
        .lock()
        .map(|m| {
            m.values()
                .filter(|info| info.sse_count > 0 || now.saturating_sub(info.last_seen_unix) <= 180)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| {
        (b.sse_count > 0)
            .cmp(&(a.sse_count > 0))
            .then_with(|| b.last_seen_unix.cmp(&a.last_seen_unix))
    });
    list
}

pub fn queue_phone_command_for(kind: &str, payload: &str, target_client: Option<String>) {
    runtime().enqueue_command(kind, payload, target_client);
}

pub fn queue_phone_command(kind: &str, payload: &str) {
    let rt = runtime();
    let target_client = if kind == "dismiss_notif" {
        rt.notif_key_owners.lock().ok().and_then(|m| m.get(payload).cloned())
    } else if kind == "reply_notif" {
        serde_json::from_str::<serde_json::Value>(payload)
            .ok()
            .and_then(|v| v.get("key").and_then(|s| s.as_str()).map(str::to_owned))
            .and_then(|k| rt.notif_key_owners.lock().ok().and_then(|m| m.get(&k).cloned()))
    } else {
        None
    };
    rt.enqueue_command(kind, payload, target_client);
}

pub fn set_selected_target(target: Option<String>) {
    *runtime()
        .selected_target
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = target;
}

pub fn reconcile_running(enabled: bool, repaint: impl Fn() + Send + Sync + 'static) {
    if cfg!(test) {
        return;
    }
    let rt = runtime();
    let cur = rt.running.load(Ordering::Acquire);
    let bound = rt.repaint_bound.load(Ordering::Acquire);
    if !bound || enabled != cur {
        let repaint_arc: Arc<dyn Fn() + Send + Sync> = Arc::new(repaint);
        *rt.repaint.lock().unwrap_or_else(|e| e.into_inner()) = Arc::clone(&repaint_arc);
        rt.audio_hub.set_repaint(Arc::clone(&repaint_arc));
        rt.repaint_bound.store(true, Ordering::Release);
    }
    if enabled && !cur {
        let desired_port = config().port;
        let stop = Arc::new(AtomicBool::new(false));
        match server::start_server(Arc::clone(rt), Arc::clone(&stop), ("0.0.0.0", desired_port)) {
            Ok(actual_port) => {
                rt.bound_port.store(actual_port, Ordering::Release);
                if let Ok(mut id) = rt.identity.lock() {
                    id.http_port = actual_port;
                }
                *rt.status_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *rt.stop_flag.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&stop));
                rt.running.store(true, Ordering::Release);
                let compat_mode = config().localsend_compat_mode;
                let ls_running = detect_local_localsend_running(false);
                rt.local_localsend_detected.store(ls_running, Ordering::Release);
                let mut bound_ls = false;
                if compat_mode == 1 && actual_port != protocol::LOCALSEND_PORT && !ls_running {
                    bound_ls = server::start_secondary_localsend_listener(Arc::clone(rt), Arc::clone(&stop)).is_some();
                }
                rt.secondary_ls_bound.store(bound_ls, Ordering::Release);
                let own_ls_flag = Arc::new(AtomicBool::new(bound_ls));
                protocol::spawn_discovery(
                    stop,
                    Arc::clone(&rt.identity),
                    Arc::clone(&rt.online_peers),
                    Arc::new(|| config().trusted_peers),
                    Arc::clone(&rt.detected_ips),
                    Arc::clone(&rt.detected_iface_labels),
                    rt.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    compat_mode != 2,
                    Arc::clone(&rt.local_localsend_detected),
                    own_ls_flag,
                );
                refresh_firewall_status_async();
                let rt_init = Arc::clone(rt);
                let _ = std::thread::Builder::new()
                    .name("auralsle-lan-init-scan".into())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(1200));
                        if rt_init.running.load(Ordering::Acquire)
                            && rt_init.online_peers.lock().is_ok_and(|m| m.is_empty())
                        {
                            scan_lan_async();
                        }
                    });
            }
            Err(err) => {
                *rt.status_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(err);
            }
        }
    } else if !enabled && cur {
        if let Some(flag) = rt.stop_flag.lock().unwrap_or_else(|e| e.into_inner()).take() {
            flag.store(true, Ordering::Release);
        }
        rt.audio_hub.shutdown();
        rt.audio_receiver.leave();
        rt.running.store(false, Ordering::Release);
        rt.mobile_clients.store(0, Ordering::Release);
        if let Ok(mut m) = rt.online_peers.lock() {
            m.clear();
        }
    }
}

pub fn restart_server(repaint: impl Fn() + Send + Sync + 'static) {
    if cfg!(test) {
        return;
    }
    let rt = runtime();
    if let Some(flag) = rt.stop_flag.lock().unwrap_or_else(|e| e.into_inner()).take() {
        flag.store(true, Ordering::Release);
    }
    rt.audio_hub.shutdown();
    rt.audio_receiver.leave();
    rt.running.store(false, Ordering::Release);
    rt.repaint_bound.store(false, Ordering::Release);
    std::thread::sleep(Duration::from_millis(80));
    reconcile_running(true, repaint);
}

pub fn drain_events() -> Vec<LanEvent> {
    if cfg!(test) {
        return Vec::new();
    }
    runtime()
        .events
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}

pub fn mark_remote_echo(text_or_key: &str) {
    runtime().mark_remote_echo(text_or_key);
}

pub fn is_recent_remote_echo(text_or_key: &str) -> bool {
    runtime().is_recent_remote_echo(text_or_key)
}

/// 内存 RGBA 直通发送 PC 剪贴板图片：后台线程直接编码 JPEG 82 并推送 SSE 与在线电脑（零磁盘 PNG 往返）。
pub fn notify_local_clipboard_image_rgba(token: &str, w: u32, h: u32, rgba: Vec<u8>) {
    if cfg!(test) || token.is_empty() || rgba.is_empty() {
        return;
    }
    let rt = runtime();
    if !rt.running.load(Ordering::Acquire) {
        return;
    }
    let cfg = config();
    if !cfg.clipboard_sync_enabled || !cfg.clipboard_sync_images {
        return;
    }
    if rt.is_recent_remote_echo(token) {
        return;
    }
    let my_name = cfg.device_name.clone();
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let online = online_peers();
    let target_peers: Vec<TrustedPeer> = cfg
        .trusted_peers
        .into_iter()
        .filter_map(|mut tp| {
            if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                tp.last_addr = op.addr.clone();
                Some(tp)
            } else {
                None
            }
        })
        .collect();
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-img-tx".into())
        .spawn(move || {
            let Some(jpeg) = encode_rgba_for_clipboard_sync(w, h, rgba) else {
                return;
            };
            if jpeg.is_empty() || jpeg.len() > MAX_CLIP_IMAGE_BYTES {
                return;
            }
            let label = format!("图片 {w}×{h} ({})", format_bytes(jpeg.len() as u64));
            runtime().record_clip_entry("image", label, my_name, Some(jpeg.clone()));
            for peer in target_peers {
                let _ = push_clipboard_to_peer(&peer, &local, "image", &jpeg);
            }
        });
}

pub fn notify_local_clipboard_change(text: &str) {
    if cfg!(test) || text.is_empty() {
        return;
    }
    let rt = runtime();
    if !rt.running.load(Ordering::Acquire) {
        return;
    }
    let cfg = config();
    if !cfg.clipboard_sync_enabled {
        return;
    }
    if rt.is_recent_remote_echo(text) {
        return;
    }
    if cfg.clipboard_privacy_filter && crate::clipboard::detect_sensitive_secret(text).is_some() {
        return;
    }
    let my_name = cfg.device_name.clone();
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let online = online_peers();
    let target_peers: Vec<TrustedPeer> = cfg
        .trusted_peers
        .into_iter()
        .filter_map(|mut tp| {
            if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                tp.last_addr = op.addr.clone();
                Some(tp)
            } else {
                None
            }
        })
        .collect();

    if crate::clipboard::is_image_clip(text) {
        if !cfg.clipboard_sync_images {
            return;
        }
        let Some((w, h, path)) = crate::clipboard::parse_image_clip(text) else {
            return;
        };
        let Ok(raw_bytes) = std::fs::read(&path) else {
            return;
        };
        let bytes = compress_clipboard_image_if_needed(&raw_bytes);
        if bytes.is_empty() || bytes.len() > MAX_CLIP_IMAGE_BYTES {
            return;
        }
        let label = format!("图片 {w}×{h} ({})", format_bytes(bytes.len() as u64));
        rt.record_clip_entry("image", label, my_name, Some(bytes.clone()));
        if !target_peers.is_empty() {
            let _ = std::thread::Builder::new()
                .name("auralsle-lan-clip-tx".into())
                .spawn(move || {
                    for peer in target_peers {
                        let _ = push_clipboard_to_peer(&peer, &local, "image", &bytes);
                    }
                });
        }
    } else {
        if text.len() > MAX_CLIP_TEXT_BYTES {
            return;
        }
        rt.record_clip_entry("text", text.to_owned(), my_name, None);
        if !target_peers.is_empty() {
            let bytes = text.as_bytes().to_vec();
            let _ = std::thread::Builder::new()
                .name("auralsle-lan-clip-tx".into())
                .spawn(move || {
                    for peer in target_peers {
                        let _ = push_clipboard_to_peer(&peer, &local, "text", &bytes);
                    }
                });
        }
    }
}

pub fn push_current_clipboard_now(text: &str) {
    if text.trim().is_empty() {
        runtime().push_event(LanEvent::Toast("剪贴板暂无可推送内容".to_owned()));
        return;
    }
    notify_local_clipboard_change(text);
    runtime().push_event(LanEvent::Toast("已推送当前剪贴板至手机与在线设备".to_owned()));
}

pub fn push_image_clipboard_now(bytes: &[u8]) {
    if bytes.is_empty() || bytes.len() > MAX_CLIP_IMAGE_BYTES {
        return;
    }
    let rt = runtime();
    let host_name = rt.cfg.lock().map(|c| c.device_name.clone()).unwrap_or_else(|_| "电脑".to_owned());
    rt.record_clip_entry("image", "电脑图片剪贴板".to_owned(), host_name, Some(bytes.to_vec()));
}

pub fn send_files_to_selected(paths: &[PathBuf]) {
    send_paths_to_target(paths, None);
}

/// 纯逻辑路由判定：
/// - `None` => 仅发往手机快传队列（`to_mobile = true`, `pc_targets = []`，绝不误传电脑！）
/// - `Some(TARGET_ALL_PEERS)` => 同时发往手机快传队列与全部在线已配对电脑
/// - `Some(peer_id)` => 仅发往指定电脑（`to_mobile = false`）
pub(crate) fn resolve_send_targets(
    target: Option<&str>,
    trusted: &[TrustedPeer],
    online: &[OnlinePeer],
) -> (bool, Vec<TrustedPeer>) {
    match target {
        None => (true, Vec::new()),
        Some(TARGET_ALL_PEERS) => {
            let pcs = trusted
                .iter()
                .filter_map(|tp| {
                    online.iter().find(|op| op.id == tp.id).map(|op| {
                        let mut cloned = tp.clone();
                        cloned.last_addr = op.addr.clone();
                        cloned
                    })
                })
                .collect();
            (true, pcs)
        }
        Some(peer_id) => {
            let mut pcs = Vec::new();
            if let Some(mut tp) = trusted.iter().find(|p| p.id == peer_id).cloned() {
                if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                    tp.last_addr = op.addr.clone();
                }
                pcs.push(tp);
            }
            (false, pcs)
        }
    }
}

/// 支持同时发送文件与文件夹（文件夹自动在后台打包临时 ZIP 并发送完毕后清理）。
/// `target_override = None` 使用当前选中目标；`Some(None)` 仅发往手机快传队列；
/// `Some(Some(TARGET_ALL_PEERS))` 群发手机+在线电脑；`Some(Some(peer_id))` 定向发送指定电脑。
pub fn send_paths_to_target(paths: &[PathBuf], target_override: Option<Option<String>>) {
    let valid: Vec<PathBuf> = paths
        .iter()
        .filter(|p| p.is_file() || p.is_dir())
        .cloned()
        .collect();
    if valid.is_empty() {
        return;
    }
    let rt = runtime();
    let cfg = config();
    let target = target_override.unwrap_or_else(selected_target);
    let online = online_peers();
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // 若选中目标是官方 LocalSend 设备，直接走标准 LocalSend v2 协议直传（保留文件夹结构，无需配对/打包）
    if let Some(tid_str) = target.as_deref() {
        if let Some(ls_peer) = online
            .iter()
            .find(|p| p.id == tid_str && p.is_localsend())
            .cloned()
        {
            let rt_bg = Arc::clone(rt);
            let _ = std::thread::Builder::new()
                .name("auralsle-ls-file-tx".into())
                .spawn(move || {
                    let tx_id = random_hex(6);
                    let cancel_flag = Arc::new(AtomicBool::new(false));
                    if let Ok(mut flags) = rt_bg.cancel_flags.lock() {
                        flags.insert(tx_id.clone(), Arc::clone(&cancel_flag));
                    }
                    let label = if valid.len() == 1 {
                        valid[0]
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("file")
                            .to_owned()
                    } else {
                        format!("{} 项文件", valid.len())
                    };
                    let first_path = valid[0].to_string_lossy().into_owned();
                    rt_bg.upsert_transfer(
                        &tx_id,
                        &label,
                        &ls_peer.name,
                        "out",
                        0,
                        0,
                        "active",
                        Some(first_path),
                    );
                    let rt_prog = Arc::clone(&rt_bg);
                    let tid = tx_id.clone();
                    let lb_prog = label.clone();
                    let pn_prog = ls_peer.name.clone();
                    let mut last_total = 0u64;
                    let mut last_ui = Instant::now();
                    let res = send_files_to_localsend_peer_cancellable(
                        &ls_peer,
                        &local,
                        &valid,
                        &cancel_flag,
                        |done, total| {
                            last_total = total;
                            if last_ui.elapsed() >= Duration::from_millis(120) || done == total {
                                last_ui = Instant::now();
                                rt_prog.upsert_transfer(
                                    &tid, &lb_prog, &pn_prog, "out", done, total, "active", None,
                                );
                            }
                        },
                    );
                    match res {
                        Ok(cnt) => {
                            rt_bg.upsert_transfer(
                                &tx_id,
                                &label,
                                &ls_peer.name,
                                "out",
                                last_total,
                                last_total,
                                "done",
                                None,
                            );
                            rt_bg.push_event(LanEvent::Toast(format!(
                                "已通过 LocalSend 发送 {cnt} 个文件到 {}",
                                ls_peer.name
                            )));
                        }
                        Err(e) => {
                            rt_bg.upsert_transfer(
                                &tx_id,
                                &label,
                                &ls_peer.name,
                                "out",
                                0,
                                last_total,
                                "error",
                                None,
                            );
                            rt_bg.push_event(LanEvent::Toast(format!("LocalSend 发送失败：{e}")));
                        }
                    }
                });
            return;
        }
    }
    let (to_mobile, pc_targets) = resolve_send_targets(target.as_deref(), &cfg.trusted_peers, &online);

    if to_mobile {
        for p in &valid {
            if p.is_file() {
                rt.add_outbox_file(p);
            }
        }
    }

    let has_dirs = valid.iter().any(|p| p.is_dir());
    if to_mobile && pc_targets.is_empty() && !has_dirs {
        rt.push_event(LanEvent::Toast(format!(
            "已将 {} 个文件发送到手机快传，手机端可直接下载",
            valid.len()
        )));
        return;
    }

    let rt_bg = Arc::clone(rt);
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-file-tx".into())
        .spawn(move || {
            let mut prepared: Vec<(PathBuf, bool)> = Vec::new();
            for p in valid {
                if p.is_dir() {
                    let dname = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("folder")
                        .to_owned();
                    rt_bg.push_event(LanEvent::Toast(format!("正在打包文件夹「{dname}」…")));
                    match pack_folder_to_temp_zip(&p) {
                        Ok(zp) => {
                            if to_mobile {
                                rt_bg.add_outbox_file(&zp);
                            }
                            prepared.push((zp, to_mobile && pc_targets.is_empty()));
                        }
                        Err(err) => {
                            rt_bg.push_event(LanEvent::Toast(format!("打包失败：{err}")));
                        }
                    }
                } else {
                    prepared.push((p, false));
                }
            }
            if pc_targets.is_empty() {
                if to_mobile && !prepared.is_empty() {
                    rt_bg.push_event(LanEvent::Toast(format!(
                        "已将 {} 项发送到手机快传，手机端可直接下载",
                        prepared.len()
                    )));
                }
                return;
            }
            for peer in &pc_targets {
                for (path, _keep_for_outbox) in &prepared {
                    let tx_id = random_hex(6);
                    let cancel_flag = Arc::new(AtomicBool::new(false));
                    if let Ok(mut flags) = rt_bg.cancel_flags.lock() {
                        flags.insert(tx_id.clone(), Arc::clone(&cancel_flag));
                    }
                    let fname = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file")
                        .to_owned();
                    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    rt_bg.upsert_transfer(
                        &tx_id,
                        &fname,
                        &peer.name,
                        "out",
                        0,
                        size,
                        "active",
                        Some(path.to_string_lossy().into_owned()),
                    );
                    let rt_prog = Arc::clone(&rt_bg);
                    let tid = tx_id.clone();
                    let fn_prog = fname.clone();
                    let pn_prog = peer.name.clone();
                    let res = send_file_to_peer_cancellable(
                        peer,
                        &local,
                        path,
                        &cancel_flag,
                        move |done, total| {
                            rt_prog.upsert_transfer(
                                &tid, &fn_prog, &pn_prog, "out", done, total, "active", None,
                            );
                        },
                    );
                    match res {
                        Ok(()) => {
                            rt_bg.upsert_transfer(
                                &tx_id, &fname, &peer.name, "out", size, size, "done", None,
                            );
                            rt_bg.push_event(LanEvent::Toast(format!(
                                "已发送 {fname} 到 {}",
                                peer.name
                            )));
                        }
                        Err(e) => {
                            rt_bg.upsert_transfer(
                                &tx_id, &fname, &peer.name, "out", 0, size, "error", None,
                            );
                            rt_bg.push_event(LanEvent::Toast(format!("发送失败：{e}")));
                        }
                    }
                }
            }
            // 若打包临时 ZIP 仅用于电脑直传（未保留到手机 outbox），发送完成后立即清理
            if !to_mobile {
                for (path, _) in prepared {
                    if path.starts_with(std::env::temp_dir())
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|s| s.starts_with("auraisle-dir-") && s.ends_with(".zip"))
                    {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
        });
}

pub fn pair_peer_async(addr: String, pin: String) {
    let rt = Arc::clone(runtime());
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-pair".into())
        .spawn(move || match pair_with_peer(&addr, &pin, &local) {
            Ok(tp) => {
                let name = tp.name.clone();
                update_config(|c| {
                    c.trusted_peers.retain(|p| p.id != tp.id);
                    c.trusted_peers.push(tp);
                });
                rt.push_event(LanEvent::Toast(format!("已配对设备：{name}")));
            }
            Err(err) => {
                rt.push_event(LanEvent::Toast(err));
            }
        });
}

pub fn probe_manual_peer_async(addr: String) {
    let rt = Arc::clone(runtime());
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-probe".into())
        .spawn(move || match probe_peer(&addr) {
            Ok((norm_addr, info)) => {
                let name = info.name.clone();
                if let Ok(mut map) = rt.online_peers.lock() {
                    map.insert(
                        info.id.clone(),
                        OnlinePeer {
                            id: info.id,
                            name: info.name,
                            os: info.os,
                            addr: norm_addr,
                            last_seen: Instant::now(),
                            pair_ready: info.pair_ready,
                            protocol: PeerProtocol::AuraIsle,
                        },
                    );
                }
                rt.push_event(LanEvent::Toast(format!("已发现设备：{name}")));
            }
            Err(err) => {
                rt.push_event(LanEvent::Toast(err));
            }
        });
}

pub fn unpair_peer(peer_id: &str) {
    update_config(|c| c.trusted_peers.retain(|p| p.id != peer_id));
    if selected_target().as_deref() == Some(peer_id) {
        set_selected_target(None);
    }
    runtime().push_event(LanEvent::Toast("已解除设备配对".to_owned()));
}

pub fn open_folder_or_file(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = path;
    }
}

pub fn has_active_mobile_client() -> bool {
    let rt = runtime();
    if rt.mobile_clients.load(Ordering::Acquire) > 0 {
        return true;
    }
    let last = rt.last_remote_poll_unix.load(Ordering::Acquire);
    last > 0 && (chrono::Utc::now().timestamp() - last) <= 20
}

pub fn publish_remote_snapshot(snap: RemoteSnapshot) {
    if let Ok(mut g) = runtime().remote_snapshot.lock() {
        *g = snap;
    }
}

pub fn current_media_cover_hash() -> String {
    runtime()
        .media_cover_jpeg
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|(h, _)| h.clone()))
        .unwrap_or_default()
}

pub fn publish_media_cover(hash: String, jpeg: Option<Vec<u8>>) {
    let rt = runtime();
    let changed = if let Ok(mut g) = rt.media_cover_jpeg.lock() {
        let prev_key = g.as_ref().map(|(h, b)| (h.clone(), b.len()));
        match jpeg {
            Some(bytes) if !bytes.is_empty() && !hash.is_empty() => {
                let next_key = Some((hash.clone(), bytes.len()));
                *g = Some((hash, bytes));
                prev_key != next_key
            }
            _ => {
                let was_some = g.is_some();
                *g = None;
                was_some
            }
        }
    } else {
        false
    };
    if changed {
        rt.bump_sse();
    }
}

pub fn publish_local_lyrics(hash: String, payload: Option<SyncedLyricsPayload>) {
    let rt = runtime();
    let changed = if let Ok(mut g) = rt.local_lyrics.lock() {
        let prev_h = g.as_ref().map(|(h, _)| h.as_str()).unwrap_or("");
        let next_h = if payload.is_some() { hash.as_str() } else { "" };
        if prev_h == next_h {
            false
        } else {
            *g = payload.filter(|_| !hash.is_empty()).map(|p| (hash, p));
            true
        }
    } else {
        false
    };
    if changed {
        rt.bump_sse();
    }
}

pub fn current_local_lyrics() -> Option<(String, SyncedLyricsPayload)> {
    runtime().local_lyrics.lock().ok().and_then(|g| g.clone())
}

pub fn pending_trust_requests() -> Vec<PendingTrustRequest> {
    runtime()
        .pending_trusts
        .lock()
        .map(|v| v.iter().filter(|r| r.status == "pending").cloned().collect())
        .unwrap_or_default()
}

impl LanRuntime {
    pub fn note_diag(&self, f: impl FnOnce(&mut LanDiagnostics)) {
        if let Ok(mut d) = self.diagnostics.lock() {
            f(&mut d);
        }
    }

    pub fn notify_pair_signal(&self) {
        let (lock, cv) = &self.pair_signal;
        if let Ok(mut gen) = lock.lock() {
            *gen = gen.wrapping_add(1);
            cv.notify_all();
        }
    }
}

pub fn diagnostics_snapshot() -> LanDiagnostics {
    runtime()
        .diagnostics
        .lock()
        .map(|d| d.clone())
        .unwrap_or_default()
}

pub fn sync_shelf_files(paths: &[PathBuf]) {
    let rt = runtime();
    let mut next: Vec<OutboxFile> = Vec::with_capacity(paths.len().min(24));
    for p in paths.iter().take(24) {
        let Ok(meta) = std::fs::metadata(p) else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned());
        let h = sha256_hex(p.to_string_lossy().as_bytes());
        next.push(OutboxFile {
            id: format!("sh_{}", &h[..8]),
            name,
            size: meta.len(),
            at: String::new(),
            path: p.clone(),
        });
    }
    let changed = {
        let mut g = rt.shelf_files.lock().unwrap_or_else(|e| e.into_inner());
        let same = g.len() == next.len()
            && g.iter().zip(next.iter()).all(|(a, b)| a.id == b.id && a.size == b.size);
        if !same {
            *g = next;
        }
        !same
    };
    if changed {
        rt.bump_sse();
    }
}

pub fn signal_pair_update() {
    runtime().notify_pair_signal();
}

pub fn approve_trust_request(req_id: &str) -> Option<TrustedMobile> {
    let rt = runtime();
    let new_tok = random_token_url_safe();
    let name = {
        let mut g = rt.pending_trusts.lock().unwrap_or_else(|e| e.into_inner());
        let item = g.iter_mut().find(|r| r.id == req_id)?;
        item.status = "approved".to_owned();
        item.issued_token = Some(new_tok.clone());
        item.name.clone()
    };
    rt.notify_pair_signal();
    let mob = TrustedMobile {
        id: random_hex(6),
        name,
        token: new_tok,
        added_at: chrono::Local::now().format("%m-%d %H:%M").to_string(),
    };
    let mob_clone = mob.clone();
    update_config(|c| {
        c.trusted_mobiles.retain(|m| m.token != mob_clone.token);
        while c.trusted_mobiles.len() >= 16 {
            c.trusted_mobiles.remove(0);
        }
        c.trusted_mobiles.push(mob_clone);
    });
    rt.push_event(LanEvent::Toast(format!("已信任手机设备：{}", mob.name)));
    Some(mob)
}

pub fn reject_trust_request(req_id: &str) {
    let rt = runtime();
    if let Ok(mut g) = rt.pending_trusts.lock() {
        if let Some(item) = g.iter_mut().find(|r| r.id == req_id) {
            item.status = "rejected".to_owned();
        }
    }
    rt.notify_pair_signal();
}

pub fn pending_peer_pair_requests() -> Vec<PendingPeerPairRequest> {
    let Ok(mut g) = runtime().pending_peer_pairs.lock() else {
        return Vec::new();
    };
    g.retain(|r| r.created_at.elapsed() < Duration::from_secs(120));
    g.iter().filter(|r| r.status == "pending").cloned().collect()
}

pub fn approve_peer_pair_request(req_id: &str) -> Option<TrustedPeer> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    let rt = runtime();
    let psk = protocol::random_bytes::<32>();
    let psk_b64 = B64.encode(psk);
    let tp = {
        let mut g = rt.pending_peer_pairs.lock().unwrap_or_else(|e| e.into_inner());
        let item = g.iter_mut().find(|r| r.id == req_id)?;
        item.status = "approved".to_owned();
        item.psk_b64 = Some(psk_b64.clone());
        TrustedPeer {
            id: item.peer_id.clone(),
            name: item.name.clone(),
            os: item.os.clone(),
            last_addr: item.addr.clone(),
            psk_b64,
            paired_at: chrono::Utc::now().timestamp(),
        }
    };
    let tp_save = tp.clone();
    update_config(|c| {
        c.trusted_peers.retain(|p| p.id != tp_save.id);
        c.trusted_peers.push(tp_save);
    });
    rt.push_event(LanEvent::Toast(format!("已同意电脑免密互联：{}", tp.name)));
    Some(tp)
}

pub fn reject_peer_pair_request(req_id: &str) {
    if let Ok(mut g) = runtime().pending_peer_pairs.lock() {
        if let Some(item) = g.iter_mut().find(|r| r.id == req_id) {
            item.status = "rejected".to_owned();
        }
    }
}

pub fn approve_pair_request(req_id: &str, is_pc_peer: bool) {
    if is_pc_peer {
        let _ = approve_peer_pair_request(req_id);
    } else {
        let _ = approve_trust_request(req_id);
    }
}

pub fn reject_pair_request(req_id: &str, is_pc_peer: bool) {
    if is_pc_peer {
        reject_peer_pair_request(req_id);
    } else {
        reject_trust_request(req_id);
    }
}

/// 发起 PC ↔ PC 免密连接请求：对方灵动岛弹出「同意 / 拒绝」，点击同意即自动交换密钥并完成配对。
pub fn request_passwordless_peer_pair_async(addr: String) {
    let rt = Arc::clone(runtime());
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-p2p-req".into())
        .spawn(move || {
            let norm = if addr.contains(':') {
                addr.trim().to_owned()
            } else {
                format!("{}:{DEFAULT_HTTP_PORT}", addr.trim())
            };
            let agent = lan_http_agent(Duration::from_secs(4));
            let body = serde_json::json!({
                "id": local.id,
                "name": local.name,
                "os": local.os,
                "http_port": local.http_port,
            });
            let req_url = format!("http://{norm}/api/pair/approve-request");
            let req_id = match agent
                .post(&req_url)
                .set("Content-Type", "application/json; charset=utf-8")
                .send_string(&body.to_string())
            {
                Ok(resp) => resp
                    .into_string()
                    .ok()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|v| v.get("request_id").and_then(|x| x.as_str()).map(str::to_owned))
                    .unwrap_or_default(),
                Err(e) => {
                    rt.push_event(LanEvent::Toast(format!("免密请求发送失败：{e}")));
                    return;
                }
            };
            if req_id.is_empty() {
                rt.push_event(LanEvent::Toast("对方暂不支持免密互联，请改用 6 位配对码".to_owned()));
                return;
            }
            rt.push_event(LanEvent::Toast("已向对方发送免密连接请求，等待对方在灵动岛点击「同意」…".to_owned()));
            let poll_url = format!("http://{norm}/api/pair/approve-poll?id={req_id}");
            for _ in 0..45 {
                std::thread::sleep(Duration::from_millis(800));
                if let Ok(resp) = agent.get(&poll_url).call() {
                    if let Ok(raw) = resp.into_string() {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                            match v.get("status").and_then(|x| x.as_str()).unwrap_or("") {
                                "approved" => {
                                    let pid = v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_owned();
                                    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("AuraIsle").to_owned();
                                    let os = v.get("os").and_then(|x| x.as_str()).unwrap_or("Windows").to_owned();
                                    let psk_b64 = v.get("psk_b64").and_then(|x| x.as_str()).unwrap_or("").to_owned();
                                    if !pid.is_empty() && !psk_b64.is_empty() {
                                        let tp = TrustedPeer {
                                            id: pid,
                                            name: name.clone(),
                                            os,
                                            last_addr: norm.clone(),
                                            psk_b64,
                                            paired_at: chrono::Utc::now().timestamp(),
                                        };
                                        update_config(|c| {
                                            c.trusted_peers.retain(|p| p.id != tp.id);
                                            c.trusted_peers.push(tp);
                                        });
                                        rt.push_event(LanEvent::Toast(format!("已免密配对设备：{name} ✓")));
                                    }
                                    return;
                                }
                                "rejected" => {
                                    rt.push_event(LanEvent::Toast("对方拒绝了免密连接请求".to_owned()));
                                    return;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            rt.push_event(LanEvent::Toast("免密连接等待超时，请重试".to_owned()));
        });
}

pub fn revoke_trusted_mobile(mob_id: &str) {
    update_config(|c| c.trusted_mobiles.retain(|m| m.id != mob_id));
    runtime().push_event(LanEvent::Toast("已撤销手机信任凭证".to_owned()));
}

pub fn study_partner_presence() -> Option<StudyPresence> {
    let now = chrono::Utc::now().timestamp();
    runtime()
        .study_partner
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|p| now.saturating_sub(p.updated_unix) <= 45)
}

pub fn send_highfive_to_peer_async(peer_id: Option<String>) {
    let rt = Arc::clone(runtime());
    let cfg = config();
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let online = online_peers();
    let mut targets: Vec<TrustedPeer> = Vec::new();
    if let Some(ref pid) = peer_id {
        if let Some(mut tp) = cfg.trusted_peers.iter().find(|p| &p.id == pid).cloned() {
            if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                tp.last_addr = op.addr.clone();
            }
            targets.push(tp);
        }
    } else {
        for tp in &cfg.trusted_peers {
            if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                let mut cloned = tp.clone();
                cloned.last_addr = op.addr.clone();
                targets.push(cloned);
            }
        }
        if targets.is_empty() {
            targets = cfg.trusted_peers.clone();
        }
    }
    if targets.is_empty() {
        rt.push_event(LanEvent::Toast("暂无已配对电脑可发送跨屏击掌".to_owned()));
        return;
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-highfive".into())
        .spawn(move || {
            use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
            use ring::rand::SecureRandom as _;
            let mut ok_names: Vec<String> = Vec::new();
            let mut last_err = String::new();
            for peer in targets {
                let Some(psk) = peer.psk() else {
                    last_err = "配对密钥无效".to_owned();
                    continue;
                };
                let body = serde_json::json!({ "from_name": local.name, "ts": chrono::Utc::now().timestamp() }).to_string();
                let mut nonce = [0u8; 12];
                if ring::rand::SystemRandom::new().fill(&mut nonce).is_err() {
                    last_err = "随机数生成失败".to_owned();
                    continue;
                }
                let ct = match protocol::encrypt_aes_gcm(&psk, &nonce, local.id.as_bytes(), body.as_bytes()) {
                    Ok(c) => c,
                    Err(e) => {
                        last_err = e;
                        continue;
                    }
                };
                let url = format!("http://{}/api/peer/highfive", peer.last_addr);
                match lan_http_agent(Duration::from_secs(4))
                    .post(&url)
                    .set("X-Aura-Peer", &local.id)
                    .set("X-Aura-Nonce", &B64.encode(nonce))
                    .set("Content-Type", "application/octet-stream")
                    .send_bytes(&ct)
                {
                    Ok(_) => ok_names.push(peer.name),
                    Err(e) => last_err = format!("{e}"),
                }
            }
            if !ok_names.is_empty() {
                rt.push_event(LanEvent::Toast(format!("已向 {} 发送跨屏击掌 ✋", ok_names.join("、"))));
            } else {
                rt.push_event(LanEvent::Toast(format!("发送跨屏击掌失败：{last_err}")));
            }
        });
}

pub fn publish_local_study_presence(activity: &str, focus_remaining_secs: u32) {
    if cfg!(test) {
        return;
    }
    let rt = Arc::clone(runtime());
    let cfg = config();
    if !cfg.study_room_enabled {
        return;
    }
    {
        let mut last = rt.last_study_push.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let presence = StudyPresence {
        from_id: local.id.clone(),
        from_name: local.name.clone(),
        activity: activity.to_owned(),
        focus_remaining_secs,
        updated_unix: chrono::Utc::now().timestamp(),
    };
    let online = online_peers();
    let _ = std::thread::Builder::new()
        .name("auralsle-study-sync".into())
        .spawn(move || {
            if cfg.study_room_mode == 1 && !cfg.study_room_relay_url.trim().is_empty() && !cfg.study_room_code.trim().is_empty() {
                let url = format!(
                    "{}/room/{}",
                    cfg.study_room_relay_url.trim_end_matches('/'),
                    cfg.study_room_code.trim()
                );
                if let Ok(resp) = ureq::post(&url)
                    .timeout(Duration::from_secs(4))
                    .set("Content-Type", "application/json")
                    .send_string(&serde_json::to_string(&presence).unwrap_or_default())
                {
                    if let Ok(raw) = resp.into_string() {
                        if let Ok(partner) = serde_json::from_str::<StudyPresence>(&raw) {
                            if partner.from_id != presence.from_id {
                                if let Ok(mut g) = rt.study_partner.lock() {
                                    *g = Some(partner);
                                }
                            }
                        }
                    }
                }
                return;
            }
            let target = cfg
                .trusted_peers
                .iter()
                .find(|p| cfg.study_room_peer_id.is_empty() || p.id == cfg.study_room_peer_id)
                .cloned();
            let Some(mut peer) = target else { return };
            if let Some(op) = online.iter().find(|p| p.id == peer.id) {
                peer.last_addr = op.addr.clone();
            }
            let Some(psk) = peer.psk() else { return };
            let Ok(payload) = serde_json::to_vec(&presence) else { return };
            let mut nonce = [0u8; 12];
            use ring::rand::SecureRandom as _;
            if ring::rand::SystemRandom::new().fill(&mut nonce).is_err() {
                return;
            }
            if let Ok(ct) = protocol::encrypt_aes_gcm(&psk, &nonce, local.id.as_bytes(), &payload) {
                use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
                let url = format!("http://{}/api/peer/study-presence", peer.last_addr);
                let _ = lan_http_agent(Duration::from_secs(3))
                    .post(&url)
                    .set("X-Aura-Peer", &local.id)
                    .set("X-Aura-Nonce", &B64.encode(nonce))
                    .set("Content-Type", "application/octet-stream")
                    .send_bytes(&ct);
            }
        });
}

pub fn audio_status() -> audio_sync::AudioHubStatus {
    runtime().audio_hub.status_snapshot()
}

pub fn audio_kick_listener(id: &str) {
    runtime().audio_hub.kick_listener(id);
}

pub fn audio_kick_all() {
    runtime().audio_hub.kick_all();
}

pub fn audio_stop_uplink() {
    runtime().audio_hub.stop_uplink();
}

pub fn audio_diag_lines() -> Vec<String> {
    audio_sync::diag_recent_lines()
}

pub fn audio_diag_path() -> std::path::PathBuf {
    audio_sync::diag_log_path()
}

pub fn audio_diag_clear() {
    audio_sync::diag_clear();
}

pub fn audio_set_clean_loopback(enabled: bool) {
    update_config(|c| c.audio_clean_loopback = enabled);
    runtime().audio_hub.clean_loopback.store(enabled, Ordering::Release);
    runtime().notify_repaint();
}

pub fn audio_start_quality_probe() {
    let cfg = config();
    let codec = audio_sync::codec_name(cfg.audio_default_codec).to_owned();
    let role = audio_sync::role_label(cfg.audio_channel_role).to_owned();
    let eq = audio_sync::eq_preset_label(cfg.audio_eq_preset).to_owned();
    runtime().audio_hub.start_quality_probe(codec, role, eq);
}

pub fn audio_quality_probe_status() -> audio_sync::QualityProbeStatus {
    runtime().audio_hub.quality_probe_status()
}

pub fn audio_probe_feed_if_active(pcm_f32: &[f32], source_tag: &str) {
    runtime().audio_hub.feed_quality_probe_f32(pcm_f32, source_tag);
}

pub fn sync_audio_hub_from_config() {
    let cfg = config();
    let rt = runtime();
    rt.audio_hub.apply_config(
        cfg.audio_share_enabled,
        cfg.audio_sync_delay_ms,
        cfg.audio_default_codec,
    );
    rt.audio_hub.capture_source.store(cfg.audio_capture_source.min(2), Ordering::Release);
    rt.audio_hub.set_capture_target_pid(cfg.audio_capture_pid);
    rt.audio_hub.set_fec_enabled(cfg.audio_fec_enabled);
    rt.audio_hub.clean_loopback.store(cfg.audio_clean_loopback, Ordering::Release);
    rt.audio_hub.set_sound_fx(cfg.audio_channel_role, cfg.audio_eq_preset);
    rt.audio_hub.send_muted.store(cfg.audio_send_muted, Ordering::Release);
    rt.audio_hub.set_local_offset_ms(cfg.audio_local_offset_ms);
    rt.audio_hub.set_uplink_volume(cfg.audio_recv_gain_pct, cfg.audio_recv_muted);
    rt.audio_hub.set_output_device_id(&cfg.audio_output_device_id);
    rt.audio_hub.configure_multiout(cfg.audio_multiout_enabled, &cfg.audio_multiout_devices);
    rt.audio_receiver.set_local_offset_ms(cfg.audio_local_offset_ms);
    rt.audio_receiver.set_volume(cfg.audio_recv_gain_pct, cfg.audio_recv_muted);
    rt.audio_receiver.set_sound_fx(cfg.audio_channel_role, cfg.audio_eq_preset);
    rt.audio_receiver.set_output_device_id(&cfg.audio_output_device_id);
}

pub fn publish_local_song_info(mut info: SyncedSongInfo) {
    if info.position_ms == 0 && info.position_secs > 0.0 {
        info.position_ms = (info.position_secs.max(0.0) * 1000.0).round() as u64;
    }
    if info.duration_ms == 0 && info.duration_secs > 0.0 {
        info.duration_ms = (info.duration_secs.max(0.0) * 1000.0).round() as u64;
    }
    let rt = runtime();
    let changed = if let Ok(mut g) = rt.local_song_info.lock() {
        let elapsed_s = info.updated_unix_ms.saturating_sub(g.updated_unix_ms) as f64 / 1000.0;
        let expected_pos = if g.playing { g.position_secs + elapsed_s.clamp(0.0, 10.0) } else { g.position_secs };
        let pos_jumped = (info.position_secs - expected_pos).abs() >= 2.2;
        let diff = g.title != info.title
            || g.artist != info.artist
            || g.album != info.album
            || g.playing != info.playing
            || g.lyric_line != info.lyric_line
            || g.lyric_sub != info.lyric_sub
            || g.lyric_hash != info.lyric_hash
            || g.cover_hash != info.cover_hash
            || (g.duration_secs - info.duration_secs).abs() >= 0.5
            || pos_jumped;
        *g = info;
        diff
    } else {
        false
    };
    if changed {
        rt.bump_sse();
    }
}

pub fn clear_local_song_info() {
    let rt = runtime();
    let cleared = if let Ok(mut g) = rt.local_song_info.lock() {
        if !g.title.is_empty() {
            *g = SyncedSongInfo::default();
            true
        } else {
            false
        }
    } else {
        false
    };
    if cleared {
        rt.bump_sse();
    }
}

pub fn current_local_song_info(known_cover_hash: Option<&str>) -> SyncedSongInfo {
    let rt = runtime();
    let mut info = rt.local_song_info.lock().map(|g| g.clone()).unwrap_or_default();
    let mut remote_jpeg: Option<Vec<u8>> = None;
    if info.title.trim().is_empty() && rt.audio_hub.uplink_active.load(Ordering::Acquire) {
        if let Ok(g) = rt.synced_remote_media.lock() {
            if let Some(ref st) = *g {
                if st.updated_at.elapsed() <= Duration::from_secs(12) {
                    info = st.info.clone();
                    let pos = if info.playing {
                        let p = info.position_secs + st.updated_at.elapsed().as_secs_f64();
                        if info.duration_secs > 0.0 { p.min(info.duration_secs) } else { p }
                    } else {
                        info.position_secs
                    };
                    info.position_secs = pos;
                    info.position_ms = (pos.max(0.0) * 1000.0).round() as u64;
                    info.duration_ms = (info.duration_secs.max(0.0) * 1000.0).round() as u64;
                    remote_jpeg = st.cover_jpeg.clone();
                }
            }
        }
    }
    if info.lyric_hash.is_empty() && !info.title.trim().is_empty() {
        if let Some((l_hash, payload)) = current_local_lyrics() {
            if payload.song_name.trim().eq_ignore_ascii_case(info.title.trim()) {
                info.lyric_hash = l_hash;
            }
        }
    }
    let hd_prefix = format!("{}|{}|", info.title.trim(), info.artist.trim());
    let cur_h = current_media_cover_hash();
    if !info.title.trim().is_empty()
        && !info.cover_hash.ends_with("|hd")
        && cur_h.starts_with(&hd_prefix)
        && cur_h.ends_with("|hd")
    {
        info.cover_hash = cur_h;
        remote_jpeg = None;
    } else if info.cover_hash.is_empty() && !info.title.trim().is_empty() && !cur_h.is_empty() {
        info.cover_hash = cur_h;
    }
    let skip_cover = known_cover_hash.is_some_and(|h| h == "skip" || (!h.is_empty() && h == info.cover_hash));
    if skip_cover {
        info.cover_b64 = None;
    } else if info.cover_b64.is_none() {
        if let Some(bytes) = remote_jpeg.filter(|b| !b.is_empty()) {
            use base64::Engine;
            info.cover_b64 = Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
        } else if !info.cover_hash.is_empty() {
            if let Ok(g) = rt.media_cover_jpeg.lock() {
                if let Some((ref h, ref bytes)) = *g {
                    if h == &info.cover_hash && !bytes.is_empty() {
                        use base64::Engine;
                        info.cover_b64 = Some(base64::engine::general_purpose::STANDARD.encode(bytes));
                    }
                }
            }
        }
    }
    info
}

fn same_remote_song(a: &SyncedSongInfo, b: &SyncedSongInfo) -> bool {
    a.title.trim().eq_ignore_ascii_case(b.title.trim())
        && a.artist.trim().eq_ignore_ascii_case(b.artist.trim())
}

fn decode_cover_color_image(bytes: &[u8]) -> Option<Arc<eframe::egui::ColorImage>> {
    image::load_from_memory(bytes).ok().map(|dyn_img| {
        let rgba = dyn_img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        Arc::new(eframe::egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
    })
}

fn upgrade_online_cover_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.contains("music.126.net") {
        let base = trimmed.split('?').next().unwrap_or(trimmed);
        return format!("{base}?param=1000y1000");
    }
    if trimmed.contains("y.gtimg.cn") && trimmed.contains("T002R") {
        static QQ_RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let re = QQ_RE.get_or_init(|| regex::Regex::new(r"T002R\d+x\d+M000").unwrap());
        return re.replace(trimmed, "T002R800x800M000").into_owned();
    }
    trimmed.to_owned()
}

pub fn update_synced_remote_lyrics(lyric_line: String, lyric_sub: String, lyric_hash: String) {
    let rt = runtime();
    let changed = if let Ok(mut g) = rt.synced_remote_media.lock() {
        if let Some(ref mut st) = *g {
            if st.info.lyric_line != lyric_line
                || st.info.lyric_sub != lyric_sub
                || st.info.lyric_hash != lyric_hash
            {
                st.info.lyric_line = lyric_line;
                st.info.lyric_sub = lyric_sub;
                st.info.lyric_hash = lyric_hash;
                true
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    if changed {
        rt.bump_sse();
    }
}

pub fn maybe_upgrade_lowres_cover(title: &str, artist: &str, cur_w: u32, cur_h: u32) {
    let cur_max = cur_w.max(cur_h);
    if cfg!(test) || title.trim().is_empty() || cur_max >= 480 {
        return;
    }
    let rt = runtime();
    let cache_key = format!("{}|{}", title.trim().to_lowercase(), artist.trim().to_lowercase());
    let cached = rt.media_enrich_cache.lock().ok().and_then(|m| m.get(&cache_key).cloned());
    if let Some(maybe_meta) = cached {
        if let Some((Some(bytes), _)) = maybe_meta {
            if let Some(img) = decode_cover_color_image(&bytes) {
                let new_max = img.size[0].max(img.size[1]) as u32;
                if new_max > cur_max && new_max >= 480 {
                    let hd_hash = format!("{}|{}|hd", title.trim(), artist.trim());
                    if current_media_cover_hash() != hd_hash {
                        publish_media_cover(hd_hash.clone(), Some(bytes));
                        if let Ok(mut lg) = rt.local_song_info.lock() {
                            if lg.title.trim().eq_ignore_ascii_case(title.trim())
                                && lg.artist.trim().eq_ignore_ascii_case(artist.trim())
                            {
                                lg.cover_hash = hd_hash;
                            }
                        }
                        rt.bump_sse();
                    }
                }
            }
        }
        return;
    }
    let should_spawn = rt
        .media_enrich_inflight
        .lock()
        .ok()
        .is_some_and(|mut s| s.insert(cache_key.clone()));
    if !should_spawn {
        return;
    }
    let title = title.to_owned();
    let artist = artist.to_owned();
    let ck = cache_key;
    let _ = std::thread::Builder::new()
        .name("auralsle-hd-cover".into())
        .spawn(move || {
            let meta = crate::lyrics::fetch_online_cover_and_duration(&title, &artist);
            let res = meta.map(|m| (m.cover_jpeg, m.duration_secs));
            let rt2 = runtime();
            if let Ok(mut c) = rt2.media_enrich_cache.lock() {
                if c.len() >= 64 {
                    c.clear();
                }
                c.insert(ck.clone(), res.clone());
            }
            if let Ok(mut inf) = rt2.media_enrich_inflight.lock() {
                inf.remove(&ck);
            }
            if let Some((Some(bytes), _)) = res {
                if let Some(img) = decode_cover_color_image(&bytes) {
                    let new_max = img.size[0].max(img.size[1]) as u32;
                    if new_max > cur_max && new_max >= 480 {
                        let hd_hash = format!("{}|{}|hd", title.trim(), artist.trim());
                        let mut matches_active = false;
                        if let Ok(mut lg) = rt2.local_song_info.lock() {
                            if lg.title.trim().eq_ignore_ascii_case(title.trim())
                                && lg.artist.trim().eq_ignore_ascii_case(artist.trim())
                            {
                                lg.cover_hash = hd_hash.clone();
                                matches_active = true;
                            }
                        }
                        if let Ok(mut rg) = rt2.synced_remote_media.lock() {
                            if let Some(ref mut st) = *rg {
                                if st.info.title.trim().eq_ignore_ascii_case(title.trim())
                                    && st.info.artist.trim().eq_ignore_ascii_case(artist.trim())
                                {
                                    st.cover_img = Some(img);
                                    st.cover_jpeg = Some(bytes.clone());
                                    st.info.cover_hash = hd_hash.clone();
                                    matches_active = true;
                                }
                            }
                        }
                        if matches_active {
                            publish_media_cover(hd_hash, Some(bytes));
                            audio_sync::diag_log(format!(
                                "COVER_HD_UPGRADE title={} {}px->{}px",
                                title, cur_max, new_max
                            ));
                            rt2.bump_sse();
                        }
                    }
                }
            }
        });
}

pub fn update_synced_remote_media(mut info: SyncedSongInfo) {
    if info.title.trim().is_empty() {
        clear_synced_remote_media();
        return;
    }
    let rt = runtime();
    let incoming_raw_pos = info.position_secs.max(0.0);
    let incoming_has_b64 = info.cover_b64.as_ref().is_some_and(|s| !s.trim().is_empty());

    let (mut cover_img, mut cover_jpeg) = if incoming_has_b64 {
        use base64::Engine;
        let raw = info
            .cover_b64
            .as_deref()
            .and_then(|b64| base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok());
        match raw {
            Some(bytes) => {
                let img = decode_cover_color_image(&bytes);
                if img.is_some() {
                    if info.cover_hash.trim().is_empty() {
                        info.cover_hash = format!("{}|{}|rx", info.title.trim(), info.artist.trim());
                    }
                    (img, Some(bytes))
                } else {
                    (None, None)
                }
            }
            None => (None, None),
        }
    } else {
        (None, None)
    };
    // 已解码到本地字节与纹理，避免常驻结构体反复持有大 base64 字符串
    info.cover_b64 = None;

    let mut need_enrich = false;
    let mut track_changed_or_logged = false;
    let cache_key = format!("{}|{}", info.title.trim().to_lowercase(), info.artist.trim().to_lowercase());
    let cached_enrich = rt.media_enrich_cache.lock().ok().and_then(|m| m.get(&cache_key).cloned());

    if let Ok(mut g) = rt.synced_remote_media.lock() {
        let mut is_same = false;
        let mut prev_playing = false;
        let mut prev_cover_hash = String::new();
        if let Some(ref old) = *g {
            if same_remote_song(&old.info, &info) {
                is_same = true;
                prev_playing = old.info.playing;
                prev_cover_hash = old.info.cover_hash.clone();
                if info.duration_secs <= 0.0 && old.info.duration_secs > 0.0 {
                    info.duration_secs = old.info.duration_secs;
                }
                if info.lyric_line.trim().is_empty() && !old.info.lyric_line.trim().is_empty() {
                    info.lyric_line = old.info.lyric_line.clone();
                    info.lyric_sub = old.info.lyric_sub.clone();
                }
                if info.lyric_hash.trim().is_empty() && !old.info.lyric_hash.trim().is_empty() {
                    info.lyric_hash = old.info.lyric_hash.clone();
                }
                if cover_img.is_none() && old.cover_img.is_some() {
                    cover_img = old.cover_img.clone();
                    cover_jpeg = old.cover_jpeg.clone();
                    if info.cover_hash.trim().is_empty() {
                        info.cover_hash = old.info.cover_hash.clone();
                    }
                } else if let (Some(new_im), Some(old_im)) = (cover_img.as_ref(), old.cover_img.as_ref()) {
                    let nmax = new_im.size[0].max(new_im.size[1]);
                    let omax = old_im.size[0].max(old_im.size[1]);
                    if omax >= 480 && omax > nmax {
                        cover_img = old.cover_img.clone();
                        cover_jpeg = old.cover_jpeg.clone();
                        info.cover_hash = old.info.cover_hash.clone();
                    }
                }
                // 防冻锚点 + 防回跳：Android 心跳经常返回静态锚点或略滞后的 1.2s 进度
                if old.info.playing && info.playing {
                    let elapsed = old.updated_at.elapsed().as_secs_f64();
                    let expected = old.info.position_secs + elapsed;
                    if (incoming_raw_pos - old.raw_pos_secs).abs() < 0.05 && elapsed >= 0.35 {
                        info.position_secs = expected;
                    } else if incoming_raw_pos < expected && (expected - incoming_raw_pos) < 1.2 {
                        info.position_secs = expected;
                    }
                    if info.duration_secs > 0.0 {
                        info.position_secs = info.position_secs.min(info.duration_secs);
                    }
                }
            }
        }
        // 若缓存中已有在线补全结果，切歌瞬间即刻填充或升级高清封面与时长
        if let Some(Some((ref c_jpg, c_dur))) = cached_enrich {
            if info.duration_secs <= 0.0 && c_dur > 0.0 {
                info.duration_secs = c_dur;
            }
            if let Some(ref bytes) = c_jpg {
                if let Some(img) = decode_cover_color_image(bytes) {
                    let cur_max = cover_img.as_ref().map_or(0, |im| im.size[0].max(im.size[1]));
                    let new_max = img.size[0].max(img.size[1]);
                    if cover_img.is_none() || (new_max > cur_max && new_max >= 480) {
                        cover_img = Some(img);
                        cover_jpeg = Some(bytes.clone());
                        info.cover_hash = format!("{}|{}|hd", info.title.trim(), info.artist.trim());
                    }
                }
            }
        }
        info.position_ms = (info.position_secs.max(0.0) * 1000.0).round() as u64;
        info.duration_ms = (info.duration_secs.max(0.0) * 1000.0).round() as u64;
        let cover_is_lowres = cover_img.as_ref().is_none_or(|im| im.size[0].max(im.size[1]) < 480);
        if !is_same || prev_playing != info.playing || prev_cover_hash != info.cover_hash {
            track_changed_or_logged = true;
            audio_sync::diag_log(format!(
                "MEDIA_RX src={} title={} artist={} playing={} pos={:.1}s dur={:.1}s cov={}",
                info.source_device,
                info.title,
                info.artist,
                info.playing,
                info.position_secs,
                info.duration_secs,
                cover_img.is_some()
            ));
        }
        need_enrich = !cfg!(test)
            && cached_enrich.is_none()
            && (cover_is_lowres || info.duration_secs <= 0.0);
        *g = Some(SyncedRemoteMediaState {
            info: info.clone(),
            cover_img,
            cover_jpeg: cover_jpeg.clone(),
            updated_at: Instant::now(),
            raw_pos_secs: incoming_raw_pos,
        });
    }

    if let Some(jpeg) = cover_jpeg {
        if !info.cover_hash.is_empty() {
            publish_media_cover(info.cover_hash.clone(), Some(jpeg));
        }
    }
    if track_changed_or_logged {
        rt.bump_sse();
    } else {
        rt.notify_repaint();
    }

    if need_enrich {
        let should_spawn = rt
            .media_enrich_inflight
            .lock()
            .ok()
            .is_some_and(|mut s| s.insert(cache_key.clone()));
        if should_spawn {
            let title = info.title.clone();
            let artist = info.artist.clone();
            let cover_url = info.cover_url.clone();
            let ck = cache_key;
            let _ = std::thread::Builder::new()
                .name("auralsle-media-enrich".into())
                .spawn(move || {
                    let mut jpg = if !cover_url.trim().is_empty() {
                        let upgraded = upgrade_online_cover_url(&cover_url);
                        let tried = if upgraded != cover_url {
                            crate::lyrics::fetch_image_bytes(&upgraded)
                        } else {
                            None
                        };
                        tried.or_else(|| crate::lyrics::fetch_image_bytes(&cover_url))
                    } else {
                        None
                    };
                    let mut jpg_max = jpg
                        .as_deref()
                        .and_then(decode_cover_color_image)
                        .map_or(0, |im| im.size[0].max(im.size[1]));
                    let mut dur = 0.0f64;
                    if jpg.is_none() || jpg_max < 480 || dur <= 0.0 {
                        if let Some(meta) = crate::lyrics::fetch_online_cover_and_duration(&title, &artist) {
                            if dur <= 0.0 && meta.duration_secs > 0.0 {
                                dur = meta.duration_secs;
                            }
                            if let Some(cand) = meta.cover_jpeg {
                                let cmax = decode_cover_color_image(&cand).map_or(0, |im| im.size[0].max(im.size[1]));
                                if jpg.is_none() || cmax > jpg_max {
                                    jpg = Some(cand);
                                    jpg_max = cmax;
                                }
                            }
                        }
                    }
                    let res = (jpg.is_some() || dur > 0.0).then(|| (jpg.clone(), dur));
                    let rt2 = runtime();
                    if let Ok(mut c) = rt2.media_enrich_cache.lock() {
                        if c.len() >= 64 {
                            c.clear();
                        }
                        c.insert(ck.clone(), res);
                    }
                    if let Ok(mut inf) = rt2.media_enrich_inflight.lock() {
                        inf.remove(&ck);
                    }
                    if jpg.is_some() || dur > 0.0 {
                        let decoded = jpg.as_deref().and_then(decode_cover_color_image);
                        let online_hash = format!("{}|{}|hd", title.trim(), artist.trim());
                        let mut patched_cov: Option<(String, Vec<u8>)> = None;
                        let mut patched = false;
                        if let Ok(mut g) = rt2.synced_remote_media.lock() {
                            if let Some(ref mut st) = *g {
                                if st.info.title.trim().eq_ignore_ascii_case(title.trim())
                                    && st.info.artist.trim().eq_ignore_ascii_case(artist.trim())
                                {
                                    if st.info.duration_secs <= 0.0 && dur > 0.0 {
                                        st.info.duration_secs = dur;
                                        st.info.duration_ms = (dur.max(0.0) * 1000.0).round() as u64;
                                        patched = true;
                                    }
                                    if let (Some(img), Some(bytes)) = (decoded, jpg.clone()) {
                                        let cur_max = st.cover_img.as_ref().map_or(0, |im| im.size[0].max(im.size[1]));
                                        let new_max = img.size[0].max(img.size[1]);
                                        if st.cover_img.is_none() || (new_max > cur_max && new_max >= 480) {
                                            st.cover_img = Some(img);
                                            st.cover_jpeg = Some(bytes.clone());
                                            st.info.cover_hash = online_hash.clone();
                                            patched_cov = Some((online_hash.clone(), bytes));
                                            patched = true;
                                        }
                                    }
                                }
                            }
                        }
                        if let Some((h, b)) = patched_cov {
                            publish_media_cover(h, Some(b));
                        }
                        if patched {
                            audio_sync::diag_log(format!(
                                "MEDIA_ENRICH title={} dur={:.1}s cov={}B ({}px)",
                                title,
                                dur,
                                jpg.as_ref().map_or(0, |b| b.len()),
                                jpg_max
                            ));
                            rt2.bump_sse();
                        }
                    }
                });
        }
    }
}

pub fn clear_synced_remote_media() {
    let rt = runtime();
    if let Ok(mut g) = rt.synced_remote_media.lock() {
        if g.take().is_some() {
            drop(g);
            rt.bump_sse();
        }
    }
}

pub fn current_synced_remote_song_info() -> Option<SyncedSongInfo> {
    let rt = runtime();
    if !rt.audio_receiver.status().active && !rt.audio_hub.uplink_active.load(Ordering::Acquire) {
        return None;
    }
    let g = rt.synced_remote_media.lock().ok()?;
    let st = g.as_ref()?;
    if st.updated_at.elapsed() > Duration::from_secs(18) || st.info.title.trim().is_empty() {
        return None;
    }
    Some(st.info.clone())
}

pub fn current_synced_remote_now_playing() -> Option<crate::smtc::NowPlaying> {
    let rt = runtime();
    if !rt.audio_receiver.status().active && !rt.audio_hub.uplink_active.load(Ordering::Acquire) {
        return None;
    }
    let g = rt.synced_remote_media.lock().ok()?;
    let st = g.as_ref()?;
    if st.updated_at.elapsed() > Duration::from_secs(18) || st.info.title.trim().is_empty() {
        return None;
    }
    let info = &st.info;
    let src_name = if info.source_device.trim().is_empty() {
        "远端同步".to_owned()
    } else {
        info.source_device.clone()
    };
    let artist = if info.artist.trim().is_empty() {
        format!("来自 {src_name}")
    } else {
        info.artist.clone()
    };
    let pos = if info.playing {
        let p = info.position_secs + st.updated_at.elapsed().as_secs_f64();
        if info.duration_secs > 0.0 { p.min(info.duration_secs) } else { p }
    } else {
        info.position_secs
    };
    Some(crate::smtc::NowPlaying {
        title: info.title.clone(),
        artist,
        album: info.album.clone(),
        source: format!("{}{}", crate::smtc::SYNCED_REMOTE_SOURCE_PREFIX, src_name),
        song_id: None,
        playing: info.playing,
        position: pos,
        sampled_at: Some(Instant::now()),
        event_time_ms: Some(info.updated_unix_ms),
        duration: info.duration_secs,
        artwork: st.cover_img.clone(),
        playback_type: crate::smtc::MediaKind::Music,
        volume: None,
    })
}

/// 将灵屿音乐岛上的「上一曲 / 播放暂停 / 下一曲」反向路由回真正正在放歌的源设备。
pub fn dispatch_remote_media_cmd(cmd: crate::smtc::Transport) -> bool {
    let action = match cmd {
        crate::smtc::Transport::Toggle => "toggle",
        crate::smtc::Transport::Next => "next",
        crate::smtc::Transport::Prev => "prev",
        _ => return false,
    };
    let rt = runtime();
    if rt.audio_hub.uplink_active.load(Ordering::Acquire) {
        queue_phone_command("media_key", action);
        return true;
    }
    let recv = rt.audio_receiver.status();
    if recv.active && !recv.peer_id.is_empty() {
        let peer_id = recv.peer_id;
        let cfg = config();
        let Some(peer) = cfg.trusted_peers.into_iter().find(|p| p.id == peer_id) else {
            return false;
        };
        let Some(psk) = peer.psk() else {
            return false;
        };
        let addr = online_peers()
            .into_iter()
            .find(|p| p.id == peer_id)
            .map(|p| p.addr)
            .unwrap_or(peer.last_addr);
        if addr.trim().is_empty() {
            return false;
        }
        let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
        let act = action.to_owned();
        if !cfg!(test) {
            let _ = std::thread::Builder::new()
                .name("auralsle-audio-mcmd-tx".into())
                .spawn(move || {
                    let nonce_b64 = base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        protocol::random_bytes::<12>(),
                    );
                    let sig = protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
                    let agent = protocol::lan_http_agent(Duration::from_secs(2));
                    let _ = agent
                        .post(&format!("http://{addr}/api/peer/audio/media-cmd"))
                        .set("X-Aura-Peer", &local_id)
                        .set("X-Aura-Auth-Nonce", &nonce_b64)
                        .set("X-Aura-Auth-Sig", &sig)
                        .set("Content-Type", "application/json")
                        .send_string(&serde_json::json!({ "action": act }).to_string());
                });
        }
        return true;
    }
    false
}

pub fn audio_list_active_apps() -> Vec<audio_sync::AudioAppItem> {
    audio_sync::win_audio::list_active_audio_apps()
}

pub fn audio_active_output_profile_key() -> (String, String) {
    let cfg = config();
    let sel = cfg.audio_output_device_id.trim();
    let devs = audio_list_output_devices();
    if !sel.is_empty() {
        let name = devs
            .iter()
            .find(|d| d.id == sel)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "已指定设备".to_owned());
        return (sel.to_owned(), name);
    }
    if let Some(def) = devs.into_iter().find(|d| d.is_default) {
        return (def.id, def.name);
    }
    ("default".to_owned(), "默认输出".to_owned())
}

pub fn audio_save_current_device_profile() {
    let (key, name) = audio_active_output_profile_key();
    update_config(|c| {
        let prof = AudioDeviceProfile {
            device_id: key.clone(),
            device_name: name,
            offset_ms: c.audio_local_offset_ms,
            gain_pct: c.audio_recv_gain_pct.min(150),
            muted: c.audio_recv_muted,
            channel_role: c.audio_channel_role,
            eq_preset: c.audio_eq_preset,
        };
        c.audio_device_profiles.insert(key, prof);
    });
}

pub fn audio_apply_device_profile_for(device_id: &str) -> Option<AudioDeviceProfile> {
    let key = if device_id.trim().is_empty() {
        audio_default_output_device_id().unwrap_or_else(|| "default".to_owned())
    } else {
        device_id.trim().to_owned()
    };
    let prof = config().audio_device_profiles.get(&key)?.clone();
    let rt = runtime();
    rt.audio_receiver.set_local_offset_ms(prof.offset_ms);
    rt.audio_hub.set_local_offset_ms(prof.offset_ms);
    rt.audio_receiver.set_volume(prof.gain_pct, prof.muted);
    rt.audio_hub.set_uplink_volume(prof.gain_pct, prof.muted);
    rt.audio_receiver.set_sound_fx(prof.channel_role, prof.eq_preset);
    rt.audio_hub.set_sound_fx(prof.channel_role, prof.eq_preset);
    update_config(|c| {
        c.audio_local_offset_ms = prof.offset_ms;
        c.audio_recv_gain_pct = prof.gain_pct.min(150);
        c.audio_recv_muted = prof.muted;
        c.audio_channel_role = prof.channel_role.min(audio_sync::ROLE_MAX);
        c.audio_eq_preset = prof.eq_preset.min(audio_sync::EQ_NIGHT);
    });
    rt.notify_repaint();
    Some(prof)
}

pub fn audio_set_fec_enabled(enabled: bool) {
    update_config(|c| c.audio_fec_enabled = enabled);
    runtime().audio_hub.set_fec_enabled(enabled);
}

pub fn audio_set_sound_fx(role: u8, eq_preset: u8) {
    let r = role.min(audio_sync::ROLE_MAX);
    let eq = eq_preset.min(audio_sync::EQ_NIGHT);
    let rt = runtime();
    rt.audio_hub.set_sound_fx(r, eq);
    rt.audio_receiver.set_sound_fx(r, eq);
    update_config(|c| {
        c.audio_channel_role = r;
        c.audio_eq_preset = eq;
    });
    audio_save_current_device_profile();
}

pub fn audio_peer_role(peer_id: &str) -> u8 {
    let key = peer_id.trim();
    config()
        .audio_peer_roles
        .get(key)
        .copied()
        .unwrap_or_else(|| runtime().audio_hub.peer_role(key))
        .min(audio_sync::ROLE_MAX)
}

fn send_peer_audio_role_async(peer_id: &str, role: u8) {
    if peer_id.starts_with("mob:") || peer_id.starts_with("udp-") || cfg!(test) {
        return;
    }
    let rt = runtime();
    let cfg = config();
    let Some(peer) = cfg.trusted_peers.iter().find(|p| p.id == peer_id).cloned() else {
        return;
    };
    let Some(psk) = peer.psk() else {
        return;
    };
    let addr = online_peers()
        .into_iter()
        .find(|p| p.id == peer_id)
        .map(|p| p.addr)
        .unwrap_or(peer.last_addr);
    if addr.trim().is_empty() {
        return;
    }
    let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
    let _ = std::thread::Builder::new()
        .name("auralsle-audio-role-tx".into())
        .spawn(move || {
            use base64::Engine;
            let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(protocol::random_bytes::<12>());
            let sig = protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
            let agent = protocol::lan_http_agent(Duration::from_secs(2));
            let _ = agent
                .post(&format!("http://{addr}/api/peer/audio/route"))
                .set("X-Aura-Peer", &local_id)
                .set("X-Aura-Auth-Nonce", &nonce_b64)
                .set("X-Aura-Auth-Sig", &sig)
                .set("Content-Type", "application/json")
                .send_string(
                    &serde_json::json!({
                        "action": "set_sound_fx",
                        "role": role,
                    })
                    .to_string(),
                );
        });
}

pub fn audio_set_peer_role(peer_id: &str, role: u8) -> bool {
    let key = peer_id.trim();
    if key.is_empty() {
        return false;
    }
    let r = role.min(audio_sync::ROLE_MAX);
    update_config(|c| {
        c.audio_peer_roles.insert(key.to_owned(), r);
    });
    let rt = runtime();
    // 与 audio_set_device_volume 一致，将 mob:<key> / PC ID 解析为 IP 与设备名再下发 PTYPE_CTRL
    let mut keys_to_try = vec![key.to_owned()];
    if let Some(mk) = key.strip_prefix("mob:") {
        for m in connected_mobile_list() {
            if m.key == mk {
                if !m.ip.is_empty() {
                    keys_to_try.push(m.ip);
                }
                if !m.device_name.is_empty() {
                    keys_to_try.push(m.device_name);
                }
            }
        }
    } else {
        if let Some(op) = online_peers().into_iter().find(|p| p.id == key) {
            if let Some(ip) = op.addr.split(':').next() {
                if !ip.is_empty() {
                    keys_to_try.push(ip.to_owned());
                }
            }
            if !op.name.is_empty() {
                keys_to_try.push(op.name);
            }
        }
        if let Some(tp) = config().trusted_peers.into_iter().find(|p| p.id == key) {
            if let Some(ip) = tp.last_addr.split(':').next() {
                if !ip.is_empty() && !keys_to_try.iter().any(|x| x.eq_ignore_ascii_case(ip)) {
                    keys_to_try.push(ip.to_owned());
                }
            }
            if !tp.name.is_empty() && !keys_to_try.iter().any(|x| x == &tp.name) {
                keys_to_try.push(tp.name);
            }
        }
    }
    let mut matched = false;
    for k in &keys_to_try {
        if rt.audio_hub.set_peer_role(k, r) {
            matched = true;
        }
    }
    send_peer_audio_role_async(key, r);
    rt.audio_peer_role_rev.fetch_add(1, Ordering::AcqRel);
    rt.bump_sse();
    matched
}

pub fn audio_list_app_volumes() -> Vec<audio_sync::AppVolumeSession> {
    audio_sync::win_audio::list_app_volumes()
}

pub fn audio_set_app_volume(pid: u32, volume_pct: Option<u8>, muted: Option<bool>) -> bool {
    audio_sync::win_audio::set_app_volume(pid, volume_pct, muted)
}

/// 实时获取音乐律动电平 `(peak, bass)`，优先使用 AudioShare 实时 10ms 帧能量，其次回退到系统播放端电平表。
pub fn live_music_beat_energy(music_playing: bool) -> (f32, f32) {
    let hub = &runtime().audio_hub;
    let hp = hub.host_peak();
    if hub.capturing.load(Ordering::Relaxed) || hp > 0.015 {
        return (hp.clamp(0.0, 1.0), hub.bass_energy().clamp(0.0, 1.0));
    }
    if music_playing {
        let p = audio_sync::win_audio::sample_default_render_peak();
        return (p, (p * 1.15).clamp(0.0, 1.0));
    }
    (0.0, 0.0)
}

pub fn audio_set_capture_target_app(pid: u32, name: &str) {
    let clean = name.trim().to_owned();
    update_config(|c| {
        c.audio_capture_pid = pid;
        c.audio_capture_app_name = clean;
        c.audio_capture_source = 2;
    });
    let rt = runtime();
    rt.audio_hub.set_capture_target_pid(pid);
    rt.audio_hub.capture_source.store(2, Ordering::Release);
    rt.notify_repaint();
}

pub fn audio_start_auto_align() {
    runtime().audio_hub.start_auto_acoustic_align();
}

pub fn audio_trigger_chirp_probe() -> Result<&'static str, String> {
    runtime().audio_hub.trigger_chirp_probe_only()
}

pub fn audio_list_output_devices() -> Vec<audio_sync::AudioOutputDevice> {
    audio_sync::win_audio::list_output_devices()
}

pub fn audio_default_output_device_id() -> Option<String> {
    audio_sync::win_audio::default_render_device_id()
}

pub fn audio_set_output_device(device_id: &str) {
    let id = device_id.trim().to_owned();
    let rt = runtime();
    rt.audio_hub.set_output_device_id(&id);
    rt.audio_receiver.set_output_device_id(&id);
    update_config(|c| c.audio_output_device_id = id.clone());
    let _ = audio_apply_device_profile_for(&id);
}

pub fn audio_set_multiout(enabled: bool, devices: Vec<audio_sync::MultiOutDeviceCfg>) {
    let rt = runtime();
    rt.audio_hub.configure_multiout(enabled, &devices);
    update_config(|c| {
        c.audio_multiout_enabled = enabled;
        c.audio_multiout_devices = devices;
    });
}

pub fn audio_set_local_offset_ms(ms: i16) {
    let clamped = ms.clamp(-200, 500);
    let rt = runtime();
    rt.audio_receiver.set_local_offset_ms(clamped);
    rt.audio_hub.set_local_offset_ms(clamped);
    update_config(|c| c.audio_local_offset_ms = clamped);
    audio_save_current_device_profile();
    rt.notify_repaint();
}

pub fn audio_toggle_calibration_pulse() {
    let rt = runtime();
    if rt.audio_hub.is_calibration_pulse_active() {
        rt.audio_hub.stop_calibration_pulse();
    } else {
        rt.audio_hub.start_calibration_pulse(8);
    }
}

pub fn audio_is_calibration_pulse_active() -> bool {
    runtime().audio_hub.is_calibration_pulse_active()
}

pub fn audio_set_recv_volume(gain_pct: u16, muted: bool) {
    let g = gain_pct.min(150);
    let rt = runtime();
    rt.audio_receiver.set_volume(g, muted);
    rt.audio_hub.set_uplink_volume(g, muted);
    update_config(|c| {
        c.audio_recv_gain_pct = g;
        c.audio_recv_muted = muted;
    });
    audio_save_current_device_profile();
    rt.notify_repaint();
}

pub fn audio_device_volume(target_id: &str) -> (u16, bool) {
    if target_id == "host" || target_id == "local" {
        let cfg = config();
        return (cfg.audio_recv_gain_pct.min(150), cfg.audio_recv_muted);
    }
    let cfg = config();
    let g = cfg.audio_peer_volumes.get(target_id).copied().unwrap_or(100).min(150);
    let m = cfg.audio_peer_mutes.get(target_id).copied().unwrap_or(false);
    (g, m)
}

fn send_peer_audio_volume_async(peer_id: &str, gain_pct: u16, muted: bool) {
    if peer_id.starts_with("mob:") || peer_id.starts_with("udp-") || cfg!(test) {
        return;
    }
    let rt = runtime();
    let cfg = config();
    let Some(peer) = cfg.trusted_peers.iter().find(|p| p.id == peer_id).cloned() else {
        return;
    };
    let Some(psk) = peer.psk() else {
        return;
    };
    let addr = online_peers()
        .into_iter()
        .find(|p| p.id == peer_id)
        .map(|p| p.addr)
        .unwrap_or(peer.last_addr);
    if addr.trim().is_empty() {
        return;
    }
    let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
    let _ = std::thread::Builder::new()
        .name("auralsle-audio-vol-tx".into())
        .spawn(move || {
            use base64::Engine;
            let nonce_b64 = base64::engine::general_purpose::STANDARD.encode(protocol::random_bytes::<12>());
            let sig = protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
            let agent = protocol::lan_http_agent(Duration::from_secs(2));
            let _ = agent
                .post(&format!("http://{addr}/api/peer/audio/route"))
                .set("X-Aura-Peer", &local_id)
                .set("X-Aura-Auth-Nonce", &nonce_b64)
                .set("X-Aura-Auth-Sig", &sig)
                .set("Content-Type", "application/json")
                .send_string(
                    &serde_json::json!({
                        "action": "set_volume",
                        "gain_pct": gain_pct,
                        "muted": muted,
                    })
                    .to_string(),
                );
        });
}

pub fn audio_set_device_volume(target_id: &str, gain_pct: u16, muted: bool) {
    let tid = target_id.trim();
    if tid.is_empty() {
        return;
    }
    let g = gain_pct.min(150);
    if tid == "host" || tid == "local" {
        audio_set_recv_volume(g, muted);
        return;
    }
    let tid_owned = tid.to_owned();
    update_config(|c| {
        c.audio_peer_volumes.insert(tid_owned.clone(), g);
        c.audio_peer_mutes.insert(tid_owned, muted);
    });
    let rt = runtime();
    // 解析手机/PC IP 或名字并立刻通过 UDP PTYPE_CTRL 下发
    let mut keys_to_try = vec![tid.to_owned()];
    if let Some(mk) = tid.strip_prefix("mob:") {
        for m in connected_mobile_list() {
            if m.key == mk {
                if !m.ip.is_empty() { keys_to_try.push(m.ip); }
                if !m.device_name.is_empty() { keys_to_try.push(m.device_name); }
            }
        }
    } else if let Some(tp) = config().trusted_peers.into_iter().find(|p| p.id == tid) {
        if let Some(ip) = tp.last_addr.split(':').next() {
            if !ip.is_empty() { keys_to_try.push(ip.to_owned()); }
        }
        if !tp.name.is_empty() { keys_to_try.push(tp.name); }
    }
    for k in keys_to_try {
        if rt.audio_hub.set_session_volume(&k, g, muted) {
            break;
        }
    }
    send_peer_audio_volume_async(tid, g, muted);
    rt.notify_repaint();
}

pub fn audio_peer_recv_status() -> audio_sync::PeerAudioRecvStatus {
    runtime().audio_receiver.status()
}

pub fn audio_join_peer(peer_id: &str) -> Result<(), String> {
    let rt = runtime();
    let cfg = config();
    let Some(peer) = cfg.trusted_peers.iter().find(|p| p.id == peer_id).cloned() else {
        return Err("未找到已配对电脑".to_owned());
    };
    let Some(psk) = peer.psk() else {
        return Err("该电脑配对密钥无效，请重新配对".to_owned());
    };
    let online_addr = online_peers()
        .into_iter()
        .find(|p| p.id == peer_id)
        .map(|p| p.addr)
        .unwrap_or_else(|| peer.last_addr.clone());
    if online_addr.trim().is_empty() {
        return Err("目标电脑地址为空".to_owned());
    }
    let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
    let repaint = rt.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone();
    rt.audio_receiver.set_local_offset_ms(cfg.audio_local_offset_ms);
    rt.audio_receiver.join_peer(
        local_id,
        peer.id,
        peer.name,
        online_addr,
        psk,
        cfg.audio_default_codec,
        repaint,
    );
    Ok(())
}

pub fn audio_leave_peer() {
    let rt = runtime();
    rt.audio_receiver.leave();
    rt.notify_repaint();
}

/// 向所有在线信任/已连接手机推送指令。
pub fn push_command_to_all_mobiles(kind: &str, payload: &str) {
    let rt = runtime();
    rt.enqueue_command(kind, payload, None);
}

/// 更新已配对电脑的实时 IP（避免历史 `last_addr` 过期导致 PC↔PC 音频路由超时）。
pub fn refresh_trusted_peer_ip(peer_id: &str, remote_ip: &str) {
    let ip = remote_ip.trim();
    if ip.is_empty() || ip.starts_with("127.") || ip == "::1" || cfg!(test) {
        return;
    }
    if ip.parse::<std::net::IpAddr>().is_err() {
        return;
    }
    let needs_update = {
        let cfg = config();
        cfg.trusted_peers.iter().find(|p| p.id == peer_id).is_some_and(|p| {
            let old_host = p.last_addr.rsplit_once(':').map_or(p.last_addr.as_str(), |(h, _)| h);
            let old_clean = old_host.trim_start_matches('[').trim_end_matches(']');
            !old_clean.eq_ignore_ascii_case(ip)
        })
    };
    if !needs_update {
        return;
    }
    let mut new_addr = String::new();
    update_config(|c| {
        if let Some(p) = c.trusted_peers.iter_mut().find(|p| p.id == peer_id) {
            let old_port = p
                .last_addr
                .rsplit_once(':')
                .and_then(|(_, port_s)| port_s.parse::<u16>().ok())
                .unwrap_or(45822);
            new_addr = if ip.contains(':') {
                format!("[{ip}]:{old_port}")
            } else {
                format!("{ip}:{old_port}")
            };
            p.last_addr = new_addr.clone();
        }
    });
    if !new_addr.is_empty() {
        if let Ok(mut map) = runtime().online_peers.lock() {
            if let Some(op) = map.get_mut(peer_id) {
                op.addr = new_addr.clone();
            }
        }
        audio_sync::diag_log(format!("PEER_IP_REFRESH peer={peer_id} addr={new_addr}"));
    }
}

/// 广播仲裁：最后开启广播的设备胜出，其余设备自动退出广播防打架。
pub fn audio_claim_broadcaster(
    device_id: &str,
    display_name: &str,
    notify_remote_yield: bool,
    skip_peer_id: Option<&str>,
) -> u64 {
    let rt = runtime();
    let mut changed = true;
    let epoch = rt.audio_broadcaster_epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    if let Ok(mut g) = rt.active_audio_broadcaster.lock() {
        if g.as_ref().is_some_and(|(cur_id, _, _)| cur_id == device_id) {
            changed = false;
        }
        *g = Some((device_id.to_owned(), display_name.to_owned(), epoch));
    }
    if notify_remote_yield && changed && !cfg!(test) {
        let bid = device_id.to_owned();
        let from_name = display_name.to_owned();
        for peer in online_peers() {
            if skip_peer_id.is_some_and(|sk| sk == peer.id) {
                continue;
            }
            send_peer_audio_yield_async(&peer.id, &bid, &from_name);
        }
    }
    rt.bump_sse();
    epoch
}

pub fn audio_clear_broadcaster() {
    let rt = runtime();
    if let Ok(mut g) = rt.active_audio_broadcaster.lock() {
        *g = None;
    }
    rt.bump_sse();
}

pub fn audio_active_broadcaster() -> Option<(String, String, u64)> {
    runtime().active_audio_broadcaster.lock().ok().and_then(|g| g.clone())
}

/// 远端手机/设备主动开启上行广播时执行「最后一个有效」仲裁：
/// 关闭本机广播与对外听众、停止收听其他主机、并通知其他配对电脑让出广播权。
pub fn audio_on_remote_uplink_claim(from_name: &str) {
    let rt = runtime();
    let name = if from_name.trim().is_empty() { "手机" } else { from_name.trim() };
    update_config(|c| {
        c.audio_broadcast_mode = 0;
        c.audio_send_targets.clear();
        c.audio_listen_sources.clear();
    });
    rt.audio_hub.send_muted.store(false, Ordering::Release);
    rt.audio_receiver.leave();
    rt.audio_hub.kick_all_listeners();
    let _ = audio_claim_broadcaster(&format!("remote:{name}"), name, true, None);
    sync_audio_hub_from_config();
    rt.notify_repaint();
}

/// 收到其他配对电脑的 `yield_broadcast` 通知时，让出本机对外广播权。
/// 若本机正在接收同一位远端广播者（例如手机同时扇出到多台 PC）的上行音频，则保留该上行会话避免误杀。
pub fn audio_yield_local_broadcast(broadcaster_id: &str, from_name: &str) {
    let rt = runtime();
    update_config(|c| {
        c.audio_broadcast_mode = 0;
        c.audio_send_targets.clear();
    });
    rt.audio_hub.kick_all_listeners();
    let cur_uplink = rt.audio_hub.uplink_from_name();
    let same_remote_uplink = rt.audio_hub.uplink_active.load(Ordering::Acquire)
        && broadcaster_id.starts_with("remote:")
        && !from_name.trim().is_empty()
        && cur_uplink.eq_ignore_ascii_case(from_name.trim());
    if !same_remote_uplink {
        rt.audio_hub.stop_uplink();
        audio_clear_broadcaster();
    }
    audio_sync::diag_log(format!(
        "YIELD_BROADCAST id={broadcaster_id} from={from_name} keep_uplink={same_remote_uplink}"
    ));
    sync_audio_hub_from_config();
    rt.notify_repaint();
}

fn send_peer_audio_yield_async(peer_id: &str, broadcaster_id: &str, from_name: &str) {
    if peer_id.starts_with("mob:") || cfg!(test) {
        return;
    }
    let rt = runtime();
    let cfg = config();
    let Some(peer) = cfg.trusted_peers.iter().find(|p| p.id == peer_id).cloned() else {
        return;
    };
    let Some(psk) = peer.psk() else {
        return;
    };
    let addr = online_peers()
        .into_iter()
        .find(|p| p.id == peer_id)
        .map(|p| p.addr)
        .unwrap_or(peer.last_addr);
    if addr.trim().is_empty() {
        return;
    }
    let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
    let pid = peer_id.to_owned();
    let bid = broadcaster_id.to_owned();
    let from = from_name.to_owned();
    let _ = std::thread::Builder::new()
        .name("auralsle-audio-yield-tx".into())
        .spawn(move || {
            let nonce_b64 = base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                protocol::random_bytes::<12>(),
            );
            let sig = protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
            let agent = protocol::lan_http_agent(Duration::from_secs(2));
            let res = agent
                .post(&format!("http://{addr}/api/peer/audio/route"))
                .set("X-Aura-Peer", &local_id)
                .set("X-Aura-Auth-Nonce", &nonce_b64)
                .set("X-Aura-Auth-Sig", &sig)
                .set("Content-Type", "application/json")
                .send_string(
                    &serde_json::json!({
                        "action": "yield_broadcast",
                        "active": true,
                        "broadcaster_id": bid,
                        "from": from,
                    })
                    .to_string(),
                );
            match res {
                Ok(r) => audio_sync::diag_log(format!(
                    "PEER_ROUTE_TX peer={pid} addr={addr} action=yield_broadcast ok={}",
                    r.status()
                )),
                Err(e) => audio_sync::diag_log(format!(
                    "PEER_ROUTE_TX peer={pid} addr={addr} action=yield_broadcast err={e}"
                )),
            }
        });
}

/// 切换「广播本机声音 (1) / 只听主机 (2) / 点对点 (0)」，严格保证 1 与 2 互斥且最后广播者胜出。
pub fn audio_set_broadcast_mode(mode: u8) {
    let next = mode.min(2);
    let was_broadcast = config().audio_broadcast_mode == 1;
    let mut cleared_mute = false;
    update_config(|c| {
        c.audio_broadcast_mode = next;
        if next == 1 {
            c.audio_share_enabled = true;
            c.audio_listen_sources.clear();
            if c.audio_send_muted {
                c.audio_send_muted = false;
                cleared_mute = true;
            }
        } else if next == 2 {
            c.audio_send_targets.clear();
        }
    });
    if cleared_mute {
        runtime().audio_hub.send_muted.store(false, Ordering::Release);
    }
    if next == 1 {
        let rt = runtime();
        let (local_id, local_name) = {
            let c = config();
            (c.device_id, c.device_name)
        };
        audio_leave_peer();
        audio_stop_uplink();
        push_command_to_all_mobiles("audio_stop_broadcast", &local_name);
        let _ = audio_claim_broadcaster(&local_id, &local_name, false, None);
        // 广播模式下主动邀请所有在线信任电脑与已连接手机加入收听，避免只对单端生效
        for p in online_peers() {
            if config().trusted_peers.iter().any(|tp| tp.id == p.id) {
                send_peer_audio_route_async(&p.id, "offer_audio", true);
            }
        }
        for m in connected_mobile_list() {
            rt.enqueue_command("audio_start_listen", &local_name, Some(m.key));
        }
    } else if next == 2 {
        if was_broadcast {
            for p in online_peers() {
                if config().trusted_peers.iter().any(|tp| tp.id == p.id) {
                    send_peer_audio_route_async(&p.id, "offer_audio", false);
                }
            }
        }
        audio_kick_all();
        audio_clear_broadcaster();
        push_command_to_all_mobiles("audio_stop_listen", "");
    } else {
        if was_broadcast {
            for p in online_peers() {
                if config().trusted_peers.iter().any(|tp| tp.id == p.id) {
                    send_peer_audio_route_async(&p.id, "offer_audio", false);
                }
            }
        }
        if config().audio_send_targets.is_empty() {
            runtime().audio_hub.kick_all_listeners();
        }
        audio_clear_broadcaster();
        push_command_to_all_mobiles("audio_stop_listen", "");
    }
    sync_audio_hub_from_config();
    runtime().notify_repaint();
}

pub fn audio_set_capture_source(src: u8) {
    let s = src.min(2);
    update_config(|c| c.audio_capture_source = s);
    runtime().audio_hub.capture_source.store(s, Ordering::Release);
    runtime().notify_repaint();
}

pub fn audio_set_send_muted(muted: bool) {
    update_config(|c| c.audio_send_muted = muted);
    runtime().audio_hub.send_muted.store(muted, Ordering::Release);
    runtime().notify_repaint();
}

fn send_peer_audio_route_async(peer_id: &str, action: &'static str, active: bool) {
    if peer_id.starts_with("mob:") || cfg!(test) {
        return;
    }
    let rt = runtime();
    let cfg = config();
    let Some(peer) = cfg.trusted_peers.iter().find(|p| p.id == peer_id).cloned() else {
        return;
    };
    let Some(psk) = peer.psk() else {
        return;
    };
    let addr = online_peers()
        .into_iter()
        .find(|p| p.id == peer_id)
        .map(|p| p.addr)
        .unwrap_or(peer.last_addr);
    if addr.trim().is_empty() {
        return;
    }
    let local_id = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
    let pid = peer_id.to_owned();
    let _ = std::thread::Builder::new()
        .name("auralsle-audio-route-tx".into())
        .spawn(move || {
            let nonce_b64 = base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                protocol::random_bytes::<12>(),
            );
            let sig = protocol::compute_peer_audio_sig(&psk, &local_id, &nonce_b64);
            let agent = protocol::lan_http_agent(Duration::from_secs(2));
            let res = agent
                .post(&format!("http://{addr}/api/peer/audio/route"))
                .set("X-Aura-Peer", &local_id)
                .set("X-Aura-Auth-Nonce", &nonce_b64)
                .set("X-Aura-Auth-Sig", &sig)
                .set("Content-Type", "application/json")
                .send_string(
                    &serde_json::json!({
                        "action": action,
                        "active": active,
                    })
                    .to_string(),
                );
            match res {
                Ok(r) => audio_sync::diag_log(format!(
                    "PEER_ROUTE_TX peer={pid} addr={addr} action={action} active={active} ok={}",
                    r.status()
                )),
                Err(e) => audio_sync::diag_log(format!(
                    "PEER_ROUTE_TX peer={pid} addr={addr} action={action} active={active} err={e}"
                )),
            }
        });
}

/// 判断本机当前是否正在向指定设备 (`mob:<key>` 或 PC `peer_id`) 投送音频（兼容广播模式与设备端主动连入）。
pub fn audio_is_sending_to(peer_id: &str) -> bool {
    let pid = peer_id.trim();
    if pid.is_empty() {
        return false;
    }
    let cfg = config();
    if cfg.audio_broadcast_mode == 1 || cfg.audio_send_targets.iter().any(|x| x == pid) {
        return true;
    }
    let listeners = audio_status().listeners;
    if listeners.is_empty() {
        return false;
    }
    if let Some(mk) = pid.strip_prefix("mob:") {
        let mobs = connected_mobile_list();
        if let Some(m) = mobs.iter().find(|x| x.key == mk) {
            return listeners.iter().any(|l| {
                l.role == "listener"
                    && ((!m.ip.is_empty() && l.ip.eq_ignore_ascii_case(&m.ip))
                        || (!m.device_name.is_empty() && l.name.eq_ignore_ascii_case(&m.device_name)))
            });
        }
        return false;
    }
    let mut ips: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    if let Some(op) = online_peers().into_iter().find(|p| p.id == pid) {
        if let Some(ip) = op.addr.split(':').next().filter(|s| !s.is_empty()) {
            ips.push(ip.to_owned());
        }
        if !op.name.is_empty() {
            names.push(op.name);
        }
    }
    if let Some(tp) = cfg.trusted_peers.iter().find(|p| p.id == pid) {
        if let Some(ip) = tp.last_addr.split(':').next().filter(|s| !s.is_empty()) {
            ips.push(ip.to_owned());
        }
        if !tp.name.is_empty() {
            names.push(tp.name.clone());
        }
    }
    listeners.iter().any(|l| {
        l.role == "listener"
            && (l.id.eq_ignore_ascii_case(pid)
                || ips.iter().any(|ip| l.ip.eq_ignore_ascii_case(ip))
                || names.iter().any(|nm| l.name.eq_ignore_ascii_case(nm)))
    })
}

/// 切换本机是否「📤 发给这台设备」（可同时勾选多台并发扇出，与同一设备的「收听」互斥以杜绝回声环路）。
pub fn audio_toggle_send_target(peer_id: &str) {
    let pid = peer_id.trim().to_owned();
    if pid.is_empty() {
        return;
    }
    let rt = runtime();
    let was_sending = audio_is_sending_to(&pid);
    let mut dropped_listen = false;
    let added = !was_sending;
    let (local_id, local_name) = {
        let c = config();
        (c.device_id, c.device_name)
    };
    update_config(|c| {
        if was_sending {
            c.audio_send_targets.retain(|x| x != &pid);
            if c.audio_broadcast_mode == 1 {
                c.audio_broadcast_mode = 0;
            }
        } else {
            if !c.audio_send_targets.iter().any(|x| x == &pid) {
                c.audio_send_targets.push(pid.clone());
            }
            if let Some(lp) = c.audio_listen_sources.iter().position(|x| x == &pid) {
                c.audio_listen_sources.remove(lp);
                dropped_listen = true;
            }
            c.audio_share_enabled = true;
            if c.audio_broadcast_mode == 2 {
                c.audio_broadcast_mode = 0;
            }
        }
    });
    if added {
        if dropped_listen && audio_peer_recv_status().peer_id == pid {
            audio_leave_peer();
        }
        if audio_status().uplink_active {
            audio_stop_uplink();
        }
        push_command_to_all_mobiles("audio_stop_broadcast", &local_name);
        let skip_peer = (!pid.starts_with("mob:")).then_some(pid.as_str());
        let _ = audio_claim_broadcaster(&local_id, &local_name, true, skip_peer);
        if let Some(mk) = pid.strip_prefix("mob:") {
            rt.enqueue_command("audio_start_listen", &local_name, Some(mk.to_owned()));
        }
    } else {
        if let Some(mk) = pid.strip_prefix("mob:") {
            let mut matched_mob = false;
            for m in connected_mobile_list() {
                if m.key == mk {
                    matched_mob = true;
                    if !m.ip.is_empty() {
                        rt.audio_hub.kick_listeners_for_ip(&m.ip);
                    }
                    if !m.device_name.is_empty() {
                        rt.audio_hub.kick_listeners_matching(&m.device_name);
                    }
                }
            }
            if !matched_mob {
                rt.audio_hub.kick_listeners_matching(mk);
            }
            rt.enqueue_command("audio_stop_listen", &local_name, Some(mk.to_owned()));
        } else {
            let cfg = config();
            if let Some(op) = online_peers().into_iter().find(|p| p.id == pid) {
                if let Some(ip) = op.addr.split(':').next() {
                    rt.audio_hub.kick_listeners_for_ip(ip);
                }
                rt.audio_hub.kick_listeners_matching(&op.name);
            }
            if let Some(tp) = cfg.trusted_peers.iter().find(|p| p.id == pid) {
                if let Some(ip) = tp.last_addr.split(':').next() {
                    rt.audio_hub.kick_listeners_for_ip(ip);
                }
                rt.audio_hub.kick_listeners_matching(&tp.name);
            }
            rt.audio_hub.kick_listeners_matching(&pid);
        }
        let cfg_after = config();
        if cfg_after.audio_send_targets.is_empty()
            && cfg_after.audio_broadcast_mode == 0
            && rt.audio_hub.listener_count() == 0
        {
            audio_clear_broadcaster();
        }
    }
    send_peer_audio_route_async(&pid, "offer_audio", added);
    sync_audio_hub_from_config();
    rt.notify_repaint();
}

/// 切换本机是否「🎧 收听这台设备」（与同一设备的「发给它」互斥以杜绝回声环路）。
pub fn audio_toggle_listen_source(peer_id: &str) {
    let pid = peer_id.trim().to_owned();
    if pid.is_empty() {
        return;
    }
    if pid.starts_with("mob:") {
        // 手机上行由手机授权采音，PC 端点击「收听/停止」切换当前接收状态
        if audio_status().uplink_active {
            audio_stop_uplink();
        }
        runtime().notify_repaint();
        return;
    }
    let mut added = false;
    let mut dropped_send = false;
    update_config(|c| {
        if let Some(pos) = c.audio_listen_sources.iter().position(|x| x == &pid) {
            c.audio_listen_sources.remove(pos);
        } else {
            c.audio_listen_sources.push(pid.clone());
            if let Some(sp) = c.audio_send_targets.iter().position(|x| x == &pid) {
                c.audio_send_targets.remove(sp);
                dropped_send = true;
            }
            if c.audio_broadcast_mode == 1 {
                c.audio_broadcast_mode = 0;
            }
            added = true;
        }
    });
    if dropped_send {
        send_peer_audio_route_async(&pid, "offer_audio", false);
    }
    send_peer_audio_route_async(&pid, "request_audio", added);
    if added {
        let _ = audio_join_peer(&pid);
    } else if audio_peer_recv_status().peer_id == pid {
        audio_leave_peer();
    }
    sync_audio_hub_from_config();
    runtime().notify_repaint();
}

/// 生成符合 AudioMixing 对等角色模型的完整状态快照（供 PC UI 与手机端 `/api/mobile/audio/status` 共用）。
pub fn audio_symmetric_role_label() -> (&'static str, String) {
    let cfg = config();
    let st = audio_status();
    let rx = audio_peer_recv_status();
    let sending = cfg.audio_broadcast_mode == 1 || !cfg.audio_send_targets.is_empty() || st.capturing;
    let receiving = cfg.audio_broadcast_mode == 2 || !cfg.audio_listen_sources.is_empty() || rx.active || st.uplink_active;
    if cfg.audio_broadcast_mode == 1 {
        ("broadcast", "广播发出中".to_owned())
    } else if cfg.audio_broadcast_mode == 2 {
        ("listen_only", "只听主机".to_owned())
    } else if sending && receiving {
        ("duplex", "双向收发中".to_owned())
    } else if sending {
        let n = cfg.audio_send_targets.len().max(st.listeners.len());
        ("sending", if n > 0 { format!("正在发出 → {n} 台") } else { "等待接收端".to_owned() })
    } else if receiving {
        let from = if !rx.peer_name.is_empty() {
            rx.peer_name
        } else if !st.uplink_from.is_empty() {
            st.uplink_from
        } else {
            "远端设备".to_owned()
        };
        ("receiving", format!("正在接收 ← {from}"))
    } else {
        ("idle", "空闲未发声".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_peer(id: &str, addr: &str) -> TrustedPeer {
        TrustedPeer {
            id: id.to_owned(),
            name: id.to_owned(),
            os: "Windows".to_owned(),
            last_addr: addr.to_owned(),
            psk_b64: String::new(),
            paired_at: 0,
        }
    }

    fn mk_online(id: &str, addr: &str) -> OnlinePeer {
        OnlinePeer {
            id: id.to_owned(),
            name: id.to_owned(),
            os: "Windows".to_owned(),
            addr: addr.to_owned(),
            last_seen: Instant::now(),
            pair_ready: true,
            protocol: PeerProtocol::AuraIsle,
        }
    }

    #[test]
    fn resolve_send_targets_keeps_mobile_and_pc_strictly_separated() {
        let trusted = vec![mk_peer("pc-1", "10.0.0.1:45822"), mk_peer("pc-2", "10.0.0.2:45822")];
        let online = vec![mk_online("pc-1", "10.0.0.10:45822")];

        let (mob, pcs) = resolve_send_targets(None, &trusted, &online);
        assert!(mob);
        assert!(pcs.is_empty(), "发往手机绝不能同时推送到电脑");

        let (mob_pc, pcs_pc) = resolve_send_targets(Some("pc-1"), &trusted, &online);
        assert!(!mob_pc, "定向发往电脑不应塞进手机队列");
        assert_eq!(pcs_pc.len(), 1);
        assert_eq!(pcs_pc[0].last_addr, "10.0.0.10:45822");

        let (mob_all, pcs_all) = resolve_send_targets(Some(TARGET_ALL_PEERS), &trusted, &online);
        assert!(mob_all);
        assert_eq!(pcs_all.len(), 1);
        assert_eq!(pcs_all[0].id, "pc-1");
    }

    pub(super) static REMOTE_MEDIA_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn yield_broadcast_keeps_same_remote_mobile_uplink_but_stops_other_broadcaster() {
        let _media_guard = REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = runtime();
        let _ = rt.audio_hub.begin_uplink("PKJ110");
        assert!(rt.audio_hub.uplink_active.load(Ordering::Acquire));

        audio_yield_local_broadcast("remote:PKJ110", "PKJ110");
        assert!(
            rt.audio_hub.uplink_active.load(Ordering::Acquire),
            "同一台手机扇出至多台电脑时，yield_broadcast 不得误杀正在接收的上行音频"
        );

        audio_yield_local_broadcast("pc-other", "PC2");
        assert!(
            !rt.audio_hub.uplink_active.load(Ordering::Acquire),
            "切换到其他广播源时应停止旧上行音频"
        );
    }

    #[test]
    fn synced_remote_media_exposes_live_position_ms_and_lyric_hash() {
        let _media_guard = REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = runtime();
        let _ = rt.audio_hub.begin_uplink("PKJ110");
        clear_local_song_info();
        update_synced_remote_media(SyncedSongInfo {
            source_device: "PKJ110".to_owned(),
            source_peer_id: "mob-test".to_owned(),
            title: "伏线".to_owned(),
            artist: "呆呆破".to_owned(),
            album: "伏线".to_owned(),
            playing: true,
            position_secs: 42.0,
            duration_secs: 295.0,
            position_ms: 0,
            duration_ms: 0,
            lyric_line: String::new(),
            lyric_sub: String::new(),
            lyric_hash: String::new(),
            cover_hash: String::new(),
            cover_url: String::new(),
            cover_b64: None,
            updated_unix_ms: 1000,
        });
        update_synced_remote_lyrics("句1".to_owned(), "Sub1".to_owned(), "h-123".to_owned());
        let info = current_local_song_info(Some("skip"));
        assert!(info.position_ms >= 42_000, "expected live position_ms >= 42000, got {}", info.position_ms);
        assert_eq!(info.duration_ms, 295_000);
        assert_eq!(info.lyric_hash, "h-123");
        clear_synced_remote_media();
        rt.audio_hub.stop_uplink();
    }
}
