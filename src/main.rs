#![cfg_attr(windows, windows_subsystem = "windows")]
//! Windows 外壳：无边框透明窗口 + 托盘 + 系统数据，界面全部交给 `auralsle::app::App`。

use eframe::egui::{self, Color32, Pos2};
use auralsle::app::{self, App, Cmd, Env, Options};
use auralsle::smtc;
#[cfg(windows)]
use auralsle::messenger::{self,OpenError,TaskbarEvent};
use auralsle::poll_clock::PollClock;
use std::time::{Duration, Instant};

mod diagnostics;
use auralsle::graphics;

struct Shell {
    app: App,
    t0: Instant,
    interaction_interval: Duration,
    #[cfg(windows)]
    frame_at: Instant,
    #[cfg(windows)]
    readback_at: Option<Instant>,
    media: smtc::Shared,
    seek_rx: Option<(&'static str,std::sync::mpsc::Receiver<bool>)>,
    media_control:Option<smtc::ControlWorker>,
    music_volume_rx:Option<(String,std::sync::mpsc::Receiver<bool>)>,
    _resource_monitor:Option<auralsle::resources::Monitor>,
    resource_at:PollClock,
    guard_notified:bool,
    /// 兼容渲染（DX12）的显卡检查：岛换到别的显卡驱动的屏幕时重启灵屿。
    #[cfg(windows)]
    renderer_watch: RendererWatch,
    media_enabled: smtc::Poller,
    /// 刚点过播放控制或音量时，短时间内按最快频率采样，让按钮状态及时回显。
    media_fast_until: Option<Instant>,
    placed: bool,
    placement_at: PollClock,
    placement_scale: f32,
    /// 上次定位时的目标屏幕与水平位置；变化后立即重新定位，不等下一次轮询。
    placement_key: (String, i32, auralsle::model::Dock, bool, (i32, i32), Option<(i32, i32)>),
    placed_bounds: Option<auralsle::display_layout::Bounds>,
    oled_shift: (i32, i32),
    win_x: f32,
    sys: (Option<u8>, bool, PollClock),
    #[cfg(windows)]
    system_state: auralsle::system::Snapshot,
    #[cfg(windows)]
    system_ready: bool,
    #[cfg(windows)]
    system_rx: std::sync::mpsc::Receiver<auralsle::system::Observation>,
    fullscreen: Vec<auralsle::display_layout::Bounds>,
    #[cfg(windows)]
    primary_window: Option<isize>,
    #[cfg(windows)]
    fs_stable_on: bool,
    #[cfg(windows)]
    fs_pending_since: Option<(bool, Instant)>,
    input_state:auralsle::input::Monitor,
    #[cfg(windows)]
    input_keys:Option<auralsle::input::Shortcuts>,
    #[cfg(windows)]
    incoming: Option<auralsle::system::Notifications>,
    #[cfg(windows)]
    messengers:messenger::Runtime,
    #[cfg(windows)]
    unread_at:PollClock,
    #[cfg(windows)]
    opening_messenger:Option<(app::Unread,Instant)>,
    /// 后台线程正在唤起消息客户端。
    #[cfg(windows)]
    tray_opening:Option<(app::Unread,std::sync::mpsc::Receiver<Result<messenger::Target,OpenError>>)>,
    #[cfg(windows)]
    hidden: bool,
    /// 从全屏隐藏恢复或隐藏退场时的平滑揭示进度（0=完全收隐，1=完全显示）。
    #[cfg(windows)]
    reveal: f32,
    /// 毛玻璃皮肤的背景亮度采样（仅毛玻璃皮肤运行）。
    #[cfg(windows)]
    backdrop: Option<auralsle::backdrop::Sampler>,
    #[cfg(windows)]
    native: Option<auralsle::native::Window>,
    #[cfg(windows)]
    drop_helper: Option<auralsle::drop_helper::DropHelperClient>,
    #[cfg(windows)]
    tray: Option<auralsle::tray::Tray>,
    #[cfg(windows)]
    autostart: (auralsle::model::AutostartState, PollClock),
    /// v0.5.4：蓝牙音频设备（后台线程推送）与音量回声的静默窗口。
    #[cfg(windows)]
    bt_rx: Option<auralsle::bt::Service>,
    bt: Vec<auralsle::bt::Device>,
    bt_ready: bool,
    #[cfg(windows)]
    receivers: Vec<auralsle::bt::Device>,
    volume_quiet: PollClock,
    /// v0.5.5：邮件收信服务（工作线程），以及上次同步给它的账号/开关快照。
    /// 邮箱模块开启时才存在；关闭后收信与整理线程随之退出。
    mail: Option<auralsle::mail::Service>,
    mail_sig: Option<(bool, u32, Vec<auralsle::mail::Account>)>,
    /// v0.5.6：日程（CalDAV）服务与上次下发的配置。
    /// 日程模块开启时才存在。
    cal: Option<auralsle::calendar::Service>,
    cal_sig: Option<(Vec<auralsle::calendar::Config>, bool)>,
    /// 置物架模块开启且记录剪贴板时才监听系统剪贴板。
    clipboard_watch: Option<auralsle::clipboard::Watcher>,
    quota: auralsle::quota::Service,
    quota_sig: Option<(bool,Vec<auralsle::quota::Account>)>,
    quota_at: PollClock,
    #[cfg(windows)]
    oppo_notify: Option<(auralsle::oppo_notify::MirrorHandle, std::sync::mpsc::Receiver<auralsle::oppo_notify::MirrorEvent>)>,
    #[cfg(windows)]
    oppo_notify_sig: Option<(bool, bool)>,
    #[cfg(windows)]
    material: Option<auralsle::material::Runtime>,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_debug: bool,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_requested_id: Option<String>,
    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    material_source: Option<String>,
    #[cfg(windows)]
    material_failed: bool,
    #[cfg(windows)]
    material_retry_at: Option<Instant>,
    #[cfg(windows)]
    wgpu_rs: Option<eframe::egui_wgpu::RenderState>,
    #[cfg(windows)]
    gl_ctx: Option<std::sync::Arc<eframe::glow::Context>>,
}

const MODULE_OFF:&str="该功能已在「页面管理」中关闭";

impl Shell {
    /// 按模块开关启停后台服务：关闭的模块不保留任何线程，重新开启时从头对齐配置。
    fn reconcile_modules(&mut self,ctx:&egui::Context){
        let mcfg = auralsle::auralsle_ai_status::config::get();
        let mail_on=self.app.module_on(app::MAIL_PAGE);
        if mail_on!=self.mail.is_some() {self.mail=mail_on.then(auralsle::mail::Service::start);self.mail_sig=None;}
        if !mail_on {
            self.app.clear_mail_cache();
        }
        let cal_on=self.app.module_on(app::CALENDAR_PAGE);
        if cal_on!=self.cal.is_some() {self.cal=cal_on.then(auralsle::calendar::Service::start);self.cal_sig=None;}
        let clipboard_on=self.app.clipboard_active();
        if clipboard_on!=self.clipboard_watch.is_some() {
            self.clipboard_watch=if clipboard_on {let ctx=ctx.clone();auralsle::clipboard::watch(self.app.clipboard.clone(),move||ctx.request_repaint())}else{None};
        }
        if !mcfg.mod_music_enabled {
            self.app.clear_music_artwork();
        }
        if !mcfg.mod_weather_enabled {
            self.app.clear_weather_snapshot();
        }
        auralsle::monitors::set_module_enabled(mcfg.mod_display_brightness_enabled);
    }

    #[cfg(windows)]
    fn confirm_messenger_open(&mut self,unread:app::Unread)->bool{
        if app::Messenger::OFFICE.contains(&unread.source)
            && unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize}!=unread.window{return false;}
        let foreground=self.messengers.foreground(&[unread.source]);
        if !self.app.confirm_messenger_open(unread,foreground){return false;}
        messenger::windows::trace(format!("唤起 {} 账号 {}：已在前台",unread.source.name(),unread.pid));
        self.messengers.viewed_client(unread.source,unread.pid);
        true
    }

    #[cfg(windows)]
    fn clear_exited_messengers(&mut self,ctx:&egui::Context){
        // 手机镜像未读（pid == 0 且带 OPPO 镜像标记）不依赖电脑端本地 QQ/微信进程，
        // 避免电脑未运行 QQ/微信时被当成「已退出」在同一帧立刻清除悬浮球与通知。
        let local_unreads: Vec<app::Unread> = self
            .app
            .pending_messengers
            .iter()
            .copied()
            .filter(|u| !(u.pid == 0 && self.app.has_oppo_messenger(u.source)))
            .collect();
        for unread in self.messengers.exited(&local_unreads){
            messenger::windows::trace(format!("清除已退出的{}提醒 账号 {}",unread.source.name(),unread.pid));
            if self.tray_opening.as_ref().is_some_and(|(target,_)|*target==unread) || self.opening_messenger.is_some_and(|(target,_)|target==unread){
                self.app.messenger_unavailable(format!("{} 账号已退出",unread.source.name()));
            }
            self.app.discard_unread(unread);
            ctx.request_repaint();
        }
        self.unread_at=PollClock::now();
    }

    #[cfg(windows)]
    fn restore_capture_preference(app: &mut App, window: Option<&mut auralsle::native::Window>) {
        #[cfg(feature = "sdk-material")]
        {
            app.material_capture_forced = false;
        }
        if let Some(window) = window {
            window.restore_capture_exclusion(app.settings.exclude_from_capture);
            app.capture_exclusion_error = window.take_capture_exclusion_error();
        }
    }

    /// 先拉起新进程（它会等本进程退出），再像托盘「退出」一样摘图标后结束。拉起失败时返回 false。
    fn restart_app(&mut self) -> bool {
        let args: &[&str] = if profiling_island() { &["--sdk-profile-island"] } else { &[] };
        auralsle::resources::allow_root_exit();
        if !diagnostics::spawn_replacement_with_args(args) { return false; }
        self.app.save_window_before_exit();
        #[cfg(windows)] if let Some(tray) = &self.tray { tray.exit_process(); }
        std::process::exit(0);
    }

    #[cfg(windows)]
    fn reconcile_material(&mut self, ctx: &egui::Context) {
        if material_falling_back() {
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            if self.app.material_spec().is_some() {
                let _ = self.app.deactivate_material();
            }
            self.material_failed = true;
            return;
        }
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        if self.material_debug {
            if let Some(mat) = &mut self.material {
                let active = self.placed && !self.hidden && !auralsle::system::screen_locked();
                if !active {
                    mat.suspend();
                }
            }
            return;
        }
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        {
            let spec = self.app.material_spec().map(|s| (
                s.id.to_owned(),
                s.source.to_owned(),
                auralsle::material::Options::from(&s),
            ));
            let spec_id = spec.as_ref().map(|(id, _, _)| id.as_str());
            if spec_id != self.material_requested_id.as_deref() {
                let switching = self.material_requested_id.is_some() || spec_id.is_some();
                self.material_requested_id = spec_id.map(str::to_owned);
                if switching {
                    self.material_failed = false;
                }
            }
            if let Some((spec_id, spec_source, opts)) = spec {
                if self.app.material_active_id.as_deref() != Some(spec_id.as_str()) {
                    if let Some(mut old) = self.material.take() {
                        if let Some(gl) = &self.gl_ctx {
                            old.destroy_gl(gl);
                        }
                    }
                    self.app.material_appearance = Default::default();
                }
                if self.material_failed {
                    return;
                }
                if self.app.material_active_id.as_deref() == Some(spec_id.as_str())
                    && self.material_source.as_deref() == Some(spec_source.as_str())
                {
                    if let Some(mat) = &mut self.material {
                        mat.set_options(opts);
                        let active = self.placed && !self.hidden && !auralsle::system::screen_locked();
                        if !active {
                            mat.suspend();
                        }
                        if let Some(native) = &mut self.native {
                            native.set_material_blur_suppressed(true);
                        }
                        return;
                    }
                }
                if self.wgpu_rs.is_none() {
                    let gpu_mode = auralsle::auralsle_ai_status::config::get().gpu_backend;
                    let env_forced_gl = std::env::var("AURALSLE_RENDERER").is_ok_and(|v| {
                        matches!(v.trim().to_ascii_lowercase().as_str(), "glow" | "opengl" | "gl")
                    });
                    if gpu_mode != 2 && !env_forced_gl && !material_falling_back() {
                        auralsle::resources::allow_root_exit();
                        if diagnostics::spawn_replacement() {
                            self.app.save_window_before_exit();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            return;
                        }
                    }
                }
                match auralsle::material::Runtime::load_plugin(
                    self.wgpu_rs.as_ref(),
                    &spec_source,
                    opts,
                    auralsle::graphics::wgpu_msaa_samples(),
                ) {
                    Ok(rt) => {
                        self.material_source = Some(spec_source);
                        self.app.material_active_id = Some(spec_id);
                        self.app.material_capture_forced = true;
                        self.material = Some(rt);
                        if let Some(native) = &mut self.native {
                            native.set_material_blur_suppressed(true);
                        }
                    }
                    Err(err) => {
                        self.material = None;
                        self.app.material_active_id = None;
                        self.material_source = None;
                        self.material_failed = true;
                        self.material_retry_at = Some(Instant::now() + Duration::from_secs(8));
                        Self::restore_capture_preference(&mut self.app, self.native.as_mut());
                        if let Some(native) = &mut self.native {
                            native.set_material_blur_suppressed(false);
                        }
                        auralsle::material::Runtime::report_failure(&err);
                        let _ = self.app.deactivate_material();
                        self.app.alert("材质加载失败", err, 0, false);
                    }
                }
                return;
            }
            if self.app.material_active_id.take().is_some() {
                if let Some(mut mat) = self.material.take() {
                    if let Some(gl) = &self.gl_ctx {
                        mat.destroy_gl(gl);
                    }
                }
                self.material_source = None;
                self.material_failed = false;
                self.material_retry_at = None;
                self.app.material_appearance = Default::default();
                Self::restore_capture_preference(&mut self.app, self.native.as_mut());
                if let Some(native) = &mut self.native {
                    native.set_material_blur_suppressed(false);
                }
                ctx.request_repaint();
            }
        }
        // Built-in Liquid Glass (when no plugin material is active).
        let lg_selected = self.app.settings.skin == auralsle::model::Skin::LiquidGlass;
        if lg_selected {
            if self.material_failed {
                if self.material_retry_at.is_some_and(|at| Instant::now() >= at) {
                    self.material_failed = false;
                    self.material_retry_at = None;
                }
            }
            let mcfg_lg = auralsle::auralsle_ai_status::config::get();
            let opts = auralsle::material::Options {
                controls: true,
                stiffness: 1.0,
                damping: 0.5,
                params: mcfg_lg.liquid_glass_params(),
                shadow: Some(1.0),
                glass_foreground: true,
            };
            if self.material.is_none() && !self.material_failed {
                match auralsle::material::Runtime::new_liquid_glass(
                    self.wgpu_rs.as_ref(),
                    self.gl_ctx.as_ref(),
                    opts.clone(),
                    auralsle::graphics::wgpu_msaa_samples(),
                ) {
                    Ok(rt) => {
                        self.material = Some(rt);
                        self.material_retry_at = None;
                    }
                    Err(e) => {
                        auralsle::material::Runtime::report_failure(&e);
                        self.material_failed = true;
                        self.material_retry_at = Some(Instant::now() + Duration::from_secs(8));
                        if let Some(native) = &mut self.native {
                            native.restore_capture_exclusion(self.app.settings.exclude_from_capture);
                            native.set_material_blur_suppressed(false);
                        }
                    }
                }
            }
            if let Some(mat) = &mut self.material {
                mat.set_options(opts);
                let active = self.placed && !self.hidden && !auralsle::system::screen_locked();
                if !active {
                    mat.suspend();
                }
                if let Some(native) = &mut self.native {
                    native.set_material_blur_suppressed(true);
                }
            }
        } else if self.material.is_some() || self.material_failed {
            if let Some(mut mat) = self.material.take() {
                if let Some(gl) = &self.gl_ctx {
                    mat.destroy_gl(gl);
                }
            }
            self.material_failed = false;
            self.material_retry_at = None;
            self.app.material_appearance = Default::default();
            if let Some(native) = &mut self.native {
                native.restore_capture_exclusion(self.app.settings.exclude_from_capture);
                native.set_material_blur_suppressed(false);
            }
            ctx.request_repaint();
        }
    }

