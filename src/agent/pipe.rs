//! 当前用户专享 Windows 命名管道服务端与客户端（对标 `BrimDeck/Native/NoticePipeServer.cs`）。
//!
//! - 管道名称：`\\.\pipe\AuraIsle.Agent.<session_id>.<sha256_hex16(user_sid)>`
//! - 安全描述符：`D:(D;;GA;;;NU)(A;;GA;;;{USER_SID})`（拒绝网络访问，仅允许当前用户）
//! - 4 个并发监听线程 + 最多 16 个阻塞等待长连接；断开自动触发 `on_abandon`。

use crate::agent::protocol::{read_frame, write_frame, MAX_FRAME, NoticeMessage, MAX_TIMEOUT_MS, msg_result};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const PIPE_LISTENERS: usize = 4;
pub const MAX_WAITERS: usize = 16;
pub const MAX_WAIT_DURATION: Duration = Duration::from_millis((MAX_TIMEOUT_MS + 60_000) as u64);

pub struct WaitHandle {
    pub receiver: mpsc::Receiver<NoticeMessage>,
    pub abandon: Box<dyn FnOnce() + Send>,
    #[cfg(windows)]
    pub ready_event: usize,
}

pub struct PipeAnswer {
    pub reply: NoticeMessage,
    pub wait: Option<WaitHandle>,
}

impl PipeAnswer {
    pub fn immediate(reply: NoticeMessage) -> Self {
        Self { reply, wait: None }
    }
}

/// 通知等待者结果已就绪：若带 `ready_event`，一并置位以便 WaitForMultipleObjects 立即唤醒。
pub fn notify_wait_ready(event_raw: usize) {
    #[cfg(windows)]
    if event_raw != 0 {
        unsafe {
            let _ = windows::Win32::System::Threading::SetEvent(
                windows::Win32::Foundation::HANDLE(event_raw as *mut std::ffi::c_void),
            );
        }
    }
    #[cfg(not(windows))]
    let _ = event_raw;
}

pub fn create_signal_event() -> usize {
    #[cfg(windows)]
    {
        unsafe {
            windows::Win32::System::Threading::CreateEventW(None, true, false, None)
                .map(|h| h.0 as usize)
                .unwrap_or(0)
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn close_signal_event(event_raw: usize) {
    #[cfg(windows)]
    if event_raw != 0 {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(
                windows::Win32::Foundation::HANDLE(event_raw as *mut std::ffi::c_void),
            );
        }
    }
    #[cfg(not(windows))]
    let _ = event_raw;
}

pub fn pipe_name_for_current_user() -> String {
    let (session_id, sid_str) = current_session_and_sid();
    let digest = ring::digest::digest(&ring::digest::SHA256, sid_str.as_bytes());
    let mut hex = String::with_capacity(16);
    for b in digest.as_ref().iter().take(8) {
        hex.push_str(&format!("{b:02x}"));
    }
    format!(r"\\.\pipe\AuraIsle.Agent.{session_id}.{hex}")
}

#[cfg(windows)]
fn current_session_and_sid() -> (u32, String) {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, OpenProcessToken};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn ProcessIdToSessionId(dw_process_id: u32, p_session_id: *mut u32) -> i32;
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertSidToStringSidW(sid: *mut std::ffi::c_void, string_sid: *mut *mut u16) -> i32;
    }

    let mut session_id = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id);
    }
    let sid = (|| -> Option<String> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?; }
        let mut needed = 0u32;
        unsafe {
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        }
        if needed == 0 {
            unsafe { let _ = CloseHandle(token); }
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )
            .is_ok()
        };
        unsafe { let _ = CloseHandle(token); }
        if !ok {
            return None;
        }
        let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
        let mut ptr: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(tu.User.Sid.0, &mut ptr) } == 0 || ptr.is_null() {
            return None;
        }
        let s = unsafe {
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
        };
        unsafe {
            let _ = LocalFree(HLOCAL(ptr.cast()));
        }
        Some(s)
    })()
    .unwrap_or_else(|| "fallback-user".to_string());
    (session_id, sid)
}

