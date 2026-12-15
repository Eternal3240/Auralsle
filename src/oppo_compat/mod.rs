//! OPPO 互联一键适配与官方文件恢复模块（纯 Rust 实现，无 Python 依赖）。
//!
//! - 支持版本白名单校验（官方原始 SHA256 与已补丁 SHA256）；
//! - 自动检测 / 一键适配 / 恢复官方文件；
//! - 所有子进程均使用 `CREATE_NO_WINDOW`，绝不闪现控制台窗口。

pub mod detect;
pub mod manifest;
pub mod patch;
pub mod restore;

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use detect::{CompatStatus, DetectReport};
pub use manifest::{PATCHED_ASAR_SHA256, ORIG_ASAR_SHA256};

#[derive(Debug, Clone, Default)]
pub struct CompatUiState {
    pub initialized: bool,
    pub busy: bool,
    pub confirm_patch: bool,
    pub confirm_restore: bool,
    pub report: DetectReport,
    pub last_message: String,
    pub last_error: String,
}

static STATE: OnceLock<Mutex<CompatUiState>> = OnceLock::new();

fn lock_state() -> std::sync::MutexGuard<'static, CompatUiState> {
    STATE
        .get_or_init(|| Mutex::new(CompatUiState::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn snapshot() -> CompatUiState {
    lock_state().clone()
}

pub fn set_confirm_patch(v: bool) {
    let mut g = lock_state();
    g.confirm_patch = v;
    if v {
        g.confirm_restore = false;
    }
}

pub fn set_confirm_restore(v: bool) {
    let mut g = lock_state();
    g.confirm_restore = v;
    if v {
        g.confirm_patch = false;
    }
}

pub fn ensure_initial_detect(ctx: &eframe::egui::Context) {
    {
        let mut g = lock_state();
        if g.initialized || g.busy {
            return;
        }
        g.initialized = true;
    }
    trigger_detect(ctx.clone());
}

pub fn trigger_detect(ctx: eframe::egui::Context) {
    {
        let mut g = lock_state();
        if g.busy {
            return;
        }
        g.busy = true;
        g.confirm_patch = false;
        g.confirm_restore = false;
        g.last_error.clear();
        g.last_message = "正在检测 OPPO 互联版本与完整性…".to_owned();
    }
    ctx.request_repaint();
    let _ = std::thread::Builder::new()
        .name("auralsle-oppo-compat-detect".into())
        .spawn(move || {
            let report = detect::detect_now();
            let mut g = lock_state();
            g.busy = false;
            g.last_message = report.detail.clone();
            g.report = report;
            ctx.request_repaint();
        });
}

pub fn trigger_adapt(ctx: eframe::egui::Context) {
    let (exe, asar) = {
        let mut g = lock_state();
        if g.busy {
            return;
        }
        let Some(exe) = g.report.exe_path.clone() else {
            g.last_error = "未检测到 O+Connect.exe 路径".to_owned();
            return;
        };
        let Some(asar) = g.report.asar_path.clone() else {
            g.last_error = "未检测到 app.asar 路径".to_owned();
            return;
        };
        g.busy = true;
        g.confirm_patch = false;
        g.confirm_restore = false;
        g.last_error.clear();
        g.last_message = "正在关闭 OPPO 互联、备份并执行安全适配…".to_owned();
        (exe, asar)
    };
    ctx.request_repaint();
    let _ = std::thread::Builder::new()
        .name("auralsle-oppo-compat-patch".into())
        .spawn(move || {
            let res = patch::apply_adapt(&exe, &asar);
            let mut g = lock_state();
            g.busy = false;
            match res {
                Ok(report) => {
                    g.last_error.clear();
                    g.last_message = "一键适配完成，OPPO 互联已静默重启。".to_owned();
                    g.report = report;
                }
                Err(fail) => {
                    g.last_error = fail.error;
                    g.last_message.clear();
                    g.report = fail.report;
                }
            }
            ctx.request_repaint();
        });
}

/// 解析提权自举子命令（`--oppo-compat-adapt` / `--oppo-compat-restore`），执行后把结果写入结果文件并立即退出进程。
pub fn maybe_run_elevated_worker() -> Option<std::process::ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match args.first().map(String::as_str) {
        Some("--oppo-compat-adapt") => 1u8,
        Some("--oppo-compat-restore") => 2u8,
        _ => return None,
    };
    if args.len() < 5 {
        return Some(std::process::ExitCode::FAILURE);
    }
    let exe = std::path::PathBuf::from(&args[1]);
    let asar = std::path::PathBuf::from(&args[2]);
    let record = std::path::PathBuf::from(&args[3]);
    let result_file = std::path::PathBuf::from(&args[4]);

    let res: Result<(), String> = if !asar
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("app.asar"))
    {
        Err("非法的 app.asar 路径".to_owned())
    } else if mode == 1 {
        patch::apply_adapt_core(&exe, &asar, &record, false)
            .map(|_| ())
            .map_err(|f| f.error)
    } else {
        restore::restore_official_core(&exe, &asar, &record, false).map(|_| ())
    };

    match &res {
        Ok(()) => {
            let _ = std::fs::write(&result_file, b"OK");
            Some(std::process::ExitCode::SUCCESS)
        }
        Err(err) => {
            let _ = std::fs::write(&result_file, format!("ERR:{err}").as_bytes());
            Some(std::process::ExitCode::FAILURE)
        }
    }
}