    #[cfg(windows)]
    fn sync_capture_exclusion(app: &mut App, window: Option<&mut auralsle::native::Window>) -> bool {
        #[cfg(feature = "sdk-material")]
        if app.material_capture_forced {
            app.capture_exclusion_request = None;
            return false;
        }
        let was_enabled = app.settings.exclude_from_capture;
        let requested = app.capture_exclusion_request.take();
        let desired = requested.unwrap_or(was_enabled);
        let error = match window {
            Some(window) => window.take_capture_exclusion_error().or_else(|| {
                requested.and_then(|enabled| {
                    window.set_capture_exclusion(enabled);
                    window.take_capture_exclusion_error()
                })
            }),
            None => desired.then(|| "当前窗口无法应用截图和录屏隐藏。".into()),
        };
        let applied = desired && error.is_none();
        if was_enabled != applied {
            app.settings.exclude_from_capture = applied;
            app.settings.save();
        }
        let failed = error.is_some();
        if failed {
            if was_enabled && !app.settings_open {
                app.say("截图和录屏隐藏未生效");
            }
            app.capture_exclusion_error = error;
        }
        requested.is_some() || failed
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        diagnostics::graphics(cc);
        auralsle::graphics::record_active_renderer(cc);
        let running_compat = cc
            .wgpu_render_state
            .as_ref()
            .is_some_and(|w| w.adapter.get_info().backend == eframe::wgpu::Backend::Dx12);
        diagnostics::startup("加载本地配置");
        let oppo_installed = auralsle::oppo_bridge::sync_config_for_install_state();
        let boot_mcfg = auralsle::auralsle_ai_status::config::get();
        auralsle::monitors::set_module_enabled(boot_mcfg.mod_display_brightness_enabled);
        auralsle::monitors::start();
        let mut app = App::new(&cc.egui_ctx, Options::default());
        app.render_compat_running=running_compat;
        let boot_suppress = oppo_installed
            && app.settings.notifications
            && boot_mcfg.mod_oppo_connect_enabled
            && boot_mcfg.oppo_notify_mirror_enabled
            && boot_mcfg.oppo_suppress_native;
        auralsle::oppo_notify::restore_crash_leftover_if_needed(boot_suppress);
        auralsle::oppo_notify::set_suppress_active(boot_suppress);
        #[cfg(feature="record")] let quota_demo=std::env::var("AURALSLE_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        diagnostics::startup("初始化额度配置");
        if !quota_demo{app.quota_initialize();}
        diagnostics::startup("启动剪贴板记录");
        if std::env::args().any(|arg|arg=="--settings"){app.open_settings();}
        if std::env::args().any(|arg|arg=="--calendar"){app.open_calendar(None);}
        #[cfg(feature="record")]
        if std::env::var("AURALSLE_MAIL_DEMO").is_ok(){app.mail_demo();}
        #[cfg(feature="record")]
        if std::env::var("AURALSLE_CAL_DEMO").is_ok(){app.calendar_demo();}
        #[cfg(feature="record")]
        if let Ok(mode)=std::env::var("AURALSLE_QUOTA_DEMO"){app.quota_demo(&mode);}
        diagnostics::startup("初始化媒体和托盘");
        let media = smtc::shared();
        let media_enabled=smtc::spawn_poller(media.clone(),cc.egui_ctx.clone());
        media_enabled.store(boot_mcfg.mod_music_enabled && app.settings.visible_pages[0],std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        let drop_helper = auralsle::drop_helper::DropHelperClient::start_if_needed(cc.egui_ctx.clone());
        #[cfg(windows)]
        let tray = app.start_tray(auralsle::tray::State {
            pet: app.settings.pet,
            minimal: app.settings.minimal,
        });
        diagnostics::startup("初始化通知监听");
        #[cfg(windows)]
        app.start_plugin_notices(&cc.egui_ctx);
        #[cfg(windows)]
        let incoming=if app.settings.read_notifications || app.settings.wechat_notifications || (!cfg!(test) && boot_mcfg.pc_qq_notifications) || (oppo_installed && boot_mcfg.mod_oppo_connect_enabled && !boot_mcfg.oppo_notify_mirror_enabled && boot_mcfg.oppo_wechat_dedup) {match auralsle::system::connect_with_settings(cc.egui_ctx.clone(),&app.settings){Ok(rx)=>Some(rx),Err(e)=>{app.listener_status=format!("Windows 无法读取通知：{}",e.code());None}}}else{None};
        // 音频、网络与输入法查询由后台完成，避免首帧等待系统服务。
        diagnostics::startup("创建后台采样与窗口");
        let initial_input=None;
        #[cfg(windows)] let system_state=auralsle::system::Snapshot::default();
        #[cfg(windows)] let system_rx=auralsle::system::observe(cc.egui_ctx.clone(),system_state.clone(),initial_input);
        #[cfg(windows)] {
            let fs_wake_ctx = cc.egui_ctx.clone();
            auralsle::system::start_fullscreen_event_hook(move || fs_wake_ctx.request_repaint());
        }
        // 岛体大小只作用于主窗口，在首帧之前生效，避免启动时先按 100% 闪一下。
        #[cfg(windows)] eframe::set_root_viewport_scale(app.settings.island_scale());
        #[cfg(windows)]
        let native = {
            let mut window = auralsle::native::Window::new(cc);
            if app.settings.exclude_from_capture {
                app.capture_exclusion_request = Some(true);
            }
            Self::sync_capture_exclusion(&mut app, window.as_mut());
            window
        };
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        let material_debug = auralsle::material::debug_requested() && !material_falling_back();
        #[cfg(windows)]
        let falling_back = material_falling_back();
        #[cfg(windows)]
        if falling_back {
            #[cfg(feature = "sdk-js")]
            let _ = app.deactivate_material();
            app.say("材质加载失败，已恢复普通绘制");
        }
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        let material = if material_debug {
            cc.wgpu_render_state.as_ref().and_then(|rs| {
                match auralsle::material::Runtime::debug(rs, auralsle::graphics::wgpu_msaa_samples()) {
                    Ok(rt) => Some(rt),
                    Err(e) => {
                        auralsle::material::Runtime::report_failure(&e);
                        app.alert("调试材质加载失败", e, 0, false);
                        None
                    }
                }
            })
        } else {
            None
        };
        #[cfg(all(windows, not(all(feature = "sdk-js", feature = "sdk-material"))))]
        let material = None;
        #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
        let material_requested_id = app.material_spec().map(|spec| spec.id.to_owned());
        Self {
            app,
            t0: Instant::now(),
            interaction_interval: auralsle::display_layout::DEFAULT_INTERACTION_INTERVAL,
            #[cfg(windows)]
            frame_at: Instant::now(),
            #[cfg(windows)]
            readback_at: None,
            media,
            seek_rx: None,
            media_control:None,
            music_volume_rx:None,
            _resource_monitor:auralsle::resources::Monitor::start(auralsle::model::config_dir().join("diagnostics")),
            resource_at:PollClock::default(),
            guard_notified:false,
            #[cfg(windows)]
            renderer_watch: RendererWatch::new(),
            media_enabled,
            media_fast_until: None,
            placed: false,
            placement_at: PollClock::default(),
            placement_scale: 0.0,
            placement_key: (String::new(), 0, auralsle::model::Dock::Top, true, (0, 0), None),
            placed_bounds: None,
            oled_shift: (0, 0),
            win_x: 0.0,
            sys: (None, false, PollClock::default()),
            #[cfg(windows)]
            system_state,
            #[cfg(windows)] system_ready:false,
            #[cfg(windows)] system_rx,
            fullscreen:Vec::new(),
            #[cfg(windows)] primary_window:None,
            #[cfg(windows)] fs_stable_on:false,
            #[cfg(windows)] fs_pending_since:None,
            input_state:auralsle::input::Monitor::new(initial_input),
            #[cfg(windows)] input_keys:auralsle::input::Shortcuts::start(),
            #[cfg(windows)] incoming,
            #[cfg(windows)] messengers:Default::default(),
            #[cfg(windows)] unread_at:PollClock::default(),
            #[cfg(windows)] opening_messenger:None,
            #[cfg(windows)] tray_opening:None,
            #[cfg(windows)] hidden:false,
            #[cfg(windows)] reveal:1.0,
            #[cfg(windows)] backdrop:None,
            #[cfg(windows)]
            native,
            #[cfg(windows)]
            drop_helper,
            #[cfg(windows)]
            tray,
            #[cfg(windows)]
            autostart: Default::default(),
            #[cfg(windows)]
            bt_rx: None,
            bt: Vec::new(),
            bt_ready: false,
            #[cfg(windows)]
            receivers: Vec::new(),
            #[cfg(windows)]
            material,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_debug,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_requested_id,
            #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
            material_source: None,
            #[cfg(windows)]
            material_failed: falling_back,
            #[cfg(windows)]
            material_retry_at: None,
            #[cfg(windows)]
            wgpu_rs: cc.wgpu_render_state.clone(),
            #[cfg(windows)]
            gl_ctx: cc.gl.clone(),
            volume_quiet: PollClock::default(),
            mail: None,
            mail_sig: None,
            cal: None,
            cal_sig: None,
            clipboard_watch: None,
            quota: auralsle::quota::Service::start(), quota_sig: None, quota_at: PollClock::default(),
            #[cfg(windows)]
            oppo_notify: None,
            #[cfg(windows)]
            oppo_notify_sig: None,
        }
    }

    #[cfg(windows)]
    fn poll_tray(&mut self) {
        use auralsle::tray::{self, Event};
        let events = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for e in events {
            match e {
                Event::OpenSettings=>self.app.open_settings(),
                Event::OpenCalendar=>self.app.open_calendar(None),
                Event::TogglePet => {
                    self.app.set_pet(!self.app.settings.pet);
                    self.app.say(if self.app.settings.pet { "吉祥物已打开" } else { "吉祥物已关闭" });
                }
                Event::ToggleMinimal => {
                    self.app.set_minimal(!self.app.settings.minimal);
                    self.app.say(if self.app.settings.minimal { "Mini 胶囊已打开" } else { "Mini 胶囊已关闭" });
                }
                Event::ResetPosition => {
                    self.app.reset_island_to_origin();
                    self.placement_at = PollClock::default();
                }
                Event::ToggleHangup => {
                    let next = !auralsle::power_hangup::is_active();
                    let _ = auralsle::power_hangup::set_active(next);
                    auralsle::lan_share::bump_sse_external();
                    self.app.say(if next { "已进入熄屏挂机模式" } else { "已退出熄屏挂机模式" });
                }
                Event::SetAutostart(on) => self.set_autostart(on),
            }
        }
        if let Some(t) = &self.tray {
            t.sync(tray::State { pet: self.app.settings.pet, minimal: self.app.settings.minimal });
        }
    }

