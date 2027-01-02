//! 局域网快传协议、加密原语（ring AES-256-GCM / PBKDF2 / HMAC-SHA256）、UDP 发现与出站流式客户端。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest::{digest, SHA256};
use ring::hmac;
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PROTO_VERSION: u8 = 1;
pub const DISCOVERY_PORT: u16 = 45821;
pub const LOCALSEND_PORT: u16 = 53317;
pub const DEFAULT_HTTP_PORT: u16 = 45822;
pub const AUDIO_UDP_PORT: u16 = 45823;
pub const MAX_CLIP_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_CLIP_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const FILE_CHUNK_SIZE: usize = 64 * 1024;
const PBKDF2_ITERS: u32 = 50_000;
const PEER_STALE_SECS: u64 = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BeaconPacket {
    pub v: u8,
    pub id: String,
    pub name: String,
    pub os: String,
    pub http_port: u16,
    pub pair_ready: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerInfo {
    pub v: u8,
    pub id: String,
    pub name: String,
    pub os: String,
    pub http_port: u16,
    pub pair_ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedPeer {
    pub id: String,
    pub name: String,
    pub os: String,
    pub last_addr: String,
    /// Base64 编码的 32 字节共享密钥（由双方首次配对码通过 PBKDF2-HMAC-SHA256 派生）。
    pub psk_b64: String,
    pub paired_at: i64,
}

impl TrustedPeer {
    pub fn psk(&self) -> Option<[u8; 32]> {
        let raw = B64.decode(self.psk_b64.trim()).ok()?;
        raw.try_into().ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerProtocol {
    AuraIsle,
    LocalSendHttp,
    LocalSendHttps,
}

#[derive(Clone, Debug)]
pub struct OnlinePeer {
    pub id: String,
    pub name: String,
    pub os: String,
    pub addr: String,
    pub last_seen: Instant,
    pub pair_ready: bool,
    pub protocol: PeerProtocol,
}

impl OnlinePeer {
    pub fn is_localsend(&self) -> bool {
        !matches!(self.protocol, PeerProtocol::AuraIsle)
    }

    pub fn localsend_scheme(&self) -> &'static str {
        match self.protocol {
            PeerProtocol::LocalSendHttps => "https",
            _ => "http",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LocalIdentity {
    pub id: String,
    pub name: String,
    pub os: String,
    pub http_port: u16,
}

#[derive(Serialize, Deserialize)]
pub struct PairRequestBody {
    pub id: String,
    pub name: String,
    pub os: String,
    pub http_port: u16,
    pub salt_b64: String,
    pub challenge_b64: String,
    pub proof_b64: String,
}

#[derive(Serialize, Deserialize)]
pub struct PairResponseBody {
    pub ok: bool,
    pub id: String,
    pub name: String,
    pub os: String,
    pub http_port: u16,
    pub verify_b64: String,
}

#[derive(Serialize, Deserialize)]
pub struct EncryptedClipMeta {
    pub kind: String,
    pub from_name: String,
    pub len: usize,
}

#[derive(Serialize, Deserialize)]
pub struct EncryptedFileMeta {
    pub name: String,
    pub size: u64,
    pub from_name: String,
}

pub fn os_label() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "linux") {
        "Linux"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Desktop"
    }
}

pub fn default_device_name() -> String {
    for var in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(v) = std::env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(32).collect();
            }
        }
    }
    format!("AuraIsle-{}", os_label())
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    let rng = SystemRandom::new();
    if rng.fill(&mut out).is_err() {
        let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1) as u64;
        for (i, b) in out.iter_mut().enumerate() {
            *b = (nanos.rotate_left((i * 7) as u32) ^ (i as u64 * 0x9E)) as u8;
        }
    }
    out
}

pub fn random_hex(bytes_len: usize) -> String {
    let mut buf = vec![0u8; bytes_len];
    let _ = SystemRandom::new().fill(&mut buf);
    hex_encode(&buf)
}

pub fn random_pin_6() -> String {
    let b = random_bytes::<4>();
    let n = u32::from_le_bytes(b) % 1_000_000;
    format!("{n:06}")
}

pub fn random_token_url_safe() -> String {
    let raw = random_bytes::<18>();
    let mut s = B64.encode(raw);
    s = s.replace('+', "-").replace('/', "_").replace('=', "");
    s
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex_encode(digest(&SHA256, data).as_ref())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn derive_pair_key(pin: &str, salt: &[u8], id_a: &str, id_b: &str) -> [u8; 32] {
    let (first, second) = if id_a <= id_b { (id_a, id_b) } else { (id_b, id_a) };
    let material = format!("{pin}|{first}|{second}");
    let mut key = [0u8; 32];
    pbkdf2::derive(
        PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERS).unwrap(),
        salt,
        material.as_bytes(),
        &mut key,
    );
    key
}

pub fn compute_pin_proof(pin: &str, salt: &[u8], challenge: &[u8], initiator_id: &str) -> [u8; 32] {
    let k = hmac::Key::new(hmac::HMAC_SHA256, pin.as_bytes());
    let mut ctx = hmac::Context::with_key(&k);
    ctx.update(b"auraisle-lan-pair-v1|");
    ctx.update(salt);
    ctx.update(b"|");
    ctx.update(challenge);
    ctx.update(b"|");
    ctx.update(initiator_id.as_bytes());
    let tag = ctx.sign();
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

pub fn compute_pair_verify(psk: &[u8; 32], challenge: &[u8], responder_id: &str) -> [u8; 32] {
    let k = hmac::Key::new(hmac::HMAC_SHA256, psk);
    let mut ctx = hmac::Context::with_key(&k);
    ctx.update(b"auraisle-lan-verify-v1|");
    ctx.update(challenge);
    ctx.update(b"|");
    ctx.update(responder_id.as_bytes());
    let tag = ctx.sign();
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

pub fn encrypt_aes_gcm(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| "AES 密钥无效".to_owned())?;
    let cipher = LessSafeKey::new(unbound);
    let mut buf = plaintext.to_vec();
    cipher
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(aad),
            &mut buf,
        )
        .map_err(|_| "AES-GCM 加密失败".to_owned())?;
    Ok(buf)
}

pub fn decrypt_aes_gcm(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, String> {
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| "AES 密钥无效".to_owned())?;
    let cipher = LessSafeKey::new(unbound);
    let mut buf = ciphertext.to_vec();
    let plain = cipher
        .open_in_place(
            Nonce::assume_unique_for_key(*nonce),
            Aad::from(aad),
            &mut buf,
        )
        .map_err(|_| "AES-GCM 解密校验失败".to_owned())?;
    Ok(plain.to_vec())
}

pub fn chunk_nonce(base: &[u8; 12], chunk_idx: u64) -> [u8; 12] {
    let mut out = *base;
    let idx_bytes = chunk_idx.to_be_bytes();
    for i in 0..8 {
        out[4 + i] ^= idx_bytes[i];
    }
    out
}

/// 读取一个分块加密流：`[u32 BE ct_len][ct_bytes]... [0u32]`，逐块解密写入 `writer`。
pub fn decrypt_chunk_stream(
    key: &[u8; 32],
    base_nonce: &[u8; 12],
    aad_prefix: &[u8],
    reader: &mut impl Read,
    writer: &mut impl Write,
    mut on_progress: impl FnMut(u64),
) -> Result<u64, String> {
    let mut idx = 0u64;
    let mut total = 0u64;
    let mut len_buf = [0u8; 4];
    loop {
        reader
            .read_exact(&mut len_buf)
            .map_err(|e| format!("读取加密分块长度失败：{e}"))?;
        let ct_len = u32::from_be_bytes(len_buf) as usize;
        if ct_len == 0 {
            break;
        }
        if ct_len > FILE_CHUNK_SIZE + 64 {
            return Err("加密分块超出限制".to_owned());
        }
        let mut ct = vec![0u8; ct_len];
        reader
            .read_exact(&mut ct)
            .map_err(|e| format!("读取加密分块内容失败：{e}"))?;
        let nonce = chunk_nonce(base_nonce, idx);
        let mut aad = aad_prefix.to_vec();
        aad.extend_from_slice(&idx.to_be_bytes());
        let plain = decrypt_aes_gcm(key, &nonce, &aad, &ct)?;
        writer
            .write_all(&plain)
            .map_err(|e| format!("写入目标文件失败：{e}"))?;
        total += plain.len() as u64;
        idx += 1;
        on_progress(total);
    }
    Ok(total)
}

/// 派生手机端与电脑端之间的 AES-256-GCM 会话加密密钥（HMAC-SHA256）。
pub fn derive_mobile_e2ee_key(token: &str) -> [u8; 32] {
    let k = hmac::Key::new(hmac::HMAC_SHA256, b"auraisle-mobile-e2ee-v1");
    let tag = hmac::sign(&k, token.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

/// 加密手机 API 载荷，返回 (base64 12-byte nonce, ciphertext+tag)。
pub fn encrypt_mobile_payload(
    token: &str,
    aad: &[u8],
    plain: &[u8],
) -> Result<(String, Vec<u8>), String> {
    let nonce = random_bytes::<12>();
    let key = derive_mobile_e2ee_key(token);
    let ct = encrypt_aes_gcm(&key, &nonce, aad, plain)?;
    Ok((B64.encode(nonce), ct))
}

/// 解密手机 API 载荷。
pub fn decrypt_mobile_payload(
    token: &str,
    nonce_b64: &str,
    aad: &[u8],
    ct: &[u8],
) -> Result<Vec<u8>, String> {
    let raw_nonce = B64
        .decode(nonce_b64.trim())
        .map_err(|_| "Nonce Base64 无效".to_owned())?;
    let nonce: [u8; 12] = raw_nonce
        .try_into()
        .map_err(|_| "Nonce 长度必须为 12 字节".to_owned())?;
    let key = derive_mobile_e2ee_key(token);
    decrypt_aes_gcm(&key, &nonce, aad, ct)
}

/// 计算配对电脑音频流认证签名：HMAC-SHA256(psk, `"auraisle-peer-audio-v1|{peer_id}|{nonce_b64}"`)。
pub fn compute_peer_audio_sig(psk: &[u8; 32], peer_id: &str, nonce_b64: &str) -> String {
    let k = hmac::Key::new(hmac::HMAC_SHA256, psk);
    let mut ctx = hmac::Context::with_key(&k);
    ctx.update(b"auraisle-peer-audio-v1|");
    ctx.update(peer_id.as_bytes());
    ctx.update(b"|");
    ctx.update(nonce_b64.as_bytes());
    B64.encode(ctx.sign().as_ref())
}

/// 常量时间校验配对电脑音频流认证签名。
pub fn verify_peer_audio_sig(psk: &[u8; 32], peer_id: &str, nonce_b64: &str, sig_b64: &str) -> bool {
    let expected = compute_peer_audio_sig(psk, peer_id, nonce_b64);
    constant_time_eq(expected.as_bytes(), sig_b64.trim().as_bytes())
}

/// 读取单个加密流分块：`[u32 BE ct_len][ct_bytes]`；遇到 EOF 或 `ct_len == 0` 返回 `Ok(None)`。
pub fn read_encrypted_chunk(
    key: &[u8; 32],
    base_nonce: &[u8; 12],
    idx: u64,
    aad_prefix: &[u8],
    reader: &mut impl Read,
    max_len: usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(format!("读取加密分块长度失败：{e}")),
    }
    let ct_len = u32::from_be_bytes(len_buf) as usize;
    if ct_len == 0 {
        return Ok(None);
    }
    if ct_len > max_len {
        return Err("加密分块超出限制".to_owned());
    }
    let mut ct = vec![0u8; ct_len];
    reader
        .read_exact(&mut ct)
        .map_err(|e| format!("读取加密分块内容失败：{e}"))?;
    let nonce = chunk_nonce(base_nonce, idx);
    let mut aad = aad_prefix.to_vec();
    aad.extend_from_slice(&idx.to_be_bytes());
    decrypt_aes_gcm(key, &nonce, &aad, &ct).map(Some)
}

/// 写入单个加密流分块：`[u32 BE ct_len][ct_bytes]`（与 `decrypt_chunk_stream` / `read_encrypted_chunk` 严格对应）。
pub fn write_encrypted_chunk(
    key: &[u8; 32],
    base_nonce: &[u8; 12],
    idx: u64,
    aad_prefix: &[u8],
    plain_chunk: &[u8],
    writer: &mut impl Write,
) -> Result<(), String> {
    let nonce = chunk_nonce(base_nonce, idx);
    let mut aad = aad_prefix.to_vec();
    aad.extend_from_slice(&idx.to_be_bytes());
    let ct = encrypt_aes_gcm(key, &nonce, &aad, plain_chunk)?;
    let len_bytes = (ct.len() as u32).to_be_bytes();
    writer
        .write_all(&len_bytes)
        .and_then(|_| writer.write_all(&ct))
        .map_err(|e| format!("写入加密分块失败：{e}"))
}

/// 探测本机非回环、非链路本地的局域网 IPv4 地址，优先将带默认网关的物理网卡排在首位。
/// 判断是否为可用于局域网快传与手机扫码的真实 IPv4（排除回环、链路本地及 Clash/Mihomo TUN Fake-IP `198.18.0.0/15`）。
pub fn is_usable_lan_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let oct = v4.octets();
    let is_clash_fake_ip = oct[0] == 198 && (oct[1] == 18 || oct[1] == 19);
    !v4.is_loopback()
        && !v4.is_unspecified()
        && !v4.is_link_local()
        && !v4.is_multicast()
        && !v4.is_broadcast()
        && !is_clash_fake_ip
}

