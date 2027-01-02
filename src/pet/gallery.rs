//! 双仔互动动作图鉴：实时 30fps 矢量动画舞台、27 项多行统一风格网格、分类静默开关与「桌面试演 5 秒」。
use crate::auralsle_ai_status::aora_face::{self, BodyShape, ClawdMood};
use crate::extras::settings_segmented;
use crate::paint::{Card, H};
use crate::pet_interact::{PetProp, WeatherOutfit};
use crate::theme::W;
use eframe::egui::{self, Color32};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const DEMO_DURATION_SECS: f32 = 5.0;

static DESKTOP_DEMO: OnceLock<Mutex<Option<(usize, Instant)>>> = OnceLock::new();

fn demo_slot() -> &'static Mutex<Option<(usize, Instant)>> {
    DESKTOP_DEMO.get_or_init(|| Mutex::new(None))
}

/// 触发一次持续 5 秒的桌面真实双仔试演。
pub(crate) fn trigger_desktop_demo(action_id: usize) {
    if let Ok(mut g) = demo_slot().lock() {
        *g = Some((action_id, Instant::now()));
    }
}

/// 查询当前是否有正在进行的桌面试演；返回 `Some((action_id, remaining_secs))`。
pub(crate) fn active_desktop_demo() -> Option<(usize, f32)> {
    let mut g = demo_slot().lock().ok()?;
    let (id, started) = (*g)?;
    let elapsed = started.elapsed().as_secs_f32();
    if elapsed >= DEMO_DURATION_SECS {
        *g = None;
        None
    } else {
        Some((id, (DEMO_DURATION_SECS - elapsed).max(0.0)))
    }
}

/// 在设置页实时舞台中绘制指定互动动作的 30fps 矢量动画场景。
pub(crate) fn draw_pet_interaction_live_scene(
    ui: &egui::Ui,
    stage: egui::Rect,
    action_id: usize,
    t: f64,
) {
    let tf = t as f32;
    let card = Card::new(ui, stage.min, stage);
    let w = stage.width();
    let h = stage.height();
    let cy = h * 0.54;
    let body_r = 14.5_f32;
    let dual_mode = matches!(action_id, 2 | 3 | 7 | 11 | 12 | 13 | 14 | 15 | 16);
    let dx = if dual_mode { w * 0.32 } else { w * 0.44 };
    let ax = w * 0.70;
    let ai_col = Color32::from_rgb(96, 165, 250);

    // 柔和灵动岛微缩剪影（用于扇风、纸飞机、高网速、验证码等朝向参照）
    if matches!(action_id, 0 | 1 | 4 | 5 | 8 | 14 | 23) {
        let isl_x = if action_id == 14 { w * 0.34 } else { w * 0.64 };
        let isl_w = if action_id == 14 { w * 0.32 } else { w * 0.28 };
        let isl_y = if action_id == 14 { h * 0.20 } else { cy - 11.0 };
        let glow_col = if matches!(action_id, 0 | 1) {
            Color32::from_rgba_unmultiplied(251, 191, 36, 55)
        } else {
            Color32::from_rgba_unmultiplied(56, 189, 248, 36)
        };
        card.fill(isl_x - 2.0, isl_y - 2.0, isl_w + 4.0, 26.0, 13.0, glow_col);
        card.fill(isl_x, isl_y, isl_w, 22.0, 11.0, Color32::from_rgb(20, 25, 34));
    }

    let pet_prop = match action_id {
        6 => PetProp::Headphones,
        16 => PetProp::Umbrella,
        20 => PetProp::Desk,
        _ => PetProp::None,
    };
    let pet_y = match action_id {
        13 => cy - (tf * 5.0).sin().abs() * 2.4,
        19 => cy - (tf * 3.2).sin().abs() * 5.5,
        26 => cy + (tf * 8.5).sin() * 1.8,
        6 => cy - (tf * 7.5).sin().abs() * 2.8,
        _ => cy + (tf * 2.4).sin() * 1.2,
    };
    let pet_x = if action_id == 13 {
        w * 0.42 + (tf * 2.2).sin() * 2.0
    } else if action_id == 14 {
        w * 0.22
    } else {
        dx
    };
    let ai_x = if action_id == 13 {
        w * 0.58 - (tf * 2.2).sin() * 2.0
    } else if action_id == 14 {
        w * 0.78
    } else {
        ax
    };

    aora_face::draw_daozai_showcase(
        &card,
        pet_x,
        pet_y,
        body_r,
        t,
        action_id == 26 && ((tf * 0.35) % 1.0) > 0.72,
        pet_prop,
    );

    if dual_mode {
        let ai_mood = match action_id {
            11 | 12 => ClawdMood::Working,
            13 => ClawdMood::Petted,
            14 | 15 => ClawdMood::Happy,
            2 | 3 => ClawdMood::Alert,
            _ => ClawdMood::Idle,
        };
        let ai_y = cy + (tf * 2.8 + 1.0).sin() * 1.4;
        aora_face::draw_ai_agent_mascot(
            &card,
            ai_x,
            ai_y,
            body_r * 0.94,
            BodyShape::Gemini,
            ai_mood,
            tf,
            [-0.8, 0.0],
            ai_col,
            None,
            matches!(action_id, 11 | 12 | 13),
        );
        if action_id == 12 {
            aora_face::draw_ai_agent_mascot(
                &card,
                (ai_x + 22.0).min(w - 16.0),
                ai_y + 1.0,
                body_r * 0.78,
                BodyShape::Clawd,
                ClawdMood::Working,
                tf + 0.7,
                [-0.6, 0.0],
                Color32::from_rgb(249, 115, 22),
                None,
                true,
            );
        }
    }

    draw_action_overlay_effect(&card, pet_x, pet_y, ai_x, cy, body_r, true, action_id, tf);
}

