//! 纯 Rust 多线程 HTTP/1.1 + SSE 局域网服务端（支持手机 PWA、快捷指令 API、PC↔PC 加密互传）。

use super::protocol::{
    build_localsend_announcement, compute_pair_verify, compute_pin_proof, constant_time_eq,
    decrypt_aes_gcm, decrypt_chunk_stream, decrypt_mobile_payload, derive_mobile_e2ee_key,
    derive_pair_key, encrypt_mobile_payload, hex_encode, random_bytes,
    random_hex, read_encrypted_chunk, sanitize_filename, unique_dest_path, verify_peer_audio_sig,
    write_encrypted_chunk, EncryptedClipMeta,
    EncryptedFileMeta, PairRequestBody, PairResponseBody, TrustedPeer, FILE_CHUNK_SIZE,
    LOCALSEND_PORT, MAX_CLIP_IMAGE_BYTES, MAX_CLIP_TEXT_BYTES, PROTO_VERSION,
};
use super::{LanEvent, LanRuntime, LocalSendFileSpec, LocalSendSession};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MOBILE_HTML: &str = include_str!("mobile_ui.html");
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_JSON_BODY: usize = 128 * 1024;

struct ParsedRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    content_length: u64,
    is_chunked: bool,
    expects_continue: bool,
}

/// 若主端口非 53317，尽最大努力额外监听官方 LocalSend 标准 TCP 端口 53317（已被占用则静默跳过）。
pub fn start_secondary_localsend_listener(rt: Arc<LanRuntime>, stop: Arc<AtomicBool>) -> Option<u16> {
    let listener = TcpListener::bind(("0.0.0.0", LOCALSEND_PORT)).ok()?;
    let actual = listener.local_addr().ok()?.port();
    listener.set_nonblocking(true).ok()?;
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-lsv2-http".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, addr)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_nodelay(true);
                        let rt_conn = Arc::clone(&rt);
                        let stop_conn = Arc::clone(&stop);
                        let _ = std::thread::Builder::new()
                            .name("auralsle-lsv2-req".into())
                            .spawn(move || {
                                handle_connection(stream, addr.ip(), rt_conn, stop_conn);
                            });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(80));
                    }
                }
            }
        });
    Some(actual)
}

pub fn start_server(
    rt: Arc<LanRuntime>,
    stop: Arc<AtomicBool>,
    bind: (&str, u16),
) -> Result<u16, String> {
    let listener = if bind.1 == 0 {
        TcpListener::bind(bind).map_err(|e| format!("绑定端口失败：{e}"))?
    } else {
        let mut bound = None;
        for port in bind.1..bind.1.saturating_add(20) {
            if let Ok(l) = TcpListener::bind((bind.0, port)) {
                bound = Some(l);
                break;
            }
        }
        bound.ok_or_else(|| format!("无法绑定局域网端口 {}..{}", bind.1, bind.1 + 19))?
    };
    let actual_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("设置非阻塞监听失败：{e}"))?;

    let _ = std::thread::Builder::new()
        .name("auralsle-lan-http".into())
        .spawn(move || {
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, addr)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_nodelay(true);
                        let rt_conn = Arc::clone(&rt);
                        let stop_conn = Arc::clone(&stop);
                        let _ = std::thread::Builder::new()
                            .name("auralsle-lan-req".into())
                            .spawn(move || {
                                handle_connection(stream, addr.ip(), rt_conn, stop_conn);
                            });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(80));
                    }
                }
            }
        });

    Ok(actual_port)
}

fn read_request_head(reader: &mut BufReader<TcpStream>) -> Result<Option<ParsedRequest>, String> {
    let mut lines = Vec::new();
    let mut total_bytes = 0usize;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("读取请求头失败：{e}"))?;
        if n == 0 {
            if lines.is_empty() {
                return Ok(None);
            }
            break;
        }
        total_bytes += n;
        if total_bytes > MAX_HEADER_BYTES {
            return Err("请求头过大".to_owned());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        lines.push(trimmed.to_owned());
    }
    if lines.is_empty() {
        return Ok(None);
    }
    let mut parts = lines[0].split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let (path, raw_query) = target.split_once('?').unwrap_or((target, ""));
    let query: HashMap<String, String> = url::form_urlencoded::parse(raw_query.as_bytes())
        .into_owned()
        .collect();

    let mut headers = HashMap::new();
    for hline in &lines[1..] {
        if let Some((k, v)) = hline.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let expects_continue = headers
        .get("expect")
        .is_some_and(|v| v.to_ascii_lowercase().contains("100-continue"));

    Ok(Some(ParsedRequest {
        method,
        path: path.to_owned(),
        query,
        headers,
        content_length,
        is_chunked,
        expects_continue,
    }))
}

fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_json(stream: &mut TcpStream, status: &str, val: serde_json::Value) {
    let bytes = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &bytes);
}

fn percent_encode_utf8(s: &str) -> String {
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

fn device_fp(rt: &LanRuntime) -> String {
    rt.cfg
        .lock()
        .map(|c| c.device_fingerprint.clone())
        .unwrap_or_default()
}

fn read_mobile_body(
    reader: &mut BufReader<TcpStream>,
    req: &ParsedRequest,
    max: usize,
    token: Option<&str>,
) -> Result<Vec<u8>, String> {
    let is_enc = req
        .headers
        .get("x-aura-enc")
        .map(|s| s.as_str())
        == Some("aes-256-gcm-v1");
    let raw = read_bounded_body(reader, req.content_length, if is_enc { max + 64 } else { max })?;
    if !is_enc {
        return Ok(raw);
    }
    let tok = token.ok_or_else(|| "missing_token".to_owned())?;
    let nonce_b64 = req
        .headers
        .get("x-aura-nonce")
        .map(String::as_str)
        .ok_or_else(|| "missing_nonce".to_owned())?;
    decrypt_mobile_payload(tok, nonce_b64, req.path.as_bytes(), &raw)
}

fn write_mobile_response(
    stream: &mut TcpStream,
    req: &ParsedRequest,
    token: Option<&str>,
    fp: &str,
    status: &str,
    content_type: &str,
    body: &[u8],
) {
    let wants_enc = req
        .headers
        .get("x-aura-accept-enc")
        .map(|s| s.as_str())
        == Some("aes-256-gcm-v1");
    if wants_enc {
        if let Some(tok) = token {
            if let Ok((nonce_b64, ct)) = encrypt_mobile_payload(tok, req.path.as_bytes(), body) {
                let head = format!(
                    "HTTP/1.1 {status}\r\n\
                     Content-Type: application/octet-stream\r\n\
                     X-Aura-Enc: aes-256-gcm-v1\r\n\
                     X-Aura-Nonce: {nonce_b64}\r\n\
                     X-Aura-Inner-Type: {content_type}\r\n\
                     X-Aura-Fingerprint: {fp}\r\n\
                     Content-Length: {}\r\n\
                     Cache-Control: no-store\r\n\
                     Connection: close\r\n\r\n",
                    ct.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&ct);
                let _ = stream.flush();
                return;
            }
        }
    }
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         X-Aura-Fingerprint: {fp}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_mobile_json(
    stream: &mut TcpStream,
    req: &ParsedRequest,
    token: Option<&str>,
    fp: &str,
    status: &str,
    val: serde_json::Value,
) {
    let bytes = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    write_mobile_response(stream, req, token, fp, status, "application/json; charset=utf-8", &bytes);
}

fn client_key_for_req(req: &ParsedRequest, remote_ip: IpAddr) -> String {
    if let Some(tok) = extract_token(req) {
        let h = super::protocol::sha256_hex(tok.as_bytes());
        format!("t_{}", &h[..12])
    } else {
        format!("ip_{remote_ip}")
    }
}

fn req_device_name(req: &ParsedRequest, rt: &LanRuntime, client_key: &str, fallback: &str) -> String {
    if let Some(hdr) = req.headers.get("x-aura-device-name") {
        let clean: String = hdr.trim().chars().take(48).collect();
        if !clean.is_empty() {
            return clean;
        }
    }
    if let Ok(map) = rt.connected_mobiles.lock() {
        if let Some(info) = map.get(client_key) {
            if !info.device_name.is_empty() {
                return info.device_name.clone();
            }
        }
    }
    fallback.to_owned()
}

fn verify_peer_audio_request(req: &ParsedRequest, remote_ip: std::net::IpAddr, rt: &LanRuntime) -> Option<TrustedPeer> {
    let peer_id = req.headers.get("x-aura-peer")?;
    let nonce_b64 = req.headers.get("x-aura-auth-nonce")?;
    let sig_b64 = req.headers.get("x-aura-auth-sig")?;
    if nonce_b64.trim().is_empty() || sig_b64.trim().is_empty() {
        return None;
    }
    let peer = rt
        .cfg
        .lock()
        .ok()
        .and_then(|c| c.trusted_peers.iter().find(|p| p.id == *peer_id).cloned())?;
    let psk = peer.psk()?;
    if verify_peer_audio_sig(&psk, peer_id, nonce_b64, sig_b64) {
        super::refresh_trusted_peer_ip(&peer.id, &remote_ip.to_string());
        Some(peer)
    } else {
        None
    }
}

fn serve_audio_stream(
    mut writer: TcpStream,
    req: &ParsedRequest,
    rt: &Arc<LanRuntime>,
    listener_name: String,
    kind: &str,
    ip: String,
    enc_key: Option<[u8; 32]>,
    aad_prefix: &'static [u8],
    fp: &str,
    stop: &Arc<AtomicBool>,
) {
    let codec = req
        .query
        .get("codec")
        .and_then(|s| super::audio_sync::parse_codec_str(s))
        .unwrap_or_else(|| rt.audio_hub.default_codec.load(Ordering::Acquire));
    let handle = match rt.audio_hub.subscribe(listener_name, kind, ip, codec) {
        Ok(h) => h,
        Err(msg) => {
            let status = if rt.audio_hub.is_enabled() {
                "429 Too Many Requests"
            } else {
                "403 Forbidden"
            };
            write_json(&mut writer, status, serde_json::json!({ "error": msg }));
            return;
        }
    };
    let _ = writer.set_nodelay(true);
    let _ = writer.set_write_timeout(Some(Duration::from_secs(4)));

    let wants_enc = enc_key.is_some()
        && (kind == "pc"
            || req.headers.get("x-aura-accept-enc").map(String::as_str)
                == Some("aes-256-gcm-chunked-v1"));
    let enc_ctx = if wants_enc {
        let key = enc_key.unwrap();
        let base_nonce = random_bytes::<12>();
        let codec_str = super::audio_sync::codec_name(codec);
        let head = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: application/octet-stream\r\n\
             X-Aura-Enc: aes-256-gcm-chunked-v1\r\n\
             X-Aura-Nonce: {}\r\n\
             X-Aura-Stream: frames-v1\r\n\
             X-Aura-Audio-Codec: {codec_str}\r\n\
             X-Aura-Audio-Rate: {}\r\n\
             X-Aura-Fingerprint: {fp}\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n",
            B64.encode(base_nonce),
            super::audio_sync::SAMPLE_RATE
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
            return;
        }
        Some((key, base_nonce))
    } else {
        let codec_str = super::audio_sync::codec_name(codec);
        let head = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: application/octet-stream\r\n\
             X-Aura-Stream: frames-v1\r\n\
             X-Aura-Audio-Codec: {codec_str}\r\n\
             X-Aura-Audio-Rate: {}\r\n\
             X-Aura-Fingerprint: {fp}\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n",
            super::audio_sync::SAMPLE_RATE
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
            return;
        }
        None
    };

    let mut chunk_idx = 0u64;
    loop {
        if stop.load(Ordering::Acquire) || handle.is_kicked() {
            break;
        }
        let payload = match handle.recv_bytes(Duration::from_secs(2)) {
            Some(pkt) => pkt,
            None => {
                if stop.load(Ordering::Acquire) || handle.is_kicked() {
                    break;
                }
                vec![0u8] // 1 字节保活心跳
            }
        };
        let ok = if let Some((ref key, ref base_nonce)) = enc_ctx {
            let res = write_encrypted_chunk(
                key,
                base_nonce,
                chunk_idx,
                aad_prefix,
                &payload,
                &mut writer,
            )
            .is_ok()
                && writer.flush().is_ok();
            chunk_idx += 1;
            res
        } else {
            let len_be = (payload.len() as u32).to_be_bytes();
            writer.write_all(&len_be).is_ok()
                && writer.write_all(&payload).is_ok()
                && writer.flush().is_ok()
        };
        if !ok {
            break;
        }
    }
}

struct UplinkGuard {
    hub: Arc<super::audio_sync::AudioHub>,
    token: Arc<AtomicBool>,
}

impl Drop for UplinkGuard {
    fn drop(&mut self) {
        self.hub.end_uplink(&self.token);
    }
}

fn serve_mobile_audio_uplink(
    mut reader: BufReader<TcpStream>,
    mut writer: TcpStream,
    req: &ParsedRequest,
    remote_ip: IpAddr,
    rt: &Arc<LanRuntime>,
    token: Option<&str>,
    fp: &str,
    stop: &Arc<AtomicBool>,
) {
    let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(6)));
    let client_key = client_key_for_req(req, remote_ip);
    let from_name = req_device_name(req, rt, &client_key, "手机");
    let enc_ctx = if req.headers.get("x-aura-enc").map(String::as_str) == Some("aes-256-gcm-chunked-v1") {
        let Some(tok) = token else {
            write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
            return;
        };
        let nonce_opt: Option<[u8; 12]> = req
            .headers
            .get("x-aura-nonce")
            .and_then(|v| B64.decode(v.trim()).ok())
            .and_then(|b| b.try_into().ok());
        let Some(base_nonce) = nonce_opt else {
            write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_nonce" }));
            return;
        };
        Some((derive_mobile_e2ee_key(tok), base_nonce))
    } else {
        None
    };

    let uplink_tok = rt.audio_hub.prepare_tcp_uplink(&from_name, &remote_ip.to_string());
    let _guard = UplinkGuard {
        hub: Arc::clone(&rt.audio_hub),
        token: Arc::clone(&uplink_tok),
    };

    let mut dec_f32 = Vec::with_capacity(super::audio_sync::FRAME_I16_COUNT);
    let max_chunk = super::audio_sync::PCM_F32_FRAME_BYTES + super::audio_sync::HEADER_BYTES + 128;
    let mut chunk_idx = 0u64;
    let mut frames_ok = 0u64;
    let mut frames_sec = 0u32;
    let mut stat_at = Instant::now();
    super::audio_sync::diag_log(format!("TCP_UPLINK_START from={from_name} ip={remote_ip} enc={}", enc_ctx.is_some()));

    while !stop.load(Ordering::Acquire) && !uplink_tok.load(Ordering::Acquire) {
        let plain_opt = if let Some((ref key, ref base_nonce)) = enc_ctx {
            match read_encrypted_chunk(
                key,
                base_nonce,
                chunk_idx,
                b"audio-uplink",
                &mut reader,
                max_chunk,
            ) {
                Ok(v) => v,
                Err(_) => break,
            }
        } else {
            let mut lb = [0u8; 4];
            match reader.read_exact(&mut lb) {
                Ok(()) => {}
                Err(_) => break,
            }
            let len = u32::from_be_bytes(lb) as usize;
            if len == 0 {
                None
            } else if len > max_chunk {
                break;
            } else {
                let mut buf = vec![0u8; len];
                if reader.read_exact(&mut buf).is_err() {
                    break;
                }
                Some(buf)
            }
        };
        let Some(plain) = plain_opt else {
            break;
        };
        chunk_idx += 1;
        if plain.len() == 1 && plain[0] == 0 {
            continue;
        }
        let Ok((hdr, payload)) = super::audio_sync::unpack_audio_frame(&plain) else {
            continue;
        };
        let is_silent = (hdr.flags & super::audio_sync::FLAG_SILENT) != 0;
        if is_silent {
            dec_f32.clear();
            dec_f32.resize(super::audio_sync::FRAME_I16_COUNT, 0.0);
        } else if super::audio_sync::decode_payload_to_f32(hdr.codec, payload, &mut dec_f32).is_err() {
            continue;
        }
        frames_ok += 1;
        frames_sec += 1;
        // 统一推入 uplink_ring + 独立 WASAPI 播放线程，避免 TCP 读线程阻塞并防止双线程抢占输出设备
        rt.audio_hub.push_uplink_f32(hdr.seq, &dec_f32, is_silent);
        if stat_at.elapsed() >= Duration::from_secs(1) {
            super::audio_sync::diag_log(format!("[TCP_UPLINK] from={from_name} fps={frames_sec}"));
            frames_sec = 0;
            stat_at = Instant::now();
        }
    }
    super::audio_sync::diag_log(format!("TCP_UPLINK_END from={from_name} total_frames={frames_ok}"));

    write_mobile_json(
        &mut writer,
        req,
        token,
        fp,
        "200 OK",
        serde_json::json!({ "ok": true, "frames": frames_ok }),
    );
}

fn serve_screen_stream(
    mut writer: TcpStream,
    req: &ParsedRequest,
    token: Option<&str>,
    fp: &str,
) {
    let Some(_guard) = super::screen_stream::StreamGuard::try_acquire() else {
        write_json(
            &mut writer,
            "429 Too Many Requests",
            serde_json::json!({ "error": "too_many_streams" }),
        );
        return;
    };
    super::screen_stream::lower_current_thread_priority();
    let max_w = req
        .query
        .get("max_w")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1920)
        .clamp(320, 2560);
    let fps = req
        .query
        .get("fps")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(60)
        .clamp(4, 60);
    let quality = req
        .query
        .get("q")
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or(82)
        .clamp(45, 92);
    let bitrate = req
        .query
        .get("bitrate")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(8_000_000)
        .clamp(1_500_000, 20_000_000);
    let want_h264 = req
        .query
        .get("codec")
        .map(|s| s.eq_ignore_ascii_case("h264"))
        .unwrap_or(false);
    let monitor_idx = req
        .query
        .get("monitor")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        .min(15);

    let _ = writer.set_nodelay(true);
    let _ = writer.set_write_timeout(Some(Duration::from_secs(6)));

    let mut capturer = match super::screen_stream::RemoteCapturer::new_for_monitor(monitor_idx) {
        Ok(c) => c,
        Err(msg) => {
            write_json(
                &mut writer,
                "500 Internal Server Error",
                serde_json::json!({ "error": msg }),
            );
            return;
        }
    };

    // 若客户端请求 H.264，先尝试抓首帧并初始化硬件 MFT；失败则无感回退高清 JPEG
    let mut use_h264 = false;
    let mut first_h264_ready = false;
    if want_h264 {
        for _ in 0..8 {
            match capturer.next_h264_frame(max_w, fps, bitrate, 30, true) {
                Ok(super::screen_stream::CaptureOutcome::Frame(_)) => {
                    use_h264 = true;
                    first_h264_ready = true;
                    break;
                }
                Ok(super::screen_stream::CaptureOutcome::Unchanged) => {
                    std::thread::sleep(Duration::from_millis(12));
                }
                Ok(super::screen_stream::CaptureOutcome::FallbackNeeded) | Err(_) => {
                    use_h264 = false;
                    break;
                }
            }
        }
    }

    let video_codec = if use_h264 { "h264" } else { "jpeg" };
    let (init_w, init_h) = capturer.active_dimensions();

    let wants_enc = req
        .headers
        .get("x-aura-accept-enc")
        .map(|s| s.as_str())
        == Some("aes-256-gcm-chunked-v1")
        && token.is_some();
    let wants_frames = use_h264
        || req
            .headers
            .get("x-aura-stream")
            .map(|s| s.as_str())
            == Some("frames-v1");

    let enc_ctx = if wants_enc {
        let tok = token.unwrap();
        let base_nonce = random_bytes::<12>();
        let key = derive_mobile_e2ee_key(tok);
        let head = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: application/octet-stream\r\n\
             X-Aura-Enc: aes-256-gcm-chunked-v1\r\n\
             X-Aura-Nonce: {}\r\n\
             X-Aura-Stream: frames-v1\r\n\
             X-Aura-Video-Codec: {video_codec}\r\n\
             X-Aura-Video-Width: {init_w}\r\n\
             X-Aura-Video-Height: {init_h}\r\n\
             X-Aura-Fingerprint: {fp}\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n",
            B64.encode(base_nonce)
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
            return;
        }
        Some((key, base_nonce))
    } else if wants_frames {
        let head = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: application/octet-stream\r\n\
             X-Aura-Stream: frames-v1\r\n\
             X-Aura-Video-Codec: {video_codec}\r\n\
             X-Aura-Video-Width: {init_w}\r\n\
             X-Aura-Video-Height: {init_h}\r\n\
             X-Aura-Fingerprint: {fp}\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n"
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
            return;
        }
        None
    } else {
        let head = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: multipart/x-mixed-replace; boundary=auraframe\r\n\
             X-Aura-Video-Codec: jpeg\r\n\
             X-Aura-Fingerprint: {fp}\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n"
        );
        if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
            return;
        }
        None
    };

    let frame_interval = Duration::from_micros(1_000_000 / u64::from(fps));
    let timeout_ms = (frame_interval.as_millis() as u32).clamp(8, 50);
    let mut chunk_idx = 0u64;
    let mut last_send = Instant::now();
    let mut last_key = Instant::now();
    let mut err_streak = 0u32;
    let mut h264_pkt: Vec<u8> = Vec::with_capacity(256 * 1024);

    loop {
        let t0 = Instant::now();
        let outcome = if use_h264 {
            if first_h264_ready {
                first_h264_ready = false;
                Ok(super::screen_stream::CaptureOutcome::Frame(capturer.h264_bytes().len()))
            } else {
                let need_key = last_key.elapsed() >= Duration::from_secs(2);
                capturer.next_h264_frame(max_w, fps, bitrate, timeout_ms, need_key)
            }
        } else {
            capturer.next_frame(max_w, quality, timeout_ms)
        };

        match outcome {
            Ok(super::screen_stream::CaptureOutcome::Frame(_)) => {
                err_streak = 0;
                let write_ok = if use_h264 {
                    let (w, h) = capturer.active_dimensions();
                    let is_key = capturer.last_is_keyframe();
                    if is_key {
                        last_key = Instant::now();
                    }
                    let nal = capturer.h264_bytes();
                    h264_pkt.clear();
                    h264_pkt.reserve(6 + nal.len());
                    h264_pkt.push(0x01);
                    h264_pkt.extend_from_slice(&(w as u16).to_be_bytes());
                    h264_pkt.extend_from_slice(&(h as u16).to_be_bytes());
                    h264_pkt.push(if is_key { 1 } else { 0 });
                    h264_pkt.extend_from_slice(nal);
                    if let Some((ref key, ref base_nonce)) = enc_ctx {
                        let ok = write_encrypted_chunk(
                            key, base_nonce, chunk_idx, b"remote-screen", &h264_pkt, &mut writer,
                        ).is_ok() && writer.flush().is_ok();
                        chunk_idx += 1;
                        ok
                    } else {
                        let len_be = (h264_pkt.len() as u32).to_be_bytes();
                        writer.write_all(&len_be).is_ok()
                            && writer.write_all(&h264_pkt).is_ok()
                            && writer.flush().is_ok()
                    }
                } else {
                    let jpeg = capturer.jpeg_bytes();
                    if let Some((ref key, ref base_nonce)) = enc_ctx {
                        let ok = write_encrypted_chunk(
                            key,
                            base_nonce,
                            chunk_idx,
                            b"remote-screen",
                            jpeg,
                            &mut writer,
                        )
                        .is_ok()
                            && writer.flush().is_ok();
                        chunk_idx += 1;
                        ok
                    } else if wants_frames {
                        let len_be = (jpeg.len() as u32).to_be_bytes();
                        writer.write_all(&len_be).is_ok()
                            && writer.write_all(jpeg).is_ok()
                            && writer.flush().is_ok()
                    } else {
                        let hdr = format!(
                            "--auraframe\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                            jpeg.len()
                        );
                        writer.write_all(hdr.as_bytes()).is_ok()
                            && writer.write_all(jpeg).is_ok()
                            && writer.write_all(b"\r\n").is_ok()
                            && writer.flush().is_ok()
                    }
                };
                if !write_ok {
                    break;
                }
                last_send = Instant::now();
            }
            Ok(super::screen_stream::CaptureOutcome::Unchanged) => {
                if last_send.elapsed() >= Duration::from_millis(2500) {
                    let hb = [0u8];
                    let ok = if let Some((ref key, ref base_nonce)) = enc_ctx {
                        let r = write_encrypted_chunk(
                            key,
                            base_nonce,
                            chunk_idx,
                            b"remote-screen",
                            &hb,
                            &mut writer,
                        )
                        .is_ok()
                            && writer.flush().is_ok();
                        chunk_idx += 1;
                        r
                    } else if wants_frames {
                        writer.write_all(&1u32.to_be_bytes()).is_ok()
                            && writer.write_all(&hb).is_ok()
                            && writer.flush().is_ok()
                    } else {
                        true
                    };
                    if !ok {
                        break;
                    }
                    last_send = Instant::now();
                }
            }
            Ok(super::screen_stream::CaptureOutcome::FallbackNeeded) => {
                if use_h264 {
                    break; // 让客户端重连回落到 JPEG
                }
                err_streak += 1;
                if err_streak >= 8 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => {
                err_streak += 1;
                if err_streak >= 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }
        let elapsed = t0.elapsed();
        if elapsed < frame_interval {
            std::thread::sleep(frame_interval - elapsed);
        }
    }
}

fn extract_token<'a>(req: &'a ParsedRequest) -> Option<&'a str> {
    if let Some(t) = req.query.get("t").map(String::as_str) {
        if !t.is_empty() {
            return Some(t);
        }
    }
    if let Some(t) = req.headers.get("x-aura-token").map(String::as_str) {
        if !t.is_empty() {
            return Some(t);
        }
    }
    if let Some(auth) = req.headers.get("authorization") {
        if let Some(tok) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    if let Some(cookie) = req.headers.get("cookie") {
        for part in cookie.split(';') {
            if let Some(val) = part.trim().strip_prefix("auraisle_tok=") {
                let v = val.trim();
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

enum MobileAuth {
    None,
    Guest,
    Trusted(String),
}

fn touch_trusted_presence(rt: &LanRuntime) {
    let now_ts = chrono::Utc::now().timestamp();
    rt.last_trusted_presence_unix.store(now_ts, Ordering::Release);
    rt.trusted_away_signal.store(false, Ordering::Release);
}

fn mobile_auth_level(req: &ParsedRequest, rt: &LanRuntime) -> MobileAuth {
    let Some(provided) = extract_token(req) else {
        return MobileAuth::None;
    };
    if let Ok(sess) = rt.mobile_sessions.lock() {
        if let Some((dev_name, created)) = sess.get(provided) {
            if created.elapsed() < Duration::from_secs(60 * 60 * 24 * 7) {
                return if dev_name.starts_with("trusted:") {
                    touch_trusted_presence(rt);
                    MobileAuth::Trusted(dev_name.trim_start_matches("trusted:").to_owned())
                } else {
                    MobileAuth::Guest
                };
            }
        }
    }
    let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
    for tm in &cfg.trusted_mobiles {
        if !tm.token.is_empty() && constant_time_eq(provided.as_bytes(), tm.token.as_bytes()) {
            touch_trusted_presence(rt);
            return MobileAuth::Trusted(tm.name.clone());
        }
    }
    if !cfg.mobile_token.is_empty() && constant_time_eq(provided.as_bytes(), cfg.mobile_token.as_bytes()) {
        return MobileAuth::Guest;
    }
    MobileAuth::None
}

fn mobile_authorized(req: &ParsedRequest, rt: &LanRuntime) -> bool {
    !matches!(mobile_auth_level(req, rt), MobileAuth::None)
}

fn read_bounded_body(reader: &mut BufReader<TcpStream>, len: u64, max: usize) -> Result<Vec<u8>, String> {
    if len > max as u64 {
        return Err("请求体超过限制".to_owned());
    }
    let mut buf = vec![0u8; len as usize];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("读取请求体失败：{e}"))?;
    Ok(buf)
}

fn read_chunked_bounded(reader: &mut BufReader<TcpStream>, max: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("读取 chunk 大小行失败：{e}"))?;
        if n == 0 {
            return Err("chunked 流意外结束".to_owned());
        }
        let size_hex = line
            .trim_end_matches(['\r', '\n'])
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("无效的 chunk 长度：{size_hex}"))?;
        if chunk_len == 0 {
            // 消费可选 trailer 头直到空行
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if line.trim_end_matches(['\r', '\n']).is_empty() {
                    break;
                }
            }
            break;
        }
        if out.len().saturating_add(chunk_len) > max {
            return Err("请求体超过限制".to_owned());
        }
        let start = out.len();
        out.resize(start + chunk_len, 0);
        reader
            .read_exact(&mut out[start..])
            .map_err(|e| format!("读取 chunk 数据失败：{e}"))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|e| format!("读取 chunk 结尾换行失败：{e}"))?;
    }
    Ok(out)
}

