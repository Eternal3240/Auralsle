//! 只读查询 Windows `wpndatabase.db` 的发送方与 Toast Payload `<text>` 拆分；绝不写入系统通知库。
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    path::Path,
    ptr,
};

type RowCallback =
    unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;

#[link(name = "winsqlite3")]
extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: Option<RowCallback>,
        data: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastPayloadMeta {
    pub id: u32,
    pub arrival_time: i64,
    pub primary_id: String,
    pub title: String,
    pub body: String,
}

fn wpndb_path() -> Option<std::path::PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(Path::new(&local).join("Microsoft/Windows/Notifications/wpndatabase.db"))
}

pub(crate) fn parse_toast_xml_texts(xml: &str) -> (String, String) {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    let Ok(doc) = roxmltree::Document::parse(trimmed) else {
        return (String::new(), String::new());
    };
    let mut parts: Vec<String> = Vec::new();
    for node in doc.descendants() {
        if node.has_tag_name("text") {
            let txt: String = node
                .children()
                .filter_map(|c| c.text())
                .collect::<Vec<_>>()
                .join("")
                .trim()
                .chars()
                .take(300)
                .collect();
            if !txt.is_empty() {
                parts.push(txt);
            }
        }
    }
    split_title_body_lines(&parts)
}

pub(crate) fn split_title_body_lines(lines: &[String]) -> (String, String) {
    let clean: Vec<&str> = lines
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if clean.is_empty() {
        return (String::new(), String::new());
    }
    let title = clean[0].to_owned();
    let body = if clean.len() > 1 {
        clean[1..].join("\n")
    } else {
        String::new()
    };
    (title, body)
}

pub(super) fn sender(id: u32, created: i64) -> Option<String> {
    let path = wpndb_path()?;
    sender_in(&path, id, created)
}

pub(crate) fn payload_meta(id: u32, created: i64) -> Option<ToastPayloadMeta> {
    let path = wpndb_path()?;
    payload_meta_in(&path, id, created)
}

pub(crate) fn recent_toasts(limit: usize) -> Vec<ToastPayloadMeta> {
    let Some(path) = wpndb_path() else {
        return Vec::new();
    };
    recent_toasts_in(&path, limit)
}

fn sender_in(path: &Path, id: u32, created: i64) -> Option<String> {
    let name = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let sql = CString::new(format!(
        "SELECT h.PrimaryId FROM Notification n JOIN NotificationHandler h ON h.RecordId=n.HandlerId WHERE n.Id={id} AND n.ArrivalTime={created} AND n.Type='toast' LIMIT 1"
    ))
    .ok()?;
    unsafe extern "C" fn found(
        data: *mut c_void,
        count: c_int,
        values: *mut *mut c_char,
        _: *mut *mut c_char,
    ) -> c_int {
        if count > 0 && !values.is_null() {
            unsafe {
                if !(*values).is_null() {
                    *data.cast::<Option<String>>() =
                        Some(CStr::from_ptr(*values).to_string_lossy().into_owned());
                }
            }
        }
        0
    }
    let mut db = ptr::null_mut();
    let mut sender = None;
    unsafe {
        let opened = sqlite3_open_v2(name.as_ptr(), &mut db, 1, ptr::null()) == 0;
        let ok = opened
            && sqlite3_exec(
                db,
                sql.as_ptr(),
                Some(found),
                (&mut sender as *mut Option<String>).cast(),
                ptr::null_mut(),
            ) == 0;
        if !db.is_null() {
            sqlite3_close(db);
        }
        if ok { sender } else { None }
    }
}

fn payload_meta_in(path: &Path, id: u32, created: i64) -> Option<ToastPayloadMeta> {
    query_toast_rows_in(
        path,
        &format!(
            "SELECT n.Id, n.ArrivalTime, COALESCE(h.PrimaryId, ''), COALESCE(CAST(n.Payload AS TEXT), '') FROM Notification n LEFT JOIN NotificationHandler h ON h.RecordId=n.HandlerId WHERE n.Id={id} AND n.ArrivalTime={created} AND n.Type='toast' LIMIT 1"
        ),
    )
    .into_iter()
    .next()
}

fn recent_toasts_in(path: &Path, limit: usize) -> Vec<ToastPayloadMeta> {
    let cap = limit.clamp(1, 100);
    query_toast_rows_in(
        path,
        &format!(
            "SELECT n.Id, n.ArrivalTime, COALESCE(h.PrimaryId, ''), COALESCE(CAST(n.Payload AS TEXT), '') FROM Notification n LEFT JOIN NotificationHandler h ON h.RecordId=n.HandlerId WHERE n.Type='toast' ORDER BY n.ArrivalTime DESC LIMIT {cap}"
        ),
    )
}

