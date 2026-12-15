#![cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]

use auralsle::app::{
    App, BATTERY_PAGE, Env, MAIL_PAGE, Options, PW, QUOTA_PAGE, WIN_H, WIN_W,
};
const BUILTIN_PAGE_COUNT: usize = BATTERY_PAGE + 1;
use auralsle::auralsle_ai_status::config as ai_cfg;
use auralsle::model::Skin;
use auralsle::quota_brim::{
    BrimEntry, BrimQuotaConfig, BrimSource, ProviderResult, ProviderSnapshot, UsageLastSeen,
    UsageMetric,
};
use auralsle::sdk_spike::{LocalPlugins, codex_tasks};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static ENV_LOCK: Mutex<()> = Mutex::new(());
static COVER_PNG: &[u8] = include_bytes!("../spike/examples/payday/cover.png");

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "auralsle-v0677-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct EnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    fn set(pairs: &[(&'static str, Option<&Path>)]) -> Self {
        let mut saved = Vec::with_capacity(pairs.len());
        for &(key, val) in pairs {
            saved.push((key, std::env::var_os(key)));
            match val {
                Some(path) => unsafe { std::env::set_var(key, path) },
                None => unsafe { std::env::remove_var(key) },
            }
        }
        ai_cfg::reload_from_disk();
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, old) in self.saved.drain(..).rev() {
            match old {
                Some(val) => unsafe { std::env::set_var(key, val) },
                None => unsafe { std::env::remove_var(key) },
            }
        }
        ai_cfg::reload_from_disk();
    }
}

struct AppHarness {
    ctx: egui::Context,
    app: App,
    t: f64,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl AppHarness {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let app = App::new(
            &ctx,
            Options {
                fetch_lyrics: false,
                pet_idle: 1e9,
            },
        );
        Self {
            ctx,
            app,
            t: 0.0,
            shapes: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>, cursor: Option<Pos2>) {
        self.t += 1.0 / 60.0;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(auralsle::app::CANVAS_W, WIN_H),
            )),
            time: Some(self.t),
            predicted_dt: 1.0 / 60.0,
            events,
            focused: true,
            ..Default::default()
        };
        let env = Env {
            t: self.t,
            interaction_interval: Duration::from_secs_f64(1.0 / 60.0),
            clock: "09:41:00".into(),
            today: "2026-10-28".into(),
            date: "10月28日 周三".into(),
            cursor,
            bt_ready: true,
            ..Default::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let win = Rect::from_min_size(ui.max_rect().min, Vec2::new(WIN_W, WIN_H));
                    let _ = app.frame(ui, win, &env);
                });
        });
        self.shapes = output.shapes;
    }

    fn hover_expanded(&mut self) {
        let p = Pos2::new((WIN_W - PW) / 2.0 + 210.0, 24.0);
        for _ in 0..45 {
            self.frame(vec![egui::Event::PointerMoved(p)], Some(p));
        }
    }

    fn texts(&self) -> Vec<String> {
        self.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }
}

fn write_package(dir: &Path, manifest: &Value, entry_name: &str, entry_content: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("cover.png"), COVER_PNG).unwrap();
    fs::write(dir.join(entry_name), entry_content).unwrap();
    let manifest_path = dir.join("plugin.json");
    fs::write(&manifest_path, serde_json::to_vec_pretty(manifest).unwrap()).unwrap();
    manifest_path
}

fn snapshot_tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in fs::read_dir(&cur).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().to_path_buf();
                files.insert(rel, fs::read(&path).unwrap());
            }
        }
    }
    files
}

