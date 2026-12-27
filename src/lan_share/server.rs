//! 纯 Rust 多线程 HTTP/1.1 + SSE 局域网服务端（支持手机 PWA、快捷指令 API、PC↔PC 加密互传）。

use super::protocol::{
    build_localsend_announcement, compute_pair_verify, compute_pin_proof, constant_time_eq,
    decrypt_aes_gcm, decrypt_chunk_stream, decrypt_mobile_payload, derive_mobile_e2ee_key,
    derive_pair_key, encrypt_mobile_payload, parse_localsend_peer, random_bytes, random_hex,
    sanitize_filename, unique_dest_path, write_encrypted_chunk, EncryptedClipMeta,
    EncryptedFileMeta, PairRequestBody, PairResponseBody, TrustedPeer, FILE_CHUNK_SIZE,
    MAX_CLIP_IMAGE_BYTES, MAX_CLIP_TEXT_BYTES, PROTO_VERSION,
};
use super::{LanEvent, LanRuntime};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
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
    content_length: usize,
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
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);

    Ok(Some(ParsedRequest {
        method,
        path: path.to_owned(),
        query,
        headers,
        content_length,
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

#[cfg(windows)]
fn capture_primary_screen_jpeg(max_w: u32) -> Result<Vec<u8>, String> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    let (w, h, bgra) = unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        if w <= 0 || h <= 0 || w > 8192 || h > 8192 {
            return Err("无法读取屏幕尺寸".to_owned());
        }
        let hdc_screen = GetDC(None);
        if hdc_screen.0.is_null() {
            return Err("无法获取屏幕 DC（可能处于锁屏或无桌面会话）".to_owned());
        }
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.0.is_null() {
            let _ = ReleaseDC(None, hdc_screen);
            return Err("无法创建内存 DC".to_owned());
        }
        let hbmp = CreateCompatibleBitmap(hdc_screen, w, h);
        if hbmp.0.is_null() {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            return Err("无法创建位图".to_owned());
        }
        let old = SelectObject(hdc_mem, hbmp);
        let blt_ok = BitBlt(hdc_mem, 0, 0, w, h, hdc_screen, 0, 0, SRCCOPY).is_ok();
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = if blt_ok {
            GetDIBits(
                hdc_mem,
                hbmp,
                0,
                h as u32,
                Some(buf.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        let _ = SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);
        if !blt_ok || lines == 0 {
            return Err("截屏失败（可能处于锁屏或 UAC 安全桌面）".to_owned());
        }
        (w as u32, h as u32, buf)
    };

    let mut rgb = image::RgbImage::new(w, h);
    for (dst, src) in rgb.as_mut().chunks_exact_mut(3).zip(bgra.chunks_exact(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    let out_img = if w > max_w {
        let new_h = ((u64::from(h) * u64::from(max_w)) / u64::from(w)).max(1) as u32;
        image::imageops::resize(&rgb, max_w, new_h, image::imageops::FilterType::Triangle)
    } else {
        rgb
    };
    let mut jpeg = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 76);
    out_img
        .write_with_encoder(enc)
        .map_err(|e| format!("JPEG 编码失败：{e}"))?;
    Ok(jpeg)
}

#[cfg(not(windows))]
fn capture_primary_screen_jpeg(_max_w: u32) -> Result<Vec<u8>, String> {
    Err("仅 Windows 支持远程截屏".to_owned())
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

fn mobile_auth_level(req: &ParsedRequest, rt: &LanRuntime) -> MobileAuth {
    let Some(provided) = extract_token(req) else {
        return MobileAuth::None;
    };
    if let Ok(sess) = rt.mobile_sessions.lock() {
        if let Some((dev_name, created)) = sess.get(provided) {
            if created.elapsed() < Duration::from_secs(60 * 60 * 24 * 7) {
                return if dev_name.starts_with("trusted:") {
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

fn read_bounded_body(reader: &mut BufReader<TcpStream>, len: usize, max: usize) -> Result<Vec<u8>, String> {
    if len > max {
        return Err("请求体超过限制".to_owned());
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("读取请求体失败：{e}"))?;
    Ok(buf)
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

    match (req.method.as_str(), req.path.as_str()) {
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
        ("GET", "/api/localsend/v2/info") => {
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut val = build_localsend_announcement(&id, false);
            if let Some(o) = val.as_object_mut() {
                o.insert("aura_fingerprint".to_owned(), serde_json::Value::String(device_fp(&rt)));
            }
            write_json(&mut writer, "200 OK", val);
        }
        ("POST", "/api/localsend/v2/register") => {
            let body = read_bounded_body(&mut reader, req.content_length.min(8192), 8192).unwrap_or_default();
            let id = rt.identity.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !body.is_empty() {
                if let Some(peer) = parse_localsend_peer(&body, remote_ip, &id.id) {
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
            let mut val = build_localsend_announcement(&id, false);
            if let Some(o) = val.as_object_mut() {
                o.insert("aura_fingerprint".to_owned(), serde_json::Value::String(device_fp(&rt)));
            }
            write_json(&mut writer, "200 OK", val);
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
            let device_name = v.get("device_name").and_then(|s| s.as_str()).unwrap_or("手机").chars().take(48).collect();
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
            let cmds: Vec<super::PhoneCommand> = rt
                .phone_commands
                .lock()
                .map(|mut q| q.drain(..).collect())
                .unwrap_or_default();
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
            rt.note_diag(|d| d.last_heartbeat_unix = now_ts);
            let guest_power = rt.cfg.lock().map(|c| c.mobile_power_control_for_guests).unwrap_or(false);
            let snap = rt.remote_snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let mut status_val = serde_json::to_value(&snap).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(map) = status_val.as_object_mut() {
                map.insert("is_trusted".to_owned(), serde_json::json!(is_trusted));
                map.insert("trusted_name".to_owned(), serde_json::json!(trusted_name));
                map.insert("can_power_control".to_owned(), serde_json::json!(is_trusted || guest_power));
                map.insert("mac".to_owned(), serde_json::json!(snap.mac_addr.as_deref().or(rt.primary_mac.as_deref())));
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
                .and_then(|g| g.as_ref().map(|(_, b)| b.clone()));
            match bytes {
                Some(jpeg) if !jpeg.is_empty() => {
                    write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/jpeg", &jpeg);
                }
                _ => {
                    write_mobile_json(&mut writer, &req, tok, &fp, "404 Not Found", serde_json::json!({ "error": "no_cover" }));
                }
            }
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
            if !matches!(action, "pat" | "heart" | "highfive" | "poke" | "cheer" | "feed" | "sleep") {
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
            if !matches!(action.as_str(), "toggle" | "reset" | "switch_phase") {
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
            let url = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("url").and_then(|s| s.as_str()).map(|s| s.trim().to_owned()))
                .unwrap_or_default();
            let valid_scheme = url.starts_with("http://") || url.starts_with("https://");
            let has_ctrl = url.bytes().any(|b| b < 0x20 || b == 0x7F);
            if !valid_scheme || url.len() > 2048 || has_ctrl {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "invalid_url" }));
                return;
            }
            rt.push_event(LanEvent::RemoteOpenUrl(url));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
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
            match capture_primary_screen_jpeg(max_w) {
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
            if !matches!(action.as_str(), "screen_off" | "lock" | "sleep" | "mute_and_lock" | "shutdown") {
                write_mobile_json(&mut writer, &req, tok, &fp, "400 Bad Request", serde_json::json!({ "error": "bad_action" }));
                return;
            }
            rt.push_event(LanEvent::RemotePower(action));
            write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true }));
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
            if kind == "abs_click" && !matches!(auth, MobileAuth::Trusted(_)) {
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
                "abs_click" => {
                    let x = v.get("x").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let y = v.get("y").and_then(|n| n.as_f64()).filter(|n| n.is_finite());
                    let btn = v.get("button").and_then(|s| s.as_str()).unwrap_or("left");
                    match (x, y) {
                        (Some(xv), Some(yv)) if (0.0..=1.0).contains(&xv) && (0.0..=1.0).contains(&yv) && matches!(btn, "left" | "right" | "double") => {
                            Some(super::RemoteInputEvent::AbsClick {
                                x_bp: (xv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                y_bp: (yv.clamp(0.0, 1.0) * 10000.0).round() as u16,
                                button: btn.to_owned(),
                            })
                        }
                        _ => None,
                    }
                }
                "scroll" => {
                    let dy = v.get("dy").and_then(|n| n.as_i64()).unwrap_or(0).clamp(-1200, 1200) as i32;
                    if dy == 0 { None } else { Some(super::RemoteInputEvent::Scroll { dy }) }
                }
                "key" => {
                    let code = v.get("code").and_then(|s| s.as_str()).unwrap_or("");
                    if matches!(
                        code,
                        "page_up"
                            | "page_down"
                            | "f5"
                            | "esc"
                            | "space"
                            | "enter"
                            | "backspace"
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
                            | "tab"
                            | "win"
                            | "task_mgr"
                            | "show_desktop"
                            | "emoji"
                            | "explorer"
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
            if !mobile_authorized(&req, &rt) {
                write_json(&mut writer, "401 Unauthorized", serde_json::json!({ "error": "unauthorized" }));
                return;
            }
            serve_sse(writer, rt, stop);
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
                let already_written = if cfg!(test) {
                    false
                } else {
                    crate::clipboard::write_image_bytes_to_clipboard(&bytes)
                };
                let now_ts = chrono::Utc::now().timestamp();
                rt.note_diag(|d| d.last_clip_img_unix = now_ts);
                rt.record_clip_entry("image", "手机图片剪贴板".to_owned(), "手机".to_owned(), Some(bytes.clone()));
                rt.push_event(LanEvent::ClipboardImage {
                    png_bytes: bytes,
                    from_name: "手机".to_owned(),
                    already_written,
                });
                write_mobile_json(&mut writer, &req, tok, &fp, "200 OK", serde_json::json!({ "ok": true, "kind": "image" }));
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
                let now_ts = chrono::Utc::now().timestamp();
                rt.note_diag(|d| d.last_clip_text_unix = now_ts);
                rt.mark_remote_echo(&text);
                rt.record_clip_entry("text", text.clone(), "手机".to_owned(), None);
                rt.push_event(LanEvent::ClipboardText {
                    text,
                    from_name: "手机".to_owned(),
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
                write_mobile_response(&mut writer, &req, tok, &fp, "200 OK", "image/png", &bytes);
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
                    let want = remaining.min(buf.len());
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
                            remaining -= n;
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

fn serve_sse(mut writer: TcpStream, rt: Arc<LanRuntime>, stop: Arc<AtomicBool>) {
    let head = "HTTP/1.1 200 OK\r\n\
                Content-Type: text/event-stream; charset=utf-8\r\n\
                Cache-Control: no-cache\r\n\
                Connection: keep-alive\r\n\
                X-Accel-Buffering: no\r\n\r\n";
    if writer.write_all(head.as_bytes()).is_err() {
        return;
    }
    rt.mobile_clients.fetch_add(1, Ordering::AcqRel);
    rt.notify_repaint();

    let mut last_rev = 0u64;
    let mut last_ping = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let cur_rev = rt.sse_rev.load(Ordering::Acquire);
        if cur_rev != last_rev {
            last_rev = cur_rev;
            let payload = serde_json::to_string(&rt.state_snapshot_json()).unwrap_or_else(|_| "{}".to_owned());
            let mut frame = format!("event: state\ndata: {payload}\n\n");
            let has_cmds = rt.phone_commands.lock().is_ok_and(|q| !q.is_empty());
            if has_cmds {
                frame.push_str("event: command\ndata: {\"pending\":true}\n\n");
            }
            if writer.write_all(frame.as_bytes()).is_err() || writer.flush().is_err() {
                break;
            }
            last_ping = Instant::now();
        } else if last_ping.elapsed() >= Duration::from_secs(15) {
            last_ping = Instant::now();
            if writer.write_all(b": ping\n\n").is_err() || writer.flush().is_err() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(120));
    }

    rt.mobile_clients.fetch_sub(1, Ordering::AcqRel);
    rt.notify_repaint();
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

        rt.phone_commands.lock().unwrap().push_back(super::super::PhoneCommand {
            id: "c1".to_owned(),
            kind: "open_url".to_owned(),
            payload: "https://example.com".to_owned(),
        });
        let cmds_raw = agent
            .get(&format!("http://127.0.0.1:{port}/api/mobile/commands"))
            .set("X-Aura-Token", &sess_tok)
            .call()
            .unwrap()
            .into_string()
            .unwrap();
        assert!(cmds_raw.contains("open_url"));
        assert!(rt.phone_commands.lock().unwrap().is_empty());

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
        assert_eq!(info["version"], "2.0");
        assert_eq!(info["deviceModel"], "AuraIsle");
        assert_eq!(info["deviceType"], "desktop");
        assert_eq!(info["protocol"], "http");
        assert_eq!(info["port"].as_u64(), Some(port as u64));
        assert_eq!(info["http_port"].as_u64(), Some(port as u64));

        let reg_raw = agent
            .post(&format!("http://127.0.0.1:{port}/api/localsend/v2/register"))
            .set("Content-Type", "application/json")
            .send_string(r#"{"alias":"FindX8","version":"2.0","deviceModel":"FindX8","deviceType":"mobile","fingerprint":"mob-1","port":53317,"protocol":"http","announce":true}"#)
            .unwrap()
            .into_string()
            .unwrap();
        let reg: serde_json::Value = serde_json::from_str(&reg_raw).unwrap();
        assert_eq!(reg["version"], "2.0");
        assert_eq!(reg["deviceModel"], "AuraIsle");
        assert!(reg["id"].as_str().is_some_and(|s| !s.is_empty()));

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
        assert!(evs.iter().any(|e| matches!(e, LanEvent::RemoteInput(super::super::RemoteInputEvent::AbsClick { x_bp: 5000, y_bp: 2500, button }) if button == "left")));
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
}