pub const MULTICAST_ADDR: &str = "239.255.45.82";
/// LocalSend v2 链路本地组播地址（224.0.0.0/24 在绝大多数 Android 内核与路由器上直通）。
pub const LOCALSEND_MULTICAST_ADDR: &str = "224.0.0.167";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanInterface {
    pub ip: std::net::Ipv4Addr,
    pub mask: std::net::Ipv4Addr,
    pub broadcast: std::net::Ipv4Addr,
    pub alias: String,
    pub has_gateway: bool,
    pub is_virtual: bool,
    pub is_hotspot: bool,
    pub is_usb_tether: bool,
    pub score: i32,
}

impl LanInterface {
    pub fn display_label(&self) -> String {
        let trimmed = self.alias.trim();
        let low = trimmed.to_ascii_lowercase();
        let has_usb_hint = low.contains("usb") || low.contains("rndis") || low.contains("ncm");
        if trimmed.is_empty() {
            if self.is_usb_tether {
                format!("{} (USB 共享)", self.ip)
            } else {
                self.ip.to_string()
            }
        } else if self.is_usb_tether && !has_usb_hint {
            format!("{} ({trimmed} · USB 共享)", self.ip)
        } else {
            format!("{} ({trimmed})", self.ip)
        }
    }
}

pub fn prefix_len_to_mask(prefix: u8) -> std::net::Ipv4Addr {
    if prefix == 0 {
        std::net::Ipv4Addr::new(0, 0, 0, 0)
    } else if prefix >= 32 {
        std::net::Ipv4Addr::new(255, 255, 255, 255)
    } else {
        std::net::Ipv4Addr::from(u32::MAX << (32 - prefix))
    }
}

pub fn compute_broadcast(ip: std::net::Ipv4Addr, mask: std::net::Ipv4Addr) -> std::net::Ipv4Addr {
    std::net::Ipv4Addr::from((u32::from(ip) & u32::from(mask)) | !u32::from(mask))
}

pub fn is_virtual_adapter_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "mihomo",
        "clash",
        "meta",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "sing-box",
        "v2ray",
        "tap-",
        "tun",
        "vmware",
        "virtualbox",
        "vbox",
        "vethernet",
        "hyper-v",
        "wsl",
        "docker",
        "wi-fi direct",
        "本地连接*",
        "bluetooth",
        "蓝牙",
        "npcap",
        "loopback",
        "teredo",
        "isatap",
    ];
    PATTERNS.iter().any(|p| low.contains(p))
}

pub fn is_usb_tether_adapter(alias: &str, desc: &str) -> bool {
    let alias_low = alias.trim().to_ascii_lowercase();
    let desc_low = desc.trim().to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "rndis",
        "remote ndis",
        "usb ncm",
        "ncm host",
        "usb ethernet",
        "usb 共享",
        "cdc ncm",
        "cdc ecm",
        "android",
        "apple mobile device ethernet",
        "usb tethering",
        "tether",
    ];
    PATTERNS
        .iter()
        .any(|p| alias_low.contains(p) || desc_low.contains(p))
}

/// 评估网卡作为局域网快传出口的优先级：`(is_virtual, is_hotspot, is_usb_tether, score)`。
pub fn score_lan_interface(
    ip: std::net::Ipv4Addr,
    if_type: u32,
    alias: &str,
    desc: &str,
    has_gateway: bool,
) -> (bool, bool, bool, i32) {
    let alias_low = alias.trim().to_ascii_lowercase();
    let desc_low = desc.trim().to_ascii_lowercase();
    let is_usb_tether = is_usb_tether_adapter(alias, desc);
    let is_hotspot = ip == std::net::Ipv4Addr::new(192, 168, 137, 1)
        || alias_low.contains("本地连接*")
        || desc_low.contains("wi-fi direct");
    let is_virtual = if is_usb_tether {
        false
    } else {
        is_virtual_adapter_name(alias)
            || is_virtual_adapter_name(desc)
            || !matches!(if_type, 6 | 71)
    };
    let oct = ip.octets();
    let private_tie = if oct[0] == 192 && oct[1] == 168 {
        10
    } else if oct[0] == 10 {
        8
    } else if oct[0] == 172 && (16..=31).contains(&oct[1]) {
        6
    } else {
        0
    };
    let score = if is_usb_tether {
        (if has_gateway { 100 } else { 75 }) + private_tie
    } else if !is_virtual && !is_hotspot {
        (if has_gateway { 100 } else { 60 }) + private_tie
    } else if is_hotspot {
        -40 + private_tie
    } else {
        -80 + private_tie
    };
    (is_virtual, is_hotspot, is_usb_tether, score)
}

pub fn rank_lan_interfaces(list: Vec<LanInterface>) -> Vec<LanInterface> {
    let mut dedup: Vec<LanInterface> = Vec::new();
    for iface in list {
        if !is_usable_lan_ipv4(iface.ip) {
            continue;
        }
        if let Some(existing) = dedup.iter_mut().find(|e| e.ip == iface.ip) {
            if iface.score > existing.score {
                *existing = iface;
            }
        } else {
            dedup.push(iface);
        }
    }
    dedup.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.ip.cmp(&b.ip)));
    dedup
}

pub fn lan_http_agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .try_proxy_from_env(false)
        .build()
}

/// 专用于官方 LocalSend HTTPS 自签名证书的局域网 HTTP 客户端（跳过 CA 与主机名校验）。
pub fn lan_localsend_agent(timeout: Duration) -> ureq::Agent {
    #[cfg(windows)]
    {
        if let Ok(tls) = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()
        {
            return ureq::AgentBuilder::new()
                .timeout(timeout)
                .try_proxy_from_env(false)
                .tls_connector(Arc::new(tls))
                .build();
        }
    }
    lan_http_agent(timeout)
}