fn tcp_roundtrip(host: &str, port: u16, req: &Value) -> Value {
    let mut stream = TcpStream::connect((host, port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut line = serde_json::to_vec(req).unwrap();
    line.push(b'\n');
    stream.write_all(&line).unwrap();
    let mut resp = String::new();
    BufReader::new(stream).read_line(&mut resp).unwrap();
    serde_json::from_str(&resp).unwrap()
}

fn luma(col: Color32) -> f32 {
    0.299 * f32::from(col.r()) + 0.587 * f32::from(col.g()) + 0.114 * f32::from(col.b())
}

#[test]
fn plugin_manifest_lifecycle_storage_settings_api_v2_and_non_destructive_daozai_import() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("lifecycle-auralsle");
    let pkg_src = TempDir::new("lifecycle-pkg");
    let appdata_root = TempDir::new("lifecycle-appdata");
    let _env = EnvGuard::set(&[
        ("AURALSLE_DATA_DIR", Some(auralsle_root.path())),
        ("APPDATA", Some(appdata_root.path())),
        ("DAOZAI_DATA_DIR", None),
    ]);

    // 1. Official v0.6.77 payday example (api: 1) + API v2 compatibility (`daozai.*` ID) + API v3 rejection.
    let payday_js = r#"function refresh({ settings, today }) {
    const days = Math.round((Date.parse(settings.target) - Date.parse(today)) / 86400000);
    const card = days > 0 ? `距离${settings.title}还有 ${days} 天`
        : days === 0 ? `今天是${settings.title}日` : `${settings.title}已过 ${-days} 天`;
    return { card, storage: { lastDays: days, title: settings.title } };
}"#;
    let v2_manifest = write_package(
        &pkg_src.path().join("payday-v2"),
        &json!({
            "id": "daozai.payday-compat",
            "name": "发薪倒计时兼容",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 2,
            "runtime": "js",
            "refreshSeconds": 60,
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "tasks",
            "capabilities": ["settings", "card", "storage", "timer"],
            "dataVersion": 1,
            "permissions": {},
            "settings": [
                { "key": "title", "label": "倒计时名称", "type": "text", "default": "发薪" },
                { "key": "target", "label": "目标日期", "type": "date", "default": "2026-12-25" }
            ]
        }),
        "main.js",
        payday_js,
    );
    let v3_manifest = write_package(
        &pkg_src.path().join("payday-v3"),
        &json!({
            "id": "daozai.future-v3",
            "name": "未来版本",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 3,
            "runtime": "js",
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "tasks",
            "capabilities": ["card"],
            "dataVersion": 1,
            "permissions": {},
            "settings": []
        }),
        "main.js",
        "function refresh() { return { card: 'ok' }; }",
    );

    let local_dir = auralsle_root.path().join("local-plugins");
    let mut host = LocalPlugins::open(local_dir.clone());
    assert!(
        host.install(&v3_manifest).is_err(),
        "API v3 must be rejected when API_VERSION == 2"
    );
    host.install(&v2_manifest).unwrap();
    assert!(host.has_plugin("daozai.payday-compat"));
    assert!(!host.is_plugin_enabled("daozai.payday-compat"));

    host.enable("daozai.payday-compat", true).unwrap();
    assert!(host.is_plugin_enabled("daozai.payday-compat"));

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        host.tick_features(true, true, true, "2026-10-28");
        if host.has_card()
            && host
                .plugin_storage("daozai.payday-compat")
                .is_some_and(|v| v["lastDays"] == 58)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        host.plugin_storage("daozai.payday-compat").unwrap()["lastDays"],
        58
    );

    // Storage persists across LocalPlugins::open reload.
    drop(host);
    let mut reopened = LocalPlugins::open(local_dir.clone());
    assert_eq!(
        reopened.plugin_storage("daozai.payday-compat").unwrap()["lastDays"],
        58
    );

    // save_plugin_values triggers updated evaluation and persists new storage.
    let mut values = BTreeMap::new();
    values.insert("title".into(), "年终奖".into());
    values.insert("target".into(), "2026-11-07".into());
    reopened
        .save_plugin_values("daozai.payday-compat", values)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        reopened.tick_features(true, true, true, "2026-10-28");
        if reopened
            .plugin_storage("daozai.payday-compat")
            .is_some_and(|v| v["lastDays"] == 10 && v["title"] == "年终奖")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        reopened.plugin_storage("daozai.payday-compat").unwrap()["lastDays"],
        10
    );

    // Uninstall removes plugin cleanly.
    reopened.uninstall("daozai.payday-compat", false).unwrap();
    assert!(!reopened.has_plugin("daozai.payday-compat"));
    assert!(
        !local_dir.join("local-daozai.payday-compat.json").exists(),
        "uninstall(keep=false) should remove snapshot file"
    );

    // 2. Non-destructive %APPDATA%\Daozai\local-plugins discovery and import.
    let daozai_local = appdata_root.path().join("Daozai").join("local-plugins");
    assert_eq!(
        LocalPlugins::daozai_local_plugins_dir().as_deref(),
        Some(daozai_local.as_path())
    );
    let daozai_notes_manifest = write_package(
        &pkg_src.path().join("daozai-notes"),
        &json!({
            "id": "daozai.notes",
            "name": "便签",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 1,
            "runtime": "js",
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "status",
            "capabilities": ["status.page", "action", "storage", "island.pinned"],
            "dataVersion": 1,
            "permissions": {},
            "settings": []
        }),
        "main.js",
        r#"function refresh({ storage }) {
    return { status: { state: "idle", label: "便签就绪" }, pinned: { text: "便签", value: "0" }, storage };
}"#,
    );
    let daozai_skin_manifest = write_package(
        &pkg_src.path().join("celadon"),
        &json!({
            "id": "example.celadon-skin",
            "name": "青瓷",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 1,
            "runtime": "assets",
            "entry": "theme.json",
            "cover": "cover.png",
            "owner": "appearance",
            "capabilities": ["appearance.skin"],
            "dataVersion": 1,
            "permissions": {},
            "settings": []
        }),
        "theme.json",
        r##"{"base":"cream","colors":{"paper":"#EEF5EC","ink":"#233C2D","accent":"#327853"}}"##,
    );
    let mut daozai_host = LocalPlugins::open(daozai_local.clone());
    daozai_host.install(&daozai_notes_manifest).unwrap();
    daozai_host.enable("daozai.notes", true).unwrap();
    daozai_host.install(&daozai_skin_manifest).unwrap();
    daozai_host.enable("example.celadon-skin", true).unwrap();
    daozai_host
        .select_skin_asset(Some("example.celadon-skin"))
        .unwrap();
    fs::write(
        daozai_local.join("island-pinned.json"),
        json!(["daozai.notes"]).to_string(),
    )
    .unwrap();
    drop(daozai_host);

    let daozai_before = snapshot_tree(&daozai_local);
    let discovery = reopened
        .discover_daozai_plugins()
        .expect("APPDATA Daozai local-plugins should be discovered");
    assert!(discovery.plugin_ids.contains(&"daozai.notes".to_owned()));
    assert!(discovery.plugin_ids.contains(&"example.celadon-skin".to_owned()));
    assert!(discovery.has_pinned_order);
    assert!(discovery.has_appearance);

    let report = reopened.import_daozai_plugins().unwrap();
    assert_eq!(report.imported_plugins.len(), 2);
    assert!(report.imported_pinned_order);
    assert!(report.imported_appearance);
    assert!(reopened.has_plugin("daozai.notes"));
    assert!(reopened.is_plugin_enabled("daozai.notes"));
    assert_eq!(reopened.pinned_order(), &["daozai.notes".to_owned()]);
    assert_eq!(reopened.active_skin_info(), Some((Skin::Cream, true)));

    // Re-import skips existing without touching source.
    let second = reopened.import_daozai_plugins().unwrap();
    assert!(second.imported_plugins.is_empty());
    assert_eq!(second.skipped_existing.len(), 2);
    assert_eq!(
        snapshot_tree(&daozai_local),
        daozai_before,
        "Daozai local-plugins must remain 100% untouched"
    );
}