fn read_body_any(reader: &mut BufReader<TcpStream>, req: &ParsedRequest, max: usize) -> Result<Vec<u8>, String> {
    if req.is_chunked {
        read_chunked_bounded(reader, max)
    } else {
        read_bounded_body(reader, req.content_length, max)
    }
}

fn stream_body_to_file_with_sha256(
    reader: &mut BufReader<TcpStream>,
    req: &ParsedRequest,
    file: &mut File,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64),
) -> Result<(u64, String), String> {
    let mut hasher = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; FILE_CHUNK_SIZE];
    let mut written = 0u64;
    let mut last_notify = Instant::now();

    if req.is_chunked {
        let mut line = String::new();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled".to_owned());
            }
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("读取 chunk 大小行失败：{e}"))?;
            if n == 0 {
                return Err("chunked 流意外结束".to_owned());
            }
            let size_hex = line
                .trim_end_matches(['\r', '\n'])
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            let mut rem = usize::from_str_radix(size_hex, 16)
                .map_err(|_| format!("无效的 chunk 长度：{size_hex}"))?;
            if rem == 0 {
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line.trim_end_matches(['\r', '\n']).is_empty() {
                        break;
                    }
                }
                break;
            }
            while rem > 0 {
                if cancel.load(Ordering::Acquire) {
                    return Err("cancelled".to_owned());
                }
                let want = rem.min(buf.len());
                let rn = reader
                    .read(&mut buf[..want])
                    .map_err(|e| format!("读取上传数据失败：{e}"))?;
                if rn == 0 {
                    return Err("上传提前断开".to_owned());
                }
                file.write_all(&buf[..rn])
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                hasher.update(&buf[..rn]);
                rem -= rn;
                written += rn as u64;
                if last_notify.elapsed() >= Duration::from_millis(120) {
                    last_notify = Instant::now();
                    on_progress(written);
                }
            }
            let mut crlf = [0u8; 2];
            reader
                .read_exact(&mut crlf)
                .map_err(|e| format!("读取 chunk 结尾换行失败：{e}"))?;
        }
    } else {
        let mut remaining = req.content_length;
        while remaining > 0 {
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled".to_owned());
            }
            let want = remaining.min(buf.len() as u64) as usize;
            let rn = reader
                .read(&mut buf[..want])
                .map_err(|e| format!("读取上传数据失败：{e}"))?;
            if rn == 0 {
                return Err("上传提前断开".to_owned());
            }
            file.write_all(&buf[..rn])
                .map_err(|e| format!("写入文件失败：{e}"))?;
            hasher.update(&buf[..rn]);
            remaining -= rn as u64;
            written += rn as u64;
            if last_notify.elapsed() >= Duration::from_millis(120) {
                last_notify = Instant::now();
                on_progress(written);
            }
        }
    }
    let sha_hex = hex_encode(hasher.finish().as_ref());
    Ok((written, sha_hex))
}

fn resolve_localsend_dest_path(recv_dir: &Path, raw_name: &str) -> Result<(PathBuf, String), String> {
    let parts: Vec<String> = raw_name
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(sanitize_filename)
        .filter(|s| !s.is_empty() && s != "." && s != "..")
        .collect();
    if parts.is_empty() {
        let dest = unique_dest_path(recv_dir, "received_file.bin");
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("received_file.bin")
            .to_owned();
        return Ok((dest, name));
    }
    let mut dir = recv_dir.to_path_buf();
    for seg in &parts[..parts.len() - 1] {
        dir.push(seg);
    }
    fs::create_dir_all(&dir).map_err(|e| format!("创建子目录失败：{e}"))?;
    let file_part = &parts[parts.len() - 1];
    let dest = unique_dest_path(&dir, file_part);
    let final_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(file_part)
        .to_owned();
    Ok((dest, final_name))
}

