//! UIPI 跨权限拖放中继：当灵屿以高权限（管理员）运行而资源管理器以普通权限运行时，
//! Windows 会拦截低权限窗口向高权限窗口发起的 OLE `DoDragDrop`，导致鼠标显示拒绝图标（🚫）。
//! 本模块对齐 BrimDeck `DropHelper`：通过桌面 Shell 的普通权限令牌拉起同程序 `--drop-helper`，
//! 由其维护一枚 `1/255` 透明度的顶层受托窗口，仅在外部拖动经过感应区时短暂覆盖感应区并将文件转交主进程。

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const SWITCH: &str = "--drop-helper";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum HelperEvent {
    Window { hwnd: isize },
    Enter { x: i32, y: i32, paths: Vec<String> },
    Over { x: i32, y: i32 },
    Leave,
    Drop { x: i32, y: i32, paths: Vec<String> },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum HelperCmd {
    Show { x: i32, y: i32, w: i32, h: i32 },
    Hide,
}

#[derive(Default)]
struct RelayInbox {
    hwnd: isize,
    dragging: bool,
    cursor: Option<(i32, i32)>,
    hovered_paths: Vec<PathBuf>,
    dropped_batches: Vec<(Option<(i32, i32)>, Vec<PathBuf>)>,
}

pub struct DropHelperClient {
    inbox: Arc<Mutex<RelayInbox>>,
    ready: Arc<AtomicBool>,
    cmd_tx: Option<std::sync::mpsc::Sender<HelperCmd>>,
    last_shown: Option<(i32, i32, i32, i32)>,
}

impl DropHelperClient {
    pub fn start_if_needed(ctx: egui::Context) -> Option<Self> {
        if !above_shell() {
            return None;
        }
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pipe_base = format!("auralsle-drop-{pid}-{nanos}");
        if !launch_unelevated_helper(&pipe_base, pid) {
            return None;
        }
        let inbox = Arc::new(Mutex::new(RelayInbox::default()));
        let ready = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<HelperCmd>();

        let inbox_c = Arc::clone(&inbox);
        let ready_c = Arc::clone(&ready);
        let base_c = pipe_base.clone();
        let _ = std::thread::Builder::new()
            .name("auralsle-drop-client".into())
            .spawn(move || run_client_io(&base_c, inbox_c, ready_c, cmd_rx, ctx));

        Some(Self {
            inbox,
            ready,
            cmd_tx: Some(cmd_tx),
            last_shown: None,
        })
    }

    pub fn is_dragging(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
            && self
                .inbox
                .lock()
                .map(|b| b.dragging)
                .unwrap_or(false)
    }

    pub fn sync_overlay(&mut self, zone_screen_px: Option<(i32, i32, i32, i32)>, wants: bool) {
        if !self.ready.load(Ordering::Relaxed) {
            return;
        }
        let target = if wants {
            zone_screen_px.filter(|&(_, _, w, h)| w > 0 && h > 0)
        } else {
            None
        };
        if target == self.last_shown {
            return;
        }
        if let Some(tx) = &self.cmd_tx {
            let cmd = match target {
                Some((x, y, w, h)) => HelperCmd::Show { x, y, w, h },
                None => HelperCmd::Hide,
            };
            if tx.send(cmd).is_ok() {
                self.last_shown = target;
            }
        }
    }

    pub fn inject_raw_input(&self, input: &mut egui::RawInput, ppp: f32, win_origin: (f32, f32)) {
        if !self.ready.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut box_guard) = self.inbox.lock() else {
            return;
        };
        let to_local = |pt: (i32, i32)| {
            egui::pos2(pt.0 as f32 / ppp - win_origin.0, pt.1 as f32 / ppp - win_origin.1)
        };
        if !box_guard.dropped_batches.is_empty() {
            for (pt, paths) in box_guard.dropped_batches.drain(..) {
                if let Some(p) = pt {
                    input.events.push(egui::Event::PointerMoved(to_local(p)));
                }
                for path in paths {
                    input.dropped_files.push(egui::DroppedFile {
                        path: Some(path),
                        ..Default::default()
                    });
                }
            }
            input.hovered_files.clear();
            return;
        }
        if box_guard.dragging && !box_guard.hovered_paths.is_empty() {
            if let Some(pt) = box_guard.cursor {
                input.events.push(egui::Event::PointerMoved(to_local(pt)));
            }
            if input.hovered_files.is_empty() {
                for path in &box_guard.hovered_paths {
                    input.hovered_files.push(egui::HoveredFile {
                        path: Some(path.clone()),
                        ..Default::default()
                    });
                }
            }
        }
    }
}