#[test]
fn status_plugin_maps_at_builtin_page_count_without_colliding_with_pages_10_to_15() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("status-page-auralsle");
    let pkg_src = TempDir::new("status-page-pkg");
    let _env = EnvGuard::set(&[("AURALSLE_DATA_DIR", Some(auralsle_root.path()))]);

    // Real v0.6.77 `example.printer-status` package.
    let printer_manifest = write_package(
        &pkg_src.path().join("printer-status"),
        &json!({
            "id": "example.printer-status",
            "name": "打印机状态（模拟）",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 1,
            "runtime": "js",
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "status",
            "capabilities": ["status.page", "timer", "storage"],
            "refreshSeconds": 60,
            "dataVersion": 1,
            "permissions": {},
            "settings": [],
            "statusLayout": {
                "components": [
                    {"type": "state"},
                    {"type": "progress", "variant": "bar"},
                    {"type": "metrics"},
                    {"type": "chart"},
                    {"type": "list"},
                    {"type": "text"},
                    {"type": "badge"},
                    {"type": "alert"}
                ],
                "style": {
                    "accent": "#5BADEF",
                    "density": "compact",
                    "emphasis": "strong",
                    "icon": "chart"
                }
            }
        }),
        "main.js",
        r#"function refresh({ storage }) {
    const step = ((storage?.step ?? -1) + 1) % 5;
    const progress = [18, 34, 53, 71, 90][step];
    const temperatures = [218, 219, 221, 220, 222, 220, 219, 221, 220];
    return {
        status: {
            state: "running",
            label: "正在打印 · 桌面理线夹",
            progress_pct: progress,
            metrics: [
                { label: "喷嘴", value: temperatures[step + 4] + " °C" },
                { label: "热床", value: "60 °C" }
            ],
            series: temperatures.slice(step, step + 5),
            items: [
                { label: "当前任务", detail: "桌面理线夹", state: "running" },
                { label: "下一任务", detail: "收纳盒", state: "paused" }
            ],
            note: "折线记录喷嘴温度。\n读数每分钟模拟刷新。",
            tags: ["PLA", "0.20 mm", "模拟数据"],
            alert: "耗材余量偏低"
        },
        storage: { step }
    };
}"#,
    );

    ai_cfg::update(|c| {
        c.weather_page_visible = true;
        c.translate_page_visible = true;
        c.clipboard_page_visible = true;
        c.device_page_visible = true;
        c.device_display_mode = 1;
        c.device_auto_hide_when_empty = false;
        c.brightness_page_visible = true;
        c.notebook_battery_page_visible = true;
        c.mod_weather_enabled = true;
        c.mod_translate_enabled = true;
        c.mod_clipboard_enabled = true;
        c.mod_bt_devices_enabled = true;
        c.mod_display_brightness_enabled = true;
        c.notebook_battery_enabled = true;
    });

    let mut h = AppHarness::new();
    h.app.settings.clipboard_history = true;
    h.app.settings.show_bluetooth = true;
    h.app.plugins_mut().install(&printer_manifest).unwrap();
    h.app
        .plugins_mut()
        .enable("example.printer-status", true)
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        h.app.plugins_mut().tick_features(true, true, true, "2026-10-28");
        h.app.sync_plugin_status_pages();
        if h.app
            .plugin_status_page_index("example.printer-status")
            .is_some()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    assert_eq!(BUILTIN_PAGE_COUNT, 16);
    assert_eq!(
        h.app.plugin_status_page_index("example.printer-status"),
        Some(BUILTIN_PAGE_COUNT),
        "status plugin must map to page >= BUILTIN_PAGE_COUNT (16)"
    );
    assert!(
        h.app
            .status_page_list()
            .iter()
            .any(|(id, _)| id == "example.printer-status")
    );

    // Built-in pages 10..=15 (Weather, Translate, Clipboard, Wireless, Brightness, Battery) must NOT collide.
    for builtin in 10..=BATTERY_PAGE {
        h.app.show_page(builtin);
        assert_eq!(h.app.page(), builtin);
        assert!(
            !h.app.is_plugin_status_page(),
            "built-in page {builtin} must not be treated as a plugin status page"
        );
    }

    // Open plugin status page at 16 and verify rendered status content.
    h.app.show_page(BUILTIN_PAGE_COUNT);
    assert_eq!(h.app.page(), BUILTIN_PAGE_COUNT);
    assert!(h.app.is_plugin_status_page());
    h.hover_expanded();
    let texts = h.texts();
    assert!(
        texts.iter().any(|t| t.contains("正在打印")),
        "expected printer status text on page 16, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("60 °C")),
        "expected printer metric on page 16, got {texts:?}"
    );
}