#[cfg(not(windows))]
fn current_session_and_sid() -> (u32, String) {
    (0, "non-windows".to_string())
}

pub type PipeHandler = Arc<dyn Fn(&NoticeMessage) -> PipeAnswer + Send + Sync>;

pub struct NoticePipeServer {
    name: String,
    stop_flag: Arc<AtomicBool>,
    #[cfg(windows)]
    stop_event: usize,
    #[allow(dead_code)]
    waiters: Arc<AtomicUsize>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl NoticePipeServer {
    pub fn start(handler: PipeHandler, custom_name: Option<String>) -> io::Result<Self> {
        let name = custom_name.unwrap_or_else(pipe_name_for_current_user);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let waiters = Arc::new(AtomicUsize::new(0));
        #[cfg(windows)]
        let stop_event = create_signal_event();
        #[cfg(not(windows))]
        let stop_event = 0usize;

        let mut threads = Vec::new();
        #[cfg(windows)]
        {
            for idx in 0..PIPE_LISTENERS {
                let n = name.clone();
                let sf = Arc::clone(&stop_flag);
                let wt = Arc::clone(&waiters);
                let hd = Arc::clone(&handler);
                let h = std::thread::Builder::new()
                    .name(format!("aura-pipe-{idx}"))
                    .spawn(move || listener_loop(&n, idx, sf, stop_event, wt, hd))?;
                threads.push(h);
            }
        }
        #[cfg(not(windows))]
        let _ = (&handler, &waiters, stop_event);

        Ok(Self {
            name,
            stop_flag,
            #[cfg(windows)]
            stop_event,
            waiters,
            threads,
        })
    }

    pub fn pipe_name(&self) -> &str {
        &self.name
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            notify_wait_ready(self.stop_event);
            for th in self.threads.drain(..) {
                let _ = th.join();
            }
            close_signal_event(self.stop_event);
            self.stop_event = 0;
        }
        #[cfg(not(windows))]
        for th in self.threads.drain(..) {
            let _ = th.join();
        }
    }
}

impl Drop for NoticePipeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 客户端连接命名管道并交换单帧或等待结果的 `File` 流。
#[cfg(windows)]
pub fn connect_client(pipe_name: Option<&str>, timeout_ms: u32) -> io::Result<std::fs::File> {
    use std::os::windows::io::FromRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_PIPE_BUSY, GetLastError, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING,
    };
    use windows::Win32::System::Pipes::WaitNamedPipeW;

    let name = pipe_name
        .map(str::to_string)
        .unwrap_or_else(pipe_name_for_current_user);
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms.max(50) as u64);

    loop {
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0xC000_0000, // GENERIC_READ | GENERIC_WRITE
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0x0010_0000 | 0x0002_0000), // SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION
                None,
            )
        };
        match handle {
            Ok(h) if h != INVALID_HANDLE_VALUE => {
                return Ok(unsafe { std::fs::File::from_raw_handle(h.0) });
            }
            Ok(_) | Err(_) => {
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_BUSY && std::time::Instant::now() < deadline {
                    let rem = deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .as_millis()
                        .clamp(20, 500) as u32;
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), rem) };
                    continue;
                }
                return Err(io::Error::from_raw_os_error(err.0 as i32));
            }
        }
    }
}

#[cfg(not(windows))]
pub fn connect_client(_pipe_name: Option<&str>, _timeout_ms: u32) -> io::Result<std::fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "named pipes are only supported on windows",
    ))
}

#[cfg(windows)]
fn build_pipe_security() -> Option<(windows::Win32::Security::SECURITY_ATTRIBUTES, usize)> {
    use windows::core::PCWSTR;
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

    let (_, sid) = current_session_and_sid();
    let sddl = if sid == "fallback-user" {
        "D:(D;;GA;;;NU)(A;;GA;;;OW)".to_string()
    } else {
        format!("D:(D;;GA;;;NU)(A;;GA;;;{sid})")
    };
    let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide.as_ptr()),
            1, // SDDL_REVISION_1
            &mut sd,
            std::ptr::null_mut(),
        )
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

