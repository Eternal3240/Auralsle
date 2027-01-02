use super::*;

pub(crate) fn switch(ui:&mut egui::Ui,value:&mut bool)->bool {
    crate::bencho_ui::liq_toggle(ui, value)
}
/// 设置页版式：标签列宽、开关尺寸、控件与卡片右边缘之间的固定留白。
pub(crate) const SETTINGS_LABEL_W: f32 = 80.0;
/// [窄宽排版] 卡片内可用宽度栈：`settings_card` 入栈、退出时出栈。
pub(crate) const CARD_W_STACK: &str = "auralsle_settings_card_w_stack";
/// [窄宽排版] 控件行右侧可用宽度栈：`settings_control_row` 入栈、退出时出栈。
pub(crate) const CTL_W_STACK: &str = "auralsle_settings_ctl_w_stack";
/// [全页等宽基准] 由设置页唯一 ScrollArea 在页面顶层锁定的内容右边界（不含右侧滚动条排水沟）。
pub(crate) const CANON_PAGE_RIGHT_KEY: &str = "auraisle_canon_page_right";

pub(crate) fn push_layout_width(ui: &egui::Ui, key: &str, w: f32) {
    let id = egui::Id::new(key);
    let mut stack = ui.data(|d| d.get_temp::<Vec<f32>>(id)).unwrap_or_default();
    stack.push(w);
    ui.data_mut(|d| d.insert_temp(id, stack));
}

pub(crate) fn pop_layout_width(ui: &egui::Ui, key: &str) {
    let id = egui::Id::new(key);
    let mut stack = ui.data(|d| d.get_temp::<Vec<f32>>(id)).unwrap_or_default();
    stack.pop();
    ui.data_mut(|d| d.insert_temp(id, stack));
}

/// 返回设置页唯一 ScrollArea 锁定的内容右边界，避免任何卡片/控件向右侵入滚动条排水沟。
pub(crate) fn canonical_page_right(ui: &egui::Ui) -> Option<f32> {
    ui.data(|d| d.get_temp::<f32>(egui::Id::new(CANON_PAGE_RIGHT_KEY)))
        .filter(|v| v.is_finite() && *v > 120.0)
}

/// 就地取当前可用宽度：优先控件行右侧的余量，其次卡片内宽度、页面规范右缘，最后退回 egui 自己的估计。
pub(crate) fn layout_avail_w(ui: &egui::Ui) -> f32 {
    let ctl = ui.data(|d| d.get_temp::<Vec<f32>>(egui::Id::new(CTL_W_STACK))).and_then(|v| v.last().copied());
    let card = ui.data(|d| d.get_temp::<Vec<f32>>(egui::Id::new(CARD_W_STACK))).and_then(|v| v.last().copied());
    let page_w = canonical_page_right(ui)
        .map(|r| (r - ui.cursor().left()).max(120.0))
        .unwrap_or(f32::INFINITY);
    let max_w = (ui.max_rect().right() - ui.cursor().left()).max(120.0);
    let avail = ui.available_width();
    ctl.unwrap_or(f32::INFINITY)
        .min(card.unwrap_or(f32::INFINITY))
        .min(page_w)
        .min(max_w)
        .min(avail)
        .max(120.0)
}

pub(crate) fn settings_page_scope<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let real_w = canonical_page_right(ui)
        .map(|r| (r - ui.cursor().left()).max(160.0))
        .unwrap_or_else(|| {
            (ui.max_rect().right() - ui.cursor().left())
                .min(ui.available_width())
                .max(160.0)
        });
    let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(real_w, 4000.0));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_min_width(real_w);
            ui.set_max_width(real_w);
            let mut page_clip = ui.clip_rect();
            page_clip.max.x = page_clip.max.x.min(ui.cursor().left() + real_w + 1.0);
            ui.set_clip_rect(page_clip);
            add(ui)
        },
    )
    .inner
}
pub(crate) const SETTINGS_TAB_APPEARANCE: usize = 0;
pub(crate) const SETTINGS_TAB_PAGES: usize = 10;
pub(crate) const SETTINGS_TAB_WIRELESS: usize = 20;
pub(crate) const SETTINGS_TAB_BATTERY: usize = 24;
#[cfg_attr(not(feature = "sdk-js"), allow(dead_code))]
pub(crate) const SETTINGS_TAB_PLUGINS: usize = 22;
#[cfg(feature = "sdk-js")]
pub(crate) const SETTINGS_TAB_PLUGIN_DETAIL: usize = 23;
pub(crate) const SETTINGS_SWITCH_W: f32 = 44.0;
#[allow(dead_code)]
pub(crate) const SETTINGS_ROW_GAP: f32 = 16.0;
pub(crate) const PAGE_VISIBILITY_ACTION_WIDTH: f32 = 92.0;

pub(crate) fn page_visibility_action(ui: &mut egui::Ui, on: bool, hidden: bool, can_disable: bool) -> bool {
    let label = if hidden { "显示入口" } else if on { "关闭并隐藏" } else { "隐藏入口" };
    let response = ui.add_enabled_ui(can_disable, |ui| {
        ui.add_sized(
            [PAGE_VISIBILITY_ACTION_WIDTH, 26.0],
            egui::Button::new(egui::RichText::new(label).size(12.0)).frame(false),
        )
    })
    .inner
    .on_disabled_hover_text("至少保留一个页面");
    if response.clicked() {
        ui.ctx().request_repaint();
    }
    response.clicked()
}

pub(crate) fn fluent_chip_toggle(ui: &mut egui::Ui, value: &mut bool, label: &str) -> bool {
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let skin = current_settings_skin_theme(&ctx);
    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
    let txt = crate::locale::tx(label);
    let font = egui::FontId::proportional(11.4);
    let galley = ui.fonts(|f| f.layout_no_wrap(txt.clone(), font.clone(), Color32::WHITE));
    let w = (galley.size().x + 26.0).max(52.0);
    let h = 24.0_f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::click());
    let hovered = resp.hovered();
    let on = *value;
    let fill = if on {
        Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 42 } else { 26 })
    } else if hovered {
        crate::paint::mix(skin.bg_ctrl, acc, 0.12)
    } else {
        skin.bg_ctrl
    };
    let stroke_col = if on {
        Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), if dark { 165 } else { 150 })
    } else {
        skin.border
    };
    let p = ui.painter();
    p.rect_filled(rect, 12.0, fill);
    p.rect_stroke(rect, 12.0, egui::Stroke::new(1.0_f32, stroke_col), egui::StrokeKind::Inside);
    let dot_c = egui::pos2(rect.left() + 10.5, rect.center().y);
    if on {
        p.circle_filled(dot_c, 3.0, acc);
    } else {
        p.circle_stroke(
            dot_c,
            2.8,
            egui::Stroke::new(1.1_f32, settings_color(&ctx, Color32::from_gray(142), Color32::from_gray(120))),
        );
    }
    let fg = if on {
        settings_color(&ctx, Color32::WHITE, Color32::from_rgb(20, 26, 36))
    } else {
        settings_color(&ctx, Color32::from_gray(190), Color32::from_rgb(80, 88, 102))
    };
    p.text(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        txt,
        font,
        fg,
    );
    let clicked = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    if clicked {
        *value = !*value;
    }
    clicked
}

pub(crate) fn settings_apply_style(ui: &mut egui::Ui) {
    let ctx = &ui.ctx().clone();
    ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32,
        settings_color(ctx, Color32::from_rgb(52, 52, 57), Color32::from_rgb(233, 235, 240)),
    );
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
    ui.style_mut().text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
    ui.visuals_mut().override_text_color = Some(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41)));
    ui.visuals_mut().extreme_bg_color = settings_color(ctx, Color32::from_rgb(0x23, 0x23, 0x25), Color32::WHITE);
    let fill = settings_color(ctx, Color32::from_rgb(50, 50, 54), Color32::from_rgb(228, 231, 236));
    let hover = settings_color(ctx, Color32::from_rgb(65, 65, 71), Color32::from_rgb(216, 222, 231));
    let pressed = settings_color(ctx, Color32::from_rgb(38, 38, 43), Color32::from_rgb(196, 204, 216));
    ui.visuals_mut().widgets.inactive.bg_fill = fill;
    ui.visuals_mut().widgets.hovered.bg_fill = hover;
    ui.visuals_mut().widgets.active.bg_fill = pressed;
    ui.spacing_mut().button_padding = egui::vec2(12.0, 5.0);
    ui.spacing_mut().interact_size.y = 28.0;
    let widgets = &mut ui.visuals_mut().widgets;
    for (w, f, exp) in [
        (&mut widgets.inactive, fill, 0.0),
        (&mut widgets.hovered, hover, 0.0),
        (&mut widgets.active, pressed, -0.8),
    ] {
        w.corner_radius = egui::CornerRadius::same(7);
        w.weak_bg_fill = f;
        w.bg_stroke = egui::Stroke::NONE;
        w.expansion = exp;
    }
    ui.style_mut().interaction.selectable_labels = false;
    ui.visuals_mut().interact_cursor = Some(egui::CursorIcon::PointingHand);
    ui.visuals_mut().selection.bg_fill = settings_color(ctx, Color32::from_rgb(45, 105, 165), Color32::from_rgb(209, 226, 248));
}

pub(crate) fn settings_modal_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::new()
        .fill(settings_color(ctx, Color32::from_rgb(36, 36, 40), Color32::WHITE))
        .corner_radius(14.0)
        .inner_margin(egui::Margin::same(20))
        .stroke(egui::Stroke::new(1.0_f32,
            settings_color(ctx, Color32::from_rgb(58, 58, 64), Color32::from_rgb(222, 225, 231)),
        ))
        .shadow(egui::Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(90),
        })
}

pub(crate) fn settings_modal_title(ui: &mut egui::Ui, title: &str) -> bool {
    let title_tr = crate::locale::translate_text(title);
    let title = title_tr.as_ref();
    let ctx = &ui.ctx().clone();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title)
                .size(16.0)
                .strong()
                .color(settings_color(ctx, Color32::WHITE, Color32::from_rgb(30, 34, 41))),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui
                .add(egui::Button::new(egui::RichText::new("×").size(18.0)).frame(false))
                .on_hover_text(crate::locale::tx("关闭窗口"))
                .clicked();
        });
    });
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(6.0);
    close
}