fn query_toast_rows_in(path: &Path, sql_str: &str) -> Vec<ToastPayloadMeta> {
    let Ok(name) = CString::new(path.to_string_lossy().as_bytes()) else {
        return Vec::new();
    };
    let Ok(sql) = CString::new(sql_str.as_bytes()) else {
        return Vec::new();
    };
    unsafe extern "C" fn collect_row(
        data: *mut c_void,
        count: c_int,
        values: *mut *mut c_char,
        _: *mut *mut c_char,
    ) -> c_int {
        if count < 4 || values.is_null() {
            return 0;
        }
        unsafe {
            let col = |idx: isize| -> String {
                let p = *values.offset(idx);
                if p.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            let id = col(0).trim().parse::<u32>().unwrap_or(0);
            let arrival_time = col(1).trim().parse::<i64>().unwrap_or(0);
            let primary_id = col(2);
            let xml = col(3);
            let (title, body) = parse_toast_xml_texts(&xml);
            let out = &mut *(data as *mut Vec<ToastPayloadMeta>);
            out.push(ToastPayloadMeta {
                id,
                arrival_time,
                primary_id,
                title,
                body,
            });
        }
        0
    }
    let mut db = ptr::null_mut();
    let mut out = Vec::new();
    unsafe {
        let opened = sqlite3_open_v2(name.as_ptr(), &mut db, 1, ptr::null()) == 0;
        if opened {
            let _ = sqlite3_exec(
                db,
                sql.as_ptr(),
                Some(collect_row),
                (&mut out as *mut Vec<ToastPayloadMeta>).cast(),
                ptr::null_mut(),
            );
        }
        if !db.is_null() {
            sqlite3_close(db);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sender_lookup_matches_creation_time_and_never_modifies_the_database() {
        let path = std::env::temp_dir().join(format!("auralsle-toast-source-{}.db", std::process::id()));
        let name = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        let mut db = ptr::null_mut();
        let sql = CString::new("CREATE TABLE NotificationHandler (RecordId INTEGER, PrimaryId TEXT); CREATE TABLE Notification (Id INTEGER, ArrivalTime INTEGER, HandlerId INTEGER, Type TEXT, Payload BLOB); INSERT INTO NotificationHandler VALUES (1,'QQ'),(2,'OtherApp'); INSERT INTO Notification VALUES (10,100,1,'toast',CAST('<toast><visual><binding template=\"ToastGeneric\"><text>好友张三</text><text>今晚见</text></binding></visual></toast>' AS BLOB)),(11,101,2,'toast',NULL),(12,102,1,'badge',NULL);").unwrap();
        unsafe {
            assert_eq!(sqlite3_open_v2(name.as_ptr(), &mut db, 6, ptr::null()), 0);
            let result = sqlite3_exec(db, sql.as_ptr(), None, ptr::null_mut(), ptr::null_mut());
            sqlite3_close(db);
            assert_eq!(result, 0);
        }
        let before = std::fs::read(&path).unwrap();
        let found = [
            sender_in(&path, 10, 100),
            sender_in(&path, 11, 101),
            sender_in(&path, 10, 101),
            sender_in(&path, 12, 102),
        ];
        let meta = payload_meta_in(&path, 10, 100).unwrap();
        assert_eq!(meta.primary_id, "QQ");
        assert_eq!(meta.title, "好友张三");
        assert_eq!(meta.body, "今晚见");
        let recents = recent_toasts_in(&path, 10);
        assert_eq!(recents.len(), 2);
        let after = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found,
            [Some("QQ".into()), Some("OtherApp".into()), None, None]
        );
        assert_eq!(before, after);
        assert_eq!(sender_in(&path, 10, 100), None);
        assert!(!path.exists(), "只读查询不能新建数据库");
    }

    #[test]
    #[ignore = "需要本机通知中心留有指定测试通知"]
    fn qq_notification_local_identity() {
        let id = std::env::var("AURALSLE_QQ_TEST_ID").unwrap().parse().unwrap();
        use windows::UI::Notifications::{Management::UserNotificationListener, NotificationKinds};
        use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED).unwrap();
        }
        let items = UserNotificationListener::Current()
            .unwrap()
            .GetNotificationsAsync(NotificationKinds::Toast)
            .unwrap()
            .get()
            .unwrap();
        let n = (0..items.Size().unwrap())
            .filter_map(|i| items.GetAt(i).ok())
            .find(|n| n.Id().ok() == Some(id))
            .unwrap();
        let created = n.CreationTime().unwrap().UniversalTime;
        assert_eq!(
            super::super::notification_identity(&n, id, created, None),
            ("QQ".into(), "QQ".into())
        );
        assert_eq!(sender(id, created).as_deref(), Some("QQ"));
        assert!(sender(id, created + 1).is_none());
        drop(n);
        drop(items);
        unsafe {
            RoUninitialize();
        }
    }
}