static LAST_AUTO_CHECK_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static ATTEMPTED_AUTO_SHAS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

/// 后台定时检测 OPPO 互联是否升级或未适配；当结构校验通过且目录可写时自动执行适配。
pub fn tick_auto_adapt(ctx: &eframe::egui::Context) {
    {
        let g = lock_state();
        if g.busy {
            return;
        }
    }
    let due = {
        let mut last = LAST_AUTO_CHECK_AT
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match *last {
            None => {
                *last = Some(Instant::now());
                true
            }
            Some(at) if at.elapsed() >= Duration::from_secs(300) => {
                *last = Some(Instant::now());
                true
            }
            _ => false,
        }
    };
    if !due {
        return;
    }

    {
        let mut g = lock_state();
        if g.busy {
            return;
        }
        g.busy = true;
        g.initialized = true;
    }
    let ctx2 = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("auralsle-oppo-compat-auto".into())
        .spawn(move || {
            let report = detect::detect_now();
            if report.can_patch
                && matches!(
                    report.status,
                    CompatStatus::NeedsReadaptAfterUpdate | CompatStatus::SupportedUnpatched
                )
            {
                let sha = report.current_sha256.clone();
                let first_try = {
                    let mut set = ATTEMPTED_AUTO_SHAS
                        .get_or_init(|| Mutex::new(HashSet::new()))
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    set.insert(sha.clone())
                };
                if first_try {
                    if let (Some(exe), Some(asar)) = (report.exe_path.clone(), report.asar_path.clone()) {
                        let ver_tag = if report.version.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", report.version)
                        };
                        let writable = asar
                            .parent()
                            .map(patch::probe_dir_writable_detail)
                            .unwrap_or_else(|| Err((false, "无效目录".to_owned())));
                        match writable {
                            Ok(()) => match patch::apply_adapt(&exe, &asar) {
                                Ok(new_rep) => {
                                    let ver_after = if new_rep.version.is_empty() {
                                        ver_tag
                                    } else {
                                        format!(" {}", new_rep.version)
                                    };
                                    let mut g = lock_state();
                                    g.busy = false;
                                    g.last_error.clear();
                                    g.last_message = format!("已自动完成 OPPO 互联{ver_after} 分身适配。");
                                    g.report = new_rep;
                                    ctx2.request_repaint();
                                    return;
                                }
                                Err(fail) => {
                                    let mut g = lock_state();
                                    g.busy = false;
                                    g.last_error = fail.error;
                                    g.last_message.clear();
                                    g.report = fail.report;
                                    ctx2.request_repaint();
                                    return;
                                }
                            },
                            Err((true, _)) => {
                                let mut g = lock_state();
                                g.busy = false;
                                g.last_error.clear();
                                g.last_message = format!(
                                    "检测到 OPPO 互联{ver_tag} 结构校验通过（安装目录需管理员权限），点击下方「一键适配」授权即可完成。"
                                );
                                g.report = report;
                                ctx2.request_repaint();
                                return;
                            }
                            Err((false, err)) => {
                                let mut g = lock_state();
                                g.busy = false;
                                g.last_error = err;
                                g.last_message = report.detail.clone();
                                g.report = report;
                                ctx2.request_repaint();
                                return;
                            }
                        }
                    }
                }
            }
            let mut g = lock_state();
            g.busy = false;
            g.last_message = report.detail.clone();
            g.report = report;
            ctx2.request_repaint();
        });
}