/// [Twinkle Tray 全量皮肤] 设置窗口专用调色板 —— 原样搬 Twinkle 1.17.2 `vars.b9008e01.css`
/// 的 Win11 两组取值（浅色 `#f1f3f9 / #ffffff98 / #f2f2f2`，暗色 `#202020 / #ffffff0a / #242424`）。
/// 岛体自己的皮肤只作用于岛体，设置窗口按用户要求"完完全全"用 Twinkle 的界面语言。
pub(crate) fn twinkle_settings_skin(dark: bool) -> SettingsSkinTheme {
    // [关键根因修复：wgpu 线性空间 vs Chromium sRGB 空间 Alpha 混合差异]
    // 在 wgpu D3D12 (Bgra8UnormSrgb) 下，若直接传 `rgba(255,255,255,10)` (`#ffffff0a`)，GPU 会在
    // 线性光空间做混合再转回 sRGB（gamma 2.2），导致 `#202020` 上的 `#ffffff0a` 被洗白成刺眼的水泥灰 `RGB(87,87,87)` (`#575757`)！
    // 而 Electron/Chromium 是在 sRGB 空间直接混合：`34*(1-10/255) + 255*(10/255) = 43` (`#2B2B2B`)。
    // 因此这里直接给出 sRGB 预合成后的不透明真值，1:1 像素级对齐图二 (`image_93848d.jpg`)：
    // - 暗色主背景 `bg_main` / `bg_side`: `RGB(34, 34, 34)` (`#222222`)
    // - 暗色卡片底 `bg_card`: `RGB(43, 43, 43)` (`#2B2B2B`)
    // - 暗色按钮/下拉框底 `bg_ctrl`: `RGB(51, 51, 51)` (`#333333`)
    // - 暗色卡片内描边 `border`: `RGB(38, 38, 38)` (`#262626`，对应 `inset 0 0 0 1px rgba(0,0,0,0.08)`)
    if dark {
        SettingsSkinTheme {
            bg_main: Color32::from_rgb(0x22, 0x22, 0x22),
            bg_side: Color32::from_rgb(0x22, 0x22, 0x22),
            bg_card: Color32::from_rgb(0x2b, 0x2b, 0x2b),
            bg_ctrl: Color32::from_rgb(0x33, 0x33, 0x33),
            border: Color32::from_rgb(0x26, 0x26, 0x26),
        }
    } else {
        SettingsSkinTheme {
            bg_main: Color32::from_rgb(0xf1, 0xf3, 0xf9),
            bg_side: Color32::from_rgb(0xf1, 0xf3, 0xf9),
            bg_card: Color32::from_rgb(0xfb, 0xfc, 0xfe),
            bg_ctrl: Color32::from_rgb(0xff, 0xff, 0xff),
            border: Color32::from_rgb(0xe2, 0xe4, 0xea),
        }
    }
}

/// Twinkle 卡片水平内边距（`.parent-panel { padding:10px }` + `.content-area { padding:10px }` = 20px）。
pub(crate) const TW_CARD_PAD: f32 = 20.0;
/// Twinkle 卡片垂直内边距（16px）。
pub(crate) const TW_CARD_PAD_V: f32 = 16.0;
/// Twinkle 卡片圆角（`border-radius:4px`）。
pub(crate) const TW_CARD_RADIUS: f32 = 4.0;
/// Twinkle 行标题字号（`.option-title { font-size:16px }`）。
pub(crate) const TW_ROW_TITLE: f32 = 16.0;
/// Twinkle 行说明字号（`.option-description { font-size:12.5px; opacity:.75 }`）。
#[allow(dead_code)]
pub(crate) const TW_ROW_DESC: f32 = 12.5;

/// [Twinkle Tray `.parent-panel` 核心双栏垂直居中排版引擎]
/// 先精确排版左侧 `.option-title` (`16px`) 与 `.option-description` (`12.5px`) 的 Galley 高度，
/// 再按 `row_h = text_h.max(ctrl_h)` 分配整行精确矩形，将左侧文案与右侧 `.input-area` 控件同时严格锚定在
/// `row_rect.center().y` 垂直中线上（彻底杜绝 `egui` 无限高度 `max_rect` 下 `Align::Center` 拉伸或偏顶的顽疾）。
pub(crate) fn twinkle_parent_panel<R>(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    ctrl_w: f32,
    ctrl_h: f32,
    add_ctrl: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    let (row_resp, _, out) =
        twinkle_parent_panel_impl(ui, title, description, false, ui.is_enabled(), ctrl_w, ctrl_h, add_ctrl);
    (row_resp, out)
}

pub(crate) fn twinkle_parent_panel_impl<R>(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    clickable_title: bool,
    ctrl_enabled: bool,
    ctrl_w: f32,
    ctrl_h: f32,
    add_ctrl: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, bool, R) {
    let title_tr = crate::locale::translate_text(title);
    let title = title_tr.as_ref();
    let desc_tr = crate::locale::translate_text(description);
    let description = desc_tr.as_ref();
    let ctx = ui.ctx().clone();
    let ui_enabled = ui.is_enabled();
    let row_w = layout_avail_w(ui).max(180.0);
    let max_ctrl_w = (row_w - 110.0).max(ctrl_w.min(row_w * 0.48)).min(row_w * 0.54);
    let eff_ctrl_w = ctrl_w.min(max_ctrl_w.max(84.0));
    let text_w = (row_w - eff_ctrl_w - 20.0).max(80.0);
    let base_title_col = if ui_enabled || clickable_title {
        settings_color(&ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26))
    } else {
        settings_color(&ctx, Color32::from_gray(116), Color32::from_gray(152))
    };
    let desc_col = if ui_enabled {
        settings_color(&ctx, Color32::from_rgb(182, 182, 182), Color32::from_rgb(90, 92, 98))
    } else {
        settings_color(&ctx, Color32::from_gray(94), Color32::from_gray(168))
    };

    let _ = desc_col;
    let desc_trimmed = description.trim();
    let base_galley = ctx.fonts(|f| {
        f.layout(
            title.to_owned(),
            egui::FontId::proportional(TW_ROW_TITLE),
            base_title_col,
            text_w,
        )
    });

    let t_w = base_galley.size().x.min(text_w);
    let t_h = base_galley.size().y;
    let text_total_h = t_h;
    let row_h = text_total_h.max(ctrl_h).max(28.0) + 4.0;

    let (row_rect, mut row_resp) = ui.allocate_exact_size(egui::vec2(row_w, row_h), egui::Sense::hover());
    let text_top = row_rect.center().y - text_total_h * 0.5;
    let mut title_clicked = false;
    let title_galley = if clickable_title {
        let hit_r = egui::Rect::from_min_size(
            egui::pos2(row_rect.left(), text_top - 2.0),
            egui::vec2(t_w.max(24.0), t_h + 4.0),
        );
        let t_resp = ui
            .interact(
                hit_r,
                ui.make_persistent_id(("tw-row-title-jump", title)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        title_clicked = t_resp.clicked();
        if t_resp.hovered() {
            let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
            let hov_col = crate::paint::mix(base_title_col, acc, 0.72);
            ctx.fonts(|f| {
                f.layout(
                    title.to_owned(),
                    egui::FontId::proportional(TW_ROW_TITLE),
                    hov_col,
                    text_w,
                )
            })
        } else {
            base_galley
        }
    } else {
        base_galley
    };
    ui.painter().galley(egui::pos2(row_rect.left(), text_top), title_galley, base_title_col);

    let ctrl_rect = egui::Rect::from_min_size(
        egui::pos2(row_rect.right() - eff_ctrl_w, row_rect.center().y - ctrl_h * 0.5),
        egui::vec2(eff_ctrl_w, ctrl_h),
    );
    let mut ctrl_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(ctrl_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    ctrl_ui.set_clip_rect(ctrl_rect.intersect(ui.clip_rect()));
    push_layout_width(&ctrl_ui, CTL_W_STACK, eff_ctrl_w);
    let r_out = if ctrl_enabled {
        add_ctrl(&mut ctrl_ui)
    } else {
        ctrl_ui.add_enabled_ui(false, |ui| add_ctrl(ui)).inner
    };
    pop_layout_width(&ctrl_ui, CTL_W_STACK);
    if !desc_trimmed.is_empty() && should_show_row_hover_tip(title) {
        row_resp = row_resp.on_hover_text(desc_trimmed);
    }
    (row_resp, title_clicked, r_out)
}

pub(crate) fn should_show_row_hover_tip(title: &str) -> bool {
    const IMPORTANT: [&str; 31] = [
        "兼容渲染", "图形", "截图和录屏", "像素偏移", "顶栏适配", "临时避让", "主屏最大化或全屏时自动简化",
        "开机自启", "自动启动", "读取通知", "隐私", "正文", "指纹", "静音",
        "专注", "免打扰", "原生通知", "通知镜像", "拖放文件", "仅读", "代理",
        "权限", "沙盒", "审批", "挂起", "Hook", "钩子", "CLI", "脚本", "凭据", "HTTP",
    ];
    IMPORTANT.iter().any(|k| title.contains(k))
}

/// 开关行：左侧 `16px` 标题 + `12.5px` 说明，右侧垂直居中的 Twinkle `44×20` 开关。
/// [第 10 批 · 取消状态词] Twinkle 的 `inputToggle` 本身就用「蓝色=开 / 灰色=关」表达状态，
/// 再补一个「开启 / 关闭」文字是重复信息，且把控件列越推越宽（图七红框）。
pub(crate) fn setting_row(ui: &mut egui::Ui, title: &str, description: &str, value: &mut bool) {
    twinkle_parent_panel(ui, title, description, SETTINGS_SWITCH_W, 24.0, |ui| {
        switch(ui, value);
    });
}

/// 独立可跳转标题的开关行（点击一级文字即使在右侧开关禁用时也能跳转）。
pub(crate) fn setting_row_with_clickable_title(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    value: &mut bool,
    switch_enabled: bool,
) -> bool {
    let (_, title_clicked, _) = twinkle_parent_panel_impl(
        ui,
        title,
        description,
        true,
        switch_enabled,
        SETTINGS_SWITCH_W,
        24.0,
        |ui| {
            switch(ui, value);
        },
    );
    title_clicked
}

/// 独立成卡的 Twinkle 开关项（`.settings-option-elem`）。
pub(crate) fn setting_row_card(ui: &mut egui::Ui, title: &str, description: &str, value: &mut bool) {
    settings_card(ui, |ui| {
        setting_row(ui, title, description, value);
    });
}

/// [Twinkle Tray `.parent-panel` 下拉选择行]：
/// 左侧垂直居中堆叠 `16px` 标题 + `12.5px` 说明，右侧垂直居中放置 `148×36` Twinkle `<select>` 下拉框。
pub(crate) fn setting_select_row<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    id_salt: impl std::hash::Hash,
    selected_text: &str,
    value: &mut T,
    options: &[(T, S)],
) -> bool {
    use std::hash::{Hash, Hasher};
    let selected_tr = crate::locale::translate_text(selected_text);
    let selected_text = selected_tr.as_ref();
    let translated_options: Vec<(T, String)> = options
        .iter()
        .map(|(v, s)| (v.clone(), crate::locale::translate_text(s.as_ref()).into_owned()))
        .collect();
    let options = translated_options.as_slice();
    let prev = value.clone();
    let row_w = layout_avail_w(ui).max(180.0);
    let min_w = (row_w * 0.42).clamp(112.0, 148.0);
    let max_w = (row_w * 0.54).max(min_w);

    let mut sh = std::collections::hash_map::DefaultHasher::new();
    id_salt.hash(&mut sh);
    let salt_hash = sh.finish();
    let mut kh = std::collections::hash_map::DefaultHasher::new();
    selected_text.hash(&mut kh);
    options.len().hash(&mut kh);
    for (_, s) in options {
        s.as_str().hash(&mut kh);
    }
    let key_hash = kh.finish();
    let cache_id = egui::Id::new(("rb_sel_w", salt_hash));
    let max_label_w = if let Some((h, w)) = ui.ctx().data(|d| d.get_temp::<(u64, f32)>(cache_id)) {
        if h == key_hash {
            w
        } else {
            let measured = ui.fonts(|f| {
                std::iter::once(selected_text)
                    .chain(options.iter().map(|(_, s)| s.as_ref()))
                    .map(|text| {
                        f.layout_no_wrap(text.to_owned(), egui::FontId::proportional(14.0), Color32::WHITE)
                            .size()
                            .x
                    })
                    .fold(0.0_f32, f32::max)
            });
            ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key_hash, measured)));
            measured
        }
    } else {
        let measured = ui.fonts(|f| {
            std::iter::once(selected_text)
                .chain(options.iter().map(|(_, s)| s.as_ref()))
                .map(|text| {
                    f.layout_no_wrap(text.to_owned(), egui::FontId::proportional(14.0), Color32::WHITE)
                        .size()
                        .x
                })
                .fold(0.0_f32, f32::max)
        });
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key_hash, measured)));
        measured
    };

    let select_w = (max_label_w + 50.0).clamp(min_w, max_w);
    twinkle_parent_panel(ui, title, description, select_w, 36.0, |ui| {
        react_bits_combo(ui, salt_hash, selected_text, select_w, value, options);
    });
    *value != prev
}

