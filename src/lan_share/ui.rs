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
    let guest_qr = super::active_guest_qr();
    let url = guest_qr.as_ref().map(|(u, _, _)| u.clone()).unwrap_or_else(mobile_url);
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

    let addr_txt = if let Some((_, fname, _)) = guest_qr.as_ref() {
        format!("快链：{fname}")
    } else {
        format!("{}:{}", super::runtime().active_ip(), bound_port())
    };
    c.centered_text(lx + lw * 0.5, y0 + 127.0, &c.fit(&addr_txt, 8.2, W::Semibold, lw - 10.0), 8.2, W::Semibold, ink, H::Center);

    let pin_txt = if guest_qr.is_some() {
        tx("扫码直下 · 点右关闭").to_owned()
    } else {
        format!("{} {pin}", tx("配对码"))
    };
    let pin_hit = c.hit(lx + 14.0, y0 + 138.0, lw - 28.0, 19.0, "lan-guest-qr-clear")
        .on_hover_cursor(if guest_qr.is_some() { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    c.fill(lx + 14.0, y0 + 138.0, lw - 28.0, 19.0, 9.5, Color32::from_rgba_unmultiplied(56, 189, 248, 26));
    c.centered_text(
        lx + lw * 0.5,
        y0 + 147.5,
        &pin_txt,
        7.8,
        W::Bold,
        Color32::from_rgb(125, 211, 252),
        H::Center,
    );
    if guest_qr.is_some() && pin_hit.clicked() {
        super::clear_active_guest_qr();
    }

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

    let aud_st = super::audio_status();
    let aud_rx = super::audio_peer_recv_status();
    let (status_txt, status_col) = if aud_st.uplink_active {
        ("📱♪".to_owned(), Color32::from_rgb(251, 191, 36))
    } else if aud_rx.active {
        ("🎧".to_owned(), Color32::from_rgb(125, 211, 252))
    } else if !aud_st.listeners.is_empty() {
        (format!("🔊{}", aud_st.listeners.len()), Color32::from_rgb(110, 231, 183))
    } else {
        (format!("📱{mob_cnt}"), if mob_cnt > 0 { Color32::from_rgb(110, 231, 183) } else { dim })
    };
    c.centered_text(sync_x - 17.0, seg_y + seg_h * 0.5, &status_txt, 8.0, W::Semibold, status_col, H::Center);

    let body_y = y0 + 38.0;
    if sub_tab == 0 {
        let cur_target = selected_target();
        let row_h = 24.5_f32;
        let row_gap = 4.5_f32;
        let max_rows = 4usize;

        // 第 0 行：手机 / 全部在线设备
        let has_online_pc = !peers.is_empty() && cfg.trusted_peers.iter().any(|tp| peers.iter().any(|op| op.id == tp.id));
        let all_sel = cur_target.is_none();
        let target_label = if has_online_pc {
            "仅发送到手机（快传队列）"
        } else {
            "仅发送到手机（快传队列）"
        };
        let row_0_w = if has_online_pc { (rw - 20.0) * 0.62 } else { rw - 16.0 };
        let r0 = c
            .hit(rx + 8.0, body_y, row_0_w, row_h, "lan-target-all")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        c.fill(
            rx + 8.0,
            body_y,
            row_0_w,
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
            c.stroke(rx + 8.0, body_y, row_0_w, row_h, 8.0, 0.9, acc.gamma_multiply(0.85));
        }
        c.circle(rx + 19.0, body_y + row_h * 0.5, 3.3, if running { Color32::from_rgb(52, 211, 153) } else { Color32::from_rgb(245, 158, 11) });
        let mob_fit = c.fit(&tx(target_label), 8.2, W::Semibold, (row_0_w - 26.0).max(40.0));
        c.centered_text(rx + 28.0, body_y + row_h * 0.5, &mob_fit, 8.2, W::Semibold, ink, H::Left);
        if r0.clicked() {
            set_selected_target(None);
        }
        if has_online_pc {
            let all_x = rx + 8.0 + row_0_w + 4.0;
            let all_w = rw - 16.0 - row_0_w - 4.0;
            let group_sel = cur_target.as_deref() == Some(super::TARGET_ALL_PEERS);
            let ra = c
                .hit(all_x, body_y, all_w, row_h, "lan-target-group-all")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            c.fill(
                all_x,
                body_y,
                all_w,
                row_h,
                8.0,
                if group_sel {
                    acc.gamma_multiply(0.36)
                } else if ra.hovered() {
                    Color32::from_white_alpha(20)
                } else {
                    Color32::from_white_alpha(10)
                },
            );
            if group_sel {
                c.stroke(all_x, body_y, all_w, row_h, 8.0, 0.9, acc.gamma_multiply(0.85));
            }
            c.centered_text(all_x + all_w * 0.5, body_y + row_h * 0.5, &tx("群发全设备"), 7.7, W::Semibold, ink, H::Center);
            if ra.clicked() {
                set_selected_target(Some(super::TARGET_ALL_PEERS.to_owned()));
            }
        }

        // 在线发现的其他 PC（最多展示 3 行 + 内联配对码输入）
        let pair_open_id = egui::Id::new("auraisle_lan_pair_target");
        let pair_pin_id = egui::Id::new("auraisle_lan_pair_pin");
        let pair_target = ctx.data(|d| d.get_temp::<Option<String>>(pair_open_id).flatten());
        let mut pair_pin_buf = ctx.data(|d| d.get_temp::<String>(pair_pin_id).unwrap_or_default());

        let mut row_i = 1usize;
        for peer in peers.iter().take(max_rows - 1) {
            let py = body_y + row_i as f32 * (row_h + row_gap);
            let is_ls = peer.is_localsend();
            let is_trusted = cfg.trusted_peers.iter().any(|t| t.id == peer.id);
            let is_sel = cur_target.as_deref() == Some(peer.id.as_str());
            let pr = c
                .hit(rx + 8.0, py, rw - 16.0 - if is_trusted || is_ls { 0.0 } else { 44.0 }, row_h, ("lan-peer", &peer.id))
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
                if is_ls {
                    Color32::from_rgb(56, 189, 248)
                } else if is_trusted {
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
            if is_ls {
                let ls_tag = "LocalSend";
                let os_w = c.text_w(ls_tag, 7.0, W::Semibold) + 10.0;
                let os_x = rx + rw - 14.0 - os_w;
                c.fill(os_x, py + (row_h - 14.0) * 0.5, os_w, 14.0, 7.0, Color32::from_rgba_unmultiplied(56, 189, 248, 36));
                c.centered_text(os_x + os_w * 0.5, py + row_h * 0.5, ls_tag, 7.0, W::Semibold, Color32::from_rgb(125, 211, 252), H::Center);
                let name_fit = c.fit(&peer.name, 8.4, W::Semibold, (rw - 48.0 - os_w).max(40.0));
                c.centered_text(rx + 28.0, py + row_h * 0.5, &name_fit, 8.4, W::Semibold, ink, H::Left);
                if pr.clicked() {
                    set_selected_target(Some(peer.id.clone()));
                }
            } else if is_trusted {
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
/// 返回 `true` 表示用户点击了「前往音频共享 →」，调用方应切换 `dev_sub_tab = 3`。
pub(crate) fn draw_lan_share_settings(app: &mut App, ui: &mut egui::Ui) -> bool {
    let jump_to_audio = false;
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
        let prev_ls_mode = lcfg.localsend_compat_mode;
        settings_control_row_right(ui, "LocalSend 互通与避让", |ui| {
            let ls_opts = [
                (0u8, "智能共存"),
                (1u8, "兼容 53317"),
                (2u8, "关闭互通"),
            ];
            for (val, lbl) in ls_opts {
                if twinkle_button(ui, lbl, lcfg.localsend_compat_mode == val).clicked() {
                    lcfg.localsend_compat_mode = val;
                }
            }
        });
        let ls_status_text = if super::local_localsend_detected() {
            "检测到本机已运行 LocalSend，已自动避让 53317 端口并以「(灵屿)」后缀区分".to_owned()
        } else if lcfg.localsend_compat_mode == 2 {
            "已关闭 LocalSend 组播与 53317 端口扫描".to_owned()
        } else if super::secondary_localsend_bound() {
            format!("当前同时监听 {} 与 LocalSend 53317 端口", bound_port())
        } else {
            format!("当前仅使用 {} 端口与 LocalSend 互通，不占用 53317 端口", bound_port())
        };
        ui.label(egui::RichText::new(ls_status_text).size(11.0).color(dim_col));
        if lcfg.localsend_compat_mode != prev_ls_mode {
            update_config(|c| c.localsend_compat_mode = lcfg.localsend_compat_mode);
            let c_rep = ctx.clone();
            restart_server(move || c_rep.request_repaint());
        }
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
                    egui::RichText::new(tx("支持同一 Wi-Fi、热点或 USB 共享网络，并兼容官方 LocalSend 双向互传"))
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
                    if op.is_localsend() {
                        ui.label(egui::RichText::new("●").size(10.5).color(Color32::from_rgb(56, 189, 248)));
                        ui.label(egui::RichText::new(format!("{} ({}) · LocalSend", op.name, op.os)).size(12.0));
                        ui.label(egui::RichText::new(&op.addr).size(11.2).color(dim_col));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if twinkle_button(ui, "设为发送目标", true).clicked() {
                                set_selected_target(Some(op.id.clone()));
                                app.settings_open = false;
                                app.show_page(LAN_SHARE_PAGE);
                            }
                        });
                    } else {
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
                    }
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
        let connected_mobs = super::connected_mobile_list();
        if !connected_mobs.is_empty() {
            twinkle_card_break(ui);
            ui.label(
                egui::RichText::new(format!("在线手机设备（{} 台）", connected_mobs.len()))
                    .size(11.8)
                    .strong()
                    .color(ok_col),
            );
            for mob in connected_mobs {
                let dname = if mob.device_name.is_empty() { "手机" } else { mob.device_name.as_str() };
                let trust_tag = if mob.trusted { "已信任" } else { "访客" };
                let tel_str = mob
                    .telemetry
                    .as_ref()
                    .map(|t| {
                        let chg = if t.charging { "⚡" } else { "" };
                        let tmp = t.temp_c.map(|v| format!(" · {v:.1}°C")).unwrap_or_default();
                        format!(" · {}%{chg}{tmp}", t.battery)
                    })
                    .unwrap_or_default();
                let ip_str = if mob.ip.is_empty() { String::new() } else { format!(" · {}", mob.ip) };
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("● {dname} · {trust_tag}{ip_str}{tel_str}"))
                            .size(11.5)
                            .color(if mob.sse_count > 0 { ok_col } else { dim_col }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if twinkle_button(ui, "查找手机", false).clicked() {
                            super::queue_phone_command_for("find_phone", "", Some(mob.key.clone()));
                        }
                    });
                });
            }
        } else if let Some(tel) = super::phone_telemetry() {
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

    // Card 7.5: 息屏挂机与锁屏远程解锁（纯黑不锁屏遮罩 + Windows Hello PIN/密码解锁助手）
    settings_card(ui, |ui| {
        ui.label(egui::RichText::new(tx("息屏挂机与锁屏解锁")).size(13.0).strong());
        ui.add_space(4.0);
        let mut hangup_on = crate::power_hangup::is_active();
        let prev_hangup = hangup_on;
        setting_row(
            ui,
            "开启纯黑息屏（不锁屏·任务不停）",
            "全屏纯黑遮罩 + 自动降暗背光，阻止系统进入休眠与锁屏，所有后台任务与灵屿互联保持全速运行；移动鼠标或按键自动退出并恢复原亮度",
            &mut hangup_on,
        );
        if hangup_on != prev_hangup {
            let _ = crate::power_hangup::set_active(hangup_on);
            super::bump_sse_external();
            app.say(if hangup_on {
                "已进入纯黑息屏（不锁屏·任务不停）"
            } else {
                "已退出纯黑息屏"
            });
        }
        let mut hangup_dpms = super::config().hangup_dpms_off;
        let prev_dpms = hangup_dpms;
        setting_row(
            ui,
            "同时发送硬件断电信号（DPMS）",
            "仅建议部分台式机开启；现代待机（S0）笔记本开启可能会触发 Windows 自动锁屏",
            &mut hangup_dpms,
        );
        if hangup_dpms != prev_dpms {
            super::update_config(|c| c.hangup_dpms_off = hangup_dpms);
        }
        twinkle_card_break(ui);
        let svc_installed = crate::power_hangup::unlock_service_installed();
        let svc_running = crate::power_hangup::unlock_service_running();
        let svc_status = if svc_running {
            ("已运行 · 支持 Windows Hello（人脸/指纹自动切换至 PIN 或登录密码）", ok_col)
        } else if svc_installed {
            ("已安装但未运行 · 可重新安装或检查系统服务", Color32::from_rgb(245, 158, 11))
        } else {
            ("未安装 · 锁屏状态下仅支持唤醒屏幕，安装后支持 Windows Hello（人脸/指纹自动切换至 PIN 或登录密码）", dim_col)
        };
        settings_control_row_right(ui, "锁屏解锁助手服务", |ui| {
            let install_lbl = if svc_running {
                "更新锁屏解锁助手服务"
            } else {
                "安装锁屏解锁助手服务"
            };
            if twinkle_button(ui, install_lbl, !svc_running).clicked() {
                match crate::power_hangup::install_unlock_service_uac() {
                    Ok(()) => app.say("已请求 UAC 授权安装/更新锁屏解锁助手服务"),
                    Err(err) => app.say(err),
                }
            }
            if svc_installed {
                if twinkle_button(ui, "卸载助手服务", false).clicked() {
                    match crate::power_hangup::uninstall_unlock_service_uac() {
                        Ok(()) => app.say("已请求 UAC 授权卸载锁屏解锁助手服务"),
                        Err(err) => app.say(err),
                    }
                }
            }
        });
        ui.label(egui::RichText::new(svc_status.0).size(11.0).color(svc_status.1));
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

    // Card 3.5: 离席自动锁屏与唤醒（手机靠近联动）
    settings_label(ui, "离席自动锁屏与唤醒");
    settings_card(ui, |ui| {
        let mut prox_en = lcfg.proximity_auto_lock;
        let sse_cnt = super::runtime().active_trusted_sse_count.load(std::sync::atomic::Ordering::Acquire);
        let prox_sub = if sse_cnt > 0 {
            format!("已连信任手机（{sse_cnt} 台）· 不会自动锁屏")
        } else {
            "仅在信任手机断连且电脑无键鼠操作时自动锁屏".to_owned()
        };
        setting_row(
            ui,
            "手机离席后自动锁屏",
            &prox_sub,
            &mut prox_en,
        );
        if prox_en != lcfg.proximity_auto_lock {
            lcfg.proximity_auto_lock = prox_en;
            cfg_dirty = true;
        }
        if lcfg.proximity_auto_lock {
            twinkle_card_break(ui);
            settings_control_row_right(ui, "离席超时", |ui| {
                for sec in [30u16, 45, 90] {
                    if twinkle_button(ui, &format!("{sec}s"), lcfg.proximity_timeout_secs == sec).clicked() {
                        lcfg.proximity_timeout_secs = sec;
                        cfg_dirty = true;
                    }
                }
            });
            twinkle_card_break(ui);
            let mut p_pause = lcfg.proximity_pause_media;
            setting_row(ui, "离席时暂停音乐", "锁屏同时暂停当前播放媒体", &mut p_pause);
            if p_pause != lcfg.proximity_pause_media {
                lcfg.proximity_pause_media = p_pause;
                cfg_dirty = true;
            }
            twinkle_card_break(ui);
            let mut p_res = lcfg.proximity_auto_resume;
            setting_row(ui, "解锁返回后继续播放", "仅在已解锁桌面时自动恢复媒体播放", &mut p_res);
            if p_res != lcfg.proximity_auto_resume {
                lcfg.proximity_auto_resume = p_res;
                cfg_dirty = true;
            }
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
            c.audio_share_enabled = next.audio_share_enabled;
            c.audio_sync_delay_ms = next.audio_sync_delay_ms;
            c.audio_default_codec = next.audio_default_codec;
            c.proximity_auto_lock = next.proximity_auto_lock;
            c.proximity_timeout_secs = next.proximity_timeout_secs;
            c.proximity_pause_media = next.proximity_pause_media;
            c.proximity_auto_resume = next.proximity_auto_resume;
        });
        super::sync_audio_hub_from_config();
    }
    jump_to_audio
}

/// 设置中心「设备 → 音频共享」独立控制台（`tab 20`, `dev_sub_tab = 3`），
/// 复刻 `haop2922-ai/AudioMixing` 的对等角色与路由心智模型。
pub(crate) fn draw_audio_sharing_settings_page(_app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let mut lcfg = config();
    let mut dirty = false;
    let aud_st = super::audio_status();
    let aud_rx = super::audio_peer_recv_status();
    let (role_code, role_label) = super::audio_symmetric_role_label();
    let title_col = settings_color(ui.ctx(), Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
    let dim_col = settings_color(ui.ctx(), Color32::from_rgb(172, 178, 188), Color32::from_rgb(100, 108, 120));
    let ok_col = Color32::from_rgb(52, 211, 153);
    let accent = Color32::from_rgb(56, 189, 248);

    // 1. 本机角色总控卡片
    settings_label(ui, "本机音频角色总控");
    settings_card(ui, |ui| {
        ui.horizontal(|ui| {
            let badge_col = match role_code {
                "broadcast" | "sending" => accent,
                "listen_only" | "receiving" => ok_col,
                "duplex" => Color32::from_rgb(192, 132, 252),
                _ => dim_col,
            };
            let icon = match role_code {
                "broadcast" => "📢",
                "sending" => "📤",
                "listen_only" => "👂",
                "receiving" => "🎧",
                "duplex" => "🔁",
                _ => "🔇",
            };
            ui.label(
                egui::RichText::new(format!("{icon} 当前角色：{role_label}"))
                    .size(13.2)
                    .strong()
                    .color(badge_col),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if twinkle_button(ui, "全部停止", false).clicked() {
                    super::audio_set_broadcast_mode(0);
                    super::audio_kick_all();
                    super::audio_leave_peer();
                    super::audio_stop_uplink();
                    lcfg = config();
                }
            });
        });
        twinkle_card_break(ui);
        settings_control_row_right(ui, "快捷模式（广播与只听互斥防回环）", |ui| {
            if twinkle_button(ui, "📢 广播本机声音", lcfg.audio_broadcast_mode == 1).clicked() {
                super::audio_set_broadcast_mode(if lcfg.audio_broadcast_mode == 1 { 0 } else { 1 });
                lcfg = config();
            }
            if twinkle_button(ui, "👂 只听主机", lcfg.audio_broadcast_mode == 2).clicked() {
                super::audio_set_broadcast_mode(if lcfg.audio_broadcast_mode == 2 { 0 } else { 2 });
                lcfg = config();
            }
        });
        twinkle_card_break(ui);
        settings_control_row_right(ui, "本机声源", |ui| {
            if twinkle_button(ui, "指定应用", lcfg.audio_capture_source == 2).clicked() {
                super::audio_set_capture_source(2);
                lcfg.audio_capture_source = 2;
            }
            if twinkle_button(ui, "麦克风", lcfg.audio_capture_source == 1).clicked() {
                super::audio_set_capture_source(1);
                lcfg.audio_capture_source = 1;
            }
            if twinkle_button(ui, "系统声音", lcfg.audio_capture_source == 0).clicked() {
                super::audio_set_capture_source(0);
                lcfg.audio_capture_source = 0;
            }
        });
        if lcfg.audio_capture_source == 2 {
            let apps_cache_id = egui::Id::new("auraisle_audio_apps_cache");
            let mut apps = ctx
                .data(|d| d.get_temp::<Vec<super::audio_sync::AudioAppItem>>(apps_cache_id))
                .unwrap_or_else(|| {
                    let list = super::audio_list_active_apps();
                    ctx.data_mut(|d| d.insert_temp(apps_cache_id, list.clone()));
                    list
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("目标应用").size(11.6).color(dim_col));
                let cur_lbl = if lcfg.audio_capture_pid == 0 {
                    tx("请选择正在出声的应用").to_owned()
                } else {
                    apps.iter()
                        .find(|a| a.pid == lcfg.audio_capture_pid)
                        .map(|a| format!("{} (PID {})", a.name, a.pid))
                        .unwrap_or_else(|| format!("{}（已退出时回退系统声音）", lcfg.audio_capture_app_name))
                };
                egui::ComboBox::from_id_salt("dev-audio-app-combo")
                    .selected_text(cur_lbl)
                    .width((ui.available_width() - 130.0).clamp(140.0, 260.0))
                    .show_ui(ui, |ui| {
                        if apps.is_empty() {
                            ui.label(egui::RichText::new("暂无正在出声的应用").size(11.0).color(dim_col));
                        }
                        for a in &apps {
                            let label = format!("{} · {}", a.name, a.exe);
                            if ui.selectable_label(lcfg.audio_capture_pid == a.pid, label).clicked() {
                                super::audio_set_capture_target_app(a.pid, &a.name);
                                lcfg = config();
                            }
                        }
                    });
                if twinkle_button(ui, "刷新", false).clicked() {
                    apps = super::audio_list_active_apps();
                    ctx.data_mut(|d| d.insert_temp(apps_cache_id, apps.clone()));
                }
            });
        }
        twinkle_card_break(ui);
        let mut fec_on = lcfg.audio_fec_enabled;
        setting_row(
            ui,
            "Wi-Fi 无损纠错 (FEC)",
            "每 4 帧附加 1 个 XOR 校验包，单包丢包零爆音还原",
            &mut fec_on,
        );
        if fec_on != lcfg.audio_fec_enabled {
            lcfg.audio_fec_enabled = fec_on;
            super::audio_set_fec_enabled(fec_on);
        }
        twinkle_card_break(ui);
        let mut clean_lb = lcfg.audio_clean_loopback;
        setting_row(
            ui,
            "纯净采音（绕过声卡 APO 渲染）",
            "跳过本机荣耀/杜比/Realtek 扬声器二次调音，彻底解决跨设备发闷",
            &mut clean_lb,
        );
        if clean_lb != lcfg.audio_clean_loopback {
            lcfg.audio_clean_loopback = clean_lb;
            super::audio_set_clean_loopback(clean_lb);
        }
        twinkle_card_break(ui);
        let mut send_muted = lcfg.audio_send_muted;
        setting_row(ui, "静音送音", "仅本次会话生效，重启自动恢复本机发声", &mut send_muted);
        if send_muted != lcfg.audio_send_muted {
            super::audio_set_send_muted(send_muted);
            lcfg.audio_send_muted = send_muted;
        }
        twinkle_card_break(ui);
        settings_control_row_right(ui, "抗卡顿抖动缓冲（低延迟起播 25ms）", |ui| {
            for (ms, lbl) in [
                (super::audio_sync::FAST_SYNC_DELAY_MS, "低延迟 40ms"),
                (super::audio_sync::DEFAULT_SYNC_DELAY_MS, "均衡 55ms"),
                (super::audio_sync::STABLE_SYNC_DELAY_MS, "稳态 90ms"),
            ] {
                if twinkle_button(ui, lbl, lcfg.audio_sync_delay_ms == ms).clicked() {
                    lcfg.audio_sync_delay_ms = ms;
                    dirty = true;
                }
            }
        });
        twinkle_card_break(ui);
        settings_control_row_right(ui, "传输编码", |ui| {
            if twinkle_button(ui, "PCM 16-bit 无损", lcfg.audio_default_codec == super::audio_sync::CODEC_PCM).clicked() {
                lcfg.audio_default_codec = super::audio_sync::CODEC_PCM;
                dirty = true;
            }
            if twinkle_button(ui, "PCM 32-bit 原声", lcfg.audio_default_codec == super::audio_sync::CODEC_PCM_F32).clicked() {
                lcfg.audio_default_codec = super::audio_sync::CODEC_PCM_F32;
                dirty = true;
            }
            if twinkle_button(ui, "ADPCM 省流", lcfg.audio_default_codec == super::audio_sync::CODEC_ADPCM).clicked() {
                lcfg.audio_default_codec = super::audio_sync::CODEC_ADPCM;
                dirty = true;
            }
        });
        twinkle_card_break(ui);
        let mut off_i32 = lcfg.audio_local_offset_ms as i32;
        let pulse_on = super::audio_is_calibration_pulse_active();
        let align_st = aud_st.auto_align.clone();
        // 第一行：标题 + 偏移读数 + 操作按钮（彻底避免单行拥挤撞车与滚动区横向溢出）
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("同步偏移校准").size(12.6).color(title_col));
            ui.label(
                egui::RichText::new(format!("{:+}ms", off_i32))
                    .size(11.6)
                    .strong()
                    .color(if off_i32 == 0 { dim_col } else { accent }),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if twinkle_button(ui, "归零", off_i32 == 0).clicked() {
                    off_i32 = 0;
                    lcfg.audio_local_offset_ms = 0;
                    super::audio_set_local_offset_ms(0);
                }
                if twinkle_button(ui, if pulse_on { "停节拍" } else { "节拍音" }, pulse_on).clicked() {
                    super::audio_toggle_calibration_pulse();
                }
                let align_lbl = if align_st.running { "对齐中…" } else { "自动对齐" };
                if twinkle_button(ui, align_lbl, align_st.running).clicked() && !align_st.running {
                    super::audio_start_auto_align();
                }
            });
        });
        ui.add_space(4.0);
        // 第二行：从左到右自然顺序（-10 / -5 / 有界滑杆 / +5 / +10），绝不撑破卡片宽度
        ui.horizontal(|ui| {
            if twinkle_button(ui, "-10", false).clicked() {
                off_i32 = (off_i32 - 10).clamp(-200, 500);
                lcfg.audio_local_offset_ms = off_i32 as i16;
                super::audio_set_local_offset_ms(lcfg.audio_local_offset_ms);
            }
            if twinkle_button(ui, "-5", false).clicked() {
                off_i32 = (off_i32 - 5).clamp(-200, 500);
                lcfg.audio_local_offset_ms = off_i32 as i16;
                super::audio_set_local_offset_ms(lcfg.audio_local_offset_ms);
            }
            let sw = (ui.available_width() - 96.0).clamp(110.0, 260.0);
            ui.scope(|ui| {
                ui.spacing_mut().slider_width = sw;
                if ui
                    .add(egui::Slider::new(&mut off_i32, -200..=500).show_value(false))
                    .changed()
                {
                    lcfg.audio_local_offset_ms = off_i32 as i16;
                    super::audio_set_local_offset_ms(lcfg.audio_local_offset_ms);
                }
            });
            if twinkle_button(ui, "+5", false).clicked() {
                off_i32 = (off_i32 + 5).clamp(-200, 500);
                lcfg.audio_local_offset_ms = off_i32 as i16;
                super::audio_set_local_offset_ms(lcfg.audio_local_offset_ms);
            }
            if twinkle_button(ui, "+10", false).clicked() {
                off_i32 = (off_i32 + 10).clamp(-200, 500);
                lcfg.audio_local_offset_ms = off_i32 as i16;
                super::audio_set_local_offset_ms(lcfg.audio_local_offset_ms);
            }
        });
        if !align_st.message.is_empty() {
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(&align_st.message)
                    .size(11.0)
                    .color(if align_st.last_lag_ms.is_some() { ok_col } else { dim_col }),
            );
            if !align_st.detail.is_empty() {
                ui.label(
                    egui::RichText::new(&align_st.detail)
                        .size(10.6)
                        .color(dim_col),
                );
            }
        }
        if off_i32 < -20 {
            ui.label(
                egui::RichText::new("提示：过大的负偏移会压穿 Wi-Fi 抖动安全下限并引发丢包；对齐时建议给较快一端增加正向延迟。")
                    .size(10.5)
                    .color(Color32::from_rgb(251, 191, 36)),
            );
        }
        twinkle_card_break(ui);
        let (mut recv_gain, mut recv_muted) = super::audio_device_volume("host");
        let mut recv_changed = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("本机接收音量").size(12.6).color(title_col));
            ui.label(
                egui::RichText::new(format!("{recv_gain}%"))
                    .size(11.4)
                    .color(if recv_muted { dim_col } else { accent }),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if twinkle_button(ui, if recv_muted { "已静音" } else { "静音" }, recv_muted).clicked() {
                    recv_muted = !recv_muted;
                    recv_changed = true;
                }
                let sw = (ui.available_width() - 12.0).clamp(100.0, 210.0);
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width = sw;
                    let mut rg_u32 = recv_gain as u32;
                    if ui
                        .add(egui::Slider::new(&mut rg_u32, 0..=150).show_value(false))
                        .changed()
                    {
                        recv_gain = rg_u32 as u16;
                        recv_changed = true;
                    }
                });
            });
        });
        if recv_changed {
            lcfg.audio_recv_gain_pct = recv_gain;
            lcfg.audio_recv_muted = recv_muted;
            super::audio_set_recv_volume(recv_gain, recv_muted);
        }
        twinkle_card_break(ui);
        let (prof_key, prof_name) = super::audio_active_output_profile_key();
        let has_prof = lcfg.audio_device_profiles.contains_key(&prof_key);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("声场角色").size(12.2).color(title_col));
            ui.label(
                egui::RichText::new(format!(
                    "声域记忆：{prof_name}{}",
                    if has_prof { " ✓" } else { "" }
                ))
                .size(10.8)
                .color(dim_col),
            );
            ui.add_space(6.0);
            for r in [
                super::audio_sync::ROLE_STEREO,
                super::audio_sync::ROLE_LEFT_ONLY,
                super::audio_sync::ROLE_RIGHT_ONLY,
                super::audio_sync::ROLE_MONO_MIX,
                super::audio_sync::ROLE_SUBWOOFER,
                super::audio_sync::ROLE_KARAOKE,
            ] {
                if twinkle_button(
                    ui,
                    super::audio_sync::role_label(r),
                    lcfg.audio_channel_role == r,
                )
                .clicked()
                {
                    super::audio_set_sound_fx(r, lcfg.audio_eq_preset);
                    lcfg.audio_channel_role = r;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("均衡器").size(12.2).color(title_col));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for eq in [
                    super::audio_sync::EQ_NIGHT,
                    super::audio_sync::EQ_CINEMA,
                    super::audio_sync::EQ_BRIGHT,
                    super::audio_sync::EQ_VOCAL,
                    super::audio_sync::EQ_BASS,
                    super::audio_sync::EQ_FLAT,
                ] {
                    if twinkle_button(
                        ui,
                        super::audio_sync::eq_preset_label(eq),
                        lcfg.audio_eq_preset == eq,
                    )
                    .clicked()
                    {
                        super::audio_set_sound_fx(lcfg.audio_channel_role, eq);
                        lcfg.audio_eq_preset = eq;
                    }
                }
            });
        });
        if aud_st.udp_port > 0 {
            let song_tag = super::current_synced_remote_song_info()
                .map(|s| format!(" · 同步曲目：{} - {}", s.title, s.artist))
                .unwrap_or_default();
            let clock_tag = if aud_rx.clock_synced {
                format!(" · 时钟 RTT {:.1}ms (漂移 {:+.1}ms)", aud_rx.rtt_ms, aud_rx.drift_ms)
            } else {
                String::new()
            };
            let fec_total = aud_st.fec_recovered + aud_rx.fec_recovered;
            let fec_tag = if fec_total > 0 {
                format!(" · FEC 纠错 {fec_total} 帧")
            } else {
                String::new()
            };
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "实时内核：原生 WASAPI + Sinc 重采样 · UDP {} · 电平 {:.0}%{clock_tag}{fec_tag}{song_tag}",
                    aud_st.udp_port,
                    aud_st.host_peak * 100.0
                ))
                .size(11.0)
                .color(dim_col),
            );
        }
    });

    // 1.5 可视化多设备声场编排地图（点击设备节点实时切换空间角色）
    settings_label(ui, "声场编排地图");
    settings_card(ui, |ui| {
        let stage_w = ui.available_width().max(320.0);
        let stage_h = 212.0_f32;
        let (stage_rect, stage_resp) =
            ui.allocate_exact_size(egui::vec2(stage_w, stage_h), egui::Sense::click());
        let p = ui.painter().with_clip_rect(stage_rect.intersect(ui.clip_rect()));
        let is_dark = ui.visuals().dark_mode;
        let bg_fill = if is_dark {
            egui::Color32::from_rgb(24, 27, 34)
        } else {
            egui::Color32::from_rgb(242, 245, 250)
        };
        let arc_col = egui::Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if is_dark { 26 } else { 32 },
        );
        let arc_col_mid = egui::Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if is_dark { 17 } else { 22 },
        );
        let arc_col_outer = egui::Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if is_dark { 10 } else { 14 },
        );
        let node_bg = if is_dark {
            egui::Color32::from_rgb(38, 43, 54)
        } else {
            egui::Color32::from_rgb(228, 234, 244)
        };
        let dot_idle = if is_dark {
            egui::Color32::from_rgba_unmultiplied(168, 178, 198, 92)
        } else {
            egui::Color32::from_rgba_unmultiplied(71, 85, 105, 86)
        };
        let label_col = if is_dark {
            egui::Color32::from_rgb(162, 170, 186)
        } else {
            egui::Color32::from_rgb(82, 94, 112)
        };
        p.rect_filled(stage_rect, 14.0, bg_fill);

        let listener = egui::pos2(stage_rect.center().x, stage_rect.bottom() - 28.0);
        // 柔和声场同心弧（严格裁剪于圆角舞台内，零白边、零溢出）
        p.circle_stroke(listener, 38.0, egui::Stroke::new(1.0_f32, arc_col));
        p.circle_stroke(listener, 78.0, egui::Stroke::new(1.0_f32, arc_col_mid));
        p.circle_stroke(listener, 122.0, egui::Stroke::new(1.0_f32, arc_col_outer));
        p.circle_filled(
            listener,
            15.0,
            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if is_dark { 46 } else { 36 }),
        );
        // 矢量耳机图标（替代 Emoji）
        let hp_col = if is_dark {
            egui::Color32::from_rgb(235, 242, 255)
        } else {
            accent
        };
        let hp_pts: Vec<egui::Pos2> = (0..=14)
            .map(|i| {
                let a = std::f32::consts::PI + (i as f32 / 14.0) * std::f32::consts::PI;
                egui::pos2(listener.x + a.cos() * 5.6, listener.y + 0.5 + a.sin() * 5.4)
            })
            .collect();
        p.add(egui::Shape::line(hp_pts, egui::Stroke::new(1.6_f32, hp_col)));
        p.rect_filled(
            egui::Rect::from_center_size(egui::pos2(listener.x - 5.6, listener.y + 2.8), egui::vec2(3.0, 5.6)),
            1.4,
            hp_col,
        );
        p.rect_filled(
            egui::Rect::from_center_size(egui::pos2(listener.x + 5.6, listener.y + 2.8), egui::vec2(3.0, 5.6)),
            1.4,
            hp_col,
        );
        p.text(
            egui::pos2(listener.x, stage_rect.bottom() - 8.5),
            egui::Align2::CENTER_CENTER,
            "听音位",
            egui::FontId::proportional(9.4),
            label_col,
        );

        let zone_pos = |role: u8| -> egui::Pos2 {
            let (fx, fy) = soundstage_zone_frac(role);
            egui::pos2(
                stage_rect.left() + stage_w * fx,
                stage_rect.top() + stage_h * fy,
            )
        };

        // 汇总本机与在线设备节点
        let mut nodes: Vec<(String, String, u8, bool, bool)> = vec![(
            "__local__".to_owned(),
            "本机".to_owned(),
            lcfg.audio_channel_role,
            true,
            aud_st.capturing || aud_st.host_peak > 0.02,
        )];
        let mut seen_stage = std::collections::HashSet::new();
        for mob in super::connected_mobile_list() {
            let id = format!("mob:{}", mob.key);
            if seen_stage.insert(id.clone()) {
                let nm = if mob.device_name.trim().is_empty() { "手机".to_owned() } else { mob.device_name };
                let sending = super::audio_is_sending_to(&id);
                nodes.push((id.clone(), nm, super::audio_peer_role(&id), false, sending));
            }
        }
        for peer in online_peers().into_iter().filter(|p| !p.is_localsend()) {
            if seen_stage.insert(peer.id.clone()) {
                let sending = super::audio_is_sending_to(&peer.id);
                nodes.push((peer.id.clone(), peer.name, super::audio_peer_role(&peer.id), false, sending));
            }
        }

        let mut by_role: std::collections::HashMap<u8, Vec<(String, String, u8, bool, bool)>> =
            std::collections::HashMap::new();
        for node in nodes {
            by_role.entry(node.2).or_default().push(node);
        }

        let role_cycle = [
            super::audio_sync::ROLE_STEREO,
            super::audio_sync::ROLE_LEFT_ONLY,
            super::audio_sync::ROLE_RIGHT_ONLY,
            super::audio_sync::ROLE_SUBWOOFER,
            super::audio_sync::ROLE_KARAOKE,
            super::audio_sync::ROLE_MONO_MIX,
        ];
        let energy = aud_st.bass_energy.max(aud_st.host_peak).clamp(0.0, 1.0);
        let t_now = ui.input(|i| i.time) as f32;
        let mut clicked_node: Option<(String, u8, bool)> = None;
        let mut any_pulse = false;

        let font_name = egui::FontId::proportional(10.2);
        let route_col = egui::Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if is_dark { 58 } else { 70 },
        );

        for zr in [
            super::audio_sync::ROLE_STEREO,
            super::audio_sync::ROLE_LEFT_ONLY,
            super::audio_sync::ROLE_RIGHT_ONLY,
            super::audio_sync::ROLE_MONO_MIX,
            super::audio_sync::ROLE_SUBWOOFER,
            super::audio_sync::ROLE_KARAOKE,
        ] {
            let zp = zone_pos(zr);
            let group = by_role.remove(&zr).unwrap_or_default();
            if group.is_empty() {
                p.circle_filled(zp, 3.0, dot_idle);
                p.text(
                    egui::pos2(zp.x, zp.y + 18.0),
                    egui::Align2::CENTER_CENTER,
                    super::audio_sync::role_label(zr),
                    egui::FontId::proportional(9.6),
                    label_col,
                );
                continue;
            }
            let widths: Vec<f32> = group
                .iter()
                .map(|(_, nm, _, _, _)| {
                    let short: String = nm.chars().take(10).collect();
                    let g = ui.fonts(|f| f.layout_no_wrap(short, font_name.clone(), title_col));
                    (g.size().x + 26.0).clamp(74.0, 126.0)
                })
                .collect();
            let (rects, label_pos) = layout_zone_device_chips(stage_rect, zp, &widths);

            // 先绘柔和声场连接线，使设备胶囊与标签压在最上方清晰可读
            for (idx, chip_rect) in rects.iter().enumerate() {
                let (_, _, _, is_local, active) = &group[idx];
                if *is_local || *active {
                    p.line_segment(
                        [chip_rect.center_bottom(), egui::pos2(listener.x, listener.y - 14.0)],
                        egui::Stroke::new(1.1_f32, route_col),
                    );
                }
            }
            // 区域名固定在胶囊行下方，绝对不重叠
            p.text(
                label_pos,
                egui::Align2::CENTER_CENTER,
                super::audio_sync::role_label(zr),
                egui::FontId::proportional(9.6),
                label_col,
            );

            for (idx, (nid, nname, nrole, is_local, active)) in group.into_iter().enumerate() {
                let chip_rect = rects[idx];
                let pos = chip_rect.center();
                if active && energy > 0.02 {
                    any_pulse = true;
                    let phase = (t_now * 2.1 + idx as f32 * 0.35).fract();
                    let pad = 3.0 + phase * (10.0 + energy * 10.0);
                    let wave_a = ((1.0 - phase) * (42.0 + energy * 72.0)) as u8;
                    p.rect_stroke(
                        chip_rect.expand(pad),
                        12.0 + pad * 0.5,
                        egui::Stroke::new(
                            1.2_f32,
                            egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), wave_a),
                        ),
                        egui::StrokeKind::Outside,
                    );
                }
                let col = if is_local || active { accent } else { node_bg };
                let txt_c = if is_local || active { egui::Color32::WHITE } else { title_col };
                let dot_c = if is_local {
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 225)
                } else if active {
                    ok_col
                } else {
                    egui::Color32::from_rgba_unmultiplied(16, 185, 129, 200)
                };
                p.rect_filled(chip_rect, 12.0, col);
                let dot_cx = chip_rect.left() + 10.5;
                p.circle_filled(egui::pos2(dot_cx, pos.y), 2.8, dot_c);
                let short: String = nname.chars().take(10).collect();
                p.text(
                    egui::pos2(dot_cx + 7.5, pos.y),
                    egui::Align2::LEFT_CENTER,
                    short,
                    font_name.clone(),
                    txt_c,
                );
                if stage_resp.clicked() {
                    if let Some(mp) = stage_resp.interact_pointer_pos() {
                        if chip_rect.expand(3.0).contains(mp) {
                            clicked_node = Some((nid, nrole, is_local));
                        }
                    }
                }
            }
        }
        if any_pulse {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        if let Some((nid, cur_role, is_local)) = clicked_node {
            let cur_idx = role_cycle.iter().position(|&r| r == cur_role).unwrap_or(0);
            let next_role = role_cycle[(cur_idx + 1) % role_cycle.len()];
            if is_local {
                super::audio_set_sound_fx(next_role, lcfg.audio_eq_preset);
                lcfg.audio_channel_role = next_role;
            } else {
                let _ = super::audio_set_peer_role(&nid, next_role);
            }
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("点击设备节点实时切换声场角色")
                .size(11.0)
                .color(dim_col),
        );
    });

    // 2. 局域网设备与路由卡片墙（每台设备：收听它的 + 发给它）
    settings_label(ui, "局域网设备与路由");
    settings_card(ui, |ui| {
        let peers: Vec<_> = online_peers().into_iter().filter(|p| !p.is_localsend()).collect();
        let trusted = lcfg.trusted_peers.clone();
        let mobs = super::connected_mobile_list();
        if aud_st.uplink_active {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("🎧 正在接收来自 {} 的音频", aud_st.uplink_from))
                        .size(12.0)
                        .strong()
                        .color(ok_col),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if twinkle_button(ui, "停止接收", false).clicked() {
                        super::audio_stop_uplink();
                    }
                });
            });
            twinkle_card_break(ui);
        }
        if peers.is_empty() && trusted.is_empty() && mobs.is_empty() {
            ui.label(
                egui::RichText::new(tx("暂无在线或已配对的局域网设备，请先在「局域网快传」中扫码或配对电脑"))
                    .size(11.8)
                    .color(dim_col),
            );
        } else {
            let mut seen = std::collections::HashSet::new();
            let mut rows: Vec<(String, String, String, bool, bool)> = Vec::new();
            for mob in mobs {
                let id = format!("mob:{}", mob.key);
                let nm = if mob.device_name.trim().is_empty() {
                    "手机设备".to_owned()
                } else {
                    mob.device_name
                };
                if seen.insert(id.clone()) {
                    rows.push((id, nm, mob.ip, true, true));
                }
            }
            for p in peers {
                seen.insert(p.id.clone());
                rows.push((p.id, p.name, p.addr, true, false));
            }
            for tp in trusted {
                if seen.insert(tp.id.clone()) {
                    rows.push((tp.id, tp.name, tp.last_addr, false, false));
                }
            }
            for (pid, name, addr, online, is_mobile) in rows {
                let sending_to = super::audio_is_sending_to(&pid);
                let listening_from = if is_mobile {
                    aud_st.uplink_active && aud_st.uplink_from == name
                } else {
                    lcfg.audio_listen_sources.contains(&pid) || (aud_rx.active && aud_rx.peer_id == pid)
                };
                let tag_col = if online { ok_col } else { dim_col };
                let ic = if is_mobile { "📱" } else { "💻" };
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(format!("{ic} {name}")).size(12.6).strong().color(title_col));
                            ui.label(egui::RichText::new(if online { "● 在线" } else { "○ 离线" }).size(10.5).color(tag_col));
                        });
                        let st_line = if sending_to && listening_from {
                            format!("{addr} · 双向收发中")
                        } else if sending_to {
                            format!("{addr} · 本机正在发给它")
                        } else if listening_from {
                            if is_mobile {
                                format!("{addr} · 正在接收手机上行音频")
                            } else {
                                format!("{addr} · 正在收听它的声音 · {}ms", aud_rx.buffered_ms)
                            }
                        } else {
                            addr.clone()
                        };
                        ui.label(egui::RichText::new(st_line).size(10.8).color(dim_col));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if twinkle_button(ui, "📤 发给它", sending_to).clicked() {
                            super::audio_toggle_send_target(&pid);
                        }
                        if twinkle_button(ui, "🎧 收听它的", listening_from).clicked() {
                            super::audio_toggle_listen_source(&pid);
                        }
                    });
                });
                let (mut dev_gain, mut dev_muted) = super::audio_device_volume(&pid);
                let mut dev_vol_changed = false;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("独立音量 {dev_gain}%")).size(10.8).color(dim_col));
                    if twinkle_button(ui, if dev_muted { "已静音" } else { "静音" }, dev_muted).clicked() {
                        dev_muted = !dev_muted;
                        dev_vol_changed = true;
                    }
                    let sw = (ui.available_width() - 12.0).clamp(100.0, 220.0);
                    ui.scope(|ui| {
                        ui.spacing_mut().slider_width = sw;
                        let mut dg_u32 = dev_gain as u32;
                        if ui.add(egui::Slider::new(&mut dg_u32, 0..=150).show_value(false)).changed() {
                            dev_gain = dg_u32 as u16;
                            dev_vol_changed = true;
                        }
                    });
                });
                if dev_vol_changed {
                    super::audio_set_device_volume(&pid, dev_gain, dev_muted);
                }
                twinkle_card_break(ui);
            }
        }
        if !aud_st.listeners.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("实时连接接收端（{} 台）", aud_st.listeners.len()))
                        .size(11.6)
                        .strong()
                        .color(accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if twinkle_button(ui, "断开全部", false).clicked() {
                        super::audio_kick_all();
                    }
                });
            });
            for li in &aud_st.listeners {
                ui.label(
                    egui::RichText::new(format!("• {} ({}) · 缓冲 {}ms · 抖动 {:.1}ms · 丢包 {}", li.name, li.ip, li.buffered_ms, li.jitter_ms, li.loss))
                        .size(11.0)
                        .color(dim_col),
                );
            }
        }
    });

    // 3. 本机声音总控（多耳机/音箱输出）
    settings_label(ui, "本机声音总控（多耳机/音箱输出）");
    settings_card(ui, |ui| {
        let devs_cache_id = egui::Id::new("auraisle_audio_out_devs_cache");
        let mut cached_devs = ctx
            .data(|d| d.get_temp::<Vec<super::audio_sync::AudioOutputDevice>>(devs_cache_id))
            .unwrap_or_else(|| {
                let list = super::audio_list_output_devices();
                ctx.data_mut(|d| d.insert_temp(devs_cache_id, list.clone()));
                list
            });
        settings_control_row_right(ui, "远端音频输出设备", |ui| {
            let cur_lbl = if lcfg.audio_output_device_id.trim().is_empty() {
                tx("跟随 Windows 默认输出").to_owned()
            } else {
                cached_devs
                    .iter()
                    .find(|d| d.id == lcfg.audio_output_device_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| tx("已指定设备").to_owned())
            };
            egui::ComboBox::from_id_salt("dev-audio-out-combo")
                .selected_text(cur_lbl)
                .width(195.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(lcfg.audio_output_device_id.is_empty(), tx("跟随 Windows 默认输出（自动热切）"))
                        .clicked()
                    {
                        lcfg.audio_output_device_id.clear();
                        super::audio_set_output_device("");
                        dirty = true;
                    }
                    for d in &cached_devs {
                        let tag = if d.is_default { format!("{}（系统默认）", d.name) } else { d.name.clone() };
                        if ui.selectable_label(lcfg.audio_output_device_id == d.id, tag).clicked() {
                            lcfg.audio_output_device_id = d.id.clone();
                            super::audio_set_output_device(&d.id);
                            dirty = true;
                        }
                    }
                });
            if twinkle_button(ui, "刷新", false).clicked() {
                cached_devs = super::audio_list_output_devices();
                ctx.data_mut(|d| d.insert_temp(devs_cache_id, cached_devs.clone()));
            }
        });
        twinkle_card_break(ui);
        let mut mo_on = lcfg.audio_multiout_enabled;
        setting_row(
            ui,
            "多耳机/音箱同步复制输出",
            "把本机音频同步复制到额外勾选的播放端，各自支持独立音量与延迟补偿",
            &mut mo_on,
        );
        if mo_on != lcfg.audio_multiout_enabled {
            lcfg.audio_multiout_enabled = mo_on;
            super::audio_set_multiout(mo_on, lcfg.audio_multiout_devices.clone());
            dirty = true;
        }
        if mo_on && !cached_devs.is_empty() {
            let mut mo_changed = false;
            for d in &cached_devs {
                let pos = lcfg.audio_multiout_devices.iter().position(|x| x.device_id == d.id);
                let mut checked = pos.is_some();
                let lbl = if d.is_default {
                    format!("{}（默认·直出）", d.name)
                } else {
                    d.name.clone()
                };
                if ui.checkbox(&mut checked, lbl).changed() {
                    if checked {
                        lcfg.audio_multiout_devices.push(super::audio_sync::MultiOutDeviceCfg {
                            device_id: d.id.clone(),
                            name: d.name.clone(),
                            gain_pct: 100,
                            delay_ms: 0,
                        });
                    } else if let Some(idx) = pos {
                        lcfg.audio_multiout_devices.remove(idx);
                    }
                    mo_changed = true;
                }
                if let Some(idx) = lcfg.audio_multiout_devices.iter().position(|x| x.device_id == d.id) {
                    ui.horizontal(|ui| {
                        ui.add_space(22.0);
                        ui.label(egui::RichText::new(format!("音量 {}%", lcfg.audio_multiout_devices[idx].gain_pct)).size(10.8).color(dim_col));
                        ui.scope(|ui| {
                            ui.spacing_mut().slider_width = 110.0;
                            let mut g = lcfg.audio_multiout_devices[idx].gain_pct as u32;
                            if ui.add(egui::Slider::new(&mut g, 0..=150).show_value(false)).changed() {
                                lcfg.audio_multiout_devices[idx].gain_pct = g as u16;
                                mo_changed = true;
                            }
                        });
                        ui.label(egui::RichText::new(format!("延迟 {}ms", lcfg.audio_multiout_devices[idx].delay_ms)).size(10.8).color(dim_col));
                        ui.scope(|ui| {
                            ui.spacing_mut().slider_width = 110.0;
                            let mut dl = lcfg.audio_multiout_devices[idx].delay_ms as u32;
                            if ui.add(egui::Slider::new(&mut dl, 0..=500).show_value(false)).changed() {
                                lcfg.audio_multiout_devices[idx].delay_ms = dl as u16;
                                mo_changed = true;
                            }
                        });
                    });
                }
            }
            if mo_changed {
                super::audio_set_multiout(lcfg.audio_multiout_enabled, lcfg.audio_multiout_devices.clone());
                dirty = true;
            }
        }
    });

    // 4. 音频诊断日志（排查卡顿/断流/设备切换）
    settings_label(ui, "音频诊断日志");
    settings_card(ui, |ui| {
        let diag_open_id = egui::Id::new("tw_audio_diag_open");
        let mut diag_open = ui.data(|d| d.get_temp::<bool>(diag_open_id)).unwrap_or(false);
        let lines = super::audio_diag_lines();
        let probe_st = super::audio_quality_probe_status();
        ui.horizontal_wrapped(|ui| {
            let probe_lbl = if probe_st.running {
                format!("采集中 {:.0}%…", probe_st.progress * 100.0)
            } else {
                "5秒音质诊断".to_owned()
            };
            if twinkle_button(ui, &probe_lbl, probe_st.running).clicked() && !probe_st.running {
                super::audio_start_quality_probe();
            }
            let toggle_txt = if diag_open { "收起日志" } else { "展开日志" };
            if twinkle_button(ui, toggle_txt, diag_open).clicked() {
                diag_open = !diag_open;
                ui.data_mut(|d| d.insert_temp(diag_open_id, diag_open));
            }
            if twinkle_button(ui, "复制日志", false).clicked() {
                ui.ctx().copy_text(lines.join("\n"));
            }
            if twinkle_button(ui, "打开日志目录", false).clicked() {
                let p = super::audio_diag_path();
                if let Some(dir) = p.parent() {
                    let _ = std::fs::create_dir_all(dir);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                }
            }
            if twinkle_button(ui, "清空日志", false).clicked() {
                super::audio_diag_clear();
            }
        });
        if probe_st.running {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        if !probe_st.summary.is_empty() {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(&probe_st.summary)
                    .size(10.8)
                    .color(if probe_st.running { accent } else { dim_col }),
            );
            if !probe_st.wav_path.is_empty() {
                ui.label(
                    egui::RichText::new(format!("探针 WAV：{}", probe_st.wav_path))
                        .size(10.2)
                        .monospace()
                        .color(dim_col),
                );
            }
        }
        if diag_open {
            ui.add_space(6.0);
            if lines.is_empty() {
                ui.label(
                    egui::RichText::new(tx("开启音频共享后将自动记录缓冲、抖动、丢包与 WASAPI 耗时"))
                        .size(11.0)
                        .color(dim_col),
                );
            } else {
                let start = lines.len().saturating_sub(10);
                let tail = lines[start..].join("\n");
                ui.label(egui::RichText::new(tail).size(10.5).monospace().color(dim_col));
            }
        }
    });

    if dirty {
        let next = lcfg.clone();
        update_config(|c| {
            c.audio_share_enabled = next.audio_share_enabled;
            c.audio_sync_delay_ms = next.audio_sync_delay_ms;
            c.audio_default_codec = next.audio_default_codec;
            c.audio_output_device_id = next.audio_output_device_id;
            c.audio_multiout_enabled = next.audio_multiout_enabled;
            c.audio_multiout_devices = next.audio_multiout_devices;
        });
        super::sync_audio_hub_from_config();
    }
}