/// 供设置页舞台与桌面实时试演共用的动作特效叠加器。
pub(crate) fn draw_action_overlay_effect(
    card: &Card,
    pet_x: f32,
    pet_y: f32,
    ai_x: f32,
    ai_y: f32,
    body_r: f32,
    toward_right: bool,
    action_id: usize,
    tf: f32,
) {
    match action_id {
        0 => aora_face::draw_mascot_cooling_fan(card, pet_x, pet_y, body_r, toward_right, tf, 1),
        1 => aora_face::draw_mascot_cooling_fan(card, pet_x, pet_y, body_r, toward_right, tf, 2),
        2 => {
            aora_face::draw_daozai_offline_router(card, pet_x, pet_y, body_r, toward_right, tf);
            if (ai_x - pet_x).abs() > 8.0 {
                aora_face::draw_ai_offline_antenna(card, ai_x, ai_y, body_r * 0.94, tf);
            }
        }
        3 => {
            aora_face::draw_daozai_low_battery_charger(card, pet_x, pet_y, body_r, toward_right, tf);
            if (ai_x - pet_x).abs() > 8.0 {
                let pulse = ((tf * 4.5).sin() * 0.5 + 0.5) * 200.0 + 40.0;
                card.painter.line_segment(
                    [card.pos(pet_x + body_r, pet_y + 2.0), card.pos(ai_x - body_r, ai_y + 2.0)],
                    egui::Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(74, 222, 128, pulse as u8)),
                );
            }
        }
        4 => aora_face::draw_daozai_full_battery_flag(card, pet_x, pet_y, body_r, toward_right, tf),
        5 => aora_face::draw_daozai_net_packet_catch(card, pet_x, pet_y, body_r, toward_right, true, tf),
        6 => {
            let dir = if toward_right { 1.0_f32 } else { -1.0_f32 };
            for i in 0..3 {
                let p = (tf * 1.4 + i as f32 * 0.33) % 1.0;
                let nx = pet_x + dir * (14.0 + i as f32 * 6.5) + (p * 6.0).sin() * 2.5;
                let ny = pet_y - 4.0 - p * 18.0;
                let a = ((1.0 - p) * 235.0) as u8;
                let col = match i {
                    0 => Color32::from_rgba_unmultiplied(56, 189, 248, a),
                    1 => Color32::from_rgba_unmultiplied(244, 114, 182, a),
                    _ => Color32::from_rgba_unmultiplied(250, 204, 21, a),
                };
                card.circle(nx, ny, 2.3, col);
                card.painter.line_segment(
                    [card.pos(nx + 2.0, ny), card.pos(nx + 2.0, ny - 6.5)],
                    egui::Stroke::new(1.3_f32, col),
                );
            }
        }
        7 => {
            aora_face::draw_daozai_on_air_sign(card, pet_x, pet_y, body_r, toward_right, tf);
            if (ai_x - pet_x).abs() > 8.0 {
                aora_face::draw_ai_shush_badge(card, ai_x, ai_y, body_r * 0.94, tf);
            }
        }
        8 => aora_face::draw_buddy_oppo_beam(card, pet_x, pet_y, body_r, toward_right, tf),
        9 => aora_face::draw_buddy_muted_ears(card, pet_x, pet_y, body_r, tf),
        10 => aora_face::draw_buddy_loud_waves(card, pet_x, pet_y, body_r, tf),
        11 => aora_face::draw_daozai_waiting_stool(card, pet_x, pet_y, body_r, tf),
        12 => aora_face::draw_daozai_squad_commander(card, pet_x, pet_y, body_r, toward_right, tf),
        13 => {
            let mid_x = if (ai_x - pet_x).abs() > 8.0 { (pet_x + ai_x) * 0.5 } else { pet_x };
            for i in 0..2 {
                let p = (tf * 1.25 + i as f32 * 0.5) % 1.0;
                let hy = pet_y - 12.0 - p * 16.0;
                let hx = mid_x + (i as f32 - 0.5) * 10.0 + (p * 5.0).sin() * 2.0;
                let a = ((1.0 - p) * 240.0) as u8;
                let col = Color32::from_rgba_unmultiplied(244, 114, 182, a);
                card.circle(hx - 2.0, hy, 2.4, col);
                card.circle(hx + 2.0, hy, 2.4, col);
                card.circle(hx, hy + 2.2, 2.0, col);
            }
        }
        14 => {
            let p = (tf * 0.75) % 1.0;
            let dst_x = if (ai_x - pet_x).abs() > 8.0 { ai_x } else { pet_x + if toward_right { 24.0 } else { -24.0 } };
            let px = pet_x + (dst_x - pet_x) * p;
            let py = pet_y - 14.0 - (p * std::f32::consts::PI).sin() * 12.0;
            let plane = vec![
                card.pos(px + 6.5, py),
                card.pos(px - 5.0, py - 3.6),
                card.pos(px - 2.5, py),
                card.pos(px - 5.0, py + 3.6),
            ];
            card.painter.add(egui::Shape::convex_polygon(
                plane,
                Color32::from_rgb(224, 242, 254),
                egui::Stroke::new(1.0_f32, Color32::from_rgb(56, 189, 248)),
            ));
        }
        15 => {
            let p = (tf * 1.1) % 1.0;
            let fx = pet_x - 18.0 + p * 16.0;
            let fy = pet_y - 20.0 + p * 12.0;
            card.fill(fx, fy, 12.0, 14.0, 3.0, Color32::from_rgb(241, 245, 249));
            card.fill(fx + 2.0, fy + 3.5, 8.0, 2.0, 1.0, Color32::from_rgb(56, 189, 248));
            card.fill(fx + 2.0, fy + 7.5, 6.0, 2.0, 1.0, Color32::from_rgb(148, 163, 184));
        }
        16 => {
            let w_idx = ((tf * 0.45) as usize) % 3;
            let outfit = match w_idx {
                0 => WeatherOutfit::RainUmbrella,
                1 => WeatherOutfit::SnowWinter,
                _ => WeatherOutfit::HotSun,
            };
            let tx = if (ai_x - pet_x).abs() > 8.0 { ai_x } else { pet_x };
            let ty = if (ai_x - pet_x).abs() > 8.0 { ai_y } else { pet_y };
            aora_face::draw_ai_weather_accessory(card, tx, ty, body_r * 0.94, outfit, tf);
        }
        17 => aora_face::draw_daozai_hourly_bell(card, pet_x, pet_y, body_r, toward_right, tf),
        18 => aora_face::draw_daozai_water_cup(card, pet_x, pet_y, body_r, toward_right, tf),
        19 => {
            for i in 0..3 {
                let p = (tf * 2.0 + i as f32 * 0.33) % 1.0;
                let sx = pet_x + (i as f32 - 1.0) * 14.0;
                let sy = pet_y - 14.0 - p * 10.0;
                let a = ((1.0 - p) * 230.0) as u8;
                card.circle(sx, sy, 2.2, Color32::from_rgba_unmultiplied(74, 222, 128, a));
            }
        }
        20 => aora_face::draw_daozai_pomo_hourglass(card, pet_x, pet_y, body_r, toward_right, tf),
        21 => aora_face::draw_daozai_schoolbag(card, pet_x, pet_y, body_r, toward_right, tf),
        22 => aora_face::draw_daozai_night_lamp(card, pet_x, pet_y, body_r, toward_right, tf),
        23 => aora_face::draw_daozai_mail_envelope(card, pet_x, pet_y, body_r, toward_right, tf),
        24 => {
            let cyc = (tf * 0.9) % 1.0;
            let rem = if cyc < 0.45 { (0.45 - cyc) / 0.45 } else { 0.0 };
            aora_face::draw_daozai_camera_flash(card, pet_x, pet_y, body_r, toward_right, rem);
        }
        25 => {
            let hk = (((tf * 0.4) as u8) % 3) + 1;
            aora_face::draw_daozai_holiday_charm(card, pet_x, pet_y, body_r, toward_right, hk, tf);
        }
        26 => {
            let z_p = (tf * 1.1) % 1.0;
            let col = Color32::from_rgba_unmultiplied(148, 163, 184, ((1.0 - z_p) * 220.0) as u8);
            card.text(
                pet_x + 16.0 + z_p * 5.0,
                pet_y - 10.0 - z_p * 12.0,
                if ((tf * 0.35) % 1.0) > 0.72 { "zZ" } else { "♪" },
                10.0,
                W::Bold,
                col,
                H::Center,
            );
        }
        _ => {}
    }
}