/// 独立成卡的 Twinkle 下拉选择项（`.settings-option-elem`）。
pub(crate) fn setting_select_card<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    id_salt: impl std::hash::Hash,
    selected_text: &str,
    value: &mut T,
    options: &[(T, S)],
) -> bool {
    let mut changed = false;
    settings_card(ui, |ui| {
        changed = setting_select_row(ui, title, description, id_salt, selected_text, value, options);
    });
    changed
}

pub(crate) fn draw_pressable_twinkle_btn(
    ui: &mut egui::Ui,
    label: &str,
    primary: bool,
    font_size: f32,
    pad_x: f32,
    min_w: f32,
    height: f32,
    corner_r: f32,
) -> egui::Response {
    let label_tr = crate::locale::translate_text(label);
    let label = label_tr.as_ref();
    let ctx = ui.ctx().clone();
    let enabled = ui.is_enabled();
    let dark = ctx.style().visuals.dark_mode;
    let raw_acc = if cfg!(test) {
        Color32::from_rgb(76, 194, 255)
    } else {
        crate::auralsle_ai_status::plugins::active_accent_color()
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(font_size),
        Color32::WHITE,
    );
    let desired = egui::vec2((galley.size().x + pad_x * 2.0).max(min_w), height);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();

    let base_fill = if !enabled {
        if dark { Color32::from_rgb(0x2b, 0x2b, 0x2e) } else { Color32::from_rgb(0xed, 0xef, 0xf3) }
    } else if primary {
        if dark {
            crate::paint::mix(raw_acc, Color32::WHITE, 0.22)
        } else {
            crate::paint::mix(raw_acc, Color32::BLACK, 0.12)
        }
    } else if dark {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::WHITE
    };

    let fill = if !enabled {
        base_fill
    } else if pressed {
        if primary {
            crate::paint::mix(base_fill, Color32::BLACK, if dark { 0.24 } else { 0.22 })
        } else if dark {
            Color32::from_rgb(0x24, 0x24, 0x27)
        } else {
            Color32::from_rgb(0xe3, 0xe6, 0xee)
        }
    } else if hovered {
        if primary {
            crate::paint::mix(base_fill, Color32::WHITE, if dark { 0.10 } else { 0.08 })
        } else if dark {
            Color32::from_rgb(0x3e, 0x3e, 0x42)
        } else {
            Color32::from_rgb(0xf4, 0xf6, 0xfa)
        }
    } else {
        base_fill
    };

    let stroke_col = if !enabled {
        if dark { Color32::TRANSPARENT } else { Color32::from_rgb(0xd8, 0xdc, 0xe4) }
    } else if primary {
        fill
    } else if dark {
        Color32::TRANSPARENT
    } else if pressed {
        Color32::from_rgb(0xc2, 0xc7, 0xd2)
    } else {
        Color32::from_rgb(0xd0, 0xd4, 0xdc)
    };

    let fg = if !enabled {
        if dark { Color32::from_gray(112) } else { Color32::from_gray(150) }
    } else if primary {
        if dark { Color32::from_rgb(0x1b, 0x1d, 0x22) } else { Color32::WHITE }
    } else if pressed {
        if dark { Color32::from_rgb(218, 222, 230) } else { Color32::from_rgb(44, 48, 56) }
    } else if dark {
        Color32::from_rgb(240, 240, 240)
    } else {
        Color32::from_rgb(24, 24, 26)
    };

    let draw_rect = if pressed {
        rect.shrink2(egui::vec2(1.0, 0.8)).translate(egui::vec2(0.0, 1.0))
    } else {
        rect
    };
    let p = ui.painter();
    p.rect_filled(draw_rect, corner_r, fill);
    p.rect_stroke(
        draw_rect,
        corner_r,
        egui::Stroke::new(1.0_f32, stroke_col),
        egui::StrokeKind::Inside,
    );
    let label_galley = p.layout_no_wrap(label.to_owned(), egui::FontId::proportional(font_size), fg);
    let text_pos = draw_rect.center() - label_galley.size() * 0.5;
    p.galley(text_pos, label_galley, fg);

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// [Twinkle Tray `body[data-is-win11=true] .button`] 标准圆角 6px 按钮
pub(crate) fn twinkle_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    draw_pressable_twinkle_btn(ui, label, primary, 12.5, 12.0, 64.0, 28.0, 7.0)
}

/// 行内紧凑操作按钮（圆角 6px，统一支持悬停与按压下沉/变色反馈）
pub(crate) fn twinkle_small_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    draw_pressable_twinkle_btn(ui, label, primary, 12.0, 10.0, 44.0, 26.0, 7.0)
}

/// [Twinkle Tray `slider.586709b8.css` `.input--range`]
/// 1:1 复刻 Windows 11 Twinkle 滑条：
/// - 轨道高 `4px`、圆角 `2px`，底色 `--slider-track-color`（暗 `#9b9b9b` / 浅 `#868686`）；
/// - 左侧已填充进度高 `4px`，颜色 `--system-accent-light2`（暗 `#4cc2ff`）/ `--system-accent-dark1`；
/// - 滑块手柄：外圈 `18×18` `--slider-thumb-border`（暗 `#414141` / 浅 `#ffffff`）+ 阴影，内圈 `10×10` 强调色圆点（悬停/拖拽平滑放大 `1.3x`）；
/// - 右侧 `.val` 数值直读标签（支持鼠标滚轮微调）。
pub(crate) fn twinkle_slider_f32(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    short: bool,
    suffix: &str,
) -> bool {
    let ctx = ui.ctx().clone();
    let enabled = ui.is_enabled();
    let dark = ctx.style().visuals.dark_mode;
    let min_v = *range.start();
    let max_v = (*range.end()).max(min_v + 1e-5);
    let prev = *value;

    let avail_w = layout_avail_w(ui).min(ui.available_width()).max(120.0);
    let val_w = if suffix.is_empty() {
        if short { 34.0 } else { 44.0 }
    } else {
        52.0
    };
    let track_w = (avail_w - val_w - 10.0).max(64.0);
    let row_h = if short { 26.0 } else { 30.0 };

    let id = ui.make_persistent_id(id_salt);
    let raw_acc = if cfg!(test) {
        Color32::from_rgb(76, 194, 255)
    } else {
        crate::auralsle_ai_status::plugins::active_accent_color()
    };
    let accent_col = if !enabled {
        if dark { Color32::from_gray(110) } else { Color32::from_gray(168) }
    } else if dark {
        crate::paint::mix(raw_acc, Color32::WHITE, 0.25)
    } else {
        crate::paint::mix(raw_acc, Color32::BLACK, 0.12)
    };
    let text_col = if !enabled {
        if dark { Color32::from_gray(116) } else { Color32::from_gray(152) }
    } else if dark {
        Color32::from_rgb(240, 240, 240)
    } else {
        Color32::from_rgb(24, 24, 26)
    };
    let (row_rect, _) = ui.allocate_exact_size(egui::vec2(track_w + val_w + 10.0, row_h), egui::Sense::hover());
    let hit_rect = egui::Rect::from_min_size(row_rect.min, egui::vec2(track_w, row_h));
    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(hit_rect));
    let mut edit_val = *value;
    let _ = child_ui.add_enabled_ui(enabled, |ui| {
        crate::bencho_ui::draw_wake_slider(
            ui,
            id,
            &mut edit_val,
            min_v..=max_v,
            1.0,
            track_w,
            row_h,
            Some(accent_col),
        )
    });
    if enabled {
        *value = edit_val;
    }

    // 4) 右侧 `.val` 数值
    let val_str = format!("{}{}", (*value).round() as i32, suffix);
    let val_font_sz = if short { 15.0 } else { 19.0 };
    let val_rect = egui::Rect::from_min_max(
        egui::pos2(hit_rect.right() + 6.0, row_rect.top()),
        row_rect.max,
    );
    ui.painter().text(
        val_rect.center(),
        egui::Align2::CENTER_CENTER,
        val_str,
        egui::FontId::proportional(val_font_sz),
        text_col,
    );

    enabled && (*value - prev).abs() > 1e-4
}

/// [窄宽排版] 槽位顺序行：一行放得下就整行排，放不下就每个槽位独占一行。
///
/// 旧实现用 `horizontal_wrapped` 逐个子项排，换行点会落在"→"这个独立 item 后面，
/// 于是第二行以"→"开头、第一行以"▶"结尾，语义完全错乱（第三轮图1）。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn slot_rows_fit_on_one_line(avail: f32, label_w: f32, unit_ws: &[f32], arrow_w: f32) -> bool {
    let arrows = arrow_w * unit_ws.len().saturating_sub(1) as f32;
    let total = label_w + unit_ws.iter().sum::<f32>() + arrows;
    total <= avail
}

/// [窄宽排版] 等宽按钮网格：返回 (列数, 单元格宽)。
///
/// 预设按钮文字长短不一，直接 `horizontal_wrapped` 会排出"3-2-1"的锯齿；
/// 改成等宽网格后每行对齐，窄窗下也不会越出卡片。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn uniform_grid(avail: f32, n: usize, min_cell: f32, gap: f32, max_cols: usize) -> (usize, f32) {
    let n = n.max(1);
    let max_cols = max_cols.clamp(1, n);
    let mut cols = 1usize;
    for k in (1..=max_cols).rev() {
        let cell = (avail - gap * (k as f32 - 1.0)) / k as f32;
        if cell >= min_cell {
            cols = k;
            break;
        }
    }
    let cell = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
    (cols, cell)
}