pub fn try_run_cli(args: impl Iterator<Item = String>) -> Option<std::process::ExitCode> {
    let args: Vec<String> = args.collect();
    let idx = args.iter().position(|a| a == SWITCH)?;
    let pipe_base = args.get(idx + 1)?;
    let parent_pid: u32 = args.get(idx + 2)?.parse().ok()?;
    let code = run_helper_server(pipe_base, parent_pid);
    Some(if code == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    })
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

fn wide_str(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

unsafe fn token_integrity_level(process: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;
    let mut token = windows::Win32::Foundation::HANDLE::default();
    if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
        return None;
    }
    let _guard = HandleGuard(token);
    let mut len = 0u32;
    let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut len);
    if len == 0 || len > 4096 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    if GetTokenInformation(
        token,
        TokenIntegrityLevel,
        Some(buf.as_mut_ptr().cast()),
        len,
        &mut len,
    )
    .is_err()
    {
        return None;
    }
    let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
    let sid = label.Label.Sid;
    let count_ptr = GetSidSubAuthorityCount(sid);
    if count_ptr.is_null() || *count_ptr == 0 {
        return None;
    }
    let idx = (*count_ptr - 1) as u32;
    let rid_ptr = GetSidSubAuthority(sid, idx);
    if rid_ptr.is_null() {
        return None;
    }
    Some(*rid_ptr)
}

pub fn above_shell() -> bool {
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    unsafe {
        let shell = GetShellWindow();
        if shell.0.is_null() {
            return false;
        }
        let mut shell_pid = 0u32;
        let _ = GetWindowThreadProcessId(shell, Some(&mut shell_pid));
        if shell_pid == 0 {
            return false;
        }
        let Some(own_il) = token_integrity_level(GetCurrentProcess()) else {
            return false;
        };
        let Ok(shell_proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, shell_pid) else {
            return false;
        };
        let _guard = HandleGuard(shell_proc);
        let Some(shell_il) = token_integrity_level(shell_proc) else {
            return false;
        };
        own_il > shell_il
    }
}

fn is_this_program(pid: u32) -> bool {
    use windows::core::PWSTR;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let Ok(me) = std::env::current_exe().and_then(std::fs::canonicalize) else {
        return false;
    };
    unsafe {
        let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let _guard = HandleGuard(proc);
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .is_err()
        {
            return false;
        }
        let other = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
        std::fs::canonicalize(other).is_ok_and(|p| p == me)
    }
}