#[test]
fn codex_tasks_hook_capture_daozai_fallback_and_quota_read_for_quota_and_quota_brim() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("codex-quota-auralsle");
    let daozai_root = TempDir::new("codex-quota-daozai");
    let pkg_src = TempDir::new("codex-quota-pkg");
    let _env = EnvGuard::set(&[
        ("AURALSLE_DATA_DIR", Some(auralsle_root.path())),
        ("DAOZAI_DATA_DIR", Some(daozai_root.path())),
    ]);

    // Part A: codex-tasks read-only Daozai fallback + primary capture + plugin consumption.
    let expected_primary_hooks = auralsle_root.path().join("codex-task-hooks");
    assert_eq!(codex_tasks::directory(), expected_primary_hooks);
    let daozai_hooks = daozai_root.path().join("codex-task-hooks");
    assert_eq!(
        codex_tasks::daozai_directory().as_deref(),
        Some(daozai_hooks.as_path())
    );

    let thread_a = "019a8fce-443c-73ba-8dbc-8c76914dcbda";
    let thread_b = "019a8fce-443c-73ba-8dbc-8c76914dcbd0";
    codex_tasks::capture_hook_json_at(
        &daozai_hooks,
        serde_json::to_vec(&json!({
            "session_id": thread_a,
            "turn_id": "turn_1",
            "hook_event_name": "PermissionRequest",
            "prompt": "must-not-leak"
        }))
        .unwrap()
        .as_slice(),
    )
    .unwrap();
    let daozai_hooks_before = snapshot_tree(&daozai_hooks);

    let fallback_snap = serde_json::to_value(codex_tasks::snapshot()).unwrap();
    assert_eq!(fallback_snap["connected"], true);
    assert_eq!(fallback_snap["tasks"][0]["status"], "waitingApproval");
    assert!(
        !expected_primary_hooks.exists(),
        "fallback snapshot must not mutate primary AURALSLE_DATA_DIR/codex-task-hooks"
    );
    assert_eq!(snapshot_tree(&daozai_hooks), daozai_hooks_before);

    // Primary capture overrides fallback.
    codex_tasks::capture_hook_json_at(
        &expected_primary_hooks,
        serde_json::to_vec(&json!({
            "session_id": thread_b,
            "turn_id": "turn_2",
            "hook_event_name": "Stop"
        }))
        .unwrap()
        .as_slice(),
    )
    .unwrap();
    let primary_snap = serde_json::to_value(codex_tasks::snapshot()).unwrap();
    assert_eq!(primary_snap["connected"], true);
    assert_eq!(primary_snap["tasks"][0]["status"], "completed");

    // Part B: Pre-seed BOTH classic `quota` (`ai-quota.json` + `ai-quota-cache.json`)
    // and BrimDeck `quota_brim` (`quota-brim.json` + `quota-last-seen.json`).
    let now_secs = chrono::Utc::now().timestamp();
    fs::write(
        auralsle_root.path().join("ai-quota.json"),
        json!({
            "enabled": true,
            "compact": true,
            "selected": "classic-codex-1",
            "accounts": [{
                "id": "classic-codex-1",
                "provider": "Codex",
                "alias": "经典 Codex",
                "source": "classic-codex-1.json",
                "slot": null,
                "enabled": true,
                "pinned": true
            }]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        auralsle_root.path().join("ai-quota-cache.json"),
        json!({
            "classic-codex-1": {
                "provider": "Codex",
                "slot": null,
                "source": "classic-codex-1.json",
                "snapshot": {
                    "plan": "Pro",
                    "windows": [{
                        "label": "5 小时",
                        "seconds": 18000,
                        "remaining": 82.0,
                        "reset": now_secs + 3600,
                        "amount": null
                    }],
                    "extra": [],
                    "at": now_secs,
                    "relay": null,
                    "wallet": null,
                    "credits": null,
                    "kiro": null,
                    "antigravity": null
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let mut brim_entry = BrimEntry::new(BrimSource::GlmChina);
    brim_entry.id = "brim-glm-1".into();
    brim_entry.alias = "Brim GLM".into();
    let mut brim_cfg = BrimQuotaConfig::default();
    brim_cfg.selected = brim_entry.id.clone();
    brim_cfg.entries.push(brim_entry);
    brim_cfg.save_to_dir(auralsle_root.path()).unwrap();

    let mut m_gem = UsageMetric::percent("g5", "GLM · 5 小时", 25.0);
    m_gem.window = Some(300);
    m_gem.reset_at = Some(now_secs + 7200);
    let mut m_cla = UsageMetric::percent("c5", "GLM · 每周", 40.0);
    m_cla.window = Some(10080);
    let snap = ProviderSnapshot::from_result(
        "brim-glm-1",
        BrimSource::GlmChina,
        ProviderResult {
            plan: "Max".into(),
            metrics: vec![m_gem, m_cla],
            ..Default::default()
        },
        now_secs,
        true,
        false,
    );
    let mut last_seen = HashMap::new();
    last_seen.insert("brim-glm-1".to_owned(), snap);
    UsageLastSeen::save_to_path(
        &auralsle_root.path().join(UsageLastSeen::FILE_NAME),
        &last_seen,
        now_secs,
    )
    .unwrap();

    let mut h = AppHarness::new();

    // Install real v0.6.77 `example.codex-tasks` plugin.
    let codex_manifest = write_package(
        &pkg_src.path().join("codex-tasks"),
        &json!({
            "id": "example.codex-tasks",
            "name": "Codex 任务",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 1,
            "runtime": "js",
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "status",
            "capabilities": ["status.page", "codex.tasks", "action", "storage", "notice", "island.pinned", "timer"],
            "refreshSeconds": 60,
            "dataVersion": 1,
            "permissions": {},
            "settings": [],
            "statusLayout": {
                "components": [{"type": "state"}, {"type": "list"}, {"type": "text"}],
                "style": {"density": "compact", "icon": "clock"}
            }
        }),
        "main.js",
        r#"function refresh(input) {
    const snapshot = input.codexTasks;
    if (!snapshot?.connected) {
        return { status: { state: "offline", label: "暂无 Codex 状态" } };
    }
    const items = snapshot.tasks.map(t => ({ label: t.title, detail: t.status, state: "succeeded" }));
    return { status: { state: "succeeded", label: "Codex 已连接 " + items.length, items } };
}"#,
    );
    h.app.plugins_mut().install(&codex_manifest).unwrap();
    h.app
        .plugins_mut()
        .enable("example.codex-tasks", true)
        .unwrap();
    h.app
        .plugins_mut()
        .set_codex_tasks_grant("example.codex-tasks", true)
        .unwrap();

    // Install a `quota.read` plugin consuming both classic `quota` and `quota_brim`.
    let quota_reader_manifest = write_package(
        &pkg_src.path().join("quota-reader"),
        &json!({
            "id": "daozai.quota-reader",
            "name": "额度读取测试",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 2,
            "runtime": "js",
            "entry": "main.js",
            "cover": "cover.png",
            "owner": "status",
            "capabilities": ["status.page", "quota.read", "timer"],
            "refreshSeconds": 60,
            "dataVersion": 1,
            "permissions": {},
            "settings": [],
            "statusLayout": {
                "components": [{"type": "state"}, {"type": "text"}],
                "style": {"density": "compact"}
            }
        }),
        "main.js",
        r#"function refresh({ quotaAccounts }) {
    const list = Array.isArray(quotaAccounts) ? quotaAccounts : [];
    const providers = list.map(q => q.provider).join("+");
    return {
        status: {
            state: list.length ? "succeeded" : "idle",
            label: "已读来源 " + list.length,
            note: providers || "none"
        }
    };
}"#,
    );
    h.app.plugins_mut().install(&quota_reader_manifest).unwrap();
    h.app
        .plugins_mut()
        .enable("daozai.quota-reader", true)
        .unwrap();

    // Pump frames so `update_quota_shares` + `codex_tasks::Watcher` populate.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        h.frame(vec![], None);
        let ids = h.app.plugins().quota_share_ids();
        let codex_ok = h.app.plugins().codex_snapshot_json()["connected"] == true;
        if ids.iter().any(|id| id == "classic-codex-1")
            && ids.iter().any(|id| id == "brim-glm-1")
            && codex_ok
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    let share_ids = h.app.plugins().quota_share_ids();
    assert!(share_ids.contains(&"classic-codex-1".to_owned()));
    assert!(share_ids.contains(&"brim-glm-1".to_owned()));

    let classic_share = h
        .app
        .plugins()
        .quota_share_snapshot("classic-codex-1")
        .unwrap();
    assert_eq!(classic_share["provider"], "Codex");
    assert_eq!(classic_share["snapshot"]["windows"][0]["remaining"], 82.0);

    let brim_share = h.app.plugins().quota_share_snapshot("brim-glm-1").unwrap();
    assert_eq!(brim_share["provider"], "GLM");
    assert_eq!(brim_share["snapshot"]["windows"][0]["remaining"], 75.0);
    assert_eq!(brim_share["snapshot"]["windows"][1]["remaining"], 60.0);

    h.app
        .plugins_mut()
        .grant_quota_share("daozai.quota-reader", "classic-codex-1", true)
        .unwrap();
    h.app
        .plugins_mut()
        .grant_quota_share("daozai.quota-reader", "brim-glm-1", true)
        .unwrap();

    let quota_page = h
        .app
        .plugin_status_page_index("daozai.quota-reader")
        .unwrap();
    h.app.show_page(quota_page);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        h.hover_expanded();
        let texts = h.texts();
        if texts.iter().any(|t| t == "已读来源 2") {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let texts = h.texts();
    assert!(
        texts.iter().any(|t| t == "已读来源 2"),
        "quota.read plugin should receive both classic quota and quota_brim: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("Codex+GLM") || t.contains("GLM+Codex")),
        "expected both providers in quota.read output, got {texts:?}"
    );

    let codex_page = h
        .app
        .plugin_status_page_index("example.codex-tasks")
        .unwrap();
    h.app.show_page(codex_page);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        h.hover_expanded();
        let texts = h.texts();
        if texts.iter().any(|t| t.contains("Codex 已连接 1")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(
        h.texts().iter().any(|t| t.contains("Codex 已连接 1")),
        "codex-tasks plugin should render live hook snapshot"
    );
}

#[test]
fn plugin_notice_tcp_v1_roundtrip_and_non_destructive_daozai_import() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("notice-auralsle");
    let daozai_root = TempDir::new("notice-daozai");
    let _env = EnvGuard::set(&[
        ("AURALSLE_DATA_DIR", Some(auralsle_root.path())),
        ("DAOZAI_DATA_DIR", Some(daozai_root.path())),
    ]);

    let mut h = AppHarness::new();
    h.app.settings.notifications = true;
    h.app.settings.notification_preview = true;
    h.app.start_plugin_notices(&h.ctx);

    let src_id = "daozai.tcp-agent";
    h.app
        .authorize_plugin_notice_source(src_id, "TCP 测试代理")
        .unwrap();
    let cred_path = h.app.plugin_notice_connection_file(src_id).unwrap();
    assert!(cred_path.is_file(), "credential file must be written");
    let cred: Value = serde_json::from_slice(&fs::read(&cred_path).unwrap()).unwrap();
    assert_eq!(cred["version"], 1);
    assert_eq!(cred["host"], "127.0.0.1");
    assert_eq!(cred["source"], src_id);
    let port = cred["port"].as_u64().unwrap() as u16;
    assert!(port > 0);
    let token = cred["token"].as_str().unwrap().to_owned();
    assert!(!token.is_empty());

    // 1. status
    let resp = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({ "version": 1, "source": src_id, "token": token, "method": "status" }),
    );
    assert_eq!(resp, json!({ "ok": true, "preview": true }));

    // 2. notify
    let resp = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token, "method": "notify",
            "id": "n-1", "title": "构建完成", "markdown": "全部测试通过", "session": "sess-42"
        }),
    );
    assert_eq!(resp, json!({ "ok": true, "preview": true }));
    h.app.poll_plugin_notices();
    assert!(h.app.plugin_notice_unread_count() >= 1);

    // 3. status_update with approval interaction
    let resp = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token, "method": "status_update",
            "id": "st-1", "title": "等待批准", "markdown": "执行 cargo test",
            "session": "sess-42", "ttl_seconds": 30,
            "interaction": {
                "kind": "approval",
                "tool": "powershell",
                "cwd": "D:\\work",
                "operation": "cargo test",
                "reason": "运行集成测试"
            }
        }),
    );
    assert_eq!(resp, json!({ "ok": true, "preview": true }));
    h.app.poll_plugin_notices();
    let card_id = h
        .app
        .active_plugin_notice_card_id(src_id)
        .expect("status_update should publish live card id");

    // 4. poll_decision -> submit allow_once -> poll_decision returns allow_once
    let poll_none = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token,
            "method": "poll_decision", "id": "st-1"
        }),
    );
    assert_eq!(poll_none["ok"], true);
    assert_eq!(poll_none["decision"], Value::Null);

    assert!(
        h.app
            .submit_plugin_notice_decision_choice(src_id, &card_id, true)
    );
    let poll_allow = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token,
            "method": "poll_decision", "id": "st-1"
        }),
    );
    assert_eq!(poll_allow["ok"], true);
    assert_eq!(poll_allow["decision"]["decision"], "allow_once");

    // 5. request_plugin_notice_open -> poll_open -> ack_open
    h.app.request_plugin_notice_open(src_id, &card_id, "sess-42");
    let poll_open = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token, "method": "poll_open"
        }),
    );
    assert_eq!(poll_open["ok"], true);
    assert_eq!(poll_open["open"]["session"], "sess-42");
    let request_id = poll_open["open"]["request_id"].as_str().unwrap().to_owned();

    let ack = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({
            "version": 1, "source": src_id, "token": token,
            "method": "ack_open", "request_id": request_id, "opened": true
        }),
    );
    assert_eq!(ack, json!({ "ok": true, "preview": true }));
    h.app.poll_plugin_notices();

    // 6. Non-destructive Daozai plugin-notices/sources.json import mints fresh AuraIsle tokens.
    let daozai_notices = daozai_root.path().join("plugin-notices");
    fs::create_dir_all(&daozai_notices).unwrap();
    fs::write(
        daozai_notices.join("sources.json"),
        json!([{"id": "daozai.imported-agent", "name": "岛仔外部代理"}]).to_string(),
    )
    .unwrap();
    fs::write(
        daozai_notices.join("daozai.imported-agent.json"),
        json!({
            "version": 1, "host": "127.0.0.1", "port": 19999,
            "source": "daozai.imported-agent", "token": "daozai-secret-token"
        })
        .to_string(),
    )
    .unwrap();
    let daozai_notices_before = snapshot_tree(&daozai_notices);

    let imported = h
        .app
        .import_daozai_notice_sources_from(&daozai_notices)
        .unwrap();
    assert_eq!(
        imported,
        vec![("daozai.imported-agent".into(), "岛仔外部代理".into())]
    );
    let imported_cred_path = h
        .app
        .plugin_notice_connection_file("daozai.imported-agent")
        .unwrap();
    let imported_cred: Value =
        serde_json::from_slice(&fs::read(&imported_cred_path).unwrap()).unwrap();
    assert_eq!(imported_cred["port"], port);
    assert_ne!(imported_cred["token"], "daozai-secret-token");
    assert_eq!(
        snapshot_tree(&daozai_notices),
        daozai_notices_before,
        "Daozai plugin-notices directory must never be modified"
    );

    // 7. revoke removes credential file and rejects old token.
    h.app.revoke_plugin_notice_source(src_id).unwrap();
    assert!(!cred_path.exists());
    let rejected = tcp_roundtrip(
        "127.0.0.1",
        port,
        &json!({ "version": 1, "source": src_id, "token": token, "method": "status" }),
    );
    assert_eq!(rejected["ok"], false);
    assert_eq!(rejected["error"], "unauthorized");
}