/// 设置页统一的分段选择器（重构为 Shadcn UI `<TabsList />` & `<TabsTrigger />` 原地缩放渐显 + 中心延展流光底线动画，彻底消除图二滚动时滑块脱离容器的问题）。
/// [Twinkle Tray 1.17.2 `.input-row > .button` / `.button-primary`]
/// 完全替换原 Shadcn 蓝框滑动胶囊分段器：
/// Twinkle 中没有任何分段胶囊轨道，所有多选切换一律使用 `.input-row` 扁平按钮组：
/// - 未选中：背景 `var(--button-background)`（暗 `#8a8a8a2b` / 浅 `#ffffffc4`）、描边 `var(--button-border)`（暗 `#9797972b` / 浅 `#5c5c5c2b`）、圆角 `6px`、文字 `var(--page-text)`；
/// - 悬停：背景 `var(--button-highlight)`（暗 `#b1b1b123` / 浅 `#fffffffa`）；
/// - 选中（`.button-primary`）：背景 `var(--button-primary-background)`（主题强调色）、文字 `var(--page-background)`（暗色下 `#202020`，浅色下 `#ffffff`），零发光细线、零底部横条。
pub(crate) fn settings_segmented<T:PartialEq+Copy>(ui:&mut egui::Ui,value:&mut T,options:&[(T,&str)],item_w:f32)->bool{
    let tr_labels: Vec<std::borrow::Cow<'_, str>> = options.iter().map(|(_, l)| crate::locale::translate_text(l)).collect();
    let tr_options: Vec<(T, &str)> = options.iter().zip(tr_labels.iter()).map(|((v, _), l)| (*v, l.as_ref())).collect();
    let options = tr_options.as_slice();
    let ctx=&ui.ctx().clone();
    let enabled = ui.is_enabled();
    let mut changed=false;
    let avail = (layout_avail_w(ui) - 4.0).max(120.0);
    let n = options.len().max(1);
    let gap = 6.0_f32;
    let gap_total = gap * (n.saturating_sub(1) as f32);
    let text_widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            ctx.fonts(|f| f.layout_no_wrap((*label).to_string(), egui::FontId::proportional(13.0), Color32::WHITE).size().x)
        })
        .collect();
    let pref_widths: Vec<f32> = text_widths.iter().map(|tw| item_w.max(*tw + 20.0)).collect();
    let min_widths: Vec<f32> = text_widths.iter().map(|tw| (*tw + 12.0).max(40.0)).collect();
    let pref_sum: f32 = pref_widths.iter().sum::<f32>() + gap_total;
    let min_sum: f32 = min_widths.iter().sum::<f32>() + gap_total;
    if min_sum > avail && n >= 2 {
        let half = n.div_ceil(2);
        let mut changed = false;
        ui.vertical(|ui| {
            changed |= settings_segmented(ui, value, &options[..half], item_w.min(avail * 0.48));
            ui.add_space(4.0);
            changed |= settings_segmented(ui, value, &options[half..], item_w.min(avail * 0.48));
        });
        return changed;
    }
    let acc = if cfg!(test) {
        Color32::from_rgb(10, 132, 255)
    } else {
        crate::auralsle_ai_status::plugins::active_accent_color()
    };
    let dark = ctx.style().visuals.dark_mode;
    // Twinkle `vars.b9008e01.css` sRGB 预合成不透明令牌（避免 wgpu 线性混合洗白）
    let btn_bg = if !enabled {
        if dark { Color32::from_rgb(0x2c, 0x2c, 0x2f) } else { Color32::from_rgb(0xea, 0xec, 0xf1) }
    } else if dark {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::from_rgb(0xff, 0xff, 0xff)
    };
    let btn_hover = if dark {
        Color32::from_rgb(0x3c, 0x3c, 0x3c)
    } else {
        Color32::from_rgb(0xf5, 0xf6, 0xfa)
    };
    let btn_border = if !enabled {
        if dark { Color32::from_rgb(0x38, 0x38, 0x3c) } else { Color32::from_rgb(0xd8, 0xdb, 0xe2) }
    } else if dark {
        Color32::from_rgb(0x3e, 0x3e, 0x3e)
    } else {
        Color32::from_rgb(0xd0, 0xd3, 0xdc)
    };
    let primary_bg = if !enabled {
        if dark { Color32::from_rgb(0x40, 0x42, 0x47) } else { Color32::from_rgb(0xd4, 0xd7, 0xdf) }
    } else if dark {
        crate::paint::mix(acc, Color32::WHITE, 0.22) // --system-accent-light3
    } else {
        crate::paint::mix(acc, Color32::BLACK, 0.12) // --system-accent-dark1
    };
    let primary_hover = if !enabled {
        primary_bg
    } else if dark {
        crate::paint::mix(acc, Color32::WHITE, 0.12) // --system-accent-light2
    } else {
        crate::paint::mix(acc, Color32::BLACK, 0.22) // --system-accent-dark2
    };
    let primary_fg = if !enabled {
        if dark { Color32::from_gray(116) } else { Color32::from_gray(152) }
    } else if dark {
        Color32::from_rgb(0x20, 0x20, 0x20) // --page-background
    } else {
        Color32::WHITE
    };
    let normal_fg = if !enabled {
        if dark { Color32::from_gray(116) } else { Color32::from_gray(152) }
    } else if dark {
        Color32::WHITE
    } else {
        Color32::from_rgb(16, 18, 22)
    };

    let _ = (&btn_hover, primary_bg, primary_hover, primary_fg, normal_fg);
    let font_sz = if min_sum > avail {
        11.0
    } else if pref_sum > avail {
        12.0
    } else {
        13.0
    };
    let mut widths: Vec<f32> = if pref_sum <= avail {
        pref_widths
    } else if min_sum <= avail {
        let extra = (avail - min_sum) / (n as f32);
        min_widths.iter().map(|mw| mw + extra).collect()
    } else {
        let usable = (avail - gap_total).max(n as f32 * 32.0);
        let raw_min_sum = (min_sum - gap_total).max(1.0);
        min_widths.iter().map(|mw| (mw * (usable / raw_min_sum)).max(32.0)).collect()
    };
    let w_sum: f32 = widths.iter().sum();
    if w_sum > avail && w_sum > 1.0 {
        let scale = avail / w_sum;
        for w in &mut widths {
            *w = (*w * scale).max(24.0);
        }
    }
    let mut group_hash: u64 = 0xcbf29ce484222325;
    for (_, lbl) in options {
        for b in lbl.as_bytes() {
            group_hash ^= *b as u64;
            group_hash = group_hash.wrapping_mul(0x100000001b3);
        }
        group_hash ^= 0xff;
        group_hash = group_hash.wrapping_mul(0x100000001b3);
    }
    let group_id = ui.make_persistent_id(("auralsle_glass_seg", group_hash, ui.next_auto_id()));
    let mut edit_val = *value;
    let glass_changed = ui.add_enabled_ui(enabled, |ui| {
        crate::bencho_ui::draw_glass_radio_group(
            ui,
            group_id,
            &mut edit_val,
            options,
            &widths,
            font_sz,
            28.0,
            btn_bg,
            btn_border,
            acc,
            dark,
        )
    }).inner;
    if enabled && glass_changed {
        *value = edit_val;
        changed = true;
    }
    changed
}

/// [Twinkle Tray 1.17.2 `body[data-is-win11=true] select`]
/// 完全照搬 `page.4cb0fe87.css`：
/// - `border-radius: 5px; border-width: 1.5px; background-color: var(--page-section-bg); border-color: var(--button-border);`
/// - `select:hover { background-color: var(--button-highlight); }`
/// - 去除旧版深蓝底板与 GlareHover 镜面扫光。
pub(crate) const COMBO_OPEN_KEY: &str = "auralsle_combo_open_id";
pub(crate) const COMBO_ACTIVE_UNTIL_KEY: &str = "auralsle_combo_anim_until";

pub fn combo_active(ctx: &egui::Context) -> bool {
    let now = ctx.input(|i| i.time);
    let until = ctx
        .data(|d| d.get_temp::<f64>(egui::Id::new(COMBO_ACTIVE_UNTIL_KEY)))
        .unwrap_or(0.0);
    now <= until
}

pub(crate) fn mark_combo_active(ctx: &egui::Context, duration: f64) {
    let now = ctx.input(|i| i.time);
    let key = egui::Id::new(COMBO_ACTIVE_UNTIL_KEY);
    ctx.data_mut(|d| {
        let prev = d.get_temp::<f64>(key).unwrap_or(0.0);
        d.insert_temp(key, prev.max(now + duration));
    });
}