/// 在「岛仔设置」页渲染双仔互动动作图鉴、分类静默开关、实时矢量舞台与「桌面试演 5s」。
pub(crate) fn draw_pet_interaction_svg_gallery(ui: &mut egui::Ui) {
    struct InteractionSvgItem {
        id: usize,
        cat: u8,
        title: &'static str,
        desc: &'static str,
        icon: egui::ImageSource<'static>,
    }

    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let card_idle = if dark {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::from_rgb(0xe9, 0xec, 0xf2)
    };
    let card_hover = if dark {
        Color32::from_rgb(0x3f, 0x3f, 0x46)
    } else {
        Color32::from_rgb(0xdd, 0xe2, 0xeb)
    };
    let accent = Color32::from_rgb(10, 132, 255);
    let text_idle = if dark {
        Color32::from_gray(215)
    } else {
        Color32::from_rgb(51, 51, 51)
    };
    let sub_text = ui.visuals().weak_text_color();
    let stage_bg = if dark {
        Color32::from_rgb(0x1f, 0x1f, 0x1f)
    } else {
        Color32::from_rgb(0xf0, 0xf2, 0xf6)
    };
    let stage_border = if dark {
        Color32::from_rgb(0x38, 0x38, 0x38)
    } else {
        Color32::from_rgb(0xdc, 0xdf, 0xe6)
    };

    let cat_id = ui.make_persistent_id("pet_interaction_svg_gallery_cat");
    let sel_id = ui.make_persistent_id("pet_interaction_svg_gallery_sel");
    let mut cat: u8 = ctx.data(|d| d.get_temp::<u8>(cat_id).unwrap_or(0));
    let mut sel: usize = ctx.data(|d| d.get_temp::<usize>(sel_id).unwrap_or(0));

    let items: [InteractionSvgItem; 27] = [
        InteractionSvgItem { id: 0, cat: 1, title: "折扇纳凉", desc: "整机功耗偏高或 CPU/GPU 升温时，岛仔拿出 7 骨折扇朝向灵动岛扇风降温", icon: egui::include_image!("../../assets/pet/interactions/cooling_fan.svg") },
        InteractionSvgItem { id: 1, cat: 1, title: "涡轮电风扇", desc: "功耗 ≥ 1.35× 阈值或温度飙升时，自动升级为高速三叶电风扇朝向岛体强力吹风", icon: egui::include_image!("../../assets/pet/interactions/turbo_fan.svg") },
        InteractionSvgItem { id: 2, cat: 1, title: "断网修路由", desc: "检测到网络断开时，岛仔掏出闪烁红灯的路由器，AI仔竖起天线搜信号", icon: egui::include_image!("../../assets/pet/interactions/offline_router.svg") },
        InteractionSvgItem { id: 3, cat: 1, title: "低电递插头", desc: "未插电且电量 ≤ 20% 时，岛仔急切举起充电插头，近距离连线求充电", icon: egui::include_image!("../../assets/pet/interactions/low_battery.svg") },
        InteractionSvgItem { id: 4, cat: 1, title: "满电插红旗", desc: "电池充满 100% 时，岛仔插起满电小旗子并闪现充电光波庆祝", icon: egui::include_image!("../../assets/pet/interactions/full_battery.svg") },
        InteractionSvgItem { id: 5, cat: 1, title: "高速接数据包", desc: "下载或上传网速 ≥ 5 MB/s 时，岛仔举起数据包接住飞驰的流量", icon: egui::include_image!("../../assets/pet/interactions/net_packet.svg") },
        InteractionSvgItem { id: 6, cat: 1, title: "音律律动", desc: "播放音乐或媒体时，岛仔随节拍轻晃并飘出彩色音符", icon: egui::include_image!("../../assets/pet/interactions/music_notes.svg") },
        InteractionSvgItem { id: 7, cat: 1, title: "麦克风 ON AIR", desc: "麦克风开启录音或通话时，岛仔亮起 ON AIR 灯牌，AI仔竖起“嘘”徽章", icon: egui::include_image!("../../assets/pet/interactions/on_air.svg") },
        InteractionSvgItem { id: 8, cat: 1, title: "OPPO 互联波", desc: "OPPO 手机或设备互联同步时，岛仔发射青绿色无线连接光束", icon: egui::include_image!("../../assets/pet/interactions/oppo_beam.svg") },
        InteractionSvgItem { id: 9, cat: 1, title: "静音隔音耳罩", desc: "系统处于静音状态时，岛仔戴上防噪耳罩安静陪伴", icon: egui::include_image!("../../assets/pet/interactions/muted_ears.svg") },
        InteractionSvgItem { id: 10, cat: 1, title: "高音量震波", desc: "系统音量 ≥ 85% 时，岛仔身旁震出高分贝声波纹路", icon: egui::include_image!("../../assets/pet/interactions/loud_waves.svg") },
        InteractionSvgItem { id: 11, cat: 2, title: "久等搬板凳", desc: "AI 任务耗时超过 120 秒时，岛仔搬出小板凳坐等，完成后双仔击掌庆祝", icon: egui::include_image!("../../assets/pet/interactions/long_wait_stool.svg") },
        InteractionSvgItem { id: 12, cat: 2, title: "多路指挥旗", desc: "多路 AI 任务并行时，岛仔举起小旗担任指挥官；有任务报错时精准上前安慰", icon: egui::include_image!("../../assets/pet/interactions/squad_commander.svg") },
        InteractionSvgItem { id: 13, cat: 2, title: "近距离贴贴", desc: "手动把岛仔和 AI仔拖到 36px 以内时，触发爱心贴贴与分小饼干彩蛋", icon: egui::include_image!("../../assets/pet/interactions/cuddle.svg") },
        InteractionSvgItem { id: 14, cat: 2, title: "远距纸飞机", desc: "两只仔相距超过 140px 时，沿灵动岛顶部互扔纸飞机传消息", icon: egui::include_image!("../../assets/pet/interactions/paper_plane.svg") },
        InteractionSvgItem { id: 15, cat: 2, title: "拖文件暂存", desc: "将文件直接拖到岛仔身上即可快速收入暂存架，双击 AI仔可看任务摘要", icon: egui::include_image!("../../assets/pet/interactions/drop_shelf.svg") },
        InteractionSvgItem { id: 16, cat: 2, title: "同步天气装扮", desc: "AI仔与岛仔同步响应天气变化：雨雪撑伞、低温哈气、晴天戴墨镜", icon: egui::include_image!("../../assets/pet/interactions/ai_weather.svg") },
        InteractionSvgItem { id: 17, cat: 3, title: "整点摇铃报时", desc: "每到整点时，岛仔摇响金色小铃铛提醒时间", icon: egui::include_image!("../../assets/pet/interactions/hourly_bell.svg") },
        InteractionSvgItem { id: 18, cat: 3, title: "喝水小水杯", desc: "触发喝水提醒时，岛仔端起水杯催你补水", icon: egui::include_image!("../../assets/pet/interactions/water_cup.svg") },
        InteractionSvgItem { id: 19, cat: 3, title: "久坐伸懒腰", desc: "触发久坐提醒时，岛仔起身做拉伸动作提醒活动筋骨", icon: egui::include_image!("../../assets/pet/interactions/sit_stretch.svg") },
        InteractionSvgItem { id: 20, cat: 3, title: "番茄钟沙漏", desc: "专注番茄钟进行中时，岛仔守着流动沙漏陪你计时", icon: egui::include_image!("../../assets/pet/interactions/pomo_hourglass.svg") },
        InteractionSvgItem { id: 21, cat: 3, title: "课表小书包", desc: "临近课程或课表提醒时，岛仔背起小书包准备上课", icon: egui::include_image!("../../assets/pet/interactions/schoolbag.svg") },
        InteractionSvgItem { id: 22, cat: 3, title: "深夜暖台灯", desc: "23:30 至次日 05:00 深夜时段，岛仔点亮暖光小台灯静静守候", icon: egui::include_image!("../../assets/pet/interactions/night_lamp.svg") },
        InteractionSvgItem { id: 23, cat: 3, title: "验证码信封", desc: "收到邮件验证码时，岛仔举起信封提示，点击即可一键复制验证码", icon: egui::include_image!("../../assets/pet/interactions/mail_envelope.svg") },
        InteractionSvgItem { id: 24, cat: 3, title: "截图闪光灯", desc: "剪贴板捕获新截图或图片时，岛仔举起相机触发咔嚓闪光灯效", icon: egui::include_image!("../../assets/pet/interactions/camera_flash.svg") },
        InteractionSvgItem { id: 25, cat: 3, title: "节日周末挂饰", desc: "圣诞、春节或周末时段，岛仔自动换上对应节日与周末氛围小挂饰", icon: egui::include_image!("../../assets/pet/interactions/holiday_charm.svg") },
        InteractionSvgItem { id: 26, cat: 3, title: "敲字点头打哈欠", desc: "高频打字时岛仔随节奏点头伴奏，连续 15 秒无操作则打个小哈欠", icon: egui::include_image!("../../assets/pet/interactions/typing_rhythm.svg") },
    ];

    let mut g_hdr_unused = false;
    let _ = &mut g_hdr_unused;

    // 分类静默开关 + 全屏自动静默避让（紧凑统一胶囊条）
    let mut mcfg = crate::auralsle_ai_status::config::get();
    let prev_flags = (
        mcfg.mascot_interact_hw_enabled,
        mcfg.mascot_interact_dual_enabled,
        mcfg.mascot_interact_daily_enabled,
        mcfg.mascot_fullscreen_quiet,
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        let chips: [(&str, &mut bool); 4] = [
            ("硬件互动", &mut mcfg.mascot_interact_hw_enabled),
            ("双仔联动", &mut mcfg.mascot_interact_dual_enabled),
            ("日常彩蛋", &mut mcfg.mascot_interact_daily_enabled),
            ("全屏自动静默", &mut mcfg.mascot_fullscreen_quiet),
        ];
        for (lbl, flag) in chips {
            let on = *flag;
            let dot = if on { "●" } else { "○" };
            let btn = egui::Button::new(
                egui::RichText::new(format!("{dot} {}", crate::locale::tx(lbl)))
                    .size(11.5)
                    .color(if on {
                        if dark { Color32::WHITE } else { Color32::from_rgb(24, 28, 36) }
                    } else {
                        sub_text
                    }),
            )
            .fill(card_idle)
            .stroke(egui::Stroke::new(
                1.0_f32,
                if on { accent.gamma_multiply(0.75) } else { stage_border },
            ))
            .corner_radius(egui::CornerRadius::same(12))
            .min_size(egui::vec2(0.0, 26.0));
            if ui.add(btn).clicked() {
                *flag = !*flag;
            }
        }
    });
    if (
        mcfg.mascot_interact_hw_enabled,
        mcfg.mascot_interact_dual_enabled,
        mcfg.mascot_interact_daily_enabled,
        mcfg.mascot_fullscreen_quiet,
    ) != prev_flags
    {
        crate::auralsle_ai_status::config::update(|c| {
            c.mascot_interact_hw_enabled = mcfg.mascot_interact_hw_enabled;
            c.mascot_interact_dual_enabled = mcfg.mascot_interact_dual_enabled;
            c.mascot_interact_daily_enabled = mcfg.mascot_interact_daily_enabled;
            c.mascot_fullscreen_quiet = mcfg.mascot_fullscreen_quiet;
        });
    }
    ui.add_space(6.0);

    let avail_w = ui.available_width().max(220.0);
    let seg_w = ((avail_w - 10.0) / 4.0).clamp(62.0, 118.0);
    let opts: &[(u8, &str)] = &[
        (0, "全部 27"),
        (1, "硬件与岛上 11"),
        (2, "双仔联动 6"),
        (3, "日常彩蛋 10"),
    ];
    if settings_segmented(ui, &mut cat, opts, seg_w) {
        ctx.data_mut(|d| d.insert_temp(cat_id, cat));
    }
    ui.add_space(8.0);

    let filtered: Vec<&InteractionSvgItem> = items
        .iter()
        .filter(|it| cat == 0 || it.cat == cat)
        .collect();
    if !filtered.iter().any(|it| it.id == sel) {
        if let Some(first) = filtered.first() {
            sel = first.id;
            ctx.data_mut(|d| d.insert_temp(sel_id, sel));
        }
    }
    let active_item = items.get(sel).unwrap_or(&items[0]);

    // 实时矢量动画预览舞台（使用原生 Frame 严格撑开高度，彻底杜绝与下方网格重叠）
    let now_t = ui.input(|i| i.time);
    let cat_label = match active_item.cat {
        1 => "硬件与岛上",
        2 => "双仔联动",
        _ => "日常彩蛋",
    };
    let demo_now = active_desktop_demo();
    let anim_w = (avail_w * 0.34).clamp(128.0, 180.0);
    egui::Frame::new()
        .fill(stage_bg)
        .stroke(egui::Stroke::new(1.0_f32, stage_border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width((avail_w - 22.0).max(180.0));
            ui.horizontal(|ui| {
                let (anim_rect, _) =
                    ui.allocate_exact_size(egui::vec2(anim_w, 72.0), egui::Sense::hover());
                if ui.is_rect_visible(anim_rect) {
                    draw_pet_interaction_live_scene(ui, anim_rect, active_item.id, now_t);
                    if crate::bar_layout::animations_enabled() {
                        let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                        ctx.request_repaint_after(Duration::from_millis(fast_ms));
                    }
                }
                let (sep_r, _) = ui.allocate_exact_size(egui::vec2(1.0, 60.0), egui::Sense::hover());
                ui.painter().line_segment(
                    [sep_r.center_top(), sep_r.center_bottom()],
                    egui::Stroke::new(1.0_f32, stage_border),
                );
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.set_width((avail_w - anim_w - 46.0).max(110.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(crate::locale::tx(active_item.title))
                                .size(13.0)
                                .strong()
                                .color(if dark { Color32::WHITE } else { Color32::from_rgb(28, 32, 40) }),
                        );
                        ui.label(
                            egui::RichText::new(format!("· {}", crate::locale::tx(cat_label)))
                                .size(11.5)
                                .color(accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let is_this_demo = demo_now.is_some_and(|(id, _)| id == active_item.id);
                            let btn_txt = if let Some((id, rem)) = demo_now {
                                if id == active_item.id {
                                    format!("{} {:.1}s", crate::locale::tx("试演中"), rem)
                                } else {
                                    crate::locale::tx("桌面试演 5s")
                                }
                            } else {
                                crate::locale::tx("桌面试演 5s")
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(btn_txt)
                                    .size(11.5)
                                    .color(Color32::WHITE),
                            )
                            .fill(if is_this_demo {
                                Color32::from_rgb(16, 185, 129)
                            } else {
                                accent
                            })
                            .corner_radius(egui::CornerRadius::same(6))
                            .min_size(egui::vec2(0.0, 26.0));
                            if ui.add(btn).clicked() {
                                trigger_desktop_demo(active_item.id);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(crate::locale::tx(active_item.desc))
                                .size(11.5)
                                .color(sub_text),
                        )
                        .wrap(),
                    );
                });
            });
        });

    ui.add_space(8.0);

    // 等宽网格：默认收起仅一排显示，可随时展开查看全部 27 项
    let gap = 6.0_f32;
    let cols: usize = if avail_w >= 540.0 {
        6
    } else if avail_w >= 410.0 {
        5
    } else if avail_w >= 300.0 {
        4
    } else {
        3
    };
    let expand_id = egui::Id::new("pet_interaction_gallery_expanded");
    let mut grid_expanded = ctx.data_mut(|d| d.get_temp::<bool>(expand_id).unwrap_or(false));
    let can_collapse = filtered.len() > cols;
    let visible_len = if can_collapse && !grid_expanded {
        cols
    } else {
        filtered.len()
    };
    let rows = (visible_len + cols - 1) / cols;
    let cell_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(58.0);
    let cell_h = 64.0_f32;
    let grid_h = (rows as f32) * cell_h + (rows.saturating_sub(1) as f32) * gap;

    let (grid_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, grid_h), egui::Sense::hover());
    for (idx, item) in filtered.iter().take(visible_len).enumerate() {
        let row = idx / cols;
        let col = idx % cols;
        let rx = grid_rect.left() + col as f32 * (cell_w + gap);
        let ry = grid_rect.top() + row as f32 * (cell_h + gap);
        let rect = egui::Rect::from_min_size(egui::pos2(rx, ry), egui::vec2(cell_w, cell_h));
        let resp = ui.interact(
            rect,
            ui.id().with(("pet_interaction_svg_cell", item.id)),
            egui::Sense::click(),
        );
        if resp.clicked() {
            sel = item.id;
            ctx.data_mut(|d| d.insert_temp(sel_id, sel));
        }
        let selected = item.id == sel;
        let fill = if selected {
            accent
        } else if resp.hovered() {
            card_hover
        } else {
            card_idle
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        let bob = if selected || resp.hovered() {
            ((now_t as f32) * 5.0 + item.id as f32).sin() * 1.6
        } else {
            0.0
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 23.0 + bob),
            egui::vec2(32.0, 32.0),
        );
        egui::Image::new(item.icon.clone()).paint_at(ui, icon_rect);
        ui.painter().text(
            egui::pos2(rect.center().x, rect.bottom() - 10.5),
            egui::Align2::CENTER_CENTER,
            crate::locale::tx(item.title),
            egui::FontId::proportional(if cell_w < 78.0 { 9.5 } else { 10.2 }),
            if selected { Color32::WHITE } else { text_idle },
        );
        resp.on_hover_text(format!(
            "{}\n{}",
            crate::locale::tx(item.title),
            crate::locale::tx(item.desc)
        ));
    }
    if can_collapse {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let toggle_txt = if grid_expanded {
                format!("{} ▴", crate::locale::tx("收起图鉴"))
            } else {
                format!("{} ({}) ▾", crate::locale::tx("展开全部"), filtered.len())
            };
            let btn = egui::Button::new(
                egui::RichText::new(toggle_txt)
                    .size(12.0)
                    .color(if grid_expanded { sub_text } else { text_idle }),
            )
            .fill(card_idle)
            .corner_radius(egui::CornerRadius::same(6));
            if ui.add_sized(egui::vec2(avail_w, 26.0), btn).clicked() {
                grid_expanded = !grid_expanded;
                ctx.data_mut(|d| d.insert_temp(expand_id, grid_expanded));
            }
        });
    }
}
