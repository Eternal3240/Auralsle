//! 动态加载 Windows 系统自带的 `winsqlite3.dll`（只读查询 Cursor / OpenCode / MiMo / QwenWork / ZCode / Antigravity 等本地 SQLite 库）。


#[cfg(windows)]
mod imp {
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::PCSTR;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::w;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_URI: c_int = 0x0000_0040;
const SQLITE_NULL: c_int = 5;

type OpenV2Fn = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type CloseV2Fn = unsafe extern "C" fn(*mut c_void) -> c_int;
type BusyTimeoutFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type PrepareV2Fn =
    unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type BindTextFn = unsafe extern "C" fn(*mut c_void, c_int, *const c_char, c_int, isize) -> c_int;
type StepFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColumnCountFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColumnTypeFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type ColumnTextFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const u8;
type ColumnBlobFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const u8;
type ColumnBytesFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FinalizeFn = unsafe extern "C" fn(*mut c_void) -> c_int;

struct Api {
    open_v2: OpenV2Fn,
    close: CloseV2Fn,
    busy_timeout: BusyTimeoutFn,
    prepare_v2: PrepareV2Fn,
    bind_text: Option<BindTextFn>,
    step: StepFn,
    column_count: ColumnCountFn,
    column_type: Option<ColumnTypeFn>,
    column_text: ColumnTextFn,
    column_blob: Option<ColumnBlobFn>,
    column_bytes: Option<ColumnBytesFn>,
    finalize: FinalizeFn,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api() -> Result<&'static Api, String> {
    API.get_or_init(|| unsafe {
        let module = LoadLibraryW(w!("winsqlite3.dll"))
            .map_err(|e| format!("无法加载 winsqlite3.dll: {e}"))?;
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let proc = GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr()))
                    .ok_or_else(|| format!("winsqlite3.dll 缺少导出 {}", $name))?;
                std::mem::transmute::<_, $ty>(proc)
            }};
        }
        macro_rules! opt_sym {
            ($name:literal, $ty:ty) => {{
                GetProcAddress(module, PCSTR(concat!($name, "\0").as_ptr()))
                    .map(|proc| std::mem::transmute::<_, $ty>(proc))
            }};
        }
        Ok(Api {
            open_v2: sym!("sqlite3_open_v2", OpenV2Fn),
            close: sym!("sqlite3_close", CloseV2Fn),
            busy_timeout: sym!("sqlite3_busy_timeout", BusyTimeoutFn),
            prepare_v2: sym!("sqlite3_prepare_v2", PrepareV2Fn),
            bind_text: opt_sym!("sqlite3_bind_text", BindTextFn),
            step: sym!("sqlite3_step", StepFn),
            column_count: sym!("sqlite3_column_count", ColumnCountFn),
            column_type: opt_sym!("sqlite3_column_type", ColumnTypeFn),
            column_text: sym!("sqlite3_column_text", ColumnTextFn),
            column_blob: opt_sym!("sqlite3_column_blob", ColumnBlobFn),
            column_bytes: opt_sym!("sqlite3_column_bytes", ColumnBytesFn),
            finalize: sym!("sqlite3_finalize", FinalizeFn),
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

pub struct SqliteDb {
    handle: *mut c_void,
    temp_dir: Option<PathBuf>,
}

struct Stmt(*mut c_void);

impl Drop for Stmt {
    fn drop(&mut self) {
        if !self.0.is_null() {
            if let Ok(api) = api() {
                unsafe {
                    let _ = (api.finalize)(self.0);
                }
            }
        }
    }
}

impl Drop for SqliteDb {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            if let Ok(api) = api() {
                unsafe {
                    let _ = (api.close)(self.handle);
                }
            }
            self.handle = std::ptr::null_mut();
        }
        if let Some(dir) = self.temp_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl SqliteDb {
    /// 以实时只读模式直接打开 SQLite 文件（不加 `?immutable=1`、不复制大文件），可读取同目录 `-wal` 最新写入。
    pub fn open_readonly_live(path: &Path) -> Result<Self, String> {
        let api = api()?;
        if !path.is_file() {
            return Err(format!("SQLite 文件不存在: {}", path.display()));
        }
        let handle = try_open_raw(api, path, false)?;
        unsafe {
            let _ = (api.busy_timeout)(handle, 1_000);
        }
        Ok(Self {
            handle,
            temp_dir: None,
        })
    }

    /// 只读打开 SQLite 文件；若被 Electron/IDE 独占锁住，则复制主库及 `-wal`/`-shm` 到临时目录后再只读打开。
    pub fn open_readonly(path: &Path) -> Result<Self, String> {
        let api = api()?;
        if !path.is_file() {
            return Err(format!("SQLite 文件不存在: {}", path.display()));
        }
        if let Ok(handle) = try_open_raw(api, path, true) {
            return Ok(Self { handle, temp_dir: None });
        }
        let temp_dir = copy_snapshot(path)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("snapshot.db");
        let snap_path = temp_dir.join(file_name);
        match try_open_raw(api, &snap_path, false) {
            Ok(handle) => Ok(Self {
                handle,
                temp_dir: Some(temp_dir),
            }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&temp_dir);
                Err(e)
            }
        }
    }

    pub fn query_rows(&self, sql: &str, params: &[&str]) -> Result<Vec<Vec<Option<String>>>, String> {
        let api = api()?;
        let c_sql = CString::new(sql).map_err(|_| "SQL 包含空字节".to_string())?;
        let mut raw_stmt: *mut c_void = std::ptr::null_mut();
        let rc = unsafe {
            (api.prepare_v2)(
                self.handle,
                c_sql.as_ptr(),
                -1,
                &mut raw_stmt,
                std::ptr::null_mut(),
            )
        };
        if rc != SQLITE_OK || raw_stmt.is_null() {
            return Err(format!("sqlite3_prepare_v2 失败: {rc}"));
        }
        let stmt = Stmt(raw_stmt);
        let mut bound_cstrings = Vec::with_capacity(params.len());
        if !params.is_empty() {
            let bind = api
                .bind_text
                .ok_or_else(|| "winsqlite3.dll 缺少 sqlite3_bind_text".to_string())?;
            for (idx, value) in params.iter().enumerate() {
                let c_val = CString::new(*value).map_err(|_| "SQL 参数包含空字节".to_string())?;
                // SQLITE_STATIC (0): 保持 c_val 在 bound_cstrings 存活至查询结束。
                let brc = unsafe { bind(stmt.0, (idx + 1) as c_int, c_val.as_ptr(), -1, 0) };
                if brc != SQLITE_OK {
                    return Err(format!("sqlite3_bind_text 失败: {brc}"));
                }
                bound_cstrings.push(c_val);
            }
        }
        let col_count = unsafe { (api.column_count)(stmt.0) }.max(0) as usize;
        let mut rows = Vec::new();
        loop {
            let step_rc = unsafe { (api.step)(stmt.0) };
            if step_rc == SQLITE_ROW {
                let mut row = Vec::with_capacity(col_count);
                for col in 0..col_count {
                    let is_null = unsafe {
                        api.column_type
                            .map(|f| f(stmt.0, col as c_int) == SQLITE_NULL)
                            .unwrap_or(false)
                    };
                    if is_null {
                        row.push(None);
                        continue;
                    }
                    let ptr = unsafe { (api.column_text)(stmt.0, col as c_int) };
                    if ptr.is_null() {
                        row.push(None);
                    } else {
                        let s = unsafe { CStr::from_ptr(ptr.cast()) }
                            .to_string_lossy()
                            .into_owned();
                        row.push(Some(s));
                    }
                }
                rows.push(row);
            } else if step_rc == SQLITE_DONE {
                break;
            } else {
                return Err(format!("sqlite3_step 失败: {step_rc}"));
            }
        }
        drop(bound_cstrings);
        Ok(rows)
    }

    pub fn query_blobs(&self, sql: &str, params: &[&str]) -> Result<Vec<Vec<Option<Vec<u8>>>>, String> {
        let api = api()?;
        let blob_fn = api
            .column_blob
            .ok_or_else(|| "winsqlite3.dll 缺少 sqlite3_column_blob".to_string())?;
        let bytes_fn = api
            .column_bytes
            .ok_or_else(|| "winsqlite3.dll 缺少 sqlite3_column_bytes".to_string())?;
        let c_sql = CString::new(sql).map_err(|_| "SQL 包含空字节".to_string())?;
        let mut raw_stmt: *mut c_void = std::ptr::null_mut();
        let rc = unsafe {
            (api.prepare_v2)(
                self.handle,
                c_sql.as_ptr(),
                -1,
                &mut raw_stmt,
                std::ptr::null_mut(),
            )
        };
        if rc != SQLITE_OK || raw_stmt.is_null() {
            return Err(format!("sqlite3_prepare_v2 失败: {rc}"));
        }
        let stmt = Stmt(raw_stmt);
        let mut bound_cstrings = Vec::with_capacity(params.len());
        if !params.is_empty() {
            let bind = api
                .bind_text
                .ok_or_else(|| "winsqlite3.dll 缺少 sqlite3_bind_text".to_string())?;
            for (idx, value) in params.iter().enumerate() {
                let c_val = CString::new(*value).map_err(|_| "SQL 参数包含空字节".to_string())?;
                let brc = unsafe { bind(stmt.0, (idx + 1) as c_int, c_val.as_ptr(), -1, 0) };
                if brc != SQLITE_OK {
                    return Err(format!("sqlite3_bind_text 失败: {brc}"));
                }
                bound_cstrings.push(c_val);
            }
        }
        let col_count = unsafe { (api.column_count)(stmt.0) }.max(0) as usize;
        let mut rows = Vec::new();
        loop {
            let step_rc = unsafe { (api.step)(stmt.0) };
            if step_rc == SQLITE_ROW {
                let mut row = Vec::with_capacity(col_count);
                for col in 0..col_count {
                    let is_null = unsafe {
                        api.column_type
                            .map(|f| f(stmt.0, col as c_int) == SQLITE_NULL)
                            .unwrap_or(false)
                    };
                    if is_null {
                        row.push(None);
                        continue;
                    }
                    let ptr = unsafe { blob_fn(stmt.0, col as c_int) };
                    let len = unsafe { bytes_fn(stmt.0, col as c_int) };
                    if ptr.is_null() || len < 0 {
                        row.push(None);
                    } else if len == 0 {
                        row.push(Some(Vec::new()));
                    } else {
                        let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
                        row.push(Some(slice.to_vec()));
                    }
                }
                rows.push(row);
            } else if step_rc == SQLITE_DONE {
                break;
            } else {
                return Err(format!("sqlite3_step 失败: {step_rc}"));
            }
        }
        drop(bound_cstrings);
        Ok(rows)
    }
}

fn try_open_raw(api: &Api, path: &Path, immutable: bool) -> Result<*mut c_void, String> {
    let raw = path.to_string_lossy();
    let target = if immutable {
        let mut normalized = raw.replace('\\', "/");
        if !normalized.starts_with('/') {
            normalized = format!("/{normalized}");
        }
        // 转义 URI 保留字符（空格与井号）。
        let escaped = normalized.replace('%', "%25").replace('#', "%23").replace('?', "%3F");
        format!("file://{escaped}?immutable=1")
    } else {
        raw.into_owned()
    };
    let c_path = CString::new(target).map_err(|_| "路径包含空字节".to_string())?;
    let flags = if immutable {
        SQLITE_OPEN_READONLY | SQLITE_OPEN_URI
    } else {
        SQLITE_OPEN_READONLY
    };
    let mut handle: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { (api.open_v2)(c_path.as_ptr(), &mut handle, flags, std::ptr::null()) };
    if rc == SQLITE_OK && !handle.is_null() {
        unsafe {
            let _ = (api.busy_timeout)(handle, 250);
        }
        Ok(handle)
    } else {
        if !handle.is_null() {
            unsafe {
                let _ = (api.close)(handle);
            }
        }
        Err(format!("sqlite3_open_v2 失败: {rc}"))
    }
}

fn copy_snapshot(path: &Path) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "auraisle-sqlite-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&temp_dir).map_err(|e| format!("创建临时目录失败: {e}"))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("snapshot.db");
    let main_dst = temp_dir.join(name);
    if let Err(e) = std::fs::copy(path, &main_dst) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(format!("复制 SQLite 文件失败: {e}"));
    }
    for suffix in ["-wal", "-shm"] {
        let mut src_os = path.as_os_str().to_os_string();
        src_os.push(suffix);
        let src = PathBuf::from(src_os);
        if src.is_file() {
            let dst = temp_dir.join(format!("{name}{suffix}"));
            let _ = std::fs::copy(src, dst);
        }
    }
    Ok(temp_dir)
}

}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub struct SqliteDb;

    impl SqliteDb {
        pub fn open_readonly_live(_path: &Path) -> Result<Self, String> {
            Err("winsqlite3 仅在 Windows 可用".into())
        }

        pub fn open_readonly(_path: &Path) -> Result<Self, String> {
            Err("winsqlite3 仅在 Windows 可用".into())
        }

        pub fn query_rows(&self, _sql: &str, _params: &[&str]) -> Result<Vec<Vec<Option<String>>>, String> {
            Err("winsqlite3 仅在 Windows 可用".into())
        }

        pub fn query_blobs(&self, _sql: &str, _params: &[&str]) -> Result<Vec<Vec<Option<Vec<u8>>>>, String> {
            Err("winsqlite3 仅在 Windows 可用".into())
        }
    }
}

pub use imp::SqliteDb;
