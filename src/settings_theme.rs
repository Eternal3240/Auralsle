//! 设置窗口独立外观，不改变岛体的绘制样式。
use eframe::egui::{self,Color32};

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub enum SettingsTheme { #[default] System, Light, Dark }
impl SettingsTheme {
    pub fn key(self)->&'static str {match self {Self::System=>"system",Self::Light=>"light",Self::Dark=>"dark"}}
    pub fn parse(value:&str)->Self {match value {"light"=>Self::Light,"dark"=>Self::Dark,_=>Self::System}}
    pub fn dark(self,system_dark:bool)->bool {match self {Self::System=>system_dark,Self::Light=>false,Self::Dark=>true}}
}

pub fn system_dark(ctx:&egui::Context)->bool {
    let id=egui::Id::new("settings-system-theme");
    if let Some((at,dark))=ctx.data(|d|d.get_temp::<(std::time::Instant,bool)>(id)) {
        if at.elapsed()<std::time::Duration::from_secs(1){return dark;}
    }
    #[cfg(windows)]
    let dark={
        use windows::{core::w,Win32::System::Registry::*};
        let mut value=1u32;let mut size=4u32;
        unsafe { let _=RegGetValueW(HKEY_CURRENT_USER,w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),RRF_RT_REG_DWORD,None,Some((&mut value as *mut u32).cast()),Some(&mut size)); }
        value==0
    };
    #[cfg(not(windows))]
    let dark=ctx.input(|i|i.raw.system_theme)==Some(egui::Theme::Dark);
    ctx.data_mut(|d|d.insert_temp(id,(std::time::Instant::now(),dark)));
    dark
}

pub fn color(ctx:&egui::Context,dark:Color32,light:Color32)->Color32 {
    if ctx.style().visuals.dark_mode {dark}else{light}
}

/// 统一设置页按钮填充色（采用 sRGB 不透明真值，对齐「+ 新建样式」低对比深炭灰风格，避免 wgpu 线性混合发白）。
pub fn button_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::from_rgb(0xff, 0xff, 0xff)
    }
}

pub fn button_hover_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x3f, 0x3f, 0x46)
    } else {
        Color32::from_rgb(0xea, 0xee, 0xf5)
    }
}

pub fn button_active_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(0x26, 0x26, 0x2b)
    } else {
        Color32::from_rgb(0xdc, 0xe2, 0xec)
    }
}

/// 统一设置页按钮描边色（深色无描边对齐「+ 新建样式」，浅色保留轻描边）。
pub fn button_stroke(dark: bool) -> egui::Stroke {
    if dark {
        egui::Stroke::NONE
    } else {
        egui::Stroke::new(1.0_f32, Color32::from_rgb(0xd0, 0xd4, 0xdc))
    }
}

pub fn button_hover_stroke(dark: bool) -> egui::Stroke {
    if dark {
        egui::Stroke::NONE
    } else {
        egui::Stroke::new(1.0_f32, Color32::from_rgb(0xb8, 0xbe, 0xcc))
    }
}

/// 将统一按钮样式注入设置窗口全局 egui Style，
/// 确保所有 `ui.button(...)` 及后续新增按钮自动保持一致。
pub fn apply_button_style(style: &mut egui::Style, dark: bool) {
    let cr = egui::CornerRadius::same(7);
    let fill = button_fill(dark);
    let hover_fill = button_hover_fill(dark);
    let active_fill = button_active_fill(dark);
    let stroke = button_stroke(dark);
    let hover_stroke = button_hover_stroke(dark);
    let fg = if dark {
        Color32::WHITE
    } else {
        Color32::from_rgb(24, 28, 36)
    };

    style.spacing.button_padding = egui::vec2(12.0, 5.0);

    style.visuals.widgets.inactive.weak_bg_fill = fill;
    style.visuals.widgets.inactive.bg_fill = fill;
    style.visuals.widgets.inactive.bg_stroke = stroke;
    style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, fg);
    style.visuals.widgets.inactive.corner_radius = cr;

    style.visuals.widgets.hovered.weak_bg_fill = hover_fill;
    style.visuals.widgets.hovered.bg_fill = hover_fill;
    style.visuals.widgets.hovered.bg_stroke = hover_stroke;
    style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.2_f32, fg);
    style.visuals.widgets.hovered.corner_radius = cr;
    style.visuals.widgets.hovered.expansion = 0.0;

    style.visuals.widgets.active.weak_bg_fill = active_fill;
    style.visuals.widgets.active.bg_fill = active_fill;
    style.visuals.widgets.active.bg_stroke = hover_stroke;
    style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.2_f32, fg);
    style.visuals.widgets.active.corner_radius = cr;
    style.visuals.widgets.active.expansion = 0.0;

    style.visuals.widgets.noninteractive.corner_radius = cr;
}

/// 构造统一风格的设置页按钮（与「+ 新建样式」保持完全一致）。
pub fn settings_button_sized(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    min_size: egui::Vec2,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let fg = if dark {
        Color32::WHITE
    } else {
        Color32::from_rgb(24, 28, 36)
    };
    let raw_text = text.into();
    let label_tr = crate::locale::translate_text(&raw_text);
    ui.add(
        egui::Button::new(egui::RichText::new(label_tr.as_ref()).size(12.5).color(fg))
            .fill(button_fill(dark))
            .stroke(button_stroke(dark))
            .corner_radius(egui::CornerRadius::same(7))
            .min_size(min_size),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 默认尺寸的统一设置页按钮（高度 28px）。
pub fn settings_button(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    settings_button_sized(ui, text, egui::vec2(0.0, 28.0))
}