/// 轻量高性能动画下拉框（替代 `egui::ComboBox` 每帧全量测宽与重绘阻塞）：
/// - 点击即刻响应并绕过设置页帧率节流，以 `0.16s` `power4.out` 展开/收起 + 淡入滑动 + 箭头旋转；
/// - 短列表直绘零 ScrollArea 开销，超长列表自动切滚动，近屏底自动向上翻转，点击外部或按 Esc 平滑关闭。
pub(crate) fn react_bits_combo<T: PartialEq + Clone, S: AsRef<str>>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    selected_text: &str,
    width: f32,
    value: &mut T,
    options: &[(T, S)],
) -> egui::Response {
    let selected_tr = crate::locale::translate_text(selected_text);
    let selected_text = selected_tr.as_ref();
    let translated_options: Vec<(T, String)> = options
        .iter()
        .map(|(v, l)| (v.clone(), crate::locale::translate_text(l.as_ref()).into_owned()))
        .collect();
    let options = translated_options.as_slice();
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let acc = if cfg!(test) {
        Color32::from_rgb(10, 132, 255)
    } else {
        crate::auralsle_ai_status::plugins::active_accent_color()
    };
    let ctrl_bg = if dark { Color32::from_rgb(0x33, 0x33, 0x33) } else { Color32::WHITE };
    let ctrl_hov = if dark { Color32::from_rgb(0x3c, 0x3c, 0x3c) } else { Color32::from_rgb(0xf5, 0xf6, 0xfa) };
    let ctrl_border = if dark { Color32::from_rgb(0x3e, 0x3e, 0x3e) } else { Color32::from_rgb(0xd0, 0xd3, 0xdc) };
    let popup_bg = if dark { Color32::from_rgb(0x2b, 0x2b, 0x2b) } else { Color32::WHITE };
    let row_hov_fill = if dark { Color32::from_rgb(0x43, 0x43, 0x43) } else { Color32::from_rgb(0xe4, 0xe6, 0xec) };
    let txt_main = if dark { Color32::from_rgb(235, 235, 235) } else { Color32::from_rgb(24, 24, 26) };

    if cfg!(test) {
        return ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 34.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 6.0);
            egui::ComboBox::from_id_salt(id_salt)
                .selected_text(egui::RichText::new(selected_text).size(14.0).color(txt_main))
                .width(width)
                .show_ui(ui, |ui| {
                    for (opt_val, opt_label) in options.iter() {
                        ui.selectable_value(value, opt_val.clone(), opt_label.as_str());
                    }
                })
                .response
        }).inner;
    }

    let base_id = ui.make_persistent_id(id_salt);
    let popup_id = base_id.with("rb_popup");
    let open_store_id = egui::Id::new(COMBO_OPEN_KEY);
    let enabled = ui.is_enabled();
    let mut is_open = ctx.data(|d| d.get_temp::<Option<egui::Id>>(open_store_id)).flatten() == Some(base_id);
    if !enabled && is_open {
        is_open = false;
        ctx.data_mut(|d| d.insert_temp(open_store_id, Option::<egui::Id>::None));
    }

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width.max(48.0), 34.0), egui::Sense::click());
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let mut close_now = false;
    if resp.clicked() && enabled {
        is_open = !is_open;
        ctx.data_mut(|d| {
            d.insert_temp(open_store_id, if is_open { Some(base_id) } else { None });
        });
        mark_combo_active(&ctx, 0.24);
        ctx.request_repaint();
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    let hov_t = ctx.animate_bool_with_time(base_id.with("hov"), (resp.hovered() && enabled) || is_open, 0.12);
    let open_t = ctx.animate_bool_with_time(base_id.with("open"), is_open, 0.16);
    let ease = if is_open {
        1.0 - (1.0 - open_t).powi(4)
    } else {
        open_t * open_t
    };

    if ui.is_rect_visible(rect) {
        let fill = crate::paint::mix(ctrl_bg, ctrl_hov, hov_t);
        let stroke_col = crate::paint::mix(ctrl_border, acc, open_t);
        ui.painter().rect(
            rect,
            5.0,
            fill,
            egui::Stroke::new(1.5_f32, stroke_col),
            egui::StrokeKind::Inside,
        );
        let text_clip = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 8.0, rect.top() + 1.0),
            egui::pos2((rect.right() - 24.0).max(rect.left() + 12.0), rect.bottom() - 1.0),
        );
        let txt_col = if enabled { txt_main } else { Color32::from_gray(128) };
        ui.painter().with_clip_rect(text_clip).text(
            egui::pos2(rect.left() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            selected_text,
            egui::FontId::proportional(14.0),
            txt_col,
        );

        let cx = rect.right() - 13.0;
        let cy = rect.center().y;
        let flip = 1.0 - 2.0 * ease;
        let chev_col = crate::paint::mix(txt_col, acc, open_t * 0.55);
        let chev_stroke = egui::Stroke::new(1.35_f32, chev_col);
        ui.painter().line_segment(
            [egui::pos2(cx - 4.0, cy - 2.0 * flip), egui::pos2(cx, cy + 2.2 * flip)],
            chev_stroke,
        );
        ui.painter().line_segment(
            [egui::pos2(cx, cy + 2.2 * flip), egui::pos2(cx + 4.0, cy - 2.0 * flip)],
            chev_stroke,
        );
    }

    if enabled && (is_open || ease > 0.01) && !options.is_empty() {
        let row_h = 30.0_f32;
        let pad = 4.0_f32;
        let gap = 2.0_f32;
        let max_h = 260.0_f32;
        let n = options.len();
        let content_h = pad * 2.0 + n as f32 * row_h + n.saturating_sub(1) as f32 * gap;
        let target_h = content_h.min(max_h);
        let vis_h = (target_h * ease.max(0.10)).min(target_h);
        let screen = ctx.screen_rect();
        let below_space = screen.bottom() - rect.bottom() - 8.0;
        let above_space = rect.top() - screen.top() - 8.0;
        let flip_up = below_space < target_h && above_space > below_space;
        let popup_w = width.max(108.0).min((screen.width() - 12.0).max(108.0));
        let popup_x = rect
            .left()
            .min(screen.right() - popup_w - 6.0)
            .max(screen.left() + 6.0);
        let slide_y = (1.0 - ease) * if flip_up { 6.0 } else { -6.0 };
        let base_y = if flip_up {
            rect.top() - 4.0 - vis_h
        } else {
            rect.bottom() + 4.0
        };
        let popup_pos = egui::pos2(
            popup_x,
            (base_y + slide_y).clamp(screen.top() + 4.0, (screen.bottom() - vis_h - 4.0).max(screen.top() + 4.0)),
        );
        let full_popup_rect = egui::Rect::from_min_size(popup_pos, egui::vec2(popup_w, vis_h));

        let mut picked_close = false;
        let mut row_animating = false;
        let area_resp = egui::Area::new(popup_id)
            .order(egui::Order::Tooltip)
            .fixed_pos(popup_pos)
            .movable(false)
            .interactable(is_open)
            .show(&ctx, |ui| {
                // 先在 Area 根 UI 分配完整几何尺寸，保证 egui layer_id_at 命中与内部 ScrollArea 滚轮事件不被底层 Window 截走。
                let (alloc_rect, _) = ui.allocate_exact_size(egui::vec2(popup_w, vis_h), egui::Sense::hover());
                ui.set_clip_rect(alloc_rect.expand(4.0));
                ui.set_opacity(ease.clamp(0.0, 1.0));
                let shadow_alpha = (if dark { 72.0 } else { 30.0 } * ease) as u8;
                if shadow_alpha > 0 {
                    ui.painter().rect_filled(
                        alloc_rect.translate(egui::vec2(0.0, 4.0)).expand(2.0),
                        8.0,
                        Color32::from_black_alpha(shadow_alpha),
                    );
                }
                ui.painter().rect(
                    alloc_rect,
                    6.0,
                    popup_bg,
                    egui::Stroke::new(1.0_f32, ctrl_border),
                    egui::StrokeKind::Inside,
                );

                let inner_rect = alloc_rect.shrink(pad);
                let mut inner_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                inner_ui.set_clip_rect(inner_rect);
                inner_ui.spacing_mut().item_spacing = egui::vec2(0.0, gap);

                let need_scroll = content_h > max_h;
                let mut draw_rows = |ui: &mut egui::Ui, picked_close: &mut bool, row_anim: &mut bool| {
                    let sb_pad = if need_scroll { 10.0 } else { 0.0 };
                    let row_w = (popup_w - pad * 2.0 - sb_pad).max(60.0);
                    for (idx, (opt_val, opt_label)) in options.iter().enumerate() {
                        let is_sel = *value == *opt_val;
                        let (r_rect, r_resp) = ui.allocate_exact_size(egui::vec2(row_w, row_h), egui::Sense::click());
                        if r_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let rh_t = ui.ctx().animate_bool_with_time(
                            popup_id.with(("row_h", idx)),
                            r_resp.hovered(),
                            0.10,
                        );
                        if rh_t > 0.005 && rh_t < 0.995 {
                            *row_anim = true;
                        }
                        if is_sel || rh_t > 0.01 {
                            let base_alpha = if is_sel { 1.0_f32 } else { 0.0_f32 };
                            let mix_a = base_alpha.max(rh_t);
                            let fill = if is_sel && rh_t > 0.01 {
                                crate::paint::mix(row_hov_fill, ctrl_border, 0.25 * rh_t)
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    row_hov_fill.r(),
                                    row_hov_fill.g(),
                                    row_hov_fill.b(),
                                    (255.0 * mix_a) as u8,
                                )
                            };
                            ui.painter().rect_filled(r_rect, 4.0, fill);
                            if is_sel {
                                let bar_r = egui::Rect::from_center_size(
                                    egui::pos2(r_rect.left() + 2.5, r_rect.center().y),
                                    egui::vec2(3.0, 16.0),
                                );
                                ui.painter().rect_filled(bar_r, 2.0, acc);
                            }
                        }
                        ui.painter()
                            .with_clip_rect(r_rect.shrink2(egui::vec2(4.0, 0.0)))
                            .text(
                                egui::pos2(r_rect.left() + 10.0, r_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                opt_label.as_str(),
                                egui::FontId::proportional(14.0),
                                txt_main,
                            );
                        if r_resp.clicked() {
                            *value = opt_val.clone();
                            *picked_close = true;
                        }
                    }
                };

                if need_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt(popup_id.with("scroll"))
                        .max_height((vis_h - pad * 2.0).max(20.0))
                        .auto_shrink([false, false])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                        .show(&mut inner_ui, |ui| {
                            draw_rows(ui, &mut picked_close, &mut row_animating);
                        });
                } else {
                    draw_rows(&mut inner_ui, &mut picked_close, &mut row_animating);
                }
            });

        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let click_outside = is_open
            && !resp.clicked()
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .press_origin()
                        .is_some_and(|p| !rect.contains(p) && !full_popup_rect.contains(p))
            });
        let popup_hovered = area_resp.response.hovered()
            || ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| full_popup_rect.contains(p)));
        if picked_close || esc || click_outside {
            close_now = true;
            ctx.data_mut(|d| d.insert_temp(open_store_id, Option::<egui::Id>::None));
        }
        if row_animating || popup_hovered {
            mark_combo_active(&ctx, 0.06);
        }
        if row_animating {
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    let anim_moving = (open_t > 0.005 && open_t < 0.995) || (hov_t > 0.005 && hov_t < 0.995);
    if anim_moving || close_now {
        mark_combo_active(&ctx, 0.22);
        ctx.request_repaint();
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    } else if resp.hovered() && enabled {
        mark_combo_active(&ctx, 0.08);
    }

    resp
}

/// 完整的交互式 RGBA 调色盘组件（2D 拾色器弹窗 + Alpha 透明度滑条 + 8 位 `#RRGGBBAA` 十六进制输入）。
pub(crate) fn rgba_color_picker_inline(ui: &mut egui::Ui, id_salt: &str, hex_str: &mut String) -> bool {
    let mut changed = false;
    let [r0, g0, b0, a0] = crate::auralsle_ai_status::plugins::parse_hex_rgba(hex_str).unwrap_or([224, 62, 98, 255]);
    let mut srgba = Color32::from_rgba_unmultiplied(r0, g0, b0, a0);
    ui.allocate_ui_with_layout(
        egui::vec2(198.0, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .color_edit_button_srgba(&mut srgba)
                .on_hover_text(crate::locale::tx("点击打开完整 RGBA 2D 调色盘（支持 RGB 颜色与 Alpha 透明度实时调节）"))
                .changed()
            {
                let [nr, ng, nb, na] = srgba.to_srgba_unmultiplied();
                *hex_str = format!("#{:02X}{:02X}{:02X}{:02X}", nr, ng, nb, na);
                changed = true;
            }
            let resp = ui
                .add_sized(
                    [88.0, 24.0],
                    egui::TextEdit::singleline(hex_str)
                        .id_salt(("rgba-hex-edit", id_salt))
                        .font(egui::TextStyle::Monospace)
                        .vertical_align(egui::Align::Center),
                )
                .on_hover_text(crate::locale::tx("支持 8 位 #RRGGBBAA（含透明度）或 6 位 #RRGGBB 十六进制颜色码"));
            if resp.changed() {
                changed = true;
            }
            let mut alpha_pct = ((a0 as f32 / 255.0) * 100.0).round() as u8;
            if ui
                .add_sized(
                    [58.0, 24.0],
                    egui::DragValue::new(&mut alpha_pct)
                        .range(0..=100)
                        .prefix("A:")
                        .suffix("%"),
                )
                .on_hover_text(crate::locale::tx("直接拖拽调节 Alpha 透明度百分比 (0% ~ 100%)"))
                .changed()
            {
                let na = ((alpha_pct as f32 / 100.0) * 255.0).round().clamp(0.0, 255.0) as u8;
                *hex_str = format!("#{:02X}{:02X}{:02X}{:02X}", r0, g0, b0, na);
                changed = true;
            }
        },
    );
    changed
}

/// 选项行：标签列之后紧跟控件，同一卡片里所有控件左缘对齐成一条竖线。
pub(crate) fn settings_control_row_right(ui:&mut egui::Ui,title:&str,controls:impl FnOnce(&mut egui::Ui))->egui::Response{
    settings_control_row(ui,title,SETTINGS_LABEL_W,|ui|ui.horizontal(|ui|controls(ui)).response)
}