pub(crate) fn soundstage_zone_frac(role: u8) -> (f32, f32) {
    match role {
        super::audio_sync::ROLE_LEFT_ONLY => (0.17, 0.34),
        super::audio_sync::ROLE_RIGHT_ONLY => (0.83, 0.34),
        super::audio_sync::ROLE_MONO_MIX => (0.50, 0.56),
        super::audio_sync::ROLE_SUBWOOFER => (0.22, 0.72),
        super::audio_sync::ROLE_KARAOKE => (0.78, 0.72),
        _ => (0.50, 0.24),
    }
}

/// 将同一声场区域内的多个设备胶囊按水平居中排布，超宽自动换行，确保胶囊之间及与区域标签之间零重叠。
pub(crate) fn layout_zone_device_chips(
    stage: egui::Rect,
    anchor: egui::Pos2,
    widths: &[f32],
) -> (Vec<egui::Rect>, egui::Pos2) {
    let chip_h = 24.0_f32;
    let gap_x = 8.0_f32;
    let gap_y = 6.0_f32;
    let pad_x = 10.0_f32;
    let max_row_w = (stage.width() * 0.62).max(156.0).min((stage.width() - pad_x * 2.0).max(80.0));
    let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
    let mut cur_row: Vec<(usize, f32)> = Vec::new();
    let mut cur_w = 0.0_f32;
    for (i, &w_raw) in widths.iter().enumerate() {
        let w = w_raw.max(60.0).min(max_row_w);
        let add = if cur_row.is_empty() { w } else { gap_x + w };
        if !cur_row.is_empty() && cur_w + add > max_row_w {
            rows.push(cur_row);
            cur_row = vec![(i, w)];
            cur_w = w;
        } else {
            cur_row.push((i, w));
            cur_w += add;
        }
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }

    let mut rects = vec![egui::Rect::NOTHING; widths.len()];
    let num_rows = rows.len().max(1);
    let total_h = num_rows as f32 * chip_h + (num_rows - 1) as f32 * gap_y;
    let min_top = stage.top() + 8.0;
    let max_bottom = stage.bottom() - 42.0;
    let mut top_y = (anchor.y - 8.0 - total_h * 0.5).max(min_top);
    if top_y + total_h > max_bottom {
        top_y = (max_bottom - total_h).max(min_top);
    }

    for (r_idx, row) in rows.iter().enumerate() {
        let row_w: f32 = row.iter().map(|(_, w)| *w).sum::<f32>() + (row.len().saturating_sub(1) as f32) * gap_x;
        let min_left = stage.left() + pad_x;
        let max_left = (stage.right() - pad_x - row_w).max(min_left);
        let mut x = (anchor.x - row_w * 0.5).clamp(min_left, max_left);
        let y = top_y + r_idx as f32 * (chip_h + gap_y);
        for &(orig_idx, w) in row {
            rects[orig_idx] = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, chip_h));
            x += w + gap_x;
        }
    }

    let label_y = (top_y + total_h + 11.0).min(stage.bottom() - 26.0);
    (rects, egui::pos2(anchor.x, label_y))
}