#[cfg(windows)]
fn free_sd(sd_raw: usize) {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    if sd_raw != 0 {
        unsafe {
            let _ = LocalFree(HLOCAL(sd_raw as *mut std::ffi::c_void));
        }
    }
}

#[cfg(windows)]
fn listener_loop(
    pipe_name: &str,
    idx: usize,
    stop_flag: Arc<AtomicBool>,
    stop_event_raw: usize,
    #[allow(dead_code)]
    waiters: Arc<AtomicUsize>,
    handler: PipeHandler,
) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError,
        HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForMultipleObjects, INFINITE,
    };

    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let sec = build_pipe_security();
    let sa_ptr = sec.as_ref().map(|(sa, _)| sa as *const _);
    let stop_event = HANDLE(stop_event_raw as *mut std::ffi::c_void);
    let mut backoff_ms = 200u64;

    while !stop_flag.load(Ordering::Relaxed) {
        let mut first_attempt = idx == 0;
        let pipe = loop {
            if stop_flag.load(Ordering::Relaxed) {
                break INVALID_HANDLE_VALUE;
            }
            let access = if first_attempt {
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED
            };
            let handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    access,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    (PIPE_LISTENERS + MAX_WAITERS) as u32,
                    MAX_FRAME as u32,
                    MAX_FRAME as u32,
                    0,
                    sa_ptr,
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                backoff_ms = 200;
                break handle;
            }
            first_attempt = false;
            std::thread::sleep(Duration::from_millis(backoff_ms.min(2000)));
            backoff_ms = (backoff_ms * 2).min(2000);
        };
        if pipe == INVALID_HANDLE_VALUE {
            continue;
        }

        let Ok(conn_ev) = (unsafe { CreateEventW(None, true, false, None) }) else {
            unsafe { let _ = CloseHandle(pipe); }
            continue;
        };
        let mut ov = OVERLAPPED {
            hEvent: conn_ev,
            ..Default::default()
        };
        let connected = unsafe { ConnectNamedPipe(pipe, Some(&mut ov)) };
        let is_conn = if connected.is_ok() {
            true
        } else {
            let err = unsafe { GetLastError() };
            if err == ERROR_PIPE_CONNECTED {
                true
            } else if err == ERROR_IO_PENDING {
                let waits = [conn_ev, stop_event];
                let w = unsafe { WaitForMultipleObjects(&waits, false, INFINITE) };
                if w == WAIT_OBJECT_0 {
                    let mut transferred = 0u32;
                    unsafe { GetOverlappedResult(pipe, &ov, &mut transferred, false).is_ok() }
                } else {
                    unsafe {
                        let _ = CancelIoEx(pipe, Some(&ov));
                    }
                    false
                }
            } else if err == ERROR_BROKEN_PIPE {
                false
            } else {
                false
            }
        };
        let _ = unsafe { ResetEvent(conn_ev) };
        let _ = unsafe { CloseHandle(conn_ev) };

        if !is_conn || stop_flag.load(Ordering::Relaxed) {
            unsafe { let _ = CloseHandle(pipe); }
            continue;
        }

        let _ = handle_connected_instance(
            pipe,
            stop_flag.clone(),
            stop_event_raw,
            waiters.clone(),
            handler.clone(),
        );
    }

    if let Some((_, sd_raw)) = sec {
        free_sd(sd_raw);
    }
}