fn handle_connection(
    stream: TcpStream,
    remote_ip: IpAddr,
    rt: Arc<LanRuntime>,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut writer = cloned;
    let mut reader = BufReader::with_capacity(FILE_CHUNK_SIZE, stream);

    let req = match read_request_head(&mut reader) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(msg) => {
            write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": msg }));
            return;
        }
    };

    if req.expects_continue {
        let _ = writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = writer.flush();
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", p) if p.starts_with("/api/guest/dl/") => {
            let tok = p.trim_start_matches("/api/guest/dl/");
            let Some(entry) = rt.lookup_guest_share(tok) else {
                write_json(&mut writer, "404 Not Found", serde_json::json!({ "error": "expired_or_missing" }));
                return;
            };
            let Ok(mut file) = fs::File::open(&entry.path) else {
                write_json(&mut writer, "404 Not Found", serde_json::json!({ "error": "file_missing" }));
                return;
            };
            let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
            let ascii_name: String = entry
                .file_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
                .collect();
            let enc_name = percent_encode_utf8(&entry.file_name);
            let head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: application/octet-stream\r\n\
                 Content-Length: {file_len}\r\n\
                 Content-Disposition: attachment; filename=\"{ascii_name}\"; filename*=UTF-8''{enc_name}\r\n\
                 Cache-Control: no-store\r\n\
                 Connection: close\r\n\r\n"
            );
            let _ = writer.write_all(head.as_bytes());
            let mut buf = [0u8; 64 * 1024];
            while let Ok(n) = file.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if writer.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            let _ = writer.flush();
        }
        ("GET", "/") | ("GET", "/index.html") => {
            write_response(&mut writer, "200 OK", "text/html; charset=utf-8", MOBILE_HTML.as_bytes());
        }
        ("GET", "/manifest.webmanifest") => {
            let manifest = serde_json::json!({
                "name": "灵屿快传 · AuraIsle",
                "short_name": "灵屿快传",
                "start_url": "/",
                "display": "standalone",
                "background_color": "#181a1f",
                "theme_color": "#0a84ff",
            });
            write_json(&mut writer, "200 OK", manifest);
        }
        ("GET", "/api/info") => {
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let fp = device_fp(&rt);
            write_json(
                &mut writer,
                "200 OK",
                serde_json::json!({
                    "v": PROTO_VERSION,
                    "id": id.id,
                    "name": id.name,
                    "os": id.os,
                    "http_port": id.http_port,
                    "pair_ready": true,
                    "aura_fingerprint": fp,
                    "mac": rt.primary_mac,
                }),
            );
        }
        ("POST", "/api/lan/register") => {
            let _ = read_bounded_body(&mut reader, req.content_length.min(4096), 4096);
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_json(
                &mut writer,
                "200 OK",
                serde_json::json!({
                    "v": PROTO_VERSION,
                    "id": id.id,
                    "name": id.name,
                    "os": id.os,
                    "http_port": id.http_port,
                    "pair_ready": true,
                }),
            );
        }
        ("GET", "/api/localsend/v2/info") | ("GET", "/api/localsend/v1/info") => {
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut val = build_localsend_announcement(&id, false);
            if let Some(o) = val.as_object_mut() {
                o.insert("aura_fingerprint".to_owned(), serde_json::Value::String(device_fp(&rt)));
            }
            write_json(&mut writer, "200 OK", val);
        }
        ("POST", "/api/localsend/v2/register") | ("POST", "/api/localsend/v1/register") => {
            let body = read_body_any(&mut reader, &req, 16384).unwrap_or_default();
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let local_v4s: Vec<std::net::Ipv4Addr> = rt
                .detected_ips
                .lock()
                .map(|v| v.iter().filter_map(|s| s.parse().ok()).collect())
                .unwrap_or_default();
            if !body.is_empty() && !super::protocol::is_local_host_ip(remote_ip, &local_v4s) {
                if let Some(peer) = super::protocol::parse_localsend_peer_with_locals(&body, remote_ip, &id.id, &local_v4s) {
                    let changed = if let Ok(mut map) = rt.online_peers.lock() {
                        let is_new = !map.contains_key(&peer.id);
                        map.insert(peer.id.clone(), peer);
                        is_new
                    } else {
                        false
                    };
                    if changed {
                        rt.notify_repaint();
                    }
                }
            }
            let alias = if rt.local_localsend_detected.load(Ordering::Acquire) && !id.name.contains("灵屿") {
                format!("{} (灵屿)", id.name)
            } else {
                id.name.clone()
            };
            let mut val = super::protocol::build_localsend_announcement_with_alias(&id, false, &alias);
            if let Some(o) = val.as_object_mut() {
                o.insert("aura_fingerprint".to_owned(), serde_json::Value::String(device_fp(&rt)));
            }
            write_json(&mut writer, "200 OK", val);
        }
        ("POST", "/api/localsend/v2/prepare-upload") | ("POST", "/api/localsend/v1/send-request") => {
            let is_v1 = req.path.ends_with("/send-request");
            let Ok(body) = read_body_any(&mut reader, &req, 512 * 1024) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "message": "invalid_body" }));
                return;
            };
            let Ok(json) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "message": "invalid_json" }));
                return;
            };
            let id_self = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).id.clone();
            let sender_alias = json
                .get("info")
                .and_then(|v| v.get("alias"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(48).collect::<String>())
                .unwrap_or_else(|| "LocalSend".to_owned());
            let local_v4s: Vec<std::net::Ipv4Addr> = rt
                .detected_ips
                .lock()
                .map(|v| v.iter().filter_map(|s| s.parse().ok()).collect())
                .unwrap_or_default();
            if let Some(info_val) = json.get("info") {
                if let Ok(info_bytes) = serde_json::to_vec(info_val) {
                    if let Some(peer) = super::protocol::parse_localsend_peer_with_locals(&info_bytes, remote_ip, &id_self, &local_v4s) {
                        if let Ok(mut map) = rt.online_peers.lock() {
                            map.insert(peer.id.clone(), peer);
                        }
                        rt.notify_repaint();
                    }
                }
            }
            let Some(files_obj) = json.get("files").and_then(|v| v.as_object()) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "message": "missing_files" }));
                return;
            };
            if files_obj.is_empty() {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "message": "empty_files" }));
                return;
            }
            let mut specs = HashMap::new();
            let mut token_map = serde_json::Map::new();
            let mut text_delivered = 0usize;
            for (fid, fval) in files_obj {
                let file_name = fval
                    .get("fileName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("file.bin")
                    .to_owned();
                let size = fval.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                let file_type = fval
                    .get("fileType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                let sha256 = fval
                    .get("sha256")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| s.len() == 64)
                    .map(str::to_owned);
                let preview = fval
                    .get("preview")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);

                let is_inline_text = file_type.starts_with("text/plain")
                    && preview
                        .as_deref()
                        .is_some_and(|p| !p.is_empty() && (size == 0 || p.as_bytes().len() as u64 >= size));
                if is_inline_text {
                    if let Some(txt) = preview {
                        rt.mark_remote_echo(&txt);
                        rt.record_clip_entry("text", txt.clone(), sender_alias.clone(), None);
                        rt.push_event(LanEvent::ClipboardText {
                            text: txt,
                            from_name: sender_alias.clone(),
                        });
                        text_delivered += 1;
                    }
                    continue;
                }
                let tok = random_hex(12);
                token_map.insert(fid.clone(), serde_json::Value::String(tok.clone()));
                specs.insert(
                    fid.clone(),
                    LocalSendFileSpec {
                        token: tok,
                        file_name,
                        size,
                        file_type,
                        sha256,
                        preview,
                    },
                );
            }
            if text_delivered > 0 {
                rt.push_event(LanEvent::Toast(format!(
                    "收到来自 {sender_alias} 的 LocalSend 文本，已复制到剪贴板"
                )));
            }
            if token_map.is_empty() {
                let _ = writer.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = writer.flush();
                return;
            }
            let session_id = random_hex(12);
            if let Ok(mut sessions) = rt.localsend_sessions.lock() {
                sessions.retain(|_, s| s.created_at.elapsed() < Duration::from_secs(1800) && !s.cancelled.load(Ordering::Acquire));
                sessions.insert(
                    session_id.clone(),
                    LocalSendSession {
                        session_id: session_id.clone(),
                        sender_alias,
                        sender_ip: remote_ip,
                        created_at: Instant::now(),
                        cancelled: Arc::new(AtomicBool::new(false)),
                        files: specs,
                    },
                );
            }
            if is_v1 {
                write_json(&mut writer, "200 OK", serde_json::Value::Object(token_map));
            } else {
                write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({
                        "sessionId": session_id,
                        "files": token_map,
                    }),
                );
            }
        }
        ("POST", "/api/localsend/v2/upload") | ("POST", "/api/localsend/v1/send") => {
            let is_v1 = req.path.ends_with("/send");
            let _ = writer.set_write_timeout(Some(Duration::from_secs(60)));
            let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(60)));
            let sid_param = req.query.get("sessionId").map(String::as_str).unwrap_or("");
            let file_id = req.query.get("fileId").map(String::as_str).unwrap_or("");
            let token = req.query.get("token").map(String::as_str).unwrap_or("");
            if file_id.is_empty() || token.is_empty() || (!is_v1 && sid_param.is_empty()) {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "message": "missing_params" }));
                return;
            }
            let matched = rt.localsend_sessions.lock().ok().and_then(|sessions| {
                let sess = if is_v1 {
                    sessions.values().find(|s| {
                        s.files
                            .get(file_id)
                            .is_some_and(|f| constant_time_eq(f.token.as_bytes(), token.as_bytes()))
                    })
                } else {
                    sessions.get(sid_param)
                }?;
                if sess.cancelled.load(Ordering::Acquire) {
                    return None;
                }
                let spec = sess.files.get(file_id)?;
                if !constant_time_eq(spec.token.as_bytes(), token.as_bytes()) {
                    return None;
                }
                Some((
                    sess.session_id.clone(),
                    sess.sender_alias.clone(),
                    Arc::clone(&sess.cancelled),
                    spec.clone(),
                ))
            });
            let Some((sid, sender_alias, cancel_flag, spec)) = matched else {
                write_json(&mut writer, "403 Forbidden", serde_json::json!({ "message": "invalid_session_or_token" }));
                return;
            };
            let (recv_dir, auto_shelf) = {
                let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (cfg.effective_receive_dir(), cfg.auto_add_to_shelf)
            };
            if fs::create_dir_all(&recv_dir).is_err() {
                write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "message": "mkdir_failed" }));
                return;
            }
            let tmp_path = recv_dir.join(format!(".auraisle-ls-tmp-{}", random_hex(6)));
            let mut file = match File::create(&tmp_path) {
                Ok(f) => f,
                Err(_) => {
                    write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "message": "create_failed" }));
                    return;
                }
            };
            let display_name = spec
                .file_name
                .rsplit(['/', '\\'])
                .next()
                .map(sanitize_filename)
                .unwrap_or_else(|| "file.bin".to_owned());
            let tx_id = random_hex(6);
            if let Ok(mut flags) = rt.cancel_flags.lock() {
                flags.insert(tx_id.clone(), Arc::clone(&cancel_flag));
            }
            rt.upsert_transfer(
                &tx_id,
                &display_name,
                &sender_alias,
                "in",
                0,
                spec.size,
                "active",
                None,
            );
            let rt_p = Arc::clone(&rt);
            let tid_p = tx_id.clone();
            let dn_p = display_name.clone();
            let sa_p = sender_alias.clone();
            let expected_sz = spec.size;
            let upload_res = stream_body_to_file_with_sha256(
                &mut reader,
                &req,
                &mut file,
                &cancel_flag,
                |done| {
                    rt_p.upsert_transfer(&tid_p, &dn_p, &sa_p, "in", done, expected_sz, "active", None);
                },
            );
            let _ = file.flush();
            drop(file);
            let (written, actual_sha) = match upload_res {
                Ok(v) => v,
                Err(err) => {
                    let _ = fs::remove_file(&tmp_path);
                    let st = if err == "cancelled" { "cancelled" } else { "error" };
                    rt.upsert_transfer(&tx_id, &display_name, &sender_alias, "in", 0, spec.size, st, None);
                    write_json(
                        &mut writer,
                        if err == "cancelled" { "403 Forbidden" } else { "400 Bad Request" },
                        serde_json::json!({ "message": err }),
                    );
                    return;
                }
            };
            if let Some(ref exp_sha) = spec.sha256 {
                if !actual_sha.eq_ignore_ascii_case(exp_sha) {
                    let _ = fs::remove_file(&tmp_path);
                    rt.upsert_transfer(&tx_id, &display_name, &sender_alias, "in", written, spec.size, "error", None);
                    write_json(&mut writer, "422 Unprocessable Entity", serde_json::json!({ "message": "sha256_mismatch" }));
                    return;
                }
            }
            let (final_path, final_name) = match resolve_localsend_dest_path(&recv_dir, &spec.file_name) {
                Ok(v) => v,
                Err(e) => {
                    let _ = fs::remove_file(&tmp_path);
                    rt.upsert_transfer(&tx_id, &display_name, &sender_alias, "in", written, spec.size, "error", None);
                    write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "message": e }));
                    return;
                }
            };
            if fs::rename(&tmp_path, &final_path).is_err() {
                let _ = fs::remove_file(&tmp_path);
                rt.upsert_transfer(&tx_id, &display_name, &sender_alias, "in", written, spec.size, "error", None);
                write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "message": "rename_failed" }));
                return;
            }
            if let Ok(mut sessions) = rt.localsend_sessions.lock() {
                if let Some(s) = sessions.get_mut(&sid) {
                    s.files.remove(file_id);
                    if s.files.is_empty() {
                        sessions.remove(&sid);
                    }
                }
            }
            rt.upsert_transfer(
                &tx_id,
                &final_name,
                &sender_alias,
                "in",
                written,
                written,
                "done",
                Some(final_path.to_string_lossy().into_owned()),
            );
            rt.push_event(LanEvent::FileReceived {
                path: final_path,
                file_name: final_name,
                size: written,
                from_name: sender_alias,
                auto_shelf,
            });
            rt.bump_sse();
            write_json(&mut writer, "200 OK", serde_json::json!({}));
        }
        ("POST", "/api/localsend/v2/cancel") | ("POST", "/api/localsend/v1/cancel") => {
            let sid = req.query.get("sessionId").map(String::as_str).unwrap_or("");
            if let Ok(mut sessions) = rt.localsend_sessions.lock() {
                if !sid.is_empty() {
                    if let Some(s) = sessions.remove(sid) {
                        s.cancelled.store(true, Ordering::Release);
                    }
                } else {
                    sessions.retain(|_, s| {
                        if s.sender_ip == remote_ip {
                            s.cancelled.store(true, Ordering::Release);
                            false
                        } else {
                            true
                        }
                    });
                }
            }
            write_json(&mut writer, "200 OK", serde_json::json!({}));
        }
        ("POST", "/api/localsend/v2/prepare-download") | ("GET", "/api/localsend/v2/download") => {
            write_json(&mut writer, "403 Forbidden", serde_json::json!({ "message": "download_disabled" }));
        }
        ("POST", "/api/mobile/pair/request") => {
            if !rt.check_rate_limit(remote_ip) {
                write_json(&mut writer, "429 Too Many Requests", serde_json::json!({ "ok": false, "error": "rate_limited" }));
                return;
            }
            let Ok(body) = read_bounded_body(&mut reader, req.content_length, 4096) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let body_json = serde_json::from_slice::<serde_json::Value>(&body).ok();
            let name = body_json
                .as_ref()
                .and_then(|v| v.get("device_name").and_then(|s| s.as_str()).map(str::to_owned))
                .map(|s| s.trim().chars().take(48).collect::<String>())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "手机设备".to_owned());
            let mut candidates: Vec<String> = Vec::new();
            if let Some(arr) = body_json.as_ref().and_then(|v| v.get("tokens").and_then(|t| t.as_array())) {
                for item in arr.iter().take(16) {
                    if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        candidates.push(s.to_owned());
                    }
                }
            }
            if let Some(s) = body_json
                .as_ref()
                .and_then(|v| v.get("token").and_then(|t| t.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                candidates.push(s.to_owned());
            }
            if let Some(h) = extract_token(&req).map(str::trim).filter(|s| !s.is_empty()) {
                candidates.push(h.to_owned());
            }
            let (host_name, auto_trusted_tok) = {
                let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                let matched = candidates.iter().find_map(|cand| {
                    cfg.trusted_mobiles.iter().find(|tm| {
                        !tm.token.is_empty() && constant_time_eq(cand.as_bytes(), tm.token.as_bytes())
                    }).map(|tm| tm.token.clone())
                });
                (cfg.device_name.clone(), matched)
            };
            if let Some(trusted_tok) = auto_trusted_tok {
                let id_str = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
                let fp = device_fp(&rt);
                write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({
                        "ok": true,
                        "status": "approved",
                        "auto_approved": true,
                        "token": trusted_tok,
                        "device_name": host_name,
                        "device_id": id_str,
                        "fingerprint": fp,
                        "mac": rt.primary_mac,
                        "trusted": true,
                    }),
                );
                return;
            }
            let req_id = random_hex(6);
            let ip_str = remote_ip.to_string();
            let pending = super::PendingTrustRequest {
                id: req_id.clone(),
                name: name.clone(),
                ip: ip_str.clone(),
                created_at: chrono::Local::now().format("%H:%M").to_string(),
                status: "pending".to_owned(),
                issued_token: None,
            };
            if let Ok(mut g) = rt.pending_trusts.lock() {
                g.retain(|r| r.status == "pending" && r.ip != ip_str);
                if g.len() >= 16 {
                    g.remove(0);
                }
                g.push(pending);
            }
            rt.push_event(LanEvent::MobilePairRequest { req_id: req_id.clone(), name, ip: ip_str });
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true, "request_id": req_id, "device_name": host_name }));
        }
        ("GET", "/api/mobile/pair/poll") => {
            let req_id = req.query.get("id").map(String::as_str).unwrap_or("");
            let wait_mode = req.query.get("wait").map(String::as_str) == Some("1");
            let ip_str = remote_ip.to_string();
            let host_name = rt.cfg.lock().map(|c| c.device_name.clone()).unwrap_or_default();
            let lookup = || {
                rt.pending_trusts.lock().ok().and_then(|mut g| {
                    let item = g.iter_mut().find(|r| r.id == req_id && r.ip == ip_str)?;
                    let st = item.status.clone();
                    let tok = if st == "approved" { item.issued_token.take() } else { None };
                    Some((st, tok))
                })
            };
            let mut res = lookup();
            if wait_mode && matches!(res.as_ref().map(|(s, _)| s.as_str()), Some("pending")) {
                let deadline = Instant::now() + Duration::from_secs(12);
                let (lock, cv) = &rt.pair_signal;
                if let Ok(mut gen) = lock.lock() {
                    while Instant::now() < deadline && !stop.load(Ordering::Acquire) {
                        let cur_gen = *gen;
                        drop(gen);
                        res = lookup();
                        if !matches!(res.as_ref().map(|(s, _)| s.as_str()), Some("pending")) {
                            break;
                        }
                        gen = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if *gen != cur_gen {
                            continue;
                        }
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        let step = left.min(Duration::from_millis(500));
                        let (g2, _) = cv.wait_timeout(gen, step).unwrap_or_else(|e| e.into_inner());
                        gen = g2;
                    }
                }
                if matches!(res.as_ref().map(|(s, _)| s.as_str()), Some("pending")) {
                    res = lookup();
                }
            }
            match res {
                Some((st, tok)) if st == "approved" && tok.is_some() => {
                    let id_str = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
                    let fp = device_fp(&rt);
                    write_json(
                        &mut writer,
                        "200 OK",
                        serde_json::json!({
                            "status": "approved",
                            "token": tok,
                            "device_name": host_name,
                            "device_id": id_str,
                            "fingerprint": fp,
                            "mac": rt.primary_mac,
                            "trusted": true,
                        }),
                    );
                }
                Some((st, _)) if st == "rejected" => write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({ "status": "rejected" }),
                ),
                Some(_) => write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({ "status": "pending" }),
                ),
                None => write_json(&mut writer, "404 Not Found", serde_json::json!({ "status": "missing" })),
            }
        }
        ("POST", "/api/pair/approve-request") => {
            if !rt.check_rate_limit(remote_ip) {
                write_json(&mut writer, "429 Too Many Requests", serde_json::json!({ "ok": false, "error": "rate_limited" }));
                return;
            }
            let Ok(body) = read_bounded_body(&mut reader, req.content_length, 4096) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let peer_id = v.get("id").and_then(|s| s.as_str()).unwrap_or("").trim().to_owned();
            if peer_id.is_empty() {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            }
            let name = v.get("name").and_then(|s| s.as_str()).unwrap_or("AuraIsle").trim().chars().take(48).collect::<String>();
            let os = v.get("os").and_then(|s| s.as_str()).unwrap_or("Windows").trim().chars().take(24).collect::<String>();
            let http_port = v.get("http_port").and_then(|n| n.as_u64()).unwrap_or(45822).clamp(1024, 65535) as u16;
            let req_id = random_hex(6);
            let ip_str = remote_ip.to_string();
            let pending = super::PendingPeerPairRequest {
                id: req_id.clone(),
                peer_id,
                name: name.clone(),
                os,
                addr: format!("{ip_str}:{http_port}"),
                remote_ip: ip_str.clone(),
                status: "pending".to_owned(),
                psk_b64: None,
                created_at: Instant::now(),
            };
            if let Ok(mut g) = rt.pending_peer_pairs.lock() {
                g.retain(|r| r.created_at.elapsed() < Duration::from_secs(120) && r.remote_ip != ip_str);
                if g.len() >= 16 {
                    g.remove(0);
                }
                g.push(pending);
            }
            rt.push_event(LanEvent::PeerPairRequest { req_id: req_id.clone(), name, ip: ip_str });
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true, "request_id": req_id }));
        }
        ("GET", "/api/pair/approve-poll") => {
            let req_id = req.query.get("id").map(String::as_str).unwrap_or("");
            let ip_str = remote_ip.to_string();
            let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let res = rt.pending_peer_pairs.lock().ok().and_then(|mut g| {
                let item = g.iter_mut().find(|r| r.id == req_id && r.remote_ip == ip_str)?;
                let st = item.status.clone();
                let psk = if st == "approved" { item.psk_b64.take() } else { None };
                Some((st, psk))
            });
            match res {
                Some((st, Some(psk_b64))) if st == "approved" => write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({
                        "status": "approved",
                        "id": local.id,
                        "name": local.name,
                        "os": local.os,
                        "http_port": local.http_port,
                        "psk_b64": psk_b64,
                    }),
                ),
                Some((st, _)) if st == "rejected" => write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({ "status": "rejected" }),
                ),
                Some(_) => write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({ "status": "pending" }),
                ),
                None => write_json(&mut writer, "404 Not Found", serde_json::json!({ "status": "missing" })),
            }
        }
        ("POST", "/api/mobile/auth") => {
            if !rt.check_rate_limit(remote_ip) {
                write_json(
                    &mut writer,
                    "429 Too Many Requests",
                    serde_json::json!({ "ok": false, "error": "rate_limited" }),
                );
                return;
            }
            let Ok(body) = read_bounded_body(&mut reader, req.content_length, 4096) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let pin_in = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("pin").and_then(|p| p.as_str()).map(str::to_owned))
                .unwrap_or_default();
            let expected_pin = rt
                .pairing_pin
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if constant_time_eq(pin_in.trim().as_bytes(), expected_pin.as_bytes()) {
                rt.clear_auth_failures(remote_ip);
                let (tok, dev_name) = {
                    let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                    (cfg.mobile_token.clone(), cfg.device_name.clone())
                };
                write_json(
                    &mut writer,
                    "200 OK",
                    serde_json::json!({ "ok": true, "token": tok, "device_name": dev_name }),
                );
            } else {
                rt.record_auth_failure(remote_ip);
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "ok": false }));
            }
        }
        ("POST", "/api/mobile/session/exchange") => {
            if !rt.check_rate_limit(remote_ip) {
                write_json(&mut writer, "429 Too Many Requests", serde_json::json!({ "ok": false, "error": "rate_limited" }));
                return;
            }
            let Ok(body) = read_bounded_body(&mut reader, req.content_length, 4096) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let dev_name = v
                .get("device_name")
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("手机设备")
                .chars()
                .take(48)
                .collect::<String>();
            let tok_in = v.get("token").and_then(|s| s.as_str()).unwrap_or("");
            let pin_in = v.get("pin").and_then(|s| s.as_str()).unwrap_or("");
            let expected_pin = rt.pairing_pin.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let (valid_guest, trusted_name, host_name) = {
                let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                let tm_match = cfg.trusted_mobiles.iter().find(|tm| {
                    !tok_in.is_empty() && !tm.token.is_empty() && constant_time_eq(tok_in.as_bytes(), tm.token.as_bytes())
                });
                if let Some(tm) = tm_match {
                    (false, Some(tm.name.clone()), cfg.device_name.clone())
                } else {
                    let ok_tok = !tok_in.is_empty()
                        && !cfg.mobile_token.is_empty()
                        && constant_time_eq(tok_in.as_bytes(), cfg.mobile_token.as_bytes());
                    let ok_pin = !pin_in.trim().is_empty()
                        && constant_time_eq(pin_in.trim().as_bytes(), expected_pin.as_bytes());
                    (ok_tok || ok_pin, None, cfg.device_name.clone())
                }
            };
            if !valid_guest && trusted_name.is_none() {
                rt.record_auth_failure(remote_ip);
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "ok": false }));
                return;
            }
            rt.clear_auth_failures(remote_ip);
            let (session_tok, is_trusted) = match trusted_name {
                Some(ref n) => {
                    let _ = n;
                    (tok_in.to_owned(), true)
                }
                None => {
                    let s = super::protocol::random_token_url_safe();
                    if let Ok(mut map) = rt.mobile_sessions.lock() {
                        map.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(60 * 60 * 24 * 7));
                        if map.len() > 64 {
                            map.clear();
                        }
                        map.insert(s.clone(), (dev_name, Instant::now()));
                    }
                    (s, false)
                }
            };
            let id_str = rt.identity.lock().map(|i| i.id.clone()).unwrap_or_default();
            let fp = device_fp(&rt);
            let payload = serde_json::to_vec(&serde_json::json!({
                "ok": true,
                "session_token": session_tok,
                "device_name": host_name,
                "device_id": id_str,
                "fingerprint": fp,
                "mac": rt.primary_mac,
                "trusted": is_trusted,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: application/json; charset=utf-8\r\n\
                 X-Aura-Fingerprint: {fp}\r\n\
                 Content-Length: {}\r\n\
                 Set-Cookie: auraisle_tok={session_tok}; Path=/; HttpOnly; SameSite=Strict\r\n\
                 Cache-Control: no-store\r\n\
                 Connection: close\r\n\r\n",
                payload.len()
            );
            let _ = writer.write_all(head.as_bytes());
            let _ = writer.write_all(&payload);
            let _ = writer.flush();
        }
        ("POST", "/api/mobile/phone-notify") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 96 * 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let pkg = v.get("pkg").and_then(|s| s.as_str()).unwrap_or("").trim().chars().take(96).collect();
            let app_name = v.get("app").and_then(|s| s.as_str()).unwrap_or("手机通知").chars().take(48).collect();
            let title = v.get("title").and_then(|s| s.as_str()).unwrap_or("").chars().take(120).collect();
            let text = v.get("body").and_then(|s| s.as_str()).unwrap_or("").chars().take(400).collect();
            let code = v
                .get("code")
                .and_then(|s| s.as_str())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty() && s.len() <= 12);
            let device_name: String = v.get("device_name").and_then(|s| s.as_str()).unwrap_or("手机").chars().take(48).collect();
            let icon_png = v
                .get("icon_b64")
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 68 * 1024)
                .and_then(|b64| {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD.decode(b64).ok()
                })
                .filter(|bytes| !bytes.is_empty() && bytes.len() <= 48 * 1024);
            let sbn_key = v
                .get("sbn_key")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(160)
                .collect::<String>();
            let can_reply = v.get("can_reply").and_then(|b| b.as_bool()).unwrap_or(false);
            let client_key = client_key_for_req(&req, remote_ip);
            let is_trusted = matches!(mobile_auth_level(&req, &rt), MobileAuth::Trusted(_));
            if !sbn_key.is_empty() {
                rt.record_notif_owner(&sbn_key, &client_key);
            }
            let ip_str = remote_ip.to_string();
            rt.touch_mobile_client(&client_key, Some(&device_name), Some(&ip_str), Some(is_trusted), 0, None);
            let now_ts = chrono::Utc::now().timestamp();
            rt.note_diag(|d| d.last_notif_unix = now_ts);
            rt.push_event(LanEvent::PhoneNotification {
                pkg,
                app: app_name,
                title,
                body: text,
                code,
                device_name,
                icon_png,
                sbn_key,
                can_reply,
            });
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/phone-call") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let state = v
                .get("state")
                .and_then(|s| s.as_str())
                .unwrap_or("ended")
                .trim()
                .to_ascii_lowercase();
            let state = if state == "ringing" { "ringing".to_owned() } else { "ended".to_owned() };
            let caller = v
                .get("caller")
                .and_then(|s| s.as_str())
                .unwrap_or("未知来电")
                .trim()
                .chars()
                .take(64)
                .collect::<String>();
            let detail = v
                .get("detail")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            let now_ts = chrono::Utc::now().timestamp();
            rt.note_diag(|d| d.last_call_unix = now_ts);
            rt.push_event(LanEvent::PhoneCall { state, caller, detail });
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/phone-status") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 8192, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let dev_name: String = v.get("device_name").and_then(|s| s.as_str()).unwrap_or("手机").chars().take(48).collect();
            let now_ts = chrono::Utc::now().timestamp();
            let telem = super::PhoneTelemetry {
                device_name: dev_name.clone(),
                battery: v.get("battery").and_then(|n| n.as_u64()).unwrap_or(0).min(100) as u8,
                charging: v.get("charging").and_then(|b| b.as_bool()).unwrap_or(false),
                temp_c: v.get("temp_c").and_then(|n| n.as_f64()).map(|f| f as f32),
                root_ksu: v.get("root_ksu").and_then(|b| b.as_bool()).unwrap_or(false),
                updated_unix: now_ts,
                dnd: v.get("dnd").and_then(|b| b.as_bool()).unwrap_or(false),
            };
            let client_key = client_key_for_req(&req, remote_ip);
            let is_trusted = matches!(mobile_auth_level(&req, &rt), MobileAuth::Trusted(_));
            let ip_str = remote_ip.to_string();
            rt.touch_mobile_client(
                &client_key,
                Some(&dev_name),
                Some(&ip_str),
                Some(is_trusted),
                0,
                Some(telem.clone()),
            );
            if let Ok(mut g) = rt.phone_telemetry.lock() {
                *g = Some(telem);
            }
            rt.note_diag(|d| {
                d.last_heartbeat_unix = now_ts;
                if !dev_name.is_empty() {
                    d.mobile_name = dev_name;
                }
            });
            rt.notify_repaint();
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/commands") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let client_key = client_key_for_req(&req, remote_ip);
            let cmds: Vec<super::PhoneCommand> = rt.take_commands_for(&client_key);
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "commands": cmds }));
        }
        ("GET", "/api/mobile/state") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", rt.state_snapshot_json());
        }
        ("GET", "/api/mobile/remote/status") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let (is_trusted, trusted_name) = match auth {
                MobileAuth::Trusted(n) => (true, Some(n)),
                _ => (false, None),
            };
            let now_ts = chrono::Utc::now().timestamp();
            rt.last_remote_poll_unix.store(now_ts, Ordering::Release);
            if is_trusted {
                rt.last_trusted_presence_unix.store(now_ts, Ordering::Release);
                rt.trusted_away_signal.store(false, Ordering::Release);
            }
            rt.note_diag(|d| d.last_heartbeat_unix = now_ts);
            let guest_power = rt.cfg.lock().map(|c| c.mobile_power_control_for_guests).unwrap_or(false);
            let snap = rt.remote_snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut status_val = serde_json::to_value(&snap).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(map) = status_val.as_object_mut() {
                map.insert("is_trusted".to_owned(), serde_json::json!(is_trusted));
                map.insert("trusted_name".to_owned(), serde_json::json!(trusted_name));
                map.insert("can_power_control".to_owned(), serde_json::json!(is_trusted || guest_power));
                map.insert("mac".to_owned(), serde_json::json!(snap.mac_addr.as_deref().or(rt.primary_mac.as_deref())));
                map.insert("audio_listeners".to_owned(), serde_json::json!(rt.audio_hub.listener_count()));
                map.insert("audio_uplink_from".to_owned(), serde_json::json!(rt.audio_hub.uplink_from_name()));
                map.insert("audio_sync_delay_ms".to_owned(), serde_json::json!(rt.audio_hub.sync_delay_ms.load(Ordering::Acquire)));
                map.insert("screen_locked".to_owned(), serde_json::json!(crate::power_hangup::screen_locked_now()));
                map.insert("hangup_active".to_owned(), serde_json::json!(crate::power_hangup::is_active()));
                map.insert("unlock_helper_ready".to_owned(), serde_json::json!(crate::power_hangup::unlock_service_running()));
            }
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                status_val,
            );
        }
        ("GET", "/api/mobile/remote/media-cover") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let bytes = rt
                .media_cover_jpeg
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|(_, b)| b.clone()))
                .or_else(|| {
                    rt.synced_remote_media
                        .lock()
                        .ok()
                        .and_then(|g| g.as_ref().and_then(|st| st.cover_jpeg.clone()))
                });
            match bytes {
                Some(jpeg) if !jpeg.is_empty() => {
                    write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/jpeg", &jpeg);
                }
                _ => {
                    write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "no_cover" }));
                }
            }
        }
        ("GET", "/api/mobile/remote/media-lyrics") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let val = match super::current_local_lyrics() {
                Some((_, payload)) => serde_json::to_value(payload).unwrap_or_else(|_| {
                    serde_json::json!({ "noLyric": true, "lyricType": 0, "lyric": "" })
                }),
                None => serde_json::json!({ "noLyric": true, "lyricType": 0, "lyric": "" }),
            };
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", val);
        }
        ("POST", "/api/mobile/remote/brightness") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let pct = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("pct").and_then(|n| n.as_u64()))
                .unwrap_or(50)
                .min(100) as u8;
            rt.push_event(LanEvent::RemoteBrightness(pct));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "pct": pct }));
        }
        ("POST", "/api/mobile/island/pet") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let action = v.get("action").and_then(|s| s.as_str()).unwrap_or_default();
            if action == "say" {
                let text: String = v
                    .get("text")
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(120)
                    .collect();
                if text.is_empty() {
                    write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty_text" }));
                    return;
                }
                rt.push_event(LanEvent::RemotePetMessage(text));
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
                return;
            }
            if !matches!(
                action,
                "pat"
                    | "heart"
                    | "highfive"
                    | "poke"
                    | "cheer"
                    | "feed"
                    | "sleep"
                    | "travel_to_phone"
                    | "return_from_phone"
            ) {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                return;
            }
            rt.push_event(LanEvent::RemotePetInteract(action.to_owned()));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/island/pomo") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let action = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("action").and_then(|s| s.as_str()).map(str::to_owned))
                .unwrap_or_default();
            if !matches!(action.as_str(), "toggle" | "stop" | "reset" | "switch_phase") {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                return;
            }
            rt.push_event(LanEvent::RemotePomo(action));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/island/water") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let ml = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("ml").and_then(|n| n.as_u64()))
                .unwrap_or(250)
                .clamp(50, 1000) as u32;
            rt.push_event(LanEvent::RemoteWater(ml));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "ml": ml }));
        }
        ("POST", "/api/mobile/island/todo") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let action = v.get("action").and_then(|s| s.as_str()).unwrap_or("");
            match action {
                "add" => {
                    let text: String = v
                        .get("text")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(160)
                        .collect();
                    if text.is_empty() {
                        write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty_text" }));
                        return;
                    }
                    rt.push_event(LanEvent::RemoteTodo { action: "add".to_owned(), index: 0, text });
                    write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
                }
                "toggle" => {
                    let index = v.get("index").and_then(|n| n.as_u64()).unwrap_or(0) as usize;
                    rt.push_event(LanEvent::RemoteTodo { action: "toggle".to_owned(), index, text: String::new() });
                    write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
                }
                _ => {
                    write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                }
            }
        }
        ("POST", "/api/mobile/open-url") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let raw_url = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("url").and_then(|s| s.as_str()).map(|s| s.trim().to_owned()))
                .unwrap_or_default();
            let url = crate::clipboard::extract_first_url(&raw_url).unwrap_or(raw_url);
            let valid_scheme = url.starts_with("http://") || url.starts_with("https://");
            let has_ctrl = url.bytes().any(|b| b < 0x20 || b == 0x7F);
            if !valid_scheme || url.len() > 2048 || has_ctrl {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "invalid_url" }));
                return;
            }
            rt.push_event(LanEvent::RemoteOpenUrl(url));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/audio/clock") => {
            let t1 = super::audio_sync::audio_clock_us();
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let t0 = req.query.get("t0").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let t2 = super::audio_sync::audio_clock_us();
            write_json(
                &mut writer,
                "200 OK",
                serde_json::json!({
                    "t0": t0,
                    "t1": t1,
                    "t2": t2,
                    "sync_delay_ms": rt.audio_hub.sync_delay_ms.load(Ordering::Acquire),
                    "listeners": rt.audio_hub.listener_count(),
                    "source_muted": rt.audio_hub.source_muted.load(Ordering::Acquire),
                }),
            );
        }
        ("POST", "/api/mobile/audio/join") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let body = read_mobile_body(&mut reader, &req, 4096, tok).unwrap_or_default();
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let role = if v.get("role").and_then(|x| x.as_str()) == Some("uplink") {
                "uplink"
            } else {
                "listener"
            };
            let codec = match v
                .get("codec")
                .and_then(|x| x.as_str())
                .and_then(super::audio_sync::parse_codec_str)
            {
                Some(c) => c,
                None => rt.audio_hub.default_codec.load(Ordering::Acquire),
            };
            let client_key = client_key_for_req(&req, remote_ip);
            let dev_name = v
                .get("device_name")
                .and_then(|s| s.as_str())
                .map(str::to_owned)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| req_device_name(&req, &rt, &client_key, "手机"));
            let key = tok.map(derive_mobile_e2ee_key);
            let direct_udp = v.get("direct").and_then(|x| x.as_bool()).unwrap_or(false);
            if role == "uplink" {
                super::audio_on_remote_uplink_claim(&dev_name);
            }
            match rt.audio_hub.register_udp_session_mode(
                dev_name,
                "mobile",
                remote_ip.to_string(),
                codec,
                key,
                role,
                direct_udp,
            ) {
                Ok(info) => {
                    let mut val = serde_json::to_value(&info).unwrap_or_default();
                    if let Some(o) = val.as_object_mut() {
                        o.insert("ok".to_owned(), serde_json::json!(true));
                    }
                    write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", val);
                }
                Err(msg) => {
                    let status = if rt.audio_hub.is_enabled() { "429 Too Many Requests" } else { "403 Forbidden" };
                    write_mobile_json(&mut writer, &req, tok, &fp, status, serde_json::json!({ "ok": false, "error": msg }));
                }
            }
        }
        ("POST", "/api/mobile/audio/leave") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let body = read_mobile_body(&mut reader, &req, 1024, tok).unwrap_or_default();
            let sid = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("session_id").and_then(|x| x.as_u64()))
                .unwrap_or(0);
            if sid > 0 {
                rt.audio_hub.remove_udp_session(sid);
            }
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/audio/stream") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let enc_key = tok.map(derive_mobile_e2ee_key);
            let client_key = client_key_for_req(&req, remote_ip);
            let dev_name = req_device_name(&req, &rt, &client_key, "手机");
            serve_audio_stream(
                writer,
                &req,
                &rt,
                dev_name,
                "mobile",
                remote_ip.to_string(),
                enc_key,
                b"audio-stream",
                &fp,
                &stop,
            );
        }
        ("POST", "/api/mobile/audio/uplink") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let client_key = client_key_for_req(&req, remote_ip);
            let dev_name = req_device_name(&req, &rt, &client_key, "手机");
            super::audio_on_remote_uplink_claim(&dev_name);
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            serve_mobile_audio_uplink(reader, writer, &req, remote_ip, &rt, tok, &fp, &stop);
        }
        ("GET", "/api/mobile/audio/diag") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "lines": super::audio_diag_lines(),
                }),
            );
        }
        ("POST", "/api/mobile/audio/media") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let body = match read_mobile_body(&mut reader, &req, 2 * 1024 * 1024, tok) {
                Ok(b) => b,
                Err(e) => {
                    super::audio_sync::diag_log(format!("MEDIA_RX_ERR read={e}"));
                    write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                    return;
                }
            };
            match serde_json::from_slice::<super::SyncedSongInfo>(&body) {
                Ok(info) => super::update_synced_remote_media(info),
                Err(e) => super::audio_sync::diag_log(format!("MEDIA_RX_ERR json={e}")),
            }
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/audio/status") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let hub = rt.audio_hub.status_snapshot();
            let recv = rt.audio_receiver.status();
            let (host_name, cap_src, bcast_mode, send_muted, send_targets, listen_sources, sel_out, mo_en, mo_devs, local_off, host_gain, host_muted, peer_vols, peer_mutes) = {
                let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (
                    c.device_name.clone(),
                    c.audio_capture_source,
                    c.audio_broadcast_mode,
                    c.audio_send_muted,
                    c.audio_send_targets.clone(),
                    c.audio_listen_sources.clone(),
                    c.audio_output_device_id.clone(),
                    c.audio_multiout_enabled,
                    c.audio_multiout_devices.clone(),
                    c.audio_local_offset_ms,
                    c.audio_recv_gain_pct.min(150),
                    c.audio_recv_muted,
                    c.audio_peer_volumes.clone(),
                    c.audio_peer_mutes.clone(),
                )
            };
            let (local_role, local_role_label) = super::audio_symmetric_role_label();
            let mut synced_devices: Vec<serde_json::Value> = Vec::with_capacity(hub.listeners.len() + 2);
            synced_devices.push(serde_json::json!({
                "id": "host",
                "name": host_name,
                "kind": "pc",
                "role": "host",
                "transport": if hub.udp_port > 0 { "udp" } else { "tcp" },
                "udp_port": hub.udp_port,
                "codec": hub.default_codec,
                "capturing": hub.capturing,
                "source_muted": hub.source_muted,
                "peak": hub.host_peak,
                "gain_pct": host_gain,
                "muted": host_muted,
            }));
            for li in &hub.listeners {
                synced_devices.push(serde_json::to_value(li).unwrap_or_default());
            }
            if recv.active {
                let (rg, rm) = rt.audio_receiver.volume();
                synced_devices.push(serde_json::json!({
                    "id": format!("rx-{}", recv.peer_id),
                    "name": recv.peer_name,
                    "kind": "pc",
                    "role": "receiving",
                    "transport": recv.transport,
                    "codec": recv.codec,
                    "rtt_ms": recv.rtt_ms,
                    "buffered_ms": recv.buffered_ms,
                    "gain_pct": rg,
                    "muted": rm,
                }));
            }
            let online = super::online_peers();
            let mut peers_json = Vec::with_capacity(online.len());
            for p in &online {
                peers_json.push(serde_json::json!({
                    "device_id": p.id,
                    "name": p.name,
                    "platform": p.os,
                    "ip": p.addr,
                    "online": true,
                    "sending_to": send_targets.contains(&p.id),
                    "listening_from": listen_sources.contains(&p.id),
                    "peer_pushing_to_us": recv.active && recv.peer_id == p.id,
                    "gain_pct": peer_vols.get(&p.id).copied().unwrap_or(100).min(150),
                    "muted": peer_mutes.get(&p.id).copied().unwrap_or(false),
                }));
            }
            let mut inbound_senders = Vec::new();
            if hub.uplink_active && !hub.uplink_from.is_empty() {
                inbound_senders.push(hub.uplink_from.clone());
            }
            if recv.active && !recv.peer_name.is_empty() {
                inbound_senders.push(recv.peer_name.clone());
            }
            let outs = super::audio_list_output_devices();
            let ckey = client_key_for_req(&req, remote_ip);
            let offer_to_client = bcast_mode == 1
                || send_targets.iter().any(|t| t == &format!("mob:{ckey}") || t == &ckey);
            let now_playing = super::current_local_song_info(Some("skip"));
            let synced_media = super::current_synced_remote_song_info();
            let client_gain = peer_vols.get(&format!("mob:{ckey}")).copied().unwrap_or(100).min(150);
            let client_muted = peer_mutes.get(&format!("mob:{ckey}")).copied().unwrap_or(false);
            let client_role = super::config()
                .audio_peer_roles
                .get(&format!("mob:{ckey}"))
                .copied();
            let (prof_key, prof_name) = super::audio_active_output_profile_key();
            let active_bc = super::audio_active_broadcaster().map(|(id, name, epoch)| {
                serde_json::json!({ "id": id, "name": name, "epoch": epoch })
            });
            let mut status_json = serde_json::json!({
                "offer_to_client": offer_to_client,
                "active_broadcaster": active_bc,
                "local_role": local_role,
                "local_role_label": local_role_label,
                "capture_source": cap_src,
                "capture_pid": hub.capture_target_pid,
                "fec_enabled": hub.fec_enabled,
                "fec_recovered": hub.fec_recovered,
                "channel_role": hub.channel_role,
                "client_role": client_role,
                "eq_preset": hub.eq_preset,
                "bass_energy": hub.bass_energy,
                "auto_align": hub.auto_align,
                "safe_floor_ms": rt.audio_hub.uplink_safe_floor_ms(),
                "profile_key": prof_key,
                "profile_name": prof_name,
                "broadcast_mode": bcast_mode,
                "send_muted": send_muted,
                "send_targets": send_targets,
                "listen_sources": listen_sources,
                "inbound_senders": inbound_senders,
                "playback_device_id": sel_out,
                "multiout_enabled": mo_en,
                "multiout_devices": mo_devs,
                "local_offset_ms": local_off,
                "cal_pulse_active": rt.audio_hub.is_calibration_pulse_active(),
            });
            let status_tail = serde_json::json!({
                "host_gain_pct": host_gain,
                "host_muted": host_muted,
                "client_gain_pct": client_gain,
                "client_muted": client_muted,
                "now_playing": now_playing,
                "local_media": now_playing,
                "synced_media": synced_media,
                "peers": peers_json,
                "outputs": outs,
                "host": {
                    "name": host_name,
                    "capturing": hub.capturing,
                    "source_muted": hub.source_muted,
                    "udp_port": hub.udp_port,
                    "target_ms": hub.sync_delay_ms,
                    "codec": hub.default_codec,
                    "peak": hub.host_peak,
                    "gain_pct": host_gain,
                    "muted": host_muted,
                },
                "synced_devices": synced_devices,
                "hub": hub,
                "peer_recv": recv,
            });
            if let (Some(dst), Some(src)) = (status_json.as_object_mut(), status_tail.as_object()) {
                for (k, v) in src {
                    dst.insert(k.clone(), v.clone());
                }
            }
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                status_json,
            );
        }
        ("POST", "/api/mobile/audio/route") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("");
            match action {
                "set_mode" => {
                    let mode = v.get("mode").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
                    super::audio_set_broadcast_mode(mode);
                }
                "set_source" => {
                    let src = v.get("source").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
                    if src == 2 {
                        let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let name = v.get("app_name").and_then(|x| x.as_str()).unwrap_or("");
                        super::audio_set_capture_target_app(pid, name);
                    } else {
                        super::audio_set_capture_source(src);
                    }
                }
                "set_fec" => {
                    let en = v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
                    super::audio_set_fec_enabled(en);
                }
                "set_sound_fx" => {
                    let cur = super::config();
                    let role = v.get("role").and_then(|x| x.as_u64()).unwrap_or(cur.audio_channel_role as u64) as u8;
                    let eq = v.get("eq_preset").and_then(|x| x.as_u64()).unwrap_or(cur.audio_eq_preset as u64) as u8;
                    super::audio_set_sound_fx(role, eq);
                }
                "set_peer_role" => {
                    if let Some(pid) = v.get("peer_id").and_then(|x| x.as_str()) {
                        let role = v.get("role").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
                        if pid == "__self__" {
                            let ckey = client_key_for_req(&req, remote_ip);
                            let _ = super::audio_set_peer_role(&format!("mob:{ckey}"), role);
                        } else {
                            let _ = super::audio_set_peer_role(pid, role);
                        }
                    }
                }
                "set_send_muted" => {
                    let m = v.get("muted").and_then(|x| x.as_bool()).unwrap_or(false);
                    super::audio_set_send_muted(m);
                }
                "toggle_send_target" => {
                    if let Some(pid) = v.get("peer_id").and_then(|x| x.as_str()) {
                        super::audio_toggle_send_target(pid);
                    }
                }
                "toggle_listen_source" => {
                    if let Some(pid) = v.get("peer_id").and_then(|x| x.as_str()) {
                        super::audio_toggle_listen_source(pid);
                    }
                }
                "set_quality" => {
                    if let Some(ms) = v.get("sync_delay_ms").and_then(|x| x.as_u64()) {
                        let clamped = (ms as u16).clamp(
                            super::audio_sync::MIN_SYNC_DELAY_MS,
                            super::audio_sync::MAX_SYNC_DELAY_MS,
                        );
                        super::update_config(|c| c.audio_sync_delay_ms = clamped);
                        super::sync_audio_hub_from_config();
                    }
                }
                "set_playback_device" => {
                    if let Some(oid) = v.get("device_id").and_then(|x| x.as_str()) {
                        super::audio_set_output_device(oid);
                    }
                }
                "offer_audio" => {
                    let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
                    if let Some(fid) = v.get("from_id").and_then(|x| x.as_str()) {
                        if active {
                            let _ = super::audio_join_peer(fid);
                        } else if super::audio_peer_recv_status().peer_id == fid {
                            super::audio_leave_peer();
                        }
                    }
                }
                "set_device_volume" => {
                    let tid = v.get("target_id").and_then(|x| x.as_str()).unwrap_or("host");
                    let g = v.get("gain_pct").and_then(|x| x.as_u64()).unwrap_or(100) as u16;
                    let m = v.get("muted").and_then(|x| x.as_bool()).unwrap_or(false);
                    super::audio_set_device_volume(tid, g, m);
                }
                "set_offset" => {
                    if let Some(off) = v.get("offset_ms").and_then(|x| x.as_i64()) {
                        super::audio_set_local_offset_ms(off as i16);
                    }
                }
                "cal_pulse" => {
                    let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(true);
                    if active {
                        rt.audio_hub.start_calibration_pulse(8);
                    } else {
                        rt.audio_hub.stop_calibration_pulse();
                    }
                }
                "stop_all" => {
                    super::audio_set_broadcast_mode(0);
                    super::audio_kick_all();
                    super::audio_leave_peer();
                }
                _ => {}
            }
            let (role, role_label) = super::audio_symmetric_role_label();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "local_role": role,
                    "local_role_label": role_label,
                }),
            );
        }
        ("GET", "/api/mobile/audio/outputs") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let devices = super::audio_list_output_devices();
            let default_id = super::audio_default_output_device_id().unwrap_or_default();
            let (selected_id, mo_en, mo_devs) = {
                let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (
                    c.audio_output_device_id.clone(),
                    c.audio_multiout_enabled,
                    c.audio_multiout_devices.clone(),
                )
            };
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "default_id": default_id,
                    "selected_id": selected_id,
                    "multiout_enabled": mo_en,
                    "multiout_devices": mo_devs,
                    "devices": devices,
                }),
            );
        }
        ("POST", "/api/mobile/audio/config") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let mut changed = false;
            let (mut enabled, mut delay_ms, mut codec) = {
                let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (c.audio_share_enabled, c.audio_sync_delay_ms, c.audio_default_codec)
            };
            if let Some(d) = v.get("sync_delay_ms").and_then(|x| x.as_u64()) {
                delay_ms = (d as u16).clamp(
                    super::audio_sync::MIN_SYNC_DELAY_MS,
                    super::audio_sync::MAX_SYNC_DELAY_MS,
                );
                changed = true;
            }
            if let Some(cs) = v.get("codec").and_then(|x| x.as_str()) {
                codec = super::audio_sync::parse_codec_str(cs)
                    .unwrap_or(super::audio_sync::CODEC_PCM);
                changed = true;
            }
            if let Some(en) = v.get("enabled").and_then(|x| x.as_bool()) {
                enabled = en;
                changed = true;
            }
            if let Some(oid) = v.get("output_device_id").and_then(|x| x.as_str()) {
                let clean = oid.trim().to_owned();
                if let Ok(mut c) = rt.cfg.lock() {
                    c.audio_output_device_id = clean.clone();
                    if !cfg!(test) {
                        c.save();
                    }
                }
                rt.audio_hub.set_output_device_id(&clean);
                rt.audio_receiver.set_output_device_id(&clean);
            }
            if v.get("multiout_enabled").is_some() || v.get("multiout_devices").is_some() {
                let (mut mo_en, mut mo_devs) = {
                    let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                    (c.audio_multiout_enabled, c.audio_multiout_devices.clone())
                };
                if let Some(me) = v.get("multiout_enabled").and_then(|x| x.as_bool()) {
                    mo_en = me;
                }
                if let Some(arr) = v.get("multiout_devices") {
                    if let Ok(parsed) = serde_json::from_value::<Vec<super::audio_sync::MultiOutDeviceCfg>>(arr.clone()) {
                        mo_devs = parsed;
                    }
                }
                if let Ok(mut c) = rt.cfg.lock() {
                    c.audio_multiout_enabled = mo_en;
                    c.audio_multiout_devices = mo_devs.clone();
                    if !cfg!(test) {
                        c.save();
                    }
                }
                rt.audio_hub.configure_multiout(mo_en, &mo_devs);
            }
            if changed {
                if let Ok(mut c) = rt.cfg.lock() {
                    c.audio_share_enabled = enabled;
                    c.audio_sync_delay_ms = delay_ms;
                    c.audio_default_codec = codec;
                    if !cfg!(test) {
                        c.save();
                    }
                }
                rt.audio_hub.apply_config(enabled, delay_ms, codec);
            }
            if let Some(kid) = v.get("kick_id").and_then(|x| x.as_str()) {
                if kid == "all" {
                    rt.audio_hub.kick_all();
                } else if !kid.trim().is_empty() {
                    rt.audio_hub.kick_listener(kid.trim());
                }
            }
            if v.get("stop_uplink").and_then(|x| x.as_bool()) == Some(true) {
                rt.audio_hub.stop_uplink();
            }
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "hub": rt.audio_hub.status_snapshot() }),
            );
        }
        ("GET", "/api/mobile/audio/apps") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let apps = super::audio_list_active_apps();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "apps": apps }),
            );
        }
        ("POST", "/api/mobile/audio/chirp-probe") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            match super::audio_trigger_chirp_probe() {
                Ok(mode) => write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "200 OK",
                    serde_json::json!({ "ok": true, "mode": mode }),
                ),
                Err(msg) => write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "400 Bad Request",
                    serde_json::json!({ "ok": false, "error": msg }),
                ),
            }
        }
        ("POST", "/api/mobile/audio/auto-align") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            super::audio_start_auto_align();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "auto_align": rt.audio_hub.auto_align_status() }),
            );
        }
        ("GET", "/api/peer/audio/media") => {
            if verify_peer_audio_request(&req, remote_ip, &rt).is_none() {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            }
            let known = req.query.get("cover_hash").map(String::as_str);
            let info = super::current_local_song_info(known);
            write_json(&mut writer, "200 OK", serde_json::to_value(&info).unwrap_or_default());
        }
        ("POST", "/api/peer/audio/media-cmd") => {
            if verify_peer_audio_request(&req, remote_ip, &rt).is_none() {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            }
            let body = read_bounded_body(&mut reader, req.content_length.min(1024), 1024).unwrap_or_default();
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
            if matches!(action.as_str(), "toggle" | "play_pause" | "next" | "prev") {
                rt.push_event(super::LanEvent::RemoteMediaCmd(action));
                write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
            } else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false, "error": "bad_action" }));
            }
        }
        ("GET", "/api/peer/audio/clock") => {
            let t1 = super::audio_sync::audio_clock_us();
            if verify_peer_audio_request(&req, remote_ip, &rt).is_none() {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            }
            let t0 = req.query.get("t0").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let t2 = super::audio_sync::audio_clock_us();
            write_json(
                &mut writer,
                "200 OK",
                serde_json::json!({
                    "t0": t0,
                    "t1": t1,
                    "t2": t2,
                    "sync_delay_ms": rt.audio_hub.sync_delay_ms.load(Ordering::Acquire),
                }),
            );
        }
        ("POST", "/api/peer/audio/join") => {
            let Some(peer) = verify_peer_audio_request(&req, remote_ip, &rt) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let body = read_bounded_body(&mut reader, req.content_length.min(2048), 2048).unwrap_or_default();
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let codec = v
                .get("codec")
                .and_then(|x| x.as_str())
                .and_then(super::audio_sync::parse_codec_str)
                .unwrap_or_else(|| rt.audio_hub.default_codec.load(Ordering::Acquire));
            let direct_udp = v.get("direct").and_then(|x| x.as_bool()).unwrap_or(false);
            match rt.audio_hub.register_udp_session_mode(
                peer.name,
                "pc",
                remote_ip.to_string(),
                codec,
                Some(psk),
                "listener",
                direct_udp,
            ) {
                Ok(info) => {
                    let mut val = serde_json::to_value(&info).unwrap_or_default();
                    if let Some(o) = val.as_object_mut() {
                        o.insert("ok".to_owned(), serde_json::json!(true));
                    }
                    write_json(&mut writer, "200 OK", val);
                }
                Err(msg) => write_json(&mut writer, "403 Forbidden", serde_json::json!({ "ok": false, "error": msg })),
            }
        }
        ("POST", "/api/peer/audio/leave") => {
            if verify_peer_audio_request(&req, remote_ip, &rt).is_none() {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            }
            let body = read_bounded_body(&mut reader, req.content_length.min(1024), 1024).unwrap_or_default();
            let sid = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("session_id").and_then(|x| x.as_u64()))
                .unwrap_or(0);
            if sid > 0 {
                rt.audio_hub.remove_udp_session(sid);
            }
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/peer/audio/route") => {
            let Some(peer) = verify_peer_audio_request(&req, remote_ip, &rt) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let body = read_bounded_body(&mut reader, req.content_length.min(2048), 2048).unwrap_or_default();
            let v = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("");
            let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
            match action {
                "yield_broadcast" => {
                    let bid = v.get("broadcaster_id").and_then(|x| x.as_str()).unwrap_or("");
                    let from = v.get("from").and_then(|x| x.as_str()).unwrap_or(&peer.name);
                    super::audio_yield_local_broadcast(bid, from);
                }
                "offer_audio" => {
                    super::audio_sync::diag_log(format!(
                        "PEER_ROUTE_RX action=offer_audio active={active} from={} ip={remote_ip}",
                        peer.name
                    ));
                    if active {
                        // 已认证信任电脑显式「📤 发给它」或开启广播：无条件让出本地旧广播并立即加入收听
                        super::update_config(|c| {
                            c.audio_broadcast_mode = 0;
                            c.audio_send_targets.clear();
                            if !c.audio_listen_sources.contains(&peer.id) {
                                c.audio_listen_sources.push(peer.id.clone());
                            }
                        });
                        rt.audio_hub.kick_all_listeners();
                        rt.audio_hub.stop_uplink();
                        if !cfg!(test) {
                            let _ = super::audio_join_peer(&peer.id);
                        }
                    } else {
                        super::update_config(|c| {
                            c.audio_listen_sources.retain(|x| x != &peer.id);
                        });
                        if super::audio_peer_recv_status().peer_id == peer.id {
                            super::audio_leave_peer();
                        }
                    }
                    super::sync_audio_hub_from_config();
                    rt.notify_repaint();
                }
                "request_audio" => {
                    super::update_config(|c| {
                        if active {
                            c.audio_share_enabled = true;
                            if !c.audio_send_targets.contains(&peer.id) {
                                c.audio_send_targets.push(peer.id.clone());
                            }
                            if c.audio_broadcast_mode == 2 {
                                c.audio_broadcast_mode = 0;
                            }
                        } else {
                            c.audio_send_targets.retain(|x| x != &peer.id);
                        }
                    });
                    super::sync_audio_hub_from_config();
                    rt.notify_repaint();
                }
                "set_volume" => {
                    let g = v.get("gain_pct").and_then(|x| x.as_u64()).unwrap_or(100) as u16;
                    let m = v.get("muted").and_then(|x| x.as_bool()).unwrap_or(false);
                    super::audio_set_recv_volume(g, m);
                }
                "set_offset" => {
                    if let Some(off) = v.get("offset_ms").and_then(|x| x.as_i64()) {
                        super::audio_set_local_offset_ms(off as i16);
                    }
                }
                "set_sound_fx" => {
                    let cur = super::config();
                    let role = v.get("role").and_then(|x| x.as_u64()).unwrap_or(cur.audio_channel_role as u64) as u8;
                    let eq = v.get("eq_preset").and_then(|x| x.as_u64()).unwrap_or(cur.audio_eq_preset as u64) as u8;
                    super::audio_set_sound_fx(role, eq);
                }
                _ => {}
            }
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/peer/audio/stream") => {
            let Some(peer) = verify_peer_audio_request(&req, remote_ip, &rt) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let fp = device_fp(&rt);
            serve_audio_stream(
                writer,
                &req,
                &rt,
                peer.name,
                "pc",
                remote_ip.to_string(),
                Some(psk),
                b"peer-audio-stream",
                &fp,
                &stop,
            );
        }
        ("GET", "/api/mobile/remote/screen-stream") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            serve_screen_stream(writer, &req, tok, &fp);
        }
        ("GET", "/api/mobile/snippets") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let list: Vec<serde_json::Value> = crate::clipboard::snippets_snapshot()
                .into_iter()
                .map(|s| serde_json::json!({ "id": s.id, "title": s.title, "trigger": s.trigger, "body": s.body }))
                .collect();
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "snippets": list }));
        }
        ("POST", "/api/mobile/snippets") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 16 * 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("");
            match action {
                "add" => {
                    let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
                    let trig = v.get("trigger").and_then(|x| x.as_str()).unwrap_or("");
                    let text = v.get("body").and_then(|x| x.as_str()).unwrap_or("");
                    match crate::clipboard::add_snippet(title, trig, text) {
                        Ok(s) => write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "id": s.id })),
                        Err(e) => write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "ok": false, "error": e })),
                    }
                }
                "remove" => {
                    let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                    let ok = crate::clipboard::remove_snippet(id);
                    write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": ok }));
                }
                "paste" => {
                    let raw = if let Some(b) = v.get("body").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                        Some(b.to_owned())
                    } else if let Some(id) = v.get("id").and_then(|x| x.as_str()) {
                        crate::clipboard::snippets_snapshot().into_iter().find(|s| s.id == id).map(|s| s.body)
                    } else {
                        None
                    };
                    let Some(tmpl) = raw else {
                        write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "not_found" }));
                        return;
                    };
                    let latest = rt.recent_clips.lock().ok().and_then(|q| q.first().map(|c| c.text.clone())).unwrap_or_default();
                    let expanded = crate::clipboard::expand_snippet_with_clipboard(&tmpl, chrono::Local::now(), &latest);
                    rt.push_event(LanEvent::CameraPasteText { text: expanded.clone(), auto_paste: true });
                    write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "text": expanded }));
                }
                _ => write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" })),
            }
        }
        ("POST", "/api/mobile/remote/laser") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let x = (v.get("x").and_then(|n| n.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0) * 10000.0).round() as u16;
            let y = (v.get("y").and_then(|n| n.as_f64()).unwrap_or(0.5).clamp(0.0, 1.0) * 10000.0).round() as u16;
            let visible = v.get("visible").and_then(|b| b.as_bool()).unwrap_or(false);
            let mon = v.get("monitor").and_then(|n| n.as_u64()).unwrap_or(0) as usize;
            super::screen_stream::update_laser_pointer(x, y, visible, mon);
            let (udp_port, udp_key) = if visible {
                super::screen_stream::laser_udp_endpoint()
            } else {
                (0, 0)
            };
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "active": super::screen_stream::is_laser_active(),
                    "udp_port": udp_port,
                    "udp_key": udp_key,
                }),
            );
        }
        ("GET", "/api/mobile/remote/watcher") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let st = super::screen_stream::watcher_status();
            let has_snap = super::screen_stream::watcher_snapshot_jpeg().is_some();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "watcher": st, "has_snapshot": has_snap }),
            );
        }
        ("POST", "/api/mobile/remote/watcher") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("start");
            let st = if action == "stop" {
                super::screen_stream::stop_screen_watcher();
                super::screen_stream::watcher_status()
            } else {
                let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("still");
                let secs = v.get("still_secs").and_then(|x| x.as_u64()).unwrap_or(10) as u16;
                let mon = v.get("monitor").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                super::screen_stream::start_screen_watcher(mode, secs, mon)
            };
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "watcher": st }));
        }
        ("GET", "/api/mobile/remote/watcher-snapshot") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            match super::screen_stream::watcher_snapshot_jpeg() {
                Some(bytes) if !bytes.is_empty() => {
                    write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/jpeg", &bytes);
                }
                _ => write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "no_snapshot" })),
            }
        }
        ("POST", "/api/mobile/remote/camera-paste") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(&mut writer, &req, tok, &fp, "403 Forbidden", serde_json::json!({ "error": "trust_required" }));
                return;
            }
            let mode = req.query.get("mode").map(String::as_str).unwrap_or("image");
            let auto_paste = req.query.get("auto_paste").map(String::as_str) != Some("0");
            let Ok(body) = read_mobile_body(&mut reader, &req, 12 * 1024 * 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            if body.is_empty() {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty_image" }));
                return;
            }
            if mode == "ocr" {
                match crate::ocr::recognize_image_bytes(&body) {
                    Ok(text) => {
                        rt.push_event(LanEvent::CameraPasteText { text: text.clone(), auto_paste });
                        write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "mode": "ocr", "text": text }));
                    }
                    Err(e) => {
                        write_mobile_json(&mut writer, &req, tok, &fp, "422 Unprocessable Entity", serde_json::json!({ "ok": false, "error": e }));
                    }
                }
            } else {
                let png_bytes = if body.starts_with(b"\x89PNG") {
                    body
                } else if let Ok(img) = image::load_from_memory(&body) {
                    let mut out = Vec::new();
                    if img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).is_ok() {
                        out
                    } else {
                        body
                    }
                } else {
                    body
                };
                rt.push_event(LanEvent::CameraPasteImage { png_bytes, auto_paste });
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "mode": "image" }));
            }
        }
        ("POST", "/api/mobile/remote/proximity") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(&mut writer, &req, tok, &fp, "403 Forbidden", serde_json::json!({ "error": "trust_required" }));
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let present = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("present").and_then(|b| b.as_bool()))
                .unwrap_or(true);
            let now_ts = chrono::Utc::now().timestamp();
            if present {
                rt.last_trusted_presence_unix.store(now_ts, Ordering::Release);
                rt.trusted_away_signal.store(false, Ordering::Release);
            } else {
                rt.trusted_away_signal.store(true, Ordering::Release);
            }
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "present": present }));
        }
        ("POST", "/api/mobile/remote/ai-prompt") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(&mut writer, &req, tok, &fp, "403 Forbidden", serde_json::json!({ "error": "trust_required" }));
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 16 * 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let prompt: String = v
                .get("prompt")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(2000)
                .collect();
            if prompt.is_empty() {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty_prompt" }));
                return;
            }
            let tool = v.get("tool").and_then(|s| s.as_str()).unwrap_or("").to_owned();
            let project = v.get("project").and_then(|s| s.as_str()).unwrap_or("").to_owned();
            let pid = v.get("pid").and_then(|n| n.as_u64()).map(|n| n as u32);
            let auto_enter = v.get("auto_enter").and_then(|b| b.as_bool()).unwrap_or(false);
            rt.push_event(LanEvent::RemoteAiPrompt { tool, project, pid, prompt, auto_enter });
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/remote/ai-quota-refresh") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            rt.push_event(LanEvent::RemoteQuotaRefresh);
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/remote/mixer") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "apps": super::audio_list_app_volumes(),
                }),
            );
        }
        ("POST", "/api/mobile/remote/mixer") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let pid = v.get("pid").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            let vol = v.get("volume_pct").and_then(|x| x.as_u64()).map(|n| n.min(100) as u8);
            let muted = v.get("muted").and_then(|x| x.as_bool());
            let applied = super::audio_set_app_volume(pid, vol, muted);
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "applied": applied,
                    "apps": super::audio_list_app_volumes(),
                }),
            );
        }
        ("GET", "/api/mobile/remote/monitors") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let (input_udp_port, input_udp_key, native_touch) = if matches!(auth, MobileAuth::Trusted(_)) {
                let (p, k) = super::screen_stream::remote_input_udp_endpoint();
                (p, k, super::screen_stream::is_native_touch_available())
            } else {
                (0, 0, false)
            };
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "monitors": super::screen_stream::enumerate_monitors(),
                    "privacy_active": super::screen_stream::is_privacy_curtain_active(),
                    "input_udp_port": input_udp_port,
                    "input_udp_key": input_udp_key,
                    "native_touch": native_touch,
                }),
            );
        }
        ("POST", "/api/mobile/remote/privacy") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 1024, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let enabled = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()))
                .unwrap_or(false);
            let active = super::screen_stream::set_privacy_curtain(enabled);
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "enabled": active }),
            );
        }
        ("GET", "/api/mobile/remote/screenshot") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            let max_w = req
                .query
                .get("max_w")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1280)
                .clamp(320, 1920);
            let monitor_idx = req
                .query
                .get("monitor")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0)
                .min(15);
            match super::screen_stream::capture_single_jpeg_for_monitor(monitor_idx, max_w, 72) {
                Ok(jpeg) => {
                    write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/jpeg", &jpeg);
                }
                Err(msg) => {
                    write_mobile_json(
                        &mut writer,
                        &req,
                        tok,
                        &fp,
                        "500 Internal Server Error",
                        serde_json::json!({ "error": msg }),
                    );
                }
            }
        }
        ("POST", "/api/mobile/trust/request") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "200 OK",
                    serde_json::json!({
                        "ok": true,
                        "status": "approved",
                        "already_trusted": true,
                        "token": tok.unwrap_or(""),
                    }),
                );
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let name = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("name").and_then(|s| s.as_str()).map(str::to_owned))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "我的手机".to_owned());
            let req_id = random_hex(6);
            let ip_str = remote_ip.to_string();
            let pending = super::PendingTrustRequest {
                id: req_id.clone(),
                name: name.clone(),
                ip: ip_str.clone(),
                created_at: chrono::Local::now().format("%H:%M").to_string(),
                status: "pending".to_owned(),
                issued_token: None,
            };
            if let Ok(mut g) = rt.pending_trusts.lock() {
                g.retain(|r| r.status == "pending" && r.ip != ip_str);
                g.push(pending);
            }
            rt.push_event(LanEvent::TrustRequestReceived {
                req_id: req_id.clone(),
                name,
                ip: ip_str,
            });
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "request_id": req_id }));
        }
        ("GET", "/api/mobile/trust/poll") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let req_id = req.query.get("id").map(String::as_str).unwrap_or("");
            let found = rt.pending_trusts.lock().ok().and_then(|g| g.iter().find(|r| r.id == req_id).cloned());
            match found {
                Some(r) => write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "200 OK",
                    serde_json::json!({ "status": r.status, "token": r.issued_token }),
                ),
                None => write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "status": "missing" })),
            }
        }
        ("POST", "/api/mobile/remote/media") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let parsed = serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
            let action = parsed
                .get("action")
                .and_then(|a| a.as_str())
                .unwrap_or_default();
            if action == "set_volume" {
                let pct = parsed
                    .get("volume")
                    .and_then(|n| n.as_u64())
                    .unwrap_or(50)
                    .min(100) as u8;
                rt.push_event(LanEvent::RemoteVolume(pct));
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "volume": pct }));
                return;
            }
            if action == "seek" {
                let secs = parsed
                    .get("position_ms")
                    .and_then(|n| n.as_f64())
                    .map(|ms| ms / 1000.0)
                    .or_else(|| parsed.get("position_secs").and_then(|n| n.as_f64()))
                    .unwrap_or(0.0)
                    .max(0.0);
                rt.push_event(LanEvent::RemoteSeek(secs));
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "position_secs": secs }));
                return;
            }
            if !matches!(action, "play_pause" | "next" | "prev" | "vol_up" | "vol_down" | "mute") {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                return;
            }
            rt.push_event(LanEvent::RemoteMedia(action.to_owned()));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/remote/ai-ask") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let ask_id = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
            let decision = v.get("action").and_then(|x| x.as_str()).unwrap_or("");
            if ask_id == 0 || !matches!(decision, "allow" | "deny") {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_params" }));
                return;
            }
            rt.push_event(LanEvent::RemoteAiAsk {
                ask_id,
                action: decision.to_owned(),
            });
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/mobile/remote/power") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let guest_power = rt.cfg.lock().map(|c| c.mobile_power_control_for_guests).unwrap_or(false);
            if !matches!(auth, MobileAuth::Trusted(_)) && !guest_power {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let action = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("action").and_then(|a| a.as_str()).map(str::to_owned))
                .unwrap_or_default();
            if !matches!(
                action.as_str(),
                "screen_off"
                    | "lock"
                    | "sleep"
                    | "mute_and_lock"
                    | "shutdown"
                    | "hangup_on"
                    | "hangup_off"
                    | "hangup_toggle"
                    | "wake"
            ) {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                return;
            }
            if !cfg!(test) {
                match action.as_str() {
                    "screen_off" | "hangup_on" => {
                        let _ = crate::power_hangup::set_active(true);
                        rt.bump_sse();
                    }
                    "hangup_off" => {
                        let _ = crate::power_hangup::set_active(false);
                        rt.bump_sse();
                    }
                    "hangup_toggle" => {
                        let next = !crate::power_hangup::is_active();
                        let _ = crate::power_hangup::set_active(next);
                        rt.bump_sse();
                    }
                    "wake" => {
                        crate::power_hangup::wake_display();
                        rt.bump_sse();
                    }
                    "lock" | "mute_and_lock" | "sleep" | "shutdown" => {
                        if crate::power_hangup::is_active() {
                            let _ = crate::power_hangup::set_active(false);
                            rt.bump_sse();
                        }
                    }
                    _ => {}
                }
            }
            rt.push_event(LanEvent::RemotePower(action));
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "hangup_active": crate::power_hangup::is_active(),
                    "screen_locked": crate::power_hangup::screen_locked_now(),
                }),
            );
        }
        ("POST", "/api/mobile/remote/unlock") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            if !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            if !rt.check_rate_limit(remote_ip) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "429 Too Many Requests",
                    serde_json::json!({ "error": "rate_limited" }),
                );
                return;
            }
            let Ok(body) = read_mobile_body(&mut reader, &req, 2048, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let parsed_body = serde_json::from_slice::<serde_json::Value>(&body).ok();
            let cred_type = crate::power_hangup::UnlockCredType::from_str_opt(
                parsed_body
                    .as_ref()
                    .and_then(|v| v.get("cred_type").and_then(|c| c.as_str()))
                    .unwrap_or("auto"),
            );
            let mut pwd = parsed_body
                .as_ref()
                .and_then(|v| v.get("password").and_then(|p| p.as_str()).map(str::to_owned))
                .unwrap_or_default();
            drop(parsed_body);
            if pwd.len() > 256 {
                let pbytes = unsafe { pwd.as_bytes_mut() };
                crate::power_hangup::zeroize_bytes(pbytes);
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "password_too_long" }));
                return;
            }
            let outcome = if cfg!(test) {
                crate::power_hangup::UnlockOutcome::WokeOnly { helper_ready: false }
            } else {
                crate::power_hangup::request_remote_unlock(&pwd, cred_type)
            };
            let pbytes = unsafe { pwd.as_bytes_mut() };
            crate::power_hangup::zeroize_bytes(pbytes);
            rt.bump_sse();
            let resp = match outcome {
                crate::power_hangup::UnlockOutcome::AlreadyUnlocked => serde_json::json!({
                    "ok": true, "woke": true, "unlocked": true, "already_unlocked": true,
                    "helper_ready": crate::power_hangup::unlock_service_running(),
                }),
                crate::power_hangup::UnlockOutcome::WokeOnly { helper_ready } => serde_json::json!({
                    "ok": true, "woke": true, "unlocked": false, "already_unlocked": false,
                    "helper_ready": helper_ready,
                }),
                crate::power_hangup::UnlockOutcome::Unlocked { mode } => serde_json::json!({
                    "ok": true, "woke": true, "unlocked": true, "already_unlocked": false,
                    "mode": mode, "helper_ready": true,
                }),
                crate::power_hangup::UnlockOutcome::StillLocked { mode } => serde_json::json!({
                    "ok": false, "woke": true, "unlocked": false, "already_unlocked": false,
                    "mode": mode, "helper_ready": true, "code": "still_locked", "error": "still_locked",
                }),
                crate::power_hangup::UnlockOutcome::OptionNotAvailable { code, message } => serde_json::json!({
                    "ok": false, "woke": true, "unlocked": false, "already_unlocked": false,
                    "helper_ready": true, "code": code, "error": message,
                }),
                crate::power_hangup::UnlockOutcome::HelperNotInstalled => serde_json::json!({
                    "ok": false, "woke": true, "unlocked": false, "already_unlocked": false,
                    "helper_ready": false, "code": "helper_not_installed", "error": "helper_not_installed",
                }),
                crate::power_hangup::UnlockOutcome::Error(err) => serde_json::json!({
                    "ok": false, "woke": true, "unlocked": false, "already_unlocked": false,
                    "helper_ready": crate::power_hangup::unlock_service_running(), "code": "error", "error": err,
                }),
            };
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", resp);
        }
        ("POST", "/api/mobile/remote/input") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let Ok(body) = read_mobile_body(&mut reader, &req, 4096, tok) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_json" }));
                return;
            };
            let kind = v.get("kind").and_then(|s| s.as_str()).unwrap_or("");
            if matches!(kind, "abs_click" | "move_abs" | "touch_frame") && !matches!(auth, MobileAuth::Trusted(_)) {
                write_mobile_json(
                    &mut writer,
                    &req,
                    tok,
                    &fp,
                    "403 Forbidden",
                    serde_json::json!({ "error": "trust_required" }),
                );
                return;
            }
            let ev = match kind {
                "move" => {
                    let dx = v.get("dx").and_then(|n| n.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
                    let dy = v.get("dy").and_then(|n| n.as_i64()).unwrap_or(0).clamp(-400, 400) as i32;
                    if dx == 0 && dy == 0 {
                        None
                    } else {
                        Some(super::RemoteInputEvent::Move { dx, dy })
                    }
                }
                "click" => {
                    let btn = v.get("button").and_then(|s| s.as_str()).unwrap_or("left");
                    if matches!(btn, "left" | "right" | "double") {
                        Some(super::RemoteInputEvent::Click { button: btn.to_owned() })
                    } else {
                        None
                    }
                }
                "move_abs" => {
                    let x = v.get("x").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let y = v.get("y").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let monitor = v.get("monitor").and_then(|n| n.as_u64()).unwrap_or(0).min(15) as usize;
                    match (x, y) {
                        (Some(xv), Some(yv)) if (0.0..=1.0).contains(&xv) && (0.0..=1.0).contains(&yv) => {
                            Some(super::RemoteInputEvent::MoveAbs {
                                x_bp: (xv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                y_bp: (yv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                monitor,
                            })
                        }
                        _ => None,
                    }
                }
                "abs_click" => {
                    let x = v.get("x").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let y = v.get("y").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let btn = v.get("button").and_then(|s| s.as_str()).unwrap_or("left");
                    let monitor = v.get("monitor").and_then(|n| n.as_u64()).unwrap_or(0).min(15) as usize;
                    match (x, y) {
                        (Some(xv), Some(yv)) if (0.0..=1.0).contains(&xv) && (0.0..=1.0).contains(&yv) && matches!(btn, "left" | "right" | "double") => {
                            Some(super::RemoteInputEvent::AbsClick {
                                x_bp: (xv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                y_bp: (yv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                button: btn.to_owned(),
                                monitor,
                            })
                        }
                        _ => None,
                    }
                }
                "mouse_down" => {
                    let btn = v.get("button").and_then(|s| s.as_str()).unwrap_or("left");
                    if matches!(btn, "left" | "right") {
                        Some(super::RemoteInputEvent::MouseDown { button: btn.to_owned() })
                    } else {
                        None
                    }
                }
                "mouse_up" => {
                    let btn = v.get("button").and_then(|s| s.as_str()).unwrap_or("left");
                    if matches!(btn, "left" | "right") {
                        Some(super::RemoteInputEvent::MouseUp { button: btn.to_owned() })
                    } else {
                        None
                    }
                }
                "scroll" => {
                    let dy = v.get("dy").and_then(|n| n.as_i64()).unwrap_or(0).clamp(-1200, 1200) as i32;
                    if dy == 0 { None } else { Some(super::RemoteInputEvent::Scroll { dy }) }
                }
                "hscroll" => {
                    let dx = v.get("dx").and_then(|n| n.as_i64()).unwrap_or(0).clamp(-1200, 1200) as i32;
                    if dx == 0 { None } else { Some(super::RemoteInputEvent::HScroll { dx }) }
                }
                "touch_frame" => {
                    let monitor = v.get("monitor").and_then(|n| n.as_u64()).unwrap_or(0).min(15) as usize;
                    let contacts: Vec<super::TouchContact> = v
                        .get("contacts")
                        .and_then(|a| a.as_array())
                        .map(|arr| {
                            arr.iter()
                                .take(5)
                                .filter_map(|item| {
                                    let id = item.get("id").and_then(|n| n.as_u64()).unwrap_or(0).min(255) as u8;
                                    let state = item.get("state").and_then(|n| n.as_u64()).unwrap_or(1).min(3) as u8;
                                    let parse_bp = |bp_key: &str, f_key: &str| -> Option<u16> {
                                        if let Some(bp) = item.get(bp_key).and_then(|n| n.as_u64()) {
                                            Some(bp.min(10000) as u16)
                                        } else {
                                            item.get(f_key)
                                                .and_then(|n| n.as_f64())
                                                .filter(|n| n.is_finite())
                                                .map(|f| (f.clamp(0.0, 1.0) * 10000.0).round() as u16)
                                        }
                                    };
                                    let x_bp = parse_bp("x_bp", "x")?;
                                    let y_bp = parse_bp("y_bp", "y")?;
                                    Some(super::TouchContact { id, state, x_bp, y_bp })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if contacts.is_empty() {
                        None
                    } else {
                        Some(super::RemoteInputEvent::TouchFrame { monitor, contacts })
                    }
                }
                "combo" => {
                    let mods: Vec<String> = v
                        .get("mods")
                        .and_then(|a| a.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str())
                                .filter(|m| matches!(*m, "ctrl" | "shift" | "alt" | "win"))
                                .take(4)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    let key = v.get("key").and_then(|s| s.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                    let valid_key = (key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric()))
                        || matches!(
                            key.as_str(),
                            "esc" | "tab" | "enter" | "backspace" | "delete" | "del" | "space"
                                | "up" | "down" | "left" | "right" | "home" | "end"
                                | "page_up" | "page_down"
                                | "f1" | "f2" | "f3" | "f4" | "f5" | "f6"
                                | "f7" | "f8" | "f9" | "f10" | "f11" | "f12"
                        );
                    if valid_key {
                        Some(super::RemoteInputEvent::Combo { mods, key })
                    } else {
                        None
                    }
                }
                "key" => {
                    let code = v.get("code").and_then(|s| s.as_str()).unwrap_or("");
                    if matches!(
                        code,
                        "page_up"
                            | "page_down"
                            | "f1" | "f2" | "f3" | "f4" | "f5" | "f6"
                            | "f7" | "f8" | "f9" | "f10" | "f11" | "f12"
                            | "esc"
                            | "space"
                            | "enter"
                            | "backspace"
                            | "delete"
                            | "home"
                            | "end"
                            | "up"
                            | "down"
                            | "left"
                            | "right"
                            | "copy"
                            | "paste"
                            | "undo"
                            | "select_all"
                            | "save"
                            | "close_tab"
                            | "find"
                            | "screenshot"
                            | "desktop_prev"
                            | "desktop_next"
                            | "task_view"
                            | "alt_tab"
                            | "alt_f4"
                            | "win_v"
                            | "tab"
                            | "win"
                            | "task_mgr"
                            | "show_desktop"
                            | "emoji"
                            | "explorer"
                            | "vol_up"
                            | "vol_down"
                            | "vol_mute"
                            | "media_prev"
                            | "media_next"
                            | "media_toggle"
                    ) {
                        Some(super::RemoteInputEvent::Key { code: code.to_owned() })
                    } else {
                        None
                    }
                }
                "text" => {
                    let text: String = v
                        .get("text")
                        .and_then(|s| s.as_str())
                        .unwrap_or("")
                        .chars()
                        .take(512)
                        .collect();
                    if text.is_empty() { None } else { Some(super::RemoteInputEvent::Text { text }) }
                }
                _ => None,
            };
            let Some(input_ev) = ev else {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_input" }));
                return;
            };
            rt.push_event(LanEvent::RemoteInput(input_ev));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("GET", "/api/mobile/events") => {
            let auth = mobile_auth_level(&req, &rt);
            if matches!(auth, MobileAuth::None) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let client_key = client_key_for_req(&req, remote_ip);
            let is_trusted = matches!(auth, MobileAuth::Trusted(_));
            let dev_name = match auth {
                MobileAuth::Trusted(n) => req_device_name(&req, &rt, &client_key, &n),
                _ => req_device_name(&req, &rt, &client_key, "手机"),
            };
            serve_sse(writer, rt, stop, client_key, remote_ip.to_string(), is_trusted, dev_name);
        }
        ("GET", "/api/mobile/clipboard") => {
            if !mobile_authorized(&req, &rt) {
                write_response(&mut writer, "401 Unauthorized", "text/plain; charset=utf-8", b"unauthorized");
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let latest = rt
                .recent_clips
                .lock()
                .ok()
                .and_then(|list| list.iter().find(|c| c.kind == "text").map(|c| c.text.clone()))
                .unwrap_or_default();
            write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "text/plain; charset=utf-8", latest.as_bytes());
        }
        ("POST", "/api/mobile/clipboard") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let ctype = req
                .headers
                .get("x-aura-inner-type")
                .or_else(|| req.headers.get("content-type"))
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ctype.starts_with("image/") {
                let Ok(bytes) = read_mobile_body(&mut reader, &req, MAX_CLIP_IMAGE_BYTES, tok) else {
                    write_mobile_json(&mut writer, &req, tok, &fp, "413 Payload Too Large", serde_json::json!({ "error": "image_too_large" }));
                    return;
                };
                if bytes.is_empty() {
                    write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty" }));
                    return;
                }
                let Ok(decoded) = image::load_from_memory(&bytes) else {
                    write_mobile_json(
                        &mut writer,
                        &req,
                        tok,
                        &fp,
                        "422 Unprocessable Entity",
                        serde_json::json!({ "error": "invalid_image" }),
                    );
                    return;
                };
                let client_key = client_key_for_req(&req, remote_ip);
                let from_name = req_device_name(&req, &rt, &client_key, "手机");
                let pre_png = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    Some(bytes.as_slice())
                } else {
                    None
                };
                let already_written = if cfg!(test) {
                    false
                } else {
                    crate::clipboard::write_decoded_image_to_clipboard(&decoded, pre_png)
                };
                let now_ts = chrono::Utc::now().timestamp();
                rt.note_diag(|d| d.last_clip_img_unix = now_ts);
                rt.record_clip_entry("image", "手机图片剪贴板".to_owned(), from_name.clone(), Some(bytes.clone()));
                rt.push_event(LanEvent::ClipboardImage {
                    png_bytes: bytes,
                    from_name,
                    already_written,
                });
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "kind": "image", "written": already_written }));
            } else {
                let Ok(bytes) = read_mobile_body(&mut reader, &req, MAX_CLIP_TEXT_BYTES, tok) else {
                    write_mobile_json(&mut writer, &req, tok, &fp, "413 Payload Too Large", serde_json::json!({ "error": "text_too_large" }));
                    return;
                };
                let text = if ctype.contains("application/json") {
                    serde_json::from_slice::<serde_json::Value>(&bytes)
                        .ok()
                        .and_then(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_owned))
                        .unwrap_or_default()
                } else {
                    String::from_utf8_lossy(&bytes).into_owned()
                };
                if text.is_empty() {
                    write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "empty" }));
                    return;
                }
                let client_key = client_key_for_req(&req, remote_ip);
                let from_name = req_device_name(&req, &rt, &client_key, "手机");
                let now_ts = chrono::Utc::now().timestamp();
                rt.note_diag(|d| d.last_clip_text_unix = now_ts);
                rt.mark_remote_echo(&text);
                rt.record_clip_entry("text", text.clone(), from_name.clone(), None);
                rt.push_event(LanEvent::ClipboardText {
                    text,
                    from_name,
                });
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "kind": "text" }));
            }
        }
        ("GET", p) if p.starts_with("/api/mobile/clip-image/") => {
            if !mobile_authorized(&req, &rt) {
                write_response(&mut writer, "401 Unauthorized", "text/plain", b"unauthorized");
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let id = p.trim_start_matches("/api/mobile/clip-image/");
            let img = rt.recent_clips.lock().ok().and_then(|list| {
                list.iter()
                    .find(|c| c.id == id && c.kind == "image")
                    .and_then(|c| c.image_bytes.clone())
            });
            if let Some(bytes) = img {
                let mime = if bytes.starts_with(&[0xFF, 0xD8]) {
                    "image/jpeg"
                } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
                    "image/webp"
                } else {
                    "image/png"
                };
                write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", mime, &bytes);
            } else {
                write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "not_found" }));
            }
        }
        ("POST", "/api/mobile/upload") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let raw_name = req
                .query
                .get("name")
                .map(String::as_str)
                .unwrap_or("mobile_upload.bin");
            let safe_name = sanitize_filename(raw_name);
            let total_size = req.content_length as u64;
            let (recv_dir, auto_shelf) = {
                let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (cfg.effective_receive_dir(), cfg.auto_add_to_shelf)
            };
            if fs::create_dir_all(&recv_dir).is_err() {
                write_mobile_json(&mut writer, &req, tok, &fp, "500 Internal Server Error", serde_json::json!({ "error": "mkdir_failed" }));
                return;
            }
            let tmp_path = recv_dir.join(format!(".auraisle-tmp-{}", random_hex(6)));
            let mut file = match File::create(&tmp_path) {
                Ok(f) => f,
                Err(_) => {
                    write_mobile_json(&mut writer, &req, tok, &fp, "500 Internal Server Error", serde_json::json!({ "error": "create_failed" }));
                    return;
                }
            };
            let tx_id = random_hex(6);
            rt.upsert_transfer(&tx_id, &safe_name, "手机", "in", 0, total_size, "active", None);

            let is_chunked_enc = req
                .headers
                .get("x-aura-enc")
                .map(|s| s.as_str())
                == Some("aes-256-gcm-chunked-v1");
            let mut written = 0u64;
            let mut ok = true;
            if is_chunked_enc {
                let nonce_opt: Option<[u8; 12]> = req
                    .headers
                    .get("x-aura-nonce")
                    .and_then(|v| B64.decode(v.trim()).ok())
                    .and_then(|b| b.try_into().ok());
                match (tok, nonce_opt) {
                    (Some(t), Some(base_nonce)) => {
                        let key = derive_mobile_e2ee_key(t);
                        let rt_p = Arc::clone(&rt);
                        let tid_p = tx_id.clone();
                        let sn_p = safe_name.clone();
                        let mut last_notify = Instant::now();
                        match decrypt_chunk_stream(
                            &key,
                            &base_nonce,
                            b"mobile-upload",
                            &mut reader,
                            &mut file,
                            |done| {
                                if last_notify.elapsed() >= Duration::from_millis(120) {
                                    last_notify = Instant::now();
                                    rt_p.upsert_transfer(&tid_p, &sn_p, "手机", "in", done, total_size, "active", None);
                                }
                            },
                        ) {
                            Ok(n) => written = n,
                            Err(_) => ok = false,
                        }
                    }
                    _ => ok = false,
                }
            } else {
                let mut remaining = req.content_length;
                let mut buf = vec![0u8; FILE_CHUNK_SIZE];
                let mut last_notify = Instant::now();
                while remaining > 0 {
                    let want = remaining.min(buf.len() as u64) as usize;
                    match reader.read(&mut buf[..want]) {
                        Ok(0) => {
                            ok = false;
                            break;
                        }
                        Ok(n) => {
                            if file.write_all(&buf[..n]).is_err() {
                                ok = false;
                                break;
                            }
                            remaining -= n as u64;
                            written += n as u64;
                            if last_notify.elapsed() >= Duration::from_millis(120) {
                                last_notify = Instant::now();
                                rt.upsert_transfer(&tx_id, &safe_name, "手机", "in", written, total_size, "active", None);
                            }
                        }
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
            }
            let _ = file.flush();
            drop(file);
            if !ok {
                let _ = fs::remove_file(&tmp_path);
                rt.upsert_transfer(&tx_id, &safe_name, "手机", "in", written, total_size, "error", None);
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "incomplete_upload" }));
                return;
            }
            let final_path = unique_dest_path(&recv_dir, &safe_name);
            let final_name = final_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&safe_name)
                .to_owned();
            if fs::rename(&tmp_path, &final_path).is_err() {
                let _ = fs::remove_file(&tmp_path);
                rt.upsert_transfer(&tx_id, &safe_name, "手机", "in", written, total_size, "error", None);
                write_mobile_json(&mut writer, &req, tok, &fp, "500 Internal Server Error", serde_json::json!({ "error": "rename_failed" }));
                return;
            }
            rt.upsert_transfer(
                &tx_id,
                &final_name,
                "手机",
                "in",
                written,
                written,
                "done",
                Some(final_path.to_string_lossy().into_owned()),
            );
            rt.push_event(LanEvent::FileReceived {
                path: final_path,
                file_name: final_name.clone(),
                size: written,
                from_name: "手机".to_owned(),
                auto_shelf,
            });
            rt.bump_sse();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({ "ok": true, "file": final_name, "size": written }),
            );
        }
        ("GET", p) if p.starts_with("/api/mobile/shelf-thumb/") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let id = p.trim_start_matches("/api/mobile/shelf-thumb/");
            let found = rt.shelf_files.lock().ok().and_then(|list| list.iter().find(|f| f.id == id).cloned());
            let Some(item) = found else {
                write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "not_found" }));
                return;
            };
            let ext = item
                .path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif") {
                write_mobile_json(&mut writer, &req, tok, &fp, "415 Unsupported Media Type", serde_json::json!({ "error": "not_image" }));
                return;
            }
            let meta_size = fs::metadata(&item.path).map(|m| m.len()).unwrap_or(0);
            if meta_size == 0 || meta_size > 25 * 1024 * 1024 {
                write_mobile_json(&mut writer, &req, tok, &fp, "413 Payload Too Large", serde_json::json!({ "error": "image_too_large" }));
                return;
            }
            let max_w = req
                .query
                .get("w")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(280)
                .clamp(64, 1280);
            let Ok(img) = image::open(&item.path) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "decode_failed" }));
                return;
            };
            let resized = if img.width().max(img.height()) > max_w {
                img.resize(max_w, max_w, image::imageops::FilterType::Triangle)
            } else {
                img
            };
            let out_img = image::DynamicImage::ImageRgb8(resized.to_rgb8());
            let mut jpeg = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 84);
            if out_img.write_with_encoder(enc).is_err() {
                write_mobile_json(&mut writer, &req, tok, &fp, "500 Internal Server Error", serde_json::json!({ "error": "encode_failed" }));
                return;
            }
            write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/jpeg", &jpeg);
        }
        ("GET", p) if p.starts_with("/api/mobile/shelf-preview/") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let id = p.trim_start_matches("/api/mobile/shelf-preview/");
            let found = rt.shelf_files.lock().ok().and_then(|list| list.iter().find(|f| f.id == id).cloned());
            let Some(item) = found else {
                write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "not_found" }));
                return;
            };
            let ext = item
                .path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let is_text = matches!(
                ext.as_str(),
                "txt" | "md" | "json" | "toml" | "yaml" | "yml" | "xml" | "csv" | "log"
                    | "rs" | "java" | "kt" | "py" | "js" | "ts" | "tsx" | "jsx"
                    | "html" | "css" | "c" | "cpp" | "h" | "hpp" | "go"
                    | "sh" | "ps1" | "bat" | "ini" | "conf" | "cfg" | "sql"
            );
            if !is_text {
                write_mobile_json(&mut writer, &req, tok, &fp, "415 Unsupported Media Type", serde_json::json!({ "error": "not_text" }));
                return;
            }
            let Ok(file) = File::open(&item.path) else {
                write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "missing_file" }));
                return;
            };
            let size = file.metadata().map(|m| m.len()).unwrap_or(item.size);
            let mut buf = Vec::new();
            if file.take(65_536).read_to_end(&mut buf).is_err() {
                write_mobile_json(&mut writer, &req, tok, &fp, "500 Internal Server Error", serde_json::json!({ "error": "read_failed" }));
                return;
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            write_mobile_json(
                &mut writer,
                &req,
                tok,
                &fp,
                "200 OK",
                serde_json::json!({
                    "ok": true,
                    "name": item.name,
                    "size": size,
                    "truncated": size > 65_536,
                    "text": text,
                }),
            );
        }
        ("GET", p) if p.starts_with("/api/mobile/download/") || p.starts_with("/api/mobile/shelf-download/") => {
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            let tok = extract_token(&req);
            let fp = device_fp(&rt);
            let (is_shelf, id) = if let Some(rest) = p.strip_prefix("/api/mobile/shelf-download/") {
                (true, rest)
            } else {
                (false, p.trim_start_matches("/api/mobile/download/"))
            };
            let found = if is_shelf {
                rt.shelf_files
                    .lock()
                    .ok()
                    .and_then(|list| list.iter().find(|f| f.id == id).cloned())
            } else {
                rt.outbox
                    .lock()
                    .ok()
                    .and_then(|list| list.iter().find(|f| f.id == id).cloned())
            };
            let Some(item) = found else {
                write_json(&mut writer, "404 Not Found", serde_json::json!({ "error": "not_found" }));
                return;
            };
            let Ok(mut file) = File::open(&item.path) else {
                write_json(&mut writer, "404 Not Found", serde_json::json!({ "error": "missing_file" }));
                return;
            };
            let size = file.metadata().map(|m| m.len()).unwrap_or(item.size);
            let encoded_name: String = url::form_urlencoded::byte_serialize(item.name.as_bytes()).collect();
            let parsed_range = req
                .headers
                .get("range")
                .and_then(|r| r.trim().strip_prefix("bytes="))
                .and_then(|spec| {
                    let (a, b) = spec.split_once('-')?;
                    let start = a.trim().parse::<u64>().ok()?;
                    let end = if b.trim().is_empty() {
                        size.saturating_sub(1)
                    } else {
                        b.trim().parse::<u64>().ok()?.min(size.saturating_sub(1))
                    };
                    (start < size && start <= end).then_some((start, end))
                });
            let (status_line, content_range_hdr, mut remaining) = match parsed_range {
                Some((start, end)) => {
                    if file.seek(SeekFrom::Start(start)).is_err() {
                        write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "error": "seek_failed" }));
                        return;
                    }
                    let len = end - start + 1;
                    (
                        "206 Partial Content",
                        format!("Content-Range: bytes {start}-{end}/{size}\r\n"),
                        len,
                    )
                }
                None => ("200 OK", String::new(), size),
            };
            let wants_chunked_enc = req
                .headers
                .get("x-aura-accept-enc")
                .map(|s| s.as_str())
                == Some("aes-256-gcm-chunked-v1");
            if wants_chunked_enc {
                if let Some(t) = tok {
                    let base_nonce = random_bytes::<12>();
                    let key = derive_mobile_e2ee_key(t);
                    let head = format!(
                        "HTTP/1.1 {status_line}\r\n\
                         Content-Type: application/octet-stream\r\n\
                         Accept-Ranges: bytes\r\n\
                         {content_range_hdr}\
                         X-Aura-Enc: aes-256-gcm-chunked-v1\r\n\
                         X-Aura-Nonce: {}\r\n\
                         X-Aura-Plain-Length: {remaining}\r\n\
                         X-Aura-Fingerprint: {fp}\r\n\
                         Content-Disposition: attachment; filename*=UTF-8''{encoded_name}\r\n\
                         Cache-Control: no-store\r\n\
                         Connection: close\r\n\r\n",
                        B64.encode(base_nonce)
                    );
                    if writer.write_all(head.as_bytes()).is_err() {
                        return;
                    }
                    let mut buf = vec![0u8; FILE_CHUNK_SIZE];
                    let mut chunk_idx = 0u64;
                    let mut failed = false;
                    while remaining > 0 {
                        let want = (remaining as usize).min(buf.len());
                        match file.read(&mut buf[..want]) {
                            Ok(0) | Err(_) => {
                                failed = true;
                                break;
                            }
                            Ok(n) => {
                                if write_encrypted_chunk(
                                    &key,
                                    &base_nonce,
                                    chunk_idx,
                                    b"mobile-download",
                                    &buf[..n],
                                    &mut writer,
                                )
                                .is_err()
                                {
                                    failed = true;
                                    break;
                                }
                                chunk_idx += 1;
                                remaining -= n as u64;
                            }
                        }
                    }
                    if !failed {
                        let _ = writer.write_all(&0u32.to_be_bytes());
                    }
                    let _ = writer.flush();
                    return;
                }
            }
            let head = format!(
                "HTTP/1.1 {status_line}\r\n\
                 Content-Type: application/octet-stream\r\n\
                 Accept-Ranges: bytes\r\n\
                 {content_range_hdr}\
                 X-Aura-Fingerprint: {fp}\r\n\
                 Content-Length: {remaining}\r\n\
                 Content-Disposition: attachment; filename*=UTF-8''{encoded_name}\r\n\
                 Cache-Control: no-store\r\n\
                 Connection: close\r\n\r\n"
            );
            if writer.write_all(head.as_bytes()).is_err() {
                return;
            }
            let mut buf = vec![0u8; FILE_CHUNK_SIZE];
            while remaining > 0 {
                let want = (remaining as usize).min(buf.len());
                match file.read(&mut buf[..want]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if writer.write_all(&buf[..n]).is_err() {
                            break;
                        }
                        remaining -= n as u64;
                    }
                }
            }
            let _ = writer.flush();
        }
        ("POST", "/api/pair/request") => {
            if !rt.check_rate_limit(remote_ip) {
                write_json(
                    &mut writer,
                    "429 Too Many Requests",
                    serde_json::json!({ "ok": false, "error": "rate_limited" }),
                );
                return;
            }
            let Ok(body) = read_bounded_body(&mut reader, req.content_length, MAX_JSON_BODY) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let Ok(parsed) = serde_json::from_slice::<PairRequestBody>(&body) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let (Ok(salt), Ok(challenge), Ok(proof)) = (
                B64.decode(parsed.salt_b64.trim()),
                B64.decode(parsed.challenge_b64.trim()),
                B64.decode(parsed.proof_b64.trim()),
            ) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "ok": false }));
                return;
            };
            let pin = rt
                .pairing_pin
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let expected = compute_pin_proof(&pin, &salt, &challenge, &parsed.id);
            if !constant_time_eq(&expected, &proof) {
                rt.record_auth_failure(remote_ip);
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "ok": false }));
                return;
            }
            rt.clear_auth_failures(remote_ip);
            let local = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let psk = derive_pair_key(&pin, &salt, &parsed.id, &local.id);
            let verify = compute_pair_verify(&psk, &challenge, &local.id);
            let peer_addr = format!("{remote_ip}:{}", parsed.http_port.max(1024));
            let trusted = TrustedPeer {
                id: parsed.id,
                name: parsed.name.clone(),
                os: parsed.os,
                last_addr: peer_addr,
                psk_b64: B64.encode(psk),
                paired_at: chrono::Utc::now().timestamp(),
            };
            {
                let mut cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                cfg.trusted_peers.retain(|p| p.id != trusted.id);
                cfg.trusted_peers.push(trusted);
                if !cfg!(test) {
                    cfg.save();
                }
            }
            rt.push_event(LanEvent::Toast(format!("新设备已配对：{}", parsed.name)));
            let resp = PairResponseBody {
                ok: true,
                id: local.id,
                name: local.name,
                os: local.os,
                http_port: local.http_port,
                verify_b64: B64.encode(verify),
            };
            write_json(&mut writer, "200 OK", serde_json::to_value(resp).unwrap());
        }
        ("POST", "/api/peer/clipboard") => {
            let Some(peer_id) = req.headers.get("x-aura-peer").cloned() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "missing_peer" }));
                return;
            };
            let trusted = rt
                .cfg
                .lock()
                .ok()
                .and_then(|c| c.trusted_peers.iter().find(|p| p.id == peer_id).cloned());
            let Some(peer) = trusted else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let nonce_opt: Option<[u8; 12]> = req
                .headers
                .get("x-aura-nonce")
                .and_then(|v| B64.decode(v.trim()).ok())
                .and_then(|b| b.try_into().ok());
            let Some(nonce) = nonce_opt else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_nonce" }));
                return;
            };
            let Ok(ct) = read_bounded_body(&mut reader, req.content_length, MAX_CLIP_IMAGE_BYTES + 4096) else {
                write_json(&mut writer, "413 Payload Too Large", serde_json::json!({ "error": "too_large" }));
                return;
            };
            let Ok(plain) = decrypt_aes_gcm(&psk, &nonce, peer_id.as_bytes(), &ct) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "decrypt_failed" }));
                return;
            };
            if plain.len() < 4 {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_payload" }));
                return;
            }
            let meta_len = u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]) as usize;
            if 4 + meta_len > plain.len() {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_meta" }));
                return;
            }
            let Ok(meta) = serde_json::from_slice::<EncryptedClipMeta>(&plain[4..4 + meta_len]) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_meta_json" }));
                return;
            };
            let payload = &plain[4 + meta_len..];
            if meta.kind == "image" {
                if payload.len() > MAX_CLIP_IMAGE_BYTES {
                    write_json(&mut writer, "413 Payload Too Large", serde_json::json!({ "error": "image_too_large" }));
                    return;
                }
                let already_written = if cfg!(test) {
                    false
                } else {
                    crate::clipboard::write_image_bytes_to_clipboard(payload)
                };
                rt.record_clip_entry("image", "来自电脑的图片".to_owned(), meta.from_name.clone(), Some(payload.to_vec()));
                rt.push_event(LanEvent::ClipboardImage {
                    png_bytes: payload.to_vec(),
                    from_name: meta.from_name,
                    already_written,
                });
            } else {
                if payload.len() > MAX_CLIP_TEXT_BYTES {
                    write_json(&mut writer, "413 Payload Too Large", serde_json::json!({ "error": "text_too_large" }));
                    return;
                }
                let text = String::from_utf8_lossy(payload).into_owned();
                let now_ts = chrono::Utc::now().timestamp();
                rt.note_diag(|d| d.last_clip_text_unix = now_ts);
                rt.mark_remote_echo(&text);
                rt.record_clip_entry("text", text.clone(), meta.from_name.clone(), None);
                rt.push_event(LanEvent::ClipboardText {
                    text,
                    from_name: meta.from_name,
                });
            }
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/peer/highfive") => {
            let Some(peer_id) = req.headers.get("x-aura-peer").cloned() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "missing_peer" }));
                return;
            };
            let trusted = rt.cfg.lock().ok().and_then(|c| c.trusted_peers.iter().find(|p| p.id == peer_id).cloned());
            let Some(peer) = trusted else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let nonce: Option<[u8; 12]> = req.headers.get("x-aura-nonce").and_then(|v| B64.decode(v.trim()).ok()).and_then(|b| b.try_into().ok());
            let Ok(ct) = read_bounded_body(&mut reader, req.content_length, MAX_JSON_BODY) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Some(n) = nonce else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_nonce" }));
                return;
            };
            if decrypt_aes_gcm(&psk, &n, peer_id.as_bytes(), &ct).is_err() {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "decrypt_failed" }));
                return;
            }
            rt.push_event(LanEvent::CrossScreenHighFive { from_name: peer.name });
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/peer/study-presence") => {
            let Some(peer_id) = req.headers.get("x-aura-peer").cloned() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "missing_peer" }));
                return;
            };
            let trusted = rt.cfg.lock().ok().and_then(|c| c.trusted_peers.iter().find(|p| p.id == peer_id).cloned());
            let Some(peer) = trusted else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let nonce: Option<[u8; 12]> = req.headers.get("x-aura-nonce").and_then(|v| B64.decode(v.trim()).ok()).and_then(|b| b.try_into().ok());
            let Ok(ct) = read_bounded_body(&mut reader, req.content_length, MAX_JSON_BODY) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_body" }));
                return;
            };
            let Some(n) = nonce else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_nonce" }));
                return;
            };
            let Ok(plain) = decrypt_aes_gcm(&psk, &n, peer_id.as_bytes(), &ct) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "decrypt_failed" }));
                return;
            };
            if let Ok(mut presence) = serde_json::from_slice::<super::StudyPresence>(&plain) {
                presence.updated_unix = chrono::Utc::now().timestamp();
                if let Ok(mut g) = rt.study_partner.lock() {
                    *g = Some(presence);
                }
            }
            write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true }));
        }
        ("POST", "/api/peer/file") => {
            let Some(peer_id) = req.headers.get("x-aura-peer").cloned() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "missing_peer" }));
                return;
            };
            let trusted = rt
                .cfg
                .lock()
                .ok()
                .and_then(|c| c.trusted_peers.iter().find(|p| p.id == peer_id).cloned());
            let Some(peer) = trusted else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "untrusted_peer" }));
                return;
            };
            let Some(psk) = peer.psk() else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_psk" }));
                return;
            };
            let meta_nonce: Option<[u8; 12]> = req
                .headers
                .get("x-aura-meta-nonce")
                .and_then(|v| B64.decode(v.trim()).ok())
                .and_then(|b| b.try_into().ok());
            let meta_ct = req
                .headers
                .get("x-aura-meta")
                .and_then(|v| B64.decode(v.trim()).ok());
            let stream_nonce: Option<[u8; 12]> = req
                .headers
                .get("x-aura-stream-nonce")
                .and_then(|v| B64.decode(v.trim()).ok())
                .and_then(|b| b.try_into().ok());
            let (Some(mn), Some(mct), Some(sn)) = (meta_nonce, meta_ct, stream_nonce) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_headers" }));
                return;
            };
            let Ok(meta_json) = decrypt_aes_gcm(&psk, &mn, peer_id.as_bytes(), &mct) else {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "bad_meta_auth" }));
                return;
            };
            let Ok(meta) = serde_json::from_slice::<EncryptedFileMeta>(&meta_json) else {
                write_json(&mut writer, "400 Bad Request", serde_json::json!({ "error": "bad_meta" }));
                return;
            };
            let safe_name = sanitize_filename(&meta.name);
            let (recv_dir, auto_shelf) = {
                let cfg = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                (cfg.effective_receive_dir(), cfg.auto_add_to_shelf)
            };
            if fs::create_dir_all(&recv_dir).is_err() {
                write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "error": "mkdir_failed" }));
                return;
            }
            let tmp_path = recv_dir.join(format!(".auraisle-tmp-{}", random_hex(6)));
            let mut file = match File::create(&tmp_path) {
                Ok(f) => f,
                Err(_) => {
                    write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "error": "create_failed" }));
                    return;
                }
            };
            let tx_id = random_hex(6);
            rt.upsert_transfer(&tx_id, &safe_name, &meta.from_name, "in", 0, meta.size, "active", None);

            let rt_p = Arc::clone(&rt);
            let tid_p = tx_id.clone();
            let sn_p = safe_name.clone();
            let fn_p = meta.from_name.clone();
            let mut last_notify = Instant::now();
            let res = decrypt_chunk_stream(
                &psk,
                &sn,
                peer_id.as_bytes(),
                &mut reader,
                &mut file,
                |done| {
                    if last_notify.elapsed() >= Duration::from_millis(120) {
                        last_notify = Instant::now();
                        rt_p.upsert_transfer(&tid_p, &sn_p, &fn_p, "in", done, meta.size, "active", None);
                    }
                },
            );
            let _ = file.flush();
            drop(file);
            match res {
                Ok(total) => {
                    let final_path = unique_dest_path(&recv_dir, &safe_name);
                    let final_name = final_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&safe_name)
                        .to_owned();
                    if fs::rename(&tmp_path, &final_path).is_err() {
                        let _ = fs::remove_file(&tmp_path);
                        rt.upsert_transfer(&tx_id, &safe_name, &meta.from_name, "in", total, meta.size, "error", None);
                        write_json(&mut writer, "500 Internal Server Error", serde_json::json!({ "error": "rename_failed" }));
                        return;
                    }
                    rt.upsert_transfer(
                        &tx_id,
                        &final_name,
                        &meta.from_name,
                        "in",
                        total,
                        total,
                        "done",
                        Some(final_path.to_string_lossy().into_owned()),
                    );
                    rt.push_event(LanEvent::FileReceived {
                        path: final_path,
                        file_name: final_name.clone(),
                        size: total,
                        from_name: meta.from_name,
                        auto_shelf,
                    });
                    write_json(&mut writer, "200 OK", serde_json::json!({ "ok": true, "file": final_name }));
                }
                Err(err) => {
                    let _ = fs::remove_file(&tmp_path);
                    rt.upsert_transfer(&tx_id, &safe_name, &meta.from_name, "in", 0, meta.size, "error", None);
                    write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": err }));
                }
            }
        }
        _ => {
            write_json(&mut writer, "404 Not Found", serde_json::json!({ "error": "not_found" }));
        }
    }
}

