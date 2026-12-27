//! 局域网快传灵动岛页面 (`LAN_SHARE_PAGE = 18`) 与设置面板 (`设备 → 局域网快传`)。

use super::protocol::{default_receive_dir, format_bytes, DEFAULT_HTTP_PORT};
use super::qr::{paint_qr, QrMatrix};
use super::{
    bound_port, config, detected_interface_labels, firewall_allowed, fix_firewall_async,
    is_running, is_scanning_lan, last_error, mobile_base_url, mobile_client_count, mobile_url,
    online_peers, open_folder_or_file, pair_peer_async, pairing_pin, probe_manual_peer_async,
    push_current_clipboard_now, refresh_ips, regenerate_mobile_token, regenerate_pin,
    restart_server, scan_lan_async, selected_target, send_files_to_selected, set_selected_target,
    transfers, unpair_peer, update_config,
};
use crate::app::{App, Cmd, Env, LAN_SHARE_PAGE, PW};
use crate::extras::{
    setting_row, settings_card, settings_control_row_right, settings_expand_header,
    settings_label, settings_subpanel, twinkle_button, twinkle_card_break,
};
use crate::locale::tx;
use crate::paint::{Card, H};
use crate::settings_theme::color as settings_color;
use crate::theme::{self, W};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::path::PathBuf;

fn cached_qr(ctx: &egui::Context, url: &str) -> Option<QrMatrix> {
    let key = egui::Id::new("auraisle_lan_share_qr_cache");
    if let Some((cached_url, cached_mat)) = ctx.data(|d| d.get_temp::<(String, QrMatrix)>(key)) {
        if cached_url == url {
            return Some(cached_mat);
        }
    }
    let mat = QrMatrix::encode(url.as_bytes())?;
    ctx.data_mut(|d| d.insert_temp(key, (url.to_owned(), mat.clone())));
    Some(mat)
}

fn spawn_pick_send_files() {
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-pick-files".into())
        .spawn(|| {
            #[cfg(windows)]
            if let Ok(files) = crate::system::pick_files_for("选择要发送到局域网设备的文件", true) {
                if !files.is_empty() {
                    send_files_to_selected(&files);
                }
            }
            #[cfg(target_os = "linux")]
            {
                if let Ok(out) = std::process::Command::new("zenity")
                    .args(["--file-selection", "--multiple", "--separator=\n"])
                    .output()
                {
                    if out.status.success() {
                        let files: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .filter(|l| !l.trim().is_empty())
                            .map(PathBuf::from)
                            .collect();
                        if !files.is_empty() {
                            send_files_to_selected(&files);
                        }
                    }
                }
            }
        });
}

fn spawn_pick_receive_folder() {
    let _ = std::thread::Builder::new()
        .name("auralsle-lan-pick-dir".into())
        .spawn(|| {
            #[cfg(windows)]
            if let Ok(Some(dir)) = crate::system::pick_folder_for("选择局域网快传文件接收目录") {
                update_config(|c| c.receive_dir = dir.to_string_lossy().into_owned());
            }
            #[cfg(target_os = "linux")]
            {
                if let Ok(out) = std::process::Command::new("zenity")
                    .args(["--file-selection", "--directory"])
                    .output()
                {
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                        if !s.is_empty() {
                            update_config(|c| c.receive_dir = s);
                        }
                    }
                }
            }
        });
}