pub fn trigger_restore(ctx: eframe::egui::Context) {
    let (exe, asar) = {
        let mut g = lock_state();
        if g.busy {
            return;
        }
        let Some(exe) = g.report.exe_path.clone() else {
            g.last_error = "未检测到 O+Connect.exe 路径".to_owned();
            return;
        };
        let Some(asar) = g.report.asar_path.clone() else {
            g.last_error = "未检测到 app.asar 路径".to_owned();
            return;
        };
        g.busy = true;
        g.confirm_patch = false;
        g.confirm_restore = false;
        g.last_error.clear();
        g.last_message = "正在恢复官方文件并重启 OPPO 互联…".to_owned();
        (exe, asar)
    };
    ctx.request_repaint();
    let _ = std::thread::Builder::new()
        .name("auralsle-oppo-compat-restore".into())
        .spawn(move || {
            let res = restore::restore_official(&exe, &asar);
            let mut g = lock_state();
            g.busy = false;
            match res {
                Ok(report) => {
                    g.last_error.clear();
                    g.last_message = "已从 app.asar.bak 恢复官方文件。".to_owned();
                    g.report = report;
                }
                Err(e) => {
                    g.last_error = e;
                    g.last_message.clear();
                    g.report = detect::detect_now();
                }
            }
            ctx.request_repaint();
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn whitelist_and_status_classification_covers_all_cases() {
        let rec = manifest::CompatRecord {
            oplus_exe: "O+Connect.exe".into(),
            oplus_version: "17.20.3.0".into(),
            asar_path: "app.asar".into(),
            backup_path: "app.asar.bak".into(),
            original_sha256: ORIG_ASAR_SHA256.into(),
            patched_sha256: PATCHED_ASAR_SHA256.into(),
            adapted_at_unix: 100,
        };

        let (st, can_patch, can_restore, _) =
            detect::classify_state(ORIG_ASAR_SHA256, true, false, false, None);
        assert_eq!(st, CompatStatus::SupportedUnpatched);
        assert!(can_patch);
        assert!(!can_restore);

        let (st, can_patch, can_restore, _) =
            detect::classify_state(PATCHED_ASAR_SHA256, true, true, true, Some(&rec));
        assert_eq!(st, CompatStatus::Adapted);
        assert!(!can_patch);
        assert!(can_restore);

        let (st, can_patch, _, _) =
            detect::classify_state("DEADBEEF".repeat(8).as_str(), true, true, true, None);
        assert_eq!(st, CompatStatus::Unsupported);
        assert!(!can_patch);

        // O+ 升级后哈希变成新版本，且记录里旧 patched 哈希不匹配
        let (st, can_patch, _, _) =
            detect::classify_state("CAFEBABE".repeat(8).as_str(), true, true, true, Some(&rec));
        assert_eq!(st, CompatStatus::NeedsReadaptAfterUpdate);
        assert!(!can_patch);

        // 即使覆盖回了已知可适配的原版，若有旧记录仍明确提示需重新适配（禁止静默自动修改）
        let (st, can_patch, _, _) =
            detect::classify_state(ORIG_ASAR_SHA256, true, true, true, Some(&rec));
        assert_eq!(st, CompatStatus::NeedsReadaptAfterUpdate);
        assert!(can_patch);
    }

    #[test]
    fn synthetic_asar_patch_verify_and_restore_roundtrip() {
        let dir = std::env::temp_dir().join(format!("auralsle-compat-synth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bg = b"function receiveNotificationAdd(e){if(e.hasOwnProperty(\"userIdentifier\")&&x!=e.userIdentifier)return(\"createNotification different users return\");return ok;}".to_vec();
        let bg_hash = manifest::sha256_bytes_lower(&bg);
        let header_json = format!(
            "{{\"files\":{{\"background.js\":{{\"size\":{},\"offset\":\"0\",\"integrity\":{{\"algorithm\":\"SHA256\",\"hash\":\"{}\",\"blockSize\":4194304,\"blocks\":[\"{}\"]}}}}}}}}",
            bg.len(),
            bg_hash,
            bg_hash
        );
        let mut raw_asar = Vec::new();
        // 16 字节简化 pickle 头（首个 '{' 在下标 16）
        raw_asar.extend_from_slice(&[0u8; 16]);
        raw_asar.extend_from_slice(header_json.as_bytes());
        while (raw_asar.len() & 3) != 0 {
            raw_asar.push(0);
        }
        raw_asar.extend_from_slice(&bg);

        let asar_path = dir.join("app.asar");
        let bak_path = dir.join("app.asar.bak");
        let tmp_path = dir.join("app.asar.tmp");
        std::fs::write(&asar_path, &raw_asar).unwrap();
        std::fs::copy(&asar_path, &bak_path).unwrap();
        let orig_sha = manifest::sha256_file(&asar_path).unwrap();

        assert!(patch::verify_asar_integrity(&asar_path).unwrap());
        let p = patch::patch_asar_to_temp(&asar_path, &tmp_path).unwrap();
        assert_eq!(p.hit_expr, "x!=");
        assert_eq!(p.replaced_with, "0&&");

        patch::atomic_swap_file(&asar_path, &tmp_path, &bak_path).unwrap();
        assert!(patch::verify_asar_integrity(&asar_path).unwrap());
        assert_ne!(manifest::sha256_file(&asar_path).unwrap(), orig_sha);

        // 从临时备份恢复
        let restored_sha = restore::restore_asar_from_backup(&asar_path, &bak_path).unwrap();
        assert_eq!(restored_sha, orig_sha);
        assert_eq!(manifest::sha256_file(&asar_path).unwrap(), orig_sha);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn real_oplus_backup_temp_copy_matches_exact_whitelist_hashes() {
        let real_exe = PathBuf::from(r"D:\Apps\Oppo Connect\O+Connect.exe");
        let real_asar = PathBuf::from(r"D:\Apps\Oppo Connect\resources\app.asar");
        let real_bak = PathBuf::from(r"D:\Apps\Oppo Connect\resources\app.asar.bak");
        if !real_exe.is_file() || !real_asar.is_file() {
            return;
        }
        assert!(detect::read_pe_file_version(&real_exe).is_some());

        // 优先使用未修改的官方原版（当前 app.asar 若未打补丁则直接作为源，否则用兼容的 .bak）。
        let src_candidate = if matches!(
            patch::inspect_asar_patch_state(&real_asar),
            Ok(patch::AsarPatchState::Unpatched)
        ) {
            real_asar.clone()
        } else if real_bak.is_file()
            && matches!(
                patch::inspect_asar_patch_state(&real_bak),
                Ok(patch::AsarPatchState::Unpatched)
            )
        {
            real_bak
        } else {
            return;
        };

        let orig_sha = manifest::sha256_file(&src_candidate).unwrap();
        let dir = std::env::temp_dir().join(format!("auralsle-compat-real-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy_src = dir.join("app.asar");
        let copy_bak = dir.join("app.asar.bak");
        let tmp_out = dir.join("app.asar.tmp");

        std::fs::copy(&src_candidate, &copy_src).unwrap();
        std::fs::copy(&src_candidate, &copy_bak).unwrap();

        assert_eq!(
            patch::inspect_asar_patch_state(&copy_src).unwrap(),
            patch::AsarPatchState::Unpatched
        );
        let patched = patch::patch_asar_to_temp(&copy_src, &tmp_out).unwrap();
        assert_eq!(
            patch::inspect_asar_patch_state(&tmp_out).unwrap(),
            patch::AsarPatchState::Patched
        );
        if orig_sha == ORIG_ASAR_SHA256 {
            assert_eq!(patched.patched_sha256, PATCHED_ASAR_SHA256);
        }
        patch::atomic_swap_file(&copy_src, &tmp_out, &copy_bak).unwrap();
        assert_eq!(
            patch::inspect_asar_patch_state(&copy_src).unwrap(),
            patch::AsarPatchState::Patched
        );

        let restored = restore::restore_asar_from_backup(&copy_src, &copy_bak).unwrap();
        assert_eq!(restored, orig_sha);
        assert_eq!(manifest::sha256_file(&copy_src).unwrap(), orig_sha);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn real_oplus_detect_reports_adapted_without_modifying_files() {
        let real_exe = PathBuf::from(r"D:\Apps\Oppo Connect\O+Connect.exe");
        let real_asar = PathBuf::from(r"D:\Apps\Oppo Connect\resources\app.asar");
        if !real_exe.is_file() || !real_asar.is_file() {
            return;
        }
        let rec_tmp = std::env::temp_dir().join(format!("auralsle-compat-rec-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&rec_tmp);
        let rep = detect::detect_with_paths(Some(&real_exe), Some(&real_asar), &rec_tmp);
        assert!(
            matches!(rep.status, CompatStatus::Adapted | CompatStatus::SupportedUnpatched),
            "unexpected status for installed O+ Connect {}: {:?} ({})",
            rep.version,
            rep.status,
            rep.detail
        );
        assert!(!rep.version.is_empty());
        assert_eq!(rep.can_patch, rep.status == CompatStatus::SupportedUnpatched);
        let _ = std::fs::remove_file(&rec_tmp);
    }

    #[test]
    fn synthetic_structural_asar_detection_and_patch_state_transitions() {
        let dir = std::env::temp_dir().join(format!("auralsle-compat-struct-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bg = b"function receiveNotificationAdd(e){if(e.hasOwnProperty(\"userIdentifier\")&&H!=e.userIdentifier)return void o.logger.info(\"notification_sync\",\"createNotification different users return\");return true;}".to_vec();
        let bg_hash = manifest::sha256_bytes_lower(&bg);
        let header_json = format!(
            "{{\"files\":{{\"background.js\":{{\"size\":{},\"offset\":\"0\",\"integrity\":{{\"algorithm\":\"SHA256\",\"hash\":\"{}\",\"blockSize\":4194304,\"blocks\":[\"{}\"]}}}}}}}}",
            bg.len(),
            bg_hash,
            bg_hash
        );
        let mut raw_asar = vec![0u8; 16];
        raw_asar.extend_from_slice(header_json.as_bytes());
        while (raw_asar.len() & 3) != 0 {
            raw_asar.push(0);
        }
        raw_asar.extend_from_slice(&bg);

        let asar_path = dir.join("app.asar");
        let tmp_path = dir.join("app.asar.tmp");
        std::fs::write(&asar_path, &raw_asar).unwrap();
        let orig_sha = manifest::sha256_file(&asar_path).unwrap();

        let ps_unpatched = patch::inspect_asar_patch_state(&asar_path).unwrap();
        assert_eq!(ps_unpatched, patch::AsarPatchState::Unpatched);

        let old_rec = manifest::CompatRecord {
            oplus_exe: "O+Connect.exe".into(),
            oplus_version: "17.20.3.0".into(),
            asar_path: "app.asar".into(),
            backup_path: "app.asar.bak".into(),
            original_sha256: ORIG_ASAR_SHA256.into(),
            patched_sha256: PATCHED_ASAR_SHA256.into(),
            adapted_at_unix: 100,
        };
        let (st, can_patch, _, _) = detect::classify_state_with_asar(
            &orig_sha,
            true,
            Some(&ps_unpatched),
            true,
            true,
            Some(&old_rec),
        );
        assert_eq!(st, CompatStatus::NeedsReadaptAfterUpdate);
        assert!(can_patch, "new compatible O+ version after update must allow re-adapt");

        let p = patch::patch_asar_to_temp(&asar_path, &tmp_path).unwrap();
        assert_eq!(p.hit_expr, "H!=");
        assert_eq!(p.replaced_with, "0&&");
        let ps_patched = patch::inspect_asar_patch_state(&tmp_path).unwrap();
        assert_eq!(ps_patched, patch::AsarPatchState::Patched);
        let (st_after, can_patch_after, _, _) = detect::classify_state_with_asar(
            &p.patched_sha256,
            true,
            Some(&ps_patched),
            true,
            true,
            Some(&old_rec),
        );
        assert_eq!(st_after, CompatStatus::Adapted);
        assert!(!can_patch_after);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn win_arg_quoting_handles_spaces_quotes_and_trailing_backslashes() {
        assert_eq!(
            patch::quote_win_arg(r"D:\Apps\Oppo Connect\app.asar"),
            "\"D:\\Apps\\Oppo Connect\\app.asar\""
        );
        assert_eq!(
            patch::quote_win_arg(r"D:\Dir With Space\"),
            "\"D:\\Dir With Space\\\\\""
        );
        assert_eq!(
            patch::quote_win_arg(r#"a"b\"c\"#),
            "\"a\\\"b\\\\\\\"c\\\\\""
        );
    }

    #[test]
    fn core_adapt_and_restore_without_restart_updates_custom_record_path() {
        let dir = std::env::temp_dir().join(format!("auralsle-compat-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let res_dir = dir.join("resources");
        std::fs::create_dir_all(&res_dir).unwrap();

        let exe_path = dir.join("O+Connect.exe");
        std::fs::write(&exe_path, b"dummy").unwrap();
        let rec_path = dir.join("oppo-compat.json");

        let bg = b"function receiveNotificationAdd(e){if(e.hasOwnProperty(\"userIdentifier\")&&H!=e.userIdentifier)return void o.logger.info(\"notification_sync\",\"createNotification different users return\");return true;}".to_vec();
        let bg_hash = manifest::sha256_bytes_lower(&bg);
        let header_json = format!(
            "{{\"files\":{{\"background.js\":{{\"size\":{},\"offset\":\"0\",\"integrity\":{{\"algorithm\":\"SHA256\",\"hash\":\"{}\",\"blockSize\":4194304,\"blocks\":[\"{}\"]}}}}}}}}",
            bg.len(),
            bg_hash,
            bg_hash
        );
        let mut raw_asar = vec![0u8; 16];
        raw_asar.extend_from_slice(header_json.as_bytes());
        while (raw_asar.len() & 3) != 0 {
            raw_asar.push(0);
        }
        raw_asar.extend_from_slice(&bg);

        let asar_path = res_dir.join("app.asar");
        std::fs::write(&asar_path, &raw_asar).unwrap();
        let orig_sha = manifest::sha256_file(&asar_path).unwrap();

        let rep = patch::apply_adapt_core(&exe_path, &asar_path, &rec_path, false).unwrap();
        assert_eq!(rep.status, CompatStatus::Adapted);
        assert!(res_dir.join("app.asar.bak").is_file());
        assert!(rec_path.is_file());
        let saved = manifest::load_record_at(&rec_path).unwrap();
        assert_eq!(saved.original_sha256, orig_sha);
        assert_eq!(saved.patched_sha256, rep.current_sha256);

        let rep_restored =
            restore::restore_official_core(&exe_path, &asar_path, &rec_path, false).unwrap();
        assert_eq!(rep_restored.status, CompatStatus::SupportedUnpatched);
        assert_eq!(manifest::sha256_file(&asar_path).unwrap(), orig_sha);
        assert!(!rec_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