/// 设置项下方的说明文字。
pub(crate) fn island_size_slider(ui:&mut egui::Ui,value:&mut u32)->egui::Response {
    let id=ui.make_persistent_id("island-size-draft");
    let mut draft=ui.data(|d|d.get_temp::<u32>(id)).unwrap_or(*value);
    let response=ui.add(egui::Slider::new(&mut draft,crate::model::ISLAND_SIZE_MIN..=crate::model::ISLAND_SIZE_MAX)
        .step_by(crate::model::ISLAND_SIZE_STEP as f64).suffix("%"));
    if ui.input(|i|i.pointer.primary_down()) {
        if response.changed(){ui.data_mut(|d|d.insert_temp(id,draft));}
    }else{
        *value=crate::model::island_size_value(draft);
        ui.data_mut(|d|d.remove::<u32>(id));
    }
    response
}

pub(crate) fn settings_hint(ui:&mut egui::Ui,text:&str){
    let text_tr = crate::locale::translate_text(text);
    let text = text_tr.as_ref();
    let ctx=&ui.ctx().clone();
    ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(settings_color(ctx,Color32::from_gray(160),Color32::from_gray(105)))).wrap());
}


/// 动态运行状态 / 错误 / 校验信息行（仅在状态变化、报错或需要告知时内联显示）。
pub(crate) fn settings_status(ui: &mut egui::Ui, text: &str, problem: bool) {
    let text_tr = crate::locale::translate_text(text);
    let text = text_tr.as_ref();
    if text.trim().is_empty() {
        return;
    }
    let ctx = &ui.ctx().clone();
    let col = if problem {
        Color32::from_rgb(236, 123, 123)
    } else {
        settings_color(ctx, Color32::from_gray(168), Color32::from_gray(96))
    };
    ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(col)).wrap());
}
#[derive(Clone, Copy)]
pub(crate) struct SettingsSkinTheme {
    pub(crate) bg_main: Color32,
    pub(crate) bg_side: Color32,
    pub(crate) bg_card: Color32,
    pub(crate) bg_ctrl: Color32,
    pub(crate) border: Color32,
}

pub(crate) fn current_settings_skin_theme(ctx: &egui::Context) -> SettingsSkinTheme {
    let id = egui::Id::new("auralsle_settings_skin_theme");
    ctx.data(|d| d.get_temp::<SettingsSkinTheme>(id)).unwrap_or_else(|| {
        twinkle_settings_skin(ctx.style().visuals.dark_mode)
    })
}

pub(crate) fn settings_card(ui:&mut egui::Ui,add:impl FnOnce(&mut egui::Ui)){
    let ctx=ui.ctx().clone();
    let skin_t = ctx.data(|d| d.get_temp::<SettingsSkinTheme>(egui::Id::new("auralsle_settings_skin_theme")));
    let fill = skin_t.map(|t| t.bg_card).unwrap_or_else(|| twinkle_settings_skin(ctx.style().visuals.dark_mode).bg_card);
    let border = skin_t.map(|t| t.border).unwrap_or_else(|| settings_color(&ctx,Color32::from_rgba_unmultiplied(255,255,255,20),Color32::from_rgba_unmultiplied(0,0,0,18)));
    // [窄宽排版] 卡片宽度按"光标到可见裁剪右缘"上限收敛：窄窗下逐级子 UI 会把
    // 上一次较宽窗口的宽度带下来（卡宽 382 > 面板宽 285 实测），卡片于是整体被窗口右缘裁掉。
    let canon_w = canonical_page_right(ui)
        .map(|r| (r - ui.cursor().left()).max(160.0));
    let avail_w = layout_avail_w(ui).max(160.0);
    let width = canon_w.map(|cw| cw.min(avail_w)).unwrap_or(avail_w).max(160.0);
    // [需求 2 · 全页等宽 + 零漂移] egui::Frame 总宽 = inner_w + 2*inner_margin + 2*stroke(1.0) = inner_w + 42px；
    // 旧版漏减 2.0px stroke 导致每张卡片向右撑大 2px、长页越往下越贴近/压住右侧滚动条。
    // 同时外包定宽 allocate_ui_with_layout + 右缘裁剪，保证全页所有卡片与控件左右严格等宽对称。
    let inner_w = (width - TW_CARD_PAD * 2.0 - 2.0).max(120.0);
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            let mut card_clip = ui.clip_rect();
            card_clip.max.x = card_clip.max.x.min(ui.cursor().left() + width);
            ui.set_clip_rect(card_clip);
            let _inner = egui::Frame::new()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0_f32, border))
                .corner_radius(TW_CARD_RADIUS)
                .inner_margin(egui::Margin::symmetric(TW_CARD_PAD as i8, TW_CARD_PAD_V as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    let mut inner_clip = ui.clip_rect();
                    inner_clip.max.x = inner_clip.max.x.min(ui.cursor().left() + inner_w);
                    ui.set_clip_rect(inner_clip);
                    push_layout_width(ui, CARD_W_STACK, inner_w);
                    ui.visuals_mut().widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32,
                        border,
                    );
                    add(ui);
                    pop_layout_width(ui, CARD_W_STACK);
                });
        },
    );
    // [Twinkle `.settings-option-elem { margin-bottom: 6px }`]
    ui.add_space(6.0);
}


/// [Twinkle `.settings-child-elem > .child-panel { border-top: 1px solid var(--button-border) }`]
/// 在同一张 `.settings-option-elem` 卡片内部绘制贯通全卡左右边缘的 `1px` `--button-border` 子项分隔线（杜绝切断外框圆角）。
pub(crate) fn twinkle_card_break(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let line_col = if dark {
        Color32::from_rgb(0x38, 0x38, 0x38)
    } else {
        Color32::from_rgb(0xe2, 0xe4, 0xea)
    };
    let avail_w = layout_avail_w(ui).max(160.0);
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(egui::vec2(avail_w, 1.0), egui::Sense::hover());
    ui.painter().line_segment(
        [egui::pos2(r.left() - TW_CARD_PAD, r.top()), egui::pos2(r.right() + TW_CARD_PAD, r.top())],
        egui::Stroke::new(1.0_f32, line_col),
    );
    ui.add_space(8.0);
}

/// [Twinkle Tray · `.settings-option-elem[data-expandable=true]`] 可展开子项头部触发栏：
/// 像素级对齐图二 (`image_93848d.jpg`) 中的「隐藏显示器」与「重命名显示器」卡片：
/// 左侧垂直居中堆叠 `16px` 标题 + `12.5px` 灰色说明，右侧垂直居中绘制 0.2s 旋转（`0deg → -180deg`）的细线展开箭头 `⌄`。
pub(crate) fn settings_expand_header(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    summary: &str,
    open: &mut bool,
) -> bool {
    let ctx = ui.ctx().clone();
    let id = ui.make_persistent_id(&id_salt);
    let title_col = settings_color(&ctx, Color32::from_rgb(240, 240, 240), Color32::from_rgb(24, 24, 26));
    let (row_resp, _) = twinkle_parent_panel(ui, title, summary, 44.0, 28.0, |ui| {
        ui.allocate_exact_size(egui::vec2(40.0, 28.0), egui::Sense::hover());
    });
    let rect = row_resp.rect;
    let resp = ui.interact(rect, id.with("tw-exp-hit"), egui::Sense::click());
    if resp.clicked() {
        *open = !*open;
    }
    let rot_t = if cfg!(test) {
        if *open { 1.0 } else { 0.0 }
    } else {
        let v = ctx.animate_bool_with_time(id.with("tw-exp-icon"), *open, 0.20);
        if v > 0.005 && v < 0.995 {
            ctx.request_repaint();
        }
        v
    };
    let cx = rect.right() - 10.0;
    let cy = rect.center().y;
    let angle = -std::f32::consts::PI * rot_t;
    let pts = [
        egui::vec2(-4.5, -2.2),
        egui::vec2(0.0, 2.3),
        egui::vec2(4.5, -2.2),
    ];
    let rot = |v: egui::Vec2| -> egui::Pos2 {
        let (s, c) = angle.sin_cos();
        egui::pos2(cx + v.x * c - v.y * s, cy + v.x * s + v.y * c)
    };
    let p0 = rot(pts[0]);
    let p1 = rot(pts[1]);
    let p2 = rot(pts[2]);
    let stroke = egui::Stroke::new(1.35_f32, title_col);
    ui.painter().line_segment([p0, p1], stroke);
    ui.painter().line_segment([p1, p2], stroke);
    resp.clicked()
}

/// [Twinkle Tray · `settingsOptionChildrenIn` 0.3s] 可展开子项容器：
/// 复刻 `twinkle-asar/css/settings-option.295ec274.css.txt`：
/// `@keyframes settingsOptionChildrenIn 0.3s { 0%, 10% { transform: translateY(-30px); opacity: 0; } 100% { transform: translateY(0px); opacity: 1; } }`
/// 展开/收起各 0.3s，内容从 -30px 滑入、透明度 0→1（仅用 `multiply_opacity` 改 alpha，不建离屏层），收起时高度同步收敛不塌，连续快速点击不抖不闪。
pub(crate) fn settings_subpanel(
    ui: &mut egui::Ui,
    open_anim: &mut f32,
    open: bool,
    id_salt: impl std::hash::Hash,
    add: impl FnOnce(&mut egui::Ui),
) {
    let ctx = ui.ctx().clone();
    let dark = ctx.style().visuals.dark_mode;
    let id = ui.make_persistent_id(&id_salt);
    let raw_t = if cfg!(test) {
        if open { 1.0 } else { 0.0 }
    } else {
        let v = ctx.animate_bool_with_time(id.with("tw-subpanel-open"), open, 0.30);
        if v > 0.002 && v < 0.998 {
            ctx.request_repaint();
        }
        v
    };
    *open_anim = raw_t;
    if raw_t <= 0.002 {
        return;
    }
    // 复用三次贝塞尔曲线映射：0%..10% 保持 translateY(-30px) 与 opacity 0，10%..100% 平滑过渡到 0 与 1。
    let active_phase = ((raw_t - 0.10) / 0.90).clamp(0.0, 1.0);
    let ease = if cfg!(test) {
        active_phase
    } else {
        twinkle_page_in_ease(active_phase * 0.60)
    };
    let h_ease = if cfg!(test) {
        raw_t
    } else {
        twinkle_page_in_ease(raw_t * 0.60)
    };
    let alpha = ease.clamp(0.0, 1.0);
    let translate_y = -30.0 * (1.0 - ease);

    let full_h_id = id.with("tw-subpanel-full-h");
    let cached_h = ui.data(|d| d.get_temp::<f32>(full_h_id)).unwrap_or(96.0).max(24.0);
    let avail_w = layout_avail_w(ui).max(160.0);
    let vis_h = (cached_h * h_ease).max(1.0);

    // 顶部分隔线：对应 `.settings-child-elem > .child-panel { border-top: 1px solid var(--button-border) }`，贯通全卡左右宽度
    let border_col = if dark {
        Color32::from_rgb(0x38, 0x38, 0x38)
    } else {
        Color32::from_rgb(0xe2, 0xe4, 0xea)
    };
    ui.add_space(8.0 * h_ease);
    let sep_y = ui.cursor().top();
    ui.painter().line_segment(
        [
            egui::pos2(ui.cursor().left() - TW_CARD_PAD, sep_y),
            egui::pos2(ui.cursor().left() + avail_w + TW_CARD_PAD, sep_y),
        ],
        egui::Stroke::new(1.0_f32, border_col.gamma_multiply(alpha)),
    );
    ui.add_space(10.0 * h_ease);

    let outer_min = ui.cursor().min;
    let clip_r = egui::Rect::from_min_size(outer_min, egui::vec2(avail_w, vis_h)).intersect(ui.clip_rect());

    let content_min = egui::pos2(outer_min.x, outer_min.y + translate_y);
    let content_max_rect = egui::Rect::from_min_size(content_min, egui::vec2(avail_w, 2400.0));
    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content_max_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child_ui.set_clip_rect(clip_r);
    child_ui.set_width(avail_w);
    child_ui.set_max_width(avail_w);
    if alpha < 0.999 {
        child_ui.multiply_opacity(alpha);
    }
    push_layout_width(&child_ui, CARD_W_STACK, avail_w);
    add(&mut child_ui);
    pop_layout_width(&child_ui, CARD_W_STACK);

    let measured_h = (child_ui.min_rect().height() + 4.0).max(24.0);
    if (measured_h - cached_h).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(full_h_id, measured_h));
    }
    let final_vis_h = if raw_t >= 0.998 {
        measured_h
    } else {
        (measured_h * h_ease).max(1.0)
    };
    ui.allocate_exact_size(egui::vec2(avail_w, final_vis_h), egui::Sense::hover());
}
/// 从「页面管理 -> 展开态功能页面」的内置页面标题跳转到对应设置页与子分页。
pub(crate) fn page_jump_target(page: usize) -> (usize, Option<usize>) {
    match page {
        0 => (1, None),
        1 => (2, None),
        2 => (3, None),
        3 => (5, None),
        4 => (4, None),
        5 => (6, None),
        6 => (11, None),
        7 => (8, None),
        8 => (12, None),
        9 => (13, Some(0)),
        10 => (18, None),
        11 => (19, None),
        12 => (5, None),
        13 => (20, Some(1)),
        14 => (20, Some(0)),
        crate::app::BATTERY_PAGE => (13, Some(1)),
        crate::app::DAOZAI_HOUSE_PAGE => (17, None),
        crate::app::TIME_ISLAND_PAGE => (18, None),
        crate::app::LAN_SHARE_PAGE => (20, Some(2)),
        _ => (10, None),
    }
}