struct SseClientGuard {
    rt: Arc<LanRuntime>,
    client_key: String,
    trusted: bool,
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        if self.trusted {
            let prev = self.rt.active_trusted_sse_count.load(Ordering::Acquire);
            if prev > 0 {
                self.rt.active_trusted_sse_count.fetch_sub(1, Ordering::AcqRel);
            }
        }
        self.rt.touch_mobile_client(&self.client_key, None, None, None, -1, None);
        self.rt.mobile_clients.fetch_sub(1, Ordering::AcqRel);
        self.rt.notify_repaint();
    }
}

fn serve_sse(
    mut writer: TcpStream,
    rt: Arc<LanRuntime>,
    stop: Arc<AtomicBool>,
    client_key: String,
    ip: String,
    trusted: bool,
    device_name: String,
) {
    let _ = writer.set_nodelay(true);
    let _ = writer.set_write_timeout(Some(Duration::from_secs(6)));
    let head = "HTTP/1.1 200 OK\r\n\
                Content-Type: text/event-stream; charset=utf-8\r\n\
                Cache-Control: no-cache\r\n\
                Connection: keep-alive\r\n\
                X-Accel-Buffering: no\r\n\r\n";
    if writer.write_all(head.as_bytes()).is_err() || writer.flush().is_err() {
        return;
    }
    rt.mobile_clients.fetch_add(1, Ordering::AcqRel);
    if trusted {
        rt.active_trusted_sse_count.fetch_add(1, Ordering::AcqRel);
        touch_trusted_presence(&rt);
    }
    rt.touch_mobile_client(&client_key, Some(&device_name), Some(&ip), Some(trusted), 1, None);
    rt.notify_repaint();
    let _guard = SseClientGuard {
        rt: Arc::clone(&rt),
        client_key: client_key.clone(),
        trusted,
    };

    let mut last_rev = 0u64;
    let mut last_ping = Instant::now();
    let (sig_lock, sig_cv) = &rt.sse_signal;
    while !stop.load(Ordering::Acquire) {
        let cur_rev = rt.sse_rev.load(Ordering::Acquire);
        if cur_rev != last_rev {
            last_rev = cur_rev;
            let mut snap = rt.state_snapshot_json();
            if let Some(obj) = snap.as_object_mut() {
                let role_opt = super::config()
                    .audio_peer_roles
                    .get(&format!("mob:{client_key}"))
                    .copied();
                if let Some(r) = role_opt {
                    obj.insert("client_role".to_owned(), serde_json::json!(r));
                    obj.insert(
                        "client_role_rev".to_owned(),
                        serde_json::json!(rt.audio_peer_role_rev.load(Ordering::Acquire)),
                    );
                }
            }
            let payload = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_owned());
            let mut frame = format!("event: state\ndata: {payload}\n\n");
            if rt.has_pending_commands_for(&client_key) {
                frame.push_str("event: command\ndata: {\"pending\":true}\n\n");
            }
            if writer.write_all(frame.as_bytes()).is_err() || writer.flush().is_err() {
                break;
            }
            last_ping = Instant::now();
            continue;
        }
        if last_ping.elapsed() >= Duration::from_secs(8) {
            last_ping = Instant::now();
            if writer.write_all(b": ping\n\n").is_err() || writer.flush().is_err() {
                break;
            }
            if trusted {
                touch_trusted_presence(&rt);
            }
        }
        if let Ok(g) = sig_lock.lock() {
            let wait = Duration::from_secs(8).saturating_sub(last_ping.elapsed()).min(Duration::from_secs(2));
            let _ = sig_cv.wait_timeout(g, wait);
        } else {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::{pair_with_peer, push_clipboard_to_peer, send_file_to_peer, LocalIdentity};
    use super::super::LanShareConfig;
    use super::*;

    fn make_isolated_runtime(dir: &std::path::Path) -> (Arc<LanRuntime>, Arc<AtomicBool>, u16) {
        let mut cfg = LanShareConfig::default();
        cfg.device_name = "TestHost".to_owned();
        cfg.receive_dir = dir.to_string_lossy().into_owned();
        let rt = LanRuntime::new(cfg);
        let stop = Arc::new(AtomicBool::new(false));
        let port = start_server(Arc::clone(&rt), Arc::clone(&stop), ("127.0.0.1", 0)).unwrap();
        rt.bound_port.store(port, Ordering::Release);
        rt.identity.lock().unwrap().http_port = port;
        (rt, stop, port)
    }

    #[test]
    fn mobile_auth_rate_limit_clipboard_and_upload_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-srv-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let token = rt.cfg.lock().unwrap().mobile_token.clone();
        let pin = rt.pairing_pin.lock().unwrap().clone();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 1) Unauthorized access returns 401
        let unauth = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/state")).call();
        assert!(matches!(unauth, Err(ureq::Error::Status(401, _))));
        let unauth_up = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/upload?name=a.txt"))
            .send_bytes(b"nope");
        assert!(matches!(unauth_up, Err(ureq::Error::Status(401, _))));

        // 2) Correct PIN unlocks token
        let auth_ok = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/auth"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({ "pin": pin }).to_string())
            .unwrap()
            .into_string()
            .unwrap();
        assert!(auth_ok.contains(&token));

        // 3) Clipboard text POST + GET round-trip
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/clipboard?t={token}"))
            .set("Content-Type", "text/plain; charset=utf-8")
            .send_string("hello from phone")
            .unwrap();
        let got_clip = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/clipboard?t={token}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(got_clip, "hello from phone");
        assert!(rt.is_recent_remote_echo("hello from phone"));

        // 4) Clipboard image POST emits ClipboardImage
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 132, 255, 255]));
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/clipboard?t={token}"))
            .set("Content-Type", "image/png")
            .send_bytes(&png_bytes)
            .unwrap();

        // 5) File upload writes sanitized file atomically
        let body = b"mobile-file-payload-123456";
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/upload?name=..%2F..%2Fdemo.txt&t={token}"))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(body)
            .unwrap();
        let saved = dir.join("demo.txt");
        assert_eq!(fs::read(&saved).unwrap(), body);

        // Drain events and verify all 3 event types arrived
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::ClipboardText { text, .. } if text == "hello from phone")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::ClipboardImage { .. })));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::FileReceived { file_name, size, .. } if file_name == "demo.txt" && *size == body.len() as u64)));

        // 6) PIN brute-force rate limiting triggers 429 after 5 failed attempts
        for _ in 0..5 {
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/auth"))
                .set("Content-Type", "application/json")
                .send_string(r#"{"pin":"000000"}"#);
            assert!(matches!(r, Err(ureq::Error::Status(401, _))));
        }
        let limited = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/auth"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"pin":"000000"}"#);
        assert!(matches!(limited, Err(ureq::Error::Status(429, _))));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn peer_pairing_encrypted_clipboard_and_streaming_file_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-peer-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let pin = rt.pairing_pin.lock().unwrap().clone();

        let client_id = LocalIdentity {
            id: "peer-client-1".to_owned(),
            name: "ClientPC".to_owned(),
            os: "Linux".to_owned(),
            http_port: 49999,
        };
        let trusted = pair_with_peer(&format!("127.0.0.1:{port}"), &pin, &client_id).unwrap();
        assert_eq!(trusted.name, "TestHost");

        push_clipboard_to_peer(&trusted, &client_id, "text", b"encrypted secret note").unwrap();

        let src_path = dir.join("source_big.bin");
        let payload: Vec<u8> = (0..(FILE_CHUNK_SIZE + 5000)).map(|i| (i * 13 % 256) as u8).collect();
        fs::write(&src_path, &payload).unwrap();

        let mut last_prog = (0u64, 0u64);
        send_file_to_peer(&trusted, &client_id, &src_path, |done, total| {
            last_prog = (done, total);
        })
        .unwrap();
        assert_eq!(last_prog, (payload.len() as u64, payload.len() as u64));

        // Server received file deduplicated as "source_big (1).bin"
        let recv_path = dir.join("source_big (1).bin");
        assert_eq!(fs::read(&recv_path).unwrap(), payload);

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::ClipboardText { text, from_name } if text == "encrypted secret note" && from_name == "ClientPC")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::FileReceived { file_name, size, from_name, .. } if file_name == "source_big (1).bin" && *size == payload.len() as u64 && from_name == "ClientPC")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_trust_remote_power_ai_and_study_room_work_end_to_end() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-remote-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // Guest power control blocked (403)
        let denied = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power?t={guest_tok}"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"lock"}"#);
        assert!(matches!(denied, Err(ureq::Error::Status(403, _))));

        // Trust request & approval grants per-device trusted token
        let tr_raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/trust/request?t={guest_tok}"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"name":"iPhone 16"}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let tr: serde_json::Value = serde_json::from_str(&tr_raw).unwrap();
        let req_id = tr["request_id"].as_str().unwrap().to_owned();
        let trusted_tok = "trusted-mobile-test-token-123".to_owned();
        {
            let mut pend = rt.pending_trusts.lock().unwrap();
            let item = pend.iter_mut().find(|r| r.id == req_id).unwrap();
            item.status = "approved".to_owned();
            item.issued_token = Some(trusted_tok.clone());
        }
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "mob1".to_owned(),
            name: "iPhone 16".to_owned(),
            token: trusted_tok.clone(),
            added_at: "12-25 23:00".to_owned(),
        });

        let poll_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/trust/poll?id={req_id}&t={guest_tok}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let poll_res: serde_json::Value = serde_json::from_str(&poll_raw).unwrap();
        assert_eq!(poll_res["status"], "approved");
        assert_eq!(poll_res["token"], trusted_tok);

        // Trusted mobile can invoke power control and remote AI approval
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power?t={trusted_tok}"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"lock"}"#)
            .unwrap();
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/ai-ask?t={trusted_tok}"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"id":9,"action":"allow"}"#)
            .unwrap();

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePower(a) if a == "lock")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteAiAsk { ask_id: 9, action } if action == "allow")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_session_exchange_phone_notify_status_and_commands_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-sess-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        let ex = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/session/exchange"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({ "token": guest_tok, "device_name": "Pixel 9" }).to_string())
            .unwrap();
        let cookie_hdr = ex.header("Set-Cookie").unwrap_or("").to_owned();
        assert!(cookie_hdr.contains("auraisle_tok="));
        let ex_json: serde_json::Value = serde_json::from_str(&ex.into_string().unwrap()).unwrap();
        let sess_tok = ex_json["session_token"].as_str().unwrap().to_owned();

        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/phone-notify"))
            .set("X-Aura-Token", &sess_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"app":"微信","title":"张三","body":"验证码 482910","code":"482910","device_name":"Pixel 9"}"#)
            .unwrap();
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/phone-status"))
            .set("X-Aura-Token", &sess_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"device_name":"Pixel 9","battery":84,"charging":true,"temp_c":33.5,"root_ksu":true}"#)
            .unwrap();

        rt.enqueue_command("open_url", "https://example.com", None);
        let cmds_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/commands"))
            .set("X-Aura-Token", &sess_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(cmds_raw.contains("open_url"));
        // 再次拉取不应重复返回，且不同设备仍能独立消费广播命令
        let cmds_again = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/commands"))
            .set("X-Aura-Token", &sess_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(!cmds_again.contains("open_url"));

        let telem = rt.phone_telemetry.lock().unwrap().clone().unwrap();
        assert_eq!(telem.battery, 84);
        assert!(telem.root_ksu);

        // Verify extended remote status telemetry fields & active poll timestamp update
        {
            let mut snap = rt.remote_snapshot.lock().unwrap();
            snap.device_name = "LabPC".to_owned();
            snap.ram_pct = Some(61.5);
            snap.gpu_pct = Some(28.0);
        }
        let rm_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/status"))
            .set("X-Aura-Token", &sess_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let rm: serde_json::Value = serde_json::from_str(&rm_raw).unwrap();
        assert_eq!(rm["device_name"], "LabPC");
        assert_eq!(rm["ram_pct"].as_f64(), Some(61.5));
        assert_eq!(rm["gpu_pct"].as_f64(), Some(28.0));
        assert!(rt.last_remote_poll_unix.load(Ordering::Acquire) > 0);
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::PhoneNotification { code: Some(c), .. } if c == "482910")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn localsend_v2_info_and_register_endpoints_return_compatible_payload() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-lsv2-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (_rt, stop, port) = make_isolated_runtime(&dir);
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        let info_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/localsend/v2/info"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let info: serde_json::Value = serde_json::from_str(&info_raw).unwrap();
        assert_eq!(info["version"], "2.1");
        assert_eq!(info["deviceModel"], "AuraIsle");
        assert_eq!(info["deviceType"], "desktop");
        assert_eq!(info["protocol"], "http");
        assert_eq!(info["port"].as_u64(), Some(port as u64));
        assert_eq!(info["http_port"].as_u64(), Some(port as u64));

        let reg_raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/localsend/v2/register"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"alias":"FindX8","version":"2.1","deviceModel":"FindX8","deviceType":"mobile","fingerprint":"mob-1","port":53317,"protocol":"http","announce":true}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let reg: serde_json::Value = serde_json::from_str(&reg_raw).unwrap();
        assert_eq!(reg["version"], "2.1");
        assert_eq!(reg["deviceModel"], "AuraIsle");
        assert!(reg["id"].as_str().is_some_and(|s| !s.is_empty()));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn localsend_v2_prepare_upload_chunked_and_content_length_and_text_and_cancel_roundtrip() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-lsv2-full-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
        let base = format!("http://127.0.0.1:{port}");

        // 1) Content-Length binary file + valid sha256 + subfolder path
        let payload = b"hello localsend binary payload 1234567890";
        let good_sha = super::super::protocol::sha256_hex(payload);
        let prep1 = agent
            .post(&format!("{base}/api/localsend/v2/prepare-upload"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({
                "info": {"alias": "Pixel", "version": "2.1", "deviceModel": "Pixel 9", "deviceType": "mobile", "fingerprint": "px-1", "port": 53317, "protocol": "http"},
                "files": {
                    "f1": {"id": "f1", "fileName": "Trip/photo.bin", "size": payload.len(), "fileType": "application/octet-stream", "sha256": good_sha},
                    "f2": {"id": "f2", "fileName": "bad.bin", "size": 5, "fileType": "application/octet-stream", "sha256": "0".repeat(64)}
                }
            }).to_string())
            .unwrap();
        assert_eq!(prep1.status(), 200);
        let p1_json: serde_json::Value = serde_json::from_str(&prep1.into_string().unwrap()).unwrap();
        let sid1 = p1_json["sessionId"].as_str().unwrap();
        let tok1 = p1_json["files"]["f1"].as_str().unwrap();
        let tok2 = p1_json["files"]["f2"].as_str().unwrap();

        let up1 = agent
            .post(&format!("{base}/api/localsend/v2/upload?sessionId={sid1}&fileId=f1&token={tok1}"))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(payload)
            .unwrap();
        assert_eq!(up1.status(), 200);
        let saved1 = dir.join("recv").join("Trip").join("photo.bin");
        assert!(saved1.exists() || dir.join("Trip").join("photo.bin").exists());
        let saved1_path = if saved1.exists() { saved1 } else { dir.join("Trip").join("photo.bin") };
        assert_eq!(fs::read(&saved1_path).unwrap(), payload);

        // 2) Wrong sha256 -> 422
        let bad_err = agent
            .post(&format!("{base}/api/localsend/v2/upload?sessionId={sid1}&fileId=f2&token={tok2}"))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(b"hello")
            .unwrap_err();
        assert!(matches!(bad_err, ureq::Error::Status(422, _)));

        // 3) Transfer-Encoding: chunked + Expect: 100-continue raw TCP upload
        let prep2 = agent
            .post(&format!("{base}/api/localsend/v2/prepare-upload"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({
                "info": {"alias": "Pixel", "version": "2.1", "fingerprint": "px-1", "port": 53317, "protocol": "http"},
                "files": {
                    "fc": {"id": "fc", "fileName": "chunked.txt", "size": 11, "fileType": "application/octet-stream"}
                }
            }).to_string())
            .unwrap();
        let p2_json: serde_json::Value = serde_json::from_str(&prep2.into_string().unwrap()).unwrap();
        let sid2 = p2_json["sessionId"].as_str().unwrap();
        let tokc = p2_json["files"]["fc"].as_str().unwrap();
        let mut raw_sock = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        raw_sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let req_head = format!(
            "POST /api/localsend/v2/upload?sessionId={sid2}&fileId=fc&token={tokc} HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             Expect: 100-continue\r\n\
             Transfer-Encoding: chunked\r\n\
             Content-Type: application/octet-stream\r\n\
             Connection: close\r\n\r\n"
        );
        raw_sock.write_all(req_head.as_bytes()).unwrap();
        raw_sock.flush().unwrap();
        let mut resp_buf = [0u8; 256];
        let n1 = raw_sock.read(&mut resp_buf).unwrap();
        assert!(String::from_utf8_lossy(&resp_buf[..n1]).contains("100 Continue"));
        raw_sock.write_all(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").unwrap();
        raw_sock.flush().unwrap();
        let mut rest = String::new();
        raw_sock.read_to_string(&mut rest).unwrap();
        assert!(rest.contains("200 OK"));
        let recv_dir = rt.cfg.lock().unwrap().effective_receive_dir();
        assert_eq!(fs::read(recv_dir.join("chunked.txt")).unwrap(), b"hello world");

        // 4) Inline text/plain message -> 204 No Content + ClipboardText event
        let prep_txt = agent
            .post(&format!("{base}/api/localsend/v2/prepare-upload"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({
                "info": {"alias": "PhoneLS", "version": "2.1", "fingerprint": "px-2", "port": 53317, "protocol": "http"},
                "files": {
                    "t1": {"id": "t1", "fileName": "msg.txt", "size": 5, "fileType": "text/plain", "preview": "hello"}
                }
            }).to_string())
            .unwrap();
        assert_eq!(prep_txt.status(), 204);
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::ClipboardText { text, from_name } if text == "hello" && from_name == "PhoneLS")));

        // 5) Cancel session -> subsequent upload returns 403
        let prep3 = agent
            .post(&format!("{base}/api/localsend/v2/prepare-upload"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({
                "info": {"alias": "Pixel", "version": "2.1", "fingerprint": "px-1", "port": 53317, "protocol": "http"},
                "files": {
                    "fx": {"id": "fx", "fileName": "cancel.bin", "size": 4, "fileType": "application/octet-stream"}
                }
            }).to_string())
            .unwrap();
        let p3_json: serde_json::Value = serde_json::from_str(&prep3.into_string().unwrap()).unwrap();
        let sid3 = p3_json["sessionId"].as_str().unwrap();
        let tokx = p3_json["files"]["fx"].as_str().unwrap();
        let c_resp = agent.post(&format!("{base}/api/localsend/v2/cancel?sessionId={sid3}")).call().unwrap();
        assert_eq!(c_resp.status(), 200);
        let x_err = agent
            .post(&format!("{base}/api/localsend/v2/upload?sessionId={sid3}&fileId=fx&token={tokx}"))
            .send_bytes(b"1234")
            .unwrap_err();
        assert!(matches!(x_err, ureq::Error::Status(403, _)));

        // 6) Outbound send_files_to_localsend_peer_cancellable against live test server
        let src_file = dir.join("outbound_ls.txt");
        fs::write(&src_file, b"from auraisle to localsend").unwrap();
        let peer = super::super::protocol::OnlinePeer {
            id: "px-1".to_owned(),
            name: "Pixel".to_owned(),
            os: "Pixel 9".to_owned(),
            addr: format!("127.0.0.1:{port}"),
            last_seen: Instant::now(),
            pair_ready: false,
            protocol: super::super::protocol::PeerProtocol::LocalSendHttp,
        };
        let local_id = rt.identity.lock().unwrap().clone();
        let cancel_flag = AtomicBool::new(false);
        let mut last_done = 0u64;
        let sent_cnt = super::super::protocol::send_files_to_localsend_peer_cancellable(
            &peer,
            &local_id,
            &[src_file],
            &cancel_flag,
            |done, _| last_done = done,
        )
        .unwrap();
        assert_eq!(sent_cnt, 1);
        assert_eq!(last_done, 26);
        assert_eq!(fs::read(recv_dir.join("outbound_ls.txt")).unwrap(), b"from auraisle to localsend");

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_range_download_and_remote_input_endpoints_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-range-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let src = dir.join("sample.bin");
        fs::write(&src, b"0123456789ABCDEF").unwrap();
        rt.outbox.lock().unwrap().push(super::super::OutboxFile {
            id: "f1".to_owned(),
            name: "sample.bin".to_owned(),
            size: 16,
            at: "12:00".to_owned(),
            path: src,
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let resp = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/download/f1"))
            .set("X-Aura-Token", &tok)
            .set("Range", "bytes=6-11")
            .call()
            .unwrap();
        assert_eq!(resp.status(), 206);
        assert_eq!(resp.header("Accept-Ranges"), Some("bytes"));
        assert_eq!(resp.header("Content-Range"), Some("bytes 6-11/16"));
        assert_eq!(resp.into_string().unwrap(), "6789AB");

        for payload in [
            r#"{"kind":"move","dx":12,"dy":-8}"#,
            r#"{"kind":"click","button":"right"}"#,
            r#"{"kind":"scroll","dy":120}"#,
            r#"{"kind":"key","code":"page_down"}"#,
            r#"{"kind":"text","text":"hello"}"#,
        ] {
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
                .set("X-Aura-Token", &tok)
                .set("Content-Type", "application/json")
                .send_string(payload)
                .unwrap();
            assert_eq!(r.status(), 200);
        }
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Move { dx: 12, dy: -8 }))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Click { button }) if button == "right")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Scroll { dy: 120 }))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "page_down")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Text { text }) if text == "hello")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_volume_macros_e2ee_and_screenshot_auth_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-e2ee-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let fp = rt.cfg.lock().unwrap().device_fingerprint.clone();
        assert!(!fp.is_empty());

        {
            let mut snap = rt.remote_snapshot.lock().unwrap();
            snap.volume_pct = Some(42);
            snap.volume_muted = true;
        }
        let src = dir.join("e2ee.bin");
        fs::write(&src, b"ABCDEFGHIJKLMNOP").unwrap();
        rt.outbox.lock().unwrap().push(super::super::OutboxFile {
            id: "ef1".to_owned(),
            name: "e2ee.bin".to_owned(),
            size: 16,
            at: "12:00".to_owned(),
            path: src,
        });

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 1) Volume fields & E2EE response on remote/status
        let resp = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/status"))
            .set("X-Aura-Token", &tok)
            .set("X-Aura-Accept-Enc", "aes-256-gcm-v1")
            .call()
            .unwrap();
        assert_eq!(resp.header("X-Aura-Fingerprint"), Some(fp.as_str()));
        assert_eq!(resp.header("X-Aura-Enc"), Some("aes-256-gcm-v1"));
        let rnonce = resp.header("X-Aura-Nonce").unwrap().to_owned();
        let mut rbytes = Vec::new();
        resp.into_reader().read_to_end(&mut rbytes).unwrap();
        let plain = decrypt_mobile_payload(&tok, &rnonce, b"/api/mobile/remote/status", &rbytes).unwrap();
        let st: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(st["volume_pct"].as_u64(), Some(42));
        assert_eq!(st["volume_muted"].as_bool(), Some(true));

        // 2) Encrypted set_volume request & extended macros
        let (vn, vct) = encrypt_mobile_payload(
            &tok,
            b"/api/mobile/remote/media",
            br#"{"action":"set_volume","volume":65}"#,
        )
        .unwrap();
        let vr = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/media"))
            .set("X-Aura-Token", &tok)
            .set("X-Aura-Enc", "aes-256-gcm-v1")
            .set("X-Aura-Nonce", &vn)
            .set("X-Aura-Accept-Enc", "aes-256-gcm-v1")
            .send_bytes(&vct)
            .unwrap();
        assert_eq!(vr.status(), 200);

        for code in ["copy", "desktop_next", "task_view"] {
            let body = format!(r#"{{"kind":"key","code":"{code}"}}"#);
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
                .set("X-Aura-Token", &tok)
                .set("Content-Type", "application/json")
                .send_string(&body)
                .unwrap();
            assert_eq!(r.status(), 200);
        }

        // 3) Chunked encrypted upload
        let up_nonce = random_bytes::<12>();
        let key = derive_mobile_e2ee_key(&tok);
        let mut enc_stream = Vec::new();
        write_encrypted_chunk(&key, &up_nonce, 0, b"mobile-upload", b"hello ", &mut enc_stream).unwrap();
        write_encrypted_chunk(&key, &up_nonce, 1, b"mobile-upload", b"e2ee!", &mut enc_stream).unwrap();
        enc_stream.extend_from_slice(&0u32.to_be_bytes());
        let ur = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/upload?name=secret.txt"))
            .set("X-Aura-Token", &tok)
            .set("X-Aura-Enc", "aes-256-gcm-chunked-v1")
            .set("X-Aura-Nonce", &B64.encode(up_nonce))
            .send_bytes(&enc_stream)
            .unwrap();
        assert_eq!(ur.status(), 200);
        assert_eq!(fs::read(dir.join("secret.txt")).unwrap(), b"hello e2ee!");

        // 4) Chunked encrypted Range download (bytes 4..=9 -> "EFGHIJ")
        let dr = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/download/ef1"))
            .set("X-Aura-Token", &tok)
            .set("Range", "bytes=4-9")
            .set("X-Aura-Accept-Enc", "aes-256-gcm-chunked-v1")
            .call()
            .unwrap();
        assert_eq!(dr.status(), 206);
        assert_eq!(dr.header("X-Aura-Enc"), Some("aes-256-gcm-chunked-v1"));
        assert_eq!(dr.header("X-Aura-Plain-Length"), Some("6"));
        let dnonce: [u8; 12] = B64.decode(dr.header("X-Aura-Nonce").unwrap()).unwrap().try_into().unwrap();
        let mut enc_dl = Vec::new();
        dr.into_reader().read_to_end(&mut enc_dl).unwrap();
        let mut dec_dl = Vec::new();
        decrypt_chunk_stream(&key, &dnonce, b"mobile-download", &mut &enc_dl[..], &mut dec_dl, |_| {}).unwrap();
        assert_eq!(dec_dl, b"EFGHIJ");

        // 5) Screenshot blocked (403) for guest mobile token
        let sc = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/screenshot"))
            .set("X-Aura-Token", &tok)
            .call();
        assert!(matches!(sc, Err(ureq::Error::Status(403, _))));

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteVolume(65))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "copy")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "desktop_next")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "task_view")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_living_island_endpoints_and_wol_mac_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-island-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let trusted_tok = "trusted-island-tok-999".to_owned();
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "tm-i".to_owned(),
            name: "Pixel".to_owned(),
            token: trusted_tok.clone(),
            added_at: "12-26 21:00".to_owned(),
        });
        {
            let mut snap = rt.remote_snapshot.lock().unwrap();
            snap.pet_state = "Happy".to_owned();
            snap.pomo_running = true;
            snap.pomo_phase = "focus".to_owned();
            snap.pomo_remaining_secs = 900;
            snap.pomo_total_secs = 1500;
            snap.water_drunk_ml = 750;
            snap.water_goal_ml = 2000;
            snap.todos.push(super::super::RemoteTodoItem {
                index: 0,
                text: "Buy coffee".to_owned(),
                done: false,
            });
        }
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        let info_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/info"))
            .call().unwrap().into_string().unwrap();
        let info: serde_json::Value = serde_json::from_str(&info_raw).unwrap();
        assert_eq!(info["mac"].as_str(), Some("AA:BB:CC:DD:EE:FF"));

        let st_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/status"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        let st: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
        assert_eq!(st["pet_state"], "Happy");
        assert_eq!(st["pomo_running"], true);
        assert_eq!(st["water_drunk_ml"].as_u64(), Some(750));
        assert_eq!(st["todos"][0]["text"], "Buy coffee");
        assert_eq!(st["mac"], "AA:BB:CC:DD:EE:FF");

        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/pet"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"pat"}"#).unwrap();
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/pomo"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"toggle"}"#).unwrap();
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/water"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"ml":250}"#).unwrap();
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/todo"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"add","text":"Ship v6.1.0"}"#).unwrap();
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/todo"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"toggle","index":0}"#).unwrap();
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/open-url"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"url":"https://github.com"}"#).unwrap();
        let bad_url = agent.post(&format!("http://127.0.0.1:{port}/api/mobile/open-url"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"url":"file:///etc/passwd"}"#);
        assert!(matches!(bad_url, Err(ureq::Error::Status(400, _))));
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power"))
            .set("X-Aura-Token", &trusted_tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"mute_and_lock"}"#).unwrap();
        for code in ["task_mgr", "show_desktop", "emoji", "explorer"] {
            agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
                .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
                .send_string(&format!(r#"{{"kind":"key","code":"{code}"}}"#)).unwrap();
        }

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetInteract(a) if a == "pat")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePomo(a) if a == "toggle")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteWater(250))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteTodo { action, text, .. } if action == "add" && text == "Ship v6.1.0")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteTodo { action, index: 0, .. } if action == "toggle")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteOpenUrl(u) if u == "https://github.com")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePower(a) if a == "mute_and_lock")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "task_mgr")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mobile_v620_pet_fleet_brightness_cover_and_abs_click_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-v620-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let trusted_tok = "trusted-v620-tok-888".to_owned();
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "tm-620".to_owned(),
            name: "OnePlus".to_owned(),
            token: trusted_tok.clone(),
            added_at: "12-26 22:00".to_owned(),
        });
        {
            let mut snap = rt.remote_snapshot.lock().unwrap();
            snap.cpu_watts = Some(35.2);
            snap.cpu_mhz = Some(4200.0);
            snap.cpu_cores = vec![12, 34, 56, 78];
            snap.ram_used_mb = Some(10240);
            snap.ram_total_mb = Some(32768);
            snap.gpu_name = "RTX 4070".to_owned();
            snap.gpu_watts = Some(48.5);
            snap.vram_used_mb = Some(2048);
            snap.vram_total_mb = Some(12288);
            snap.disk_read_bps = Some(1024 * 1024);
            snap.disk_write_bps = Some(512 * 1024);
            snap.disk_active_pct = Some(14.0);
            snap.media_lyric = "晚风吹过银河".to_owned();
            snap.media_cover_hash = "cov-1".to_owned();
            snap.brightness_pct = Some(68);
            snap.pet_shape = 35;
            snap.pet_color_rgb = [255, 114, 40];
            snap.pet_affinity = 42;
            snap.pet_companion_days = 7;
            snap.pet_today_interactions = 5;
            snap.pet_sleeping = false;
            snap.ai_agents.push(super::super::RemoteAiAgent {
                tool: "Claude Code".to_owned(),
                project: "Dao".to_owned(),
                state: "Working".to_owned(),
                elapsed_secs: 95,
                step: "Running tests".to_owned(),
            });
            snap.ai_conflicts.push("main.rs (Claude × Codex)".to_owned());
            snap.ai_quotas.push(super::super::RemoteAiQuota {
                id: "q1".to_owned(),
                provider: "Claude".to_owned(),
                alias: "Claude Pro".to_owned(),
                plan: "Pro".to_owned(),
                accent_rgb: [217, 119, 87],
                windows: vec![super::super::RemoteAiQuotaWindow {
                    label: "5小时".to_owned(),
                    remaining_pct: Some(72.5),
                    value_text: "72.5%".to_owned(),
                    reset_text: "2小时后重置".to_owned(),
                }],
                error: String::new(),
                stale: false,
                busy: false,
            });
        }
        *rt.media_cover_jpeg.lock().unwrap() = Some(("cov-1".to_owned(), vec![0xFF, 0xD8, 0xFF, 0xD9]));

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let st_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/status"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        let st: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
        assert_eq!(st["media_lyric"], "晚风吹过银河");
        assert_eq!(st["media_cover_hash"], "cov-1");
        assert_eq!(st["brightness_pct"].as_u64(), Some(68));
        assert_eq!(st["pet_shape"].as_u64(), Some(35));
        assert_eq!(st["pet_color_rgb"][0].as_u64(), Some(255));
        assert_eq!(st["pet_affinity"].as_u64(), Some(42));
        assert_eq!(st["ai_agents"][0]["tool"], "Claude Code");
        assert_eq!(st["ai_conflicts"][0], "main.rs (Claude × Codex)");
        assert_eq!(st["ai_quotas"][0]["provider"], "Claude");
        assert_eq!(st["ai_quotas"][0]["windows"][0]["label"], "5小时");
        assert_eq!(st["cpu_cores"][2].as_u64(), Some(56));
        assert_eq!(st["ram_total_mb"].as_u64(), Some(32768));
        assert_eq!(st["gpu_name"], "RTX 4070");
        assert_eq!(st["vram_total_mb"].as_u64(), Some(12288));
        assert_eq!(st["disk_read_bps"].as_u64(), Some(1024 * 1024));

        // phone-notify with pkg and icon_b64
        {
            use base64::Engine;
            let sample_icon = vec![0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            let icon_b64 = base64::engine::general_purpose::STANDARD.encode(&sample_icon);
            agent.post(&format!("http://127.0.0.1:{port}/api/mobile/phone-notify"))
                .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
                .send_string(&serde_json::json!({
                    "pkg": "com.android.systemui",
                    "app": "系统",
                    "title": "充电完成",
                    "body": "电池已充满",
                    "device_name": "PKJ110",
                    "icon_b64": icon_b64,
                }).to_string()).unwrap();
        }

        let cov = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/media-cover"))
            .set("X-Aura-Token", &tok)
            .set("X-Aura-Accept-Enc", "aes-256-gcm-v1")
            .call().unwrap();
        assert_eq!(cov.status(), 200);
        assert_eq!(cov.header("X-Aura-Enc"), Some("aes-256-gcm-v1"));
        let cnonce = cov.header("X-Aura-Nonce").unwrap().to_owned();
        let mut cbytes = Vec::new();
        cov.into_reader().read_to_end(&mut cbytes).unwrap();
        let cplain = decrypt_mobile_payload(&tok, &cnonce, b"/api/mobile/remote/media-cover", &cbytes).unwrap();
        assert_eq!(cplain, vec![0xFF, 0xD8, 0xFF, 0xD9]);

        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/brightness"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"pct":72}"#).unwrap();

        for p in [r#"{"action":"feed"}"#, r#"{"action":"sleep"}"#, r#"{"action":"say","text":"加油呀!"}"#] {
            agent.post(&format!("http://127.0.0.1:{port}/api/mobile/island/pet"))
                .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
                .send_string(p).unwrap();
        }

        // abs_click must be forbidden for guest token
        let guest_abs = agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"kind":"abs_click","x":0.5,"y":0.25,"button":"left"}"#);
        assert!(matches!(guest_abs, Err(ureq::Error::Status(403, _))));

        // abs_click succeeds for trusted token
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
            .set("X-Aura-Token", &trusted_tok).set("Content-Type", "application/json")
            .send_string(r#"{"kind":"abs_click","x":0.5,"y":0.25,"button":"left"}"#).unwrap();

        for code in ["save", "close_tab", "find"] {
            agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
                .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
                .send_string(&format!(r#"{{"kind":"key","code":"{code}"}}"#)).unwrap();
        }

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteBrightness(72))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetInteract(a) if a == "feed")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetInteract(a) if a == "sleep")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetMessage(m) if m == "加油呀!")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::AbsClick { x_bp: 5000, y_bp: 2500, button, monitor: 0 }) if button == "left")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "save")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "close_tab")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "find")));
        assert!(evs.iter().any(|e| matches!(
            e,
            LanEvent::PhoneNotification { pkg, app, icon_png, .. }
            if pkg == "com.android.systemui" && app == "系统" && icon_png.as_deref().map(|b| b.len()) == Some(8)
        )));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trusted_mobile_pair_request_auto_approves_without_pc_prompt() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-trustauto-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let trusted_tok = "trusted-auto-connect-tok-999".to_owned();
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "tm-auto".to_owned(),
            name: "MyOnePlus".to_owned(),
            token: trusted_tok.clone(),
            added_at: "12-26 22:45".to_owned(),
        });

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        // 1) Trusted token in `tokens` auto-approves with zero PC prompt event
        let raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/pair/request"))
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({
                "device_name": "MyOnePlus",
                "tokens": ["stale-tok-123", trusted_tok],
            }).to_string())
            .unwrap()
            .into_string()
            .unwrap();
        let resp: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(resp["status"], "approved");
        assert_eq!(resp["auto_approved"], true);
        assert_eq!(resp["trusted"], true);
        assert_eq!(resp["token"], trusted_tok);
        assert!(rt.events.lock().unwrap().iter().all(|e| !matches!(e, LanEvent::MobilePairRequest { .. })));

        // 2) Trusted device calling trust/request returns approved immediately without popup
        let tr_raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/trust/request"))
            .set("X-Aura-Token", &trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"name":"MyOnePlus"}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let tr: serde_json::Value = serde_json::from_str(&tr_raw).unwrap();
        assert_eq!(tr["status"], "approved");
        assert_eq!(tr["already_trusted"], true);
        assert!(rt.events.lock().unwrap().iter().all(|e| !matches!(e, LanEvent::TrustRequestReceived { .. })));

        // 3) Unknown token still requests PC approval
        let raw2 = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/pair/request"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"device_name":"GuestPhone","tokens":["unknown-tok"]}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let resp2: serde_json::Value = serde_json::from_str(&raw2).unwrap();
        assert!(resp2.get("request_id").and_then(|s| s.as_str()).is_some_and(|s| !s.is_empty()));
        assert!(rt.events.lock().unwrap().iter().any(|e| matches!(e, LanEvent::MobilePairRequest { name, .. } if name == "GuestPhone")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v630_notif_reply_call_shelf_download_and_long_poll_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-v630-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();

        // Prepare shelf file
        let shelf_path = dir.join("notes.txt");
        fs::write(&shelf_path, b"hello-shelf-630").unwrap();
        rt.shelf_files.lock().unwrap().push(super::super::OutboxFile {
            id: "sh_test1".to_owned(),
            name: "notes.txt".to_owned(),
            size: 15,
            at: "08:00".to_owned(),
            path: shelf_path,
        });

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
        // 1) phone-notify with sbn_key and can_reply
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/phone-notify"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"pkg":"com.tencent.mm","app":"微信","title":"Alice","body":"hi","sbn_key":"0|com.tencent.mm|7|null|1","can_reply":true}"#)
            .unwrap();

        // 2) phone-call
        agent.post(&format!("http://127.0.0.1:{port}/api/mobile/phone-call"))
            .set("X-Aura-Token", &tok).set("Content-Type", "application/json")
            .send_string(r#"{"state":"ringing","caller":"Bob","detail":"Mobile"}"#)
            .unwrap();

        // 3) shelf-download
        let body = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/shelf-download/sh_test1"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        assert_eq!(body, "hello-shelf-630");

        // 4) state snapshot includes shelf_files
        let st_raw = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/state"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        let st: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
        assert_eq!(st["shelf_files"][0]["id"], "sh_test1");

        // 5) long-poll pair/poll?wait=1 wakes immediately when approved on another thread
        let req_raw = agent.post(&format!("http://127.0.0.1:{port}/api/mobile/pair/request"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"device_name":"FastPhone"}"#)
            .unwrap().into_string().unwrap();
        let req_v: serde_json::Value = serde_json::from_str(&req_raw).unwrap();
        let req_id = req_v["request_id"].as_str().unwrap().to_owned();
        let rt_bg = Arc::clone(&rt);
        let id_bg = req_id.clone();
        let t0 = Instant::now();
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            if let Ok(mut g) = rt_bg.pending_trusts.lock() {
                if let Some(item) = g.iter_mut().find(|r| r.id == id_bg) {
                    item.status = "approved".to_owned();
                    item.issued_token = Some("fast-tok-630".to_owned());
                }
            }
            rt_bg.notify_pair_signal();
        });
        let poll_raw = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/pair/poll?id={req_id}&wait=1"))
            .call().unwrap().into_string().unwrap();
        let elapsed = t0.elapsed();
        h.join().unwrap();
        let pv: serde_json::Value = serde_json::from_str(&poll_raw).unwrap();
        assert_eq!(pv["status"], "approved");
        assert_eq!(pv["token"], "fast-tok-630");
        assert!(elapsed < Duration::from_secs(2), "long-poll should wake immediately, took {elapsed:?}");

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(
            e,
            LanEvent::PhoneNotification { sbn_key, can_reply, .. }
            if sbn_key == "0|com.tencent.mm|7|null|1" && *can_reply
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            LanEvent::PhoneCall { state, caller, .. }
            if state == "ringing" && caller == "Bob"
        )));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v640_shutdown_and_shelf_preview_endpoints_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-v640-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let trusted_tok = "trusted-tok-v640".to_owned();
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "tm-640".to_owned(),
            name: "Pixel".to_owned(),
            token: trusted_tok.clone(),
            added_at: "08:15".to_owned(),
        });

        let text_path = dir.join("hello.rs");
        fs::write(&text_path, b"fn main() { println!(\"hi\"); }").unwrap();
        let img_path = dir.join("sample.png");
        let img = image::RgbImage::from_fn(200, 120, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 128]));
        img.save(&img_path).unwrap();

        {
            let mut g = rt.shelf_files.lock().unwrap();
            g.push(super::super::OutboxFile {
                id: "sh_txt".to_owned(),
                name: "hello.rs".to_owned(),
                size: 29,
                at: "08:15".to_owned(),
                path: text_path,
            });
            g.push(super::super::OutboxFile {
                id: "sh_img".to_owned(),
                name: "sample.png".to_owned(),
                size: fs::metadata(&img_path).unwrap().len(),
                at: "08:15".to_owned(),
                path: img_path,
            });
        }

        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build();
        // 1) Guest cannot shutdown (403)
        let guest_res = agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power"))
            .set("X-Aura-Token", &guest_tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"shutdown"}"#);
        assert!(matches!(guest_res, Err(ureq::Error::Status(403, _))));

        // 2) Trusted device can shutdown (200)
        let trust_res = agent.post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power"))
            .set("X-Aura-Token", &trusted_tok).set("Content-Type", "application/json")
            .send_string(r#"{"action":"shutdown"}"#);
        assert_eq!(trust_res.unwrap().status(), 200);

        // 3) Text preview returns 200 with content
        let prev_raw = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/shelf-preview/sh_txt"))
            .set("X-Aura-Token", &guest_tok)
            .call().unwrap().into_string().unwrap();
        let pv: serde_json::Value = serde_json::from_str(&prev_raw).unwrap();
        assert_eq!(pv["ok"], true);
        assert_eq!(pv["name"], "hello.rs");
        assert!(pv["text"].as_str().unwrap().contains("fn main()"));

        // 4) Image thumb returns JPEG bytes starting with FF D8
        let mut jpeg_bytes = Vec::new();
        agent.get(&format!("http://127.0.0.1:{port}/api/mobile/shelf-thumb/sh_img?w=128"))
            .set("X-Aura-Token", &guest_tok)
            .call().unwrap().into_reader().read_to_end(&mut jpeg_bytes).unwrap();
        assert!(jpeg_bytes.len() > 2 && jpeg_bytes[0] == 0xFF && jpeg_bytes[1] == 0xD8);

        // 5) Non-image shelf-thumb returns 415
        let non_img = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/shelf-thumb/sh_txt?w=128"))
            .set("X-Aura-Token", &guest_tok)
            .call();
        assert!(matches!(non_img, Err(ureq::Error::Status(415, _))));

        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePower(a) if a == "shutdown")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hangup_wake_power_actions_and_unlock_trust_gate() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-unlock-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let trusted_tok = "trusted-tok-unlock-test-001";
        rt.cfg.lock().unwrap().trusted_mobiles.push(crate::lan_share::TrustedMobile {
            id: "pixel-unlock-test".to_owned(),
            name: "Pixel".to_owned(),
            token: trusted_tok.to_owned(),
            added_at: "12-30".to_owned(),
        });
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(3))
            .build();

        // Guest denied on unlock endpoint (403)
        let guest_unlock = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/unlock"))
            .set("X-Aura-Token", &guest_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"password":"abc"}"#);
        assert!(matches!(guest_unlock, Err(ureq::Error::Status(403, _))));

        // Trusted device succeeds on unlock endpoint with explicit cred_type (test stub returns WokeOnly)
        let trust_unlock = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/unlock"))
            .set("X-Aura-Token", &trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"password":"","cred_type":"pin"}"#)
            .unwrap();
        assert_eq!(trust_unlock.status(), 200);

        // Trusted device can send screen_off, hangup_toggle and wake
        for act in ["screen_off", "hangup_toggle", "wake"] {
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/power"))
                .set("X-Aura-Token", &trusted_tok)
                .set("Content-Type", "application/json")
                .send_string(&format!(r#"{{"action":"{act}"}}"#))
                .unwrap();
            assert_eq!(r.status(), 200);
        }

        // Status endpoint exposes lock/hangup/helper keys
        let st_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/status"))
            .set("X-Aura-Token", &trusted_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        let st: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
        assert!(st.get("screen_locked").is_some());
        assert!(st.get("hangup_active").is_some());
        assert!(st.get("unlock_helper_ready").is_some());

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_phone_command_isolation_invalid_image_422_and_screen_stream_auth() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-multi-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let tok_a = "trusted-tok-phone-a-123456";
        let tok_b = "trusted-tok-phone-b-654321";
        {
            let mut cfg = rt.cfg.lock().unwrap();
            cfg.trusted_mobiles.push(super::super::TrustedMobile {
                id: "m1".to_owned(),
                name: "PhoneA".to_owned(),
                token: tok_a.to_owned(),
                added_at: "12-27 20:00".to_owned(),
            });
            cfg.trusted_mobiles.push(super::super::TrustedMobile {
                id: "m2".to_owned(),
                name: "PhoneB".to_owned(),
                token: tok_b.to_owned(),
                added_at: "12-27 20:01".to_owned(),
            });
        }
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 1) Phone A and Phone B post notifications with different sbn_keys
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/phone-notify"))
            .set("X-Aura-Token", tok_a)
            .set("Content-Type", "application/json")
            .send_string(r#"{"app":"微信","title":"A","body":"hi","sbn_key":"sbn-a","device_name":"PhoneA"}"#)
            .unwrap();
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/phone-notify"))
            .set("X-Aura-Token", tok_b)
            .set("Content-Type", "application/json")
            .send_string(r#"{"app":"QQ","title":"B","body":"yo","sbn_key":"sbn-b","device_name":"PhoneB"}"#)
            .unwrap();
        let key_a = format!("t_{}", &super::super::protocol::sha256_hex(tok_a.as_bytes())[..12]);
        let key_b = format!("t_{}", &super::super::protocol::sha256_hex(tok_b.as_bytes())[..12]);
        assert_eq!(rt.notif_key_owners.lock().unwrap().get("sbn-a").map(String::as_str), Some(key_a.as_str()));
        assert_eq!(rt.notif_key_owners.lock().unwrap().get("sbn-b").map(String::as_str), Some(key_b.as_str()));

        // 2) Targeted dismiss for sbn-a only arrives on Phone A; broadcast find_phone arrives on both
        rt.enqueue_command("dismiss_notif", "sbn-a", Some(key_a.clone()));
        rt.enqueue_command("find_phone", "", None);
        let b_cmds = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/commands"))
            .set("X-Aura-Token", tok_b)
            .call().unwrap().into_string().unwrap();
        assert!(!b_cmds.contains("sbn-a"));
        assert!(b_cmds.contains("find_phone"));
        let a_cmds = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/commands"))
            .set("X-Aura-Token", tok_a)
            .call().unwrap().into_string().unwrap();
        assert!(a_cmds.contains("sbn-a"));
        assert!(a_cmds.contains("find_phone"));

        // 3) Corrupted image bytes return 422 instead of silent 200
        let bad_img = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/clipboard"))
            .set("X-Aura-Token", tok_a)
            .set("Content-Type", "image/jpeg")
            .send_bytes(b"not-a-valid-jpeg");
        assert!(matches!(bad_img, Err(ureq::Error::Status(422, _))));

        // 4) screen-stream rejects unauthenticated (401) and guest (403)
        let ss_401 = agent.get(&format!("http://127.0.0.1:{port}/api/mobile/remote/screen-stream")).call();
        assert!(matches!(ss_401, Err(ureq::Error::Status(401, _))));
        let ss_403 = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/screen-stream"))
            .set("X-Aura-Token", &guest_tok)
            .call();
        assert!(matches!(ss_403, Err(ureq::Error::Status(403, _))));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_sync_clock_stream_peer_auth_and_config_work() {
        let dir = std::env::temp_dir().join(format!("auraisle-lan-aud-{}", random_hex(4)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let psk = [7u8; 32];
        rt.cfg.lock().unwrap().trusted_peers.push(TrustedPeer {
            id: "pc-peer-1".to_owned(),
            name: "DeskPC".to_owned(),
            os: "Windows".to_owned(),
            last_addr: "127.0.0.1:45822".to_owned(),
            psk_b64: B64.encode(psk),
            paired_at: 0,
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 1) Clock endpoint returns t0/t1/t2
        let clk_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/audio/clock?t0=12345"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        let clk: serde_json::Value = serde_json::from_str(&clk_raw).unwrap();
        assert_eq!(clk["t0"].as_u64(), Some(12345));
        assert!(clk["t2"].as_u64().unwrap() >= clk["t1"].as_u64().unwrap());

        // 2) Config updates delay and codec
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/config"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"sync_delay_ms":180,"codec":"pcm"}"#)
            .unwrap();
        assert_eq!(rt.audio_hub.sync_delay_ms.load(Ordering::Acquire), 180);
        assert_eq!(rt.audio_hub.default_codec.load(Ordering::Acquire), super::super::audio_sync::CODEC_PCM);

        // 3) Mobile encrypted stream receives synthetic ADPCM frame
        let rt_pub = Arc::clone(&rt);
        let pub_handle = std::thread::spawn(move || {
            for _ in 0..40 {
                if rt_pub.audio_hub.listener_count() > 0 {
                    let pcm = vec![1200i16; super::super::audio_sync::FRAME_I16_COUNT];
                    rt_pub.audio_hub.publish_pcm(&pcm, 987_654, false, false);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(
            s,
            "GET /api/mobile/audio/stream?codec=adpcm HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Aura-Token: {tok}\r\nX-Aura-Accept-Enc: aes-256-gcm-chunked-v1\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut br = BufReader::new(s);
        let mut status_line = String::new();
        br.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("200 OK"));
        let mut nonce_b64 = String::new();
        loop {
            let mut line = String::new();
            br.read_line(&mut line).unwrap();
            if line.trim().is_empty() { break; }
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("x-aura-nonce") {
                    nonce_b64 = v.trim().to_owned();
                }
            }
        }
        let base_nonce: [u8; 12] = B64.decode(nonce_b64).unwrap().try_into().unwrap();
        let key = derive_mobile_e2ee_key(&tok);
        let plain = read_encrypted_chunk(&key, &base_nonce, 0, b"audio-stream", &mut br, 4096).unwrap().unwrap();
        let (hdr, pay) = super::super::audio_sync::unpack_audio_frame(&plain).unwrap();
        assert_eq!(hdr.capture_us, 987_654);
        assert_eq!(hdr.codec, super::super::audio_sync::CODEC_ADPCM);
        assert_eq!(pay.len(), super::super::audio_sync::ADPCM_FRAME_BYTES);
        pub_handle.join().unwrap();
        drop(br);
        rt.audio_hub.kick_all();

        // 4) Peer audio clock rejects bad signature (401) and accepts valid HMAC
        let bad_peer = agent
            .get(&format!("http://127.0.0.1:{port}/api/peer/audio/clock?t0=1"))
            .set("X-Aura-Peer", "pc-peer-1")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", "bad-sig")
            .call();
        assert!(matches!(bad_peer, Err(ureq::Error::Status(401, _))));
        let valid_sig = super::super::protocol::compute_peer_audio_sig(&psk, "pc-peer-1", "bm9uY2U=");
        let ok_peer = agent
            .get(&format!("http://127.0.0.1:{port}/api/peer/audio/clock?t0=99"))
            .set("X-Aura-Peer", "pc-peer-1")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .call().unwrap();
        assert_eq!(ok_peer.status(), 200);

        // 5) Mobile UDP join -> status synced_devices -> leave
        let join_raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/join"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"role":"listener","codec":"adpcm","device_name":"PKJ110"}"#)
            .unwrap().into_string().unwrap();
        let join_j: serde_json::Value = serde_json::from_str(&join_raw).unwrap();
        let sid = join_j["session_id"].as_u64().unwrap();
        assert!(sid > 0 && join_j["udp_port"].as_u64().unwrap() > 0);
        assert_eq!(rt.audio_hub.listener_count(), 1);

        let st_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/audio/status"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        assert!(st_raw.contains("PKJ110"));
        assert!(st_raw.contains("synced_devices"));

        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/leave"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(&serde_json::json!({ "session_id": sid }).to_string())
            .unwrap();
        assert_eq!(rt.audio_hub.listener_count(), 0);

        // 6) Peer UDP join works with HMAC
        let pj = agent
            .post(&format!("http://127.0.0.1:{port}/api/peer/audio/join"))
            .set("X-Aura-Peer", "pc-peer-1")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .set("Content-Type", "application/json")
            .send_string(r#"{"codec":"adpcm"}"#)
            .unwrap().into_string().unwrap();
        assert!(pj.contains("udp_port"));
        rt.audio_hub.shutdown();

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_media_sync_and_remote_device_volume_routes_work() {
        let _media_guard = super::super::tests::REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("aura_aud_ext_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let psk = [11u8; 32];
        rt.cfg.lock().unwrap().trusted_peers.push(TrustedPeer {
            id: "pc-peer-ext".to_owned(),
            name: "PeerExt".to_owned(),
            os: "Windows".to_owned(),
            last_addr: "127.0.0.1:45822".to_owned(),
            psk_b64: B64.encode(psk),
            paired_at: 1,
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 1) Phone posts active song metadata -> peer media endpoint serves it & deduplicates cover hash
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/media"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"source_device":"PKJ110","title":"TestSong","artist":"TestArtist","playing":true,"duration_secs":180,"cover_hash":"h1"}"#)
            .unwrap();
        let global_rt = super::super::runtime();
        let _ = global_rt.audio_hub.begin_uplink("PKJ110");
        let valid_sig = super::super::protocol::compute_peer_audio_sig(&psk, "pc-peer-ext", "bm9uY2U=");
        let media_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/peer/audio/media?cover_hash=old"))
            .set("X-Aura-Peer", "pc-peer-ext")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .call().unwrap().into_string().unwrap();
        let mv: serde_json::Value = serde_json::from_str(&media_raw).unwrap();
        assert_eq!(mv["title"], "TestSong");
        assert_eq!(mv["artist"], "TestArtist");
        global_rt.audio_hub.stop_uplink();

        // 2) Mobile route sets host volume & calibration offset
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/route"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"set_device_volume","target_id":"host","gain_pct":72,"muted":true}"#)
            .unwrap();
        agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/route"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"set_offset","offset_ms":180}"#)
            .unwrap();
        assert_eq!(global_rt.audio_receiver.volume(), (72, true));

        // 3) Peer route sets local receive volume
        agent
            .post(&format!("http://127.0.0.1:{port}/api/peer/audio/route"))
            .set("X-Aura-Peer", "pc-peer-ext")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"set_volume","gain_pct":125,"muted":false}"#)
            .unwrap();
        assert_eq!(global_rt.audio_receiver.volume(), (125, false));

        // 4) Status exposes now_playing & offset & volume fields
        let st_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/audio/status"))
            .set("X-Aura-Token", &tok)
            .call().unwrap().into_string().unwrap();
        assert!(st_raw.contains("local_offset_ms"));
        assert!(st_raw.contains("now_playing"));
        assert!(st_raw.contains("host_gain_pct"));

        super::super::clear_synced_remote_media();
        super::super::audio_set_recv_volume(100, false);
        super::super::audio_set_local_offset_ms(0);
        rt.audio_hub.shutdown();
        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn synced_remote_song_empty_artist_passes_is_music() {
        let _media_guard = super::super::tests::REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = super::super::runtime();
        let _ = rt.audio_hub.begin_uplink("PKJ110");
        super::super::update_synced_remote_media(super::super::SyncedSongInfo {
            source_device: "PKJ110".to_owned(),
            source_peer_id: "mob-1".to_owned(),
            title: "PureTrack".to_owned(),
            artist: String::new(),
            album: String::new(),
            playing: true,
            position_secs: 12.0,
            duration_secs: 200.0,
            position_ms: 12_000,
            duration_ms: 200_000,
            lyric_line: "测试歌词".to_owned(),
            lyric_sub: "test lyric".to_owned(),
            lyric_hash: String::new(),
            cover_hash: String::new(),
            cover_url: String::new(),
            cover_b64: None,
            updated_unix_ms: 1,
        });
        let np = super::super::current_synced_remote_now_playing().expect("should yield synced NowPlaying");
        assert!(crate::smtc::is_synced_remote_source(&np.source));
        assert!(np.is_music(), "synced remote song with empty artist must pass is_music()");
        assert!(!np.artist.trim().is_empty());
        super::super::clear_synced_remote_media();
        rt.audio_hub.stop_uplink();
    }

    #[test]
    fn audio_device_profile_auto_save_and_restore() {
        let test_key = "dev-bt-test-profile-1";
        super::super::update_config(|c| {
            c.audio_device_profiles.insert(
                test_key.to_owned(),
                super::super::AudioDeviceProfile {
                    device_id: test_key.to_owned(),
                    device_name: "Test BT".to_owned(),
                    offset_ms: 165,
                    gain_pct: 88,
                    muted: false,
                    channel_role: 1,
                    eq_preset: 2,
                },
            );
            c.audio_local_offset_ms = 0;
            c.audio_recv_gain_pct = 100;
            c.audio_recv_muted = false;
            c.audio_channel_role = 0;
            c.audio_eq_preset = 0;
        });
        let applied = super::super::audio_apply_device_profile_for(test_key).expect("profile should apply");
        assert_eq!(applied.offset_ms, 165);
        assert_eq!(applied.gain_pct, 88);
        assert_eq!(applied.channel_role, 1);
        assert_eq!(applied.eq_preset, 2);
        let cfg = super::super::config();
        assert_eq!(cfg.audio_local_offset_ms, 165);
        assert_eq!(cfg.audio_recv_gain_pct, 88);
        assert_eq!(cfg.audio_channel_role, 1);
        assert_eq!(cfg.audio_eq_preset, 2);
        super::super::update_config(|c| {
            c.audio_device_profiles.remove(test_key);
            c.audio_local_offset_ms = 0;
            c.audio_recv_gain_pct = 100;
            c.audio_channel_role = 0;
            c.audio_eq_preset = 0;
        });
    }

    #[test]
    fn peer_offer_audio_accepts_explicit_trusted_offer_even_when_auto_accept_false() {
        let _media_guard = super::super::tests::REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("aura_aud_offer_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let psk = [23u8; 32];
        rt.cfg.lock().unwrap().trusted_peers.push(TrustedPeer {
            id: "pc-peer-offer".to_owned(),
            name: "PeerOffer".to_owned(),
            os: "Windows".to_owned(),
            last_addr: "127.0.0.1:45822".to_owned(),
            psk_b64: B64.encode(psk),
            paired_at: 1,
        });
        super::super::update_config(|c| {
            c.audio_auto_accept_offer = false;
            c.audio_listen_sources.retain(|x| x != "pc-peer-offer");
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let valid_sig = super::super::protocol::compute_peer_audio_sig(&psk, "pc-peer-offer", "bm9uY2U=");

        let r_on = agent
            .post(&format!("http://127.0.0.1:{port}/api/peer/audio/route"))
            .set("X-Aura-Peer", "pc-peer-offer")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"offer_audio","active":true}"#)
            .unwrap();
        assert_eq!(r_on.status(), 200);
        assert!(
            super::super::config().audio_listen_sources.iter().any(|x| x == "pc-peer-offer"),
            "已认证信任电脑显式发送 offer_audio(true) 应无视 audio_auto_accept_offer=false 立即加入"
        );

        let r_off = agent
            .post(&format!("http://127.0.0.1:{port}/api/peer/audio/route"))
            .set("X-Aura-Peer", "pc-peer-offer")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"offer_audio","active":false}"#)
            .unwrap();
        assert_eq!(r_off.status(), 200);
        assert!(
            !super::super::config().audio_listen_sources.iter().any(|x| x == "pc-peer-offer"),
            "offer_audio(false) 应移除监听来源"
        );

        rt.audio_hub.shutdown();
        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_media_cmd_apps_and_chirp_probe_routes_work() {
        let dir = std::env::temp_dir().join(format!("aura_aud_ext2_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let psk = [19u8; 32];
        rt.cfg.lock().unwrap().trusted_peers.push(TrustedPeer {
            id: "pc-peer-mcmd".to_owned(),
            name: "PeerMCmd".to_owned(),
            os: "Windows".to_owned(),
            last_addr: "127.0.0.1:45822".to_owned(),
            psk_b64: B64.encode(psk),
            paired_at: 1,
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let valid_sig = super::super::protocol::compute_peer_audio_sig(&psk, "pc-peer-mcmd", "bm9uY2U=");

        let mcmd_resp = agent
            .post(&format!("http://127.0.0.1:{port}/api/peer/audio/media-cmd"))
            .set("X-Aura-Peer", "pc-peer-mcmd")
            .set("X-Aura-Auth-Nonce", "bm9uY2U=")
            .set("X-Aura-Auth-Sig", &valid_sig)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"next"}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(mcmd_resp.contains("true"));
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteMediaCmd(a) if a == "next")));

        let apps_resp = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/audio/apps"))
            .set("X-Aura-Token", &tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(apps_resp.contains("\"apps\""));

        let probe_resp = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/audio/chirp-probe"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string("{}")
            .unwrap()
            .into_string()
            .unwrap();
        assert!(probe_resp.contains("\"ok\":true"));

        rt.audio_hub.shutdown();
        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sse_state_snapshot_includes_live_now_playing() {
        let rt = super::super::runtime();
        let rev_before = rt.sse_rev.load(Ordering::Acquire);
        super::super::publish_local_song_info(super::super::SyncedSongInfo {
            source_device: "TestPC".to_owned(),
            source_peer_id: "pc-1".to_owned(),
            title: "MidnightSync".to_owned(),
            artist: "AuraArtist".to_owned(),
            album: "TestAlbum".to_owned(),
            playing: true,
            position_secs: 20.0,
            duration_secs: 180.0,
            position_ms: 20_000,
            duration_ms: 180_000,
            lyric_line: "测试同步歌词".to_owned(),
            lyric_sub: "Test lyric".to_owned(),
            lyric_hash: String::new(),
            cover_hash: "cov-sse-1".to_owned(),
            cover_url: String::new(),
            cover_b64: None,
            updated_unix_ms: 42,
        });
        let rev_after = rt.sse_rev.load(Ordering::Acquire);
        assert!(rev_after > rev_before, "publishing new song must bump sse_rev");
        let snap = rt.state_snapshot_json();
        assert_eq!(snap["now_playing"]["title"], "MidnightSync");
        assert_eq!(snap["now_playing"]["lyric_line"], "测试同步歌词");
        super::super::clear_local_song_info();
    }

    #[test]
    fn synced_remote_media_advances_frozen_position_and_preserves_enriched_meta() {
        let _media_guard = super::super::tests::REMOTE_MEDIA_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let rt = super::super::runtime();
        let _ = rt.audio_hub.begin_uplink("PKJ110");
        let mut png = Vec::new();
        image::RgbImage::from_pixel(32, 32, image::Rgb([12, 160, 220]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let b64 = B64.encode(&png);
        super::super::update_synced_remote_media(super::super::SyncedSongInfo {
            source_device: "PKJ110".to_owned(),
            source_peer_id: "mob-1".to_owned(),
            title: "FrozenAnchor".to_owned(),
            artist: "TestArtist".to_owned(),
            album: "TestAlbum".to_owned(),
            playing: true,
            position_secs: 0.0,
            duration_secs: 200.0,
            position_ms: 0,
            duration_ms: 200_000,
            lyric_line: "第一句".to_owned(),
            lyric_sub: "Line 1".to_owned(),
            lyric_hash: String::new(),
            cover_hash: "cov-freeze-1".to_owned(),
            cover_url: String::new(),
            cover_b64: Some(b64),
            updated_unix_ms: 100,
        });
        std::thread::sleep(Duration::from_millis(420));
        // 模拟 Android 再次上报冻结的 0.0s 位置且无封面/无时长/无歌词
        super::super::update_synced_remote_media(super::super::SyncedSongInfo {
            source_device: "PKJ110".to_owned(),
            source_peer_id: "mob-1".to_owned(),
            title: "FrozenAnchor".to_owned(),
            artist: "TestArtist".to_owned(),
            album: "TestAlbum".to_owned(),
            playing: true,
            position_secs: 0.0,
            duration_secs: 0.0,
            position_ms: 0,
            duration_ms: 0,
            lyric_line: String::new(),
            lyric_sub: String::new(),
            lyric_hash: String::new(),
            cover_hash: String::new(),
            cover_url: String::new(),
            cover_b64: None,
            updated_unix_ms: 200,
        });
        let np = super::super::current_synced_remote_now_playing().expect("remote np");
        assert!(np.position >= 0.35, "frozen 0.0s heartbeat must advance monotonically, got {}", np.position);
        assert!((np.duration - 200.0).abs() < 0.01, "duration must be preserved");
        assert!(np.artwork.is_some(), "cover artwork must be preserved");
        let sinfo = super::super::current_synced_remote_song_info().expect("remote info");
        assert_eq!(sinfo.lyric_line, "第一句");
        assert_eq!(sinfo.cover_hash, "cov-freeze-1");

        // 模拟真实拖动进度条跳转到 50.0s
        super::super::update_synced_remote_media(super::super::SyncedSongInfo {
            source_device: "PKJ110".to_owned(),
            source_peer_id: "mob-1".to_owned(),
            title: "FrozenAnchor".to_owned(),
            artist: "TestArtist".to_owned(),
            album: "TestAlbum".to_owned(),
            playing: true,
            position_secs: 50.0,
            duration_secs: 0.0,
            position_ms: 50_000,
            duration_ms: 0,
            lyric_line: String::new(),
            lyric_sub: String::new(),
            lyric_hash: String::new(),
            cover_hash: String::new(),
            cover_url: String::new(),
            cover_b64: None,
            updated_unix_ms: 300,
        });
        let np2 = super::super::current_synced_remote_now_playing().expect("remote np after seek");
        assert!(np2.position >= 49.5 && np2.position <= 52.0, "seek must jump immediately, got {}", np2.position);
        super::super::clear_synced_remote_media();
        rt.audio_hub.stop_uplink();
    }

    #[test]
    fn remote_monitors_privacy_and_extended_input_routes_work() {
        let dir = std::env::temp_dir().join(format!("aura_rmon_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 未信任设备可以查 monitors，但不能开 privacy 遮罩
        let m_resp = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/monitors"))
            .set("X-Aura-Token", &tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(m_resp.contains("\"monitors\""));
        let p_deny = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/privacy"))
            .set("X-Aura-Token", &tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"enabled":true}"#);
        assert!(matches!(p_deny, Err(ureq::Error::Status(403, _))));

        // 设为信任设备后允许 privacy 与全部扩展输入事件
        let trusted_tok = "tok_trusted_m1";
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "mob-m1".to_owned(),
            name: "TestPhone".to_owned(),
            token: trusted_tok.to_owned(),
            added_at: "12-28 23:30".to_owned(),
        });
        let p_ok = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/privacy"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"enabled":true}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(p_ok.contains("\"enabled\":true"));
        let _ = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/privacy"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"enabled":false}"#)
            .unwrap();

        for payload in [
            r#"{"kind":"mouse_down","button":"left"}"#,
            r#"{"kind":"mouse_up","button":"left"}"#,
            r#"{"kind":"hscroll","dx":-120}"#,
            r#"{"kind":"combo","mods":["ctrl","shift"],"key":"t"}"#,
            r#"{"kind":"key","code":"f11"}"#,
            r#"{"kind":"abs_click","x":0.5,"y":0.5,"button":"right","monitor":1}"#,
        ] {
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/input"))
                .set("X-Aura-Token", trusted_tok)
                .set("Content-Type", "application/json")
                .send_string(payload)
                .unwrap();
            assert_eq!(r.status(), 200);
        }
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::MouseDown { button }) if button == "left")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::MouseUp { button }) if button == "left")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::HScroll { dx: -120 }))));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Combo { mods, key }) if mods.len() == 2 && key == "t")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::Key { code }) if code == "f11")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::AbsClick { monitor: 1, button, .. }) if button == "right")));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m2_mixer_pet_travel_and_bass_energy_routes_work() {
        let dir = std::env::temp_dir().join(format!("aura_m2_srv_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let trusted_tok = "tok_m2_trusted_123456";
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "mob_m2".to_owned(),
            name: "M2 Phone".to_owned(),
            token: trusted_tok.to_owned(),
            added_at: "12-28 23:45".to_owned(),
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        let mix_get = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/mixer"))
            .set("X-Aura-Token", trusted_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(mix_get.contains("\"apps\""));

        let mix_post = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/mixer"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"pid":0,"volume_pct":40,"muted":false}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(mix_post.contains("\"ok\":true"));

        for act in ["travel_to_phone", "return_from_phone"] {
            let r = agent
                .post(&format!("http://127.0.0.1:{port}/api/mobile/island/pet"))
                .set("X-Aura-Token", trusted_tok)
                .set("Content-Type", "application/json")
                .send_string(&format!(r#"{{"action":"{act}"}}"#))
                .unwrap();
            assert_eq!(r.status(), 200);
        }
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetInteract(a) if a == "travel_to_phone")));
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemotePetInteract(a) if a == "return_from_phone")));

        let aud_st = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/audio/status"))
            .set("X-Aura-Token", trusted_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(aud_st.contains("\"bass_energy\""));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m3_guest_dl_snippets_laser_watcher_and_proximity_routes_work() {
        let dir = std::env::temp_dir().join(format!("aura_m3_srv_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let sample = dir.join("hello.txt");
        fs::write(&sample, b"guest-payload-ok").unwrap();
        let (rt, stop, port) = make_isolated_runtime(&dir);
        rt.bound_port.store(port, Ordering::Release);
        let (_, guest_tok) = rt.insert_guest_share(&sample, 600).unwrap();
        let trusted_tok = "tok_m3_trusted_abcdef";
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "mob_m3".to_owned(),
            name: "M3 Phone".to_owned(),
            token: trusted_tok.to_owned(),
            added_at: "12-29 11:30".to_owned(),
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        // 零鉴权临时下载链：合法 token 成功，非法 token 404
        let dl = agent
            .get(&format!("http://127.0.0.1:{port}/api/guest/dl/{guest_tok}"))
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert_eq!(dl, "guest-payload-ok");
        let bad_dl = agent.get(&format!("http://127.0.0.1:{port}/api/guest/dl/deadbeef")).call();
        assert!(matches!(bad_dl, Err(ureq::Error::Status(404, _))));

        // 片段库 GET
        let sn = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/snippets"))
            .set("X-Aura-Token", trusted_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(sn.contains("\"snippets\""));

        // 激光笔 POST
        let lz = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/laser"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"x":0.4,"y":0.6,"visible":true}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(lz.contains("\"active\":true"));
        let _ = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/laser"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"x":0.4,"y":0.6,"visible":false}"#)
            .unwrap();

        // 屏幕哨兵 start / get / stop
        let w_on = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/watcher"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"start","mode":"still","still_secs":5}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(w_on.contains("\"active\":true"));
        let w_get = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/remote/watcher"))
            .set("X-Aura-Token", trusted_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(w_get.contains("\"still_secs\":5"));
        let _ = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/watcher"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"action":"stop"}"#)
            .unwrap();

        // 离席感应 POST
        let pr = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/proximity"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"present":false}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(pr.contains("\"present\":false"));
        assert!(rt.trusted_away_signal.load(Ordering::Acquire));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m4_ai_prompt_route_checks_trust_and_nonempty() {
        let dir = std::env::temp_dir().join(format!("aura_m4_srv_{}", random_hex(6)));
        let _ = fs::create_dir_all(&dir);
        let (rt, stop, port) = make_isolated_runtime(&dir);
        let guest_tok = rt.cfg.lock().unwrap().mobile_token.clone();
        let trusted_tok = "tok_m4_trusted_ai_001";
        rt.cfg.lock().unwrap().trusted_mobiles.push(super::super::TrustedMobile {
            id: "mob_m4".to_owned(),
            name: "M4 Phone".to_owned(),
            token: trusted_tok.to_owned(),
            added_at: "12-29 11:45".to_owned(),
        });
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();

        let deny = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/ai-prompt"))
            .set("X-Aura-Token", &guest_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"prompt":"hi"}"#);
        assert!(matches!(deny, Err(ureq::Error::Status(403, _))));

        let empty = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/ai-prompt"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"prompt":"   "}"#);
        assert!(matches!(empty, Err(ureq::Error::Status(400, _))));

        let ok = agent
            .post(&format!("http://127.0.0.1:{port}/api/mobile/remote/ai-prompt"))
            .set("X-Aura-Token", trusted_tok)
            .set("Content-Type", "application/json")
            .send_string(r#"{"tool":"Claude","project":"Dao","pid":123,"prompt":"continue tests","auto_enter":true}"#)
            .unwrap()
            .into_string()
            .unwrap();
        assert!(ok.contains("\"ok\":true"));
        let evs: Vec<_> = rt.events.lock().unwrap().drain(..).collect();
        assert!(evs.iter().any(|e| matches!(
            e,
            LanEvent::RemoteAiPrompt { tool, project, pid: Some(123), prompt, auto_enter: true }
            if tool == "Claude" && project == "Dao" && prompt == "continue tests"
        )));

        stop.store(true, Ordering::Release);
        std::thread::sleep(Duration::from_millis(60));
        let _ = fs::remove_dir_all(&dir);
    }
}