#[test]
fn classic_skin_pack_sets_opaque_paper_and_light_top_drawer_contrast() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("classic-skin-auralsle");
    let pkg_src = TempDir::new("classic-skin-pkg");
    let _env = EnvGuard::set(&[("AURALSLE_DATA_DIR", Some(auralsle_root.path()))]);

    let classic_manifest = write_package(
        &pkg_src.path().join("classic-skin"),
        &json!({
            "id": "example.classic-skin",
            "name": "宣纸经典",
            "author": "岛仔",
            "version": "1.0.0",
            "api": 1,
            "runtime": "assets",
            "entry": "theme.json",
            "cover": "cover.png",
            "owner": "appearance",
            "capabilities": ["appearance.skin"],
            "dataVersion": 1,
            "permissions": {},
            "settings": []
        }),
        "theme.json",
        r##"{
  "base": "classic",
  "colors": {
    "paper": "#F5F2EA",
    "ink": "#22252A",
    "accent": "#327853"
  }
}"##,
    );

    let mut h = AppHarness::new();
    h.app.settings.skin = Skin::Fluid;
    h.app.plugins_mut().install(&classic_manifest).unwrap();
    h.app
        .plugins_mut()
        .enable("example.classic-skin", true)
        .unwrap();
    h.app
        .plugins_mut()
        .select_skin_asset(Some("example.classic-skin"))
        .unwrap();

    assert_eq!(
        h.app.plugins().active_skin_info(),
        Some((Skin::Fluid, true)),
        "SkinBase::Classic must map to (Skin::Fluid, opaque_paper = true)"
    );

    let bg = h.app.top_drawer_panel_bg();
    let fg = h.app.top_drawer_text_active();
    let [ur, ug, ub, ua] = bg.to_srgba_unmultiplied();
    assert!(
        luma(bg) >= 140.0
            && (i16::from(ur) - 0xF5).abs() <= 2
            && (i16::from(ug) - 0xF2).abs() <= 2
            && (i16::from(ub) - 0xEA).abs() <= 2
            && ua > 0,
        "Classic skin pack must produce light opaque paper drawer background, got {bg:?} (unmultiplied: [{ur}, {ug}, {ub}, {ua}])"
    );
    assert!(
        luma(fg) < 100.0 && (luma(bg) - luma(fg)) > 120.0,
        "Classic skin pack must preserve dark active text contrast on light paper: bg={bg:?}, fg={fg:?}"
    );
}