/// 灵动岛独立「局域网快传」页面 (`LAN_SHARE_PAGE = 18`)。
/// 布局严格控制在 x = 28..392、y = 32..210 之间，避开顶栏、两侧翻页箭头与底栏页签。
pub(crate) fn draw_lan_share_page(app: &mut App, c: &Card, _env: &Env, cmds: &mut Vec<Cmd>) {
    let ctx = c.ui.ctx().clone();
    let cfg = config();
    let running = is_running();
    let url = mobile_url();
    let pin = pairing_pin();
    let mob_cnt = mobile_client_count();
    let peers = online_peers();
    let txs = transfers();
    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
    let ink = app
        .island_palette()
        .map_or(theme::WHITE, |p| Color32::from_rgb(p.ink[0], p.ink[1], p.ink[2]));
    let dim = ink.gamma_multiply(0.62);
    let card_bg = Color32::from_white_alpha(14);
    let card_bd = Color32::from_white_alpha(26);

    let y0 = 12.0_f32; // c 已通过 c_body 下移 22.0，此处相对坐标 12..216 对应面板 y=34..238，紧贴底栏无留白
    let card_h = 204.0_f32;

    // ── 左侧卡片：手机扫码二维码 + IP:Port + 配对码 + 快捷操作 ──
    let lx = 38.0_f32;
    let lw = 122.0_f32;
    c.fill(lx, y0, lw, card_h, 13.0, card_bg);
    c.stroke(lx, y0, lw, card_h, 13.0, 0.7, card_bd);

    let qr_size = 104.0_f32;
    let qr_local = Rect::from_min_size(
        Pos2::new(lx + (lw - qr_size) * 0.5, y0 + 10.0),
        Vec2::new(qr_size, qr_size),
    );
    let qr_screen = c.rect(qr_local.min.x, qr_local.min.y, qr_size, qr_size);
    if running {
        if let Some(qr) = cached_qr(&ctx, &url) {
            let qr_from = crate::skin_paint::shape_count(&ctx, c.painter.layer_id());
            paint_qr(
                &c.painter,
                qr_screen,
                &qr,
                Color32::from_rgb(18, 22, 30),
                Color32::WHITE,
                7.0 * c.s,
            );
            let qr_to = crate::skin_paint::shape_count(&ctx, c.painter.layer_id());
            if qr_to > qr_from {
                app.panel_keep_ranges.push((qr_from, qr_to));
            }
        }
    } else {
        c.painter.rect_filled(qr_screen, 7.0 * c.s, Color32::from_white_alpha(18));
        c.centered_text(
            lx + lw * 0.5,
            qr_local.center().y,
            &tx("服务未启动"),
            9.2,
            theme::W::Semibold,
            dim,
            H::Center,
        );
    }

    let addr_txt = format!("{}:{}", super::runtime().active_ip(), bound_port());
    c.centered_text(lx + lw * 0.5, y0 + 127.0, &addr_txt, 8.5, W::Semibold, ink, H::Center);

    let pin_txt = format!("{} {pin}", tx("配对码"));
    c.fill(lx + 14.0, y0 + 138.0, lw - 28.0, 19.0, 9.5, Color32::from_rgba_unmultiplied(56, 189, 248, 26));
    c.stroke(lx + 14.0, y0 + 138.0, lw - 28.0, 19.0, 9.5, 0.7, Color32::from_rgba_unmultiplied(125, 211, 252, 72));
    c.centered_text(
        lx + lw * 0.5,
        y0 + 147.5,
        &pin_txt,
        8.4,
        W::Bold,
        Color32::from_rgb(125, 211, 252),
        H::Center,
    );

    // 底部双按钮：复制链接 / 选文件
    let btn_y = y0 + 167.0;
    let btn_h = 25.0;
    let btn_w = (lw - 18.0) * 0.5;
    let b1 = c
        .hit(lx + 7.0, btn_y, btn_w, btn_h, "lan-copy-url")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let b2 = c
        .hit(lx + 7.0 + btn_w + 4.0, btn_y, btn_w, btn_h, "lan-pick-send")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    c.fill(
        lx + 7.0,
        btn_y,
        btn_w,
        btn_h,
        8.0,
        if b1.hovered() {
            Color32::from_white_alpha(38)
        } else {
            Color32::from_white_alpha(22)
        },
    );
    c.centered_text(lx + 7.0 + btn_w * 0.5, btn_y + btn_h * 0.5, &tx("复制链接"), 8.1, W::Semibold, ink, H::Center);
    c.fill(
        lx + 7.0 + btn_w + 4.0,
        btn_y,
        btn_w,
        btn_h,
        8.0,
        if b2.hovered() { acc.gamma_multiply(0.95) } else { acc.gamma_multiply(0.78) },
    );
    c.centered_text(
        lx + 7.0 + btn_w + 4.0 + btn_w * 0.5,
        btn_y + btn_h * 0.5,
        &tx("发文件"),
        8.1,
        W::Semibold,
        Color32::WHITE,
        H::Center,
    );
    if b1.clicked() {
        cmds.push(Cmd::Copy(url));
        app.say(tx("已复制手机扫码链接"));
    }
    if b2.clicked() {
        spawn_pick_send_files();
    }

    // ── 右侧卡片：子页签（设备与发送 / 传输记录）+ 在线设备 + 进度/拖放区 ──
    let rx = 166.0_f32;
    let rw = PW - 38.0 - rx; // 216.0（严格避开两侧切页箭头 < / >）
    c.fill(rx, y0, rw, card_h, 13.0, card_bg);
    c.stroke(rx, y0, rw, card_h, 13.0, 0.7, card_bd);

    let sub_id = egui::Id::new("auraisle_lan_island_subtab");
    let mut sub_tab = ctx.data(|d| d.get_temp::<u8>(sub_id).unwrap_or(0)).min(1);

    let seg_x = rx + 8.0;
    let seg_y = y0 + 9.0;
    let seg_w = 114.0;
    let seg_h = 21.0;
    c.fill(seg_x, seg_y, seg_w, seg_h, 8.0, Color32::from_white_alpha(14));
    for (ti, lbl) in [(0u8, "设备与发送"), (1u8, "传输记录")] {
        let tw = (seg_w - 4.0) * 0.5;
        let tx0 = seg_x + 2.0 + ti as f32 * tw;
        let hit = c
            .hit(tx0, seg_y + 2.0, tw, seg_h - 4.0, ("lan-subtab", ti))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = sub_tab == ti;
        if active {
            c.fill(tx0, seg_y + 2.0, tw, seg_h - 4.0, 6.5, acc.gamma_multiply(0.85));
        } else if hit.hovered() {
            c.fill(tx0, seg_y + 2.0, tw, seg_h - 4.0, 6.5, Color32::from_white_alpha(20));
        }
        c.centered_text(
            tx0 + tw * 0.5,
            seg_y + seg_h * 0.5,
            &tx(lbl),
            8.2,
            W::Semibold,
            if active { Color32::WHITE } else { dim },
            H::Center,
        );
        if hit.clicked() {
            sub_tab = ti;
            ctx.data_mut(|d| d.insert_temp(sub_id, ti));
        }
    }

    // 右上角：剪贴板同步开关胶囊 + 在线手机数
    let sync_w = 52.0_f32;
    let sync_x = rx + rw - sync_w - 8.0;
    let sync_hit = c
        .hit(sync_x, seg_y, sync_w, seg_h, "lan-toggle-clipsync")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let sync_on = cfg.clipboard_sync_enabled;
    c.fill(
        sync_x,
        seg_y,
        sync_w,
        seg_h,
        8.0,
        if sync_on {
            Color32::from_rgba_unmultiplied(16, 185, 129, 72)
        } else {
            Color32::from_white_alpha(16)
        },
    );
    c.centered_text(
        sync_x + sync_w * 0.5,
        seg_y + seg_h * 0.5,
        &tx(if sync_on { "同步开" } else { "同步关" }),
        7.9,
        W::Semibold,
        if sync_on {
            Color32::from_rgb(110, 231, 183)
        } else {
            dim
        },
        H::Center,
    );
    if sync_hit.clicked() {
        update_config(|c| c.clipboard_sync_enabled = !c.clipboard_sync_enabled);
        app.say(tx(if !sync_on {
            "已开启局域网剪贴板同步"
        } else {
            "已暂停局域网剪贴板同步"
        }));
    }

    let mob_txt = format!("📱{mob_cnt}");
    c.centered_text(sync_x - 16.0, seg_y + seg_h * 0.5, &mob_txt, 8.2, W::Semibold, if mob_cnt > 0 { Color32::from_rgb(110, 231, 183) } else { dim }, H::Center);

    let body_y = y0 + 38.0;
    if sub_tab == 0 {
        let cur_target = selected_target();
        let row_h = 24.5_f32;
        let row_gap = 4.5_f32;
        let max_rows = 4usize;

        // 第 0 行：手机 / 全部已配对中转
        let all_sel = cur_target.is_none();
        let r0 = c
            .hit(rx + 8.0, body_y, rw - 16.0, row_h, "lan-target-all")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        c.fill(
            rx + 8.0,
            body_y,
            rw - 16.0,
            row_h,
            8.0,
            if all_sel {
                acc.gamma_multiply(0.32)
            } else if r0.hovered() {
                Color32::from_white_alpha(20)
            } else {
                Color32::from_white_alpha(10)
            },
        );
        if all_sel {
            c.stroke(rx + 8.0, body_y, rw - 16.0, row_h, 8.0, 0.9, acc.gamma_multiply(0.85));
        }
        c.circle(rx + 19.0, body_y + row_h * 0.5, 3.3, if running { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(245, 158, 11) });
        c.centered_text(rx + 28.0, body_y + row_h * 0.5, &tx("仅发送到手机（快传队列）"), 8.6, W::Semibold, ink, H::Left);
        if r0.clicked() {
            set_selected_target(None);
        }

        // 在线发现的其他 PC（最多展示 3 行 + 内联配对码输入）
        let pair_open_id = egui::Id::new("auraisle_lan_pair_target");
        let pair_pin_id = egui::Id::new("auraisle_lan_pair_pin");
        let pair_target = ctx.data(|d| d.get_temp::<Option<String>>(pair_open_id).flatten());
        let mut pair_pin_buf = ctx.data(|d| d.get_temp::<String>(pair_pin_id).unwrap_or_default());

        let mut row_i = 1usize;
        for peer in peers.iter().take(max_rows - 1) {
            let py = body_y + row_i as f32 * (row_h + row_gap);
            let is_trusted = cfg.trusted_peers.iter().any(|t| t.id == peer.id);
            let is_sel = cur_target.as_deref() == Some(peer.id.as_str());
            let pr = c
                .hit(rx + 8.0, py, rw - 16.0 - if is_trusted { 0.0 } else { 44.0 }, row_h, ("lan-peer", &peer.id))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                rx + 8.0,
                py,
                rw - 16.0,
                row_h,
                8.0,
                if is_sel {
                    acc.gamma_multiply(0.32)
                } else if pr.hovered() {
                    Color32::from_white_alpha(18)
                } else {
                    Color32::from_white_alpha(10)
                },
            );
            c.circle(
                rx + 19.0,
                py + row_h * 0.5,
                3.2,
                if is_trusted {
                    Color32::from_rgb(52, 211, 153)
                } else {
                    Color32::from_rgb(251, 191, 36)
                },
            );
            let os_tag = match peer.os.as_str() {
                "Windows" => "Win",
                "macOS" => "Mac",
                other => other,
            };
            if is_trusted {
                let os_w = c.text_w(os_tag, 7.2, W::Semibold) + 10.0;
                let os_x = rx + rw - 14.0 - os_w;
                c.fill(os_x, py + (row_h - 14.0) * 0.5, os_w, 14.0, 7.0, Color32::from_white_alpha(18));
                c.centered_text(os_x + os_w * 0.5, py + row_h * 0.5, os_tag, 7.2, W::Semibold, dim, H::Center);
                let name_fit = c.fit(&peer.name, 8.4, W::Semibold, (rw - 48.0 - os_w).max(40.0));
                c.centered_text(rx + 28.0, py + row_h * 0.5, &name_fit, 8.4, W::Semibold, ink, H::Left);
                if pr.clicked() {
                    set_selected_target(Some(peer.id.clone()));
                }
            } else {
                let name_fit = c.fit(&peer.name, 8.4, W::Semibold, (rw - 94.0).max(40.0));
                c.centered_text(rx + 28.0, py + row_h * 0.5, &name_fit, 8.4, W::Semibold, ink, H::Left);
                let pbtn = c
                    .hit(rx + rw - 58.0, py + 3.5, 46.0, row_h - 7.0, ("lan-pair-btn", &peer.id))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                c.fill(rx + rw - 58.0, py + 3.5, 46.0, row_h - 7.0, 6.0, acc.gamma_multiply(0.45));
                c.centered_text(rx + rw - 35.0, py + row_h * 0.5, &tx("免密连"), 7.8, W::Semibold, Color32::WHITE, H::Center);
                if pbtn.clicked() {
                    super::request_passwordless_peer_pair_async(peer.addr.clone());
                }
            }
            row_i += 1;
        }

        if peers.is_empty() {
            let scanning = is_scanning_lan();
            c.text(
                rx + 12.0,
                body_y + row_h + 20.0,
                &tx(if scanning {
                    "正在扫描局域网设备…"
                } else {
                    "暂未发现其他灵屿电脑，手机可直接扫码"
                }),
                7.9,
                W::Regular,
                dim,
                H::Left,
            );
            let sbtn = c
                .hit(rx + rw - 50.0, body_y + row_h + 9.0, 42.0, 18.0, "lan-island-scan")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                rx + rw - 50.0,
                body_y + row_h + 9.0,
                42.0,
                18.0,
                6.0,
                if sbtn.hovered() {
                    Color32::from_white_alpha(32)
                } else {
                    Color32::from_white_alpha(18)
                },
            );
            c.centered_text(
                rx + rw - 29.0,
                body_y + row_h + 18.0,
                &tx(if scanning { "扫描中" } else { "扫描" }),
                7.6,
                W::Semibold,
                ink,
                H::Center,
            );
            if sbtn.clicked() && !scanning {
                scan_lan_async();
            }
        }

        // 底部区域：待审批免密连接 / 内联配对码输入 / 实时进度条 / 拖放发送引导 + 推送剪贴板按钮
        let foot_y = y0 + card_h - 48.0;
        let foot_h = 40.0;
        let pending_mob_pair = super::pending_trust_requests().into_iter().next().map(|r| (r.id, r.name, false));
        let pending_pc_pair = super::pending_peer_pair_requests().into_iter().next().map(|r| (r.id, r.name, true));
        let inline_pair = pending_mob_pair.or(pending_pc_pair);
        if let Some((req_id, req_name, is_pc)) = inline_pair {
            c.fill(rx + 8.0, foot_y, rw - 16.0, foot_h, 9.0, Color32::from_rgba_unmultiplied(16, 185, 129, 34));
            c.stroke(rx + 8.0, foot_y, rw - 16.0, foot_h, 9.0, 0.85, Color32::from_rgba_unmultiplied(52, 211, 153, 140));
            let title_lbl = c.fit(&format!("{} {}", req_name, tx("请求免密")), 8.1, W::Semibold, 108.0);
            c.text(rx + 15.0, foot_y + 16.0, &title_lbl, 8.1, W::Semibold, ink, H::Left);
            c.text(rx + 15.0, foot_y + 29.0, &tx(if is_pc { "电脑免密互联" } else { "手机免密互联" }), 7.4, W::Regular, dim, H::Left);
            let ok_hit = c.hit(rx + rw - 88.0, foot_y + 9.0, 38.0, 22.0, ("lan-ap-ok", &req_id)).on_hover_cursor(egui::CursorIcon::PointingHand);
            let no_hit = c.hit(rx + rw - 46.0, foot_y + 9.0, 34.0, 22.0, ("lan-ap-no", &req_id)).on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(rx + rw - 88.0, foot_y + 9.0, 38.0, 22.0, 6.5, Color32::from_rgba_unmultiplied(16, 185, 129, 175));
            c.centered_text(rx + rw - 69.0, foot_y + 20.0, &tx("同意"), 7.9, W::Bold, Color32::WHITE, H::Center);
            c.fill(rx + rw - 46.0, foot_y + 9.0, 34.0, 22.0, 6.5, Color32::from_white_alpha(26));
            c.centered_text(rx + rw - 29.0, foot_y + 20.0, &tx("拒绝"), 7.8, W::Semibold, ink, H::Center);
            if ok_hit.clicked() {
                super::approve_pair_request(&req_id, is_pc);
            } else if no_hit.clicked() {
                super::reject_pair_request(&req_id, is_pc);
            }
        } else if let Some(ref target_addr) = pair_target {
            let area_r = c.rect(rx + 8.0, foot_y, rw - 16.0, foot_h);
            c.painter.rect_filled(area_r, 8.0 * c.s, Color32::from_white_alpha(18));
            let edit_r = c.rect(rx + 14.0, foot_y + 10.0, 108.0, 20.0);
            let mut pin_ui = egui::Ui::new(
                c.ui.ctx().clone(),
                egui::Id::new("lan-pair-pin-ui"),
                egui::UiBuilder::new()
                    .max_rect(edit_r)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .layer_id(c.painter.layer_id())
                    .style(c.ui.style().clone()),
            );
            pin_ui.set_clip_rect(edit_r.expand2(egui::vec2(2.0, 2.0)).intersect(c.painter.clip_rect()));
            pin_ui.set_opacity(c.painter.opacity());
            pin_ui.visuals_mut().text_cursor.blink = true;
            pin_ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(1.6_f32, theme::WHITE);
            let mut resp = pin_ui.add(
                egui::TextEdit::singleline(&mut pair_pin_buf)
                    .id(egui::Id::new("lan-pair-pin-input"))
                    .hint_text(tx("输入 6 位配对码"))
                    .char_limit(6)
                    .desired_width(edit_r.width()),
            );
            resp = resp.on_hover_text(target_addr);
            if resp.changed() {
                pair_pin_buf.retain(|ch| ch.is_ascii_digit());
                ctx.data_mut(|d| d.insert_temp(pair_pin_id, pair_pin_buf.clone()));
            }
            let ok_hit = c.hit(rx + 128.0, foot_y + 9.0, 42.0, 22.0, "lan-pair-ok").on_hover_cursor(egui::CursorIcon::PointingHand);
            let cancel_hit = c.hit(rx + 174.0, foot_y + 9.0, 34.0, 22.0, "lan-pair-cancel").on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(rx + 128.0, foot_y + 9.0, 42.0, 22.0, 6.5, acc.gamma_multiply(0.85));
            c.centered_text(rx + 149.0, foot_y + 20.0, &tx("确认"), 8.0, W::Semibold, Color32::WHITE, H::Center);
            c.fill(rx + 174.0, foot_y + 9.0, 34.0, 22.0, 6.5, Color32::from_white_alpha(24));
            c.centered_text(rx + 191.0, foot_y + 20.0, &tx("取消"), 8.0, W::Semibold, ink, H::Center);
            if ok_hit.clicked() && pair_pin_buf.len() == 6 {
                pair_peer_async(target_addr.clone(), pair_pin_buf.clone());
                ctx.data_mut(|d| {
                    d.insert_temp(pair_open_id, None::<String>);
                    d.insert_temp(pair_pin_id, String::new());
                });
            } else if cancel_hit.clicked() {
                ctx.data_mut(|d| d.insert_temp(pair_open_id, None::<String>));
            }
        } else if let Some(active_tx) = txs.iter().find(|t| t.status == "active") {
            let pct = if active_tx.total > 0 {
                (active_tx.done as f32 / active_tx.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            c.fill(rx + 8.0, foot_y, rw - 16.0, foot_h, 9.0, Color32::from_white_alpha(12));
            let sname = c.fit(&active_tx.name, 8.0, W::Semibold, 96.0);
            let dir_txt = if active_tx.direction == "in" { "接收" } else { "发送" };
            let spd_txt = if active_tx.speed_bps > 0 {
                format!(" · {}/s", format_bytes(active_tx.speed_bps))
            } else {
                String::new()
            };
            c.text(rx + 15.0, foot_y + 15.0, &format!("{} {sname}", tx(dir_txt)), 8.0, W::Semibold, ink, H::Left);
            let can_cancel = active_tx.direction == "out";
            let pct_x = if can_cancel { rx + rw - 32.0 } else { rx + rw - 15.0 };
            c.text(pct_x, foot_y + 15.0, &format!("{}%{spd_txt}", (pct * 100.0).round() as u32), 7.7, W::Semibold, acc, H::Right);
            if can_cancel {
                let cx_hit = c
                    .hit(rx + rw - 28.0, foot_y + 5.0, 16.0, 16.0, ("lan-tx-cancel", &active_tx.id))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                c.centered_text(rx + rw - 20.0, foot_y + 13.0, "×", 10.5, W::Bold, Color32::from_rgb(248, 113, 113), H::Center);
                if cx_hit.clicked() {
                    super::cancel_transfer(&active_tx.id);
                }
            }
            c.fill(rx + 15.0, foot_y + 25.5, rw - 30.0, 5.5, 2.75, Color32::from_white_alpha(24));
            let fw = ((rw - 30.0) * pct).max(6.0);
            c.fill(rx + 15.0, foot_y + 25.5, fw, 5.5, 2.75, acc);
        } else {
            c.fill(rx + 8.0, foot_y, rw - 16.0, foot_h, 9.0, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 24));
            c.stroke(rx + 8.0, foot_y, rw - 16.0, foot_h, 9.0, 0.7, acc.gamma_multiply(0.45));
            c.text(rx + 15.0, foot_y + 15.5, &tx("拖入文件到此页直传"), 8.3, W::Semibold, ink, H::Left);
            c.text(rx + 15.0, foot_y + 29.0, &tx("支持 PC 与手机双向收发"), 7.5, W::Regular, dim, H::Left);
            let push_w = 68.0_f32;
            let push_hit = c
                .hit(rx + rw - 14.0 - push_w, foot_y + 9.0, push_w, 22.0, "lan-push-clip")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                rx + rw - 14.0 - push_w,
                foot_y + 9.0,
                push_w,
                22.0,
                7.0,
                if push_hit.hovered() {
                    Color32::from_white_alpha(38)
                } else {
                    Color32::from_white_alpha(22)
                },
            );
            c.centered_text(
                rx + rw - 14.0 - push_w * 0.5,
                foot_y + 20.0,
                &tx("推剪贴板"),
                7.9,
                W::Semibold,
                ink,
                H::Center,
            );
            if push_hit.clicked() {
                if let Some(latest) = app.clipboard.latest_clip_text() {
                    push_current_clipboard_now(&latest);
                } else {
                    app.say(tx("剪贴板暂无可推送内容"));
                }
            }
        }
    } else {
        // Tab 1: 传输记录
        if txs.is_empty() {
            c.centered_text(
                rx + rw * 0.5,
                body_y + 56.0,
                &tx("暂无传输记录"),
                9.2,
                W::Semibold,
                dim,
                H::Center,
            );
            let open_dir_hit = c
                .hit(rx + rw * 0.5 - 42.0, body_y + 78.0, 84.0, 23.0, "lan-open-recv-empty")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(rx + rw * 0.5 - 42.0, body_y + 78.0, 84.0, 23.0, 7.0, Color32::from_white_alpha(22));
            c.centered_text(rx + rw * 0.5, body_y + 89.5, &tx("打开接收目录"), 8.0, W::Semibold, ink, H::Center);
            if open_dir_hit.clicked() {
                let dir = cfg.effective_receive_dir();
                let _ = std::fs::create_dir_all(&dir);
                open_folder_or_file(&dir);
            }
        } else {
            let row_h = 22.0_f32;
            for (idx, item) in txs.iter().take(6).enumerate() {
                let ty = body_y + idx as f32 * (row_h + 3.5);
                c.fill(rx + 8.0, ty, rw - 16.0, row_h, 6.5, Color32::from_white_alpha(12));
                let arrow = if item.direction == "in" { "↓" } else { "↑" };
                let col = match item.status.as_str() {
                    "done" => Color32::from_rgb(52, 211, 153),
                    "error" => Color32::from_rgb(248, 113, 113),
                    _ => acc,
                };
                c.centered_text(rx + 15.0, ty + row_h * 0.5, arrow, 8.8, W::Bold, col, H::Left);
                let short_name = c.fit(&item.name, 8.1, W::Semibold, (rw - 76.0).max(48.0));
                c.centered_text(rx + 25.0, ty + row_h * 0.5, &short_name, 8.1, W::Semibold, ink, H::Left);
                if let Some(ref pstr) = item.path {
                    let oh = c
                        .hit(rx + rw - 42.0, ty + 2.0, 30.0, row_h - 4.0, ("lan-tx-open", &item.id))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    c.centered_text(rx + rw - 27.0, ty + row_h * 0.5, &tx("打开"), 7.7, W::Semibold, acc, H::Center);
                    if oh.clicked() {
                        open_folder_or_file(&PathBuf::from(pstr));
                    }
                } else {
                    c.centered_text(rx + rw - 14.0, ty + row_h * 0.5, &format_bytes(item.total), 7.5, W::Regular, dim, H::Right);
                }
            }
        }
    }
}

