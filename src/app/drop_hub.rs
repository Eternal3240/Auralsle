//! 顶岛拖放中枢：左舱「本地置物架」｜ 右舱「跨机 / 互联直传」（统一集成局域网配对 PC、手机快传与已安装的 OPPO 互联）。

use crate::locale::tx;
use crate::paint::{self, Card, H};
use crate::theme::{self, W};
use eframe::egui::{Color32, Pos2, Rect, Vec2};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitDropKind {
    LanPeer(Option<String>),
    OppoConnect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDropTarget {
    pub kind: SplitDropKind,
    pub label: String,
    pub sublabel: String,
    pub online: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitDropZone {
    LeftShelf,
    RightLan(Option<String>),
    RightOppo,
}

/// 收集当前可用于右舱直传的在线设备。
/// 当检测到已安装并启用 OPPO 互联（`oppo_ready = true`）时，直接复用右舱合并展示，无需额外悬浮球。
pub fn collect_lan_drop_targets(oppo_ready: bool, oppo_sublabel: &str) -> Vec<SplitDropTarget> {
    if cfg!(test) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if oppo_ready {
        out.push(SplitDropTarget {
            kind: SplitDropKind::OppoConnect,
            label: tx("OPPO 互联").to_owned(),
            sublabel: if oppo_sublabel.trim().is_empty() {
                tx("无线直传手机").to_owned()
            } else {
                oppo_sublabel.to_owned()
            },
            online: true,
        });
    }
    if crate::lan_share::is_running() {
        let lcfg = crate::lan_share::config();
        let online = crate::lan_share::online_peers();
        let mob_cnt = crate::lan_share::mobile_client_count();
        for tp in &lcfg.trusted_peers {
            if out.len() >= 3 {
                break;
            }
            if let Some(op) = online.iter().find(|p| p.id == tp.id) {
                out.push(SplitDropTarget {
                    kind: SplitDropKind::LanPeer(Some(tp.id.clone())),
                    label: tp.name.clone(),
                    sublabel: op.os.clone(),
                    online: true,
                });
            }
        }
        for op in &online {
            if out.len() >= 3 {
                break;
            }
            if op.is_localsend() {
                out.push(SplitDropTarget {
                    kind: SplitDropKind::LanPeer(Some(op.id.clone())),
                    label: op.name.clone(),
                    sublabel: tx("LocalSend 直传").to_owned(),
                    online: true,
                });
            }
        }
        if (mob_cnt > 0 || !lcfg.trusted_mobiles.is_empty()) && out.len() < 3 {
            out.push(SplitDropTarget {
                kind: SplitDropKind::LanPeer(None),
                label: tx("手机快传").to_owned(),
                sublabel: if mob_cnt > 0 {
                    format!("{mob_cnt} 台在线 · 仅发手机")
                } else {
                    tx("仅发往手机端").to_owned()
                },
                online: mob_cnt > 0,
            });
        } else if !oppo_ready && out.is_empty() {
            out.push(SplitDropTarget {
                kind: SplitDropKind::LanPeer(None),
                label: tx("手机快传").to_owned(),
                sublabel: tx("仅发往手机端").to_owned(),
                online: false,
            });
        }
    }
    out
}

/// 计算左右弹性分舱矩形 `(left_rect, right_rect, next_ratio, hover_left)`。
pub fn compute_split_rects(
    outer: Rect,
    cursor_local: Option<Pos2>,
    prev_ratio: f32,
    dt: f32,
) -> (Rect, Rect, f32, bool) {
    let gutter = 8.0_f32;
    let split_x = outer.left() + outer.width() * prev_ratio.clamp(0.36, 0.64);
    let hover_right = cursor_local.is_some_and(|p| p.x >= split_x);
    let target_ratio = match cursor_local {
        Some(_) if hover_right => 0.38_f32,
        Some(_) => 0.62_f32,
        None => 0.54_f32,
    };
    let k = (dt.clamp(0.0, 0.08) * 14.0).clamp(0.0, 1.0);
    let ratio = if k <= 0.001 {
        prev_ratio.clamp(0.36, 0.64)
    } else {
        (prev_ratio + (target_ratio - prev_ratio) * k).clamp(0.36, 0.64)
    };
    let usable_w = (outer.width() - gutter).max(80.0);
    let left_w = usable_w * ratio;
    let right_w = usable_w - left_w;
    let left_rect = Rect::from_min_size(outer.min, Vec2::new(left_w, outer.height()));
    let right_rect = Rect::from_min_size(
        Pos2::new(left_rect.right() + gutter, outer.top()),
        Vec2::new(right_w, outer.height()),
    );
    (left_rect, right_rect, ratio, !hover_right)
}

/// 纯几何命中判定：决定松手后落入左舱置物架还是右舱某台设备 / OPPO 互联。
pub fn resolve_split_hit(
    outer: Rect,
    ratio: f32,
    targets: &[SplitDropTarget],
    cursor_local: Option<Pos2>,
) -> SplitDropZone {
    if targets.is_empty() {
        return SplitDropZone::LeftShelf;
    }
    let Some(pt) = cursor_local else {
        return SplitDropZone::LeftShelf;
    };
    let (left_r, right_r, _, _) = compute_split_rects(outer, None, ratio, 0.0);
    if pt.x <= left_r.right() + 4.0 {
        return SplitDropZone::LeftShelf;
    }
    let list_top = right_r.top() + 26.0;
    let list_h = (right_r.bottom() - list_top - 20.0).max(24.0);
    let slot_h = list_h / targets.len() as f32;
    let idx = (((pt.y - list_top) / slot_h).floor() as isize)
        .clamp(0, targets.len().saturating_sub(1) as isize) as usize;
    match &targets[idx].kind {
        SplitDropKind::OppoConnect => SplitDropZone::RightOppo,
        SplitDropKind::LanPeer(pid) => SplitDropZone::RightLan(pid.clone()),
    }
}

/// 绘制顶岛双舱拖放遮罩（左：本地置物架；右：跨机 / 互联直传）。
pub fn draw_split_drag_overlay(
    c: &Card,
    t: f64,
    cursor_local: Option<Pos2>,
    ratio: f32,
    targets: &[SplitDropTarget],
) {
    let outer = Rect::from_min_size(Pos2::new(36.0, 34.0), Vec2::new(347.0, 188.0));
    let (left_r, right_r, _, _) = compute_split_rects(outer, None, ratio, 0.0);
    let hit = resolve_split_hit(outer, ratio, targets, cursor_local);
    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
    let ok_col = Color32::from_rgb(52, 211, 153);
    let oppo_col = Color32::from_rgb(20, 184, 166);
    let hover_left = matches!(hit, SplitDropZone::LeftShelf);
    let has_oppo = targets.iter().any(|x| matches!(x.kind, SplitDropKind::OppoConnect));

    // 高遮蔽暗底，防止背后置物架缩略图与文字干扰
    c.fill(
        outer.left(),
        outer.top(),
        outer.width(),
        outer.height(),
        12.0,
        Color32::from_black_alpha(188),
    );

    // 左舱：本地置物架
    c.fill(
        left_r.left(),
        left_r.top(),
        left_r.width(),
        left_r.height(),
        12.0,
        if hover_left {
            Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), 56)
        } else {
            Color32::from_rgba_unmultiplied(28, 32, 42, 165)
        },
    );
    c.dashed(
        left_r.left(),
        left_r.top(),
        left_r.width(),
        left_r.height(),
        12.0,
        if hover_left { 1.5 } else { 1.1 },
        if hover_left {
            Color32::from_white_alpha(238)
        } else {
            Color32::from_white_alpha(105)
        },
        t as f32 * 14.0,
    );
    let bob = if hover_left {
        ((t * 5.0).sin() as f32 * 0.5 + 0.5) * 3.0
    } else {
        0.0
    };
    paint::tray(
        c,
        left_r.center().x,
        left_r.center().y - 16.0,
        30.0,
        bob,
        theme::WHITE,
        Color32::from_gray(90),
    );
    c.centered_text(
        left_r.center().x,
        left_r.center().y + 18.0,
        &tx("松手放进置物架"),
        11.2,
        W::Semibold,
        theme::WHITE,
        H::Center,
    );
    c.centered_text(
        left_r.center().x,
        left_r.center().y + 34.0,
        &tx("本机路径暂存"),
        8.6,
        W::Regular,
        Color32::from_gray(196),
        H::Center,
    );

    // 右舱：跨机 / 互联直传
    let hover_right = !hover_left;
    c.fill(
        right_r.left(),
        right_r.top(),
        right_r.width(),
        right_r.height(),
        12.0,
        if hover_right {
            Color32::from_rgba_unmultiplied(16, 185, 129, 52)
        } else {
            Color32::from_rgba_unmultiplied(24, 34, 38, 165)
        },
    );
    c.dashed(
        right_r.left(),
        right_r.top(),
        right_r.width(),
        right_r.height(),
        12.0,
        if hover_right { 1.5 } else { 1.1 },
        if hover_right {
            ok_col
        } else {
            Color32::from_white_alpha(105)
        },
        -(t as f32 * 14.0),
    );
    c.centered_text(
        right_r.center().x,
        right_r.top() + 14.0,
        &tx(if has_oppo { "跨机 / 互联直传" } else { "跨机 / 手机直传" }),
        9.4,
        W::Semibold,
        if hover_right { ok_col } else { Color32::from_gray(220) },
        H::Center,
    );

    let gap = 6.0;
    let card_x = right_r.left() + 8.0;
    let card_w = (right_r.width() - 16.0).max(60.0);
    let list_top = right_r.top() + 26.0;
    let list_h = (right_r.bottom() - list_top - 22.0).max(32.0);
    let n = targets.len().max(1);
    let card_h = ((list_h - gap * (n - 1) as f32) / n as f32).clamp(34.0, 68.0);
    for (i, tgt) in targets.iter().enumerate() {
        let cy0 = list_top + i as f32 * (card_h + gap);
        let is_oppo = matches!(tgt.kind, SplitDropKind::OppoConnect);
        let is_hov = match (&hit, &tgt.kind) {
            (SplitDropZone::RightOppo, SplitDropKind::OppoConnect) => true,
            (SplitDropZone::RightLan(pid), SplitDropKind::LanPeer(tpid)) => pid == tpid,
            _ => false,
        };
        let dot_col = if is_oppo {
            oppo_col
        } else if tgt.online {
            ok_col
        } else {
            Color32::from_rgb(251, 191, 36)
        };
        c.fill(
            card_x,
            cy0,
            card_w,
            card_h,
            9.0,
            if is_hov {
                Color32::from_rgba_unmultiplied(dot_col.r(), dot_col.g(), dot_col.b(), 108)
            } else {
                Color32::from_white_alpha(22)
            },
        );
        if is_hov {
            c.stroke(card_x, cy0, card_w, card_h, 9.0, 1.3, dot_col);
        }
        c.circle(card_x + 12.0, cy0 + card_h * 0.5, 3.4, dot_col);
        let name = c.fit(&tgt.label, 9.8, W::Semibold, (card_w - 28.0).max(30.0));
        c.text(card_x + 21.0, cy0 + card_h * 0.5 - 2.0, &name, 9.8, W::Semibold, theme::WHITE, H::Left);
        let sub = c.fit(&tgt.sublabel, 7.9, W::Regular, (card_w - 28.0).max(30.0));
        c.text(card_x + 21.0, cy0 + card_h * 0.5 + 10.5, &sub, 7.9, W::Regular, Color32::from_gray(208), H::Left);
    }

    c.centered_text(
        right_r.center().x,
        right_r.bottom() - 9.0,
        &tx("支持文件与文件夹"),
        7.6,
        W::Regular,
        Color32::from_gray(192),
        H::Center,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_rects_expand_hovered_side_and_hit_test_routes_properly() {
        let outer = Rect::from_min_size(Pos2::new(36.0, 34.0), Vec2::new(347.0, 188.0));
        let (l1, r1, ratio_l, hov_l) = compute_split_rects(outer, Some(Pos2::new(80.0, 120.0)), 0.54, 0.05);
        assert!(hov_l);
        assert!(ratio_l > 0.54);
        assert!(r1.left() > l1.right());

        let (_, _, ratio_r, hov_r) = compute_split_rects(outer, Some(Pos2::new(340.0, 120.0)), 0.54, 0.05);
        assert!(!hov_r);
        assert!(ratio_r < 0.54);

        let targets = vec![
            SplitDropTarget {
                kind: SplitDropKind::OppoConnect,
                label: "OPPO 互联".to_owned(),
                sublabel: "无线直传".to_owned(),
                online: true,
            },
            SplitDropTarget {
                kind: SplitDropKind::LanPeer(Some("pc-a".to_owned())),
                label: "Laptop".to_owned(),
                sublabel: "Windows".to_owned(),
                online: true,
            },
            SplitDropTarget {
                kind: SplitDropKind::LanPeer(None),
                label: "Phone".to_owned(),
                sublabel: "1".to_owned(),
                online: true,
            },
        ];
        assert_eq!(resolve_split_hit(outer, 0.54, &targets, Some(Pos2::new(100.0, 100.0))), SplitDropZone::LeftShelf);
        assert_eq!(resolve_split_hit(outer, 0.54, &targets, Some(Pos2::new(300.0, 75.0))), SplitDropZone::RightOppo);
        assert_eq!(resolve_split_hit(outer, 0.54, &targets, Some(Pos2::new(300.0, 130.0))), SplitDropZone::RightLan(Some("pc-a".to_owned())));
        assert_eq!(resolve_split_hit(outer, 0.54, &targets, Some(Pos2::new(300.0, 190.0))), SplitDropZone::RightLan(None));
    }
}
