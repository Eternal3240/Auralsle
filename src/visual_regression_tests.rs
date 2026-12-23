//! 重量级像素级图集回归测试模块（按需运行 `cargo test --offline --locked -j 12 --lib -- --ignored visual_regression_tests`）。

use crate::app::{App, Env, Options, PW, WIN_H, WIN_W};
use crate::lyrics;
use crate::preview_raster::Raster;
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Harness {
    ctx: egui::Context,
    app: App,
    dir: std::path::PathBuf,
}

impl Harness {
    fn new() -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "auralsle-vis-{}-{}-{}",
            std::process::id(),
            id,
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("AURALSLE_DATA_DIR", &dir);
        let ctx = egui::Context::default();
        let app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        Self { ctx, app, dir }
    }

    fn local(x: f32, y: f32) -> Pos2 {
        Pos2::new((WIN_W - PW) / 2.0 + x, y)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
#[ignore = "重量级像素级图集回归，按需通过 cargo test --offline --locked -j 12 --lib -- --ignored visual_regression_tests 运行"]
fn compact_font_atlas_preserves_panel_and_notice_pixels() {
    let _g = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fn draw(texture_side: usize, page: Option<usize>, notice: bool) -> Vec<u8> {
        let mut h = Harness::new();
        h.app.settings.island_lyrics = true;
        let media = crate::smtc::NowPlaying {
            title: "Track".into(),
            artist: "Artist".into(),
            playing: true,
            duration: 120.0,
            ..Default::default()
        };
        h.app.set_lyrics(
            "Track",
            "Artist",
            120.0,
            lyrics::parse_lrc("[00:00]晚风吹过了山岗\n[01:00]下一句"),
        );
        if let Some(page) = page {
            h.app.show_page(page);
        }
        let mut raster = Raster::new(1280, 270);
        let mut rgba = Vec::new();
        for frame in 0..180 {
            if notice && frame == 60 {
                h.app.alert("收到新邮件", "会议通知及验证码 834921", 5, true);
            }
            let click = (notice && (frame == 90 || frame == 91)).then(|| {
                Pos2::new(
                    WIN_W / 2.0 + (h.app.current_width() - 44.0) / 2.0 + 26.0,
                    15.0,
                )
            });
            let t = frame as f64 / 60.0;
            let env = Env {
                t,
                clock: "09:41:00".into(),
                today: "2026-10-28".into(),
                date: "10月28日 周三".into(),
                media: media.clone(),
                cursor: click.or_else(|| page.map(|_| Harness::local(300.0, 40.0))),
                ..Default::default()
            };
            let output = h.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, WIN_H))),
                    max_texture_side: Some(texture_side),
                    time: Some(t),
                    events: click
                        .map(|pos| {
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed: frame == 90,
                                    modifiers: Default::default(),
                                },
                            ]
                        })
                        .unwrap_or_default(),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            h.app
                                .frame(ui, Rect::from_min_size(Pos2::ZERO, Vec2::new(WIN_W, WIN_H)), &env);
                        });
                },
            );
            raster.update_textures(&output.textures_delta);
            if [30, 65, 95, 179].contains(&frame) {
                raster.buf.fill([0.0; 4]);
                raster.draw(
                    &h.ctx.tessellate(output.shapes, output.pixels_per_point),
                    output.pixels_per_point,
                );
                let mut pixels = Vec::new();
                raster.to_rgba8(&mut pixels);
                if page.is_none() && notice && frame == 95 {
                    if let Some(dir) = std::env::var_os("AURALSLE_GRAPHICS_PREVIEW") {
                        let dir = std::path::PathBuf::from(dir);
                        std::fs::create_dir_all(&dir).unwrap();
                        image::save_buffer(
                            dir.join(format!("atlas-{texture_side}.png")),
                            &pixels,
                            1280,
                            270,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                    }
                }
                rgba.extend(pixels);
            }
        }
        rgba
    }

    for page in std::iter::once(None).chain((0..8).map(Some)) {
        for notice in [false, true] {
            let reference = draw(16384, page, notice);
            for limit in [4096, 2048] {
                let other = draw(limit, page, notice);
                let max = reference
                    .iter()
                    .zip(&other)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                let count = reference.iter().zip(&other).filter(|(a, b)| a != b).count();
                assert!(
                    max <= 1 && count < reference.len() / 1000,
                    "图集上限 {limit} 改变了页面 {page:?}、通知 {notice} 的像素：{max}/{count}"
                );
            }
        }
    }
}

#[test]
#[ignore = "重量级像素级图集回归，按需通过 cargo test --offline --locked -j 12 --lib -- --ignored visual_regression_tests 运行"]
fn compact_font_atlas_preserves_settings_pixels_at_multiple_scales() {
    let _g = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fn draw(limit: usize, scale: f32) -> Vec<Vec<u8>> {
        let mut h = Harness::new();
        h.app.open_settings();
        h.ctx.set_embed_viewports(false);
        let output = Arc::new(Mutex::new(None));
        let capture = output.clone();
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let raw = egui::RawInput {
                viewport_id: id,
                max_texture_side: Some(limit),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(690.0, 560.0))),
                viewports: std::iter::once((
                    id,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(scale),
                        ..Default::default()
                    },
                ))
                .collect(),
                ..Default::default()
            };
            *capture.lock().unwrap() = Some(ctx.run(raw, |ctx| (viewport.viewport_ui_cb)(ctx)));
        });
        let mut raster = Raster::new((690.0 * scale) as usize, (560.0 * scale) as usize);
        let mut result = Vec::new();
        for tab in 0..12 {
            h.app.settings_tab = tab;
            for frame in 0..3 {
                let root = h.ctx.run(
                    egui::RawInput {
                        max_texture_side: Some(limit),
                        viewports: std::iter::once((
                            egui::ViewportId::ROOT,
                            egui::ViewportInfo {
                                native_pixels_per_point: Some(scale),
                                ..Default::default()
                            },
                        ))
                        .collect(),
                        ..Default::default()
                    },
                    |ctx| h.app.settings_ui(ctx, false),
                );
                let mut child = output.lock().unwrap().take().unwrap();
                raster.update_textures(&root.textures_delta);
                raster.update_textures(&child.textures_delta);
                if frame == 2 {
                    if tab == 10 {
                        child.shapes.retain(|s| {
                            !matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().len() == 5 && t.galley.text().as_bytes()[2] == b':')
                        });
                    }
                    raster.buf.fill([0.0, 0.0, 0.0, 1.0]);
                    raster.draw(
                        &h.ctx.tessellate(child.shapes, child.pixels_per_point),
                        child.pixels_per_point,
                    );
                    let mut rgba = Vec::new();
                    raster.to_rgba8(&mut rgba);
                    result.push(rgba);
                }
                raster.free_textures(&root.textures_delta);
                raster.free_textures(&child.textures_delta);
            }
        }
        result
    }

    for scale in [1.0, 1.5, 2.0] {
        let before = draw(16384, scale);
        for limit in [4096, 2048] {
            let after = draw(limit, scale);
            for (tab, (before, after)) in before.iter().zip(&after).enumerate() {
                let max = before
                    .iter()
                    .zip(after)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                let count = before.iter().zip(after).filter(|(a, b)| a != b).count();
                assert!(
                    max <= 1 && count < before.len() / 1000,
                    "设置页 {tab} 在图集上限 {limit}、缩放 {scale} 下出现可见差异：{max}/{count}"
                );
            }
        }
    }
}