    #[cfg(windows)]
    fn set_autostart(&mut self, on: bool) {
        use auralsle::model::AutostartState;
        let mode = auralsle::tray::AutostartMode::from_u8(auralsle::auralsle_ai_status::config::get().autostart_mode);
        let result = auralsle::tray::set_autostart_mode(on, mode);
        let status = auralsle::tray::autostart_status();
        self.autostart = (status, PollClock::now());
        if let Err(error) = result {
            self.app.say(error);
            return;
        }
        let message = match (on, status) {
            (true, AutostartState::DisabledByWindows) => {
                if open_path(std::path::Path::new("ms-settings:startupapps")).is_ok() {
                    "请在 Windows「启动应用」中启用 AuraIsle"
                } else {
                    "请在任务管理器的「启动应用」中启用 AuraIsle"
                }
            }
            (true, AutostartState::On) => "已设为开机启动",
            (false, AutostartState::Off) => "已取消开机启动",
            _ => "无法确认开机启动状态",
        };
        self.app.say(message);
    }

    fn env(&mut self, ctx: &egui::Context) -> Env {
        if let Some((source,rx))=&self.music_volume_rx {
            if let Ok(success)=rx.try_recv() {
                if !success && self.media.lock().is_ok_and(|media|media.source==*source) {
                    self.app.say("音乐应用音量暂不可调，请稍后重试");
                }
                self.music_volume_rx=None;
            }
        }
        let (clock, today, date) = local_now();
        // 高频低开销轮询，保证状态切换及时响应
        if self.sys.2.ready(Duration::from_secs(2)) {
            let (b, c) = read_power();
            if self.app.settings.show_battery && self.sys.0.is_some() && self.sys.1!=c && self.app.settings.system_hud {self.app.alert(if c {"电源已连接"}else{"已切换电池供电"},b.map(|v|format!("当前电量 {v}%")).unwrap_or_else(||"桌面电源状态已更新".into()),5,false);}
            if self.app.settings.show_battery && b.is_some_and(|v|v<=20) && !c && self.sys.0.is_some_and(|v|v>20) {self.app.alert("电量偏低",format!("剩余 {}% · 请连接电源",b.unwrap()),5,true);}
            self.sys = (b, c, PollClock::now());
        }
        let ppp = ctx.pixels_per_point();
        let origin = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min).unwrap_or(Pos2::new(self.win_x, 0.0));
        #[cfg(windows)]
        let origin=self.native.as_ref().and_then(|w|w.logical_origin(ppp)).unwrap_or(origin);
        let desktop_cursor = desktop_cursor();
        let cursor = desktop_cursor.map(|(x, y)| Pos2::new(x as f32 / ppp - origin.x, y as f32 / ppp - origin.y));
        #[cfg(windows)]
        let cursor = cursor.filter(|_| !self.native.as_ref().is_some_and(|w| w.holding_through_strip()));
        // 所在屏幕换算到窗口逻辑坐标，供通知详情等浮层避开屏幕边缘。
        #[cfg(windows)]
        let screen=self.placed_bounds.map(|b|{
            egui::Rect::from_min_max(Pos2::new(b.left as f32/ppp-origin.x,b.top as f32/ppp-origin.y),Pos2::new(b.right as f32/ppp-origin.x,b.bottom as f32/ppp-origin.y))
        });
        #[cfg(not(windows))]
        let screen=None;
        #[cfg(windows)]
        let (backdrop,glass_blur)=(self.backdrop.as_ref().and_then(|b|b.color()),self.native.as_ref().is_some_and(|w|w.blur_active()));
        #[cfg(not(windows))]
        let (backdrop,glass_blur)=(None,false);
        Env {
            t: self.t0.elapsed().as_secs_f64(),
            interaction_interval: self.interaction_interval,
            clock,
            today,
            date,
            battery: self.sys.0,
            charging: self.sys.1,
            network: {
                #[cfg(windows)]
                {
                    self.system_ready.then_some(self.system_state.network)
                }
                #[cfg(not(windows))]
                {
                    None
                }
            },
            cursor,
            desktop_cursor,
            primary_down: {
                #[cfg(windows)] {
                    self.app.dragging_position().then(|| unsafe {
                        use windows::Win32::UI::{Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON}, WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON}};
                        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
                        GetAsyncKeyState(key.0 as i32) < 0
                    })
                }
                #[cfg(not(windows))] { None }
            },
            cancel_position_drag: {
                #[cfg(windows)] {
                    self.app.dragging_position() && unsafe {
                        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
                        GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0
                    }
                }
                #[cfg(not(windows))] { false }
            },
            idle_seconds: {
                #[cfg(windows)] {Some(auralsle::system::idle_seconds())}
                #[cfg(not(windows))] {None}
            },
            screen_locked: {
                #[cfg(windows)] {auralsle::system::screen_locked()}
                #[cfg(not(windows))] {false}
            },
            recording: false,
            browser_at_top: {
                #[cfg(windows)] {if self.app.settings.browser_minimal {self.native.as_mut().and_then(|native|native.browser_at_top(&self.app.settings))}else{None}}
                #[cfg(not(windows))] {None}
            },
            fullscreen_hidden: {
                #[cfg(windows)] { self.hidden }
                #[cfg(not(windows))] { false }
            },
            media: self.media.lock().map(|m| m.clone()).unwrap_or_default(),
            volume: {
                #[cfg(windows)]
                {
                    self.system_state.volume
                }
                #[cfg(not(windows))]
                {
                    None
                }
            },
            bt: self.bt.clone(),
            bt_ready: self.bt_ready,
            receivers: {
                #[cfg(windows)]
                {
                    self.receivers.clone()
                }
                #[cfg(not(windows))]
                {
                    Vec::new()
                }
            },
            screen,
            backdrop,
            glass_blur,
            opaque_surface: {
                #[cfg(windows)] {self.native.as_ref().is_some_and(|w|w.opaque_surface())}
                #[cfg(not(windows))] {false}
            },
            #[cfg(windows)]
            material_active: self.material.is_some()
                && (self.app.settings.skin == auralsle::model::Skin::LiquidGlass || {
                    #[cfg(feature = "sdk-material")]
                    { self.app.material_active_id.is_some() }
                    #[cfg(not(feature = "sdk-material"))]
                    { false }
                })
                && self.placed
                && !self.hidden
                && !auralsle::system::screen_locked(),
            #[cfg(windows)]
            material_appearance: self
                .material
                .as_ref()
                .map(auralsle::material::Runtime::appearance)
                .unwrap_or_default(),
        }
    }
}

