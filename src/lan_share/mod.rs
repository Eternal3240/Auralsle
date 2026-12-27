//! 灵屿局域网快传模块（PC ↔ PC 加密直传 + 手机零安装 PWA 扫码 + 快捷指令 API + 图文剪贴板双向共享）。

pub mod protocol;
pub mod qr;
pub mod server;
pub mod ui;

use protocol::{
    add_windows_firewall_rules_elevated, check_windows_firewall_allowed,
    compress_clipboard_image_if_needed, default_device_name, default_receive_dir,
    detect_lan_interface_labels, detect_lan_interfaces, format_bytes, is_usable_lan_ipv4,
    lan_http_agent, os_label, pack_folder_to_temp_zip, pair_with_peer, probe_peer,
    push_clipboard_to_peer, random_hex, random_pin_6, random_token_url_safe, sanitize_filename,
    scan_lan_subnet, send_file_to_peer_cancellable, sha256_hex, LocalIdentity, OnlinePeer,
    TrustedPeer, DEFAULT_HTTP_PORT, MAX_CLIP_IMAGE_BYTES, MAX_CLIP_TEXT_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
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
    pub pet_affinity: u32,
    #[serde(default)]
    pub pet_companion_days: u32,
    #[serde(default)]
    pub pet_today_interactions: u32,
    #[serde(default)]
    pub pet_sleeping: bool,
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
    pub pc_dnd: bool,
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
    pub kind: String, // "open_url" | "find_phone" | "media_key" | "wake_screen"
    pub payload: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteInputEvent {
    Move { dx: i32, dy: i32 },
    Click { button: String }, // "left" | "right" | "double"
    AbsClick { x_bp: u16, y_bp: u16, button: String }, // 0..=10000 basis points
    Scroll { dy: i32 },
    Key { code: String }, // "page_up" | "page_down" | "f5" | "esc" | "space" | "enter" | "backspace" | ...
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
    pub phone_commands: Mutex<VecDeque<PhoneCommand>>,
    pub mobile_sessions: Mutex<HashMap<String, (String, Instant)>>,
    pub primary_mac: Option<String>,
    pub media_cover_jpeg: Mutex<Option<(String, Vec<u8>)>>,
    pub diagnostics: Mutex<LanDiagnostics>,
    pub pair_signal: (Mutex<u64>, std::sync::Condvar),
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
            phone_commands: Mutex::new(VecDeque::new()),
            mobile_sessions: Mutex::new(HashMap::new()),
            primary_mac: if cfg!(test) {
                Some("AA:BB:CC:DD:EE:FF".to_owned())
            } else {
                protocol::detect_primary_mac()
            },
            media_cover_jpeg: Mutex::new(None),
            diagnostics: Mutex::new(LanDiagnostics::default()),
            pair_signal: (Mutex::new(0), std::sync::Condvar::new()),
        })
    }

    pub fn notify_repaint(&self) {
        let cb = self.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cb();
    }

    pub fn bump_sse(&self) {
        self.sse_rev.fetch_add(1, Ordering::AcqRel);
        self.notify_repaint();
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
        let preferred = self
            .cfg
            .lock()
            .map(|c| c.preferred_ip.trim().to_owned())
            .unwrap_or_default();
        if !preferred.is_empty() {
            if let Ok(v4) = preferred.parse::<std::net::Ipv4Addr>() {
                if is_usable_lan_ipv4(v4) {
                    return preferred;
                }
            }
        }
        self.detected_ips
            .lock()
            .ok()
            .and_then(|v| v.first().cloned())
            .unwrap_or_else(|| "127.0.0.1".to_owned())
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
            let count = scan_lan_subnet(local, ifaces, peers, rep);
            rt.scanning_lan.store(false, Ordering::Release);
            if count > 0 {
                rt.push_event(LanEvent::Toast(format!("扫描完成，新发现 {count} 台局域网设备")));
            }
            rt.notify_repaint();
        });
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
    runtime()
        .phone_telemetry
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|t| now.saturating_sub(t.updated_unix) <= 180)
}

pub fn queue_phone_command(kind: &str, payload: &str) {
    let rt = runtime();
    if let Ok(mut q) = rt.phone_commands.lock() {
        if q.len() >= 16 {
            q.pop_front();
        }
        q.push_back(PhoneCommand {
            id: random_hex(5),
            kind: kind.to_owned(),
            payload: payload.to_owned(),
        });
    }
    rt.bump_sse();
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
    *rt.repaint.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(repaint);
    let cur = rt.running.load(Ordering::Acquire);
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
                protocol::spawn_discovery(
                    stop,
                    Arc::clone(&rt.identity),
                    Arc::clone(&rt.online_peers),
                    Arc::new(|| config().trusted_peers),
                    Arc::clone(&rt.detected_ips),
                    Arc::clone(&rt.detected_iface_labels),
                    rt.repaint.lock().unwrap_or_else(|e| e.into_inner()).clone(),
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
    rt.running.store(false, Ordering::Release);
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
    if let Ok(mut g) = runtime().media_cover_jpeg.lock() {
        match jpeg {
            Some(bytes) if !bytes.is_empty() && !hash.is_empty() => *g = Some((hash, bytes)),
            _ => *g = None,
        }
    }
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
        c.trusted_mobiles.retain(|m| m.name != mob_clone.name);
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
}