pub fn detect_lan_interfaces() -> Vec<LanInterface> {
    let mut found = Vec::new();
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
        use windows::Win32::NetworkManagement::IpHelper::{
            GetAdaptersAddresses, GetIpAddrTable, GAA_FLAG_INCLUDE_GATEWAYS,
            GAA_FLAG_INCLUDE_PREFIX, IP_ADAPTER_ADDRESSES_LH, MIB_IPADDRROW_XP, MIB_IPADDRTABLE,
        };
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

        let mut buf_len = 16 * 1024u32;
        let mut buf = vec![0u8; buf_len as usize];
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_PREFIX;
        let mut ret = unsafe {
            GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            )
        };
        if ret == ERROR_BUFFER_OVERFLOW.0 && buf_len > 0 && buf_len <= 2 * 1024 * 1024 {
            buf.resize(buf_len as usize, 0);
            ret = unsafe {
                GetAdaptersAddresses(
                    AF_INET.0 as u32,
                    flags,
                    None,
                    Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                    &mut buf_len,
                )
            };
        }
        if ret == 0 && !buf.is_empty() {
            let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                unsafe {
                    if (*cur).OperStatus == IfOperStatusUp {
                        let alias = (*cur).FriendlyName.to_string().unwrap_or_default();
                        let desc = (*cur).Description.to_string().unwrap_or_default();
                        let if_type = (*cur).IfType;
                        let has_gateway = !(*cur).FirstGatewayAddress.is_null();
                        let mut ua = (*cur).FirstUnicastAddress;
                        while !ua.is_null() {
                            let sockaddr = (*ua).Address.lpSockaddr;
                            if !sockaddr.is_null() && (*sockaddr).sa_family == AF_INET {
                                let sin = sockaddr as *const SOCKADDR_IN;
                                let ip = std::net::Ipv4Addr::from(
                                    (*sin).sin_addr.S_un.S_addr.to_ne_bytes(),
                                );
                                if is_usable_lan_ipv4(ip) {
                                    let prefix = (*ua).OnLinkPrefixLength;
                                    let mask = if prefix == 0 || prefix > 32 {
                                        std::net::Ipv4Addr::new(255, 255, 255, 0)
                                    } else {
                                        prefix_len_to_mask(prefix)
                                    };
                                    let broadcast = compute_broadcast(ip, mask);
                                    let (is_virtual, is_hotspot, is_usb_tether, score) =
                                        score_lan_interface(ip, if_type, &alias, &desc, has_gateway);
                                    found.push(LanInterface {
                                        ip,
                                        mask,
                                        broadcast,
                                        alias: alias.clone(),
                                        has_gateway,
                                        is_virtual,
                                        is_hotspot,
                                        is_usb_tether,
                                        score,
                                    });
                                }
                            }
                            ua = (*ua).Next;
                        }
                    }
                    cur = (*cur).Next;
                }
            }
        }
        if found.is_empty() {
            let mut size = 0u32;
            unsafe {
                let _ = GetIpAddrTable(None, &mut size, false);
                if size > 0 && size <= 1024 * 1024 {
                    let mut tbuf = vec![0u8; size as usize];
                    let tbl = tbuf.as_mut_ptr() as *mut MIB_IPADDRTABLE;
                    if GetIpAddrTable(Some(tbl), &mut size, false) == 0 {
                        let count = (*tbl).dwNumEntries as usize;
                        let max_entries =
                            (size as usize).saturating_sub(4) / std::mem::size_of::<MIB_IPADDRROW_XP>();
                        let rows = std::slice::from_raw_parts((*tbl).table.as_ptr(), count.min(max_entries));
                        for row in rows {
                            let ip = std::net::Ipv4Addr::from(row.dwAddr.to_ne_bytes());
                            let mask = std::net::Ipv4Addr::from(row.dwMask.to_ne_bytes());
                            if is_usable_lan_ipv4(ip) {
                                let (is_virtual, is_hotspot, is_usb_tether, score) =
                                    score_lan_interface(ip, 6, "", "", false);
                                found.push(LanInterface {
                                    ip,
                                    mask,
                                    broadcast: compute_broadcast(ip, mask),
                                    alias: String::new(),
                                    has_gateway: false,
                                    is_virtual,
                                    is_hotspot,
                                    is_usb_tether,
                                    score,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    if found.is_empty() {
        for target in ["192.168.1.1:80", "10.0.0.1:80", "172.16.0.1:80", "8.8.8.8:80"] {
            if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
                if sock.connect(target).is_ok() {
                    if let Ok(addr) = sock.local_addr() {
                        if let IpAddr::V4(v4) = addr.ip() {
                            if is_usable_lan_ipv4(v4) {
                                let mask = std::net::Ipv4Addr::new(255, 255, 255, 0);
                                let (is_virtual, is_hotspot, is_usb_tether, score) =
                                    score_lan_interface(v4, 71, "", "", true);
                                found.push(LanInterface {
                                    ip: v4,
                                    mask,
                                    broadcast: compute_broadcast(v4, mask),
                                    alias: String::new(),
                                    has_gateway: true,
                                    is_virtual,
                                    is_hotspot,
                                    is_usb_tether,
                                    score,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    rank_lan_interfaces(found)
}

/// 读取主局域网物理网卡 MAC 地址（用于手机端 Wake-on-LAN 远程唤醒）。
pub fn detect_primary_mac() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
        use windows::Win32::NetworkManagement::IpHelper::{
            GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_PREFIX,
            IP_ADAPTER_ADDRESSES_LH,
        };
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

        let mut buf_len = 16 * 1024u32;
        let mut buf = vec![0u8; buf_len as usize];
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_PREFIX;
        let mut ret = unsafe {
            GetAdaptersAddresses(
                AF_INET.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            )
        };
        if ret == ERROR_BUFFER_OVERFLOW.0 && buf_len > 0 && buf_len <= 2 * 1024 * 1024 {
            buf.resize(buf_len as usize, 0);
            ret = unsafe {
                GetAdaptersAddresses(
                    AF_INET.0 as u32,
                    flags,
                    None,
                    Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                    &mut buf_len,
                )
            };
        }
        if ret == 0 && !buf.is_empty() {
            let mut best: Option<(i32, String)> = None;
            let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !cur.is_null() {
                unsafe {
                    if (*cur).OperStatus == IfOperStatusUp && (*cur).PhysicalAddressLength == 6 {
                        let alias = (*cur).FriendlyName.to_string().unwrap_or_default();
                        let desc = (*cur).Description.to_string().unwrap_or_default();
                        let if_type = (*cur).IfType;
                        let has_gateway = !(*cur).FirstGatewayAddress.is_null();
                        let mut ua = (*cur).FirstUnicastAddress;
                        while !ua.is_null() {
                            let sockaddr = (*ua).Address.lpSockaddr;
                            if !sockaddr.is_null() && (*sockaddr).sa_family == AF_INET {
                                let sin = sockaddr as *const SOCKADDR_IN;
                                let ip = std::net::Ipv4Addr::from(
                                    (*sin).sin_addr.S_un.S_addr.to_ne_bytes(),
                                );
                                if is_usable_lan_ipv4(ip) {
                                    let (is_virtual, _is_hotspot, _is_usb_tether, score) =
                                        score_lan_interface(ip, if_type, &alias, &desc, has_gateway);
                                    if !is_virtual {
                                        let m = (*cur).PhysicalAddress;
                                        if m[..6].iter().any(|&b| b != 0) {
                                            let mac_str = format!(
                                                "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                                                m[0], m[1], m[2], m[3], m[4], m[5]
                                            );
                                            if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                                                best = Some((score, mac_str));
                                            }
                                        }
                                    }
                                }
                            }
                            ua = (*ua).Next;
                        }
                    }
                    cur = (*cur).Next;
                }
            }
            return best.map(|(_, mac)| mac);
        }
    }
    None
}

#[allow(dead_code)]
fn lan_ip_priority(ip: &str) -> u8 {
    let Ok(v4) = ip.parse::<std::net::Ipv4Addr>() else {
        return 9;
    };
    let oct = v4.octets();
    if oct[0] == 192 && oct[1] == 168 {
        0
    } else if oct[0] == 10 {
        1
    } else if oct[0] == 172 && (16..=31).contains(&oct[1]) {
        2
    } else {
        3
    }
}

#[allow(dead_code)]
pub fn sort_and_filter_lan_ipv4s(ips: Vec<std::net::Ipv4Addr>) -> Vec<String> {
    let mut out = Vec::new();
    for v4 in ips {
        if !is_usable_lan_ipv4(v4) {
            continue;
        }
        let s = v4.to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.sort_by_key(|ip| lan_ip_priority(ip));
    out
}

pub fn detect_lan_ipv4s() -> Vec<String> {
    let mut out: Vec<String> = detect_lan_interfaces()
        .into_iter()
        .map(|i| i.ip.to_string())
        .collect();
    if out.is_empty() {
        out.push("127.0.0.1".to_owned());
    }
    out
}

pub fn detect_lan_interface_labels() -> Vec<(String, String)> {
    let list = detect_lan_interfaces();
    if list.is_empty() {
        return vec![("127.0.0.1".to_owned(), "127.0.0.1".to_owned())];
    }
    list.into_iter()
        .map(|i| (i.ip.to_string(), i.display_label()))
        .collect()
}

/// 检测 Windows 防火墙是否已放行 AuraIsle 局域网快传规则。
#[cfg(windows)]
pub fn check_windows_firewall_allowed() -> Option<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("netsh")
        .args(["advfirewall", "firewall", "show", "rule", "name=AuraIsle LAN Share"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let txt = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let ok = out.status.success()
        && (txt.contains("AuraIsle LAN Share") && (txt.contains("Yes") || txt.contains("是")));
    Some(ok)
}

#[cfg(not(windows))]
pub fn check_windows_firewall_allowed() -> Option<bool> {
    None
}

/// 申请 UAC 提权并添加 Windows 防火墙入站放行规则（TCP 监听端口 + UDP 45821，覆盖专用/公用网络）。
#[cfg(windows)]
pub fn add_windows_firewall_rules_elevated(port: u16) -> Result<(), String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
    let exe_str = exe.to_string_lossy().replace('"', "");
    let audio_end = AUDIO_UDP_PORT + 10;
    let params = format!(
        "/c netsh advfirewall firewall delete rule name=\"AuraIsle LAN Share\" & \
         netsh advfirewall firewall delete rule name=\"AuraIsle LAN Share UDP\" & \
         netsh advfirewall firewall delete rule name=\"AuraIsle LAN Share LocalSend\" & \
         netsh advfirewall firewall delete rule name=\"AuraIsle LAN Share LocalSend TCP\" & \
         netsh advfirewall firewall delete rule name=\"AuraIsle LAN Share Audio UDP\" & \
         netsh advfirewall firewall add rule name=\"AuraIsle LAN Share\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=any protocol=TCP localport={port} & \
         netsh advfirewall firewall add rule name=\"AuraIsle LAN Share UDP\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=any protocol=UDP localport={DISCOVERY_PORT} & \
         netsh advfirewall firewall add rule name=\"AuraIsle LAN Share LocalSend\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=any protocol=UDP localport={LOCALSEND_PORT} & \
         netsh advfirewall firewall add rule name=\"AuraIsle LAN Share LocalSend TCP\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=any protocol=TCP localport={LOCALSEND_PORT} & \
         netsh advfirewall firewall add rule name=\"AuraIsle LAN Share Audio UDP\" dir=in action=allow program=\"{exe_str}\" enable=yes profile=any protocol=UDP localport={AUDIO_UDP_PORT}-{audio_end}"
    );
    let wide: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("cmd.exe"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if (ret.0 as isize) > 32 {
        Ok(())
    } else {
        Err("用户取消了权限授权或防火墙规则写入失败".to_owned())
    }
}

#[cfg(not(windows))]
pub fn add_windows_firewall_rules_elevated(_port: u16) -> Result<(), String> {
    Err("仅 Windows 支持自动配置防火墙规则".to_owned())
}

pub fn default_receive_dir() -> PathBuf {
    if cfg!(test) || std::env::var_os("AURALSLE_DATA_DIR").is_some() {
        return crate::model::config_dir().join("lan-received");
    }
    #[cfg(windows)]
    {
        if let Some(dir) = win_downloads_dir() {
            return dir.join("AuraIsle快传");
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile).join("Downloads").join("AuraIsle快传");
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_DOWNLOAD_DIR") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg.trim()).join("AuraIsle快传");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home).join("Downloads").join("AuraIsle快传");
            }
        }
    }
    crate::model::config_dir().join("lan-received")
}

#[cfg(windows)]
fn win_downloads_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let wide = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let s = wide.to_string().ok();
        CoTaskMemFree(Some(wide.0.cast()));
        s.map(PathBuf::from)
    }
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .replace('\0', "");
    let cleaned: String = base
        .chars()
        .filter(|&ch| {
            !ch.is_control() && !matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let mut s = cleaned.trim().trim_matches('.').to_owned();
    if s.is_empty() || s == "." || s == ".." {
        return "received_file.bin".to_owned();
    }
    let stem_upper = Path::new(&s)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    let reserved = matches!(
        stem_upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        s = format!("_{s}");
    }
    if s.chars().count() > 140 {
        let ext = Path::new(&s)
            .extension()
            .and_then(|v| v.to_str())
            .filter(|e| e.len() <= 16)
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let keep = 140usize.saturating_sub(ext.chars().count());
        let stem: String = s.chars().take(keep).collect();
        s = format!("{stem}{ext}");
    }
    s
}

pub fn unique_dest_path(dir: &Path, filename: &str) -> PathBuf {
    let safe = sanitize_filename(filename);
    let candidate = dir.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(&safe);
    let stem = p.file_stem().and_then(|v| v.to_str()).unwrap_or("file");
    let ext = p
        .extension()
        .and_then(|v| v.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for i in 1..10_000 {
        let next = dir.join(format!("{stem} ({i}){ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}_{}{ext}", random_hex(4)))
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// 判断 IP 是否属于本机（回环或任意当前网卡 IPv4），用于避免与本机官方 LocalSend 客户端互相误识别。
pub fn is_local_host_ip(ip: IpAddr, local_ips: &[std::net::Ipv4Addr]) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || local_ips.contains(&v4),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || local_ips.contains(&v4))
        }
    }
}

/// 构造兼容 LocalSend v2.1 与 AuraIsle v1 的统一设备通告/信息 JSON。
pub fn build_localsend_announcement(id: &LocalIdentity, announce: bool) -> serde_json::Value {
    build_localsend_announcement_with_alias(id, announce, &id.name)
}

pub fn build_localsend_announcement_with_alias(
    id: &LocalIdentity,
    announce: bool,
    alias: &str,
) -> serde_json::Value {
    serde_json::json!({
        "alias": alias,
        "version": "2.1",
        "deviceModel": "AuraIsle",
        "deviceType": "desktop",
        "fingerprint": id.id,
        "port": id.http_port,
        "protocol": "http",
        "download": false,
        "announce": announce,
        "announcement": announce,
        "v": PROTO_VERSION,
        "id": id.id,
        "name": id.name,
        "os": id.os,
        "http_port": id.http_port,
        "pair_ready": true,
    })
}

/// 解析来自 LocalSend v2 `/register` 或 UDP 组播的对端设备（同时兼容 AuraIsle 桌面端与官方 LocalSend 客户端）。
pub fn parse_localsend_peer(bytes: &[u8], remote_ip: IpAddr, my_id: &str) -> Option<OnlinePeer> {
    parse_localsend_peer_with_locals(bytes, remote_ip, my_id, &[])
}

pub fn parse_localsend_peer_with_locals(
    bytes: &[u8],
    remote_ip: IpAddr,
    my_id: &str,
    local_ips: &[std::net::Ipv4Addr],
) -> Option<OnlinePeer> {
    if is_local_host_ip(remote_ip, local_ips) {
        return None;
    }
    let val = serde_json::from_slice::<serde_json::Value>(bytes).ok()?;
    let obj = val.as_object()?;
    let model = obj.get("deviceModel").and_then(|v| v.as_str()).unwrap_or("").trim();
    let dtype = obj.get("deviceType").and_then(|v| v.as_str()).unwrap_or("").trim();
    let id = obj
        .get("fingerprint")
        .or_else(|| obj.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    if id.is_empty() || id == my_id {
        return None;
    }

    let is_aura_desktop = (model.eq_ignore_ascii_case("AuraIsle") && dtype.eq_ignore_ascii_case("desktop"))
        || (obj.get("v").and_then(|v| v.as_u64()) == Some(PROTO_VERSION as u64)
            && obj.get("http_port").is_some());
    if is_aura_desktop {
        let port = obj
            .get("port")
            .or_else(|| obj.get("http_port"))
            .and_then(|v| v.as_u64())
            .filter(|&p| (1024..=65535).contains(&p))
            .unwrap_or(DEFAULT_HTTP_PORT as u64) as u16;
        let name = obj
            .get("alias")
            .or_else(|| obj.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("AuraIsle")
            .trim()
            .chars()
            .take(48)
            .collect::<String>();
        let os = obj
            .get("os")
            .and_then(|v| v.as_str())
            .unwrap_or("Windows")
            .trim()
            .chars()
            .take(24)
            .collect::<String>();
        return Some(OnlinePeer {
            id,
            name: if name.is_empty() { "AuraIsle".to_owned() } else { name },
            os: if os.is_empty() { "Windows".to_owned() } else { os },
            addr: format!("{remote_ip}:{port}"),
            last_seen: Instant::now(),
            pair_ready: true,
            protocol: PeerProtocol::AuraIsle,
        });
    }

    // 排除 AuraIsle 手机伴侣的发现探测包（它走独立配对通道，不是官方 LocalSend 客户端）
    if obj.get("v").is_some() || obj.get("probe").is_some() {
        return None;
    }

    let alias = obj.get("alias").and_then(|v| v.as_str())?.trim();
    let ver = obj.get("version").and_then(|v| v.as_str())?.trim();
    if alias.is_empty() || !(ver.starts_with("2.") || ver.starts_with("1.")) {
        return None;
    }
    let port = obj
        .get("port")
        .and_then(|v| v.as_u64())
        .filter(|&p| (1024..=65535).contains(&p))
        .unwrap_or(LOCALSEND_PORT as u64) as u16;
    let proto_str = obj.get("protocol").and_then(|v| v.as_str()).unwrap_or("https");
    let protocol = if proto_str.eq_ignore_ascii_case("http") {
        PeerProtocol::LocalSendHttp
    } else {
        PeerProtocol::LocalSendHttps
    };
    let os = if !model.is_empty() {
        model.chars().take(24).collect::<String>()
    } else {
        match dtype.to_ascii_lowercase().as_str() {
            "mobile" => "手机",
            "desktop" => "电脑",
            "tablet" => "平板",
            "web" => "Web",
            _ => "LocalSend",
        }
        .to_owned()
    };
    Some(OnlinePeer {
        id,
        name: alias.chars().take(48).collect(),
        os,
        addr: format!("{remote_ip}:{port}"),
        last_seen: Instant::now(),
        pair_ready: false,
        protocol,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiscoveryProbeInfo {
    pub callback_port: Option<u16>,
    pub is_https: bool,
    pub is_localsend: bool,
}

/// 解析移动端/局域网设备主动发现探测帧或 LocalSend v2 通告帧的详细信息。
pub fn parse_discovery_probe_info(bytes: &[u8]) -> Option<DiscoveryProbeInfo> {
    let val = serde_json::from_slice::<serde_json::Value>(bytes).ok()?;
    let obj = val.as_object()?;
    let probe = obj.get("probe").and_then(|v| v.as_bool()).unwrap_or(false);
    let ann = obj.get("announcement").and_then(|v| v.as_bool()).unwrap_or(false);
    let ls_ann = obj.get("announce").and_then(|v| v.as_bool()).unwrap_or(false);
    if !probe && !ann && !ls_ann {
        return None;
    }
    if let Some(v) = obj.get("v").and_then(|v| v.as_u64()) {
        if v != PROTO_VERSION as u64 {
            return None;
        }
    }
    let callback_port = obj
        .get("http_port")
        .or_else(|| obj.get("port"))
        .and_then(|v| v.as_u64())
        .filter(|&p| (1024..=65535).contains(&p))
        .map(|p| p as u16);
    let is_https = obj
        .get("protocol")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("https"));
    let is_localsend = obj.get("v").is_none()
        && obj.get("probe").is_none()
        && obj.get("version").is_some();
    Some(DiscoveryProbeInfo {
        callback_port,
        is_https,
        is_localsend,
    })
}

/// 解析移动端/局域网设备主动发现探测帧或 LocalSend v2 通告帧：
/// 返回 `Some(callback_port)`，若携带有效的回调 HTTP 端口（1024..=65535）则为 `Some(Some(port))`。
pub fn parse_discovery_probe(bytes: &[u8]) -> Option<Option<u16>> {
    parse_discovery_probe_info(bytes).map(|p| p.callback_port)
}

fn bind_udp_reuseaddr(port: u16) -> Option<UdpSocket> {
    #[cfg(windows)]
    {
        use std::os::windows::io::FromRawSocket;
        use windows::Win32::Networking::WinSock::{
            bind, closesocket, setsockopt, socket, AF_INET, INVALID_SOCKET, IN_ADDR, IN_ADDR_0,
            IPPROTO_UDP, SOCKADDR, SOCKADDR_IN, SOCK_DGRAM, SOL_SOCKET, SO_REUSEADDR,
        };
        let _init = UdpSocket::bind(("127.0.0.1", 0)).ok();
        drop(_init);
        unsafe {
            let s = socket(AF_INET.0 as i32, SOCK_DGRAM, IPPROTO_UDP.0).ok()?;
            if s == INVALID_SOCKET {
                return None;
            }
            let one = 1i32.to_ne_bytes();
            let _ = setsockopt(s, SOL_SOCKET, SO_REUSEADDR, Some(&one));
            let addr = SOCKADDR_IN {
                sin_family: AF_INET,
                sin_port: port.to_be(),
                sin_addr: IN_ADDR {
                    S_un: IN_ADDR_0 { S_addr: 0 },
                },
                sin_zero: [0; 8],
            };
            let rc = bind(
                s,
                &addr as *const SOCKADDR_IN as *const SOCKADDR,
                std::mem::size_of::<SOCKADDR_IN>() as i32,
            );
            if rc != 0 {
                let _ = closesocket(s);
                return None;
            }
            Some(UdpSocket::from_raw_socket(s.0 as _))
        }
    }
    #[cfg(not(windows))]
    {
        UdpSocket::bind(("0.0.0.0", port)).ok()
    }
}

/// 判断 UDP 数据包是否为移动端或局域网设备发来的主动发现探测帧。
pub fn is_discovery_probe_packet(bytes: &[u8]) -> bool {
    parse_discovery_probe(bytes).is_some()
}

fn configure_multicast_tx(sock: &UdpSocket, iface_ip: std::net::Ipv4Addr) {
    let _ = sock.set_broadcast(true);
    let _ = sock.set_multicast_ttl_v4(4);
    let _ = sock.set_multicast_loop_v4(false);
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        use windows::Win32::Networking::WinSock::{setsockopt, IPPROTO_IP, IP_MULTICAST_IF, SOCKET};
        let oct = iface_ip.octets();
        unsafe {
            let _ = setsockopt(
                SOCKET(sock.as_raw_socket() as usize),
                IPPROTO_IP.0,
                IP_MULTICAST_IF,
                Some(&oct),
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = iface_ip;
    }
}

/// 启动局域网多网卡 UDP 定向广播 + 组播监听 + 定期网卡刷新 + 已配对设备主动探活线程。
#[allow(clippy::too_many_arguments)]
pub fn spawn_discovery(
    stop: Arc<AtomicBool>,
    identity: Arc<Mutex<LocalIdentity>>,
    peers: Arc<Mutex<HashMap<String, OnlinePeer>>>,
    trusted_peers_fn: Arc<dyn Fn() -> Vec<TrustedPeer> + Send + Sync>,
    ips_sink: Arc<Mutex<Vec<String>>>,
    iface_labels_sink: Arc<Mutex<Vec<(String, String)>>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    enable_localsend_udp: bool,
    local_ls_detected_sink: Arc<AtomicBool>,
    own_ls_flag: Arc<AtomicBool>,
) {
    // Best-effort mDNS (`224.0.0.251:5353`) responder for `_auraisle._tcp.local` hotspot/AP/USB fallback.
    let stop_mdns = Arc::clone(&stop);
    let id_mdns = Arc::clone(&identity);
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-mdns".into())
        .spawn(move || {
            let Ok(msock) = UdpSocket::bind(("0.0.0.0", 5353)) else {
                return;
            };
            let mdns_ip: std::net::Ipv4Addr = "224.0.0.251".parse().unwrap();
            let _ = msock.join_multicast_v4(&mdns_ip, &std::net::Ipv4Addr::UNSPECIFIED);
            let mut mdns_joined: Vec<std::net::Ipv4Addr> = Vec::new();
            for iface in detect_lan_interfaces() {
                if !iface.is_virtual && msock.join_multicast_v4(&mdns_ip, &iface.ip).is_ok() {
                    mdns_joined.push(iface.ip);
                }
            }
            let _ = msock.set_read_timeout(Some(Duration::from_millis(400)));
            let mut mbuf = [0u8; 1024];
            let mut last_mdns_refresh = Instant::now();
            while !stop_mdns.load(Ordering::Acquire) {
                if last_mdns_refresh.elapsed() >= Duration::from_secs(5) {
                    last_mdns_refresh = Instant::now();
                    let cur_ifaces = detect_lan_interfaces();
                    mdns_joined.retain(|ip| cur_ifaces.iter().any(|i| !i.is_virtual && i.ip == *ip));
                    for iface in cur_ifaces {
                        if !iface.is_virtual && !mdns_joined.contains(&iface.ip) {
                            if msock.join_multicast_v4(&mdns_ip, &iface.ip).is_ok() {
                                mdns_joined.push(iface.ip);
                            }
                        }
                    }
                }
                if let Ok((n, src)) = msock.recv_from(&mut mbuf) {
                    let pkt = &mbuf[..n];
                    let has_kw = pkt
                        .windows(8)
                        .any(|w| w.eq_ignore_ascii_case(b"auraisle"));
                    if has_kw {
                        let id = id_mdns.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        let reply_val = build_localsend_announcement(&id, false);
                        if let Ok(json) = serde_json::to_vec(&reply_val) {
                            let _ = msock.send_to(&json, src);
                        }
                    }
                }
            }
        });

    let _ = std::thread::Builder::new()
        .name("auralsle-lan-udp".into())
        .spawn(move || {
            let sock = UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT))
                .or_else(|_| UdpSocket::bind(("0.0.0.0", 0)));
            let Ok(sock) = sock else { return };
            let _ = sock.set_broadcast(true);
            let _ = sock.set_read_timeout(Some(Duration::from_millis(220)));

            // 可选 LocalSend v2 标准组播端口（53317，开启 SO_REUSEADDR 支持与官方 LocalSend 同机并存）。
            let ls_sock = if enable_localsend_udp {
                bind_udp_reuseaddr(LOCALSEND_PORT)
            } else {
                None
            };
            if let Some(ref ls) = ls_sock {
                let _ = ls.set_broadcast(true);
                let _ = ls.set_nonblocking(true);
            }

            let mcast_ip: std::net::Ipv4Addr = MULTICAST_ADDR.parse().unwrap();
            let ls_mcast_ip: std::net::Ipv4Addr = LOCALSEND_MULTICAST_ADDR.parse().unwrap();
            let mut ifaces = detect_lan_interfaces();
            let mut local_ipv4s: Vec<std::net::Ipv4Addr> = ifaces.iter().map(|i| i.ip).collect();
            let mut joined_ips: Vec<std::net::Ipv4Addr> = Vec::new();
            let mut ls_joined_ips: Vec<std::net::Ipv4Addr> = Vec::new();
            for iface in &ifaces {
                if !iface.is_virtual {
                    let ok1 = sock.join_multicast_v4(&mcast_ip, &iface.ip).is_ok();
                    let ok2 = enable_localsend_udp && sock.join_multicast_v4(&ls_mcast_ip, &iface.ip).is_ok();
                    if ok1 || ok2 {
                        joined_ips.push(iface.ip);
                    }
                    if let Some(ref ls) = ls_sock {
                        if ls.join_multicast_v4(&ls_mcast_ip, &iface.ip).is_ok() {
                            ls_joined_ips.push(iface.ip);
                        }
                    }
                }
            }

            let mut buf = [0u8; 2048];
            let mut last_tx = Instant::now() - Duration::from_secs(10);
            let mut last_prune = Instant::now();
            let mut last_iface_refresh = Instant::now();
            let mut last_ls_check = Instant::now();
            let mut last_trusted_probe = Instant::now() - Duration::from_secs(10);

            let ls_alias = |id: &LocalIdentity| -> String {
                if local_ls_detected_sink.load(Ordering::Acquire) && !id.name.contains("灵屿") {
                    format!("{} (灵屿)", id.name)
                } else {
                    id.name.clone()
                }
            };

            let handle_packet = |reply_sock: &UdpSocket, payload: &[u8], src: SocketAddr, locals: &[std::net::Ipv4Addr]| {
                if is_local_host_ip(src.ip(), locals) {
                    return;
                }
                if let Some(pinfo) = parse_discovery_probe_info(payload) {
                    if pinfo.is_localsend && !enable_localsend_udp {
                        return;
                    }
                    let id = identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let alias = ls_alias(&id);
                    let reply_val = build_localsend_announcement_with_alias(&id, false, &alias);
                    if let Ok(json) = serde_json::to_vec(&reply_val) {
                        let _ = reply_sock.send_to(&json, src);
                        if pinfo.is_localsend && enable_localsend_udp {
                            let _ = reply_sock.send_to(&json, (LOCALSEND_MULTICAST_ADDR, LOCALSEND_PORT));
                        }
                        if let Some(port) = pinfo.callback_port {
                            if !is_local_host_ip(src.ip(), locals) {
                                let target_ip = src.ip();
                                let body = json.clone();
                                let scheme = if pinfo.is_https { "https" } else { "http" };
                                let is_ls = pinfo.is_localsend;
                                let _ = std::thread::Builder::new()
                                    .name("auralsle-lan-cb".into())
                                    .spawn(move || {
                                        let agent = lan_localsend_agent(Duration::from_millis(1600));
                                        let v2_url = format!("{scheme}://{target_ip}:{port}/api/localsend/v2/register");
                                        if agent
                                            .post(&v2_url)
                                            .set("Content-Type", "application/json; charset=utf-8")
                                            .send_bytes(&body)
                                            .is_err()
                                            && !is_ls
                                        {
                                            let legacy_url = format!("http://{target_ip}:{port}/api/register");
                                            let _ = agent
                                                .post(&legacy_url)
                                                .set("Content-Type", "application/json; charset=utf-8")
                                                .send_bytes(&body);
                                        }
                                    });
                            }
                        }
                    }
                    let my_id = identity.lock().unwrap_or_else(|e| e.into_inner()).id.clone();
                    if let Some(peer) = parse_localsend_peer_with_locals(payload, src.ip(), &my_id, locals) {
                        let changed = if let Ok(mut map) = peers.lock() {
                            let is_new = !map.contains_key(&peer.id);
                            map.insert(peer.id.clone(), peer);
                            is_new
                        } else {
                            false
                        };
                        if changed {
                            repaint();
                        }
                    }
                } else if let Ok(pkt) = serde_json::from_slice::<BeaconPacket>(payload) {
                    let my_id = identity.lock().unwrap_or_else(|e| e.into_inner()).id.clone();
                    if pkt.v == PROTO_VERSION && pkt.id != my_id && pkt.http_port > 0 {
                        let addr = format!("{}:{}", src.ip(), pkt.http_port);
                        let changed = if let Ok(mut map) = peers.lock() {
                            let is_new = !map.contains_key(&pkt.id);
                            map.insert(
                                pkt.id.clone(),
                                OnlinePeer {
                                    id: pkt.id,
                                    name: pkt.name,
                                    os: pkt.os,
                                    addr,
                                    last_seen: Instant::now(),
                                    pair_ready: pkt.pair_ready,
                                    protocol: PeerProtocol::AuraIsle,
                                },
                            );
                            is_new
                        } else {
                            false
                        };
                        if changed {
                            repaint();
                        }
                    }
                } else if enable_localsend_udp {
                    let my_id = identity.lock().unwrap_or_else(|e| e.into_inner()).id.clone();
                    if let Some(peer) = parse_localsend_peer_with_locals(payload, src.ip(), &my_id, locals) {
                        let changed = if let Ok(mut map) = peers.lock() {
                            let is_new = !map.contains_key(&peer.id);
                            map.insert(peer.id.clone(), peer);
                            is_new
                        } else {
                            false
                        };
                        if changed {
                            repaint();
                        }
                    }
                }
            };

            while !stop.load(Ordering::Acquire) {
                if last_ls_check.elapsed() >= Duration::from_secs(5) {
                    last_ls_check = Instant::now();
                    let found_ls = super::detect_local_localsend_running(own_ls_flag.load(Ordering::Acquire));
                    let prev = local_ls_detected_sink.swap(found_ls, Ordering::AcqRel);
                    if prev != found_ls {
                        repaint();
                    }
                }
                if last_iface_refresh.elapsed() >= Duration::from_secs(4) {
                    last_iface_refresh = Instant::now();
                    ifaces = detect_lan_interfaces();
                    local_ipv4s = ifaces.iter().map(|i| i.ip).collect();
                    let new_ips: Vec<String> = if ifaces.is_empty() {
                        vec!["127.0.0.1".to_owned()]
                    } else {
                        ifaces.iter().map(|i| i.ip.to_string()).collect()
                    };
                    let new_labels: Vec<(String, String)> = if ifaces.is_empty() {
                        vec![("127.0.0.1".to_owned(), "127.0.0.1".to_owned())]
                    } else {
                        ifaces.iter().map(|i| (i.ip.to_string(), i.display_label())).collect()
                    };
                    if let Ok(mut g) = ips_sink.lock() {
                        *g = new_ips;
                    }
                    if let Ok(mut g) = iface_labels_sink.lock() {
                        *g = new_labels;
                    }
                    joined_ips.retain(|ip| ifaces.iter().any(|i| !i.is_virtual && i.ip == *ip));
                    ls_joined_ips.retain(|ip| ifaces.iter().any(|i| !i.is_virtual && i.ip == *ip));
                    for iface in &ifaces {
                        if !iface.is_virtual && !joined_ips.contains(&iface.ip) {
                            let ok1 = sock.join_multicast_v4(&mcast_ip, &iface.ip).is_ok();
                            let ok2 = sock.join_multicast_v4(&ls_mcast_ip, &iface.ip).is_ok();
                            if ok1 || ok2 {
                                joined_ips.push(iface.ip);
                            }
                        }
                        if let Some(ref ls) = ls_sock {
                            if !iface.is_virtual && !ls_joined_ips.contains(&iface.ip) {
                                if ls.join_multicast_v4(&ls_mcast_ip, &iface.ip).is_ok() {
                                    ls_joined_ips.push(iface.ip);
                                }
                            }
                        }
                    }
                }

                if last_tx.elapsed() >= Duration::from_secs(3) {
                    last_tx = Instant::now();
                    let id = identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let pkt = BeaconPacket {
                        v: PROTO_VERSION,
                        id: id.id.clone(),
                        name: id.name.clone(),
                        os: id.os.clone(),
                        http_port: id.http_port,
                        pair_ready: true,
                    };
                    let ls_ann = if enable_localsend_udp {
                        serde_json::to_vec(&build_localsend_announcement_with_alias(&id, true, &ls_alias(&id))).ok()
                    } else {
                        None
                    };
                    if let Ok(json) = serde_json::to_vec(&pkt) {
                        let tx_ifaces: Vec<&LanInterface> = {
                            let phys: Vec<&LanInterface> =
                                ifaces.iter().filter(|i| !i.is_virtual).collect();
                            if phys.is_empty() {
                                ifaces.iter().collect()
                            } else {
                                phys
                            }
                        };
                        let had_tx = !tx_ifaces.is_empty();
                        for iface in tx_ifaces {
                            if let Ok(tx_sock) = UdpSocket::bind((iface.ip, 0)) {
                                configure_multicast_tx(&tx_sock, iface.ip);
                                let _ = tx_sock.send_to(&json, (iface.broadcast, DISCOVERY_PORT));
                                let _ = tx_sock.send_to(&json, ("255.255.255.255", DISCOVERY_PORT));
                                let _ = tx_sock.send_to(&json, (MULTICAST_ADDR, DISCOVERY_PORT));
                                let _ = tx_sock.send_to(&json, (LOCALSEND_MULTICAST_ADDR, DISCOVERY_PORT));
                                if let Some(ref ls_bytes) = ls_ann {
                                    let _ = tx_sock.send_to(ls_bytes, (LOCALSEND_MULTICAST_ADDR, LOCALSEND_PORT));
                                    let _ = tx_sock.send_to(ls_bytes, (iface.broadcast, LOCALSEND_PORT));
                                }
                            }
                        }
                        if !had_tx {
                            let _ = sock.send_to(&json, ("255.255.255.255", DISCOVERY_PORT));
                            let _ = sock.send_to(&json, (LOCALSEND_MULTICAST_ADDR, DISCOVERY_PORT));
                            if let Some(ref ls_bytes) = ls_ann {
                                let _ = sock.send_to(ls_bytes, (LOCALSEND_MULTICAST_ADDR, LOCALSEND_PORT));
                            }
                        }
                    }
                }

                if last_trusted_probe.elapsed() >= Duration::from_secs(9) {
                    last_trusted_probe = Instant::now();
                    let my_id = identity.lock().unwrap_or_else(|e| e.into_inner()).id.clone();
                    let offline_trusted: Vec<TrustedPeer> = trusted_peers_fn()
                        .into_iter()
                        .filter(|tp| {
                            !tp.last_addr.trim().is_empty()
                                && peers
                                    .lock()
                                    .map(|m| !m.contains_key(&tp.id))
                                    .unwrap_or(false)
                        })
                        .collect();
                    if !offline_trusted.is_empty() {
                        let peers_bg = Arc::clone(&peers);
                        let rep_bg = Arc::clone(&repaint);
                        let _ = std::thread::Builder::new()
                            .name("auralsle-lan-keepalive".into())
                            .spawn(move || {
                                let mut any = false;
                                for tp in offline_trusted {
                                    if let Ok((norm_addr, info)) = probe_peer_fast(&tp.last_addr, Duration::from_millis(800)) {
                                        if info.v == PROTO_VERSION && info.id != my_id {
                                            if let Ok(mut map) = peers_bg.lock() {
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
                                                any = true;
                                            }
                                        }
                                    }
                                }
                                if any {
                                    rep_bg();
                                }
                            });
                    }
                }

                if let Some(ref ls) = ls_sock {
                    for _ in 0..8 {
                        match ls.recv_from(&mut buf) {
                            Ok((n, src)) => handle_packet(ls, &buf[..n], src, &local_ipv4s),
                            Err(_) => break,
                        }
                    }
                }

                if let Ok((n, src)) = sock.recv_from(&mut buf) {
                    handle_packet(&sock, &buf[..n], src, &local_ipv4s);
                }

                if last_prune.elapsed() >= Duration::from_secs(4) {
                    last_prune = Instant::now();
                    let removed = if let Ok(mut map) = peers.lock() {
                        let before = map.len();
                        map.retain(|_, p| p.last_seen.elapsed() < Duration::from_secs(PEER_STALE_SECS));
                        map.len() != before
                    } else {
                        false
                    };
                    if removed {
                        repaint();
                    }
                }
            }
        });
}

/// 探测官方 LocalSend v2 设备（优先尝试自签名 HTTPS，失败后回落 HTTP）。
pub fn probe_localsend_peer_fast(
    raw_addr: &str,
    my_id: &str,
    timeout: Duration,
) -> Option<OnlinePeer> {
    let addr = normalize_peer_addr(raw_addr);
    let ip: IpAddr = addr.rsplit_once(':')?.0.parse().ok()?;
    let agent = lan_localsend_agent(timeout);
    for scheme in ["https", "http"] {
        let url = format!("{scheme}://{addr}/api/localsend/v2/info");
        if let Ok(resp) = agent.get(&url).call() {
            if let Ok(body) = resp.into_string() {
                if let Some(mut peer) = parse_localsend_peer(body.as_bytes(), ip, my_id) {
                    peer.protocol = if scheme == "https" {
                        PeerProtocol::LocalSendHttps
                    } else {
                        PeerProtocol::LocalSendHttp
                    };
                    return Some(peer);
                }
            }
        }
    }
    None
}

/// 并发主动扫描当前物理网卡（含 USB 共享网络）所在 `/24` 网段（同时发现灵屿电脑与官方 LocalSend 设备）。
pub fn scan_lan_subnet(
    local: LocalIdentity,
    interfaces: Vec<LanInterface>,
    peers: Arc<Mutex<HashMap<String, OnlinePeer>>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    enable_localsend_scan: bool,
) -> usize {
    let all_local_ips: std::collections::HashSet<std::net::Ipv4Addr> =
        interfaces.iter().map(|i| i.ip).collect();
    let mut scan_ifaces: Vec<LanInterface> = interfaces
        .into_iter()
        .filter(|i| !i.is_virtual && !i.is_hotspot)
        .collect();
    scan_ifaces.sort_by(|a, b| {
        b.is_usb_tether
            .cmp(&a.is_usb_tether)
            .then_with(|| b.score.cmp(&a.score))
    });
    scan_ifaces.truncate(4);
    if scan_ifaces.is_empty() {
        scan_ifaces = detect_lan_interfaces().into_iter().take(2).collect();
    }
    let mut targets: Vec<(SocketAddr, bool)> = Vec::new();
    let mut aura_ports = vec![local.http_port];
    if local.http_port != DEFAULT_HTTP_PORT {
        aura_ports.push(DEFAULT_HTTP_PORT);
    }
    for iface in &scan_ifaces {
        let o = iface.ip.octets();
        for host in 1u8..=254 {
            let v4 = std::net::Ipv4Addr::new(o[0], o[1], o[2], host);
            if host == o[3] || all_local_ips.contains(&v4) {
                continue;
            }
            let ip = IpAddr::V4(v4);
            for &port in &aura_ports {
                targets.push((SocketAddr::new(ip, port), port == LOCALSEND_PORT));
            }
            if enable_localsend_scan && !aura_ports.contains(&LOCALSEND_PORT) {
                targets.push((SocketAddr::new(ip, LOCALSEND_PORT), true));
            }
        }
    }
    if targets.is_empty() {
        return 0;
    }
    let queue = Arc::new(Mutex::new(targets));
    let found_cnt = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let my_id = Arc::new(local.id);
    let mut handles = Vec::with_capacity(28);
    for _ in 0..28 {
        let q = Arc::clone(&queue);
        let peers_w = Arc::clone(&peers);
        let rep_w = Arc::clone(&repaint);
        let found_w = Arc::clone(&found_cnt);
        let id_w = Arc::clone(&my_id);
        handles.push(std::thread::spawn(move || loop {
            let next = q.lock().ok().and_then(|mut v| v.pop());
            let Some((sock_addr, is_ls_port)) = next else { break };
            if TcpStream::connect_timeout(&sock_addr, Duration::from_millis(220)).is_ok() {
                let raw = sock_addr.to_string();
                if is_ls_port {
                    if let Some(peer) = probe_localsend_peer_fast(&raw, &id_w, Duration::from_millis(1200)) {
                        if let Ok(mut map) = peers_w.lock() {
                            map.insert(peer.id.clone(), peer);
                        }
                        found_w.fetch_add(1, Ordering::Relaxed);
                        rep_w();
                    }
                } else if let Ok((norm_addr, info)) = probe_peer_fast(&raw, Duration::from_millis(900)) {
                    if info.v == PROTO_VERSION && info.id != *id_w {
                        if let Ok(mut map) = peers_w.lock() {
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
                        found_w.fetch_add(1, Ordering::Relaxed);
                        rep_w();
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    found_cnt.load(Ordering::Relaxed)
}

fn normalize_peer_addr(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if trimmed.contains(':') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}:{DEFAULT_HTTP_PORT}")
    }
}

pub fn probe_peer_fast(raw_addr: &str, timeout: Duration) -> Result<(String, PeerInfo), String> {
    let addr = normalize_peer_addr(raw_addr);
    let url = format!("http://{addr}/api/info");
    let resp = lan_http_agent(timeout)
        .get(&url)
        .call()
        .map_err(|e| format!("无法连接设备：{e}"))?;
    let body = resp
        .into_string()
        .map_err(|e| format!("读取设备信息失败：{e}"))?;
    let info: PeerInfo = serde_json::from_str(&body).map_err(|e| format!("响应格式无效：{e}"))?;
    Ok((addr, info))
}

pub fn probe_peer(raw_addr: &str) -> Result<(String, PeerInfo), String> {
    probe_peer_fast(raw_addr, Duration::from_secs(3))
}

pub fn pair_with_peer(
    raw_addr: &str,
    pin: &str,
    local: &LocalIdentity,
) -> Result<TrustedPeer, String> {
    let addr = normalize_peer_addr(raw_addr);
    let salt = random_bytes::<16>();
    let challenge = random_bytes::<16>();
    let proof = compute_pin_proof(pin.trim(), &salt, &challenge, &local.id);
    let req_body = PairRequestBody {
        id: local.id.clone(),
        name: local.name.clone(),
        os: local.os.clone(),
        http_port: local.http_port,
        salt_b64: B64.encode(salt),
        challenge_b64: B64.encode(challenge),
        proof_b64: B64.encode(proof),
    };
    let payload = serde_json::to_string(&req_body).map_err(|e| e.to_string())?;
    let url = format!("http://{addr}/api/pair/request");
    let resp = lan_http_agent(Duration::from_secs(6))
        .post(&url)
        .set("Content-Type", "application/json")
        .send_string(&payload)
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "配对码不正确".to_owned(),
            ureq::Error::Status(429, _) => "尝试过于频繁，请 1 分钟后再试".to_owned(),
            other => format!("配对失败：{other}"),
        })?;
    let body = resp.into_string().map_err(|e| e.to_string())?;
    let parsed: PairResponseBody =
        serde_json::from_str(&body).map_err(|e| format!("配对响应无效：{e}"))?;
    if !parsed.ok || parsed.id.is_empty() {
        return Err("对方拒绝了配对请求".to_owned());
    }
    let psk = derive_pair_key(pin.trim(), &salt, &local.id, &parsed.id);
    let expected_verify = compute_pair_verify(&psk, &challenge, &parsed.id);
    let actual_verify = B64
        .decode(parsed.verify_b64.trim())
        .map_err(|_| "对方签名格式错误".to_owned())?;
    if !constant_time_eq(&expected_verify, &actual_verify) {
        return Err("对方身份验证失败".to_owned());
    }
    Ok(TrustedPeer {
        id: parsed.id,
        name: parsed.name,
        os: parsed.os,
        last_addr: addr,
        psk_b64: B64.encode(psk),
        paired_at: chrono::Utc::now().timestamp(),
    })
}

pub fn push_clipboard_to_peer(
    peer: &TrustedPeer,
    local: &LocalIdentity,
    kind: &str,
    payload: &[u8],
) -> Result<(), String> {
    let psk = peer.psk().ok_or_else(|| "配对密钥无效".to_owned())?;
    let nonce = random_bytes::<12>();
    let meta = EncryptedClipMeta {
        kind: kind.to_owned(),
        from_name: local.name.clone(),
        len: payload.len(),
    };
    let meta_json = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
    let mut plaintext = Vec::with_capacity(4 + meta_json.len() + payload.len());
    plaintext.extend_from_slice(&(meta_json.len() as u32).to_be_bytes());
    plaintext.extend_from_slice(&meta_json);
    plaintext.extend_from_slice(payload);
    let ct = encrypt_aes_gcm(&psk, &nonce, local.id.as_bytes(), &plaintext)?;

    let url = format!("http://{}/api/peer/clipboard", peer.last_addr);
    let resp = lan_http_agent(Duration::from_secs(6))
        .post(&url)
        .set("X-Aura-Peer", &local.id)
        .set("X-Aura-Nonce", &B64.encode(nonce))
        .set("Content-Type", "application/octet-stream")
        .send_bytes(&ct);
    match resp {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("同步剪贴板失败：{e}")),
    }
}

/// 压缩剪贴板图片（小图直传；较大图快速缩放至 1600px 内并编码为 JPEG 82，显著提速局域网双向图传）。
pub fn compress_clipboard_image_if_needed(bytes: &[u8]) -> Vec<u8> {
    let is_jpeg = bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8;
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    if (is_jpeg && bytes.len() <= 450_000) || (is_png && bytes.len() <= 280_000) {
        return bytes.to_vec();
    }
    let Ok(img) = image::load_from_memory(bytes) else {
        return bytes.to_vec();
    };
    let max_dim = img.width().max(img.height());
    let work = if max_dim > 1600 {
        let scale = 1600.0f32 / (max_dim as f32);
        let nw = ((img.width() as f32) * scale).round().max(1.0) as u32;
        let nh = ((img.height() as f32) * scale).round().max(1.0) as u32;
        image::DynamicImage::ImageRgba8(image::imageops::resize(
            &img.to_rgba8(),
            nw,
            nh,
            image::imageops::FilterType::Triangle,
        ))
    } else {
        img
    };
    let mut out = Vec::with_capacity(128 * 1024);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    if enc.encode_image(&work.to_rgb8()).is_ok() && !out.is_empty() && out.len() < bytes.len() {
        return out;
    }
    bytes.to_vec()
}

/// 直接从内存 RGBA 编码为局域网快传 JPEG（绕过先存 PNG 再解码回传的磁盘往返）。
pub fn encode_rgba_for_clipboard_sync(w: u32, h: u32, rgba: Vec<u8>) -> Option<Vec<u8>> {
    let img_buf = image::RgbaImage::from_raw(w, h, rgba)?;
    let max_dim = w.max(h);
    let rgba_work = if max_dim > 1600 {
        let scale = 1600.0f32 / (max_dim as f32);
        let nw = ((w as f32) * scale).round().max(1.0) as u32;
        let nh = ((h as f32) * scale).round().max(1.0) as u32;
        image::imageops::resize(&img_buf, nw, nh, image::imageops::FilterType::Triangle)
    } else {
        img_buf
    };
    let rgb = image::DynamicImage::ImageRgba8(rgba_work).to_rgb8();
    let mut out = Vec::with_capacity(128 * 1024);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    enc.encode_image(&rgb).ok()?;
    (!out.is_empty()).then_some(out)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// 纯 Rust 跨平台将文件夹打包为临时 ZIP（UTF-8 文件名标志 `0x0800`，限制 4000 个文件 / 1 GiB，跳过符号链接防环）。
pub fn pack_folder_to_temp_zip(dir: &Path) -> Result<PathBuf, String> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::{BufWriter, Seek, SeekFrom};

    if !dir.is_dir() {
        return Err("不是有效的文件夹".to_owned());
    }
    const MAX_FILES: usize = 4_000;
    const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

    let folder_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_filename)
        .unwrap_or_else(|| "folder".to_owned());
    let out_path = std::env::temp_dir().join(format!(
        "auraisle-dir-{}-{}.zip",
        folder_name,
        random_hex(4)
    ));
    let file = File::create(&out_path).map_err(|e| format!("创建临时压缩包失败：{e}"))?;
    let mut writer = BufWriter::with_capacity(FILE_CHUNK_SIZE, file);

    struct EntryRec {
        name: Vec<u8>,
        crc: u32,
        comp_size: u32,
        uncomp_size: u32,
        offset: u32,
        method: u16,
    }
    let mut entries: Vec<EntryRec> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    let mut total_bytes = 0u64;

    while let Some(cur) = stack.pop() {
        let rd = match std::fs::read_dir(&cur) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for item in rd.flatten() {
            let path = item.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            if entries.len() >= MAX_FILES {
                let _ = std::fs::remove_file(&out_path);
                return Err("文件夹包含超过 4000 个文件，请先手动压缩".to_owned());
            }
            total_bytes = total_bytes.saturating_add(meta.len());
            if total_bytes > MAX_TOTAL_BYTES {
                let _ = std::fs::remove_file(&out_path);
                return Err("文件夹总大小超过 1 GiB，请分批发送".to_owned());
            }
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let entry_name = format!("{folder_name}/{rel}").into_bytes();
            let raw = std::fs::read(&path).map_err(|e| format!("读取文件失败：{e}"))?;
            let crc = crc32_ieee(&raw);
            let uncomp_size = raw.len() as u32;
            let (method, data): (u16, Vec<u8>) = if raw.len() >= 128 {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
                if enc.write_all(&raw).is_ok() {
                    if let Ok(comp) = enc.finish() {
                        if comp.len() < raw.len() {
                            (8, comp)
                        } else {
                            (0, raw)
                        }
                    } else {
                        (0, raw)
                    }
                } else {
                    (0, raw)
                }
            } else {
                (0, raw)
            };
            let comp_size = data.len() as u32;
            let offset = writer.stream_position().map_err(|e| e.to_string())? as u32;
            // Local file header (flag 0x0800 = UTF-8)
            let mut lfh = Vec::with_capacity(30 + entry_name.len());
            lfh.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
            lfh.extend_from_slice(&20u16.to_le_bytes()); // version needed
            lfh.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
            lfh.extend_from_slice(&method.to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes()); // mod time
            lfh.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
            lfh.extend_from_slice(&crc.to_le_bytes());
            lfh.extend_from_slice(&comp_size.to_le_bytes());
            lfh.extend_from_slice(&uncomp_size.to_le_bytes());
            lfh.extend_from_slice(&(entry_name.len() as u16).to_le_bytes());
            lfh.extend_from_slice(&0u16.to_le_bytes()); // extra len
            lfh.extend_from_slice(&entry_name);
            writer.write_all(&lfh).map_err(|e| e.to_string())?;
            writer.write_all(&data).map_err(|e| e.to_string())?;
            entries.push(EntryRec {
                name: entry_name,
                crc,
                comp_size,
                uncomp_size,
                offset,
                method,
            });
        }
    }

    if entries.is_empty() {
        let _ = std::fs::remove_file(&out_path);
        return Err("文件夹为空，没有可发送的文件".to_owned());
    }

    let cd_start = writer.seek(SeekFrom::Current(0)).map_err(|e| e.to_string())? as u32;
    for e in &entries {
        let mut cdh = Vec::with_capacity(46 + e.name.len());
        cdh.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        cdh.extend_from_slice(&20u16.to_le_bytes()); // made by
        cdh.extend_from_slice(&20u16.to_le_bytes()); // needed
        cdh.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        cdh.extend_from_slice(&e.method.to_le_bytes());
        cdh.extend_from_slice(&0u16.to_le_bytes());
        cdh.extend_from_slice(&0x5421u16.to_le_bytes());
        cdh.extend_from_slice(&e.crc.to_le_bytes());
        cdh.extend_from_slice(&e.comp_size.to_le_bytes());
        cdh.extend_from_slice(&e.uncomp_size.to_le_bytes());
        cdh.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        cdh.extend_from_slice(&0u16.to_le_bytes()); // extra len
        cdh.extend_from_slice(&0u16.to_le_bytes()); // comment len
        cdh.extend_from_slice(&0u16.to_le_bytes()); // disk start
        cdh.extend_from_slice(&0u16.to_le_bytes()); // int attrs
        cdh.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
        cdh.extend_from_slice(&e.offset.to_le_bytes());
        cdh.extend_from_slice(&e.name);
        writer.write_all(&cdh).map_err(|e| e.to_string())?;
    }
    let cd_end = writer.stream_position().map_err(|e| e.to_string())? as u32;
    let cd_size = cd_end.saturating_sub(cd_start);
    let count = entries.len() as u16;
    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&cd_start.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    writer.write_all(&eocd).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    Ok(out_path)
}

/// 通过原生 TCP HTTP/1.1 流式发送加密大文件（恒定 O(64 KiB) 内存占用）。
pub fn send_file_to_peer(
    peer: &TrustedPeer,
    local: &LocalIdentity,
    path: &Path,
    on_progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    let never = AtomicBool::new(false);
    send_file_to_peer_cancellable(peer, local, path, &never, on_progress)
}

/// 可随时取消的加密流式文件发送。
pub fn send_file_to_peer_cancellable(
    peer: &TrustedPeer,
    local: &LocalIdentity,
    path: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("传输已取消".to_owned());
    }
    let psk = peer.psk().ok_or_else(|| "配对密钥无效".to_owned())?;
    let mut file = File::open(path).map_err(|e| format!("无法打开文件：{e}"))?;
    let file_size = file.metadata().map_err(|e| e.to_string())?.len();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(sanitize_filename)
        .unwrap_or_else(|| "file.bin".to_owned());

    let meta = EncryptedFileMeta {
        name: file_name,
        size: file_size,
        from_name: local.name.clone(),
    };
    let meta_json = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
    let meta_nonce = random_bytes::<12>();
    let meta_ct = encrypt_aes_gcm(&psk, &meta_nonce, local.id.as_bytes(), &meta_json)?;
    let stream_nonce = random_bytes::<12>();

    // 预计算精确总 Content-Length，避免分块传输编码兼容性问题。
    let full_chunks = file_size / FILE_CHUNK_SIZE as u64;
    let rem = file_size % FILE_CHUNK_SIZE as u64;
    let tag_len = 16u64;
    let body_len = full_chunks * (4 + FILE_CHUNK_SIZE as u64 + tag_len)
        + if rem > 0 { 4 + rem + tag_len } else { 0 }
        + 4; // 末尾 0u32 结束标志

    let sock_addr: SocketAddr = peer
        .last_addr
        .parse()
        .map_err(|_| format!("无效的对端地址：{}", peer.last_addr))?;
    let mut stream = TcpStream::connect_timeout(&sock_addr, Duration::from_secs(5))
        .map_err(|e| format!("连接对端失败：{e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let header = format!(
        "POST /api/peer/file HTTP/1.1\r\n\
         Host: {}\r\n\
         X-Aura-Peer: {}\r\n\
         X-Aura-Meta-Nonce: {}\r\n\
         X-Aura-Meta: {}\r\n\
         X-Aura-Stream-Nonce: {}\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        peer.last_addr,
        local.id,
        B64.encode(meta_nonce),
        B64.encode(meta_ct),
        B64.encode(stream_nonce),
        body_len
    );
    stream
        .write_all(header.as_bytes())
        .map_err(|e| format!("发送请求头失败：{e}"))?;

    let mut raw_buf = vec![0u8; FILE_CHUNK_SIZE];
    let mut chunk_idx = 0u64;
    let mut sent = 0u64;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("传输已取消".to_owned());
        }
        let n = file.read(&mut raw_buf).map_err(|e| format!("读取文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        let nonce = chunk_nonce(&stream_nonce, chunk_idx);
        let mut aad = local.id.as_bytes().to_vec();
        aad.extend_from_slice(&chunk_idx.to_be_bytes());
        let ct = encrypt_aes_gcm(&psk, &nonce, &aad, &raw_buf[..n])?;
        stream
            .write_all(&(ct.len() as u32).to_be_bytes())
            .map_err(|e| format!("发送分块头失败：{e}"))?;
        stream
            .write_all(&ct)
            .map_err(|e| format!("发送分块数据失败：{e}"))?;
        chunk_idx += 1;
        sent += n as u64;
        on_progress(sent, file_size);
    }
    stream
        .write_all(&0u32.to_be_bytes())
        .map_err(|e| format!("发送结束标记失败：{e}"))?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("等待对端确认失败：{e}"))?;
    if status_line.contains(" 200 ") || status_line.contains(" 201 ") {
        Ok(())
    } else {
        Err(format!("对端拒绝接收：{}", status_line.trim()))
    }
}

fn percent_encode_query_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn guess_mime_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "rar" => "application/vnd.rar",
        "7z" => "application/x-7z-compressed",
        "txt" | "log" | "md" | "csv" => "text/plain",
        "json" => "application/json",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/octet-stream",
    }
}

struct ProgressCancelReader<'a, F: FnMut(u64, u64)> {
    inner: File,
    cancel: &'a AtomicBool,
    sent: &'a mut u64,
    total: u64,
    on_progress: &'a mut F,
}

impl<'a, F: FnMut(u64, u64)> Read for ProgressCancelReader<'a, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "传输已取消",
            ));
        }
        let n = self.inner.read(buf)?;
        if n > 0 {
            *self.sent = self.sent.saturating_add(n as u64);
            (self.on_progress)(*self.sent, self.total);
        }
        Ok(n)
    }
}

fn collect_localsend_entries(paths: &[PathBuf]) -> Result<Vec<(String, PathBuf, String, u64)>, String> {
    const MAX_FILES: usize = 4_000;
    let mut out = Vec::new();
    for raw_path in paths {
        if raw_path.is_file() {
            let meta = std::fs::metadata(raw_path).map_err(|e| format!("读取文件信息失败：{e}"))?;
            let fname = raw_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(sanitize_filename)
                .unwrap_or_else(|| "file.bin".to_owned());
            out.push((random_hex(6), raw_path.clone(), fname, meta.len()));
        } else if raw_path.is_dir() {
            let root_name = raw_path
                .file_name()
                .and_then(|n| n.to_str())
                .map(sanitize_filename)
                .unwrap_or_else(|| "folder".to_owned());
            let mut stack = vec![raw_path.clone()];
            while let Some(cur) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&cur) else {
                    continue;
                };
                for item in rd.flatten() {
                    let p = item.path();
                    let Ok(meta) = std::fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                    if meta.is_dir() {
                        stack.push(p);
                        continue;
                    }
                    if !meta.is_file() {
                        continue;
                    }
                    if out.len() >= MAX_FILES {
                        return Err("文件夹包含超过 4000 个文件，请先手动压缩".to_owned());
                    }
                    let rel = p.strip_prefix(raw_path).unwrap_or(&p);
                    let mut segs = vec![root_name.clone()];
                    for comp in rel.components() {
                        if let std::path::Component::Normal(os_s) = comp {
                            segs.push(sanitize_filename(&os_s.to_string_lossy()));
                        }
                    }
                    out.push((random_hex(6), p, segs.join("/"), meta.len()));
                }
            }
        }
    }
    if out.is_empty() {
        return Err("没有可发送的文件".to_owned());
    }
    Ok(out)
}

/// 按官方 LocalSend v2 协议向对端设备发送文件/文件夹（兼容 HTTP 与自签名 HTTPS，支持进度回调与取消）。
pub fn send_files_to_localsend_peer_cancellable(
    peer: &OnlinePeer,
    local: &LocalIdentity,
    paths: &[PathBuf],
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<usize, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("传输已取消".to_owned());
    }
    let entries = collect_localsend_entries(paths)?;
    let total_size: u64 = entries.iter().map(|(_, _, _, sz)| *sz).sum();
    let scheme = peer.localsend_scheme();
    let base = format!("{scheme}://{}", peer.addr);

    let mut files_map = serde_json::Map::new();
    let mut by_id: HashMap<String, (PathBuf, String, u64)> = HashMap::new();
    for (fid, path, fname, size) in &entries {
        files_map.insert(
            fid.clone(),
            serde_json::json!({
                "id": fid,
                "fileName": fname,
                "size": size,
                "fileType": guess_mime_type(path),
            }),
        );
        by_id.insert(fid.clone(), (path.clone(), fname.clone(), *size));
    }

    let prep_body = serde_json::json!({
        "info": build_localsend_announcement(local, false),
        "files": files_map,
    });
    let prep_url = format!("{base}/api/localsend/v2/prepare-upload");
    let prep_resp = lan_localsend_agent(Duration::from_secs(60))
        .post(&prep_url)
        .set("Content-Type", "application/json; charset=utf-8")
        .send_string(&prep_body.to_string())
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "对方 LocalSend 需要 PIN 码".to_owned(),
            ureq::Error::Status(403, _) => "对方 LocalSend 拒绝了接收".to_owned(),
            ureq::Error::Status(409, _) => "对方 LocalSend 正在传输其他任务".to_owned(),
            other => format!("连接 LocalSend 失败：{other}"),
        })?;
    if prep_resp.status() == 204 {
        return Ok(entries.len());
    }
    let resp_text = prep_resp
        .into_string()
        .map_err(|e| format!("读取 LocalSend 响应失败：{e}"))?;
    let resp_json: serde_json::Value =
        serde_json::from_str(&resp_text).map_err(|e| format!("LocalSend 响应格式无效：{e}"))?;
    let session_id = resp_json
        .get("sessionId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "LocalSend 未返回 sessionId".to_owned())?
        .to_owned();
    let tokens_obj = resp_json
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "LocalSend 未返回文件上传令牌".to_owned())?;

    let enc_sid = percent_encode_query_param(&session_id);
    let cancel_remote = || {
        let cu = format!("{base}/api/localsend/v2/cancel?sessionId={enc_sid}");
        let _ = lan_localsend_agent(Duration::from_secs(4)).post(&cu).call();
    };

    let upload_agent = lan_localsend_agent(Duration::from_secs(120));
    let mut sent_total = 0u64;
    let mut uploaded = 0usize;
    for (fid, tok_val) in tokens_obj {
        let Some(token) = tok_val.as_str() else {
            continue;
        };
        let Some((path, _fname, file_size)) = by_id.get(fid) else {
            continue;
        };
        if cancel.load(Ordering::Acquire) {
            cancel_remote();
            return Err("传输已取消".to_owned());
        }
        let file = File::open(path).map_err(|e| {
            cancel_remote();
            format!("无法打开文件：{e}")
        })?;
        let up_url = format!(
            "{base}/api/localsend/v2/upload?sessionId={enc_sid}&fileId={}&token={}",
            percent_encode_query_param(fid),
            percent_encode_query_param(token),
        );
        let reader = ProgressCancelReader {
            inner: file,
            cancel,
            sent: &mut sent_total,
            total: total_size,
            on_progress: &mut on_progress,
        };
        let res = upload_agent
            .post(&up_url)
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &file_size.to_string())
            .send(reader);
        if let Err(e) = res {
            cancel_remote();
            if cancel.load(Ordering::Acquire) {
                return Err("传输已取消".to_owned());
            }
            return Err(format!("LocalSend 上传失败：{e}"));
        }
        uploaded += 1;
    }
    Ok(uploaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn lan_ip_filter_rejects_clash_fake_ip_and_prioritizes_private_lan() {
        assert!(!is_usable_lan_ipv4("198.18.0.1".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("198.19.255.254".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("169.254.1.2".parse().unwrap()));
        assert!(!is_usable_lan_ipv4("127.0.0.1".parse().unwrap()));
        assert!(is_usable_lan_ipv4("192.168.1.23".parse().unwrap()));

        let res = sort_and_filter_lan_ipv4s(vec![
            "198.18.0.1".parse().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "10.0.0.5".parse().unwrap(),
            "192.168.1.23".parse().unwrap(),
            "169.254.1.2".parse().unwrap(),
        ]);
        assert_eq!(res, vec!["192.168.1.23", "10.0.0.5", "172.16.0.2"]);
    }

    #[test]
    fn lan_interface_ranking_prefers_physical_wlan_over_hotspot_and_tun() {
        let mk = |ip: &str, prefix: u8, if_type: u32, alias: &str, desc: &str, gw: bool| {
            let ip: std::net::Ipv4Addr = ip.parse().unwrap();
            let mask = prefix_len_to_mask(prefix);
            let (is_virtual, is_hotspot, is_usb_tether, score) =
                score_lan_interface(ip, if_type, alias, desc, gw);
            LanInterface {
                ip,
                mask,
                broadcast: compute_broadcast(ip, mask),
                alias: alias.to_owned(),
                has_gateway: gw,
                is_virtual,
                is_hotspot,
                is_usb_tether,
                score,
            }
        };
        let ranked = rank_lan_interfaces(vec![
            mk("198.18.0.1", 30, 53, "Mihomo", "Mihomo Tunnel", true),
            mk(
                "192.168.137.1",
                24,
                71,
                "本地连接* 10",
                "Microsoft Wi-Fi Direct Virtual Adapter #2",
                false,
            ),
            mk("10.133.236.41", 24, 71, "WLAN", "Intel(R) Wi-Fi 6 AX201", true),
        ]);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].ip, std::net::Ipv4Addr::new(10, 133, 236, 41));
        assert_eq!(ranked[0].broadcast, std::net::Ipv4Addr::new(10, 133, 236, 255));
        assert!(!ranked[0].is_virtual && !ranked[0].is_hotspot && !ranked[0].is_usb_tether);
        assert!(ranked[1].is_hotspot);
        let usb_ranked = rank_lan_interfaces(vec![
            mk(
                "192.168.137.1",
                24,
                71,
                "本地连接* 10",
                "Microsoft Wi-Fi Direct Virtual Adapter #2",
                false,
            ),
            mk(
                "10.194.230.15",
                24,
                243,
                "以太网 3",
                "Remote NDIS based Internet Sharing Device",
                true,
            ),
            mk(
                "192.168.42.88",
                24,
                6,
                "以太网 4",
                "USB NCM Host Device",
                false,
            ),
            mk(
                "172.20.10.4",
                28,
                53,
                "Android USB",
                "Android USB Ethernet/RNDIS",
                true,
            ),
        ]);
        assert_eq!(usb_ranked.len(), 4);
        assert!(usb_ranked[0].is_usb_tether && !usb_ranked[0].is_virtual);
        assert!(usb_ranked[1].is_usb_tether && !usb_ranked[1].is_virtual);
        assert!(usb_ranked[2].is_usb_tether && !usb_ranked[2].is_virtual);
        assert!(usb_ranked[3].is_hotspot);
        assert!(usb_ranked[0].display_label().contains("USB 共享"));
        assert_eq!(prefix_len_to_mask(24), std::net::Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(
            compute_broadcast(
                std::net::Ipv4Addr::new(10, 133, 236, 41),
                std::net::Ipv4Addr::new(255, 255, 255, 0)
            ),
            std::net::Ipv4Addr::new(10, 133, 236, 255)
        );
    }

    #[test]
    fn aes_gcm_and_chunk_stream_roundtrip_and_tamper_rejection() {
        let salt = random_bytes::<16>();
        let k1 = derive_pair_key("123456", &salt, "peer-b", "peer-a");
        let k2 = derive_pair_key("123456", &salt, "peer-a", "peer-b");
        assert_eq!(k1, k2, "canonical sorted IDs must yield identical shared keys");

        let nonce = random_bytes::<12>();
        let ct = encrypt_aes_gcm(&k1, &nonce, b"aad", b"hello auraisle").unwrap();
        let pt = decrypt_aes_gcm(&k2, &nonce, b"aad", &ct).unwrap();
        assert_eq!(pt, b"hello auraisle");

        let mut tampered = ct.clone();
        tampered[0] ^= 0xFF;
        assert!(decrypt_aes_gcm(&k2, &nonce, b"aad", &tampered).is_err());

        // Stream multi-chunk roundtrip
        let original: Vec<u8> = (0..(FILE_CHUNK_SIZE * 2 + 123)).map(|i| (i % 251) as u8).collect();
        let base_nonce = random_bytes::<12>();
        let mut wire = Vec::new();
        for (idx, chunk) in original.chunks(FILE_CHUNK_SIZE).enumerate() {
            let mut aad = b"sender".to_vec();
            aad.extend_from_slice(&(idx as u64).to_be_bytes());
            let c = encrypt_aes_gcm(&k1, &chunk_nonce(&base_nonce, idx as u64), &aad, chunk).unwrap();
            wire.extend_from_slice(&(c.len() as u32).to_be_bytes());
            wire.extend_from_slice(&c);
        }
        wire.extend_from_slice(&0u32.to_be_bytes());

        let mut decoded = Vec::new();
        let mut progress_max = 0u64;
        let total = decrypt_chunk_stream(
            &k2,
            &base_nonce,
            b"sender",
            &mut Cursor::new(&wire),
            &mut decoded,
            |n| progress_max = n,
        )
        .unwrap();
        assert_eq!(total as usize, original.len());
        assert_eq!(progress_max as usize, original.len());
        assert_eq!(decoded, original);
    }

    #[test]
    fn sanitize_filename_and_unique_dest_protect_paths() {
        assert_eq!(sanitize_filename("../../evil/secret.txt"), "secret.txt");
        assert_eq!(sanitize_filename(r"C:\foo\bar\CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename(".."), "received_file.bin");
        assert_eq!(sanitize_filename("a<b>c:d\"e|f?g*h.png"), "abcdefgh.png");
        let dir = std::env::temp_dir().join(format!("auraisle-lan-fn-{}", random_hex(4)));
        let _ = std::fs::create_dir_all(&dir);
        let p0 = unique_dest_path(&dir, "note.txt");
        std::fs::write(&p0, b"1").unwrap();
        let p1 = unique_dest_path(&dir, "note.txt");
        std::fs::write(&p1, b"2").unwrap();
        let p2 = unique_dest_path(&dir, "note.txt");
        assert_eq!(p0.file_name().unwrap().to_str().unwrap(), "note.txt");
        assert_eq!(p1.file_name().unwrap().to_str().unwrap(), "note (1).txt");
        assert_eq!(p2.file_name().unwrap().to_str().unwrap(), "note (2).txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_folder_to_temp_zip_produces_valid_utf8_archive() {
        let dir = std::env::temp_dir().join(format!("auraisle-zip-src-{}", random_hex(4)));
        let sub = dir.join("资料子目录");
        let _ = std::fs::create_dir_all(&sub);
        std::fs::write(dir.join("hello.txt"), b"hello world").unwrap();
        std::fs::write(sub.join("笔记.txt"), "灵屿测试内容".repeat(40).as_bytes()).unwrap();
        let zip_path = pack_folder_to_temp_zip(&dir).unwrap();
        let raw = std::fs::read(&zip_path).unwrap();
        assert!(raw.starts_with(&[0x50, 0x4B, 0x03, 0x04]));
        assert!(raw.windows(4).any(|w| w == [0x50, 0x4B, 0x01, 0x02]));
        assert!(raw.windows(4).any(|w| w == [0x50, 0x4B, 0x05, 0x06]));
        let _ = std::fs::remove_file(&zip_path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovery_probe_packet_detection_works() {
        assert_eq!(parse_discovery_probe(br#"{"v":1,"probe":true}"#), Some(None));
        assert_eq!(parse_discovery_probe(br#"{"probe":true}"#), Some(None));
        assert_eq!(
            parse_discovery_probe(br#"{"v":1,"announcement":true,"http_port":45824}"#),
            Some(Some(45824))
        );
        assert_eq!(
            parse_discovery_probe(br#"{"alias":"Phone","version":"2.0","announce":true,"port":53317}"#),
            Some(Some(53317))
        );
        assert_eq!(parse_discovery_probe(br#"{"announcement":true,"port":80}"#), Some(None));
        assert!(!is_discovery_probe_packet(br#"{"v":99,"probe":true}"#));
        assert!(!is_discovery_probe_packet(br#"{"v":1,"probe":false}"#));
        assert!(!is_discovery_probe_packet(br#"{"v":1,"id":"abc","http_port":45822}"#));
        assert!(!is_discovery_probe_packet(b"not json"));

        let remote_ip: IpAddr = "192.168.1.50".parse().unwrap();
        let peer_json = br#"{"alias":"Office-PC","version":"2.1","deviceModel":"AuraIsle","deviceType":"desktop","fingerprint":"pc-2","port":45822,"protocol":"http","announce":true}"#;
        let peer = parse_localsend_peer(peer_json, remote_ip, "pc-1").unwrap();
        assert_eq!(peer.id, "pc-2");
        assert_eq!(peer.name, "Office-PC");
        assert_eq!(peer.addr, "192.168.1.50:45822");
        assert_eq!(peer.protocol, PeerProtocol::AuraIsle);
        assert!(!peer.is_localsend());
        assert!(parse_localsend_peer(peer_json, remote_ip, "pc-2").is_none());

        let mobile_https = br#"{"alias":"Nice Orange","version":"2.1","deviceModel":"Find X8","deviceType":"mobile","fingerprint":"mob-1","port":53317,"protocol":"https","announce":true}"#;
        let ls_https = parse_localsend_peer(mobile_https, remote_ip, "pc-1").unwrap();
        assert_eq!(ls_https.id, "mob-1");
        assert_eq!(ls_https.name, "Nice Orange");
        assert_eq!(ls_https.protocol, PeerProtocol::LocalSendHttps);
        assert!(ls_https.is_localsend());
        assert_eq!(ls_https.localsend_scheme(), "https");

        let desktop_http = br#"{"alias":"MacMini","version":"2.0","deviceType":"desktop","fingerprint":"mac-1","port":53317,"protocol":"http","announce":false}"#;
        let ls_http = parse_localsend_peer(desktop_http, remote_ip, "pc-1").unwrap();
        assert_eq!(ls_http.protocol, PeerProtocol::LocalSendHttp);
        assert_eq!(ls_http.localsend_scheme(), "http");
        assert_eq!(ls_http.os, "电脑");

        let companion_probe = br#"{"alias":"Phone","version":"2.0","deviceModel":"Phone","deviceType":"mobile","fingerprint":"cmp-1","port":53317,"protocol":"http","announce":true,"v":1,"probe":true}"#;
        assert!(parse_localsend_peer(companion_probe, remote_ip, "pc-1").is_none());

        // 本机多网卡 IP 必须被过滤，避免官方 LocalSend 同机运行形成幽灵节点或回调风暴
        let own_ip: std::net::Ipv4Addr = "192.168.1.50".parse().unwrap();
        assert!(is_local_host_ip(remote_ip, &[own_ip]));
        assert!(is_local_host_ip("127.0.0.1".parse().unwrap(), &[]));
        assert!(parse_localsend_peer_with_locals(desktop_http, remote_ip, "pc-1", &[own_ip]).is_none());

        let id = LocalIdentity {
            id: "pc-1".to_owned(),
            name: "Desk".to_owned(),
            os: "Windows".to_owned(),
            http_port: 45822,
        };
        let ann = build_localsend_announcement_with_alias(&id, true, "Desk (灵屿)");
        assert_eq!(ann.get("alias").and_then(|v| v.as_str()), Some("Desk (灵屿)"));
        assert_eq!(ann.get("port").and_then(|v| v.as_u64()), Some(45822));
    }

    #[test]
    fn compress_clipboard_image_keeps_small_and_shrinks_large() {
        let small = vec![1u8; 512];
        assert_eq!(compress_clipboard_image_if_needed(&small).len(), 512);
        let mut tiny_png = Vec::new();
        image::RgbaImage::from_pixel(32, 32, image::Rgba([20, 120, 240, 255]))
            .write_to(&mut std::io::Cursor::new(&mut tiny_png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(compress_clipboard_image_if_needed(&tiny_png).len(), tiny_png.len());

        let mut img = image::RgbaImage::new(1200, 900);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x ^ y) % 256) as u8, 255]);
        }
        let rgba_raw = img.as_raw().clone();
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let out = compress_clipboard_image_if_needed(&png);
        assert!(out.starts_with(&[0xFF, 0xD8]));
        assert!(out.len() < png.len());

        let direct_jpeg = encode_rgba_for_clipboard_sync(1200, 900, rgba_raw).unwrap();
        assert!(direct_jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(direct_jpeg.len() < png.len());
    }
}
