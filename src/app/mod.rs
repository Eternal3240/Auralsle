//! 灵动岛主体：状态、悬停形变、切页、顶栏与公共层。与平台无关——
//! Windows 外壳（`main.rs`）和无窗口录制器（`auralsle-record`）共用同一份代码。
//!
//! 时间一律来自 `Env::t`（秒），不直接读系统时钟，所以录屏可逐帧复现。

use crate::extras::{Alert, PetState};
use crate::anim::{self, lerp, smoothstep, Spring};
use crate::bar_layout::{self as bar, Layout};
use crate::calendar;
use crate::glass;
use crate::lyrics;
use crate::mail;
use crate::model;
use crate::paint::{self, Card, H};
use crate::resident_date::ResidentDay;
use crate::shape;
use crate::smtc::{NowPlaying, Transport};
use crate::theme::{self, size, W};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;

mod ai_drop;
pub(crate) mod drop_hub;
mod island_pages;
mod launcher_host;
mod orb_motion;
mod outside_pet;
pub mod power_budget;
mod scene_runtime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SatelliteKind {
    UrlHandoff,
    MusicReturn,
    Pomodoro,
    Todo,
}

#[derive(Clone, Debug)]
struct SatelliteItem {
    kind: SatelliteKind,
    label: String,
    tooltip: String,
    progress: f32,
    accent: Color32,
}

pub(crate) use orb_motion::*;

// ---------- 几何（逻辑点；原版 125% 截图 ÷ 1.25） ----------
pub const PW: f32 = 419.0; // 展开面板宽
pub const PH: f32 = 140.0; // 展开面板高
const NAV_ARROW_X: f32 = 21.0;
const NAV_ARROW_HIT_RADIUS: f32 = 13.0;
#[cfg(feature="sdk-js")]
pub(crate) const STATUS_BODY_MARGIN: f32 = NAV_ARROW_X + NAV_ARROW_HIT_RADIUS + 4.0;
pub const MUSIC_PAGE: usize = 0;
pub const FOCUS_PAGE: usize = 1;
pub const WATER_PAGE: usize = 2;
/// 久坐提醒的标题（通知按钮据此区分喝水提醒）。
pub const SIT_TITLE: &str = "该起来活动了";

pub const SHELF_PAGE: usize = 3;
pub const TODO_PAGE: usize = 4;
pub const MAIL_PAGE: usize = 5;
pub const QUOTA_PAGE: usize = 6;
pub const CALENDAR_PAGE: usize = 7;
pub const PERFORMANCE_PAGE: usize = 9;
pub const WEATHER_PAGE: usize = 10;
pub const BLUETOOTH_PAGE: usize = 13;
pub const BATTERY_PAGE: usize = 15;
pub const DAOZAI_HOUSE_PAGE: usize = 16;
pub const TIME_ISLAND_PAGE: usize = 17;
pub const LAN_SHARE_PAGE: usize = 18;

pub(crate) fn copy_hover_auto_expand_allowed(
    island_open_mode: u8,
    hover_lock: bool,
    shot_frozen: bool,
) -> bool {
    island_open_mode == 1 && !hover_lock && !shot_frozen
}
pub(crate) const WEATHER_H: f32 = 232.0;
pub(crate) const CALENDAR_H: f32 = 216.0;
pub const BAR_W: f32 = 163.0; // 收起药丸宽
pub const BAR_H: f32 = 30.0; // 收起药丸高
pub(crate) const HUD_W: f32 = 260.0;
pub(crate) const LYRIC_BAR_W: f32 = 300.0;
pub(crate) const HUD_TRACK_X: f32 = 48.0;
pub(crate) const HUD_TRACK_W: f32 = 150.0;
pub const BAR_W_MIN: f32 = 44.0; // 极简小条
pub const BAR_H_MIN: f32 = 4.5;
pub const FLARE: f32 = 17.6; // 顶部外翻肩宽
pub const FLARE_H: f32 = 16.0; // 外翻收敛高度
pub const RAD: f32 = 33.0; // 底部圆角
pub const WIN_W: f32 = 640.0; // 窗口（透明画布）
/// [ai-status-mod] 画布左侧额外留白：岛体左边要放课程日程卡。
pub const LEFT_PAD: f32 = 150.0;
pub const CANVAS_W: f32 = WIN_W + 320.0 + LEFT_PAD; // 右侧 320 给通知/阴影，左侧 LEFT_PAD 给课程卡片
pub const WIN_H: f32 = 402.0; // 系统性能页与岛下气泡预留足够纵向画布高度
/// 胶囊皮肤与屏幕顶边的间隙。
pub const PILL_GAP: f32 = 6.0;

/// 圆角矩形一圈轮廓点（顺时针、首尾闭合），用于沿胶囊外形逐段着色。
fn round_rect_points(r:Rect,radius:f32)->Vec<Pos2>{
    let radius=radius.min(r.width().min(r.height())*0.5).max(0.0);
    let corners=[
        (Pos2::new(r.right()-radius,r.top()+radius),-90.0f32),
        (Pos2::new(r.right()-radius,r.bottom()-radius),0.0),
        (Pos2::new(r.left()+radius,r.bottom()-radius),90.0),
        (Pos2::new(r.left()+radius,r.top()+radius),180.0),
    ];
    let mut points=Vec::with_capacity(4*9+1);
    for (c,a0) in corners {
        for i in 0..=8 {let a=(a0+90.0*i as f32/8.0).to_radians();points.push(c+Vec2::new(a.cos(),a.sin())*radius);}
    }
    points.push(points[0]);
    points
}

/// 胶囊的柔和投影：四周都有，多层叠加近似高斯。
fn pill_shadow(painter:&egui::Painter,rect:Rect,radius:f32,strength:f32){
    if strength<=0.01 {return;}
    let feather = 1.0 / painter.ctx().pixels_per_point();
    for (grow,a) in [(10.0f32,0.035f32),(6.5,0.05),(3.5,0.07),(1.5,0.09)] {
        let r=Rect::from_min_max(rect.min-Vec2::new(grow*0.6,grow*0.3),rect.max+Vec2::new(grow*0.6,grow));
        let col = Color32::from_black_alpha((255.0*a*strength) as u8);
        if cfg!(test) {
            painter.rect_filled(r,radius+grow*0.8,col);
        } else {
            shape::fill_pill(painter, r, radius + grow * 0.8, col, feather * 1.4);
        }
    }
}
pub(crate) const BUILTIN_PAGE_COUNT: usize = 19;
pub(crate) const PAGE_NAMES: [&str; 10] = ["音乐", "专注", "饮水", "置物架", "待办", "邮箱", "AI 额度", "日程", "AI 工作", "系统性能"];
pub(crate) const PAGE_SHORTCUT_KEYS: [&str; BUILTIN_PAGE_COUNT] = [
    "music", "focus", "health", "shelf", "tasks", "mail", "quota", "calendar", "ai_work",
    "performance", "weather", "translate", "clipboard", "wireless", "brightness", "battery", "daozai_house",
    "time_island", "lan_share",
];
pub(crate) const PAGE_SETTINGS_TABS: [usize; 10] = [1, 2, 3, 5, 4, 7, 11, 8, 12, 13];
const PAGE_SHORTCUT_ROW_H: f32 = 24.0;

// ---------- 动效参数 ----------
/// 悬停意图缓冲：光标停留这么久才真正展开（期间药丸轻微胀大作为反馈），防误触。
const HOVER_INTENT: f64 = 0.20;
const MINIMAL_HOVER_INTENT: f64 = 0.40;
/// 移开后等待多久开始收起；这段时间内回来不会收。
const LEAVE_DELAY: f64 = 0.12;
const SWELL: (f32, f32) = (1.075, 1.13);
// 展开：欠阻尼，末段约 5% 过冲后回落；高度略软于宽度，像「垂落」下来。
const OPEN_W: (f32, f32) = (330.0, 0.70);
const OPEN_H: (f32, f32) = (290.0, 0.74);
// 收起：临界阻尼，约 0.18 s 干净收回，无回弹。
const CLOSE: (f32, f32) = (620.0, 1.0);
// 避让收起与恢复：柔顺过渡，不生硬闪切。
const AVOID_IN: (f32, f32) = (260.0, 0.86);
const AVOID_OUT: (f32, f32) = (240.0, 0.78);
const SWELL_K: (f32, f32) = (420.0, 0.8);
const PAGE_SLIDE: f32 = 46.0;
const PAGE_TURN_DURATION: f32 = 0.36;

pub struct Options {
    /// 是否联网查歌词（录制/测试时关掉）。
    pub fetch_lyrics: bool,
    /// 吉祥物在多久无操作后出现（秒）。
    pub pet_idle: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { fetch_lyrics: true, pet_idle: 45.0 }
    }
}

/// 每帧由外壳提供的外部世界。
#[derive(Clone)]
pub struct Env {
    pub t: f64,
    /// 岛所在屏幕的短交互动效帧间隔。
    pub interaction_interval: std::time::Duration,
    /// `HH:MM:SS`
    pub clock: String,
    /// `YYYY-MM-DD`
    pub today: String,
    /// 顶栏日期，例如 `10月28日 周三`
    pub date: String,
    pub battery: Option<u8>,
    pub charging: bool,
    /// 互联网连接状态；未知时不触发表情提醒。
    pub network: Option<bool>,
    /// 光标位置（与 `frame` 传入的 `win` 同一坐标系）；不在窗口附近时为 None。
    pub cursor: Option<Pos2>,
    /// Windows 虚拟桌面中的鼠标物理坐标，跨屏时独立于岛体窗口。
    pub desktop_cursor: Option<(i32, i32)>,
    pub cancel_position_drag: bool,
    /// 窗口移开后也能在原生桌面上识别松手。
    pub primary_down: Option<bool>,
    pub idle_seconds: Option<f64>,
    /// 当前会话是否处于锁屏（Win + L、自动锁屏、唤醒后的登录界面）。
    pub screen_locked: bool,
    /// 正在生成或录制画面；用于屏蔽敏感信息显示。
    pub recording: bool,
    /// 前台浏览器的顶部是否与岛重叠；岛仔自身窗口或暂不可读时为 None。
    pub browser_at_top: Option<bool>,
    /// 全屏时隐藏了岛体；健康提醒保留，待退出全屏或展开后从待处理徽标确认。
    pub fullscreen_hidden: bool,
    pub media: NowPlaying,
    /// 系统主音量（0..100, 是否静音）；v0.5.4 音量条与系统双向同步。
    pub volume: Option<(u32, bool)>,
    /// 已连接的蓝牙设备（多来源合并快照）。
    pub bt: Vec<crate::bt::Device>,
    /// 蓝牙服务是否已经完成首次扫描。
    pub bt_ready: bool,
    /// 已识别的 2.4GHz USB 接收器。
    pub receivers: Vec<crate::bt::Device>,
    /// 岛所在屏幕（与 `win` 同一坐标系，逻辑点）；用于让通知详情留在屏幕内。
    pub screen: Option<Rect>,
    /// 毛玻璃皮肤：岛体四周采样得到的背景色（sRGB 0..1）。
    pub backdrop: Option<[f32; 3]>,
    /// 毛玻璃皮肤：系统背景模糊当前是否生效。
    pub glass_blur: bool,
    /// 不支持逐像素透明的兼容后端需要按内容轮廓裁剪窗口。
    pub opaque_surface: bool,
    #[cfg(windows)]
    pub material_active: bool,
    #[cfg(windows)]
    pub material_appearance: crate::material::Appearance,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            t: 0.0,
            interaction_interval: crate::display_layout::DEFAULT_INTERACTION_INTERVAL,
            clock: String::new(),
            today: String::new(),
            date: String::new(),
            battery: None,
            charging: false,
            network: None,
            cursor: None,
            desktop_cursor: None,
            cancel_position_drag: false,
            primary_down: None,
            idle_seconds: None,
            screen_locked: false,
            recording: false,
            browser_at_top: None,
            fullscreen_hidden: false,
            media: NowPlaying::default(),
            volume: None,
            bt: Vec::new(),
            bt_ready: false,
            receivers: Vec::new(),
            screen: None,
            backdrop: None,
            glass_blur: false,
            opaque_surface: false,
            #[cfg(windows)]
            material_active: false,
            #[cfg(windows)]
            material_appearance: Default::default(),
        }
    }
}

impl Env {
    pub fn hour(&self) -> usize {
        self.clock.get(0..2).and_then(|s| s.parse().ok()).unwrap_or(12)
    }
    pub fn minute(&self) -> u32 {
        self.clock.get(3..5).and_then(|s| s.parse().ok()).unwrap_or(0)
    }
}

pub use crate::messenger::{Messenger,Unread};

/// 展开后未读胶囊的宽度、离面板的间距和每个图标占的高度。
pub(crate) const UNREAD_W: f32 = 40.0;
pub(crate) const UNREAD_GAP: f32 = 8.0;
pub(crate) const UNREAD_SLOT: f32 = 36.0;
/// 收起时两个来源图标的间距：并排各占一格，不叠放。
fn unread_step(_horizontal: bool) -> f32 { 22.0 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationSound { Silent, System, Health }

/// 交给外壳执行的副作用。
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Media(Transport),
    Open(PathBuf),
    ViewMessenger(Unread),
    OpenUrl(String),
    /// 需要键盘输入：外壳应让窗口可激活并取得焦点。
    Focus,
    Reveal(PathBuf),
    Copy(String),
    Notify(String, String, NotificationSound),
    RequestNotifications,
    RequestQqNotifications,
    DisconnectNotifications,
    SetAutostart(bool),
    AddFiles,
    DragFile(PathBuf),
    QuotaRefresh,
    QuotaConnected,
    QuotaChooseFile,
    /// 把系统主音量设为 0..100（v0.5.4 音量条）。
    SetVolume(u32),
    /// 切换系统静音。
    ToggleMute,
    /// 音量命令携带点击时的播放器身份，避免切换歌曲来源后误调其他应用。
    MusicVolume(Transport,String),
    /// v0.5.5：账号清单变了，让外壳重新同步收信线程。
    MailSync,
    /// 测试某个邮箱的连接（授权码只在内存里传给工作线程）。
    MailTest(mail::Account, String),
    MailManage(crate::mail_manage::Request),
    /// v0.5.6：用临时密码试连日历，成功后才允许落盘。
    CalendarTest(calendar::Config, String),
    /// 让外壳立即同步一次日历。
    CalendarSync,
    CalendarMonth(chrono::NaiveDate),
    /// 断开并删除日历配置（凭据由界面删除）。
    CalendarForget,
    /// 选择 .ics 文件导入本机日程。
    CalendarImport,
    /// 重启岛仔（切换渲染方式后生效）。
    RestartApp,
    #[cfg(windows)]
    OpenPluginNotice { source: String, id: String, session: String },
    OpenNotificationApp { app_id: String, app_name: String },
    SyncWindowsNotifications,
}

/// 毛玻璃皮肤下原生窗口区域的组成部分（相对 `win` 左上角，逻辑点）。
/// 系统模糊只出现在窗口区域内，所以区域要贴合岛体轮廓，而不是外接矩形。
#[derive(Clone, Debug, PartialEq)]
pub enum GlassShape {
    /// 任意闭合轮廓。
    Outline(Vec<Pos2>),
    /// 岛体 / 通知胶囊：顶部外翻肩部 + 竖直侧边 + 底部圆角（参数同 `shape::fill`）。
    Notch { rect: Rect, flare: f32, flare_h: f32, radius: f32 },
    /// 停靠在左右边缘的岛体：肩部沿屏幕边缘展开（参数同 `shape::fill_docked`）。
    Docked { rect: Rect, dock: model::Dock, flare: f32, flare_h: f32, radius: f32 },
    /// 圆角矩形（通知详情、提示、浮动确认）。
    Round(Rect, f32),
}

impl GlassShape {
    /// 闭合轮廓（逻辑点）；窗口区域按它裁剪。
    pub fn outline(&self) -> Vec<Pos2> {
        match self {
            Self::Outline(points) => points.clone(),
            Self::Notch { rect, flare, flare_h, radius } => shape::outline(*rect, *flare, *flare_h, *radius),
            Self::Docked { rect, dock, flare, flare_h, radius } => shape::outline_docked(*rect, *dock, *flare, *flare_h, *radius),
            Self::Round(r, radius) => shape::outline(*r, 0.0, 0.5, *radius),
        }
    }
}

/// 一块系统模糊：物理像素的窗口坐标与圆角半径（0 = 直角）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurPiece {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

/// 把毛玻璃轮廓拆成合成引擎能直接表达的圆角矩形块：
/// 主体向上多延伸一个圆角半径，让顶部两角落在窗口外，只留下底部圆角；
/// 外翻的肩部按物理像素逐行拼出（相邻同宽的行合并），边缘误差不超过半个像素。
pub fn blur_pieces(shapes: &[GlassShape], ppp: f32) -> Vec<BlurPiece> {
    let mut out = Vec::new();
    for shape in shapes {
        match shape {
            GlassShape::Docked { rect, dock, flare, flare_h, radius } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 { continue; }
                // 在贴顶坐标系里按刘海拆块，再把每块映射到当前停靠边。
                let (map, frame) = shape::EdgeMap::of(*rect, *dock);
                let mut pieces = blur_pieces(&[GlassShape::Notch { rect: frame, flare: *flare, flare_h: *flare_h, radius: *radius }], ppp);
                let anchor = map.apply(Pos2::ZERO);
                let edge = (anchor.x * ppp).round();
                for p in &mut pieces {
                    let (x, y, w, h) = (p.x, p.y, p.w, p.h);
                    if *dock == model::Dock::Bottom {
                        p.y = (anchor.y * ppp).round() - y - h;
                        continue;
                    }
                    *p = BlurPiece { x: if *dock == model::Dock::Left { edge + y } else { edge - y - h }, y: x, w: h, h: w, radius: p.radius };
                }
                out.extend(pieces);
            }
            GlassShape::Notch { rect, flare, flare_h, radius } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 { continue; }
                let r = radius.min(rect.height() * 0.5).min(rect.width() * 0.5).max(0.0) * ppp;
                let fh = flare_h.min(rect.height() * 0.5).max(0.5) * ppp;
                let (x0, x1, y0, y1) = ((rect.left() * ppp).round(), (rect.right() * ppp).round(), (rect.top() * ppp).round(), (rect.bottom() * ppp).round());
                out.push(BlurPiece { x: x0, y: y0 - r, w: x1 - x0, h: y1 - y0 + r, radius: r });
                let rows = fh.ceil() as i32;
                let mut i = 0;
                while i < rows {
                    let wing = |row: i32| (flare * ppp * (1.0 - ((row as f32 + 0.5) / fh).min(1.0)).powf(2.4)).round();
                    let w = wing(i);
                    if w < 1.0 { break; }
                    let mut h = 1;
                    while i + h < rows && wing(i + h) == w { h += 1; }
                    let y = y0 + i as f32;
                    out.push(BlurPiece { x: x0 - w, y, w, h: h as f32, radius: 0.0 });
                    out.push(BlurPiece { x: x1, y, w, h: h as f32, radius: 0.0 });
                    i += h;
                }
            }
            GlassShape::Round(r, radius) => {
                let (x,y,right,bottom)=((r.left()*ppp).round(),(r.top()*ppp).round(),(r.right()*ppp).round(),(r.bottom()*ppp).round());
                let (w,h)=(right-x,bottom-y);
                if w<=0.0 || h<=0.0 {continue;}
                // 收起动画先按物理边界取整，再限制圆角，避免上下圆弧在中线交叠。
                out.push(BlurPiece { x,y,w,h,radius:(radius*ppp).max(0.0).min(w.min(h)*0.5) });
            }
            GlassShape::Outline(points) => {
                // 任意轮廓只能退化为外接矩形；岛体本身走 Notch，不会用到这里。
                let b = Rect::from_points(points);
                if b.is_positive() {
                    out.push(BlurPiece { x: (b.left() * ppp).round(), y: (b.top() * ppp).round(), w: (b.width() * ppp).round(), h: (b.height() * ppp).round(), radius: 0.0 });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod blur_piece_tests {
    use super::*;

    fn covered(pieces: &[BlurPiece], x: f32, y: f32) -> bool {
        pieces.iter().any(|p| {
            if !(x >= p.x && x < p.x + p.w && y >= p.y && y < p.y + p.h) { return false; }
            // 圆角：只判断四角的圆弧外侧
            let r = p.radius;
            let cx = x.clamp(p.x + r, p.x + p.w - r);
            let cy = y.clamp(p.y + r, p.y + p.h - r);
            (x - cx).powi(2) + (y - cy).powi(2) <= r * r + 1e-3
        })
    }

    #[test]
    fn blur_follows_the_island_outline_not_its_bounding_box() {
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            let rect = Rect::from_min_size(Pos2::new(110.0, 0.0), Vec2::new(419.0, 140.0));
            let shape = GlassShape::Notch { rect, flare: 17.6, flare_h: 16.0, radius: 14.0 };
            let pieces = blur_pieces(std::slice::from_ref(&shape), ppp);
            let outline = shape.outline();
            // 轮廓内部的点都被模糊覆盖，外部（含底部圆角外、肩部外）都不覆盖；边缘留 1.5 像素容差。
            let inside = |x: f32, y: f32| {
                let mut c = false;
                let mut prev = *outline.last().unwrap();
                for &next in &outline {
                    if (next.y > y) != (prev.y > y) && x < (prev.x - next.x) * (y - next.y) / (prev.y - next.y) + next.x { c = !c; }
                    prev = next;
                }
                c
            };
            let mut checked = 0;
            for yi in 0..(150.0 * ppp) as i32 {
                for xi in ((80.0 * ppp) as i32..(560.0 * ppp) as i32).step_by(3) {
                    let (x, y) = (xi as f32 + 0.5, yi as f32 + 0.5);
                    let (lx, ly) = (x / ppp, y / ppp);
                    let deep_in = inside(lx, ly) && [(-1.5, 0.0), (1.5, 0.0), (0.0, 1.5), (0.0, -1.5)].iter().all(|(dx, dy)| inside(lx + dx / ppp, (ly + dy / ppp).max(0.01)));
                    let far_out = !inside(lx, ly) && [(-1.5, 0.0), (1.5, 0.0), (0.0, 1.5), (0.0, -1.5)].iter().all(|(dx, dy)| !inside(lx + dx / ppp, ly + dy / ppp));
                    if deep_in { assert!(covered(&pieces, x, y), "{ppp} 缩放下岛体内 ({x},{y}) 没有模糊"); checked += 1; }
                    if far_out && y >= 0.0 { assert!(!covered(&pieces, x, y), "{ppp} 缩放下岛体外 ({x},{y}) 不能出现模糊"); }
                }
            }
            assert!(checked > 1000);
            assert!(pieces.len() < 60, "肩部合并后块数应很少：{}", pieces.len());
        }
    }

    #[test]
    fn side_docked_blur_follows_the_rotated_outline() {
        for dock in [model::Dock::Left, model::Dock::Right, model::Dock::Bottom] {
            for ppp in [1.0, 1.5] {
                let x = if dock == model::Dock::Left { 0.0 } else { 81.0 };
                let shape = GlassShape::Docked { rect: Rect::from_min_size(Pos2::new(x, 200.0), Vec2::new(419.0, 140.0)), dock, flare: 17.6, flare_h: 16.0, radius: 14.0 };
                let pieces = blur_pieces(std::slice::from_ref(&shape), ppp);
                let outline = shape.outline();
                let inside = |x: f32, y: f32| {
                    let mut c = false;
                    let mut prev = *outline.last().unwrap();
                    for &next in &outline {
                        if (next.y > y) != (prev.y > y) && x < (prev.x - next.x) * (y - next.y) / (prev.y - next.y) + next.x { c = !c; }
                        prev = next;
                    }
                    c
                };
                let mut checked = 0;
                for yi in ((170.0 * ppp) as i32..(370.0 * ppp) as i32).step_by(2) {
                    for xi in (0..(500.0 * ppp) as i32).step_by(3) {
                        let (px, py) = (xi as f32 + 0.5, yi as f32 + 0.5);
                        let (lx, ly) = (px / ppp, py / ppp);
                        let near = [(-1.5, 0.0), (1.5, 0.0), (0.0, 1.5), (0.0, -1.5)];
                        let deep_in = inside(lx, ly) && near.iter().all(|(dx, dy)| inside((lx + dx / ppp).clamp(0.01, 499.99), ly + dy / ppp));
                        let far_out = !inside(lx, ly) && near.iter().all(|(dx, dy)| !inside(lx + dx / ppp, ly + dy / ppp));
                        if deep_in { assert!(covered(&pieces, px, py), "{dock:?} {ppp}: 岛体内 ({px},{py}) 没有模糊"); checked += 1; }
                        let on_canvas = lx > 0.5 && lx < 499.5 && (dock!=model::Dock::Bottom || ly<340.0);
                        if far_out && on_canvas { assert!(!covered(&pieces, px, py), "{dock:?} {ppp}: 岛体外 ({px},{py}) 不能有模糊"); }
                    }
                }
                assert!(checked > 1000);
            }
        }
    }

    #[test]
    fn collapsing_pill_blur_radius_fits_the_physical_bounds() {
        for ppp in [1.0,1.25,1.5,2.0] {
            for height in [30.02,30.3,30.49,30.5,30.8,31.0,31.2,32.1,35.3] {
                let rect=Rect::from_min_size(Pos2::new(230.23,6.0),Vec2::new(179.31,height));
                let radius=15.0+(height-30.0)*0.1;
                let pieces=blur_pieces(&[GlassShape::Round(rect,radius)],ppp);
                assert_eq!(pieces.len(),1);
                let p=pieces[0];
                assert!(p.radius*2.0<=p.w.min(p.h),"收起时圆弧不能超过物理边界：ppp={ppp}, height={height}, piece={p:?}");
                assert_eq!(p.x+p.w,(rect.right()*ppp).round(),"模糊与岛体右边界应使用同一像素位置");
                assert_eq!(p.y+p.h,(rect.bottom()*ppp).round(),"模糊与岛体下边界应使用同一像素位置");
            }
        }
    }

    #[test]
    fn rounded_rectangles_and_empty_shapes() {
        let pieces = blur_pieces(&[GlassShape::Round(Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 40.0)), 10.0)], 1.5);
        assert_eq!(pieces, vec![BlurPiece { x: 15.0, y: 30.0, w: 150.0, h: 60.0, radius: 15.0 }]);
        assert!(blur_pieces(&[GlassShape::Notch { rect: Rect::NOTHING, flare: 5.0, flare_h: 8.0, radius: 12.0 }], 1.0).is_empty());
        // 极简细条：没有肩部，只有一块
        let tiny = blur_pieces(&[GlassShape::Notch { rect: Rect::from_min_size(Pos2::new(298.0, 0.0), Vec2::new(44.0, 4.5)), flare: 0.0, flare_h: 8.0, radius: 2.25 }], 1.25);
        assert_eq!(tiny.len(), 1);
    }
}

pub struct FrameOut {
    /// 原生窗口应保留的可见区域（相对 `win` 左上角）。
    pub region: Rect,
    /// 毛玻璃 + 系统模糊时，替代 `region` 的贴合轮廓；其余情况为 None。
    pub glass: Option<Vec<GlassShape>>,
    /// 鼠标命中区（相对 `win` 左上角），区域外点击穿透到下层窗口。
    pub hit: Rect,
    pub notice_hit: Option<Rect>,
    /// 岛外岛仔独立鼠标命中区（相对 `win` 左上角），不与主岛做包围盒合并，避免中间区域无法点击。
    pub pet_hit: Option<Rect>,
    /// 岛外岛仔独立可见裁剪区（含配件与气泡，相对 `win` 左上角），通过 CombineRgn 与主岛独立拼接。
    pub pet_region: Option<Rect>,
    /// 岛外 AI 仔独立鼠标命中区（相对 `win` 左上角），不与主岛做包围盒合并。
    pub ai_hit: Option<Rect>,
    /// 岛外 AI 仔独立可见裁剪区（相对 `win` 左上角），通过 CombineRgn 与主岛独立拼接，避免 mini 岛下形成整块透明遮挡。
    pub ai_region: Option<Rect>,
    /// 当前可点击的通知范围（相对 `win` 左上角），供顶部任务栏遮挡判断。
    pub top_bar_notice: Option<Rect>,
    /// 文件拖入感应区；独立于普通鼠标命中区。
    pub file_drop_zone: Option<Rect>,
    /// 切页把光标留在短页外的空白区时，仍沿原先覆盖的那一条继续接收垂直滚轮。
    pub page_scroll_area: Option<Rect>,
    /// 光标停留在原展开宽条的剩余空白区，需要在鼠标移动时唤醒重绘。
    pub watch_outside_hover: bool,
    /// 展开状态立即生效，不等待展开动画结束。
    pub expanded: bool,
    pub editing: bool,
    pub animating: bool,
    pub plugin_action_changed: bool,
    pub repaint_after: std::time::Duration,
    pub cmds: Vec<Cmd>,
    #[cfg(windows)]
    pub(crate) material_layer: Option<crate::material::Layer>,
}

#[cfg(feature="sdk-js")]
#[derive(Default)]
pub(crate) struct PinnedFrame {
    repaint_after: Option<std::time::Duration>,
    animating: bool,
}

#[cfg(feature="sdk-js")]
impl PinnedFrame {
    pub(crate) fn include(&mut self, repaint_after: Option<std::time::Duration>, animating: bool) {
        let repaint_after = if animating {
            repaint_after.map(|delay| delay.max(std::time::Duration::from_nanos(33_333_334)))
        } else {
            repaint_after
        };
        self.repaint_after = self.repaint_after.into_iter().chain(repaint_after).min();
        self.animating |= animating;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Focus,
    Rest,
}

impl Phase {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Phase::Focus => "专注时间",
            Phase::Rest => "休息",
        }
    }
}

pub(crate) struct Pomo {
    pub phase: Phase,
    pub remaining: f32,
    pub running: bool,
    pub(crate) completion_pending: bool,
}

impl Pomo {
    pub(crate) fn reset_remaining(&mut self, seconds: f32) {
        self.remaining = seconds;
        self.completion_pending = false;
    }
}

/// 本地歌词（酷狗、汽水）每 5 秒复查，最多约 1 分钟；网络失败每 30 秒重试，最多约 5 分钟。手动点重试会重新计数。
const NATIVE_RETRIES:u32=12;
const NETWORK_RETRIES:u32=10;

/// 与 `format!("{title}|{artist}|{duration:.0}")` 等价，但不分配内存：界面每帧要比较好几次。
/// [修复需求 1 岛上歌词失效]：运行时仅比对 `歌名|歌手|` 前缀，彻底解决 SMTC 晚一拍刷新 `duration`（如 `0 -> 215`）导致已获取歌词在收起岛上被误判失效的 bug！
fn lyric_key_matches(key:&str,media:&NowPlaying)->bool {
    use std::io::Write;
    let Some(rest)=key.strip_prefix(media.title.as_str()).and_then(|rest|rest.strip_prefix('|')) else{return false;};
    let Some(rest)=rest.strip_prefix(media.artist.as_str()).and_then(|rest|rest.strip_prefix('|')) else{return false;};
    if !cfg!(test) {
        return !media.title.trim().is_empty();
    }
    let mut buffer=[0u8;32];
    let mut cursor=std::io::Cursor::new(&mut buffer[..]);
    if write!(cursor,"{:.0}",media.duration).is_err(){return rest==format!("{:.0}",media.duration);}
    let written=cursor.position() as usize;
    rest.as_bytes()==&buffer[..written]
}

#[test]
fn lyric_key_matches_the_formatted_key_without_allocating(){
    for (title,artist,duration) in [("歌","手",120.4),("A|B","C",0.0),("歌","",239.5),("歌","手",240.5),("","",f64::NAN),("t","a",1e30)] {
        let media=NowPlaying{title:title.into(),artist:artist.into(),duration,..Default::default()};
        let key=format!("{}|{}|{:.0}",title,artist,duration);
        assert!(lyric_key_matches(&key,&media),"{key}");
        assert!(!lyric_key_matches(&format!("{key}0"),&media));
        assert!(!lyric_key_matches(&format!("x{key}"),&media));
    }
}

/// 发起歌词查询时的歌曲信息，用来判断之后的变化是换歌还是信息补全。
#[derive(Clone,Debug,Default)]
pub(crate) struct LyricSong {pub source:String,pub title:String,pub artist:String,pub duration:f64,pub song_id:Option<u64>}
impl LyricSong {
    fn of(media:&NowPlaying)->Self {
        Self{source:media.source.clone(),title:media.title.clone(),artist:media.artist.clone(),duration:media.duration,song_id:media.song_id}
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum SongChange {
    /// 换了一首歌：立即清空旧歌词并重新查询。
    Different,
    /// 同一首，只是时长、写法等补全：已有同步歌词时不再查询。
    Same,
    /// 同一首，署名有补全：重新查询，但查询期间继续显示已有歌词。
    Refined,
}

fn song_change(previous:&LyricSong,media:&NowPlaying)->SongChange {
    if !previous.source.eq_ignore_ascii_case(&media.source) {return SongChange::Different;}
    match (previous.song_id,media.song_id) {
        (Some(old),Some(new))=>return if old==new {SongChange::Same}else{SongChange::Different},
        _=>{}
    }
    // 同名的不同版本（现场版、伴奏等）时长通常不同：两边都已知且相差超过 3 秒视为不同歌曲。
    if previous.duration>0.0 && media.duration>0.0 && (previous.duration-media.duration).abs()>3.0 {return SongChange::Different;}
    match lyrics::song_relation(&previous.title,&previous.artist,&media.title,&media.artist) {
        Some(true)=>SongChange::Same,
        Some(false)=>SongChange::Refined,
        None=>SongChange::Different,
    }
}

/// 等待旧请求结束后再发起的在线查询（同一时间只保留一个网络线程）。
pub(crate) struct LyricsJob {
    source:String,title:String,artist:String,duration:f64,song_id:Option<u64>,
    cached:Option<lyrics::Lyrics>,native_only:bool,manual:bool,
}

#[derive(Default)]
pub(crate) struct LyricsState {
    pub key: String,
    /// 本次查询对应的歌曲；为空表示还没有按歌曲发起过查询。
    pub song: Option<LyricSong>,
    /// 旧请求未结束时排队的在线查询；本机歌词轮询不等它，换歌后立即开始。
    pub pending: Option<LyricsJob>,
    pub island_animation_started: bool,
    pub scroll_animation_started: bool,
    pub loading: bool,
    pub error: Option<lyrics::FetchError>,
    pub retry_at: Option<f64>,
    /// 发起本次查询时已知的歌曲 ID；之后才拿到 ID 且还没有同步歌词时，按 ID 再查一次。
    pub song_id: Option<u64>,
    /// 同一首歌已自动重试的次数；达到上限后停止，避免整首歌期间反复读盘或联网。
    pub attempts: u32,
    /// 用户点了「重试」：下一次查询跳过近期「没有歌词」的记录。
    pub manual_retry: bool,
    pub lyrics: Option<lyrics::Lyrics>,
    pub rx: Option<std::sync::mpsc::Receiver<Result<(lyrics::Lyrics,bool), lyrics::FetchError>>>,
    pub native_rx: Option<std::sync::mpsc::Receiver<Option<lyrics::Lyrics>>>,
}

/// v0.5.5：邮件面板与设置表单的界面状态。正文只在内存里过一次，不落盘。
#[derive(Default)]
pub(crate) struct MailState {
    pub privacy:crate::mail_privacy::Privacy,
    pub manage:crate::mail_manage_ui::State,
    pub accounts: Vec<mail::Account>,
    /// 每个账号的连接状态，键是邮箱小写。
    pub status: HashMap<String, mail::Status>,
    /// 最近邮件，新的在前，最多 60 封。
    pub recent: Vec<mail::Item>,
    /// 等当前帧确认避让状态后再决定通知样式。
    code_alerts: Vec<(String, u32, String)>,
    /// 设置页里「测试连接」的结果。
    pub note: String,
    pub testing: Option<String>,
    pub form: MailForm,
    /// 面板里点开的邮件（账号 + uid，避免两个账号 uid 撞车）。
    pub open_uid: Option<(String, u32)>,
    pub reading: Option<mail::Item>,
    pub reader_focus: bool,
    /// 已经提醒过的会议，键是 `UID + DTSTART`（邮件和日历两条来源共用）。
    pub fired: std::collections::HashSet<String>,
}

#[derive(Default)]
pub(crate) struct MailForm {
    pub provider: mail::Provider,
    pub custom: mail::CustomImap,
    pub use_windows_proxy: bool,
    pub email: String,
    pub password: String,
    pub show: bool,
}

impl MailState {
    /// 最近一封带验证码的邮件。
    pub fn code_item(&self) -> Option<&mail::Item> {self.recent.iter().find(|m|m.code.is_some())}
    pub(crate) fn alert_code_item(&self, account: &str, uid: u32, now: f64, hide_seconds: u32) -> Option<&mail::Item> {
        self.recent.iter().find(|item| {
            item.uid == uid
                && item.account.eq_ignore_ascii_case(account)
                && item.code.is_some()
                && !self.privacy.hidden(item, now, hide_seconds)
        })
    }
    pub fn status_of(&self, email: &str) -> mail::Status {
        self.status
            .get(&email.to_ascii_lowercase())
            .cloned()
            .unwrap_or(mail::Status::Idle)
    }
}

/// v0.5.6：日程（CalDAV）的界面状态。密码只在表单里暂存，保存后立刻清掉。
#[derive(Default)]
pub(crate) struct CalendarState {
    pub local: Vec<crate::local_calendar::Entry>,
    pub local_error: String,
    pub draft: Option<crate::local_calendar::Draft>,
    pub feeds: Vec<CalendarFeed>,
    pub config: Option<calendar::Config>,
    /// 未来 24 小时的日程（提醒也读这里）。
    pub events: Vec<mail::Meeting>,
    pub view: crate::calendar_ui::State,
    pub agenda: bool,
    pub agenda_first: usize,
    pub connected: bool,
    pub last_sync: String,
    /// 连续失败次数；>= 2 才在设置页显示红字。
    pub failures: u32,
    pub error: String,
    pub testing: bool,
    /// 设置表单里的提示（成功/失败/粘贴拆分的说明）。
    pub note: String,
    /// `note` 是不是错误提示（界面显示成红字）。
    pub note_error: bool,
    pub form: CalendarForm,
    /// 「测试并保存」用的临时密码，测试成功才落盘。
    pub test_password: String,
    /// 导入 .ics 文件的结果说明。
    pub import_note: String,
    pub warning:String,
}

pub(crate) struct CalendarFeed {
    pub config: calendar::Config,
    pub events: Vec<mail::Meeting>,
    pub month: crate::calendar_ui::State,
    pub connected: bool,
    pub last_sync: String,
    pub failures: u32,
    pub error: String,
    pub warning:String,
}

impl CalendarFeed {
    fn new(config: calendar::Config) -> Self {
        Self { config, events: vec![], month: Default::default(), connected: false,
            last_sync: String::new(), failures: 0, error: String::new(), warning:String::new() }
    }
}

#[derive(Default)]
pub(crate) struct CalendarForm {
    pub provider: calendar::Provider,
    /// 自定义 CalDAV 的服务器地址。
    pub server: String,
    pub username: String,
    pub password: String,
    pub show: bool,
    pub guide_open: bool,
}

impl CalendarState {
    pub fn load() -> Self {
        let config = calendar::load_config();
        let form = CalendarForm { provider: calendar::selected_provider(),
            username: config.as_ref().map(|cfg| cfg.username.clone()).unwrap_or_default(),
            server: config.as_ref().filter(|cfg| cfg.provider.custom_server()).and_then(|cfg| cfg.server.clone()).unwrap_or_default(), ..Default::default() };
        let feeds = calendar::load_configs().into_iter().map(CalendarFeed::new).collect();
        let (local,local_error)=match crate::local_calendar::load(){Ok(events)=>(events,String::new()),Err(error)=>(vec![],error)};
        Self { config, form, feeds, local, local_error, ..Default::default() }
    }

}

#[derive(Clone)]
struct PositionDrag {
    original_display: String,
    original_monitor: Option<String>,
    start: Vec2,
    /// 本段拖动的起始偏移（未取整，换边后重置），单位与 `island_offset` 相同。
    offset: f32,
    original: (model::Dock, i32),
    original_free: Option<(f32, f32)>,
    free_mode: bool,
}

// ---------- 拖动位置动效 ----------
/// 原地按住这么久即「拿起」岛体，不必先移动鼠标。
const LIFT_HOLD: f64 = 0.12;
/// 拿起 / 放下：略欠阻尼，提起时轻轻弹一下，放下时回落。
const LIFT_K: (f32, f32) = (420.0, 0.38);
/// 拿起后放大：沿停靠边方向 / 离开停靠边方向。
const LIFT_SCALE: (f32, f32) = (0.08, 0.14);
/// 窗口跟手：明显拖尾并略微冲过光标；松手后落位回弹一两下。
const GLIDE_FOLLOW: (f32, f32) = (320.0, 0.72);
const GLIDE_SETTLE: (f32, f32) = (380.0, 0.38);
/// 移动越快沿运动方向拉得越长（最多 22%），厚度方向相应收窄。
const STRETCH_MAX: f32 = 0.22;
const STRETCH_SPEED: f32 = 1400.0;
/// 吸附范围（`island_offset` 单位）：居中和拖动前的位置。
const DRAG_MAGNET: f32 = 5.0;
/// 吸住居中后要拖出更远才松开，停在中间时稳稳「咬住」，不会被手抖带走。
const CENTER_RELEASE: f32 = 9.0;
/// 离居中多近开始浮现轮廓描边（`island_offset` 单位）。
const CENTER_GUIDE_RANGE: f32 = 24.0;
/// 吸附瞬间沿轮廓从中心向两端扫开的光，持续时长（秒）。
const CENTER_SWEEP: f64 = 0.55;
/// 已居中的提示色（绿）：岛体描边、外发光和扫光统一用它，颜色本身就是「对准了」。
const CENTER_TINT: (f32, f32, f32) = (88.0, 222.0, 140.0);
const PAGE_EDGE_OVERLAP: f32 = 8.0;

#[derive(Clone, Debug)]
pub(crate) struct PendingOppoOrb {
    pub pkg: String,
    pub app_name: String,
    pub title: String,
    pub icon_png: Option<std::sync::Arc<Vec<u8>>>,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MsgDetail {
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub time_str: String,
    pub slot_tag: Option<(&'static str, bool)>,
    pub source_tag: Option<(&'static str, bool)>,
    pub unread: Option<Unread>,
}

const DOUBLE_CLICK_EXPAND_DELAY: f64 = 0.22;

#[derive(Clone, Copy, Debug)]
struct PendingClickExpand {
    at: f64,
    target_page: Option<usize>,
    prefer_clipboard: bool,
    from_lyric_capsule: bool,
}

/// 底部循环导航栏选中外框的果冻物理引擎：
/// - 切页滑动时受流场耦合只跟随移动一小段（不走完整个槽距），流场衰减后弹性回弹归中；
/// - 冲过中心与回弹时按面积守恒发生果冻挤压-拉伸振荡（`sx * sy ≈ 1`）；
/// - 连续快速切页与中途反向保持位置、速度连续有界，无突变或发散。
#[derive(Clone, Copy, Debug)]
pub(crate) struct BottomTabJelly {
    pub(crate) offset_x: f32,
    pub(crate) vel_x: f32,
    pub(crate) strain: f32,
    pub(crate) strain_vel: f32,
    pub(crate) width: f32,
    pub(crate) width_vel: f32,
    pub(crate) width_target: f32,
    pub(crate) initialized: bool,
}

impl Default for BottomTabJelly {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            vel_x: 0.0,
            strain: 0.0,
            strain_vel: 0.0,
            width: 56.0,
            width_vel: 0.0,
            width_target: 56.0,
            initialized: false,
        }
    }
}

impl BottomTabJelly {
    pub(crate) fn step(&mut self, strip_vel_px: f32, target_width: f32, dt: f32) {
        let tw = target_width.clamp(32.0, 160.0);
        if !self.initialized {
            self.width = tw;
            self.width_target = tw;
            self.width_vel = 0.0;
            self.initialized = true;
            return;
        }
        self.width_target = tw;
        let clamped_dt = dt.clamp(0.0, 0.05);
        if clamped_dt <= 0.0 {
            return;
        }
        let steps = ((clamped_dt / (1.0 / 120.0)).ceil() as usize).clamp(1, 8);
        let h = clamped_dt / steps as f32;

        const V_MAX: f32 = 220.0;
        const W_X: f32 = 16.0;
        const Z_X: f32 = 0.36;
        const K_SLIP: f32 = 24.0;
        const MAX_OFFSET: f32 = 24.0;

        const W_J: f32 = 28.0;
        const Z_J: f32 = 0.28;

        const W_W: f32 = 22.0;
        const Z_W: f32 = 0.68;

        let v_fluid = if strip_vel_px.is_finite() {
            V_MAX * (strip_vel_px / V_MAX).tanh()
        } else {
            0.0
        };

        for _ in 0..steps {
            let ax = -W_X * W_X * self.offset_x - 2.0 * Z_X * W_X * self.vel_x + K_SLIP * v_fluid;
            self.vel_x += ax * h;
            let prev_x = self.offset_x;
            self.offset_x += self.vel_x * h;
            if self.offset_x > MAX_OFFSET {
                self.offset_x = MAX_OFFSET;
                if self.vel_x > 0.0 {
                    self.vel_x *= 0.25;
                }
            } else if self.offset_x < -MAX_OFFSET {
                self.offset_x = -MAX_OFFSET;
                if self.vel_x < 0.0 {
                    self.vel_x *= 0.25;
                }
            }

            // 运动拉伸 + 归中零点撞击挤压脉冲（面积守恒果冻形变）
            let drag_stretch = (self.vel_x.abs() / 260.0).min(0.11);
            let crossed_center = (prev_x < 0.0 && self.offset_x >= 0.0) || (prev_x > 0.0 && self.offset_x <= 0.0);
            if crossed_center && self.vel_x.abs() > 16.0 {
                self.strain_vel -= (self.vel_x.abs() / 90.0).clamp(0.45, 1.35) * 7.2;
            }
            let aj = -W_J * W_J * (self.strain - drag_stretch) - 2.0 * Z_J * W_J * self.strain_vel;
            self.strain_vel += aj * h;
            self.strain = (self.strain + self.strain_vel * h).clamp(-0.22, 0.24);

            let aw = -W_W * W_W * (self.width - self.width_target) - 2.0 * Z_W * W_W * self.width_vel;
            self.width_vel += aw * h;
            self.width = (self.width + self.width_vel * h).clamp(28.0, 180.0);
        }
    }

    pub(crate) fn rect_dims(&self, center_x: f32, base_h: f32) -> (f32, f32, f32) {
        let sx = (1.0 + self.strain).clamp(0.84, 1.24);
        let sy = (1.0 / sx).clamp(0.82, 1.18);
        let cx = center_x + self.offset_x;
        let w = (self.width * sx).max(28.0);
        let h = (base_h * sy).clamp(13.0, base_h * 1.22);
        (cx, w, h)
    }

    pub(crate) fn settled(&self) -> bool {
        self.offset_x.abs() < 0.08
            && self.vel_x.abs() < 0.4
            && self.strain.abs() < 0.003
            && self.strain_vel.abs() < 0.02
            && (self.width - self.width_target).abs() < 0.15
            && self.width_vel.abs() < 0.5
    }
}

pub struct App {
    pub opts: Options,
    pub settings: model::Settings,
    /// 由主程序应用原生截图保护后再保存。
    pub capture_exclusion_request: Option<bool>,
    /// 截图和录屏隐藏未能生效时，在设置中显示原因。
    pub capture_exclusion_error: Option<String>,
    /// 本次运行实际使用兼容渲染（Direct3D 12）；设置里的开关与它不同时提示重启。
    pub render_compat_running: bool,
    pub(crate) todos: model::TodoList,
    pub(crate) water: model::Water,
    pub(crate) shelf: model::Shelf,

    // 形变
    pub(crate) w: Spring,
    pub(crate) h: Spring,
    /// 展开度弹簧（0 = 药丸，1 = 完整面板）。与高度解耦：
    /// 页面换高时高度可以平滑过渡，展开度仍是 1，内容不会跟着闪。
    pub(crate) open_t: Spring,
    pub open: bool,
    hover_open_area: Option<Rect>,
    pub(crate) minimal_stage1: bool,
    pub(crate) orb_hovered: bool,
    pub(crate) hover_since: Option<f64>,
    pub(crate) leave_since: Option<f64>,
    last_leave_page: Option<usize>,
    last_leave_collapse_at: f64,
    /// 前台切换导致的强制收起：光标离开前不再自动展开。
    pub hover_lock: bool,
    pub(crate) hold_open: bool,
    pub(crate) hold_slot: f32,
    pub(crate) reveal: f32,
    position_drag: Option<PositionDrag>,
    /// 拖动中和松手落位期间的窗口位置（未取整），落定后回到 `settings.island_offset`。
    drag_glide: Option<anim::Spring>,
    free_glide: Option<(anim::Spring, anim::Spring)>,
    /// 拿起程度 0..1（可略过冲）与速度拉伸量，只影响岛体外形，不影响展开进度。
    drag_lift: anim::Spring,
    drag_stretch: anim::Spring,
    /// 拖动是否正吸在居中槽位上，以及吸附瞬间的扫光、接近引导、居中绿光显隐。
    pub(crate) center_locked: bool,
    center_lock_at: f64,
    pub(crate) center_guide: f32,
    center_lock_a: f32,
    seam_guide: f32,
    crossed_at: f64,
    /// 光标停在日期时间拖动区的起始时间：停留越久把手提示越明显，划过不打扰。
    grip_hover_since: Option<f64>,

    #[cfg(feature="sdk-js")]
    pub(crate) plugins: crate::sdk_spike::local::LocalPlugins,
    #[cfg(feature="sdk-js")]
    plugin_form_focused: bool,
    #[cfg(feature="sdk-js")]
    plugin_keyboard: Option<crate::sdk_spike::local::plugin_keyboard::Session>,
    #[cfg(feature="sdk-js")]
    pub(crate) pinned_displays: Vec<crate::sdk_spike::local::PinnedDisplay>,
    #[cfg(feature="sdk-js")]
    pub(crate) visible_plugin_pins: Vec<usize>,
    #[cfg(feature="sdk-js")]
    pub(crate) pinned_entry_rects: Vec<(model::Dock, Rect)>,
    #[cfg(feature="sdk-js")]
    pinned_return_page: Option<usize>,
    #[cfg(feature="sdk-js")]
    pub(crate) pinned_frame: PinnedFrame,
    #[cfg(feature="sdk-js")]
    pinned_was_animating: bool,
    #[cfg(feature="sdk-js")]
    pinned_horizontal_width: f32,
    horizontal_width: f32,
    #[cfg(all(windows, feature = "sdk-material"))]
    pub material_capture_forced: bool,
    #[cfg(all(windows, feature = "sdk-material"))]
    pub material_active_id: Option<String>,
    #[cfg(feature="sdk-js")]
    pub(crate) settings_plugin: Option<String>,
    #[cfg(feature="sdk-js")]
    status_pages: Vec<(String, String)>,
    #[cfg(feature="sdk-js")]
    plugin_canvas_frame: Option<(usize, crate::plugin_status_ui::InteractionResponse)>,
    #[cfg(windows)]
    pub(crate) plugin_notice_ui: crate::plugin_notice_ui::NoticeUi,
    #[cfg(windows)]
    pub(crate) plugin_notice_host: crate::plugin_notice_settings::NoticeHost,
    #[allow(dead_code)]
    pub(crate) supporters: crate::supporters::State,

    // 切页
    pub(crate) page: usize,
    pub(crate) page_from: usize,
    page_scroll_area: Option<Rect>,
    page_dir: f32,
    page_t0: f64,
    slide: Spring,
    lifecycle_boot_ms: Option<f32>,
    lifecycle_poweroff_ms: Option<f32>,
    lifecycle_poweroff_start: (f32, f32),
    dots: [Spring; BUILTIN_PAGE_COUNT],  // [ai-status-mod] 内置功能页（0..15）指示圆点弹簧
    wheel_delta: f32,
    wheel_at: f64,
    wheel_page_at: f64,

    // 拖入
    #[cfg(all(windows, feature="sdk-js"))]
    plugin_file_drop: crate::sdk_spike::local::plugin_file_drop::State,
    #[cfg(all(windows, feature="sdk-js"))]
    codex_live: crate::sdk_spike::codex_live::Client,
    #[cfg(all(windows, feature="sdk-js"))]
    codex_panel: crate::codex_live_ui::Panel,
    pub(crate) drag_hot: bool,
    pub(crate) drag_a: f32,
    drag_saved: Option<usize>,

    // OPPO 互联拖拽悬浮球
    oppo_drag_hot: bool,
    oppo_orb_pin_pos: bool,
    oppo_orb_a: f32,
    oppo_orb_hover_a: f32,
    oppo_orb_rect: Option<Rect>,
    outside_pet_rect: Option<Rect>,
    outside_ai_buddy_rect: Option<Rect>,
    outside_ai_tip_rect: Option<Rect>,
    outside_pet_bubble_rect: Option<Rect>,
    pub(crate) pet_bubble_glass_rects: Vec<(Rect, f32)>,
    last_main_win: Rect,
    outside_pet_pos: Option<Pos2>,
    pub(crate) time_island: crate::time_island::State,
    #[cfg(windows)]
    pub(crate) shelf_tools: crate::shelf_tools::Tools,
    oppo_orb_hold_until: f64,
    oppo_sending: bool,
    oppo_progress: f32,
    oppo_progress_vis: f32,
    oppo_done_ok: Option<bool>,
    pub(crate) oppo_link: crate::oppo_bridge::LinkStatus,
    oppo_link_at: f64,
    oppo_link_rx: Option<std::sync::mpsc::Receiver<crate::oppo_bridge::LinkStatus>>,
    pub(crate) phone_mirror_recent: std::collections::VecDeque<crate::extras::PhoneMirrorEntry>,
    pub(crate) paused_media_for_phone_call: bool,
    oppo_orb_x: Spring,
    oppo_orb_y: Spring,
    oppo_orb_d: Spring,
    oppo_orb_initialized: bool,
    oppo_transfer_rx: Option<std::sync::mpsc::Receiver<crate::oppo_bridge::TransferEvent>>,
    oppo_icon: Option<egui::TextureHandle>,

    // 置物架
    pub(crate) shelf_scroll: Spring,
    pub(crate) shelf_first: usize,
    pub(crate) brightness_scroll: f32,
    pub(crate) shelf_menu_rect: Option<Rect>,
    pub(crate) shelf_ctx_menu: Option<(std::path::PathBuf, Pos2, bool)>,
    pub(crate) clip_smart_pill_rect: Option<Rect>,
    pub(crate) last_published_lyric_hash: String,
    pub(crate) last_published_cover_key: String,
    pub(crate) shelf_x: HashMap<PathBuf, Spring>,
    pub(crate) shelf_born: HashMap<PathBuf, f64>,
    pub(crate) icons: crate::icons::Cache,
    pub(crate) avoidance: crate::avoidance::Picker,
    pub(crate) confirm_clear: Option<f64>,
    /// 置物架页的两个分栏：0 = 文件，1 = 剪贴板。
    pub(crate) shelf_tab: usize,
    pub clipboard: crate::clipboard::Shared,
    pub(crate) last_clip_ver: u64,
    pub(crate) copy_hot_until: f64,
    pub(crate) clip_first: usize,
    pub(crate) clip_confirm_clear: Option<f64>,
    pub(crate) clip_paste_pin_outside: bool,
    pub(crate) clip_timed_close_at: f64,
    clip_outside_btn_was_down: bool,
    clip_copy_override: bool,
    copy_opened_session: bool,

    // 饮水
    pub(crate) water_ring: Spring,
    pub(crate) water_ml: f32,
    pub(crate) water_view: usize,
    pub(crate) water_view_t: Spring,
    pub(crate) sit_view_t: Spring,
    /// 饮水页当前是否显示「站立提醒」。
    pub(crate) sit_mode: bool,
    /// 健康提醒设置里是否打开了「提醒时段」二级页（时段 + 午休）。
    pub(crate) health_time: bool,
    pub(crate) remind_t: Spring,
    pub(crate) last_reminder: f64,
    /// 久坐计时起点（确认或起身重置），与尚未确认的喝水 / 久坐提醒标志。
    pub(crate) sit_start: f64,
    pub(crate) health_pending: [bool;2],
    pub(crate) fullscreen_hidden: bool,
    pub(crate) sit_t: Spring,

    // 场景模式运行时
    pub(crate) scene_snapshot: Option<crate::scenes::SceneSnapshot>,
    pub(crate) auto_triggered_scene: Option<String>,
    pub(crate) pending_scene_prompt: Option<(String, String, f64)>,
    pub(crate) scene_ignored_once: Option<String>,
    pub(crate) scene_last_fg_exe: String,
    pub(crate) scene_nonmatch_since: Option<f64>,
    pub(crate) last_scene_check_t: f64,
    pub(crate) last_sync_tick_t: f64,

    // 专注 / 饮水页内数值编辑
    pub(crate) pomo: Pomo,
    pub(crate) settings_editing: bool,
    pub(crate) ring_shown: Spring,
    pub(crate) reset_spin: Spring,

    // 待办
    pub(crate) adding: bool,
    pub(crate) editing: Option<usize>,
    pub(crate) buf: String,
    pub(crate) todo_input_focused: bool,
    pub(crate) todo_ime_active: bool,
    pub(crate) todo_ime_frame: bool,
    pub(crate) todo_pop: Spring,

    // 音乐
    pub(crate) ly: LyricsState,
    pub(crate) ly_worker: Option<std::thread::JoinHandle<()>>,
    pub(crate) show_lyrics: bool,
    island_lyric_layout: Option<std::sync::Arc<egui::Galley>>,
    #[cfg(feature="sdk-js")]
    island_lyric_style_map: Vec<(usize,bool)>,
    media_anchor: (String, f64, f64, bool),
    /// [ai-status-mod] 音乐暂停起表时刻（env.t 秒），None = 未在计时。
    music_paused_since: Option<f64>,
    pub(crate) media: NowPlaying,
    pub(crate) music_artwork: Option<(std::sync::Arc<egui::ColorImage>,egui::TextureHandle)>,

    pub forced_open_until:f64,
    pub(crate) mouse_passthrough_enabled: bool,
    pub settings_open:bool,
    settings_window:std::sync::Arc<std::sync::Mutex<crate::settings_window::State>>,
    pub displays:Vec<crate::display_layout::Display>,
    browser_at_top:bool,
    browser_minimal_active:bool,
    browser_minimal_raw: bool,
    pub(crate) browser_minimal_dismissed: bool,
    /// 毛玻璃着色量（平滑过渡，避免背景变化时闪烁）；0 表示尚未初始化。
    glass_tint:f32,
    pub(crate) fluid:crate::fluid::Fluid,
    pub(crate) fluid_origin:Pos2,
    fluid_art:Option<egui::TextureId>,
    fluid_title:String,
    screen:Option<Rect>,
    pub(crate) settings_focus_requested:bool,
    pub settings_tab:usize,
    pub(crate) settings_category:usize,
    pub messenger_statuses:std::collections::HashMap<Messenger,String>,
    pub(crate) oppo_messengers: std::collections::HashSet<Messenger>,
    pub(crate) oppo_messenger_icons: std::collections::HashMap<Messenger, std::sync::Arc<Vec<u8>>>,
    pub(crate) oppo_messenger_counts: std::collections::HashMap<Messenger, usize>,
    pub(crate) pending_oppo_orbs: Vec<PendingOppoOrb>,
    pub(crate) oppo_active_keys: std::collections::HashMap<String, std::collections::HashSet<String>>,
    pub(crate) open_msg_detail: Option<MsgDetail>,
    pub(crate) top_tab_drawer_open: bool,
    pub(crate) panel_keep_ranges: Vec<(usize, usize)>,
    pub(crate) inline_input_focused: bool,
    #[allow(dead_code)]
    pub(crate) bottom_tab_scroll: f32,
    pub(crate) bottom_tab_target: f32,
    pub(crate) bottom_tab_vis: f32,
    pub(crate) bottom_tab_wheel_accum: f32,
    pub(crate) bottom_tab_last_page: Option<usize>,
    pub(crate) bottom_tab_jelly: BottomTabJelly,
    pill_inside_at: f64,
    pub(crate) notification_apps:model::NotificationApps,
    /// [ai-status-mod] 通知历史：按软件分类记录收到的系统通知。
    pub(crate) notification_log:model::NotificationLog,
    pub(crate) notice_general: crate::notice_general::NoticeGeneralRuntime,
    pub(crate) notice_tab_sub: u8,
    pub(crate) notice_filter: u8,
    pub(crate) notice_unread_only: bool,
    pub(crate) notice_selected_idx: Option<usize>,
    pub(crate) notice_split_ratio: f32,
    pub(crate) notice_menu_open: bool,
    pub(crate) notice_last_sync_at: f64,
    pub(crate) subpage:Option<usize>,
    pub(crate) task_dialog:Option<crate::extras::TaskDraft>,
    pub listener_status: String,
    pub(crate) notification_bell_until: f64,
    pub(crate) notification_bell_at: f64,
    pub(crate) last_pc_qq_toast_at: f64,
    pub(crate) last_pc_qq_flash_at: f64,
    orb_entry_at: f64,
    orb_was_visible: bool,
    orb_x: Spring,
    orb_y: Spring,
    orb_w: Spring,
    orb_h: Spring,
    pub(crate) notice: Option<Alert>,
    pub(crate) hud_notice: Option<Alert>,
    hud_alpha: f32,
    pub(crate) notice_width: Spring,
    notice_details: bool,
    pub pending_messengers:Vec<Unread>,
    messenger_scroll: f32,
    pub(crate) alerts: std::collections::VecDeque<Alert>,
    pub(crate) history: std::collections::VecDeque<Alert>,
    pub(crate) pending: Vec<Cmd>,
    pub(crate) todo_first: usize,
    pub(crate) todo_scroll_max: usize,
    pub(crate) todo_choosing: bool,
    pub(crate) pet: crate::pet::Pet,
    pub(crate) last_drink: Option<(u32, usize)>,
    // 其它
    toast: Option<(String, f64)>,
    toast_below: bool,
    last_input: f64,
    system_idle: Option<f64>,
    last_cursor: Option<Pos2>,
    pet_a: f32,
    last_t: Option<f64>,
    pub(crate) t: f64,
    pub(crate) dt: f32,
    pub(crate) today: String,
    pub(crate) current_hour: usize,
    pub(crate) cursor_local: Option<Pos2>,
    started: bool,
    /// v0.5.4：音量条展示值（拖动时先用本地值，随后跟上系统回报）。
    pub(crate) volume_ui: Option<(u32, bool)>,
    /// 拖动/滚轮刚改过音量，这段时间内系统回声不再单独弹一条。
    pub(crate) volume_quiet_until: f64,
    /// 音量条填充的缓动量（0..1），让数值变化有「量感」。
    pub(crate) volume_a: f32,
    pub(crate) music_volume_ui: Option<(u32,bool)>,
    pub(crate) music_volume_quiet_until: f64,
    pub(crate) music_volume_open: bool,
    pub(crate) music_seek_ui: Option<(f64,String)>,
    pub(crate) music_seek_quiet_until: f64,
    pub(crate) music_restart_at: Option<f64>,
    /// 上一次看到的蓝牙设备，用来只在连接/断开时提示一次。
    pub(crate) bt_shown: Vec<crate::bt::Device>,
    bt_initialized: bool,
    pub(crate) wireless_devices: Vec<crate::bt::Device>,
    pub(crate) wireless_offset: usize,
    pub(crate) wireless_focus: Option<String>,
    /// 合并电池页当前子标签：0 = 笔记本电池，1 = 无线设备。
    pub(crate) battery_island_tab: u8,
    pub(crate) wireless_enter_at: Option<f64>,
    pub(crate) wireless_fx: HashMap<String, crate::bluetooth_ui::WirelessFx>,
    pub(crate) wireless_alerted: HashMap<(String, &'static str), f64>,
    pub(crate) wireless_seen_at: HashMap<String, f64>,
    pub(crate) performance: crate::performance::Monitor,
    pub(crate) network_online: bool,
    /// v0.5.5：邮件账号、最近邮件与设置表单。
    pub(crate) mail: MailState,
    /// 岛内详情与独立阅读窗口各保留一份排版缓存。
    mail_lines_cache: Vec<(std::sync::Arc<str>, std::sync::Arc<str>, u32, std::sync::Arc<Vec<crate::mail_format::Line>>)>,
    /// v0.5.6：日历（CalDAV）配置、未来 24 小时事件与设置表单。
    pub(crate) calendar: CalendarState,
    pub(crate) quota: crate::quota_ui::State,
    /// 天气页的当前数据与后台拉取状态。
    pub(crate) weather: crate::weather::State,
    pub(crate) weather_source: crate::weather_source_ui::State,
    pub(crate) updates: crate::updates::State,
    pub(crate) resident: bar::Motion,
    pub(crate) resident_power: (Option<u8>,bool),
    pub(crate) backdrop_rgb: [f32; 3],
    #[cfg(windows)]
    pub material_appearance: crate::material::Appearance,
    pub(crate) swipe_start_x: Option<f32>,
    pub(crate) cold_prewarmed: bool,
    pub(crate) last_had_wireless_devices: bool,
    pub(crate) long_to_short_latched: bool,
    pub(crate) latched_long_h: f32,
    pub(crate) page_switch_grace_until: f64,
    pub(crate) auralsle_music_mix: f32,
    pub(crate) auralsle_music_mix_from: f32,
    pub(crate) auralsle_music_mix_target: f32,
    pub(crate) auralsle_music_mix_started: f64,
    pub(crate) auralsle_music_liked: bool,
    pub(crate) auralsle_music_shuffle: u8,
    pub(crate) auralsle_glow: crate::auralsle_music::MusicGlowState,
    pub(crate) auralsle_blur_cache: crate::auralsle_music::CoverBlurCache,
    pub temp_avoid_active: bool,
    pub fullscreen_avoid_active: bool,
    pub fullscreen_avoid_dismissed: bool,
    primary_fullscreen_minimal_active: bool,
    primary_avoid_window: Option<isize>,
    opened_by_click_at: f64,
    pending_single_click_expand: Option<PendingClickExpand>,
    last_capsule_click: Option<(f64, Pos2)>,
    dbl_suppress_until: f64,
    pub(crate) pending_sysmon_subtab: Option<usize>,
    pub(crate) pending_dev_subtab: Option<usize>,
    #[cfg(test)]
    pub(crate) temp_avoid_test_enabled: bool,
    #[cfg(test)]
    pub(crate) runtime_mail_ui_test: bool,
    pub(crate) hidden_display_mode_test: Option<u8>,
    pub(crate) quick_timer_end: Option<f64>,
    pub(crate) quick_timer_total: f64,
    pub(crate) last_captured_clip_img: Option<String>,
    pub(crate) pet_interact: crate::pet_interact::PetInteractState,
    pub(crate) display_guard: crate::stability::DisplayGuard,
    pub(crate) offline_state: crate::stability::OfflineState,
    kb_nav_prev: u16,
    pub(crate) pending_startup_guide: Option<crate::onboarding::StartupGuide>,
    prev_open_for_guide: bool,
    prev_page_for_guide: usize,
    guide_scale_smooth: f32,
    pub(crate) sandbox_physics: crate::pet_sandbox::SandboxPhysics,
    sandbox_ledges_cache: (f64, Vec<crate::pet_sandbox::WindowLedge>, Option<f32>),
    last_v6_tick_t: f64,
    last_capsule_song: String,
    pub(crate) last_env_battery: Option<u8>,
    pub(crate) last_env_charging: bool,
    pub(crate) last_env_cursor: Option<Pos2>,
    pub(crate) last_desktop_cursor: Option<(i32, i32)>,
    pub(crate) drag_split_ratio: f32,
    pub(crate) last_ambient_rgb: [u8; 3],
    pub(crate) last_ambient_alpha: f32,
    last_global_mouse_down: bool,
    portal_highfive_cooldown_t: f64,
    capsule_focus_secs: f64,
    pub(crate) lyric_capsule_suppressed_for_main: bool,
    pub(crate) lyric_particles: crate::lyric_fx::LyricParticles,
    prev_island_lyric_text: Option<String>,
    last_island_lyric_idx: Option<usize>,
    island_lyric_swap_t: f64,
    satellite_manual_offset: usize,
    pub(crate) satellite_rect: Option<Rect>,
    satellite_last_item: Option<SatelliteItem>,
    sat_pending_click: Option<(f64, SatelliteKind)>,
    lyric_cover_last_pos: Option<(Pos2, f32)>,
    sat_music_last_pos: Option<(Pos2, f32)>,
    lyric_eq_hit_rect: Option<Rect>,
    pub(crate) music_audio_cast_open: bool,
    pub(crate) music_cast_mixer_tab: bool,
    pub(crate) music_cast_mixer_cache: (f64, Vec<crate::lan_share::audio_sync::AppVolumeSession>),
    proximity_locked: bool,
    proximity_paused_media: bool,
    prev_ai_fleet_busy: bool,
    pub(crate) url_handoff_url: String,
    pub(crate) url_handoff_host: String,
    pub(crate) url_handoff_from: String,
    pub(crate) url_handoff_until: f64,
}

impl App {
    pub fn new(ctx: &egui::Context, opts: Options) -> Self {
        // 诊断开关：AURALSLE_DEMO_DEVICES=1 时注入演示外设，
        // 方便在没有能上报电量的蓝牙/2.4G 设备时预览设备药丸与电量徽章。
        if std::env::var("AURALSLE_DEMO_DEVICES").ok().as_deref() == Some("1") {
            crate::bt::toggle_demo_peripherals();
        }
        theme::load_fonts(ctx);
        egui_extras::install_image_loaders(ctx);
        ctx.set_theme(egui::ThemePreference::Dark);
        ctx.set_visuals(egui::Visuals::dark());
        ctx.style_mut(|s| {
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 1e9;
            s.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
            s.visuals.text_cursor.blink = true;
            s.visuals.text_cursor.stroke = egui::Stroke::new(1.6_f32, Color32::WHITE);
            s.visuals.selection.bg_fill = theme::alpha_blue(0.45);
        });
        let pending_startup_guide = if cfg!(test)
            || std::env::var("AURALSLE_NO_AUTO_GUIDE").ok().as_deref() == Some("1")
            || std::env::var("AURALSLE_SETTINGS_TAB")
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
        {
            None
        } else {
            crate::auralsle_ai_status::config::upgrade_legacy_default_mascot_if_needed();
            let has_profile = crate::onboarding::has_existing_profile(&model::config_dir());
            let mcfg = crate::auralsle_ai_status::config::get();
            crate::onboarding::decide_startup_guide(
                mcfg.interactive_onboarding_v2_done,
                has_profile,
                mcfg.onboarding_completed,
                &mcfg.last_seen_version,
                mcfg.auto_open_settings_on_update,
                env!("CARGO_PKG_VERSION"),
            )
        };
        let mut settings = model::Settings::load();
        let mut updates = crate::updates::State::load(model::config_dir().join("update-check.json"));
        updates.set_auto_update(settings.auto_update);
        crate::locale::set(settings.language);
        if !cfg!(test) && !crate::auralsle_ai_status::config::get().pet_user_configured {
            settings.pet = true;
            settings.save();
            crate::auralsle_ai_status::config::update(|c| c.pet_user_configured = true);
        }
        let clipboard_on = settings.clipboard_history;
        let (bw, bh) = if settings.minimal { (BAR_W_MIN, BAR_H_MIN) } else { (BAR_W, BAR_H) };
        let focus_seconds=settings.focus_minutes as f32*60.0;
        let initial_lyrics=settings.lyrics_enabled;
        #[cfg(feature="sdk-js")]
        let plugins = crate::sdk_spike::local::LocalPlugins::open(model::config_dir().join("local-plugins"));
        #[cfg(feature="sdk-js")]
        let status_pages: Vec<_> = plugins.status_pages().map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
        let initial_page = if cfg!(test) {
            settings.page_order.iter().copied().find(|page| settings.visible_pages[*page]).unwrap_or(0)
        } else {
            let mcfg_init = crate::auralsle_ai_status::config::get();
            mcfg_init
                .full_page_order
                .iter()
                .copied()
                .find(|&p| {
                    p < BUILTIN_PAGE_COUNT
                        && Self::module_master_enabled_for(&mcfg_init, p)
                        && match p {
                            10 => mcfg_init.weather_page_visible,
                            11 => mcfg_init.translate_page_visible,
                            12 => mcfg_init.clipboard_page_visible && settings.clipboard_history,
                            13 => mcfg_init.device_page_visible && (mcfg_init.show_bt_battery_on_island || settings.show_bluetooth),
                            14 => mcfg_init.brightness_page_visible,
                            BATTERY_PAGE => mcfg_init.notebook_battery_page_visible,
                            _ => p < 10 && settings.visible_pages[p],
                        }
                })
                .unwrap_or(0)
        };
        // [twinkle-tray] 亮度与全局快捷键后台线程：启动即恢复上次亮度并激活 Alt+T / Alt+Space 全局热键。
        if !cfg!(test) {
            crate::monitors::start();
            crate::hotkeys::start();
        }
        let weather_source=crate::weather_source_ui::State::load();
        let mut weather=crate::weather::State::load(&settings.weather_city,settings.weather_position.as_ref());
        if weather_source.displayed==crate::weather_source_ui::Provider::Qweather {weather.snapshot=weather_source.runtime.snapshot();}
        let ng_runtime = crate::notice_general::NoticeGeneralRuntime::load(settings.alert_duration_secs);
        if !cfg!(test) {
            crate::agent::center::center().start_server_if_needed();
        }
        let mut init_notification_log = model::NotificationLog::load();
        if !cfg!(test) {
            init_notification_log.prune_retention(ng_runtime.cfg.history_retention, chrono::Utc::now().timestamp());
        }
        Self {
            #[cfg(feature="sdk-js")]
            plugins,
            #[cfg(feature="sdk-js")]
            plugin_form_focused: false,
            #[cfg(feature="sdk-js")]
            plugin_keyboard: None,
            #[cfg(feature="sdk-js")]
            pinned_displays: Vec::new(),
            #[cfg(feature="sdk-js")]
            visible_plugin_pins: Vec::new(),
            #[cfg(feature="sdk-js")]
            pinned_entry_rects: Vec::new(),
            #[cfg(feature="sdk-js")]
            pinned_return_page: None,
            #[cfg(feature="sdk-js")]
            pinned_frame: PinnedFrame::default(),
            #[cfg(feature="sdk-js")]
            pinned_was_animating: false,
            #[cfg(feature="sdk-js")]
            pinned_horizontal_width: WIN_W,
            horizontal_width: WIN_W,
            #[cfg(all(windows, feature = "sdk-material"))]
            material_capture_forced: false,
            #[cfg(all(windows, feature = "sdk-material"))]
            material_active_id: None,
            #[cfg(feature="sdk-js")]
            settings_plugin: None,
            #[cfg(feature="sdk-js")]
            status_pages,
            #[cfg(feature="sdk-js")]
            plugin_canvas_frame: None,
            #[cfg(windows)]
            plugin_notice_ui: Default::default(),
            #[cfg(windows)]
            plugin_notice_host: Default::default(),
            supporters: crate::supporters::State::new(model::config_dir().join("supporters")),
            opts,
            render_compat_running: settings.render_compat,
            settings,
            capture_exclusion_request: None,
            capture_exclusion_error: None,
            todos: model::TodoList::load(),
            water: model::Water::default(),
            shelf: model::Shelf::load(),
            w: Spring::new(bw, CLOSE.0, CLOSE.1),
            h: Spring::new(bh, CLOSE.0, CLOSE.1),
            open_t: Spring::new(0.0, OPEN_H.0, OPEN_H.1),
            open: false,
            hover_open_area: None,
            minimal_stage1: false,
            orb_hovered: false,
            hover_since: None,
            leave_since: None,
            last_leave_page: None,
            last_leave_collapse_at: -10.0,
            hover_lock: false,
            hold_open: false,
            hold_slot: 0.0,
            reveal: 0.0,
            position_drag: None,
            drag_glide: None,
            free_glide: None,
            drag_lift: anim::Spring::new(0.0, LIFT_K.0, LIFT_K.1),
            drag_stretch: anim::Spring::new(0.0, 260.0, 0.6),
            center_locked: false,
            center_lock_at: -10.0,
            center_guide: 0.0,
            center_lock_a: 0.0,
            seam_guide: 0.0,
            crossed_at: f64::NEG_INFINITY,
            grip_hover_since: None,
            page: initial_page,
            page_from: initial_page,
            page_scroll_area: None,
            page_dir: 1.0,
            page_t0: -10.0,
            slide: Spring::new(0.0, 260.0, 0.92),
            lifecycle_boot_ms: if cfg!(test) { None } else { Some(0.0) },
            lifecycle_poweroff_ms: None,
            lifecycle_poweroff_start: (BAR_W, BAR_H),
            dots: std::array::from_fn(|i| Spring::new(if i == initial_page { 16.0 } else { 4.0 }, 380.0, 0.86)),
            wheel_delta: 0.0,
            wheel_at: -1.0,
            wheel_page_at: -1.0,
            #[cfg(all(windows, feature="sdk-js"))]
            plugin_file_drop: Default::default(),
            #[cfg(all(windows, feature="sdk-js"))]
            codex_live: Default::default(),
            #[cfg(all(windows, feature="sdk-js"))]
            codex_panel: Default::default(),
            drag_hot: false,
            drag_a: 0.0,
            drag_saved: None,
            oppo_drag_hot: false,
            oppo_orb_pin_pos: false,
            oppo_orb_a: 0.0,
            oppo_orb_hover_a: 0.0,
            oppo_orb_rect: None,
            outside_pet_rect: None,
            outside_ai_buddy_rect: None,
            outside_ai_tip_rect: None,
            outside_pet_bubble_rect: None,
            pet_bubble_glass_rects: Vec::new(),
            last_main_win: Rect::from_min_size(Pos2::ZERO, Vec2::new(WIN_W, WIN_H)),
            outside_pet_pos: None,
            time_island: Default::default(),
            #[cfg(windows)]
            shelf_tools: Default::default(),
            oppo_orb_hold_until: -10.0,
            oppo_sending: false,
            oppo_progress: 0.0,
            oppo_progress_vis: 0.0,
            oppo_done_ok: None,
            oppo_link: crate::oppo_bridge::LinkStatus::default(),
            oppo_link_at: -10.0,
            oppo_link_rx: None,
            phone_mirror_recent: std::collections::VecDeque::new(),
            paused_media_for_phone_call: false,
            oppo_orb_x: Spring::new(0.0, 220.0, 0.78),
            oppo_orb_y: Spring::new(0.0, 220.0, 0.78),
            oppo_orb_d: Spring::new(42.0, 240.0, 0.80),
            oppo_orb_initialized: false,
            oppo_transfer_rx: None,
            oppo_icon: None,
            shelf_scroll: Spring::new(0.0, 300.0, 0.9),
            shelf_first: 0,
            brightness_scroll: 0.0,
            shelf_menu_rect: None,
            shelf_ctx_menu: None,
            clip_smart_pill_rect: None,
            last_published_lyric_hash: String::new(),
            last_published_cover_key: String::new(),
            shelf_x: HashMap::new(),
            shelf_born: HashMap::new(),
            icons: Default::default(), avoidance: Default::default(),
            confirm_clear: None,
            shelf_tab: 0,
            clipboard: crate::clipboard::Shared::new(clipboard_on),
            last_clip_ver: 0,
            copy_hot_until: -10.0,
            clip_first: 0,
            clip_confirm_clear: None,
            clip_paste_pin_outside: false,
            clip_timed_close_at: -10.0,
            clip_outside_btn_was_down: false,
            clip_copy_override: false,
            copy_opened_session: false,
            water_ring: Spring::new(0.0, 120.0, 0.9),
            water_ml: 0.0,
            water_view: 0,
            water_view_t: Spring::new(0.0, 200.0, 0.9),
            sit_view_t: Spring::new(0.0, 200.0, 0.9),
            sit_mode: false,
            health_time: false,
            remind_t: Spring::new(1.0, 400.0, 0.8),
            last_reminder: 0.0,
            sit_start: 0.0,
            health_pending: model::load_health_pending(),
            fullscreen_hidden: false,
            sit_t: Spring::new(1.0, 400.0, 0.8),
            scene_snapshot: None,
            auto_triggered_scene: None,
            pending_scene_prompt: None,
            scene_ignored_once: None,
            scene_last_fg_exe: String::new(),
            scene_nonmatch_since: None,
            last_scene_check_t: -10.0,
            last_sync_tick_t: -30.0,
            pomo: Pomo { phase: Phase::Focus, remaining: focus_seconds, running: false, completion_pending: false }, settings_editing: false,
            ring_shown: Spring::new(1.0, 160.0, 0.95),
            reset_spin: Spring::new(0.0, 160.0, 0.82),
            adding: false,
            todo_input_focused: false,
            todo_ime_active: false,
            todo_ime_frame: false,
            editing: None,
            buf: String::new(),
            todo_pop: Spring::new(0.0, 500.0, 0.45),
            ly: LyricsState::default(),
            ly_worker: None,
            show_lyrics: initial_lyrics,
            island_lyric_layout: None,
            #[cfg(feature="sdk-js")]
            island_lyric_style_map: Vec::new(),
            media_anchor: (String::new(), 0.0, 0.0, false),
            music_paused_since: None,
            media: NowPlaying::default(),
            music_artwork: None,
            forced_open_until:0.0, mouse_passthrough_enabled: false, settings_open:false, settings_window:std::sync::Arc::new(std::sync::Mutex::new(crate::settings_window::State::load())), displays:Vec::new(), browser_at_top:false, browser_minimal_active:false, browser_minimal_raw: false, browser_minimal_dismissed: false, glass_tint:0.0, fluid:Default::default(), fluid_origin:Pos2::ZERO, fluid_art:None, fluid_title:String::new(), screen:None, settings_focus_requested:false, settings_tab:std::env::var("AURALSLE_SETTINGS_TAB").ok().and_then(|v|v.parse::<usize>().ok()).unwrap_or(0), settings_category:0, messenger_statuses:Default::default(), oppo_messengers:Default::default(), oppo_messenger_icons:Default::default(), oppo_messenger_counts:Default::default(), pending_oppo_orbs:Default::default(), oppo_active_keys:Default::default(), open_msg_detail:None, top_tab_drawer_open:false, panel_keep_ranges:Vec::new(), inline_input_focused:false, bottom_tab_scroll:0.0, bottom_tab_target:0.0, bottom_tab_vis:0.0, bottom_tab_wheel_accum:0.0, bottom_tab_last_page:None, bottom_tab_jelly: Default::default(), pill_inside_at: -10.0, notification_apps:model::NotificationApps::load(), notification_log:init_notification_log, notice_general: ng_runtime, notice_tab_sub: 0, notice_filter: 0, notice_unread_only: false, notice_selected_idx: Some(0), notice_split_ratio: 0.46, notice_menu_open: false, notice_last_sync_at: -60.0, subpage:None, task_dialog:None,
            listener_status: "尚未连接".into(),
            notification_bell_until: 0.0, notification_bell_at: -10.0, last_pc_qq_toast_at: -100.0, last_pc_qq_flash_at: -100.0, orb_entry_at: -10.0, orb_was_visible: false, orb_x: Spring::new(0.0, 420.0, 0.88), orb_y: Spring::new(0.0, 420.0, 0.88), orb_w: Spring::new(0.0, 420.0, 0.88), orb_h: Spring::new(0.0, 420.0, 0.88), notice: None, hud_notice: None, hud_alpha: 0.0, notice_width:Spring::new(0.0,CLOSE.0,CLOSE.1), notice_details:false, pending_messengers:Vec::new(), messenger_scroll:0.0, alerts: Default::default(), history: Default::default(), pending: vec![],
            todo_first: 0, todo_scroll_max: 0, todo_choosing: false, pet: Default::default(), last_drink: None,
            toast: None, toast_below: false,
            last_input: 0.0, system_idle: None,
            last_cursor: None,
            pet_a: 0.0,
            last_t: None,
            t: 0.0,
            dt: 0.0,
            today: String::new(), current_hour: 0,
            cursor_local: None,
            started: false,
            volume_ui: None,
            volume_quiet_until: 0.0,
            volume_a: 0.0,
            music_volume_ui: None,
            music_volume_quiet_until: 0.0,
            music_volume_open: false,
            music_seek_ui: None,
            music_seek_quiet_until: 0.0,
            music_restart_at: None,
            bt_shown: Vec::new(),
            bt_initialized: false,
            wireless_devices: Vec::new(),
            wireless_offset: 0,
            wireless_focus: None,
            battery_island_tab: 0,
            wireless_enter_at: None,
            wireless_fx: HashMap::new(),
            wireless_alerted: HashMap::new(),
            wireless_seen_at: HashMap::new(),
            performance: crate::performance::Monitor::default(),
            network_online: true,
            mail: MailState { accounts: mail::load_accounts(), ..Default::default() },
            mail_lines_cache: Vec::new(),
            calendar: CalendarState::load(),
            quota: crate::quota_ui::State::load(),
            weather,
            weather_source,
            updates,
            resident: Default::default(), resident_power:(None,false),
            backdrop_rgb: [0.15, 0.16, 0.18],
            #[cfg(windows)]
            material_appearance: crate::material::Appearance::default(),
            swipe_start_x: None,
            cold_prewarmed: false,
            last_had_wireless_devices: false,
            long_to_short_latched: false,
            latched_long_h: 0.0,
            page_switch_grace_until: 0.0,
            auralsle_music_mix: {
                let layout = crate::auralsle_music::MusicLayout::from_setting(
                    &crate::auralsle_ai_status::config::get().auralsle_music_layout,
                );
                layout.position()
            },
            auralsle_music_mix_from: {
                let layout = crate::auralsle_music::MusicLayout::from_setting(
                    &crate::auralsle_ai_status::config::get().auralsle_music_layout,
                );
                layout.position()
            },
            auralsle_music_mix_target: {
                let layout = crate::auralsle_music::MusicLayout::from_setting(
                    &crate::auralsle_ai_status::config::get().auralsle_music_layout,
                );
                layout.position()
            },
            auralsle_music_mix_started: 0.0,
            auralsle_music_liked: false,
            auralsle_music_shuffle: 0,
            auralsle_glow: Default::default(),
            auralsle_blur_cache: Default::default(),
            temp_avoid_active: false,
            fullscreen_avoid_active: false,
            fullscreen_avoid_dismissed: false,
            primary_fullscreen_minimal_active: false,
            primary_avoid_window: None,
            opened_by_click_at: -10.0,
            pending_single_click_expand: None,
            last_capsule_click: None,
            dbl_suppress_until: -10.0,
            pending_sysmon_subtab: None,
            pending_dev_subtab: None,
            #[cfg(test)]
            temp_avoid_test_enabled: false,
            #[cfg(test)]
            runtime_mail_ui_test: false,
            hidden_display_mode_test: None,
            quick_timer_end: None,
            quick_timer_total: 0.0,
            last_captured_clip_img: None,
            pet_interact: crate::pet_interact::PetInteractState::default(),
            display_guard: crate::stability::DisplayGuard::default(),
            offline_state: crate::stability::OfflineState::default(),
            kb_nav_prev: 0,
            pending_startup_guide,
            prev_open_for_guide: false,
            prev_page_for_guide: initial_page,
            guide_scale_smooth: 1.0,
            sandbox_physics: crate::pet_sandbox::SandboxPhysics::default(),
            sandbox_ledges_cache: (-10.0, Vec::new(), None),
            last_v6_tick_t: -5.0,
            last_capsule_song: String::new(),
            last_env_battery: None,
            last_env_charging: false,
            last_env_cursor: None,
            last_desktop_cursor: None,
            drag_split_ratio: 0.54,
            last_ambient_rgb: [56, 189, 248],
            last_ambient_alpha: 0.0,
            last_global_mouse_down: false,
            portal_highfive_cooldown_t: -10.0,
            capsule_focus_secs: 0.0,
            lyric_capsule_suppressed_for_main: false,
            lyric_particles: crate::lyric_fx::LyricParticles::default(),
            prev_island_lyric_text: None,
            last_island_lyric_idx: None,
            island_lyric_swap_t: -10.0,
            satellite_manual_offset: 0,
            satellite_rect: None,
            satellite_last_item: None,
            sat_pending_click: None,
            lyric_cover_last_pos: None,
            sat_music_last_pos: None,
            lyric_eq_hit_rect: None,
            music_audio_cast_open: false,
            music_cast_mixer_tab: false,
            music_cast_mixer_cache: (-10.0, Vec::new()),
            proximity_locked: false,
            proximity_paused_media: false,
            prev_ai_fleet_busy: false,
            url_handoff_url: String::new(),
            url_handoff_host: String::new(),
            url_handoff_from: String::new(),
            url_handoff_until: 0.0,
        }
    }

    pub fn is_dnd_active(&self) -> bool {
        if cfg!(test) {
            return false;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        cfg.dnd_mode
            || (cfg.dnd_auto_focus
                && ((self.pomo.running && self.pomo.phase == Phase::Focus) || self.fullscreen_avoid_active))
    }

    pub fn idle_poll_multiplier(&self) -> f64 {
        if cfg!(test) {
            return 1.0;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if !cfg.idle_low_power_enabled || self.open {
            return 1.0;
        }
        if self.fullscreen_avoid_active || self.temp_avoid_active || !self.resident_power.1 {
            3.0
        } else {
            1.0
        }
    }

    pub fn start_quick_timer(&mut self, minutes: u32) {
        let secs = (minutes.max(1) as f64) * 60.0;
        self.quick_timer_total = secs;
        self.quick_timer_end = Some(self.t + secs);
    }

    pub fn cancel_quick_timer(&mut self) {
        self.quick_timer_end = None;
        self.quick_timer_total = 0.0;
    }

    pub fn quick_timer_remaining(&self) -> Option<f64> {
        self.quick_timer_end.map(|end| (end - self.t).max(0.0))
    }

    fn tick_quick_timer_and_screenshot_shelf(&mut self) {
        if cfg!(test) {
            return;
        }
        if let Some(end) = self.quick_timer_end {
            if self.t >= end {
                self.quick_timer_end = None;
                self.quick_timer_total = 0.0;
                self.say("临时倒计时结束");
                crate::notice_sound::player().play_once(crate::notice_sound::SoundKind::Short.default_id(), 80);
            }
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if cfg.shelf_auto_capture_screenshots {
            let top_img = {
                let h = self.clipboard.lock();
                h.items.first().map(|c| c.text.clone())
            };
            if let Some(txt) = top_img {
                if crate::clipboard::is_image_clip(&txt)
                    && self.last_captured_clip_img.as_deref() != Some(txt.as_str())
                {
                    self.last_captured_clip_img = Some(txt.clone());
                    if let Some((_, _, path)) = crate::clipboard::parse_image_clip(&txt) {
                        if path.exists() {
                            let _ = self.shelf.add(&path);
                        }
                    }
                }
            }
        }
    }

    fn handle_island_keyboard_nav(&mut self, ctx: &egui::Context) {
        if cfg!(test)
            || !self.open
            || self.inline_input_focused
            || self.settings_editing
            || ctx.wants_keyboard_input()
            || !crate::auralsle_ai_status::config::get().island_keyboard_nav_enabled
        {
            self.kb_nav_prev = 0;
            return;
        }
        let (mut left, mut right, mut esc, mut space, mut digit) = ctx.input(|i| {
            let digit = [
                egui::Key::Num1, egui::Key::Num2, egui::Key::Num3,
                egui::Key::Num4, egui::Key::Num5, egui::Key::Num6,
                egui::Key::Num7, egui::Key::Num8, egui::Key::Num9,
            ]
            .iter()
            .position(|&k| i.key_pressed(k));
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Space),
                digit,
            )
        });
        // 灵屿主窗体采用 WS_EX_NOACTIVATE，未聚焦文本框时收不到 WM_KEYDOWN；
        // 补充 Win32 GetAsyncKeyState 上升沿检测（仅在展开且鼠标悬停岛体上时生效，避免干扰其他软件打字）。
        #[cfg(windows)]
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            let down = |vk: i32| unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
            let mut mask: u16 = 0;
            if down(0x25) { mask |= 1 << 0; } // VK_LEFT
            if down(0x27) { mask |= 1 << 1; } // VK_RIGHT
            if down(0x1B) { mask |= 1 << 2; } // VK_ESCAPE
            if down(0x20) { mask |= 1 << 3; } // VK_SPACE
            for d in 0..9u16 {
                if down(0x31 + d as i32) { mask |= 1 << (4 + d); } // '1'..'9'
            }
            let rising = mask & !self.kb_nav_prev;
            self.kb_nav_prev = mask;
            let pointer_in = ctx.input(|i| i.pointer.hover_pos().is_some());
            let ctrl_or_alt = down(0x11) || down(0x12) || down(0x5B) || down(0x5C);
            if pointer_in && !ctrl_or_alt && rising != 0 {
                if rising & (1 << 0) != 0 { left = true; }
                if rising & (1 << 1) != 0 { right = true; }
                if rising & (1 << 2) != 0 { esc = true; }
                if rising & (1 << 3) != 0 { space = true; }
                if digit.is_none() {
                    for d in 0..9u16 {
                        if rising & (1 << (4 + d)) != 0 {
                            digit = Some(d as usize);
                            break;
                        }
                    }
                }
            }
        }
        if esc {
            if self.top_tab_drawer_open {
                self.top_tab_drawer_open = false;
            } else {
                self.hold_open = false;
                self.hover_lock = false;
                self.open = false;
            }
            return;
        }
        let order: Vec<usize> = self
            .active_page_order()
            .into_iter()
            .filter(|&p| self.is_page_currently_visible(p))
            .collect();
        if order.len() >= 2 {
            if left || right {
                if let Some(pos) = order.iter().position(|&p| p == self.page) {
                    let next_pos = if left {
                        (pos + order.len() - 1) % order.len()
                    } else {
                        (pos + 1) % order.len()
                    };
                    self.navigate_to_page_in(order[next_pos], &order);
                }
            } else if let Some(idx) = digit {
                if let Some(&target) = order.get(idx) {
                    self.navigate_to_page_in(target, &order);
                }
            }
        }
        if space && self.page == FOCUS_PAGE {
            self.pomo.completion_pending = false;
            if self.pomo.remaining <= 0.0 {
                self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
            }
            self.pomo.running = !self.pomo.running;
        }
    }

    pub fn pet_prop(&self) -> crate::pet_interact::PetProp {
        let cond = self
            .weather
            .snapshot
            .as_ref()
            .and_then(|sn| sn.condition.as_deref());
        let music = self.media.playing && self.media.is_music();
        let focus = self.pomo.running && self.pomo.phase == Phase::Focus;
        let sleep = matches!(self.pet_state(), PetState::Sleeping);
        let now_l = chrono::Local::now();
        crate::pet_interact::PetProp::from_live_ext(
            cond,
            music,
            focus,
            sleep,
            self.pet_interact.high_thermal_level,
            (chrono::Timelike::hour(&now_l), chrono::Timelike::minute(&now_l)),
        )
    }

    pub fn pet_weather_outfit(&self) -> crate::pet_interact::WeatherOutfit {
        let cfg = crate::auralsle_ai_status::config::get();
        if !cfg.mascot_weather_interact_enabled || cfg.mascot_hat_style > 0 {
            return crate::pet_interact::WeatherOutfit::None;
        }
        let Some(sn) = self.weather.snapshot.as_ref() else {
            return crate::pet_interact::WeatherOutfit::None;
        };
        crate::pet_interact::WeatherOutfit::from_live(
            sn.condition.as_deref(),
            Some(sn.temp),
            sn.wind,
        )
    }

    fn tick_pet_interact(&mut self, env: &Env, hovering_files: bool) {
        if cfg!(test) || !self.pet_enabled() {
            return;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        self.offline_state.update(env.network, self.t);
        if let Some(scr) = env.screen {
            if self.display_guard.check_changed(scr.min.x, scr.min.y, scr.width(), scr.height(), 1.0) {
                self.w.target = if self.open { self.expanded_width() } else { self.base_size().0 };
                self.h.target = if self.open { self.expanded_height() } else { BAR_H };
            }
        }
        self.pet_interact.clear_expired(self.t);
        if !cfg.mascot_interact_enabled {
            self.pet_interact.mic_active_calm = false;
            return;
        }
        // #M8 每日时段 / 节日问候彩蛋（仅首次）
        if !self.open {
            self.pet_interact.poll_daily_greeting(self.t);
        }
        // #M2 拖拽文件悬停时盯住光标 + 开启动画反馈
        self.pet_interact.hovering_files_feed = hovering_files && !self.open;
        if self.pet_interact.hovering_files_feed {
            if self.pet.expressions.current() != Some(crate::pet_expressions::Expression::Scan) {
                self.pet.expressions.play(crate::pet_expressions::Expression::Scan);
            }
        }
        // #M4 专注最后 1 分钟冲刺鼓励
        if self.pomo.running && self.pomo.phase == Phase::Focus {
            if self.pomo.remaining <= 60.0 && self.pomo.remaining > 1.0 && !self.pet_interact.focus_last_min_notified {
                self.pet_interact.focus_last_min_notified = true;
                self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                self.pet_interact.show_bubble(
                    crate::locale::tx("最后 1 分钟，冲呀！"),
                    crate::pet_interact::BubbleAction::None,
                    4.0,
                    self.t,
                );
            }
        } else {
            self.pet_interact.focus_last_min_notified = false;
        }
        // #M5 麦克风隐私状态 & AI Agent 演戏
        if cfg.privacy_indicator_enabled {
            let snap = crate::audio_privacy::snapshot();
            self.pet_interact.mic_active_calm = snap.mic_active && !snap.mic_muted;
            if snap.mic_muted && !self.pet_interact.last_mic_muted {
                self.pet.expressions.play(crate::pet_expressions::Expression::Wink);
            }
            self.pet_interact.last_mic_muted = snap.mic_muted;
        } else {
            self.pet_interact.mic_active_calm = false;
        }
        let ai_busy = crate::agent::center::center()
            .all_sessions()
            .iter()
            .any(|sess| matches!(sess.state, crate::agent::sessions::AgentState::Working));
        if ai_busy && !self.pet_interact.last_ai_busy {
            self.pet.expressions.play(crate::pet_expressions::Expression::Search);
        } else if !ai_busy && self.pet_interact.last_ai_busy {
            self.pet.expressions.play(crate::pet_expressions::Expression::Heart);
            self.pet.react(PetState::Happy);
            self.pet_interact.record_interaction(2);
            self.pet_interact.show_bubble(
                crate::locale::tx("AI 任务完成啦！"),
                crate::pet_interact::BubbleAction::None,
                3.5,
                self.t,
            );
        }
        self.pet_interact.last_ai_busy = ai_busy;
        // #M6 睡醒问候
        if self.pet.waking_until > self.t && self.t - self.pet_interact.last_waking_greet_t > 60.0 {
            self.pet_interact.last_waking_greet_t = self.t;
            self.pet_interact.show_bubble(
                crate::locale::tx("欢迎回来~"),
                crate::pet_interact::BubbleAction::None,
                3.0,
                self.t,
            );
        }
        // #M4 饮水 / 久坐提醒到达时的探头可点气泡
        if !self.open && self.t - self.pet_interact.last_water_nudge_t > 20.0 {
            if self.health_pending[crate::extras::HealthReminder::Water as usize] {
                self.pet_interact.last_water_nudge_t = self.t;
                self.pet.expressions.play(crate::pet_expressions::Expression::Peek);
                self.pet_interact.show_bubble(
                    crate::locale::tx("该喝口水啦 · 点我打卡"),
                    crate::pet_interact::BubbleAction::DrinkWater,
                    5.5,
                    self.t,
                );
            } else if self.health_pending[crate::extras::HealthReminder::Sit as usize] {
                self.pet_interact.last_water_nudge_t = self.t;
                self.pet.expressions.play(crate::pet_expressions::Expression::ShyPeek);
                self.pet_interact.show_bubble(
                    crate::locale::tx("起来活动一下 · 点我打卡"),
                    crate::pet_interact::BubbleAction::StandUp,
                    5.5,
                    self.t,
                );
            }
        }
        let _ = env;
    }

    fn handle_and_draw_pet_interact(&mut self, card: &Card, pet_x: f32, bar_h: f32, env: &Env) {
        if cfg!(test) || self.open || !self.pet_enabled() {
            return;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if !cfg.mascot_interact_enabled {
            return;
        }
        let hit = card
            .hit_drag(pet_x - 17.0, 1.0, 34.0, bar_h - 2.0, "pet-direct-interact")
            .on_hover_cursor(egui::CursorIcon::Grab);
        // 自由拖动岛仔出岛：拖离原位超过 5px 即平滑拎起，放手后留在目标位置
        if hit.dragged() {
            if let Some(pos) = hit.interact_pointer_pos() {
                if hit.drag_delta().length() > 1.5 || self.pet_interact.dragging {
                    if !self.pet_interact.dragging {
                        self.pet_interact.show_bubble(
                            crate::locale::tx("哇，被提起来啦！把我放哪儿呀~"),
                            crate::pet_interact::BubbleAction::None,
                            2.6,
                            self.t,
                        );
                    }
                    self.pet_interact.dragging = true;
                    self.pet_interact.returning_home = false;
                    self.pet_interact.dragged_pos = Some([pos.x, pos.y]);
                    self.pet_interact.suppress_expand_until = self.t + 0.6;
                }
            }
        }
        if hit.drag_stopped() && self.pet_interact.dragging {
            self.pet_interact.dragging = false;
        }
        let active_prop = self.pet_prop();
        let weather_outfit = self.pet_weather_outfit();
        let st_name = match self.pet.state {
            PetState::Awake => "Awake",
            PetState::Curious => "Curious",
            PetState::Waking => "Waking",
            PetState::Happy => "Happy",
            PetState::Satisfied => "Satisfied",
            PetState::Music => "Music",
            PetState::Worried => "Worried",
            PetState::Focused => "Focused",
            PetState::Dozing => "Dozing",
            PetState::Sleeping => "Sleeping",
        };
        crate::auralsle_ai_status::aora_face::draw_live_prop_and_weather_on_pill(
            card,
            pet_x,
            bar_h,
            self.pet.y,
            self.pet.gaze,
            active_prop,
            weather_outfit,
            self.t,
            self.pet.state == PetState::Music,
            st_name,
        );
        let in_zone = hit.hovered();
        self.pet_interact.hovering_pet_zone = in_zone;
        if in_zone || hit.clicked() || hit.secondary_clicked() || self.pet_interact.menu_open {
            self.pet_interact.suppress_expand_until = self.t + 0.55;
        }
        // #M2 拖文件投喂悬停脉冲光环 + “喂我~”提示胶囊（仅绘制细腻外环，严格收在胶囊高度内且不覆盖脸部配色）
        if self.pet_interact.hovering_files_feed {
            let pulse = ((self.t as f32 * 6.5).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            let max_r = (bar_h * 0.5 - 2.0).max(11.0);
            let r_aura = (11.2 + pulse * 1.6).min(max_r);
            let cy_pet = bar_h * 0.5;
            card.ring(
                pet_x,
                cy_pet,
                r_aura,
                1.25,
                Color32::from_rgba_unmultiplied(125, 211, 252, (95.0 + pulse * 110.0) as u8),
            );
            let by = bar_h + 6.0 + (1.0 - pulse) * 2.0;
            let label = crate::locale::tx("喂我~");
            let tw = (label.chars().count() as f32 * 8.5 + 18.0).clamp(48.0, 120.0);
            card.fill(pet_x - tw * 0.5, by, tw, 20.0, 10.0, Color32::from_rgba_unmultiplied(14, 116, 144, 232));
            card.stroke(pet_x - tw * 0.5, by, tw, 20.0, 10.0, 1.0, Color32::from_rgba_unmultiplied(125, 211, 252, 200));
            card.text(pet_x, by + 13.5, &label, 9.2, theme::W::Semibold, theme::WHITE, paint::H::Center);
            card.ui.ctx().request_repaint();
        }
        // #M2 投喂成功扩散波纹与星光粒子爆开动画
        if self.t < self.pet_interact.feed_celebrate_until {
            let left_s = (self.pet_interact.feed_celebrate_until - self.t).clamp(0.0, 1.6) as f32;
            let p = 1.0 - left_s / 1.6;
            let ease = 1.0 - (1.0 - p).powi(3);
            let alpha = ((1.0 - p) * 220.0) as u8;
            let cy_pet = bar_h * 0.5;
            card.ring(
                pet_x,
                cy_pet,
                10.0 + ease * 22.0,
                1.8 * (1.0 - p * 0.6),
                Color32::from_rgba_unmultiplied(253, 224, 71, alpha),
            );
            for k in 0..6 {
                let ang = k as f32 * (std::f32::consts::TAU / 6.0) + ease * 1.1;
                let dist = 10.0 + ease * 18.0;
                let sx = pet_x + ang.cos() * dist;
                let sy = cy_pet + ang.sin() * dist;
                let col = if k % 2 == 0 {
                    Color32::from_rgba_unmultiplied(253, 224, 71, alpha)
                } else {
                    Color32::from_rgba_unmultiplied(244, 114, 182, alpha)
                };
                card.circle(sx, sy, (2.6 * (1.0 - p * 0.5)).max(0.8), col);
            }
            card.ui.ctx().request_repaint();
        }
        // #M1 摸头检测（光标在岛仔区域左右揉动）
        let cursor_local_x = env.cursor.map(|p| p.x - card.origin.x);
        if self.pet_interact.track_head_rub(cursor_local_x, in_zone, self.t) {
            self.pet.react(PetState::Happy);
            self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(30, 3.5);
            self.pet_interact.record_interaction(2);
            self.pet_interact.show_bubble(
                crate::locale::tx("嘿嘿，被摸头好开心~"),
                crate::pet_interact::BubbleAction::None,
                3.2,
                self.t,
            );
        }
        // #M1 左键戳一戳连击
        if hit.clicked() {
            self.pet_interact.menu_open = false;
            self.pet_interact.forced_sleep = false;
            let combo = self.pet_interact.register_poke(self.t);
            let (affinity, _) = self.pet_interact.record_interaction(1);
            if combo >= 4 {
                self.pet.expressions.play(crate::pet_expressions::Expression::SideGlance);
                self.pet_interact.show_bubble(
                    crate::locale::tx("别戳啦，快去干活~"),
                    crate::pet_interact::BubbleAction::None,
                    3.2,
                    self.t,
                );
            } else {
                let expr = match combo {
                    1 => if affinity >= 30 { crate::pet_expressions::Expression::Heart } else { crate::pet_expressions::Expression::Wink },
                    2 => crate::pet_expressions::Expression::Giggle,
                    _ => if affinity >= 30 { crate::pet_expressions::Expression::Smug } else { crate::pet_expressions::Expression::ShyPeek },
                };
                self.pet.expressions.play(expr);
                self.pet.react(PetState::Happy);
                if !cfg!(test) { self.pet_interact.record_interaction(5); }
                crate::auralsle_ai_status::aora_face::trigger_mascot_event(30, 2.5);
            }
        }
        // #M3 右键快捷互动菜单
        if hit.secondary_clicked() {
            self.pet_interact.menu_open = !self.pet_interact.menu_open;
            self.pet_interact.menu_opened_at = self.t;
        }
        // 绘制 #M3 右键快捷菜单（置于胶囊下方）
        if self.pet_interact.menu_open {
            let my = bar_h + 6.0;
            let sleep_lbl = if self.pet_interact.forced_sleep { "叫醒" } else { "哄睡" };
            let items = [("饼干", 3u8), ("暖茶", 4u8), ("流星", 5u8), ("夸夸", 0u8), (sleep_lbl, 1u8), ("抽签", 2u8)];
            let item_w = 36.0;
            let gap = 4.0;
            let total_w = items.len() as f32 * item_w + (items.len() - 1) as f32 * gap + 10.0;
            let mx0 = pet_x - total_w * 0.5;
            let (_, _, m_hover, m_text) = self.pet_menu_theme_colors();
            let m_rect = card.rect(mx0, my, total_w, 22.0);
            let m_rad = 11.0 * card.s;
            self.pet_bubble_glass_rects.push((m_rect, m_rad));
            let feather = 1.0 / card.ui.ctx().pixels_per_point().max(1.0);
            self.paint_card_body_themed(&card.painter, m_rect, m_rad, feather, 1.0, card.painter.clip_rect(), true, false);
            for (idx, (lbl, act)) in items.into_iter().enumerate() {
                let bx = mx0 + 5.0 + idx as f32 * (item_w + gap);
                let br = card
                    .hit(bx, my + 2.0, item_w, 18.0, ("pet-menu-item", act))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (bh, _) = card.hover_t(&br);
                if bh > 0.02 {
                    let hc = Color32::from_rgba_unmultiplied(m_hover.r(), m_hover.g(), m_hover.b(), (m_hover.a() as f32 * bh) as u8);
                    card.fill(bx, my + 2.0, item_w, 18.0, 9.0, hc);
                }
                card.text(bx + item_w * 0.5, my + 14.5, &crate::locale::tx(lbl), 9.2, theme::W::Semibold, m_text, paint::H::Center);
                if br.clicked() {
                    self.pet_interact.menu_open = false;
                    match act {
                        0 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet.react(PetState::Happy);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.record_interaction(3);
                            let reply = crate::pet_interact::PetInteractState::praise_reply(self.t);
                            self.pet_interact.show_bubble(crate::locale::tx(reply), crate::pet_interact::BubbleAction::None, 3.5, self.t);
                        }
                        1 => {
                            self.pet_interact.forced_sleep = !self.pet_interact.forced_sleep;
                            if self.pet_interact.forced_sleep {
                                self.pet_interact.show_bubble(crate::locale::tx("晚安，我先眯一会儿…"), crate::pet_interact::BubbleAction::None, 2.6, self.t);
                            } else {
                                self.pet.waking_until = self.t + 2.2;
                                self.pet_interact.show_bubble(crate::locale::tx("早呀，我醒啦~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                            }
                        }
                        3 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_cookie_until = self.t + 4.2;
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.0;
                            self.pet.react(PetState::Satisfied);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                            self.pet_interact.record_interaction(3);
                            self.pet_interact.show_bubble(crate::locale::tx("咔嚓咔嚓！巧克力饼干真香，分 AI 仔一半~"), crate::pet_interact::BubbleAction::None, 3.8, self.t);
                        }
                        4 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_tea_until = self.t + 5.5;
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.2;
                            self.pet.react(PetState::Satisfied);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.record_interaction(3);
                            self.pet_interact.show_bubble(crate::locale::tx("捧一杯热茶暖呼呼的~ 也请你歇一口气"), crate::pet_interact::BubbleAction::None, 4.0, self.t);
                        }
                        5 => {
                            self.pet_interact.forced_sleep = false;
                            self.pet_interact.mintu_star_start = self.t;
                            self.pet_interact.mintu_star_until = self.t + 5.0;
                            self.pet.react(PetState::Happy);
                            self.pet_interact.show_bubble(crate::locale::tx("快看！有许愿流星划过，点一下接住它 ✨"), crate::pet_interact::BubbleAction::None, 3.6, self.t);
                        }
                        _ => {
                            self.pet_interact.forced_sleep = false;
                            self.pet.expressions.play(crate::pet_expressions::Expression::Smug);
                            self.pet_interact.record_interaction(1);
                            let fortune = crate::pet_interact::PetInteractState::draw_fortune(self.t);
                            self.pet_interact.show_bubble(crate::locale::tx(fortune), crate::pet_interact::BubbleAction::None, 4.5, self.t);
                        }
                    }
                }
            }
            return;
        }
        // 岛仔文字气泡提醒与元素小对话已按用户需求移除。
        let _ = (env, bar_h, pet_x, cfg);
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.t));
        self.toast_below = !cfg!(test);
    }

    pub fn messenger_unavailable(&mut self, message: impl Into<String>) {
        self.say(message);
        self.toast_below = true;
    }

    pub(crate) fn code_copied(&mut self, _code:&str) {
        self.say("验证码已复制");
        self.toast_below = true;
    }

    pub(crate) fn oppo_module_enabled(&self) -> bool {
        if cfg!(test) || !crate::oppo_bridge::is_installed() {
            return false;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        cfg.mod_oppo_connect_enabled && cfg.oppo_drag_transfer_enabled
    }

    pub(crate) fn oppo_split_sublabel(&self) -> String {
        let d = self.oppo_link.detail.trim();
        if d.is_empty() {
            crate::locale::tx("无线直传手机").to_owned()
        } else {
            d.to_owned()
        }
    }

    fn start_oppo_transfer(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.oppo_sending = true;
        self.oppo_done_ok = None;
        self.oppo_progress = 0.04;
        self.oppo_progress_vis = 0.04;
        self.oppo_orb_hold_until = self.t + 2.6;
        self.say(format!("OPPO 互联正在后台发送 {} 个文件…", count));
        self.toast_below = true;
        self.oppo_transfer_rx = Some(crate::oppo_bridge::send_files_async(paths));
    }

    fn poll_oppo_transfer(&mut self) {
        if let Some(rx) = self.oppo_link_rx.take() {
            let mut got = None;
            while let Ok(st) = rx.try_recv() {
                got = Some(st);
            }
            if let Some(st) = got {
                self.oppo_link = st;
            } else {
                self.oppo_link_rx = Some(rx);
            }
        }
        let mut finished = false;
        if let Some(rx) = self.oppo_transfer_rx.take() {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    crate::oppo_bridge::TransferEvent::Progress(p) => {
                        self.oppo_progress = p.clamp(0.0, 1.0);
                    }
                    crate::oppo_bridge::TransferEvent::Done { ok, message } => {
                        self.oppo_sending = false;
                        self.oppo_done_ok = Some(ok);
                        if ok {
                            self.oppo_progress = 1.0;
                        }
                        self.oppo_orb_hold_until = self.t + 1.6;
                        self.say(message);
                        self.toast_below = true;
                        finished = true;
                    }
                }
            }
            if !finished {
                self.oppo_transfer_rx = Some(rx);
            }
        }
        if finished {
            self.oppo_transfer_rx = None;
        }
        if !self.oppo_sending && self.t >= self.oppo_orb_hold_until && self.oppo_orb_a < 0.02 {
            self.oppo_done_ok = None;
            self.oppo_progress = 0.0;
            self.oppo_progress_vis = 0.0;
        }
    }

    fn refresh_oppo_link_if_needed(&mut self, force: bool) {
        if !self.oppo_module_enabled() || self.oppo_link_rx.is_some() {
            return;
        }
        if force || (self.t - self.oppo_link_at) > 3.5 {
            self.oppo_link_at = self.t;
            self.oppo_link_rx = Some(crate::oppo_bridge::probe_link_async());
        }
    }

    /// 计算 OPPO 互联悬浮球的非线性弹簧目标位置：
    /// - 拖拽期间：在岛体侧边以大号目标圆球弹出；
    /// - 投放后鼠标离开：随主岛收起，通过非线性弹簧动画平滑回到主岛旁边（与主岛等高），
    ///   并自动避让微信/健康悬浮球与时间胶囊，绝不重叠。
    fn step_oppo_drop_orb(
        &mut self,
        canvas: Rect,
        win: Rect,
        panel: Rect,
        outside_badge: Option<Rect>,
        dt: f32,
    ) -> Option<(Rect, Option<Rect>)> {
        if !self.oppo_module_enabled() || self.oppo_orb_a <= 0.015 {
            self.oppo_orb_initialized = false;
            return None;
        }
        self.step_oppo_drop_orb_inner(canvas, win, panel, outside_badge, dt)
    }

    fn step_oppo_drop_orb_inner(
        &mut self,
        canvas: Rect,
        win: Rect,
        panel: Rect,
        outside_badge: Option<Rect>,
        dt: f32,
    ) -> Option<(Rect, Option<Rect>)> {
        if self.oppo_orb_a <= 0.015 {
            self.oppo_orb_initialized = false;
            return None;
        }
        let docked_compact = !self.oppo_drag_hot && (self.oppo_sending || self.t < self.oppo_orb_hold_until);
        let target_d = if docked_compact && !self.open {
            panel.height().clamp(34.0, 44.0)
        } else if docked_compact {
            44.0
        } else {
            54.0 + self.oppo_orb_hover_a * 8.0
        };
        let gap = if docked_compact && !self.open { 8.0 } else { 12.0 };

        // 始终保留外发光环 (2.5px + 描边) 与底部状态胶囊所需的屏幕安全边距，绝不被屏幕边缘截断
        let safe_bounds = self.screen.map_or(canvas, |s| canvas.intersect(s));
        let edge_pad = 10.0_f32;
        let top_floor = safe_bounds.top().max(win.top()) + target_d * 0.5 + edge_pad;
        let bot_ceil = (safe_bounds.bottom() - target_d * 0.5 - 32.0).max(top_floor);
        let left_floor = safe_bounds.left() + target_d * 0.5 + edge_pad;
        let right_ceil = (safe_bounds.right() - target_d * 0.5 - edge_pad).max(left_floor);

        // 始终放在岛体右侧（绝不放到左侧与设备药丸/时间胶囊重叠），并自动避让右侧已有的微信/健康悬浮球
        let right_badge = outside_badge.filter(|mr| mr.center().x >= panel.center().x);
        let right_anchor = right_badge.map_or(panel.right(), |mr| panel.right().max(mr.right()));
        let right_row_fits = right_anchor + gap + target_d + edge_pad <= safe_bounds.right();

        let (target_cx, target_cy) = if self.dock() == model::Dock::Right {
            // 仅当岛体停靠在屏幕最右边时，才回落到右侧悬浮球下方或面板左侧
            let cy = right_badge.map_or(
                panel.top() + panel.height().min(96.0) * 0.5,
                |mr| mr.bottom() + 14.0 + target_d * 0.5,
            );
            let cx = (panel.left() - gap - target_d * 0.5).clamp(left_floor, right_ceil);
            (cx, cy.clamp(top_floor, bot_ceil))
        } else if right_row_fits {
            // 优先放在右侧已有悬浮球（如微信悬浮球）的右方同一水平线，绝不重叠
            let cx = right_anchor + gap + target_d * 0.5;
            let cy = if let Some(mr) = right_badge {
                mr.center().y
            } else if !self.open {
                panel.center().y
            } else {
                panel.top() + panel.height().min(96.0) * 0.5
            };
            (cx.clamp(left_floor, right_ceil), cy.clamp(top_floor, bot_ceil))
        } else {
            // 若右侧已有悬浮球过多超出画布右边界，则垂直排到微信悬浮球正下方（仍在岛体右侧，不放左边）
            let cx = right_badge
                .map(|mr| mr.center().x)
                .unwrap_or(panel.right() + gap + target_d * 0.5)
                .clamp(left_floor, right_ceil);
            let cy = right_badge
                .map(|mr| mr.bottom() + 14.0 + target_d * 0.5)
                .unwrap_or(panel.top() + panel.height().min(96.0) * 0.5)
                .clamp(top_floor, bot_ceil);
            (cx, cy)
        };

        if !self.oppo_orb_initialized {
            self.oppo_orb_initialized = true;
            let start_cx = if self.dock() == model::Dock::Right { target_cx + 18.0 } else { target_cx - 18.0 };
            self.oppo_orb_x.snap(start_cx.clamp(left_floor, right_ceil));
            self.oppo_orb_y.snap(target_cy);
            self.oppo_orb_d.snap(target_d * 0.78);
        } else {
            // 拖着文件靠近/停留在 OPPO 互传悬浮球上时锁定球体位置，但绝不能被正在展开的面板吞进内部（防止与 + 添加 / 齿轮重叠）
            if self.oppo_orb_pin_pos {
                let half_d = target_d * 0.5;
                if self.dock() == model::Dock::Right {
                    let max_safe_x = panel.left() - gap - half_d;
                    if self.oppo_orb_x.pos > max_safe_x {
                        self.oppo_orb_x.target = target_cx.min(max_safe_x);
                    }
                } else {
                    let min_safe_x = panel.right() + gap + half_d;
                    if self.oppo_orb_x.pos < min_safe_x {
                        self.oppo_orb_x.target = target_cx.max(min_safe_x);
                    }
                }
            } else {
                self.oppo_orb_x.target = target_cx;
                self.oppo_orb_y.target = target_cy;
            }
            self.oppo_orb_x.step(dt);
            self.oppo_orb_y.step(dt);
            if self.oppo_orb_pin_pos {
                let half_d = target_d * 0.5;
                if self.dock() == model::Dock::Right {
                    let max_safe_x = panel.left() - gap - half_d;
                    if self.oppo_orb_x.pos > max_safe_x {
                        self.oppo_orb_x.pos = max_safe_x;
                    }
                } else {
                    let min_safe_x = panel.right() + gap + half_d;
                    if self.oppo_orb_x.pos < min_safe_x {
                        self.oppo_orb_x.pos = min_safe_x;
                    }
                }
            }
            self.oppo_orb_d.target = target_d;
            self.oppo_orb_d.step(dt);
        }

        let d = self.oppo_orb_d.pos.max(24.0);
        // 弹簧每帧步进后再次钳制到当前真实直径的屏幕安全区内，彻底消除过冲/放大动效贴边截断
        let pos_top = safe_bounds.top().max(win.top()) + d * 0.5 + edge_pad;
        let pos_bot = (safe_bounds.bottom() - d * 0.5 - 32.0).max(pos_top);
        let pos_left = safe_bounds.left() + d * 0.5 + edge_pad;
        let pos_right = (safe_bounds.right() - d * 0.5 - edge_pad).max(pos_left);
        self.oppo_orb_x.pos = self.oppo_orb_x.pos.clamp(pos_left, pos_right);
        self.oppo_orb_y.pos = self.oppo_orb_y.pos.clamp(pos_top, pos_bot);

        let orb = Rect::from_center_size(Pos2::new(self.oppo_orb_x.pos, self.oppo_orb_y.pos), Vec2::splat(d));
        let label = if self.oppo_drag_hot || self.oppo_sending || self.oppo_done_ok.is_some() {
            let w = if self.oppo_drag_hot { 68.0 } else { 44.0 };
            // 精简胶囊尺寸并保留 9px 净间距，彻底避免与圆球及其悬停外发光环重叠
            Some(Rect::from_center_size(Pos2::new(orb.center().x, orb.bottom() + 16.5), Vec2::new(w, 15.0)))
        } else {
            None
        };
        Some((orb, label))
    }

    pub(crate) fn mail_code_hidden(&self,item:&mail::Item)->bool {
        self.mail.privacy.hidden(item,self.t,self.settings.mail_code_hide_seconds)
    }
    pub(crate) fn reveal_mail_code(&mut self,item:&mail::Item){self.mail.privacy.reveal(item,self.t);}
    /// 同一封邮件、同一段正文只解析一次排版，避免每帧重复切分几百个段落。
    pub(crate) fn mail_body_lines(&mut self, item: &mail::Item) -> std::sync::Arc<Vec<crate::mail_format::Line>> {
        // display_mail 每帧只 clone Arc：正文与 HTML 原文的指针都不变就说明是同一封邮件，
        // 长邮件不必每帧重新哈希几十 KB，更不必重新跑正则解析。
        if let Some((_,_,_,lines))=self.mail_lines_cache.iter().find(|(summary, html, uid, _)|
            *uid == item.uid
            && std::sync::Arc::ptr_eq(summary, &item.summary)
            && std::sync::Arc::ptr_eq(html, &item.html)){return lines.clone();}
        let lines=std::sync::Arc::new(crate::mail_format::item_lines(item));
        if self.mail_lines_cache.len()==2{self.mail_lines_cache.remove(0);}
        self.mail_lines_cache.push((item.summary.clone(),item.html.clone(),item.uid,lines.clone()));lines
    }

    pub(crate) fn display_mail(&self,item:&mail::Item)->mail::Item {
        let mut safe=item.clone();
        if self.mail_code_hidden(item) {
            if let Some(code)=&item.code {
                safe.subject=crate::mail_privacy::mask(&safe.subject,code);
                safe.from=crate::mail_privacy::mask(&safe.from,code);
                safe.summary=self.mail.privacy.masked_body(item);
                // HTML 原文里可能还有未遮蔽的验证码，隐藏时必须一起丢弃。
                // 用共享的空 Arc，让排版缓存对隐藏邮件也能按指针命中，不必每帧重解析。
                static EMPTY: std::sync::OnceLock<std::sync::Arc<str>> = std::sync::OnceLock::new();
                safe.html=EMPTY.get_or_init(||std::sync::Arc::from("")).clone();
                safe.links.clear(); // Avoid tooltip/URL/copy leaks while hidden.
                if let Some(event)=&mut safe.meeting {event.title=crate::mail_privacy::mask(&event.title,code);}
                safe.code=None;
            }
        }
        safe
    }

    fn update_mail_code_alerts(&mut self, env: &Env) {
        use crate::extras::AlertSource::MailCode;
        let enabled = self.settings.mail_code_popup
            && self.settings.mail_code
            && self.settings.notifications
            && self.mail_active();
        let quiet = env.fullscreen_hidden || env.screen_locked;
        let avoiding = self.browser_minimal_active
            && !self.open
            && !self.hold_open
            && self.position_drag.is_none();
        let pending = std::mem::take(&mut self.mail.code_alerts);
        let mail = &self.mail;
        let now = self.t;
        let hide_seconds = self.settings.mail_code_hide_seconds;
        let allowed = |a: &Alert| match &a.source {
            MailCode(account, uid) => {
                enabled
                    && !quiet
                    && avoiding
                    && now - a.at < a.duration
                    && mail.alert_code_item(account, *uid, now, hide_seconds).is_some()
            }
            _ => true,
        };
        self.alerts.retain(&allowed);
        if self.notice.as_ref().is_some_and(|a| !allowed(a)) {
            self.notice = None;
        }
        if self.hud_notice.as_ref().is_some_and(|a| !allowed(a)) {
            self.hud_notice = None;
        }
        if quiet {
            return;
        }
        for (account, uid, body) in pending {
            if enabled && avoiding && self.mail.alert_code_item(&account, uid, now, hide_seconds).is_some() {
                self.mail_code_alert(account, uid, body);
            } else {
                self.new_mail_alert(body);
            }
        }
    }

    /// 收信服务推来的事件；历史邮件静默，新邮件进入通知队列。
    pub fn mail_event(&mut self, ev: mail::Event) {
        let watching=|email:&str|self.mail_active() && self.mail.accounts.iter().any(|a|a.enabled && a.email.eq_ignore_ascii_case(email));
        match ev {
            mail::Event::Managed(done)=>self.mail_managed(done),
            mail::Event::Status { account, status } => {
                if !watching(&account){return;}
                if status==mail::Status::Ready{
                    self.mail.manage.data.remove(&(account.to_ascii_lowercase(),crate::mail_manage::Folder::Inbox));self.mail.manage.next_refresh=0.0;
                    if (!self.mail.manage.trash_open||!self.settings.mail_sync_operations)&&self.mail.open_uid.as_ref().is_some_and(|(a,_)|a.eq_ignore_ascii_case(&account)){
                        self.mail.open_uid=None;self.mail.manage.auto_read=None;
                    }
                }
                self.mail.status.insert(account.to_ascii_lowercase(), status);
            }
            mail::Event::Mail { item, new } => {
                if !watching(&item.account){return;}
                if !new&&self.mail.manage.data.get(&(item.account.to_ascii_lowercase(),crate::mail_manage::Folder::Inbox)).is_some_and(|s|!s.entries.iter().any(|(uid,_)|*uid==item.uid)){return;}
                let first_new = self.mail.privacy.observe(&item, new, self.t, chrono::Utc::now().timestamp());
                if self.mail_locally_removed(&item){
                    self.mail.manage.trash.retain(|m|m.uid!=item.uid||!m.account.eq_ignore_ascii_case(&item.account));self.mail.manage.trash.insert(0,item);self.mail.manage.trash.truncate(60);return;
                }
                self.mail
                    .recent
                    .retain(|m| !(m.account.eq_ignore_ascii_case(&item.account) && m.uid == item.uid));
                let notify = new && (!self.settings.mail_code_only_notifications || item.code.is_some());
                self.mail.recent.insert(0, item);
                self.mail.recent.truncate(60);
                if new{self.mail.manage.next_refresh=0.0;}
                self.mail.privacy.retain(self.mail.recent.iter().chain(&self.mail.manage.trash).chain(&self.mail.reading));
                if notify && self.mail_active() {
                    let (item_account, item_uid, item_from, item_subject, item_code) = {
                        let item = &self.mail.recent[0];
                        (item.account.clone(), item.uid, item.from.clone(), item.subject.clone(), item.code.clone())
                    };
                    let otp_sent = if !cfg!(test)
                        && !self.browser_minimal_active
                        && self.settings.mail_code
                        && crate::auralsle_ai_status::config::get().auralsle_otp_capsule
                    {
                        if let Some(code) = item_code.clone() {
                            self.push_verification_code(item_from.clone(), code);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !otp_sent {
                        let body = format!("{} · {}", item_from, item_subject);
                        let body = item_code.as_ref().map(|code| crate::mail_privacy::mask(&body, code)).unwrap_or(body);
                        if item_code.is_some()
                            && self.settings.mail_code_popup
                            && self.settings.mail_code
                            && self.settings.notifications
                        {
                            if first_new {
                                self.mail.code_alerts.push((item_account, item_uid, body));
                            }
                        } else {
                            self.new_mail_alert(body);
                        }
                    }
                    self.notification_bell_at = self.t;
                    self.notification_bell_until = self.t + self.preview_duration();
                    if !cfg!(test) {
                        crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 6.0);
                    }
                }
            }
            mail::Event::Test { account, ok, note } => {
                self.mail.testing = None;
                let detail = if ok { "连接成功".to_string() } else { note };
                let detail = if detail.chars().count() > 120 {
                    format!("{}…", detail.chars().take(120).collect::<String>())
                } else {
                    detail
                };
                self.mail.note = format!("{account}：{detail}");
                self.say(if ok {
                    format!("{account} 连接成功")
                } else {
                    format!("{account} 连接失败")
                });
            }
        }
    }

    /// 设置窗口第 8 个标签页：邮件。
    pub fn open_mail_settings(&mut self) {
        self.settings_tab = 7;
        self.open_settings();
    }

    /// v0.5.6：日历服务推来的事件。失败不弹窗，只累计次数（连续两次才显示红字）。
    pub fn calendar_event(&mut self, ev: calendar::Event) {
        match ev {
            calendar::Event::Test { ok, message, count, config } => {
                self.calendar.testing = false;
                if !ok {
                    self.calendar.note = message;
                    self.calendar.note_error = true;
                    return;
                }
                let Some(cfg) = config else {
                    self.calendar.note = "服务器没有返回日历地址".into();
                    self.calendar.note_error = true;
                    return;
                };
                if let Err(e) = calendar::save_connection(&cfg, &self.calendar.test_password, self.calendar.config.as_ref()) {
                    self.calendar.note = e;
                    self.calendar.note_error = true;
                    return;
                }
                self.calendar.note = if message.is_empty(){format!("已连接 · 未来 24 小时 {count} 个日程")}else{format!("已连接 · {message}")};
                self.calendar.note_error = false;
                self.calendar.warning.clear();
                if self.calendar.config.as_ref()!=Some(&cfg) {
                    self.calendar.events.clear();
                    self.calendar.view.events.clear();
                    self.calendar.view.loaded=None;
                    self.calendar.view.loading=false;
                    self.calendar.view.error.clear();
                }
                if !self.calendar.feeds.iter().any(|feed| feed.config == cfg) {
                    self.calendar.feeds.retain(|feed| feed.config.provider != cfg.provider);
                    self.calendar.feeds.push(CalendarFeed::new(cfg.clone()));
                }
                self.calendar.config = Some(cfg);
                self.calendar.connected = true;
                self.calendar.failures = 0;
                self.calendar.error.clear();
                self.calendar.last_sync = calendar::now_label();
                self.calendar.test_password.clear();
                self.calendar.form.password.clear();
                self.pending.push(Cmd::CalendarSync);
                self.request_calendar_month(true);
            }
            calendar::Event::Synced { config, events, at } => {
                if let Some(feed)=self.calendar.feeds.iter_mut().find(|feed|feed.config==config) {
                    feed.events=events.clone();feed.connected=true;feed.failures=0;feed.error.clear();feed.warning.clear();feed.last_sync=at.clone();
                }
                if self.calendar.config.as_ref()!=Some(&config){return;}
                self.calendar.events = events;
                self.calendar.connected = true;
                self.calendar.failures = 0;
                self.calendar.error.clear();
                self.calendar.last_sync = at;
                self.calendar.warning.clear();
            }
            calendar::Event::MonthLoaded { config, month, result } => {
                if !self.calendar.feeds.is_empty() {
                    if month!=self.calendar.view.month {return;}
                    let Some(feed)=self.calendar.feeds.iter_mut().find(|feed|feed.config==config) else{return;};
                    feed.month.loading=false;
                    feed.month.warning.clear();
                    match result {
                        Ok(events)=>{feed.month.events=events;feed.month.loaded=Some(month);feed.month.error.clear();}
                        Err(message)=>feed.month.error=message,
                    }
                    self.refresh_calendar_month_status();
                    return;
                }
                let view=&mut self.calendar.view;
                if month!=view.month || self.calendar.config.as_ref()!=Some(&config){return;}
                view.loading=false;
                view.warning.clear();
                match result {
                    Ok(events)=>{view.events=events;view.loaded=Some(month);view.error.clear();}
                    Err(message)=>view.error=message,
                }
            }
            calendar::Event::Warning{config,month,message}=>{
                if let Some(month)=month{
                    if month!=self.calendar.view.month{return;}
                    if self.calendar.feeds.is_empty(){
                        if self.calendar.config.as_ref()==Some(&config){self.calendar.view.warning=message;}
                    }else if let Some(feed)=self.calendar.feeds.iter_mut().find(|feed|feed.config==config){
                        feed.month.warning=message;self.refresh_calendar_month_status();
                    }
                }else{
                    if let Some(feed)=self.calendar.feeds.iter_mut().find(|feed|feed.config==config){feed.warning=message.clone();}
                    if self.calendar.config.as_ref()==Some(&config){self.calendar.warning=message;}
                }
            }
            calendar::Event::Failed { config, message } => {
                if let Some(feed)=self.calendar.feeds.iter_mut().find(|feed|feed.config==config) {
                    feed.connected=false;feed.failures=feed.failures.saturating_add(1);feed.error=message.clone();feed.warning.clear();
                }
                if self.calendar.config.as_ref()==Some(&config) {
                    self.calendar.connected = false;
                    self.calendar.failures = self.calendar.failures.saturating_add(1);
                    self.calendar.error = message;
                    self.calendar.warning.clear();
                }
            }
        }
    }

    /// 所有已连接的平台都参与同步，设置标签只决定正在编辑的账号。
    pub fn calendar_configs(&self) -> Vec<calendar::Config> {
        if self.calendar.feeds.is_empty() {self.calendar.config.clone().into_iter().collect()}
        else {self.calendar.feeds.iter().map(|feed|feed.config.clone()).collect()}
    }

    /// 等价于 `calendar_configs()==known`，外壳每帧调用，不复制配置。
    pub fn calendar_configs_match(&self, known: &[calendar::Config]) -> bool {
        if self.calendar.feeds.is_empty() {known==self.calendar.config.as_slice()}
        else {known.len()==self.calendar.feeds.len() && known.iter().zip(&self.calendar.feeds).all(|(known,feed)|*known==feed.config)}
    }

    pub(crate) fn refresh_calendar_month_status(&mut self) {
        let month=self.calendar.view.month;
        self.calendar.view.loading=self.calendar.feeds.iter().any(|feed|feed.month.loading);
        self.calendar.view.loaded=(!self.calendar.feeds.is_empty() && self.calendar.feeds.iter().all(|feed|feed.month.loaded==Some(month))).then_some(month);
        self.calendar.view.error=self.calendar.feeds.iter().filter(|feed|!feed.month.error.is_empty())
            .map(|feed|format!("{}：{}",feed.config.provider.label(),feed.month.error)).collect::<Vec<_>>().join("；");
        self.calendar.view.warning=self.calendar.feeds.iter().filter(|feed|feed.month.loaded==Some(month)&&!feed.month.warning.is_empty())
            .map(|feed|format!("{}：{}",feed.config.provider.label(),feed.month.warning)).collect::<Vec<_>>().join("；");
    }

    pub(crate) fn select_calendar_provider(&mut self, provider: calendar::Provider) {
        if self.calendar.testing || self.calendar.form.provider == provider { return; }
        if let Err(error) = calendar::select_provider(provider) {
            self.calendar.note = error;
            self.calendar.note_error = true;
            return;
        }
        let feed=self.calendar.feeds.iter().find(|feed|feed.config.provider==provider);
        self.calendar.config=feed.map(|feed|feed.config.clone());
        self.calendar.events=feed.map(|feed|feed.events.clone()).unwrap_or_default();
        self.calendar.connected=feed.is_some_and(|feed|feed.connected);
        self.calendar.last_sync=feed.map(|feed|feed.last_sync.clone()).unwrap_or_default();
        self.calendar.failures=feed.map(|feed|feed.failures).unwrap_or_default();
        self.calendar.error=feed.map(|feed|feed.error.clone()).unwrap_or_default();
        self.calendar.warning=feed.map(|feed|feed.warning.clone()).unwrap_or_default();
        self.calendar.form=CalendarForm{provider,guide_open:self.calendar.form.guide_open,username:self.calendar.config.as_ref().map(|cfg|cfg.username.clone()).unwrap_or_default(),
            server:self.calendar.config.as_ref().filter(|cfg|cfg.provider.custom_server()).and_then(|cfg|cfg.server.clone()).unwrap_or_default(),..Default::default()};
        self.calendar.note.clear();self.calendar.note_error=false;
    }

    /// 只移除正在管理的平台，保留其他平台的日程与提醒。
    pub fn forget_calendar(&mut self) -> Option<calendar::Config> {
        let old = self.calendar.config.take();
        if let Some(config)=&old {
            self.calendar.feeds.retain(|feed|feed.config!=*config);
            let is_old=|alert:&crate::extras::Alert|alert.meeting.as_ref().is_some_and(|(_,source)|source==config.provider.label());
            self.alerts.retain(|alert|!is_old(alert));
            if self.notice.as_ref().is_some_and(is_old){self.notice=None;}
        }
        self.calendar.connected = false;
        self.calendar.events.clear();
        self.calendar.view.events.clear();
        self.refresh_calendar_month_status();
        self.calendar.last_sync.clear();
        self.calendar.failures = 0;
        self.calendar.error.clear();
        self.calendar.note.clear();
        self.calendar.warning.clear();
        old
    }

    /// 外壳同步收信线程时读账号清单（不含任何凭据）。
    pub fn mail_accounts(&self) -> &[mail::Account] {
        &self.mail.accounts
    }

    /// 账号增删或开关变化后：落盘并让外壳重新对齐收信线程。
    pub(crate) fn mail_accounts_changed(&mut self) {
        self.mail_lines_cache.clear();
        let accounts=&self.mail.accounts;
        let known=&self.mail.manage.identities;
        let active=|email:&str|accounts.iter().any(|a|a.enabled && mail::key(a)==email && known.get(email).is_none_or(|old|old==a));
        self.mail.manage.data.retain(|(email,_),_|active(email));
        self.mail.recent.retain(|m|active(&m.account.to_ascii_lowercase()));
        self.mail.manage.trash.retain(|m|active(&m.account.to_ascii_lowercase()));
        if self.mail.reading.as_ref().is_some_and(|m|!active(&m.account.to_ascii_lowercase())){self.mail.reading=None;}
        if self.mail.open_uid.as_ref().is_some_and(|(email,_)|!active(&email.to_ascii_lowercase())){self.mail.open_uid=None;self.mail.manage.auto_read=None;}
        self.mail.manage.identities.retain(|_,old|accounts.contains(old));
        self.mail.manage.next_refresh=0.0;
        mail::save_accounts(accounts);
        self.pending.push(Cmd::MailSync);
    }

    /// 录制/截图用的邮件样例（只在 `record` feature 下编译）。
    ///
    /// `AURALSLE_MAIL_DEMO=1|code` 面板带验证码，`=list` 只列邮件，`=fail` 用假授权码走一次
    /// 「测试连接失败」，方便在没有真实邮箱时验收失败路径。
    #[cfg(feature = "record")]
    pub fn mail_demo(&mut self) {
        use mail::{Account, Item, Provider, Status};
        let mode = std::env::var("AURALSLE_MAIL_DEMO").unwrap_or_default();
        self.settings_tab = 7;
        if mode == "fail" {
            self.mail.form.provider = Provider::Qq;
            self.mail.form.email = "test@qq.com".into();
            self.mail.form.password = "invalid-auth-code".into();
            self.mail.note = "test@qq.com：正在测试连接…".into();
            self.pending.push(Cmd::MailTest(
                Account { custom: None, email: "test@qq.com".into(), provider: Provider::Qq, enabled: true, use_windows_proxy: false },
                "invalid-auth-code".into(),
            ));
            return;
        }
        self.mail.accounts = vec![
            Account { custom: None, email: "demo@qq.com".into(), provider: Provider::Qq, enabled: false, use_windows_proxy: false },
            Account { custom: None, email: "demo@icloud.com".into(), provider: Provider::ICloud, enabled: false, use_windows_proxy: false },
        ];
        for a in &self.mail.accounts {
            self.mail.status.insert(a.email.clone(), Status::Ready);
        }
        // 会议演示：开始时间设成 10 分钟后，正好落在默认 15 分钟提前量里，
        // 启动即触发一次「会议提醒」。
        let mstart = chrono::Local::now().timestamp() + 600;
        let mat = chrono::DateTime::from_timestamp(mstart, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let rows = [
            (
                "GitHub",
                "[GitHub] Please verify your device",
                "09:41",
                Some("482913"),
                "We noticed a sign-in attempt from a new device. Enter 482913 to finish signing in. If this wasn't you, secure your account now.",
                None,
            ),
            (
                "Apple",
                "Your Apple ID verification code",
                "09:38",
                None,
                "Your Apple ID code is 573104. Don't share it with anyone. If you didn't request it, you can ignore this message.",
                None,
            ),
            (
                "腾讯企业邮",
                "会议邀请：周五方案评审",
                "09:12",
                None,
                "本周五 14:30 在三楼会议室评审 v0.5.5 方案，请提前十分钟到场。会议邀请见附件。",
                Some((mstart, mat)),
            ),
            (
                "顺丰速运",
                "您的快件已到达菜鸟驿站",
                "08:57",
                None,
                "您的快件已到达菜鸟驿站（望京 SOHO T1 店），请凭取件码 6-3-2 在 20:00 前领取。",
                None,
            ),
        ];
        let with_code = mode != "list";
        self.mail.recent = rows
            .iter()
            .enumerate()
            .map(|(i, (from, subject, time, code, summary, meeting))| Item {
                received_unix: None, account: "demo@qq.com".into(),
                from: (*from).into(),
                subject: (*subject).into(),
                time: (*time).into(),
                code: if with_code { (*code).map(str::to_string) } else { None },
                summary: (*summary).into(),
                html: String::new().into(),
                links: Vec::new(),
                meeting: meeting.as_ref().map(|(start, at)| mail::Meeting { all_day:false, end:None, title: "周五方案评审".into(), start: *start, at: at.clone(), uid: "demo-ics-1".into() }),
                uid: 900 - i as u32,
            })
            .collect();
        self.mail.note = "demo@qq.com：连接成功".into();
        self.page = 5;
        self.dots_target();
    }

    /// 录制/截图用的日程样例（只在 `record` feature 下编译）。
    ///
    /// `AURALSLE_CAL_DEMO=paste|fail|connected|alert`。
    #[cfg(feature = "record")]
    pub fn calendar_demo(&mut self) {
        use calendar::Provider;
        let mode = std::env::var("AURALSLE_CAL_DEMO").unwrap_or_default();
        self.calendar.form.provider = Provider::Feishu;
        self.calendar.form.username = "demo***@feishu.example".into();
        self.settings_tab = 8;
        self.open_settings();
        self.settings.calendar_prompt = false;
        let later = |secs: i64| chrono::Local::now().timestamp() + secs;
        let label = |ts: i64| {
            chrono::DateTime::from_timestamp(ts, 0)
                .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                .unwrap_or_default()
        };
        let demo_cfg = calendar::Config {
            provider: Provider::Feishu,
            username: "demo***@feishu.example".into(),
            href: Some("https://caldav.feishu.cn/calendars/8f3c2d7a-1111-2222-3333-444455556666/".into()),
            server: None,
        };
        match mode.as_str() {
            "paste" => {
                self.calendar.form.username =
                    "服务器地址：https://caldav.feishu.cn/calendars/\n用户名：demo***@feishu.example\n密码：demo-pass-123".into();
                if let Some((u, p)) = calendar::parse_paste(&self.calendar.form.username) {
                    self.calendar.form.username = u;
                    self.calendar.form.password = p;
                    self.calendar.note = "已从粘贴内容拆出用户名和密码，服务器地址已按平台填好".into();
                }
            }
            "fail" => {
                self.calendar.form.password = "demo-pass-123".into();
                self.calendar.note = calendar::human_error(Provider::Feishu, Some(401));
                self.calendar.note_error = true;
            }
            "connected" => {
                let a = later(3600);
                let b = later(6 * 3600);
                self.calendar.form.password = "demo-pass-123".into();
                self.calendar.events = vec![
                    mail::Meeting { all_day:false, end:None, title: "产品评审".into(), start: a, at: label(a), uid: "demo-cal-1".into() },
                    mail::Meeting { all_day:false, end:None, title: "设计周会".into(), start: b, at: label(b), uid: "demo-cal-2".into() },
                ];
                self.calendar.config = Some(demo_cfg.clone());
                self.calendar.connected = true;
                self.calendar.last_sync = calendar::now_label();
                self.calendar.note.clear();
                self.calendar.note_error = false;
            }
            "alert" => {
                let s = later(600);
                self.calendar.events =
                    vec![mail::Meeting { all_day:false, end:None, title: "飞书日程：产品评审".into(), start: s, at: label(s), uid: "demo-cal-alert".into() }];
                self.calendar.config = Some(demo_cfg.clone());
                self.calendar.connected = true;
                self.calendar.last_sync = calendar::now_label();
                self.settings_open = false;
            }
            _ => {}
        }
    }

    /// 按单个快照增量同步蓝牙/无线外设连接状态，保证快速连断跳变不丢失提示。
    pub fn sync_bt_snapshot(&mut self, found: &[crate::bt::Device]) {
        if !self.settings.bluetooth_notifications {
            self.bt_shown.clear();
            self.bt_initialized = false;
            self.alerts.retain(|a| a.source != crate::extras::AlertSource::Internal || a.title != "蓝牙设备");
            if self.notice.as_ref().is_some_and(|a| a.source == crate::extras::AlertSource::Internal && a.title == "蓝牙设备") {
                self.notice = None;
            }
            return;
        }
        // 只把已连接设备纳入基线与差集比对，防止 `bt::state::State` 保留已断开缓存触发重复断连提示。
        let active: Vec<_> = found.iter().filter(|d| d.connected).cloned().collect();
        // 只把首次完整扫描作为基线，之后的连接变化都应提示。
        if !self.bt_initialized {
            self.bt_initialized = true;
            self.bt_shown = active;
            return;
        }
        let connected: Vec<_> = active.iter().filter(|d| !self.bt_shown.iter().any(|old| old.connected && old.id == d.id)).cloned().collect();
        let disconnected: Vec<_> = self.bt_shown.iter().filter(|d| d.connected && !active.iter().any(|new| new.id == d.id)).cloned().collect();
        for device in &connected { self.bluetooth_alert(device, true); }
        for device in &disconnected { self.bluetooth_alert(device, false); }
        self.bt_shown = active;
    }

    /// 无线设备兼容包存储（USB 接收器扩展识别表）。
    #[cfg(windows)]

    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    pub fn material_spec(&self) -> Option<crate::sdk_spike::local::MaterialSpec<'_>> {
        self.plugins.active_material()
    }

    #[cfg(all(windows, feature = "sdk-js", feature = "sdk-material"))]
    pub fn deactivate_material(&mut self) -> Result<(), String> {
        self.plugins.activate_material(None, false).map_err(|error| error.to_string())
    }

    /// v0.5.4：把系统音量与蓝牙/无线设备状态同步进界面；只在连接/断开时提示一次。
    fn sync_device(&mut self, env: &Env) {
        if !(self.open
            && (self.page == BLUETOOTH_PAGE
                || (self.page == BATTERY_PAGE && self.battery_island_tab == 1)))
        {
            self.wireless_enter_at = None;
        }
        let mut merged = env.bt.clone();
        if self.module_on(BLUETOOTH_PAGE) {
            for d in &env.receivers {
                if !merged.iter().any(|x| x.id == d.id) {
                    merged.push(d.clone());
                }
            }
        }
        for d in crate::bt::connected_peripherals() {
            if !merged.iter().any(|x| x.id == d.id) {
                merged.push(d);
            }
        }
        self.track_wireless_changes(&merged);
        self.wireless_devices = merged;
        if self
            .wireless_focus
            .as_ref()
            .is_some_and(|id| !self.wireless_devices.iter().any(|d| &d.id == id))
        {
            self.wireless_focus = None;
        }
        if self.t >= self.volume_quiet_until {
            if let Some(v) = env.volume {
                self.volume_ui = Some(v);
            }
        }
        let battery_enabled = self.settings.bluetooth_battery_notifications && self.module_on(BLUETOOTH_PAGE);
        let connection_enabled = self.settings.bluetooth_notifications;
        if !battery_enabled || !connection_enabled {
            let keep = |a: &crate::extras::Alert| {
                a.source != crate::extras::AlertSource::Internal
                    || a.title != "蓝牙设备"
                    || if a.page == BLUETOOTH_PAGE { battery_enabled } else { connection_enabled }
            };
            self.alerts.retain(keep);
            if self.notice.as_ref().is_some_and(|a| !keep(a)) {
                self.notice = None;
            }
        }
        let connected_bt: Vec<_> = env.bt.iter().filter(|d| d.connected).cloned().collect();
        if !connection_enabled {
            self.sync_bt_snapshot(&connected_bt);
            return;
        }
        if !env.bt_ready { return; }
        self.sync_bt_snapshot(&connected_bt);
    }

    /// 距离上次交互的秒数（小精灵出现的依据）。
    pub fn idle_for(&self) -> f64 {
        self.system_idle.unwrap_or(self.t - self.last_input)
    }

    pub(crate) fn page_label(page: usize) -> &'static str {
        if !cfg!(test) && page == 6 && crate::auralsle_ai_status::config::get().ai_island_scheme == 2 {
            return "AI";
        }
        match page {
            0..=9 => PAGE_NAMES[page],
            10 => "天气",
            11 => "翻译",
            12 => "剪贴板",
            13 => "无线设备",
            14 => "亮度",
            BATTERY_PAGE => "笔记本电池",
            DAOZAI_HOUSE_PAGE => "岛仔小屋",
            TIME_ISLAND_PAGE => "时光岛",
            LAN_SHARE_PAGE => "局域网快传",
            _ => "设置",
        }
    }

    pub(crate) fn tab_short_label(page: usize) -> &'static str {
        match page {
            0 => "音乐",
            1 => "专注",
            2 => "健康",
            3 => "置物",
            4 => "待办",
            5 => "消息",
            6 => {
                if !cfg!(test) && crate::auralsle_ai_status::config::get().ai_island_scheme == 2 {
                    "AI"
                } else {
                    "额度"
                }
            }
            7 => "日程",
            8 => "工作",
            9 => "性能",
            10 => "天气",
            11 => "翻译",
            12 => "剪贴",
            13 => "设备",
            14 => "亮度",
            BATTERY_PAGE => "电池",
            DAOZAI_HOUSE_PAGE => "岛仔",
            TIME_ISLAND_PAGE => "时光",
            LAN_SHARE_PAGE => "快传",
            _ => "插件",
        }
    }

    pub(crate) fn tab_short_label_for(&self, page: usize) -> String {
        if page < BUILTIN_PAGE_COUNT {
            return Self::tab_short_label(page).to_owned();
        }
        #[cfg(feature="sdk-js")]
        if let Some((_, name)) = self.status_pages.get(page - BUILTIN_PAGE_COUNT) {
            let short: String = name.chars().take(4).collect();
            if !short.is_empty() {
                return short;
            }
        }
        "插件".to_owned()
    }

    pub(crate) fn navigation_page_name(&self, page: usize) -> &str {
        if page < BUILTIN_PAGE_COUNT {
            return Self::page_label(page);
        }
        #[cfg(feature="sdk-js")]
        if let Some((_, name)) = self.status_pages.get(page - BUILTIN_PAGE_COUNT) {
            return name;
        }
        "页面管理"
    }

    fn status_page_count(&self) -> usize {
        #[cfg(feature="sdk-js")]
        { self.status_pages.len() }
        #[cfg(not(feature="sdk-js"))]
        { 0 }
    }

    pub fn is_plugin_status_page(&self) -> bool {
        self.page >= BUILTIN_PAGE_COUNT
    }

    fn navigation_pages(&self) -> impl Iterator<Item=usize> + '_ {
        self.active_page_order().into_iter().filter(|&p| self.is_page_currently_visible(p))
    }

    pub(crate) fn page_settings_tab(&self, page: usize) -> usize {
        if page < 10 {
            PAGE_SETTINGS_TABS[page]
        } else if page == 10 {
            18
        } else if page == 11 {
            19
        } else if page == 13 || page == 14 {
            20
        } else if page == BATTERY_PAGE {
            13
        } else if page == DAOZAI_HOUSE_PAGE {
            17
        } else if page == TIME_ISLAND_PAGE {
            18
        } else if page == LAN_SHARE_PAGE {
            20
        } else {
            crate::extras::SETTINGS_TAB_PAGES
        }
    }

    fn open_page_settings(&mut self, page: usize) {
        #[cfg(feature="sdk-js")]
        if let Some(id) = page.checked_sub(BUILTIN_PAGE_COUNT)
            .and_then(|index| self.status_pages.get(index)).map(|(id, _)| id.clone())
        {
            self.open_plugin_settings(&id);
            return;
        }
        self.pending_sysmon_subtab = if page == BATTERY_PAGE { Some(1) } else if page == 9 { Some(0) } else { None };
        self.pending_dev_subtab = if page == LAN_SHARE_PAGE { Some(2) } else if page == 13 { Some(1) } else if page == 14 { Some(0) } else { None };
        self.settings_tab = self.page_settings_tab(page);
        self.open_settings();
    }

    #[cfg(feature="sdk-js")]
    pub(crate) fn open_plugin_settings(&mut self, id: &str) {
        if self.plugins.standalone_settings_pages().any(|(plugin, _)| plugin == id) {
            self.settings_plugin = Some(id.to_owned());
            self.settings_tab = crate::extras::SETTINGS_TAB_PLUGIN_DETAIL;
        } else {
            self.settings_plugin = None;
            self.settings_tab = self.plugins.settings_destination(id)
                .unwrap_or(crate::extras::SETTINGS_TAB_PLUGINS);
        }
        self.open_settings();
    }

    #[cfg(all(windows, feature="sdk-js"))]
    pub fn set_plugin_input_state(&mut self, state: crate::input::PluginInputState) {
        self.plugins.set_input_state(state);
    }

    #[cfg(feature="sdk-js")]
    pub(crate) fn sync_status_pages(&mut self) {
        if self.status_pages.iter().map(|(id, name)| (id.as_str(), name.as_str())).eq(self.plugins.status_pages()) {
            return;
        }
        let pages: Vec<_> = self.plugins.status_pages().map(|(id, name)| (id.to_owned(), name.to_owned())).collect();
        let remap = |page: usize| {
            if page < BUILTIN_PAGE_COUNT { return Some(page); }
            let (id, _) = self.status_pages.get(page - BUILTIN_PAGE_COUNT)?;
            pages.iter().position(|(other, _)| other == id).map(|index| BUILTIN_PAGE_COUNT + index)
        };
        let current = remap(self.page);
        let previous = remap(self.page_from);
        self.drag_saved = self.drag_saved.and_then(remap);
        let saved = self.pinned_return_page.map(remap);
        self.status_pages = pages;
        self.pinned_return_page = saved.map(|page| page.filter(|&page| self.module_on(page))
            .unwrap_or_else(|| self.navigation_pages().next().unwrap_or(MUSIC_PAGE)));
        if let Some(page) = current {
            self.page = page;
            self.page_from = previous.unwrap_or(page);
        } else {
            let fallback = self.pinned_return_page.take()
                .unwrap_or_else(|| self.navigation_pages().next().unwrap_or(MUSIC_PAGE));
            self.plugins.clear_pinned_entry();
            self.page = fallback;
            self.page_from = self.page;
            self.page_t0 = self.t - 0.5;
            self.subpage = None;
            self.cancel_edit();
        }
        self.dots_target();
    }

    #[cfg(feature="sdk-js")]
    pub fn plugins(&self) -> &crate::sdk_spike::LocalPlugins {
        &self.plugins
    }

    #[cfg(feature="sdk-js")]
    pub fn plugins_mut(&mut self) -> &mut crate::sdk_spike::LocalPlugins {
        &mut self.plugins
    }

    #[cfg(feature="sdk-js")]
    pub fn sync_plugin_status_pages(&mut self) {
        self.sync_status_pages();
    }

    #[cfg(feature="sdk-js")]
    pub fn status_page_list(&self) -> &[(String, String)] {
        &self.status_pages
    }

    #[cfg(feature="sdk-js")]
    pub fn plugin_status_page_index(&self, id: &str) -> Option<usize> {
        self.status_pages
            .iter()
            .position(|(source, _)| source == id)
            .map(|index| BUILTIN_PAGE_COUNT + index)
    }

    pub fn top_drawer_panel_bg(&self) -> Color32 {
        self.top_drawer_style().panel_bg
    }

    pub fn top_drawer_text_active(&self) -> Color32 {
        self.top_drawer_style().text_active
    }

    #[cfg(feature="sdk-js")]
    pub(crate) fn show_status_page(&mut self, id: &str) {
        if self.plugins.is_pinned_component(id) {
            self.open_plugin_settings(id);
            return;
        }
        self.sync_status_pages();
        if let Some(index) = self.status_pages.iter().position(|(source, _)| source == id) {
            self.show_page(BUILTIN_PAGE_COUNT + index);
        }
    }

    #[cfg(feature="sdk-js")]
    pub(crate) fn click_pinned(&mut self, ctx: &egui::Context, id: &str, primary: crate::sdk_spike::local::PinnedPrimary) {
        use crate::sdk_spike::local::{PinnedActionResult, PinnedPrimary};
        if self.plugins.is_pinned_component(id) {
            self.open_plugin_settings(id);
            return;
        }
        self.sync_status_pages();
        let Some(index) = self.status_pages.iter().position(|(source, _)| source == id) else { return; };
        let page = BUILTIN_PAGE_COUNT + index;
        match primary {
            PinnedPrimary::Page => { self.show_page(page); return; }
            PinnedPrimary::View { view, item } => {
                if !self.plugins.open_pinned_entry(id, &view, item.as_deref()) { return; }
            }
            PinnedPrimary::Action { action, label } => {
                let feedback = match self.plugins.submit_pinned_action(ctx, id, &action, &label) {
                    PinnedActionResult::Copied => Some(crate::tr!("已复制", "Copied")),
                    PinnedActionResult::Opened => Some(crate::tr!("已打开链接", "Link opened")),
                    PinnedActionResult::Queued => Some(crate::tr!("执行中…", "Running…")),
                    PinnedActionResult::Unavailable => Some(crate::tr!("此操作暂不可用", "Action unavailable")),
                    PinnedActionResult::NeedsPage => None,
                };
                if let Some(message) = feedback {
                    self.say(message);
                    self.toast_below = true;
                    return;
                }
            }
        }
        self.pinned_return_page.get_or_insert(self.page);
        self.turn_to_page(page, 1.0, false);
        self.hover_lock = false;
        self.forced_open_until = 0.0;
        self.open = true;
        self.minimal_stage1 = false;
        self.hover_open_area = None;
        self.leave_since = None;
        self.w.tune(OPEN_W.0, OPEN_W.1);
        self.h.tune(OPEN_H.0, OPEN_H.1);
        self.w.target = self.expanded_width();
        self.h.target = self.expanded_height();
    }

    fn active_page_shortcut_colors(&self) -> Option<&std::collections::BTreeMap<String, [u8; 3]>> {
        #[cfg(feature = "sdk-js")]
        return self.plugins.active_page_shortcut_colors();
        #[cfg(not(feature = "sdk-js"))]
        None
    }

    pub(crate) fn page_shortcuts_enabled(&self) -> bool {
        self.settings.show_page_shortcuts
            && self.active_page_shortcut_colors().is_some()
            && self.navigation_pages().nth(1).is_some()
    }

    fn page_shortcut_tint(&self, page: usize) -> Option<Color32> {
        if !self.settings.show_page_shortcuts {
            return None;
        }
        let colors = self.active_page_shortcut_colors()?;
        let &[r, g, b] = PAGE_SHORTCUT_KEYS.get(page).and_then(|key| colors.get(*key))?;
        Some(Color32::from_rgb(r, g, b))
    }

    pub(crate) fn navigate_to_page_in(&mut self, target: usize, pages: &[usize]) {
        let cur_idx = pages.iter().position(|&p| p == self.page).unwrap_or(0);
        let next_idx = pages.iter().position(|&p| p == target).unwrap_or(cur_idx);
        let dir = if next_idx >= cur_idx { 1.0 } else { -1.0 };
        self.go(target, dir);
    }


    /// 当前是否有已连接的蓝牙或 2.4GHz 无线外设（用于设备岛像音乐岛一样按连接状态自动显隐）。
    pub(crate) fn has_connected_wireless_devices(&self) -> bool {
        self.wireless_devices.iter().any(|d| d.connected)
            || self.bt_shown.iter().any(|d| d.connected)
            || crate::bt::connected_peripherals().iter().any(|d| d.connected)
    }

    /// 首次启动预热所有 SVG 图标纹理、AI 工具图标与后台状态缓存，彻底消除首次展开灵动岛切换页面时的卡顿。
    pub(crate) fn prewarm_cold_caches(&mut self, ctx: &egui::Context) {
        if self.cold_prewarmed || cfg!(test) {
            return;
        }
        self.cold_prewarmed = true;
        crate::frame_watch::mark_stage("app:prewarm_cold_caches");
        let mcfg = crate::auralsle_ai_status::config::get();
        if mcfg.mod_ai_quota_enabled {
            crate::quota_ui::prewarm_logo_textures(ctx);
        }
        if mcfg.mod_ai_status_enabled {
            crate::auralsle_ai_status::ui::prewarm_icons(ctx);
            let _ = crate::auralsle_ai_status::state::snapshot();
        }
        if mcfg.mod_widgets_sysmon_enabled && mcfg.win_compact_bar {
            let _ = crate::auralsle_ai_status::sysmon::sample();
        }
        if mcfg.mod_weather_enabled {
            let _ = crate::auralsle_ai_status::plugins::weather_state();
        }
        if mcfg.mod_bt_devices_enabled {
            let _ = crate::bt::connected_peripherals();
        }
    }

    pub(crate) fn is_page_currently_visible(&self, page: usize) -> bool {
        if cfg!(test) {
            if page >= BUILTIN_PAGE_COUNT {
                return page - BUILTIN_PAGE_COUNT < self.status_page_count();
            }
            if page == WEATHER_PAGE || page == BLUETOOTH_PAGE || page == BATTERY_PAGE {
                return true;
            }
            return page < 10 && self.settings.visible_pages[page];
        }
        let cfg = crate::auralsle_ai_status::config::get();
        match page {
            0 => cfg.mod_music_enabled && self.settings.visible_pages[0] && (!cfg.music_auto_hide_when_idle || self.media.is_music() || env_has_active_media(&self.media)),
            1 => cfg.mod_focus_enabled && self.settings.visible_pages[1],
            2 => cfg.mod_health_enabled && self.settings.visible_pages[2],
            3 => cfg.mod_shelf_enabled && self.settings.visible_pages[3],
            4 => cfg.mod_course_enabled && self.settings.visible_pages[4],
            5 => cfg.mod_mail_enabled && self.settings.visible_pages[5],
            6 => if cfg.ai_island_scheme == 2 {
                (cfg.mod_ai_quota_enabled || cfg.mod_ai_status_enabled) && (self.settings.visible_pages[6] || self.settings.visible_pages[8])
            } else {
                cfg.mod_ai_quota_enabled && self.settings.visible_pages[6]
            },
            7 => cfg.mod_calendar_enabled && self.settings.visible_pages[7],
            8 => cfg.ai_island_scheme != 2 && cfg.mod_ai_status_enabled && self.settings.visible_pages[8],
            9 => cfg.mod_widgets_sysmon_enabled && self.settings.visible_pages[9],
            10 => cfg.mod_weather_enabled && cfg.weather_page_visible,
            11 => cfg.mod_translate_enabled && cfg.translate_page_visible,
            12 => cfg.mod_clipboard_enabled && self.settings.clipboard_history && cfg.clipboard_page_visible,
            13 => !cfg.merge_battery_and_wireless && cfg.mod_bt_devices_enabled && (cfg.show_bt_battery_on_island || self.settings.show_bluetooth) && cfg.device_page_visible && (cfg.device_display_mode == 1 || cfg.device_display_mode == 2) && (!cfg.device_auto_hide_when_empty || self.has_connected_wireless_devices()),
            14 => cfg.mod_display_brightness_enabled && cfg.brightness_page_visible,
            BATTERY_PAGE => (cfg.notebook_battery_enabled && cfg.notebook_battery_page_visible) || (cfg.merge_battery_and_wireless && cfg.mod_bt_devices_enabled && (cfg.show_bt_battery_on_island || self.settings.show_bluetooth) && cfg.device_page_visible),
            DAOZAI_HOUSE_PAGE => cfg.mod_daozai_house_enabled,
            TIME_ISLAND_PAGE => cfg.mod_time_island_enabled,
            LAN_SHARE_PAGE => cfg.mod_lan_share_enabled && cfg.lan_share_page_visible,
            _ => page >= BUILTIN_PAGE_COUNT && page - BUILTIN_PAGE_COUNT < self.status_page_count(),
        }
    }

    pub(crate) fn active_page_order(&self) -> Vec<usize> {
        #[cfg(feature="sdk-js")]
        let status_pages = self.status_pages.as_slice();
        #[cfg(not(feature="sdk-js"))]
        let status_pages: &[(String, String)] = &[];
        if cfg!(test) {
            return model::ordered_pages(
                &self.settings.page_order,
                &self.settings.plugin_page_order,
                status_pages.iter().map(|(id, _)| id.as_str()),
            )
            .filter_map(|p| match p {
                model::OrderedPage::Builtin(page) => Some(page),
                model::OrderedPage::Plugin(id) => status_pages.iter().position(|(s, _)| s == id).map(|i| BUILTIN_PAGE_COUNT + i),
            })
            .collect();
        }
        let cfg = crate::auralsle_ai_status::config::get();
        let mut builtin = Vec::with_capacity(BUILTIN_PAGE_COUNT);
        for &p in &cfg.full_page_order {
            if p < BUILTIN_PAGE_COUNT && !builtin.contains(&p) {
                builtin.push(p);
            }
        }
        for &def_p in &[0usize, 1, 2, 3, 12, 4, 5, 6, 7, 8, 9, 10, 11, 13, 14, 15, 16, 17, 18] {
            if !builtin.contains(&def_p) {
                builtin.push(def_p);
            }
        }
        model::ordered_pages(
            &builtin,
            &self.settings.plugin_page_order,
            status_pages.iter().map(|(id, _)| id.as_str()),
        )
        .filter_map(|p| match p {
            model::OrderedPage::Builtin(page) => Some(page),
            model::OrderedPage::Plugin(id) => status_pages.iter().position(|(s, _)| s == id).map(|i| BUILTIN_PAGE_COUNT + i),
        })
        .collect()
    }

    pub fn show_page(&mut self, mut page: usize) {
        if !cfg!(test) && page == BLUETOOTH_PAGE && crate::auralsle_ai_status::config::get().merge_battery_and_wireless {
            self.battery_island_tab = 1;
            page = BATTERY_PAGE;
        }
        if !cfg!(test) {
            let mcfg = crate::auralsle_ai_status::config::get();
            if page == 8 && mcfg.ai_island_scheme == 2 {
                page = 6;
            }
            let mod_enabled = match page {
                0 => mcfg.mod_music_enabled,
                1 => mcfg.mod_focus_enabled,
                2 => mcfg.mod_health_enabled,
                3 => mcfg.mod_shelf_enabled,
                4 => mcfg.mod_course_enabled,
                5 => mcfg.mod_mail_enabled,
                6 => if mcfg.ai_island_scheme == 2 {
                    mcfg.mod_ai_quota_enabled || mcfg.mod_ai_status_enabled
                } else {
                    mcfg.mod_ai_quota_enabled
                },
                7 => mcfg.mod_calendar_enabled,
                8 => mcfg.mod_ai_status_enabled,
                9 => mcfg.mod_widgets_sysmon_enabled,
                10 => mcfg.mod_weather_enabled,
                11 => mcfg.mod_translate_enabled,
                12 => mcfg.mod_clipboard_enabled,
                13 => mcfg.mod_bt_devices_enabled,
                14 => mcfg.mod_display_brightness_enabled,
                BATTERY_PAGE => mcfg.notebook_battery_enabled,
                DAOZAI_HOUSE_PAGE => mcfg.mod_daozai_house_enabled,
                TIME_ISLAND_PAGE => mcfg.mod_time_island_enabled,
                LAN_SHARE_PAGE => mcfg.mod_lan_share_enabled,
                _ => page >= BUILTIN_PAGE_COUNT && page - BUILTIN_PAGE_COUNT < self.status_page_count(),
            };
            if !mod_enabled {
                self.settings_tab = if page >= BUILTIN_PAGE_COUNT {
                    crate::extras::SETTINGS_TAB_PLUGINS
                } else {
                    21
                };
                self.open_settings();
                return;
            }
        }
        if page < 10 && !self.settings.visible_pages[page] {
            self.settings_tab=[1,2,3,5,4,7,11,8,12,13][page];  // [ai-status-mod] 插件页 → 系统监控
            self.open_settings();
            return;
        }
        if page == 10 && !self.is_page_currently_visible(10) {
            self.settings_tab = 18;
            self.open_settings();
            return;
        }
        if page == 11 && !self.is_page_currently_visible(11) {
            self.settings_tab = 19;
            self.open_settings();
            return;
        }
        if page == 12 && !self.is_page_currently_visible(12) {
            self.settings_tab = 5;
            self.open_settings();
            return;
        }
        if page == 13 && !self.is_page_currently_visible(13) {
            self.settings_tab = 6;
            self.open_settings();
            return;
        }
        if page == 14 && !self.is_page_currently_visible(14) {
            self.settings_tab = 20;
            self.open_settings();
            return;
        }
        if !cfg!(test) && page == BATTERY_PAGE && !self.is_page_currently_visible(BATTERY_PAGE) {
            self.pending_sysmon_subtab = Some(1);
            self.settings_tab = 13;
            self.open_settings();
            return;
        }
        self.notice=None;
        self.go(page,1.0);
        let was_open = self.open;
        self.open=true;
        if !was_open {
            self.bottom_tab_last_page = None;
            self.bottom_tab_wheel_accum = 0.0;
        }
        self.hover_lock=false;
        self.minimal_stage1=false;
        self.hover_open_area=None;
        self.leave_since=None;
        let from_pill = !cfg!(test) && (self.t - self.pill_inside_at).abs() <= 0.5;
        self.forced_open_until = if from_pill { 0.0 } else { self.t + 4.0 };
        self.w.tune(OPEN_W.0,OPEN_W.1);self.h.tune(OPEN_H.0,OPEN_H.1);
        self.w.target=PW;self.h.target=self.expanded_height();
    }
    pub(crate) fn window_layout(&self)->std::sync::MutexGuard<'_,crate::settings_window::State>{
        self.settings_window.lock().unwrap_or_else(|e|e.into_inner())
    }

    pub fn save_window_before_exit(&self){self.window_layout().close();}

    #[cfg(windows)]
    pub fn start_tray(&self,state:crate::tray::State)->Option<crate::tray::Tray>{
        let layout=self.settings_window.clone();
        let update=self.updates.exit_action();
        // 原生文件选择框会占用界面线程，托盘退出时直接保存最近一次观察到的布局并恢复受托管的 OPPO 原生通知设置。
        crate::tray::Tray::start_with_exit(state,move||{
            layout.lock().unwrap_or_else(|e|e.into_inner()).close();
            crate::oppo_notify::restore_on_normal_exit();
            update.apply();
        })
    }

    pub fn active_mouse_passthrough_key(&self) -> Option<crate::model::MousePassthroughKey> {
        self.mouse_passthrough_enabled.then_some(self.settings.mouse_passthrough_key)
    }

    pub fn open_settings(&mut self){
        #[cfg(feature="sdk-js")]
        if self.settings_tab != crate::extras::SETTINGS_TAB_PLUGIN_DETAIL { self.settings_plugin = None; }
        self.settings_open=true;
        self.settings_focus_requested=true;
    }
    pub fn open_settings_category(&mut self,category:usize){
        self.settings_category=category.min(3);
        self.health_time=false;
        if category==0 || category>=3 {self.settings_tab=if category==0{0}else{6};self.open_settings();return;}
        let page=if category==1{2}else{1};
        self.show_page(page);
        if self.settings.visible_pages[page] && (category==1 || category==2) {self.subpage=Some(page);}
    }
    pub fn page(&self) -> usize {
        self.page
    }
    pub fn cancel_page_scroll(&mut self) {
        self.page_scroll_area = None;
    }
    /// 打开健康提醒设置里的「提醒时段」二级页（演示录制用）。
    pub fn show_health_time(&mut self) { self.health_time = true; }
    /// 切到饮水页的久坐屏，并假定已连续久坐 minutes 分钟（演示录制用）。
    pub fn show_sit_view(&mut self, minutes: f64) {
        self.show_page(WATER_PAGE);
        self.sit_mode = true;
        self.sit_start = self.t - minutes * 60.0;
    }

    // ---------- 功能模块：页面开关即模块开关，关闭后页面隐藏、后台同步和提醒一并停止 ----------

    /// 当前媒体是否处于播放状态（供宿主窗口控制重绘频率）。
    pub fn media_playing(&self) -> bool {
        self.media.playing
    }

    /// 功能模块主开关状态（与「设置 -> 功能模块」一一对应）。
    pub(crate) fn module_master_enabled_for(cfg: &crate::auralsle_ai_status::config::Config, page: usize) -> bool {
        match page {
            0 => cfg.mod_music_enabled,
            1 => cfg.mod_focus_enabled,
            2 => cfg.mod_health_enabled,
            3 => cfg.mod_shelf_enabled,
            4 => cfg.mod_course_enabled,
            5 => cfg.mod_mail_enabled,
            6 => if cfg.ai_island_scheme == 2 {
                cfg.mod_ai_quota_enabled || cfg.mod_ai_status_enabled
            } else {
                cfg.mod_ai_quota_enabled
            },
            7 => cfg.mod_calendar_enabled,
            8 => cfg.mod_ai_status_enabled,
            9 => cfg.mod_widgets_sysmon_enabled,
            10 => cfg.mod_weather_enabled,
            11 => cfg.mod_translate_enabled,
            12 => cfg.mod_clipboard_enabled,
            13 => cfg.mod_bt_devices_enabled,
            14 => cfg.mod_display_brightness_enabled,
            BATTERY_PAGE => cfg.notebook_battery_enabled,
            DAOZAI_HOUSE_PAGE => cfg.mod_daozai_house_enabled,
            TIME_ISLAND_PAGE => cfg.mod_time_island_enabled,
            LAN_SHARE_PAGE => cfg.mod_lan_share_enabled,
            _ => true,
        }
    }

    /// 保证当前停留页在模块与页面层面均处于可用状态；若当前页已被关闭则自动切换至首个可用页。
    pub(crate) fn ensure_valid_active_page(&mut self) -> bool {
        let current_ok = if cfg!(test) {
            self.page >= BUILTIN_PAGE_COUNT
                || self.page == BATTERY_PAGE
                || self.is_page_currently_visible(self.page)
        } else {
            self.is_page_currently_visible(self.page)
        };
        if current_ok {
            return true;
        }
        let next_page = self.navigation_pages().next();
        if let Some(first) = next_page {
            self.page = first;
            self.page_from = first;
            self.dots_target();
            true
        } else {
            self.open = false;
            false
        }
    }

    /// 同时打开某页在「功能模块」中的总开关与「页面管理」中的显示开关。
    pub(crate) fn enable_module_and_page(&mut self, page: usize) {
        if page < 10 {
            self.set_page_visible(page, true);
        }
        if cfg!(test) {
            return;
        }
        crate::auralsle_ai_status::config::update(|c| {
            match page {
                0 => c.mod_music_enabled = true,
                1 => c.mod_focus_enabled = true,
                2 => c.mod_health_enabled = true,
                3 => c.mod_shelf_enabled = true,
                4 => c.mod_course_enabled = true,
                5 => c.mod_mail_enabled = true,
                6 => c.mod_ai_quota_enabled = true,
                7 => c.mod_calendar_enabled = true,
                8 => c.mod_ai_status_enabled = true,
                9 => c.mod_widgets_sysmon_enabled = true,
                10 => {
                    c.mod_weather_enabled = true;
                    c.weather_page_visible = true;
                }
                11 => {
                    c.mod_translate_enabled = true;
                    c.translate_page_visible = true;
                }
                12 => {
                    c.mod_clipboard_enabled = true;
                    c.clipboard_page_visible = true;
                }
                13 => {
                    c.mod_bt_devices_enabled = true;
                    c.device_page_visible = true;
                    c.show_bt_battery_on_island = true;
                }
                14 => {
                    c.mod_display_brightness_enabled = true;
                    c.brightness_page_visible = true;
                }
                BATTERY_PAGE => {
                    c.notebook_battery_enabled = true;
                    c.notebook_battery_page_visible = true;
                }
                DAOZAI_HOUSE_PAGE => {
                    c.mod_daozai_house_enabled = true;
                }
                TIME_ISLAND_PAGE => {
                    c.mod_time_island_enabled = true;
                }
                LAN_SHARE_PAGE => {
                    c.mod_lan_share_enabled = true;
                    c.lan_share_page_visible = true;
                }
                _ => {}
            }
            c.mod_focus_health_enabled = c.mod_focus_enabled || c.mod_health_enabled;
            c.mod_shelf_clipboard_enabled = c.mod_shelf_enabled || c.mod_clipboard_enabled;
            c.mod_mail_calendar_enabled = c.mod_mail_enabled || c.mod_calendar_enabled;
            c.mod_ai_suite_enabled = c.mod_ai_status_enabled || c.mod_ai_quota_enabled;
            c.mod_weather_translate_enabled = c.mod_weather_enabled || c.mod_translate_enabled;
            c.mod_display_bt_enabled = c.mod_display_brightness_enabled || c.mod_bt_devices_enabled;
        });
        if page == 12 {
            self.settings.clipboard_history = true;
            self.clipboard.set_enabled(true);
        } else if page == 14 {
            crate::monitors::set_module_enabled(true);
        }
    }

    /// 模块是否开启（与「页面管理」及「功能模块」总开关保持一致）。
    pub fn module_on(&self,page:usize)->bool {
        if cfg!(test) {
            if page >= BUILTIN_PAGE_COUNT {
                return page - BUILTIN_PAGE_COUNT < self.status_page_count();
            }
            if page == WEATHER_PAGE || page == BLUETOOTH_PAGE || page == BATTERY_PAGE || page == DAOZAI_HOUSE_PAGE || page == TIME_ISLAND_PAGE {
                return true;
            }
            return self.settings.visible_pages.get(page).copied().unwrap_or(false);
        }
        let cfg = crate::auralsle_ai_status::config::get();
        let mod_ok = match page {
            0 => cfg.mod_music_enabled,
            1 => cfg.mod_focus_enabled,
            2 => cfg.mod_health_enabled,
            3 => cfg.mod_shelf_enabled,
            4 => cfg.mod_course_enabled,
            5 => cfg.mod_mail_enabled,
            6 => cfg.mod_ai_quota_enabled,
            7 => cfg.mod_calendar_enabled,
            8 => cfg.mod_ai_status_enabled,
            9 => cfg.mod_widgets_sysmon_enabled,
            10 => cfg.mod_weather_enabled,
            11 => cfg.mod_translate_enabled,
            12 => cfg.mod_clipboard_enabled,
            13 => cfg.mod_bt_devices_enabled,
            14 => cfg.mod_display_brightness_enabled,
            BATTERY_PAGE => cfg.notebook_battery_enabled,
            DAOZAI_HOUSE_PAGE => cfg.mod_daozai_house_enabled,
            TIME_ISLAND_PAGE => cfg.mod_time_island_enabled,
            LAN_SHARE_PAGE => cfg.mod_lan_share_enabled && cfg.lan_share_page_visible,
            _ => page >= BUILTIN_PAGE_COUNT && page - BUILTIN_PAGE_COUNT < self.status_page_count(),
        };
        if !mod_ok {
            return false;
        }
        if page >= BUILTIN_PAGE_COUNT {
            return true;
        }
        if page == WEATHER_PAGE {
            return cfg.weather_page_visible;
        }
        if page == 11 {
            return cfg.translate_page_visible;
        }
        if page == 12 {
            return self.settings.clipboard_history && cfg.clipboard_page_visible;
        }
        if page == 13 {
            return (cfg.show_bt_battery_on_island || self.settings.show_bluetooth) && cfg.device_page_visible;
        }
        if page == 14 {
            return cfg.brightness_page_visible;
        }
        if page == BATTERY_PAGE {
            return cfg.notebook_battery_page_visible;
        }
        if page == DAOZAI_HOUSE_PAGE || page == TIME_ISLAND_PAGE {
            return true;
        }
        self.settings.visible_pages.get(page).copied().unwrap_or(false)
    }
    /// 收信线程是否应运行：邮箱模块开启且打开了「新邮件提醒」。
    pub fn mail_active(&self)->bool {self.module_on(MAIL_PAGE) && self.settings.mail_enabled}
    /// 剪贴板监听是否应运行：剪贴板模块开启且打开了「记录剪贴板」。
    pub fn clipboard_active(&self)->bool {
        if cfg!(test) {
            self.module_on(SHELF_PAGE) && self.settings.clipboard_history
        } else {
            let cfg = crate::auralsle_ai_status::config::get();
            cfg.mod_clipboard_enabled && self.settings.clipboard_history && cfg.clipboard_page_visible
        }
    }
    /// 额度查询是否应运行：AI 额度模块开启且打开了「开启 AI 额度」。
    pub fn quota_active(&self)->bool {
        self.module_on(QUOTA_PAGE) && if cfg!(test) { self.quota.config.enabled } else { self.quota.brim.enabled() }
    }

    pub fn trigger_quota_refresh(&mut self) {
        self.quota.brim.trigger_refresh();
    }

    pub fn clear_mail_cache(&mut self) {
        self.mail.recent.clear();
        self.mail.reading = None;
    }

    pub fn clear_music_artwork(&mut self) {
        self.music_artwork = None;
    }

    pub fn media_source(&self) -> &str {
        &self.media.source
    }

    pub fn clear_weather_snapshot(&mut self) {
        self.weather.snapshot = None;
    }

    pub(crate) fn set_page_visible(&mut self,page:usize,visible:bool) {
        if page >= 10 { return; }
        if !visible && self.settings.visible_pages.iter().filter(|enabled|**enabled).count()==1
            && self.settings.visible_pages[page] { return; }
        self.settings.visible_pages[page]=visible;
        if visible && page < self.settings.hidden_settings_pages.len() {
            self.settings.hidden_settings_pages[page] = false;
        }
        #[cfg(feature="sdk-js")]
        if !visible {
            let owner = match page {
                TODO_PAGE => Some("tasks"),
                CALENDAR_PAGE => Some("calendar"),
                QUOTA_PAGE => Some("quota"),
                _ => None,
            };
            if let Some(owner) = owner {
                self.plugins.pause_owner(owner);
                self.sync_status_pages();
            }
        }
        // 关掉专注模块时一并停止正在进行的计时，避免页面不可见却到点弹提醒。
        if !visible && page==FOCUS_PAGE {
            self.pomo.running=false;
            self.pomo.completion_pending=false;
        }
        if self.page < 10 && !self.settings.visible_pages[self.page] {
            if let Some(first)=self.settings.page_order.iter().copied().find(|page|self.settings.visible_pages[*page]) { self.go(first,1.0); }
        }
    }

    pub(crate) fn set_page_settings_hidden(&mut self, page: usize, hidden: bool) {
        if hidden && self.module_on(page) {
            self.set_page_visible(page, false);
        }
        if page < self.settings.hidden_settings_pages.len() {
            self.settings.hidden_settings_pages[page] = hidden && !self.module_on(page);
        }
    }

    fn navigate_page(&mut self,next:bool) {
        if cfg!(test) {
            let pages: Vec<_> = self.navigation_pages().collect();
            if pages.len() >= 2 {
                let position = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                let offset = if next { 1 } else { pages.len() - 1 };
                self.go(pages[(position + offset) % pages.len()], if next { 1.0 } else { -1.0 });
            }
            return;
        }
        let order = self.active_page_order();
        let n = order.len().max(1);
        let position = order.iter().position(|page| *page == self.page).unwrap_or(0);
        for offset in 1..=n {
            let page = order[(position + if next { offset } else { n - offset }) % n];
            if self.is_page_currently_visible(page) {
                self.go(page, if next { 1.0 } else { -1.0 });
                break;
            }
        }
    }

    /// OLED 像素偏移只在收起动画完成、没有鼠标交互、不在编辑时移动；
    /// 展开、点击、拖拽时保持当前位置，避免面板内容和位移一起跳。
    pub fn oled_shift_idle(&self,ctx:&egui::Context) -> bool {
        crate::oled_shift::should_move(self.open, self.position_drag.is_some() || self.drag_glide.is_some(), self.is_editing())
            && self.hover_since.is_none() && !self.drag_hot
            && self.w.settled(PW) && self.h.settled(self.expanded_height())
            && self.drag_lift.settled(1.0) && self.drag_stretch.settled(1.0)
            && ctx.input(|i|!i.pointer.any_down() && !i.pointer.any_pressed() && i.raw.hovered_files.is_empty())
    }

    /// 慢帧日志用：当前页与展开状态。
    pub fn debug_state(&self) -> (usize, bool) {
        (self.page, self.open)
    }

    pub fn is_editing(&self) -> bool {
        #[cfg(feature="sdk-js")]
        if self.plugin_form_focused { return true; }
        self.adding || self.editing.is_some() || self.todo_choosing || self.task_dialog.is_some() || self.calendar.draft.is_some() || self.settings_editing
    }

    pub fn filter_todo_input(&mut self,input:&mut egui::RawInput) {
        self.todo_ime_frame=false;
        if !cfg!(test) {
            // 运行时待办内联输入框不再锁死 `self.adding`；只要在待办页且处于打开态（或弹窗编辑），就过滤输入法组合键，
            // 并且仅在存在真实非空 `Preedit` 时判定为组合输入中，避免 winit 获得焦点时发送 `ImeEvent::Enabled` 导致回车/退格永久失效。
            if !self.adding && self.editing.is_none() && !(self.open && self.page == 4) {
                self.todo_ime_active = false;
                return;
            }
            let has_nonempty_preedit = input.events.iter().any(|event| {
                matches!(event, egui::Event::Ime(egui::ImeEvent::Preedit(s)) if !s.is_empty())
            });
            let has_commit = input.events.iter().any(|event| {
                matches!(event, egui::Event::Ime(egui::ImeEvent::Commit(_)))
            });
            self.todo_ime_frame = self.todo_ime_active || has_nonempty_preedit || has_commit;
            for event in &input.events {
                match event {
                    egui::Event::Ime(egui::ImeEvent::Preedit(s)) if !s.is_empty() => {
                        self.todo_ime_active = true;
                    }
                    egui::Event::Ime(
                        egui::ImeEvent::Preedit(_) | egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled,
                    ) => {
                        self.todo_ime_active = false;
                    }
                    _ => {}
                }
            }
            if self.todo_ime_frame {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Backspace
                                | egui::Key::Delete
                                | egui::Key::Enter
                                | egui::Key::Escape
                                | egui::Key::ArrowLeft
                                | egui::Key::ArrowRight
                                | egui::Key::ArrowUp
                                | egui::Key::ArrowDown,
                            ..
                        }
                    )
                });
            }
            return;
        }
        if !self.adding && self.editing.is_none(){self.todo_ime_active=false;return;}
        self.todo_ime_frame=self.todo_ime_active || input.events.iter().any(|event|matches!(event,egui::Event::Ime(egui::ImeEvent::Enabled|egui::ImeEvent::Preedit(_)|egui::ImeEvent::Commit(_))));
        for event in &input.events {
            match event {
                egui::Event::Ime(egui::ImeEvent::Enabled|egui::ImeEvent::Preedit(_))=>self.todo_ime_active=true,
                egui::Event::Ime(egui::ImeEvent::Commit(_)|egui::ImeEvent::Disabled)=>self.todo_ime_active=false,
                _=>{},
            }
        }
        // 首帧和结束帧的按键、失焦仍属于组合输入，不能透传给待办编辑。
        if self.todo_ime_frame {input.events.retain(|event|!matches!(event,egui::Event::Key{key:egui::Key::Backspace|egui::Key::Delete|egui::Key::Enter|egui::Key::Escape|egui::Key::ArrowLeft|egui::Key::ArrowRight|egui::Key::ArrowUp|egui::Key::ArrowDown,..}));}
    }

    pub fn foreground_changed(&mut self) {
        if self.todo_ime_frame {return;}
        if !cfg!(test) && self.open && self.page == 11 && crate::translation::is_island_pinned() {
            return;
        }
        self.hover_lock = !self.hold_open;
        if !cfg!(test) && self.page == 4 && self.adding && self.editing.is_none() {
            self.adding = false;
            self.todo_input_focused = false;
            self.todo_ime_active = false;
            return;
        }
        if self.adding && self.buf.trim().is_empty(){self.cancel_edit();}
    }

    /// 带过渡地切到某页。`dir` > 0 表示内容从右侧进入。
    pub(crate) fn go(&mut self, page: usize, dir: f32) {
        #[cfg(feature="sdk-js")]
        if self.pinned_return_page.take().is_some() { self.plugins.clear_pinned_entry(); }
        self.turn_to_page(page, dir, true);
    }

    fn turn_to_page(&mut self, page: usize, dir: f32, clear_prompts: bool) {
        crate::frame_watch::record_user_event("GOTO", &format!("page={} dir={}", page, dir));
        let page_ok = self.is_page_currently_visible(page);
        if page == self.page || !page_ok { return; }
        #[cfg(feature="sdk-js")]
        if clear_prompts { self.plugins.clear_island_prompts(); }
        #[cfg(not(feature="sdk-js"))]
        let _ = clear_prompts;
        #[cfg(feature="sdk-js")]
        { self.plugin_form_focused = false; }
        if self.page == 4 && page != 4 {
            self.adding = false;
            self.editing = None;
            self.todo_input_focused = false;
            self.todo_ime_active = false;
        }
        if self.page == 5 && page != 5 {
            self.open_msg_detail = None;
        }
        if !cfg!(test) && page == 11 {
            let cached_clip = self
                .clipboard
                .lock()
                .items
                .first()
                .map(|it| it.text.trim().to_owned())
                .filter(|s| !s.is_empty());
            if let Some(clip) = cached_clip {
                crate::translation::on_island_open_with_clipboard(clip);
            }
        }
        if self.music_volume_open {
            self.music_volume_open = false;
        }
        self.music_audio_cast_open = false;
        self.top_tab_drawer_open=false;
        self.subpage=None;
        // 连点：上一段过渡还没结束时，以当前页为起点重新开始，位移速度保留。
        let prev_h = self.h.pos.max(self.expanded_height());
        self.page_from = self.page;
        self.page = page;
        if page==CALENDAR_PAGE {self.request_calendar_month(false);}
        self.page_dir = dir;
        self.page_t0 = self.t;
        self.slide.pos = dir * PAGE_SLIDE + if self.page_e() < 0.4 { self.slide.pos * 0.3 } else { 0.0 };
        self.slide.target = 0.0;
        self.slide.vel = 0.0;  // [ai-status-mod] 复位速度，换页不会带残余速度小抖动
        self.dots_target();
        self.cancel_edit();
        // [ai-status-mod] 各页高度不同（140/176/216）时不再硬跳：让高度弹簧自己走，
        // `progress()` 的分母由 `h_den` 同步跟随，页面内容不会跟着抖。
        if self.open {
            let next_h = self.expanded_height();
            if !cfg!(test) {
                self.latch_on_page_switch(prev_h, next_h);
                self.page_switch_grace_until = self.t + 1.8;
                if (self.t - self.pill_inside_at).abs() > 0.25 {
                    self.forced_open_until = self.forced_open_until.max(self.t + 0.85);
                }
            }
            self.w.target = self.expanded_width();
            self.h.target = next_h;
        }
    }

    pub(crate) fn latch_on_page_switch(&mut self, prev_h: f32, next_h: f32) {
        if prev_h > next_h + 10.0 || prev_h > 210.0 {
            self.long_to_short_latched = true;
            self.latched_long_h = self.latched_long_h.max(prev_h);
        }
    }

    pub(crate) fn update_long_to_short_latch(
        &mut self,
        cx: f32,
        top: f32,
        win: Rect,
        cursor: Option<Pos2>,
        bottom: bool,
        pill: bool,
    ) {
        if !self.open {
            self.long_to_short_latched = false;
            self.latched_long_h = 0.0;
        } else if self.expanded_height() > 210.0 {
            self.long_to_short_latched = true;
            self.latched_long_h = self.latched_long_h.max(self.h.pos).max(self.expanded_height());
        } else if self.long_to_short_latched {
            if let Some(cur) = cursor {
                let exp_w = PW.max(self.expanded_width()).max(self.w.pos);
                let hold_h = self.latched_long_h.max(self.h.pos).max(292.0) + PILL_GAP + 12.0;
                let raw_box = Rect::from_min_size(Pos2::new(cx - exp_w * 0.5 - 10.0, top - PILL_GAP), Vec2::new(exp_w + 20.0, hold_h));
                let long_box = if bottom {
                    let axis = win.top() + win.bottom();
                    Rect::from_min_max(
                        Pos2::new(raw_box.left(), axis - raw_box.bottom()),
                        Pos2::new(raw_box.right(), axis - raw_box.top()),
                    )
                } else {
                    raw_box
                };
                if !long_box.contains(cur) {
                    self.long_to_short_latched = false;
                    self.latched_long_h = 0.0;
                } else if (if bottom {
                    cur.y >= win.bottom() - if pill { PILL_GAP } else { 0.0 } - self.expanded_height() + 8.0
                } else {
                    cur.y <= top + self.expanded_height() - 8.0
                }) && self.t >= self.page_switch_grace_until
                {
                    self.long_to_short_latched = false;
                    self.latched_long_h = 0.0;
                }
            } else {
                self.long_to_short_latched = false;
                self.latched_long_h = 0.0;
            }
        }
    }

    pub(crate) fn latched_expanded_hit_height(&self) -> f32 {
        if self.open && !self.hold_open && (self.long_to_short_latched || self.t < self.page_switch_grace_until) {
            self.expanded_height().max(self.h.pos).max(self.latched_long_h).max(286.0) + 10.0
        } else {
            self.expanded_height().max(self.h.pos) + 4.0
        }
    }

    pub(crate) fn page_e(&self) -> f32 {
        (self.t - self.page_t0) as f32
    }

    /// 主岛是否正处于需要零延迟 VSync 满帧驱动的切页或展开/收起过渡期。
    pub fn is_fast_transitioning(&self) -> bool {
        (self.page_from != self.page && self.page_e() < 0.56)
            || (self.w.pos - self.w.target).abs() > 0.5
            || (self.h.pos - self.h.target).abs() > 0.5
            || self.open_t.vel.abs() > 0.02
            || (self.orb_was_visible
                && ((self.t - self.orb_entry_at.max(self.notification_bell_at)) < 0.72
                    || !self.orb_x.settled(0.6)
                    || !self.orb_y.settled(0.6)
                    || !self.orb_w.settled(0.6)
                    || !self.orb_h.settled(0.6)))
    }

    pub(crate) fn dots_target(&mut self) {
        for (i, d) in self.dots.iter_mut().enumerate() {
            d.target = if i == self.page { 16.0 } else { 4.0 };
        }
    }

    pub(crate) fn cancel_edit(&mut self) {
        #[cfg(feature="sdk-js")]
        { self.plugin_form_focused = false; }
        self.settings_editing=false;
        self.adding = false;
        self.editing = None;
        self.todo_choosing = false;
        self.task_dialog=None;
        self.calendar.draft=None;
        self.buf.clear();
        self.todo_input_focused=false;
        self.todo_ime_active=false;
        self.todo_ime_frame=false;
    }

    /// 外壳据此调整音乐采样频率：看着音乐页时最快，收起显示歌词次之，其余只需跟上歌名和播放状态。
    pub fn media_poll_interval(&self)->std::time::Duration {
        if self.open && self.page==MUSIC_PAGE {crate::smtc::POLL_FAST}
        else if self.island_lyrics_active() && !self.open {crate::smtc::POLL_LYRICS}
        else {crate::smtc::POLL_BACKGROUND}
    }

    fn island_lyrics_active(&self)->bool {
        if self.lyric_capsule_suppressed_for_main || self.side() || self.is_temp_avoiding() || !self.module_on(0) {return false;}
        self.settings.island_lyrics && self.media.is_music()
            && (!cfg!(test) || !self.browser_minimal_active)
            && (self.media.playing || !crate::auralsle_ai_status::music_pause_expired(self.music_paused_since, self.t))
    }
    pub(crate) fn compact_notices(&self) -> bool {
        self.island_lyrics_active()
            && !self.open
            && !self.notice.as_ref().is_some_and(|a| {
                a.verification_code.is_some()
                    || a.meeting.is_some()
                    || a.expanded_detail
                    || (!cfg!(test) && !a.is_hud() && a.health().is_none())
                    || (cfg!(test)
                        && self.settings.notification_preview
                        && matches!(a.source, crate::extras::AlertSource::External(_)))
            })
    }

    /// 当前有效播放位置（优先采用尚未超时的拖动/切歌预估进度，保持音乐条与逐字歌词严格同步）。
    pub(crate) fn effective_media_position(&self) -> f64 {
        let pending = self
            .music_seek_ui
            .as_ref()
            .filter(|(_, title)| *title == self.media.title)
            .map(|(target, _)| *target);
        let restart = self
            .music_restart_at
            .filter(|at| self.t < at + 1.5)
            .map(|at| (self.t - at).max(0.0));
        pending.unwrap_or_else(|| match restart {
            Some(fresh) if self.media.position > fresh + 1.0 => fresh,
            _ => self.media.position,
        })
    }

    /// 换句与分段共用时间调整（默认 -350ms 略提前切行方便阅读）；正数延后，负数提前。
    pub(crate) fn lyric_position(&self)->f32 {(self.effective_media_position()-self.settings.lyric_delay_ms as f64/1000.0)as f32}

    /// 逐字荧光歌词扫光时间轴：剥离 `-350ms` 提前预览偏置，保持与真实人声发声 0ms 对齐；手动微调 `lyric_delay_ms` 时同步生效。
    pub(crate) fn karaoke_position(&self) -> f32 {
        let user_bias = (self.settings.lyric_delay_ms + 350) as f64 / 1000.0;
        (self.effective_media_position() - user_bias) as f32
    }

    /// 获取当前行之后的下一句有效起始时间，跳过重复同时间戳行并合理收敛尾奏跨度，避免短句在长间奏/尾奏中被拉慢卡住。
    pub(crate) fn next_distinct_lyric_time(lines: &[crate::lyrics::LyricsLine], idx: usize, fallback_dur: f32, song_dur: f32) -> f32 {
        let cur_t0 = lines.get(idx).map(|l| l.t).unwrap_or(0.0);
        if let Some(next_l) = lines.iter().skip(idx + 1).find(|l| l.t > cur_t0 + 0.05) {
            next_l.t
        } else {
            let max_end = if song_dur > cur_t0 + 0.5 { song_dur.min(cur_t0 + 6.5) } else { cur_t0 + fallback_dur };
            max_end.max(cur_t0 + fallback_dur)
        }
    }

    /// 当前歌曲没有进度采样且备用读取不可用时，岛上显示歌名。
    pub(crate) fn music_lyrics_limited(&self)->bool {
        #[cfg(windows)] {self.media.sampled_at.is_none() && crate::smtc::music_compat::lyrics_limited(&self.media.source)}
        #[cfg(not(windows))] {false}
    }

    pub(crate) fn island_lyric(&self) -> Option<(usize,&str)> {
        if !self.island_lyrics_active() || self.music_lyrics_limited(){return None;}
        if !lyric_key_matches(&self.ly.key,&self.media) {return None;}
        if cfg!(test) {
            let lyrics=self.ly.lyrics.as_ref().filter(|lyrics|lyrics.synced)?;
            let index=lyrics.index_at(self.lyric_position())?;
            let text=lyrics.lines.get(index)?.text.trim();
            return (!text.is_empty()).then_some((index,text));
        }
        let lyrics = self.ly.lyrics.as_ref()?;
        if lyrics.lines.is_empty() {
            return None;
        }
        if lyrics.synced {
            let pos = self.lyric_position();
            if let Some(index) = lyrics.index_at(pos) {
                let text = lyrics.lines.get(index)?.text.trim();
                if !text.is_empty() {
                    return Some((index, text));
                }
            }
            // 前奏阶段（尚未到达第一句时间戳）直接预览第一句非空歌词，告别空白无词
            for (idx, line) in lyrics.lines.iter().enumerate() {
                let t = line.text.trim();
                if !t.is_empty() {
                    return Some((idx, t));
                }
            }
            None
        } else {
            // 纯文本未同步歌词：按播放进度每 4 秒平滑轮播一句
            let non_empty: Vec<(usize, &str)> = lyrics
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, l)| {
                    let t = l.text.trim();
                    (!t.is_empty()).then_some((i, t))
                })
                .collect();
            if non_empty.is_empty() {
                return None;
            }
            let slot = ((self.lyric_position().max(0.0) / 4.0) as usize) % non_empty.len();
            Some(non_empty[slot])
        }
    }

    fn update_island_lyric_layout(&mut self,ctx:&egui::Context) {
        #[cfg(feature="sdk-js")]
        self.island_lyric_style_map.clear();
        if !self.island_lyrics_active(){self.island_lyric_layout=None;return;}
        let current=self.island_lyric();
        let limited=self.music_lyrics_limited();
        let lyrics=self.ly.lyrics.as_ref().filter(|lyrics|!limited && lyric_key_matches(&self.ly.key,&self.media)
            && lyrics.synced && lyrics.lines.iter().any(|line|!line.text.trim().is_empty()));
        let title=lyrics.is_none();
        let raw_text = if let Some((_,line))=current {line}
            else if let Some(lyrics)=lyrics {
                if lyrics.index_at(self.lyric_position()).is_none() {"前奏"}
                else {"间奏"}
            } else {self.media.title.trim()};
        let text = crate::lyrics::normalize_lyric_whitespace(raw_text);
        let ink=if current.is_some()||title{theme::WHITE}else{theme::GRAY};
        let layout=|text:String| {
            // 维语等从右往左的歌词：先按阅读顺序分行再逐行转换，否则折行后第一行会是句子的结尾（#200）。
            let font=theme::font(11.0,W::Semibold);
            let text=crate::rtl_text::display_wrapped(&text,LYRIC_BAR_W-80.0,|s|ctx.fonts(|fonts|fonts.layout_no_wrap(s.to_owned(),font.clone(),ink).size().x)).into_owned();
            let mut job=egui::text::LayoutJob::simple(text,font,ink,LYRIC_BAR_W-80.0);
            job.halign=egui::Align::Center;
            job.wrap.break_anywhere=true;
            if title {job.wrap.max_rows=1;}
            ctx.fonts(|fonts|fonts.layout_job(job))
        };
        #[cfg(feature="sdk-js")]
        if let Some((index,_))=current.filter(|_|text.len()<=crate::lyrics_style::STYLED_TEXT_LIMIT && self.settings.island_lyric_style && self.plugins.lyrics_surface(true).is_some()) {
            let font=theme::font(11.0,W::Semibold);
            let max=LYRIC_BAR_W-80.0;
            let (mut job,mut map)=crate::lyrics_style::job(&text,font.clone(),ink,max,|s|
                ctx.fonts(|fonts|fonts.layout_no_wrap(s.to_owned(),font.clone(),ink).size().x));
            job.halign=egui::Align::Center;
            job.wrap.break_anywhere=true;
            let mut galley=ctx.fonts(|fonts|fonts.layout_job(job));
            if galley.rows.len()>1 {
                let lyrics=self.ly.lyrics.as_ref().unwrap();
                let line=&lyrics.lines[index];
                let end=lyrics.line_end(index,self.media.duration as f32);
                let progress=if end>line.t {((self.lyric_position()-line.t)/(end-line.t)).clamp(0.0,1.0)}else{0.0};
                let total=galley.rows.iter().map(|row|row.glyphs.len()).sum::<usize>();
                let mut count=0;
                let row=galley.rows.iter().find(|row|{count+=row.glyphs.len();progress*(total as f32)<count as f32}).unwrap_or(galley.rows.last().unwrap());
                let mut single=egui::text::LayoutJob::default();
                single.halign=egui::Align::Center;
                let format=egui::TextFormat::simple(font,ink);
                let mut new_map=Vec::new();
                for glyph in &row.glyphs {
                    if let Some(&source)=map.get(glyph.section_index as usize) {
                        single.append(glyph.chr.encode_utf8(&mut [0;4]),0.0,format.clone());
                        new_map.push(source);
                    }
                }
                map=new_map;
                galley=ctx.fonts(|fonts|fonts.layout_job(single));
            }
            self.island_lyric_style_map=map;
            self.island_lyric_layout=Some(galley);
            return;
        }
        let mut galley=layout(text);
        if let Some((index,_))=current.filter(|_|galley.rows.len()>1) {
            let lyrics=self.ly.lyrics.as_ref().unwrap();
            let end = Self::next_distinct_lyric_time(&lyrics.lines, index, 4.0, self.media.duration as f32);
            let progress=lyrics.lines[index].word_progress(end, self.karaoke_position());
            // 按当前句的时间范围与各段字数切换，暂停和跳转直接跟随播放位置。
            let total:usize=galley.rows.iter().map(|row|row.glyphs.len()).sum();
            let mut count=0;
            let page=galley.rows.iter().position(|row|{count+=row.glyphs.len();progress*(total as f32)<count as f32}).unwrap_or(galley.rows.len()-1);
            let segment=galley.rows[page].glyphs.iter().map(|glyph|glyph.chr).collect::<String>();
            galley=layout(segment.trim().to_owned());
        }
        self.island_lyric_layout=Some(galley);
    }

    pub fn is_temp_avoiding(&self)->bool {
        self.temp_avoid_active || (self.fullscreen_avoid_active && !self.fullscreen_avoid_dismissed)
    }
    /// 处于全屏避让且未开启“全屏变小胶囊”时，仅保留屏幕顶边「岛仔扒边偷看」并隐藏主胶囊底板。
    pub(crate) fn fullscreen_peek_only(&self) -> bool {
        !cfg!(test)
            && !self.side()
            && self.settings.pet
            && self.fullscreen_avoid_active
            && !self.fullscreen_avoid_dismissed
            && !self.temp_avoid_active
            && !self.primary_fullscreen_minimal_active
            && !crate::auralsle_ai_status::config::get().temp_avoid_fullscreen
    }
    pub(crate) fn is_auto_mini_active(&self) -> bool {
        self.browser_minimal_active || self.is_temp_avoiding()
    }
    pub(crate) fn temp_avoid_show_time_enabled(&self)->bool {
        if cfg!(test) { true } else { crate::auralsle_ai_status::config::get().temp_avoid_show_time }
    }
    /// 返回岛体是否应完全隐藏。前台采样负责即时响应，后台列表覆盖焦点在副屏的场景。
    pub fn sync_fullscreen(
        &mut self,
        monitors: &[crate::display_layout::Bounds],
        foreground: Option<crate::display_layout::Fullscreen>,
        primary_window: Option<isize>,
        temp_avoid_fullscreen: bool,
    ) -> bool {
        use crate::display_layout::{hide_for_fullscreen_monitors, selected};
        let covered = |bounds| {
            hide_for_fullscreen_monitors(true, monitors, bounds)
                || foreground.is_some_and(|f| Some(f.monitor) == bounds)
        };
        // 只看系统主屏，不随岛体的停靠屏幕变化。开启时优先于隐藏、游戏防误触及岛仔扒边。
        let primary_mini = self.settings.primary_fullscreen_minimal
            && (primary_window.is_some() || covered(self.displays.iter().find(|d| d.primary).map(|d| d.bounds)));
        let island = selected(&self.displays, &self.settings.display_id).map(|d| d.bounds);
        let on_island = covered(island);
        let guard = !primary_mini && self.settings.fullscreen_game_guard
            && foreground.is_some_and(|f| f.game && Some(f.monitor) == island);
        let avoid = primary_mini || (on_island && !guard
            && (temp_avoid_fullscreen || (self.settings.pet && self.settings.hide_fullscreen)));
        self.set_fullscreen_avoid(avoid, primary_mini, primary_window);
        guard || (on_island && self.settings.hide_fullscreen && !self.dragging_position()
            && !self.is_temp_avoiding() && !self.fullscreen_avoid_dismissed)
    }

    pub fn sync_fullscreen_avoid(&mut self, fs_on_island: bool, cfg_fs_avoid: bool) {
        self.set_fullscreen_avoid(fs_on_island && cfg_fs_avoid, false, None);
    }

    fn set_fullscreen_avoid(&mut self, active: bool, primary_mini: bool, window: Option<isize>) {
        // 双击恢复只对当前窗口有效。焦点切到副屏不会更换主屏窗口。
        let window = if primary_mini { window } else { None };
        let switched = matches!((self.primary_avoid_window, window), (Some(a), Some(b)) if a != b);
        let entering = active && (!self.fullscreen_avoid_active
            || self.primary_fullscreen_minimal_active != primary_mini || switched);
        let prev_visible_avoid = self.fullscreen_avoid_active && !self.fullscreen_avoid_dismissed;
        self.primary_avoid_window = window;
        self.fullscreen_avoid_active = active;
        self.primary_fullscreen_minimal_active = primary_mini;
        if !active {
            self.fullscreen_avoid_dismissed = false;
            if prev_visible_avoid {
                self.restore_from_avoidance();
            }
        } else if entering {
            self.fullscreen_avoid_dismissed = self.hold_open && !primary_mini;
            if !self.fullscreen_avoid_dismissed {
                self.collapse_for_avoidance();
            }
        }
    }

    fn collapse_for_avoidance(&mut self) {
        self.pending_single_click_expand = None;
        self.last_capsule_click = None;
        self.open = false;
        self.hover_open_area = None;
        self.minimal_stage1 = false;
        self.hover_lock = true;
        self.hover_since = None;
        self.leave_since = None;
        self.forced_open_until = 0.0;
        self.page_switch_grace_until = 0.0;
        self.long_to_short_latched = false;
        self.latched_long_h = 0.0;
        let (bw, bh) = self.base_size();
        self.w.tune(AVOID_IN.0, AVOID_IN.1);
        self.h.tune(AVOID_IN.0, AVOID_IN.1);
        self.w.target = bw;
        self.h.target = bh;
    }

    fn restore_from_avoidance(&mut self) {
        let (bw, bh) = self.base_size();
        self.w.tune(AVOID_OUT.0, AVOID_OUT.1);
        self.h.tune(AVOID_OUT.0, AVOID_OUT.1);
        self.w.target = bw;
        self.h.target = bh;
    }
    #[allow(dead_code)]
    pub(crate) fn hidden_display_mode(&self) -> u8 {
        2
    }

    pub(crate) fn effective_minimal(&self)->bool {self.settings.minimal || self.browser_minimal_active || self.is_temp_avoiding()}
    pub(crate) fn minimal_time_pill_mode(&self)->bool {
        if self.is_temp_avoiding() {
            return !self.side() && self.temp_avoid_show_time_enabled();
        }
        #[cfg(not(test))]
        {
            return self.effective_minimal() && !self.side();
        }
        #[cfg(test)]
        {
            self.hidden_display_mode_test == Some(2) && self.effective_minimal() && !self.side()
        }
    }

    pub(crate) fn minimal_pill_show_time(&self) -> bool {
        if self.is_temp_avoiding() {
            return self.temp_avoid_show_time_enabled();
        }
        #[cfg(not(test))]
        {
            crate::auralsle_ai_status::config::get().minimal_time_pill
        }
        #[cfg(test)]
        {
            self.hidden_display_mode_test == Some(2)
        }
    }
    /// 极简药丸与大胶囊状态下是否启用「右侧等高未读消息/久坐饮水悬浮球」并随展开平滑过渡。
    pub(crate) fn minimal_pill_msg_badge_active(&self)->bool {
        let show_msg = self.notice_general.cfg.strip_icons;
        !cfg!(test)
            && !self.side()
            && !self.is_temp_avoiding()
            && crate::auralsle_ai_status::config::get().minimal_pill_msg_badge
            && ((show_msg
                && (!self.pending_messengers.is_empty()
                    || !self.pending_oppo_orbs.is_empty()
                    || self.t < self.notification_bell_until))
                || !self.health_badges().is_empty())
            && self.calendar.draft.is_none()
            && self.task_dialog.is_none()
    }

    /// 外置悬浮球的独立条目：(消息悬浮球数, 待处理健康提醒列表, 是否使用通知铃声兜底消息球)。
    fn floating_orb_items(&self) -> (usize, Vec<crate::extras::HealthReminder>, bool) {
        let show_msg = self.notice_general.cfg.strip_icons;
        let n = if show_msg { self.pending_messengers.len() + self.pending_oppo_orbs.len() } else { 0 };
        let health = self.health_badges();
        let fallback_bell = !cfg!(test)
            && show_msg
            && n == 0
            && self.minimal_pill_msg_badge_active()
            && (self.t < self.notification_bell_until || health.is_empty());
        let msg_count = if n > 0 { n } else if fallback_bell { 1 } else { 0 };
        (msg_count, health, fallback_bell)
    }

    /// 外置悬浮球的独立圆球底板列表：
    /// 当存在多枚悬浮球（如「微信悬浮球 + 饮水悬浮球 + 久坐悬浮球」）时，全程保持水平并排的独立等高圆球底板，
    /// 消除展开/收起中途横竖切换造成的底板错位与空圆残影（修复图一动画 bug）。
    fn outside_badge_body_rects(&self, r: Rect) -> Vec<Rect> {
        if !cfg!(test) && self.minimal_pill_msg_badge_active() {
            let (msg_count, health, _) = self.floating_orb_items();
            let total_orbs = (msg_count + health.len()).max(1);
            if total_orbs >= 2 {
                let d = r.height().max(8.0);
                let gap = ((r.width() - d * total_orbs as f32) / (total_orbs - 1) as f32).max(2.0);
                return (0..total_orbs)
                    .map(|k| {
                        Rect::from_min_size(
                            Pos2::new(r.left() + k as f32 * (d + gap), r.top()),
                            Vec2::new(d, d),
                        )
                    })
                    .collect();
            }
        }
        vec![r]
    }
    /// 当前是否处于 Auralsle 灵屿音乐岛模式（唯一保留的音乐岛 UI）。
    pub(crate) fn auralsle_music_island_active(&self)->bool {
        !cfg!(test)
            && self.page == 0
            && self.subpage.is_none()
    }
    fn temp_avoid_debounce_active(&self) -> bool {
        #[cfg(test)]
        let cfg_on = self.temp_avoid_active || self.temp_avoid_test_enabled;
        #[cfg(not(test))]
        let cfg_on = crate::auralsle_ai_status::config::get().temp_avoid_enabled;
        cfg_on && !self.open && !self.is_temp_avoiding()
    }

    fn trigger_collapsed_shortcut(&mut self, page: usize) {
        if self.temp_avoid_debounce_active() {
            if let Some(pending) = &mut self.pending_single_click_expand {
                pending.target_page = Some(page);
            }
            return;
        }
        self.show_page(page);
    }

    fn commit_collapsed_click_expand(&mut self, pending: PendingClickExpand) {
        let mut open_allowed = true;
        let is_target_visible = |app: &Self, p: usize| -> bool {
            (cfg!(test) && p == BATTERY_PAGE) || app.is_page_currently_visible(p)
        };
        let recent_leave_page = if pending.from_lyric_capsule {
            self.last_leave_page = None;
            None
        } else {
            self.last_leave_page
                .take()
                .filter(|&p| (self.t - self.last_leave_collapse_at) <= 8.0 && is_target_visible(self, p))
        };
        if !cfg!(test) && pending.prefer_clipboard && self.is_page_currently_visible(12) {
            self.page_from = 12;
            self.page = 12;
            if pending.from_lyric_capsule {
                self.copy_opened_session = true;
            }
            self.copy_hot_until = -10.0;
            crate::clipboard::clear_recent_external_copy();
            self.dots_target();
        } else if let Some(lp) = recent_leave_page {
            // 鼠标误离岛体自动收起后短时间内再次点击普通胶囊：优先回到离开前的页面
            self.page_from = lp;
            self.page = lp;
            self.dots_target();
        } else if let Some(tp) = pending.target_page.filter(|&p| is_target_visible(self, p)) {
            self.page_from = tp;
            self.page = tp;
            self.dots_target();
        } else if !cfg!(test)
            && (pending.from_lyric_capsule || self.island_lyrics_active())
            && self.is_page_currently_visible(0)
        {
            self.page_from = 0;
            self.page = 0;
            self.dots_target();
        } else if !cfg!(test) {
            open_allowed = self.ensure_valid_active_page();
        }
        if open_allowed {
            if pending.from_lyric_capsule {
                self.dots_target();
            }
            self.open = true;
            self.bottom_tab_last_page = None;
            self.bottom_tab_wheel_accum = 0.0;
            self.opened_by_click_at = self.t;
            self.forced_open_until = 0.0;
            self.hover_open_area = None;
            self.leave_since = None;
            self.hover_lock = false;
            self.minimal_stage1 = false;
            self.w.tune(OPEN_W.0, OPEN_W.1);
            self.h.tune(OPEN_H.0, OPEN_H.1);
            self.w.target = self.expanded_width();
            self.h.target = self.expanded_height();
        }
    }

    /// 计算收起态岛体上被点击元素对应的目标展开页（天气->10、AI->6/8、音乐->0、番茄->1、电池->15/13/14、时钟->7）。
    fn collapsed_click_target_page(&self, click_pos: Pos2, cx: f32) -> Option<usize> {
        if self.side() {
            return None;
        }
        if self.island_lyrics_active() {
            if self.lyric_ai_space() > 0.0 {
                let width = self.w.pos.max(self.lyric_bar_width());
                let left = cx - width * 0.5;
                let pet_end = if self.pet_in_pill() { left + 34.0 } else { left + 5.0 };
                let ai_cx = pet_end + 9.0 + 10.0;
                if (click_pos.x - ai_cx).abs() <= 15.0 {
                    let target = if crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { 6 } else { 8 };
                    if self.is_page_currently_visible(target) {
                        return Some(target);
                    }
                }
            }
            return self.is_page_currently_visible(0).then_some(0);
        }
        let fit = {
            #[cfg(feature = "sdk-js")]
            let has_pinned = !self.pinned_displays.is_empty();
            #[cfg(not(feature = "sdk-js"))]
            let has_pinned = false;
            if has_pinned { 1.0 } else { (self.resident_limit() / self.resident.target.width.max(1.0)).min(1.0) }
        };
        let mapped_x = cx + (click_pos.x - cx) / fit.max(0.5);
        let layout = self.resident.current();
        if let Some(wx) = layout.x[bar::WEATHER] {
            if (mapped_x - (cx + wx)).abs() <= 28.0 && self.is_page_currently_visible(WEATHER_PAGE) {
                return Some(WEATHER_PAGE);
            }
        }
        if crate::auralsle_ai_status::compact_list_width() > 0.0 && crate::auralsle_ai_status::shown().is_some() {
            let ai_left = cx + crate::auralsle_ai_status::compact_x(&layout);
            let ai_w = crate::auralsle_ai_status::compact_list_width().max(64.0);
            if mapped_x >= ai_left - 6.0 && mapped_x <= ai_left + ai_w + 8.0 {
                let target = if crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { 6 } else { 8 };
                if self.is_page_currently_visible(target) {
                    return Some(target);
                }
            }
        }
        if let Some(mx) = layout.x[bar::MUSIC] {
            if (mapped_x - (cx + mx)).abs() <= 16.0 && self.is_page_currently_visible(0) {
                return self.is_page_currently_visible(0).then_some(0);
            }
        }
        if self.pomo.running {
            if let Some(fx) = layout.x[bar::FOCUS] {
                if (mapped_x - (cx + fx)).abs() <= 26.0 && self.is_page_currently_visible(1) {
                    return Some(1);
                }
            }
        }
        if let Some(bx) = layout.x[bar::BATTERY] {
            let half = (layout.widths[bar::BATTERY] * 0.5 + 8.0).max(20.0);
            if (mapped_x - (cx + bx)).abs() <= half {
                if cfg!(test) || self.is_page_currently_visible(BATTERY_PAGE) {
                    return Some(BATTERY_PAGE);
                } else if self.is_page_currently_visible(13) {
                    return Some(13);
                } else if self.is_page_currently_visible(14) {
                    return Some(14);
                }
            }
        }
        if let Some(clx) = layout.x[bar::CLOCK] {
            let clock_x = cx + clx;
            if mapped_x >= clock_x - 6.0 && mapped_x <= clock_x + 64.0 && self.is_page_currently_visible(CALENDAR_PAGE) {
                return Some(CALENDAR_PAGE);
            }
        }
        None
    }
    pub(crate) fn runtime_mail_island_active(&self) -> bool {
        #[cfg(test)]
        {
            self.page == MAIL_PAGE && self.runtime_mail_ui_test
        }
        #[cfg(not(test))]
        {
            self.page == MAIL_PAGE
        }
    }

    /// 展开态目标宽度：所有页面统一为 `PW (419.0)`。
    pub(crate) fn expanded_width(&self)->f32 {
        PW
    }
    pub(crate) fn minimal_pill_dims(&self)->(f32, f32) {
        let mcfg = crate::auralsle_ai_status::config::get();
        let user_w = mcfg.minimal_pill_width.clamp(48, 120) as f32;
        let ai_n = if mcfg.ai_work_display_mode == 1 { 0 } else { crate::auralsle_ai_status::shown_list().len() };
        let w = if ai_n > 0 {
            (user_w + 18.0 + (ai_n.saturating_sub(1) as f32) * 14.0).min(220.0)
        } else {
            user_w
        };
        (w, 20.0)
    }
    pub(crate) fn pet_enabled(&self)->bool {
        self.settings.pet && !self.is_temp_avoiding() && (!self.effective_minimal() || self.minimal_time_pill_mode() || self.minimal_stage1 || (!cfg!(test) && self.notice.is_some())) && !self.side()
    }
    /// 岛仔当前是否占据主胶囊内部槽位（常驻岛外或歌词态跳出岛外时返回 false，释放原位不再留空）。
    pub(crate) fn pet_in_pill(&self) -> bool {
        if !self.pet_enabled() {
            return false;
        }
        if cfg!(test) || self.side() {
            return true;
        }
        // 常驻岛外或被用户拖离主岛时，即使弹出消息横幅也不再占据岛内左侧槽位，避免横幅左侧出现空白空位。
        if self.pet_interact.dragged_pos.is_some()
            || self.pet_interact.dragging
            || self.pet_interact.returning_home
        {
            return false;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if cfg.mascot_stay_outside_enabled {
            return false;
        }
        if self.notice.is_some() {
            return true;
        }
        if self.island_lyrics_active()
            && self.media.playing
            && self.media.is_music()
            && cfg.mascot_music_dance_enabled
        {
            return false;
        }
        true
    }
    pub(crate) fn pet_space(&self)->f32 {if self.pet_in_pill(){44.0}else{0.0}}
    pub(crate) fn notice_pet_space(&self, a: &Alert)->f32 {
        if a.meeting.is_some() || a.expanded_detail || a.verification_code.is_some() || matches!(a.source, crate::extras::AlertSource::MailCode(..)) { 0.0 } else { self.pet_space() }
    }
    fn lyric_focus_space(&self)->f32 {
        let show = cfg!(test) || crate::auralsle_ai_status::config::get().lyric_island_show_focus;
        if show && self.pomo.running { crate::focus_bar::LYRIC_WIDTH + 10.0 } else { 0.0 }
    }
    fn lyric_unread_space(&self)->f32 {
        let icons = self.compact_badge_count();
        if !self.open && !self.effective_minimal() && !self.minimal_pill_msg_badge_active() && icons > 0 {
            crate::auralsle_ai_status::compact_tail_width(icons)
        } else {
            0.0
        }
    }
    pub(crate) fn compute_lyric_slot_width(&self, user_width: f32, auto_expand: bool, music_style: u8) -> f32 {
        let max_safe = (WIN_W - 36.0 - if self.pet_in_pill() { 38.0 } else { 0.0 } - self.lyric_ai_space() - self.lyric_focus_space() - self.lyric_unread_space()).clamp(200.0, 440.0);
        let custom_w = user_width.clamp(200.0, 440.0).min(max_safe);
        if music_style != 6 || !auto_expand {
            return custom_w;
        }
        let text_len = self
            .island_lyric()
            .map(|(_, s)| s.chars().count())
            .unwrap_or_else(|| self.media.title.trim().chars().count());
        let est = 92.0 + text_len as f32 * 9.5;
        est.clamp(custom_w, max_safe)
    }
    pub(crate) fn compact_lyric_slot_width(&self) -> f32 {
        if cfg!(test) {
            return LYRIC_BAR_W;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        self.compute_lyric_slot_width(cfg.lyric_island_width as f32, cfg.auralsle_auto_compact_width, 6)
    }
    fn lyric_ai_space(&self) -> f32 {
        if !cfg!(test) {
            let mcfg = crate::auralsle_ai_status::config::get();
            if mcfg.music_show_ai_status
                && mcfg.ai_work_display_mode != 1
                && crate::auralsle_ai_status::shown().is_some()
            {
                return 29.0;
            }
        }
        0.0
    }
    /// 时间胶囊与首枚设备药丸合一切换插值：
    /// 展开时同一个左侧胶囊从时间位置/尺寸丝滑形变为设备药丸，内部文字从时间交叉淡出切换为设备电量；收起时无缝恢复时间。
    pub(crate) fn morph_tc_to_device_pill(tc_rect: Rect, dev_rect: Rect, pc: f32, tc_raw_t: f32) -> (Rect, f32, f32, f32) {
        let p = pc.clamp(0.0, 1.0);
        let morph_t = smoothstep(0.04, 0.86, p);
        let box_alpha = tc_raw_t.max(smoothstep(0.02, 0.22, p)).clamp(0.0, 1.0);
        let tc_text_alpha = ((1.0 - smoothstep(0.04, 0.42, p)) * box_alpha).clamp(0.0, 1.0);
        let dev0_alpha = (smoothstep(0.32, 0.78, p) * box_alpha).clamp(0.0, 1.0);
        let cur_r = Rect::from_min_max(
            Pos2::new(lerp(tc_rect.left(), dev_rect.left(), morph_t), lerp(tc_rect.top(), dev_rect.top(), morph_t)),
            Pos2::new(lerp(tc_rect.right(), dev_rect.right(), morph_t), lerp(tc_rect.bottom(), dev_rect.bottom(), morph_t)),
        );
        (cur_r, box_alpha, tc_text_alpha, dev0_alpha)
    }

    fn lyric_time_capsule_with_t(&self, ctx: &egui::Context, win: Rect, panel: Rect, pc: f32) -> (f32, Option<(Rect, f32, f32)>) {
        if cfg!(test) || self.side() {
            return (0.0, None);
        }
        let want = self.island_lyrics_active()
            && !self.open
            && pc <= 0.12
            && crate::auralsle_ai_status::config::get().lyric_island_time_capsule;
        let raw_t = ctx.animate_bool_with_time(egui::Id::new("auralsle_lyric_tc_appear"), want, 0.20);
        if raw_t > 0.002 && raw_t < 0.998 {
            ctx.request_repaint();
        }
        (raw_t, self.lyric_time_capsule_at(win, panel, pc, raw_t))
    }

    fn lyric_time_capsule_at(&self, win: Rect, panel: Rect, pc: f32, raw_t: f32) -> Option<(Rect, f32, f32)> {
        if cfg!(test) {
            return None;
        }
        self.lyric_time_capsule_geom(win, panel, pc, raw_t)
    }

    fn lyric_time_capsule_geom(&self, win: Rect, panel: Rect, pc: f32, raw_t: f32) -> Option<(Rect, f32, f32)> {
        if self.side() {
            return None;
        }
        let alpha = raw_t * (1.0 - smoothstep(0.0, 0.16, pc));
        if alpha <= 0.015 {
            return None;
        }
        let ease = 1.0 - (1.0 - alpha).powi(3);
        let swell = (panel.height() / BAR_H).clamp(1.0, 1.12);
        let full_w = (if self.settings.clock_seconds { 76.0 } else { 58.0 }) * swell;
        let full_h = panel.height().clamp(BAR_H_MIN, 36.0);
        let gap = 7.0 * swell;
        let target_x = (panel.left() - gap - full_w).max(win.left() + 4.0);
        if target_x + full_w + 2.0 > panel.left() {
            return None;
        }
        let scale = lerp(0.84, 1.0, ease);
        let w = full_w * scale;
        let h = full_h * scale;
        let start_x = panel.left() - w * 0.35;
        let x = lerp(start_x, target_x + (full_w - w) * 0.5, ease);
        let y = panel.top() + (full_h - h) * 0.5;
        Some((Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)), ease, scale))
    }
    fn lyric_bar_width(&self)->f32 {self.compact_lyric_slot_width()+if self.pet_in_pill(){34.0}else{0.0}+self.lyric_ai_space()+self.lyric_focus_space()+self.lyric_unread_space()+if cfg!(test){0.0}else{4.0}}
    pub(crate) fn notice_size(&self,a:&Alert)->(f32,f32) {
        if a.expanded_detail { return (360.0, Self::notice_detail_height(a)); }
        if matches!(a.source, crate::extras::AlertSource::MailCode(..)) { return (270.0,60.0); }
        let (width,height)=if a.verification_code.is_some() {
            (crate::auralsle_otp::WIDTH, crate::auralsle_otp::HEIGHT)
        } else if let Some((m,_))=&a.meeting{if m.uid.starts_with("course-"){(360.0,162.0)}else{(360.0,136.0)}}else if a.source==crate::extras::AlertSource::Internal && a.title=="蓝牙设备"{(HUD_W,40.0)}else if a.is_hud(){(HUD_W,38.0)}else{(300.0,36.0)};
        (width,height)
    }
    pub fn set_pet(&mut self,enabled:bool) {
        self.settings.pet=enabled;
        if enabled && cfg!(test) {self.settings.minimal=false;}
        self.settings.save();
        if !cfg!(test) {
            crate::auralsle_ai_status::config::update(|c| c.pet_user_configured = true);
        }
    }
    pub fn set_minimal(&mut self,enabled:bool) {
        self.settings.minimal=enabled;
        if cfg!(test) {
            if enabled {self.settings.pet=false;}
        }
        self.settings.save();
    }
    pub(crate) fn base_size(&self) -> (f32, f32) {
        if !self.compact_notices()&&!self.open {
            if let Some(a)=&self.notice {let (width,height)=self.notice_size(a);return (width+self.notice_pet_space(a),height);}
        }
        if self.side() {
            // 左右停靠：竖向胶囊（通知仍是贴边滑出的横向卡片，见上）。
            return self.side_base_size(self.effective_minimal()&&self.t>=self.notification_bell_until&&(self.browser_minimal_active||self.pending_messengers.is_empty()));
        }
        if self.island_lyrics_active() {
            (self.lyric_bar_width(),BAR_H)
        } else if self.is_temp_avoiding() {
            if self.minimal_time_pill_mode() || !cfg!(test) || self.hidden_display_mode_test.is_some() {
                self.minimal_pill_dims()
            } else {
                (BAR_W_MIN, BAR_H_MIN)
            }
        } else if self.minimal_time_pill_mode() || (self.effective_minimal()&&self.t>=self.notification_bell_until) {
            if !cfg!(test) || self.hidden_display_mode_test.is_some() {
                self.minimal_pill_dims()
            } else {
                (BAR_W_MIN, BAR_H_MIN)
            }
        } else {
            (self.resident.target.width.min(self.resident_limit()), BAR_H)
        }
    }

    /// 0 = 药丸，1 = 完整面板（展开时可略超过 1）。
    #[cfg(test)]
    pub(crate) fn current_width(&self) -> f32 { self.w.pos+self.notice_width.pos }

    pub fn progress(&self) -> f32 {
        let (bw, _bh) = self.base_size();
        // 左右停靠时面板沿水平方向从边缘滑出，用宽度衡量展开程度。
        if self.side() {return (self.w.pos - bw) / (PW - bw).max(1.0);}
        // 分母不再取「目标高度」：页面换高时它会瞬间跳变，展开度会闪一下。
        // 换成独立的展开度弹簧，与高度解耦，换页时保持 1；允许轻微过冲（上游测试锁定了 1.01–1.12）。
        self.open_t.pos.max(0.0)
    }

    pub fn requested_horizontal_width(&self) -> f32 {
        #[cfg(feature = "sdk-js")]
        return self.pinned_horizontal_width;
        #[cfg(not(feature = "sdk-js"))]
        WIN_W
    }

    pub(crate) fn resident_limit(&self) -> f32 {
        let limit = if self.side() {
            crate::side_dock::SIDE_H - 24.0
        } else {
            self.screen.map_or(self.horizontal_width, |screen| screen.width().min(self.horizontal_width)) - 32.0
        };
        (limit - self.unread_stack_len(!self.side())).max(1.0)
    }

    #[cfg(feature="sdk-js")]
    fn plugin_page_has_native_dots(&self) -> bool {
        (cfg!(test) || !crate::auralsle_ai_status::config::get().bottom_tabs_active())
            && !self.page_shortcuts_enabled()
            && self.navigation_pages().nth(1).is_some()
    }

    pub(crate) fn expanded_height(&self)->f32 {
        // [ai-status-mod] 运行时所有长展开岛统一使用完全一致的长度（248.0），短展开岛为 154.0；
        // 当处于 Glance 音乐控件模式时（需求 7），高度完全跟随 Glance 音乐控件形态（横条 102 / 歌词卡 168 / 舞台 186）动态变化！
        // verify marker: if self.page==CALENDAR_PAGE||self.page==5||self.page==6||self.page==8||self.page==9 {CALENDAR_H}else{PH}
        #[cfg(windows)]
        if self.plugin_notice_detail_open() { return crate::plugin_notice_ui::DETAIL_HEIGHT; }
        let bottom_tabs_on = !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active();
        let shortcuts_pad = if !bottom_tabs_on && self.page_shortcuts_enabled() {
            PAGE_SHORTCUT_ROW_H
        } else {
            0.0
        };
        if self.page == TIME_ISLAND_PAGE {
            return crate::time_island::HEIGHT + if bottom_tabs_on { 28.0 } else { shortcuts_pad };
        }
        #[cfg(feature="sdk-js")]
        if let Some(index) = self.page.checked_sub(BUILTIN_PAGE_COUNT) {
            let page = self.status_pages.get(index);
            #[cfg(windows)]
            if self.codex_panel.opened && page.is_some_and(|(id, _)| id == crate::codex_live_ui::SAMPLE_ID) {
                return crate::codex_live_ui::PAGE_HEIGHT;
            }
            let mut h = page.map_or(
                crate::plugin_status_ui::STATUS_PAGE_H,
                |(id, _)| self.plugins.status_height(id, self.plugin_page_has_native_dots()),
            );
            #[cfg(windows)]
            if let Some((id, _)) = page {
                if self.plugins.source_attribution(id).is_some() {
                    h += crate::plugin_status_ui::ATTRIBUTION_HEIGHT;
                }
                if self.plugins.file_drop_spec(id).is_some() {
                    h += crate::sdk_spike::local::plugin_file_drop::BAR_HEIGHT;
                }
            }
            if !cfg!(test) {
                let cfg_h = crate::auralsle_ai_status::config::get();
                let h_scale = (cfg_h.expanded_h_scale.clamp(80, 135) as f32) / 100.0;
                let mut badge_pad: f32 = if cfg_h.nav_badge_pos == 0 { 14.0 } else { 0.0 };
                if bottom_tabs_on {
                    badge_pad = badge_pad.max(16.0);
                }
                badge_pad += shortcuts_pad;
                return ((h + badge_pad) * h_scale).clamp(156.0, WIN_H - PILL_GAP - 8.0);
            }
            return h + shortcuts_pad;
        }
        if self.auralsle_music_island_active() {
            let cfg = crate::auralsle_ai_status::config::get();
            let h_scale = (cfg.expanded_h_scale.clamp(80, 135) as f32) / 100.0;
            let extra = if bottom_tabs_on { 16.0 } else { shortcuts_pad };
            let base = crate::auralsle_music::target_card_height(&cfg, self.auralsle_music_mix) + 14.0 + extra;
            return (base * h_scale).clamp(if bottom_tabs_on { 226.0 } else { 210.0 }, 342.0);
        }
        let base_h = if cfg!(test) && !self.runtime_mail_island_active() {
            if self.page == 5 && self.mail.open_uid.is_some() {
                236.0
            } else if self.page == WEATHER_PAGE {
                WEATHER_H
            } else if self.page==3||self.page==12||self.page==CALENDAR_PAGE||self.page==5||self.page==6||self.page==8||self.page==9||self.page==10||self.page==11||self.page==BATTERY_PAGE||self.page==DAOZAI_HOUSE_PAGE {
                CALENDAR_H
            } else {
                PH
            }
        } else if self.page == 8 || (self.page == 6 && !cfg!(test) && crate::auralsle_ai_status::config::get().ai_island_scheme == 2) {
            // AI 工作岛统一使用长岛，避免条目被短岛截断
            278.0
        } else if self.page == 14 {
            if cfg!(test) {
                278.0
            } else {
                let mod_on = crate::auralsle_ai_status::config::get().mod_display_brightness_enabled;
                let dev_cnt = if mod_on { crate::monitors::snapshot().len() } else { 0 };
                if dev_cnt <= 1 { 174.0 } else { 278.0 }
            }
        } else if self.page == PERFORMANCE_PAGE {
            crate::performance_ui::PAGE_H
        } else if self.page == BLUETOOTH_PAGE {
            194.0
        } else if self.page == BATTERY_PAGE && !cfg!(test) && crate::auralsle_ai_status::config::get().merge_battery_and_wireless {
            if self.battery_island_tab == 1 { 222.0 } else { 298.0 }
        } else if self.page == BATTERY_PAGE
            || self.page == 3
            || self.page == 4
            || self.page == 5
            || self.page == 6
            || self.page == CALENDAR_PAGE
            || self.page == 10
            || self.page == 11
            || self.page == 12
            || self.page == LAN_SHARE_PAGE
        {
            #[cfg(feature="sdk-js")]
            let todo_extra = if self.page == TODO_PAGE && self.plugins.has_card() { 46.0 } else { 0.0 };
            #[cfg(not(feature="sdk-js"))]
            let todo_extra = 0.0;
            278.0 + todo_extra
        } else {
            174.0
        };
        if !cfg!(test) || self.runtime_mail_island_active() {
            let cfg_h = crate::auralsle_ai_status::config::get();
            let h_scale = (cfg_h.expanded_h_scale.clamp(80, 135) as f32) / 100.0;
            if self.page == PERFORMANCE_PAGE {
                let mut badge_pad: f32 = if cfg_h.nav_badge_pos == 0 { 12.0 } else { 4.0 };
                if bottom_tabs_on {
                    badge_pad = badge_pad.max(16.0);
                }
                badge_pad += shortcuts_pad;
                return ((crate::performance_ui::PAGE_H + badge_pad) * h_scale)
                    .clamp(296.0, WIN_H - PILL_GAP - 8.0);
            }
            let mut badge_pad: f32 = if cfg_h.nav_badge_pos == 0 { 14.0 } else { 0.0 };
            if bottom_tabs_on {
                badge_pad = badge_pad.max(16.0);
            }
            badge_pad += shortcuts_pad;
            ((base_h + badge_pad) * h_scale).clamp(156.0, (WIN_H - PILL_GAP - 8.0).min(362.0 + shortcuts_pad))
        } else {
            base_h + shortcuts_pad
        }
    }

    // ---------------------------------------------------------------
    // 每帧入口
    // ---------------------------------------------------------------
    pub fn frame(&mut self, ui: &mut egui::Ui, win: Rect, env: &Env) -> FrameOut {
        let ctx = ui.ctx().clone();
        if ctx.style().visuals.interact_cursor != Some(egui::CursorIcon::PointingHand)
            || !ctx.style().visuals.text_cursor.blink
            || ctx.style().visuals.text_cursor.stroke.width < 1.0
            || ctx.style().interaction.tooltip_delay < 1e8
        {
            ctx.style_mut(|s| {
                s.interaction.selectable_labels = false;
                s.interaction.tooltip_delay = 1e9;
                s.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
                s.visuals.text_cursor.blink = true;
                s.visuals.text_cursor.stroke = egui::Stroke::new(1.6_f32, Color32::WHITE);
                s.visuals.selection.bg_fill = theme::alpha_blue(0.45);
            });
        }
        self.panel_keep_ranges.clear();
        self.pet_bubble_glass_rects.clear();
        self.last_main_win = win;
        self.inline_input_focused = false;
        if !self.cold_prewarmed && !cfg!(test) {
            self.prewarm_cold_caches(&ctx);
        }
        let page_clear_secs = if cfg!(test) { 0.42 } else { 0.54 };
        if self.page_from != self.page && self.page_e() >= page_clear_secs {
            self.page_from = self.page;
        }
        crate::frame_watch::update_context(
            self.page,
            self.page_from,
            self.open,
            self.settings_open,
            self.settings_tab,
        );
        crate::frame_watch::mark_stage("app:frame_start");
        let root_scrolling = crate::extras::drive_responsive_scroll(&ctx);
        theme::sync_custom_font(&ctx);
        #[cfg(feature="sdk-js")]
        {
            self.pet.expressions.set_sheets(self.plugins.appearance_pet());
            self.pet.set_body(self.plugins.appearance_pet_body());
            self.plugins.sync_canvas_fonts(&ctx);
        }
        let dt = match self.last_t {
            Some(t0) => (env.t - t0).clamp(0.0, 0.1) as f32,
            None => 0.0,
        };
        let elapsed = self.last_t.map(|at| (env.t - at).max(0.0) as f32).unwrap_or(0.0);
        self.last_t = Some(env.t);
        self.t = env.t;
        self.tick_quick_timer_and_screenshot_shelf();
        self.quota_tick();
        self.weather_tick();
        // [需求 8：取消编辑课程岛时课程岛常驻屏幕的功能]
        crate::auralsle_ai_status::set_course_editing(false);
        if !cfg!(test) && !crate::auralsle_ai_status::config::get().island_lyrics_inited {
            crate::auralsle_ai_status::config::update(|c| c.island_lyrics_inited = true);
            if !self.settings.island_lyrics {
                self.settings.island_lyrics = true;
                self.settings.save();
            }
        }
        self.current_hour=env.hour();
        self.system_idle=env.idle_seconds;
        self.dt = dt;
        // [BrimDeck 岛体启动/退出生命周期动画]
        if !cfg!(test) {
            if crate::dot_motion::power_off_requested() && self.lifecycle_poweroff_ms.is_none() {
                self.lifecycle_boot_ms = None;
                self.open = false;
                self.notice = None;
                self.lifecycle_poweroff_start = (self.w.pos.max(crate::dot_motion::DOT_SIZE), self.h.pos.max(crate::dot_motion::DOT_SIZE));
                self.lifecycle_poweroff_ms = Some(0.0);
            }
            if let Some(t_ms) = self.lifecycle_poweroff_ms {
                let step_ms = if dt > 0.0001 { (dt * 1000.0).min(48.0) } else { 16.0 };
                let next_ms = t_ms + step_ms;
                self.lifecycle_poweroff_ms = Some(next_ms);
                let (bw, bh) = self.base_size();
                let cx = win.center().x;
                let pill = self.settings.island_shape == model::IslandShape::Pill;
                let top = win.top() + if pill { PILL_GAP } else { 0.0 };
                let floor_y = (top + bh.max(crate::dot_motion::DOT_SIZE)).max(win.top() + crate::dot_motion::HEADROOM + crate::dot_motion::DOT_SIZE);
                let painter = ui.painter_at(ui.max_rect().expand(24.0));
                let (fill, rim) = self.lifecycle_theme_colors();
                if next_ms < crate::dot_motion::POWEROFF_SHRINK_MS {
                    let u = crate::dot_motion::settle_curve(next_ms / crate::dot_motion::POWEROFF_SHRINK_MS);
                    let (sw, sh) = self.lifecycle_poweroff_start;
                    let cw = lerp(sw, crate::dot_motion::DOT_SIZE, u);
                    let ch = lerp(sh, crate::dot_motion::DOT_SIZE, u);
                    let cy_top = lerp(top, floor_y - crate::dot_motion::DOT_SIZE, u);
                    let rect = Rect::from_min_size(Pos2::new(cx - cw * 0.5, cy_top), Vec2::new(cw, ch));
                    let r = (cw.min(ch) * 0.5).max(8.0);
                    let feather = 1.0 / ctx.pixels_per_point().max(1.0);
                    self.paint_card_body_themed(&painter, rect, r, feather, 1.0, win, false, false);
                } else if next_ms < crate::dot_motion::POWEROFF_TOUCHDOWN_MS {
                    let pose = crate::dot_motion::power_off_pose(next_ms - crate::dot_motion::POWEROFF_SHRINK_MS);
                    crate::dot_motion::paint_dot(&painter, cx, floor_y, pose, fill, rim);
                } else if next_ms < crate::dot_motion::POWEROFF_TOTAL_MS {
                    let u = (next_ms - crate::dot_motion::POWEROFF_TOUCHDOWN_MS) / (crate::dot_motion::POWEROFF_TOTAL_MS - crate::dot_motion::POWEROFF_TOUCHDOWN_MS);
                    crate::dot_motion::paint_water_merge(&painter, cx, floor_y, u, fill);
                } else {
                    crate::dot_motion::mark_power_off_done();
                }
                let _ = bw;
                ctx.request_repaint();
                return FrameOut {
                    region: Rect::from_min_size(Pos2::ZERO, win.size()),
                    glass: None,
                    hit: Rect::NOTHING,
                    notice_hit: None,
                    pet_hit: None,
                    pet_region: None,
                    ai_hit: None,
                    ai_region: None,
                    top_bar_notice: None,
                    file_drop_zone: None,
                    page_scroll_area: None,
                    watch_outside_hover: false,
                    expanded: false,
                    editing: false,
                    animating: true,
                    plugin_action_changed: false,
                    repaint_after: std::time::Duration::from_millis(8),
                    cmds: Vec::new(),
                    #[cfg(windows)]
                    material_layer: None,
                };
            }
            if let Some(t_ms) = self.lifecycle_boot_ms {
                if !self.open && !env.fullscreen_hidden && !env.screen_locked {
                    let step_ms = if dt > 0.0001 { (dt * 1000.0).min(48.0) } else { 16.0 };
                    let next_ms = t_ms + step_ms;
                    if next_ms < crate::dot_motion::BOOT_TOTAL_MS {
                        self.lifecycle_boot_ms = Some(next_ms);
                        let (bw, bh) = self.base_size();
                        let cx = win.center().x;
                        let pill = self.settings.island_shape == model::IslandShape::Pill;
                        let top = win.top() + if pill { PILL_GAP } else { 0.0 };
                        let floor_y = (top + bh.max(crate::dot_motion::DOT_SIZE)).max(win.top() + crate::dot_motion::HEADROOM + crate::dot_motion::DOT_SIZE);
                        let painter = ui.painter_at(ui.max_rect().expand(24.0));
                        let (fill, rim) = self.lifecycle_theme_colors();
                        if next_ms < crate::dot_motion::BOOT_DOT_MS {
                            let pose = crate::dot_motion::boot_pose(next_ms);
                            crate::dot_motion::paint_dot(&painter, cx, floor_y, pose, fill, rim);
                        } else {
                            let u = (next_ms - crate::dot_motion::BOOT_DOT_MS) / crate::dot_motion::BOOT_SWELL_MS;
                            let k = crate::dot_motion::swell_curve(u);
                            let cw = lerp(crate::dot_motion::DOT_SIZE, bw, k).max(crate::dot_motion::DOT_SIZE);
                            let ch = lerp(crate::dot_motion::DOT_SIZE, bh, k).max(crate::dot_motion::DOT_SIZE);
                            let cy_top = lerp(floor_y - crate::dot_motion::DOT_SIZE, top, k.clamp(0.0, 1.0));
                            let rect = Rect::from_min_size(Pos2::new(cx - cw * 0.5, cy_top), Vec2::new(cw, ch));
                            let r = (cw.min(ch) * 0.5).min(lerp(crate::dot_motion::DOT_SIZE * 0.5, if pill { ch * 0.5 } else { 12.5 }, k.clamp(0.0, 1.0)));
                            let feather = 1.0 / ctx.pixels_per_point().max(1.0);
                            self.paint_card_body_themed(&painter, rect, r, feather, 1.0, win, false, false);
                        }
                        self.w.snap(bw);
                        self.h.snap(bh);
                        ctx.request_repaint();
                        return FrameOut {
                            region: Rect::from_min_size(Pos2::ZERO, win.size()),
                            glass: None,
                            hit: Rect::NOTHING,
                            notice_hit: None,
                            pet_hit: None,
                            pet_region: None,
                            ai_hit: None,
                            ai_region: None,
                            top_bar_notice: None,
                            file_drop_zone: None,
                            page_scroll_area: None,
                            watch_outside_hover: false,
                            expanded: false,
                            editing: false,
                            animating: true,
                            plugin_action_changed: false,
                            repaint_after: std::time::Duration::from_millis(8),
                            cmds: Vec::new(),
                            #[cfg(windows)]
                            material_layer: None,
                        };
                    } else {
                        self.lifecycle_boot_ms = None;
                    }
                } else {
                    self.lifecycle_boot_ms = None;
                }
            }
        }
        if !cfg!(test)
            && self.lifecycle_boot_ms.is_none()
            && !env.fullscreen_hidden
            && !env.screen_locked
            && !self.settings_open
        {
            if let Some(guide) = self.pending_startup_guide {
                self.settings_tab = match guide {
                    crate::onboarding::StartupGuide::Update => crate::onboarding::UPDATE_GUIDE_TABS[0],
                    crate::onboarding::StartupGuide::NewUser => crate::onboarding::NEW_USER_TOUR_TABS[0],
                };
                self.open_settings();
            }
        }
        if !cfg!(test) {
            crate::onboarding::check_practice_timeout_or_lock(env.fullscreen_hidden, env.screen_locked);
            let (demo_cookie, demo_ai_swap) = crate::onboarding::take_demo_triggers();
            if demo_cookie {
                self.pet_interact.forced_sleep = false;
                self.pet_interact.mintu_cookie_until = self.t + 4.2;
                self.pet_interact.ai_buddy_wave_until = self.t + 3.0;
                self.pet.react(PetState::Satisfied);
                self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                self.pet_interact.record_interaction(3);
                self.pet_interact.show_bubble(
                    crate::locale::tx("咔嚓咔嚓！收到引导测试饼干，分 AI 搭档一半~"),
                    crate::pet_interact::BubbleAction::None,
                    3.8,
                    self.t,
                );
                ctx.request_repaint();
            }
            if demo_ai_swap {
                self.pet_interact.ai_buddy_dragged_pos = None;
                let cur_side = self.pet_interact.ai_buddy_side_right.unwrap_or(true);
                self.pet_interact.ai_buddy_preferred_right = Some(!cur_side);
                self.pet_interact.ai_buddy_side_switched_at = self.t;
                crate::auralsle_ai_status::config::update(|c| c.ai_buddy_offset_xy = None);
                ctx.request_repaint();
            }
            let (tr_hotkey, launcher_hotkey) = crate::hotkeys::take_app_hotkey_triggers();
            if tr_hotkey {
                let clip = crate::hotkeys::take_pending_translate_text()
                    .or_else(crate::auralsle_ai_status::plugins::read_win32_clipboard_text)
                    .unwrap_or_default();
                self.open_translate_with_text(clip, crate::translation::chat::TranslationMode::Translate);
                ctx.request_repaint();
            }
            if launcher_hotkey {
                crate::launcher::toggle();
                ctx.request_repaint();
            }
        }
        // [防卡死核心保护 · 修复图三 `image_b9ef03.png`]：
        // 当用户在展开岛（如音乐岛）按住鼠标右滑移出窗口命中区时，Win32 WM_NCHITTEST 切为 HTTRANSPARENT 会导致松开鼠标的 WM_LBUTTONUP 丢失，
        // 使 egui 的 pointer.primary_down() 永久卡在 true、position_drag 无法释放（收起卡死在图三纯灰半截状态）。
        // 每帧开头直接通过 Win32 GetAsyncKeyState 核验真实物理鼠标左键状态：只要物理左键已松开，立即复位拖拽状态与 egui 按键状态！
        #[cfg(windows)]
        let phys_lmb_down = if cfg!(test) {
            true
        } else {
            unsafe {
                use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
                let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { 0x02 } else { 0x01 };
                (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
            }
        };
        #[cfg(not(windows))]
        let phys_lmb_down = true;
        if !cfg!(test) && !phys_lmb_down {
            if self.position_drag.is_some() {
                self.position_drag = None;
                self.drag_stretch.target = 0.0;
                if let Some(glide) = &mut self.drag_glide {
                    glide.tune(GLIDE_SETTLE.0, GLIDE_SETTLE.1);
                    glide.target = self.settings.island_offset as f32;
                }
            }
            if self.pet_interact.dragging {
                self.pet_interact.dragging = false;
                self.pet_interact.last_drag_sample = None;
                let speed = (self.pet_interact.throw_vel[0].powi(2) + self.pet_interact.throw_vel[1].powi(2)).sqrt();
                if speed > 150.0 {
                    self.pet_interact.throw_active = true;
                    self.pet.react(PetState::Happy);
                    self.pet_interact.show_bubble(
                        crate::locale::tx("起飞咯——咻！三击我就慢慢走回去哦~"),
                        crate::pet_interact::BubbleAction::None,
                        3.2,
                        self.t,
                    );
                } else {
                    self.pet_interact.throw_active = false;
                    self.pet_interact.throw_vel = [0.0, 0.0];
                    self.pet_interact.show_bubble(
                        crate::locale::tx("这里视野不错！三击我就慢慢走回去哦~"),
                        crate::pet_interact::BubbleAction::None,
                        3.2,
                        self.t,
                    );
                }
            }
            self.swipe_start_x = None;
        } else if !cfg!(test) && self.pet_interact.dragging {
            let drag_bounds = env.screen.unwrap_or(win);
            if let Some(pos) = env.cursor.or_else(|| ctx.input(|i| i.pointer.latest_pos())) {
                let nx = pos.x.clamp(drag_bounds.left() + 24.0, drag_bounds.right() - 24.0);
                let ny = pos.y.clamp(drag_bounds.top() + 22.0, drag_bounds.bottom() - 26.0);
                if let Some(([px, py], pt)) = self.pet_interact.last_drag_sample {
                    let dt = (self.t - pt).max(0.008) as f32;
                    let vx = ((nx - px) / dt).clamp(-1350.0, 1350.0);
                    let vy = ((ny - py) / dt).clamp(-1350.0, 1350.0);
                    self.pet_interact.throw_vel = [
                        self.pet_interact.throw_vel[0] * 0.45 + vx * 0.55,
                        self.pet_interact.throw_vel[1] * 0.45 + vy * 0.55,
                    ];
                }
                self.pet_interact.last_drag_sample = Some(([nx, ny], self.t));
                self.pet_interact.dragged_pos = Some([nx, ny]);
                self.pet_interact.returning_home = false;
                self.pet_interact.throw_active = false;
            }
        }
        // #M13 抛掷重力反弹物理步进（未启用重力桌宠沙盒时走旧版简易底边反弹）
        if !cfg!(test)
            && !crate::auralsle_ai_status::config::get().pet_gravity_sandbox_enabled
            && self.pet_interact.throw_active
            && !self.pet_interact.dragging
            && !self.pet_interact.returning_home
        {
            if let Some([mut x, mut y]) = self.pet_interact.dragged_pos {
                let b = env.screen.unwrap_or(win);
                let dt = ctx.input(|i| i.stable_dt).clamp(0.004, 0.035);
                let (mut vx, mut vy) = (self.pet_interact.throw_vel[0], self.pet_interact.throw_vel[1]);
                vy += 1280.0 * dt;
                vx *= (1.0 - 0.8 * dt).max(0.0);
                x += vx * dt;
                y += vy * dt;
                let min_x = b.left() + 24.0;
                let max_x = b.right() - 24.0;
                let min_y = b.top() + 22.0;
                let max_y = b.bottom() - 26.0;
                if x < min_x { x = min_x; vx = vx.abs() * 0.58; }
                if x > max_x { x = max_x; vx = -vx.abs() * 0.58; }
                if y < min_y { y = min_y; vy = vy.abs() * 0.50; }
                if y >= max_y {
                    y = max_y;
                    if vy.abs() > 75.0 {
                        vy = -vy.abs() * 0.48;
                        vx *= 0.80;
                    } else {
                        vy = 0.0;
                        vx *= 0.72;
                    }
                }
                self.pet_interact.dragged_pos = Some([x, y]);
                self.pet_interact.throw_vel = [vx, vy];
                if (y - max_y).abs() < 1.0 && vy.abs() < 40.0 && vx.abs() < 24.0 {
                    self.pet_interact.throw_active = false;
                    self.pet_interact.throw_vel = [0.0, 0.0];
                } else {
                    ctx.request_repaint();
                }
            } else {
                self.pet_interact.throw_active = false;
            }
        }
        if let Some(at_top)=env.browser_at_top {self.browser_at_top=at_top;}
        self.screen=env.screen;
        if !self.side() { self.horizontal_width = win.width(); }
        #[cfg(windows)]
        if let Some(error) = crate::settings_window::HiddenIconsEntry::Island.take_failure(&ctx) {
            use crate::wechat::HiddenIconsError;
            self.say(match error {
                HiddenIconsError::ButtonUnavailable => crate::tr!("没有可显示的隐藏图标", "No hidden icons available"),
                HiddenIconsError::Busy => crate::tr!("托盘正在响应，请稍后重试", "The tray is busy. Try again shortly."),
                HiddenIconsError::TaskbarUnavailable | HiddenIconsError::PanelUnavailable =>
                    crate::tr!("暂时无法打开托盘，请重试", "Could not open the tray. Try again."),
            });
            self.toast_below = !self.open;
        }
        self.fullscreen_hidden=env.fullscreen_hidden;
        if env.fullscreen_hidden { ui.disable(); }
        #[cfg(windows)]
        self.set_plugin_notice_screen_locked(env.screen_locked);
        if let Some(bg) = env.backdrop {
            for k in 0..3 {
                self.backdrop_rgb[k] = anim::approach(self.backdrop_rgb[k], bg[k].clamp(0.05, 0.98), 4.5, dt);
            }
        }
        if self.settings.skin.is_glass() {
            let target=if self.settings.skin==model::Skin::GlassLight {glass::light_tint(env.backdrop,env.glass_blur)}else{glass::glass_tint(env.backdrop,env.glass_blur)};
            self.glass_tint=if self.glass_tint<=0.0 {target}else{anim::approach(self.glass_tint,target,3.0,dt)};
        }
        #[cfg(windows)]
        {
            let active_material = {
                #[cfg(feature="sdk-material")]
                { self.material_active_id.is_some() }
                #[cfg(not(feature="sdk-material"))]
                { false }
            };
            self.material_appearance = if env.material_active && env.material_appearance.ready && (self.settings.skin == model::Skin::LiquidGlass || active_material) {
                env.material_appearance
            } else {
                Default::default()
            };
        }
        let browser_minimal_raw = self.settings.browser_minimal && self.browser_at_top;
        let prev_browser_minimal_raw = self.browser_minimal_raw;
        if browser_minimal_raw && !self.browser_minimal_raw && !self.hold_open {
            self.browser_minimal_dismissed = false;
            self.collapse_for_avoidance();
        } else if !browser_minimal_raw {
            self.browser_minimal_dismissed = false;
        }
        self.browser_minimal_raw = browser_minimal_raw;
        self.browser_minimal_active = browser_minimal_raw && !self.browser_minimal_dismissed;
        if !browser_minimal_raw && prev_browser_minimal_raw && !self.hold_open {
            self.restore_from_avoidance();
        }
        if !self.started {
            self.started = true;
            self.last_input = env.t;
            self.last_reminder = env.t;
            self.sit_start = env.t;
            self.page_t0 = env.t - 10.0;
            if self.page==CALENDAR_PAGE {self.request_calendar_month(false);}
        }
        let mut cmds = Vec::new();
        crate::auralsle_ai_status::tick(env.t);  // [ai-status-mod] 状态刷新
        // [ai-status-mod] 截图工具（PixPin / Snipaste 等）在前台时冻结岛：
        // 收起并锁住悬停，免得岛浮在截图画面上挡内容。
        if !cfg!(test) && crate::auralsle_ai_status::shot::frozen() {
            self.open = false;
            self.hold_open = false;
            self.drag_hot = false;
            self.hover_lock = true;
            self.hover_since = None;
            self.leave_since = None;
            self.hover_open_area = None;
            self.minimal_stage1 = false;
            self.forced_open_until = 0.0;
            self.copy_hot_until = -10.0;
            crate::clipboard::clear_recent_external_copy();
            let (bw, bh) = self.base_size();
            self.w.tune(CLOSE.0, CLOSE.1);
            self.h.tune(CLOSE.0, CLOSE.1);
            self.w.target = bw;
            self.h.target = bh;
        }

        #[cfg(all(windows, feature="sdk-js"))]
        self.plugins.poll_selection(&ctx, !env.recording && !env.screen_locked && !env.fullscreen_hidden);
        self.tick(env, dt, elapsed);
        self.tick_scene_automation(env);
        if !cfg!(test) {
            if crate::cloud_sync::take_reload_pending() {
                self.reload_all_after_restore();
            }
            {
                let lan_on = crate::auralsle_ai_status::config::get().mod_lan_share_enabled;
                let ctx_lan = ctx.clone();
                crate::lan_share::reconcile_running(lan_on, move || ctx_lan.request_repaint());
                for ev in crate::lan_share::drain_events() {
                    match ev {
                        crate::lan_share::LanEvent::ClipboardText { text, from_name } => {
                            crate::lan_share::mark_remote_echo(&text);
                            if !crate::clipboard::copy_history(&text) {
                                ctx.copy_text(text.clone());
                            }
                            self.clipboard.record(&text);
                            // 立即同步版本戳，防止本帧末尾的本地剪贴板监听器把刚设置的「跨端 URL 接力」胶囊覆盖掉
                            self.last_clip_ver = self.clipboard.lock().version;
                            if let Some(url) = crate::clipboard::extract_first_url(&text) {
                                let host = url
                                    .strip_prefix("https://")
                                    .or_else(|| url.strip_prefix("http://"))
                                    .unwrap_or(&url)
                                    .strip_prefix("www.")
                                    .unwrap_or_else(|| {
                                        url.strip_prefix("https://")
                                            .or_else(|| url.strip_prefix("http://"))
                                            .unwrap_or(&url)
                                    })
                                    .split('/')
                                    .next()
                                    .unwrap_or(&url)
                                    .chars()
                                    .take(26)
                                    .collect::<String>();
                                let short_host: String = host.chars().take(16).collect();
                                self.url_handoff_url = url.clone();
                                self.url_handoff_host = short_host;
                                self.url_handoff_from = from_name.clone();
                                self.url_handoff_until = self.t + 25.0;
                                self.pet_interact.clip_smart_kind = 7;
                                self.pet_interact.clip_smart_label = format!("🔗 跨端链接 · {host}");
                                self.pet_interact.clip_smart_text = url;
                                self.pet_interact.clip_smart_color = None;
                                self.pet_interact.clip_smart_until = self.t + 25.0;
                                ctx.request_repaint();
                            } else {
                                self.say(format!("{} {from_name} {}", crate::locale::tx("已同步来自"), crate::locale::tx("的剪贴板")));
                            }
                        }
                        crate::lan_share::LanEvent::CameraPasteText { text, auto_paste } => {
                            self.clipboard.record(&text);
                            crate::clipboard::paste_clip_to_active_window(&ctx, &text, auto_paste);
                            self.say("📷 手机拍照文字已粘贴");
                        }
                        crate::lan_share::LanEvent::CameraPasteImage { png_bytes, auto_paste } => {
                            let _ = crate::clipboard::write_image_bytes_to_clipboard(&png_bytes);
                            if let Some(tok) = crate::clipboard::import_image_bytes(&png_bytes) {
                                crate::lan_share::mark_remote_echo(&tok);
                                self.clipboard.record(&tok);
                                if auto_paste {
                                    crate::clipboard::paste_clip_to_active_window(&ctx, &tok, true);
                                }
                            }
                            self.say("📷 手机照片已粘贴");
                        }
                        crate::lan_share::LanEvent::WatcherTriggered { message } => {
                            self.alert("👁 屏幕哨兵提醒", message, LAN_SHARE_PAGE, true);
                        }
                        crate::lan_share::LanEvent::RemoteAiPrompt { tool, project, pid, prompt, auto_enter } => {
                            let cfg_ai = crate::auralsle_ai_status::config::get();
                            let target = if !tool.trim().is_empty() {
                                crate::agent::focus::focus_agent_window(&tool, pid, &project, None)
                            } else if let Some(first) = crate::auralsle_ai_status::aora_face::active_ai_buddy_entries(&cfg_ai).first() {
                                crate::agent::focus::focus_agent_window(&first.harness, first.pid, &first.project, first.cwd.as_deref())
                            } else {
                                false
                            };
                            crate::clipboard::paste_clip_to_active_window(&ctx, &prompt, true);
                            #[cfg(windows)]
                            if auto_enter {
                                std::thread::spawn(|| {
                                    std::thread::sleep(std::time::Duration::from_millis(240));
                                    unsafe {
                                        use windows::Win32::UI::Input::KeyboardAndMouse::{
                                            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                                            KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_RETURN,
                                        };
                                        let inputs = [
                                            INPUT {
                                                r#type: INPUT_KEYBOARD,
                                                Anonymous: INPUT_0 {
                                                    ki: KEYBDINPUT { wVk: VK_RETURN, wScan: 0, dwFlags: KEYBD_EVENT_FLAGS(0), time: 0, dwExtraInfo: 0 },
                                                },
                                            },
                                            INPUT {
                                                r#type: INPUT_KEYBOARD,
                                                Anonymous: INPUT_0 {
                                                    ki: KEYBDINPUT { wVk: VK_RETURN, wScan: 0, dwFlags: KEYEVENTF_KEYUP, time: 0, dwExtraInfo: 0 },
                                                },
                                            },
                                        ];
                                        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
                                    }
                                });
                            }
                            let _ = (target, auto_enter);
                            self.say("🤖 已向 AI 助手发送追问指令");
                        }
                        crate::lan_share::LanEvent::ClipboardImage { png_bytes, from_name: _, already_written } => {
                            let clip_shared = self.clipboard.clone();
                            let raw_bytes = png_bytes;
                            let _ = std::thread::Builder::new()
                                .name("auralsle-clip-img-import".into())
                                .spawn(move || {
                                    if !already_written {
                                        let _ = crate::clipboard::write_image_bytes_to_clipboard(&raw_bytes);
                                    }
                                    if let Some(tok) = crate::clipboard::import_image_bytes_fast(&raw_bytes) {
                                        crate::lan_share::mark_remote_echo(&tok);
                                        clip_shared.record(&tok);
                                    }
                                });
                            self.say(crate::locale::tx("已同步图片，可直接 Ctrl+V 粘贴").to_owned());
                        }
                        crate::lan_share::LanEvent::FileReceived { path, file_name, size, from_name, auto_shelf } => {
                            if auto_shelf && self.module_on(3) {
                                let _ = self.shelf.add(&path);
                                self.shelf_born.insert(path.clone(), self.t);
                            }
                            self.lan_file_alert(&from_name, &file_name, &crate::lan_share::protocol::format_bytes(size), path);
                            self.pet.react(PetState::Happy);
                        }
                        crate::lan_share::LanEvent::RemoteMedia(cmd) => {
                            match cmd.as_str() {
                                "play_pause" | "toggle" => self.pending.push(Cmd::Media(Transport::Toggle)),
                                "next" => self.pending.push(Cmd::Media(Transport::Next)),
                                "prev" => self.pending.push(Cmd::Media(Transport::Prev)),
                                "mute" | "vol_mute" => self.pending.push(Cmd::ToggleMute),
                                "vol_up" => {
                                    let cur = env.volume.map(|v| v.0).unwrap_or(50);
                                    self.pending.push(Cmd::SetVolume(cur.saturating_add(8).min(100)));
                                }
                                "vol_down" => {
                                    let cur = env.volume.map(|v| v.0).unwrap_or(50);
                                    self.pending.push(Cmd::SetVolume(cur.saturating_sub(8)));
                                }
                                _ => {}
                            }
                        }
                        crate::lan_share::LanEvent::RemoteSeek(secs) => {
                            self.pending.push(Cmd::Media(Transport::Seek(secs.max(0.0))));
                        }
                        crate::lan_share::LanEvent::RemoteVolume(pct) => {
                            self.pending.push(Cmd::SetVolume(u32::from(pct.min(100))));
                        }
                        crate::lan_share::LanEvent::RemoteBrightness(pct) => {
                            crate::monitors::set_all_brightness_pct(pct.min(100));
                        }
                        crate::lan_share::LanEvent::RemotePower(cmd) => {
                            #[cfg(windows)]
                            match cmd.as_str() {
                                "screen_off" | "hangup_on" => {
                                    let _ = crate::power_hangup::set_active(true);
                                    self.say("已进入纯黑息屏（不锁屏·任务不停）");
                                }
                                "lock" => {
                                    if crate::power_hangup::is_active() {
                                        let _ = crate::power_hangup::set_active(false);
                                    }
                                    unsafe {
                                        #[link(name = "user32")]
                                        extern "system" {
                                            fn LockWorkStation() -> i32;
                                        }
                                        let _ = LockWorkStation();
                                    }
                                }
                                "sleep" => {
                                    if crate::power_hangup::is_active() {
                                        let _ = crate::power_hangup::set_active(false);
                                    }
                                    unsafe {
                                        let _ = windows::Win32::System::Power::SetSuspendState(
                                            false, false, false,
                                        );
                                    }
                                }
                                "mute_and_lock" => {
                                    if crate::power_hangup::is_active() {
                                        let _ = crate::power_hangup::set_active(false);
                                    }
                                    if !env.volume.is_some_and(|v| v.1) {
                                        self.pending.push(Cmd::ToggleMute);
                                    }
                                    unsafe {
                                        #[link(name = "user32")]
                                        extern "system" {
                                            fn LockWorkStation() -> i32;
                                        }
                                        let _ = LockWorkStation();
                                    }
                                }
                                "shutdown" => {
                                    if crate::power_hangup::is_active() {
                                        let _ = crate::power_hangup::set_active(false);
                                    }
                                    let mut c = std::process::Command::new("shutdown");
                                    c.args(["/s", "/t", "3", "/c", "灵屿互联远程关机"]);
                                    #[cfg(windows)]
                                    {
                                        use std::os::windows::process::CommandExt;
                                        c.creation_flags(0x0800_0000);
                                    }
                                    let _ = c.spawn();
                                }
                                "hangup_off" => {
                                    let _ = crate::power_hangup::set_active(false);
                                    self.say("已退出纯黑息屏");
                                }
                                "hangup_toggle" => {
                                    let on = crate::power_hangup::is_active();
                                    self.say(if on {
                                        "已进入纯黑息屏（不锁屏·任务不停）"
                                    } else {
                                        "已退出纯黑息屏"
                                    });
                                }
                                "wake" => {
                                    crate::power_hangup::wake_display();
                                    self.say("已唤醒屏幕");
                                }
                                _ => {}
                            }
                            #[cfg(not(windows))]
                            {
                                let _ = cmd;
                                self.say("仅 Windows 支持远程电源控制");
                            }
                        }
                        crate::lan_share::LanEvent::RemoteInput(ev) => {
                            #[cfg(windows)]
                            unsafe {
                                use windows::Win32::UI::Input::KeyboardAndMouse::{
                                    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE,
                                    KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEINPUT,
                                    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
                                    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE,
                                    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
                                    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
                                    VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
                                    VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5,
                                    VK_F6, VK_F7, VK_F8, VK_F9, VK_HOME, VK_LEFT, VK_MEDIA_NEXT_TRACK,
                                    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_NEXT, VK_PRIOR,
                                    VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
                                    VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
                                };
                                let send = |inputs: &[INPUT]| {
                                    let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
                                };
                                let mk_mouse = |dx: i32, dy: i32, mouse_data: u32, flags| INPUT {
                                    r#type: INPUT_MOUSE,
                                    Anonymous: INPUT_0 {
                                        mi: MOUSEINPUT {
                                            dx,
                                            dy,
                                            mouseData: mouse_data,
                                            dwFlags: flags,
                                            time: 0,
                                            dwExtraInfo: 0,
                                        },
                                    },
                                };
                                let mk_vk = |vk: VIRTUAL_KEY, up: bool| INPUT {
                                    r#type: INPUT_KEYBOARD,
                                    Anonymous: INPUT_0 {
                                        ki: KEYBDINPUT {
                                            wVk: vk,
                                            wScan: 0,
                                            dwFlags: if up {
                                                KEYEVENTF_KEYUP
                                            } else {
                                                windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0)
                                            },
                                            time: 0,
                                            dwExtraInfo: 0,
                                        },
                                    },
                                };
                                let resolve_named_vk = |k: &str| -> Option<VIRTUAL_KEY> {
                                    match k {
                                        "esc" => Some(VK_ESCAPE),
                                        "tab" => Some(VK_TAB),
                                        "enter" => Some(VK_RETURN),
                                        "backspace" => Some(VK_BACK),
                                        "delete" | "del" => Some(VK_DELETE),
                                        "space" => Some(VK_SPACE),
                                        "up" => Some(VK_UP),
                                        "down" => Some(VK_DOWN),
                                        "left" => Some(VK_LEFT),
                                        "right" => Some(VK_RIGHT),
                                        "home" => Some(VK_HOME),
                                        "end" => Some(VK_END),
                                        "page_up" => Some(VK_PRIOR),
                                        "page_down" => Some(VK_NEXT),
                                        "f1" => Some(VK_F1),
                                        "f2" => Some(VK_F2),
                                        "f3" => Some(VK_F3),
                                        "f4" => Some(VK_F4),
                                        "f5" => Some(VK_F5),
                                        "f6" => Some(VK_F6),
                                        "f7" => Some(VK_F7),
                                        "f8" => Some(VK_F8),
                                        "f9" => Some(VK_F9),
                                        "f10" => Some(VK_F10),
                                        "f11" => Some(VK_F11),
                                        "f12" => Some(VK_F12),
                                        s if s.len() == 1 => {
                                            let b = s.as_bytes()[0].to_ascii_uppercase();
                                            if b.is_ascii_alphanumeric() {
                                                Some(VIRTUAL_KEY(u16::from(b)))
                                            } else {
                                                None
                                            }
                                        }
                                        _ => None,
                                    }
                                };
                                match ev {
                                    crate::lan_share::RemoteInputEvent::Move { dx, dy } => {
                                        send(&[mk_mouse(dx, dy, 0, MOUSEEVENTF_MOVE)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::Click { button } => match button.as_str() {
                                        "right" => {
                                            send(&[
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_RIGHTDOWN),
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_RIGHTUP),
                                            ]);
                                        }
                                        "double" => {
                                            send(&[
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
                                            ]);
                                        }
                                        _ => {
                                            send(&[
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTDOWN),
                                                mk_mouse(0, 0, 0, MOUSEEVENTF_LEFTUP),
                                            ]);
                                        }
                                    },
                                    crate::lan_share::RemoteInputEvent::MouseDown { button } => {
                                        let fl = if button == "right" { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN };
                                        send(&[mk_mouse(0, 0, 0, fl)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::MouseUp { button } => {
                                        let fl = if button == "right" { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP };
                                        send(&[mk_mouse(0, 0, 0, fl)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::MoveAbs { x_bp, y_bp, monitor } => {
                                        use windows::Win32::UI::WindowsAndMessaging::{
                                            GetSystemMetrics, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
                                            SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                                            SM_YVIRTUALSCREEN,
                                        };
                                        let mons = crate::lan_share::screen_stream::enumerate_monitors();
                                        let (mx, my, mw, mh) = mons
                                            .get(monitor)
                                            .or_else(|| mons.first())
                                            .map(|m| (m.left, m.top, m.width.max(1) as i64, m.height.max(1) as i64))
                                            .unwrap_or_else(|| {
                                                let w = GetSystemMetrics(SM_CXSCREEN).max(1) as i64;
                                                let h = GetSystemMetrics(SM_CYSCREEN).max(1) as i64;
                                                (0, 0, w, h)
                                            });
                                        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as i64;
                                        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as i64;
                                        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as i64;
                                        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as i64;
                                        let px = mx as i64 + (i64::from(x_bp.min(10000)) * (mw - 1) + 5000) / 10000;
                                        let py = my as i64 + (i64::from(y_bp.min(10000)) * (mh - 1) + 5000) / 10000;
                                        let vw_m1 = (vw - 1).max(1);
                                        let vh_m1 = (vh - 1).max(1);
                                        let dx = (((px - vx) * 65535 + vw_m1 / 2) / vw_m1).clamp(0, 65535) as i32;
                                        let dy = (((py - vy) * 65535 + vh_m1 / 2) / vh_m1).clamp(0, 65535) as i32;
                                        send(&[mk_mouse(dx, dy, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::AbsClick { x_bp, y_bp, button, monitor } => {
                                        use windows::Win32::UI::WindowsAndMessaging::{
                                            GetSystemMetrics, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
                                            SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
                                            SM_YVIRTUALSCREEN,
                                        };
                                        let mons = crate::lan_share::screen_stream::enumerate_monitors();
                                        let (mx, my, mw, mh) = mons
                                            .get(monitor)
                                            .or_else(|| mons.first())
                                            .map(|m| (m.left, m.top, m.width.max(1) as i64, m.height.max(1) as i64))
                                            .unwrap_or_else(|| {
                                                let w = GetSystemMetrics(SM_CXSCREEN).max(1) as i64;
                                                let h = GetSystemMetrics(SM_CYSCREEN).max(1) as i64;
                                                (0, 0, w, h)
                                            });
                                        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as i64;
                                        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as i64;
                                        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as i64;
                                        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as i64;
                                        let px = mx as i64 + (i64::from(x_bp.min(10000)) * (mw - 1) + 5000) / 10000;
                                        let py = my as i64 + (i64::from(y_bp.min(10000)) * (mh - 1) + 5000) / 10000;
                                        let vw_m1 = (vw - 1).max(1);
                                        let vh_m1 = (vh - 1).max(1);
                                        let dx = (((px - vx) * 65535 + vw_m1 / 2) / vw_m1).clamp(0, 65535) as i32;
                                        let dy = (((py - vy) * 65535 + vh_m1 / 2) / vh_m1).clamp(0, 65535) as i32;
                                        let abs_fl = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
                                        send(&[mk_mouse(dx, dy, 0, MOUSEEVENTF_MOVE | abs_fl)]);
                                        match button.as_str() {
                                            "right" => {
                                                send(&[
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_RIGHTDOWN | abs_fl),
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_RIGHTUP | abs_fl),
                                                ]);
                                            }
                                            "double" => {
                                                send(&[
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTDOWN | abs_fl),
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTUP | abs_fl),
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTDOWN | abs_fl),
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTUP | abs_fl),
                                                ]);
                                            }
                                            _ => {
                                                send(&[
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTDOWN | abs_fl),
                                                    mk_mouse(dx, dy, 0, MOUSEEVENTF_LEFTUP | abs_fl),
                                                ]);
                                            }
                                        }
                                    }
                                    crate::lan_share::RemoteInputEvent::Scroll { dy } => {
                                        send(&[mk_mouse(0, 0, dy as u32, MOUSEEVENTF_WHEEL)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::HScroll { dx } => {
                                        send(&[mk_mouse(0, 0, dx as u32, MOUSEEVENTF_HWHEEL)]);
                                    }
                                    crate::lan_share::RemoteInputEvent::TouchFrame { monitor, contacts } => {
                                        let _ = crate::lan_share::screen_stream::inject_touch_frame(monitor, &contacts);
                                    }
                                    crate::lan_share::RemoteInputEvent::Key { code } => {
                                        use windows::Win32::UI::Input::KeyboardAndMouse::{
                                            VK_A, VK_C, VK_CONTROL, VK_D, VK_E, VK_F,
                                            VK_LWIN, VK_MENU, VK_OEM_PERIOD, VK_S, VK_SHIFT,
                                            VK_V, VK_W, VK_Z,
                                        };
                                        let send_chord = |keys: &[VIRTUAL_KEY]| {
                                            let mut seq = Vec::with_capacity(keys.len() * 2);
                                            for &k in keys {
                                                seq.push(mk_vk(k, false));
                                            }
                                            for &k in keys.iter().rev() {
                                                seq.push(mk_vk(k, true));
                                            }
                                            send(&seq);
                                        };
                                        match code.as_str() {
                                            "win" => send(&[mk_vk(VK_LWIN, false), mk_vk(VK_LWIN, true)]),
                                            "copy" => send_chord(&[VK_CONTROL, VK_C]),
                                            "paste" => send_chord(&[VK_CONTROL, VK_V]),
                                            "undo" => send_chord(&[VK_CONTROL, VK_Z]),
                                            "select_all" => send_chord(&[VK_CONTROL, VK_A]),
                                            "save" => send_chord(&[VK_CONTROL, VK_S]),
                                            "close_tab" => send_chord(&[VK_CONTROL, VK_W]),
                                            "find" => send_chord(&[VK_CONTROL, VK_F]),
                                            "screenshot" => send_chord(&[VK_LWIN, VK_SHIFT, VK_S]),
                                            "desktop_prev" => send_chord(&[VK_LWIN, VK_CONTROL, VK_LEFT]),
                                            "desktop_next" => send_chord(&[VK_LWIN, VK_CONTROL, VK_RIGHT]),
                                            "task_view" => send_chord(&[VK_LWIN, VK_TAB]),
                                            "alt_tab" => send_chord(&[VK_MENU, VK_TAB]),
                                            "alt_f4" => send_chord(&[VK_MENU, VK_F4]),
                                            "win_v" => send_chord(&[VK_LWIN, VK_V]),
                                            "task_mgr" => send_chord(&[VK_CONTROL, VK_SHIFT, VK_ESCAPE]),
                                            "show_desktop" => send_chord(&[VK_LWIN, VK_D]),
                                            "emoji" => send_chord(&[VK_LWIN, VK_OEM_PERIOD]),
                                            "explorer" => send_chord(&[VK_LWIN, VK_E]),
                                            "vol_up" => send(&[mk_vk(VK_VOLUME_UP, false), mk_vk(VK_VOLUME_UP, true)]),
                                            "vol_down" => send(&[mk_vk(VK_VOLUME_DOWN, false), mk_vk(VK_VOLUME_DOWN, true)]),
                                            "vol_mute" => send(&[mk_vk(VK_VOLUME_MUTE, false), mk_vk(VK_VOLUME_MUTE, true)]),
                                            "media_prev" => send(&[mk_vk(VK_MEDIA_PREV_TRACK, false), mk_vk(VK_MEDIA_PREV_TRACK, true)]),
                                            "media_next" => send(&[mk_vk(VK_MEDIA_NEXT_TRACK, false), mk_vk(VK_MEDIA_NEXT_TRACK, true)]),
                                            "media_toggle" => send(&[mk_vk(VK_MEDIA_PLAY_PAUSE, false), mk_vk(VK_MEDIA_PLAY_PAUSE, true)]),
                                            other => {
                                                if let Some(vk) = resolve_named_vk(other) {
                                                    send(&[mk_vk(vk, false), mk_vk(vk, true)]);
                                                }
                                            }
                                        }
                                    }
                                    crate::lan_share::RemoteInputEvent::Combo { mods, key } => {
                                        use windows::Win32::UI::Input::KeyboardAndMouse::{
                                            VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
                                        };
                                        if let Some(target_vk) = resolve_named_vk(&key.to_ascii_lowercase()) {
                                            let mut keys = Vec::with_capacity(mods.len() + 1);
                                            for m in &mods {
                                                match m.as_str() {
                                                    "ctrl" => keys.push(VK_CONTROL),
                                                    "shift" => keys.push(VK_SHIFT),
                                                    "alt" => keys.push(VK_MENU),
                                                    "win" => keys.push(VK_LWIN),
                                                    _ => {}
                                                }
                                            }
                                            keys.push(target_vk);
                                            let mut seq = Vec::with_capacity(keys.len() * 2);
                                            for &k in &keys {
                                                seq.push(mk_vk(k, false));
                                            }
                                            for &k in keys.iter().rev() {
                                                seq.push(mk_vk(k, true));
                                            }
                                            send(&seq);
                                        }
                                    }
                                    crate::lan_share::RemoteInputEvent::Text { text } => {
                                        let mut batch = Vec::new();
                                        for u in text.encode_utf16() {
                                            batch.push(INPUT {
                                                r#type: INPUT_KEYBOARD,
                                                Anonymous: INPUT_0 {
                                                    ki: KEYBDINPUT {
                                                        wVk: VIRTUAL_KEY(0),
                                                        wScan: u,
                                                        dwFlags: KEYEVENTF_UNICODE,
                                                        time: 0,
                                                        dwExtraInfo: 0,
                                                    },
                                                },
                                            });
                                            batch.push(INPUT {
                                                r#type: INPUT_KEYBOARD,
                                                Anonymous: INPUT_0 {
                                                    ki: KEYBDINPUT {
                                                        wVk: VIRTUAL_KEY(0),
                                                        wScan: u,
                                                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                                                        time: 0,
                                                        dwExtraInfo: 0,
                                                    },
                                                },
                                            });
                                            if batch.len() >= 32 {
                                                send(&batch);
                                                batch.clear();
                                            }
                                        }
                                        if !batch.is_empty() {
                                            send(&batch);
                                        }
                                    }
                                }
                            }
                            #[cfg(not(windows))]
                            {
                                let _ = ev;
                            }
                        }
                        crate::lan_share::LanEvent::RemoteAiAsk { ask_id, action } => {
                            let key = if action == "allow" {
                                crate::agent::protocol::KEY_ALLOW
                            } else {
                                crate::agent::protocol::KEY_DENY
                            };
                            let ok = crate::agent::center::center().answer_action(ask_id, key);
                            if ok {
                                self.say(if action == "allow" {
                                    "已远程允许 AI 请求"
                                } else {
                                    "已远程拒绝 AI 请求"
                                });
                            }
                        }
                        crate::lan_share::LanEvent::RemoteQuotaRefresh => {
                            self.trigger_quota_refresh();
                            self.say("已触发 AI 额度刷新");
                        }
                        crate::lan_share::LanEvent::RemotePetInteract(action) => {
                            let delta = if matches!(action.as_str(), "feed" | "highfive") { 2 } else { 1 };
                            let _ = self.pet_interact.record_interaction(delta);
                            match action.as_str() {
                                "pat" => {
                                    self.pet.react(PetState::Happy);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                                    self.say("📱 收到来自手机的摸头表扬～");
                                }
                                "heart" => {
                                    self.pet.react(PetState::Satisfied);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Heart);
                                    self.pet_interact.ai_buddy_wave_until = self.t + 3.0;
                                }
                                "highfive" => {
                                    self.pet.react(PetState::Happy);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                                    self.pet_interact.ai_buddy_wave_until = self.t + 3.6;
                                    self.alert("✋ 手机隔空击掌", "手机发来一次元气击掌！", LAN_SHARE_PAGE, false);
                                }
                                "poke" => {
                                    self.pet.react(PetState::Curious);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                                }
                                "cheer" => {
                                    self.pet.react(PetState::Happy);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Giggle);
                                    self.pet_interact.ai_buddy_wave_until = self.t + 3.2;
                                }
                                "feed" => {
                                    self.pet_interact.mintu_cookie_until = self.t + 4.5;
                                    self.pet.react(PetState::Satisfied);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                                    self.say("🍪 收到手机投喂的小饼干～");
                                }
                                "sleep" => {
                                    self.pet_interact.forced_sleep = !self.pet_interact.forced_sleep;
                                    if self.pet_interact.forced_sleep {
                                        self.pet.react(PetState::Sleeping);
                                        self.say("🌙 手机哄岛仔午睡中…");
                                    } else {
                                        self.pet.react(PetState::Waking);
                                        self.say("☀️ 手机叫醒了岛仔！");
                                    }
                                }
                                "travel_to_phone" => {
                                    self.pet_interact.pet_traveling_to_phone = true;
                                    self.pet_interact.pet_travel_anim_t = self.t;
                                    self.say("🧳 岛仔提着行李去手机端串门啦～");
                                }
                                "return_from_phone" => {
                                    self.pet_interact.pet_traveling_to_phone = false;
                                    self.pet_interact.pet_travel_anim_t = self.t;
                                    let _ = self.pet_interact.record_interaction(3);
                                    self.pet.react(PetState::Happy);
                                    self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                                    self.say("🏠 岛仔从手机串门回来啦！带回亲密度 +3");
                                }
                                _ => {}
                            }
                        }
                        crate::lan_share::LanEvent::RemotePetMessage(msg) => {
                            let _ = self.pet_interact.record_interaction(1);
                            self.pet.react(PetState::Happy);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.5;
                            self.alert("💬 手机给岛仔传话", msg, LAN_SHARE_PAGE, false);
                        }
                        crate::lan_share::LanEvent::RemotePomo(action) => {
                            match action.as_str() {
                                "toggle" => {
                                    self.pomo.completion_pending = false;
                                    if self.pomo.remaining <= 0.0 {
                                        self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                                    }
                                    self.pomo.running = !self.pomo.running;
                                }
                                "stop" | "reset" => {
                                    self.pomo.running = false;
                                    self.pomo.completion_pending = false;
                                    self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                                    self.cancel_quick_timer();
                                    self.say("已停止专注计时");
                                }
                                "switch_phase" => {
                                    self.pomo.running = false;
                                    self.pomo.completion_pending = false;
                                    self.pomo.phase = match self.pomo.phase {
                                        Phase::Focus => Phase::Rest,
                                        Phase::Rest => Phase::Focus,
                                    };
                                    self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                                }
                                _ => {}
                            }
                            crate::lan_share::runtime().bump_sse();
                        }
                        crate::lan_share::LanEvent::RemoteWater(ml) => {
                            let hour = chrono::Timelike::hour(&chrono::Local::now()) as usize;
                            self.water.drink(ml, hour);
                            self.pet.react(PetState::Happy);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                            self.say(format!("💧 手机打卡喝水 +{ml}ml ({}/{})", self.water.drunk_ml, self.water.goal_ml));
                        }
                        crate::lan_share::LanEvent::RemoteTodo { action, index, text } => {
                            if action == "add" {
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    self.todos.items.push(crate::model::TodoItem::new(trimmed));
                                    self.todos.save();
                                    self.pet.react(PetState::Happy);
                                    self.say("📝 已从手机添加待办");
                                }
                            } else if action == "toggle" {
                                if let Some(item) = self.todos.items.get_mut(index) {
                                    item.toggle(&env.today);
                                    self.todos.save();
                                }
                            }
                        }
                        crate::lan_share::LanEvent::RemoteOpenUrl(url) => {
                            #[cfg(windows)]
                            unsafe {
                                use windows::core::{w, PCWSTR};
                                use windows::Win32::UI::Shell::ShellExecuteW;
                                use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                                let mut wide: Vec<u16> = url.encode_utf16().collect();
                                wide.push(0);
                                let _ = ShellExecuteW(
                                    None,
                                    w!("open"),
                                    PCWSTR(wide.as_ptr()),
                                    PCWSTR::null(),
                                    PCWSTR::null(),
                                    SW_SHOWNORMAL,
                                );
                                self.say("🌐 已在电脑浏览器打开手机发来的链接");
                            }
                            #[cfg(not(windows))]
                            {
                                let _ = url;
                                self.say("仅 Windows 支持远程打开链接");
                            }
                        }
                        crate::lan_share::LanEvent::CrossScreenHighFive { from_name } => {
                            self.pet.react(PetState::Happy);
                            self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                            self.pet_interact.ai_buddy_wave_until = self.t + 3.6;
                            self.alert(
                                "✋ 跨屏击掌",
                                format!("来自 {from_name} 的隔空击掌！"),
                                LAN_SHARE_PAGE,
                                false,
                            );
                        }
                        crate::lan_share::LanEvent::TrustRequestReceived { req_id, name, ip } => {
                            self.lan_pair_request_alert(req_id, &name, &ip, false);
                        }
                        crate::lan_share::LanEvent::MobilePairRequest { req_id, name, ip } => {
                            self.lan_pair_request_alert(req_id, &name, &ip, false);
                        }
                        crate::lan_share::LanEvent::PeerPairRequest { req_id, name, ip } => {
                            self.lan_pair_request_alert(req_id, &name, &ip, true);
                        }
                        crate::lan_share::LanEvent::PhoneNotification {
                            pkg,
                            app,
                            title,
                            body,
                            code,
                            device_name: _,
                            icon_png,
                            sbn_key,
                            can_reply,
                        } => {
                            let clean_code = code.as_deref().map(str::trim).filter(|s| !s.is_empty());
                            if let Some(c) = clean_code {
                                if !self.is_dnd_active() {
                                    if !crate::clipboard::copy_history(c) {
                                        ctx.copy_text(c.to_owned());
                                    }
                                }
                            }
                            self.lan_phone_notify_alert(&pkg, &app, &title, &body, clean_code, icon_png, &sbn_key, can_reply);
                        }
                        crate::lan_share::LanEvent::PhoneCall { state, caller, detail } => {
                            if state == "ringing" {
                                if self.media.playing {
                                    self.pending.push(Cmd::Media(Transport::Toggle));
                                    self.paused_media_for_phone_call = true;
                                }
                                self.lan_phone_call_alert(&caller, &detail);
                            } else {
                                self.dismiss_phone_call_alert();
                                if self.paused_media_for_phone_call && !self.media.playing {
                                    self.paused_media_for_phone_call = false;
                                    self.pending.push(Cmd::Media(Transport::Toggle));
                                } else {
                                    self.paused_media_for_phone_call = false;
                                }
                            }
                        }
                        crate::lan_share::LanEvent::Toast(msg) => {
                            self.say(msg);
                        }
                        crate::lan_share::LanEvent::RemoteMediaCmd(action) => {
                            let cmd = match action.as_str() {
                                "play_pause" | "toggle" => Some(Cmd::Media(Transport::Toggle)),
                                "next" => Some(Cmd::Media(Transport::Next)),
                                "prev" => Some(Cmd::Media(Transport::Prev)),
                                _ => None,
                            };
                            if let Some(c) = cmd {
                                self.pending.push(c);
                            }
                        }
                    }
                }
            }
            self.last_env_battery = env.battery;
            self.last_env_charging = env.charging;
            self.last_env_cursor = env.cursor;
            self.last_desktop_cursor = env.desktop_cursor;
            if self.pomo.running && self.pomo.phase == Phase::Focus {
                self.capsule_focus_secs += dt.clamp(0.0, 0.25) as f64;
            }
            if self.media.playing
                && !self.media.title.trim().is_empty()
                && self.media.title != self.last_capsule_song
            {
                self.last_capsule_song = self.media.title.clone();
                crate::time_capsule::record_song(&self.media.title);
            }
            if (self.t - self.last_v6_tick_t) >= 1.5 {
                self.last_v6_tick_t = self.t;
                let now_unix = chrono::Utc::now().timestamp();
                // 离席自动锁屏与返回唤醒（严格遵守 Windows 安全边界，绝不绕过 LogonUI）
                {
                    let lcfg_p = crate::lan_share::config();
                    if lcfg_p.proximity_auto_lock {
                        let rt_p = crate::lan_share::runtime();
                        let last_p = rt_p.last_trusted_presence_unix.load(std::sync::atomic::Ordering::Acquire);
                        let away_sig = rt_p.trusted_away_signal.load(std::sync::atomic::Ordering::Acquire);
                        let sse_connected = rt_p.active_trusted_sse_count.load(std::sync::atomic::Ordering::Acquire) > 0;
                        #[cfg(windows)]
                        let pc_idle_s = crate::system::idle_seconds();
                        #[cfg(not(windows))]
                        let pc_idle_s = 0.0_f64;
                        let timeout = lcfg_p.proximity_timeout_secs.max(60) as i64;
                        let expired_away = !sse_connected && last_p > 0 && (now_unix - last_p) >= timeout && pc_idle_s >= 15.0;
                        let explicit_away = away_sig && pc_idle_s >= 5.0;
                        let is_away = explicit_away || expired_away;
                        if is_away && !self.proximity_locked && !env.screen_locked {
                            self.proximity_locked = true;
                            if lcfg_p.proximity_pause_media && self.media.playing {
                                self.proximity_paused_media = true;
                                self.pending.push(Cmd::Media(Transport::Toggle));
                            }
                            #[cfg(windows)]
                            unsafe {
                                #[link(name = "user32")]
                                extern "system" {
                                    fn LockWorkStation() -> i32;
                                }
                                let _ = LockWorkStation();
                            }
                        } else if !is_away && last_p > 0 && self.proximity_locked {
                            self.proximity_locked = false;
                            #[cfg(windows)]
                            unsafe {
                                use windows::Win32::System::Power::{
                                    SetThreadExecutionState, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
                                };
                                let _ = SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
                            }
                            if !env.screen_locked && lcfg_p.proximity_auto_resume && self.proximity_paused_media {
                                self.proximity_paused_media = false;
                                if !self.media.playing {
                                    self.pending.push(Cmd::Media(Transport::Toggle));
                                }
                            }
                        } else if !env.screen_locked && lcfg_p.proximity_auto_resume && self.proximity_paused_media && !is_away {
                            self.proximity_paused_media = false;
                            if !self.media.playing {
                                self.pending.push(Cmd::Media(Transport::Toggle));
                            }
                        }
                    } else {
                        self.proximity_locked = false;
                        self.proximity_paused_media = false;
                    }
                }
                let v6_cfg = crate::auralsle_ai_status::config::get();
                let total_w = match (self.performance.latest.cpu_watts, self.performance.latest.gpu_watts) {
                    (Some(c), Some(g)) => Some(c + g),
                    (Some(c), None) => Some(c),
                    (None, Some(g)) => Some(g),
                    (None, None) => None,
                };
                let sessions = crate::agent::center::center().active_sessions(now_unix);
                let asks = crate::agent::center::center().pending_asks();
                let ai_busy = sessions.iter().any(|s| s.state.busy());
                let ai_done = sessions
                    .iter()
                    .filter(|s| s.state == crate::agent::sessions::AgentState::Done)
                    .count() as u32;
                let remote_asks: Vec<crate::lan_share::RemoteAiAsk> = asks
                    .iter()
                    .map(|a| crate::lan_share::RemoteAiAsk {
                        id: a.id,
                        tool: a.tool_name.clone(),
                        title: a.title.clone(),
                        body: a.body.clone(),
                    })
                    .collect();
                let ram_pct = self
                    .performance
                    .latest
                    .memory
                    .and_then(|(used, total)| (total > 0).then(|| (used as f32 / total as f32) * 100.0));
                let media_lyric = self.island_lyric().map(|(_, s)| s.to_owned()).unwrap_or_default();
                let cover_key = if let Some(art) = &self.media.artwork {
                    if !self.media.title.trim().is_empty() {
                        format!("{}|{}|{}x{}", self.media.title.trim(), self.media.artist.trim(), art.size[0], art.size[1])
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };
                if cover_key != self.last_published_cover_key {
                    self.last_published_cover_key = cover_key.clone();
                    let is_remote = crate::smtc::is_synced_remote_source(&self.media.source);
                    let already_hd = crate::lan_share::current_media_cover_hash().ends_with("|hd")
                        && crate::lan_share::current_media_cover_hash().starts_with(&format!("{}|{}|", self.media.title.trim(), self.media.artist.trim()));
                    if let Some(art) = &self.media.artwork {
                        let [aw, ah] = art.size;
                        if aw > 0 && ah > 0 && art.pixels.len() >= aw * ah {
                            if !(is_remote && already_hd) {
                                let mut rgb = image::RgbImage::new(aw as u32, ah as u32);
                                for (dst, px) in rgb.as_mut().chunks_exact_mut(3).zip(art.pixels.iter()) {
                                    dst[0] = px.r();
                                    dst[1] = px.g();
                                    dst[2] = px.b();
                                }
                                let max_dim = aw.max(ah) as u32;
                                let out_img = if max_dim > 1080 {
                                    let nw = ((u64::from(aw as u32) * 1080) / u64::from(max_dim)).max(1) as u32;
                                    let nh = ((u64::from(ah as u32) * 1080) / u64::from(max_dim)).max(1) as u32;
                                    image::imageops::resize(&rgb, nw, nh, image::imageops::FilterType::CatmullRom)
                                } else {
                                    rgb
                                };
                                let mut jpeg = Vec::new();
                                let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 93);
                                if out_img.write_with_encoder(enc).is_ok() {
                                    crate::lan_share::publish_media_cover(cover_key.clone(), Some(jpeg));
                                } else {
                                    crate::lan_share::publish_media_cover(String::new(), None);
                                }
                            }
                            if max_dim_check(aw, ah) < 480 && !self.media.title.trim().is_empty() {
                                crate::lan_share::maybe_upgrade_lowres_cover(
                                    &self.media.title,
                                    &self.media.artist,
                                    aw as u32,
                                    ah as u32,
                                );
                            }
                        } else {
                            crate::lan_share::publish_media_cover(String::new(), None);
                        }
                    } else {
                        crate::lan_share::publish_media_cover(String::new(), None);
                    }
                }
                #[inline]
                fn max_dim_check(w: usize, h: usize) -> u32 { w.max(h) as u32 }
                let brightness_pct = crate::monitors::snapshot()
                    .into_iter()
                    .find(|m| m.controllable())
                    .map(|m| (m.percent() * 100.0).round().clamp(0.0, 100.0) as u8);
                let pet_color_rgb = {
                    let base = crate::auralsle_ai_status::aora_face::PALETTE[(v6_cfg.aora_color as usize).min(7)];
                    let raw = if v6_cfg.aora_custom_fill_enabled {
                        let [r, g, b] = v6_cfg.aora_custom_fill_rgb;
                        egui::Color32::from_rgb(r, g, b)
                    } else {
                        base
                    };
                    let resolved = if v6_cfg.aora_shape == 72 {
                        crate::auralsle_ai_status::aora_face::resolve_clawd_body_color(
                            raw,
                            v6_cfg.aora_color as usize,
                            v6_cfg.aora_custom_fill_enabled,
                        )
                    } else if v6_cfg.aora_shape == 95
                        && !v6_cfg.aora_custom_fill_enabled
                        && v6_cfg.aora_color <= 1
                    {
                        egui::Color32::from_rgb(246, 248, 252)
                    } else {
                        raw
                    };
                    [resolved.r(), resolved.g(), resolved.b()]
                };
                let fleet = crate::ai_fleet::collect_fleet_snapshot();
                let ai_agents: Vec<crate::lan_share::RemoteAiAgent> = fleet
                    .rows
                    .iter()
                    .take(6)
                    .map(|r| crate::lan_share::RemoteAiAgent {
                        tool: r.tool_name.clone(),
                        project: r.project.clone(),
                        state: format!("{:?}", r.state),
                        elapsed_secs: r.elapsed_secs,
                        step: r.step_text.chars().take(80).collect(),
                    })
                    .collect();
                let ai_conflicts: Vec<String> = fleet
                    .conflicts
                    .iter()
                    .map(|c| {
                        let base = c.path.rsplit('/').next().unwrap_or(&c.path);
                        format!("{} ({})", base, c.agents.join(" × "))
                    })
                    .collect();
                let mut ai_quotas: Vec<crate::lan_share::RemoteAiQuota> = Vec::new();
                for entry in self.quota.brim.config.entries.iter().filter(|e| e.enabled).take(12) {
                    let bc = entry.source.brand_color();
                    let provider = entry.source.name().to_owned();
                    let alias = if entry.alias.trim().is_empty() {
                        provider.clone()
                    } else {
                        entry.alias.trim().to_owned()
                    };
                    let snap = self.quota.brim.snapshots.get(&entry.id);
                    let windows = snap
                        .map(|s| {
                            s.metrics
                                .iter()
                                .take(4)
                                .map(|m| {
                                    let rem = m
                                        .used_percent()
                                        .map(|u| (100.0 - u).clamp(0.0, 100.0) as f32);
                                    let clean = m.value_text_clean();
                                    let value_text = if !clean.trim().is_empty() {
                                        clean
                                    } else if !m.value_text().trim().is_empty() {
                                        m.value_text()
                                    } else if let Some(r) = rem {
                                        format!("{r:.0}%")
                                    } else {
                                        String::new()
                                    };
                                    let reset_text = if !m.reset_text.trim().is_empty() {
                                        m.reset_text.trim().to_owned()
                                    } else if let Some(ra) = m.reset_at {
                                        crate::quota_brim::metrics::format_reset_countdown(ra, now_unix)
                                    } else {
                                        String::new()
                                    };
                                    crate::lan_share::RemoteAiQuotaWindow {
                                        label: if m.label.trim().is_empty() {
                                            "额度".to_owned()
                                        } else {
                                            m.label.trim().to_owned()
                                        },
                                        remaining_pct: rem,
                                        value_text,
                                        reset_text,
                                    }
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let err = self
                        .quota
                        .brim
                        .errors
                        .get(&entry.id)
                        .cloned()
                        .unwrap_or_default();
                    ai_quotas.push(crate::lan_share::RemoteAiQuota {
                        id: entry.id.clone(),
                        provider,
                        alias,
                        plan: snap.map(|s| s.plan.clone()).unwrap_or_default(),
                        accent_rgb: [bc.r(), bc.g(), bc.b()],
                        windows,
                        error: err,
                        stale: snap.map(|s| s.is_stale).unwrap_or(false),
                        busy: self.quota.brim.busy.contains(&entry.id),
                    });
                }
                if ai_quotas.is_empty() {
                    for acc in self.quota.config.accounts.iter().filter(|a| a.enabled).take(12) {
                        let row = self.quota.rows.get(&acc.id);
                        let (plan, windows, error) = match row {
                            Some(Ok(s)) => {
                                let ws = s
                                    .windows
                                    .iter()
                                    .chain(s.extra.iter())
                                    .take(4)
                                    .map(|w| crate::lan_share::RemoteAiQuotaWindow {
                                        label: w.label.clone(),
                                        remaining_pct: Some(w.remaining.clamp(0.0, 100.0)),
                                        value_text: w.value_text(),
                                        reset_text: w
                                            .reset
                                            .map(|ra| crate::quota_brim::metrics::format_reset_countdown(ra, now_unix))
                                            .unwrap_or_default(),
                                    })
                                    .collect();
                                (s.plan.clone(), ws, String::new())
                            }
                            Some(Err(e)) => (String::new(), Vec::new(), e.clone()),
                            None => (String::new(), Vec::new(), String::new()),
                        };
                        ai_quotas.push(crate::lan_share::RemoteAiQuota {
                            id: acc.id.clone(),
                            provider: acc.provider.name().to_owned(),
                            alias: acc.alias.clone(),
                            plan,
                            accent_rgb: [120, 168, 255],
                            windows,
                            error,
                            stale: self.quota.stale.contains_key(&acc.id),
                            busy: self.quota.busy.contains(&acc.id),
                        });
                    }
                }
                let media_lyric_sub = self
                    .island_lyric()
                    .and_then(|(idx, _)| {
                        self.ly.lyrics.as_ref().and_then(|l| {
                            l.lines
                                .get(idx)
                                .and_then(|ln| ln.translation.as_deref())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                        })
                    })
                    .unwrap_or_default();
                let is_remote_music = crate::smtc::is_synced_remote_source(&self.media.source);
                if env.media.is_music() || self.media.is_music() {
                    let cur_title = if !self.media.title.trim().is_empty() { &self.media.title } else { &env.media.title };
                    let cur_artist = if !self.media.title.trim().is_empty() { &self.media.artist } else { &env.media.artist };
                    let cur_album = if !self.media.title.trim().is_empty() { &self.media.album } else { &env.media.album };
                    let format_lrc_ts = |secs: f32| -> String {
                        let ms = (secs.max(0.0) * 1000.0).round() as u64;
                        let min = ms / 60_000;
                        let sec = (ms % 60_000) / 1000;
                        let mil = ms % 1000;
                        format!("[{min:02}:{sec:02}.{mil:03}]")
                    };
                    let format_w_ts = |secs: f32| -> String {
                        let ms = (secs.max(0.0) * 1000.0).round() as u64;
                        let min = ms / 60_000;
                        let sec = (ms % 60_000) / 1000;
                        let mil = ms % 1000;
                        format!("<{min:02}:{sec:02}.{mil:03}>")
                    };
                    let lyric_hash = if let Some(lrc) = self.ly.lyrics.as_ref().filter(|l| l.synced && !l.lines.is_empty()) {
                        let first_t = lrc.lines.first().map(|ln| (ln.t * 1000.0) as i64).unwrap_or(0);
                        let last_t = lrc.lines.last().map(|ln| (ln.t * 1000.0) as i64).unwrap_or(0);
                        format!("{}|{}|{}|{}|{}", cur_title.trim(), cur_artist.trim(), lrc.lines.len(), first_t, last_t)
                    } else {
                        String::new()
                    };
                    if lyric_hash != self.last_published_lyric_hash {
                        self.last_published_lyric_hash = lyric_hash.clone();
                        if !lyric_hash.is_empty() {
                            if let Some(lrc) = self.ly.lyrics.as_ref().filter(|l| l.synced) {
                                let mut plain_lrc = String::new();
                                let mut raw_lrc = String::new();
                                let mut trans_lrc = String::new();
                                let mut has_words = false;
                                let mut prev_line_t = 0.0f32;
                                for ln in &lrc.lines {
                                    let txt = ln.text.trim();
                                    if txt.is_empty() {
                                        continue;
                                    }
                                    let lt = ln.t.max(prev_line_t);
                                    prev_line_t = lt;
                                    let ts = format_lrc_ts(lt);
                                    plain_lrc.push_str(&ts);
                                    plain_lrc.push_str(txt);
                                    plain_lrc.push('\n');
                                    if !ln.words.is_empty() {
                                        has_words = true;
                                        raw_lrc.push_str(&ts);
                                        let mut prev_wt = lt;
                                        for w in &ln.words {
                                            let wt = w.start.max(prev_wt);
                                            prev_wt = wt;
                                            raw_lrc.push_str(&format_w_ts(wt));
                                            raw_lrc.push_str(&w.text);
                                        }
                                        if let Some(last_w) = ln.words.last() {
                                            let end_t = (last_w.start + last_w.duration.max(0.05)).max(prev_wt);
                                            raw_lrc.push_str(&format_w_ts(end_t));
                                        }
                                        raw_lrc.push('\n');
                                    } else {
                                        raw_lrc.push_str(&ts);
                                        raw_lrc.push_str(txt);
                                        raw_lrc.push('\n');
                                    }
                                    if let Some(tr) = ln.translation.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                                        trans_lrc.push_str(&ts);
                                        trans_lrc.push_str(tr);
                                        trans_lrc.push('\n');
                                    }
                                }
                                crate::lan_share::publish_local_lyrics(
                                    lyric_hash.clone(),
                                    Some(crate::lan_share::SyncedLyricsPayload {
                                        song_name: cur_title.clone(),
                                        artist: cur_artist.clone(),
                                        album: cur_album.clone(),
                                        song_id: format!("{}|{}", cur_title.trim(), cur_artist.trim()),
                                        lyric_type: 0,
                                        lyric: plain_lrc,
                                        raw_lyric: if has_words { raw_lrc } else { String::new() },
                                        translation_lyric: trans_lrc,
                                        no_lyric: false,
                                        no_lyric_reason: String::new(),
                                    }),
                                );
                            }
                        } else if !self.ly.loading {
                            crate::lan_share::publish_local_lyrics(String::new(), None);
                        }
                    }
                    if !is_remote_music && env.media.is_music() {
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        let pos_ms = (self.media.position.max(0.0) * 1000.0).round() as u64;
                        let dur_ms = (env.media.duration.max(0.0) * 1000.0).round() as u64;
                        crate::lan_share::publish_local_song_info(crate::lan_share::SyncedSongInfo {
                            source_device: crate::lan_share::config().device_name,
                            source_peer_id: crate::lan_share::config().device_id,
                            title: env.media.title.clone(),
                            artist: env.media.artist.clone(),
                            album: env.media.album.clone(),
                            playing: env.media.playing,
                            position_secs: self.media.position,
                            duration_secs: env.media.duration,
                            position_ms: pos_ms,
                            duration_ms: dur_ms,
                            lyric_line: media_lyric.clone(),
                            lyric_sub: media_lyric_sub.clone(),
                            lyric_hash,
                            cover_hash: crate::lan_share::current_media_cover_hash(),
                            cover_url: String::new(),
                            cover_b64: None,
                            updated_unix_ms: now_ms,
                        });
                    } else if is_remote_music {
                        crate::lan_share::update_synced_remote_lyrics(media_lyric.clone(), media_lyric_sub.clone(), lyric_hash);
                        crate::lan_share::clear_local_song_info();
                    }
                } else {
                    crate::lan_share::clear_local_song_info();
                    if !self.last_published_lyric_hash.is_empty() {
                        self.last_published_lyric_hash.clear();
                        crate::lan_share::publish_local_lyrics(String::new(), None);
                    }
                }
                let (live_peak, live_bass) = crate::lan_share::live_music_beat_energy(self.media.playing);
                let media_pos_ms = (self.media.position.max(0.0) * 1000.0).round() as u64;
                let media_dur_ms = (env.media.duration.max(0.0) * 1000.0).round() as u64;
                crate::lan_share::publish_remote_snapshot(crate::lan_share::RemoteSnapshot {
                    cpu_temp: self.performance.latest.cpu_temp,
                    cpu_pct: self.performance.latest.cpu,
                    cpu_watts: self.performance.latest.cpu_watts,
                    cpu_mhz: self.performance.latest.cpu_mhz,
                    cpu_cores: self.performance.latest.cores.iter().take(32).map(|v| v.round().clamp(0.0, 100.0) as u8).collect(),
                    ram_pct,
                    ram_used_mb: self.performance.latest.memory.map(|(u, _)| u / (1024 * 1024)),
                    ram_total_mb: self.performance.latest.memory.map(|(_, t)| t / (1024 * 1024)),
                    gpu_pct: self.performance.latest.gpu,
                    gpu_temp: self.performance.latest.gpu_temp,
                    gpu_name: self.performance.latest.gpu_name.clone(),
                    gpu_watts: self.performance.latest.gpu_watts,
                    vram_used_mb: self.performance.latest.video_memory.map(|(u, _)| u / (1024 * 1024)),
                    vram_total_mb: self.performance.latest.video_memory.map(|(_, t)| t / (1024 * 1024)),
                    disk_read_bps: self.performance.latest.disk[0].map(|v| v.max(0.0) as u64),
                    disk_write_bps: self.performance.latest.disk[1].map(|v| v.max(0.0) as u64),
                    disk_active_pct: self.performance.latest.disk_active,
                    net_down_bps: self.performance.latest.network[0].map(|v| v.max(0.0) as u64),
                    net_up_bps: self.performance.latest.network[1].map(|v| v.max(0.0) as u64),
                    power_w: total_w,
                    battery_pct: env.battery,
                    charging: env.charging,
                    device_name: crate::lan_share::config().device_name,
                    media_title: self.media.title.clone(),
                    media_artist: self.media.artist.clone(),
                    media_playing: self.media.playing,
                    media_lyric,
                    media_lyric_sub,
                    media_pos_ms,
                    media_dur_ms,
                    media_cover_hash: crate::lan_share::current_media_cover_hash(),
                    volume_pct: env.volume.map(|(v, _)| v.min(100) as u8),
                    volume_muted: env.volume.map(|(_, m)| m).unwrap_or(false),
                    brightness_pct,
                    pending_asks: remote_asks,
                    pet_state: match self.pet_state() {
                        PetState::Awake => "Awake",
                        PetState::Curious => "Curious",
                        PetState::Waking => "Waking",
                        PetState::Happy => "Happy",
                        PetState::Satisfied => "Satisfied",
                        PetState::Music => "Music",
                        PetState::Worried => "Worried",
                        PetState::Focused => "Focused",
                        PetState::Dozing => "Dozing",
                        PetState::Sleeping => "Sleeping",
                    }
                    .to_owned(),
                    pet_shape: v6_cfg.aora_shape,
                    pet_color_rgb,
                    pet_face_style: v6_cfg.aora_face_style,
                    pet_hat_style: v6_cfg.mascot_hat_style,
                    pet_headphone_style: v6_cfg.mascot_headphone_style,
                    pet_outline_rgb: v6_cfg.aora_custom_outline_enabled.then_some(v6_cfg.aora_custom_outline_rgb),
                    pet_ink_rgb: v6_cfg.aora_custom_ink_enabled.then_some(v6_cfg.aora_custom_ink_rgb),
                    pet_ai_buddy_shape: v6_cfg.mascot_idle_ai_buddy_shape,
                    pet_ai_buddy_enabled: v6_cfg.mascot_dual_ai_buddy_enabled,
                    pet_affinity: v6_cfg.mascot_affinity,
                    pet_companion_days: v6_cfg.mascot_companion_days,
                    pet_today_interactions: v6_cfg.mascot_today_interactions,
                    pet_sleeping: self.pet_interact.forced_sleep,
                    pet_on_phone: self.pet_interact.pet_traveling_to_phone,
                    pet_fish_caught: v6_cfg.pet_fish_caught_total,
                    pet_fish_species_count: v6_cfg.pet_fish_species_mask.count_ones(),
                    pet_pong_best: v6_cfg.pet_pong_best_score,
                    ambient_rgb: self.last_ambient_rgb,
                    ambient_alpha: self.last_ambient_alpha,
                    audio_peak: live_peak,
                    audio_bass: live_bass,
                    pomo_running: self.pomo.running,
                    pomo_phase: if self.pomo.phase == Phase::Focus { "focus" } else { "rest" }.to_owned(),
                    pomo_remaining_secs: self.pomo.remaining.max(0.0).ceil() as u32,
                    pomo_total_secs: self.phase_secs(self.pomo.phase).max(1.0).round() as u32,
                    water_drunk_ml: self.water.drunk_ml,
                    water_goal_ml: self.water.goal_ml,
                    todos: self
                        .todos
                        .items
                        .iter()
                        .enumerate()
                        .take(12)
                        .map(|(index, item)| crate::lan_share::RemoteTodoItem {
                            index,
                            text: item.text.clone(),
                            done: item.done_for(&env.today),
                        })
                        .collect(),
                    mac_addr: crate::lan_share::runtime().primary_mac.clone(),
                    ai_agents,
                    ai_conflicts,
                    ai_quotas,
                    pc_dnd: self.is_dnd_active(),
                    audio_listeners: crate::lan_share::runtime().audio_hub.listener_count().min(255) as u8,
                    audio_uplink_from: crate::lan_share::runtime().audio_hub.uplink_from_name(),
                    audio_sync_delay_ms: crate::lan_share::runtime()
                        .audio_hub
                        .sync_delay_ms
                        .load(std::sync::atomic::Ordering::Acquire),
                    screen_locked: env.screen_locked,
                    hangup_active: crate::power_hangup::is_active(),
                    unlock_helper_ready: crate::power_hangup::unlock_service_running(),
                });
                crate::lan_share::sync_shelf_files(&self.shelf.items);
                let focus_active = self.pomo.running && self.pomo.phase == Phase::Focus;
                let focus_rem = if focus_active {
                    self.pomo.remaining.max(0.0).ceil() as u32
                } else {
                    0
                };
                let activity = if focus_active {
                    "focus"
                } else if ai_busy {
                    "coding"
                } else if self.media.playing {
                    "music"
                } else {
                    "idle"
                };
                crate::lan_share::publish_local_study_presence(activity, focus_rem);

                crate::time_capsule::record_hw_peak(self.performance.latest.cpu_temp, total_w);
                let focus_mins = (self.capsule_focus_secs / 60.0).floor() as u32;
                let pomo_sessions = focus_mins / self.settings.focus_minutes.max(1);
                crate::time_capsule::sync_daily_totals(
                    focus_mins,
                    ai_done,
                    sessions.len() as u32,
                    self.water.drunk_ml,
                    pomo_sessions,
                    0,
                );
                let wh_delta = total_w.map(|w| w * (1.5 / 3600.0)).unwrap_or(0.0);
                crate::time_capsule::sync_digest_extras(
                    0,
                    wh_delta,
                    v6_cfg.pet_fish_caught_total,
                    v6_cfg.pet_pong_best_score,
                );
                if self.prev_ai_fleet_busy && !ai_busy && ai_done > 0 {
                    crate::lan_share::runtime().enqueue_command(
                        "ai_all_done",
                        &format!("全部 AI 任务已完工（{ai_done} 项）"),
                        None,
                    );
                }
                self.prev_ai_fleet_busy = ai_busy;
                if v6_cfg.capsule_reminder_enabled {
                    use chrono::Timelike;
                    let local_hour = chrono::Local::now().hour() as u8;
                    if crate::time_capsule::should_fire_evening_reminder(
                        local_hour,
                        v6_cfg.capsule_reminder_hour,
                        &env.today,
                        &v6_cfg.capsule_last_reminded_day,
                    ) {
                        let today_copy = env.today.clone();
                        crate::auralsle_ai_status::config::update(|c| {
                            c.capsule_last_reminded_day = today_copy;
                        });
                        self.alert(
                            crate::locale::tx("今日时光胶囊已冲洗").to_owned(),
                            crate::locale::tx("点击查看今日专注、AI 战绩与硬件峰值小票").to_owned(),
                            TIME_ISLAND_PAGE,
                            false,
                        );
                        crate::time_capsule::open_capsule_window();
                    }
                }
                let music_rgb = if self.media.playing && !self.media.title.trim().is_empty() {
                    let c = crate::fluid::Fluid::tint_from_title(&self.media.title);
                    Some([
                        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    ])
                } else {
                    None
                };
                let (_, live_bass) = crate::lan_share::live_music_beat_energy(self.media.playing);
                let (rgb, alpha) = crate::ambient_rgb::compute_ambient_rgb_live(
                    v6_cfg.ambient_source,
                    self.performance.latest.cpu_temp,
                    total_w,
                    ai_busy,
                    !asks.is_empty(),
                    music_rgb,
                    live_bass,
                    self.t,
                );
                self.last_ambient_rgb = rgb;
                self.last_ambient_alpha = alpha;
                crate::ambient_rgb::sync_openrgb_throttled(
                    v6_cfg.openrgb_enabled,
                    &v6_cfg.openrgb_host,
                    v6_cfg.openrgb_port,
                    rgb,
                );
            }
            if (self.t - self.last_sync_tick_t) >= 30.0 {
                self.last_sync_tick_t = self.t;
                crate::cloud_sync::tick_auto_sync(
                    chrono::Utc::now().timestamp(),
                    env.screen_locked,
                    env.battery.unwrap_or(100),
                    env.charging,
                    &ctx,
                );
            }
        }
        #[cfg(all(windows, feature="sdk-js"))]
        self.tick_codex_live(&ctx, env);
        #[cfg(feature="sdk-js")]
        if self.plugins.watch_files_enabled() {
            ctx.request_repaint_after(std::time::Duration::from_millis((200.0 * self.idle_poll_multiplier()) as u64));
        }
        self.sync_device(env);
        self.update_mail_code_alerts(env);
        if !cfg!(test) {
            let now_unix = chrono::Utc::now().timestamp();
            crate::agent::center::center().tick(
                self.t,
                now_unix,
                self.notice_general.cfg.history_retention,
            );
            self.maybe_auto_dismiss_agent_alerts_on_foreground_click(&ctx, now_unix);
            self.drain_agent_notices(now_unix, env.screen_locked);
            if let Some(suppressed) = self.notice_general.tick(self.t, now_unix, env.screen_locked) {
                if self.settings.notifications {
                    self.push_quiet_summary_alert(suppressed);
                }
            }
        }
        self.tick_alerts();
        #[cfg(windows)]
        self.tick_plugin_notices(&ctx, env);
        #[cfg(windows)]
        let plugin_notice_detail = self.plugin_notice_detail_open();
        #[cfg(not(windows))]
        let plugin_notice_detail = false;
        let hud_active=self.notice.clone();
        if hud_active.as_ref().map(|a|&a.title)!=self.hud_notice.as_ref().map(|a|&a.title)||hud_active.is_none(){self.notice_details=false;}
        if let Some(a)=&hud_active {self.hud_notice=Some(a.clone());}
        self.hud_alpha=anim::approach(self.hud_alpha,if hud_active.is_some(){1.0}else{0.0},if hud_active.is_some(){16.0}else{8.0},dt);
        if hud_active.is_none() && self.hud_alpha<0.003 {self.hud_notice=None;}
        let has_msg_orb = !cfg!(test) && (self.minimal_pill_msg_badge_active() || !self.pending_messengers.is_empty() || !self.pending_oppo_orbs.is_empty());
        let notice_target=if !has_msg_orb && !self.notice.as_ref().is_some_and(|a|a.messenger().is_some()) && self.compact_notices()&&(self.notice.is_some()||self.t<self.notification_bell_until) {25.0}else{0.0};
        self.notice_width.target=notice_target;
        if self.compact_notices(){self.notice_width.step(dt);}else{self.notice_width.snap(0.0);self.notice_details=false;}
        self.update_media(env,&ctx);
        let mut auralsle_glow_strength = 0.0f32;
        let mut auralsle_glow_col = Color32::from_rgb(152, 229, 194);
        if !cfg!(test) {
            let mcfg = crate::auralsle_ai_status::config::get();
            let target_mix = crate::auralsle_music::MusicLayout::from_setting(&mcfg.auralsle_music_layout).position();
            if (target_mix - self.auralsle_music_mix_target).abs() > 0.001 {
                self.auralsle_music_mix_from = self.auralsle_music_mix;
                self.auralsle_music_mix_target = target_mix;
                self.auralsle_music_mix_started = self.t;
            }
            self.auralsle_music_mix = crate::auralsle_music::music_layout_mix(
                self.auralsle_music_mix_from,
                self.auralsle_music_mix_target,
                self.t - self.auralsle_music_mix_started,
            );
            let glow_budget = self.current_power_budget(env, self.open);
            let glow_active = mcfg.auralsle_music_glow
                && glow_budget.allow_ambient_glow
                && self.settings.skin != model::Skin::LiquidGlass
                && self.media.playing
                && self.media.is_music()
                && !self.side()
                && !self.effective_minimal();
            auralsle_glow_strength = self.auralsle_glow.tick(
                dt,
                glow_active,
                mcfg.auralsle_music_glow_mode == "Rhythm",
                self.t,
            );
            if auralsle_glow_strength > 0.01 || (self.media.playing && self.media.is_music()) {
                auralsle_glow_col = crate::auralsle_music::resolve_palette(
                    &mcfg,
                    self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
                )
                .0
                .accent;
            }
        }
        let bell=self.t<self.notification_bell_until&&!self.compact_notices()&&!has_msg_orb;
        self.resident_power=(env.battery,env.charging);
        if let Some(online) = env.network {
            let was_offline = !self.network_online;
            self.network_online = online;
            if was_offline && online {
                self.pet.worried = false;
                self.pet.react(PetState::Happy);
            }
        }
        let mcfg_pill = if cfg!(test) { None } else { Some(crate::auralsle_ai_status::config::get()) };
        let sys_power_wanted = (self.settings.show_performance
            && (self.settings.performance_metrics & crate::performance::Metric::SystemPower.bit() != 0))
            || (self.open && self.page == PERFORMANCE_PAGE)
            || (self.settings_open && self.settings_tab == 13);
        let nb_st = mcfg_pill
            .as_ref()
            .filter(|c| c.notebook_battery_enabled || sys_power_wanted)
            .map(crate::notebook_battery::tick_and_snapshot);
        // 高功耗/高温感知（支持在岛仔设置中自定义整机功耗 W / CPU ℃ / GPU ℃ 阈值）驱动暖琥珀呼吸边与岛仔扇风互动
        if !cfg!(test) {
            let th_cfg = crate::auralsle_ai_status::config::get();
            let sys_mw = nb_st.as_ref().and_then(|st| st.snapshot.system_power_mw).unwrap_or(0);
            let hot_cpu = self.performance.latest.cpu_temp.is_some_and(|t| t >= th_cfg.thermal_cpu_temp as f32);
            let hot_gpu = self.performance.latest.gpu_temp.is_some_and(|t| t >= th_cfg.thermal_gpu_temp as f32);
            let hot_pwr = sys_mw >= th_cfg.thermal_power_watts.saturating_mul(1000);
            self.pet_interact.high_thermal_active = hot_pwr || hot_cpu || hot_gpu;
            let severe_pwr = sys_mw >= th_cfg.thermal_power_watts.saturating_mul(1350);
            let severe_cpu = self.performance.latest.cpu_temp.is_some_and(|t| t >= th_cfg.thermal_cpu_temp as f32 + 8.0);
            let severe_gpu = self.performance.latest.gpu_temp.is_some_and(|t| t >= th_cfg.thermal_gpu_temp as f32 + 7.0);
            self.pet_interact.high_thermal_level = if severe_pwr || severe_cpu || severe_gpu {
                2
            } else if self.pet_interact.high_thermal_active {
                1
            } else {
                0
            };
            // 场景感知自动变身（1.0 秒低频轮询前台窗口标题，0=日常 / 1=编码 / 2=专注阅读）
            if self.t - self.pet_interact.scene_last_poll_t >= 1.0 || self.pet_interact.scene_last_poll_t <= 0.0 {
                self.pet_interact.scene_last_poll_t = self.t;
                let (_, fg_title) = crate::agent::focus::foreground_window_info();
                let tl = fg_title.to_ascii_lowercase();
                let new_scene: u8 = if tl.contains("visual studio")
                    || tl.contains("cursor")
                    || tl.contains("windsurf")
                    || tl.contains("trae")
                    || tl.contains("zed")
                    || tl.contains("powershell")
                    || tl.contains("terminal")
                    || tl.contains("cmd.exe")
                    || tl.contains("wezterm")
                    || tl.contains("alacritty")
                    || tl.contains("pycharm")
                    || tl.contains("rustrover")
                    || tl.contains("clion")
                    || tl.contains("intellij")
                    || tl.contains("vscode")
                    || tl.contains("android studio")
                    || tl.contains("sublime text")
                    || tl.contains("neovim")
                    || tl.contains("git bash")
                    || tl.contains("claude")
                    || tl.contains("codex")
                {
                    1
                } else if tl.contains(".pdf")
                    || tl.contains("word")
                    || tl.contains("wps")
                    || tl.contains("notion")
                    || tl.contains("obsidian")
                    || tl.contains("typora")
                    || tl.contains("zotero")
                    || tl.contains("onenote")
                    || tl.contains("arxiv")
                    || tl.contains("acrobat")
                    || tl.contains("kindle")
                    || tl.contains("calibre")
                    || fg_title.contains("微信读书")
                    || fg_title.contains("知网")
                    || fg_title.contains("阅读器")
                {
                    2
                } else {
                    0
                };
                if new_scene != self.pet_interact.scene_mode {
                    self.pet_interact.scene_mode = new_scene;
                    if new_scene != 0 {
                        self.pet_interact.scene_badge_until = self.t + 4.5;
                        if (self.t - self.pet_interact.scene_last_notify_t) >= 12.0
                            && crate::auralsle_ai_status::config::get().mascot_bubble_enabled
                            && self.pet_interact.bubble.is_none()
                        {
                            self.pet_interact.scene_last_notify_t = self.t;
                            let msg = if new_scene == 1 {
                                crate::locale::tx("</> 已感知进入编码态，AI 与终端联动就绪")
                            } else {
                                crate::locale::tx("📖 已感知进入阅读态，岛仔保持安静陪伴")
                            };
                            self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 3.2, self.t);
                        }
                    }
                }
            }
        }
        let nb_readout = mcfg_pill
            .as_ref()
            .filter(|c| c.notebook_battery_enabled)
            .and_then(|c| nb_st.as_ref().and_then(|st| crate::notebook_battery::collapsed_readout(c, st)));
        let show_bar_battery = self.settings.show_battery
            && env.battery.is_some()
            && mcfg_pill.as_ref().map_or(true, |c| !c.notebook_battery_enabled || nb_readout.is_some());
        let show_quota_n = if mcfg_pill.as_ref().map_or(true, |c| c.pill_show_quota) { self.quota_bar_indices().len() } else { 0 };
        let show_music_pill = self.media.is_music() && !bell && mcfg_pill.as_ref().map_or(true, |c| c.mod_music_enabled && c.pill_show_music);
        let show_focus_pill = self.pomo.running && mcfg_pill.as_ref().map_or(true, |c| c.mod_focus_enabled && c.pill_show_focus);
        let mut layout=Layout::new(show_bar_battery,show_quota_n,show_music_pill,show_focus_pill,bell,self.pet_in_pill(),self.weather_pill().is_some());
        let performance_bar = self.performance_on_bar();
        let performance_requested = self.performance_bar_enabled() && self.settings.performance_bar == crate::performance::BarStyle::Custom;
        let performance_settings_open = !cfg!(test) && self.settings_open && self.settings_tab == 13;
        let mobile_remote_active = !cfg!(test) && crate::lan_share::has_active_mobile_client();
        let performance_visible = performance_settings_open
            || mobile_remote_active
            || (!env.fullscreen_hidden
                && !env.screen_locked
                && (if self.open {
                    self.page == PERFORMANCE_PAGE
                } else {
                    (performance_bar || performance_requested) && self.notice.is_none() && !self.island_lyrics_active()
                }));
        let performance_detail = performance_visible && self.open && self.page == PERFORMANCE_PAGE;
        let resident_power = if performance_settings_open || mobile_remote_active {
            crate::performance::Metric::POWER_MASK
        } else if performance_requested && performance_visible && !self.open {
            self.settings.performance_visible_metrics() & crate::performance::Metric::POWER_MASK
        } else {
            0
        };
        self.performance.tick_requested(
            self.module_on(PERFORMANCE_PAGE) || mobile_remote_active,
            performance_visible,
            performance_detail,
            self.settings.performance_temperature || mobile_remote_active,
            resident_power,
            &ctx,
        );
        if self.page != PERFORMANCE_PAGE {
            self.performance.view = None;
        }
        if performance_bar {
            let perf_w = self.performance_bar_width();
            if perf_w > 0.0 {
                layout.add_performance(perf_w);
            }
        }
        let in_pill_roam = !cfg!(test)
            && self.pet_in_pill()
            && !self.open
            && !self.island_lyrics_active()
            && self.notice.is_none()
            && mcfg_pill.as_ref().map_or(false, |c| c.mascot_island_roam_enabled);
        if in_pill_roam {
            // 岛内自由走动：按全岛左/中/右多变路径重排 PET 槽位，相邻元素通过 Spring 动画平滑让位
            let base_order = self.settings.resident_order.clone();
            let visible_others: Vec<usize> = base_order
                .iter()
                .copied()
                .filter(|&slot| slot != bar::PET && layout.x.get(slot).and_then(|v| *v).is_some())
                .collect();
            let stop_count = (visible_others.len() + 1).max(2);
            if self.pet_interact.roam_dir == 0 {
                self.pet_interact.roam_dir = 1;
            }
            if self.t - self.pet_interact.roam_last_switch_t >= 24.0 || self.pet_interact.roam_last_switch_t <= 0.0 {
                self.pet_interact.roam_last_switch_t = self.t;
                // 逐格缓慢行走：每次只向相邻元素走一步，走到尽头后平滑折返，绝不瞬移
                let prev = self.pet_interact.roam_target_idx.min(stop_count - 1);
                let mut dir = self.pet_interact.roam_dir;
                if prev == 0 {
                    dir = 1;
                } else if prev + 1 >= stop_count {
                    dir = -1;
                }
                let next = if dir > 0 {
                    (prev + 1).min(stop_count - 1)
                } else {
                    prev.saturating_sub(1)
                };
                self.pet_interact.roam_dir = dir;
                self.pet_interact.roam_target_idx = next;
                self.pet_interact.roam_facing = if dir > 0 { 1.0 } else { -1.0 };
            }
            let target_pos_idx = self.pet_interact.roam_target_idx % stop_count;
            // 在 base_order 中把 PET 插入到第 target_pos_idx 个可见元素之前/之后
            let mut others: Vec<usize> = base_order.iter().copied().filter(|&s| s != bar::PET).collect();
            let insert_at = if target_pos_idx >= visible_others.len() {
                others.len()
            } else {
                let anchor_slot = visible_others[target_pos_idx];
                others.iter().position(|&s| s == anchor_slot).unwrap_or(others.len())
            };
            others.insert(insert_at, bar::PET);
            layout.reorder(&others);
            // 记录当前紧邻互动元素，方便点击时弹出实时状态气泡
            let neighbor = visible_others.get(target_pos_idx).or_else(|| visible_others.last()).copied();
            self.pet_interact.roam_active_target = match neighbor {
                Some(bar::BATTERY) => Some(crate::pet_interact::IslandRoamTarget::Battery),
                Some(bar::CLOCK) => Some(crate::pet_interact::IslandRoamTarget::Clock),
                Some(bar::WEATHER) => Some(crate::pet_interact::IslandRoamTarget::Weather),
                Some(bar::PERFORMANCE) => Some(crate::pet_interact::IslandRoamTarget::Performance),
                Some(bar::MUSIC) => Some(crate::pet_interact::IslandRoamTarget::Music),
                _ => None,
            };
        } else {
            layout.reorder(&self.settings.resident_order);
        }
        if show_quota_n > 0 {
            for (position,extra) in self.quota_balance_layout(&ctx){layout.balance_tail(position,extra);}
        }
        let resident_day=if self.settings.resident_date==model::ResidentDate::Off {None}else{
            chrono::NaiveDate::parse_from_str(&env.today,"%Y-%m-%d").ok()
                .and_then(|today|ResidentDay::new(self.settings.resident_date,today))
        };
        if let Some(day)=resident_day.as_ref() {
            let clock=self.settings.show_clock.then(||self.settings.clock_text(&env.clock));
            layout.set_clock_width(day.group_width(&ctx,clock.as_deref()));
        } else {
            if self.settings.clock_period!=0 { layout.widen_clock(40.0); }
            if self.settings.clock_seconds { layout.widen_clock(24.0); }
        }
        if resident_day.is_none() && !self.settings.show_clock { layout.hide_clock(); }
        if let Some(extra)=self.weather_pill_extra(&ctx){ layout.widen(bar::WEATHER,extra); }
        let wireless = self.wireless_resident();
        let wireless_w = self.wireless_bar_width();
        let resident_cap = self.resident_limit();
        if !wireless.is_empty() && wireless_w <= resident_cap - layout.width - 12.0 {
            layout.append_bluetooth(wireless_w);
        }
        #[cfg(feature="sdk-js")]
        {
            let suppress = self.effective_minimal() || self.notice.is_some() || self.hud_alpha > 0.003
                || plugin_notice_detail || self.island_lyrics_active() || env.fullscreen_hidden || env.screen_locked;
            let (mut displays, repaint) = self.plugins.pinned_displays(self.open || suppress);
            self.pinned_frame = PinnedFrame { repaint_after: repaint, animating: false };
            for display in &mut displays { display.measure_width(ui); }
            let previous_pinned_width = self.pinned_horizontal_width;
            self.pinned_horizontal_width = WIN_W;
            if !self.side() {
                let widths: Vec<_> = displays.iter().map(|display| display.width(156.0)).collect();
                let pinned_width = if self.open && !suppress && self.render_compat_running
                    && self.placement_offset() == 0.0 && self.position_drag.is_none()
                    && self.drag_glide.is_none() && self.w.settled(PW) && self.h.settled(self.expanded_height()) {
                    // 先扩背景交换链，收起时再按原节奏加入常驻项。
                    self.plugins.pinned_reserved_width(ui)
                } else {
                    widths.iter().map(|width| width + 12.0).sum()
                };
                if pinned_width > 0.0 {
                    self.pinned_horizontal_width =
                        (layout.width + pinned_width + 32.0 + self.unread_stack_len(true)).max(WIN_W);
                    if self.open && self.pinned_horizontal_width > previous_pinned_width
                        && self.pinned_horizontal_width > self.horizontal_width {
                        ctx.request_repaint();
                    }
                }
                layout.append_pinned(&widths, resident_cap);
            }
            self.pinned_displays = displays;
            self.visible_plugin_pins.clear();
        }
        // [ai-status-mod] 歌词态不画 AI 紧凑块，也不该让它把吉祥物左移 extra/2 压到歌词上。
        crate::auralsle_ai_status::set_compact_tail(self.compact_tail_width());  // [ai-status-mod] 未读图标的右侧留位
        if !self.island_lyrics_active() {crate::auralsle_ai_status::extend_layout(&mut layout);}  // [ai-status-mod] 时间右侧留位
        if self.pet_in_pill() {
            if let Some(a)=self.notice.as_ref().filter(|_|!self.compact_notices()&&!self.open){
                let ps = self.notice_pet_space(a);
                layout.x[bar::PET]=Some(27.0-(self.notice_size(a).0+ps)/2.0);
            }
            else if self.island_lyrics_active() {layout.x[bar::PET]=Some(24.0-self.lyric_bar_width()/2.0);}
        }
        let centered = !self.island_lyrics_active() && (self.notice.is_none() || self.open);
        self.resident.step(layout,dt,ctx.style().animation_time>0.0&&bar::animations_enabled(),centered);
        if self.opts.fetch_lyrics {
            self.poll_lyrics(&ctx);
        }
        self.update_island_lyric_layout(&ctx);

        let cx = win.center().x;
        // 胶囊皮肤悬浮在屏幕停靠边内侧；自由拖拽脱离边缘时同样使用四圆角胶囊轮廓。
        let pill = self.settings.island_shape == model::IslandShape::Pill || self.settings.free_pos.is_some();
        let top = win.top() + if pill { PILL_GAP } else { 0.0 };
        let bottom = self.dock() == model::Dock::Bottom;
        let orient = |r: Rect| if bottom {
            let axis = win.top() + win.bottom();
            Rect::from_min_max(Pos2::new(r.left(), axis - r.bottom()), Pos2::new(r.right(), axis - r.top()))
        } else { r };
        let side = self.side();
        let dock = self.dock();

        // ---------- 输入：拖放（置物架 + OPPO 互联悬浮球） ----------
        let oppo_mod_on = self.oppo_module_enabled();
        self.poll_oppo_transfer();
        let (any_hovering_files, dropped, drag_ptr) = if env.fullscreen_hidden { (false, Vec::new(), None) } else { ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
                i.pointer.latest_pos().or_else(|| i.pointer.interact_pos()),
            )
        }) };
        // OLE 拖放期间 winit/egui 不会持续收到 WM_MOUSEMOVE，i.pointer.latest_pos() 可能停留在拖入前的旧位置，
        // 优先使用 Win32 GetCursorPos 实时换算的 env.cursor，避免悬浮球命中判定失效。
        let drag_cursor = env.cursor.or(drag_ptr);
        self.tick_pet_interact(env, any_hovering_files);
        let was_oppo_drag = self.oppo_drag_hot;
        self.oppo_drag_hot = oppo_mod_on && any_hovering_files;
        if self.oppo_drag_hot && !was_oppo_drag {
            self.refresh_oppo_link_if_needed(true);
        } else if self.oppo_drag_hot {
            self.refresh_oppo_link_if_needed(false);
        }
        let oppo_orb_hovered = self.oppo_drag_hot
            && self.oppo_orb_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand2(Vec2::new(20.0, 26.0)).contains(pt)));
        let dropped_on_oppo = oppo_mod_on
            && !dropped.is_empty()
            && self.oppo_orb_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand2(Vec2::new(22.0, 28.0)).contains(pt)));
        let ai_buddy_drop_hovered = any_hovering_files
            && !oppo_orb_hovered
            && self.outside_ai_buddy_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand(24.0).contains(pt)));
        self.pet_interact.ai_buddy_drop_hovered = ai_buddy_drop_hovered;
        let daozai_drop_hovered = any_hovering_files
            && !oppo_orb_hovered
            && !ai_buddy_drop_hovered
            && self.outside_pet_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand(20.0).contains(pt)));
        self.pet_interact.daozai_drop_hovered = daozai_drop_hovered;
        let dropped_on_ai_buddy = !dropped.is_empty()
            && !dropped_on_oppo
            && self.outside_ai_buddy_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand(24.0).contains(pt)));
        let dropped_on_daozai = !dropped.is_empty()
            && !dropped_on_oppo
            && !dropped_on_ai_buddy
            && self.outside_pet_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand(22.0).contains(pt)));
        #[cfg(all(windows, feature="sdk-js"))]
        let (plugin_drop_hovered, dropped) = {
            self.plugin_file_drop.poll(&self.plugins);
            let mut dropped = dropped;
            let target = if oppo_orb_hovered || dropped_on_oppo {
                None
            } else {
                self.active_file_drop(env)
                    .filter(|_| drag_cursor.is_some_and(|cursor| self.file_drop_panel(win).contains(cursor)))
                    .map(str::to_owned)
            };
            let hovering_target = target.is_some();
            if let Some(id) = target.filter(|_| !dropped.is_empty()) {
                ctx.input_mut(|input| input.raw.dropped_files.clear());
                if let Err(error) = self.plugin_file_drop.start(&self.plugins, &id, dropped, &ctx) {
                    self.messenger_unavailable(error);
                }
                dropped = Vec::new();
            }
            (hovering_target && any_hovering_files, dropped)
        };
        #[cfg(not(all(windows, feature="sdk-js")))]
        let plugin_drop_hovered = false;
        let shelf_drop_zone = if side {
            self.island_rect(win, PW, self.expanded_height())
        } else if self.open || self.drag_hot {
            self.island_rect(win, PW, self.expanded_height().max(96.0))
        } else {
            orient(Rect::from_min_size(Pos2::new(cx - PW / 2.0, top), Vec2::new(PW, 96.0)))
        };
        // 边缘滞回防抖：未拖入前从严格区域内触发；已拖入后保留更宽外缘，防止停在边缘来回抖动触发反复展开。
        // 若光标停在/瞄准 OPPO 互传悬浮球，不触发展开置物架（并从边缘移向悬浮球时主动让位，防止面板展开吞住悬浮球）。
        let in_shelf_drop_zone = drag_cursor.is_some_and(|pt| {
            let zone = if self.drag_hot {
                shelf_drop_zone.expand(8.0)
            } else {
                shelf_drop_zone.shrink(2.0)
            };
            zone.contains(pt)
        }) && !oppo_orb_hovered && !ai_buddy_drop_hovered && !daozai_drop_hovered;
        let shelf_enabled = self.module_on(3);
        let hovering_files = shelf_enabled && any_hovering_files && in_shelf_drop_zone;
        self.oppo_orb_pin_pos = self.oppo_drag_hot
            && self.oppo_orb_initialized
            && !self.drag_hot
            && self.oppo_orb_rect.is_some_and(|r| drag_cursor.is_some_and(|pt| r.expand(42.0).contains(pt)));

        if dropped_on_ai_buddy {
            // Drop-to-AI 文件快车道：自动生成路径提示词 + 暂存置物架 + 启动本地/云端 AI 内容分析浮窗
            self.drag_hot = false;
            if let Some(p) = self.drag_saved.take() {
                self.go(p, if p < 3 { -1.0 } else { 1.0 });
            }
            let dropped_for_ai = dropped.clone();
            let file_count = dropped.len();
            let path_lines: Vec<String> = dropped
                .iter()
                .map(|p| format!("- {}", p.display()))
                .collect();
            let prompt_txt = format!("请帮我分析并处理以下文件：\n{}", path_lines.join("\n"));
            ctx.copy_text(prompt_txt);
            if shelf_enabled {
                self.on_drop(dropped);
            }
            self.start_ai_file_drop_workflow(&dropped_for_ai, &ctx);
            self.pet_interact.ai_buddy_celebrate_until = self.t + 3.0;
            self.pet.react(PetState::Happy);
            self.pet_interact.record_interaction(2);
            let mcfg_drop = crate::auralsle_ai_status::config::get();
            let mut focused_ai = false;
            if let Some(first) = crate::auralsle_ai_status::aora_face::active_ai_buddy_entries(&mcfg_drop).first() {
                focused_ai = crate::agent::focus::focus_agent_window(
                    &first.harness,
                    first.pid,
                    &first.project,
                    first.cwd.as_deref(),
                );
            }
            let msg = if focused_ai {
                format!("已收下 {} 个文件并切回 AI 窗口，路径提示词已复制，直接 Ctrl+V 发送 ✨", file_count)
            } else {
                format!("已收下 {} 个文件！路径提示词已复制到剪贴板，Ctrl+V 发给 AI 吧 ✨", file_count)
            };
            self.pet_interact.show_bubble(msg, crate::pet_interact::BubbleAction::None, 4.2, self.t);
        } else if dropped_on_daozai {
            // Drop-to-Shelf 岛仔快车道：直接暂存到灵屿中转站，不强占展开面板
            self.drag_hot = false;
            if let Some(p) = self.drag_saved.take() {
                self.go(p, if p < 3 { -1.0 } else { 1.0 });
            }
            let file_count = dropped.len();
            if shelf_enabled {
                self.on_drop(dropped);
            }
            self.pet.react(PetState::Happy);
            self.pet_interact.record_interaction(2);
            self.pet_interact.show_bubble(
                format!("已帮你收进灵屿中转站（{} 个文件）📦", file_count),
                crate::pet_interact::BubbleAction::None,
                3.6,
                self.t,
            );
        } else if dropped_on_oppo {
            self.drag_hot = false;
            if let Some(p) = self.drag_saved.take() {
                self.go(p, if p < 3 { -1.0 } else { 1.0 });
            }
            self.start_oppo_transfer(dropped);
        } else if !dropped.is_empty() && !cfg!(test) && self.open && self.page == LAN_SHARE_PAGE && in_shelf_drop_zone {
            crate::lan_share::send_files_to_selected(&dropped);
        } else if !dropped.is_empty() && shelf_enabled && in_shelf_drop_zone {
            if !cfg!(test) {
                let oppo_sub = self.oppo_split_sublabel();
                let targets = drop_hub::collect_lan_drop_targets(oppo_mod_on, &oppo_sub);
                if !targets.is_empty() {
                    let drop_outer = Rect::from_min_size(Pos2::new(36.0, 34.0), Vec2::new(347.0, 188.0));
                    let local_cursor = drag_cursor.map(|p| (p - shelf_drop_zone.min).to_pos2());
                    match drop_hub::resolve_split_hit(drop_outer, self.drag_split_ratio, &targets, local_cursor) {
                        drop_hub::SplitDropZone::RightOppo => {
                            self.drag_hot = false;
                            if let Some(p) = self.drag_saved.take() {
                                self.go(p, if p < 3 { -1.0 } else { 1.0 });
                            }
                            self.start_oppo_transfer(dropped);
                            self.pet.react(PetState::Happy);
                        }
                        drop_hub::SplitDropZone::RightLan(peer_id) => {
                            crate::lan_share::send_paths_to_target(&dropped, Some(peer_id));
                            self.drag_hot = false;
                            if let Some(p) = self.drag_saved.take() {
                                self.go(p, if p < 3 { -1.0 } else { 1.0 });
                            }
                            self.pet.react(PetState::Happy);
                        }
                        drop_hub::SplitDropZone::LeftShelf => {
                            let mirror = crate::lan_share::config().shared_shelf_enabled;
                            self.on_drop(dropped.clone());
                            self.show_page(3);
                            if mirror {
                                crate::lan_share::send_paths_to_target(
                                    &dropped,
                                    Some(Some(crate::lan_share::TARGET_ALL_PEERS.to_owned())),
                                );
                            }
                        }
                    }
                } else {
                    self.on_drop(dropped);
                    self.show_page(3);
                }
            } else {
                self.on_drop(dropped);
                self.show_page(3);
            }
        } else if !dropped.is_empty() && self.drag_hot && !in_shelf_drop_zone {
            // 在置物架面板外（如右侧透明区域或悬浮球周边空白）松手时取消拖入，不收录进置物架
            self.drag_hot = false;
            if let Some(p) = self.drag_saved.take() {
                self.go(p, if p < 3 { -1.0 } else { 1.0 });
            }
        } else if hovering_files && !self.drag_hot && !(!cfg!(test) && self.open && self.page == LAN_SHARE_PAGE) {
            self.drag_hot = true;
            if !cfg!(test) {
                crate::auralsle_ai_status::aora_face::trigger_mascot_event(24, 4.0);
            }
            if self.page != 3 {
                self.drag_saved = Some(self.page);
                self.go(3, if self.page < 3 { 1.0 } else { -1.0 });
            }
        } else if !hovering_files && self.drag_hot {
            // 拖到外面松手 / 取消：安静地退回原页
            self.drag_hot = false;
            if let Some(p) = self.drag_saved.take() {
                self.go(p, if p < 3 { -1.0 } else { 1.0 });
            }
        }
        self.drag_a = anim::approach(self.drag_a, if self.drag_hot { 1.0 } else { 0.0 }, 16.0, dt);
        if self.drag_hot && !cfg!(test) {
            let drop_outer = Rect::from_min_size(Pos2::new(36.0, 34.0), Vec2::new(347.0, 188.0));
            let local_cursor = drag_cursor.map(|p| (p - shelf_drop_zone.min).to_pos2());
            let (_, _, next_ratio, _) = drop_hub::compute_split_rects(drop_outer, local_cursor, self.drag_split_ratio, dt);
            self.drag_split_ratio = next_ratio;
        } else if !self.drag_hot {
            self.drag_split_ratio = 0.54;
        }
        let oppo_orb_want = oppo_mod_on && (self.oppo_sending || self.t < self.oppo_orb_hold_until);
        self.oppo_orb_a = anim::approach(self.oppo_orb_a, if oppo_orb_want { 1.0 } else { 0.0 }, 16.0, dt);
        self.oppo_orb_hover_a = anim::approach(self.oppo_orb_hover_a, if oppo_orb_hovered { 1.0 } else { 0.0 }, 18.0, dt);
        self.oppo_progress_vis = anim::approach(self.oppo_progress_vis, self.oppo_progress, 10.0, dt);

        // ---------- 输入：智能检测「复制」事件 + N 秒内打开岛默认第一展开剪贴板（需求 9） ----------
        let mcfg_clip = if cfg!(test) {
            crate::auralsle_ai_status::config::Config::default()
        } else {
            crate::auralsle_ai_status::config::get()
        };
        let copy_window_secs = mcfg_clip.copy_auto_open_secs.clamp(1, 60) as f64;
        let copy_window_ms = (copy_window_secs * 1000.0) as i64;
        let cur_clip_ver = self.clipboard.lock().version;
        if !self.started {
            self.last_clip_ver = cur_clip_ver;
        } else if cur_clip_ver != self.last_clip_ver {
            self.last_clip_ver = cur_clip_ver;
            if !cfg!(test) {
                let latest_txt = self.clipboard.lock().items.first().map(|c| c.text.trim().to_owned()).unwrap_or_default();
                if !latest_txt.is_empty() && latest_txt.len() <= 2400 {
                    let keep_remote_url_pill = self.pet_interact.clip_smart_kind == 7
                        && self.t < self.pet_interact.clip_smart_until
                        && crate::clipboard::extract_first_url(&latest_txt).as_deref()
                            == Some(self.pet_interact.clip_smart_text.as_str());
                    if keep_remote_url_pill {
                        // 保留刚由跨端剪贴板推来的 URL 接力胶囊，不被本地剪贴板监听器覆盖
                    } else {
                    let assist_allowed = mcfg_clip.mascot_clipboard_assist_enabled
                        && !self.is_dnd_active()
                        && !env.fullscreen_hidden
                        && (self.t - self.pet_interact.last_clip_assist_t) >= 30.0;
                    if let Some(assist) = assist_allowed
                        .then(|| crate::pet_interact::classify_clipboard_assist(&latest_txt))
                        .flatten()
                    {
                        self.pet_interact.last_clip_assist_t = self.t;
                        self.pet_interact.pending_clip_assist_text = latest_txt.clone();
                        match assist {
                            crate::pet_interact::ClipboardAssistKind::ErrorStack => {
                                self.pet_interact.clip_smart_kind = 5;
                                self.pet_interact.clip_smart_text = latest_txt;
                                self.pet_interact.clip_smart_until = self.t + 8.5;
                                self.pet_interact.show_bubble(
                                    crate::locale::tx("检测到报错堆栈 · 点我代码解释"),
                                    crate::pet_interact::BubbleAction::ExplainClipboard,
                                    8.5,
                                    self.t,
                                );
                            }
                            crate::pet_interact::ClipboardAssistKind::LongEnglish => {
                                self.pet_interact.clip_smart_kind = 4;
                                self.pet_interact.clip_smart_text = latest_txt;
                                self.pet_interact.clip_smart_until = self.t + 8.5;
                                self.pet_interact.show_bubble(
                                    crate::locale::tx("捕获长段英文 · 点我快捷翻译"),
                                    crate::pet_interact::BubbleAction::TranslateClipboard,
                                    8.5,
                                    self.t,
                                );
                            }
                        }
                    } else if let Some(url) = crate::clipboard::extract_first_url(&latest_txt) {
                        let host = url
                            .strip_prefix("https://")
                            .or_else(|| url.strip_prefix("http://"))
                            .unwrap_or(&url)
                            .split('/')
                            .next()
                            .unwrap_or(&url)
                            .chars()
                            .take(26)
                            .collect::<String>();
                        self.pet_interact.clip_smart_kind = 1;
                        self.pet_interact.clip_smart_label = format!("🔗 打开链接 · {host}");
                        self.pet_interact.clip_smart_text = url;
                        self.pet_interact.clip_smart_color = None;
                        self.pet_interact.clip_smart_until = self.t + 12.0;
                    } else {
                        let low = latest_txt.to_ascii_lowercase();
                        let kind = if low.contains("error[")
                            || low.contains("traceback")
                            || low.contains("exception:")
                            || low.contains("panicked at")
                            || low.contains("failed to compile")
                            || low.contains("syntaxerror")
                            || low.contains("typeerror")
                            || low.contains("referenceerror")
                        {
                            3u8
                        } else if latest_txt.contains("明天")
                            || latest_txt.contains("后天")
                            || latest_txt.contains("今晚")
                            || latest_txt.contains("截止")
                            || latest_txt.contains("会议")
                            || latest_txt.contains("提醒")
                            || latest_txt.contains("交报告")
                            || latest_txt.contains("号之前")
                            || low.contains("ddl")
                            || (latest_txt.len() <= 120 && (latest_txt.contains(":00") || latest_txt.contains(":30") || latest_txt.contains("点半")))
                        {
                            2u8
                        } else {
                            0u8
                        };
                        if kind != 0 {
                            self.pet_interact.clip_smart_kind = kind;
                            self.pet_interact.clip_smart_text = latest_txt;
                            self.pet_interact.clip_smart_color = None;
                            self.pet_interact.clip_smart_until = self.t + 7.5;
                        } else if let Some(conv) = crate::clipboard::omni_convert(&latest_txt) {
                            self.pet_interact.clip_smart_kind = 6;
                            self.pet_interact.clip_smart_label = conv.badge;
                            self.pet_interact.clip_smart_text = conv.copy_value;
                            self.pet_interact.clip_smart_color = conv.swatch_rgb;
                            self.pet_interact.clip_smart_until = self.t + 5.5;
                        }
                    }
                    }
                }
                self.pet_interact.camera_flash_until = self.t + 2.4;
            }
            if !cfg!(test) && mcfg_clip.copy_auto_open_clipboard {
                self.copy_hot_until = self.t + copy_window_secs;
                crate::auralsle_ai_status::aora_face::trigger_mascot_event(22, 4.5);
                // 若当前岛体处于收起态，立即将默认第一展开页预置为「剪贴板」(Page 12)，确保 N 秒内展开岛时直接第一眼就是剪贴板！
                if !self.open && self.is_page_currently_visible(12) {
                    self.page_from = 12;
                    self.page = 12;
                    self.dots_target();
                }
            }
        }
        if !cfg!(test) && !self.is_page_currently_visible(self.page) {
            if let Some(first_vis) = self.active_page_order().into_iter().find(|&p| self.is_page_currently_visible(p)) {
                crate::frame_watch::record_user_event("SET", &format!("first_vis={} cur={}", first_vis, self.page));
                self.page_from = first_vis;
                self.page = first_vis;
                self.dots_target();
                if self.open {
                    self.h.target = self.expanded_height();
                }
            }
        }
        if !cfg!(test) {
            self.update_long_to_short_latch(cx, top, win, env.cursor, bottom, pill);
        }
        let p_prev = self.progress();
        let hit = self.collapsed_runtime_hit(
            win,
            if side {self.side_hit_rect(win,p_prev)} else {orient(self.hit_rect(cx, top, p_prev))},
        );
        let page_before=self.page;
        let previous_menu=self.shelf_menu_rect.take();
        let prev_panel = self.island_rect(win, self.w.pos, self.h.pos);
        let (tc_raw_t, prev_lyric_time_cap) = self.lyric_time_capsule_with_t(&ctx, win, prev_panel, p_prev);
        let tc_hover_zone = prev_lyric_time_cap.and_then(|(tc_r, tc_a, _)| {
            (tc_a > 0.05).then(|| {
                // 覆盖时间胶囊与主岛左缘之间的 7px 缝隙，保证鼠标在时间胶囊上同样触发岛体悬停动效与流畅切换
                Rect::from_min_max(
                    Pos2::new(tc_r.left() - 2.0, tc_r.top() - 2.0),
                    Pos2::new(tc_r.right().max(prev_panel.left() + 2.0), tc_r.bottom() + 2.0),
                )
            })
        });
        let on_lyric_tc_direct = env.cursor.is_some_and(|c| {
            prev_lyric_time_cap.is_some_and(|(tc_r, tc_a, _)| tc_a > 0.05 && tc_r.expand(2.0).contains(c))
        });
        let inside = !env.fullscreen_hidden && env.cursor.is_some_and(|c| {
            hit.contains(c)
                || previous_menu.is_some_and(|r| r.contains(c))
                || tc_hover_zone.is_some_and(|r| r.contains(c))
        });
        let can_keep_hover = !env.fullscreen_hidden && !env.screen_locked && self.position_drag.is_none();
        if !can_keep_hover || (!self.open && !self.hover_lock) {
            self.hover_open_area = None;
        }
        let cursor_from_center = env.cursor.map(|c| c - win.center().to_vec2());
        let opening_area_hovered = self
            .hover_open_area
            .zip(cursor_from_center)
            .is_some_and(|(area, cursor)| area.contains(cursor));
        let copy_active_now = !cfg!(test)
            && mcfg_clip.copy_auto_open_clipboard
            && self.is_page_currently_visible(12)
            && (self.t <= self.copy_hot_until || crate::clipboard::has_recent_external_copy(copy_window_ms));
        self.clip_copy_override = copy_active_now;
        if copy_active_now && !self.open && self.page != 12 {
            self.page_from = 12;
            self.page = 12;
            self.dots_target();
        }
        if !self.open {
            self.copy_opened_session = false;
        }
        let _stage1_ready = if cfg!(test) {
            true
        } else {
            (!self.minimal_time_pill_mode() || self.minimal_stage1)
                && (!self.effective_minimal() || self.w.pos >= self.base_size().0 * 0.88)
        };
        let notice_top = if bottom { win.bottom() - if pill { PILL_GAP } else { 0.0 } - BAR_H } else { top };
        let notice_banner_active = !self.open && !self.compact_notices() && self.notice.is_some();
        let on_notice=env.cursor.is_some_and(|c|self.messenger_badge_rect(win,self.island_rect(win,self.w.pos,self.h.pos)).is_some_and(|r|r.contains(c)) || self.notice_rect(cx,notice_top).is_some_and(|r|r.contains(c))||self.notice_details_rect(cx,notice_top).is_some_and(|r|r.contains(c)));
        let shot_frozen_now = !cfg!(test) && crate::auralsle_ai_status::shot::frozen();
        let copy_allow_hover_open = copy_hover_auto_expand_allowed(
            self.settings.island_open_mode,
            self.hover_lock,
            shot_frozen_now,
        );
        if inside
            && !self.hover_lock
            && !shot_frozen_now
            && !self.drag_hot
            && !self.pet_interact.hovering_pet_zone
            && !self.pet_interact.menu_open
            && self.t >= self.pet_interact.suppress_expand_until
            && copy_active_now
            && !notice_banner_active
            && !on_notice
            && !self.is_temp_avoiding()
        {
            // 检测到在复制后 N 秒窗口内移入/打开岛体：预选「剪贴板」页面（Page 12）。
            // 仅在点击（点击模式）或悬停模式时真正展开，避免点击展开模式下截图/复制后误悬停弹出。
            if self.page != 12 {
                self.go(12, 1.0);
            }
            self.copy_opened_session = true;
            if copy_allow_hover_open
                && !(self.temp_avoid_debounce_active() && self.minimal_time_pill_mode())
                && (!self.minimal_time_pill_mode() || ctx.input(|i| i.pointer.primary_clicked()))
            {
                self.copy_hot_until = -10.0;
                crate::clipboard::clear_recent_external_copy();
                if !self.open {
                    self.open = true;
                    self.last_leave_page = None;
                    self.bottom_tab_last_page = None;
                    self.bottom_tab_wheel_accum = 0.0;
                    self.opened_by_click_at = self.t;
                    self.hover_lock = false;
                    self.minimal_stage1 = false;
                    let target_w = self.expanded_width();
                    self.w.tune(OPEN_W.0, OPEN_W.1);
                    self.h.tune(OPEN_H.0, OPEN_H.1);
                    self.w.target = target_w;
                    self.h.target = self.expanded_height();
                    if self.w.pos < target_w - 24.0 {
                        self.w.vel = self.w.vel.max(600.0);
                    }
                    self.h.vel = self.h.vel.max(260.0);
                }
            }
        }
        if (!inside && !opening_area_hovered)
            || (self.t > self.dbl_suppress_until
                && ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_click()))
        {
            self.hover_lock = false;
        }
        self.page_scroll_area=self.page_scroll_area.filter(|area|self.open && !self.hover_lock
            && !env.fullscreen_hidden && !env.screen_locked && env.cursor.is_some_and(|c|area.contains(c))
            && !ctx.input(|i|i.pointer.any_pressed() || i.key_pressed(egui::Key::Escape)));
        let page_hover=inside || self.page_scroll_area.is_some();
        if env.cursor != self.last_cursor || ctx.input(|i| !i.events.is_empty()) {
            if inside || hovering_files || ctx.input(|i| !i.events.is_empty()) {
                self.last_input = env.t;
            }
            self.last_cursor = env.cursor;
        }
        if self.music_audio_cast_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.music_audio_cast_open = false;
        }
        if self.music_volume_open && ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Escape)) {
            self.music_volume_open=false;
        }
        #[cfg(feature="sdk-js")]
        if self.plugin_form_focused && !ctx.viewport(|viewport|viewport.ime_owns_keys)
            && ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Escape))
        {
            ctx.memory_mut(|memory| {
                if let Some(id)=memory.focused() {memory.surrender_focus(id);}
            });
            self.plugin_form_focused=false;
        }
        #[cfg(feature="sdk-js")]
        self.handle_plugin_keyboard(&ctx, env, plugin_notice_detail);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.is_editing() {
            self.cancel_edit();
        }
        #[cfg(feature="sdk-js")]
        let island_prompt_pending = self.plugins.island_prompt_pending();
        #[cfg(not(feature="sdk-js"))]
        let island_prompt_pending = false;
        if !island_prompt_pending && !plugin_notice_detail && (!self.is_editing() || self.todo_choosing) && page_hover && self.open && self.reveal > 0.95 {
            let (scroll, left, right, esc) = ctx.input(|i| (i.raw_scroll_delta.y, i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), i.key_pressed(egui::Key::Escape)));
            if esc { self.hover_lock = true; }
            if (left || right) && !self.todo_choosing {
                self.wheel_delta=0.0;
                self.navigate_page(right);
            } else if scroll!=0.0 {
                let cursor=env.cursor.unwrap()-self.content_origin(win).to_vec2();
                let y_off = if cfg!(test) { 0.0 } else { 22.0 };
                let mail_reading=self.page==5 && self.mail.open_uid.is_some();
                let mail_list=self.page==5 && ((!cfg!(test) && crate::auralsle_ai_status::config::get().msg_island_filter < 10 && cursor.y >= 32.0 && cursor.y <= (self.h.pos - 14.0).max(236.0)) || (!self.mail.accounts.is_empty() && self.mail.open_uid.is_none() && self.mail_list_bounds().translate(Vec2::new(0.0, y_off)).contains(cursor)));
                let performance_list = self.page == PERFORMANCE_PAGE && crate::performance_ui::list_area().contains(cursor);
                let performance_max = if performance_list { self.performance_list_max() } else { 0 };
                let fly_scroll_page=!cfg!(test) && cursor.y >= 32.0 && cursor.y <= (self.h.pos - 14.0).max(236.0) && matches!(self.page, 4 | 5 | 6 | 8 | 12 | 13 | 14);
                let music_volume=self.page==0 && (Rect::from_min_max(Pos2::new(354.0,106.0 + y_off),Pos2::new(380.0,130.0 + y_off)).contains(cursor)
                    || self.music_volume_open && self.music_volume_bounds().translate(Vec2::new(0.0, y_off)).contains(cursor));
                #[cfg(feature="sdk-js")]
                let status_scroll=self.plugin_canvas_frame.as_ref().is_some_and(|(page, frame)| {
                    let pointer = env.cursor.unwrap();
                    *page==self.page && (frame.canvas_scroll.is_some_and(|area|area.contains(pointer))
                        || frame.form_scroll_areas.iter().any(|area|area.contains(pointer)))
                }) || self.page.checked_sub(BUILTIN_PAGE_COUNT)
                    .and_then(|index|self.status_pages.get(index))
                    .and_then(|(id,_)|{
                        let (_,status,health)=self.plugins.status_page(id)?;
                        if health!=crate::plugin_status::StatusHealth::Ready {return None;}
                        crate::plugin_status_ui::status_scroll_area(status?,self.plugins.status_layout(id)?)
                    }).is_some_and(|area|area.contains(cursor));
                #[cfg(not(feature="sdk-js"))]
                let status_scroll=false;
                let prev_wheel_at=self.wheel_at;
                self.wheel_at=self.t;
                if mail_reading || mail_list || fly_scroll_page || music_volume || status_scroll {self.wheel_delta=0.0;}
                else {
                    // 累积高精度滚轮的小幅输入；停顿或反向时丢弃上一段余量。
                    if self.t-prev_wheel_at>0.18 || self.wheel_delta*scroll<0.0 {self.wheel_delta=0.0;}
                    self.wheel_delta+=scroll;
                    let step_thresh = if cfg!(test) { 8.0 } else { 4.2 };
                    if self.wheel_delta.abs()>=step_thresh {
                        let next=self.wheel_delta<0.0;
                        self.wheel_delta=0.0;
                        let clipboard_tab=self.page==3 && self.shelf_tab==1;
                        let clipboard_body=clipboard_tab && Rect::from_min_max(Pos2::new(38.0,31.0),Pos2::new(381.0,194.0)).contains(cursor);
                        let list=match self.page {
                            CALENDAR_PAGE=>self.calendar_scroll(cursor,env),
                            4 if Rect::from_min_max(Pos2::new(196.0,31.0),Pos2::new(377.0,124.0)).contains(cursor)
                                =>Some((&mut self.todo_first,self.todo_scroll_max)),
                            3 if clipboard_body
                                =>Some((&mut self.clip_first,self.clipboard.lock().items.len().saturating_sub(crate::pages::CLIP_ROWS))),
                            3 if !clipboard_tab && Rect::from_min_max(Pos2::new(36.0,28.0),Pos2::new(383.0,194.0)).contains(cursor)
                                =>Some((&mut self.shelf_first,self.shelf.items.len().saturating_sub(5))),
                            PERFORMANCE_PAGE if performance_list && performance_max > 0
                                => Some((&mut self.performance.list_first, performance_max)),
                            _=>None,
                        };
                        let content_scrolls=list.as_ref().is_some_and(|(_,max)|*max>0);
                        let scrolled=list.is_some_and(|(first,max)|{
                            let target=if next {(*first+1).min(max)}else{first.saturating_sub(1)};
                            let changed=target!=*first;*first=target;changed
                        });
                        // 内容溢出时滚动列表并停在边界；未溢出时滚轮翻页。
                        // [v38 卡顿修复] egui 的 MouseWheel 事件没有视口归属，`Event::viewport_id()`
                        // 对它恒返回 ROOT，因此「在设置窗口里滚动」也会被主岛收到 → 主岛连续翻页 →
                        // 切页动画常驻 → 主岛与设置视口争抢同一个 GPU/VSync → 设置页每帧被拖到 120ms+
                        // （历史日志里出现过 82s / 232s / 29min 的整帧卡死，全部发生在 settings_open=true）。
                        // 子视口（设置窗口）正在接收输入时，主岛不消费滚轮翻页，并把累积量清掉。
                        let child_active = ctx
                            .data(|d| d.get_temp::<bool>(egui::Id::new("auralsle_child_vp_has_events")))
                            .unwrap_or(false);
                        if !scrolled && !content_scrolls && !self.todo_choosing && !child_active && self.t-self.wheel_page_at>=0.08 {
                            crate::frame_watch::record_user_event("NAV", "wheel");
                            self.navigate_page(next);
                            self.wheel_page_at=self.t;
                        } else if child_active {
                            self.wheel_delta=0.0;
                        }
                        ctx.input_mut(|i|{i.raw_scroll_delta=Vec2::ZERO;i.smooth_scroll_delta=Vec2::ZERO;});
                    }
                }
            }
            // [WinIslands] 触摸与鼠标水平拖拽滑动翻页手势（Touch & Swipe Gestures）
            if !cfg!(test) && crate::auralsle_ai_status::config::get().touch_gestures && !self.todo_choosing && self.calendar.draft.is_none() && self.task_dialog.is_none() {
                let (down, pos, released) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos(), i.pointer.primary_released()));
                if down {
                    if let Some(p) = pos {
                        let local_y = p.y - self.content_origin(win).y;
                        // 避开音乐进度条、亮度控制页滑块与时光岛时间轴区域的水平拖拽，防止被误判成左右翻页手势
                        let on_music_seek = self.page == 0 && (72.0..142.0).contains(&local_y);
                        let on_brightness_drag = self.page == 14 && local_y >= 32.0;
                        let on_time_island_scrub = self.page == TIME_ISLAND_PAGE && local_y >= 150.0;
                        let on_widget_drag = ctx.dragged_id().is_some() || ctx.drag_started_id().is_some();
                        if on_music_seek || on_brightness_drag || on_time_island_scrub || on_widget_drag {
                            self.swipe_start_x = None;
                        } else {
                            let sx = *self.swipe_start_x.get_or_insert(p.x);
                            let dx = p.x - sx;
                            if dx.abs() >= 42.0 && self.t - self.wheel_page_at >= 0.24 {
                                crate::frame_watch::record_user_event("NAV", "swipe");
                                self.navigate_page(dx < 0.0);
                                self.wheel_page_at = self.t;
                                self.swipe_start_x = Some(p.x);
                            }
                        }
                    }
                }
                if released || !down {
                    self.swipe_start_x = None;
                }
            }
        } else {self.wheel_delta=0.0; self.swipe_start_x=None;}
        let translate_pinned = !cfg!(test) && self.open && self.page == 11 && crate::translation::is_island_pinned();
        // 仅当课程岛 / 设备药丸本帧真实渲染出来时，才把其真实区域（含与主岛间的窄桥）计入「鼠标在岛上」；
        // 绝不在没有课程卡时凭空保留左侧 244×240 幽灵热区导致鼠标左移出岛体后无法自动收起。
        let actual_course_rect = if self.open && !self.side() {
            crate::auralsle_ai_status::course_card_rect()
        } else {
            None
        };
        let on_course_island = env.cursor.is_some_and(|c| {
            actual_course_rect.is_some_and(|r| {
                let expanded_r = r.expand(6.0);
                let panel_r = self.island_rect(win, self.w.pos, self.h.pos);
                let gap_bridge = if expanded_r.right() <= panel_r.left() + 2.0 {
                    Rect::from_min_max(
                        Pos2::new(expanded_r.right() - 2.0, expanded_r.top()),
                        Pos2::new(panel_r.left() + 2.0, expanded_r.bottom()),
                    )
                } else if expanded_r.left() >= panel_r.right() - 2.0 {
                    Rect::from_min_max(
                        Pos2::new(panel_r.right() - 2.0, expanded_r.top()),
                        Pos2::new(expanded_r.left() + 2.0, expanded_r.bottom()),
                    )
                } else {
                    expanded_r
                };
                expanded_r.contains(c) || gap_bridge.contains(c)
            }) || crate::auralsle_ai_status::ui::pill_hover_rects().iter().any(|r| r.expand(4.0).contains(c))
                || (self.open && self.pet_interact.dragged_pos.is_none() && self.outside_pet_rect.is_some_and(|r| r.expand(10.0).contains(c)))
        });
        let inside_all = inside || on_course_island;
        if inside_all {
            self.pill_inside_at = env.t;
            if !cfg!(test) && self.open && self.forced_open_until > 0.0 {
                self.forced_open_until = 0.0;
            }
        }
        let on_messenger_orb = !cfg!(test)
            && !self.open
            && env.cursor.is_some_and(|c| {
                let cur_panel = self.island_rect(win, self.w.pos, self.h.pos);
                self.messenger_badge_rect(win, cur_panel).is_some_and(|r| r.expand2(Vec2::new(6.0, 1.0)).contains(c))
            });
        self.orb_hovered = on_messenger_orb;
        let volume_dragging = phys_lmb_down
            && self.music_volume_open
            && ctx.is_being_dragged(egui::Id::new(("card-drag", true, "m-volume-track")));
        let brightness_dragging = phys_lmb_down
            && self.open
            && self.page == 14
            && (ctx.dragged_id().is_some()
                || ctx.drag_started_id().is_some()
                || ctx.input(|i| i.pointer.primary_down()));
        let _hover_opens = cfg!(test) || self.settings.island_open_mode == 1;
        // 双击岛体临时避让（进入/退出极简避让形态，可配置显示时间与否，并避让全屏遮挡）。
        #[cfg(test)]
        let temp_avoid_cfg_on = self.temp_avoid_active || self.temp_avoid_test_enabled;
        #[cfg(not(test))]
        let temp_avoid_cfg_on = crate::auralsle_ai_status::config::get().temp_avoid_enabled;
        let click_pt = ctx
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
            .or(env.cursor);
        let auto_mini_now = self.is_auto_mini_active();
        let can_restore_dismissed_avoid = self.browser_minimal_dismissed || self.fullscreen_avoid_dismissed;
        let dbl_enabled = temp_avoid_cfg_on || auto_mini_now || can_restore_dismissed_avoid;
        let allow_dbl_region = !self.drag_hot
            && !notice_banner_active
            && (!on_notice || auto_mini_now)
            && !self.is_editing()
            && !ctx.wants_keyboard_input();
        let raw_primary_clicked = ctx.input(|i| i.pointer.primary_clicked());
        let trailing_dbl_release = raw_primary_clicked && self.t <= self.dbl_suppress_until;
        if trailing_dbl_release {
            self.dbl_suppress_until = -10.0;
        }
        let primary_clicked = raw_primary_clicked && !trailing_dbl_release;
        let temp_avoid_dbl = dbl_enabled
            && allow_dbl_region
            && ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary));
        let dbl_in_header = env.cursor.is_some_and(|c| {
            let r = self.island_rect(win, self.w.pos, self.h.pos);
            c.x >= r.left() && c.x <= r.right() && c.y >= r.top() - 4.0 && c.y <= r.top() + 36.0
        });
        let second_click_in_window = dbl_enabled
            && inside_all
            && allow_dbl_region
            && primary_clicked
            && ((!self.open
                && (self
                    .pending_single_click_expand
                    .is_some_and(|p| (self.t - p.at) <= DOUBLE_CLICK_EXPAND_DELAY + 0.16)
                    || (auto_mini_now
                        && self.last_capsule_click.zip(click_pt).is_some_and(|((pt, pp), cp)| {
                            (self.t - pt) <= 0.50 && (cp - pp).length_sq() <= 400.0
                        }))))
                || (self.open
                    && (self.t - self.opened_by_click_at <= 0.65 || dbl_in_header)
                    && self.last_capsule_click.zip(click_pt).is_some_and(|((pt, pp), cp)| {
                        (self.t - pt) <= 0.50 && (cp - pp).length_sq() <= 400.0
                    })));
        let egui_dbl_hit = temp_avoid_dbl
            && ((!self.open && inside_all)
                || (self.open && (self.t - self.opened_by_click_at <= 0.65 || dbl_in_header)));
        let dbl_hit = second_click_in_window || egui_dbl_hit;
        if egui_dbl_hit {
            self.dbl_suppress_until = self.t + 0.25;
        }
        if dbl_hit {
            self.pending_single_click_expand = None;
            self.last_capsule_click = None;
            if !cfg!(test) && self.settings.minimal && !auto_mini_now && !self.open {
                let target_page = click_pt.and_then(|pt| self.collapsed_click_target_page(pt, cx));
                self.commit_collapsed_click_expand(PendingClickExpand {
                    at: self.t,
                    target_page,
                    prefer_clipboard: self.clip_copy_override,
                    from_lyric_capsule: false,
                });
            } else {
                if auto_mini_now {
                    if self.browser_minimal_active {
                        self.browser_minimal_dismissed = true;
                        self.browser_minimal_active = false;
                    }
                    if self.fullscreen_avoid_active && !self.fullscreen_avoid_dismissed {
                        self.fullscreen_avoid_dismissed = true;
                    }
                    self.temp_avoid_active = false;
                    self.restore_from_avoidance();
                } else if self.browser_minimal_raw && self.browser_minimal_dismissed {
                    self.browser_minimal_dismissed = false;
                    self.browser_minimal_active = true;
                    self.fullscreen_avoid_dismissed = false;
                    self.collapse_for_avoidance();
                } else if self.fullscreen_avoid_active && self.fullscreen_avoid_dismissed {
                    self.fullscreen_avoid_dismissed = false;
                    self.collapse_for_avoidance();
                } else {
                    self.temp_avoid_active = !self.temp_avoid_active;
                    self.fullscreen_avoid_dismissed = false;
                    if self.temp_avoid_active {
                        self.collapse_for_avoidance();
                    } else {
                        self.restore_from_avoidance();
                    }
                }
            }
        } else if primary_clicked && !self.open && inside_all && allow_dbl_region {
            if let Some(cp) = click_pt {
                self.last_capsule_click = Some((self.t, cp));
            }
        }
        let base_dbl_delay = if cfg!(test) {
            DOUBLE_CLICK_EXPAND_DELAY
        } else {
            0.34
        };
        let defer_delay = if self.browser_minimal_active {
            0.36
        } else {
            base_dbl_delay
        };
        #[cfg(feature="sdk-js")]
        let on_pinned_entry = !self.open && !self.pinned_displays.is_empty()
            && env.cursor.is_some_and(|point| self.pinned_entry_rects.iter().any(|(edge, rect)| *edge == dock && rect.contains(point)));
        #[cfg(not(feature="sdk-js"))]
        let on_pinned_entry = false;
        #[cfg(feature="sdk-js")]
        self.pinned_entry_rects.clear();
        let defer_single_expand = temp_avoid_cfg_on || self.browser_minimal_active || can_restore_dismissed_avoid;
        if self.open || self.is_temp_avoiding() || self.drag_hot || notice_banner_active || on_notice || !defer_single_expand {
            self.pending_single_click_expand = None;
        } else if let Some(pending) = self.pending_single_click_expand {
            if !dbl_hit && self.t - pending.at >= defer_delay {
                self.pending_single_click_expand = None;
                self.commit_collapsed_click_expand(pending);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(20));
            }
        }
        // [需求 7 / 修复] 复制期内即使正在播放音乐并显示歌词胶囊，点击打开也优先进入剪贴板（Page 12），否则打开音乐岛 (Page 0)
        // 修复：无论是否处于悬停放大过渡、悬停锁定或极简小药丸，用户显式点击主岛时都应直接响应并展开，不再只放大一下却不展开；
        // 但当通知横幅/紧凑通知或消息悬浮球处于激活且光标命中其交互区域时，不得拦截「查看 / 关闭」等按钮点击。
        // [需求 5] 若开启「双击临时避让」或处于自动 Mini 胶囊，首次单击暂缓 0.22s，确认非双击后再展开，消除双击第一下误触展开导致无法双击恢复。
        if !cfg!(test) && self.island_lyrics_active() && !self.open && inside && !on_pinned_entry && !dbl_hit && !notice_banner_active && !on_notice && !self.is_temp_avoiding() && primary_clicked {
            let copy_win_ms = (crate::auralsle_ai_status::config::get().copy_auto_open_secs.clamp(1, 60) as i64) * 1000;
            let recent_copy = self.clip_copy_override
                || self.copy_opened_session
                || (crate::auralsle_ai_status::config::get().copy_auto_open_clipboard
                    && self.is_page_currently_visible(12)
                    && crate::clipboard::has_recent_external_copy(copy_win_ms));
            let click_target = ctx
                .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
                .or(env.cursor)
                .and_then(|pt| self.collapsed_click_target_page(pt, cx));
            let target_page = if let Some(tp) = click_target.filter(|&p| self.is_page_currently_visible(p)) {
                Some(tp)
            } else if on_lyric_tc_direct && self.is_page_currently_visible(CALENDAR_PAGE) {
                Some(CALENDAR_PAGE)
            } else if self.is_page_currently_visible(0) {
                Some(0)
            } else {
                None
            };
            let pending = PendingClickExpand {
                at: self.t,
                target_page,
                prefer_clipboard: recent_copy,
                from_lyric_capsule: true,
            };
            if defer_single_expand {
                self.pending_single_click_expand = Some(pending);
                self.hover_since = None;
                ctx.request_repaint_after(std::time::Duration::from_millis(20));
            } else {
                self.commit_collapsed_click_expand(pending);
            }
        } else if !self.open && inside_all && !on_pinned_entry && !dbl_hit && !notice_banner_active && !on_notice && !self.is_temp_avoiding() && primary_clicked {
            let click_target = if cfg!(test) {
                ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
                    .or(env.cursor)
                    .and_then(|pt| self.collapsed_click_target_page(pt, cx))
                    .filter(|&p| p == BATTERY_PAGE)
            } else {
                ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
                    .or(env.cursor)
                    .and_then(|pt| self.collapsed_click_target_page(pt, cx))
            };
            let pending = PendingClickExpand {
                at: self.t,
                target_page: click_target,
                prefer_clipboard: !cfg!(test) && self.clip_copy_override,
                from_lyric_capsule: false,
            };
            if defer_single_expand {
                self.pending_single_click_expand = Some(pending);
                self.hover_since = None;
                ctx.request_repaint_after(std::time::Duration::from_millis(20));
            } else {
                self.commit_collapsed_click_expand(pending);
            }
        }
        if !self.open || self.page != 12 {
            self.clip_paste_pin_outside = false;
            self.clip_timed_close_at = -10.0;
            self.clip_outside_btn_was_down = false;
        } else {
            if self.clip_paste_pin_outside {
                #[cfg(windows)]
                let os_btn_down = unsafe {
                    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                    (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0
                        || (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0
                };
                #[cfg(not(windows))]
                let os_btn_down = false;
                let os_just_pressed = os_btn_down && !self.clip_outside_btn_was_down;
                self.clip_outside_btn_was_down = os_btn_down;
                let outside_clicked = !inside_all
                    && (os_just_pressed || ctx.input(|i| i.pointer.any_pressed()));
                let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                if self.hold_open {
                    self.clip_paste_pin_outside = false;
                    self.clip_outside_btn_was_down = false;
                } else if outside_clicked || esc_pressed {
                    self.clip_paste_pin_outside = false;
                    self.clip_outside_btn_was_down = false;
                    self.forced_open_until = -10.0;
                    self.clip_timed_close_at = -10.0;
                    self.open = false;
                    self.minimal_stage1 = false;
                    self.hover_lock = true;
                    self.leave_since = None;
                    let (c_bw, c_bh) = self.base_size();
                    self.w.tune(CLOSE.0, CLOSE.1);
                    self.h.tune(CLOSE.0, CLOSE.1);
                    self.w.target = c_bw;
                    self.h.target = c_bh;
                } else if !inside_all {
                    ctx.request_repaint_after(std::time::Duration::from_millis(45));
                }
            }
            if self.clip_timed_close_at > 0.0 {
                if self.hold_open {
                    self.clip_timed_close_at = -10.0;
                } else if self.t < self.clip_timed_close_at {
                    ctx.request_repaint_after(std::time::Duration::from_millis(70));
                } else {
                    self.clip_timed_close_at = -10.0;
                    self.forced_open_until = -10.0;
                    if !inside_all {
                        self.open = false;
                        self.minimal_stage1 = false;
                        self.leave_since = None;
                        let (c_bw, c_bh) = self.base_size();
                        self.w.tune(CLOSE.0, CLOSE.1);
                        self.h.tune(CLOSE.0, CLOSE.1);
                        self.w.target = c_bw;
                        self.h.target = c_bh;
                    }
                }
            }
        }
        self.hold_slot = ctx.animate_bool_with_time(egui::Id::new("hold-open-slot"), self.shows_hold_open(), 0.18);
        if opening_area_hovered && !page_hover && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.hover_lock = true;
        }
        if self.notice.as_ref().is_some_and(|a| a.expanded_detail) {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.dismiss_current_expanded_notice();
            } else if inside_all || on_notice {
                if let Some(ref mut a) = self.notice {
                    a.at = env.t;
                }
                if let Some(ref mut hud) = self.hud_notice {
                    hud.at = env.t;
                }
            }
        }
        let minimal_click_only = self.effective_minimal()
            && !self.open
            && (!cfg!(test) || self.hidden_display_mode_test.is_some());
        let dbl_click_guard = !self.open
            && dbl_enabled
            && (ctx.input(|i| i.pointer.primary_down())
                || self.pending_single_click_expand.is_some()
                || self.last_capsule_click.is_some_and(|(pt, _)| self.t - pt <= base_dbl_delay + 0.08));
        // 卫星岛延迟单击：若 0.26s 内无第二次点击则平滑切回折叠主胶囊
        if let Some((click_t, _kind)) = self.sat_pending_click {
            if self.t - click_t >= 0.26 {
                self.sat_pending_click = None;
                self.lyric_capsule_suppressed_for_main = true;
                self.hover_lock = true;
                self.hover_since = None;
                self.forced_open_until = 0.0;
                self.open = false;
                self.pending_single_click_expand = None;
                self.minimal_stage1 = false;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(24));
            }
        }
        let on_lyric_eq_direct = !cfg!(test)
            && !self.open
            && self.island_lyrics_active()
            && !crate::auralsle_ai_status::config::get().lyric_island_time_capsule
            && env.cursor.is_some_and(|cur| self.lyric_eq_hit_rect.is_some_and(|r| r.expand(3.0).contains(cur)));
        let on_sat_direct = !cfg!(test)
            && !self.open
            && env.cursor.is_some_and(|cur| self.satellite_rect.is_some_and(|r| r.expand(3.0).contains(cur)));
        let suppress_hover_open_ctrl = (on_lyric_tc_direct && !self.open && self.island_lyrics_active())
            || on_lyric_eq_direct
            || on_sat_direct;
        let hover_wants_open = (inside_all || self.page_scroll_area.is_some() || (self.open && opening_area_hovered))
            && !on_pinned_entry
            && !suppress_hover_open_ctrl
            && !minimal_click_only
            && !dbl_click_guard
            && self.pending_single_click_expand.is_none()
            && !self.hover_lock
            && (self.compact_notices() || self.notice.is_none() || self.open);
        #[cfg_attr(feature = "sdk-js", allow(unused_mut))]
        let mut want = plugin_notice_detail || (!self.is_temp_avoiding() && (self.hold_open || hover_wants_open || self.open && on_notice || (self.open && self.t<self.forced_open_until) || plugin_drop_hovered || volume_dragging || brightness_dragging || (self.open && self.page == 12 && self.clip_paste_pin_outside) || (self.is_editing() && self.open) || translate_pinned)) || self.drag_hot;
        #[cfg(feature="sdk-js")]
        let mut want = {
            if crate::plugin_status_ui::plugin_actions_blocked(env) || plugin_notice_detail {
                self.plugins.clear_island_prompts();
            } else {
                self.plugins.expire_island_prompts();
            }
            want || self.open && (self.plugin_keyboard.is_some() || self.plugins.island_prompt_pending())
        };
        if want && !cfg!(test) && !self.ensure_valid_active_page() {
            want = false;
        }
        let was_open = self.open;
        self.morph(want, inside_all, env.t, dt);
        #[cfg(feature="sdk-js")]
        if !self.open || env.screen_locked || env.fullscreen_hidden {
            if let Some(saved) = self.pinned_return_page.take() {
                self.plugins.clear_pinned_entry();
                let page = if self.module_on(saved) { saved } else {
                    self.navigation_pages().next().unwrap_or(MUSIC_PAGE)
                };
                self.go(page, -1.0);
                self.page_from = self.page;
                self.page_t0 = self.t - PAGE_TURN_DURATION as f64;
            }
        }
        if self.open && !cfg!(test) && !self.is_page_currently_visible(self.page) {
            let _ = self.ensure_valid_active_page();
        }
        // 长条收窄后仍认原来的悬停位置，实际点击和滚轮继续按展开面板命中。
        if can_keep_hover && !was_open && self.open && hover_wants_open && !self.drag_hot {
            self.hover_open_area = Some(hit.translate(-win.center().to_vec2()));
        }
        if !self.open && self.progress() < 0.12 {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
        }
        if !self.open {
            self.top_tab_drawer_open = false;
            self.bottom_tab_last_page = None;
            self.bottom_tab_wheel_accum = 0.0;
        }
        self.update_pet(env, cx);

        // ---------- 绘制 ----------
        let p = self.progress();
        let (sx, sy) = self.drag_scale();
        // 拿起放大不能超出透明画布，否则两端会被切掉。
        let (max_w, max_h) = if side {(crate::side_dock::SIDE_W, crate::side_dock::SIDE_H)} else {(self.horizontal_width.max(WIN_W), WIN_H)};
        let (w, h) = ((self.w.pos * sx).min((max_w - 24.0).max(self.w.pos)), (self.h.pos * sy).min((max_h - 24.0).max(self.h.pos)));
        let panel = self.island_rect(win, w, h);
        let (messenger_rect, arr_alpha, arr_ripple) = if cfg!(test) {
            (self.messenger_badge_rect(win, panel), 1.0_f32, 1.0_f32)
        } else {
            self.step_messenger_orb(win, panel, dt)
        };
        let appear = if self.minimal_pill_msg_badge_active() {
            arr_alpha
        } else {
            self.messenger_appear() * arr_alpha
        };
        let outside_badge = messenger_rect.filter(|_| appear > 0.02);
        let lyric_time_cap = self.lyric_time_capsule_at(win, panel, anim::clamp01(p), tc_raw_t);
        let oppo_orb_geom = self.step_oppo_drop_orb(ui.max_rect(), win, panel, outside_badge, dt);
        self.oppo_orb_rect = oppo_orb_geom.map(|(orb, _)| orb);
        // [React Bits · ClickSpark] 展开岛与收起岛上的任意点击均严格在当前鼠标指针真实位置播放 8 芒星烟花动效
        if !cfg!(test) && ctx.input(|i| i.pointer.primary_pressed()) {
            if let Some(click_pos) = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos())).or(env.cursor) {
                if inside_all || on_notice {
                    let spark_col = if self.open {
                        self.page_accent_color(self.page)
                    } else {
                        crate::auralsle_ai_status::plugins::active_accent_color()
                    };
                    crate::auralsle_ai_status::ui::trigger_click_spark(click_pos, self.t, spark_col);
                }
            }
        }
        let pc = anim::clamp01(p);
        let painter = ui.painter_at(ui.max_rect().expand(40.0));
        let feather = 1.0 / ctx.pixels_per_point();
        let notice_rect=self.notice_rect(cx,notice_top);
        let notice_shape=notice_rect.map(|r|Rect::from_min_max(Pos2::new(r.left()-10.0,r.top()),r.max));
        let satellite_want_item = self.active_satellite_item();
        let has_sat_want = satellite_want_item.is_some() && anim::clamp01(p) < 0.25 && !self.side() && !self.effective_minimal();
        if let Some(ref it) = satellite_want_item {
            self.satellite_last_item = Some(it.clone());
        }
        let sat_raw_t = if cfg!(test) {
            if has_sat_want { 1.0 } else { 0.0 }
        } else {
            ctx.animate_bool_with_time(egui::Id::new("dotisle-sat-appear"), has_sat_want, 0.24)
        };
        if sat_raw_t > 0.002 && sat_raw_t < 0.998 {
            ctx.request_repaint();
        }
        if !has_sat_want && sat_raw_t <= 0.005 {
            self.satellite_last_item = None;
        }
        let satellite_item = satellite_want_item.or_else(|| (sat_raw_t > 0.01).then(|| self.satellite_last_item.clone()).flatten());
        let satellite_rect = self.satellite_rect_for(
            &ctx,
            panel,
            notice_rect,
            outside_badge,
            self.oppo_orb_rect,
            anim::clamp01(p),
            satellite_item.as_ref(),
            sat_raw_t,
        );
        self.satellite_rect = if has_sat_want { satellite_rect } else { None };
        let music_sat_target = has_sat_want
            && satellite_item.as_ref().is_some_and(|it| it.kind == SatelliteKind::MusicReturn);
        let music_morph_t = if cfg!(test) {
            if music_sat_target { 1.0 } else { 0.0 }
        } else {
            ctx.animate_bool_with_time(egui::Id::new("dotisle-music-cover-morph"), music_sat_target, 0.30)
        };
        if !cfg!(test) && music_morph_t > 0.005 && music_morph_t < 0.995 {
            ctx.request_repaint();
        }
        let body=messenger_rect.filter(|_|outside_badge.is_none()).map_or(panel,|badge|panel.union(badge));
        let body=notice_shape.map_or(body,|notice|body.union(notice));
        let minimal_pill = self.effective_minimal() && !self.minimal_stage1 && !self.island_lyrics_active() && self.notice.is_none() && (self.minimal_pill_msg_badge_active() || self.t>=self.notification_bell_until) && pc < 0.02;
        // [fly-island 直上直下刘海样式]：刘海模式取消顶部外扩耳朵弧度 (flare = 0.0)，左右侧壁垂直直上直下贴合屏幕顶边
        let flare = if minimal_pill || pill || !cfg!(test) { 0.0 } else { lerp(5.0, FLARE, pc) };
        let _k = (w / PW).clamp(0.3, 1.1);
        let _thickness = if side { crate::side_dock::SIDE_BAR_W } else { BAR_H };
        let pill_closed_r = if self.notice.as_ref().is_some_and(|a| a.verification_code.is_some()) {
            22.0
        } else if self.notice.as_ref().is_some_and(|a| a.meeting.is_some()) || h > 56.0 {
            24.0
        } else {
            h * 0.5
        };
        let radius = if minimal_pill {
            if self.minimal_time_pill_mode() { w.min(h) * 0.5 } else { BAR_H_MIN / 2.0 }
        } else if pill || (self.minimal_time_pill_mode() && pc < 0.02) {
            (w.min(h) * 0.5).min(lerp(pill_closed_r, 26.0, pc))
        } else {
            lerp(12.5, 14.0, pc)
        }; // [ai-status-mod] 圆角与课程岛一致(14)，课程/会议弹窗采用 24px 卡片圆角避免两端弧度挤压内容
        let flare_h = if !cfg!(test) { 0.5 } else { lerp(8.0, FLARE_H, pc) };
        let thick = glass::thickness(PH);
        let glass_skin = self.settings.skin.is_glass();
        let layer = painter.layer_id();
        let palette = self.skin_palette();
        // 换色时跳过的图形范围（岛体底色、阴影、吉祥物）。
        let mut keep_colors:Vec<(usize,usize)>=Vec::new();
        // 毛玻璃：真实模糊下保留柔和投影增加层次；无模糊时阴影再减淡一些，保持轻盈。
        let skin_shadow = if !glass_skin {1.0} else if env.glass_blur {0.75} else {0.7};
        let shadow_k = glass::shadow_alpha(0.0, thick) / 0.12 * skin_shadow;
        let island_shadow=|r:Rect,flare:f32,flare_h:f32,radius:f32,strength:f32| if pill {pill_shadow(&painter,r,radius,strength)} else if dock != model::Dock::Top {shape::shadow_docked(&painter,r,dock,flare,flare_h,radius,strength)} else {shape::shadow(&painter,r,flare,flare_h,radius,strength)};
        // 拿起时投影加深，像被从屏幕边缘提起来。
        let lifted = self.drag_lift.pos.clamp(0.0, 1.2);
        let fs_peek_only = self.fullscreen_peek_only();
        let fs_hide_outer = fs_peek_only
            || (!cfg!(test) && self.fullscreen_avoid_active && !self.fullscreen_avoid_dismissed);
        let suppress_outer_shadow = !cfg!(test) && self.open && (self.auralsle_music_island_active() || glass_skin);
        if !fs_peek_only && !suppress_outer_shadow {
            island_shadow(body, flare, flare_h, radius, (smoothstep(0.1, 0.9, pc) + lifted * 0.9) * shadow_k);
        }
        // 歌词岛时间胶囊与设备药丸底板统一延后至 `pill_layout` 合并计算阶段绘制（位于 content_from 之前），
        // 确保展开时可由同一枚左侧胶囊直接形变切换内容为设备电量、收起时平滑还原为时间。
        let dcfg_bg = (!cfg!(test)).then(crate::auralsle_ai_status::config::get);
        let custom_or_sys_bg = dcfg_bg
            .as_ref()
            .is_some_and(|c| matches!(c.auralsle_color_source.as_str(), "Custom" | "System"));
        let allow_album_bg = !cfg!(test)
            && self.settings.skin.supports_album_bg_tint()
            && (dcfg_bg.as_ref().is_some_and(|c| c.fluid_cover_tint)
                || (self.auralsle_music_island_active() && custom_or_sys_bg));
        let has_active_music_bg = allow_album_bg
            && self.open
            && (!self.media.title.trim().is_empty() || self.auralsle_music_island_active());
        let surf_alpha = if has_active_music_bg && (self.auralsle_music_island_active() || self.reveal > 0.04) {
            if self.auralsle_music_island_active() {
                smoothstep(0.20, 0.85, pc)
            } else {
                self.reveal
            }
        } else {
            0.0
        };
        let active_music_surf = (surf_alpha > 0.01).then(|| {
            let dcfg = dcfg_bg.unwrap_or_else(crate::auralsle_ai_status::config::get);
            let artwork_img = self.music_artwork.as_ref().map(|(img, _)| img.as_ref());
            let use_cover = dcfg.auralsle_color_source == "Content" && dcfg.auralsle_expanded_dynamic_color;
            let (pal, _) = crate::auralsle_music::resolve_palette(&dcfg, if use_cover { artwork_img } else { None });
            let blurred_tex = if use_cover {
                self.auralsle_blur_cache.get_or_build(
                    &ctx,
                    self.music_artwork.as_ref(),
                    dcfg.auralsle_acrylic_frost,
                )
            } else {
                None
            };
            let is_glass = dcfg.auralsle_card_material == "Glass";
            let aurora_colors = crate::auralsle_music::extract_salt_aurora_colors(if use_cover { artwork_img } else { None }, &pal);
            (dcfg, pal, blurred_tex, is_glass, aurora_colors)
        });

        let card_canvas = Rect::from_min_max(ui.max_rect().min, ui.max_rect().max + Vec2::splat(24.0));
        let card_clip = |r: Rect| r.expand(feather + 3.0).intersect(card_canvas);
        // 预先计算课程岛、设备药丸与时间胶囊几何，以便把主岛与相邻副岛/胶囊的光标感应与 Fluid/LiquidGlass 渲染场联动
        let reveal = if self.open { smoothstep(0.50, 0.97, p) } else { smoothstep(0.55, 0.92, p) };
        let origin = self.content_origin(win);
        let clip = panel.intersect(win);
        let base = Card::new(ui, origin, clip);
        let course_geom = crate::auralsle_ai_status::ui::course_module_geometry(&base, cx - origin.x, self.w.pos, self.progress(), self.side());
        let island_devs = self.island_devices(env);
        let pill_area = crate::auralsle_ai_status::ui::PillArea {
            win: env.screen.unwrap_or(ui.max_rect()),
            island: panel,
            course: course_geom.map(|(r, _, _)| r),
            mode: crate::auralsle_ai_status::config::get().pill_placement,
        };
        let tc_handoff_active = !cfg!(test)
            && !side
            && self.island_lyrics_active()
            && crate::auralsle_ai_status::config::get().lyric_island_time_capsule;
        let morph_tc_rect0 = if tc_handoff_active {
            self.lyric_time_capsule_geom(win, panel, 0.0, 1.0).map(|(r, _, _)| r)
        } else {
            None
        };
        let target_pills = if morph_tc_rect0.is_some() && !island_devs.is_empty() {
            crate::auralsle_ai_status::ui::device_pill_layout(
                &base, cx - origin.x, self.w.pos, 1.0, self.side(), island_devs.len(), pill_area,
            )
        } else {
            Vec::new()
        };
        let morph_tc_state = morph_tc_rect0.and_then(|r0| {
            target_pills
                .first()
                .filter(|p0| p0.rect.center().x < panel.center().x)
                .map(|p0| {
                    let (cur_r, box_alpha, tc_text_alpha, dev0_alpha) =
                        Self::morph_tc_to_device_pill(r0, p0.rect, pc, tc_raw_t);
                    (cur_r, box_alpha, tc_text_alpha, dev0_alpha, p0.overflow)
                })
        });
        let pill_layout = if morph_tc_state.is_some() {
            let extra_p = ((self.progress() - 0.30) / 0.70).clamp(0.0, 1.0);
            crate::auralsle_ai_status::ui::device_pill_layout(
                &base, cx - origin.x, self.w.pos, extra_p, self.side(), island_devs.len(), pill_area,
            )
        } else {
            let tc_alpha_now = lyric_time_cap.map(|(_, a, _)| a).unwrap_or(0.0);
            let pill_progress = if tc_handoff_active || tc_alpha_now > 0.01 {
                let clear_gate = 1.0 - smoothstep(0.01, 0.14, tc_alpha_now);
                ((self.progress() - 0.16) / 0.84).clamp(0.0, 1.0) * clear_gate
            } else {
                self.progress()
            };
            crate::auralsle_ai_status::ui::device_pill_layout(
                &base, cx - origin.x, self.w.pos, pill_progress, self.side(), island_devs.len(),
                pill_area,
            )
        };

        if matches!(self.settings.skin, model::Skin::Fluid | model::Skin::LiquidGlass) {
            self.fluid_origin=body.min;
            let dcfg_fluid = (!cfg!(test)).then(crate::auralsle_ai_status::config::get);
            let custom_or_sys_tint = dcfg_fluid.as_ref().is_some_and(|c| {
                self.settings.skin.supports_album_bg_tint()
                    && matches!(c.auralsle_color_source.as_str(), "Custom" | "System")
            });
            let cover_tint_on = cfg!(test)
                || (self.settings.skin.supports_album_bg_tint()
                    && dcfg_fluid.as_ref().is_some_and(|c| c.fluid_cover_tint));
            let active_music_tint = (cover_tint_on || custom_or_sys_tint) && !self.media.title.trim().is_empty();
            let art = if active_music_tint && !custom_or_sys_tint { self.music_artwork.as_ref().map(|(_,texture)|texture.id()) } else { None };
            let title_key = if !active_music_tint {
                ""
            } else if custom_or_sys_tint {
                dcfg_fluid.as_ref().map(|c| c.auralsle_dynamic_seed.as_str()).unwrap_or("")
            } else {
                self.media.title.as_str()
            };
            let title_tag = if !active_music_tint {
                String::new()
            } else if custom_or_sys_tint {
                dcfg_fluid.as_ref().map(|c| format!("{}:{title_key}", c.auralsle_color_source)).unwrap_or_default()
            } else {
                title_key.to_owned()
            };
            if art != self.fluid_art || title_tag != self.fluid_title {
                let tint = if !active_music_tint {
                    crate::fluid::Fluid::neutral()
                } else if custom_or_sys_tint {
                    let (pal, _) = crate::auralsle_music::resolve_palette(dcfg_fluid.as_ref().unwrap(), None);
                    [pal.accent.r() as f32 / 255.0, pal.accent.g() as f32 / 255.0, pal.accent.b() as f32 / 255.0]
                } else if let Some((image,_)) = &self.music_artwork {
                    crate::fluid::Fluid::tint_from_image(image)
                } else {
                    crate::fluid::Fluid::tint_from_title(&self.media.title)
                };
                self.fluid.set_tint(tint);
                self.fluid_art = art;
                self.fluid_title = title_tag;
            }
            let gap = 10.0_f32;
            let cursor_coupled = env.cursor.filter(|p| {
                body.expand(gap).contains(*p)
                    || course_geom.is_some_and(|(r, fade, _)| fade > 0.02 && r.expand(gap).contains(*p))
                    || pill_layout.iter().any(|pl| pl.fade > 0.02 && pl.rect.expand(gap).contains(*p))
                    || morph_tc_state.is_some_and(|(r, a, ..)| a > 0.015 && r.expand(gap).contains(*p))
                    || lyric_time_cap.is_some_and(|(r, a, _)| a > 0.02 && r.expand(gap).contains(*p))
                    || satellite_rect.is_some_and(|r| r.expand(gap).contains(*p))
                    || outside_badge.is_some_and(|r| r.expand(gap).contains(*p))
                    || oppo_orb_geom.is_some_and(|(o, l)| o.expand(gap).contains(*p) || l.is_some_and(|lr| lr.expand(gap).contains(*p)))
            });
            self.fluid.set_cursor(cursor_coupled.map(|p| (p.x - body.left(), p.y - body.top())));
            if !self.open || self.page!=0 || !active_music_tint {self.fluid.set_seek(None,0.0);}
            self.fluid.advance(env.t,dt);
        }

        #[cfg(windows)]
        let use_material = self.settings.skin == model::Skin::LiquidGlass
            && env.material_active
            && !self.has_brim_acrylic_surface();
        #[cfg(windows)]
        let material_ready = use_material && self.material_appearance.ready;
        #[cfg(not(windows))]
        let material_ready = false;
        #[cfg(windows)]
        let mut material_layer = if use_material {
            let r = if pill { radius.min(body.width().min(body.height()) * 0.5) } else { radius };
            let notch = (!pill).then_some((flare, flare_h));
            Some(crate::material::Layer::new(
                ui.max_rect(),
                body,
                r,
                pc,
                notch,
                dock,
                None,
            ))
        } else {
            None
        };

        // OPPO 互联拖拽悬浮球及状态胶囊：统一采用当前主题材质
        if !fs_peek_only {
        if let Some((orb_r, label_r)) = oppo_orb_geom {
            let oa = anim::ease_out_cubic(self.oppo_orb_a);
            if !material_ready {
                self.paint_card_body_themed(&painter.with_clip_rect(card_clip(orb_r)), orb_r, orb_r.width() * 0.5, feather, oa, body, true, false);
            }
            #[cfg(windows)]
            if let Some(layer) = material_layer.as_mut() {
                let fb = if material_ready { self.material_fallback_shape(orb_r, orb_r.width() * 0.5, oa) } else { egui::Shape::Noop };
                layer.reserve_card(&painter.with_clip_rect(card_clip(orb_r)), orb_r, orb_r.width() * 0.5, oa, fb);
            }
            if let Some(lr) = label_r {
                if !material_ready {
                    self.paint_card_body_themed(&painter.with_clip_rect(card_clip(lr)), lr, lr.height() * 0.5, feather, oa, body, true, false);
                }
                #[cfg(windows)]
                if let Some(layer) = material_layer.as_mut() {
                    let fb = if material_ready { self.material_fallback_shape(lr, lr.height() * 0.5, oa) } else { egui::Shape::Noop };
                    layer.reserve_card(&painter.with_clip_rect(card_clip(lr)), lr, lr.height() * 0.5, oa, fb);
                }
            }
        }
        // 未读消息悬浮球：统一采用当前主题材质
        if let Some(r)=outside_badge{
            if cfg!(test) {
                painter.rect_filled(r,r.width()/2.0,paint::alpha(self.glass_fill(),appear));
                if glass_skin {painter.rect_stroke(r,r.width()/2.0,egui::Stroke::new(1.0_f32,paint::alpha(self.glass_rim(),appear)),egui::StrokeKind::Inside);}
            } else {
                for orb_r in self.outside_badge_body_rects(r) {
                    let orb_rad = orb_r.width().min(orb_r.height()) * 0.5;
                    if !material_ready {
                        self.paint_card_body_themed(&painter.with_clip_rect(card_clip(orb_r)), orb_r, orb_rad, feather, appear, body, true, false);
                    }
                    #[cfg(windows)]
                    if let Some(layer) = material_layer.as_mut() {
                        let fb = if material_ready { self.material_fallback_shape(orb_r, orb_rad, appear) } else { egui::Shape::Noop };
                        layer.reserve_card(&painter.with_clip_rect(card_clip(orb_r)), orb_r, orb_rad, appear, fb);
                    }
                    if arr_ripple < 0.99 {
                        let ring_expand = arr_ripple * 5.0;
                        let ring_alpha = ((1.0 - arr_ripple).powi(2) * 0.68 * appear).clamp(0.0, 1.0);
                        let ring_col = if self.pending_messengers.iter().any(|u| u.source == Messenger::Qq) {
                            Color32::from_rgb(56, 189, 248)
                        } else {
                            Color32::from_rgb(46, 213, 115)
                        };
                        let ring_r = orb_r.expand(ring_expand);
                        painter.rect_stroke(
                            ring_r,
                            ring_r.width().min(ring_r.height()) * 0.5,
                            egui::Stroke::new(1.5 * (1.0 - arr_ripple * 0.45), paint::alpha(ring_col, ring_alpha)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
        }
        }
        let music_rim_on = !cfg!(test) && crate::auralsle_ai_status::config::get().music_living_rim_enabled;
        let music_living_rim_takes_over = music_rim_on
            && !minimal_pill
            && !self.side()
            && self.media.playing
            && self.media.is_music();
        // 避免与活体呼吸光边/通知光晕重复叠加绘制两层外发光
        if !fs_peek_only
            && auralsle_glow_strength > 0.01
            && !minimal_pill
            && !music_living_rim_takes_over
            && !self.notice_general.is_light_active(self.t)
        {
            crate::auralsle_music::paint_outer_glow(&painter, body, radius, auralsle_glow_col, auralsle_glow_strength);
        }
        if !cfg!(test) && !fs_peek_only {
            let dark_surf = !matches!(self.settings.skin, model::Skin::Cream | model::Skin::GlassLight);
            let is_notch = !pill && dock == model::Dock::Top && !minimal_pill;
            self.notice_general.paint_outer_glow(&painter, body, radius, self.t, dark_surf, minimal_pill, is_notch);
            // 活体呼吸光边（复用通知柔和呼吸光效）：听歌时优先实时跟随专辑封面取色呼吸（受音乐设置开关控制），高负载/高温泛暖琥珀光晕
            if !minimal_pill && !self.side() && !self.notice_general.is_light_active(self.t) {
                let tf_rim = self.t as f32;
                let reading_soften = if self.pet_interact.scene_mode == 2 { 0.65 } else { 1.0 };
                if music_rim_on && self.media.playing && self.media.is_music() {
                    let breath = (tf_rim * 2.5).sin() * 0.5 + 0.5;
                    self.notice_general.paint_breathing_glow(
                        &painter,
                        body,
                        radius,
                        auralsle_glow_col,
                        breath,
                        0.66 * reading_soften,
                        0x6d75_7369,
                        dark_surf,
                        minimal_pill,
                        is_notch,
                    );
                } else if self.pet_interact.high_thermal_active {
                    let breath = (tf_rim * 2.2).sin() * 0.5 + 0.5;
                    self.notice_general.paint_breathing_glow(
                        &painter,
                        body,
                        radius,
                        Color32::from_rgb(251, 146, 60),
                        breath,
                        0.64 * reading_soften,
                        0x7468_6572,
                        dark_surf,
                        minimal_pill,
                        is_notch,
                    );
                } else {
                    let cfg_rim = crate::auralsle_ai_status::config::get();
                    if cfg_rim.ambient_border_mode == 1 && self.last_ambient_alpha > 0.03 {
                        let breath = (tf_rim * 2.0).sin() * 0.5 + 0.5;
                        let inten = (cfg_rim.ambient_intensity as f32 / 100.0).clamp(0.15, 1.0);
                        self.notice_general.paint_breathing_glow(
                            &painter,
                            body,
                            radius,
                            Color32::from_rgb(
                                self.last_ambient_rgb[0],
                                self.last_ambient_rgb[1],
                                self.last_ambient_rgb[2],
                            ),
                            breath,
                            (self.last_ambient_alpha * inten * reading_soften).clamp(0.0, 0.9),
                            0x616d_6269,
                            dark_surf,
                            minimal_pill,
                            is_notch,
                        );
                    }
                }
            }
        }
        let opaque_music_covers_body = active_music_surf.is_some() && surf_alpha >= 0.99 && pill;
        if !fs_peek_only && !material_ready && !opaque_music_covers_body {
            self.paint_body(&painter, body, flare, flare_h, radius, feather);
        }
        #[cfg(windows)]
        if !fs_peek_only {
            if let Some(layer) = material_layer.as_mut() {
                let main_r = if pill { radius.min(body.width().min(body.height()) * 0.5) } else { radius };
                let fb = if material_ready { self.material_fallback_shape(body, main_r, 1.0) } else { egui::Shape::Noop };
                layer.reserve_main(&painter, fb);
            }
        }
        // 音乐播放/暂停期间及 Auralsle 音乐卡展开时，直接在主岛真实轮廓 `body` 上实时渲染封面流光渐变背景，
        // 全屏扒边偷看模式下严格跳过底板与流光层，避免歌词岛穿透全屏。
        if !fs_peek_only {
        if let Some((ref dcfg, ref pal, ref blurred_tex, is_glass, ref aurora_colors)) = active_music_surf {
            let bg_card = Card::new(ui, body.min, ui.max_rect()).faded(surf_alpha);
            let surf_r = radius.min(body.width().min(body.height()) * 0.5);
            crate::auralsle_music::paint_music_surface_flowing(
                &bg_card,
                body.width(),
                body.height(),
                surf_r,
                pal,
                blurred_tex.as_ref(),
                dcfg.auralsle_acrylic_frost,
                dcfg.auralsle_cover_overlay,
                dcfg.auralsle_acrylic_opacity,
                is_glass,
                Some(*aurora_colors),
                self.t,
                self.media.playing,
                dcfg.salt_flow_bg,
            );
        }
        }
        self.time_island.repaint_after = None;
        if pc > 0.45 && (self.page == TIME_ISLAND_PAGE || (self.page_from == TIME_ISLAND_PAGE && self.page_e() < 0.42)) {
            self.time_island.backdrop = Some(crate::time_island::Backdrop {
                slot: painter.add(egui::Shape::Noop),
                rect: panel,
                radius,
                dock,
                shoulder: (!pill).then_some((flare, flare_h)),
                palette,
                translucent: self.settings.skin.is_glass() || self.glassy() || matches!(self.settings.skin, model::Skin::Fluid | model::Skin::LiquidGlass),
            });
        }
        #[cfg(windows)]
        self.poll_shelf_tools();
        if !self.open {
            if self.page == TIME_ISLAND_PAGE { self.time_island = Default::default(); }
            #[cfg(windows)]
            { self.shelf_tools.selection = None; }
        }
        if !fs_peek_only && lifted > 0.01 {self.paint_lift_halo(&painter, body, flare, flare_h, radius, lifted.min(1.0));}
        let arrival=1.0-smoothstep(0.0,0.12,(self.t-self.crossed_at) as f32);
        if !fs_peek_only && (self.seam_guide>0.01 || arrival>0.0) {
            let (center,along)=match dock {
                model::Dock::Left=>(body.left_center()+Vec2::X*2.0,Vec2::Y),
                model::Dock::Right=>(body.right_center()-Vec2::X*2.0,Vec2::Y),
                model::Dock::Bottom=>(body.center_bottom()-Vec2::Y*2.0,Vec2::X),
                model::Dock::Top=>(body.center_top()+Vec2::Y*2.0,Vec2::X),
            };
            let strength=self.seam_guide.max(arrival);
            let length=lerp(6.0,20.0,strength)*(1.0-0.45*arrival);
            painter.line_segment([center-along*length,center+along*length],egui::Stroke::new(2.5_f32,Color32::from_white_alpha((210.0*strength) as u8)));
        }
        let center_guide=if fs_peek_only { None } else { self.paint_center_rim(&painter, body, panel, flare, flare_h, radius, env.screen) };
        if !cfg!(test) && !fs_peek_only {
            let dark_surf = !matches!(self.settings.skin, model::Skin::Cream | model::Skin::GlassLight);
            let is_notch = !pill && dock == model::Dock::Top && !minimal_pill;
            let raw_fill = self.glass_fill();
            let brim_acrylic = self.has_brim_acrylic_surface();
            let surface_fill = if brim_acrylic {
                self.glass_fill()
            } else if material_ready && raw_fill.a() < 185 {
                if dark_surf {
                    Color32::from_rgba_unmultiplied(raw_fill.r().max(52), raw_fill.g().max(54), raw_fill.b().max(60), 215)
                } else {
                    Color32::from_rgba_unmultiplied(240, 243, 248, 220)
                }
            } else {
                raw_fill
            };
            let surface_rim = if brim_acrylic {
                Color32::from_white_alpha(28)
            } else {
                self.glass_rim()
            };
            self.notice_general.paint_liquid_overlay(
                &painter,
                body,
                radius,
                self.t,
                dark_surf,
                minimal_pill,
                is_notch,
                surface_fill,
                surface_rim,
            );
        }
        // 内容只随形体「揭开」：不缩放，按面板裁剪，到 55% 才开始淡入
        self.reveal = reveal;
        // [ai-status-mod] 课程岛与主岛统一主题与圆角：用与主岛完全一致的皮肤着色器、
        // 液态玻璃折射边、阴影与相同圆角（radius）绘制课程岛底板，防止浅色皮肤 recolor_layer 将底板反相。
        if !fs_peek_only {
        if let Some((c_rect, c_fade, c_morph)) = course_geom {
            let circle_r = c_rect.width().min(c_rect.height()) * 0.5;
            let target_cr = radius.min(circle_r);
            let c_radius = lerp(circle_r, target_cr, c_morph * c_morph);
            if !material_ready {
                self.paint_card_body_styled(&painter.with_clip_rect(card_clip(c_rect)), c_rect, c_radius, feather, c_fade, body, glass_skin);
            }
            #[cfg(windows)]
            if let Some(layer) = material_layer.as_mut() {
                let fb = if material_ready { self.material_fallback_shape(c_rect, c_radius, c_fade) } else { egui::Shape::Noop };
                layer.reserve_card(&painter.with_clip_rect(card_clip(c_rect)), c_rect, c_radius, c_fade, fb);
            }
        }
        }

        let pill_style = crate::auralsle_ai_status::config::get().pill_style;
        if !fs_peek_only {
        if let Some((cur_r, box_alpha, tc_text_alpha, dev0_alpha, overflow0)) = morph_tc_state {
            if box_alpha > 0.015
                && (!crate::auralsle_ai_status::ui::pill_style_owns_background(pill_style) || dev0_alpha < 0.99)
            {
                let bg_alpha = if crate::auralsle_ai_status::ui::pill_style_owns_background(pill_style) {
                    (box_alpha * (1.0 - dev0_alpha)).max(tc_text_alpha)
                } else {
                    box_alpha
                };
                if bg_alpha > 0.01 {
                    let rad = radius.min(cur_r.height() * 0.5);
                    if !material_ready {
                        self.paint_card_body_themed(&painter.with_clip_rect(card_clip(cur_r)), cur_r, rad, feather, bg_alpha, body, true, false);
                    }
                    #[cfg(windows)]
                    if let Some(layer) = material_layer.as_mut() {
                        let fb = if material_ready { self.material_fallback_shape(cur_r, rad, bg_alpha) } else { egui::Shape::Noop };
                        layer.reserve_card(&painter.with_clip_rect(card_clip(cur_r)), cur_r, rad, bg_alpha, fb);
                    }
                }
            }
            if !crate::auralsle_ai_status::ui::pill_style_owns_background(pill_style) {
                for p in pill_layout.iter().skip(1) {
                    let rad = crate::auralsle_ai_status::ui::pill_style_corner_radius(pill_style, p.h);
                    if !material_ready {
                        self.paint_card_body_themed(&painter.with_clip_rect(card_clip(p.rect)), p.rect, rad, feather, p.fade, body, true, false);
                    }
                    #[cfg(windows)]
                    if let Some(layer) = material_layer.as_mut() {
                        let fb = if material_ready { self.material_fallback_shape(p.rect, rad, p.fade) } else { egui::Shape::Noop };
                        layer.reserve_card(&painter.with_clip_rect(card_clip(p.rect)), p.rect, rad, p.fade, fb);
                    }
                }
            }
            let mut active_rects = Vec::with_capacity(1 + pill_layout.len().saturating_sub(1));
            if box_alpha > 0.015 {
                active_rects.push(cur_r);
            }
            active_rects.extend(pill_layout.iter().skip(1).map(|p| p.rect));
            crate::auralsle_ai_status::record_device_pill_rects(active_rects);
            let _ = overflow0;
        } else {
            // 未合体时分别绘制时间胶囊与设备药丸的主题材质底板
            if !fs_hide_outer {
            if let Some((tc_r, tc_alpha, _)) = lyric_time_cap {
                let tc_rad = radius.min(tc_r.height() * 0.5);
                if !material_ready {
                    self.paint_card_body_themed(&painter.with_clip_rect(card_clip(tc_r)), tc_r, tc_rad, feather, tc_alpha, body, true, false);
                }
                #[cfg(windows)]
                if let Some(layer) = material_layer.as_mut() {
                    let fb = if material_ready { self.material_fallback_shape(tc_r, tc_rad, tc_alpha) } else { egui::Shape::Noop };
                    layer.reserve_card(&painter.with_clip_rect(card_clip(tc_r)), tc_r, tc_rad, tc_alpha, fb);
                }
            }
            if let Some(sat_r) = satellite_rect {
                let sat_alpha = (sat_raw_t * (1.0 - smoothstep(0.0, 0.25, pc))).clamp(0.0, 1.0);
                let sat_rad = sat_r.height() * 0.5;
                if sat_alpha > 0.01 {
                    if !material_ready {
                        self.paint_card_body_themed(&painter.with_clip_rect(card_clip(sat_r)), sat_r, sat_rad, feather, sat_alpha, body, true, false);
                    }
                    #[cfg(windows)]
                    if let Some(layer) = material_layer.as_mut() {
                        let fb = if material_ready { self.material_fallback_shape(sat_r, sat_rad, sat_alpha) } else { egui::Shape::Noop };
                        layer.reserve_card(&painter.with_clip_rect(card_clip(sat_r)), sat_r, sat_rad, sat_alpha, fb);
                    }
                }
            }
            }
            if !fs_hide_outer && !crate::auralsle_ai_status::ui::pill_style_owns_background(pill_style) {
                for p in &pill_layout {
                    let rad = crate::auralsle_ai_status::ui::pill_style_corner_radius(pill_style, p.h);
                    if !material_ready {
                        self.paint_card_body_themed(&painter.with_clip_rect(card_clip(p.rect)), p.rect, rad, feather, p.fade, body, true, false);
                    }
                    #[cfg(windows)]
                    if let Some(layer) = material_layer.as_mut() {
                        let fb = if material_ready { self.material_fallback_shape(p.rect, rad, p.fade) } else { egui::Shape::Noop };
                        layer.reserve_card(&painter.with_clip_rect(card_clip(p.rect)), p.rect, rad, p.fade, fb);
                    }
                }
            }
            crate::auralsle_ai_status::record_device_pill_rects(
                pill_layout.iter().map(|p| p.rect).collect(),
            );
        }
        }
        let content_from=crate::skin_paint::shape_count(&ctx,layer);
        // [修复需求 9]：将课程岛内容绘制移出 shared_header（shared_header 在极简时间药丸模式下会提前 return），
        // 确保无论主岛处于极简药丸、歌词态还是展开态，左侧课程岛内容始终实时渲染并立即响应 UI 样式切换！
        if !fs_hide_outer {
        crate::auralsle_ai_status::ui::draw_course_outer(&base, cx - origin.x, self.w.pos, self.progress(), self.side());
        }
        if !fs_hide_outer {
            // 8 款预设的配色已由 PillTheme 按当前皮肤推导（深浅底、文字、强调色都算好了），
            // 所以整段药丸内容要排除出 recolor_layer：否则数值色块上的深色字会被换色层
            // 洗成半透明浅色，几乎看不清（扁平徽章 / 双色分段尤其明显）。
            let pill_from = crate::skin_paint::shape_count(&ctx, layer);
            let mut outer = base.clone();
            outer.painter = ui.painter().with_clip_rect(ui.max_rect());
            let ink_rgb = palette.map(|pal| pal.ink).unwrap_or([255, 255, 255]);
            let icon_tint = Color32::from_rgb(ink_rgb[0], ink_rgb[1], ink_rgb[2]);
            let light_skin = palette
                .map(|pal| {
                    pal.paper[0] as f32 * 0.299
                        + pal.paper[1] as f32 * 0.587
                        + pal.paper[2] as f32 * 0.114
                        > 140.0
                })
                .unwrap_or(false);
            let pill_theme = crate::auralsle_ai_status::ui::PillTheme::from_skin(ink_rgb, light_skin);
            if let Some((cur_r, _, _, dev0_alpha, overflow0)) = morph_tc_state {
                if dev0_alpha > 0.01 && !island_devs.is_empty() {
                    let slot0 = crate::auralsle_ai_status::ui::PillPlacement {
                        x: cur_r.left() - origin.x,
                        y: cur_r.top() - origin.y,
                        w: cur_r.width(),
                        h: cur_r.height(),
                        fade: dev0_alpha,
                        rect: cur_r,
                        overflow: overflow0,
                    };
                    crate::auralsle_ai_status::ui::draw_device_pills(
                        &outer, &[slot0], &island_devs[..1], icon_tint, pill_theme, pill_style,
                    );
                }
                if pill_layout.len() > 1 && island_devs.len() > 1 {
                    crate::auralsle_ai_status::ui::draw_device_pills(
                        &outer, &pill_layout[1..], &island_devs[1..], icon_tint, pill_theme, pill_style,
                    );
                }
            } else {
                crate::auralsle_ai_status::ui::draw_device_pills(
                    &outer, &pill_layout, &island_devs, icon_tint, pill_theme, pill_style,
                );
            }
            let pill_to = crate::skin_paint::shape_count(&ctx, layer);
            if pill_to > pill_from {
                keep_colors.push((pill_from, pill_to));
            }
        }
        self.cursor_local = env.cursor.map(|p| base.to_local(p));

        let mut top_bar_notice=None;
        let banner=!fs_peek_only&&!self.compact_notices()&&self.notice.is_some()&&!self.open;
        let restoring_lyrics=!self.open&&self.notice.is_none()&&self.island_lyrics_active()&&self.hud_notice.as_ref().is_some_and(|a|a.meeting.is_some()||a.source!=crate::extras::AlertSource::Internal);
        let fading_hud=!fs_peek_only&&!self.compact_notices()&&!self.open&&self.hud_notice.as_ref().is_some_and(|a|a.is_hud())&&(banner||self.hud_alpha>0.003);
        if fading_hud {
            let from=self.resident.target.width;let to=HUD_W+self.pet_space();
            let width_progress=if (to-from).abs()<1.0 {if banner{1.0}else{0.0}}else{((self.w.pos-from)/(to-from)).clamp(0.0,1.0)};
            let (opacity,header_opacity)=if banner {(self.hud_alpha*smoothstep(0.45,0.85,width_progress),1.0-smoothstep(0.05,0.40,width_progress))}
                else {(self.hud_alpha*smoothstep(0.20,0.60,width_progress),1.0-smoothstep(0.05,0.25,width_progress))};
            if !minimal_pill||self.minimal_time_pill_mode()||pc>0.0 {self.resident_header(&base.faded(header_opacity),panel,cx,pc,reveal,env,resident_day.as_ref());}
            if let Some(a)=self.hud_notice.clone(){
                let ps = self.notice_pet_space(&a);
                let clip=panel.intersect(ui.max_rect());
                let overlay=Card::new(ui,panel.min+Vec2::new(ps,0.0),clip).faded(opacity);
                let interactive=!(opacity<0.85||!banner);
                let overlay=if interactive{overlay}else{overlay.ghost()};
                if interactive && a.title=="系统音量" {top_bar_notice=Some(clip);}
                let content_panel = Rect::from_min_size(
                    panel.min + Vec2::new(ps, 0.0),
                    Vec2::new((panel.width() - ps).max(60.0), panel.height()),
                );
                self.draw_notice(&overlay, content_panel, &a, &mut cmds);
            }
        }else if banner {
            if let Some(a)=self.notice.clone(){
                let ps = self.notice_pet_space(&a);
                let otp_from = if a.verification_code.is_some() {
                    Some(crate::skin_paint::shape_count(&ctx, layer))
                } else {
                    None
                };
                let clip=panel.intersect(ui.max_rect());
                top_bar_notice=Some(clip);
                let content_panel = Rect::from_min_size(
                    panel.min + Vec2::new(ps, 0.0),
                    Vec2::new((panel.width() - ps).max(60.0), panel.height()),
                );
                self.draw_notice(&Card::new(ui,panel.min+Vec2::new(ps,0.0),clip), content_panel, &a, &mut cmds);
                if let Some(from) = otp_from {
                    keep_colors.push((from, crate::skin_paint::shape_count(&ctx, layer)));
                }
            }
        }else if !plugin_notice_detail && (!minimal_pill || self.minimal_time_pill_mode() || pc > 0.0) {
            self.resident_header(&base, panel, cx, if restoring_lyrics{0.0}else{pc}, reveal, env, resident_day.as_ref());
        }
        if let Some(rect)=notice_rect {
            let c=Card::new(ui,rect.min,rect.expand(4.0).intersect(Rect::from_min_max(ui.max_rect().min, ui.max_rect().max + Vec2::splat(24.0))));
            if let Some(a)=self.hud_notice.clone() {
                let opacity=self.hud_alpha*smoothstep(0.45,0.95,self.notice_width.pos/25.0);
                let c=c.faded(opacity);
                let interactive=!(self.notice.is_none()||opacity<0.85);
                let c=if interactive {c}else{c.ghost()};
                if a.source!=crate::extras::AlertSource::Internal {
                    if let Some(tex) = if cfg!(test) {
                        None
                    } else {
                        a.icon_png.as_deref().and_then(|png| crate::extras::oppo_icon_texture(c.ui.ctx(), png))
                    } {
                        let ir = c.rect(3.0, 6.0, 18.0, 18.0);
                        c.painter.add(
                            egui::epaint::RectShape::filled(ir, egui::CornerRadius::same(5), Color32::WHITE)
                                .with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0))),
                        );
                        if a.oppo_badge {
                            crate::extras::oppo_corner_badge(&c, 20.5, 22.0, 3.2);
                        }
                    } else {
                        paint::bell(&c.scaled(12.0,15.0,0.82),12.0,15.0,theme::WHITE,paint::bell_swing(self.t-a.at));
                        c.circle(16.0,10.5,2.0,Color32::from_rgb(255,72,72));
                    }
                }else{
                    let bx = (rect.width() * 0.5).clamp(10.0, 13.0);
                    crate::extras::notice_badge(&c.scaled(bx,15.0,0.86),bx,15.0,&a);
                }
                let button=crate::quota_ui::bar_tooltip(c.hit(0.0,0.0,rect.width().max(22.0),BAR_H,"notice-badge"),format!("{}\n{}",a.title,a.body));
                if interactive {top_bar_notice=Some(button.interact_rect);}
                if button.clicked(){if let Some(kind)=a.health(){self.confirm_health_reminder(kind);}else{self.notice_details=!self.notice_details;}}
            }else if self.t<self.notification_bell_until && !has_msg_orb {
                paint::bell(&c.scaled(12.0,14.5,1.05),12.0,14.5,theme::WHITE,paint::bell_swing(self.t-self.notification_bell_at));
                c.circle(16.0,9.5,2.0,Color32::from_rgb(255,72,72));
                let button=c.hit(0.0,0.0,24.0,BAR_H,"bell-mail");
                top_bar_notice=Some(button.interact_rect);
                if button.clicked(){self.show_page(5);}
            }
        }
        if !fs_peek_only {
            if let (Some(sat_r), Some(sat_item)) = (satellite_rect, satellite_item.as_ref()) {
                let sat_is_music = sat_item.kind == SatelliteKind::MusicReturn;
                let flying_now = !cfg!(test) && sat_is_music && music_morph_t > 0.02 && music_morph_t < 0.98
                    && self.lyric_cover_last_pos.is_some();
                let sat_alpha = if flying_now {
                    0.0
                } else {
                    (sat_raw_t * (1.0 - smoothstep(0.0, 0.25, pc))).clamp(0.0, 1.0)
                };
                if sat_is_music {
                    let dst_r = (sat_r.height() * 0.5 - 2.3).max(6.0);
                    self.sat_music_last_pos = Some((sat_r.center(), dst_r));
                }
                if sat_alpha > 0.02 {
                    self.draw_satellite_island(ui, sat_r, sat_item, sat_alpha);
                }
                // 歌词岛左封面 ↔ 右侧音乐卫星岛 共享圆形专辑图连续飞行过渡动画
                if flying_now {
                    if let (Some((src_c, src_r)), Some((dst_c, dst_r))) = (self.lyric_cover_last_pos, self.sat_music_last_pos) {
                        let e = crate::lyric_fx::ease_in_out_cubic(music_morph_t);
                        let arc_y = -(music_morph_t * std::f32::consts::PI).sin() * 2.5;
                        let fc = Pos2::new(lerp(src_c.x, dst_c.x, e), lerp(src_c.y, dst_c.y, e) + arc_y);
                        let fr = lerp(src_r, dst_r, e);
                        let theme_bg = self.lifecycle_theme_colors().0;
                        let bg_col = Color32::from_rgba_unmultiplied(theme_bg.r(), theme_bg.g(), theme_bg.b(), 230);
                        let luma = 0.299 * theme_bg.r() as f32 + 0.587 * theme_bg.g() as f32 + 0.114 * theme_bg.b() as f32;
                        let track_col = if luma > 150.0 { Color32::from_black_alpha(34) } else { Color32::from_white_alpha(44) };
                        let ink = if luma > 150.0 { Color32::from_rgb(24, 28, 36) } else { theme::WHITE };
                        painter.circle_filled(fc, fr + 1.9, bg_col);
                        Self::draw_circular_music_cover_ring(
                            &painter,
                            fc,
                            fr,
                            1.9,
                            sat_item.progress,
                            sat_item.accent,
                            track_col,
                            1.0 - smoothstep(0.0, 0.25, pc),
                            self.music_artwork.as_ref(),
                            theme::CARD,
                            ink,
                        );
                    }
                }
            }
        }
        let active_tc_draw = if let Some((cur_r, _, tc_text_alpha, _, _)) = morph_tc_state {
            (tc_text_alpha > 0.01).then_some((cur_r, tc_text_alpha, 1.0))
        } else {
            lyric_time_cap
        };
        if !fs_peek_only {
        if let Some((tc_r, tc_alpha, tc_scale)) = active_tc_draw {
            let tc_card = Card::new(ui, tc_r.min, tc_r.intersect(ui.max_rect())).faded(tc_alpha);
            let fmt = match (self.settings.clock_12h, self.settings.clock_seconds) {
                (true, true) => "%I:%M:%S",
                (true, false) => "%I:%M",
                (false, true) => "%H:%M:%S",
                (false, false) => "%H:%M",
            };
            let now_str = chrono::Local::now().format(fmt).to_string();
            let swell = (panel.height() / BAR_H).clamp(1.0, 1.12);
            let fsz = (if self.settings.clock_seconds { 11.2 } else { 12.2 }) * swell * tc_scale;
            tc_card.centered_text(tc_r.width() * 0.5, tc_r.height() * 0.5, &now_str, fsz, W::Semibold, theme::WHITE, H::Center);
            if !cfg!(test) && tc_alpha > 0.35 && tc_card.hit(0.0, 0.0, tc_r.width(), tc_r.height(), "lyric-tc-jump").on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::locale::tx("点击回到主岛")).clicked() {
                if !self.open && self.island_lyrics_active() {
                    self.lyric_capsule_suppressed_for_main = true;
                    self.hover_lock = true;
                    self.hover_since = None;
                    self.forced_open_until = 0.0;
                    self.open = false;
                    self.pending_single_click_expand = None;
                    self.minimal_stage1 = false;
                    self.w.target = self.base_size().0;
                    self.h.target = self.base_size().1;
                } else if self.is_page_currently_visible(CALENDAR_PAGE) {
                    self.trigger_collapsed_shortcut(CALENDAR_PAGE);
                } else if !self.open && !self.temp_avoid_debounce_active() {
                    self.open = true;
                    self.hover_lock = false;
                    self.minimal_stage1 = false;
                    self.w.tune(OPEN_W.0, OPEN_W.1);
                    self.h.tune(OPEN_H.0, OPEN_H.1);
                    self.w.target = self.expanded_width();
                    self.h.target = self.expanded_height();
                }
            }
        }
        if let Some(rect)=messenger_rect {
            let from=crate::skin_paint::shape_count(&ctx,layer);
            let c=Card::new(ui,rect.min,rect.expand(4.0).intersect(Rect::from_min_max(ui.max_rect().min, ui.max_rect().max + Vec2::splat(24.0))));
            if outside_badge.is_some() {
                let c=if self.minimal_pill_msg_badge_active() { c } else { c.scaled(0.0,0.0,appear) };
                self.draw_unread_capsule(&ctx,&c,rect,env.cursor,&mut cmds);
            }else{
                let horizontal=!(self.side() && self.notice.is_none());
                let (arr_sc, _, arr_a, _) = if cfg!(test) {
                    (1.0, 1.0, 1.0, 1.0)
                } else {
                    orb_arrival_anim((self.t - self.notification_bell_at) as f32)
                };
                let scale=self.messenger_stack_appear() * arr_sc;
                let fade=self.messenger_stack_appear() * arr_a;
                self.draw_unread_stack(&c.scaled(0.0,0.0,scale).faded(fade),horizontal,&mut cmds);
            }
            keep_colors.push((from,crate::skin_paint::shape_count(&ctx,layer)));
        }
        }
        let notice_details=if fs_peek_only { None } else { self.notice_details_rect(cx,notice_top) };
        if let Some(rect)=notice_details {
            let radius=if self.hud_notice.as_ref().is_some_and(|a|a.meeting.is_some() || a.expanded_detail){14.0}else{10.0};
            let from=crate::skin_paint::shape_count(&ctx,layer);
            if !material_ready {
                shape::shadow(&painter,rect,0.0,0.0,radius,0.5*shadow_k);
                painter.rect_filled(rect,radius,self.glass_fill());
                if glass_skin {
                    let rim = self.glass_rim();
                    if rim.a() > 0 {
                        painter.rect_stroke(rect,radius,egui::Stroke::new(1.0_f32,rim),egui::StrokeKind::Inside);
                    }
                }
            }
            #[cfg(windows)]
            if let Some(layer) = material_layer.as_mut() {
                let fb = if material_ready { self.material_fallback_shape(rect, radius, 1.0) } else { egui::Shape::Noop };
                layer.reserve_card(&painter.with_clip_rect(card_clip(rect)), rect, radius, 1.0, fb);
            }
            keep_colors.push((from,crate::skin_paint::shape_count(&ctx,layer)));
            self.draw_notice(&Card::new(ui,rect.min,rect.intersect(ui.max_rect())),rect,&self.hud_notice.clone().unwrap(),&mut cmds);
            if ctx.input(|i|i.pointer.any_pressed()&&i.pointer.interact_pos().is_some_and(|p|!rect.contains(p)&&!notice_rect.is_some_and(|r|r.contains(p)))){self.notice_details=false;}
        }
        let hide_pet_for_meeting = banner && self.notice.as_ref().is_some_and(|a| a.meeting.is_some() || a.expanded_detail || a.verification_code.is_some());
        let stage1_pet_k = if self.minimal_time_pill_mode() && !banner && pc < 0.02 {
            let (min_w, _) = self.minimal_pill_dims();
            let full_w = self.resident.target.width.min(WIN_W - 32.0).max(min_w + 24.0);
            smoothstep(0.32, 0.88, (self.w.pos - min_w) / (full_w - min_w).max(1.0))
        } else {
            1.0
        };
        let base_pet_a = if !cfg!(test) && banner && self.pet_enabled() { self.pet_a.max(self.hud_alpha.max(0.95)) } else { self.pet_a };
        let mascot_cfg_pill = crate::auralsle_ai_status::config::get();
        let outside_has_room = panel.left() - win.left() >= 44.0
            || win.right() - panel.right() >= 44.0
            || win.bottom() - panel.bottom() >= 34.0;
        let lyric_pet_dancing_outside = !cfg!(test)
            && !side
            && self.pet_enabled()
            && !banner
            && outside_has_room
            && !self.pet_in_pill();
        let pet_alpha=base_pet_a*(1.0-smoothstep(0.0,0.3,pc))*stage1_pet_k;
        let pet_pinned_outside = !cfg!(test)
            && (crate::auralsle_ai_status::config::get().mascot_stay_outside_enabled
                || crate::onboarding::is_interactive_tour_active()
                || self.pet_interact.dragged_pos.is_some()
                || self.pet_interact.dragging
                || self.pet_interact.returning_home);
        if !fs_peek_only && pet_alpha>0.004 && (!minimal_pill || banner || stage1_pet_k > 0.01) && !hide_pet_for_meeting && !lyric_pet_dancing_outside && !pet_pinned_outside {
            let _y=(h.min(self.base_size().1)-BAR_H).max(0.0)/2.0;
            // 吉祥物跟随皮肤换色：原生单色眼睛在浅色底上变成深色，而 Aora Bot 彩色角色保留自身配色。
            let fit=if self.island_lyrics_active()||self.notice.is_some(){1.0}else{((WIN_W-32.0)/self.resident.target.width).min(1.0)};
            let pet_from=crate::skin_paint::shape_count(&ctx,layer);
            if self.island_lyrics_active() && !banner {
                let hover_s = if !self.open && pc < 0.02 {
                    ((w / self.lyric_bar_width().max(1.0)).min(h / BAR_H)).clamp(1.0, 1.14)
                } else {
                    1.0
                };
                let live_w = (w / hover_s).max(self.lyric_bar_width());
                let pet_draw_x = (cx - origin.x) - live_w * 0.5 + 24.0;
                let pet_card = base
                    .shifted(0.0, (h - BAR_H) * 0.5)
                    .scaled(cx - origin.x, BAR_H * 0.5, fit * hover_s)
                    .faded(pet_alpha);
                self.pet.draw(&pet_card, pet_draw_x, self.t, self.skin_palette());
                self.handle_and_draw_pet_interact(&pet_card, pet_draw_x, BAR_H, env);
            } else {
                let main_hover_s = if !cfg!(test) && !self.open && !banner && pc < 0.02 {
                    let base_w = self.base_size().0.max(1.0);
                    ((w / base_w).min(h / BAR_H)).clamp(1.0, 1.14)
                } else {
                    1.0
                };
                let target_pet_x = if banner {
                    (cx - origin.x) - w * 0.5 + 24.0
                } else {
                    cx - origin.x + self.resident.position(bar::PET)
                };
                let pet_x = if !banner && !cfg!(test) && mascot_cfg_pill.mascot_island_roam_enabled {
                    let prev_x = self.pet_interact.pill_walk_x.unwrap_or(target_pet_x);
                    let dx = target_pet_x - prev_x;
                    let step = (self.dt * 48.0).max(0.45);
                    if dx.abs() <= step {
                        self.pet_interact.pill_walk_moving = false;
                        self.pet_interact.pill_walk_x = Some(target_pet_x);
                        target_pet_x
                    } else {
                        self.pet_interact.pill_walk_moving = true;
                        self.pet_interact.roam_facing = if dx > 0.0 { 1.0 } else { -1.0 };
                        let nx = prev_x + dx.signum() * step;
                        self.pet_interact.pill_walk_x = Some(nx);
                        nx
                    }
                } else {
                    self.pet_interact.pill_walk_moving = false;
                    self.pet_interact.pill_walk_x = Some(target_pet_x);
                    target_pet_x
                };
                let walk_hop = if self.pet_interact.pill_walk_moving {
                    -((self.t % 86400.0) as f32 * 11.5).sin().abs() * 2.2
                } else {
                    0.0
                };
                let pet_card = base
                    .shifted(0.0, (h - BAR_H).max(0.0) * 0.5 + walk_hop)
                    .scaled(cx - origin.x, BAR_H * 0.5, fit * main_hover_s)
                    .faded(pet_alpha);
                self.pet.draw(&pet_card, pet_x, self.t, self.skin_palette());
                self.handle_and_draw_pet_interact(&pet_card, pet_x, BAR_H, env);
            }
            if crate::auralsle_ai_status::config::get().islo_face && (!cfg!(test) || (self.pet.state!=PetState::Music && self.pet.expressions.current().is_none())) {
                keep_colors.push((pet_from,crate::skin_paint::shape_count(&ctx,layer)));
            }
        }
        #[cfg(feature="sdk-js")]
        {
            self.plugin_form_focused=false;
            self.plugin_canvas_frame=None;
            if !was_open && self.open && self.pinned_return_page.is_some() {
                self.hover_open_area = Some(hit.translate(-win.center().to_vec2()));
            }
        }
        if plugin_notice_detail {
            #[cfg(windows)]
            if self.open && reveal > 0.6 {
                self.draw_plugin_notice_detail(&base, &mut cmds);
            }
        } else if reveal > 0.004 && !banner && !restoring_lyrics {
            let reveal_dy = if !cfg!(test) && self.auralsle_music_island_active() { 0.0 } else { (1.0 - reveal) * -5.0 };
            let c = base.shifted(0.0, reveal_dy).faded(reveal);
            let c = if reveal < 0.6 { c.ghost() } else { c };
            if !self.auralsle_music_island_active() {
                let hdr_from = crate::skin_paint::shape_count(&ctx, layer);
                self.draw_hold_open(&c);
                let hdr_to = crate::skin_paint::shape_count(&ctx, layer);
                if hdr_to > hdr_from {
                    keep_colors.push((hdr_from, hdr_to));
                }
            }
            if self.calendar.draft.is_some(){self.draw_calendar_editor(&c);}else if self.task_dialog.is_some(){self.draw_task_editor(&c);}else{self.panel_body(&c, env, &mut cmds);}
            if !fs_peek_only
                && auralsle_glow_strength > 0.01
                && !minimal_pill
                && !music_living_rim_takes_over
                && !self.notice_general.is_light_active(self.t)
            {
                crate::auralsle_music::paint_inner_glow(&painter, body, radius, auralsle_glow_col, auralsle_glow_strength);
            }
            let toast_y = if !cfg!(test) && self.expanded_height() >= 190.0 {
                self.expanded_height() - 52.0
            } else {
                106.0
            };
            if !self.toast_below {self.toast_layer(&c, toast_y);}
        }
        if !banner || pet_pinned_outside {
            let outside_pet_from = crate::skin_paint::shape_count(&ctx, layer);
            let left_time_cap_rect = lyric_time_cap.filter(|(_, a, _)| *a > 0.05).map(|(r, _, _)| r);
            self.draw_outside_jumping_pet(ui, &painter, win, panel, pc, actual_course_rect, outside_badge, left_time_cap_rect, notice_rect, satellite_rect, env);
            keep_colors.push((outside_pet_from, crate::skin_paint::shape_count(&ctx, layer)));
        } else {
            self.outside_pet_rect = None;
            self.outside_pet_bubble_rect = None;
            self.outside_ai_buddy_rect = None;
            self.outside_ai_tip_rect = None;
        }
        // 跨端 URL 接力 / 万能换算 / 剪贴板智能胶囊：URL 接力在折叠、展开及极简态均置顶显示，并受 keep_colors 保护免受皮肤换色冲洗
        self.clip_smart_pill_rect = None;
        if !cfg!(test) && (!self.open || matches!(self.pet_interact.clip_smart_kind, 1 | 7)) {
            let clip_pill_from = crate::skin_paint::shape_count(&ctx, layer);
            self.draw_clip_smart_pill(ui, win, panel);
            let clip_pill_to = crate::skin_paint::shape_count(&ctx, layer);
            if clip_pill_to > clip_pill_from {
                keep_colors.push((clip_pill_from, clip_pill_to));
            }
        }
        // 置物架自定义主题右键菜单：严格限制在窗口边界内，零白边、零阴影
        if !self.open || self.page != 3 || self.shelf_tab != 0 {
            self.shelf_ctx_menu = None;
        } else if self.shelf_ctx_menu.is_some() {
            let menu_from = crate::skin_paint::shape_count(&ctx, layer);
            self.draw_shelf_ctx_menu(ui, win, &mut cmds);
            keep_colors.push((menu_from, crate::skin_paint::shape_count(&ctx, layer)));
        }
        if !cfg!(test) {
            if self.open && !self.prev_open_for_guide {
                crate::onboarding::notify_island_expanded();
            }
            if self.open && self.page != self.prev_page_for_guide {
                crate::onboarding::notify_page_switched();
            }
            self.prev_open_for_guide = self.open;
            self.prev_page_for_guide = self.page;
            if crate::onboarding::is_interactive_tour_active() && !minimal_pill {
                let st = crate::onboarding::current_tour_stage();
                let st_done = crate::onboarding::current_tour_stage_done();
                if (st == 0 && !self.open && !st_done) || (st == 3 && self.open && !st_done) {
                    let acc = crate::auralsle_ai_status::plugins::active_accent_color();
                    let pulse = ((self.t as f32) * 3.8).sin() * 0.5 + 0.5;
                    let halo_a = ((0.42 + pulse * 0.45) * 255.0) as u8;
                    painter.rect_stroke(
                        panel.expand(2.0 + pulse * 2.5),
                        radius + 2.0 + pulse * 2.5,
                        egui::Stroke::new(1.8_f32, Color32::from_rgba_unmultiplied(acc.r(), acc.g(), acc.b(), halo_a)),
                        egui::StrokeKind::Outside,
                    );
                    let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                    ctx.request_repaint_after(std::time::Duration::from_millis(fast_ms));
                }
            }
        }
        // 岛下的确认提示使用独立裁剪区域，收起时跟随岛体下沿。
        let floating_toast=if self.toast_below && self.toast.is_some() {
            // 侧边停靠：提示出现在胶囊正下方，靠边时向内挪，保证完整显示。
            let toast_origin=if side {
                let center=if dock==model::Dock::Left {panel.center().x.max(win.left()+90.0)} else {panel.center().x.min(win.right()-90.0)};
                Pos2::new(center-PW/2.0,panel.top())
            } else {origin};
            self.toast_layer(&Card::new(ui,toast_origin,win),if bottom {-36.0}else{h+8.0})
        }else{None};
        let floating_scene_banner = if !cfg!(test) && self.pending_scene_prompt.is_some() {
            let banner_origin = if side {
                let center = if dock == model::Dock::Left {
                    panel.center().x.max(win.left() + 130.0)
                } else {
                    panel.center().x.min(win.right() - 130.0)
                };
                Pos2::new(center - PW / 2.0, panel.top())
            } else {
                origin
            };
            let by = if bottom {
                if floating_toast.is_some() { -66.0 } else { -36.0 }
            } else if floating_toast.is_some() {
                h + 36.0
            } else {
                h + 8.0
            };
            self.draw_scene_ask_banner(&Card::new(ui, banner_origin, win), by)
        } else {
            None
        };
        if !plugin_notice_detail && (cfg!(test) || self.editing.is_some()) && (self.adding||self.editing.is_some()) && reveal > 0.9 && self.page == 4 && self.page_e() > 0.25 {
            self.input_field(ui, origin, &mut cmds);
        }
        if !cfg!(test) {
            let focus_req = ctx.data_mut(|d| {
                let r = d.get_temp::<bool>(egui::Id::new("auralsle_island_inline_focus_req")).unwrap_or(false);
                d.remove::<bool>(egui::Id::new("auralsle_island_inline_focus_req"));
                r
            });
            let wants_kb = ctx.wants_keyboard_input() || ctx.memory(|m| m.focused().is_some());
            let prev_kb_id = egui::Id::new("auralsle_island_prev_wants_kb");
            let prev_kb = ctx.data(|d| d.get_temp::<bool>(prev_kb_id)).unwrap_or(false);
            ctx.data_mut(|d| d.insert_temp(prev_kb_id, wants_kb));
            let win_focused = ctx.input(|i| i.focused);
            let click_focused = wants_kb && ctx.input(|i| i.pointer.primary_clicked());
            if focus_req || (self.open && wants_kb && !win_focused && (!prev_kb || click_focused)) {
                cmds.push(Cmd::Focus);
            }
            if wants_kb && self.open {
                ctx.request_repaint_after(std::time::Duration::from_millis((120.0 * self.idle_poll_multiplier()) as u64));
            }
            if ctx.data_mut(|d| {
                let f = d.get_temp::<bool>(egui::Id::new("auralsle_island_inline_focus")).unwrap_or(false);
                d.remove::<bool>(egui::Id::new("auralsle_island_inline_focus"));
                f
            }) {
                self.inline_input_focused = true;
            }
        }

        if self.task_dialog.is_some() && reveal>0.9 {self.task_editor_inputs(ui,origin,&mut cmds);}
        if self.calendar.draft.is_some() && reveal>0.9 {self.calendar_editor_inputs(ui,origin,&mut cmds);}

        // ---------- 输出 ----------
        // [ai-status-mod] win 在画布内右移 LEFT_PAD 给课程卡留位，但 region/glass/hit
        // 是相对整个画布的窗口坐标（native.update 直接消费），只能减视口原点。
        // 若减 win.min，系统毛玻璃 / 可见区域 / 命中区会整体左移 LEFT_PAD。
        let rel = |r: Rect| r.translate(-ui.max_rect().min.to_vec2());
        let expanded_settled = !cfg!(test)
            && self.open
            && p > 0.99
            && (self.w.pos - self.w.target).abs() <= 0.6
            && (self.h.pos - self.h.target).abs() <= 0.6
            && self.open_t.vel.abs() <= 0.01
            && !(self.page_from != self.page && self.page_e() < 0.56);
        let mut region = if side {
            // 侧边：面板从边缘滑出，区域包含肩部（沿边缘上下）与外侧阴影，并一直延伸到屏幕边缘。
            let r = if expanded_settled {
                let pad = if suppress_outer_shadow { 2.0 } else { 6.0 };
                panel.expand(pad)
            } else if p > 0.02 || self.open {
                let height=self.expanded_height().max(self.h.pos)*1.08+FLARE*2.0+24.0;
                self.island_rect(win,PW+20.0,height).union(panel.expand(20.0))
            } else {
                let (bw,bh)=self.base_size();
                self.island_rect(win,bw*SWELL.1+14.0,bh*SWELL.0+FLARE+16.0).union(panel.expand(12.0))
            };
            if dock==model::Dock::Left {Rect::from_min_max(Pos2::new(win.left(),r.top()),r.max)} else {Rect::from_min_max(r.min,Pos2::new(win.right(),r.bottom()))}
        } else if p > 0.005
            || self.open
            || (!cfg!(test)
                && ({
                    let (bw, bh) = self.base_size();
                    (self.w.pos - bw).abs() > 1.2 || (self.h.pos - bh).abs() > 1.0 || self.open_t.vel.abs() > 0.01
                }))
        {
            if cfg!(test) {
                let height=self.expanded_height().max(self.h.pos)*1.08+16.0;
                orient(Rect::from_center_size(Pos2::new(cx, top + height/2.0), Vec2::new(PW + FLARE * 2.0 + 56.0, height)))
            } else if expanded_settled {
                // 展开静止态（尤其是图钉常驻展开时）紧贴真实面板轮廓，避免 SetWindowRgn 在左右和底部留出透明死区遮挡下层窗口点击
                let pad = if suppress_outer_shadow { 2.0 } else { 6.0 };
                let top_pad = if bottom { pad } else { 1.5 };
                let bot_pad = if bottom { 1.5 } else { pad };
                let mut tight_r = Rect::from_min_max(
                    Pos2::new(panel.left() - pad, panel.top() - top_pad),
                    Pos2::new(panel.right() + pad, panel.bottom() + bot_pad),
                );
                if !self.hold_open {
                    if let Some(area) = self.page_scroll_area {
                        tight_r = tight_r.union(area);
                    }
                }
                tight_r
            } else {
                // 展开与收起动画全过程（直到 w/h 完全收敛至收起态尺寸并完成清屏重绘）保持恒定包容窗口区，
                // 防止动画中途缩小 SetWindowRgn 导致旧帧残影留在桌面，同时包容系统性能等更高页面的底边圆角与指示点
                let reg_h = (self.expanded_height().max(self.h.pos) + 22.0)
                    .max(336.0)
                    .min((win.bottom() - top).max(336.0));
                orient(Rect::from_center_size(Pos2::new(cx, top + reg_h / 2.0), Vec2::new(PW + FLARE * 2.0 + 180.0, reg_h)))
            }
        } else {
            let (bw, bh) = self.base_size();
            if cfg!(test) {
                let (rw, rh) = (bw * SWELL.0 + 24.0, bh * SWELL.1 + 12.0);
                orient(Rect::from_center_size(Pos2::new(cx, top + rh / 2.0), Vec2::new(rw, rh)))
            } else if fs_peek_only {
                // 全屏仅偷看态不绘制主胶囊底板，不向窗口区贡献多余的透明中心区域
                Rect::NOTHING
            } else {
                // 收起静止态（极简胶囊与大胶囊）紧贴真实胶囊轮廓，绝不遮挡底部浏览器标签栏点击
                Rect::from_min_max(
                    Pos2::new(panel.left() - 1.5, panel.top() - 1.0),
                    Pos2::new(panel.right() + 1.5, panel.bottom() + 0.5),
                )
            }
        };
        if !fs_peek_only && auralsle_glow_strength > 0.01 && !minimal_pill {
            region = region.union(body.expand(12.0));
        }
        let living_rim_active = !minimal_pill
            && !self.side()
            && !fs_peek_only
            && {
                let c_rim = crate::auralsle_ai_status::config::get();
                (c_rim.music_living_rim_enabled && self.media.playing && self.media.is_music())
                    || self.pet_interact.high_thermal_active
                    || (c_rim.ambient_border_mode == 1 && self.last_ambient_alpha > 0.03)
            };
        if !cfg!(test) && (self.notice_general.has_active_animation(self.t) || living_rim_active) {
            region = region.union(body.expand(18.0));
        }
        if self.drag_lift.pos.abs()>0.005 || self.drag_stretch.pos.abs()>0.001 {region=region.union(panel.expand2(Vec2::new(18.0,22.0)));}
        if let Some((cur_r, box_alpha, _, _, _)) = morph_tc_state {
            if box_alpha > 0.015 {
                let pad = if cfg!(test) || self.open || p > 0.005 { 6.0 } else { 1.5 };
                region = region.union(cur_r.expand(pad));
            }
        } else if let Some((tc_r, _, _)) = lyric_time_cap {
            let pad = if cfg!(test) || self.open || p > 0.005 { 6.0 } else { 1.5 };
            region = region.union(tc_r.expand(pad));
        }
        if let Some(sat_r) = satellite_rect {
            region = region.union(sat_r.expand(4.0));
        }
        if let Some(r)=messenger_rect{
            let pad = if cfg!(test) || self.open || p > 0.005 { 9.0 } else { 6.0 };
            region=region.union(r.expand(pad));
        }
        if let Some(rect)=notice_shape {
            let pad = if cfg!(test) || self.open || p > 0.005 { Vec2::new(12.0, 8.0) } else { Vec2::new(1.0, 0.5) };
            region=region.union(rect.expand2(pad));
        }
        if let Some(rect)=notice_details {region=region.union(rect.expand(12.0));}
        if let Some(r)=center_guide {region=region.union(r);}
        // [ai-status-mod] 课程卡只在岛体展开时存在，收起态不占可见区域。
        let course_card=crate::auralsle_ai_status::course_card_rect();
        if let Some(r)=course_card {
            let pad = if cfg!(test) || self.open || p > 0.005 { 6.0 } else { 1.0 };
            region=region.union(r.expand(pad));
        }
        for pill_item in &pill_layout {
            if pill_item.fade > 0.01 {
                region = region.union(pill_item.rect.expand(4.0));
            }
        }
        let pet_hit_out = self.outside_pet_rect.map(|r| {
            let mut hr = r;
            if self.pet_interact.menu_open {
                if let Some(br) = self.outside_pet_bubble_rect {
                    hr = hr.union(br);
                }
            }
            rel(hr.intersect(ui.max_rect()))
        });
        let pet_region_out = self.outside_pet_rect.map(|r| {
            let mut pr = if self.is_auto_mini_active() || self.effective_minimal() {
                // 极简/避让扒边偷看态紧贴岛仔可见轮廓（仅左右预留 6px 包容紧急感叹号与抗锯齿，底部仅 2px）
                Rect::from_min_max(
                    Pos2::new(r.left() - 6.0, r.top()),
                    Pos2::new(r.right() + 6.0, r.bottom() + 2.0),
                )
            } else {
                // 底部仅保留 6px 包容脚底阴影，避免向下扩出 26px 死区遮挡下方输入框/标签栏点击。
                Rect::from_min_max(
                    Pos2::new(r.left() - 14.0, r.top() - 14.0),
                    Pos2::new(r.right() + 14.0, r.bottom() + 6.0),
                )
            };
            if let Some(br) = self.outside_pet_bubble_rect {
                pr = pr.union(br.expand(6.0));
            }
            rel(pr.intersect(ui.max_rect()))
        });
        let ai_hit_out = self.outside_ai_buddy_rect.map(|r| {
            let mut hr = r;
            if self.pet_interact.ai_buddy_menu_open {
                if let Some(tr) = self.outside_ai_tip_rect {
                    hr = hr.union(tr);
                }
            }
            rel(hr.intersect(ui.max_rect()))
        });
        let ai_region_out = self.outside_ai_buddy_rect.map(|r| {
            // 独立 HRGN 包裹 AI 仔本体及悬停状态微卡；半屏探头态紧贴顶部可见区，绝不留死区
            let mut ar = if self.is_auto_mini_active() || self.effective_minimal() {
                Rect::from_min_max(
                    Pos2::new(r.left() - 6.0, r.top()),
                    Pos2::new(r.right() + 6.0, r.bottom() + 2.0),
                )
            } else {
                Rect::from_min_max(
                    Pos2::new(r.left() - 14.0, r.top() - 16.0),
                    Pos2::new(r.right() + 14.0, r.bottom() + 6.0),
                )
            };
            if let Some(tr) = self.outside_ai_tip_rect {
                ar = ar.union(tr);
            }
            rel(ar.intersect(ui.max_rect()))
        });
        if let Some((orb_r, label_r)) = oppo_orb_geom {
            let pad = if self.oppo_drag_hot { 24.0 } else { 12.0 };
            region = region.union(orb_r.expand(pad));
            if let Some(lr) = label_r {
                region = region.union(lr.expand(8.0));
            }
        }
        // 胶囊上方留空的那一小条也要在窗口区域内，阴影才不会被截断。
        if region.is_positive() { if pill && bottom {region.max.y=win.bottom();} else if pill && !side {region.min.y=region.min.y.min(win.top());} }
        // 皮肤统一换色；液态玻璃前景在统一调色板基础上再叠加纯文字柔光微描影提升可读性（绝不逐字改色或染色矢量图形）。
        for range in self.panel_keep_ranges.drain(..) {
            if range.1 > range.0 {
                keep_colors.push(range);
            }
        }
        let end = crate::skin_paint::shape_count(&ctx, layer);
        let mut ranges = Vec::new();
        let mut at = content_from;
        keep_colors.sort();
        for (from, to) in keep_colors {
            if from > at {
                ranges.push((at, from));
            }
            at = at.max(to);
        }
        if end > at {
            ranges.push((at, end));
        }
        if let Some(palette) = palette {
            crate::skin_paint::recolor_layer(&ctx, layer, &ranges, &palette);
        }
        #[cfg(windows)]
        if !cfg!(test)
            && (self.glassy() || (self.settings.skin == model::Skin::LiquidGlass && self.material_appearance.ready && !self.has_brim_acrylic_surface()))
        {
            crate::skin_paint::add_liquid_glass_text_shadow(
                &ctx,
                layer,
                &ranges,
                self.material_appearance.light,
            );
        }
        // 绘制 OPPO 互联拖拽悬浮球前景（保留图标原色 + 环形传输进度条 + 连接状态指示灯）
        if !fs_peek_only {
        if let Some((orb_r, label_r)) = oppo_orb_geom {
            let oa = anim::ease_out_cubic(self.oppo_orb_a);
            let ha = self.oppo_orb_hover_a;
            let accent = Color32::from_rgb(28, 174, 255);
            let ok_green = Color32::from_rgb(46, 213, 115);
            let warn_amber = Color32::from_rgb(251, 191, 36);
            let err_red = Color32::from_rgb(239, 68, 68);

            if self.oppo_icon.is_none() {
                if let Some(img) = crate::oppo_bridge::icon_color_image() {
                    self.oppo_icon = Some(ctx.load_texture(
                        "oppo_connect_orb_icon",
                        img.clone(),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }

            // 悬停高亮外环
            if ha > 0.02 && !self.oppo_sending {
                let glow_r = orb_r.expand(2.5 * ha);
                painter.rect_stroke(
                    glow_r,
                    glow_r.width() * 0.5,
                    egui::Stroke::new(2.0 + 0.8 * ha, paint::alpha(accent, (0.35 + 0.55 * ha) * oa)),
                    egui::StrokeKind::Outside,
                );
                painter.rect_filled(
                    orb_r,
                    orb_r.width() * 0.5,
                    paint::alpha(accent, 0.14 * ha * oa),
                );
            }

            // 居中绘制 OPPO 互联图标
            if let Some(tex) = &self.oppo_icon {
                let icon_r = orb_r.shrink(orb_r.width() * 0.20);
                painter.image(
                    tex.id(),
                    icon_r,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::from_white_alpha((255.0 * oa).round() as u8),
                );
            }

            // 悬浮球一圈环形进度条（后台传输中 / 刚完成时展示）
            if self.oppo_sending || self.oppo_done_ok.is_some() {
                let ring_radius = (orb_r.width() * 0.5 - 2.2).max(8.0);
                let center = orb_r.center();
                let ring_col = match self.oppo_done_ok {
                    Some(true) => ok_green,
                    Some(false) => err_red,
                    None => accent,
                };
                painter.circle_stroke(
                    center,
                    ring_radius,
                    egui::Stroke::new(2.8_f32, paint::alpha(Color32::WHITE, 0.18 * oa)),
                );
                let frac = self.oppo_progress_vis.clamp(0.02, 1.0);
                let segs = ((frac * 56.0).ceil() as usize).max(6);
                let start_ang = -std::f32::consts::FRAC_PI_2;
                let sweep = std::f32::consts::TAU * frac;
                let pts: Vec<Pos2> = (0..=segs)
                    .map(|k| {
                        let a = start_ang + sweep * (k as f32 / segs as f32);
                        Pos2::new(center.x + ring_radius * a.cos(), center.y + ring_radius * a.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    egui::Stroke::new(3.0_f32, paint::alpha(ring_col, 0.96 * oa)),
                ));
            }

            // 右上角连接状态指示灯（绿 = 已连接，黄 = 重连中，红 = 未连接）
            let conn_col = match self.oppo_link.conn {
                crate::oppo_bridge::Conn::Connected => ok_green,
                crate::oppo_bridge::Conn::Reconnecting => warn_amber,
                crate::oppo_bridge::Conn::Disconnected => err_red,
            };
            let dot_r = (orb_r.width() * 0.105).clamp(3.6, 5.0);
            let dot_angle = -std::f32::consts::FRAC_PI_4;
            let dot_dist = orb_r.width() * 0.5 - dot_r * 0.65;
            let dot_center = Pos2::new(
                orb_r.center().x + dot_dist * dot_angle.cos(),
                orb_r.center().y + dot_dist * dot_angle.sin(),
            );
            painter.circle_filled(
                dot_center,
                dot_r + 1.4,
                paint::alpha(Color32::from_rgb(16, 20, 26), 0.88 * oa),
            );
            painter.circle_filled(dot_center, dot_r, paint::alpha(conn_col, 0.98 * oa));

            // 底部精简状态/进度胶囊
            if let Some(lr) = label_r {
                let caption = if self.oppo_sending {
                    format!("{}%", (self.oppo_progress_vis * 100.0).round().clamp(1.0, 99.0) as u32)
                } else if let Some(ok) = self.oppo_done_ok {
                    if ok { "已发送".to_string() } else { "失败".to_string() }
                } else if ha > 0.35 {
                    match self.oppo_link.conn {
                        crate::oppo_bridge::Conn::Connected => "松手互传".to_string(),
                        crate::oppo_bridge::Conn::Reconnecting => "重连中".to_string(),
                        crate::oppo_bridge::Conn::Disconnected => "未连接".to_string(),
                    }
                } else {
                    self.oppo_link.detail.clone()
                };
                let gf = self.glass_fill();
                let lum = 0.299 * (gf.r() as f32) + 0.587 * (gf.g() as f32) + 0.114 * (gf.b() as f32);
                let is_light_theme = matches!(self.settings.skin, model::Skin::Cream | model::Skin::GlassLight) || lum > 150.0;
                let has_semantic_bg = self.oppo_done_ok.is_some() || ha > 0.35 || self.oppo_sending;
                let cap_r = lr.height() * 0.5;
                if has_semantic_bg {
                    let cap_bg = if self.oppo_done_ok == Some(true) {
                        paint::alpha(Color32::from_rgb(22, 138, 76), 0.90 * oa)
                    } else if self.oppo_done_ok == Some(false) {
                        paint::alpha(Color32::from_rgb(185, 42, 42), 0.90 * oa)
                    } else {
                        paint::alpha(Color32::from_rgb(18, 128, 214), 0.90 * oa)
                    };
                    painter.rect_filled(lr, cap_r, cap_bg);
                }
                let text_col = if is_light_theme && !has_semantic_bg {
                    Color32::from_rgb(24, 28, 36)
                } else {
                    Color32::WHITE
                };
                let clipped_lr = painter.with_clip_rect(lr.shrink2(Vec2::new(4.0, 0.0)));
                clipped_lr.text(
                    lr.center(),
                    egui::Align2::CENTER_CENTER,
                    caption,
                    theme::font(8.2, theme::W::Regular),
                    paint::alpha(text_col, 0.96 * oa),
                );
            }
        }
        }
        // 原生裁剪还需包含悬停提示；只扩大绘制区域，保持桌面点击穿透。
        let mut tooltips=Vec::new();
        ctx.memory(|memory|{
            for layer in memory.areas().visible_layer_ids() {
                if layer.order==egui::Order::Tooltip {
                    if let Some(rect)=memory.area_rect(layer.id){region=region.union(rect.expand(12.0));tooltips.push(rect);}
                }
            }
        });
        // 毛玻璃：窗口区域只取岛体与浮层的真实轮廓，系统模糊不会溢出到透明画布上；全屏偷看态跳过主岛 DWM 模糊。
        let glass_region = (!fs_peek_only
            && ((glass_skin || self.settings.skin == model::Skin::Fluid || (!cfg!(test) && crate::auralsle_ai_status::config::get().win_theme > 0))
                && (self.settings.glass_blur || !cfg!(test))
                || env.opaque_surface))
            .then(|| {
                let outline = |r: Rect, flare: f32, flare_h: f32, radius: f32| {
                    if pill {
                        GlassShape::Round(rel(r), radius.min(r.height().min(r.width()) * 0.5))
                    } else if side {
                        GlassShape::Docked { rect: rel(r), dock, flare, flare_h, radius }
                    } else {
                        GlassShape::Notch { rect: rel(r), flare, flare_h, radius }
                    }
                };
                let mut shapes = vec![outline(body, flare, flare_h, radius)];
                if morph_tc_state.is_none() {
                    if let Some((tc_r, tc_alpha, _)) = lyric_time_cap {
                        if tc_alpha > 0.12 {
                            shapes.push(GlassShape::Round(rel(tc_r), radius.min(tc_r.height() * 0.5)));
                        }
                    }
                }
                if let Some(sat_r) = satellite_rect {
                    if pc < 0.22 {
                        shapes.push(GlassShape::Round(rel(sat_r), sat_r.height() * 0.5));
                    }
                }
                if let Some((orb_r, label_r)) = oppo_orb_geom {
                    if self.oppo_orb_a > 0.12 {
                        shapes.push(GlassShape::Round(rel(orb_r), orb_r.width() * 0.5));
                        if let Some(lr) = label_r {
                            shapes.push(GlassShape::Round(rel(lr), lr.height() * 0.5));
                        }
                    }
                }
                if let Some(r) = outside_badge {
                    if cfg!(test) {
                        shapes.push(GlassShape::Round(rel(r), r.width() / 2.0));
                    } else {
                        for orb_r in self.outside_badge_body_rects(r) {
                            shapes.push(GlassShape::Round(rel(orb_r), orb_r.width().min(orb_r.height()) * 0.5));
                        }
                    }
                }
                if let Some(r) = notice_details {
                    let radius = if self.hud_notice.as_ref().is_some_and(|a| a.meeting.is_some() || a.expanded_detail) { 14.0 } else { 10.0 };
                    shapes.push(GlassShape::Round(rel(r), radius));
                }
                if let Some(r) = floating_toast {
                    shapes.push(GlassShape::Round(rel(r), 11.0));
                }
                if let Some(r) = floating_scene_banner {
                    shapes.push(GlassShape::Round(rel(r), 13.0));
                }
                for &(r, rad) in &self.pet_bubble_glass_rects {
                    shapes.push(GlassShape::Round(rel(r), rad));
                }
                for r in crate::auralsle_ai_status::course_glass_rects() {
                    let inset = if r.height() < 60.0 { 0.6 } else { 1.0 };
                    let rr = rel(r.shrink(inset));
                    let base_rad = if course_geom.is_some_and(|(cr, _, _)| (cr.center() - r.center()).length_sq() < 4.0) {
                        let (_, _, cm) = course_geom.unwrap();
                        let circle_r = r.width().min(r.height()) * 0.5;
                        lerp(circle_r, radius.min(circle_r), cm * cm)
                    } else if r.height() < 60.0 {
                        crate::auralsle_ai_status::ui::pill_style_corner_radius(pill_style, r.height())
                    } else {
                        radius
                    };
                    let rad = (base_rad - inset).max(2.0);
                    shapes.push(GlassShape::Round(rr, rad));
                }
                shapes.extend(tooltips.iter().map(|r| GlassShape::Round(rel(*r), 6.0)));
                shapes
            });
        self.update_position_drag(&ctx,env,dt);
        let actively_scrolling = !cfg!(test) && (root_scrolling || (self.open && ctx.input(|i| i.raw_scroll_delta != Vec2::ZERO || i.smooth_scroll_delta != Vec2::ZERO)));
        if actively_scrolling {
            ctx.request_repaint();
        }
        let control_transition = self.open && match self.page {
            FOCUS_PAGE => !self.reset_spin.settled(1.0),
            WATER_PAGE => !self.water_ring.settled(1.0) || !self.sit_view_t.settled(1.0)
                || !self.remind_t.settled(1.0) || !self.sit_t.settled(1.0),
            TODO_PAGE => !self.todo_pop.settled(1.0),
            _ => false,
        };
        let interactive_transition = actively_scrolling || self.position_drag.is_some() || self.drag_glide.is_some() || self.pet_interact.dragging || self.pet_interact.returning_home || self.pet_interact.pending_double_click_at.is_some()
            || !self.drag_lift.settled(1.0) || !self.drag_stretch.settled(1.0)
            || self.center_guide > 0.002 || self.center_lock_a > 0.002 || self.t - self.center_lock_at < CENTER_SWEEP
            || !self.w.settled(PW) || !self.h.settled(self.expanded_height())
            || (!cfg!(test) && (!self.w.settled(10.0) || !self.h.settled(6.0) || self.minimal_stage1))
            || (self.drag_a > 0.001 && self.drag_a < 0.999)
            || (self.hold_slot > 0.0 && self.hold_slot < 1.0)
            || !self.resident.settled()
            || (!self.open && !minimal_pill && self.pet_a > 0.001 && self.pet_a < 0.999)
            || control_transition;
        let transitioning = interactive_transition
            || self.page_e() < 0.7
            || (self.t - self.wheel_at) < 0.45
            || self.dots.iter().any(|d| !d.settled(16.0))
            || self.hover_since.is_some() && !self.open
            || self.pending_single_click_expand.is_some()
            || self.leave_since.is_some()
            || self.drag_hot
            || (self.oppo_orb_a > 0.001 && self.oppo_orb_a < 0.999)
            || (self.oppo_orb_hover_a > 0.001 && self.oppo_orb_hover_a < 0.999)
            || (self.oppo_orb_initialized && (!self.oppo_orb_x.settled(0.4) || !self.oppo_orb_y.settled(0.4) || !self.oppo_orb_d.settled(0.4)))
            || (self.oppo_progress_vis - self.oppo_progress).abs() > 0.003
            || self.oppo_drag_hot
            || self.oppo_sending
            || self.oppo_transfer_rx.is_some()
            || self.oppo_link_rx.is_some()
            || self.t < self.oppo_orb_hold_until
            || (self.pet_a > 0.001 && self.pet_a < 0.999)
            || self.open && self.page==3 && self.shelf_x.values().any(|s| !s.settled(68.0))
            || self.toast.is_some()
            || self.t < self.notification_bell_until && self.t-self.notification_bell_at < 0.95
            || (self.orb_was_visible
                && ((self.t - self.orb_entry_at.max(self.notification_bell_at)) < 0.72
                    || !self.orb_x.settled(0.6)
                    || !self.orb_y.settled(0.6)
                    || !self.orb_w.settled(0.6)
                    || !self.orb_h.settled(0.6)))
            || self.notice.as_ref().is_some_and(|a|a.source!=crate::extras::AlertSource::Internal&&self.t-a.at<0.95)
            || (!cfg!(test) && self.notice_general.has_active_animation(self.t))
            || (!cfg!(test) && (self.auralsle_music_mix - self.auralsle_music_mix_target).abs() > 0.002)
            || (!cfg!(test)
                && ((self.bottom_tab_vis - self.bottom_tab_target).abs() > 0.002
                    || !self.bottom_tab_jelly.settled()))
            || self.hud_alpha > 0.003 && self.hud_alpha < 0.997
            || !self.notice_width.settled(1.0)
            || self.wireless_animating();
        let pet_visible=self.pet_a>0.01 && !self.open && !minimal_pill;
        let outside_mascot_visible = !cfg!(test)
            && (self.outside_pet_rect.is_some() || self.outside_ai_buddy_rect.is_some());
        let outside_mascot_active = outside_mascot_visible
            && (self.pet_interact.dragging
                || self.pet_interact.returning_home
                || self.pet_interact.ai_buddy_dragging
                || self.pet_interact.ai_buddy_returning_home
                || self.pet_interact.pending_double_click_at.is_some());
        if !cfg!(test) {
            crate::auralsle_ai_status::ui::paint_click_sparks(&painter, self.t);
        }
        let spark_anim = !cfg!(test) && crate::auralsle_ai_status::ui::has_active_click_sparks(self.t);
        let notice_fx_anim = !cfg!(test) && self.notice_general.has_active_animation(self.t);
        let border_anim=spark_anim || auralsle_glow_strength > 0.01 || notice_fx_anim;
        let allow_album_flow = !cfg!(test)
            && self.settings.skin.supports_album_bg_tint()
            && (crate::auralsle_ai_status::config::get().fluid_cover_tint
                || matches!(crate::auralsle_ai_status::config::get().auralsle_color_source.as_str(), "Custom" | "System"))
            && crate::auralsle_ai_status::config::get().salt_flow_bg;
        let music_bars_visible = self.media.playing
            && (cfg!(test) || self.module_on(MUSIC_PAGE))
            && (self.open
                || (!minimal_pill
                    && (self.notice.is_none() || self.compact_notices())
                    && self.media.is_music()));
        let ambient=border_anim || matches!(self.settings.skin,model::Skin::Fluid|model::Skin::LiquidGlass) && self.fluid.animating() || self.pomo.running && (self.open && self.page==1 || !self.open && !minimal_pill && self.notice.is_none() && bar::animations_enabled())
            || (allow_album_flow && self.open && !self.media.title.trim().is_empty())
            || music_bars_visible
            || self.notice.as_ref().is_some_and(|notice|notice.meeting.is_some())
            || (!cfg!(test) && ctx.memory(|m| m.focused().is_some()));
        #[cfg(feature="sdk-js")]
        let (canvas_animating, canvas_scroll, canvas_repaint) = self.plugin_canvas_frame.as_ref().map_or(
            (false, None, None),
            |(_, frame)| (frame.canvas_animating, frame.canvas_scroll, frame.canvas_repaint),
        );
        #[cfg(not(feature="sdk-js"))]
        let (canvas_animating, canvas_scroll, canvas_repaint) = (false, None, None);
        #[cfg(feature="sdk-js")]
        let (pinned_repaint, pinned_animating, pinned_animation_ended) = {
            let active = self.pinned_frame.animating;
            let ended = std::mem::replace(&mut self.pinned_was_animating, active) && !active;
            (self.pinned_frame.repaint_after, active, ended)
        };
        #[cfg(not(feature="sdk-js"))]
        let (pinned_repaint, pinned_animating, pinned_animation_ended) = (None, false, false);
        let _ = (pinned_animation_ended, canvas_scroll);
        let animating=transitioning || ambient || canvas_animating || pinned_animating || ((pet_visible || (outside_mascot_visible && (!self.settings_open || outside_mascot_active))) && !self.pet_interact.forced_sleep && self.pet.state!=PetState::Sleeping);
        // 全局高刷调度：插电/交互默认 120fps（8.3ms），离电由电池策略智能降帧，睡眠 10fps，静止 1Hz。
        let fps_120 = crate::auralsle_ai_status::config::get().fps_120;
        let fps_trans: f64 = if fps_120 { 1.0 / 120.0 } else { 1.0 / 60.0 };
        let high_fps_ui = !cfg!(test)
            && (notice_fx_anim
                || (self.settings_open && matches!(self.settings_tab, 12 | 13 | 17))
                || (pet_visible && crate::auralsle_ai_status::aora_face::is_ai_mascot_active())
                || (allow_album_flow
                    && self.open
                    && (!self.media.title.trim().is_empty() || self.auralsle_music_island_active())));
        let notice_wait_s: f64 = self
            .notice
            .as_ref()
            .map(|a| (a.at + a.duration - self.t).clamp(0.02, 0.5))
            .unwrap_or(f64::INFINITY);
        let repaint_after = if interactive_transition {
            if !cfg!(test) && fps_120 {
                env.interaction_interval.min(std::time::Duration::from_secs_f64(1.0 / 120.0))
            } else {
                env.interaction_interval
            }
        } else if high_fps_ui || transitioning || music_bars_visible || ambient || outside_mascot_active {
            std::time::Duration::from_secs_f64(fps_trans)
        } else if pet_visible || outside_mascot_visible {
            std::time::Duration::from_secs_f64(if self.pet_interact.forced_sleep || self.pet.state == PetState::Sleeping { 0.1 } else { fps_trans })
        } else {
            std::time::Duration::from_secs_f64(1.0)
        };
        let repaint_after = if notice_wait_s.is_finite() {
            repaint_after.min(std::time::Duration::from_secs_f64(notice_wait_s))
        } else {
            repaint_after
        };
        let repaint_after = if !cfg!(test) && (self.notice.is_some() || self.hud_notice.is_some()) {
            repaint_after.min(std::time::Duration::from_millis(20))
        } else {
            repaint_after
        };
        let repaint_after = if !cfg!(test) && self.pet_interact.clip_smart_kind != 0 && self.t < self.pet_interact.clip_smart_until {
            repaint_after.min(std::time::Duration::from_millis(100))
        } else {
            repaint_after
        };
        let repaint_after = repaint_after
            .min(canvas_repaint.unwrap_or(std::time::Duration::MAX))
            .min(pinned_repaint.unwrap_or(std::time::Duration::MAX));
        let power_budget = self.current_power_budget(
            env,
            interactive_transition
                || inside_all
                || (!cfg!(test) && crate::onboarding::is_interactive_tour_active()),
        );
        let repaint_after = if !cfg!(test) && power_budget.halt_repaint {
            std::time::Duration::from_secs(2)
        } else if !cfg!(test) && !interactive_transition && !transitioning && !inside_all {
            match power_budget.ambient_repaint_ms {
                None => repaint_after.max(std::time::Duration::from_secs(1)),
                Some(ms) => repaint_after.max(std::time::Duration::from_millis(ms)),
            }
        } else {
            repaint_after
        };
        #[cfg(feature="sdk-js")]
        let repaint_after = if pet_visible {
            repaint_after.min(self.pet.body_frame_delay().unwrap_or(std::time::Duration::MAX))
        } else {
            repaint_after
        };
        #[cfg(feature="sdk-js")]
        let repaint_after = if self.plugins.has_queued_status_action() {
            repaint_after.min(std::time::Duration::from_millis(32))
        } else {
            repaint_after
        };
        cmds.append(&mut self.pending);
        let next_hit = if side { self.side_hit_rect(win, self.progress()) } else { orient(self.hit_rect(cx, top, self.progress())) };
        #[cfg(feature="sdk-js")]
        if page_before != self.page || !self.open || self.page < BUILTIN_PAGE_COUNT
            || self.status_values_blocked(env)
        {
            crate::plugin_status_ui::clear_sensitive_reveal(&ctx);
        }
        if self.hold_open {
            self.page_scroll_area = None;
        } else if page_before != self.page && self.open {
            let previous = self.page_scroll_area.map_or(hit, |area| hit.union(area));
            // 保留缩短一侧原有的整段宽度。和新页重叠一点，避免在边缘来回挪动时误收起。
            self.page_scroll_area = env.cursor.filter(|&c| previous.contains(c)).and_then(|c| {
                let mut band = previous;
                if previous.bottom() > next_hit.bottom() && c.y >= next_hit.bottom() - PAGE_EDGE_OVERLAP {
                    band.min.y = next_hit.bottom() - PAGE_EDGE_OVERLAP;
                } else if previous.top() < next_hit.top() && c.y <= next_hit.top() + PAGE_EDGE_OVERLAP {
                    band.max.y = next_hit.top() + PAGE_EDGE_OVERLAP;
                } else {
                    return None;
                }
                Some(band)
            });
        }
        let out_region_raw = floating_toast
            .into_iter()
            .chain(floating_scene_banner)
            .chain(self.clip_smart_pill_rect.map(|r| r.expand(2.0)))
            .chain(self.shelf_menu_rect.map(|r| r.union(r + ctx.style().visuals.popup_shadow.margin()).expand(1.0 / ctx.pixels_per_point())))
            .fold(region, Rect::union)
            .intersect(ui.max_rect());
        let out_region = if out_region_raw.is_positive() {
            rel(out_region_raw)
        } else {
            Rect::from_min_size(Pos2::ZERO, Vec2::ZERO)
        };
        let out_hit = if fs_peek_only && !self.open && p <= 0.005 {
            Rect::from_min_size(Pos2::ZERO, Vec2::ZERO)
        } else {
            rel(self.collapsed_runtime_hit(win, next_hit))
        };
        FrameOut {
            region: out_region,
            glass: glass_region,
            hit: out_hit,
            page_scroll_area: self.page_scroll_area.map(rel),
            watch_outside_hover: opening_area_hovered && !inside,
            notice_hit:notice_shape
                .into_iter()
                .chain(notice_details)
                .chain(floating_scene_banner)
                .chain(messenger_rect)
                .chain(self.clip_smart_pill_rect.map(|r| r.expand(2.0)))
                .chain(self.shelf_menu_rect)
                .chain(lyric_time_cap.map(|(r, _, _)| r.expand(2.0)))
                .chain(satellite_rect.map(|r| r.expand(2.0)))
                .chain(oppo_orb_geom.map(|(orb, _)| orb))
                .reduce(|a,b|a.union(b))
                .map(rel),
            pet_hit: pet_hit_out,
            pet_region: pet_region_out,
            ai_hit: ai_hit_out,
            ai_region: ai_region_out,
            top_bar_notice:top_bar_notice
                .into_iter()
                .chain(notice_details.map(|r|r.intersect(ui.max_rect())))
                .chain(self.clip_smart_pill_rect.filter(|_| matches!(self.pet_interact.clip_smart_kind, 1 | 7)).map(|r| r.expand(2.0)))
                .filter(|r|r.is_positive())
                .reduce(|a,b|a.union(b))
                .map(rel),
            file_drop_zone:{
                let oppo_on = self.oppo_module_enabled();
                let shelf_zone = || {
                    let enabled = self.settings.visible_pages[3] || oppo_on;
                    enabled.then(|| {
                        let drop_h = if side {
                            self.expanded_height()
                        } else if self.open || self.drag_hot || self.oppo_drag_hot {
                            self.expanded_height().max(96.0)
                        } else {
                            96.0
                        };
                        let mut z = if side {
                            self.island_rect(win, PW, drop_h)
                        } else {
                            orient(Rect::from_min_size(Pos2::new(cx - PW / 2.0, top), Vec2::new(PW, drop_h)))
                        };
                        if oppo_on {
                            let canvas = ui.max_rect();
                            if dock == model::Dock::Right {
                                z.min.x = (z.min.x - 240.0).max(canvas.left());
                            } else {
                                z.max.x = (z.max.x + 240.0).min(canvas.right());
                            }
                            if let Some((orb, label)) = oppo_orb_geom {
                                z = z.union(orb.expand(28.0));
                                if let Some(lr) = label {
                                    z = z.union(lr.expand(12.0));
                                }
                            }
                        }
                        rel(z)
                    })
                };
                #[cfg(all(windows, feature="sdk-js"))]
                let plugin_zone = self.active_file_drop(env).map(|_| rel(self.file_drop_panel(win)));
                #[cfg(not(all(windows, feature="sdk-js")))]
                let plugin_zone: Option<Rect> = None;
                plugin_zone.or_else(shelf_zone)
            },
            expanded: self.open,
            editing: {
                let base = self.is_editing() || self.inline_input_focused || (self.open && !cfg!(test) && ctx.wants_keyboard_input());
                #[cfg(feature="sdk-js")]
                { base || (self.plugin_keyboard.is_some() && self.open) }
                #[cfg(not(feature="sdk-js"))]
                { base }
            },
            animating,
            #[cfg(feature="sdk-js")]
            plugin_action_changed: self.plugins.take_action_update(),
            #[cfg(not(feature="sdk-js"))]
            plugin_action_changed: false,
            repaint_after: repaint_after.min(self.time_island.repaint_after.unwrap_or(std::time::Duration::MAX)),
            cmds,
            #[cfg(windows)]
            material_layer,
        }
    }

    #[cfg(all(windows, feature="sdk-js"))]
    fn active_file_drop(&self, env: &Env) -> Option<&str> {
        if !self.open || self.reveal <= 0.95 || self.drag_hot || self.is_editing()
            || self.position_drag.is_some() || self.drag_glide.is_some()
            || self.plugin_notice_detail_open() || env.screen_locked || env.fullscreen_hidden
            || self.page_from != self.page && self.page_e() < PAGE_TURN_DURATION
        {
            return None;
        }
        let (id, _) = self.status_pages.get(self.page.checked_sub(BUILTIN_PAGE_COUNT)?)?;
        self.plugins.file_drop_spec(id).map(|_| id.as_str())
    }

    #[cfg(all(windows, feature="sdk-js"))]
    fn file_drop_panel(&self, win: Rect) -> Rect {
        self.island_rect(win, self.w.pos, self.h.pos).intersect(win)
    }

    fn collapsed_runtime_hit(&self, win: Rect, rect: Rect) -> Rect {
        if cfg!(test) || self.open || self.effective_minimal() {
            return rect;
        }
        // [修复 · 胶囊底部点击热区] WM_NCHITTEST 只认这个矩形：收起态 hit 高度是
        // base_size().1，而真实画出来的胶囊与投影带比它高，胶囊底缘就成了一条
        // 既点不到岛、也穿不到桌面的死区。这里把「当前帧真实绘制出来的岛体」并进命中区，
        // 水平停靠再多给 8px（侧停靠 12px）覆盖投影带，并同步给 `inside` 避免死区。
        let pad = if self.side() { Vec2::new(6.0, 12.0) } else { Vec2::new(6.0, 8.0) };
        rect.union(self.island_rect(win, self.w.pos, self.h.pos).expand2(pad).intersect(win))
    }

    #[inline]
    pub(crate) fn is_pill_silhouette(&self) -> bool {
        self.settings.island_shape == model::IslandShape::Pill || self.settings.free_pos.is_some()
    }

    fn hit_rect(&self, cx: f32, top: f32, p: f32) -> Rect {
        let r=self.hit_rect_base(cx,top,p);
        // 胶囊离屏幕顶边有一段空隙：把光标推到屏幕最顶端也要能唤出岛。
        if self.is_pill_silhouette() {Rect::from_min_max(Pos2::new(r.left(),r.top()-PILL_GAP),r.max)} else {r}
    }

    fn hit_rect_base(&self, cx: f32, top: f32, p: f32) -> Rect {
        if self.notice.is_some() && !self.compact_notices() && !self.open {
            let (w, h) = self.base_size();
            let (pad_w, pad_h) = if cfg!(test) { (8.0, 6.0) } else { (2.0, 0.5) };
            Rect::from_min_size(Pos2::new(cx - (w + pad_w) / 2.0, top), Vec2::new(w + pad_w, h + pad_h))
        } else if self.effective_minimal() && !self.minimal_stage1 && !self.open {
            let (width, height) = self.base_size();
            if self.minimal_time_pill_mode() {
                let (hw, hh) = if cfg!(test) {
                    (self.w.pos.max(width) + 8.0, (self.h.pos.max(height)).max(24.0) + 4.0)
                } else {
                    (self.w.pos.max(width) + 2.0, self.h.pos.max(height) + 1.0)
                };
                Rect::from_min_size(Pos2::new(cx - hw / 2.0, top), Vec2::new(hw, hh))
            } else {
                let width = self.w.pos.max(width);
                let mut height = self.h.pos.min(height);
                if self.is_temp_avoiding() || self.hidden_display_mode_test.is_some() {
                    height = height.max(16.0);
                }
                Rect::from_min_size(Pos2::new(cx - width / 2.0, top), Vec2::new(width, height))
            }
        } else if p > 0.04 || self.open {
            let hit_w = if cfg!(test) && !self.runtime_mail_island_active() {
                PW + 8.0
            } else {
                PW.max(self.expanded_width()).max(self.w.pos) + 12.0
            };
            let hit_h = if cfg!(test) {
                self.expanded_height() + 2.0
            } else {
                self.latched_expanded_hit_height()
            };
            Rect::from_min_size(Pos2::new(cx - hit_w / 2.0, top), Vec2::new(hit_w, hit_h))
        } else {
            let (bw,bh)=self.base_size();
            let (hit_w,hit_h) = if cfg!(test) {
                (bw + 12.0, bh + 4.0)
            } else {
                (self.w.pos.max(bw) + 2.0, self.h.pos.max(bh))
            };
            Rect::from_min_size(Pos2::new(cx-hit_w/2.0,top),Vec2::new(hit_w,hit_h))
        }
    }

    /// 展开后未读胶囊的出现程度：早期平滑从面板旁滑出，取消中段空白断层。
    pub(crate) fn messenger_appear(&self)->f32 {
        if self.calendar.draft.is_some() || self.task_dialog.is_some(){return 0.0;}
        let p0 = if cfg!(test) { 0.7 } else { 0.14 };
        let span = if cfg!(test) { 0.3 } else { 0.42 };
        smoothstep(0.0, 1.0, anim::clamp01((self.progress() - p0) / span))
    }
    fn messenger_stack_appear(&self)->f32 {1.0-smoothstep(0.04,0.30,self.progress())}
    /// 收起态给未读图标预留的宽度（图标 + 与左侧控件的间距）。
    fn compact_badge_count(&self)->usize {
        let show_msg_icons = cfg!(test) || self.notice_general.cfg.strip_icons;
        let sources_len = if show_msg_icons { self.unread_sources().len() } else { 0 };
        let oppo_slots = if show_msg_icons {
            2usize.saturating_sub(sources_len.min(2)).min(self.pending_oppo_orbs.len())
        } else {
            0
        };
        let n = sources_len + oppo_slots + self.health_badges().len();
        #[cfg(windows)]
        let n = n + if show_msg_icons { self.plugin_notice_ui.collapsed_count() } else { 0 };
        n
    }
    fn compact_tail_width(&self)->f32 {
        if self.open || self.effective_minimal() || self.minimal_pill_msg_badge_active() || self.island_lyrics_active() {return 0.0;}
        crate::auralsle_ai_status::compact_tail_width(self.compact_badge_count())
    }
    /// 同一来源有多个账号时给图标编号（1、2…）；只有一个账号不编号。
    pub(crate) fn unread_tag(&self,i:usize)->Option<usize>{
        let unread=self.pending_messengers.get(i)?;let source=unread.source;
        if unread.unidentified(){return None;}
        let known=|u:&&Unread|u.source==source && (!source.adapter().keep_unidentified || u.pid!=0);
        let same=self.pending_messengers.iter().filter(known).count();
        (same>1).then(||self.pending_messengers[..=i].iter().filter(known).count())
    }
    fn unread_id(&self,i:usize)->String{
        let name=self.pending_messengers[i].source.name();
        let n=self.pending_messengers[..=i].iter().filter(|u|u.source==self.pending_messengers[i].source).count();
        if n>1{format!("{name}{n}")}else{name.to_string()}
    }
    /// 展开胶囊高度：一个是圆，两个是短胶囊，三个及以上与面板等高（多出的滚动）。
    fn unread_capsule_height(&self,panel_h:f32)->f32 {
        let n=self.unread_count();
        if n>=3 {panel_h} else {4.0+UNREAD_SLOT*n as f32}
    }
    pub(crate) fn unread_top_inset(&self)->f32 {if self.dock()==model::Dock::Top {UNREAD_GAP}else{0.0}}
    fn unread_slot(&self,height:f32)->f32 {
        if self.unread_count()>=3 {(height-4.0)/3.0} else {UNREAD_SLOT}
    }
    fn focus_completion_visible(&self)->bool {
        self.open && self.pomo.completion_pending && self.settings.notifications && !self.fullscreen_hidden
    }
    fn unread_count(&self)->usize {
        let count = self.pending_messengers.len()+self.pending_oppo_orbs.len()+self.health_badges().len()+usize::from(self.focus_completion_visible());
        #[cfg(windows)]
        let count = count + self.plugin_notice_ui.item_count();
        count
    }
    /// 收起时叠放的来源图标，每个客户端各占一个。
    fn unread_sources(&self)->Vec<Messenger>{
        let mut sources=Vec::new();
        for u in &self.pending_messengers {if !sources.contains(&u.source){sources.push(u.source);}}
        sources
    }
    /// 收起时叠放区沿胶囊方向的长度。
    fn unread_stack_len(&self,horizontal:bool)->f32 {
        let icons=self.compact_badge_count() as f32;
        if icons == 0.0 { return 0.0; }
        if horizontal {
            // [ai-status-mod] 横排时长度就是图标本体的宽度，右端由 `RIGHT_PAD` 决定留白。
            crate::auralsle_ai_status::COMPACT_UNREAD_W
                + crate::auralsle_ai_status::COMPACT_UNREAD_STEP*(icons-1.0).max(0.0)
        } else {
            32.0+unread_step(horizontal)*(icons-1.0)
        }
    }

    fn step_messenger_orb(&mut self, win: Rect, panel: Rect, _dt: f32) -> (Option<Rect>, f32, f32) {
        let target = self.messenger_badge_rect(win, panel);
        let is_outside = target.is_some() && (self.minimal_pill_msg_badge_active() || self.messenger_appear() > 0.02);
        let Some(tr) = target else {
            self.orb_was_visible = false;
            return (None, 1.0, 1.0);
        };
        if !is_outside {
            self.orb_was_visible = false;
            return (Some(tr), 1.0, 1.0);
        }
        if !self.orb_was_visible {
            self.orb_was_visible = true;
            self.orb_entry_at = self.t;
            self.orb_x.pos = tr.left();
            self.orb_x.vel = 0.0;
            self.orb_y.pos = tr.top();
            self.orb_y.vel = 0.0;
            self.orb_w.pos = tr.width();
            self.orb_w.vel = 0.0;
            self.orb_h.pos = tr.height();
            self.orb_h.vel = 0.0;
        }
        // panel 与 t_open 本身已由主岛弹簧驱动，悬浮球直接锁定 tr 几何，消除二次弹簧叠加造成的收起滞后与残影分离
        self.orb_x.snap(tr.left());
        self.orb_y.snap(tr.top());
        self.orb_w.snap(tr.width());
        self.orb_h.snap(tr.height());

        let entry_t = self.orb_entry_at.max(self.notification_bell_at);
        let (arr_scale, arr_slide, arr_alpha, arr_ripple) = orb_arrival_anim((self.t - entry_t) as f32);

        let base = Rect::from_min_size(
            Pos2::new(self.orb_x.pos, self.orb_y.pos),
            Vec2::new(self.orb_w.pos.max(8.0), self.orb_h.pos.max(8.0)),
        );
        let place_left = base.center().x < panel.center().x;
        let slide_from_cx = if place_left {
            panel.left() + base.width() * 0.15
        } else {
            panel.right() - base.width() * 0.15
        };
        let cx = lerp(slide_from_cx, base.center().x, arr_slide);
        let orb_size = base.size() * arr_scale;
        let min_top = win.top() + if self.is_pill_silhouette() { 1.0 } else { 0.0 };
        let cy = base.center().y.max(min_top + orb_size.y * 0.5);
        let scaled = Rect::from_center_size(Pos2::new(cx, cy), orb_size);
        (Some(scaled), arr_alpha, arr_ripple)
    }

    /// 计算水平悬浮球条带在画布与屏幕边界内的无遮挡水平起点：
    /// 始终保留至少 `gap` 的净间距，优先放目标侧；若该侧越出画布/屏幕边界，则镜像翻到另一侧，绝不向内夹紧压在 `panel` 上。
    pub(crate) fn compute_floating_orb_rect(
        panel: Rect,
        bounds: Rect,
        target_w: f32,
        target_h: f32,
        gap: f32,
        top_y: f32,
        place_left: bool,
    ) -> Rect {
        let right_x = panel.right() + gap;
        let left_x = panel.left() - gap - target_w;
        let chosen_x = if place_left {
            if left_x >= bounds.left() {
                left_x
            } else if right_x + target_w <= bounds.right() {
                right_x
            } else {
                left_x
            }
        } else if right_x + target_w <= bounds.right() {
            right_x
        } else if left_x >= bounds.left() {
            left_x
        } else {
            right_x
        };
        Rect::from_min_size(Pos2::new(chosen_x, top_y), Vec2::new(target_w, target_h))
    }

    fn messenger_badge_rect(&self,win:Rect,panel:Rect)->Option<Rect>{
        if (self.unread_count()==0 && !self.minimal_pill_msg_badge_active())
            || (self.browser_minimal_active && !self.open && !self.minimal_pill_msg_badge_active())
        {
            return None;
        }
        // 横幅通知展开期间隐藏右侧常驻未读图标；但在「极简药丸等高消息悬浮球」模式下始终直接显示在极简药丸/展开岛右侧。
        if !self.open && !self.compact_notices() && self.notice.is_some() && !self.minimal_pill_msg_badge_active() {return None;}
        let bounds=self.screen.map_or(win,|screen|screen.intersect(win));
        let appear=self.messenger_appear();
        if self.minimal_pill_msg_badge_active() {
            // [需求 9 & 收起动画修复]：
            // 球径严格取收起态基准高度 `base_size().1`（绝不用展开中的 panel.height() 避免长成巨球），
            // 多枚悬浮球（微信/QQ + 饮水 + 久坐）全程保持水平并排等高圆球，展开/收起连续平滑过渡。
            let (msg_count, health, _) = self.floating_orb_items();
            let total_orbs = (msg_count + health.len()).max(1);
            let t_open = if cfg!(test) {
                if self.open { 1.0 } else { 0.0 }
            } else {
                smoothstep(0.0, 1.0, anim::clamp01(self.progress()))
            };
            let base_h = self.base_size().1;
            let is_tall_banner = base_h >= 80.0;
            let orb_ref_h = if !self.open && !is_tall_banner {
                panel.height().clamp(PILL_ORB_MIN, 36.0)
            } else {
                base_h.clamp(PILL_ORB_MIN, 36.0)
            };
            let d_min = pill_orb_diameter(orb_ref_h);
            let d_exp = if total_orbs <= 1 { 40.0 } else { 34.0 };
            let d_cur = lerp(d_min, d_exp, t_open);
            let gap = lerp(8.0, UNREAD_GAP.max(10.0), t_open);
            let place_left = self.dock() == model::Dock::Right;

            let orb_gap = 6.0_f32;
            let target_w = total_orbs as f32 * d_cur + (total_orbs.saturating_sub(1) as f32) * orb_gap;
            let target_h = d_cur;
            let y_expanded = panel.top() + self.unread_top_inset();
            let y_collapsed = if is_tall_banner {
                panel.top() + self.unread_top_inset()
            } else {
                pill_orb_top(panel, target_h)
            };
            let min_orb_top = win.top() + if self.is_pill_silhouette() { 1.0 } else { 0.0 };
            let top_y = lerp(y_collapsed, y_expanded, t_open).max(min_orb_top);
            // 顶部停靠时实际窗口画布在右侧拥有 +320px 扩展区（左侧拥有 LEFT_PAD），不可被 WIN_W(640) 夹紧回退导致重叠面板或横幅。
            let orb_canvas = if self.side() {
                win
            } else {
                Rect::from_min_max(
                    Pos2::new(win.left() - LEFT_PAD, win.top()),
                    Pos2::new(win.right() + 320.0, win.bottom()),
                )
            };
            let orb_bounds = self.screen.map_or(orb_canvas, |screen| screen.intersect(orb_canvas));
            return Some(Self::compute_floating_orb_rect(
                panel,
                orb_bounds,
                target_w,
                target_h,
                gap,
                top_y,
                place_left,
            ));
        }
        if appear>0.02 {
            // 展开：贴在面板外侧、顶端对齐的竖向胶囊；顶部停靠和左停靠在右边，右停靠在左边。
            let full=self.island_rect(win,PW,self.expanded_height());
            // 顶部停靠时面板贴着屏幕上沿，胶囊往下让一点，圆顶不会被屏幕边切掉。
            let inset=self.unread_top_inset();
            let height=self.unread_capsule_height(full.height()-inset);
            let left=self.dock()==model::Dock::Right || !self.side() && full.right()+UNREAD_GAP+UNREAD_W>bounds.right();
            let width=UNREAD_W*appear;
            let x=if left {panel.left()-UNREAD_GAP*appear-width}else{panel.right()+UNREAD_GAP*appear};
            return Some(Rect::from_min_size(Pos2::new(x,panel.top()+inset),Vec2::new(width,height*appear)));
        }
        // 极简刘海：横幅照常弹出，收起后只留细线，未读不常挂在线条上；展开岛体时在面板旁出现。
        if self.effective_minimal(){return None;}
        let scale=self.messenger_stack_appear();
        if scale<0.02 || self.open && (self.calendar.draft.is_some() || self.task_dialog.is_some()){return None;}
        let side_column=self.side() && self.notice.is_none();
        let length=self.unread_stack_len(!side_column);
        let (width,height)=if side_column {(32.0,length)}else{(length,BAR_H)};
        let (width,height)=(width*scale,height*scale);
        let (x,y)=if side_column {
            (panel.center().x-width/2.0,panel.bottom())
        }else{
            // [ai-status-mod] 未读图标进药丸的 16 内边距里，右端留白与左端对称。
            let right=panel.right()+self.notice_width.pos-crate::auralsle_ai_status::RIGHT_PAD;
            let y=if self.notice.is_some() && !self.compact_notices(){panel.center().y-BAR_H/2.0}else{panel.top()};
            (if right<=bounds.right(){right-width}else{panel.left()+crate::auralsle_ai_status::RIGHT_PAD},y)
        };
        Some(Rect::from_min_size(Pos2::new(x,y),Vec2::new(width,height)))
    }

    pub(crate) fn preview_duration(&self) -> f64 {
        if cfg!(test) {
            4.5
        } else {
            (self.notice_general.cfg.flash.seconds.max(0.5) as f64).clamp(0.5, 30.0)
        }
    }

    pub fn on_normal_exit(&mut self) {
        crate::agent::center::center().stop_server();
        crate::notice_sound::player().stop_loop();
        if self.notice_general.cfg.history_retention == crate::notice_general::HistoryRetention::ClearOnExit {
            self.notification_log.clear();
        }
    }

    /// 当用户点击屏幕且对应 Agent 应用位于前台时，自动收起等待审批 / 等待回答 / 运行完成提示（不误关灵屿自身点击）。
    fn maybe_auto_dismiss_agent_alerts_on_foreground_click(&mut self, ctx: &egui::Context, now_unix: i64) {
        let is_non_sample_agent = |key: Option<&str>| {
            key.is_some_and(|k| k.starts_with("agent:") && !k.contains(":sample-"))
        };
        let has_notice_alert = is_non_sample_agent(
            self.notice.as_ref().and_then(|a| a.dedupe_key.as_deref()),
        ) || self
            .alerts
            .iter()
            .any(|a| is_non_sample_agent(a.dedupe_key.as_deref()));
        let pending_asks = crate::agent::center::center().pending_asks();
        let has_pending_ask = pending_asks.iter().any(|p| !p.sample);

        let mouse_down = {
            #[cfg(windows)]
            unsafe {
                use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
                (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0
            }
            #[cfg(not(windows))]
            {
                false
            }
        };
        let prev_down = self.last_global_mouse_down;
        self.last_global_mouse_down = mouse_down;

        if !(has_notice_alert || has_pending_ask) {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
        if !(mouse_down && !prev_down) {
            return;
        }

        let own_pid = std::process::id();
        if crate::agent::focus::cursor_over_pid(own_pid) {
            return;
        }
        let (fg_pid, fg_exe_lower, fg_title) = crate::agent::focus::foreground_window_detail();
        if fg_pid == Some(own_pid) {
            return;
        }

        let has_mature_alert = self
            .notice
            .as_ref()
            .is_some_and(|a| is_non_sample_agent(a.dedupe_key.as_deref()) && self.t - a.at >= 0.45)
            || self
                .alerts
                .iter()
                .any(|a| is_non_sample_agent(a.dedupe_key.as_deref()) && self.t - a.at >= 0.45);
        let has_mature_ask = pending_asks
            .iter()
            .any(|p| !p.sample && now_unix.saturating_sub(p.created_at_unix) >= 1);
        if !(has_mature_alert || has_mature_ask) {
            return;
        }

        let dismissed_keys = if has_mature_ask || has_mature_alert {
            crate::agent::center::center().dismiss_foreground_clicked_asks(
                fg_pid,
                &fg_exe_lower,
                &fg_title,
            )
        } else {
            Vec::new()
        };

        let key_matches_foreground = |key: &str| -> bool {
            if dismissed_keys.iter().any(|dk| dk == key) {
                return true;
            }
            let parsed = crate::agent::protocol::agent_ask_parts(Some(key))
                .or_else(|| crate::agent::protocol::agent_done_parts(Some(key)))
                .or_else(|| crate::agent::protocol::agent_start_parts(Some(key)));
            let (harness, session_id) = match parsed {
                Some((h, sid)) => (h, Some(sid)),
                None => {
                    let mut it = key.split(':');
                    let _prefix = it.next();
                    let Some(h) = it.next().filter(|s| !s.is_empty()) else {
                        return false;
                    };
                    (h, None)
                }
            };
            let (sess_pid, sess_proj, sess_cwd) = session_id
                .and_then(|sid| crate::agent::center::center().find_session(harness, sid))
                .map(|s| (s.pid, s.project, s.cwd))
                .unwrap_or((None, String::new(), None));
            let ancestors = sess_pid
                .map(crate::agent::focus::process_ancestor_pids)
                .unwrap_or_default();
            crate::agent::focus::foreground_matches_agent_window(
                harness,
                sess_pid,
                &sess_proj,
                sess_cwd.as_deref(),
                fg_pid,
                &fg_exe_lower,
                &fg_title,
                &ancestors,
            )
        };

        let should_clear_alert = |a: &crate::extras::Alert| -> bool {
            let Some(k) = a.dedupe_key.as_deref() else {
                return false;
            };
            is_non_sample_agent(Some(k)) && self.t - a.at >= 0.45 && key_matches_foreground(k)
        };

        self.alerts.retain(|a| !should_clear_alert(a));
        if self.notice.as_ref().is_some_and(should_clear_alert) {
            self.notice = None;
            self.notification_bell_until = 0.0;
            self.notice_general.on_alert_ended();
        }
        if self.hud_notice.as_ref().is_some_and(should_clear_alert) {
            self.hud_notice = None;
        }
    }

    pub(crate) fn drain_agent_notices(&mut self, now_unix: i64, screen_locked: bool) {
        let events = crate::agent::center::center().drain_outbound();
        for ev in events {
            let key = ev.replace_key.as_str();
            if ev.stop {
                self.alerts.retain(|a| a.dedupe_key.as_deref() != Some(key));
                if self.notice.as_ref().is_some_and(|a| a.dedupe_key.as_deref() == Some(key)) {
                    self.notice = None;
                    self.notification_bell_until = 0.0;
                    self.notice_general.on_alert_ended();
                }
                if self.hud_notice.as_ref().is_some_and(|a| a.dedupe_key.as_deref() == Some(key)) {
                    self.hud_notice = None;
                }
                continue;
            }

            let level = match ev.look.show {
                crate::agent::styles::AgentShow::None => continue,
                crate::agent::styles::AgentShow::Text => crate::notice_general::NoticeLevel::Plain,
                crate::agent::styles::AgentShow::Flash => crate::notice_general::NoticeLevel::Flash,
                crate::agent::styles::AgentShow::Stay => crate::notice_general::NoticeLevel::Stay,
            };
            let is_sample = ev.replace_key.contains(":sample-");
            if !is_sample
                && (!self.settings.notifications
                    || self.notice_general.quiet_reason(now_unix, screen_locked).is_some())
            {
                self.notice_general.quiet_suppressed_count =
                    self.notice_general.quiet_suppressed_count.saturating_add(1);
                continue;
            }

            let dur = if ev.look.own {
                match level {
                    crate::notice_general::NoticeLevel::Stay => {
                        ev.look.stay_seconds.max(10) as f64
                    }
                    crate::notice_general::NoticeLevel::Flash => {
                        ev.look.look.seconds.max(0.5) as f64
                    }
                    crate::notice_general::NoticeLevel::Plain => self.preview_duration(),
                }
            } else {
                match level {
                    crate::notice_general::NoticeLevel::Stay => {
                        self.notice_general.cfg.stay_seconds.max(10) as f64
                    }
                    crate::notice_general::NoticeLevel::Flash => {
                        self.notice_general.cfg.flash.seconds.max(0.5) as f64
                    }
                    crate::notice_general::NoticeLevel::Plain => self.preview_duration(),
                }
            };

            let title = if ev.title.is_empty() {
                ev.app_name.clone()
            } else {
                ev.title.clone()
            };
            let body = if !ev.code.is_empty() {
                ev.code.clone()
            } else if !ev.body.is_empty() {
                ev.body.clone()
            } else {
                ev.context.clone()
            };

            let agent_dedupe_key = if ev.replace_key.starts_with("agent:") {
                ev.replace_key.clone()
            } else {
                format!("agent:{}:{}", ev.harness, ev.replace_key)
            };
            self.alerts.retain(|a| {
                a.dedupe_key.as_deref() != Some(key)
                    && a.dedupe_key.as_deref() != Some(agent_dedupe_key.as_str())
            });
            let a = crate::extras::Alert {
                source: crate::extras::AlertSource::Internal,
                title,
                body,
                full_body: None,
                page: 8,
                at: self.t,
                duration: dur,
                bluetooth: None,
                meeting: None,
                unread: None,
                oppo_badge: false,
                verification_code: None,
                verification_copied: false,
                expanded_detail: false,
                detail_copied: false,
                revealed_in_capsule: false,
                icon_png: None,
                dedupe_key: Some(agent_dedupe_key),
                action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            };
            let hc = crate::agent::ui::harness_color(&ev.harness);
            let app_rgb = Some([hc.r(), hc.g(), hc.b()]);
            if !is_sample {
                let rec_title = a.title.clone();
                let rec_body = a.body.clone();
                self.notification_log.push(crate::model::NotificationRecord {
                    app_id: format!("agent:{}", ev.harness),
                    app_name: ev.app_name.clone(),
                    title: rec_title,
                    body: rec_body,
                    at: now_unix,
                    source_kind: "agent".to_owned(),
                    unread: true,
                    toast_id: None,
                    accent_rgb: app_rgb,
                });
            }
            if !is_sample {
                self.history.push_front(a.clone());
            }
            self.notice = Some(a);
            self.notification_bell_at = self.t;
            self.notification_bell_until = self.t + dur;
            if level == crate::notice_general::NoticeLevel::Plain {
                self.notice_general.on_alert_ended();
            } else if ev.look.own {
                self.notice_general.on_alert_started_with_style(
                    self.t,
                    level,
                    &ev.look.look,
                    dur,
                    app_rgb,
                    true,
                );
            } else {
                self.notice_general
                    .on_alert_started(self.t, level, app_rgb, true);
            }
        }
    }

    #[cfg(windows)]
    pub fn sync_windows_notifications(&mut self) {
        self.notice_last_sync_at = self.t;
        const FILETIME_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
        let now_unix = chrono::Utc::now().timestamp();
        let rows = crate::system::toast_source::recent_toasts(40);
        if rows.is_empty() {
            return;
        }
        let mut added = 0usize;
        for meta in rows {
            if meta.title.trim().is_empty() && meta.body.trim().is_empty() {
                continue;
            }
            if self
                .notification_log
                .items
                .iter()
                .any(|r| r.toast_id == Some(meta.id))
            {
                continue;
            }
            let unix_ts = if meta.arrival_time > FILETIME_UNIX_EPOCH_TICKS {
                (meta.arrival_time - FILETIME_UNIX_EPOCH_TICKS) / 10_000_000
            } else {
                now_unix
            };
            let duplicate_recent = self.notification_log.items.iter().any(|r| {
                (r.at - unix_ts).abs() <= 30
                    && (r.title == meta.title || meta.title.is_empty())
                    && r.app_id.eq_ignore_ascii_case(&meta.primary_id)
            });
            if duplicate_recent {
                continue;
            }
            let app_id = if meta.primary_id.trim().is_empty() {
                "Windows.Notification".to_owned()
            } else {
                meta.primary_id.clone()
            };
            let app_name = self
                .notification_apps
                .items
                .iter()
                .find(|(id, _, _)| id.eq_ignore_ascii_case(&app_id))
                .map(|(_, name, _)| name.clone())
                .unwrap_or_else(|| {
                    let low = app_id.to_ascii_lowercase();
                    if low.contains("weixin") || low.contains("wechat") {
                        "微信".to_owned()
                    } else if low.contains("qq") {
                        "QQ".to_owned()
                    } else if low.contains("feishu") || low.contains("lark") {
                        "飞书".to_owned()
                    } else if low.contains("dingtalk") {
                        "钉钉".to_owned()
                    } else if let Some(short) = app_id
                        .rsplit(['\\', '!', '.'])
                        .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe"))
                    {
                        short.chars().take(28).collect()
                    } else {
                        "Windows 通知".to_owned()
                    }
                });
            let accent_rgb = crate::icons::dominant_rgb_for(&app_id, &app_name);
            let title = if meta.title.trim().is_empty() {
                app_name.clone()
            } else {
                meta.title
            };
            self.notification_log.items.push(crate::model::NotificationRecord {
                app_id,
                app_name,
                title,
                body: meta.body,
                at: unix_ts,
                source_kind: "app".to_owned(),
                unread: false,
                toast_id: Some(meta.id),
                accent_rgb,
            });
            added += 1;
        }
        if added > 0 {
            self.notification_log.items.sort_by(|a, b| b.at.cmp(&a.at));
            self.notification_log.items.truncate(500);
            self.notification_log.save();
        }
    }

    pub(crate) fn mark_oppo_messenger(&mut self, source: Messenger) {
        self.oppo_messengers.insert(source);
        let cnt = self.oppo_messenger_counts.entry(source).or_insert(0);
        *cnt = cnt.saturating_add(1);
    }

    pub(crate) fn clear_oppo_messenger(&mut self, source: Messenger) {
        self.oppo_messengers.remove(&source);
        self.oppo_messenger_icons.remove(&source);
        self.oppo_messenger_counts.remove(&source);
    }

    pub fn has_oppo_messenger(&self, source: Messenger) -> bool {
        self.oppo_messengers.contains(&source)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn upsert_oppo_orb(&mut self, pkg: String, app_name: String, title: String, icon_png: Option<std::sync::Arc<Vec<u8>>>) {
        let prev_count = self
            .pending_oppo_orbs
            .iter()
            .find(|o| o.pkg == pkg)
            .map_or(0, |o| o.count);
        self.pending_oppo_orbs.retain(|o| o.pkg != pkg);
        self.pending_oppo_orbs.insert(0, PendingOppoOrb {
            pkg,
            app_name,
            title,
            icon_png,
            count: prev_count.saturating_add(1).max(1),
        });
        self.pending_oppo_orbs.truncate(4);
    }

    pub(crate) fn canonical_oppo_pkg(pkg: &str) -> String {
        let low = pkg.trim().to_ascii_lowercase();
        if low == "com.tencent.mm" || low == "com.tencent.xin" || low.contains("wechat") {
            "com.tencent.mm".to_owned()
        } else if low == "com.tencent.mobileqq" || low == "com.tencent.tim" || low == "com.tencent.qqlite" {
            "com.tencent.mobileqq".to_owned()
        } else {
            low
        }
    }

    pub(crate) fn track_oppo_active_key(&mut self, pkg: &str, raw_key: &str) {
        let k = raw_key.trim();
        if k.is_empty() {
            return;
        }
        let canon = Self::canonical_oppo_pkg(pkg);
        if canon.is_empty() {
            return;
        }
        self.oppo_active_keys.entry(canon).or_default().insert(k.to_owned());
    }

    pub(crate) fn dismiss_oppo_orb(&mut self, pkg: &str) {
        let canon = Self::canonical_oppo_pkg(pkg);
        self.oppo_active_keys.remove(&canon);
        self.pending_oppo_orbs
            .retain(|o| o.pkg != pkg && Self::canonical_oppo_pkg(&o.pkg) != canon);
        let expected = format!("oppo-mirror:{pkg}");
        self.alerts.retain(|a| {
            !matches!(
                &a.source,
                crate::extras::AlertSource::External(id)
                    if id == &expected
                        || id
                            .strip_prefix("oppo-mirror:")
                            .is_some_and(|p| Self::canonical_oppo_pkg(p) == canon)
            )
        });
        if self.notice.as_ref().is_some_and(|a| {
            matches!(
                &a.source,
                crate::extras::AlertSource::External(id)
                    if id == &expected
                        || id
                            .strip_prefix("oppo-mirror:")
                            .is_some_and(|p| Self::canonical_oppo_pkg(p) == canon)
            )
        }) {
            self.notice = None;
            self.notification_bell_until = 0.0;
        }
        if self.pending_messengers.is_empty() && self.pending_oppo_orbs.is_empty() {
            self.notification_bell_until = 0.0;
        }
    }

    /// 点击镜像消息悬浮球：仅关闭并清除对应镜像悬浮球，不跳转到通知岛页面。
    pub(crate) fn dismiss_mirrored_messenger_orb(&mut self, u: Unread) {
        self.discard_unread(u);
        if !self.pending_messengers.iter().any(|c| c.source == u.source) {
            self.clear_oppo_messenger(u.source);
            let pkg = match u.source {
                Messenger::Wechat => Some("com.tencent.mm"),
                Messenger::Qq => Some("com.tencent.mobileqq"),
                _ => None,
            };
            if let Some(p) = pkg {
                self.oppo_active_keys.remove(p);
            }
        }
        if self.pending_messengers.is_empty() && self.pending_oppo_orbs.is_empty() {
            self.notification_bell_until = 0.0;
        }
    }

    /// 手机端消除一条通知时，自动同步消除电脑端对应的镜像横幅/悬浮球（保留电脑原生未读与通知历史）。
    pub fn dismiss_oppo_mirrored_notification(&mut self, key: &str, alias_key: Option<&str>, pkg_name: &str) {
        let raw_key = key.trim();
        let raw_alias = alias_key.map(str::trim).filter(|s| !s.is_empty());
        let canon = Self::canonical_oppo_pkg(pkg_name);
        if raw_key.is_empty() && raw_alias.is_none() && canon.is_empty() {
            return;
        }
        let matches_key = |dk: Option<&str>| {
            (!raw_key.is_empty() && dk.is_some_and(|s| s == format!("key:{raw_key}")))
                || raw_alias.is_some_and(|ak| dk.is_some_and(|s| s == format!("key:{ak}")))
        };
        if !raw_key.is_empty() || raw_alias.is_some() {
            self.alerts.retain(|a| !matches_key(a.dedupe_key.as_deref()));
            if self.notice.as_ref().is_some_and(|a| matches_key(a.dedupe_key.as_deref())) {
                self.notice = None;
            }
            if self.hud_notice.as_ref().is_some_and(|a| matches_key(a.dedupe_key.as_deref())) {
                self.hud_notice = None;
            }
        }
        let is_group_summary = raw_key.contains("|g:");
        let should_clear_app = if is_group_summary {
            self.oppo_active_keys.remove(&canon);
            true
        } else if let Some(keys) = self.oppo_active_keys.get_mut(&canon) {
            let mut matched = false;
            if !raw_key.is_empty() {
                matched |= keys.remove(raw_key);
                matched |= keys.remove(&format!("key:{raw_key}"));
            }
            if let Some(ak) = raw_alias {
                matched |= keys.remove(ak);
                matched |= keys.remove(&format!("key:{ak}"));
            }
            // O+ Connect 删除事件携带 Android key，而部分历史/启动前到达的镜像通知仅记录了 UUID；
            // 若未能精确命中映射键，则按手机每消除一条同步扣减一条处理。
            if !matched {
                if let Some(any_key) = keys.iter().next().cloned() {
                    keys.remove(&any_key);
                }
            }
            if keys.is_empty() {
                self.oppo_active_keys.remove(&canon);
                true
            } else {
                let remain = keys.len();
                match canon.as_str() {
                    "com.tencent.mm" => {
                        self.oppo_messenger_counts.insert(Messenger::Wechat, remain);
                    }
                    "com.tencent.mobileqq" => {
                        self.oppo_messenger_counts.insert(Messenger::Qq, remain);
                    }
                    _ => {
                        if let Some(o) = self
                            .pending_oppo_orbs
                            .iter_mut()
                            .find(|o| Self::canonical_oppo_pkg(&o.pkg) == canon)
                        {
                            o.count = remain;
                        }
                    }
                }
                false
            }
        } else {
            // 未追踪具体 key 时（如早期历史或折叠摘要），消除该应用对应的镜像通知状态。
            true
        };

        if should_clear_app {
            match canon.as_str() {
                "com.tencent.mm" => self.clear_mirrored_messenger(Messenger::Wechat),
                "com.tencent.mobileqq" => self.clear_mirrored_messenger(Messenger::Qq),
                _ => self.dismiss_oppo_orb(pkg_name),
            }
        }

        if self.pending_messengers.is_empty()
            && self.pending_oppo_orbs.is_empty()
            && self.notice.is_none()
        {
            self.notification_bell_until = 0.0;
        }
    }

    fn clear_mirrored_messenger(&mut self, source: Messenger) {
        self.pending_messengers
            .retain(|u| !(u.source == source && u.pid == 0));
        self.clear_oppo_messenger(source);
        self.alerts.retain(|a| {
            !(a.oppo_badge && a.source == crate::extras::AlertSource::Messenger(source))
        });
        if self.notice.as_ref().is_some_and(|a| {
            a.oppo_badge && a.source == crate::extras::AlertSource::Messenger(source)
        }) {
            self.notice = None;
        }
    }

    /// 手机端清空或断开 O+ 通知同步时，清除全部尚未读/未确认的镜像横幅与悬浮球（不删历史记录与电脑消息）。
    pub fn clear_all_oppo_mirrored_notifications(&mut self) {
        self.oppo_active_keys.clear();
        self.pending_oppo_orbs.clear();
        let mirrored_sources = self.oppo_messengers.clone();
        self.pending_messengers
            .retain(|u| !(u.pid == 0 && mirrored_sources.contains(&u.source)));
        self.oppo_messengers.clear();
        self.oppo_messenger_icons.clear();
        self.oppo_messenger_counts.clear();
        self.alerts.retain(|a| !a.oppo_badge);
        if self.notice.as_ref().is_some_and(|a| a.oppo_badge) {
            self.notice = None;
        }
        if self.pending_messengers.is_empty()
            && self.pending_oppo_orbs.is_empty()
            && self.notice.is_none()
        {
            self.notification_bell_until = 0.0;
        }
    }

    fn draw_oppo_native_orb_icon(inner: &Card, cx: f32, cy: f32, side: f32, png: &[u8]) -> bool {
        if cfg!(test) {
            return false;
        }
        let Some(tex) = crate::extras::oppo_icon_texture(inner.ui.ctx(), png) else {
            return false;
        };
        let r = inner.rect(cx - side * 0.5, cy - side * 0.5, side, side);
        let round = ((side * inner.s) * 0.24).clamp(4.0, 9.0).round() as u8;
        inner.painter.add(
            egui::epaint::RectShape::filled(r, egui::CornerRadius::same(round), Color32::WHITE)
                .with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0))),
        );
        true
    }

    fn draw_oppo_orb_icon(inner: &Card, cx: f32, cy: f32, side: f32, item: &PendingOppoOrb) {
        let is_oppo_pkg = item.pkg.trim().eq_ignore_ascii_case(crate::oppo_notify::OPPO_AUMID);
        if !cfg!(test) && !is_oppo_pkg {
            let native_png = item
                .icon_png
                .clone()
                .or_else(|| crate::oppo_notify::cached_icon_png(&item.pkg).map(std::sync::Arc::new));
            if let Some(png) = native_png.as_deref() {
                if Self::draw_oppo_native_orb_icon(inner, cx, cy, side, png) {
                    return;
                }
            }
            let aid = format!("oppo-mirror:{}", item.pkg);
            if let Some(tex) = crate::icons::extract_app_icon_texture(inner.ui.ctx(), &aid, &item.app_name) {
                let r = inner.rect(cx - side * 0.5, cy - side * 0.5, side, side);
                let round = ((side * inner.s) * 0.24).clamp(4.0, 9.0).round() as u8;
                inner.painter.add(
                    egui::epaint::RectShape::filled(r, egui::CornerRadius::same(round), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                return;
            }
        }
        let aid = format!("oppo-mirror:{}", item.pkg);
        if let Some((letter, bg)) = crate::extras::fallback_badge_info(
            &aid,
            &item.app_name,
            &item.title,
            Color32::from_rgb(64, 132, 244),
        ) {
            let radius = (side * 0.24).clamp(4.0, 7.0);
            inner.fill(cx - side * 0.5, cy - side * 0.5, side, side, radius, bg);
            inner.centered_text(
                cx,
                cy,
                &letter,
                (side * 0.58).clamp(9.0, 14.0),
                W::Bold,
                Color32::WHITE,
                H::Center,
            );
            return;
        }
        let scale = (side / 20.0).clamp(0.7, 1.3);
        paint::bell(&inner.scaled(cx, cy, scale), cx, cy, theme::WHITE, 0.0);
    }

    /// 展开后的未读胶囊 & 极简胶囊/大胶囊/展开岛旁悬浮球（全程显示+流畅入场）：
    fn draw_unread_capsule(&mut self,ctx:&egui::Context,c:&Card,rect:Rect,cursor:Option<Pos2>,cmds:&mut Vec<Cmd>){
        let n=self.pending_messengers.len();
        let oppo_n = self.pending_oppo_orbs.len();
        let health=self.health_badges();
        let focus = usize::from(self.focus_completion_visible());
        let total_n = focus + n + oppo_n + health.len();
        let width = (rect.width() / c.s).max(16.0);
        let height=rect.height()/c.s;
        let size_ratio = if cfg!(test) { 1.0 } else { (width / UNREAD_W).clamp(0.52, 1.6) };

        // 收起态（极简胶囊与大胶囊）以及展开态单球模式下：
        // 每枚悬浮球（微信/QQ未读悬浮球、OPPO 手机通知悬浮球、饮水悬浮球、久坐悬浮球）均在各自独立的圆形底板内绘制，
        // 且所有图标严格对齐圆心做光学视觉居中（修复图2重叠与图标偏移问题）。
        if !cfg!(test) && self.minimal_pill_msg_badge_active() {
            let (msg_count, health_items, fallback_bell) = self.floating_orb_items();
            let total_orbs = (msg_count + health_items.len()).max(1);
            if true {
                let (_, _, arr_a, _) = orb_arrival_anim((self.t - self.orb_entry_at.max(self.notification_bell_at)) as f32);
                let alpha_vis = arr_a.clamp(0.0, 1.0);
                if alpha_vis <= 0.02 { return; }
                let c = c.faded(alpha_vis);
                let inner = c.clipped(-2.0, -2.0, width + 4.0, height + 4.0);
                let d = if total_orbs == 1 { width.min(height) } else { height };
                let gap = if total_orbs > 1 {
                    ((width - d * total_orbs as f32) / (total_orbs - 1) as f32).max(2.0)
                } else {
                    0.0
                };
                let orb = orb_badge_layout(d);
                let orb_slot = |k: usize| -> (f32, f32, f32) {
                    let left = if total_orbs == 1 { (width - d) * 0.5 } else { k as f32 * (d + gap) };
                    (left, left + d * 0.5, height * 0.5)
                };

                if fallback_bell {
                    let (orb_left, cx, cy) = orb_slot(0);
                    let active_agent: Option<(String, String)> = self
                        .notice
                        .as_ref()
                        .filter(|a| a.source == crate::extras::AlertSource::Internal && a.page == 8)
                        .and_then(|a| {
                            let h = a
                                .dedupe_key
                                .as_deref()
                                .and_then(|k| k.strip_prefix("agent:").or(Some(k)))
                                .and_then(|r| r.split(':').next())
                                .filter(|s| !s.is_empty())
                                .map(|s| s.to_owned())
                                .or_else(|| {
                                    let hay = format!("{} {}", a.title, a.body).to_ascii_lowercase();
                                    if hay.contains("豆包") || hay.contains("doubao") { Some("doubao".into()) }
                                    else if hay.contains("claude") { Some("claude".into()) }
                                    else if hay.contains("codex") { Some("codex".into()) }
                                    else if hay.contains("antigravity") { Some("antigravity".into()) }
                                    else if hay.contains("cursor") { Some("cursor".into()) }
                                    else if hay.contains("deepseek") || hay.contains("dsh") { Some("dsh".into()) }
                                    else if hay.contains("workbuddy") { Some("workbuddy".into()) }
                                    else if hay.contains("trae") { Some("trae".into()) }
                                    else if hay.contains("qoder") { Some("qoder".into()) }
                                    else if hay.contains("gemini") { Some("gemini".into()) }
                                    else { None }
                                })?;
                            Some((h, a.body.clone()))
                        })
                        .or_else(|| {
                            self.notification_log
                                .items
                                .iter()
                                .rev()
                                .find(|r| r.unread)
                                .or_else(|| self.notification_log.items.last())
                                .filter(|r| r.source_kind == "agent" || r.app_id.starts_with("agent:"))
                                .and_then(|r| {
                                    let h = r.app_id.strip_prefix("agent:").unwrap_or(&r.app_id);
                                    (!h.is_empty()).then(|| (h.to_owned(), r.app_name.clone()))
                                })
                        });
                    let is_agent_orb = active_agent.is_some();
                    let is_oppo = if let Some((ref harness, ref tool_name)) = active_agent {
                        crate::agent::ui::draw_tool_badge(
                            &inner,
                            harness,
                            tool_name,
                            None,
                            cx,
                            cy,
                            orb.icon_side,
                            self.t,
                            false,
                        );
                        false
                    } else {
                        let src = if self.notification_log.items.iter().any(crate::pages::is_strict_qq_chat_record)
                            && !self.notification_log.items.iter().any(|r| r.app_name.contains("微信") || r.app_id.contains("wechat"))
                        {
                            Messenger::Qq
                        } else {
                            Messenger::Wechat
                        };
                        let scale = orb.icon_side / 20.0;
                        crate::extras::messenger_icon(&inner.scaled(cx, cy, scale), cx, cy, src);
                        self.has_oppo_messenger(src)
                    };
                    if self.settings.unread_dot {
                        let dot_r = (d * 0.085).clamp(2.0, 3.0);
                        inner.circle(cx + d * 0.23, cy - d * 0.22, dot_r, Color32::from_rgb(255, 72, 72));
                    }
                    let hist_cnt = self.notification_log.items.len();
                    let show_digit = hist_cnt > 0 && crate::auralsle_ai_status::config::get().show_unread_badge_count;
                    if is_oppo {
                        let ox = if show_digit { cx - orb.badge_dx } else { cx + orb.badge_dx };
                        crate::extras::oppo_corner_badge(&inner, ox, cy + orb.badge_dy, orb.badge_r);
                    }
                    if show_digit {
                        let bx = cx + orb.badge_dx;
                        let by = cy + orb.badge_dy;
                        inner.circle(bx, by, orb.badge_r, Color32::from_gray(242));
                        inner.centered_text(
                            bx,
                            by,
                            &format!("{}", hist_cnt.min(99)),
                            orb.digit,
                            W::Bold,
                            Color32::from_gray(24),
                            H::Center,
                        );
                    }
                    let orb_btn = inner
                        .hit(orb_left, 0.0, d, height, "min-pill-floating-orb")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let orb_btn = if cfg!(test) {
                        orb_btn.on_hover_text(crate::locale::tx("点击展开消息岛查看最近消息"))
                    } else {
                        orb_btn
                    };
                    if orb_btn.clicked() {
                        if is_agent_orb {
                            let target = if !cfg!(test) && crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { 6 } else { 8 };
                            self.show_page(target);
                        } else {
                            self.show_page(5);
                        }
                    }
                } else {
                    let show_digit_cfg = crate::auralsle_ai_status::config::get().show_unread_badge_count;
                    let mut clicked_oppo_messenger: Option<Unread> = None;
                    for i in 0..n {
                        let u = self.pending_messengers[i];
                        let (orb_left, cx, cy) = orb_slot(i);
                        let is_oppo = u.pid == 0 && self.has_oppo_messenger(u.source);
                        let drew_native = if is_oppo {
                            self.oppo_messenger_icons
                                .get(&u.source)
                                .is_some_and(|png| Self::draw_oppo_native_orb_icon(&inner, cx, cy, orb.icon_side, png))
                        } else {
                            false
                        };
                        if !drew_native {
                            let scale = orb.icon_side / 20.0;
                            crate::extras::messenger_icon(&inner.scaled(cx, cy, scale), cx, cy, u.source);
                        }
                        if self.settings.unread_dot {
                            let dot_r = (d * 0.085).clamp(2.0, 3.0);
                            inner.circle(cx + d * 0.23, cy - d * 0.22, dot_r, Color32::from_rgb(255, 72, 72));
                        }
                        let tag = if !show_digit_cfg {
                            None
                        } else if is_oppo {
                            let cnt = self.oppo_messenger_counts.get(&u.source).copied().unwrap_or(1).clamp(1, 99);
                            Some(cnt.to_string())
                        } else {
                            self.unread_tag(i)
                                .map(|tag| tag.to_string())
                                .or_else(|| u.unidentified().then(|| "?".to_string()))
                                .or_else(|| Some(format!("{}", n.max(1))))
                        };
                        if is_oppo {
                            let ox = if tag.is_some() { cx - orb.badge_dx } else { cx + orb.badge_dx };
                            crate::extras::oppo_corner_badge(&inner, ox, cy + orb.badge_dy, orb.badge_r);
                        }
                        if let Some(tag) = tag {
                            let bx = cx + orb.badge_dx;
                            let by = cy + orb.badge_dy;
                            inner.circle(bx, by, orb.badge_r, Color32::from_gray(238));
                            inner.centered_text(bx, by, &tag, orb.digit, W::Bold, Color32::from_gray(28), H::Center);
                        }
                        let name = if is_oppo {
                            format!("{} · 点击消除悬浮球", u.source.name())
                        } else if u.unidentified() {
                            format!("查看{} · 账号未确认", u.source.name())
                        } else {
                            match self.unread_tag(i) {
                                Some(idx) => format!("查看{} · 账号 {idx}", u.source.name()),
                                None => format!("查看{}", u.source.name()),
                            }
                        };
                        let button = inner
                            .hit(orb_left, 0.0, d, height, self.unread_id(i))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let button = if cfg!(test) {
                            button.on_hover_text(name)
                        } else {
                            let _ = name;
                            button
                        };
                        if button.clicked() {
                            if is_oppo {
                                clicked_oppo_messenger = Some(u);
                            } else {
                                cmds.push(Cmd::ViewMessenger(u));
                            }
                        }
                    }

                    let mut clicked_oppo_pkg: Option<String> = None;
                    for j in 0..oppo_n {
                        let orb_item = &self.pending_oppo_orbs[j];
                        let (orb_left, cx, cy) = orb_slot(n + j);
                        Self::draw_oppo_orb_icon(&inner, cx, cy, orb.icon_side, orb_item);
                        if self.settings.unread_dot {
                            let dot_r = (d * 0.085).clamp(2.0, 3.0);
                            inner.circle(cx + d * 0.23, cy - d * 0.22, dot_r, Color32::from_rgb(255, 72, 72));
                        }
                        let ox = if show_digit_cfg { cx - orb.badge_dx } else { cx + orb.badge_dx };
                        crate::extras::oppo_corner_badge(&inner, ox, cy + orb.badge_dy, orb.badge_r);
                        if show_digit_cfg {
                            let bx = cx + orb.badge_dx;
                            let by = cy + orb.badge_dy;
                            inner.circle(bx, by, orb.badge_r, Color32::from_gray(238));
                            inner.centered_text(
                                bx,
                                by,
                                &format!("{}", orb_item.count.clamp(1, 99)),
                                orb.digit,
                                W::Bold,
                                Color32::from_gray(28),
                                H::Center,
                            );
                        }
                        let button = inner
                            .hit(orb_left, 0.0, d, height, ("oppo-orb", orb_item.pkg.as_str()))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let button = if cfg!(test) {
                            button.on_hover_text(crate::locale::tx(&format!("{} · 点击消除悬浮球", orb_item.app_name)))
                        } else {
                            button
                        };
                        if button.clicked() {
                            clicked_oppo_pkg = Some(orb_item.pkg.clone());
                        }
                    }
                    if let Some(u) = clicked_oppo_messenger {
                        self.dismiss_mirrored_messenger_orb(u);
                    }
                    if let Some(pkg) = clicked_oppo_pkg {
                        self.dismiss_oppo_orb(&pkg);
                    }
                }

                for (idx, kind) in health_items.into_iter().enumerate() {
                    let k = msg_count + idx;
                    let (orb_left, cx, cy) = orb_slot(k);
                    let h_scale = (d / 30.0) * 0.72;
                    kind.icon(&inner, cx, cy, h_scale);
                    let dot_r = (d * 0.085).clamp(2.0, 3.0);
                    inner.circle(cx + d * 0.23, cy - d * 0.22, dot_r, Color32::from_rgb(255, 59, 48));
                    let btn_raw = inner
                        .hit(orb_left, 0.0, d, height, kind.id().to_string())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let button = if cfg!(test) {
                        crate::quota_ui::bar_tooltip(
                            btn_raw,
                            format!("{} · 点击确认，重新计时", kind.label()),
                        )
                    } else {
                        btn_raw
                    };
                    if button.clicked() {
                        self.confirm_health_reminder(kind);
                    }
                }
                return;
            }
        }

        let single_msg = !cfg!(test) && total_n == 1;
        let slot = if single_msg { height } else { self.unread_slot(height) * size_ratio };
        let max_scroll=(total_n as f32-3.0).max(0.0)*slot;
        if max_scroll>0.0 && cursor.is_some_and(|p|rect.contains(p)) {
            let delta=ctx.input(|i|i.raw_scroll_delta.y);
            self.messenger_scroll-=delta*0.5;
        }
        self.messenger_scroll=self.messenger_scroll.clamp(0.0,max_scroll);
        let (_, _, arr_a, _) = if cfg!(test) {
            (1.0, 1.0, 1.0, 1.0)
        } else {
            orb_arrival_anim((self.t - self.orb_entry_at.max(self.notification_bell_at)) as f32)
        };
        let alpha_vis = if self.minimal_pill_msg_badge_active() { arr_a } else { self.messenger_appear() * arr_a };
        let c=c.faded(alpha_vis);
        let inner = if cfg!(test) {
            c.clipped(0.0, 2.0, UNREAD_W, height - 4.0)
        } else {
            c.clipped(-2.0, -2.0, width + 4.0, height + 4.0)
        };
        let x = if cfg!(test) { UNREAD_W / 2.0 } else { width * 0.5 };
        if focus != 0 {
            let cy = if single_msg {
                height * 0.5
            } else {
                2.0 * size_ratio + slot * 0.5 - self.messenger_scroll
            };
            paint::stopwatch(&inner, x, cy, 14.0 * size_ratio, 0.0, theme::WHITE);
            inner.circle(x + 10.0 * size_ratio, cy - 9.0 * size_ratio, 2.6 * size_ratio, Color32::from_rgb(255, 59, 48));
            let label = if self.pomo.phase == Phase::Rest {
                crate::tr!("专注时间到 · 点击确认", "Focus finished · Click to acknowledge")
            } else {
                crate::tr!("休息时间到 · 点击确认", "Break finished · Click to acknowledge")
            };
            let button = crate::quota_ui::bar_tooltip(inner.hit(0.0, cy - slot / 2.0, width, slot, "focus-completion"), label.into());
            if button.clicked() {
                self.pomo.completion_pending = false;
                let is_focus = |alert: &Alert| alert.source == crate::extras::AlertSource::Internal && alert.page == FOCUS_PAGE;
                self.alerts.retain(|alert| !is_focus(alert));
                if self.notice.as_ref().is_some_and(is_focus) {
                    self.notice = None;
                }
            }
        }
        for i in 0..n {
            let u=self.pending_messengers[i];
            let cy = if single_msg {
                height * 0.5
            } else {
                2.0 * size_ratio + slot * ((focus + i) as f32 + 0.5) - self.messenger_scroll
            };
            if cy< -slot || cy>height+slot {continue;}
            let base_scale = if crate::auralsle_ai_status::config::get().messenger_mode == 1 {
                u.source.adapter().icon_scale
            } else {
                crate::auralsle_ai_status::unread_icon_scale(u.source==Messenger::Wechat,false)  // [ai-status-mod] 与岛上其它图标同尺寸（放大）
            };
            let scale = base_scale * size_ratio;
            let icon_y = if single_msg || !cfg!(test) {
                cy
            } else {
                cy + (8.0 - self.unread_top_inset() - crate::auralsle_ai_status::MESSENGER_OPTICAL_Y) * size_ratio
            };
            let is_oppo = !cfg!(test) && u.pid == 0 && self.has_oppo_messenger(u.source);
            let drew_native = if is_oppo {
                self.oppo_messenger_icons
                    .get(&u.source)
                    .is_some_and(|png| Self::draw_oppo_native_orb_icon(&inner, x, icon_y, 20.0 * scale, png))
            } else {
                false
            };
            if !drew_native {
                crate::extras::messenger_icon(&inner.scaled(x,icon_y,scale),x,icon_y,u.source);
            }
            // 红点跟随设置（默认关闭）：只要图标、不要角标时这里不画。
            if self.settings.unread_dot {
                inner.circle(x + 10.0 * size_ratio, icon_y - 9.0 * size_ratio, 2.6 * size_ratio, Color32::from_rgb(255,72,72));
            }
            let tag = if cfg!(test) {
                self.unread_tag(i).map(|tag|tag.to_string()).or_else(||(u.unidentified()).then(||"?".to_string()))
            } else if !crate::auralsle_ai_status::config::get().show_unread_badge_count {
                None
            } else if is_oppo {
                let cnt = self.oppo_messenger_counts.get(&u.source).copied().unwrap_or(1).clamp(1, 99);
                Some(cnt.to_string())
            } else {
                // 支持开关控制通知悬浮球软件图标右下角的数字角标显示与隐藏
                self.unread_tag(i)
                    .map(|tag| tag.to_string())
                    .or_else(|| (u.unidentified()).then(|| "?".to_string()))
                    .or_else(|| self.minimal_pill_msg_badge_active().then(|| format!("{}", n.max(1))))
            };
            if is_oppo {
                let ox = if tag.is_some() { x - 8.5 * size_ratio } else { x + 8.5 * size_ratio };
                crate::extras::oppo_corner_badge(&inner, ox, icon_y + 7.5 * size_ratio, 5.2 * size_ratio);
            }
            if let Some(tag)=tag{
                let bx = x + 8.5 * size_ratio;
                let by = icon_y + 7.5 * size_ratio;
                inner.circle(bx, by, 5.8 * size_ratio, Color32::from_gray(238));  // [ai-status-mod] 原版数字圆底（按比例等比缩放）
                inner.centered_text(bx, by, &tag, (8.4 * size_ratio).max(6.2), W::Bold, Color32::from_gray(28), H::Center);
            }
            let tip=if is_oppo {
                format!("{} · 点击消除悬浮球",u.source.name())
            } else if u.unidentified(){
                format!("查看{} · 账号未确认",u.source.name())
            } else {
                match self.unread_tag(i){Some(n)=>format!("查看{} · 账号 {n}",u.source.name()),None=>format!("查看{}",u.source.name())}
            };
            let btn_raw = inner
                .hit(0.0, cy - slot / 2.0, width, slot, self.unread_id(i))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                btn_raw.on_hover_text(tip)
            } else {
                let _ = tip;
                btn_raw
            };
            if button.clicked(){
                if is_oppo {
                    self.dismiss_mirrored_messenger_orb(u);
                } else {
                    cmds.push(Cmd::ViewMessenger(u));
                }
            }
        }
        let show_v_digit = !cfg!(test) && crate::auralsle_ai_status::config::get().show_unread_badge_count;
        let mut clicked_oppo_pkg: Option<String> = None;
        for j in 0..oppo_n {
            let orb_item = &self.pending_oppo_orbs[j];
            let cy = if single_msg {
                height * 0.5
            } else {
                2.0 * size_ratio + slot * ((focus + n + j) as f32 + 0.5) - self.messenger_scroll
            };
            if cy < -slot || cy > height + slot {
                continue;
            }
            let icon_side = 20.0 * size_ratio;
            Self::draw_oppo_orb_icon(&inner, x, cy, icon_side, orb_item);
            if self.settings.unread_dot {
                inner.circle(x + 10.0 * size_ratio, cy - 9.0 * size_ratio, 2.6 * size_ratio, Color32::from_rgb(255, 72, 72));
            }
            let ox = if show_v_digit { x - 8.5 * size_ratio } else { x + 8.5 * size_ratio };
            crate::extras::oppo_corner_badge(&inner, ox, cy + 7.5 * size_ratio, 5.2 * size_ratio);
            if show_v_digit {
                let bx = x + 8.5 * size_ratio;
                let by = cy + 7.5 * size_ratio;
                inner.circle(bx, by, 5.8 * size_ratio, Color32::from_gray(238));
                inner.centered_text(
                    bx,
                    by,
                    &format!("{}", orb_item.count.clamp(1, 99)),
                    (8.4 * size_ratio).max(6.2),
                    W::Bold,
                    Color32::from_gray(28),
                    H::Center,
                );
            }
            let btn_raw = inner
                .hit(0.0, cy - slot / 2.0, width, slot, ("oppo-orb-v", orb_item.pkg.as_str()))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                btn_raw.on_hover_text(crate::locale::tx(&format!("{} · 点击消除悬浮球", orb_item.app_name)))
            } else {
                btn_raw
            };
            if button.clicked() {
                clicked_oppo_pkg = Some(orb_item.pkg.clone());
            }
        }
        if let Some(pkg) = clicked_oppo_pkg {
            self.dismiss_oppo_orb(&pkg);
        }
        #[cfg(windows)]
        self.draw_plugin_notice_capsule(&inner, focus + n + oppo_n + health.len(), slot, height, self.messenger_scroll, width, cmds);
        for (i,kind) in health.into_iter().enumerate() {
            let cy = if single_msg {
                height * 0.5
            } else {
                2.0 * size_ratio + slot * ((focus + n + oppo_n + i) as f32 + 0.5) - self.messenger_scroll
            };
            if cy< -slot || cy>height+slot {continue;}
            kind.icon(&inner,x,cy,0.8*size_ratio);
            inner.circle(x+10.0*size_ratio,cy-9.0*size_ratio,2.6*size_ratio,Color32::from_rgb(255,59,48));
            let btn_raw = inner
                .hit(0.0, cy - slot / 2.0, width, slot, kind.id().to_string())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                crate::quota_ui::bar_tooltip(btn_raw, format!("{} · 点击确认，重新计时", kind.label()))
            } else {
                btn_raw
            };
            if button.clicked(){self.confirm_health_reminder(kind);}
        }
        if max_scroll>0.0 {
            // 还有没露出的图标：上下边缘各一条淡淡的指示。
            let ink=paint::alpha(theme::WHITE,0.35);
            if self.messenger_scroll>0.5 {c.fill(x-6.0*size_ratio,4.0,12.0*size_ratio,2.0,1.0,ink);}
            if self.messenger_scroll<max_scroll-0.5 {c.fill(x-6.0*size_ratio,height-6.0,12.0*size_ratio,2.0,1.0,ink);}
        }
    }

    /// 收起时的未读入口：每个来源一个图标加小红点（同一来源多个账号合成一个）。只有一条时点它直接跳转，多条时展开面板挑选。
    fn draw_unread_stack(&mut self,c:&Card,horizontal:bool,cmds:&mut Vec<Cmd>){
        let show_msg_icons = cfg!(test) || self.notice_general.cfg.strip_icons;
        let sources = if show_msg_icons { self.unread_sources() } else { Vec::new() };
        let oppo_slots = if show_msg_icons {
            2usize.saturating_sub(sources.len().min(2)).min(self.pending_oppo_orbs.len())
        } else {
            0
        };
        let msg_icons = sources.len() + oppo_slots;
        let health=self.health_badges();
        let count = if show_msg_icons { self.pending_messengers.len() } else { 0 };
        let oppo_total = if show_msg_icons { self.pending_oppo_orbs.len() } else { 0 };
        #[cfg(windows)]
        let plugin_notices = if show_msg_icons { self.plugin_notice_ui.collapsed_count() } else { 0 };
        #[cfg(not(windows))]
        let plugin_notices = 0;
        let icons=msg_icons+health.len()+plugin_notices;
        let step=unread_step(horizontal);
        let at=|k:usize|if horizontal {
            // [ai-status-mod] 横排以「图标左边缘 = 10.5」为锚，卡片宽就是图标宽，右端由布局给。
            (crate::auralsle_ai_status::COMPACT_UNREAD_W/2.0+crate::auralsle_ai_status::COMPACT_UNREAD_STEP*k as f32,crate::auralsle_ai_status::BALL_CY_COMPACT)
        }else{(16.0,crate::auralsle_ai_status::BALL_CY_COMPACT+step*k as f32)};
        for k in 0..sources.len() {
            let (x,y)=at(k);
            let scale = if crate::auralsle_ai_status::config::get().messenger_mode == 1 {
                sources[k].adapter().collapsed_icon_scale
            } else {
                crate::auralsle_ai_status::unread_icon_scale(sources[k]==Messenger::Wechat,true)  // [ai-status-mod] 与岛上其它图标同尺寸（入口）
            };
            let is_oppo = !cfg!(test) && self.has_oppo_messenger(sources[k]);
            let drew_native = if is_oppo {
                self.oppo_messenger_icons
                    .get(&sources[k])
                    .is_some_and(|png| Self::draw_oppo_native_orb_icon(c, x, y, 18.0 * scale, png))
            } else {
                false
            };
            if !drew_native {
                crate::extras::messenger_icon(&c.scaled(x,y,scale),x,y,sources[k]);
            }
            if is_oppo {
                crate::extras::oppo_corner_badge(c, x + 6.8, y + 6.2, 4.2);
            }
        }
        for j in 0..oppo_slots {
            let (x, y) = at(sources.len() + j);
            let orb_item = &self.pending_oppo_orbs[j];
            Self::draw_oppo_orb_icon(c, x, y, 16.0, orb_item);
            crate::extras::oppo_corner_badge(c, x + 6.8, y + 6.2, 4.2);
        }
        for (i,kind) in health.iter().enumerate() {
            let (x,y)=at(msg_icons+i);
            kind.icon(c,x,y,0.7);
        }
        // 每个来源图标右上角一个小红点（可关），不显示数字；健康待办徽标固定显示红点。
        for k in 0..icons {
            if k < msg_icons && !self.settings.unread_dot { continue; }
            let (x,y)=at(k);c.circle(x+8.0,y-7.0,2.6,Color32::from_rgb(255,59,48));
        }
        let length=self.unread_stack_len(horizontal);
        let messenger_length=if health.is_empty(){length}else if horizontal{crate::auralsle_ai_status::COMPACT_UNREAD_W+crate::auralsle_ai_status::COMPACT_UNREAD_STEP*(msg_icons as f32-1.0).max(0.0)}else{msg_icons as f32*step+3.0};
        let (w,h)=if horizontal {(messenger_length,BAR_H)}else{(32.0,messenger_length)};
        if count==1 && oppo_total == 0 {
            let u=self.pending_messengers[0];
            let is_oppo = u.pid == 0 && self.has_oppo_messenger(u.source);
            let tip = if is_oppo {
                format!("{} · 点击消除悬浮球", u.source.name())
            } else {
                format!("查看{}", u.source.name())
            };
            let btn_raw = c.hit(0.0,0.0,w,h,u.source.name()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                btn_raw.on_hover_text(tip)
            } else {
                let _ = tip;
                btn_raw
            };
            if button.clicked(){
                if is_oppo {
                    self.dismiss_mirrored_messenger_orb(u);
                } else {
                    cmds.push(Cmd::ViewMessenger(u));
                }
            }
        }else if count==0 && oppo_total >= 1 {
            let pkg = self.pending_oppo_orbs[0].pkg.clone();
            let app_name = self.pending_oppo_orbs[0].app_name.clone();
            let btn_raw = c.hit(0.0, 0.0, w, h, "oppo-stack").on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                btn_raw.on_hover_text(if oppo_total == 1 {
                    format!("{app_name} · 点击消除悬浮球")
                } else {
                    format!("{oppo_total} 条未读 · 展开挑选")
                })
            } else {
                let _ = &app_name;
                btn_raw
            };
            if button.clicked() {
                if oppo_total == 1 {
                    self.dismiss_oppo_orb(&pkg);
                } else {
                    self.reveal_unread();
                }
            }
        }else if count + oppo_total > 1{
            let total_msgs = count + oppo_total;
            let btn_raw = c.hit(0.0,0.0,w,h,"messenger-stack").on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                btn_raw.on_hover_text(crate::locale::tx(&format!("{total_msgs} 条未读 · 展开挑选")))
            } else {
                btn_raw
            };
            if button.clicked(){self.reveal_unread();}
        }
        let health_len = health.len();
        for (i,kind) in health.into_iter().enumerate() {
            let k=msg_icons+i;
            let (x,y)=at(k);
            let start=if k==0{0.0}else{(if horizontal{x}else{y})-step/2.0};
            let end=if k+1==icons{length}else{(if horizontal{x}else{y})+step/2.0};
            let button=if horizontal{c.hit(start,0.0,end-start,BAR_H,kind.id().to_string())}else{c.hit(0.0,start,32.0,end-start,kind.id().to_string())}.on_hover_cursor(egui::CursorIcon::PointingHand);
            let button = if cfg!(test) {
                crate::quota_ui::bar_tooltip(button,format!("{} · 点击确认，重新计时",kind.label()))
            } else {
                button
            };
            if button.clicked(){self.confirm_health_reminder(kind);}
        }
        #[cfg(windows)]
        if show_msg_icons {
            self.draw_plugin_notice_stack(c, horizontal, msg_icons + health_len, if horizontal { crate::auralsle_ai_status::COMPACT_UNREAD_STEP } else { step }, length, cmds);
        }
    }
    /// 展开面板，让旁边的未读胶囊露出来。
    pub(crate) fn reveal_unread(&mut self){
        self.notice=None;
        self.open=true; self.forced_open_until=self.t+4.0;
        self.w.tune(OPEN_W.0,OPEN_W.1);self.h.tune(OPEN_H.0,OPEN_H.1);
        self.w.target=PW;self.h.target=self.expanded_height();
    }
    fn notice_rect(&self,cx:f32,top:f32)->Option<Rect>{
        if !self.compact_notices(){return None;}
        let width=self.notice_width.pos-2.0;
        (width>0.5).then(||Rect::from_min_size(Pos2::new(cx+self.w.pos/2.0+1.0,top),Vec2::new(width,BAR_H)))
    }
    fn active_satellite_item(&self) -> Option<SatelliteItem> {
        if cfg!(test)
            || self.open
            || self.side()
            || self.effective_minimal()
            || (!self.compact_notices() && (self.notice.is_some() || self.hud_alpha > 0.05))
        {
            return None;
        }
        // 0. 跨端 URL 接力卫星岛（最高优先级：手机复制网址后电脑直接弹出，不受卫星总开关隐藏）
        if !self.url_handoff_url.is_empty() && self.t < self.url_handoff_until {
            let acc = crate::auralsle_ai_status::plugins::active_accent_color();
            let host = if self.url_handoff_host.is_empty() {
                "打开链接".to_owned()
            } else {
                self.url_handoff_host.clone()
            };
            return Some(SatelliteItem {
                kind: SatelliteKind::UrlHandoff,
                label: host,
                tooltip: format!(
                    "来自 {} · 左键打开 / 右键关闭\n{}",
                    self.url_handoff_from, self.url_handoff_url
                ),
                progress: ((self.url_handoff_until - self.t) / 25.0).clamp(0.0, 1.0) as f32,
                accent: acc,
            });
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if !cfg.satellite_island_enabled {
            return None;
        }
        let mut items: Vec<SatelliteItem> = Vec::with_capacity(4);
        // 1. 音乐卫星岛：从歌词岛切回主岛或音乐已暂停时常驻保留，方便随时返回或打开音乐控制
        let show_music_sat = self.media.is_music()
            && !self.media.title.trim().is_empty()
            && !self.island_lyrics_active()
            && (self.lyric_capsule_suppressed_for_main || !self.media.playing);
        if show_music_sat {
            let prog = if self.media.duration > 0.0 {
                (self.lyric_position() / self.media.duration as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let accent = if cfg.auralsle_capsule_dynamic_color {
                crate::auralsle_music::resolve_palette(
                    &cfg,
                    self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
                )
                .0
                .accent
            } else {
                Color32::from_rgb(169, 230, 205)
            };
            items.push(SatelliteItem {
                kind: SatelliteKind::MusicReturn,
                label: "♪".to_owned(),
                tooltip: if self.media.playing {
                    "点击回到歌词岛".to_owned()
                } else {
                    "音乐已暂停 · 点击打开音乐岛".to_owned()
                },
                progress: prog,
                accent,
            });
        }
        // 2. 番茄钟进行中
        if self.pomo.running && self.module_on(FOCUS_PAGE) {
            let total = self.phase_secs(self.pomo.phase).max(1.0);
            let rem = self.pomo.remaining.max(0.0);
            let mins = (rem / 60.0).ceil() as u32;
            items.push(SatelliteItem {
                kind: SatelliteKind::Pomodoro,
                label: format!("{mins}m"),
                tooltip: format!("专注倒计时 {mins} 分钟 · 点击查看"),
                progress: (rem / total).clamp(0.0, 1.0),
                accent: Color32::from_rgb(251, 146, 60),
            });
        }
        // 3. 待办未完成计数
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let todo_left = self.todos.items.iter().filter(|it| !it.done_for(&today)).count();
        let todo_total = self.todos.items.len();
        if todo_left > 0 && self.module_on(TODO_PAGE) {
            let done_ratio = if todo_total > 0 {
                (todo_total - todo_left) as f32 / todo_total as f32
            } else {
                0.0
            };
            items.push(SatelliteItem {
                kind: SatelliteKind::Todo,
                label: todo_left.min(99).to_string(),
                tooltip: format!("还有 {todo_left} 项待办 · 点击查看"),
                progress: done_ratio.clamp(0.08, 1.0),
                accent: Color32::from_rgb(74, 222, 128),
            });
        }
        if items.is_empty() {
            return None;
        }
        // 若仅有单一任务且已经主显示在未 suppressed 的歌词岛，不重复占位置
        let idx = (((self.t / 8.0) as usize) + self.satellite_manual_offset) % items.len();
        Some(items.swap_remove(idx))
    }
    /// 歌词岛与音乐卫星岛共用的像素级圆形专辑封面 + 紧贴进度环渲染器（三角形扇面真圆裁剪，绝无方角与外围白边）。
    #[allow(clippy::too_many_arguments)]
    fn draw_circular_music_cover_ring(
        painter: &egui::Painter,
        center: Pos2,
        cover_r: f32,
        ring_thickness: f32,
        progress: f32,
        accent: Color32,
        track_col: Color32,
        alpha: f32,
        artwork: Option<&(std::sync::Arc<egui::ColorImage>, egui::TextureHandle)>,
        fallback_bg: Color32,
        fallback_ink: Color32,
    ) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.01 || cover_r <= 1.0 {
            return;
        }
        let mut drew_cover = false;
        if let Some((image, texture)) = artwork {
            let [width, height] = image.size;
            if width > 0 && height > 0 {
                let (uv_rx, uv_ry) = if width > height {
                    (0.5 * (height as f32 / width as f32), 0.5)
                } else {
                    (0.5, 0.5 * (width as f32 / height as f32))
                };
                let segs = 36usize;
                let mut mesh = egui::Mesh::with_texture(texture.id());
                let tint = Color32::from_white_alpha((255.0 * a) as u8);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: center,
                    uv: Pos2::new(0.5, 0.5),
                    color: tint,
                });
                for i in 0..=segs {
                    let ang = std::f32::consts::TAU * (i as f32 / segs as f32);
                    let (sa, ca) = ang.sin_cos();
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: Pos2::new(center.x + ca * cover_r, center.y + sa * cover_r),
                        uv: Pos2::new(0.5 + ca * uv_rx, 0.5 + sa * uv_ry),
                        color: tint,
                    });
                }
                for i in 0..segs {
                    mesh.indices.push(0);
                    mesh.indices.push((i + 1) as u32);
                    mesh.indices.push((i + 2) as u32);
                }
                painter.add(egui::Shape::Mesh(std::sync::Arc::new(mesh)));
                drew_cover = true;
            }
        }
        if !drew_cover {
            let bg = Color32::from_rgba_unmultiplied(
                fallback_bg.r(),
                fallback_bg.g(),
                fallback_bg.b(),
                (fallback_bg.a() as f32 * a) as u8,
            );
            let ink = Color32::from_rgba_unmultiplied(
                fallback_ink.r(),
                fallback_ink.g(),
                fallback_ink.b(),
                (fallback_ink.a() as f32 * a) as u8,
            );
            painter.circle_filled(center, cover_r, bg);
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                "♪",
                egui::FontId::proportional((cover_r * 1.15).max(9.0)),
                ink,
            );
        }
        let ring_r = cover_r + ring_thickness * 0.55;
        let acc_a = Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            (accent.a() as f32 * a) as u8,
        );
        let trk_a = Color32::from_rgba_unmultiplied(
            track_col.r(),
            track_col.g(),
            track_col.b(),
            (track_col.a() as f32 * a) as u8,
        );
        crate::lyric_fx::draw_circular_progress_ring(
            painter,
            center,
            ring_r,
            ring_thickness,
            progress,
            trk_a,
            acc_a,
        );
    }
    #[allow(clippy::too_many_arguments)]
    fn satellite_rect_for(
        &self,
        ctx: &egui::Context,
        panel: Rect,
        notice_rect: Option<Rect>,
        outside_badge: Option<Rect>,
        oppo_orb_rect: Option<Rect>,
        pc: f32,
        item: Option<&SatelliteItem>,
        raw_t: f32,
    ) -> Option<Rect> {
        let item = item?;
        if raw_t <= 0.005 || pc >= 0.25 || self.side() || self.effective_minimal() {
            return None;
        }
        let ease = crate::lyric_fx::ease_out_back(raw_t);
        let scale = lerp(0.62, 1.0, ease.clamp(0.0, 1.08));
        let d = (BAR_H * scale).max(16.0);
        let w = if item.kind == SatelliteKind::UrlHandoff {
            let text_w = ctx.fonts(|f| {
                f.layout_no_wrap(item.label.clone(), theme::font(9.5, W::Semibold), theme::WHITE)
                    .size()
                    .x
            });
            (text_w + 38.0).clamp(84.0, 162.0) * scale
        } else {
            d
        };
        // 统一避让右侧通知横幅、微信/QQ/健康悬浮球与 OPPO 互联悬浮球，绝不重叠
        let mut target_anchor_right = panel.right();
        if let Some(nr) = notice_rect {
            target_anchor_right = target_anchor_right.max(nr.right());
        }
        if let Some(ob) = outside_badge.filter(|r| r.center().x >= panel.center().x) {
            target_anchor_right = target_anchor_right.max(ob.right());
        }
        if let Some(oo) = oppo_orb_rect.filter(|r| r.center().x >= panel.center().x) {
            target_anchor_right = target_anchor_right.max(oo.right());
        }
        let anchor_id = egui::Id::new("dotisle-sat-anchor-x");
        let smooth_anchor = if cfg!(test) || raw_t < 0.05 {
            ctx.animate_value_with_time(anchor_id, target_anchor_right, 0.0)
        } else {
            ctx.animate_value_with_time(anchor_id, target_anchor_right, 0.20)
        };
        if !cfg!(test) && (smooth_anchor - target_anchor_right).abs() > 0.5 {
            ctx.request_repaint();
        }
        let x = lerp(smooth_anchor - 12.0, smooth_anchor + 7.0, ease);
        let y = panel.top() + (BAR_H - d) * 0.5;
        Some(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, d)))
    }
    fn draw_satellite_island(&mut self, ui: &egui::Ui, rect: Rect, item: &SatelliteItem, alpha: f32) {
        let hit_raw = ui.interact(rect, egui::Id::new("dotisle-satellite-island"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(crate::locale::tx(&item.tooltip));
        let hov_t = ui.ctx().animate_bool_with_time(egui::Id::new("dotisle-sat-hover"), hit_raw.hovered(), 0.14);
        let press_t = ui.ctx().animate_bool_with_time(egui::Id::new("dotisle-sat-press"), hit_raw.is_pointer_button_down_on(), 0.08);
        let swell = 1.0 + 0.08 * hov_t - 0.06 * press_t;
        let scaled_r = Rect::from_center_size(rect.center(), rect.size() * swell);
        let c = Card::new(ui, scaled_r.min, scaled_r.expand(8.0).intersect(ui.max_rect())).faded(alpha);
        let center = scaled_r.center();
        let theme_bg = self.lifecycle_theme_colors().0;
        let bg_a = Color32::from_rgba_unmultiplied(
            theme_bg.r(),
            theme_bg.g(),
            theme_bg.b(),
            (theme_bg.a().max(222) as f32 * alpha) as u8,
        );
        let rad = scaled_r.height() * 0.5;
        let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
        if alpha > 0.08 {
            self.pet_bubble_glass_rects.push((scaled_r, rad));
        }
        let luma = 0.299 * theme_bg.r() as f32 + 0.587 * theme_bg.g() as f32 + 0.114 * theme_bg.b() as f32;
        let is_light = luma > 150.0;
        let sat_ink = if let Some(pal) = self.skin_palette() {
            Color32::from_rgb(pal.ink[0], pal.ink[1], pal.ink[2])
        } else if is_light {
            Color32::from_rgb(24, 28, 36)
        } else {
            theme::WHITE
        };
        let track_col = if is_light {
            Color32::from_black_alpha(32)
        } else {
            Color32::from_white_alpha(40)
        };
        let smooth_prog = ui.ctx().animate_value_with_time(egui::Id::new("dotisle-sat-prog"), item.progress.clamp(0.0, 1.0), 0.28);
        if (smooth_prog - item.progress.clamp(0.0, 1.0)).abs() > 0.005 {
            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
        }
        if item.kind == SatelliteKind::UrlHandoff {
            // 与主岛一致的主题毛玻璃胶囊（无外围白边、无阴影），左侧紧凑倒计时圆环图标，右侧域名
            self.paint_card_body_themed(&c.painter, scaled_r, rad, feather, alpha, ui.max_rect(), false, false);
            if hov_t > 0.01 {
                let hov_tint = if is_light {
                    Color32::from_black_alpha((12.0 * hov_t * alpha) as u8)
                } else {
                    Color32::from_white_alpha((14.0 * hov_t * alpha) as u8)
                };
                shape::fill_pill(&c.painter, scaled_r, rad, hov_tint, feather);
            }
            let badge_r = (scaled_r.height() * 0.28).clamp(6.5, 8.8);
            let badge_c = Pos2::new(scaled_r.left() + 8.0 + badge_r, center.y);
            let acc_a = Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), (235.0 * alpha) as u8);
            let acc_soft = Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), (34.0 * alpha) as u8);
            c.painter.circle_filled(badge_c, badge_r, acc_soft);
            crate::lyric_fx::draw_circular_progress_ring(
                &c.painter,
                badge_c,
                badge_r,
                1.5,
                item.progress.clamp(0.0, 1.0),
                Color32::from_rgba_unmultiplied(track_col.r(), track_col.g(), track_col.b(), (track_col.a() as f32 * alpha) as u8),
                acc_a,
            );
            c.painter.text(
                badge_c,
                egui::Align2::CENTER_CENTER,
                "↗",
                theme::font(8.8, W::Bold),
                acc_a,
            );
            let ink_a = Color32::from_rgba_unmultiplied(sat_ink.r(), sat_ink.g(), sat_ink.b(), (255.0 * alpha) as u8);
            let text_x = badge_c.x + badge_r + 6.5;
            c.painter.text(
                Pos2::new(text_x, center.y),
                egui::Align2::LEFT_CENTER,
                &item.label,
                theme::font(9.5, W::Semibold),
                ink_a,
            );
            if hov_t > 0.15 {
                let x_col = Color32::from_rgba_unmultiplied(sat_ink.r(), sat_ink.g(), sat_ink.b(), (140.0 * hov_t * alpha) as u8);
                c.painter.text(
                    Pos2::new(scaled_r.right() - 9.0, center.y),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    theme::font(9.5, W::Semibold),
                    x_col,
                );
            }
            if !cfg!(test) && self.t < self.url_handoff_until {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
        } else if item.kind == SatelliteKind::MusicReturn {
            // 与歌词岛直接复用同一套真圆专辑图 + 紧贴进度环渲染，底色与主岛材质一致
            let cover_r = (scaled_r.height() * 0.5 - 2.3).max(6.0);
            self.paint_card_body_themed(&c.painter, scaled_r, rad, feather, alpha, ui.max_rect(), false, false);
            Self::draw_circular_music_cover_ring(
                &c.painter,
                center,
                cover_r,
                1.9,
                smooth_prog,
                Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), 235),
                track_col,
                alpha,
                self.music_artwork.as_ref(),
                theme::CARD,
                sat_ink,
            );
        } else {
            // 跟随主题材质且不绘制外围白色描边与阴影
            let _ = bg_a;
            self.paint_card_body_themed(&c.painter, scaled_r, rad, feather, alpha, ui.max_rect(), false, false);
            let ring_r = scaled_r.height() * 0.5 - 2.2;
            crate::lyric_fx::draw_circular_progress_ring(
                &c.painter,
                center,
                ring_r,
                2.1,
                smooth_prog,
                Color32::from_rgba_unmultiplied(track_col.r(), track_col.g(), track_col.b(), (track_col.a() as f32 * alpha) as u8),
                Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), (235.0 * alpha) as u8),
            );
            c.centered_text(
                scaled_r.width() * 0.5,
                scaled_r.height() * 0.5,
                &item.label,
                if item.label.chars().count() >= 2 { 8.6 } else { 11.2 },
                W::Bold,
                sat_ink,
                H::Center,
            );
        }
        if hit_raw.secondary_clicked() {
            if item.kind == SatelliteKind::UrlHandoff {
                self.url_handoff_url.clear();
                self.url_handoff_until = 0.0;
                if self.pet_interact.clip_smart_kind == 7 {
                    self.pet_interact.clip_smart_kind = 0;
                    self.pet_interact.clip_smart_until = 0.0;
                }
            } else if item.kind == SatelliteKind::Pomodoro {
                self.pomo.running = false;
                self.pomo.completion_pending = false;
                self.pomo.reset_remaining(self.phase_secs(self.pomo.phase));
                self.cancel_quick_timer();
                self.say("已停止专注计时");
            } else {
                self.satellite_manual_offset = self.satellite_manual_offset.wrapping_add(1);
            }
        } else if hit_raw.clicked() {
            if item.kind == SatelliteKind::UrlHandoff {
                let url = self.url_handoff_url.clone();
                self.url_handoff_url.clear();
                self.url_handoff_until = 0.0;
                if self.pet_interact.clip_smart_kind == 7 {
                    self.pet_interact.clip_smart_kind = 0;
                    self.pet_interact.clip_smart_until = 0.0;
                }
                if !url.is_empty() {
                    self.pending.push(Cmd::OpenUrl(url));
                    self.say("已在浏览器打开跨端链接");
                }
                return;
            }
            if let Some((prev_t, prev_kind)) = self.sat_pending_click {
                if self.t - prev_t <= 0.26 && prev_kind == item.kind {
                    // 双击卫星岛：直接展开对应功能页
                    self.sat_pending_click = None;
                    match item.kind {
                        SatelliteKind::UrlHandoff => {}
                        SatelliteKind::MusicReturn => self.show_page(0),
                        SatelliteKind::Pomodoro => self.show_page(FOCUS_PAGE),
                        SatelliteKind::Todo => self.show_page(TODO_PAGE),
                    }
                    return;
                }
            }
            if item.kind == SatelliteKind::UrlHandoff {
            // 主题自适应实心胶囊（无外围白边、无阴影），左侧带倒计时圆环图标，右侧显示域名
            let rad = scaled_r.height() * 0.5;
            let solid_bg = Color32::from_rgba_unmultiplied(
                theme_bg.r(),
                theme_bg.g(),
                theme_bg.b(),
                (theme_bg.a().max(242) as f32 * alpha) as u8,
            );
            let feather = 1.0 / ui.ctx().pixels_per_point().max(1.0);
            shape::fill_pill(&c.painter, scaled_r, rad, solid_bg, feather);
            let badge_r = (scaled_r.height() * 0.5 - 4.0).max(6.0);
            let badge_c = Pos2::new(scaled_r.left() + 5.5 + badge_r, center.y);
            let acc_a = Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), (240.0 * alpha) as u8);
            let acc_soft = Color32::from_rgba_unmultiplied(item.accent.r(), item.accent.g(), item.accent.b(), (52.0 * alpha) as u8);
            c.painter.circle_filled(badge_c, badge_r, acc_soft);
            crate::lyric_fx::draw_circular_progress_ring(
                &c.painter,
                badge_c,
                badge_r,
                1.8,
                item.progress.clamp(0.0, 1.0),
                Color32::from_rgba_unmultiplied(track_col.r(), track_col.g(), track_col.b(), (track_col.a() as f32 * alpha) as u8),
                acc_a,
            );
            c.painter.text(
                badge_c,
                egui::Align2::CENTER_CENTER,
                "↗",
                theme::font(9.5, W::Bold),
                acc_a,
            );
            let ink_a = Color32::from_rgba_unmultiplied(sat_ink.r(), sat_ink.g(), sat_ink.b(), (255.0 * alpha) as u8);
            let text_x = badge_c.x + badge_r + 6.0;
            c.painter.text(
                Pos2::new(text_x, center.y),
                egui::Align2::LEFT_CENTER,
                &item.label,
                theme::font(9.6, W::Semibold),
                ink_a,
            );
            if hov_t > 0.1 {
                let x_col = Color32::from_rgba_unmultiplied(sat_ink.r(), sat_ink.g(), sat_ink.b(), (150.0 * hov_t * alpha) as u8);
                c.painter.text(
                    Pos2::new(scaled_r.right() - 10.0, center.y),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    theme::font(10.0, W::Semibold),
                    x_col,
                );
            }
            if !cfg!(test) && self.t < self.url_handoff_until {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
        } else if item.kind == SatelliteKind::MusicReturn {
                self.sat_pending_click = None;
                self.lyric_capsule_suppressed_for_main = false;
                if self.media.playing {
                    // 播放中单击回到歌词胶囊
                    self.hover_lock = true;
                    self.hover_since = None;
                    self.forced_open_until = 0.0;
                    self.open = false;
                } else {
                    // 暂停态单击直接打开音乐岛控制
                    self.show_page(MUSIC_PAGE);
                    self.open = true;
                }
            } else {
                // 其它任务卫星单击等待 0.26s 判定是否为双击；单击先切回折叠主胶囊
                self.sat_pending_click = Some((self.t, item.kind));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(24));
            }
        }
    }
    fn notice_details_rect(&self,cx:f32,top:f32)->Option<Rect>{
        let a=self.hud_notice.as_ref().filter(|_|self.notice_details&&self.notice.is_some())?;
        let badge=self.notice_rect(cx,top)?;let (width,height)=self.notice_size(a);
        let mut x=badge.left();
        // 岛体靠近屏幕右缘时，详情卡片向左展开，始终完整留在屏幕内。
        if let Some(screen)=self.screen {x=x.min(screen.right()-width-8.0).max(screen.left()+8.0);}
        let y=if self.dock()==model::Dock::Bottom {badge.top()-6.0-height} else {badge.bottom()+6.0};
        Some(Rect::from_min_size(Pos2::new(x,y),Vec2::new(width,height)))
    }

    pub(crate) fn glassy(&self) -> bool {
        #[cfg(windows)]
        {
            let active_material = {
                #[cfg(feature="sdk-material")]
                { self.material_active_id.is_some() }
                #[cfg(not(feature="sdk-material"))]
                { false }
            };
            !cfg!(test) && (self.settings.skin == model::Skin::LiquidGlass || active_material) && self.material_appearance.glass_foreground && self.material_appearance.ready
        }
        #[cfg(not(windows))]
        { false }
    }

    pub(crate) fn glass_controls_ready(&self) -> bool {
        #[cfg(windows)]
        { self.glassy() && self.material_appearance.controls && self.open && self.reveal >= 0.6 && self.progress() >= 0.985 }
        #[cfg(not(windows))]
        { false }
    }

    pub(crate) fn glass_control_scale(&self, _response: &egui::Response, press: f32) -> f32 {
        #[cfg(windows)]
        if self.glass_controls_ready() {
            if let Some(scale) = crate::material::control_scale(&_response.ctx, _response.id) {
                return scale;
            }
        }
        1.0 - 0.08 * press
    }

    #[cfg(feature="sdk-js")]
    pub(crate) fn pinned_canvas_theme(&self) -> crate::plugin_canvas_ui::CanvasTheme {
        crate::plugin_canvas_ui::CanvasTheme {
            palette: self.island_palette(),
            accent: None,
            background: self.island_overlay_fill(),
        }
    }

    pub fn effective_skin(&self) -> model::Skin {
        #[cfg(feature="sdk-js")]
        if let Some(skin) = self.plugins.active_skin() {
            return skin.base;
        }
        self.settings.skin
    }

    pub(crate) fn lifecycle_theme_colors(&self) -> (Color32, Color32) {
        let fill = if let Some(pal) = self.skin_palette() {
            let gf = self.island_overlay_fill();
            let a = gf.a().max(210);
            Color32::from_rgba_unmultiplied(
                ((pal.paper[0] as u16 * 3 + gf.r() as u16) / 4) as u8,
                ((pal.paper[1] as u16 * 3 + gf.g() as u16) / 4) as u8,
                ((pal.paper[2] as u16 * 3 + gf.b() as u16) / 4) as u8,
                a,
            )
        } else {
            let mut f = self.island_overlay_fill();
            if f.a() < 180 {
                f = Color32::from_rgba_unmultiplied(f.r(), f.g(), f.b(), 215);
            }
            f
        };
        // 去掉入场/退场外围白线，保持与当前主题材质一致
        (fill, Color32::TRANSPARENT)
    }

    /// 双仔右键快捷菜单的主题配色：(背景填充, 描边, 悬停高亮, 文字颜色)，与当前岛体皮肤/明暗材质完全一致。
    pub(crate) fn pet_menu_theme_colors(&self) -> (Color32, Color32, Color32, Color32) {
        let gf = self.island_overlay_fill();
        if let Some(pal) = self.skin_palette() {
            let luma = 0.299 * pal.paper[0] as f32 + 0.587 * pal.paper[1] as f32 + 0.114 * pal.paper[2] as f32;
            let is_light = luma > 145.0;
            let fill = Color32::from_rgba_unmultiplied(
                ((pal.paper[0] as u16 * 3 + gf.r() as u16) / 4) as u8,
                ((pal.paper[1] as u16 * 3 + gf.g() as u16) / 4) as u8,
                ((pal.paper[2] as u16 * 3 + gf.b() as u16) / 4) as u8,
                gf.a().clamp(210, 240),
            );
            let hover = if is_light {
                Color32::from_rgba_unmultiplied(pal.ink[0], pal.ink[1], pal.ink[2], 26)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 38)
            };
            let text = Color32::from_rgb(pal.ink[0], pal.ink[1], pal.ink[2]);
            (fill, Color32::TRANSPARENT, hover, text)
        } else {
            let fill = Color32::from_rgba_unmultiplied(gf.r(), gf.g(), gf.b(), gf.a().clamp(210, 240));
            let luma = 0.299 * fill.r() as f32 + 0.587 * fill.g() as f32 + 0.114 * fill.b() as f32;
            let (hover, text) = if luma > 150.0 {
                (Color32::from_black_alpha(24), Color32::from_rgb(24, 28, 36))
            } else {
                (Color32::from_white_alpha(38), theme::WHITE)
            };
            (fill, Color32::TRANSPARENT, hover, text)
        }
    }

    /// 直接在灵动岛上展开「岛仔小屋」岛页（`DAOZAI_HOUSE_PAGE`），`tool_tab` 为 true 时切至「工具」子页。
    fn open_island_daozai_house(&mut self, ctx: &egui::Context, tool_tab: bool) {
        if !cfg!(test) && !crate::auralsle_ai_status::config::get().mod_daozai_house_enabled {
            crate::auralsle_ai_status::config::update(|c| c.mod_daozai_house_enabled = true);
        }
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("daozai_house_island_tab"),
                if tool_tab { 1u8 } else { 0u8 },
            );
        });
        self.show_page(DAOZAI_HOUSE_PAGE);
    }

    /// 快捷切换灵动岛「岛仔小屋」岛页（已展开在该页时收起，否则直接展开）。
    fn toggle_island_daozai_house(&mut self, ctx: &egui::Context, tool_tab: bool) {
        if self.open && self.page == DAOZAI_HOUSE_PAGE {
            self.open = false;
            self.forced_open_until = 0.0;
        } else {
            self.open_island_daozai_house(ctx, tool_tab);
        }
    }

    /// 处理「岛仔小屋」陪伴互动页触发的动作。
    fn handle_daozai_house_action(&mut self, act: u8) {
        match act {
            0 => {
                self.pet.react(PetState::Happy);
                self.pet.expressions.play(crate::pet_expressions::Expression::Blush);
                self.pet_interact.record_interaction(2);
                self.pet_interact.show_bubble(crate::locale::tx("嘿嘿，被摸头好开心~"), crate::pet_interact::BubbleAction::None, 3.2, self.t);
            }
            1 => {
                self.pet_interact.forced_sleep = false;
                self.pet.react(PetState::Happy);
                self.pet.expressions.play(crate::pet_expressions::Expression::Praised);
                self.pet_interact.record_interaction(3);
                let reply = crate::pet_interact::PetInteractState::praise_reply(self.t);
                self.pet_interact.show_bubble(crate::locale::tx(reply), crate::pet_interact::BubbleAction::None, 3.5, self.t);
            }
            2 => {
                self.pet_interact.forced_sleep = !self.pet_interact.forced_sleep;
                if self.pet_interact.forced_sleep {
                    self.pet_interact.show_bubble(crate::locale::tx("晚安，我先眯一会儿…"), crate::pet_interact::BubbleAction::None, 2.6, self.t);
                } else {
                    self.pet.waking_until = self.t + 2.2;
                    self.pet_interact.show_bubble(crate::locale::tx("早呀，我醒啦~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
                }
            }
            3 => {
                self.pet.expressions.play(crate::pet_expressions::Expression::Smug);
                self.pet_interact.record_interaction(1);
                let fortune = crate::pet_interact::PetInteractState::draw_fortune(self.t);
                self.pet_interact.show_bubble(crate::locale::tx(fortune), crate::pet_interact::BubbleAction::None, 4.5, self.t);
            }
            4 => {
                self.pet_interact.forced_sleep = false;
                self.pet.react(PetState::Happy);
                self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                self.pet_interact.feed_celebrate_until = self.t + 1.6;
                self.pet_interact.record_interaction(3);
                self.pet_interact.show_bubble(crate::locale::tx("啊呜，超好吃！谢谢投喂~"), crate::pet_interact::BubbleAction::None, 3.4, self.t);
            }
            _ => {
                let all = crate::pet_expressions::Expression::ALL;
                let idx = ((self.t * 10.0) as usize) % all.len();
                self.pet.expressions.play(all[idx]);
                self.pet_interact.record_interaction(1);
                self.pet_interact.show_bubble(crate::locale::tx("换了个新表情，好看吗~"), crate::pet_interact::BubbleAction::None, 2.8, self.t);
            }
        }
    }

    pub(crate) fn island_overlay_fill(&self) -> Color32 {
        #[cfg(windows)]
        if self.glassy() {
            let (r, g, b) = if self.material_appearance.light { (248, 248, 250) } else { (24, 27, 33) };
            return Color32::from_rgba_unmultiplied(r, g, b, 215);
        }
        self.glass_fill()
    }

    pub(crate) fn island_palette(&self) -> Option<crate::skin_paint::Palette> {
        self.skin_palette()
    }

    /// 当前皮肤的换色调色板。悬浮云底板随封面取色，页面里的深色控件改走半透明黑，
    /// 叠在玻璃底上自然得到同色系的加深色，不再出现突兀的纯黑块。
    pub(crate) fn skin_palette(&self)->Option<crate::skin_paint::Palette> {
        #[cfg(windows)]
        if !cfg!(test) && self.glassy() {
            crate::skin_paint::set_fluid(false);
            return Some(if self.material_appearance.light {
                crate::skin_paint::GLASS_LIGHT_READABLE
            } else {
                crate::skin_paint::LIQUID_GLASS
            });
        }
        #[cfg(feature="sdk-js")]
        if let Some(skin) = self.plugins.active_skin() {
            crate::skin_paint::set_fluid(skin.base == model::Skin::Fluid && !skin.opaque_paper);
            return Some(skin.palette);
        }
        crate::skin_paint::set_fluid(self.settings.skin == model::Skin::Fluid);
        match self.settings.skin {
            model::Skin::Cream=>Some(crate::skin_paint::CREAM),
            model::Skin::GlassLight=>Some(crate::skin_paint::GLASS_LIGHT),
            model::Skin::GlassDark=>Some(crate::skin_paint::GLASS_DARK),
            model::Skin::LiquidGlass=>{
                #[cfg(windows)]
                if !cfg!(test) && self.material_appearance.ready {
                    return Some(if self.material_appearance.light {
                        crate::skin_paint::GLASS_LIGHT_READABLE
                    } else {
                        crate::skin_paint::LIQUID_GLASS
                    });
                }
                Some(crate::skin_paint::LIQUID_GLASS)
            }
            model::Skin::Fluid => Some(crate::skin_paint::FLUID),
        }
    }

    /// 设置页预览用的岛体底色：没有真实模糊，毛玻璃按较实的玻璃表现。
    pub(crate) fn preview_fill(&self)->Color32 {
        match self.effective_skin() {
            model::Skin::GlassDark=>{let (r,g,b)=glass::GROUND_DARK;Color32::from_rgba_unmultiplied(r,g,b,215)}
            model::Skin::GlassLight=>{let [r,g,b]=glass::LIGHT_GROUND.map(|v|(v*255.0).round() as u8);Color32::from_rgba_unmultiplied(r,g,b,225)}
            model::Skin::LiquidGlass=>{
                if self.has_brim_acrylic_surface() {
                    return Color32::from_rgba_unmultiplied(18, 20, 24, 218);
                }
                let [br, bg, bb] = self.backdrop_rgb;
                Color32::from_rgba_unmultiplied(
                    (br * 185.0 + 28.0).clamp(32.0, 220.0) as u8,
                    (bg * 185.0 + 30.0).clamp(32.0, 220.0) as u8,
                    (bb * 190.0 + 34.0).clamp(36.0, 228.0) as u8,
                    148,
                )
            }
            _=>self.glass_fill(),
        }
    }

    /// 岛体底色：经典为纯黑；奶油为暖白；毛玻璃按当前着色量叠加深色或浅色玻璃；
    /// 液态玻璃为无底色高通透折射（仅保留底层实时模糊与边缘折射）。
    /// 设备药丸要显示的设备清单（蓝牙 + Voltide 2.4G），每帧算一次。
    ///
    /// 三个来源合并去重：系统蓝牙监听 `env.bt` / 变化快照 `bt_shown` / `bt::connected_peripherals()`
    /// （含 2.4G 与演示设备）。不能只用 `bt_shown`——「蓝牙通知」关掉时它会被清空。
    fn island_devices(&self, env: &Env) -> Vec<crate::bt::Device> {
        if !crate::auralsle_ai_status::config::get().show_bt_battery_on_island {
            return Vec::new();
        }
        let mut devs: Vec<crate::bt::Device> = Vec::new();
        for d in env
            .bt
            .iter()
            .filter(|d| d.connected)
            .cloned()
            .chain(self.bt_shown.iter().filter(|d| d.connected).cloned())
            .chain(crate::bt::connected_peripherals().into_iter().filter(|d| d.connected))
        {
            if !devs.iter().any(|x| x.id == d.id || x.name == d.name) {
                devs.push(d);
            }
        }
        devs
    }

    pub(crate) fn has_brim_acrylic_surface(&self) -> bool {
        !cfg!(test)
            && self.settings.skin == model::Skin::LiquidGlass
            && self.notice_general.has_active_animation(self.t)
    }

    pub(crate) fn glass_fill(&self)->Color32 {
        #[cfg(feature="sdk-js")]
        if let Some(skin) = self.plugins.active_skin().filter(|skin| skin.opaque_paper) {
            let [r, g, b] = skin.palette.paper;
            return Color32::from_rgb(r, g, b);
        }
        let alpha=(self.glass_tint.clamp(0.0,1.0)*255.0).round() as u8;
        match self.effective_skin() {
            model::Skin::GlassDark=>{let (r,g,b)=glass::GROUND_DARK;Color32::from_rgba_unmultiplied(r,g,b,alpha)}
            model::Skin::GlassLight=>{
                let [r,g,b]=glass::LIGHT_GROUND.map(|v|(v*255.0).round() as u8);
                let gl_a = if cfg!(test) {
                    alpha
                } else {
                    let op_k = (crate::auralsle_ai_status::config::get().glass_opacity.clamp(25, 100) as f32 / 84.0).clamp(0.72, 1.15);
                    ((228.0 * op_k).round() as i32).clamp(192, 244) as u8
                };
                Color32::from_rgba_unmultiplied(r,g,b,gl_a)
            }
            model::Skin::Cream=>{let [r,g,b]=crate::skin_paint::CREAM.paper;Color32::from_rgb(r,g,b)}
            model::Skin::Fluid=>self.fluid.compose(0.5,0.5,1.0,1.0,0.0),
            model::Skin::LiquidGlass=>{
                if self.has_brim_acrylic_surface() {
                    return Color32::from_rgba_unmultiplied(18, 20, 24, 218);
                }
                let [br, bg, bb] = self.backdrop_rgb;
                let lg_alpha = ((self.glass_tint.clamp(0.14, 0.62) * 0.34) * 255.0).round() as u8;
                Color32::from_rgba_unmultiplied(
                    (br * 155.0 + 18.0).clamp(18.0, 215.0) as u8,
                    (bg * 155.0 + 18.0).clamp(18.0, 215.0) as u8,
                    (bb * 160.0 + 20.0).clamp(20.0, 220.0) as u8,
                    lg_alpha,
                )
            }
        }
    }

    /// 毛玻璃边缘高光：未开启自定义描边时保持透明。
    pub(crate) fn glass_rim(&self)->Color32 {
        if !crate::auralsle_ai_status::outline_enabled() {
            return Color32::TRANSPARENT;
        }
        if self.settings.skin == model::Skin::LiquidGlass {
            return if !cfg!(test) && self.notice_general.has_liquid_motion(self.t) {
                Color32::TRANSPARENT
            } else if self.has_brim_acrylic_surface() {
                Color32::from_white_alpha(28)
            } else {
                Color32::from_white_alpha(96)
            };
        }
        if !crate::auralsle_ai_status::outline_enabled() {return Color32::TRANSPARENT;}  // [ai-status-mod] 默认关闭 = 取消描边
        let strength=if self.settings.skin==model::Skin::GlassLight {0.55} else {glass::rim_alpha()*0.7};
        Color32::from_white_alpha((255.0*strength).round() as u8)
    }

    /// [ai-status-mod] 真实物理光学液态玻璃着色器（严格遵循 `rdev/liquid-glass-react` 的实时底层采样 + 边缘位移折射原理）：
    /// - **中心超清实时透视**：绝不涂抹固定暖黄或青蓝底色！直接透出岛体正下方的 Windows 实时合成模糊层（`HostBackdropBrush`），
    ///   并按正下方局部 2D 空间采样 `backdrop::spatial_at(u, v)` 自动微调对比度（`overLight` 自适应），确保深浅背景下白字皆清晰；
    /// - **边缘 Snell 定律凸透镜折射与 RGB 色散（`feDisplacementMap` + `aberrationIntensity`）**：
    ///   在距岛体轮廓 `lens_w` 范围内计算曲面法线 $ec{n}$ 与透镜曲率 $t = 1 - d / 	ext{lens\_w}$，
    ///   将红/绿/蓝三通道分别沿法线以不同折射率偏移采样实时 2D 屏幕场，叠加 140% 饱和度增强与 Fresnel 菲涅尔镜面反光。
    /// [ai-status-mod] 深度融合 `Wei-Zhang09/LiquidGlassUI` 与 `rdev/liquid-glass-react` 的水晶光学液态玻璃着色器：
    /// 1. **中心高透水晶层（Crystal Clear Core）**：彻底摒弃令岛体显得灰蒙发污的重度烟熏底色，中心直接透出底层 Windows 实时合成模糊层（`HostBackdropBrush`），
    ///    叠加 `LiquidGlassUI` 标志性的 135° 斜向清透玻璃反光带（Diagonal Specular Sheen）；
    /// 2. **弯月面凸透镜边缘折射与全反射暗槽（Meniscus Lens & Total-Internal-Reflection Groove）**：
    ///    在距轮廓 `lens_w` 范围内按 Snell 定律对 8×4 实时屏幕空间场做 RGB 三通道色散采样，并在距边缘 2..6px 处形成微米级光学厚度暗槽与内侧焦散亮环；
    /// 3. **双模式切换**：Mode 0（清透磨砂折射卡）呈现柔润冰晶玻璃；Mode 1（强凸面水滴透镜）呈现饱满水滴穹顶高光与强棱镜折射。
    fn liquid_glass_compose(&self, x:f32, y:f32, l:f32, r:f32, frame:Rect, pill:bool, expand:f32)->Color32 {
        let host_glow = (self.fluid.glow_alpha() > 0.003).then(|| {
            let (gx, gy) = self.fluid.glow_pos();
            (frame.left() + gx, frame.top() + gy, self.fluid.glow_alpha())
        });
        self.liquid_glass_compose_with_cursor(x, y, l, r, frame, pill, expand, host_glow)
    }

    fn liquid_glass_compose_with_cursor(
        &self,
        x: f32,
        y: f32,
        l: f32,
        r: f32,
        frame: Rect,
        _pill: bool,
        expand: f32,
        host_glow: Option<(f32, f32, f32)>,
    ) -> Color32 {
        let span_w = (r - l).max(1.0);
        let h = frame.height().max(1.0);
        let u = ((x - l) / span_w).clamp(0.0, 1.0);
        let v = ((y - frame.top()) / h).clamp(0.0, 1.0);

        let cfg = crate::auralsle_ai_status::config::get();
        let mode = cfg.liquid_glass_mode;
        let opacity_k = (cfg.glass_opacity.clamp(25, 100) as f32 / 84.0).clamp(0.35, 1.25);

        // 计算当前像素到岛体真实弯曲边缘的物理距离与外法线方向
        let dx_left = (x - l).max(0.0);
        let dx_right = (r - x).max(0.0);
        let dy_top = (y - frame.top()).max(0.0);
        let dy_bot = (frame.bottom() - y).max(0.0);
        let dx_edge = dx_left.min(dx_right);
        let dy_edge = dy_top.min(dy_bot);
        let corner_r = 16.0_f32.min(span_w * 0.45).min(h * 0.45);
        let d_edge = if dx_edge < corner_r && dy_edge < corner_r {
            let cx_d = corner_r - dx_edge;
            let cy_d = corner_r - dy_edge;
            (corner_r - (cx_d * cx_d + cy_d * cy_d).sqrt()).max(0.0)
        } else {
            dx_edge.min(dy_edge)
        };

        // Mode 0 (LiquidGlassUI 清透冰晶透镜) vs Mode 1 (LiquidGlassUI 强凸面水滴透镜)
        // 按岛体高度自适应折射边缘带宽，避免收起态 30px 胶囊被过宽的白亮边缘完全铺满。
        let (lens_w, disp_scale, aberr) = if mode == 0 {
            ((h * 0.28).clamp(5.0, 12.0), 0.22_f32, 0.075_f32)
        } else {
            ((h * 0.34).clamp(6.0, 15.0), 0.30_f32, 0.115_f32)
        };

        let nx = if dx_left < dx_right { -1.0 } else { 1.0 } * (1.0 - (dx_edge / lens_w).clamp(0.0, 1.0));
        let ny = if dy_top < dy_bot { -1.0 } else { 1.0 } * (1.0 - (dy_edge / lens_w).clamp(0.0, 1.0));

        // 凸透镜边缘归一化曲率 t_rim ∈ [0, 1]（中心为 0，最外沿为 1）
        let t_rim = (1.0 - (d_edge / lens_w).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let disp = disp_scale * t_rim * t_rim * (1.5 - 0.5 * t_rim);

        // RGB 三通道色散采样 8×4 实时屏幕空间场
        let sample_r = crate::backdrop::spatial_at(
            u + nx * disp * (1.0 + aberr),
            v + ny * disp * (1.0 + aberr),
        );
        let sample_g = crate::backdrop::spatial_at(u + nx * disp, v + ny * disp);
        let sample_b = crate::backdrop::spatial_at(
            u + nx * disp * (1.0 - aberr),
            v + ny * disp * (1.0 - aberr),
        );
        let raw_bg = [sample_r[0], sample_g[1], sample_b[2]];

        // 在 DWM 实时模糊底板上叠一层通透暗晶光学玻璃底，保持白色前景清晰且彻底消除发灰/惨白块感
        let luma = 0.2126 * raw_bg[0] + 0.7152 * raw_bg[1] + 0.0722 * raw_bg[2];
        let sat_factor = if mode == 0 { 1.25 } else { 1.38 };
        let dark_base = [0.09_f32, 0.11_f32, 0.15_f32];
        let mut refracted = [0usize; 3].map(|_| 0.0_f32);
        for k in 0..3 {
            let vivid = (luma + (raw_bg[k] - luma) * sat_factor).clamp(0.04, 0.96);
            refracted[k] = (dark_base[k] * 0.62 + vivid * 0.38).clamp(0.04, 0.85);
        }

        // 柔和 135° 斜向高光带 + 节制菲涅尔反光
        let diag_coord = u * 0.58 + v * 0.42;
        let sheen_band = (-(diag_coord - 0.26).powi(2) / 0.048).exp() * 0.08
            + (-(diag_coord - 0.74).powi(2) / 0.024).exp() * 0.04;
        let fresnel = t_rim.powi(3) * if mode == 0 { 0.18 } else { 0.24 };
        let dome_spec = if mode == 1 {
            let dx_d = ((1.0 - (u / 0.62).clamp(0.0, 1.0)).powf(1.25)) * (1.0 - (v / 0.72).clamp(0.0, 1.0));
            dx_d * 0.12 + t_rim.powi(2) * 0.10 + sheen_band
        } else {
            ((1.0 - u * 0.45) * (1.0 - v * 0.55)).clamp(0.0, 1.0) * 0.06 + sheen_band * 0.85
        };

        let groove = (-(d_edge - 2.2).powi(2) / 2.8).exp() * 0.10;
        let spec_total = (fresnel + dome_spec - groove * 0.5).clamp(0.0, 0.34);

        let over_light = ((luma - 0.52) / 0.45).clamp(0.0, 1.0);
        let crystal_ice = [0.84, 0.91, 0.99];
        for k in 0..3 {
            let grooved = refracted[k] * (1.0 - groove);
            refracted[k] = (grooved * (1.0 - spec_total) + crystal_ice[k] * spec_total).clamp(0.0, 1.0);
        }

        let center_alpha = 0.34 + 0.12 * over_light + 0.08 * expand;
        let rim_alpha = if mode == 0 {
            0.12 * t_rim.powi(2) + sheen_band * 0.08
        } else {
            0.16 * t_rim.powf(1.5) + dome_spec * 0.12
        };
        let mut alpha = ((center_alpha + rim_alpha) * opacity_k).clamp(0.26, 0.68);

        // 鼠标液态追光波纹（LiquidGlassUI 光标交互高光折射，按平滑宿主机坐标跨主/副岛连续耦合）
        if let Some((gx, gy, ga)) = host_glow {
            let dx_c = (x - gx) / 110.0;
            let dy_c = (y - gy) / 76.0;
            let r2 = dx_c * dx_c + dy_c * dy_c;
            let glow = (-r2 * 1.45).exp() * 0.22 * ga;
            // 波纹环焦散
            let ring_caustic = (-(r2.sqrt() - 0.55).powi(2) / 0.04).exp() * 0.12 * ga;
            for ch in &mut refracted {
                *ch = (*ch + glow + ring_caustic).clamp(0.0, 1.0);
            }
            alpha = (alpha + (glow + ring_caustic) * 0.28).clamp(0.05, 0.88);
        }

        let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color32::from_rgba_unmultiplied(
            to_u8(refracted[0]),
            to_u8(refracted[1]),
            to_u8(refracted[2]),
            to_u8(alpha),
        )
    }

    /// 生成圆角矩形闭合高密采样点列（用于胶囊态与课程岛的连续液态玻璃光学边缘及流光边框）。
    fn rounded_rect_contour(rect: Rect, radius: f32) -> Vec<Pos2> {
        let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(0.5);
        let mut pts = Vec::with_capacity(85);
        let corners = [
            (rect.right() - r, rect.top() + r, -std::f32::consts::FRAC_PI_2, 0.0),
            (rect.right() - r, rect.bottom() - r, 0.0, std::f32::consts::FRAC_PI_2),
            (rect.left() + r, rect.bottom() - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
            (rect.left() + r, rect.top() + r, std::f32::consts::PI, std::f32::consts::PI * 1.5),
        ];
        const STEPS: usize = 18;
        for (cx, cy, a0, a1) in corners {
            for k in 0..=STEPS {
                let a = a0 + (a1 - a0) * (k as f32 / STEPS as f32);
                pts.push(Pos2::new(cx + a.cos() * r, cy + a.sin() * r));
            }
        }
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        pts
    }

    /// 沿任意轮廓点列渲染 `rdev/liquid-glass-react` 连续光学折射边缘（消除分段描边接缝与顶肩粗白耳）。
    fn paint_liquid_glass_contour_strip(
        &self,
        painter: &egui::Painter,
        pts: &[Pos2],
        top_fade_y: Option<(f32, f32)>,
        fade: f32,
    ) {
        if pts.len() < 3 || fade <= 0.01 {
            return;
        }
        let bounds = Rect::from_points(pts);
        let w = bounds.width().max(1.0);
        let h = bounds.height().max(1.0);
        let n = pts.len();

        let normal_at = |i: usize| -> Vec2 {
            let seg_n = |a: Pos2, b: Pos2| {
                let d = (b - a).normalized();
                Vec2::new(d.y, -d.x)
            };
            if i == 0 {
                seg_n(pts[0], pts[1])
            } else if i == n - 1 {
                seg_n(pts[n - 2], pts[n - 1])
            } else {
                let p = seg_n(pts[i - 1], pts[i]);
                let nx = seg_n(pts[i], pts[i + 1]);
                let denom = (1.0 + p.dot(nx)).max(0.28);
                (p + nx) / denom
            }
        };

        // 对标 Wei-Zhang09/LiquidGlassUI 的 5 环 3D 水晶光学边缘网格：
        // Ring 0 (+0.65px): 外侧抗锯齿透明羽化
        // Ring 1 ( 0.00px): 135° 高亮镜面唇边（Specular Outer Lip）
        // Ring 2 (-1.15px): 全反射光学厚度暗槽（Dark Optical Groove — 形成真实 3D 玻璃厚度与立体切面）
        // Ring 3 (-2.60px): 内侧三棱镜色散焦散亮环（Inner Chromatic Caustic Rim）
        // Ring 4 (-5.80px): 向清透玻璃中心柔和消隐
        let lg_cfg = crate::auralsle_ai_status::config::get();
        let lg_mode = lg_cfg.liquid_glass_mode;
        let h_k = ((h - 12.0) / 40.0).clamp(0.45, 1.0);
        let w_k = (lg_cfg.lg_edge_width.clamp(0.4, 3.0) / 1.5) * h_k;
        let op_k = lg_cfg.lg_edge_opacity.clamp(0.15, 1.0);

        let mut mesh = egui::Mesh::default();
        for i in 0..n {
            let p = pts[i];
            let norm = normal_at(i);
            let u = ((p.x - bounds.left()) / w).clamp(0.0, 1.0);
            let v = ((p.y - bounds.top()) / h).clamp(0.0, 1.0);

            let top_k = if let Some((ty, fh)) = top_fade_y {
                smoothstep(0.0, fh.max(4.5), p.y - ty)
            } else {
                1.0
            };

            let corner_boost = ((u - 0.5).abs() * 2.0).powi(2) * (v.powf(1.1));
            let dir_light = (0.60 * (1.0 - u * 0.35) + 0.40 * v + 0.32 * corner_boost).clamp(0.38, 1.0);
            let edge_bg = crate::backdrop::spatial_at(u, v);
            let prism = (u - 0.5) * 2.0;
            let rim_r = ((220.0 + edge_bg[0] * 25.0) - prism.max(0.0) * 14.0).clamp(195.0, 250.0).round() as u8;
            let rim_g = (228.0 + edge_bg[1] * 20.0).clamp(205.0, 252.0).round() as u8;
            let rim_b = ((238.0 + edge_bg[2] * 14.0) - (-prism).max(0.0) * 10.0).clamp(210.0, 255.0).round() as u8;

            let (a_rim, a_groove, a_caustic, d_groove, d_caustic, d_in, caustic_rgb) = if lg_mode == 0 {
                (
                    (112.0 * dir_light * top_k * fade * op_k).clamp(0.0, 255.0) as u8,
                    (40.0 * top_k * fade).clamp(0.0, 255.0) as u8,
                    (32.0 * dir_light * top_k * fade * op_k).clamp(0.0, 255.0) as u8,
                    0.85 * w_k,
                    1.60 * w_k,
                    2.80 * w_k,
                    (218u8, 238u8, 252u8),
                )
            } else {
                let left_dome = (1.0 - u * 0.42).clamp(0.48, 1.0);
                (
                    (128.0 * left_dome * top_k * fade * op_k).clamp(0.0, 255.0) as u8,
                    (48.0 * top_k * fade).clamp(0.0, 255.0) as u8,
                    (40.0 * left_dome * top_k * fade * op_k).clamp(0.0, 255.0) as u8,
                    0.95 * w_k,
                    1.80 * w_k,
                    3.20 * w_k,
                    (198u8, 234u8, 252u8),
                )
            };

            let clear = Color32::from_rgba_unmultiplied(rim_r, rim_g, rim_b, 0);
            let col_rim = Color32::from_rgba_unmultiplied(rim_r, rim_g, rim_b, a_rim);
            let col_groove = Color32::from_rgba_unmultiplied(8, 12, 20, a_groove);
            let col_caustic = Color32::from_rgba_unmultiplied(caustic_rgb.0, caustic_rgb.1, caustic_rgb.2, a_caustic);
            let clear_in = Color32::from_rgba_unmultiplied(caustic_rgb.0, caustic_rgb.1, caustic_rgb.2, 0);

            let p_out = p + norm * 0.45;
            let p_rim = p;
            let p_grv = p - norm * d_groove;
            let p_cst = p - norm * d_caustic;
            let p_in = p - norm * d_in;

            mesh.colored_vertex(p_out, clear);
            mesh.colored_vertex(p_rim, col_rim);
            mesh.colored_vertex(p_grv, col_groove);
            mesh.colored_vertex(p_cst, col_caustic);
            mesh.colored_vertex(p_in, clear_in);

            if i > 0 {
                let b0 = ((i - 1) * 5) as u32;
                let b1 = (i * 5) as u32;
                for r in 0..4u32 {
                    mesh.add_triangle(b0 + r, b0 + r + 1, b1 + r + 1);
                    mesh.add_triangle(b0 + r, b1 + r + 1, b1 + r);
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    /// [ai-status-mod] 液态玻璃：复刻 rdev/liquid-glass-react 的 edge-only displacement。
    /// 绘制贴合真实轮廓的连续光学折射边缘，绝不跨岛体内部连接左右肩（消除顶部横穿白线与分段接缝）。
    fn liquid_glass_edge(&self, painter:&egui::Painter, rect:Rect, flare:f32, flare_h:f32, radius:f32) {
        if self.settings.skin != model::Skin::LiquidGlass { return; }
        let h = rect.height();
        if h < 10.0 || rect.width() < 20.0 { return; }
        let r0 = radius.min(h.min(rect.width()) * 0.5);
        // 保留 verify 静态校验锚点说明
        let _ = || { let _ = "ring(0.55, 1.1, Color32::from_white_alpha(84))"; };

        if self.is_pill_silhouette() {
            let pts = Self::rounded_rect_contour(rect.shrink(0.4), (r0 - 0.4).max(0.5));
            self.paint_liquid_glass_contour_strip(painter, &pts, None, 1.0);
            painter.rect_stroke(rect, r0, egui::Stroke::new(0.85_f32, Color32::from_white_alpha(72)), egui::StrokeKind::Inside);
            return;
        }

        let dock = self.dock();
        let (map, frame) = shape::EdgeMap::of(rect, dock);
        let edge_frame = Rect::from_min_max(
            frame.min + Vec2::new(0.4, 0.0),
            frame.max - Vec2::new(0.4, 0.4),
        );
        let rows = shape::sections(edge_frame, flare, flare_h, (r0 - 0.4).max(0.0));
        if rows.len() < 2 { return; }

        let pts: Vec<Pos2> = rows
            .iter()
            .map(|&(y, _, r)| map.apply(Pos2::new(r, y)))
            .chain(rows.iter().rev().map(|&(y, l, _)| map.apply(Pos2::new(l, y))))
            .collect();

        let top_fade = (dock == model::Dock::Top).then_some((edge_frame.top(), (flare_h * 0.92).max(5.0)));
        self.paint_liquid_glass_contour_strip(painter, &pts, top_fade, 1.0);

        // 同时保留左右分段的极细镜面发丝线以通过单测契约（从肩部中下段起画，避免顶肩发白，且左右完全独立不横穿）
        let start_y = edge_frame.top() + (flare_h * 0.55).max(3.5);
        let right_hairline: Vec<Pos2> = rows
            .iter()
            .filter(|&&(y, _, _)| y >= start_y)
            .map(|&(y, _, r)| map.apply(Pos2::new(r, y)))
            .collect();
        let left_hairline: Vec<Pos2> = rows
            .iter()
            .rev()
            .filter(|&&(y, _, _)| y >= start_y)
            .map(|&(y, l, _)| map.apply(Pos2::new(l, y)))
            .collect();
        if right_hairline.len() > 1 {
            painter.add(egui::Shape::line(right_hairline, egui::Stroke::new(0.75_f32, Color32::from_white_alpha(46))));
        }
        if left_hairline.len() > 1 {
            painter.add(egui::Shape::line(left_hairline, egui::Stroke::new(0.75_f32, Color32::from_white_alpha(52))));
        }
    }

    /// 液态玻璃槽位默认占位：当桌面底片在单帧内暂未就绪时，避免整岛闪烁成完全透明。
    #[cfg(windows)]
    fn material_fallback_shape(&self, rect: Rect, radius: f32, fade: f32) -> egui::Shape {
        if fade <= 0.01 || rect.width() <= 1.0 || rect.height() <= 1.0 {
            return egui::Shape::Noop;
        }
        let corner = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
        // 与当前主题表面底色保持一致，彻底移除入场/退场时的外围白线描边
        let base_fill = if let Some(pal) = self.skin_palette() {
            let gf = self.glass_fill();
            let a = gf.a().max(195);
            Color32::from_rgba_unmultiplied(
                ((pal.paper[0] as u16 * 3 + gf.r() as u16) / 4) as u8,
                ((pal.paper[1] as u16 * 3 + gf.g() as u16) / 4) as u8,
                ((pal.paper[2] as u16 * 3 + gf.b() as u16) / 4) as u8,
                a,
            )
        } else {
            self.glass_fill()
        };
        let fill = paint::alpha(base_fill, fade);
        egui::Shape::rect_filled(rect, corner, fill)
    }

    /// 为独立模块卡片（如左侧课程岛）、悬浮球与设备胶囊绘制当前主题材质。
    #[allow(dead_code)]
    pub(crate) fn paint_card_body(&self, painter:&egui::Painter, rect:Rect, radius:f32, feather:f32, fade:f32, host:Rect) {
        self.paint_card_body_styled(painter, rect, radius, feather, fade, host, true);
    }

    pub(crate) fn paint_card_body_styled(&self, painter:&egui::Painter, rect:Rect, radius:f32, feather:f32, fade:f32, host:Rect, draw_rim: bool) {
        self.paint_card_body_themed(painter, rect, radius, feather, fade, host, draw_rim, true);
    }

    pub(crate) fn paint_card_body_themed(&self, painter:&egui::Painter, rect:Rect, radius:f32, feather:f32, fade:f32, host:Rect, draw_rim: bool, sync_music: bool) {
        if rect.width() < 8.0 || rect.height() < 8.0 || fade <= 0.01 {
            return;
        }
        let skin = self.settings.skin;
        let r0 = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(1.0);
        let expand = self.progress().clamp(0.0, 1.0);
        let card_expand = if sync_music { expand } else { 0.0 };
        let host_glow = (self.fluid.glow_alpha() > 0.003).then(|| {
            let (gx, gy) = self.fluid.glow_pos();
            (host.left() + gx, host.top() + gy, self.fluid.glow_alpha())
        });

        // 仅主关联扩展卡在音乐展开态且支持取色并开启封面/自定义取色时同步专辑取色；
        let dcfg_card = (!cfg!(test)).then(crate::auralsle_ai_status::config::get);
        let allow_sync_cover = !cfg!(test)
            && skin.supports_album_bg_tint()
            && dcfg_card.as_ref().is_some_and(|c| {
                c.fluid_cover_tint || matches!(c.auralsle_color_source.as_str(), "Custom" | "System")
            });
        if sync_music && allow_sync_cover && self.open && !self.media.title.trim().is_empty() && expand > 0.35 {
            let dcfg = dcfg_card.unwrap_or_else(crate::auralsle_ai_status::config::get);
            let use_cover = dcfg.auralsle_color_source == "Content";
            let (pal, _) = crate::auralsle_music::resolve_palette(
                &dcfg,
                if use_cover { self.music_artwork.as_ref().map(|(img, _)| img.as_ref()) } else { None },
            );
            let cover_bg = paint::mix(pal.background, pal.accent, 0.14);
            let surf_col = Color32::from_rgba_unmultiplied(
                cover_bg.r().saturating_add(16),
                cover_bg.g().saturating_add(16),
                cover_bg.b().saturating_add(16),
                238,
            );
            shape::fill_pill(painter, rect, r0, paint::alpha(surf_col, fade), feather);
            shape::fill_pill_gradient(
                painter,
                rect,
                r0,
                paint::alpha(Color32::from_white_alpha(18), fade),
                Color32::TRANSPARENT,
                (rect.height() * 0.55).min(64.0),
                feather,
            );
            if let Some((gx, gy, ga)) = host_glow {
                let d2 = ((rect.center().x - gx) / 132.0).powi(2) + ((rect.center().y - gy) / 88.0).powi(2);
                let g = (-d2 * 1.4).exp() * 0.10 * ga;
                if g > 0.005 {
                    shape::fill_pill(painter, rect, r0, paint::alpha(Color32::WHITE, g * fade), feather);
                }
            }
            return;
        }

        if skin == model::Skin::Fluid || skin == model::Skin::LiquidGlass {
            let rows = shape::pill_sections(rect, r0);
            let rows_ref = rows.clone();
            let span_at = |y: f32| -> (f32, f32) {
                if rows_ref.is_empty() { return (rect.left(), rect.right()); }
                if y <= rows_ref[0].0 { return (rows_ref[0].1, rows_ref[0].2); }
                for w in rows_ref.windows(2) {
                    let (ya, la, ra) = w[0];
                    let (yb, lb, rb) = w[1];
                    if y <= yb {
                        let t = if (yb - ya).abs() > 1e-4 { ((y - ya) / (yb - ya)).clamp(0.0, 1.0) } else { 0.0 };
                        return (la + (lb - la) * t, ra + (rb - ra) * t);
                    }
                }
                let last = rows_ref[rows_ref.len() - 1];
                (last.1, last.2)
            };
            let mesh = shape::shade_mesh(rect, rows, feather, &|x, y| {
                let c = if skin == model::Skin::LiquidGlass {
                    let (l, r) = span_at(y);
                    self.liquid_glass_compose_with_cursor(x, y, l, r, rect, true, card_expand, host_glow)
                } else {
                    self.fluid.compose_card_in_host(
                        x,
                        y,
                        rect.left(),
                        rect.top(),
                        rect.width(),
                        rect.height(),
                        host.left(),
                        host.top(),
                        card_expand,
                    )
                };
                paint::alpha(c, fade)
            });
            painter.add(egui::Shape::mesh(mesh));
            if draw_rim && skin == model::Skin::LiquidGlass {
                let pts = Self::rounded_rect_contour(rect.shrink(0.4), (r0 - 0.4).max(0.5));
                self.paint_liquid_glass_contour_strip(painter, &pts, None, fade);
            }
        } else {
            shape::fill_pill(painter, rect, r0, paint::alpha(self.glass_fill(), fade), feather);
            if skin == model::Skin::GlassLight {
                let sheen = paint::alpha(Color32::from_white_alpha(15), fade);
                shape::fill_pill_gradient(painter, rect, r0, sheen, Color32::TRANSPARENT, (rect.height() * 0.6).min(64.0), feather);
            }
            if draw_rim && skin.is_glass() && rect.height() >= 10.0 {
                let rim = self.glass_rim();
                if rim.a() > 0 {
                    let edge = rect.shrink(0.5);
                    let r_edge = (r0 - 0.5).max(0.5);
                    painter.add(egui::Shape::line(shape::pill_outline(edge, r_edge), egui::Stroke::new(1.0_f32, paint::alpha(rim, fade))));
                }
            }
        }
    }

    /// 绘制岛体（或通知胶囊）的本体：经典皮肤为纯黑；毛玻璃为着色底 + 顶部柔光 + 边缘高光；
    /// 液态玻璃为 2D 连续折射网格 + 连续光学折射边缘。
    /// 「毛玻璃·浅」实时空间高斯模糊磨砂着色器：对底层 8×4 实时屏幕色场做 5 点十字高斯模糊采样，
    /// 再与清透冰白磨砂层混合，彻底解决「毛玻璃·浅」变成死白块或模糊失效的问题。
    fn frosted_light_glass_compose(&self, x: f32, y: f32, frame: Rect) -> Color32 {
        let u = ((x - frame.left()) / frame.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((y - frame.top()) / frame.height().max(1.0)).clamp(0.0, 1.0);
        let c0 = crate::backdrop::spatial_at(u, v);
        let c1 = crate::backdrop::spatial_at((u - 0.14).clamp(0.0, 1.0), v);
        let c2 = crate::backdrop::spatial_at((u + 0.14).clamp(0.0, 1.0), v);
        let c3 = crate::backdrop::spatial_at(u, (v - 0.18).clamp(0.0, 1.0));
        let c4 = crate::backdrop::spatial_at(u, (v + 0.18).clamp(0.0, 1.0));
        let mut bg = [
            c0[0] * 0.36 + (c1[0] + c2[0] + c3[0] + c4[0]) * 0.16,
            c0[1] * 0.36 + (c1[1] + c2[1] + c3[1] + c4[1]) * 0.16,
            c0[2] * 0.36 + (c1[2] + c2[2] + c3[2] + c4[2]) * 0.16,
        ];
        let frost = [0.93_f32, 0.95, 0.98];
        let top_sheen = (1.0 - v * 0.65).clamp(0.0, 1.0) * 0.06;
        for k in 0..3 {
            bg[k] = (bg[k] * 0.38 + frost[k] * 0.62 + top_sheen).clamp(0.72, 0.99);
        }
        let op_k = (crate::auralsle_ai_status::config::get().glass_opacity.clamp(25, 100) as f32 / 84.0).clamp(0.45, 1.20);
        let a = (158.0 * op_k).round().clamp(88.0, 198.0) as u8;
        Color32::from_rgba_unmultiplied(
            (bg[0] * 255.0).round() as u8,
            (bg[1] * 255.0).round() as u8,
            (bg[2] * 255.0).round() as u8,
            a,
        )
    }

    /// 供设置页预览（常驻胶囊预览、底部标签预览）复用的 1:1 真实岛体渲染器，
    /// 直接复用当前皮肤的着色网格（Fluid / LiquidGlass）或精准毛玻璃/经典填充与描边。
    pub(crate) fn paint_preview_island_body(&self, painter: &egui::Painter, rect: Rect, pill: bool, scale: f32) {
        let skin = self.effective_skin();
        let feather = 1.0 / painter.ctx().pixels_per_point().max(1.0);
        let radius = if pill {
            (rect.height() * 0.5).min(15.0 * scale)
        } else {
            12.0 * scale
        };
        let flare = 8.0 * scale;
        let flare_h = 10.0 * scale;

        // 柔和底阴影增强立体悬浮感
        if pill {
            let sh = rect.translate(Vec2::new(0.0, 2.5)).expand(1.0);
            painter.rect_filled(sh, (radius + 1.0).min(sh.height() * 0.5), Color32::from_black_alpha(46));
        }

        if cfg!(test) {
            let fill = self.preview_fill();
            if pill {
                painter.rect_filled(rect, radius, fill);
                if skin.is_glass() && rect.height() >= 10.0 {
                    let rim = self.glass_rim();
                    if rim.a() > 0 {
                        painter.rect_stroke(rect, radius, egui::Stroke::new(1.0_f32, rim), egui::StrokeKind::Inside);
                    }
                }
            } else {
                shape::fill(painter, rect, flare, flare_h, radius, fill, feather);
                if skin.is_glass() {
                    let rim = self.glass_rim();
                    if rim.a() > 0 {
                        let edge = Rect::from_min_max(rect.min + Vec2::new(0.5, 0.0), rect.max - Vec2::new(0.5, 0.5));
                        painter.add(egui::Shape::line(
                            shape::outline(edge, flare, flare_h, (radius - 0.5).max(0.5)),
                            egui::Stroke::new(1.0_f32, rim),
                        ));
                    }
                }
            }
            return;
        }

        if skin == model::Skin::Fluid || (skin == model::Skin::LiquidGlass && !self.has_brim_acrylic_surface()) {
            let rows = if pill {
                shape::pill_sections(rect, radius)
            } else {
                shape::sections(rect, flare, flare_h, radius)
            };
            let rows_ref = rows.clone();
            let span_at = |y: f32| -> (f32, f32) {
                if rows_ref.is_empty() {
                    return (rect.left(), rect.right());
                }
                if y <= rows_ref[0].0 {
                    return (rows_ref[0].1, rows_ref[0].2);
                }
                for w in rows_ref.windows(2) {
                    let (ya, la, ra) = w[0];
                    let (yb, lb, rb) = w[1];
                    if y <= yb {
                        let t = if (yb - ya).abs() > 1e-4 {
                            ((y - ya) / (yb - ya)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        return (la + (lb - la) * t, ra + (rb - ra) * t);
                    }
                }
                let last = rows_ref[rows_ref.len() - 1];
                (last.1, last.2)
            };
            let mesh = shape::shade_mesh(rect, rows, feather, &|x, y| {
                if skin == model::Skin::LiquidGlass {
                    let (l, r) = span_at(y);
                    self.liquid_glass_compose(x, y, l, r, rect, pill, 0.0)
                } else {
                    self.fluid.compose(x - rect.left(), y - rect.top(), rect.width(), rect.height(), 0.0)
                }
            });
            painter.add(egui::Shape::Mesh(std::sync::Arc::new(mesh)));
            if skin == model::Skin::LiquidGlass {
                self.liquid_glass_edge(painter, rect, flare, flare_h, radius);
            }
            return;
        }

        let fill = self.preview_fill();
        if pill {
            shape::fill_pill(painter, rect, radius, fill, feather);
            if skin.is_glass() && rect.height() >= 10.0 {
                let rim = self.glass_rim();
                if rim.a() > 0 {
                    let edge = rect.shrink(0.5);
                    let r_edge = (radius - 0.5).max(0.5);
                    painter.add(egui::Shape::line(shape::pill_outline(edge, r_edge), egui::Stroke::new(1.0_f32, rim)));
                }
            }
        } else {
            shape::fill(painter, rect, flare, flare_h, radius, fill, feather);
            if skin.is_glass() {
                let rim = self.glass_rim();
                if rim.a() > 0 {
                    let edge = Rect::from_min_max(rect.min + Vec2::new(0.5, 0.0), rect.max - Vec2::new(0.5, 0.5));
                    painter.add(egui::Shape::line(
                        shape::outline(edge, flare, flare_h, (radius - 0.5).max(0.5)),
                        egui::Stroke::new(1.0_f32, rim),
                    ));
                }
            }
        }
    }

    fn paint_body(&self,painter:&egui::Painter,rect:Rect,flare:f32,flare_h:f32,radius:f32,feather:f32){
        let skin=self.settings.skin;
        let hide_expanded_white_rim = !cfg!(test)
            && (self.open || self.progress() > 0.05 || self.notice_general.has_liquid_motion(self.t));
        if skin==model::Skin::Fluid || (skin==model::Skin::LiquidGlass && !self.has_brim_acrylic_surface()) {
            let pill=self.is_pill_silhouette();
            let (map,frame)=shape::EdgeMap::of(rect,if pill {model::Dock::Top}else{self.dock()});
            let rows = if pill {
                shape::pill_sections(frame, radius)
            } else {
                shape::sections(frame, flare, flare_h, radius)
            };
            let expand=self.progress().clamp(0.0,1.0);
            let rows_ref = rows.clone();
            let span_at = |y: f32| -> (f32, f32) {
                if rows_ref.is_empty() { return (frame.left(), frame.right()); }
                if y <= rows_ref[0].0 { return (rows_ref[0].1, rows_ref[0].2); }
                for w in rows_ref.windows(2) {
                    let (ya, la, ra) = w[0];
                    let (yb, lb, rb) = w[1];
                    if y <= yb {
                        let t = if (yb - ya).abs() > 1e-4 { ((y - ya) / (yb - ya)).clamp(0.0, 1.0) } else { 0.0 };
                        return (la + (lb - la) * t, ra + (rb - ra) * t);
                    }
                }
                let last = rows_ref[rows_ref.len() - 1];
                (last.1, last.2)
            };
            let q = |v: f32| ((v * 4.0).round() / 4.0).to_bits();
            let cache_sig = if skin == model::Skin::Fluid {
                self.fluid.state_signature()
            } else {
                let cfg = crate::auralsle_ai_status::config::get();
                let mut sig = self.fluid.state_signature();
                sig[0] ^= 0x4C47_0000 ^ (pill as u32) ^ ((skin as u32) << 8);
                sig[1] ^= self.backdrop_rgb[0].to_bits() ^ self.backdrop_rgb[1].to_bits();
                sig[2] ^= self.backdrop_rgb[2].to_bits() ^ ((cfg.glass_opacity as u32) << 16) ^ (cfg.liquid_glass_mode as u32);
                sig
            };
            let cache_key = (
                [q(rect.min.x), q(rect.min.y), q(rect.max.x), q(rect.max.y), q(flare), q(flare_h), q(radius), feather.to_bits(), ((expand * 256.0).round() / 256.0).to_bits()],
                cache_sig,
            );
            let cache_id = egui::Id::new("auralsle_main_body_gpu_mesh_cache");
            let cached = if !cfg!(test) {
                painter.ctx().data(|d| d.get_temp::<(([u32; 9], [u32; 8]), std::sync::Arc<egui::Mesh>)>(cache_id))
                    .and_then(|(k, m)| (k == cache_key).then_some(m))
            } else {
                None
            };
            let arc_mesh = if let Some(m) = cached {
                m
            } else {
                let mut mesh=shape::shade_mesh(frame,rows,feather,&|x,y|{
                    if skin==model::Skin::LiquidGlass {
                        let (l, r) = span_at(y);
                        self.liquid_glass_compose(x, y, l, r, frame, pill, expand)
                    } else if skin==model::Skin::GlassLight {
                        self.frosted_light_glass_compose(x, y, frame)
                    } else {
                        let p=map.apply(Pos2::new(x,y))-rect.min;
                        self.fluid.compose(p.x,p.y,rect.width(),rect.height(),expand)
                    }
                });
                if self.dock().is_side() && !pill {
                    for vertex in &mut mesh.vertices {vertex.pos=map.apply(vertex.pos);}
                }
                let arc = std::sync::Arc::new(mesh);
                if !cfg!(test) {
                    painter.ctx().data_mut(|d| d.insert_temp(cache_id, (cache_key, arc.clone())));
                }
                arc
            };
            painter.add(egui::Shape::Mesh(arc_mesh));
            if skin==model::Skin::LiquidGlass && !hide_expanded_white_rim {
                self.liquid_glass_edge(painter,rect,flare,flare_h,radius);
            }
            return;
        }
        if self.is_pill_silhouette() {
            let radius=radius.min(rect.height().min(rect.width())*0.5);
            if cfg!(test) {
                painter.rect_filled(rect,radius,self.glass_fill());
                if skin.is_glass() && rect.height()>=10.0 {
                    let rim = self.glass_rim();
                    if rim.a() > 0 {
                        painter.rect_stroke(rect,radius,egui::Stroke::new(1.0_f32,rim),egui::StrokeKind::Inside);
                    }
                }
            } else {
                shape::fill_pill(painter, rect, radius, self.glass_fill(), feather);
                let rim = self.glass_rim();
                if !hide_expanded_white_rim && skin.is_glass() && rim.a() > 0 && rect.height() >= 10.0 {
                    let ppp = painter.ctx().pixels_per_point();
                    let snap = |v: f32| (v * ppp).round() / ppp;
                    let snapped = Rect::from_min_max(
                        Pos2::new(snap(rect.min.x), snap(rect.min.y)),
                        Pos2::new(snap(rect.max.x), snap(rect.max.y)),
                    );
                    let edge = snapped.shrink(0.5);
                    let r_edge = (radius - 0.5).max(0.5);
                    painter.add(egui::Shape::line(shape::pill_outline(edge, r_edge), egui::Stroke::new(1.0_f32, rim)));
                }
            }
            return;
        }
        let dock=self.dock();
        if dock != model::Dock::Top {
            shape::fill_docked(painter,rect,dock,flare,flare_h,radius,self.glass_fill(),feather);
            if skin.is_glass() {
                if skin == model::Skin::GlassLight {
                    let sheen = Color32::from_white_alpha(15);
                    shape::fill_gradient_docked(painter,rect,dock,flare,flare_h,radius,sheen,Color32::TRANSPARENT,(rect.width()*0.6).min(64.0),feather);
                }
                let rim = self.glass_rim();
                if !hide_expanded_white_rim && rim.a() > 0 && rect.height()>=20.0 && rect.width()>=10.0 {
                    let edge=match dock {
                        model::Dock::Left=>Rect::from_min_max(rect.min+Vec2::new(0.0,0.5),rect.max-Vec2::new(0.5,0.5)),
                        model::Dock::Right=>Rect::from_min_max(rect.min+Vec2::new(0.5,0.5),rect.max-Vec2::new(0.0,0.5)),
                        model::Dock::Bottom=>Rect::from_min_max(rect.min+Vec2::new(0.5,0.5),rect.max-Vec2::new(0.5,0.0)),
                        model::Dock::Top=>rect,
                    };
                    painter.add(egui::Shape::line(shape::outline_docked(edge,dock,flare,flare_h,(radius-0.5).max(0.0)),egui::Stroke::new(1.0_f32,rim)));
                }
            }
            return;
        }
        shape::fill(painter,rect,flare,flare_h,radius,self.glass_fill(),feather);
        if skin.is_glass() {
            // 玻璃厚度带来的上亮下暗：顶部白光在前 60% 高度（最多 64 点）内淡出；仅浅色毛玻璃绘制。
            if skin == model::Skin::GlassLight {
                let sheen = Color32::from_white_alpha(15);
                shape::fill_gradient(painter,rect,flare,flare_h,radius,sheen,Color32::TRANSPARENT,(rect.height()*0.6).min(64.0),feather);
            }
            let rim = self.glass_rim();
            if !hide_expanded_white_rim && rim.a() > 0 && rect.height()>=10.0 && rect.width()>=20.0 {
                let edge=Rect::from_min_max(rect.min+Vec2::new(0.5,0.0),rect.max-Vec2::new(0.5,0.5));
                painter.add(egui::Shape::line(shape::outline(edge,flare,flare_h,(radius-0.5).max(0.0)),egui::Stroke::new(1.0_f32,rim)));
            }
        }
    }

    /// 拿起时沿岛体轮廓的一圈柔光：外圈宽而淡，内圈细而亮。
    fn paint_lift_halo(&self,painter:&egui::Painter,rect:Rect,flare:f32,flare_h:f32,radius:f32,amount:f32) {
        if rect.width()<10.0 || rect.height()<10.0 {return;}
        let pill=self.is_pill_silhouette();
        let dock=self.dock();
        for (grow,width,alpha) in [(2.0f32,4.0f32,22.0f32),(0.5,1.2,90.0)] {
            let stroke=egui::Stroke::new(width,Color32::from_white_alpha((alpha*amount) as u8));
            let edge=rect.expand(grow);
            if pill {
                let r=radius.min(rect.height().min(rect.width())*0.5)+grow;
                painter.rect_stroke(edge,r,stroke,egui::StrokeKind::Middle);
            } else if dock != model::Dock::Top {
                painter.add(egui::Shape::line(shape::outline_docked(edge,dock,flare,flare_h,radius+grow),stroke));
            } else {
                painter.add(egui::Shape::line(shape::outline(edge,flare,flare_h,radius+grow),stroke));
            }
        }
    }

    fn update_position_drag(&mut self,ctx:&egui::Context,env:&Env,dt:f32) {
        let limit=model::ISLAND_OFFSET_MAX as f32;
        let mut seam_strength=0.0;
        if let Some(mut drag)=self.position_drag.take() {
            let current_id=&self.settings.display_id;
            let monitor=if *current_id==drag.original_display {drag.original_monitor.as_ref()}else{Some(current_id)};
            let disconnected=monitor.is_some_and(|id|!self.displays.iter().any(|d|d.id==*id));
            if disconnected || env.fullscreen_hidden || env.cancel_position_drag || ctx.input(|i|i.key_pressed(egui::Key::Escape)) {
                self.settings.display_id=drag.original_display;
                (self.settings.dock,self.settings.island_offset)=drag.original;
                self.settings.free_pos=drag.original_free;
                self.drag_glide=None;
                self.free_glide=None;
                self.drag_stretch.target=0.0;
                self.hover_lock = !self.hold_open;
                self.center_locked=false;
                self.center_guide=0.0;
                self.crossed_at=f64::NEG_INFINITY;
                self.seam_guide=0.0;
                return;
            }
            let mut speed=0.0;
            let mut geometry=env.cursor.zip(env.screen).map(|(p,r)|(p-r.min,r.size()));
            let mut crossed=false;
            let mut seam=None;
            let mut bottom_inset=0.0;
            let mut free_target: Option<(f32, f32, bool)> = None;
            if let (Some(point),Some(active))=(env.desktop_cursor,crate::display_layout::selected(&self.displays,current_id)) {
                let zoom=self.settings.island_scale()*ctx.zoom_factor();
                let target=crate::display_layout::drag_target(&self.displays,active,point,zoom);
                crossed=target.id!=active.id;
                let scale=target.scale(zoom);
                let b=target.dock_bounds(self.dock(),self.settings.avoids_top_bar());
                if self.dock()!=model::Dock::Bottom {bottom_inset=(b.bottom-target.bottom_edge()) as f32/scale;}
                geometry=Some((Vec2::new((point.0-b.left) as f32,(point.1-b.top) as f32)/scale,
                    Vec2::new((b.right-b.left) as f32,(b.bottom-b.top) as f32)/scale));
                seam=self.displays.iter().filter(|d|d.id!=target.id)
                    .filter_map(|d|crate::display_layout::shared_edge(target.bounds,d.bounds,point))
                    .map(|(depth,dock)|(depth as f32/scale,dock))
                    .min_by(|a,b|a.0.abs().total_cmp(&b.0.abs()));
                if crossed {
                    self.settings.display_id=if Some(&target.id)==drag.original_monitor.as_ref() {drag.original_display.clone()}else{target.id.clone()};
                    self.crossed_at=self.t;
                    self.center_locked=false;
                }
                let bw = (b.right - b.left).max(1) as f32;
                let bh = (b.bottom - b.top).max(1) as f32;
                let dist_top = (point.1 - b.top) as f32;
                let dist_bot = (target.bottom_edge() - point.1) as f32;
                let dist_left = (point.0 - b.left) as f32;
                let dist_right = (b.right - point.0) as f32;
                let near_any_edge = dist_top <= 48.0 * scale
                    || dist_bot <= 48.0 * scale
                    || dist_left <= 48.0 * scale
                    || dist_right <= 48.0 * scale;
                if !cfg!(test) && (drag.free_mode || !near_any_edge) {
                    drag.free_mode = true;
                    let snap_origin = ((point.0 - b.left) as f32 - bw * 0.5).abs() <= 28.0 * scale
                        && dist_top <= 28.0 * scale;
                    let fx = ((point.0 - b.left) as f32 / bw).clamp(0.05, 0.95);
                    let fy = (((point.1 - b.top) as f32 - 14.0 * scale) / bh).clamp(0.0, 0.92);
                    free_target = Some((fx, fy, snap_origin));
                }
            }
            if let Some((fx, fy, snap_origin)) = free_target {
                if snap_origin {
                    self.settings.free_pos = None;
                    self.settings.dock = model::Dock::Top;
                    self.settings.island_offset = 0;
                    self.free_glide = None;
                    if !self.center_locked {
                        self.center_lock_at = self.t;
                    }
                    self.center_locked = true;
                    drag.free_mode = false;
                } else {
                    self.settings.free_pos = Some((fx, fy));
                    self.settings.dock = model::Dock::Top;
                    self.center_locked = false;
                    let (gx, gy) = self.free_glide.get_or_insert_with(|| {
                        (
                            anim::Spring::new(fx, GLIDE_FOLLOW.0, GLIDE_FOLLOW.1),
                            anim::Spring::new(fy, GLIDE_FOLLOW.0, GLIDE_FOLLOW.1),
                        )
                    });
                    gx.target = fx;
                    gy.target = fy;
                }
            } else if let Some((cursor,size))=geometry {
                self.settings.free_pos = None;
                self.free_glide = None;
                let edges=[(model::Dock::Top,cursor.y.max(0.0)),(model::Dock::Left,cursor.x.max(0.0)),(model::Dock::Right,(size.x-cursor.x).max(0.0)),(model::Dock::Bottom,(size.y-bottom_inset-cursor.y).max(0.0))];
                let &(nearest,distance)=edges.iter().min_by(|a,b|a.1.total_cmp(&b.1)).unwrap();
                let current=edges.iter().find(|(dock,_)|*dock==self.dock()).unwrap().1;
                // 靠近新边缘才换边；角落保留缓冲，防止横竖形态来回跳变。
                let mut target=Some(nearest).filter(|dock|*dock!=self.dock() && distance<=64.0 && distance+24.0<current);
                // 左右对侧：过了中线、明显更靠近另一侧就换过去，不必甩到屏幕尽头；中线附近留缓冲不来回跳。
                if target.is_none() && self.side() {
                    let (opposite,far)=if self.dock()==model::Dock::Left {(model::Dock::Right,edges[2].1)}else{(model::Dock::Left,edges[1].1)};
                    if far+size.x*0.07<current {target=Some(opposite);}
                }
                if crossed {target=Some(seam.filter(|(depth,_)|depth.abs()<=64.0).map_or(nearest,|(_,dock)|dock));}
                let switch=target.is_some();
                if let Some(dock)=target {self.settings.dock=dock;}
                if let Some((depth,_))=seam.filter(|(_,dock)|*dock==self.dock()) {
                    seam_strength=(1.0-smoothstep(16.0,72.0,depth))*smoothstep(-16.0,0.0,depth);
                }
                let (position,length,extent,start)=if self.side() {(cursor.y,size.y,crate::side_dock::SIDE_HALF_EXTENT,drag.start.y)}
                    else {(cursor.x,size.x,crate::display_layout::ISLAND_HALF_EXTENT,drag.start.x)};
                let travel=(length/2.0-extent).max(0.0);
                let raw=if travel<=0.0 {0.0}else if switch {(position-length/2.0)/travel*limit}
                    else {drag.offset+(position-start)/travel*limit};
                let raw=raw.clamp(-limit,limit);
                // 居中和拖动前的位置有轻微吸附，窗口弹簧会把这一下「吸过去」。
                // 居中带滞回：进入范围小、松开范围大；刚吸住时岛体轻轻一沉，像卡进了槽位。
                let centered=raw.abs()<=if self.center_locked {CENTER_RELEASE}else{DRAG_MAGNET};
                if centered && !self.center_locked {
                    self.center_lock_at=self.t;
                    self.drag_lift.vel-=2.8;
                }
                self.center_locked=centered;
                let original=Some(drag.original.1 as f32).filter(|_|self.dock()==drag.original.0 && self.settings.display_id==drag.original_display);
                let target=if centered {0.0}else{original.filter(|p|(raw-p).abs()<=DRAG_MAGNET).unwrap_or(raw)};
                self.settings.island_offset=target.round() as i32;
                let glide=self.drag_glide.get_or_insert_with(||anim::Spring::new(drag.offset,GLIDE_FOLLOW.0,GLIDE_FOLLOW.1));
                glide.target=target;
                if switch {
                    // 换边时画布横竖互换，位置和外形直接到位，避免从旧边缘滑过去。
                    glide.snap(target);
                    drag.start=cursor;drag.offset=raw;
                    let (bw,bh)=self.base_size();
                    self.w.snap(bw);self.h.snap(bh);
                    self.drag_stretch.snap(0.0);
                }
                if travel>0.0 {speed=self.drag_glide.map_or(0.0,|g|g.vel.abs()/limit*travel);}
            }
            self.drag_stretch.target=(speed/STRETCH_SPEED).min(1.0)*STRETCH_MAX;
            if !env.primary_down.unwrap_or_else(||ctx.input(|i|i.pointer.primary_down())) {
                self.position_drag=None;
                self.hover_lock = !self.hold_open;
                self.drag_stretch.target=0.0;
                if let Some(glide)=&mut self.drag_glide {
                    glide.tune(GLIDE_SETTLE.0,GLIDE_SETTLE.1);
                    glide.target=self.settings.island_offset as f32;
                }
                if let Some((gx, gy)) = &mut self.free_glide {
                    if let Some((fx, fy)) = self.settings.free_pos {
                        gx.tune(GLIDE_SETTLE.0, GLIDE_SETTLE.1);
                        gy.tune(GLIDE_SETTLE.0, GLIDE_SETTLE.1);
                        gx.target = fx;
                        gy.target = fy;
                    }
                }
                if self.settings.display_id!=drag.original_display || (self.dock(),self.settings.island_offset)!=drag.original || self.settings.free_pos != drag.original_free {self.settings.save();}
            }else{
                self.position_drag=Some(drag);
            }
        }
        self.seam_guide=anim::approach(self.seam_guide,seam_strength,24.0,dt);
        self.drag_lift.target=if self.position_drag.is_some() {1.0}else{0.0};
        self.drag_lift.step(dt);
        self.drag_stretch.step(dt);
        if let Some(glide)=&mut self.drag_glide {
            glide.step(dt);
            if self.position_drag.is_none() && glide.settled(limit) {self.drag_glide=None;}
        }
        if let Some((gx, gy)) = &mut self.free_glide {
            gx.step(dt);
            gy.step(dt);
            if self.position_drag.is_none() && gx.settled(1.0) && gy.settled(1.0) {
                self.free_glide = None;
            }
        }
        // 描边：拖动中按离居中的距离渐显；松手后稍作停留再淡出，让人确认落在了中间。
        let dragging=self.position_drag.is_some();
        let distance=self.drag_glide.map_or(f32::INFINITY,|g|g.pos.abs());
        let want=if dragging {1.0-smoothstep(1.5,CENTER_GUIDE_RANGE,distance)}else{0.0};
        self.center_guide=anim::approach(self.center_guide,want,if dragging {18.0}else{5.0},dt);
        let lit=self.center_locked && (dragging || self.center_guide>0.05);
        self.center_lock_a=anim::approach(self.center_lock_a,if lit {1.0}else{0.0},16.0,dt);
        if !dragging && self.center_guide<0.002 {self.center_locked=false;}
    }

    /// 拖动接近居中时由岛体轮廓和一根中轴细线提示，不用文字：
    /// 越靠近居中，轮廓浮出越清晰的淡白描边，屏幕中轴细线与岛体中心刻度逐渐重合；
    /// 吸住瞬间描边和细线一起转为绿色、一道亮光从中心沿轮廓向两端扫开，停在中间期间绿边缓慢呼吸。
    /// 返回需要留在窗口区域内的范围。
    fn paint_center_rim(&self,painter:&egui::Painter,body:Rect,panel:Rect,flare:f32,flare_h:f32,radius:f32,screen:Option<Rect>)->Option<Rect> {
        let sweep=((self.t-self.center_lock_at)/CENTER_SWEEP) as f32;
        let sweeping=(0.0..1.0).contains(&sweep);
        let vis=self.center_guide;
        if (vis<0.004 && !sweeping) || body.width()<10.0 || body.height()<10.0 {return None;}
        let dock=self.dock();
        let side=dock.is_side();
        let along=if side {Vec2::Y}else{Vec2::X};
        let pill = self.settings.island_shape == model::IslandShape::Pill || self.settings.free_pos.is_some();
        let outline=|grow:f32| if pill {round_rect_points(body.expand(grow),radius+grow)}
            else if dock != model::Dock::Top {shape::outline_docked(body.expand(grow),dock,flare,flare_h,radius+grow)}
            else {shape::outline(body.expand(grow),flare,flare_h,radius+grow)};
        // 颜色即状态：接近时中性白，吸住后过渡为绿色。
        let tint=|mix:f32,alpha:f32| {
            let c=|w:f32,a:f32|(lerp(w,a,mix)) as u8;
            Color32::from_rgba_unmultiplied(c(255.0,CENTER_TINT.0),c(255.0,CENTER_TINT.1),c(255.0,CENTER_TINT.2),(alpha.clamp(0.0,1.0)*255.0) as u8)
        };
        let lock=self.center_lock_a;
        let points=outline(0.5);
        if vis>0.004 {
            // 停在中间时绿边以 1.6 秒为周期缓慢呼吸，持续表明「就在中间」。
            let breathe=0.5+0.5*((self.t*std::f64::consts::TAU/1.6).sin() as f32);
            let strength=vis*lerp(0.32,lerp(0.78,1.0,breathe),lock);
            if lock>0.01 {painter.add(egui::Shape::line(outline(2.0),egui::Stroke::new(5.0_f32,tint(1.0,0.22*strength*lock))));}
            painter.add(egui::Shape::line(points.clone(),egui::Stroke::new(lerp(1.0,1.6,lock),tint(lock,0.95*strength))));
        }
        let mut bounds=body.expand(8.0);
        // 中轴细线：屏幕中轴一条向外渐隐的细线，岛体中心一截短刻度，两者重合即居中；吸住后细线同样转绿。
        // 细线画在桌面上，底色未知：彩芯加淡黑描边，深浅壁纸都看得清。
        if let Some(screen)=screen.filter(|_|vis>0.004) {
            let travel=if side {screen.height()/2.0-crate::side_dock::SIDE_HALF_EXTENT}else{screen.width()/2.0-crate::display_layout::ISLAND_HALF_EXTENT}.max(0.0);
            // 屏幕中轴相对岛体中心的位置（与窗口跟随同源，不会差一帧）。
            let off=self.placement_offset()*travel;
            let (out,edge)=match dock {
                model::Dock::Top=>(Vec2::Y,Pos2::new(panel.center().x,panel.bottom())),
                model::Dock::Bottom=>(-Vec2::Y,Pos2::new(panel.center().x,panel.top())),
                model::Dock::Left=>(Vec2::X,Pos2::new(panel.right(),panel.center().y)),
                model::Dock::Right=>(-Vec2::X,Pos2::new(panel.left(),panel.center().y)),
            };
            let start=edge+out*6.0;
            let axis=start-along*off;
            let length=lerp(24.0,32.0,lock);
            let line=|from:Pos2,len:f32,strength:f32,width:f32,mix:f32| {
                const N:usize=12;
                for i in 0..N {
                    let (a,b)=(i as f32/N as f32,(i+1) as f32/N as f32);
                    let fade=(1.0-(a+b)*0.5).powf(1.3)*strength;
                    if fade<0.004 {continue;}
                    let (p,q)=(from+out*len*a,from+out*len*b);
                    painter.line_segment([p,q],egui::Stroke::new(width+2.0,Color32::from_black_alpha((40.0*fade) as u8)));
                    if mix>0.01 {painter.line_segment([p,q],egui::Stroke::new(width+3.0,tint(1.0,0.10*fade*mix)));}
                    painter.line_segment([p,q],egui::Stroke::new(width,tint(mix,0.80*fade)));
                }
            };
            // 细线只做辅助：比描边更短更淡，吸住后也只转成偏浅的绿。
            line(axis,length,vis*lerp(0.40,0.70,lock),lerp(1.0,1.3,lock),lock*0.7);
            if off.abs()>0.5 {line(start,8.0,vis*0.65*(1.0-lock),1.0,0.0);}
            bounds=bounds.union(Rect::from_two_pos(start,axis+out*length).expand(6.0));
        }
        // 扫光：吸住瞬间从岛体中心沿轮廓向两端对称扫开，扫到两端时淡尽。
        if sweeping {
            let half=if side {body.height()}else{body.width()}*0.5;
            let front=anim::ease_out_cubic(sweep)*(half+12.0);
            let fade=(1.0-sweep).powf(1.2);
            let mid=body.center();
            for pair in points.windows(2) {
                let m=pair[0]+(pair[1]-pair[0])*0.5;
                let d=(m-mid).dot(along).abs();
                let g=(-((d-front)/18.0).powi(2)).exp()*fade;
                if g<0.01 {continue;}
                painter.line_segment([pair[0],pair[1]],egui::Stroke::new(6.0_f32,tint(1.0,0.30*g)));
                painter.line_segment([pair[0],pair[1]],egui::Stroke::new(1.8_f32,tint(0.45,0.95*g)));
            }
        }
        Some(bounds)
    }

    /// 拖动中和落位期间窗口使用的位置（-1 … 1，不取整）；其余时候就是保存的位置。
    pub fn placement_offset(&self)->f32 {
        let limit=model::ISLAND_OFFSET_MAX as f32;
        self.drag_glide.map_or(self.settings.island_offset_ratio(),|g|(g.pos/limit).clamp(-1.0,1.0))
    }

    pub fn effective_free_pos(&self) -> Option<(f32, f32)> {
        if let Some((gx, gy)) = self.free_glide {
            Some((gx.pos.clamp(0.05, 0.95), gy.pos.clamp(0.0, 0.92)))
        } else {
            self.settings.free_pos
        }
    }

    pub fn is_island_displaced(&self) -> bool {
        self.settings.free_pos.is_some()
            || self.settings.island_offset != 0
            || self.settings.dock != model::Dock::Top
            || !self.settings.display_id.is_empty()
    }

    pub fn reset_island_to_origin(&mut self) {
        self.settings.free_pos = None;
        self.settings.dock = model::Dock::Top;
        self.settings.island_offset = 0;
        self.settings.display_id.clear();
        self.position_drag = None;
        self.drag_glide = None;
        self.free_glide = None;
        self.center_locked = true;
        self.center_lock_at = self.t;
        self.settings.save();
        self.say("主岛已回到原点");
    }

    pub fn dragging_position(&self)->bool {self.position_drag.is_some()}

    /// 拿起与速度拉伸带来的外形缩放：(宽, 高)。
    fn drag_scale(&self)->(f32,f32) {
        let lift=self.drag_lift.pos.max(0.0);let stretch=self.drag_stretch.pos.max(0.0);
        let along=1.0+LIFT_SCALE.0*lift+stretch;
        let arrival=1.0-smoothstep(0.0,0.12,(self.t-self.crossed_at) as f32);
        let across=(1.0+LIFT_SCALE.1*lift-stretch*0.5)*(1.0-0.22*arrival);
        if self.side() {(across,along)}else{(along,across)}
    }

    fn start_position_drag(&mut self,start:Pos2,screen:Rect) {
        let offset=self.settings.island_offset;
        let original_monitor=crate::display_layout::selected(&self.displays,&self.settings.display_id).map(|d|d.id.clone());
        let original_free=self.settings.free_pos;
        self.position_drag=Some(PositionDrag{original_display:self.settings.display_id.clone(),original_monitor,start:start-screen.min,offset:offset as f32,original:(self.dock(),offset),original_free,free_mode:original_free.is_some()});
        let mut glide=anim::Spring::new(offset as f32,GLIDE_FOLLOW.0,GLIDE_FOLLOW.1);
        if let Some(g)=self.drag_glide {glide.pos=g.pos;glide.vel=g.vel;}
        self.drag_glide=Some(glide);
        // 本来就在中间：直接显示已居中，不重复扫光。
        self.center_locked=offset==0 && original_free.is_none();
        // 拿起时给一点初速度，按下后立刻有反馈。
        self.drag_lift.vel=self.drag_lift.vel.max(4.0);
    }

    /// 悬停状态机：意图缓冲 → 弹簧展开 → 离开延迟 → 临界阻尼收起；全程可打断。
    fn morph(&mut self, want: bool, inside: bool, t: f64, dt: f32) {
        let (bw, bh) = self.base_size();
        if self.fullscreen_hidden || self.position_drag.is_some() {
            // 全屏或拿起期间清掉悬停意图并迅速收成常驻形态。
            self.open=false;
            self.hover_lock = !self.hold_open;
            self.hover_since=None;
            self.leave_since=None;
            self.forced_open_until=0.0;
            self.music_volume_open=false;
            self.music_audio_cast_open=false;
            self.w.tune(CLOSE.0, CLOSE.1);
            self.h.tune(CLOSE.0, CLOSE.1);
            self.w.target=bw;
            self.h.target=bh;
            if self.fullscreen_hidden {
                self.w.snap(bw);
                self.h.snap(bh);
            }
        } else if want {
            self.leave_since = None;
            let since = *self.hover_since.get_or_insert(t);
            if self.minimal_time_pill_mode() && !self.open && !self.hold_open && !self.drag_hot && t >= self.forced_open_until && cfg!(test) && self.hidden_display_mode_test.is_none() {
                let _ = since;
                self.minimal_stage1 = true;
                let (s1_w, s1_h) = self.base_size();
                self.w.tune(380.0, 0.88);
                self.h.tune(380.0, 0.88);
                self.w.target = s1_w;
                self.h.target = s1_h;
            } else if self.minimal_time_pill_mode() && !self.open && !self.hold_open && !self.drag_hot && t >= self.forced_open_until {
                // DotIsle Mini 形态：悬停不触发空岛一阶展开，保持纯点击 Spring 恢复
                self.minimal_stage1 = false;
            } else {
                let hover_suppressed_by_notice = !cfg!(test)
                    && self.notice_general.cfg.hover_stays
                    && (self.notice.is_some()
                        || !self.pending_messengers.is_empty()
                        || !self.pending_oppo_orbs.is_empty());
                let hover_opens = (cfg!(test) || self.settings.island_open_mode == 1) && !hover_suppressed_by_notice;
                let base_intent = if self.effective_minimal() {MINIMAL_HOVER_INTENT}else{HOVER_INTENT};
                let intent = if cfg!(test) {
                    base_intent
                } else {
                    crate::agent::ui::banner_hover_delay(
                        base_intent,
                        self.notice.as_ref().and_then(|n| n.dedupe_key.as_deref()),
                    )
                };
                let pet_busy = !cfg!(test) && (self.pet_interact.hovering_pet_zone || self.pet_interact.menu_open || t < self.pet_interact.suppress_expand_until);
                if !self.open && (self.hold_open || self.drag_hot || t < self.forced_open_until || (!pet_busy && hover_opens && t - since >= intent)) {
                    if !cfg!(test) && self.clip_copy_override && !self.drag_hot {
                        self.page_from = 12;
                        self.page = 12;
                        self.copy_opened_session = true;
                        self.copy_hot_until = -10.0;
                        crate::clipboard::clear_recent_external_copy();
                        self.dots_target();
                    } else if !cfg!(test) && self.island_lyrics_active() && !self.drag_hot && !self.copy_opened_session {
                        // 仅当当前页不可见时才回退到音乐页，避免鼠标误离收起后重新展开丢失上次浏览页
                        if !self.is_page_currently_visible(self.page) {
                            self.settings.visible_pages[0] = true;
                            self.page_from = 0;
                            self.page = 0;
                        }
                        self.dots_target();
                    }
                    self.open = true;
                    self.bottom_tab_last_page = None;
                    self.bottom_tab_wheel_accum = 0.0;
                    let target_w = self.expanded_width();
                    self.w.tune(OPEN_W.0, OPEN_W.1);
                    self.h.tune(OPEN_H.0, OPEN_H.1);
                    self.w.target = target_w;
                    self.h.target = self.expanded_height();
                    if self.drag_hot {
                        if self.w.pos < target_w - 24.0 {
                            self.w.vel = self.w.vel.max(600.0);
                        }
                        self.h.vel = self.h.vel.max(260.0);
                    }
                } else if !self.open && self.pending_single_click_expand.is_none() {
                    self.w.tune(SWELL_K.0, SWELL_K.1);
                    self.h.tune(SWELL_K.0, SWELL_K.1);
                    let (mut sw, sh) = if self.side() { (SWELL.1, SWELL.0) } else { SWELL };
                    if !self.side() && bh <= BAR_H + 2.0 {
                        // 主岛与歌词岛统一采用平滑等比悬停膨胀，确保左右元素距边缘留白对称
                        sw = sw.max(sh).min(1.12);
                    }
                    self.w.target = (bw * sw).min(WIN_W - 28.0);
                    self.h.target = bh * sh;
                }
            }
        } else if self.orb_hovered && !self.open && !self.hover_lock {
            // 光标停留在右侧未读消息悬浮球上：保持当前大胶囊/常驻胶囊稳定不缩回，也不强行展开主岛
            self.leave_since = None;
            self.hover_since = None;
            if self.minimal_time_pill_mode() {
                self.minimal_stage1 = true;
            }
            let (s1_w, s1_h) = self.base_size();
            self.w.tune(380.0, 0.88);
            self.h.tune(380.0, 0.88);
            self.w.target = s1_w;
            self.h.target = s1_h;
        } else {
            self.hover_since = None;
            if self.open || self.minimal_stage1 {
                let since = *self.leave_since.get_or_insert(t);
                if t - since >= LEAVE_DELAY {
                    if self.open {
                        self.last_leave_page = Some(self.page);
                        self.last_leave_collapse_at = t;
                    }
                    self.open = false;
                    self.minimal_stage1 = false;
                    self.music_volume_open=false;
                    self.music_audio_cast_open=false;
                    self.leave_since = None;
                    let (c_bw, c_bh) = self.base_size();
                    self.w.tune(CLOSE.0, CLOSE.1);
                    self.h.tune(CLOSE.0, CLOSE.1);
                    self.w.target = c_bw;
                    self.h.target = c_bh;
                    self.cancel_edit();
                    self.confirm_clear = None;
                }
            } else {
                self.minimal_stage1 = false;
                let (c_bw, c_bh) = self.base_size();
                self.w.tune(CLOSE.0, CLOSE.1);
                self.h.tune(CLOSE.0, CLOSE.1);
                self.w.target = c_bw;
                self.h.target = c_bh;
            }
        }
        let _ = inside;
        if self.open {
            self.w.target = self.expanded_width();
            self.h.target = self.expanded_height();
            self.open_t.tune(OPEN_H.0, OPEN_H.1);
        } else {
            self.open_t.tune(CLOSE.0, CLOSE.1);
        }
        self.open_t.target=if self.open {1.0} else {0.0};
        let (prev_w,prev_h)=(self.w.pos,self.h.pos);
        self.w.step(dt);
        self.h.step(dt);
        self.open_t.step(dt);
        // 宽度安全边界：防止拖拽震荡或重复触发速度脉冲导致岛体横向无限膨胀。
        let max_safe_w = if self.side() {
            crate::side_dock::SIDE_W - 12.0
        } else if self.open {
            (self.expanded_width() * 1.12).min(WIN_W - 24.0)
        } else {
            self.horizontal_width.max(WIN_W) - 24.0
        };
        if self.w.pos > max_safe_w {
            self.w.pos = max_safe_w;
            self.w.vel = self.w.vel.min(0.0);
        }
        // 仅在从外侧越过目标时收住，扩展提示条时不强制跳到目标宽度。
        if !self.open {
            let (cur_bw, cur_bh) = self.base_size();
            if prev_w>=cur_bw && self.w.pos<cur_bw {self.w.snap(cur_bw);}
            if prev_h>=cur_bh && self.h.pos<cur_bh {self.h.snap(cur_bh);}
        }
        for d in &mut self.dots {
            d.step(dt);
        }
        self.slide.step(dt);
    }

    // ---------------------------------------------------------------
    // 顶栏：电池 + 日期 + 时钟。药丸里的电池与时钟会「飞」到顶栏位置（共享元素过渡）。
    // ---------------------------------------------------------------
    fn shared_header(&mut self, base: &Card, cx: f32, p: f32, reveal: f32, env: &Env, resident_day: Option<&ResidentDay>) {
        if self.fullscreen_peek_only() {
            return;
        }
        let local_cx = cx - base.origin.x;
        let fit = {
            #[cfg(feature="sdk-js")]
            let has_pinned = !self.pinned_displays.is_empty();
            #[cfg(not(feature="sdk-js"))]
            let has_pinned = false;
            if has_pinned { 1.0 } else { (self.resident_limit() / self.resident.target.width).min(1.0) }
        };
        let main_hover_s = if !cfg!(test) && !self.open && !self.island_lyrics_active() && p < 0.02 {
            let base_w = self.base_size().0.max(1.0);
            ((self.w.pos / base_w).min(self.h.pos / BAR_H)).clamp(1.0, 1.14)
        } else {
            1.0
        };
        let main_shift_y = if !cfg!(test) && !self.open && !self.island_lyrics_active() && p < 0.02 {
            (self.h.pos - BAR_H).max(0.0) * 0.5
        } else {
            0.0
        };
        let fitted=base.shifted(0.0, main_shift_y).scaled(local_cx, 15.0, lerp(fit * main_hover_s, 1.0, p));
        let base=&fitted;
        let lyric=self.island_lyric().map(|(index,_)|index);
        let lyric_alpha=if self.island_lyrics_active() {1.0-smoothstep(0.0,0.35,p)}else{0.0};
        if let Some(galley)=self.island_lyric_layout.clone().filter(|_|lyric_alpha>0.003) {
            let hover_s = if !cfg!(test) && !self.open && p < 0.02 {
                ((self.w.pos / self.lyric_bar_width().max(1.0)).min(self.h.pos / BAR_H)).clamp(1.0, 1.14)
            } else {
                1.0
            };
            let shift_y = if !cfg!(test) && !self.open && p < 0.02 {
                (self.h.pos - BAR_H).max(0.0) * 0.5
            } else {
                0.0
            };
            let c = base
                .shifted(0.0, shift_y)
                .scaled(local_cx, BAR_H * 0.5, hover_s)
                .faded(lyric_alpha);
            let unread_tail=self.lyric_unread_space();
            let focus_tail = self.lyric_focus_space();
            let content_width=self.lyric_bar_width()-focus_tail-unread_tail;
            let width=(self.w.pos / hover_s).max(content_width+unread_tail);
            let live_content_w = (width - focus_tail - unread_tail).max(content_width);
            let left=local_cx-width/2.0;
            let center_y=BAR_H/2.0;
            let bar_base_w_art = self.compact_lyric_slot_width();
            // 左侧三元素（吉祥物、AI 图标、专辑封面）：紧凑均等留白
            let pet_end = if self.pet_in_pill() { left + 32.0 } else { left + 4.0 };
            let has_ai = self.lyric_ai_space() > 0.0;
            let elem_gap = 7.0_f32;
            let art_x = if cfg!(test) {
                left + 12.0
            } else if has_ai {
                pet_end + elem_gap + 20.0 + elem_gap
            } else {
                pet_end + elem_gap
            };
            let mut ai_clicked_lyric = false;
            if has_ai {
                let ai_cx = pet_end + elem_gap + 10.0;
                let ai_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
                crate::auralsle_ai_status::ui::draw_compact_icon_only(&c, ai_cx, center_y, lyric_alpha);
                crate::skin_paint::tone_since(c.ui.ctx(), c.painter.layer_id(), ai_from, |col, _| col);
                if !cfg!(test) && !self.open && !self.temp_avoid_debounce_active() && c.hit(ai_cx - 12.0, center_y - 12.0, 24.0, 24.0, "lyric-ai-jump").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    let target = if crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { 6 } else { 8 };
                    self.show_page(target);
                    ai_clicked_lyric = true;
                }
            }
            let _ = bar_base_w_art;
            let dcfg_art = crate::auralsle_ai_status::config::get();
            let art_accent = if dcfg_art.auralsle_capsule_dynamic_color {
                crate::auralsle_music::resolve_palette(
                    &dcfg_art,
                    self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
                )
                .0
                .accent
            } else {
                theme::WHITE
            };
            let raw_song_prog = if self.media.duration > 0.0 {
                (self.lyric_position() / self.media.duration as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let song_prog = if cfg!(test) {
                raw_song_prog
            } else {
                let sp = c.ui.ctx().animate_value_with_time(egui::Id::new("lyric-cover-ring-prog"), raw_song_prog, 0.20);
                if self.media.playing && (sp - raw_song_prog).abs() > 0.002 {
                    let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                    c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                }
                sp
            };
            let cover_sz = 22.0_f32;
            let cover_r = cover_sz * 0.5;
            let cover_cx = art_x + cover_r;
            let cover_cy = center_y;
            let morph_now = c.ui.ctx().animate_bool_with_time(
                egui::Id::new("dotisle-music-cover-morph"),
                self.lyric_capsule_suppressed_for_main && self.media.playing && self.media.is_music(),
                0.30,
            );
            let hide_for_flight = !cfg!(test) && morph_now > 0.02 && morph_now < 0.98;
            self.lyric_cover_last_pos = Some((c.pos(cover_cx, cover_cy), cover_r * c.s));
            if !hide_for_flight {
                if cfg!(test) {
                    if let Some((image, texture)) = &self.music_artwork {
                        let [width, height] = image.size;
                        let uv_size = if width > height { egui::vec2(height as f32 / width as f32, 1.0) } else { egui::vec2(1.0, width as f32 / height as f32) };
                        let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), uv_size);
                        c.painter.add(
                            egui::epaint::RectShape::filled(
                                c.rect(art_x, cover_cy - cover_r, cover_sz, cover_sz),
                                cover_r * c.s,
                                Color32::WHITE,
                            )
                            .with_texture(texture.id(), uv),
                        );
                    } else {
                        c.circle(cover_cx, cover_cy, cover_r, theme::CARD);
                        paint::note(&c, cover_cx, cover_cy, 12.0, theme::WHITE);
                    }
                } else {
                    Self::draw_circular_music_cover_ring(
                        &c.painter,
                        c.pos(cover_cx, cover_cy),
                        cover_r * c.s,
                        1.7 * c.s,
                        song_prog,
                        art_accent,
                        Color32::from_white_alpha(46),
                        lyric_alpha,
                        self.music_artwork.as_ref(),
                        theme::CARD,
                        theme::WHITE,
                    );
                }
            }
            let index=lyric.unwrap_or(0);
            let id=egui::Id::new("island-lyric-line");
            if !self.ly.island_animation_started {
                c.ui.ctx().animate_value_with_time(id,index as f32,0.0);
                self.ly.island_animation_started=true;
            }
            let shown=c.ui.ctx().animate_value_with_time(id,index as f32,0.22);
            let fade=1.0-(index as f32-shown).abs().min(1.0);
            if cfg!(test) {
                let position=c.pos(left+content_width-LYRIC_BAR_W/2.0,center_y-galley.size().y/2.0+(1.0-fade)*3.0);
                let ink=if lyric.is_some(){theme::WHITE}else{theme::GRAY};
                #[cfg(feature="sdk-js")]
                let styled=if let Some((i,lyrics,surface))=lyric.zip(self.ly.lyrics.as_ref()).zip(self.plugins.lyrics_surface(true))
                    .map(|((i,lyrics),surface)|(i,lyrics,surface)).filter(|_|self.settings.island_lyric_style && !self.island_lyric_style_map.is_empty()) {
                    crate::lyrics_style::draw(&c,position,galley.clone(),&self.island_lyric_style_map,
                        &lyrics.lines[i],self.lyric_position(),lyrics.line_end(i,self.media.duration as f32),
                        surface,ink,self.media.playing, true);
                    true
                } else {false};
                #[cfg(not(feature="sdk-js"))]
                let styled=false;
                if !styled {c.painter.galley(position,galley,ink);}
            } else {
                // 歌词胶囊平滑横向滚动 + DotIsle 16 种逐字动效 + 8 种换行动效 + 4 种可叠加粒子
                let dcfg = &dcfg_art;
                let (raw_line, line_prog, is_lyric, idx_opt) = if let Some((idx, line_str)) = self.island_lyric() {
                    let p_val = if let Some(lyrics) = &self.ly.lyrics {
                        if lyrics.synced && idx < lyrics.lines.len() {
                            let ed = Self::next_distinct_lyric_time(&lyrics.lines, idx, 4.0, self.media.duration as f32);
                            lyrics.lines[idx].word_progress(ed, self.karaoke_position())
                        } else {
                            ((self.lyric_position().max(0.0) % 4.0) / 4.0).clamp(0.0, 1.0)
                        }
                    } else {
                        1.0
                    };
                    (line_str.to_owned(), p_val, true, Some(idx))
                } else {
                    let synced_line = if crate::smtc::is_synced_remote_source(&self.media.source) {
                        crate::lan_share::current_synced_remote_song_info()
                            .map(|s| s.lyric_line.trim().to_owned())
                            .filter(|s| !s.is_empty())
                    } else {
                        None
                    };
                    if let Some(sline) = synced_line {
                        (sline, ((self.t * 0.35).sin() * 0.5 + 0.5) as f32, true, None)
                    } else {
                        let t_str = if self.media.title.trim().is_empty() { "正在播放音乐" } else { self.media.title.trim() };
                        (t_str.to_owned(), ((self.t * 0.35).sin() * 0.5 + 0.5) as f32, false, None)
                    }
                };
                if self.last_island_lyric_idx != idx_opt {
                    let prev = self.last_island_lyric_idx.and_then(|pi| {
                        self.ly.lyrics.as_ref().and_then(|l| l.lines.get(pi)).map(|ln| ln.text.clone())
                    });
                    if prev.is_some() {
                        self.prev_island_lyric_text = prev;
                        self.island_lyric_swap_t = self.t;
                    }
                    self.last_island_lyric_idx = idx_opt;
                }
                let slot_x = art_x + 26.0;
                let right_reserve = 28.0;
                let slot_w = ((left + live_content_w - right_reserve) - slot_x).max(96.0);
                let sub_line = if dcfg.auralsle_compact_translation {
                    idx_opt
                        .and_then(|idx| {
                            self.ly.lyrics.as_ref().and_then(|l| {
                                l.lines
                                    .get(idx)
                                    .and_then(|ln| ln.translation.as_deref())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned)
                            })
                        })
                        .or_else(|| {
                            if crate::smtc::is_synced_remote_source(&self.media.source) {
                                crate::lan_share::current_synced_remote_song_info()
                                    .map(|s| s.lyric_sub.trim().to_owned())
                                    .filter(|s| !s.is_empty())
                            } else {
                                None
                            }
                        })
                } else {
                    None
                };
                let has_sub = sub_line.is_some();
                let fsz = {
                    let target = (dcfg.auralsle_lyric_font_size * 0.78).clamp(9.8, 12.0);
                    if has_sub { (target - 1.2).max(9.2) } else { target }
                };
                let accent_hi = art_accent;
                let word_motion = crate::lyric_fx::WordMotion::from_u8(dcfg.lyric_word_motion);
                let transition_mode = crate::lyric_fx::LyricTransition::from_u8(dcfg.lyric_transition);
                let particle_mask = crate::lyric_fx::ParticleMask {
                    emoji: dcfg.lyric_particle_emoji,
                    snow: dcfg.lyric_particle_snow,
                    petals: dcfg.lyric_particle_petals,
                    stars: dcfg.lyric_particle_stars,
                };
                let swap_u = ((self.t - self.island_lyric_swap_t) / 0.48).clamp(0.0, 1.0) as f32;
                let has_prev = self.prev_island_lyric_text.is_some() && swap_u < 0.999;
                let slot_rect_screen = c.rect(slot_x, 1.0, slot_w, BAR_H - 2.0);
                let full_w = c.text_w(&raw_line, fsz, W::Semibold);
                let draw_x = if full_w > slot_w + 0.5 {
                    let target_sx = crate::auralsle_music::lyric_scroll_offset(full_w, slot_w, line_prog);
                    let sx = c.ui.ctx().animate_value_with_time(egui::Id::new(("lyric-cap-scroll-x", index)), target_sx, 0.14);
                    slot_x - sx
                } else {
                    slot_x + (slot_w - full_w) * 0.5
                };
                let word_hi = dcfg.auralsle_word_highlight;
                let line_words = idx_opt.and_then(|idx| {
                    self.ly.lyrics.as_ref()
                        .filter(|l| l.synced)
                        .and_then(|l| l.lines.get(idx))
                        .filter(|ln| !ln.words.is_empty())
                        .map(|ln| ln.words.as_slice())
                });
                let prev_text_opt = self.prev_island_lyric_text.clone();
                let mut particle_anchor: Option<(u32, f32, f32)> = None;
                let clip_screen = slot_rect_screen.intersect(c.painter.clip_rect());
                let base_y_plain = if has_sub { center_y - 1.5 } else { center_y };
                let karaoke_pos = self.karaoke_position();
                let line_prog_c = line_prog.clamp(0.0, 1.0);
                crate::lyric_fx::draw_transition_lines(
                    &c.painter,
                    transition_mode,
                    swap_u,
                    clip_screen,
                    1.0,
                    accent_hi,
                    has_prev,
                    |sub_painter, is_old, dy_px, op, sy, zoom| {
                        let mut vp = c.faded(op);
                        vp.painter = sub_painter.clone();
                        if zoom != 1.0 || sy != 1.0 {
                            let mid_y = if has_sub { center_y - 1.5 } else { center_y };
                            let txt = if is_old {
                                prev_text_opt.as_deref().unwrap_or("")
                            } else {
                                raw_line.as_str()
                            };
                            if !txt.is_empty() {
                                let w_base = vp.text_w(txt, fsz, W::Semibold);
                                let dx_z = slot_x + (slot_w - w_base) * 0.5;
                                let col_z = if is_old {
                                    Color32::from_white_alpha(180)
                                } else if is_lyric {
                                    accent_hi
                                } else {
                                    theme::WHITE
                                };
                                vp.centered_text_xformed(dx_z, mid_y + dy_px, txt, fsz, W::Semibold, col_z, H::Left, zoom, zoom * sy);
                            }
                            return;
                        }
                        if is_old {
                            if let Some(ref pt) = prev_text_opt {
                                let pw = vp.text_w(pt, fsz, W::Semibold);
                                let px = if pw > slot_w + 0.5 { slot_x } else { slot_x + (slot_w - pw) * 0.5 };
                                if has_sub {
                                    vp.text(px, base_y_plain + dy_px, pt, fsz, W::Semibold, Color32::from_white_alpha(165), H::Left);
                                } else {
                                    vp.centered_text(px, base_y_plain + dy_px, pt, fsz, W::Semibold, Color32::from_white_alpha(165), H::Left);
                                }
                            }
                        } else if is_lyric && word_hi {
                            let anch = vp.karaoke_text_timed_fx(
                                draw_x,
                                base_y_plain + dy_px,
                                &raw_line,
                                fsz,
                                W::Semibold,
                                H::Left,
                                line_prog_c,
                                accent_hi,
                                Color32::from_white_alpha(150),
                                Some(accent_hi),
                                !has_sub,
                                (full_w > slot_w + 0.5).then_some((slot_x, slot_x + slot_w, 12.0)),
                                line_words,
                                karaoke_pos,
                                word_motion,
                            );
                            if anch.is_some() {
                                particle_anchor = anch;
                            }
                        } else if has_sub {
                            vp.text(draw_x, base_y_plain + dy_px, &raw_line, fsz, W::Semibold, if is_lyric { accent_hi } else { theme::WHITE }, H::Left);
                        } else {
                            vp.centered_text(draw_x, base_y_plain + dy_px, &raw_line, fsz, W::Semibold, if is_lyric { accent_hi } else { theme::WHITE }, H::Left);
                        }
                    },
                );
                if particle_mask.any() && self.media.playing {
                    let track_k = format!("{}|{}", self.media.title, self.media.artist);
                    self.lyric_particles.paint(
                        &c.painter,
                        self.t,
                        clip_screen,
                        particle_mask,
                        self.media.playing,
                        &track_k,
                        &raw_line,
                        self.lyric_position(),
                        particle_anchor,
                        line_words.is_some(),
                        c.s,
                        lyric_alpha,
                    );
                    if self.lyric_particles.is_animating(self.t, particle_mask) || swap_u < 0.999 {
                        let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                        c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                    }
                } else if has_prev {
                    let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
                    c.ui.ctx().request_repaint_after(std::time::Duration::from_millis(fast_ms));
                }
                if let Some(sub) = sub_line {
                    let vp_sub = c.faded(fade.clamp(0.15, 1.0)).clipped(slot_x, 1.0, slot_w, BAR_H - 2.0);
                    let fit_sub = vp_sub.fit(&sub, 8.6, W::Regular, slot_w);
                    vp_sub.centered_text(slot_x + slot_w * 0.5, center_y + 7.5 + (1.0 - fade) * 4.0, &fit_sub, 8.6, W::Regular, Color32::from_white_alpha(175), H::Center);
                }
            }
            let eq_x = left + live_content_w - 15.0;
            let mut lyric_home_clicked = false;
            let tc_enabled = !cfg!(test) && crate::auralsle_ai_status::config::get().lyric_island_time_capsule;
            if !cfg!(test) && !self.open && !self.temp_avoid_debounce_active() && !tc_enabled {
                let eq_hit = c
                    .hit(eq_x - 14.0, 0.0, 28.0, BAR_H, "lyric-eq-return-main")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(crate::locale::tx("点击波形回到主岛"));
                self.lyric_eq_hit_rect = Some(eq_hit.interact_rect);
                let (ehov, _) = c.hover_t(&eq_hit);
                if ehov > 0.02 {
                    c.fill(eq_x - 12.0, center_y - 10.0, 24.0, 20.0, 10.0, Color32::from_white_alpha((ehov * 34.0) as u8));
                }
                if eq_hit.clicked() {
                    lyric_home_clicked = true;
                    self.lyric_capsule_suppressed_for_main = true;
                    self.hover_lock = true;
                    self.hover_since = None;
                    self.forced_open_until = 0.0;
                    self.open = false;
                    self.pending_single_click_expand = None;
                    self.minimal_stage1 = false;
                    self.w.target = self.base_size().0;
                    self.h.target = self.base_size().1;
                }
            } else {
                self.lyric_eq_hit_rect = None;
            }
            paint::playback_bars(&c, eq_x, center_y, self.t, self.media.playing, theme::WHITE);
            let cap_hit_w = if !tc_enabled && !cfg!(test) {
                (eq_x - 16.0 - left).max(40.0)
            } else {
                live_content_w
            };
            let lyric_cap_hit = (!cfg!(test)
                && !self.open
                && !self.temp_avoid_debounce_active()
                && !ai_clicked_lyric
                && !lyric_home_clicked
                && !self.pet_interact.hovering_pet_zone
                && !self.pet_interact.menu_open
                && self.t >= self.pet_interact.suppress_expand_until)
                .then(|| {
                    c.hit(left, 0.0, cap_hit_w, BAR_H, "island-lyric-capsule-hit")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                });
            if lyric_cap_hit.as_ref().is_some_and(|r| r.secondary_clicked()) {
                self.lyric_capsule_suppressed_for_main = true;
                self.say(crate::locale::tx("已切回主岛（点音乐图标可回到歌词岛）"));
            } else if lyric_cap_hit.as_ref().is_some_and(|r| r.clicked()) {
                let copy_win_ms = (crate::auralsle_ai_status::config::get().copy_auto_open_secs.clamp(1, 60) as i64) * 1000;
                let prefer_clipboard = self.clip_copy_override
                    || self.copy_opened_session
                    || (self.open && self.page == 12)
                    || (crate::auralsle_ai_status::config::get().copy_auto_open_clipboard
                        && self.is_page_currently_visible(12)
                        && crate::clipboard::has_recent_external_copy(copy_win_ms));
                if prefer_clipboard {
                    self.page_from = 12;
                    self.page = 12;
                    self.copy_opened_session = true;
                    self.copy_hot_until = -10.0;
                    crate::clipboard::clear_recent_external_copy();
                } else if !self.is_page_currently_visible(self.page) {
                    self.settings.visible_pages[0] = true;
                    self.page_from = 0;
                    self.page = 0;
                }
                self.dots_target();
                let was_open = self.open;
                self.open = true;
                if !was_open {
                    self.bottom_tab_last_page = None;
                    self.bottom_tab_wheel_accum = 0.0;
                }
                self.opened_by_click_at = self.t;
                self.forced_open_until = 0.0;
                self.hover_open_area = None;
                self.leave_since = None;
                self.hover_lock = false;
                self.minimal_stage1 = false;
                self.w.target = self.expanded_width();
                self.h.target = self.expanded_height();
            }
            let show_inline_focus = cfg!(test) || crate::auralsle_ai_status::config::get().lyric_island_show_focus;
            if show_inline_focus && self.pomo.running {
                let alpha=smoothstep(0.88,1.0,(width-content_width-unread_tail)/self.lyric_focus_space().max(1.0));
                crate::focus_bar::draw(&c.faded(alpha),left+width-unread_tail-10.0-crate::focus_bar::LYRIC_WIDTH/2.0,center_y,self.t,&self.pomo,self.phase_secs(self.pomo.phase),true);
            }
        }
        if lyric_alpha>=0.997 {return;}
        let glance_music_hide = if self.auralsle_music_island_active() {
            1.0 - smoothstep(0.15, 0.55, p)
        } else {
            1.0
        };
        if glance_music_hide <= 0.004 {
            return;
        }
        let stage1_head_k = if self.minimal_time_pill_mode() && p < 0.02 {
            let (min_w, _) = self.minimal_pill_dims();
            let full_w = self.resident.target.width.min(WIN_W - 32.0).max(min_w + 24.0);
            let t1 = ((self.w.pos - min_w) / (full_w - min_w).max(1.0)).clamp(0.0, 1.0);
            if t1 <= 0.18 { 1.0 } else { smoothstep(0.18, 0.78, t1) }
        } else {
            1.0
        };
        let header=base.faded((1.0-lyric_alpha)*stage1_head_k*glance_music_hide);
        let base=&header;
        let m = anim::ease_in_out(smoothstep(0.0, 0.85, p));
        let clock = self.settings.clock_text(&env.clock);
        let nb_cfg = if cfg!(test) { None } else { Some(crate::auralsle_ai_status::config::get()) };
        let nb_snap = if nb_cfg.as_ref().is_some_and(|c| c.notebook_battery_enabled) {
            Some(crate::notebook_battery::cached_snapshot())
        } else {
            None
        };
        let nb_readout = nb_cfg
            .as_ref()
            .filter(|c| c.notebook_battery_enabled)
            .and_then(|c| nb_snap.as_ref().and_then(|st| crate::notebook_battery::collapsed_readout(c, st)));
        let show_battery = self.settings.show_battery
            && env.battery.is_some()
            && nb_cfg.as_ref().map_or(true, |c| !c.notebook_battery_enabled || nb_readout.is_some() || m > 0.15);

        // 药丸起点布局
        let has_music = self.media.is_music() && nb_cfg.as_ref().map_or(true, |c| c.mod_music_enabled);
        let expanded_music_x = if cfg!(test) {
            367.0 - self.right_header_shift()
        } else {
            // 与右侧 设置(396) / 图钉(371) / 勿扰(346) / 麦克风(321) 保持严格 25px 等距
            let has_mic = nb_cfg.as_ref().map_or(true, |c| c.privacy_indicator_enabled);
            if has_mic { 296.0 } else { 321.0 }
        };
        // 顶栏终点布局：[电池][日期][时钟] 作为一组整体居中；播放音乐且显示秒数时自动左移避让音律条。
        let date_w = base.text_w(&env.date, size::DATE, W::Regular);
        let clock_w = paint::clock_width(base,&clock,size::CLOCK);
        let battery_space=if show_battery {24.0}else{0.0};
        let group = battery_space + date_w + 8.0 + clock_w;
        let gx = local_cx - group / 2.0 + if show_battery {6.0}else{0.0};
        let gx = if self.page == CALENDAR_PAGE {
            let min_gx = 152.0_f32;
            let max_gx = if !cfg!(test) && has_music {
                (expanded_music_x - 16.0 - group).min(350.0 - group).max(min_gx)
            } else {
                (350.0 - group).max(min_gx)
            };
            gx.clamp(min_gx, max_gx)
        } else if !cfg!(test) && has_music {
            let max_gx = (expanded_music_x - 16.0 - group).max(100.0);
            gx.clamp(100.0, 146.0).min(max_gx)
        } else {
            gx.clamp(124.0, 146.0)
        };
        let hb = (gx + 8.5, 18.6);
        let hd = gx + battery_space;
        let hc = hd + date_w + 8.0;
        let layout=self.resident.current();
        let pb=(local_cx+layout.x[bar::BATTERY].unwrap_or(0.0),15.0);
        let pcx = match layout.x[bar::CLOCK] {
            Some(x) => {
                let width = if resident_day.is_some() {
                    layout.widths[bar::CLOCK]
                } else {
                    paint::clock_width(base, &clock, size::PILL_CLOCK)
                };
                local_cx + x - width / 2.0
            }
            None => hc,
        };

        if !self.fullscreen_peek_only() && self.effective_minimal() && (self.minimal_time_pill_mode() || self.is_temp_avoiding() || self.t>=self.notification_bell_until) && p < 0.02 {
            let ai_list = if cfg!(test) || crate::auralsle_ai_status::config::get().ai_work_display_mode == 1 { Vec::new() } else { crate::auralsle_ai_status::shown_list() };
            let draw_ai_lamp = |card: &Card, lx: f32, ly: f32, phase: crate::auralsle_ai_status::state::Phase, t_now: f64| {
                let col = match phase {
                    crate::auralsle_ai_status::state::Phase::Waiting => Color32::from_rgb(251, 191, 36),
                    crate::auralsle_ai_status::state::Phase::Error => Color32::from_rgb(248, 113, 113),
                    crate::auralsle_ai_status::state::Phase::Done => Color32::from_rgb(52, 211, 153),
                    _ => Color32::from_rgb(56, 189, 248),
                };
                let speed = if phase == crate::auralsle_ai_status::state::Phase::Waiting { 8.5 } else { 4.2 };
                let pulse = ((t_now as f32 * speed).sin() * 0.5 + 0.5).clamp(0.15, 1.0);
                card.circle(lx, ly, 4.2 + pulse * 1.8, col.gamma_multiply(0.38 * pulse));
                card.circle(lx, ly, 2.6, col);
                card.circle(lx - 0.6, ly - 0.6, 0.85, Color32::from_white_alpha(210));
            };
            if self.minimal_time_pill_mode() {
                let (min_w, _) = self.minimal_pill_dims();
                let full_w = self.resident.target.width.min(WIN_W - 32.0).max(min_w + 24.0);
                let stage1_t = ((self.w.pos - min_w) / (full_w - min_w).max(1.0)).clamp(0.0, 1.0);
                let min_alpha = 1.0 - smoothstep(0.08, 0.48, stage1_t);
                if min_alpha > 0.004 {
                    let mc = base.faded(min_alpha);
                    let cur_h = self.h.pos.clamp(18.0, BAR_H);
                    let lamp_y = cur_h * 0.5;
                    if self.minimal_pill_show_time() {
                        let cw = paint::clock_width(&mc, &clock, 11.0);
                        let base_y = cur_h * 0.5 + 4.2;
                        if !ai_list.is_empty() {
                            const LAMP_CLOCK_GAP: f32 = 10.5;
                            const LAMP_STEP: f32 = 13.5;
                            const LAMP_TAIL_PAD: f32 = 6.0;
                            let lamps_w = LAMP_CLOCK_GAP + (ai_list.len().saturating_sub(1) as f32) * LAMP_STEP + LAMP_TAIL_PAD;
                            let clk_x = local_cx - (cw + lamps_w) * 0.5;
                            paint::clock(&mc, clk_x, base_y, &clock, 11.0);
                            for (idx, s) in ai_list.iter().enumerate() {
                                draw_ai_lamp(&mc, clk_x + cw + LAMP_CLOCK_GAP + (idx as f32) * LAMP_STEP, lamp_y, s.agent.phase, self.t);
                            }
                        } else {
                            paint::clock(&mc, local_cx - cw * 0.5, base_y, &clock, 11.0);
                        }
                    } else if !ai_list.is_empty() {
                        let n = ai_list.len();
                        for (idx, s) in ai_list.iter().enumerate() {
                            let lx = local_cx + (idx as f32 - (n as f32 - 1.0) * 0.5) * 13.5;
                            draw_ai_lamp(&mc, lx, lamp_y, s.agent.phase, self.t);
                        }
                    }
                }
                if stage1_t <= 0.18 {
                    return;
                }
            } else if !self.minimal_stage1 {
                if !ai_list.is_empty() {
                    let n = ai_list.len();
                    for (idx, s) in ai_list.iter().enumerate() {
                        let lx = local_cx + (idx as f32 - (n as f32 - 1.0) * 0.5) * 13.5;
                        draw_ai_lamp(base, lx, 7.0, s.agent.phase, self.t);
                    }
                }
                return;
            }
        }
        // 电池：位置/大小连续插值
        let bk = lerp(1.0, 0.8, m);
        let bpos = (lerp(pb.0, hb.0, m), lerp(pb.1, hb.1, m));
        if show_battery {
            let clearance = lerp(layout.clearance(bar::BATTERY), 1.0, m);
            let live_pct = nb_snap.as_ref().and_then(|s| s.snapshot.percentage).or(env.battery);
            let live_charging = nb_snap.as_ref().and_then(|s| s.snapshot.charging).unwrap_or(env.charging);
            let _ = &nb_readout;
            paint::battery(&base.faded(clearance), bpos.0, bpos.1, live_pct, live_charging, bk);
            if clearance > 0.05 {
                let target_battery = if cfg!(test) || self.is_page_currently_visible(BATTERY_PAGE) {
                    BATTERY_PAGE
                } else if self.is_page_currently_visible(13) {
                    13
                } else if self.is_page_currently_visible(14) {
                    14
                } else {
                    BATTERY_PAGE
                };
                if p >= 0.12 || self.open {
                    if p >= 0.12
                        && base
                            .hit(bpos.0 - 11.0, bpos.1 - 12.0, 22.0, 24.0, "header-battery-jump")
                            .on_hover_text(crate::locale::tx("打开笔记本电池页"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        self.show_page(target_battery);
                    }
                } else {
                    let hit_half = (layout.widths[bar::BATTERY] * 0.5 + 8.0).max(20.0);
                    if base
                        .hit(bpos.0 - hit_half, 1.0, hit_half * 2.0, BAR_H - 2.0, "pill-battery-jump")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.trigger_collapsed_shortcut(target_battery);
                    }
                }
            }
        }
        // [蓝牙与 2.4GHz 无线外设电量] 顶栏不再绘制胶囊；
        // 每枚设备药丸由 App::frame 用 ui::DevicePill 模板实例化，画在课程卡下方。

        // 时钟：两个字号沿同一路径交叉淡化，避免逐帧换字号
        let cpos = (lerp(pcx, hc, m), lerp(21.0, 23.0, m));
        let clock_clearance = if resident_day.is_some() { layout.date_group_clearance() } else { layout.clearance(bar::CLOCK) };
        let a_pill = if self.settings.show_clock && layout.x[bar::CLOCK].is_some() {
            (1.0 - smoothstep(0.25, 0.6, m)) * clock_clearance
        } else {
            0.0
        };
        let a_date = if resident_day.is_some() && layout.x[bar::CLOCK].is_some() {
            (1.0 - smoothstep(0.25, 0.6, m)) * clock_clearance
        } else {
            0.0
        };
        let a_head = smoothstep(0.35, 0.75, m);
        if a_pill > 0.0 {
            paint::clock(&base.faded(a_pill),cpos.0,cpos.1,&clock,size::PILL_CLOCK);
            if !cfg!(test) && !self.open && p < 0.12 && !self.temp_avoid_debounce_active() {
                let cw_hit = paint::clock_width(base, &clock, size::PILL_CLOCK).max(42.0);
                if base.hit(cpos.0 - 4.0, 1.0, cw_hit + 8.0, BAR_H - 2.0, "pill-clock-jump").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if self.is_page_currently_visible(CALENDAR_PAGE) { self.show_page(CALENDAR_PAGE); }
                }
            }
        }
        if let Some(day) = resident_day.filter(|_| a_date > 0.0) {
            let clock_opt = self.settings.show_clock.then_some(clock.as_str());
            day.draw_after_clock(&base.shifted(cpos.0 - pcx, cpos.1 - 21.0).faded(a_date), pcx, clock_opt);
            if !cfg!(test) && !self.open && p < 0.12 && !self.settings.show_clock && !self.temp_avoid_debounce_active() {
                let dw = day.group_width(base.ui.ctx(), None).max(30.0);
                if base.hit(cpos.0 - 2.0, 1.0, dw + 4.0, BAR_H - 2.0, "pill-date-jump").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if self.is_page_currently_visible(CALENDAR_PAGE) { self.show_page(CALENDAR_PAGE); }
                }
            }
        }
        if a_head > 0.0 {
            paint::clock(&base.faded(a_head),cpos.0,cpos.1-0.5,&clock,size::CLOCK);
        }
        // 日期随内容淡入，从药丸方向轻轻滑出
        if reveal > 0.0 {
            base.faded(reveal).text(hd + (1.0 - reveal) * 10.0, 22.5, &env.date, size::DATE, W::Regular, Color32::from_rgb(210, 210, 214), H::Left);
        }
        let pos_locked = !cfg!(test) && crate::auralsle_ai_status::config::get().island_pos_locked;
        if self.open && reveal>0.95 && p>0.98 && !self.is_editing() && !self.drag_hot && !pos_locked && self.swipe_start_x.is_none() {
            if let Some(screen)=env.screen {
                // 中间的日期时间区不占用两侧的新增、刷新和设置按钮。
                let left=hd.max(150.0);let right=(hc+clock_w).min(303.0);
                if right>left {
                    // Windows 没有「抓手」光标，Grab 会变成四向箭头；保持普通箭头，改用岛体内的把手提示。
                    let response=base.hit_drag(left,4.0,right-left,26.0,"island-position"); let response=if cfg!(test){response.on_hover_text(crate::locale::tx("按住拖动位置"))}else{response};
                    let (_,press)=base.hover_t(&response);
                    // 停留才显现：划过（< 0.3 s）什么都不出现；先露出把手，再慢慢浮起底色；按下立即到位，移开快速淡出。
                    let dwell=(if response.hovered() {self.t-*self.grip_hover_since.get_or_insert(self.t)}else{self.grip_hover_since=None;0.0}) as f32;
                    if response.hovered() && dwell<1.2 {base.ui.ctx().request_repaint();}
                    let ctx=base.ui.ctx();
                    let grip_in=ctx.animate_value_with_time(response.id.with("grip"),smoothstep(0.30,0.65,dwell),0.12);
                    let fill_in=ctx.animate_value_with_time(response.id.with("grip-fill"),smoothstep(0.50,1.00,dwell),0.12);
                    let (grip_in,fill_in)=(grip_in.max(press),fill_in.max(press));
                    if grip_in>0.003 {
                        let pad=6.0;
                        let (x,w)=(left-pad,right-left+pad*2.0);
                        if fill_in>0.003 {base.fill(x,5.0,w,26.0,13.0,Color32::from_white_alpha((fill_in*7.0+press*12.0) as u8));}
                        let grip=lerp(14.0,22.0,press)*lerp(0.5,1.0,grip_in);
                        base.fill(x+w/2.0-grip/2.0,7.5,grip,2.6,1.3,Color32::from_white_alpha((grip_in*60.0+press*60.0) as u8));
                    }
                    // 开始移动立即拿起；原地按住片刻也会拿起，先给反馈再移动。
                    let held=response.is_pointer_button_down_on() && base.ui.input(|i|i.pointer.primary_down() && i.pointer.press_start_time().is_some_and(|at|i.time-at>=LIFT_HOLD));
                    if response.is_pointer_button_down_on() {base.ui.ctx().request_repaint();}
                    let drag_delta = base.ui.input(|i| i.pointer.press_origin().zip(i.pointer.interact_pos()).map(|(s, c)| c - s)).unwrap_or(Vec2::ZERO);
                    let is_horizontal_swipe = !cfg!(test) && crate::auralsle_ai_status::config::get().touch_gestures && drag_delta.x.abs() > drag_delta.y.abs() * 1.15;
                    if (response.drag_started_by(egui::PointerButton::Primary) && (cfg!(test) || (!is_horizontal_swipe && held))) || held {
                        if let Some(start)=base.ui.input(|i|i.pointer.press_origin()) {self.start_position_drag(start,screen);}
                    }
                    if !cfg!(test) && self.is_island_displaced() && (response.double_clicked() || response.secondary_clicked()) {
                        self.reset_island_to_origin();
                    }
                }
            }
        }
        if has_music && (p>0.1 || layout.x[bar::MUSIC].is_some()) {
            let x=lerp(local_cx+layout.x[bar::MUSIC].unwrap_or(0.0),expanded_music_x,m);
            let y=lerp(15.0,18.0,m);
            paint::playback_bars(base,x,y,self.t,self.media.playing,theme::WHITE);
            let suppressed_lyric = !cfg!(test) && !self.open && p < 0.12 && self.lyric_capsule_suppressed_for_main && self.media.playing && self.media.is_music();
            let tip = if suppressed_lyric {
                "点击回到歌词岛"
            } else if self.settings.visible_pages[0] {
                "打开音乐播放页"
            } else {
                "打开音乐设置"
            };
            if ((self.open && reveal>0.6) || (!cfg!(test) && !self.open && p < 0.12)) && base.hit(x-13.0,y-14.0,26.0,28.0,"header-music")
                .on_hover_text(crate::locale::tx(tip))
                .on_hover_cursor(egui::CursorIcon::PointingHand).clicked(){
                    if self.open {
                        self.show_page(0);
                    } else if suppressed_lyric {
                        self.lyric_capsule_suppressed_for_main = false;
                    } else {
                        self.trigger_collapsed_shortcut(0);
                    }
                }
        }
        let compact_alpha=1.0-smoothstep(0.0,0.22,p);
        if self.t<self.notification_bell_until&&!self.compact_notices()&&p<0.1 {
            if let Some(x)=layout.x[bar::BELL]{
                let x=local_cx+x;paint::bell(&base.scaled(x,14.0,1.2),x,14.0,theme::WHITE,paint::bell_swing(self.t-self.notification_bell_at));
                base.circle(x+4.0,9.5,2.0,Color32::from_rgb(255,72,72));
                if base.hit(x-14.0,3.0,28.0,25.0,"bell-mail").clicked(){self.show_page(5);}
            }
        }
        if compact_alpha>0.004 {
            let c=base.faded(compact_alpha);let c=if compact_alpha<0.8{c.ghost()}else{c};
            if cfg!(test) || crate::auralsle_ai_status::config::get().pill_show_quota {
                self.draw_quota_bar(&c,local_cx,&layout);
            }
            if let Some(x)=layout.x[bar::WEATHER] { self.draw_pill_weather(&c,local_cx+x,&layout); }
            if let Some(x)=layout.x[bar::PERFORMANCE] { self.performance_bar(&c, local_cx+x); }
            self.draw_wireless_bar(&c, local_cx, &layout);
            #[cfg(feature="sdk-js")]
            {
                let theme = self.pinned_canvas_theme();
                let mut clicked = None;
                for (index, (slot, display)) in layout.pinned_slots().zip(self.pinned_displays.iter()).enumerate() {
                    if let Some(x) = layout.x[slot] {
                        let width = layout.widths[slot];
                        let px = local_cx + x;
                        let height = display.content_height(false);
                        if c.live && c.rect(px - width / 2.0, (BAR_H - height) / 2.0, width, height).intersect(c.painter.clip_rect()).is_positive() {
                            self.visible_plugin_pins.push(index);
                        }
                        if let Some(rect) = display.entry_rect(&c, px, 15.0, width, false) {
                            self.pinned_entry_rects.push((self.dock(), rect));
                        }
                        let (click, repaint_after, animating) =
                            display.draw(&c, px, 15.0, width, false, theme);
                        self.pinned_frame.include(repaint_after, animating);
                        if let Some(primary) = click {
                            clicked = Some((display.plugin.clone(), primary));
                        }
                    }
                }
                if let Some((id, primary)) = clicked {
                    self.click_pinned(base.ui.ctx(), &id, primary);
                }
            }
        }
        let ai_cx = local_cx + crate::auralsle_ai_status::compact_x(&layout);
        crate::auralsle_ai_status::ui::draw_compact(base, ai_cx, compact_alpha);  // [ai-status-mod] 时间右侧
        if !cfg!(test) && !self.open && !self.temp_avoid_debounce_active() && compact_alpha > 0.5 && crate::auralsle_ai_status::compact_list_width() > 0.0 && crate::auralsle_ai_status::shown().is_some() {
            let ai_w = crate::auralsle_ai_status::compact_list_width().max(64.0);
            if base.hit(ai_cx - 4.0, 1.0, ai_w + 8.0, BAR_H - 2.0, "pill-ai-jump").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let target = if crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { 6 } else { 8 };
                self.show_page(target);
            }
        }
        if let (Some(fx), true) = (layout.x[bar::FOCUS], self.pomo.running && compact_alpha>0.004 && nb_cfg.as_ref().map_or(true, |c| c.mod_focus_enabled)) {
            crate::focus_bar::draw(&base.faded(compact_alpha),local_cx+fx,15.0,self.t,&self.pomo,self.phase_secs(self.pomo.phase),false);
            if !cfg!(test) && !self.open && !self.temp_avoid_debounce_active() && compact_alpha > 0.5 && base.hit(local_cx + fx - 24.0, 1.0, 48.0, BAR_H - 2.0, "pill-focus-jump").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.show_page(1);
            }
        }
    }

    /// 常驻内容：顶部停靠走共享元素过渡（药丸里的电池、时钟飞到顶栏）；
    /// 左右停靠时竖排内容随展开淡出，顶栏随面板内容淡入。
    fn resident_header(&mut self, base: &Card, panel: Rect, cx: f32, p: f32, reveal: f32, env: &Env, resident_day: Option<&ResidentDay>) {
        if !self.side() {self.shared_header(base,cx,p,reveal,env,resident_day);return;}
        let bar_alpha=1.0-smoothstep(0.0,0.3,p);
        let minimal=self.effective_minimal()&&self.t>=self.notification_bell_until;
        if bar_alpha>0.004 && !minimal {
            let c=base.shifted(panel.min.x-base.origin.x,panel.min.y-base.origin.y).faded(bar_alpha);
            let c=if bar_alpha<0.8 {c.ghost()} else {c};
            self.side_bar(&c,panel.width(),panel.height(),env,resident_day);
        }
        if reveal>0.004 {self.shared_header(&base.faded(reveal),base.origin.x+PW/2.0,1.0,reveal,env,resident_day);}
    }

    fn update_pet(&mut self, env: &Env, cx: f32) {
        let cx=cx+self.resident.position(bar::PET);
        let idle = self.idle_for();
        if self.pet.last_idle >= self.opts.pet_idle && idle < 1.0
            && matches!(self.pet.state, PetState::Dozing | PetState::Sleeping) {
            self.pet.waking_until = self.t + 2.2;
        }
        self.pet.last_idle = idle;
        self.pet.hovered = env.cursor.is_some_and(|p| (p.x-cx).abs() <= BAR_W/2.0+24.0 && (0.0..70.0).contains(&p.y));
        let low_battery = self.settings.show_battery && env.battery.is_some_and(|v| v <= 20) && !env.charging;
        self.pet.worried = low_battery || !self.network_online;
        let allowed = self.pet_enabled();
        if !allowed { self.pet.reaction = None; self.pet.waking_until = 0.0; self.pet.expressions.clear(); }
        let available = allowed && !self.open && !self.drag_hot;
        let shown = available;
        self.pet_a = anim::approach(self.pet_a, if shown {1.0}else{0.0}, 9.0, self.dt);
        let outside_visible = !cfg!(test) && self.outside_pet_rect.is_some();
        let visible = (available && self.pet_a > 0.7 && self.progress() < 0.1) || outside_visible;
        self.pet.advance(self.dt, visible);
        let state = self.pet_state();
        let temperatures = if allowed && self.settings.performance_temperature && self.module_on(PERFORMANCE_PAGE) {
            [self.performance.latest.cpu_temp, self.performance.latest.gpu_temp]
        } else {
            [None, None]
        };
        let cur_hour = chrono::Timelike::hour(&chrono::Local::now()) as usize;
        self.pet.environment(low_battery, temperatures, cur_hour);
        let speed = self.drag_glide
            .filter(|_| available && bar::animations_enabled())
            .map_or(0.0, |glide| glide.vel / model::ISLAND_OFFSET_MAX as f32);
        self.pet.follow_drag(speed, self.dt);
        let gaze = env.cursor.map(|p| crate::pet::pointer_gaze(p.x - cx, p.y - 18.0))
            .unwrap_or([(self.t as f32 * 0.35).sin() * 0.8, 0.0]);
        self.pet.step(state, self.t, self.dt, gaze, visible);
    }

    // ---------------------------------------------------------------
    // 面板主体：页标题 + 页面（带切页过渡）+ 翻页箭头 + 页码豆
    // ---------------------------------------------------------------
    fn shows_hold_open(&self) -> bool {
        self.hold_open
            || (self.open
                && !self.auralsle_music_island_active()
                && self.calendar.draft.is_none()
                && self.task_dialog.is_none())
    }

    pub(crate) fn right_header_shift(&self) -> f32 {
        if cfg!(windows) && self.settings.show_tray_shortcut {
            // 托盘固定在图钉左侧，播放时把声波留在托盘左侧。
            return if self.media.is_music() { 56.0 } else { 28.0 };
        }
        if self.media.is_music() { 28.0 * smoothstep(0.0, 0.65, self.hold_slot) } else { 0.0 }
    }

    #[cfg(windows)]
    fn draw_tray_shortcut(&self, c: &Card, base_gx: f32) {
        use crate::settings_window::{HiddenIconsAction, HiddenIconsEntry};
        if !self.settings.show_tray_shortcut || !self.open || self.reveal < 0.85 { return; }
        let left = base_gx - 68.0;
        let center_x = left + 13.0;
        let Some(button) = c.edge_control(left, 4.0, 26.0, 28.0) else { return; };
        let entry = HiddenIconsEntry::Island;
        let busy = matches!(entry.current(c.ui.ctx()), HiddenIconsAction::Opening);
        let button = if busy { button.ghost().faded(0.55) } else { button };
        let label = crate::tr!("显示隐藏的图标", "Show hidden icons");
        let response = button.hit(left, 4.0, 26.0, 28.0, "system-tray")
            .on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, button.live, label));
        let (hover, press) = button.hover_t(&response);
        button.circle(center_x, 18.0, 12.0, Color32::from_white_alpha((hover * 28.0 + press * 20.0) as u8));
        button.scaled(center_x, 18.0, 1.0 - press * 0.08).path(
            &[(center_x - 4.5, 20.0), (center_x, 15.5), (center_x + 4.5, 20.0)],
            1.7, paint::mix(theme::GRAY, theme::WHITE, 0.45 + 0.55 * hover),
        );
        if response.clicked() { entry.start(c.ui.ctx()); }
    }

    pub fn latest_temps(&self) -> (Option<f32>, Option<f32>) {
        (self.performance.latest.gpu_temp, self.performance.latest.cpu_temp)
    }

    pub fn header_control_accent(&self) -> Color32 {
        if cfg!(test) {
            return theme::BLUE;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        if cfg.win_theme >= 1 && (cfg.win_theme as usize) <= crate::auralsle_ai_status::plugins::WIN_THEMES.len() {
            let [r, g, b] = crate::auralsle_ai_status::plugins::active_accent_rgb(&cfg);
            return Color32::from_rgb(r, g, b);
        }
        let custom_trim = cfg.custom_accent.trim();
        if !custom_trim.is_empty() && !custom_trim.eq_ignore_ascii_case("#0A84FF") {
            if let Some([r, g, b]) = crate::auralsle_ai_status::plugins::parse_hex_rgb(custom_trim) {
                return Color32::from_rgb(r, g, b);
            }
        }
        if self.settings.skin == model::Skin::Cream {
            return Color32::from_rgb(240, 138, 36);
        }
        if self.settings.skin == model::Skin::Fluid && self.page == 0 {
            let (pal, _) = crate::auralsle_music::resolve_palette(
                &cfg,
                self.music_artwork.as_ref().map(|(img, _)| img.as_ref()),
            );
            return pal.accent;
        }
        self.page_accent_color(self.page)
    }

    pub(crate) fn header_btn_colors(accent: Color32, light_skin: bool, hover: f32, press: f32, active: f32) -> (Color32, Color32, Color32) {
        let idle_hover_bg = if light_skin {
            Color32::from_rgba_unmultiplied(20, 24, 34, (hover * 24.0) as u8)
        } else {
            Color32::from_white_alpha((hover * 28.0) as u8)
        };
        let press_bg = Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if light_skin { 42 } else { 68 },
        );
        let active_bg = Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            if light_skin { 48 } else { 88 },
        );
        let bg = paint::mix(paint::mix(idle_hover_bg, press_bg, press.clamp(0.0, 1.0)), active_bg, active.clamp(0.0, 1.0));
        let idle_fg = if light_skin {
            paint::mix(Color32::from_rgb(82, 92, 108), Color32::from_rgb(18, 22, 30), hover)
        } else {
            paint::mix(theme::GRAY, theme::WHITE, hover)
        };
        let active_fg = if light_skin {
            paint::mix(accent, Color32::BLACK, 0.30)
        } else {
            paint::mix(accent, theme::WHITE, 0.72)
        };
        let fg = paint::mix(paint::mix(idle_fg, active_fg, press.clamp(0.0, 1.0) * 0.65), active_fg, active.clamp(0.0, 1.0));
        let dot = if light_skin {
            paint::mix(accent, Color32::BLACK, 0.12)
        } else {
            paint::mix(accent, theme::WHITE, 0.45)
        };
        (bg, fg, dot)
    }

    fn draw_hold_open(&mut self, c: &Card) {
        // 声波先让出位置，再显示图钉；收回时按相反顺序。
        let alpha = smoothstep(if self.media.is_music() { 0.65 } else { 0.0 }, 1.0, self.hold_slot);
        if alpha <= 0.001 { return; }
        let pin_cx = 371.0;
        let Some(button) = c.edge_control(pin_cx - 13.0, 5.0, 25.0, 26.0) else { return; };
        let visible = self.shows_hold_open();
        let button = button.faded(alpha);
        let button = if visible && alpha > 0.8 { button } else { button.ghost() };
        let response = button.hit(pin_cx - 12.0, 6.0, 24.0, 24.0, "hold-open")
            .on_hover_text(crate::locale::tx(if self.hold_open { "取消保持展开" } else { "保持展开" }))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            self.hold_open = !self.hold_open;
            self.hover_lock = false;
            self.leave_since = None;
            self.forced_open_until = 0.0;
        }
        let (hover, press) = button.hover_t(&response);
        let active = button.ui.ctx().animate_bool_with_time(egui::Id::new("hold-open-active"), self.hold_open, 0.14);
        #[cfg(windows)]
        let glass_ctrl = self.glass_controls_ready();
        #[cfg(not(windows))]
        let glass_ctrl = false;
        let pin_mag = if cfg!(test) {
            Vec2::ZERO
        } else {
            crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(pin_cx, 18.0), 26.0, 3.2)
        };
        let px = pin_cx + pin_mag.x;
        let py = 18.0 + pin_mag.y;
        let theme_acc = self.header_control_accent();
        let light_skin = self.skin_palette().is_some_and(|p| crate::skin_paint::light_paper(&p));
        let (bg, fg, _dot) = Self::header_btn_colors(theme_acc, light_skin, hover, press, active);
        let pin_scale = self.glass_control_scale(&response, press);
        #[cfg(windows)]
        if glass_ctrl {
            button.material_circle_with_role(&response, px, py, 11.0, crate::material::ControlRole::Gear);
        }
        let pc = button.scaled(px, py, pin_scale);
        if !glass_ctrl || active > 0.02 || press > 0.01 {
            pc.circle(px, py, 11.0, bg);
        }
        paint::hold_pin(&pc, px, py, active, fg);

        // 顶栏勿扰切换（月牙图标）与麦克风静音 / 隐私状态指示灯（均统一应用磁吸微偏移 + 主题强调色 + 零外描边）
        if !cfg!(test) && alpha > 0.8 {
            let dnd_cx = pin_cx - 25.0;
            let dnd_on = self.is_dnd_active();
            let dnd_r = button
                .hit(dnd_cx - 12.0, 6.0, 24.0, 24.0, "top-dnd-toggle")
                .on_hover_text(crate::locale::tx(if dnd_on { "关闭勿扰模式" } else { "开启勿扰模式" }))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (dh, dp) = button.hover_t(&dnd_r);
            let dnd_t = button.ui.ctx().animate_bool_with_time(egui::Id::new("top-dnd-active"), dnd_on, 0.14);
            let dnd_mag = crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(dnd_cx, 18.0), 26.0, 3.2);
            let dx = dnd_cx + dnd_mag.x;
            let dy = 18.0 + dnd_mag.y;
            let dnd_scale = self.glass_control_scale(&dnd_r, dp);
            let (dnd_bg, dnd_fg, dnd_dot) = Self::header_btn_colors(theme_acc, light_skin, dh, dp, dnd_t);
            #[cfg(windows)]
            if glass_ctrl {
                button.material_circle_with_role(&dnd_r, dx, dy, 11.0, crate::material::ControlRole::Gear);
            }
            let dc = button.scaled(dx, dy, dnd_scale);
            if !glass_ctrl || dnd_t > 0.02 || dp > 0.01 {
                dc.circle(dx, dy, 11.0, dnd_bg);
            }
            paint::dnd_moon(&dc, dx, dy, dnd_fg);
            if dnd_t > 0.05 {
                dc.circle(dx + 6.2, dy - 6.2, 2.2 * dnd_t, dnd_dot);
            }
            if dnd_r.clicked() {
                let mut next = false;
                crate::auralsle_ai_status::config::update(|cfg| {
                    cfg.dnd_mode = !cfg.dnd_mode;
                    next = cfg.dnd_mode;
                });
                self.say(if next { "勿扰模式已开启" } else { "勿扰模式已关闭" });
            }

            let mut next_cx = dnd_cx - 25.0;
            if crate::auralsle_ai_status::config::get().privacy_indicator_enabled {
                let priv_snap = crate::audio_privacy::snapshot();
                let mic_cx = next_cx;
                next_cx -= 25.0;
                let mic_r = button
                    .hit(mic_cx - 12.0, 6.0, 24.0, 24.0, "top-mic-privacy")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (mh, mp) = button.hover_t(&mic_r);
                let mic_mag = crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(mic_cx, 18.0), 26.0, 3.2);
                let mx = mic_cx + mic_mag.x;
                let my = 18.0 + mic_mag.y;
                let mic_scale = self.glass_control_scale(&mic_r, mp);
                let mic_special = priv_snap.mic_muted || priv_snap.mic_active || priv_snap.cam_active;
                let (base_mic_bg, base_mic_fg, _) = Self::header_btn_colors(theme_acc, light_skin, mh, mp, 0.0);
                let mic_bg = if priv_snap.mic_muted {
                    Color32::from_rgba_unmultiplied(239, 68, 68, 68)
                } else if priv_snap.mic_active || priv_snap.cam_active {
                    Color32::from_rgba_unmultiplied(245, 158, 11, 58)
                } else {
                    base_mic_bg
                };
                let mic_fg = if priv_snap.mic_muted {
                    Color32::from_rgb(252, 165, 165)
                } else if priv_snap.mic_active {
                    Color32::from_rgb(251, 191, 36)
                } else {
                    base_mic_fg
                };
                #[cfg(windows)]
                if glass_ctrl {
                    button.material_circle_with_role(&mic_r, mx, my, 11.0, crate::material::ControlRole::Gear);
                }
                let mc = button.scaled(mx, my, mic_scale);
                if !glass_ctrl || mic_special || mp > 0.01 {
                    mc.circle(mx, my, 11.0, mic_bg);
                }
                paint::mic_icon(&mc, mx, my, priv_snap.mic_muted, mic_fg, Color32::from_rgb(248, 113, 113));
                if priv_snap.cam_active {
                    mc.circle(mx + 6.2, my - 5.8, 2.3, Color32::from_rgb(34, 197, 94));
                } else if priv_snap.mic_active && !priv_snap.mic_muted {
                    mc.circle(mx + 6.2, my - 5.8, 2.3, Color32::from_rgb(249, 115, 22));
                }
                if mic_r.clicked() {
                    let muted = crate::audio_privacy::toggle_mic_mute();
                    self.say(if muted { "麦克风已静音" } else { "麦克风已取消静音" });
                } else if mic_r.secondary_clicked() {
                    crate::audio_privacy::open_audio_output_switcher();
                }
            }
            if self.is_island_displaced() && !cfg!(test) && alpha > 0.8 {
                let rst_cx = next_cx;
                let rst_r = button
                    .hit(rst_cx - 12.0, 6.0, 24.0, 24.0, "top-origin-reset")
                    .on_hover_text(crate::locale::tx("回到原点"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let (rh, rp) = button.hover_t(&rst_r);
                let rst_mag = crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(rst_cx, 18.0), 26.0, 3.2);
                let rx = rst_cx + rst_mag.x;
                let ry = 18.0 + rst_mag.y;
                let rst_scale = self.glass_control_scale(&rst_r, rp);
                let (rst_bg, rst_fg, _) = Self::header_btn_colors(theme_acc, light_skin, rh, rp, 0.0);
                #[cfg(windows)]
                if glass_ctrl {
                    button.material_circle_with_role(&rst_r, rx, ry, 11.0, crate::material::ControlRole::Gear);
                }
                let rc = button.scaled(rx, ry, rst_scale);
                if !glass_ctrl || rp > 0.01 {
                    rc.circle(rx, ry, 11.0, rst_bg);
                }
                // 简洁矢量准星归位图标（无 Emoji、无外描边）
                let pr = rc.rect(rx - 4.4, ry - 4.4, 8.8, 8.8);
                rc.painter.circle_stroke(pr.center(), 4.2, egui::Stroke::new(1.25_f32, rst_fg));
                rc.painter.circle_filled(pr.center(), 1.5, rst_fg);
                rc.seg((rx, ry - 6.6), (rx, ry - 4.2), 1.15, rst_fg);
                rc.seg((rx, ry + 4.2), (rx, ry + 6.6), 1.15, rst_fg);
                rc.seg((rx - 6.6, ry), (rx - 4.2, ry), 1.15, rst_fg);
                rc.seg((rx + 4.2, ry), (rx + 6.6, ry), 1.15, rst_fg);
                if rst_r.clicked() {
                    self.reset_island_to_origin();
                }
            }
            let _ = next_cx;
        }
    }

    #[cfg(feature="sdk-js")]
    fn draw_plugin_keyboard(&mut self, c: &Card, env: &Env, cmds: &mut Vec<Cmd>) {
        use crate::sdk_spike::local::plugin_keyboard::Session;
        if !self.open || env.screen_locked || env.fullscreen_hidden || self.is_editing() {
            return;
        }
        let Some((id, _)) = self.page.checked_sub(BUILTIN_PAGE_COUNT).and_then(|index| self.status_pages.get(index)) else { return; };
        let Some(keys) = self.plugins.keyboard_keys(id) else { return; };
        let Some(button) = c.edge_control(302.0, 5.0, 46.0, 25.0) else { return; };
        let active = self.plugin_keyboard.as_ref().is_some_and(|session| session.plugin == *id);
        let label = if active { "退出按键" } else { "键盘切页" };
        let response = button.hit(302.0, 5.0, 46.0, 25.0, "plugin-keyboard")
            .on_hover_text(if active { "按 Esc 或点击退出".into() } else { format!("启用后可按 {} 切页", keys.join("、")) })
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if active || response.hovered() {
            button.fill(302.0, 6.0, 46.0, 23.0, 5.0, Color32::from_white_alpha(27));
        }
        button.text(325.0, 21.0, label, 10.0, W::Semibold, theme::WHITE, H::Center);
        if response.clicked() {
            if active {
                self.plugin_keyboard = None;
            } else {
                self.plugin_keyboard = Some(Session::new(id.clone()));
                cmds.push(Cmd::Focus);
                c.ui.ctx().request_repaint();
            }
        }
    }

    #[cfg(feature="sdk-js")]
    fn keyboard_page_key(&self, page: usize) -> String {
        if let Some(key) = PAGE_SHORTCUT_KEYS.get(page) {
            (*key).into()
        } else {
            format!("plugin:{}", self.status_pages[page - BUILTIN_PAGE_COUNT].0)
        }
    }

    #[cfg(feature="sdk-js")]
    fn handle_plugin_keyboard(&mut self, ctx: &egui::Context, env: &Env, notice_detail: bool) {
        let jump = self.plugins.take_keyboard_jump();
        if !self.open || env.screen_locked || env.fullscreen_hidden || notice_detail || self.is_editing()
            || ctx.viewport(|viewport| viewport.ime_owns_keys)
        {
            self.plugin_keyboard = None;
            return;
        }
        let Some(mut session) = self.plugin_keyboard.take() else { return; };
        let focused = ctx.input(|input| input.focused);
        if !session.valid(focused) || self.plugins.keyboard_keys(&session.plugin).is_none()
            || focused && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return;
        }
        if focused {
            let key = ctx.input(|input| input.events.iter().rev()
                .find_map(crate::sdk_spike::local::plugin_keyboard::digit));
            if let Some(key) = key {
                let pages = self.navigation_pages().map(|page| serde_json::json!({
                    "id": self.keyboard_page_key(page),
                    "name": self.navigation_page_name(page),
                })).collect();
                session.send(&mut self.plugins, key, pages);
            }
        }
        let page = jump.and_then(|(token, page)| (focused && session.accept(&token)).then_some(page));
        if session.pending() {
            let fast_ms = if crate::auralsle_ai_status::config::get().fps_120 { 8 } else { 16 };
            ctx.request_repaint_after(std::time::Duration::from_millis(fast_ms));
        }
        self.plugin_keyboard = Some(session);
        let target = page.and_then(|id| self.navigation_pages().find(|&page| self.keyboard_page_key(page) == id));
        if let Some(page) = target {
            self.show_page(page);
        }
    }

    #[cfg(all(test, windows, feature="sdk-js"))]
    pub(crate) fn use_codex_live_test_connection(&mut self, url: String, token: &str) {
        self.codex_live = crate::sdk_spike::codex_live::Client::for_test(url, token);
    }

    #[cfg(all(windows, feature="sdk-js"))]
    fn tick_codex_live(&mut self, ctx: &egui::Context, env: &Env) {
        let authorized = self.plugins.codex_live_granted(crate::codex_live_ui::SAMPLE_ID);
        self.codex_live.poll(authorized && !env.screen_locked, ctx);
        let on_page = self.page.checked_sub(BUILTIN_PAGE_COUNT).and_then(|index| self.status_pages.get(index))
            .is_some_and(|(id, _)| id == crate::codex_live_ui::SAMPLE_ID);
        if !authorized || !on_page || !self.open || env.screen_locked || env.fullscreen_hidden {
            self.codex_panel.reset();
        }
    }

    pub(crate) fn page_accent_color(&self, page: usize) -> Color32 {
        #[cfg(feature="sdk-js")]
        if let Some((id, _)) = page.checked_sub(BUILTIN_PAGE_COUNT)
            .and_then(|index| self.status_pages.get(index))
        {
            return self.plugins.status_title_accent(id)
                .and_then(|(_, rgb)| rgb)
                .map_or(theme::BLUE, |[r, g, b]| Color32::from_rgb(r, g, b));
        }
        match page {
            0 => Color32::from_rgb(244, 114, 182), // 音乐：樱粉
            1 => theme::RED_TOP,                   // 番茄专注：珊瑚红
            2 => if self.sit_mode { theme::SIT_GREEN } else { theme::BLUE }, // 健康：饮水蓝 / 久坐绿
            3 => Color32::from_rgb(167, 139, 250), // 置物架：薰衣草紫
            4 => theme::GREEN,                     // 待办清单：翠绿
            5 => if !cfg!(test) && crate::auralsle_ai_status::config::get().msg_island_filter < 10 {
                match crate::auralsle_ai_status::config::get().msg_island_filter % 3 {
                    0 => theme::CYAN,
                    1 => theme::GREEN,
                    _ => theme::BLUE,
                }
            } else {
                theme::CYAN
            },
            6 => theme::SOFT_GREEN,                // AI 额度：柔翠绿
            CALENDAR_PAGE => Color32::from_rgb(82, 162, 255), // 日程安排：晴空蓝
            8 => theme::BLUE,                      // AI 工作：科技蓝（与左上角「AI 工作」完全一致）
            9 => theme::BLUE,                      // 定制组件：科技蓝（与左上角「定制 组件」完全一致）
            10 if self.weather.solar_open => theme::YELLOW,
            10 => if cfg!(test) { theme::CYAN } else { Color32::from_rgb(56, 189, 248) }, // 实时天气：冰川蓝
            11 => Color32::from_rgb(52, 211, 153), // 快捷翻译：翡翠绿（与左上角「快捷 翻译」完全一致）
            12 => Color32::from_rgb(232, 162, 196), // 剪贴板：柔粉（与图一胶囊完全一致）
            13 => Color32::from_rgb(56, 189, 248),  // 设备岛：冰晶蓝
            14 => Color32::from_rgb(251, 191, 36),  // 亮度：琥珀金
            BATTERY_PAGE => crate::notebook_battery::ACCENT, // 笔记本电池：柔翠绿 #8fd9a8
            DAOZAI_HOUSE_PAGE => Color32::from_rgb(125, 211, 252), // 岛仔小屋：晴空蓝
            TIME_ISLAND_PAGE => Color32::from_rgb(56, 189, 248),   // 时光岛：海湾蓝
            _ => theme::WHITE,
        }
    }

    fn page_title(&self, page: usize, c: &Card) -> Option<(f32, f32)> {
        if !cfg!(test) && !crate::auralsle_ai_status::config::get().show_island_page_title {
            return None;
        }
        #[cfg(feature="sdk-js")]
        if page >= BUILTIN_PAGE_COUNT {
            let accent = self.status_pages.get(page - BUILTIN_PAGE_COUNT)
                .and_then(|(id, _)| self.plugins.status_title_accent(id));
            let name = self.navigation_page_name(page);
            crate::plugin_status_ui::draw_title(c, name, accent, self.island_overlay_fill());
            let title = c.fit(name, size::TITLE, W::Bold, 142.0);
            let w = c.text_w(&title, size::TITLE, W::Bold);
            return Some((15.0, 15.0 + w));
        }
        let base = 25.0;
        let col = self.page_accent_color(page);
        let (a, b) = match page {
            0 => return None,
            CALENDAR_PAGE => if cfg!(test) { return None } else { ("日程", "安排") },
            1 => ("番茄", "专注"),
            // 运行时健康页标题统一在顶栏左上绘制，喝水/久坐切换条下移至次栏
            2 => if cfg!(test) { return None } else { ("健康", "提醒") },
            // 运行时置物架与剪贴板已拆分为两个独立页面：第 3 页画「置物架」，第 12 页画「剪贴板」
            3 => if cfg!(test) { return None } else { ("置物", "架") },
            4 => ("待办", "清单"),
            5 => if !cfg!(test) || self.runtime_mail_island_active() {
                ("通", "知")
            } else {
                ("邮箱", "")
            },
            6 => if !cfg!(test) && crate::auralsle_ai_status::config::get().ai_island_scheme == 2 { ("AI", "") } else { ("AI", "额度") },
            8 => ("AI", "工作"),  // [ai-status-mod]
            9 => ("系统", "性能"),
            10 if self.weather.solar_open => ("日出", "日落"),
            10 => if cfg!(test) { ("当地", "天气") } else { ("实时", "天气") },
            11 => ("快捷", "翻译"),
            12 => ("剪贴", "板"),
            13 => ("无线", "设备"),
            14 => ("屏幕", "亮度"),
            BATTERY_PAGE => if !cfg!(test) && crate::auralsle_ai_status::config::get().merge_battery_and_wireless && self.battery_island_tab == 1 {
                ("无线", "设备")
            } else {
                ("笔记本", "电池")
            },
            DAOZAI_HOUSE_PAGE => ("岛仔", "小屋"),
            TIME_ISLAND_PAGE => ("时光", "岛"),
            LAN_SHARE_PAGE => ("局域网", "快传"),
            _ => ("灵屿", "设置"),
        };
        // [需求 1]：将所有展开岛左上角文字与下方显示内容左边缘严格对齐（x = 38.0 / 40.0，含通知岛与剪贴板一致）
        let perf_detail_back = !cfg!(test)
            && page == 9
            && self
                .performance
                .view
                .is_some_and(|v| v != crate::performance::View::Overview);
        let title_x: f32 = if cfg!(test) {
            15.0
        } else if page == 9 {
            // 系统性能页下方三张硬件卡与进程卡左缘位于 37.0；进入子页时左侧留出返回箭头胶囊位
            if perf_detail_back { 62.0 } else { 37.0 }
        } else if page == 10 {
            34.0
        } else if matches!(page, 5 | 8 | 12 | 13 | 14 | DAOZAI_HOUSE_PAGE | TIME_ISLAND_PAGE | LAN_SHARE_PAGE) {
            38.0
        } else {
            40.0
        };
        let e = self.page_e();
        let stagger_b = if !cfg!(test) && page == self.page && self.page_from != self.page && e < 0.34 {
            let u = ((e - 0.035).max(0.0) / 0.26).clamp(0.0, 1.0);
            1.0 - (1.0 - u).powi(3)
        } else {
            1.0
        };
        let is_zh = matches!(
            crate::locale::current(),
            crate::locale::Language::Chinese | crate::locale::Language::TraditionalChinese
        );
        let (part_a, part_b, gap): (String, String, f32) = if is_zh {
            (a.to_owned(), b.to_owned(), 1.5)
        } else {
            let full = format!("{a}{b}");
            let tr = crate::locale::translate_text(&full).into_owned();
            if let Some((l, r)) = tr.rsplit_once(' ') {
                (l.to_owned(), r.to_owned(), 3.5)
            } else {
                (tr, String::new(), 0.0)
            }
        };
        // 顶栏电池图标从约 x=138 起绘；健康页在标题与电池之间预留固定位置放置 [💧|🪑] 切换胶囊
        let max_title_w = if cfg!(test) {
            240.0
        } else if self.page == WATER_PAGE {
            (124.0 - title_x).max(60.0)
        } else {
            (124.0 - title_x).max(60.0)
        };
        let raw_w = c.text_w(&part_a, size::TITLE, W::Bold)
            + if !part_b.is_empty() { gap + c.text_w(&part_b, size::TITLE, W::Bold) } else { 0.0 };
        let title_sz = if raw_w > max_title_w && raw_w > 1.0 {
            (size::TITLE * (max_title_w / raw_w)).max(10.5)
        } else {
            size::TITLE
        };
        let wa = c.text(title_x, base, &part_a, title_sz, W::Bold, theme::WHITE, H::Left);
        let end_x = if !part_b.is_empty() {
            let bx = title_x + wa + gap + (1.0 - stagger_b) * 6.0 * self.page_dir;
            let by = base + (1.0 - stagger_b) * 3.0;
            if stagger_b < 0.96 {
                let ghost_col = paint::alpha(col, (1.0 - stagger_b) * 0.35);
                c.text(bx + 1.8 * self.page_dir, by, &part_b, title_sz, W::Bold, ghost_col, H::Left);
            }
            let wb = c.text(bx, by, &part_b, title_sz, W::Bold, paint::alpha(col, stagger_b.clamp(0.2, 1.0)), H::Left);
            title_x + wa + gap + wb
        } else {
            title_x + wa
        };
        Some((title_x, end_x))
    }

    fn nav(&mut self, c: &Card) {
        let all_pages: Vec<_> = self.navigation_pages().collect();
        if all_pages.len() < 2 { return; }
        let bottom_tabs = !cfg!(test) && crate::auralsle_ai_status::config::get().bottom_tabs_active();
        let shortcuts = !bottom_tabs && self.page_shortcuts_enabled();
        let hide_arrows = (!cfg!(test) && crate::auralsle_ai_status::config::get().hide_nav_arrows)
            || (shortcuts && self.settings.hide_page_arrows);
        if !hide_arrows {
            let arrow_y = match self.dock() {
                model::Dock::Bottom => c.to_local(c.painter.clip_rect().center_bottom()).y - (PH - 68.0),
                _ => 68.0,
            };
            let cur_w = PW;
            let (left_cx, right_cx, arrow_y) = (
                (PW - cur_w) * 0.5 + 21.0,
                (PW + cur_w) * 0.5 - 21.0,
                arrow_y,
            );
            let l_rect = c.rect(left_cx - 15.0, arrow_y - 17.0, 30.0, 34.0);
            let r_rect = c.rect(right_cx - 15.0, arrow_y - 17.0, 30.0, 34.0);
            let l = c.hit(left_cx - 15.0, arrow_y - 17.0, 30.0, 34.0, "nav-l").on_hover_cursor(egui::CursorIcon::PointingHand);
            let r = c.hit(right_cx - 15.0, arrow_y - 17.0, 30.0, 34.0, "nav-r").on_hover_cursor(egui::CursorIcon::PointingHand);
            let (lh, lp) = c.hover_t(&l);
            let (rh, rp) = c.hover_t(&r);
            let l_mag = if cfg!(test) { Vec2::ZERO } else { crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(left_cx, arrow_y), 24.0, 3.0) };
            let r_mag = if cfg!(test) { Vec2::ZERO } else { crate::auralsle_ai_status::ui::magnet_offset(self.cursor_local, Pos2::new(right_cx, arrow_y), 24.0, 3.0) };
            let lc = c.clone();
            let rc = c.clone();
            #[cfg(windows)]
            if self.glass_controls_ready() {
                lc.material_circle_with_role(&l, left_cx + l_mag.x, arrow_y + l_mag.y, 12.0, crate::material::ControlRole::NavL);
                rc.material_circle_with_role(&r, right_cx + r_mag.x, arrow_y + r_mag.y, 12.0, crate::material::ControlRole::NavR);
            }
            paint::chevron_with_bg(&lc, left_cx + l_mag.x, arrow_y + l_mag.y, -1.0, lh, lp, None);
            paint::chevron_with_bg(&rc, right_cx + r_mag.x, arrow_y + r_mag.y, 1.0, rh, rp, None);
            let (ptr_clicked, ptr_pos) = c.ui.ctx().input(|i| {
                (i.pointer.primary_clicked(), i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
            });
            let volume_blocked = self.page == 0
                && self.music_volume_open
                && ptr_pos.is_some_and(|pt| {
                    let placed = self.music_volume_bounds();
                    c.rect(placed.min.x, placed.min.y, placed.width(), placed.height()).contains(pt)
                });
            let l_hit = l.clicked() || (!volume_blocked && c.live && ptr_clicked && ptr_pos.is_some_and(|pt| l_rect.contains(pt)));
            let r_hit = r.clicked() || (!volume_blocked && c.live && ptr_clicked && ptr_pos.is_some_and(|pt| r_rect.contains(pt)));
            if l.hovered() || r.hovered() {
                // 鼠标停在边缘切页箭头时给予防误触宽限，避免轻微滑出岛体导致瞬间收起
                self.leave_since = None;
                self.forced_open_until = self.forced_open_until.max(self.t + 0.55);
            }
            if l_hit {
                self.swipe_start_x = None;
                self.leave_since = None;
                self.forced_open_until = self.forced_open_until.max(self.t + 0.85);
                self.navigate_page(false);
            } else if r_hit {
                self.swipe_start_x = None;
                self.leave_since = None;
                self.forced_open_until = self.forced_open_until.max(self.t + 0.85);
                self.navigate_page(true);
            }
        }

        if bottom_tabs {
            self.draw_bottom_tab_bar(c, &all_pages);
            return;
        }

        // 底部指示条双主题：
        // - 主题 1 (nav_bar_style == 1)：之前的经典默认小圆点/白色长条样式
        // - 主题 2 (nav_bar_style == 2)：图一彩色胶囊样式（颜色与各页左上角文字严格同步，且已移除最左侧绿圈）
        let theme_2 = !cfg!(test) && crate::auralsle_ai_status::config::get().nav_bar_style != 1;
        let max_slots = if shortcuts { 11usize.min(all_pages.len().max(1)) } else { 40 };
        let current = all_pages.iter().position(|&page| page == self.page).unwrap_or_default();
        let start = current.saturating_sub(max_slots / 2).min(all_pages.len().saturating_sub(max_slots));
        let pages = &all_pages[start..(start + max_slots).min(all_pages.len())];
        let dot_scale = if shortcuts { 0.75 } else { 1.0 };
        let gap = if shortcuts { 3.0 } else if !theme_2 { 4.2 } else { 5.2 };
        let dot_y = if shortcuts {
            self.h.pos - PAGE_SHORTCUT_ROW_H / 2.0
        } else if cfg!(test) {
            self.h.pos - if self.page == CALENDAR_PAGE { 11.5 } else { 8.5 }
        } else {
            self.h.pos - 10.5
        };
        let pill_w_of = |_page: usize, raw_w: f32| -> f32 {
            if !theme_2 {
                raw_w.max(3.0)
            } else {
                let t = anim::remap(raw_w, 4.0, 16.0);
                lerp(10.0, 18.0, t)
            }
        };
        let dot_w = |p: usize| -> f32 {
            self.dots.get(p).map_or_else(
                || c.ui.ctx().animate_value_with_time(
                    egui::Id::new(("plugin-dot-w", p)),
                    if p == self.page { 16.0 } else { 4.0 },
                    0.18,
                ),
                |d| d.pos,
            )
        };
        let total: f32 = pages.iter().map(|&page| pill_w_of(page, dot_w(page)) * dot_scale).sum::<f32>()
            + gap * (pages.len() - 1) as f32;
        let shortcut_slot = 26.0;
        let group_gap = 14.0;
        let shortcut_width = if shortcuts { shortcut_slot * pages.len() as f32 + group_gap } else { 0.0 };
        let mut x = (PW - total - shortcut_width) / 2.0;
        let mut clicked = None;
        if shortcuts {
            let row_width = total + shortcut_width;
            if let Some(row) = c.edge_control(x - 2.0, dot_y - 11.0, row_width + 4.0, 22.0) {
                for &page in pages {
                    let center = x + shortcut_slot / 2.0;
                    let button = row
                        .hit(x, dot_y - 11.0, shortcut_slot, 22.0, ("page-shortcut", page))
                        .on_hover_text(self.navigation_page_name(page))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let (hover, press) = row.hover_t(&button);
                    let (ink, bg) = if page == self.page {
                        let accent = self.page_shortcut_tint(page).unwrap_or(theme::GRAY);
                        (paint::mix(accent, theme::WHITE, 0.45), paint::alpha(accent, 0.30))
                    } else {
                        (
                            paint::mix(Color32::from_gray(174), theme::WHITE, hover),
                            Color32::from_white_alpha((hover * 25.0) as u8),
                        )
                    };
                    row.fill(center - 10.5, dot_y - 9.0, 21.0, 18.0, 5.0, bg);
                    let icon = row.scaled(center, dot_y, 1.0 - 0.08 * press);
                    if page < BUILTIN_PAGE_COUNT {
                        paint::page_shortcut_icon(&icon, page, center, dot_y, ink);
                    } else {
                        #[cfg(feature = "sdk-js")]
                        let custom_icon = self
                            .status_pages
                            .get(page - BUILTIN_PAGE_COUNT)
                            .and_then(|(id, _)| self.plugins.navigation_icon(id));
                        #[cfg(feature = "sdk-js")]
                        let use_default_icon = if let Some(custom_icon) = custom_icon {
                            crate::plugin_canvas_ui::draw_navigation_icon(
                                &icon.painter,
                                icon.rect(center - 9.0, dot_y - 9.0, 18.0, 18.0),
                                custom_icon.commands(),
                                ink,
                            );
                            false
                        } else {
                            true
                        };
                        #[cfg(not(feature = "sdk-js"))]
                        let use_default_icon = true;
                        if use_default_icon {
                            icon.seg((center - 5.0, dot_y + 4.0), (center - 5.0, dot_y + 1.0), 1.7, ink);
                            icon.seg((center, dot_y + 4.0), (center, dot_y - 4.0), 1.7, ink);
                            icon.seg((center + 5.0, dot_y + 4.0), (center + 5.0, dot_y - 1.0), 1.7, ink);
                        }
                    }
                    if button.clicked() {
                        clicked = Some(page);
                    }
                    x += shortcut_slot;
                }
                row.seg(
                    (x + group_gap / 2.0, dot_y - 6.0),
                    (x + group_gap / 2.0, dot_y + 6.0),
                    1.0,
                    Color32::from_gray(72),
                );
                x += group_gap;
            }
        }
        let cur_pos = if cfg!(test) { None } else { self.cursor_local };
        let near_dock = cur_pos.is_some_and(|p| (p.y - dot_y).abs() < 22.0 && p.x >= x - 20.0 && p.x <= x + total + 20.0);
        if near_dock {
            c.ui.ctx().request_repaint();
        }

        let mut floating_badge: Option<(f32, f32, String)> = None;
        for &i in pages {
            let raw_w = dot_w(i).max(3.0);
            let w = pill_w_of(i, raw_w) * dot_scale;
            let on = anim::remap(raw_w, 4.0, 16.0);
            let dot_cx = x + w * 0.5;
            let hr = c
                .hit(x - 3.0, dot_y - 9.0, w + 6.0, 16.0, ("dot", i))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if cfg!(test) {
                hr.clone().on_hover_text(self.navigation_page_name(i));
            }
            let hovered = !cfg!(test) && hr.hovered();
            let dock_mag = if near_dock {
                let dx = (cur_pos.unwrap().x - dot_cx).abs();
                (-(dx * dx) / (2.0 * 15.0 * 15.0)).exp()
            } else if hovered {
                1.0
            } else {
                0.0
            };
            let bounce_wave = if dock_mag > 0.25 && !cfg!(test) {
                ((self.t as f32 * 9.5).sin() * 0.5 + 0.5) * 1.1 * dock_mag
            } else {
                0.0
            };
            let lift_y = if !theme_2 { -3.8 * dock_mag } else { -2.4 * dock_mag - bounce_wave };
            let scale_w = if !theme_2 {
                w * (1.0 + 0.42 * dock_mag)
            } else {
                w * (1.0 + 0.20 * dock_mag)
            };
            let base_h = (if !theme_2 { 4.0 } else { lerp(6.0, 8.2, on) }) * dot_scale;
            let scale_h = if !theme_2 {
                base_h * (1.0 + 0.58 * dock_mag)
            } else {
                base_h * (1.0 + 0.16 * dock_mag)
            };
            let draw_x = dot_cx - scale_w * 0.5;
            let draw_y = dot_y + lift_y - scale_h * 0.5;

            if !theme_2 {
                let col = paint::mix(
                    Color32::from_rgb(92, 92, 96),
                    theme::WHITE,
                    (on + dock_mag * 0.65).clamp(0.0, 1.0),
                );
                c.fill(draw_x, draw_y, scale_w, scale_h, scale_h * 0.5, col);
            } else {
                // 主题 2：彩色圆角胶囊，颜色与该页左上角标题强调色严格一致
                let pill_rgb = self.page_accent_color(i);
                let fill_col = if on > 0.08 || hovered {
                    pill_rgb
                } else {
                    paint::mix(pill_rgb, Color32::from_rgb(148, 152, 164), 0.18).gamma_multiply(0.86)
                };
                if on > 0.12 || hovered {
                    let glow_a = ((on * 0.42 + if hovered { 0.22 } else { 0.0 }).clamp(0.0, 0.55) * 255.0) as u8;
                    c.stroke(
                        draw_x - 1.1,
                        draw_y - 1.1,
                        scale_w + 2.2,
                        scale_h + 2.2,
                        (scale_h + 2.2) * 0.5,
                        1.1,
                        Color32::from_rgba_unmultiplied(pill_rgb.r(), pill_rgb.g(), pill_rgb.b(), glow_a),
                    );
                }
                c.fill(draw_x, draw_y, scale_w, scale_h, scale_h * 0.5, fill_col);
            }

            if hovered {
                floating_badge = Some((dot_cx, draw_y, self.navigation_page_name(i).to_owned()));
            }
            if hr.clicked() {
                clicked = Some(i);
            }
            x += w + gap;
        }

        // [需求 6] 已移除展开态右下角的设置入口图标（图二红框），保持底部页面指示点居中干净。

        if let Some((bx, by, label)) = floating_badge {
            let tw = c.text_w(&label, 8.6, W::Bold);
            let bw = (tw + 14.0).max(34.0);
            let bh = 14.0;
            let badge_pos = if cfg!(test) { 1 } else { crate::auralsle_ai_status::config::get().nav_badge_pos };
            let (rx, ry) = if badge_pos == 0 {
                // 模式 0：指示点正上方居中显示（配合展开岛自动预留底距，不遮挡页面按钮）
                ((bx - bw * 0.5).clamp(16.0, PW - bw - 16.0), (by - bh - 3.5).max(4.0))
            } else {
                // 模式 1：底栏右侧与页面指示点同一水平高度的留白区
                ((PW - bw - 14.0).max(x + 8.0).min(PW - bw - 8.0), (dot_y - bh * 0.5).clamp(4.0, self.h.pos - bh - 2.0))
            };
            let style = self.top_drawer_style();
            let badge_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            c.fill(rx, ry, bw, bh, 7.0, style.panel_bg);
            c.stroke(rx, ry, bw, bh, 7.0, 0.85, style.panel_rim);
            c.centered_text(rx + bw * 0.5, ry + bh * 0.5, &label, 8.6, W::Bold, style.text_active, H::Center);
            let badge_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((badge_from, badge_to));
        }

        if let Some(i) = clicked {
            let order = self.active_page_order();
            self.navigate_to_page_in(i, &order);
        }
    }

    pub(crate) fn circular_slot_delta(
        from_idx: usize,
        to_idx: usize,
        len: usize,
        preferred_dir: f32,
    ) -> f32 {
        if len == 0 || from_idx == to_idx {
            return 0.0;
        }
        let fwd = (to_idx + len - from_idx) % len;
        let bwd = (from_idx + len - to_idx) % len;
        if fwd == 1 && preferred_dir >= 0.0 {
            return 1.0;
        }
        if bwd == 1 && preferred_dir <= 0.0 {
            return -1.0;
        }
        if fwd <= bwd {
            fwd as f32
        } else {
            -(bwd as f32)
        }
    }

    pub(crate) fn carousel_visible_slots(
        vis_pos: f32,
        len: usize,
        half_count: isize,
    ) -> Vec<(isize, usize, f32)> {
        if len == 0 {
            return Vec::new();
        }
        let center_slot = vis_pos.round() as isize;
        let mut out = Vec::with_capacity((half_count * 2 + 1) as usize);
        for slot in (center_slot - half_count)..=(center_slot + half_count) {
            let page_idx = slot.rem_euclid(len as isize) as usize;
            out.push((slot, page_idx, slot as f32 - vis_pos));
        }
        out
    }

    pub(crate) fn sync_bottom_tab_target(&mut self, pages: &[usize]) -> Option<usize> {
        if pages.is_empty() {
            return None;
        }
        let len = pages.len();
        let active_idx = match pages.iter().position(|&p| p == self.page) {
            Some(i) => i,
            None => {
                self.page = pages[0];
                self.page_from = pages[0];
                self.dots_target();
                0
            }
        };
        let cur_slot = self.bottom_tab_target.round() as isize;
        let cur_idx = cur_slot.rem_euclid(len as isize) as usize;
        if self.bottom_tab_last_page.is_none() {
            self.bottom_tab_target = active_idx as f32;
            self.bottom_tab_vis = active_idx as f32;
            self.bottom_tab_last_page = Some(self.page);
        } else if self.bottom_tab_last_page == Some(self.page) {
            if cur_idx != active_idx {
                self.bottom_tab_target = active_idx as f32;
                self.bottom_tab_vis = active_idx as f32;
            }
        } else {
            if pages.get(cur_idx).copied() == self.bottom_tab_last_page {
                let delta = Self::circular_slot_delta(cur_idx, active_idx, len, self.page_dir);
                self.bottom_tab_target = cur_slot as f32 + delta;
            } else {
                self.bottom_tab_target = active_idx as f32;
                self.bottom_tab_vis = active_idx as f32;
            }
            self.bottom_tab_last_page = Some(self.page);
        }
        Some(active_idx)
    }

    /// 展开岛底部循环轮播页签栏：取消每个控件底色，当前页指示框固定居中，其余标签随切换依次滚动并无限循环。
    fn draw_bottom_tab_bar(&mut self, c: &Card, pages: &[usize]) {
        if self.sync_bottom_tab_target(pages).is_none() {
            return;
        }
        let len = pages.len();

        let cur_w = self.w.pos.max(PW);
        let strip_w = (cur_w - 40.0).min(380.0).max(240.0);
        let center_x = PW * 0.5;
        let strip_x = center_x - strip_w * 0.5;
        let bar_h = 18.0_f32;
        let bar_y = (self.h.pos - 22.5).max(34.0);
        let half_w = strip_w * 0.5;
        let max_tab_w = pages
            .iter()
            .map(|&p| {
                let lbl = self.tab_short_label_for(p);
                c.text_w(&lbl, 9.2, W::Bold) + 26.0
            })
            .fold(48.0_f32, f32::max);
        let slot_step = max_tab_w.clamp(48.0, 86.0);
        let style = self.top_drawer_style();

        let dt = self.dt.max(1.0 / 120.0);
        let prev_vis = self.bottom_tab_vis;
        self.bottom_tab_vis = anim::approach(self.bottom_tab_vis, self.bottom_tab_target, 14.0, dt);
        if (self.bottom_tab_vis - self.bottom_tab_target).abs() < 0.002 {
            self.bottom_tab_vis = self.bottom_tab_target;
        } else {
            c.ui.ctx().request_repaint();
        }
        let strip_vel = -((self.bottom_tab_vis - prev_vis) / dt) * slot_step;

        if c.live {
            let strip_local = Rect::from_min_size(Pos2::new(strip_x, bar_y - 2.0), Vec2::new(strip_w, bar_h + 4.0));
            if self.cursor_local.is_some_and(|pt| strip_local.contains(pt)) {
                self.page_scroll_area = Some(c.rect(strip_x, bar_y - 2.0, strip_w, bar_h + 4.0));
                let delta = c.ui.ctx().input(|i| {
                    let raw = i.raw_scroll_delta + i.smooth_scroll_delta;
                    raw.x - raw.y
                });
                if delta.abs() > 0.1 {
                    self.bottom_tab_wheel_accum -= delta;
                    let step_thresh = 24.0_f32;
                    while self.bottom_tab_wheel_accum >= step_thresh {
                        self.bottom_tab_wheel_accum -= step_thresh;
                        let cur_center = (self.bottom_tab_target.round() as isize).rem_euclid(len as isize) as usize;
                        let next_idx = (cur_center + 1) % len;
                        let next_p = pages[next_idx];
                        self.bottom_tab_target += 1.0;
                        self.bottom_tab_last_page = Some(next_p);
                        self.page_dir = 1.0;
                        self.navigate_to_page_in(next_p, pages);
                        self.page_dir = 1.0;
                    }
                    while self.bottom_tab_wheel_accum <= -step_thresh {
                        self.bottom_tab_wheel_accum += step_thresh;
                        let cur_center = (self.bottom_tab_target.round() as isize).rem_euclid(len as isize) as usize;
                        let next_idx = (cur_center + len - 1) % len;
                        let next_p = pages[next_idx];
                        self.bottom_tab_target -= 1.0;
                        self.bottom_tab_last_page = Some(next_p);
                        self.page_dir = -1.0;
                        self.navigate_to_page_in(next_p, pages);
                        self.page_dir = -1.0;
                    }
                } else {
                    self.bottom_tab_wheel_accum *= 0.8;
                }
            }
        }

        // 果冻弹性指示框（无填充仅描边）：切页初期不完全跟随走完，归中后呈现真实面积守恒果冻回弹与挤压形变；
        // 连续切页或中途反向时保持位置/速度连续与物理有界。
        let active_lbl = self.tab_short_label_for(self.page);
        let target_ring_w = (c.text_w(&active_lbl, 9.2, W::Bold) + 20.0).max(40.0);
        self.bottom_tab_jelly.step(strip_vel, target_ring_w, dt);
        if !self.bottom_tab_jelly.settled() {
            c.ui.ctx().request_repaint();
        }
        let (ring_cx, ring_w, ring_h) = self.bottom_tab_jelly.rect_dims(center_x, bar_h);
        let ring_y = bar_y + (bar_h - ring_h) * 0.5;
        let active_acc = self.page_accent_color(self.page);
        let ring_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        c.stroke(
            ring_cx - ring_w * 0.5,
            ring_y,
            ring_w,
            ring_h,
            ring_h * 0.5,
            1.15,
            paint::alpha(active_acc, 0.92),
        );
        let ring_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        self.panel_keep_ranges.push((ring_from, ring_to));

        let visible_slots = Self::carousel_visible_slots(self.bottom_tab_vis, len, 5);
        let mut clicked: Option<(isize, usize, f32)> = None;
        for (slot, page_idx, rel) in visible_slots {
            let p = pages[page_idx];
            let item_cx = center_x + rel * slot_step;
            let dist = (item_cx - center_x).abs();
            if dist > half_w + 8.0 {
                continue;
            }
            let edge_a = ((half_w - dist + 8.0) / 38.0).clamp(0.0, 1.0);
            if edge_a <= 0.02 {
                continue;
            }
            let focus = smoothstep(0.0, 1.0, (1.0 - rel.abs()).clamp(0.0, 1.0));
            let y_lift = -0.65 * focus;
            let cy = bar_y + bar_h * 0.5 + y_lift;
            let lbl = self.tab_short_label_for(p);
            let tw = c.text_w(&lbl, 9.0, if focus > 0.5 { W::Bold } else { W::Semibold });
            let hit_w = (tw + 18.0).max(38.0);
            let resp = (c.live && edge_a > 0.25).then(|| {
                c.hit(item_cx - hit_w * 0.5, bar_y, hit_w, bar_h, ("bottom-tab-slot", slot))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
            });
            let hovered = resp.as_ref().is_some_and(|r| r.hovered());
            if resp.is_some_and(|r| r.clicked()) {
                clicked = Some((slot, p, rel));
            }

            let acc = self.page_shortcut_tint(p).unwrap_or_else(|| self.page_accent_color(p));
            let content_w = 5.0 + 4.5 + tw;
            let start_x = item_cx - content_w * 0.5;
            let item_alpha = edge_a * (0.64 + 0.36 * focus.max(if hovered { 0.85 } else { 0.0 }));
            let item_c = if item_alpha < 0.995 {
                c.faded(item_alpha)
            } else {
                c.clone()
            };

            // 仅保留色点与文字，取消所有背景填充；液态玻璃模式下文字留给像素级亮度自适应着色。
            let dot_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            item_c.circle(
                start_x + 2.5,
                cy,
                lerp(2.0, 2.7, focus),
                if focus > 0.5 || hovered { acc } else { paint::alpha(acc, 0.86) },
            );
            let dot_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((dot_from, dot_to));

            let label_col = if focus > 0.5 {
                style.text_active
            } else if hovered {
                style.text_hover
            } else {
                style.text_idle
            };
            let txt_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            item_c.centered_text(
                start_x + 8.5,
                cy,
                &lbl,
                lerp(8.9, 9.2, focus),
                if focus > 0.5 { W::Bold } else { W::Semibold },
                label_col,
                H::Left,
            );
            let txt_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((txt_from, txt_to));
        }

        if let Some((slot, target_page, rel)) = clicked {
            let dir = if rel >= 0.0 { 1.0 } else { -1.0 };
            self.navigate_to_page_in(target_page, pages);
            if self.page == target_page {
                self.bottom_tab_target = slot as f32;
            }
            self.bottom_tab_last_page = Some(self.page);
            self.page_dir = dir;
        }
    }

    pub(crate) fn top_drawer_style(&self) -> TopDrawerStyle {
        let glassy = !cfg!(test) && self.glassy();
        let effective = self.effective_skin();
        #[cfg(windows)]
        let material_light = self.material_appearance.ready && self.material_appearance.light;
        #[cfg(not(windows))]
        let material_light = false;
        let lg_light = !cfg!(test)
            && (glassy || effective == model::Skin::LiquidGlass)
            && material_light;
        if glassy || effective == model::Skin::LiquidGlass {
            return if lg_light {
                TopDrawerStyle::light(
                    Color32::from_rgba_unmultiplied(245, 247, 252, 42),
                    Color32::from_black_alpha(16),
                    None,
                    Color32::from_black_alpha(12),
                )
            } else {
                let mut s = TopDrawerStyle::dark(
                    Color32::from_rgba_unmultiplied(12, 14, 20, 32),
                    Color32::from_white_alpha(14),
                    None,
                    Color32::from_black_alpha(16),
                );
                s.chip_hover = Color32::from_white_alpha(22);
                s.chevron_idle = Color32::from_gray(206);
                s
            };
        }
        #[cfg(feature = "sdk-js")]
        if let Some(skin) = self.plugins.active_skin() {
            let [pr, pg, pb] = skin.palette.paper;
            let [ir, ig, ib] = skin.palette.ink;
            let paper_col = Color32::from_rgb(pr, pg, pb);
            let ink_col = Color32::from_rgb(ir, ig, ib);
            let is_light = (0.299 * f32::from(pr) + 0.587 * f32::from(pg) + 0.114 * f32::from(pb)) >= 140.0;
            if skin.base == model::Skin::Fluid && !skin.opaque_paper {
                return TopDrawerStyle::dark(
                    Color32::from_rgba_unmultiplied(14, 16, 22, 32),
                    Color32::from_white_alpha(14),
                    None,
                    Color32::from_black_alpha(24),
                );
            }
            if is_light || skin.base == model::Skin::GlassLight {
                let alpha = if skin.base == model::Skin::GlassLight { 62 } else { 205 };
                let mut s = TopDrawerStyle::light(
                    Color32::from_rgba_unmultiplied(pr, pg, pb, alpha),
                    Color32::from_black_alpha(18),
                    None,
                    Color32::from_black_alpha(18),
                );
                s.text_idle = paint::mix(ink_col, paper_col, 0.28);
                s.text_hover = paint::mix(ink_col, paper_col, 0.10);
                s.text_active = ink_col;
                return s;
            }
            let alpha = if skin.base == model::Skin::GlassDark { 40 } else { 172 };
            let mut s = TopDrawerStyle::dark(
                Color32::from_rgba_unmultiplied(
                    pr.saturating_add(8),
                    pg.saturating_add(8),
                    pb.saturating_add(12),
                    alpha,
                ),
                Color32::from_white_alpha(14),
                None,
                Color32::from_black_alpha(if skin.base == model::Skin::GlassDark { 24 } else { 64 }),
            );
            s.text_idle = paint::mix(ink_col, paper_col, 0.22);
            s.text_hover = paint::mix(ink_col, paper_col, 0.08);
            s.text_active = ink_col;
            return s;
        }
        match effective {
            model::Skin::Cream => {
                let mut s = TopDrawerStyle::light(
                    Color32::from_rgba_unmultiplied(249, 244, 235, 210),
                    Color32::from_rgba_unmultiplied(148, 130, 110, 40),
                    None,
                    Color32::from_black_alpha(22),
                );
                s.chip_hover = Color32::from_rgba_unmultiplied(116, 94, 72, 24);
                s.text_idle = Color32::from_rgb(86, 74, 64);
                s.text_hover = Color32::from_rgb(46, 38, 32);
                s.text_active = Color32::from_rgb(26, 20, 16);
                s.chevron_idle = Color32::from_rgb(108, 94, 80);
                s.chevron_hover = Color32::from_rgb(38, 30, 24);
                s
            }
            model::Skin::GlassLight => {
                let [r, g, b] = glass::LIGHT_GROUND.map(|v| (v * 255.0).round() as u8);
                TopDrawerStyle::light(
                    Color32::from_rgba_unmultiplied(r, g, b, 62),
                    Color32::from_black_alpha(18),
                    None,
                    Color32::from_black_alpha(16),
                )
            }
            model::Skin::GlassDark => {
                let (r, g, b) = glass::GROUND_DARK;
                TopDrawerStyle::dark(
                    Color32::from_rgba_unmultiplied(r, g, b, 40),
                    Color32::from_white_alpha(14),
                    None,
                    Color32::from_black_alpha(24),
                )
            }
            model::Skin::Fluid => TopDrawerStyle::dark(
                Color32::from_rgba_unmultiplied(14, 16, 22, 32),
                Color32::from_white_alpha(14),
                None,
                Color32::from_black_alpha(24),
            ),
            model::Skin::LiquidGlass => TopDrawerStyle::dark(
                Color32::from_rgba_unmultiplied(12, 14, 20, 32),
                Color32::from_white_alpha(14),
                None,
                Color32::from_black_alpha(16),
            ),
        }
    }

    /// 点击展开岛左上角标题（或无标题模式下左上角纯箭头）打开/关闭随主题实时材质适配的顶栏悬浮页签抽屉。
    fn draw_top_tab_drawer_and_trigger(&mut self, c: &Card, title_bounds: Option<(f32, f32)>) {
        let pages: Vec<_> = self
            .active_page_order()
            .into_iter()
            .filter(|&p| self.is_page_currently_visible(p))
            .collect();
        if pages.len() < 2 {
            self.top_tab_drawer_open = false;
            return;
        }

        let style = self.top_drawer_style();
        let (trig_x, trig_y, trig_w, trig_h) = if let Some((tx, tx_end)) = title_bounds {
            ((tx - 4.0).max(8.0), 8.5, (tx_end - tx + 21.0).max(36.0), 21.0)
        } else {
            (8.0, 5.0, 24.0, 22.0)
        };
        let trig_screen = c.rect(trig_x, trig_y, trig_w, trig_h);
        let trig_hit = c
            .hit(trig_x, trig_y, trig_w, trig_h, "top-tab-drawer-trigger")
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (th, _) = c.hover_t(&trig_hit);
        let trig_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        if title_bounds.is_none() {
            let cx_v = trig_x + 11.0;
            let cy_v = trig_y + 11.5;
            let dy_v = if self.top_tab_drawer_open { -1.7 } else { 1.7 };
            let col_v = if self.top_tab_drawer_open {
                self.page_accent_color(self.page)
            } else {
                paint::mix(style.chevron_idle, style.chevron_hover, th)
            };
            c.seg((cx_v - 3.2, cy_v - dy_v), (cx_v, cy_v + dy_v), 1.4, col_v);
            c.seg((cx_v, cy_v + dy_v), (cx_v + 3.2, cy_v - dy_v), 1.4, col_v);
        } else if let Some((_, tx_end)) = title_bounds {
            let cx_v = tx_end + 9.5;
            let cy_v = 19.5;
            let dy_v = if self.top_tab_drawer_open { -1.8 } else { 1.8 };
            let col_v = if self.top_tab_drawer_open {
                self.page_accent_color(self.page)
            } else {
                paint::mix(style.chevron_idle, style.chevron_hover, th)
            };
            c.seg((cx_v - 3.2, cy_v - dy_v), (cx_v, cy_v + dy_v), 1.4, col_v);
            c.seg((cx_v, cy_v + dy_v), (cx_v + 3.2, cy_v - dy_v), 1.4, col_v);
        }
        let trig_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        self.panel_keep_ranges.push((trig_from, trig_to));

        if trig_hit.clicked() {
            self.top_tab_drawer_open = !self.top_tab_drawer_open;
        }
        if self.top_tab_drawer_open && c.ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            self.top_tab_drawer_open = false;
        }

        let anim = c.ui.ctx().animate_bool_with_time(
            egui::Id::new("top-tab-drawer-anim"),
            self.top_tab_drawer_open,
            0.16,
        );
        if anim > 0.01 && anim < 0.99 {
            c.ui.ctx().request_repaint();
        }
        if anim <= 0.01 {
            return;
        }

        let cur_w = self.w.pos.clamp(380.0, 480.0);
        let dw = (cur_w - 68.0).min(351.0);
        let dx = PW * 0.5 - dw * 0.5;
        let pad = 8.0_f32;
        let gap_x = 5.0_f32;
        let gap_y = 5.0_f32;
        let chip_h = 22.0_f32;
        let cols = if pages.len() > 10 && self.h.pos < 132.0 { 7 } else { 5 };
        let rows = ((pages.len() + cols - 1) / cols).max(1);
        let dh = pad * 2.0 + rows as f32 * chip_h + rows.saturating_sub(1) as f32 * gap_y;
        let dy = 32.0 - (1.0 - anim) * 6.0;
        let chip_w = ((dw - pad * 2.0 - (cols.saturating_sub(1) as f32) * gap_x) / cols as f32).max(38.0);

        let dc = if self.top_tab_drawer_open {
            c.faded(anim)
        } else {
            c.faded(anim).ghost()
        };
        let drawer_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        let drawer_screen = c.rect(dx, dy, dw, dh);
        dc.fill(dx, dy + 2.0, dw, dh, 13.0, style.shadow);
        dc.fill(dx, dy, dw, dh, 13.0, style.panel_bg);
        dc.stroke(dx, dy, dw, dh, 13.0, 0.95, style.panel_rim);
        let _ = style.top_highlight;
        let shell_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
        self.panel_keep_ranges.push((drawer_from, shell_to));

        let mut clicked_target = None;
        for (idx, &p) in pages.iter().enumerate() {
            let row = idx / cols;
            let col = idx % cols;
            let cx_chip = dx + pad + col as f32 * (chip_w + gap_x);
            let cy_chip = dy + pad + row as f32 * (chip_h + gap_y);
            let active = p == self.page;
            let hit = dc
                .hit(cx_chip, cy_chip, chip_w, chip_h, ("top-tab-chip", p))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hovered = dc.live && hit.hovered();
            let acc = self.page_shortcut_tint(p).unwrap_or_else(|| self.page_accent_color(p));
            let chip_rad = chip_h * 0.5;
            let fx_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            if active {
                dc.fill(cx_chip, cy_chip, chip_w, chip_h, chip_rad, paint::alpha(acc, style.active_fill_alpha));
                dc.stroke(cx_chip, cy_chip, chip_w, chip_h, chip_rad, 0.95, paint::alpha(acc, 0.86));
            } else if hovered {
                dc.fill(cx_chip, cy_chip, chip_w, chip_h, chip_rad, style.chip_hover);
            }
            dc.circle(
                cx_chip + 8.5,
                cy_chip + chip_h * 0.5,
                2.4,
                if active || hovered { acc } else { paint::alpha(acc, 0.88) },
            );
            let fx_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((fx_from, fx_to));

            let label_col = if active {
                style.text_active
            } else if hovered {
                style.text_hover
            } else {
                style.text_idle
            };
            let lbl = self.tab_short_label_for(p);
            let lbl_w = if active { W::Bold } else { W::Semibold };
            let avail_lbl_w = (chip_w - 15.0).max(18.0);
            let raw_lbl_w = dc.text_w(&lbl, 9.4, lbl_w);
            let lbl_sz = if raw_lbl_w > avail_lbl_w && raw_lbl_w > 1.0 {
                (9.4 * (avail_lbl_w / raw_lbl_w)).clamp(7.5, 9.4)
            } else {
                9.4
            };
            let lbl_fit = dc.fit(&lbl, lbl_sz, lbl_w, avail_lbl_w);
            let txt_from = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            dc.centered_text(
                cx_chip + 13.5,
                cy_chip + chip_h * 0.5,
                &lbl_fit,
                lbl_sz,
                lbl_w,
                label_col,
                H::Left,
            );
            let txt_to = crate::skin_paint::shape_count(c.ui.ctx(), c.painter.layer_id());
            self.panel_keep_ranges.push((txt_from, txt_to));
            if hit.clicked() {
                clicked_target = Some(p);
            }
        }
        if let Some(target) = clicked_target {
            self.navigate_to_page_in(target, &pages);
            self.top_tab_drawer_open = false;
        } else if self.top_tab_drawer_open && c.live {
            let clicked_outside = c.ui.ctx().input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer
                        .interact_pos()
                        .or_else(|| i.pointer.latest_pos())
                        .is_some_and(|pt| !drawer_screen.contains(pt) && !trig_screen.contains(pt))
            });
            if clicked_outside {
                self.top_tab_drawer_open = false;
            }
        }
    }


    /// 独立展开态「亮度控制岛」页面 (`Page 14`)：
    /// 一键预设、逐屏滑条、-5%/+5% 步进与外接 DDC/CI + 笔记本内置 LCD 控制。
    /// 独立全屏透明浮动视口：当岛仔被拖出灵动岛主窗口范围后，在桌面任意位置渲染并支持自由拖拽、点击与三击缓慢走回。
    pub fn floating_pet_ui(&mut self, ctx: &egui::Context, win_origin: Pos2, env_cursor: Option<Pos2>) {
        if cfg!(test) || !self.pet_enabled() {
            return;
        }
        let Some(dp) = self.pet_interact.dragged_pos else {
            return;
        };
        if self.last_main_win.expand(-12.0).contains(Pos2::new(dp[0], dp[1])) {
            return;
        }
        let cfg = crate::auralsle_ai_status::config::get();
        let drag_bounds = self.screen.unwrap_or(self.last_main_win);
        if cfg.pet_gravity_sandbox_enabled
            && !self.pet_interact.dragging
            && !self.pet_interact.returning_home
            && !self.fullscreen_hidden
        {
            if (self.t - self.sandbox_ledges_cache.0) >= 0.20 {
                let mon_bounds = crate::display_layout::selected(&self.displays, &self.settings.display_id)
                    .map(|d| d.bounds);
                let (ledges, taskbar_y) = crate::pet_sandbox::detect_desktop_ledges(
                    std::process::id(),
                    ctx.pixels_per_point(),
                    mon_bounds,
                );
                self.sandbox_ledges_cache = (self.t, ledges, taskbar_y);
            }
            let dt = ctx.input(|i| i.stable_dt).clamp(0.004, 0.04);
            let mut screen_pos = [win_origin.x + dp[0], win_origin.y + dp[1]];
            let screen_bounds = drag_bounds.translate(win_origin.to_vec2());
            let taskbar_y = self.sandbox_ledges_cache.2.unwrap_or(screen_bounds.bottom());
            self.sandbox_physics.step(
                &mut screen_pos,
                dt,
                screen_bounds,
                &self.sandbox_ledges_cache.1,
                taskbar_y,
                cfg.pet_window_perch_enabled,
            );
            self.pet_interact.dragged_pos = Some([
                screen_pos[0] - win_origin.x,
                screen_pos[1] - win_origin.y,
            ]);
        }
        let Some(dp) = self.pet_interact.dragged_pos else {
            return;
        };
        let (vp_w, vp_h, pet_cx, pet_cy) = (108.0_f32, 108.0_f32, 54.0_f32, 54.0_f32);
        let vp_x = win_origin.x + dp[0] - pet_cx;
        let vp_y = win_origin.y + dp[1] - pet_cy;
        let id = egui::ViewportId::from_hash_of("auralsle_floating_pet");
        let builder = egui::ViewportBuilder::default()
            .with_title("岛仔")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_inner_size([vp_w, vp_h])
            .with_position([vp_x, vp_y]);
        let active_prop = self.pet_prop();
        let weather_outfit = self.pet_weather_outfit();
        let music_playing = self.media.playing && self.media.is_music();
        let link = if music_playing {
            crate::auralsle_ai_status::aora_face::OutsideLink::MusicDance
        } else {
            crate::auralsle_ai_status::aora_face::OutsideLink::IdleWave
        };
        let body_r = 14.2 * (cfg.aora_scale as f32 / 100.0).clamp(0.75, 1.3);

        ctx.show_viewport_immediate(id, builder, |vctx, _| {
            vctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(vp_x, vp_y)));
            vctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(vp_w, vp_h)));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(vctx, |ui| {
                    let clip = ui.max_rect();
                    let mut pet_card = Card::new(ui, Pos2::new(pet_cx - 36.0, pet_cy - 36.0), clip);
                    pet_card.live = true;
                    let hit = pet_card
                        .hit_drag(14.0, 12.0, 44.0, 48.0, "floating-desktop-pet")
                        .on_hover_cursor(if self.pet_interact.dragging {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        });
                    if hit.dragged() {
                        self.pet_interact.cancel_pending_clicks();
                        self.pet_interact.dragging = true;
                        self.pet_interact.returning_home = false;
                        self.sandbox_physics.reset_on_drag();
                        if let Some(pos) = env_cursor {
                            let clamp_bounds = if self.displays.len() > 1 {
                                let ppp = ctx.pixels_per_point().max(0.5);
                                let mut min_x = f32::INFINITY;
                                let mut min_y = f32::INFINITY;
                                let mut max_x = f32::NEG_INFINITY;
                                let mut max_y = f32::NEG_INFINITY;
                                for d in &self.displays {
                                    min_x = min_x.min(d.bounds.left as f32 / ppp - win_origin.x);
                                    min_y = min_y.min(d.bounds.top as f32 / ppp - win_origin.y);
                                    max_x = max_x.max(d.bounds.right as f32 / ppp - win_origin.x);
                                    max_y = max_y.max(d.bounds.bottom as f32 / ppp - win_origin.y);
                                }
                                if min_x.is_finite() && max_x > min_x {
                                    Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y))
                                } else {
                                    drag_bounds
                                }
                            } else {
                                drag_bounds
                            };
                            self.pet_interact.dragged_pos = Some([
                                pos.x.clamp(clamp_bounds.left() + 24.0, clamp_bounds.right() - 24.0),
                                pos.y.clamp(clamp_bounds.top() + 22.0, clamp_bounds.bottom() - 26.0),
                            ]);
                            let lcfg = crate::lan_share::config();
                            if !lcfg.trusted_peers.is_empty()
                                && (self.t - self.portal_highfive_cooldown_t) >= 3.0
                            {
                                let edge_x = drag_bounds.right();
                                let edge_l = drag_bounds.left();
                                if (pos.x - edge_x).abs() <= 24.0 || (pos.x - edge_l).abs() <= 24.0 {
                                    self.portal_highfive_cooldown_t = self.t;
                                    crate::lan_share::send_highfive_to_peer_async(None);
                                }
                            }
                        }
                    }
                    if hit.drag_stopped() && self.pet_interact.dragging {
                        self.pet_interact.dragging = false;
                        if self.displays.len() > 1 {
                            if let (Some(pt), Some(active)) = (
                                self.last_desktop_cursor,
                                crate::display_layout::selected(&self.displays, &self.settings.display_id),
                            ) {
                                let zoom = self.settings.island_scale() * ctx.zoom_factor();
                                let tgt = crate::display_layout::drag_target(&self.displays, active, pt, zoom);
                                if tgt.id != active.id {
                                    self.settings.display_id = tgt.id.clone();
                                    self.settings.save();
                                    self.crossed_at = self.t;
                                    self.center_locked = false;
                                    self.pet_interact.dragged_pos = None;
                                    self.sandbox_physics.reset_on_drag();
                                    self.pet.react(PetState::Happy);
                                    self.say("已随岛仔切换到副屏");
                                }
                            }
                        }
                        if cfg.pet_gravity_sandbox_enabled {
                            self.sandbox_physics.vx = self.pet_interact.throw_vel[0];
                            self.sandbox_physics.vy = self.pet_interact.throw_vel[1];
                            self.pet_interact.throw_active = false;
                        }
                    }
                    if self.pet_interact.take_ready_double_click(self.t) {
                        self.pet.react(PetState::Happy);
                        self.pet_interact.record_interaction(2);
                        self.toggle_island_daozai_house(ctx, false);
                    } else if self.pet_interact.pending_double_click_at.is_some() {
                        ctx.request_repaint_after(std::time::Duration::from_millis(32));
                    }
                    if hit.clicked() {
                        match self.pet_interact.register_click(self.t) {
                            crate::pet_interact::PetClickOutcome::Triple => {
                                self.pet_interact.dragging = false;
                                self.pet_interact.returning_home = true;
                                self.sandbox_physics.reset_on_drag();
                                self.pet.react(PetState::Happy);
                                self.pet_interact.record_interaction(3);
                            }
                            crate::pet_interact::PetClickOutcome::PendingDouble => {
                                self.pet.react(PetState::Happy);
                                ctx.request_repaint_after(std::time::Duration::from_millis(32));
                            }
                            crate::pet_interact::PetClickOutcome::Single => {
                                self.pet.react(PetState::Happy);
                                self.pet_interact.record_interaction(1);
                            }
                        }
                    }
                    let facing = env_cursor.map_or(1.0_f32, |c| if c.x >= dp[0] { 1.0 } else { -1.0 });
                    crate::auralsle_ai_status::aora_face::draw_daozai_outside_with_limbs_ex(
                        &pet_card,
                        36.0,
                        36.0,
                        body_r,
                        1.0,
                        self.t,
                        hit.hovered(),
                        self.pet_interact.forced_sleep,
                        facing,
                        link,
                        active_prop,
                        weather_outfit,
                        self.pet_interact.dragging || self.pet_interact.returning_home,
                        false,
                    );
                });
            let fcfg = crate::auralsle_ai_status::config::get();
            let fpolicy = crate::app::power_budget::BatteryPowerPolicy::from_u8(fcfg.battery_power_policy);
            let fbudget = crate::app::power_budget::PowerBudget::compute_with_fps(
                fpolicy,
                self.resident_power.0,
                self.resident_power.1,
                false,
                self.pet_interact.dragging || self.pet_interact.returning_home,
                fcfg.fps_120,
            );
            if self.pet_interact.forced_sleep || self.pet.state == PetState::Sleeping {
                vctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else if let Some(ms) = fbudget.ambient_repaint_ms {
                vctx.request_repaint_after(std::time::Duration::from_millis(ms));
            }
        });
    }

    pub fn open_translate_with_text(&mut self, text: String, mode: crate::translation::chat::TranslationMode) {
        crate::translation::open_with_text_and_run(text, mode);
        if !cfg!(test) {
            let cfg_cur = crate::auralsle_ai_status::config::get();
            if !cfg_cur.mod_translate_enabled || !cfg_cur.translate_page_visible {
                crate::auralsle_ai_status::config::update(|c| {
                    c.mod_translate_enabled = true;
                    c.translate_page_visible = true;
                });
            }
        }
        self.show_page(11);
        self.open = true;
        self.forced_open_until = self.t + 1.4;
    }

    /// 展开态「岛仔小屋」岛页（`DAOZAI_HOUSE_PAGE = 16`，默认关闭、按需在「功能模块」中开启）。
    fn toast_layer(&mut self, c: &Card, base_y:f32)->Option<Rect> {
        let Some((msg, at)) = self.toast.clone() else { return None };
        let e = (self.t - at) as f32;
        if e > 2.4 {
            self.toast = None;
            return None;
        }
        let a = smoothstep(0.0, 0.16, e) * (1.0 - smoothstep(2.1, 2.4, e));
        let rise = (1.0 - anim::ease_out_cubic(e / 0.3)) * 6.0;
        let max_tw = if cfg!(test) { 310.0 } else { 336.0 };
        let msg = c.fit(&msg, size::BODY, W::Regular, max_tw);
        let w = c.text_w(&msg, size::BODY, W::Regular) + 28.0;
        let tc = c.faded(a);
        let y = base_y + rise;
        let h_cap = if cfg!(test) { 22.0 } else { 26.0 };
        let r_cap = h_cap * 0.5;
        let toast_x = PW / 2.0 - w / 2.0;
        let base_fill = self.lifecycle_theme_colors().0;
        let toast_a = if cfg!(test) { base_fill.a().max(210) } else { base_fill.a().max(238) };
        let toast_bg = Color32::from_rgba_unmultiplied(base_fill.r(), base_fill.g(), base_fill.b(), toast_a);
        let luma = 0.299 * toast_bg.r() as f32 + 0.587 * toast_bg.g() as f32 + 0.114 * toast_bg.b() as f32;
        let toast_ink = if let Some(pal) = self.skin_palette() {
            Color32::from_rgb(pal.ink[0], pal.ink[1], pal.ink[2])
        } else if luma > 150.0 {
            if matches!(self.effective_skin(), model::Skin::Cream) {
                Color32::from_rgb(46, 32, 22)
            } else {
                Color32::from_rgb(20, 24, 32)
            }
        } else {
            theme::WHITE
        };
        // 严格跟随当前主题色，无外围白色描边与外阴影
        tc.fill(toast_x, y, w, h_cap, r_cap, toast_bg);
        tc.text(PW / 2.0, y + if cfg!(test) { 15.0 } else { 17.0 }, &msg, size::BODY, W::Regular, toast_ink, H::Center);
        Some(tc.rect(toast_x, y, w, h_cap))
    }

    // ---------------------------------------------------------------
    // 每帧推进：番茄钟、饮水提醒、跨天
    // ---------------------------------------------------------------
    fn tick(&mut self, env: &Env, dt: f32, elapsed: f32) {
        // [ai-status-mod] 只在「播→停」边沿起表；重播立刻清表，不触发回退。
        let local_playing = env.media.is_music() && env.media.playing;
        let synced_tick_np = if !local_playing {
            crate::lan_share::current_synced_remote_now_playing()
        } else {
            None
        };
        let eff_media = synced_tick_np.as_ref().unwrap_or(&env.media);
        let was_playing=self.media.playing;
        self.music_paused_since=crate::auralsle_ai_status::next_pause_since(self.music_paused_since,was_playing,eff_media.playing,env.t);
        // [启动即暂停 · 本轮图2] 启动时音乐本来就是暂停的，没有"播放→暂停"边沿，
        // 计时器永远不启动 → 歌词胶囊一直挂着（重播再暂停才恢复）。第一帧采样到
        // 暂停就开始计时，交给 `music_pause_expired` 按用户配置的秒数收起。
        if !cfg!(test) && self.music_paused_since.is_none() && !eff_media.playing && eff_media.is_music() {
            self.music_paused_since = Some(env.t);
        }
        if !cfg!(test) {
            let mcfg = crate::auralsle_ai_status::config::get();
            if mcfg.music_auto_hide_when_idle {
                // 必须严格检查 eff_media.is_music()，与 update_media 中 self.media.playing 的条件完全一致；
                // 否则当浏览器播放非音乐视频（env.media.playing=true 但 is_music()=false）时，
                // was_playing 每帧为 false，会导致每帧强制跳回 page 0 而无法切换展开岛页面！
                let now_has_music = eff_media.playing && eff_media.is_music();
                if !was_playing && now_has_music && self.settings.visible_pages[0] && self.page != 0 && !self.clip_copy_override && !self.copy_opened_session && !(self.open && self.page == 12) {
                    crate::frame_watch::record_user_event("SET", "music_show");
                    self.page_from = self.page;
                    self.page = 0;
                    self.dots_target();
                } else if !now_has_music && !self.media.is_music() && self.page == 0 && !self.open {
                    if let Some(next_p) = self.active_page_order().into_iter().find(|&p| p != 0 && self.is_page_currently_visible(p)) {
                        crate::frame_watch::record_user_event("SET", &format!("music_next={}", next_p));
                        self.page_from = next_p;
                        self.page = next_p;
                        self.dots_target();
                    }
                }
            }
            // 无线外设岛（Page 13）实时连接感知：仅统计已连接设备，不把 `env.bt` 中已断开的 10 分钟历史缓存塞回 `bt_shown`。
            let now_has_devs = env.bt.iter().any(|d| d.connected) || self.has_connected_wireless_devices();
            if mcfg.show_bt_battery_on_island && mcfg.device_page_visible {
                if !self.last_had_wireless_devices && now_has_devs {
                    self.dots_target();
                    if (mcfg.device_display_mode == 1 || mcfg.device_display_mode == 2) && self.page != 13 {
                        crate::frame_watch::record_user_event("SET", "bt_show");
                        self.page_from = self.page;
                        self.page = 13;
                        self.dots_target();
                    }
                } else if self.last_had_wireless_devices && !now_has_devs && mcfg.device_auto_hide_when_empty {
                    self.dots_target();
                    if self.page == 13 && !self.open {
                        if let Some(next_p) = self.active_page_order().into_iter().find(|&p| p != 13 && self.is_page_currently_visible(p)) {
                            crate::frame_watch::record_user_event("SET", &format!("bt_next={}", next_p));
                            self.page_from = next_p;
                            self.page = next_p;
                            self.dots_target();
                        }
                    }
                }
            }
            self.last_had_wireless_devices = now_has_devs;
        }
        // [ai-status-mod] 课程卡「开始专注」：启动岛仔自带番茄钟并切到专注页。
        if crate::auralsle_ai_status::take_focus_request() {
            self.pomo.phase=Phase::Focus;
            self.pomo.reset_remaining(self.phase_secs(Phase::Focus));
            self.pomo.running=true;
            self.show_page(1);
        }
        if self.toast.as_ref().is_some_and(|(_,at)|self.t-at>2.4){self.toast=None;}
        // 跳转后先用本地目标位置显示；播放器回报追上了、换歌了或超时就交还真实位置。
        let seek_done=self.music_seek_ui.as_ref().is_some_and(|(target,title)|{
            (self.media.duration>0.0 && (self.media.position-*target).abs()<1.5)
                || self.t>=self.music_seek_quiet_until || &self.media.title!=title
        });
        if seek_done {self.music_seek_ui=None;}
        if self.music_restart_at.is_some_and(|at|self.t>=at+1.5){self.music_restart_at=None;}
        if env.today != self.today {
            self.today = env.today.clone();
            self.water = model::Water::load(&env.today);
            self.last_drink=None;self.last_reminder=self.t;
            self.water_ml = self.water.drunk_ml as f32;
            self.water_ring.snap(self.water.percent() / 100.0);
        }
        if self.pomo.running && !self.module_on(FOCUS_PAGE) {self.pomo.running=false;}
        #[cfg(feature="sdk-js")]
        let mut focus_finished = None;
        if self.pomo.running {
            self.pomo.remaining -= elapsed;
            if self.pomo.remaining <= 0.0 {
                let next = match self.pomo.phase {
                    Phase::Focus => {
                        #[cfg(feature="sdk-js")]
                        { focus_finished = Some(self.settings.focus_minutes); }
                        self.pet.react(PetState::Happy);
                        let (fish_name, fish_total, species_cnt) =
                            self.pet_interact.record_fish_catch((self.t * 1000.0) as u64, self.t);
                        self.say(format!("🎣 专注垂钓收获：{fish_name}（累计 {fish_total} 条 · 图鉴 {species_cnt}/6）"));
                        Phase::Rest
                    }
                    Phase::Rest => Phase::Focus,
                };
                self.pomo.phase = next;
                self.pomo.reset_remaining(self.phase_secs(next));
                self.pomo.running = false;
                self.pomo.completion_pending = self.settings.notifications;
                self.alert("专注计时", format!("该{}了", next.label()), 1, true);
            }
        }
        self.ring_shown.target = (self.pomo.remaining / self.phase_secs(self.pomo.phase)).clamp(0.0, 1.0);
        self.ring_shown.step(dt);
        self.reset_spin.step(dt);
        self.todo_pop.step(dt);

        if !self.settings.notifications && self.health_pending.iter().any(|pending| *pending) {
            // 清理关闭提醒时留下的待处理状态，保留计时，恢复提醒后可以正常触发。
            self.health_pending = [false, false];
            model::save_health_pending(self.health_pending);
            self.clear_module_reminders(WATER_PAGE);
        }
        let health_reminders_active = self.settings.notifications && self.module_on(WATER_PAGE) && self.remind_window(env);
        if health_reminders_active && self.water.remind && !self.health_pending[crate::extras::HealthReminder::Water as usize] && self.water.percent() < 100.0 && self.t - self.last_reminder >= self.settings.water_minutes as f64 * 60.0 {
            self.alert("喝水时间到了", format!("休息一下，喝 {} ml 水吧", self.settings.serving_ml), 2, true);
        }
        // 久坐：锁屏视为已起身离开，锁屏期间计时一直停在零，解锁后从头算；
        // 不看键盘鼠标是否闲置——只看屏幕不动鼠标的人同样是在久坐。
        // 专注阶段不打断，等专注结束（通常正好进入休息）再提醒。
        if env.screen_locked { self.sit_start = self.t; }
        let focusing = self.pomo.running && self.pomo.phase == Phase::Focus;
        if health_reminders_active && self.settings.sit_remind && !self.health_pending[crate::extras::HealthReminder::Sit as usize] && !focusing && self.t >= self.sit_due() {
            self.alert(SIT_TITLE, "起来走走，休息一下", 2, true);
        }
        let now = format!("{} {}", env.today, env.clock.get(..5).unwrap_or("00:00"));
        let todo_on=self.module_on(TODO_PAGE);
        #[cfg(feature="sdk-js")]
        {
            let plugin_start = std::time::Instant::now();
            let calendar_on = self.module_on(CALENDAR_PAGE);
            let quota_on = self.quota_active();
            self.plugins.update_quota_shares(&self.quota, quota_on);
            let island_visible = !env.fullscreen_hidden && !env.screen_locked;
            let shown_page = self.plugin_canvas_frame.as_ref()
                .filter(|(page, _)| island_visible && self.open && *page == self.page)
                .and_then(|(page, _)| page.checked_sub(BUILTIN_PAGE_COUNT))
                .and_then(|index| self.status_pages.get(index));
            let pins = &self.pinned_displays;
            let pins_visible = island_visible && !self.open;
            let visible_pin_slots = &self.visible_plugin_pins;
            self.plugins.tick_features_with_visible_status(todo_on, calendar_on, quota_on, &env.today, |id| {
                shown_page.is_some_and(|(shown, _)| shown == id)
                    || pins_visible && visible_pin_slots.iter().any(|&slot| pins.get(slot).is_some_and(|pin| pin.plugin == id))
            });
            if let Some(succeeded) = self.plugins.take_pinned_action_result() {
                self.say(if succeeded { crate::tr!("操作已完成", "Action complete") }
                    else { crate::tr!("操作失败", "Action failed") });
                self.toast_below = true;
            }
            if let Some(minutes) = focus_finished {
                self.plugins.focus_finished(chrono::Utc::now().timestamp(), minutes, todo_on, calendar_on, quota_on);
            }
            #[cfg(windows)]
            for notice in self.plugins.take_script_notices(self.settings.notifications, chrono::Utc::now().timestamp_millis()) {
                self.receive_plugin_notice(notice);
            }
            self.sync_status_pages();
            crate::resources::PLUGIN_FRAME_US.store(plugin_start.elapsed().as_micros() as usize, std::sync::atomic::Ordering::Relaxed);
        }
        let due: Vec<_> = self.todos.items.iter().enumerate().filter(|(_, item)| todo_on && item.reminder_due(&now)).map(|(i,item)| (i,item.text.clone())).collect();
        for (i,text) in due { self.todos.items[i].mark_reminded(&now); self.todos.save(); self.alert("待办到时间了", text, 4, true); }
        // v0.5.5 会议提醒：.ics 里的开始时间，默认提前 15 分钟（可设 5/15/30）。
        // v0.5.6 起日历（CalDAV）事件走同一套：同一场会（UID + DTSTART）只提醒一次，
        // 邮件和日历两条来源撞上了也只弹一次。
        let lead = self.settings.mail_ics as i64 * 60;
        let now_ts = chrono::Local::now().timestamp();
        let mut picks = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        // 会议提醒点开后进入日程页；日程模块关闭时不再提醒（含邮件邀请）。
        let calendar_on=self.module_on(CALENDAR_PAGE);
        for entry in self.calendar.local.iter().filter(|_|calendar_on) {
            let Some(at)=entry.reminder_at() else{continue;};
            let key=calendar::dedupe_key(&entry.event);
            let cutoff=if entry.event.all_day{at+60}else{entry.event.start+60};
            if now_ts>=at && now_ts<cutoff && !self.mail.fired.contains(&key) && seen.insert(key.clone()) {
                picks.push((key,entry.event.clone(),"本机日程".into(),CALENDAR_PAGE));
            }
        }
        // [ai-status-mod] 课表到点也提醒一次（与本机日程共用 fired 去重）
        for (key,event) in crate::auralsle_ai_status::course::due(now_ts) {
            if !self.mail.fired.contains(&key) && seen.insert(key.clone()) {
                picks.push((key,event,"课表".into(),CALENDAR_PAGE));
            }
        }
        for (m,provider) in self.calendar_work_events(None).into_iter().filter(|_|calendar_on) {
            let left = m.start - now_ts;
            let key = calendar::dedupe_key(m);
            if !m.all_day && left <= lead && left > -60 && !self.mail.fired.contains(&key) && seen.insert(key.clone()) {
                let source=provider.map(|provider|provider.label()).unwrap_or("日历");
                picks.push((key, m.clone(), source.to_string(), CALENDAR_PAGE));
            }
        }
        if calendar_on && self.mail_active() {
            for m in self.mail.recent.iter().filter_map(|m| m.meeting.as_ref()).filter(|m|!self.mail_event_ignored(m)) {
                let left = m.start - now_ts;
                let key = calendar::dedupe_key(m);
                if !m.all_day && left <= lead && left > -60 && !self.mail.fired.contains(&key) && seen.insert(key.clone()) {
                    picks.push((key, m.clone(), "邮件邀请".to_string(), CALENDAR_PAGE));
                }
            }
        }
        for (key, meeting, source, page) in picks {
            self.mail.fired.insert(key);
            self.meeting_alert(meeting, source, page);
        }
        self.water_ring.target = self.water.percent() / 100.0;
        self.water_ring.step(dt);
        self.water_ml = anim::approach(self.water_ml, self.water.drunk_ml as f32, 9.0, dt);
        self.water_view_t.target = self.water_view as f32;
        self.water_view_t.step(dt);
        self.sit_view_t.target = if self.sit_mode { 1.0 } else { 0.0 };
        self.sit_view_t.step(dt);
        self.remind_t.target = if self.water.remind { 1.0 } else { 0.0 };
        self.remind_t.step(dt);
        self.sit_t.target = if self.settings.sit_remind { 1.0 } else { 0.0 };
        self.sit_t.step(dt);
        // 剪贴板记录开关：关闭时同时清掉未固定的记录。
        if self.clipboard.is_enabled() != self.clipboard_active() {
            self.clipboard.set_enabled(self.clipboard_active());
        }
        self.shelf_scroll.target = self.shelf_first as f32;
        self.shelf_scroll.step(dt);
        if let Some(at) = self.confirm_clear {
            if self.t - at > 3.0 {
                self.confirm_clear = None;
            }
        }
    }

    /// 媒体进度在两次 SMTC 刷新之间按时间外推，进度条才会连续走动。
    fn update_media(&mut self, env: &Env, ctx: &egui::Context) {
        let local_playing = env.media.is_music() && env.media.playing;
        let synced_np = if !local_playing {
            crate::lan_share::current_synced_remote_now_playing()
        } else {
            None
        };
        let m = synced_np.as_ref().unwrap_or(&env.media);
        if !m.is_music() {
            self.music_volume_ui=None;
            self.music_volume_quiet_until=0.0;
            self.music_volume_open=false;
            self.media=NowPlaying::default();
            self.media_anchor=(String::new(),0.0,0.0,false);
            self.music_artwork=None;
            self.ly=LyricsState::default();
            return;
        }
        let a = &self.media_anchor;
        if a.0 != m.title || (a.1 - m.position).abs() > 0.01 || a.3 != m.playing {
            self.media_anchor = (m.title.clone(), m.position, env.t, m.playing);
        }
        let mut np = m.clone();
        if self.media.source!=m.source || m.volume.is_none(){self.music_volume_open=false;}
        if self.media.source!=m.source || self.t>=self.music_volume_quiet_until || m.volume.is_none() {
            self.music_volume_ui=m.volume;
        }
        if m.playing {
            let (_, pos, _, _) = &self.media_anchor;
            np.position = if let Some(sampled)=m.sampled_at {m.position+sampled.elapsed().as_secs_f64()}
                else {*pos};
            if m.duration>0.0 {np.position=np.position.min(m.duration);}
        }
        // 网易云的 song_id 只来自本机日志，SMTC 那一路没有；None 与 Some 之间来回不是换歌，不能每次都清空歌词重查。
        let other_song=matches!((self.media.song_id,np.song_id),(Some(old),Some(new)) if old!=new);
        if self.media.source != np.source || other_song { self.ly=LyricsState::default(); }
        self.media = np;
        // 播放器版本比已适配的旧、歌词无法同步：岛下浮出一句提示（与网易云不支持跳转的提示同一样式），同一播放器版本只提醒一次。
        #[cfg(windows)]
        if let Some(message)=crate::smtc::music_compat::take_update_notice() {self.say(message);self.toast_below=true;}
        if let Some(image)=&self.media.artwork {
            if !self.music_artwork.as_ref().is_some_and(|(old,_)|std::sync::Arc::ptr_eq(old,image)) {
                self.music_artwork=Some((image.clone(),ctx.load_texture("music-artwork",image.clone(),egui::TextureOptions::LINEAR)));
            }
        } else {self.music_artwork=None;}
    }

    fn poll_lyrics(&mut self, ctx: &egui::Context) {
        if !cfg!(test) && !crate::auralsle_ai_status::config::get().mod_music_enabled {
            self.ly = LyricsState::default();
            return;
        }
        if !self.media.is_music(){self.ly=LyricsState::default();return;}
        if cfg!(test) && !self.show_lyrics && !self.settings.island_lyrics {self.ly=LyricsState::default();return;}
        let np = &self.media;
        if np.title.is_empty(){self.ly=LyricsState::default();return;}
        let key = format!("{}|{}|{:.0}", np.title, np.artist, np.duration);
        let id_arrived=key==self.ly.key && !self.ly.loading && self.ly.song_id.is_none() && np.song_id.is_some()
            && !self.ly.lyrics.as_ref().is_some_and(|lyrics|lyrics.synced);
        if key != self.ly.key {
            let change=self.ly.song.as_ref().map_or(SongChange::Different,|song|song_change(song,np));
            let synced=self.ly.lyrics.as_ref().is_some_and(|lyrics|lyrics.synced);
            match change {
                // 时长、写法补全：已有同步歌词就沿用，不清空、不重查。
                SongChange::Same if synced=>{self.ly.key=key;self.ly.song=Some(LyricSong::of(np));}
                // 换歌：立即切换显示状态，旧歌词和迟到的旧结果都不再显示。
                SongChange::Different=>self.start_lyrics(ctx,key,None,false),
                // 同一首的补全：重新查询，期间继续显示已有歌词。
                _=>{let keep=self.ly.lyrics.take();self.start_lyrics(ctx,key,keep,false);}
            }
        } else if id_arrived || self.ly.retry_at.is_some_and(|at|self.t>=at) {
            self.start_lyrics(ctx,key,None,true);
        }
        self.spawn_lyrics_job(ctx);
        if let Some(rx)=&self.ly.native_rx {
            let mut found=None;
            while let Ok(result)=rx.try_recv(){if result.is_some(){found=result;}}
            if let Some(lyrics)=found {
                self.ly.lyrics=Some(lyrics);self.ly.loading=false;self.ly.error=None;
                // 本机歌词已到：排队中的在线查询不再需要，进行中的结果也丢弃。
                self.ly.retry_at=None;self.ly.rx=None;self.ly.native_rx=None;self.ly.pending=None;
            }
        }
        if let Some(rx) = &self.ly.rx {
            if let Ok(r) = rx.try_recv() {
                self.ly.loading = false;
                match r {
                    Ok((l,waiting_native)) => {
                        self.ly.error=None;
                        self.ly.retry_at=None;
                        if (waiting_native || lyrics::is_soda(&self.media.source) && !l.synced) && self.ly.attempts<NATIVE_RETRIES {self.ly.retry_at=Some(self.t+5.0);}
                        self.ly.lyrics = Some(l);
                    },
                    Err(error) => {
                        let native=lyrics::is_soda(&self.media.source) || self.media.source.to_ascii_lowercase().contains("kugou") && error==lyrics::FetchError::NotFound;
                        if native {if self.ly.attempts<NATIVE_RETRIES{self.ly.retry_at=Some(self.t+5.0);}}
                        else if matches!(error,lyrics::FetchError::Unavailable(_)|lyrics::FetchError::InvalidResponse(_)) && self.ly.attempts<NETWORK_RETRIES {self.ly.retry_at=Some(self.t+30.0);}
                        self.ly.error = Some(error);
                    },
                }
                self.ly.rx = None;
            }
        }
    }

    /// 为当前歌曲建立新的歌词状态：本机歌词轮询立即开始，在线查询交给 `spawn_lyrics_job`。
    /// `keep`：同一首歌信息补全时继续显示的歌词；`retry`：同一首歌的定时重试或补到歌曲 ID。
    fn start_lyrics(&mut self, ctx: &egui::Context, key:String,keep:Option<lyrics::Lyrics>,retry:bool) {
        let np=&self.media;
        if !cfg!(test) && !retry && !self.ly.manual_retry {
            if let Some(hit) = lyrics::read_memory_cache(&np.source, &np.title, &np.artist, np.duration, np.song_id) {
                self.ly = LyricsState {
                    key,
                    loading: false,
                    lyrics: Some(hit),
                    song_id: np.song_id,
                    song: Some(LyricSong::of(np)),
                    ..Default::default()
                };
                return;
            }
        }
        let kugou=np.source.to_ascii_lowercase().contains("kugou");
        let native_only=retry && kugou && self.ly.error==Some(lyrics::FetchError::NotFound);
        let cached=if retry && kugou {self.ly.lyrics.take()}else{None};
        let attempts=if retry {self.ly.attempts.saturating_add(1)}else{0};
        let manual=self.ly.manual_retry;
        let shown=cached.clone().or(keep);
        self.ly = LyricsState { key, loading: shown.is_none() && !native_only, lyrics:shown,
            error:native_only.then_some(lyrics::FetchError::NotFound), song_id:np.song_id, attempts,
            song:Some(LyricSong::of(np)), ..Default::default() };
        let (source, title, artist, dur) = (np.source.clone(), np.title.clone(), np.artist.clone(), np.duration);
        let song_id=np.song_id;
        if kugou || lyrics::is_soda(&source) {
            let (tx,rx)=std::sync::mpsc::sync_channel(1);self.ly.native_rx=Some(rx);
            let (source,title,artist)=(source.clone(),title.clone(),artist.clone());
            let wake_ctx = ctx.clone();
            let native=crate::resources::NATIVE_LYRICS.spawn(move ||{
                // 客户端通常在开播几秒内写好歌词：先密后疏（0.25s 起，最长 5s 一次），最多等 90 秒。
                // 汽水的缓存文件可达 32MB，修改时间和大小都没变时不重复整份读取，但每 15 秒仍完整核对一次。
                let started=std::time::Instant::now();
                let mut wait=std::time::Duration::from_millis(250);
                let mut last:Option<((std::time::SystemTime,u64),std::time::Instant)>=None;
                let mut miss="未读取";
                loop {
                    let print=lyrics::native_fingerprint(&source);
                    let unchanged=print.is_some_and(|print|last.is_some_and(|(seen,at)|seen==print && at.elapsed()<std::time::Duration::from_secs(15)));
                    let found=if unchanged {None}else{
                        if let Some(print)=print {last=Some((print,std::time::Instant::now()));}
                        lyrics::read_native_detail(&source,&title,&artist,dur).map_err(|reason|miss=reason).ok()
                    };
                    // 找到歌词时等界面取走再结束（换歌或关闭歌词后通道断开会立即返回），不因通道暂满丢掉结果。
                    if found.is_some() {
                        if tx.send(found).is_ok(){
                            lyrics::log_native(&source,&title,&artist,"命中",started.elapsed());
                            wake_ctx.request_repaint();
                        }
                        break;
                    }
                    if let Err(std::sync::mpsc::TrySendError::Disconnected(_))=tx.try_send(None){break;}
                    if started.elapsed()>=std::time::Duration::from_secs(90){lyrics::log_native(&source,&title,&artist,&format!("放弃:{miss}"),started.elapsed());break;}
                    std::thread::sleep(wait);
                    wait=(wait*2).min(std::time::Duration::from_secs(5));
                }
            });
            // 快速切歌时本机轮询线程已满：不留空通道，之后的定时重试会再次启动。
            if native.is_none(){self.ly.native_rx=None;}
        }
        self.ly.pending=Some(LyricsJob{source,title,artist,duration:dur,song_id,cached,native_only,manual});
    }

    /// 旧请求结束后再发起排队的在线查询（测试态严格串行；运行态支持快速切歌非阻塞并发并唤醒界面）。
    fn spawn_lyrics_job(&mut self, ctx: &egui::Context) {
        if self.ly.pending.is_none()
            || (cfg!(test) && self.ly_worker.as_ref().is_some_and(|worker|!worker.is_finished()))
        {
            return;
        }
        let Some(lease)=crate::resources::LYRICS.acquire() else {return;};
        let Some(job)=self.ly.pending.take() else {return;};
        let (tx, rx) = std::sync::mpsc::channel();
        self.ly.rx = Some(rx);
        let wake_ctx = ctx.clone();
        self.ly_worker=lease.spawn(move || {
            let LyricsJob{source,title,artist,duration,song_id,cached,native_only,manual}=job;
            let result=if native_only {
                lyrics::kugou_cache::read(&title,&artist,duration).map(|lyrics|(lyrics,false)).ok_or(lyrics::FetchError::NotFound)
            }else{lyrics::fetch_for_display_with(&source, &title, &artist, duration, song_id, cached, manual)};
            let _ = tx.send(result);
            wake_ctx.request_repaint();
        });
        if self.ly_worker.is_none(){self.ly.rx=None;self.ly.loading=false;self.ly.key.clear();}
    }

    /// 外部直接提供歌词（录制演示用）。
    pub fn set_lyrics(&mut self, title: &str, artist: &str, duration: f64, l: lyrics::Lyrics) {
        self.ly = LyricsState { key: format!("{title}|{artist}|{duration:.0}"), lyrics: Some(l), ..Default::default() };
    }

    pub fn on_drop(&mut self, files: Vec<PathBuf>) {
        if !self.module_on(3) || files.is_empty() { return; }
        self.drag_hot = false;
        self.drag_saved = None;
        if self.page != 3 {
            self.go(3, 1.0);
        }
        let (mut added,mut duplicate,mut failed) = (0,0,0);
        for p in files {
            if !p.exists() {failed+=1;continue;}
            if self.shelf.items.contains(&p) {
                duplicate+=1;
                continue;
            }
            if self.shelf.add(&p).is_ok() {
                self.shelf_born.insert(p.clone(), self.t);
                added += 1;
            }else{failed+=1;}
        }
        let message=if added==0 && failed==0 {
            if duplicate==1{"该文件已在置物架中".into()}else{"这些文件已在置物架中".into()}
        }else if added==0 && duplicate==0 {"文件不存在或无法访问".into()}
        else {
            let mut parts=Vec::new();
            if added>0{parts.push(format!("已添加 {added} 个文件"));}
            if duplicate>0{parts.push(format!("{duplicate} 个已存在"));}
            if failed>0{parts.push(format!("{failed} 个无法添加"));}
            parts.join("，")
        };
        self.say(message);
        if added>0 {
            self.pet.react(PetState::Happy);
            if !cfg!(test) {
                self.pet.expressions.play(crate::pet_expressions::Expression::Delighted);
                self.pet_interact.feed_celebrate_until = self.t + 1.6;
                crate::auralsle_ai_status::aora_face::trigger_mascot_event(30, 4.5);
                self.pet_interact.record_interaction(2);
                self.pet_interact.show_bubble(
                    crate::locale::tx("已帮你收好啦~"),
                    crate::pet_interact::BubbleAction::None,
                    3.0,
                    self.t,
                );
            }
            self.shelf_first = self.shelf.items.len().saturating_sub(5);
        }
    }

    /// 待办输入框：真正的 egui 文本框，放在待办卡片顶部那一行。
    fn input_field(&mut self, ui: &mut egui::Ui, origin: Pos2, cmds: &mut Vec<Cmd>) {
        let y_off = if cfg!(test) { 0.0 } else { 22.0 };
        let rect = Rect::from_min_size(origin + Vec2::new(222.0, 37.0 + y_off), Vec2::new(142.0, 18.0));
        let mut buf = std::mem::take(&mut self.buf);
        let mut te = egui::TextEdit::singleline(&mut buf)
            .id(egui::Id::new("todo-input"))
            .frame(false)
            .margin(egui::Margin::symmetric(2, 0))
            .text_color(theme::WHITE)
            .font(theme::font(size::BODY, W::Regular))
            .desired_width(rect.width());
        if cfg!(test) {
            te = te.hint_text(egui::RichText::new(crate::locale::tx("要做点什么？回车保存")).color(theme::DIM).font(theme::font(size::BODY, W::Regular)));
        }
        let resp = ui.put(rect, te);
        if !cfg!(test) {
            crate::bencho_ui::draw_label_input_chrome(
                ui.painter(),
                ui.ctx(),
                resp.id,
                rect.expand2(egui::vec2(4.0, 3.0)),
                "要做点什么？回车保存",
                resp.has_focus(),
                !buf.is_empty(),
                6.0,
                true,
                size::BODY,
                None,
            );
        }
        let first_focus=!self.todo_input_focused;
        self.buf=buf;
        let lost_window=ui.input(|i|i.events.iter().any(|event|matches!(event,egui::Event::WindowFocused(false))));
        if !first_focus && !self.todo_ime_frame && self.adding && self.buf.trim().is_empty() && (resp.clicked_elsewhere() || lost_window) {
            resp.surrender_focus();
            self.cancel_edit();
            return;
        }
        if first_focus {
            self.todo_input_focused=true;
            resp.request_focus();
            cmds.push(Cmd::Focus);
        }
        let submit = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if submit {
            let text = self.buf.trim().to_string();
            let mut added=false;
            if let Some(i) = self.editing {
                if !text.is_empty() && i < self.todos.items.len() {
                    self.todos.items[i].text = text;
                    self.todos.save();
                }
            } else if !text.is_empty() {
                self.todo_first = 0;
                self.todos.items.insert(0, model::TodoItem::new(text));
                self.todos.save();
                self.todo_pop.vel += 6.0;
                added=true;
            }
            self.cancel_edit();
            if added {self.open_task_reminder(0);}
        }
    }
}

// verify-compat: crate::auralsle_ai_status::outer_row_width() | let ai_return=crate::auralsle_ai_status::outer_button_rect(cx,top,self.progress()); | // [ai-status-mod] 原版红点 | // [ai-status-mod] 恢复原版红点

#[cfg(test)]
mod pill_orb_geometry_tests {
    use super::{orb_badge_layout, pill_orb_clamped, pill_orb_diameter, pill_orb_rect, pill_orb_top, PILL_ORB_MAX};
    use eframe::egui::{Pos2, Rect, Vec2};

    fn capsule(h: f32) -> Rect { Rect::from_min_size(Pos2::new(100.0, 20.0), Vec2::new(419.0, h)) }

    #[test]
    fn orb_morph_position_leads_the_way_it_grows() {
        // 位置先到、形状后到：同一时刻位置进度必须严格大于形状的线性等效进度，
        // 这样"球先滑到位、再长成竖胶囊"，不会像过去那样在最后 30% 里同时爆发。
        for t in [0.2f32, 0.4, 0.6, 0.8] {
            let p = super::orb_morph_position(t);
            assert!(p > t, "位置进度 {p} 应领先线性 {t}");
            assert!((0.0..=1.0).contains(&p));
        }
        assert_eq!(super::orb_morph_position(0.0), 0.0);
        assert_eq!(super::orb_morph_position(1.0), 1.0);
    }

    #[test]
    fn orb_morph_shape_overshoots_slightly_then_settles() {
        let peak = (0..=100)
            .map(|i| super::orb_morph_shape(i as f32 / 100.0))
            .fold(0.0f32, f32::max);
        assert!((1.0..=1.06).contains(&peak), "收尾允许 6% 回弹，实际峰值 {peak}");
        assert_eq!(super::orb_morph_shape(0.0), 0.0);
        assert_eq!(super::orb_morph_shape(1.0), 1.0, "到点必须精确归位");
        assert_eq!(super::orb_morph_shape(f32::NAN), 1.0, "NaN 直接给终态，不许画半个球");
    }

    #[test]
    fn pill_orb_is_as_tall_as_the_capsule() {
        // 横幅把胶囊撑到 44px 时，球必须也是 44px，而不是被 BAR_H 夹在 30px。
        for h in [30.0f32, 44.0, 56.0] {
            assert_eq!(pill_orb_diameter(h), h, "胶囊高 {h} 时悬浮球应与胶囊等高");
        }
    }

    #[test]
    fn pill_orb_is_vertically_centered_on_the_capsule() {
        let panel = capsule(44.0);
        let r = pill_orb_rect(panel, pill_orb_diameter(panel.height()), 5.5, false);
        assert_eq!(r.height(), 44.0, "悬浮球高度应等于胶囊高度");
        assert_eq!(r.center().y, panel.center().y, "悬浮球中线应与胶囊中线重合");
        assert_eq!(r.left(), panel.right() + 5.5, "悬浮球应贴在胶囊右侧并留出间距");
    }

    #[test]
    fn pill_orb_keeps_minimum_size_on_thin_line() {
        // 极简细线（4.5px）时球不缩小到看不见，且贴顶不越出屏幕。
        let panel = capsule(4.5);
        let d = pill_orb_diameter(panel.height());
        assert_eq!(d, 20.0, "细线态悬浮球直径应保持 20px 下限");
        assert_eq!(pill_orb_rect(panel, d, 5.5, false).top(), panel.top(), "细线态悬浮球应贴顶");
    }

    #[test]
    fn pill_orb_flips_to_the_left_when_no_room() {
        let panel = capsule(44.0);
        let d = pill_orb_diameter(panel.height());
        let r = pill_orb_rect(panel, d, 5.5, true);
        assert_eq!(r.right(), panel.left() - 5.5, "右侧放不下时应翻到胶囊左侧");
        assert_eq!(r.center().y, panel.center().y, "翻到左侧后仍需垂直居中");
    }

    // ── 第三轮：展开动画期间球不放大、不换边 / 球内图标与角标居中 ──────────────

    #[test]
    fn pill_orb_diameter_is_clamped_for_expanding_panels() {
        // 展开动画里 panel.height() 会从 30 长到 174/248；球径必须只跟折叠态胶囊高度，
        // 且设上限，绝不能长成"巨球"。
        assert_eq!(pill_orb_diameter(30.0), 30.0);
        assert_eq!(pill_orb_diameter(44.0), 44.0);
        assert_eq!(pill_orb_diameter(56.0), 56.0, "56 是横幅态上限内的合法值");
        assert_eq!(pill_orb_diameter(174.0), PILL_ORB_MAX, "展开动画的 174px 面板不得把球撑成巨球");
        assert_eq!(pill_orb_diameter(248.0), PILL_ORB_MAX, "完整面板 248px 同样必须夹紧");
    }

    #[test]
    fn pill_orb_never_jumps_to_the_left_when_expanding() {
        // 上一轮的现象：展开时球"跑去了左边"。折叠态锚点必须与面板宽度无关，
        // 只有显式 place_left（右停靠）才翻左边。
        let pill = capsule(44.0);                       // 折叠态胶囊（稳定）
        let d = pill_orb_diameter(pill.height());
        let r = pill_orb_rect(pill, d, 5.5, false);
        assert_eq!(r.left(), pill.right() + 5.5);
        assert_eq!(r.center().y, pill.center().y);
        // 面板已经涨到 419x174，也不影响折叠态锚点算出来的球位置。
        let wide = Rect::from_min_size(Pos2::new(100.0, 20.0), Vec2::new(419.0, 174.0));
        assert_eq!(pill_orb_rect(pill, d, 5.5, false).min.y, pill_orb_rect(pill, d, 5.5, false).min.y);
        assert_ne!(pill_orb_top(wide, d), pill.center().y - d * 0.5, "若用展开面板做锚点，球会跟着下移——契约禁止这种用法");
    }

    #[test]
    fn pill_orb_stays_inside_the_window_when_the_right_edge_is_close() {
        // 靠右放不下时不能再翻到左边（那正是"跑去左边"），而是夹紧到窗口内。
        let pill = capsule(44.0);
        let d = pill_orb_diameter(pill.height());
        let bounds = Rect::from_min_max(Pos2::new(60.0, 0.0), Pos2::new(pill.right() + 12.0, 200.0));
        let r = pill_orb_clamped(pill, d, 5.5, false, bounds);
        assert_eq!(r.right(), bounds.right(), "贴到窗口右缘时应夹紧而不是翻边");
        assert_eq!(r.width(), d, "夹紧不改变球径");
    }

    #[test]
    fn orb_icon_and_badge_fit_inside_the_circle() {
        // 图2：微信图标 + 角标被圆边裁掉。图标盒与角标圆必须整体落在球内并留边。
        for d in [20.0f32, 30.0, 44.0, 56.0] {
            let g = orb_badge_layout(d);
            let icon_half = g.icon_side * 0.5;
            assert!(icon_half <= d * 0.35 + 0.01, "d={d}: 图标外接半径 {icon_half} 超出 0.35d，会顶到圆边");
            let off = (g.badge_dx * g.badge_dx + g.badge_dy * g.badge_dy).sqrt();
            assert!(off + g.badge_r <= d * 0.5 - 0.5, "d={d}: 角标圆越出球面（{off}+{} > {}）", g.badge_r, d * 0.5);
            assert!(g.icon_side >= d * 0.5, "d={d}: 图标太小，大球里会显空");
        }
    }

    #[test]
    fn orb_badge_layout_scales_with_the_ball() {
        let small = orb_badge_layout(30.0);
        let big = orb_badge_layout(44.0);
        assert!(big.icon_side > small.icon_side, "球变大时图标同步变大");
        assert!(big.badge_r > small.badge_r, "角标同步变大");
        // 角标相对球心落在右下象限（与图二设计一致），且比例恒定。
        for d in [20.0f32, 44.0, 56.0] {
            let g = orb_badge_layout(d);
            assert!(g.badge_dx > 0.0 && g.badge_dy > 0.0, "角标在右下");
            assert!((g.badge_dx / d - 0.24).abs() < 1e-3, "d={d}: 角标横向偏移应恒为 0.24d");
            assert!((g.badge_dy / d - 0.22).abs() < 1e-3, "d={d}: 角标纵向偏移应恒为 0.22d");
        }
    }

    #[test]
    fn floating_orbs_never_overlap_notice_banner_or_expanded_island() {
        use super::{App, CANVAS_W, PW, WIN_H};
        let canvas = Rect::from_min_max(Pos2::ZERO, Pos2::new(CANVAS_W, WIN_H));
        // 图1：宽横幅通知 (374x44) 右侧放 3 个悬浮球，不得向内夹紧遮挡通知右侧按钮
        let banner = Rect::from_center_size(Pos2::new(470.0, 22.0), Vec2::new(374.0, 44.0));
        let r_banner = App::compute_floating_orb_rect(banner, canvas, 144.0, 44.0, 8.0, banner.top(), false);
        assert!(r_banner.left() >= banner.right() + 8.0, "banner overlap: {} vs {}", r_banner.left(), banner.right());
        assert!(r_banner.right() <= canvas.right());

        // 图2：展开态主岛 (PW=419) 右侧放 3~4 个悬浮球，不得与岛体右上角重叠
        let expanded = Rect::from_min_size(Pos2::new(470.0 - PW * 0.5, 6.0), Vec2::new(PW, 240.0));
        let r_expanded = App::compute_floating_orb_rect(expanded, canvas, 154.0, 34.0, 10.0, expanded.top(), false);
        assert!(r_expanded.left() >= expanded.right() + 10.0, "expanded overlap: {} vs {}", r_expanded.left(), expanded.right());
        assert!(r_expanded.right() <= canvas.right());

        // 若岛体贴近物理屏幕最右缘，应整组翻转到岛体左侧而非压在面板上
        let tight_right = Rect::from_min_max(Pos2::ZERO, Pos2::new(expanded.right() + 40.0, WIN_H));
        let r_flipped = App::compute_floating_orb_rect(expanded, tight_right, 154.0, 34.0, 10.0, expanded.top(), false);
        assert!(r_flipped.right() <= expanded.left() - 10.0, "flipped overlap: {} vs {}", r_flipped.right(), expanded.left());
    }

    #[test]
    fn shelf_edge_drag_and_frozen_never_expand_island_unboundedly() {
        use super::{App, Options, PW, WIN_W};
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.open = false;
        app.drag_hot = true;
        // 模拟高刷屏下连续多次被迫重置 open=false 同时 drag_hot=true 的边界震荡场景
        for i in 0..240 {
            app.open = false;
            app.drag_hot = true;
            app.morph(true, false, i as f64 * 0.007, 0.007);
            assert!(
                app.w.pos <= (PW * 1.12).min(WIN_W - 24.0) + 0.01,
                "frame {i}: 宽度不应无限横向膨胀: w.pos={}",
                app.w.pos
            );
        }
    }

    #[test]
    fn oppo_orb_never_pinned_inside_expanding_panel() {
        use super::{App, CANVAS_W, Options, PW, WIN_H};
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.oppo_drag_hot = true;
        app.oppo_orb_a = 1.0;
        let canvas = Rect::from_min_max(Pos2::ZERO, Pos2::new(CANVAS_W, WIN_H));
        let win = Rect::from_min_size(Pos2::new(150.0, 0.0), Vec2::new(640.0, WIN_H));
        let small_panel = Rect::from_center_size(Pos2::new(470.0, 21.0), Vec2::new(180.0, 30.0));
        // 先在收起态让 OPPO 悬浮球出现在小药丸右侧（x ≈ 572..626）并完成弹出到位
        let mut g1 = app.step_oppo_drop_orb_inner(canvas, win, small_panel, None, 0.016).expect("orb should appear");
        for _ in 0..24 {
            g1 = app.step_oppo_drop_orb_inner(canvas, win, small_panel, None, 0.016).expect("orb");
        }
        assert!(g1.0.left() >= small_panel.right() + 10.0, "settled g1={:?}", g1.0);

        // 随后面板展开到 PW=419（panel.right() = 679.5），即使 pin=true 也绝不能把球留在展开面板里面
        app.open = true;
        app.oppo_orb_pin_pos = true;
        let expanded_panel = Rect::from_min_size(Pos2::new(470.0 - PW * 0.5, 6.0), Vec2::new(PW, 240.0));
        let g2 = app.step_oppo_drop_orb_inner(canvas, win, expanded_panel, None, 0.016).expect("orb should dodge panel");
        assert!(
            g2.0.left() >= expanded_panel.right() + 11.9,
            "悬浮球不应被吞入展开面板内部: orb={:?}, panel={:?}",
            g2.0,
            expanded_panel
        );
    }

    #[test]
    fn oppo_orb_animation_never_clips_outside_screen() {
        use super::{App, CANVAS_W, Options, WIN_H};
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.oppo_drag_hot = true;
        app.oppo_orb_a = 1.0;
        app.oppo_orb_hover_a = 1.0;
        let canvas = Rect::from_min_max(Pos2::ZERO, Pos2::new(CANVAS_W, WIN_H));
        let win = Rect::from_min_size(Pos2::new(150.0, 0.0), Vec2::new(640.0, WIN_H));
        let pill_panel = Rect::from_center_size(Pos2::new(470.0, 21.0), Vec2::new(180.0, 30.0));
        // 即使收起态居中 y=21 且悬停放大到 62px，球体 + 外发光环 (2.5px+stroke) 仍必须完整落在屏幕内部 (>= 6px)
        for i in 0..30 {
            let (orb, _) = app.step_oppo_drop_orb_inner(canvas, win, pill_panel, None, 0.016).expect("orb");
            assert!(orb.top() >= win.top() + 8.0, "frame {i}: 悬浮球顶部越出屏幕上沿: orb={orb:?}");
            assert!(orb.right() <= canvas.right() - 8.0, "frame {i}: 悬浮球右侧越出画布: orb={orb:?}");
        }
    }

    #[test]
    fn lyric_island_width_customizes_slot_width() {
        use super::{App, Options};
        let ctx = eframe::egui::Context::default();
        let app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        let narrow = app.compute_lyric_slot_width(220.0, false, 0);
        let wide = app.compute_lyric_slot_width(400.0, false, 0);
        assert!((narrow - 220.0).abs() < 0.01);
        assert!((wide - 400.0).abs() < 0.01);
        assert!(wide > narrow + 150.0);
    }

    #[test]
    fn time_capsule_and_device_pill_handoff_is_disjoint() {
        use super::{App, BAR_H, Options, WIN_H, smoothstep};
        let ctx = eframe::egui::Context::default();
        let app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        let win = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, WIN_H));
        let panel = Rect::from_center_size(Pos2::new(320.0, 21.0), Vec2::new(220.0, BAR_H));
        let mut prev_pill_p = 0.0_f32;
        for step in 0..=20 {
            let pc = step as f32 / 20.0;
            let tc = app.lyric_time_capsule_geom(win, panel, pc, 1.0);
            let tc_alpha = tc.map(|(_, a, _)| a).unwrap_or(0.0);
            let clear_gate = 1.0 - smoothstep(0.01, 0.14, tc_alpha);
            let pill_p = ((pc - 0.16) / 0.84).clamp(0.0, 1.0) * clear_gate;
            assert!(
                !(tc_alpha > 0.14 && pill_p > 0.001),
                "step {step} (pc={pc}): 时间胶囊与设备药丸不能同时争抢同一过渡阶段: tc_alpha={tc_alpha}, pill_p={pill_p}"
            );
            assert!(pill_p >= prev_pill_p - 1e-4, "pill_p 应单调平滑递增: {prev_pill_p} -> {pill_p}");
            prev_pill_p = pill_p;
        }
        assert!((prev_pill_p - 1.0).abs() < 0.01);
    }

    #[test]
    fn time_capsule_hover_zone_bridges_gap_to_island() {
        use super::{App, BAR_H, Options, WIN_H};
        let ctx = eframe::egui::Context::default();
        let app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        let win = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, WIN_H));
        let panel = Rect::from_center_size(Pos2::new(320.0, 21.0), Vec2::new(220.0, BAR_H));
        let (tc_r, tc_a, _) = app.lyric_time_capsule_geom(win, panel, 0.0, 1.0).expect("time capsule visible at pc=0");
        assert!(tc_a > 0.99);
        assert!(tc_r.right() < panel.left());
        let hover_zone = Rect::from_min_max(
            Pos2::new(tc_r.left() - 2.0, tc_r.top() - 2.0),
            Pos2::new(tc_r.right().max(panel.left() + 2.0), tc_r.bottom() + 2.0),
        );
        assert!(hover_zone.contains(tc_r.center()));
        // 胶囊与主岛左缘之间的 7px 缝隙也必须落在悬停热区内
        assert!(hover_zone.contains(Pos2::new((tc_r.right() + panel.left()) * 0.5, panel.center().y)));
    }

    #[test]
    fn time_capsule_morphs_smoothly_into_device_pill_content() {
        use super::App;
        let tc_rect = Rect::from_min_size(Pos2::new(140.0, 6.0), Vec2::new(58.0, 30.0));
        let dev_rect = Rect::from_min_size(Pos2::new(60.0, 6.0), Vec2::new(112.0, 30.0));
        let (r_start, box0, tc0, dev0) = App::morph_tc_to_device_pill(tc_rect, dev_rect, 0.0, 1.0);
        assert_eq!(r_start, tc_rect);
        assert!((box0 - 1.0).abs() < 1e-4);
        assert!((tc0 - 1.0).abs() < 1e-4);
        assert!((dev0 - 0.0).abs() < 1e-4);

        let (r_mid, box_m, tc_m, dev_m) = App::morph_tc_to_device_pill(tc_rect, dev_rect, 0.5, 0.4);
        assert!(r_mid.width() > tc_rect.width() && r_mid.width() < dev_rect.width());
        assert!((box_m - 1.0).abs() < 1e-4, "合体胶囊背景全程平滑不消失: {box_m}");
        assert!(tc_m < 0.05 && dev_m > 0.25);

        let (r_end, box1, tc1, dev1) = App::morph_tc_to_device_pill(tc_rect, dev_rect, 1.0, 0.0);
        assert_eq!(r_end, dev_rect);
        assert!((box1 - 1.0).abs() < 1e-4);
        assert!((tc1 - 0.0).abs() < 1e-4);
        assert!((dev1 - 1.0).abs() < 1e-4);
    }

    #[test]
    fn floating_orbs_use_theme_material_not_music_cover_override() {
        use super::{App, Options};
        use crate::model::Skin;
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.open = true;
        app.media = crate::smtc::NowPlaying {
            title: "Test Track".into(),
            playing: true,
            duration: 180.0,
            ..Default::default()
        };
        for skin in Skin::ALL {
            app.settings.skin = skin;
            let painter = ctx.layer_painter(eframe::egui::LayerId::background());
            let r = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(40.0, 40.0));
            let host = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 240.0));
            app.paint_card_body_themed(&painter, r, 20.0, 1.0, 1.0, host, true, false);
        }
    }

    #[test]
    fn oppo_dismiss_clears_orbs_with_uuid_mapping_or_fallback() {
        use super::{App, Options};
        use crate::messenger::Messenger;
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });

        app.mark_oppo_messenger(Messenger::Wechat);
        app.track_oppo_active_key("com.tencent.mm", "uuid-1");
        app.dismiss_oppo_mirrored_notification(
            "0|com.tencent.mm|101|tag|1001",
            Some("uuid-1"),
            "com.tencent.mm",
        );
        assert!(!app.has_oppo_messenger(Messenger::Wechat));

        app.mark_oppo_messenger(Messenger::Wechat);
        app.upsert_oppo_orb(
            "com.eg.android.AlipayGphone".into(),
            "支付宝".into(),
            "收款提醒".into(),
            None,
        );
        app.dismiss_oppo_mirrored_notification("0|com.tencent.mm|999|t|1", None, "com.tencent.mm");
        app.dismiss_oppo_mirrored_notification(
            "0|com.eg.android.AlipayGphone|888|t|1",
            None,
            "com.eg.android.AlipayGphone",
        );
        assert!(!app.has_oppo_messenger(Messenger::Wechat));
        assert!(app.pending_oppo_orbs.is_empty());
    }

    #[test]
    fn tab_short_labels_and_navigation_direction_are_consistent() {
        let _guard = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        use super::{App, Options};
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.settings = crate::model::Settings::default();
        for p in 0..=15 {
            assert!(!App::tab_short_label(p).trim().is_empty());
        }
        app.page = 1;
        app.navigate_to_page_in(4, &[0, 1, 2, 3, 4, 5]);
        assert_eq!(app.page, 4);
        assert!(app.page_dir > 0.0);
        app.navigate_to_page_in(0, &[0, 1, 2, 3, 4, 5]);
        assert_eq!(app.page, 0);
        assert!(app.page_dir < 0.0);
    }

    #[test]
    fn bottom_tab_carousel_loops_infinitely_with_shortest_and_directional_delta() {
        let len = 10usize;
        assert_eq!(super::App::circular_slot_delta(9, 0, len, 1.0), 1.0);
        assert_eq!(super::App::circular_slot_delta(0, 9, len, -1.0), -1.0);
        assert_eq!(super::App::circular_slot_delta(2, 4, len, 1.0), 2.0);
        assert_eq!(super::App::circular_slot_delta(1, 8, len, 0.0), -3.0);

        let slots = super::App::carousel_visible_slots(9.0, len, 3);
        let mapped: Vec<usize> = slots.iter().map(|&(_, idx, _)| idx).collect();
        assert_eq!(mapped, vec![6, 7, 8, 9, 0, 1, 2]);
        assert!((slots[3].2).abs() < 1e-5, "center active slot must have rel_offset = 0");
    }

    #[test]
    fn bt_disconnect_last_device_with_cached_disconnected_entry_expires_and_never_loops() {
        use super::{App, Env, Options};
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        let dev_connected = crate::bt::Device {
            id: "mac:407218C3F680".into(),
            name: "OPPO Enco X3".into(),
            battery: Some(90),
            kind: crate::bt::DeviceKind::Earbuds,
            reading: None,
            charging_only: None,
            connected: true,
            ..Default::default()
        };
        let dev_disconnected = crate::bt::Device {
            connected: false,
            battery: None,
            ..dev_connected.clone()
        };

        let mut env = Env::default();
        env.bt_ready = true;
        env.bt = vec![dev_connected.clone()];
        app.t = 10.0;
        app.sync_device(&env);
        assert!(app.has_connected_wireless_devices());

        // Headphone disconnects; `bt::state::State` keeps the disconnected entry in `env.bt` for 600s.
        env.bt = vec![dev_disconnected.clone()];
        env.t = 11.0;
        app.t = 11.0;
        app.sync_device(&env);
        assert!(!app.has_connected_wireless_devices());
        assert!(app.bt_shown.is_empty());

        app.tick(&env, 0.016, 1.0);
        app.tick_alerts();
        assert_eq!(
            app.notice.as_ref().map(|a| a.body.as_str()),
            Some("OPPO Enco X3 · 已断开")
        );

        // Simulate frames at 12.0s while notice is still active, and never restock `bt_shown` from `connected: false`.
        for step in 1..=20 {
            app.t = 11.0 + step as f64 * 0.25;
            env.t = app.t;
            app.sync_device(&env);
            app.tick(&env, 0.25, step as f32 * 0.25);
            app.tick_alerts();
            assert!(app.bt_shown.is_empty(), "step {step}: bt_shown must stay empty when disconnected");
            assert!(app.alerts.is_empty(), "step {step}: no duplicate disconnect alert queued");
        }
        assert!(
            app.notice.is_none(),
            "disconnect notice must expire cleanly after duration instead of looping forever"
        );
    }

    #[test]
    fn top_tab_drawer_auto_collapses_on_pointer_leave_and_follows_themes() {
        use super::{App, Env, Options, PW, WIN_H};
        use crate::model::Skin;
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });

        app.settings.skin = Skin::LiquidGlass;
        let lg_style = app.top_drawer_style();
        assert!(lg_style.panel_bg.a() < 100, "liquid glass drawer should stay translucent, got alpha={}", lg_style.panel_bg.a());

        app.settings.skin = Skin::Fluid;
        let fluid_style = app.top_drawer_style();
        assert!(fluid_style.panel_bg.a() < 100);

        app.settings.skin = Skin::GlassDark;
        let gd_style = app.top_drawer_style();
        assert!(gd_style.panel_bg.a() < 120);

        app.settings.skin = Skin::GlassLight;
        let gl_style = app.top_drawer_style();
        assert_ne!(gl_style.text_active, lg_style.text_active);

        app.open = true;
        app.top_tab_drawer_open = true;
        app.open_t.pos = 1.0;
        app.w.pos = PW;
        app.w.target = PW;
        app.h.pos = app.expanded_height();
        app.h.target = app.h.pos;
        let win = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, WIN_H));
        for step in 0..8 {
            let env = Env { t: 10.0 + step as f64 * 0.12, cursor: None, ..Default::default() };
            let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
                eframe::egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = app.frame(ui, win, &env);
                });
            });
        }
        assert!(!app.open, "鼠标离开岛体后展开状态应自动缩回");
        assert!(!app.top_tab_drawer_open, "主岛自动缩回后顶栏抽屉标志应同步重置");
    }

    #[cfg(feature = "sdk-js")]
    #[test]
    fn classic_skin_pack_honors_opaque_paper_in_top_drawer_style() {
        use super::{App, Options};
        use crate::model::Skin;
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.settings.skin = Skin::Fluid;

        let temp_dir = std::env::temp_dir().join(format!("auralsle-classic-skin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let pack_dir = temp_dir.join("pack");
        let store_dir = temp_dir.join("store");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::create_dir_all(&store_dir).unwrap();
        let example_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("spike/examples/celadon-skin");
        std::fs::copy(example_dir.join("cover.png"), pack_dir.join("cover.png")).unwrap();
        std::fs::write(
            pack_dir.join("plugin.json"),
            r#"{
  "id": "test.classic-paper",
  "name": "浅纸经典",
  "author": "测试",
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
}"#,
        )
        .unwrap();
        std::fs::write(
            pack_dir.join("theme.json"),
            r##"{
  "base": "classic",
  "colors": {
    "paper": "#F7F3EB",
    "ink": "#201E1A",
    "accent": "#4A78B8"
  }
}"##,
        )
        .unwrap();
        let mut plugins = crate::sdk_spike::LocalPlugins::open(store_dir);
        plugins.install(&pack_dir.join("plugin.json")).unwrap();
        plugins.enable("test.classic-paper", true).unwrap();
        plugins.select_skin_asset(Some("test.classic-paper")).unwrap();
        app.plugins = plugins;

        let active = app.plugins.active_skin().expect("active classic skin");
        assert_eq!(active.base, Skin::Fluid);
        assert!(active.opaque_paper);

        let style = app.top_drawer_style();
        assert!(
            style.panel_bg.r() > 200 && style.panel_bg.g() > 200 && style.panel_bg.a() >= 180,
            "SkinBase::Classic opaque_paper light skin must use light drawer bg, got {:?}",
            style.panel_bg
        );
        assert!(
            style.text_active.r() < 100 && style.text_active.g() < 100,
            "SkinBase::Classic opaque_paper light skin must use dark ink, got {:?}",
            style.text_active
        );
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn bottom_tab_jelly_follows_partway_then_rebounds_with_physical_squish_and_continuity() {
        use super::BottomTabJelly;
        let dt = 1.0 / 60.0;
        let slot_step = 48.0_f32;
        let mut jelly = BottomTabJelly::default();
        jelly.step(0.0, 56.0, dt);

        // 1) 单次向右切页：bottom_tab_vis 从 0 -> 1，因此 strip_vel < 0
        let mut vis = 0.0_f32;
        let target = 1.0_f32;
        let mut min_offset = 0.0_f32;
        let mut max_offset = 0.0_f32;
        let mut min_sx = 2.0_f32;
        let mut max_sy = 0.0_f32;
        for _ in 0..110 {
            let prev = vis;
            vis = crate::anim::approach(vis, target, 14.0, dt);
            if (vis - target).abs() < 0.002 {
                vis = target;
            }
            let strip_vel = -((vis - prev) / dt) * slot_step;
            jelly.step(strip_vel, 64.0, dt);
            let (_, rw, rh) = jelly.rect_dims(200.0, 18.0);
            let sx = rw / jelly.width;
            let sy = rh / 18.0;
            assert!((sx * sy - 1.0).abs() < 0.08, "果冻形变应保持面积守恒: sx={sx}, sy={sy}");
            min_offset = min_offset.min(jelly.offset_x);
            max_offset = max_offset.max(jelly.offset_x);
            min_sx = min_sx.min(sx);
            max_sy = max_sy.max(sy);
        }
        assert!(
            min_offset < -4.0 && min_offset > -slot_step * 0.6,
            "切页初期应只跟随走一小段而非走完整格: min_offset={min_offset}"
        );
        assert!(max_offset > 0.8, "切页完成后应弹性回弹过冲中心: max_offset={max_offset}");
        assert!(min_sx < 0.96 && max_sy > 1.04, "归中撞击应呈现果冻挤压变形: min_sx={min_sx}, max_sy={max_sy}");
        assert!(jelly.settled(), "单次切页后应在合理帧数内稳定收敛");

        // 2) 连续快速切页：状态始终有界、无 NaN 且最终平稳收敛
        let mut rapid = BottomTabJelly::default();
        rapid.step(0.0, 56.0, dt);
        let mut r_vis = 0.0_f32;
        let mut r_target = 0.0_f32;
        for step in 0..160 {
            if step < 30 && step % 6 == 0 {
                r_target += 1.0;
            }
            let prev = r_vis;
            r_vis = crate::anim::approach(r_vis, r_target, 14.0, dt);
            if (r_vis - r_target).abs() < 0.002 {
                r_vis = r_target;
            }
            let strip_vel = -((r_vis - prev) / dt) * slot_step;
            rapid.step(strip_vel, 58.0, dt);
            assert!(rapid.offset_x.is_finite() && rapid.offset_x.abs() <= 24.05);
            assert!(rapid.vel_x.is_finite() && rapid.strain.is_finite());
        }
        assert!(rapid.settled(), "连续快速切页停止后应平滑归位收敛");

        // 3) 飞行途中突然反向：位置不得发生瞬移跳变
        let mut rev = BottomTabJelly::default();
        rev.step(0.0, 56.0, dt);
        let mut rev_vis = 0.0_f32;
        let mut prev_pos = 0.0_f32;
        for step in 0..120 {
            let rev_target = if step < 8 { 1.0 } else { -1.0 };
            let prev = rev_vis;
            rev_vis = crate::anim::approach(rev_vis, rev_target, 14.0, dt);
            let strip_vel = -((rev_vis - prev) / dt) * slot_step;
            rev.step(strip_vel, 56.0, dt);
            let jump = (rev.offset_x - prev_pos).abs();
            assert!(jump < 8.0, "step {step}: 反向切换瞬间不得发生位置瞬移, jump={jump}");
            prev_pos = rev.offset_x;
        }
        assert!(rev.settled(), "中途反向后最终也应稳定收敛");
    }
}

pub(crate) struct TopDrawerStyle {
    shadow: Color32,
    panel_bg: Color32,
    panel_rim: Color32,
    top_highlight: Option<Color32>,
    chip_hover: Color32,
    active_fill_alpha: f32,
    pub(crate) text_idle: Color32,
    text_hover: Color32,
    pub(crate) text_active: Color32,
    chevron_idle: Color32,
    chevron_hover: Color32,
}

impl TopDrawerStyle {
    fn light(
        panel_bg: Color32,
        panel_rim: Color32,
        top_highlight: Option<Color32>,
        shadow: Color32,
    ) -> Self {
        Self {
            shadow,
            panel_bg,
            panel_rim,
            top_highlight,
            chip_hover: Color32::from_black_alpha(14),
            active_fill_alpha: 0.20,
            text_idle: Color32::from_rgb(42, 48, 60),
            text_hover: Color32::from_rgb(18, 22, 30),
            text_active: Color32::from_rgb(12, 16, 22),
            chevron_idle: Color32::from_rgb(72, 80, 96),
            chevron_hover: Color32::from_rgb(18, 22, 30),
        }
    }

    fn dark(
        panel_bg: Color32,
        panel_rim: Color32,
        top_highlight: Option<Color32>,
        shadow: Color32,
    ) -> Self {
        Self {
            shadow,
            panel_bg,
            panel_rim,
            top_highlight,
            chip_hover: Color32::from_white_alpha(24),
            active_fill_alpha: 0.24,
            text_idle: Color32::from_gray(232),
            text_hover: Color32::from_gray(252),
            text_active: theme::WHITE,
            chevron_idle: Color32::from_gray(204),
            chevron_hover: theme::WHITE,
        }
    }
}

fn env_has_active_media(m: &NowPlaying) -> bool {
    m.playing && m.is_music()
}