impl eframe::App for Shell {
    fn raw_input_hook(&mut self,ctx:&egui::Context,input:&mut egui::RawInput) {
        if input.viewport_id!=egui::ViewportId::ROOT {return;}
        input.predicted_dt=self.interaction_interval.as_secs_f32();
        #[cfg(windows)]
        if let Some(helper) = &self.drop_helper {
            let ppp = ctx.pixels_per_point();
            let origin = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min).unwrap_or(Pos2::new(self.win_x, 0.0));
            let origin = self.native.as_ref().and_then(|w| w.logical_origin(ppp)).unwrap_or(origin);
            helper.inject_raw_input(input, ppp, (origin.x, origin.y));
        }
        self.app.filter_todo_input(input);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_start = Instant::now();
        auralsle::resources::FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if ctx.input(|i| i.viewport().close_requested()) && !auralsle::resources::is_root_exit_allowed() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        auralsle::frame_watch::begin_frame(
            self.app.page(),
            self.app.page(),
            self.app.open,
            self.app.settings_open,
            self.app.settings_tab,
        );
        if self.resource_at.ready(Duration::from_secs(30)){
            let (count,bytes)={let textures=ctx.tex_manager();let textures=textures.read();(textures.num_allocated(),textures.allocated().map(|(_,info)|info.bytes_used()).sum())};
            auralsle::resources::TEXTURES.store(count,std::sync::atomic::Ordering::Relaxed);
            auralsle::resources::TEXTURE_BYTES.store(bytes,std::sync::atomic::Ordering::Relaxed);
            auralsle::resources::GALLEYS.store(ctx.fonts(|fonts|fonts.num_galleys_in_cache()),std::sync::atomic::Ordering::Relaxed);
            self.resource_at=PollClock::now();
        }
        let guarded=auralsle::resources::GUARD.tripped();
        #[cfg(windows)]
        if let Some(state) = _frame.wgpu_render_state() {
            if let Some(reason) = self.renderer_watch.check(state) {
                diagnostics::note_renderer_restart(&reason);
                self.restart_app();
            }
        }
        if guarded && !self.guard_notified {
            // 资源保护熔断：停止音乐会话轮询（含封面、网易云日志）与歌词查询，保住用户电脑，重启后恢复。
            self.guard_notified=true;self.app.opts.fetch_lyrics=false;
            self.app.alert("灵屿 AuraIsle 已暂停音乐功能","检测到资源占用异常，已暂停读取音乐信息和歌词。重启灵屿 AuraIsle 即可恢复；诊断记录在数据目录的 diagnostics 文件夹。",0,false);
        }
        let mod_music_on = auralsle::auralsle_ai_status::config::get().mod_music_enabled;
        self.media_enabled.store(mod_music_on && self.app.settings.visible_pages[0] && !guarded,std::sync::atomic::Ordering::Relaxed);
        if self.media_fast_until.is_some_and(|until|Instant::now()>=until){self.media_fast_until=None;}
        self.media_enabled.set_interval(if self.media_fast_until.is_some(){smtc::POLL_FAST}else{self.app.media_poll_interval()});
        // 设置里改了岛体大小：下一帧起主窗口按新倍率栅格化，定位逻辑随像素比变化同步调整画布。
        #[cfg(windows)] eframe::set_root_viewport_scale(self.app.settings.island_scale());
        #[cfg(windows)]
        {
            // 始终保持帧率上限（120Hz 档约 128fps，60Hz 档约 64fps），防止双视口在 AutoNoVsync/无限制下空转至 400+ FPS 吃满 CPU。
            let min_frame_dt = if auralsle::auralsle_ai_status::config::get().fps_120 {
                Duration::from_micros(7_800)
            } else {
                Duration::from_micros(15_500)
            };
            let elapsed = self.frame_at.elapsed();
            if elapsed < min_frame_dt {
                let rem = min_frame_dt - elapsed;
                if rem > Duration::from_millis(2) {
                    std::thread::sleep(rem - Duration::from_millis(2));
                }
            }
            self.frame_at = Instant::now();
        }
        #[cfg(windows)]
        self.poll_tray();
        #[cfg(windows)]
        let foreground_changed=self.native.as_mut().is_some_and(|window|window.take_foreground_change());
        #[cfg(windows)]
        if foreground_changed {
            // 切到别的程序：收起，并在光标离开前不再自动展开
            self.app.foreground_changed();
        }
        #[cfg(windows)]
        if self.native.as_ref().is_some_and(|w|w.take_display_change()) {
            auralsle::display_layout::invalidate_refresh_rates();
            self.placement_at=PollClock::default();
            auralsle::monitors::request_refresh();
        }
        #[cfg(windows)]
        let offset=self.app.placement_offset();
        #[cfg(windows)]
        let free_pos = self.app.effective_free_pos();
        #[cfg(windows)]
        let free_key = free_pos.map(|(fx, fy)| ((fx * 10000.0).round() as i32, (fy * 10000.0).round() as i32));
        // 拖动时位置不取整，按万分之一比例比较，窗口逐帧平滑跟随。
        #[cfg(windows)]
        let shift=self.oled_shift;
        #[cfg(windows)]
        let placement_key=(self.app.settings.display_id.clone(),(offset*10000.0).round() as i32,self.app.settings.dock,self.app.settings.avoids_top_bar(),shift,free_key);
        #[cfg(windows)]
        if !self.placed || self.placement_scale!=ctx.pixels_per_point() || self.placement_key!=placement_key || self.placement_at.ready(Duration::from_secs(1)) {
            // 只有位置变化时沿用已知屏幕，避免拖动中每帧枚举显示器。
            let offset_only=self.placed && self.placement_scale==ctx.pixels_per_point() && !self.placement_at.ready(Duration::from_secs(1))
                && (&self.placement_key.0,self.placement_key.2,self.placement_key.3,self.placement_key.4)==(&placement_key.0,placement_key.2,placement_key.3,placement_key.4);
            if !offset_only {
                self.placement_at=PollClock::now();
                self.app.displays=auralsle::display_layout::connected();
            }
            self.placement_scale=ctx.pixels_per_point();
            self.placement_key=placement_key;
            let display=auralsle::display_layout::selected(&self.app.displays,&self.app.settings.display_id);
            let bounds=display.map(|d|d.dock_bounds(self.app.settings.dock,self.app.settings.avoids_top_bar()));
            self.placed_bounds=bounds;
            if bounds.is_some_and(|b|self.native.as_mut().is_some_and(|w|w.place_on_display_free(self.placement_scale,b,offset,self.app.settings.dock,shift,free_pos))) {
                if !self.placed {diagnostics::startup("目标屏幕物理坐标定位完成，已请求显示");}
                self.placed=true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            } else if self.t0.elapsed()>=Duration::from_secs(2) {
                // Do not leave a hidden startup window forever when monitor discovery fails.
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        #[cfg(windows)]
        {
            self.interaction_interval = auralsle::display_layout::selected(&self.app.displays, &self.app.settings.display_id)
                .map_or(auralsle::display_layout::DEFAULT_INTERACTION_INTERVAL, |d| d.interaction_interval());
        }
        #[cfg(not(windows))]
        if !self.placed {
            if let Some(mon)=ctx.input(|i|i.viewport().monitor_size) {
                self.placed=true;self.win_x=((mon.x-app::WIN_W)/2.0).round();
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(self.win_x,0.0)));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }
        }
        #[cfg(windows)]
        {
            while let Ok(observation)=self.system_rx.try_recv(){
                #[cfg(feature="sdk-js")]
                self.app.set_plugin_input_state(observation.plugin_input_state);
                let next=observation.input;
                let manual=next.is_some_and(|state|self.input_keys.as_ref().is_some_and(|keys|keys.allows(state.context)));
                if let Some(label)=self.input_state.observe(next,manual){
                    if let Some(keys)=&self.input_keys{keys.clear();}
                    if self.app.settings.system_hud{self.app.alert("键盘输入语言",label,5,false);}
                }
                let new=observation.system;
                // 切换输出设备时，系统会恢复该设备的音量；等待它稳定后再提示调节。
                if new.audio_endpoint!=self.system_state.audio_endpoint {self.volume_quiet=PollClock::now();}
                if self.system_ready && self.app.settings.system_hud {
                    for (title,body) in new.changes(&self.system_state) {
                        // 拖动音量条刚改过音量时，系统回声不再单独弹一条。
                        if title=="系统音量" && !self.volume_quiet.ready(Duration::from_millis(900)) { continue; }
                        self.app.alert(title,body,5,false);
                    }
                }
                self.system_state=new;
                self.system_ready=true;
                self.fullscreen=observation.fullscreen_monitors;
                self.primary_window=observation.primary_window;
            }
            let island_bounds = auralsle::display_layout::selected(&self.app.displays, &self.app.settings.display_id).map(|d| d.bounds);
            let active_fullscreen = auralsle::system::fullscreen(foreground_changed);
            let active_game = auralsle::system::active_game_info(active_fullscreen);
            {
                let gcfg = auralsle::auralsle_ai_status::config::get();
                let acc = self.app.header_control_accent();
                let (gpu_temp, cpu_temp) = self.app.latest_temps();
                auralsle::game_fps::sync(
                    active_game,
                    auralsle::game_fps::OverlayOptions {
                        auto_show: gcfg.game_fps_auto_show,
                        preview: auralsle::game_fps::is_preview_active(),
                        corner: gcfg.game_fps_corner,
                        show_details: gcfg.game_fps_show_details,
                        gpu_temp,
                        cpu_temp,
                        accent_rgb: [acc.r(), acc.g(), acc.b()],
                    },
                );
            }
            let raw_game_guard = self.app.settings.fullscreen_game_guard
                && active_fullscreen.is_some_and(|active| active.game && Some(active.monitor) == island_bounds);
            let raw_fs_on_island = auralsle::display_layout::hide_for_fullscreen_monitors(true, &self.fullscreen, island_bounds)
                || active_fullscreen.is_some_and(|active| Some(active.monitor) == island_bounds);
            // 防抖滞回：进入 30ms（游戏防护 0ms 即时）、退出 150ms，兼顾灵敏度与 Alt+Tab 防闪隐。
            let now_inst = Instant::now();
            if raw_fs_on_island == self.fs_stable_on {
                self.fs_pending_since = None;
            } else {
                let delay = if raw_fs_on_island {
                    if raw_game_guard { Duration::from_millis(0) } else { Duration::from_millis(30) }
                } else {
                    Duration::from_millis(150)
                };
                if delay.is_zero() {
                    self.fs_stable_on = raw_fs_on_island;
                    self.fs_pending_since = None;
                } else {
                    match self.fs_pending_since {
                        Some((prev, since)) if prev == raw_fs_on_island => {
                            let elapsed = now_inst.saturating_duration_since(since);
                            if elapsed >= delay {
                                self.fs_stable_on = raw_fs_on_island;
                                self.fs_pending_since = None;
                            } else {
                                ctx.request_repaint_after(delay - elapsed);
                            }
                        }
                        _ => {
                            self.fs_pending_since = Some((raw_fs_on_island, now_inst));
                            ctx.request_repaint_after(delay);
                        }
                    }
                }
            }
            let temp_avoid_cfg = auralsle::auralsle_ai_status::config::get();
            // 「全屏时隐藏」优先级高于旧配置残留的「全屏时临时避让」，杜绝两者同时开启导致无法隐藏。
            let fs_temp_avoid = !self.app.settings.hide_fullscreen && temp_avoid_cfg.temp_avoid_fullscreen;
            let (eff_monitors, eff_active) = if self.app.settings.primary_fullscreen_minimal {
                (self.fullscreen.as_slice(), active_fullscreen)
            } else if self.fs_stable_on {
                (self.fullscreen.as_slice(), active_fullscreen)
            } else {
                (&[][..], None)
            };
            self.hidden = self.app.sync_fullscreen(
                eff_monitors,
                eff_active,
                self.primary_window,
                fs_temp_avoid,
            );
            {
                let dt = ctx.input(|i| i.stable_dt).min(0.05);
                let target = if self.hidden { 0.0 } else { 1.0 };
                let rate = if self.hidden { 16.0 } else { 12.0 };
                self.reveal = auralsle::anim::approach(self.reveal, target, rate, dt);
            }
            // 毛玻璃：在岛体左右两侧和画布底边（都在窗口区域之外）取样，估计岛背后的明暗。
            if self.app.settings.skin.supports_blur()
                && !self.hidden
                && !self.material.as_ref().is_some_and(|m| m.appearance().ready)
            {
                let sampler=self.backdrop.get_or_insert_with(auralsle::backdrop::Sampler::start);
                let ppp=ctx.pixels_per_point();
                if let Some(origin)=self.native.as_ref().and_then(|w|w.logical_origin(ppp)) {
                    let points=self.app.backdrop_points();
                    sampler.set_points(points.iter().map(|&(x,y)|(((origin.x+x)*ppp).round() as i32,((origin.y+y)*ppp).round() as i32)).collect());
                }
            } else {
                self.backdrop=None;
            }
            auralsle::bt::register_ui_ctx(ctx);
            let mcfg_bt = auralsle::auralsle_ai_status::config::get();
            if mcfg_bt.mod_bt_devices_enabled
                && (self.app.settings.bluetooth_notifications
                    || self.app.settings.show_bluetooth
                    || mcfg_bt.show_bt_battery_on_island
                    || mcfg_bt.device_page_visible)
            {
                if self.bt_rx.is_none() { self.bt_rx = Some(auralsle::bt::spawn()); }

            } else {
                self.bt_rx = None;
                self.bt.clear();
                self.bt_ready = false;
                self.receivers.clear();
            }
            if let Some(service) = &self.bt_rx {
                while let Ok(found) = service.rx.try_recv() {
                    if self.bt_ready {
                        let prev_connected: Vec<&str> = self.bt.iter().filter(|d| d.connected).map(|d| d.id.as_str()).collect();
                        let next_connected: Vec<&str> = found.iter().filter(|d| d.connected).map(|d| d.id.as_str()).collect();
                        if prev_connected != next_connected {
                            self.app.sync_bt_snapshot(&found);
                        }
                    }
                    self.bt = found;
                    self.bt_ready = true;
                }
            }
            let previous_pending=self.app.pending_messengers.clone();
            for event in self.messengers.poll_taskbar(ctx,&self.app.settings){match event{
                TaskbarEvent::Status(client,status)=>self.app.set_messenger_status(client,status),
                TaskbarEvent::Message(unread,target)=>{
                    if let Some(unread)=self.messengers.register_taskbar(unread,target){
                        if unread.source == auralsle::messenger::Messenger::Qq && !cfg!(test) {
                            self.app.receive_qq_taskbar_reminder_from(unread.pid, unread.window);
                        } else {
                            self.app.receive_messenger_reminder(unread);
                        }
                    }
                }
            }}
            let oppo_installed = auralsle::oppo_bridge::sync_config_for_install_state();
            let mirror_cfg = auralsle::auralsle_ai_status::config::get();
            if !cfg!(test)
                && oppo_installed
                && mirror_cfg.mod_oppo_connect_enabled
                && mirror_cfg.oppo_auto_adapt
            {
                auralsle::oppo_compat::tick_auto_adapt(ctx);
            }
            let mirror_want = (
                oppo_installed && mirror_cfg.mod_oppo_connect_enabled && mirror_cfg.oppo_notify_mirror_enabled,
                oppo_installed && mirror_cfg.mod_oppo_connect_enabled && mirror_cfg.oppo_notify_mirror_enabled && mirror_cfg.oppo_suppress_native,
            );
            auralsle::oppo_notify::set_suppress_active(
                mirror_want.0 && mirror_want.1 && self.app.settings.notifications,
            );
            if !mirror_want.0 || !self.app.settings.notifications {
                self.oppo_notify = None;
                self.oppo_notify_sig = None;
            } else if self.oppo_notify.is_none() || self.oppo_notify_sig != Some(mirror_want) {
                self.oppo_notify = None;
                let (h, rx) = auralsle::oppo_notify::spawn(
                    auralsle::oppo_notify::MirrorConfig {
                        suppress_oppo: mirror_want.1,
                        ..Default::default()
                    },
                    Some(ctx.clone()),
                );
                self.oppo_notify = Some((h, rx));
                self.oppo_notify_sig = Some(mirror_want);
            }
            if let Some((_, ref rx)) = self.oppo_notify {
                while let Ok(ev) = rx.try_recv() {
                    match ev.kind {
                        auralsle::oppo_notify::MirrorEventKind::Notification {
                            notification,
                            is_update,
                            icon_png,
                        } => {
                            self.app
                                .receive_oppo_mirrored_notification(notification, is_update, icon_png);
                        }
                        auralsle::oppo_notify::MirrorEventKind::Dismissed { key, uuid, pkg_name } => {
                            self.app.dismiss_oppo_mirrored_notification(&key, uuid.as_deref(), &pkg_name);
                        }
                        auralsle::oppo_notify::MirrorEventKind::ClearedAll => {
                            self.app.clear_all_oppo_mirrored_notifications();
                        }
                        auralsle::oppo_notify::MirrorEventKind::OppoSuppressed { .. }
                        | auralsle::oppo_notify::MirrorEventKind::Started { .. }
                        | auralsle::oppo_notify::MirrorEventKind::Waiting { .. } => {}
                    }
                }
            }
            if (self.app.settings.read_notifications || self.app.settings.wechat_notifications || (!cfg!(test) && mirror_cfg.pc_qq_notifications) || (oppo_installed && mirror_cfg.mod_oppo_connect_enabled && !mirror_cfg.oppo_notify_mirror_enabled && mirror_cfg.oppo_wechat_dedup)) && self.app.settings.notifications && self.incoming.is_none() {
                if let Ok(rx) = auralsle::system::connect_with_settings(ctx.clone(), &self.app.settings) {
                    self.incoming = Some(rx);
                }
            }
            if let Some(rx)=&self.incoming {
                rx.taskbar_settings(&self.app.settings);
                while let Ok(event)=rx.try_recv(){match event {
                    auralsle::system::Incoming::Revoked=>{self.app.settings.read_notifications=false;self.app.settings.save();},
                    auralsle::system::Incoming::Status(s)=>self.app.listener_status=s,
                    auralsle::system::Incoming::Toast { app, id, title, body, target, toast_id } => {
                        // [修复需求 9]：当电脑未登录微信而由 OPPO 互传转发微信通知（或进程刚退）时，绝不因 Exited 丢弃通知！
                        let valid_target = target.filter(|t| self.messengers.track(*t).is_ok());
                        self.app.receive_notification_from_with_meta(
                            app,
                            id,
                            title,
                            body,
                            toast_id,
                            valid_target.map(|t| t.unread),
                        );
                    }
                }}
            }
            let unread_changed=self.app.pending_messengers!=previous_pending;
            let unread_poll_due=self.unread_at.ready(Duration::from_secs(1));
            if unread_changed || unread_poll_due{
                self.clear_exited_messengers(ctx);
            }
            if !self.app.pending_messengers.is_empty(){ctx.request_repaint_after(Duration::from_secs(1));}
            let sources=messenger_foreground_sources(&self.app.pending_messengers,
                foreground_changed || self.app.pending_messengers!=previous_pending,unread_poll_due);
            if !sources.is_empty(){
                match self.messengers.foreground(&sources){
                    Some((source,pid))=>{
                        if self.app.pending_messengers.iter().any(|u|u.viewed_by(source,pid)){
                            messenger::windows::trace(format!("岛上清除 {} 账号 {pid}（前台切换={foreground_changed}）",source.name()));
                            self.messengers.viewed_client(source,pid);
                            self.app.viewed_client(source,pid);
                        }
                    }
                    None=>if foreground_changed{messenger::windows::trace(format!("前台切换但不是消息客户端主窗口：{}；岛上未读 {:?}",messenger::windows::describe_foreground(),self.app.pending_messengers.iter().map(|u|(u.source.name(),u.pid)).collect::<Vec<_>>()));},
                }
            }
            if self.tray_opening.as_ref().is_some_and(|(unread,_)|!self.app.pending_messengers.contains(unread)){
                self.tray_opening=None;
            }
            if let Some((unread,rx))=&self.tray_opening {
                let unread=*unread;
                match rx.try_recv(){
                    Ok(Ok(opened))=>{
                        self.tray_opening=None;
                        if opened.unread!=unread && self.messengers.replace_opened(unread,opened).is_err(){
                            self.app.reveal_messenger_notice(unread);
                            self.app.messenger_unavailable(OpenError::Unavailable.message(unread.source));
                        }else{
                            if opened.unread!=unread{self.app.receive_messenger_reminder(opened.unread);}
                            if !self.confirm_messenger_open(opened.unread){
                                self.opening_messenger=Some((opened.unread,Instant::now()));
                                ctx.request_repaint_after(Duration::from_secs(4));
                            }
                        }
                    }
                    Ok(Err(error))=>{
                        self.tray_opening=None;
                        if error==OpenError::Unidentified{
                            self.app.discard_unread(unread);
                            self.app.show_page(5);
                        } else {
                            if error==OpenError::Exited{self.app.discard_unread(unread);}
                            else if unread.source.adapter().dismiss_unread{self.app.reveal_messenger_notice(unread);}
                            self.app.messenger_unavailable(error.message(unread.source));
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{
                        messenger::windows::trace(format!("唤起 {} 账号 {}：唤起线程异常结束，未返回结果",unread.source.name(),unread.pid));
                        self.tray_opening=None;self.app.messenger_unavailable(format!("{} 暂时无法响应，请重试",unread.source.name()));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty)=>{}
                }
            }
            if let Some((unread,started))=self.opening_messenger {
                if !self.app.pending_messengers.contains(&unread){self.opening_messenger=None;}
                else if started.elapsed()>=Duration::from_secs(4){
                    self.opening_messenger=None;
                    if !self.confirm_messenger_open(unread){
                        messenger::windows::trace(format!("唤起 {} 账号 {}：等待原窗口到前台超时（前台是 {}）",unread.source.name(),unread.pid,messenger::windows::describe_foreground()));
                        self.app.messenger_unavailable(format!("{}尚未切到前台，可点图标重试",unread.source.name()));
                    }
                }
            }
        }
        if let Some((message,rx))=&self.seek_rx {
            if let Some(success)=match rx.try_recv(){Ok(success)=>Some(success),Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some(false),Err(_)=>None}{
                let message=*message;
                self.seek_rx=None;
                if !success{self.app.say(message);}
            }
        }
        #[cfg(windows)]
        self.app.poll_plugin_notices();
        #[cfg(windows)]
        self.reconcile_material(ctx);
        let env = self.env(ctx);
        self.reconcile_modules(ctx);
        // v0.5.5 邮件：开关 / 间隔 / 账号清单变了就重新对齐收信线程，再把事件交给界面。
        // 每帧只比较不复制，确有变化时才复制账号清单。
        if let Some(mail)=&self.mail {
            let (mail_enabled,mail_interval)=(self.app.mail_active(),self.app.settings.mail_interval);
            if !self.mail_sig.as_ref().is_some_and(|known|(known.0,known.1)==(mail_enabled,mail_interval) && known.2.as_slice()==self.app.mail_accounts()){
                let sig=(mail_enabled,mail_interval,self.app.mail_accounts().to_vec());
                let accounts:&[auralsle::mail::Account]=if sig.0{ &sig.2 }else{ &[] };
                mail.sync(accounts,sig.1);
                self.mail_sig=Some(sig);
            }
            while let Some(ev)=mail.try_recv(){self.app.mail_event(ev);}
        }
        // 日程连接或自动同步开关变化时下发给工作线程。
        // 录制/截图演示用的是假账号，别让真服务去连（会立刻失败、把状态改成红色）。
        #[cfg(feature="record")]
        let cal_demo=std::env::var("AURALSLE_CAL_DEMO").is_ok();
        #[cfg(not(feature="record"))]
        let cal_demo=false;
        if let Some(service)=&self.cal {
            let auto_sync=self.app.settings.calendar_auto_sync;
            let cal_same=self.cal_sig.as_ref().is_some_and(|(known,known_sync)|*known_sync==auto_sync && if cal_demo{known.is_empty()}else{self.app.calendar_configs_match(known)});
            if !cal_same{
                let cal=if cal_demo{Vec::new()}else{self.app.calendar_configs()};
                service.configure(cal.clone(),auto_sync);
                self.cal_sig=Some((cal,auto_sync));
            }
            while let Some(ev)=service.try_recv(){self.app.calendar_event(ev);}
        }
        #[cfg(feature="record")] let quota_demo=std::env::var("AURALSLE_QUOTA_DEMO").is_ok();
        #[cfg(not(feature="record"))] let quota_demo=false;
        if !quota_demo && cfg!(test) {
            let (active,config)=(self.app.quota_active(),self.app.quota_config());
            if !self.quota_sig.as_ref().is_some_and(|known|quota_sig_matches(known,active,config)) || self.quota_at.ready(Duration::from_secs(180)){
                let sig=quota_sig(active,config);
                let accounts:Vec<_>=sig.1.iter().filter(|a|sig.0 && a.enabled).cloned().collect();
                if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_sig=Some(sig);self.quota_at=PollClock::now();}
            }
            while let Some(ev)=self.quota.try_recv(self.app.quota_config()){self.app.quota_event(ev);}
        }
        auralsle::frame_watch::mark_stage("main:central_panel");
        #[cfg(windows)]
        if self.native.as_ref().is_some_and(|w| w.page_scroll_cancelled()) {
            self.app.cancel_page_scroll();
        }
        let mut out = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                // 左右停靠时画布是竖向的 SIDE_W × SIDE_H。
                let size=if self.app.settings.dock.is_side() {egui::vec2(auralsle::side_dock::SIDE_W,auralsle::side_dock::SIDE_H)} else {egui::vec2(app::WIN_W,app::WIN_H)};
                let win = egui::Rect::from_min_size(ui.max_rect().min+egui::vec2(app::LEFT_PAD,0.0),size);  // [ai-status-mod] 左侧留白给课程卡片
                out = Some({
                    #[cfg(windows)]
                    if let Some(mat) = &mut self.material {
                        mat.draw(|| self.app.frame(ui, win, &env))
                    } else {
                        self.app.frame(ui, win, &env)
                    }
                    #[cfg(not(windows))]
                    {
                        self.app.frame(ui, win, &env)
                    }
                });
            });
        let Some(mut out) = out else { return };

        #[cfg(windows)]
        {
            // 先处理本帧输入和动画，再决定是否移动，避免悬停或按下的首帧仍使用旧状态。
            let hovering=env.cursor.is_some_and(|p|out.hit.contains(p)||out.notice_hit.is_some_and(|r|r.contains(p))||out.pet_hit.is_some_and(|r|r.contains(p))||out.ai_hit.is_some_and(|r|r.contains(p)));
            let shift=if !self.app.settings.oled_shift {(0,0)}
                else if !self.hidden && !hovering && self.app.oled_shift_idle(ctx) {
                    ctx.request_repaint_after(auralsle::oled_shift::until_next_step(self.t0.elapsed()));
                    let target=auralsle::oled_shift::shift(true,self.app.settings.dock,self.t0.elapsed());
                    auralsle::oled_shift::toward(self.oled_shift,target)
                } else {self.oled_shift};
            if shift!=self.oled_shift {
                self.oled_shift=shift;
                let display=auralsle::display_layout::selected(&self.app.displays,&self.app.settings.display_id);
                let bounds=display.map(|d|d.dock_bounds(self.app.settings.dock,self.app.settings.avoids_top_bar()));
                if bounds.is_some_and(|b|self.native.as_mut().is_some_and(|w|w.place_on_display_free(ctx.pixels_per_point(),b,self.app.placement_offset(),self.app.settings.dock,shift,self.app.effective_free_pos()))) {
                    self.placed_bounds=bounds;
                    self.placement_key.4=shift;
                }
                ctx.request_repaint();
            }
        }

        auralsle::frame_watch::mark_stage("main:native_update");
        #[cfg(windows)]
        if let Some(native) = &mut self.native {
            if ctx.output(|out| out.num_completed_passes == 0) {
                native.begin_crop_frame(_frame.root_gl_front_ready);
            }
            // 兼容渲染：读回的画面交给分层窗口，边缘保留抗锯齿。画面变化（或有其他输入）时才请求下一次读回，
            // 读回完成本身触发的那一帧若画面没变就停下，静止时不会一直空转。
            if native.wants_frames() {
                let (shot, other_input) = ctx.input(|i| (
                    i.events.iter().rev().find_map(|e| match e {
                        egui::Event::Screenshot { image, user_data, .. } => {
                            let region = user_data
                                .data
                                .as_ref()
                                .and_then(|data| data.downcast_ref::<eframe::egui_wgpu::capture::ReadbackRegion>())
                                .copied();
                            Some((image.clone(), region))
                        }
                        _ => None,
                    }),
                    i.events.iter().any(|e| !matches!(e, egui::Event::Screenshot { .. })),
                ));
                let result = shot.as_ref().and_then(|(image, region)| {
                    native.present_readback(image.size, image.as_raw(), *region)
                });
                if result != Some(false) || other_input {
                    let now = Instant::now();
                    match auralsle::layered::readback_delay(self.readback_at, now, other_input, out.repaint_after) {
                        None => {
                            self.readback_at = Some(now);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                        }
                        Some(wait) => ctx.request_repaint_after(wait),
                    }
                }
            }
            let r = |r: egui::Rect| (r.left(), r.top(), r.width(), r.height());
            let scale_center = |rect: egui::Rect, k: f32| -> (f32, f32, f32, f32) {
                let (x, y, w, h) = (rect.left(), rect.top(), rect.width(), rect.height());
                let (cx, cy) = (x + w * 0.5, y + h * 0.5);
                let (nw, nh) = (w * k, h * k);
                (cx - nw * 0.5, cy - nh * 0.5, nw, nh)
            };
            let reveal = self.reveal.clamp(0.0, 1.0);
            let shown = !self.hidden && reveal > 0.01;
            // 保留主窗口的事件循环，避免全屏隐藏后设置窗口无法关闭或重新打开；reveal 退场归零、恢复缓动揭示。
            let region = if reveal <= 0.005 {
                (0.0, 0.0, 0.0, 0.0)
            } else if reveal < 0.995 {
                scale_center(out.region, reveal)
            } else {
                r(out.region)
            };
            let hit = if !shown { (0.0, 0.0, 0.0, 0.0) } else { r(out.hit) };
            let revealing = (!self.hidden && reveal < 0.995) || (self.hidden && reveal > 0.005);
            if revealing {
                ctx.request_repaint();
            }
            let glass = if !shown || self.material.is_some() { None } else { out.glass.as_deref() };
            let ppp = ctx.pixels_per_point();
            // 系统模糊要铺满整块轮廓，开着时不收紧窗口外框。
            let tight = (shown
                && native.supports_compact_bounds()
                && !native.wants_blur(glass.is_some())
                && !self.app.settings.minimal)
                .then(|| {
                    let mut total_region = out.region;
                    if let Some(pr) = out.pet_region { total_region = total_region.union(pr); }
                    if let Some(ar) = out.ai_region { total_region = total_region.union(ar); }
                    let painted = ctx.paint_bounds();
                    if painted.is_positive() {
                        painted
                            .expand(2.0 / ppp)
                            .union(out.hit)
                            .union(out.notice_hit.unwrap_or(egui::Rect::NOTHING))
                            .union(out.pet_hit.unwrap_or(egui::Rect::NOTHING))
                            .union(out.pet_region.unwrap_or(egui::Rect::NOTHING))
                            .union(out.ai_hit.unwrap_or(egui::Rect::NOTHING))
                            .union(out.ai_region.unwrap_or(egui::Rect::NOTHING))
                            .intersect(total_region)
                    } else {
                        total_region
                    }
                });
            native.request_crop(tight, out.animating || revealing);
            let mut extra_hits = Vec::new();
            let mut extra_regions = Vec::new();
            if shown {
                if let Some(ph) = out.pet_hit { extra_hits.push(r(ph)); }
                if let Some(ah) = out.ai_hit { extra_hits.push(r(ah)); }
                if let Some(pr) = out.pet_region { extra_regions.push(r(pr)); }
                if let Some(ar) = out.ai_region { extra_regions.push(r(ar)); }
            }
            native.set_pet_overlays(extra_hits, extra_regions);
            let (wait, _window_timings) = native.update(region, hit, if shown{out.notice_hit.map(r)}else{None},if shown{out.file_drop_zone.map(r)}else{None}, glass, ppp, out.editing, shown && out.expanded);
            if let Some(wait) = wait {
                ctx.request_repaint_after(wait);
            }
            _frame.root_window_offset = native.paint_offset();
            if let Some(helper) = &mut self.drop_helper {
                let wants = shown && (native.wants_drop_helper() || helper.is_dragging());
                let zone_screen = shown
                    .then_some(out.file_drop_zone)
                    .flatten()
                    .and_then(|z| native.logical_rect_to_screen(z.left(), z.top(), z.width(), z.height(), ppp));
                helper.sync_overlay(zone_screen, wants);
            }
            let pill_hover = (shown && !out.expanded
                && self.app.settings.island_shape == auralsle::model::IslandShape::Pill)
                .then_some(out.hit);
            let outside_hover_cursor = env.desktop_cursor.filter(|_| shown && out.watch_outside_hover);
            native.watch_outside_hover(pill_hover, outside_hover_cursor, ppp, self.app.settings.dock);
            native.set_page_scroll_area(out.page_scroll_area.filter(|_| shown && out.expanded), ppp);
            if shown && self.app.settings.dock == auralsle::model::Dock::Top {
                let on_top = self.app.settings.avoids_top_bar() && self.app.settings.top_bar_on_top;
                if let Some(display) = auralsle::display_layout::selected(&self.app.displays, &self.app.settings.display_id)
                    .filter(|_| on_top || out.top_bar_notice.is_some())
                {
                    let notice = out.top_bar_notice.filter(|_| !on_top).map(|rect| (rect, ctx.pixels_per_point()));
                    native.keep_above_top_bar(display.bounds, notice);
                }
            }
            // 原生定位、裁剪及毛玻璃底板状态更新完毕后，再确认截图排除和桌面背景采样。
            if let Some(mat) = &mut self.material {
                let mut drop_material = None;
                let force_cap = {
                    #[cfg(feature = "sdk-material")]
                    { self.app.material_active_id.is_some() }
                    #[cfg(not(feature = "sdk-material"))]
                    { false }
                };
                match mat.finish(
                    ctx,
                    native,
                    &mut out,
                    self.t0.elapsed().as_secs_f64(),
                    env.desktop_cursor,
                    force_cap || self.app.settings.exclude_from_capture,
                    env.interaction_interval,
                ) {
                    Ok(delay) => {
                        #[cfg(feature = "sdk-material")]
                        if force_cap {
                            self.app.material_capture_forced |= mat.capture_ready();
                        }
                        if let Some(delay) = delay {
                            out.repaint_after = out.repaint_after.min(delay);
                        }
                    }
                    Err(e) => {
                        drop_material = Some(e);
                    }
                }
                if let Some(err) = drop_material {
                    auralsle::material::Runtime::report_failure(&err);
                    if let Some(mut rt) = self.material.take() {
                        if let Some(gl) = &self.gl_ctx {
                            rt.destroy_gl(gl);
                        }
                    }
                    #[cfg(all(feature = "sdk-js", feature = "sdk-material"))]
                    {
                        let installed = self.app.material_active_id.take().is_some();
                        if installed {
                            self.material_source = None;
                            let _ = self.app.deactivate_material();
                            self.app.alert("材质加载失败", err, 0, false);
                        }
                    }
                    self.material_failed = true;
                    self.material_retry_at = Some(Instant::now() + Duration::from_secs(8));
                    Self::restore_capture_preference(&mut self.app, Some(native));
                    native.set_material_blur_suppressed(false);
                    ctx.request_repaint();
                }
            }
        }
        auralsle::frame_watch::mark_stage("main:cmds");
        for cmd in out.cmds {
            match cmd {
                Cmd::Media(t) => {
                    if auralsle::smtc::is_synced_remote_source(self.app.media_source())
                        && auralsle::lan_share::dispatch_remote_media_cmd(t)
                    {
                        ctx.request_repaint();
                        continue;
                    }
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    let source=self.media.lock().map(|media|media.source.clone()).unwrap_or_default();
                    let message=if source.eq_ignore_ascii_case("cloudmusic.exe"){"网易云暂未适配进度跳转，请在客户端调整"}
                        else if source.eq_ignore_ascii_case("bodian_pc.exe"){"波点音乐暂未适配进度跳转，请在客户端调整"}
                        else if source.eq_ignore_ascii_case("kwmusic.exe"){"酷我音乐暂未适配进度跳转，请在客户端调整"}
                        else{"播放器未完成跳转，请打开客户端后重试"};
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(t,source)){
                        Ok(Some(rx))=>self.seek_rx=Some((message,rx)),Ok(None)=>{},Err(())=>self.app.say("播放器正在响应，请稍后重试"),
                    }
                }
                Cmd::MusicVolume(command,source)=>{
                    self.media_fast_until=Some(Instant::now()+Duration::from_secs(3));self.media_enabled.set_interval(smtc::POLL_FAST);
                    if self.media_control.is_none(){self.media_control=smtc::ControlWorker::start(ctx.clone());}
                    match self.media_control.as_ref().ok_or(()).and_then(|worker|worker.submit(command,source.clone())){
                        Ok(Some(rx))=>self.music_volume_rx=Some((source,rx)),
                        _=>self.app.say("音乐应用音量暂不可调，请稍后重试"),
                    }
                }
                Cmd::ViewMessenger(unread)=>{
                    #[cfg(windows)] {
                        if unread.pid == 0 && self.app.has_oppo_messenger(unread.source) {
                            self.app.discard_unread(unread);
                            self.app.show_page(5);
                            ctx.request_repaint();
                            continue;
                        }
                        let was_pending=self.app.pending_messengers.contains(&unread);
                        self.clear_exited_messengers(ctx);
                        if !self.app.pending_messengers.contains(&unread){
                            if was_pending{self.app.messenger_unavailable(OpenError::Exited.message(unread.source));}
                            continue;
                        }
                        if self.tray_opening.is_some(){self.app.messenger_unavailable(OpenError::Busy.message(unread.source));ctx.request_repaint();continue;}
                        match self.messengers.request(unread,&self.app.settings).start(ctx.clone()){
                            Ok(rx)=>self.tray_opening=Some((unread,rx)),
                            Err(error)=>{
                                if error==OpenError::Unidentified{
                                    self.app.discard_unread(unread);
                                    self.app.show_page(5);
                                } else {
                                    self.app.messenger_unavailable(error.message(unread.source));
                                }
                                ctx.request_repaint();
                            }
                        }
                    }
                }
                Cmd::RestartApp=>{
                    if !self.restart_app() {
                        self.app.say("无法重新启动灵屿 AuraIsle，请从托盘退出后手动打开");
                    }
                }
                Cmd::Open(p) => {if let Err(e)=open_path(&p){self.app.say(e);}},
                Cmd::OpenUrl(url)=>{
                    if let Some(url)=auralsle::mail::web_url(&url) {
                        if open_path(std::path::Path::new(&url)).is_err(){self.app.say("无法打开默认浏览器，请检查 Windows 默认应用设置");}
                    }
                },
                Cmd::CalendarImport=>{
                    #[cfg(windows)] match auralsle::system::pick_files_for("选择要导入的日历文件（.ics）",true){
                        Ok(files)=>if !files.is_empty(){
                            let read:Vec<(String,String)>=files.iter().map(|path|{
                                let name=path.file_name().map(|n|n.to_string_lossy().to_string()).unwrap_or_default();
                                let text=std::fs::read(path).ok().filter(|raw|raw.len()<=20*1024*1024).map(|raw|String::from_utf8_lossy(&raw).into_owned()).unwrap_or_default();
                                (name,text)
                            }).collect();
                            let note=self.app.import_ics(&read);self.app.say(note);
                        },
                        Err(e)=>self.app.say(format!("无法选择文件：{}",e.code())),
                    }
                },
                Cmd::AddFiles=>{
                    #[cfg(windows)] match auralsle::system::pick_files(){Ok(files)=>if !files.is_empty(){self.app.on_drop(files);self.app.show_page(3);},Err(e)=>self.app.say(format!("无法选择文件：{}",e.code()))}
                },
                Cmd::DragFile(p)=>{
                    #[cfg(windows)] if let Err(e)=auralsle::system::drag_file(&p){self.app.say(format!("无法拖出文件：{}",e.code()));}
                    ctx.input_mut(|i| i.pointer=Default::default());
                },
                Cmd::DisconnectNotifications=>{#[cfg(windows)]{self.incoming=None;self.app.settings.read_notifications=false;self.app.settings.save();self.app.listener_status="已断开，不再读取 Windows 通知".into();}},
                Cmd::Reveal(p)=>{let _=auralsle::child_process::spawn(std::process::Command::new("explorer.exe").arg(format!("/select,{}",p.display())));},
                Cmd::QuotaChooseFile=>{
                    #[cfg(windows)] match auralsle::system::pick_files_for("选择 AI 账号的登录 JSON 文件",false){Ok(files)=>if let Some(path)=files.into_iter().next(){self.app.quota_set_source(path);},Err(_)=>self.app.say("无法选择登录文件")}
                },
                Cmd::QuotaRefresh=>{
                    if !cfg!(test) {
                        self.app.trigger_quota_refresh();
                        self.quota_at=PollClock::now();
                    } else if self.quota_at.ready(Duration::from_secs(15)) {
                        let (active,config)=(self.app.quota_active(),self.app.quota_config());let accounts:Vec<_>=config.accounts.iter().filter(|a|active && a.enabled).cloned().collect();
                        if self.quota.refresh(accounts.clone()){self.app.quota_pending(&accounts);self.quota_at=PollClock::now();}
                    }else{self.app.say("请稍后再刷新");}
                },
                Cmd::QuotaConnected=>{self.quota_sig=None;},
                Cmd::SetAutostart(on)=>{
                    #[cfg(windows)] self.set_autostart(on);
                    #[cfg(not(windows))] let _ = on;
                },
                Cmd::SetVolume(v)=>{
                    #[cfg(windows)] auralsle::system::set_volume(v);
                    self.volume_quiet=PollClock::now();
                },
                Cmd::ToggleMute=>{
                    #[cfg(windows)] auralsle::system::toggle_mute();
                    self.volume_quiet=PollClock::now();
                },
                Cmd::Copy(text)=>{ctx.copy_text(text);self.app.say("已复制");},
                Cmd::Notify(title,body,sound)=>{
                    #[cfg(windows)] {
                        if sound==auralsle::app::NotificationSound::Health {auralsle::tray::play_health_sound();}
                        if let Some(tray)=&self.tray{tray.notify(&title,&body,sound==auralsle::app::NotificationSound::System);}
                    }
                },
                cmd @ (Cmd::RequestNotifications|Cmd::RequestQqNotifications)=>{
                    #[cfg(windows)] {self.app.settings.qq_only=matches!(cmd,Cmd::RequestQqNotifications);self.app.settings.read_notifications=true;self.app.settings.save();self.incoming=None;match auralsle::system::connect_with_settings(ctx.clone(),&self.app.settings){Ok(rx)=>{self.incoming=Some(rx);self.app.listener_status="正在请求 Windows 通知权限…".into();},Err(e)=>self.app.listener_status=format!("Windows 未允许读取通知：{}。需要相应的系统权限或应用身份。",e.code())}}
                },
                // 模块关闭时设置项已置灰；万一仍有命令到达，只提示，不为它临时启动服务。
                Cmd::MailSync=>if let Some(mail)=&self.mail {
                    let enabled=self.app.mail_active();
                    let accounts=if enabled{self.app.mail_accounts().to_vec()}else{Vec::new()};
                    mail.sync(&accounts,self.app.settings.mail_interval);
                    self.mail_sig=Some((enabled,self.app.settings.mail_interval,self.app.mail_accounts().to_vec()));
                },
                Cmd::MailTest(account,password)=>match &self.mail {Some(mail)=>mail.test(account,password),None=>self.app.say(MODULE_OFF)},
                Cmd::MailManage(request)=>match &self.mail {Some(mail)=>mail.manage(request),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarTest(cfg,password)=>match &self.cal {Some(cal)=>cal.test(cfg,password),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarSync=>match &self.cal {Some(cal)=>cal.sync_now(),None=>self.app.say(MODULE_OFF)},
                Cmd::CalendarMonth(month)=>if let Some(cal)=&self.cal {cal.view_month(month);},
                Cmd::CalendarForget=>{
                    if let Err(error)=auralsle::calendar::forget_config(){self.app.say(&error);continue;}
                    if let Some(old)=self.app.forget_calendar(){auralsle::calendar::secrets::delete(&old);}
                    if let Some(cal)=&self.cal {
                        let configs=self.app.calendar_configs();
                        cal.configure(configs.clone(),self.app.settings.calendar_auto_sync);
                        self.cal_sig=Some((configs,self.app.settings.calendar_auto_sync));
                    }
                },
                #[cfg(windows)]
                Cmd::OpenPluginNotice { source, id, session } => {
                    self.app.request_plugin_notice_open(&source, &id, &session);
                },
                Cmd::OpenNotificationApp { app_id, app_name } => {
                    if app_id.starts_with("agent:") {
                        self.app.show_page(8);
                    } else if let Some(m) = auralsle::app::Messenger::from_notification_id(&app_id)
                        .or_else(|| {
                            if app_name.contains("微信") {
                                Some(auralsle::app::Messenger::Wechat)
                            } else if app_name.eq_ignore_ascii_case("qq") || app_name.contains("QQ") {
                                Some(auralsle::app::Messenger::Qq)
                            } else if app_name.contains("飞书") {
                                Some(auralsle::app::Messenger::Feishu)
                            } else {
                                None
                            }
                        })
                    {
                        #[cfg(windows)]
                        {
                            let mut launched = false;
                            if self.tray_opening.is_none() {
                                if let Some(u) = self
                                    .app
                                    .pending_messengers
                                    .iter()
                                    .find(|u| u.source == m)
                                    .copied()
                                {
                                    if let Ok(rx) = self.messengers.request(u, &self.app.settings).start(ctx.clone()) {
                                        self.tray_opening = Some((u, rx));
                                        launched = true;
                                    }
                                }
                            }
                            if !launched && !auralsle::system::open_notification_app(&app_id) {
                                self.app.say("无法打开该应用；它可能不支持从通知启动。");
                            }
                        }
                    } else {
                        #[cfg(windows)]
                        if !auralsle::system::open_notification_app(&app_id) {
                            self.app.say("无法打开该应用；它可能不支持从通知启动。");
                        }
                    }
                },
                Cmd::SyncWindowsNotifications => {
                    #[cfg(windows)]
                    self.app.sync_windows_notifications();
                },
                Cmd::Focus => {
                    #[cfg(windows)]
                    if let Some(native) = &mut self.native {
                        native.activate_for_editing();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                },
            }
        }


        #[cfg(windows)]
        auralsle::clipboard::record_external_foreground();

        #[cfg(windows)]
        let autostart = {
            if self.app.settings_open {
                if self.autostart.1.ready(Duration::from_secs(1)) {
                    self.autostart = (auralsle::tray::autostart_status(), PollClock::now());
                }
                ctx.request_repaint_after(Duration::from_secs(1));
            } else {
                self.autostart.1 = PollClock::default();
            }
            self.autostart.0
        };
        #[cfg(not(windows))] let autostart = auralsle::model::AutostartState::Off;
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_child_scrolling"), false));
        auralsle::frame_watch::mark_stage("main:settings_ui");
        self.app.settings_ui(ctx, autostart);
        #[cfg(windows)]
        auralsle::native::set_mouse_passthrough_key(self.app.active_mouse_passthrough_key());
        auralsle::frame_watch::mark_stage("main:mail_reader_ui");
        self.app.mail_reader_ui(ctx);
        let float_origin = {
            let ppp = ctx.pixels_per_point();
            let base_o = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min).unwrap_or(Pos2::new(self.win_x, 0.0));
            #[cfg(windows)]
            { self.native.as_ref().and_then(|w| w.logical_origin(ppp)).unwrap_or(base_o) }
            #[cfg(not(windows))]
            { base_o }
        };
        self.app.floating_pet_ui(ctx, float_origin, env.cursor);
        auralsle::hotkeys::set_repaint_ctx(ctx);
        self.app.auxiliary_windows_ui(ctx);
        #[cfg(windows)]
        if Self::sync_capture_exclusion(&mut self.app, self.native.as_mut()) {
            ctx.request_repaint();
        }
        auralsle::frame_watch::end_frame();
        #[cfg(windows)] let repaint_after=if self.hidden && self.reveal <= 0.005 {Duration::from_secs(1)}else{out.repaint_after};
        #[cfg(not(windows))] let repaint_after=out.repaint_after;
        #[cfg(windows)] let hidden = self.hidden;
        #[cfg(not(windows))] let hidden = false;
        let fast_island_tx = !hidden && self.app.is_fast_transitioning();
        let combo_busy = auralsle::combo_active(ctx);
        let child_scrolling = ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_scrolling")))
            .unwrap_or(false)
            || ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_resizing")))
                .unwrap_or(false)
            || ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_show_pending")))
                .unwrap_or(false)
            || ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_child_scrolling")))
                .unwrap_or(false);
        let fps_120 = auralsle::auralsle_ai_status::config::get().fps_120;
        let fast_ms = if fps_120 { 8 } else { 16 };
        if fast_island_tx || child_scrolling || combo_busy {
            ctx.request_repaint();
        } else if self.app.settings_open {
            let child_active = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_child_vp_has_events")))
                .unwrap_or(false);
            if child_active {
                ctx.request_repaint();
            } else {
                let d = if out.animating || self.app.media_playing() {
                    repaint_after.min(Duration::from_millis(fast_ms))
                } else if self.app.open {
                    repaint_after.min(Duration::from_millis(fast_ms * 2))
                } else if ctx.data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_settings_text_focused")).unwrap_or(false)) {
                    Duration::from_millis(120)
                } else {
                    Duration::from_millis(250)
                };
                ctx.request_repaint_after(d);
            }
        } else if !hidden && out.animating {
            schedule_repaint(ctx, repaint_after);
        } else if !hidden && self.app.open {
            schedule_repaint(ctx, repaint_after.min(Duration::from_millis(if fps_120 { 16 } else { 33 })));
        } else if auralsle::launcher::is_open() || auralsle::translation::is_expanded_window_open() {
            ctx.request_repaint_after(Duration::from_millis(fast_ms));
        } else {
            schedule_repaint(ctx, repaint_after);
        }
        // 只记慢帧：卡顿反馈时能直接看出是渲染慢还是输入被吞（页面/展开状态一并记下）。
        let elapsed=frame_start.elapsed();
        if elapsed>=Duration::from_millis(60) {
            let (page,open)=self.app.debug_state();
            auralsle::resources::append_log(&auralsle::model::config_dir().join("diagnostics"),"frames",
                &format!("帧 {:.0} ms｜页面 {}｜展开 {}",elapsed.as_secs_f64()*1000.0,page,open));
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        if let (Some(mat), Some(gl)) = (&mut self.material, gl) {
            mat.destroy_gl(gl);
        }
        self.app.on_normal_exit();
        auralsle::oppo_notify::restore_on_normal_exit();
    }
}