#[cfg(windows)]
fn handle_connected_instance(
    pipe: windows::Win32::Foundation::HANDLE,
    stop_flag: Arc<AtomicBool>,
    stop_event_raw: usize,
    #[allow(dead_code)]
    waiters: Arc<AtomicUsize>,
    handler: PipeHandler,
) -> bool {
    use windows::Win32::Foundation::CloseHandle;

    let pipe_raw = pipe.0 as usize;
    let mut stream = OverlappedPipe::new(pipe, stop_event_raw);

    loop {
        if stop_flag.load(Ordering::Relaxed) {
            unsafe { let _ = CloseHandle(pipe); }
            return false;
        }
        let msg = match read_frame(&mut stream) {
            Ok(Some(m)) => m,
            Ok(None) => {
                unsafe { let _ = CloseHandle(pipe); }
                return false;
            }
            Err(_) => {
                let _ = write_frame(&mut stream, &NoticeMessage::reply(msg_result::REJECTED, Some("bad-frame"), None));
                unsafe { let _ = CloseHandle(pipe); }
                return false;
            }
        };

        let mut answer = (handler)(&msg);
        if answer.wait.is_some() {
            let cur = waiters.fetch_add(1, Ordering::AcqRel);
            if cur >= MAX_WAITERS {
                waiters.fetch_sub(1, Ordering::AcqRel);
                if let Some(w) = answer.wait.take() {
                    if w.ready_event != 0 {
                        close_signal_event(w.ready_event);
                    }
                    (w.abandon)();
                }
                answer = PipeAnswer::immediate(NoticeMessage::reply(
                    msg_result::REJECTED,
                    Some("too-many-waiting"),
                    msg.event_id.as_deref(),
                ));
            }
        }

        let has_wait = answer.wait.is_some();
        if write_frame(&mut stream, &answer.reply).is_err() {
            if let Some(w) = answer.wait {
                waiters.fetch_sub(1, Ordering::AcqRel);
                if w.ready_event != 0 {
                    close_signal_event(w.ready_event);
                }
                (w.abandon)();
            }
            unsafe { let _ = CloseHandle(pipe); }
            return false;
        }

        if let Some(wait) = answer.wait {
            let _ = std::thread::Builder::new()
                .name("aura-pipe-wait".to_string())
                .spawn(move || {
                    serve_waiter(pipe_raw, stop_flag, stop_event_raw, waiters, wait);
                });
            return has_wait;
        }
    }
}

#[cfg(windows)]
fn serve_waiter(
    pipe_raw: usize,
    stop_flag: Arc<AtomicBool>,
    stop_event_raw: usize,
    #[allow(dead_code)]
    waiters: Arc<AtomicUsize>,
    wait: WaitHandle,
) {
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GetLastError, HANDLE, WAIT_OBJECT_0,
    };
    use windows::Win32::Storage::FileSystem::ReadFile;
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};

    let pipe = HANDLE(pipe_raw as *mut std::ffi::c_void);
    let stop_event = HANDLE(stop_event_raw as *mut std::ffi::c_void);
    let ready_event = if wait.ready_event != 0 {
        HANDLE(wait.ready_event as *mut std::ffi::c_void)
    } else {
        HANDLE::default()
    };

    let mut drop_buf = [0u8; 1];
    let disc_ev = unsafe { CreateEventW(None, true, false, None) }.unwrap_or_default();
    let mut ov = OVERLAPPED {
        hEvent: disc_ev,
        ..Default::default()
    };
    let immediate_disc = if !disc_ev.is_invalid() {
        let r = unsafe { ReadFile(pipe, Some(&mut drop_buf), None, Some(&mut ov)) };
        if r.is_ok() {
            true
        } else {
            unsafe { GetLastError() != ERROR_IO_PENDING }
        }
    } else {
        false
    };

    if immediate_disc {
        (wait.abandon)();
    } else {
        let mut handles = Vec::with_capacity(3);
        let ready_idx = if !ready_event.is_invalid() && wait.ready_event != 0 {
            handles.push(ready_event);
            Some(0usize)
        } else {
            None
        };
        let disc_idx = if !disc_ev.is_invalid() {
            let idx = handles.len();
            handles.push(disc_ev);
            Some(idx)
        } else {
            None
        };
        let stop_idx = handles.len();
        handles.push(stop_event);

        let mut abandon = Some(wait.abandon);
        let timeout_ms = MAX_WAIT_DURATION.as_millis().min(u32::MAX as u128) as u32;
        let signaled = if ready_idx.is_some() {
            let w = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
            let idx = (w.0.wrapping_sub(WAIT_OBJECT_0.0)) as usize;
            if Some(idx) == ready_idx {
                if let Ok(reply) = wait.receiver.try_recv() {
                    let mut stream = OverlappedPipe::new(pipe, stop_event_raw);
                    let _ = write_frame(&mut stream, &reply);
                }
            } else if Some(idx) == disc_idx || idx == stop_idx {
                if let Some(f) = abandon.take() {
                    f();
                }
            } else if let Some(f) = abandon.take() {
                f();
            }
            true
        } else {
            false
        };

        if !signaled {
            // 降级轮询
            let deadline = std::time::Instant::now() + MAX_WAIT_DURATION;
            loop {
                if stop_flag.load(Ordering::Relaxed) || std::time::Instant::now() >= deadline {
                    if let Some(f) = abandon.take() {
                        f();
                    }
                    break;
                }
                if let Ok(reply) = wait.receiver.recv_timeout(Duration::from_millis(50)) {
                    let mut stream = OverlappedPipe::new(pipe, stop_event_raw);
                    let _ = write_frame(&mut stream, &reply);
                    break;
                }
                if let Some(d) = disc_idx {
                    let _ = d;
                    let mut n = 0u32;
                    if unsafe { GetOverlappedResult(pipe, &ov, &mut n, false).is_ok() } {
                        if let Some(f) = abandon.take() {
                            f();
                        }
                        break;
                    }
                }
            }
        }
    }

    if !disc_ev.is_invalid() {
        unsafe {
            let _ = CancelIoEx(pipe, Some(&ov));
            let _ = CloseHandle(disc_ev);
        }
    }
    if wait.ready_event != 0 {
        close_signal_event(wait.ready_event);
    }
    unsafe { let _ = CloseHandle(pipe); }
    waiters.fetch_sub(1, Ordering::AcqRel);
}