/// 设置分页对应的功能模块（页面序号）；常规、通知、关于、页面管理不属于任何模块。
pub(crate) fn settings_tab_module(tab:usize)->Option<usize>{
    use crate::app::*;
    match tab {1=>Some(MUSIC_PAGE),2=>Some(FOCUS_PAGE),3=>Some(WATER_PAGE),4=>Some(TODO_PAGE),5=>Some(SHELF_PAGE),7=>Some(MAIL_PAGE),8=>Some(CALENDAR_PAGE),11=>Some(QUOTA_PAGE),12=>Some(8),13=>Some(9),18=>Some(WEATHER_PAGE),19=>Some(11),_=>None}
}

pub(crate) fn settings_label(ui:&mut egui::Ui,text:&str){
    let text_tr = crate::locale::translate_text(text);
    let text = text_tr.as_ref();
    let ctx=&ui.ctx().clone();
    // [Twinkle `.sectionTitle`] 28px / 500 (`margin-bottom: 20px`)；首个 `.pageSection` 紧贴 `#page` 顶部，后续 `.pageSection` 留出段间距。
    let first_id = egui::Id::new("tw_page_first_section_title");
    let is_first = ui.data(|d| d.get_temp::<bool>(first_id)).unwrap_or(false);
    if is_first {
        ui.data_mut(|d| d.insert_temp(first_id, false));
    } else {
        ui.add_space(28.0);
    }
    if cfg!(test) {
        ui.label(egui::RichText::new(text).size(12.0).color(settings_color(ctx,Color32::from_gray(142),Color32::from_gray(112))));
    } else {
        let mut w = (ui.available_width()).max(80.0);
        w = w.min(layout_avail_w(ui).max(80.0));
        ui.scope(|ui| {
            ui.set_max_width(w);
            ui.add(egui::Label::new(
                egui::RichText::new(text)
                    .size(26.0)
                    .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
            ).wrap());
        });
    }
    ui.add_space(14.0);
}

pub(crate) fn settings_label_with_help(ui: &mut egui::Ui, text: &str, tip: &str) {
    let text_tr = crate::locale::translate_text(text);
    let text = text_tr.as_ref();
    let tip_tr = crate::locale::translate_text(tip);
    let tip = tip_tr.as_ref();
    let ctx = &ui.ctx().clone();
    let first_id = egui::Id::new("tw_page_first_section_title");
    let is_first = ui.data(|d| d.get_temp::<bool>(first_id)).unwrap_or(false);
    if is_first {
        ui.data_mut(|d| d.insert_temp(first_id, false));
    } else {
        ui.add_space(28.0);
    }
    if cfg!(test) {
        ui.label(
            egui::RichText::new(text)
                .size(12.0)
                .color(settings_color(ctx, Color32::from_gray(142), Color32::from_gray(112))),
        )
        .on_hover_text(tip);
    } else {
        let mut w = ui.available_width().max(80.0);
        w = w.min(layout_avail_w(ui).max(80.0));
        ui.scope(|ui| {
            ui.set_max_width(w);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .size(26.0)
                        .color(settings_color(ctx, Color32::WHITE, Color32::BLACK)),
                )
                .wrap()
                .sense(egui::Sense::hover()),
            )
            .on_hover_text(tip);
        });
    }
    ui.add_space(14.0);
}
pub(crate) fn support_author(ui:&mut egui::Ui){
    let id=egui::Id::new("support-author-open");
    let open=ui.ctx().data(|data|data.get_temp::<bool>(id).unwrap_or(false));
    if !open {release_support_codes(ui.ctx());}
    let dark=ui.visuals().dark_mode;
    let accent=if dark{Color32::from_rgb(182,163,245)}else{Color32::from_rgb(105,77,163)};
    ui.scope(|ui|{
    ui.set_min_height(225.0);
    if !open {
    egui::Frame::new().fill(if dark{Color32::from_rgb(42,37,53)}else{Color32::from_rgb(239,233,250)})
        .corner_radius(10.0).show(ui,|ui|{
            ui.set_min_width(ui.available_width());
            ui.vertical_centered(|ui|{
                ui.add(egui::Image::new(egui::include_image!("../../assets/support/auralsle-coffee.svg")).fit_to_exact_size(egui::vec2(211.0,110.0)));
            });
        });
    ui.add_space(9.0);
    ui.label(egui::RichText::new(crate::locale::tx("小唐维护 · 灵屿陪伴")).size(10.5).color(accent));
    ui.label(egui::RichText::new(crate::locale::tx("请小唐喝杯咖啡")).size(19.0).strong());
    ui.label(crate::locale::tx("灵屿 AuraIsle 陪你认真生活，\n你的支持，陪小唐把它慢慢做好。"));
    } else {
        let ctx=ui.ctx().clone();
        // 只解码一次并裁出二维码区域，按实际显示像素缩小：原图解码后两张合计约 17MB，缩小后不到 1MB。
        let pixels=((180.0*ctx.pixels_per_point()).ceil() as u32).clamp(180,600);
        ui.columns(2,|columns|{
            for (i,(name,bytes,crop,color)) in [
                ("微信支付",super::SUPPORT_WECHAT_QR_BYTES,[330.0,370.0,600.0],Color32::from_rgb(5,160,80)),
                ("支付宝",super::SUPPORT_ALIPAY_QR_BYTES,[200.0,660.0,860.0],Color32::from_rgb(22,120,255)),
            ].into_iter().enumerate(){
                let texture_id=egui::Id::new(("support-author-qr",i));
                let texture=ctx.data_mut(|data|data.get_temp::<egui::TextureHandle>(texture_id)).filter(|texture|texture.size()==[pixels as usize;2]).unwrap_or_else(||{
                    let image=support_code_image(bytes,crop,pixels);
                    let texture=ctx.load_texture(name,image,egui::TextureOptions::LINEAR);
                    ctx.data_mut(|data|data.insert_temp(texture_id,texture.clone()));texture
                });
                let uv=egui::Rect::from_min_max(egui::pos2(0.0,0.0),egui::pos2(1.0,1.0));
                columns[i].vertical_centered(|ui|{
                    ui.label(egui::RichText::new(name).color(color).strong());
                    let side=ui.available_width().min(180.0);
                    ui.add(egui::Image::new((texture.id(),egui::vec2(side,side))).uv(uv));
                    ui.label(egui::RichText::new(crate::locale::tx(if i==0{"打开微信扫一扫"}else{"打开支付宝扫一扫"})).size(11.0));
                });
            }
        });
    }
    });
    let button=egui::Button::new(egui::RichText::new(crate::locale::tx(if open{"返回"}else{"请喝咖啡 · 支持作者"})).color(Color32::from_rgb(33,27,51)))
        .fill(Color32::from_rgb(182,163,245)).corner_radius(8.0);
    if ui.add_sized([ui.available_width(),32.0],button).clicked(){
        ui.ctx().data_mut(|data|data.insert_temp(id,!open));
    }
    ui.add_space(7.0);
    ui.label(egui::RichText::new(crate::locale::tx("完全自愿 · 感谢每一份支持 · 不影响功能使用")).size(11.0).color(ui.visuals().weak_text_color()));
}
/// [窄宽排版] 控件行是否要拆成「标签一行 / 控件一行」。
///
/// 标签是用 painter 画在固定宽度占位矩形里的，占位比文字窄时会**直接画到控件上面**
/// （780 宽实测「底部页面指示条主题」压在「主题 1」上）。所以先按文字真实宽度给占位，
/// 剩下的余量放不下控件最小宽度（120）时，上下分行。
pub(crate) fn control_row_stacks(row_w: f32, label_w: f32) -> bool {
    row_w - label_w - 8.0 < 120.0
}

pub(crate) fn settings_control_row(ui:&mut egui::Ui,title:&str,label_width:f32,controls:impl FnOnce(&mut egui::Ui)->egui::Response)->egui::Response{
    let title_tr = crate::locale::translate_text(title);
    let title = title_tr.as_ref();
    // [Twinkle `.parent-panel`] 左侧标题 16px (`TW_ROW_TITLE`)，右侧 `.input-area` 控件右对齐（`justify-content: flex-end`）。
    let row_w = layout_avail_w(ui);
    let base_lw = if row_w < 430.0 { label_width.min(54.0).max(46.0) } else { label_width.max(SETTINGS_LABEL_W) };
    let font_id = egui::FontId::proportional(TW_ROW_TITLE);
    let text_w = ui.fonts(|f| f.layout_no_wrap(title.to_string(), font_id.clone(), Color32::WHITE).size().x) + 14.0;
    let lw = base_lw.max(text_w).min((row_w - 120.0).max(base_lw));
    let title_col = settings_color(ui.ctx(), Color32::WHITE, Color32::from_rgb(24, 24, 26));
    if control_row_stacks(row_w, lw) {
        return ui
            .vertical(|ui| {
                ui.set_max_width(row_w);
                ui.add(egui::Label::new(egui::RichText::new(title).size(TW_ROW_TITLE).color(title_col)).wrap());
                ui.add_space(4.0);
                push_layout_width(ui, CTL_W_STACK, row_w);
                let content = ui
                    .allocate_ui_with_layout(
                        egui::vec2(row_w, 30.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(row_w);
                            controls(ui)
                        },
                    )
                    .inner;
                pop_layout_width(ui, CTL_W_STACK);
                content
            })
            .inner;
    }
    ui.horizontal(|ui|{
        ui.set_max_width(row_w);
        let (label_rect,_)=ui.allocate_exact_size(egui::vec2(lw,30.0),egui::Sense::hover());
        let rest = (row_w - lw - ui.spacing().item_spacing.x).max(60.0);
        push_layout_width(ui, CTL_W_STACK, rest);
        // Twinkle `.parent-panel { justify-content: flex-end }`：右侧控件区靠右摆放
        let content = ui
            .allocate_ui_with_layout(
                egui::vec2(rest, 30.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.set_max_width(rest);
                    ui.horizontal(|ui| controls(ui)).inner
                },
            )
            .inner;
        pop_layout_width(ui, CTL_W_STACK);
        ui.painter().text(egui::pos2(label_rect.left(),content.rect.center().y),egui::Align2::LEFT_CENTER,title,font_id,title_col);
        content
    }).inner
}