// ---------------- 额度线程对齐 ----------------

/// 额度线程只关心总开关和账号身份；别名、置顶只影响显示，改了不重新查询。
/// `enabled` 是生效的开关：AI 额度模块开启且额度设置里打开。
fn quota_sig(enabled:bool,config:&auralsle::quota::Config)->(bool,Vec<auralsle::quota::Account>){
    (enabled,config.accounts.iter().cloned().map(|mut a|{a.alias.clear();a.pinned=false;a}).collect())
}

/// 与 `quota_sig(enabled,config)==*known` 等价，但每帧调用时不复制账号。
fn quota_sig_matches(known:&(bool,Vec<auralsle::quota::Account>),enabled:bool,config:&auralsle::quota::Config)->bool{
    known.0==enabled && known.1.len()==config.accounts.len() && known.1.iter().zip(&config.accounts).all(|(known,current)|{
        // 不用 `..`：账号新增字段时这里会编译失败，提醒决定新字段是否需要重新查询。
        let auralsle::quota::Account{id,provider,alias:_,source,slot,enabled,pinned:_}=current;
        known.id==*id && known.provider==*provider && known.source==*source && known.slot==*slot && known.enabled==*enabled
    })
}

#[cfg(windows)]
fn messenger_foreground_sources(pending:&[app::Unread],changed:bool,poll_due:bool)->Vec<app::Messenger>{
    let mut sources=Vec::new();
    if changed || poll_due{
        for unread in pending{
            // 任务栏窗口切到前台时可能仍在最小化，定期复查已知账号，覆盖同一窗口恢复的情况。
            if !changed && (unread.pid==0 || unread.source.adapter().capture!=messenger::Capture::Taskbar){continue;}
            if !sources.contains(&unread.source){sources.push(unread.source);}
        }
    }
    sources
}