#[cfg(windows)]
struct OverlappedPipe {
    handle: windows::Win32::Foundation::HANDLE,
    stop_event: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl OverlappedPipe {
    fn new(handle: windows::Win32::Foundation::HANDLE, stop_event_raw: usize) -> Self {
        Self {
            handle,
            stop_event: windows::Win32::Foundation::HANDLE(stop_event_raw as *mut std::ffi::c_void),
        }
    }
}

#[cfg(windows)]
impl io::Read for OverlappedPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use windows::Win32::Foundation::{
            CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, GetLastError, WAIT_OBJECT_0,
        };
        use windows::Win32::Storage::FileSystem::ReadFile;
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};

        if buf.is_empty() {
            return Ok(0);
        }
        let ev = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| io::Error::other(e.to_string()))?;
        let mut ov = OVERLAPPED {
            hEvent: ev,
            ..Default::default()
        };
        let r = unsafe { ReadFile(self.handle, Some(buf), None, Some(&mut ov)) };
        let res = if r.is_ok() {
            let mut n = 0u32;
            unsafe { GetOverlappedResult(self.handle, &ov, &mut n, false) }
                .map(|_| n as usize)
                .map_err(|e| io::Error::other(e.to_string()))
        } else {
            let err = unsafe { GetLastError() };
            if err == ERROR_BROKEN_PIPE {
                Ok(0)
            } else if err == ERROR_IO_PENDING {
                let waits = [ev, self.stop_event];
                let w = unsafe { WaitForMultipleObjects(&waits, false, 60_000) };
                if w == WAIT_OBJECT_0 {
                    let mut n = 0u32;
                    match unsafe { GetOverlappedResult(self.handle, &ov, &mut n, false) } {
                        Ok(()) => Ok(n as usize),
                        Err(e) if e.code() == ERROR_BROKEN_PIPE.to_hresult() => Ok(0),
                        Err(e) => Err(io::Error::other(e.to_string())),
                    }
                } else {
                    unsafe { let _ = CancelIoEx(self.handle, Some(&ov)); }
                    Err(io::Error::new(io::ErrorKind::TimedOut, "pipe read timeout/stopped"))
                }
            } else {
                Err(io::Error::from_raw_os_error(err.0 as i32))
            }
        };
        unsafe { let _ = CloseHandle(ev); }
        res
    }
}