pub(crate) fn wechat_shortcut_control(ui: &mut egui::Ui, value: &mut String) {
    use crate::model::WechatWakeShortcut;
    ui.push_id("wechat-shortcut-control", |ui| {
        let state_id = ui.id().with("recorder");
        let manual_id = ui.id().with("manual");
        let active = ui.data(|d| d.get_temp::<egui::Id>(state_id));
        let mut manual = ui.data(|d| d.get_temp::<bool>(manual_id)).unwrap_or_default();
        let recording = active.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
            && ui.input(|i| i.focused);
        if active.is_some() && !recording {
            ui.data_mut(|d| d.remove::<egui::Id>(state_id));
        }

        let mut clear = false;
        let response = settings_control_row(ui, "组合键", 56.0, |ui| {
            let caption = if recording {
                "请按下组合键"
            } else if value.is_empty() {
                "点击设置"
            } else {
                value.as_str()
            };
            let mut button = egui::Button::new(caption).min_size(egui::vec2(138.0, 26.0));
            if recording {
                button = button.stroke(ui.visuals().selection.stroke);
            }
            let r = ui.add(button);
            if !value.is_empty() {
                clear = ui.small_button("×")
                    .on_hover_text(crate::locale::tx("清除微信组合键"))
                    .clicked();
            }
            r
        });
        let mut stop = active.is_some() && !recording;
        if recording {
            let outside_click = ui.input(|i| {
                i.pointer.any_pressed() && !i.pointer.interact_pos().is_some_and(|p| response.rect.contains(p))
            });
            if outside_click {
                stop = true;
            } else {
                let event = ui.input(|i| i.events.iter().rev().find_map(|event| match event {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                }));
                if let Some((key, modifiers)) = event {
                    let key_name = key.name();
                    let mut parts = Vec::with_capacity(4);
                    if modifiers.ctrl { parts.push("Ctrl"); }
                    if modifiers.alt { parts.push("Alt"); }
                    if modifiers.shift { parts.push("Shift"); }
                    parts.push(key_name);
                    let candidate = parts.join("+");
                    if key == egui::Key::Escape || (!modifiers.mac_cmd && WechatWakeShortcut::parse(&candidate).is_some()) {
                        ui.input_mut(|i| i.consume_key(modifiers, key));
                        if key != egui::Key::Escape { *value = candidate; }
                        stop = true;
                    }
                }
            }
        } else if response.clicked() && !stop && !clear {
            response.request_focus();
            ui.data_mut(|d| d.insert_temp(state_id, response.id));
            ui.ctx().request_repaint();
        }
        if clear {
            value.clear();
            stop = true;
        }
        if stop {
            if let Some(id) = active { ui.memory_mut(|m| m.surrender_focus(id)); }
            ui.data_mut(|d| d.remove::<egui::Id>(state_id));
            ui.ctx().request_repaint();
        }
        settings_control_row(ui, "", 56.0, |ui| {
            ui.horizontal(|ui| {
                let r = ui.small_button(crate::locale::tx(if manual { "收起手动输入" } else { "手动输入" }));
                if r.clicked() {
                    manual = !manual;
                    ui.data_mut(|d| d.insert_temp(manual_id, manual));
                }
                if manual {
                    ui.add(egui::TextEdit::singleline(value).desired_width(124.0).char_limit(48)
                        .hint_text("Ctrl+Alt+W"));
                }
                r
            }).inner
        });
    });
}
pub(crate) fn setting_number<N:egui::emath::Numeric>(ui:&mut egui::Ui,title:&str,value:&mut N,min:N,max:N,suffix:&str,speed:f64)->bool{
    let mut changed=false;
    twinkle_parent_panel(ui, title, "", 148.0, 30.0, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            changed = number_stepper(ui, value, min, max, suffix, N::from_f64(speed), 76.0);
        });
    });
    changed
}
pub(crate) fn number_stepper<N:egui::emath::Numeric>(ui:&mut egui::Ui,value:&mut N,min:N,max:N,suffix:&str,step:N,field_width:f32)->bool{
    let ctx=&ui.ctx().clone();
    let enabled = ui.is_enabled();
    let mut changed=false;
    ui.scope(|ui|{
        ui.spacing_mut().item_spacing.x=6.0;
        ui.spacing_mut().button_padding=egui::vec2(4.0,2.0);
        let btn_fg = if enabled { settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)) } else { settings_color(ctx,Color32::from_gray(116),Color32::from_gray(152)) };
        let btn_bg = if enabled { settings_color(ctx,Color32::from_rgb(0x33,0x33,0x33),Color32::from_rgb(0xfb,0xfb,0xfb)) } else { settings_color(ctx,Color32::from_rgb(0x2a,0x2a,0x2c),Color32::from_rgb(0xeb,0xed,0xf1)) };
        let button=|text|egui::Button::new(egui::RichText::new(text).size(16.0).color(btn_fg))
            .fill(btn_bg).stroke(egui::Stroke::new(1.0_f32, settings_color(ctx,Color32::from_rgb(0x38,0x38,0x38),Color32::from_rgb(0xd4,0xd4,0xd4)))).corner_radius(4.0);
        let dec_en = enabled && *value > min;
        let mut decrease=ui.add_enabled(dec_en,button("−").min_size(egui::vec2(26.0,26.0)));
        if dec_en { decrease = decrease.on_hover_cursor(egui::CursorIcon::PointingHand); }
        let decrease = decrease.on_hover_text(crate::locale::tx("减少"));
        if decrease.clicked(){
            *value=N::from_f64((value.to_f64()-step.to_f64()).max(min.to_f64()));changed=true;
        }
        let field=ui.add_sized([field_width,28.0],egui::DragValue::new(value).range(min..=max).speed(step.to_f64()).suffix(crate::locale::tx(suffix)).fixed_decimals(if N::INTEGRAL{0}else{2}));
        changed|=field.changed();
        let inc_en = enabled && *value < max;
        let mut increase = ui.add_enabled(inc_en,button("+").min_size(egui::vec2(26.0,26.0)));
        if inc_en { increase = increase.on_hover_cursor(egui::CursorIcon::PointingHand); }
        if increase.on_hover_text(crate::locale::tx("增加")).clicked(){
            *value=N::from_f64((value.to_f64()+step.to_f64()).min(max.to_f64()));changed=true;
        }
    });
    changed
}
/// 时刻加减器（一天中的分钟数，15 分钟一档，跨午夜循环），中间可直接输入 12:30。
pub(crate) fn time_stepper(ui:&mut egui::Ui,value:&mut u32,id:&str)->bool{
    let ctx=&ui.ctx().clone();
    let enabled = ui.is_enabled();
    let mut changed=false;
    ui.push_id(id,|ui|{
        ui.spacing_mut().item_spacing.x=6.0;
        ui.spacing_mut().button_padding=egui::vec2(4.0,2.0);
        let btn_fg = if enabled { settings_color(ctx,Color32::WHITE,Color32::from_rgb(30,34,41)) } else { settings_color(ctx,Color32::from_gray(116),Color32::from_gray(152)) };
        let btn_bg = if enabled { settings_color(ctx,Color32::from_rgb(0x33,0x33,0x33),Color32::from_rgb(0xfb,0xfb,0xfb)) } else { settings_color(ctx,Color32::from_rgb(0x2a,0x2a,0x2c),Color32::from_rgb(0xeb,0xed,0xf1)) };
        let button=|text|egui::Button::new(egui::RichText::new(text).size(16.0).color(btn_fg))
            .fill(btn_bg).stroke(egui::Stroke::new(1.0_f32, settings_color(ctx,Color32::from_rgb(0x38,0x38,0x38),Color32::from_rgb(0xd4,0xd4,0xd4)))).corner_radius(4.0);
        let mut dec = ui.add(button("−").min_size(egui::vec2(26.0,26.0)));
        if enabled { dec = dec.on_hover_cursor(egui::CursorIcon::PointingHand); }
        if dec.on_hover_text(crate::locale::tx("提前 15 分钟")).clicked(){*value=(*value+1440-15)%1440;changed=true;}
        let field=ui.add_sized([56.0,28.0],egui::DragValue::new(value).range(0..=1439).speed(1.0)
            .custom_formatter(|v,_|{let m=v as u32;format!("{:02}:{:02}",m/60,m%60)})
            .custom_parser(|t|{let (h,m)=t.trim().split_once([':','：'])?;Some((h.parse::<u32>().ok()?.min(23)*60+m.parse::<u32>().ok()?.min(59)) as f64)}));
        changed|=field.changed();
        let mut inc = ui.add(button("+").min_size(egui::vec2(26.0,26.0)));
        if enabled { inc = inc.on_hover_cursor(egui::CursorIcon::PointingHand); }
        if inc.on_hover_text(crate::locale::tx("推后 15 分钟")).clicked(){*value=(*value+15)%1440;changed=true;}
    });
    changed
}
pub(crate) fn mail_connection_choice(ui: &mut egui::Ui, id_salt: impl std::hash::Hash, use_windows_proxy: &mut bool) -> bool {
    let before = *use_windows_proxy;
    let direct = crate::locale::tx("直连（默认）");
    let proxy = crate::locale::tx("使用 Windows 手动代理");
    settings_control_row(ui, "连接方式", 56.0, |ui| {
        egui::ComboBox::from_id_salt(id_salt)
            .width(170.0)
            .selected_text(if before { proxy.as_str() } else { direct.as_str() })
            .show_ui(ui, |ui| {
                ui.selectable_value(use_windows_proxy, false, direct.as_str());
                ui.selectable_value(use_windows_proxy, true, proxy.as_str());
            })
            .response
    });
    *use_windows_proxy != before
}
pub(crate) fn setting_choices(ui:&mut egui::Ui,title:&str,value:&mut u32,values:[u32;3],unit:&str){
    let labels=values.map(|v|format!("{v} {unit}"));
    let options:Vec<(u32,&str)>=values.iter().zip(labels.iter()).map(|(v,l)|(*v,l.as_str())).collect();
    let cur_lbl = options.iter().find(|(v, _)| *v == *value).map(|(_, l)| *l).unwrap_or(labels[0].as_str());
    let _ = setting_select_row(ui, title, "", ("tw-setting-choices", title), cur_lbl, value, &options);
}