#[cfg(all(test,windows))]
mod messenger_foreground_tests {
    use super::*;
    use app::{Messenger,Unread};

    #[test]
    fn restored_taskbar_clients_get_rechecked_without_another_foreground_event(){
        let pending=[
            Unread{source:Messenger::Feishu,pid:21,window:42},
            Unread::of(Messenger::DingTalk),
            Unread{source:Messenger::Wechat,pid:22,window:43},
            Unread{source:Messenger::Qq,pid:23,window:44},
        ];
        assert_eq!(messenger_foreground_sources(&pending,true,false),[Messenger::Feishu,Messenger::DingTalk,Messenger::Wechat,Messenger::Qq]);
        assert!(messenger_foreground_sources(&pending,false,false).is_empty());
        assert_eq!(messenger_foreground_sources(&pending,false,true),[Messenger::Feishu,Messenger::Wechat]);
    }
}

#[cfg(test)]
mod quota_sig_tests {
    use super::*;
    use auralsle::quota::{Account,Config};

    fn account(id:&str)->Account{
        Account{id:id.into(),provider:auralsle::quota::Provider::Claude,alias:"工作".into(),source:"a.json".into(),slot:None,enabled:true,pinned:false}
    }

    #[test]
    fn matching_without_copy_agrees_with_the_copied_signature(){
        let mut config=Config::default();
        config.accounts=vec![account("a"),account("b")];
        let known=quota_sig(true,&config);
        assert!(quota_sig_matches(&known,true,&config));
        let mut display_only=config.clone();display_only.accounts[0].alias="改名".into();display_only.accounts[1].pinned=true;
        assert!(quota_sig_matches(&known,true,&display_only),"改别名、置顶不应重新查询");
        assert_eq!(quota_sig(true,&display_only),known);
        let changes:[fn(&mut Config);6]=[
            |c|c.enabled=false,
            |c|c.accounts[1].enabled=false,
            |c|c.accounts[0].source="b.json".into(),
            |c|c.accounts[0].slot=Some("org".into()),
            |c|{c.accounts.pop();},
            |c|c.accounts.swap(0,1),
        ];
        for change in changes {
            let mut changed=config.clone();change(&mut changed);
            assert!(!quota_sig_matches(&known,changed.enabled,&changed));
            assert_ne!(quota_sig(changed.enabled,&changed),known,"两种判断必须一致");
        }
        assert!(!quota_sig_matches(&known,false,&config),"关闭 AI 额度模块后应停止查询");
    }
}

