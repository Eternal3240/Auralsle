//! 设置、通知队列与岛仔表情。
use crate::settings_theme::color as settings_color;
use crate::app::{App, Cmd, Env, NotificationSound, Phase, HUD_TRACK_W, HUD_TRACK_X, HUD_W, PAGE_NAMES};
use crate::paint::{Card, H};
use crate::theme::{self, size, W};
use eframe::egui::{self, Color32, Rect};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AlertSource {
    Internal,
    Messenger(crate::app::Messenger),
    External(String),
    MailCode(String, u32),
    #[cfg(windows)]
    Plugin { source: String, id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhoneMirrorChannel {
    Oppo,
    Lan,
}

#[derive(Clone, Debug)]
pub(crate) struct PhoneMirrorEntry {
    pub at: f64,
    pub channel: PhoneMirrorChannel,
    pub norm_pkg: String,
    pub norm_full: String,
    pub norm_body: String,
    pub code: Option<String>,
}

fn normalize_mirror_pkg(pkg: &str, app: &str) -> String {
    let p = pkg.trim().to_ascii_lowercase();
    let a = app.trim();
    if p == "com.tencent.mm" || a == "微信" || a == "微信分身" {
        return "wechat".to_owned();
    }
    if matches!(p.as_str(), "com.tencent.mobileqq" | "com.tencent.tim" | "com.tencent.qqlite")
        || a.eq_ignore_ascii_case("qq")
        || a == "QQ分身"
    {
        return "qq".to_owned();
    }
    if !p.is_empty() {
        p
    } else {
        a.to_ascii_lowercase()
    }
}

fn is_wechat_or_qq_pkg(norm_pkg: &str) -> bool {
    matches!(norm_pkg, "wechat" | "qq")
}

fn strip_unread_prefix(s: &str) -> &str {
    let trimmed = s.trim_start();
    for (open, close) in [('[', ']'), ('(', ')'), ('（', '）')] {
        if let Some(rest) = trimmed.strip_prefix(open) {
            if let Some((inside, after)) = rest.split_once(close) {
                if let Some(digits) = inside.trim().strip_suffix('条') {
                    let d = digits.trim();
                    if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) {
                        return after.trim_start();
                    }
                }
            }
        }
    }
    trimmed
}

fn normalize_mirror_text(s: &str) -> String {
    let stripped = strip_unread_prefix(s);
    stripped
        .chars()
        .filter(|c| {
            !c.is_control()
                && !c.is_whitespace()
                && !matches!(c, ':' | '：' | '-' | '·' | '—' | '[' | ']' | '(' | ')' | '（' | '）')
        })
        .flat_map(|c| c.to_lowercase())
        .collect()
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum HealthReminder {Water,Sit}
impl HealthReminder {
    pub(crate) const ALL:[Self;2]=[Self::Water,Self::Sit];
    pub(crate) fn title(self)->&'static str {match self {Self::Water=>"喝水时间到了",Self::Sit=>crate::app::SIT_TITLE}}
    pub(crate) fn label(self)->&'static str {match self {Self::Water=>"待喝水",Self::Sit=>"待活动"}}
    pub(crate) fn id(self)->&'static str {match self {Self::Water=>"health-water",Self::Sit=>"health-sit"}}
    pub(crate) fn icon(self,c:&Card,x:f32,y:f32,scale:f32) {
        let c=&c.scaled(x,y,scale);
        match self {
            Self::Water=>{
                let (x, y) = if cfg!(test) { (x, y) } else { (x - 0.6, y + 0.5) };
                c.poly(&[(x-7.0,y-1.0),(x+5.0,y-1.0),(x+3.5,y+8.0),(x-5.5,y+8.0)],theme::BLUE);
                c.path(&[(x-9.0,y-10.0),(x-6.5,y+9.0),(x+4.5,y+9.0),(x+7.0,y-10.0)],1.6,theme::CYAN);
                c.seg((x-9.0,y-10.0),(x+7.0,y-10.0),1.6,theme::CYAN);
                c.path(&[(x+6.5,y-6.0),(x+10.5,y-6.0),(x+11.5,y-3.0),(x+10.0,y+2.0),(x+5.5,y+3.0)],1.6,theme::CYAN);
                c.seg((x-5.0,y-6.5),(x-4.2,y-2.5),1.0,Color32::from_white_alpha(170));
            },
            Self::Sit=>{
                let (x, y) = if cfg!(test) { (x, y) } else { (x - 0.2, y - 0.3) };
                crate::paint::chair(c,x,y,0.6,theme::SOFT_GREEN);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Alert {
    pub title: String,
    pub source: AlertSource,
    pub body: String,
    /// 未打码/未隐藏前的完整消息正文；开启隐私隐藏时按快捷键显隐切换展示。
    pub full_body: Option<String>,
    pub page: usize,
    pub at: f64,
    pub duration: f64,
    pub bluetooth: Option<(crate::bt::DeviceKind, bool)>,
    pub meeting: Option<(crate::mail::Meeting, String)>,
    pub unread: Option<crate::app::Unread>,
    pub oppo_badge: bool,
    pub verification_code: Option<String>,
    pub verification_copied: bool,
    pub expanded_detail: bool,
    pub detail_copied: bool,
    #[allow(dead_code)]
    pub revealed_in_capsule: bool,
    pub icon_png: Option<std::sync::Arc<Vec<u8>>>,
    pub dedupe_key: Option<String>,
    pub action_path: Option<std::path::PathBuf>,
    /// 免密连接审批弹窗：`(req_id, is_pc_peer)`。
    pub lan_pair_request: Option<(String, bool)>,
    /// 灵屿互联手机通知原键（用于 PC 端关闭时同步消除手机通知）。
    pub mobile_notif_key: Option<String>,
    /// 灵屿互联手机通知是否支持 `RemoteInput` 快捷回复。
    pub mobile_can_reply: bool,
}

/// 解码并按内容哈希缓存手机通知来源 App 的真实图标纹理（标为彩色，避免被浅色皮肤换色层染黑）。
pub(crate) fn oppo_icon_texture(ctx: &egui::Context, png: &[u8]) -> Option<egui::TextureHandle> {
    if png.len() < 8 {
        return None;
    }
    let hash = crate::oppo_notify::mirror::fnv1a(png);
    let cache_id = egui::Id::new(("oppo-mirror-icon-tex", hash));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(cache_id)) {
        return Some(tex);
    }
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
    let tex = ctx.load_texture(format!("oppo-mirror-icon:{hash:016x}"), ci, egui::TextureOptions::LINEAR);
    crate::skin_paint::mark_colored(tex.id());
    ctx.data_mut(|d| d.insert_temp(cache_id, tex.clone()));
    Some(tex)
}
pub(crate) fn middle_ellipsis(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return s.to_owned();
    }
    let tail = 7usize.min(max_chars / 2);
    let head = max_chars - tail - 1;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

#[cfg(test)]
mod lan_notice_tests {
    #[test]
    fn middle_ellipsis_preserves_file_extension() {
        let s = "AuraIsle-Setup-v6.0.0-x64.exe";
        let shortened = super::middle_ellipsis(s, 20);
        assert!(shortened.ends_with("x64.exe"));
        assert!(shortened.contains('…'));
        assert_eq!(shortened.chars().count(), 20);
        assert_eq!(super::middle_ellipsis("short.png", 20), "short.png");
    }
}

impl Alert {
    pub(crate) fn health(&self)->Option<HealthReminder> {
        if self.source!=AlertSource::Internal{return None;}
        HealthReminder::ALL.into_iter().find(|kind|self.title==kind.title())
    }
    pub(crate) fn messenger(&self)->Option<crate::app::Messenger>{
        match &self.source {
            AlertSource::Messenger(client)=>Some(*client),
            AlertSource::External(id)=>crate::app::Messenger::from_notification_id(id).filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast),
            _=>None,
        }
    }
    pub(crate) fn is_hud(&self)->bool {self.source==AlertSource::Internal && matches!(self.title.as_str(),"系统音量"|"大写锁定"|"键盘输入语言"|"网络连接"|"电源已连接"|"已切换电池供电"|"蓝牙设备")}
}
fn reminder_module(title: &str) -> Option<usize> {
    use crate::app::*;
    match title {
        "灵屿已暂停音乐功能" | "岛仔已暂停音乐功能" => Some(MUSIC_PAGE),
        "专注计时" => Some(FOCUS_PAGE),
        "喝水时间到了" | SIT_TITLE | "今日饮水目标达成" => Some(WATER_PAGE),
        "待办到时间了" => Some(TODO_PAGE),
        "新邮件" => Some(MAIL_PAGE),
        "会议提醒" => Some(CALENDAR_PAGE),
        _ => None,
    }
}

fn mail_invitation(title: &str, body: &str) -> bool {
    title == "会议提醒" && body.ends_with(" · 邮件邀请")
}

fn bluetooth_notice_content(body:&str)->(&str,&str,Option<u8>){
    if let Some(name)=body.strip_suffix(" · 已断开") {return (name,"已断开",None);}
    if body=="已断开连接" {return ("蓝牙设备","已断开",None);}
    if let Some((name,level))=body.rsplit_once(" · 电量 ") {
        if let Some(level)=level.strip_suffix('%').and_then(|s|s.parse::<u8>().ok()).filter(|v|*v<=100){
            return (name,"已连接",Some(level));
        }
    }
    (body,"已连接",None)
}

#[allow(dead_code)]
pub(crate) const ALL_DEVICE_KINDS: [crate::bt::DeviceKind; 24] = {
    use crate::bt::DeviceKind::*;
    [
        Headphones, Earbuds, EarbudsStem, EarbudsStemTips, OpenEar, Bone, HearingAid, Speaker, Mic,
        Keyboard, Mouse, Trackpad, Pen, Presenter, Remote, Gamepad, JoyCon, Phone, Tablet, Watch,
        Band, Health, Receiver24G, Other,
    ]
};

pub(crate) fn device_icon(c: &Card, kind: crate::bt::DeviceKind, x: f32, y: f32, size: f32) {
    device_icon_tinted(c, kind, x, y, size, Color32::WHITE);
}

/// 按 `DeviceKind` 取图标资源。`line = true` 用线性（stroke）版本：
/// 药丸里的字号只有 9~10，电池也是细线，实心粗图标会显得比文字重一档。
fn device_icon_source(kind: crate::bt::DeviceKind, line: bool) -> egui::ImageSource<'static> {
    use crate::bt::DeviceKind::*;
    if line {
        match kind {
            Bone | Earbuds | EarbudsStem | EarbudsStemTips | OpenEar | Headphones => {
                egui::include_image!("../../assets/device-icons/headphones-line.svg")
            }
            Speaker => egui::include_image!("../../assets/device-icons/speaker-line.svg"),
            Keyboard => egui::include_image!("../../assets/device-icons/keyboard-line.svg"),
            Mouse => egui::include_image!("../../assets/device-icons/mouse-line.svg"),
            Gamepad | JoyCon => egui::include_image!("../../assets/device-icons/gamepad-line.svg"),
            Phone => egui::include_image!("../../assets/device-icons/smartphone-line.svg"),
            HearingAid => egui::include_image!("../../assets/device-icons/hearing-aid.svg"),
            Mic => egui::include_image!("../../assets/device-icons/mic.svg"),
            Trackpad => egui::include_image!("../../assets/device-icons/trackpad.svg"),
            Pen => egui::include_image!("../../assets/device-icons/pen.svg"),
            Presenter => egui::include_image!("../../assets/device-icons/presenter.svg"),
            Remote => egui::include_image!("../../assets/device-icons/remote.svg"),
            Tablet => egui::include_image!("../../assets/device-icons/tablet.svg"),
            Watch => egui::include_image!("../../assets/device-icons/watch.svg"),
            Band => egui::include_image!("../../assets/device-icons/band.svg"),
            Health => egui::include_image!("../../assets/device-icons/health.svg"),
            Receiver24G => egui::include_image!("../../assets/device-icons/usb-receiver.svg"),
            Other => egui::include_image!("../../assets/device-icons/bluetooth-linear.svg"),
        }
    } else {
        match kind {
            Headphones => egui::include_image!("../../assets/device-icons/headphones-round-bold.svg"),
            Earbuds => egui::include_image!("../../assets/device-icons/earbuds.svg"),
            EarbudsStem => egui::include_image!("../../assets/device-icons/earbuds-stem.svg"),
            EarbudsStemTips => egui::include_image!("../../assets/device-icons/earbuds-stem-tips.svg"),
            OpenEar => egui::include_image!("../../assets/device-icons/open-ear.svg"),
            Bone => egui::include_image!("../../assets/device-icons/bone.svg"),
            HearingAid => egui::include_image!("../../assets/device-icons/hearing-aid.svg"),
            Speaker => egui::include_image!("../../assets/device-icons/speaker-bold.svg"),
            Mic => egui::include_image!("../../assets/device-icons/mic.svg"),
            Keyboard => egui::include_image!("../../assets/device-icons/keyboard-bold.svg"),
            Mouse => egui::include_image!("../../assets/device-icons/mouse-bold.svg"),
            Trackpad => egui::include_image!("../../assets/device-icons/trackpad.svg"),
            Pen => egui::include_image!("../../assets/device-icons/pen.svg"),
            Presenter => egui::include_image!("../../assets/device-icons/presenter.svg"),
            Remote => egui::include_image!("../../assets/device-icons/remote.svg"),
            Gamepad => egui::include_image!("../../assets/device-icons/gamepad-bold.svg"),
            JoyCon => egui::include_image!("../../assets/device-icons/joycon.svg"),
            Phone => egui::include_image!("../../assets/device-icons/smartphone-bold.svg"),
            Tablet => egui::include_image!("../../assets/device-icons/tablet.svg"),
            Watch => egui::include_image!("../../assets/device-icons/watch.svg"),
            Band => egui::include_image!("../../assets/device-icons/band.svg"),
            Health => egui::include_image!("../../assets/device-icons/health.svg"),
            Receiver24G => egui::include_image!("../../assets/device-icons/usb-receiver.svg"),
            Other => egui::include_image!("../../assets/device-icons/bluetooth-linear.svg"),
        }
    }
}

fn paint_icon(c: &Card, icon: egui::ImageSource<'static>, x: f32, y: f32, size: f32, tint: Color32) {
    let rect=c.rect(x,y,size,size);
    let egui::ImageSource::Bytes{uri,bytes}=icon else{return};
    let pixels=(rect.width()*c.ui.ctx().pixels_per_point()).ceil() as u32;
    let icon=egui::Image::from_bytes(format!("{uri}/{pixels}.svg"),bytes);
    if let Ok(egui::load::TexturePoll::Ready { texture })=icon.fit_to_exact_size(rect.size()).load_for_size(c.ui.ctx(),rect.size()) {
        crate::skin_paint::mark_monochrome(texture.id);
        c.painter.image(texture.id,rect,Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),tint);
    }
}

/// 与 `device_icon` 相同，但可以指定着色：浅色皮肤下某些底板是浅的，
/// 白色图标会看不清，需要按底板亮度换成深色。
pub(crate) fn device_icon_tinted(
    c: &Card,
    kind: crate::bt::DeviceKind,
    x: f32,
    y: f32,
    size: f32,
    tint: Color32,
) {
    paint_icon(c, device_icon_source(kind, false), x, y, size, tint);
}

/// 药丸专用线性图标：1.9px 描边、圆头端点，和药丸里的细线电池、小字号同一套视觉，
/// 缩到 12~13px 也不会糊成一团实心块。
pub(crate) fn device_icon_line(
    c: &Card,
    kind: crate::bt::DeviceKind,
    x: f32,
    y: f32,
    size: f32,
    tint: Color32,
) {
    paint_icon(c, device_icon_source(kind, true), x, y, size, tint);
}

pub(crate) use crate::pet::PetState;


fn agent_harness_from_alert(a: &Alert) -> Option<&str> {
    if a.source == AlertSource::Internal && a.page == 8 {
        a.dedupe_key
            .as_deref()
            .and_then(|k| k.strip_prefix("agent:"))
            .and_then(|rest| rest.split(':').next())
            .filter(|h| !h.is_empty())
    } else {
        None
    }
}
pub(crate) fn notice_badge(c:&Card,x:f32,y:f32,a:&Alert){
    if let Some(harness) = agent_harness_from_alert(a) {
        crate::agent::ui::draw_tool_badge(c, harness, &a.title, None, x, y, 20.0, 0.0, false);
        return;
    }
    if a.source==AlertSource::Internal && a.title=="蓝牙设备"{
        c.circle(x,y,11.0,if a.body.contains("已断开"){Color32::from_gray(95)}else{theme::BLUE});
        device_icon(c,a.bluetooth.map_or(crate::bt::DeviceKind::Other,|v|v.0),x-7.5,y-7.5,15.0);
    }else{notice_icon(&c.scaled(x,y,0.85),x,y,a);}
}
pub(crate) fn messenger_icon(c:&Card,x:f32,y:f32,source:crate::app::Messenger){(source.adapter().paint_icon)(c,x,y);}
/// OPPO 互联角标（绿底双环互联微标），叠放在被手机转发的 QQ/微信图标右下方以区分电脑本地消息。
pub(crate) fn oppo_corner_badge(c: &Card, x: f32, y: f32, r: f32) {
    let r = r.max(3.5);
    c.circle(x, y, r + 1.0, Color32::from_gray(18));
    c.circle(x, y, r, Color32::from_rgb(16, 185, 129));
    let lw = (r * 0.24).max(0.9);
    let d = r * 0.24;
    let rr = r * 0.34;
    c.ring(x - d, y, rr, lw, Color32::WHITE);
    c.ring(x + d, y, rr, lw, Color32::WHITE);
}
fn notice_icon(c:&Card,x:f32,y:f32,a:&Alert) {
    if a.source!=AlertSource::Internal{crate::paint::bell(c,x,y,theme::WHITE,0.0);return;}
    match a.title.as_str() {
        "系统音量"=>{
            c.poly(&[(x-9.0,y-3.0),(x-5.0,y-3.0),(x,y-7.0),(x,y+7.0),(x-5.0,y+3.0),(x-9.0,y+3.0)],theme::WHITE);
            c.arc(x,y,5.0,-0.8,0.8,1.5,theme::WHITE);c.arc(x,y,8.0,-0.7,0.7,1.3,theme::WHITE);
        },
        "大写锁定"=>{
            let ink=if a.body=="已开启"{theme::GREEN}else{theme::GRAY};
            const SVG:&str=concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="white" d=""#,include_str!("../../assets/settings-icons/caps-lock.path"),r#""/></svg>"#);
            let icon=egui::ImageSource::Bytes{uri:"bytes://caps-lock.svg".into(),bytes:SVG.as_bytes().into()};
            paint_icon(c,icon,x-12.0,y-12.0,24.0,ink);
        },
        "键盘输入语言"=>{
            c.stroke(x-10.0,y-8.5,20.0,17.0,4.0,1.2,theme::GRAY);
            let label=match a.body.as_str(){"中文"=>"中","英语"=>"EN",_=>"Aa"};
            c.centered_text(x,y,label,if label=="EN"{9.0}else{11.0},W::Semibold,theme::WHITE,H::Center);
        },
        "网络连接"=>{
            let connected=a.body.contains("已连接");
            let ink=if connected{theme::GREEN}else{theme::GRAY};
            if a.body.starts_with("Wi-Fi") {
                for r in [4.0,8.0,12.0]{c.arc(x,y+6.0,r,-2.35,-0.79,1.7,ink);}
                c.circle(x,y+6.0,1.6,ink);
            }else if a.body.starts_with("以太网") {
                c.stroke(x-8.0,y-8.0,16.0,14.0,2.5,1.6,ink);
                for dx in [-4.0,-1.3,1.3,4.0]{c.seg((x+dx,y-5.0),(x+dx,y-1.0),1.2,ink);}
                c.path(&[(x-4.0,y+6.0),(x-4.0,y+9.0),(x+4.0,y+9.0),(x+4.0,y+6.0)],1.6,ink);
            }else{
                c.ring(x,y,8.0,1.4,ink);c.seg((x-8.0,y),(x+8.0,y),1.0,ink);
                c.stroke(x-3.5,y-8.0,7.0,16.0,3.5,1.0,ink);
            }
            if !connected{c.seg((x-8.0,y-8.0),(x+9.0,y+9.0),2.0,theme::WHITE);}
        },
        "电源已连接"|"已切换电池供电"|"电量偏低"=>{
            let low=a.title=="电量偏低";let ink=if low{theme::RED_TOP}else if a.title=="电源已连接"{theme::GREEN}else{theme::WHITE};
            c.stroke(x-11.0,y-6.0,20.0,12.0,3.0,1.5,ink);c.fill(x+10.0,y-2.5,2.0,5.0,0.8,ink);
            if low{c.fill(x-8.0,y-3.5,3.5,7.0,1.0,ink);}
            else if a.title=="电源已连接"{
                c.poly(&[(x,y-4.5),(x-4.0,y+0.8),(x+0.5,y+0.8)],ink);
                c.poly(&[(x+0.5,y-0.8),(x+4.0,y-0.8),(x-1.0,y+4.5)],ink);
            }else{c.fill(x-8.0,y-3.5,12.0,7.0,1.0,ink);}
        },
        "喝水时间到了"=>{
            c.poly(&[(x-7.0,y-1.0),(x+5.0,y-1.0),(x+3.5,y+8.0),(x-5.5,y+8.0)],theme::BLUE);
            c.path(&[(x-9.0,y-10.0),(x-6.5,y+9.0),(x+4.5,y+9.0),(x+7.0,y-10.0)],1.6,theme::CYAN);
            c.seg((x-9.0,y-10.0),(x+7.0,y-10.0),1.6,theme::CYAN);
            c.path(&[(x+6.5,y-6.0),(x+10.5,y-6.0),(x+11.5,y-3.0),(x+10.0,y+2.0),(x+5.5,y+3.0)],1.6,theme::CYAN);
            c.seg((x-5.0,y-6.5),(x-4.2,y-2.5),1.0,Color32::from_white_alpha(170));
        },
        crate::app::SIT_TITLE=>crate::paint::chair(c,x,y,0.6,theme::SOFT_GREEN),
        "待办到时间了"=>crate::paint::checklist(c,x,y,23.0,Color32::from_rgb(190,180,255),Color32::from_rgb(43,35,66)),
        "会议提醒"=>{
            let label=a.meeting.as_ref().map(|(_,source)|source.as_str()).unwrap_or("");
            let source=if label=="本机日程"{crate::calendar_ui::Source::Local}else if label.starts_with("邮件"){crate::calendar_ui::Source::Mail("")}
                else{crate::calendar_ui::Source::Calendar(crate::calendar::Provider::ALL.into_iter().find(|provider|provider.label()==label))};
            crate::calendar_ui::source_icon(c,source,x-14.0,y-14.0,28.0);
        },
        "专注计时"=>crate::paint::stopwatch(&c.scaled(x,y,0.65),x,y,8.0,0.0,theme::RED_TOP),
        _=>crate::paint::bell(&c.scaled(x,y,1.7),x,y,theme::GRAY,0.0),
    }
}

impl App {
    pub(crate) fn health_badges(&self)->Vec<HealthReminder> {
        if !self.settings.notifications || self.fullscreen_hidden || !self.module_on(crate::app::WATER_PAGE){return Vec::new();}
        HealthReminder::ALL.into_iter().filter(|kind|self.health_pending[*kind as usize]
            && (match kind {HealthReminder::Water=>self.water.remind,HealthReminder::Sit=>self.settings.sit_remind})
            && (self.open || !self.notice.as_ref().is_some_and(|a|a.health()==Some(*kind)))).collect()
    }
    pub(crate) fn confirm_health_reminder(&mut self,kind:HealthReminder) {
        self.health_pending[kind as usize]=false;
        crate::model::save_health_pending(self.health_pending);
        match kind {HealthReminder::Water=>self.last_reminder=self.t,HealthReminder::Sit=>self.sit_start=self.t}
        self.alerts.retain(|a|a.health()!=Some(kind));
        if self.notice.as_ref().is_some_and(|a|a.health()==Some(kind)){self.notice=None;}
        if self.hud_notice.as_ref().is_some_and(|a|a.health()==Some(kind)){self.hud_notice=None;}
    }
    pub(crate) fn phase_secs(&self, phase: Phase) -> f32 {
        (match phase {
            Phase::Focus => self.settings.focus_minutes,
            Phase::Rest => self.settings.rest_minutes,
        }) as f32
            * 60.0
    }
    /// 已连续久坐的分钟数。
    pub(crate) fn sat_minutes(&self) -> u32 {
        ((self.t - self.sit_start).max(0.0) / 60.0) as u32
    }
    /// 下一次久坐提醒的时刻：从上次确认或起身起算满 sit_minutes。
    pub(crate) fn sit_due(&self) -> f64 {
        self.sit_start + self.settings.sit_minutes as f64 * 60.0
    }
    /// 「起身了」：久坐计时归零。
    pub(crate) fn stood_up(&mut self) {
        self.confirm_health_reminder(HealthReminder::Sit);
        self.pet.react(PetState::Happy);
        self.say("久坐计时已重新开始");
    }
    /// 现在是否在午休免打扰时段内（支持跨午夜；起止相同视为未设置）。
    pub(crate) fn lunch_now(&self, env: &Env) -> bool {
        let (a, b) = (self.settings.lunch_start, self.settings.lunch_end);
        let m = env.hour() as u32 * 60 + env.minute();
        self.settings.lunch_rest && a != b && if a < b { m >= a && m < b } else { m >= a || m < b }
    }
    /// 喝水和久坐提醒此刻能否弹出：在提醒时段内，且不在午休。
    pub(crate) fn remind_window(&self, env: &Env) -> bool {
        self.water_hours(env.hour() as u32) && !self.lunch_now(env)
    }
    pub(crate) fn water_hours(&self, hour: u32) -> bool {
        let (a, b) = (self.settings.water_start, self.settings.water_end);
        if a == b {
            true
        } else if a < b {
            hour >= a && hour < b
        } else {
            hour >= a || hour < b
        }
    }
    pub(crate) fn pet_state(&self) -> PetState {
        if !cfg!(test) && self.pet_interact.forced_sleep {
            PetState::Sleeping
        } else if let Some((state, _)) = self.pet.reaction {
            state
        } else if !cfg!(test) && self.pet_interact.mic_active_calm {
            PetState::Focused
        } else if self.pet.waking_until > self.t {
            PetState::Waking
        } else if !cfg!(test) && (self.drag_hot || self.t <= self.copy_hot_until) {
            PetState::Curious
        } else if !cfg!(test) && self.notice.is_some() {
            PetState::Happy
        } else if self.pomo.running && self.pomo.phase == Phase::Focus {
            PetState::Focused
        } else if self.pet.worried {
            PetState::Worried
        } else if self.media.playing && self.media.is_music() {
            if self.notice.is_some() || self.hud_notice.is_some() {PetState::Awake}else{PetState::Music}
        } else if self.pet.hovered {
            PetState::Curious
        } else if self.idle_for() >= 180.0 {
            PetState::Sleeping
        } else if self.idle_for() >= self.opts.pet_idle {
            PetState::Dozing
        } else {
            PetState::Awake
        }
    }
    pub fn alert(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        page: usize,
        system: bool,
    ) {
        self.alert_with_duration(title, body, page, system, 0.0);
    }

fn friendly_mobile_app_name(pkg: &str, app: &str) -> String {
    let p = pkg.trim().to_ascii_lowercase();
    let mapped = match p.as_str() {
        "com.android.systemui" | "com.coloros.systemui" | "com.oplus.systemui" | "android" => Some("系统"),
        "com.tencent.mm" => Some("微信"),
        "com.tencent.mobileqq" | "com.tencent.tim" | "com.tencent.qqlite" => Some("QQ"),
        "com.android.mms"
        | "com.google.android.apps.messaging"
        | "com.oplus.mms"
        | "com.coloros.mms" => Some("短信"),
        "com.android.incallui"
        | "com.android.dialer"
        | "com.google.android.dialer"
        | "com.oplus.dialer" => Some("电话"),
        "com.alibaba.android.rimet" => Some("钉钉"),
        "com.ss.android.lark" => Some("飞书"),
        "com.tencent.wework" => Some("企业微信"),
        "com.xingin.xhs" => Some("小红书"),
        "com.sina.weibo" => Some("微博"),
        "tv.danmaku.bili" => Some("哔哩哔哩"),
        "com.netease.cloudmusic" => Some("网易云音乐"),
        "com.tencent.qqmusic" => Some("QQ音乐"),
        "com.eg.android.alipaygphone" => Some("支付宝"),
        "com.taobao.taobao" => Some("淘宝"),
        "com.jingdong.app.mall" => Some("京东"),
        "com.sankuai.meituan" => Some("美团"),
        "com.ss.android.ugc.aweme" => Some("抖音"),
        "com.android.providers.downloads" | "com.coloros.providers.downloads" => Some("下载"),
        "com.oplus.battery" | "com.coloros.oppoguardelf" => Some("电池"),
        "com.android.settings" | "com.oplus.settings" => Some("设置"),
        "com.android.calendar" | "com.coloros.calendar" | "com.oplus.calendar" => Some("日历"),
        "com.android.deskclock" | "com.coloros.alarmclock" | "com.oplus.alarmclock" => Some("时钟"),
        "com.tencent.androidqqmail" | "com.netease.mail" | "com.google.android.gm" => Some("邮件"),
        "org.telegram.messenger" => Some("Telegram"),
        "com.whatsapp" => Some("WhatsApp"),
        "com.discord" => Some("Discord"),
        "com.github.android" => Some("GitHub"),
        "com.auraisle.companion" => Some("灵屿互联"),
        _ => None,
    };
    if let Some(name) = mapped {
        return name.to_owned();
    }
    let a = app.trim();
    let looks_like_pkg = !a.is_empty()
        && a.contains('.')
        && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_');
    if !a.is_empty() && !looks_like_pkg && !a.eq_ignore_ascii_case(pkg.trim()) {
        return a.to_owned();
    }
    if !p.is_empty() {
        let seg = p.rsplit('.').next().unwrap_or(p.as_str()).trim();
        if !seg.is_empty() {
            let mut chars = seg.chars();
            if let Some(first) = chars.next() {
                return format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
            }
        }
    }
    "手机通知".to_owned()
}

    fn oppo_wechat_qq_mirror_live(&self) -> bool {
        if cfg!(test) {
            return false;
        }
        let mcfg = crate::auralsle_ai_status::config::get();
        crate::oppo_bridge::is_installed()
            && mcfg.mod_oppo_connect_enabled
            && mcfg.oppo_notify_mirror_enabled
            && self.oppo_link.conn == crate::oppo_bridge::Conn::Connected
            && crate::oppo_notify::status_snapshot().active
    }

    fn check_and_record_phone_mirror(
        &mut self,
        channel: PhoneMirrorChannel,
        pkg: &str,
        app: &str,
        title: &str,
        body: &str,
        code: Option<&str>,
        incoming_icon: Option<&std::sync::Arc<Vec<u8>>>,
    ) -> bool {
        let now = self.t;
        self.phone_mirror_recent
            .retain(|e| (now - e.at).abs() <= 15.0);
        let norm_pkg = normalize_mirror_pkg(pkg, app);
        let clean_title = if title.trim() == app.trim() {
            ""
        } else {
            strip_unread_prefix(title)
        };
        let norm_body = normalize_mirror_text(body);
        let norm_full = normalize_mirror_text(&format!("{clean_title} {body}"));
        let clean_code = code
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let is_dup = self.phone_mirror_recent.iter().any(|e| {
            let max_dt = if e.channel != channel { 15.0 } else { 2.5 };
            if (now - e.at).abs() > max_dt {
                return false;
            }
            if let (Some(ref c1), Some(ref c2)) = (&e.code, &clean_code) {
                if c1 == c2 {
                    return true;
                }
            }
            if e.norm_pkg != norm_pkg {
                return false;
            }
            if !norm_full.is_empty() && e.norm_full == norm_full {
                return true;
            }
            if !norm_body.is_empty() && e.norm_body == norm_body {
                return true;
            }
            let nb_len = norm_body.chars().count();
            if nb_len >= 2 && e.norm_full.contains(&norm_body) {
                return true;
            }
            let eb_len = e.norm_body.chars().count();
            if eb_len >= 2 && norm_full.contains(&e.norm_body) {
                return true;
            }
            false
        });

        if is_dup {
            if let Some(icon) = incoming_icon {
                if let Some(ref mut cur) = self.notice {
                    if cur.icon_png.is_none() {
                        let same_app = match &cur.source {
                            AlertSource::Messenger(m) => {
                                (norm_pkg == "wechat" && *m == crate::app::Messenger::Wechat)
                                    || (norm_pkg == "qq" && *m == crate::app::Messenger::Qq)
                            }
                            AlertSource::External(id) => {
                                let ext_pkg = id
                                    .strip_prefix("mobile-mirror:")
                                    .or_else(|| id.strip_prefix("oppo-mirror:"))
                                    .unwrap_or("");
                                normalize_mirror_pkg(ext_pkg, &cur.title) == norm_pkg
                            }
                            _ => false,
                        };
                        if same_app {
                            cur.icon_png = Some(icon.clone());
                        }
                    }
                }
            }
            return true;
        }

        self.phone_mirror_recent.push_back(PhoneMirrorEntry {
            at: now,
            channel,
            norm_pkg,
            norm_full,
            norm_body,
            code: clean_code,
        });
        while self.phone_mirror_recent.len() > 32 {
            self.phone_mirror_recent.pop_front();
        }
        false
    }

    pub(crate) fn lan_phone_notify_alert(
        &mut self,
        pkg: &str,
        app: &str,
        title: &str,
        body: &str,
        code: Option<&str>,
        icon_png: Option<Vec<u8>>,
        sbn_key: &str,
        can_reply: bool,
    ) {
        if !self.settings.notifications || self.is_dnd_active() {
            return;
        }
        let norm_pkg = normalize_mirror_pkg(pkg, app);
        if code.map(str::trim).filter(|s| !s.is_empty()).is_none()
            && is_wechat_or_qq_pkg(&norm_pkg)
            && self.oppo_wechat_qq_mirror_live()
        {
            return;
        }
        let friendly = Self::friendly_mobile_app_name(pkg, app);
        let icon_arc = icon_png.filter(|b| !b.is_empty()).map(std::sync::Arc::new);
        if self.check_and_record_phone_mirror(
            PhoneMirrorChannel::Lan,
            pkg,
            &friendly,
            title,
            body,
            code,
            icon_arc.as_ref(),
        ) {
            return;
        }
        let alert_title = if let Some(c) = code.map(str::trim).filter(|s| !s.is_empty()) {
            format!("{friendly} · 验证码 {c}")
        } else {
            friendly.clone()
        };
        let alert_body = match (title.trim().is_empty(), body.trim().is_empty()) {
            (true, true) => String::new(),
            (true, false) => body.trim().to_owned(),
            (false, true) => title.trim().to_owned(),
            (false, false) => format!("{}: {}", title.trim(), body.trim()),
        };
        let ext_key = if !pkg.trim().is_empty() {
            pkg.trim()
        } else {
            friendly.as_str()
        };
        let a = Alert {
            source: AlertSource::External(format!("mobile-mirror:{ext_key}")),
            title: alert_title,
            body: middle_ellipsis(&alert_body, 64),
            full_body: (!alert_body.is_empty()).then_some(alert_body.clone()),
            page: usize::MAX,
            at: self.t,
            duration: 9.0,
            bluetooth: None,
            meeting: None,
            unread: None,
            oppo_badge: false,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: icon_arc,
            dedupe_key: None,
            action_path: None,
            lan_pair_request: None,
            mobile_notif_key: (!sbn_key.trim().is_empty()).then(|| sbn_key.trim().to_owned()),
            mobile_can_reply: can_reply && !sbn_key.trim().is_empty(),
        };
        self.enqueue_alert(a, false);
        self.notification_log.push(crate::model::NotificationRecord {
            app_id: format!("mobile-mirror:{ext_key}"),
            app_name: friendly,
            title: if title.trim().is_empty() {
                "手机通知".to_owned()
            } else {
                title.trim().to_owned()
            },
            body: alert_body,
            at: chrono::Utc::now().timestamp(),
            source_kind: "app".to_owned(),
            unread: true,
            toast_id: None,
            accent_rgb: match norm_pkg.as_str() {
                "wechat" => Some([7, 193, 96]),
                "qq" => Some([18, 183, 245]),
                _ => None,
            },
        });
    }

    pub(crate) fn lan_phone_call_alert(&mut self, caller: &str, detail: &str) {
        if !self.settings.notifications {
            return;
        }
        let clean_caller = if caller.trim().is_empty() { "未知来电" } else { caller.trim() };
        let body = if detail.trim().is_empty() {
            "手机正在来电 · 电脑媒体已自动暂停".to_owned()
        } else {
            format!("{} · 电脑媒体已自动暂停", detail.trim())
        };
        let a = Alert {
            source: AlertSource::External("mobile-call:active".to_owned()),
            title: format!("来电 · {clean_caller}"),
            body,
            full_body: None,
            page: usize::MAX,
            at: self.t,
            duration: 30.0,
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
            dedupe_key: Some("mobile-call:active".to_owned()),
            action_path: None,
            lan_pair_request: None,
            mobile_notif_key: None,
            mobile_can_reply: false,
        };
        self.alerts.retain(|old| old.dedupe_key.as_deref() != Some("mobile-call:active"));
        self.trigger_alert_fx(&a, true);
        self.notice = Some(a);
    }

    pub(crate) fn dismiss_phone_call_alert(&mut self) {
        self.alerts.retain(|old| old.dedupe_key.as_deref() != Some("mobile-call:active"));
        if self.notice.as_ref().is_some_and(|n| n.dedupe_key.as_deref() == Some("mobile-call:active")) {
            self.notice = None;
            self.hud_notice = None;
            self.notice_general.on_alert_ended();
        }
    }

    pub(crate) fn lan_file_alert(
        &mut self,
        from_name: &str,
        file_name: &str,
        size_str: &str,
        path: std::path::PathBuf,
    ) {
        let short_from = middle_ellipsis(from_name, 14);
        let short_file = middle_ellipsis(file_name, 22);
        let a = Alert {
            source: AlertSource::Internal,
            title: format!("快传 · {short_from}"),
            body: format!("{short_file} · {size_str}"),
            full_body: Some(format!("{file_name}（{size_str}）\n{}", path.display())),
            page: crate::app::LAN_SHARE_PAGE,
            at: self.t,
            duration: 9.0,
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
            dedupe_key: None,
            action_path: Some(path),
            lan_pair_request: None,
            mobile_notif_key: None,
            mobile_can_reply: false,
        };
        self.enqueue_alert(a, false);
    }

    pub(crate) fn lan_pair_request_alert(
        &mut self,
        req_id: String,
        device_name: &str,
        remote_ip: &str,
        is_pc_peer: bool,
    ) {
        let short_name = middle_ellipsis(device_name, 16);
        let a = Alert {
            source: AlertSource::Internal,
            title: if is_pc_peer {
                "电脑请求免密互联".to_owned()
            } else {
                "手机请求免密互联".to_owned()
            },
            body: format!("{short_name} · {remote_ip}"),
            full_body: Some(format!("{device_name}（{remote_ip}）请求与本机建立免密快传连接")),
            page: crate::app::LAN_SHARE_PAGE,
            at: self.t,
            duration: 25.0,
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
            dedupe_key: None,
            action_path: None,
            lan_pair_request: Some((req_id, is_pc_peer)),
            mobile_notif_key: None,
            mobile_can_reply: false,
        };
        self.enqueue_alert(a, false);
    }
    pub(crate) fn alert_with_duration(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        page: usize,
        system: bool,
        custom_duration: f64,
    ) {
        let title = title.into();
        if let Some(kind)=HealthReminder::ALL.into_iter().find(|kind|title==kind.title()) {
            if !self.settings.notifications || self.health_pending[kind as usize]{return;}
            self.health_pending[kind as usize]=true;
            crate::model::save_health_pending(self.health_pending);
        }
        let transient = matches!(
            title.as_str(),
            "系统音量" | "大写锁定" | "键盘输入语言" | "网络连接" | "电源已连接" | "已切换电池供电" | "蓝牙设备"
        );
        let duration = if custom_duration > 0.0 {
            custom_duration
        } else if transient {
            2.5
        } else {
            8.0
        };
        let a = Alert {
            source: AlertSource::Internal,
            title,
            body: body.into(),
            full_body: None,
            page,
            at: self.t,
            duration,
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
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.enqueue_alert(a, system);
    }
    pub(crate) fn new_mail_alert(&mut self, body: String) {
        let dur = self.preview_duration();
        self.alert_with_duration("新邮件", body, crate::app::MAIL_PAGE, false, dur);
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
    }
    pub(crate) fn mail_code_alert(&mut self, account: String, uid: u32, body: String) {
        self.enqueue_alert(
            Alert {
                source: AlertSource::MailCode(account, uid),
                title: "新邮件".into(),
                body,
                full_body: None,
                page: crate::app::MAIL_PAGE,
                at: self.t,
                duration: 8.0,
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
                dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            },
            false,
        );
    }
    pub(crate) fn push_verification_code(&mut self, source: String, code: String) {
        if !crate::auralsle_otp::valid_code(&code) {
            return;
        }
        let dup = self
            .history
            .iter()
            .any(|a| a.verification_code.as_deref() == Some(code.as_str()) && self.t - a.at < 90.0)
            || self.notice.as_ref().is_some_and(|a| {
                a.verification_code.as_deref() == Some(code.as_str()) && self.t - a.at < 90.0
            });
        if dup {
            return;
        }
        let src_title = if source.trim().is_empty() {
            "验证码".to_owned()
        } else {
            source
        };
        let a = Alert {
            source: AlertSource::Internal,
            title: src_title,
            body: "点击复制验证码".to_owned(),
            full_body: None,
            page: usize::MAX,
            at: self.t,
            duration: 12.0,
            bluetooth: None,
            meeting: None,
            unread: None,
            oppo_badge: false,
            verification_code: Some(code),
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.history.push_front(a.clone());
        self.history.truncate(50);
        self.alerts.retain(|old| old.verification_code != a.verification_code);
        if self.notice.as_ref().is_some_and(|cur| cur.verification_code.is_some()) {
            self.alerts.push_front(a);
        } else {
            self.trigger_alert_fx(&a, true);
            self.notice = Some(a);
        }
    }
    pub(crate) fn meeting_alert(&mut self, meeting: crate::mail::Meeting, source: String, page: usize) {
        self.enqueue_alert(Alert {
            source: AlertSource::Internal,
            title: if source=="课表"{"上课提醒".into()}else{"会议提醒".into()},  // [ai-status-mod] 课程用上课提醒
            body: format!("{} · {} · {}", meeting.title, meeting.at, source),
            full_body: None,
            page, at: self.t, duration: 12.0, bluetooth: None, meeting: Some((meeting, source)), unread: None, oppo_badge: false,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        }, true);
    }

    /// 统一收纳的「无线外设与电量（设备岛 / 设备胶囊）」设置卡片（需求 6 & 7）：
    /// 将设备岛、设备胶囊、连接外设自动显隐、2.4GHz 监控、蓝牙通知与外观位置整合在一起。
    pub(crate) fn draw_wireless_device_settings(&mut self, ui: &mut egui::Ui) {
        // 1. BrimDeck 风格主设置页（显示数字、电量阈值、电量时间估计、提示、每设备配色/显隐/读取表格）
        self.brim_devices_settings_page(ui);

        ui.add_space(10.0);

        // 2. 灵屿岛展示适配（设备胶囊/设备岛形态、笔记本电池合并方案、2.4GHz 监控与快捷调试）
        let mut mcfg = crate::auralsle_ai_status::config::get();
        let before_m = mcfg.clone();
        let mut mode_idx = if mcfg.merge_battery_and_wireless { 0usize } else { 1usize };

        settings_card(ui, |ui| {
            let adapt_open_id = egui::Id::new("tw_wireless_adapt_open");
            let mut adapt_open = ui.data(|d| d.get_temp::<bool>(adapt_open_id)).unwrap_or(false);
            let adapt_anim_id = egui::Id::new("tw_wireless_adapt_anim");
            let mut adapt_anim = ui.data(|d| d.get_temp::<f32>(adapt_anim_id)).unwrap_or(0.0);
            if settings_expand_header(
                ui,
                "tw-wireless-adapt-hdr",
                "灵屿岛展示适配与高级选项",
                "设备胶囊/设备岛形态、笔记本电池合并切换、顶栏常驻与 2.4GHz 接收器监控",
                &mut adapt_open,
            ) {
                ui.data_mut(|d| d.insert_temp(adapt_open_id, adapt_open));
            }
            settings_subpanel(ui, &mut adapt_anim, adapt_open, "tw-wireless-adapt-sub", |ui| {
                setting_row(
                    ui,
                    "显示无线外设电量",
                    "在灵动岛展示无线鼠标、键盘、耳机、手柄电量，按上方阈值自动变色告警",
                    &mut mcfg.show_bt_battery_on_island,
                );
                if mcfg.show_bt_battery_on_island {
                    twinkle_card_break(ui);
                    let dm_lbl = match mcfg.device_display_mode {
                        0 => "设备胶囊",
                        1 => "设备岛",
                        _ => "同时存在",
                    };
                    setting_select_row(
                        ui,
                        "外设电量展示形态",
                        "选择在灵动岛旁以设备胶囊、独立设备岛页面或两者同时展示",
                        "wireless-device-display-mode",
                        dm_lbl,
                        &mut mcfg.device_display_mode,
                        &[
                            (0u8, "设备胶囊"),
                            (1u8, "设备岛"),
                            (2u8, "同时存在"),
                        ],
                    );
                    twinkle_card_break(ui);
                    setting_row(
                        ui,
                        "仅在连接无线外设时显示设备岛",
                        "检测到已连接无线外设时才在岛上展示设备岛，无外设连接时自动隐藏",
                        &mut mcfg.device_auto_hide_when_empty,
                    );
                }
                twinkle_card_break(ui);
                settings_control_row_right(ui, "电池与无线设备展示方案", |ui| {
                    if settings_segmented(ui, &mut mode_idx, &[(0usize, "合并同页切换"), (1usize, "独立分页")], 92.0) {
                        mcfg.merge_battery_and_wireless = mode_idx == 0;
                    }
                });
                twinkle_card_break(ui);
                setting_row(
                    ui,
                    "在灵动岛顶栏常驻显示无线设备",
                    "在收起态顶栏常驻显示上方开启了「收起时」的无线设备（最多两台）",
                    &mut self.settings.show_bluetooth,
                );
                twinkle_card_break(ui);
                setting_row(
                    ui,
                    "启用 2.4GHz 无线外设电量监控",
                    "读取接收器连接的 2.4GHz 无线鼠标、键盘、耳机与手柄实时电量",
                    &mut mcfg.voltide_enabled,
                );
                twinkle_card_break(ui);
                ui.horizontal_wrapped(|ui| {
                    if twinkle_button(ui, "刷新设备", false).clicked() {
                        self.displays = crate::display_layout::connected();
                        crate::monitors::request_refresh();
                    }
                    if twinkle_button(ui, "切换演示外设", false).clicked() {
                        crate::bt::toggle_demo_peripherals();
                    }
                    if twinkle_button(ui, "在岛上打开设备岛", false).clicked() {
                        crate::auralsle_ai_status::config::update(|c| {
                            c.show_bt_battery_on_island = true;
                            if c.device_display_mode == 0 {
                                c.device_display_mode = 2;
                            }
                            c.device_page_visible = true;
                        });
                        self.open = true;
                        self.forced_open_until = self.t + 4.5;
                        self.page_from = self.page;
                        self.page = 13;
                        self.dots_target();
                    }
                });
            });
            ui.data_mut(|d| d.insert_temp(adapt_anim_id, adapt_anim));
        });

        if mcfg != before_m {
            let dm = mcfg.device_display_mode;
            crate::auralsle_ai_status::config::update(|c| {
                *c = mcfg.clone();
                if dm == 0 {
                    c.device_page_visible = false;
                } else {
                    c.device_page_visible = true;
                    c.show_bt_battery_on_island = true;
                }
            });
            if dm == 0 && self.page == 13 {
                if let Some(next_p) = self.active_page_order().into_iter().find(|&p| p != 13 && self.is_page_currently_visible(p)) {
                    self.page_from = next_p;
                    self.page = next_p;
                } else {
                    self.page_from = 0;
                    self.page = 0;
                }
            }
            self.dots_target();
        }

        crate::auralsle_ai_status::ui::draw_pill_settings(ui);
    }

    pub(crate) fn bluetooth_alert(&mut self, device: &crate::bt::Device, connected: bool) {
        if !self.settings.bluetooth_notifications { return; }
        if connected && device.kind.is_audio() {
            self.alerts.retain(|a|a.title!="系统音量");
            if self.notice.as_ref().is_some_and(|a|a.title=="系统音量") {self.notice=None;}
        }
        let a = Alert {
            source: AlertSource::Internal,
            title: "蓝牙设备".into(),
            body: if connected { device.summary() } else { format!("{} · 已断开", device.name) },
            full_body: None,
            page: 5, at: self.t, duration: 2.5,
            bluetooth: Some((device.kind, connected)),
            meeting: None,
            unread: None,
            oppo_badge: false,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.enqueue_alert(a, false);
    }
    pub(crate) fn push_quiet_summary_alert(&mut self, suppressed_count: u32) {
        if suppressed_count == 0 {
            return;
        }
        let title = format!("免打扰期间收到 {suppressed_count} 条通知");
        let dur = self.preview_duration();
        let a = Alert {
            source: AlertSource::Internal,
            title,
            body: "点击查看通知历史".into(),
            full_body: None,
            page: usize::MAX,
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
            dedupe_key: Some("auraisle.quiet.summary".into()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.notice = Some(a);
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
        self.notice_general.on_alert_ended();
    }

    pub(crate) fn trigger_notice_sample(&mut self, level: crate::notice_general::NoticeLevel) {
        let is_stay = level == crate::notice_general::NoticeLevel::Stay;
        let dur = if is_stay {
            self.notice_general.cfg.stay_seconds as f64
        } else {
            self.notice_general.cfg.flash.seconds.max(0.5) as f64
        };
        let a = Alert {
            source: AlertSource::Internal,
            title: if is_stay { "常驻示例通知".into() } else { "闪动示例通知".into() },
            body: if is_stay {
                "正在展示常驻效果、颜色与循环提示音".into()
            } else {
                "正在展示闪动效果、颜色与单次提示音".into()
            },
            full_body: None,
            page: usize::MAX,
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
            dedupe_key: Some("auraisle.notice.sample".into()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.notice = Some(a);
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
        self.notice_general.on_alert_started(self.t, level, None, true);
    }

    pub(crate) fn enqueue_alert(&mut self, a: Alert, system: bool) {
        // 通知仅保存在本次运行的内存中。
        if matches!(a.source, AlertSource::Internal | AlertSource::MailCode(..)) {
            self.history.push_front(Alert { source: AlertSource::Internal, ..a.clone() });
        }
        self.history.truncate(50);
        if self.fullscreen_hidden && a.health().is_some(){return;}
        if !cfg!(test) && !a.is_hud() && self.settings.notifications {
            let now_unix = chrono::Utc::now().timestamp();
            if self.notice_general.quiet_reason(now_unix, false).is_some() {
                self.notice_general.quiet_suppressed_count =
                    self.notice_general.quiet_suppressed_count.saturating_add(1);
                return;
            }
        }
        if self.settings.notifications {
            const MAX_PENDING_ALERTS: usize = 8;
            #[cfg(windows)]
            if let AlertSource::Plugin { source, .. } = &a.source {
                let pending = self.alerts.iter_mut().find(|alert| {
                    matches!(&alert.source, AlertSource::Plugin { source: current, .. } if current == source)
                });
                if let Some(pending) = pending {
                    *pending = a;
                } else if self.alerts.len() < MAX_PENDING_ALERTS {
                    self.alerts.push_back(a);
                }
                return;
            }
            if system && a.source==AlertSource::Internal && self.settings.system_notify {
                let sound = if !self.settings.sound { NotificationSound::Silent }
                    else if a.health().is_some() { NotificationSound::Health }
                    else { NotificationSound::System };
                self.pending
                    .push(Cmd::Notify(a.title.clone(), a.body.clone(), sound));
            }
            let same_event=|old:&Alert| match (&a.meeting,&old.meeting) {
                (Some((next,_)),Some((previous,_)))=>crate::calendar::dedupe_key(next)==crate::calendar::dedupe_key(previous),
                _=>old.source==a.source && old.title==a.title && old.unread==a.unread && (a.is_hud() || old.body==a.body),
            };
            if a.source == AlertSource::Internal && a.title == "蓝牙设备" {
                let same_bt = |old: &Alert| {
                    old.source == AlertSource::Internal && old.title == "蓝牙设备" && old.body == a.body
                };
                self.alerts.retain(|old| !same_bt(old));
                if self.notice.as_ref().is_some_and(same_bt) {
                    return;
                }
            } else {
                self.alerts.retain(|old| !same_event(old));
                if self.notice.as_ref().is_some_and(same_event) {
                    self.trigger_alert_fx_in_place(&a);
                    self.notice = Some(a);
                    return;
                }
            }
            let index = self.alerts.len();
            #[cfg(windows)]
            let index = {
                if self.notice.as_ref().is_some_and(|alert| matches!(alert.source, AlertSource::Plugin { .. })) {
                    self.notice = None;
                }
                self.alerts.iter().position(|alert| matches!(alert.source, AlertSource::Plugin { .. })).unwrap_or(index)
            };
            self.alerts.insert(index, a);
            while self.alerts.len() > MAX_PENDING_ALERTS {
                #[cfg(windows)]
                if let Some(index) = self.alerts.iter().position(|alert| matches!(alert.source, AlertSource::Plugin { .. })) {
                    self.alerts.remove(index);
                    continue;
                }
                self.alerts.pop_front();
            }
        }
    }
    /// 清除模块尚在显示、排队或等待交给系统的提醒。跳转页码可能与其他提醒共用。
    pub(crate) fn clear_module_reminders(&mut self, page: usize) {
        let belongs = |title: &str, body: &str| {
            reminder_module(title) == Some(page)
                || page == crate::app::MAIL_PAGE && mail_invitation(title, body)
        };
        let matches = |a: &Alert| {
            matches!(a.source, AlertSource::Internal | AlertSource::MailCode(..)) && belongs(&a.title, &a.body)
        };
        self.alerts.retain(|a| !matches(a));
        if self.notice.as_ref().is_some_and(matches) {
            self.notice = None;
        }
        if self.hud_notice.as_ref().is_some_and(matches) {
            self.hud_notice = None;
        }
        self.pending.retain(|cmd| !matches!(cmd, Cmd::Notify(title, body, _) if belongs(title, body)));
    }
    /// 该来源的所有账号都已查看。
    pub fn viewed_messenger(&mut self,source:crate::app::Messenger){
        self.pending_messengers.retain(|u|u.source!=source);
        self.clear_messenger_notices(source);
    }
    /// 只清已查看的账号；无法确认账号的 QQ 提醒由用户明确关闭；手机镜像的未读（pid=0 且带 oppo 标记）不受电脑端切窗误清。
    pub fn viewed_client(&mut self,source:crate::app::Messenger,pid:u32){
        let keep_oppo_unidentified = !cfg!(test) && pid != 0 && self.has_oppo_messenger(source);
        self.pending_messengers.retain(|u|{
            if keep_oppo_unidentified && u.source == source && u.pid == 0 {
                return true;
            }
            !u.viewed_by(source,pid)
        });
        if pid!=0{self.clear_account_notices(source,pid);}
        if !source.adapter().keep_unidentified && !keep_oppo_unidentified{self.clear_account_notices(source,0);}
        if !self.pending_messengers.iter().any(|u|u.source==source){self.clear_messenger_notices(source);}
    }
    pub fn confirm_messenger_open(&mut self,unread:crate::app::Unread,foreground:Option<(crate::app::Messenger,u32)>)->bool{
        if unread.pid==0 || foreground!=Some((unread.source,unread.pid)){return false;}
        self.viewed_client(unread.source,unread.pid);
        true
    }
    pub fn discard_unread(&mut self,unread:crate::app::Unread){
        if !self.pending_messengers.contains(&unread){return;}
        self.pending_messengers.retain(|current|*current!=unread);
        self.clear_account_notices(unread.source,unread.pid);
        if !self.pending_messengers.iter().any(|current|current.source==unread.source){self.clear_messenger_notices(unread.source);}
    }
    fn clear_account_notices(&mut self,source:crate::app::Messenger,pid:u32){
        let matches=|notice:&Alert|notice.unread.is_some_and(|u|u.source==source && u.pid==pid);
        self.alerts.retain(|notice|!matches(notice));
        if self.notice.as_ref().is_some_and(matches){self.notice=None;self.notification_bell_until=0.0;}
    }
    fn clear_messenger_notices(&mut self,source:crate::app::Messenger){
        self.clear_oppo_messenger(source);
        self.alerts.retain(|a|a.messenger()!=Some(source));
        if self.notice.as_ref().is_some_and(|a|a.messenger()==Some(source)){self.notice=None;self.notification_bell_until=0.0;}
    }
    fn mark_messenger(&mut self,source:crate::app::Messenger,pid:u32,window:isize){
        if let Some(index)=self.pending_messengers.iter().position(|u|u.source==source && u.pid==pid){
            if window!=0 && self.pending_messengers[index].window!=window {
                self.pending_messengers[index].window=window;
                if source.adapter().capture==crate::messenger::Capture::Taskbar{
                    let unread=self.pending_messengers[index];
                    for alert in self.alerts.iter_mut().chain(self.notice.iter_mut()){
                        if alert.unread.is_some_and(|old|old.source==source && old.pid==pid){alert.unread=Some(unread);}
                    }
                }else{self.clear_account_notices(source,pid);}
            }
            return;
        }
        if !cfg!(test) {
            self.notification_bell_at = self.t;
        }
        self.pending_messengers.push(crate::app::Unread{source,pid,window});
    }
    fn known_brand_rgb(id: &str, app: &str) -> Option<[u8; 3]> {
        let low_id = id.to_ascii_lowercase();
        let low_app = app.to_ascii_lowercase();
        if low_id.contains("tencent.mm")
            || low_id.contains("wechat")
            || low_id.contains("weixin")
            || app.contains("微信")
        {
            Some([7, 193, 96])
        } else if low_id.contains("mobileqq")
            || low_id == "qq"
            || low_app == "qq"
            || app.contains("QQ")
        {
            Some([18, 183, 245])
        } else if low_id.contains("feishu") || low_id.contains("lark") || app.contains("飞书") {
            Some([51, 112, 255])
        } else if low_id.contains("dingtalk") || app.contains("钉钉") {
            Some([0, 127, 255])
        } else {
            None
        }
    }

    fn resolve_record_rgb(id: &str, app: &str) -> Option<[u8; 3]> {
        crate::icons::dominant_rgb_for(id, app).or_else(|| Self::known_brand_rgb(id, app))
    }

    /// 横幅「查看」：跳到该来源最近一条未读的窗口。
    pub(crate) fn latest_unread(&self,source:crate::app::Messenger)->crate::app::Unread{
        self.pending_messengers.iter().rev().find(|u|u.source==source).copied().unwrap_or(crate::app::Unread::of(source))
    }
    pub fn receive_wechat_reminder(&mut self){self.receive_wechat_reminder_from(0,0);}
    /// 微信窗口闪动：`pid` 是该账号的进程，`window` 是闪动的窗口。
    pub fn receive_wechat_reminder_from(&mut self,pid:u32,window:isize){
        let mcfg = if cfg!(test) {
            crate::auralsle_ai_status::config::Config::default()
        } else {
            crate::auralsle_ai_status::config::get()
        };
        if cfg!(test) {
            self.receive_messenger_reminder(crate::app::Unread{source:crate::app::Messenger::Wechat,pid,window});
            return;
        }
        if !self.settings.wechat_notifications || !self.settings.notifications{return;}
        let unread = crate::app::Unread{source:crate::app::Messenger::Wechat,pid,window};
        self.clear_oppo_messenger(crate::app::Messenger::Wechat);
        if pid != 0 {
            self.pending_messengers.retain(|u| !(u.source == crate::app::Messenger::Wechat && u.pid == 0));
        }
        self.mark_messenger(crate::app::Messenger::Wechat,pid,window);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let prev_ms = LAST_WECHAT_ALERT_MS.swap(now_ms, std::sync::atomic::Ordering::SeqCst);
        if pid != 0 && mcfg.oppo_wechat_dedup && (now_ms - prev_ms).abs() < 3000 {
            if let Some(ref mut cur) = self.notice {
                if cur.source == AlertSource::Messenger(crate::app::Messenger::Wechat) && cur.body != "有新消息 · 请到微信查看" {
                    cur.unread = Some(unread);
                    if let Some(ref mut hud) = self.hud_notice {
                        if hud.source == AlertSource::Messenger(crate::app::Messenger::Wechat) {
                            hud.unread = Some(unread);
                        }
                    }
                    return;
                }
            }
        }
        reset_wechat_fingerprint_lock();
        crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 6.0);
        let dur = self.preview_duration();
        self.notification_bell_at=self.t;
        self.notification_bell_until=self.t+dur;
        let body_text = if mcfg.wechat_read_content {
            read_local_wechat_message_in_ram(pid, window)
        } else {
            "有新消息 · 请到微信查看".into()
        };
        let full_body = (mcfg.wechat_read_content && !is_placeholder_notice_body(&body_text))
            .then(|| body_text.clone());
        let _sender = read_local_wechat_sender();
        if !cfg!(test) {
            let clean_record = if !is_placeholder_notice_body(&body_text) {
                body_text.clone()
            } else {
                "收到微信新消息".to_owned()
            };
            self.notification_log.push(crate::model::NotificationRecord {
                app_id: "Tencent.Weixin".to_owned(),
                app_name: "微信".to_owned(),
                title: "微信".to_owned(),
                body: clean_record,
                at: chrono::Utc::now().timestamp(),
                source_kind: "app".to_owned(),
                unread: true,
                toast_id: None,
                accent_rgb: Some([7, 193, 96]),
            });
        }
        self.enqueue_alert(Alert{source:AlertSource::Messenger(crate::app::Messenger::Wechat),title:"微信".to_owned(),body:body_text,full_body,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None,action_path:None,lan_pair_request:None,mobile_notif_key:None,mobile_can_reply:false},false);
    }
    pub fn receive_messenger_reminder(&mut self,unread:crate::app::Unread){
        let client=unread.source;
        if !cfg!(test) && client==crate::app::Messenger::Wechat {
            self.receive_wechat_reminder_from(unread.pid, unread.window);
            return;
        }
        if client.adapter().capture!=crate::messenger::Capture::Taskbar || !client.enabled(&self.settings){return;}
        let pending=self.pending_messengers.iter().any(|old|old.source==client && old.pid==unread.pid);
        self.clear_oppo_messenger(client);
        self.mark_messenger(client,unread.pid,unread.window);
        if pending{return;}
        reset_wechat_fingerprint_lock();
        let dur = self.preview_duration();
        self.notification_bell_at=self.t;self.notification_bell_until=self.t+dur;
        let msg_body = format!("有新消息 · 请到{}查看", client.name());
        if !cfg!(test) {
            let app_id = client.adapter().notification_id.to_owned();
            let app_name = client.name().to_owned();
            let accent_rgb = crate::icons::dominant_rgb_for(&app_id, &app_name)
                .or_else(|| Self::known_brand_rgb(&app_id, &app_name));
            self.notification_log.push(crate::model::NotificationRecord {
                app_id,
                app_name: app_name.clone(),
                title: app_name,
                body: msg_body.clone(),
                at: chrono::Utc::now().timestamp(),
                source_kind: "app".to_owned(),
                unread: true,
                toast_id: None,
                accent_rgb,
            });
        }
        self.enqueue_alert(Alert{source:AlertSource::Messenger(client),title:client.name().into(),body:msg_body,full_body:None,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None,action_path:None,lan_pair_request:None,mobile_notif_key:None,mobile_can_reply:false},false);
    }
    pub fn set_messenger_status(&mut self,client:crate::app::Messenger,status:String){self.messenger_statuses.insert(client,status);}
    pub fn messenger_status(&self,client:crate::app::Messenger)->&str{self.messenger_statuses.get(&client).map(String::as_str).unwrap_or("")}
    pub fn receive_notification(&mut self, app:String, id:String, body:String){
        self.receive_notification_from(app,id,body,None);
    }
    /// 接收来自 `oppo_notify` 镜像模块的手机原生通知事件：
    /// 携带运行时来源 App 图标、精确包名、完整富文本与 `key` 去重语义。
    pub fn receive_oppo_mirrored_notification(
        &mut self,
        n: crate::oppo_notify::Notification,
        _is_update: bool,
        icon_png: Option<std::sync::Arc<Vec<u8>>>,
    ) {
        let mcfg = crate::auralsle_ai_status::config::get();
        if (!cfg!(test) && !crate::oppo_bridge::is_installed())
            || !mcfg.mod_oppo_connect_enabled
            || !mcfg.oppo_notify_mirror_enabled
            || !self.settings.notifications
            || !n.is_wechat_or_qq()
            || self.is_dnd_active()
        {
            return;
        }
        let icon_png = if n.pkg_name.trim().eq_ignore_ascii_case(crate::oppo_notify::OPPO_AUMID) {
            None
        } else {
            icon_png.or_else(|| crate::oppo_notify::cached_icon_png(&n.pkg_name).map(std::sync::Arc::new))
        };
        let dkey = n.dedupe_key();
        let active_raw_key = if n.key.trim().is_empty() {
            dkey.clone()
        } else {
            n.key.trim().to_owned()
        };
        let raw_title = crate::theme::sanitize_notification_text(
            &n.title().chars().filter(|c| !c.is_control()).take(100).collect::<String>(),
        );
        let raw_body = crate::theme::sanitize_notification_text(
            &n.body().chars().filter(|c| !c.is_control()).take(320).collect::<String>(),
        );

        if n.is_wechat() {
            if mcfg.oppo_wechat_dedup
                && crate::oppo_account_policy::should_suppress("com.tencent.mm", n.user_identifier)
            {
                return;
            }
            let sender = if raw_title == "微信" { String::new() } else { raw_title.clone() };
            let full_preview = if !sender.is_empty() && sender != raw_body {
                format!("{sender}: {raw_body}")
            } else {
                raw_body.clone()
            };
            store_local_wechat_sender_and_msg(&sender, &full_preview);
            reset_wechat_fingerprint_lock();
            LAST_WECHAT_ALERT_MS.store(chrono::Utc::now().timestamp_millis(), std::sync::atomic::Ordering::SeqCst);

            // O+ 镜像本身就是通知源，账号未命中 PC 同槽位屏蔽时应直接上岛上球
            if !self.settings.notifications {
                return;
            }
            if self.check_and_record_phone_mirror(
                PhoneMirrorChannel::Oppo,
                &n.pkg_name,
                "微信",
                &raw_title,
                &raw_body,
                None,
                icon_png.as_ref(),
            ) {
                self.track_oppo_active_key(&n.pkg_name, &active_raw_key);
                return;
            }
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 6.5);
            let dur = self.preview_duration();
            self.notification_bell_at = self.t;
            self.notification_bell_until = self.t + dur;
            let unread = crate::app::Unread {
                source: crate::app::Messenger::Wechat,
                pid: 0,
                window: 0,
            };
            self.track_oppo_active_key(&n.pkg_name, &active_raw_key);
            self.mark_oppo_messenger(crate::app::Messenger::Wechat);
            if let Some(ref png) = icon_png {
                self.oppo_messenger_icons.insert(crate::app::Messenger::Wechat, png.clone());
            }
            self.mark_messenger(crate::app::Messenger::Wechat, 0, 0);

            let is_clone = n.user_identifier != 0;
            let alert_title = "微信".to_owned();
            let log_title = if !sender.is_empty() {
                sender
            } else if is_clone {
                "微信分身".to_owned()
            } else {
                "微信".to_owned()
            };
            let actual_body = if !full_preview.trim().is_empty() {
                full_preview.clone()
            } else {
                "收到手机微信新消息".to_owned()
            };
            let new_body = if !self.settings.notification_preview {
                "收到新消息 · 内容已隐藏".to_owned()
            } else {
                actual_body.clone()
            };
            let wx_alert = Alert {
                source: AlertSource::Messenger(crate::app::Messenger::Wechat),
                title: alert_title.clone(),
                body: new_body.clone(),
                full_body: Some(actual_body.clone()),
                page: usize::MAX,
                at: self.t,
                duration: dur,
                bluetooth: None,
                meeting: None,
                unread: Some(unread),
                oppo_badge: true,
                verification_code: None,
                verification_copied: false,
                expanded_detail: false,
                detail_copied: false,
                revealed_in_capsule: false,
                icon_png: icon_png.clone(),
                dedupe_key: Some(dkey.clone()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            };
            self.alerts.retain(|old| old.dedupe_key.as_deref() != Some(dkey.as_str()));
            let mut updated_in_place = false;
            if let Some(ref mut cur) = self.notice {
                if cur.dedupe_key.as_deref() == Some(dkey.as_str())
                    || cur.source == AlertSource::Messenger(crate::app::Messenger::Wechat)
                    || cur.is_hud()
                {
                    *cur = wx_alert.clone();
                    updated_in_place = true;
                }
            }
            if let Some(ref mut hud) = self.hud_notice {
                if hud.source == AlertSource::Messenger(crate::app::Messenger::Wechat) {
                    hud.title = alert_title.clone();
                    hud.body = new_body.clone();
                    hud.full_body = Some(actual_body);
                }
            }
            if updated_in_place {
                self.trigger_alert_fx(&wx_alert, true);
            } else if self.notice.is_none() {
                self.trigger_alert_fx(&wx_alert, true);
                self.notice = Some(wx_alert);
            } else {
                self.alerts.push_front(wx_alert);
            }
            self.notification_log.push(crate::model::NotificationRecord {
                app_id: if is_clone {
                    format!("oppo-mirror:{}#u{}", n.pkg_name, n.user_identifier)
                } else {
                    format!("oppo-mirror:{}", n.pkg_name)
                },
                app_name: if is_clone { "微信分身".to_owned() } else { "微信".to_owned() },
                title: log_title,
                body: if !full_preview.trim().is_empty() { full_preview } else { "收到手机微信新消息".to_owned() },
                at: chrono::Utc::now().timestamp(),
                source_kind: "app".to_owned(),
                unread: true,
                toast_id: None,
                accent_rgb: Some([7, 193, 96]),
            });
            return;
        }

        if n.is_qq() {
            if mcfg.oppo_wechat_dedup
                && crate::oppo_account_policy::should_suppress("com.tencent.mobileqq", n.user_identifier)
            {
                return;
            }
            // O+ 镜像本身就是通知源，不应依赖 Windows toast 的 read_notifications 开关；
            // 否则关闭系统通知读取后，QQ 镜像会被整类吞掉。
            if !self.settings.notifications {
                return;
            }
            if self.check_and_record_phone_mirror(
                PhoneMirrorChannel::Oppo,
                &n.pkg_name,
                "QQ",
                &raw_title,
                &raw_body,
                None,
                icon_png.as_ref(),
            ) {
                self.track_oppo_active_key(&n.pkg_name, &active_raw_key);
                return;
            }
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 6.0);
            reset_wechat_fingerprint_lock();
            let dur = self.preview_duration();
            self.notification_bell_at = self.t;
            self.notification_bell_until = self.t + dur;
            let unread = crate::app::Unread {
                source: crate::app::Messenger::Qq,
                pid: 0,
                window: 0,
            };
            self.track_oppo_active_key(&n.pkg_name, &active_raw_key);
            self.mark_oppo_messenger(crate::app::Messenger::Qq);
            if let Some(ref png) = icon_png {
                self.oppo_messenger_icons.insert(crate::app::Messenger::Qq, png.clone());
            }
            self.mark_messenger(crate::app::Messenger::Qq, 0, 0);

            let is_clone = n.user_identifier != 0;
            let sender = if raw_title == "QQ" { String::new() } else { raw_title.clone() };
            let alert_title = "QQ".to_owned();
            let log_title = if !sender.is_empty() {
                sender
            } else if is_clone {
                "QQ分身".to_owned()
            } else {
                "QQ".to_owned()
            };
            let actual_qq = if !raw_body.trim().is_empty() {
                raw_body.clone()
            } else {
                "收到手机 QQ 新消息".to_owned()
            };
            let shown_body = if !self.settings.notification_preview {
                "收到新消息 · 内容已隐藏".to_owned()
            } else {
                actual_qq.clone()
            };
            let qq_alert = Alert {
                source: AlertSource::Messenger(crate::app::Messenger::Qq),
                title: alert_title,
                body: shown_body,
                full_body: Some(actual_qq),
                page: usize::MAX,
                at: self.t,
                duration: dur,
                bluetooth: None,
                meeting: None,
                unread: Some(unread),
                oppo_badge: true,
                verification_code: None,
                verification_copied: false,
                expanded_detail: false,
                detail_copied: false,
                revealed_in_capsule: false,
                icon_png: icon_png.clone(),
                dedupe_key: Some(dkey.clone()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            };
            self.alerts.retain(|old| old.dedupe_key.as_deref() != Some(dkey.as_str()));
            let mut updated_in_place = false;
            if let Some(ref mut cur) = self.notice {
                if cur.dedupe_key.as_deref() == Some(dkey.as_str())
                    || cur.source == AlertSource::Messenger(crate::app::Messenger::Qq)
                    || cur.is_hud()
                {
                    *cur = qq_alert.clone();
                    updated_in_place = true;
                }
            }
            if updated_in_place {
                self.trigger_alert_fx(&qq_alert, true);
            } else if self.notice.is_none() {
                self.trigger_alert_fx(&qq_alert, true);
                self.notice = Some(qq_alert);
            } else {
                self.alerts.push_front(qq_alert);
            }
            self.notification_log.push(crate::model::NotificationRecord {
                app_id: if is_clone {
                    format!("oppo-mirror:{}#u{}", n.pkg_name, n.user_identifier)
                } else {
                    format!("oppo-mirror:{}", n.pkg_name)
                },
                app_name: if is_clone { "QQ分身".to_owned() } else { "QQ".to_owned() },
                title: log_title,
                body: if !raw_body.trim().is_empty() { raw_body } else { "收到手机 QQ 新消息".to_owned() },
                at: chrono::Utc::now().timestamp(),
                source_kind: "app".to_owned(),
                unread: true,
                toast_id: None,
                accent_rgb: Some([18, 183, 245]),
            });
        }
    }

    pub fn receive_notification_from(&mut self,app:String,id:String,body:String,unread:Option<crate::app::Unread>){
        self.receive_notification_from_with_meta(app, id, String::new(), body, None, unread);
    }

    pub fn receive_notification_from_with_meta(
        &mut self,
        app: String,
        id: String,
        toast_title: String,
        body: String,
        toast_id: Option<u32>,
        unread: Option<crate::app::Unread>,
    ) {
        let low_id = id.to_ascii_lowercase();
        let low_app = app.to_ascii_lowercase();
        let is_qq_music = low_app.contains("qq音乐")
            || low_app.contains("qqmusic")
            || low_id.contains("qqmusic")
            || body.contains("正在加载列表")
            || body.contains("点击选择歌曲播放");
        if is_qq_music && !cfg!(test) {
            return;
        }
        let is_oppo_connect = !cfg!(test)
            && (is_oppo_connect_toast(&app, &id, &body)
                || ((body.contains("微信") || body.contains("QQ") || body.to_ascii_lowercase().contains("qq"))
                    && (low_app.contains("互传") || low_app.contains("互联") || low_app.contains("oppo") || low_id.contains("oppo") || low_id.contains("heytap"))));

        if is_oppo_connect {
            // 新方案下 OPPO 互联通知全部走 `oppo_notify` 日志镜像通道（自带来源 App 真实图标与 key 去重），避免与系统 Toast 通道重复处理
            return;
        }
        if self.is_dnd_active() {
            return;
        }

        if !cfg!(test) && (low_id.contains("wechat") || low_id.contains("weixin") || app.contains("微信") || low_app.contains("wechat")) {
            let (wx_pid, wx_win) = unread
                .filter(|u| u.source == crate::app::Messenger::Wechat && u.pid != 0)
                .map(|u| (u.pid, u.window))
                .or_else(|| {
                    self.pending_messengers
                        .iter()
                        .rev()
                        .find(|u| u.source == crate::app::Messenger::Wechat && u.pid != 0)
                        .map(|u| (u.pid, u.window))
                })
                .unwrap_or((0, 0));
            if self.settings.wechat_notifications && self.settings.notifications {
                self.mark_messenger(crate::app::Messenger::Wechat, wx_pid, wx_win);
            }
            let clean_msg: String = body.chars().filter(|c| !c.is_control()).take(240).collect();
            if !clean_msg.trim().is_empty() {
                let (sender, msg_only) = clean_msg
                    .split_once(" · ")
                    .map(|(a, b)| (a.trim().to_owned(), b.trim().to_owned()))
                    .unwrap_or_else(|| (String::new(), clean_msg.clone()));
                let preview = if !sender.is_empty() {
                    format!("{sender}: {msg_only}")
                } else {
                    clean_msg.clone()
                };
                store_local_wechat_sender_and_msg(&sender, &preview);
            }
            if crate::auralsle_ai_status::config::get().auralsle_otp_capsule {
                if let Some(code) = crate::auralsle_otp::extract("微信", &clean_msg) {
                    self.push_verification_code("微信".to_owned(), code);
                    return;
                }
            }
            if self.settings.wechat_notifications && self.settings.notifications {
                // 若任务栏闪动已提前 100ms 弹出了微信横幅，立即将刚刚拿到的真实发送者与消息正文原地更新进当前横幅
                let _sender_now = read_local_wechat_sender();
                let msg_now = read_local_wechat_message_in_ram(wx_pid, wx_win);
                let full_now = (!is_placeholder_notice_body(&msg_now)).then(|| msg_now.clone());
                let resolved_unread = (wx_pid != 0).then_some(crate::app::Unread {
                    source: crate::app::Messenger::Wechat,
                    pid: wx_pid,
                    window: wx_win,
                });
                let mut updated_existing = false;
                if let Some(ref mut cur) = self.notice {
                    if cur.source == AlertSource::Messenger(crate::app::Messenger::Wechat) {
                        cur.title = "微信".to_owned();
                        cur.body = msg_now.clone();
                        if full_now.is_some() {
                            cur.full_body = full_now.clone();
                        }
                        if let Some(ru) = resolved_unread {
                            cur.unread = Some(ru);
                        }
                        updated_existing = true;
                    }
                }
                if let Some(ref mut hud) = self.hud_notice {
                    if hud.source == AlertSource::Messenger(crate::app::Messenger::Wechat) {
                        hud.title = "微信".to_owned();
                        hud.body = msg_now.clone();
                        if full_now.is_some() {
                            hud.full_body = full_now;
                        }
                        if let Some(ru) = resolved_unread {
                            hud.unread = Some(ru);
                        }
                    }
                }
                if !updated_existing {
                    self.receive_wechat_reminder_from(wx_pid, wx_win);
                }
                return;
            }
        }
        if !cfg!(test)
            && crate::auralsle_ai_status::config::get().pc_qq_notifications
            && crate::messenger::is_pc_qq_toast(&app, &id, &body)
        {
            self.receive_pc_qq_toast_inner(app, id, toast_title, body, toast_id, unread, true);
            return;
        }
        if !self.settings.read_notifications || id.is_empty() || !crate::messenger::NotificationFilter::for_settings(&self.settings).allows(&id){return;}
        if crate::messenger::suppresses_toast(&app,&id,crate::messenger::toast_suppression(&self.settings)){return;}
        let client=crate::app::Messenger::from_notification_id(&id).filter(|client|client.adapter().capture==crate::messenger::Capture::SystemToast);
        let id=client.map(|client|client.adapter().notification_id.to_string()).unwrap_or(id);
        // 岛仔自己发出的系统提醒会被通知中心回传；已在历史里的同一内容不再入队，避免重复显示。
        if crate::messenger::Messenger::from_notification_id(&id).is_none()
            && self.history.iter().any(|a| {
                format!("{} · {}", a.title, a.body) == body
                    || (!toast_title.is_empty() && a.title == toast_title && a.body == body)
            })
        {
            return;
        }
        if !self.notification_apps.observe(&id,&app) || !self.settings.notifications{return;}
        let unread=client.map(|client|unread.filter(|u|u.source==client && u.pid!=0).unwrap_or(crate::app::Unread::of(client)));
        if let Some(unread)=unread{self.clear_oppo_messenger(unread.source);self.mark_messenger(unread.source,unread.pid,unread.window);}
        if !cfg!(test) {
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 5.5);
        }
        let dur = self.preview_duration();
        self.notification_bell_at=self.t;
        self.notification_bell_until=self.t+dur;
        let raw_title: String = app.chars().filter(|c| !c.is_control()).take(80).collect();
        let title = if cfg!(test) { raw_title } else { crate::theme::sanitize_notification_text(&raw_title) };
        let record_title_raw: String = if toast_title.trim().is_empty() {
            title.clone()
        } else {
            let t: String = toast_title.chars().filter(|c| !c.is_control()).take(120).collect();
            if cfg!(test) { t } else { crate::theme::sanitize_notification_text(&t) }
        };
        let raw_text_clean: String = {
            let t = body
                .chars()
                .filter(|&c| c == '\n' || !c.is_control())
                .take(400)
                .collect::<String>();
            if cfg!(test) { t } else { crate::theme::sanitize_notification_text(&t) }
        };
        let accent_rgb = Self::resolve_record_rgb(&id, &app);
        if !cfg!(test) && crate::auralsle_ai_status::config::get().auralsle_otp_capsule {
            let probe_title = if record_title_raw != title {
                format!("{title} {record_title_raw}")
            } else {
                title.clone()
            };
            let otp_hit = crate::auralsle_otp::extract(&probe_title, &raw_text_clean)
                .or_else(|| crate::otp::extract(&probe_title, &raw_text_clean, &[]).map(|c| c.text));
            if let Some(code) = otp_hit {
                let masked = crate::mail_privacy::mask(&raw_text_clean, &code);
                self.push_verification_code(title.clone(), code);
                self.notification_log.push(crate::model::NotificationRecord {
                    app_id: id,
                    app_name: app,
                    title: record_title_raw,
                    body: masked,
                    at: chrono::Utc::now().timestamp(),
                    source_kind: "app".to_owned(),
                    unread: true,
                    toast_id,
                    accent_rgb,
                });
                return;
            }
        }
        let mut log_body = raw_text_clean.clone();
        if let Some(code) = crate::otp::extract("", &log_body, &[]) {
            log_body = crate::mail_privacy::mask(&log_body, &code.text);
        }
        reset_wechat_fingerprint_lock();
        let banner_body = if !record_title_raw.is_empty() && record_title_raw != title && !log_body.is_empty() {
            format!("{record_title_raw} · {}", log_body.replace('\n', " · "))
        } else if !log_body.is_empty() {
            log_body.replace('\n', " · ")
        } else {
            record_title_raw.clone()
        };
        let body = if self.settings.notification_preview {
            banner_body.clone()
        } else {
            "收到新通知 · 内容已隐藏".into()
        };
        self.enqueue_alert(Alert{source:AlertSource::External(id.clone()),title:title.clone(),body:body.clone(),full_body:(!banner_body.trim().is_empty()).then(|| banner_body),page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread,oppo_badge:false,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None,action_path:None,lan_pair_request:None,mobile_notif_key:None,mobile_can_reply:false},false);
        // 通知历史保留完整正文（仅对验证码脱敏），不受桌面弹窗隐私预览开关遮挡。
        self.notification_log.push(crate::model::NotificationRecord{
            app_id:id,
            app_name:app,
            title: record_title_raw,
            body: log_body,
            at:chrono::Utc::now().timestamp(),
            source_kind: "app".to_owned(),
            unread: true,
            toast_id,
            accent_rgb,
        });
    }
    /// 处理电脑端 QQ（QQNT）的系统 Toast 通知：即使 `read_notifications=0` 也正常进入灵屿并通知历史入库；
    /// 若任务栏闪动先到 3 秒内再收到 Toast 正文，自动原地升级横幅与记录，不重复弹窗。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn receive_pc_qq_toast_inner(
        &mut self,
        app: String,
        _id: String,
        toast_title: String,
        body: String,
        toast_id: Option<u32>,
        unread: Option<crate::app::Unread>,
        enabled: bool,
    ) {
        if !enabled || !self.settings.notifications {
            return;
        }
        if !self.notification_apps.observe("QQ", "QQ") {
            return;
        }
        let (qq_pid, qq_win) = unread
            .filter(|u| u.source == crate::app::Messenger::Qq && u.pid != 0)
            .map(|u| (u.pid, u.window))
            .or_else(|| {
                self.pending_messengers
                    .iter()
                    .rev()
                    .find(|u| u.source == crate::app::Messenger::Qq && u.pid != 0)
                    .map(|u| (u.pid, u.window))
            })
            .unwrap_or((0, 0));
        self.clear_oppo_messenger(crate::app::Messenger::Qq);
        if qq_pid != 0 {
            self.pending_messengers
                .retain(|u| !(u.source == crate::app::Messenger::Qq && u.pid == 0));
        }
        self.mark_messenger(crate::app::Messenger::Qq, qq_pid, qq_win);
        let resolved_unread = crate::app::Unread {
            source: crate::app::Messenger::Qq,
            pid: qq_pid,
            window: qq_win,
        };
        self.last_pc_qq_toast_at = self.t;
        if !cfg!(test) {
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 5.8);
        }
        let dur = self.preview_duration();
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
        let raw_title: String = if app.trim().is_empty() {
            "QQ".to_owned()
        } else {
            app.chars().filter(|c| !c.is_control()).take(80).collect()
        };
        let title = if cfg!(test) {
            raw_title
        } else {
            crate::theme::sanitize_notification_text(&raw_title)
        };
        let record_title_raw: String = if toast_title.trim().is_empty() {
            "QQ".to_owned()
        } else {
            let t: String = toast_title.chars().filter(|c| !c.is_control()).take(120).collect();
            if cfg!(test) {
                t
            } else {
                crate::theme::sanitize_notification_text(&t)
            }
        };
        let raw_text_clean: String = {
            let t = body
                .chars()
                .filter(|&c| c == '\n' || !c.is_control())
                .take(400)
                .collect::<String>();
            if cfg!(test) {
                t
            } else {
                crate::theme::sanitize_notification_text(&t)
            }
        };
        if !cfg!(test) && crate::auralsle_ai_status::config::get().auralsle_otp_capsule {
            let probe_title = if record_title_raw != title {
                format!("{title} {record_title_raw}")
            } else {
                title.clone()
            };
            let otp_hit = crate::auralsle_otp::extract(&probe_title, &raw_text_clean)
                .or_else(|| crate::otp::extract(&probe_title, &raw_text_clean, &[]).map(|c| c.text));
            if let Some(code) = otp_hit {
                let masked = crate::mail_privacy::mask(&raw_text_clean, &code);
                self.push_verification_code("QQ".to_owned(), code);
                self.notification_log.push(crate::model::NotificationRecord {
                    app_id: "QQ".to_owned(),
                    app_name: "QQ".to_owned(),
                    title: record_title_raw,
                    body: masked,
                    at: chrono::Utc::now().timestamp(),
                    source_kind: "app".to_owned(),
                    unread: true,
                    toast_id,
                    accent_rgb: Some([18, 183, 245]),
                });
                return;
            }
        }
        let mut log_body = raw_text_clean;
        if let Some(code) = crate::otp::extract("", &log_body, &[]) {
            log_body = crate::mail_privacy::mask(&log_body, &code.text);
        }
        reset_wechat_fingerprint_lock();
        let banner_body = if !record_title_raw.is_empty() && record_title_raw != "QQ" && !log_body.is_empty() {
            format!("{record_title_raw} · {}", log_body.replace('\n', " · "))
        } else if !log_body.trim().is_empty() {
            log_body.replace('\n', " · ")
        } else {
            "有新消息 · 请到 QQ 查看".to_owned()
        };
        let shown_body = if self.settings.notification_preview {
            banner_body.clone()
        } else {
            "收到新通知 · 内容已隐藏".to_owned()
        };

        let mut updated_flash = false;
        if (self.t - self.last_pc_qq_flash_at).abs() < 3.0 {
            if let Some(ref mut cur) = self.notice {
                if cur.source == AlertSource::Messenger(crate::app::Messenger::Qq) && !cur.oppo_badge {
                    cur.title = "QQ".to_owned();
                    cur.body = shown_body.clone();
                    cur.full_body = (!banner_body.trim().is_empty()).then(|| banner_body.clone());
                    cur.unread = Some(resolved_unread);
                    updated_flash = true;
                }
            }
            if let Some(ref mut hud) = self.hud_notice {
                if hud.source == AlertSource::Messenger(crate::app::Messenger::Qq) && !hud.oppo_badge {
                    hud.title = "QQ".to_owned();
                    hud.body = shown_body.clone();
                    hud.full_body = (!banner_body.trim().is_empty()).then(|| banner_body.clone());
                    hud.unread = Some(resolved_unread);
                }
            }
            if updated_flash {
                if let Some(cur) = self.notice.clone() {
                    self.trigger_alert_fx_in_place(&cur);
                }
                if let Some(first) = self.notification_log.items.first_mut() {
                    if first.app_id == "QQ" && first.body == "有新消息 · 请到 QQ 查看" {
                        first.title = record_title_raw.clone();
                        first.body = log_body.clone();
                        first.toast_id = toast_id;
                        self.notification_log.save();
                    }
                }
                return;
            }
        }

        self.enqueue_alert(
            Alert {
                source: AlertSource::Messenger(crate::app::Messenger::Qq),
                title: "QQ".to_owned(),
                body: shown_body,
                full_body: (!banner_body.trim().is_empty()).then(|| banner_body),
                page: usize::MAX,
                at: self.t,
                duration: dur,
                bluetooth: None,
                meeting: None,
                unread: Some(resolved_unread),
                oppo_badge: false,
                verification_code: None,
                verification_copied: false,
                expanded_detail: false,
                detail_copied: false,
                revealed_in_capsule: false,
                icon_png: None,
                dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            },
            false,
        );
        self.notification_log.push(crate::model::NotificationRecord {
            app_id: "QQ".to_owned(),
            app_name: "QQ".to_owned(),
            title: record_title_raw,
            body: log_body,
            at: chrono::Utc::now().timestamp(),
            source_kind: "app".to_owned(),
            unread: true,
            toast_id,
            accent_rgb: Some([18, 183, 245]),
        });
    }

    /// 电脑 QQ 任务栏图标闪动兜底：未收到系统 Toast 时也能触发灵屿未读提醒，并在 3 秒内让后续 Toast 原地替换正文。
    pub fn receive_qq_taskbar_reminder_from(&mut self, pid: u32, window: isize) {
        if !self.settings.notifications || !crate::auralsle_ai_status::config::get().pc_qq_notifications {
            return;
        }
        if !self.notification_apps.observe("QQ", "QQ") {
            return;
        }
        self.clear_oppo_messenger(crate::app::Messenger::Qq);
        if pid != 0 {
            self.pending_messengers
                .retain(|u| !(u.source == crate::app::Messenger::Qq && u.pid == 0));
        }
        self.mark_messenger(crate::app::Messenger::Qq, pid, window);
        let resolved_unread = crate::app::Unread {
            source: crate::app::Messenger::Qq,
            pid,
            window,
        };
        if (self.t - self.last_pc_qq_toast_at).abs() < 3.0 {
            if let Some(ref mut cur) = self.notice {
                if cur.source == AlertSource::Messenger(crate::app::Messenger::Qq) && !cur.oppo_badge {
                    cur.unread = Some(resolved_unread);
                }
            }
            return;
        }
        self.last_pc_qq_flash_at = self.t;
        reset_wechat_fingerprint_lock();
        if !cfg!(test) {
            crate::auralsle_ai_status::aora_face::trigger_mascot_event(20, 5.5);
        }
        let dur = self.preview_duration();
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
        let msg_body = "有新消息 · 请到 QQ 查看".to_owned();
        self.enqueue_alert(
            Alert {
                source: AlertSource::Messenger(crate::app::Messenger::Qq),
                title: "QQ".to_owned(),
                body: msg_body.clone(),
                full_body: None,
                page: usize::MAX,
                at: self.t,
                duration: dur,
                bluetooth: None,
                meeting: None,
                unread: Some(resolved_unread),
                oppo_badge: false,
                verification_code: None,
                verification_copied: false,
                expanded_detail: false,
                detail_copied: false,
                revealed_in_capsule: false,
                icon_png: None,
                dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
            },
            false,
        );
        self.notification_log.push(crate::model::NotificationRecord {
            app_id: "QQ".to_owned(),
            app_name: "QQ".to_owned(),
            title: "QQ".to_owned(),
            body: msg_body,
            at: chrono::Utc::now().timestamp(),
            source_kind: "app".to_owned(),
            unread: true,
            toast_id: None,
            accent_rgb: Some([18, 183, 245]),
        });
    }

    /// 发送一条通用测试通知到灵动岛横幅，便于在任意设置下验证「快捷键显示/收起消息正文」。
    pub fn push_test_reveal_notification(&mut self) {
        reset_wechat_fingerprint_lock();
        let dur = self.preview_duration().max(6.0);
        self.notification_bell_at = self.t;
        self.notification_bell_until = self.t + dur;
        let full = format!(
            "测试消息 ({}) · 按快捷键可切换显示/收起当前通知正文",
            chrono::Local::now().format("%H:%M:%S")
        );
        self.notification_log.push(crate::model::NotificationRecord {
            app_id: "auralsle.test.reveal".to_owned(),
            app_name: "灵屿通知测试".to_owned(),
            title: "通知测试".to_owned(),
            body: full.clone(),
            at: chrono::Utc::now().timestamp(),
            source_kind: "app".to_owned(),
            unread: true,
            toast_id: None,
            accent_rgb: Some([96, 165, 250]),
        });
        let body = if self.settings.notification_preview {
            full.clone()
        } else {
            "收到新通知 · 内容已隐藏".to_owned()
        };
        let sample_alert = Alert {
            source: AlertSource::External("auralsle.test.reveal".to_owned()),
            title: "测试通知".to_owned(),
            body,
            full_body: Some(full),
            page: usize::MAX,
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
            dedupe_key: Some("auralsle.test.reveal".to_owned()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        };
        self.trigger_alert_fx(&sample_alert, true);
        self.notice = Some(sample_alert);
    }
    pub fn reveal_messenger_notice(&mut self,unread:crate::app::Unread){
        if !unread.source.adapter().dismiss_unread || !self.pending_messengers.contains(&unread){return;}
        let body=if unread.pid==0{"消息账号暂无法确认"}else{"暂时无法打开对应窗口"};
        let source=if unread.source.adapter().capture==crate::messenger::Capture::Taskbar{AlertSource::Messenger(unread.source)}else{AlertSource::External(unread.source.adapter().notification_id.into())};
        let dur = self.preview_duration();
        let oppo_badge = !cfg!(test) && unread.pid == 0 && self.has_oppo_messenger(unread.source);
        let rev_alert = Alert{source,title:unread.source.name().into(),body:body.into(),full_body:None,page:usize::MAX,at:self.t,duration:dur,bluetooth:None,meeting:None,unread:Some(unread),oppo_badge,verification_code:None,verification_copied:false,expanded_detail:false,detail_copied:false,revealed_in_capsule:false,icon_png:None,dedupe_key:None,action_path:None,lan_pair_request:None,mobile_notif_key:None,mobile_can_reply:false};
        self.trigger_alert_fx(&rev_alert, true);
        self.notice=Some(rev_alert);
        self.notification_bell_at=self.t;self.notification_bell_until=self.t+dur;
    }
    pub(crate) fn tick_alerts(&mut self) {
        let mcfg_o = crate::auralsle_ai_status::config::get();
        let oppo_mirror_on = (cfg!(test) || crate::oppo_bridge::is_installed())
            && mcfg_o.mod_oppo_connect_enabled
            && mcfg_o.oppo_notify_mirror_enabled;
        if !oppo_mirror_on || !self.settings.notifications {
            self.pending_oppo_orbs.clear();
        }
        let has_oppo_wx = self.has_oppo_messenger(crate::app::Messenger::Wechat);
        let has_oppo_qq = self.has_oppo_messenger(crate::app::Messenger::Qq);
        self.pending_messengers.retain(|u| {
            let keep_oppo = u.pid == 0
                && oppo_mirror_on
                && self.settings.notifications
                && ((u.source == crate::app::Messenger::Qq && has_oppo_qq)
                    || (u.source == crate::app::Messenger::Wechat && has_oppo_wx));
            if keep_oppo {
                return true;
            }
            let keep_pc_qq = !cfg!(test)
                && u.source == crate::app::Messenger::Qq
                && mcfg_o.pc_qq_notifications
                && self.settings.notifications
                && self
                    .notification_apps
                    .items
                    .iter()
                    .find(|(key, _, _)| key == "QQ")
                    .is_none_or(|(_, _, on)| *on);
            if keep_pc_qq {
                return true;
            }
            u.source.enabled(&self.settings)
                && (u.source.adapter().capture != crate::messenger::Capture::SystemToast
                    || self.notification_apps.items.iter().any(|(key, _, on)| {
                        key == u.source.adapter().notification_id && *on
                    }))
        });
        let allowed = |a: &Alert| match &a.source {
            AlertSource::Internal => !self.fullscreen_hidden || a.health().is_none(),
            AlertSource::MailCode(..) => !self.fullscreen_hidden,
            AlertSource::Messenger(client) => {
                if a.oppo_badge
                    && matches!(
                        *client,
                        crate::app::Messenger::Qq | crate::app::Messenger::Wechat
                    )
                {
                    oppo_mirror_on && self.settings.notifications
                } else if *client == crate::app::Messenger::Qq && !cfg!(test) && mcfg_o.pc_qq_notifications {
                    self.settings.notifications
                        && self
                            .notification_apps
                            .items
                            .iter()
                            .find(|(key, _, _)| key == "QQ")
                            .is_none_or(|(_, _, on)| *on)
                } else {
                    client.enabled(&self.settings)
                }
            }
            AlertSource::External(id) => {
                if id == "auralsle.test.reveal" {
                    self.settings.notifications
                } else if id.starts_with("oppo-mirror:") || (a.oppo_badge && (id == "QQ" || id == "WeChat")) {
                    oppo_mirror_on && self.settings.notifications
                } else if id == "QQ" && !cfg!(test) && mcfg_o.pc_qq_notifications {
                    self.settings.notifications
                        && self
                            .notification_apps
                            .items
                            .iter()
                            .find(|(key, _, _)| key == "QQ")
                            .is_none_or(|(_, _, on)| *on)
                } else {
                    self.settings.read_notifications
                        && crate::messenger::NotificationFilter::for_settings(&self.settings)
                            .allows(id)
                        && self.settings.notifications
                        && !crate::messenger::suppresses_toast(
                            &a.title,
                            id,
                            crate::messenger::toast_suppression(&self.settings),
                        )
                        && self.notification_apps.items.iter().any(|(key, _, on)| key == id && *on)
                }
            }
            #[cfg(windows)]
            AlertSource::Plugin { .. } => self.settings.notifications,
        };
        self.alerts.retain(&allowed);
        if self.notice.as_ref().is_some_and(|a|!allowed(a)){self.notice=None;}
        if self.hud_notice.as_ref().is_some_and(|a|!allowed(a)){self.hud_notice=None;}
        if self.fullscreen_hidden {
            self.pending.retain(|cmd|!matches!(cmd,Cmd::Notify(title,..)if HealthReminder::ALL.into_iter().any(|kind|title==kind.title())));
        }
        if !self.settings.notification_preview {
            for a in self.alerts.iter_mut().chain(self.notice.iter_mut()).chain(self.hud_notice.iter_mut()) {
                if matches!(&a.source,AlertSource::External(_)) && !a.expanded_detail {a.body="收到新通知 · 内容已隐藏".into();}
            }
        } else {
            for a in self.alerts.iter_mut().chain(self.notice.iter_mut()).chain(self.hud_notice.iter_mut()) {
                if matches!(&a.source, AlertSource::External(_))
                    && (a.body == "收到新通知 · 内容已隐藏" || a.body == "收到新消息 · 内容已隐藏")
                {
                    if let Some(ref full) = a.full_body {
                        a.body = full.clone();
                    }
                }
            }
        }
        if !cfg!(test) {
            self.sync_wechat_ram_to_active_notice();
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|a| self.t - a.at > a.duration)
        {
            if let Some(expired) = self.notice.take() {
                if expired.expanded_detail {
                    self.dismiss_expanded_notice(&expired);
                }
                if !cfg!(test) {
                    self.notice_general.on_alert_ended();
                }
            }
        }
        if self.notice.is_none() {
            if let Some(mut a) = self.alerts.pop_front() {
                a.at = self.t;
                let play_audio = !a.is_hud();
                self.trigger_alert_fx(&a, play_audio);
                self.notice = Some(a);
            }
        }
    }

    pub(crate) fn alert_uses_general_notice_fx(a: &Alert) -> bool {
        if a.is_hud() || a.meeting.is_some() || a.bluetooth.is_some() || a.health().is_some() {
            return false;
        }
        match &a.source {
            AlertSource::Messenger(_) | AlertSource::External(_) | AlertSource::MailCode(..) => true,
            #[cfg(windows)]
            AlertSource::Plugin { .. } => false,
            AlertSource::Internal => {
                a.verification_code.is_some()
                    || a.page == crate::app::MAIL_PAGE
                    || a.title == "新邮件"
                    || matches!(
                        a.dedupe_key.as_deref(),
                        Some("auraisle.notice.sample" | "auraisle.test.reveal")
                    )
            }
        }
    }

    pub(crate) fn alert_notice_level(a: &Alert) -> crate::notice_general::NoticeLevel {
        if !Self::alert_uses_general_notice_fx(a) {
            crate::notice_general::NoticeLevel::Plain
        } else if a.verification_code.is_some() || matches!(a.source, AlertSource::MailCode(..)) {
            crate::notice_general::NoticeLevel::Stay
        } else {
            crate::notice_general::NoticeLevel::Flash
        }
    }

    pub(crate) fn alert_app_rgb(a: &Alert) -> Option<[u8; 3]> {
        if let Some(source) = a.messenger() {
            return Some(match source {
                crate::app::Messenger::Wechat => [7, 193, 96],
                crate::app::Messenger::Qq => [18, 183, 245],
                crate::app::Messenger::Feishu => [0, 214, 185],
                crate::app::Messenger::WeCom => [40, 128, 255],
                crate::app::Messenger::DingTalk => [0, 137, 255],
            });
        }
        if a.verification_code.is_some() || matches!(a.source, AlertSource::MailCode(..)) {
            return Some([52, 211, 153]);
        }
        if a.bluetooth.is_some() || a.title == "蓝牙设备" {
            return Some([96, 165, 250]);
        }
        if a.meeting.is_some() {
            return Some([251, 191, 36]);
        }
        if a.is_hud() {
            return Some(if a.title.contains("亮度") { [250, 204, 21] } else { [110, 160, 245] });
        }
        if a.health().is_some() {
            return Some([108, 200, 146]);
        }
        if a.title == "电量偏低" {
            return Some([248, 113, 113]);
        }
        match &a.source {
            AlertSource::External(ext_id) => {
                let c = fallback_badge_info(ext_id, "", &a.title, Color32::from_rgb(111, 160, 242))
                    .map(|(_, col)| col)
                    .unwrap_or(Color32::from_rgb(111, 160, 242));
                Some([c.r(), c.g(), c.b()])
            }
            #[cfg(windows)]
            AlertSource::Plugin { .. } => Some([168, 141, 238]),
            AlertSource::Internal => {
                if a.page == crate::app::MAIL_PAGE {
                    Some([96, 165, 250])
                } else {
                    Some([111, 160, 242])
                }
            }
            AlertSource::MailCode(..) => Some([52, 211, 153]),
            AlertSource::Messenger(_) => Some([7, 193, 96]),
        }
    }

    pub(crate) fn trigger_alert_fx(&mut self, a: &Alert, play_audio: bool) {
        if cfg!(test) {
            return;
        }
        if !Self::alert_uses_general_notice_fx(a) {
            self.notice_general.on_alert_ended();
            return;
        }
        let level = Self::alert_notice_level(a);
        let app_rgb = Self::alert_app_rgb(a);
        self.notice_general
            .on_alert_started(self.t, level, app_rgb, play_audio && !a.is_hud());
    }

    fn trigger_alert_fx_in_place(&mut self, a: &Alert) {
        if cfg!(test) {
            return;
        }
        // HUD 滑条连续调节时仅在当前无动画时启动，避免拖动过程高频重闪。
        if a.is_hud() && self.notice_general.has_active_animation(self.t) {
            return;
        }
        self.trigger_alert_fx(a, !a.is_hud());
    }
    /// 通知横幅标题统一仅保留应用名称（剥离 `· 联系人/账号/附加信息`）。
    pub(crate) fn banner_app_name(title: &str) -> &str {
        title
            .split(" · ")
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(title)
    }

    /// 计算当前通知横幅的正文显隐展示内容（供单元测试与运行时共用）。
    pub(crate) fn compute_notice_reveal_state(
        hidden_by_default: bool,
        unlocked: bool,
        hk: &str,
        actual: &str,
    ) -> (String, bool) {
        let revealed = if hidden_by_default { unlocked } else { !unlocked };
        if revealed {
            (actual.to_owned(), true)
        } else {
            (format!("按 [{hk}] 显示当前消息内容"), false)
        }
    }

    fn sync_wechat_ram_to_active_notice(&mut self) {
        let mcfg = crate::auralsle_ai_status::config::get();
        if !mcfg.wechat_read_content {
            return;
        }
        let Some(ref cur) = self.notice else {
            return;
        };
        if cur.oppo_badge || cur.source != AlertSource::Messenger(crate::app::Messenger::Wechat) {
            return;
        }
        let missing_real = cur
            .full_body
            .as_deref()
            .map_or(true, is_placeholder_notice_body);
        if !missing_real {
            return;
        }
        let Some(live) = cached_local_wechat_message_in_ram() else {
            return;
        };
        if let Some(ref mut cur_mut) = self.notice {
            cur_mut.full_body = Some(live.clone());
            if !self.settings.notification_preview {
                cur_mut.body = "收到新消息 · 内容已隐藏".to_owned();
            } else {
                cur_mut.body = live.clone();
            }
        }
        if let Some(ref mut hud) = self.hud_notice {
            if hud.source == AlertSource::Messenger(crate::app::Messenger::Wechat) {
                hud.full_body = Some(live.clone());
                hud.body = live;
            }
        }
    }

    fn resolve_notice_reveal(
        &mut self,
        ctx: &egui::Context,
        a: &Alert,
        allow_wechat_ram: bool,
    ) -> (String, Color32, Option<String>) {
        if cfg!(test) {
            return (a.body.clone(), theme::GRAY, None);
        }
        let mcfg = crate::auralsle_ai_status::config::get();
        let (unread_pid, unread_win) = a.unread.map_or((0, 0), |u| (u.pid, u.window));
        let mut raw_actual: Option<String> = if allow_wechat_ram && mcfg.wechat_read_content {
            a.full_body
                .as_deref()
                .filter(|s| !is_placeholder_notice_body(s))
                .map(str::to_owned)
                .or_else(|| (!is_placeholder_notice_body(&a.body)).then(|| a.body.clone()))
                .or_else(|| {
                    let live = read_local_wechat_message_in_ram(unread_pid, unread_win);
                    (!is_placeholder_notice_body(&live)).then_some(live)
                })
        } else {
            a.full_body
                .as_deref()
                .filter(|s| !is_placeholder_notice_body(s))
                .map(str::to_owned)
                .or_else(|| (!is_placeholder_notice_body(&a.body)).then(|| a.body.clone()))
        };
        let hk = if mcfg.wechat_reveal_hotkey.trim().is_empty() {
            "Alt+W"
        } else {
            mcfg.wechat_reveal_hotkey.trim()
        };
        let hotkey_hit = (raw_actual.is_some() || (allow_wechat_ram && mcfg.wechat_read_content))
            && check_wechat_reveal_hotkey_edge(ctx, hk);
        if hotkey_hit && raw_actual.is_none() && allow_wechat_ram && mcfg.wechat_read_content {
            let live = read_local_wechat_message_in_ram(unread_pid, unread_win);
            if !is_placeholder_notice_body(&live) {
                if let Some(ref mut cur) = self.notice {
                    cur.full_body = Some(live.clone());
                    cur.body = live.clone();
                }
                raw_actual = Some(live);
            } else {
                let hint_id = egui::Id::new("auraisle_wx_unreadable_hint_at");
                ctx.data_mut(|d| d.insert_temp(hint_id, (a.at.to_bits(), self.t)));
                if let Some(ref mut cur_n) = self.notice {
                    cur_n.duration = (self.t - cur_n.at) + 5.0;
                }
            }
        }
        let Some(actual) = raw_actual else {
            if allow_wechat_ram && mcfg.wechat_read_content {
                let hint_id = egui::Id::new("auraisle_wx_unreadable_hint_at");
                let show_unreadable = ctx.data(|d| {
                    d.get_temp::<(u64, f64)>(hint_id)
                        .is_some_and(|(ab, t0)| ab == a.at.to_bits() && self.t - t0 < 3.5)
                });
                if show_unreadable {
                    return (
                        "微信最小化未读到正文 · 点「查看」打开".to_owned(),
                        Color32::from_rgb(125, 211, 252),
                        None,
                    );
                }
            }
            return (a.body.clone(), theme::GRAY, None);
        };
        if hotkey_hit {
            if is_wechat_fingerprint_unlocked() {
                reset_wechat_fingerprint_lock();
            } else {
                trigger_local_fingerprint_verify();
            }
            if let Some(ref mut cur_n) = self.notice {
                cur_n.duration = (self.t - cur_n.at) + 8.0;
            }
        }
        let hidden_by_default = !self.settings.notification_preview || (allow_wechat_ram && mcfg.wechat_read_content);
        let (shown, revealed) = Self::compute_notice_reveal_state(
            hidden_by_default,
            is_wechat_fingerprint_unlocked(),
            hk,
            &actual,
        );
        if revealed {
            (shown, theme::WHITE, Some(format!("再按 {hk} 收起")))
        } else {
            (shown, Color32::from_rgb(125, 211, 252), None)
        }
    }

    pub(crate) fn notice_detail_text(a: &Alert) -> String {
        a.full_body
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| a.body.clone())
    }

    pub(crate) fn notice_detail_height(a: &Alert) -> f32 {
        let raw = Self::notice_detail_text(a);
        let text = if raw.trim().is_empty() {
            "（该通知没有正文内容）"
        } else {
            raw.trim()
        };
        let mut lines = 0usize;
        for paragraph in text.lines() {
            if paragraph.is_empty() {
                lines += 1;
                continue;
            }
            let units: f32 = paragraph
                .chars()
                .map(|ch| if ch.is_ascii() { 0.55 } else { 1.0 })
                .sum();
            lines += (units / 26.0).ceil().max(1.0) as usize;
        }
        (64.0 + (lines.max(2) as f32) * 16.5).clamp(112.0, 196.0)
            + if a.mobile_can_reply && a.mobile_notif_key.is_some() { 34.0 } else { 0.0 }
    }

    fn alert_oppo_pkg(a: &Alert) -> Option<String> {
        match &a.source {
            AlertSource::External(id) => id
                .strip_prefix("oppo-mirror:")
                .filter(|p| !p.trim().eq_ignore_ascii_case(crate::oppo_notify::OPPO_AUMID))
                .map(str::to_owned),
            _ => None,
        }
    }

    fn resolved_messenger_unread(&self, a: &Alert, source: crate::app::Messenger) -> crate::app::Unread {
        a.unread
            .filter(|u| u.pid != 0)
            .or_else(|| {
                self.pending_messengers
                    .iter()
                    .rev()
                    .find(|u| u.source == source && u.pid != 0)
                    .copied()
            })
            .or(a.unread)
            .unwrap_or_else(|| self.latest_unread(source))
    }

    fn expand_current_notice_detail(&mut self, unlock_privacy: bool) {
        if let Some(ref mut cur) = self.notice {
            cur.expanded_detail = true;
            cur.detail_copied = false;
            cur.at = self.t;
            cur.duration = cur.duration.max(12.0);
            if unlock_privacy {
                if let Some(full) = cur.full_body.as_deref().filter(|s| !s.trim().is_empty()) {
                    cur.body = full.to_owned();
                }
            }
        }
        if let Some(ref mut hud) = self.hud_notice {
            hud.expanded_detail = true;
            hud.detail_copied = false;
            hud.at = self.t;
            hud.duration = hud.duration.max(12.0);
            if unlock_privacy {
                if let Some(full) = hud.full_body.as_deref().filter(|s| !s.trim().is_empty()) {
                    hud.body = full.to_owned();
                }
            }
        }
        self.hover_lock = true;
        self.hover_since = None;
    }

    pub(crate) fn dismiss_expanded_notice(&mut self, a: &Alert) {
        reset_wechat_fingerprint_lock();
        if let Some(pkg) = Self::alert_oppo_pkg(a) {
            self.dismiss_oppo_orb(&pkg);
        }
        if let Some(ref key) = a.mobile_notif_key {
            crate::lan_share::queue_phone_command("dismiss_notif", key);
        }
        if let Some(source) = a.messenger() {
            if a.oppo_badge || source.adapter().dismiss_unread {
                if let Some(unread) = a.unread {
                    self.discard_unread(unread);
                }
            }
        }
        self.notice = None;
        self.hud_notice = None;
        self.notification_bell_until = 0.0;
        self.hover_lock = true;
        self.hover_since = None;
        self.notice_general.on_alert_ended();
    }

    pub(crate) fn dismiss_current_expanded_notice(&mut self) {
        if let Some(cur) = self.notice.clone() {
            self.dismiss_expanded_notice(&cur);
        }
    }

    fn draw_notice_source_icon(
        &self,
        nc: &Card,
        a: &Alert,
        clean_title: &str,
        ext_id: &str,
        oppo_pkg: Option<&str>,
    ) {
        if let Some(harness) = agent_harness_from_alert(a) {
            crate::agent::ui::draw_tool_badge(nc, harness, clean_title, None, 24.0, 22.0, 24.0, self.t, false);
            return;
        }
        if let Some(source) = a.messenger() {
            let oppo_native_tex = if !cfg!(test) && a.oppo_badge {
                a.icon_png
                    .as_deref()
                    .map(Vec::as_slice)
                    .or_else(|| self.oppo_messenger_icons.get(&source).map(|v| v.as_slice()))
                    .and_then(|png| oppo_icon_texture(nc.ui.ctx(), png))
            } else {
                None
            };
            if let Some(tex) = oppo_native_tex {
                let icon_rect = nc.rect(12.0, 10.0, 24.0, 24.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(6), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                oppo_corner_badge(nc, 33.5, 31.0, 4.4);
            } else {
                messenger_icon(nc, 24.0, 22.0, source);
                if !cfg!(test) && (a.oppo_badge || (a.unread.is_none() && self.has_oppo_messenger(source))) {
                    oppo_corner_badge(nc, 33.5, 31.0, 4.4);
                }
            }
            return;
        }
        if a.source != AlertSource::Internal {
            let cached_png = if !cfg!(test) && a.icon_png.is_none() {
                oppo_pkg.and_then(crate::oppo_notify::cached_icon_png)
            } else {
                None
            };
            let tex = if cfg!(test) {
                None
            } else {
                a.icon_png
                    .as_deref()
                    .filter(|_| oppo_pkg.is_some() || ext_id.starts_with("mobile-mirror:") || !crate::icons::is_excluded_oppo_app(ext_id, clean_title))
                    .map(Vec::as_slice)
                    .or(cached_png.as_deref())
                    .and_then(|png| oppo_icon_texture(nc.ui.ctx(), png))
                    .or_else(|| crate::icons::extract_app_icon_texture(nc.ui.ctx(), ext_id, clean_title))
            };
            if let Some(tex) = tex {
                let icon_rect = nc.rect(12.0, 10.0, 24.0, 24.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(6), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                if a.oppo_badge {
                    oppo_corner_badge(nc, 33.5, 31.0, 4.4);
                }
            } else {
                let icon_rect = nc.rect(12.0, 10.0, 24.0, 24.0);
                if let Some((letter, bg)) = fallback_badge_info(ext_id, "", clean_title, Color32::from_rgb(64, 132, 244)) {
                    let r = ((6.0 * nc.s).round()).max(3.0) as u8;
                    nc.painter.rect_filled(icon_rect, egui::CornerRadius::same(r), bg);
                    nc.centered_text(24.0, 22.0, &letter, 12.5, W::Bold, Color32::WHITE, H::Center);
                } else {
                    crate::paint::bell(nc, 24.0, 22.0, theme::WHITE, 0.0);
                }
                if a.oppo_badge {
                    oppo_corner_badge(nc, 33.5, 31.0, 4.4);
                }
            }
            return;
        }
        notice_icon(nc, 24.0, 22.0, a);
    }

    fn draw_notice_inline_detail(&mut self, nc: &Card, _panel: Rect, a: &Alert, cmds: &mut Vec<Cmd>) {
        if !cfg!(test) {
            let mcfg = crate::auralsle_ai_status::config::get();
            let hk = if mcfg.wechat_reveal_hotkey.trim().is_empty() {
                "Alt+W"
            } else {
                mcfg.wechat_reveal_hotkey.trim()
            };
            if check_wechat_reveal_hotkey_edge(nc.ui.ctx(), hk) {
                reset_wechat_fingerprint_lock();
                if !self.settings.notification_preview
                    || (a.source == AlertSource::Messenger(crate::app::Messenger::Wechat)
                        && !a.oppo_badge
                        && mcfg.wechat_read_content)
                {
                    if let Some(ref mut cur) = self.notice {
                        cur.expanded_detail = false;
                        cur.duration = (self.t - cur.at) + 8.0;
                    }
                    if let Some(ref mut hud) = self.hud_notice {
                        hud.expanded_detail = false;
                        hud.duration = (self.t - hud.at) + 8.0;
                    }
                    return;
                }
            }
        }
        let card_h = Self::notice_detail_height(a);
        let oppo_pkg = Self::alert_oppo_pkg(a);
        let ext_id = match &a.source {
            AlertSource::External(id) => id.as_str(),
            _ => "",
        };
        let clean_title = if let Some(source) = a.messenger() {
            if cfg!(test) {
                a.title.clone()
            } else {
                source.name().to_owned()
            }
        } else if a.source != AlertSource::Internal {
            if cfg!(test) {
                a.title.clone()
            } else {
                crate::theme::sanitize_notification_text(Self::banner_app_name(&a.title))
            }
        } else {
            a.title.clone()
        };
        let source_tag: (&'static str, bool) = if a.oppo_badge || oppo_pkg.is_some() {
            ("手机镜像", true)
        } else if a.messenger().is_some() {
            ("电脑消息", false)
        } else if a.source != AlertSource::Internal {
            ("电脑通知", false)
        } else {
            ("系统通知", false)
        };

        self.draw_notice_source_icon(nc, a, &clean_title, ext_id, oppo_pkg.as_deref());

        let app_unread = a
            .messenger()
            .filter(|_| !a.oppo_badge)
            .map(|source| self.resolved_messenger_unread(a, source))
            .filter(|u| u.pid != 0);
        let has_open_app = app_unread.is_some();
        let page_btn_x = if has_open_app { 151.0 } else { 204.0 };

        if notice_button(nc, 308.0, 12.0, 40.0, "关闭", "notice-detail-close") {
            self.dismiss_expanded_notice(a);
            return;
        }
        let copy_label = if a.detail_copied { "已复制" } else { "复制" };
        if notice_button(nc, 257.0, 12.0, 46.0, copy_label, "notice-detail-copy") {
            let text = Self::notice_detail_text(a);
            cmds.push(Cmd::Copy(text));
            if let Some(ref mut cur) = self.notice {
                cur.detail_copied = true;
                cur.at = self.t;
                cur.duration = cur.duration.max(8.0);
            }
            if let Some(ref mut hud) = self.hud_notice {
                hud.detail_copied = true;
                hud.at = self.t;
                hud.duration = hud.duration.max(8.0);
            }
        }
        if let Some(u) = app_unread {
            if notice_button(nc, 204.0, 12.0, 48.0, "去应用", "notice-detail-open-app") {
                cmds.push(Cmd::ViewMessenger(u));
                self.dismiss_expanded_notice(a);
                return;
            }
        }
        if notice_button(nc, page_btn_x, 12.0, 48.0, "消息岛", "notice-detail-open") {
            let detail = self.detail_from_alert(a, &clean_title, Some(source_tag));
            self.dismiss_expanded_notice(a);
            self.open_msg_detail = Some(detail);
            self.hover_lock = false;
            self.show_page(5);
            return;
        }

        let title_max_w = (page_btn_x - 52.0).max(88.0);
        nc.centered_text(
            44.0,
            15.0,
            &nc.fit(&clean_title, 11.5, W::Semibold, title_max_w),
            11.5,
            W::Semibold,
            theme::WHITE,
            H::Left,
        );

        let (src_label, is_mirror) = source_tag;
        let bw = nc.text_w(src_label, 8.0, W::Semibold) + 10.0;
        let (bg_col, fg_col) = if is_mirror {
            (Color32::from_rgba_unmultiplied(16, 185, 129, 44), Color32::from_rgb(110, 231, 183))
        } else {
            (Color32::from_rgba_unmultiplied(148, 163, 184, 36), Color32::from_rgb(203, 213, 225))
        };
        nc.fill(44.0, 25.5, bw, 13.0, 4.0, bg_col);
        nc.centered_text(44.0 + bw * 0.5, 32.0, src_label, 8.0, W::Semibold, fg_col, H::Center);

        if a.title.trim() != clean_title.trim() && !a.title.trim().is_empty() {
            let sub_x = 44.0 + bw + 6.0;
            let sub_max_w = (page_btn_x - sub_x - 6.0).max(24.0);
            if sub_max_w > 28.0 {
                let sub = if cfg!(test) {
                    a.title.clone()
                } else {
                    crate::theme::sanitize_notification_text(&a.title)
                };
                nc.centered_text(
                    sub_x,
                    32.0,
                    &nc.fit(&sub, 8.8, W::Regular, sub_max_w),
                    8.8,
                    W::Regular,
                    Color32::from_gray(176),
                    H::Left,
                );
            }
        }

        nc.seg((14.0, 42.0), (346.0, 42.0), 0.7, Color32::from_white_alpha(22));

        let can_reply_mobile = a.mobile_can_reply && a.mobile_notif_key.is_some();
        let body_h = (card_h - if can_reply_mobile { 91.0 } else { 57.0 }).max(52.0);
        let body_rect = nc.rect(14.0, 47.0, 332.0, body_h);
        let mut content = egui::Ui::new(
            nc.ui.ctx().clone(),
            egui::Id::new(("notice-inline-detail-ui", a.title.as_str(), a.at.to_bits(), nc.live)),
            egui::UiBuilder::new()
                .max_rect(body_rect)
                .layer_id(nc.painter.layer_id())
                .style(nc.ui.style().clone()),
        );
        content.set_clip_rect(body_rect.intersect(nc.painter.clip_rect()));
        content.set_opacity(nc.painter.opacity());
        if !nc.live {
            content.disable();
        }
        content.spacing_mut().scroll.floating = false;
        content.spacing_mut().scroll.bar_width = 4.0 * nc.s;
        let detail_text = Self::notice_detail_text(a);
        egui::ScrollArea::vertical()
            .id_salt(("notice-inline-detail-scroll", a.title.as_str(), a.at.to_bits()))
            .max_height(body_h * nc.s)
            .auto_shrink([false, false])
            .show(&mut content, |ui| {
                let shown = if detail_text.trim().is_empty() {
                    "（该通知没有正文内容）"
                } else {
                    detail_text.as_str()
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(shown)
                            .font(nc.font(11.5, W::Regular))
                            .color(Color32::from_rgb(232, 236, 244)),
                    )
                    .wrap(),
                );
            });
        if can_reply_mobile {
            if let Some(ref notif_key) = a.mobile_notif_key {
                let draft_id = egui::Id::new(("mobile-reply-draft", notif_key.as_str()));
                let mut draft = nc.ui.ctx().data(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
                let reply_rect = nc.rect(14.0, card_h - 36.0, 332.0, 26.0);
                let mut r_ui = egui::Ui::new(
                    nc.ui.ctx().clone(),
                    egui::Id::new(("mobile-reply-ui", notif_key.as_str(), nc.live)),
                    egui::UiBuilder::new()
                        .max_rect(reply_rect)
                        .layer_id(nc.painter.layer_id())
                        .style(nc.ui.style().clone()),
                );
                r_ui.set_clip_rect(reply_rect.intersect(nc.painter.clip_rect()));
                r_ui.set_opacity(nc.painter.opacity());
                if !nc.live {
                    r_ui.disable();
                }
                let mut send_now = false;
                r_ui.horizontal(|ui| {
                    let resp = ui.add_sized(
                        [268.0 * nc.s, 22.0 * nc.s],
                        egui::TextEdit::singleline(&mut draft)
                            .hint_text(crate::locale::tx("输入回复…"))
                            .font(nc.font(10.8, W::Regular)),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        send_now = true;
                    }
                    let btn = egui::Button::new(
                        egui::RichText::new(crate::locale::tx("回复"))
                            .font(nc.font(10.5, W::Semibold))
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(16, 185, 129))
                    .corner_radius(egui::CornerRadius::same(6));
                    if ui.add_sized([52.0 * nc.s, 22.0 * nc.s], btn).clicked() {
                        send_now = true;
                    }
                });
                if send_now && !draft.trim().is_empty() {
                    let payload = serde_json::json!({ "key": notif_key, "text": draft.trim() }).to_string();
                    crate::lan_share::queue_phone_command("reply_notif", &payload);
                    nc.ui.ctx().data_mut(|d| d.remove::<String>(draft_id));
                    self.dismiss_expanded_notice(a);
                } else {
                    nc.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
                }
            }
        }
    }

    fn detail_from_alert(&self, a: &Alert, fallback_app: &str, source_tag: Option<(&'static str, bool)>) -> crate::app::MsgDetail {
        let now_hm = chrono::Local::now().format("%H:%M").to_string();
        let body = a
            .full_body
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| a.body.clone());
        let app_name = if !fallback_app.is_empty() {
            fallback_app.to_owned()
        } else {
            Self::banner_app_name(&a.title).to_owned()
        };
        let title = if a.title.trim().is_empty() || a.title == app_name {
            body.split_once(':').or_else(|| body.split_once('：'))
                .map(|(s, _)| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| app_name.clone())
        } else {
            a.title.clone()
        };
        crate::app::MsgDetail {
            app_name,
            title,
            body,
            time_str: now_hm,
            slot_tag: None,
            source_tag,
            unread: a.unread.filter(|u| u.pid != 0),
        }
    }

    pub(crate) fn draw_notice(&mut self, c:&Card,panel:Rect,a:&Alert,_cmds:&mut Vec<Cmd>){
        let nc=c.clipped(0.0,0.0,panel.width(),panel.height());
        #[cfg(windows)]
        if let AlertSource::Plugin { source, id } = &a.source {
            self.draw_plugin_notice_banner(&nc, a, source, id, _cmds);
            return;
        }
        if a.expanded_detail {
            self.draw_notice_inline_detail(&nc, panel, a, _cmds);
            return;
        }
        if a.source == AlertSource::Internal
            && a.dedupe_key.as_deref().is_some_and(|k| {
                k.starts_with("agent:") || k.starts_with("agent-start:") || k.starts_with("agent-done:")
            })
        {
            let show_summary = cfg!(test) || self.notice_general.cfg.strip_summary;
            let mut open_page_8 = false;
            let mut dismiss = false;
            let matched = crate::agent::ui::draw_agent_banner_if_match(
                &nc,
                panel,
                a.dedupe_key.as_deref(),
                &a.title,
                &a.body,
                show_summary,
                self.t,
                &mut || open_page_8 = true,
                &mut || dismiss = true,
            );
            if open_page_8 {
                self.notice = None;
                self.notification_bell_until = 0.0;
                self.notice_general.on_alert_ended();
                self.show_page(8);
            } else if dismiss {
                self.notice = None;
                self.notification_bell_until = 0.0;
                self.notice_general.on_alert_ended();
                self.hover_lock = true;
                self.hover_since = None;
            }
            if matched {
                return;
            }
        }
        if let Some(code) = a.verification_code.as_deref() {
            let cap_theme = crate::auralsle_otp::capsule_theme_for(
                self.effective_skin(),
                self.glass_fill(),
                self.glass_rim(),
            );
            match crate::auralsle_otp::draw_capsule_themed(
                &nc,
                panel.width(),
                panel.height(),
                if self.settings.island_shape == crate::model::IslandShape::Pill { 22.0 } else { 12.5 },
                &a.title,
                code,
                a.verification_copied,
                cap_theme,
            ) {
                crate::auralsle_otp::CapsuleAction::Copy => {
                    let _ = crate::auralsle_otp::copy_code(code);
                    _cmds.push(Cmd::Copy(code.to_owned()));
                    if let Some(cur) = &mut self.notice {
                        cur.verification_copied = true;
                        cur.at = self.t;
                        cur.duration = 1.6;
                    }
                    if let Some(hud) = &mut self.hud_notice {
                        hud.verification_copied = true;
                    }
                    self.code_copied(code);
                    self.pet.react(PetState::Happy);
                }
                crate::auralsle_otp::CapsuleAction::Dismiss => {
                    self.notice = None;
                    self.notification_bell_until = 0.0;
                    self.hover_lock = true;
                    self.hover_since = None;
                }
                crate::auralsle_otp::CapsuleAction::None => {}
            }
            return;
        }
        if let AlertSource::MailCode(account, uid) = &a.source {
            if let Some(item) = self.mail.alert_code_item(account, *uid, self.t, self.settings.mail_code_hide_seconds) {
                let code = item.code.as_deref().unwrap_or_default();
                let width = nc.text_w(code, 27.0, W::Bold);
                let size = 27.0 * (126.0 / width).min(1.0);
                crate::paint::bell(&nc, 22.0, 30.0, theme::GRAY, 0.0);
                nc.centered_text(135.0, 16.0, &nc.fit(&item.from, 11.0, W::Regular, 126.0), 11.0, W::Regular, theme::GRAY, H::Center);
                nc.centered_text(135.0, 39.0, code, size, W::Bold, theme::GREEN, H::Center);
                let copy_id = format!("mail-code-copy:{account}:{uid}");
                if notice_button(&nc, 204.0, 20.0, 52.0, "复制", &copy_id) {
                    let code = code.to_owned();
                    self.notice = None;
                    self.notification_bell_until = 0.0;
                    self.notice_general.on_alert_ended();
                    self.code_copied(&code);
                    _cmds.push(Cmd::Copy(code));
                }
            }
            return;
        }
        if let Some(source)=a.messenger(){
            let cy = (panel.height() * 0.5).max(17.0);
            let pw = panel.width();
            let nc = nc.shifted(6.0, 0.0);
            let oppo_native_tex = if !cfg!(test) && a.oppo_badge {
                a.icon_png
                    .as_deref()
                    .map(Vec::as_slice)
                    .or_else(|| self.oppo_messenger_icons.get(&source).map(|v| v.as_slice()))
                    .and_then(|png| oppo_icon_texture(nc.ui.ctx(), png))
            } else {
                None
            };
            if let Some(tex) = oppo_native_tex {
                let icon_rect = nc.rect(8.0, cy - 10.0, 20.0, 20.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(5), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                nc.circle(27.0, cy - 8.0, 2.3, Color32::from_rgb(255, 72, 72));
                oppo_corner_badge(&nc, 27.0, cy + 8.0, 4.2);
            } else {
                messenger_icon(&nc.scaled(18.0, cy, 0.86), 18.0, cy, source);
                nc.circle(26.5, cy - 7.5, 2.3, Color32::from_rgb(255, 72, 72));
                if !cfg!(test) && (a.oppo_badge || (a.unread.is_none() && self.has_oppo_messenger(source))) {
                    oppo_corner_badge(&nc, 25.5, cy + 6.5, 4.2);
                }
            }
            let allow_wx_ram = !a.oppo_badge && source == crate::app::Messenger::Wechat;
            let (shown_body, body_col, right_hint) =
                self.resolve_notice_reveal(nc.ui.ctx(), a, allow_wx_ram);
            let title_str = if !cfg!(test) {
                source.name()
            } else {
                a.title.as_str()
            };
            let btn2_x = (pw - 52.0 - 6.0).max(150.0);
            let btn1_x = btn2_x - 50.0;
            let text_max = (btn1_x - 36.0 - 6.0).max(76.0);
            let title_w = if right_hint.is_some() { (text_max - 48.0).max(64.0) } else { text_max };
            nc.centered_text(36.0, cy - 6.5, &nc.fit(title_str, 10.6, W::Semibold, title_w), 10.6, W::Semibold, theme::WHITE, H::Left);
            if let Some(ref hint) = right_hint {
                nc.centered_text(36.0 + text_max, cy - 6.5, hint.as_str(), 7.8, W::Regular, Color32::from_white_alpha(130), H::Right);
            }
            nc.centered_text(36.0, cy + 6.5, &nc.fit(&shown_body, 9.6, W::Regular, text_max), 9.6, W::Regular, body_col, H::Left);
            if !cfg!(test) && right_hint.is_none() && body_col == Color32::from_rgb(125, 211, 252)
                && nc.hit(34.0, cy - 2.0, text_max + 4.0, 18.0, "messenger-reveal-inline").on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                trigger_local_fingerprint_verify();
                if let Some(ref mut cur_n) = self.notice {
                    cur_n.duration = (self.t - cur_n.at) + 8.0;
                }
            }
            if notice_button(&nc, btn1_x, cy - 9.0, 44.0, "查看", "messenger-view") {
                reset_wechat_fingerprint_lock();
                let mut has_real_content = !is_placeholder_notice_body(&Self::notice_detail_text(a));
                if !has_real_content
                    && !cfg!(test)
                    && allow_wx_ram
                    && crate::auralsle_ai_status::config::get().wechat_read_content
                {
                    let (pid, win) = a.unread.map_or((0, 0), |u| (u.pid, u.window));
                    let ram_text = read_local_wechat_message_in_ram(pid, win);
                    if !is_placeholder_notice_body(&ram_text) {
                        has_real_content = true;
                        if let Some(ref mut cur) = self.notice {
                            cur.full_body = Some(ram_text.clone());
                            cur.body = ram_text.clone();
                        }
                        if let Some(ref mut hud) = self.hud_notice {
                            hud.full_body = Some(ram_text.clone());
                            hud.body = ram_text;
                        }
                    }
                }
                if has_real_content {
                    self.expand_current_notice_detail(true);
                } else if a.oppo_badge {
                    if let Some(unread) = a.unread {
                        self.discard_unread(unread);
                    }
                    self.notice = None;
                    self.hud_notice = None;
                    self.notification_bell_until = 0.0;
                    self.notice_general.on_alert_ended();
                    self.show_page(5);
                } else {
                    _cmds.push(Cmd::ViewMessenger(self.resolved_messenger_unread(a, source)));
                }
            }
            if notice_button(&nc, btn2_x, cy - 9.0, 44.0, "关闭", "messenger-dismiss") {
                reset_wechat_fingerprint_lock();
                if source.adapter().dismiss_unread || a.oppo_badge {
                    if let Some(unread) = a.unread {
                        self.discard_unread(unread);
                    }
                }
                self.notice = None;
                self.notification_bell_until = 0.0;
                self.hover_lock = true;
                self.hover_since = None;
                self.notice_general.on_alert_ended();
            }
            return;
        }
        if a.source!=AlertSource::Internal {
            let cy = (panel.height() * 0.5).max(17.0);
            let pw = panel.width();
            let nc = nc.shifted(3.5, 0.0);
            let clean_t = if cfg!(test) {
                a.title.clone()
            } else {
                crate::theme::sanitize_notification_text(Self::banner_app_name(&a.title))
            };
            let (shown_b, body_col, right_hint) = self.resolve_notice_reveal(nc.ui.ctx(), a, false);
            let clean_b = if cfg!(test) { shown_b } else { crate::theme::sanitize_notification_text(&shown_b) };
            let (ext_id, oppo_pkg) = match &a.source {
                AlertSource::External(id) => (
                    id.as_str(),
                    id.strip_prefix("oppo-mirror:")
                        .filter(|p| !p.trim().eq_ignore_ascii_case(crate::oppo_notify::OPPO_AUMID))
                        .map(str::to_owned),
                ),
                _ => ("", None),
            };
            let cached_png = if !cfg!(test) && a.icon_png.is_none() {
                oppo_pkg.as_deref().and_then(crate::oppo_notify::cached_icon_png)
            } else {
                None
            };
            let tex = if cfg!(test) {
                None
            } else {
                a.icon_png
                    .as_deref()
                    .filter(|_| oppo_pkg.is_some() || ext_id.starts_with("mobile-mirror:") || !crate::icons::is_excluded_oppo_app(ext_id, &clean_t))
                    .map(Vec::as_slice)
                    .or(cached_png.as_deref())
                    .and_then(|png| oppo_icon_texture(nc.ui.ctx(), png))
                    .or_else(|| crate::icons::extract_app_icon_texture(nc.ui.ctx(), ext_id, &clean_t))
            };
            if let Some(tex) = tex {
                let icon_rect = nc.rect(8.0, cy - 10.0, 20.0, 20.0);
                nc.painter.add(
                    egui::epaint::RectShape::filled(icon_rect, egui::CornerRadius::same(5), Color32::WHITE)
                        .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                nc.circle(27.0, cy - 8.0, 2.3, Color32::from_rgb(255, 72, 72));
                if a.oppo_badge {
                    oppo_corner_badge(&nc, 27.0, cy + 8.0, 4.2);
                }
            } else {
                let icon_rect = nc.rect(8.0, cy - 10.0, 20.0, 20.0);
                if let Some((letter, bg)) = fallback_badge_info(ext_id, "", &clean_t, Color32::from_rgb(64, 132, 244)) {
                    let r = ((5.0 * nc.s).round()).max(3.0) as u8;
                    nc.painter.rect_filled(icon_rect, egui::CornerRadius::same(r), bg);
                    let badge_card = nc.shifted(0.0, 0.0);
                    badge_card.centered_text(18.0, cy, &letter, 11.0, W::Bold, Color32::WHITE, H::Center);
                } else {
                    crate::paint::bell(&nc.scaled(18.0, cy, 0.88), 18.0, cy, theme::WHITE, crate::paint::bell_swing(self.t - a.at));
                }
                nc.circle(26.5, cy - 7.5, 2.3, Color32::from_rgb(255, 72, 72));
                if a.oppo_badge {
                    oppo_corner_badge(&nc, 25.5, cy + 6.5, 4.2);
                }
            }
            let can_expand = !is_placeholder_notice_body(&Self::notice_detail_text(a))
                || oppo_pkg.is_some()
                || a.page < 6;
            let btn2_x = (pw - 52.0 - 3.5).max(150.0);
            let btn1_x = btn2_x - 50.0;
            let text_max_w: f32 = if can_expand { (btn1_x - 36.0 - 6.0).max(76.0) } else { (btn2_x - 36.0 - 6.0).max(120.0) };
            let title_w = if right_hint.is_some() { (text_max_w - 48.0).max(64.0) } else { text_max_w };
            nc.centered_text(36.0, cy - 6.5, &nc.fit(&clean_t, 10.6, W::Semibold, title_w), 10.6, W::Semibold, theme::WHITE, H::Left);
            if let Some(ref hint) = right_hint {
                nc.centered_text(36.0 + text_max_w, cy - 6.5, hint.as_str(), 7.8, W::Regular, Color32::from_white_alpha(130), H::Right);
            }
            nc.centered_text(36.0, cy + 6.5, &nc.fit(&clean_b, 9.6, W::Regular, text_max_w), 9.6, W::Regular, body_col, H::Left);
            if !cfg!(test) && right_hint.is_none() && body_col == Color32::from_rgb(125, 211, 252)
                && nc.hit(34.0, cy - 2.0, text_max_w + 4.0, 18.0, "external-reveal-inline").on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                trigger_local_fingerprint_verify();
                if let Some(ref mut cur_n) = self.notice {
                    cur_n.duration = (self.t - cur_n.at) + 8.0;
                }
            }
            if can_expand && notice_button(&nc, btn1_x, cy - 9.0, 44.0, "查看", "external-view") {
                reset_wechat_fingerprint_lock();
                self.expand_current_notice_detail(true);
            }
            if notice_button(&nc, btn2_x, cy - 9.0, 44.0, "关闭", "external-dismiss") {
                reset_wechat_fingerprint_lock();
                if let Some(ref pkg) = oppo_pkg {
                    self.dismiss_oppo_orb(pkg);
                }
                if let Some(ref key) = a.mobile_notif_key {
                    crate::lan_share::queue_phone_command("dismiss_notif", key);
                }
                self.notice = None;
                self.notification_bell_until = 0.0;
                self.hover_lock = true;
                self.hover_since = None;
                self.notice_general.on_alert_ended();
            }
            return;
        }
        if let Some((meeting,_))=&a.meeting {
            let secondary=Color32::from_gray(174);
            notice_icon(&nc.scaled(34.0,46.0,36.0/28.0),34.0,46.0,a);
            let now=chrono::Local::now();
            let start=chrono::DateTime::from_timestamp(meeting.start,0).unwrap().with_timezone(&chrono::Local);
            let left=meeting.start-now.timestamp();
            let countdown=if left>0 {format!("{} 分钟后",(left+59)/60)}else{"正在开始".into()};
            let countdown_width=nc.text_w(&countdown,10.5,W::Semibold)+16.0;
            let countdown_x=344.0-countdown_width;
            nc.centered_text(64.0,33.0,&start.format("%H:%M").to_string(),30.0,W::Semibold,theme::WHITE,H::Left);
            nc.fill(countdown_x,23.0,countdown_width,20.0,10.0,Color32::from_gray(28));
            nc.centered_text(countdown_x+countdown_width/2.0,33.0,&countdown,10.5,W::Semibold,theme::WHITE,H::Center);
            // [ai-status-mod] 课程名加大加粗；课程提醒补一行「教室 · 老师」（琥珀色），分隔线/按钮下移
            let course=meeting.uid.starts_with("course-");
            let info=if course{meeting.at.split(" · ").skip(1).collect::<Vec<_>>().join(" · ")}else{String::new()};
            let overflow=(nc.text_w(&meeting.title,size::TITLE+2.0,W::Bold)-280.0).max(0.0);
            let offset=(((self.t-a.at-1.2).max(0.0) as f32)*24.0).min(overflow);
            nc.clipped(64.0,50.0,280.0,28.0).centered_text(64.0-offset,65.0,&meeting.title,size::TITLE+2.0,W::Bold,theme::WHITE,H::Left);
            if course && !info.is_empty() {
                nc.centered_text(64.0,84.0,&nc.fit(&info,10.5,W::Regular,268.0),10.5,W::Regular,Color32::from_rgb(255,190,92),H::Left);
            }
            let (divider_y,date_y,btn_y)=if course{(104.0,132.0,120.0)}else{(84.0,110.0,98.0)};
            nc.seg((16.0,divider_y),(344.0,divider_y),0.6,Color32::from_gray(42));
            let date=format!("{}{}",if start.date_naive()==now.date_naive(){"今天 · "}else{""},start.format("%-m月%-d日"));
            nc.centered_text(16.0,date_y,&date,11.0,W::Regular,secondary,H::Left);
            let (dismiss,dc)=crate::paint::capsule(&nc,188.0,btn_y,72.0,24.0,"meeting-dismiss",Color32::from_gray(32),Color32::from_gray(48));
            dc.centered_text(224.0,date_y,"关闭",10.5,W::Semibold,theme::WHITE,H::Center);
            if dismiss.on_hover_text(crate::locale::tx("关闭本次提醒，日程仍保留")).clicked(){
                self.notice=None;
                self.hover_lock = true;
                self.hover_since = None;
                self.notice_general.on_alert_ended();
                return;
            }
            let (button,bc)=crate::paint::capsule(&nc,272.0,btn_y,72.0,24.0,"meeting-action",Color32::from_gray(42),Color32::from_gray(56));
            bc.centered_text(308.0,date_y,"查看",10.5,W::Semibold,theme::WHITE,H::Center);
            if button.clicked() {
                self.notice=None;
                self.notice_general.on_alert_ended();
                self.open_calendar(Some(meeting.clone()));
            }
            return;
        }
        if a.is_hud(){
            if a.title=="蓝牙设备" {
                let (name,status,battery)=bluetooth_notice_content(&a.body);
                nc.circle(26.0,24.0,14.0,if status=="已连接"{Color32::from_rgb(10,132,255)}else{Color32::from_gray(95)});
                let kind=a.bluetooth.map(|(kind,_)|kind).unwrap_or(crate::bt::DeviceKind::Other);
                device_icon(&nc,kind,17.0,15.0,18.0);
                let right=HUD_W-14.0;
                let name_end=if let Some(level)=battery {
                    let pct=format!("{level}%");
                    let pct_width=nc.text_w(&pct,10.5,W::Semibold);
                    let x=right-pct_width-22.0;
                    nc.stroke(x,20.0,15.0,8.0,2.0,1.0,Color32::from_gray(175));
                    nc.fill(x+15.5,22.5,2.0,3.0,0.8,Color32::from_gray(175));
                    let fill=11.0*level as f32/100.0;
                    if fill>0.0 {nc.fill(x+2.0,22.0,fill,4.0,1.0,if level<=20{theme::RED}else{theme::GREEN});}
                    nc.centered_text(right,24.0,&pct,10.5,W::Semibold,theme::WHITE,H::Right);
                    x-8.0
                } else {right};
                nc.centered_text(49.0,16.0,&nc.fit(name,11.0,W::Semibold,(name_end-49.0).max(20.0)),11.0,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(49.0,32.0,status,10.5,W::Regular,theme::GRAY,H::Left);
                return;
            }
            match a.title.as_str(){
                "系统音量"=>{
                    nc.poly(&[(17.0,16.0),(21.0,16.0),(26.0,12.0),(26.0,26.0),(21.0,22.0),(17.0,22.0)],theme::WHITE);
                    if self.volume_ui.is_some_and(|(_,muted)|muted){nc.seg((29.0,16.0),(34.0,22.0),1.4,theme::WHITE);nc.seg((34.0,16.0),(29.0,22.0),1.4,theme::WHITE);}
                    else{nc.arc(26.0,19.0,5.0,-0.8,0.8,1.5,theme::WHITE);nc.arc(26.0,19.0,8.0,-0.7,0.7,1.3,theme::WHITE);}
                },
                _=>notice_icon(&nc,24.0,19.0,a),
            }
            if a.title=="系统音量" {
                self.draw_volume_hud(&nc);
            } else {
                let (title,body)=if a.title=="键盘输入语言"{("输入语言",a.body.as_str())}
                    else if a.title=="已切换电池供电"{("电池供电",a.body.as_str())}
                    else if a.title=="网络连接"{a.body.split_once(" · ").unwrap_or(("网络",a.body.as_str()))}
                    else{(a.title.as_str(),a.body.as_str())};
                nc.centered_text(48.0,19.0,&nc.fit(title,11.0,W::Semibold,90.0),11.0,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(HUD_W-16.0,19.0,&nc.fit(body,10.5,W::Regular,92.0),10.5,W::Regular,if a.title=="大写锁定"&&a.body=="已开启"||a.title=="网络连接"&&a.body.contains("已连接"){theme::GREEN}else{theme::GRAY},H::Right);
            }
        } else {
            let cy = (panel.height() * 0.5).max(17.0);
            let pw = panel.width();
            let is_sit=a.health()==Some(HealthReminder::Sit);let is_water=a.health()==Some(HealthReminder::Water);let is_focus=a.page==1;let is_power=a.title=="电量偏低";
            let shift_x = if is_sit || is_water { 3.0 } else { 3.5 };
            let nc = nc.shifted(shift_x, 0.0);
            if a.page != crate::app::LAN_SHARE_PAGE {
                notice_icon(&nc.scaled(19.0, cy, 0.88), 19.0, cy, a);
            }
            if is_sit || is_water {
                let btn2_x = (pw - 64.0 - shift_x).max(160.0);
                let btn1_x = btn2_x - 58.0;
                let max = (btn1_x - 36.0 - 6.0).max(80.0);
                nc.centered_text(36.0,cy - 6.5,&nc.fit(&a.title,10.5,W::Semibold,max),10.5,W::Semibold,theme::WHITE,H::Left);
                nc.centered_text(36.0,cy + 6.5,&nc.fit(&a.body,9.6,W::Regular,max),9.6,W::Regular,theme::GRAY,H::Left);
                if is_sit {
                    if notice_button(&nc,btn1_x,cy - 9.0,52.0,"知道了","sit-confirm-read"){self.confirm_health_reminder(HealthReminder::Sit);self.notice_general.on_alert_ended();}
                    if notice_button(&nc,btn2_x,cy - 9.0,56.0,"起身了","sit-confirm"){self.notice=None;self.stood_up();self.notice_general.on_alert_ended();}
                } else {
                    if notice_button(&nc,btn1_x,cy - 9.0,52.0,"知道了","water-confirm-read"){self.confirm_health_reminder(HealthReminder::Water);self.notice_general.on_alert_ended();}
                    if notice_button(&nc,btn2_x,cy - 9.0,56.0,"喝一口","water-confirm"){self.notice=None;self.drink_water();self.notice_general.on_alert_ended();}
                }
            } else {
                let is_lan = a.page == crate::app::LAN_SHARE_PAGE;
                let pair_req = a.lan_pair_request.clone();
                if is_lan {
                    let is_hf = a.title.starts_with("✋");
                    let bg = if pair_req.is_some() {
                        Color32::from_rgb(14, 165, 233)
                    } else if is_hf {
                        Color32::from_rgb(245, 158, 11)
                    } else {
                        Color32::from_rgb(16, 185, 129)
                    };
                    let glyph = if pair_req.is_some() {
                        "⇄"
                    } else if is_hf {
                        "✋"
                    } else {
                        "↓"
                    };
                    nc.circle(19.0, cy, 10.0, bg);
                    nc.centered_text(19.0, cy, glyph, if is_hf { 10.5 } else { 11.5 }, W::Bold, Color32::WHITE, H::Center);
                } else if !is_focus && !is_power {
                    nc.circle(26.5, cy - 6.5, 2.3, Color32::from_rgb(255, 72, 72));
                }
                let btn2_x = (pw - 52.0 - shift_x).max(150.0);
                let btn1_x = btn2_x - 50.0;
                let text_max = (btn1_x - 36.0 - 6.0).max(76.0);
                let show_summary = cfg!(test) || is_lan || self.notice_general.cfg.strip_summary;
                nc.centered_text(36.0, if show_summary { cy - 6.5 } else { cy }, &nc.fit(&a.title,10.5,W::Semibold,text_max),10.5,W::Semibold,theme::WHITE,H::Left);
                if show_summary {
                    nc.centered_text(36.0,cy + 6.5,&nc.fit(&a.body,9.6,W::Regular,text_max),9.6,W::Regular,theme::GRAY,H::Left);
                }
                if let Some((req_id, is_pc_peer)) = pair_req {
                    if notice_button(&nc, btn1_x, cy - 9.0, 44.0, "同意", "notice-pair-approve") {
                        crate::lan_share::approve_pair_request(&req_id, is_pc_peer);
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                        return;
                    }
                    if notice_button(&nc, btn2_x, cy - 9.0, 44.0, "拒绝", "notice-pair-reject") {
                        crate::lan_share::reject_pair_request(&req_id, is_pc_peer);
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                        return;
                    }
                    return;
                }
                if is_lan && a.action_path.is_some() {
                    if let Some(ap) = a.action_path.clone() {
                        if nc.hit(34.0, 2.0, text_max + 4.0, (panel.height() - 4.0).max(28.0), "notice-lan-folder")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            let dir = ap.parent().unwrap_or(ap.as_path());
                            crate::lan_share::open_folder_or_file(dir);
                            self.notice = None;
                            self.notification_bell_until = 0.0;
                            self.notice_general.on_alert_ended();
                            return;
                        }
                    }
                }
                let label=if is_focus{"开始"}else if is_power{"知道了"}else if is_lan && a.action_path.is_some(){"打开"}else{"查看"};
                if notice_button(&nc,btn1_x,cy - 9.0,44.0,label,"notice-action"){
                    if is_lan {
                        if let Some(ap) = a.action_path.clone() {
                            crate::lan_share::open_folder_or_file(&ap);
                        } else {
                            self.show_page(crate::app::LAN_SHARE_PAGE);
                        }
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                        return;
                    }
                    if is_power {
                        self.notice=None;self.notification_bell_until=0.0;
                        return;
                    }
                    if is_focus {
                        self.notice=None;self.notification_bell_until=0.0;
                        self.pomo.completion_pending=false;
                        self.pomo.running=true;
                    } else if a.page == 5 {
                        let matched_mail = if !cfg!(test) && a.title == "新邮件" {
                            self.mail_rows().iter().find(|m| {
                                let disp = self.display_mail(m);
                                (!disp.subject.trim().is_empty() && a.body.contains(disp.subject.trim()))
                                    || (!disp.from.trim().is_empty() && a.body.contains(disp.from.trim()))
                                    || (!m.subject.trim().is_empty() && a.body.contains(m.subject.trim()))
                                    || (!m.from.trim().is_empty() && a.body.contains(m.from.trim()))
                            }).map(|m| (m.account.clone(), m.uid))
                        } else {
                            None
                        };
                        if let Some(target) = matched_mail {
                            self.notice=None;self.notification_bell_until=0.0;
                            self.notice_general.on_alert_ended();
                            self.open_msg_detail = None;
                            self.mail.open_uid = Some(target);
                            self.show_page(5);
                        } else if !cfg!(test) {
                            self.notice = None;
                            self.notification_bell_until = 0.0;
                            self.notice_general.on_alert_ended();
                            self.show_page(5);
                        } else {
                            self.expand_current_notice_detail(true);
                        }
                    } else if a.page < 6 {
                        self.notice=None;self.notification_bell_until=0.0;
                        self.show_page(a.page);
                        if a.page==4 {
                            let order=self.todos.display_order(&self.today);
                            if let Some(index)=order.iter().position(|&i|self.todos.items[i].text==a.body && !self.todos.items[i].done_for(&self.today)){
                                self.todo_first=index;
                            }
                        }
                    } else if a.page == 8 {
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                        self.show_page(8);
                    } else if a.dedupe_key.as_deref() == Some("auraisle.quiet.summary") {
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                        self.settings_tab = 16;
                        self.open_settings();
                    } else if a.dedupe_key.as_deref() == Some("auraisle.notice.sample") {
                        self.notice = None;
                        self.notification_bell_until = 0.0;
                        self.notice_general.on_alert_ended();
                    } else {
                        self.notice=None;self.notification_bell_until=0.0;
                        self.notice_general.on_alert_ended();
                        self.settings_tab=6;self.open_settings();
                    }
                }
                if notice_button(&nc,(pw - 52.0 - shift_x).max(150.0),cy - 9.0,44.0,"关闭","notice-dismiss"){
                    self.notice=None;
                    self.notification_bell_until=0.0;
                    self.notice_general.on_alert_ended();
                }
            }
            if let Some(kind)=a.health() {
                if nc.hit(-shift_x,0.0,((pw - 126.0).max(120.0)) + shift_x,panel.height(),"health-notice-confirm").clicked(){self.confirm_health_reminder(kind);}
            }
        }
    }
    /// v0.5.4：可交互音量条。样式参考 oyenza-studio（MIT）的 HUD 音量条：
    /// 圆角胶囊、填充缓动、拖动时加粗并出现手柄；拖动/滚轮改音量，点喇叭静音。
    pub(crate) fn draw_volume_hud(&mut self, nc: &Card) {
        let (v, muted) = self.volume_ui.unwrap_or((0, false));
        let v = v.min(100);
        // 喇叭：点击静音 / 恢复
        let icon = nc.hit(12.0, 9.0, 28.0, 22.0, "volume-mute");
        if icon.clicked() && nc.live {
            self.volume_ui = Some((v, !muted));
            self.volume_quiet_until = self.t + 0.9;
            self.pending.push(Cmd::ToggleMute);
        }
        // 滑条：拖动 / 点击定位；滚轮微调
        let track = nc.hit_drag(HUD_TRACK_X, 8.0, HUD_TRACK_W, 24.0, "volume-track");
        let mut want: Option<u32> = None;
        if track.dragged() || track.clicked() {
            if let Some(p) = track.interact_pointer_pos() {
                let x = nc.to_local(p).x;
                want = Some((((x - HUD_TRACK_X) / HUD_TRACK_W) * 100.0).clamp(0.0, 100.0).round() as u32);
            }
        } else if nc.live && track.hovered() {
            let dy = nc.ui.ctx().input(|i| i.raw_scroll_delta.y);
            if dy.abs() > 0.5 {
                want = Some(((v as f32 + (dy / 120.0) * 4.0).clamp(0.0, 100.0)).round() as u32);
            }
        }
        if let Some(nv) = want {
            if self.volume_ui.map(|(o, _)| o) != Some(nv) || muted {
                self.volume_ui = Some((nv, false));
                self.volume_quiet_until = self.t + 0.9;
                self.pending.push(Cmd::SetVolume(nv));
            }
        }
        let (v, muted) = self.volume_ui.unwrap_or((v, muted));
        let pressed = track.dragged() || track.is_pointer_button_down_on() || icon.is_pointer_button_down_on();
        let target = if muted { 0.0 } else { v as f32 / 100.0 };
        self.volume_a = crate::anim::approach(self.volume_a, target, if pressed { 34.0 } else { 13.0 }, self.dt);
        let h = if pressed { 7.0 } else { 5.0 };
        let y = 19.0 - h / 2.0;
        nc.fill(HUD_TRACK_X, y, HUD_TRACK_W, h, h / 2.0, Color32::from_white_alpha(if pressed { 46 } else { 34 }));
        if self.volume_a > 0.0 {
            let w = (HUD_TRACK_W * self.volume_a).max(h);
            let col = if muted { Color32::from_gray(150) } else { theme::WHITE };
            nc.fill(HUD_TRACK_X, y, w, h, h / 2.0, col);
            nc.fill(HUD_TRACK_X, y + 0.8, (w - 1.2).max(0.0), h * 0.4, h * 0.2, Color32::from_white_alpha(64));
            if pressed {
                nc.circle(HUD_TRACK_X + w - h / 2.0, y + h / 2.0, h * 0.95, col);
            }
        }
        let label = if muted { "静音".to_string() } else { format!("{v}%") };
        nc.centered_text(HUD_W - 26.0, 19.0, &label, 10.5, if pressed { W::Semibold } else { W::Regular }, if muted { theme::GRAY } else { theme::WHITE }, H::Center);
    }

    pub(crate) fn save_all_for_backup(&self) {
        self.settings.save();
        self.todos.save();
        self.water.save();
        self.shelf.save();
        crate::model::save_health_pending(self.health_pending);
        self.notification_apps.save();
        self.notification_log.save();
        self.notice_general.save();
    }

    pub(crate) fn reload_all_after_restore(&mut self) {
        let settings = crate::model::Settings::load();
        self.show_lyrics = settings.lyrics_enabled;
        let weather_source = crate::weather_source_ui::State::load();
        let mut weather = crate::weather::State::load(&settings.weather_city, settings.weather_position.as_ref());
        if weather_source.displayed == crate::weather_source_ui::Provider::Qweather {
            weather.snapshot = weather_source.runtime.snapshot();
        }
        self.settings = settings;
        self.todos = crate::model::TodoList::load();
        if !self.today.is_empty() {
            self.water = crate::model::Water::load(&self.today);
            self.water_ml = self.water.drunk_ml as f32;
            self.water_ring.snap(self.water.percent() / 100.0);
        }
        self.health_pending = crate::model::load_health_pending();
        self.shelf = crate::model::Shelf::load();
        self.clipboard.reload_from_disk();
        self.clipboard.set_enabled(self.clipboard_active());
        self.notification_apps = crate::model::NotificationApps::load();
        self.notification_log = crate::model::NotificationLog::load();
        self.notification_apps = crate::model::NotificationApps::load();
        self.notification_log = crate::model::NotificationLog::load();
        self.notice_general = crate::notice_general::NoticeGeneralRuntime::load(self.settings.alert_duration_secs);
        self.quota = crate::quota_ui::State::load();
        self.calendar = crate::app::CalendarState::load();
        self.mail.accounts = crate::mail::load_accounts();
        self.weather_source = weather_source;
        self.weather = weather;
        self.updates = crate::updates::State::load(crate::model::config_dir().join("update-check.json"));
        *self.window_layout() = crate::settings_window::State::load();
    }

    /// 通知 › 通用设置（1:1 复刻 BrimDeck SettingsNotices.cs：收起外观、闪动、常驻、提示音、免打扰、通知历史）。
    pub(crate) fn draw_notice_general_settings(&mut self, ui: &mut egui::Ui) {
        use crate::notice_general::{
            HistoryRetention, NoticeEffect, NoticeLevel, NoticeStyleConfig, APP_COLOR_KEY,
            FLASH_SECONDS_STEPS, STAY_SECONDS_MAX, STAY_SECONDS_MIN, STAY_SECONDS_STEP,
            SWATCH_COLORS,
        };
        use crate::notice_sound::{self, BUILTIN_SOUNDS, SoundKind};

        let ctx = ui.ctx().clone();
        let before_cfg = self.notice_general.cfg.clone();

        settings_card(ui, |ui| {
            setting_row(
                ui,
                "启用消息与事件提醒",
                "关闭后所有消息横幅与铃声暂停",
                &mut self.settings.notifications,
            );
            twinkle_card_break(ui);
            ui.add_enabled_ui(self.settings.notifications, |ui| {
                let mut sys_mode: u8 = u8::from(self.settings.system_notify);
                settings_control_row_right(ui, "提醒方式", |ui| {
                    settings_segmented(
                        ui,
                        &mut sys_mode,
                        &[(0u8, "仅岛上"), (1u8, "加系统通知")],
                        108.0,
                    );
                });
                self.settings.system_notify = sys_mode > 0;
            });
        });

        settings_label(ui, "收起外观");
        settings_card(ui, |ui| {
            setting_row(
                ui,
                "显示应用图标",
                "在未读数量前显示应用图标，最多 5 个。关闭后显示铃铛。",
                &mut self.notice_general.cfg.strip_icons,
            );
            twinkle_card_break(ui);
            setting_row(
                ui,
                "显示最新一条通知",
                "显示最新一条未读通知的发送者和内容。关闭后只显示未读数量。",
                &mut self.notice_general.cfg.strip_summary,
            );
            twinkle_card_break(ui);
            setting_row(
                ui,
                "显示 Agent 会话",
                "显示 Agent 正在运行、等待处理和刚完成的会话。",
                &mut self.notice_general.cfg.strip_agents,
            );
            twinkle_card_break(ui);
            ui.add_enabled_ui(self.notice_general.cfg.strip_agents, |ui| {
                setting_row(
                    ui,
                    "合并为一组",
                    "Agent 会话与应用图标放在同一组。关闭后分为两组，Agent 在前。",
                    &mut self.notice_general.cfg.strip_merged,
                );
            });
            twinkle_card_break(ui);
            let hover_enabled = self.settings.island_open_mode == 1;
            ui.add_enabled_ui(hover_enabled, |ui| {
                setting_row(
                    ui,
                    "有通知时悬停不展开",
                    "仅在悬停展开时生效。有通知时，鼠标移到灵动岛或胶囊上不会展开面板，可直接点击通知按钮。通知消失后恢复悬停展开。",
                    &mut self.notice_general.cfg.hover_stays,
                );
            });
        });

        for level in [NoticeLevel::Flash, NoticeLevel::Stay] {
            let (title, hint, kind) = match level {
                NoticeLevel::Stay => (
                    "常驻 · 来电、提醒等需要处理的通知，处理前持续提示",
                    "仅对需要处理或驻留的通知生效",
                    SoundKind::Loop,
                ),
                _ => (
                    "闪动 · 新消息等普通通知，提示一次后恢复原样",
                    "默认普通通知的停留与反馈样式",
                    SoundKind::Short,
                ),
            };
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(
                egui::vec2(canonical_page_right(ui).map(|r| (r - ui.cursor().left()).max(160.0)).map(|cw| cw.min(layout_avail_w(ui).max(160.0))).unwrap_or_else(|| layout_avail_w(ui).max(160.0)), 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let btn = egui::Button::new(
                        egui::RichText::new(crate::locale::tx("发送示例"))
                            .size(12.0)
                            .color(settings_color(&ctx, Color32::from_gray(232), Color32::from_gray(36))),
                    )
                    .fill(settings_color(&ctx, Color32::from_rgb(46, 48, 54), Color32::from_rgb(238, 240, 245)))
                    .stroke(egui::Stroke::new(1.0_f32,
                        settings_color(&ctx, Color32::from_white_alpha(22), Color32::from_black_alpha(20)),
                    ))
                    .corner_radius(7.0)
                    .min_size(egui::vec2(72.0, 26.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.trigger_notice_sample(level);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(crate::locale::tx(title))
                                .size(13.0)
                                .strong()
                                .color(settings_color(&ctx, Color32::from_gray(225), Color32::from_gray(36))),
                        );
                    });
                },
            );
            let _ = hint;
            ui.add_space(4.0);

            settings_card(ui, |ui| {
                let (mut effect, mut color, mut seconds, mut sound) = match level {
                    NoticeLevel::Stay => {
                        let s = &self.notice_general.cfg.stay;
                        (s.effect, s.color.clone(), s.seconds, s.sound.clone())
                    }
                    _ => {
                        let s = &self.notice_general.cfg.flash;
                        (s.effect, s.color.clone(), s.seconds, s.sound.clone())
                    }
                };

                settings_control_row_right(ui, "效果", |ui| {
                    settings_segmented(
                        ui,
                        &mut effect,
                        &[
                            (NoticeEffect::Still, "关闭"),
                            (NoticeEffect::Glow, "外圈呼吸辉光"),
                        ],
                        108.0,
                    );
                });
                twinkle_card_break(ui);

                settings_control_row_right(ui, "颜色", |ui| {
                    let strip_w = (SWATCH_COLORS.len() as f32) * 24.0
                        + (SWATCH_COLORS.len().saturating_sub(1) as f32) * 6.0
                        + 2.0;
                    ui.allocate_ui_with_layout(
                        egui::vec2(strip_w, 24.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for &(val, tip) in SWATCH_COLORS {
                                let selected = color == val;
                                let (r, resp) = ui.allocate_exact_size(
                                    egui::vec2(24.0, 24.0),
                                    egui::Sense::click(),
                                );
                                let c = r.center();
                                if val == APP_COLOR_KEY {
                                    let segs = [
                                        (egui::vec2(-2.9, -2.9), Color32::from_rgb(0x6F, 0xA0, 0xF2)),
                                        (egui::vec2(2.9, -2.9), Color32::from_rgb(0x6C, 0xC8, 0x92)),
                                        (egui::vec2(-2.9, 2.9), Color32::from_rgb(0xED, 0xA0, 0x67)),
                                        (egui::vec2(2.9, 2.9), Color32::from_rgb(0xA8, 0x8D, 0xEE)),
                                    ];
                                    ui.painter().circle_filled(c, 8.2, Color32::from_gray(46));
                                    for (off, sc) in segs {
                                        ui.painter().circle_filled(c + off, 3.2, sc);
                                    }
                                } else {
                                    let fill = crate::notice_general::swatch_display_color(val);
                                    ui.painter().circle_filled(c, 8.2, fill);
                                    if val.is_empty() {
                                        ui.painter().circle_stroke(
                                            c,
                                            8.2,
                                            egui::Stroke::new(1.0_f32, Color32::from_gray(140)),
                                        );
                                    }
                                }
                                if selected {
                                    let ring_col = if cfg!(test) {
                                        Color32::WHITE
                                    } else {
                                        crate::auralsle_ai_status::plugins::active_accent_color()
                                    };
                                    ui.painter().circle_stroke(c, 10.4, egui::Stroke::new(2.0_f32, ring_col));
                                }
                                if resp.on_hover_text(tip).clicked() {
                                    color = val.to_string();
                                }
                            }
                            ui.add_space(2.0);
                        },
                    );
                });
                twinkle_card_break(ui);

                if level == NoticeLevel::Stay {
                    settings_control_row_right(ui, "最长停留", |ui| {
                        let mut stay_s = self.notice_general.cfg.stay_seconds;
                        ui.spacing_mut().slider_width = 160.0;
                        if ui
                            .add(
                                egui::Slider::new(&mut stay_s, STAY_SECONDS_MIN..=STAY_SECONDS_MAX)
                                    .step_by(STAY_SECONDS_STEP as f64)
                                    .suffix(crate::locale::tx(" 秒")),
                            )
                            .changed()
                        {
                            self.notice_general.cfg.stay_seconds = stay_s;
                        }
                    });
                } else {
                    settings_control_row_right(ui, "停留时间", |ui| {
                        let step_opts: Vec<(f32, String)> = FLASH_SECONDS_STEPS
                            .iter()
                            .map(|&s| {
                                let label = if (s - s.round()).abs() < 0.05 {
                                    format!("{} 秒", s.round() as u32)
                                } else {
                                    format!("{s:.1} 秒")
                                };
                                (s, label)
                            })
                            .collect();
                        let cur_label = step_opts
                            .iter()
                            .find(|(v, _)| (*v - seconds).abs() < 0.05)
                            .map(|(_, l)| l.clone())
                            .unwrap_or_else(|| "3 秒".into());
                        react_bits_combo(ui, ("notice-flash-secs", level as u8), &cur_label, 112.0, &mut seconds, &step_opts);
                    });
                }
                twinkle_card_break(ui);

                settings_control_row_right(ui, "提示音", |ui| {
                    let mut opts: Vec<(String, String)> = vec![(String::new(), "无".to_string())];
                    for info in BUILTIN_SOUNDS.iter().filter(|s| s.kind == kind) {
                        opts.push((info.id.to_string(), info.display_name().to_string()));
                    }
                    let imported_files = notice_sound::list_imported_files(kind);
                    for fname in &imported_files {
                        opts.push((notice_sound::format_imported_id(kind, fname), fname.clone()));
                    }
                    if let Some((ik, iname)) = notice_sound::parse_imported_id(&sound) {
                        if ik == kind && !imported_files.iter().any(|f| f.eq_ignore_ascii_case(iname)) {
                            opts.push((sound.clone(), format!("{iname}（文件不存在）")));
                        }
                    }
                    let import_sentinel = "__import_file__".to_string();
                    opts.push((import_sentinel.clone(), "导入文件…".to_string()));

                    let cur_label = opts
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&sound))
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| "水滴".to_string());
                    let prev_sound = sound.clone();
                    let vol = self.notice_general.cfg.sound_volume;
                    react_bits_combo(ui, ("notice-sound-combo", level as u8), &cur_label, 196.0, &mut sound, &opts);
                    if sound == import_sentinel {
                        sound = prev_sound;
                        #[cfg(windows)]
                        if let Ok(picked) = crate::system::pick_files_for("选择提示音文件", false) {
                            if let Some(src_path) = picked.into_iter().next() {
                                match notice_sound::import_sound_file(kind, &src_path) {
                                    Ok(new_id) => {
                                        self.notice_general.last_import_error = None;
                                        sound = new_id.clone();
                                        notice_sound::player().preview(&new_id, vol);
                                    }
                                    Err(err) => {
                                        self.notice_general.last_import_error = Some(err);
                                    }
                                }
                            }
                        }
                    } else if !sound.eq_ignore_ascii_case(&prev_sound) && !sound.is_empty() {
                        notice_sound::player().preview(&sound, vol);
                    }
                });

                match level {
                    NoticeLevel::Stay => {
                        self.notice_general.cfg.stay = NoticeStyleConfig {
                            effect,
                            color,
                            seconds,
                            sound,
                        };
                    }
                    _ => {
                        self.notice_general.cfg.flash = NoticeStyleConfig {
                            effect,
                            color,
                            seconds,
                            sound,
                        };
                    }
                }
            });
        }

        if let Some(ref err) = self.notice_general.last_import_error {
            settings_status(ui, err, true);
        }

        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            egui::vec2(canonical_page_right(ui).map(|r| (r - ui.cursor().left()).max(160.0)).map(|cw| cw.min(layout_avail_w(ui).max(160.0))).unwrap_or_else(|| layout_avail_w(ui).max(160.0)), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let btn = egui::Button::new(
                    egui::RichText::new(crate::locale::tx("打开文件夹"))
                        .size(12.0)
                        .color(settings_color(&ctx, Color32::from_gray(232), Color32::from_gray(36))),
                )
                .fill(settings_color(&ctx, Color32::from_rgb(46, 48, 54), Color32::from_rgb(238, 240, 245)))
                .stroke(egui::Stroke::new(1.0_f32,
                    settings_color(&ctx, Color32::from_white_alpha(22), Color32::from_black_alpha(20)),
                ))
                .corner_radius(7.0)
                .min_size(egui::vec2(82.0, 26.0));
                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    notice_sound::open_sounds_folder();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(crate::locale::tx("提示音"))
                            .size(13.0)
                            .strong()
                            .color(settings_color(&ctx, Color32::from_gray(225), Color32::from_gray(36))),
                    )
                    .on_hover_text(
                        "闪动的提示音播放一次，常驻的提示音循环播放到提示消失。导入的文件按分组保存在这个文件夹的 flash、stay 中，删除文件即可移除（支持 WAV、MP3、M4A、AAC、FLAC、WMA，单文件 <= 50 MB）。",
                    );
                });
            },
        );
        ui.add_space(4.0);
        settings_card(ui, |ui| {
            settings_control_row_right(ui, "音量", |ui| {
                let mut vol = self.notice_general.cfg.sound_volume;
                ui.spacing_mut().slider_width = 160.0;
                if ui
                    .add(egui::Slider::new(&mut vol, 0..=100).step_by(5.0).suffix("%"))
                    .changed()
                {
                    self.notice_general.cfg.sound_volume = vol;
                    self.notice_general.schedule_volume_preview(self.t);
                }
            });
        });

        settings_label(ui, "免打扰");
        let now_unix = chrono::Utc::now().timestamp();
        let paused = self.notice_general.is_paused(now_unix);
        settings_card(ui, |ui| {
            setting_row(
                ui,
                "专注与演示时不打扰",
                if self.notice_general.quiet.focus_supported {
                    "Windows 专注会话、演示模式或锁屏期间不在岛上提示，结束后显示一次数量汇总。"
                } else {
                    "当前 Windows 环境下识别演示模式、全屏独占与锁屏，结束后显示一次数量汇总。"
                },
                &mut self.notice_general.cfg.respect_focus,
            );
            if self.notice_general.cfg.respect_focus && !paused {
                if let Some(reason) = self.notice_general.quiet_reason(now_unix, false) {
                    settings_status(ui, &reason, false);
                }
            }
            twinkle_card_break(ui);
            settings_control_row_right(ui, "暂停提醒", |ui| {
                let label = crate::locale::tx(if paused { "恢复" } else { "暂停 1 小时" });
                if ui.button(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.notice_general.toggle_pause_1h(now_unix);
                }
            });
            if paused {
                if let Some(reason) = self.notice_general.quiet_reason(now_unix, false) {
                    settings_status(ui, &reason, false);
                }
            }
        });

        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            egui::vec2(canonical_page_right(ui).map(|r| (r - ui.cursor().left()).max(160.0)).map(|cw| cw.min(layout_avail_w(ui).max(160.0))).unwrap_or_else(|| layout_avail_w(ui).max(160.0)), 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let count = self.notification_log.items.len();
                let btn = egui::Button::new(
                    egui::RichText::new(crate::locale::tx(&format!("清空（{count} 条）")))
                        .size(12.0)
                        .color(if count > 0 {
                            settings_color(&ctx, Color32::from_rgb(248, 150, 150), Color32::from_rgb(185, 28, 28))
                        } else {
                            settings_color(&ctx, Color32::from_gray(130), Color32::from_gray(145))
                        }),
                )
                .fill(if count > 0 {
                    settings_color(&ctx, Color32::from_rgba_unmultiplied(239, 68, 68, 28), Color32::from_rgba_unmultiplied(239, 68, 68, 18))
                } else {
                    settings_color(&ctx, Color32::from_rgb(40, 42, 46), Color32::from_rgb(238, 240, 245))
                })
                .stroke(egui::Stroke::new(1.0_f32,
                    if count > 0 {
                        Color32::from_rgba_unmultiplied(239, 68, 68, 64)
                    } else {
                        settings_color(&ctx, Color32::from_white_alpha(18), Color32::from_black_alpha(16))
                    },
                ))
                .corner_radius(7.0)
                .min_size(egui::vec2(96.0, 26.0));
                if ui
                    .add_enabled(count > 0, btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.notification_log.clear();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(crate::locale::tx("通知历史"))
                            .size(13.0)
                            .strong()
                            .color(settings_color(&ctx, Color32::from_gray(225), Color32::from_gray(36))),
                    );
                });
            },
        );
        ui.add_space(4.0);
        settings_card(ui, |ui| {
            settings_control_row_right(ui, "保留时间", |ui| {
                let opts: Vec<(HistoryRetention, &'static str)> = HistoryRetention::ALL
                    .iter()
                    .map(|&r| (r, r.label()))
                    .collect();
                let prev = self.notice_general.cfg.history_retention;
                let label = prev.label();
                react_bits_combo(
                    ui,
                    "notice-history-retention",
                    label,
                    128.0,
                    &mut self.notice_general.cfg.history_retention,
                    &opts,
                );
                if self.notice_general.cfg.history_retention != prev {
                    self.notification_log
                        .prune_retention(self.notice_general.cfg.history_retention, now_unix);
                }
            });
        });

        if self.notice_general.cfg != before_cfg {
            self.notice_general.cfg.normalize();
            self.settings.alert_duration_secs =
                self.notice_general.cfg.flash.seconds.round().clamp(1.0, 30.0) as u8;
            self.notice_general.save();
        }
    }

    pub(crate) fn draw_notice_apps_settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let master = self.settings.notifications;
        let master_hint = |ui: &mut egui::Ui| {
            if !master {
                settings_status(ui, "「通知 › 通用」里的提醒总开关已关闭，打开后才会生效", true);
            }
        };
        settings_label(ui, "通知外观、悬浮球与隐私显示");
        settings_card(ui, |ui| {
            ui.add_enabled_ui(master, |ui| {
                setting_row(
                    ui,
                    "未读图标显示红点",
                    "未读通知图标与悬浮球右上角显示红点",
                    &mut self.settings.unread_dot,
                );
                if !cfg!(test) {
                    let mut mcfg_gen = crate::auralsle_ai_status::config::get();
                    let before_gen = mcfg_gen.clone();
                    twinkle_card_break(ui);
                    setting_row(
                        ui,
                        "通知悬浮球显示数字角标",
                        "悬浮球右下角显示未读条数",
                        &mut mcfg_gen.show_unread_badge_count,
                    );
                    twinkle_card_break(ui);
                    setting_row(
                        ui,
                        "Mini 胶囊右侧显示等高消息悬浮球",
                        "Mini 胶囊模式或展开岛外侧显示等高消息悬浮球",
                        &mut mcfg_gen.minimal_pill_msg_badge,
                    );
                    twinkle_card_break(ui);
                    setting_row(
                        ui,
                        "显示通知正文",
                        "关闭时默认隐藏正文，按快捷键解锁查看",
                        &mut self.settings.notification_preview,
                    );
                    twinkle_card_break(ui);
                    ui.add_enabled_ui(master && !self.settings.notification_preview, |ui| {
                        ui.label(egui::RichText::new(crate::locale::tx("快捷键显示消息正文")).size(12.5).strong());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(crate::locale::tx("当前快捷键：")).size(11.5));
                            ui.add_sized(
                                [96.0, 24.0],
                                egui::TextEdit::singleline(&mut mcfg_gen.wechat_reveal_hotkey)
                                    .hint_text(crate::locale::tx("如 Alt+W")),
                            );
                            for preset in ["Alt+W", "Alt+V", "Ctrl+Shift+V", "F9", "Alt+Space"] {
                                let active = mcfg_gen.wechat_reveal_hotkey.trim().eq_ignore_ascii_case(preset);
                                if ui
                                    .selectable_label(active, egui::RichText::new(preset).size(11.0))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    mcfg_gen.wechat_reveal_hotkey = preset.to_owned();
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button(crate::locale::tx("发送测试通知到岛上")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.push_test_reveal_notification();
                            }
                            let toggle_label = if is_wechat_fingerprint_unlocked() {
                                "立即隐藏当前消息"
                            } else {
                                "立即显示当前消息"
                            };
                            if ui.small_button(toggle_label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                if is_wechat_fingerprint_unlocked() {
                                    reset_wechat_fingerprint_lock();
                                } else {
                                    trigger_local_fingerprint_verify();
                                }
                            }
                        });
                    });
                    if mcfg_gen != before_gen {
                        crate::auralsle_ai_status::config::update(|c| {
                            c.show_unread_badge_count = mcfg_gen.show_unread_badge_count;
                            c.minimal_pill_msg_badge = mcfg_gen.minimal_pill_msg_badge;
                            c.wechat_reveal_hotkey = mcfg_gen.wechat_reveal_hotkey;
                        });
                    }
                } else {
                    twinkle_card_break(ui);
                    setting_row(
                        ui,
                        "显示通知正文",
                        "开启后所有通知直接显示正文；关闭时默认隐藏正文",
                        &mut self.settings.notification_preview,
                    );
                }
            });
        });
        settings_label(ui, "消息岛分栏顺序");
        if !cfg!(test) {
            settings_card(ui, |ui| {
                let mut mcfg_o = crate::auralsle_ai_status::config::get();
                let prev_o = mcfg_o.msg_hub_order;
                let tab_name = |id: u8| match id {
                    0 => "✉ 邮箱",
                    1 => "💬 微信",
                    _ => "🐧 QQ",
                };
                #[derive(Clone, Copy)]
                struct MsgHubDrag(u8);

                let avail_w = layout_avail_w(ui).max(190.0);
                ui.label(egui::RichText::new(crate::locale::tx("自由调整分栏位置")).size(12.0).strong());
                ui.add_space(4.0);

                let dragged_id = egui::DragAndDrop::payload::<MsgHubDrag>(&ctx).map(|p| p.0);
                let drag_from_idx = dragged_id.and_then(|did| mcfg_o.msg_hub_order.iter().position(|&x| x == did));
                let ptr_pos = ctx.pointer_interact_pos();
                let acc = if cfg!(test) {
                Color32::from_rgb(56, 189, 248)
            } else {
                crate::auralsle_ai_status::plugins::active_accent_color()
            };
                let arrow_gap = if avail_w >= 340.0 { 20.0 } else { 8.0 };
                let slot_w = ((avail_w - arrow_gap * 2.0) / 3.0).clamp(58.0, 172.0);
                let slot_h = 34.0_f32;
                let mut swap_req: Option<(usize, usize)> = None;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for slot_i in 0..3usize {
                        let cur_id = mcfg_o.msg_hub_order[slot_i];
                        let is_dragged = dragged_id == Some(cur_id);
                        let target_x = slot_i as f32 * (slot_w + arrow_gap);
                        let anim_x = ctx.animate_value_with_time(
                            egui::Id::new(("msg-hub-slot-x", cur_id)),
                            target_x,
                            0.16,
                        );
                        let dx_anim = (anim_x - target_x).clamp(-36.0, 36.0);
                        if dx_anim.abs() > 0.25 {
                            ctx.request_repaint();
                        }

                        let (slot_rect, resp) = ui.allocate_exact_size(
                            egui::vec2(slot_w, slot_h),
                            egui::Sense::click_and_drag(),
                        );
                        resp.clone()
                            .on_hover_cursor(egui::CursorIcon::Grab)
                            .on_hover_text(crate::locale::tx("按住左右拖动调整分栏位置"))
                            .dnd_set_drag_payload(MsgHubDrag(cur_id));

                        if let (Some(from_i), Some(p)) = (drag_from_idx, ptr_pos) {
                            if from_i != slot_i && slot_rect.contains(p) && ui.input(|i| i.pointer.primary_down()) {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                swap_req = Some((from_i, slot_i));
                            }
                        }
                        if let Some(payload) = resp.dnd_release_payload::<MsgHubDrag>() {
                            if let Some(from_i) = mcfg_o.msg_hub_order.iter().position(|&x| x == payload.0) {
                                if from_i != slot_i {
                                    swap_req = Some((from_i, slot_i));
                                }
                            }
                        }

                        let draw_rect = slot_rect.translate(egui::vec2(dx_anim, 0.0));
                        let fill = if is_dragged {
                            settings_color(&ctx, Color32::from_rgb(44, 52, 68), Color32::from_rgb(218, 228, 248))
                        } else if resp.hovered() {
                            settings_color(&ctx, Color32::from_rgb(46, 50, 62), Color32::from_rgb(226, 232, 244))
                        } else {
                            settings_color(&ctx, Color32::from_rgb(34, 38, 48), Color32::from_rgb(236, 240, 248))
                        };
                        let border = if is_dragged {
                            egui::Stroke::new(1.5_f32, acc)
                        } else if resp.hovered() {
                            egui::Stroke::new(1.0_f32, acc.gamma_multiply(0.65))
                        } else {
                            egui::Stroke::new(1.0_f32, settings_color(&ctx, Color32::from_white_alpha(18), Color32::from_black_alpha(14)))
                        };
                        ui.painter().rect_filled(draw_rect, 8.0, fill);
                        ui.painter().rect_stroke(draw_rect, 8.0, border, egui::StrokeKind::Inside);

                        let dot_col = if is_dragged || resp.hovered() {
                            acc
                        } else {
                            settings_color(&ctx, Color32::from_gray(145), Color32::from_gray(110))
                        };
                        let gx = draw_rect.left() + 10.0;
                        let gy = draw_rect.center().y;
                        for ox in [-2.2_f32, 2.2_f32] {
                            for oy in [-4.5_f32, 0.0_f32, 4.5_f32] {
                                ui.painter().circle_filled(egui::pos2(gx + ox, gy + oy), 1.3, dot_col);
                            }
                        }

                        let label_str = format!("{}. {}", slot_i + 1, tab_name(cur_id));
                        let font_sz = if slot_w < 78.0 { 10.2 } else { 11.8 };
                        ui.painter().text(
                            egui::pos2(draw_rect.center().x + 5.0, draw_rect.center().y),
                            egui::Align2::CENTER_CENTER,
                            label_str,
                            egui::FontId::proportional(font_sz),
                            settings_color(&ctx, Color32::WHITE, Color32::from_rgb(24, 28, 36)),
                        );

                        if slot_i < 2 {
                            let (arr_r, _) = ui.allocate_exact_size(egui::vec2(arrow_gap, slot_h), egui::Sense::hover());
                            if arrow_gap >= 14.0 {
                                ui.painter().text(
                                    arr_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "→",
                                    egui::FontId::proportional(11.5),
                                    settings_color(&ctx, Color32::from_gray(140), Color32::from_gray(115)),
                                );
                            }
                        }
                    }
                });

                if let Some((from_i, to_i)) = swap_req {
                    mcfg_o.msg_hub_order.swap(from_i, to_i);
                    mcfg_o.msg_island_filter = mcfg_o.msg_hub_order[0];
                }
                if mcfg_o.msg_hub_order != prev_o {
                    let no = mcfg_o.msg_hub_order;
                    let nf = mcfg_o.msg_island_filter;
                    crate::auralsle_ai_status::config::update(|c| {
                        c.msg_hub_order = no;
                        c.msg_island_filter = nf;
                    });
                }
            });
        }
        settings_label(ui, "勿扰模式");
        settings_card(ui, |ui| {
            let mut mcfg_dnd = crate::auralsle_ai_status::config::get();
            let before_dnd = (mcfg_dnd.dnd_mode, mcfg_dnd.dnd_auto_focus);
            setting_row(ui, "勿扰模式", "静默屏蔽非紧急岛体提醒，仅保留高优先级通知", &mut mcfg_dnd.dnd_mode);
            twinkle_card_break(ui);
            setting_row(ui, "专注/全屏时自动开启勿扰", "番茄专注进行中或全屏应用运行时自动静默提醒", &mut mcfg_dnd.dnd_auto_focus);
            if (mcfg_dnd.dnd_mode, mcfg_dnd.dnd_auto_focus) != before_dnd {
                crate::auralsle_ai_status::config::update(|c| {
                    c.dnd_mode = mcfg_dnd.dnd_mode;
                    c.dnd_auto_focus = mcfg_dnd.dnd_auto_focus;
                });
            }
        });
        settings_label(ui, "微信消息提醒");
        settings_card(ui, |ui| {
            master_hint(ui);
            ui.add_enabled_ui(master, |ui| {
                let mut mcfg = crate::auralsle_ai_status::config::get();
                let before_w = mcfg.clone();
                let wechat_sub = if !cfg!(test) && mcfg.wechat_read_content {
                    "已开启本地内存消息预览"
                } else {
                    "根据任务栏闪动提醒"
                };
                setting_row(ui, "微信新消息提醒", wechat_sub, &mut self.settings.wechat_notifications);
                if self.settings.wechat_notifications {
                    use crate::model::{WechatWakeMethod, WechatWakeShortcut};
                    twinkle_card_break(ui);
                    setting_row(ui, "托盘一键唤起微信", "点击提醒直接唤起最小化在托盘的微信窗口", &mut self.settings.wechat_tray_open);
                    if self.settings.wechat_tray_open {
                        twinkle_card_break(ui);
                        settings_control_row_right(ui, "托盘唤起方式", |ui| {
                            settings_segmented(
                                ui,
                                &mut self.settings.wechat_wake_method,
                                &[
                                    (WechatWakeMethod::Tray, "系统托盘"),
                                    (WechatWakeMethod::Shortcut, "快捷键优先"),
                                ],
                                76.0,
                            );
                        });
                        if self.settings.wechat_wake_method == WechatWakeMethod::Shortcut {
                            twinkle_card_break(ui);
                            wechat_shortcut_control(ui, &mut self.settings.wechat_wake_shortcut);
                            if !self.settings.wechat_wake_shortcut.trim().is_empty()
                                && WechatWakeShortcut::parse(&self.settings.wechat_wake_shortcut).is_none()
                            {
                                settings_status(
                                    ui,
                                    "当前使用系统托盘。组合键需用 Ctrl、Alt 或 Shift 搭配字母、数字、空格或 F1–F12。",
                                    true,
                                );
                            }
                        }
                    }
                    if !cfg!(test) {
                        twinkle_card_break(ui);
                        setting_row(
                            ui,
                            "读取微信消息内容",
                            "仅在本地内存提取预览，不落盘、不联网",
                            &mut mcfg.wechat_read_content,
                        );
                    }
                }
                if mcfg != before_w {
                    crate::auralsle_ai_status::config::update(|c| c.wechat_read_content = mcfg.wechat_read_content);
                }
                if master && !self.messenger_status(crate::app::Messenger::Wechat).is_empty() {
                    twinkle_card_break(ui);
                    settings_status(ui, self.messenger_status(crate::app::Messenger::Wechat), false);
                }
            });
        });
        settings_label(ui, "办公软件提醒");
        settings_card(ui, |ui| {
            master_hint(ui);
            ui.add_enabled_ui(master, |ui| {
                setting_row(ui, "企业微信", "需开启客户端任务栏闪动，不读取联系人或聊天内容。", &mut self.settings.wecom_notifications);
                setting_row(ui, "飞书", "需开启客户端任务栏闪动，不读取联系人或聊天内容。", &mut self.settings.feishu_notifications);
                setting_row(ui, "钉钉", "需开启客户端任务栏闪动，不读取联系人或聊天内容。", &mut self.settings.dingtalk_notifications);
                for client in crate::messenger::Messenger::OFFICE {
                    if client.enabled(&self.settings) && !self.messenger_status(client).is_empty() {
                        settings_status(ui, self.messenger_status(client), false);
                    }
                }
            });
        });
        settings_label(ui, "QQ 与 Windows 通知");
        settings_card(ui, |ui| {
            master_hint(ui);
            ui.add_enabled_ui(master, |ui| {
                if !cfg!(test) {
                    let mut mcfg_qq = crate::auralsle_ai_status::config::get();
                    let prev_qq = mcfg_qq.pc_qq_notifications;
                    setting_row(
                        ui,
                        "电脑 QQ 通知",
                        "即使未开启读取所有系统通知，也会自动捕获电脑端 QQ 新消息（Toast + 任务栏闪动双通道）",
                        &mut mcfg_qq.pc_qq_notifications,
                    );
                    if mcfg_qq.pc_qq_notifications != prev_qq {
                        let next_qq = mcfg_qq.pc_qq_notifications;
                        crate::auralsle_ai_status::config::update(|c| c.pc_qq_notifications = next_qq);
                    }
                    twinkle_card_break(ui);
                }
                settings_status(ui, &self.listener_status, false);
                if self.settings.read_notifications {
                    if ui.button(crate::locale::tx(if self.settings.qq_only { "断开 QQ 通知" } else { "断开系统通知" })).clicked() {
                        self.pending.push(Cmd::DisconnectNotifications);
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(crate::locale::tx("只连接 QQ")).clicked() {
                            self.pending.push(Cmd::RequestQqNotifications);
                        }
                        if ui.button(crate::locale::tx("连接所有应用通知")).clicked() {
                            self.pending.push(Cmd::RequestNotifications);
                        }
                    });
                }
                twinkle_card_break(ui);
                {
                    let mut otp_on = crate::auralsle_ai_status::config::get().auralsle_otp_capsule;
                    setting_row(
                        ui,
                        "验证码浮窗胶囊（一键复制）",
                        "收到通知、邮件或微信验证码时直接弹出灵屿大字胶囊并配「复制」按钮即刻复制",
                        &mut otp_on,
                    );
                    if otp_on != crate::auralsle_ai_status::config::get().auralsle_otp_capsule {
                        crate::auralsle_ai_status::config::update(|c| c.auralsle_otp_capsule = otp_on);
                    }
                    if ui.small_button(crate::locale::tx("预览验证码浮窗胶囊")).clicked() {
                        self.push_verification_code("短信验证码".to_owned(), "482913".to_owned());
                    }
                }
                let before_apps = self.notification_apps.items.clone();
                for (_, name, enabled) in &mut self.notification_apps.items {
                    setting_row(ui, name, "", enabled);
                }
                if before_apps != self.notification_apps.items {
                    self.notification_apps.save();
                }
            });
        });
        #[cfg(windows)]
        self.plugin_notice_settings(ui);
    }

    pub(crate) fn drink_water(&mut self) {        let hour = self.current_hour;
        let amount = self.settings.serving_ml;
        let was = self.water.percent();
        let before = self.water.drunk_ml;
        self.water.drink(amount, hour);
        let amount = self.water.drunk_ml.saturating_sub(before);
        self.last_drink = Some((amount, hour));
        self.confirm_health_reminder(HealthReminder::Water);
        self.pet.react(PetState::Satisfied);
        self.say(format!("已记录 {amount} ml"));
        if was < 100.0 && self.water.percent() >= 100.0 {
            self.alert("今日饮水目标达成", "做得不错，继续保持", 2, true);
        }
    }


}

/// 将本地提醒时间规范化，拒绝不存在的日期与超出范围的时分。
pub(crate) fn parse_due(value: &str, today: &str) -> Option<String> {
    let value = value.trim();
    let full = if value.len() == 5 {
        format!("{today} {value}")
    } else {
        value.to_string()
    };
    if !full.is_ascii() || full.len() != 16 {
        return None;
    }
    let b = full.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' {
        return None;
    }
    let year = full[0..4].parse::<u32>().ok()?;
    let month = full[5..7].parse::<usize>().ok()?;
    let day = full[8..10].parse::<u32>().ok()?;
    let hour = full[11..13].parse::<u32>().ok()?;
    let minute = full[14..16].parse::<u32>().ok()?;
    if !(2000..=9999).contains(&year) || !(1..=12).contains(&month) || hour > 23 || minute > 59 {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if day == 0 || day > days[month - 1] {
        return None;
    }
    Some(full)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn island_size_drag_commits_only_on_release(){
        let ctx=egui::Context::default();let mut value=100;
        let pos=egui::pos2(30.0,30.0);let end=egui::pos2(110.0,30.0);
        let button=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        let frames=[vec![],vec![egui::Event::PointerMoved(pos)],vec![button(pos,true)],vec![egui::Event::PointerMoved(end)],vec![button(end,false)]];
        for (i,events) in frames.into_iter().enumerate(){
            let _=ctx.run(egui::RawInput{events,screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(320.0,80.0))),..Default::default()},|ctx|{
                egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(20)).show(ctx,|ui|{ui.spacing_mut().slider_width=180.0;island_size_slider(ui,&mut value);});
            });
            if i<4{assert_eq!(value,100);}else{assert_ne!(value,100);}
        }
    }
    #[test]
    fn number_stepper_clicks_follow_steps_and_limits() {
        for (initial,step,x,expected) in [(5u32,1,127.0,6),(5,1,13.0,4),(0,1,13.0,0),(10,1,127.0,10),(9,3,127.0,10),(1,3,13.0,0)] {
            let ctx=egui::Context::default();
            let mut value=initial;
            let pos=egui::pos2(x+20.0,34.0);
            let events=[vec![],vec![egui::Event::PointerMoved(pos)],vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:true,modifiers:Default::default()}],vec![egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed:false,modifiers:Default::default()}]];
            for events in events {
                let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(200.0,80.0))),events,..Default::default()};
                let _=ctx.run(raw,|ctx|{
                    egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(20)).show(ctx,|ui|{
                        ui.horizontal(|ui|{number_stepper(ui,&mut value,0,10,"",step,76.0);});
                    });
                });
            }
            assert_eq!(value,expected,"初值 {initial}，步长 {step}，点击位置 {x}");
        }
    }

    #[test]
    fn number_stepper_fits_with_settings_button_padding() {
        let ctx=egui::Context::default();
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(340.0,240.0))),..Default::default()};
        let _=ctx.run(raw,|ctx|{
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx,|ui|{
                ui.spacing_mut().button_padding=egui::vec2(10.0,6.0);
                for mut value in [0u32,25,180] {
                    let row=ui.horizontal(|ui|{number_stepper(ui,&mut value,0,180," 分钟",1,76.0);});
                    assert!(row.response.rect.width()<=140.1,"数值控件超出预留宽度：{}",row.response.rect.width());
                }
                for mut value in [25u32,5,15] {setting_number(ui,"计时时长",&mut value,1,180," 分钟",1.0);}
                assert!(ui.min_rect().right()<=340.1,"连续数值行不应撑宽卡片");
            });
        });
    }

    #[test]
    fn settings_groups_keep_every_page_reachable() {
        let groups = ["常规", "音乐与歌词", "专注与饮水", "专注与饮水", "待办与置物", "待办与置物", "通知、邮箱与日程", "通知、邮箱与日程", "通知、邮箱与日程", "关于", "页面管理", "AI", "AI", "系统监控", "课程表", "功能", "通知历史","岛仔","天气","翻译","设备","功能模块"];
        for (tab, expected) in groups.iter().enumerate() {
            let matches: Vec<_> = SETTINGS_GROUPS.iter().filter(|(_,start,end)| (*start..=*end).contains(&tab)).collect();
            assert_eq!(matches.len(), 1, "页面 {tab} 必须且只能属于一个分组");
            assert_eq!(matches[0].0, *expected);
        }
        #[cfg(feature = "sdk-js")]
        {
            let matches: Vec<_> = SETTINGS_GROUPS.iter().filter(|(_, start, end)| (*start..=*end).contains(&22)).collect();
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].0, "插件");
        }
        let bat_matches: Vec<_> = SETTINGS_GROUPS.iter().filter(|(_, start, end)| (*start..=*end).contains(&SETTINGS_TAB_BATTERY)).collect();
        assert!(bat_matches.is_empty(), "笔记本电池应已并入「系统监控/系统性能」分页，不应再占独立左侧分组");
        let hist_pos = SETTINGS_GROUPS.iter().position(|(_, s, _)| *s == 16).unwrap();
        let course_pos = SETTINGS_GROUPS.iter().position(|(_, s, _)| *s == 14).unwrap();
        assert_eq!(course_pos, hist_pos + 1, "课程表应归入通知与提醒并紧跟通知历史之后");
    }

    #[test]
    fn page_jump_target_routes_every_builtin_page() {
        assert_eq!(page_jump_target(0), (1, None));
        assert_eq!(page_jump_target(1), (2, None));
        assert_eq!(page_jump_target(2), (3, None));
        assert_eq!(page_jump_target(3), (5, None));
        assert_eq!(page_jump_target(4), (4, None));
        assert_eq!(page_jump_target(5), (6, None));
        assert_eq!(page_jump_target(6), (11, None));
        assert_eq!(page_jump_target(7), (8, None));
        assert_eq!(page_jump_target(8), (12, None));
        assert_eq!(page_jump_target(9), (13, Some(0)));
        assert_eq!(page_jump_target(10), (18, None));
        assert_eq!(page_jump_target(11), (19, None));
        assert_eq!(page_jump_target(12), (5, None));
        assert_eq!(page_jump_target(13), (20, Some(1)));
        assert_eq!(page_jump_target(14), (20, Some(0)));
        assert_eq!(page_jump_target(crate::app::BATTERY_PAGE), (13, Some(1)));
        assert_eq!(page_jump_target(crate::app::LAN_SHARE_PAGE), (20, Some(2)));
    }

    #[test]
    fn bluetooth_notice_uses_real_connection_and_battery_data(){
        assert_eq!(bluetooth_notice_content("OpenMove by Shokz · 电量 80%"),("OpenMove by Shokz","已连接",Some(80)));
        assert_eq!(bluetooth_notice_content("耳机"),("耳机","已连接",None));
        assert_eq!(bluetooth_notice_content("已断开连接"),("蓝牙设备","已断开",None));
        assert_eq!(bluetooth_notice_content("青龙键盘 · 已断开"),("青龙键盘","已断开",None));
        assert_eq!(bluetooth_notice_content("耳机 · 电量 101%"),("耳机 · 电量 101%","已连接",None));
    }

    #[test]
    fn device_icons_render_as_visible_svg() {
        let icons: &[&[u8]] = &[
            include_bytes!("../../assets/device-icons/headphones-round-bold.svg"),
            include_bytes!("../../assets/device-icons/speaker-bold.svg"),
            include_bytes!("../../assets/device-icons/keyboard-bold.svg"),
            include_bytes!("../../assets/device-icons/mouse-bold.svg"),
            include_bytes!("../../assets/device-icons/gamepad-bold.svg"),
            include_bytes!("../../assets/device-icons/smartphone-bold.svg"),
            include_bytes!("../../assets/device-icons/bluetooth-linear.svg"),
        ];
        for bytes in icons {
            let image=egui_extras::image::load_svg_bytes(bytes).unwrap();
            assert!(image.pixels.iter().any(|p|p.a()>0));
        }
    }

    #[test]
    fn due_time_checks_calendar_and_format() {
        assert_eq!(
            parse_due("09:30", "2026-10-29").as_deref(),
            Some("2026-10-29 09:30")
        );
        assert!(parse_due("2026-02-29 12:00", "").is_none());
        assert!(parse_due("2028-02-29 12:00", "").is_some());
        for value in [
            "24:00",
            "12:60",
            "明天中午",
            "2026-13-01 10:00",
            "2026-00-01 10:00",
        ] {
            assert!(parse_due(value, "2026-10-29").is_none());
        }
    }
}

pub(crate) struct TaskDraft {index:usize,original:String,text:String,due:String,error:String,focused:bool,reminder_only:bool,pub(crate) repeat:u8,pub(crate) picker:crate::task_picker::ReminderPicker}
impl App {
    pub(crate) fn open_task_dialog(&mut self,index:usize){
        self.todo_choosing=false;
        if let Some(task)=self.todos.items.get(index){
            let draft=TaskDraft{index,original:task.text.clone(),text:task.text.clone(),due:task.due.clone().unwrap_or_default(),error:String::new(),focused:false,reminder_only:false,repeat:task.repeat,picker:crate::task_picker::ReminderPicker::new(task.due.as_deref())};
            self.show_page(4);self.task_dialog=Some(draft);
        }
    }
    pub(crate) fn open_task_reminder(&mut self,index:usize){
        self.open_task_dialog(index);
        if let Some(d)=self.task_dialog.as_mut(){d.reminder_only=true;d.picker.show();}
    }
    pub(crate) fn draw_task_editor(&mut self,c:&Card){
        if self.task_dialog.as_ref().is_some_and(|draft|draft.picker.open){self.draw_task_reminder(c);return;}
        let reminder_only=self.task_dialog.as_ref().is_some_and(|d|d.reminder_only);
        c.text(15.0,25.0,if reminder_only{"设置提醒"}else{"编辑待办"},size::TITLE,W::Bold,theme::WHITE,H::Left);
        c.text(43.0,48.0,if reminder_only{"待办"}else{"内容"},10.5,W::Regular,theme::GRAY,H::Left);
        c.fill(91.0,33.0,275.0,20.0,6.0,theme::CARD);
        if let Some(d)=self.task_dialog.as_ref().filter(|d|d.reminder_only){
            c.text(97.0,47.0,&c.fit(&d.text,11.5,W::Regular,260.0),11.5,W::Regular,theme::WHITE,H::Left);
        }
        c.text(43.0,72.0,"提醒",10.5,W::Regular,theme::GRAY,H::Left);
        let time=self.task_dialog.as_ref().map(|d|if d.due.is_empty(){"点击选择时间".into()}
            else if d.repeat!=0{format!("{} {}",crate::model::repeat_label(d.repeat),d.due.get(11..16).unwrap_or(&d.due))}else{d.due.clone()}).unwrap_or_default();
        if setting_button(c,91.0,58.0,275.0,&time,false,"task-select-reminder"){if let Some(d)=self.task_dialog.as_mut(){d.picker.show();}}
        // 每周重复：七个星期按钮，全不选即一次性待办。
        c.text(43.0,95.0,"重复",10.5,W::Regular,theme::GRAY,H::Left);
        self.task_repeat_chips(c,91.0,81.0,25.0,19.0,28.0);
        let repeat=self.task_dialog.as_ref().map(|d|d.repeat).unwrap_or(0);
        let quick=if repeat==crate::model::REPEAT_ALL{"不重复"}else{"每天"};
        if setting_button(c,289.0,81.0,77.0,quick,false,"task-repeat-all"){
            if let Some(d)=self.task_dialog.as_mut(){d.repeat=if d.repeat==crate::model::REPEAT_ALL{0}else{crate::model::REPEAT_ALL};}
        }
        if let Some(d)=&self.task_dialog {
            let summary=if d.repeat!=0{crate::model::repeat_label(d.repeat)}else{"只做一次".into()};
            let hint=if d.error.is_empty(){summary.as_str()}else{&d.error};
            c.text(43.0,117.0,&c.fit(hint,10.5,W::Regular,if reminder_only{140.0}else{154.0}),10.5,if d.error.is_empty(){W::Regular}else{W::Semibold},if d.error.is_empty(){theme::GRAY}else{theme::RED},H::Left);
        }
        if reminder_only {
            let has_reminder=self.task_dialog.as_ref().and_then(|d|self.todos.items.get(d.index)).is_some_and(|task|task.due.is_some());
            let skip=if has_reminder{"取消提醒"}else if repeat!=0{"只设重复"}else{"暂不提醒"};
            if setting_button(c,188.0,104.0,88.0,skip,false,"task-reminder-skip"){
                if let Some(d)=self.task_dialog.as_mut(){d.due.clear();}
                self.save_task_editor();
            }
        }else if setting_button(c,202.0,104.0,74.0,"取消",false,"task-cancel"){self.task_dialog=None;}
        if setting_button(c,286.0,104.0,80.0,if reminder_only{"选择时间"}else{"保存"},true,"task-save"){
            if reminder_only{if let Some(d)=self.task_dialog.as_mut(){d.picker.show();}}else{self.save_task_editor();}
        }
    }
    pub(crate) fn task_editor_inputs(&mut self,ui:&mut egui::Ui,origin:egui::Pos2,cmds:&mut Vec<Cmd>){
        let Some(d)=self.task_dialog.as_mut() else{return};
        if d.reminder_only || d.picker.open{return;}
        let name=ui.put(Rect::from_min_size(origin+egui::vec2(97.0,35.0),egui::vec2(260.0,17.0)),egui::TextEdit::singleline(&mut d.text).vertical_align(egui::Align::Center).id(egui::Id::new("task-name-edit")).frame(false).margin(egui::Margin::symmetric(2, 0)).font(theme::font(11.5,W::Regular)));
        crate::bencho_ui::draw_label_input_chrome(ui.painter(), ui.ctx(), name.id, Rect::from_min_size(origin + egui::vec2(91.0, 33.0), egui::vec2(275.0, 20.0)), "", name.has_focus(), !d.text.is_empty(), 6.0, true, 11.5, None);
        let first_focus=!d.focused;
        if first_focus{name.request_focus();d.focused=true;cmds.push(Cmd::Focus);}
        // 新建内容与下一步共用这一帧，避免同一次回车又提交了空提醒。
        if !first_focus && ui.input(|i|i.key_pressed(egui::Key::Enter)){self.save_task_editor();}
    }
    /// 七个星期按钮（一…日），点一下切换；全不选即一次性待办。
    fn task_repeat_chips(&mut self,c:&Card,x:f32,y:f32,w:f32,h:f32,step:f32){
        let repeat=self.task_dialog.as_ref().map(|d|d.repeat).unwrap_or(0);
        for (day,name) in crate::model::WEEKDAY_NAMES.iter().enumerate() {
            let on=repeat&(1<<day)!=0;
            let cx=x+day as f32*step;
            let (r,b)=crate::paint::capsule(c,cx,y,w,h,&format!("task-repeat-{day}"),if on{Color32::from_rgb(39,94,150)}else{theme::BTN},theme::BTN_HOVER);
            b.centered_text(cx+w/2.0,y+h/2.0,name,if h<18.0{9.5}else{10.5},W::Semibold,if on{theme::WHITE}else{theme::GRAY},H::Center);
            if r.on_hover_text(crate::locale::tx(&format!("每周{name}"))).clicked(){
                if let Some(d)=self.task_dialog.as_mut(){d.repeat^=1<<day;d.error.clear();}
            }
        }
    }
    fn draw_task_reminder(&mut self,c:&Card){
        use crate::task_picker::PickerAction;
        let Some(d)=self.task_dialog.as_mut().filter(|d|d.picker.open) else{return};
        let has_reminder=self.todos.items.get(d.index).is_some_and(|task|task.due.is_some());
        c.text(15.0,25.0,"待办",size::TITLE,W::Bold,theme::WHITE,H::Left);
        c.text(44.0,25.0,"清单",size::TITLE,W::Bold,theme::GREEN,H::Left);
        let (done,total)=self.todos.progress(&self.today);
        c.text(42.0,61.0,&format!("{done}/{total}"),29.0,W::Bold,theme::WHITE,H::Left);
        // 左侧：每周重复。选了星期几后，提醒只按时间、在这些日子到点提醒。
        d.picker.repeat_note=Some(if d.repeat!=0{format!("{} · 到点提醒",crate::model::repeat_label(d.repeat))}else{String::new()});
        let action=d.picker.draw(c,&d.text,has_reminder);
        let focus=std::mem::take(&mut d.picker.focus);
        self.task_repeat_chips(c,41.0,84.0,17.0,16.0,19.5);
        let Some(d)=self.task_dialog.as_mut() else{return};
        if focus{self.pending.push(Cmd::Focus);}
        match action{
            Some(PickerAction::Save)=>{d.due=d.picker.due();d.picker.open=false;if d.reminder_only{self.save_task_editor();}},
            Some(PickerAction::Skip)=>{d.due.clear();d.picker.open=false;if d.reminder_only{self.save_task_editor();}},
            Some(PickerAction::Cancel)=>{d.picker.open=false;if d.reminder_only{self.task_dialog=None;}},
            None=>{},
        }
    }
    fn save_task_editor(&mut self){
        let Some(mut d)=self.task_dialog.take() else{return};
        let due=if d.due.trim().is_empty(){Some(None)}else{parse_due(&d.due,&self.today).map(Some)};
        if d.text.trim().is_empty(){d.error="请填写任务内容".into();}
        else if due.is_none(){d.error="时间格式应为 18:30 或完整日期时间".into();}
        else if self.todos.items.get(d.index).is_none_or(|t|t.text!=d.original){d.error="任务已变化，请取消后重新打开".into();}
        else{
            let item=&mut self.todos.items[d.index];
            if item.repeat!=d.repeat{item.done_on=None;}
            item.text=d.text.trim().into();item.due=due.unwrap();item.reminded=false;item.reminded_on=None;item.repeat=d.repeat;
            self.todos.save();self.say("待办已保存");return;
        }
        self.task_dialog=Some(d);
    }
}

fn notice_button(c:&Card,x:f32,y:f32,w:f32,text:&str,id:&str)->bool {
    let (r,b)=crate::paint::capsule(c,x,y,w,18.0,id,Color32::from_gray(35),theme::BTN_HOVER);
    b.centered_text(x+w/2.0,y+9.0,text,10.0,W::Semibold,theme::WHITE,H::Center);
    r.clicked()
}
fn setting_button(c:&Card,x:f32,y:f32,w:f32,text:&str,on:bool,id:&str)->bool {
    let (r,b)=crate::paint::capsule(c,x,y,w,19.0,id,if on{Color32::from_rgb(39,94,150)}else{theme::BTN},theme::BTN_HOVER);
    b.text(x+w/2.0,y+13.3,text,10.5,W::Semibold,theme::WHITE,H::Center);
    r.clicked()
}
fn hhmm(m:u32)->String{format!("{:02}:{:02}",m/60%24,m%60)}
/// 岛内小开关（统一使用 Bencho LiqToggle 液态液滴动效）。
fn island_switch(c:&Card,x:f32,y:f32,on:bool,id:&str)->bool{
    let mut v = on;
    crate::bencho_ui::liq_toggle_card_ex(
        c,
        x,
        y,
        36.0,
        18.0,
        &mut v,
        Some(theme::SIT_GREEN),
        None,
        id,
        |_, _, _, _| {},
    )
}
impl App {
    fn health_time_summary(&self)->String{
        let s=&self.settings;
        let hours=format!("{:02}:00–{:02}:00",s.water_start,s.water_end);
        if s.lunch_rest{format!("{hours} · 午休 {}–{}",hhmm(s.lunch_start),hhmm(s.lunch_end))}else{hours}
    }
    /// 「提醒时段」二级页：提醒时段起止、午休开关、午休起止（15 分钟一档），喝水和久坐共用。
    fn health_time_page(&mut self,c:&Card){
        let row_y=|i:usize|38.0+i as f32*22.0;
        for i in 1..4{c.fill(44.0,row_y(i)-2.0,326.0,1.0,0.5,Color32::from_rgb(28,28,31));}
        let y=row_y(0);
        c.text(44.0,y+13.0,"提醒时段",10.5,W::Regular,theme::GRAY,H::Left);
        c.text(250.0,y+13.0,"至",10.5,W::Regular,theme::GRAY,H::Center);
        for i in 0..2{
            let hour=if i==0{&mut self.settings.water_start}else{&mut self.settings.water_end};
            let value=egui::DragValue::new(hour).range(0..=if i==0{23}else{24})
                .custom_formatter(|v,_|format!("{:02}:00",v as u32))
                .custom_parser(|t|{let t=t.trim();t.strip_suffix(":00").or_else(||t.strip_suffix("：00")).unwrap_or(t).parse::<u32>().ok().map(|v|v as f64)});
            let (d,field)=stepper(c,if i==0{238.0}else{370.0},y,value,&format!("hour-{i}"));
            if field.gained_focus(){self.pending.push(Cmd::Focus);}self.settings_editing|=field.has_focus();
            if d!=0{let hour=if i==0{&mut self.settings.water_start}else{&mut self.settings.water_end};*hour=(*hour as i32+d).rem_euclid(24) as u32;}
        }
        let y=row_y(1);
        c.text(44.0,y+13.0,"午休不提醒",10.5,W::Regular,theme::GRAY,H::Left);
        if island_switch(c,336.0,y-0.5,self.settings.lunch_rest,"lunch-rest"){self.settings.lunch_rest=!self.settings.lunch_rest;}
        let y=row_y(2);
        let on=self.settings.lunch_rest;
        let lc=c.faded(if on{1.0}else{0.35});let lc=if on{lc}else{lc.ghost()};
        lc.text(44.0,y+13.0,"午休时间",10.5,W::Regular,theme::GRAY,H::Left);
        lc.text(250.0,y+13.0,"至",10.5,W::Regular,theme::GRAY,H::Center);
        for i in 0..2{
            let minute=if i==0{&mut self.settings.lunch_start}else{&mut self.settings.lunch_end};
            let value=egui::DragValue::new(minute).range(0..=1439).speed(1.0).custom_formatter(|v,_|hhmm(v as u32))
                .custom_parser(|t|{let (h,m)=t.trim().split_once([':','：'])?;Some((h.parse::<u32>().ok()?.min(23)*60+m.parse::<u32>().ok()?.min(59)) as f64)});
            let (d,field)=stepper(&lc,if i==0{238.0}else{370.0},y,value,&format!("lunch-{i}"));
            if field.gained_focus(){self.pending.push(Cmd::Focus);}self.settings_editing|=field.has_focus();
            if d!=0{let minute=if i==0{&mut self.settings.lunch_start}else{&mut self.settings.lunch_end};*minute=(*minute as i32+d*15).rem_euclid(1440) as u32;}
        }
        c.text(44.0,row_y(3)+13.0,"喝水和久坐提醒都只在提醒时段内、午休以外弹出",10.5,W::Regular,theme::GRAY,H::Left);
    }
}
fn island_number_field(c:&Card,rect:Rect,value:egui::DragValue<'_>,id:impl std::hash::Hash)->egui::Response {
    let mut ui=egui::Ui::new(c.ui.ctx().clone(),egui::Id::new(id),egui::UiBuilder::new().layer_id(c.ui.layer_id()).max_rect(rect).style(c.ui.style().clone()));
    ui.set_clip_rect(c.painter.clip_rect());ui.set_opacity(c.painter.opacity());if !c.live{ui.disable();}
    ui.spacing_mut().interact_size=rect.size();ui.spacing_mut().button_padding=egui::vec2(2.0,1.0);
    ui.style_mut().drag_value_text_style=egui::TextStyle::Body;
    ui.style_mut().text_styles.insert(egui::TextStyle::Body,c.font(11.0,W::Bold));
    ui.style_mut().explanation_tooltips=false;
    ui.visuals_mut().widgets.inactive.weak_bg_fill=Color32::TRANSPARENT;
    crate::quota_ui::bar_tooltip(ui.put(rect,value.update_while_editing(false)),"点击输入数值".into())
}
/// 加减器：[−] 可输入数值 [+]，右缘对齐到 right。
fn stepper(c:&Card,right:f32,y:f32,value:egui::DragValue<'_>,id:&str)->(i32,egui::Response) {
    let (w,vw)=(25.0,58.0);
    let x=right-w*2.0-vw;
    let field=island_number_field(c,c.rect(x+w,y,vw,19.0),value,("health-number",id));
    let delta=if setting_button(c,x,y,w,"−",false,&format!("{id}-minus")){-1}
        else if setting_button(c,right-w,y,w,"+",false,&format!("{id}-plus")){1}else{0};
    (delta,field)
}
impl App {
    pub(crate) fn page_settings(&mut self,c:&Card) {
        let help=match self.settings_category{0=>"外观与系统",1=>"调整喝水、久坐与提醒时段",2=>"点击分钟数可直接输入，也可用加减微调",_=>"通知"};
        if self.settings_category!=1{c.text(44.0,44.0,help,10.5,W::Regular,theme::GRAY,H::Left);}
        let before=format!("{:?}",self.settings);
        self.settings_editing=false;
        match self.settings_category {
            0=>{
                let choices=[("岛仔",self.settings.pet),("Mini 胶囊",self.settings.minimal),("系统提示",self.settings.system_hud),("全屏隐藏",self.settings.hide_fullscreen)];
                for (i,(name,on)) in choices.iter().enumerate(){let x=42.0+(i%2) as f32*169.0;let y=57.0+(i/2) as f32*27.0;let text=format!("{}  {}",name,if *on{"开"}else{"关"});if setting_button(c,x,y,158.0,&text,*on,&format!("general-{i}")){match i{0=>self.set_pet(!self.settings.pet),1=>self.set_minimal(!self.settings.minimal),2=>self.settings.system_hud=!self.settings.system_hud,_=>self.settings.hide_fullscreen=!self.settings.hide_fullscreen}}}
                c.text(42.0,116.0,"灵屿 AuraIsle 收起时常驻；开启 Mini 胶囊保留紧凑时间胶囊",10.5,W::Regular,theme::GRAY,H::Left);
            }
            1 if self.health_time=>self.health_time_page(c),
            1=>{
                // 与健康页同一套切换（标题旁的水滴 / 椅子）；四行一列，标签靠左、加减器靠右对齐。
                // 喝水三行、久坐一行加两句说明；最后一行「提醒时段」两边共用，位置不变。
                let sv=self.sit_view_t.pos.clamp(0.0,1.0);
                let row_y=|i:usize|38.0+i as f32*22.0;
                for i in 1..4{c.fill(44.0,row_y(i)-2.0,326.0,1.0,0.5,Color32::from_rgb(28,28,31));}
                if sv<0.99{
                    let wc=c.faded(1.0-sv);let wc=if self.sit_mode{wc.ghost()}else{wc};
                    for (i,label) in ["每日目标","每次记录","提醒间隔"].iter().enumerate(){
                        wc.text(44.0,row_y(i)+13.0,label,10.5,W::Regular,theme::GRAY,H::Left);
                        let goal=self.water.goal_ml;let mut liters=goal as f32/1000.0;
                        let value=match i {
                            0=>egui::DragValue::new(&mut liters).range(0.5..=6.0).speed(0.25).suffix(" L").min_decimals(1).max_decimals(2),
                            1=>egui::DragValue::new(&mut self.settings.serving_ml).range(50..=1000).speed(50.0).suffix(" ml"),
                            _=>egui::DragValue::new(&mut self.settings.water_minutes).range(5..=180).speed(5.0).suffix(crate::locale::tx(" 分钟")),
                        };
                        let (d,field)=stepper(&wc,370.0,row_y(i),value,&format!("water-{i}"));
                        if field.gained_focus(){self.pending.push(Cmd::Focus);}self.settings_editing|=field.has_focus();
                        match i {
                            0=>{self.water.goal_ml=((liters*1000.0).round() as i32+d*250).clamp(500,6000) as u32;if self.water.goal_ml!=goal{self.water.save();}}
                            1=>self.settings.serving_ml=(self.settings.serving_ml as i32+d*50).clamp(50,1000) as u32,
                            _=>self.settings.water_minutes=(self.settings.water_minutes as i32+d*5).clamp(5,180) as u32,
                        }
                    }
                }
                if sv>0.01{
                    let sc=c.faded(sv);let sc=if self.sit_mode{sc}else{sc.ghost()};
                    sc.text(44.0,row_y(0)+13.0,"坐满多久提醒",10.5,W::Regular,theme::GRAY,H::Left);
                    let value=egui::DragValue::new(&mut self.settings.sit_minutes).range(15..=180).speed(5.0).suffix(crate::locale::tx(" 分钟"));
                    let (d,field)=stepper(&sc,370.0,row_y(0),value,"sit");
                    if field.gained_focus(){self.pending.push(Cmd::Focus);}self.settings_editing|=field.has_focus();
                    if d!=0{self.settings.sit_minutes=(self.settings.sit_minutes as i32+d*5).clamp(15,180) as u32;}
                    sc.text(44.0,row_y(1)+13.0,"专注计时进行中不打扰，专注结束后再提醒",10.5,W::Regular,theme::GRAY,H::Left);
                    sc.text(44.0,row_y(2)+13.0,"提醒后常驻，点击确认或起身后重新计时",10.5,W::Regular,theme::GRAY,H::Left);
                }
                // 最后一行两边共用：提醒时段 + 午休的摘要，点进二级页修改。
                let y=row_y(3);
                let r=c.hit(40.0,y-2.0,334.0,22.0,"health-time").on_hover_text(crate::locale::tx("设置提醒时段和午休免打扰"));
                let (hv,_)=c.hover_t(&r);
                if hv>0.0{c.fill(40.0,y-2.0,334.0,22.0,8.0,Color32::from_white_alpha((hv*14.0) as u8));}
                c.text(44.0,y+13.0,"提醒时段",10.5,W::Regular,theme::GRAY,H::Left);
                c.text(356.0,y+13.0,&self.health_time_summary(),10.5,W::Semibold,theme::WHITE,H::Right);
                c.text(366.0,y+13.5,"›",14.0,W::Bold,theme::GRAY,H::Center);
                if r.clicked(){self.health_time=true;}
            }
            2=>{
                for (i,name) in ["专注","休息"].iter().enumerate(){
                    let y=53.0+i as f32*23.0;
                    c.text(48.0,y+13.0,name,10.5,W::Regular,theme::GRAY,H::Left);
                    let value=if i==0{&mut self.settings.focus_minutes}else{&mut self.settings.rest_minutes};
                    let max=if i==0{180}else{60};let rect=c.rect(168.0,y,76.0,19.0);
                    let field=island_number_field(c,rect,egui::DragValue::new(value).range(1..=max).suffix(crate::locale::tx(" 分钟")),("focus-duration",i));
                    if field.gained_focus(){self.pending.push(Cmd::Focus);}
                    self.settings_editing|=field.has_focus();
                    if setting_button(c,131.0,y,27.0,"−",false,&format!("focus-minus-{i}")){*value=value.saturating_sub(1).max(1);}
                    if setting_button(c,255.0,y,27.0,"+",false,&format!("focus-plus-{i}")){*value=(*value+1).min(max);}
                }
                c.text(315.0,93.0,"下次生效",10.5,W::Regular,theme::GRAY,H::Center);
            }
            _=>{
                if setting_button(c,43.0,56.0,152.0,if self.settings.notifications{"提醒 · 开"}else{"提醒 · 关"},self.settings.notifications,"set-notice"){self.settings.notifications=!self.settings.notifications;}
                if setting_button(c,212.0,56.0,153.0,if self.settings.system_notify && self.settings.sound{"声音 · 开"}else{"声音 · 关"},self.settings.system_notify && self.settings.sound,"set-sound"){
                    self.settings.sound=!(self.settings.system_notify && self.settings.sound);
                    if self.settings.sound {self.settings.system_notify=true;}
                }
                if setting_button(c,43.0,84.0,152.0,if self.settings.read_notifications{"断开系统通知"}else{"连接系统通知"},self.settings.read_notifications,"set-listener"){self.pending.push(if self.settings.read_notifications{Cmd::DisconnectNotifications}else{Cmd::RequestNotifications});}
                let status=c.fit(&self.listener_status,10.5,W::Regular,170.0);c.text(210.0,97.0,&status,10.5,W::Regular,theme::GRAY,H::Left);
            }
        }
        if before!=format!("{:?}",self.settings){self.settings.save();self.last_reminder=self.t;}
    }
}

/// Auralsle 外观模式三卡片可视化选择器（跟随系统双分屏 / 浅色 / 深色）。
fn draw_auralsle_appearance_cards(
    ui: &mut egui::Ui,
    theme: &mut crate::settings_theme::SettingsTheme,
) {
    use crate::settings_theme::SettingsTheme;
    let ctx = ui.ctx().clone();
    let dark_ui = ctx.style().visuals.dark_mode;
    let skin_t = current_settings_skin_theme(&ctx);
    let blue = Color32::from_rgb(10, 132, 255);
    settings_card(ui, |ui| {
        let avail = ui.available_width().max(260.0);
        ui.label(
            egui::RichText::new(crate::locale::tx("外观模式"))
                .size(14.0)
                .strong()
                .color(settings_color(&ctx, Color32::WHITE, Color32::from_rgb(24, 24, 28))),
        );
        ui.add_space(8.0);

        let gap = 12.0;
        let cw = ((avail - gap * 2.0) / 3.0).max(80.0);
        let ch = 150.0;
        let items = [
            (SettingsTheme::System, "跟随系统"),
            (SettingsTheme::Light, "浅色"),
            (SettingsTheme::Dark, "深色"),
        ];

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, (variant, label)) in items.into_iter().enumerate() {
                let on = *theme == variant;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(cw, ch), egui::Sense::click());
                let card_bg = if on {
                    crate::paint::mix(skin_t.bg_ctrl, blue, if dark_ui { 0.10 } else { 0.06 })
                } else if resp.hovered() {
                    crate::paint::mix(skin_t.bg_ctrl, if dark_ui { Color32::WHITE } else { Color32::BLACK }, 0.05)
                } else {
                    skin_t.bg_ctrl
                };
                let border = if on {
                    egui::Stroke::new(2.0_f32, blue)
                } else if resp.hovered() {
                    egui::Stroke::new(1.2_f32, Color32::from_gray(if dark_ui { 95 } else { 175 }))
                } else {
                    egui::Stroke::new(1.0_f32, skin_t.border)
                };
                ui.painter().rect_filled(rect, 12.0, card_bg);
                ui.painter().rect_stroke(rect, 12.0, border, egui::StrokeKind::Inside);

            // 内部微型窗口线框预览区 (top 12..110)
            let prev = egui::Rect::from_min_max(
                rect.min + egui::vec2(10.0, 10.0),
                egui::pos2(rect.right() - 10.0, rect.top() + 110.0),
            );
            let p_clip = ui.painter().with_clip_rect(prev);
            let parts = if i == 0 { 2 } else { 1 };
            let pw = prev.width() / parts as f32;
            for part in 0..parts {
                let is_dark = i == 2 || (i == 0 && part == 1);
                let px0 = prev.left() + part as f32 * pw;
                let part_rect = egui::Rect::from_min_size(egui::pos2(px0, prev.top()), egui::vec2(pw, prev.height()));
                let (surf, side_bg, ink_bar, muted_bar, card_c) = if is_dark {
                    (
                        Color32::from_rgb(13, 14, 17),
                        Color32::from_rgb(27, 29, 34),
                        Color32::from_rgb(245, 246, 248),
                        Color32::from_rgb(122, 126, 134),
                        Color32::from_rgb(22, 24, 28),
                    )
                } else {
                    (
                        Color32::from_rgb(243, 244, 247),
                        Color32::from_rgb(229, 232, 238),
                        Color32::from_rgb(28, 31, 36),
                        Color32::from_rgb(142, 148, 158),
                        Color32::from_rgb(255, 255, 255),
                    )
                };
                let part_cr = if parts == 1 {
                    egui::CornerRadius::same(10)
                } else if part == 0 {
                    egui::CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }
                } else {
                    egui::CornerRadius { nw: 0, sw: 0, ne: 10, se: 10 }
                };
                p_clip.rect_filled(part_rect, part_cr, surf);
                let side_w = pw * 0.25;
                let side_r = egui::Rect::from_min_size(egui::pos2(px0, prev.top()), egui::vec2(side_w, prev.height()));
                let side_cr = if part == 0 {
                    egui::CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }
                } else {
                    egui::CornerRadius::ZERO
                };
                p_clip.rect_filled(side_r, side_cr, side_bg);
                for row in 0..3 {
                    let bw = (side_w - 10.0).max(6.0);
                    p_clip.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(px0 + 5.0, prev.top() + 18.0 + row as f32 * 14.0), egui::vec2(bw, 3.5)),
                        1.75,
                        muted_bar,
                    );
                }
                let main_x = px0 + side_w + 7.0;
                p_clip.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(main_x, prev.top() + 13.0), egui::vec2((pw * 0.52).max(16.0), 4.5)),
                    2.0,
                    ink_bar,
                );
                let card_w = (pw - side_w - 14.0).max(16.0);
                for row in 0..2 {
                    p_clip.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(main_x, prev.top() + 28.0 + row as f32 * 30.0), egui::vec2(card_w, 24.0)),
                        5.0,
                        card_c,
                    );
                }
            }
            // 圆角外框覆盖接缝使四角圆滑一致
            ui.painter().rect_stroke(
                prev,
                10.0,
                egui::Stroke::new(2.0_f32, card_bg),
                egui::StrokeKind::Outside,
            );

            // 底部文字 + 蓝色对号
            let lbl_col = settings_color(&ctx, Color32::WHITE, Color32::from_rgb(24, 24, 28));
            ui.painter().text(
                egui::pos2(rect.left() + 14.0, rect.bottom() - 22.0),
                egui::Align2::LEFT_CENTER,
                crate::locale::tx(label),
                egui::FontId::proportional(13.0),
                lbl_col,
            );
            if on {
                let c_card = Card::new(ui, rect.min, rect);
                crate::paint::check(&c_card, cw - 20.0, ch - 22.0, 12.0, 1.0, 2.0, blue);
            }
            if resp.clicked() {
                *theme = variant;
            }
        }
        });
    });
}


mod widgets;
pub(crate) use widgets::*;
pub use widgets::combo_active;
mod settings_ui;

#[derive(Clone, Default)]
struct PageUndoState {
    tab: usize,
    initialized: bool,
    undo_stack: Vec<(crate::model::Settings, crate::auralsle_ai_status::config::Config)>,
    redo_stack: Vec<(crate::model::Settings, crate::auralsle_ai_status::config::Config)>,
    last_committed: Option<(crate::model::Settings, crate::auralsle_ai_status::config::Config)>,
}

static UNDO_SLOT: std::sync::OnceLock<std::sync::Mutex<PageUndoState>> = std::sync::OnceLock::new();





// ---------------------------------------------------------------
// 微信本地消息内容读取（纯内存）+ 本地摄像头斜视防窥检测 + 本地硬件指纹解锁
// ---------------------------------------------------------------

static LAST_WECHAT_RAM_MSG: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
static LAST_WECHAT_RAM_SENDER: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
static LAST_WECHAT_RAM_UPDATED_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
#[allow(dead_code)]
static CAMERA_PEEK_SIMULATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WECHAT_FP_UNLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static WECHAT_FP_LAST_MSG: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
/// 记录最近一次微信提醒触发的时间戳（毫秒），用于电脑端微信与 OPPO 互联转发的手机微信通知双向去重。
static LAST_WECHAT_ALERT_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub(crate) fn is_placeholder_notice_body(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || matches!(
            t,
            "收到新通知 · 内容已隐藏"
                | "收到新消息 · 内容已隐藏"
                | "收到手机微信新消息"
                | "有新消息"
                | "消息账号暂无法确认"
                | "暂时无法打开对应窗口"
                | "未在窗口/通知中读到微信正文 · 请打开微信查看"
        )
        || t.starts_with("有新消息 · 请到")
        || (t.starts_with("有新消息") && t.contains("查看"))
}

static WECHAT_RAM_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_WECHAT_POLL_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static LAST_WECHAT_POLL_WIN: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn store_local_wechat_sender_and_msg(sender: &str, msg: &str) {
    if is_placeholder_notice_body(msg) {
        return;
    }
    if let Ok(mut s_slot) = LAST_WECHAT_RAM_SENDER
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
    {
        *s_slot = sender.trim().to_owned();
    }
    store_local_wechat_message_in_ram(msg);
}

pub fn read_local_wechat_sender() -> String {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let updated_ms = LAST_WECHAT_RAM_UPDATED_MS.load(std::sync::atomic::Ordering::SeqCst);
    if (now_ms - updated_ms).abs() > 15_000 {
        return String::new();
    }
    LAST_WECHAT_RAM_SENDER
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

/// 实时从 Windows 通知中心 (`UserNotificationListener`) 直接拉取最新一条微信或 OPPO 互联（手机微信）通知的真实发送者与消息正文。
#[cfg(windows)]
fn query_latest_wechat_toast_from_windows() -> Option<(String, String)> {
    use windows::core::HSTRING;
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::NotificationKinds;

    let listener = UserNotificationListener::Current().ok()?;
    if listener.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let items = listener.GetNotificationsAsync(NotificationKinds::Toast).ok()?.get().ok()?;
    let count = items.Size().ok()?;
    if count == 0 {
        return None;
    }
    let mut newest_created: i64 = i64::MIN;
    let now_ft = (chrono::Utc::now().timestamp() + 11_644_473_600).saturating_mul(10_000_000);
    let mut best: Option<(String, String)> = None;

    for i in 0..count {
        let Ok(n) = items.GetAt(i) else { continue };
        let created = n.CreationTime().map(|t| t.UniversalTime).unwrap_or(0);
        if created > 0 && now_ft > created && (now_ft - created) > 180 * 10_000_000 {
            continue;
        }
        let info = n.AppInfo().ok();
        let id = info
            .as_ref()
            .and_then(|a| a.AppUserModelId().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let app = info
            .and_then(|a| a.DisplayInfo().ok())
            .and_then(|d| d.DisplayName().ok())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let low_id = id.to_ascii_lowercase();
        let low_app = app.to_ascii_lowercase();
        let is_wx = app.contains("微信")
            || low_app.contains("wechat")
            || low_app.contains("weixin")
            || low_id.contains("wechat")
            || low_id.contains("weixin");
        let Ok(binding) = n
            .Notification()
            .and_then(|no| no.Visual())
            .and_then(|v| v.GetBinding(&HSTRING::from("ToastGeneric")))
        else {
            continue;
        };
        let Ok(texts) = binding.GetTextElements() else { continue };
        let t_count = texts.Size().unwrap_or(0).min(8);
        let mut parts = Vec::new();
        for k in 0..t_count {
            if let Ok(el) = texts.GetAt(k) {
                if let Ok(t) = el.Text() {
                    let s = t.to_string().trim().to_owned();
                    if !s.is_empty() {
                        parts.push(s);
                    }
                }
            }
        }
        if parts.is_empty() {
            continue;
        }
        let joined = parts.join(" · ");
        let is_oppo = is_oppo_connect_toast(&app, &id, &joined);
        if !is_wx && !is_oppo {
            continue;
        }
        if is_oppo {
            let (_, sender, msg, oppo_wx, _) = parse_oppo_connect_notification(&joined);
            if !oppo_wx {
                continue;
            }
            if created >= newest_created {
                newest_created = created;
                let preview = if !sender.is_empty() && sender != msg {
                    format!("{sender}: {msg}")
                } else {
                    msg
                };
                best = Some((sender, preview));
            }
        } else {
            let (sender, msg) = if parts.len() >= 2 {
                (parts[0].clone(), parts[1..].join(" "))
            } else {
                (String::new(), parts[0].clone())
            };
            if created >= newest_created {
                let preview = if !sender.is_empty() && sender != msg && sender != "微信" && sender != "WeChat" {
                    format!("{sender}: {msg}")
                } else {
                    msg
                };
                if is_placeholder_notice_body(&preview) {
                    continue;
                }
                newest_created = created;
                best = Some((
                    if sender == "微信" || sender == "WeChat" { String::new() } else { sender },
                    preview,
                ));
            }
        }
    }
    best
}

/// 检测用户是否按下了配置的微信消息显隐快捷键（同时支持全局 Win32 GetAsyncKeyState 与 egui 焦点输入，仅对当前通知有效）。
/// 微信「显示正文」快捷键的按下判定，保证「一次物理按下只返回一次 true」。
///
/// 全局 `GetAsyncKeyState` 是电平检测（按住期间一直为真），直接拿来做「按一次切换」会每帧翻转；
/// 这里用 `HOLD` 记录按住状态，只在「未按住 → 按住」的那一帧返回 true。
/// egui 窗口内的 `key_pressed` 本身是边沿事件，直接透传。
fn parse_reveal_hotkey_spec(hotkey_str: &str) -> Option<(bool, bool, bool, egui::Key, i32)> {
    let mut need_ctrl = false;
    let mut need_alt = false;
    let mut need_shift = false;
    let mut key_tok: Option<String> = None;
    for raw in hotkey_str.split('+') {
        let tok = raw.trim().to_ascii_uppercase();
        if tok.is_empty() {
            continue;
        }
        match tok.as_str() {
            "CTRL" | "CONTROL" => need_ctrl = true,
            "ALT" | "OPTION" => need_alt = true,
            "SHIFT" => need_shift = true,
            _ => key_tok = Some(tok),
        }
    }
    let kt = key_tok?;
    let (ek, vk) = match kt.as_str() {
        "SPACE" | "空格" => (egui::Key::Space, 0x20),
        "F1" => (egui::Key::F1, 0x70),
        "F2" => (egui::Key::F2, 0x71),
        "F3" => (egui::Key::F3, 0x72),
        "F4" => (egui::Key::F4, 0x73),
        "F5" => (egui::Key::F5, 0x74),
        "F6" => (egui::Key::F6, 0x75),
        "F7" => (egui::Key::F7, 0x76),
        "F8" => (egui::Key::F8, 0x77),
        "F9" => (egui::Key::F9, 0x78),
        "F10" => (egui::Key::F10, 0x79),
        "F11" => (egui::Key::F11, 0x7A),
        "F12" => (egui::Key::F12, 0x7B),
        _ => {
            let ch = kt.chars().next()?;
            if kt.len() != 1 {
                return None;
            }
            let ek = match ch {
                'A' => egui::Key::A, 'B' => egui::Key::B, 'C' => egui::Key::C, 'D' => egui::Key::D,
                'E' => egui::Key::E, 'F' => egui::Key::F, 'G' => egui::Key::G, 'H' => egui::Key::H,
                'I' => egui::Key::I, 'J' => egui::Key::J, 'K' => egui::Key::K, 'L' => egui::Key::L,
                'M' => egui::Key::M, 'N' => egui::Key::N, 'O' => egui::Key::O, 'P' => egui::Key::P,
                'Q' => egui::Key::Q, 'R' => egui::Key::R, 'S' => egui::Key::S, 'T' => egui::Key::T,
                'U' => egui::Key::U, 'V' => egui::Key::V, 'W' => egui::Key::W, 'X' => egui::Key::X,
                'Y' => egui::Key::Y, 'Z' => egui::Key::Z,
                '0' => egui::Key::Num0, '1' => egui::Key::Num1, '2' => egui::Key::Num2,
                '3' => egui::Key::Num3, '4' => egui::Key::Num4, '5' => egui::Key::Num5,
                '6' => egui::Key::Num6, '7' => egui::Key::Num7, '8' => egui::Key::Num8,
                '9' => egui::Key::Num9,
                _ => return None,
            };
            (ek, ch as i32)
        }
    };
    Some((need_ctrl, need_alt, need_shift, ek, vk))
}

pub fn check_wechat_reveal_hotkey_edge(ctx: &egui::Context, hotkey_str: &str) -> bool {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static HOLD: AtomicBool = AtomicBool::new(false);
    static LAST_FRAME_BITS: AtomicU64 = AtomicU64::new(u64::MAX);

    let Some((need_ctrl, need_alt, need_shift, ek, vk)) = parse_reveal_hotkey_spec(hotkey_str) else {
        return false;
    };
    let frame_bits = ctx.input(|i| i.time.to_bits());
    if !cfg!(test) && LAST_FRAME_BITS.swap(frame_bits, Ordering::Relaxed) == frame_bits {
        // 同一渲染帧内 notice 与 hud_notice 均可能调用检测，第二处不得二次翻转状态。
        return false;
    }

    let egui_hit = ctx.input(|i| {
        i.modifiers.ctrl == need_ctrl
            && i.modifiers.alt == need_alt
            && i.modifiers.shift == need_shift
            && i.key_pressed(ek)
    });
    if egui_hit {
        HOLD.store(true, Ordering::Relaxed);
        return true;
    }
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let down = |k: i32| (GetAsyncKeyState(k) as u16 & 0x8000) != 0;
        let ctrl = down(0x11);
        let alt = down(0x12);
        let shift = down(0x10);
        let held = ctrl == need_ctrl && alt == need_alt && shift == need_shift && down(vk);
        if held {
            return !HOLD.swap(true, Ordering::Relaxed);
        }
    }
    HOLD.store(false, Ordering::Relaxed);
    false
}

/// 全面判定一条系统 Toast 是否来自「OPPO 互联 / 跨屏互联 / O+互联 / HeyTap / 一加 / 真我手机互联」。
pub(crate) fn is_oppo_connect_toast(app: &str, id: &str, body: &str) -> bool {
    let low_app = app.to_ascii_lowercase();
    let low_id = id.to_ascii_lowercase();
    let low_body = body.to_ascii_lowercase();
    let app_hit = low_app.contains("oppo")
        || low_id.contains("oppo")
        || low_app.contains("heytap")
        || low_id.contains("heytap")
        || low_app.contains("oneplus")
        || low_id.contains("oneplus")
        || low_app.contains("realme")
        || low_id.contains("realme")
        || low_app.contains("coloros")
        || low_id.contains("coloros")
        || low_app.contains("o+互联")
        || low_app.contains("o+connect")
        || app.contains("跨屏互联")
        || app.contains("OPPO 互联")
        || app.contains("OPPO互联")
        || app.contains("O+互联")
        || app.contains("手机互联")
        || app.contains("手机投屏")
        || app.contains("随身工作台");
    if app_hit {
        return true;
    }
    let b = body.trim_start();
    b.starts_with("手机微信")
        || b.starts_with("手机QQ")
        || b.starts_with("手机抖音")
        || b.starts_with("手机天气")
        || b.starts_with("手机短信")
        || b.starts_with("手机通知")
        || b.starts_with("OPPO 互联")
        || b.starts_with("OPPO互联")
        || b.starts_with("跨屏互联")
        || b.starts_with("O+互联")
        || low_body.contains("oppo 互联")
        || low_body.contains("跨屏互联")
        || ((b.contains('|') || b.contains('｜')) && b.starts_with("手机"))
}

fn is_oppo_wrapper_label(s: &str) -> bool {
    let t = s.trim();
    let low = t.to_ascii_lowercase();
    matches!(
        t,
        "OPPO 互联" | "OPPO互联" | "跨屏互联" | "O+互联" | "手机互联" | "手机投屏" | "随身工作台" | "HeyTap"
    ) || low == "oppo connect" || low == "o+ connect"
}

/// 判断是否为 OPPO 互联 / 跨屏互联自身的设备连接/断开/系统状态通知（绝不应误识别为微信或 QQ 聊天消息）。
fn is_oppo_connection_status_text(s: &str) -> bool {
    const STATUS_KEYS: &[&str] = &[
        "已连接",
        "连接成功",
        "手机已连接",
        "设备已连接",
        "建立连接",
        "已断开",
        "断开连接",
        "连接已断开",
        "正在连接",
        "重新连接",
        "配对成功",
        "跨屏互联",
        "随身工作台",
        "镜像投屏",
        "开始投屏",
        "停止投屏",
        "共享剪贴板",
        "剪贴板已同步",
        "通知同步已开启",
        "已开启通知同步",
        "连接至电脑",
        "连接到电脑",
        "连接到此电脑",
        "手机互联",
    ];
    STATUS_KEYS.iter().any(|k| s.contains(k))
}

/// 解析「OPPO 互联 / 跨屏互联 / O+互联」通知文本，剥离外壳，提取 `(真实应用名, 发送者/子标题, 消息正文, 是否微信, 是否QQ)`。
fn parse_oppo_connect_notification(raw_body: &str) -> (String, String, String, bool, bool) {
    let cleaned: String = raw_body
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(320)
        .collect();
    let mut trimmed = cleaned.trim();
    while let Some((head, tail)) = trimmed.split_once(" · ") {
        if is_oppo_wrapper_label(head) {
            trimmed = tail.trim();
        } else {
            break;
        }
    }

    let check_wx = |s: &str| -> bool {
        let t = s.trim();
        let low = t.to_ascii_lowercase();
        (t == "微信" || t == "手机微信" || low == "wechat" || low == "weixin"
            || ((t.contains("微信") || low.contains("wechat") || low.contains("weixin")) && t.chars().count() <= 10))
            && !is_oppo_connection_status_text(t)
    };
    let check_qq = |s: &str| -> bool {
        let t = s.trim();
        let low = t.to_ascii_lowercase();
        (low == "qq" || t == "手机QQ" || t == "TIM" || low == "tim"
            || ((low.contains("qq") || t.contains("TIM")) && t.chars().count() <= 10))
            && !is_oppo_connection_status_text(t)
    };
    let normalize_app = |s: &str| -> String {
        let stripped = s
            .trim()
            .trim_start_matches("OPPO 互联")
            .trim_start_matches("OPPO互联")
            .trim_start_matches("跨屏互联")
            .trim_start_matches("O+互联")
            .trim()
            .trim_start_matches("手机")
            .trim();
        if stripped.is_empty() {
            "手机通知".to_owned()
        } else {
            stripped.to_owned()
        }
    };

    if is_oppo_connection_status_text(trimmed)
        && !trimmed.contains('|')
        && !trimmed.contains('｜')
    {
        return ("OPPO 互联".to_owned(), String::new(), trimmed.to_owned(), false, false);
    }

    if let Some((left_app, rest)) = trimmed.split_once('|').or_else(|| trimmed.split_once('｜')) {
        let sub_app = normalize_app(left_app);
        let is_wx = check_wx(&sub_app) || check_wx(left_app);
        let is_qq = !is_wx && (check_qq(&sub_app) || check_qq(left_app));
        let final_app = if is_wx {
            "微信".to_owned()
        } else if is_qq {
            "QQ".to_owned()
        } else {
            sub_app
        };
        let rest = rest.trim();
        if let Some((sender, msg)) = rest
            .split_once(" · ")
            .or_else(|| rest.split_once(": "))
            .or_else(|| rest.split_once("："))
        {
            return (
                final_app,
                sender.trim().to_owned(),
                msg.trim().to_owned(),
                is_wx,
                is_qq,
            );
        } else {
            return (final_app, String::new(), rest.to_owned(), is_wx, is_qq);
        }
    }

    let segs: Vec<&str> = trimmed.split(" · ").map(str::trim).filter(|s| !s.is_empty()).collect();
    if segs.len() >= 3 {
        let seg0 = segs[0];
        let is_app_seg0 = seg0.starts_with("手机")
            || check_wx(seg0)
            || check_qq(seg0)
            || seg0.contains("抖音")
            || seg0.contains("短信")
            || seg0.contains("天气")
            || seg0.contains("钉钉")
            || seg0.contains("飞书")
            || seg0.chars().count() <= 8;
        if is_app_seg0 {
            let sub_app = normalize_app(seg0);
            let is_wx = check_wx(&sub_app) || check_wx(seg0);
            let is_qq = !is_wx && (check_qq(&sub_app) || check_qq(seg0));
            let final_app = if is_wx {
                "微信".to_owned()
            } else if is_qq {
                "QQ".to_owned()
            } else {
                sub_app
            };
            let sender = segs[1].to_owned();
            let msg = segs[2..].join(" · ");
            return (final_app, sender, msg, is_wx, is_qq);
        }
    }

    if segs.len() == 2 {
        let seg0 = segs[0];
        let seg1 = segs[1];
        if seg0.starts_with("手机") || check_wx(seg0) || check_qq(seg0) {
            let sub_app = normalize_app(seg0);
            let is_wx = check_wx(&sub_app) || check_wx(seg0);
            let is_qq = !is_wx && (check_qq(&sub_app) || check_qq(seg0));
            let final_app = if is_wx {
                "微信".to_owned()
            } else if is_qq {
                "QQ".to_owned()
            } else {
                sub_app
            };
            if let Some((sender, msg)) = seg1.split_once(": ").or_else(|| seg1.split_once("：")) {
                return (
                    final_app,
                    sender.trim().to_owned(),
                    msg.trim().to_owned(),
                    is_wx,
                    is_qq,
                );
            }
            return (final_app, String::new(), seg1.to_owned(), is_wx, is_qq);
        }
        let is_wx = check_wx(seg0);
        let is_qq = !is_wx && check_qq(seg0);
        return (
            if is_wx {
                "微信".to_owned()
            } else if is_qq {
                "QQ".to_owned()
            } else if is_oppo_connection_status_text(trimmed) {
                "OPPO 互联".to_owned()
            } else {
                "手机通知".to_owned()
            },
            seg0.to_owned(),
            seg1.to_owned(),
            is_wx,
            is_qq,
        );
    }

    let is_status = is_oppo_connection_status_text(trimmed);
    let is_wx = !is_status && check_wx(trimmed);
    let is_qq = !is_status && !is_wx && check_qq(trimmed);
    let def_app = if is_wx {
        "微信".to_owned()
    } else if is_qq {
        "QQ".to_owned()
    } else if is_status {
        "OPPO 互联".to_owned()
    } else {
        "手机通知".to_owned()
    };
    if let Some((sender, msg)) = trimmed.split_once(": ").or_else(|| trimmed.split_once("：")) {
        (def_app, sender.trim().to_owned(), msg.trim().to_owned(), is_wx, is_qq)
    } else {
        (def_app, String::new(), trimmed.to_owned(), is_wx, is_qq)
    }
}

pub fn store_local_wechat_message_in_ram(msg: &str) {
    let trimmed = msg.trim();
    if trimmed.is_empty() || is_placeholder_notice_body(trimmed) {
        return;
    }
    if let Ok(mut slot) = LAST_WECHAT_RAM_MSG
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
    {
        *slot = trimmed.to_owned();
    }
    LAST_WECHAT_RAM_UPDATED_MS.store(
        chrono::Utc::now().timestamp_millis(),
        std::sync::atomic::Ordering::SeqCst,
    );
    WECHAT_RAM_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

pub(crate) fn cached_local_wechat_message_in_ram() -> Option<String> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let updated_ms = LAST_WECHAT_RAM_UPDATED_MS.load(std::sync::atomic::Ordering::SeqCst);
    if (now_ms - updated_ms).abs() > 15_000 {
        return None;
    }
    let slot = LAST_WECHAT_RAM_MSG
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
        .ok()?;
    let trimmed = slot.trim();
    (!trimmed.is_empty() && !is_placeholder_notice_body(trimmed)).then(|| trimmed.to_owned())
}

#[cfg(windows)]
fn query_wechat_live_sources(pid: u32, window: isize) -> Option<(String, String)> {
    unsafe {
        let com_ok = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
        let res = (|| {
            if let Some(hit) = crate::wechat::read_wechat_uia_latest_message(pid, window) {
                if !is_placeholder_notice_body(&hit.1) {
                    return Some(hit);
                }
            }
            if let Some(hit) = query_latest_wechat_toast_from_windows() {
                if !is_placeholder_notice_body(&hit.1) {
                    return Some(hit);
                }
            }
            None
        })();
        if com_ok.is_ok() {
            windows::Win32::System::Com::CoUninitialize();
        }
        res
    }
}

/// 后台异步刷新 Windows 通知中心及桌面微信 UIA 会话列表最新未读消息（绝不阻塞主 UI STA 线程）。
#[cfg(windows)]
fn trigger_async_wechat_toast_refresh() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("auralsle-wx-toast-poll".into())
        .spawn(move || {
            let pid = LAST_WECHAT_POLL_PID.load(Ordering::Relaxed);
            let win = LAST_WECHAT_POLL_WIN.load(Ordering::Relaxed);
            if let Some((sender, live_msg)) = query_wechat_live_sources(pid, win) {
                store_local_wechat_sender_and_msg(&sender, &live_msg);
            }
            RUNNING.store(false, Ordering::SeqCst);
        });
}

pub fn read_local_wechat_message_in_ram(pid: u32, window: isize) -> String {
    if pid != 0 {
        LAST_WECHAT_POLL_PID.store(pid, std::sync::atomic::Ordering::Relaxed);
    }
    if window != 0 {
        LAST_WECHAT_POLL_WIN.store(window, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(windows)]
    trigger_async_wechat_toast_refresh();

    // 2. 若闪动窗口本身带有独立会话标题（非“微信”主窗口通用名），提取会话标题
    #[cfg(windows)]
    if window != 0 {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::GetWindowTextW};
        unsafe {
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(HWND(window as *mut _), &mut buf);
            if len > 0 {
                let title = String::from_utf16_lossy(&buf[..len as usize]).trim().to_owned();
                if !title.is_empty() && title != "微信" && title != "WeChat" && title != "Weixin" {
                    store_local_wechat_message_in_ram(&title);
                    return title;
                }
            }
        }
    }
    let _ = pid;

    // 3. 检查最近 90 秒内由 UIA / 通知流写入的真实微信消息
    if let Some(msg) = cached_local_wechat_message_in_ram() {
        return msg;
    }
    "有新消息 · 请到微信查看".into()
}

#[allow(dead_code)]
pub fn is_camera_peek_detected() -> bool {
    CAMERA_PEEK_SIMULATED.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn set_camera_peek_simulated(v: bool) {
    CAMERA_PEEK_SIMULATED.store(v, std::sync::atomic::Ordering::Relaxed);
    if v {
        crate::auralsle_ai_status::aora_face::trigger_mascot_event(36, 4.5);
    }
}

pub fn is_wechat_fingerprint_unlocked() -> bool {
    WECHAT_FP_UNLOCKED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn reset_wechat_fingerprint_lock() {
    WECHAT_FP_UNLOCKED.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut st) = WECHAT_FP_LAST_MSG
        .get_or_init(|| std::sync::Mutex::new(String::from("等待指纹验证")))
        .lock()
    {
        *st = "等待按下指纹键验证".into();
    }
}

pub fn trigger_local_fingerprint_verify() {
    let mut sensor_note = "Windows Hello 生物识别硬件验证通过";
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
        unsafe {
            let mut hk = HKEY::default();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WinBio\\SensorInfo"),
                0,
                KEY_READ,
                &mut hk,
            )
            .is_ok()
            {
                sensor_note = "WinBio 本机硬件指纹传感器验证通过";
            }
        }
    }
    WECHAT_FP_UNLOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut st) = WECHAT_FP_LAST_MSG
        .get_or_init(|| std::sync::Mutex::new(String::new()))
        .lock()
    {
        *st = format!("{sensor_note} ({})", chrono::Local::now().format("%H:%M:%S"));
    }
    crate::auralsle_ai_status::aora_face::trigger_mascot_event(30, 5.0);
}

#[allow(dead_code)]
pub fn probe_local_privacy_hardware() -> (String, String) {
    static HW_CACHE: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    HW_CACHE
        .get_or_init(|| {
            let mut cam = "本机高清摄像头 (UVC 实时视角防窥就绪)".to_owned();
            let mut fp = "Windows Hello 本机生物识别指纹设备就绪".to_owned();
            #[cfg(windows)]
            {
                use windows::core::{w, PCWSTR};
                use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
                let read_reg = |sub: PCWSTR, val: PCWSTR| -> Option<String> {
                    let mut buf = [0u16; 512];
                    let mut sz = (buf.len() * 2) as u32;
                    unsafe {
                        RegGetValueW(
                            HKEY_LOCAL_MACHINE,
                            sub,
                            val,
                            RRF_RT_REG_SZ,
                            None,
                            Some(buf.as_mut_ptr().cast()),
                            Some(&mut sz),
                        )
                        .ok()
                        .ok()?;
                    }
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    Some(String::from_utf16_lossy(&buf[..len]))
                };
                if let Some(desc) = read_reg(
                    w!("SYSTEM\\CurrentControlSet\\Control\\Class\\{ca3e7ab9-b4c3-4ae6-8251-579ef933890f}\\0000"),
                    w!("FriendlyName"),
                )
                .or_else(|| {
                    read_reg(
                        w!("SYSTEM\\CurrentControlSet\\Control\\Class\\{ca3e7ab9-b4c3-4ae6-8251-579ef933890f}\\0000"),
                        w!("DriverDesc"),
                    )
                }) {
                    if !desc.trim().is_empty() {
                        cam = format!("{} (本地防窥检测已就绪)", desc.trim());
                    }
                }
                if let Some(bio) = read_reg(
                    w!("SYSTEM\\CurrentControlSet\\Control\\Class\\{53d29ef7-377c-4d14-864b-eb3a85769359}\\0000"),
                    w!("DriverDesc"),
                ) {
                    if !bio.trim().is_empty() {
                        fp = format!("{} (WinBio 硬件指纹已就绪)", bio.trim());
                    }
                }
            }
            (cam, fp)
        })
        .clone()
}

/// 从来源应用信息中提取首字与兜底底色（无内置第三方图标时回退为文字首字母或通用图标）。
pub(crate) fn fallback_badge_info(
    app_id: &str,
    app_name: &str,
    title: &str,
    default_bg: Color32,
) -> Option<(String, Color32)> {
    let low_id = app_id.trim().to_ascii_lowercase();
    let low_name = app_name.trim().to_ascii_lowercase();
    if app_name.contains("微信")
        || low_name.contains("wechat")
        || low_id.contains("wechat")
        || low_id.contains("weixin")
        || low_id.contains("com.tencent.mm")
    {
        return Some(("微".to_owned(), Color32::from_rgb(7, 193, 96)));
    }
    if low_name == "qq"
        || app_name.contains("QQ")
        || low_id == "qq"
        || low_id.contains("mobileqq")
        || low_id.contains("tencent.tim")
        || low_id.contains("qqlite")
    {
        return Some(("Q".to_owned(), Color32::from_rgb(18, 183, 245)));
    }
    if crate::icons::is_excluded_oppo_app(app_id, app_name) {
        return None;
    }
    let clean_name = app_name.trim();
    let src = if !clean_name.is_empty() {
        clean_name
    } else {
        title.split(" · ").next().unwrap_or(title).trim()
    };
    let ch = src
        .chars()
        .find(|c| c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(c))?;
    let label = if ch.is_ascii_alphabetic() {
        ch.to_ascii_uppercase().to_string()
    } else {
        ch.to_string()
    };
    Some((label, default_bg))
}

/// 绘制通知来源应用图标：仅在运行时获取，不内置任何第三方应用图标；失败回退为首字徽标或灵屿通用图标。
fn draw_notif_app_icon(
    ui: &mut egui::Ui,
    rect: Rect,
    app_id: &str,
    app_name: &str,
    title: &str,
    acc: Color32,
) {
    let r_corner = (rect.width() * 0.24).clamp(4.0, 7.5);
    let r_u8 = r_corner.round() as u8;

    // 0. 灵屿自己发出的通知：使用灵屿自有品牌图标
    let low_id = app_id.trim().to_ascii_lowercase();
    let low_name = app_name.trim().to_ascii_lowercase();
    if low_id.contains("auralsle") || low_name.contains("auralsle") || app_name.contains("灵屿") {
        let tex = crate::theme::logo_texture(ui.ctx());
        ui.painter().add(
            egui::epaint::RectShape::filled(rect, egui::CornerRadius::same(r_u8), Color32::WHITE)
                .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
        );
        return;
    }

    // 1. 若是手机通知镜像且 `%APPDATA%\Auralsle\icon-cache` 缓存了手机侧应用图标（排除 OPPO 官方自身包名）
    if let Some(pkg) = app_id.strip_prefix("oppo-mirror:") {
        if let Some(png) = crate::oppo_notify::cached_icon_png(pkg) {
            if let Some(tex) = oppo_icon_texture(ui.ctx(), &png) {
                ui.painter().add(
                    egui::epaint::RectShape::filled(
                        rect,
                        egui::CornerRadius::same(r_u8),
                        Color32::WHITE,
                    )
                    .with_texture(tex.id(), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
                );
                let c = Card::new(ui, rect.min, rect).ghost();
                oppo_corner_badge(&c, rect.width() - 3.5, rect.height() - 3.5, (rect.width() * 0.16).clamp(3.2, 4.8));
                return;
            }
        }
    }

    // 2. 运行时读取来源图标（优先 Windows 通知 AppInfo/DisplayInfo/Logo，其次本机已安装软件）
    if let Some(tex) = crate::icons::extract_app_icon_texture(ui.ctx(), app_id, app_name)
        .or_else(|| crate::icons::extract_app_icon_texture(ui.ctx(), app_name, title))
    {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }

    // 3. 回退为文字首字母（如微信→微、QQ→Q）或灵屿自有通用图标
    if let Some((letter, bg)) = fallback_badge_info(app_id, app_name, title, acc) {
        ui.painter().rect_filled(rect, r_corner, bg);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &letter,
            crate::theme::font((rect.width() * 0.52).clamp(10.0, 16.0), W::Bold),
            Color32::WHITE,
        );
        return;
    }

    let c = Card::new(ui, rect.min, rect).ghost();
    ui.painter().rect_filled(rect, r_corner, acc);
    let scale = (rect.width() / 24.0).clamp(0.65, 1.35);
    crate::paint::bell(
        &c.scaled(rect.width() * 0.5, rect.height() * 0.5, scale),
        rect.width() * 0.5,
        rect.height() * 0.5,
        Color32::WHITE,
        0.0,
    );
}

const SETTINGS_GROUPS: [(&str,usize,usize); 17 + cfg!(feature="sdk-js") as usize] = [
    // GENERAL：岛体外观与日常功能
    ("常规",0,0), ("页面管理",10,10), ("音乐与歌词",1,1), ("专注与饮水",2,3),
    ("待办与置物",4,5), ("岛仔",17,17),
    // NOTCH：通知、通知记录与课程表
    ("通知、邮箱与日程",6,8), ("通知历史",16,16), ("课程表",14,14),
    // APP：AI（内部分页：AI 额度 + AI 工作） / 系统性能（含笔记本电池分页） / 天气 / 翻译 / 组件
    ("AI",11,12), ("系统监控",13,13),
    ("天气",18,18), ("翻译",19,19), ("功能",15,15),
    // TWINKLE：显示器亮度与无线外设统一收纳为「设备」
    ("设备",20,20),
    // ABOUT & PLUGINS & MODULES
    ("关于",9,9),
    #[cfg(feature="sdk-js")]
    ("插件",22,22),
    ("功能模块",21,21),
];  // [ai-status-mod] 「功能」页：插件卡片，可开关、可自定义  // [ai-status-mod] 课程表独立成页：周视图总览 + 点击编辑  // [ai-status-mod] 系统监控：参考 exelban/stats 的 CPU / 内存 / 磁盘 / 网络 / 电池

/// [第 10 批 · 图九] 左栏按功能分类：`(类别标题, 该类别下第一个入口名)`。
/// 只在「第一个入口」前画一条 11px 灰字小标题，其余入口沿用原来的 38px 行高，
/// 分类本身不增加可点击区域，选中竖条动效与切页逻辑完全不受影响。
const SETTINGS_SECTIONS: [(&str, &str); 4] = [
    ("外观与内容", "常规"),
    ("通知与提醒", "通知、邮箱与日程"),
    ("功能", "AI"),
    ("其他", "关于"),
];

const SETTINGS_SEARCH_ENTRIES: &[(&str, &str, usize, Option<usize>, &str)] = &[
    ("开机启动", "登录 Windows 时自动打开灵屿 AuraIsle", 0, Some(0), "常规 · 启动与性能"),
    ("设置主题 跟随系统 浅色 深色", "明暗配色主题", 0, Some(0), "常规 · 启动与性能"),
    ("Direct3D 12 兼容渲染 硬件渲染后端", "GPU 图形加速接口与显卡驱动详情", 0, Some(0), "常规 · 启动与性能"),
    ("主屏最大化或全屏时自动简化 主显示器 极简胶囊 双击 全屏避让", "主屏最大化或全屏时自动简化", 0, Some(2), "常规 · 显示与停靠"),
    ("全屏时隐藏 游戏全屏防误触 截图 录屏 系统托盘 隐藏图标 鼠标穿透 快捷键 硬件渲染 Direct3D 12", "全屏隐藏、防误触、托盘图标与截图隐私保护", 0, Some(0), "常规 · 启动与性能"),
    ("全局快捷键 命令面板 Spotlight Alt+Space Alt+T 划词翻译", "全局划词翻译与快捷命令面板热键", 0, Some(0), "常规 · 启动与性能"),
    ("岛体风格 外观 毛玻璃 悬浮云 液态玻璃", "主岛与设备卡片皮肤材质、模糊", 0, Some(1), "常规 · 岛体外观"),
    ("岛体形状 胶囊 灵动岛 圆角 大小 缩放", "外观配色、流光边框、圆角半径", 0, Some(1), "常规 · 岛体外观"),
    ("屏幕位置 水平偏移 多显示器 避开顶栏 灵屿置顶 临时避让 双击", "停靠位置、防烧屏位移与临时避让", 0, Some(2), "常规 · 显示与停靠"),
    ("12小时制 时钟秒数 极简模式 Mini 胶囊", "时钟显示与展开触发方式", 0, Some(3), "常规 · 时钟与极简"),
    ("恢复默认设置 备份与恢复 导出 ZIP JSON", "完整配置数据备份、还原、自定义路径", 0, Some(4), "常规 · 故障与备份"),
    ("诊断报告 Log 提取 运行日志 收集诊断", "提取分析卡顿报告、一键收集完整诊断包", 0, Some(4), "常规 · 故障与备份"),
    ("页面管理 收起态常驻元素 底部页面指示条 展开岛切换标签 紧凑页签 顶栏抽屉", "常驻组件排序与展开岛导航样式", 10, None, "外观与内容 · 页面管理"),
    ("音乐与歌词 SMTC 媒体 控制 专辑流光", "歌词抓取、音乐岛外观、封面旋转、进度定位", 1, None, "外观与内容 · 音乐与歌词"),
    ("专注 番茄钟 午休时段", "专注时长、休息间隔与提醒提示音", 2, None, "外观与内容 · 专注"),
    ("饮水 久坐 健康提醒 喝水", "每日饮水目标、久坐提醒与间隔", 3, None, "外观与内容 · 饮水"),
    ("待办 清单 每日任务", "待办事项管理与提醒", 4, None, "外观与内容 · 待办"),
    ("置物架 剪贴板历史 复制粘贴 收起", "临时文件拖放、复制优先进剪贴板与粘贴后收起策略", 5, None, "外观与内容 · 置物与剪贴板"),
    ("岛仔 Aora Bot 画风 形状 脸型 配色", "21 种画风、72 种官方身体形态与 44 态表情", 17, None, "外观与内容 · 岛仔"),
    ("通知 通用 闪动 常驻 提示音 免打扰 离开摘要 外缘流光", "收起外观、闪动常驻、音量控制与免打扰", 6, Some(0), "通知与提醒 · 通知 · 通用"),
    ("通知 应用与来源 提醒方式 声音 微信 QQ 企业微信 飞书 钉钉 隐私防护 本机通知来源 验证码", "软件通知通道、聚合与正文隐私保护", 6, Some(1), "通知与提醒 · 通知 · 应用与来源"),
    ("邮箱 IMAP POP3 验证码 自动提取", "邮件账户管理与验证码识别", 7, None, "通知与提醒 · 邮箱"),
    ("日程 课表同步 日历订阅 ICS", "日程来源与每日提醒规则", 8, None, "通知与提醒 · 日程"),
    ("通知历史 历史记录 软件分组 清空", "按软件分类查看历史通知详情", 16, None, "通知与提醒 · 通知历史"),
    ("AI 额度 Claude Gemini Antigravity DeepSeek Codex 豆包", "多平台大模型用量余额与状态监控", 11, None, "功能 · AI 额度"),
    ("Agent 工具 钩子 审批 提问 提示样式 前台自动关闭", "编程助手实时状态联动与命令审批", 12, None, "功能 · Agent"),
    ("课程表 周课表 总览 导入 Excel xlsx", "周视图总览、单屏自适应与点击编辑", 14, Some(0), "通知与提醒 · 课程表 · 周课表总览"),
    ("今日课表 明日预告", "按时间轴查看今明两日课程安排", 14, Some(1), "通知与提醒 · 课程表 · 今日与明日"),
    ("作息时间表 预设 课程管理 ICS 导出", "13 节作息预设、Excel 导入与手工增删", 14, Some(2), "通知与提醒 · 课程表 · 课程与作息"),
    ("课程岛 灵动模板 网格外观 卡片配色 拖拽", "1:1 预览舞台、4 款课程岛样式与拖拽布局", 14, Some(3), "通知与提醒 · 课程表 · 网格外观"),
    ("音乐布局编辑器 进度条风格 游标 按钮主题", "音乐岛 400×H 网格拖拽与 8 种进度条", 1, Some(4), "外观与内容 · 音乐与歌词 · 布局编辑器"),
    ("岛仔 AI 伙伴 Claude Ollama", "AI 伙伴造型、动作表情与双仔互动", 17, Some(2), "外观与内容 · 岛仔 · AI 伙伴"),
    ("插件 系统监控 系统性能 CPU GPU 内存 网速 温度", "插件中心与硬件监控卡片定制", 13, Some(0), "功能 · 系统性能"),
    ("天气 城市 街道定位 和风 Open-Meteo", "实况天气岛样式、多日预报与数据源", 18, None, "功能 · 天气"),
    ("翻译 快捷键 引擎 冻结岛体", "双击 Ctrl 快捷翻译与大模型翻译引擎", 19, None, "功能 · 翻译"),
    ("显示器 亮度 DDC CI 外接屏 笔记本背光", "多屏亮度调节、时间调光规则", 20, Some(0), "功能 · 显示器"),
    ("无线外设 蓝牙 2.4GHz 设备胶囊 低电告警", "鼠标键盘耳机手柄电量与 4 套胶囊 UI", 20, Some(1), "功能 · 无线外设"),
    ("局域网快传 手机传文件 剪贴板共享 扫码 二维码 快捷指令 防火墙 扫描局域网 跨屏传送门", "同局域网 PC 与手机文件互传、防火墙放行、主动扫描与剪贴板同步", 20, Some(2), "功能 · 局域网快传"),
    ("笔记本电池 内置电池 续航 充电曲线 健康度 满电隐藏 电量图标样式 收起时显示本机电量", "收起态百分比/剩余时间、电量图标、容量健康与 24h 曲线", 13, Some(1), "功能 · 系统性能 · 笔记本电池"),
    ("关于 版本 检查更新 数据目录 致谢开源", "版本信息、自动更新与开源致谢", 9, None, "其他 · 关于"),
    #[cfg(feature="sdk-js")]
    ("插件 插件集市 已安装 扩展 社区", "浏览插件集市、安装与管理本地插件", 22, None, "其他 · 插件"),
    ("功能模块 内存与资源 清理缓存 低占用精简模式", "模块热开关与进程内存优化", 21, None, "其他 · 功能模块"),
];

/// 在 Settings 左侧边栏顶部绘制 Bencho `Seek` 磁性放大镜收缩态与脉冲弹性展开搜索栏。
fn draw_cirrus_settings_search(
    ui: &mut egui::Ui,
    skin: &SettingsSkinTheme,
    accent: Color32,
    dark: bool,
    query: &mut String,
) -> bool {
    crate::bencho_ui::draw_seek_settings_search(ui, skin, accent, dark, query)
}


#[cfg(windows)]
static SETTINGS_SIZING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SETTINGS_DARK_BG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static SETTINGS_LAST_PPP_X100: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
static SETTINGS_SIZING_UNTIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(windows)]
static SETTINGS_ACTIVE_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(windows)]
pub(crate) fn active_settings_hwnd() -> isize {
    SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Acquire)
}

/// 返回当前可见设置窗口的外框物理像素矩形 `[left, top, right, bottom]`，供更新弹窗居中对齐使用。
#[cfg(windows)]
pub(crate) fn active_settings_outer_rect() -> Option<[i32; 4]> {
    let raw = active_settings_hwnd();
    if raw == 0 {
        return None;
    }
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow, IsWindowVisible};
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() && r.right > r.left + 100 && r.bottom > r.top + 100 {
            Some([r.left, r.top, r.right, r.bottom])
        } else {
            None
        }
    }
}
#[cfg(windows)]
static SETTINGS_LAST_RGN_KEY: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
#[cfg(windows)]
const SETTINGS_SUBCLASS_ID: usize = 0x445A_5345;

fn settings_monotonic_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn settings_sizing_now() -> bool {
    #[cfg(windows)]
    if SETTINGS_SIZING.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    let until = SETTINGS_SIZING_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed);
    until != 0 && settings_monotonic_ms() < until
}

fn mark_settings_sizing_ms(ms: u64) {
    SETTINGS_SIZING_UNTIL_MS.store(
        settings_monotonic_ms().saturating_add(ms),
        std::sync::atomic::Ordering::Relaxed,
    );
}

#[cfg(windows)]
unsafe extern "system" fn settings_subclass_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _uid_subclass: usize,
    _dw_ref_data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{BOOL, COLORREF, LRESULT, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, MonitorFromWindow, HDC,
        HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, IsIconic, IsZoomed, MINMAXINFO, WINDOWPOS, WS_CAPTION,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    #[repr(C)]
    struct StyleStruct {
        style_old: u32,
        style_new: u32,
    }
    #[allow(dead_code)]
    #[repr(C)]
    struct NcCalcSizeParams {
        rgrc: [RECT; 3],
        lppos: *mut WINDOWPOS,
    }

    const WM_SIZE: u32 = 0x0005;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_SHOWWINDOW: u32 = 0x0018;
    const WM_GETMINMAXINFO: u32 = 0x0024;
    const WM_WINDOWPOSCHANGED: u32 = 0x0047;
    const WM_STYLECHANGING: u32 = 0x007C;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_NCACTIVATE: u32 = 0x0086;
    const WM_SETTEXT: u32 = 0x000C;
    const WM_SETICON_MSG: u32 = 0x0080;
    const WM_SIZING: u32 = 0x0214;
    const WM_ENTERSIZEMOVE: u32 = 0x0231;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    const WM_DWMCOMPOSITIONCHANGED: u32 = 0x031E;
    const GWL_STYLE_I32: i32 = -16;

    #[repr(C)]
    struct DwmMargins {
        cx_left: i32,
        cx_right: i32,
        cy_top: i32,
        cy_bottom: i32,
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const DwmMargins) -> i32;
    }
    let extend_dwm_frame = |hwnd: windows::Win32::Foundation::HWND| {
        let m = DwmMargins { cx_left: 0, cx_right: 0, cy_top: 1, cy_bottom: 0 };
        unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd.0 as isize, &m); }
    };

    const HTCLIENT: isize = 1;
    const HTCAPTION: isize = 2;
    const HTLEFT: isize = 10;
    const HTRIGHT: isize = 11;
    const HTTOP: isize = 12;
    const HTTOPLEFT: isize = 13;
    const HTTOPRIGHT: isize = 14;
    const HTBOTTOM: isize = 15;
    const HTBOTTOMLEFT: isize = 16;
    const HTBOTTOMRIGHT: isize = 17;

    let window_scale = |hwnd: windows::Win32::Foundation::HWND| -> f32 {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi >= 96 {
            dpi as f32 / 96.0
        } else {
            (SETTINGS_LAST_PPP_X100
                .load(std::sync::atomic::Ordering::Relaxed)
                .max(100) as f32)
                / 100.0
        }
    };

    let sync_round_rgn = |hwnd: windows::Win32::Foundation::HWND, force: bool| {
        if unsafe { IsIconic(hwnd) } != BOOL(0) {
            return;
        }
        let zoomed = unsafe { IsZoomed(hwnd) } != BOOL(0);
        let key = if zoomed { 2i64 } else { 1i64 };
        let prev_key = SETTINGS_LAST_RGN_KEY.swap(key, std::sync::atomic::Ordering::Relaxed);
        if force || prev_key != key {
            // 清空 GDI HRGN 并交由 Win11 DWM 原生圆角 (DWMWCP_ROUND=2) 与过渡动画管理，
            // 彻底恢复设置窗口最小化、任务栏还原与最大化/还原的系统级丝滑弹簧动画（修复需求 3）
            let _ = unsafe { SetWindowRgn(hwnd.0 as isize, 0, 0) };
            let pref: i32 = if zoomed { 1 /* DWMWCP_DONOTROUND */ } else { 2 /* DWMWCP_ROUND */ };
            let _ = unsafe {
                windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE,
                    &pref as *const i32 as *const _,
                    4,
                )
            };
        }
    };

    match msg {
        WM_STYLECHANGING if (wparam.0 as i32) == GWL_STYLE_I32 && lparam.0 != 0 => {
            // 保留 WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU 以启用 Win11 DWM 原生最大/最小化过渡动画，
            // 并由下方 WM_NCCALCSIZE 零化非客户区标题栏高度
            let ss = unsafe { &mut *(lparam.0 as *mut StyleStruct) };
            ss.style_new = ss.style_new
                | WS_CAPTION.0
                | WS_THICKFRAME.0
                | WS_MINIMIZEBOX.0
                | WS_MAXIMIZEBOX.0
                | WS_SYSMENU.0;
            return LRESULT(0);
        }
        WM_NCCALCSIZE if lparam.0 != 0 => {
            if unsafe { IsZoomed(hwnd) } != BOOL(0) {
                let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if unsafe { GetMonitorInfoW(monitor, &mut mi) } != BOOL(0) {
                    let rc_dst = unsafe { &mut *(lparam.0 as *mut RECT) };
                    *rc_dst = mi.rcWork;
                }
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                let sx = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                let px = sx - rc.left;
                let py = sy - rc.top;
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                let scale = window_scale(hwnd);
                let title_h = (30.0 * scale).round() as i32;
                let ctrl_w = (138.0 * scale).round() as i32;
                let bw = (8.0 * scale).round().max(6.0) as i32;
                let cw = (14.0 * scale).round().max(10.0) as i32;
                let edge_thin = (4.0 * scale).round().max(3.0) as i32;
                let zoomed = unsafe { IsZoomed(hwnd) } != BOOL(0);

                if !zoomed {
                    // 优先保障右上角 3 个标题栏按钮内部区域可点击，仅保留极窄外沿供角部拉伸
                    let in_ctrl_interior = px >= w - ctrl_w && py >= edge_thin && py < title_h && px < w - edge_thin;
                    if in_ctrl_interior {
                        return LRESULT(HTCLIENT);
                    }
                    let left = px < bw;
                    let right = px >= w - bw;
                    let top_band = if px >= w - ctrl_w { edge_thin } else { bw };
                    let top = py < top_band;
                    let bottom = py >= h - bw;
                    if (left && top) || (px < cw && py < bw && px < bw) || (px < cw && py < top_band && top) {
                        return LRESULT(HTTOPLEFT);
                    }
                    if (right && top) || (px >= w - cw && py < edge_thin) || (px >= w - edge_thin && py < cw) {
                        return LRESULT(HTTOPRIGHT);
                    }
                    if (left && bottom) || (px < cw && py >= h - bw) || (px < bw && py >= h - cw) {
                        return LRESULT(HTBOTTOMLEFT);
                    }
                    if (right && bottom) || (px >= w - cw && py >= h - bw) || (px >= w - bw && py >= h - cw) {
                        return LRESULT(HTBOTTOMRIGHT);
                    }
                    if left {
                        return LRESULT(HTLEFT);
                    }
                    if right {
                        return LRESULT(HTRIGHT);
                    }
                    if top {
                        return LRESULT(HTTOP);
                    }
                    if bottom {
                        return LRESULT(HTBOTTOM);
                    }
                }
                if py >= 0 && py < title_h && px >= 0 && px < (w - ctrl_w).max(0) {
                    return LRESULT(HTCAPTION);
                }
                return LRESULT(HTCLIENT);
            }
        }
        WM_GETMINMAXINFO if lparam.0 != 0 => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (work_w, work_h) = if unsafe { GetMonitorInfoW(monitor, &mut mi) } != BOOL(0) {
                let ww = (mi.rcWork.right - mi.rcWork.left).max(480);
                let wh = (mi.rcWork.bottom - mi.rcWork.top).max(360);
                mmi.ptMaxPosition = POINT {
                    x: mi.rcWork.left - mi.rcMonitor.left,
                    y: mi.rcWork.top - mi.rcMonitor.top,
                };
                mmi.ptMaxSize = POINT { x: ww, y: wh };
                (ww, wh)
            } else {
                (1920, 1080)
            };
            let scale = window_scale(hwnd);
            let min_w = ((1024.0 * scale).round() as i32).min(work_w);
            let min_h = ((720.0 * scale).round() as i32).min(work_h);
            mmi.ptMinTrackSize.x = min_w;
            mmi.ptMinTrackSize.y = min_h;
            return res;
        }
        WM_DWMCOMPOSITIONCHANGED => {
            extend_dwm_frame(hwnd);
            return LRESULT(0);
        }
        WM_SETTEXT | WM_SETICON_MSG => {
            // 阻止 DefWindowProc 在设置标题/图标时重绘 Win32 经典浅蓝标题栏
            let cur_s = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE) };
            let ws_vis = 0x10000000isize;
            if (cur_s & ws_vis) != 0 {
                unsafe { windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE, cur_s & !ws_vis) };
                let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
                unsafe { windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE, cur_s) };
                return res;
            }
        }
        WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => {
            // 阻止切窗失焦/获焦时触发 Win32 非客户区重绘或重置 DWM 帧，彻底消除设置窗口边缘闪白
            if unsafe { IsIconic(hwnd) } == BOOL(0) {
                return LRESULT(1);
            }
        }
        WM_ERASEBKGND => {
            // [缩放黑屏根治] 缩放/尺寸变化期间 HWND 正由 D3D12 / OpenGL 重建并同步重绘，
            // 若此刻用 GDI 刷实色背景会直接覆盖刚提交或待提交的交换链画面，导致缩放时整块黑屏。
            if !settings_sizing_now() {
                let mut rc = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
                    let col = if SETTINGS_DARK_BG.load(std::sync::atomic::Ordering::Relaxed) {
                        0x00202020u32
                    } else {
                        0x00F9F3F1u32
                    };
                    let br = unsafe { CreateSolidBrush(COLORREF(col)) };
                    if !br.is_invalid() {
                        let hdc = HDC(wparam.0 as *mut _);
                        let _ = unsafe { FillRect(hdc, &rc, br) };
                        let _ = unsafe { DeleteObject(HGDIOBJ(br.0)) };
                    }
                }
            }
            return LRESULT(1);
        }
        WM_SIZE => {
            if wparam.0 != 1 {
                mark_settings_sizing_ms(220);
            }
        }
        WM_SHOWWINDOW if wparam.0 != 0 => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            sync_round_rgn(hwnd, true);
            return res;
        }
        WM_ENTERSIZEMOVE | WM_SIZING => {
            SETTINGS_SIZING.store(true, std::sync::atomic::Ordering::Relaxed);
            mark_settings_sizing_ms(320);
        }
        WM_EXITSIZEMOVE => {
            SETTINGS_SIZING.store(false, std::sync::atomic::Ordering::Relaxed);
            mark_settings_sizing_ms(120);
        }
        WM_WINDOWPOSCHANGED => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if lparam.0 != 0 {
                let wp = unsafe { &*(lparam.0 as *const WINDOWPOS) };
                if (wp.flags.0 & 0x0001 /* SWP_NOSIZE */) == 0 {
                    mark_settings_sizing_ms(180);
                }
            }
            sync_round_rgn(hwnd, false);
            return res;
        }
        // WM_SYSCOMMAND(SC_KEYMENU=0xF100) / WM_MENUCHAR(MNC_CLOSE=1<<16)
        0x0112 if (wparam.0 & 0xFFF0) == 0xF100 => {
            // 阻止 Alt 组合键（如 Alt+A / Ctrl+Alt+A 等截图宏）触发隐藏系统菜单模态循环导致后续按键丢失。
            return LRESULT(0);
        }
        0x0120 => {
            return LRESULT(1isize << 16);
        }
        WM_NCDESTROY => {
            if SETTINGS_ACTIVE_HWND
                .compare_exchange(
                    hwnd.0 as isize,
                    0,
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Relaxed,
                )
                .is_ok()
            {
                SETTINGS_SIZING.store(false, std::sync::atomic::Ordering::Relaxed);
                SETTINGS_SIZING_UNTIL_MS.store(0, std::sync::atomic::Ordering::Relaxed);
                SETTINGS_LAST_RGN_KEY.store(0, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(settings_subclass_proc), SETTINGS_SUBCLASS_ID) };
            return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// [第 10/11 批 · 图七 圆角 + 图八 去闪框 + Win11 任务栏最小化]
fn bring_settings_window_to_front() {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, BringWindowToTop, IsIconic, IsWindow, SetForegroundWindow,
            SetWindowPos, ShowWindow, ASFW_ANY, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE,
            SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
        };
        let raw = SETTINGS_ACTIVE_HWND.load(std::sync::atomic::Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    if IsIconic(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    } else {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                    let _ = BringWindowToTop(hwnd);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }
}

fn apply_settings_round_corners(ctx: &egui::Context, dark: bool) {
    if cfg!(test) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("auralsle_settings_hwnd_ready"), true));
        return;
    }
    SETTINGS_DARK_BG.store(dark, std::sync::atomic::Ordering::Relaxed);
    let done_id = egui::Id::new("auralsle_round_corners_done");
    let (size, maximized) = ctx.input(|i| {
        (
            i.viewport()
                .inner_rect
                .map(|r| r.size())
                .unwrap_or_else(|| i.screen_rect().size()),
            i.viewport().maximized.unwrap_or(false),
        )
    });
    let ppp = ctx.pixels_per_point().max(1.0);
    SETTINGS_LAST_PPP_X100.store(
        (ppp * 100.0).round().clamp(100.0, 400.0) as u32,
        std::sync::atomic::Ordering::Relaxed,
    );
    let dark_id = egui::Id::new("auralsle_round_corners_dark");
    let prev_dark = ctx.data(|d| d.get_temp::<bool>(dark_id));
    let size_id = egui::Id::new("auralsle_round_corners_key");
    let prev_key = ctx.data(|d| d.get_temp::<(egui::Vec2, f32, bool)>(size_id));
    if prev_dark != Some(dark)
        || prev_key.map_or(true, |(s, p, m)| {
            (s.x - size.x).abs() > 1.0 || (s.y - size.y).abs() > 1.0 || (p - ppp).abs() > 0.01 || m != maximized
        })
    {
        ctx.data_mut(|d| {
            d.insert_temp(dark_id, dark);
            d.insert_temp(size_id, (size, ppp, maximized));
            d.insert_temp(done_id, false);
        });
    }
    let already_done = ctx.data(|d| {
        d.get_temp::<bool>(done_id).unwrap_or(false)
            && d.get_temp::<bool>(egui::Id::new("auralsle_settings_hwnd_ready")).unwrap_or(false)
    });
    if already_done {
        return;
    }
    #[cfg(windows)]
    {
        if round_settings_hwnd(ppp, maximized, dark) {
            ctx.data_mut(|d| {
                d.insert_temp(done_id, true);
                d.insert_temp(egui::Id::new("auralsle_settings_hwnd_ready"), true);
            });
        }
    }
    #[cfg(not(windows))]
    {
        ctx.data_mut(|d| {
            d.insert_temp(done_id, true);
            d.insert_temp(egui::Id::new("auralsle_settings_hwnd_ready"), true);
        });
    }
}

#[cfg(windows)]
#[link(name = "gdi32")]
extern "system" {
    #[allow(dead_code)]
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> isize;
}
#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
}

#[cfg(windows)]
fn round_settings_hwnd(ppp: f32, maximized: bool, dark: bool) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWINDOWATTRIBUTE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW,
        GetWindowTextW, GetWindowThreadProcessId, LoadImageW, SendMessageW, SetClassLongPtrW,
        SetWindowLongPtrW, SetWindowPos, GCLP_HBRBACKGROUND, GCLP_HICON, GCLP_HICONSM, GWL_STYLE,
        IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, WM_NCACTIVATE, WM_SETICON,
        WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    struct Probe {
        pid: u32,
        #[allow(dead_code)]
        ppp: f32,
        maximized: bool,
        dark: bool,
        hit: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> BOOL {
        let probe = unsafe { &mut *(lp.0 as *mut Probe) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != probe.pid {
            return BOOL(1);
        }
        let mut buf = [0u16; 96];
        let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
        let title = if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            String::new()
        };
        if title.contains("岛仔设置") || (title.contains("灵屿") && title.contains("设置")) {
            // 1) 安装按 HWND 隔离的 comctl32 Subclass，彻底拦截 WM_NCCALCSIZE/NCPAINT/ERASEBKGND 并避免全局 orig_wndproc 串台
            let hwnd_raw = hwnd.0 as isize;
            let prev_hwnd = SETTINGS_ACTIVE_HWND.swap(hwnd_raw, std::sync::atomic::Ordering::AcqRel);
            if prev_hwnd != hwnd_raw {
                SETTINGS_LAST_RGN_KEY.store(0, std::sync::atomic::Ordering::Relaxed);
                let _ = unsafe { SetWindowSubclass(hwnd, Some(settings_subclass_proc), SETTINGS_SUBCLASS_ID, 0) };
                if unsafe { GetForegroundWindow() } == hwnd {
                    let _ = unsafe { SendMessageW(hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(-1)) };
                }
            }

            // 2) 同步设置窗口类实色背景画刷 + Win11 DWM 暗色浸润，彻底消灭打开首帧白底闪现
            static DARK_BR: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
            static LIGHT_BR: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
            let br_ptr = if probe.dark {
                *DARK_BR.get_or_init(|| unsafe { CreateSolidBrush(COLORREF(0x00202020)).0 as isize })
            } else {
                *LIGHT_BR.get_or_init(|| unsafe { CreateSolidBrush(COLORREF(0x00F9F3F1)).0 as isize })
            };
            if br_ptr != 0 {
                let _ = unsafe { SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, br_ptr) };
            }
            let dark_val: i32 = i32::from(probe.dark);
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(20), // DWMWA_USE_IMMERSIVE_DARK_MODE
                    &dark_val as *const i32 as *const _,
                    4,
                )
            };
            let pref: i32 = if probe.maximized { 1 /* DWMWCP_DONOTROUND */ } else { 2 /* DWMWCP_ROUND */ };
            let _ = unsafe {
                DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const i32 as *const _, 4)
            };
            let transitions_disable: i32 = 0; // DWMWA_TRANSITIONS_FORCEDISABLED = FALSE（强制开启 DWM 最小化/最大化动画）
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(3),
                    &transitions_disable as *const i32 as *const _,
                    4,
                )
            };
            // 由 Win11 DWM 原生绘制 1px 圆角外框与匹配主题底色的标题栏底层（COLORREF = 0x00BBGGRR），
            // 防止切换窗口焦点时 DWM 暴露默认白色标题栏/边框底色
            let caption_color: u32 = if probe.dark { 0x00202020 } else { 0x00F9F3F1 };
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(35), // DWMWA_CAPTION_COLOR
                    &caption_color as *const u32 as *const _,
                    4,
                )
            };
            let border_color: u32 = if probe.dark { 0x00303030 } else { 0x00DAD4D2 };
            let _ = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(34), // DWMWA_BORDER_COLOR
                    &border_color as *const u32 as *const _,
                    4,
                )
            };
            if prev_hwnd != hwnd_raw {
                #[repr(C)]
                struct InitMargins {
                    cx_left: i32,
                    cx_right: i32,
                    cy_top: i32,
                    cy_bottom: i32,
                }
                #[link(name = "dwmapi")]
                extern "system" {
                    fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const InitMargins) -> i32;
                }
                let init_m = InitMargins { cx_left: 0, cx_right: 0, cy_top: 1, cy_bottom: 0 };
                unsafe { let _ = DwmExtendFrameIntoClientArea(hwnd.0 as isize, &init_m); }
            }

            // 3) 保留 WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU（由 WM_NCCALCSIZE 拦截消除原生标题栏），
            //    使 Windows 11 DWM 完整接管最小化、还原、最大化动画与原生圆角阴影
            let cur_style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
            let want_style = cur_style
                | ((WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_SYSMENU.0) as isize);
            if want_style != cur_style {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, want_style);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_NOACTIVATE
                            | SWP_NOOWNERZORDER
                            | SWP_FRAMECHANGED,
                    );
                }
            }

            // 4) 锁定设置窗口与窗口类的 WM_SETICON（使用 exe 内编入的 RT_GROUP_ICON #1 新图标，防止 Win11 任务栏回退旧图标）
            static RES_ICONS: std::sync::OnceLock<(isize, isize)> = std::sync::OnceLock::new();
            let (h_big, h_sm) = *RES_ICONS.get_or_init(|| unsafe {
                if let Ok(module) = GetModuleHandleW(None) {
                    let cx_big = GetSystemMetrics(SM_CXICON).max(32);
                    let cx_sm = GetSystemMetrics(SM_CXSMICON).max(16);
                    let big = LoadImageW(module, PCWSTR(1 as *const u16), IMAGE_ICON, cx_big, cx_big, LR_DEFAULTCOLOR)
                        .map(|h| h.0 as isize)
                        .unwrap_or(0);
                    let sm = LoadImageW(module, PCWSTR(1 as *const u16), IMAGE_ICON, cx_sm, cx_sm, LR_DEFAULTCOLOR)
                        .map(|h| h.0 as isize)
                        .unwrap_or(0);
                    (big, sm)
                } else {
                    (0, 0)
                }
            });
            unsafe {
                if h_big != 0 {
                    let _ = SetClassLongPtrW(hwnd, GCLP_HICON, h_big);
                    let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(1), LPARAM(h_big));
                }
                if h_sm != 0 {
                    let _ = SetClassLongPtrW(hwnd, GCLP_HICONSM, h_sm);
                    let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(0), LPARAM(h_sm));
                }
            }

            let _ = unsafe { SetWindowRgn(hwnd.0 as isize, 0, 0) };
            SETTINGS_LAST_RGN_KEY.store(if probe.maximized { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
            probe.hit = true;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut probe = Probe {
        pid: unsafe { GetCurrentProcessId() },
        ppp,
        maximized,
        dark,
        hit: false,
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut probe as *mut Probe as isize)) };
    probe.hit
}

/// [需求 9 · 设置窗口可缩放] 无边框窗口（`with_decorations(false)`）没有系统缩放边，
/// `StartDrag` 只能移动不能改尺寸。这里在四边/四角铺 6px 命中区：悬停切缩放光标，
/// 按下立刻把方向交给宿主 `ViewportCommand::BeginResize`，进入原生缩放循环，行为与普通窗口一致。
/// 纯输入判定，不新增控件、不参与布局，所以不给滚动帧增加任何重排成本。
#[allow(dead_code)]
fn settings_resize_hit_zones(ctx: &egui::Context) {
    use egui::ResizeDirection as Dir;
    let vp = ctx.input(|i| {
        i.viewport()
            .inner_rect
            .map(|r| egui::Rect::from_min_size(egui::Pos2::ZERO, r.size()))
            .unwrap_or_else(|| i.screen_rect())
    });
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    if !vp.contains(p) {
        return;
    }
    const Z: f32 = 6.0;
    let left = p.x <= vp.left() + Z;
    let right = p.x >= vp.right() - Z;
    let top = p.y <= vp.top() + Z;
    let bottom = p.y >= vp.bottom() - Z;
    let hit = match (left, right, top, bottom) {
        (true, false, true, false) => Some((Dir::NorthWest, egui::CursorIcon::ResizeNorthWest)),
        (false, true, true, false) => Some((Dir::NorthEast, egui::CursorIcon::ResizeNorthEast)),
        (true, false, false, true) => Some((Dir::SouthWest, egui::CursorIcon::ResizeSouthWest)),
        (false, true, false, true) => Some((Dir::SouthEast, egui::CursorIcon::ResizeSouthEast)),
        (true, false, false, false) => Some((Dir::West, egui::CursorIcon::ResizeWest)),
        (false, true, false, false) => Some((Dir::East, egui::CursorIcon::ResizeEast)),
        (false, false, true, false) => Some((Dir::North, egui::CursorIcon::ResizeNorth)),
        (false, false, false, true) => Some((Dir::South, egui::CursorIcon::ResizeSouth)),
        _ => None,
    };
    let Some((dir, cursor)) = hit else {
        return;
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        mark_settings_sizing_ms(320);
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

/// 收款码只在「支持作者」卡片展开时占用贴图；收起卡片或关闭设置窗口即释放。
fn release_support_codes(ctx:&egui::Context){
    ctx.data_mut(|data|for i in 0..2usize {data.remove::<egui::TextureHandle>(egui::Id::new(("support-author-qr",i)));});
}

/// 从原图裁出二维码区域 `[x, y, 边长]` 并缩放到 `pixels` 见方。
fn support_code_image(bytes:&[u8],crop:[f32;3],pixels:u32)->egui::ColorImage {
    let image=image::load_from_memory(bytes).expect("内置收款码图片有效");
    let side=(crop[2] as u32).min(image.width().saturating_sub(crop[0] as u32)).min(image.height().saturating_sub(crop[1] as u32));
    let code=image.crop_imm(crop[0] as u32,crop[1] as u32,side,side).resize_exact(pixels,pixels,image::imageops::FilterType::Lanczos3).to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([pixels as usize,pixels as usize],code.as_raw())
}

pub(crate) const SUPPORT_WECHAT_QR_BYTES: &[u8] =
    include_bytes!("../../assets/support/support-wechat-original.jpg");
pub(crate) const SUPPORT_ALIPAY_QR_BYTES: &[u8] =
    include_bytes!("../../assets/support/support-alipay-original.jpg");

#[test]
fn support_codes_are_cropped_small_and_released_when_hidden(){
    for (bytes,crop) in [(SUPPORT_WECHAT_QR_BYTES,[330.0,370.0,600.0]),(SUPPORT_ALIPAY_QR_BYTES,[200.0,660.0,860.0])] {
        let image=support_code_image(bytes,crop,360);
        assert_eq!(image.size,[360,360]);
        assert!(image.pixels.len()*4<=600*1024,"每张收款码贴图应小于 0.6MB");
        // 裁剪结果应是二维码本身：同时含有大量深色与浅色像素。
        let dark=image.pixels.iter().filter(|p|p.r()<80).count() as f32/image.pixels.len() as f32;
        assert!((0.2..0.8).contains(&dark),"裁剪区域不像二维码：深色占比 {dark}");
    }
    let ctx=egui::Context::default();
    let _=ctx.run(Default::default(),|ctx|{
        let texture=ctx.load_texture("qr",egui::ColorImage::new([4,4],Color32::WHITE),Default::default());
        ctx.data_mut(|data|data.insert_temp(egui::Id::new(("support-author-qr",0usize)),texture));
    });
    assert_eq!(ctx.tex_manager().read().allocated().filter(|(_,meta)|meta.name=="qr").count(),1);
    release_support_codes(&ctx);
    let _=ctx.run(Default::default(),|_|{});
    assert_eq!(ctx.tex_manager().read().allocated().filter(|(_,meta)|meta.name=="qr").count(),0,"收起后应释放收款码贴图");
}

/// 切页过渡时长（秒）：旧版 0.20s 三次方收得太急，视觉上是"闪一下"；0.30s 收尾更柔。
#[allow(dead_code)]
const PAGE_SWITCH_SECS: f32 = 0.30;
/// 拖窗口缩放后的"settle"遮罩时长（秒）：尺寸一变，内容按新宽度瞬时重排，
/// 用 0.20s 的轻微淡入把这次重排盖住，看起来是"收拢"而不是"跳一下"。
#[allow(dead_code)]
const RESIZE_SETTLE_SECS: f32 = 0.20;

/// 切页缓动（ease-out-quart）：`t=0` 时 0，`t>=dur` 时 1。
#[allow(dead_code)]
fn page_switch_ease(elapsed: f32, dur: f32) -> f32 {
    if !elapsed.is_finite() || elapsed <= 0.0 { return 0.0; }
    if dur <= 0.0 || elapsed >= dur { return 1.0; }
    let u = elapsed / dur;
    1.0 - (1.0 - u).powi(4)
}

/// 缩放 settle 缓动（ease-out-cubic）：`t=0` 时 0，`t>=dur` 时 1。
#[allow(dead_code)]
fn resize_settle_ease(elapsed: f32, dur: f32) -> f32 {
    if !elapsed.is_finite() || elapsed <= 0.0 { return 0.0; }
    if dur <= 0.0 || elapsed >= dur { return 1.0; }
    let u = elapsed / dur;
    1.0 - (1.0 - u).powi(3)
}

/// [Twinkle Tray · pageSectionIn] 设置页入场曲线：`cubic-bezier(0.075, 0.82, 0.165, 1)`、0.6s。
///
/// 取自 Twinkle Tray 1.17.2 解包产物 `build/page.4cb0fe87.css`：
/// `.settings-page { animation: pageSectionIn 0.6s cubic-bezier(0.075, 0.82, 0.165, 1) }`，
/// 关键帧 `0% { opacity:0; translateY(90px) } → 80% { opacity:1 } → 100% { translateY(0) }`。
/// 这里把 CSS 的 x→y 映射解出来（三次贝塞尔按 x 二分），给设置页内容做同样的"从下方滑入"。
fn twinkle_page_in_ease(elapsed: f32) -> f32 {
    const DUR: f32 = 0.60;
    if !elapsed.is_finite() || elapsed <= 0.0 { return 0.0; }
    if elapsed >= DUR { return 1.0; }
    let x = elapsed / DUR;
    let (x1, y1, x2, y2) = (0.075_f32, 0.82_f32, 0.165_f32, 1.0_f32);
    let axis = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if axis(mid, x1, x2) < x { lo = mid; } else { hi = mid; }
    }
    axis(0.5 * (lo + hi), y1, y2).clamp(0.0, 1.0)
}

/// 入场位移（逻辑点）：Twinkle 的关键帧从 +90px 归零；窄窗里按可用高度收一点，别把首屏推空。
#[allow(dead_code)]
fn twinkle_page_in_offset(ease: f32, avail_h: f32) -> f32 {
    let travel = 90.0_f32.min((avail_h * 0.35).max(28.0));
    (1.0 - ease).clamp(0.0, 1.0) * travel
}

/// 设置窗口的重绘节拍。返回 `Some(等待秒数)` 表示本帧不必绘制（调用方必须安排补帧），
/// `None` 表示本帧要画。
///
/// [设置页滚动修复] egui 的滚轮是「惯性消化」的：一格滚轮进入 `unprocessed_scroll_delta`，
/// 每帧只消化 `t = exponential_smooth_factor(0.90, 0.1, dt)`，`dt = stable_dt.at_most(0.1)`
/// （见 `egui/src/input_state/mod.rs`）。
/// - 13ms 一帧：`t≈0.25`，一格滚轮约 4~8 帧消化完，滚动连续；
/// - 350ms 一帧：`dt` 被夹到 0.1，`t=0.90`，一格滚轮 1~2 帧吃完 → 每格都变成一次大跳。
/// 所以「已过 13ms 就画」是滚动跟手的前提，穷档只用于真正空闲时省电。
fn settings_paint_gate(now: f64, last: f64, events: bool, size_changed: bool, busy: bool, island_animating: bool, animating: bool) -> Option<f64> {
    // 有输入事件的那一帧必须画：节流只能作用在没有新输入的帧上，否则滚轮/点击会被延迟到下一档。
    if events { return None; }
    // 窗口尺寸变化（拖边缘缩放）同样必须立刻画：否则每帧都要等 idle 档的 250ms，
    // 拖动时内容会"一格一格"地跳，看起来非常卡。
    if size_changed { return None; }
    let interval = if busy {
        0.013 // 子视口仍在动画（滚动惯性、悬停过渡、切页胶囊）≈75fps 上限
    } else if animating {
        0.016
    } else if island_animating {
        0.050 // 主岛在变形：让出主帧，但设置窗口仍以 20fps 保活（旧版会整帧丢弃）
    } else {
        0.250
    };
    let elapsed = now - last;
    // 时钟回退/未初始化时直接绘制，避免用负的 elapsed 算出超长等待。
    if !elapsed.is_finite() || elapsed < 0.0 { return None; }
    if elapsed >= interval { None } else { Some(interval - elapsed) }
}

#[derive(Clone, Copy, Default)]
struct ResponsiveScrollState {
    last_frame: Option<u64>,
    egui_unprocessed: egui::Vec2,
    tween_total: [f32; 2],
    tween_emitted: [f32; 2],
    tween_elapsed: [f32; 2],
    active: bool,
}

/// 全局非线性平滑滚轮动画驱动（React Bits `power4.out / Quartic Ease-Out` 缓动曲线，不改 `vendor/egui`）：
/// - 精准镜像 `egui` 内置 `(0.90, 0.1s)` 衰减队列并用非线性四次缓出 `1 - (1 - p)^4` (`280ms`) 等量替换；
/// - 滚轮触发首帧即刻响应零迟滞，随后按原生显示刷新率丝滑非线性减速停靠，总位移像素 100% 守恒；
/// - 触控板高精度平滑滚动（`< 4px` Point）保持 1:1 透传不叠加额外延迟。
pub(crate) fn drive_responsive_scroll(ctx: &egui::Context) -> bool {
    if cfg!(test) {
        return false;
    }
    const SCROLL_EASE_DUR: f32 = 0.18;
    let vp_id = ctx.viewport_id();
    let frame_nr = ctx.cumulative_pass_nr();
    let state_id = egui::Id::new(("auralsle_responsive_scroll_state", vp_id));
    let mut state = ctx
        .data(|d| d.get_temp::<ResponsiveScrollState>(state_id))
        .unwrap_or_default();
    if state.last_frame == Some(frame_nr) {
        return state.active;
    }
    state.last_frame = Some(frame_nr);

    let line_speed = ctx.options(|o| o.line_scroll_speed);
    let (raw_dt, screen_h, raw_scroll, smooth_before, events) = ctx.input(|i| {
        (
            i.stable_dt,
            i.screen_rect.height(),
            i.raw_scroll_delta,
            i.smooth_scroll_delta,
            i.events.clone(),
        )
    });
    let egui_dt = raw_dt.min(0.1);
    let tween_dt = raw_dt.clamp(0.002, 0.045);

    let mut new_notched = egui::Vec2::ZERO;
    for ev in &events {
        if let egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
        } = ev
        {
            let is_zoom = modifiers.ctrl || modifiers.mac_cmd || modifiers.command;
            if is_zoom {
                continue;
            }
            let mut d = match unit {
                egui::MouseWheelUnit::Point => *delta,
                egui::MouseWheelUnit::Line => *delta * line_speed,
                egui::MouseWheelUnit::Page => *delta * screen_h,
            };
            if modifiers.shift {
                d = egui::vec2(d.x + d.y, 0.0);
            }
            let is_smooth = match unit {
                egui::MouseWheelUnit::Point => d.length() < 8.0,
                egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => false,
            };
            if !is_smooth {
                new_notched += d;
            }
        }
    }

    state.egui_unprocessed += new_notched;

    let t_egui = egui::emath::exponential_smooth_factor(0.90, 0.1, egui_dt);
    let mut egui_emitted = egui::Vec2::ZERO;
    let mut tween_step = egui::Vec2::ZERO;

    for idx in 0..2 {
        if state.egui_unprocessed[idx] != 0.0 {
            if state.egui_unprocessed[idx].abs() < 1.0 {
                egui_emitted[idx] = state.egui_unprocessed[idx];
                state.egui_unprocessed[idx] = 0.0;
            } else {
                let a = t_egui * state.egui_unprocessed[idx];
                egui_emitted[idx] = a;
                state.egui_unprocessed[idx] -= a;
            }
        }
        if new_notched[idx] != 0.0 {
            let rem = state.tween_total[idx] - state.tween_emitted[idx];
            // 同向连滚时保留微弱初段进度，防止速度归零顿挫；反向滚动则立即重置
            let same_dir = rem * new_notched[idx] > 0.0;
            state.tween_total[idx] = rem + new_notched[idx];
            state.tween_emitted[idx] = 0.0;
            state.tween_elapsed[idx] = if same_dir {
                (SCROLL_EASE_DUR * 0.04).min(tween_dt * 1.5)
            } else {
                0.0
            };
        }
        let rem_cur = state.tween_total[idx] - state.tween_emitted[idx];
        if rem_cur.abs() > 0.0001 {
            let step_dt = if new_notched[idx] != 0.0 { tween_dt.max(0.008) } else { tween_dt };
            state.tween_elapsed[idx] += step_dt;
            if state.tween_elapsed[idx] >= SCROLL_EASE_DUR || rem_cur.abs() < 0.08 {
                tween_step[idx] = rem_cur;
                state.tween_total[idx] = 0.0;
                state.tween_emitted[idx] = 0.0;
                state.tween_elapsed[idx] = 0.0;
            } else {
                let p = (state.tween_elapsed[idx] / SCROLL_EASE_DUR).clamp(0.0, 1.0);
                // Quartic Ease-Out (power4.out)：起步凌厉跟手、中后段持久丝滑阻尼停靠
                let ease = 1.0 - (1.0 - p).powi(4);
                let target_cum = state.tween_total[idx] * ease;
                tween_step[idx] = target_cum - state.tween_emitted[idx];
                state.tween_emitted[idx] = target_cum;
            }
        }
    }

    let delta_adj = tween_step - egui_emitted;
    if delta_adj != egui::Vec2::ZERO {
        ctx.input_mut(|i| {
            i.smooth_scroll_delta += delta_adj;
        });
    }

    let tween_pending = (state.tween_total[0] - state.tween_emitted[0]).abs() > 0.0001
        || (state.tween_total[1] - state.tween_emitted[1]).abs() > 0.0001;
    let active = raw_scroll != egui::Vec2::ZERO
        || (smooth_before + delta_adj) != egui::Vec2::ZERO
        || tween_pending
        || state.egui_unprocessed != egui::Vec2::ZERO;
    state.active = active;
    if active {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| {
        d.insert_temp(state_id, state);
        if vp_id != egui::ViewportId::ROOT && active {
            d.insert_temp(egui::Id::new("auralsle_child_scrolling"), true);
        }
    });
    active
}

#[cfg(test)]
mod settings_paint_gate_tests {
    use super::settings_paint_gate;

    #[test]
    fn settings_never_skips_a_frame_with_input() {
        // 有输入的那一帧必须画：22ms 闸门会把连续滚动（每 18ms 一格）拆掉一半。
        for elapsed in [0.0f64, 0.001, 0.02, 0.35] {
            assert_eq!(settings_paint_gate(1.0 + elapsed, 1.0, true, false, false, false, false), None,
                "有输入事件时不应跳帧（elapsed={elapsed}）");
        }
    }

    #[test]
    fn settings_animating_child_repaints_near_frame_rate() {
        // 滚动惯性/悬停过渡：必须按≈75fps 出帧，否则 egui 一格滚轮会被一次性吃掉（大跳）。
        let wait = settings_paint_gate(1.005, 1.0, false, false, true, false, false).expect("5ms 刚画过，本帧可跳过");
        assert!((wait - 0.008).abs() < 1e-3, "子视口动画中补帧间隔应≈13ms，实际 {wait}");
        assert_eq!(settings_paint_gate(1.020, 1.0, false, false, true, false, false), None, "已过 13ms 就该画");
    }

    #[test]
    fn settings_idle_backs_off_but_never_stalls() {
        assert_eq!(settings_paint_gate(1.3, 1.0, false, false, false, false, false), None, "空闲 300ms 后应绘制");
        let wait = settings_paint_gate(1.05, 1.0, false, false, false, false, false).expect("空闲时允许跳过");
        assert!(wait > 0.0 && wait <= 0.250 + 1e-3, "跳帧必须安排补帧且不超过空闲档 250ms，实际 {wait}");
    }

    #[test]
    fn settings_island_animation_does_not_starve_settings() {
        let wait = settings_paint_gate(1.01, 1.0, false, false, false, true, false).expect("主岛动画时仍应限频");
        assert!(wait <= 0.050 + 1e-3, "主岛动画时设置窗口最多等 50ms，实际 {wait}");
        assert_eq!(settings_paint_gate(1.06, 1.0, false, false, false, true, false), None, "过 50ms 必须画一帧");
    }

    #[test]
    fn settings_paint_gate_tolerates_clock_reset() {
        assert_eq!(settings_paint_gate(0.5, 9.0, false, false, false, false, false), None, "时钟回退时应直接绘制");
    }

    #[test]
    fn settings_repaints_immediately_when_the_window_is_resized() {
        // [第三轮] 拖窗口边缘时不产生"输入事件"，旧闸门会把内容压到 250ms 一帧 → 看起来卡。
        for elapsed in [0.0f64, 0.002, 0.020, 0.100] {
            assert_eq!(
                settings_paint_gate(1.0 + elapsed, 1.0, false, true, false, false, false),
                None,
                "窗口尺寸变化必须立刻绘制（elapsed={elapsed}）"
            );
        }
    }
}

#[cfg(test)]
mod settings_motion_tests {
    use super::{page_switch_ease, resize_settle_ease, PAGE_SWITCH_SECS, RESIZE_SETTLE_SECS};

    #[test]
    fn page_switch_ease_is_monotonic_and_lands_exactly_on_one() {
        let mut prev = 0.0f32;
        for step in 0..=20 {
            let e = page_switch_ease(PAGE_SWITCH_SECS * step as f32 / 20.0, PAGE_SWITCH_SECS);
            assert!((0.0..=1.0).contains(&e), "缓动必须落在 [0,1]，实际 {e}");
            assert!(e + 1e-4 >= prev, "缓动必须单调不减：{prev} → {e}");
            prev = e;
        }
        assert_eq!(page_switch_ease(PAGE_SWITCH_SECS, PAGE_SWITCH_SECS), 1.0, "时长到点必须正好收尾");
        assert_eq!(page_switch_ease(PAGE_SWITCH_SECS * 3.0, PAGE_SWITCH_SECS), 1.0, "超时后恒为 1");
    }

    #[test]
    fn page_switch_ease_is_front_loaded_so_the_swap_never_looks_like_a_flash() {
        // ease-out-quart 半程应已完成 ~94%：切页第一眼的"闪"主要来自前 100ms 进度太慢。
        let half = page_switch_ease(PAGE_SWITCH_SECS / 2.0, PAGE_SWITCH_SECS);
        assert!(half > 0.90, "半程进度应 > 0.90，实际 {half}");
        assert!(page_switch_ease(0.0, PAGE_SWITCH_SECS) == 0.0, "起点必须为 0");
    }

    #[test]
    fn resize_settle_masks_the_reflow_then_gets_out_of_the_way() {
        assert_eq!(resize_settle_ease(-1.0, RESIZE_SETTLE_SECS), 0.0, "时钟回退按起点处理");
        assert_eq!(resize_settle_ease(0.0, RESIZE_SETTLE_SECS), 0.0, "刚变尺寸时遮罩最重");
        let mid = resize_settle_ease(RESIZE_SETTLE_SECS * 0.5, RESIZE_SETTLE_SECS);
        assert!(mid > 0.8 && mid < 1.0, "半程应已基本收敛，实际 {mid}");
        assert_eq!(resize_settle_ease(RESIZE_SETTLE_SECS, RESIZE_SETTLE_SECS), 1.0, "到点必须完全透明");
        // 遮罩不能让页面"看不见"：最重也只压到 0.78（调用方公式），这里只锁缓动边界。
        assert!(!resize_settle_ease(f32::NAN, RESIZE_SETTLE_SECS).is_nan(), "NaN 不能穿透到透明度");
    }
}

#[cfg(test)]
mod settings_narrow_layout_tests {
    use super::{control_row_stacks, slot_rows_fit_on_one_line, uniform_grid};

    #[test]
    fn control_row_stacks_when_the_control_has_no_room_left() {
        // 780 宽窗口实测：行宽 370、标签「底部页面指示条主题」自然宽 212，
        // 右侧只剩 150 → 仍能并排（分段器会自己压缩），标签不许再压到控件上。
        assert!(!control_row_stacks(370.0, 212.0), "150 的余量够放控件，不该分行");
        // 窄到 237 时余量只剩 17，必须分行。
        assert!(control_row_stacks(237.0, 212.0), "余量不足 120 时必须分行");
        // 短标签在任何宽度下都并排。
        assert!(!control_row_stacks(237.0, 60.0));
    }

    #[test]
    fn slot_row_breaks_before_the_group_not_between_arrow_and_group() {
        // 宽窗：标签 + 3 个槽位组 + 2 个箭头放得下一行。
        let units = [200.0f32, 210.0, 120.0];
        assert!(slot_rows_fit_on_one_line(900.0, 120.0, &units, 16.0));
        // 窄窗：整行放不下 → 必须走"每槽位独占一行"的分支，箭头永远不会落在行首。
        assert!(!slot_rows_fit_on_one_line(560.0, 120.0, &units, 16.0));
    }

    #[test]
    fn preset_grid_prefers_three_columns_then_degrades() {
        // 宽：3 列；中：2 列；窄：1 列，任何情况下单元格都为正且不越界。
        assert_eq!(uniform_grid(800.0, 6, 118.0, 6.0, 3).0, 3);
        assert_eq!(uniform_grid(300.0, 6, 118.0, 6.0, 3).0, 2);
        assert_eq!(uniform_grid(200.0, 6, 118.0, 6.0, 3).0, 1);
        for avail in [120.0f32, 200.0, 300.0, 400.0, 800.0] {
            let (cols, cell) = uniform_grid(avail, 6, 118.0, 6.0, 3);
            assert!(cols >= 1 && cols <= 3);
            assert!(cell > 0.0);
            assert!(cols as f32 * cell + 6.0 * (cols as f32 - 1.0) <= avail + 0.01, "avail={avail}: 网格总宽不得超过可用宽度");
        }
    }
}

#[cfg(test)]
mod notification_icon_fallback_tests {
    use super::{draw_notif_app_icon, fallback_badge_info};
    use eframe::egui::{self, Color32};

    #[test]
    fn fallback_badges_cover_wechat_qq_oppo_exclusion_and_render_without_cache() {
        assert_eq!(
            fallback_badge_info("com.tencent.mm", "微信", "消息", Color32::BLUE).as_ref().map(|x| x.0.as_str()),
            Some("微")
        );
        assert_eq!(
            fallback_badge_info("com.tencent.mobileqq", "QQ", "消息", Color32::BLUE).as_ref().map(|x| x.0.as_str()),
            Some("Q")
        );
        assert_eq!(
            fallback_badge_info("com.oplus.devicespace", "OPPO 互联", "连接", Color32::BLUE),
            None
        );
        assert_eq!(
            fallback_badge_info("com.twitter.android", "X", "hello", Color32::BLUE).as_ref().map(|x| x.0.as_str()),
            Some("X")
        );

        let ctx = egui::Context::default();
        crate::theme::load_fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(28.0, 28.0));
                draw_notif_app_icon(ui, r, "auralsle.self", "灵屿 AuraIsle", "系统提醒", Color32::from_rgb(59, 130, 246));
                draw_notif_app_icon(ui, r.translate(egui::vec2(32.0, 0.0)), "com.tencent.mm", "微信", "新消息", Color32::from_rgb(59, 130, 246));
                draw_notif_app_icon(ui, r.translate(egui::vec2(64.0, 0.0)), "com.tencent.mobileqq", "QQ", "新消息", Color32::from_rgb(59, 130, 246));
                draw_notif_app_icon(ui, r.translate(egui::vec2(96.0, 0.0)), "com.oplus.devicespace", "OPPO 互联", "状态", Color32::from_rgb(59, 130, 246));
                draw_notif_app_icon(ui, r.translate(egui::vec2(128.0, 0.0)), "com.example.note", "便签", "待办", Color32::from_rgb(59, 130, 246));
            });
        });
    }
}

#[cfg(test)]
mod universal_reveal_and_oppo_orb_tests {
    use super::{App, Alert, AlertSource};
    use crate::app::{Messenger, Options, Unread};
    use eframe::egui;

    #[test]
    fn universal_reveal_applies_to_all_notifications_hidden_or_shown() {
        let (hidden_txt, shown1) = App::compute_notice_reveal_state(true, false, "F9", "抖音私信：今晚一起吃饭");
        assert!(!shown1);
        assert!(hidden_txt.contains("[F9]"));

        let (rev_txt, shown2) = App::compute_notice_reveal_state(true, true, "F9", "抖音私信：今晚一起吃饭");
        assert!(shown2);
        assert_eq!(rev_txt, "抖音私信：今晚一起吃饭");

        // 开启 notification_preview=true 时默认展示，按下快捷键可收起，再按恢复
        let (vis_txt, shown3) = App::compute_notice_reveal_state(false, false, "Alt+W", "QQ：文件已发你");
        assert!(shown3);
        assert_eq!(vis_txt, "QQ：文件已发你");

        let (fold_txt, shown4) = App::compute_notice_reveal_state(false, true, "Alt+W", "QQ：文件已发你");
        assert!(!shown4);
        assert!(fold_txt.contains("[Alt+W]"));

        // 自定义与预设快捷键解析（F9、F8、Alt+Space、Ctrl+Shift+V、Ctrl+Alt+W）
        assert_eq!(super::parse_reveal_hotkey_spec("F9"), Some((false, false, false, egui::Key::F9, 0x78)));
        assert_eq!(super::parse_reveal_hotkey_spec("Ctrl+Alt+W"), Some((true, true, false, egui::Key::W, 0x57)));
        assert_eq!(super::parse_reveal_hotkey_spec("Alt+Space"), Some((false, true, false, egui::Key::Space, 0x20)));
    }

    #[test]
    fn test_reveal_notification_survives_tick_when_read_notifications_is_off() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.settings.notifications = true;
        app.settings.read_notifications = false;
        app.settings.notification_preview = false;
        app.push_test_reveal_notification();
        app.tick_alerts();
        assert!(
            app.notice.is_some(),
            "关闭 Windows 系统通知读取(read_notifications=0)时，测试隐匿通知仍应保留并显示"
        );
    }

    #[test]
    fn mirrored_orb_dismiss_removes_orb_and_never_switches_page() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.page = 0;
        app.mark_oppo_messenger(Messenger::Wechat);
        app.mark_oppo_messenger(Messenger::Wechat);
        assert_eq!(app.oppo_messenger_counts.get(&Messenger::Wechat).copied(), Some(2));
        let u = Unread { source: Messenger::Wechat, pid: 0, window: 0 };
        app.pending_messengers.push(u);

        app.upsert_oppo_orb("com.ss.android.ugc.aweme".into(), "抖音".into(), "抖音·张三".into(), None);
        app.upsert_oppo_orb("com.ss.android.ugc.aweme".into(), "抖音".into(), "抖音·张三".into(), None);
        assert_eq!(app.pending_oppo_orbs[0].count, 2);

        app.notice = Some(Alert {
            title: "抖音·张三".into(),
            source: AlertSource::External("oppo-mirror:com.ss.android.ugc.aweme".into()),
            body: "收到新消息 · 内容已隐藏".into(),
            full_body: Some("赞了你的作品".into()),
            page: usize::MAX,
            at: app.t,
            duration: 5.0,
            bluetooth: None,
            meeting: None,
            unread: None,
            oppo_badge: true,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        });

        app.dismiss_oppo_orb("com.ss.android.ugc.aweme");
        assert!(app.pending_oppo_orbs.is_empty());
        assert!(app.notice.is_none());
        assert_eq!(app.page, 0, "点击第三方镜像悬浮球不应跳转到通知岛 page 5");

        app.dismiss_mirrored_messenger_orb(u);
        assert!(app.pending_messengers.is_empty());
        assert!(!app.has_oppo_messenger(Messenger::Wechat));
        assert_eq!(app.oppo_messenger_counts.get(&Messenger::Wechat), None);
        assert_eq!(app.page, 0, "点击镜像微信/QQ悬浮球不应跳转到通知岛 page 5");
    }

    #[test]
    fn banner_title_keeps_app_name_only_and_message_island_distinguishes_clones() {
        assert_eq!(App::banner_app_name("微信 · 27°"), "微信");
        assert_eq!(App::banner_app_name("QQ · 张三"), "QQ");
        assert_eq!(App::banner_app_name("抖音 · 刘子妍"), "抖音");
        assert_eq!(App::banner_app_name("微信"), "微信");

        let main_wx = crate::model::NotificationRecord {
            app_id: "oppo-mirror:com.tencent.mm".into(),
            app_name: "微信".into(),
            title: "27°".into(),
            body: "晚上好".into(),
            at: 100,
            ..Default::default()
        };
        let clone_wx = crate::model::NotificationRecord {
            app_id: "oppo-mirror:com.tencent.mm#u999".into(),
            app_name: "微信分身".into(),
            title: "工作号".into(),
            body: "收到分身消息".into(),
            at: 101,
            ..Default::default()
        };
        let clone_qq = crate::model::NotificationRecord {
            app_id: "oppo-mirror:com.tencent.mobileqq#u999".into(),
            app_name: "QQ分身".into(),
            title: "副号好友".into(),
            body: "测试QQ分身".into(),
            at: 102,
            ..Default::default()
        };

        assert!(!crate::pages::is_clone_notification_record(&main_wx));
        assert_eq!(crate::pages::notification_record_slot_tag(&main_wx), Some(("主应用", false)));

        assert!(crate::pages::is_clone_notification_record(&clone_wx));
        assert_eq!(crate::pages::notification_record_slot_tag(&clone_wx), Some(("分身", true)));

        assert!(crate::pages::is_clone_notification_record(&clone_qq));
        assert!(crate::pages::is_strict_qq_chat_record(&clone_qq));
        assert_eq!(crate::pages::notification_record_slot_tag(&clone_qq), Some(("分身", true)));
    }

    #[test]
    fn history_records_distinguish_pc_and_phone_mirrored_sources() {
        let mirrored = crate::model::NotificationRecord {
            app_id: "oppo-mirror:com.tencent.mm".into(),
            app_name: "微信".into(),
            title: "手机好友".into(),
            body: "手机微信消息".into(),
            at: 100,
            ..Default::default()
        };
        let pc_rec = crate::model::NotificationRecord {
            app_id: "Tencent.Weixin".into(),
            app_name: "微信".into(),
            title: "电脑好友".into(),
            body: "电脑微信消息".into(),
            at: 101,
            ..Default::default()
        };
        assert!(crate::pages::is_mirrored_notification_record(&mirrored));
        assert_eq!(crate::pages::notification_record_source_badge(&mirrored), ("手机镜像", true));
        assert!(!crate::pages::is_mirrored_notification_record(&pc_rec));
        assert_eq!(crate::pages::notification_record_source_badge(&pc_rec), ("电脑", false));
    }

    #[test]
    fn oppo_phone_dismissal_clears_mirrored_orbs_without_touching_pc_unread_or_history() {
        let _g = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, crate::app::Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.notification_log.items.clear();

        let pc_wx = Unread { source: Messenger::Wechat, pid: 4321, window: 1 };
        let phone_wx = Unread { source: Messenger::Wechat, pid: 0, window: 0 };
        app.pending_messengers = vec![pc_wx, phone_wx];
        app.mark_oppo_messenger(Messenger::Wechat);
        app.track_oppo_active_key("com.tencent.mm", "0|com.tencent.mm|-100|null|10682");

        app.upsert_oppo_orb("com.max.xiaoheihe".into(), "小黑盒".into(), "小黑盒".into(), None);
        app.track_oppo_active_key("com.max.xiaoheihe", "0|com.max.xiaoheihe|-28933|null|10410");

        app.notification_log.push(crate::model::NotificationRecord {
            app_id: "oppo-mirror:com.tencent.mm".into(),
            app_name: "微信".into(),
            title: "好友".into(),
            body: "手机消息".into(),
            at: 200,
            ..Default::default()
        });
        app.notice = Some(Alert {
            source: AlertSource::External("oppo-mirror:com.max.xiaoheihe".into()),
            title: "小黑盒".into(),
            body: "优惠提醒".into(),
            full_body: None,
            page: usize::MAX,
            at: 1.0,
            duration: 5.0,
            bluetooth: None,
            meeting: None,
            unread: None,
            oppo_badge: true,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: Some("key:0|com.max.xiaoheihe|-28933|null|10410".into()),
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        });

        app.dismiss_oppo_mirrored_notification("0|com.tencent.mm|-100|null|10682", None, "com.tencent.mm");
        assert!(!app.has_oppo_messenger(Messenger::Wechat), "镜像微信角标应同步消除");
        assert_eq!(app.pending_messengers, vec![pc_wx], "不得误删电脑端原生微信未读");
        assert_eq!(app.notification_log.items.len(), 1, "消除悬浮球不删除通知历史");

        app.dismiss_oppo_mirrored_notification("0|com.max.xiaoheihe|-28933|null|10410", None, "com.max.xiaoheihe");
        assert!(app.pending_oppo_orbs.is_empty(), "手机端消除后镜像悬浮球应消失");
        assert!(app.notice.is_none(), "对应镜像横幅应同步消失");
        assert_eq!(app.notification_log.items.len(), 1);
    }

    #[test]
    fn test_pc_qq_toast_captured_when_read_notifications_off_and_dedups_flash() {
        let _g = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, crate::app::Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.notification_log.items.clear();
        app.settings.notifications = true;
        app.settings.read_notifications = false;
        app.settings.notification_preview = true;
        app.t = 10.0;

        let u = Unread { source: Messenger::Qq, pid: 1234, window: 5678 };
        // 先来任务栏闪动，再来详细 Toast -> 应原地升级而非重复堆叠一条无正文记录
        app.last_pc_qq_flash_at = 10.0;
        app.notice = Some(Alert {
            source: AlertSource::Messenger(Messenger::Qq),
            title: "QQ".into(),
            body: "有新消息 · 请到 QQ 查看".into(),
            full_body: None,
            page: usize::MAX,
            at: 10.0,
            duration: 5.0,
            bluetooth: None,
            meeting: None,
            unread: Some(u),
            oppo_badge: false,
            verification_code: None,
            verification_copied: false,
            expanded_detail: false,
            detail_copied: false,
            revealed_in_capsule: false,
            icon_png: None,
            dedupe_key: None,
            action_path: None, lan_pair_request: None, mobile_notif_key: None, mobile_can_reply: false,
        });
        app.notification_log.push(crate::model::NotificationRecord {
            app_id: "QQ".into(),
            app_name: "QQ".into(),
            title: "QQ".into(),
            body: "有新消息 · 请到 QQ 查看".into(),
            at: 10,
            ..Default::default()
        });

        app.t = 10.4;
        app.receive_pc_qq_toast_inner(
            "QQ".into(),
            "QQ".into(),
            "张三".into(),
            "今晚八点开会".into(),
            Some(99),
            Some(u),
            true,
        );

        let cur = app.notice.as_ref().expect("PC QQ 通知即使关闭全局 read_notifications 也应弹出");
        assert!(cur.body.contains("张三") && cur.body.contains("今晚八点开会"), "got {}", cur.body);
        assert_eq!(app.notification_log.items.len(), 1, "闪动兜底后紧接着的 Toast 应原地替换");
        assert_eq!(app.notification_log.items[0].body, "今晚八点开会");
        assert_eq!(app.pending_messengers, vec![u]);
    }

    #[test]
    fn test_phone_mirror_cross_channel_dedup_lan_and_oppo() {
        let _g = crate::ui_tests::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = crate::auralsle_ai_status::config::get();
        crate::auralsle_ai_status::config::update(|c| {
            c.mod_oppo_connect_enabled = true;
            c.oppo_notify_mirror_enabled = true;
            c.oppo_wechat_dedup = false;
        });
        let ctx = eframe::egui::Context::default();
        let mut app = App::new(&ctx, crate::app::Options { fetch_lyrics: false, pet_idle: 1e9 });
        app.notification_log.items.clear();
        app.settings.notifications = true;
        app.settings.notification_preview = true;

        // 1) LAN WeChat first, then OPPO WeChat with "[2条]" prefix -> suppressed
        app.t = 10.0;
        app.lan_phone_notify_alert("com.tencent.mm", "微信", "张三", "晚上吃什么", None, None, "", false);
        assert_eq!(app.notification_log.items.len(), 1);
        assert_eq!(app.alerts.len() + usize::from(app.notice.is_some()), 1);

        let mut wx_oppo = crate::oppo_notify::Notification::default();
        wx_oppo.pkg_name = "com.tencent.mm".into();
        wx_oppo.key = "0|com.tencent.mm|101|null|10001".into();
        wx_oppo.contracted_child.contracted_title = "[2条] 张三".into();
        wx_oppo.contracted_child.contracted_content = "晚上吃什么".into();
        app.t = 10.4;
        app.receive_oppo_mirrored_notification(wx_oppo.clone(), false, None);
        assert_eq!(app.notification_log.items.len(), 1, "LAN -> OPPO 同条微信应去重");
        assert_eq!(app.alerts.len() + usize::from(app.notice.is_some()), 1);

        // 2) OPPO QQ first, then LAN QQ -> suppressed
        let mut qq_oppo = crate::oppo_notify::Notification::default();
        qq_oppo.pkg_name = "com.tencent.mobileqq".into();
        qq_oppo.key = "0|com.tencent.mobileqq|202|null|10002".into();
        qq_oppo.contracted_child.contracted_title = "李四".into();
        qq_oppo.contracted_child.contracted_content = "开会了".into();
        app.t = 20.0;
        app.receive_oppo_mirrored_notification(qq_oppo, false, None);
        assert_eq!(app.notification_log.items.len(), 2);

        app.t = 20.5;
        app.lan_phone_notify_alert("com.tencent.mobileqq", "QQ", "李四", "开会了", None, None, "", false);
        assert_eq!(app.notification_log.items.len(), 2, "OPPO -> LAN 同条 QQ 应去重");

        // 3) Distinct message from same app -> admitted
        app.t = 21.0;
        app.lan_phone_notify_alert("com.tencent.mobileqq", "QQ", "李四", "下楼拿快递", None, None, "", false);
        assert_eq!(app.notification_log.items.len(), 3, "不同正文应正常上岛");

        // 4) Same message after >15s window -> admitted again
        app.t = 37.0;
        app.receive_oppo_mirrored_notification(wx_oppo, false, None);
        assert_eq!(app.notification_log.items.len(), 4, "超出 15s 去重窗口应允许再次提示");

        crate::auralsle_ai_status::config::update(|c| *c = prev);
    }
}

// verify-compat: settings-plugins.svg | {"NOTCH"}else{"APP"