#[cfg(windows)]
impl io::Write for OverlappedPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, GetLastError, WAIT_OBJECT_0};
        use windows::Win32::Storage::FileSystem::WriteFile;
        use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
        use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};

        if buf.is_empty() {
            return Ok(0);
        }
        let ev = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| io::Error::other(e.to_string()))?;
        let mut ov = OVERLAPPED {
            hEvent: ev,
            ..Default::default()
        };
        let r = unsafe { WriteFile(self.handle, Some(buf), None, Some(&mut ov)) };
        let res = if r.is_ok() {
            let mut n = 0u32;
            unsafe { GetOverlappedResult(self.handle, &ov, &mut n, false) }
                .map(|_| n as usize)
                .map_err(|e| io::Error::other(e.to_string()))
        } else {
            let err = unsafe { GetLastError() };
            if err == ERROR_IO_PENDING {
                let waits = [ev, self.stop_event];
                let w = unsafe { WaitForMultipleObjects(&waits, false, 10_000) };
                if w == WAIT_OBJECT_0 {
                    let mut n = 0u32;
                    unsafe { GetOverlappedResult(self.handle, &ov, &mut n, false) }
                        .map(|_| n as usize)
                        .map_err(|e| io::Error::other(e.to_string()))
                } else {
                    unsafe { let _ = CancelIoEx(self.handle, Some(&ov)); }
                    Err(io::Error::new(io::ErrorKind::TimedOut, "pipe write timeout/stopped"))
                }
            } else {
                Err(io::Error::from_raw_os_error(err.0 as i32))
            }
        };
        unsafe { let _ = CloseHandle(ev); }
        res
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::protocol::{exchange_frame, wait_result, msg_type};

    #[cfg(windows)]
    #[test]
    fn pipe_server_handles_immediate_and_waiting_roundtrip() {
        let pipe_name = format!(
            r"\\.\pipe\AuraIsle.Agent.Test.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let ready_ev = create_signal_event();
        let (tx, rx) = mpsc::channel();
        let ev_copy = ready_ev;
        let rx_holder = std::sync::Mutex::new(Some(rx));

        let handler: PipeHandler = Arc::new(move |msg| {
            if msg.wait == Some(true) {
                if let Some(r) = rx_holder.lock().unwrap().take() {
                    return PipeAnswer {
                        reply: NoticeMessage {
                            msg_type: msg_type::REPLY.into(),
                            result: Some(msg_result::ACCEPTED.into()),
                            waiting: Some(true),
                            ..Default::default()
                        },
                        wait: Some(WaitHandle {
                            receiver: r,
                            abandon: Box::new(|| {}),
                            ready_event: ev_copy,
                        }),
                    };
                }
            }
            PipeAnswer::immediate(NoticeMessage::reply(msg_result::ACCEPTED, None, msg.event_id.as_deref()))
        });

        let mut server = NoticePipeServer::start(handler, Some(pipe_name.clone())).unwrap();
        std::thread::sleep(Duration::from_millis(80));

        // 1. 立即回复请求
        let mut client1 = connect_client(Some(&pipe_name), 1000).unwrap();
        let r1 = exchange_frame(
            &mut client1,
            &NoticeMessage {
                msg_type: msg_type::NOTIFY.into(),
                title: Some("hello".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r1.result.as_deref(), Some(msg_result::ACCEPTED));
        drop(client1);

        // 2. 等待响应（Wait=true）
        let mut client2 = connect_client(Some(&pipe_name), 1000).unwrap();
        let r2 = exchange_frame(
            &mut client2,
            &NoticeMessage {
                msg_type: msg_type::NOTIFY.into(),
                title: Some("approve".into()),
                wait: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r2.waiting, Some(true));
        tx.send(NoticeMessage {
            msg_type: msg_type::RESULT.into(),
            result: Some(wait_result::ACTION.into()),
            action_key: Some("allow".into()),
            ..Default::default()
        })
        .unwrap();
        notify_wait_ready(ready_ev);
        let final_msg = read_frame(&mut client2).unwrap().unwrap();
        assert_eq!(final_msg.action_key.as_deref(), Some("allow"));

        server.stop();
    }
}