/// 设置中心「设备 → 局域网快传」面板 (`tab 20`, `dev_sub_tab = 2`)。
pub(crate) fn draw_lan_share_settings(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut mcfg = crate::auralsle_ai_status::config::get();
    let mut lcfg = config();
    let mut cfg_dirty = false;
    let running = is_running();
    let url = mobile_url();
    let base_url = mobile_base_url();
    let pin = pairing_pin();
    let peers = online_peers();
    let dim_col = settings_color(&ctx, Color32::from_gray(172), Color32::from_gray(90));
    let ok_col = Color32::from_rgb(52, 211, 153);
    let err_col = Color32::from_rgb(248, 113, 113);

    // Card 1: 服务状态与手机扫码
    settings_label(ui, "服务状态与手机扫码");
    settings_card(ui, |ui| {
        let prev_en = mcfg.mod_lan_share_enabled;
        setting_row(
            ui,
            "启用局域网快传",
            "同局域网 PC 与手机扫码互传文件、共享图文剪贴板",
            &mut mcfg.mod_lan_share_enabled,
        );
        if mcfg.mod_lan_share_enabled != prev_en {
            let nv = mcfg.mod_lan_share_enabled;
            crate::auralsle_ai_status::config::update(|c| c.mod_lan_share_enabled = nv);
        }
        twinkle_card_break(ui);
        setting_row(
            ui,
            "在展开岛显示快传页",
            "关闭后仅隐藏岛页标签，后台扫码与同步服务仍按上方开关运行",
            &mut mcfg.lan_share_page_visible,
        );
        if mcfg.lan_share_page_visible != crate::auralsle_ai_status::config::get().lan_share_page_visible {
            let nv = mcfg.lan_share_page_visible;
            crate::auralsle_ai_status::config::update(|c| c.lan_share_page_visible = nv);
        }
        twinkle_card_break(ui);

        settings_control_row_right(ui, "本机设备名称", |ui| {
            let resp = ui.add_sized(
                [180.0, 26.0],
                egui::TextEdit::singleline(&mut lcfg.device_name).char_limit(32),
            );
            if resp.lost_focus() && !lcfg.device_name.trim().is_empty() {
                cfg_dirty = true;
            }
        });
        twinkle_card_break(ui);

        let port_id = egui::Id::new("auraisle_lan_port_draft");
        let mut port_draft = ctx.data(|d| {
            d.get_temp::<String>(port_id)
                .unwrap_or_else(|| lcfg.port.to_string())
        });
        settings_control_row_right(ui, "监听端口", |ui| {
            let resp = ui.add_sized([82.0, 26.0], egui::TextEdit::singleline(&mut port_draft).char_limit(5));
            if resp.changed() {
                port_draft.retain(|ch| ch.is_ascii_digit());
                ctx.data_mut(|d| d.insert_temp(port_id, port_draft.clone()));
            }
            if twinkle_button(ui, "应用并重启", false).clicked() {
                let parsed = port_draft
                    .parse::<u16>()
                    .ok()
                    .filter(|&p| p >= 1024)
                    .unwrap_or(DEFAULT_HTTP_PORT);
                lcfg.port = parsed;
                update_config(|c| c.port = parsed);
                ctx.data_mut(|d| d.insert_temp(port_id, parsed.to_string()));
                let c_rep = ctx.clone();
                restart_server(move || c_rep.request_repaint());
                app.say(tx("局域网快传服务已重启"));
            }
        });
        twinkle_card_break(ui);

        let iface_labels = detected_interface_labels();
        let active_ip_now = super::runtime().active_ip();
        settings_control_row_right(ui, "局域网地址", |ui| {
            let cur_lbl = if lcfg.preferred_ip.trim().is_empty() {
                format!("{} ({active_ip_now})", tx("自动选择"))
            } else {
                iface_labels
                    .iter()
                    .find(|(ip, _)| ip == &lcfg.preferred_ip)
                    .map(|(_, lbl)| lbl.clone())
                    .unwrap_or_else(|| lcfg.preferred_ip.clone())
            };
            egui::ComboBox::from_id_salt("lan_ip_combo")
                .selected_text(cur_lbl)
                .width(190.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(lcfg.preferred_ip.is_empty(), format!("{} ({active_ip_now})", tx("自动选择")))
                        .clicked()
                    {
                        lcfg.preferred_ip.clear();
                        cfg_dirty = true;
                    }
                    for (ip, lbl) in &iface_labels {
                        if ui.selectable_label(lcfg.preferred_ip == *ip, lbl).clicked() {
                            lcfg.preferred_ip = ip.clone();
                            cfg_dirty = true;
                        }
                    }
                });
            if twinkle_button(ui, "刷新", false).clicked() {
                refresh_ips();
            }
        });
        twinkle_card_break(ui);

        // 二维码与扫码信息行
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (qr_r, _) = ui.allocate_exact_size(Vec2::new(140.0, 140.0), egui::Sense::hover());
            if running {
                if let Some(qr) = cached_qr(&ctx, &url) {
                    paint_qr(
                        ui.painter(),
                        qr_r,
                        &qr,
                        Color32::from_rgb(18, 22, 30),
                        Color32::WHITE,
                        10.0,
                    );
                }
            } else {
                ui.painter().rect_filled(qr_r, 10.0, Color32::from_white_alpha(18));
                ui.painter().text(
                    qr_r.center(),
                    egui::Align2::CENTER_CENTER,
                    tx("服务已停止"),
                    theme::font(12.0, W::Semibold),
                    dim_col,
                );
            }
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let status_str = if running {
                    format!("● {} · {}:{} · {} {}", tx("运行中"), super::runtime().active_ip(), bound_port(), mobile_client_count(), tx("台手机在线"))
                } else {
                    format!("○ {}", last_error().unwrap_or_else(|| tx("已停止")))
                };
                ui.label(
                    egui::RichText::new(status_str)
                        .size(12.5)
                        .color(if running { ok_col } else { err_col }),
                );
                ui.label(
                    egui::RichText::new(format!("{}: {pin}", tx("6 位配对码")))
                        .size(13.5)
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(tx("手机与电脑连入同一 Wi-Fi，扫码即可双向收发文件与剪贴板"))
                        .size(11.5)
                        .color(dim_col),
                );
                if firewall_allowed() == Some(false) {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(245, 158, 11, 28))
                        .stroke(egui::Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(245, 158, 11, 130)))
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(tx("检测到 Windows 防火墙尚未放行快传端口，可能导致手机扫码无法打开或搜不到局域网电脑"))
                                        .size(11.0)
                                        .color(Color32::from_rgb(252, 211, 77)),
                                );
                                if twinkle_button(ui, "一键放行防火墙", true).clicked() {
                                    fix_firewall_async();
                                }
                            });
                        });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if twinkle_button(ui, "复制手机链接", true).clicked() {
                        ctx.copy_text(url.clone());
                        app.say(tx("已复制手机扫码链接"));
                    }
                    if twinkle_button(ui, "刷新配对码", false).clicked() {
                        regenerate_pin();
                    }
                    if twinkle_button(ui, "重置访问码", false).clicked() {
                        regenerate_mobile_token();
                        app.say(tx("已重置手机访问码，旧扫码链接已失效"));
                    }
                    if twinkle_button(ui, "打开快传岛页", false).clicked() {
                        app.settings_open = false;
                        app.show_page(LAN_SHARE_PAGE);
                    }
                });
            });
        });
    });

    // Card 2: 剪贴板双向同步
    settings_label(ui, "剪贴板双向同步");
    settings_card(ui, |ui| {
        let mut s_en = lcfg.clipboard_sync_enabled;
        setting_row(
            ui,
            "自动双向同步剪贴板",
            "复制后实时同步至在线已配对电脑与扫码手机页面",
            &mut s_en,
        );
        if s_en != lcfg.clipboard_sync_enabled {
            lcfg.clipboard_sync_enabled = s_en;
            cfg_dirty = true;
        }
        twinkle_card_break(ui);
        let mut s_img = lcfg.clipboard_sync_images;
        setting_row(
            ui,
            "同步图片剪贴板（≤ 5 MB）",
            "支持截图与相册图片在 PC 与手机间双向同步",
            &mut s_img,
        );
        if s_img != lcfg.clipboard_sync_images {
            lcfg.clipboard_sync_images = s_img;
            cfg_dirty = true;
        }
        twinkle_card_break(ui);
        let mut s_priv = lcfg.clipboard_privacy_filter;
        setting_row(
            ui,
            "自动跳过密码与敏感密钥",
            "检测到 API Key、Token、密码管理器条目或私钥时自动跳过同步",
            &mut s_priv,
        );
        if s_priv != lcfg.clipboard_privacy_filter {
            lcfg.clipboard_privacy_filter = s_priv;
            cfg_dirty = true;
        }
        twinkle_card_break(ui);
        ui.label(
            egui::RichText::new(tx("同步限制：纯文本 ≤ 64 KB · 图片 ≤ 5 MB · 远端写入自动防回环"))
                .size(11.5)
                .color(dim_col),
        );
    });

    // Card 3: 文件接收与已配对电脑
    settings_label(ui, "文件接收与已配对电脑");
    settings_card(ui, |ui| {
        let recv_dir = lcfg.effective_receive_dir();
        settings_control_row_right(ui, "接收目录", |ui| {
            let short = recv_dir.to_string_lossy();
            ui.label(egui::RichText::new(short.as_ref()).size(11.5).color(dim_col));
            if twinkle_button(ui, "打开目录", false).clicked() {
                let _ = std::fs::create_dir_all(&recv_dir);
                open_folder_or_file(&recv_dir);
            }
            if twinkle_button(ui, "选择目录", false).clicked() {
                spawn_pick_receive_folder();
            }
            if !lcfg.receive_dir.is_empty() && twinkle_button(ui, "恢复默认", false).clicked() {
                lcfg.receive_dir.clear();
                cfg_dirty = true;
                let _ = default_receive_dir();
            }
        });
        twinkle_card_break(ui);
        let mut auto_sh = lcfg.auto_add_to_shelf;
        setting_row(
            ui,
            "收到文件自动收入置物架顶部",
            "已信任设备传来文件后自动置入灵屿「置物架」，方便随时拖出使用",
            &mut auto_sh,
        );
        if auto_sh != lcfg.auto_add_to_shelf {
            lcfg.auto_add_to_shelf = auto_sh;
            cfg_dirty = true;
        }
        twinkle_card_break(ui);

        if lcfg.trusted_peers.is_empty() {
            ui.label(egui::RichText::new(tx("暂无已配对电脑，可在下方输入 IP 与配对码手动添加")).size(12.0).color(dim_col));
        } else {
            let mut remove_id: Option<String> = None;
            for tp in &lcfg.trusted_peers {
                let is_on = peers.iter().any(|p| p.id == tp.id);
                ui.horizontal(|ui| {
                    let dot_c = if is_on { ok_col } else { dim_col };
                    ui.label(egui::RichText::new("●").size(11.0).color(dot_c));
                    ui.label(egui::RichText::new(format!("{} ({})", tp.name, tp.os)).size(12.5));
                    ui.label(egui::RichText::new(&tp.last_addr).size(11.5).color(dim_col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if twinkle_button(ui, "解除配对", false).clicked() {
                            remove_id = Some(tp.id.clone());
                        }
                    });
                });
            }
            if let Some(pid) = remove_id {
                unpair_peer(&pid);
            }
        }
        twinkle_card_break(ui);

        let ip_id = egui::Id::new("auraisle_lan_manual_addr");
        let pin_id = egui::Id::new("auraisle_lan_manual_pin");
        let mut m_addr = ctx.data(|d| d.get_temp::<String>(ip_id).unwrap_or_default());
        let mut m_pin = ctx.data(|d| d.get_temp::<String>(pin_id).unwrap_or_default());
        let unpaired_online: Vec<_> = peers
            .iter()
            .filter(|p| !lcfg.trusted_peers.iter().any(|tp| tp.id == p.id))
            .collect();
        let scanning = is_scanning_lan();
        settings_control_row_right(ui, "发现局域网电脑", |ui| {
            let lbl = if scanning { "正在扫描…" } else { "扫描局域网设备" };
            if ui.add_enabled(!scanning, egui::Button::new(tx(lbl))).clicked() {
                scan_lan_async();
            }
        });
        if !unpaired_online.is_empty() {
            ui.add_space(4.0);
            for op in unpaired_online {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("●").size(10.5).color(Color32::from_rgb(251, 191, 36)));
                    ui.label(egui::RichText::new(format!("{} ({})", op.name, op.os)).size(12.0));
                    ui.label(egui::RichText::new(&op.addr).size(11.2).color(dim_col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if twinkle_button(ui, "填入配对码", false).clicked() {
                            m_addr = op.addr.clone();
                            ctx.data_mut(|d| d.insert_temp(ip_id, m_addr.clone()));
                        }
                        if twinkle_button(ui, "免密请求连接", true).clicked() {
                            super::request_passwordless_peer_pair_async(op.addr.clone());
                        }
                    });
                });
            }
        }
        twinkle_card_break(ui);
        settings_control_row_right(ui, "手动添加电脑", |ui| {
            let ra = ui.add_sized(
                [140.0, 26.0],
                egui::TextEdit::singleline(&mut m_addr).hint_text("192.168.1.10:45822"),
            );
            if ra.changed() {
                ctx.data_mut(|d| d.insert_temp(ip_id, m_addr.clone()));
            }
            let rp = ui.add_sized(
                [72.0, 26.0],
                egui::TextEdit::singleline(&mut m_pin).hint_text(tx("6 位配对码")).char_limit(6),
            );
            if rp.changed() {
                m_pin.retain(|ch| ch.is_ascii_digit());
                ctx.data_mut(|d| d.insert_temp(pin_id, m_pin.clone()));
            }
            if twinkle_button(ui, "探测", false).clicked() && !m_addr.trim().is_empty() {
                probe_manual_peer_async(m_addr.trim().to_owned());
            }
            if twinkle_button(ui, "配对连接", true).clicked()
                && !m_addr.trim().is_empty()
                && m_pin.len() == 6
            {
                pair_peer_async(m_addr.trim().to_owned(), m_pin.clone());
                ctx.data_mut(|d| d.insert_temp(pin_id, String::new()));
            }
        });
    });

    // Card 4: 手机快捷指令 / 系统分享配置（默认折叠）
    settings_card(ui, |ui| {
        let open_id = egui::Id::new("auraisle_lan_shortcuts_open");
        let anim_id = egui::Id::new("auraisle_lan_shortcuts_anim");
        let mut open = ctx.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        let mut anim = ctx.data(|d| d.get_temp::<f32>(anim_id).unwrap_or(0.0));
        settings_expand_header(
            ui,
            "lan-shortcuts-drawer",
            "手机快捷指令 / 系统分享接口",
            "展开复制 iOS 快捷指令或 Android Tasker 一键接口地址",
            &mut open,
        );
        settings_subpanel(ui, &mut anim, open, "lan-shortcuts-body", |ui| {
            let tok = lcfg.mobile_token.clone();
            let templates = [
                (
                    "发送手机剪贴板到电脑 (POST)",
                    format!("{base_url}/api/mobile/clipboard?t={tok}"),
                ),
                (
                    "获取电脑剪贴板到手机 (GET)",
                    format!("{base_url}/api/mobile/clipboard?t={tok}"),
                ),
                (
                    "系统分享文件到电脑 (POST)",
                    format!("{base_url}/api/mobile/upload?name=share.bin&t={tok}"),
                ),
            ];
            for (title, endpoint) in templates {
                ui.label(egui::RichText::new(tx(title)).size(12.0));
                ui.horizontal(|ui| {
                    let mut preview = endpoint.clone();
                    ui.add_sized(
                        [(ui.available_width() - 74.0).max(160.0), 26.0],
                        egui::TextEdit::singleline(&mut preview).interactive(false),
                    );
                    if twinkle_button(ui, "复制", false).clicked() {
                        ctx.copy_text(endpoint);
                        app.say(tx("已复制接口地址"));
                    }
                });
                ui.add_space(4.0);
            }
        });
        ctx.data_mut(|d| {
            d.insert_temp(open_id, open);
            d.insert_temp(anim_id, anim);
        });
    });

    // Card 5: 双机联动与跨屏互动
    settings_card(ui, |ui| {
        ui.label(egui::RichText::new(tx("双机联动与跨屏互动")).size(13.0).strong());
        ui.add_space(4.0);
        let prev_shared = lcfg.shared_shelf_enabled;
        setting_row(
            ui,
            "双机共享置物架",
            "开启后拖入本地置物架的文件也会自动镜像到在线配对电脑",
            &mut lcfg.shared_shelf_enabled,
        );
        if prev_shared != lcfg.shared_shelf_enabled {
            cfg_dirty = true;
        }
        twinkle_card_break(ui);
        settings_control_row_right(ui, "双机互动测试", |ui| {
            if twinkle_button(ui, "发送跨屏击掌", false).clicked() {
                super::send_highfive_to_peer_async(None);
            }
        });
    });

    // Card 6: #6 手机遥控 PWA 2.0 & 信任设备
    settings_card(ui, |ui| {
        ui.label(egui::RichText::new(tx("手机遥控与信任设备")).size(13.0).strong());
        ui.add_space(4.0);
        let pg = lcfg.mobile_power_control_for_guests;
        setting_row(
            ui,
            "允许普通扫码手机执行熄屏/锁屏/休眠",
            "默认关闭；已加入下方「信任手机设备」的手机始终可直接控制",
            &mut lcfg.mobile_power_control_for_guests,
        );
        if pg != lcfg.mobile_power_control_for_guests {
            cfg_dirty = true;
        }
        if let Some(tel) = super::phone_telemetry() {
            twinkle_card_break(ui);
            let ksu_tag = if tel.root_ksu { " · Root/Shizuku" } else { "" };
            let chg = if tel.charging { "⚡" } else { "" };
            let tmp = tel.temp_c.map(|t| format!(" · {t:.1}°C")).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} {}{chg}{tmp}{ksu_tag}", tel.device_name, format!("{}%", tel.battery)))
                        .size(11.8)
                        .color(ok_col),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if twinkle_button(ui, "查找手机", false).clicked() {
                        super::queue_phone_command("find_phone", "");
                    }
                });
            });
        }
        let pending_pc_reqs = super::pending_peer_pair_requests();
        if !pending_pc_reqs.is_empty() {
            twinkle_card_break(ui);
            ui.label(egui::RichText::new(tx("待审批电脑免密连接")).size(12.0).strong().color(ok_col));
            for r in pending_pc_reqs {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({} · {})", r.name, r.os, r.remote_ip));
                    if twinkle_button(ui, "同意免密", true).clicked() {
                        super::approve_peer_pair_request(&r.id);
                    }
                    if twinkle_button(ui, "拒绝", false).clicked() {
                        super::reject_peer_pair_request(&r.id);
                    }
                });
            }
        }
        let pending_reqs = super::pending_trust_requests();
        if !pending_reqs.is_empty() {
            twinkle_card_break(ui);
            ui.label(egui::RichText::new(tx("待审批信任申请")).size(12.0).strong().color(Color32::from_rgb(245, 158, 11)));
            for r in pending_reqs {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({} · {})", r.name, r.ip, r.created_at));
                    if twinkle_button(ui, "允许信任", true).clicked() {
                        super::approve_trust_request(&r.id);
                    }
                    if twinkle_button(ui, "拒绝", false).clicked() {
                        super::reject_trust_request(&r.id);
                    }
                });
            }
        }
        twinkle_card_break(ui);
        if lcfg.trusted_mobiles.is_empty() {
            ui.label(
                egui::RichText::new(tx("暂无信任手机设备。在手机 PWA 2.0「遥控与审批」页点击申请信任即可在此一键放行。"))
                    .size(11.5)
                    .color(ui.visuals().weak_text_color()),
            );
        } else {
            let mobs = lcfg.trusted_mobiles.clone();
            for m in mobs {
                ui.horizontal(|ui| {
                    ui.label(format!("{} · {}", m.name, m.added_at));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if twinkle_button(ui, "撤销", false).clicked() {
                            super::revoke_trusted_mobile(&m.id);
                        }
                    });
                });
            }
        }
    });

    // Card 7: #8 共享自习室 / 双人同频专注岛
    settings_card(ui, |ui| {
        ui.label(egui::RichText::new(tx("共享自习室 / 双人同频")).size(13.0).strong());
        ui.add_space(4.0);
        let se = lcfg.study_room_enabled;
        setting_row(
            ui,
            "开启同频专注陪伴",
            "无文字气泡打扰，仅通过迷你动作与光效同步专注、喝水与听歌状态",
            &mut lcfg.study_room_enabled,
        );
        if se != lcfg.study_room_enabled {
            cfg_dirty = true;
        }
        if lcfg.study_room_enabled {
            twinkle_card_break(ui);
            let sm = lcfg.study_room_mode;
            settings_control_row_right(ui, "联机模式", |ui| {
                crate::extras::settings_segmented(
                    ui,
                    &mut lcfg.study_room_mode,
                    &[(0u8, "局域网直连"), (1u8, "自定义 HTTP 中继")],
                    124.0,
                );
            });
            if sm != lcfg.study_room_mode {
                cfg_dirty = true;
            }
            if lcfg.study_room_mode == 1 {
                twinkle_card_break(ui);
                settings_control_row_right(ui, "中继地址与房间码", |ui| {
                    if ui
                        .add_sized([180.0, 26.0], egui::TextEdit::singleline(&mut lcfg.study_room_relay_url).hint_text("https://relay.example"))
                        .changed()
                    {
                        cfg_dirty = true;
                    }
                    if ui
                        .add_sized([96.0, 26.0], egui::TextEdit::singleline(&mut lcfg.study_room_code).hint_text(tx("房间码")))
                        .changed()
                    {
                        cfg_dirty = true;
                    }
                });
            }
            if let Some(partner) = super::study_partner_presence() {
                twinkle_card_break(ui);
                ui.label(
                    egui::RichText::new(format!("在线搭档：{} · {}", partner.from_name, partner.activity))
                        .size(11.5)
                        .color(Color32::from_rgb(52, 211, 153)),
                );
            }
        }
    });

    // Card 8: 互联通道健康度诊断
    settings_card(ui, |ui| {
        ui.label(egui::RichText::new(tx("互联通道健康度诊断")).size(13.0).strong());
        ui.add_space(6.0);
        let diag = super::diagnostics_snapshot();
        let phone = super::phone_telemetry();
        let mcfg = crate::auralsle_ai_status::config::get();
        let oppo_live = crate::oppo_bridge::is_installed()
            && mcfg.mod_oppo_connect_enabled
            && mcfg.oppo_notify_mirror_enabled
            && app.oppo_link.conn == crate::oppo_bridge::Conn::Connected
            && crate::oppo_notify::status_snapshot().active;
        let routing = if oppo_live {
            "OPPO 互联（微信/QQ 主通道）+ 灵屿互联"
        } else {
            "灵屿互联全通道"
        };
        let now = chrono::Utc::now().timestamp();
        let fmt_ago = |ts: i64| -> String {
            if ts <= 0 {
                "尚无记录".to_owned()
            } else {
                let d = now.saturating_sub(ts);
                if d < 5 {
                    "刚刚".to_owned()
                } else if d < 60 {
                    format!("{d} 秒前")
                } else if d < 3600 {
                    format!("{} 分钟前", d / 60)
                } else {
                    format!("{} 小时前", d / 3600)
                }
            }
        };
        let pc_dnd = app.is_dnd_active();
        let phone_dnd = phone.as_ref().is_some_and(|p| p.dnd);
        let mob_label = if !diag.mobile_name.is_empty() {
            diag.mobile_name.as_str()
        } else if let Some(ref p) = phone {
            p.device_name.as_str()
        } else {
            "未连接"
        };
        ui.label(
            egui::RichText::new(format!("通知路由：{routing}"))
                .size(11.5)
                .color(if oppo_live { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(96, 165, 250) }),
        );
        ui.label(
            egui::RichText::new(format!(
                "设备：{mob_label} · 免打扰：电脑 {} / 手机 {}",
                if pc_dnd { "开" } else { "关" },
                if phone_dnd { "开" } else { "关" }
            ))
            .size(11.5)
            .color(dim_col),
        );
        ui.label(
            egui::RichText::new(format!(
                "最近心跳：{} · 通知：{} · 截屏：{} · 剪贴板：{}",
                fmt_ago(diag.last_heartbeat_unix),
                fmt_ago(diag.last_notif_unix),
                fmt_ago(diag.last_clip_img_unix),
                fmt_ago(diag.last_clip_text_unix),
            ))
            .size(11.5)
            .color(dim_col),
        );
        if !diag.last_error.is_empty() {
            ui.label(
                egui::RichText::new(format!("最近异常：{}", diag.last_error))
                    .size(11.0)
                    .color(Color32::from_rgb(248, 113, 113)),
            );
        }
    });

    if cfg_dirty {
        let next = lcfg.clone();
        update_config(|c| {
            c.device_name = next.device_name;
            c.preferred_ip = next.preferred_ip;
            c.clipboard_sync_enabled = next.clipboard_sync_enabled;
            c.clipboard_sync_images = next.clipboard_sync_images;
            c.clipboard_privacy_filter = next.clipboard_privacy_filter;
            c.receive_dir = next.receive_dir;
            c.auto_add_to_shelf = next.auto_add_to_shelf;
            c.shared_shelf_enabled = next.shared_shelf_enabled;
            c.mobile_power_control_for_guests = next.mobile_power_control_for_guests;
            c.study_room_enabled = next.study_room_enabled;
            c.study_room_mode = next.study_room_mode;
            c.study_room_relay_url = next.study_room_relay_url;
            c.study_room_code = next.study_room_code;
        });
    }
}