#[test]
fn runtime_r2_r3_ui_contracts_when_not_cfg_test() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let auralsle_root = TempDir::new("runtime-r2-r3");
    let _env = EnvGuard::set(&[("AURALSLE_DATA_DIR", Some(auralsle_root.path()))]);

    // R2: Skin::Fluid default & Classic/GlowGlass/Acrylic absent & fallback to Fluid.
    assert_eq!(Skin::default(), Skin::Fluid);
    assert_eq!(
        Skin::UI_SKINS,
        [Skin::GlassDark, Skin::Fluid, Skin::LiquidGlass]
    );
    for legacy in ["classic", "cream", "glass_light", "glow_glass", "lumen", "acrylic", "unknown"] {
        assert_eq!(Skin::parse(legacy), Skin::Fluid, "{legacy} must fall back to Skin::Fluid");
    }

    ai_cfg::update(|c| {
        c.nav_bar_style = 3;
        c.mod_mail_enabled = true;
        c.ai_island_scheme = 2;
        c.mod_ai_quota_enabled = true;
        c.mod_ai_status_enabled = true;
    });
    assert!(ai_cfg::get().bottom_tabs_active());

    let mut h = AppHarness::new();
    h.app.settings.visible_pages.fill(true);

    // R2: island_open_mode = 0 (点击展开) ignores hover and opens on click; mode = 1 opens on hover.
    let bar_center = Pos2::new(WIN_W * 0.5, 14.0);
    h.app.settings.island_open_mode = 0;
    for _ in 0..45 {
        h.frame(vec![egui::Event::PointerMoved(bar_center)], Some(bar_center));
    }
    assert!(!h.app.open, "点击展开模式下悬停不得展开主岛");
    h.frame(
        vec![
            egui::Event::PointerMoved(bar_center),
            egui::Event::PointerButton {
                pos: bar_center,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
        Some(bar_center),
    );
    h.frame(
        vec![egui::Event::PointerButton {
            pos: bar_center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
        Some(bar_center),
    );
    for _ in 0..20 {
        h.frame(vec![], Some(bar_center));
    }
    assert!(h.app.open, "点击展开模式下单击应展开主岛");

    let mut h_hover = AppHarness::new();
    h_hover.app.settings.island_open_mode = 1;
    for _ in 0..45 {
        h_hover.frame(vec![egui::Event::PointerMoved(bar_center)], Some(bar_center));
    }
    assert!(h_hover.app.open, "悬停展开模式下悬停应展开主岛");

    // R2: Notification page centered title "通知" + filter bar ["全部", "应用", "Agent", "邮箱"].
    h.app.show_page(MAIL_PAGE);
    h.hover_expanded();
    let mail_texts = h.texts();
    assert!(
        mail_texts.iter().any(|t| t == "通知"),
        "MAIL_PAGE runtime title must be 通知, got {mail_texts:?}"
    );
    for tab in ["全部", "应用", "Agent", "邮箱"] {
        assert!(
            mail_texts.iter().any(|t| t == tab),
            "notification filter bar missing {tab}: {mail_texts:?}"
        );
    }

    // R2: Expanded bottom tab bar renders tab slots and replaces native page dots.
    assert!(
        (0..20isize).any(|slot| {
            h.ctx
                .read_response(egui::Id::new(("card", true, ("bottom-tab-slot", slot))))
                .is_some()
        }),
        "bottom tab bar should register bottom-tab-slot controls"
    );
    assert!(
        (0..16usize).all(|p| {
            h.ctx
                .read_response(egui::Id::new(("card", true, ("dot", p))))
                .is_none()
        }),
        "bottom tab bar active should suppress native page dots"
    );

    // R2: Settings expand-mode copy "点击展开" / "悬停展开".
    h.app.open_settings_category(0);
    h.ctx.set_embed_viewports(false);
    let captured = std::sync::Arc::new(Mutex::new(None));
    let capture = captured.clone();
    let child_events = std::sync::Arc::new(Mutex::new(Vec::<egui::Event>::new()));
    let events_ref = child_events.clone();
    let child_time = std::sync::Arc::new(Mutex::new(h.t));
    let time_ref = child_time.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let evs = std::mem::take(&mut *events_ref.lock().unwrap());
        let t = *time_ref.lock().unwrap();
        let raw = egui::RawInput {
            viewport_id: id,
            time: Some(t),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 760.0))),
            events: evs,
            viewports: [(
                id,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(1.0),
                    ..Default::default()
                },
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
    });
    let mut step_settings = |events: Vec<egui::Event>| {
        h.t += 1.0 / 60.0;
        *child_time.lock().unwrap() = h.t;
        *child_events.lock().unwrap() = events;
        let _ = h.ctx.run(
            egui::RawInput {
                time: Some(h.t),
                ..Default::default()
            },
            |ctx| h.app.settings_ui(ctx, false),
        );
        captured.lock().unwrap().take().unwrap()
    };
    let first_settings_out = step_settings(vec![]);
    let clock_tab_pos = first_settings_out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "时钟与极简" => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("settings general tab should display 时钟与极简 subtab");
    for pressed in [true, false] {
        let _ = step_settings(vec![
            egui::Event::PointerMoved(clock_tab_pos),
            egui::Event::PointerButton {
                pos: clock_tab_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
    let settings_out = step_settings(vec![]);
    let settings_texts: Vec<_> = settings_out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert!(
        settings_texts.iter().any(|t| t == "点击展开")
            && settings_texts.iter().any(|t| t == "悬停展开"),
        "settings general tab should expose 点击展开 / 悬停展开: {settings_texts:?}"
    );

    // R3: Split AI island on QUOTA_PAGE when ai_island_scheme == 2.
    h.app.show_page(QUOTA_PAGE);
    h.hover_expanded();
    let split_texts = h.texts();
    assert!(
        split_texts.iter().any(|t| t == "简略") || split_texts.iter().any(|t| t == "详细"),
        "split AI island should render detail/compact toggle: {split_texts:?}"
    );
    assert!(
        h.ctx
            .read_response(egui::Id::new("brim-ai-split-divider"))
            .is_some(),
        "split AI island should register adjustable divider"
    );
}