// ---------------- 系统信息 ----------------

fn schedule_repaint(ctx:&egui::Context,interval:Duration){
    // egui 会预减一帧；本程序自行调度刷新，补回后才能保持实际的等待间隔。
    let predicted=ctx.input(|i|Duration::from_secs_f32(i.predicted_dt));
    ctx.request_repaint_after(interval.saturating_add(predicted));
}

#[cfg(test)]
fn paced_frame_start(target:Instant,actual:Instant,interval:Duration,reset:bool)->Instant {
    // 一帧内的小幅迟醒沿用原时基，错过较多则从现在起算，避免连续补帧。
    if reset || actual.saturating_duration_since(target)>interval/4 {actual} else {target.min(actual)}
}

#[cfg(test)]
fn transition_readback_wait(last:Option<Instant>,now:Instant,screen:Duration,visual:Duration,immediate:bool)->Option<Duration>{
    if immediate || visual<=screen {return None;}
    let wait=visual.saturating_sub(now.saturating_duration_since(last?));
    (!wait.is_zero()).then_some(wait)
}

#[cfg(test)]
mod repaint_tests {
    use super::*;

    fn scheduled_delay(interval:Duration,predicted_dt:f32,immediate:bool)->Duration{
        let ctx=egui::Context::default();
        let mut delay=Duration::ZERO;
        for frame in 0..4 {
            let output=ctx.run(egui::RawInput{time:Some(frame as f64),predicted_dt,..Default::default()},|ctx|{
                if immediate{ctx.request_repaint();}
                schedule_repaint(ctx,interval);
            });
            delay=output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        }
        delay
    }

    #[test]
    fn background_repaint_keeps_the_requested_frame_interval(){
        for fps in [240.0,144.0,120.0,60.0,30.0,20.0,10.0,1.0] {
            let interval=Duration::from_secs_f64(1.0/fps);
            for screen_hz in [60.0,120.0,144.0] {
                let actual=scheduled_delay(interval,1.0/screen_hz,false);
                assert!(actual.abs_diff(interval)<Duration::from_micros(1),"屏幕 {screen_hz} Hz，目标 {fps} 帧：{actual:?}");
            }
        }
    }

    #[test]
    fn interaction_and_service_events_still_repaint_immediately(){
        assert_eq!(scheduled_delay(Duration::from_secs(1),1.0/144.0,true),Duration::ZERO);
    }

    #[test]
    fn slight_wakeup_jitter_does_not_drift_over_many_frames(){
        let start=Instant::now();
        for hz in [60.0,144.0] {
            let period=Duration::from_secs_f64(1.0/hz);
            let mut frame=start;
            for tick in 1..=240 {
                let target=frame+period;
                frame=paced_frame_start(target,target+Duration::from_millis(1),period,false);
                assert_eq!(frame,start+period*tick,"{hz} Hz 的第 {tick} 帧丢失了时基");
            }
        }
    }

    #[test]
    fn long_idle_or_a_missed_frame_starts_a_new_period(){
        let target=Instant::now();
        let period=Duration::from_secs_f64(1.0/120.0);
        for late in [period/2,period*2,Duration::from_secs(2)] {
            let now=target+late;
            assert_eq!(paced_frame_start(target,now,period,false)+period,now+period);
        }
        let switched=target+Duration::from_millis(1);
        assert_eq!(paced_frame_start(target,switched,period,true),switched);
    }

    #[test]
    fn layered_canvas_keeps_its_rate_and_input_can_interrupt_the_wait(){
        let at=Instant::now();
        let screen=Duration::from_secs_f64(1.0/144.0);
        let visual=Duration::from_secs_f64(1.0/30.0);
        let elapsed=Duration::from_millis(10);
        assert_eq!(transition_readback_wait(Some(at),at+elapsed,screen,visual,false),Some(visual-elapsed));
        assert_eq!(transition_readback_wait(Some(at),at+elapsed,screen,visual,true),None);
        assert_eq!(transition_readback_wait(Some(at),at+visual,screen,visual,false),None);
        assert_eq!(transition_readback_wait(Some(at),at,screen,screen,false),None);
    }
}

#[cfg(windows)]
fn local_now() -> (String, String, String) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    let wd = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
    (
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond),
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        format!("{}月{}日 {}", st.wMonth, st.wDay, wd[(st.wDayOfWeek as usize).min(6)]),
    )
}

#[cfg(not(windows))]
fn local_now() -> (String, String, String) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    (format!("{h:02}:{m:02}:{s:02}"), "1970-01-01".into(), "1月1日 周四".into())
}

#[cfg(windows)]
fn read_power() -> (Option<u8>, bool) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut st = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut st) }.is_ok() {
        let pct = if st.BatteryLifePercent == 255 { None } else { Some(st.BatteryLifePercent) };
        (pct, st.ACLineStatus == 1)
    } else {
        (None, false)
    }
}

#[cfg(target_os = "linux")]
fn read_power() -> (Option<u8>, bool) {
    let mut pct: Option<u8> = None;
    let mut charging = false;
    let mut found_battery = false;
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            let kind = std::fs::read_to_string(p.join("type")).unwrap_or_default();
            let kind = kind.trim();
            if kind.eq_ignore_ascii_case("Battery") {
                found_battery = true;
                if pct.is_none() {
                    if let Ok(cap) = std::fs::read_to_string(p.join("capacity")) {
                        if let Ok(v) = cap.trim().parse::<u8>() {
                            pct = Some(v.min(100));
                        }
                    }
                }
                if let Ok(st) = std::fs::read_to_string(p.join("status")) {
                    if matches!(st.trim(), "Charging" | "Full") {
                        charging = true;
                    }
                }
            } else if kind.eq_ignore_ascii_case("Mains") {
                if let Ok(on) = std::fs::read_to_string(p.join("online")) {
                    if on.trim() == "1" {
                        charging = true;
                    }
                }
            }
        }
    }
    if !found_battery {
        (None, true)
    } else {
        (pct, charging)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn read_power() -> (Option<u8>, bool) {
    (None, true)
}

#[cfg(windows)]
fn desktop_cursor() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

#[cfg(not(windows))]
fn desktop_cursor() -> Option<(i32, i32)> {
    None
}

#[cfg(windows)]
fn open_path(p: &std::path::Path)->Result<(),String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW,SHOpenWithDialog,SHELLEXECUTEINFOW,OPENASINFO,SEE_MASK_FLAG_NO_UI,OAIF_EXEC};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let mut wide: Vec<u16> = p.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut info=SHELLEXECUTEINFOW{cbSize:std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,fMask:SEE_MASK_FLAG_NO_UI,lpVerb:windows::core::w!("open"),lpFile:PCWSTR(wide.as_ptr()),nShow:SW_SHOWNORMAL.0,..Default::default()};
    open_path_result(p,unsafe{ShellExecuteExW(&mut info)},||unsafe{
        SHOpenWithDialog(None,&OPENASINFO{pcszFile:PCWSTR(wide.as_ptr()),oaifInFlags:OAIF_EXEC,..Default::default()})
    })
}