fn launch_unelevated_helper(pipe_base: &str, parent_pid: u32) -> bool {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TokenPrimary, TOKEN_ASSIGN_PRIMARY,
        TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{
        CreateProcessWithTokenW, OpenProcess, OpenProcessToken, CREATE_NO_WINDOW,
        CREATE_PROCESS_LOGON_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
        STARTUPINFOW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let mut cmdline = wide_str(&format!("\"{}\" {} {} {}", exe.display(), SWITCH, pipe_base, parent_pid));
    let wide_exe = wide(exe.as_os_str());
    let wide_dir = wide(dir.as_os_str());
    unsafe {
        let shell = GetShellWindow();
        if shell.0.is_null() {
            return false;
        }
        let mut shell_pid = 0u32;
        let _ = GetWindowThreadProcessId(shell, Some(&mut shell_pid));
        if shell_pid == 0 {
            return false;
        }
        let Ok(shell_proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, shell_pid) else {
            return false;
        };
        let _g1 = HandleGuard(shell_proc);
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(shell_proc, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token).is_err() {
            return false;
        }
        let _g2 = HandleGuard(token);
        let mut primary = windows::Win32::Foundation::HANDLE::default();
        if DuplicateTokenEx(
            token,
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
        .is_err()
        {
            return false;
        }
        let _g3 = HandleGuard(primary);
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let ok = CreateProcessWithTokenW(
            primary,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR(wide_exe.as_ptr()),
            PWSTR(cmdline.as_mut_ptr()),
            CREATE_NO_WINDOW,
            None,
            PCWSTR(wide_dir.as_ptr()),
            &startup,
            &mut pi,
        )
        .is_ok();
        if ok {
            let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
            let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
        }
        ok
    }
}

struct HandleGuard(windows::Win32::Foundation::HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

fn open_client_pipe(name: &str, write_mode: bool) -> Option<std::fs::File> {
    use std::fs::OpenOptions;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
    let path = format!(r"\\.\pipe\{name}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while std::time::Instant::now() < deadline {
        let res = OpenOptions::new().read(!write_mode).write(write_mode).open(&path);
        match res {
            Ok(file) => {
                let mut pid = 0u32;
                let handle = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
                if unsafe { GetNamedPipeServerProcessId(handle, &mut pid) }.is_ok()
                    && is_this_program(pid)
                {
                    return Some(file);
                }
                return None;
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(40)),
        }
    }
    None
}

fn run_client_io(
    pipe_base: &str,
    inbox: Arc<Mutex<RelayInbox>>,
    ready: Arc<AtomicBool>,
    cmd_rx: std::sync::mpsc::Receiver<HelperCmd>,
    ctx: egui::Context,
) {
    let Some(mut req_file) = open_client_pipe(&format!("{pipe_base}-req"), true) else {
        return;
    };
    let Some(evt_file) = open_client_pipe(&format!("{pipe_base}-evt"), false) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("auralsle-drop-writer".into())
        .spawn(move || {
            while let Ok(cmd) = cmd_rx.recv() {
                let Ok(mut line) = serde_json::to_string(&cmd) else {
                    continue;
                };
                line.push('\n');
                if req_file.write_all(line.as_bytes()).is_err() || req_file.flush().is_err() {
                    break;
                }
            }
        });

    let mut reader = BufReader::new(evt_file);
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        if let Ok(ev) = serde_json::from_str::<HelperEvent>(line.trim()) {
            let mut wake = false;
            if let Ok(mut b) = inbox.lock() {
                match ev {
                    HelperEvent::Window { hwnd } => {
                        b.hwnd = hwnd;
                        ready.store(hwnd != 0, Ordering::Release);
                    }
                    HelperEvent::Enter { x, y, paths } => {
                        b.dragging = true;
                        b.cursor = Some((x, y));
                        b.hovered_paths = paths.into_iter().map(PathBuf::from).collect();
                        wake = true;
                    }
                    HelperEvent::Over { x, y } => {
                        b.cursor = Some((x, y));
                        wake = true;
                    }
                    HelperEvent::Leave => {
                        b.dragging = false;
                        b.hovered_paths.clear();
                        wake = true;
                    }
                    HelperEvent::Drop { x, y, paths } => {
                        b.dragging = false;
                        b.hovered_paths.clear();
                        b.cursor = Some((x, y));
                        b.dropped_batches
                            .push((Some((x, y)), paths.into_iter().map(PathBuf::from).collect()));
                        wake = true;
                    }
                }
            }
            if wake {
                ctx.request_repaint();
            }
        }
        line.clear();
    }
    ready.store(false, Ordering::Release);
}

fn create_server_pipe(name: &str, outbound: bool, parent_pid: u32) -> Option<std::fs::File> {
    use std::os::windows::io::FromRawHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::Storage::FileSystem::{PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    let full = wide_str(&format!(r"\\.\pipe\{name}"));
    let access = if outbound {
        PIPE_ACCESS_OUTBOUND
    } else {
        PIPE_ACCESS_INBOUND
    };
    unsafe {
        let pipe = CreateNamedPipeW(
            PCWSTR(full.as_ptr()),
            access,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            4096,
            4096,
            1000,
            None,
        );
        if pipe == INVALID_HANDLE_VALUE || pipe.0.is_null() {
            return None;
        }
        if ConnectNamedPipe(pipe, None).is_err() {
            let err = windows::Win32::Foundation::GetLastError();
            if err != windows::Win32::Foundation::ERROR_PIPE_CONNECTED {
                let _ = windows::Win32::Foundation::CloseHandle(pipe);
                return None;
            }
        }
        let mut client_pid = 0u32;
        if GetNamedPipeClientProcessId(pipe, &mut client_pid).is_err()
            || client_pid != parent_pid
            || !is_this_program(client_pid)
        {
            let _ = windows::Win32::Foundation::CloseHandle(pipe);
            return None;
        }
        Some(std::fs::File::from_raw_handle(pipe.0))
    }
}

fn run_helper_server(pipe_base: &str, parent_pid: u32) -> i32 {
    use std::ffi::c_void;
    use std::sync::atomic::{fence, AtomicU32, Ordering};
    use windows::core::{w, Interface, IUnknown, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{
        COLORREF, E_NOINTERFACE, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, POINTL, S_OK, WPARAM,
    };
    use windows::Win32::System::Com::{
        IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::{
        OleInitialize, OleUninitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
        CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Vtbl,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let Some(req_file) = create_server_pipe(&format!("{pipe_base}-req"), false, parent_pid) else {
        return 1;
    };
    let Some(evt_file) = create_server_pipe(&format!("{pipe_base}-evt"), true, parent_pid) else {
        return 1;
    };
    let evt_tx = Arc::new(Mutex::new(evt_file));

    let send_evt = |ev: &HelperEvent| {
        if let Ok(mut w) = evt_tx.lock() {
            if let Ok(mut s) = serde_json::to_string(ev) {
                s.push('\n');
                let _ = w.write_all(s.as_bytes());
                let _ = w.flush();
            }
        }
    };

    struct HelperDropTarget {
        hwnd_raw: isize,
        evt_tx: Arc<Mutex<std::fs::File>>,
        has_files: Mutex<bool>,
    }

    impl HelperDropTarget {
        fn send(&self, ev: &HelperEvent) {
            if let Ok(mut w) = self.evt_tx.lock() {
                if let Ok(mut s) = serde_json::to_string(ev) {
                    s.push('\n');
                    let _ = w.write_all(s.as_bytes());
                    let _ = w.flush();
                }
            }
        }

        fn extract_paths(pdataobj: Option<&IDataObject>) -> Vec<String> {
            let Some(data) = pdataobj else {
                return Vec::new();
            };
            let fmt = FORMATETC {
                cfFormat: CF_HDROP.0,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let Ok(mut medium) = (unsafe { data.GetData(&fmt) }) else {
                return Vec::new();
            };
            let hdrop = HDROP(unsafe { medium.u.hGlobal.0 });
            let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
            let mut paths = Vec::new();
            for i in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let got = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
                if got > 0 {
                    paths.push(String::from_utf16_lossy(&buf[..got]));
                }
            }
            unsafe {
                ReleaseStgMedium(&mut medium);
            }
            paths
        }

        fn on_drag_enter(
            &self,
            pdataobj: Option<&IDataObject>,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> HRESULT {
            let paths = Self::extract_paths(pdataobj);
            let ok = !paths.is_empty();
            if let Ok(mut g) = self.has_files.lock() {
                *g = ok;
            }
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
                }
            }
            if ok {
                self.send(&HelperEvent::Enter { x: pt.x, y: pt.y, paths });
            }
            S_OK
        }

        fn on_drag_over(&self, pt: &POINTL, pdweffect: *mut DROPEFFECT) -> HRESULT {
            let ok = self.has_files.lock().map(|g| *g).unwrap_or(false);
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
                }
            }
            if ok {
                self.send(&HelperEvent::Over { x: pt.x, y: pt.y });
            }
            S_OK
        }

        fn on_drag_leave(&self) -> HRESULT {
            let was = self
                .has_files
                .lock()
                .map(|mut g| std::mem::replace(&mut *g, false))
                .unwrap_or(false);
            if was {
                self.send(&HelperEvent::Leave);
            }
            S_OK
        }

        fn on_drop(
            &self,
            pdataobj: Option<&IDataObject>,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> HRESULT {
            unsafe {
                let _ = ShowWindow(HWND(self.hwnd_raw as *mut _), SW_HIDE);
            }
            let was = self
                .has_files
                .lock()
                .map(|mut g| std::mem::replace(&mut *g, false))
                .unwrap_or(false);
            let paths = Self::extract_paths(pdataobj);
            let ok = was && !paths.is_empty();
            unsafe {
                if !pdweffect.is_null() {
                    *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
                }
            }
            if ok {
                self.send(&HelperEvent::Drop { x: pt.x, y: pt.y, paths });
            }
            S_OK
        }
    }

    #[repr(C)]
    struct RawDropTarget {
        vtbl: *const IDropTarget_Vtbl,
        refs: AtomicU32,
        inner: HelperDropTarget,
    }

    unsafe extern "system" fn raw_qi(
        this: *mut c_void,
        iid: *const windows::core::GUID,
        interface: *mut *mut c_void,
    ) -> HRESULT {
        if iid.is_null() || interface.is_null() {
            return E_POINTER;
        }
        let wanted = *iid;
        if wanted == IUnknown::IID || wanted == IDropTarget::IID {
            let obj = &*(this as *const RawDropTarget);
            obj.refs.fetch_add(1, Ordering::Relaxed);
            *interface = this;
            S_OK
        } else {
            *interface = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn raw_add_ref(this: *mut c_void) -> u32 {
        let obj = &*(this as *const RawDropTarget);
        obj.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn raw_release(this: *mut c_void) -> u32 {
        let obj = &*(this as *const RawDropTarget);
        let prev = obj.refs.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut RawDropTarget));
            0
        } else {
            prev.saturating_sub(1)
        }
    }

    unsafe extern "system" fn raw_drag_enter(
        this: *mut c_void,
        data_obj: *mut c_void,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> HRESULT {
        let obj = &*(this as *const RawDropTarget);
        let borrowed = if data_obj.is_null() {
            None
        } else {
            Some(std::mem::ManuallyDrop::new(IDataObject::from_raw(data_obj)))
        };
        obj.inner
            .on_drag_enter(borrowed.as_deref(), &pt, pdweffect)
    }

    unsafe extern "system" fn raw_drag_over(
        this: *mut c_void,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> HRESULT {
        let obj = &*(this as *const RawDropTarget);
        obj.inner.on_drag_over(&pt, pdweffect)
    }

    unsafe extern "system" fn raw_drag_leave(this: *mut c_void) -> HRESULT {
        let obj = &*(this as *const RawDropTarget);
        obj.inner.on_drag_leave()
    }

    unsafe extern "system" fn raw_drop(
        this: *mut c_void,
        data_obj: *mut c_void,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> HRESULT {
        let obj = &*(this as *const RawDropTarget);
        let borrowed = if data_obj.is_null() {
            None
        } else {
            Some(std::mem::ManuallyDrop::new(IDataObject::from_raw(data_obj)))
        };
        obj.inner.on_drop(borrowed.as_deref(), &pt, pdweffect)
    }

    static DROP_TARGET_VTBL: IDropTarget_Vtbl = IDropTarget_Vtbl {
        base__: windows::core::IUnknown_Vtbl {
            QueryInterface: raw_qi,
            AddRef: raw_add_ref,
            Release: raw_release,
        },
        DragEnter: raw_drag_enter,
        DragOver: raw_drag_over,
        DragLeave: raw_drag_leave,
        Drop: raw_drop,
    };

    static ORDERS: std::sync::OnceLock<Mutex<Vec<HelperCmd>>> = std::sync::OnceLock::new();
    const WM_RELAY_CMD: u32 = WM_APP + 7;

    unsafe extern "system" fn relay_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_RELAY_CMD => {
                if let Some(q) = ORDERS.get() {
                    let cmds = {
                        let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
                        std::mem::take(&mut *g)
                    };
                    for cmd in cmds {
                        match cmd {
                            HelperCmd::Show { x, y, w, h } if w > 0 && h > 0 => {
                                let _ = SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    x,
                                    y,
                                    w,
                                    h,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                );
                            }
                            _ => {
                                let _ = ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_CLOSE => {
                let _ = RevokeDragDrop(hwnd);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe {
        if OleInitialize(None).is_err() {
            return 1;
        }
        let Ok(instance) = GetModuleHandleW(None) else {
            OleUninitialize();
            return 1;
        };
        let cls = w!("AuralsleDropRelay");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(relay_proc),
            hInstance: HINSTANCE(instance.0),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            cls,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            instance,
            None,
        ) {
            Ok(h) => h,
            Err(_) => {
                OleUninitialize();
                return 1;
            }
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        let boxed_target = Box::new(RawDropTarget {
            vtbl: &DROP_TARGET_VTBL,
            refs: AtomicU32::new(1),
            inner: HelperDropTarget {
                hwnd_raw: hwnd.0 as isize,
                evt_tx: Arc::clone(&evt_tx),
                has_files: Mutex::new(false),
            },
        });
        let target: IDropTarget = IDropTarget::from_raw(Box::into_raw(boxed_target) as *mut _);
        if RegisterDragDrop(hwnd, &target).is_err() {
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
            return 1;
        }
        send_evt(&HelperEvent::Window {
            hwnd: hwnd.0 as isize,
        });

        let hwnd_raw = hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("auralsle-drop-cmd".into())
            .spawn(move || {
                let mut reader = BufReader::new(req_file);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    if let Ok(cmd) = serde_json::from_str::<HelperCmd>(line.trim()) {
                        let q = ORDERS.get_or_init(|| Mutex::new(Vec::new()));
                        if let Ok(mut g) = q.lock() {
                            g.push(cmd);
                        }
                        let _ = PostMessageW(
                            HWND(hwnd_raw as *mut _),
                            WM_RELAY_CMD,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    line.clear();
                }
                let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
            });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        OleUninitialize();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_helper_protocol_round_trip_and_injection() {
        let ev = HelperEvent::Drop {
            x: 300,
            y: 90,
            paths: vec![r"C:\Temp\demo.txt".into()],
        };
        let encoded = serde_json::to_string(&ev).unwrap();
        let decoded: HelperEvent = serde_json::from_str(&encoded).unwrap();
        match decoded {
            HelperEvent::Drop { x, y, paths } => {
                assert_eq!((x, y), (300, 90));
                assert_eq!(paths, vec![r"C:\Temp\demo.txt".to_string()]);
            }
            _ => panic!("unexpected decoded variant"),
        }

        let cmd = HelperCmd::Show { x: 10, y: 20, w: 300, h: 96 };
        let cmd_json = serde_json::to_string(&cmd).unwrap();
        assert!(cmd_json.contains("\"show\""));

        let inbox = Arc::new(Mutex::new(RelayInbox {
            hwnd: 1,
            dragging: true,
            cursor: Some((200, 50)),
            hovered_paths: vec![PathBuf::from("a.txt")],
            dropped_batches: Vec::new(),
        }));
        let client = DropHelperClient {
            inbox,
            ready: Arc::new(AtomicBool::new(true)),
            cmd_tx: None,
            last_shown: None,
        };
        let mut raw = egui::RawInput::default();
        client.inject_raw_input(&mut raw, 1.0, (0.0, 0.0));
        assert_eq!(raw.hovered_files.len(), 1);
    }
}
