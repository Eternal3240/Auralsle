//! 岛仔：Windows 顶部「灵动岛」。
//!
//! - `app` / `pages`：与平台无关的界面与动效（外壳与录制器共用）
//! - `anim` / `paint` / `shape` / `theme`：弹簧、矢量绘制、面板轮廓、配色字体
//! - `model` / `lyrics` / `smtc` / `icons`：数据、歌词、系统媒体、文件图标
//! - `native` / `tray`：仅 Windows 的窗口区域、命中穿透与托盘

#[cfg(feature = "sdk-js")]
#[path = "../spike/mod.rs"]
pub mod sdk_spike;
pub mod display_layout;
pub mod bencho_ui;
pub mod diagnostics_tool;
pub mod hotkeys;
pub mod launcher;
pub mod scenes;
pub mod ai_fleet;
pub mod ambient_rgb;
pub mod ai_workflow;
pub mod cloud_sync;
pub mod macro_pipeline;
pub mod monitors;
pub mod pet_sandbox;
pub mod pin_image;
pub mod time_capsule;
pub mod twinkle_page;
pub mod rtl_text;
mod mail_privacy;
pub mod locale;
pub mod translation;
#[cfg(windows)]
mod plugin_notice;
#[cfg(windows)]
mod plugin_notice_settings;
#[cfg(windows)]
mod plugin_notice_ui;
#[cfg(all(windows, feature = "sdk-js"))]
mod codex_live_ui;
pub mod poll_clock;
pub mod resources;
pub mod anim;
pub mod dot_motion;
pub mod oled_shift;
pub mod app;
pub mod messenger;
pub mod child_process;
mod settings_window;
pub mod bt;
pub mod bluetooth_ui;
pub mod notebook_battery;
pub mod performance;
pub mod performance_ui;
pub mod game_fps;
pub mod power_hangup;
#[cfg(windows)]
pub mod material;
pub mod calendar;
pub mod notice_glow;
mod calendar_ui;
mod local_calendar;
mod lunar_calendar;
mod calendar_editor;
pub mod glass;
pub mod skin_paint;
pub mod icons;
pub mod input;
pub mod lyrics;
pub mod lyric_fx;
#[cfg(feature="sdk-js")]
mod lyrics_style;
pub mod mail;
pub mod mail_format;
mod mail_reader;
pub mod mail_manage;
mod mail_manage_ui;
pub mod clipboard;
pub mod lan_share;
pub mod ocr;
pub mod side_dock;
mod task_picker;
pub mod model;
pub mod renderer;
pub mod otp;
pub mod quota;
#[cfg(feature = "sdk-js")]
mod quota_plugin;
#[cfg(feature = "sdk-js")]
mod plugin_canvas;
#[cfg(feature = "sdk-js")]
mod plugin_canvas_ui;
#[cfg(feature = "sdk-js")]
mod plugin_setting_catalog;
#[cfg(feature = "sdk-js")]
mod plugin_status;
#[cfg(feature = "sdk-js")]
mod plugin_status_ui;
mod quota_ui;
pub mod weather;
mod weather_ui;
mod weather_source_ui;
mod qweather;
mod pages;
mod time_island;
#[cfg(windows)]
mod shelf_tools;
mod extras;
pub use extras::combo_active;
mod pet;
mod pet_expressions;
mod bar_layout;
mod resident_settings;
mod resident_date;
mod avoidance;
mod focus_bar;
#[cfg(windows)]
pub mod backdrop;
/// 非 Windows 平台的后备背景采样：没有 DWM 实时模糊网格，返回中性深色常量，
/// 让液态玻璃渲染管线在 Linux/macOS 上仍然可以编译并以静态底色出图。
#[cfg(not(windows))]
pub mod backdrop {
    pub fn spatial_at(_u: f32, _v: f32) -> [f32; 3] {
        [0.10, 0.115, 0.145]
    }
}
#[cfg(windows)]
pub mod composition;
#[cfg(windows)]
pub mod drop_helper;
#[cfg(windows)]
pub mod layered;
#[cfg(windows)]
pub mod system;
pub mod paint;
pub mod shape;
mod fluid;
pub mod smtc;
pub mod music_volume;
pub mod audio_privacy;
pub mod pet_interact;
pub mod pet_utils;
pub mod stability;
pub mod onboarding;
pub mod opening_splash;
pub mod theme;
pub mod graphics;
pub mod auralsle_music;
pub mod auralsle_music_editor;
pub mod auralsle_otp;
pub mod agent;
pub mod quota_brim;
pub mod auralsle_ai_status;  // [ai-status-mod] 独立模块
pub mod oppo_bridge;
pub mod oppo_compat;
pub mod oppo_notify;
pub mod oppo_account_policy;
pub mod settings_theme;
mod updates;
mod supporters;
#[cfg(windows)]
pub use updates::record_install_size;

#[cfg(windows)]
pub mod native;
#[cfg(windows)]
mod window_bounds;
#[cfg(windows)]
mod crop_front_buffer;
#[cfg(windows)]
pub mod wechat;
#[cfg(windows)]
pub mod tray;

#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod visual_regression_tests;
#[cfg(test)]
#[allow(dead_code)]
#[path = "bin/auralsle-record/raster.rs"]
pub(crate) mod preview_raster;

pub mod frame_watch;
pub mod winsqlite;
pub mod crypto_win;
pub mod notice_sound;
pub mod notice_general;