#[cfg(windows)]
fn open_path_result(p:&std::path::Path,result:windows::core::Result<()>,choose:impl FnOnce()->windows::core::Result<()>)->Result<(),String>{
    use windows::Win32::Foundation::{ERROR_CANCELLED,ERROR_NO_ASSOCIATION};
    let result=match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_NO_ASSOCIATION.0)&&p.is_file()=>choose(),
        other=>other,
    };
    match result{
        Err(error) if error.code()==windows::core::HRESULT::from_win32(ERROR_CANCELLED.0)=>Ok(()),
        other=>other.map_err(|_|"无法打开，请检查文件位置和默认应用".into()),
    }
}

#[cfg(target_os = "linux")]
fn open_path(p: &std::path::Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(p)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法通过 xdg-open 打开：{e}"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn open_path(_p: &std::path::Path)->Result<(),String> {Ok(())}

#[cfg(all(test,windows))]
mod open_path_tests {
    use super::*;
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED,ERROR_CANCELLED,ERROR_FILE_NOT_FOUND,ERROR_NO_ASSOCIATION};
    fn error(code:windows::Win32::Foundation::WIN32_ERROR)->windows::core::Error{windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code.0))}

    #[test]
    fn unassociated_files_offer_open_with_and_cancellation_is_normal(){
        let path=std::env::temp_dir().join(format!("岛仔 无关联-{}.auralsle-open-test",std::process::id()));
        std::fs::write(&path,b"fixture").unwrap();
        for cancel in [false,true]{
            let mut chosen=false;
            let result=open_path_result(&path,Err(error(ERROR_NO_ASSOCIATION)),||{chosen=true;if cancel{Err(error(ERROR_CANCELLED))}else{Ok(())}});
            std::fs::remove_file(&path).unwrap();
            assert!(chosen,"文件没有默认关联时应提供系统打开方式");
            assert_eq!(result,Ok(()),"用户取消选择不应显示打开失败");
            if !cancel{std::fs::write(&path,b"fixture").unwrap();}
        }
    }

    #[test]
    fn default_apps_urls_and_other_errors_never_open_the_file_picker(){
        let file=std::env::temp_dir().join(format!("auralsle-open-errors-{}",std::process::id()));
        std::fs::write(&file,b"fixture").unwrap();
        for result in [Ok(()),Err(error(ERROR_ACCESS_DENIED)),Err(error(ERROR_FILE_NOT_FOUND))]{
            let success=result.is_ok();
            let actual=open_path_result(&file,result,||panic!("已有默认程序或其他打开错误不应弹出选择器"));
            assert_eq!(actual.is_ok(),success);
        }
        assert!(open_path_result(&file,Err(error(ERROR_NO_ASSOCIATION)),||Err(error(ERROR_ACCESS_DENIED))).is_err(),"选择器失败应保留错误提示");
        std::fs::remove_file(file).unwrap();
        for (path,result,success) in [
            ("https://example.com",Ok(()),true),
            ("https://example.com",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.auralsle-open-test",Err(error(ERROR_NO_ASSOCIATION)),false),
            ("missing.auralsle-open-test",Err(error(ERROR_FILE_NOT_FOUND)),false),
            ("blocked.auralsle-open-test",Err(error(ERROR_ACCESS_DENIED)),false),
        ]{
            let actual=open_path_result(std::path::Path::new(path),result,||panic!("非文件关联问题不能弹出打开方式"));
            assert_eq!(actual.is_ok(),success);
        }
    }
}

static INSTANCE_OWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn apply_autostart_launch_policy() {
    #[cfg(windows)]
    {
        let priority = std::env::args().any(|a| a == "--autostart-priority");
        let delayed = std::env::args().any(|a| a == "--autostart-delay");
        if priority {
            unsafe {
                use windows::Win32::System::Threading::{
                    GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS,
                };
                let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
            }
        } else if delayed {
            // 滞后自启动：登录初期等待 20 秒错峰启动；若期间用户已手动打开灵屿，则安静让位退出。
            for _ in 0..20 {
                if auralsle::tray::existing_instance_running() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
    }
}

fn main() -> std::process::ExitCode {
    auralsle::stability::install_panic_hook();
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--pawnio-helper") {
        return auralsle::performance::run_pawnio_helper();
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--unlock-service") {
        return auralsle::power_hangup::run_unlock_service();
    }
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--unlock-worker") {
        return auralsle::power_hangup::run_unlock_worker();
    }
    #[cfg(windows)]
    if let Some(code) = auralsle::drop_helper::try_run_cli(std::env::args()) {
        return code;
    }
    #[cfg(all(windows, feature = "sdk-js"))]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--codex-task-hook") {
        auralsle::sdk_spike::codex_tasks::run_hook();
        return std::process::ExitCode::SUCCESS;
    }
    #[cfg(feature="sdk-js")]
    if let Some(code) = auralsle::sdk_spike::command() { return code; }
    if let Some(code) = auralsle::oppo_compat::maybe_run_elevated_worker() {
        return code;
    }
    diagnostics::install();
    #[cfg(windows)]
    if auralsle::diagnostics_tool::requested(std::env::args()) {
        return match auralsle::diagnostics_tool::run(&auralsle::model::config_dir()) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {diagnostics::report("诊断收集未完成。", &error); std::process::ExitCode::FAILURE}
        };
    }
    apply_autostart_launch_policy();
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--autostart-delay") && auralsle::tray::existing_instance_running() {
        return std::process::ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => {
            if INSTANCE_OWNED.load(std::sync::atomic::Ordering::Acquire)
                && !auralsle::resources::is_root_exit_allowed()
            {
                let details = "主窗口事件循环在未收到退出指令的情况下意外返回。".to_owned();
                let restarted = diagnostics::relaunch_after_failure("主循环意外退出");
                let _ = diagnostics::write_report(
                    &diagnostics::diagnostics_dir(),
                    if restarted { "灵屿 AuraIsle 意外退出，已自动重新启动。" } else { "灵屿 AuraIsle 意外退出。" },
                    &details,
                );
            }
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            if INSTANCE_OWNED.load(std::sync::atomic::Ordering::Acquire)
                && !auralsle::resources::is_root_exit_allowed()
            {
                let _ = diagnostics::relaunch_after_failure("主循环异常退出");
            }
            diagnostics::report("灵屿 AuraIsle 启动或运行失败。", &error.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
struct WinTimerResolutionGuard;
#[cfg(windows)]
impl WinTimerResolutionGuard {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(u_period: u32) -> u32;
        }
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}
#[cfg(windows)]
impl Drop for WinTimerResolutionGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        extern "system" {
            fn timeEndPeriod(u_period: u32) -> u32;
        }
        unsafe {
            timeEndPeriod(1);
        }
    }
}

#[cfg(windows)]
fn material_falling_back() -> bool {
    auralsle::material::falling_back()
        || std::env::args_os().any(|arg| arg == "--sdk-material-fallback")
}

fn profiling_island() -> bool {
    cfg!(feature = "sdk-js")
        && std::env::var_os("AURALSLE_DATA_DIR").is_some()
        && std::env::args().any(|a| a == "--sdk-profile-island")
}

#[cfg(all(windows, feature = "sdk-material"))]
fn replace_material_window(fallback: bool) -> bool {
    let args: &[&str] = match (fallback, profiling_island()) {
        (true, true) => &["--sdk-material-fallback", "--sdk-profile-island"],
        (true, false) => &["--sdk-material-fallback"],
        (false, true) => &["--sdk-profile-island"],
        (false, false) => &[],
    };
    auralsle::resources::allow_root_exit();
    diagnostics::spawn_replacement_with_args(args)
}

/// 兼容渲染（DX12）运行中的检查，见 `graphics::select_display_adapter`。
#[cfg(windows)]
#[derive(Default)]
struct RendererWatch {
    checked: PollClock,
    startup_monitor: Option<isize>,
    mismatch: Option<(isize, u8)>,
    done: bool,
}

#[cfg(windows)]
impl RendererWatch {
    fn new() -> Self {
        Self {
            startup_monitor: auralsle::graphics::island_monitor(),
            ..Self::default()
        }
    }

    fn monitor_mismatch(&mut self, island: isize, owns_display: bool, other_adapter: bool) -> bool {
        if owns_display {
            self.startup_monitor = None;
        }
        // 启动时已尝试过该屏幕对应的显卡。如果仍在原屏，保留能工作的渲染器。
        if owns_display || !other_adapter || self.startup_monitor == Some(island) {
            self.mismatch = None;
            return false;
        }
        let count = self
            .mismatch
            .filter(|(monitor, _)| *monitor == island)
            .map_or(1, |(_, count)| count.saturating_add(1));
        self.mismatch = Some((island, count));
        count >= 2
    }

    /// 返回需要重启的原因。每个进程最多触发一次。
    fn check(&mut self, state: &eframe::egui_wgpu::RenderState) -> Option<String> {
        if self.done || state.adapter.get_info().backend != eframe::wgpu::Backend::Dx12 {
            return None;
        }
        if !self.checked.ready(Duration::from_secs(5)) {
            return None;
        }
        self.checked = PollClock::now();
        let Some(island) = auralsle::graphics::island_monitor() else {
            self.mismatch = None;
            return None;
        };
        let owns_display = auralsle::graphics::adapter_monitors(&state.adapter).contains(&island);
        let other_adapter = !owns_display
            && state
                .available_adapters
                .iter()
                .any(|adapter| auralsle::graphics::adapter_monitors(adapter).contains(&island));
        // 连续两次（约 10 秒）都不一致才重启，避免拖动或插拔屏幕的过程中反复切换。
        if !self.monitor_mismatch(island, owns_display, other_adapter)
            || !diagnostics::display_adapter_restart_allowed()
        {
            return None;
        }
        self.done = true;
        Some(format!(
            "岛所在的屏幕改由另一块显卡驱动（当前 {}），重启以换用该显卡",
            state.adapter.get_info().name
        ))
    }
}

#[cfg(all(windows, test))]
#[test]
fn renderer_watch_retries_only_for_a_stable_display_change() {
    let mut watch = RendererWatch {
        startup_monitor: Some(1),
        ..Default::default()
    };
    for _ in 0..2 {
        assert!(!watch.monitor_mismatch(1, false, true));
    }
    assert!(!watch.monitor_mismatch(2, false, true));
    assert!(!watch.monitor_mismatch(3, false, true));
    assert!(watch.monitor_mismatch(3, false, true));
    assert!(!watch.monitor_mismatch(1, true, false));
    assert!(!watch.monitor_mismatch(1, false, true));
    assert!(watch.monitor_mismatch(1, false, true));
}

fn run() -> eframe::Result<()> {
    #[cfg(windows)]
    let _timer_guard = WinTimerResolutionGuard::acquire();
    // 自动重启或「立即重启」拉起的新进程：先等旧进程退出，再做单实例检查。
    diagnostics::wait_for_previous_instance();
    // 单实例（与原版同名互斥体）
    #[cfg(windows)]
    if !auralsle::tray::single_instance() {
        if std::env::args().any(|a| a == "--autostart-priority" || a == "--autostart-delay") {
            return Ok(());
        }
        let _ = auralsle::tray::activate_existing(std::env::args().any(|arg|arg=="--calendar"));
        return Ok(());
    }
    INSTANCE_OWNED.store(true, std::sync::atomic::Ordering::Release);
    #[cfg(windows)]
    std::thread::spawn(auralsle::record_install_size);
    diagnostics::startup("初始化图形窗口");
    let viewport = egui::ViewportBuilder::default()
        .with_title("灵屿 AuraIsle").with_icon(auralsle::theme::app_icon())
        .with_inner_size([app::CANVAS_W, app::WIN_H])
        .with_decorations(false)
        .with_transparent(true)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_visible(!cfg!(windows));
    let opts = eframe::NativeOptions { viewport, vsync: !cfg!(windows), ..Default::default() };
    graphics::run(opts, |opts| {
        let result = eframe::run_native("灵屿 AuraIsle", opts, Box::new(|cc| Ok(Box::new(Shell::new(cc)))));
        #[cfg(all(windows, feature = "sdk-material"))]
        if auralsle::material::report_run_failure(&result) {
            #[cfg(feature = "sdk-js")]
            if !auralsle::material::debug_requested() {
                use auralsle::sdk_spike::LocalPlugins;
                let mut plugins = LocalPlugins::open(auralsle::model::config_dir().join("local-plugins"));
                if let Err(error) = plugins.activate_material(None, false) {
                    auralsle::material::Runtime::report_failure(&format!("无法保存材质停用状态：{error}"));
                }
            }
            if replace_material_window(true) {
                return Ok(());
            }
        }
        result
    })
}