#[cfg(test)]
mod soundstage_layout_tests {
    use super::*;

    #[test]
    fn zone_chips_never_overlap_each_other_or_label() {
        let stage = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(560.0, 212.0));
        let (fx, fy) = soundstage_zone_frac(super::super::audio_sync::ROLE_STEREO);
        let anchor = egui::pos2(stage.left() + stage.width() * fx, stage.top() + stage.height() * fy);

        for widths in [vec![74.0, 88.0], vec![74.0, 88.0, 96.0], vec![110.0, 110.0, 110.0, 110.0]] {
            let (rects, label_pos) = layout_zone_device_chips(stage, anchor, &widths);
            let label_rect = egui::Rect::from_center_size(label_pos, egui::vec2(48.0, 12.0));
            assert_eq!(rects.len(), widths.len());
            for (i, r) in rects.iter().enumerate() {
                assert!(r.left() >= stage.left() && r.right() <= stage.right());
                assert!(r.top() >= stage.top() && r.bottom() <= stage.bottom());
                assert!(!r.intersects(label_rect), "chip {i} {r:?} overlapped label {label_rect:?}");
                for (j, r2) in rects.iter().enumerate().skip(i + 1) {
                    assert!(!r.intersects(*r2), "chip {i} {r:?} overlapped chip {j} {r2:?}");
                }
            }
        }
    }
}
